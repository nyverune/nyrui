//! Typed [`RadioGroup<T>`] single-choice widget with keyboard/mouse selection, direct
//! `FieldState<T>` / `FieldState<Option<T>>` binding, and semantic `Theme` styling
//! (**RFC-0001 §11.1 & §11.3**).

use crate::binding::{FieldBinding, SelectOption};
use crate::editor::{grapheme_width, str_display_width};

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEventKind, MouseButton, MouseEventKind, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Direction, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::Modifier;
use std::cell::{Cell, RefCell};
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;

/// Properties configuring a [`RadioGroupComponent<T>`].
#[derive(Clone)]
pub struct RadioGroupProps<T: Clone + PartialEq + 'static> {
    /// Ordered selectable radio choices.
    pub options: Vec<SelectOption<T>>,
    /// Initial selected value (ignored if `field` or `field_opt` is bound).
    pub selected: Option<T>,
    /// Layout orientation (`Vertical` rows or `Horizontal` inline options).
    pub direction: Direction,
    /// Whether the entire group is disabled.
    pub disabled: bool,
    /// Direct binding to a non-optional [`FieldState<T>`](nyrui_core::forms::FieldState).
    pub field: Option<FieldBinding<T>>,
    /// Direct binding to an optional [`FieldState<Option<T>>`](nyrui_core::forms::FieldState).
    pub field_opt: Option<FieldBinding<Option<T>>>,
    /// Callback invoked whenever the selected value changes.
    pub on_change: Option<Callback<T>>,
    /// Callback invoked when the radio group loses focus.
    pub on_blur: Option<Callback<()>>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for RadioGroupProps<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RadioGroupProps")
            .field("options", &self.options)
            .field("selected", &self.selected)
            .field("direction", &self.direction)
            .field("disabled", &self.disabled)
            .field("has_field", &self.field.is_some())
            .field("has_field_opt", &self.field_opt.is_some())
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> Default for RadioGroupProps<T> {
    fn default() -> Self {
        Self {
            options: Vec::new(),
            selected: None,
            direction: Direction::Vertical,
            disabled: false,
            field: None,
            field_opt: None,
            on_change: None,
            on_blur: None,
        }
    }
}

impl<T: Clone + PartialEq + 'static> Props for RadioGroupProps<T> {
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
            && self.direction == other.direction
            && self.disabled == other.disabled
            && field_eq
            && field_opt_eq
    }
}

/// Imperative messages accepted by [`RadioGroupComponent<T>`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioGroupMsg<T> {
    /// Selects the option at `index` (if in-bounds and enabled).
    SelectIndex(usize),
    /// Selects the option matching `value`.
    SelectValue(T),
}

/// Retained runtime component implementing a typed radio button group.
pub struct RadioGroupComponent<T: Clone + PartialEq + 'static> {
    options: Vec<SelectOption<T>>,
    selected_index: Cell<Option<usize>>,
    direction: Direction,
    focused: bool,
    disabled: bool,
    field: Option<FieldBinding<T>>,
    field_opt: Option<FieldBinding<Option<T>>>,
    on_change: Option<Callback<T>>,
    on_blur: Option<Callback<()>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for RadioGroupComponent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RadioGroupComponent")
            .field("options", &self.options)
            .field("selected_index", &self.selected_index.get())
            .field("direction", &self.direction)
            .field("focused", &self.focused)
            .field("disabled", &self.disabled)
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> RadioGroupComponent<T> {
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

    fn select_index(&self, idx: usize) -> bool {
        let Some(opt) = self.options.get(idx) else {
            return false;
        };
        if opt.disabled {
            return false;
        }
        let changed = self.selected_index.get() != Some(idx);
        self.selected_index.set(Some(idx));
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
        changed
    }

    fn step_selection(&self, forward: bool) -> bool {
        let enabled: Vec<usize> = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| (!opt.disabled).then_some(idx))
            .collect();
        if enabled.is_empty() {
            return false;
        }
        let next_idx = match self
            .selected_index
            .get()
            .and_then(|cur| enabled.iter().position(|&i| i == cur))
        {
            Some(pos) if forward => enabled[(pos + 1) % enabled.len()],
            Some(pos) => enabled[(pos + enabled.len() - 1) % enabled.len()],
            None if forward => enabled[0],
            None => enabled[enabled.len() - 1],
        };
        self.select_index(next_idx)
    }

    fn hit_option_index(&self, col: u16, row: u16) -> Option<usize> {
        let rect = self.last_rect.get();
        if rect.is_empty()
            || col < rect.x
            || col >= rect.x.saturating_add(rect.width)
            || row < rect.y
            || row >= rect.y.saturating_add(rect.height)
        {
            return None;
        }

        match self.direction {
            Direction::Vertical => {
                let idx = usize::from(row.saturating_sub(rect.y));
                (idx < self.options.len()).then_some(idx)
            }
            Direction::Horizontal => {
                if row != rect.y {
                    return None;
                }
                let rel_col = usize::from(col.saturating_sub(rect.x));
                let mut cursor = 0usize;
                for (idx, opt) in self.options.iter().enumerate() {
                    let item_w = 4 + str_display_width(opt.label.as_str());
                    if rel_col >= cursor && rel_col < cursor + item_w {
                        return Some(idx);
                    }
                    cursor += item_w + 2;
                }
                None
            }
        }
    }
}

impl<T: Clone + PartialEq + 'static> Component for RadioGroupComponent<T> {
    type Props = RadioGroupProps<T>;
    type Message = RadioGroupMsg<T>;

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

        Self {
            options: props.options.clone(),
            selected_index: Cell::new(selected_index),
            direction: props.direction,
            focused: false,
            disabled: props.disabled,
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
        self.direction = props.direction;
        self.disabled = props.disabled;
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
            RadioGroupMsg::SelectIndex(idx) => {
                if self.select_index(idx) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            RadioGroupMsg::SelectValue(val) => {
                if let Some(idx) = self.find_value_index(&val) {
                    if self.select_index(idx) {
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
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => match key.code {
                KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                    if self.step_selection(true) {
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                KeyCode::Up | KeyCode::Left | KeyCode::Char('k') => {
                    if self.step_selection(false) {
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                KeyCode::Home => {
                    if let Some(first) = self.options.iter().position(|o| !o.disabled) {
                        if self.select_index(first) {
                            ctx.invalidate();
                        }
                    }
                    EventPropagation::Stop
                }
                KeyCode::End => {
                    if let Some(last) = self.options.iter().rposition(|o| !o.disabled) {
                        if self.select_index(last) {
                            ctx.invalidate();
                        }
                    }
                    EventPropagation::Stop
                }
                KeyCode::Char(' ') | KeyCode::Enter => {
                    if self.selected_index.get().is_none() {
                        if let Some(first) = self.options.iter().position(|o| !o.disabled) {
                            self.select_index(first);
                            ctx.invalidate();
                        }
                    }
                    EventPropagation::Stop
                }
                _ => EventPropagation::Continue,
            },
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                if let Some(idx) = self.hit_option_index(mouse.column, mouse.row) {
                    if self.select_index(idx) {
                        ctx.invalidate();
                    }
                    return EventPropagation::Stop;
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

    fn draw(&self, _props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        self.last_rect.set(area);
        self.sync_from_field();

        let theme = self.theme.borrow();
        let has_error = self.has_errors();
        let selected_idx = self.selected_index.get();
        let buf = frame.buffer_mut();

        match self.direction {
            Direction::Vertical => {
                let max_rows = usize::from(area.height).min(self.options.len());
                let max_w = usize::from(area.width);

                for (idx, opt) in self.options.iter().take(max_rows).enumerate() {
                    let y = area.y + idx as u16;
                    let is_selected = selected_idx == Some(idx);
                    let is_disabled = self.disabled || opt.disabled;

                    let style = if is_disabled {
                        theme.components.input_disabled
                    } else if has_error {
                        theme.components.input_error
                    } else if self.focused && is_selected {
                        theme.components.selection
                    } else if is_selected {
                        theme
                            .components
                            .text
                            .fg(theme.palette.accent)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        theme.components.text
                    };

                    let line = format!("{} {}", if is_selected { "(•)" } else { "( )" }, opt.label);
                    draw_clipped_line(buf, area.x, y, max_w, &line, style);
                }
            }
            Direction::Horizontal => {
                let max_w = usize::from(area.width);
                let mut col = 0usize;

                for (idx, opt) in self.options.iter().enumerate() {
                    if col >= max_w {
                        break;
                    }
                    let is_selected = selected_idx == Some(idx);
                    let is_disabled = self.disabled || opt.disabled;
                    let style = if is_disabled {
                        theme.components.input_disabled
                    } else if has_error {
                        theme.components.input_error
                    } else if self.focused && is_selected {
                        theme.components.selection
                    } else if is_selected {
                        theme
                            .components
                            .text
                            .fg(theme.palette.accent)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        theme.components.text
                    };

                    let item = format!("{} {}", if is_selected { "(•)" } else { "( )" }, opt.label);
                    let drawn = draw_clipped_line(
                        buf,
                        area.x + col as u16,
                        area.y,
                        max_w.saturating_sub(col),
                        &item,
                        style,
                    );
                    col += drawn + 2;
                }
            }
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

/// Declarative builder for a typed [`RadioGroupComponent<T>`].
#[derive(Clone)]
pub struct RadioGroup<T: Clone + PartialEq + 'static> {
    props: RadioGroupProps<T>,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for RadioGroup<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RadioGroup")
            .field("props", &self.props)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("tab_index", &self.tab_index)
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> Default for RadioGroup<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + PartialEq + 'static> RadioGroup<T> {
    /// Creates an empty [`RadioGroup`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            props: RadioGroupProps::default(),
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

    /// Appends a pre-built [`SelectOption<T>`] (e.g. with `.disabled(true)`).
    #[must_use]
    pub fn push_option(mut self, option: SelectOption<T>) -> Self {
        self.props.options.push(option);
        self
    }

    /// Replaces or extends the options from an iterator of [`SelectOption<T>`].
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

    /// Sets the layout direction (`Direction::Vertical` or `Direction::Horizontal`).
    #[inline]
    #[must_use]
    pub const fn direction(mut self, direction: Direction) -> Self {
        self.props.direction = direction;
        self
    }

    /// Disables or enables the entire radio group.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Binds this radio group directly to a [`FieldState<T>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field(mut self, field: impl Into<FieldBinding<T>>) -> Self {
        self.props.field = Some(field.into());
        self
    }

    /// Binds this radio group directly to an optional [`FieldState<Option<T>>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field_opt(mut self, field: impl Into<FieldBinding<Option<T>>>) -> Self {
        self.props.field_opt = Some(field.into());
        self
    }

    /// Registers a callback invoked whenever the selected value changes.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<T>) -> Self {
        self.props.on_change = Some(callback);
        self
    }

    /// Registers a callback invoked when the radio group loses focus.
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
        let mut desc = ComponentDescriptor::of::<RadioGroupComponent<T>>(self.props, node_key);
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

impl<T: Clone + PartialEq + 'static> From<RadioGroup<T>> for UiNode {
    #[inline]
    fn from(group: RadioGroup<T>) -> Self {
        group.into_node()
    }
}
