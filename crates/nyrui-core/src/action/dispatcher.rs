//! Unified action dispatcher with mandatory pre-execution validation (**RFC-0002 §4.1 & §4.4**).

use crate::action::Action;
use crate::action::context::AppContext;
use crate::action::error::AppError;
use crate::action::validate::Validate;

/// Central dispatcher for executing typed [`Action`]s against an [`AppContext`]
/// (**RFC-0002 §4.1 & §4.4**).
///
/// Every dispatch runs [`Validate::validate`] on the input **before** invoking
/// [`Action::execute`]. When validation fails, execution is short-circuited and an
/// [`AppError`] carrying [`ErrorKind::Validation`](crate::action::ErrorKind::Validation)
/// is returned immediately.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct ActionDispatcher;

impl ActionDispatcher {
    /// Validates `input` and, if valid, executes action `A` asynchronously against `ctx`.
    ///
    /// # Short-Circuiting Guarantee
    ///
    /// `input.validate()?` is always evaluated before `A::execute(ctx, input)` is called.
    /// If validation returns [`Err(ValidationErrors)`](crate::action::ValidationErrors),
    /// `A::execute` is never invoked and no side effects occur.
    pub async fn dispatch<A: Action>(
        ctx: &AppContext,
        input: A::Input,
    ) -> Result<A::Output, AppError> {
        input.validate()?;
        A::execute(ctx, input).await
    }
}
