//! Deterministic `syn` parser for the `ui!` grammar (**RFC-0001 §5.1**).

use crate::ui::ast::{
    ChildrenBlock, ComponentNode, ElseBranch, ForNode, IfNode, KeyArg, MatchArm, MatchArmBody,
    MatchNode, PropArg, UiElement, UiRoot,
};

use syn::{
    AngleBracketedGenericArguments, Attribute, Expr, Ident, Pat, Path, PathArguments, PathSegment,
    Result, Token, braced,
    ext::IdentExt,
    parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    token,
};

impl Parse for UiRoot {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let nodes = parse_element_list(input)?;
        Ok(Self { nodes })
    }
}

fn parse_element_list(input: ParseStream<'_>) -> Result<Vec<UiElement>> {
    let mut nodes = Vec::new();
    while !input.is_empty() {
        nodes.push(input.parse()?);
    }
    Ok(nodes)
}

impl Parse for UiElement {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        if input.peek(Token![if]) {
            input.parse::<IfNode>().map(Self::If)
        } else if input.peek(Token![match]) {
            input.parse::<MatchNode>().map(Self::Match)
        } else if input.peek(Token![for]) {
            input.parse::<ForNode>().map(Self::For)
        } else {
            input.parse::<ComponentNode>().map(Self::Component)
        }
    }
}

impl Parse for IfNode {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let if_token: Token![if] = input.parse()?;
        let cond = Expr::parse_without_eager_brace(input)?;

        let content;
        let _then_brace = braced!(content in input);
        let then_branch = parse_element_list(&content)?;

        let else_branch = if input.peek(Token![else]) {
            let else_token: Token![else] = input.parse()?;
            let branch = if input.peek(Token![if]) {
                ElseBranch::ElseIf(Box::new(input.parse::<IfNode>()?))
            } else {
                let else_content;
                let _else_brace = braced!(else_content in input);
                ElseBranch::Block(parse_element_list(&else_content)?)
            };
            Some((else_token, branch))
        } else {
            None
        };

        Ok(Self {
            if_token,
            cond,
            then_branch,
            else_branch,
        })
    }
}

impl Parse for MatchNode {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let match_token: Token![match] = input.parse()?;
        let expr = Expr::parse_without_eager_brace(input)?;

        let content;
        let _brace_token = braced!(content in input);

        let mut arms = Vec::new();
        while !content.is_empty() {
            let attrs = content.call(Attribute::parse_outer)?;
            let pat = Pat::parse_multi_with_leading_vert(&content)?;
            let guard = if content.peek(Token![if]) {
                let if_token: Token![if] = content.parse()?;
                let guard_expr: Expr = content.parse()?;
                Some((if_token, Box::new(guard_expr)))
            } else {
                None
            };
            let fat_arrow_token: Token![=>] = content.parse()?;

            let (body, ends_with_brace) = if content.peek(token::Brace) {
                let arm_content;
                let _arm_brace = braced!(arm_content in content);
                let nodes = parse_element_list(&arm_content)?;
                (MatchArmBody::Block(nodes), true)
            } else {
                let elem: UiElement = content.parse()?;
                let has_trailing_brace = match &elem {
                    UiElement::If(_) | UiElement::Match(_) | UiElement::For(_) => true,
                    UiElement::Component(comp) => comp.children.is_some(),
                };
                (MatchArmBody::Single(Box::new(elem)), has_trailing_brace)
            };

            if content.peek(Token![,]) {
                let _comma: Token![,] = content.parse()?;
            } else if !content.is_empty() && !ends_with_brace {
                return Err(content.error("expected `,` after match arm"));
            }

            arms.push(MatchArm {
                attrs,
                pat,
                guard,
                fat_arrow_token,
                body,
            });
        }

        Ok(Self {
            match_token,
            expr,
            arms,
        })
    }
}

impl Parse for ForNode {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let for_token: Token![for] = input.parse()?;
        let pat = Pat::parse_single(input)?;
        let in_token: Token![in] = input.parse()?;
        let iter = Expr::parse_without_eager_brace(input)?;

        let content;
        let _brace_token = braced!(content in input);
        let body = parse_element_list(&content)?;

        Ok(Self {
            for_token,
            pat,
            in_token,
            iter,
            body,
        })
    }
}

impl Parse for ComponentNode {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let path = parse_component_path(input)?;

        let mut paren_token = None;
        let mut positional_args = Vec::new();
        let mut props = Vec::new();
        let mut key: Option<KeyArg> = None;

        if input.peek(token::Paren) {
            let content;
            paren_token = Some(parenthesized!(content in input));

            let mut seen_named = false;
            let mut seen_prop_names: Vec<Ident> = Vec::new();

            while !content.is_empty() {
                if is_named_prop(&content) {
                    seen_named = true;
                    let name: Ident = content.parse()?;
                    let _colon: Token![:] = content.parse()?;
                    let value: Expr = content.parse()?;

                    if name == "key" {
                        if key.is_some() {
                            return Err(syn::Error::new(
                                name.span(),
                                "duplicate `key` property on component",
                            ));
                        }
                        key = Some(KeyArg { name, value });
                    } else {
                        if seen_prop_names.iter().any(|prev| prev == &name) {
                            return Err(syn::Error::new(
                                name.span(),
                                format!("duplicate property `{name}` on component"),
                            ));
                        }
                        seen_prop_names.push(name.clone());
                        props.push(PropArg { name, value });
                    }
                } else {
                    let expr: Expr = content.parse()?;
                    if seen_named {
                        return Err(syn::Error::new_spanned(
                            expr,
                            "positional arguments must appear before named properties",
                        ));
                    }
                    positional_args.push(expr);
                }

                if !content.is_empty() {
                    let _comma: Token![,] = content.parse()?;
                }
            }
        }

        let children = if input.peek(token::Brace) {
            let content;
            let brace_token = braced!(content in input);

            if props.iter().any(|prop| prop.name == "children") {
                return Err(syn::Error::new(
                    brace_token.span.open(),
                    "cannot specify both a `children` property and a `{ ... }` children block",
                ));
            }

            let child_nodes = parse_element_list(&content)?;

            Some(ChildrenBlock {
                brace_token,
                children: child_nodes,
            })
        } else {
            None
        };

        Ok(Self {
            path,
            paren_token,
            positional_args,
            props,
            key,
            children,
        })
    }
}

/// Parses a component type path such as `Column`, `nyrui_core::layout::Row`,
/// `crate::widgets::Badge`, `DisplayItem::<u32>`, or `DisplayItem<u32>`.
///
/// Unlike `syn::Path::parse`, this never consumes `(...)` as parenthesized generic arguments
/// (like `Fn(...)`), and normalizes `<T>` angle brackets to turbofish `::<T>` so the path can
/// be emitted directly in expression position as `#path::new(...)`.
fn parse_component_path(input: ParseStream<'_>) -> Result<Path> {
    let leading_colon: Option<Token![::]> = input.parse()?;
    let mut segments: Punctuated<PathSegment, Token![::]> = Punctuated::new();

    loop {
        let is_prefix_kw =
            input.peek(Token![crate]) || input.peek(Token![self]) || input.peek(Token![super]);

        let ident = if is_prefix_kw {
            Ident::parse_any(input)?
        } else if input.peek(Ident) {
            input.parse::<Ident>()?
        } else {
            return Err(input.error("expected component name, `if`, `match`, or `for`"));
        };

        let arguments = if is_turbofish_start(input) {
            PathArguments::AngleBracketed(AngleBracketedGenericArguments::parse_turbofish(input)?)
        } else if input.peek(Token![<]) {
            let mut angle: AngleBracketedGenericArguments = input.parse()?;
            angle.colon2_token = Some(Token![::](angle.lt_token.span));
            PathArguments::AngleBracketed(angle)
        } else {
            PathArguments::None
        };

        segments.push_value(PathSegment { ident, arguments });

        if input.peek(Token![::]) {
            let punct: Token![::] = input.parse()?;
            segments.push_punct(punct);
        } else {
            if is_prefix_kw {
                if let Some(last) = segments.last() {
                    return Err(syn::Error::new(
                        last.ident.span(),
                        "expected component name after path prefix",
                    ));
                }
            }
            break;
        }
    }

    Ok(Path {
        leading_colon,
        segments,
    })
}

/// Returns `true` if the next tokens form `::<` (turbofish generic arguments).
fn is_turbofish_start(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<Token![::]>().is_ok() && fork.peek(Token![<])
}

/// Returns `true` if the next argument in `(...)` starts with `<ident>:` (single colon,
/// distinguishing named properties like `spacing: 1` from paths like `Direction::Horizontal`).
fn is_named_prop(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    if fork.parse::<Ident>().is_err() {
        return false;
    }
    !fork.peek(Token![::]) && fork.peek(Token![:])
}
