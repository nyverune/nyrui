//! Typed form state, composable field validation, and `Validate` / `Action` error binding
//! (**RFC-0001 §11.3** and **RFC-0002 §4.4**).
//!
//! - [`FieldState`]: Tracks a single field's `value`, `initial_value`, `touched`, `dirty`,
//!   and `errors: Vec<SharedStr>`, along with composable [`Validator`] rules and a
//!   [`ValidationTrigger`] (`OnChange`, `OnBlur`, `OnSubmit`).
//! - [`FormState`]: Coordinates typed form state `T: Validate` across multiple named fields,
//!   managing per-field `touched`/`dirty`/`errors` metadata ([`FieldMeta`]), trigger-driven
//!   validation, dependent-field invalidation, reset/commit lifecycles, and automatic mapping
//!   of [`ValidationErrors`](crate::action::ValidationErrors) / [`AppError`](crate::action::AppError)
//!   returned by [`Action`](crate::action::Action) execution.
//! - [`ValidationTrigger`] & [`Validator`]: Declarative validation trigger policies and
//!   composable field validators.

pub mod field;
pub mod form;
pub mod validation;

pub use field::FieldState;
pub use form::{FieldMeta, FormState};
pub use validation::{ValidationTrigger, Validator, max_len, min_len, non_empty};
