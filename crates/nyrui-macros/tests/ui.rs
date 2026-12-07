//! Integration tests verifying `ui!` macro parity with manual builder chains
//! (**RFC-0001 §3.2 and §5.1**).

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Direction, Flex, Grid, Padding, Row, ScrollArea,
    Spacer, SplitPane, Stack,
};
use nyrui_core::node::{Children, ComponentDescriptor, TextNode, UiNode};
use nyrui_core::props::SharedStr;
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{CanvasDraw, NativeWidget, RatatuiRenderer, buffer_to_string};
use nyrui_core::runtime::Runtime;
use nyrui_macros::{Props, component, ui};

use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Block;
use std::cell::Cell;
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Recursive Structural Parity Assertion Helper
// -----------------------------------------------------------------------------

fn assert_descriptor_parity(actual: &ComponentDescriptor, expected: &ComponentDescriptor) {
    assert_eq!(
        actual.type_id, expected.type_id,
        "component type_id mismatch"
    );
    assert_eq!(
        actual.type_name, expected.type_name,
        "component type_name mismatch"
    );
    assert_eq!(actual.key, expected.key, "component key mismatch");
    assert_eq!(
        actual.constraint, expected.constraint,
        "component constraint mismatch"
    );
    assert_eq!(actual.layout, expected.layout, "component layout mismatch");
    assert_eq!(actual.focus, expected.focus, "component focus mismatch");

    match (&actual.inline_children, &expected.inline_children) {
        (Some(a), Some(e)) => {
            assert_eq!(a.len(), e.len(), "inline_children length mismatch");
            for (ac, ec) in a.iter().zip(e.iter()) {
                assert_ui_node_parity(ac, ec);
            }
        }
        (None, None) => {}
        (a, e) => panic!(
            "inline_children presence mismatch: actual={} expected={}",
            a.is_some(),
            e.is_some()
        ),
    }
}

fn assert_ui_node_parity(actual: &UiNode, expected: &UiNode) {
    match (actual, expected) {
        (UiNode::Empty, UiNode::Empty) => {}
        (UiNode::Text(a), UiNode::Text(e)) => assert_eq!(a, e, "TextNode parity mismatch"),
        (UiNode::Layout(a), UiNode::Layout(e)) => {
            assert_eq!(a.kind, e.kind, "LayoutNode kind mismatch");
            assert_eq!(a.constraint, e.constraint, "LayoutNode constraint mismatch");
            assert_eq!(a.key, e.key, "LayoutNode key mismatch");
            assert_eq!(a.focus, e.focus, "LayoutNode focus mismatch");
            assert_eq!(
                a.children.len(),
                e.children.len(),
                "LayoutNode children length mismatch"
            );
            for (ac, ec) in a.children.iter().zip(e.children.iter()) {
                assert_ui_node_parity(ac, ec);
            }
        }
        (UiNode::Component(a), UiNode::Component(e)) => assert_descriptor_parity(a, e),
        (UiNode::Fragment(a), UiNode::Fragment(e)) => {
            assert_eq!(a.len(), e.len(), "Fragment length mismatch");
            for (ac, ec) in a.iter().zip(e.iter()) {
                assert_ui_node_parity(ac, ec);
            }
        }
        (a, e) => panic!("UiNode variant mismatch:\n  actual: {a:?}\n  expected: {e:?}"),
    }
}

fn mount_ui_node(runtime: &mut Runtime, node: UiNode) -> nyrui_core::id::NodeId {
    match node {
        UiNode::Component(desc) => runtime.mount_root(desc),
        UiNode::Text(text) => runtime.mount_root(text.into_descriptor()),
        UiNode::Layout(layout) => runtime.mount_root(layout.into_descriptor()),
        UiNode::Fragment(_) | UiNode::Empty => {
            panic!("expected mountable root node (Component, Text, or Layout)")
        }
    }
}

// -----------------------------------------------------------------------------
// 1. Nested Layout Primitives & TextNode: Structural & Buffer Parity
// -----------------------------------------------------------------------------

#[test]
fn layout_tree_and_text_node_match_manual_builder_structurally_and_visually() {
    let heading_style = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD);

    let from_macro = ui! {
        Column(spacing: 1, padding: Padding::horizontal(1), flex: Flex::Start, key: "dashboard") {
            TextNode("Nyrui Dashboard", style: heading_style, constraint: Constraint::Length(1), key: "title")
            Row(spacing: 2, constraint: Constraint::Length(1)) {
                TextNode("Left", constraint: Constraint::Length(4))
                Spacer
                TextNode("Right", constraint: Constraint::Length(5))
            }
            Container(
                padding: Padding::all(0),
                alignment: Alignment::TOP_LEFT,
                width: Constraint::Length(10),
                height: Constraint::Length(1),
                constraint: Constraint::Length(1),
            ) {
                TextNode("Inside Box")
            }
        }
    };

    let from_builder = Column::new()
        .spacing(1)
        .padding(Padding::horizontal(1))
        .flex(Flex::Start)
        .with_key("dashboard")
        .child(
            TextNode::new("Nyrui Dashboard")
                .style(heading_style)
                .constraint(Constraint::Length(1))
                .with_key("title"),
        )
        .child(
            Row::new()
                .spacing(2)
                .constraint(Constraint::Length(1))
                .child(TextNode::new("Left").constraint(Constraint::Length(4)))
                .child(Spacer::new())
                .child(TextNode::new("Right").constraint(Constraint::Length(5))),
        )
        .child(
            Container::new()
                .padding(Padding::all(0))
                .alignment(Alignment::TOP_LEFT)
                .width(Constraint::Length(10))
                .height(Constraint::Length(1))
                .constraint(Constraint::Length(1))
                .child(TextNode::new("Inside Box")),
        )
        .into_node();

    assert_ui_node_parity(&from_macro, &from_builder);

    // Render both trees through Runtime + RatatuiRenderer and compare cell-for-cell.
    let renderer = RatatuiRenderer::new();

    let mut rt_macro = Runtime::new();
    let root_macro = mount_ui_node(&mut rt_macro, from_macro);
    let buf_macro = renderer
        .render_to_buffer(&mut rt_macro, root_macro, 24, 6)
        .expect("render macro tree");

    let mut rt_builder = Runtime::new();
    let root_builder = mount_ui_node(&mut rt_builder, from_builder);
    let buf_builder = renderer
        .render_to_buffer(&mut rt_builder, root_builder, 24, 6)
        .expect("render builder tree");

    assert_eq!(buf_macro, buf_builder);
    assert!(buffer_to_string(&buf_macro).contains("Nyrui Dashboard"));
    assert!(buffer_to_string(&buf_macro).contains("Inside Box"));
}

#[test]
fn stack_grid_and_scroll_area_match_manual_builders() {
    let from_macro = ui! {
        Stack(clear_background: true, padding: Padding::all(1), key: "overlay") {
            Grid(
                rows: [Constraint::Length(1), Constraint::Length(1)],
                columns: [Constraint::Length(6), Constraint::Length(6)],
                spacing: 1,
            ) {
                TextNode("R0C0")
                TextNode("R0C1")
                TextNode("R1C0")
                TextNode("R1C1")
            }
            ScrollArea(content_width: 40, content_height: 20, horizontal_scroll: false, key: "scroll") {
                TextNode("Scrolled Content")
            }
        }
    };

    let from_builder = Stack::new()
        .clear_background(true)
        .padding(Padding::all(1))
        .with_key("overlay")
        .child(
            Grid::new()
                .rows([Constraint::Length(1), Constraint::Length(1)])
                .columns([Constraint::Length(6), Constraint::Length(6)])
                .spacing(1)
                .child(TextNode::new("R0C0"))
                .child(TextNode::new("R0C1"))
                .child(TextNode::new("R1C0"))
                .child(TextNode::new("R1C1")),
        )
        .child(
            ScrollArea::new()
                .content_width(40)
                .content_height(20)
                .horizontal_scroll(false)
                .with_key("scroll")
                .child(TextNode::new("Scrolled Content")),
        )
        .into_node();

    assert_ui_node_parity(&from_macro, &from_builder);
}

// -----------------------------------------------------------------------------
// 2. Positional Arguments (Single & Multi), NativeWidget, CanvasDraw & Custom Builders
// -----------------------------------------------------------------------------

#[test]
fn split_pane_multi_positional_and_nested_ui_props_match_builder() {
    let from_macro = ui! {
        SplitPane(
            Direction::Horizontal,
            0.5,
            divider_size: 1,
            min_ratio: 0.2,
            max_ratio: 0.8,
            first: ui! { TextNode("Left Pane") },
            second: ui! { TextNode("Right Pane") },
            key: "main_split",
        )
    };

    let from_builder = SplitPane::new(Direction::Horizontal, 0.5)
        .divider_size(1)
        .min_ratio(0.2)
        .max_ratio(0.8)
        .first(TextNode::new("Left Pane"))
        .second(TextNode::new("Right Pane"))
        .with_key("main_split")
        .into_node();

    assert_ui_node_parity(&from_macro, &from_builder);

    let renderer = RatatuiRenderer::new();
    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 21, 1)
        .expect("render macro split pane");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 21, 1)
        .expect("render builder split pane");

    assert_eq!(buf_a, buf_b);
}

#[test]
fn native_widget_and_canvas_draw_positional_lowering_matches_builders() {
    let drawn_macro = Rc::new(Cell::new(false));
    let dm = drawn_macro.clone();

    let from_macro = ui! {
        Column {
            NativeWidget(
                Block::bordered().title("CPU"),
                constraint: Constraint::Length(3),
                key: "cpu_block",
            )
            CanvasDraw(
                move |frame, area| {
                    dm.set(true);
                    frame.render_widget(Block::bordered().title("Draw"), area);
                },
                constraint: Constraint::Length(3),
                key: "custom_draw",
            )
        }
    };

    let drawn_builder = Rc::new(Cell::new(false));
    let db = drawn_builder.clone();

    let from_builder = Column::new()
        .child(
            NativeWidget::new(Block::bordered().title("CPU"))
                .constraint(Constraint::Length(3))
                .with_key("cpu_block"),
        )
        .child(
            CanvasDraw::new(move |frame, area| {
                db.set(true);
                frame.render_widget(Block::bordered().title("Draw"), area);
            })
            .constraint(Constraint::Length(3))
            .with_key("custom_draw"),
        )
        .into_node();

    assert_ui_node_parity(&from_macro, &from_builder);

    let renderer = RatatuiRenderer::new();
    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 12, 6)
        .expect("render macro native widgets");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 12, 6)
        .expect("render builder native widgets");

    assert!(drawn_macro.get());
    assert!(drawn_builder.get());
    assert_eq!(buf_a, buf_b);
}

// -----------------------------------------------------------------------------
// 3. `#[component]` Functional Components, Generics, Qualified Paths & Children Slots
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum BadgeKind {
    #[default]
    Info,
    Success,
    Danger,
}

#[component]
pub fn Badge(
    label: SharedStr,
    #[prop(default)] kind: BadgeKind,
    #[prop(default = false)] muted: bool,
) -> UiNode {
    let prefix = if muted { "(muted) " } else { "" };
    ui! {
        TextNode(format!("{prefix}[{kind:?}] {label}"))
    }
}

#[component]
pub fn Divider() -> UiNode {
    ui! { TextNode("--------") }
}

#[component]
pub fn DisplayItem<T: Clone + PartialEq + std::fmt::Display + 'static>(
    value: T,
    #[prop(default = SharedStr::from("* "))] prefix: SharedStr,
) -> UiNode {
    ui! { TextNode(format!("{prefix}{value}")) }
}

struct Card {
    title: Option<SharedStr>,
    children: Children,
}

impl Card {
    fn new() -> Self {
        Self {
            title: None,
            children: Children::new(),
        }
    }

    fn title(mut self, title: impl Into<SharedStr>) -> Self {
        self.title = Some(title.into());
        self
    }

    fn children(mut self, children: impl Into<Children>) -> Self {
        self.children = children.into();
        self
    }

    fn into_node(self) -> UiNode {
        let title = self.title.unwrap_or_else(|| SharedStr::from("Untitled"));
        Column::new()
            .child(TextNode::new(format!("== {title} ==")).constraint(Constraint::Length(1)))
            .children(self.children)
            .into_node()
    }
}

struct OptionalPanel {
    children: Children,
}

impl OptionalPanel {
    fn new() -> Self {
        Self {
            children: Children::new(),
        }
    }

    fn children(mut self, children: impl Into<Children>) -> Self {
        self.children = children.into();
        self
    }

    fn into_node(self) -> UiNode {
        Column::new().children(self.children).into_node()
    }
}

#[component]
pub fn ReactiveLabel(count: Signal<i32>, ctx: &RenderContext<Self>) -> UiNode {
    let v = count.get(ctx);
    ui! { TextNode(format!("Count={v}")) }
}

mod scoped {
    use super::*;

    #[component]
    pub fn Pill(text: SharedStr) -> UiNode {
        ui! { TextNode(format!("<{text}>")) }
    }
}

#[test]
fn functional_components_generics_paths_and_children_slots_match_builders() {
    let is_active = true;

    let from_macro = ui! {
        nyrui_core::layout::Column {
            Badge(label: "Online", kind: BadgeKind::Success, muted: !is_active, key: "b1")
            Divider
            Divider()
            DisplayItem::<u32>(value: 7u32)
            DisplayItem<u32>(value: 9u32, prefix: "# ")
            self::scoped::Pill(text: "Scoped")
            Card(title: "Details") {
                TextNode("Line 1", constraint: Constraint::Length(1))
                TextNode("Line 2", constraint: Constraint::Length(1))
            }
            OptionalPanel {}
            OptionalPanel {
                TextNode("Inside Panel", constraint: Constraint::Length(1))
            }
        }
    };

    let from_builder = Column::new()
        .child(
            Badge::builder()
                .label("Online")
                .kind(BadgeKind::Success)
                .muted(!is_active)
                .into_node()
                .with_key("b1"),
        )
        .child(Divider::builder().into_node())
        .child(Divider::builder().into_node())
        .child(DisplayItem::<u32>::builder().value(7u32).into_node())
        .child(
            DisplayItem::<u32>::builder()
                .value(9u32)
                .prefix("# ")
                .into_node(),
        )
        .child(self::scoped::Pill::builder().text("Scoped").into_node())
        .child(
            Card::new()
                .title("Details")
                .children(
                    Children::new()
                        .push_child(
                            TextNode::new("Line 1")
                                .constraint(Constraint::Length(1))
                                .into_node()
                                .with_positional_index(0),
                        )
                        .push_child(
                            TextNode::new("Line 2")
                                .constraint(Constraint::Length(1))
                                .into_node()
                                .with_positional_index(1),
                        ),
                )
                .into_node(),
        )
        .child(OptionalPanel::new().children(Children::new()).into_node())
        .child(
            OptionalPanel::new()
                .children(
                    Children::new().push_child(
                        TextNode::new("Inside Panel")
                            .constraint(Constraint::Length(1))
                            .into_node()
                            .with_positional_index(0),
                    ),
                )
                .into_node(),
        )
        .into_node();

    assert_ui_node_parity(&from_macro, &from_builder);

    // Verify rendered output parity across all mounted functional components.
    let renderer = RatatuiRenderer::new();

    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 24, 14)
        .expect("render macro functional tree");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 24, 14)
        .expect("render builder functional tree");

    assert_eq!(buf_a, buf_b);
    let rendered = buffer_to_string(&buf_a);
    assert!(rendered.contains("[Success] Online"));
    assert!(rendered.contains("--------"));
    assert!(rendered.contains("* 7"));
    assert!(rendered.contains("# 9"));
    assert!(rendered.contains("<Scoped>"));
    assert!(rendered.contains("== Details =="));
}

#[test]
fn reactive_component_inside_ui_tracks_signal_updates() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let count = runtime.reactive_graph.create_signal(10);

    let root_node = ui! {
        Column {
            ReactiveLabel(count: count, key: "counter")
        }
    };
    let root = mount_ui_node(&mut runtime, root_node);

    let buf1 = renderer
        .render_to_buffer(&mut runtime, root, 16, 1)
        .expect("initial reactive render");
    assert_eq!(buffer_to_string(&buf1).trim_end(), "Count=10");

    count.set(&runtime, 99);
    runtime.flush();

    let buf2 = renderer
        .render_to_buffer(&mut runtime, root, 16, 1)
        .expect("updated reactive render");
    assert_eq!(buffer_to_string(&buf2).trim_end(), "Count=99");
}

// -----------------------------------------------------------------------------
// 4. Keys & Stateful Reconciliation Preservation
// -----------------------------------------------------------------------------

#[derive(Props, Clone, Debug, PartialEq)]
struct StatefulCounterProps {
    pub label: SharedStr,
}

struct StatefulCounter {
    mount_seq: usize,
}

thread_local! {
    static NEXT_MOUNT_SEQ: Cell<usize> = const { Cell::new(0) };
}

impl StatefulCounter {
    #[allow(clippy::new_ret_no_self)]
    fn new() -> StatefulCounterBuilder {
        StatefulCounterBuilder {
            inner: StatefulCounterProps::builder(),
        }
    }
}

struct StatefulCounterBuilder {
    inner: StatefulCounterPropsBuilder<__StatefulCounterPropsBuilderUnset>,
}

struct StatefulCounterReadyBuilder {
    inner: StatefulCounterPropsBuilder<SharedStr>,
}

impl StatefulCounterBuilder {
    fn label(self, value: impl Into<SharedStr>) -> StatefulCounterReadyBuilder {
        StatefulCounterReadyBuilder {
            inner: self.inner.label(value),
        }
    }
}

impl StatefulCounterReadyBuilder {
    fn into_node(self) -> UiNode {
        UiNode::component_of::<StatefulCounter>(self.inner.build())
    }
}

impl Component for StatefulCounter {
    type Props = StatefulCounterProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let seq = NEXT_MOUNT_SEQ.with(|c| {
            let v = c.get() + 1;
            c.set(v);
            v
        });
        Self { mount_seq: seq }
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        ui! {
            TextNode(format!("{}:#{}", props.label, self.mount_seq))
        }
    }
}

#[derive(Props, Clone)]
struct ReorderHostProps {
    pub reversed: Signal<bool>,
}

struct ReorderHost;

impl Component for ReorderHost {
    type Props = ReorderHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        if props.reversed.get(ctx) {
            ui! {
                Column {
                    StatefulCounter(key: 2u64, label: "Second")
                    StatefulCounter(label: "First", key: 1u64)
                }
            }
        } else {
            ui! {
                Column {
                    StatefulCounter(key: 1u64, label: "First")
                    StatefulCounter(label: "Second", key: 2u64)
                }
            }
        }
    }
}

#[test]
fn keys_in_ui_macro_preserve_stateful_component_instances_across_reorders() {
    NEXT_MOUNT_SEQ.with(|c| c.set(0));

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let reversed = runtime.reactive_graph.create_signal(false);

    let host = runtime.mount_root(ComponentDescriptor::of::<ReorderHost>(
        ReorderHostProps::builder().reversed(reversed).build(),
        NodeKey::explicit("host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let initial_children = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(initial_children.len(), 2);

    let buf1 = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("render initial order");
    let text1 = buffer_to_string(&buf1);
    let lines1: Vec<&str> = text1.lines().map(str::trim_end).collect();
    assert_eq!(lines1, vec!["First:#1", "Second:#2"]);

    // Flip order: keys 1 and 2 must move without remounting (mount_seq stays #1 and #2).
    reversed.set(&runtime, true);
    runtime.flush();

    let reordered_children = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(
        reordered_children,
        vec![initial_children[1], initial_children[0]]
    );

    let buf2 = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("render reversed order");
    let text2 = buffer_to_string(&buf2);
    let lines2: Vec<&str> = text2.lines().map(str::trim_end).collect();
    assert_eq!(lines2, vec!["Second:#2", "First:#1"]);
}

#[test]
fn supports_all_key_types_and_key_positions() {
    let owned_key = String::from("owned");
    let shared_key = SharedStr::from("shared");

    let node = ui! {
        Column(key: 10u64, spacing: 1) {
            Spacer(key: -5i32)
            Spacer(key: "static_str")
            Spacer(key: owned_key)
            Spacer(key: shared_key)
            Spacer(key: 7usize)
        }
    };

    assert_eq!(node.key(), Some(&NodeKey::Explicit(Key::U64(10))));
    if let UiNode::Layout(layout) = node {
        // Also exercises > 4 children (`Children::with_capacity`)
        assert_eq!(layout.children.len(), 5);
        assert_eq!(
            layout.children[0].key(),
            Some(&NodeKey::Explicit(Key::I64(-5)))
        );
        assert_eq!(
            layout.children[1].key(),
            Some(&NodeKey::Explicit(Key::StaticStr("static_str")))
        );
        assert_eq!(
            layout.children[2].key(),
            Some(&NodeKey::Explicit(Key::from(String::from("owned"))))
        );
        assert_eq!(
            layout.children[3].key(),
            Some(&NodeKey::Explicit(Key::StaticStr("shared")))
        );
        assert_eq!(
            layout.children[4].key(),
            Some(&NodeKey::Explicit(Key::U64(7)))
        );
    } else {
        panic!("expected Layout node");
    }
}

// -----------------------------------------------------------------------------
// 5. Empty, Multi-Root Fragments, Trailing Commas, and Raw Identifier Props
// -----------------------------------------------------------------------------

#[test]
fn empty_and_multi_root_fragments_match_manual_ui_nodes() {
    let empty_macro = ui! {};
    assert_ui_node_parity(&empty_macro, &UiNode::empty());

    let fragment_macro = ui! {
        TextNode("First",)
        TextNode("Second", key: "second_item",)
        Spacer
    };

    let fragment_manual = UiNode::fragment([
        TextNode::new("First").into_node().with_positional_index(0),
        TextNode::new("Second").into_node().with_key("second_item"),
        Spacer::new().into_node().with_positional_index(2),
    ]);

    assert_ui_node_parity(&fragment_macro, &fragment_manual);
}

#[test]
fn raw_identifier_props_including_r_key_pass_through_to_builder() {
    struct RawPropWidget {
        kind: SharedStr,
        prop_key: SharedStr,
    }

    impl RawPropWidget {
        fn new() -> Self {
            Self {
                kind: SharedStr::from(""),
                prop_key: SharedStr::from(""),
            }
        }

        fn r#type(mut self, value: impl Into<SharedStr>) -> Self {
            self.kind = value.into();
            self
        }

        fn r#key(mut self, value: impl Into<SharedStr>) -> Self {
            self.prop_key = value.into();
            self
        }

        fn into_node(self) -> UiNode {
            UiNode::text(format!("type={},key={}", self.kind, self.prop_key))
        }
    }

    let from_macro = ui! {
        RawPropWidget(r#type: "primary", r#key: "value_prop", key: "reconcile_key")
    };
    let from_builder = RawPropWidget::new()
        .r#type("primary")
        .r#key("value_prop")
        .into_node()
        .with_key("reconcile_key");

    assert_ui_node_parity(&from_macro, &from_builder);
}
