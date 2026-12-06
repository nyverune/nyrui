//! 3-phase Capture / Target / Bubble event propagation and spatial mouse hit-testing.
//!
//! Implements the event routing pipeline specified in **RFC-0001 §8.1**:
//! - [`UiEvent`]: Normalized terminal input event (`Key`, `Mouse`, `Paste`, `Resize`)
//!   converted from [`crossterm::event::Event`].
//! - [`EventDispatcher`]: Traverses the ancestor path `[root, ..., parent, target]` across
//!   [`EventPhase::Capture`] (`root -> parent`), [`EventPhase::Target`] (`target`), and
//!   [`EventPhase::Bubble`] (`parent -> root`), honoring [`EventPropagation::Stop`].
//! - [`hit_test()`] & [`hit_test_with_overlays`]: $O(\text{depth})$ spatial mouse hit-testing
//!   against cached [`InstanceNode::rect`](crate::runtime::InstanceNode::rect), respecting
//!   z-order, `ScrollArea` viewport clipping, and modal backdrops.
//! - [`resolve_event_target`]: Resolves the event target [`NodeId`](crate::id::NodeId) from
//!   focus state, overlays, or mouse coordinates.
//! - [`Keymap`], [`KeyChord`], & [`KeyScope`]: Centralized contextual keybinding registry with
//!   chord parsing and automatic text-input suppression (**RFC-0001 §8.3**).

pub mod dispatcher;
pub mod hit_test;
pub mod keymap;
pub mod types;

pub use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
pub use dispatcher::{EventDispatcher, dispatch_event};
pub use hit_test::{
    ancestor_path, find_focused_node, hit_test, hit_test_with_overlays, rect_contains_point,
    resolve_event_target,
};
pub use keymap::{ChordParseError, KeyChord, KeyResolveContext, KeyScope, Keymap, is_editing_text};
pub use types::{
    DispatchResult, EventContext, EventListener, EventPhase, EventPropagation, OverlayLayer,
    UiEvent,
};
