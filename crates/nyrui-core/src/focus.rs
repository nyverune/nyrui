//! Keyboard focus tracking, cyclic traversal, focus trapping, and unmount recovery.
//!
//! Implements the focus management subsystem specified in **RFC-0001 §9.1 and §9.2**:
//! - [`FocusManager`]: Maintains a stack of [`FocusContext`] layers, handles `Tab` / `Shift+Tab`
//!   traversal, triggers `on_focus` / `on_blur` lifecycle hooks, and evacuates focus on unmount.
//! - [`FocusContext`]: Per-layer state tracking `active_focus: Option<NodeId>` and the ordered
//!   list of focusable [`NodeId`](crate::id::NodeId)s.
//! - [`FocusDirection`]: Forward (`Tab`) or backward (`Shift+Tab`) cyclic traversal direction.
//! - [`FocusTransition`]: Describes the outgoing and incoming focus targets of a transition.
//! - [`FocusOptions`]: Declarative focus metadata (`focusable`, `disabled`, `focus_group`, `tab_index`)
//!   attachable to [`UiNode`](crate::node::UiNode) and [`ComponentDescriptor`](crate::node::ComponentDescriptor).
//! - [`FocusError`]: Structured error returned by explicit [`FocusManager::focus`] requests.
//! - [`collect_focusables`]: Pre-order collector sorting focusable nodes by `(tab_index, pre_order)`.

pub mod context;
pub mod manager;
pub mod options;

pub use context::{FocusContext, FocusDirection, FocusError, FocusTransition};
pub use manager::{FocusManager, collect_focusables, is_in_subtree, is_node_focusable};
pub use options::FocusOptions;
