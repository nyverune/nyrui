//! Headless integration tests for `Application` mode routing, `CliAdapter`, and RFC-0002
//! §5.2 exit-code / error formatting contracts.

use clap::Args;
use nyrui_cli::{Application, CliAction, CliOutput};
use nyrui_core::action::{
    Action, AppContext, AppError, BoxFuture, ErrorKind, Validate, ValidationErrors,
};
use nyrui_core::node::UiNode;
use nyrui_core::renderer::is_panic_hook_installed;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

// ---------------------------------------------------------------------------
// Test domain services & actions
// ---------------------------------------------------------------------------

struct DemoService {
    banner: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct IdentityItem {
    name: String,
    email: String,
}

impl CliOutput for IdentityItem {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "\x1b[1mNAME\tEMAIL\x1b[0m")?;
        writeln!(writer, "\x1b[32m{}\x1b[0m\t{}", self.name, self.email)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}\t{}", self.name, self.email)
    }
}

#[derive(Clone, Debug, Args)]
struct CreateInput {
    #[arg(long)]
    name: String,
    #[arg(long)]
    email: String,
}

impl Validate for CreateInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errs = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errs.add("name", "must not be empty");
        }
        if !self.email.contains('@') {
            errs.add("email", "must contain '@'");
        }
        errs.into_result()
    }
}

struct CreateIdentity;

impl Action for CreateIdentity {
    const ID: &'static str = "identity.create";
    type Input = CreateInput;
    type Output = IdentityItem;

    fn execute<'a>(
        _ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            if input.name == "duplicate" {
                return Err(AppError::conflict("identity `duplicate` already exists"));
            }
            Ok(IdentityItem {
                name: input.name,
                email: input.email,
            })
        })
    }
}

impl CliAction for CreateIdentity {
    const COMMAND_PATH: &'static [&'static str] = &["identity", "create"];
    const ABOUT: &'static str = "Create a new SSH identity";
    const ALIASES: &'static [&'static str] = &["new"];
}

#[derive(Clone, Debug, Args)]
struct FailInput {
    /// Failure category to trigger (`not-found`, `conflict`, `denied`, `external`, `usage`).
    kind: String,
}

impl Validate for FailInput {
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

#[derive(Debug)]
struct InnerCause(&'static str);

impl fmt::Display for InnerCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InnerCause {}

#[derive(Debug)]
struct OuterCause {
    msg: &'static str,
    source: InnerCause,
}

impl fmt::Display for OuterCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.msg)
    }
}

impl std::error::Error for OuterCause {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

struct TriggerFailure;

impl Action for TriggerFailure {
    const ID: &'static str = "debug.fail";
    type Input = FailInput;
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            match input.kind.as_str() {
                "not-found" => Err(AppError::not_found("identity `ghost`")),
                "conflict" => Err(AppError::conflict("identity `work` exists")),
                "denied" => Err(AppError::permission_denied("agent socket locked")),
                "usage" => Err(AppError::usage("incompatible options")),
                _ => Err(AppError::external(OuterCause {
                    msg: "ssh-agent unreachable",
                    source: InnerCause("connection refused"),
                })),
            }
        })
    }
}

impl CliAction for TriggerFailure {
    const COMMAND_PATH: &'static [&'static str] = &["fail"];
    const ABOUT: &'static str = "Trigger categorized domain failures";
}

struct RefreshAgentStatus;

impl Action for RefreshAgentStatus {
    const ID: &'static str = "agent.refresh";
    type Input = ();
    type Output = ();

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async { Ok(()) })
    }
}

fn assert_exit_code(actual: ExitCode, expected: u8) {
    assert_eq!(
        format!("{actual:?}"),
        format!("{:?}", ExitCode::from(expected))
    );
}

fn build_app(tui_called: Arc<AtomicBool>) -> Application {
    let ctx = AppContext::new().with_service(DemoService {
        banner: "nysh-shared-context".to_owned(),
    });

    Application::new("nysh", ctx)
        .version("0.9.0")
        .about("SSH identity manager")
        .group_about(&["identity"], "Manage SSH identities")
        .register_cli_action::<CreateIdentity>()
        .register_cli_action::<TriggerFailure>()
        .register_action::<RefreshAgentStatus>()
        .configure_command(|cmd| {
            cmd.arg(
                clap::Arg::new("theme")
                    .long("theme")
                    .value_name("NAME")
                    .help("Color theme for interactive TUI"),
            )
        })
        .tui_runner(move |launch| async move {
            tui_called.store(true, Ordering::SeqCst);
            let svc = launch
                .context()
                .require_service::<DemoService>()
                .expect("shared DemoService available in TUI");
            assert_eq!(svc.banner, "nysh-shared-context");

            // Verify booting a Runtime arena works when TUI mode is actually entered.
            let (runtime, root) = launch.boot_runtime(UiNode::text("Interactive Home"));
            assert!(runtime.arena.get(root).is_some());
            Ok(ExitCode::SUCCESS)
        })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn bare_and_tui_flag_invocations_boot_tui_with_shared_context() {
    // Bare invocation (`["nysh"]`) routes to TUI.
    let tui_called = Arc::new(AtomicBool::new(false));
    let app = build_app(Arc::clone(&tui_called));
    assert!(app.tui_action_ids().contains(RefreshAgentStatus::ID));
    assert!(app.validate_registry().is_ok());

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = app
        .run_with_args_and_io(["nysh"], true, &mut stdout, &mut stderr)
        .await;
    assert_exit_code(code, 0);
    assert!(tui_called.load(Ordering::SeqCst));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    // Invocation with TUI-only root flag (`--theme nord`) also routes to TUI and forwards matches.
    let seen_theme = Arc::new(std::sync::Mutex::new(None::<String>));
    let seen_theme_clone = Arc::clone(&seen_theme);
    let app_with_flag = Application::new("nysh", AppContext::new())
        .register_cli_action::<CreateIdentity>()
        .configure_command(|cmd| cmd.arg(clap::Arg::new("theme").long("theme")))
        .tui_runner(move |launch| async move {
            let theme = launch.matches().get_one::<String>("theme").cloned();
            *seen_theme_clone.lock().expect("lock") = theme;
            Ok(ExitCode::SUCCESS)
        });

    let code = app_with_flag
        .run_with_args_and_io(["nysh", "--theme", "nord"], true, &mut stdout, &mut stderr)
        .await;
    assert_exit_code(code, 0);
    assert_eq!(*seen_theme.lock().expect("lock"), Some("nord".to_owned()));
}

#[tokio::test]
async fn cli_subcommand_help_and_version_bypass_tui_completely() {
    // 1. Nested CLI subcommand (piped -> plain output, no ANSI, TUI never called).
    let tui_called = Arc::new(AtomicBool::new(false));
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = build_app(Arc::clone(&tui_called))
        .run_with_args_and_io(
            [
                "nysh",
                "identity",
                "new",
                "--name",
                "work",
                "--email",
                "work@example.com",
            ],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_exit_code(code, 0);
    assert!(!tui_called.load(Ordering::SeqCst));
    assert!(!is_panic_hook_installed());
    assert_eq!(
        String::from_utf8(stdout).expect("utf8"),
        "work\twork@example.com\n"
    );
    assert!(stderr.is_empty());

    // 2. `--help` prints help to stdout, exits 0, never enters TUI, and hides TUI-only action.
    let tui_called = Arc::new(AtomicBool::new(false));
    let mut help_out = Vec::new();
    let mut help_err = Vec::new();
    let code = build_app(Arc::clone(&tui_called))
        .run_with_args_and_io(["nysh", "--help"], false, &mut help_out, &mut help_err)
        .await;
    assert_exit_code(code, 0);
    assert!(!tui_called.load(Ordering::SeqCst));
    let help_str = String::from_utf8(help_out).expect("utf8");
    assert!(help_str.contains("SSH identity manager"));
    assert!(help_str.contains("identity"));
    assert!(help_str.contains("--format"));
    assert!(help_str.contains("--quiet"));
    assert!(!help_str.contains("agent.refresh"));
    assert!(help_err.is_empty());

    // 3. `--version` prints version to stdout, exits 0, never enters TUI.
    let tui_called = Arc::new(AtomicBool::new(false));
    let mut ver_out = Vec::new();
    let mut ver_err = Vec::new();
    let code = build_app(Arc::clone(&tui_called))
        .run_with_args_and_io(["nysh", "--version"], false, &mut ver_out, &mut ver_err)
        .await;
    assert_exit_code(code, 0);
    assert!(!tui_called.load(Ordering::SeqCst));
    assert_eq!(String::from_utf8(ver_out).expect("utf8"), "nysh 0.9.0\n");
    assert!(ver_err.is_empty());
}

#[tokio::test]
async fn maps_every_rfc_0002_error_kind_to_exit_code_and_stderr() {
    let cases: [(&[&str], u8, &[&str]); 6] = [
        (
            &[
                "nysh", "identity", "create", "--name", "   ", "--email", "invalid",
            ],
            ErrorKind::EXIT_CODE_DATAERR,
            &[
                "validation failed",
                "email: must contain '@'",
                "name: must not be empty",
            ],
        ),
        (
            &["nysh", "fail", "not-found"],
            ErrorKind::EXIT_CODE_NOT_FOUND,
            &["Resource not found: identity `ghost`"],
        ),
        (
            &["nysh", "fail", "conflict"],
            ErrorKind::EXIT_CODE_CONFLICT,
            &["Conflict: identity `work` exists"],
        ),
        (
            &["nysh", "fail", "denied"],
            ErrorKind::EXIT_CODE_NOPERM,
            &["Permission denied: agent socket locked"],
        ),
        (
            &["nysh", "fail", "external"],
            ErrorKind::EXIT_CODE_EXTERNAL,
            &["ssh-agent unreachable", "caused by: connection refused"],
        ),
        (
            &["nysh", "unknown-command"],
            ErrorKind::EXIT_CODE_USAGE,
            &["unknown-command"],
        ),
    ];

    for (argv, expected_code, expected_stderr_snippets) in cases {
        let tui_called = Arc::new(AtomicBool::new(false));
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = build_app(Arc::clone(&tui_called))
            .run_with_args_and_io(argv.iter().copied(), false, &mut stdout, &mut stderr)
            .await;

        assert_exit_code(code, expected_code);
        assert!(
            !tui_called.load(Ordering::SeqCst),
            "TUI must not boot for CLI error case {argv:?}"
        );
        assert!(
            stdout.is_empty(),
            "stdout must stay empty for error {argv:?}"
        );

        let err_str = String::from_utf8(stderr).expect("utf8");
        for snippet in expected_stderr_snippets {
            assert!(
                err_str.contains(snippet),
                "expected stderr for {argv:?} to contain `{snippet}`, got:\n{err_str}"
            );
        }
    }
}

#[tokio::test]
async fn cli_only_app_without_subcommand_exits_with_usage_code() {
    let app = Application::new("nysh-cli-only", AppContext::new())
        .register_cli_action::<CreateIdentity>();

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = app
        .run_with_args_and_io(["nysh-cli-only"], false, &mut stdout, &mut stderr)
        .await;

    assert_exit_code(code, ErrorKind::EXIT_CODE_USAGE);
    assert!(stdout.is_empty());
    let err_str = String::from_utf8(stderr).expect("utf8");
    assert!(err_str.contains("Usage:"));
    assert!(err_str.contains("identity"));
}

#[tokio::test]
async fn deferred_registry_error_is_reported_cleanly_without_panicking() {
    let app = Application::new("nysh", AppContext::new())
        .register_cli_action::<CreateIdentity>()
        .register_cli_action::<CreateIdentity>();

    assert!(app.validate_registry().is_err());

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = app
        .run_with_args_and_io(["nysh", "--help"], false, &mut stdout, &mut stderr)
        .await;

    assert_exit_code(code, ErrorKind::EXIT_CODE_EXTERNAL);
    assert!(stdout.is_empty());
    let err_str = String::from_utf8(stderr).expect("utf8");
    assert!(err_str.contains("duplicate CLI action ID"));
}
