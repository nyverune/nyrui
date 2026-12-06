//! Integration tests for `#[component]` functional components in the arena (**RFC-0001 §6.1**).

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::NodeKey;
use nyrui_core::layout::{Column, Constraint};
use nyrui_core::node::{ComponentDescriptor, SlotFn, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
use nyrui_core::runtime::{NodeFlags, Runtime, reconcile_children};
use nyrui_macros::{Props, component};

use std::cell::Cell;
use std::rc::Rc;

// -----------------------------------------------------------------------------
// 1. RFC-0001 §6.1 Badge Functional Component: Mount, Render & Arena Updates
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum BadgeKind {
    #[default]
    Info,
    Success,
    Warning,
    Danger,
}

impl BadgeKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Success => "OK",
            Self::Warning => "WARN",
            Self::Danger => "ERR",
        }
    }
}

/// Renders a semantic badge label.
#[component]
pub fn Badge(label: SharedStr, #[prop(default)] kind: BadgeKind) -> UiNode {
    UiNode::text(format!("[{}] {}", kind.tag(), label))
}

#[test]
fn badge_functional_component_mounts_renders_and_updates_in_arena() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();

    // 1. Mount using `Badge::builder()` with default `kind` (BadgeKind::Info)
    let badge_id = runtime.mount_root(Badge::builder().label("Online").into_descriptor());
    assert!(runtime.arena.contains(badge_id));
    assert!(format!("{Badge:?}").contains("Badge"));
    let props_sample = BadgeProps::builder().label("Online").build();
    assert!(format!("{props_sample:?}").contains("BadgeProps"));

    let buf1 = renderer
        .render_to_buffer(&mut runtime, badge_id, 24, 1)
        .expect("render initial badge");
    assert_eq!(buffer_to_string(&buf1).trim_end(), "[INFO] Online");

    // 2. Verify `props_eq` bailout skips dirtying when updated with identical props
    runtime.flush();
    if let Some(node) = runtime.arena.get_mut(badge_id) {
        node.flags.remove(NodeFlags::DIRTY);
    }

    let same_node = Badge::builder()
        .label("Online")
        .kind(BadgeKind::Info)
        .into_node();
    let recon_same = reconcile_children(
        &mut runtime.arena,
        None,
        0,
        &[badge_id],
        vec![same_node],
        &runtime.dirty_cell,
    );
    assert_eq!(recon_same.children, vec![badge_id]);
    assert!(
        !runtime
            .arena
            .get(badge_id)
            .expect("badge")
            .flags
            .contains(NodeFlags::DIRTY),
        "identical props must bail out via props_eq"
    );

    // 3. Updating props marks node dirty, preserves NodeId, and updates rendered output
    let updated_node = Badge::builder()
        .label("Degraded")
        .kind(BadgeKind::Warning)
        .into_node();
    let recon_updated = reconcile_children(
        &mut runtime.arena,
        None,
        0,
        &[badge_id],
        vec![updated_node],
        &runtime.dirty_cell,
    );
    assert_eq!(recon_updated.children, vec![badge_id]);
    assert!(
        runtime
            .arena
            .get(badge_id)
            .expect("badge")
            .flags
            .contains(NodeFlags::DIRTY)
    );

    runtime.scheduler.enqueue(&runtime.arena, badge_id);
    // Renders Badge + its updated child TextComponent
    assert_eq!(runtime.flush(), 2);

    let buf2 = renderer
        .render_to_buffer(&mut runtime, badge_id, 24, 1)
        .expect("render updated badge");
    assert_eq!(buffer_to_string(&buf2).trim_end(), "[WARN] Degraded");
}

// -----------------------------------------------------------------------------
// 2. Default Expressions, Optional Props, Mut Bindings, and Zero-Param Components
// -----------------------------------------------------------------------------

#[component]
pub fn StatusCard(
    title: SharedStr,
    #[prop(default = 1)] count: u32,
    #[prop(default = false)] muted: bool,
    #[prop(optional)] subtitle: Option<SharedStr>,
    #[prop(default = String::from("> "))] mut prefix: String,
) -> UiNode {
    if muted {
        prefix.push_str("(muted) ");
    }
    let sub = subtitle.map_or_else(String::new, |s| format!(" - {s}"));
    UiNode::text(format!("{prefix}{title} ({count}){sub}"))
}

#[component]
pub fn Divider() -> UiNode {
    UiNode::text("--------")
}

#[test]
fn component_defaults_optional_mut_and_zero_params() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();

    let root = runtime.mount_root(
        Column::new()
            .child_with(
                Constraint::Length(1),
                StatusCard::builder().title("Jobs").into_node(),
            )
            .child_with(Constraint::Length(1), Divider::builder().into_node())
            .child_with(
                Constraint::Length(1),
                StatusCard::builder()
                    .title("Alerts")
                    .count(3u32)
                    .muted(true)
                    .subtitle("2 critical")
                    .into_node(),
            )
            .into_descriptor(),
    );

    let buf = renderer
        .render_to_buffer(&mut runtime, root, 40, 3)
        .expect("render status column");
    let text = buffer_to_string(&buf);
    let owned_lines: Vec<&str> = text.lines().map(str::trim_end).collect();

    assert_eq!(
        owned_lines,
        vec![
            "> Jobs (1)",
            "--------",
            "> (muted) Alerts (3) - 2 critical",
        ]
    );

    // Zero-param DividerProps equality & builder Default
    assert_eq!(DividerProps::builder().build(), DividerProps);
    assert!(DividerProps.props_eq(&DividerProps));
}

// -----------------------------------------------------------------------------
// 3. Reactive Functional Component Using `&RenderContext<Self>`
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct ThemePrefix(SharedStr);

#[component]
pub fn ReactiveCounter(count: Signal<i32>, ctx: &RenderContext<Self>) -> UiNode {
    let value = count.get(ctx);
    let prefix = ctx
        .use_context::<ThemePrefix>()
        .map_or_else(|| SharedStr::from("#"), |p| p.0);
    UiNode::text(format!("{prefix}{value}"))
}

#[test]
fn reactive_functional_component_tracks_signals_and_reads_context() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();
    let count = runtime.reactive_graph.create_signal(5);

    let root = runtime.mount_root(
        Column::new()
            .child_with(
                Constraint::Length(1),
                ReactiveCounter::builder().count(count).into_node(),
            )
            .into_descriptor(),
    );

    // Provide scoped context on root and re-render child
    runtime
        .arena
        .provide_context(root, ThemePrefix(SharedStr::from("Val=")));
    let counter_id = runtime.arena.get(root).expect("root").children[0];
    runtime.invalidate(counter_id);
    runtime.flush();

    let buf1 = renderer
        .render_to_buffer(&mut runtime, root, 16, 1)
        .expect("render reactive counter");
    assert_eq!(buffer_to_string(&buf1).trim_end(), "Val=5");

    // Updating the Signal automatically dirties and re-renders the functional component
    // (plus its updated child TextComponent).
    count.set(&runtime, 42);
    assert_eq!(runtime.flush(), 2);

    let buf2 = renderer
        .render_to_buffer(&mut runtime, root, 16, 1)
        .expect("render updated reactive counter");
    assert_eq!(buffer_to_string(&buf2).trim_end(), "Val=42");
}

// -----------------------------------------------------------------------------
// 4. Generic Functional Component & Non-PartialEq Props (Callbacks / SlotFn)
// -----------------------------------------------------------------------------

#[component]
pub fn DisplayItem<T: Clone + PartialEq + std::fmt::Display + 'static>(
    value: T,
    #[prop(default = SharedStr::from("* "))] prefix: SharedStr,
) -> UiNode {
    UiNode::text(format!("{prefix}{value}"))
}

#[component]
pub fn SlotRow(
    id: u32,
    render_item: SlotFn<u32>,
    #[prop(optional)] on_render: Option<Callback<u32>>,
) -> UiNode {
    if let Some(cb) = on_render {
        cb.emit(id);
    }
    render_item.render(&id)
}

#[test]
fn generic_and_non_partial_eq_functional_components_work_in_arena() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();

    let item_id = runtime.mount_root(DisplayItem::<u32>::builder().value(7u32).into_descriptor());
    let buf = renderer
        .render_to_buffer(&mut runtime, item_id, 16, 1)
        .expect("render generic functional component");
    assert_eq!(buffer_to_string(&buf).trim_end(), "* 7");

    let p1 = DisplayItemProps::<u32>::builder().value(7u32).build();
    let p2 = DisplayItemProps::<u32>::builder().value(7u32).build();
    let p3 = DisplayItemProps::<u32>::builder().value(8u32).build();
    assert!(p1.props_eq(&p2));
    assert!(!p1.props_eq(&p3));

    // Non-PartialEq SlotFn functional component compiles, renders, and runs callbacks
    let seen = Rc::new(Cell::new(0u32));
    let seen_clone = seen.clone();
    let slot = SlotFn::new(|id: &u32| UiNode::text(format!("Item #{id}")));
    let cb = Callback::new(move |id: u32| seen_clone.set(id));

    let slot_props_a = SlotRowProps::builder()
        .id(9u32)
        .render_item(slot.clone())
        .on_render(cb.clone())
        .build();
    let slot_props_b = SlotRowProps::builder()
        .id(9u32)
        .render_item(slot.clone())
        .build();
    assert!(!slot_props_a.props_eq(&slot_props_b));

    let slot_id = runtime.mount_root(
        SlotRow::builder()
            .id(9u32)
            .render_item(slot)
            .on_render(cb)
            .into_descriptor(),
    );
    assert_eq!(seen.get(), 9);

    let slot_buf = renderer
        .render_to_buffer(&mut runtime, slot_id, 16, 1)
        .expect("render slot row");
    assert_eq!(buffer_to_string(&slot_buf).trim_end(), "Item #9");
}

// -----------------------------------------------------------------------------
// 5. Conditional Mount, Update & Unmount via Parent Component
// -----------------------------------------------------------------------------

#[derive(Props, Clone)]
struct ToggleHostProps {
    show: Signal<bool>,
    label: Signal<SharedStr>,
    kind: Signal<BadgeKind>,
}

struct ToggleHost;

impl Component for ToggleHost {
    type Props = ToggleHostProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        if props.show.get(ctx) {
            Badge::builder()
                .label(props.label.get(ctx))
                .kind(props.kind.get(ctx))
                .into_node()
                .with_key("dynamic_badge")
        } else {
            UiNode::empty()
        }
    }
}

#[test]
fn functional_component_updates_unmounts_and_remounts_cleanly() {
    let mut runtime = Runtime::new();
    let renderer = RatatuiRenderer::new();

    let show = runtime.reactive_graph.create_signal(true);
    let label = runtime
        .reactive_graph
        .create_signal(SharedStr::from("Booting"));
    let kind = runtime.reactive_graph.create_signal(BadgeKind::Info);

    let host_id = runtime.mount_root(ComponentDescriptor::of::<ToggleHost>(
        ToggleHostProps::builder()
            .show(show)
            .label(label)
            .kind(kind)
            .build(),
        NodeKey::explicit("host"),
    ));

    let badge_id_1 = runtime.arena.get(host_id).expect("host").children[0];
    let buf1 = renderer
        .render_to_buffer(&mut runtime, host_id, 24, 1)
        .expect("initial host");
    assert_eq!(buffer_to_string(&buf1).trim_end(), "[INFO] Booting");

    // Prop update preserves badge_id_1
    runtime.batch(|cx| {
        label.set(cx, SharedStr::from("Healthy"));
        kind.set(cx, BadgeKind::Success);
    });
    assert_eq!(
        runtime.arena.get(host_id).expect("host").children,
        vec![badge_id_1]
    );
    let buf2 = renderer
        .render_to_buffer(&mut runtime, host_id, 24, 1)
        .expect("updated host");
    assert_eq!(buffer_to_string(&buf2).trim_end(), "[OK] Healthy");

    // Unmount Badge
    show.set(&runtime, false);
    runtime.flush();
    assert!(!runtime.arena.contains(badge_id_1));
    assert!(
        runtime
            .arena
            .get(host_id)
            .expect("host")
            .children
            .is_empty()
    );

    // Remount Badge with new generational NodeId
    runtime.batch(|cx| {
        label.set(cx, SharedStr::from("Failed"));
        kind.set(cx, BadgeKind::Danger);
        show.set(cx, true);
    });
    let badge_id_2 = runtime.arena.get(host_id).expect("host").children[0];
    assert_ne!(badge_id_1, badge_id_2);
    let buf3 = renderer
        .render_to_buffer(&mut runtime, host_id, 24, 1)
        .expect("remounted host");
    assert_eq!(buffer_to_string(&buf3).trim_end(), "[ERR] Failed");
}
