//! # Nyrui
//!
//! Public facade crate for the **Nyrui** declarative TUI and dual-interface (TUI + CLI)
//! application framework (**RFC-0001 §12** & **RFC-0002 §7**).
//!
//! Application developers can depend solely on `nyrui` and import the ergonomic [`prelude`]
//! for single-line access to core runtime primitives, declarative macros, TUI widgets, and
//! headless CLI contracts.
//!
//! ## Feature Flags
//!
//! - `tui` *(enabled by default)*: Enables `nyrui_widgets` (`widgets`), `ratatui`, and
//!   `crossterm`.
//! - `cli` *(enabled by default)*: Enables `nyrui_cli` (`cli`) and `clap`.
//!
//! For CLI-only binaries without widget dependencies:
//!
//! ```toml
//! [dependencies]
//! nyrui = { version = "0.1", default-features = false, features = ["cli"] }
//! ```
//!
//! For TUI-only binaries without `clap` or headless CLI support:
//!
//! ```toml
//! [dependencies]
//! nyrui = { version = "0.1", default-features = false, features = ["tui"] }
//! ```
//!
//! ## Quick Start
//!
//! ```rust
//! use nyrui::prelude::*;
//!
//! #[component]
//! fn Greeting(name: SharedStr) -> UiNode {
//!     ui! {
//!         Column(spacing: 1) {
//!             TextNode(format!("Hello, {name}!"))
//!         }
//!     }
//! }
//!
//! let mut runtime = Runtime::new();
//! let root = runtime.mount_root(Greeting::builder().name("Nyrui").into_descriptor());
//! assert!(runtime.arena.contains(root));
//! ```

pub mod prelude;

pub use nyrui_core;
pub use nyrui_core as core;
pub use nyrui_macros;
pub use nyrui_macros as macros;

#[cfg(feature = "tui")]
pub use crossterm;
#[cfg(feature = "tui")]
pub use nyrui_widgets;
#[cfg(feature = "tui")]
pub use nyrui_widgets as widgets;
#[cfg(feature = "tui")]
pub use ratatui;

#[cfg(feature = "cli")]
pub use clap;
#[cfg(feature = "cli")]
pub use nyrui_cli;
#[cfg(feature = "cli")]
pub use nyrui_cli as cli;

pub use nyrui_macros::{Props, Validate, action, component, ui};
