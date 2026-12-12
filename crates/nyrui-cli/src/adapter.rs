//! Headless CLI execution adapter and deterministic error/exit-code mapping
//! (**RFC-0002 §4.1, §5.2 & §6.2**).
//!
//! [`CliAdapter`] parses command-line arguments against a [`CliRegistry`]-built
//! [`clap::Command`], dispatches matched [`CliAction`](crate::CliAction)s through
//! [`ActionDispatcher`](nyrui_core::action::ActionDispatcher), formats structured outputs
//! through [`OutputFormatter`], and maps [`AppError`] and `clap` errors to their documented
//! process exit codes without touching terminal raw mode or the UI component arena.

use crate::output::OutputFormatter;
use crate::registry::CliRegistry;
use nyrui_core::action::{AppContext, AppError, ErrorKind};
use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::process::ExitCode;

/// Outcome produced by [`CliAdapter`] when evaluating command-line arguments
/// (**RFC-0002 §4.1 & §6.2**).
#[derive(Debug)]
pub enum CliOutcome {
    /// No CLI subcommand, `--help`, or `--version` flag was matched; caller should boot
    /// interactive TUI mode using the parsed root [`clap::ArgMatches`].
    FallbackToTui(clap::ArgMatches),
    /// The CLI adapter handled the invocation and produced a deterministic process exit code.
    Exited(u8),
}

impl CliOutcome {
    /// Returns `true` if the invocation should fall through into interactive TUI mode.
    #[inline]
    #[must_use]
    pub const fn is_tui_fallback(&self) -> bool {
        matches!(self, Self::FallbackToTui(_))
    }

    /// Returns the raw numeric exit code if the CLI adapter handled the invocation.
    #[inline]
    #[must_use]
    pub const fn raw_exit_code(&self) -> Option<u8> {
        match self {
            Self::FallbackToTui(_) => None,
            Self::Exited(code) => Some(*code),
        }
    }

    /// Converts an [`Exited`](Self::Exited) outcome into a [`std::process::ExitCode`].
    #[inline]
    #[must_use]
    pub fn exit_code(&self) -> Option<ExitCode> {
        self.raw_exit_code().map(ExitCode::from)
    }
}

/// Stateless headless CLI adapter executing registered [`CliAction`](crate::CliAction)s
/// against an [`AppContext`] (**RFC-0002 §4.1, §5.2 & §6.2**).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct CliAdapter;

impl CliAdapter {
    /// Evaluates `args` against `command` and `registry`, writing formatted output to
    /// `stdout` and diagnostics to `stderr`.
    ///
    /// Guarantees **strict headless isolation** (**RFC-0002 §3.1**): never initializes
    /// `crossterm` raw mode, alternate screen, or the `nyrui-core` component arena.
    ///
    /// # Exit Code Mapping (**RFC-0002 §5.2**)
    ///
    /// - Success, `--help`, `--version` -> `0`
    /// - [`ErrorKind::External`] -> `1`
    /// - [`ErrorKind::NotFound`] -> `2`
    /// - [`ErrorKind::Conflict`] -> `3`
    /// - `clap` usage errors / [`ErrorKind::Usage`] -> `64` (`EX_USAGE`)
    /// - [`ErrorKind::Validation`] -> `65` (`EX_DATAERR`)
    /// - [`ErrorKind::PermissionDenied`] -> `77` (`EX_NOPERM`)
    pub async fn run_with_io<I, T>(
        registry: &CliRegistry,
        command: clap::Command,
        ctx: &AppContext,
        args: I,
        is_terminal: bool,
        stdout: &mut dyn io::Write,
        stderr: &mut dyn io::Write,
    ) -> CliOutcome
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let matches = match command.try_get_matches_from(args) {
            Ok(matches) => matches,
            Err(err) => return handle_clap_error(&err, is_terminal, stdout, stderr),
        };

        let resolved = match registry.resolve_matches(&matches) {
            Ok(Some(resolved)) => resolved,
            Ok(None) => return CliOutcome::FallbackToTui(matches),
            Err(err) => return handle_clap_error(&err, is_terminal, stdout, stderr),
        };

        let formatter = OutputFormatter::from_global(resolved.global(), is_terminal);
        match resolved.execute(ctx).await {
            Ok(output) => {
                if let Err(io_err) = output.write_with(formatter, stdout) {
                    let app_err = AppError::external(io_err).with_context("writing CLI output");
                    let _ = write_app_error(&app_err, stderr);
                    return CliOutcome::Exited(app_err.exit_code());
                }
                CliOutcome::Exited(0)
            }
            Err(app_err) => {
                let _ = write_app_error(&app_err, stderr);
                CliOutcome::Exited(app_err.exit_code())
            }
        }
    }

    /// Evaluates `args` using the process's real `stdout` / `stderr` and automatic TTY
    /// detection ([`std::io::stdout().is_terminal()`](std::io::IsTerminal::is_terminal)).
    pub async fn run_stdio<I, T>(
        registry: &CliRegistry,
        command: clap::Command,
        ctx: &AppContext,
        args: I,
    ) -> CliOutcome
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let is_terminal = io::stdout().is_terminal();
        let mut stdout = io::stdout();
        let mut stderr = io::stderr();
        Self::run_with_io(
            registry,
            command,
            ctx,
            args,
            is_terminal,
            &mut stdout,
            &mut stderr,
        )
        .await
    }
}

/// Formats an [`AppError`] to `stderr` following **RFC-0002 §4.4 & §5.2**.
///
/// - [`ErrorKind::Validation`] emits structured, alphabetically ordered field diagnostics.
/// - [`ErrorKind::External`] emits the error message followed by any deeper `source()` chain.
/// - All other variants emit a concise single-line `Error: ...` diagnostic.
pub fn write_app_error(err: &AppError, writer: &mut dyn io::Write) -> io::Result<()> {
    match err.kind() {
        ErrorKind::Validation(validation) => {
            if let Some(ctx) = err.context() {
                writeln!(writer, "Error ({ctx}): validation failed")?;
            } else {
                writeln!(writer, "Error: validation failed")?;
            }
            for (field, messages) in &validation.field_errors {
                if messages.is_empty() {
                    continue;
                }
                write!(writer, "  {field}: ")?;
                for (idx, msg) in messages.iter().enumerate() {
                    if idx > 0 {
                        writer.write_all(b", ")?;
                    }
                    writer.write_all(msg.as_str().as_bytes())?;
                }
                writeln!(writer)?;
            }
            Ok(())
        }
        ErrorKind::External(inner) => {
            writeln!(writer, "Error: {err}")?;
            let mut cause = inner.source();
            while let Some(source) = cause {
                writeln!(writer, "  caused by: {source}")?;
                cause = source.source();
            }
            Ok(())
        }
        ErrorKind::NotFound(_)
        | ErrorKind::Conflict(_)
        | ErrorKind::PermissionDenied(_)
        | ErrorKind::Usage(_) => {
            writeln!(writer, "Error: {err}")
        }
    }
}

fn handle_clap_error(
    err: &clap::Error,
    is_terminal: bool,
    stdout: &mut dyn io::Write,
    stderr: &mut dyn io::Write,
) -> CliOutcome {
    let rendered = if is_terminal {
        err.render().ansi().to_string()
    } else {
        err.render().to_string()
    };

    match err.kind() {
        clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
            let _ = writer_write_str(stdout, &rendered);
            CliOutcome::Exited(0)
        }
        _ => {
            let _ = writer_write_str(stderr, &rendered);
            CliOutcome::Exited(ErrorKind::EXIT_CODE_USAGE)
        }
    }
}

fn writer_write_str(writer: &mut dyn io::Write, text: &str) -> io::Result<()> {
    writer.write_all(text.as_bytes())?;
    writer.flush()
}
