//! Navigation guard contracts (`BeforeLeave`), transition metadata, and outcomes
//! (**RFC-0001 §11.4**).

use crate::props::SharedStr;

use std::fmt;
use std::num::NonZeroU64;

/// Unique monotonic identifier referencing a registered [`BeforeLeave`] guard on a
/// [`super::Router`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct GuardId(NonZeroU64);

impl GuardId {
    /// Creates a [`GuardId`] from a non-zero raw integer identifier.
    #[inline]
    #[must_use]
    pub const fn new(raw: NonZeroU64) -> Self {
        Self(raw)
    }

    /// Returns the underlying non-zero `u64` identifier.
    #[inline]
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for GuardId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GuardId({})", self.0)
    }
}

/// Operation that triggered a route navigation attempt.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum NavigationKind {
    /// Pushing a new route onto the history stack (truncating any forward history).
    Push,
    /// Replacing the current history entry in place.
    Replace,
    /// Navigating one entry backward in the history stack.
    Back,
    /// Navigating one entry forward in the history stack.
    Forward,
}

/// Read-only transition metadata passed to [`BeforeLeave::before_leave`] (**RFC-0001 §11.4**).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct NavigationContext<'a, R> {
    /// Currently active route being left.
    pub from: &'a R,
    /// Destination route requested by the navigation.
    pub to: &'a R,
    /// Navigation operation (`Push`, `Replace`, `Back`, or `Forward`).
    pub kind: NavigationKind,
}

/// Decision returned by a [`BeforeLeave`] navigation guard (**RFC-0001 §11.4**).
#[derive(Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum NavigationDecision {
    /// Allow the navigation transition to proceed.
    #[default]
    Allow,
    /// Cancel the navigation, leaving the current route active and history intact.
    Cancel,
    /// Cancel the navigation with an optional user-facing or diagnostic reason
    /// (for example, `"Form has unsaved changes"`).
    CancelWithReason(SharedStr),
}

impl NavigationDecision {
    /// Creates a [`NavigationDecision::CancelWithReason`] with the given message.
    #[inline]
    #[must_use]
    pub fn cancel_with(reason: impl Into<SharedStr>) -> Self {
        Self::CancelWithReason(reason.into())
    }

    /// Returns `true` if navigation is permitted.
    #[inline]
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Returns `true` if navigation is cancelled.
    #[inline]
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        !self.is_allowed()
    }

    /// Returns the cancellation reason, if [`NavigationDecision::CancelWithReason`] was used.
    #[inline]
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::CancelWithReason(reason) => Some(reason.as_str()),
            Self::Allow | Self::Cancel => None,
        }
    }
}

impl From<bool> for NavigationDecision {
    #[inline]
    fn from(allow: bool) -> Self {
        if allow { Self::Allow } else { Self::Cancel }
    }
}

/// Guard hook evaluated before leaving the currently active route (**RFC-0001 §11.4**).
///
/// Returning [`NavigationDecision::Cancel`] or [`NavigationDecision::CancelWithReason`]
/// prevents the router from mutating history or unmounting/suspending the active view
/// (for example, when a form has unsaved dirty state).
///
/// Any closure matching `Fn(&NavigationContext<'_, R>) -> NavigationDecision + 'static`
/// automatically implements `BeforeLeave<R>`.
pub trait BeforeLeave<R>: 'static {
    /// Evaluates whether navigation described by `ctx` should proceed or be cancelled.
    fn before_leave(&self, ctx: &NavigationContext<'_, R>) -> NavigationDecision;
}

impl<R, F> BeforeLeave<R> for F
where
    F: Fn(&NavigationContext<'_, R>) -> NavigationDecision + 'static,
{
    #[inline]
    fn before_leave(&self, ctx: &NavigationContext<'_, R>) -> NavigationDecision {
        self(ctx)
    }
}

/// Outcome returned by [`super::Router`] navigation methods (`push`, `replace`, `back`,
/// `forward`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NavigationOutcome {
    /// Navigation succeeded and the active route changed.
    Navigated {
        /// `true` if the destination route is cached in `keep_alive` and will resume its
        /// retained subtree rather than mounting fresh.
        resumed_from_keep_alive: bool,
    },
    /// Navigation had no effect (already at the target route, or at the boundary of the
    /// history stack for `back()` / `forward()`).
    Unchanged,
    /// Navigation was aborted by a [`BeforeLeave`] guard.
    Cancelled {
        /// Identifier of the guard that cancelled the transition.
        guard_id: GuardId,
        /// Optional reason reported by the cancelling guard.
        reason: Option<SharedStr>,
    },
}

impl NavigationOutcome {
    /// Returns `true` if the active route changed.
    #[inline]
    #[must_use]
    pub const fn is_navigated(&self) -> bool {
        matches!(self, Self::Navigated { .. })
    }

    /// Returns `true` if navigation was a no-op.
    #[inline]
    #[must_use]
    pub const fn is_unchanged(&self) -> bool {
        matches!(self, Self::Unchanged)
    }

    /// Returns `true` if a [`BeforeLeave`] guard cancelled navigation.
    #[inline]
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled { .. })
    }

    /// Returns the cancellation reason if cancelled with a reason.
    #[inline]
    #[must_use]
    pub fn cancel_reason(&self) -> Option<&str> {
        match self {
            Self::Cancelled { reason, .. } => reason.as_deref(),
            Self::Navigated { .. } | Self::Unchanged => None,
        }
    }
}
