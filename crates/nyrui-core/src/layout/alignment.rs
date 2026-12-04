//! Two-dimensional alignment primitives for positioning bounded boxes inside containers.

use ratatui::layout::Rect;

/// Horizontal alignment of a box within its available horizontal span.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HorizontalAlignment {
    /// Align to the left edge.
    #[default]
    Start,
    /// Center horizontally (floor division on odd remainders).
    Center,
    /// Align to the right edge.
    End,
}

/// Vertical alignment of a box within its available vertical span.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VerticalAlignment {
    /// Align to the top edge.
    #[default]
    Start,
    /// Center vertically (floor division on odd remainders).
    Center,
    /// Align to the bottom edge.
    End,
}

/// Two-dimensional alignment combining [`HorizontalAlignment`] and [`VerticalAlignment`].
///
/// Used by [`Container`](crate::layout::Container) to position a constrained inner area
/// within the outer area allocated by its parent.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Alignment {
    /// Horizontal placement within the available width.
    pub horizontal: HorizontalAlignment,
    /// Vertical placement within the available height.
    pub vertical: VerticalAlignment,
}

impl Alignment {
    /// Top-left alignment (default).
    pub const TOP_LEFT: Self = Self::new(HorizontalAlignment::Start, VerticalAlignment::Start);
    /// Top-center alignment.
    pub const TOP_CENTER: Self = Self::new(HorizontalAlignment::Center, VerticalAlignment::Start);
    /// Top-right alignment.
    pub const TOP_RIGHT: Self = Self::new(HorizontalAlignment::End, VerticalAlignment::Start);

    /// Middle-left alignment.
    pub const CENTER_LEFT: Self = Self::new(HorizontalAlignment::Start, VerticalAlignment::Center);
    /// Centered on both axes.
    pub const CENTER: Self = Self::new(HorizontalAlignment::Center, VerticalAlignment::Center);
    /// Middle-right alignment.
    pub const CENTER_RIGHT: Self = Self::new(HorizontalAlignment::End, VerticalAlignment::Center);

    /// Bottom-left alignment.
    pub const BOTTOM_LEFT: Self = Self::new(HorizontalAlignment::Start, VerticalAlignment::End);
    /// Bottom-center alignment.
    pub const BOTTOM_CENTER: Self = Self::new(HorizontalAlignment::Center, VerticalAlignment::End);
    /// Bottom-right alignment.
    pub const BOTTOM_RIGHT: Self = Self::new(HorizontalAlignment::End, VerticalAlignment::End);

    /// Creates an [`Alignment`] from horizontal and vertical components.
    #[inline]
    #[must_use]
    pub const fn new(horizontal: HorizontalAlignment, vertical: VerticalAlignment) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }

    /// Positions a box of size `(inner_width, inner_height)` inside `outer` according to
    /// this alignment.
    ///
    /// Dimensions larger than `outer` are clamped to `outer.width` and `outer.height`.
    #[inline]
    #[must_use]
    pub const fn align_rect(self, outer: Rect, inner_width: u16, inner_height: u16) -> Rect {
        let width = if inner_width < outer.width {
            inner_width
        } else {
            outer.width
        };
        let height = if inner_height < outer.height {
            inner_height
        } else {
            outer.height
        };

        let dx = match self.horizontal {
            HorizontalAlignment::Start => 0,
            HorizontalAlignment::Center => (outer.width - width) / 2,
            HorizontalAlignment::End => outer.width - width,
        };

        let dy = match self.vertical {
            VerticalAlignment::Start => 0,
            VerticalAlignment::Center => (outer.height - height) / 2,
            VerticalAlignment::End => outer.height - height,
        };

        Rect {
            x: outer.x.saturating_add(dx),
            y: outer.y.saturating_add(dy),
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alignment_all_nine_positions() {
        let outer = Rect::new(10, 20, 80, 24);

        assert_eq!(
            Alignment::TOP_LEFT.align_rect(outer, 20, 4),
            Rect::new(10, 20, 20, 4)
        );
        assert_eq!(
            Alignment::TOP_CENTER.align_rect(outer, 20, 4),
            Rect::new(40, 20, 20, 4)
        );
        assert_eq!(
            Alignment::TOP_RIGHT.align_rect(outer, 20, 4),
            Rect::new(70, 20, 20, 4)
        );
        assert_eq!(
            Alignment::CENTER_LEFT.align_rect(outer, 20, 4),
            Rect::new(10, 30, 20, 4)
        );
        assert_eq!(
            Alignment::CENTER.align_rect(outer, 20, 4),
            Rect::new(40, 30, 20, 4)
        );
        assert_eq!(
            Alignment::CENTER_RIGHT.align_rect(outer, 20, 4),
            Rect::new(70, 30, 20, 4)
        );
        assert_eq!(
            Alignment::BOTTOM_LEFT.align_rect(outer, 20, 4),
            Rect::new(10, 40, 20, 4)
        );
        assert_eq!(
            Alignment::BOTTOM_CENTER.align_rect(outer, 20, 4),
            Rect::new(40, 40, 20, 4)
        );
        assert_eq!(
            Alignment::BOTTOM_RIGHT.align_rect(outer, 20, 4),
            Rect::new(70, 40, 20, 4)
        );
    }

    #[test]
    fn alignment_clamps_oversized_inner_dimensions() {
        let outer = Rect::new(2, 3, 10, 5);
        assert_eq!(Alignment::CENTER.align_rect(outer, 100, 50), outer);
    }
}
