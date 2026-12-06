//! Declarative layout primitives (`Row`, `Column`, `Stack`, `Container`, `Spacer`) and
//! runtime layout descriptors.
//!
//! Implements the core layout primitives specified in **RFC-0001 §3.2 and §10.1**.

use crate::focus::FocusOptions;
use crate::id::{Key, NodeKey};
use crate::layout::alignment::Alignment;
use crate::layout::constraints::SizeConstraints;
use crate::layout::grid::{Grid, GridLayout};
use crate::layout::padding::Padding;
use crate::layout::scroll_area::{ScrollAreaProps, ScrollAreaState};
use crate::layout::split_pane::{SplitPaneProps, SplitPaneState};
use crate::node::{Children, ComponentDescriptor, UiNode};

use ratatui::layout::{Constraint, Direction, Flex, Spacing};
use std::any::{TypeId, type_name};

// -----------------------------------------------------------------------------
// Runtime Layout Specifications
// -----------------------------------------------------------------------------

/// Layout configuration for linear axis containers ([`Row`] and [`Column`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AxisLayout {
    /// Spacing (gap or overlap) inserted between adjacent children.
    pub spacing: Spacing,
    /// Inner padding applied before dividing child areas.
    pub padding: Padding,
    /// Distribution strategy for leftover space along the main axis.
    pub flex: Flex,
    /// Optional explicit constraints applied by child index when a child does not
    /// specify its own constraint.
    pub constraints: Vec<Constraint>,
}

impl Default for AxisLayout {
    #[inline]
    fn default() -> Self {
        Self {
            spacing: Spacing::Space(0),
            padding: Padding::ZERO,
            flex: Flex::Start,
            constraints: Vec::new(),
        }
    }
}

/// Layout configuration for an overlapping z-ordered [`Stack`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StackLayout {
    /// Inner padding applied before assigning the shared area to children.
    pub padding: Padding,
    /// Whether the renderer should clear the background area before drawing children.
    pub clear_background: bool,
}

/// Layout configuration for a bounded [`Container`] box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerLayout {
    /// Inner padding between the container's outer bounds and its child content area.
    pub padding: Padding,
    /// Positioning of the constrained box inside the area allocated by its parent.
    pub alignment: Alignment,
    /// Optional width/height constraints and min/max bounds.
    pub constraints: SizeConstraints,
}

/// Runtime layout behavior attached to a mounted [`InstanceNode`](crate::runtime::InstanceNode).
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutKind {
    /// Horizontal linear layout ([`Direction::Horizontal`]).
    Row(AxisLayout),
    /// Vertical linear layout ([`Direction::Vertical`]).
    Column(AxisLayout),
    /// Two-dimensional row/column track grid layout.
    Grid(GridLayout),
    /// Overlapping z-order stack assigning the same [`Rect`](ratatui::layout::Rect) to all children.
    Stack(StackLayout),
    /// Bounded container applying size constraints, alignment, and inner padding.
    Container(ContainerLayout),
    /// Empty leaf spacer occupying its allocated [`Rect`](ratatui::layout::Rect).
    Spacer,
    /// Stateful two-pane resizable split container backed by [`SplitPaneState`].
    SplitPane(SplitPaneProps),
    /// Stateful scrollable viewport with clipping backed by [`ScrollAreaState`].
    ScrollArea(ScrollAreaProps),
}

impl LayoutKind {
    /// Returns the unique [`TypeId`] identifying this layout primitive kind for reconciliation.
    #[inline]
    #[must_use]
    pub fn type_id(&self) -> TypeId {
        match self {
            LayoutKind::Row(_) => TypeId::of::<Row>(),
            LayoutKind::Column(_) => TypeId::of::<Column>(),
            LayoutKind::Grid(_) => TypeId::of::<Grid>(),
            LayoutKind::Stack(_) => TypeId::of::<Stack>(),
            LayoutKind::Container(_) => TypeId::of::<Container>(),
            LayoutKind::Spacer => TypeId::of::<Spacer>(),
            LayoutKind::SplitPane(_) => TypeId::of::<SplitPaneState>(),
            LayoutKind::ScrollArea(_) => TypeId::of::<ScrollAreaState>(),
        }
    }

    /// Returns the human-readable type name identifying this layout primitive kind.
    #[inline]
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            LayoutKind::Row(_) => type_name::<Row>(),
            LayoutKind::Column(_) => type_name::<Column>(),
            LayoutKind::Grid(_) => type_name::<Grid>(),
            LayoutKind::Stack(_) => type_name::<Stack>(),
            LayoutKind::Container(_) => type_name::<Container>(),
            LayoutKind::Spacer => type_name::<Spacer>(),
            LayoutKind::SplitPane(_) => type_name::<SplitPaneState>(),
            LayoutKind::ScrollArea(_) => type_name::<ScrollAreaState>(),
        }
    }

    /// Returns the [`Direction`] for linear axis layouts (`Row` / `Column`), or `None` otherwise.
    #[inline]
    #[must_use]
    pub const fn direction(&self) -> Option<Direction> {
        match self {
            LayoutKind::Row(_) => Some(Direction::Horizontal),
            LayoutKind::Column(_) => Some(Direction::Vertical),
            LayoutKind::Grid(_)
            | LayoutKind::Stack(_)
            | LayoutKind::Container(_)
            | LayoutKind::Spacer
            | LayoutKind::SplitPane(_)
            | LayoutKind::ScrollArea(_) => None,
        }
    }
}

// -----------------------------------------------------------------------------
// Declarative LayoutNode
// -----------------------------------------------------------------------------

/// Declarative layout node uniting a [`LayoutKind`] specification, optional parent-axis
/// [`Constraint`], reconciliation [`NodeKey`], and child [`UiNode`]s.
#[derive(Debug)]
pub struct LayoutNode {
    /// Layout behavior specification.
    pub kind: LayoutKind,
    /// Optional constraint applied when this node is a child of a [`Row`] or [`Column`].
    pub constraint: Option<Constraint>,
    /// Stable reconciliation key.
    pub key: NodeKey,
    /// Declarative child nodes contained inside this layout node.
    pub children: Children,
    /// Declarative focus configuration applied on mount and reconciliation (**RFC-0001 §9.1**).
    pub focus: FocusOptions,
}

impl LayoutNode {
    /// Creates a new [`LayoutNode`] with default positional key and empty children.
    #[inline]
    #[must_use]
    pub fn new(kind: LayoutKind) -> Self {
        Self {
            kind,
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            focus: FocusOptions::new(),
        }
    }

    /// Converts this layout node into a [`ComponentDescriptor`] ready for mounting or reconciliation.
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        ComponentDescriptor::from_layout(self)
    }

    /// Wraps this layout node directly into a [`UiNode::Layout`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Layout(Box::new(self))
    }
}

impl From<LayoutNode> for UiNode {
    #[inline]
    fn from(node: LayoutNode) -> Self {
        UiNode::Layout(Box::new(node))
    }
}

// -----------------------------------------------------------------------------
// Row
// -----------------------------------------------------------------------------

/// Horizontal layout container splitting available width across children left-to-right.
///
/// Lowers to `ratatui::layout::Layout` with [`Direction::Horizontal`] during the Phase 4
/// Layout Pass (**RFC-0001 §10.1**).
///
/// Defaults to [`Flex::Start`] so fixed constraints (such as [`Constraint::Length`]) retain
/// their exact requested size without stretching the last child. Use [`Row::flex`] to select
/// alternative distribution strategies (e.g. [`Flex::Center`], [`Flex::SpaceBetween`],
/// [`Flex::Legacy`]).
#[derive(Debug)]
pub struct Row {
    spec: AxisLayout,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for Row {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Row {
    /// Creates a new empty [`Row`] layout builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            spec: AxisLayout::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Sets the horizontal spacing (gap or overlap) between adjacent children.
    #[inline]
    #[must_use]
    pub fn spacing(mut self, spacing: impl Into<Spacing>) -> Self {
        self.spec.spacing = spacing.into();
        self
    }

    /// Sets inner [`Padding`] applied before splitting child areas.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.spec.padding = padding.into();
        self
    }

    /// Sets the [`Flex`] distribution strategy for leftover horizontal space.
    #[inline]
    #[must_use]
    pub fn flex(mut self, flex: Flex) -> Self {
        self.spec.flex = flex;
        self
    }

    /// Sets explicit default [`Constraint`]s for children by index.
    ///
    /// Used for any child that does not declare its own constraint.
    #[inline]
    #[must_use]
    pub fn constraints(mut self, constraints: impl IntoIterator<Item = Constraint>) -> Self {
        self.spec.constraints = constraints.into_iter().collect();
        self
    }

    /// Sets the [`Constraint`] applied to this `Row` when nested inside a parent [`Row`] or [`Column`].
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends a child node to the row.
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Appends a child node with an attached horizontal [`Constraint`].
    #[inline]
    #[must_use]
    pub fn child_with(self, constraint: Constraint, child: impl Into<UiNode>) -> Self {
        self.child(child.into().with_constraint(constraint))
    }

    /// Conditionally appends an optional child node, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
        }
        self
    }

    /// Appends multiple child nodes from an iterator.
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
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Row`.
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
            kind: LayoutKind::Row(self.spec),
            constraint: self.constraint,
            key: self.key,
            children: self.children,
            focus: FocusOptions::new(),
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

impl From<Row> for LayoutNode {
    #[inline]
    fn from(row: Row) -> Self {
        row.into_layout_node()
    }
}

impl From<Row> for UiNode {
    #[inline]
    fn from(row: Row) -> Self {
        row.into_node()
    }
}

// -----------------------------------------------------------------------------
// Column
// -----------------------------------------------------------------------------

/// Vertical layout container splitting available height across children top-to-bottom.
///
/// Lowers to `ratatui::layout::Layout` with [`Direction::Vertical`] during the Phase 4
/// Layout Pass (**RFC-0001 §10.1**).
///
/// Defaults to [`Flex::Start`] so fixed constraints (such as [`Constraint::Length`]) retain
/// their exact requested size without stretching the last child. Use [`Column::flex`] to select
/// alternative distribution strategies.
#[derive(Debug)]
pub struct Column {
    spec: AxisLayout,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for Column {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Column {
    /// Creates a new empty [`Column`] layout builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            spec: AxisLayout::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Sets the vertical spacing (gap or overlap) between adjacent children.
    #[inline]
    #[must_use]
    pub fn spacing(mut self, spacing: impl Into<Spacing>) -> Self {
        self.spec.spacing = spacing.into();
        self
    }

    /// Sets inner [`Padding`] applied before splitting child areas.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.spec.padding = padding.into();
        self
    }

    /// Sets the [`Flex`] distribution strategy for leftover vertical space.
    #[inline]
    #[must_use]
    pub fn flex(mut self, flex: Flex) -> Self {
        self.spec.flex = flex;
        self
    }

    /// Sets explicit default [`Constraint`]s for children by index.
    ///
    /// Used for any child that does not declare its own constraint.
    #[inline]
    #[must_use]
    pub fn constraints(mut self, constraints: impl IntoIterator<Item = Constraint>) -> Self {
        self.spec.constraints = constraints.into_iter().collect();
        self
    }

    /// Sets the [`Constraint`] applied to this `Column` when nested inside a parent [`Row`] or [`Column`].
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends a child node to the column.
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Appends a child node with an attached vertical [`Constraint`].
    #[inline]
    #[must_use]
    pub fn child_with(self, constraint: Constraint, child: impl Into<UiNode>) -> Self {
        self.child(child.into().with_constraint(constraint))
    }

    /// Conditionally appends an optional child node, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
        }
        self
    }

    /// Appends multiple child nodes from an iterator.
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
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Column`.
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
            kind: LayoutKind::Column(self.spec),
            constraint: self.constraint,
            key: self.key,
            children: self.children,
            focus: FocusOptions::new(),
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

impl From<Column> for LayoutNode {
    #[inline]
    fn from(column: Column) -> Self {
        column.into_layout_node()
    }
}

impl From<Column> for UiNode {
    #[inline]
    fn from(column: Column) -> Self {
        column.into_node()
    }
}

// -----------------------------------------------------------------------------
// Stack
// -----------------------------------------------------------------------------

/// Overlapping z-ordered layout container assigning the same [`Rect`](ratatui::layout::Rect)
/// to every child in insertion order (**RFC-0001 §10.1**).
///
/// Useful for layered views, backdrops, and modal overlays where later children draw on top
/// of earlier ones. Combine with [`Container`] children to align smaller layers within the stack.
#[derive(Debug)]
pub struct Stack {
    spec: StackLayout,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for Stack {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Stack {
    /// Creates a new empty [`Stack`] layout builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            spec: StackLayout::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Sets inner [`Padding`] applied before assigning the shared area to children.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.spec.padding = padding.into();
        self
    }

    /// Configures whether the renderer should clear the background region before drawing children.
    #[inline]
    #[must_use]
    pub fn clear_background(mut self, clear: bool) -> Self {
        self.spec.clear_background = clear;
        self
    }

    /// Sets the [`Constraint`] applied to this `Stack` when nested inside a parent [`Row`] or [`Column`].
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends a layered child node in z-order (later children render above earlier ones).
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Conditionally appends an optional layered child node, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
        }
        self
    }

    /// Appends multiple layered child nodes in z-order.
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
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Stack`.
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
            kind: LayoutKind::Stack(self.spec),
            constraint: self.constraint,
            key: self.key,
            children: self.children,
            focus: FocusOptions::new(),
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

impl From<Stack> for LayoutNode {
    #[inline]
    fn from(stack: Stack) -> Self {
        stack.into_layout_node()
    }
}

impl From<Stack> for UiNode {
    #[inline]
    fn from(stack: Stack) -> Self {
        stack.into_node()
    }
}

// -----------------------------------------------------------------------------
// Container
// -----------------------------------------------------------------------------

/// Box layout container supporting inner [`Padding`], [`Alignment`], and 2D [`SizeConstraints`].
///
/// During the Phase 4 Layout Pass:
/// 1. Resolves its own dimensions against the parent's allocated area using [`SizeConstraints`].
/// 2. Positions its bounding [`Rect`](ratatui::layout::Rect) within the allocated area using [`Alignment`]
///    and caches it in [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
/// 3. Applies [`Padding`] to derive the inner content area passed to its children.
///
/// When placed inside a [`Row`] or [`Column`], an explicit [`Container::constraint`] takes
/// precedence; otherwise `width` (in a [`Row`]) or `height` (in a [`Column`]) is used automatically.
#[derive(Debug)]
pub struct Container {
    spec: ContainerLayout,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for Container {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Container {
    /// Creates a new empty [`Container`] layout builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            spec: ContainerLayout::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Sets inner [`Padding`] separating the container's bounds from its child content area.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.spec.padding = padding.into();
        self
    }

    /// Sets [`Alignment`] used to position this container's constrained box within its parent area.
    #[inline]
    #[must_use]
    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.spec.alignment = alignment;
        self
    }

    /// Replaces the container's 2D [`SizeConstraints`].
    #[inline]
    #[must_use]
    pub fn size_constraints(mut self, constraints: SizeConstraints) -> Self {
        self.spec.constraints = constraints;
        self
    }

    /// Sets the preferred horizontal [`Constraint`].
    #[inline]
    #[must_use]
    pub fn width(mut self, width: Constraint) -> Self {
        self.spec.constraints.width = Some(width);
        self
    }

    /// Sets the preferred vertical [`Constraint`].
    #[inline]
    #[must_use]
    pub fn height(mut self, height: Constraint) -> Self {
        self.spec.constraints.height = Some(height);
        self
    }

    /// Sets the minimum width clamp in columns.
    #[inline]
    #[must_use]
    pub fn min_width(mut self, min: u16) -> Self {
        self.spec.constraints.min_width = Some(min);
        self
    }

    /// Sets the maximum width clamp in columns.
    #[inline]
    #[must_use]
    pub fn max_width(mut self, max: u16) -> Self {
        self.spec.constraints.max_width = Some(max);
        self
    }

    /// Sets the minimum height clamp in rows.
    #[inline]
    #[must_use]
    pub fn min_height(mut self, min: u16) -> Self {
        self.spec.constraints.min_height = Some(min);
        self
    }

    /// Sets the maximum height clamp in rows.
    #[inline]
    #[must_use]
    pub fn max_height(mut self, max: u16) -> Self {
        self.spec.constraints.max_height = Some(max);
        self
    }

    /// Sets an explicit parent-axis [`Constraint`] override when nested inside a [`Row`] or [`Column`].
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends a child node to the container.
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Conditionally appends an optional child node, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
        }
        self
    }

    /// Appends multiple child nodes from an iterator.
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
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Container`.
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
            kind: LayoutKind::Container(self.spec),
            constraint: self.constraint,
            key: self.key,
            children: self.children,
            focus: FocusOptions::new(),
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

impl From<Container> for LayoutNode {
    #[inline]
    fn from(container: Container) -> Self {
        container.into_layout_node()
    }
}

impl From<Container> for UiNode {
    #[inline]
    fn from(container: Container) -> Self {
        container.into_node()
    }
}

// -----------------------------------------------------------------------------
// Spacer
// -----------------------------------------------------------------------------

/// Empty leaf layout primitive that claims space inside a [`Row`] or [`Column`].
///
/// By default ([`Spacer::new`]), a spacer leaves its constraint unset so it falls back to
/// [`Constraint::Fill(1)`](Constraint::Fill) (or any explicit constraint configured on the
/// parent's `.constraints(...)` list). Use [`Spacer::length`], [`Spacer::fill`],
/// [`Spacer::min`], or [`Spacer::constraint`] to specify an explicit sizing constraint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spacer {
    constraint: Option<Constraint>,
    key: NodeKey,
}

impl Default for Spacer {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Spacer {
    /// Creates a flexible [`Spacer`] (defaults to [`Constraint::Fill(1)`](Constraint::Fill)).
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            constraint: None,
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a proportional flexible [`Spacer`] with [`Constraint::Fill(weight)`](Constraint::Fill).
    #[inline]
    #[must_use]
    pub fn fill(weight: u16) -> Self {
        Self {
            constraint: Some(Constraint::Fill(weight)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a fixed-size [`Spacer`] with [`Constraint::Length(size)`](Constraint::Length).
    #[inline]
    #[must_use]
    pub fn length(size: u16) -> Self {
        Self {
            constraint: Some(Constraint::Length(size)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a minimum-sized [`Spacer`] with [`Constraint::Min(size)`](Constraint::Min).
    #[inline]
    #[must_use]
    pub fn min(size: u16) -> Self {
        Self {
            constraint: Some(Constraint::Min(size)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a maximum-sized [`Spacer`] with [`Constraint::Max(size)`](Constraint::Max).
    #[inline]
    #[must_use]
    pub fn max(size: u16) -> Self {
        Self {
            constraint: Some(Constraint::Max(size)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a percentage-sized [`Spacer`] with [`Constraint::Percentage(percent)`](Constraint::Percentage).
    #[inline]
    #[must_use]
    pub fn percentage(percent: u16) -> Self {
        Self {
            constraint: Some(Constraint::Percentage(percent)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Creates a ratio-sized [`Spacer`] with [`Constraint::Ratio(numerator, denominator)`](Constraint::Ratio).
    #[inline]
    #[must_use]
    pub fn ratio(numerator: u32, denominator: u32) -> Self {
        Self {
            constraint: Some(Constraint::Ratio(numerator, denominator)),
            key: NodeKey::positional(0, 0),
        }
    }

    /// Sets an explicit [`Constraint`] on this `Spacer`.
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `Spacer`.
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
            kind: LayoutKind::Spacer,
            constraint: self.constraint,
            key: self.key,
            children: Children::new(),
            focus: FocusOptions::new(),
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

impl From<Spacer> for LayoutNode {
    #[inline]
    fn from(spacer: Spacer) -> Self {
        spacer.into_layout_node()
    }
}

impl From<Spacer> for UiNode {
    #[inline]
    fn from(spacer: Spacer) -> Self {
        spacer.into_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_and_column_builder_slots_and_keys() {
        let row = Row::new()
            .spacing(2)
            .padding(Padding::horizontal(3))
            .flex(Flex::SpaceBetween)
            .child(UiNode::text("a"))
            .child_opt(None::<UiNode>)
            .child(UiNode::text("b"))
            .with_key("toolbar")
            .into_layout_node();

        assert_eq!(row.key, NodeKey::explicit("toolbar"));
        assert_eq!(row.children.len(), 2);
        // Second child retains slot index 2 even though slot 1 was None
        assert_eq!(row.children[0].key(), Some(&NodeKey::positional(0, 0)));
        assert_eq!(row.children[1].key(), Some(&NodeKey::positional(0, 2)));
        assert_eq!(row.kind.direction(), Some(Direction::Horizontal));

        let col = Column::new()
            .constraint(Constraint::Fill(1))
            .into_layout_node();
        assert_eq!(col.constraint, Some(Constraint::Fill(1)));
        assert_eq!(col.kind.direction(), Some(Direction::Vertical));
    }

    #[test]
    fn stack_container_and_spacer_descriptors() {
        let stack = Stack::new()
            .padding(Padding::all(1))
            .clear_background(true)
            .into_layout_node();
        assert_eq!(
            stack.kind,
            LayoutKind::Stack(StackLayout {
                padding: Padding::all(1),
                clear_background: true,
            })
        );

        let container = Container::new()
            .padding(Padding::vertical(2))
            .alignment(Alignment::CENTER)
            .width(Constraint::Length(30))
            .height(Constraint::Percentage(50))
            .min_width(10)
            .max_width(40)
            .into_layout_node();
        assert_eq!(
            container.kind,
            LayoutKind::Container(ContainerLayout {
                padding: Padding::vertical(2),
                alignment: Alignment::CENTER,
                constraints: SizeConstraints::new()
                    .width(Constraint::Length(30))
                    .height(Constraint::Percentage(50))
                    .min_width(10)
                    .max_width(40),
            })
        );

        let default_spacer = Spacer::new().into_layout_node();
        assert_eq!(default_spacer.kind, LayoutKind::Spacer);
        assert_eq!(default_spacer.constraint, None);

        let fixed_spacer = Spacer::length(4).into_layout_node();
        assert_eq!(fixed_spacer.constraint, Some(Constraint::Length(4)));
    }
}
