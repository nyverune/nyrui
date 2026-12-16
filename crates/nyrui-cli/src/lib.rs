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
//!
//! ## Example
//!
//! ```rust
//! use nyrui_cli::{CliAction, CliAdapter, CliOutput, CliRegistry};
//! use nyrui_core::action::{Action, AppContext, AppError, BoxFuture, Validate, ValidationErrors};
//! use serde::Serialize;
//! use std::io;
//!
//! #[derive(Clone, Debug, Default, clap::Args)]
//! struct PingInput {
//!     #[arg(long, default_value = "world")]
//!     target: String,
//! }
//!
//! impl Validate for PingInput {
//!     fn validate(&self) -> Result<(), ValidationErrors> {
//!         Ok(())
//!     }
//! }
//!
//! #[derive(Serialize)]
//! struct PingOutput(String);
//!
//! impl CliOutput for PingOutput {
//!     fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
//!         writeln!(writer, "{}", self.0)
//!     }
//!     fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
//!         writeln!(writer, "{}", self.0)
//!     }
//! }
//!
//! struct PingAction;
//!
//! impl Action for PingAction {
//!     const ID: &'static str = "demo.ping";
//!     type Input = PingInput;
//!     type Output = PingOutput;
//!
//!     fn execute<'a>(
//!         _ctx: &'a AppContext,
//!         input: Self::Input,
//!     ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
//!         Box::pin(async move { Ok(PingOutput(format!("pong:{}", input.target))) })
//!     }
//! }
//!
//! impl CliAction for PingAction {
//!     const COMMAND_PATH: &'static [&'static str] = &["ping"];
//!     const ABOUT: &'static str = "Respond with a greeting";
//! }
//!
//! let mut registry = CliRegistry::new();
//! registry.register::<PingAction>().expect("register ping");
//! let cmd = registry.build_command("demo");
//! let ctx = AppContext::new();
//! let mut stdout = Vec::new();
//! let mut stderr = Vec::new();
//!
//! let rt = tokio::runtime::Builder::new_current_thread()
//!     .build()
//!     .expect("tokio runtime");
//! let outcome = rt.block_on(CliAdapter::run_with_io(
//!     &registry,
//!     cmd,
//!     &ctx,
//!     ["demo", "--format", "plain", "ping", "--target", "nyrui"],
//!     false,
//!     &mut stdout,
//!     &mut stderr,
//! ));
//! assert_eq!(outcome.raw_exit_code(), Some(0));
//! assert_eq!(String::from_utf8_lossy(&stdout).trim(), "pong:nyrui");
//! ```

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
