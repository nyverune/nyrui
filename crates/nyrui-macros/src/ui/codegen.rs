//! Span-preserving builder lowering with compile-time branch scopes for the `ui!` macro
//! (**RFC-0001 §3.2, §5.1, and §6.3**).

use crate::ui::ast::{
    ChildrenBlock, ComponentNode, ElseBranch, ForNode, IfNode, MatchArmBody, MatchNode, SlotNode,
    UiElement, UiRoot,
};

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Ident, Result, spanned::Spanned};

/// Monotonic compile-time allocator assigning distinct `scope: u16` IDs to every conditional
/// branch and loop body within a parent child list (**RFC-0001 §6.3**).
///
/// Scope `0` is reserved for unconditional direct children; conditional branches and loops
/// receive scopes `1, 2, 3, ...` so positional nodes in different branches never collide
/// during reconciliation.
struct ScopeAllocator {
    next: u16,
}

impl ScopeAllocator {
    const fn new() -> Self {
        Self { next: 1 }
    }

    fn alloc(&mut self) -> Result<u16> {
        let scope = self.next;
        self.next = self.next.checked_add(1).ok_or_else(|| {
            syn::Error::new(
                proc_macro2::Span::call_site(),
                "exceeded maximum number of conditional branch scopes (65535) in a single `ui!` container",
            )
        })?;
        Ok(scope)
    }
}

/// Lowers a parsed [`UiRoot`] into a `TokenStream` evaluating to a `UiNode`.
pub fn lower_root(root: &UiRoot) -> Result<TokenStream> {
    let core = crate::crate_path::nyrui_core();
    let mut scope_alloc = ScopeAllocator::new();
    lower_element_list(&root.nodes, 0, &mut scope_alloc, &core)
}

fn lower_element_list(
    nodes: &[UiElement],
    current_scope: u16,
    scope_alloc: &mut ScopeAllocator,
    core: &TokenStream,
) -> Result<TokenStream> {
    match nodes {
        [] => Ok(quote!(#core::node::UiNode::empty())),
        [single] => lower_element(single, current_scope, scope_alloc, core),
        many => {
            let mut items = Vec::with_capacity(many.len());
            for (idx, elem) in many.iter().enumerate() {
                let idx_u32 = idx as u32;
                let expr = lower_element(elem, current_scope, scope_alloc, core)?;
                items.push(quote! {
                    #core::node::UiNode::with_positional_index(#expr, #idx_u32)
                });
            }
            Ok(quote! {
                #core::node::UiNode::fragment([#(#items),*])
            })
        }
    }
}

fn lower_element(
    element: &UiElement,
    current_scope: u16,
    scope_alloc: &mut ScopeAllocator,
    core: &TokenStream,
) -> Result<TokenStream> {
    match element {
        UiElement::Component(comp) => lower_component(comp, current_scope, core),
        UiElement::If(if_node) => lower_if(if_node, scope_alloc, core),
        UiElement::Match(match_node) => lower_match(match_node, scope_alloc, core),
        UiElement::For(for_node) => lower_for(for_node, scope_alloc, core),
    }
}

fn lower_component(
    comp: &ComponentNode,
    current_scope: u16,
    core: &TokenStream,
) -> Result<TokenStream> {
    let path = &comp.path;
    let path_span = path.span();
    let positional = &comp.positional_args;

    // Anchor `::new` to the component path and `(...)` to the user's parentheses when present
    // while keeping each positional expression's original span intact.
    let new_fn = quote_spanned! { path_span => #path::new };
    let new_args = match comp.paren_token {
        Some(paren) => quote_spanned! { paren.span.join() => (#(#positional),*) },
        None => quote_spanned! { path_span => () },
    };

    // Each `.prop_name(value)` preserves exact spans on both `prop_name` and `value`.
    let prop_calls = comp.props.iter().map(|prop| {
        let name = &prop.name;
        let value = &prop.value;
        quote_spanned! { name.span() => .#name(#value) }
    });

    // Optional `{ ...children... }` lowers to `.children(...)` using stack-backed `Children`
    // with a fresh per-parent branch scope allocator.
    let children_call = comp
        .children
        .as_ref()
        .map(|block| lower_children_block(block, core))
        .transpose()?;

    // Finalize into `UiNode` anchored to the component path so missing required props on
    // typestate builders point directly at the component invocation.
    let into_node = quote_spanned! { path_span => .into_node() };

    // Apply explicit `key: expr` on the resulting `UiNode`, preserving spans on `key` and `expr`.
    // When no explicit key is present inside a conditional branch or loop, attach the branch's
    // compile-time `scope: u16` so positional siblings across branches never alias state.
    let key_or_scope = if let Some(key) = &comp.key {
        let key_span = key.name.span();
        let key_expr = &key.value;
        Some(quote_spanned! { key_span => .with_key(#key_expr) })
    } else if current_scope != 0 {
        Some(quote_spanned! { path_span => .with_scope(#current_scope) })
    } else {
        None
    };

    Ok(quote! {
        #new_fn #new_args
        #(#prop_calls)*
        #children_call
        #into_node
        #key_or_scope
    })
}

fn lower_children_block(block: &ChildrenBlock, core: &TokenStream) -> Result<TokenStream> {
    let brace_span = block.brace_token.span.open();
    let brace_core = crate::crate_path::nyrui_core_spanned(brace_span);

    // Emit `.children(...)` when default children are present or when the block is completely
    // empty (`Component {}`), but omit it when the block contains only named/scoped slots
    // (`Dialog { slot body { ... } slot footer { ... } }`).
    let default_children_call = if block.children.is_empty() {
        if block.slots.is_empty() {
            Some(quote_spanned! { brace_span =>
                .children(#brace_core::node::Children::new())
            })
        } else {
            None
        }
    } else {
        let len = block.children.len();
        let init_children = if len > 4 {
            quote_spanned! { brace_span =>
                #brace_core::node::Children::with_capacity(#len)
            }
        } else {
            quote_spanned! { brace_span =>
                #brace_core::node::Children::new()
            }
        };

        let mut child_scope_alloc = ScopeAllocator::new();
        let mut push_stmts = Vec::with_capacity(len);
        for (idx, child) in block.children.iter().enumerate() {
            let idx_u32 = idx as u32;
            let child_expr = lower_element(child, 0, &mut child_scope_alloc, core)?;
            push_stmts.push(quote! {
                __nyrui_children.push(
                    #core::node::UiNode::with_positional_index(#child_expr, #idx_u32)
                );
            });
        }

        Some(quote_spanned! { brace_span =>
            .children({
                let mut __nyrui_children = #init_children;
                #(#push_stmts)*
                __nyrui_children
            })
        })
    };

    let mut slot_calls = Vec::with_capacity(block.slots.len());
    for slot in &block.slots {
        slot_calls.push(lower_slot(slot, core)?);
    }

    Ok(quote! {
        #default_children_call
        #(#slot_calls)*
    })
}

fn lower_slot(slot: &SlotNode, core: &TokenStream) -> Result<TokenStream> {
    let name_span = slot.name.span();
    let method_ident = Ident::new(
        &format!("slot_{}", slot.name.to_string().trim_start_matches("r#")),
        name_span,
    );

    let mut slot_scope_alloc = ScopeAllocator::new();
    let body_expr = lower_element_list(&slot.body, 0, &mut slot_scope_alloc, core)?;

    match &slot.scoped {
        None => Ok(quote_spanned! { name_span =>
            .#method_ident(#body_expr)
        }),
        Some(scoped) => {
            let params = &scoped.params;
            let pipe_core = crate::crate_path::nyrui_core_spanned(scoped.pipe_span);
            let closure = quote_spanned! { scoped.pipe_span =>
                #pipe_core::node::SlotFn::new(move |#(#params),*| {
                    #body_expr
                })
            };
            Ok(quote_spanned! { name_span =>
                .#method_ident(#closure)
            })
        }
    }
}

fn lower_if(
    node: &IfNode,
    scope_alloc: &mut ScopeAllocator,
    core: &TokenStream,
) -> Result<TokenStream> {
    let if_token = &node.if_token;
    let cond = &node.cond;
    let then_scope = scope_alloc.alloc()?;
    let then_expr = lower_element_list(&node.then_branch, then_scope, scope_alloc, core)?;

    match &node.else_branch {
        Some((else_token, ElseBranch::ElseIf(else_if))) => {
            let else_expr = lower_if(else_if, scope_alloc, core)?;
            Ok(quote! {
                #if_token #cond {
                    #then_expr
                } #else_token #else_expr
            })
        }
        Some((else_token, ElseBranch::Block(else_nodes))) => {
            let else_scope = scope_alloc.alloc()?;
            let else_expr = lower_element_list(else_nodes, else_scope, scope_alloc, core)?;
            if node.then_branch.is_empty() && else_nodes.is_empty() {
                Ok(quote! {
                    {
                        #if_token #cond {} #else_token {}
                        #core::node::UiNode::empty()
                    }
                })
            } else {
                Ok(quote! {
                    #if_token #cond {
                        #then_expr
                    } #else_token {
                        #else_expr
                    }
                })
            }
        }
        None => {
            if node.then_branch.is_empty() {
                Ok(quote! {
                    {
                        #if_token #cond {}
                        #core::node::UiNode::empty()
                    }
                })
            } else {
                Ok(quote! {
                    #if_token #cond {
                        #then_expr
                    } else {
                        #core::node::UiNode::empty()
                    }
                })
            }
        }
    }
}

fn lower_match(
    node: &MatchNode,
    scope_alloc: &mut ScopeAllocator,
    core: &TokenStream,
) -> Result<TokenStream> {
    let match_token = &node.match_token;
    let expr = &node.expr;

    let mut lowered_arms = Vec::with_capacity(node.arms.len());
    for arm in &node.arms {
        let arm_scope = scope_alloc.alloc()?;
        let body_expr = match &arm.body {
            MatchArmBody::Block(nodes) => lower_element_list(nodes, arm_scope, scope_alloc, core)?,
            MatchArmBody::Single(elem) => lower_element(elem, arm_scope, scope_alloc, core)?,
        };
        let attrs = &arm.attrs;
        let pat = &arm.pat;
        let fat_arrow = &arm.fat_arrow_token;
        let guard = arm
            .guard
            .as_ref()
            .map(|(if_tok, guard_expr)| quote!(#if_tok #guard_expr));

        lowered_arms.push(quote! {
            #(#attrs)*
            #pat #guard #fat_arrow {
                #body_expr
            }
        });
    }

    Ok(quote! {
        #match_token #expr {
            #(#lowered_arms)*
        }
    })
}

fn lower_for(
    node: &ForNode,
    scope_alloc: &mut ScopeAllocator,
    core: &TokenStream,
) -> Result<TokenStream> {
    let for_token = &node.for_token;
    let pat = &node.pat;
    let in_token = &node.in_token;
    let iter = &node.iter;

    if node.body.is_empty() {
        return Ok(quote! {
            {
                #for_token #pat #in_token #iter {}
                #core::node::UiNode::empty()
            }
        });
    }

    let loop_scope = scope_alloc.alloc()?;
    let mut push_stmts = Vec::with_capacity(node.body.len());
    for elem in &node.body {
        let elem_expr = lower_element(elem, loop_scope, scope_alloc, core)?;
        push_stmts.push(quote! {
            __nyrui_push_loop_node(&mut __nyrui_loop_nodes, #elem_expr, &mut __nyrui_loop_idx);
        });
    }

    Ok(quote! {
        {
            fn __nyrui_push_loop_node(
                out: &mut ::std::vec::Vec<#core::node::UiNode>,
                node: #core::node::UiNode,
                next_idx: &mut u32,
            ) {
                match node {
                    #core::node::UiNode::Fragment(children) => {
                        for child in children {
                            __nyrui_push_loop_node(out, child, next_idx);
                        }
                    }
                    #core::node::UiNode::Empty => {
                        *next_idx = next_idx.saturating_add(1);
                    }
                    other => {
                        let idx = *next_idx;
                        *next_idx = next_idx.saturating_add(1);
                        out.push(other.with_positional_index(idx));
                    }
                }
            }

            let mut __nyrui_loop_nodes = ::std::vec::Vec::new();
            let mut __nyrui_loop_idx: u32 = 0;
            #for_token #pat #in_token #iter {
                #(#push_stmts)*
            }
            #core::node::UiNode::Fragment(__nyrui_loop_nodes)
        }
    })
}
