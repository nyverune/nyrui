//! Single-line UTF-8 grapheme-cluster [`TextInput`] widget with word jumps, selection,
//! paste handling, placeholder, password masking, `FieldState<String>` binding, semantic
//! `Theme` styling, and automatic `Keymap` text-editing suppression (**RFC-0001 §8.3 & §11.3**).

use crate::binding::FieldBinding;
use crate::editor::{SingleLineBuffer, grapheme_width};

use nyrui_core::callback::Callback;
use nyrui_core::clipboard::{Clipboard, ClipboardProvider, OsClipboard};
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Borders};
use std::cell::{Cell, RefCell};
use unicode_segmentation::UnicodeSegmentation;

/// Default password masking character (`'•'`).
pub const DEFAULT_MASK_CHAR: char = '•';

/// Properties configuring a [`TextInputComponent`].
#[derive(Clone, Debug)]
pub struct TextInputProps {
    /// Initial text value (ignored if `field` is bound, which acts as the source of truth).
    pub value: String,
    /// Placeholder text rendered when the input is empty.
    pub placeholder: SharedStr,
    /// Optional label rendered as border title when `bordered == true`.
    pub label: Option<SharedStr>,
    /// Whether input characters are masked (e.g. for passphrases/passwords).
    pub password: bool,
    /// Character rendered for each grapheme cluster when `password == true`.
    pub mask_char: char,
    /// Whether the input is disabled (non-focusable, non-editable).
    pub disabled: bool,
    /// Whether the input is read-only (focusable and selectable, but edits are ignored).
    pub read_only: bool,
    /// Whether to draw a themed border around the input box.
    pub bordered: bool,
    /// Optional maximum length in extended grapheme clusters.
    pub max_length: Option<usize>,
    /// Direct binding to a [`FieldState<String>`](nyrui_core::forms::FieldState).
    pub field: Option<FieldBinding<String>>,
    /// Callback invoked whenever the text value changes.
    pub on_change: Option<Callback<String>>,
    /// Callback invoked when the user presses `Enter`.
    pub on_submit: Option<Callback<String>>,
    /// Callback invoked when the input loses keyboard focus.
    pub on_blur: Option<Callback<()>>,
}

impl Default for TextInputProps {
    fn default() -> Self {
        Self {
            value: String::new(),
            placeholder: SharedStr::Static(""),
            label: None,
            password: false,
            mask_char: DEFAULT_MASK_CHAR,
            disabled: false,
            read_only: false,
            bordered: false,
            max_length: None,
            field: None,
            on_change: None,
            on_submit: None,
            on_blur: None,
        }
    }
}

impl Props for TextInputProps {
    fn props_eq(&self, other: &Self) -> bool {
        let field_eq = match (&self.field, &other.field) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        self.value == other.value
            && self.placeholder == other.placeholder
            && self.label == other.label
            && self.password == other.password
            && self.mask_char == other.mask_char
            && self.disabled == other.disabled
            && self.read_only == other.read_only
            && self.bordered == other.bordered
            && self.max_length == other.max_length
            && field_eq
    }
}

/// Imperative messages accepted by [`TextInputComponent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextInputMsg {
    /// Replaces the text buffer contents.
    SetValue(String),
    /// Clears the text buffer.
    Clear,
    /// Selects all text in the input.
    SelectAll,
}

/// Retained runtime component implementing single-line UTF-8 grapheme text editing.
#[derive(Debug)]
pub struct TextInputComponent {
    buffer: RefCell<SingleLineBuffer>,
    focused: bool,
    disabled: bool,
    read_only: bool,
    password: bool,
    mask_char: char,
    max_length: Option<usize>,
    bordered: bool,
    field: Option<FieldBinding<String>>,
    on_change: Option<Callback<String>>,
    on_submit: Option<Callback<String>>,
    on_blur: Option<Callback<()>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl TextInputComponent {
    /// Returns the current text value held by this input.
    #[must_use]
    pub fn value(&self) -> String {
        self.buffer.borrow().text().to_string()
    }

    /// Returns the current cursor position as an extended grapheme index.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.buffer.borrow().cursor()
    }

    /// Returns the active selection range `(start, end)` in grapheme indices, if any.
    #[must_use]
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        self.buffer.borrow().selection_range()
    }

    /// Returns the currently selected text slice, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        self.buffer.borrow().selected_text().map(str::to_string)
    }

    /// Returns `true` if this input currently holds keyboard focus.
    #[inline]
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    fn mask_option(&self) -> Option<char> {
        self.password.then_some(self.mask_char)
    }

    fn sync_from_field(&self) {
        if let Some(binding) = &self.field {
            let field_val = binding.value();
            let mut buf = self.buffer.borrow_mut();
            if buf.text() != field_val {
                buf.set_text(field_val);
            }
        }
    }

    fn emit_change(&self) {
        let current = self.buffer.borrow().text().to_string();
        if let Some(binding) = &self.field {
            binding.set_value(current.clone());
        }
        if let Some(cb) = &self.on_change {
            cb.emit(current);
        }
    }

    fn inner_area(&self, area: Rect) -> Rect {
        if self.bordered && area.width >= 2 && area.height >= 2 {
            Rect::new(
                area.x.saturating_add(1),
                area.y.saturating_add(1),
                area.width.saturating_sub(2),
                area.height.saturating_sub(2),
            )
        } else {
            area
        }
    }
}

impl Component for TextInputComponent {
    type Props = TextInputProps;
    type Message = TextInputMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let initial = props
            .field
            .as_ref()
            .map_or_else(|| props.value.clone(), FieldBinding::value);
        Self {
            buffer: RefCell::new(SingleLineBuffer::new(initial)),
            focused: false,
            disabled: props.disabled,
            read_only: props.read_only,
            password: props.password,
            mask_char: props.mask_char,
            max_length: props.max_length,
            bordered: props.bordered,
            field: props.field.clone(),
            on_change: props.on_change.clone(),
            on_submit: props.on_submit.clone(),
            on_blur: props.on_blur.clone(),
            last_rect: Cell::new(Rect::ZERO),
            theme: RefCell::new(Theme::default()),
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.disabled = props.disabled;
        self.read_only = props.read_only;
        self.password = props.password;
        self.mask_char = props.mask_char;
        self.max_length = props.max_length;
        self.bordered = props.bordered;
        self.field = props.field.clone();
        self.on_change = props.on_change.clone();
        self.on_submit = props.on_submit.clone();
        self.on_blur = props.on_blur.clone();

        if let Some(binding) = &self.field {
            let field_val = binding.value();
            let mut buf = self.buffer.borrow_mut();
            if buf.text() != field_val {
                buf.set_text(field_val);
            }
        } else if self.buffer.borrow().text() != props.value {
            self.buffer.borrow_mut().set_text(props.value.clone());
        }
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            TextInputMsg::SetValue(val) => {
                self.buffer.borrow_mut().set_text(val);
                self.emit_change();
                ShouldRender::Yes
            }
            TextInputMsg::Clear => {
                self.buffer.borrow_mut().set_text(String::new());
                self.emit_change();
                ShouldRender::Yes
            }
            TextInputMsg::SelectAll => {
                self.buffer.borrow_mut().select_all();
                ShouldRender::Yes
            }
        }
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = true;
        ctx.invalidate();
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = false;
        self.buffer.borrow_mut().clear_selection();
        if let Some(binding) = &self.field {
            binding.blur();
        }
        if let Some(cb) = &self.on_blur {
            cb.emit(());
        }
        ctx.invalidate();
    }

    fn on_resize(&mut self, _old: Rect, new_rect: Rect, _ctx: &mut ComponentContext<Self>) {
        self.last_rect.set(new_rect);
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase != EventPhase::Target || self.disabled {
            return EventPropagation::Continue;
        }
        self.sync_from_field();

        match event {
            UiEvent::Paste(text) => {
                if self.read_only {
                    return EventPropagation::Stop;
                }
                let changed = self.buffer.borrow_mut().insert_str(text, self.max_length);
                if changed {
                    self.emit_change();
                    ctx.invalidate();
                }
                EventPropagation::Stop
            }
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                let inner = self.inner_area(self.last_rect.get());
                if mouse.column >= inner.x && mouse.column < inner.x.saturating_add(inner.width) {
                    let rel_col = usize::from(mouse.column.saturating_sub(inner.x));
                    let mask = self.mask_option();
                    self.buffer.borrow_mut().click_col(rel_col, mask);
                    ctx.invalidate();
                    return EventPropagation::Stop;
                }
                EventPropagation::Continue
            }
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                let word_mod = key.modifiers.contains(KeyModifiers::CONTROL)
                    || key.modifiers.contains(KeyModifiers::ALT);
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let alt = key.modifiers.contains(KeyModifiers::ALT);

                match key.code {
                    KeyCode::Left => {
                        let mut buf = self.buffer.borrow_mut();
                        if word_mod {
                            buf.move_word_left(shift);
                        } else {
                            buf.move_left(shift);
                        }
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Right => {
                        let mut buf = self.buffer.borrow_mut();
                        if word_mod {
                            buf.move_word_right(shift);
                        } else {
                            buf.move_right(shift);
                        }
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Home => {
                        self.buffer.borrow_mut().move_home(shift);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::End => {
                        self.buffer.borrow_mut().move_end(shift);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Char('a') | KeyCode::Char('A') if ctrl && !alt => {
                        self.buffer.borrow_mut().select_all();
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Char('c') | KeyCode::Char('C') if ctrl && !alt => {
                        if !self.password {
                            let to_copy = {
                                let buf = self.buffer.borrow();
                                buf.selected_text()
                                    .map(str::to_string)
                                    .or_else(|| (!buf.text().is_empty()).then(|| buf.text().to_string()))
                            };
                            if let Some(text) = to_copy {
                                if let Some(cb) = ctx
                                    .app_context()
                                    .and_then(|app| app.service::<Clipboard>().cloned())
                                {
                                    let _ = cb.set_text(&text);
                                } else {
                                    let _ = OsClipboard.set_text(&text);
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Char('x') | KeyCode::Char('X') if ctrl && !alt => {
                        if !self.password && !self.read_only {
                            let (to_copy, had_selection) = {
                                let buf = self.buffer.borrow();
                                match buf.selected_text() {
                                    Some(sel) => (Some(sel.to_string()), true),
                                    None if !buf.text().is_empty() => {
                                        (Some(buf.text().to_string()), false)
                                    }
                                    None => (None, false),
                                }
                            };
                            if let Some(text) = to_copy {
                                if let Some(cb) = ctx
                                    .app_context()
                                    .and_then(|app| app.service::<Clipboard>().cloned())
                                {
                                    let _ = cb.set_text(&text);
                                } else {
                                    let _ = OsClipboard.set_text(&text);
                                }
                                let changed = {
                                    let mut buf = self.buffer.borrow_mut();
                                    if had_selection {
                                        buf.delete_selection()
                                    } else {
                                        buf.set_text(String::new());
                                        true
                                    }
                                };
                                if changed {
                                    self.emit_change();
                                    ctx.invalidate();
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Char('v') | KeyCode::Char('V') if ctrl && !alt => {
                        if !self.read_only {
                            let pasted = if let Some(cb) = ctx
                                .app_context()
                                .and_then(|app| app.service::<Clipboard>().cloned())
                            {
                                cb.get_text().ok()
                            } else {
                                OsClipboard.get_text().ok()
                            };
                            if let Some(text) = pasted {
                                let changed =
                                    self.buffer.borrow_mut().insert_str(&text, self.max_length);
                                if changed {
                                    self.emit_change();
                                    ctx.invalidate();
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Backspace => {
                        if !self.read_only {
                            let changed = if word_mod {
                                self.buffer.borrow_mut().backspace_word()
                            } else {
                                self.buffer.borrow_mut().backspace()
                            };
                            if changed {
                                self.emit_change();
                                ctx.invalidate();
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Delete => {
                        if !self.read_only {
                            let changed = if word_mod {
                                self.buffer.borrow_mut().delete_word()
                            } else {
                                self.buffer.borrow_mut().delete()
                            };
                            if changed {
                                self.emit_change();
                                ctx.invalidate();
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Enter => {
                        if let Some(cb) = &self.on_submit {
                            cb.emit(self.buffer.borrow().text().to_string());
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Char(ch) if !ctrl && !alt => {
                        if !self.read_only {
                            let changed = self.buffer.borrow_mut().insert_char(ch, self.max_length);
                            if changed {
                                self.emit_change();
                                ctx.invalidate();
                            }
                        }
                        EventPropagation::Stop
                    }
                    _ => EventPropagation::Continue,
                }
            }
            _ => EventPropagation::Continue,
        }
    }

    fn render(&self, _props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();
        self.sync_from_field();
        UiNode::empty()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        self.last_rect.set(area);
        self.sync_from_field();

        let theme = self.theme.borrow();
        let has_error = self.field.as_ref().is_some_and(FieldBinding::has_errors);

        let base_style = if self.disabled {
            theme.components.input_disabled
        } else if has_error {
            theme.components.input_error
        } else if self.focused {
            theme.components.input_focused
        } else {
            theme.components.input
        };

        let inner = if props.bordered && area.width >= 2 && area.height >= 2 {
            let border_style = if self.disabled {
                theme.components.input_disabled
            } else if has_error {
                theme.components.input_error
            } else if self.focused {
                theme.components.border_focused
            } else {
                theme.components.border
            };
            let mut block = Block::default()
                .borders(Borders::ALL)
                .border_set(if self.focused {
                    theme.borders.focused
                } else {
                    theme.borders.normal
                })
                .border_style(border_style)
                .style(base_style);
            if let Some(label) = &props.label {
                block = block.title(label.as_str());
            }
            let inner_area = block.inner(area);
            frame.render_widget(block, area);
            inner_area
        } else {
            area
        };

        if inner.is_empty() {
            return;
        }

        // Fill background cells of the inner viewport.
        let buf = frame.buffer_mut();
        for y in inner.y..inner.y.saturating_add(inner.height) {
            for x in inner.x..inner.x.saturating_add(inner.width) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ").set_style(base_style);
                }
            }
        }

        let mask = self.mask_option();
        let viewport_w = usize::from(inner.width);
        let mut state_buf = self.buffer.borrow_mut();
        state_buf.ensure_cursor_visible(viewport_w, mask);
        let scroll_col = state_buf.scroll_col();
        let cursor_idx = state_buf.cursor();
        let selection = state_buf.selection_range();
        let text = state_buf.text();

        if text.is_empty() {
            // Render placeholder text
            let ph_style = if self.disabled {
                theme.components.input_disabled
            } else {
                theme.components.input_placeholder
            };
            let mut col = 0usize;
            for g in props.placeholder.as_str().graphemes(true) {
                let w = grapheme_width(g);
                if w == 0 {
                    continue;
                }
                if col + w > viewport_w {
                    break;
                }
                let x = inner.x + col as u16;
                if let Some(cell) = buf.cell_mut((x, inner.y)) {
                    cell.set_symbol(g).set_style(ph_style);
                }
                col += w;
            }
            if self.focused && !self.disabled {
                if let Some(cell) = buf.cell_mut((inner.x, inner.y)) {
                    cell.set_style(base_style.add_modifier(Modifier::REVERSED));
                }
            }
            return;
        }

        let mask_str = mask.map(|c| c.to_string());
        let mask_w = mask_str.as_deref().map_or(1, |s| grapheme_width(s).max(1));

        let mut abs_col = 0usize;
        let mut cursor_drawn = false;

        for (idx, g) in text.graphemes(true).enumerate() {
            let (display_sym, w) = match &mask_str {
                Some(m) => (m.as_str(), mask_w),
                None => (g, grapheme_width(g)),
            };
            if w == 0 {
                continue;
            }
            let end_col = abs_col + w;
            if end_col <= scroll_col {
                abs_col = end_col;
                continue;
            }
            if abs_col >= scroll_col + viewport_w {
                break;
            }
            let rel_col = abs_col.saturating_sub(scroll_col);
            if rel_col + w > viewport_w {
                break;
            }

            let is_selected = selection.is_some_and(|(s, e)| idx >= s && idx < e);
            let is_cursor = self.focused && !self.disabled && idx == cursor_idx;
            let cell_style = if is_cursor {
                cursor_drawn = true;
                base_style.add_modifier(Modifier::REVERSED)
            } else if is_selected {
                theme.components.selection
            } else {
                base_style
            };

            let x = inner.x + rel_col as u16;
            if let Some(cell) = buf.cell_mut((x, inner.y)) {
                cell.set_symbol(display_sym).set_style(cell_style);
            }
            // Clear continuation cells for double-width graphemes so stale symbols never show.
            for extra in 1..w {
                if let Some(cell) = buf.cell_mut((x + extra as u16, inner.y)) {
                    cell.set_symbol("").set_style(cell_style);
                }
            }

            abs_col = end_col;
        }

        // Render trailing cursor block when cursor is at the end of the text.
        if self.focused && !self.disabled && !cursor_drawn {
            let cursor_col = state_buf.cursor_display_col(mask);
            if cursor_col >= scroll_col && cursor_col < scroll_col + viewport_w {
                let x = inner.x + (cursor_col - scroll_col) as u16;
                if let Some(cell) = buf.cell_mut((x, inner.y)) {
                    let cursor_style = base_style.add_modifier(Modifier::REVERSED);
                    cell.set_style(cursor_style);
                }
            }
        }
    }
}

/// Declarative builder for a single-line [`TextInputComponent`] (**RFC-0001 §8.3 & §11.3**).
#[derive(Clone, Debug, Default)]
pub struct TextInput {
    props: TextInputProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl TextInput {
    /// Creates a new empty [`TextInput`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the initial text value.
    #[must_use]
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.props.value = value.into();
        self
    }

    /// Sets the placeholder text displayed when empty.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedStr>) -> Self {
        self.props.placeholder = placeholder.into();
        self
    }

    /// Sets an optional title label displayed on the border when `bordered(true)`.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedStr>) -> Self {
        self.props.label = Some(label.into());
        self
    }

    /// Enables or disables password masking (default mask `'•'`).
    #[inline]
    #[must_use]
    pub const fn password(mut self, password: bool) -> Self {
        self.props.password = password;
        self
    }

    /// Sets a custom password mask character and enables password mode.
    #[inline]
    #[must_use]
    pub const fn mask_char(mut self, ch: char) -> Self {
        self.props.mask_char = ch;
        self.props.password = true;
        self
    }

    /// Disables or enables the input.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Marks the input read-only (cursor navigation/selection works, edits are blocked).
    #[inline]
    #[must_use]
    pub const fn read_only(mut self, read_only: bool) -> Self {
        self.props.read_only = read_only;
        self
    }

    /// Enables or disables themed borders around the input.
    #[inline]
    #[must_use]
    pub const fn bordered(mut self, bordered: bool) -> Self {
        self.props.bordered = bordered;
        self
    }

    /// Sets an optional maximum grapheme-cluster length.
    #[inline]
    #[must_use]
    pub const fn max_length(mut self, max_length: usize) -> Self {
        self.props.max_length = Some(max_length);
        self
    }

    /// Binds this input directly to a [`FieldState<String>`](nyrui_core::forms::FieldState)
    /// via [`FieldBinding<String>`].
    #[must_use]
    pub fn field(mut self, field: impl Into<FieldBinding<String>>) -> Self {
        self.props.field = Some(field.into());
        self
    }

    /// Registers a callback invoked whenever the value changes.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<String>) -> Self {
        self.props.on_change = Some(callback);
        self
    }

    /// Registers a callback invoked when the user presses `Enter`.
    #[must_use]
    pub fn on_submit(mut self, callback: Callback<String>) -> Self {
        self.props.on_submit = Some(callback);
        self
    }

    /// Registers a callback invoked when the input loses focus.
    #[must_use]
    pub fn on_blur(mut self, callback: Callback<()>) -> Self {
        self.props.on_blur = Some(callback);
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

    /// Sets the explicit `tab_index` priority.
    #[inline]
    #[must_use]
    pub const fn tab_index(mut self, tab_index: i16) -> Self {
        self.tab_index = Some(tab_index);
        self
    }

    /// Builds a [`ComponentDescriptor`] with `FOCUSABLE`, `DISABLED`, and `TEXT_INPUT` flags
    /// configured automatically for `FocusManager` and `Keymap` suppression.
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let node_key = self
            .key
            .map_or(NodeKey::positional(0, 0), NodeKey::Explicit);
        let editable = !self.props.disabled && !self.props.read_only;
        let disabled = self.props.disabled;
        let mut desc = ComponentDescriptor::of::<TextInputComponent>(self.props, node_key);
        desc.constraint = self.constraint;
        desc.focus.focusable = Some(true);
        desc.focus.disabled = Some(disabled);
        desc.focus.text_input = Some(editable);
        desc.focus.tab_index = self.tab_index;
        desc
    }

    /// Converts this builder into a [`UiNode`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl From<TextInput> for UiNode {
    #[inline]
    fn from(input: TextInput) -> Self {
        input.into_node()
    }
}
