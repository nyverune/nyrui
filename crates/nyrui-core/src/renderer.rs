//! Phase 5 Terminal Draw Pass and RAII terminal lifecycle management.
//!
//! This module implements the Ratatui rendering pass specified in **RFC-0001 §4.2 and §10.2**:
//! - [`RatatuiRenderer`]: Walks the active component tree in pre-order and renders primitive
//!   nodes into [`ratatui::Frame`] using each node's cached [`InstanceNode::rect`](crate::runtime::InstanceNode::rect).
//! - [`DrawResult`]: Summary statistics returned by every draw pass.
//! - [`NativeWidget`]: Direct Ratatui escape hatch embedding any [`ratatui::widgets::Widget`] in a [`UiNode`](crate::node::UiNode) tree.
//! - [`CanvasDraw`]: Direct Ratatui escape hatch executing a synchronous `Fn(&mut ratatui::Frame<'_>, Rect)` closure during Phase 5.
//! - [`TerminalGuard`]: RAII guard managing raw mode, alternate screen, cursor visibility, and a
//!   process-global panic hook for interactive [`CrosstermBackend`](ratatui::backend::CrosstermBackend) sessions.
//! - [`TerminalGuardConfig`]: Configuration controlling which terminal modes [`TerminalGuard`] manages.
//! - [`buffer_to_string`]: Deterministic formatter converting a [`ratatui::buffer::Buffer`] into a
//!   line-by-line string snapshot for headless [`TestBackend`](ratatui::backend::TestBackend) testing.

pub mod draw;
pub mod native;
pub mod terminal;

pub use draw::{DrawResult, RatatuiRenderer, buffer_to_string};
pub use native::{
    CanvasDraw, CanvasDrawComponent, CanvasDrawFn, CanvasDrawProps, NativeWidget,
    NativeWidgetComponent, NativeWidgetProps, NativeWidgetRefComponent,
};
pub use terminal::{
    TerminalGuard, TerminalGuardConfig, install_panic_hook, is_panic_hook_installed,
};
