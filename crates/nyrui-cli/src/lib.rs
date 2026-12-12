//! # Nyrui CLI
//!
//! Headless CLI adapter, structured output formatters, dynamic [`clap::Command`] tree
//! assembly, and dual-mode [`Application`] router for the Nyrui architecture
//! (**RFC-0002 §4.3, §5.1, §5.2 & §6**).
//!
//! Core components:
//! - [`CliAction`]: Extends [`Action`](nyrui_core::action::Action) with static command
//!   paths (`COMMAND_PATH`), `--help` descriptions (`ABOUT`), optional `ALIASES`, and
//!   typed `clap::Args` / [`CliOutput`] bounds.
//! - [`CliOutput`], [`OutputFormat`], [`OutputFormatter`], & [`AnsiStripWriter`]:
//!   Structured `table`, `plain`, and `json` output rendering with automatic `stdout` TTY
//!   detection and ANSI stripping for non-interactive pipes.
//! - [`CliRegistry`]: Dynamically assembles nested [`clap::Command`] trees from registered
//!   [`CliAction`]s while automatically attaching global `--format <table|plain|json>` and
//!   `--quiet` options ([`GlobalOptions`]).
//! - [`CliAdapter`] & [`CliOutcome`]: Executes matched CLI commands headlessly and maps
//!   [`AppError`](nyrui_core::action::AppError) and `clap` errors to deterministic exit
//!   codes (**RFC-0002 §5.2**).
//! - [`Application`] & [`TuiLaunchContext`]: Dual-interface bootstrap inspecting
//!   `std::env::args_os()` to route between headless CLI execution and interactive TUI mode
//!   (**RFC-0002 §6.1 & §6.2**).

pub mod action;
pub mod adapter;
pub mod app;
pub mod output;
pub mod registry;

pub use action::CliAction;
pub use adapter::{CliAdapter, CliOutcome, write_app_error};
pub use app::{Application, TuiLaunchContext};
pub use output::{AnsiStripWriter, CliOutput, OutputFormat, OutputFormatter};
pub use registry::{CliRegistry, GlobalOptions, RegisteredAction, RegistryError, ResolvedMatch};
