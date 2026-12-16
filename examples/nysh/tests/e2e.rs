//! End-to-end integration tests for **Nysh** covering:
//! - Headless CLI subcommands (`list`, `create`, `delete`, `activate`), output formats
//!   (`table`, `plain`, `json`), filtering, and RFC-0002 exit codes
//! - Real compiled `nysh` binary subprocess execution without TTY initialization
//! - Interactive TUI `TestBackend` snapshots exercising `Router`, `DataTable`, `FormState`
//!   validation, focus-trapping `OverlayManager` modals, `CommandPalette` (`Ctrl+P`), and
//!   runtime `Theme` switching

use nyrui::prelude::*;
use nysh::build_application;
use nysh::domain::IdentityStore;
use nysh::tui::{NyshMsg, NyshRoute, NyshTuiDriver, ThemeMode};
use std::process::{Command, ExitCode};
use std::sync::Arc;

fn key(code: KeyCode) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn key_mod(code: KeyCode, modifiers: KeyModifiers) -> UiEvent {
    UiEvent::key(KeyEvent::new(code, modifiers))
}

// -----------------------------------------------------------------------------
// 1. Headless CLI End-to-End Tests
// -----------------------------------------------------------------------------

#[tokio::test]
async fn cli_list_supports_provider_filter_and_all_output_formats() {
    // JSON format with --provider filter
    let store = IdentityStore::with_defaults();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            ["nysh", "--format", "json", "list", "--provider", "github"],
            true,
            &mut stdout,
            &mut stderr,
        )
        .await;

    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        stderr.is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&stderr)
    );
    let json = String::from_utf8_lossy(&stdout);
    assert!(json.contains("\"work-github\""), "json:\n{json}");
    assert!(json.contains("\"oss-github\""), "json:\n{json}");
    assert!(!json.contains("\"personal-gitlab\""), "json:\n{json}");

    // Table format
    stdout.clear();
    stderr.clear();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            ["nysh", "--format", "table", "ls"],
            true,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::SUCCESS);
    let table = String::from_utf8_lossy(&stdout);
    assert!(
        table.contains("ACTIVE\tID\tPROVIDER\tHOST\tEMAIL"),
        "table:\n{table}"
    );
    assert!(table.contains("work-github"), "table:\n{table}");
    assert!(table.contains("personal-gitlab"), "table:\n{table}");

    // Plain format
    stdout.clear();
    stderr.clear();
    let code = build_application(store)
        .run_with_args_and_io(
            ["nysh", "--format", "plain", "list", "--provider", "gitlab"],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::SUCCESS);
    let plain = String::from_utf8_lossy(&stdout);
    assert!(plain.contains("personal-gitlab\tgitlab"), "plain:\n{plain}");
    assert!(!plain.contains("work-github"), "plain:\n{plain}");
}

#[tokio::test]
async fn cli_create_activate_delete_lifecycle_and_error_exit_codes() {
    let store = IdentityStore::with_defaults();

    // Create a new identity
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            [
                "nysh",
                "--format",
                "plain",
                "create",
                "--name",
                "Deploy Bot",
                "--provider",
                "github",
                "--host",
                "github.com-deploy",
                "--email",
                "deploy@acme.example",
            ],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(String::from_utf8_lossy(&stdout).contains("deploy-bot\tDeploy Bot"));

    // Duplicate creation -> Conflict (exit code 3)
    stdout.clear();
    stderr.clear();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            [
                "nysh",
                "create",
                "--name",
                "Deploy Bot",
                "--provider",
                "github",
                "--host",
                "github.com-deploy",
                "--email",
                "deploy@acme.example",
            ],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::from(3));
    assert!(String::from_utf8_lossy(&stderr).contains("already exists"));

    // Validation error -> EX_DATAERR (exit code 65)
    stdout.clear();
    stderr.clear();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            [
                "nysh",
                "create",
                "--name",
                "",
                "--provider",
                "github",
                "--host",
                "bad host",
                "--email",
                "not-an-email",
            ],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::from(65));
    let err_out = String::from_utf8_lossy(&stderr);
    assert!(err_out.contains("name"), "stderr:\n{err_out}");
    assert!(err_out.contains("host"), "stderr:\n{err_out}");
    assert!(err_out.contains("email"), "stderr:\n{err_out}");

    // Activate newly created identity
    stdout.clear();
    stderr.clear();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            ["nysh", "--format", "plain", "activate", "deploy-bot"],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(String::from_utf8_lossy(&stdout).contains("deploy-bot"));

    // Delete identity
    stdout.clear();
    stderr.clear();
    let code = build_application(store.clone())
        .run_with_args_and_io(
            ["nysh", "--format", "plain", "delete", "deploy-bot"],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(String::from_utf8_lossy(&stdout).trim(), "deploy-bot");

    // Deleting missing identity -> NotFound (exit code 2)
    stdout.clear();
    stderr.clear();
    let code = build_application(store)
        .run_with_args_and_io(
            ["nysh", "delete", "does-not-exist"],
            false,
            &mut stdout,
            &mut stderr,
        )
        .await;
    assert_eq!(code, ExitCode::from(2));
    assert!(String::from_utf8_lossy(&stderr).contains("not found"));
}

#[test]
fn compiled_nysh_binary_runs_cli_headlessly_without_tty() {
    let bin = env!("CARGO_BIN_EXE_nysh");

    let output = Command::new(bin)
        .args(["--format", "json", "list", "--provider", "github"])
        .output()
        .expect("spawn nysh binary");

    assert!(
        output.status.success(),
        "nysh exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"work-github\""), "stdout:\n{stdout}");
    assert!(
        !stdout.contains("\x1b["),
        "headless CLI must not emit ANSI escapes"
    );
}

// -----------------------------------------------------------------------------
// 2. Interactive TUI End-to-End Tests (`TestBackend` Snapshots)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn tui_initial_snapshot_renders_router_datatable_and_status_bar() {
    let store = IdentityStore::with_defaults();
    let ctx = Arc::new(AppContext::new().with_service(store));
    let mut driver = NyshTuiDriver::new(ctx, ThemeMode::Dark);
    driver.settle_async().await;

    let snapshot = driver
        .render_snapshot(100, 20)
        .expect("render initial TUI snapshot");

    assert_eq!(driver.current_route(), NyshRoute::Identities);
    assert!(snapshot.contains("NYSH"), "snapshot:\n{snapshot}");
    assert!(snapshot.contains("Identities"), "snapshot:\n{snapshot}");
    assert!(snapshot.contains("Theme: Dark"), "snapshot:\n{snapshot}");
    assert!(snapshot.contains("work-github"), "snapshot:\n{snapshot}");
    assert!(
        snapshot.contains("personal-gitlab"),
        "snapshot:\n{snapshot}"
    );
    assert!(snapshot.contains("oss-github"), "snapshot:\n{snapshot}");
    assert!(
        snapshot.contains("Active agent identity: work-github"),
        "snapshot:\n{snapshot}"
    );
}

#[tokio::test]
async fn tui_router_create_form_validates_and_dispatches_create_identity() {
    let store = IdentityStore::with_defaults();
    let ctx = Arc::new(AppContext::new().with_service(store.clone()));
    let mut driver = NyshTuiDriver::new(ctx, ThemeMode::Dark);
    driver.settle_async().await;

    // Press `n` to navigate to Create Identity route via Router.
    driver.dispatch_event(&key(KeyCode::Char('n')));
    assert_eq!(driver.current_route(), NyshRoute::Create);

    let create_snapshot = driver
        .render_snapshot(100, 22)
        .expect("render create route snapshot");
    assert!(
        create_snapshot.contains("Create New SSH Identity"),
        "snapshot:\n{create_snapshot}"
    );

    // Submit empty form via Ctrl+S -> FormState catches shared `Validate` errors.
    driver.dispatch_event(&key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL));
    let invalid_snapshot = driver
        .render_snapshot(100, 22)
        .expect("render validation error snapshot");
    assert_eq!(driver.current_route(), NyshRoute::Create);
    assert!(
        invalid_snapshot.contains("Name is required"),
        "snapshot:\n{invalid_snapshot}"
    );
    assert!(
        invalid_snapshot.contains("Provider is required"),
        "snapshot:\n{invalid_snapshot}"
    );
    assert!(
        invalid_snapshot.contains("SSH host is required"),
        "snapshot:\n{invalid_snapshot}"
    );
    assert!(
        invalid_snapshot.contains("Email is required"),
        "snapshot:\n{invalid_snapshot}"
    );

    // Fill valid fields and submit via Ctrl+S -> dispatches CreateIdentity action.
    driver.send_msg(NyshMsg::SetName(String::from("Staging Deploy")));
    driver.send_msg(NyshMsg::SetProvider(String::from("github")));
    driver.send_msg(NyshMsg::SetHost(String::from("github.com-staging")));
    driver.send_msg(NyshMsg::SetEmail(String::from("stage@acme.example")));
    driver.dispatch_event(&key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL));
    driver.settle_async().await;

    // Navigates back to Identities view and displays the new row in DataTable.
    assert_eq!(driver.current_route(), NyshRoute::Identities);
    let updated_snapshot = driver
        .render_snapshot(100, 22)
        .expect("render updated list snapshot");
    assert!(
        updated_snapshot.contains("staging-deploy"),
        "snapshot:\n{updated_snapshot}"
    );
    assert!(
        updated_snapshot.contains("Created `staging-deploy`"),
        "snapshot:\n{updated_snapshot}"
    );
    assert_eq!(store.list(None).expect("list store").len(), 4);
}

#[tokio::test]
async fn tui_delete_modal_traps_focus_and_deletes_on_confirm() {
    let store = IdentityStore::with_defaults();
    let ctx = Arc::new(AppContext::new().with_service(store.clone()));
    let mut driver = NyshTuiDriver::new(ctx, ThemeMode::Dark);
    driver.settle_async().await;

    // Initial render caches layout; press `d` to open delete confirmation modal.
    let _ = driver.render_snapshot(100, 20).expect("initial render");
    driver.dispatch_event(&key(KeyCode::Char('d')));

    assert_eq!(driver.runtime.overlays.len(), 1);
    let first_focus = driver.runtime.active_focus();
    assert!(
        first_focus.is_some(),
        "modal auto_focus must focus first button"
    );

    let modal_snapshot = driver
        .render_snapshot(100, 20)
        .expect("render delete modal snapshot");
    assert!(
        modal_snapshot.contains("Confirm Identity Deletion"),
        "snapshot:\n{modal_snapshot}"
    );
    assert!(
        modal_snapshot.contains("work-github"),
        "snapshot:\n{modal_snapshot}"
    );
    assert!(
        modal_snapshot.contains("[> Confirm Delete <]"),
        "snapshot:\n{modal_snapshot}"
    );

    // Tab cycles inside the modal focus trap (Confirm -> Cancel -> Confirm).
    driver.dispatch_event(&key(KeyCode::Tab));
    let cancel_focus = driver.runtime.active_focus();
    assert_ne!(cancel_focus, first_focus);
    let cancel_snapshot = driver
        .render_snapshot(100, 20)
        .expect("render modal after Tab");
    assert!(
        cancel_snapshot.contains("[> Cancel <]"),
        "snapshot:\n{cancel_snapshot}"
    );

    driver.dispatch_event(&key(KeyCode::Tab));
    assert_eq!(
        driver.runtime.active_focus(),
        first_focus,
        "focus trap must wrap back to Confirm Delete"
    );

    // Press Enter on Confirm Delete -> closes modal and deletes `work-github`.
    driver.dispatch_event(&key(KeyCode::Enter));
    driver.settle_async().await;

    assert!(driver.runtime.overlays.is_empty());
    let after_delete = driver
        .render_snapshot(100, 20)
        .expect("render after delete snapshot");
    assert!(
        !after_delete.contains("work-github\t"),
        "snapshot:\n{after_delete}"
    );
    assert!(
        after_delete.contains("Deleted `work-github`"),
        "snapshot:\n{after_delete}"
    );
    assert_eq!(store.list(None).expect("list store").len(), 2);
}

#[tokio::test]
async fn tui_command_palette_ctrl_p_filters_and_switches_theme_at_runtime() {
    let store = IdentityStore::with_defaults();
    let ctx = Arc::new(AppContext::new().with_service(store));
    let mut driver = NyshTuiDriver::new(ctx, ThemeMode::Dark);
    driver.settle_async().await;

    assert_eq!(driver.theme_mode(), ThemeMode::Dark);
    let dark_buf = driver.render_buffer(100, 22).expect("dark buffer");
    let dark_header_bg = dark_buf.cell((1, 0)).map(|c| c.bg);
    assert_eq!(dark_header_bg, Some(Theme::dark().palette.bg_surface));

    // Press Ctrl+P to open CommandPalette overlay.
    driver.dispatch_event(&key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL));
    assert_eq!(driver.runtime.overlays.len(), 1);

    let palette_snapshot = driver
        .render_snapshot(100, 22)
        .expect("render command palette snapshot");
    assert!(
        palette_snapshot.contains("Nysh Command Palette"),
        "snapshot:\n{palette_snapshot}"
    );

    // Fuzzy-filter for "theme" and execute via Enter.
    for ch in "theme".chars() {
        driver.dispatch_event(&key(KeyCode::Char(ch)));
    }
    let filtered_snapshot = driver
        .render_snapshot(100, 22)
        .expect("render filtered palette snapshot");
    assert!(
        filtered_snapshot.contains("Toggle Theme"),
        "snapshot:\n{filtered_snapshot}"
    );

    driver.dispatch_event(&key(KeyCode::Enter));
    driver.settle_async().await;

    // Palette closed and theme switched reactively to Light!
    assert!(driver.runtime.overlays.is_empty());
    assert_eq!(driver.theme_mode(), ThemeMode::Light);
    let light_buf = driver.render_buffer(100, 22).expect("light buffer");
    let light_header_bg = light_buf.cell((1, 0)).map(|c| c.bg);
    assert_eq!(light_header_bg, Some(Theme::light().palette.bg_surface));

    let light_snapshot = nyrui::core::renderer::buffer_to_string(&light_buf);
    assert!(
        light_snapshot.contains("Theme: Light"),
        "snapshot:\n{light_snapshot}"
    );
}

#[tokio::test]
async fn tui_activate_identity_updates_datatable_and_store() {
    let store = IdentityStore::with_defaults();
    let ctx = Arc::new(AppContext::new().with_service(store.clone()));
    let mut driver = NyshTuiDriver::new(ctx, ThemeMode::Dark);
    driver.settle_async().await;

    // Select second row (`personal-gitlab`) and press `a` to activate it.
    driver.send_msg(NyshMsg::SelectRow(1));
    driver.dispatch_event(&key(KeyCode::Char('a')));
    driver.settle_async().await;

    let snapshot = driver
        .render_snapshot(100, 20)
        .expect("render activated snapshot");
    assert!(
        snapshot.contains("Active agent identity: personal-gitlab"),
        "snapshot:\n{snapshot}"
    );

    let items = store.list(None).expect("list store");
    assert!(
        items
            .iter()
            .any(|item| item.id == "personal-gitlab" && item.active)
    );
}
