//! Implementation of the `ui!` declarative macro (**RFC-0001 §5.1**).

mod ast;
mod codegen;
mod parse;

use ast::UiRoot;

use proc_macro2::TokenStream;
use syn::Result;

/// Parses and expands a `ui! { ... }` token stream into a span-preserving builder chain
/// evaluating to `::nyrui_core::node::UiNode`.
pub fn expand_ui(input: TokenStream) -> Result<TokenStream> {
    let root: UiRoot = syn::parse2(input)?;
    Ok(codegen::lower_root(&root))
}

#[cfg(test)]
mod tests {
    use super::*;

    use proc_macro2::{TokenStream, TokenTree};
    use std::str::FromStr;

    fn collect_ident_spans(stream: TokenStream, target: &str, out: &mut Vec<String>) {
        for tt in stream {
            match tt {
                TokenTree::Ident(ident) if ident == target => {
                    out.push(format!("{:?}", ident.span()));
                }
                TokenTree::Group(group) => {
                    collect_ident_spans(group.stream(), target, out);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn parses_empty_single_and_multi_root_nodes() {
        let empty: UiRoot = syn::parse_str("").expect("parse empty ui!");
        assert!(empty.nodes.is_empty());

        let single: UiRoot = syn::parse_str("Spacer").expect("parse bare component");
        assert_eq!(single.nodes.len(), 1);

        let multi: UiRoot =
            syn::parse_str(r#"TextNode("A") TextNode("B", key: "b")"#).expect("parse multi root");
        assert_eq!(multi.nodes.len(), 2);
    }

    #[test]
    fn parses_positional_named_key_and_nested_children() {
        let src = r#"
            Column(spacing: 1, key: "root_col", padding: Padding::horizontal(2)) {
                TextNode("Hello", style: Style::default(), key: "greeting")
                nyrui_core::layout::Row {
                    Spacer
                    DisplayItem<u32>(value: 7u32)
                    DisplayItem::<String>(value: "ok")
                }
            }
        "#;

        let root: UiRoot = syn::parse_str(src).expect("parse nested ui!");
        assert_eq!(root.nodes.len(), 1);

        let ast::UiElement::Component(col) = &root.nodes[0];
        assert!(col.positional_args.is_empty());
        assert_eq!(col.props.len(), 2);
        assert_eq!(col.props[0].name, "spacing");
        assert_eq!(col.props[1].name, "padding");
        assert_eq!(
            col.key.as_ref().map(|k| k.name.to_string()).as_deref(),
            Some("key")
        );

        let children = col.children.as_ref().expect("column children");
        assert_eq!(children.children.len(), 2);

        let ast::UiElement::Component(text) = &children.children[0];
        assert_eq!(text.positional_args.len(), 1);
        assert_eq!(text.props.len(), 1);
        assert_eq!(text.props[0].name, "style");
        assert!(text.key.is_some());

        let ast::UiElement::Component(row) = &children.children[1];
        assert_eq!(row.path.segments.len(), 3);
        let row_children = row.children.as_ref().expect("row children");
        assert_eq!(row_children.children.len(), 3);
    }

    #[test]
    fn parses_path_expressions_as_positional_args() {
        let src = "SplitPane(Direction::Horizontal, 0.5, divider_size: 1)";
        let root: UiRoot = syn::parse_str(src).expect("parse SplitPane with path positional arg");
        let ast::UiElement::Component(split) = &root.nodes[0];
        assert_eq!(split.positional_args.len(), 2);
        assert_eq!(split.props.len(), 1);
        assert_eq!(split.props[0].name, "divider_size");
    }

    #[test]
    fn rejects_invalid_grammar_with_clear_errors() {
        let err = syn::parse_str::<UiRoot>(r#"TextNode(style: s, "positional_after_named")"#)
            .expect_err("positional after named must fail");
        assert!(
            err.to_string()
                .contains("positional arguments must appear before named properties")
        );

        let err = syn::parse_str::<UiRoot>(r#"Badge(key: "a", label: "x", key: "b")"#)
            .expect_err("duplicate key must fail");
        assert!(err.to_string().contains("duplicate `key` property"));

        let err = syn::parse_str::<UiRoot>(r#"Column(spacing: 1, spacing: 2)"#)
            .expect_err("duplicate prop must fail");
        assert!(err.to_string().contains("duplicate property `spacing`"));

        let err = syn::parse_str::<UiRoot>(r#"Card(children: c) { Spacer }"#)
            .expect_err("both children prop and block must fail");
        assert!(
            err.to_string().contains(
                "cannot specify both a `children` property and a `{ ... }` children block"
            )
        );

        let err = syn::parse_str::<UiRoot>("self").expect_err("bare self prefix must fail");
        assert!(
            err.to_string()
                .contains("expected component name after path prefix")
        );
    }

    #[test]
    fn preserves_exact_token_spans_through_lowering() {
        let src = r#"
            Column(spacing: custom_spacing_var, key: custom_key_var) {
                TextNode(custom_pos_var, style: custom_style_var)
            }
        "#;

        let input_stream = TokenStream::from_str(src).expect("lex input");
        let output_stream = expand_ui(input_stream.clone()).expect("expand ui!");

        for ident in [
            "Column",
            "spacing",
            "custom_spacing_var",
            "custom_key_var",
            "TextNode",
            "custom_pos_var",
            "style",
            "custom_style_var",
        ] {
            let mut in_spans = Vec::new();
            let mut out_spans = Vec::new();
            collect_ident_spans(input_stream.clone(), ident, &mut in_spans);
            collect_ident_spans(output_stream.clone(), ident, &mut out_spans);
            assert_eq!(in_spans.len(), 1, "expected `{ident}` once in input stream");
            assert_eq!(
                out_spans, in_spans,
                "span for `{ident}` must be preserved identically in lowered output"
            );
        }
    }
}
