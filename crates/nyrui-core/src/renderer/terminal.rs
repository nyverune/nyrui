//! RAII terminal lifecycle guard and panic-safe terminal restoration.
//!
//! Manages interactive terminal sessions backed by [`CrosstermBackend`]:
//! - Enables raw mode, enters the alternate screen buffer, and hides the cursor on entry.
//! - Installs an idempotent process-global panic hook (via [`std::sync::Once`]) that restores
//!   raw mode, exits the alternate screen, and shows the cursor *before* chaining to the previous
//!   panic hook so panic messages and backtraces render cleanly on the normal screen.
//! - Automatically restores terminal state on [`Drop`] or explicit [`TerminalGuard::restore`].

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::{Terminal, TerminalOptions, Viewport};
use std::fmt;
use std::io::{self, Write};
use std::ops::{Deref, DerefMut};
use std::panic;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Process-global refcounts of active interactive guards registered with the panic hook.
static ACTIVE_RAW_MODE_GUARDS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_ALT_SCREEN_GUARDS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_HIDDEN_CURSOR_GUARDS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_BRACKETED_PASTE_GUARDS: AtomicUsize = AtomicUsize::new(0);

static PANIC_HOOK_ONCE: Once = Once::new();
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

/// Configuration options controlling which terminal modes and viewport [`TerminalGuard`] manages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalGuardConfig {
    /// Enable raw mode on entry and disable it on restore/drop/panic.
    pub raw_mode: bool,
    /// Enter the alternate screen on entry and leave it on restore/drop/panic.
    pub alternate_screen: bool,
    /// Hide the cursor on entry and show it again on restore/drop/panic.
    pub hide_cursor: bool,
    /// Enable terminal bracketed paste (`\x1b[?2004h`) on entry and disable on restore/drop/panic.
    pub bracketed_paste: bool,
    /// Register the process-global panic hook to restore stdout/raw mode on panic.
    pub install_panic_hook: bool,
    /// Ratatui [`Viewport`] mode for the underlying [`Terminal`] (defaults to [`Viewport::Fullscreen`]).
    pub viewport: Viewport,
}

impl Default for TerminalGuardConfig {
    #[inline]
    fn default() -> Self {
        Self::interactive()
    }
}

impl TerminalGuardConfig {
    /// Full interactive terminal configuration: raw mode, alternate screen, hidden cursor,
    /// process-global panic hook, and [`Viewport::Fullscreen`].
    #[inline]
    #[must_use]
    pub const fn interactive() -> Self {
        Self {
            raw_mode: true,
            alternate_screen: true,
            hide_cursor: true,
            bracketed_paste: true,
            install_panic_hook: true,
            viewport: Viewport::Fullscreen,
        }
    }

    /// Configures whether raw mode should be enabled and restored.
    #[inline]
    #[must_use]
    pub const fn raw_mode(mut self, enabled: bool) -> Self {
        self.raw_mode = enabled;
        self
    }

    /// Configures whether the alternate screen buffer should be entered and left.
    #[inline]
    #[must_use]
    pub const fn alternate_screen(mut self, enabled: bool) -> Self {
        self.alternate_screen = enabled;
        self
    }

    /// Configures whether the terminal cursor should be hidden and restored.
    #[inline]
    #[must_use]
    pub const fn hide_cursor(mut self, enabled: bool) -> Self {
        self.hide_cursor = enabled;
        self
    }

    /// Configures whether terminal bracketed paste mode should be enabled and restored.
    #[inline]
    #[must_use]
    pub const fn bracketed_paste(mut self, enabled: bool) -> Self {
        self.bracketed_paste = enabled;
        self
    }

    /// Configures whether the panic hook should be installed and wired to this guard.
    #[inline]
    #[must_use]
    pub const fn install_panic_hook(mut self, enabled: bool) -> Self {
        self.install_panic_hook = enabled;
        self
    }

    /// Configures the Ratatui [`Viewport`] for the underlying [`Terminal`].
    #[inline]
    #[must_use]
    pub const fn viewport(mut self, viewport: Viewport) -> Self {
        self.viewport = viewport;
        self
    }
}

/// Installs the process-global Nyrui panic hook once (idempotent across repeated calls).
///
/// Whenever a panic occurs while at least one interactive [`TerminalGuard`] is active, the hook
/// restores cursor visibility, leaves the alternate screen, and disables raw mode on stdout
/// *before* forwarding to the previously registered panic hook.
pub fn install_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |panic_info| {
            restore_active_stdout_on_panic();
            previous(panic_info);
        }));
        PANIC_HOOK_INSTALLED.store(true, Ordering::SeqCst);
    });
}

/// Returns `true` if [`install_panic_hook`] has installed the process-global terminal panic hook.
#[inline]
#[must_use]
pub fn is_panic_hook_installed() -> bool {
    PANIC_HOOK_INSTALLED.load(Ordering::SeqCst)
}

/// Restores any active interactive terminal modes registered with the panic hook on `io::stdout()`.
///
/// Errors are intentionally ignored because this runs inside the panic hook where panicking again
/// would abort the process.
fn restore_active_stdout_on_panic() {
    let restore_cursor = ACTIVE_HIDDEN_CURSOR_GUARDS.load(Ordering::SeqCst) > 0;
    let restore_alt = ACTIVE_ALT_SCREEN_GUARDS.load(Ordering::SeqCst) > 0;
    let restore_paste = ACTIVE_BRACKETED_PASTE_GUARDS.load(Ordering::SeqCst) > 0;
    let restore_raw = ACTIVE_RAW_MODE_GUARDS.load(Ordering::SeqCst) > 0;

    if restore_cursor || restore_alt || restore_paste {
        let mut stdout = io::stdout();
        let _ = restore_writer_modes(&mut stdout, restore_alt, restore_cursor, restore_paste);
    }

    if restore_raw {
        let _ = disable_raw_mode();
    }
}

/// RAII guard owning an interactive Ratatui [`Terminal`] backed by [`CrosstermBackend`].
///
/// On creation, configures raw mode, alternate screen, cursor visibility, and the panic hook
/// according to [`TerminalGuardConfig`]. On [`Drop`] (normal scope exit or stack unwinding) or
/// explicit [`TerminalGuard::restore`], cleanly reverses every enabled mode so the user's shell
/// is never left corrupted.
///
/// Implements [`Deref`] and [`DerefMut`] to [`Terminal`] (backed by [`CrosstermBackend`]) so callers can
/// invoke [`Terminal::draw`], [`Terminal::size`], and other Ratatui methods directly on the guard.
pub struct TerminalGuard<W: Write = io::Stdout> {
    terminal: Terminal<CrosstermBackend<W>>,
    config: TerminalGuardConfig,
    registered_panic_hook: bool,
    restored: bool,
}

impl TerminalGuard<io::Stdout> {
    /// Enters interactive terminal mode on [`io::stdout`] using [`TerminalGuardConfig::interactive`]:
    /// enables raw mode, enters the alternate screen, hides the cursor, and installs the panic hook.
    ///
    /// # Errors
    ///
    /// Returns any [`io::Error`] encountered while configuring raw mode, writing terminal escape
    /// sequences, or initializing the Ratatui [`Terminal`]. If a step fails partway through setup,
    /// any previously enabled modes are rolled back automatically.
    pub fn enter() -> io::Result<Self> {
        Self::enter_with_config(TerminalGuardConfig::interactive())
    }

    /// Enters interactive terminal mode on [`io::stdout`] using a custom [`TerminalGuardConfig`].
    ///
    /// # Errors
    ///
    /// Returns any [`io::Error`] encountered during terminal initialization, rolling back any
    /// partially applied modes before returning `Err`.
    pub fn enter_with_config(config: TerminalGuardConfig) -> io::Result<Self> {
        Self::with_writer(io::stdout(), config)
    }
}

impl<W: Write> TerminalGuard<W> {
    /// Initializes a [`TerminalGuard`] wrapping an arbitrary [`Write`] sink (such as
    /// [`io::stdout`], [`io::stderr`], or an in-memory buffer for tests) with `config`.
    ///
    /// # Errors
    ///
    /// Returns any [`io::Error`] encountered during terminal creation, raw mode setup, alternate
    /// screen entry, or cursor hiding. Any modes enabled before the failure are rolled back cleanly.
    pub fn with_writer(writer: W, config: TerminalGuardConfig) -> io::Result<Self> {
        if config.install_panic_hook {
            install_panic_hook();
        }

        let backend = CrosstermBackend::new(writer);
        let mut terminal = Terminal::with_options(
            backend,
            TerminalOptions {
                viewport: config.viewport.clone(),
            },
        )?;

        let mut raw_enabled = false;
        let mut alt_entered = false;
        let mut cursor_hidden = false;

        if config.raw_mode {
            enable_raw_mode()?;
            raw_enabled = true;
        }

        if config.alternate_screen {
            if let Err(err) = execute!(terminal.backend_mut(), EnterAlternateScreen) {
                rollback_setup(
                    terminal.backend_mut(),
                    raw_enabled,
                    alt_entered,
                    cursor_hidden,
                    false,
                );
                return Err(err);
            }
            alt_entered = true;
        }

        if config.hide_cursor {
            if let Err(err) = execute!(terminal.backend_mut(), Hide) {
                rollback_setup(
                    terminal.backend_mut(),
                    raw_enabled,
                    alt_entered,
                    cursor_hidden,
                    false,
                );
                return Err(err);
            }
            cursor_hidden = true;
        }

        if config.bracketed_paste {
            if let Err(err) = execute!(terminal.backend_mut(), EnableBracketedPaste) {
                rollback_setup(
                    terminal.backend_mut(),
                    raw_enabled,
                    alt_entered,
                    cursor_hidden,
                    false,
                );
                return Err(err);
            }
        }

        let registered_panic_hook = config.install_panic_hook;
        if registered_panic_hook {
            register_panic_counters(&config);
        }

        Ok(Self {
            terminal,
            config,
            registered_panic_hook,
            restored: false,
        })
    }

    /// Returns a shared reference to the underlying Ratatui [`Terminal`].
    #[inline]
    #[must_use]
    pub const fn terminal(&self) -> &Terminal<CrosstermBackend<W>> {
        &self.terminal
    }

    /// Returns a mutable reference to the underlying Ratatui [`Terminal`].
    #[inline]
    #[must_use]
    pub fn terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<W>> {
        &mut self.terminal
    }

    /// Returns the [`TerminalGuardConfig`] active for this guard.
    #[inline]
    #[must_use]
    pub const fn config(&self) -> &TerminalGuardConfig {
        &self.config
    }

    /// Returns `true` if this guard has already restored terminal state.
    #[inline]
    #[must_use]
    pub const fn is_restored(&self) -> bool {
        self.restored
    }

    /// Consumes the guard and explicitly restores all configured terminal modes, returning any
    /// [`io::Error`] encountered during cleanup.
    ///
    /// Subsequent [`Drop`] execution becomes a no-op so terminal modes are never restored twice.
    ///
    /// # Errors
    ///
    /// Returns the first [`io::Error`] encountered while restoring cursor visibility, leaving
    /// the alternate screen, flushing output, or disabling raw mode. All remaining cleanup steps
    /// are still attempted before returning the error.
    pub fn restore(mut self) -> io::Result<()> {
        self.restore_inner()
    }

    /// Performs idempotent terminal restoration. Attempts all cleanup steps even if an earlier
    /// step errors, returning the first encountered error.
    fn restore_inner(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        self.restored = true;

        if self.registered_panic_hook {
            unregister_panic_counters(&self.config);
            self.registered_panic_hook = false;
        }

        let mut first_err: Option<io::Error> = None;

        if let Err(err) = restore_writer_modes(
            self.terminal.backend_mut(),
            self.config.alternate_screen,
            self.config.hide_cursor,
            self.config.bracketed_paste,
        ) {
            first_err = Some(err);
        }

        if self.config.raw_mode {
            if let Err(err) = disable_raw_mode() {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }

        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

impl<W: Write> Deref for TerminalGuard<W> {
    type Target = Terminal<CrosstermBackend<W>>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.terminal
    }
}

impl<W: Write> DerefMut for TerminalGuard<W> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.terminal
    }
}

impl<W: Write> Drop for TerminalGuard<W> {
    fn drop(&mut self) {
        let _ = self.restore_inner();
    }
}

impl<W: Write> fmt::Debug for TerminalGuard<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalGuard")
            .field("config", &self.config)
            .field("registered_panic_hook", &self.registered_panic_hook)
            .field("restored", &self.restored)
            .finish_non_exhaustive()
    }
}

/// Restores cursor visibility and alternate screen on `writer`, attempting every requested step
/// and flushing output before returning the first encountered error.
fn restore_writer_modes<W: Write>(
    writer: &mut W,
    leave_alternate_screen: bool,
    show_cursor: bool,
    disable_bracketed_paste: bool,
) -> io::Result<()> {
    let mut first_err: Option<io::Error> = None;

    if disable_bracketed_paste {
        if let Err(err) = execute!(writer, DisableBracketedPaste) {
            first_err = Some(err);
        }
    }

    if show_cursor {
        if let Err(err) = execute!(writer, Show) {
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }

    if leave_alternate_screen {
        if let Err(err) = execute!(writer, LeaveAlternateScreen) {
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }

    if let Err(err) = writer.flush() {
        if first_err.is_none() {
            first_err = Some(err);
        }
    }

    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Best-effort rollback when `TerminalGuard::with_writer` fails mid-initialization.
fn rollback_setup<W: Write>(
    writer: &mut W,
    raw_enabled: bool,
    alt_entered: bool,
    cursor_hidden: bool,
    paste_enabled: bool,
) {
    let _ = restore_writer_modes(writer, alt_entered, cursor_hidden, paste_enabled);
    if raw_enabled {
        let _ = disable_raw_mode();
    }
}

fn register_panic_counters(config: &TerminalGuardConfig) {
    if config.raw_mode {
        ACTIVE_RAW_MODE_GUARDS.fetch_add(1, Ordering::SeqCst);
    }
    if config.alternate_screen {
        ACTIVE_ALT_SCREEN_GUARDS.fetch_add(1, Ordering::SeqCst);
    }
    if config.hide_cursor {
        ACTIVE_HIDDEN_CURSOR_GUARDS.fetch_add(1, Ordering::SeqCst);
    }
    if config.bracketed_paste {
        ACTIVE_BRACKETED_PASTE_GUARDS.fetch_add(1, Ordering::SeqCst);
    }
}

fn unregister_panic_counters(config: &TerminalGuardConfig) {
    if config.raw_mode {
        saturating_dec(&ACTIVE_RAW_MODE_GUARDS);
    }
    if config.alternate_screen {
        saturating_dec(&ACTIVE_ALT_SCREEN_GUARDS);
    }
    if config.hide_cursor {
        saturating_dec(&ACTIVE_HIDDEN_CURSOR_GUARDS);
    }
    if config.bracketed_paste {
        saturating_dec(&ACTIVE_BRACKETED_PASTE_GUARDS);
    }
}

#[inline]
fn saturating_dec(counter: &AtomicUsize) {
    let mut current = counter.load(Ordering::SeqCst);
    while current > 0 {
        match counter.compare_exchange_weak(
            current,
            current - 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use std::sync::{Arc, Mutex};

    /// Thread-safe in-memory [`Write`] sink for verifying exact crossterm escape sequences.
    #[derive(Clone, Default)]
    struct SharedSink(Arc<Mutex<Vec<u8>>>);

    impl SharedSink {
        fn snapshot(&self) -> String {
            let bytes = self.0.lock().expect("sink mutex poisoned");
            String::from_utf8_lossy(&bytes).into_owned()
        }
    }

    impl Write for SharedSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .expect("sink mutex poisoned")
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn headless_config() -> TerminalGuardConfig {
        TerminalGuardConfig::interactive()
            .raw_mode(false)
            .install_panic_hook(false)
            .viewport(Viewport::Fixed(Rect::new(0, 0, 40, 10)))
    }

    #[test]
    fn guard_emits_enter_and_leave_sequences_on_drop() {
        let sink = SharedSink::default();
        let config = headless_config();

        {
            let guard = TerminalGuard::with_writer(sink.clone(), config.clone())
                .expect("guard creation with mock writer");
            assert!(!guard.is_restored());
            assert_eq!(guard.config(), &config);

            let entered = sink.snapshot();
            // EnterAlternateScreen (\x1b[?1049h), Hide cursor (\x1b[?25l), and EnableBracketedPaste (\x1b[?2004h)
            assert!(
                entered.contains("\x1b[?1049h"),
                "missing EnterAlternateScreen: {entered:?}"
            );
            assert!(
                entered.contains("\x1b[?25l"),
                "missing Hide cursor: {entered:?}"
            );
            assert!(
                entered.contains("\x1b[?2004h"),
                "missing EnableBracketedPaste: {entered:?}"
            );
        }

        let after_drop = sink.snapshot();
        // DisableBracketedPaste (\x1b[?2004l), Show cursor (\x1b[?25h), and LeaveAlternateScreen (\x1b[?1049l)
        assert!(
            after_drop.contains("\x1b[?2004l"),
            "missing DisableBracketedPaste: {after_drop:?}"
        );
        assert!(
            after_drop.contains("\x1b[?25h"),
            "missing Show cursor: {after_drop:?}"
        );
        assert!(
            after_drop.contains("\x1b[?1049l"),
            "missing LeaveAlternateScreen: {after_drop:?}"
        );
    }

    #[test]
    fn guard_explicit_restore_is_idempotent_across_drop() {
        let sink = SharedSink::default();
        let config = headless_config();

        let guard = TerminalGuard::with_writer(sink.clone(), config).expect("guard creation");
        guard.restore().expect("explicit restore");

        let output = sink.snapshot();
        assert_eq!(output.matches("\x1b[?1049l").count(), 1);
        assert_eq!(output.matches("\x1b[?25h").count(), 1);
        assert_eq!(output.matches("\x1b[?2004l").count(), 1);
    }

    #[test]
    fn guard_restores_cleanly_during_panic_unwinding() {
        let sink = SharedSink::default();
        let sink_for_closure = sink.clone();

        let panic_result = panic::catch_unwind(panic::AssertUnwindSafe(move || {
            let _guard = TerminalGuard::with_writer(sink_for_closure, headless_config())
                .expect("guard creation");
            panic!("simulated application panic");
        }));

        assert!(panic_result.is_err());

        let output = sink.snapshot();
        assert!(output.contains("\x1b[?1049h"));
        assert!(output.contains("\x1b[?25l"));
        assert!(output.contains("\x1b[?2004h"));
        assert!(output.contains("\x1b[?2004l"));
        assert!(output.contains("\x1b[?25h"));
        assert!(output.contains("\x1b[?1049l"));
    }

    #[test]
    fn install_panic_hook_is_idempotent_and_tracks_state() {
        install_panic_hook();
        install_panic_hook();
        assert!(is_panic_hook_installed());

        // Verify panic unwinding still works cleanly through the chained hook.
        let caught = panic::catch_unwind(|| {
            panic!("chained hook test");
        });
        assert!(caught.is_err());
    }

    #[test]
    fn rollback_occurs_when_writer_fails_during_setup() {
        struct FailingWriter {
            fail_on_call: usize,
            calls: usize,
            log: SharedSink,
        }

        impl Write for FailingWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.calls += 1;
                if self.calls == self.fail_on_call {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "simulated write failure",
                    ));
                }
                self.log.write(buf)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let log = SharedSink::default();
        let writer = FailingWriter {
            fail_on_call: 2, // Succeed EnterAlternateScreen (call 1), fail Hide (call 2)
            calls: 0,
            log: log.clone(),
        };

        let err = TerminalGuard::with_writer(writer, headless_config())
            .expect_err("setup failure must return Err");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);

        // Rollback must have left alternate screen because EnterAlternateScreen succeeded before Hide failed.
        let output = log.snapshot();
        assert!(output.contains("\x1b[?1049h"));
        assert!(output.contains("\x1b[?1049l"));
    }
}
