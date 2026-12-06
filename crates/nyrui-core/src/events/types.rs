//! Normalized UI event types, propagation phases, overlay descriptors, and listener handles.

use crate::id::NodeId;

use crossterm::event::{Event as CrosstermEvent, KeyEvent, MouseEvent};
use std::fmt;
use std::rc::Rc;

/// Normalized terminal input event routed through the Nyrui event pipeline (**RFC-0001 §8.1**).
///
/// Wraps [`crossterm::event::Event`] variants relevant to UI interaction while discarding
/// terminal focus-gained/focus-lost notifications via [`UiEvent::from_crossterm`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEvent {
    /// Keyboard press, repeat, or release event.
    Key(KeyEvent),
    /// Mouse click, drag, movement, or scroll event.
    Mouse(MouseEvent),
    /// Bracketed paste text payload.
    Paste(String),
    /// Terminal viewport resize notification.
    Resize {
        /// New terminal width in columns.
        width: u16,
        /// New terminal height in rows.
        height: u16,
    },
}

impl UiEvent {
    /// Normalizes a [`crossterm::event::Event`] into a [`UiEvent`].
    ///
    /// Returns `None` for terminal-window focus notifications (`FocusGained` / `FocusLost`).
    #[inline]
    #[must_use]
    pub fn from_crossterm(event: CrosstermEvent) -> Option<Self> {
        match event {
            CrosstermEvent::Key(key) => Some(Self::Key(key)),
            CrosstermEvent::Mouse(mouse) => Some(Self::Mouse(mouse)),
            CrosstermEvent::Paste(text) => Some(Self::Paste(text)),
            CrosstermEvent::Resize(width, height) => Some(Self::Resize { width, height }),
            CrosstermEvent::FocusGained | CrosstermEvent::FocusLost => None,
        }
    }

    /// Creates a [`UiEvent::Key`] event.
    #[inline]
    #[must_use]
    pub const fn key(event: KeyEvent) -> Self {
        Self::Key(event)
    }

    /// Creates a [`UiEvent::Mouse`] event.
    #[inline]
    #[must_use]
    pub const fn mouse(event: MouseEvent) -> Self {
        Self::Mouse(event)
    }

    /// Creates a [`UiEvent::Paste`] event.
    #[inline]
    #[must_use]
    pub fn paste(text: impl Into<String>) -> Self {
        Self::Paste(text.into())
    }

    /// Creates a [`UiEvent::Resize`] event.
    #[inline]
    #[must_use]
    pub const fn resize(width: u16, height: u16) -> Self {
        Self::Resize { width, height }
    }

    /// Returns the inner [`KeyEvent`] if this is a [`UiEvent::Key`].
    #[inline]
    #[must_use]
    pub const fn as_key(&self) -> Option<&KeyEvent> {
        match self {
            Self::Key(k) => Some(k),
            _ => None,
        }
    }

    /// Returns the inner [`MouseEvent`] if this is a [`UiEvent::Mouse`].
    #[inline]
    #[must_use]
    pub const fn as_mouse(&self) -> Option<&MouseEvent> {
        match self {
            Self::Mouse(m) => Some(m),
            _ => None,
        }
    }

    /// Returns the pasted text slice if this is a [`UiEvent::Paste`].
    #[inline]
    #[must_use]
    pub fn as_paste(&self) -> Option<&str> {
        match self {
            Self::Paste(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns `(width, height)` if this is a [`UiEvent::Resize`].
    #[inline]
    #[must_use]
    pub const fn as_resize(&self) -> Option<(u16, u16)> {
        match self {
            Self::Resize { width, height } => Some((*width, *height)),
            _ => None,
        }
    }

    /// Returns `(column, row)` coordinates if this is a [`UiEvent::Mouse`].
    #[inline]
    #[must_use]
    pub const fn mouse_position(&self) -> Option<(u16, u16)> {
        match self {
            Self::Mouse(m) => Some((m.column, m.row)),
            _ => None,
        }
    }
}

impl TryFrom<CrosstermEvent> for UiEvent {
    type Error = CrosstermEvent;

    #[inline]
    fn try_from(event: CrosstermEvent) -> Result<Self, Self::Error> {
        match event {
            CrosstermEvent::Key(key) => Ok(Self::Key(key)),
            CrosstermEvent::Mouse(mouse) => Ok(Self::Mouse(mouse)),
            CrosstermEvent::Paste(text) => Ok(Self::Paste(text)),
            CrosstermEvent::Resize(width, height) => Ok(Self::Resize { width, height }),
            other => Err(other),
        }
    }
}

/// Active propagation phase of an event traveling along `[root, ..., parent, target]`
/// (**RFC-0001 §8.1**).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum EventPhase {
    /// Top-down capture phase visiting strict ancestors from `root` to `parent`.
    Capture,
    /// Target phase visiting the resolved target node itself.
    Target,
    /// Bottom-up bubble phase visiting strict ancestors from `parent` back to `root`.
    Bubble,
}

/// Control decision returned by event handlers indicating whether propagation should continue
/// (**RFC-0001 §8.1**).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum EventPropagation {
    /// Allow the event to continue to subsequent listeners and phases.
    #[default]
    Continue,
    /// Consume the event immediately and halt all remaining listeners and phases.
    Stop,
}

impl EventPropagation {
    /// Returns `true` if this decision halts further propagation.
    #[inline]
    #[must_use]
    pub const fn is_stopped(self) -> bool {
        matches!(self, Self::Stop)
    }

    /// Returns `true` if propagation should continue.
    #[inline]
    #[must_use]
    pub const fn should_continue(self) -> bool {
        matches!(self, Self::Continue)
    }
}

/// Descriptor of an overlay root participating in mouse hit-testing and target resolution
/// (**RFC-0001 §8.1 & §9.2**).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct OverlayLayer {
    /// Root [`NodeId`] of the overlay subtree.
    pub root: NodeId,
    /// Whether this overlay has a blocking backdrop that prevents mouse hit-testing from
    /// falling through to underlying overlays or the main application view.
    pub blocks_backdrop: bool,
}

impl OverlayLayer {
    /// Creates a blocking modal overlay layer (`blocks_backdrop: true`).
    #[inline]
    #[must_use]
    pub const fn modal(root: NodeId) -> Self {
        Self {
            root,
            blocks_backdrop: true,
        }
    }

    /// Creates a non-blocking floating overlay layer (e.g. toast/tooltip) whose misses fall
    /// through to underlying views (`blocks_backdrop: false`).
    #[inline]
    #[must_use]
    pub const fn floating(root: NodeId) -> Self {
        Self {
            root,
            blocks_backdrop: false,
        }
    }
}

/// Metadata passed to registered [`EventListener`] closures during event dispatch.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct EventContext {
    /// Original resolved target [`NodeId`] of the event.
    pub target: NodeId,
    /// Node currently executing this handler during the active phase.
    pub current_node: NodeId,
    /// Current propagation phase (`Capture`, `Target`, or `Bubble`).
    pub phase: EventPhase,
}

type ListenerFn = dyn Fn(&UiEvent, EventContext) -> EventPropagation;

/// Single-threaded (`!Send`) event listener closure attachable to any mounted node
/// (including stateless layout containers such as `Row`, `Column`, `Container`, and `Stack`).
#[derive(Clone)]
pub struct EventListener(Rc<ListenerFn>);

impl EventListener {
    /// Wraps a closure in an [`EventListener`].
    #[inline]
    #[must_use]
    pub fn new(f: impl Fn(&UiEvent, EventContext) -> EventPropagation + 'static) -> Self {
        Self(Rc::new(f))
    }

    /// Invokes the underlying event listener closure.
    #[inline]
    #[must_use]
    pub fn call(&self, event: &UiEvent, ctx: EventContext) -> EventPropagation {
        (self.0)(event, ctx)
    }
}

impl<F> From<F> for EventListener
where
    F: Fn(&UiEvent, EventContext) -> EventPropagation + 'static,
{
    #[inline]
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

impl fmt::Debug for EventListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventListener")
            .field("ptr", &Rc::as_ptr(&self.0))
            .finish()
    }
}

/// Detailed report produced by dispatching a [`UiEvent`] through the 3-phase pipeline.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DispatchResult {
    /// Resolved target [`NodeId`], or `None` if the event had no matching target.
    pub target: Option<NodeId>,
    /// Full ancestor path `[root, ..., parent, target]` traversed by the event.
    pub path: Vec<NodeId>,
    /// Final propagation outcome (`Continue` or `Stop`).
    pub propagation: EventPropagation,
    /// Node that returned [`EventPropagation::Stop`], if propagation was halted early.
    pub stopped_at: Option<NodeId>,
    /// Phase during which propagation was halted, if any.
    pub stopped_phase: Option<EventPhase>,
    /// Nodes that called `ctx.invalidate()` during event handling and need re-rendering.
    pub invalidated_nodes: Vec<NodeId>,
}

impl DispatchResult {
    /// Returns `true` if a handler consumed the event by returning [`EventPropagation::Stop`].
    #[inline]
    #[must_use]
    pub const fn is_stopped(&self) -> bool {
        self.propagation.is_stopped()
    }

    /// Returns `true` if a target node was resolved for this event.
    #[inline]
    #[must_use]
    pub const fn has_target(&self) -> bool {
        self.target.is_some()
    }
}
