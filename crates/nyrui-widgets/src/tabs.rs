//! Horizontal [`Tabs`] navigation strip with keyboard/mouse tab switching and semantic
//! `Theme` styling.

use crate::editor::{grapheme_width, str_display_width};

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

/// Single tab entry inside a [`Tabs`] bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabItem {
    /// Stable identifier for this tab.
    pub id: SharedStr,
    /// Display title rendered in the tab strip.
    pub label: SharedStr,
    /// Optional trailing badge (e.g. count `"3"`).
    pub badge: Option<SharedStr>,
    /// Whether this tab is disabled and skipped during navigation.
    pub disabled: bool,
}

impl TabItem {
    /// Creates an enabled [`TabItem`].
    #[must_use]
    pub fn new(id: impl Into<SharedStr>, label: impl Into<SharedStr>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            badge: None,
            disabled: false,
        }
    }

    /// Attaches a badge string rendered next to the tab label.
    #[must_use]
    pub fn badge(mut self, badge: impl Into<SharedStr>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Marks this tab disabled.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn formatted(&self) -> String {
        match &self.badge {
            Some(b) => format!(" {} ({}) ", self.label, b),
            None => format!(" {} ", self.label),
        }
    }
}

/// Properties configuring a [`TabsComponent`].
#[derive(Clone, Debug)]
pub struct TabsProps {
    /// Ordered tab definitions.
    pub items: Vec<TabItem>,
    /// Active tab index.
    pub active: usize,
    /// Separator rendered between adjacent tabs (default `"│"`).
    pub divider: SharedStr,
    /// Whether the tab bar is disabled.
    pub disabled: bool,
    /// Callback invoked with the newly selected tab index.
    pub on_change: Option<Callback<usize>>,
}

impl Default for TabsProps {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            active: 0,
            divider: SharedStr::Static("│"),
            disabled: false,
            on_change: None,
        }
    }
}

impl Props for TabsProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.items == other.items
            && self.active == other.active
            && self.divider == other.divider
            && self.disabled == other.disabled
    }
}

/// Imperative messages accepted by [`TabsComponent`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TabsMsg {
    /// Activates tab at `index` (if in bounds and enabled).
    Select(usize),
}

/// Retained runtime component implementing a horizontal tab strip.
#[derive(Debug)]
pub struct TabsComponent {
    items: Vec<TabItem>,
    active: usize,
    divider: SharedStr,
    focused: bool,
    disabled: bool,
    on_change: Option<Callback<usize>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl TabsComponent {
    /// Returns the currently active tab index.
    #[inline]
    #[must_use]
    pub const fn active(&self) -> usize {
        self.active
    }

    fn select(&mut self, idx: usize) -> bool {
        let Some(tab) = self.items.get(idx) else {
            return false;
        };
        if tab.disabled || self.active == idx {
            return false;
        }
        self.active = idx;
        if let Some(cb) = &self.on_change {
            cb.emit(idx);
        }
        true
    }

    fn step(&mut self, forward: bool) -> bool {
        let enabled: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (!t.disabled).then_some(i))
            .collect();
        if enabled.is_empty() {
            return false;
        }
        let next = match enabled.iter().position(|&i| i == self.active) {
            Some(pos) if forward => enabled[(pos + 1) % enabled.len()],
            Some(pos) => enabled[(pos + enabled.len() - 1) % enabled.len()],
            None => enabled[0],
        };
        self.select(next)
    }

    fn hit_tab(&self, col: u16, row: u16) -> Option<usize> {
        let rect = self.last_rect.get();
        if rect.is_empty()
            || row != rect.y
            || col < rect.x
            || col >= rect.x.saturating_add(rect.width)
        {
            return None;
        }
        let rel = usize::from(col.saturating_sub(rect.x));
        let div_w = str_display_width(self.divider.as_str());
        let mut cursor = 0usize;
        for (idx, item) in self.items.iter().enumerate() {
            let tab_w = str_display_width(&item.formatted());
            if rel >= cursor && rel < cursor + tab_w {
                return Some(idx);
            }
            cursor += tab_w + div_w;
        }
        None
    }
}

impl Component for TabsComponent {
    type Props = TabsProps;
    type Message = TabsMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            items: props.items.clone(),
            active: props.active.min(props.items.len().saturating_sub(1)),
            divider: props.divider.clone(),
            focused: false,
            disabled: props.disabled,
            on_change: props.on_change.clone(),
            last_rect: Cell::new(Rect::ZERO),
            theme: RefCell::new(Theme::default()),
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.items = props.items.clone();
        self.active = props.active.min(props.items.len().saturating_sub(1));
        self.divider = props.divider.clone();
        self.disabled = props.disabled;
        self.on_change = props.on_change.clone();
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        if self.disabled {
            return ShouldRender::No;
        }
        match msg {
            TabsMsg::Select(idx) => {
                if self.select(idx) {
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

        match event {
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => match key.code {
                KeyCode::Right | KeyCode::Char('l') => {
                    if self.step(true) {
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    if self.step(false) {
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                KeyCode::Home => {
                    if let Some(first) = self.items.iter().position(|t| !t.disabled) {
                        if self.select(first) {
                            ctx.invalidate();
                        }
                    }
                    EventPropagation::Stop
                }
                KeyCode::End => {
                    if let Some(last) = self.items.iter().rposition(|t| !t.disabled) {
                        if self.select(last) {
                            ctx.invalidate();
                        }
                    }
                    EventPropagation::Stop
                }
                KeyCode::Char(c @ '1'..='9') => {
                    let idx = (c as usize) - ('1' as usize);
                    if self.select(idx) {
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                _ => EventPropagation::Continue,
            },
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                if let Some(idx) = self.hit_tab(mouse.column, mouse.row) {
                    if self.select(idx) {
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
        UiNode::empty()
    }

    fn draw(&self, _props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        self.last_rect.set(area);

        let theme = self.theme.borrow();
        let buf = frame.buffer_mut();
        let max_w = usize::from(area.width);

        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, area.y)) {
                cell.set_symbol(" ").set_style(theme.components.surface);
            }
        }

        let mut col = 0usize;
        for (idx, item) in self.items.iter().enumerate() {
            if col >= max_w {
                break;
            }
            let is_active = idx == self.active;
            let style = if self.disabled || item.disabled {
                theme.components.input_disabled
            } else if is_active && self.focused {
                theme
                    .components
                    .selection
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else if is_active {
                theme
                    .components
                    .surface
                    .fg(theme.palette.accent)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                theme.components.muted.bg(theme.palette.bg_surface)
            };

            let label = item.formatted();
            col += draw_span(buf, area.x + col as u16, area.y, max_w - col, &label, style);

            if idx + 1 < self.items.len() && col < max_w {
                let div_style = theme.components.border.bg(theme.palette.bg_surface);
                col += draw_span(
                    buf,
                    area.x + col as u16,
                    area.y,
                    max_w - col,
                    self.divider.as_str(),
                    div_style,
                );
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

/// Declarative builder for a [`TabsComponent`].
#[derive(Clone, Debug, Default)]
pub struct Tabs {
    props: TabsProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl Tabs {
    /// Creates an empty [`Tabs`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a single enabled tab `(id, label)`.
    #[must_use]
    pub fn tab(mut self, id: impl Into<SharedStr>, label: impl Into<SharedStr>) -> Self {
        self.props.items.push(TabItem::new(id, label));
        self
    }

    /// Appends a pre-built [`TabItem`].
    #[must_use]
    pub fn push_tab(mut self, item: TabItem) -> Self {
        self.props.items.push(item);
        self
    }

    /// Extends tabs from an iterator of [`TabItem`].
    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = TabItem>) -> Self {
        self.props.items.extend(items);
        self
    }

    /// Sets the initially active tab index.
    #[inline]
    #[must_use]
    pub const fn active(mut self, index: usize) -> Self {
        self.props.active = index;
        self
    }

    /// Customizes the separator string rendered between tabs.
    #[must_use]
    pub fn divider(mut self, divider: impl Into<SharedStr>) -> Self {
        self.props.divider = divider.into();
        self
    }

    /// Disables or enables the tab bar.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Registers a callback invoked when the active tab changes.
    #[must_use]
    pub fn on_change(mut self, callback: Callback<usize>) -> Self {
        self.props.on_change = Some(callback);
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
        let mut desc = ComponentDescriptor::of::<TabsComponent>(self.props, node_key);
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

impl From<Tabs> for UiNode {
    #[inline]
    fn from(tabs: Tabs) -> Self {
        tabs.into_node()
    }
}
