//! Interactive boolean [`Checkbox`] widget with keyboard/mouse toggling, direct
//! `FieldState<bool>` binding, and semantic `Theme` styling (**RFC-0001 §11.1 & §11.3**).

use crate::binding::FieldBinding;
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
use ratatui::style::Modifier;
use std::cell::{Cell, RefCell};
use unicode_segmentation::UnicodeSegmentation;

/// Properties configuring a [`CheckboxComponent`].
#[derive(Clone, Debug)]
pub struct CheckboxProps {
    /// Text label rendered next to the checkbox indicator.
    pub label: SharedStr,
    /// Initial checked state (ignored if `field` is bound).
    pub checked: bool,
    /// Whether the checkbox is disabled.
    pub disabled: bool,
    /// Indicator glyph displayed when checked (default `"[x]"`).
    pub checked_symbol: SharedStr,
    /// Indicator glyph displayed when unchecked (default `"[ ]"`).
    pub unchecked_symbol: SharedStr,
    /// Direct binding to a [`FieldState<bool>`](nyrui_core::forms::FieldState).
    pub field: Option<FieldBinding<bool>>,
    /// Callback invoked whenever the checked state toggles.
    pub on_change: Option<Callback<bool>>,
    /// Callback invoked when the checkbox loses focus.
    pub on_blur: Option<Callback<()>>,
}

impl Default for CheckboxProps {
    fn default() -> Self {
        Self {
            label: SharedStr::Static(""),
            checked: false,
            disabled: false,
            checked_symbol: SharedStr::Static("[x]"),
            unchecked_symbol: SharedStr::Static("[ ]"),
            field: None,
            on_change: None,
            on_blur: None,
        }
    }
}

impl Props for CheckboxProps {
    fn props_eq(&self, other: &Self) -> bool {
        let field_eq = match (&self.field, &other.field) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        self.label == other.label
            && self.checked == other.checked
            && self.disabled == other.disabled
            && self.checked_symbol == other.checked_symbol
            && self.unchecked_symbol == other.unchecked_symbol
            && field_eq
    }
}

/// Imperative messages accepted by [`CheckboxComponent`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CheckboxMsg {
    /// Toggles the checked state.
    Toggle,
    /// Sets the checked state explicitly.
    SetChecked(bool),
}

/// Retained runtime component implementing an interactive boolean checkbox.
#[derive(Debug)]
pub struct CheckboxComponent {
    checked: Cell<bool>,
    focused: bool,
    disabled: bool,
    field: Option<FieldBinding<bool>>,
    on_change: Option<Callback<bool>>,
    on_blur: Option<Callback<()>>,
    theme: RefCell<Theme>,
}

impl CheckboxComponent {
    /// Returns the current checked state.
    #[inline]
    #[must_use]
    pub fn is_checked(&self) -> bool {
        self.sync_from_field();
        self.checked.get()
    }

    fn sync_from_field(&self) {
        if let Some(binding) = &self.field {
            self.checked.set(binding.value());
        }
    }

    fn apply_checked(&self, next: bool) {
        self.checked.set(next);
        if let Some(binding) = &self.field {
            binding.set_value(next);
        }
        if let Some(cb) = &self.on_change {
            cb.emit(next);
        }
    }
}

impl Component for CheckboxComponent {
    type Props = CheckboxProps;
    type Message = CheckboxMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let initial = props
            .field
            .as_ref()
            .map_or(props.checked, FieldBinding::value);
        Self {
            checked: Cell::new(initial),
            focused: false,
            disabled: props.disabled,
            field: props.field.clone(),
            on_change: props.on_change.clone(),
            on_blur: props.on_blur.clone(),
            theme: RefCell::new(Theme::default()),
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.disabled = props.disabled;
        self.field = props.field.clone();
        self.on_change = props.on_change.clone();
        self.on_blur = props.on_blur.clone();
        if let Some(binding) = &self.field {
            self.checked.set(binding.value());
        } else {
            self.checked.set(props.checked);
        }
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        if self.disabled {
            return ShouldRender::No;
        }
        self.sync_from_field();
        match msg {
            CheckboxMsg::Toggle => {
                self.apply_checked(!self.checked.get());
                ShouldRender::Yes
            }
            CheckboxMsg::SetChecked(next) => {
                if self.checked.get() != next {
                    self.apply_checked(next);
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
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
            UiEvent::Key(key)
                if !matches!(key.kind, KeyEventKind::Release)
                    && key.modifiers.is_empty()
                    && matches!(key.code, KeyCode::Char(' ') | KeyCode::Enter) =>
            {
                self.apply_checked(!self.checked.get());
                ctx.invalidate();
                EventPropagation::Stop
            }
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                self.apply_checked(!self.checked.get());
                ctx.invalidate();
                EventPropagation::Stop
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
        self.sync_from_field();

        let theme = self.theme.borrow();
        let checked = self.checked.get();
        let has_error = self.field.as_ref().is_some_and(FieldBinding::has_errors);

        let indicator = if checked {
            props.checked_symbol.as_str()
        } else {
            props.unchecked_symbol.as_str()
        };

        let indicator_style = if self.disabled {
            theme.components.input_disabled
        } else if has_error {
            theme.components.input_error
        } else if self.focused {
            theme.components.selection
        } else if checked {
            theme
                .components
                .text
                .fg(theme.palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            theme.components.text
        };

        let label_style = if self.disabled {
            theme.components.input_disabled
        } else if has_error {
            theme.components.input_error
        } else if self.focused {
            theme.components.selection
        } else {
            theme.components.text
        };

        let buf = frame.buffer_mut();
        let width = usize::from(area.width);
        let mut col = 0usize;

        // Draw indicator
        for g in indicator.graphemes(true) {
            let w = grapheme_width(g);
            if w == 0 || col + w > width {
                continue;
            }
            if let Some(cell) = buf.cell_mut((area.x + col as u16, area.y)) {
                cell.set_symbol(g).set_style(indicator_style);
            }
            col += w;
        }

        // Space + label
        if !props.label.is_empty() && col < width {
            if let Some(cell) = buf.cell_mut((area.x + col as u16, area.y)) {
                cell.set_symbol(" ").set_style(label_style);
            }
            col += 1;

            for g in props.label.as_str().graphemes(true) {
                let w = grapheme_width(g);
                if w == 0 {
                    continue;
                }
                if col + w > width {
                    break;
                }
                let x = area.x + col as u16;
                if let Some(cell) = buf.cell_mut((x, area.y)) {
                    cell.set_symbol(g).set_style(label_style);
                }
                for extra in 1..w {
                    if let Some(cell) = buf.cell_mut((x + extra as u16, area.y)) {
                        cell.set_symbol("").set_style(label_style);
                    }
                }
                col += w;
            }
        }
    }
}

/// Declarative builder for a [`CheckboxComponent`].
#[derive(Clone, Debug, Default)]
pub struct Checkbox {
    props: CheckboxProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl Checkbox {
    /// Creates a new [`Checkbox`] builder with `label`.
    #[must_use]
    pub fn new(label: impl Into<SharedStr>) -> Self {
        Self {
            props: CheckboxProps {
                label: label.into(),
                ..CheckboxProps::default()
            },
            key: None,
            constraint: None,
            tab_index: None,
        }
    }

    /// Sets the initial checked state.
    #[inline]
    #[must_use]
    pub const fn checked(mut self, checked: bool) -> Self {
        self.props.checked = checked;
        self
    }

    /// Disables or enables the checkbox.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Customizes the checked and unchecked indicator symbols.
    #[must_use]
    pub fn symbols(
        mut self,
        checked: impl Into<SharedStr>,
        unchecked: impl Into<SharedStr>,
    ) -> Self {
        self.props.checked_symbol = checked.into();
        self.props.unchecked_symbol = unchecked.into();
        self
    }

    /// Binds this checkbox directly to a [`FieldState<bool>`](nyrui_core::forms::FieldState).
    #[must_use]
    pub fn field(mut self, field: impl Into<FieldBinding<bool>>) -> Self {
        self.props.field = Some(field.into());
        self
    }

    /// Registers a callback invoked when the checked state changes.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<bool>) -> Self {
        self.props.on_change = Some(callback);
        self
    }

    /// Registers a callback invoked when the checkbox loses focus.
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
        let mut desc = ComponentDescriptor::of::<CheckboxComponent>(self.props, node_key);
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

impl From<Checkbox> for UiNode {
    #[inline]
    fn from(cb: Checkbox) -> Self {
        cb.into_node()
    }
}
