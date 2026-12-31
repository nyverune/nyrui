//! Centralized contextual keybinding registry and chord parser (**RFC-0001 §8.3**).
//!
//! Provides a declarative [`Keymap`] scoped by [`KeyScope`] (`Component` > `Overlay` >
//! `View(&'static str)` > `Global`), a human-readable [`KeyChord`] parser (`"ctrl+p"`,
//! `"alt+enter"`, `"shift+tab"`, `"d"`), and automatic suppression of unmodified printable
//! single-character bindings in `View`/`Global` scopes while the focused node is actively
//! editing text ([`NodeFlags::TEXT_INPUT`]).

use crate::id::NodeId;
use crate::runtime::{Arena, NodeFlags, Runtime};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// Error returned when parsing a human-readable key chord string fails.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum ChordParseError {
    /// Input string was empty or contained only whitespace (other than a single space `' '`).
    Empty,
    /// Input consisted solely of modifiers with no primary key (e.g. `"ctrl"` or `"ctrl+shift"`).
    MissingKey,
    /// Input had malformed `+` delimiter syntax (e.g. `"+a"`, `"ctrl+"`, `"ctrl++a"`).
    InvalidSyntax(String),
    /// The same modifier appeared more than once (e.g. `"ctrl+ctrl+p"`).
    DuplicateModifier(String),
    /// An unrecognized modifier token preceded the primary key.
    UnknownModifier(String),
    /// An unrecognized primary key token was encountered.
    UnknownKey(String),
}

impl fmt::Display for ChordParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "key chord string cannot be empty"),
            Self::MissingKey => write!(f, "key chord must end with a primary key, not a modifier"),
            Self::InvalidSyntax(raw) => write!(f, "invalid key chord syntax: `{raw}`"),
            Self::DuplicateModifier(tok) => write!(f, "duplicate modifier in key chord: `{tok}`"),
            Self::UnknownModifier(tok) => write!(f, "unknown modifier in key chord: `{tok}`"),
            Self::UnknownKey(tok) => write!(f, "unknown key in key chord: `{tok}`"),
        }
    }
}

impl std::error::Error for ChordParseError {}

/// Canonicalized keyboard chord uniting a [`KeyCode`] and [`KeyModifiers`] (**RFC-0001 §8.3**).
///
/// Canonicalization guarantees consistent matching between parsed chord strings and terminal
/// [`KeyEvent`]s across platforms:
/// - `Shift+Tab` and `BackTab` both normalize to `(KeyCode::BackTab, modifiers | SHIFT)`.
/// - ASCII uppercase characters (`'A'..='Z'`) normalize to `(KeyCode::Char(lower), modifiers | SHIFT)`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct KeyChord {
    /// Primary key code.
    pub code: KeyCode,
    /// Active modifier keys.
    pub modifiers: KeyModifiers,
}

impl KeyChord {
    /// Creates a canonicalized [`KeyChord`] from a [`KeyCode`] and [`KeyModifiers`].
    #[inline]
    #[must_use]
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        match code {
            KeyCode::Tab if modifiers.contains(KeyModifiers::SHIFT) => Self {
                code: KeyCode::BackTab,
                modifiers,
            },
            KeyCode::BackTab => Self {
                code: KeyCode::BackTab,
                modifiers: modifiers.union(KeyModifiers::SHIFT),
            },
            KeyCode::Char(c) if c.is_ascii_uppercase() => Self {
                code: KeyCode::Char(c.to_ascii_lowercase()),
                modifiers: modifiers.union(KeyModifiers::SHIFT),
            },
            other => Self {
                code: other,
                modifiers,
            },
        }
    }

    /// Converts a [`KeyEvent`] into its canonical [`KeyChord`].
    #[inline]
    #[must_use]
    pub const fn from_key_event(event: &KeyEvent) -> Self {
        Self::new(event.code, event.modifiers)
    }

    /// Parses a human-readable key chord string such as `"ctrl+p"`, `"alt+enter"`,
    /// `"shift+tab"`, `"d"`, `"ctrl+shift+f5"`, or `"ctrl++"`.
    ///
    /// # Errors
    ///
    /// Returns a [`ChordParseError`] if the chord is empty, malformed, contains duplicate
    /// or unknown modifiers, omits a primary key, or names an unknown key.
    pub fn parse(input: &str) -> Result<Self, ChordParseError> {
        if input == " " {
            return Ok(Self::new(KeyCode::Char(' '), KeyModifiers::NONE));
        }

        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ChordParseError::Empty);
        }

        if trimmed == "+" {
            return Ok(Self::new(KeyCode::Char('+'), KeyModifiers::NONE));
        }

        // Split into modifier tokens + final key token while supporting trailing `++`
        // (e.g. `"ctrl++"` -> modifier `ctrl` + key `+`).
        let (raw_modifiers, key_token): (Vec<&str>, &str) =
            if let Some(prefix) = trimmed.strip_suffix("++") {
                if prefix.is_empty() {
                    return Err(ChordParseError::InvalidSyntax(input.to_string()));
                }
                let mods: Vec<&str> = prefix.split('+').map(str::trim).collect();
                if mods.iter().any(|t| t.is_empty()) {
                    return Err(ChordParseError::InvalidSyntax(input.to_string()));
                }
                (mods, "+")
            } else {
                let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
                if parts.iter().any(|t| t.is_empty()) {
                    return Err(ChordParseError::InvalidSyntax(input.to_string()));
                }
                let (&last, prefix) = parts
                    .split_last()
                    .ok_or_else(|| ChordParseError::InvalidSyntax(input.to_string()))?;
                (prefix.to_vec(), last)
            };

        let mut modifiers = KeyModifiers::NONE;
        for token in raw_modifiers {
            let Some(flag) = parse_modifier(token) else {
                return Err(ChordParseError::UnknownModifier(token.to_string()));
            };
            if modifiers.contains(flag) {
                return Err(ChordParseError::DuplicateModifier(token.to_string()));
            }
            modifiers |= flag;
        }

        if parse_modifier(key_token).is_some() {
            return Err(ChordParseError::MissingKey);
        }

        let code = parse_key_code(key_token)
            .ok_or_else(|| ChordParseError::UnknownKey(key_token.to_string()))?;

        Ok(Self::new(code, modifiers))
    }

    /// Returns `true` if this chord represents an unmodified printable single character
    /// (e.g. `'d'`, `'a'`, `' '`, `'+'`), which is automatically suppressed in ancestor
    /// `View` and `Global` scopes when a text-input node is actively editing text
    /// (**RFC-0001 §8.3**).
    #[inline]
    #[must_use]
    pub fn is_unmodified_printable(&self) -> bool {
        self.modifiers.is_empty() && matches!(self.code, KeyCode::Char(c) if !c.is_control())
    }

    /// Returns `true` if any modifier flag is active on this chord.
    #[inline]
    #[must_use]
    pub const fn has_modifiers(&self) -> bool {
        !self.modifiers.is_empty()
    }

    /// Returns `true` if this chord is a standard clipboard editing shortcut
    /// (`Ctrl+C`, `Ctrl+X`, or `Ctrl+V` without `Alt`).
    #[inline]
    #[must_use]
    pub const fn is_clipboard_chord(&self) -> bool {
        self.modifiers.contains(KeyModifiers::CONTROL)
            && !self.modifiers.contains(KeyModifiers::ALT)
            && matches!(self.code, KeyCode::Char('c' | 'x' | 'v'))
    }
}

impl FromStr for KeyChord {
    type Err = ChordParseError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        let mut push_part = |part: &str| -> fmt::Result {
            if !first {
                f.write_str("+")?;
            }
            first = false;
            f.write_str(part)
        };

        if self.modifiers.contains(KeyModifiers::CONTROL) {
            push_part("ctrl")?;
        }
        if self.modifiers.contains(KeyModifiers::ALT) {
            push_part("alt")?;
        }
        if self.modifiers.contains(KeyModifiers::SHIFT) {
            push_part("shift")?;
        }
        if self.modifiers.contains(KeyModifiers::SUPER) {
            push_part("super")?;
        }
        if self.modifiers.contains(KeyModifiers::META) {
            push_part("meta")?;
        }
        if self.modifiers.contains(KeyModifiers::HYPER) {
            push_part("hyper")?;
        }

        match self.code {
            KeyCode::Char(' ') => push_part("space"),
            KeyCode::Char(c) => {
                if !first {
                    f.write_str("+")?;
                }
                write!(f, "{c}")
            }
            KeyCode::Enter => push_part("enter"),
            KeyCode::Tab | KeyCode::BackTab => push_part("tab"),
            KeyCode::Esc => push_part("esc"),
            KeyCode::Backspace => push_part("backspace"),
            KeyCode::Delete => push_part("delete"),
            KeyCode::Insert => push_part("insert"),
            KeyCode::Left => push_part("left"),
            KeyCode::Right => push_part("right"),
            KeyCode::Up => push_part("up"),
            KeyCode::Down => push_part("down"),
            KeyCode::Home => push_part("home"),
            KeyCode::End => push_part("end"),
            KeyCode::PageUp => push_part("pageup"),
            KeyCode::PageDown => push_part("pagedown"),
            KeyCode::F(n) => {
                if !first {
                    f.write_str("+")?;
                }
                write!(f, "f{n}")
            }
            other => {
                if !first {
                    f.write_str("+")?;
                }
                write!(f, "{other:?}")
            }
        }
    }
}

fn parse_modifier(token: &str) -> Option<KeyModifiers> {
    match token.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(KeyModifiers::CONTROL),
        "alt" | "opt" | "option" => Some(KeyModifiers::ALT),
        "shift" => Some(KeyModifiers::SHIFT),
        "super" | "cmd" | "command" | "win" => Some(KeyModifiers::SUPER),
        "meta" => Some(KeyModifiers::META),
        "hyper" => Some(KeyModifiers::HYPER),
        _ => None,
    }
}

fn parse_key_code(token: &str) -> Option<KeyCode> {
    // Preserve original single-character case so `KeyChord::new` can promote ASCII
    // uppercase letters to `SHIFT`.
    let mut chars = token.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if !c.is_control() {
            return Some(KeyCode::Char(c));
        }
    }

    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "enter" | "return" | "cr" => Some(KeyCode::Enter),
        "tab" => Some(KeyCode::Tab),
        "backtab" => Some(KeyCode::BackTab),
        "esc" | "escape" => Some(KeyCode::Esc),
        "space" | "spc" => Some(KeyCode::Char(' ')),
        "plus" => Some(KeyCode::Char('+')),
        "minus" => Some(KeyCode::Char('-')),
        "backspace" | "bs" => Some(KeyCode::Backspace),
        "delete" | "del" => Some(KeyCode::Delete),
        "insert" | "ins" => Some(KeyCode::Insert),
        "left" => Some(KeyCode::Left),
        "right" => Some(KeyCode::Right),
        "up" => Some(KeyCode::Up),
        "down" => Some(KeyCode::Down),
        "home" => Some(KeyCode::Home),
        "end" => Some(KeyCode::End),
        "pageup" | "pgup" => Some(KeyCode::PageUp),
        "pagedown" | "pgdn" => Some(KeyCode::PageDown),
        _ => {
            if let Some(num) = lower.strip_prefix('f') {
                if let Ok(n) = num.parse::<u8>() {
                    if (1..=24).contains(&n) {
                        return Some(KeyCode::F(n));
                    }
                }
            }
            None
        }
    }
}

/// Contextual scope layer for keybindings (**RFC-0001 §8.3**).
///
/// Precedence during resolution runs from most-specific to least-specific:
/// 1. [`KeyScope::Component`]
/// 2. [`KeyScope::Overlay`]
/// 3. [`KeyScope::View`]
/// 4. [`KeyScope::Global`]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum KeyScope {
    /// Application-wide fallback shortcuts active regardless of active view.
    Global,
    /// Shortcuts active while a named view (e.g. `"identities"`) is displayed.
    View(&'static str),
    /// Shortcuts active while a modal or overlay layer is open.
    Overlay,
    /// Shortcuts scoped directly to the focused component.
    Component,
}

impl KeyScope {
    /// Returns `true` if unmodified printable single-character bindings in this scope
    /// must be suppressed while a focused node is actively editing text (**RFC-0001 §8.3**).
    #[inline]
    #[must_use]
    pub const fn is_suppressed_during_text_editing(self) -> bool {
        matches!(self, Self::View(_) | Self::Global)
    }
}

/// Runtime context controlling which [`KeyScope`] layers participate in [`Keymap::resolve`]
/// and whether text-input suppression is active (**RFC-0001 §8.3**).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct KeyResolveContext {
    /// Currently active view identifier matching `KeyScope::View(name)`, if any.
    pub active_view: Option<&'static str>,
    /// Whether an overlay/modal layer is currently active (`KeyScope::Overlay`).
    pub has_overlay: bool,
    /// Whether a focused component may match `KeyScope::Component` bindings.
    pub has_component: bool,
    /// Whether the currently focused node is actively editing text (`NodeFlags::TEXT_INPUT`),
    /// suppressing unmodified printable single-character bindings in `View`/`Global` scopes.
    pub is_editing_text: bool,
}

impl KeyResolveContext {
    /// Creates an empty [`KeyResolveContext`] (matching only `KeyScope::Global`).
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active_view: None,
            has_overlay: false,
            has_component: false,
            is_editing_text: false,
        }
    }

    /// Derives a [`KeyResolveContext`] from the live [`Arena`] and `focused` node,
    /// automatically detecting [`NodeFlags::TEXT_INPUT`] on `focused`.
    #[inline]
    #[must_use]
    pub fn from_arena(
        arena: &Arena,
        focused: Option<NodeId>,
        active_view: Option<&'static str>,
        has_overlay: bool,
    ) -> Self {
        let has_component = focused.is_some_and(|id| {
            arena
                .get(id)
                .is_some_and(|node| node.flags.contains(NodeFlags::MOUNTED))
        });
        Self {
            active_view,
            has_overlay,
            has_component,
            is_editing_text: is_editing_text(arena, focused),
        }
    }

    /// Sets the active view name (`KeyScope::View`).
    #[inline]
    #[must_use]
    pub const fn with_view(mut self, view: &'static str) -> Self {
        self.active_view = Some(view);
        self
    }

    /// Sets whether an overlay layer is active (`KeyScope::Overlay`).
    #[inline]
    #[must_use]
    pub const fn with_overlay(mut self, has_overlay: bool) -> Self {
        self.has_overlay = has_overlay;
        self
    }

    /// Sets whether a focused component scope is active (`KeyScope::Component`).
    #[inline]
    #[must_use]
    pub const fn with_component(mut self, has_component: bool) -> Self {
        self.has_component = has_component;
        self
    }

    /// Sets whether the focused node is actively editing text.
    #[inline]
    #[must_use]
    pub const fn with_editing_text(mut self, is_editing_text: bool) -> Self {
        self.is_editing_text = is_editing_text;
        self
    }
}

/// Returns `true` if `focused` refers to a mounted node in `arena` flagged with
/// [`NodeFlags::TEXT_INPUT`] (**RFC-0001 §8.3**).
#[inline]
#[must_use]
pub fn is_editing_text(arena: &Arena, focused: Option<NodeId>) -> bool {
    focused.is_some_and(|id| {
        arena.get(id).is_some_and(|node| {
            node.flags
                .contains(NodeFlags::MOUNTED | NodeFlags::TEXT_INPUT)
        })
    })
}

/// Centralized contextual keybinding registry mapping `(KeyScope, KeyChord) -> Action`
/// (**RFC-0001 §8.3**).
///
/// # Example
///
/// ```rust
/// use nyrui_core::events::{KeyCode, KeyEvent, KeyModifiers, KeyResolveContext, KeyScope, Keymap};
///
/// #[derive(Copy, Clone, Debug, Eq, PartialEq)]
/// enum AppAction {
///     OpenPalette,
///     DeleteSelected,
///     CreateNew,
/// }
///
/// let keymap = Keymap::new()
///     .bind("ctrl+p", AppAction::OpenPalette)
///     .bind_in(KeyScope::View("identities"), "d", AppAction::DeleteSelected)
///     .bind_in(KeyScope::View("identities"), "a", AppAction::CreateNew);
///
/// let view_ctx = KeyResolveContext::new().with_view("identities");
/// let d_press = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE);
/// assert_eq!(keymap.resolve_key_event(&d_press, view_ctx), Some(&AppAction::DeleteSelected));
///
/// // While editing text, unmodified 'd' in View/Global is suppressed, while 'ctrl+p' still matches.
/// let editing_ctx = view_ctx.with_editing_text(true);
/// assert_eq!(keymap.resolve_key_event(&d_press, editing_ctx), None);
///
/// let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
/// assert_eq!(keymap.resolve_key_event(&ctrl_p, editing_ctx), Some(&AppAction::OpenPalette));
/// ```
#[derive(Clone, Debug)]
pub struct Keymap<A> {
    bindings: HashMap<(KeyScope, KeyChord), A>,
}

impl<A> Default for Keymap<A> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<A> Keymap<A> {
    /// Creates an empty [`Keymap`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            bindings: HashMap::new(),
        }
    }

    /// Binds a human-readable `chord` string to `action` in [`KeyScope::Global`].
    ///
    /// # Panics
    ///
    /// Panics if `chord` is not a valid key chord string. Use [`Keymap::try_bind`] for
    /// dynamic or user-supplied chord strings.
    #[must_use]
    pub fn bind(self, chord: &str, action: A) -> Self {
        self.bind_in(KeyScope::Global, chord, action)
    }

    /// Binds a human-readable `chord` string to `action` in the specified `scope`.
    ///
    /// # Panics
    ///
    /// Panics if `chord` is not a valid key chord string. Use [`Keymap::try_bind`] for
    /// dynamic or user-supplied chord strings.
    #[must_use]
    pub fn bind_in(mut self, scope: KeyScope, chord: &str, action: A) -> Self {
        let parsed = KeyChord::parse(chord)
            .unwrap_or_else(|err| panic!("invalid keybinding chord `{chord}`: {err}"));
        self.bindings.insert((scope, parsed), action);
        self
    }

    /// Binds a pre-parsed [`KeyChord`] to `action` in `scope`.
    #[inline]
    #[must_use]
    pub fn bind_chord(mut self, scope: KeyScope, chord: KeyChord, action: A) -> Self {
        self.bindings.insert((scope, chord), action);
        self
    }

    /// Fallibly parses `chord` and inserts `(scope, parsed) -> action`, returning any
    /// previously bound action for that `(scope, chord)` pair.
    ///
    /// # Errors
    ///
    /// Returns a [`ChordParseError`] if `chord` cannot be parsed.
    pub fn try_bind(
        &mut self,
        scope: KeyScope,
        chord: &str,
        action: A,
    ) -> Result<Option<A>, ChordParseError> {
        let parsed = KeyChord::parse(chord)?;
        Ok(self.bindings.insert((scope, parsed), action))
    }

    /// Inserts a pre-parsed `(scope, chord) -> action` binding, returning any previous action.
    #[inline]
    pub fn insert(&mut self, scope: KeyScope, chord: KeyChord, action: A) -> Option<A> {
        self.bindings.insert((scope, chord), action)
    }

    /// Removes a binding for `(scope, chord)`, returning the removed action if present.
    #[inline]
    pub fn unbind(&mut self, scope: KeyScope, chord: KeyChord) -> Option<A> {
        self.bindings.remove(&(scope, chord))
    }

    /// Looks up the exact binding registered for `(scope, chord)` without scope fallback.
    #[inline]
    #[must_use]
    pub fn get(&self, scope: KeyScope, chord: KeyChord) -> Option<&A> {
        self.bindings.get(&(scope, chord))
    }

    /// Returns the total number of registered bindings across all scopes.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Returns `true` if no keybindings are registered.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Removes all registered bindings from this keymap.
    #[inline]
    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    /// Iterates over all registered `((KeyScope, KeyChord), &A)` entries.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (&(KeyScope, KeyChord), &A)> {
        self.bindings.iter()
    }

    /// Resolves `chord` against `ctx` in strict scope precedence order:
    /// `Component` > `Overlay` > `View(active_view)` > `Global`.
    ///
    /// When `ctx.is_editing_text` is `true` and `chord.is_unmodified_printable()` is `true`,
    /// bindings in `View` and `Global` scopes are automatically suppressed (**RFC-0001 §8.3**).
    #[must_use]
    pub fn resolve_with_scope(
        &self,
        chord: KeyChord,
        ctx: KeyResolveContext,
    ) -> Option<(KeyScope, &A)> {
        let suppress_ancestor_char = ctx.is_editing_text && chord.is_unmodified_printable();

        // 1. Component scope (highest priority; never suppressed)
        if ctx.has_component {
            if let Some(action) = self.bindings.get(&(KeyScope::Component, chord)) {
                return Some((KeyScope::Component, action));
            }
        }

        // 2. Overlay scope (active modals/palettes)
        if ctx.has_overlay {
            if let Some(action) = self.bindings.get(&(KeyScope::Overlay, chord)) {
                return Some((KeyScope::Overlay, action));
            }
        }

        // 3. View scope (suppressed for unmodified printable chars while editing text)
        if let Some(view) = ctx.active_view {
            let scope = KeyScope::View(view);
            if !(suppress_ancestor_char && scope.is_suppressed_during_text_editing()) {
                if let Some(action) = self.bindings.get(&(scope, chord)) {
                    return Some((scope, action));
                }
            }
        }

        // 4. Global scope (suppressed for unmodified printable chars while editing text)
        if !(suppress_ancestor_char && KeyScope::Global.is_suppressed_during_text_editing()) {
            if let Some(action) = self.bindings.get(&(KeyScope::Global, chord)) {
                return Some((KeyScope::Global, action));
            }
        }

        None
    }

    /// Resolves `chord` against `ctx`, returning only the matched action reference.
    #[inline]
    #[must_use]
    pub fn resolve(&self, chord: KeyChord, ctx: KeyResolveContext) -> Option<&A> {
        self.resolve_with_scope(chord, ctx)
            .map(|(_, action)| action)
    }

    /// Resolves a [`KeyEvent`] against `ctx`, returning both the matched [`KeyScope`] and action.
    ///
    /// Key release events ([`KeyEventKind::Release`]) are ignored and return `None`.
    #[inline]
    #[must_use]
    pub fn resolve_key_event_with_scope(
        &self,
        event: &KeyEvent,
        ctx: KeyResolveContext,
    ) -> Option<(KeyScope, &A)> {
        if matches!(event.kind, KeyEventKind::Release) {
            return None;
        }
        self.resolve_with_scope(KeyChord::from_key_event(event), ctx)
    }

    /// Resolves a [`KeyEvent`] against `ctx`, returning the matched action reference.
    ///
    /// Key release events ([`KeyEventKind::Release`]) are ignored and return `None`.
    #[inline]
    #[must_use]
    pub fn resolve_key_event(&self, event: &KeyEvent, ctx: KeyResolveContext) -> Option<&A> {
        self.resolve_key_event_with_scope(event, ctx)
            .map(|(_, action)| action)
    }

    /// Resolves a [`KeyEvent`] directly against `arena` and `focused`, automatically detecting
    /// [`NodeFlags::TEXT_INPUT`] on `focused`.
    #[inline]
    #[must_use]
    pub fn resolve_in_arena(
        &self,
        arena: &Arena,
        focused: Option<NodeId>,
        active_view: Option<&'static str>,
        has_overlay: bool,
        event: &KeyEvent,
    ) -> Option<&A> {
        let ctx = KeyResolveContext::from_arena(arena, focused, active_view, has_overlay);
        self.resolve_key_event(event, ctx)
    }

    /// Resolves a [`KeyEvent`] against a live [`Runtime`], using `runtime.active_focus()`
    /// to detect component scope and active text-input editing.
    #[inline]
    #[must_use]
    pub fn resolve_in_runtime(
        &self,
        runtime: &Runtime,
        active_view: Option<&'static str>,
        has_overlay: bool,
        event: &KeyEvent,
    ) -> Option<&A> {
        self.resolve_in_arena(
            &runtime.arena,
            runtime.active_focus(),
            active_view,
            has_overlay,
            event,
        )
    }
}
