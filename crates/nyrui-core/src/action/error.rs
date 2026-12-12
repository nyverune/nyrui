//! Unified application error taxonomy for actions (**RFC-0002 §5.2**).
//!
//! Provides [`AppError`] and [`ErrorKind`] so both interactive TUI components and
//! headless CLI adapters can react deterministically to domain, validation, permission,
//! and external failures.

use crate::action::validate::ValidationErrors;
use crate::props::SharedStr;
use std::error::Error as StdError;
use std::fmt;

/// Categorized failure kinds returned by [`Action`](crate::action::Action) execution
/// (**RFC-0002 §5.2**).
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
}

impl ErrorKind {
    /// Maps this error category to its documented deterministic CLI exit code
    /// (**RFC-0002 §5.2**):
    ///
    /// - [`ErrorKind::Validation`] -> `65` (`EX_DATAERR`)
    /// - [`ErrorKind::NotFound`] -> `2`
    /// - [`ErrorKind::Conflict`] -> `3`
    /// - [`ErrorKind::PermissionDenied`] -> `77` (`EX_NOPERM`)
    /// - [`ErrorKind::External`] -> `1`
    #[inline]
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Validation(_) => 65,
            Self::NotFound(_) => 2,
            Self::Conflict(_) => 3,
            Self::PermissionDenied(_) => 77,
            Self::External(_) => 1,
        }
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
        }
    }
}

impl StdError for ErrorKind {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Validation(errs) => Some(errs),
            Self::External(err) => Some(err.as_ref()),
            Self::NotFound(_) | Self::Conflict(_) | Self::PermissionDenied(_) => None,
        }
    }
}

impl From<ValidationErrors> for ErrorKind {
    #[inline]
    fn from(errors: ValidationErrors) -> Self {
        Self::Validation(errors)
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

    /// Returns the deterministic CLI exit code for this error (**RFC-0002 §5.2**).
    #[inline]
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        self.kind.exit_code()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_match_rfc_0002() {
        assert_eq!(
            AppError::validation(ValidationErrors::new()).exit_code(),
            65
        );
        assert_eq!(AppError::not_found("item").exit_code(), 2);
        assert_eq!(AppError::conflict("duplicate").exit_code(), 3);
        assert_eq!(AppError::permission_denied("root required").exit_code(), 77);
        assert_eq!(AppError::external("boom").exit_code(), 1);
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
        assert_eq!(app_err.validation_errors(), Some(&errs));
        assert!(app_err.source().is_some());
    }
}
