//! Integration tests verifying `ui!` macro parity with manual builder chains
//! (**RFC-0001 §3.2 and §5.1**).

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Direction, Flex, Grid, Padding, Row, ScrollArea,
    Spacer, SplitPane, Stack,
};
use nyrui_core::node::{Children, ComponentDescriptor, SlotFn, TextNode, UiNode};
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

// -----------------------------------------------------------------------------
// 6. Control Flow: `if`/`else`, `match`, `for` & Compile-Time Branch Scope Isolation
// -----------------------------------------------------------------------------

#[derive(Props, Clone, Debug, PartialEq)]
struct TrackedInputProps {
    pub label: SharedStr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LifecycleEvent {
    Mount { instance_id: usize, label: String },
    Unmount { instance_id: usize, label: String },
}

#[derive(Default)]
struct LifecycleLog {
    next_id: Cell<usize>,
    events: std::cell::RefCell<Vec<LifecycleEvent>>,
}

impl LifecycleLog {
    fn next_instance_id(&self) -> usize {
        let id = self.next_id.get() + 1;
        self.next_id.set(id);
        id
    }

    fn record(&self, event: LifecycleEvent) {
        self.events.borrow_mut().push(event);
    }

    fn take_events(&self) -> Vec<LifecycleEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

thread_local! {
    static TRACKED_LOG: LifecycleLog = LifecycleLog::default();
}

fn reset_tracked_log() {
    TRACKED_LOG.with(|log| {
        log.next_id.set(0);
        log.events.borrow_mut().clear();
    });
}

fn take_tracked_events() -> Vec<LifecycleEvent> {
    TRACKED_LOG.with(LifecycleLog::take_events)
}

#[derive(Copy, Clone, Debug)]
struct BumpEdits(u32);

struct TrackedInput {
    instance_id: usize,
    label: SharedStr,
    edits: u32,
}

impl TrackedInput {
    #[allow(clippy::new_ret_no_self)]
    fn new() -> TrackedInputBuilder {
        TrackedInputBuilder {
            inner: TrackedInputProps::builder(),
        }
    }
}

struct TrackedInputBuilder {
    inner: TrackedInputPropsBuilder<__TrackedInputPropsBuilderUnset>,
}

struct TrackedInputReadyBuilder {
    inner: TrackedInputPropsBuilder<SharedStr>,
}

impl TrackedInputBuilder {
    fn label(self, value: impl Into<SharedStr>) -> TrackedInputReadyBuilder {
        TrackedInputReadyBuilder {
            inner: self.inner.label(value),
        }
    }
}

impl TrackedInputReadyBuilder {
    fn into_node(self) -> UiNode {
        UiNode::component_of::<TrackedInput>(self.inner.build())
    }
}

impl Component for TrackedInput {
    type Props = TrackedInputProps;
    type Message = BumpEdits;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let instance_id = TRACKED_LOG.with(LifecycleLog::next_instance_id);
        Self {
            instance_id,
            label: props.label.clone(),
            edits: 0,
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        if self.label != new_props.label {
            self.label = new_props.label.clone();
            ShouldRender::Yes
        } else {
            ShouldRender::No
        }
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        self.edits += msg.0;
        ShouldRender::Yes
    }

    fn on_mount(&mut self, _ctx: &mut ComponentContext<Self>) {
        TRACKED_LOG.with(|log| {
            log.record(LifecycleEvent::Mount {
                instance_id: self.instance_id,
                label: self.label.as_str().to_owned(),
            });
        });
    }

    fn on_unmount(&mut self, _ctx: &mut ComponentContext<Self>) {
        TRACKED_LOG.with(|log| {
            log.record(LifecycleEvent::Unmount {
                instance_id: self.instance_id,
                label: self.label.as_str().to_owned(),
            });
        });
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        ui! {
            TextNode(format!("{}#{}[{}]", props.label, self.instance_id, self.edits))
        }
    }
}

#[derive(Props, Clone)]
struct IfElseSwitchHostProps {
    pub editing: Signal<bool>,
    pub shared_key: bool,
}

struct IfElseSwitchHost;

impl Component for IfElseSwitchHost {
    type Props = IfElseSwitchHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let editing = props.editing.get(ctx);
        if props.shared_key {
            ui! {
                Column {
                    if editing {
                        TrackedInput(key: "shared", label: "Edit")
                    } else {
                        TrackedInput(key: "shared", label: "View")
                    }
                }
            }
        } else {
            ui! {
                Column {
                    if editing {
                        TrackedInput(label: "Edit")
                    } else {
                        TrackedInput(label: "View")
                    }
                }
            }
        }
    }
}

#[test]
fn if_else_branches_with_identical_component_types_do_not_alias_state() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let editing = runtime.reactive_graph.create_signal(true);

    let host = runtime.mount_root(ComponentDescriptor::of::<IfElseSwitchHost>(
        IfElseSwitchHostProps::builder()
            .editing(editing)
            .shared_key(false)
            .build(),
        NodeKey::explicit("host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let edit_input_id = runtime.arena.get(col_id).expect("col").children[0];
    assert_eq!(
        take_tracked_events(),
        vec![LifecycleEvent::Mount {
            instance_id: 1,
            label: String::from("Edit"),
        }]
    );

    // Mutate local state on the `if` branch instance (edits = 5).
    runtime.send_message(edit_input_id, BumpEdits(5));
    runtime.invalidate(edit_input_id);
    runtime.flush();

    let buf_edit = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render edit branch");
    assert_eq!(buffer_to_string(&buf_edit).trim_end(), "Edit#1[5]");

    // Switch to `else` branch containing the exact same `TrackedInput` component type:
    // distinct compile-time `scope: u16` must unmount #1 and mount a fresh instance #2 with edits=0.
    editing.set(&runtime, false);
    runtime.flush();

    let view_input_id = runtime.arena.get(col_id).expect("col").children[0];
    assert_ne!(
        edit_input_id, view_input_id,
        "switching if/else branches must not reuse positional component NodeId"
    );
    assert!(
        !runtime.arena.contains(edit_input_id),
        "previous branch instance must be unmounted"
    );
    assert_eq!(
        take_tracked_events(),
        vec![
            LifecycleEvent::Mount {
                instance_id: 2,
                label: String::from("View"),
            },
            LifecycleEvent::Unmount {
                instance_id: 1,
                label: String::from("Edit"),
            },
        ]
    );

    let buf_view = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render view branch");
    assert_eq!(buffer_to_string(&buf_view).trim_end(), "View#2[0]");

    // Switching back to `if` mounts a fresh instance #3 rather than reviving stale state.
    editing.set(&runtime, true);
    runtime.flush();

    let edit_input_id_2 = runtime.arena.get(col_id).expect("col").children[0];
    assert_ne!(edit_input_id_2, view_input_id);
    assert_ne!(edit_input_id_2, edit_input_id);
    let buf_edit_2 = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render remounted edit branch");
    assert_eq!(buffer_to_string(&buf_edit_2).trim_end(), "Edit#3[0]");
}

#[test]
fn explicit_shared_key_across_if_else_branches_intentionally_preserves_state() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let editing = runtime.reactive_graph.create_signal(true);

    let host = runtime.mount_root(ComponentDescriptor::of::<IfElseSwitchHost>(
        IfElseSwitchHostProps::builder()
            .editing(editing)
            .shared_key(true)
            .build(),
        NodeKey::explicit("host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let shared_id = runtime.arena.get(col_id).expect("col").children[0];
    runtime.send_message(shared_id, BumpEdits(7));
    runtime.flush();

    // Switching branches with an explicit shared `key: "shared"` preserves instance & local edits.
    editing.set(&runtime, false);
    runtime.flush();

    let after_id = runtime.arena.get(col_id).expect("col").children[0];
    assert_eq!(shared_id, after_id);
    let buf = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render shared key branch");
    assert_eq!(buffer_to_string(&buf).trim_end(), "View#1[7]");
}

#[derive(Props, Clone)]
struct TopLevelIfHostProps {
    pub flag: Signal<bool>,
}

struct TopLevelIfHost;

impl Component for TopLevelIfHost {
    type Props = TopLevelIfHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let flag = props.flag.get(ctx);
        ui! {
            if flag {
                TrackedInput(label: "Same")
            } else {
                TrackedInput(label: "Same")
            }
        }
    }
}

#[test]
fn top_level_if_else_with_identical_props_does_not_alias_state() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let flag = runtime.reactive_graph.create_signal(true);

    let host = runtime.mount_root(ComponentDescriptor::of::<TopLevelIfHost>(
        TopLevelIfHostProps::builder().flag(flag).build(),
        NodeKey::explicit("host"),
    ));

    let first_id = runtime.arena.get(host).expect("host").children[0];
    runtime.send_message(first_id, BumpEdits(3));
    runtime.invalidate(first_id);
    runtime.flush();

    let buf1 = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render first");
    assert_eq!(buffer_to_string(&buf1).trim_end(), "Same#1[3]");

    // Even with identical component type AND identical props, switching branches remounts cleanly.
    flag.set(&runtime, false);
    runtime.flush();

    let second_id = runtime.arena.get(host).expect("host").children[0];
    assert_ne!(first_id, second_id);
    let buf2 = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render second");
    assert_eq!(buffer_to_string(&buf2).trim_end(), "Same#2[0]");
}

#[derive(Props, Clone)]
struct OptionalBannerHostProps {
    pub show_banner: Signal<bool>,
    pub user: Signal<Option<SharedStr>>,
}

struct OptionalBannerHost;

impl Component for OptionalBannerHost {
    type Props = OptionalBannerHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let show_banner = props.show_banner.get(ctx);
        let user = props.user.get(ctx);
        ui! {
            Column {
                if show_banner {
                    TextNode("Banner 1")
                    TextNode("Banner 2")
                }
                if let Some(name) = user {
                    TextNode(format!("Hi {name}"))
                } else if show_banner {
                    TextNode("Guest Banner")
                } else {
                    TextNode("Guest")
                }
                TrackedInput(label: "Footer")
            }
        }
    }
}

#[test]
fn if_without_else_and_else_if_let_preserve_following_sibling_state() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let show_banner = runtime.reactive_graph.create_signal(true);
    let user = runtime
        .reactive_graph
        .create_signal(Some(SharedStr::from("Ada")));

    let host = runtime.mount_root(ComponentDescriptor::of::<OptionalBannerHost>(
        OptionalBannerHostProps::builder()
            .show_banner(show_banner)
            .user(user)
            .build(),
        NodeKey::explicit("host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let footer_id = *runtime
        .arena
        .get(col_id)
        .expect("col")
        .children
        .last()
        .expect("footer");

    runtime.send_message(footer_id, BumpEdits(4));
    runtime.invalidate(footer_id);
    runtime.flush();

    let buf1 = renderer
        .render_to_buffer(&mut runtime, host, 16, 4)
        .expect("render with banner");
    let text1 = buffer_to_string(&buf1);
    let lines1: Vec<&str> = text1.lines().map(str::trim_end).collect();
    assert_eq!(
        lines1,
        vec!["Banner 1", "Banner 2", "Hi Ada", "Footer#1[4]"]
    );

    // Toggle banner off & clear user: Footer must keep its exact NodeId and edits=4.
    runtime.batch(|cx| {
        show_banner.set(cx, false);
        user.set(cx, None);
    });

    let footer_id_after = *runtime
        .arena
        .get(col_id)
        .expect("col")
        .children
        .last()
        .expect("footer after toggle");
    assert_eq!(
        footer_id, footer_id_after,
        "sibling after optional `if` must preserve NodeId and state"
    );

    let buf2 = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("render without banner");
    let text2 = buffer_to_string(&buf2);
    let lines2: Vec<&str> = text2.lines().map(str::trim_end).collect();
    assert_eq!(lines2, vec!["Guest", "Footer#1[4]"]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ViewMode {
    Edit,
    Create,
    Inspect(i32),
    Hidden,
}

#[derive(Props, Clone)]
struct MatchHostProps {
    pub mode: Signal<ViewMode>,
}

struct MatchHost;

impl Component for MatchHost {
    type Props = MatchHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let mode = props.mode.get(ctx);
        ui! {
            Column {
                match mode {
                    ViewMode::Edit | ViewMode::Create => {
                        TrackedInput(label: "Editor")
                    }
                    ViewMode::Inspect(n) if n > 0 => TrackedInput(label: "Inspector"),
                    ViewMode::Inspect(_) => {
                        TextNode("Empty Inspect")
                        TextNode("Details")
                    }
                    ViewMode::Hidden => {}
                }
            }
        }
    }
}

#[test]
fn match_arms_isolate_branch_scopes_and_support_guards_or_patterns_and_empty_arms() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let mode = runtime.reactive_graph.create_signal(ViewMode::Edit);

    let host = runtime.mount_root(ComponentDescriptor::of::<MatchHost>(
        MatchHostProps::builder().mode(mode).build(),
        NodeKey::explicit("match_host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let editor_id = runtime.arena.get(col_id).expect("col").children[0];
    runtime.send_message(editor_id, BumpEdits(2));
    runtime.flush();

    // Switching `Edit -> Create` stays in the SAME or-pattern arm: preserves NodeId & state.
    mode.set(&runtime, ViewMode::Create);
    runtime.flush();
    assert_eq!(
        runtime.arena.get(col_id).expect("col").children[0],
        editor_id
    );

    // Switching to guarded arm `Inspect(1)` (also `TrackedInput`) must NOT alias state.
    mode.set(&runtime, ViewMode::Inspect(1));
    runtime.flush();
    let inspector_id = runtime.arena.get(col_id).expect("col").children[0];
    assert_ne!(editor_id, inspector_id);
    assert!(!runtime.arena.contains(editor_id));

    let buf_inspect = renderer
        .render_to_buffer(&mut runtime, host, 18, 1)
        .expect("render guarded match arm");
    assert_eq!(buffer_to_string(&buf_inspect).trim_end(), "Inspector#2[0]");

    // Switching to fallback `Inspect(0)` renders multi-child arm.
    mode.set(&runtime, ViewMode::Inspect(0));
    runtime.flush();
    let buf_fallback = renderer
        .render_to_buffer(&mut runtime, host, 18, 2)
        .expect("render multi-child match arm");
    let text_fallback = buffer_to_string(&buf_fallback);
    let lines: Vec<&str> = text_fallback.lines().map(str::trim_end).collect();
    assert_eq!(lines, vec!["Empty Inspect", "Details"]);

    // Switching to empty arm `Hidden => {}` unmounts all children cleanly.
    mode.set(&runtime, ViewMode::Hidden);
    runtime.flush();
    assert!(runtime.arena.get(col_id).expect("col").children.is_empty());
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListEntry {
    id: u64,
    name: SharedStr,
    active: bool,
}

#[derive(Props, Clone)]
struct ForLoopHostProps {
    pub items: Signal<Vec<ListEntry>>,
    pub keyed: bool,
}

struct ForLoopHost;

impl Component for ForLoopHost {
    type Props = ForLoopHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let items = props.items.get(ctx);
        if props.keyed {
            ui! {
                Column {
                    for entry in &items {
                        TrackedInput(key: entry.id, label: entry.name.clone())
                    }
                    TrackedInput(label: "Tail")
                }
            }
        } else {
            ui! {
                Column {
                    for entry in &items {
                        if entry.active {
                            TrackedInput(label: format!("ON:{}", entry.name))
                        } else {
                            TrackedInput(label: format!("OFF:{}", entry.name))
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn for_loop_preserves_keyed_state_on_reorder_and_keeps_following_sibling_stable() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let items = runtime.reactive_graph.create_signal(vec![
        ListEntry {
            id: 10,
            name: SharedStr::from("A"),
            active: true,
        },
        ListEntry {
            id: 20,
            name: SharedStr::from("B"),
            active: true,
        },
        ListEntry {
            id: 30,
            name: SharedStr::from("C"),
            active: true,
        },
    ]);

    let host = runtime.mount_root(ComponentDescriptor::of::<ForLoopHost>(
        ForLoopHostProps::builder().items(items).keyed(true).build(),
        NodeKey::explicit("for_host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let initial = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(initial.len(), 4);
    let (id_a, id_b, id_c, id_tail) = (initial[0], initial[1], initial[2], initial[3]);

    runtime.send_message(id_a, BumpEdits(1));
    runtime.send_message(id_b, BumpEdits(2));
    runtime.send_message(id_c, BumpEdits(3));
    runtime.send_message(id_tail, BumpEdits(9));
    runtime.flush();

    // Reorder `[A, B, C] -> [C, A, B]` — keyed NodeIds & edits travel with their keys.
    items.set(
        &runtime,
        vec![
            ListEntry {
                id: 30,
                name: SharedStr::from("C"),
                active: true,
            },
            ListEntry {
                id: 10,
                name: SharedStr::from("A"),
                active: true,
            },
            ListEntry {
                id: 20,
                name: SharedStr::from("B"),
                active: true,
            },
        ],
    );
    runtime.flush();

    let reordered = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(reordered, vec![id_c, id_a, id_b, id_tail]);

    let buf = renderer
        .render_to_buffer(&mut runtime, host, 16, 4)
        .expect("render reordered list");
    let text = buffer_to_string(&buf);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(lines, vec!["C#3[3]", "A#1[1]", "B#2[2]", "Tail#4[9]"]);

    // Shrink loop to empty: `Tail` sibling after the `for` loop MUST preserve NodeId & edits=9.
    items.set(&runtime, Vec::new());
    runtime.flush();
    assert_eq!(
        runtime.arena.get(col_id).expect("col").children,
        vec![id_tail]
    );

    let buf_empty = renderer
        .render_to_buffer(&mut runtime, host, 16, 1)
        .expect("render empty loop with stable tail");
    assert_eq!(buffer_to_string(&buf_empty).trim_end(), "Tail#4[9]");
}

#[test]
fn for_loop_with_nested_if_else_isolates_branch_state_per_iteration() {
    reset_tracked_log();

    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let items = runtime.reactive_graph.create_signal(vec![
        ListEntry {
            id: 1,
            name: SharedStr::from("X"),
            active: true,
        },
        ListEntry {
            id: 2,
            name: SharedStr::from("Y"),
            active: true,
        },
    ]);

    let host = runtime.mount_root(ComponentDescriptor::of::<ForLoopHost>(
        ForLoopHostProps::builder()
            .items(items)
            .keyed(false)
            .build(),
        NodeKey::explicit("nested_for_host"),
    ));

    let col_id = runtime.arena.get(host).expect("host").children[0];
    let initial = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(initial.len(), 2);
    let (id_x, id_y) = (initial[0], initial[1]);

    runtime.send_message(id_x, BumpEdits(5));
    runtime.send_message(id_y, BumpEdits(8));
    runtime.flush();

    // Flip only item 0 (`X`) from `active: true` -> `active: false`.
    // Item 0 must remount with fresh edits=0 (different branch scope), while Item 1 (`Y`)
    // preserves its exact NodeId and edits=8!
    items.set(
        &runtime,
        vec![
            ListEntry {
                id: 1,
                name: SharedStr::from("X"),
                active: false,
            },
            ListEntry {
                id: 2,
                name: SharedStr::from("Y"),
                active: true,
            },
        ],
    );
    runtime.flush();

    let updated = runtime.arena.get(col_id).expect("col").children.clone();
    assert_eq!(updated.len(), 2);
    assert_ne!(updated[0], id_x, "toggled loop item must not alias state");
    assert_eq!(updated[1], id_y, "untoggled loop item must preserve state");

    let buf = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("render nested for/if");
    let text = buffer_to_string(&buf);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(lines, vec!["OFF:X#3[0]", "ON:Y#2[8]"]);
}

#[test]
fn top_level_for_and_empty_control_flow_blocks_expand_cleanly() {
    let nums = [1u32, 2, 3];
    let frag = ui! {
        for n in nums {
            TextNode(format!("item-{n}"), key: u64::from(n))
        }
    };

    let expected = UiNode::fragment([
        TextNode::new("item-1").with_key(1u64).into_node(),
        TextNode::new("item-2").with_key(2u64).into_node(),
        TextNode::new("item-3").with_key(3u64).into_node(),
    ]);
    assert_ui_node_parity(&frag, &expected);

    let empty_if = ui! {
        if true {}
    };
    assert_ui_node_parity(&empty_if, &UiNode::empty());

    let empty_if_else = ui! {
        if false {} else {}
    };
    assert_ui_node_parity(&empty_if_else, &UiNode::empty());

    let empty_for = ui! {
        for _n in 0..3 {}
    };
    assert_ui_node_parity(&empty_for, &UiNode::empty());
}

// -----------------------------------------------------------------------------
// 7. Slots: Default, Named (`slot name { ... }`), and Scoped (`slot name |x| { ... }`)
// -----------------------------------------------------------------------------

struct Dialog {
    title: SharedStr,
    header: Option<UiNode>,
    body: Option<UiNode>,
    footer: Option<UiNode>,
}

impl Dialog {
    fn new() -> Self {
        Self {
            title: SharedStr::from(""),
            header: None,
            body: None,
            footer: None,
        }
    }

    fn title(mut self, title: impl Into<SharedStr>) -> Self {
        self.title = title.into();
        self
    }

    fn slot_header(mut self, header: impl Into<UiNode>) -> Self {
        self.header = Some(header.into());
        self
    }

    fn slot_body(mut self, body: impl Into<UiNode>) -> Self {
        self.body = Some(body.into());
        self
    }

    fn slot_footer(mut self, footer: impl Into<UiNode>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    fn into_node(self) -> UiNode {
        let mut col = Column::new().child(
            TextNode::new(format!("[Dialog: {}]", self.title)).constraint(Constraint::Length(1)),
        );
        if let Some(header) = self.header {
            col = col.child(header);
        }
        if let Some(body) = self.body {
            col = col.child(body);
        }
        if let Some(footer) = self.footer {
            col = col.child(
                Row::new()
                    .spacing(1)
                    .constraint(Constraint::Length(1))
                    .child(footer),
            );
        }
        col.into_node()
    }
}

#[test]
fn named_slots_render_with_exact_builder_parity() {
    let show_warning = true;

    let from_macro = ui! {
        Dialog(title: "Delete Identity", key: "confirm_dialog") {
            slot header {
                if show_warning {
                    TextNode("! Warning", constraint: Constraint::Length(1))
                }
            }
            slot body {
                TextNode("Delete SSH key?", constraint: Constraint::Length(1))
            }
            slot footer {
                TextNode("[Cancel]", constraint: Constraint::Length(8))
                TextNode("[Delete]", constraint: Constraint::Length(8))
            }
        }
    };

    let from_builder = Dialog::new()
        .title("Delete Identity")
        .slot_header(
            TextNode::new("! Warning")
                .constraint(Constraint::Length(1))
                .into_node()
                .with_scope(1),
        )
        .slot_body(
            TextNode::new("Delete SSH key?")
                .constraint(Constraint::Length(1))
                .into_node(),
        )
        .slot_footer(UiNode::fragment([
            TextNode::new("[Cancel]")
                .constraint(Constraint::Length(8))
                .into_node()
                .with_positional_index(0),
            TextNode::new("[Delete]")
                .constraint(Constraint::Length(8))
                .into_node()
                .with_positional_index(1),
        ]))
        .into_node()
        .with_key("confirm_dialog");

    assert_ui_node_parity(&from_macro, &from_builder);

    let renderer = RatatuiRenderer::new();

    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 28, 4)
        .expect("render macro dialog");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 28, 4)
        .expect("render builder dialog");

    assert_eq!(buf_a, buf_b);
    let text = buffer_to_string(&buf_a);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(
        lines,
        vec![
            "[Dialog: Delete Identity]",
            "! Warning",
            "Delete SSH key?",
            "[Cancel] [Delete]",
        ]
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SshIdentity {
    name: SharedStr,
    fingerprint: SharedStr,
}

#[component]
pub fn DataTable<T: Clone + 'static>(
    rows: Vec<T>,
    slot_row: SlotFn<T>,
    #[prop(optional)] slot_empty: Option<SlotFn<()>>,
) -> UiNode {
    if rows.is_empty() {
        return slot_empty.map_or_else(UiNode::empty, |empty_fn| empty_fn.render(&()));
    }

    let mut col = Column::new();
    for item in &rows {
        col = col.child(slot_row.render(item));
    }
    col.into_node()
}

#[test]
fn scoped_slots_render_typed_inferred_and_destructured_rows() {
    let identities = vec![
        SshIdentity {
            name: SharedStr::from("prod"),
            fingerprint: SharedStr::from("SHA256:aaa"),
        },
        SshIdentity {
            name: SharedStr::from("dev"),
            fingerprint: SharedStr::from("SHA256:bbb"),
        },
    ];

    // 1. Typed scoped slot matching RFC-0001 §5.3 (`slot row |identity: &SshIdentity| { ... }`)
    let from_macro = ui! {
        DataTable(rows: identities.clone(), key: "identities") {
            slot row |identity: &SshIdentity| {
                Row(spacing: 1, constraint: Constraint::Length(1)) {
                    TextNode(identity.name.clone(), constraint: Constraint::Length(5))
                    TextNode(identity.fingerprint.clone(), constraint: Constraint::Length(12))
                }
            }
        }
    };

    let from_builder = DataTable::builder()
        .rows(identities.clone())
        .slot_row(SlotFn::new(move |identity: &SshIdentity| {
            Row::new()
                .spacing(1)
                .constraint(Constraint::Length(1))
                .child(TextNode::new(identity.name.clone()).constraint(Constraint::Length(5)))
                .child(
                    TextNode::new(identity.fingerprint.clone()).constraint(Constraint::Length(12)),
                )
                .into_node()
        }))
        .into_node()
        .with_key("identities");

    let renderer = RatatuiRenderer::new();

    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 20, 2)
        .expect("render macro data table");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 20, 2)
        .expect("render builder data table");

    assert_eq!(buf_a, buf_b);
    let text = buffer_to_string(&buf_a);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(lines, vec!["prod  SHA256:aaa", "dev   SHA256:bbb"]);

    // 2. Untyped/destructured scoped slot + optional empty fallback slot
    let empty_table = ui! {
        DataTable<SshIdentity>(rows: Vec::new()) {
            slot row |SshIdentity { name, .. }: &SshIdentity| {
                TextNode(name.clone())
            }
            slot empty |_| {
                TextNode("No identities")
            }
        }
    };

    let mut rt_empty = Runtime::new();
    let root_empty = mount_ui_node(&mut rt_empty, empty_table);
    let buf_empty = renderer
        .render_to_buffer(&mut rt_empty, root_empty, 16, 1)
        .expect("render empty table fallback slot");
    assert_eq!(buffer_to_string(&buf_empty).trim_end(), "No identities");
}

struct CompositeCard {
    tags: Vec<SharedStr>,
    header: Option<UiNode>,
    children: Children,
    tag_renderer: Option<SlotFn<SharedStr>>,
    footer: Option<UiNode>,
}

impl CompositeCard {
    fn new() -> Self {
        Self {
            tags: Vec::new(),
            header: None,
            children: Children::new(),
            tag_renderer: None,
            footer: None,
        }
    }

    fn tags(mut self, tags: impl IntoIterator<Item = SharedStr>) -> Self {
        self.tags = tags.into_iter().collect();
        self
    }

    fn slot_header(mut self, header: impl Into<UiNode>) -> Self {
        self.header = Some(header.into());
        self
    }

    fn children(mut self, children: impl Into<Children>) -> Self {
        self.children = children.into();
        self
    }

    fn slot_tag(mut self, renderer: SlotFn<SharedStr>) -> Self {
        self.tag_renderer = Some(renderer);
        self
    }

    fn slot_footer(mut self, footer: impl Into<UiNode>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    fn into_node(self) -> UiNode {
        let mut col = Column::new();
        if let Some(header) = self.header {
            col = col.child(header);
        }
        col = col.children(self.children);
        if let Some(tag_fn) = self.tag_renderer {
            let mut tag_row = Row::new().spacing(1).constraint(Constraint::Length(1));
            for tag in &self.tags {
                tag_row = tag_row.child(tag_fn.render(tag));
            }
            col = col.child(tag_row);
        }
        if let Some(footer) = self.footer {
            col = col.child(footer);
        }
        col.into_node()
    }
}

#[test]
fn component_combining_default_named_and_scoped_slots_matches_manual_builder() {
    let prefix = SharedStr::from("#");
    let tags = vec![SharedStr::from("rust"), SharedStr::from("tui")];

    let from_macro = ui! {
        CompositeCard(tags: tags.clone()) {
            slot header {
                TextNode("=== Card ===", constraint: Constraint::Length(1))
            }
            TextNode("Default Body 1", constraint: Constraint::Length(1))
            TextNode("Default Body 2", constraint: Constraint::Length(1))
            slot tag |t| {
                TextNode(format!("{prefix}{t}"), constraint: Constraint::Length(5))
            }
            slot footer {
                TextNode("--- End ---", constraint: Constraint::Length(1))
            }
        }
    };

    let prefix_manual = SharedStr::from("#");
    let from_builder = CompositeCard::new()
        .tags(tags)
        .slot_header(TextNode::new("=== Card ===").constraint(Constraint::Length(1)))
        .children(
            Children::new()
                .push_child(TextNode::new("Default Body 1").constraint(Constraint::Length(1)))
                .push_child(TextNode::new("Default Body 2").constraint(Constraint::Length(1))),
        )
        .slot_tag(SlotFn::new(move |t: &SharedStr| {
            TextNode::new(format!("{prefix_manual}{t}"))
                .constraint(Constraint::Length(5))
                .into_node()
        }))
        .slot_footer(TextNode::new("--- End ---").constraint(Constraint::Length(1)))
        .into_node();

    let renderer = RatatuiRenderer::new();

    let mut rt_a = Runtime::new();
    let root_a = mount_ui_node(&mut rt_a, from_macro);
    let buf_a = renderer
        .render_to_buffer(&mut rt_a, root_a, 18, 5)
        .expect("render macro composite card");

    let mut rt_b = Runtime::new();
    let root_b = mount_ui_node(&mut rt_b, from_builder);
    let buf_b = renderer
        .render_to_buffer(&mut rt_b, root_b, 18, 5)
        .expect("render builder composite card");

    assert_eq!(buf_a, buf_b);
    let text = buffer_to_string(&buf_a);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(
        lines,
        vec![
            "=== Card ===",
            "Default Body 1",
            "Default Body 2",
            "#rust #tui",
            "--- End ---",
        ]
    );
}

#[derive(Props, Clone)]
struct ReactiveScopedSlotHostProps {
    pub count: Signal<i32>,
}

struct ReactiveScopedSlotHost;

impl Component for ReactiveScopedSlotHost {
    type Props = ReactiveScopedSlotHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        let count = props.count;
        ui! {
            DataTable(rows: vec![SharedStr::from("A"), SharedStr::from("B")]) {
                slot row |label: &SharedStr| {
                    Row(spacing: 1, constraint: Constraint::Length(1)) {
                        TextNode(label.clone(), constraint: Constraint::Length(2))
                        ReactiveLabel(count: count)
                    }
                }
            }
        }
    }
}

#[test]
fn scoped_slot_captures_copy_signal_handles_for_fine_grained_updates() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let count = runtime.reactive_graph.create_signal(3);

    let host = runtime.mount_root(ComponentDescriptor::of::<ReactiveScopedSlotHost>(
        ReactiveScopedSlotHostProps::builder().count(count).build(),
        NodeKey::explicit("reactive_slot_host"),
    ));

    let buf1 = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("initial reactive slot render");
    let text1 = buffer_to_string(&buf1);
    let lines1: Vec<&str> = text1.lines().map(str::trim_end).collect();
    assert_eq!(lines1, vec!["A  Count=3", "B  Count=3"]);

    count.set(&runtime, 42);
    runtime.flush();

    let buf2 = renderer
        .render_to_buffer(&mut runtime, host, 16, 2)
        .expect("updated reactive slot render");
    let text2 = buffer_to_string(&buf2);
    let lines2: Vec<&str> = text2.lines().map(str::trim_end).collect();
    assert_eq!(lines2, vec!["A  Count=42", "B  Count=42"]);
}
