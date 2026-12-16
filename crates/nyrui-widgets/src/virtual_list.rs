//! Windowed [`VirtualList<T>`] widget that only mounts and renders visible viewport rows
//! using [`SlotFn<T>`] templates (**RFC-0001 §5.3 & §10.1**).

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEventKind, MouseButton, MouseEventKind, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Column, Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, SlotFn, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

/// Properties configuring a [`VirtualListComponent<T>`].
#[derive(Clone)]
pub struct VirtualListProps<T: 'static> {
    /// Backing item slice (cheaply `Rc`-cloned even for 10,000+ rows).
    pub items: Rc<[T]>,
    /// Scoped row template invoked ONLY for visible rows in the active viewport window.
    pub row_template: SlotFn<T>,
    /// Fixed height of each row in terminal lines (default `1`).
    pub row_height: u16,
    /// Optional extra buffer rows mounted above and below the visible window (default `0`).
    pub overscan: usize,
    /// Optional initial/fallback visible row count before Phase 4 `on_resize` supplies the
    /// exact allocated [`Rect`] height. Defaults to `None` (0 rows mounted until laid out).
    pub initial_viewport_rows: Option<usize>,
    /// Initial selected row index.
    pub selected: Option<usize>,
    /// Placeholder text rendered when `items` is empty.
    pub empty_placeholder: SharedStr,
    /// Whether `Down`/`Up` (`j`/`k`) navigation wraps cyclically between the last and first items.
    pub wrap_around: bool,
    /// Whether the list is disabled.
    pub disabled: bool,
    /// Callback fired when the selected row index changes.
    pub on_select: Option<Callback<usize>>,
    /// Callback fired when the user presses `Enter` on the selected row.
    pub on_activate: Option<Callback<usize>>,
}

impl<T: 'static> fmt::Debug for VirtualListProps<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualListProps")
            .field("item_count", &self.items.len())
            .field("row_height", &self.row_height)
            .field("overscan", &self.overscan)
            .field("selected", &self.selected)
            .field("disabled", &self.disabled)
            .finish()
    }
}

impl<T: 'static> Props for VirtualListProps<T> {
    fn props_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.items, &other.items)
            && self.row_height == other.row_height
            && self.overscan == other.overscan
            && self.initial_viewport_rows == other.initial_viewport_rows
            && self.selected == other.selected
            && self.empty_placeholder == other.empty_placeholder
            && self.wrap_around == other.wrap_around
            && self.disabled == other.disabled
    }
}

/// Imperative messages accepted by [`VirtualListComponent<T>`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VirtualListMsg {
    /// Selects a specific row index (clamped to `0..len`) and scrolls it into view.
    Select(usize),
    /// Scrolls the viewport by a signed row delta without changing selection.
    ScrollBy(isize),
    /// Jumps to the first item (`0`).
    Home,
    /// Jumps to the last item (`len - 1`).
    End,
}

/// Retained runtime component implementing windowed virtualized list rendering.
pub struct VirtualListComponent<T: 'static> {
    item_count: usize,
    row_height: u16,
    overscan: usize,
    selected: usize,
    scroll_offset: usize,
    viewport_height: usize,
    has_resized: bool,
    focused: bool,
    wrap_around: bool,
    disabled: bool,
    on_select: Option<Callback<usize>>,
    on_activate: Option<Callback<usize>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
    _marker: std::marker::PhantomData<fn() -> T>,
}

impl<T: 'static> fmt::Debug for VirtualListComponent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualListComponent")
            .field("item_count", &self.item_count)
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .field("viewport_height", &self.viewport_height)
            .field("focused", &self.focused)
            .finish()
    }
}

impl<T: 'static> VirtualListComponent<T> {
    /// Returns the currently selected row index.
    #[inline]
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Returns the topmost visible row index (`scroll_offset`).
    #[inline]
    #[must_use]
    pub const fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Computes the number of rows that fit inside the current viewport.
    #[must_use]
    pub fn visible_row_capacity(&self, props: &VirtualListProps<T>) -> usize {
        let row_h = usize::from(self.row_height.max(1));
        if self.has_resized {
            self.viewport_height / row_h
        } else {
            props.initial_viewport_rows.unwrap_or(0)
        }
    }

    /// Computes the half-open index range `start..end` of rows currently mounted in the arena.
    #[must_use]
    pub fn visible_range(&self, props: &VirtualListProps<T>) -> std::ops::Range<usize> {
        let len = props.items.len();
        if len == 0 {
            return 0..0;
        }
        let cap = self.visible_row_capacity(props);
        if cap == 0 {
            return 0..0;
        }
        let start = self.scroll_offset.saturating_sub(self.overscan).min(len);
        let end = self
            .scroll_offset
            .saturating_add(cap)
            .saturating_add(self.overscan)
            .min(len);
        start..end
    }

    fn effective_page_size(&self) -> usize {
        let row_h = usize::from(self.row_height.max(1));
        (self.viewport_height / row_h).max(1)
    }

    fn clamp_and_ensure_visible(&mut self) {
        if self.item_count == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(self.item_count - 1);
        let page = self.effective_page_size();
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset.saturating_add(page) {
            self.scroll_offset = self.selected.saturating_sub(page.saturating_sub(1));
        }
        let max_scroll = self.item_count.saturating_sub(page);
        if self.scroll_offset > max_scroll {
            self.scroll_offset = max_scroll;
        }
    }

    fn set_selected(&mut self, next: usize) -> bool {
        if self.item_count == 0 {
            return false;
        }
        let clamped = next.min(self.item_count - 1);
        let prev = self.selected;
        let prev_scroll = self.scroll_offset;
        self.selected = clamped;
        self.clamp_and_ensure_visible();
        if self.selected != prev {
            if let Some(cb) = &self.on_select {
                cb.emit(self.selected);
            }
            return true;
        }
        self.scroll_offset != prev_scroll
    }
}

impl<T: 'static> Component for VirtualListComponent<T> {
    type Props = VirtualListProps<T>;
    type Message = VirtualListMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let item_count = props.items.len();
        let selected = props
            .selected
            .unwrap_or(0)
            .min(item_count.saturating_sub(1));
        Self {
            item_count,
            row_height: props.row_height.max(1),
            overscan: props.overscan,
            selected,
            scroll_offset: 0,
            viewport_height: props.initial_viewport_rows.unwrap_or(0)
                * usize::from(props.row_height.max(1)),
            has_resized: false,
            focused: false,
            wrap_around: props.wrap_around,
            disabled: props.disabled,
            on_select: props.on_select.clone(),
            on_activate: props.on_activate.clone(),
            last_rect: Cell::new(Rect::ZERO),
            theme: RefCell::new(Theme::default()),
            _marker: std::marker::PhantomData,
        }
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.item_count = props.items.len();
        self.row_height = props.row_height.max(1);
        self.overscan = props.overscan;
        self.wrap_around = props.wrap_around;
        self.disabled = props.disabled;
        self.on_select = props.on_select.clone();
        self.on_activate = props.on_activate.clone();
        if let Some(sel) = props.selected {
            self.selected = sel;
        }
        self.clamp_and_ensure_visible();
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            VirtualListMsg::Select(idx) => {
                if self.set_selected(idx) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            VirtualListMsg::ScrollBy(delta) => {
                let page = self.effective_page_size();
                let max_scroll = self.item_count.saturating_sub(page);
                let next = if delta >= 0 {
                    self.scroll_offset
                        .saturating_add(delta as usize)
                        .min(max_scroll)
                } else {
                    self.scroll_offset.saturating_sub(delta.unsigned_abs())
                };
                if next != self.scroll_offset {
                    self.scroll_offset = next;
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            VirtualListMsg::Home => {
                if self.set_selected(0) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            VirtualListMsg::End => {
                let last = self.item_count.saturating_sub(1);
                if self.set_selected(last) {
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

    fn on_resize(&mut self, _old: Rect, new_rect: Rect, ctx: &mut ComponentContext<Self>) {
        self.last_rect.set(new_rect);
        let next_h = usize::from(new_rect.height);
        if !self.has_resized || self.viewport_height != next_h {
            self.has_resized = true;
            self.viewport_height = next_h;
            self.clamp_and_ensure_visible();
            ctx.invalidate();
        }
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if self.disabled || !matches!(phase, EventPhase::Target | EventPhase::Bubble) {
            return EventPropagation::Continue;
        }
        if self.item_count == 0 {
            return EventPropagation::Continue;
        }

        match event {
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                let page = self.effective_page_size();
                match key.code {
                    KeyCode::Down | KeyCode::Char('j') => {
                        let next = if self.wrap_around && self.item_count > 0 {
                            (self.selected + 1) % self.item_count
                        } else {
                            self.selected.saturating_add(1)
                        };
                        if self.set_selected(next) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let next = if self.wrap_around && self.item_count > 0 && self.selected == 0
                        {
                            self.item_count - 1
                        } else {
                            self.selected.saturating_sub(1)
                        };
                        if self.set_selected(next) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::PageDown => {
                        if self.set_selected(self.selected.saturating_add(page)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::PageUp => {
                        if self.set_selected(self.selected.saturating_sub(page)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Home => {
                        if self.set_selected(0) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::End => {
                        if self.set_selected(self.item_count.saturating_sub(1)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Enter => {
                        if let Some(cb) = &self.on_activate {
                            cb.emit(self.selected);
                        }
                        EventPropagation::Stop
                    }
                    _ => EventPropagation::Continue,
                }
            }
            UiEvent::Mouse(mouse) => match mouse.kind {
                MouseEventKind::ScrollDown => {
                    let max_scroll = self.item_count.saturating_sub(self.effective_page_size());
                    let next = self.scroll_offset.saturating_add(1).min(max_scroll);
                    if next != self.scroll_offset {
                        self.scroll_offset = next;
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                MouseEventKind::ScrollUp => {
                    let next = self.scroll_offset.saturating_sub(1);
                    if next != self.scroll_offset {
                        self.scroll_offset = next;
                        ctx.invalidate();
                    }
                    EventPropagation::Stop
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    let rect = self.last_rect.get();
                    if mouse.row >= rect.y && mouse.row < rect.y.saturating_add(rect.height) {
                        let row_h = usize::from(self.row_height.max(1));
                        let rel_row = usize::from(mouse.row.saturating_sub(rect.y)) / row_h;
                        let idx = self.scroll_offset.saturating_add(rel_row);
                        if idx < self.item_count {
                            if self.set_selected(idx) {
                                ctx.invalidate();
                            }
                            return EventPropagation::Stop;
                        }
                    }
                    EventPropagation::Continue
                }
                _ => EventPropagation::Continue,
            },
            _ => EventPropagation::Continue,
        }
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();

        if props.items.is_empty() {
            if props.empty_placeholder.is_empty() {
                return UiNode::empty();
            }
            return UiNode::text(props.empty_placeholder.clone());
        }

        let range = self.visible_range(props);
        if range.is_empty() {
            return UiNode::empty();
        }

        let mut col = Column::new();
        for idx in range {
            let row_node = props
                .row_template
                .render(&props.items[idx])
                .with_key(idx as u64);
            col = col.child_with(Constraint::Length(self.row_height), row_node);
        }
        col.into_node()
    }

    fn draw(&self, _props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() || self.item_count == 0 {
            return;
        }
        self.last_rect.set(area);

        let theme = self.theme.borrow();
        let row_h = self.row_height.max(1);
        let visible_rows = usize::from(area.height / row_h);
        let buf = frame.buffer_mut();

        for vis in 0..visible_rows {
            let item_idx = self.scroll_offset + vis;
            if item_idx >= self.item_count {
                break;
            }
            let style = if item_idx == self.selected {
                if self.focused {
                    theme.components.selection
                } else {
                    theme.components.table_row_selected
                }
            } else if item_idx % 2 == 1 {
                theme.components.table_row_alt
            } else {
                theme.components.table_row
            };

            let y_start = area.y + (vis as u16) * row_h;
            for dy in 0..row_h {
                let y = y_start + dy;
                if y >= area.y.saturating_add(area.height) {
                    break;
                }
                for x in area.x..area.x.saturating_add(area.width) {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(style);
                    }
                }
            }
        }
    }
}

/// Declarative builder for a windowed [`VirtualListComponent<T>`].
#[derive(Clone)]
pub struct VirtualList<T: 'static> {
    props: VirtualListProps<T>,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl<T: 'static> fmt::Debug for VirtualList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualList")
            .field("props", &self.props)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("tab_index", &self.tab_index)
            .finish()
    }
}

impl<T: 'static> VirtualList<T> {
    /// Creates a new [`VirtualList<T>`] over `items` rendered with `row_template`.
    #[must_use]
    pub fn new(items: impl Into<Rc<[T]>>, row_template: SlotFn<T>) -> Self {
        Self {
            props: VirtualListProps {
                items: items.into(),
                row_template,
                row_height: 1,
                overscan: 0,
                initial_viewport_rows: None,
                selected: None,
                empty_placeholder: SharedStr::Static(""),
                wrap_around: false,
                disabled: false,
                on_select: None,
                on_activate: None,
            },
            key: None,
            constraint: None,
            tab_index: None,
        }
    }

    /// Sets the fixed height of each rendered row in terminal lines (default `1`).
    #[inline]
    #[must_use]
    pub const fn row_height(mut self, row_height: u16) -> Self {
        self.props.row_height = row_height;
        self
    }

    /// Sets the number of overscan buffer rows mounted above/below the viewport (default `0`).
    #[inline]
    #[must_use]
    pub const fn overscan(mut self, overscan: usize) -> Self {
        self.props.overscan = overscan;
        self
    }

    /// Sets an initial viewport row count prior to the first layout `on_resize` pass.
    #[inline]
    #[must_use]
    pub const fn initial_viewport_rows(mut self, rows: usize) -> Self {
        self.props.initial_viewport_rows = Some(rows);
        self
    }

    /// Sets the initially selected row index.
    #[inline]
    #[must_use]
    pub const fn selected(mut self, index: usize) -> Self {
        self.props.selected = Some(index);
        self
    }

    /// Sets placeholder text displayed when `items` is empty.
    #[must_use]
    pub fn empty_placeholder(mut self, text: impl Into<SharedStr>) -> Self {
        self.props.empty_placeholder = text.into();
        self
    }

    /// Enables or disables cyclic wrap-around navigation (`last -> first` and `first -> last`).
    #[inline]
    #[must_use]
    pub const fn wrap_around(mut self, wrap: bool) -> Self {
        self.props.wrap_around = wrap;
        self
    }

    /// Disables or enables user interaction on the list.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Registers a callback invoked when the selected row index changes.
    #[must_use]
    pub fn on_select(mut self, callback: Callback<usize>) -> Self {
        self.props.on_select = Some(callback);
        self
    }

    /// Registers a callback invoked when `Enter` is pressed on the selected row.
    #[must_use]
    pub fn on_activate(mut self, callback: Callback<usize>) -> Self {
        self.props.on_activate = Some(callback);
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
        let mut desc = ComponentDescriptor::of::<VirtualListComponent<T>>(self.props, node_key);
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

impl<T: 'static> From<VirtualList<T>> for UiNode {
    #[inline]
    fn from(list: VirtualList<T>) -> Self {
        list.into_node()
    }
}
