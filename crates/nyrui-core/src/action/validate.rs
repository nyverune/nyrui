//! Shared input validation contracts (**RFC-0002 §4.4**).
//!
//! Provides the [`Validate`] trait and [`ValidationErrors`] container used across both
//! interactive TUI forms and headless CLI invocations so domain validation rules live in
//! a single place.

use crate::props::SharedStr;
use std::collections::BTreeMap;
use std::fmt;

/// Domain-level input validation contract shared across TUI forms and CLI commands
/// (**RFC-0002 §4.4**).
///
/// Syntactic parsing (such as missing flags or malformed numbers) is handled at the
/// interface boundary (`clap` in CLI mode, field parsers in TUI mode). Semantic domain
/// invariants are enforced uniformly through [`Validate::validate`], which
/// [`ActionDispatcher::dispatch`](crate::action::ActionDispatcher::dispatch) invokes
/// **before** [`Action::execute`](crate::action::Action::execute).
pub trait Validate {
    /// Validates `self` against domain rules.
    ///
    /// Returns `Ok(())` when all fields are valid, or `Err(ValidationErrors)` containing
    /// field-keyed diagnostic messages.
    fn validate(&self) -> Result<(), ValidationErrors>;
}

/// Unit inputs carry no fields and always pass validation.
impl Validate for () {
    #[inline]
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

/// Structured, field-keyed collection of validation failure messages (**RFC-0002 §4.4**).
///
/// Uses a [`BTreeMap`] keyed by static field names (`&'static str`) so diagnostics are
/// rendered in deterministic alphabetical order in CLI output and map directly to form
/// fields in TUI views.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ValidationErrors {
    /// Mapping from field name to one or more human-readable error messages.
    pub field_errors: BTreeMap<&'static str, Vec<SharedStr>>,
}

impl ValidationErrors {
    /// Creates an empty [`ValidationErrors`] container.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            field_errors: BTreeMap::new(),
        }
    }

    /// Records a validation error `message` for `field`.
    pub fn add(&mut self, field: &'static str, message: impl Into<SharedStr>) {
        self.field_errors
            .entry(field)
            .or_default()
            .push(message.into());
    }

    /// Builder-style helper that records a validation error `message` for `field` and
    /// returns `self`.
    #[must_use]
    pub fn with_error(mut self, field: &'static str, message: impl Into<SharedStr>) -> Self {
        self.add(field, message);
        self
    }

    /// Merges all field errors from `other` into `self`.
    pub fn merge(&mut self, other: Self) {
        for (field, mut messages) in other.field_errors {
            if !messages.is_empty() {
                self.field_errors
                    .entry(field)
                    .or_default()
                    .append(&mut messages);
            }
        }
    }

    /// Returns `true` if no validation error messages have been recorded.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.field_errors.values().all(Vec::is_empty)
    }

    /// Returns the total number of validation error messages across all fields.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.field_errors.values().map(Vec::len).sum()
    }

    /// Returns the recorded error messages for `field`, if any non-empty list exists.
    #[inline]
    #[must_use]
    pub fn field(&self, field: &str) -> Option<&[SharedStr]> {
        self.field_errors
            .get(field)
            .filter(|messages| !messages.is_empty())
            .map(Vec::as_slice)
    }

    /// Converts this container into `Ok(())` when empty, or `Err(self)` when at least one
    /// validation error is present.
    #[inline]
    pub fn into_result(self) -> Result<(), Self> {
        if self.is_empty() { Ok(()) } else { Err(self) }
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("validation failed");
        }

        f.write_str("validation failed: ")?;
        let mut first_field = true;
        for (field, messages) in &self.field_errors {
            if messages.is_empty() {
                continue;
            }
            if !first_field {
                f.write_str("; ")?;
            }
            first_field = false;
            write!(f, "{field}: ")?;
            for (idx, msg) in messages.iter().enumerate() {
                if idx > 0 {
                    f.write_str(", ")?;
                }
                f.write_str(msg.as_str())?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_input_validates_ok() {
        assert_eq!(().validate(), Ok(()));
    }

    #[test]
    fn validation_errors_builder_and_lookup() {
        let errs = ValidationErrors::new()
            .with_error("name", "must not be empty")
            .with_error("name", "must be ASCII")
            .with_error("email", String::from("invalid address"));

        assert!(!errs.is_empty());
        assert_eq!(errs.len(), 3);
        assert_eq!(
            errs.field("name"),
            Some(
                &[
                    SharedStr::from("must not be empty"),
                    SharedStr::from("must be ASCII")
                ][..]
            )
        );
        assert_eq!(
            errs.field("email"),
            Some(&[SharedStr::from("invalid address")][..])
        );
        assert_eq!(errs.field("missing"), None);
    }

    #[test]
    fn validation_errors_into_result_and_empty_entry_handling() {
        let mut errs = ValidationErrors::new();
        assert_eq!(errs.clone().into_result(), Ok(()));

        errs.field_errors.insert("empty_field", Vec::new());
        assert!(errs.is_empty());
        assert_eq!(errs.len(), 0);
        assert_eq!(errs.field("empty_field"), None);
        assert_eq!(errs.clone().into_result(), Ok(()));

        errs.add("host", "required");
        assert!(!errs.is_empty());
        assert_eq!(errs.len(), 1);
        assert!(errs.into_result().is_err());
    }

    #[test]
    fn validation_errors_merge_and_display_order() {
        let mut a = ValidationErrors::new().with_error("z_field", "too long");
        let b = ValidationErrors::new()
            .with_error("a_field", "required")
            .with_error("z_field", "invalid character");
        a.merge(b);

        assert_eq!(a.len(), 3);
        assert_eq!(
            a.to_string(),
            "validation failed: a_field: required; z_field: too long, invalid character"
        );
    }
}
