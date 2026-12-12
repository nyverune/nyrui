//! Dual-interface application bootstrap and mode router (**RFC-0002 §6.1 & §6.2**).
//!
//! [`Application`] wires shared services ([`AppContext`]), CLI-exposed [`CliAction`]s,
//! TUI-only [`Action`]s, and an interactive TUI entrypoint into a single binary entrypoint.
//!
//! At startup (`Application::run`), `std::env::args_os()` is inspected **before** any
//! terminal or component-arena initialization:
//! - If a registered CLI subcommand, `--help`, `--version`, or invalid CLI usage is passed,
//!   [`CliAdapter`] handles the invocation headlessly and returns the mapped [`ExitCode`]
//!   without ever entering raw mode, entering the alternate screen, or allocating a
//!   [`Runtime`].
//! - If invoked with no subcommand (or only TUI-compatible flags configured on the root
//!   command), `Application` boots interactive TUI mode with the shared [`AppContext`].

use crate::action::CliAction;
use crate::adapter::{CliAdapter, CliOutcome, write_app_error};
use crate::registry::{CliRegistry, RegistryError};
use nyrui_core::action::{Action, AppContext, AppError, ErrorKind};
use nyrui_core::events::{KeyCode, KeyModifiers, UiEvent, is_editing_text};
use nyrui_core::id::NodeId;
use nyrui_core::layout::Column;
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::renderer::{RatatuiRenderer, TerminalGuard};
use nyrui_core::runtime::Runtime;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::io::{self, IsTerminal};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

type BoxedTuiFuture = Pin<Box<dyn Future<Output = Result<ExitCode, AppError>>>>;
type TuiRootFactory = Box<dyn FnOnce(&Arc<AppContext>) -> UiNode>;
type TuiRunnerFn = Box<dyn FnOnce(TuiLaunchContext) -> BoxedTuiFuture>;
type CommandCustomizer = Box<dyn FnOnce(clap::Command) -> clap::Command>;

enum TuiEntrypoint {
    Root(TuiRootFactory),
    Runner(TuiRunnerFn),
}

/// Context handed to a custom [`Application::tui_runner`] when interactive TUI mode is
/// selected (**RFC-0002 §6.2**).
///
/// Provides access to the shared [`AppContext`], root [`clap::ArgMatches`] (for any
/// TUI-compatible flags such as `--theme`), and a convenience helper for mounting a root
/// [`UiNode`] into a fresh [`Runtime`].
pub struct TuiLaunchContext {
    ctx: Arc<AppContext>,
    matches: clap::ArgMatches,
}

impl fmt::Debug for TuiLaunchContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TuiLaunchContext")
            .field("ctx", &self.ctx)
            .field("matches", &self.matches)
            .finish()
    }
}

impl TuiLaunchContext {
    /// Returns a shared handle to the application's [`AppContext`].
    #[inline]
    #[must_use]
    pub const fn context(&self) -> &Arc<AppContext> {
        &self.ctx
    }

    /// Consumes this launch context and returns the shared [`Arc<AppContext>`].
    #[inline]
    #[must_use]
    pub fn into_context(self) -> Arc<AppContext> {
        self.ctx
    }

    /// Returns the root [`clap::ArgMatches`] parsed at startup (carrying any TUI-compatible
    /// flags registered via [`Application::configure_command`]).
    #[inline]
    #[must_use]
    pub const fn matches(&self) -> &clap::ArgMatches {
        &self.matches
    }

    /// Allocates a fresh [`Runtime`] bound to the shared [`Arc<AppContext>`] and mounts
    /// `root` as the root component in its arena.
    #[must_use]
    pub fn boot_runtime(&self, root: UiNode) -> (Runtime, NodeId) {
        let mut runtime = Runtime::new().with_app_context(self.ctx.clone());
        let root_id = runtime.mount_root(ui_node_to_descriptor(root));
        (runtime, root_id)
    }
}

/// Dual-interface application builder and runtime mode router (**RFC-0002 §6.1 & §6.2**).
///
/// # Example
///
/// ```rust,no_run
/// use nyrui_cli::Application;
/// use nyrui_core::action::AppContext;
/// use nyrui_core::node::UiNode;
///
/// # async fn example() -> std::process::ExitCode {
/// let ctx = AppContext::new();
///
/// Application::new("nysh", ctx)
///     .version(env!("CARGO_PKG_VERSION"))
///     .about("SSH identity manager")
///     .tui_root(|| UiNode::text("Welcome to nysh"))
///     .run()
///     .await
/// # }
/// ```
pub struct Application {
    name: String,
    version: Option<String>,
    about: Option<String>,
    ctx: Arc<AppContext>,
    cli_registry: CliRegistry,
    tui_action_ids: BTreeSet<&'static str>,
    registration_error: Option<RegistryError>,
    command_customizer: Option<CommandCustomizer>,
    tui_entrypoint: Option<TuiEntrypoint>,
}

impl fmt::Debug for Application {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Application")
            .field("name", &self.name)
            .field("version", &self.version)
            .field("about", &self.about)
            .field("ctx", &self.ctx)
            .field("cli_registry", &self.cli_registry)
            .field("tui_action_ids", &self.tui_action_ids)
            .field("has_tui_entrypoint", &self.tui_entrypoint.is_some())
            .field("registration_error", &self.registration_error)
            .finish()
    }
}

impl Application {
    /// Creates a new [`Application`] named `name` backed by `ctx`.
    #[must_use]
    pub fn new(name: impl Into<String>, ctx: AppContext) -> Self {
        Self::from_arc(name, Arc::new(ctx))
    }

    /// Creates a new [`Application`] named `name` backed by an existing [`Arc<AppContext>`].
    #[must_use]
    pub fn from_arc(name: impl Into<String>, ctx: Arc<AppContext>) -> Self {
        Self {
            name: name.into(),
            version: None,
            about: None,
            ctx,
            cli_registry: CliRegistry::new(),
            tui_action_ids: BTreeSet::new(),
            registration_error: None,
            command_customizer: None,
            tui_entrypoint: None,
        }
    }

    /// Sets the application version displayed by `--version`.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Sets the top-level application description displayed by `--help`.
    #[must_use]
    pub fn about(mut self, about: impl Into<String>) -> Self {
        self.about = Some(about.into());
        self
    }

    /// Registers a [`CliAction`] into the CLI command tree.
    ///
    /// If registration fails (for example due to a duplicate path or alias collision), the
    /// first [`RegistryError`] is retained and reported cleanly when [`Application::run`]
    /// executes. Call [`Application::try_register_cli_action`] or
    /// [`Application::validate_registry`] to inspect registration errors eagerly.
    #[must_use]
    pub fn register_cli_action<A: CliAction>(mut self) -> Self {
        if self.registration_error.is_none()
            && let Err(err) = self.cli_registry.register::<A>()
        {
            self.registration_error = Some(err);
        }
        self
    }

    /// Fallible counterpart to [`Application::register_cli_action`].
    ///
    /// # Errors
    ///
    /// Returns [`RegistryError`] if the action's ID, path, or aliases are invalid or collide
    /// with an existing registration.
    pub fn try_register_cli_action<A: CliAction>(mut self) -> Result<Self, RegistryError> {
        self.cli_registry.register::<A>()?;
        Ok(self)
    }

    /// Registers a TUI-only [`Action`] that is **not** exposed as a CLI subcommand
    /// (**RFC-0002 §6.1**).
    #[must_use]
    pub fn register_action<A: Action>(mut self) -> Self {
        self.tui_action_ids.insert(A::ID);
        self
    }

    /// Sets the `--help` description for an intermediate CLI command group (for example
    /// `&["identity"]`).
    #[must_use]
    pub fn group_about(mut self, path: &'static [&'static str], about: &'static str) -> Self {
        if self.registration_error.is_none()
            && let Err(err) = self.cli_registry.set_group_about(path, about)
        {
            self.registration_error = Some(err);
        }
        self
    }

    /// Sets visible aliases for an intermediate CLI command group (for example `&["identity"]`
    /// with `&["id"]`).
    #[must_use]
    pub fn group_aliases(
        mut self,
        path: &'static [&'static str],
        aliases: &'static [&'static str],
    ) -> Self {
        if self.registration_error.is_none()
            && let Err(err) = self.cli_registry.set_group_aliases(path, aliases)
        {
            self.registration_error = Some(err);
        }
        self
    }

    /// Customizes the root [`clap::Command`] before parsing (for example to attach
    /// TUI-compatible flags such as `--theme` per **RFC-0002 §6.2**).
    #[must_use]
    pub fn configure_command<F>(mut self, customizer: F) -> Self
    where
        F: FnOnce(clap::Command) -> clap::Command + 'static,
    {
        self.command_customizer = Some(Box::new(customizer));
        self
    }

    /// Configures the root [`UiNode`] factory used when interactive TUI mode boots
    /// (**RFC-0002 §6.1**).
    ///
    /// The `factory` closure is **never** called when a CLI subcommand, `--help`, or
    /// `--version` is invoked.
    #[must_use]
    pub fn tui_root<F>(mut self, factory: F) -> Self
    where
        F: FnOnce() -> UiNode + 'static,
    {
        self.tui_entrypoint = Some(TuiEntrypoint::Root(Box::new(move |_| factory())));
        self
    }

    /// Configures a root [`UiNode`] factory that receives the shared [`Arc<AppContext>`]
    /// when interactive TUI mode boots.
    #[must_use]
    pub fn tui_root_with<F>(mut self, factory: F) -> Self
    where
        F: FnOnce(&Arc<AppContext>) -> UiNode + 'static,
    {
        self.tui_entrypoint = Some(TuiEntrypoint::Root(Box::new(factory)));
        self
    }

    /// Configures a custom asynchronous interactive TUI runner invoked when no CLI
    /// subcommand is passed.
    ///
    /// Useful for applications requiring custom event loops, custom [`TerminalGuard`]
    /// settings, or deterministic headless TUI-mode tests.
    #[must_use]
    pub fn tui_runner<F, Fut>(mut self, runner: F) -> Self
    where
        F: FnOnce(TuiLaunchContext) -> Fut + 'static,
        Fut: Future<Output = Result<ExitCode, AppError>> + 'static,
    {
        self.tui_entrypoint = Some(TuiEntrypoint::Runner(Box::new(move |launch| {
            Box::pin(runner(launch))
        })));
        self
    }

    /// Returns a reference to the shared [`AppContext`].
    #[inline]
    #[must_use]
    pub const fn context(&self) -> &Arc<AppContext> {
        &self.ctx
    }

    /// Returns a reference to the underlying [`CliRegistry`].
    #[inline]
    #[must_use]
    pub const fn cli_registry(&self) -> &CliRegistry {
        &self.cli_registry
    }

    /// Returns the set of registered TUI-only action IDs.
    #[inline]
    #[must_use]
    pub const fn tui_action_ids(&self) -> &BTreeSet<&'static str> {
        &self.tui_action_ids
    }

    /// Validates that no deferred [`RegistryError`] occurred during fluent builder
    /// registration.
    ///
    /// # Errors
    ///
    /// Returns the first [`RegistryError`] encountered during registration.
    pub fn validate_registry(&self) -> Result<(), &RegistryError> {
        match &self.registration_error {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Runs the application by inspecting [`std::env::args_os()`] and routing to either the
    /// headless [`CliAdapter`] or interactive TUI mode (**RFC-0002 §6.1 & §6.2**).
    pub async fn run(self) -> ExitCode {
        let is_terminal = io::stdout().is_terminal();
        let mut stdout = io::stdout();
        let mut stderr = io::stderr();
        self.run_with_args_and_io(std::env::args_os(), is_terminal, &mut stdout, &mut stderr)
            .await
    }

    /// Runs the application with explicit `args` (typically `["bin", ...]`), `is_terminal`,
    /// and custom `stdout`/`stderr` sinks for deterministic headless testing.
    pub async fn run_with_args_and_io<I, T>(
        mut self,
        args: I,
        is_terminal: bool,
        stdout: &mut dyn io::Write,
        stderr: &mut dyn io::Write,
    ) -> ExitCode
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        if let Some(reg_err) = self.registration_error {
            let app_err = AppError::external(reg_err).with_context("building CLI command tree");
            let _ = write_app_error(&app_err, stderr);
            return app_err.to_exit_code();
        }

        let command = self.build_root_command();
        let help_fallback = command.clone();

        match CliAdapter::run_with_io(
            &self.cli_registry,
            command,
            &self.ctx,
            args,
            is_terminal,
            stdout,
            stderr,
        )
        .await
        {
            CliOutcome::Exited(code) => ExitCode::from(code),
            CliOutcome::FallbackToTui(matches) => {
                self.boot_tui(matches, help_fallback, stderr).await
            }
        }
    }

    fn build_root_command(&mut self) -> clap::Command {
        let mut cmd = clap::Command::new(self.name.clone());
        if let Some(version) = &self.version {
            cmd = cmd.version(version.clone());
        }
        if let Some(about) = &self.about {
            cmd = cmd.about(about.clone());
        }
        cmd = self.cli_registry.augment_command(cmd);
        if let Some(customizer) = self.command_customizer.take() {
            cmd = customizer(cmd);
        }
        cmd
    }

    async fn boot_tui(
        self,
        matches: clap::ArgMatches,
        mut root_command: clap::Command,
        stderr: &mut dyn io::Write,
    ) -> ExitCode {
        match self.tui_entrypoint {
            Some(TuiEntrypoint::Runner(runner)) => {
                let launch = TuiLaunchContext {
                    ctx: self.ctx,
                    matches,
                };
                match runner(launch).await {
                    Ok(code) => code,
                    Err(err) => {
                        let _ = write_app_error(&err, stderr);
                        err.to_exit_code()
                    }
                }
            }
            Some(TuiEntrypoint::Root(factory)) => {
                let root_node = factory(&self.ctx);
                match run_default_tui_loop(root_node, self.ctx).await {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(io_err) => {
                        let err =
                            AppError::external(io_err).with_context("running interactive TUI");
                        let _ = write_app_error(&err, stderr);
                        err.to_exit_code()
                    }
                }
            }
            None => {
                // CLI-only application invoked without a subcommand: show usage and exit EX_USAGE.
                let usage = root_command.render_help().to_string();
                let _ = stderr.write_all(usage.as_bytes());
                let _ = stderr.flush();
                ExitCode::from(ErrorKind::EXIT_CODE_USAGE)
            }
        }
    }
}

/// Converts any root [`UiNode`] into a [`ComponentDescriptor`] mountable via
/// [`Runtime::mount_root`].
fn ui_node_to_descriptor(node: UiNode) -> ComponentDescriptor {
    match node {
        UiNode::Component(desc) => desc,
        UiNode::Text(text) => text.into_descriptor(),
        UiNode::Layout(layout) => ComponentDescriptor::from_layout(*layout),
        UiNode::Fragment(children) => {
            let mut col = Column::new();
            for child in children {
                col = col.child(child);
            }
            col.into_descriptor()
        }
        UiNode::Empty => Column::new().into_descriptor(),
    }
}

/// Default interactive TUI event loop backing [`Application::tui_root`].
///
/// Enters raw mode and the alternate screen via [`TerminalGuard`], mounts the root UI node
/// into a fresh [`Runtime`] bound to the shared [`AppContext`], renders frames with
/// [`RatatuiRenderer`], drains asynchronous `ctx.dispatch` / `ctx.spawn` messages, and
/// dispatches terminal events until `Ctrl+C` or unmodified `q` (when not editing text) is
/// pressed.
async fn run_default_tui_loop(root_node: UiNode, app_ctx: Arc<AppContext>) -> io::Result<()> {
    let mut guard = TerminalGuard::enter()?;
    let renderer = RatatuiRenderer::new();
    let mut runtime = Runtime::new().with_app_context(app_ctx);
    let root = runtime.mount_root(ui_node_to_descriptor(root_node));
    let mut needs_draw = true;

    loop {
        if runtime.is_dirty() {
            runtime.flush();
            needs_draw = true;
        }
        if needs_draw {
            renderer.render_frame(guard.terminal_mut(), &mut runtime, root)?;
            needs_draw = false;
        }

        if crossterm::event::poll(Duration::from_millis(16))? {
            let raw = crossterm::event::read()?;
            if let Some(ui_event) = UiEvent::from_crossterm(raw) {
                if should_quit_on_event(&ui_event, &runtime) {
                    break;
                }
                let is_resize = matches!(ui_event, UiEvent::Resize { .. });
                runtime.dispatch_event(root, runtime.focus.active_focus(), &[], &ui_event);
                if is_resize || runtime.is_dirty() {
                    needs_draw = true;
                }
            }
        } else {
            tokio::task::yield_now().await;
        }
    }

    guard.restore()
}

fn should_quit_on_event(event: &UiEvent, runtime: &Runtime) -> bool {
    let UiEvent::Key(key) = event else {
        return false;
    };
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
        return true;
    }
    key.code == KeyCode::Char('q')
        && key.modifiers.is_empty()
        && !is_editing_text(&runtime.arena, runtime.focus.active_focus())
}
