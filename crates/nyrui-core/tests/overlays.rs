//! Integration and headless `TestBackend` snapshot tests for `nyrui_core::overlays`
//! (`OverlayManager`, `ModalConfig`, `ctx.overlays()`, `Clear` rendering, backdrop mouse
//! hit-test blocking, and focus trapping/restoration per **RFC-0001 §9.2**).

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind, UiEvent,
};
use nyrui_core::focus::FocusError;
use nyrui_core::id::{NodeId, NodeKey};
use nyrui_core::layout::{Alignment, Column, Constraint, Container, Padding, Rect, Row};
use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
use nyrui_core::overlays::{ModalConfig, OverlayId};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::reactivity::Signal;
use nyrui_core::renderer::{RatatuiRenderer, buffer_to_string};
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Block;
use std::cell::RefCell;
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Shared Test Fixtures
// -----------------------------------------------------------------------------

type TraceLog = Rc<RefCell<Vec<String>>>;

fn new_trace() -> TraceLog {
    Rc::new(RefCell::new(Vec::new()))
}

fn mouse_left_click(col: u16, row: u16) -> UiEvent {
    UiEvent::mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn esc_key() -> UiEvent {
    UiEvent::key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BorderedBoxProps {
    title: SharedStr,
    body: SharedStr,
}

impl Props for BorderedBoxProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct BorderedBox;

impl Component for BorderedBox {
    type Props = BorderedBoxProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        Container::new()
            .padding(Padding::all(1))
            .child(UiNode::text(props.body.clone()))
            .into_node()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::bordered().title(props.title.as_str());
        frame.render_widget(block, area);
    }
}

/// Composite modal component mimicking the RFC-0001 §9.2 `ConfirmDeleteModal` pattern:
/// returns a centered `Container` wrapping a `BorderedBox`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ConfirmModalProps {
    title: SharedStr,
    body: SharedStr,
    width: u16,
    height: u16,
}

impl Props for ConfirmModalProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Debug)]
struct ConfirmModal;

impl Component for ConfirmModal {
    type Props = ConfirmModalProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        Container::new()
            .width(Constraint::Length(props.width))
            .height(Constraint::Length(props.height))
            .alignment(Alignment::CENTER)
            .child(UiNode::Component(ComponentDescriptor::of::<BorderedBox>(
                BorderedBoxProps {
                    title: props.title.clone(),
                    body: props.body.clone(),
                },
                NodeKey::explicit("bordered_box"),
            )))
            .into_node()
    }
}

/// Interactive tracked node recording focus, blur, mount, unmount, and event hooks.
#[derive(Clone)]
struct TrackedLeafProps {
    name: &'static str,
    trace: TraceLog,
    registry: Rc<RefCell<Vec<(&'static str, NodeId)>>>,
    stop_esc: bool,
    on_click: Option<Callback<()>>,
}

impl Props for TrackedLeafProps {}

struct TrackedLeaf {
    name: &'static str,
    trace: TraceLog,
    stop_esc: bool,
    on_click: Option<Callback<()>>,
}

impl Component for TrackedLeaf {
    type Props = TrackedLeafProps;
    type Message = ();

    fn create(props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
        props
            .registry
            .borrow_mut()
            .push((props.name, ctx.node_id()));
        Self {
            name: props.name,
            trace: props.trace.clone(),
            stop_esc: props.stop_esc,
            on_click: props.on_click.clone(),
        }
    }

    fn on_mount(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("mount:{}", self.name));
    }

    fn on_unmount(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace
            .borrow_mut()
            .push(format!("unmount:{}", self.name));
    }

    fn on_focus(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("focus:{}", self.name));
    }

    fn on_blur(&mut self, _ctx: &mut ComponentContext<Self>) {
        self.trace.borrow_mut().push(format!("blur:{}", self.name));
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        _ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase == EventPhase::Target {
            match event {
                UiEvent::Mouse(m) if matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) => {
                    self.trace.borrow_mut().push(format!("click:{}", self.name));
                    if let Some(cb) = &self.on_click {
                        cb.emit(());
                    }
                    return EventPropagation::Stop;
                }
                UiEvent::Key(k) if k.code == KeyCode::Esc && self.stop_esc => {
                    self.trace.borrow_mut().push(format!("esc:{}", self.name));
                    return EventPropagation::Stop;
                }
                _ => {}
            }
        }
        EventPropagation::Continue
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::empty()
    }
}

fn tracked_leaf(
    name: &'static str,
    trace: &TraceLog,
    registry: &Rc<RefCell<Vec<(&'static str, NodeId)>>>,
) -> UiNode {
    UiNode::component_of::<TrackedLeaf>(TrackedLeafProps {
        name,
        trace: trace.clone(),
        registry: registry.clone(),
        stop_esc: false,
        on_click: None,
    })
    .with_key(name)
    .focusable(true)
}

fn lookup_node(registry: &Rc<RefCell<Vec<(&'static str, NodeId)>>>, name: &str) -> NodeId {
    registry
        .borrow()
        .iter()
        .rev()
        .find_map(|&(n, id)| (n == name).then_some(id))
        .unwrap_or_else(|| panic!("expected tracked node `{name}` to be mounted"))
}

// -----------------------------------------------------------------------------
// 1. Headless `TestBackend` Snapshot Tests (`Clear` & Z-Stacking)
// -----------------------------------------------------------------------------

#[test]
fn snapshot_modal_renders_cleanly_over_styled_underlying_text_using_clear() {
    let mut runtime = Runtime::new();
    let bg_style = Style::new()
        .fg(Color::Red)
        .bg(Color::Blue)
        .add_modifier(Modifier::BOLD);

    // Fill a 24x7 terminal with dense styled underlying text.
    let main_root = runtime.mount_root(
        Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new("AAAAAAAAAAAAAAAAAAAAAAAA").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("BBBBBBBBBBBBBBBBBBBBBBBB").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("CCCCCCCCCCCCCCCCCCCCCCCC").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("DDDDDDDDDDDDDDDDDDDDDDDD").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("EEEEEEEEEEEEEEEEEEEEEEEE").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("FFFFFFFFFFFFFFFFFFFFFFFF").style(bg_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new("GGGGGGGGGGGGGGGGGGGGGGGG").style(bg_style),
            )
            .into_descriptor(),
    );

    // Open a composite ConfirmModal component (RFC-0001 §9.2 pattern) via OverlayManager.
    // The body "Delete?" is shorter than the inner width (12), leaving blank padding cells
    // that MUST be wiped clean of both characters and underlying styles by `Clear`.
    let modal_id = runtime.open_modal(
        ModalConfig::new().trap_focus(true).close_on_escape(true),
        UiNode::component_of::<ConfirmModal>(ConfirmModalProps {
            title: SharedStr::from("Confirm"),
            body: SharedStr::from("Delete?"),
            width: 14,
            height: 3,
        }),
    );

    let renderer = RatatuiRenderer::new();
    let buffer = renderer
        .render_to_buffer(&mut runtime, main_root, 24, 7)
        .expect("render frame with modal");

    // Modal is 14x3 centered in 24x7 => x = (24 - 14) / 2 = 5, y = (7 - 3) / 2 = 2.
    let expected = [
        "AAAAAAAAAAAAAAAAAAAAAAAA",
        "BBBBBBBBBBBBBBBBBBBBBBBB",
        "CCCCC┌Confirm─────┐CCCCC",
        "DDDDD│Delete?     │DDDDD",
        "EEEEE└────────────┘EEEEE",
        "FFFFFFFFFFFFFFFFFFFFFFFF",
        "GGGGGGGGGGGGGGGGGGGGGGGG",
    ]
    .join("\n");
    assert_eq!(buffer_to_string(&buffer), expected);

    // Verify `Clear` reset both symbols AND styles in blank cells inside the modal box.
    // Cell (15, 3) is inside the modal body right after "Delete?": must be blank & reset.
    let cleared_cell = buffer.cell((15, 3)).expect("inner modal cell");
    assert_eq!(cleared_cell.symbol(), " ");
    assert_eq!(cleared_cell.fg, Color::Reset);
    assert_eq!(cleared_cell.bg, Color::Reset);
    assert!(cleared_cell.modifier.is_empty());

    // Verify cells outside the modal retain both underlying characters and styling.
    let outside_cell = buffer.cell((2, 3)).expect("outside modal cell");
    assert_eq!(outside_cell.symbol(), "D");
    assert_eq!(outside_cell.fg, Color::Red);
    assert_eq!(outside_cell.bg, Color::Blue);
    assert!(outside_cell.modifier.contains(Modifier::BOLD));

    // Closing the modal cleanly restores the underlying view on the next draw.
    assert!(runtime.close_overlay(modal_id));
    assert!(runtime.overlays.is_empty());

    let restored = renderer
        .render_to_buffer(&mut runtime, main_root, 24, 7)
        .expect("render restored frame");
    let expected_restored = [
        "AAAAAAAAAAAAAAAAAAAAAAAA",
        "BBBBBBBBBBBBBBBBBBBBBBBB",
        "CCCCCCCCCCCCCCCCCCCCCCCC",
        "DDDDDDDDDDDDDDDDDDDDDDDD",
        "EEEEEEEEEEEEEEEEEEEEEEEE",
        "FFFFFFFFFFFFFFFFFFFFFFFF",
        "GGGGGGGGGGGGGGGGGGGGGGGG",
    ]
    .join("\n");
    assert_eq!(buffer_to_string(&restored), expected_restored);
}

#[test]
fn snapshot_modal_positioned_via_modal_config_size_and_alignment() {
    let mut runtime = Runtime::new();
    let main_root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("11111111111111111111"))
            .child_with(Constraint::Length(1), UiNode::text("22222222222222222222"))
            .child_with(Constraint::Length(1), UiNode::text("33333333333333333333"))
            .child_with(Constraint::Length(1), UiNode::text("44444444444444444444"))
            .child_with(Constraint::Length(1), UiNode::text("55555555555555555555"))
            .into_descriptor(),
    );

    runtime.open_modal(
        ModalConfig::new()
            .width(Constraint::Length(12))
            .height(Constraint::Length(3))
            .alignment(Alignment::CENTER),
        UiNode::component_of::<BorderedBox>(BorderedBoxProps {
            title: SharedStr::from("Modal"),
            body: SharedStr::from("OK"),
        }),
    );

    let renderer = RatatuiRenderer::new();
    let buffer = renderer
        .render_to_buffer(&mut runtime, main_root, 20, 5)
        .expect("render sized modal");

    let expected = Buffer::with_lines([
        "11111111111111111111",
        "2222┌Modal─────┐2222",
        "3333│OK        │3333",
        "4444└──────────┘4444",
        "55555555555555555555",
    ]);
    assert_eq!(buffer, expected);
}

#[test]
fn snapshot_stacked_modals_render_in_z_order_with_clear() {
    let mut runtime = Runtime::new();
    let main_root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .child_with(Constraint::Length(1), UiNode::text("...................."))
            .into_descriptor(),
    );

    // Bottom modal: 16x5 centered => x=2, y=1
    let modal1 = runtime.open_modal(
        ModalConfig::new()
            .width(Constraint::Length(16))
            .height(Constraint::Length(5))
            .alignment(Alignment::CENTER),
        UiNode::component_of::<BorderedBox>(BorderedBoxProps {
            title: SharedStr::from("Outer"),
            body: SharedStr::from("OuterBody12345"),
        }),
    );

    // Top modal: 10x3 centered => x=5, y=2 (overlaps Outer's body)
    let modal2 = runtime.open_modal(
        ModalConfig::new()
            .width(Constraint::Length(10))
            .height(Constraint::Length(3))
            .alignment(Alignment::CENTER),
        UiNode::component_of::<BorderedBox>(BorderedBoxProps {
            title: SharedStr::from("Top"),
            body: SharedStr::from("Hi"),
        }),
    );

    let renderer = RatatuiRenderer::new();
    let stacked = renderer
        .render_to_buffer(&mut runtime, main_root, 20, 7)
        .expect("render stacked modals");

    let expected_stacked = [
        "....................",
        "..┌Outer─────────┐..",
        "..│Ou┌Top─────┐45│..",
        "..│  │Hi      │  │..",
        "..│  └────────┘  │..",
        "..└──────────────┘..",
        "....................",
    ]
    .join("\n");
    assert_eq!(buffer_to_string(&stacked), expected_stacked);

    // Close top modal -> Outer modal cleanly reappears intact.
    assert!(runtime.close_overlay(modal2));
    let after_close_top = renderer
        .render_to_buffer(&mut runtime, main_root, 20, 7)
        .expect("render after closing top modal");
    let expected_outer = [
        "....................",
        "..┌Outer─────────┐..",
        "..│OuterBody12345│..",
        "..│              │..",
        "..│              │..",
        "..└──────────────┘..",
        "....................",
    ]
    .join("\n");
    assert_eq!(buffer_to_string(&after_close_top), expected_outer);

    // Close bottom modal -> main view cleanly restored.
    assert!(runtime.close_overlay(modal1));
    assert!(runtime.overlays.is_empty());
}

#[test]
fn snapshot_clear_background_disabled_preserves_untouched_cells() {
    let mut runtime = Runtime::new();
    let main_root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("XXXXXXXXXX"))
            .into_descriptor(),
    );

    runtime.open_modal(
        ModalConfig::floating()
            .clear_background(false)
            .area(Rect::new(2, 0, 6, 1)),
        UiNode::text("HI"),
    );

    let renderer = RatatuiRenderer::new();
    let buffer = renderer
        .render_to_buffer(&mut runtime, main_root, 10, 1)
        .expect("render without clear");

    // Columns 2..4 overwritten by "HI", columns 4..8 keep underlying 'X' because clear_background is false.
    assert_eq!(buffer_to_string(&buffer), "XXHIXXXXXX");
}

// -----------------------------------------------------------------------------
// 2. Mouse Hit-Testing & Backdrop Blocking Tests
// -----------------------------------------------------------------------------

#[test]
fn modal_backdrop_blocks_mouse_hit_testing_on_underlying_layers() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Row::new()
            .child_with(
                Constraint::Length(10),
                tracked_leaf("bg_left", &trace, &reg),
            )
            .child_with(Constraint::Fill(1), tracked_leaf("bg_right", &trace, &reg))
            .into_descriptor(),
    );

    // Centered modal occupying Rect(10, 2, 10, 4) inside a 30x8 viewport with backdrop: true.
    let modal_id = runtime.open_modal(
        ModalConfig::new()
            .backdrop(true)
            .width(Constraint::Length(10))
            .height(Constraint::Length(4))
            .alignment(Alignment::CENTER),
        tracked_leaf("modal_btn", &trace, &reg),
    );
    runtime.layout(main_root, Rect::new(0, 0, 30, 8));

    let modal_btn = lookup_node(&reg, "modal_btn");
    let bg_left = lookup_node(&reg, "bg_left");

    // Clicking inside the modal hits `modal_btn`.
    assert_eq!(runtime.hit_test(main_root, 14, 3), Some(modal_btn));
    let res_inside = runtime.handle_event(main_root, &mouse_left_click(14, 3));
    assert_eq!(res_inside.target, Some(modal_btn));
    assert!(res_inside.is_stopped());

    // Clicking outside the modal (over `bg_left` at (2, 1)) MUST be blocked by backdrop: true!
    assert_eq!(runtime.hit_test(main_root, 2, 1), None);
    let res_outside = runtime.handle_event(main_root, &mouse_left_click(2, 1));
    assert_eq!(res_outside.target, None);

    // Only `modal_btn` received a click; `bg_left` was never clicked.
    let clicks: Vec<_> = trace
        .borrow()
        .iter()
        .filter(|s| s.starts_with("click:"))
        .cloned()
        .collect();
    assert_eq!(clicks, vec!["click:modal_btn"]);

    // After closing the modal, clicking (2, 1) hits `bg_left` normally.
    runtime.close_overlay(modal_id);
    assert_eq!(runtime.hit_test(main_root, 2, 1), Some(bg_left));
    let res_after = runtime.handle_event(main_root, &mouse_left_click(2, 1));
    assert_eq!(res_after.target, Some(bg_left));
}

#[test]
fn floating_overlay_with_backdrop_false_allows_mouse_fallthrough() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Row::new()
            .child_with(
                Constraint::Length(15),
                tracked_leaf("main_btn", &trace, &reg),
            )
            .child_with(Constraint::Fill(1), tracked_leaf("main_side", &trace, &reg))
            .into_descriptor(),
    );

    // Non-blocking toast in top-right corner Rect(20, 0, 10, 2).
    runtime.open_modal(
        ModalConfig::floating()
            .backdrop(false)
            .width(Constraint::Length(10))
            .height(Constraint::Length(2))
            .alignment(Alignment::TOP_RIGHT),
        tracked_leaf("toast", &trace, &reg),
    );
    runtime.layout(main_root, Rect::new(0, 0, 30, 8));

    let toast = lookup_node(&reg, "toast");
    let main_btn = lookup_node(&reg, "main_btn");

    // Click inside toast hits toast.
    assert_eq!(runtime.hit_test(main_root, 25, 1), Some(toast));

    // Click outside toast falls through to main_btn.
    assert_eq!(runtime.hit_test(main_root, 5, 4), Some(main_btn));
    let res = runtime.handle_event(main_root, &mouse_left_click(5, 4));
    assert_eq!(res.target, Some(main_btn));
    assert!(trace.borrow().contains(&"click:main_btn".to_string()));
}

#[test]
fn stacked_floating_over_blocking_modal_respects_backdrop_boundary() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Container::new()
            .child(tracked_leaf("main_view", &trace, &reg))
            .into_descriptor(),
    );

    // Layer 1: Blocking modal in center Rect(10, 2, 10, 4).
    runtime.open_modal(
        ModalConfig::new()
            .backdrop(true)
            .width(Constraint::Length(10))
            .height(Constraint::Length(4))
            .alignment(Alignment::CENTER),
        tracked_leaf("modal_body", &trace, &reg),
    );

    // Layer 2: Non-blocking floating badge in top-right Rect(24, 0, 6, 2).
    runtime.open_modal(
        ModalConfig::floating().area(Rect::new(24, 0, 6, 2)),
        tracked_leaf("badge", &trace, &reg),
    );

    runtime.layout(main_root, Rect::new(0, 0, 30, 8));

    let modal_body = lookup_node(&reg, "modal_body");
    let badge = lookup_node(&reg, "badge");

    // Hit inside floating badge -> hits badge.
    assert_eq!(runtime.hit_test(main_root, 25, 1), Some(badge));
    // Miss badge, hit inside modal -> falls through badge and hits modal_body.
    assert_eq!(runtime.hit_test(main_root, 15, 3), Some(modal_body));
    // Miss both badge and modal (over main_view at (1, 1)) -> blocked by modal's backdrop!
    assert_eq!(runtime.hit_test(main_root, 1, 1), None);
}

#[test]
fn backdrop_click_dismissal_closes_modal_and_restores_focus() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_btn", &trace, &reg))
            .into_descriptor(),
    );
    let base_btn = lookup_node(&reg, "base_btn");
    runtime.focus_node(base_btn).expect("focus base_btn");

    let modal_id = runtime.open_modal(
        ModalConfig::new()
            .backdrop(true)
            .close_on_backdrop_click(true)
            .width(Constraint::Length(10))
            .height(Constraint::Length(4))
            .alignment(Alignment::CENTER),
        tracked_leaf("modal_btn", &trace, &reg),
    );
    runtime.layout(main_root, Rect::new(0, 0, 30, 8));

    // Clicking inside the modal does NOT close it.
    let inside = runtime.handle_event(main_root, &mouse_left_click(14, 3));
    assert!(inside.is_stopped());
    assert!(runtime.overlays.is_open(modal_id));

    // Clicking on the backdrop outside the modal closes it and restores `base_btn` focus.
    let outside = runtime.handle_event(main_root, &mouse_left_click(1, 1));
    assert!(outside.is_stopped());
    assert!(!runtime.overlays.is_open(modal_id));
    assert_eq!(runtime.active_focus(), Some(base_btn));
}

// -----------------------------------------------------------------------------
// 3. Focus Trapping, Restoration & Out-of-Order Dismissal Tests
// -----------------------------------------------------------------------------

#[test]
fn open_modal_traps_focus_and_restores_exact_previous_focus_across_nesting() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let _main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_1", &trace, &reg))
            .child(tracked_leaf("base_2", &trace, &reg))
            .into_descriptor(),
    );

    let base_1 = lookup_node(&reg, "base_1");
    let base_2 = lookup_node(&reg, "base_2");

    runtime.focus_node(base_2).expect("focus base_2");
    assert_eq!(runtime.active_focus(), Some(base_2));
    assert_eq!(runtime.focus.depth(), 1);
    trace.borrow_mut().clear();

    // Open Modal 1 with trap_focus(true) -> blurs base_2, pushes focus layer.
    let modal1 = runtime.open_modal(
        ModalConfig::new().trap_focus(true),
        Column::new()
            .child(tracked_leaf("m1_ok", &trace, &reg))
            .child(tracked_leaf("m1_cancel", &trace, &reg)),
    );
    let m1_ok = lookup_node(&reg, "m1_ok");
    let m1_cancel = lookup_node(&reg, "m1_cancel");
    let m1_root = runtime.overlays.root_of(modal1).expect("modal1 root");

    assert_eq!(runtime.focus.depth(), 2);
    assert_eq!(runtime.active_focus(), None);

    // Attempting to focus a node in the base view fails with OutsideActiveContext.
    assert_eq!(
        runtime.focus_node(base_1),
        Err(FocusError::OutsideActiveContext {
            target: base_1,
            root: m1_root,
        })
    );

    // Tab traversal is strictly confined to Modal 1.
    assert_eq!(runtime.focus_next().current, Some(m1_ok));
    assert_eq!(runtime.focus_next().current, Some(m1_cancel));
    assert_eq!(runtime.focus_next().current, Some(m1_ok));
    assert_eq!(runtime.focus_next().current, Some(m1_cancel));

    // Open nested Modal 2 while m1_cancel holds focus.
    let modal2 = runtime.open_modal(
        ModalConfig::new().trap_focus(true).auto_focus(true),
        Column::new().child(tracked_leaf("m2_yes", &trace, &reg)),
    );
    let m2_yes = lookup_node(&reg, "m2_yes");
    assert_eq!(runtime.focus.depth(), 3);
    assert_eq!(runtime.active_focus(), Some(m2_yes));

    // Close Modal 2 -> blurs m2_yes, unmounts m2_yes, restores m1_cancel.
    assert!(runtime.close_overlay(modal2));
    assert_eq!(runtime.focus.depth(), 2);
    assert_eq!(runtime.active_focus(), Some(m1_cancel));
    assert!(!runtime.arena.contains(m2_yes));

    // Close Modal 1 -> blurs m1_cancel, unmounts m1 nodes, restores base_2.
    assert!(runtime.close_overlay(modal1));
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_2));
    assert!(!runtime.arena.contains(m1_ok));
    assert!(!runtime.arena.contains(m1_cancel));

    // Verify lifecycle sequence includes blur -> focus restoration and post-order unmount.
    let events = trace.borrow().clone();
    assert!(events.contains(&"blur:base_2".to_string()));
    assert!(events.contains(&"focus:m2_yes".to_string()));
    assert!(events.contains(&"blur:m2_yes".to_string()));
    assert!(events.contains(&"unmount:m2_yes".to_string()));
    assert!(events.contains(&"unmount:m1_ok".to_string()));
    assert!(events.contains(&"unmount:m1_cancel".to_string()));
    assert_eq!(events.last().map(String::as_str), Some("unmount:m1_cancel"));
    // Verify base_2 was restored with on_focus when Modal 1 closed.
    let last_focus = events.iter().rposition(|e| e == "focus:base_2");
    assert!(last_focus.is_some());
}

#[test]
fn out_of_order_modal_close_keeps_top_focus_and_restores_base_afterward() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let _main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_btn", &trace, &reg))
            .into_descriptor(),
    );
    let base_btn = lookup_node(&reg, "base_btn");
    runtime.focus_node(base_btn).expect("focus base_btn");

    let modal1 = runtime.open_modal(
        ModalConfig::new().trap_focus(true).auto_focus(true),
        Column::new().child(tracked_leaf("m1_btn", &trace, &reg)),
    );
    let m1_btn = lookup_node(&reg, "m1_btn");
    assert_eq!(runtime.active_focus(), Some(m1_btn));

    let modal2 = runtime.open_modal(
        ModalConfig::new().trap_focus(true).auto_focus(true),
        Column::new().child(tracked_leaf("m2_btn", &trace, &reg)),
    );
    let m2_btn = lookup_node(&reg, "m2_btn");
    assert_eq!(runtime.active_focus(), Some(m2_btn));
    assert_eq!(runtime.focus.depth(), 3);

    // Close bottom modal (modal1) out of order while modal2 is still open!
    assert!(runtime.close_overlay(modal1));
    assert!(!runtime.overlays.is_open(modal1));
    assert!(runtime.overlays.is_open(modal2));
    assert!(!runtime.arena.contains(m1_btn));
    // Top modal's focus remains untouched and stack depth decreased to 2.
    assert_eq!(runtime.active_focus(), Some(m2_btn));
    assert_eq!(runtime.focus.depth(), 2);

    // Now close modal2 -> restores directly to base_btn!
    assert!(runtime.close_overlay(modal2));
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_btn));
}

#[test]
fn non_trapping_overlay_preserves_base_focus() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let _main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_input", &trace, &reg))
            .into_descriptor(),
    );
    let base_input = lookup_node(&reg, "base_input");
    runtime.focus_node(base_input).expect("focus base_input");

    let toast_id = runtime.open_floating(UiNode::text("Saved!"));
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_input));

    assert!(runtime.close_overlay(toast_id));
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_input));
}

// -----------------------------------------------------------------------------
// 4. `ctx.overlays()` Component API, Escape Policy, Reactivity & Edge Cases
// -----------------------------------------------------------------------------

#[derive(Clone)]
struct LauncherProps {
    active_modal: Rc<RefCell<Option<OverlayId>>>,
    trace: TraceLog,
    registry: Rc<RefCell<Vec<(&'static str, NodeId)>>>,
}

impl Props for LauncherProps {}

enum LauncherMsg {
    OpenModal,
    CloseModal,
}

struct Launcher {
    active_modal: Rc<RefCell<Option<OverlayId>>>,
    trace: TraceLog,
    registry: Rc<RefCell<Vec<(&'static str, NodeId)>>>,
}

impl Component for Launcher {
    type Props = LauncherProps;
    type Message = LauncherMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            active_modal: props.active_modal.clone(),
            trace: props.trace.clone(),
            registry: props.registry.clone(),
        }
    }

    fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            LauncherMsg::OpenModal => {
                let close_cb = ctx.callback(|()| LauncherMsg::CloseModal);
                let id = ctx.overlays().open_modal(
                    ModalConfig::new()
                        .trap_focus(true)
                        .close_on_escape(true)
                        .width(Constraint::Length(12))
                        .height(Constraint::Length(3))
                        .alignment(Alignment::CENTER),
                    UiNode::component_of::<TrackedLeaf>(TrackedLeafProps {
                        name: "modal_close_btn",
                        trace: self.trace.clone(),
                        registry: self.registry.clone(),
                        stop_esc: false,
                        on_click: Some(close_cb),
                    })
                    .with_key("modal_close_btn")
                    .focusable(true),
                );
                *self.active_modal.borrow_mut() = Some(id);
                ShouldRender::No
            }
            LauncherMsg::CloseModal => {
                if let Some(id) = self.active_modal.borrow_mut().take() {
                    ctx.overlays().close(id);
                }
                ShouldRender::No
            }
        }
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::text("Launcher Background")
    }
}

#[test]
fn component_opens_and_closes_modal_via_ctx_overlays() {
    let mut runtime = Runtime::new();
    let active_modal = Rc::new(RefCell::new(None));
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let root = runtime.mount_root(ComponentDescriptor::of::<Launcher>(
        LauncherProps {
            active_modal: active_modal.clone(),
            trace: trace.clone(),
            registry: reg.clone(),
        },
        NodeKey::explicit("launcher"),
    ));
    let base_arena_len = runtime.arena.len();

    // Send OpenModal message -> component calls `ctx.overlays().open_modal(...)`.
    runtime.send_message(root, LauncherMsg::OpenModal);
    runtime.flush();

    let modal_id = active_modal.borrow().expect("modal_id stored by component");
    assert!(runtime.overlays.is_open(modal_id));
    assert_eq!(runtime.overlays.len(), 1);
    assert_eq!(runtime.focus.depth(), 2);

    // Lay out and click the modal button, which triggers its close callback -> `ctx.overlays().close(id)`.
    runtime.layout(root, Rect::new(0, 0, 20, 5));
    let res = runtime.handle_event(root, &mouse_left_click(10, 2));
    assert!(res.is_stopped());
    assert!(runtime.is_dirty());

    runtime.flush();
    assert!(!runtime.overlays.is_open(modal_id));
    assert!(runtime.overlays.is_empty());
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.arena.len(), base_arena_len);
}

#[test]
fn close_on_escape_dismisses_top_modal_unless_consumed_by_inner_handler() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_btn", &trace, &reg))
            .into_descriptor(),
    );
    let base_btn = lookup_node(&reg, "base_btn");
    runtime.focus_node(base_btn).expect("focus base_btn");

    // Bottom modal: close_on_escape = false
    let persistent_id = runtime.open_modal(
        ModalConfig::new().close_on_escape(false),
        tracked_leaf("persistent", &trace, &reg),
    );

    // Middle modal: close_on_escape = true (does NOT stop Esc)
    let dismissible_id = runtime.open_modal(
        ModalConfig::new().close_on_escape(true).auto_focus(true),
        tracked_leaf("dismissible", &trace, &reg),
    );

    // Top modal: close_on_escape = true, BUT inner component consumes Esc!
    let guarded_id = runtime.open_modal(
        ModalConfig::new().close_on_escape(true).auto_focus(true),
        UiNode::component_of::<TrackedLeaf>(TrackedLeafProps {
            name: "guarded",
            trace: trace.clone(),
            registry: reg.clone(),
            stop_esc: true,
            on_click: None,
        })
        .with_key("guarded")
        .focusable(true),
    );

    // 1. Pressing Esc while guarded modal is on top: inner handler consumes Esc, modal stays open.
    let res1 = runtime.handle_event(main_root, &esc_key());
    assert!(res1.is_stopped());
    assert!(runtime.overlays.is_open(guarded_id));
    assert!(trace.borrow().contains(&"esc:guarded".to_string()));

    // Manually close guarded modal so dismissible modal is now on top.
    assert!(runtime.close_overlay(guarded_id));
    assert_eq!(runtime.overlays.top().map(|e| e.id), Some(dismissible_id));

    // 2. Pressing Esc closes dismissible modal automatically.
    let res2 = runtime.handle_event(main_root, &esc_key());
    assert!(res2.is_stopped());
    assert!(!runtime.overlays.is_open(dismissible_id));
    assert!(runtime.overlays.is_open(persistent_id));

    // 3. Pressing Esc while persistent modal (`close_on_escape: false`) is on top does NOT close it.
    let res3 = runtime.handle_event(main_root, &esc_key());
    assert!(!res3.is_stopped());
    assert!(runtime.overlays.is_open(persistent_id));

    // Closing persistent modal restores base_btn focus.
    assert!(runtime.close_overlay(persistent_id));
    assert_eq!(runtime.active_focus(), Some(base_btn));
}

#[derive(Clone)]
struct ReactiveModalProps {
    label: Signal<String>,
}

impl Props for ReactiveModalProps {}

struct ReactiveModal;

impl Component for ReactiveModal {
    type Props = ReactiveModalProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let text = props.label.get(ctx);
        let accent = ctx.theme().palette.accent;
        TextNode::new(text).style(Style::new().fg(accent)).into()
    }
}

#[test]
fn reactive_signal_and_theme_work_inside_modal_and_cleanup_on_close() {
    let mut runtime = Runtime::new();
    let label_sig = runtime.reactive_graph.create_signal("Step 1".to_string());
    let main_root = runtime.mount_root(
        Column::new()
            .child_with(Constraint::Length(1), UiNode::text("................"))
            .child_with(Constraint::Length(1), UiNode::text("................"))
            .child_with(Constraint::Length(1), UiNode::text("................"))
            .into_descriptor(),
    );

    let modal_id = runtime.open_modal(
        ModalConfig::new()
            .width(Constraint::Length(8))
            .height(Constraint::Length(1))
            .alignment(Alignment::CENTER),
        UiNode::component_of::<ReactiveModal>(ReactiveModalProps { label: label_sig }),
    );
    let modal_root = runtime.overlays.root_of(modal_id).expect("modal root");

    let renderer = RatatuiRenderer::new();
    let buf1 = renderer
        .render_to_buffer(&mut runtime, main_root, 16, 3)
        .expect("render step 1");
    assert_eq!(
        buffer_to_string(&buf1),
        "................\n....Step 1  ....\n................"
    );

    // Mutate the signal and flush -> overlay re-renders in place!
    label_sig.set(&runtime, "Step 2".to_string());
    assert!(runtime.flush() >= 1);

    // Also update root Theme -> overlay automatically inherits Signal<Theme>!
    let mut custom_theme = Theme::default();
    custom_theme.palette.accent = Color::Green;
    runtime.set_theme(custom_theme);
    assert!(runtime.flush() >= 1);

    let buf2 = renderer
        .render_to_buffer(&mut runtime, main_root, 16, 3)
        .expect("render step 2");
    assert_eq!(
        buffer_to_string(&buf2),
        "................\n....Step 2  ....\n................"
    );
    assert_eq!(buf2.cell((4, 1)).expect("modal cell").fg, Color::Green);

    // Closing the modal unmounts it and cleans up subscriptions.
    assert!(runtime.close_overlay(modal_id));
    assert!(!runtime.arena.contains(modal_root));
    assert!(
        runtime
            .reactive_graph
            .node_subscriptions(modal_root)
            .is_empty()
    );
}

#[test]
fn overlay_update_and_same_frame_open_close_are_clean() {
    let mut runtime = Runtime::new();
    let main_root = runtime.mount_root(UiNode::text("Main").into_descriptor_or_stack());
    let base_arena_len = runtime.arena.len();

    // Queue open and close in the same frame before reconciling.
    let handle = runtime.overlays.handle();
    let transient = handle.open_modal(ModalConfig::new(), UiNode::text("Transient"));
    handle.close(transient);
    assert!(runtime.is_dirty());
    runtime.flush();

    assert!(runtime.overlays.is_empty());
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.arena.len(), base_arena_len);

    // Closing an already-closed ID is a safe no-op.
    assert!(!runtime.close_overlay(transient));

    // Open an overlay and update its root content in-place.
    let id = runtime.open_modal(
        ModalConfig::new()
            .width(Constraint::Length(6))
            .height(Constraint::Length(1))
            .alignment(Alignment::TOP_LEFT),
        UiNode::text("Before"),
    );
    let renderer = RatatuiRenderer::new();
    let buf1 = renderer
        .render_to_buffer(&mut runtime, main_root, 6, 1)
        .expect("render before");
    assert_eq!(buffer_to_string(&buf1), "Before");

    runtime.overlays.update(id, UiNode::text("After!"));
    runtime.flush();
    let buf2 = renderer
        .render_to_buffer(&mut runtime, main_root, 6, 1)
        .expect("render after");
    assert_eq!(buffer_to_string(&buf2), "After!");

    let closed_all = runtime.close_all_overlays();
    assert_eq!(closed_all, vec![id]);
    assert!(runtime.overlays.is_empty());
}

// -----------------------------------------------------------------------------
// 5. Keyboard Tab / Shift+Tab Trapping & Unmounted Saved Focus Recovery
// -----------------------------------------------------------------------------

fn tab_key() -> UiEvent {
    UiEvent::key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
}

fn shift_tab_key() -> UiEvent {
    UiEvent::key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT))
}

#[test]
fn tab_and_shift_tab_events_stay_trapped_and_esc_fires_on_focus_restoration() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_1", &trace, &reg))
            .child(tracked_leaf("base_2", &trace, &reg))
            .into_descriptor(),
    );

    let base_2 = lookup_node(&reg, "base_2");
    runtime.focus_node(base_2).expect("focus base_2");
    trace.borrow_mut().clear();

    runtime.open_modal(
        ModalConfig::new().trap_focus(true).close_on_escape(true),
        Column::new()
            .child(tracked_leaf("modal_second", &trace, &reg).tab_index(2))
            .child(tracked_leaf("modal_first", &trace, &reg).tab_index(1))
            .child(tracked_leaf("modal_disabled", &trace, &reg).disabled(true)),
    );
    let modal_first = lookup_node(&reg, "modal_first");
    let modal_second = lookup_node(&reg, "modal_second");

    // Tab cycles strictly within modal: modal_first -> modal_second -> modal_first.
    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_first));

    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_second));

    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_first));

    // Shift+Tab cycles backward strictly within modal: modal_first -> modal_second.
    assert!(
        runtime
            .handle_event(main_root, &shift_tab_key())
            .is_stopped()
    );
    assert_eq!(runtime.active_focus(), Some(modal_second));

    // Pressing Esc closes the modal and restores focus (`on_focus`) to exact prior NodeId `base_2`.
    assert!(runtime.handle_event(main_root, &esc_key()).is_stopped());
    assert!(runtime.overlays.is_empty());
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_2));

    let focus_events: Vec<_> = trace
        .borrow()
        .iter()
        .filter(|s| s.starts_with("focus:") || s.starts_with("blur:"))
        .cloned()
        .collect();
    assert_eq!(
        focus_events,
        vec![
            "blur:base_2",
            "focus:modal_first",
            "blur:modal_first",
            "focus:modal_second",
            "blur:modal_second",
            "focus:modal_first",
            "blur:modal_first",
            "focus:modal_second",
            "blur:modal_second",
            "focus:base_2",
        ]
    );
}

#[derive(Clone)]
struct DynamicBaseProps {
    show_middle: Signal<bool>,
    trace: TraceLog,
    registry: Rc<RefCell<Vec<(&'static str, NodeId)>>>,
}

impl Props for DynamicBaseProps {}

struct DynamicBase;

impl Component for DynamicBase {
    type Props = DynamicBaseProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let mut col = Column::new().child(tracked_leaf("base_a", &props.trace, &props.registry));
        if props.show_middle.get(ctx) {
            col = col.child(tracked_leaf("base_b", &props.trace, &props.registry));
        }
        col.child(tracked_leaf("base_c", &props.trace, &props.registry))
            .into_node()
    }
}

#[test]
fn closing_modal_recovers_focus_when_saved_base_node_unmounted_in_background() {
    let mut runtime = Runtime::new();
    let show_middle = runtime.reactive_graph.create_signal(true);
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(ComponentDescriptor::of::<DynamicBase>(
        DynamicBaseProps {
            show_middle,
            trace: trace.clone(),
            registry: reg.clone(),
        },
        NodeKey::explicit("dynamic_base"),
    ));

    let base_b = lookup_node(&reg, "base_b");
    let base_c = lookup_node(&reg, "base_c");

    runtime.focus_node(base_b).expect("focus base_b");
    assert_eq!(runtime.active_focus(), Some(base_b));

    // Open a focus-trapping modal and focus its inner button.
    runtime.open_modal(
        ModalConfig::new()
            .trap_focus(true)
            .close_on_escape(true)
            .auto_focus(true),
        Column::new().child(tracked_leaf("modal_ok", &trace, &reg)),
    );
    let modal_ok = lookup_node(&reg, "modal_ok");
    assert_eq!(runtime.active_focus(), Some(modal_ok));

    // Unmount `base_b` in the underlying view while the modal is open.
    show_middle.set(&runtime, false);
    runtime.flush();
    assert!(!runtime.arena.contains(base_b));
    assert_eq!(runtime.active_focus(), Some(modal_ok));

    // Closing the modal via Esc must NOT restore unmounted `base_b`; it recovers to `base_c`.
    trace.borrow_mut().clear();
    assert!(runtime.handle_event(main_root, &esc_key()).is_stopped());
    assert!(runtime.overlays.is_empty());
    assert_eq!(runtime.focus.depth(), 1);
    assert_eq!(runtime.active_focus(), Some(base_c));
    assert!(runtime.arena.get(base_c).expect("base_c").is_focused());
    assert!(trace.borrow().contains(&"focus:base_c".to_string()));
}

#[test]
fn passive_toast_above_modal_preserves_modal_tab_trap_and_esc_dismissal() {
    let mut runtime = Runtime::new();
    let trace = new_trace();
    let reg = Rc::new(RefCell::new(Vec::new()));

    let main_root = runtime.mount_root(
        Column::new()
            .child(tracked_leaf("base_btn", &trace, &reg))
            .into_descriptor(),
    );
    let base_btn = lookup_node(&reg, "base_btn");
    runtime.focus_node(base_btn).expect("focus base_btn");

    let modal_id = runtime.open_modal(
        ModalConfig::new().trap_focus(true).close_on_escape(true),
        Column::new()
            .child(tracked_leaf("modal_1", &trace, &reg))
            .child(tracked_leaf("modal_2", &trace, &reg)),
    );
    let toast_id = runtime.open_floating(UiNode::text("Copied!"));

    let modal_1 = lookup_node(&reg, "modal_1");
    let modal_2 = lookup_node(&reg, "modal_2");

    // Tab stays trapped inside the modal even with a passive floating toast above it.
    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_1));
    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_2));
    assert!(runtime.handle_event(main_root, &tab_key()).is_stopped());
    assert_eq!(runtime.active_focus(), Some(modal_1));

    // Esc skips the passive toast, closes the modal, and restores base_btn focus.
    assert!(runtime.handle_event(main_root, &esc_key()).is_stopped());
    assert!(!runtime.overlays.is_open(modal_id));
    assert!(runtime.overlays.is_open(toast_id));
    assert_eq!(runtime.active_focus(), Some(base_btn));
}

trait UiNodeExt {
    fn into_descriptor_or_stack(self) -> ComponentDescriptor;
}

impl UiNodeExt for UiNode {
    fn into_descriptor_or_stack(self) -> ComponentDescriptor {
        match self {
            UiNode::Text(t) => t.into_descriptor(),
            UiNode::Component(d) => d,
            UiNode::Layout(l) => l.into_descriptor(),
            _ => Container::new().into_descriptor(),
        }
    }
}
