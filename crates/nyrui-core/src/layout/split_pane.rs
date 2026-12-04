//! Stateful two-pane `SplitPane` container maintaining its resizable ratio in component state.
//!
//! Implements the `SplitPane` layout component specified in **RFC-0001 §10.1**:
//! a stateful two-pane container storing its split ratio locally in [`SplitPaneState`],
//! supporting programmatic ratio updates, delta adjustments, and coordinate drag resizing
//! via [`SplitPaneMsg`].

use crate::component::{Component, ComponentContext, RenderContext, ShouldRender};
use crate::id::{Key, NodeKey};
use crate::layout::padding::Padding;
use crate::layout::primitives::{LayoutKind, Spacer};
use crate::node::{ComponentDescriptor, UiNode};
use crate::props::Props;

use ratatui::layout::{Constraint, Direction, Rect};

/// Computed geometry for a [`SplitPane`]: first pane, optional divider, and second pane.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitRects {
    /// Allocated area for the first (left or top) pane.
    pub first: Rect,
    /// Optional allocated area for the divider track when `divider_size > 0`.
    pub divider: Option<Rect>,
    /// Allocated area for the second (right or bottom) pane.
    pub second: Rect,
}

/// Configuration properties for [`SplitPaneState`].
#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneProps {
    /// Split axis (`Direction::Horizontal` for left/right, `Direction::Vertical` for top/bottom).
    pub direction: Direction,
    /// Initial split ratio in `[0.0, 1.0]` used when the component is first mounted or reset.
    pub initial_ratio: f32,
    /// Minimum allowed split ratio in `[0.0, 1.0]`.
    pub min_ratio: f32,
    /// Maximum allowed split ratio in `[0.0, 1.0]`.
    pub max_ratio: f32,
    /// Width (for horizontal splits) or height (for vertical splits) reserved for the divider in cells.
    pub divider_size: u16,
    /// Inner padding applied before splitting the two panes.
    pub padding: Padding,
}

impl Default for SplitPaneProps {
    #[inline]
    fn default() -> Self {
        Self {
            direction: Direction::Horizontal,
            initial_ratio: 0.5,
            min_ratio: 0.0,
            max_ratio: 1.0,
            divider_size: 0,
            padding: Padding::ZERO,
        }
    }
}

impl Props for SplitPaneProps {
    #[inline]
    fn props_eq(&self, other: &Self) -> bool {
        self.direction == other.direction
            && self.initial_ratio.to_bits() == other.initial_ratio.to_bits()
            && self.min_ratio.to_bits() == other.min_ratio.to_bits()
            && self.max_ratio.to_bits() == other.max_ratio.to_bits()
            && self.divider_size == other.divider_size
            && self.padding == other.padding
    }
}

/// Messages accepted by [`SplitPaneState`] to resize or reset the pane split ratio.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SplitPaneMsg {
    /// Sets the split ratio directly (clamped to `[min_ratio, max_ratio]`).
    SetRatio(f32),
    /// Adjusts the current split ratio by a signed delta (clamped to `[min_ratio, max_ratio]`).
    AdjustRatio(f32),
    /// Updates the split ratio by dragging the divider to an absolute terminal coordinate
    /// (`column` for horizontal splits, `row` for vertical splits) relative to the cached `Rect`.
    DragTo(u16),
    /// Resets the split ratio back to `initial_ratio` (clamped to `[min_ratio, max_ratio]`).
    Reset,
}

/// Persistent arena component state for a [`SplitPane`].
///
/// Stores the live resizable `ratio` locally so parent re-renders preserve user-adjusted
/// split positions while updating pane children in-place.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneState {
    direction: Direction,
    ratio: f32,
    initial_ratio: f32,
    min_ratio: f32,
    max_ratio: f32,
    divider_size: u16,
    padding: Padding,
    last_rect: Rect,
}

impl SplitPaneState {
    /// Returns the current clamped split ratio in `[0.0, 1.0]`.
    #[inline]
    #[must_use]
    pub const fn ratio(&self) -> f32 {
        self.ratio
    }

    /// Returns the split [`Direction`].
    #[inline]
    #[must_use]
    pub const fn direction(&self) -> Direction {
        self.direction
    }

    /// Returns the configured minimum split ratio.
    #[inline]
    #[must_use]
    pub const fn min_ratio(&self) -> f32 {
        self.min_ratio
    }

    /// Returns the configured maximum split ratio.
    #[inline]
    #[must_use]
    pub const fn max_ratio(&self) -> f32 {
        self.max_ratio
    }

    /// Returns the divider size in terminal cells.
    #[inline]
    #[must_use]
    pub const fn divider_size(&self) -> u16 {
        self.divider_size
    }

    /// Returns the configured inner [`Padding`].
    #[inline]
    #[must_use]
    pub const fn padding(&self) -> Padding {
        self.padding
    }

    /// Returns the most recently allocated bounding [`Rect`] recorded via `on_resize`.
    #[inline]
    #[must_use]
    pub const fn last_rect(&self) -> Rect {
        self.last_rect
    }

    /// Computes exact [`SplitRects`] (first pane, optional divider, second pane) within `area`.
    #[must_use]
    pub fn compute_panes(&self, area: Rect) -> SplitRects {
        compute_split_rects(
            area,
            self.direction,
            self.ratio,
            self.min_ratio,
            self.max_ratio,
            self.divider_size,
            self.padding,
        )
    }

    /// Returns the computed divider [`Rect`] within `area`, or `None` if `divider_size == 0`
    /// or `area` has zero span along the split axis.
    #[must_use]
    pub fn divider_rect(&self, area: Rect) -> Option<Rect> {
        self.compute_panes(area).divider
    }

    fn set_clamped_ratio(&mut self, next: f32) -> ShouldRender {
        let clamped = clamp_ratio(next, self.min_ratio, self.max_ratio);
        if (clamped - self.ratio).abs() > f32::EPSILON {
            self.ratio = clamped;
            ShouldRender::Yes
        } else {
            ShouldRender::No
        }
    }
}

impl Component for SplitPaneState {
    type Props = SplitPaneProps;
    type Message = SplitPaneMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let (min_r, max_r) = normalize_bounds(props.min_ratio, props.max_ratio);
        let initial = clamp_ratio(props.initial_ratio, min_r, max_r);
        Self {
            direction: props.direction,
            ratio: initial,
            initial_ratio: initial,
            min_ratio: min_r,
            max_ratio: max_r,
            divider_size: props.divider_size,
            padding: props.padding,
            last_rect: Rect::ZERO,
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        let (min_r, max_r) = normalize_bounds(new_props.min_ratio, new_props.max_ratio);
        let next_initial = clamp_ratio(new_props.initial_ratio, min_r, max_r);
        // Preserve the user's current ratio while clamping to updated bounds.
        let next_ratio = clamp_ratio(self.ratio, min_r, max_r);

        let changed = self.direction != new_props.direction
            || self.divider_size != new_props.divider_size
            || self.padding != new_props.padding
            || (self.min_ratio - min_r).abs() > f32::EPSILON
            || (self.max_ratio - max_r).abs() > f32::EPSILON
            || (self.ratio - next_ratio).abs() > f32::EPSILON;

        self.direction = new_props.direction;
        self.min_ratio = min_r;
        self.max_ratio = max_r;
        self.initial_ratio = next_initial;
        self.ratio = next_ratio;
        self.divider_size = new_props.divider_size;
        self.padding = new_props.padding;

        ShouldRender::from(changed)
    }

    fn update(&mut self, msg: Self::Message, _ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            SplitPaneMsg::SetRatio(r) => self.set_clamped_ratio(r),
            SplitPaneMsg::AdjustRatio(delta) => self.set_clamped_ratio(self.ratio + delta),
            SplitPaneMsg::DragTo(coord) => {
                let inner = self.padding.apply(self.last_rect);
                let (origin, total) = match self.direction {
                    Direction::Horizontal => (inner.x, inner.width),
                    Direction::Vertical => (inner.y, inner.height),
                };
                let usable = total.saturating_sub(self.divider_size.min(total));
                if usable == 0 {
                    return ShouldRender::No;
                }
                let relative = coord.saturating_sub(origin).min(usable);
                let next_ratio = f32::from(relative) / f32::from(usable);
                self.set_clamped_ratio(next_ratio)
            }
            SplitPaneMsg::Reset => self.set_clamped_ratio(self.initial_ratio),
        }
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        // Inline children are owned and reconciled directly via `ComponentDescriptor::inline_children`.
        UiNode::Empty
    }

    fn on_resize(&mut self, _old_rect: Rect, new_rect: Rect, _ctx: &mut ComponentContext<Self>) {
        self.last_rect = new_rect;
    }
}

/// Computes exact [`SplitRects`] for a two-pane split given layout parameters.
#[must_use]
pub(crate) fn compute_split_rects(
    area: Rect,
    direction: Direction,
    ratio: f32,
    min_ratio: f32,
    max_ratio: f32,
    divider_size: u16,
    padding: Padding,
) -> SplitRects {
    let inner = padding.apply(area);
    let (min_r, max_r) = normalize_bounds(min_ratio, max_ratio);
    let clamped = clamp_ratio(ratio, min_r, max_r);

    let total = match direction {
        Direction::Horizontal => inner.width,
        Direction::Vertical => inner.height,
    };

    let effective_divider = divider_size.min(total);
    let usable = total.saturating_sub(effective_divider);
    let first_len = ((f32::from(usable) * clamped).round() as u16).min(usable);
    let second_len = usable.saturating_sub(first_len);

    match direction {
        Direction::Horizontal => {
            let first = Rect::new(inner.x, inner.y, first_len, inner.height);
            let divider_x = inner.x.saturating_add(first_len);
            let divider = (effective_divider > 0)
                .then(|| Rect::new(divider_x, inner.y, effective_divider, inner.height));
            let second_x = divider_x.saturating_add(effective_divider);
            let second = Rect::new(second_x, inner.y, second_len, inner.height);
            SplitRects {
                first,
                divider,
                second,
            }
        }
        Direction::Vertical => {
            let first = Rect::new(inner.x, inner.y, inner.width, first_len);
            let divider_y = inner.y.saturating_add(first_len);
            let divider = (effective_divider > 0)
                .then(|| Rect::new(inner.x, divider_y, inner.width, effective_divider));
            let second_y = divider_y.saturating_add(effective_divider);
            let second = Rect::new(inner.x, second_y, inner.width, second_len);
            SplitRects {
                first,
                divider,
                second,
            }
        }
    }
}

#[inline]
fn normalize_bounds(min_ratio: f32, max_ratio: f32) -> (f32, f32) {
    let min_c = if min_ratio.is_nan() {
        0.0
    } else {
        min_ratio.clamp(0.0, 1.0)
    };
    let max_c = if max_ratio.is_nan() {
        1.0
    } else {
        max_ratio.clamp(0.0, 1.0)
    };
    if min_c <= max_c {
        (min_c, max_c)
    } else {
        (max_c, max_c)
    }
}

#[inline]
fn clamp_ratio(ratio: f32, min_ratio: f32, max_ratio: f32) -> f32 {
    if ratio.is_nan() {
        (min_ratio + max_ratio) * 0.5
    } else {
        ratio.clamp(min_ratio, max_ratio).clamp(0.0, 1.0)
    }
}

/// Declarative builder for a stateful two-pane [`SplitPane`] container (**RFC-0001 §10.1**).
///
/// Maintains its split ratio in [`SplitPaneState`] across renders and updates dynamically
/// in response to [`SplitPaneMsg`] messages (`SetRatio`, `AdjustRatio`, `DragTo`, `Reset`).
#[derive(Debug)]
pub struct SplitPane {
    props: SplitPaneProps,
    constraint: Option<Constraint>,
    key: NodeKey,
    first: Option<UiNode>,
    second: Option<UiNode>,
}

impl Default for SplitPane {
    #[inline]
    fn default() -> Self {
        Self::horizontal(0.5)
    }
}

impl SplitPane {
    /// Creates a [`SplitPane`] with explicit [`Direction`] and initial split ratio.
    #[inline]
    #[must_use]
    pub fn new(direction: Direction, initial_ratio: f32) -> Self {
        Self {
            props: SplitPaneProps {
                direction,
                initial_ratio,
                ..SplitPaneProps::default()
            },
            constraint: None,
            key: NodeKey::positional(0, 0),
            first: None,
            second: None,
        }
    }

    /// Creates a horizontal (left / right) [`SplitPane`] with the given initial ratio.
    #[inline]
    #[must_use]
    pub fn horizontal(initial_ratio: f32) -> Self {
        Self::new(Direction::Horizontal, initial_ratio)
    }

    /// Creates a vertical (top / bottom) [`SplitPane`] with the given initial ratio.
    #[inline]
    #[must_use]
    pub fn vertical(initial_ratio: f32) -> Self {
        Self::new(Direction::Vertical, initial_ratio)
    }

    /// Sets the minimum allowed split ratio in `[0.0, 1.0]`.
    #[inline]
    #[must_use]
    pub fn min_ratio(mut self, min_ratio: f32) -> Self {
        self.props.min_ratio = min_ratio;
        self
    }

    /// Sets the maximum allowed split ratio in `[0.0, 1.0]`.
    #[inline]
    #[must_use]
    pub fn max_ratio(mut self, max_ratio: f32) -> Self {
        self.props.max_ratio = max_ratio;
        self
    }

    /// Sets the divider track size in terminal cells (defaults to `0`).
    #[inline]
    #[must_use]
    pub fn divider_size(mut self, size: u16) -> Self {
        self.props.divider_size = size;
        self
    }

    /// Sets inner [`Padding`] applied before splitting the two panes.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.props.padding = padding.into();
        self
    }

    /// Sets the [`Constraint`] applied to this `SplitPane` when nested inside a [`Row`](crate::layout::Row)
    /// or [`Column`](crate::layout::Column).
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Sets the first (left or top) pane child.
    #[inline]
    #[must_use]
    pub fn first(mut self, node: impl Into<UiNode>) -> Self {
        self.first = Some(node.into().with_positional_index(0));
        self
    }

    /// Sets the second (right or bottom) pane child.
    #[inline]
    #[must_use]
    pub fn second(mut self, node: impl Into<UiNode>) -> Self {
        self.second = Some(node.into().with_positional_index(1));
        self
    }

    /// Sets both panes in a single call.
    #[inline]
    #[must_use]
    pub fn panes(self, first: impl Into<UiNode>, second: impl Into<UiNode>) -> Self {
        self.first(first).second(second)
    }

    /// Assigns an explicit reconciliation [`Key`] to this `SplitPane`.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Consumes this builder and returns a stateful [`ComponentDescriptor`] with inline pane children.
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let children = match (self.first, self.second) {
            (Some(a), Some(b)) => vec![a, b],
            (Some(a), None) => vec![a],
            (None, Some(b)) => vec![Spacer::new().into_node().with_positional_index(0), b],
            (None, None) => Vec::new(),
        };

        let layout = LayoutKind::SplitPane(self.props.clone());
        let mut desc = ComponentDescriptor::of::<SplitPaneState>(self.props, self.key)
            .with_layout(layout)
            .with_inline_children(children);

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

impl From<SplitPane> for UiNode {
    #[inline]
    fn from(pane: SplitPane) -> Self {
        pane.into_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_rects_horizontal_with_and_without_divider() {
        let area = Rect::new(0, 0, 80, 24);
        let even =
            compute_split_rects(area, Direction::Horizontal, 0.5, 0.0, 1.0, 0, Padding::ZERO);
        assert_eq!(even.first, Rect::new(0, 0, 40, 24));
        assert_eq!(even.divider, None);
        assert_eq!(even.second, Rect::new(40, 0, 40, 24));

        let with_div = compute_split_rects(
            area,
            Direction::Horizontal,
            0.25,
            0.1,
            0.9,
            1,
            Padding::ZERO,
        );
        // Usable = 79, round(79 * 0.25) = round(19.75) = 20; divider at x = 20; second = 59
        assert_eq!(with_div.first, Rect::new(0, 0, 20, 24));
        assert_eq!(with_div.divider, Some(Rect::new(20, 0, 1, 24)));
        assert_eq!(with_div.second, Rect::new(21, 0, 59, 24));
    }

    #[test]
    fn split_rects_vertical_clamps_ratio_and_padding() {
        let area = Rect::new(2, 4, 40, 24);
        // Padding vertical(2) -> inner (2, 6, 40, 20)
        // Ratio 0.95 clamped to max_ratio 0.8 => first = 16, second = 4
        let rects = compute_split_rects(
            area,
            Direction::Vertical,
            0.95,
            0.2,
            0.8,
            0,
            Padding::vertical(2),
        );
        assert_eq!(rects.first, Rect::new(2, 6, 40, 16));
        assert_eq!(rects.second, Rect::new(2, 22, 40, 4));
    }
}
