//! Integration tests for `nyrui-cli`: `CliAction`, `CliRegistry`, nested `clap::Command`
//! tree assembly, global `--format`/`--quiet` options, and `clap::FromArgMatches` parsing
//! (**RFC-0002 §4.3 & §5.1**).

use clap::{Args, FromArgMatches};
use nyrui_cli::{CliAction, CliOutput, CliRegistry, GlobalOptions, OutputFormat, RegistryError};
use nyrui_core::action::{
    Action, ActionDispatcher, AppContext, AppError, BoxFuture, ErrorKind, Validate,
    ValidationErrors,
};
use serde::Serialize;
use std::io;
use std::sync::Mutex;

// ---------------------------------------------------------------------------
// Shared test domain types & actions
// ---------------------------------------------------------------------------

#[derive(Default)]
struct IdentityStore {
    entries: Mutex<Vec<IdentityRecord>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct IdentityRecord {
    name: String,
    email: String,
    default: bool,
}

impl CliOutput for IdentityRecord {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "NAME\tEMAIL\tDEFAULT")?;
        writeln!(writer, "{}\t{}\t{}", self.name, self.email, self.default)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}\t{}", self.name, self.email)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct IdentityList(Vec<IdentityRecord>);

impl CliOutput for IdentityList {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "NAME\tEMAIL")?;
        for item in &self.0 {
            writeln!(writer, "{}\t{}", item.name, item.email)?;
        }
        Ok(())
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        for item in &self.0 {
            writeln!(writer, "{}", item.name)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Args)]
struct ListIdentitiesInput {
    /// Filter identities by provider prefix.
    #[arg(long, short = 'p')]
    provider: Option<String>,

    /// Maximum number of rows to return.
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

impl Validate for ListIdentitiesInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::new();
        if self.limit == 0 {
            errors.add("limit", "must be greater than 0");
        }
        errors.into_result()
    }
}

struct ListIdentities;

impl Action for ListIdentities {
    const ID: &'static str = "identity.list";
    type Input = ListIdentitiesInput;
    type Output = IdentityList;

    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx.require_service::<IdentityStore>()?;
            let guard = store.entries.lock().expect("store lock");
            let items = guard
                .iter()
                .filter(|item| {
                    input
                        .provider
                        .as_deref()
                        .is_none_or(|p| item.name.starts_with(p))
                })
                .take(input.limit)
                .cloned()
                .collect();
            Ok(IdentityList(items))
        })
    }
}

impl CliAction for ListIdentities {
    const COMMAND_PATH: &'static [&'static str] = &["list"];
    const ABOUT: &'static str = "List registered SSH identities";
    const ALIASES: &'static [&'static str] = &["ls"];
}

#[derive(Clone, Debug, Eq, PartialEq, Args)]
struct CreateIdentityInput {
    /// Unique identity name.
    #[arg(long, short = 'n')]
    name: String,

    /// Associated email address.
    #[arg(long, short = 'e')]
    email: String,

    /// Mark as the default identity.
    #[arg(long)]
    default: bool,
}

impl Validate for CreateIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errors.add("name", "must not be empty");
        }
        if !self.email.contains('@') {
            errors.add("email", "must contain '@'");
        }
        errors.into_result()
    }
}

struct CreateIdentity;

impl Action for CreateIdentity {
    const ID: &'static str = "identity.create";
    type Input = CreateIdentityInput;
    type Output = IdentityRecord;

    fn execute<'a>(
        ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            let store = ctx.require_service::<IdentityStore>()?;
            let record = IdentityRecord {
                name: input.name,
                email: input.email,
                default: input.default,
            };
            store
                .entries
                .lock()
                .expect("store lock")
                .push(record.clone());
            Ok(record)
        })
    }
}

impl CliAction for CreateIdentity {
    const COMMAND_PATH: &'static [&'static str] = &["identity", "create"];
    const ABOUT: &'static str = "Create a new SSH identity";
    const ALIASES: &'static [&'static str] = &["new", "add"];
}

#[derive(Clone, Debug, Eq, PartialEq, Args)]
struct DeleteIdentityInput {
    /// Identity name to remove.
    name: String,

    /// Skip confirmation checks.
    #[arg(long, short = 'f')]
    force: bool,
}

impl Validate for DeleteIdentityInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

struct DeleteIdentity;

impl Action for DeleteIdentity {
    const ID: &'static str = "identity.delete";
    type Input = DeleteIdentityInput;
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async { Ok(()) })
    }
}

impl CliAction for DeleteIdentity {
    const COMMAND_PATH: &'static [&'static str] = &["identity", "delete"];
    const ABOUT: &'static str = "Delete an SSH identity";
    const ALIASES: &'static [&'static str] = &["rm"];
}

#[derive(Clone, Debug, Eq, PartialEq, Args)]
struct RotateKeyInput {
    /// Identity whose key should be rotated.
    identity: String,

    /// Key algorithm (e.g. ed25519).
    #[arg(long, default_value = "ed25519")]
    algorithm: String,
}

impl Validate for RotateKeyInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

struct RotateKey;

impl Action for RotateKey {
    const ID: &'static str = "identity.key.rotate";
    type Input = RotateKeyInput;
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async { Ok(()) })
    }
}

impl CliAction for RotateKey {
    const COMMAND_PATH: &'static [&'static str] = &["identity", "key", "rotate"];
    const ABOUT: &'static str = "Rotate the SSH key pair for an identity";
    const ALIASES: &'static [&'static str] = &["rot"];
}

fn build_demo_registry() -> CliRegistry {
    let mut registry = CliRegistry::new();
    registry
        .register::<RotateKey>()
        .expect("register rotate")
        .register::<DeleteIdentity>()
        .expect("register delete")
        .register::<CreateIdentity>()
        .expect("register create")
        .register::<ListIdentities>()
        .expect("register list")
        .set_group_about(&["identity"], "Manage SSH identities")
        .expect("group about")
        .set_group_aliases(&["identity"], &["id"])
        .expect("group aliases")
        .set_group_about(&["identity", "key"], "Manage identity SSH keys")
        .expect("nested group about");
    registry
}

// ---------------------------------------------------------------------------
// Single-level & nested subcommand parsing via clap::FromArgMatches
// ---------------------------------------------------------------------------

#[test]
fn parses_single_level_subcommand_and_alias_via_from_arg_matches() {
    let registry = build_demo_registry();
    let cmd = registry.build_command("nysh");
    cmd.clone().debug_assert();

    // Canonical single-level invocation parsed directly via clap::FromArgMatches.
    let matches = cmd
        .clone()
        .try_get_matches_from(["nysh", "list", "--provider", "github", "--limit", "10"])
        .expect("valid single-level command");

    let (sub_name, sub_matches) = matches.subcommand().expect("list subcommand");
    assert_eq!(sub_name, "list");
    let direct_input = ListIdentitiesInput::from_arg_matches(sub_matches).expect("FromArgMatches");
    assert_eq!(
        direct_input,
        ListIdentitiesInput {
            provider: Some("github".to_owned()),
            limit: 10,
        }
    );

    // Alias invocation (`ls`) resolved through CliRegistry::resolve_matches.
    let alias_matches = cmd
        .try_get_matches_from(["nysh", "ls", "-p", "gitlab"])
        .expect("valid alias invocation");
    let resolved = registry
        .resolve_matches(&alias_matches)
        .expect("global options valid")
        .expect("matched list action");

    assert!(resolved.is_action::<ListIdentities>());
    assert_eq!(resolved.action_id(), ListIdentities::ID);
    assert_eq!(resolved.action().command_path(), &["list"]);
    assert_eq!(resolved.action().aliases(), &["ls"]);
    assert_eq!(resolved.global(), GlobalOptions::default());

    let parsed = resolved
        .try_parse_action::<ListIdentities>()
        .expect("matching action")
        .expect("valid ListIdentitiesInput");
    assert_eq!(
        parsed,
        ListIdentitiesInput {
            provider: Some("gitlab".to_owned()),
            limit: 50,
        }
    );
    assert!(resolved.try_parse_action::<CreateIdentity>().is_none());
}

#[test]
fn parses_nested_subcommands_two_and_three_levels_deep_via_from_arg_matches() {
    let registry = build_demo_registry();
    let cmd = registry.build_command("nysh");
    cmd.clone().debug_assert();

    // 2-level nested command: `nysh identity create --name work --email work@example.com --default`
    let matches = cmd
        .clone()
        .try_get_matches_from([
            "nysh",
            "identity",
            "create",
            "--name",
            "work",
            "--email",
            "work@example.com",
            "--default",
        ])
        .expect("valid nested command");

    // Verify manual nested clap::ArgMatches traversal + FromArgMatches.
    let (group_name, group_matches) = matches.subcommand().expect("identity group");
    assert_eq!(group_name, "identity");
    let (leaf_name, leaf_matches) = group_matches.subcommand().expect("create leaf");
    assert_eq!(leaf_name, "create");
    let direct_input = CreateIdentityInput::from_arg_matches(leaf_matches).expect("FromArgMatches");
    assert_eq!(
        direct_input,
        CreateIdentityInput {
            name: "work".to_owned(),
            email: "work@example.com".to_owned(),
            default: true,
        }
    );

    // Verify same matches via CliRegistry::resolve_matches.
    let resolved = registry
        .resolve_matches(&matches)
        .expect("global options valid")
        .expect("matched create action");
    assert!(resolved.is_action::<CreateIdentity>());
    assert_eq!(resolved.action_id(), "identity.create");
    assert_eq!(
        resolved
            .parse_input::<CreateIdentityInput>()
            .expect("parse"),
        direct_input
    );

    // 2-level nested command using both group alias (`id`) and leaf alias (`rm`).
    let alias_matches = cmd
        .clone()
        .try_get_matches_from(["nysh", "id", "rm", "stale-laptop", "--force"])
        .expect("valid group + leaf alias invocation");
    let resolved_delete = registry
        .resolve_matches(&alias_matches)
        .expect("global options")
        .expect("matched delete action");
    assert!(resolved_delete.is_action::<DeleteIdentity>());
    let delete_input: DeleteIdentityInput = resolved_delete
        .parse_input()
        .expect("parse DeleteIdentityInput");
    assert_eq!(
        delete_input,
        DeleteIdentityInput {
            name: "stale-laptop".to_owned(),
            force: true,
        }
    );

    // 3-level nested command with alias (`identity key rot`).
    let deep_matches = cmd
        .try_get_matches_from([
            "nysh",
            "identity",
            "key",
            "rot",
            "work",
            "--algorithm",
            "rsa4096",
        ])
        .expect("valid 3-level nested command");
    let resolved_deep = registry
        .resolve_matches(&deep_matches)
        .expect("global options")
        .expect("matched rotate action");
    assert!(resolved_deep.is_action::<RotateKey>());
    assert_eq!(resolved_deep.action_id(), "identity.key.rotate");
    let rotate_input: RotateKeyInput = resolved_deep.parse_input().expect("parse RotateKeyInput");
    assert_eq!(
        rotate_input,
        RotateKeyInput {
            identity: "work".to_owned(),
            algorithm: "rsa4096".to_owned(),
        }
    );
}

// ---------------------------------------------------------------------------
// Global --format <table|plain|json> and --quiet options
// ---------------------------------------------------------------------------

#[test]
fn global_format_and_quiet_flags_parse_in_any_position() {
    let registry = build_demo_registry();
    let cmd = registry.build_command("nysh");

    // 1. Before subcommand.
    let m_before = cmd
        .clone()
        .try_get_matches_from([
            "nysh",
            "--format",
            "json",
            "--quiet",
            "identity",
            "create",
            "-n",
            "work",
            "-e",
            "w@example.com",
        ])
        .expect("flags before subcommand");
    let r_before = registry
        .resolve_matches(&m_before)
        .expect("global opts")
        .expect("matched");
    assert_eq!(
        r_before.global(),
        GlobalOptions {
            format: Some(OutputFormat::Json),
            quiet: true,
        }
    );
    assert_eq!(
        GlobalOptions::from_arg_matches(&m_before).expect("direct global FromArgMatches"),
        r_before.global()
    );

    // 2. Between nested subcommands.
    let m_between = cmd
        .clone()
        .try_get_matches_from([
            "nysh",
            "identity",
            "--format",
            "plain",
            "create",
            "-n",
            "work",
            "-e",
            "w@example.com",
            "--quiet",
        ])
        .expect("flags between subcommands");
    let r_between = registry
        .resolve_matches(&m_between)
        .expect("global opts")
        .expect("matched");
    assert_eq!(
        r_between.global(),
        GlobalOptions {
            format: Some(OutputFormat::Plain),
            quiet: true,
        }
    );

    // 3. After leaf arguments.
    let m_after = cmd
        .clone()
        .try_get_matches_from(["nysh", "list", "--format", "table"])
        .expect("flags after subcommand");
    let r_after = registry
        .resolve_matches(&m_after)
        .expect("global opts")
        .expect("matched");
    assert_eq!(
        r_after.global(),
        GlobalOptions {
            format: Some(OutputFormat::Table),
            quiet: false,
        }
    );

    // 4. Invalid --format value is rejected by clap ValueEnum.
    let invalid = cmd.try_get_matches_from(["nysh", "list", "--format", "xml"]);
    let err = invalid.expect_err("xml is not a valid OutputFormat");
    assert_eq!(err.kind(), clap::error::ErrorKind::InvalidValue);
}

#[test]
fn global_options_resolve_format_handles_tty_and_explicit_overrides() {
    let default_opts = GlobalOptions::default();
    assert_eq!(default_opts.resolve_format(true), OutputFormat::Table);
    assert_eq!(default_opts.resolve_format(false), OutputFormat::Plain);

    let explicit_table = GlobalOptions {
        format: Some(OutputFormat::Table),
        quiet: false,
    };
    assert_eq!(explicit_table.resolve_format(false), OutputFormat::Table);

    let explicit_json = GlobalOptions {
        format: Some(OutputFormat::Json),
        quiet: true,
    };
    assert_eq!(explicit_json.resolve_format(true), OutputFormat::Json);
    assert_eq!(explicit_json.resolve_format(false), OutputFormat::Json);
}

// ---------------------------------------------------------------------------
// Help output, dual-mode fallback, and subcommand errors
// ---------------------------------------------------------------------------

#[test]
fn help_output_includes_about_aliases_and_global_flags() {
    let registry = build_demo_registry();
    let mut cmd = registry.build_command("nysh").version("0.1.0");

    let root_help = cmd.render_long_help().to_string();
    assert!(root_help.contains("--format"));
    assert!(root_help.contains("table"));
    assert!(root_help.contains("plain"));
    assert!(root_help.contains("json"));
    assert!(root_help.contains("--quiet"));
    assert!(root_help.contains("list"));
    assert!(root_help.contains("ls"));
    assert!(root_help.contains("List registered SSH identities"));
    assert!(root_help.contains("identity"));
    assert!(root_help.contains("Manage SSH identities"));

    let identity_cmd = cmd
        .find_subcommand_mut("identity")
        .expect("identity group subcommand");
    let identity_help = identity_cmd.render_long_help().to_string();
    assert!(identity_help.contains("create"));
    assert!(identity_help.contains("new"));
    assert!(identity_help.contains("add"));
    assert!(identity_help.contains("Create a new SSH identity"));
    assert!(identity_help.contains("delete"));
    assert!(identity_help.contains("rm"));
    assert!(identity_help.contains("key"));
    assert!(identity_help.contains("Manage identity SSH keys"));
}

#[test]
fn bare_invocation_resolves_to_none_and_incomplete_group_errors() {
    let registry = build_demo_registry();
    let cmd = registry.build_command("nysh");

    // Bare invocation has no subcommand (dual-mode TUI fallback per RFC-0002 §6.2).
    let bare = cmd
        .clone()
        .try_get_matches_from(["nysh"])
        .expect("bare invocation allowed");
    assert!(
        registry
            .resolve_matches(&bare)
            .expect("resolve bare")
            .is_none()
    );

    // Intermediate group without a leaf subcommand is rejected by clap.
    let missing_leaf = cmd.clone().try_get_matches_from(["nysh", "identity"]);
    assert!(missing_leaf.is_err());

    // Unknown subcommand is rejected by clap.
    let unknown = cmd
        .clone()
        .try_get_matches_from(["nysh", "identity", "unknown"]);
    let err = unknown.expect_err("unknown nested subcommand");
    assert_eq!(err.kind(), clap::error::ErrorKind::InvalidSubcommand);

    // Missing required arguments on a leaf subcommand is rejected by clap.
    let missing_arg = cmd.try_get_matches_from(["nysh", "identity", "create"]);
    let err = missing_arg.expect_err("missing required flags");
    assert_eq!(err.kind(), clap::error::ErrorKind::MissingRequiredArgument);
}

#[test]
fn registry_inspection_returns_deterministic_order() {
    let registry = build_demo_registry();
    assert_eq!(registry.len(), 4);
    assert!(!registry.is_empty());
    assert!(registry.contains_action_id("identity.create"));
    assert!(!registry.contains_action_id("nonexistent"));

    let ids: Vec<&str> = registry.actions().iter().map(|a| a.action_id()).collect();
    assert_eq!(
        ids,
        vec![
            "identity.create",
            "identity.delete",
            "identity.key.rotate",
            "identity.list",
        ]
    );

    let entry = registry
        .get_by_path(&["identity", "create"])
        .expect("found by canonical path");
    assert_eq!(entry.action_id(), CreateIdentity::ID);
    assert_eq!(entry.about(), CreateIdentity::ABOUT);
    assert!(registry.get_by_path(&["identity"]).is_none());
    assert!(registry.get_by_path(&[]).is_none());
}

// ---------------------------------------------------------------------------
// End-to-end parse -> ActionDispatcher -> CliOutput integration
// ---------------------------------------------------------------------------

#[tokio::test]
async fn end_to_end_parse_dispatch_validate_and_format_output() {
    let registry = build_demo_registry();
    let cmd = registry.build_command("nysh");
    let ctx = AppContext::new().with_service(IdentityStore::default());

    // 1. Valid CLI invocation -> dispatch -> JSON output.
    let matches = cmd
        .clone()
        .try_get_matches_from([
            "nysh",
            "identity",
            "create",
            "--name",
            "work",
            "--email",
            "work@example.com",
            "--format",
            "json",
        ])
        .expect("valid args");

    let resolved = registry
        .resolve_matches(&matches)
        .expect("global opts")
        .expect("matched create");
    let input: CreateIdentityInput = resolved.parse_input().expect("FromArgMatches");
    let output = ActionDispatcher::dispatch::<CreateIdentity>(&ctx, input)
        .await
        .expect("dispatch succeeds");

    let mut json_buf = Vec::new();
    output
        .write_format(resolved.global().resolve_format(false), &mut json_buf)
        .expect("write json");
    let parsed: serde_json::Value = serde_json::from_slice(&json_buf).expect("valid JSON");
    assert_eq!(parsed["name"], "work");
    assert_eq!(parsed["email"], "work@example.com");
    assert_eq!(parsed["default"], false);

    // 2. Syntactically valid CLI args that fail semantic Validate::validate().
    let bad_matches = cmd
        .try_get_matches_from([
            "nysh",
            "identity",
            "create",
            "--name",
            "   ",
            "--email",
            "not-an-email",
        ])
        .expect("syntactically valid clap args");
    let resolved_bad = registry
        .resolve_matches(&bad_matches)
        .expect("global opts")
        .expect("matched create");
    let bad_input: CreateIdentityInput = resolved_bad.parse_input().expect("FromArgMatches");
    let err = ActionDispatcher::dispatch::<CreateIdentity>(&ctx, bad_input)
        .await
        .expect_err("semantic validation must reject invalid domain input");

    assert_eq!(err.exit_code(), 65);
    assert!(matches!(err.kind(), ErrorKind::Validation(_)));
}

// ---------------------------------------------------------------------------
// Registration validation, conflict detection, and transactional rollback
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Args)]
struct EmptyArgs;

impl Validate for EmptyArgs {
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

macro_rules! dummy_action {
    ($name:ident, $id:expr, $path:expr, $aliases:expr) => {
        struct $name;
        impl Action for $name {
            const ID: &'static str = $id;
            type Input = EmptyArgs;
            type Output = ();
            fn execute<'a>(
                _ctx: &'a AppContext,
                _input: Self::Input,
            ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
                Box::pin(async { Ok(()) })
            }
        }
        impl CliAction for $name {
            const COMMAND_PATH: &'static [&'static str] = $path;
            const ABOUT: &'static str = "dummy";
            const ALIASES: &'static [&'static str] = $aliases;
        }
    };
}

dummy_action!(EmptyIdAction, "", &["foo"], &[]);
dummy_action!(EmptyPathAction, "bad.empty_path", &[], &[]);
dummy_action!(BlankSegmentAction, "bad.blank_seg", &["group", ""], &[]);
dummy_action!(WhitespaceSegmentAction, "bad.ws_seg", &["my cmd"], &[]);
dummy_action!(BlankAliasAction, "bad.blank_alias", &["ok"], &[""]);
dummy_action!(
    WhitespaceAliasAction,
    "bad.ws_alias",
    &["ok"],
    &["bad alias"]
);
dummy_action!(SelfAliasAction, "bad.self_alias", &["run"], &["run"]);
dummy_action!(DupAliasAction, "bad.dup_alias", &["run"], &["r", "r"]);
dummy_action!(DupIdAction, "identity.list", &["other"], &[]);
dummy_action!(
    DupPathAction,
    "identity.create.dup",
    &["identity", "create"],
    &[]
);
dummy_action!(LeafAtGroupAction, "identity.root", &["identity"], &[]);
dummy_action!(
    ChildUnderLeafAction,
    "identity.list.sub",
    &["list", "sub"],
    &[]
);
dummy_action!(NameHitsAliasAction, "alias.hit.name", &["ls"], &[]);
dummy_action!(AliasHitsNameAction, "alias.hit.cmd", &["show"], &["list"]);
dummy_action!(AliasHitsAliasAction, "alias.hit.alias", &["show"], &["ls"]);
dummy_action!(
    GroupHitsAliasAction,
    "group.hit.alias",
    &["ls", "nested"],
    &[]
);
dummy_action!(
    AtomicFailAction,
    "atomic.fail",
    &["brand", "new", "leaf"],
    &["leaf"]
);

#[test]
fn rejects_invalid_registrations_and_preserves_registry_state() {
    let mut registry = build_demo_registry();
    let initial_len = registry.len();

    assert_eq!(
        registry
            .register::<EmptyIdAction>()
            .expect_err("empty action ID"),
        RegistryError::EmptyActionId
    );
    assert_eq!(
        registry
            .register::<EmptyPathAction>()
            .expect_err("empty command path"),
        RegistryError::EmptyCommandPath
    );
    assert_eq!(
        registry
            .register::<BlankSegmentAction>()
            .expect_err("blank path segment"),
        RegistryError::InvalidSegment { segment: "" }
    );
    assert_eq!(
        registry
            .register::<WhitespaceSegmentAction>()
            .expect_err("whitespace path segment"),
        RegistryError::InvalidSegment { segment: "my cmd" }
    );
    assert_eq!(
        registry
            .register::<BlankAliasAction>()
            .expect_err("blank alias"),
        RegistryError::InvalidAlias { alias: "" }
    );
    assert_eq!(
        registry
            .register::<WhitespaceAliasAction>()
            .expect_err("whitespace alias"),
        RegistryError::InvalidAlias { alias: "bad alias" }
    );
    assert_eq!(
        registry
            .register::<SelfAliasAction>()
            .expect_err("self-referential alias"),
        RegistryError::DuplicateAlias {
            path: vec!["run"],
            alias: "run",
        }
    );
    assert_eq!(
        registry
            .register::<DupAliasAction>()
            .expect_err("duplicate alias"),
        RegistryError::DuplicateAlias {
            path: vec!["run"],
            alias: "r",
        }
    );
    assert_eq!(
        registry
            .register::<DupIdAction>()
            .expect_err("duplicate action ID"),
        RegistryError::DuplicateActionId {
            id: "identity.list",
        }
    );
    assert_eq!(
        registry
            .register::<DupPathAction>()
            .expect_err("duplicate command path"),
        RegistryError::DuplicateCommandPath {
            path: vec!["identity", "create"],
        }
    );
    assert_eq!(
        registry
            .register::<LeafAtGroupAction>()
            .expect_err("leaf at existing group"),
        RegistryError::PathConflict {
            path: vec!["identity"],
            existing_is_group: true,
        }
    );
    assert_eq!(
        registry
            .register::<ChildUnderLeafAction>()
            .expect_err("child under existing leaf"),
        RegistryError::PathConflict {
            path: vec!["list"],
            existing_is_group: false,
        }
    );
    assert_eq!(
        registry
            .register::<NameHitsAliasAction>()
            .expect_err("name collides with sibling alias"),
        RegistryError::AliasConflict {
            parent_path: vec![],
            name: "ls",
            conflicts_with: "list",
        }
    );
    assert_eq!(
        registry
            .register::<AliasHitsNameAction>()
            .expect_err("alias collides with sibling name"),
        RegistryError::AliasConflict {
            parent_path: vec![],
            name: "list",
            conflicts_with: "list",
        }
    );
    assert_eq!(
        registry
            .register::<AliasHitsAliasAction>()
            .expect_err("alias collides with sibling alias"),
        RegistryError::AliasConflict {
            parent_path: vec![],
            name: "ls",
            conflicts_with: "list",
        }
    );
    assert_eq!(
        registry
            .register::<GroupHitsAliasAction>()
            .expect_err("group name collides with sibling alias"),
        RegistryError::AliasConflict {
            parent_path: vec![],
            name: "ls",
            conflicts_with: "list",
        }
    );

    // Transactional guarantee: failing midway leaves no orphan intermediate `"brand"` group.
    assert_eq!(
        registry
            .register::<AtomicFailAction>()
            .expect_err("invalid alias on nested leaf"),
        RegistryError::DuplicateAlias {
            path: vec!["brand", "new", "leaf"],
            alias: "leaf",
        }
    );
    let cmd = registry.build_command("nysh");
    assert!(cmd.find_subcommand("brand").is_none());
    assert_eq!(registry.len(), initial_len);
}

#[test]
fn group_alias_replacement_releases_previous_aliases_and_rejects_conflicts() {
    let mut registry = build_demo_registry();

    // Replacing `identity`'s alias `id` with `ident` releases `id`.
    registry
        .set_group_aliases(&["identity"], &["ident"])
        .expect("replace group alias");

    let cmd = registry.build_command("nysh");
    assert!(
        cmd.clone()
            .try_get_matches_from(["nysh", "ident", "delete", "work"])
            .is_ok()
    );
    assert!(
        cmd.try_get_matches_from(["nysh", "id", "delete", "work"])
            .is_err()
    );

    // Cannot set group alias colliding with existing top-level command `list`.
    assert_eq!(
        registry
            .set_group_aliases(&["identity"], &["list"])
            .expect_err("group alias conflicts with sibling"),
        RegistryError::AliasConflict {
            parent_path: vec![],
            name: "list",
            conflicts_with: "list",
        }
    );

    // Cannot configure a leaf command as a group.
    assert_eq!(
        registry
            .set_group_about(&["list"], "not a group")
            .expect_err("cannot set group about on leaf"),
        RegistryError::PathConflict {
            path: vec!["list"],
            existing_is_group: false,
        }
    );
    assert_eq!(
        registry
            .set_group_aliases(&["list"], &["l"])
            .expect_err("cannot set group aliases on leaf"),
        RegistryError::PathConflict {
            path: vec!["list"],
            existing_is_group: false,
        }
    );
}
