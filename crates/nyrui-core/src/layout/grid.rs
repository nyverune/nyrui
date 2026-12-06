//! Two-dimensional `Grid` layout primitive with shared row and column track constraints.
//!
//! Implements the `Grid` layout container specified in **RFC-0001 §10.1**:
//! nested row/column `ratatui::layout::Layout` constraint splits with shared track definitions,
//! supporting both automatic row-major flow and explicit cell placement with row/column spans.

use crate::id::{Key, NodeKey};
use crate::layout::padding::Padding;
use crate::layout::primitives::{LayoutKind, LayoutNode};
use crate::node::{Children, ComponentDescriptor, UiNode};

use ratatui::layout::{Constraint, Direction, Flex, Layout, Rect, Spacing};

/// Explicit cell placement and spanning coordinates within a [`Grid`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GridPlacement {
    /// Zero-based starting row track index.
    pub row: usize,
    /// Zero-based starting column track index.
    pub column: usize,
    /// Number of row tracks spanned (minimum 1).
    pub row_span: usize,
    /// Number of column tracks spanned (minimum 1).
    pub col_span: usize,
}

impl GridPlacement {
    /// Creates a single-cell [`GridPlacement`] at `(row, column)` with `1x1` span.
    #[inline]
    #[must_use]
    pub const fn cell(row: usize, column: usize) -> Self {
        Self {
            row,
            column,
            row_span: 1,
            col_span: 1,
        }
    }

    /// Creates a [`GridPlacement`] starting at `(row, column)` spanning `row_span` rows
    /// and `col_span` columns (clamped to at least 1).
    #[inline]
    #[must_use]
    pub const fn span(row: usize, column: usize, row_span: usize, col_span: usize) -> Self {
        Self {
            row,
            column,
            row_span: if row_span == 0 { 1 } else { row_span },
            col_span: if col_span == 0 { 1 } else { col_span },
        }
    }
}

/// Runtime layout specification for a 2D [`Grid`] stored on an [`InstanceNode`](crate::runtime::InstanceNode).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridLayout {
    /// Vertical row track constraints. When empty, rows are inferred as equal `Fill(1)` tracks.
    pub rows: Vec<Constraint>,
    /// Horizontal column track constraints. When empty, columns are inferred as equal `Fill(1)` tracks.
    pub columns: Vec<Constraint>,
    /// Vertical spacing between row tracks.
    pub row_spacing: Spacing,
    /// Horizontal spacing between column tracks.
    pub column_spacing: Spacing,
    /// Inner padding applied before splitting row and column tracks.
    pub padding: Padding,
    /// Vertical distribution strategy for leftover height across row tracks.
    pub row_flex: Flex,
    /// Horizontal distribution strategy for leftover width across column tracks.
    pub column_flex: Flex,
    /// Optional explicit placement for each child (aligned with `InstanceNode::children`).
    pub placements: Vec<Option<GridPlacement>>,
}

impl Default for GridLayout {
    #[inline]
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            columns: Vec::new(),
            row_spacing: Spacing::Space(0),
            column_spacing: Spacing::Space(0),
            padding: Padding::ZERO,
            row_flex: Flex::Start,
            column_flex: Flex::Start,
            placements: Vec::new(),
        }
    }
}

impl GridLayout {
    /// Computes the bounding [`Rect`] for each of `child_count` children within `available`.
    ///
    /// Evaluates shared row and column tracks via [`ratatui::layout::Layout`] so cells in
    /// the same row share identical `y`/`height` and cells in the same column share identical
    /// `x`/`width`. Spanned cells cover the union from their starting track through their
    /// ending track (including interior spacing).
    #[must_use]
    pub fn resolve_cells(&self, available: Rect, child_count: usize) -> Vec<Rect> {
        if child_count == 0 {
            return Vec::new();
        }

        let content_area = self.padding.apply(available);

        // Infer track counts when one or both track lists are omitted.
        let (num_rows, num_cols) = match (self.rows.len(), self.columns.len()) {
            (r, c) if r > 0 && c > 0 => (r, c),
            (0, c) if c > 0 => (child_count.div_ceil(c), c),
            (r, 0) if r > 0 => (r, child_count.div_ceil(r)),
            _ => (child_count, 1),
        };

        let row_constraints: Vec<Constraint> = if self.rows.is_empty() {
            vec![Constraint::Fill(1); num_rows]
        } else {
            self.rows.clone()
        };

        let col_constraints: Vec<Constraint> = if self.columns.is_empty() {
            vec![Constraint::Fill(1); num_cols]
        } else {
            self.columns.clone()
        };

        let row_rects = Layout::default()
            .direction(Direction::Vertical)
            .spacing(self.row_spacing.clone())
            .flex(self.row_flex)
            .constraints(row_constraints)
            .split(content_area);

        let col_rects = Layout::default()
            .direction(Direction::Horizontal)
            .spacing(self.column_spacing.clone())
            .flex(self.column_flex)
            .constraints(col_constraints)
            .split(content_area);

        let mut results = Vec::with_capacity(child_count);
        let mut auto_index = 0usize;

        for idx in 0..child_count {
            let placement = match self.placements.get(idx).copied().flatten() {
                Some(explicit) => explicit,
                None => {
                    let row = auto_index / num_cols;
                    let col = auto_index % num_cols;
                    auto_index += 1;
                    GridPlacement::cell(row, col)
                }
            };

            if placement.row >= row_rects.len() || placement.column >= col_rects.len() {
                results.push(Rect::ZERO);
                continue;
            }

            let row_end = (placement.row + placement.row_span.max(1)).min(row_rects.len());
            let col_end = (placement.column + placement.col_span.max(1)).min(col_rects.len());

            let first_row = row_rects[placement.row];
            let last_row = row_rects[row_end - 1];
            let first_col = col_rects[placement.column];
            let last_col = col_rects[col_end - 1];

            let x = first_col.x;
            let y = first_row.y;
            let width = last_col.right().saturating_sub(first_col.x);
            let height = last_row.bottom().saturating_sub(first_row.y);

            results.push(Rect::new(x, y, width, height));
        }

        results
    }
}

/// Two-dimensional grid layout builder with shared row and column track definitions
/// (**RFC-0001 §10.1**).
///
/// Children added via [`Grid::child`] flow automatically in row-major order across the
/// configured tracks. Use [`Grid::cell`] or [`Grid::cell_span`] to place children at
/// explicit `(row, column)` coordinates or span multiple tracks.
#[derive(Debug)]
pub struct Grid {
    spec: GridLayout,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for Grid {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Grid {
    /// Creates a new empty [`Grid`] layout builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            spec: GridLayout::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Defines the vertical row track [`Constraint`]s.
    #[inline]
    #[must_use]
    pub fn rows(mut self, rows: impl IntoIterator<Item = Constraint>) -> Self {
        self.spec.rows = rows.into_iter().collect();
        self
    }

    /// Defines the horizontal column track [`Constraint`]s.
    #[inline]
    #[must_use]
    pub fn columns(mut self, columns: impl IntoIterator<Item = Constraint>) -> Self {
        self.spec.columns = columns.into_iter().collect();
        self
    }

    /// Sets vertical spacing between row tracks.
    #[inline]
    #[must_use]
    pub fn row_spacing(mut self, spacing: impl Into<Spacing>) -> Self {
        self.spec.row_spacing = spacing.into();
        self
    }

    /// Sets horizontal spacing between column tracks.
    #[inline]
    #[must_use]
    pub fn column_spacing(mut self, spacing: impl Into<Spacing>) -> Self {
        self.spec.column_spacing = spacing.into();
        self
    }

    /// Sets uniform spacing for both row and column tracks.
    #[inline]
    #[must_use]
    pub fn spacing(mut self, spacing: impl Into<Spacing>) -> Self {
        let s = spacing.into();
        self.spec.row_spacing = s.clone();
        self.spec.column_spacing = s;
        self
    }

    /// Sets inner [`Padding`] applied before splitting row and column tracks.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.spec.padding = padding.into();
        self
    }

    /// Sets vertical [`Flex`] distribution across row tracks.
    #[inline]
    #[must_use]
    pub fn row_flex(mut self, flex: Flex) -> Self {
        self.spec.row_flex = flex;
        self
    }

    /// Sets horizontal [`Flex`] distribution across column tracks.
    #[inline]
    #[must_use]
    pub fn column_flex(mut self, flex: Flex) -> Self {
        self.spec.column_flex = flex;
        self
    }

    /// Sets the same [`Flex`] distribution for both row and column tracks.
    #[inline]
    #[must_use]
    pub fn flex(mut self, flex: Flex) -> Self {
        self.spec.row_flex = flex;
        self.spec.column_flex = flex;
        self
    }

    /// Sets the [`Constraint`] applied to this `Grid` when nested inside a [`Row`](crate::layout::Row)
    /// or [`Column`](crate::layout::Column).
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends an auto-placed child (placed in row-major order).
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self.spec.placements.push(None);
        self
    }

    /// Appends a child placed explicitly at `(row, column)`.
    #[inline]
    #[must_use]
    pub fn cell(mut self, row: usize, column: usize, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self.spec
            .placements
            .push(Some(GridPlacement::cell(row, column)));
        self
    }

    /// Appends a child placed at `(row, column)` spanning `row_span` rows and `col_span` columns.
    #[inline]
    #[must_use]
    pub fn cell_span(
        mut self,
        row: usize,
        column: usize,
        row_span: usize,
        col_span: usize,
        child: impl Into<UiNode>,
    ) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self.spec
            .placements
            .push(Some(GridPlacement::span(row, column, row_span, col_span)));
        self
    }

    /// Conditionally appends an optional auto-placed child, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
            self.spec.placements.push(None);
        }
        self
    }

    /// Appends multiple auto-placed children in row-major order.
    #[inline]
    #[must_use]
    pub fn children<I, N>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item = N>,
        N: Into<UiNode>,
    {
        for child in children {
            let slot = self.next_slot;
            self.next_slot = self.next_slot.saturating_add(1);
            self.children.push(child.into().with_positional_index(slot));
            self.spec.placements.push(None);
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Grid`.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Consumes this builder and returns the underlying [`LayoutNode`].
    #[inline]
    #[must_use]
    pub fn into_layout_node(self) -> LayoutNode {
        LayoutNode {
            kind: LayoutKind::Grid(self.spec),
            constraint: self.constraint,
            key: self.key,
            children: self.children,
            focus: crate::focus::FocusOptions::new(),
        }
    }

    /// Consumes this builder and converts it into a [`UiNode::Layout`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Layout(Box::new(self.into_layout_node()))
    }

    /// Consumes this builder and converts it into a [`ComponentDescriptor`] for direct root mounting.
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        self.into_layout_node().into_descriptor()
    }
}

impl From<Grid> for LayoutNode {
    #[inline]
    fn from(grid: Grid) -> Self {
        grid.into_layout_node()
    }
}

impl From<Grid> for UiNode {
    #[inline]
    fn from(grid: Grid) -> Self {
        grid.into_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_auto_flow_shared_tracks_and_spacing() {
        let layout = GridLayout {
            rows: vec![Constraint::Length(4), Constraint::Fill(1)],
            columns: vec![Constraint::Length(10), Constraint::Fill(1)],
            row_spacing: Spacing::Space(1),
            column_spacing: Spacing::Space(2),
            padding: Padding::ZERO,
            row_flex: Flex::Start,
            column_flex: Flex::Start,
            placements: vec![None; 4],
        };

        let rects = layout.resolve_cells(Rect::new(0, 0, 50, 20), 4);
        assert_eq!(rects.len(), 4);
        // Columns: [0..10 (w=10)], gap 2, [12..50 (w=38)]
        // Rows: [0..4 (h=4)], gap 1, [5..20 (h=15)]
        assert_eq!(rects[0], Rect::new(0, 0, 10, 4));
        assert_eq!(rects[1], Rect::new(12, 0, 38, 4));
        assert_eq!(rects[2], Rect::new(0, 5, 10, 15));
        assert_eq!(rects[3], Rect::new(12, 5, 38, 15));
    }

    #[test]
    fn grid_explicit_cell_spanning_includes_interior_gaps() {
        let layout = GridLayout {
            rows: vec![
                Constraint::Length(3),
                Constraint::Length(5),
                Constraint::Length(2),
            ],
            columns: vec![
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(10),
            ],
            row_spacing: Spacing::Space(1),
            column_spacing: Spacing::Space(2),
            padding: Padding::ZERO,
            row_flex: Flex::Start,
            column_flex: Flex::Start,
            placements: vec![
                Some(GridPlacement::span(0, 0, 1, 3)), // full-width header across 3 cols + 2 gaps
                Some(GridPlacement::span(1, 0, 2, 1)), // left sidebar across rows 1..=2 + 1 gap
                Some(GridPlacement::span(1, 1, 2, 2)), // main content across rows 1..=2, cols 1..=2
            ],
        };

        // Total width: 10 + 2 + 10 + 2 + 10 = 34; total height: 3 + 1 + 5 + 1 + 2 = 12
        let rects = layout.resolve_cells(Rect::new(0, 0, 34, 12), 3);
        assert_eq!(rects[0], Rect::new(0, 0, 34, 3));
        assert_eq!(rects[1], Rect::new(0, 4, 10, 8));
        assert_eq!(rects[2], Rect::new(12, 4, 22, 8));
    }

    #[test]
    fn grid_inferred_rows_from_columns_only() {
        let layout = GridLayout {
            rows: Vec::new(),
            columns: vec![Constraint::Fill(1), Constraint::Fill(1)],
            ..GridLayout::default()
        };

        let rects = layout.resolve_cells(Rect::new(0, 0, 40, 20), 4);
        assert_eq!(rects[0], Rect::new(0, 0, 20, 10));
        assert_eq!(rects[1], Rect::new(20, 0, 20, 10));
        assert_eq!(rects[2], Rect::new(0, 10, 20, 10));
        assert_eq!(rects[3], Rect::new(20, 10, 20, 10));
    }
}
