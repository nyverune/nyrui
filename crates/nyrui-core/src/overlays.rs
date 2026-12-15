//! Overlay tree management, modal z-stacking, backdrop blocking, and focus trapping.
//!
//! Implements the overlay subsystem specified in **RFC-0001 §9.2**:
//! - [`OverlayId`]: Monotonic, non-zero identifier uniquely referencing an active overlay.
//! - [`ModalConfig`]: Declarative configuration controlling focus trapping (`trap_focus`),
//!   Escape dismissal (`close_on_escape`), mouse hit-test backdrop blocking (`backdrop`),
//!   optional backdrop-click dismissal, background clearing (`clear_background`), and
//!   viewport sizing/alignment.
//! - [`OverlayHandle`]: Cheaply cloneable handle returned by
//!   [`ComponentContext::overlays`](crate::component::ComponentContext::overlays) and
//!   [`RenderContext::overlays`](crate::component::RenderContext::overlays) exposing
//!   `open_modal(config, node) -> OverlayId` and `close(id)`.
//! - [`OverlayManager`]: Coordinates overlay lifecycle reconciliation, stacking order,
//!   layout geometry resolution, [`FocusManager`](crate::focus::FocusManager) stack
//!   trapping/restoration, and [`OverlayLayer`](crate::events::OverlayLayer) generation for
//!   mouse hit-testing and Phase 5 rendering with [`ratatui::widgets::Clear`].
//! - [`OverlayEntry`] & [`OverlayReconcileResult`]: Inspection metadata and reconciliation
//!   summaries for active overlays.

pub mod config;
pub mod handle;
pub mod manager;

pub use config::{ModalConfig, OverlayId};
pub use handle::OverlayHandle;
pub use manager::{OverlayEntry, OverlayManager, OverlayReconcileResult};
