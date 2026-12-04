//! Integration tests for `nyrui_core::layout` primitives and the Phase 4 top-down Layout Pass.

use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::id::{Key, NodeId, NodeKey};
use nyrui_core::layout::{
    Alignment, Column, Constraint, Container, Direction, Flex, Grid, HorizontalAlignment,
    LayoutKind, LayoutSolver, Padding, Rect, ResizedNode, Row, ScrollArea, ScrollAreaMsg,
    ScrollAreaState, SizeConstraints, Spacer, Spacing, SplitPane, SplitPaneMsg, SplitPaneState,
    Stack, VerticalAlignment, compute_layout,
};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::Props;
use nyrui_core::reactivity::Signal;
use nyrui_core::runtime::Runtime;

use ratatui::buffer::Buffer;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// -----------------------------------------------------------------------------
// Helper utilities
// -----------------------------------------------------------------------------

fn children_of(runtime: &Runtime, id: NodeId) -> Vec<NodeId> {
    runtime
        .arena
        .get(id)
        .expect("node must exist in arena")
        .children
        .clone()
}

fn rect_of(runtime: &Runtime, id: NodeId) -> Rect {
    runtime.rect(id).expect("node rect must exist in arena")
}

// -----------------------------------------------------------------------------
// Row & Column Linear Layout Tests
// -----------------------------------------------------------------------------

#[test]
fn row_horizontal_splits_exact_rects() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Row::new()
            .child_with(Constraint::Length(15), UiNode::text("Sidebar"))
            .child_with(Constraint::Fill(1), UiNode::text("Main"))
            .child_with(Constraint::Length(25), UiNode::text("Inspector"))
            .into_descriptor(),
    );

    let viewport = Rect::new(0, 0, 100, 30);
    let report = runtime.layout(root, viewport);

    assert_eq!(report.nodes_laid_out, 4);
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 100, 30));

    let children = children_of(&runtime, root);
    assert_eq!(children.len(), 3);
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(0, 0, 15, 30));
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(15, 0, 60, 30));
    assert_eq!(rect_of(&runtime, children[2]), Rect::new(75, 0, 25, 30));
}

#[test]
fn column_vertical_splits_with_spacing_and_origin_offset() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .spacing(1)
            .child_with(Constraint::Length(3), UiNode::text("Header"))
            .child_with(Constraint::Fill(1), UiNode::text("Content"))
            .child_with(Constraint::Length(2), UiNode::text("Footer"))
            .into_descriptor(),
    );

    // Non-zero viewport origin verifies coordinate offset propagation
    let viewport = Rect::new(10, 5, 80, 24);
    runtime.layout(root, viewport);

    assert_eq!(rect_of(&runtime, root), Rect::new(10, 5, 80, 24));
    let children = children_of(&runtime, root);
    assert_eq!(children.len(), 3);
    // Header: y = 5..8 (height 3), gap at y = 8
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(10, 5, 80, 3));
    // Content: y = 9..26 (height 24 - 3 - 2 - 2 gaps = 17), gap at y = 26
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(10, 9, 80, 17));
    // Footer: y = 27..29 (height 2)
    assert_eq!(rect_of(&runtime, children[2]), Rect::new(10, 27, 80, 2));
}

#[test]
fn row_and_column_padding_and_overlap_spacing() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Row::new()
            .padding(Padding::symmetric(2, 4))
            .spacing(Spacing::Overlap(1))
            .child_with(Constraint::Length(10), UiNode::text("A"))
            .child_with(Constraint::Length(10), UiNode::text("B"))
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 50, 20));
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 50, 20));

    let children = children_of(&runtime, root);
    // Inner content area is (4, 2, 42, 16)
    // With Overlap(1), B starts at x = 4 + 10 - 1 = 13
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(4, 2, 10, 16));
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(13, 2, 10, 16));
}

#[test]
fn row_flex_modes_and_parent_constraints_list() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Row::new()
            .flex(Flex::SpaceBetween)
            .constraints([Constraint::Length(10), Constraint::Length(20)])
            .child(UiNode::text("Left"))
            .child(UiNode::text("Right"))
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 80, 10));
    let children = children_of(&runtime, root);
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(0, 0, 10, 10));
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(60, 0, 20, 10));
}

#[test]
fn column_flex_center_keeps_fixed_heights() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .flex(Flex::Center)
            .child_with(Constraint::Length(4), UiNode::text("Top"))
            .child_with(Constraint::Length(6), UiNode::text("Bottom"))
            .into_descriptor(),
    );

    // Total child height = 10 in 24-row viewport -> centered at y = 7
    runtime.layout(root, Rect::new(0, 0, 40, 24));
    let children = children_of(&runtime, root);
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(0, 7, 40, 4));
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(0, 11, 40, 6));
}

// -----------------------------------------------------------------------------
// Nested Row and Column Dashboard Tree (Exact Coordinate Matrix)
// -----------------------------------------------------------------------------

#[test]
fn nested_row_and_column_dashboard_exact_rects() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            // Header Row (height 3)
            .child(
                Row::new()
                    .constraint(Constraint::Length(3))
                    .child_with(Constraint::Length(20), UiNode::text("Brand"))
                    .child(Spacer::new())
                    .child_with(Constraint::Length(15), UiNode::text("UserStatus")),
            )
            // Body Row (fills remaining height: 30 - 3 - 1 = 26)
            .child(
                Row::new()
                    .constraint(Constraint::Fill(1))
                    // Sidebar Column (width 24, uniform padding 1 -> inner 22x24)
                    .child(
                        Column::new()
                            .constraint(Constraint::Length(24))
                            .padding(Padding::all(1))
                            .spacing(1)
                            .child_with(Constraint::Length(2), UiNode::text("Nav 1"))
                            .child_with(Constraint::Length(2), UiNode::text("Nav 2"))
                            .child_with(Constraint::Length(2), UiNode::text("Nav 3")),
                    )
                    // Main Column (width 100 - 24 = 76, height 26)
                    .child(
                        Column::new()
                            .constraint(Constraint::Fill(1))
                            // Top Metrics Row (height 6, spacing 2 -> 3 cards: (76 - 4) / 3 = 24 each)
                            .child(
                                Row::new()
                                    .constraint(Constraint::Length(6))
                                    .spacing(2)
                                    .child_with(Constraint::Fill(1), UiNode::text("Metric A"))
                                    .child_with(Constraint::Fill(1), UiNode::text("Metric B"))
                                    .child_with(Constraint::Fill(1), UiNode::text("Metric C")),
                            )
                            // Bottom Content Container (height 20, padding v=1, h=2 -> inner 72x18)
                            .child(
                                Container::new()
                                    .constraint(Constraint::Fill(1))
                                    .padding(Padding::symmetric(1, 2))
                                    .child(UiNode::text("Detail Pane")),
                            ),
                    ),
            )
            // Footer Row (height 1)
            .child(
                Row::new()
                    .constraint(Constraint::Length(1))
                    .child_with(Constraint::Percentage(50), UiNode::text("Shortcuts"))
                    .child_with(Constraint::Percentage(50), UiNode::text("v0.1.0")),
            )
            .into_descriptor(),
    );

    let viewport = Rect::new(0, 0, 100, 30);
    let report = LayoutSolver::compute(&mut runtime.arena, root, viewport);

    // Total nodes:
    // 1 root + 3 rows (header, body, footer) + 3 header children
    // + 2 body columns (sidebar, main) + 3 sidebar nav items
    // + 2 main children (metrics row, content container) + 3 metric cards + 1 detail text
    // + 2 footer children = 20 nodes
    assert_eq!(report.nodes_laid_out, 20);
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 100, 30));

    let root_children = children_of(&runtime, root);
    let header_id = root_children[0];
    let body_id = root_children[1];
    let footer_id = root_children[2];

    // Header Row: (0, 0, 100, 3)
    assert_eq!(rect_of(&runtime, header_id), Rect::new(0, 0, 100, 3));
    let header_children = children_of(&runtime, header_id);
    assert_eq!(
        rect_of(&runtime, header_children[0]),
        Rect::new(0, 0, 20, 3)
    );
    assert_eq!(
        rect_of(&runtime, header_children[1]),
        Rect::new(20, 0, 65, 3) // Spacer absorbs 100 - 20 - 15 = 65
    );
    assert_eq!(
        rect_of(&runtime, header_children[2]),
        Rect::new(85, 0, 15, 3)
    );

    // Body Row: (0, 3, 100, 26)
    assert_eq!(rect_of(&runtime, body_id), Rect::new(0, 3, 100, 26));
    let body_children = children_of(&runtime, body_id);
    let sidebar_id = body_children[0];
    let main_id = body_children[1];

    // Sidebar Column: (0, 3, 24, 26), inner padded area (1, 4, 22, 24)
    assert_eq!(rect_of(&runtime, sidebar_id), Rect::new(0, 3, 24, 26));
    let nav_items = children_of(&runtime, sidebar_id);
    assert_eq!(rect_of(&runtime, nav_items[0]), Rect::new(1, 4, 22, 2));
    assert_eq!(rect_of(&runtime, nav_items[1]), Rect::new(1, 7, 22, 2));
    assert_eq!(rect_of(&runtime, nav_items[2]), Rect::new(1, 10, 22, 2));

    // Main Column: (24, 3, 76, 26)
    assert_eq!(rect_of(&runtime, main_id), Rect::new(24, 3, 76, 26));
    let main_children = children_of(&runtime, main_id);
    let metrics_row_id = main_children[0];
    let content_container_id = main_children[1];

    // Metrics Row: (24, 3, 76, 6), 3 Fill(1) cards with spacing 2 => widths 24, 24, 24
    assert_eq!(rect_of(&runtime, metrics_row_id), Rect::new(24, 3, 76, 6));
    let cards = children_of(&runtime, metrics_row_id);
    assert_eq!(rect_of(&runtime, cards[0]), Rect::new(24, 3, 24, 6));
    assert_eq!(rect_of(&runtime, cards[1]), Rect::new(50, 3, 24, 6));
    assert_eq!(rect_of(&runtime, cards[2]), Rect::new(76, 3, 24, 6));

    // Content Container: (24, 9, 76, 20), padding symmetric(1, 2) -> child at (26, 10, 72, 18)
    assert_eq!(
        rect_of(&runtime, content_container_id),
        Rect::new(24, 9, 76, 20)
    );
    let detail_id = children_of(&runtime, content_container_id)[0];
    assert_eq!(rect_of(&runtime, detail_id), Rect::new(26, 10, 72, 18));

    // Footer Row: (0, 29, 100, 1)
    assert_eq!(rect_of(&runtime, footer_id), Rect::new(0, 29, 100, 1));
    let footer_children = children_of(&runtime, footer_id);
    assert_eq!(
        rect_of(&runtime, footer_children[0]),
        Rect::new(0, 29, 50, 1)
    );
    assert_eq!(
        rect_of(&runtime, footer_children[1]),
        Rect::new(50, 29, 50, 1)
    );
}

// -----------------------------------------------------------------------------
// Stack, Container & Spacer Tests
// -----------------------------------------------------------------------------

#[test]
fn stack_overlay_assigns_shared_rect_and_centers_modal_container() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Stack::new()
            .clear_background(true)
            .child(UiNode::text("Base Screen"))
            .child(
                Container::new()
                    .width(Constraint::Length(40))
                    .height(Constraint::Length(10))
                    .alignment(Alignment::CENTER)
                    .padding(Padding::all(1))
                    .child(UiNode::text("Modal Dialog Body")),
            )
            .into_descriptor(),
    );

    // Verify Stack clear_background metadata is preserved
    match &runtime.arena.get(root).expect("root exists").layout {
        Some(LayoutKind::Stack(spec)) => assert!(spec.clear_background),
        other => panic!("expected Stack layout, got {other:?}"),
    }

    runtime.layout(root, Rect::new(0, 0, 80, 24));
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 80, 24));

    let layers = children_of(&runtime, root);
    let base_id = layers[0];
    let modal_box_id = layers[1];
    let modal_body_id = children_of(&runtime, modal_box_id)[0];

    // Base receives full stack area
    assert_eq!(rect_of(&runtime, base_id), Rect::new(0, 0, 80, 24));
    // Modal box is centered 40x10 inside 80x24 => (20, 7, 40, 10)
    assert_eq!(rect_of(&runtime, modal_box_id), Rect::new(20, 7, 40, 10));
    // Modal body is inset by Padding::all(1) => (21, 8, 38, 8)
    assert_eq!(rect_of(&runtime, modal_body_id), Rect::new(21, 8, 38, 8));
}

#[test]
fn container_constraints_alignment_and_axis_inference_in_row() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Row::new()
            // Container infers horizontal constraint from its `width`
            .child(
                Container::new()
                    .width(Constraint::Length(20))
                    .height(Constraint::Length(6))
                    .alignment(Alignment::BOTTOM_LEFT)
                    .padding(Padding::horizontal(2))
                    .child(UiNode::text("BottomLeft")),
            )
            // Container overrides parent-axis allocation with `.constraint(...)`,
            // then constrains & centers its own box inside that allocated slot
            .child(
                Container::new()
                    .constraint(Constraint::Fill(1))
                    .size_constraints(
                        SizeConstraints::new()
                            .width(Constraint::Percentage(50))
                            .min_width(10)
                            .max_width(20)
                            .height(Constraint::Length(4)),
                    )
                    .alignment(Alignment::new(
                        HorizontalAlignment::End,
                        VerticalAlignment::Center,
                    ))
                    .child(UiNode::text("RightCentered")),
            )
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 80, 20));
    let children = children_of(&runtime, root);

    // Child 0: allocated (0, 0, 20, 20), box 20x6 bottom-left => (0, 14, 20, 6)
    assert_eq!(rect_of(&runtime, children[0]), Rect::new(0, 14, 20, 6));
    let c0_inner = children_of(&runtime, children[0])[0];
    assert_eq!(rect_of(&runtime, c0_inner), Rect::new(2, 14, 16, 6));

    // Child 1: allocated (20, 0, 60, 20). 50% of 60 = 30, clamped by max_width(20) => 20x4.
    // Aligned (End, Center) within (20, 0, 60, 20) => x = 20 + 40 = 60, y = 0 + 8 = 8.
    assert_eq!(rect_of(&runtime, children[1]), Rect::new(60, 8, 20, 4));
    let c1_inner = children_of(&runtime, children[1])[0];
    assert_eq!(rect_of(&runtime, c1_inner), Rect::new(60, 8, 20, 4));
}

#[test]
fn spacer_weighted_and_fixed_variants() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Row::new()
            .child_with(Constraint::Length(10), UiNode::text("Start"))
            .child(Spacer::fill(1))
            .child_with(Constraint::Length(10), UiNode::text("Mid"))
            .child(Spacer::fill(2))
            .child(Spacer::length(5))
            .child_with(Constraint::Length(10), UiNode::text("End"))
            .into_descriptor(),
    );

    // Remaining width for fill spacers: 95 - (10 + 10 + 5 + 10) = 60 -> 1:2 split => 20 and 40
    runtime.layout(root, Rect::new(0, 0, 95, 5));
    let c = children_of(&runtime, root);
    assert_eq!(rect_of(&runtime, c[0]), Rect::new(0, 0, 10, 5));
    assert_eq!(rect_of(&runtime, c[1]), Rect::new(10, 0, 20, 5));
    assert_eq!(rect_of(&runtime, c[2]), Rect::new(30, 0, 10, 5));
    assert_eq!(rect_of(&runtime, c[3]), Rect::new(40, 0, 40, 5));
    assert_eq!(rect_of(&runtime, c[4]), Rect::new(80, 0, 5, 5));
    assert_eq!(rect_of(&runtime, c[5]), Rect::new(85, 0, 10, 5));
}

// -----------------------------------------------------------------------------
// Reactive Components + Reconciliation + Resize Tracking Integration
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatefulBoxProps {
    label: &'static str,
    mounts: Rc<Cell<usize>>,
}

impl Props for StatefulBoxProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.label == other.label
    }
}

#[derive(Debug)]
struct StatefulBox {
    counter: u32,
}

impl Component for StatefulBox {
    type Props = StatefulBoxProps;
    type Message = u32;

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self { counter: 1 }
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        self.counter += msg;
        ShouldRender::Yes
    }

    fn on_mount(&mut self, _ctx: &mut ComponentContext<Self>) {}

    fn render(&self, props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        props.mounts.set(props.mounts.get() + 1);
        Container::new()
            .padding(Padding::all(1))
            .child(UiNode::text(format!("{}: {}", props.label, self.counter)))
            .into_node()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AppProps {
    sidebar_width: Signal<u16>,
    show_footer: Signal<bool>,
    box_renders: Rc<Cell<usize>>,
}

impl Props for AppProps {}

#[derive(Debug)]
struct AppRoot;

impl Component for AppRoot {
    type Props = AppProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let sidebar_w = props.sidebar_width.get(ctx);
        let show_footer = props.show_footer.get(ctx);

        Column::new()
            .child(
                Row::new()
                    .constraint(Constraint::Fill(1))
                    .child_with(Constraint::Length(sidebar_w), UiNode::text("Sidebar"))
                    .child_with(
                        Constraint::Fill(1),
                        UiNode::component_of::<StatefulBox>(StatefulBoxProps {
                            label: "Main",
                            mounts: props.box_renders.clone(),
                        })
                        .with_key("main-box"),
                    ),
            )
            .child_opt(show_footer.then(|| {
                Container::new()
                    .constraint(Constraint::Length(2))
                    .child(UiNode::text("Footer"))
                    .with_key("footer")
            }))
            .into_node()
    }
}

#[test]
fn component_reconciliation_preserves_state_and_updates_cached_rects() {
    let mut runtime = Runtime::new();
    let sidebar_width = runtime.reactive_graph.create_signal(20u16);
    let show_footer = runtime.reactive_graph.create_signal(true);
    let box_renders = Rc::new(Cell::new(0));

    let root = runtime.mount_root(ComponentDescriptor::of::<AppRoot>(
        AppProps {
            sidebar_width,
            show_footer,
            box_renders: box_renders.clone(),
        },
        NodeKey::Explicit(Key::from("app")),
    ));

    let viewport = Rect::new(0, 0, 80, 24);
    let pass1 = runtime.layout(root, viewport);
    assert!(!pass1.resized_nodes.is_empty());

    let col_id = children_of(&runtime, root)[0];
    let col_children = children_of(&runtime, col_id);
    let row_id = col_children[0];
    let footer_id = col_children[1];
    let row_children = children_of(&runtime, row_id);
    let sidebar_id = row_children[0];
    let main_box_id = row_children[1];
    let main_container_id = children_of(&runtime, main_box_id)[0];
    let main_text_id = children_of(&runtime, main_container_id)[0];

    assert_eq!(rect_of(&runtime, sidebar_id), Rect::new(0, 0, 20, 22));
    assert_eq!(rect_of(&runtime, main_box_id), Rect::new(20, 0, 60, 22));
    assert_eq!(rect_of(&runtime, main_text_id), Rect::new(21, 1, 58, 20));
    assert_eq!(rect_of(&runtime, footer_id), Rect::new(0, 22, 80, 2));

    // Steady-state re-layout reports zero resized nodes
    let steady = runtime.layout(root, viewport);
    assert!(steady.resized_nodes.is_empty());

    // Mutate StatefulBox internal state directly via message
    runtime.send_message(main_box_id, 41u32);
    runtime.flush();

    // Update layout signals: widen sidebar to 30 and hide footer
    runtime.batch(|cx| {
        sidebar_width.set(cx, 30);
        show_footer.set(cx, false);
    });

    // Verify StatefulBox preserved its exact NodeId and internal counter == 42
    let updated_row_children = children_of(&runtime, row_id);
    assert_eq!(updated_row_children[1], main_box_id);
    let counter_val = runtime
        .arena
        .get(main_box_id)
        .and_then(|n| n.instance.as_ref())
        .and_then(|inst| inst.as_any().downcast_ref::<StatefulBox>())
        .expect("StatefulBox instance preserved")
        .counter;
    assert_eq!(counter_val, 42);

    // Footer was unmounted
    assert!(!runtime.arena.contains(footer_id));

    // Re-run layout pass and check new rects + resize delta reporting
    let pass2 = runtime.layout(root, viewport);
    assert_eq!(rect_of(&runtime, sidebar_id), Rect::new(0, 0, 30, 24));
    assert_eq!(rect_of(&runtime, main_box_id), Rect::new(30, 0, 50, 24));
    assert_eq!(rect_of(&runtime, main_text_id), Rect::new(31, 1, 48, 22));

    assert!(pass2.resized_nodes.contains(&ResizedNode {
        id: main_box_id,
        old_rect: Rect::new(20, 0, 60, 22),
        new_rect: Rect::new(30, 0, 50, 24),
    }));
}

#[test]
fn zero_viewport_and_invalid_node_are_safe() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Column::new()
            .padding(Padding::all(4))
            .spacing(2)
            .child(
                Container::new()
                    .width(Constraint::Length(20))
                    .height(Constraint::Length(10))
                    .alignment(Alignment::CENTER)
                    .padding(Padding::all(3))
                    .child(UiNode::text("Zero")),
            )
            .into_descriptor(),
    );

    let report = compute_layout(&mut runtime.arena, root, Rect::new(0, 0, 0, 0));
    assert_eq!(report.nodes_laid_out, 3);
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 0, 0));

    let container_id = children_of(&runtime, root)[0];
    let text_id = children_of(&runtime, container_id)[0];
    assert_eq!(rect_of(&runtime, container_id), Rect::new(0, 0, 0, 0));
    assert_eq!(rect_of(&runtime, text_id), Rect::new(0, 0, 0, 0));

    // Unmounted / invalid NodeId returns empty report without panicking
    let stale = NodeId::new(999, std::num::NonZeroU32::MIN);
    let empty_report = runtime.layout(stale, Rect::new(0, 0, 80, 24));
    assert_eq!(empty_report.nodes_laid_out, 0);
    assert!(empty_report.resized_nodes.is_empty());
}

// -----------------------------------------------------------------------------
// Grid 2D Track Constraint Solver Tests
// -----------------------------------------------------------------------------

#[test]
fn grid_2d_tracks_padding_spacing_and_cell_spans() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Grid::new()
            .padding(Padding::all(1))
            .row_spacing(1)
            .column_spacing(2)
            .rows([
                Constraint::Length(3),
                Constraint::Fill(1),
                Constraint::Length(2),
            ])
            .columns([
                Constraint::Length(20),
                Constraint::Fill(1),
                Constraint::Length(16),
            ])
            // Header spans all 3 columns
            .cell_span(0, 0, 1, 3, UiNode::text("Header"))
            // Left sidebar spans rows 1..=2
            .cell_span(1, 0, 2, 1, UiNode::text("Sidebar"))
            // Center main cell (1, 1)
            .cell(1, 1, UiNode::text("Main"))
            // Right inspector cell (1, 2)
            .cell(1, 2, UiNode::text("Inspector"))
            // Footer spans columns 1..=2 on row 2
            .cell_span(2, 1, 1, 2, UiNode::text("StatusBar"))
            .into_descriptor(),
    );

    // Viewport 80x24 -> padded inner (1, 1, 78, 22)
    // Columns in 78w with col_spacing=2:
    //   col0: x=1..21 (w=20), gap 21..23
    //   col1: x=23..61 (w=78-20-16-4=38), gap 61..63
    //   col2: x=63..79 (w=16)
    // Rows in 22h with row_spacing=1:
    //   row0: y=1..4 (h=3), gap 4..5
    //   row1: y=5..20 (h=22-3-2-2=15), gap 20..21
    //   row2: y=21..23 (h=2)
    runtime.layout(root, Rect::new(0, 0, 80, 24));
    assert_eq!(rect_of(&runtime, root), Rect::new(0, 0, 80, 24));

    let cells = children_of(&runtime, root);
    assert_eq!(cells.len(), 5);
    assert_eq!(rect_of(&runtime, cells[0]), Rect::new(1, 1, 78, 3)); // Header
    assert_eq!(rect_of(&runtime, cells[1]), Rect::new(1, 5, 20, 18)); // Sidebar (15 + 1 + 2 = 18)
    assert_eq!(rect_of(&runtime, cells[2]), Rect::new(23, 5, 38, 15)); // Main
    assert_eq!(rect_of(&runtime, cells[3]), Rect::new(63, 5, 16, 15)); // Inspector
    assert_eq!(rect_of(&runtime, cells[4]), Rect::new(23, 21, 56, 2)); // StatusBar (38 + 2 + 16 = 56)
}

#[test]
fn grid_auto_flow_and_overflow_children_safe() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        Grid::new()
            .rows([Constraint::Length(5), Constraint::Length(5)])
            .columns([Constraint::Length(10), Constraint::Length(10)])
            .children([
                UiNode::text("0,0"),
                UiNode::text("0,1"),
                UiNode::text("1,0"),
                UiNode::text("1,1"),
                UiNode::text("overflow"),
            ])
            .into_descriptor(),
    );

    runtime.layout(root, Rect::new(0, 0, 30, 20));
    let cells = children_of(&runtime, root);
    assert_eq!(rect_of(&runtime, cells[0]), Rect::new(0, 0, 10, 5));
    assert_eq!(rect_of(&runtime, cells[1]), Rect::new(10, 0, 10, 5));
    assert_eq!(rect_of(&runtime, cells[2]), Rect::new(0, 5, 10, 5));
    assert_eq!(rect_of(&runtime, cells[3]), Rect::new(10, 5, 10, 5));
    assert_eq!(rect_of(&runtime, cells[4]), Rect::ZERO);
}

// -----------------------------------------------------------------------------
// SplitPane Stateful Resizable Container & on_resize Tests
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResizeProbeProps {
    events: Rc<RefCell<Vec<(Rect, Rect)>>>,
    invalidate_on_resize: bool,
    renders: Rc<Cell<usize>>,
}

impl Props for ResizeProbeProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.invalidate_on_resize == other.invalidate_on_resize
    }
}

#[derive(Debug)]
struct ResizeProbe {
    events: Rc<RefCell<Vec<(Rect, Rect)>>>,
    invalidate_on_resize: bool,
    renders: Rc<Cell<usize>>,
}

impl Component for ResizeProbe {
    type Props = ResizeProbeProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            events: props.events.clone(),
            invalidate_on_resize: props.invalidate_on_resize,
            renders: props.renders.clone(),
        }
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        self.renders.set(self.renders.get() + 1);
        UiNode::Empty
    }

    fn on_resize(&mut self, old_rect: Rect, new_rect: Rect, ctx: &mut ComponentContext<Self>) {
        self.events.borrow_mut().push((old_rect, new_rect));
        if self.invalidate_on_resize {
            ctx.invalidate();
        }
    }
}

#[test]
fn split_pane_stateful_ratio_messages_drag_and_on_resize() {
    let mut runtime = Runtime::new();
    let left_events = Rc::new(RefCell::new(Vec::new()));
    let right_events = Rc::new(RefCell::new(Vec::new()));
    let left_renders = Rc::new(Cell::new(0));
    let right_renders = Rc::new(Cell::new(0));

    let root = runtime.mount_root(
        SplitPane::horizontal(0.25)
            .min_ratio(0.2)
            .max_ratio(0.8)
            .divider_size(1)
            .first(
                UiNode::component_of::<ResizeProbe>(ResizeProbeProps {
                    events: left_events.clone(),
                    invalidate_on_resize: true,
                    renders: left_renders.clone(),
                })
                .with_key("left"),
            )
            .second(
                UiNode::component_of::<ResizeProbe>(ResizeProbeProps {
                    events: right_events.clone(),
                    invalidate_on_resize: false,
                    renders: right_renders.clone(),
                })
                .with_key("right"),
            )
            .into_descriptor(),
    );

    let viewport = Rect::new(0, 0, 81, 24);
    // Usable width = 81 - 1 (divider) = 80; 25% => left=20, divider at x=20 (w=1), right=60
    runtime.layout(root, viewport);

    let panes = children_of(&runtime, root);
    assert_eq!(panes.len(), 2);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 20, 24));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(21, 0, 60, 24));

    // Verify divider rect helper
    let state = runtime
        .arena
        .get(root)
        .and_then(|n| n.instance.as_ref())
        .and_then(|i| i.as_any().downcast_ref::<SplitPaneState>())
        .expect("SplitPaneState mounted");
    assert_eq!(state.divider_rect(viewport), Some(Rect::new(20, 0, 1, 24)));
    assert_eq!(state.direction(), Direction::Horizontal);

    // Verify on_resize triggered on initial layout and left's ctx.invalidate() scheduled a re-render
    assert_eq!(
        *left_events.borrow(),
        vec![(Rect::ZERO, Rect::new(0, 0, 20, 24))]
    );
    assert_eq!(
        *right_events.borrow(),
        vec![(Rect::ZERO, Rect::new(21, 0, 60, 24))]
    );
    assert_eq!(left_renders.get(), 1);
    let flushed = runtime.flush();
    assert_eq!(flushed, 1);
    assert_eq!(left_renders.get(), 2);
    assert_eq!(right_renders.get(), 1);

    // Resize via SetRatio (exceeding max_ratio 0.8 clamps cleanly to 0.8 -> left=64, right=16)
    runtime.send_message(root, SplitPaneMsg::SetRatio(0.95));
    runtime.flush();
    runtime.layout(root, viewport);

    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 64, 24));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(65, 0, 16, 24));
    assert_eq!(
        *left_events.borrow().last().expect("left resize"),
        (Rect::new(0, 0, 20, 24), Rect::new(0, 0, 64, 24))
    );
    assert_eq!(
        *right_events.borrow().last().expect("right resize"),
        (Rect::new(21, 0, 60, 24), Rect::new(65, 0, 16, 24))
    );

    // Drag divider directly to column 40 (ratio = 40 / 80 = 0.5)
    runtime.send_message(root, SplitPaneMsg::DragTo(40));
    runtime.flush();
    runtime.layout(root, viewport);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 40, 24));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(41, 0, 40, 24));

    // AdjustRatio by -0.25 => ratio = 0.25 -> left=20, right=60
    runtime.send_message(root, SplitPaneMsg::AdjustRatio(-0.25));
    runtime.flush();
    runtime.layout(root, viewport);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 20, 24));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(21, 0, 60, 24));

    // Reset restores initial_ratio = 0.25 (already 0.25 -> steady state, no extra on_resize!)
    let prev_count = left_events.borrow().len();
    runtime.send_message(root, SplitPaneMsg::Reset);
    runtime.flush();
    runtime.layout(root, viewport);
    assert_eq!(left_events.borrow().len(), prev_count);
}

#[test]
fn split_pane_preserves_ratio_across_parent_rerenders() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct WrapperProps {
        tick: Signal<u32>,
    }
    impl Props for WrapperProps {}

    #[derive(Debug)]
    struct Wrapper;
    impl Component for Wrapper {
        type Props = WrapperProps;
        type Message = ();

        fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
            Self
        }

        fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
            let tick = props.tick.get(ctx);
            SplitPane::vertical(0.3)
                .with_key("main-split")
                .first(UiNode::text(format!("Top #{tick}")))
                .second(UiNode::text(format!("Bottom #{tick}")))
                .into_node()
        }
    }

    let mut runtime = Runtime::new();
    let tick = runtime.reactive_graph.create_signal(0u32);
    let root = runtime.mount_root(ComponentDescriptor::of::<Wrapper>(
        WrapperProps { tick },
        NodeKey::explicit("wrapper"),
    ));

    let viewport = Rect::new(0, 0, 60, 20);
    runtime.layout(root, viewport);

    let split_id = children_of(&runtime, root)[0];
    let panes = children_of(&runtime, split_id);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 60, 6));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(0, 6, 60, 14));

    // User resizes vertical split to 70%
    runtime.send_message(split_id, SplitPaneMsg::SetRatio(0.7));
    runtime.flush();
    runtime.layout(root, viewport);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 60, 14));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(0, 14, 60, 6));

    // Parent re-renders with a new tick -> SplitPane MUST preserve user's 0.7 ratio!
    runtime.batch(|cx| tick.set(cx, 1));
    runtime.layout(root, viewport);
    assert_eq!(children_of(&runtime, root)[0], split_id);
    assert_eq!(rect_of(&runtime, panes[0]), Rect::new(0, 0, 60, 14));
    assert_eq!(rect_of(&runtime, panes[1]), Rect::new(0, 14, 60, 6));
}

// -----------------------------------------------------------------------------
// ScrollArea Stateful Viewport Clipping & Buffer Clipping Tests
// -----------------------------------------------------------------------------

#[test]
fn scroll_area_clips_child_rects_and_clamps_on_scroll_and_resize() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        ScrollArea::new()
            .content_size(60, 30)
            .padding(Padding::all(1))
            .child(
                Column::new()
                    .child_with(Constraint::Length(5), UiNode::text("Item 0"))
                    .child_with(Constraint::Length(5), UiNode::text("Item 1"))
                    .child_with(Constraint::Length(5), UiNode::text("Item 2"))
                    .child_with(Constraint::Length(5), UiNode::text("Item 3"))
                    .child_with(Constraint::Length(5), UiNode::text("Item 4"))
                    .child_with(Constraint::Length(5), UiNode::text("Item 5")),
            )
            .into_descriptor(),
    );

    // Viewport (10, 5, 42, 12) with Padding::all(1) -> inner clipped viewport (11, 6, 40, 10)
    let viewport = Rect::new(10, 5, 42, 12);
    runtime.layout(root, viewport);

    assert_eq!(rect_of(&runtime, root), viewport);
    let col_id = children_of(&runtime, root)[0];
    let items = children_of(&runtime, col_id);

    // At offset (0, 0): visible virtual window is x:[0..40), y:[0..10)
    assert_eq!(rect_of(&runtime, items[0]), Rect::new(11, 6, 40, 5));
    assert_eq!(rect_of(&runtime, items[1]), Rect::new(11, 11, 40, 5));
    assert_eq!(rect_of(&runtime, items[2]), Rect::ZERO);
    assert_eq!(rect_of(&runtime, items[3]), Rect::ZERO);

    // Scroll by (5, 8): visible virtual window is x:[5..45), y:[8..18)
    runtime.send_message(root, ScrollAreaMsg::ScrollBy { dx: 5, dy: 8 });
    runtime.flush();
    runtime.layout(root, viewport);

    assert_eq!(rect_of(&runtime, items[0]), Rect::ZERO); // y:[0..5) above
    assert_eq!(rect_of(&runtime, items[1]), Rect::new(11, 6, 40, 2)); // y:[8..10) clipped top
    assert_eq!(rect_of(&runtime, items[2]), Rect::new(11, 8, 40, 5)); // y:[10..15) full
    assert_eq!(rect_of(&runtime, items[3]), Rect::new(11, 13, 40, 3)); // y:[15..18) clipped bottom
    assert_eq!(rect_of(&runtime, items[4]), Rect::ZERO); // y:[20..25) below
    assert_eq!(rect_of(&runtime, items[5]), Rect::ZERO); // y:[25..30) below

    // ScrollToBottom clamps to max_offset_y = 30 - 10 = 20
    runtime.send_message(root, ScrollAreaMsg::ScrollToBottom);
    runtime.send_message(root, ScrollAreaMsg::ScrollToRight);
    runtime.flush();
    runtime.layout(root, viewport);

    let state = runtime
        .arena
        .get(root)
        .and_then(|n| n.instance.as_ref())
        .and_then(|i| i.as_any().downcast_ref::<ScrollAreaState>())
        .expect("ScrollAreaState mounted");
    assert_eq!(state.scroll_offset(), (20, 20)); // max_x = 60 - 40 = 20, max_y = 30 - 10 = 20
    assert_eq!(rect_of(&runtime, items[4]), Rect::new(11, 6, 40, 5));
    assert_eq!(rect_of(&runtime, items[5]), Rect::new(11, 11, 40, 5));

    // Grow viewport to 70x40 (inner 68x38 > content 60x30): on_resize clamps scroll_offset to (0, 0)!
    runtime.layout(root, Rect::new(0, 0, 70, 40));
    let resized_state = runtime
        .arena
        .get(root)
        .and_then(|n| n.instance.as_ref())
        .and_then(|i| i.as_any().downcast_ref::<ScrollAreaState>())
        .expect("ScrollAreaState mounted");
    assert_eq!(resized_state.scroll_offset(), (0, 0));
    assert_eq!(resized_state.viewport(), Rect::new(1, 1, 68, 38));
}

#[test]
fn scroll_area_2d_nested_clipping_and_buffer_blitting() {
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(
        ScrollArea::new()
            .content_size(50, 40)
            .initial_offset(5, 5)
            .child(
                Row::new()
                    .child_with(Constraint::Length(10), UiNode::text("LeftCol"))
                    .child_with(
                        Constraint::Length(20),
                        ScrollArea::new()
                            .content_size(30, 30)
                            .initial_offset(2, 3)
                            .child(
                                Container::new()
                                    .width(Constraint::Length(12))
                                    .height(Constraint::Length(12))
                                    .child(UiNode::text("InnerBox")),
                            ),
                    ),
            )
            .into_descriptor(),
    );

    // Outer viewport (2, 2, 20, 10) at offset (5, 5) => visible virtual x:[5..25), y:[5..15)
    runtime.layout(root, Rect::new(2, 2, 20, 10));

    let row_id = children_of(&runtime, root)[0];
    let row_children = children_of(&runtime, row_id);
    let left_col = row_children[0];
    let inner_scroll = row_children[1];
    let inner_container = children_of(&runtime, inner_scroll)[0];

    // LeftCol occupies virtual x:[0..10), y:[0..40) -> clipped to x:[5..10) => screen (2, 2, 5, 10)
    assert_eq!(rect_of(&runtime, left_col), Rect::new(2, 2, 5, 10));

    // Inner ScrollArea occupies virtual x:[10..30), y:[0..40) -> clipped to x:[10..25), y:[5..15)
    // Screen rect: x = 2 + (10 - 5) = 7, y = 2, width = 15, height = 10
    assert_eq!(rect_of(&runtime, inner_scroll), Rect::new(7, 2, 15, 10));

    // Inner ScrollArea had dy_cut = 5 from outer scroll + its own offset (2, 3) => effective offset (2, 8).
    // Inner Container is virtual (0, 0, 12, 12) -> visible x:[2..12) (w=10), y:[8..12) (h=4)
    // Positioned at inner viewport origin (7, 2) => Rect(7, 2, 10, 4), strictly within outer (2, 2, 20, 10)!
    let inner_rect = rect_of(&runtime, inner_container);
    assert_eq!(inner_rect, Rect::new(7, 2, 10, 4));
    assert_eq!(inner_rect.intersection(Rect::new(2, 2, 20, 10)), inner_rect);

    // Verify ScrollAreaState::clip_buffer copies strictly inside cached viewport
    let mut virtual_buf = Buffer::empty(Rect::new(0, 0, 50, 40));
    virtual_buf
        .cell_mut((5, 5))
        .expect("cell in virtual buf")
        .set_char('#');
    virtual_buf
        .cell_mut((0, 0))
        .expect("cell in virtual buf")
        .set_char('X');

    let mut frame_buf = Buffer::empty(Rect::new(0, 0, 30, 20));
    let outer_state = runtime
        .arena
        .get(root)
        .and_then(|n| n.instance.as_ref())
        .and_then(|i| i.as_any().downcast_ref::<ScrollAreaState>())
        .expect("outer ScrollAreaState");
    outer_state.clip_buffer(&virtual_buf, &mut frame_buf);

    // Virtual (5, 5) maps to screen viewport origin (2, 2)
    assert_eq!(frame_buf.cell((2, 2)).map(|c| c.symbol()), Some("#"));
    // Outside viewport (0, 0) remains untouched space
    assert_eq!(frame_buf.cell((0, 0)).map(|c| c.symbol()), Some(" "));
}
