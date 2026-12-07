//! Deterministic `syn` parser for the `ui!` grammar (**RFC-0001 §5.1**).

use crate::ui::ast::{ChildrenBlock, ComponentNode, KeyArg, PropArg, UiElement, UiRoot};

use syn::{
    AngleBracketedGenericArguments, Expr, Ident, Path, PathArguments, PathSegment, Result, Token,
    braced,
    ext::IdentExt,
    parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    token,
};

impl Parse for UiRoot {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut nodes = Vec::new();
        while !input.is_empty() {
            nodes.push(input.parse()?);
        }
        Ok(Self { nodes })
    }
}

impl Parse for UiElement {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse::<ComponentNode>().map(Self::Component)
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

            let mut child_nodes = Vec::new();
            while !content.is_empty() {
                child_nodes.push(content.parse()?);
            }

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
            return Err(input.error("expected component name"));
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
