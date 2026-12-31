//! Multi-line UTF-8 grapheme-cluster [`TextArea`] widget with 2D cursor navigation, word
//! jumps, multi-line selection, paste handling, placeholder, `FieldState<String>` binding,
//! semantic `Theme` styling, and automatic `Keymap` text-editing suppression (**RFC-0001 §8.3 & §11.3**).

use crate::binding::FieldBinding;
use crate::editor::{Cursor2D, MultiLineBuffer, grapheme_width};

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

/// Properties configuring a [`TextAreaComponent`].
#[derive(Clone, Debug)]
pub struct TextAreaProps {
    /// Initial multi-line text value (ignored if `field` is bound).
    pub value: String,
    /// Placeholder text rendered when the buffer is empty.
    pub placeholder: SharedStr,
    /// Optional title label rendered on the border when `bordered == true`.
    pub label: Option<SharedStr>,
    /// Whether the text area is disabled.
    pub disabled: bool,
    /// Whether the text area is read-only.
    pub read_only: bool,
    /// Whether to draw a themed border around the text area.
    pub bordered: bool,
    /// Whether to display line numbers in the left gutter.
    pub line_numbers: bool,
    /// Direct binding to a [`FieldState<String>`](nyrui_core::forms::FieldState).
    pub field: Option<FieldBinding<String>>,
    /// Callback invoked whenever the text contents change.
    pub on_change: Option<Callback<String>>,
    /// Callback invoked when the text area loses keyboard focus.
    pub on_blur: Option<Callback<()>>,
}

impl Default for TextAreaProps {
    fn default() -> Self {
        Self {
            value: String::new(),
            placeholder: SharedStr::Static(""),
            label: None,
            disabled: false,
            read_only: false,
            bordered: false,
            line_numbers: false,
            field: None,
            on_change: None,
            on_blur: None,
        }
    }
}

impl Props for TextAreaProps {
    fn props_eq(&self, other: &Self) -> bool {
        let field_eq = match (&self.field, &other.field) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        self.value == other.value
            && self.placeholder == other.placeholder
            && self.label == other.label
            && self.disabled == other.disabled
            && self.read_only == other.read_only
            && self.bordered == other.bordered
            && self.line_numbers == other.line_numbers
            && field_eq
    }
}

/// Imperative messages accepted by [`TextAreaComponent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextAreaMsg {
    /// Replaces the entire text buffer contents.
    SetValue(String),
    /// Clears all text in the buffer.
    Clear,
    /// Selects all text across all lines.
    SelectAll,
}

/// Retained runtime component implementing multi-line UTF-8 grapheme text editing.
#[derive(Debug)]
pub struct TextAreaComponent {
    buffer: RefCell<MultiLineBuffer>,
    focused: bool,
    disabled: bool,
    read_only: bool,
    bordered: bool,
    line_numbers: bool,
    field: Option<FieldBinding<String>>,
    on_change: Option<Callback<String>>,
    on_blur: Option<Callback<()>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl TextAreaComponent {
    /// Returns the joined multi-line text value (`\n`-delimited).
    #[must_use]
    pub fn value(&self) -> String {
        self.buffer.borrow().text()
    }

    /// Returns the current 2D grapheme cursor coordinate `(row, col)`.
    #[must_use]
    pub fn cursor(&self) -> Cursor2D {
        self.buffer.borrow().cursor()
    }

    /// Returns the active 2D selection range `(start, end)`, if any.
    #[must_use]
    pub fn selection_range(&self) -> Option<(Cursor2D, Cursor2D)> {
        self.buffer.borrow().selection_range()
    }

    /// Returns the currently selected text, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        self.buffer.borrow().selected_text()
    }

    /// Returns `true` if this text area currently holds keyboard focus.
    #[inline]
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    fn sync_from_field(&self) {
        if let Some(binding) = &self.field {
            let field_val = binding.value();
            let mut buf = self.buffer.borrow_mut();
            if buf.text() != field_val {
                buf.set_text(&field_val);
            }
        }
    }

    fn emit_change(&self) {
        let current = self.buffer.borrow().text();
        if let Some(binding) = &self.field {
            binding.set_value(current.clone());
        }
        if let Some(cb) = &self.on_change {
            cb.emit(current);
        }
    }

    fn gutter_width(&self) -> u16 {
        if !self.line_numbers {
            return 0;
        }
        let line_count = self.buffer.borrow().lines().len().max(1);
        let digits = line_count.to_string().len();
        (digits + 1) as u16
    }

    fn text_area_rect(&self, area: Rect) -> Rect {
        let inner = if self.bordered && area.width >= 2 && area.height >= 2 {
            Rect::new(
                area.x.saturating_add(1),
                area.y.saturating_add(1),
                area.width.saturating_sub(2),
                area.height.saturating_sub(2),
            )
        } else {
            area
        };
        let gutter = self.gutter_width().min(inner.width);
        Rect::new(
            inner.x.saturating_add(gutter),
            inner.y,
            inner.width.saturating_sub(gutter),
            inner.height,
        )
    }
}

impl Component for TextAreaComponent {
    type Props = TextAreaProps;
    type Message = TextAreaMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let initial = props
            .field
            .as_ref()
            .map_or_else(|| props.value.clone(), FieldBinding::value);
        Self {
            buffer: RefCell::new(MultiLineBuffer::new(&initial)),
            focused: false,
            disabled: props.disabled,
            read_only: props.read_only,
            bordered: props.bordered,
            line_numbers: props.line_numbers,
            field: props.field.clone(),
            on_change: props.on_change.clone(),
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
        self.bordered = props.bordered;
        self.line_numbers = props.line_numbers;
        self.field = props.field.clone();
        self.on_change = props.on_change.clone();
        self.on_blur = props.on_blur.clone();

        if let Some(binding) = &self.field {
            let field_val = binding.value();
            let mut buf = self.buffer.borrow_mut();
            if buf.text() != field_val {
                buf.set_text(&field_val);
            }
        } else if self.buffer.borrow().text() != props.value {
            self.buffer.borrow_mut().set_text(&props.value);
        }
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            TextAreaMsg::SetValue(val) => {
                self.buffer.borrow_mut().set_text(&val);
                self.emit_change();
                ShouldRender::Yes
            }
            TextAreaMsg::Clear => {
                self.buffer.borrow_mut().set_text("");
                self.emit_change();
                ShouldRender::Yes
            }
            TextAreaMsg::SelectAll => {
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
                if self.buffer.borrow_mut().insert_str(text) {
                    self.emit_change();
                    ctx.invalidate();
                }
                EventPropagation::Stop
            }
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                let text_rect = self.text_area_rect(self.last_rect.get());
                if mouse.column >= text_rect.x
                    && mouse.column < text_rect.x.saturating_add(text_rect.width)
                    && mouse.row >= text_rect.y
                    && mouse.row < text_rect.y.saturating_add(text_rect.height)
                {
                    let rel_col = usize::from(mouse.column.saturating_sub(text_rect.x));
                    let rel_row = usize::from(mouse.row.saturating_sub(text_rect.y));
                    self.buffer.borrow_mut().click_cell(rel_col, rel_row);
                    ctx.invalidate();
                    return EventPropagation::Stop;
                }
                EventPropagation::Continue
            }
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let alt = key.modifiers.contains(KeyModifiers::ALT);
                let word_mod = ctrl || alt;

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
                    KeyCode::Up => {
                        self.buffer.borrow_mut().move_up(shift);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Down => {
                        self.buffer.borrow_mut().move_down(shift);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Home => {
                        self.buffer.borrow_mut().move_home(shift, ctrl);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::End => {
                        self.buffer.borrow_mut().move_end(shift, ctrl);
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Char('a') | KeyCode::Char('A') if ctrl && !alt => {
                        self.buffer.borrow_mut().select_all();
                        ctx.invalidate();
                        EventPropagation::Stop
                    }
                    KeyCode::Char('c') | KeyCode::Char('C') if ctrl && !alt => {
                        let to_copy = {
                            let buf = self.buffer.borrow();
                            buf.selected_text().or_else(|| {
                                (!buf.is_empty()).then(|| buf.text())
                            })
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
                        EventPropagation::Stop
                    }
                    KeyCode::Char('x') | KeyCode::Char('X') if ctrl && !alt => {
                        if !self.read_only {
                            let (to_copy, had_selection) = {
                                let buf = self.buffer.borrow();
                                match buf.selected_text() {
                                    Some(sel) => (Some(sel), true),
                                    None if !buf.is_empty() => (Some(buf.text()), false),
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
                                        buf.set_text("");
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
                                if self.buffer.borrow_mut().insert_str(&text) {
                                    self.emit_change();
                                    ctx.invalidate();
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Enter => {
                        if !self.read_only && self.buffer.borrow_mut().insert_newline() {
                            self.emit_change();
                            ctx.invalidate();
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
                        if !self.read_only && self.buffer.borrow_mut().delete() {
                            self.emit_change();
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Char(ch) if !ctrl && !alt => {
                        if !self.read_only && self.buffer.borrow_mut().insert_char(ch) {
                            self.emit_change();
                            ctx.invalidate();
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

        let buf = frame.buffer_mut();
        for y in inner.y..inner.y.saturating_add(inner.height) {
            for x in inner.x..inner.x.saturating_add(inner.width) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ").set_style(base_style);
                }
            }
        }

        let gutter = self.gutter_width().min(inner.width);
        let text_x = inner.x.saturating_add(gutter);
        let text_w = usize::from(inner.width.saturating_sub(gutter));
        let text_h = usize::from(inner.height);
        if text_w == 0 || text_h == 0 {
            return;
        }

        let mut state_buf = self.buffer.borrow_mut();
        state_buf.ensure_cursor_visible(text_w, text_h);
        let (scroll_row, scroll_col) = state_buf.scroll_offset();
        let cursor = state_buf.cursor();
        let selection = state_buf.selection_range();

        if state_buf.is_empty() {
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
                if col + w > text_w {
                    break;
                }
                if let Some(cell) = buf.cell_mut((text_x + col as u16, inner.y)) {
                    cell.set_symbol(g).set_style(ph_style);
                }
                col += w;
            }
            if self.focused && !self.disabled {
                if let Some(cell) = buf.cell_mut((text_x, inner.y)) {
                    cell.set_style(base_style.add_modifier(Modifier::REVERSED));
                }
            }
            return;
        }

        for vis_row in 0..text_h {
            let row_idx = scroll_row + vis_row;
            if row_idx >= state_buf.lines().len() {
                break;
            }
            let y = inner.y + vis_row as u16;

            // Optional line-number gutter
            if gutter > 0 {
                let num_str = format!(
                    "{:>width$} ",
                    row_idx + 1,
                    width = usize::from(gutter.saturating_sub(1))
                );
                for (i, ch) in num_str.chars().take(usize::from(gutter)).enumerate() {
                    if let Some(cell) = buf.cell_mut((inner.x + i as u16, y)) {
                        let mut enc = [0u8; 4];
                        cell.set_symbol(ch.encode_utf8(&mut enc))
                            .set_style(theme.components.muted);
                    }
                }
            }

            let line = &state_buf.lines()[row_idx];
            let mut abs_col = 0usize;
            let mut cursor_drawn = false;

            for (col_idx, g) in line.graphemes(true).enumerate() {
                let w = grapheme_width(g);
                if w == 0 {
                    continue;
                }
                let end_col = abs_col + w;
                if end_col <= scroll_col {
                    abs_col = end_col;
                    continue;
                }
                if abs_col >= scroll_col + text_w {
                    break;
                }
                let rel_col = abs_col.saturating_sub(scroll_col);
                if rel_col + w > text_w {
                    break;
                }

                let pos = Cursor2D::new(row_idx, col_idx);
                let is_selected = selection.is_some_and(|(s, e)| pos >= s && pos < e);
                let is_cursor = self.focused && !self.disabled && pos == cursor;
                let cell_style = if is_cursor {
                    cursor_drawn = true;
                    base_style.add_modifier(Modifier::REVERSED)
                } else if is_selected {
                    theme.components.selection
                } else {
                    base_style
                };

                let x = text_x + rel_col as u16;
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(g).set_style(cell_style);
                }
                for extra in 1..w {
                    if let Some(cell) = buf.cell_mut((x + extra as u16, y)) {
                        cell.set_symbol("").set_style(cell_style);
                    }
                }
                abs_col = end_col;
            }

            // Trailing cursor block at end of active line
            if self.focused
                && !self.disabled
                && row_idx == cursor.row
                && !cursor_drawn
                && abs_col >= scroll_col
                && abs_col < scroll_col + text_w
            {
                let x = text_x + (abs_col - scroll_col) as u16;
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_style(base_style.add_modifier(Modifier::REVERSED));
                }
            }
        }
    }
}

/// Declarative builder for a multi-line [`TextAreaComponent`] (**RFC-0001 §8.3 & §11.3**).
#[derive(Clone, Debug, Default)]
pub struct TextArea {
    props: TextAreaProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl TextArea {
    /// Creates a new empty [`TextArea`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the initial multi-line text value.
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

    /// Disables or enables the text area.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Marks the text area read-only.
    #[inline]
    #[must_use]
    pub const fn read_only(mut self, read_only: bool) -> Self {
        self.props.read_only = read_only;
        self
    }

    /// Enables or disables themed borders around the text area.
    #[inline]
    #[must_use]
    pub const fn bordered(mut self, bordered: bool) -> Self {
        self.props.bordered = bordered;
        self
    }

    /// Enables or disables the line-number gutter.
    #[inline]
    #[must_use]
    pub const fn line_numbers(mut self, line_numbers: bool) -> Self {
        self.props.line_numbers = line_numbers;
        self
    }

    /// Binds this text area directly to a [`FieldState<String>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field(mut self, field: impl Into<FieldBinding<String>>) -> Self {
        self.props.field = Some(field.into());
        self
    }

    /// Registers a callback invoked whenever the text contents change.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<String>) -> Self {
        self.props.on_change = Some(callback);
        self
    }

    /// Registers a callback invoked when the text area loses focus.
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
        let mut desc = ComponentDescriptor::of::<TextAreaComponent>(self.props, node_key);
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

impl From<TextArea> for UiNode {
    #[inline]
    fn from(area: TextArea) -> Self {
        area.into_node()
    }
}
