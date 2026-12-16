//! Shared dual-interface `#[action]` definitions for Nysh (**RFC-0002 §4.5 & §8**).
//!
//! Each action executes identically whether invoked headlessly via CLI subcommands or
//! interactively via `ComponentContext::dispatch` from the TUI.

use crate::domain::{ActivatedIdentity, DeletedIdentity, IdentityList, IdentityStore, SshIdentity};
use nyrui::prelude::*;

/// Shared semantic domain validator for [`CreateIdentityInput`] used by both the CLI and
/// the TUI [`FormState<CreateIdentityInput>`].
pub fn validate_create_identity(input: &CreateIdentityInput) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();

    if input.name.trim().is_empty() {
        errors.add("name", "Name is required");
    } else if crate::domain::slugify_id(&input.name).is_empty() {
        errors.add(
            "name",
            "Name must contain at least one alphanumeric character",
        );
    }

    if input.provider.trim().is_empty() {
        errors.add("provider", "Provider is required");
    }

    if input.host.trim().is_empty() {
        errors.add("host", "SSH host is required");
    } else if input.host.chars().any(char::is_whitespace) {
        errors.add("host", "SSH host cannot contain whitespace");
    }

    let email = input.email.trim();
    if email.is_empty() {
        errors.add("email", "Email is required");
    } else if !email.contains('@') || !email.contains('.') {
        errors.add("email", "Email must be a valid address (user@domain)");
    }

    errors.into_result()
}

/// Shared validator ensuring `delete_identity` receives a non-empty identifier.
pub fn validate_delete_identity(input: &DeleteIdentityInput) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();
    if input.id.trim().is_empty() {
        errors.add("id", "Identity ID is required");
    }
    errors.into_result()
}

/// Shared validator ensuring `activate_identity` receives a non-empty identifier.
pub fn validate_activate_identity(input: &ActivateIdentityInput) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();
    if input.id.trim().is_empty() {
        errors.add("id", "Identity ID is required");
    }
    errors.into_result()
}

/// List registered SSH identities.
#[action(id = "identity.list", cli = "list", aliases = ["ls"])]
pub async fn list_identities(
    ctx: &AppContext,
    /// Filter identities by provider name (e.g. github, gitlab)
    #[arg(long, short)]
    provider: Option<String>,
) -> Result<IdentityList, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    let identities = store.list(provider.as_deref())?;
    Ok(IdentityList { identities })
}

/// Create and register a new SSH identity.
#[action(
    id = "identity.create",
    cli = "create",
    aliases = ["new"],
    validate = validate_create_identity
)]
pub async fn create_identity(
    ctx: &AppContext,
    /// Display name for the identity (slugified into its ID)
    #[arg(long)]
    name: String,
    /// Provider name (e.g. github, gitlab)
    #[arg(long, short)]
    provider: String,
    /// SSH config Host alias (e.g. github.com-work)
    #[arg(long)]
    host: String,
    /// Account email associated with the SSH key
    #[arg(long, short)]
    email: String,
) -> Result<SshIdentity, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    store.create(
        name.trim().to_string(),
        provider.trim().to_string(),
        host.trim().to_string(),
        email.trim().to_string(),
    )
}

/// Delete an SSH identity by ID.
#[action(
    id = "identity.delete",
    cli = "delete",
    aliases = ["rm"],
    validate = validate_delete_identity
)]
pub async fn delete_identity(
    ctx: &AppContext,
    /// Identifier of the SSH identity to delete
    id: String,
) -> Result<DeletedIdentity, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    store.delete(id.trim())
}

/// Activate an SSH identity by ID.
#[action(
    id = "identity.activate",
    cli = "activate",
    aliases = ["use"],
    validate = validate_activate_identity
)]
pub async fn activate_identity(
    ctx: &AppContext,
    /// Identifier of the SSH identity to activate
    id: String,
) -> Result<ActivatedIdentity, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    store.activate(id.trim())
}

#[allow(clippy::derivable_impls)]
impl Default for CreateIdentityInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            provider: String::new(),
            host: String::new(),
            email: String::new(),
        }
    }
}
