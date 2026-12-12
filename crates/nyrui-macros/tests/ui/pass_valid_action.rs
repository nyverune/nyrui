use nyrui_cli::{CliAction, CliOutput};
use nyrui_core::action::{Action, AppContext, AppError, Validate, ValidationErrors};
use nyrui_macros::{Validate, action};
use serde::Serialize;
use std::io;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary(pub String);

impl CliOutput for Summary {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.0)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.0)
    }
}

/// List SSH identities.
#[action(
    id = "identity.list",
    cli = "list",
    aliases = ["ls"],
)]
pub async fn list_identities(
    _ctx: &AppContext,
    /// Optional provider filter
    #[arg(long, short)]
    provider: Option<String>,
) -> Result<Summary, AppError> {
    Ok(Summary(provider.unwrap_or_default()))
}

fn validate_create(input: &CreateIdentityInput) -> Result<(), ValidationErrors> {
    let mut errs = ValidationErrors::new();
    if input.name.trim().is_empty() {
        errs.add("name", "required");
    }
    errs.into_result()
}

/// Create a nested identity.
#[action(
    id = "identity.create",
    cli = "identity create",
    aliases = ["new"],
    validate = validate_create,
)]
pub async fn create_identity(
    _ctx: &AppContext,
    #[arg(long)]
    name: String,
) -> Result<Summary, AppError> {
    Ok(Summary(name))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPayload(pub Vec<u8>);

/// TUI-only action using non-clap domain types.
#[action(id = "tui.sync")]
pub async fn sync_state(_ctx: &AppContext, payload: CustomPayload) -> Result<usize, AppError> {
    Ok(payload.0.len())
}

#[derive(Clone, Debug, PartialEq, Validate)]
struct ExplicitInput {
    flag: bool,
}

fn main() {
    assert_eq!(ListIdentities::ID, "identity.list");
    assert_eq!(ListIdentities::COMMAND_PATH, &["list"]);
    assert_eq!(ListIdentities::ABOUT, "List SSH identities.");
    assert_eq!(ListIdentities::ALIASES, &["ls"]);

    assert_eq!(CreateIdentity::COMMAND_PATH, &["identity", "create"]);
    assert_eq!(SyncState::ID, "tui.sync");

    let list_in = ListIdentitiesInput { provider: None };
    assert_eq!(list_in.validate(), Ok(()));

    let bad_create = CreateIdentityInput {
        name: String::new(),
    };
    assert!(bad_create.validate().is_err());

    let explicit = ExplicitInput { flag: true };
    assert!(explicit.flag);
    assert_eq!(explicit.validate(), Ok(()));
}
