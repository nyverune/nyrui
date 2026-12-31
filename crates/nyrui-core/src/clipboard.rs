//! Pluggable clipboard contract and zero-dependency OS/in-memory implementations for Nyrui.
//!
//! Widgets such as `TextInput` and `TextArea` automatically resolve [`Clipboard`] from
//! [`AppContext`](crate::action::AppContext) when registered, and fall back to
//! [`OsClipboard`] so `Ctrl+C`, `Ctrl+X`, and `Ctrl+V` work out of the box across Wayland,
//! X11, macOS, and Windows terminals.
//!
//! For deterministic headless tests, register [`Clipboard::memory()`] on
//! [`AppContext`](crate::action::AppContext).

use std::fmt;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Object-safe clipboard backend contract.
pub trait ClipboardProvider: fmt::Debug + Send + Sync {
    /// Reads plain UTF-8 text from the clipboard.
    ///
    /// # Errors
    ///
    /// Returns a human-readable error description when the clipboard is unavailable or empty.
    fn get_text(&self) -> Result<String, String>;

    /// Writes plain UTF-8 `text` to the clipboard.
    ///
    /// # Errors
    ///
    /// Returns a human-readable error description when the clipboard cannot be updated.
    fn set_text(&self, text: &str) -> Result<(), String>;
}

/// Shared, thread-safe clipboard handle registerable as an [`AppContext`](crate::action::AppContext)
/// service.
#[derive(Clone, Debug)]
pub struct Clipboard {
    provider: Arc<dyn ClipboardProvider>,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::system()
    }
}

impl Clipboard {
    /// Wraps a custom [`ClipboardProvider`] implementation (for example an `arboard`-backed
    /// adapter or test double).
    #[must_use]
    pub fn new(provider: impl ClipboardProvider + 'static) -> Self {
        Self {
            provider: Arc::new(provider),
        }
    }

    /// Creates a [`Clipboard`] backed by the built-in zero-dependency [`OsClipboard`].
    #[must_use]
    pub fn system() -> Self {
        Self::new(OsClipboard)
    }

    /// Creates an isolated in-memory [`Clipboard`] ideal for deterministic tests.
    #[must_use]
    pub fn memory() -> Self {
        Self::new(MemoryClipboard::default())
    }

    /// Creates an isolated in-memory [`Clipboard`] pre-populated with `initial`.
    #[must_use]
    pub fn memory_with(initial: impl Into<String>) -> Self {
        Self::new(MemoryClipboard::with_text(initial))
    }

    /// Reads plain UTF-8 text from the clipboard.
    ///
    /// # Errors
    ///
    /// Returns an error string if the underlying provider fails to read.
    pub fn get_text(&self) -> Result<String, String> {
        self.provider.get_text()
    }

    /// Writes plain UTF-8 `text` to the clipboard.
    ///
    /// # Errors
    ///
    /// Returns an error string if the underlying provider fails to write.
    pub fn set_text(&self, text: &str) -> Result<(), String> {
        self.provider.set_text(text)
    }
}

/// Deterministic in-memory [`ClipboardProvider`] for headless tests and sandboxed environments.
#[derive(Clone, Debug, Default)]
pub struct MemoryClipboard {
    content: Arc<Mutex<String>>,
}

impl MemoryClipboard {
    /// Creates an empty [`MemoryClipboard`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`MemoryClipboard`] seeded with `initial`.
    #[must_use]
    pub fn with_text(initial: impl Into<String>) -> Self {
        Self {
            content: Arc::new(Mutex::new(initial.into())),
        }
    }

    /// Returns a snapshot of the current stored text.
    #[must_use]
    pub fn snapshot(&self) -> String {
        self.content
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl ClipboardProvider for MemoryClipboard {
    fn get_text(&self) -> Result<String, String> {
        self.content
            .lock()
            .map(|guard| guard.clone())
            .map_err(|err| format!("memory clipboard lock poisoned: {err}"))
    }

    fn set_text(&self, text: &str) -> Result<(), String> {
        let mut guard = self
            .content
            .lock()
            .map_err(|err| format!("memory clipboard lock poisoned: {err}"))?;
        *guard = text.to_string();
        Ok(())
    }
}

/// Zero-dependency system clipboard provider using native OS utilities:
/// - Wayland (`WAYLAND_DISPLAY`): `wl-copy` / `wl-paste --no-newline`
/// - X11 (`DISPLAY`): `xclip -selection clipboard` or `xsel --clipboard`
/// - macOS: `pbcopy` / `pbpaste`
/// - Windows: `clip` / PowerShell `Get-Clipboard`
#[derive(Copy, Clone, Debug, Default)]
pub struct OsClipboard;

impl ClipboardProvider for OsClipboard {
    fn get_text(&self) -> Result<String, String> {
        os_get_text()
    }

    fn set_text(&self, text: &str) -> Result<(), String> {
        os_set_text(text)
    }
}

fn run_read_cmd(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("{program}: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} exited {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_write_cmd(program: &str, args: &[&str], text: &str) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| format!("{program} stdin write failed: {err}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|err| format!("{program} wait failed: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} exited {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn os_get_text() -> Result<String, String> {
    run_read_cmd("pbpaste", &[])
}

#[cfg(target_os = "macos")]
fn os_set_text(text: &str) -> Result<(), String> {
    run_write_cmd("pbcopy", &[], text)
}

#[cfg(target_os = "windows")]
fn os_get_text() -> Result<String, String> {
    run_read_cmd("powershell", &["-NoProfile", "-Command", "Get-Clipboard"])
        .map(|s| s.trim_end_matches(['\r', '\n']).to_string())
}

#[cfg(target_os = "windows")]
fn os_set_text(text: &str) -> Result<(), String> {
    run_write_cmd("clip", &[], text)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn os_get_text() -> Result<String, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Ok(text) = run_read_cmd("wl-paste", &["--no-newline"])
    {
        return Ok(text);
    }
    if std::env::var_os("DISPLAY").is_some() {
        if let Ok(text) = run_read_cmd("xclip", &["-selection", "clipboard", "-o"]) {
            return Ok(text);
        }
        if let Ok(text) = run_read_cmd("xsel", &["--clipboard", "--output"]) {
            return Ok(text);
        }
    }
    run_read_cmd("wl-paste", &["--no-newline"])
        .or_else(|_| run_read_cmd("xclip", &["-selection", "clipboard", "-o"]))
        .or_else(|_| run_read_cmd("xsel", &["--clipboard", "--output"]))
        .map_err(|_| String::from("no system clipboard utility available (wl-paste/xclip/xsel)"))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn os_set_text(text: &str) -> Result<(), String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && run_write_cmd("wl-copy", &[], text).is_ok()
    {
        return Ok(());
    }
    if std::env::var_os("DISPLAY").is_some() {
        if run_write_cmd("xclip", &["-selection", "clipboard"], text).is_ok() {
            return Ok(());
        }
        if run_write_cmd("xsel", &["--clipboard", "--input"], text).is_ok() {
            return Ok(());
        }
    }
    run_write_cmd("wl-copy", &[], text)
        .or_else(|_| run_write_cmd("xclip", &["-selection", "clipboard"], text))
        .or_else(|_| run_write_cmd("xsel", &["--clipboard", "--input"], text))
        .map_err(|_| String::from("no system clipboard utility available (wl-copy/xclip/xsel)"))
}
