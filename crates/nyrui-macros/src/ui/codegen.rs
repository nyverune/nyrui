//! Span-preserving builder lowering for the `ui!` macro (**RFC-0001 §3.2 and §5.1**).

use crate::ui::ast::{ChildrenBlock, ComponentNode, UiElement, UiRoot};

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;

/// Lowers a parsed [`UiRoot`] into a `TokenStream` evaluating to a `::nyrui_core::node::UiNode`.
pub fn lower_root(root: &UiRoot) -> TokenStream {
    match root.nodes.as_slice() {
        [] => quote!(::nyrui_core::node::UiNode::empty()),
        [single] => lower_element(single),
        many => {
            let items = many.iter().enumerate().map(|(idx, elem)| {
                let idx_u32 = idx as u32;
                let expr = lower_element(elem);
                quote! {
                    ::nyrui_core::node::UiNode::with_positional_index(#expr, #idx_u32)
                }
            });
            quote! {
                ::nyrui_core::node::UiNode::fragment([#(#items),*])
            }
        }
    }
}

fn lower_element(element: &UiElement) -> TokenStream {
    match element {
        UiElement::Component(comp) => lower_component(comp),
    }
}

fn lower_component(comp: &ComponentNode) -> TokenStream {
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

    // Optional `{ ...children... }` lowers to `.children(...)` using stack-backed `Children`.
    let children_call = comp.children.as_ref().map(lower_children_block);

    // Finalize into `UiNode` anchored to the component path so missing required props on
    // typestate builders point directly at the component invocation.
    let into_node = quote_spanned! { path_span => .into_node() };

    // Apply explicit `key: expr` on the resulting `UiNode`, preserving spans on `key` and `expr`.
    let with_key = comp.key.as_ref().map(|key| {
        let key_span = key.name.span();
        let key_expr = &key.value;
        quote_spanned! { key_span => .with_key(#key_expr) }
    });

    quote! {
        #new_fn #new_args
        #(#prop_calls)*
        #children_call
        #into_node
        #with_key
    }
}

fn lower_children_block(block: &ChildrenBlock) -> TokenStream {
    let brace_span = block.brace_token.span.open();

    if block.children.is_empty() {
        return quote_spanned! { brace_span =>
            .children(::nyrui_core::node::Children::new())
        };
    }

    let len = block.children.len();
    let init_children = if len > 4 {
        quote_spanned! { brace_span =>
            ::nyrui_core::node::Children::with_capacity(#len)
        }
    } else {
        quote_spanned! { brace_span =>
            ::nyrui_core::node::Children::new()
        }
    };

    let push_stmts = block.children.iter().enumerate().map(|(idx, child)| {
        let idx_u32 = idx as u32;
        let child_expr = lower_element(child);
        quote! {
            __nyrui_children.push(
                ::nyrui_core::node::UiNode::with_positional_index(#child_expr, #idx_u32)
            );
        }
    });

    quote_spanned! { brace_span =>
        .children({
            let mut __nyrui_children = #init_children;
            #(#push_stmts)*
            __nyrui_children
        })
    }
}
