//! Windowed [`DataTable<T>`] widget with column sorting, keyboard/mouse navigation,
//! `SlotFn<T>` row templates, and semantic `Theme` styling.

use crate::editor::grapheme_width;

use nyrui_core::callback::Callback;
use nyrui_core::component::{Component, ComponentContext, RenderContext, ShouldRender};
use nyrui_core::events::{
    EventPhase, EventPropagation, KeyCode, KeyEventKind, MouseButton, MouseEventKind, UiEvent,
};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Column, Constraint, Direction, Rect};
use nyrui_core::node::{ComponentDescriptor, SlotFn, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::layout::Layout;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

/// Sort ordering direction for [`DataTable`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum SortDirection {
    /// Ascending order (`A -> Z`, `0 -> 9`).
    Ascending,
    /// Descending order (`Z -> A`, `9 -> 0`).
    Descending,
}

impl SortDirection {
    /// Flips between [`SortDirection::Ascending`] and [`SortDirection::Descending`].
    #[inline]
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// Active sort column and direction on a [`DataTable`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct SortState {
    /// Zero-based column index.
    pub column: usize,
    /// Active sort direction.
    pub direction: SortDirection,
}

type CellAccessor<T> = Rc<dyn Fn(&T) -> SharedStr>;
type RowComparator<T> = Rc<dyn Fn(&T, &T) -> Ordering>;

/// Column schema definition for [`DataTable<T>`].
pub struct TableColumn<T: 'static> {
    /// Stable column identifier.
    pub id: SharedStr,
    /// Column header label rendered in row 0.
    pub header: SharedStr,
    /// Horizontal width [`Constraint`].
    pub width: Constraint,
    /// Optional value extractor used for default cell rendering when no custom `row_template`
    /// is attached.
    pub accessor: Option<CellAccessor<T>>,
    /// Optional row comparator enabling interactive column sorting.
    pub comparator: Option<RowComparator<T>>,
}

impl<T: 'static> Clone for TableColumn<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            header: self.header.clone(),
            width: self.width,
            accessor: self.accessor.clone(),
            comparator: self.comparator.clone(),
        }
    }
}

impl<T: 'static> fmt::Debug for TableColumn<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TableColumn")
            .field("id", &self.id)
            .field("header", &self.header)
            .field("width", &self.width)
            .field("sortable", &self.comparator.is_some())
            .finish()
    }
}

impl<T: 'static> TableColumn<T> {
    /// Creates a new [`TableColumn<T>`] with `id`, `header`, and horizontal `width`.
    #[must_use]
    pub fn new(id: impl Into<SharedStr>, header: impl Into<SharedStr>, width: Constraint) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            width,
            accessor: None,
            comparator: None,
        }
    }

    /// Attaches a cell text extractor for default column rendering.
    #[must_use]
    pub fn accessor(mut self, f: impl Fn(&T) -> SharedStr + 'static) -> Self {
        self.accessor = Some(Rc::new(f));
        self
    }

    /// Attaches a comparator closure enabling sorting on this column.
    #[must_use]
    pub fn sort_by(mut self, cmp: impl Fn(&T, &T) -> Ordering + 'static) -> Self {
        self.comparator = Some(Rc::new(cmp));
        self
    }

    /// Convenience helper enabling sorting by a comparable key projection.
    #[must_use]
    pub fn sort_by_key<K: Ord + 'static>(mut self, key_fn: impl Fn(&T) -> K + 'static) -> Self {
        self.comparator = Some(Rc::new(move |a: &T, b: &T| key_fn(a).cmp(&key_fn(b))));
        self
    }

    /// Returns `true` if this column has a comparator configured.
    #[inline]
    #[must_use]
    pub fn is_sortable(&self) -> bool {
        self.comparator.is_some()
    }
}

/// Properties configuring a [`DataTableComponent<T>`].
#[derive(Clone)]
pub struct DataTableProps<T: 'static> {
    /// Backing row data slice.
    pub rows: Rc<[T]>,
    /// Column definitions.
    pub columns: Vec<TableColumn<T>>,
    /// Optional custom [`SlotFn<T>`] row template mounted only for visible rows.
    pub row_template: Option<SlotFn<T>>,
    /// Whether to display the header row (default `true`).
    pub show_header: bool,
    /// Fixed height of each data row in terminal lines (default `1`).
    pub row_height: u16,
    /// Optional initial sort state.
    pub sort: Option<SortState>,
    /// Initial selected visual row index.
    pub selected: Option<usize>,
    /// Whether `Down`/`Up` (`j`/`k`) navigation wraps cyclically between the last and first rows.
    pub wrap_around: bool,
    /// Whether the table is disabled.
    pub disabled: bool,
    /// Callback invoked with the original item index when selection changes.
    pub on_select: Option<Callback<usize>>,
    /// Callback invoked with the original item index when `Enter` is pressed.
    pub on_activate: Option<Callback<usize>>,
    /// Callback invoked whenever active [`SortState`] changes.
    pub on_sort: Option<Callback<Option<SortState>>>,
}

impl<T: 'static> fmt::Debug for DataTableProps<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataTableProps")
            .field("row_count", &self.rows.len())
            .field("columns", &self.columns)
            .field("has_row_template", &self.row_template.is_some())
            .field("show_header", &self.show_header)
            .field("sort", &self.sort)
            .finish()
    }
}

impl<T: 'static> Props for DataTableProps<T> {
    fn props_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rows, &other.rows)
            && self.columns.len() == other.columns.len()
            && self.show_header == other.show_header
            && self.row_height == other.row_height
            && self.sort == other.sort
            && self.selected == other.selected
            && self.wrap_around == other.wrap_around
            && self.disabled == other.disabled
    }
}

/// Imperative messages accepted by [`DataTableComponent<T>`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DataTableMsg {
    /// Toggles sorting on `column` (`None -> Ascending -> Descending -> Ascending`).
    ToggleSort(usize),
    /// Explicitly sets sort state.
    SetSort(Option<SortState>),
    /// Selects a visual row index.
    SelectRow(usize),
}

/// Retained runtime component implementing a windowed, sortable data table.
pub struct DataTableComponent<T: 'static> {
    rows: Rc<[T]>,
    columns: Vec<TableColumn<T>>,
    sorted_indices: Vec<usize>,
    sort: Option<SortState>,
    show_header: bool,
    row_height: u16,
    selected: usize,
    scroll_offset: usize,
    viewport_height: usize,
    has_resized: bool,
    focused: bool,
    wrap_around: bool,
    disabled: bool,
    on_select: Option<Callback<usize>>,
    on_activate: Option<Callback<usize>>,
    on_sort: Option<Callback<Option<SortState>>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl<T: 'static> fmt::Debug for DataTableComponent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataTableComponent")
            .field("row_count", &self.rows.len())
            .field("sort", &self.sort)
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

impl<T: 'static> DataTableComponent<T> {
    /// Returns the active [`SortState`], if sorted.
    #[inline]
    #[must_use]
    pub const fn sort_state(&self) -> Option<SortState> {
        self.sort
    }

    /// Returns the sorted permutation of original item indices.
    #[inline]
    #[must_use]
    pub fn sorted_indices(&self) -> &[usize] {
        &self.sorted_indices
    }

    /// Returns the currently selected visual row index.
    #[inline]
    #[must_use]
    pub const fn selected_row(&self) -> usize {
        self.selected
    }

    /// Returns the original item index corresponding to the currently selected visual row.
    #[inline]
    #[must_use]
    pub fn selected_item_index(&self) -> Option<usize> {
        self.sorted_indices.get(self.selected).copied()
    }

    fn header_rows(&self) -> usize {
        usize::from(self.show_header)
    }

    fn visible_data_rows(&self) -> usize {
        if !self.has_resized {
            return 0;
        }
        let body_h = self.viewport_height.saturating_sub(self.header_rows());
        body_h / usize::from(self.row_height.max(1))
    }

    fn rebuild_sorted_indices(&mut self) {
        self.sorted_indices = (0..self.rows.len()).collect();
        if let Some(sort) = self.sort {
            if let Some(cmp) = self
                .columns
                .get(sort.column)
                .and_then(|c| c.comparator.as_ref())
            {
                let rows = &self.rows;
                self.sorted_indices.sort_by(|&a, &b| {
                    let ord = cmp(&rows[a], &rows[b]);
                    match sort.direction {
                        SortDirection::Ascending => ord,
                        SortDirection::Descending => ord.reverse(),
                    }
                });
            }
        }
        self.clamp_viewport();
    }

    fn clamp_viewport(&mut self) {
        let len = self.sorted_indices.len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(len - 1);
        let page = self.visible_data_rows().max(1);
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

    fn set_selected(&mut self, next: usize) -> bool {
        let len = self.sorted_indices.len();
        if len == 0 {
            return false;
        }
        let prev = self.selected;
        let prev_scroll = self.scroll_offset;
        self.selected = next.min(len - 1);
        self.clamp_viewport();
        if self.selected != prev {
            if let (Some(cb), Some(orig_idx)) = (&self.on_select, self.selected_item_index()) {
                cb.emit(orig_idx);
            }
            return true;
        }
        self.scroll_offset != prev_scroll
    }

    fn toggle_sort_column(&mut self, col_idx: usize) -> bool {
        let Some(col) = self.columns.get(col_idx) else {
            return false;
        };
        if !col.is_sortable() {
            return false;
        }
        let next_sort = match self.sort {
            Some(s) if s.column == col_idx => Some(SortState {
                column: col_idx,
                direction: s.direction.toggle(),
            }),
            _ => Some(SortState {
                column: col_idx,
                direction: SortDirection::Ascending,
            }),
        };
        self.sort = next_sort;
        self.rebuild_sorted_indices();
        if let Some(cb) = &self.on_sort {
            cb.emit(self.sort);
        }
        true
    }

    fn cycle_sort_keyboard(&mut self) -> bool {
        let sortable: Vec<usize> = self
            .columns
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.is_sortable().then_some(i))
            .collect();
        if sortable.is_empty() {
            return false;
        }
        let next_sort = match self.sort {
            None => Some(SortState {
                column: sortable[0],
                direction: SortDirection::Ascending,
            }),
            Some(s) if s.direction == SortDirection::Ascending => Some(SortState {
                column: s.column,
                direction: SortDirection::Descending,
            }),
            Some(s) => {
                let pos = sortable
                    .iter()
                    .position(|&c| c == s.column)
                    .map_or(0, |p| (p + 1) % sortable.len());
                Some(SortState {
                    column: sortable[pos],
                    direction: SortDirection::Ascending,
                })
            }
        };
        self.sort = next_sort;
        self.rebuild_sorted_indices();
        if let Some(cb) = &self.on_sort {
            cb.emit(self.sort);
        }
        true
    }

    fn column_rects(&self, row_area: Rect) -> Vec<Rect> {
        let constraints: Vec<Constraint> = self.columns.iter().map(|c| c.width).collect();
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints(constraints)
            .split(row_area)
            .to_vec()
    }
}

impl<T: 'static> Component for DataTableComponent<T> {
    type Props = DataTableProps<T>;
    type Message = DataTableMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let mut this = Self {
            rows: props.rows.clone(),
            columns: props.columns.clone(),
            sorted_indices: Vec::new(),
            sort: props.sort,
            show_header: props.show_header,
            row_height: props.row_height.max(1),
            selected: props.selected.unwrap_or(0),
            scroll_offset: 0,
            viewport_height: 0,
            has_resized: false,
            focused: false,
            wrap_around: props.wrap_around,
            disabled: props.disabled,
            on_select: props.on_select.clone(),
            on_activate: props.on_activate.clone(),
            on_sort: props.on_sort.clone(),
            last_rect: Cell::new(Rect::ZERO),
            theme: RefCell::new(Theme::default()),
        };
        this.rebuild_sorted_indices();
        this
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.rows = props.rows.clone();
        self.columns = props.columns.clone();
        self.show_header = props.show_header;
        self.row_height = props.row_height.max(1);
        self.wrap_around = props.wrap_around;
        self.disabled = props.disabled;
        self.on_select = props.on_select.clone();
        self.on_activate = props.on_activate.clone();
        self.on_sort = props.on_sort.clone();
        if props.sort.is_some() {
            self.sort = props.sort;
        }
        if let Some(sel) = props.selected {
            self.selected = sel;
        }
        self.rebuild_sorted_indices();
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            DataTableMsg::ToggleSort(col) => {
                if self.toggle_sort_column(col) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            DataTableMsg::SetSort(sort) => {
                if self.sort != sort {
                    self.sort = sort;
                    self.rebuild_sorted_indices();
                    if let Some(cb) = &self.on_sort {
                        cb.emit(self.sort);
                    }
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            DataTableMsg::SelectRow(idx) => {
                if self.set_selected(idx) {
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
            self.clamp_viewport();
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

        match event {
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                let page = self.visible_data_rows().max(1);
                match key.code {
                    KeyCode::Down | KeyCode::Char('j') => {
                        let len = self.sorted_indices.len();
                        let next = if self.wrap_around && len > 0 {
                            (self.selected + 1) % len
                        } else {
                            self.selected.saturating_add(1)
                        };
                        if self.set_selected(next) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let len = self.sorted_indices.len();
                        let next = if self.wrap_around && len > 0 && self.selected == 0 {
                            len - 1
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
                        let last = self.sorted_indices.len().saturating_sub(1);
                        if self.set_selected(last) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Char('s') => {
                        if self.cycle_sort_keyboard() {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Enter => {
                        if let (Some(cb), Some(orig)) =
                            (&self.on_activate, self.selected_item_index())
                        {
                            cb.emit(orig);
                        }
                        EventPropagation::Stop
                    }
                    _ => EventPropagation::Continue,
                }
            }
            UiEvent::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    let rect = self.last_rect.get();
                    if rect.is_empty()
                        || mouse.column < rect.x
                        || mouse.column >= rect.x.saturating_add(rect.width)
                        || mouse.row < rect.y
                        || mouse.row >= rect.y.saturating_add(rect.height)
                    {
                        return EventPropagation::Continue;
                    }

                    // Header row click toggles column sort
                    if self.show_header && mouse.row == rect.y {
                        let header_area = Rect::new(rect.x, rect.y, rect.width, 1);
                        let col_rects = self.column_rects(header_area);
                        if let Some(col_idx) = col_rects.iter().position(|r| {
                            mouse.column >= r.x && mouse.column < r.x.saturating_add(r.width)
                        }) {
                            if self.toggle_sort_column(col_idx) {
                                ctx.invalidate();
                            }
                            return EventPropagation::Stop;
                        }
                    }

                    // Data row click selects row
                    let body_y = rect.y.saturating_add(u16::from(self.show_header));
                    if mouse.row >= body_y {
                        let row_h = usize::from(self.row_height.max(1));
                        let rel = usize::from(mouse.row.saturating_sub(body_y)) / row_h;
                        let target = self.scroll_offset.saturating_add(rel);
                        if target < self.sorted_indices.len() {
                            if self.set_selected(target) {
                                ctx.invalidate();
                            }
                            return EventPropagation::Stop;
                        }
                    }
                    EventPropagation::Continue
                }
                MouseEventKind::ScrollDown => {
                    let max_scroll = self
                        .sorted_indices
                        .len()
                        .saturating_sub(self.visible_data_rows().max(1));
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
                _ => EventPropagation::Continue,
            },
            _ => EventPropagation::Continue,
        }
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();

        let Some(template) = &props.row_template else {
            return UiNode::empty();
        };

        let visible = self.visible_data_rows();
        if visible == 0 || self.sorted_indices.is_empty() {
            return UiNode::empty();
        }

        let mut col = Column::new();
        if self.show_header {
            // Reserve 1 row for header drawn by `DataTableComponent::draw`
            col = col.child_with(Constraint::Length(1), UiNode::text(""));
        }

        let end = (self.scroll_offset + visible).min(self.sorted_indices.len());
        for &orig_idx in &self.sorted_indices[self.scroll_offset..end] {
            let row_node = template
                .render(&self.rows[orig_idx])
                .with_key(orig_idx as u64);
            col = col.child_with(Constraint::Length(self.row_height), row_node);
        }

        col.into_node()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        self.last_rect.set(area);

        let theme = self.theme.borrow();
        let buf = frame.buffer_mut();

        // 1. Draw header row
        if self.show_header {
            let header_area = Rect::new(area.x, area.y, area.width, 1);
            for x in header_area.x..header_area.x.saturating_add(header_area.width) {
                if let Some(cell) = buf.cell_mut((x, header_area.y)) {
                    cell.set_symbol(" ")
                        .set_style(theme.components.table_header);
                }
            }
            let col_rects = self.column_rects(header_area);
            for (col_idx, (col, col_rect)) in self.columns.iter().zip(col_rects.iter()).enumerate()
            {
                let indicator = match self.sort {
                    Some(s) if s.column == col_idx && s.direction == SortDirection::Ascending => {
                        " ▲"
                    }
                    Some(s) if s.column == col_idx && s.direction == SortDirection::Descending => {
                        " ▼"
                    }
                    _ => "",
                };
                let title = format!("{}{indicator}", col.header);
                draw_clipped(
                    buf,
                    col_rect.x,
                    col_rect.y,
                    usize::from(col_rect.width),
                    &title,
                    theme.components.table_header,
                );
            }
        }

        // 2. Draw data rows (skip cell text when custom SlotFn row_template renders children)
        let body_y = area.y.saturating_add(u16::from(self.show_header));
        let body_h = area.height.saturating_sub(u16::from(self.show_header));
        let row_h = self.row_height.max(1);
        let visible = usize::from(body_h / row_h);

        for vis in 0..visible {
            let visual_idx = self.scroll_offset + vis;
            let Some(&orig_idx) = self.sorted_indices.get(visual_idx) else {
                break;
            };
            let y = body_y + (vis as u16) * row_h;
            let row_style = if visual_idx == self.selected {
                if self.focused {
                    theme.components.selection
                } else {
                    theme.components.table_row_selected
                }
            } else if visual_idx % 2 == 1 {
                theme.components.table_row_alt
            } else {
                theme.components.table_row
            };

            for dy in 0..row_h {
                let ry = y + dy;
                if ry >= area.y.saturating_add(area.height) {
                    break;
                }
                for x in area.x..area.x.saturating_add(area.width) {
                    if let Some(cell) = buf.cell_mut((x, ry)) {
                        cell.set_symbol(" ").set_style(row_style);
                    }
                }
            }

            if props.row_template.is_none() {
                let row_area = Rect::new(area.x, y, area.width, 1);
                let col_rects = self.column_rects(row_area);
                let item = &self.rows[orig_idx];
                for (col, col_rect) in self.columns.iter().zip(col_rects.iter()) {
                    if let Some(accessor) = &col.accessor {
                        let text = accessor(item);
                        draw_clipped(
                            buf,
                            col_rect.x,
                            col_rect.y,
                            usize::from(col_rect.width),
                            text.as_str(),
                            row_style,
                        );
                    }
                }
            }
        }
    }
}

fn draw_clipped(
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

/// Declarative builder for a windowed, sortable [`DataTableComponent<T>`].
#[derive(Clone)]
pub struct DataTable<T: 'static> {
    props: DataTableProps<T>,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl<T: 'static> fmt::Debug for DataTable<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataTable")
            .field("props", &self.props)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("tab_index", &self.tab_index)
            .finish()
    }
}

impl<T: 'static> DataTable<T> {
    /// Creates a new [`DataTable<T>`] with the given backing row slice.
    #[must_use]
    pub fn new(rows: impl Into<Rc<[T]>>) -> Self {
        Self {
            props: DataTableProps {
                rows: rows.into(),
                columns: Vec::new(),
                row_template: None,
                show_header: true,
                row_height: 1,
                sort: None,
                selected: None,
                wrap_around: false,
                disabled: false,
                on_select: None,
                on_activate: None,
                on_sort: None,
            },
            key: None,
            constraint: None,
            tab_index: None,
        }
    }

    /// Appends a [`TableColumn<T>`] definition.
    #[must_use]
    pub fn column(mut self, column: TableColumn<T>) -> Self {
        self.props.columns.push(column);
        self
    }

    /// Extends columns from an iterator.
    #[must_use]
    pub fn columns(mut self, columns: impl IntoIterator<Item = TableColumn<T>>) -> Self {
        self.props.columns.extend(columns);
        self
    }

    /// Attaches a custom [`SlotFn<T>`] row template (window-virtualized to visible rows).
    #[must_use]
    pub fn row_template(mut self, template: SlotFn<T>) -> Self {
        self.props.row_template = Some(template);
        self
    }

    /// Toggles header row visibility (default `true`).
    #[inline]
    #[must_use]
    pub const fn show_header(mut self, show: bool) -> Self {
        self.props.show_header = show;
        self
    }

    /// Sets the fixed height of each data row (default `1`).
    #[inline]
    #[must_use]
    pub const fn row_height(mut self, height: u16) -> Self {
        self.props.row_height = height;
        self
    }

    /// Sets the initial active [`SortState`].
    #[inline]
    #[must_use]
    pub const fn sort(mut self, column: usize, direction: SortDirection) -> Self {
        self.props.sort = Some(SortState { column, direction });
        self
    }

    /// Sets the initially selected visual row index.
    #[inline]
    #[must_use]
    pub const fn selected(mut self, index: usize) -> Self {
        self.props.selected = Some(index);
        self
    }

    /// Enables or disables cyclic wrap-around navigation (`last -> first` and `first -> last`).
    #[inline]
    #[must_use]
    pub const fn wrap_around(mut self, wrap: bool) -> Self {
        self.props.wrap_around = wrap;
        self
    }

    /// Disables or enables interaction.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Registers a callback invoked with the original item index on selection change.
    #[must_use]
    pub fn on_select(mut self, callback: Callback<usize>) -> Self {
        self.props.on_select = Some(callback);
        self
    }

    /// Registers a callback invoked with the original item index on `Enter`.
    #[must_use]
    pub fn on_activate(mut self, callback: Callback<usize>) -> Self {
        self.props.on_activate = Some(callback);
        self
    }

    /// Registers a callback invoked whenever sort state changes.
    #[must_use]
    pub fn on_sort(mut self, callback: Callback<Option<SortState>>) -> Self {
        self.props.on_sort = Some(callback);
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
        let mut desc = ComponentDescriptor::of::<DataTableComponent<T>>(self.props, node_key);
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

impl<T: 'static> From<DataTable<T>> for UiNode {
    #[inline]
    fn from(table: DataTable<T>) -> Self {
        table.into_node()
    }
}
