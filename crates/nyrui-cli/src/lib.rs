//! # Nyrui CLI
//!
//! Headless CLI adapter contracts and dynamic [`clap::Command`] tree assembly for the
//! Nyrui dual-interface architecture (**RFC-0002 §4.3 & §5.1**).
//!
//! Core components:
//! - [`CliAction`]: Extends [`Action`](nyrui_core::action::Action) with static command
//!   paths (`COMMAND_PATH`), `--help` descriptions (`ABOUT`), optional `ALIASES`, and
//!   typed `clap::Args` / [`CliOutput`] bounds.
//! - [`CliOutput`] & [`OutputFormat`]: Structured `table`, `plain`, and `json` output
//!   rendering contracts.
//! - [`CliRegistry`]: Dynamically assembles nested [`clap::Command`] trees from registered
//!   [`CliAction`]s while automatically attaching global `--format <table|plain|json>` and
//!   `--quiet` options ([`GlobalOptions`]).
//! - [`ResolvedMatch`]: Resolves nested [`clap::ArgMatches`] down to the matched leaf
//!   [`RegisteredAction`] for strongly typed [`clap::FromArgMatches`] extraction.

pub mod action;
pub mod output;
pub mod registry;

pub use action::CliAction;
pub use output::{CliOutput, OutputFormat};
pub use registry::{CliRegistry, GlobalOptions, RegisteredAction, RegistryError, ResolvedMatch};
