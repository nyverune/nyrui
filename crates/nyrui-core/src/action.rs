//! Core action, validation, context, error, and dispatch contracts (**RFC-0002 §4.2, §4.4 & §5.2**).
//!
//! Defines the unified domain-operation layer shared between interactive TUI components
//! and headless CLI subcommands:
//! - [`Action`]: Typed asynchronous domain operation with static [`Action::ID`],
//!   validated [`Action::Input`], and structured [`Action::Output`].
//! - [`BoxFuture`]: Heap-allocated, pinned, `Send` future alias returned by [`Action::execute`].
//! - [`Validate`] & [`ValidationErrors`]: Semantic input validation contract executed before
//!   every action invocation.
//! - [`AppContext`]: Thread-safe (`Send + Sync`) type-map container holding shared
//!   application services (`ctx.service::<S>()`).
//! - [`ActionDispatcher`]: Executes `input.validate()?` before invoking [`Action::execute`].
//! - [`AppError`] & [`ErrorKind`]: Categorized error taxonomy mapping deterministically
//!   to TUI feedback and CLI exit codes.
//!
//! # Example
//!
//! ```rust
//! use nyrui_core::action::{
//!     Action, ActionDispatcher, AppContext, AppError, BoxFuture, Validate, ValidationErrors,
//! };
//!
//! struct GreeterService {
//!     prefix: String,
//! }
//!
//! struct GreetInput {
//!     name: String,
//! }
//!
//! impl Validate for GreetInput {
//!     fn validate(&self) -> Result<(), ValidationErrors> {
//!         let mut errors = ValidationErrors::new();
//!         if self.name.trim().is_empty() {
//!             errors.add("name", "must not be empty");
//!         }
//!         errors.into_result()
//!     }
//! }
//!
//! struct Greet;
//!
//! impl Action for Greet {
//!     const ID: &'static str = "demo.greet";
//!     type Input = GreetInput;
//!     type Output = String;
//!
//!     fn execute<'a>(
//!         ctx: &'a AppContext,
//!         input: Self::Input,
//!     ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
//!         Box::pin(async move {
//!             let svc = ctx.require_service::<GreeterService>()?;
//!             Ok(format!("{}, {}!", svc.prefix, input.name))
//!         })
//!     }
//! }
//! ```

pub mod context;
pub mod dispatcher;
pub mod error;
pub mod validate;

pub use context::AppContext;
pub use dispatcher::ActionDispatcher;
pub use error::{AppError, ErrorKind};
pub use validate::{Validate, ValidationErrors};

use std::future::Future;
use std::pin::Pin;

/// A heap-allocated, pinned, `Send` future with lifetime `'a`.
///
/// Used as the return type of [`Action::execute`] so actions can borrow [`AppContext`]
/// across `.await` points while remaining `Send` for multi-threaded Tokio executors.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Core contract for a shared domain operation invocable from both TUI and CLI adapters
/// (**RFC-0002 §4.2**).
///
/// Implementors declare:
/// - [`Action::ID`]: A unique static identifier (e.g. `"identity.create"`).
/// - [`Action::Input`]: Typed parameters implementing [`Validate`] for shared domain checks.
/// - [`Action::Output`]: Structured result value returned on success.
/// - [`Action::execute`]: Asynchronous execution operating on shared services in [`AppContext`].
///
/// Callers should invoke actions through [`ActionDispatcher::dispatch`] rather than calling
/// [`Action::execute`] directly so pre-execution validation is always enforced.
pub trait Action: 'static + Send + Sync {
    /// Unique static identifier for this action (e.g. `"identity.create"`).
    const ID: &'static str;

    /// Typed input parameters; implements [`Validate`] for shared domain checks.
    type Input: Validate + Send + 'static;

    /// Structured output returned on success.
    type Output: Send + 'static;

    /// Executes the operation asynchronously against the shared [`AppContext`].
    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>>;
}
