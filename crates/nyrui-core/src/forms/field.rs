//! Per-field reactive-friendly state container (`FieldState<V>`) (**RFC-0001 §11.3**).

use super::validation::{ValidationTrigger, Validator};
use crate::props::SharedStr;

use std::fmt;

/// Typed state container for a single form field (**RFC-0001 §11.3**).
///
/// Tracks `value`, `initial_value`, `touched`, `dirty`, and `errors: Vec<SharedStr>`,
/// along with optional composable [`Validator<V>`] rules evaluated according to
/// [`ValidationTrigger`] (`OnChange`, `OnBlur`, or `OnSubmit`).
///
/// # Example
///
/// ```rust
/// use nyrui_core::forms::{FieldState, ValidationTrigger, non_empty};
///
/// let mut field = FieldState::new(String::new())
///     .with_trigger(ValidationTrigger::OnBlur)
///     .with_validator(non_empty("Name is required"));
///
/// assert!(!field.dirty);
/// assert!(!field.touched);
/// assert!(field.is_valid());
///
/// field.set_value("   ".to_string());
/// assert!(field.dirty);
/// assert!(!field.touched);
/// // Trigger is OnBlur, so errors remain empty until blur()
/// assert!(field.errors.is_empty());
///
/// field.blur();
/// assert!(field.touched);
/// assert_eq!(field.first_error(), Some("Name is required"));
///
/// field.reset();
/// assert!(!field.dirty);
/// assert!(!field.touched);
/// assert!(field.errors.is_empty());
/// ```
pub struct FieldState<V> {
    /// Current field value.
    pub value: V,
    /// Original baseline value used to compute `dirty` and restore on [`FieldState::reset`].
    pub initial_value: V,
    /// Whether the user has interacted with or blurred this field.
    pub touched: bool,
    /// Whether `value` differs from `initial_value`.
    pub dirty: bool,
    /// Active validation error messages for this field.
    pub errors: Vec<SharedStr>,
    trigger: ValidationTrigger,
    validators: Vec<Box<dyn Validator<V>>>,
}

impl<V: Clone> FieldState<V> {
    /// Creates a new clean, untouched [`FieldState`] initialized with `initial_value`
    /// and default [`ValidationTrigger::OnBlur`].
    #[inline]
    #[must_use]
    pub fn new(initial_value: V) -> Self {
        Self {
            value: initial_value.clone(),
            initial_value,
            touched: false,
            dirty: false,
            errors: Vec::new(),
            trigger: ValidationTrigger::OnBlur,
            validators: Vec::new(),
        }
    }

    /// Resets the field back to `initial_value`, clearing `touched`, `dirty`, and `errors`.
    pub fn reset(&mut self) {
        self.value = self.initial_value.clone();
        self.touched = false;
        self.dirty = false;
        self.errors.clear();
    }

    /// Replaces `initial_value` with `new_initial`, resets `value` to it, and clears
    /// `touched`, `dirty`, and `errors`.
    pub fn reset_to(&mut self, new_initial: V) {
        self.initial_value = new_initial.clone();
        self.value = new_initial;
        self.touched = false;
        self.dirty = false;
        self.errors.clear();
    }

    /// Commits the current `value` as the new `initial_value`, clearing `dirty` while keeping
    /// the current value intact (e.g. after a successful save).
    pub fn commit_initial(&mut self) {
        self.initial_value = self.value.clone();
        self.dirty = false;
    }
}

impl<V: 'static> FieldState<V> {
    /// Configures the [`ValidationTrigger`] policy for this field.
    #[inline]
    #[must_use]
    pub const fn with_trigger(mut self, trigger: ValidationTrigger) -> Self {
        self.trigger = trigger;
        self
    }

    /// Updates the [`ValidationTrigger`] policy for this field.
    #[inline]
    pub fn set_trigger(&mut self, trigger: ValidationTrigger) {
        self.trigger = trigger;
    }

    /// Returns the active [`ValidationTrigger`] policy.
    #[inline]
    #[must_use]
    pub const fn trigger(&self) -> ValidationTrigger {
        self.trigger
    }

    /// Attaches a [`Validator<V>`] rule to this field using builder syntax.
    #[must_use]
    pub fn with_validator(mut self, validator: impl Validator<V>) -> Self {
        self.validators.push(Box::new(validator));
        self
    }

    /// Attaches a closure validation rule with automatic parameter type inference.
    #[must_use]
    pub fn with_rule<F>(mut self, rule: F) -> Self
    where
        F: Fn(&V) -> Result<(), SharedStr> + 'static,
    {
        self.validators.push(Box::new(rule));
        self
    }

    /// Appends a [`Validator<V>`] rule to this field.
    pub fn add_validator(&mut self, validator: impl Validator<V>) {
        self.validators.push(Box::new(validator));
    }

    /// Appends a closure validation rule with automatic parameter type inference.
    pub fn add_rule<F>(&mut self, rule: F)
    where
        F: Fn(&V) -> Result<(), SharedStr> + 'static,
    {
        self.validators.push(Box::new(rule));
    }

    /// Returns a reference to the current value.
    #[inline]
    #[must_use]
    pub const fn value(&self) -> &V {
        &self.value
    }

    /// Returns a reference to the initial baseline value.
    #[inline]
    #[must_use]
    pub const fn initial_value(&self) -> &V {
        &self.initial_value
    }

    /// Returns `true` if this field has been touched/blurred.
    #[inline]
    #[must_use]
    pub const fn is_touched(&self) -> bool {
        self.touched
    }

    /// Returns `true` if `value` differs from `initial_value`.
    #[inline]
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Returns all active validation error messages for this field.
    #[inline]
    #[must_use]
    pub fn errors(&self) -> &[SharedStr] {
        &self.errors
    }

    /// Returns the first validation error message, if any.
    #[inline]
    #[must_use]
    pub fn first_error(&self) -> Option<&str> {
        self.errors.first().map(SharedStr::as_str)
    }

    /// Returns `true` if this field currently has no validation errors.
    #[inline]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns `true` if this field currently has at least one validation error.
    #[inline]
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// Marks this field as touched without forcing validation.
    #[inline]
    pub fn touch(&mut self) {
        self.touched = true;
    }

    /// Marks this field as touched (`touched = true`) and executes attached validators if
    /// `trigger` is [`ValidationTrigger::OnBlur`] or [`ValidationTrigger::OnChange`].
    ///
    /// Returns `true` if the field currently has no errors.
    pub fn blur(&mut self) -> bool {
        self.touched = true;
        if matches!(
            self.trigger,
            ValidationTrigger::OnBlur | ValidationTrigger::OnChange
        ) {
            self.validate()
        } else {
            self.is_valid()
        }
    }

    /// Executes all attached validators against `&self.value`, replacing `self.errors`.
    ///
    /// Returns `true` if no validation errors were produced.
    pub fn validate(&mut self) -> bool {
        self.errors.clear();
        for validator in &self.validators {
            if let Err(msg) = validator.validate(&self.value) {
                self.errors.push(msg);
            }
        }
        self.errors.is_empty()
    }

    /// Replaces `self.errors` with externally supplied error messages (e.g. from `FormState`
    /// or server/action `ValidationErrors`).
    #[inline]
    pub fn set_errors(&mut self, errors: Vec<SharedStr>) {
        self.errors = errors;
    }

    /// Appends an error message to `self.errors`.
    #[inline]
    pub fn push_error(&mut self, message: impl Into<SharedStr>) {
        self.errors.push(message.into());
    }

    /// Clears all active validation error messages on this field.
    #[inline]
    pub fn clear_errors(&mut self) {
        self.errors.clear();
    }
}

impl<V: PartialEq + 'static> FieldState<V> {
    /// Sets the field's value, updates `dirty` (`value != initial_value`), and runs
    /// validation immediately when `trigger == ValidationTrigger::OnChange`.
    pub fn set_value(&mut self, value: V) {
        self.value = value;
        self.dirty = self.value != self.initial_value;
        match self.trigger {
            ValidationTrigger::OnChange => {
                self.validate();
            }
            ValidationTrigger::OnBlur | ValidationTrigger::OnSubmit => {}
        }
    }

    /// Mutates the field's value in place, updates `dirty`, and runs validation immediately
    /// when `trigger == ValidationTrigger::OnChange`.
    pub fn update_value(&mut self, f: impl FnOnce(&mut V)) {
        f(&mut self.value);
        self.dirty = self.value != self.initial_value;
        match self.trigger {
            ValidationTrigger::OnChange => {
                self.validate();
            }
            ValidationTrigger::OnBlur | ValidationTrigger::OnSubmit => {}
        }
    }
}

impl<V: Default + Clone> Default for FieldState<V> {
    #[inline]
    fn default() -> Self {
        Self::new(V::default())
    }
}

impl<V: fmt::Debug> fmt::Debug for FieldState<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldState")
            .field("value", &self.value)
            .field("initial_value", &self.initial_value)
            .field("touched", &self.touched)
            .field("dirty", &self.dirty)
            .field("errors", &self.errors)
            .field("trigger", &self.trigger)
            .field("validator_count", &self.validators.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::validation::{max_len, min_len, non_empty};

    #[test]
    fn field_state_dirty_touched_and_reset_transitions() {
        let mut field = FieldState::new(String::from("alice"))
            .with_trigger(ValidationTrigger::OnBlur)
            .with_validator(non_empty("required"))
            .with_validator(min_len(3, "too short"))
            .with_validator(max_len(10, "too long"));

        assert_eq!(field.value(), "alice");
        assert_eq!(field.initial_value(), "alice");
        assert!(!field.is_dirty());
        assert!(!field.is_touched());
        assert!(field.is_valid());

        // Mutating value marks dirty = true; reverting back to initial_value clears dirty = false.
        field.set_value(String::from("a"));
        assert!(field.is_dirty());
        assert!(!field.is_touched());
        // OnBlur trigger has not run yet.
        assert!(field.errors().is_empty());

        field.set_value(String::from("alice"));
        assert!(!field.is_dirty());

        // Blur with invalid value marks touched and populates validator errors.
        field.set_value(String::from("  "));
        assert!(field.is_dirty());
        assert!(!field.blur());
        assert!(field.is_touched());
        assert_eq!(field.errors().len(), 2);
        assert_eq!(field.first_error(), Some("required"));

        // Reset restores initial_value and clears dirty, touched, and errors.
        field.reset();
        assert_eq!(field.value(), "alice");
        assert!(!field.is_dirty());
        assert!(!field.is_touched());
        assert!(field.is_valid());
    }

    #[test]
    fn field_state_triggers_on_change_on_blur_and_on_submit() {
        // OnChange validates immediately on set_value
        let mut on_change = FieldState::new(0u16)
            .with_trigger(ValidationTrigger::OnChange)
            .with_rule(|&port| {
                if port == 0 {
                    Err("port must be > 0".into())
                } else {
                    Ok(())
                }
            });
        on_change.set_value(0);
        assert!(!on_change.is_valid());
        assert_eq!(on_change.first_error(), Some("port must be > 0"));
        on_change.set_value(22);
        assert!(on_change.is_valid());
        assert!(on_change.is_dirty());

        // commit_initial makes current value the clean baseline
        on_change.commit_initial();
        assert!(!on_change.is_dirty());
        assert_eq!(*on_change.initial_value(), 22);

        // OnSubmit does not validate on set_value or blur until explicit validate()
        let mut on_submit = FieldState::new(String::new())
            .with_trigger(ValidationTrigger::OnSubmit)
            .with_validator(non_empty("required"));
        on_submit.set_value(String::from("   "));
        assert!(on_submit.errors().is_empty());
        assert!(on_submit.blur());
        assert!(on_submit.is_touched());
        assert!(on_submit.errors().is_empty());
        assert!(!on_submit.validate());
        assert_eq!(on_submit.first_error(), Some("required"));

        // reset_to updates initial_value and clears state
        on_submit.reset_to(String::from("prod"));
        assert_eq!(on_submit.value(), "prod");
        assert_eq!(on_submit.initial_value(), "prod");
        assert!(!on_submit.is_dirty());
        assert!(!on_submit.is_touched());
        assert!(on_submit.is_valid());
    }
}
