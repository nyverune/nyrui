//! Inner spacing (padding) geometry utilities for layout containers.

use ratatui::layout::{Margin, Rect};

/// Inner padding around a layout container's content area in terminal cells.
///
/// Insets a [`Rect`] from each of its four edges using saturating arithmetic so
/// oversized padding gracefully collapses the inner area to zero width/height
/// without panicking or overflowing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Padding {
    /// Inset from the top edge in terminal rows.
    pub top: u16,
    /// Inset from the right edge in terminal columns.
    pub right: u16,
    /// Inset from the bottom edge in terminal rows.
    pub bottom: u16,
    /// Inset from the left edge in terminal columns.
    pub left: u16,
}

impl Padding {
    /// Zero padding on all sides.
    pub const ZERO: Self = Self {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };

    /// Creates a [`Padding`] with explicit edges in clockwise order: `top`, `right`, `bottom`, `left`.
    #[inline]
    #[must_use]
    pub const fn new(top: u16, right: u16, bottom: u16, left: u16) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Creates uniform padding on all four edges.
    #[inline]
    #[must_use]
    pub const fn uniform(value: u16) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    /// Alias for [`Padding::uniform`]: applies equal padding to all four edges.
    #[inline]
    #[must_use]
    pub const fn all(value: u16) -> Self {
        Self::uniform(value)
    }

    /// Creates horizontal padding on the `left` and `right` edges (`top = 0`, `bottom = 0`).
    #[inline]
    #[must_use]
    pub const fn horizontal(value: u16) -> Self {
        Self {
            top: 0,
            right: value,
            bottom: 0,
            left: value,
        }
    }

    /// Creates vertical padding on the `top` and `bottom` edges (`left = 0`, `right = 0`).
    #[inline]
    #[must_use]
    pub const fn vertical(value: u16) -> Self {
        Self {
            top: value,
            right: 0,
            bottom: value,
            left: 0,
        }
    }

    /// Creates symmetric padding with `vertical` (`top`/`bottom`) and `horizontal` (`left`/`right`) insets.
    #[inline]
    #[must_use]
    pub const fn symmetric(vertical: u16, horizontal: u16) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    /// Creates padding from explicit `(horizontal, vertical)` axis insets.
    #[inline]
    #[must_use]
    pub const fn axes(horizontal: u16, vertical: u16) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    /// Creates padding applied only to the top edge.
    #[inline]
    #[must_use]
    pub const fn top(value: u16) -> Self {
        Self {
            top: value,
            right: 0,
            bottom: 0,
            left: 0,
        }
    }

    /// Creates padding applied only to the right edge.
    #[inline]
    #[must_use]
    pub const fn right(value: u16) -> Self {
        Self {
            top: 0,
            right: value,
            bottom: 0,
            left: 0,
        }
    }

    /// Creates padding applied only to the bottom edge.
    #[inline]
    #[must_use]
    pub const fn bottom(value: u16) -> Self {
        Self {
            top: 0,
            right: 0,
            bottom: value,
            left: 0,
        }
    }

    /// Creates padding applied only to the left edge.
    #[inline]
    #[must_use]
    pub const fn left(value: u16) -> Self {
        Self {
            top: 0,
            right: 0,
            bottom: 0,
            left: value,
        }
    }

    /// Returns the combined left and right inset (saturating on overflow).
    #[inline]
    #[must_use]
    pub const fn horizontal_total(self) -> u16 {
        self.left.saturating_add(self.right)
    }

    /// Returns the combined top and bottom inset (saturating on overflow).
    #[inline]
    #[must_use]
    pub const fn vertical_total(self) -> u16 {
        self.top.saturating_add(self.bottom)
    }

    /// Returns `true` if all four edges are zero.
    #[inline]
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.top == 0 && self.right == 0 && self.bottom == 0 && self.left == 0
    }

    /// Insets `area` by this padding using saturating arithmetic.
    ///
    /// If horizontal or vertical padding exceeds `area`'s dimensions, the resulting
    /// width or height saturates to `0` while keeping `(x, y)` clamped within `area`.
    #[inline]
    #[must_use]
    pub const fn apply(self, area: Rect) -> Rect {
        let horizontal = self.left.saturating_add(self.right);
        let vertical = self.top.saturating_add(self.bottom);
        let width = area.width.saturating_sub(horizontal);
        let height = area.height.saturating_sub(vertical);
        let dx = if self.left < area.width {
            self.left
        } else {
            area.width
        };
        let dy = if self.top < area.height {
            self.top
        } else {
            area.height
        };
        Rect {
            x: area.x.saturating_add(dx),
            y: area.y.saturating_add(dy),
            width,
            height,
        }
    }
}

impl From<u16> for Padding {
    #[inline]
    fn from(value: u16) -> Self {
        Self::uniform(value)
    }
}

impl From<Margin> for Padding {
    #[inline]
    fn from(margin: Margin) -> Self {
        Self::axes(margin.horizontal, margin.vertical)
    }
}

impl From<ratatui::widgets::Padding> for Padding {
    #[inline]
    fn from(p: ratatui::widgets::Padding) -> Self {
        Self {
            top: p.top,
            right: p.right,
            bottom: p.bottom,
            left: p.left,
        }
    }
}

impl From<Padding> for ratatui::widgets::Padding {
    #[inline]
    fn from(p: Padding) -> Self {
        Self::new(p.left, p.right, p.top, p.bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_constructors_and_apply() {
        let area = Rect::new(10, 5, 40, 20);

        assert_eq!(Padding::ZERO.apply(area), area);
        assert!(Padding::ZERO.is_zero());

        let uniform = Padding::uniform(2);
        assert_eq!(uniform.apply(area), Rect::new(12, 7, 36, 16));

        let horiz = Padding::horizontal(3);
        assert_eq!(horiz.apply(area), Rect::new(13, 5, 34, 20));

        let vert = Padding::vertical(4);
        assert_eq!(vert.apply(area), Rect::new(10, 9, 40, 12));

        let asym = Padding::new(1, 2, 3, 4);
        assert_eq!(asym.apply(area), Rect::new(14, 6, 34, 16));
    }

    #[test]
    fn padding_oversized_saturates_without_underflow() {
        let small = Rect::new(5, 5, 6, 4);
        let huge = Padding::new(10, 10, 10, 10);
        let inner = huge.apply(small);
        assert_eq!(inner, Rect::new(11, 9, 0, 0));
    }

    #[test]
    fn padding_ratatui_conversions() {
        let p = Padding::new(1, 2, 3, 4);
        let rp: ratatui::widgets::Padding = p.into();
        assert_eq!(Padding::from(rp), p);

        let margin = Margin::new(2, 3);
        assert_eq!(Padding::from(margin), Padding::axes(2, 3));
    }
}
