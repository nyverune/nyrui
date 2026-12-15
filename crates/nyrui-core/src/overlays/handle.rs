//! Shared interior-mutable overlay command handle exposed via `ctx.overlays()` (**RFC-0001 §9.2**).

use super::config::{ModalConfig, OverlayId};
use crate::node::UiNode;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroU64;
use std::rc::Rc;

/// Queued mutation targeting the runtime's [`super::OverlayManager`].
#[derive(Debug)]
pub(crate) enum OverlayCommand {
    /// Mount a new overlay subtree with the pre-allocated [`OverlayId`].
    Open {
        id: OverlayId,
        config: ModalConfig,
        node: UiNode,
    },
    /// Reconcile an existing mounted overlay's root subtree against a new [`UiNode`].
    Update { id: OverlayId, node: UiNode },
    /// Unmount and dismiss the overlay matching `id`.
    Close(OverlayId),
    /// Unmount and dismiss the topmost active overlay, if any.
    CloseTop,
    /// Unmount and dismiss all active overlays in LIFO order.
    CloseAll,
}

#[derive(Debug)]
struct OverlayQueueState {
    next_id: u64,
    commands: VecDeque<OverlayCommand>,
}

impl Default for OverlayQueueState {
    fn default() -> Self {
        Self {
            next_id: 1,
            commands: VecDeque::new(),
        }
    }
}

impl OverlayQueueState {
    fn alloc_id(&mut self) -> OverlayId {
        let raw = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("OverlayId counter overflow");
        let nz = NonZeroU64::new(raw).expect("OverlayId counter starts at 1");
        OverlayId::new(nz)
    }
}

/// Cheaply cloneable, single-threaded handle returned by
/// [`ComponentContext::overlays`](crate::component::ComponentContext::overlays) and
/// [`RenderContext::overlays`](crate::component::RenderContext::overlays) for opening,
/// updating, and closing overlays without borrowing `&mut Runtime` (**RFC-0001 §9.2**).
///
/// Commands issued through `OverlayHandle` are queued in FIFO order and reconciled by
/// [`super::OverlayManager::reconcile`] during [`Runtime::flush`](crate::runtime::Runtime::flush)
/// or [`Runtime::reconcile_overlays`](crate::runtime::Runtime::reconcile_overlays).
///
/// Because `OverlayHandle` is `Clone + 'static`, it can also be captured inside
/// [`Callback`](crate::callback::Callback) closures so child widgets (such as a modal's
/// "Cancel" or "Confirm" buttons) can dismiss an overlay directly.
#[derive(Clone, Default)]
pub struct OverlayHandle {
    state: Rc<RefCell<OverlayQueueState>>,
}

impl OverlayHandle {
    /// Creates a new detached [`OverlayHandle`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(OverlayQueueState::default())),
        }
    }

    /// Queues a new modal (or configured overlay) subtree to be mounted on top of the
    /// overlay stack and immediately returns its allocated [`OverlayId`] (**RFC-0001 §9.2**).
    ///
    /// # Example
    ///
    /// ```rust
    /// use nyrui_core::node::UiNode;
    /// use nyrui_core::overlays::{ModalConfig, OverlayHandle};
    ///
    /// let overlays = OverlayHandle::new();
    /// let id = overlays.open_modal(
    ///     ModalConfig::new().trap_focus(true).close_on_escape(true),
    ///     UiNode::text("Confirm deletion?"),
    /// );
    /// overlays.close(id);
    /// assert_eq!(overlays.pending_len(), 2);
    /// ```
    pub fn open_modal(&self, config: ModalConfig, node: impl Into<UiNode>) -> OverlayId {
        let mut state = self.state.borrow_mut();
        let id = state.alloc_id();
        state.commands.push_back(OverlayCommand::Open {
            id,
            config,
            node: node.into(),
        });
        id
    }

    /// Convenience helper queuing a non-blocking floating overlay (`ModalConfig::floating()`).
    #[inline]
    pub fn open_floating(&self, node: impl Into<UiNode>) -> OverlayId {
        self.open_modal(ModalConfig::floating(), node)
    }

    /// Queues an in-place reconciliation update for an active overlay's root [`UiNode`].
    #[inline]
    pub fn update(&self, id: OverlayId, node: impl Into<UiNode>) {
        self.state
            .borrow_mut()
            .commands
            .push_back(OverlayCommand::Update {
                id,
                node: node.into(),
            });
    }

    /// Queues dismissal of the overlay identified by `id` (**RFC-0001 §9.2**).
    ///
    /// Closing an already-closed or unknown [`OverlayId`] is a safe no-op during reconciliation.
    #[inline]
    pub fn close(&self, id: OverlayId) {
        self.state
            .borrow_mut()
            .commands
            .push_back(OverlayCommand::Close(id));
    }

    /// Queues dismissal of the topmost active overlay, if any.
    #[inline]
    pub fn close_top(&self) {
        self.state
            .borrow_mut()
            .commands
            .push_back(OverlayCommand::CloseTop);
    }

    /// Queues dismissal of all active overlays in LIFO stacking order.
    #[inline]
    pub fn close_all(&self) {
        self.state
            .borrow_mut()
            .commands
            .push_back(OverlayCommand::CloseAll);
    }

    /// Returns `true` if there are queued overlay commands awaiting reconciliation.
    #[inline]
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.state.borrow().commands.is_empty()
    }

    /// Returns the number of queued overlay commands awaiting reconciliation.
    #[inline]
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.state.borrow().commands.len()
    }

    /// Pops the next queued command without holding any `RefCell` borrow across execution.
    #[inline]
    pub(crate) fn pop_command(&self) -> Option<OverlayCommand> {
        self.state.borrow_mut().commands.pop_front()
    }
}

impl fmt::Debug for OverlayHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.state.borrow();
        f.debug_struct("OverlayHandle")
            .field("pending_commands", &state.commands.len())
            .field("next_id", &state.next_id)
            .finish()
    }
}
