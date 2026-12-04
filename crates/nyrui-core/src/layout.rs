//! Core layout primitives and Phase 4 Layout Solver Pass.
//!
//! Implements the layout architecture specified in **RFC-0001 §4.2 and §10.1**:
//! - Layout primitives: [`Row`], [`Column`], [`Stack`], [`Container`], and [`Spacer`].
//! - Geometry utilities: [`Padding`], [`Alignment`], [`HorizontalAlignment`],
//!   [`VerticalAlignment`], and [`SizeConstraints`].
//! - Top-down layout pass: [`LayoutSolver`] and [`compute_layout`], computing
//!   [`ratatui::layout::Rect`] coordinates for every mounted node and caching them
//!   in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).

pub mod alignment;
pub mod constraints;
pub mod padding;
pub mod primitives;
pub mod solver;

pub use alignment::{Alignment, HorizontalAlignment, VerticalAlignment};
pub use constraints::SizeConstraints;
pub use padding::Padding;
pub use primitives::{
    AxisLayout, Column, Container, ContainerLayout, LayoutKind, LayoutNode, Row, Spacer, Stack,
    StackLayout,
};
pub use ratatui::layout::{Constraint, Direction, Flex, Layout, Margin, Rect, Spacing};
pub use solver::{LayoutResult, LayoutSolver, ResizedNode, compute_layout};
