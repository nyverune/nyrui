//! Typed enum-based view router, navigation guards, focus restoration, and `keep_alive`
//! subtree retention (**RFC-0001 §11.4**).
//!
//! - [`Routable`]: Trait implemented by typed route enums mapping variants to root
//!   [`UiNode`](crate::node::UiNode) views and declaring optional `keep_alive` retention.
//! - [`Router`]: Manages a typed history stack (`push`, `replace`, `back`, `forward`),
//!   [`BeforeLeave`] navigation guards, per-route focus restoration, and arena lifecycle
//!   synchronization (unmounting inactive routes by default, or suspending rendering and
//!   event dispatch for `keep_alive` routes).
//! - [`BeforeLeave`], [`GuardId`], [`NavigationContext`], [`NavigationDecision`],
//!   [`NavigationKind`], & [`NavigationOutcome`]: Guard contracts capable of cancelling
//!   navigation (e.g. when a form has unsaved dirty fields).
//! - [`HistoryEntry`]: History stack slot pairing a route value with its saved focus target.

pub mod engine;
pub mod guard;
pub mod routable;

pub use engine::{HistoryEntry, Router};
pub use guard::{
    BeforeLeave, GuardId, NavigationContext, NavigationDecision, NavigationKind, NavigationOutcome,
};
pub use routable::Routable;
