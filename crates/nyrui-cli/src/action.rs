//! CLI exposure contract for shared domain actions (**RFC-0002 §4.3**).

use crate::output::CliOutput;
use nyrui_core::action::Action;

/// Extension of [`Action`] exposing a domain operation as a headless CLI subcommand
/// (**RFC-0002 §4.3**).
///
/// Requiring `Self::Input: clap::Args` and `Self::Output: CliOutput` guarantees that:
/// - The exact same typed `Input` struct dispatched from interactive TUI views is parsed
///   directly from command-line arguments by `clap`.
/// - Domain validation ([`Validate`](nyrui_core::action::Validate)) remains a single source
///   of truth across both interfaces.
/// - Execution results are rendered through [`CliOutput`] rather than printing directly to
///   `stdout`.
///
/// # Example
///
/// ```rust
/// use clap::Args;
/// use nyrui_cli::{CliAction, CliOutput};
/// use nyrui_core::action::{Action, AppContext, AppError, BoxFuture, Validate, ValidationErrors};
/// use serde::Serialize;
/// use std::io;
///
/// #[derive(Clone, Debug, PartialEq, Args)]
/// struct CreateIdentityInput {
///     /// Unique identity name.
///     #[arg(long)]
///     name: String,
/// }
///
/// impl Validate for CreateIdentityInput {
///     fn validate(&self) -> Result<(), ValidationErrors> {
///         let mut errors = ValidationErrors::new();
///         if self.name.trim().is_empty() {
///             errors.add("name", "must not be empty");
///         }
///         errors.into_result()
///     }
/// }
///
/// #[derive(Debug, Serialize)]
/// struct CreatedIdentity {
///     name: String,
/// }
///
/// impl CliOutput for CreatedIdentity {
///     fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(writer, "CREATED\n{}", self.name)
///     }
///
///     fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(writer, "{}", self.name)
///     }
/// }
///
/// struct CreateIdentity;
///
/// impl Action for CreateIdentity {
///     const ID: &'static str = "identity.create";
///     type Input = CreateIdentityInput;
///     type Output = CreatedIdentity;
///
///     fn execute<'a>(
///         _ctx: &'a AppContext,
///         input: Self::Input,
///     ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
///         Box::pin(async move { Ok(CreatedIdentity { name: input.name }) })
///     }
/// }
///
/// impl CliAction for CreateIdentity {
///     const COMMAND_PATH: &'static [&'static str] = &["identity", "create"];
///     const ABOUT: &'static str = "Create a new SSH identity";
///     const ALIASES: &'static [&'static str] = &["new"];
/// }
/// ```
pub trait CliAction: Action<Input: clap::Args, Output: CliOutput> {
    /// CLI command path (e.g. `&["list"]` or nested `&["identity", "create"]`).
    const COMMAND_PATH: &'static [&'static str];

    /// Short description shown in `--help`.
    const ABOUT: &'static str;

    /// Optional command aliases (e.g. `&["ls"]`).
    const ALIASES: &'static [&'static str] = &[];
}
