//! Headless `TestBackend` integration tests for `VirtualList`, `DataTable`, `Tabs`,
//! `TreeView`, and `StatusBar`.

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::events::{
    KeyCode, KeyEvent, KeyModifiers, KeyResolveContext, KeyScope, Keymap, MouseButton, MouseEvent,
    MouseEventKind, UiEvent,
};
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, SlotFn, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::renderer::RatatuiRenderer;
use nyrui_core::runtime::Runtime;
use nyrui_widgets::{
    DataTable, DataTableMsg, KeyHint, SortDirection, SortState, StatusBar, TabItem, TableColumn,
    Tabs, TreeNode, TreeView, VirtualList, VirtualListMsg, hints_from_keymap,
};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::widgets::Paragraph;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowLabelProps(SharedStr);

impl Props for RowLabelProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

#[derive(Debug)]
struct RowLabelComponent;

impl Component for RowLabelComponent {
    type Props = RowLabelProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::empty()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if !area.is_empty() {
            frame.render_widget(Paragraph::new(props.0.as_str()), area);
        }
    }
}

fn row_label(text: impl Into<SharedStr>, key: u64) -> UiNode {
    let mut desc = ComponentDescriptor::of::<RowLabelComponent>(
        RowLabelProps(text.into()),
        NodeKey::Explicit(key.into()),
    );
    desc.constraint = Some(Constraint::Length(1));
    UiNode::Component(desc)
}

fn key_event(code: KeyCode) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn mouse_click(col: u16, row: u16) -> UiEvent {
    UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn buffer_lines(buf: &Buffer) -> Vec<String> {
    let area = *buf.area();
    let mut out = Vec::with_capacity(usize::from(area.height));
    for y in area.y..area.y + area.height {
        let mut line = String::new();
        for x in area.x..area.x + area.width {
            if let Some(cell) = buf.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        out.push(line.trim_end().to_string());
    }
    out
}

fn render_frame(rt: &mut Runtime, root: NodeId, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    rt.layout(root, area);
    rt.flush();
    let renderer = RatatuiRenderer::new();
    match renderer.render_to_buffer(rt, root, width, height) {
        Ok(buf) => buf,
        Err(e) => panic!("render_to_buffer failed: {e}"),
    }
}

// ---------------------------------------------------------------------------
// 1. VirtualList — 10,000-item viewport virtualization + keyboard navigation
// ---------------------------------------------------------------------------

#[test]
fn virtual_list_mounts_only_visible_viewport_items_for_10000_slice() {
    let items: Rc<[usize]> = (0..10_000usize).collect::<Vec<_>>().into();
    let template_calls = Rc::new(Cell::new(0usize));
    let selected_log: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let activated_log: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));

    let calls_ref = Rc::clone(&template_calls);
    let sel_ref = Rc::clone(&selected_log);
    let act_ref = Rc::clone(&activated_log);

    let list_desc = VirtualList::new(
        items,
        SlotFn::new(move |item: &usize| {
            calls_ref.set(calls_ref.get() + 1);
            row_label(format!("Item #{item:05}"), *item as u64)
        }),
    )
    .on_select(Callback::new(move |idx| sel_ref.borrow_mut().push(idx)))
    .on_activate(Callback::new(move |idx| act_ref.borrow_mut().push(idx)))
    .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(list_desc);
    assert!(rt.focus_node(root).is_ok());

    // Render in a 40x10 viewport (10 visible rows out of 10,000).
    let buf = render_frame(&mut rt, root, 40, 10);
    let lines = buffer_lines(&buf);

    // Arena must contain ONLY the VirtualList + Column container + 10 visible row nodes!
    // Definitely NOT 10,000 nodes.
    assert!(
        rt.arena.len() <= 15,
        "expected <= 15 mounted nodes for 10-row viewport over 10,000 items, got {}",
        rt.arena.len()
    );
    assert_eq!(
        template_calls.get(),
        10,
        "row_template should only be invoked for the 10 visible rows on initial viewport render"
    );
    assert_eq!(lines[0], "Item #00000");
    assert_eq!(lines[9], "Item #00009");

    // PageDown advances selection by viewport page (10 rows) -> Item #00010.
    template_calls.set(0);
    rt.handle_event(root, &key_event(KeyCode::PageDown));
    let buf = render_frame(&mut rt, root, 40, 10);
    let lines = buffer_lines(&buf);
    assert!(
        rt.arena.len() <= 15,
        "arena must remain bounded after PageDown, got {}",
        rt.arena.len()
    );
    assert_eq!(template_calls.get(), 10);
    assert_eq!(lines[0], "Item #00001");
    assert_eq!(lines[9], "Item #00010");

    // End jumps all the way to item #9999 while keeping only 10 mounted rows!
    template_calls.set(0);
    rt.handle_event(root, &key_event(KeyCode::End));
    let buf = render_frame(&mut rt, root, 40, 10);
    let lines = buffer_lines(&buf);
    assert!(
        rt.arena.len() <= 15,
        "arena must remain bounded at End of 10,000 items, got {}",
        rt.arena.len()
    );
    assert_eq!(template_calls.get(), 10);
    assert_eq!(lines[0], "Item #09990");
    assert_eq!(lines[9], "Item #09999");

    // Enter activates item #9999.
    rt.handle_event(root, &key_event(KeyCode::Enter));
    assert_eq!(*activated_log.borrow(), vec![9999]);

    // Up moves to 9998; Home jumps back to 0.
    rt.handle_event(root, &key_event(KeyCode::Up));
    rt.handle_event(root, &key_event(KeyCode::Home));
    let buf = render_frame(&mut rt, root, 40, 10);
    let lines = buffer_lines(&buf);
    assert!(rt.arena.len() <= 15);
    assert_eq!(lines[0], "Item #00000");
    assert_eq!(lines[9], "Item #00009");

    // Imperative message Select(5000) scrolls cleanly to 5000.
    rt.send_message(root, VirtualListMsg::Select(5000));
    let buf = render_frame(&mut rt, root, 40, 10);
    let lines = buffer_lines(&buf);
    assert!(rt.arena.len() <= 15);
    assert!(
        lines.iter().any(|l| l == "Item #05000"),
        "expected Item #05000 in visible viewport, got {lines:?}"
    );
    assert_eq!(*selected_log.borrow(), vec![10, 9999, 9998, 0, 5000]);
}

// ---------------------------------------------------------------------------
// 2. DataTable — sorting, keyboard/mouse nav, and SlotFn<T> row templates
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ServiceRow {
    id: u64,
    name: &'static str,
    latency_ms: u32,
}

#[test]
fn data_table_supports_sorting_keyboard_navigation_and_header_clicks() {
    let rows: Rc<[ServiceRow]> = vec![
        ServiceRow {
            id: 1,
            name: "zeta",
            latency_ms: 42,
        },
        ServiceRow {
            id: 2,
            name: "alpha",
            latency_ms: 120,
        },
        ServiceRow {
            id: 3,
            name: "mid",
            latency_ms: 15,
        },
    ]
    .into();

    let activated: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let act_ref = Rc::clone(&activated);

    let table = DataTable::new(rows)
        .column(
            TableColumn::new("name", "Service", Constraint::Length(12))
                .accessor(|r: &ServiceRow| SharedStr::from(r.name))
                .sort_by_key(|r: &ServiceRow| r.name),
        )
        .column(
            TableColumn::new("latency", "Latency", Constraint::Length(12))
                .accessor(|r: &ServiceRow| SharedStr::from(format!("{}ms", r.latency_ms)))
                .sort_by_key(|r: &ServiceRow| r.latency_ms),
        )
        .on_activate(Callback::new(move |orig_idx| {
            act_ref.borrow_mut().push(orig_idx);
        }))
        .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(table);
    assert!(rt.focus_node(root).is_ok());

    // Initial unsorted order: zeta, alpha, mid.
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert!(lines[0].contains("Service") && lines[0].contains("Latency"));
    assert!(lines[1].contains("zeta"));
    assert!(lines[2].contains("alpha"));
    assert!(lines[3].contains("mid"));

    // Click column 0 header ("Service") -> ascending: alpha, mid, zeta.
    rt.handle_event(root, &mouse_click(2, 0));
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert!(
        lines[0].contains("Service ▲"),
        "expected ascending indicator, got {:?}",
        lines[0]
    );
    assert!(lines[1].contains("alpha"));
    assert!(lines[2].contains("mid"));
    assert!(lines[3].contains("zeta"));

    // Click column 0 header again -> descending: zeta, mid, alpha.
    rt.handle_event(root, &mouse_click(2, 0));
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert!(
        lines[0].contains("Service ▼"),
        "expected descending indicator, got {:?}",
        lines[0]
    );
    assert!(lines[1].contains("zeta"));
    assert!(lines[2].contains("mid"));
    assert!(lines[3].contains("alpha"));

    // Sort by latency ascending via imperative message -> mid (15ms), zeta (42ms), alpha (120ms).
    rt.send_message(
        root,
        DataTableMsg::SetSort(Some(SortState {
            column: 1,
            direction: SortDirection::Ascending,
        })),
    );
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert!(lines[0].contains("Latency ▲"));
    assert!(lines[1].contains("mid"));
    assert!(lines[2].contains("zeta"));
    assert!(lines[3].contains("alpha"));

    // Down selects row 1 (which is original row index 0: "zeta"), Enter emits original index 0.
    rt.handle_event(root, &key_event(KeyCode::Down));
    rt.handle_event(root, &key_event(KeyCode::Enter));
    assert_eq!(*activated.borrow(), vec![0]);
}

#[test]
fn data_table_virtualizes_custom_slot_fn_row_templates() {
    let rows: Rc<[ServiceRow]> = (0..1_000u64)
        .map(|i| ServiceRow {
            id: i,
            name: "svc",
            latency_ms: i as u32,
        })
        .collect::<Vec<_>>()
        .into();

    let table = DataTable::new(rows)
        .column(
            TableColumn::new("id", "ID", Constraint::Fill(1)).sort_by_key(|r: &ServiceRow| r.id),
        )
        .row_template(SlotFn::new(|r: &ServiceRow| {
            row_label(format!("CustomRow #{}", r.id), r.id)
        }))
        .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(table);
    assert!(rt.focus_node(root).is_ok());

    // 6 rows tall = 1 header + 5 visible data rows out of 1,000.
    let buf = render_frame(&mut rt, root, 30, 6);
    let lines = buffer_lines(&buf);
    assert!(
        rt.arena.len() <= 10,
        "DataTable custom row_template must virtualize rows, got {} arena nodes",
        rt.arena.len()
    );
    assert!(lines[0].contains("ID"));
    assert_eq!(lines[1], "CustomRow #0");
    assert_eq!(lines[5], "CustomRow #4");

    // End jumps to the bottom 5 rows while staying virtualized.
    rt.handle_event(root, &key_event(KeyCode::End));
    let buf = render_frame(&mut rt, root, 30, 6);
    let lines = buffer_lines(&buf);
    assert!(rt.arena.len() <= 10);
    assert_eq!(lines[1], "CustomRow #995");
    assert_eq!(lines[5], "CustomRow #999");
}

// ---------------------------------------------------------------------------
// 3. Tabs — keyboard, disabled skipping, and mouse click switching
// ---------------------------------------------------------------------------

#[test]
fn tabs_supports_keyboard_disabled_skip_and_mouse_switching() {
    let changes: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_ref = Rc::clone(&changes);

    let tabs = Tabs::new()
        .push_tab(TabItem::new("overview", "Overview"))
        .push_tab(TabItem::new("locked", "Locked").disabled(true))
        .push_tab(TabItem::new("logs", "Logs").badge("3"))
        .on_change(Callback::new(move |idx| changes_ref.borrow_mut().push(idx)))
        .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(tabs);
    assert!(rt.focus_node(root).is_ok());

    let buf = render_frame(&mut rt, root, 40, 1);
    let lines = buffer_lines(&buf);
    assert!(lines[0].contains("Overview"));
    assert!(lines[0].contains("Locked"));
    assert!(lines[0].contains("Logs (3)"));

    // Right skips disabled tab 1 ("Locked") and lands on tab 2 ("Logs").
    rt.handle_event(root, &key_event(KeyCode::Right));
    assert_eq!(*changes.borrow(), vec![2]);

    // Home jumps back to tab 0.
    rt.handle_event(root, &key_event(KeyCode::Home));
    assert_eq!(*changes.borrow(), vec![2, 0]);

    // Digit '3' jumps directly to tab index 2 ("Logs").
    rt.handle_event(root, &key_event(KeyCode::Char('3')));
    assert_eq!(*changes.borrow(), vec![2, 0, 2]);

    // Mouse click on "Overview" (col 2, row 0) switches back to tab 0.
    rt.handle_event(root, &mouse_click(2, 0));
    assert_eq!(*changes.borrow(), vec![2, 0, 2, 0]);
}

// ---------------------------------------------------------------------------
// 4. TreeView — expand/collapse, parent jump, leaf activation, mouse toggle
// ---------------------------------------------------------------------------

#[test]
fn tree_view_expands_collapses_and_activates_leaves() {
    let roots = vec![
        TreeNode::new("crates", "crates", ()).children(vec![
            TreeNode::new("core", "nyrui-core", ()),
            TreeNode::new("widgets", "nyrui-widgets", ()),
        ]),
        TreeNode::new("cargo", "Cargo.toml", ()),
    ];

    let activated: Rc<RefCell<Vec<SharedStr>>> = Rc::new(RefCell::new(Vec::new()));
    let act_ref = Rc::clone(&activated);

    let tree = TreeView::new()
        .roots(roots)
        .on_activate(Callback::new(move |id| act_ref.borrow_mut().push(id)))
        .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(tree);
    assert!(rt.focus_node(root).is_ok());

    // Initially collapsed: 2 visible rows ("▸ crates", "• Cargo.toml").
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert_eq!(lines[0], "▸ crates");
    assert_eq!(lines[1], "• Cargo.toml");
    assert_eq!(lines[2], "");

    // Right expands "crates" -> children become visible.
    rt.handle_event(root, &key_event(KeyCode::Right));
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert_eq!(lines[0], "▾ crates");
    assert_eq!(lines[1], "  • nyrui-core");
    assert_eq!(lines[2], "  • nyrui-widgets");
    assert_eq!(lines[3], "• Cargo.toml");

    // Down twice -> selects "nyrui-widgets" (id "widgets"); Enter activates leaf.
    rt.handle_event(root, &key_event(KeyCode::Down));
    rt.handle_event(root, &key_event(KeyCode::Down));
    rt.handle_event(root, &key_event(KeyCode::Enter));
    assert_eq!(*activated.borrow(), vec![SharedStr::from("widgets")]);

    // Left on a leaf jumps focus back to parent ("crates"), second Left collapses it.
    rt.handle_event(root, &key_event(KeyCode::Left));
    rt.handle_event(root, &key_event(KeyCode::Left));
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert_eq!(lines[0], "▸ crates");
    assert_eq!(lines[1], "• Cargo.toml");

    // Mouse click on the glyph at (0, 0) toggles "crates" open again.
    rt.handle_event(root, &mouse_click(0, 0));
    let buf = render_frame(&mut rt, root, 30, 5);
    let lines = buffer_lines(&buf);
    assert_eq!(lines[0], "▾ crates");
    assert_eq!(lines[1], "  • nyrui-core");
}

// ---------------------------------------------------------------------------
// 5. StatusBar — contextual Keymap hints & text-editing suppression
// ---------------------------------------------------------------------------

#[test]
fn status_bar_displays_contextual_keymap_hints_and_respects_text_suppression() {
    let keymap: Keymap<&'static str> = Keymap::new()
        .bind_in(KeyScope::Global, "ctrl+p", "Palette")
        .bind_in(KeyScope::Global, "q", "Quit")
        .bind_in(KeyScope::View("identities"), "q", "Close View")
        .bind_in(KeyScope::View("identities"), "n", "New Identity")
        .bind_in(KeyScope::Overlay, "esc", "Dismiss");

    // Normal mode on "identities" view: View's "q" overrides Global's "q"; Overlay's "esc" inactive.
    let normal_ctx = KeyResolveContext {
        active_view: Some("identities"),
        has_overlay: false,
        has_component: false,
        is_editing_text: false,
    };
    let normal_hints = hints_from_keymap(&keymap, normal_ctx, |label| SharedStr::from(*label));
    assert!(normal_hints.contains(&KeyHint {
        chord: SharedStr::from("q"),
        label: SharedStr::from("Close View"),
        scope: KeyScope::View("identities"),
    }));
    assert!(
        normal_hints
            .iter()
            .any(|h| h.chord == "n" && h.label == "New Identity")
    );
    assert!(
        normal_hints
            .iter()
            .any(|h| h.chord == "Ctrl+P" && h.label == "Palette")
    );
    assert!(!normal_hints.iter().any(|h| h.chord == "Esc"));

    // Editing text inside an overlay: unmodified printable View/Global hints ("q", "n") are
    // suppressed while "Ctrl+P" and Overlay "Esc" remain active!
    let editing_ctx = KeyResolveContext {
        active_view: Some("identities"),
        has_overlay: true,
        has_component: false,
        is_editing_text: true,
    };
    let editing_hints = hints_from_keymap(&keymap, editing_ctx, |label| SharedStr::from(*label));
    assert!(
        !editing_hints
            .iter()
            .any(|h| h.chord == "q" || h.chord == "n")
    );
    assert!(
        editing_hints
            .iter()
            .any(|h| h.chord == "Esc" && h.label == "Dismiss")
    );
    assert!(
        editing_hints
            .iter()
            .any(|h| h.chord == "Ctrl+P" && h.label == "Palette")
    );

    // Render StatusBar into a 70x1 TestBackend buffer and verify left, hints, and right output.
    let bar = StatusBar::new()
        .left("IDENTITIES")
        .from_keymap(&keymap, normal_ctx, |label| SharedStr::from(*label))
        .right("v0.1")
        .into_descriptor();

    let mut rt = Runtime::new();
    let root = rt.mount_root(bar);
    let buf = render_frame(&mut rt, root, 70, 1);
    let lines = buffer_lines(&buf);
    let row = &lines[0];
    assert!(row.contains("IDENTITIES"), "missing left status: {row:?}");
    assert!(row.contains("Ctrl+P"), "missing Ctrl+P hint: {row:?}");
    assert!(row.contains("Palette"), "missing Palette label: {row:?}");
    assert!(
        row.contains("Close View"),
        "missing overridden View hint: {row:?}"
    );
    assert!(row.ends_with("v0.1"), "missing right status: {row:?}");
}
