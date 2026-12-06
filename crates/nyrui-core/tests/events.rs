//! Integration tests for `nyrui_core::events`: `UiEvent` normalization, 3-phase
//! Capture -> Target -> Bubble propagation, `EventPropagation::Stop`, focus/overlay target
//! resolution, and spatial mouse hit-testing (**RFC-0001 §8.1**).

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventContext, EventDispatcher, EventPhase, EventPropagation, KeyCode, KeyEvent, KeyModifiers,
    MouseButton, MouseEvent, MouseEventKind, OverlayLayer, UiEvent, ancestor_path, hit_test,
    hit_test_with_overlays, rect_contains_point, resolve_event_target,
};
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Padding, Rect, Row, ScrollArea, ScrollAreaMsg,
    SizeConstraints, Stack,
};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::Props;
use nyrui_core::runtime::{NodeFlags, Runtime, mount_node, unmount_subtree};

use crossterm::event::Event as CrosstermEvent;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Test Fixtures
// -----------------------------------------------------------------------------

type TraceLog = Rc<RefCell<Vec<String>>>;

fn new_trace() -> TraceLog {
    Rc::new(RefCell::new(Vec::new()))
}

fn key_char(ch: char) -> UiEvent {
    UiEvent::key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
}

fn mouse_left_click(col: u16, row: u16) -> UiEvent {
    UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

#[derive(Clone)]
struct EventNodeProps {
    name: &'static str,
    trace: TraceLog,
    stop_capture: bool,
    stop_target: bool,
    stop_bubble: bool,
    invalidate_on_event: bool,
    child: Option<Box<EventNodeProps>>,
}

impl EventNodeProps {
    fn new(name: &'static str, trace: TraceLog) -> Self {
        Self {
            name,
            trace,
            stop_capture: false,
            stop_target: false,
            stop_bubble: false,
            invalidate_on_event: false,
            child: None,
        }
    }

    fn stop_capture(mut self) -> Self {
        self.stop_capture = true;
        self
    }

    fn stop_target(mut self) -> Self {
        self.stop_target = true;
        self
    }

    fn stop_bubble(mut self) -> Self {
        self.stop_bubble = true;
        self
    }

    fn invalidate_on_event(mut self) -> Self {
        self.invalidate_on_event = true;
        self
    }

    fn with_child(mut self, child: Self) -> Self {
        self.child = Some(Box::new(child));
        self
    }

    fn into_node(self) -> UiNode {
        let name = self.name;
        UiNode::component_of::<EventNode>(self).with_key(name)
    }

    fn into_descriptor(self) -> ComponentDescriptor {
        let name = self.name;
        ComponentDescriptor::of::<EventNode>(self, NodeKey::explicit(name))
    }
}

impl Props for EventNodeProps {}

struct EventNode {
    name: &'static str,
    trace: TraceLog,
    stop_capture: bool,
    stop_target: bool,
    stop_bubble: bool,
    invalidate_on_event: bool,
    renders: Rc<Cell<usize>>,
}

impl Component for EventNode {
    type Props = EventNodeProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            name: props.name,
            trace: props.trace.clone(),
            stop_capture: props.stop_capture,
            stop_target: props.stop_target,
            stop_bubble: props.stop_bubble,
            invalidate_on_event: props.invalidate_on_event,
            renders: Rc::new(Cell::new(0)),
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.name = new_props.name;
        self.stop_capture = new_props.stop_capture;
        self.stop_target = new_props.stop_target;
        self.stop_bubble = new_props.stop_bubble;
        self.invalidate_on_event = new_props.invalidate_on_event;
        ShouldRender::Yes
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        self.renders.set(self.renders.get() + 1);
        match &props.child {
            Some(child) => (**child).clone().into_node(),
            None => UiNode::empty(),
        }
    }

    fn on_event_capture(
        &mut self,
        _event: &UiEvent,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        self.trace
            .borrow_mut()
            .push(format!("capture:{}", self.name));
        if self.invalidate_on_event {
            ctx.invalidate();
        }
        if self.stop_capture {
            EventPropagation::Stop
        } else {
            EventPropagation::Continue
        }
    }

    fn on_event(
        &mut self,
        _event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        let label = match phase {
            EventPhase::Capture => "capture",
            EventPhase::Target => "target",
            EventPhase::Bubble => "bubble",
        };
        self.trace
            .borrow_mut()
            .push(format!("{label}:{}", self.name));
        if self.invalidate_on_event {
            ctx.invalidate();
        }
        match phase {
            EventPhase::Target if self.stop_target => EventPropagation::Stop,
            EventPhase::Bubble if self.stop_bubble => EventPropagation::Stop,
            _ => EventPropagation::Continue,
        }
    }
}

fn require_node(runtime: &Runtime, name: &'static str) -> NodeId {
    let expected = NodeKey::explicit(name);
    runtime
        .arena
        .iter()
        .find_map(|(id, node)| (node.key == expected).then_some(id))
        .expect("named node must be mounted in arena")
}

// -----------------------------------------------------------------------------
// 1. Crossterm Event Normalization
// -----------------------------------------------------------------------------

#[test]
fn crossterm_event_normalization_covers_all_variants() {
    let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);
    assert_eq!(
        UiEvent::from_crossterm(CrosstermEvent::Key(key)),
        Some(UiEvent::Key(key))
    );
    assert_eq!(
        UiEvent::try_from(CrosstermEvent::Key(key)),
        Ok(UiEvent::Key(key))
    );

    let mouse = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 12,
        row: 4,
        modifiers: KeyModifiers::SHIFT,
    };
    let ui_mouse = UiEvent::from_crossterm(CrosstermEvent::Mouse(mouse)).expect("mouse");
    assert_eq!(ui_mouse.as_mouse(), Some(&mouse));
    assert_eq!(ui_mouse.mouse_position(), Some((12, 4)));

    let paste = UiEvent::from_crossterm(CrosstermEvent::Paste("hello".to_string())).expect("paste");
    assert_eq!(paste.as_paste(), Some("hello"));

    let resize = UiEvent::from_crossterm(CrosstermEvent::Resize(120, 40)).expect("resize");
    assert_eq!(resize.as_resize(), Some((120, 40)));

    // FocusGained / FocusLost do not normalize to UiEvent
    assert_eq!(UiEvent::from_crossterm(CrosstermEvent::FocusGained), None);
    assert_eq!(UiEvent::from_crossterm(CrosstermEvent::FocusLost), None);
    assert!(UiEvent::try_from(CrosstermEvent::FocusGained).is_err());

    let mut runtime = Runtime::new();
    let trace = new_trace();
    let root = runtime.mount_root(EventNodeProps::new("root", trace.clone()).into_descriptor());
    assert_eq!(
        runtime.dispatch_crossterm_event(root, None, &[], CrosstermEvent::FocusLost),
        None
    );
    assert!(trace.borrow().is_empty());
}

// -----------------------------------------------------------------------------
// 2. Capture -> Target -> Bubble Propagation & EventPropagation::Stop
// -----------------------------------------------------------------------------

#[test]
fn full_capture_target_bubble_propagation_order() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        EventNodeProps::new("root", trace.clone())
            .with_child(
                EventNodeProps::new("panel", trace.clone()).with_child(
                    EventNodeProps::new("group", trace.clone())
                        .with_child(EventNodeProps::new("leaf", trace.clone())),
                ),
            )
            .into_descriptor(),
    );

    let panel = require_node(&runtime, "panel");
    let group = require_node(&runtime, "group");
    let leaf = require_node(&runtime, "leaf");

    assert_eq!(
        ancestor_path(&runtime.arena, leaf),
        vec![root, panel, group, leaf]
    );

    let result = runtime.dispatch_event(root, Some(leaf), &[], &key_char('a'));

    assert_eq!(result.target, Some(leaf));
    assert_eq!(result.path, vec![root, panel, group, leaf]);
    assert_eq!(result.propagation, EventPropagation::Continue);
    assert!(!result.is_stopped());
    assert_eq!(result.stopped_at, None);
    assert_eq!(result.stopped_phase, None);
    assert_eq!(
        *trace.borrow(),
        vec![
            "capture:root",
            "capture:panel",
            "capture:group",
            "target:leaf",
            "bubble:group",
            "bubble:panel",
            "bubble:root",
        ]
    );
}

#[test]
fn capture_phase_stop_intercepts_before_target_and_bubble() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        EventNodeProps::new("root", trace.clone())
            .with_child(
                EventNodeProps::new("panel", trace.clone())
                    .stop_capture()
                    .with_child(
                        EventNodeProps::new("group", trace.clone())
                            .with_child(EventNodeProps::new("leaf", trace.clone())),
                    ),
            )
            .into_descriptor(),
    );

    let panel = require_node(&runtime, "panel");
    let leaf = require_node(&runtime, "leaf");

    let result = runtime.dispatch_event(root, Some(leaf), &[], &key_char('x'));

    assert!(result.is_stopped());
    assert_eq!(result.target, Some(leaf));
    assert_eq!(result.stopped_at, Some(panel));
    assert_eq!(result.stopped_phase, Some(EventPhase::Capture));
    assert_eq!(*trace.borrow(), vec!["capture:root", "capture:panel"]);
}

#[test]
fn target_phase_stop_halts_bubble_phase() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        EventNodeProps::new("root", trace.clone())
            .with_child(
                EventNodeProps::new("panel", trace.clone()).with_child(
                    EventNodeProps::new("group", trace.clone())
                        .with_child(EventNodeProps::new("leaf", trace.clone()).stop_target()),
                ),
            )
            .into_descriptor(),
    );

    let leaf = require_node(&runtime, "leaf");
    let result = runtime.dispatch_event(root, Some(leaf), &[], &key_char('k'));

    assert!(result.is_stopped());
    assert_eq!(result.stopped_at, Some(leaf));
    assert_eq!(result.stopped_phase, Some(EventPhase::Target));
    assert_eq!(
        *trace.borrow(),
        vec![
            "capture:root",
            "capture:panel",
            "capture:group",
            "target:leaf",
        ]
    );
}

#[test]
fn bubble_phase_stop_halts_remaining_ancestors() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        EventNodeProps::new("root", trace.clone())
            .with_child(
                EventNodeProps::new("panel", trace.clone())
                    .stop_bubble()
                    .with_child(
                        EventNodeProps::new("group", trace.clone())
                            .with_child(EventNodeProps::new("leaf", trace.clone())),
                    ),
            )
            .into_descriptor(),
    );

    let panel = require_node(&runtime, "panel");
    let leaf = require_node(&runtime, "leaf");
    let result = runtime.dispatch_event(root, Some(leaf), &[], &key_char('b'));

    assert!(result.is_stopped());
    assert_eq!(result.stopped_at, Some(panel));
    assert_eq!(result.stopped_phase, Some(EventPhase::Bubble));
    assert_eq!(
        *trace.borrow(),
        vec![
            "capture:root",
            "capture:panel",
            "capture:group",
            "target:leaf",
            "bubble:group",
            "bubble:panel",
        ]
    );
}

#[test]
fn root_as_target_runs_only_target_phase() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(EventNodeProps::new("root", trace.clone()).into_descriptor());

    let result = runtime.dispatch_event(root, None, &[], &UiEvent::resize(100, 30));
    assert_eq!(result.target, Some(root));
    assert_eq!(result.path, vec![root]);
    assert_eq!(*trace.borrow(), vec!["target:root"]);
}

// -----------------------------------------------------------------------------
// 3. Spatial Mouse Hit-Testing & Click Routing
// -----------------------------------------------------------------------------

#[test]
fn rect_contains_point_handles_boundaries_and_empty_rects() {
    let rect = Rect::new(10, 5, 20, 10);
    assert!(rect_contains_point(rect, 10, 5));
    assert!(rect_contains_point(rect, 29, 14));
    assert!(!rect_contains_point(rect, 9, 5));
    assert!(!rect_contains_point(rect, 30, 5));
    assert!(!rect_contains_point(rect, 10, 15));

    assert!(!rect_contains_point(Rect::new(0, 0, 0, 10), 0, 0));
    assert!(!rect_contains_point(Rect::new(0, 0, 10, 0), 0, 0));
    assert!(!rect_contains_point(Rect::default(), 0, 0));
}

#[test]
fn mouse_click_routes_to_deepest_visible_node_and_bubbles() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    // Layout (80x20):
    // Row (padding 1 -> inner x=1..79, y=1..19):
    //  ├── sidebar (Length 20 -> x=1..21, y=1..19)
    //  └── main_col (Fill 1 -> x=21..79, y=1..19):
    //       ├── top_pane (Length 6 -> x=21..79, y=1..7)
    //       └── bottom_pane (Fill 1 -> x=21..79, y=7..19)
    let root = runtime.mount_root(
        Row::new()
            .padding(Padding::all(1))
            .child_with(
                Constraint::Length(20),
                EventNodeProps::new("sidebar", trace.clone()).into_node(),
            )
            .child_with(
                Constraint::Fill(1),
                Column::new()
                    .child_with(
                        Constraint::Length(6),
                        EventNodeProps::new("top_pane", trace.clone()).into_node(),
                    )
                    .child_with(
                        Constraint::Fill(1),
                        EventNodeProps::new("bottom_pane", trace.clone()).into_node(),
                    )
                    .into_node(),
            )
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 80, 20));

    let sidebar = require_node(&runtime, "sidebar");
    let top_pane = require_node(&runtime, "top_pane");
    let bottom_pane = require_node(&runtime, "bottom_pane");

    // Register a capture and bubble listener on the stateless root Row
    let root_trace = trace.clone();
    runtime
        .events
        .add_capture_listener(root, move |_ev, ctx: EventContext| {
            assert_eq!(ctx.phase, EventPhase::Capture);
            root_trace.borrow_mut().push("capture:root_row".to_string());
            EventPropagation::Continue
        });
    let root_bubble_trace = trace.clone();
    runtime
        .events
        .add_bubble_listener(root, move |_ev, ctx: EventContext| {
            assert_eq!(ctx.phase, EventPhase::Bubble);
            root_bubble_trace
                .borrow_mut()
                .push("bubble:root_row".to_string());
            EventPropagation::Continue
        });

    // Click inside sidebar (x=5, y=10)
    assert_eq!(runtime.hit_test(root, 5, 10), Some(sidebar));
    let r1 = runtime.dispatch_event(root, None, &[], &mouse_left_click(5, 10));
    assert_eq!(r1.target, Some(sidebar));
    assert_eq!(
        *trace.borrow(),
        vec!["capture:root_row", "target:sidebar", "bubble:root_row"]
    );

    // Click inside top_pane (x=40, y=3)
    trace.borrow_mut().clear();
    assert_eq!(runtime.hit_test(root, 40, 3), Some(top_pane));
    let r2 = runtime.dispatch_event(root, None, &[], &mouse_left_click(40, 3));
    assert_eq!(r2.target, Some(top_pane));
    assert_eq!(
        *trace.borrow(),
        vec!["capture:root_row", "target:top_pane", "bubble:root_row"]
    );

    // Click inside bottom_pane (x=40, y=15)
    trace.borrow_mut().clear();
    assert_eq!(runtime.hit_test(root, 40, 15), Some(bottom_pane));
    let r3 = runtime.dispatch_event(root, None, &[], &mouse_left_click(40, 15));
    assert_eq!(r3.target, Some(bottom_pane));
    assert_eq!(
        *trace.borrow(),
        vec!["capture:root_row", "target:bottom_pane", "bubble:root_row"]
    );

    // Click inside root padding border (x=0, y=0) hits root itself
    assert_eq!(runtime.hit_test(root, 0, 0), Some(root));

    // Click outside viewport (x=90, y=5) misses everything
    trace.borrow_mut().clear();
    assert_eq!(runtime.hit_test(root, 90, 5), None);
    let r_miss = runtime.dispatch_event(root, None, &[], &mouse_left_click(90, 5));
    assert_eq!(r_miss.target, None);
    assert!(trace.borrow().is_empty());
}

#[test]
fn mouse_hit_test_respects_stack_z_order_and_partial_overlap() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    // Stack (40x10):
    //  - layer 0 (bottom): fills entire 40x10
    //  - layer 1 (top): centered 10x4 container at x=15..25, y=3..7
    let root = runtime.mount_root(
        Stack::new()
            .child(EventNodeProps::new("bottom", trace.clone()).into_node())
            .child(
                Container::new()
                    .size_constraints(SizeConstraints::fixed(10, 4))
                    .alignment(Alignment::CENTER)
                    .child(EventNodeProps::new("top", trace.clone()).into_node())
                    .into_node(),
            )
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 40, 10));

    let bottom = require_node(&runtime, "bottom");
    let top = require_node(&runtime, "top");

    // Overlapping center cell hits topmost layer (`top`)
    assert_eq!(hit_test(&runtime.arena, root, 20, 5), Some(top));
    // Non-overlapping corner cell hits underlying layer (`bottom`)
    assert_eq!(hit_test(&runtime.arena, root, 2, 1), Some(bottom));
}

#[test]
fn mouse_hit_test_culls_offscreen_scroll_area_children() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let scroll_root = runtime.mount_root(
        ScrollArea::new()
            .content_height(10)
            .child(
                Column::new()
                    .child_with(
                        Constraint::Length(2),
                        EventNodeProps::new("row_0", trace.clone()).into_node(),
                    )
                    .child_with(
                        Constraint::Length(2),
                        EventNodeProps::new("row_1", trace.clone()).into_node(),
                    )
                    .child_with(
                        Constraint::Length(2),
                        EventNodeProps::new("row_2", trace.clone()).into_node(),
                    )
                    .child_with(
                        Constraint::Length(2),
                        EventNodeProps::new("row_3", trace.clone()).into_node(),
                    )
                    .child_with(
                        Constraint::Length(2),
                        EventNodeProps::new("row_4", trace.clone()).into_node(),
                    )
                    .into_node(),
            )
            .into_descriptor(),
    );

    // Viewport is only 4 rows tall (y=0..4), showing row_0 (y=0..2) and row_1 (y=2..4).
    runtime.layout(scroll_root, Rect::new(0, 0, 20, 4));

    let row_0 = require_node(&runtime, "row_0");
    let row_1 = require_node(&runtime, "row_1");
    let row_2 = require_node(&runtime, "row_2");
    let row_3 = require_node(&runtime, "row_3");

    assert_eq!(runtime.hit_test(scroll_root, 5, 1), Some(row_0));
    assert_eq!(runtime.hit_test(scroll_root, 5, 3), Some(row_1));
    // Offscreen coordinate below viewport must NOT hit row_2/row_3
    assert_eq!(runtime.hit_test(scroll_root, 5, 5), None);

    // Scroll down by 4 rows -> row_2 (y=0..2) and row_3 (y=2..4) become visible
    runtime.send_message(scroll_root, ScrollAreaMsg::ScrollBy { dx: 0, dy: 4 });
    runtime.flush();
    runtime.layout(scroll_root, Rect::new(0, 0, 20, 4));

    assert_eq!(runtime.hit_test(scroll_root, 5, 1), Some(row_2));
    assert_eq!(runtime.hit_test(scroll_root, 5, 3), Some(row_3));
    assert_eq!(runtime.hit_test(scroll_root, 5, 5), None);
}

// -----------------------------------------------------------------------------
// 4. Overlay Stacking Order & Modal Backdrop Blocking
// -----------------------------------------------------------------------------

#[test]
fn mouse_hit_test_respects_overlays_and_blocking_modal_backdrop() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let main_root =
        runtime.mount_root(EventNodeProps::new("main_view", trace.clone()).into_descriptor());
    let modal_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        EventNodeProps::new("modal_root", trace.clone())
            .with_child(EventNodeProps::new("modal_btn", trace.clone()))
            .into_descriptor(),
        &runtime.dirty_cell,
    );
    let toast_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        EventNodeProps::new("toast", trace.clone()).into_descriptor(),
        &runtime.dirty_cell,
    );

    runtime.layout(main_root, Rect::new(0, 0, 80, 24));
    runtime.layout(modal_root, Rect::new(20, 6, 40, 12));
    runtime.layout(toast_root, Rect::new(60, 0, 20, 3));

    let modal_btn = require_node(&runtime, "modal_btn");

    // 1. Blocking modal overlay intercepts hits inside modal and blocks clicks outside modal
    let modal_layers = [OverlayLayer::modal(modal_root)];
    assert_eq!(
        hit_test_with_overlays(&runtime.arena, main_root, &modal_layers, 30, 10),
        Some(modal_btn)
    );
    assert_eq!(
        hit_test_with_overlays(&runtime.arena, main_root, &modal_layers, 5, 2),
        None
    );

    // Click outside blocking modal does not dispatch to main_view
    let blocked = runtime.dispatch_event(main_root, None, &modal_layers, &mouse_left_click(5, 2));
    assert_eq!(blocked.target, None);
    assert!(trace.borrow().is_empty());

    // Click inside modal routes Capture -> Target -> Bubble within modal subtree only
    let modal_click =
        runtime.dispatch_event(main_root, None, &modal_layers, &mouse_left_click(30, 10));
    assert_eq!(modal_click.target, Some(modal_btn));
    assert_eq!(
        *trace.borrow(),
        vec![
            "capture:modal_root",
            "target:modal_btn",
            "bubble:modal_root"
        ]
    );

    // 2. Non-blocking floating toast hits toast inside its rect, falls through to main_view outside
    let floating_layers = [OverlayLayer::floating(toast_root)];
    assert_eq!(
        runtime.hit_test_with_overlays(main_root, &floating_layers, 65, 1),
        Some(toast_root)
    );
    assert_eq!(
        runtime.hit_test_with_overlays(main_root, &floating_layers, 5, 10),
        Some(main_root)
    );
}

// -----------------------------------------------------------------------------
// 5. Keyboard & Paste Target Resolution Priority
// -----------------------------------------------------------------------------

#[test]
fn keyboard_and_paste_target_resolution_priority_and_fallbacks() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let app_root = runtime.mount_root(
        EventNodeProps::new("app_root", trace.clone())
            .with_child(EventNodeProps::new("input", trace.clone()))
            .into_descriptor(),
    );
    let modal_root = mount_node(
        &mut runtime.arena,
        None,
        0,
        EventNodeProps::new("modal_root", trace.clone())
            .with_child(EventNodeProps::new("modal_input", trace.clone()))
            .into_descriptor(),
        &runtime.dirty_cell,
    );

    let input = require_node(&runtime, "input");
    let modal_input = require_node(&runtime, "modal_input");

    let key = key_char('q');
    let paste = UiEvent::paste("clipboard");

    // 1. Nothing focused and no overlays -> falls back to app_root
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &[], &key),
        Some(app_root)
    );
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &[], &paste),
        Some(app_root)
    );

    // 2. Explicit focused NodeId takes top priority
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, Some(input), &[], &key),
        Some(input)
    );

    // 3. NodeFlags::FOCUSED in arena is auto-discovered when `focused` is None
    runtime
        .arena
        .get_mut(input)
        .expect("input")
        .flags
        .insert(NodeFlags::FOCUSED);
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &[], &key),
        Some(input)
    );
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &[], &paste),
        Some(input)
    );

    // 4. Active modal overlay takes precedence over covered main-view focus when nothing inside modal is focused
    let overlays = [OverlayLayer::modal(modal_root)];
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &overlays, &key),
        Some(modal_root)
    );

    // 5. Node marked FOCUSED inside modal is targeted
    runtime
        .arena
        .get_mut(modal_input)
        .expect("modal_input")
        .flags
        .insert(NodeFlags::FOCUSED);
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, None, &overlays, &key),
        Some(modal_input)
    );

    // 6. Unmounted / stale focused NodeId falls back safely
    unmount_subtree(&mut runtime.arena, modal_input, &runtime.dirty_cell);
    assert_eq!(
        resolve_event_target(&runtime.arena, app_root, Some(modal_input), &overlays, &key),
        Some(modal_root)
    );
}

// -----------------------------------------------------------------------------
// 6. Stateless Layout Capture Interception, Invalidation & Listener Pruning
// -----------------------------------------------------------------------------

#[test]
fn listener_capture_stop_invalidation_and_pruning() {
    let mut runtime = Runtime::new();
    let trace = new_trace();

    let root = runtime.mount_root(
        Column::new()
            .child(
                EventNodeProps::new("button", trace.clone())
                    .invalidate_on_event()
                    .into_node(),
            )
            .into_descriptor(),
    );
    runtime.layout(root, Rect::new(0, 0, 20, 5));
    runtime.flush();
    assert!(!runtime.is_dirty());

    let button = require_node(&runtime, "button");

    // 1. Clicking button invalidates it and schedules a re-render in Runtime
    let r1 = runtime.dispatch_event(root, None, &[], &mouse_left_click(5, 2));
    assert_eq!(r1.target, Some(button));
    assert_eq!(r1.invalidated_nodes, vec![button]);
    assert!(runtime.is_dirty());
    assert_eq!(runtime.flush(), 1);

    // 2. Adding a stopping capture listener on the stateless Column intercepts before button runs
    trace.borrow_mut().clear();
    let cap_trace = trace.clone();
    runtime.events.add_capture_listener(root, move |_ev, ctx| {
        cap_trace
            .borrow_mut()
            .push(format!("listener_capture:{:?}", ctx.phase));
        EventPropagation::Stop
    });

    let r2 = runtime.dispatch_event(root, None, &[], &mouse_left_click(5, 2));
    assert!(r2.is_stopped());
    assert_eq!(r2.stopped_at, Some(root));
    assert_eq!(r2.stopped_phase, Some(EventPhase::Capture));
    assert_eq!(*trace.borrow(), vec!["listener_capture:Capture"]);

    // 3. Clearing and pruning listeners restores normal dispatch
    let mut dispatcher = EventDispatcher::new();
    dispatcher.add_bubble_listener(button, |_ev, _ctx| EventPropagation::Stop);
    unmount_subtree(&mut runtime.arena, button, &runtime.dirty_cell);
    dispatcher.prune_unmounted_listeners(&runtime.arena);

    let r3 = dispatcher.dispatch_to_target(
        &mut runtime.arena,
        button,
        &key_char('z'),
        &runtime.dirty_cell,
    );
    assert_eq!(r3.target, None);
}
