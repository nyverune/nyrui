//! Headless `TestBackend` integration tests for `Panel`, `Divider`, centered/transparent
//! `StatusBar`, and cyclic `wrap_around` navigation on `DataTable` and `VirtualList`.

use nyrui_core::callback::Callback;
use nyrui_core::events::{KeyCode, KeyEvent, KeyModifiers, UiEvent};
use nyrui_core::layout::{Column, Constraint, Padding};
use nyrui_core::node::{SlotFn, TextNode, UiNode};
use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;
use nyrui_widgets::{DataTable, Divider, Panel, PanelVariant, StatusBar, TableColumn, VirtualList};

use std::cell::Cell;
use std::rc::Rc;

fn key_event(code: KeyCode) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, KeyModifiers::NONE))
}

#[test]
fn panel_renders_border_titles_padding_and_nested_children() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Panel::new()
            .title("Nysh")
            .title_right("v0.2.0")
            .padding(Padding::symmetric(1, 2))
            .child(
                Column::new()
                    .child_with(Constraint::Length(1), TextNode::new("SSH Identities"))
                    .child(Divider::new())
                    .child(
                        Panel::new()
                            .title("Details: personal")
                            .constraint(Constraint::Min(3))
                            .padding(Padding::symmetric(0, 1))
                            .child(TextNode::new("Type: ed25519")),
                    ),
            )
            .into_descriptor(),
    );
    runtime.flush();

    let buf = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 50, 12)
        .expect("render panel");
    let text = buffer_to_string(&buf);

    // Outer frame titles & corners
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].contains("Nysh"),
        "top border should contain left title:\n{text}"
    );
    assert!(
        lines[0].contains("v0.2.0"),
        "top border should contain right title:\n{text}"
    );
    // Inner padding: row 1 is top padding (border at row 0 + padding 1 => text at row 2)
    assert!(
        lines[2].contains("SSH Identities"),
        "child should respect border + top padding (row 2):\n{text}"
    );
    // Nested panel and divider
    assert!(
        text.contains("Details: personal"),
        "nested panel title missing:\n{text}"
    );
    assert!(
        text.contains("Type: ed25519"),
        "nested panel body missing:\n{text}"
    );
}

#[test]
fn panel_danger_variant_and_centered_title_react_to_theme() {
    let mut runtime = Runtime::new();
    let theme_dark = Theme::dark();
    let theme_light = Theme::light();
    runtime.set_theme(theme_dark.clone());

    let root = runtime.mount_root(
        Panel::new()
            .danger()
            .title_centered("Confirm Delete")
            .child(TextNode::new("Remove alias?"))
            .into_descriptor(),
    );
    runtime.flush();

    let buf_dark = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 36, 6)
        .expect("render dark modal");
    assert!(buffer_to_string(&buf_dark).contains("Confirm Delete"));
    assert!(buffer_to_string(&buf_dark).contains("Remove alias?"));
    assert_eq!(
        buf_dark.cell((0, 0)).expect("top-left cell").fg,
        theme_dark.palette.danger
    );
    assert_eq!(
        buf_dark.cell((1, 1)).expect("inner cell").bg,
        theme_dark.palette.bg_primary
    );

    // Switching theme at runtime must re-theme the panel without dropping children.
    runtime.set_theme(theme_light.clone());
    runtime.flush();

    let buf_light = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 36, 6)
        .expect("render light modal");
    assert!(buffer_to_string(&buf_light).contains("Confirm Delete"));
    assert!(buffer_to_string(&buf_light).contains("Remove alias?"));
    assert_eq!(
        buf_light.cell((0, 0)).expect("top-left cell").fg,
        theme_light.palette.danger
    );
    assert_eq!(
        buf_light.cell((1, 1)).expect("inner cell").bg,
        theme_light.palette.bg_primary
    );
}

#[test]
fn panel_variants_and_divider_with_label_render_cleanly() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .child(
                Panel::new()
                    .variant(PanelVariant::Focused)
                    .title("Active")
                    .constraint(Constraint::Length(3))
                    .child(TextNode::new("Body")),
            )
            .child(Divider::new().label("Section"))
            .child(
                Panel::new().constraint(Constraint::Length(3)).child(
                    StatusBar::new()
                        .centered(true)
                        .transparent(true)
                        .hint("[n]", "New")
                        .hint("[q]", "Quit"),
                ),
            )
            .into_descriptor(),
    );
    runtime.flush();

    let buf = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 44, 7)
        .expect("render column");
    let text = buffer_to_string(&buf);
    let lines: Vec<&str> = text.lines().collect();

    assert!(
        lines[3].contains("Section"),
        "divider label missing:\n{text}"
    );
    // Centered status bar inside 3-row panel sits on row 5, indented from left border.
    let status_row = lines[5];
    assert!(
        status_row.contains("[n] New") && status_row.contains("[q] Quit"),
        "{text}"
    );
    let hint_pos = status_row.find("[n]").expect("hint start");
    assert!(
        hint_pos > 4,
        "centered status bar should be indented inside panel, got pos {hint_pos}:\n{text}"
    );
}

#[test]
fn data_table_wrap_around_cycles_between_first_and_last_rows() {
    let selected = Rc::new(Cell::new(0usize));
    let selected_cb = Rc::clone(&selected);

    let items: Vec<String> = vec!["alpha".into(), "beta".into(), "gamma".into()];
    let columns = vec![
        TableColumn::new("name", "Name", Constraint::Fill(1))
            .accessor(|s: &String| nyrui_core::props::SharedStr::from(s.clone())),
    ];

    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        DataTable::new(items)
            .columns(columns)
            .wrap_around(true)
            .on_select(Callback::new(move |idx| selected_cb.set(idx)))
            .into_descriptor(),
    );
    runtime.flush();
    let _ = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 30, 8)
        .expect("initial render");
    runtime.focus_next();

    // Up from 0 wraps to last (2).
    runtime.handle_event(root, &key_event(KeyCode::Up));
    runtime.flush();
    assert_eq!(selected.get(), 2);

    // Down from last (2) wraps back to 0.
    runtime.handle_event(root, &key_event(KeyCode::Down));
    runtime.flush();
    assert_eq!(selected.get(), 0);

    // Step through 0 -> 1 -> 2 -> 0.
    runtime.handle_event(root, &key_event(KeyCode::Down));
    runtime.flush();
    assert_eq!(selected.get(), 1);
    runtime.handle_event(root, &key_event(KeyCode::Down));
    runtime.flush();
    assert_eq!(selected.get(), 2);
    runtime.handle_event(root, &key_event(KeyCode::Down));
    runtime.flush();
    assert_eq!(selected.get(), 0);
}

#[test]
fn virtual_list_wrap_around_cycles_between_first_and_last_items() {
    let selected = Rc::new(Cell::new(0usize));
    let selected_cb = Rc::clone(&selected);

    let items: Vec<String> = vec!["one".into(), "two".into(), "three".into()];
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        VirtualList::new(
            items,
            SlotFn::new(|item: &String| UiNode::text(item.clone())),
        )
        .wrap_around(true)
        .on_select(Callback::new(move |idx| selected_cb.set(idx)))
        .into_descriptor(),
    );
    runtime.flush();
    let _ = RatatuiRenderer::new()
        .render_to_buffer(&mut runtime, root, 30, 6)
        .expect("initial render");
    runtime.focus_next();

    // Up from 0 wraps to 2.
    runtime.handle_event(root, &key_event(KeyCode::Up));
    runtime.flush();
    assert_eq!(selected.get(), 2);

    // Down from 2 wraps to 0.
    runtime.handle_event(root, &key_event(KeyCode::Down));
    runtime.flush();
    assert_eq!(selected.get(), 0);
}
