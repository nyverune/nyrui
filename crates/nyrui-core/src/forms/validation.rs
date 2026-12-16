//! Validation trigger policies and composable field validators (**RFC-0001 §11.3**).

use crate::props::SharedStr;

/// Policy determining when validation rules execute for a field or form (**RFC-0001 §11.3**).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum ValidationTrigger {
    /// Validate immediately on every value change, as well as on blur and submit.
    OnChange,
    /// Validate when a field loses focus (`blur`), as well as on submit.
    #[default]
    OnBlur,
    /// Validate only when [`FormState::validate`](super::FormState::validate) or
    /// [`FormState::submit`](super::FormState::submit) is explicitly invoked.
    OnSubmit,
}

/// Composable validation rule evaluated against a value of type `V` (**RFC-0001 §11.3**).
///
/// Returns `Ok(())` if `value` satisfies the rule, or `Err(SharedStr)` with a user-facing
/// diagnostic message if invalid.
///
/// Any closure matching `Fn(&V) -> Result<(), SharedStr> + 'static` automatically implements
/// `Validator<V>`.
pub trait Validator<V: ?Sized>: 'static {
    /// Evaluates this rule against `value`.
    fn validate(&self, value: &V) -> Result<(), SharedStr>;
}

impl<V: ?Sized, F> Validator<V> for F
where
    F: Fn(&V) -> Result<(), SharedStr> + 'static,
{
    #[inline]
    fn validate(&self, value: &V) -> Result<(), SharedStr> {
        self(value)
    }
}

/// Returns a [`Validator<String>`] requiring the trimmed string to be non-empty.
#[must_use]
pub fn non_empty(message: impl Into<SharedStr>) -> impl Validator<String> {
    let msg: SharedStr = message.into();
    move |value: &String| {
        if value.trim().is_empty() {
            Err(msg.clone())
        } else {
            Ok(())
        }
    }
}

/// Returns a [`Validator<String>`] requiring the string to have at least `min` Unicode
/// scalar values (`chars().count() >= min`).
#[must_use]
pub fn min_len(min: usize, message: impl Into<SharedStr>) -> impl Validator<String> {
    let msg: SharedStr = message.into();
    move |value: &String| {
        if value.chars().count() < min {
            Err(msg.clone())
        } else {
            Ok(())
        }
    }
}

/// Returns a [`Validator<String>`] requiring the string to have at most `max` Unicode
/// scalar values (`chars().count() <= max`).
#[must_use]
pub fn max_len(max: usize, message: impl Into<SharedStr>) -> impl Validator<String> {
    let msg: SharedStr = message.into();
    move |value: &String| {
        if value.chars().count() > max {
            Err(msg.clone())
        } else {
            Ok(())
        }
    }
}
