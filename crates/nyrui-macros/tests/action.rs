//! Integration tests for `#[action]` and `#[derive(Validate)]` (**RFC-0002 §4.4 & §4.5**).

use clap::{Args, Command};
use nyrui_cli::{CliAction, CliAdapter, CliOutcome, CliOutput, CliRegistry};
use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, ErrorKind, Validate, ValidationErrors,
};
use nyrui_macros::{Validate, action};
use serde::Serialize;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

// -----------------------------------------------------------------------------
// Shared test domain types & services
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SshIdentity {
    pub name: String,
    pub provider: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IdentityList(pub Vec<SshIdentity>);

impl CliOutput for IdentityList {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "NAME\tPROVIDER")?;
        for item in &self.0 {
            writeln!(writer, "{}\t{}", item.name, item.provider)?;
        }
        Ok(())
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        for item in &self.0 {
            writeln!(writer, "{}\t{}", item.name, item.provider)?;
        }
        Ok(())
    }
}

impl CliOutput for SshIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "NAME\tPROVIDER")?;
        writeln!(writer, "{}\t{}", self.name, self.provider)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}\t{}", self.name, self.provider)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TextReply(pub String);

impl CliOutput for TextReply {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.0)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.0)
    }
}

struct SshService {
    identities: Mutex<Vec<SshIdentity>>,
    create_calls: AtomicUsize,
}

impl SshService {
    fn seeded() -> Self {
        Self {
            identities: Mutex::new(vec![
                SshIdentity {
                    name: String::from("work-gh"),
                    provider: String::from("github"),
                },
                SshIdentity {
                    name: String::from("personal-gl"),
                    provider: String::from("gitlab"),
                },
            ]),
            create_calls: AtomicUsize::new(0),
        }
    }
}

// -----------------------------------------------------------------------------
// 1. RFC-0002 §4.5 canonical #[action] declaration with doc comments & aliases
// -----------------------------------------------------------------------------

/// List registered SSH identities.
///
/// Queries the active SSH service and returns every registered identity,
/// optionally filtered by provider name.
#[action(
    id = "identity.list",
    cli = "list",
    aliases = ["ls"],
)]
pub async fn list_identities(
    ctx: &AppContext,
    /// Filter identities by provider name (e.g., github, gitlab)
    #[arg(long, short)]
    provider: Option<String>,
) -> Result<IdentityList, AppError> {
    tokio::task::yield_now().await;
    let svc = ctx.require_service::<SshService>()?;
    let guard = svc.identities.lock().expect("identities lock");
    let items = guard
        .iter()
        .filter(|id| provider.as_deref().is_none_or(|p| id.provider == p))
        .cloned()
        .collect();
    Ok(IdentityList(items))
}

#[tokio::test]
async fn rfc_action_generates_action_input_cli_action_and_help_metadata() {
    fn assert_action_bounds<A: Action + CliAction + Copy + Clone + Default + Eq + PartialEq>() {}
    assert_action_bounds::<ListIdentities>();

    assert_eq!(ListIdentities::ID, "identity.list");
    assert_eq!(ListIdentities::COMMAND_PATH, &["list"]);
    assert_eq!(ListIdentities::ABOUT, "List registered SSH identities.");
    assert_eq!(ListIdentities::ALIASES, &["ls"]);
    assert!(format!("{ListIdentities:?}").contains("ListIdentities"));

    // Generated Input struct derives Clone, Debug, PartialEq, clap::Args and implements Validate.
    let input = ListIdentitiesInput {
        provider: Some(String::from("github")),
    };
    assert_eq!(input.clone(), input);
    assert!(format!("{input:?}").contains("github"));
    assert_eq!(input.validate(), Ok(()));

    // Verify both function and parameter doc comments populate clap -h and --help metadata.
    let mut cmd = ListIdentitiesInput::augment_args(Command::new("list"));
    let short_help = cmd.render_help().to_string();
    let long_help = cmd.render_long_help().to_string();
    assert!(short_help.contains("List registered SSH identities."));
    assert!(short_help.contains("Filter identities by provider name"));
    assert!(long_help.contains("Queries the active SSH service"));
    assert!(long_help.contains("--provider"));
    assert!(long_help.contains("-p"));

    // Verify ActionDispatcher execution (TUI dispatch path).
    let ctx = AppContext::new().with_service(SshService::seeded());
    let result = ActionDispatcher::dispatch::<ListIdentities>(&ctx, input)
        .await
        .expect("list_identities dispatch succeeds");
    assert_eq!(result.0.len(), 1);
    assert_eq!(result.0[0].name, "work-gh");

    // Verify CliRegistry + CliAdapter execution (CLI path) via both canonical name and alias.
    let mut registry = CliRegistry::new();
    registry
        .register::<ListIdentities>()
        .expect("register ListIdentities");

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let outcome = CliAdapter::run_with_io(
        &registry,
        registry.build_command("nysh"),
        &ctx,
        ["nysh", "ls", "-p", "gitlab", "--format", "json"],
        false,
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert!(matches!(outcome, CliOutcome::Exited(0)));
    assert!(stderr.is_empty());
    let rendered = String::from_utf8(stdout).expect("utf8 stdout");
    assert!(rendered.contains("personal-gl"));
    assert!(!rendered.contains("work-gh"));
}

// -----------------------------------------------------------------------------
// 2. Nested CLI path, custom validator, mut param, and early return
// -----------------------------------------------------------------------------

fn validate_create_identity(input: &CreateIdentityInput) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();
    if input.name.trim().is_empty() {
        errors.add("name", "must not be empty");
    }
    if input.provider.trim().is_empty() {
        errors.add("provider", "must not be empty");
    }
    errors.into_result()
}

/// Create a new SSH identity entry.
#[action(
    id = "identity.create",
    cli = "identity create",
    aliases = ["new", "add"],
    validate = validate_create_identity,
)]
pub async fn create_identity(
    ctx: &AppContext,
    /// Unique identifier for the SSH identity.
    #[arg(long)]
    mut name: String,
    /// Hosting provider (for example `github` or `gitlab`).
    ///
    /// Used when routing host aliases and filtering identity lists.
    #[arg(long, default_value = "github")]
    provider: String,
) -> Result<SshIdentity, AppError> {
    let svc = ctx.require_service::<SshService>()?;
    svc.create_calls.fetch_add(1, Ordering::SeqCst);
    name = name.trim().to_owned();

    let mut guard = svc.identities.lock().expect("identities lock");
    if guard.iter().any(|existing| existing.name == name) {
        return Err(AppError::conflict(format!(
            "identity `{name}` already exists"
        )));
    }
    let created = SshIdentity { name, provider };
    guard.push(created.clone());
    Ok(created)
}

#[tokio::test]
async fn nested_cli_action_with_custom_validation_and_long_param_help() {
    assert_eq!(CreateIdentity::ID, "identity.create");
    assert_eq!(CreateIdentity::COMMAND_PATH, &["identity", "create"]);
    assert_eq!(CreateIdentity::ABOUT, "Create a new SSH identity entry.");
    assert_eq!(CreateIdentity::ALIASES, &["new", "add"]);

    // Verify multi-paragraph parameter doc comments reach clap help/long_help.
    let mut cmd = CreateIdentityInput::augment_args(Command::new("create"));
    let short_help = cmd.render_help().to_string();
    let long_help = cmd.render_long_help().to_string();
    assert!(
        short_help.contains("Unique identifier for the SSH identity"),
        "short_help was:\n{short_help}"
    );
    assert!(
        short_help.contains("Hosting provider"),
        "short_help was:\n{short_help}"
    );
    assert!(
        long_help.contains("Used when routing host aliases"),
        "long_help was:\n{long_help}"
    );

    let ctx = AppContext::new().with_service(SshService::seeded());

    // Validation failure short-circuits before executing the action body.
    let err = ActionDispatcher::dispatch::<CreateIdentity>(
        &ctx,
        CreateIdentityInput {
            name: String::from("   "),
            provider: String::from("github"),
        },
    )
    .await
    .expect_err("blank name must fail validation");
    assert!(matches!(err.kind(), ErrorKind::Validation(_)));
    let svc = ctx.service::<SshService>().expect("SshService present");
    assert_eq!(svc.create_calls.load(Ordering::SeqCst), 0);

    // CLI invocation with invalid input exits with EX_DATAERR (65) and prints diagnostics.
    let mut registry = CliRegistry::new();
    registry
        .register::<CreateIdentity>()
        .expect("register CreateIdentity");

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let invalid_outcome = CliAdapter::run_with_io(
        &registry,
        registry.build_command("nysh"),
        &ctx,
        ["nysh", "identity", "new", "--name", "   "],
        false,
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert!(matches!(invalid_outcome, CliOutcome::Exited(65)));
    assert!(stdout.is_empty());
    let err_text = String::from_utf8(stderr).expect("utf8 stderr");
    assert!(err_text.contains("name"));
    assert_eq!(svc.create_calls.load(Ordering::SeqCst), 0);

    // Valid nested CLI invocation executes and uses default provider value.
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let ok_outcome = CliAdapter::run_with_io(
        &registry,
        registry.build_command("nysh"),
        &ctx,
        ["nysh", "identity", "create", "--name", "  ci-bot  "],
        false,
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert!(matches!(ok_outcome, CliOutcome::Exited(0)));
    assert!(stderr.is_empty());
    let out_text = String::from_utf8(stdout).expect("utf8 stdout");
    assert_eq!(out_text.trim(), "ci-bot\tgithub");
    assert_eq!(svc.create_calls.load(Ordering::SeqCst), 1);
}

// -----------------------------------------------------------------------------
// 3. Array CLI path, explicit about override, undocumented CLI action, & zero-arg
// -----------------------------------------------------------------------------

/// Full documentation paragraph for key rotation.
///
/// Replaces the existing key material in place.
#[action(
    id = "identity.key.rotate",
    cli = ["identity", "key", "rotate"],
    about = "Rotate SSH key pair",
)]
pub async fn rotate_key(
    /// Target identity name.
    name: String,
) -> Result<TextReply, AppError> {
    Ok(TextReply(format!("rotated:{name}")))
}

#[action(id = "system.ping", cli = "ping")]
pub async fn ping(_ctx: &AppContext) -> Result<TextReply, AppError> {
    Ok(TextReply(String::from("pong")))
}

#[tokio::test]
async fn array_cli_path_explicit_about_override_and_zero_param_action() {
    assert_eq!(RotateKey::COMMAND_PATH, &["identity", "key", "rotate"]);
    assert_eq!(RotateKey::ABOUT, "Rotate SSH key pair");
    assert!(RotateKey::ALIASES.is_empty());

    let mut rotate_cmd = RotateKeyInput::augment_args(Command::new("rotate"));
    assert_eq!(
        rotate_cmd.get_about().map(ToString::to_string).as_deref(),
        Some("Rotate SSH key pair")
    );
    assert!(
        rotate_cmd
            .render_long_help()
            .to_string()
            .contains("Replaces the existing key material in place.")
    );

    // Undocumented CLI action must have empty ABOUT and NOT leak generated rustdoc into clap.
    assert_eq!(Ping::COMMAND_PATH, &["ping"]);
    assert_eq!(Ping::ABOUT, "");
    let ping_cmd = PingInput::augment_args(Command::new("ping"));
    assert!(ping_cmd.get_about().is_none());
    assert!(ping_cmd.get_long_about().is_none());

    // Zero-arg input supports unit, empty braces, and Default.
    fn assert_default<T: Default>() -> T {
        T::default()
    }
    assert_eq!(PingInput, PingInput {});
    assert_eq!(assert_default::<PingInput>(), PingInput);
    assert_eq!(PingInput.validate(), Ok(()));

    let ctx = AppContext::new();
    let ping_out = ActionDispatcher::dispatch::<Ping>(&ctx, PingInput)
        .await
        .expect("ping succeeds");
    assert_eq!(ping_out, TextReply(String::from("pong")));

    let rotate_out = ActionDispatcher::dispatch::<RotateKey>(
        &ctx,
        RotateKeyInput {
            name: String::from("work-gh"),
        },
    )
    .await
    .expect("rotate succeeds without AppContext parameter");
    assert_eq!(rotate_out, TextReply(String::from("rotated:work-gh")));
}

// -----------------------------------------------------------------------------
// 4. Core-only (non-CLI) action with non-clap domain types & #[derive(Validate)]
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshFilter {
    pub tags: Vec<String>,
    pub force: bool,
}

/// Refreshes internal TUI state without exposing a CLI subcommand.
#[action(id = "tui.refresh_agent_status")]
pub async fn refresh_agent_status(
    _ctx: &AppContext,
    filter: RefreshFilter,
) -> Result<usize, AppError> {
    Ok(filter.tags.len() + usize::from(filter.force))
}

#[derive(Clone, Debug, PartialEq, Validate)]
struct GenericInput<T> {
    value: T,
}

#[derive(Clone, Debug, PartialEq, Validate)]
struct UnitValidateInput;

#[tokio::test]
async fn non_cli_action_and_standalone_validate_derive() {
    assert_eq!(RefreshAgentStatus::ID, "tui.refresh_agent_status");
    let input = RefreshAgentStatusInput {
        filter: RefreshFilter {
            tags: vec![String::from("prod"), String::from("eu")],
            force: true,
        },
    };
    assert_eq!(input.validate(), Ok(()));

    let ctx = AppContext::new();
    let count = ActionDispatcher::dispatch::<RefreshAgentStatus>(&ctx, input)
        .await
        .expect("non-cli action succeeds");
    assert_eq!(count, 3);

    // Standalone #[derive(Validate)] works for generic and unit structs.
    let generic = GenericInput { value: 42u32 };
    assert_eq!(generic.value, 42);
    assert_eq!(generic.validate(), Ok(()));
    assert_eq!(UnitValidateInput.validate(), Ok(()));
}

// -----------------------------------------------------------------------------
// 5. Flattened clap::Args group via #[command(flatten)]
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Args)]
pub struct PaginationArgs {
    /// Maximum number of entries to return.
    #[arg(long, default_value_t = 25)]
    pub limit: usize,
}

/// Search registered items with pagination.
#[action(id = "items.search", cli = "search")]
pub async fn search_items(
    /// Substring query.
    #[arg(long)]
    query: String,
    #[command(flatten)] page: PaginationArgs,
) -> Result<TextReply, AppError> {
    Ok(TextReply(format!("{query}:{}", page.limit)))
}

#[tokio::test]
async fn flattened_clap_args_and_cli_registry_integration() {
    let mut registry = CliRegistry::new();
    registry
        .register::<SearchItems>()
        .expect("register SearchItems");

    let mut root = registry.build_command("app");
    let search_sub = root
        .find_subcommand_mut("search")
        .expect("search subcommand exists");
    let help = search_sub.render_help().to_string();
    assert!(
        help.contains("Search registered items with pagination."),
        "help was:\n{help}"
    );
    assert!(help.contains("Substring query"), "help was:\n{help}");
    assert!(
        help.contains("Maximum number of entries to return"),
        "help was:\n{help}"
    );

    let ctx = AppContext::new();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let outcome = CliAdapter::run_with_io(
        &registry,
        registry.build_command("app"),
        &ctx,
        ["app", "search", "--query", "ssh", "--limit", "10"],
        false,
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert!(matches!(outcome, CliOutcome::Exited(0)));
    assert_eq!(String::from_utf8(stdout).expect("utf8").trim(), "ssh:10");
}
