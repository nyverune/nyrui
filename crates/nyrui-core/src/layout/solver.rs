//! Top-down Phase 4 Layout Pass computing and caching `ratatui::layout::Rect` geometry.
//!
//! Implements the Layout & Geometry Pass specified in **RFC-0001 §4.2 and §10.1**:
//! - Walks the active arena subtree top-down starting from a root [`NodeId`] and viewport [`Rect`].
//! - Evaluates `Row` and `Column` splits via [`ratatui::layout::Layout`].
//! - Assigns shared areas to `Stack` children in z-order.
//! - Applies `Container` size constraints, alignment, and inner padding.
//! - Records each computed [`Rect`] into [`InstanceNode::rect`](crate::runtime::InstanceNode::rect)
//!   and reports all nodes whose allocated bounds changed.

use crate::id::NodeId;
use crate::layout::primitives::{AxisLayout, LayoutKind};
use crate::runtime::arena::Arena;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use smallvec::SmallVec;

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

/// Summary returned by [`compute_layout`] and [`LayoutSolver::compute`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutResult {
    /// Total number of mounted nodes visited and updated during this pass.
    pub nodes_laid_out: usize,
    /// Nodes whose cached [`Rect`] changed compared to the previous pass.
    pub resized_nodes: Vec<ResizedNode>,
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
    /// writing each node's resolved [`Rect`] into [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
    pub fn compute(arena: &mut Arena, root: NodeId, viewport: Rect) -> LayoutResult {
        compute_layout(arena, root, viewport)
    }
}

/// Computes top-down layout geometry for the arena subtree rooted at `root` within `viewport`,
/// caching every visited node's [`Rect`] in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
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
    let mut result = LayoutResult::default();
    layout_subtree(arena, root, viewport, &mut result);
    result
}

/// Recursively resolves and caches geometry for `node_id` and its descendants.
fn layout_subtree(arena: &mut Arena, node_id: NodeId, available: Rect, result: &mut LayoutResult) {
    let (layout_kind, children) = match arena.get(node_id) {
        Some(node) => (node.layout.clone(), node.children.clone()),
        None => return,
    };

    match layout_kind {
        None => {
            cache_rect(arena, node_id, available, result);
            for child_id in children {
                layout_subtree(arena, child_id, available, result);
            }
        }
        Some(LayoutKind::Row(spec)) => {
            cache_rect(arena, node_id, available, result);
            layout_axis(
                arena,
                Direction::Horizontal,
                &spec,
                available,
                &children,
                result,
            );
        }
        Some(LayoutKind::Column(spec)) => {
            cache_rect(arena, node_id, available, result);
            layout_axis(
                arena,
                Direction::Vertical,
                &spec,
                available,
                &children,
                result,
            );
        }
        Some(LayoutKind::Stack(spec)) => {
            cache_rect(arena, node_id, available, result);
            let content_area = spec.padding.apply(available);
            for child_id in children {
                layout_subtree(arena, child_id, content_area, result);
            }
        }
        Some(LayoutKind::Container(spec)) => {
            let (width, height) = spec.constraints.resolve(available);
            let container_rect = spec.alignment.align_rect(available, width, height);
            cache_rect(arena, node_id, container_rect, result);

            let content_area = spec.padding.apply(container_rect);
            for child_id in children {
                layout_subtree(arena, child_id, content_area, result);
            }
        }
        Some(LayoutKind::Spacer) => {
            cache_rect(arena, node_id, available, result);
        }
    }
}

/// Evaluates a linear axis split (`Row` or `Column`) using `ratatui::layout::Layout`.
fn layout_axis(
    arena: &mut Arena,
    direction: Direction,
    spec: &AxisLayout,
    available: Rect,
    children: &[NodeId],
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
        layout_subtree(arena, child_id, child_rect, result);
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

/// Writes `new_rect` into `InstanceNode::rect`, recording a [`ResizedNode`] entry if changed.
#[inline]
fn cache_rect(arena: &mut Arena, node_id: NodeId, new_rect: Rect, result: &mut LayoutResult) {
    if let Some(node) = arena.get_mut(node_id) {
        let old_rect = node.rect;
        node.rect = new_rect;
        result.nodes_laid_out += 1;
        if old_rect != new_rect {
            result.resized_nodes.push(ResizedNode {
                id: node_id,
                old_rect,
                new_rect,
            });
        }
    }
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
}
