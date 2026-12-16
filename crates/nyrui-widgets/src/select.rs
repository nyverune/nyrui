//! Typed [`Select<T>`] dropdown selector widget with keyboard/mouse navigation, direct
//! `FieldState<T>` / `FieldState<Option<T>>` binding, and semantic `Theme` styling
//! (**RFC-0001 §11.1 & §11.3**).

use crate::binding::{FieldBinding, SelectOption};
use crate::editor::grapheme_width;

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEventKind, MouseButton, MouseEventKind, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use std::cell::{Cell, RefCell};
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;

/// Properties configuring a [`SelectComponent<T>`].
#[derive(Clone)]
pub struct SelectProps<T: Clone + PartialEq + 'static> {
    /// Ordered selectable dropdown choices.
    pub options: Vec<SelectOption<T>>,
    /// Initial selected value (ignored if `field` or `field_opt` is bound).
    pub selected: Option<T>,
    /// Placeholder text displayed when no option is selected.
    pub placeholder: SharedStr,
    /// Whether the selector is disabled.
    pub disabled: bool,
    /// Maximum visible dropdown rows when expanded.
    pub max_visible_options: usize,
    /// Direct binding to a non-optional [`FieldState<T>`](nyrui_core::forms::FieldState).
    pub field: Option<FieldBinding<T>>,
    /// Direct binding to an optional [`FieldState<Option<T>>`](nyrui_core::forms::FieldState).
    pub field_opt: Option<FieldBinding<Option<T>>>,
    /// Callback invoked whenever a new option is committed.
    pub on_change: Option<Callback<T>>,
    /// Callback invoked when the selector loses focus.
    pub on_blur: Option<Callback<()>>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for SelectProps<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectProps")
            .field("options", &self.options)
            .field("selected", &self.selected)
            .field("placeholder", &self.placeholder)
            .field("disabled", &self.disabled)
            .field("max_visible_options", &self.max_visible_options)
            .field("has_field", &self.field.is_some())
            .field("has_field_opt", &self.field_opt.is_some())
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> Default for SelectProps<T> {
    fn default() -> Self {
        Self {
            options: Vec::new(),
            selected: None,
            placeholder: SharedStr::Static("Select..."),
            disabled: false,
            max_visible_options: 6,
            field: None,
            field_opt: None,
            on_change: None,
            on_blur: None,
        }
    }
}

impl<T: Clone + PartialEq + 'static> Props for SelectProps<T> {
    fn props_eq(&self, other: &Self) -> bool {
        let field_eq = match (&self.field, &other.field) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        let field_opt_eq = match (&self.field_opt, &other.field_opt) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        self.options == other.options
            && self.selected == other.selected
            && self.placeholder == other.placeholder
            && self.disabled == other.disabled
            && self.max_visible_options == other.max_visible_options
            && field_eq
            && field_opt_eq
    }
}

/// Imperative messages accepted by [`SelectComponent<T>`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectMsg<T> {
    /// Opens the dropdown option list.
    Open,
    /// Closes the dropdown option list without committing.
    Close,
    /// Selects the option matching `value`.
    SelectValue(T),
}

/// Retained runtime component implementing a typed dropdown selector.
pub struct SelectComponent<T: Clone + PartialEq + 'static> {
    options: Vec<SelectOption<T>>,
    selected_index: Cell<Option<usize>>,
    highlighted_index: usize,
    scroll_offset: Cell<usize>,
    is_open: bool,
    focused: bool,
    disabled: bool,
    max_visible_options: usize,
    field: Option<FieldBinding<T>>,
    field_opt: Option<FieldBinding<Option<T>>>,
    on_change: Option<Callback<T>>,
    on_blur: Option<Callback<()>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for SelectComponent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectComponent")
            .field("options", &self.options)
            .field("selected_index", &self.selected_index.get())
            .field("highlighted_index", &self.highlighted_index)
            .field("is_open", &self.is_open)
            .field("focused", &self.focused)
            .field("disabled", &self.disabled)
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> SelectComponent<T> {
    /// Returns `true` if the dropdown menu is currently expanded.
    #[inline]
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    /// Returns the currently selected option index, if any.
    #[inline]
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        self.sync_from_field();
        self.selected_index.get()
    }

    /// Returns a clone of the currently selected value, if any.
    #[must_use]
    pub fn selected_value(&self) -> Option<T> {
        self.selected_index()
            .and_then(|idx| self.options.get(idx))
            .map(|opt| opt.value.clone())
    }

    fn find_value_index(&self, target: &T) -> Option<usize> {
        self.options.iter().position(|opt| &opt.value == target)
    }

    fn sync_from_field(&self) {
        if let Some(binding) = &self.field {
            let val = binding.value();
            self.selected_index.set(self.find_value_index(&val));
        } else if let Some(binding) = &self.field_opt {
            let val = binding.value();
            self.selected_index
                .set(val.as_ref().and_then(|v| self.find_value_index(v)));
        }
    }

    fn has_errors(&self) -> bool {
        self.field.as_ref().is_some_and(FieldBinding::has_errors)
            || self
                .field_opt
                .as_ref()
                .is_some_and(FieldBinding::has_errors)
    }

    fn open_dropdown(&mut self) {
        self.is_open = true;
        if let Some(sel) = self.selected_index.get() {
            self.highlighted_index = sel;
        } else if let Some(first) = self.options.iter().position(|o| !o.disabled) {
            self.highlighted_index = first;
        }
    }

    fn commit_index(&mut self, idx: usize) -> bool {
        let Some(opt) = self.options.get(idx) else {
            return false;
        };
        if opt.disabled {
            return false;
        }
        let changed = self.selected_index.get() != Some(idx);
        self.selected_index.set(Some(idx));
        self.highlighted_index = idx;
        self.is_open = false;

        let val = opt.value.clone();
        if let Some(binding) = &self.field {
            binding.set_value(val.clone());
        }
        if let Some(binding) = &self.field_opt {
            binding.set_value(Some(val.clone()));
        }
        if changed {
            if let Some(cb) = &self.on_change {
                cb.emit(val);
            }
        }
        true
    }

    fn move_highlight(&mut self, forward: bool) {
        let enabled: Vec<usize> = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| (!opt.disabled).then_some(idx))
            .collect();
        if enabled.is_empty() {
            return;
        }
        let next_idx = match enabled.iter().position(|&i| i == self.highlighted_index) {
            Some(pos) if forward => enabled[(pos + 1) % enabled.len()],
            Some(pos) => enabled[(pos + enabled.len() - 1) % enabled.len()],
            None if forward => enabled[0],
            None => enabled[enabled.len() - 1],
        };
        self.highlighted_index = next_idx;
    }

    fn ensure_highlight_visible(&self, visible_rows: usize) {
        if visible_rows == 0 {
            return;
        }
        let mut offset = self.scroll_offset.get();
        if self.highlighted_index < offset {
            offset = self.highlighted_index;
        } else if self.highlighted_index >= offset + visible_rows {
            offset = self
                .highlighted_index
                .saturating_sub(visible_rows.saturating_sub(1));
        }
        self.scroll_offset.set(offset);
    }
}

impl<T: Clone + PartialEq + 'static> Component for SelectComponent<T> {
    type Props = SelectProps<T>;
    type Message = SelectMsg<T>;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let initial_val = if let Some(b) = &props.field {
            Some(b.value())
        } else if let Some(b) = &props.field_opt {
            b.value()
        } else {
            props.selected.clone()
        };
        let selected_index = initial_val
            .as_ref()
            .and_then(|v| props.options.iter().position(|opt| &opt.value == v));
        let highlighted = selected_index
            .or_else(|| props.options.iter().position(|o| !o.disabled))
            .unwrap_or(0);

        Self {
            options: props.options.clone(),
            selected_index: Cell::new(selected_index),
            highlighted_index: highlighted,
            scroll_offset: Cell::new(0),
            is_open: false,
            focused: false,
            disabled: props.disabled,
            max_visible_options: props.max_visible_options.max(1),
            field: props.field.clone(),
            field_opt: props.field_opt.clone(),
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
        self.options = props.options.clone();
        self.disabled = props.disabled;
        self.max_visible_options = props.max_visible_options.max(1);
        self.field = props.field.clone();
        self.field_opt = props.field_opt.clone();
        self.on_change = props.on_change.clone();
        self.on_blur = props.on_blur.clone();
        if self.field.is_some() || self.field_opt.is_some() {
            self.sync_from_field();
        } else {
            self.selected_index.set(
                props
                    .selected
                    .as_ref()
                    .and_then(|v| self.find_value_index(v)),
            );
        }
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        if self.disabled {
            return ShouldRender::No;
        }
        match msg {
            SelectMsg::Open => {
                self.open_dropdown();
                ShouldRender::Yes
            }
            SelectMsg::Close => {
                if self.is_open {
                    self.is_open = false;
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            SelectMsg::SelectValue(val) => {
                if let Some(idx) = self.find_value_index(&val) {
                    if self.commit_index(idx) {
                        return ShouldRender::Yes;
                    }
                }
                ShouldRender::No
            }
        }
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = true;
        ctx.invalidate();
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = false;
        self.is_open = false;
        if let Some(binding) = &self.field {
            binding.blur();
        }
        if let Some(binding) = &self.field_opt {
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
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                if !self.is_open {
                    match key.code {
                        KeyCode::Enter | KeyCode::Char(' ') => {
                            self.open_dropdown();
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        KeyCode::Down => {
                            self.open_dropdown();
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        KeyCode::Up => {
                            self.open_dropdown();
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        _ => EventPropagation::Continue,
                    }
                } else {
                    match key.code {
                        KeyCode::Down | KeyCode::Char('j') => {
                            self.move_highlight(true);
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            self.move_highlight(false);
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        KeyCode::Home => {
                            if let Some(first) = self.options.iter().position(|o| !o.disabled) {
                                self.highlighted_index = first;
                                ctx.invalidate();
                            }
                            EventPropagation::Stop
                        }
                        KeyCode::End => {
                            if let Some(last) = self.options.iter().rposition(|o| !o.disabled) {
                                self.highlighted_index = last;
                                ctx.invalidate();
                            }
                            EventPropagation::Stop
                        }
                        KeyCode::Enter | KeyCode::Char(' ') => {
                            let idx = self.highlighted_index;
                            self.commit_index(idx);
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        KeyCode::Esc => {
                            self.is_open = false;
                            ctx.invalidate();
                            EventPropagation::Stop
                        }
                        _ => EventPropagation::Continue,
                    }
                }
            }
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                let rect = self.last_rect.get();
                if rect.is_empty()
                    || mouse.column < rect.x
                    || mouse.column >= rect.x.saturating_add(rect.width)
                    || mouse.row < rect.y
                    || mouse.row >= rect.y.saturating_add(rect.height)
                {
                    return EventPropagation::Continue;
                }

                if mouse.row == rect.y {
                    if self.is_open {
                        self.is_open = false;
                    } else {
                        self.open_dropdown();
                    }
                    ctx.invalidate();
                    return EventPropagation::Stop;
                }

                if self.is_open {
                    let vis_idx = usize::from(mouse.row.saturating_sub(rect.y + 1));
                    let opt_idx = self.scroll_offset.get().saturating_add(vis_idx);
                    if opt_idx < self.options.len() {
                        if self.commit_index(opt_idx) {
                            ctx.invalidate();
                        }
                        return EventPropagation::Stop;
                    }
                }
                EventPropagation::Continue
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
        let has_error = self.has_errors();
        let selected_idx = self.selected_index.get();
        let buf = frame.buffer_mut();
        let width = usize::from(area.width);

        // 1. Draw header bar on row 0
        let header_style = if self.disabled {
            theme.components.input_disabled
        } else if has_error {
            theme.components.input_error
        } else if self.focused {
            theme.components.input_focused
        } else {
            theme.components.input
        };

        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, area.y)) {
                cell.set_symbol(" ").set_style(header_style);
            }
        }

        let (label_text, label_style) = match selected_idx.and_then(|i| self.options.get(i)) {
            Some(opt) => (opt.label.as_str(), header_style),
            None => (
                props.placeholder.as_str(),
                if self.disabled {
                    theme.components.input_disabled
                } else {
                    theme.components.input_placeholder
                },
            ),
        };

        let chevron = if self.is_open { "▴" } else { "▾" };
        let label_budget = width.saturating_sub(2);
        draw_clipped_line(buf, area.x, area.y, label_budget, label_text, label_style);
        if width >= 1 {
            if let Some(cell) = buf.cell_mut((area.x + area.width - 1, area.y)) {
                cell.set_symbol(chevron).set_style(header_style);
            }
        }

        // 2. Draw expanded dropdown list on rows 1.. if open and space permits
        if !self.is_open || area.height <= 1 {
            return;
        }

        let avail_rows = usize::from(area.height - 1)
            .min(self.max_visible_options)
            .min(self.options.len());
        self.ensure_highlight_visible(avail_rows);
        let offset = self.scroll_offset.get();

        for vis in 0..avail_rows {
            let opt_idx = offset + vis;
            let Some(opt) = self.options.get(opt_idx) else {
                break;
            };
            let y = area.y + 1 + vis as u16;
            let is_highlighted = opt_idx == self.highlighted_index;
            let is_selected = selected_idx == Some(opt_idx);
            let is_disabled = self.disabled || opt.disabled;

            let row_style = if is_disabled {
                theme.components.input_disabled
            } else if is_highlighted {
                theme.components.selection
            } else {
                theme.components.elevated
            };

            for x in area.x..area.x.saturating_add(area.width) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ").set_style(row_style);
                }
            }

            let prefix = if is_selected { "✓ " } else { "  " };
            let line = format!("{prefix}{}", opt.label);
            draw_clipped_line(buf, area.x, y, width, &line, row_style);
        }
    }
}

fn draw_clipped_line(
    buf: &mut ratatui::buffer::Buffer,
    start_x: u16,
    y: u16,
    max_width: usize,
    text: &str,
    style: ratatui::style::Style,
) {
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
}

/// Declarative builder for a typed [`SelectComponent<T>`].
#[derive(Clone)]
pub struct Select<T: Clone + PartialEq + 'static> {
    props: SelectProps<T>,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for Select<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Select")
            .field("props", &self.props)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("tab_index", &self.tab_index)
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> Default for Select<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    /// Creates an empty [`Select`] dropdown builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            props: SelectProps::default(),
            key: None,
            constraint: None,
            tab_index: None,
        }
    }

    /// Appends a single enabled option `(label, value)`.
    #[must_use]
    pub fn option(mut self, label: impl Into<SharedStr>, value: T) -> Self {
        self.props.options.push(SelectOption::new(label, value));
        self
    }

    /// Appends a pre-built [`SelectOption<T>`].
    #[must_use]
    pub fn push_option(mut self, option: SelectOption<T>) -> Self {
        self.props.options.push(option);
        self
    }

    /// Extends options from an iterator of [`SelectOption<T>`].
    #[must_use]
    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption<T>>) -> Self {
        self.props.options.extend(options);
        self
    }

    /// Sets the initially selected value.
    #[must_use]
    pub fn selected(mut self, value: T) -> Self {
        self.props.selected = Some(value);
        self
    }

    /// Sets the placeholder text displayed when no option is selected.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedStr>) -> Self {
        self.props.placeholder = placeholder.into();
        self
    }

    /// Sets the maximum number of dropdown rows rendered when expanded.
    #[inline]
    #[must_use]
    pub const fn max_visible_options(mut self, max: usize) -> Self {
        self.props.max_visible_options = max;
        self
    }

    /// Disables or enables the selector.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Binds this selector directly to a [`FieldState<T>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field(mut self, field: impl Into<FieldBinding<T>>) -> Self {
        self.props.field = Some(field.into());
        self
    }

    /// Binds this selector directly to an optional [`FieldState<Option<T>>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field_opt(mut self, field: impl Into<FieldBinding<Option<T>>>) -> Self {
        self.props.field_opt = Some(field.into());
        self
    }

    /// Registers a callback invoked whenever a new selection is committed.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<T>) -> Self {
        self.props.on_change = Some(callback);
        self
    }

    /// Registers a callback invoked when the selector loses focus.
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

    /// Builds a [`ComponentDescriptor`] configured for focus traversal.
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let node_key = self
            .key
            .map_or(NodeKey::positional(0, 0), NodeKey::Explicit);
        let disabled = self.props.disabled;
        let mut desc = ComponentDescriptor::of::<SelectComponent<T>>(self.props, node_key);
        desc.constraint = self.constraint;
        desc.focus.focusable = Some(true);
        desc.focus.disabled = Some(disabled);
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

impl<T: Clone + PartialEq + 'static> From<Select<T>> for UiNode {
    #[inline]
    fn from(select: Select<T>) -> Self {
        select.into_node()
    }
}
