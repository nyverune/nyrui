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
    codegen::lower_root(&root)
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

        let ast::UiElement::Component(col) = &root.nodes[0] else {
            panic!("expected Column component");
        };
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

        let ast::UiElement::Component(text) = &children.children[0] else {
            panic!("expected TextNode component");
        };
        assert_eq!(text.positional_args.len(), 1);
        assert_eq!(text.props.len(), 1);
        assert_eq!(text.props[0].name, "style");
        assert!(text.key.is_some());

        let ast::UiElement::Component(row) = &children.children[1] else {
            panic!("expected Row component");
        };
        assert_eq!(row.path.segments.len(), 3);
        let row_children = row.children.as_ref().expect("row children");
        assert_eq!(row_children.children.len(), 3);
    }

    #[test]
    fn parses_path_expressions_as_positional_args() {
        let src = "SplitPane(Direction::Horizontal, 0.5, divider_size: 1)";
        let root: UiRoot = syn::parse_str(src).expect("parse SplitPane with path positional arg");
        let ast::UiElement::Component(split) = &root.nodes[0] else {
            panic!("expected SplitPane component");
        };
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

    fn collect_with_scope_literals(stream: TokenStream, out: &mut Vec<String>) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        for (i, tt) in tokens.iter().enumerate() {
            match tt {
                TokenTree::Ident(ident) if ident == "with_scope" => {
                    if let Some(TokenTree::Group(group)) = tokens.get(i + 1) {
                        out.push(group.stream().to_string());
                    }
                }
                TokenTree::Group(group) => {
                    collect_with_scope_literals(group.stream(), out);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn parses_if_else_if_else_match_and_for_ast() {
        let src = r#"
            Column {
                if cond_a {
                    TextNode("A")
                } else if let Some(v) = opt_val {
                    TextNode(v)
                } else {
                    TextNode("Fallback")
                }

                match mode {
                    Mode::Edit | Mode::Create => {
                        TextNode("Editing")
                        Spacer
                    }
                    Mode::Preview(n) if n > 0 => TextNode("Positive"),
                    Mode::Preview(_) => {}
                }

                for (idx, item) in items.iter().enumerate() {
                    Row(key: idx) {
                        TextNode(item.clone())
                    }
                }
            }
        "#;

        let root: UiRoot = syn::parse_str(src).expect("parse control flow ui!");
        assert_eq!(root.nodes.len(), 1);
        let ast::UiElement::Component(col) = &root.nodes[0] else {
            panic!("expected root Column");
        };
        let children = col.children.as_ref().expect("column children");
        assert_eq!(children.children.len(), 3);
        assert!(matches!(children.children[0], ast::UiElement::If(_)));
        assert!(matches!(children.children[1], ast::UiElement::Match(_)));
        assert!(matches!(children.children[2], ast::UiElement::For(_)));
    }

    #[test]
    fn assigns_distinct_compile_time_scopes_to_all_conditional_branches() {
        let src = r#"
            Column {
                if a {
                    Input(label: "if_then")
                } else if b {
                    Input(label: "else_if")
                } else {
                    Input(label: "else")
                }

                match state {
                    0 => { Input(label: "arm0") }
                    1 => Input(label: "arm1"),
                    _ => { Input(label: "arm2") }
                }

                for x in items {
                    Input(label: x)
                }
            }
        "#;

        let input_stream = TokenStream::from_str(src).expect("lex control flow");
        let output_stream = expand_ui(input_stream).expect("expand control flow");

        let mut scopes = Vec::new();
        collect_with_scope_literals(output_stream, &mut scopes);

        assert_eq!(
            scopes,
            vec!["1u16", "2u16", "3u16", "4u16", "5u16", "6u16", "7u16"]
        );
    }

    #[test]
    fn preserves_spans_on_control_flow_expressions_and_patterns() {
        let src = r#"
            Column {
                if my_cond_var {
                    TextNode("yes")
                }
                match my_match_var {
                    my_pat_binding if my_guard_var => {
                        TextNode(my_pat_binding)
                    }
                    _ => {}
                }
                for my_loop_item in my_iter_source {
                    TextNode(my_loop_item)
                }
            }
        "#;

        let input_stream = TokenStream::from_str(src).expect("lex input");
        let output_stream = expand_ui(input_stream.clone()).expect("expand ui!");

        for ident in [
            "my_cond_var",
            "my_match_var",
            "my_guard_var",
            "my_iter_source",
        ] {
            let mut in_spans = Vec::new();
            let mut out_spans = Vec::new();
            collect_ident_spans(input_stream.clone(), ident, &mut in_spans);
            collect_ident_spans(output_stream.clone(), ident, &mut out_spans);
            assert_eq!(in_spans.len(), 1);
            assert_eq!(
                out_spans, in_spans,
                "span for `{ident}` must be preserved identically"
            );
        }
    }

    #[test]
    fn rejects_missing_comma_after_unbraced_match_arm() {
        let src = r#"
            match mode {
                0 => TextNode("zero")
                1 => TextNode("one")
            }
        "#;
        let err = syn::parse_str::<UiRoot>(src).expect_err("missing comma in match arm must fail");
        assert!(err.to_string().contains("expected `,` after match arm"));
    }

    #[test]
    fn parses_named_scoped_and_mixed_default_slot_ast() {
        let src = r#"
            Card(title: "Mixed") {
                slot header {
                    TextNode("Header")
                }
                TextNode("Default Child")
                slot row |item: &RowData| {
                    Row {
                        TextNode(item.name.clone())
                    }
                }
                slot badge move |tag| {
                    TextNode(tag.clone())
                }
            }
        "#;

        let root: UiRoot = syn::parse_str(src).expect("parse mixed slots");
        let ast::UiElement::Component(card) = &root.nodes[0] else {
            panic!("expected Card component");
        };
        let block = card.children.as_ref().expect("card body");
        assert_eq!(block.children.len(), 1);
        assert_eq!(block.slots.len(), 3);
        assert_eq!(block.slots[0].name, "header");
        assert!(block.slots[0].scoped.is_none());
        assert_eq!(block.slots[1].name, "row");
        assert_eq!(
            block.slots[1].scoped.as_ref().map(|s| s.params.len()),
            Some(1)
        );
        assert_eq!(block.slots[2].name, "badge");
        assert_eq!(
            block.slots[2].scoped.as_ref().map(|s| s.params.len()),
            Some(1)
        );
    }

    #[test]
    fn slot_only_component_omits_children_call_and_preserves_spans() {
        let src = r#"
            DataTable(rows: my_rows) {
                slot header {
                    TextNode(my_header_title)
                }
                slot row |my_item: &MyRowData| {
                    TextNode(my_item.label)
                }
            }
        "#;

        let input_stream = TokenStream::from_str(src).expect("lex slot ui!");
        let output_stream = expand_ui(input_stream.clone()).expect("expand slot ui!");
        let rendered = output_stream.to_string();

        assert!(
            !rendered.contains(". children ("),
            "slot-only component body must not emit `.children(...)`: {rendered}"
        );
        assert!(rendered.contains("slot_header"));
        assert!(rendered.contains("slot_row"));
        assert!(rendered.contains("SlotFn :: new"));

        // Verify spans on slot names transfer to `slot_<name>` identifiers, and scoped params/body
        // preserve their exact input spans.
        let mut header_in = Vec::new();
        let mut header_out = Vec::new();
        collect_ident_spans(input_stream.clone(), "header", &mut header_in);
        collect_ident_spans(output_stream.clone(), "slot_header", &mut header_out);
        assert_eq!(header_in.len(), 1);
        assert_eq!(header_out, header_in);

        let mut row_in = Vec::new();
        let mut row_out = Vec::new();
        collect_ident_spans(input_stream.clone(), "row", &mut row_in);
        collect_ident_spans(output_stream.clone(), "slot_row", &mut row_out);
        assert_eq!(row_in.len(), 1);
        assert_eq!(row_out, row_in);

        for ident in ["my_header_title", "my_item", "MyRowData"] {
            let mut in_spans = Vec::new();
            let mut out_spans = Vec::new();
            collect_ident_spans(input_stream.clone(), ident, &mut in_spans);
            collect_ident_spans(output_stream.clone(), ident, &mut out_spans);
            assert_eq!(out_spans, in_spans, "span mismatch for `{ident}`");
        }
    }

    #[test]
    fn rejects_invalid_slot_declarations() {
        let err = syn::parse_str::<UiRoot>(
            r#"Dialog { slot header { TextNode("A") } slot header { TextNode("B") } }"#,
        )
        .expect_err("duplicate slot must fail");
        assert!(err.to_string().contains("duplicate slot `header`"));

        let err =
            syn::parse_str::<UiRoot>(r#"Dialog(slot_header: h) { slot header { TextNode("B") } }"#)
                .expect_err("conflicting prop and slot must fail");
        assert!(
            err.to_string()
                .contains("cannot specify both property `slot_header` and `slot header`")
        );

        let err = syn::parse_str::<UiRoot>(r#"slot header { TextNode("Top") }"#)
            .expect_err("top-level slot must fail");
        assert!(
            err.to_string().contains(
                "slots can only be declared directly inside a component's `{ ... }` body"
            )
        );

        let err = syn::parse_str::<UiRoot>(
            r#"Column { if cond { slot header { TextNode("Nested") } } }"#,
        )
        .expect_err("slot inside control flow must fail");
        assert!(
            err.to_string().contains(
                "slots can only be declared directly inside a component's `{ ... }` body"
            )
        );
    }
}
