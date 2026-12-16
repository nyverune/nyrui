//! Structured form state coordinator (`FormState<T: Validate>`) (**RFC-0001 §11.3** & **RFC-0002 §4.4**).

use super::field::FieldState;
use super::validation::{ValidationTrigger, Validator};
use crate::action::{AppError, ErrorKind, Validate, ValidationErrors};
use crate::props::SharedStr;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

/// Per-field tracking metadata stored inside [`FormState`] keyed by static field name.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FieldMeta {
    /// Whether this field has been blurred or touched by user interaction or submission.
    pub touched: bool,
    /// Whether this field has been modified from its initial value.
    pub dirty: bool,
    /// Current validation error messages associated with this field.
    pub errors: Vec<SharedStr>,
}

impl FieldMeta {
    /// Returns `true` if this field has no active validation errors.
    #[inline]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns the first error message on this field, if any.
    #[inline]
    #[must_use]
    pub fn first_error(&self) -> Option<&str> {
        self.errors.first().map(SharedStr::as_str)
    }
}

/// Typed form state coordinator integrating [`FieldState`] tracking, trigger-based validation,
/// dependent field invalidation, reset/commit lifecycles, and shared [`Validate`] / [`Action`](crate::action::Action)
/// [`ValidationErrors`] mapping (**RFC-0001 §11.3** & **RFC-0002 §4.4**).
///
/// # Example
///
/// ```rust
/// use nyrui_core::action::{Validate, ValidationErrors};
/// use nyrui_core::forms::{FormState, ValidationTrigger};
///
/// #[derive(Clone, Debug, Default, PartialEq, Eq)]
/// struct LoginInput {
///     username: String,
///     password: String,
/// }
///
/// impl Validate for LoginInput {
///     fn validate(&self) -> Result<(), ValidationErrors> {
///         let mut errs = ValidationErrors::new();
///         if self.username.trim().is_empty() {
///             errs.add("username", "Username is required");
///         }
///         if self.password.len() < 8 {
///             errs.add("password", "Password must be at least 8 characters");
///         }
///         errs.into_result()
///     }
/// }
///
/// let mut form = FormState::new(LoginInput::default())
///     .with_trigger(ValidationTrigger::OnBlur)
///     .with_fields(&["username", "password"]);
///
/// form.set_field("username", |v| &v.username, |v| &mut v.username, "alice".into());
/// assert!(form.is_dirty());
/// assert!(form.is_field_dirty("username"));
/// assert!(!form.is_field_touched("username"));
///
/// form.blur_field("username");
/// assert!(form.is_field_touched("username"));
/// assert!(form.field_errors("username").is_empty());
///
/// // Submitting marks all fields touched and catches the invalid password via `Validate`.
/// assert!(form.submit().is_err());
/// assert_eq!(
///     form.first_field_error("password"),
///     Some("Password must be at least 8 characters")
/// );
/// ```
pub struct FormState<T: Validate> {
    values: T,
    initial: T,
    trigger: ValidationTrigger,
    fields: BTreeMap<&'static str, FieldMeta>,
    dependencies: BTreeMap<&'static str, Vec<&'static str>>,
    field_validators: BTreeMap<&'static str, Vec<Box<dyn Validator<T>>>>,
    form_error: Option<SharedStr>,
    submitted: bool,
    submit_count: usize,
}

impl<T: Validate + Clone> FormState<T> {
    /// Creates a new clean [`FormState`] initialized with `initial` and default
    /// [`ValidationTrigger::OnBlur`].
    #[inline]
    #[must_use]
    pub fn new(initial: T) -> Self {
        Self {
            values: initial.clone(),
            initial,
            trigger: ValidationTrigger::OnBlur,
            fields: BTreeMap::new(),
            dependencies: BTreeMap::new(),
            field_validators: BTreeMap::new(),
            form_error: None,
            submitted: false,
            submit_count: 0,
        }
    }

    /// Resets the form back to `initial`, clearing all `touched`, `dirty`, `errors`,
    /// `form_error`, and `submitted` flags.
    pub fn reset(&mut self) {
        self.values = self.initial.clone();
        for meta in self.fields.values_mut() {
            meta.touched = false;
            meta.dirty = false;
            meta.errors.clear();
        }
        self.form_error = None;
        self.submitted = false;
    }

    /// Replaces the baseline `initial` value with `new_initial`, resets `values` to it,
    /// and clears all field metadata and errors.
    pub fn reset_to(&mut self, new_initial: T) {
        self.initial = new_initial.clone();
        self.values = new_initial;
        for meta in self.fields.values_mut() {
            meta.touched = false;
            meta.dirty = false;
            meta.errors.clear();
        }
        self.form_error = None;
        self.submitted = false;
    }

    /// Commits the current `values` as the new clean baseline `initial`, clearing `dirty`
    /// on all fields (for example after a successful save so a router `BeforeLeave` guard
    /// permits leaving).
    pub fn commit_initial(&mut self) {
        self.initial = self.values.clone();
        for meta in self.fields.values_mut() {
            meta.dirty = false;
        }
    }
}

impl<T: Validate + 'static> FormState<T> {
    /// Configures the [`ValidationTrigger`] policy (`OnChange`, `OnBlur`, or `OnSubmit`).
    #[inline]
    #[must_use]
    pub const fn with_trigger(mut self, trigger: ValidationTrigger) -> Self {
        self.trigger = trigger;
        self
    }

    /// Updates the [`ValidationTrigger`] policy.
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

    /// Pre-registers known field names so [`FormState::submit`] and inspection helpers
    /// track them deterministically even before first edit.
    #[must_use]
    pub fn with_fields(mut self, names: &[&'static str]) -> Self {
        for &name in names {
            self.fields.entry(name).or_default();
        }
        self
    }

    /// Declares that `dependent` depends on `source`: whenever `source` changes, `dependent`
    /// (and any transitive dependents) is invalidated and re-validated according to the active
    /// trigger policy.
    ///
    /// Useful for cross-field invariants such as `"password" -> "confirm_password"` or
    /// `"start_date" -> "end_date"`.
    #[must_use]
    pub fn with_dependency(mut self, source: &'static str, dependent: &'static str) -> Self {
        self.add_dependency(source, dependent);
        self
    }

    /// Registers a field dependency edge `source -> dependent`.
    pub fn add_dependency(&mut self, source: &'static str, dependent: &'static str) {
        self.fields.entry(source).or_default();
        self.fields.entry(dependent).or_default();
        let list = self.dependencies.entry(source).or_default();
        if !list.contains(&dependent) {
            list.push(dependent);
        }
    }

    /// Registers an additional custom [`Validator<T>`] bound to `field` (evaluated alongside
    /// [`Validate::validate`]).
    #[must_use]
    pub fn with_field_validator(
        mut self,
        field: &'static str,
        validator: impl Validator<T>,
    ) -> Self {
        self.add_field_validator(field, validator);
        self
    }

    /// Registers a closure-based field validator with automatic parameter type inference.
    #[must_use]
    pub fn with_field_rule<F>(mut self, field: &'static str, rule: F) -> Self
    where
        F: Fn(&T) -> Result<(), SharedStr> + 'static,
    {
        self.add_field_validator(field, rule);
        self
    }

    /// Appends a custom [`Validator<T>`] for `field`.
    pub fn add_field_validator(&mut self, field: &'static str, validator: impl Validator<T>) {
        self.fields.entry(field).or_default();
        self.field_validators
            .entry(field)
            .or_default()
            .push(Box::new(validator));
    }

    /// Returns a reference to the current typed form model `T`.
    #[inline]
    #[must_use]
    pub const fn values(&self) -> &T {
        &self.values
    }

    /// Returns a reference to the baseline initial form model `T`.
    #[inline]
    #[must_use]
    pub const fn initial(&self) -> &T {
        &self.initial
    }

    /// Returns `true` if any field has been touched.
    #[inline]
    #[must_use]
    pub fn is_touched(&self) -> bool {
        self.fields.values().any(|m| m.touched)
    }

    /// Returns `true` if no field errors and no form-level error are currently recorded.
    #[inline]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.form_error.is_none() && self.fields.values().all(FieldMeta::is_valid)
    }

    /// Returns `true` if [`FormState::submit`] has been invoked since construction or last
    /// [`FormState::reset`].
    #[inline]
    #[must_use]
    pub const fn is_submitted(&self) -> bool {
        self.submitted
    }

    /// Returns the cumulative number of [`FormState::submit`] attempts.
    #[inline]
    #[must_use]
    pub const fn submit_count(&self) -> usize {
        self.submit_count
    }

    /// Returns the form-level (non-field) error message, if any.
    #[inline]
    #[must_use]
    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    /// Sets or clears the form-level error banner message.
    #[inline]
    pub fn set_form_error(&mut self, error: Option<SharedStr>) {
        self.form_error = error;
    }

    /// Returns the [`FieldMeta`] for `field`, if registered or interacted with.
    #[inline]
    #[must_use]
    pub fn field_meta(&self, field: &str) -> Option<&FieldMeta> {
        self.fields.get(field)
    }

    /// Returns all active validation errors for `field` (empty slice if none).
    #[inline]
    #[must_use]
    pub fn field_errors(&self, field: &str) -> &[SharedStr] {
        self.fields
            .get(field)
            .map_or(&[], |meta| meta.errors.as_slice())
    }

    /// Returns the first active validation error for `field`, if any.
    #[inline]
    #[must_use]
    pub fn first_field_error(&self, field: &str) -> Option<&str> {
        self.fields.get(field).and_then(FieldMeta::first_error)
    }

    /// Returns `true` if `field` is marked dirty.
    #[inline]
    #[must_use]
    pub fn is_field_dirty(&self, field: &str) -> bool {
        self.fields.get(field).is_some_and(|m| m.dirty)
    }

    /// Returns `true` if `field` is marked touched.
    #[inline]
    #[must_use]
    pub fn is_field_touched(&self, field: &str) -> bool {
        self.fields.get(field).is_some_and(|m| m.touched)
    }

    /// Produces a typed [`FieldState<V>`] snapshot for `field` by projecting `V` from
    /// `values` and `initial`, carrying `touched`, `dirty`, and `errors` into field widgets.
    #[must_use]
    pub fn field_state<V: Clone + 'static>(
        &self,
        field: &str,
        project: impl Fn(&T) -> &V,
    ) -> FieldState<V> {
        let mut state = FieldState::new(project(&self.initial).clone()).with_trigger(self.trigger);
        state.value = project(&self.values).clone();
        if let Some(meta) = self.fields.get(field) {
            state.touched = meta.touched;
            state.dirty = meta.dirty;
            state.errors = meta.errors.clone();
        }
        state
    }

    /// Exports all currently recorded field errors as a [`ValidationErrors`] collection.
    #[must_use]
    pub fn all_errors(&self) -> ValidationErrors {
        let mut errs = ValidationErrors::new();
        for (&field, meta) in &self.fields {
            for msg in &meta.errors {
                errs.add(field, msg.clone());
            }
        }
        errs
    }

    /// Marks `field` as touched (`touched = true`) and runs validation on `field` (plus any
    /// already-touched dependents) when `trigger` is [`ValidationTrigger::OnBlur`] or
    /// [`ValidationTrigger::OnChange`].
    ///
    /// Returns `true` if `field` currently has no errors.
    pub fn blur_field(&mut self, field: &'static str) -> bool {
        self.fields.entry(field).or_default().touched = true;

        if matches!(
            self.trigger,
            ValidationTrigger::OnBlur | ValidationTrigger::OnChange
        ) {
            let valid = self.validate_field(field);
            let dependents = self.collect_dependents(field);
            for dep in dependents {
                if self.is_field_touched(dep) {
                    self.validate_field(dep);
                }
            }
            valid
        } else {
            self.field_errors(field).is_empty()
        }
    }

    /// Marks `field` as touched without triggering validation.
    #[inline]
    pub fn touch_field(&mut self, field: &'static str) {
        self.fields.entry(field).or_default().touched = true;
    }

    /// Validates a single `field` by evaluating [`Validate::validate`] plus any custom field
    /// validators registered for `field`, updating only `field`'s error list.
    ///
    /// Returns `true` if `field` has no validation errors.
    pub fn validate_field(&mut self, field: &'static str) -> bool {
        let mut errors = Vec::new();
        if let Err(domain_errors) = self.values.validate() {
            if let Some(msgs) = domain_errors.field(field) {
                errors.extend(msgs.iter().cloned());
            }
        }
        if let Some(validators) = self.field_validators.get(field) {
            for validator in validators {
                if let Err(msg) = validator.validate(&self.values) {
                    errors.push(msg);
                }
            }
        }

        let is_valid = errors.is_empty();
        self.fields.entry(field).or_default().errors = errors;
        is_valid
    }

    /// Validates the entire form via [`Validate::validate`] plus all registered custom field
    /// validators, synchronizing every field's `errors` list (**RFC-0001 §11.3** & **RFC-0002 §4.4**).
    ///
    /// # Errors
    ///
    /// Returns [`ValidationErrors`] containing all failing fields and error messages.
    pub fn validate(&mut self) -> Result<(), ValidationErrors> {
        let mut combined = match self.values.validate() {
            Ok(()) => ValidationErrors::new(),
            Err(errs) => errs,
        };

        for (&field, validators) in &self.field_validators {
            for validator in validators {
                if let Err(msg) = validator.validate(&self.values) {
                    combined.add(field, msg);
                }
            }
        }

        // Clear errors on all tracked fields, then populate fresh failures.
        for meta in self.fields.values_mut() {
            meta.errors.clear();
        }
        for (&field, msgs) in &combined.field_errors {
            if !msgs.is_empty() {
                self.fields.entry(field).or_default().errors = msgs.clone();
            }
        }

        combined.into_result()
    }

    /// Marks all registered fields as touched, increments `submit_count`, and validates the
    /// entire form (**RFC-0001 §11.3**).
    ///
    /// Returns `Ok(&T)` when valid so the caller can dispatch the input directly to an
    /// [`Action`](crate::action::Action), or `Err(ValidationErrors)` with all field errors
    /// mapped into `self`.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationErrors`] when domain or custom field validation fails.
    pub fn submit(&mut self) -> Result<&T, ValidationErrors> {
        self.submitted = true;
        self.submit_count += 1;
        self.form_error = None;

        for meta in self.fields.values_mut() {
            meta.touched = true;
        }

        match self.validate() {
            Ok(()) => Ok(&self.values),
            Err(errs) => {
                // Ensure any fields reported dynamically by `T::validate()` are also marked touched.
                for (&field, msgs) in &errs.field_errors {
                    if !msgs.is_empty() {
                        self.fields.entry(field).or_default().touched = true;
                    }
                }
                Err(errs)
            }
        }
    }

    /// Maps field-keyed [`ValidationErrors`] (e.g. returned by [`ActionDispatcher::dispatch`](crate::action::ActionDispatcher::dispatch))
    /// directly into this form's field error entries (**RFC-0002 §4.4**).
    ///
    /// Offending fields are automatically marked `touched = true` so inline diagnostics render
    /// immediately.
    pub fn apply_validation_errors(&mut self, errors: &ValidationErrors) {
        for meta in self.fields.values_mut() {
            meta.errors.clear();
        }
        for (&field, msgs) in &errors.field_errors {
            if !msgs.is_empty() {
                let meta = self.fields.entry(field).or_default();
                meta.errors = msgs.clone();
                meta.touched = true;
            }
        }
    }

    /// Maps an [`AppError`] returned by [`Action`](crate::action::Action) execution into this
    /// form (**RFC-0002 §5.2**).
    ///
    /// - If `error.kind` is [`ErrorKind::Validation`], maps all field errors into their
    ///   respective form fields, clears `form_error`, and returns `true`.
    /// - For all other error categories (`NotFound`, `Conflict`, `PermissionDenied`,
    ///   `External`, `Usage`), sets `form_error` to the error's display message and returns
    ///   `false`.
    pub fn apply_app_error(&mut self, error: &AppError) -> bool {
        match error.kind() {
            ErrorKind::Validation(validation_errors) => {
                self.form_error = None;
                self.apply_validation_errors(validation_errors);
                true
            }
            _ => {
                self.form_error = Some(SharedStr::from(error.to_string()));
                false
            }
        }
    }

    /// Convenience helper consuming a `Result<O, AppError>` returned by an action dispatch:
    /// clears form/field errors and returns `Some(output)` on `Ok`, or maps the error via
    /// [`FormState::apply_app_error`] and returns `None` on `Err`.
    pub fn apply_action_result<O>(&mut self, result: Result<O, AppError>) -> Option<O> {
        match result {
            Ok(output) => {
                self.form_error = None;
                for meta in self.fields.values_mut() {
                    meta.errors.clear();
                }
                Some(output)
            }
            Err(err) => {
                self.apply_app_error(&err);
                None
            }
        }
    }

    /// Updates a specific field using explicit `getter` and `setter` projections, computing
    /// exact per-field `dirty` (`value != initial`), invalidating dependent fields, and
    /// triggering validation per `self.trigger`.
    pub fn set_field<V: PartialEq>(
        &mut self,
        field: &'static str,
        getter: impl Fn(&T) -> &V,
        setter: impl FnOnce(&mut T) -> &mut V,
        value: V,
    ) {
        *setter(&mut self.values) = value;
        let is_dirty = getter(&self.values) != getter(&self.initial);
        self.fields.entry(field).or_default().dirty = is_dirty;
        self.on_field_mutated(field);
    }

    /// Synchronizes a standalone [`FieldState<V>`]'s current value, `touched`, and `dirty`
    /// flags into `field` on this [`FormState`].
    pub fn sync_field<V: Clone + PartialEq>(
        &mut self,
        field: &'static str,
        field_state: &FieldState<V>,
        getter: impl Fn(&T) -> &V,
        setter: impl FnOnce(&mut T) -> &mut V,
    ) {
        *setter(&mut self.values) = field_state.value.clone();
        let is_dirty = getter(&self.values) != getter(&self.initial);
        let meta = self.fields.entry(field).or_default();
        meta.dirty = is_dirty;
        meta.touched = meta.touched || field_state.touched;
        self.on_field_mutated(field);
    }

    /// Runs trigger-appropriate validation and dependent-field invalidation after `field`
    /// has been mutated.
    fn on_field_mutated(&mut self, field: &'static str) {
        self.form_error = None;

        match self.trigger {
            ValidationTrigger::OnChange => {
                self.validate_field(field);
            }
            ValidationTrigger::OnBlur | ValidationTrigger::OnSubmit => {
                // Clear stale errors on the actively edited field until the next blur/submit.
                self.fields.entry(field).or_default().errors.clear();
            }
        }

        // Invalidate and (when active/touched) re-validate dependent fields transitively.
        let dependents = self.collect_dependents(field);
        for dep in dependents {
            match self.trigger {
                ValidationTrigger::OnChange => {
                    self.validate_field(dep);
                }
                ValidationTrigger::OnBlur => {
                    let dep_meta = self.fields.entry(dep).or_default();
                    let should_revalidate = dep_meta.touched || !dep_meta.errors.is_empty();
                    if should_revalidate {
                        self.validate_field(dep);
                    } else {
                        dep_meta.errors.clear();
                    }
                }
                ValidationTrigger::OnSubmit => {
                    self.fields.entry(dep).or_default().errors.clear();
                }
            }
        }
    }

    /// Collects all transitive dependent fields of `source` in BFS order, guarding against cycles.
    fn collect_dependents(&self, source: &'static str) -> Vec<&'static str> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        let mut out = Vec::new();

        visited.insert(source);
        queue.push_back(source);

        while let Some(curr) = queue.pop_front() {
            if let Some(deps) = self.dependencies.get(curr) {
                for &dep in deps {
                    if visited.insert(dep) {
                        out.push(dep);
                        queue.push_back(dep);
                    }
                }
            }
        }

        out
    }
}

impl<T: Validate + PartialEq + 'static> FormState<T> {
    /// Returns `true` if `values` differs from `initial` or any tracked field is marked dirty.
    #[inline]
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.values != self.initial || self.fields.values().any(|m| m.dirty)
    }

    /// Mutates `values` for `field` via a closure, updating dirty tracking, invalidating
    /// dependent fields, and executing trigger-driven validation.
    pub fn update_field(&mut self, field: &'static str, mutate: impl FnOnce(&mut T)) {
        mutate(&mut self.values);
        if self.values == self.initial {
            for meta in self.fields.values_mut() {
                meta.dirty = false;
            }
        } else {
            self.fields.entry(field).or_default().dirty = true;
        }
        self.on_field_mutated(field);
    }
}

impl<T: Validate + Default + Clone> Default for FormState<T> {
    #[inline]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Validate + fmt::Debug> fmt::Debug for FormState<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormState")
            .field("values", &self.values)
            .field("initial", &self.initial)
            .field("trigger", &self.trigger)
            .field("fields", &self.fields)
            .field("dependencies", &self.dependencies)
            .field("form_error", &self.form_error)
            .field("submitted", &self.submitted)
            .field("submit_count", &self.submit_count)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct IdentityForm {
        name: String,
        host: String,
        port: u16,
        password: String,
        confirm_password: String,
    }

    impl Validate for IdentityForm {
        fn validate(&self) -> Result<(), ValidationErrors> {
            let mut errs = ValidationErrors::new();
            if self.name.trim().is_empty() {
                errs.add("name", "Name is required");
            }
            if self.host.trim().is_empty() {
                errs.add("host", "Host is required");
            }
            if self.port == 0 {
                errs.add("port", "Port must be between 1 and 65535");
            }
            if self.password.len() < 4 {
                errs.add("password", "Password must be at least 4 characters");
            }
            if self.confirm_password != self.password {
                errs.add("confirm_password", "Passwords must match");
            }
            errs.into_result()
        }
    }

    #[test]
    fn form_state_triggers_dirty_touched_validate_and_reset() {
        let initial = IdentityForm {
            port: 22,
            ..IdentityForm::default()
        };

        let mut form = FormState::new(initial.clone())
            .with_trigger(ValidationTrigger::OnBlur)
            .with_fields(&["name", "host", "port", "password", "confirm_password"]);

        assert!(!form.is_dirty());
        assert!(!form.is_touched());
        assert!(form.is_valid());

        // OnBlur: changing field marks dirty but does not populate errors until blur.
        form.set_field("name", |v| &v.name, |v| &mut v.name, String::from("   "));
        assert!(form.is_dirty());
        assert!(form.is_field_dirty("name"));
        assert!(!form.is_field_touched("name"));
        assert!(form.field_errors("name").is_empty());

        // Blurring validates only the blurred field without prematurely failing sibling fields.
        assert!(!form.blur_field("name"));
        assert!(form.is_field_touched("name"));
        assert_eq!(form.first_field_error("name"), Some("Name is required"));
        assert!(form.field_errors("host").is_empty());

        // Reverting value back to initial clears dirty on that field.
        form.set_field("name", |v| &v.name, |v| &mut v.name, String::new());
        assert!(!form.is_field_dirty("name"));
        assert!(!form.is_dirty());

        // Submit touches all fields and runs Validate::validate().
        let err = form.submit().expect_err("expected validation failure");
        assert!(form.is_submitted());
        assert_eq!(form.submit_count(), 1);
        assert!(form.is_field_touched("host"));
        assert!(err.field("host").is_some());
        assert_eq!(form.first_field_error("host"), Some("Host is required"));

        // Reset restores initial baseline and clears dirty, touched, errors, and submitted.
        form.reset();
        assert_eq!(form.values(), &initial);
        assert!(!form.is_dirty());
        assert!(!form.is_touched());
        assert!(form.is_valid());
        assert!(!form.is_submitted());
        assert!(form.field_errors("host").is_empty());
    }

    #[test]
    fn form_state_on_change_and_dependent_field_invalidation() {
        let mut form = FormState::new(IdentityForm {
            name: "prod".into(),
            host: "10.0.0.1".into(),
            port: 22,
            password: "secret".into(),
            confirm_password: "secret".into(),
        })
        .with_trigger(ValidationTrigger::OnBlur)
        .with_dependency("password", "confirm_password");

        // Touch confirm_password while matching -> valid.
        assert!(form.blur_field("confirm_password"));
        assert!(form.field_errors("confirm_password").is_empty());

        // Now change password -> dependent field `confirm_password` is automatically invalidated
        // and re-validated because it was already touched!
        form.set_field(
            "password",
            |v| &v.password,
            |v| &mut v.password,
            "new-secret".into(),
        );
        assert_eq!(
            form.first_field_error("confirm_password"),
            Some("Passwords must match")
        );

        // Switching to OnChange validates immediately on mutation and re-validates dependents.
        form.set_trigger(ValidationTrigger::OnChange);
        form.set_field(
            "confirm_password",
            |v| &v.confirm_password,
            |v| &mut v.confirm_password,
            "new-secret".into(),
        );
        assert!(form.field_errors("confirm_password").is_empty());
        assert!(form.submit().is_ok());
    }

    #[test]
    fn form_state_maps_action_validation_and_domain_app_errors() {
        let mut form = FormState::new(IdentityForm {
            name: "prod".into(),
            host: "10.0.0.1".into(),
            port: 22,
            password: "secret".into(),
            confirm_password: "secret".into(),
        })
        .with_fields(&["name", "host"]);

        let action_err = AppError::validation(
            ValidationErrors::new()
                .with_error("name", "Identity name already exists")
                .with_error("host", "Host unreachable"),
        );
        let mapped: Option<()> = form.apply_action_result(Err(action_err));
        assert!(mapped.is_none());
        assert_eq!(
            form.first_field_error("name"),
            Some("Identity name already exists")
        );
        assert_eq!(form.first_field_error("host"), Some("Host unreachable"));
        assert!(form.is_field_touched("name"));
        assert!(form.form_error().is_none());

        // Non-validation AppError maps into form_error banner.
        let conflict = AppError::conflict("duplicate ssh key");
        assert!(!form.apply_app_error(&conflict));
        assert!(
            form.form_error()
                .is_some_and(|m| m.contains("duplicate ssh key"))
        );

        // Successful action result clears all errors.
        assert_eq!(form.apply_action_result(Ok(42usize)), Some(42));
        assert!(form.is_valid());
        assert!(form.form_error().is_none());
    }
}
