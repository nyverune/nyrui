//! Real non-TTY OS subprocess integration tests for `Application::run()`
//! (**RFC-0002 §5.1, §5.2, §6.1 & §6.2**).
//!
//! Configured with `harness = false` so the compiled test executable acts as:
//! - The **parent verifier** during `cargo test` (spawning itself as a child subprocess with
//!   piped `stdin`/`stdout`/`stderr` — a real non-TTY environment — and asserting real OS
//!   exit codes, stdout/stderr contents, and strict headless isolation).
//! - The **child dual-mode `Application` binary** when `NYRUI_SUBPROCESS_CHILD` is set,
//!   executing `Application::run().await` against real `std::env::args_os()`.

use clap::Args;
use nyrui_cli::{Application, CliAction, CliOutput};
use nyrui_core::action::{
    Action, AppContext, AppError, BoxFuture, ErrorKind, Validate, ValidationErrors,
};
use nyrui_core::node::UiNode;
use nyrui_core::renderer::is_panic_hook_installed;
use serde::{Deserialize, Serialize};
use std::io;
use std::process::{Command, ExitCode, Stdio};

const CHILD_ENV: &str = "NYRUI_SUBPROCESS_CHILD";
const CLI_ONLY_ENV: &str = "NYRUI_SUBPROCESS_CLI_ONLY";

// ---------------------------------------------------------------------------
// Dual-mode test application definition
// ---------------------------------------------------------------------------

struct AppTag(&'static str);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Identity {
    name: String,
    email: String,
}

impl CliOutput for Identity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "\x1b[1;36mNAME\tEMAIL\x1b[0m")?;
        writeln!(writer, "\x1b[32m{}\x1b[0m\t{}", self.name, self.email)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}\t{}", self.name, self.email)
    }
}

#[derive(Clone, Debug, Args)]
struct CreateArgs {
    #[arg(long)]
    name: String,
    #[arg(long)]
    email: String,
}

impl Validate for CreateArgs {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errs = ValidationErrors::new();
        if self.name.trim().is_empty() {
            errs.add("name", "must not be empty");
        }
        if !self.email.contains('@') {
            errs.add("email", "invalid email address");
        }
        errs.into_result()
    }
}

struct CreateIdentity;

impl Action for CreateIdentity {
    const ID: &'static str = "identity.create";
    type Input = CreateArgs;
    type Output = Identity;

    fn execute<'a>(
        _ctx: &'a AppContext,
        input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async move {
            if input.name == "taken" {
                return Err(AppError::conflict("identity `taken` already exists"));
            }
            if input.name == "missing" {
                return Err(AppError::not_found("vault `missing`"));
            }
            if input.name == "forbidden" {
                return Err(AppError::permission_denied("root privileges required"));
            }
            if input.name == "crash" {
                return Err(AppError::external("upstream backend failed"));
            }
            Ok(Identity {
                name: input.name,
                email: input.email,
            })
        })
    }
}

impl CliAction for CreateIdentity {
    const COMMAND_PATH: &'static [&'static str] = &["identity", "create"];
    const ABOUT: &'static str = "Create a new identity";
    const ALIASES: &'static [&'static str] = &["new"];
}

async fn run_child_process() -> ExitCode {
    let ctx = AppContext::new().with_service(AppTag("dual-mode-subprocess"));
    let mut app = Application::new("nysh", ctx)
        .version("1.2.3")
        .about("Dual-mode subprocess probe")
        .group_about(&["identity"], "Manage identities")
        .register_cli_action::<CreateIdentity>()
        .configure_command(|cmd| cmd.arg(clap::Arg::new("theme").long("theme")));

    if std::env::var_os(CLI_ONLY_ENV).is_none() {
        app = app.tui_runner(|launch| async move {
            let tag = launch
                .context()
                .require_service::<AppTag>()
                .expect("AppTag service");
            let theme = launch
                .matches()
                .get_one::<String>("theme")
                .map_or("default", String::as_str);
            let (runtime, root) = launch.boot_runtime(UiNode::text("TUI Root"));
            assert!(runtime.arena.get(root).is_some());
            println!("TUI_BOOTED tag={} theme={theme}", tag.0);
            Ok(ExitCode::SUCCESS)
        });
    }

    let code = app.run().await;

    // Headless invariant: no CLI invocation should ever have installed TerminalGuard's panic hook.
    assert!(
        !is_panic_hook_installed(),
        "TerminalGuard / crossterm panic hook must never be initialized in headless mode"
    );

    code
}

// ---------------------------------------------------------------------------
// Parent subprocess test runner
// ---------------------------------------------------------------------------

struct SubprocessResult {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn spawn_probe(args: &[&str], cli_only: bool) -> SubprocessResult {
    let exe = std::env::current_exe().expect("current_exe path");
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env(CHILD_ENV, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if cli_only {
        cmd.env(CLI_ONLY_ENV, "1");
    } else {
        cmd.env_remove(CLI_ONLY_ENV);
    }

    let output = cmd.output().expect("spawn subprocess probe");
    SubprocessResult {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout utf8"),
        stderr: String::from_utf8(output.stderr).expect("stderr utf8"),
    }
}

fn run_parent_suite() {
    // 1. Nested CLI command in piped non-TTY subprocess -> auto-degrades to Plain (no ANSI), exit 0.
    let res = spawn_probe(
        &[
            "identity",
            "create",
            "--name",
            "work",
            "--email",
            "work@example.com",
        ],
        false,
    );
    assert_eq!(res.code, Some(0), "stderr: {}", res.stderr);
    assert!(
        !res.stdout.contains('\x1b'),
        "piped stdout must not contain ANSI"
    );
    assert!(!res.stdout.contains("TUI_BOOTED"));
    assert_eq!(res.stdout, "work\twork@example.com\n");
    assert!(res.stderr.is_empty());

    // 2. Explicit `--format json` via alias `new` -> valid pretty JSON, exit 0.
    let res = spawn_probe(
        &[
            "identity",
            "new",
            "--name",
            "work",
            "--email",
            "work@example.com",
            "--format",
            "json",
        ],
        false,
    );
    assert_eq!(res.code, Some(0), "stderr: {}", res.stderr);
    let parsed: Identity = serde_json::from_str(&res.stdout).expect("valid JSON stdout");
    assert_eq!(
        parsed,
        Identity {
            name: "work".to_owned(),
            email: "work@example.com".to_owned(),
        }
    );
    assert!(res.stderr.is_empty());

    // 3. Explicit `--format table` when piped -> table layout with ANSI stripped, exit 0.
    let res = spawn_probe(
        &[
            "identity",
            "create",
            "--name",
            "work",
            "--email",
            "work@example.com",
            "--format",
            "table",
        ],
        false,
    );
    assert_eq!(res.code, Some(0), "stderr: {}", res.stderr);
    assert!(!res.stdout.contains('\x1b'));
    assert_eq!(res.stdout, "NAME\tEMAIL\nwork\twork@example.com\n");
    assert!(res.stderr.is_empty());

    // 4. `--quiet` suppresses stdout completely, exit 0.
    let res = spawn_probe(
        &[
            "identity",
            "create",
            "--name",
            "work",
            "--email",
            "work@example.com",
            "--quiet",
        ],
        false,
    );
    assert_eq!(res.code, Some(0), "stderr: {}", res.stderr);
    assert!(res.stdout.is_empty());
    assert!(res.stderr.is_empty());

    // 5. `--help` and `--version` exit 0 without booting TUI.
    let help = spawn_probe(&["--help"], false);
    assert_eq!(help.code, Some(0));
    assert!(help.stdout.contains("Dual-mode subprocess probe"));
    assert!(help.stdout.contains("--format"));
    assert!(help.stdout.contains("--quiet"));
    assert!(!help.stdout.contains("TUI_BOOTED"));
    assert!(help.stderr.is_empty());

    let ver = spawn_probe(&["--version"], false);
    assert_eq!(ver.code, Some(0));
    assert_eq!(ver.stdout, "nysh 1.2.3\n");
    assert!(ver.stderr.is_empty());

    // 6. All RFC-0002 §5.2 non-zero exit codes propagate cleanly to the parent OS process.
    let validation = spawn_probe(
        &["identity", "create", "--name", "  ", "--email", "bad"],
        false,
    );
    assert_eq!(
        validation.code,
        Some(i32::from(ErrorKind::EXIT_CODE_DATAERR))
    );
    assert!(validation.stdout.is_empty());
    assert!(validation.stderr.contains("email: invalid email address"));
    assert!(validation.stderr.contains("name: must not be empty"));

    let not_found = spawn_probe(
        &[
            "identity", "create", "--name", "missing", "--email", "a@b.c",
        ],
        false,
    );
    assert_eq!(
        not_found.code,
        Some(i32::from(ErrorKind::EXIT_CODE_NOT_FOUND))
    );
    assert!(not_found.stdout.is_empty());
    assert!(
        not_found
            .stderr
            .contains("Resource not found: vault `missing`")
    );

    let conflict = spawn_probe(
        &["identity", "create", "--name", "taken", "--email", "a@b.c"],
        false,
    );
    assert_eq!(
        conflict.code,
        Some(i32::from(ErrorKind::EXIT_CODE_CONFLICT))
    );
    assert!(conflict.stdout.is_empty());
    assert!(
        conflict
            .stderr
            .contains("Conflict: identity `taken` already exists")
    );

    let denied = spawn_probe(
        &[
            "identity",
            "create",
            "--name",
            "forbidden",
            "--email",
            "a@b.c",
        ],
        false,
    );
    assert_eq!(denied.code, Some(i32::from(ErrorKind::EXIT_CODE_NOPERM)));
    assert!(denied.stdout.is_empty());
    assert!(
        denied
            .stderr
            .contains("Permission denied: root privileges required")
    );

    let external = spawn_probe(
        &["identity", "create", "--name", "crash", "--email", "a@b.c"],
        false,
    );
    assert_eq!(
        external.code,
        Some(i32::from(ErrorKind::EXIT_CODE_EXTERNAL))
    );
    assert!(external.stdout.is_empty());
    assert!(external.stderr.contains("upstream backend failed"));

    let usage = spawn_probe(&["identity", "unknown-subcmd"], false);
    assert_eq!(usage.code, Some(i32::from(ErrorKind::EXIT_CODE_USAGE)));
    assert!(usage.stdout.is_empty());
    assert!(usage.stderr.contains("unknown-subcmd"));

    // 7. Bare invocation and TUI-compatible root flag boot interactive TUI mode.
    let tui_bare = spawn_probe(&[], false);
    assert_eq!(tui_bare.code, Some(0), "stderr: {}", tui_bare.stderr);
    assert_eq!(
        tui_bare.stdout,
        "TUI_BOOTED tag=dual-mode-subprocess theme=default\n"
    );

    let tui_flag = spawn_probe(&["--theme", "catppuccin"], false);
    assert_eq!(tui_flag.code, Some(0), "stderr: {}", tui_flag.stderr);
    assert_eq!(
        tui_flag.stdout,
        "TUI_BOOTED tag=dual-mode-subprocess theme=catppuccin\n"
    );

    // 8. CLI-only binary invoked with no subcommand prints usage to stderr and exits 64.
    let cli_only = spawn_probe(&[], true);
    assert_eq!(cli_only.code, Some(i32::from(ErrorKind::EXIT_CODE_USAGE)));
    assert!(cli_only.stdout.is_empty());
    assert!(cli_only.stderr.contains("Usage:"));
}

fn main() -> ExitCode {
    if std::env::var_os(CHILD_ENV).is_some() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");
        return rt.block_on(run_child_process());
    }

    run_parent_suite();
    ExitCode::SUCCESS
}
