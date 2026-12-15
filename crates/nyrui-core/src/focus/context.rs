//! Focus stack layer context, traversal direction, transitions, and error types.

use crate::id::NodeId;

use std::fmt;

/// Direction of cyclic keyboard focus traversal (**RFC-0001 §9.1**).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum FocusDirection {
    /// Advance focus forward (`Tab`).
    Forward,
    /// Move focus backward (`Shift+Tab`).
    Backward,
}

/// Summary of a focus transition returned by [`super::FocusManager`] operations.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct FocusTransition {
    /// Node that previously held active focus before the operation, if any.
    pub previous: Option<NodeId>,
    /// Node that holds active focus after the operation, if any.
    pub current: Option<NodeId>,
}

impl FocusTransition {
    /// Creates a new [`FocusTransition`] from `previous` to `current`.
    #[inline]
    #[must_use]
    pub const fn new(previous: Option<NodeId>, current: Option<NodeId>) -> Self {
        Self { previous, current }
    }

    /// Returns `true` if focus transitioned to a different target (`previous != current`).
    #[inline]
    #[must_use]
    pub fn changed(self) -> bool {
        self.previous != self.current
    }
}

/// Error returned when an explicit focus request cannot be satisfied.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum FocusError {
    /// The target node does not exist in the arena or is no longer mounted.
    NodeNotMounted(NodeId),
    /// The target node is not marked [`NodeFlags::FOCUSABLE`](crate::runtime::NodeFlags::FOCUSABLE).
    NotFocusable(NodeId),
    /// The target node or one of its ancestors is marked
    /// [`NodeFlags::DISABLED`](crate::runtime::NodeFlags::DISABLED).
    Disabled(NodeId),
    /// The target node or one of its ancestors is marked
    /// [`NodeFlags::SUSPENDED`](crate::runtime::NodeFlags::SUSPENDED) (e.g. an inactive
    /// `keep_alive` route).
    Suspended(NodeId),
    /// The target node is outside the active [`FocusContext`]'s trapped subtree root.
    OutsideActiveContext {
        /// The requested node that lies outside the active focus layer.
        target: NodeId,
        /// The subtree root confining the active focus layer.
        root: NodeId,
    },
}

impl fmt::Display for FocusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotMounted(id) => write!(f, "cannot focus unmounted node {id:?}"),
            Self::NotFocusable(id) => write!(f, "node {id:?} is not marked FOCUSABLE"),
            Self::Disabled(id) => write!(f, "node {id:?} (or an ancestor) is DISABLED"),
            Self::Suspended(id) => write!(f, "node {id:?} (or an ancestor) is SUSPENDED"),
            Self::OutsideActiveContext { target, root } => {
                write!(
                    f,
                    "node {target:?} lies outside active focus context rooted at {root:?}"
                )
            }
        }
    }
}

impl std::error::Error for FocusError {}

/// Recorded ancestor position for the currently focused node, used to evacuate focus
/// to the nearest focusable sibling or parent focus group if the node is unmounted.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) struct FocusAncestor {
    /// Ancestor node identifier.
    pub id: NodeId,
    /// Index of the child branch containing the focused node within `id.children`.
    pub child_index: usize,
}

/// A single focus layer in [`super::FocusManager`]'s focus stack (**RFC-0001 §9.1 & §9.2**).
///
/// The base application view occupies the bottom of the stack; each stacked modal overlay
/// with focus trapping pushes a new [`FocusContext`] layer above it. Each layer tracks its
/// own `active_focus` and ordered list of focusable [`NodeId`]s collected during traversal.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FocusContext {
    /// Optional subtree root confining this focus layer (e.g. main view root or modal root).
    pub root: Option<NodeId>,
    /// Currently focused [`NodeId`] within this layer, if any.
    pub active_focus: Option<NodeId>,
    /// Ordered focusable [`NodeId`]s collected from this layer's subtree, sorted by
    /// `(tab_index, pre_order_position)`.
    pub focusables: Vec<NodeId>,
    /// Captured ancestor chain from immediate parent up to `root` for `active_focus`.
    pub(crate) focus_ancestors: Vec<FocusAncestor>,
    /// Cached index of `active_focus` inside `focusables` for fallback recovery.
    pub(crate) last_focus_index: Option<usize>,
}

impl FocusContext {
    /// Creates a new [`FocusContext`] optionally scoped to `root`.
    #[inline]
    #[must_use]
    pub fn new(root: Option<NodeId>) -> Self {
        Self {
            root,
            active_focus: None,
            focusables: Vec::new(),
            focus_ancestors: Vec::new(),
            last_focus_index: None,
        }
    }

    /// Returns the subtree root confining this focus layer, if any.
    #[inline]
    #[must_use]
    pub const fn root(&self) -> Option<NodeId> {
        self.root
    }

    /// Returns the currently focused [`NodeId`] in this layer, if any.
    #[inline]
    #[must_use]
    pub const fn active_focus(&self) -> Option<NodeId> {
        self.active_focus
    }

    /// Returns the ordered slice of focusable [`NodeId`]s in this layer.
    #[inline]
    #[must_use]
    pub fn focusables(&self) -> &[NodeId] {
        &self.focusables
    }

    /// Returns `true` if `id` is currently listed in this layer's focusables.
    #[inline]
    #[must_use]
    pub fn contains_focusable(&self, id: NodeId) -> bool {
        self.focusables.contains(&id)
    }

    /// Returns `true` if this layer has no collected focusable nodes.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.focusables.is_empty()
    }
}
