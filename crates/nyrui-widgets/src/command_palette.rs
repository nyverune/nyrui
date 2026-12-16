//! Composite [`CommandPalette`] modal overlay widget with fuzzy matching, [`Action`]
//! metadata integration, keybinding hints, and focus-trapping
//! [`OverlayManager`](nyrui_core::overlays::OverlayManager) lifecycle (**RFC-0001 §9.2 & §11.1**).

use crate::editor::{grapheme_width, str_display_width};
use crate::status_bar::format_key_chord;
use crate::text_input::TextInput;

use nyrui_core::action::Action;
use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyChord, KeyCode, KeyEventKind, KeyModifiers, KeyScope, Keymap,
    MouseButton, MouseEventKind, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Alignment, Column, Constraint, Container, Padding, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::overlays::{ModalConfig, OverlayHandle, OverlayId};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::runtime::Runtime;
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Borders};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

/// Default keyboard shortcut chord that opens a [`CommandPalette`] (`"ctrl+p"`).
pub const DEFAULT_PALETTE_SHORTCUT: &str = "ctrl+p";

// ---------------------------------------------------------------------------
// Fuzzy matcher
// ---------------------------------------------------------------------------

/// Result of a successful [`fuzzy_match`] evaluation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FuzzyMatch {
    /// Higher scores indicate stronger matches (prefix, contiguous runs, word boundaries).
    pub score: i32,
    /// Character indices (0-based in `candidate.chars()`) matched by the query, in ascending order.
    pub matched_indices: Vec<usize>,
}

/// Performs deterministic, case-insensitive subsequence fuzzy matching of `query` against
/// `candidate`.
///
/// Scoring favors:
/// - Prefix matches (starting at index `0`)
/// - Word-boundary starts (after whitespace, `.`, `_`, `-`, `/`, `:`, or camelCase transitions)
/// - Contiguous matched runs
/// - Compact spans and shorter candidate strings
///
/// An empty or whitespace-only `query` matches every `candidate` with score `0`.
#[must_use]
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            matched_indices: Vec::new(),
        });
    }

    let query_chars: Vec<char> = trimmed
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query_chars.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            matched_indices: Vec::new(),
        });
    }

    let orig_chars: Vec<char> = candidate.chars().collect();
    let lower_chars: Vec<char> = orig_chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    if query_chars.len() > lower_chars.len() {
        return None;
    }

    // Greedy left-to-right best-start search: try matching starting from every occurrence of
    // `query_chars[0]` and pick the highest-scoring subsequence alignment.
    let mut best: Option<FuzzyMatch> = None;

    for start in 0..lower_chars.len() {
        if lower_chars[start] != query_chars[0] {
            continue;
        }
        if let Some(m) = score_from_start(&query_chars, &orig_chars, &lower_chars, start) {
            let replace = match &best {
                None => true,
                Some(prev) => m.score > prev.score,
            };
            if replace {
                best = Some(m);
            }
        }
    }

    best
}

fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '.' | '_' | '-' | '/' | ':')
}

fn is_word_boundary(orig: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = orig[idx - 1];
    let curr = orig[idx];
    is_word_separator(prev) || (prev.is_lowercase() && curr.is_uppercase())
}

fn score_from_start(
    query: &[char],
    orig: &[char],
    lower: &[char],
    first_idx: usize,
) -> Option<FuzzyMatch> {
    let mut indices = Vec::with_capacity(query.len());
    let mut score: i32 = 0;
    let mut q_pos = 0usize;
    let mut prev_match: Option<usize> = None;
    let mut consecutive_run = 0i32;

    for (c_idx, &ch) in lower.iter().enumerate().skip(first_idx) {
        if ch == query[q_pos] {
            indices.push(c_idx);
            score += 10;

            if c_idx == 0 {
                score += 20;
            }
            if is_word_boundary(orig, c_idx) {
                score += 15;
            }
            if let Some(prev) = prev_match {
                if c_idx == prev + 1 {
                    consecutive_run += 1;
                    score += 12 + consecutive_run * 2;
                } else {
                    consecutive_run = 0;
                    let gap = (c_idx - prev - 1) as i32;
                    score -= gap.min(12);
                }
            }

            prev_match = Some(c_idx);
            q_pos += 1;
            if q_pos == query.len() {
                break;
            }
        }
    }

    if q_pos < query.len() {
        return None;
    }

    // Prefer tighter / shorter candidates when everything else ties.
    score -= (orig.len() as i32) / 4;
    Some(FuzzyMatch {
        score,
        matched_indices: indices,
    })
}

// ---------------------------------------------------------------------------
// Command & Action metadata registry
// ---------------------------------------------------------------------------

/// Metadata and execution handler for a single command registered in a [`CommandRegistry`]
/// or [`CommandPalette`].
#[derive(Clone)]
pub struct CommandEntry {
    /// Stable unique command identifier (e.g. [`Action::ID`] such as `"identities.create"`).
    pub id: SharedStr,
    /// Human-readable command title shown in the palette list.
    pub title: SharedStr,
    /// Optional category prefix (e.g. `"Identities"`, `"View"`).
    pub category: Option<SharedStr>,
    /// Optional secondary description searchable via fuzzy matching.
    pub description: Option<SharedStr>,
    /// Optional formatted keybinding hint shown right-aligned (e.g. `"Ctrl+N"`).
    pub shortcut: Option<SharedStr>,
    /// Extra keywords / aliases matched during fuzzy search.
    pub keywords: Vec<SharedStr>,
    /// Whether this command is currently disabled and non-executable.
    pub disabled: bool,
    /// Optional callback invoked when the user activates this command.
    pub handler: Option<Callback<()>>,
}

impl fmt::Debug for CommandEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandEntry")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("category", &self.category)
            .field("shortcut", &self.shortcut)
            .field("disabled", &self.disabled)
            .field("has_handler", &self.handler.is_some())
            .finish()
    }
}

impl CommandEntry {
    /// Creates a new enabled [`CommandEntry`] with `id` and `title`.
    #[must_use]
    pub fn new(id: impl Into<SharedStr>, title: impl Into<SharedStr>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            category: None,
            description: None,
            shortcut: None,
            keywords: Vec::new(),
            disabled: false,
            handler: None,
        }
    }

    /// Creates a [`CommandEntry`] populated from a typed [`Action`]'s static metadata
    /// (`A::ID`), automatically deriving a category prefix when `A::ID` uses dot notation
    /// (e.g. `"identities.create"` -> category `"identities"`).
    #[must_use]
    pub fn from_action<A: Action>(title: impl Into<SharedStr>) -> Self {
        let mut entry = Self::new(A::ID, title);
        if let Some((prefix, _)) = A::ID.split_once('.') {
            if !prefix.is_empty() {
                entry.category = Some(SharedStr::from(prefix));
            }
        }
        entry
    }

    /// Sets the command's display category.
    #[must_use]
    pub fn category(mut self, category: impl Into<SharedStr>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Sets an optional searchable description.
    #[must_use]
    pub fn description(mut self, description: impl Into<SharedStr>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets a formatted keybinding hint string (e.g. `"Ctrl+N"`).
    #[must_use]
    pub fn shortcut(mut self, shortcut: impl Into<SharedStr>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Sets the keybinding hint by formatting a parsed [`KeyChord`].
    #[must_use]
    pub fn shortcut_chord(mut self, chord: KeyChord) -> Self {
        self.shortcut = Some(SharedStr::from(format_key_chord(chord)));
        self
    }

    /// Appends a searchable keyword alias.
    #[must_use]
    pub fn keyword(mut self, keyword: impl Into<SharedStr>) -> Self {
        self.keywords.push(keyword.into());
        self
    }

    /// Appends multiple searchable keyword aliases.
    #[must_use]
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<SharedStr>>) -> Self {
        self.keywords.extend(keywords.into_iter().map(Into::into));
        self
    }

    /// Marks this command as disabled.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches an execution callback invoked when the user activates this command.
    #[must_use]
    pub fn on_execute(mut self, handler: Callback<()>) -> Self {
        self.handler = Some(handler);
        self
    }
}

/// A command entry paired with its fuzzy match score and matched title character indices.
#[derive(Clone, Debug)]
pub struct ScoredCommand {
    /// Original index inside the registry/command slice.
    pub command_index: usize,
    /// Computed fuzzy match relevance score.
    pub score: i32,
    /// Matched character indices inside [`CommandEntry::title`] (empty if match came from
    /// `id`, `category`, `description`, or `keywords`).
    pub title_match_indices: Vec<usize>,
}

/// Collection of registered commands and [`Action`] metadata queried by [`CommandPalette`].
#[derive(Clone, Debug, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandEntry>,
}

impl CommandRegistry {
    /// Creates an empty [`CommandRegistry`].
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    /// Registers a [`CommandEntry`] in-place.
    pub fn register(&mut self, entry: CommandEntry) -> &mut Self {
        self.commands.push(entry);
        self
    }

    /// Builder-style command registration.
    #[must_use]
    pub fn with_command(mut self, entry: CommandEntry) -> Self {
        self.commands.push(entry);
        self
    }

    /// Registers a command derived from a typed [`Action`]'s metadata (`A::ID`) and callback.
    pub fn register_action<A: Action>(
        &mut self,
        title: impl Into<SharedStr>,
        handler: Callback<()>,
    ) -> &mut Self {
        self.commands
            .push(CommandEntry::from_action::<A>(title).on_execute(handler));
        self
    }

    /// Builder-style registration of a typed [`Action`] command.
    #[must_use]
    pub fn with_action<A: Action>(
        mut self,
        title: impl Into<SharedStr>,
        handler: Callback<()>,
    ) -> Self {
        self.register_action::<A>(title, handler);
        self
    }

    /// Populates missing [`CommandEntry::shortcut`] hints from matching entries in `keymap`.
    ///
    /// `action_id` maps each bound keymap action `A` to a command ID string (e.g. matching
    /// [`Action::ID`]).
    pub fn attach_keymap_hints<A>(
        &mut self,
        keymap: &Keymap<A>,
        action_id: impl Fn(&A) -> &str,
    ) -> &mut Self {
        for ((_, chord), action) in keymap.iter() {
            let id = action_id(action);
            let hint = SharedStr::from(format_key_chord(*chord));
            for entry in &mut self.commands {
                if entry.id.as_str() == id && entry.shortcut.is_none() {
                    entry.shortcut = Some(hint.clone());
                }
            }
        }
        self
    }

    /// Returns all registered commands in insertion order.
    #[inline]
    #[must_use]
    pub fn commands(&self) -> &[CommandEntry] {
        &self.commands
    }

    /// Consumes this registry into a shared `Rc<[CommandEntry]>`.
    #[must_use]
    pub fn into_rc(self) -> Rc<[CommandEntry]> {
        self.commands.into()
    }

    /// Filters and ranks commands against `query` using [`fuzzy_match`].
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<ScoredCommand> {
        filter_commands(&self.commands, query)
    }
}

/// Filters and ranks `commands` against `query` using [`fuzzy_match`].
///
/// Matches are evaluated across `title`, `category + title`, `id`, `description`, and `keywords`,
/// prioritizing direct `title` matches and preserving registration order on score ties.
#[must_use]
pub fn filter_commands(commands: &[CommandEntry], query: &str) -> Vec<ScoredCommand> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (0..commands.len())
            .map(|idx| ScoredCommand {
                command_index: idx,
                score: 0,
                title_match_indices: Vec::new(),
            })
            .collect();
    }

    let mut results = Vec::new();
    for (idx, entry) in commands.iter().enumerate() {
        let mut best_score: Option<i32> = None;
        let mut best_title_indices = Vec::new();

        // 1. Title match (highest bonus + character highlighting).
        if let Some(m) = fuzzy_match(trimmed, entry.title.as_str()) {
            best_score = Some(m.score + 25);
            best_title_indices = m.matched_indices;
        }

        // 2. Category + title combined match.
        if let Some(cat) = &entry.category {
            let combined = format!("{cat} {}", entry.title);
            if let Some(m) = fuzzy_match(trimmed, &combined) {
                let candidate_score = m.score + 10;
                if best_score.is_none_or(|s| candidate_score > s) {
                    best_score = Some(candidate_score);
                }
            }
        }

        // 3. Action/Command ID match (e.g. "identities.create").
        if let Some(m) = fuzzy_match(trimmed, entry.id.as_str()) {
            let candidate_score = m.score + 5;
            if best_score.is_none_or(|s| candidate_score > s) {
                best_score = Some(candidate_score);
            }
        }

        // 4. Keywords & description.
        for kw in &entry.keywords {
            if let Some(m) = fuzzy_match(trimmed, kw.as_str()) {
                if best_score.is_none_or(|s| m.score > s) {
                    best_score = Some(m.score);
                }
            }
        }
        if let Some(desc) = &entry.description {
            if let Some(m) = fuzzy_match(trimmed, desc.as_str()) {
                let candidate_score = m.score - 5;
                if best_score.is_none_or(|s| candidate_score > s) {
                    best_score = Some(candidate_score);
                }
            }
        }

        if let Some(score) = best_score {
            results.push(ScoredCommand {
                command_index: idx,
                score,
                title_match_indices: best_title_indices,
            });
        }
    }

    // Sort descending by score, preserving original registration order on ties.
    results.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.command_index.cmp(&b.command_index))
    });
    results
}

// ---------------------------------------------------------------------------
// Inner results list component (separator + fuzzy-filtered command rows)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct PaletteResultsProps {
    commands: Rc<[CommandEntry]>,
    filtered: Rc<[ScoredCommand]>,
    selected: usize,
    scroll_offset: usize,
    empty_placeholder: SharedStr,
    on_pick: Callback<usize>,
    on_viewport_rows: Callback<usize>,
}

impl fmt::Debug for PaletteResultsProps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaletteResultsProps")
            .field("filtered_len", &self.filtered.len())
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

impl Props for PaletteResultsProps {
    fn props_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.commands, &other.commands)
            && Rc::ptr_eq(&self.filtered, &other.filtered)
            && self.selected == other.selected
            && self.scroll_offset == other.scroll_offset
            && self.empty_placeholder == other.empty_placeholder
    }
}

struct PaletteResultsComponent {
    last_rect: Cell<Rect>,
    last_rows: Cell<usize>,
    theme: RefCell<Theme>,
    on_pick: Callback<usize>,
    on_viewport_rows: Callback<usize>,
    scroll_offset: usize,
    filtered_len: usize,
}

impl fmt::Debug for PaletteResultsComponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaletteResultsComponent")
            .field("filtered_len", &self.filtered_len)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

impl Component for PaletteResultsComponent {
    type Props = PaletteResultsProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            last_rect: Cell::new(Rect::ZERO),
            last_rows: Cell::new(0),
            theme: RefCell::new(Theme::default()),
            on_pick: props.on_pick.clone(),
            on_viewport_rows: props.on_viewport_rows.clone(),
            scroll_offset: props.scroll_offset,
            filtered_len: props.filtered.len(),
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.on_pick = props.on_pick.clone();
        self.on_viewport_rows = props.on_viewport_rows.clone();
        self.scroll_offset = props.scroll_offset;
        self.filtered_len = props.filtered.len();
        ShouldRender::Yes
    }

    fn on_resize(&mut self, _old: Rect, new_rect: Rect, _ctx: &mut ComponentContext<Self>) {
        self.last_rect.set(new_rect);
        // Reserve row 0 for the divider line.
        let rows = usize::from(new_rect.height.saturating_sub(1));
        if rows != self.last_rows.get() {
            self.last_rows.set(rows);
            self.on_viewport_rows.emit(rows);
        }
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        _ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if !matches!(phase, EventPhase::Target | EventPhase::Bubble) {
            return EventPropagation::Continue;
        }
        if let UiEvent::Mouse(mouse) = event {
            if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
                let rect = self.last_rect.get();
                // Row 0 is the separator; rows start at rect.y + 1.
                if mouse.row > rect.y && mouse.row < rect.y.saturating_add(rect.height) {
                    let vis_idx = usize::from(mouse.row - rect.y - 1);
                    let target = self.scroll_offset.saturating_add(vis_idx);
                    if target < self.filtered_len {
                        self.on_pick.emit(target);
                        return EventPropagation::Stop;
                    }
                }
            }
        }
        EventPropagation::Continue
    }

    fn render(&self, _props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();
        UiNode::empty()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        self.last_rect.set(area);

        let theme = self.theme.borrow();
        let buf = frame.buffer_mut();
        let max_w = usize::from(area.width);

        // Row 0: horizontal divider with right-aligned match count ("3/10").
        let count_text = format!(" {}/{} ", props.filtered.len(), props.commands.len());
        let count_w = str_display_width(&count_text);
        let div_style = theme.components.border.bg(theme.palette.bg_elevated);
        let count_style = theme.components.muted.bg(theme.palette.bg_elevated);

        for x in 0..max_w {
            if let Some(cell) = buf.cell_mut((area.x + x as u16, area.y)) {
                cell.set_symbol("─").set_style(div_style);
            }
        }
        if count_w <= max_w {
            let start_x = area.x + (max_w - count_w) as u16;
            draw_span(buf, start_x, area.y, count_w, &count_text, count_style);
        }

        let list_rows = usize::from(area.height.saturating_sub(1));
        if list_rows == 0 {
            return;
        }

        // Empty state.
        if props.filtered.is_empty() {
            let y = area.y + 1;
            draw_span(
                buf,
                area.x,
                y,
                max_w,
                &format!("  {}", props.empty_placeholder),
                theme.components.muted.bg(theme.palette.bg_elevated),
            );
            return;
        }

        for vis in 0..list_rows {
            let filtered_idx = props.scroll_offset.saturating_add(vis);
            let y = area.y + 1 + vis as u16;
            let Some(scored) = props.filtered.get(filtered_idx) else {
                break;
            };
            let Some(entry) = props.commands.get(scored.command_index) else {
                continue;
            };

            let is_selected = filtered_idx == props.selected;
            let row_style = if entry.disabled {
                theme.components.input_disabled
            } else if is_selected {
                theme.components.selection
            } else {
                theme.components.modal
            };
            let match_style = if entry.disabled {
                theme.components.input_disabled
            } else if is_selected {
                theme
                    .components
                    .selection
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                row_style
                    .fg(theme.palette.accent)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            };
            let muted_style = if is_selected {
                row_style
            } else {
                theme.components.muted.bg(theme.palette.bg_elevated)
            };
            let shortcut_style = if is_selected {
                row_style.add_modifier(Modifier::BOLD)
            } else {
                theme
                    .components
                    .muted
                    .bg(theme.palette.bg_elevated)
                    .fg(theme.palette.accent)
            };

            // Fill full row background.
            for x in area.x..area.x.saturating_add(area.width) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ").set_style(row_style);
                }
            }

            // Reserve space on the right for shortcut hint (if present).
            let shortcut_str = entry
                .shortcut
                .as_ref()
                .map(|s| format!(" {s} "))
                .unwrap_or_default();
            let shortcut_w = if shortcut_str.is_empty() {
                0
            } else {
                str_display_width(&shortcut_str)
            };
            let left_budget = if shortcut_w > 0 && shortcut_w + 4 < max_w {
                max_w - shortcut_w - 1
            } else {
                max_w
            };

            let mut col = 0usize;
            let prefix = if is_selected { "▸ " } else { "  " };
            col += draw_span(
                buf,
                area.x + col as u16,
                y,
                left_budget.saturating_sub(col),
                prefix,
                row_style,
            );

            if let Some(cat) = &entry.category {
                let cat_label = format!("[{cat}] ");
                col += draw_span(
                    buf,
                    area.x + col as u16,
                    y,
                    left_budget.saturating_sub(col),
                    &cat_label,
                    muted_style,
                );
            }

            // Draw title with highlighted fuzzy-matched character indices.
            for (ch_idx, ch) in entry.title.chars().enumerate() {
                if col >= left_budget {
                    break;
                }
                let mut tmp = [0u8; 4];
                let s = ch.encode_utf8(&mut tmp);
                let w = grapheme_width(s);
                if w == 0 {
                    continue;
                }
                if col + w > left_budget {
                    break;
                }
                let style = if scored.title_match_indices.binary_search(&ch_idx).is_ok() {
                    match_style
                } else {
                    row_style
                };
                let x = area.x + col as u16;
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(s).set_style(style);
                }
                for extra in 1..w {
                    if let Some(cell) = buf.cell_mut((x + extra as u16, y)) {
                        cell.set_symbol("").set_style(style);
                    }
                }
                col += w;
            }

            // Draw right-aligned shortcut hint.
            if shortcut_w > 0 && shortcut_w < max_w {
                let sx = area.x + (max_w - shortcut_w) as u16;
                draw_span(buf, sx, y, shortcut_w, &shortcut_str, shortcut_style);
            }
        }
    }
}

fn draw_span(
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

// ---------------------------------------------------------------------------
// CommandPalette composite component & builder
// ---------------------------------------------------------------------------

/// Properties configuring a [`CommandPaletteComponent`].
#[derive(Clone)]
pub struct CommandPaletteProps {
    /// Commands searchable in this palette.
    pub commands: Rc<[CommandEntry]>,
    /// Modal header title (default `"Command Palette"`).
    pub title: SharedStr,
    /// Input placeholder text (default `"Type a command..."`).
    pub placeholder: SharedStr,
    /// Placeholder displayed when no command matches the active query.
    pub empty_placeholder: SharedStr,
    /// Optional explicit [`OverlayId`] to close when a command executes (defaults to closing
    /// the topmost overlay via [`OverlayHandle::close_top`]).
    pub overlay_id: Option<OverlayId>,
    /// Whether executing a command automatically closes the palette overlay (default `true`).
    pub close_on_execute: bool,
    /// Optional global execution callback receiving the executed command's `id` ([`Action::ID`]).
    pub on_execute: Option<Callback<SharedStr>>,
    /// Optional callback fired whenever the filter query changes.
    pub on_query_change: Option<Callback<String>>,
}

impl fmt::Debug for CommandPaletteProps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandPaletteProps")
            .field("command_count", &self.commands.len())
            .field("title", &self.title)
            .field("placeholder", &self.placeholder)
            .field("close_on_execute", &self.close_on_execute)
            .finish()
    }
}

impl Default for CommandPaletteProps {
    fn default() -> Self {
        Self {
            commands: Rc::from([]),
            title: SharedStr::from("Command Palette"),
            placeholder: SharedStr::from("Type a command..."),
            empty_placeholder: SharedStr::from("No matching commands"),
            overlay_id: None,
            close_on_execute: true,
            on_execute: None,
            on_query_change: None,
        }
    }
}

impl Props for CommandPaletteProps {
    fn props_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.commands, &other.commands)
            && self.title == other.title
            && self.placeholder == other.placeholder
            && self.empty_placeholder == other.empty_placeholder
            && self.overlay_id == other.overlay_id
            && self.close_on_execute == other.close_on_execute
    }
}

/// Imperative messages accepted by [`CommandPaletteComponent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteMsg {
    /// Updates the filter query and re-runs fuzzy matching.
    SetQuery(String),
    /// Moves the highlighted result by a signed delta (`+1` down, `-1` up).
    MoveSelection(isize),
    /// Executes the currently highlighted command (if enabled).
    ExecuteSelected,
    /// Executes the command at `filtered_index` (e.g. from mouse click).
    ExecuteAt(usize),
    /// Updates the measured visible result row capacity from layout.
    SetViewportRows(usize),
}

/// Retained runtime component implementing the composite [`CommandPalette`] modal overlay.
pub struct CommandPaletteComponent {
    commands: Rc<[CommandEntry]>,
    query: String,
    filtered: Rc<[ScoredCommand]>,
    selected: usize,
    scroll_offset: usize,
    viewport_rows: usize,
    overlay_id: Option<OverlayId>,
    close_on_execute: bool,
    on_execute: Option<Callback<SharedStr>>,
    on_query_change: Option<Callback<String>>,
    theme: RefCell<Theme>,
}

impl fmt::Debug for CommandPaletteComponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandPaletteComponent")
            .field("query", &self.query)
            .field("filtered_len", &self.filtered.len())
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

impl CommandPaletteComponent {
    /// Returns the active filter query text.
    #[inline]
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns the currently filtered and ranked command results.
    #[inline]
    #[must_use]
    pub fn filtered(&self) -> &[ScoredCommand] {
        &self.filtered
    }

    /// Returns the currently highlighted index inside [`Self::filtered`].
    #[inline]
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    fn recompute_filter(&mut self) {
        self.filtered = filter_commands(&self.commands, &self.query).into();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    fn clamp_scroll(&mut self) {
        let len = self.filtered.len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(len - 1);
        let page = self.viewport_rows.max(1);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset.saturating_add(page) {
            self.scroll_offset = self.selected.saturating_sub(page.saturating_sub(1));
        }
        let max_scroll = len.saturating_sub(page);
        if self.scroll_offset > max_scroll {
            self.scroll_offset = max_scroll;
        }
    }

    fn move_selection(&mut self, delta: isize) -> bool {
        let len = self.filtered.len();
        if len == 0 {
            return false;
        }
        let prev = self.selected;
        let next = if delta >= 0 {
            self.selected.saturating_add(delta as usize).min(len - 1)
        } else {
            self.selected.saturating_sub(delta.unsigned_abs())
        };
        self.selected = next;
        self.clamp_scroll();
        self.selected != prev
    }

    fn execute_at(&mut self, filtered_idx: usize, ctx: &mut ComponentContext<Self>) -> bool {
        let Some(scored) = self.filtered.get(filtered_idx) else {
            return false;
        };
        let Some(entry) = self.commands.get(scored.command_index) else {
            return false;
        };
        if entry.disabled {
            return false;
        }

        let cmd_id = entry.id.clone();
        if let Some(handler) = &entry.handler {
            handler.emit(());
        }
        if let Some(on_exec) = &self.on_execute {
            on_exec.emit(cmd_id);
        }
        if self.close_on_execute {
            if let Some(id) = self.overlay_id {
                ctx.overlays().close(id);
            } else {
                ctx.overlays().close_top();
            }
        }
        true
    }
}

impl Component for CommandPaletteComponent {
    type Props = CommandPaletteProps;
    type Message = CommandPaletteMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let filtered: Rc<[ScoredCommand]> = filter_commands(&props.commands, "").into();
        Self {
            commands: Rc::clone(&props.commands),
            query: String::new(),
            filtered,
            selected: 0,
            scroll_offset: 0,
            viewport_rows: 10,
            overlay_id: props.overlay_id,
            close_on_execute: props.close_on_execute,
            on_execute: props.on_execute.clone(),
            on_query_change: props.on_query_change.clone(),
            theme: RefCell::new(Theme::default()),
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        let cmds_changed = !Rc::ptr_eq(&self.commands, &props.commands);
        self.commands = Rc::clone(&props.commands);
        self.overlay_id = props.overlay_id;
        self.close_on_execute = props.close_on_execute;
        self.on_execute = props.on_execute.clone();
        self.on_query_change = props.on_query_change.clone();
        if cmds_changed {
            self.recompute_filter();
        }
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            CommandPaletteMsg::SetQuery(query) => {
                if self.query != query {
                    self.query = query.clone();
                    self.recompute_filter();
                    if let Some(cb) = &self.on_query_change {
                        cb.emit(query);
                    }
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            CommandPaletteMsg::MoveSelection(delta) => {
                if self.move_selection(delta) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            CommandPaletteMsg::ExecuteSelected => {
                let idx = self.selected;
                if self.execute_at(idx, ctx) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            CommandPaletteMsg::ExecuteAt(idx) => {
                self.selected = idx.min(self.filtered.len().saturating_sub(1));
                self.clamp_scroll();
                if self.execute_at(idx, ctx) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            CommandPaletteMsg::SetViewportRows(rows) => {
                let next = rows.max(1);
                if self.viewport_rows != next {
                    self.viewport_rows = next;
                    self.clamp_scroll();
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
        }
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if !matches!(phase, EventPhase::Target | EventPhase::Bubble) {
            return EventPropagation::Continue;
        }
        if let UiEvent::Key(key) = event {
            if matches!(key.kind, KeyEventKind::Release) {
                return EventPropagation::Continue;
            }
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let page = self.viewport_rows.max(1) as isize;
            let msg = match key.code {
                KeyCode::Down => Some(CommandPaletteMsg::MoveSelection(1)),
                KeyCode::Up => Some(CommandPaletteMsg::MoveSelection(-1)),
                KeyCode::Char('n') | KeyCode::Char('N') if ctrl => {
                    Some(CommandPaletteMsg::MoveSelection(1))
                }
                KeyCode::Char('p') | KeyCode::Char('P') if ctrl => {
                    Some(CommandPaletteMsg::MoveSelection(-1))
                }
                KeyCode::PageDown => Some(CommandPaletteMsg::MoveSelection(page)),
                KeyCode::PageUp => Some(CommandPaletteMsg::MoveSelection(-page)),
                _ => None,
            };
            if let Some(m) = msg {
                // Queue through ComponentContext::callback so navigation orders strictly in FIFO
                // order behind any queued TextInput::on_change SetQuery messages.
                ctx.callback(move |()| m.clone()).emit(());
                return EventPropagation::Stop;
            }
        }
        EventPropagation::Continue
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();

        let on_change = ctx.callback(CommandPaletteMsg::SetQuery);
        let on_submit = ctx.callback(|_val: String| CommandPaletteMsg::ExecuteSelected);
        let on_pick = ctx.callback(CommandPaletteMsg::ExecuteAt);
        let on_viewport_rows = ctx.callback(CommandPaletteMsg::SetViewportRows);

        let input = TextInput::new()
            .key("command_palette_input")
            .value(self.query.clone())
            .placeholder(props.placeholder.clone())
            .bordered(false)
            .on_change(on_change)
            .on_submit(on_submit);

        let results_props = PaletteResultsProps {
            commands: Rc::clone(&self.commands),
            filtered: Rc::clone(&self.filtered),
            selected: self.selected,
            scroll_offset: self.scroll_offset,
            empty_placeholder: props.empty_placeholder.clone(),
            on_pick,
            on_viewport_rows,
        };
        let mut results_desc = ComponentDescriptor::of::<PaletteResultsComponent>(
            results_props,
            NodeKey::Explicit(Key::from("command_palette_results")),
        );
        results_desc.constraint = Some(Constraint::Fill(1));

        Container::new()
            .padding(Padding::all(1))
            .child(
                Column::new()
                    .child_with(Constraint::Length(1), input)
                    .child(UiNode::Component(results_desc)),
            )
            .into_node()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        let theme = self.theme.borrow();
        let title_str = format!(" {} ", props.title);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(theme.borders.modal)
            .border_style(theme.components.border_focused)
            .title(title_str)
            .title_style(theme.components.modal_title)
            .style(theme.components.modal);
        frame.render_widget(block, area);
    }
}

/// Declarative builder for a [`CommandPaletteComponent`] composite overlay widget.
#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    props: CommandPaletteProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
}

impl CommandPalette {
    /// Creates an empty [`CommandPalette`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`CommandPalette`] populated from a [`CommandRegistry`].
    #[must_use]
    pub fn from_registry(registry: CommandRegistry) -> Self {
        let mut palette = Self::new();
        palette.props.commands = registry.into_rc();
        palette
    }

    /// Returns the recommended [`ModalConfig`] for opening a [`CommandPalette`]:
    /// `trap_focus(true)`, `close_on_escape(true)`, `backdrop(true)`, `clear_background(true)`,
    /// and `auto_focus(true)` so typing starts immediately in the palette's [`TextInput`].
    #[inline]
    #[must_use]
    pub const fn default_modal_config() -> ModalConfig {
        ModalConfig::new()
            .trap_focus(true)
            .close_on_escape(true)
            .backdrop(true)
            .close_on_backdrop_click(true)
            .clear_background(true)
            .auto_focus(true)
            .width(Constraint::Percentage(60))
            .height(Constraint::Length(14))
            .alignment(Alignment::CENTER)
    }

    /// Builds a [`Keymap`] binding [`DEFAULT_PALETTE_SHORTCUT`] (`"ctrl+p"`) in
    /// [`KeyScope::Global`] to `open_action`.
    #[must_use]
    pub fn default_keymap<A>(open_action: A) -> Keymap<A> {
        Keymap::new().bind_in(KeyScope::Global, DEFAULT_PALETTE_SHORTCUT, open_action)
    }

    /// Replaces the command list from a shared slice.
    #[must_use]
    pub fn commands(mut self, commands: impl Into<Rc<[CommandEntry]>>) -> Self {
        self.props.commands = commands.into();
        self
    }

    /// Appends a single [`CommandEntry`].
    #[must_use]
    pub fn command(mut self, entry: CommandEntry) -> Self {
        let mut vec = self.props.commands.to_vec();
        vec.push(entry);
        self.props.commands = vec.into();
        self
    }

    /// Appends a command derived from a typed [`Action`]'s metadata (`A::ID`).
    #[must_use]
    pub fn action<A: Action>(self, title: impl Into<SharedStr>, handler: Callback<()>) -> Self {
        self.command(CommandEntry::from_action::<A>(title).on_execute(handler))
    }

    /// Sets the palette modal title.
    #[must_use]
    pub fn title(mut self, title: impl Into<SharedStr>) -> Self {
        self.props.title = title.into();
        self
    }

    /// Sets the query input placeholder text.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedStr>) -> Self {
        self.props.placeholder = placeholder.into();
        self
    }

    /// Sets the message displayed when no command matches the active query.
    #[must_use]
    pub fn empty_placeholder(mut self, text: impl Into<SharedStr>) -> Self {
        self.props.empty_placeholder = text.into();
        self
    }

    /// Configures whether executing a command automatically closes the palette (default `true`).
    #[inline]
    #[must_use]
    pub const fn close_on_execute(mut self, close: bool) -> Self {
        self.props.close_on_execute = close;
        self
    }

    /// Attaches a global callback receiving the executed command's ID ([`Action::ID`]).
    #[must_use]
    pub fn on_execute(mut self, callback: Callback<SharedStr>) -> Self {
        self.props.on_execute = Some(callback);
        self
    }

    /// Attaches a callback invoked whenever the search query changes.
    #[must_use]
    pub fn on_query_change(mut self, callback: Callback<String>) -> Self {
        self.props.on_query_change = Some(callback);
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

    /// Opens this palette via an [`OverlayHandle`] (such as `ctx.overlays()`) using
    /// [`CommandPalette::default_modal_config`] (`trap_focus(true)` and `auto_focus(true)`).
    pub fn open(self, overlays: &OverlayHandle) -> OverlayId {
        self.open_with_config(overlays, Self::default_modal_config())
    }

    /// Opens this palette via an [`OverlayHandle`] with a custom [`ModalConfig`].
    pub fn open_with_config(self, overlays: &OverlayHandle, config: ModalConfig) -> OverlayId {
        overlays.open_modal(config, self.into_node())
    }

    /// Opens this palette directly inside a [`Runtime`] using
    /// [`CommandPalette::default_modal_config`] and immediately reconciles the overlay stack.
    pub fn open_in_runtime(self, runtime: &mut Runtime) -> OverlayId {
        let id = runtime.open_modal(Self::default_modal_config(), self.into_node());
        runtime.reconcile_overlays();
        id
    }

    /// Builds a [`ComponentDescriptor`].
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let node_key = self
            .key
            .map_or(NodeKey::positional(0, 0), NodeKey::Explicit);
        let mut desc = ComponentDescriptor::of::<CommandPaletteComponent>(self.props, node_key);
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

impl From<CommandPalette> for UiNode {
    #[inline]
    fn from(palette: CommandPalette) -> Self {
        palette.into_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_match_scores_prefix_and_word_boundaries_higher() {
        let exact_prefix = fuzzy_match("cr", "Create Identity").expect("prefix matches");
        let mid_word = fuzzy_match("cr", "Secret Archive").expect("mid matches");
        assert!(exact_prefix.score > mid_word.score);
        assert_eq!(exact_prefix.matched_indices, vec![0, 1]);

        let initials = fuzzy_match("ci", "Create Identity").expect("initials match");
        assert_eq!(initials.matched_indices, vec![0, 7]);

        assert!(fuzzy_match("xyz", "Create Identity").is_none());
        assert_eq!(
            fuzzy_match("", "Anything"),
            Some(FuzzyMatch {
                score: 0,
                matched_indices: Vec::new(),
            })
        );
    }

    #[test]
    fn filter_commands_matches_title_action_id_and_keywords() {
        let cmds = vec![
            CommandEntry::new("identities.create", "Create Identity")
                .category("Identities")
                .keyword("new"),
            CommandEntry::new("identities.delete", "Delete Identity").category("Identities"),
            CommandEntry::new("theme.toggle", "Toggle Theme").keyword("dark"),
        ];

        let res = filter_commands(&cmds, "crid");
        assert_eq!(res.len(), 1);
        assert_eq!(cmds[res[0].command_index].id, "identities.create");

        let kw = filter_commands(&cmds, "dark");
        assert_eq!(kw.len(), 1);
        assert_eq!(cmds[kw[0].command_index].id, "theme.toggle");
    }
}
