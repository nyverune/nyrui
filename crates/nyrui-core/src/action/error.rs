//! Unified application error taxonomy for actions (**RFC-0002 §5.2**).
//!
//! Provides [`AppError`] and [`ErrorKind`] so both interactive TUI components and
//! headless CLI adapters can react deterministically to domain, validation, permission,
//! and external failures.

use crate::action::validate::ValidationErrors;
use crate::props::SharedStr;
use std::error::Error as StdError;
use std::fmt;
use std::process::ExitCode;

/// Categorized failure kinds returned by [`Action`](crate::action::Action) execution
/// and CLI command parsing (**RFC-0002 §5.2**).
///
/// Each variant maps deterministically to a documented process [`ExitCode`] via
/// [`ErrorKind::to_exit_code`]:
/// - [`ErrorKind::Validation`] -> `ExitCode::from(65)` (`EX_DATAERR`)
/// - [`ErrorKind::NotFound`] -> `ExitCode::from(2)`
/// - [`ErrorKind::Conflict`] -> `ExitCode::from(3)`
/// - [`ErrorKind::PermissionDenied`] -> `ExitCode::from(77)` (`EX_NOPERM`)
/// - [`ErrorKind::External`] -> `ExitCode::from(1)`
/// - [`ErrorKind::Usage`] -> `ExitCode::from(64)` (`EX_USAGE`)
#[derive(Debug)]
pub enum ErrorKind {
    /// Semantic input validation failed prior to or during execution.
    Validation(ValidationErrors),
    /// A requested domain resource could not be found.
    NotFound(String),
    /// The operation conflicted with existing state (e.g. duplicate name).
    Conflict(String),
    /// The caller lacks permission to perform the operation.
    PermissionDenied(String),
    /// An external service, I/O backend, or internal subsystem failed.
    External(Box<dyn StdError + Send + Sync>),
    /// Invalid CLI invocation, unknown subcommand, or syntactic argument usage error.
    Usage(String),
}

impl ErrorKind {
    /// Exit code for external or internal service failures (`1`).
    pub const EXIT_CODE_EXTERNAL: u8 = 1;
    /// Exit code for missing domain resources (`2`).
    pub const EXIT_CODE_NOT_FOUND: u8 = 2;
    /// Exit code for state conflicts (`3`).
    pub const EXIT_CODE_CONFLICT: u8 = 3;
    /// Exit code for command-line usage errors (`64`, `EX_USAGE`).
    pub const EXIT_CODE_USAGE: u8 = 64;
    /// Exit code for input validation errors (`65`, `EX_DATAERR`).
    pub const EXIT_CODE_DATAERR: u8 = 65;
    /// Exit code for permission errors (`77`, `EX_NOPERM`).
    pub const EXIT_CODE_NOPERM: u8 = 77;

    /// Returns the raw numeric exit code for this error category (**RFC-0002 §5.2**):
    ///
    /// - [`ErrorKind::Validation`] -> `65` (`EX_DATAERR`)
    /// - [`ErrorKind::NotFound`] -> `2`
    /// - [`ErrorKind::Conflict`] -> `3`
    /// - [`ErrorKind::PermissionDenied`] -> `77` (`EX_NOPERM`)
    /// - [`ErrorKind::External`] -> `1`
    /// - [`ErrorKind::Usage`] -> `64` (`EX_USAGE`)
    #[inline]
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Validation(_) => Self::EXIT_CODE_DATAERR,
            Self::NotFound(_) => Self::EXIT_CODE_NOT_FOUND,
            Self::Conflict(_) => Self::EXIT_CODE_CONFLICT,
            Self::PermissionDenied(_) => Self::EXIT_CODE_NOPERM,
            Self::External(_) => Self::EXIT_CODE_EXTERNAL,
            Self::Usage(_) => Self::EXIT_CODE_USAGE,
        }
    }

    /// Maps this error category to its documented [`ExitCode`] (**RFC-0002 §5.2**).
    #[inline]
    pub fn to_exit_code(&self) -> ExitCode {
        ExitCode::from(self.exit_code())
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(errs) => fmt::Display::fmt(errs, f),
            Self::NotFound(msg) => write!(f, "Resource not found: {msg}"),
            Self::Conflict(msg) => write!(f, "Conflict: {msg}"),
            Self::PermissionDenied(msg) => write!(f, "Permission denied: {msg}"),
            Self::External(err) => write!(f, "External service failure: {err}"),
            Self::Usage(msg) => write!(f, "Usage error: {msg}"),
        }
    }
}

impl StdError for ErrorKind {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Validation(errs) => Some(errs),
            Self::External(err) => Some(err.as_ref()),
            Self::NotFound(_) | Self::Conflict(_) | Self::PermissionDenied(_) | Self::Usage(_) => {
                None
            }
        }
    }
}

impl From<ValidationErrors> for ErrorKind {
    #[inline]
    fn from(errors: ValidationErrors) -> Self {
        Self::Validation(errors)
    }
}

impl From<&ErrorKind> for ExitCode {
    #[inline]
    fn from(kind: &ErrorKind) -> Self {
        kind.to_exit_code()
    }
}

impl From<ErrorKind> for ExitCode {
    #[inline]
    fn from(kind: ErrorKind) -> Self {
        kind.to_exit_code()
    }
}

/// Structured error type returned by [`Action::execute`](crate::action::Action::execute)
/// and [`ActionDispatcher::dispatch`](crate::action::ActionDispatcher::dispatch)
/// (**RFC-0002 §4.2 & §5.2**).
///
/// Wraps a semantic [`ErrorKind`] alongside an optional human-readable context message
/// so both TUI feedback handlers and CLI exit-code mappers can inspect failures uniformly.
#[derive(Debug)]
pub struct AppError {
    kind: ErrorKind,
    context: Option<SharedStr>,
}

impl AppError {
    /// Creates an [`AppError`] wrapping the given [`ErrorKind`].
    #[inline]
    #[must_use]
    pub const fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            context: None,
        }
    }

    /// Creates a validation [`AppError`] from [`ValidationErrors`].
    #[inline]
    #[must_use]
    pub const fn validation(errors: ValidationErrors) -> Self {
        Self::new(ErrorKind::Validation(errors))
    }

    /// Creates a not-found [`AppError`].
    #[inline]
    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound(message.into()))
    }

    /// Creates a conflict [`AppError`].
    #[inline]
    #[must_use]
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Conflict(message.into()))
    }

    /// Creates a permission-denied [`AppError`].
    #[inline]
    #[must_use]
    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::PermissionDenied(message.into()))
    }

    /// Creates an external/internal failure [`AppError`] from any thread-safe error or
    /// string message convertible into `Box<dyn Error + Send + Sync>`.
    #[inline]
    #[must_use]
    pub fn external(err: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self::new(ErrorKind::External(err.into()))
    }

    /// Creates a CLI usage [`AppError`].
    #[inline]
    #[must_use]
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Usage(message.into()))
    }

    /// Attaches a human-readable context message describing what operation was underway.
    #[inline]
    #[must_use]
    pub fn with_context(mut self, context: impl Into<SharedStr>) -> Self {
        self.context = Some(context.into());
        self
    }

    /// Returns a reference to the underlying [`ErrorKind`].
    #[inline]
    #[must_use]
    pub const fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    /// Consumes `self` and returns the underlying [`ErrorKind`].
    #[inline]
    #[must_use]
    pub fn into_kind(self) -> ErrorKind {
        self.kind
    }

    /// Returns the optional contextual message attached to this error.
    #[inline]
    #[must_use]
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    /// Returns the raw numeric CLI exit code for this error (**RFC-0002 §5.2**).
    #[inline]
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        self.kind.exit_code()
    }

    /// Maps this error to its documented [`ExitCode`] (**RFC-0002 §5.2**).
    #[inline]
    pub fn to_exit_code(&self) -> ExitCode {
        self.kind.to_exit_code()
    }

    /// Returns the underlying [`ValidationErrors`] if this is a validation error.
    #[inline]
    #[must_use]
    pub const fn validation_errors(&self) -> Option<&ValidationErrors> {
        match &self.kind {
            ErrorKind::Validation(errs) => Some(errs),
            _ => None,
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.context {
            Some(ctx) => write!(f, "{ctx}: {}", self.kind),
            None => fmt::Display::fmt(&self.kind, f),
        }
    }
}

impl StdError for AppError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.kind.source()
    }
}

impl From<ErrorKind> for AppError {
    #[inline]
    fn from(kind: ErrorKind) -> Self {
        Self::new(kind)
    }
}

impl From<ValidationErrors> for AppError {
    #[inline]
    fn from(errors: ValidationErrors) -> Self {
        Self::validation(errors)
    }
}

impl From<&AppError> for ExitCode {
    #[inline]
    fn from(err: &AppError) -> Self {
        err.to_exit_code()
    }
}

impl From<AppError> for ExitCode {
    #[inline]
    fn from(err: AppError) -> Self {
        err.to_exit_code()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_exit_code_eq(actual: ExitCode, expected: u8) {
        assert_eq!(
            format!("{actual:?}"),
            format!("{:?}", ExitCode::from(expected))
        );
    }

    #[test]
    fn exit_codes_match_rfc_0002_for_every_variant() {
        let cases: [(AppError, u8); 6] = [
            (AppError::validation(ValidationErrors::new()), 65),
            (AppError::not_found("item"), 2),
            (AppError::conflict("duplicate"), 3),
            (AppError::permission_denied("root required"), 77),
            (AppError::external("boom"), 1),
            (AppError::usage("unknown flag --bogus"), 64),
        ];

        // Ensure ExitCode debug formatting distinguishes distinct numeric exit codes.
        assert_ne!(
            format!("{:?}", ExitCode::from(64)),
            format!("{:?}", ExitCode::from(65))
        );

        for (err, expected) in cases {
            assert_eq!(err.exit_code(), expected);
            assert_eq!(err.kind().exit_code(), expected);
            assert_exit_code_eq(err.to_exit_code(), expected);
            assert_exit_code_eq(err.kind().to_exit_code(), expected);
            assert_exit_code_eq(ExitCode::from(&err), expected);
            assert_exit_code_eq(ExitCode::from(err.kind()), expected);
            assert_exit_code_eq(ExitCode::from(err), expected);
        }
    }

    #[test]
    fn display_and_error_source_for_every_variant() {
        let validation =
            AppError::validation(ValidationErrors::new().with_error("name", "required"));
        assert_eq!(validation.to_string(), "validation failed: name: required");
        assert!(validation.source().is_some());
        assert!(validation.kind().source().is_some());

        let not_found = AppError::not_found("identity `work`");
        assert_eq!(not_found.to_string(), "Resource not found: identity `work`");
        assert!(not_found.source().is_none());

        let conflict = AppError::conflict("already exists");
        assert_eq!(conflict.to_string(), "Conflict: already exists");
        assert!(conflict.source().is_none());

        let denied = AppError::permission_denied("insufficient privileges");
        assert_eq!(
            denied.to_string(),
            "Permission denied: insufficient privileges"
        );
        assert!(denied.source().is_none());

        let io_err = std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe closed");
        let external = AppError::external(io_err);
        assert_eq!(
            external.to_string(),
            "External service failure: pipe closed"
        );
        assert!(external.source().is_some());
        assert!(external.kind().source().is_some());

        let usage = AppError::usage("expected subcommand");
        assert_eq!(usage.to_string(), "Usage error: expected subcommand");
        assert!(usage.source().is_none());
    }

    #[test]
    fn error_context_and_source_chain() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
        let app_err = AppError::external(io_err).with_context("loading config");

        assert_eq!(app_err.context(), Some("loading config"));
        assert!(app_err.to_string().contains("loading config"));
        assert!(app_err.to_string().contains("missing file"));
        assert!(app_err.source().is_some());
    }

    #[test]
    fn validation_errors_convert_into_app_error() {
        let errs = ValidationErrors::new().with_error("name", "required");
        let app_err: AppError = errs.clone().into();
        assert_eq!(app_err.exit_code(), 65);
        assert_exit_code_eq(app_err.to_exit_code(), 65);
        assert_eq!(app_err.validation_errors(), Some(&errs));
        assert!(app_err.source().is_some());
    }
}
