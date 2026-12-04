//! Core layout primitives, stateful layout containers, and Phase 4 Layout Solver Pass.
//!
//! Implements the layout architecture specified in **RFC-0001 §4.2 and §10.1**:
//! - Stateless layout primitives: [`Row`], [`Column`], [`Grid`], [`Stack`], [`Container`],
//!   and [`Spacer`].
//! - Stateful layout containers: [`SplitPane`] (resizable two-pane ratio in component state)
//!   and [`ScrollArea`] (scrollable `(offset_x, offset_y)` viewport with child clipping).
//! - Geometry utilities: [`Padding`], [`Alignment`], [`HorizontalAlignment`],
//!   [`VerticalAlignment`], [`SizeConstraints`], [`ViewportClip`], [`clip_rect_to_viewport`],
//!   and [`clip_buffer_to_viewport`].
//! - Top-down layout pass: [`LayoutSolver`], [`compute_layout`], and
//!   [`compute_layout_with_dirty`], computing [`ratatui::layout::Rect`] coordinates for every
//!   mounted node, caching them in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect),
//!   and dispatching [`Component::on_resize`](crate::component::Component::on_resize).

pub mod alignment;
pub mod constraints;
pub mod grid;
pub mod padding;
pub mod primitives;
pub mod scroll_area;
pub mod solver;
pub mod split_pane;

pub use alignment::{Alignment, HorizontalAlignment, VerticalAlignment};
pub use constraints::SizeConstraints;
pub use grid::{Grid, GridLayout, GridPlacement};
pub use padding::Padding;
pub use primitives::{
    AxisLayout, Column, Container, ContainerLayout, LayoutKind, LayoutNode, Row, Spacer, Stack,
    StackLayout,
};
pub use ratatui::layout::{Constraint, Direction, Flex, Layout, Margin, Rect, Spacing};
pub use scroll_area::{
    ScrollArea, ScrollAreaMsg, ScrollAreaProps, ScrollAreaState, ViewportClip,
    clip_buffer_to_viewport, clip_rect_to_viewport,
};
pub use solver::{
    LayoutResult, LayoutSolver, ResizedNode, compute_layout, compute_layout_with_dirty,
};
pub use split_pane::{SplitPane, SplitPaneMsg, SplitPaneProps, SplitPaneState, SplitRects};
