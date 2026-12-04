//! Stateful scrollable `ScrollArea` viewport with `(offset_x, offset_y)` state and clipping.
//!
//! Implements the `ScrollArea` layout component specified in **RFC-0001 §10.1**:
//! - Maintains `scroll_offset: (u16, u16)` in component state ([`ScrollAreaState`]).
//! - Automatically clamps scroll offsets to `[0, content_size - viewport_size]` on scroll
//!   events, content updates, and viewport resizes (`on_resize`).
//! - Evaluates children in virtual content coordinates and clips every descendant's cached
//!   [`Rect`] strictly to the allocated viewport via [`clip_rect_to_viewport`].
//! - Provides [`clip_buffer_to_viewport`] for copying clipped cell regions from a virtual
//!   [`ratatui::buffer::Buffer`] into a target frame buffer without out-of-bounds writes.

use crate::component::{Component, ComponentContext, RenderContext, ShouldRender};
use crate::id::{Key, NodeKey};
use crate::layout::padding::Padding;
use crate::layout::primitives::LayoutKind;
use crate::node::{Children, ComponentDescriptor, UiNode};
use crate::props::Props;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};

/// Active clipping window translating virtual scroll-space coordinates into screen-space [`Rect`]s.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ViewportClip {
    /// Screen-space viewport bounds that all clipped rectangles must stay inside.
    pub viewport: Rect,
    /// Scroll offset `(offset_x, offset_y)` into the virtual content space.
    pub offset: (u16, u16),
}

impl ViewportClip {
    /// Creates a new [`ViewportClip`] for `viewport` at scroll `offset`.
    #[inline]
    #[must_use]
    pub const fn new(viewport: Rect, offset: (u16, u16)) -> Self {
        Self { viewport, offset }
    }

    /// Clips `virtual_rect` against this viewport and translates the visible intersection
    /// into screen coordinates.
    #[inline]
    #[must_use]
    pub fn clip(&self, virtual_rect: Rect) -> Rect {
        clip_rect_to_viewport(virtual_rect, self.viewport, self.offset)
    }
}

/// Clips a rectangle expressed in virtual scroll coordinates against `viewport` at scroll
/// `offset = (offset_x, offset_y)`, returning the visible sub-rectangle in screen coordinates.
///
/// Returns [`Rect::ZERO`] when `virtual_rect` lies entirely outside the visible window
/// `[offset_x .. offset_x + viewport.width) × [offset_y .. offset_y + viewport.height)`
/// or when either rectangle is empty.
#[must_use]
pub fn clip_rect_to_viewport(virtual_rect: Rect, viewport: Rect, offset: (u16, u16)) -> Rect {
    if virtual_rect.is_empty() || viewport.is_empty() {
        return Rect::ZERO;
    }

    let v_left = i32::from(virtual_rect.x);
    let v_top = i32::from(virtual_rect.y);
    let v_right = v_left + i32::from(virtual_rect.width);
    let v_bottom = v_top + i32::from(virtual_rect.height);

    let clip_left = i32::from(offset.0);
    let clip_top = i32::from(offset.1);
    let clip_right = clip_left + i32::from(viewport.width);
    let clip_bottom = clip_top + i32::from(viewport.height);

    let inter_left = v_left.max(clip_left);
    let inter_top = v_top.max(clip_top);
    let inter_right = v_right.min(clip_right);
    let inter_bottom = v_bottom.min(clip_bottom);

    if inter_left >= inter_right || inter_top >= inter_bottom {
        return Rect::ZERO;
    }

    let screen_x = i32::from(viewport.x) + (inter_left - clip_left);
    let screen_y = i32::from(viewport.y) + (inter_top - clip_top);
    let width = (inter_right - inter_left) as u16;
    let height = (inter_bottom - inter_top) as u16;

    Rect::new(screen_x as u16, screen_y as u16, width, height)
}

/// Copies the visible cell sub-region of `content_buf` (starting at `offset = (offset_x, offset_y)`)
/// into `target_buf`, strictly clipped to `viewport` and `target_buf.area`.
///
/// Any cells in `content_buf` outside the visible viewport window are ignored, guaranteeing
/// that scrolled content never bleeds outside its allocated `Rect`.
pub fn clip_buffer_to_viewport(
    content_buf: &Buffer,
    target_buf: &mut Buffer,
    viewport: Rect,
    offset: (u16, u16),
) {
    let dest = viewport.intersection(*target_buf.area());
    if dest.is_empty() || content_buf.area().is_empty() {
        return;
    }

    let src_area = *content_buf.area();
    let dest_dx = dest.x.saturating_sub(viewport.x);
    let dest_dy = dest.y.saturating_sub(viewport.y);

    for row in 0..dest.height {
        let Some(src_y) = offset
            .1
            .checked_add(dest_dy)
            .and_then(|v| v.checked_add(row))
        else {
            break;
        };
        if src_y < src_area.y || src_y >= src_area.bottom() {
            continue;
        }
        let dst_y = dest.y + row;

        for col in 0..dest.width {
            let Some(src_x) = offset
                .0
                .checked_add(dest_dx)
                .and_then(|v| v.checked_add(col))
            else {
                break;
            };
            if src_x < src_area.x || src_x >= src_area.right() {
                continue;
            }
            let dst_x = dest.x + col;

            if let (Some(src_cell), Some(dst_cell)) = (
                content_buf.cell((src_x, src_y)),
                target_buf.cell_mut((dst_x, dst_y)),
            ) {
                *dst_cell = src_cell.clone();
            }
        }
    }
}

/// Configuration properties for [`ScrollAreaState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollAreaProps {
    /// Virtual content width in columns, or `None` to match the viewport width.
    pub content_width: Option<u16>,
    /// Virtual content height in rows, or `None` to match the viewport height.
    pub content_height: Option<u16>,
    /// Initial scroll offset `(offset_x, offset_y)` applied on mount.
    pub initial_offset: (u16, u16),
    /// Inner padding between the `ScrollArea`'s bounds and its clipped viewport.
    pub padding: Padding,
    /// Whether horizontal scrolling is enabled (default `true`).
    pub horizontal_scroll: bool,
    /// Whether vertical scrolling is enabled (default `true`).
    pub vertical_scroll: bool,
}

impl Default for ScrollAreaProps {
    #[inline]
    fn default() -> Self {
        Self {
            content_width: None,
            content_height: None,
            initial_offset: (0, 0),
            padding: Padding::ZERO,
            horizontal_scroll: true,
            vertical_scroll: true,
        }
    }
}

impl Props for ScrollAreaProps {
    #[inline]
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

/// Messages accepted by [`ScrollAreaState`] to update scroll position or virtual content dimensions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ScrollAreaMsg {
    /// Sets the scroll offset to `(x, y)` (clamped to valid content bounds).
    ScrollTo {
        /// Target horizontal scroll offset in columns.
        x: u16,
        /// Target vertical scroll offset in rows.
        y: u16,
    },
    /// Shifts the scroll offset by `(dx, dy)` cells (clamped to valid content bounds).
    ScrollBy {
        /// Signed horizontal scroll delta in columns.
        dx: i32,
        /// Signed vertical scroll delta in rows.
        dy: i32,
    },
    /// Scrolls vertically to the top (`offset_y = 0`).
    ScrollToTop,
    /// Scrolls vertically to the bottom (`offset_y = max_offset_y`).
    ScrollToBottom,
    /// Scrolls horizontally to the left edge (`offset_x = 0`).
    ScrollToLeft,
    /// Scrolls horizontally to the right edge (`offset_x = max_offset_x`).
    ScrollToRight,
    /// Scrolls up by one viewport page height.
    PageUp,
    /// Scrolls down by one viewport page height.
    PageDown,
    /// Dynamically updates the virtual content size and re-clamps scroll offsets.
    SetContentSize {
        /// New virtual content width (`None` matches viewport width).
        width: Option<u16>,
        /// New virtual content height (`None` matches viewport height).
        height: Option<u16>,
    },
}

/// Persistent arena component state for a [`ScrollArea`].
///
/// Tracks `(offset_x, offset_y)`, virtual content size, and the latest allocated viewport
/// bounds updated via [`Component::on_resize`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollAreaState {
    offset_x: u16,
    offset_y: u16,
    content_width: Option<u16>,
    content_height: Option<u16>,
    viewport: Rect,
    padding: Padding,
    horizontal_scroll: bool,
    vertical_scroll: bool,
}

impl ScrollAreaState {
    /// Returns the current scroll offset as `(offset_x, offset_y)`.
    #[inline]
    #[must_use]
    pub const fn scroll_offset(&self) -> (u16, u16) {
        (self.offset_x, self.offset_y)
    }

    /// Returns the horizontal scroll offset in columns.
    #[inline]
    #[must_use]
    pub const fn offset_x(&self) -> u16 {
        self.offset_x
    }

    /// Returns the vertical scroll offset in rows.
    #[inline]
    #[must_use]
    pub const fn offset_y(&self) -> u16 {
        self.offset_y
    }

    /// Returns the configured virtual content width, if any.
    #[inline]
    #[must_use]
    pub const fn content_width(&self) -> Option<u16> {
        self.content_width
    }

    /// Returns the configured virtual content height, if any.
    #[inline]
    #[must_use]
    pub const fn content_height(&self) -> Option<u16> {
        self.content_height
    }

    /// Returns the inner clipped viewport [`Rect`] (after padding) recorded from the latest layout pass.
    #[inline]
    #[must_use]
    pub const fn viewport(&self) -> Rect {
        self.viewport
    }

    /// Returns the inner [`Padding`].
    #[inline]
    #[must_use]
    pub const fn padding(&self) -> Padding {
        self.padding
    }

    /// Returns the maximum valid scroll offset `(max_x, max_y)` for `viewport`.
    #[inline]
    #[must_use]
    pub const fn max_offset_for(&self, viewport: Rect) -> (u16, u16) {
        let max_x = if self.horizontal_scroll {
            match self.content_width {
                Some(w) => w.saturating_sub(viewport.width),
                None => 0,
            }
        } else {
            0
        };
        let max_y = if self.vertical_scroll {
            match self.content_height {
                Some(h) => h.saturating_sub(viewport.height),
                None => 0,
            }
        } else {
            0
        };
        (max_x, max_y)
    }

    /// Returns the maximum valid scroll offset `(max_x, max_y)` for the current cached viewport.
    #[inline]
    #[must_use]
    pub const fn max_offset(&self) -> (u16, u16) {
        self.max_offset_for(self.viewport)
    }

    /// Computes the clamped effective scroll offset and virtual content canvas [`Rect`]
    /// for a given inner `viewport`.
    #[inline]
    #[must_use]
    pub const fn resolve_virtual_canvas(&self, viewport: Rect) -> (Rect, (u16, u16)) {
        let (max_x, max_y) = self.max_offset_for(viewport);
        let eff_x = if self.offset_x < max_x {
            self.offset_x
        } else {
            max_x
        };
        let eff_y = if self.offset_y < max_y {
            self.offset_y
        } else {
            max_y
        };

        let virtual_w = match self.content_width {
            Some(w) if w > viewport.width => w,
            _ => viewport.width,
        };
        let virtual_h = match self.content_height {
            Some(h) if h > viewport.height => h,
            _ => viewport.height,
        };

        (Rect::new(0, 0, virtual_w, virtual_h), (eff_x, eff_y))
    }

    /// Copies the currently visible scrolled sub-region of `content_buf` into `target_buf`
    /// clipped to the cached viewport.
    pub fn clip_buffer(&self, content_buf: &Buffer, target_buf: &mut Buffer) {
        let (_, offset) = self.resolve_virtual_canvas(self.viewport);
        clip_buffer_to_viewport(content_buf, target_buf, self.viewport, offset);
    }

    fn clamp_offsets(&mut self) -> bool {
        let (max_x, max_y) = self.max_offset();
        let next_x = self.offset_x.min(max_x);
        let next_y = self.offset_y.min(max_y);
        let changed = next_x != self.offset_x || next_y != self.offset_y;
        self.offset_x = next_x;
        self.offset_y = next_y;
        changed
    }

    fn set_offset(&mut self, x: u16, y: u16) -> ShouldRender {
        let (max_x, max_y) = self.max_offset();
        let next_x = if self.horizontal_scroll {
            x.min(max_x)
        } else {
            0
        };
        let next_y = if self.vertical_scroll {
            y.min(max_y)
        } else {
            0
        };
        if next_x != self.offset_x || next_y != self.offset_y {
            self.offset_x = next_x;
            self.offset_y = next_y;
            ShouldRender::Yes
        } else {
            ShouldRender::No
        }
    }
}

impl Component for ScrollAreaState {
    type Props = ScrollAreaProps;
    type Message = ScrollAreaMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            offset_x: if props.horizontal_scroll {
                props.initial_offset.0
            } else {
                0
            },
            offset_y: if props.vertical_scroll {
                props.initial_offset.1
            } else {
                0
            },
            content_width: props.content_width,
            content_height: props.content_height,
            viewport: Rect::ZERO,
            padding: props.padding,
            horizontal_scroll: props.horizontal_scroll,
            vertical_scroll: props.vertical_scroll,
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        let config_changed = self.content_width != new_props.content_width
            || self.content_height != new_props.content_height
            || self.padding != new_props.padding
            || self.horizontal_scroll != new_props.horizontal_scroll
            || self.vertical_scroll != new_props.vertical_scroll;

        self.content_width = new_props.content_width;
        self.content_height = new_props.content_height;
        self.padding = new_props.padding;
        self.horizontal_scroll = new_props.horizontal_scroll;
        self.vertical_scroll = new_props.vertical_scroll;

        let clamped = self.clamp_offsets();
        ShouldRender::from(config_changed || clamped)
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            ScrollAreaMsg::ScrollTo { x, y } => self.set_offset(x, y),
            ScrollAreaMsg::ScrollBy { dx, dy } => {
                let next_x = (i32::from(self.offset_x) + dx).clamp(0, i32::from(u16::MAX)) as u16;
                let next_y = (i32::from(self.offset_y) + dy).clamp(0, i32::from(u16::MAX)) as u16;
                self.set_offset(next_x, next_y)
            }
            ScrollAreaMsg::ScrollToTop => self.set_offset(self.offset_x, 0),
            ScrollAreaMsg::ScrollToBottom => {
                let (_, max_y) = self.max_offset();
                self.set_offset(self.offset_x, max_y)
            }
            ScrollAreaMsg::ScrollToLeft => self.set_offset(0, self.offset_y),
            ScrollAreaMsg::ScrollToRight => {
                let (max_x, _) = self.max_offset();
                self.set_offset(max_x, self.offset_y)
            }
            ScrollAreaMsg::PageUp => {
                let step = self.viewport.height;
                self.set_offset(self.offset_x, self.offset_y.saturating_sub(step))
            }
            ScrollAreaMsg::PageDown => {
                let step = self.viewport.height;
                self.set_offset(self.offset_x, self.offset_y.saturating_add(step))
            }
            ScrollAreaMsg::SetContentSize { width, height } => {
                let size_changed = self.content_width != width || self.content_height != height;
                self.content_width = width;
                self.content_height = height;
                let clamped = self.clamp_offsets();
                ShouldRender::from(size_changed || clamped)
            }
        }
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        // Inline children are owned and reconciled directly via `ComponentDescriptor::inline_children`.
        UiNode::Empty
    }

    fn on_resize(&mut self, _old_rect: Rect, new_rect: Rect, _ctx: &mut ComponentContext<Self>) {
        self.viewport = self.padding.apply(new_rect);
        let _ = self.clamp_offsets();
    }
}

/// Declarative builder for a stateful scrollable [`ScrollArea`] viewport (**RFC-0001 §10.1**).
///
/// Lays out children in virtual content space `(0, 0, virtual_w, virtual_h)` and clips
/// every descendant's cached [`Rect`] to the allocated screen viewport shifted by
/// `(offset_x, offset_y)`.
#[derive(Debug)]
pub struct ScrollArea {
    props: ScrollAreaProps,
    constraint: Option<Constraint>,
    key: NodeKey,
    children: Children,
    next_slot: u32,
}

impl Default for ScrollArea {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollArea {
    /// Creates a new empty [`ScrollArea`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            props: ScrollAreaProps::default(),
            constraint: None,
            key: NodeKey::positional(0, 0),
            children: Children::new(),
            next_slot: 0,
        }
    }

    /// Sets the virtual content width in columns.
    #[inline]
    #[must_use]
    pub fn content_width(mut self, width: u16) -> Self {
        self.props.content_width = Some(width);
        self
    }

    /// Sets the virtual content height in rows.
    #[inline]
    #[must_use]
    pub fn content_height(mut self, height: u16) -> Self {
        self.props.content_height = Some(height);
        self
    }

    /// Sets both virtual content width and height in cells.
    #[inline]
    #[must_use]
    pub fn content_size(mut self, width: u16, height: u16) -> Self {
        self.props.content_width = Some(width);
        self.props.content_height = Some(height);
        self
    }

    /// Sets the initial scroll offset `(offset_x, offset_y)`.
    #[inline]
    #[must_use]
    pub fn initial_offset(mut self, offset_x: u16, offset_y: u16) -> Self {
        self.props.initial_offset = (offset_x, offset_y);
        self
    }

    /// Sets inner [`Padding`] applied around the clipped viewport.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.props.padding = padding.into();
        self
    }

    /// Enables or disables horizontal scrolling (enabled by default).
    #[inline]
    #[must_use]
    pub fn horizontal_scroll(mut self, enabled: bool) -> Self {
        self.props.horizontal_scroll = enabled;
        self
    }

    /// Enables or disables vertical scrolling (enabled by default).
    #[inline]
    #[must_use]
    pub fn vertical_scroll(mut self, enabled: bool) -> Self {
        self.props.vertical_scroll = enabled;
        self
    }

    /// Sets the [`Constraint`] applied to this `ScrollArea` when nested inside a [`Row`](crate::layout::Row)
    /// or [`Column`](crate::layout::Column).
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Appends a child node to be laid out in virtual content coordinates and clipped to the viewport.
    #[inline]
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Conditionally appends an optional child node, reserving its positional slot when `None`.
    #[inline]
    #[must_use]
    pub fn child_opt(mut self, child: Option<impl Into<UiNode>>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        if let Some(c) = child {
            self.children.push(c.into().with_positional_index(slot));
        }
        self
    }

    /// Appends multiple child nodes.
    #[inline]
    #[must_use]
    pub fn children<I, N>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item = N>,
        N: Into<UiNode>,
    {
        for child in children {
            let slot = self.next_slot;
            self.next_slot = self.next_slot.saturating_add(1);
            self.children.push(child.into().with_positional_index(slot));
        }
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this `ScrollArea`.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Consumes this builder and returns a stateful [`ComponentDescriptor`] with inline children.
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let layout = LayoutKind::ScrollArea(self.props.clone());
        let mut desc = ComponentDescriptor::of::<ScrollAreaState>(self.props, self.key)
            .with_layout(layout)
            .with_inline_children(self.children.into_vec());

        if let Some(c) = self.constraint {
            desc = desc.with_constraint(c);
        }
        desc
    }

    /// Consumes this builder and converts it into a [`UiNode`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl From<ScrollArea> for UiNode {
    #[inline]
    fn from(area: ScrollArea) -> Self {
        area.into_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_rect_to_viewport_handles_full_partial_and_culled() {
        let viewport = Rect::new(10, 5, 40, 10);
        let offset = (0, 8);

        // Above viewport [8..18)
        assert_eq!(
            clip_rect_to_viewport(Rect::new(0, 0, 40, 5), viewport, offset),
            Rect::ZERO
        );
        // Partially visible at top: virtual y 5..10 -> visible 8..10 -> screen y 5..7
        assert_eq!(
            clip_rect_to_viewport(Rect::new(0, 5, 40, 5), viewport, offset),
            Rect::new(10, 5, 40, 2)
        );
        // Fully visible: virtual y 10..15 -> screen y 7..12
        assert_eq!(
            clip_rect_to_viewport(Rect::new(0, 10, 40, 5), viewport, offset),
            Rect::new(10, 7, 40, 5)
        );
        // Partially visible at bottom: virtual y 15..20 -> visible 15..18 -> screen y 12..15
        assert_eq!(
            clip_rect_to_viewport(Rect::new(0, 15, 40, 5), viewport, offset),
            Rect::new(10, 12, 40, 3)
        );
        // Below viewport
        assert_eq!(
            clip_rect_to_viewport(Rect::new(0, 20, 40, 5), viewport, offset),
            Rect::ZERO
        );
    }

    #[test]
    fn clip_buffer_to_viewport_copies_only_visible_window() {
        // Virtual content: 6x4 grid filled with ASCII coordinates
        let mut content = Buffer::empty(Rect::new(0, 0, 6, 4));
        for y in 0..4u16 {
            for x in 0..6u16 {
                let ch = (b'A' + (y * 6 + x) as u8) as char;
                if let Some(cell) = content.cell_mut((x, y)) {
                    cell.set_char(ch);
                }
            }
        }

        // Target buffer: 10x6 initialized with '.'
        let mut target = Buffer::empty(Rect::new(0, 0, 10, 6));
        for y in 0..6u16 {
            for x in 0..10u16 {
                if let Some(cell) = target.cell_mut((x, y)) {
                    cell.set_char('.');
                }
            }
        }

        // Viewport at (2, 1) of size 3x2, scrolled by offset (2, 1)
        // Expected virtual cells: (2..5, 1..3) => row 1 cols 2,3,4 = 'I','J','K'; row 2 cols 2,3,4 = 'O','P','Q'
        clip_buffer_to_viewport(&content, &mut target, Rect::new(2, 1, 3, 2), (2, 1));

        assert_eq!(target.cell((2, 1)).map(|c| c.symbol()), Some("I"));
        assert_eq!(target.cell((3, 1)).map(|c| c.symbol()), Some("J"));
        assert_eq!(target.cell((4, 1)).map(|c| c.symbol()), Some("K"));
        assert_eq!(target.cell((2, 2)).map(|c| c.symbol()), Some("O"));
        assert_eq!(target.cell((3, 2)).map(|c| c.symbol()), Some("P"));
        assert_eq!(target.cell((4, 2)).map(|c| c.symbol()), Some("Q"));

        // Cells outside viewport remain untouched '.'
        assert_eq!(target.cell((1, 1)).map(|c| c.symbol()), Some("."));
        assert_eq!(target.cell((5, 1)).map(|c| c.symbol()), Some("."));
        assert_eq!(target.cell((2, 0)).map(|c| c.symbol()), Some("."));
        assert_eq!(target.cell((2, 3)).map(|c| c.symbol()), Some("."));
    }
}
