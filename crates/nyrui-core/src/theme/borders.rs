//! Semantic border glyph sets for Nyrui themes (**RFC-0001 §11.1**).

use ratatui::symbols::border;
use ratatui::widgets::BorderType;

/// ASCII-only border glyph set for terminals without Unicode box-drawing support.
pub const ASCII_BORDER: border::Set = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

/// Collection of border glyph sets used by a [`super::Theme`] for normal containers,
/// focused elements, and modal dialogs (**RFC-0001 §11.1**).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BorderSet {
    /// Default border glyph set for standard panels and containers.
    pub normal: border::Set,
    /// Border glyph set for focused interactive containers.
    pub focused: border::Set,
    /// Border glyph set for modal dialogs and elevated overlays.
    pub modal: border::Set,
}

impl Default for BorderSet {
    #[inline]
    fn default() -> Self {
        Self::rounded()
    }
}

impl BorderSet {
    /// Creates a [`BorderSet`] using identical glyphs for normal, focused, and modal borders.
    #[inline]
    #[must_use]
    pub const fn uniform(set: border::Set) -> Self {
        Self {
            normal: set,
            focused: set,
            modal: set,
        }
    }

    /// Returns the default rounded border preset (`╭─╮│╰─╯`).
    #[inline]
    #[must_use]
    pub const fn rounded() -> Self {
        Self {
            normal: border::ROUNDED,
            focused: border::ROUNDED,
            modal: border::ROUNDED,
        }
    }

    /// Returns the plain single-line border preset (`┌─┐│└─┘`) with thick focus and double modal borders.
    #[inline]
    #[must_use]
    pub const fn plain() -> Self {
        Self {
            normal: border::PLAIN,
            focused: border::THICK,
            modal: border::DOUBLE,
        }
    }

    /// Returns a double-line border preset (`╔═╗║╚═╝`).
    #[inline]
    #[must_use]
    pub const fn double() -> Self {
        Self::uniform(border::DOUBLE)
    }

    /// Returns a heavy/thick border preset (`┏━┓┃┗━┛`).
    #[inline]
    #[must_use]
    pub const fn thick() -> Self {
        Self::uniform(border::THICK)
    }

    /// Returns a pure ASCII border preset (`+-+|+-+`) for legacy or constrained terminals.
    #[inline]
    #[must_use]
    pub const fn ascii() -> Self {
        Self::uniform(ASCII_BORDER)
    }

    /// Overrides the normal container border glyph set.
    #[inline]
    #[must_use]
    pub const fn with_normal(mut self, set: border::Set) -> Self {
        self.normal = set;
        self
    }

    /// Overrides the focused container border glyph set.
    #[inline]
    #[must_use]
    pub const fn with_focused(mut self, set: border::Set) -> Self {
        self.focused = set;
        self
    }

    /// Overrides the modal overlay border glyph set.
    #[inline]
    #[must_use]
    pub const fn with_modal(mut self, set: border::Set) -> Self {
        self.modal = set;
        self
    }
}

impl From<border::Set> for BorderSet {
    #[inline]
    fn from(set: border::Set) -> Self {
        Self::uniform(set)
    }
}

impl From<BorderType> for BorderSet {
    #[inline]
    fn from(border_type: BorderType) -> Self {
        Self::uniform(BorderType::to_border_set(border_type))
    }
}
