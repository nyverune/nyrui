//! Two-dimensional size constraints for [`Container`](crate::layout::Container) layout resolution.

use ratatui::layout::{Constraint, Direction, Flex, Layout, Rect};

/// Size constraints applied to a [`Container`](crate::layout::Container) box.
///
/// Combines optional [`Constraint`] specifications on the horizontal (`width`) and vertical
/// (`height`) axes with explicit `min_*` / `max_*` cell clamps.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SizeConstraints {
    /// Preferred horizontal sizing constraint.
    pub width: Option<Constraint>,
    /// Preferred vertical sizing constraint.
    pub height: Option<Constraint>,
    /// Minimum width clamp in terminal columns.
    pub min_width: Option<u16>,
    /// Maximum width clamp in terminal columns.
    pub max_width: Option<u16>,
    /// Minimum height clamp in terminal rows.
    pub min_height: Option<u16>,
    /// Maximum height clamp in terminal rows.
    pub max_height: Option<u16>,
}

impl SizeConstraints {
    /// Creates unconstrained [`SizeConstraints`] that fill the available area.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
        }
    }

    /// Creates [`SizeConstraints`] with exact fixed `width` and `height` in terminal cells.
    #[inline]
    #[must_use]
    pub const fn fixed(width: u16, height: u16) -> Self {
        Self {
            width: Some(Constraint::Length(width)),
            height: Some(Constraint::Length(height)),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
        }
    }

    /// Sets the preferred horizontal [`Constraint`].
    #[inline]
    #[must_use]
    pub const fn width(mut self, constraint: Constraint) -> Self {
        self.width = Some(constraint);
        self
    }

    /// Sets the preferred vertical [`Constraint`].
    #[inline]
    #[must_use]
    pub const fn height(mut self, constraint: Constraint) -> Self {
        self.height = Some(constraint);
        self
    }

    /// Sets the minimum width clamp in columns.
    #[inline]
    #[must_use]
    pub const fn min_width(mut self, min: u16) -> Self {
        self.min_width = Some(min);
        self
    }

    /// Sets the maximum width clamp in columns.
    #[inline]
    #[must_use]
    pub const fn max_width(mut self, max: u16) -> Self {
        self.max_width = Some(max);
        self
    }

    /// Sets the minimum height clamp in rows.
    #[inline]
    #[must_use]
    pub const fn min_height(mut self, min: u16) -> Self {
        self.min_height = Some(min);
        self
    }

    /// Sets the maximum height clamp in rows.
    #[inline]
    #[must_use]
    pub const fn max_height(mut self, max: u16) -> Self {
        self.max_height = Some(max);
        self
    }

    /// Returns the axis-matching [`Constraint`] (`width` for horizontal, `height` for vertical).
    #[inline]
    #[must_use]
    pub const fn for_direction(self, direction: Direction) -> Option<Constraint> {
        match direction {
            Direction::Horizontal => self.width,
            Direction::Vertical => self.height,
        }
    }

    /// Resolves the target `(width, height)` within `available`, applying preferred
    /// constraints and `min_*`/`max_*` bounds clamped to `available`.
    #[must_use]
    pub fn resolve(self, available: Rect) -> (u16, u16) {
        let mut width = match self.width {
            Some(c) => resolve_single_axis(c, available, Direction::Horizontal),
            None => available.width,
        };
        if let Some(min_w) = self.min_width {
            width = width.max(min_w);
        }
        if let Some(max_w) = self.max_width {
            width = width.min(max_w);
        }
        width = width.min(available.width);

        let mut height = match self.height {
            Some(c) => resolve_single_axis(c, available, Direction::Vertical),
            None => available.height,
        };
        if let Some(min_h) = self.min_height {
            height = height.max(min_h);
        }
        if let Some(max_h) = self.max_height {
            height = height.min(max_h);
        }
        height = height.min(available.height);

        (width, height)
    }
}

/// Evaluates a single Ratatui [`Constraint`] along `direction` within `available`.
fn resolve_single_axis(constraint: Constraint, available: Rect, direction: Direction) -> u16 {
    let avail = match direction {
        Direction::Horizontal => available.width,
        Direction::Vertical => available.height,
    };

    match constraint {
        Constraint::Length(n) | Constraint::Max(n) => n.min(avail),
        Constraint::Min(_) | Constraint::Fill(_) => avail,
        Constraint::Percentage(_) | Constraint::Ratio(_, _) => {
            let rects = Layout::default()
                .direction(direction)
                .flex(Flex::Start)
                .constraints([constraint])
                .split(available);
            match direction {
                Direction::Horizontal => rects[0].width,
                Direction::Vertical => rects[0].height,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_constraints_resolve_variants() {
        let avail = Rect::new(0, 0, 80, 24);

        assert_eq!(SizeConstraints::new().resolve(avail), (80, 24));
        assert_eq!(SizeConstraints::fixed(30, 10).resolve(avail), (30, 10));
        assert_eq!(
            SizeConstraints::new()
                .width(Constraint::Percentage(50))
                .height(Constraint::Ratio(1, 4))
                .resolve(avail),
            (40, 6)
        );
        assert_eq!(
            SizeConstraints::new()
                .width(Constraint::Max(25))
                .height(Constraint::Min(5))
                .resolve(avail),
            (25, 24)
        );
    }

    #[test]
    fn size_constraints_min_max_clamping() {
        let avail = Rect::new(0, 0, 80, 24);

        let clamped = SizeConstraints::new()
            .width(Constraint::Percentage(10)) // 8 -> raised to min_width 20
            .min_width(20)
            .max_width(50)
            .height(Constraint::Fill(1)) // 24 -> capped by max_height 12
            .max_height(12);
        assert_eq!(clamped.resolve(avail), (20, 12));

        // Exceeding available space clamps to available
        let tight = Rect::new(0, 0, 10, 5);
        assert_eq!(clamped.resolve(tight), (10, 5));
    }
}
