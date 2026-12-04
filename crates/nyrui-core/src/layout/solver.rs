//! Top-down Phase 4 Layout Pass computing and caching `ratatui::layout::Rect` geometry
//! and dispatching `Component::on_resize` notifications.
//!
//! Implements the Layout & Geometry Pass specified in **RFC-0001 §4.2 and §10.1**:
//! - Walks the active arena subtree top-down starting from a root [`NodeId`] and viewport [`Rect`].
//! - Evaluates `Row` and `Column` splits via [`ratatui::layout::Layout`].
//! - Evaluates 2D `Grid` shared row/column track splits and cell spans.
//! - Evaluates stateful `SplitPane` splits using live ratio state in [`SplitPaneState`].
//! - Evaluates stateful `ScrollArea` virtual canvases and clips descendant `Rect`s to the viewport.
//! - Assigns shared areas to `Stack` children in z-order.
//! - Applies `Container` size constraints, alignment, and inner padding.
//! - Writes each computed [`Rect`] into [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
//!   and invokes [`Component::on_resize`](crate::component::Component::on_resize) for every
//!   component whose allocated `Rect` changed.

use crate::id::NodeId;
use crate::layout::primitives::{AxisLayout, LayoutKind};
use crate::layout::scroll_area::{ScrollAreaProps, ScrollAreaState, ViewportClip};
use crate::layout::split_pane::{SplitPaneState, compute_split_rects};
use crate::runtime::arena::{Arena, NodeFlags};

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use smallvec::SmallVec;
use std::cell::Cell;

/// Record of a mounted node whose computed [`Rect`] changed during a layout pass.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ResizedNode {
    /// Generational identifier of the resized node.
    pub id: NodeId,
    /// Previously cached bounding rectangle before this layout pass.
    pub old_rect: Rect,
    /// Newly computed bounding rectangle cached in `InstanceNode::rect`.
    pub new_rect: Rect,
}

/// Summary returned by [`compute_layout`], [`compute_layout_with_dirty`], and [`LayoutSolver::compute`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutResult {
    /// Total number of mounted nodes visited and updated during this pass.
    pub nodes_laid_out: usize,
    /// Nodes whose cached [`Rect`] changed compared to the previous pass.
    pub resized_nodes: Vec<ResizedNode>,
    /// Nodes that explicitly requested re-rendering via `ctx.invalidate()` during `on_resize`.
    pub invalidated_nodes: Vec<NodeId>,
}

/// Top-down layout solver executing Phase 4 of the Nyrui frame lifecycle (**RFC-0001 §4.2 & §10.1**).
#[derive(Copy, Clone, Debug, Default)]
pub struct LayoutSolver;

impl LayoutSolver {
    /// Creates a new [`LayoutSolver`].
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Computes layout geometry top-down for the subtree rooted at `root` within `viewport`,
    /// caching each node's resolved [`Rect`] in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
    /// and dispatching [`Component::on_resize`](crate::component::Component::on_resize).
    pub fn compute(arena: &mut Arena, root: NodeId, viewport: Rect) -> LayoutResult {
        compute_layout(arena, root, viewport)
    }

    /// Computes layout geometry top-down and dispatches `on_resize` hooks bound to `dirty_cell`.
    pub fn compute_with_dirty(
        arena: &mut Arena,
        root: NodeId,
        viewport: Rect,
        dirty_cell: &Cell<bool>,
    ) -> LayoutResult {
        compute_layout_with_dirty(arena, root, viewport, dirty_cell)
    }
}

/// Computes top-down layout geometry for the arena subtree rooted at `root` within `viewport`,
/// caching every visited node's [`Rect`] in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
/// and invoking [`Component::on_resize`](crate::component::Component::on_resize) for resized components.
///
/// If `root` is not currently mounted in `arena`, returns an empty [`LayoutResult`].
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::{Column, Constraint, Rect, Row, Spacer, compute_layout};
/// use nyrui_core::node::UiNode;
/// use nyrui_core::runtime::Runtime;
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(
///     Column::new()
///         .child(
///             Row::new()
///                 .constraint(Constraint::Length(3))
///                 .child_with(Constraint::Length(10), UiNode::text("Left"))
///                 .child(Spacer::new())
///                 .child_with(Constraint::Length(10), UiNode::text("Right")),
///         )
///         .child_with(Constraint::Fill(1), UiNode::text("Body"))
///         .into_descriptor(),
/// );
///
/// let result = compute_layout(&mut runtime.arena, root, Rect::new(0, 0, 80, 24));
/// assert_eq!(result.nodes_laid_out, 6);
/// assert_eq!(runtime.rect(root), Some(Rect::new(0, 0, 80, 24)));
/// ```
pub fn compute_layout(arena: &mut Arena, root: NodeId, viewport: Rect) -> LayoutResult {
    let local_dirty = Cell::new(false);
    compute_layout_with_dirty(arena, root, viewport, &local_dirty)
}

/// Computes top-down layout geometry for `root` within `viewport` and dispatches
/// [`Component::on_resize`](crate::component::Component::on_resize) using `dirty_cell`.
///
/// Any component that calls `ctx.invalidate()` inside its `on_resize` hook has
/// [`NodeFlags::DIRTY`] set and `dirty_cell` marked `true`.
pub fn compute_layout_with_dirty(
    arena: &mut Arena,
    root: NodeId,
    viewport: Rect,
    dirty_cell: &Cell<bool>,
) -> LayoutResult {
    let mut result = LayoutResult::default();
    layout_subtree(arena, root, viewport, None, &mut result);

    // Dispatch `on_resize` after all node `Rect`s are updated so handlers observe consistent geometry.
    for entry in &result.resized_nodes {
        let has_instance = arena
            .get(entry.id)
            .is_some_and(|node| node.instance.is_some());
        if !has_instance {
            continue;
        }
        let call_dirty = Cell::new(false);
        let _ = arena.on_resize(entry.id, entry.old_rect, entry.new_rect, &call_dirty);
        if call_dirty.get() {
            dirty_cell.set(true);
            if let Some(node) = arena.get_mut(entry.id) {
                node.flags.insert(NodeFlags::DIRTY);
            }
            result.invalidated_nodes.push(entry.id);
        }
    }

    result
}

/// Recursively resolves and caches geometry for `node_id` and its descendants.
fn layout_subtree(
    arena: &mut Arena,
    node_id: NodeId,
    available: Rect,
    clip: Option<ViewportClip>,
    result: &mut LayoutResult,
) {
    let (layout_kind, children) = match arena.get(node_id) {
        Some(node) => (node.layout.clone(), node.children.clone()),
        None => return,
    };

    match layout_kind {
        None => {
            cache_rect(arena, node_id, available, clip, result);
            for child_id in children {
                layout_subtree(arena, child_id, available, clip, result);
            }
        }
        Some(LayoutKind::Row(spec)) => {
            cache_rect(arena, node_id, available, clip, result);
            layout_axis(
                arena,
                Direction::Horizontal,
                &spec,
                available,
                &children,
                clip,
                result,
            );
        }
        Some(LayoutKind::Column(spec)) => {
            cache_rect(arena, node_id, available, clip, result);
            layout_axis(
                arena,
                Direction::Vertical,
                &spec,
                available,
                &children,
                clip,
                result,
            );
        }
        Some(LayoutKind::Grid(spec)) => {
            cache_rect(arena, node_id, available, clip, result);
            let cell_rects = spec.resolve_cells(available, children.len());
            for (&child_id, &cell_rect) in children.iter().zip(cell_rects.iter()) {
                layout_subtree(arena, child_id, cell_rect, clip, result);
            }
        }
        Some(LayoutKind::Stack(spec)) => {
            cache_rect(arena, node_id, available, clip, result);
            let content_area = spec.padding.apply(available);
            for child_id in children {
                layout_subtree(arena, child_id, content_area, clip, result);
            }
        }
        Some(LayoutKind::Container(spec)) => {
            let (width, height) = spec.constraints.resolve(available);
            let container_rect = spec.alignment.align_rect(available, width, height);
            cache_rect(arena, node_id, container_rect, clip, result);

            let content_area = spec.padding.apply(container_rect);
            for child_id in children {
                layout_subtree(arena, child_id, content_area, clip, result);
            }
        }
        Some(LayoutKind::Spacer) => {
            cache_rect(arena, node_id, available, clip, result);
        }
        Some(LayoutKind::SplitPane(fallback)) => {
            cache_rect(arena, node_id, available, clip, result);

            // Prefer live component state over initial fallback props
            let split_rects = arena
                .get(node_id)
                .and_then(|n| n.instance.as_ref())
                .and_then(|inst| inst.as_any().downcast_ref::<SplitPaneState>())
                .map_or_else(
                    || {
                        compute_split_rects(
                            available,
                            fallback.direction,
                            fallback.initial_ratio,
                            fallback.min_ratio,
                            fallback.max_ratio,
                            fallback.divider_size,
                            fallback.padding,
                        )
                    },
                    |state| state.compute_panes(available),
                );

            for (idx, child_id) in children.into_iter().enumerate() {
                let pane_rect = match idx {
                    0 => split_rects.first,
                    1 => split_rects.second,
                    _ => Rect::ZERO,
                };
                layout_subtree(arena, child_id, pane_rect, clip, result);
            }
        }
        Some(LayoutKind::ScrollArea(fallback)) => {
            let screen_rect = cache_rect(arena, node_id, available, clip, result);

            // Compute leading clip shift when nested inside an outer scrolled viewport
            let (dx_cut, dy_cut) = match clip {
                Some(outer) => {
                    let dx = (i32::from(outer.offset.0) - i32::from(available.x)).max(0) as u16;
                    let dy = (i32::from(outer.offset.1) - i32::from(available.y)).max(0) as u16;
                    (dx, dy)
                }
                None => (0, 0),
            };

            let (inner_viewport, virtual_canvas, eff_offset) =
                resolve_scroll_area_params(arena, node_id, &fallback, screen_rect);

            let child_clip = ViewportClip::new(
                inner_viewport,
                (
                    eff_offset.0.saturating_add(dx_cut),
                    eff_offset.1.saturating_add(dy_cut),
                ),
            );

            for child_id in children {
                layout_subtree(arena, child_id, virtual_canvas, Some(child_clip), result);
            }
        }
    }
}

/// Resolves live clipped viewport, virtual canvas dimensions, and clamped scroll offset for a `ScrollArea`.
fn resolve_scroll_area_params(
    arena: &Arena,
    node_id: NodeId,
    fallback: &ScrollAreaProps,
    screen_rect: Rect,
) -> (Rect, Rect, (u16, u16)) {
    if let Some(state) = arena
        .get(node_id)
        .and_then(|n| n.instance.as_ref())
        .and_then(|inst| inst.as_any().downcast_ref::<ScrollAreaState>())
    {
        let inner_viewport = state.padding().apply(screen_rect);
        let (virtual_canvas, offset) = state.resolve_virtual_canvas(inner_viewport);
        return (inner_viewport, virtual_canvas, offset);
    }

    let inner = fallback.padding.apply(screen_rect);
    let max_x = if fallback.horizontal_scroll {
        fallback
            .content_width
            .map_or(0, |w| w.saturating_sub(inner.width))
    } else {
        0
    };
    let max_y = if fallback.vertical_scroll {
        fallback
            .content_height
            .map_or(0, |h| h.saturating_sub(inner.height))
    } else {
        0
    };
    let offset = (
        if fallback.horizontal_scroll {
            fallback.initial_offset.0.min(max_x)
        } else {
            0
        },
        if fallback.vertical_scroll {
            fallback.initial_offset.1.min(max_y)
        } else {
            0
        },
    );
    let virtual_w = fallback
        .content_width
        .map_or(inner.width, |w| w.max(inner.width));
    let virtual_h = fallback
        .content_height
        .map_or(inner.height, |h| h.max(inner.height));

    (inner, Rect::new(0, 0, virtual_w, virtual_h), offset)
}

/// Evaluates a linear axis split (`Row` or `Column`) using `ratatui::layout::Layout`.
fn layout_axis(
    arena: &mut Arena,
    direction: Direction,
    spec: &AxisLayout,
    available: Rect,
    children: &[NodeId],
    clip: Option<ViewportClip>,
    result: &mut LayoutResult,
) {
    if children.is_empty() {
        return;
    }

    let content_area = spec.padding.apply(available);

    let mut constraints: SmallVec<[Constraint; 8]> = SmallVec::with_capacity(children.len());
    for (idx, &child_id) in children.iter().enumerate() {
        constraints.push(resolve_child_constraint(
            arena,
            child_id,
            direction,
            &spec.constraints,
            idx,
        ));
    }

    let child_rects = Layout::default()
        .direction(direction)
        .spacing(spec.spacing.clone())
        .flex(spec.flex)
        .constraints(constraints)
        .split(content_area);

    for (&child_id, &child_rect) in children.iter().zip(child_rects.iter()) {
        layout_subtree(arena, child_id, child_rect, clip, result);
    }
}

/// Resolves the [`Constraint`] for child `child_id` inside a linear `Row` or `Column`.
///
/// Precedence order:
/// 1. Explicit constraint attached to the child node (`InstanceNode::constraint`).
/// 2. If the child is a `Container`, its axis-matching `SizeConstraints` (`width` or `height`).
/// 3. Parent's explicit `constraints` slice at `index`.
/// 4. Fallback default: [`Constraint::Fill(1)`](Constraint::Fill).
fn resolve_child_constraint(
    arena: &Arena,
    child_id: NodeId,
    direction: Direction,
    parent_constraints: &[Constraint],
    index: usize,
) -> Constraint {
    if let Some(child) = arena.get(child_id) {
        if let Some(explicit) = child.constraint {
            return explicit;
        }
        if let Some(LayoutKind::Container(container_spec)) = &child.layout {
            if let Some(axis_constraint) = container_spec.constraints.for_direction(direction) {
                return axis_constraint;
            }
        }
    }

    parent_constraints
        .get(index)
        .copied()
        .unwrap_or(Constraint::Fill(1))
}

/// Applies optional viewport clipping to `rect`, writes the screen-space [`Rect`] into
/// `InstanceNode::rect`, records a [`ResizedNode`] entry if changed, and returns the cached rect.
#[inline]
fn cache_rect(
    arena: &mut Arena,
    node_id: NodeId,
    rect: Rect,
    clip: Option<ViewportClip>,
    result: &mut LayoutResult,
) -> Rect {
    let screen_rect = match clip {
        Some(vc) => vc.clip(rect),
        None => rect,
    };

    if let Some(node) = arena.get_mut(node_id) {
        let old_rect = node.rect;
        node.rect = screen_rect;
        result.nodes_laid_out += 1;
        if old_rect != screen_rect {
            result.resized_nodes.push(ResizedNode {
                id: node_id,
                old_rect,
                new_rect: screen_rect,
            });
        }
    }

    screen_rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Column, Container, Padding, Row, Spacer};
    use crate::node::UiNode;
    use crate::runtime::Runtime;

    #[test]
    fn nested_row_column_unit_rect_caching() {
        let mut runtime = Runtime::new();
        let root = runtime.mount_root(
            Column::new()
                .child(
                    Row::new()
                        .constraint(Constraint::Length(4))
                        .child_with(Constraint::Length(12), UiNode::text("Logo"))
                        .child(Spacer::new())
                        .child_with(Constraint::Length(8), UiNode::text("Help")),
                )
                .child(
                    Row::new()
                        .constraint(Constraint::Fill(1))
                        .child(
                            Container::new()
                                .width(Constraint::Length(16))
                                .padding(Padding::all(1))
                                .child(UiNode::text("Nav")),
                        )
                        .child(
                            Column::new()
                                .constraint(Constraint::Fill(1))
                                .child_with(Constraint::Ratio(1, 2), UiNode::text("Top"))
                                .child_with(Constraint::Ratio(1, 2), UiNode::text("Bottom")),
                        ),
                )
                .into_descriptor(),
        );

        let report = compute_layout(&mut runtime.arena, root, Rect::new(0, 0, 80, 24));
        assert_eq!(report.nodes_laid_out, 11);

        let root_children = runtime.arena.get(root).expect("root").children.clone();
        let top_row = root_children[0];
        let body_row = root_children[1];

        assert_eq!(runtime.arena.rect(top_row), Some(Rect::new(0, 0, 80, 4)));
        assert_eq!(runtime.arena.rect(body_row), Some(Rect::new(0, 4, 80, 20)));

        let top_items = runtime
            .arena
            .get(top_row)
            .expect("top row")
            .children
            .clone();
        assert_eq!(
            runtime.arena.rect(top_items[0]),
            Some(Rect::new(0, 0, 12, 4))
        );
        assert_eq!(
            runtime.arena.rect(top_items[1]),
            Some(Rect::new(12, 0, 60, 4))
        );
        assert_eq!(
            runtime.arena.rect(top_items[2]),
            Some(Rect::new(72, 0, 8, 4))
        );

        let body_items = runtime
            .arena
            .get(body_row)
            .expect("body row")
            .children
            .clone();
        let nav_box = body_items[0];
        let right_col = body_items[1];
        assert_eq!(runtime.arena.rect(nav_box), Some(Rect::new(0, 4, 16, 20)));
        let nav_text = runtime.arena.get(nav_box).expect("nav").children[0];
        assert_eq!(runtime.arena.rect(nav_text), Some(Rect::new(1, 5, 14, 18)));

        assert_eq!(
            runtime.arena.rect(right_col),
            Some(Rect::new(16, 4, 64, 20))
        );
        let right_items = runtime
            .arena
            .get(right_col)
            .expect("right col")
            .children
            .clone();
        assert_eq!(
            runtime.arena.rect(right_items[0]),
            Some(Rect::new(16, 4, 64, 10))
        );
        assert_eq!(
            runtime.arena.rect(right_items[1]),
            Some(Rect::new(16, 14, 64, 10))
        );
    }

    #[test]
    fn on_resize_hook_and_scroll_area_clipping_unit() {
        use crate::component::{Component, ComponentContext, RenderContext};
        use crate::id::NodeKey;
        use crate::layout::{ScrollArea, ScrollAreaMsg};
        use crate::node::ComponentDescriptor;
        use crate::props::Props;
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct ResizeLogProps {
            log: Rc<RefCell<Vec<(Rect, Rect)>>>,
        }
        impl Props for ResizeLogProps {
            fn props_eq(&self, _other: &Self) -> bool {
                true
            }
        }

        #[derive(Debug)]
        struct ResizeLogger {
            log: Rc<RefCell<Vec<(Rect, Rect)>>>,
        }
        impl Component for ResizeLogger {
            type Props = ResizeLogProps;
            type Message = ();

            fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
                Self {
                    log: props.log.clone(),
                }
            }

            fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
                UiNode::Empty
            }

            fn on_resize(
                &mut self,
                old_rect: Rect,
                new_rect: Rect,
                _ctx: &mut ComponentContext<Self>,
            ) {
                self.log.borrow_mut().push((old_rect, new_rect));
            }
        }

        let mut runtime = Runtime::new();
        let row0_log = Rc::new(RefCell::new(Vec::new()));
        let row1_log = Rc::new(RefCell::new(Vec::new()));

        let root = runtime.mount_root(
            ScrollArea::new()
                .content_height(20)
                .child(
                    Column::new()
                        .child_with(
                            Constraint::Length(10),
                            UiNode::Component(ComponentDescriptor::of::<ResizeLogger>(
                                ResizeLogProps {
                                    log: row0_log.clone(),
                                },
                                NodeKey::explicit("row0"),
                            )),
                        )
                        .child_with(
                            Constraint::Length(10),
                            UiNode::Component(ComponentDescriptor::of::<ResizeLogger>(
                                ResizeLogProps {
                                    log: row1_log.clone(),
                                },
                                NodeKey::explicit("row1"),
                            )),
                        ),
                )
                .into_descriptor(),
        );

        let viewport = Rect::new(0, 0, 40, 10);
        runtime.layout(root, viewport);

        // Initial pass: row0 visible (0,0,40,10), row1 clipped out (ZERO -> ZERO, no resize)
        assert_eq!(
            *row0_log.borrow(),
            vec![(Rect::ZERO, Rect::new(0, 0, 40, 10))]
        );
        assert!(row1_log.borrow().is_empty());

        // Steady-state pass: no duplicate on_resize invocation
        runtime.layout(root, viewport);
        assert_eq!(row0_log.borrow().len(), 1);

        // Scroll down by 5 rows: both row0 and row1 are half-visible and receive on_resize!
        runtime.send_message(root, ScrollAreaMsg::ScrollBy { dx: 0, dy: 5 });
        runtime.flush();
        runtime.layout(root, viewport);

        assert_eq!(
            *row0_log.borrow(),
            vec![
                (Rect::ZERO, Rect::new(0, 0, 40, 10)),
                (Rect::new(0, 0, 40, 10), Rect::new(0, 0, 40, 5)),
            ]
        );
        assert_eq!(
            *row1_log.borrow(),
            vec![(Rect::ZERO, Rect::new(0, 5, 40, 5))]
        );
    }
}
