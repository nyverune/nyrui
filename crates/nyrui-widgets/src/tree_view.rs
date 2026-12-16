//! Hierarchical expandable [`TreeView<T>`] navigation widget with keyboard/mouse expand,
//! collapse, parent jumping, windowed scrolling, and semantic `Theme` styling.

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
use std::collections::BTreeSet;
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;

/// Node inside a [`TreeView<T>`] hierarchy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode<T = ()> {
    /// Unique stable identifier for this node within the tree.
    pub id: SharedStr,
    /// Display label rendered for this row.
    pub label: SharedStr,
    /// Associated domain payload.
    pub data: T,
    /// Child sub-nodes (empty for leaves).
    pub children: Vec<TreeNode<T>>,
    /// Whether this branch starts expanded.
    pub expanded: bool,
}

impl<T> TreeNode<T> {
    /// Creates a new leaf [`TreeNode<T>`].
    #[must_use]
    pub fn new(id: impl Into<SharedStr>, label: impl Into<SharedStr>, data: T) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            data,
            children: Vec::new(),
            expanded: false,
        }
    }

    /// Appends a child [`TreeNode<T>`].
    #[must_use]
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    /// Appends multiple child nodes.
    #[must_use]
    pub fn children(mut self, children: impl IntoIterator<Item = Self>) -> Self {
        self.children.extend(children);
        self
    }

    /// Sets whether this branch is initially expanded.
    #[inline]
    #[must_use]
    pub const fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    /// Returns `true` if this node has at least one child.
    #[inline]
    #[must_use]
    pub fn is_branch(&self) -> bool {
        !self.children.is_empty()
    }
}

impl TreeNode<()> {
    /// Convenience constructor for a unit-data tree node.
    #[must_use]
    pub fn leaf(id: impl Into<SharedStr>, label: impl Into<SharedStr>) -> Self {
        Self::new(id, label, ())
    }
}

/// Properties configuring a [`TreeViewComponent<T>`].
#[derive(Clone)]
pub struct TreeViewProps<T: Clone + 'static> {
    /// Top-level root nodes of the tree.
    pub roots: Vec<TreeNode<T>>,
    /// Indentation columns per nesting depth (default `2`).
    pub indent_width: usize,
    /// Whether the tree view is disabled.
    pub disabled: bool,
    /// Callback invoked with the selected node's `id` whenever selection moves.
    pub on_select: Option<Callback<SharedStr>>,
    /// Callback invoked with `(id, is_expanded)` when a branch is expanded or collapsed.
    pub on_toggle: Option<Callback<(SharedStr, bool)>>,
    /// Callback invoked with a leaf node's `id` when activated via `Enter` / `Space`.
    pub on_activate: Option<Callback<SharedStr>>,
}

impl<T: Clone + fmt::Debug + 'static> fmt::Debug for TreeViewProps<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeViewProps")
            .field("roots", &self.roots)
            .field("indent_width", &self.indent_width)
            .field("disabled", &self.disabled)
            .finish()
    }
}

impl<T: Clone + 'static> Default for TreeViewProps<T> {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            indent_width: 2,
            disabled: false,
            on_select: None,
            on_toggle: None,
            on_activate: None,
        }
    }
}

impl<T: Clone + PartialEq + 'static> Props for TreeViewProps<T> {
    fn props_eq(&self, other: &Self) -> bool {
        self.roots == other.roots
            && self.indent_width == other.indent_width
            && self.disabled == other.disabled
    }
}

/// Imperative messages accepted by [`TreeViewComponent<T>`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeViewMsg {
    /// Expands or collapses the branch with `id`.
    SetExpanded {
        /// Target branch identifier.
        id: SharedStr,
        /// Desired expanded state.
        expanded: bool,
    },
    /// Expands all branches in the tree.
    ExpandAll,
    /// Collapses all branches in the tree.
    CollapseAll,
}

#[derive(Clone, Debug)]
struct VisibleTreeRow {
    id: SharedStr,
    label: SharedStr,
    depth: usize,
    parent_visible_idx: Option<usize>,
    has_children: bool,
    is_expanded: bool,
}

/// Retained runtime component implementing an expandable hierarchical tree view.
pub struct TreeViewComponent<T: Clone + 'static> {
    roots: Vec<TreeNode<T>>,
    expanded_ids: BTreeSet<SharedStr>,
    visible: Vec<VisibleTreeRow>,
    selected: usize,
    scroll_offset: usize,
    viewport_height: usize,
    indent_width: usize,
    focused: bool,
    disabled: bool,
    on_select: Option<Callback<SharedStr>>,
    on_toggle: Option<Callback<(SharedStr, bool)>>,
    on_activate: Option<Callback<SharedStr>>,
    last_rect: Cell<Rect>,
    theme: RefCell<Theme>,
}

impl<T: Clone + fmt::Debug + 'static> fmt::Debug for TreeViewComponent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeViewComponent")
            .field("visible_rows", &self.visible.len())
            .field("selected", &self.selected)
            .field("scroll_offset", &self.scroll_offset)
            .finish()
    }
}

impl<T: Clone + 'static> TreeViewComponent<T> {
    /// Returns the `id` of the currently selected visible node, if any.
    #[must_use]
    pub fn selected_id(&self) -> Option<&str> {
        self.visible.get(self.selected).map(|r| r.id.as_str())
    }

    /// Returns the number of currently visible flattened rows.
    #[inline]
    #[must_use]
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    fn collect_initial_expanded(nodes: &[TreeNode<T>], out: &mut BTreeSet<SharedStr>) {
        for node in nodes {
            if node.expanded && !node.children.is_empty() {
                out.insert(node.id.clone());
            }
            Self::collect_initial_expanded(&node.children, out);
        }
    }

    fn collect_all_branches(nodes: &[TreeNode<T>], out: &mut BTreeSet<SharedStr>) {
        for node in nodes {
            if !node.children.is_empty() {
                out.insert(node.id.clone());
                Self::collect_all_branches(&node.children, out);
            }
        }
    }

    fn rebuild_visible(&mut self) {
        self.visible.clear();
        flatten_nodes(&self.roots, 0, None, &self.expanded_ids, &mut self.visible);
        self.clamp_viewport();
    }

    fn clamp_viewport(&mut self) {
        let len = self.visible.len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(len - 1);
        let page = self.viewport_height.max(1);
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

    fn select_row(&mut self, idx: usize) -> bool {
        if self.visible.is_empty() {
            return false;
        }
        let clamped = idx.min(self.visible.len() - 1);
        let prev = self.selected;
        self.selected = clamped;
        self.clamp_viewport();
        if self.selected != prev {
            if let (Some(cb), Some(row)) = (&self.on_select, self.visible.get(self.selected)) {
                cb.emit(row.id.clone());
            }
            true
        } else {
            false
        }
    }

    fn set_expanded(&mut self, id: SharedStr, expanded: bool) -> bool {
        let changed = if expanded {
            self.expanded_ids.insert(id.clone())
        } else {
            self.expanded_ids.remove(&id)
        };
        if changed {
            self.rebuild_visible();
            if let Some(cb) = &self.on_toggle {
                cb.emit((id, expanded));
            }
        }
        changed
    }
}

fn flatten_nodes<T: Clone>(
    nodes: &[TreeNode<T>],
    depth: usize,
    parent_visible_idx: Option<usize>,
    expanded_ids: &BTreeSet<SharedStr>,
    out: &mut Vec<VisibleTreeRow>,
) {
    for node in nodes {
        let has_children = !node.children.is_empty();
        let is_expanded = has_children && expanded_ids.contains(&node.id);
        let my_idx = out.len();
        out.push(VisibleTreeRow {
            id: node.id.clone(),
            label: node.label.clone(),
            depth,
            parent_visible_idx,
            has_children,
            is_expanded,
        });
        if is_expanded {
            flatten_nodes(&node.children, depth + 1, Some(my_idx), expanded_ids, out);
        }
    }
}

impl<T: Clone + PartialEq + 'static> Component for TreeViewComponent<T> {
    type Props = TreeViewProps<T>;
    type Message = TreeViewMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let mut expanded_ids = BTreeSet::new();
        Self::collect_initial_expanded(&props.roots, &mut expanded_ids);
        let mut this = Self {
            roots: props.roots.clone(),
            expanded_ids,
            visible: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            viewport_height: 0,
            indent_width: props.indent_width,
            focused: false,
            disabled: props.disabled,
            on_select: props.on_select.clone(),
            on_toggle: props.on_toggle.clone(),
            on_activate: props.on_activate.clone(),
            last_rect: Cell::new(Rect::ZERO),
            theme: RefCell::new(Theme::default()),
        };
        this.rebuild_visible();
        this
    }

    fn update_props(
        &mut self,
        props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.roots = props.roots.clone();
        self.indent_width = props.indent_width;
        self.disabled = props.disabled;
        self.on_select = props.on_select.clone();
        self.on_toggle = props.on_toggle.clone();
        self.on_activate = props.on_activate.clone();
        self.rebuild_visible();
        ShouldRender::Yes
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            TreeViewMsg::SetExpanded { id, expanded } => {
                if self.set_expanded(id, expanded) {
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            TreeViewMsg::ExpandAll => {
                let before = self.expanded_ids.len();
                Self::collect_all_branches(&self.roots, &mut self.expanded_ids);
                if self.expanded_ids.len() != before {
                    self.rebuild_visible();
                    ShouldRender::Yes
                } else {
                    ShouldRender::No
                }
            }
            TreeViewMsg::CollapseAll => {
                if !self.expanded_ids.is_empty() {
                    self.expanded_ids.clear();
                    self.rebuild_visible();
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
        self.viewport_height = usize::from(new_rect.height);
        self.clamp_viewport();
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase != EventPhase::Target || self.disabled || self.visible.is_empty() {
            return EventPropagation::Continue;
        }

        match event {
            UiEvent::Key(key) if !matches!(key.kind, KeyEventKind::Release) => {
                let page = self.viewport_height.max(1);
                match key.code {
                    KeyCode::Down | KeyCode::Char('j') => {
                        if self.select_row(self.selected.saturating_add(1)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        if self.select_row(self.selected.saturating_sub(1)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::PageDown => {
                        if self.select_row(self.selected.saturating_add(page)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::PageUp => {
                        if self.select_row(self.selected.saturating_sub(page)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Home => {
                        if self.select_row(0) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::End => {
                        if self.select_row(self.visible.len().saturating_sub(1)) {
                            ctx.invalidate();
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(row) = self.visible.get(self.selected).cloned() {
                            if row.has_children {
                                if !row.is_expanded {
                                    if self.set_expanded(row.id, true) {
                                        ctx.invalidate();
                                    }
                                } else if self.selected + 1 < self.visible.len()
                                    && self.select_row(self.selected + 1)
                                {
                                    ctx.invalidate();
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        if let Some(row) = self.visible.get(self.selected).cloned() {
                            if row.has_children && row.is_expanded {
                                if self.set_expanded(row.id, false) {
                                    ctx.invalidate();
                                }
                            } else if let Some(parent_idx) = row.parent_visible_idx {
                                if self.select_row(parent_idx) {
                                    ctx.invalidate();
                                }
                            }
                        }
                        EventPropagation::Stop
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => {
                        if let Some(row) = self.visible.get(self.selected).cloned() {
                            if row.has_children {
                                if self.set_expanded(row.id, !row.is_expanded) {
                                    ctx.invalidate();
                                }
                            } else if let Some(cb) = &self.on_activate {
                                cb.emit(row.id);
                            }
                        }
                        EventPropagation::Stop
                    }
                    _ => EventPropagation::Continue,
                }
            }
            UiEvent::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                let rect = self.last_rect.get();
                if mouse.row >= rect.y && mouse.row < rect.y.saturating_add(rect.height) {
                    let rel_row = usize::from(mouse.row.saturating_sub(rect.y));
                    let target = self.scroll_offset.saturating_add(rel_row);
                    if let Some(row) = self.visible.get(target).cloned() {
                        let sel_changed = self.select_row(target);
                        let rel_col = usize::from(mouse.column.saturating_sub(rect.x));
                        let glyph_col = row.depth * self.indent_width;
                        let toggled =
                            if row.has_children && rel_col >= glyph_col && rel_col <= glyph_col + 1
                            {
                                self.set_expanded(row.id, !row.is_expanded)
                            } else {
                                false
                            };
                        if sel_changed || toggled {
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
        let vis_rows = usize::from(area.height);

        for vis in 0..vis_rows {
            let idx = self.scroll_offset + vis;
            let y = area.y + vis as u16;
            let Some(row) = self.visible.get(idx) else {
                break;
            };

            let style = if self.disabled {
                theme.components.input_disabled
            } else if idx == self.selected {
                if self.focused {
                    theme.components.selection
                } else {
                    theme.components.table_row_selected
                }
            } else {
                theme.components.text
            };

            for x in area.x..area.x.saturating_add(area.width) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ").set_style(style);
                }
            }

            let indent = " ".repeat(row.depth * self.indent_width);
            let glyph = if row.has_children {
                if row.is_expanded { "▾ " } else { "▸ " }
            } else {
                "• "
            };
            let line = format!("{indent}{glyph}{}", row.label);
            let mut col = 0usize;
            for g in line.graphemes(true) {
                let w = grapheme_width(g);
                if w == 0 {
                    continue;
                }
                if col + w > max_w {
                    break;
                }
                let x = area.x + col as u16;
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
    }
}

/// Declarative builder for a [`TreeViewComponent<T>`].
#[derive(Clone)]
pub struct TreeView<T: Clone + PartialEq + 'static = ()> {
    props: TreeViewProps<T>,
    key: Option<Key>,
    constraint: Option<Constraint>,
    tab_index: Option<i16>,
}

impl<T: Clone + PartialEq + fmt::Debug + 'static> fmt::Debug for TreeView<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeView")
            .field("props", &self.props)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("tab_index", &self.tab_index)
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> Default for TreeView<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + PartialEq + 'static> TreeView<T> {
    /// Creates an empty [`TreeView<T>`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            props: TreeViewProps::default(),
            key: None,
            constraint: None,
            tab_index: None,
        }
    }

    /// Appends a top-level root [`TreeNode<T>`].
    #[must_use]
    pub fn root(mut self, node: TreeNode<T>) -> Self {
        self.props.roots.push(node);
        self
    }

    /// Extends root nodes from an iterator.
    #[must_use]
    pub fn roots(mut self, nodes: impl IntoIterator<Item = TreeNode<T>>) -> Self {
        self.props.roots.extend(nodes);
        self
    }

    /// Sets the per-depth indentation width in terminal columns (default `2`).
    #[inline]
    #[must_use]
    pub const fn indent_width(mut self, width: usize) -> Self {
        self.props.indent_width = width;
        self
    }

    /// Disables or enables user interaction.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }

    /// Registers a callback invoked when the selected node changes.
    #[must_use]
    pub fn on_select(mut self, callback: Callback<SharedStr>) -> Self {
        self.props.on_select = Some(callback);
        self
    }

    /// Registers a callback invoked when a branch expands or collapses.
    #[must_use]
    pub fn on_toggle(mut self, callback: Callback<(SharedStr, bool)>) -> Self {
        self.props.on_toggle = Some(callback);
        self
    }

    /// Registers a callback invoked when a leaf node is activated via `Enter` / `Space`.
    #[must_use]
    pub fn on_activate(mut self, callback: Callback<SharedStr>) -> Self {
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
        let mut desc = ComponentDescriptor::of::<TreeViewComponent<T>>(self.props, node_key);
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

impl<T: Clone + PartialEq + 'static> From<TreeView<T>> for UiNode {
    #[inline]
    fn from(tree: TreeView<T>) -> Self {
        tree.into_node()
    }
}
