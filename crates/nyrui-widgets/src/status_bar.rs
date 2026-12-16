//! Bottom [`StatusBar`] displaying status metadata and active contextual [`Keymap`] hints
//! (**RFC-0001 §8.3 & §11.1**).

use crate::editor::{grapheme_width, str_display_width};

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::events::{KeyChord, KeyCode, KeyModifiers, KeyResolveContext, KeyScope, Keymap};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::{Modifier, Style};
use std::cell::RefCell;
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;

/// Single keybinding hint entry rendered in a [`StatusBar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHint {
    /// Human-readable chord label (e.g. `"Ctrl+P"`, `"d"`, `"Esc"`).
    pub chord: SharedStr,
    /// Concise action label (e.g. `"Palette"`, `"Delete"`, `"Quit"`).
    pub label: SharedStr,
    /// Scope where this binding is active.
    pub scope: KeyScope,
}

impl KeyHint {
    /// Creates a new [`KeyHint`] in [`KeyScope::Global`].
    #[must_use]
    pub fn new(chord: impl Into<SharedStr>, label: impl Into<SharedStr>) -> Self {
        Self {
            chord: chord.into(),
            label: label.into(),
            scope: KeyScope::Global,
        }
    }

    /// Sets the [`KeyScope`] for this hint.
    #[inline]
    #[must_use]
    pub const fn scope(mut self, scope: KeyScope) -> Self {
        self.scope = scope;
        self
    }
}

/// Formats a [`KeyChord`] into a concise human-readable keycap string (e.g. `"Ctrl+P"`).
#[must_use]
pub fn format_key_chord(chord: KeyChord) -> String {
    let mut parts = Vec::new();
    if chord.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("Ctrl".to_string());
    }
    if chord.modifiers.contains(KeyModifiers::ALT) {
        parts.push("Alt".to_string());
    }
    if chord.modifiers.contains(KeyModifiers::SHIFT) && !matches!(chord.code, KeyCode::BackTab) {
        parts.push("Shift".to_string());
    }

    let key = match chord.code {
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char(c) if chord.modifiers.contains(KeyModifiers::CONTROL) => {
            c.to_ascii_uppercase().to_string()
        }
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Esc => "Esc".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::BackTab => "Shift+Tab".to_string(),
        KeyCode::Backspace => "Bksp".to_string(),
        KeyCode::Delete => "Del".to_string(),
        KeyCode::Up => "↑".to_string(),
        KeyCode::Down => "↓".to_string(),
        KeyCode::Left => "←".to_string(),
        KeyCode::Right => "→".to_string(),
        KeyCode::Home => "Home".to_string(),
        KeyCode::End => "End".to_string(),
        KeyCode::PageUp => "PgUp".to_string(),
        KeyCode::PageDown => "PgDn".to_string(),
        KeyCode::F(n) => format!("F{n}"),
        other => format!("{other:?}"),
    };
    parts.push(key);
    parts.join("+")
}

/// Extracts all currently active contextual [`KeyHint`]s from `keymap` given `ctx`,
/// honoring scope precedence (`Component > Overlay > View > Global`) and automatic
/// text-editing suppression (**RFC-0001 §8.3**).
#[must_use]
pub fn hints_from_keymap<A>(
    keymap: &Keymap<A>,
    ctx: KeyResolveContext,
    label_fn: impl Fn(&A) -> SharedStr,
) -> Vec<KeyHint> {
    // Map chord_str -> (priority, KeyHint) so higher-priority scopes override lower ones.
    let mut best: BTreeMap<String, (u8, KeyHint)> = BTreeMap::new();

    for ((scope, chord), action) in keymap.iter() {
        let priority = match scope {
            KeyScope::Component if ctx.has_component => 3,
            KeyScope::Overlay if ctx.has_overlay => 2,
            KeyScope::View(name) if ctx.active_view == Some(*name) => {
                if ctx.is_editing_text && chord.is_unmodified_printable() {
                    continue;
                }
                1
            }
            KeyScope::Global => {
                if ctx.is_editing_text && chord.is_unmodified_printable() {
                    continue;
                }
                0
            }
            _ => continue,
        };

        let chord_text = format_key_chord(*chord);
        let hint = KeyHint {
            chord: SharedStr::from(chord_text.clone()),
            label: label_fn(action),
            scope: *scope,
        };

        match best.get(&chord_text) {
            Some((existing_prio, _)) if *existing_prio > priority => {}
            _ => {
                best.insert(chord_text, (priority, hint));
            }
        }
    }

    // Sort descending by scope priority, then alphabetically by chord for deterministic layout.
    let mut items: Vec<(u8, KeyHint)> = best.into_values().collect();
    items.sort_by(|(p_a, a), (p_b, b)| {
        p_b.cmp(p_a)
            .then_with(|| a.chord.as_str().cmp(b.chord.as_str()))
    });
    items.into_iter().map(|(_, hint)| hint).collect()
}

/// Properties configuring a [`StatusBarComponent`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusBarProps {
    /// Optional status text rendered on the left edge.
    pub left: SharedStr,
    /// Optional status text rendered on the right edge.
    pub right: SharedStr,
    /// Active contextual keybinding hints rendered in the center/main band.
    pub hints: Vec<KeyHint>,
    /// Whether to center the keybinding hints horizontally across the bar (default `false`).
    pub centered: bool,
    /// Whether to leave background transparent instead of filling `bg_surface` (useful inside a [`Panel`](crate::Panel)).
    pub transparent: bool,
}

impl Props for StatusBarProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

/// Retained runtime component rendering a themed status bar with contextual key hints.
#[derive(Debug)]
pub struct StatusBarComponent {
    theme: RefCell<Theme>,
}

impl Component for StatusBarComponent {
    type Props = StatusBarProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            theme: RefCell::new(Theme::default()),
        }
    }

    fn render(&self, _props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();
        UiNode::empty()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }

        let theme = self.theme.borrow();
        let buf = frame.buffer_mut();
        let width = usize::from(area.width);

        let bar_bg = if props.transparent {
            theme.palette.bg_primary
        } else {
            theme.palette.bg_surface
        };
        let bar_style = Style::default().fg(theme.palette.fg_primary).bg(bar_bg);
        let key_style = Style::default()
            .fg(theme.palette.accent)
            .bg(bar_bg)
            .add_modifier(Modifier::BOLD);
        let label_style = Style::default().fg(theme.palette.fg_muted).bg(bar_bg);

        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, area.y)) {
                cell.set_symbol(" ").set_style(bar_style);
            }
        }

        let right_w = if props.right.is_empty() {
            0
        } else {
            str_display_width(props.right.as_str()) + 1
        };
        let left_budget = width.saturating_sub(right_w);

        let mut col = 0usize;
        if !props.left.is_empty() && col < left_budget {
            col += draw_text(
                buf,
                area.x,
                area.y,
                left_budget,
                props.left.as_str(),
                bar_style.add_modifier(Modifier::BOLD),
            );
            if col + 2 <= left_budget {
                col += 2;
            }
        }

        if props.centered && props.left.is_empty() {
            let total_hints_w: usize = props
                .hints
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    (if i > 0 { 3 } else { 0 })
                        + str_display_width(h.chord.as_str())
                        + 1
                        + str_display_width(h.label.as_str())
                })
                .sum();
            col = left_budget.saturating_sub(total_hints_w) / 2;
        }

        let hint_gap = if props.centered { 3 } else { 2 };
        for (idx, hint) in props.hints.iter().enumerate() {
            if col >= left_budget {
                break;
            }
            if idx > 0 {
                if col + hint_gap >= left_budget {
                    break;
                }
                col += hint_gap;
            }
            let key_w = str_display_width(hint.chord.as_str());
            let lbl_w = str_display_width(hint.label.as_str());
            if col + key_w + 1 + lbl_w > left_budget {
                break;
            }
            col += draw_text(
                buf,
                area.x + col as u16,
                area.y,
                left_budget - col,
                hint.chord.as_str(),
                key_style,
            );
            col += 1;
            col += draw_text(
                buf,
                area.x + col as u16,
                area.y,
                left_budget - col,
                hint.label.as_str(),
                label_style,
            );
        }

        if !props.right.is_empty() {
            let rw = str_display_width(props.right.as_str());
            if rw <= width {
                let start_x = area.x + (width - rw) as u16;
                draw_text(buf, start_x, area.y, rw, props.right.as_str(), label_style);
            }
        }
    }
}

fn draw_text(
    buf: &mut ratatui::buffer::Buffer,
    start_x: u16,
    y: u16,
    max_width: usize,
    text: &str,
    style: ratatui::style::Style,
) -> usize {
    let mut col = 0usize;
    for g in text.graphemes(true) {
        let w = grapheme_width(g);
        if w == 0 {
            continue;
        }
        if col + w > max_width {
            break;
        }
        let x = start_x + col as u16;
        if let Some(cell) = buf.cell_mut((x, y)) {
            cell.set_symbol(g).set_style(style);
        }
        for extra in 1..w {
            if let Some(cell) = buf.cell_mut((x + extra as u16, y)) {
                cell.set_symbol("").set_style(style);
            }
        }
        col += w;
    }
    col
}

/// Declarative builder for a [`StatusBarComponent`].
#[derive(Clone, Debug, Default)]
pub struct StatusBar {
    props: StatusBarProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
}

impl StatusBar {
    /// Creates an empty [`StatusBar`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the left-aligned status text.
    #[must_use]
    pub fn left(mut self, text: impl Into<SharedStr>) -> Self {
        self.props.left = text.into();
        self
    }

    /// Sets the right-aligned status text.
    #[must_use]
    pub fn right(mut self, text: impl Into<SharedStr>) -> Self {
        self.props.right = text.into();
        self
    }

    /// Appends a single keybinding hint.
    #[must_use]
    pub fn hint(mut self, chord: impl Into<SharedStr>, label: impl Into<SharedStr>) -> Self {
        self.props.hints.push(KeyHint::new(chord, label));
        self
    }

    /// Extends hints from an iterator of [`KeyHint`].
    #[must_use]
    pub fn hints(mut self, hints: impl IntoIterator<Item = KeyHint>) -> Self {
        self.props.hints.extend(hints);
        self
    }

    /// Populates active contextual hints directly from a [`Keymap`] and [`KeyResolveContext`].
    #[must_use]
    pub fn from_keymap<A>(
        mut self,
        keymap: &Keymap<A>,
        ctx: KeyResolveContext,
        label_fn: impl Fn(&A) -> SharedStr,
    ) -> Self {
        self.props
            .hints
            .extend(hints_from_keymap(keymap, ctx, label_fn));
        self
    }

    /// Centers the keybinding hints horizontally when `left` and `right` are empty.
    #[inline]
    #[must_use]
    pub const fn centered(mut self, centered: bool) -> Self {
        self.props.centered = centered;
        self
    }

    /// Uses `theme.palette.bg_primary` instead of `bg_surface` (ideal inside a framed [`Panel`](crate::Panel)).
    #[inline]
    #[must_use]
    pub const fn transparent(mut self, transparent: bool) -> Self {
        self.props.transparent = transparent;
        self
    }

    /// Assigns an explicit reconciliation [`Key`].
    #[must_use]
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Attaches a layout [`Constraint`].
    #[inline]
    #[must_use]
    pub const fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Builds a [`ComponentDescriptor`].
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let node_key = self
            .key
            .map_or(NodeKey::positional(0, 0), NodeKey::Explicit);
        let mut desc = ComponentDescriptor::of::<StatusBarComponent>(self.props, node_key);
        desc.constraint = self.constraint;
        desc
    }

    /// Converts this builder into a [`UiNode`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl From<StatusBar> for UiNode {
    #[inline]
    fn from(bar: StatusBar) -> Self {
        bar.into_node()
    }
}
