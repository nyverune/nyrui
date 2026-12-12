//! Milestone 5 Verification Example: Dual-Interface CLI + Interactive TUI Architecture
//! (**RFC-0002 §4.5, §5.1, §6.1 & §6.2**).
//!
//! Demonstrates a single SSH identity manager (`nysh`-style) exposing shared `#[action]`
//! operations through both:
//! 1. **Headless CLI mode** (zero TUI/terminal initialization):
//!    ```bash
//!    cargo run -p m5_dual_cli_tui -- list --format json
//!    cargo run -p m5_dual_cli_tui -- ls --provider github --format table
//!    cargo run -p m5_dual_cli_tui -- identity create --name ci-bot --provider github --email ci@example.com
//!    cargo run -p m5_dual_cli_tui -- activate personal-gitlab
//!    cargo run -p m5_dual_cli_tui -- --help
//!    ```
//! 2. **Interactive TUI mode** (using `ComponentContext::dispatch::<A>` on the Tokio runtime):
//!    ```bash
//!    cargo run -p m5_dual_cli_tui
//!    ```
//! 3. **Headless TUI dispatch verification** (exercises the TUI `Runtime` + `ctx.dispatch::<A>` +
//!    `RatatuiRenderer` pipeline on `TestBackend` without requiring a TTY):
//!    ```bash
//!    cargo run -p m5_dual_cli_tui -- --verify-tui
//!    ```

use nyrui_cli::{Application, CliOutput, TuiLaunchContext};
use nyrui_core::action::{AppContext, AppError, ValidationErrors};
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyModifiers, KeyResolveContext, Keymap, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Column, Constraint, Padding, Row};
use nyrui_core::node::{ComponentDescriptor, TextNode, UiNode};
use nyrui_core::props::SharedStr;
use nyrui_core::renderer::{RatatuiRenderer, TerminalGuard, buffer_to_string};
use nyrui_macros::{action, component, ui};
use ratatui::style::{Color, Modifier, Style};
use serde::Serialize;
use std::io;
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::Duration;

// -----------------------------------------------------------------------------
// 1. Shared Domain Service & Output Models
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SshIdentity {
    pub name: String,
    pub provider: String,
    pub email: String,
    pub active: bool,
}

impl CliOutput for SshIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "NAME\tPROVIDER\tEMAIL\tACTIVE")?;
        writeln!(
            writer,
            "{}\t{}\t{}\t{}",
            self.name,
            self.provider,
            self.email,
            if self.active { "*" } else { "" }
        )
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(
            writer,
            "{}\t{}\t{}\t{}",
            self.name, self.provider, self.email, self.active
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IdentityList(pub Vec<SshIdentity>);

impl CliOutput for IdentityList {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "ACTIVE\tNAME\tPROVIDER\tEMAIL")?;
        for item in &self.0 {
            let marker = if item.active { "*" } else { " " };
            writeln!(
                writer,
                "{marker}\t{}\t{}\t{}",
                item.name, item.provider, item.email
            )?;
        }
        Ok(())
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        for item in &self.0 {
            writeln!(writer, "{}\t{}\t{}", item.name, item.provider, item.email)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeletedIdentity {
    pub name: String,
}

impl CliOutput for DeletedIdentity {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "DELETED\n{}", self.name)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{}", self.name)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentStatus {
    pub loaded_keys: usize,
    pub active_name: Option<String>,
}

struct IdentityStore {
    identities: Mutex<Vec<SshIdentity>>,
}

impl IdentityStore {
    fn seeded() -> Self {
        Self {
            identities: Mutex::new(vec![
                SshIdentity {
                    name: String::from("work-github"),
                    provider: String::from("github"),
                    email: String::from("dev@acme.example"),
                    active: true,
                },
                SshIdentity {
                    name: String::from("personal-gitlab"),
                    provider: String::from("gitlab"),
                    email: String::from("me@personal.example"),
                    active: false,
                },
                SshIdentity {
                    name: String::from("staging-bastion"),
                    provider: String::from("ssh"),
                    email: String::from("ops@staging.example"),
                    active: false,
                },
            ]),
        }
    }
}

// -----------------------------------------------------------------------------
// 2. Unified `#[action]` Definitions Shared Across CLI & TUI (RFC-0002 §4.5)
// -----------------------------------------------------------------------------

/// List registered SSH identities.
///
/// Queries the shared `IdentityStore` and returns all registered SSH identities,
/// optionally filtered by hosting provider.
#[action(
    id = "identity.list",
    cli = "list",
    aliases = ["ls"],
)]
pub async fn list_identities(
    ctx: &AppContext,
    /// Filter identities by provider name (e.g., github, gitlab, ssh)
    #[arg(long, short)]
    provider: Option<String>,
) -> Result<IdentityList, AppError> {
    tokio::task::yield_now().await;
    let store = ctx.require_service::<IdentityStore>()?;
    let guard = store
        .identities
        .lock()
        .map_err(|_| AppError::external("identity store lock poisoned"))?;
    let items = guard
        .iter()
        .filter(|id| provider.as_deref().is_none_or(|p| id.provider == p))
        .cloned()
        .collect();
    Ok(IdentityList(items))
}

fn validate_create_identity(input: &CreateIdentityInput) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();
    if input.name.trim().is_empty() {
        errors.add("name", "must not be empty");
    } else if input.name.contains(' ') {
        errors.add("name", "must not contain spaces");
    }
    if input.provider.trim().is_empty() {
        errors.add("provider", "must not be empty");
    }
    if !input.email.contains('@') {
        errors.add("email", "must be a valid email address containing '@'");
    }
    errors.into_result()
}

/// Create and register a new SSH identity.
#[action(
    id = "identity.create",
    cli = "identity create",
    aliases = ["new"],
    validate = validate_create_identity,
)]
pub async fn create_identity(
    ctx: &AppContext,
    /// Unique identity name (for example `ci-bot`)
    #[arg(long)]
    name: String,
    /// Hosting provider name (for example `github` or `gitlab`)
    #[arg(long, default_value = "github")]
    provider: String,
    /// Commit author email associated with this SSH identity
    #[arg(long)]
    email: String,
) -> Result<SshIdentity, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    let mut guard = store
        .identities
        .lock()
        .map_err(|_| AppError::external("identity store lock poisoned"))?;
    if guard.iter().any(|existing| existing.name == name) {
        return Err(AppError::conflict(format!(
            "identity `{name}` already exists"
        )));
    }
    let identity = SshIdentity {
        name,
        provider,
        email,
        active: false,
    };
    guard.push(identity.clone());
    Ok(identity)
}

/// Activate an SSH identity by name.
#[action(
    id = "identity.activate",
    cli = "activate",
    aliases = ["use"],
)]
pub async fn activate_identity(
    ctx: &AppContext,
    /// Name of the SSH identity to activate
    name: String,
) -> Result<SshIdentity, AppError> {
    tokio::task::yield_now().await;
    let store = ctx.require_service::<IdentityStore>()?;
    let mut guard = store
        .identities
        .lock()
        .map_err(|_| AppError::external("identity store lock poisoned"))?;

    if !guard.iter().any(|item| item.name == name) {
        return Err(AppError::not_found(format!("identity `{name}`")));
    }

    let mut activated = None;
    for item in guard.iter_mut() {
        item.active = item.name == name;
        if item.active {
            activated = Some(item.clone());
        }
    }

    activated.ok_or_else(|| AppError::not_found(format!("identity `{name}`")))
}

/// Delete an SSH identity by name.
#[action(
    id = "identity.delete",
    cli = "identity delete",
    aliases = ["rm"],
)]
pub async fn delete_identity(
    ctx: &AppContext,
    /// Name of the SSH identity to delete
    name: String,
) -> Result<DeletedIdentity, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    let mut guard = store
        .identities
        .lock()
        .map_err(|_| AppError::external("identity store lock poisoned"))?;
    let before = guard.len();
    guard.retain(|item| item.name != name);
    if guard.len() == before {
        return Err(AppError::not_found(format!("identity `{name}`")));
    }
    Ok(DeletedIdentity { name })
}

/// TUI-only action refreshing local SSH agent summary (not exposed as a CLI command).
#[action(id = "tui.refresh_agent_status")]
pub async fn refresh_agent_status(ctx: &AppContext) -> Result<AgentStatus, AppError> {
    let store = ctx.require_service::<IdentityStore>()?;
    let guard = store
        .identities
        .lock()
        .map_err(|_| AppError::external("identity store lock poisoned"))?;
    let active_name = guard
        .iter()
        .find(|item| item.active)
        .map(|item| item.name.clone());
    Ok(AgentStatus {
        loaded_keys: guard.len(),
        active_name,
    })
}

// -----------------------------------------------------------------------------
// 3. Interactive TUI Components Powered by `ctx.dispatch::<A>` (RFC-0002 §6.2)
// -----------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum UiCommand {
    SelectNext,
    SelectPrev,
    ActivateSelected,
    DeleteSelected,
    Refresh,
}

fn build_keymap() -> Keymap<UiCommand> {
    Keymap::new()
        .bind("j", UiCommand::SelectNext)
        .bind("down", UiCommand::SelectNext)
        .bind("k", UiCommand::SelectPrev)
        .bind("up", UiCommand::SelectPrev)
        .bind("enter", UiCommand::ActivateSelected)
        .bind("a", UiCommand::ActivateSelected)
        .bind("d", UiCommand::DeleteSelected)
        .bind("r", UiCommand::Refresh)
}

#[component]
fn StatusBanner(title: SharedStr, detail: SharedStr, is_error: bool) -> UiNode {
    let title_style = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD);
    let detail_style = if is_error {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Green)
    };
    ui! {
        Row(spacing: 2, constraint: Constraint::Length(1)) {
            TextNode(title, style: title_style, constraint: Constraint::Fill(1))
            TextNode(detail, style: detail_style, constraint: Constraint::Length(34))
        }
    }
}

#[component]
fn IdentityRow(
    name: SharedStr,
    provider: SharedStr,
    email: SharedStr,
    active: bool,
    selected: bool,
) -> UiNode {
    let cursor = if selected { ">" } else { " " };
    let active_mark = if active { "*" } else { " " };
    let line = format!("{cursor} [{active_mark}] {name:<18} ({provider:<6})  {email}");
    let style = if selected {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else if active {
        Style::default().fg(Color::Green)
    } else {
        Style::default()
    };
    ui! {
        TextNode(line, style: style, constraint: Constraint::Length(1))
    }
}

enum NyshMsg {
    IdentitiesLoaded(Result<IdentityList, AppError>),
    IdentityActivated(Result<SshIdentity, AppError>),
    IdentityDeleted(Result<DeletedIdentity, AppError>),
    AgentRefreshed(Result<AgentStatus, AppError>),
}

struct NyshApp {
    identities: Vec<SshIdentity>,
    selected: usize,
    status: String,
    is_error: bool,
    agent_summary: String,
    keymap: Keymap<UiCommand>,
}

impl Component for NyshApp {
    type Props = ();
    type Message = NyshMsg;

    fn create(_props: &Self::Props, ctx: &mut ComponentContext<Self>) -> Self {
        // Dispatch both shared and TUI-only actions immediately on mount.
        ctx.dispatch::<ListIdentities>(
            ListIdentitiesInput { provider: None },
            NyshMsg::IdentitiesLoaded,
        );
        ctx.dispatch::<RefreshAgentStatus>(RefreshAgentStatusInput, NyshMsg::AgentRefreshed);

        Self {
            identities: Vec::new(),
            selected: 0,
            status: String::from("Loading identities..."),
            is_error: false,
            agent_summary: String::from("agent: syncing..."),
            keymap: build_keymap(),
        }
    }

    fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            NyshMsg::IdentitiesLoaded(Ok(IdentityList(items))) => {
                self.identities = items;
                if self.selected >= self.identities.len() {
                    self.selected = self.identities.len().saturating_sub(1);
                }
                self.status = format!("Loaded {} identities", self.identities.len());
                self.is_error = false;
                ShouldRender::Yes
            }
            NyshMsg::IdentitiesLoaded(Err(err)) => {
                self.status = format!("Load failed: {err}");
                self.is_error = true;
                ShouldRender::Yes
            }
            NyshMsg::IdentityActivated(Ok(activated)) => {
                self.status = format!("Activated `{}`", activated.name);
                self.is_error = false;
                ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::IdentitiesLoaded,
                );
                ctx.dispatch::<RefreshAgentStatus>(
                    RefreshAgentStatusInput,
                    NyshMsg::AgentRefreshed,
                );
                ShouldRender::Yes
            }
            NyshMsg::IdentityActivated(Err(err)) => {
                self.status = format!("Activate failed: {err}");
                self.is_error = true;
                ShouldRender::Yes
            }
            NyshMsg::IdentityDeleted(Ok(deleted)) => {
                self.status = format!("Deleted `{}`", deleted.name);
                self.is_error = false;
                ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::IdentitiesLoaded,
                );
                ctx.dispatch::<RefreshAgentStatus>(
                    RefreshAgentStatusInput,
                    NyshMsg::AgentRefreshed,
                );
                ShouldRender::Yes
            }
            NyshMsg::IdentityDeleted(Err(err)) => {
                self.status = format!("Delete failed: {err}");
                self.is_error = true;
                ShouldRender::Yes
            }
            NyshMsg::AgentRefreshed(Ok(status)) => {
                let active = status.active_name.as_deref().unwrap_or("none");
                self.agent_summary = format!("keys: {} | active: {active}", status.loaded_keys);
                ShouldRender::Yes
            }
            NyshMsg::AgentRefreshed(Err(err)) => {
                self.agent_summary = format!("agent error: {err}");
                ShouldRender::Yes
            }
        }
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        _phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        let UiEvent::Key(key) = event else {
            return EventPropagation::Continue;
        };
        let Some(&cmd) = self
            .keymap
            .resolve_key_event(key, KeyResolveContext::default())
        else {
            return EventPropagation::Continue;
        };

        match cmd {
            UiCommand::SelectNext => {
                if !self.identities.is_empty() {
                    self.selected = (self.selected + 1) % self.identities.len();
                    ctx.invalidate();
                }
            }
            UiCommand::SelectPrev => {
                if !self.identities.is_empty() {
                    self.selected = if self.selected == 0 {
                        self.identities.len() - 1
                    } else {
                        self.selected - 1
                    };
                    ctx.invalidate();
                }
            }
            UiCommand::ActivateSelected => {
                if let Some(item) = self.identities.get(self.selected) {
                    let name = item.name.clone();
                    self.status = format!("Activating `{name}`...");
                    self.is_error = false;
                    ctx.dispatch::<ActivateIdentity>(
                        ActivateIdentityInput { name },
                        NyshMsg::IdentityActivated,
                    );
                    ctx.invalidate();
                }
            }
            UiCommand::DeleteSelected => {
                if let Some(item) = self.identities.get(self.selected) {
                    let name = item.name.clone();
                    self.status = format!("Deleting `{name}`...");
                    self.is_error = false;
                    ctx.dispatch::<DeleteIdentity>(
                        DeleteIdentityInput { name },
                        NyshMsg::IdentityDeleted,
                    );
                    ctx.invalidate();
                }
            }
            UiCommand::Refresh => {
                self.status = String::from("Refreshing...");
                self.is_error = false;
                ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::IdentitiesLoaded,
                );
                ctx.dispatch::<RefreshAgentStatus>(
                    RefreshAgentStatusInput,
                    NyshMsg::AgentRefreshed,
                );
                ctx.invalidate();
            }
        }

        EventPropagation::Stop
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        let footer = "Keys: [j/k] Select  [Enter/a] Activate  [d] Delete  [r] Refresh  [q] Quit";
        let footer_style = Style::default().fg(Color::DarkGray);

        ui! {
            Column(spacing: 1, padding: Padding::all(1)) {
                Row(constraint: Constraint::Length(1)) {
                    StatusBanner(
                        title: "Nyrui M5 - Dual CLI/TUI Identity Manager",
                        detail: self.agent_summary.clone(),
                        is_error: false,
                    )
                }
                Column(spacing: 0, constraint: Constraint::Fill(1)) {
                    if self.identities.is_empty() {
                        TextNode("(no identities registered)", constraint: Constraint::Length(1))
                    } else {
                        for (idx, item) in self.identities.iter().enumerate() {
                            Row(key: item.name.clone(), constraint: Constraint::Length(1)) {
                                IdentityRow(
                                    name: item.name.clone(),
                                    provider: item.provider.clone(),
                                    email: item.email.clone(),
                                    active: item.active,
                                    selected: idx == self.selected,
                                )
                            }
                        }
                    }
                }
                TextNode(
                    format!("Status: {}", self.status),
                    style: if self.is_error {
                        Style::default().fg(Color::Red)
                    } else {
                        Style::default().fg(Color::White)
                    },
                    constraint: Constraint::Length(1),
                )
                TextNode(footer, style: footer_style, constraint: Constraint::Length(1))
            }
        }
    }
}

fn nysh_root_node() -> UiNode {
    UiNode::Component(ComponentDescriptor::of::<NyshApp>(
        (),
        NodeKey::Explicit(Key::from("nysh_app")),
    ))
}

// -----------------------------------------------------------------------------
// 4. TUI Runner (Interactive Crossterm Loop + Headless `--verify-tui` Check)
// -----------------------------------------------------------------------------

async fn run_tui_mode(launch: TuiLaunchContext) -> Result<ExitCode, AppError> {
    if launch.matches().get_flag("verify-tui") {
        return run_headless_tui_verification(launch).await;
    }

    let mut guard = TerminalGuard::enter()
        .map_err(|err| AppError::external(err).with_context("entering interactive TUI"))?;
    let renderer = RatatuiRenderer::new();
    let (mut runtime, root) = launch.boot_runtime(nysh_root_node());
    let mut needs_draw = true;

    loop {
        if runtime.is_dirty() {
            runtime.flush();
            needs_draw = true;
        }
        if needs_draw {
            renderer
                .render_frame(guard.terminal_mut(), &mut runtime, root)
                .map_err(|err| AppError::external(err).with_context("rendering TUI frame"))?;
            needs_draw = false;
        }

        if crossterm::event::poll(Duration::from_millis(16))
            .map_err(|err| AppError::external(err).with_context("polling terminal events"))?
        {
            let raw = crossterm::event::read()
                .map_err(|err| AppError::external(err).with_context("reading terminal event"))?;
            if let Some(ui_event) = UiEvent::from_crossterm(raw) {
                if let UiEvent::Key(key) = ui_event
                    && ((key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL))
                        || (key.code == KeyCode::Char('q') && key.modifiers.is_empty()))
                {
                    break;
                }
                let is_resize = matches!(ui_event, UiEvent::Resize { .. });
                runtime.dispatch_event(root, Some(root), &[], &ui_event);
                if is_resize || runtime.is_dirty() {
                    needs_draw = true;
                }
            }
        } else {
            tokio::task::yield_now().await;
        }
    }

    guard
        .restore()
        .map_err(|err| AppError::external(err).with_context("restoring terminal"))?;
    Ok(ExitCode::SUCCESS)
}

async fn run_headless_tui_verification(launch: TuiLaunchContext) -> Result<ExitCode, AppError> {
    let (mut runtime, root) = launch.boot_runtime(nysh_root_node());
    let renderer = RatatuiRenderer::new();

    // Drain initial `ctx.dispatch::<ListIdentities>` and `ctx.dispatch::<RefreshAgentStatus>`.
    drain_async_round(&mut runtime).await;
    let initial_buf = renderer
        .render_to_buffer(&mut runtime, root, 80, 12)
        .map_err(|err| AppError::external(err).with_context("rendering initial TUI frame"))?;
    let initial_frame = buffer_to_string(&initial_buf);
    assert!(
        initial_frame.contains("work-github") && initial_frame.contains("personal-gitlab"),
        "expected seeded identities in initial TUI frame:\n{initial_frame}"
    );
    assert!(
        initial_frame.contains("active: work-github"),
        "expected active work-github in agent banner:\n{initial_frame}"
    );

    // Move selection down (`j`) to `personal-gitlab` and activate (`Enter`) via `ctx.dispatch`.
    let down_event = UiEvent::Key(nyrui_core::events::KeyEvent::new(
        KeyCode::Char('j'),
        KeyModifiers::NONE,
    ));
    runtime.dispatch_event(root, Some(root), &[], &down_event);
    runtime.flush();

    let enter_event = UiEvent::Key(nyrui_core::events::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    runtime.dispatch_event(root, Some(root), &[], &enter_event);
    runtime.flush();

    // Allow ActivateIdentity -> follow-up ListIdentities + RefreshAgentStatus to complete.
    drain_async_round(&mut runtime).await;
    drain_async_round(&mut runtime).await;

    let updated_buf = renderer
        .render_to_buffer(&mut runtime, root, 80, 12)
        .map_err(|err| AppError::external(err).with_context("rendering updated TUI frame"))?;
    let updated_frame = buffer_to_string(&updated_buf);
    assert!(
        updated_frame.contains("active: personal-gitlab"),
        "expected personal-gitlab to be active after ctx.dispatch::<ActivateIdentity>:\n{updated_frame}"
    );

    println!("{updated_frame}");
    println!("TUI headless dispatch verification passed.");
    Ok(ExitCode::SUCCESS)
}

async fn drain_async_round(runtime: &mut nyrui_core::runtime::Runtime) {
    for _ in 0..40 {
        if !runtime.ui_receiver.is_empty() {
            runtime.flush();
            tokio::task::yield_now().await;
        } else {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    runtime.flush();
}

// -----------------------------------------------------------------------------
// 5. Dual-Mode Binary Entrypoint (RFC-0002 §6.1 & §6.2)
// -----------------------------------------------------------------------------

#[tokio::main]
async fn main() -> ExitCode {
    let ctx = AppContext::new().with_service(IdentityStore::seeded());

    Application::new("m5_dual_cli_tui", ctx)
        .version(env!("CARGO_PKG_VERSION"))
        .about("Nyrui M5 dual-interface SSH identity manager (Headless CLI + Interactive TUI)")
        .group_about(&["identity"], "Create or remove SSH identities")
        .register_cli_action::<ListIdentities>()
        .register_cli_action::<CreateIdentity>()
        .register_cli_action::<ActivateIdentity>()
        .register_cli_action::<DeleteIdentity>()
        .register_action::<RefreshAgentStatus>()
        .configure_command(|cmd| {
            cmd.arg(
                clap::Arg::new("verify-tui")
                    .long("verify-tui")
                    .help("Verify TUI mode and ctx.dispatch on Ratatui TestBackend without a TTY")
                    .action(clap::ArgAction::SetTrue),
            )
        })
        .tui_runner(run_tui_mode)
        .run()
        .await
}
