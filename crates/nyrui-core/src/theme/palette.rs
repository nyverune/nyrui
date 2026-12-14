//! Semantic color token palette for Nyrui themes (**RFC-0001 §11.1**).

use super::ColorCapability;

use ratatui::style::{Color, Style};

/// Semantic color palette defining the 13 core design tokens from **RFC-0001 §11.1**.
///
/// Components reference semantic roles (such as [`Self::fg_primary`], [`Self::accent`],
/// or [`Self::danger`]) rather than hardcoded RGB/ANSI colors, enabling consistent styling
/// and instantaneous live theme switching across the entire UI tree.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SemanticPalette {
    /// Primary application background color.
    pub bg_primary: Color,
    /// Surface background color for cards, sidebars, and panels.
    pub bg_surface: Color,
    /// Elevated background color for popovers, dropdowns, and modal dialogs.
    pub bg_elevated: Color,
    /// Primary foreground text color.
    pub fg_primary: Color,
    /// Muted foreground color for captions, hints, placeholders, and metadata.
    pub fg_muted: Color,
    /// Primary interactive and brand accent color.
    pub accent: Color,
    /// Background highlight color for selected items, rows, and active choices.
    pub selection: Color,
    /// Default border color for unfocused containers and dividers.
    pub border: Color,
    /// Highlighted border color for focused interactive elements.
    pub border_focused: Color,
    /// Semantic status color for success, healthy states, and confirmations.
    pub success: Color,
    /// Semantic status color for warnings and non-fatal attention states.
    pub warning: Color,
    /// Semantic status color for errors, failures, and destructive actions.
    pub danger: Color,
    /// Semantic status color for informational callouts and neutral badges.
    pub info: Color,
}

impl Default for SemanticPalette {
    #[inline]
    fn default() -> Self {
        Self::dark()
    }
}

impl SemanticPalette {
    /// Returns the built-in Nyverune dark semantic palette preset.
    ///
    /// Uses the official Nyverune brand TrueColor tokens (`#100D16` obsidian canvas,
    /// `#F6F0FC` ethereal white text, `#A855F7` neon violet focus, `#C084FC` luminous
    /// lilac accent, `#4C3268` selection, and semantic status tokens).
    #[inline]
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            bg_primary: Color::Rgb(16, 13, 22),       // #100D16 (background)
            bg_surface: Color::Rgb(24, 18, 36),       // #181224 (surface)
            bg_elevated: Color::Rgb(33, 24, 43),      // #21182B (surface_muted)
            fg_primary: Color::Rgb(246, 240, 252),    // #F6F0FC (foreground)
            fg_muted: Color::Rgb(139, 130, 151),      // #8B8297 (muted)
            accent: Color::Rgb(192, 132, 252),        // #C084FC (accent)
            selection: Color::Rgb(76, 50, 104),       // #4C3268 (selection)
            border: Color::Rgb(46, 34, 66),           // #2E2242 (border)
            border_focused: Color::Rgb(168, 85, 247), // #A855F7 (primary / focus)
            success: Color::Rgb(117, 214, 163),       // #75D6A3 (success)
            warning: Color::Rgb(255, 195, 107),       // #FFC36B (warning)
            danger: Color::Rgb(255, 92, 114),         // #FF5C72 (error)
            info: Color::Rgb(114, 183, 255),          // #72B7FF (info)
        }
    }

    /// Returns the built-in Nyverune light semantic palette preset.
    ///
    /// Companion high-contrast light palette built from the same Nyverune ethereal-white
    /// (`#F6F0FC`), obsidian (`#181224`), and violet hue family.
    #[inline]
    #[must_use]
    pub const fn light() -> Self {
        Self {
            bg_primary: Color::Rgb(246, 240, 252), // #F6F0FC (ethereal white canvas)
            bg_surface: Color::Rgb(237, 229, 247), // #EDE5F7 (soft lavender surface)
            bg_elevated: Color::Rgb(255, 255, 255), // #FFFFFF (elevated layer)
            fg_primary: Color::Rgb(24, 18, 36),    // #181224 (obsidian foreground)
            fg_muted: Color::Rgb(107, 95, 122),    // #6B5F7A (muted violet-gray)
            accent: Color::Rgb(126, 34, 206),      // #7E22CE (deep violet accent)
            selection: Color::Rgb(222, 207, 242),  // #DECFF2 (soft violet selection)
            border: Color::Rgb(211, 196, 232),     // #D3C4E8 (subtle lavender border)
            border_focused: Color::Rgb(147, 51, 234), // #9333EA (vibrant focus violet)
            success: Color::Rgb(21, 128, 61),      // #15803D (accessible emerald)
            warning: Color::Rgb(180, 83, 9),       // #B45309 (accessible amber)
            danger: Color::Rgb(225, 29, 72),       // #E11D48 (accessible rose-red)
            info: Color::Rgb(2, 132, 199),         // #0284C7 (accessible sky-blue)
        }
    }

    /// Returns the official Nyverune dark palette calibrated for 256-color ANSI terminals.
    #[inline]
    #[must_use]
    pub const fn dark_ansi256() -> Self {
        Self::dark().resolve(ColorCapability::Ansi256)
    }

    /// Returns the official Nyverune dark palette calibrated for 16-color ANSI terminals.
    #[inline]
    #[must_use]
    pub const fn dark_ansi16() -> Self {
        Self::dark().resolve(ColorCapability::Ansi16)
    }

    /// Returns the Nyverune light palette degraded for 256-color ANSI terminals.
    #[inline]
    #[must_use]
    pub const fn light_ansi256() -> Self {
        Self::light().resolve(ColorCapability::Ansi256)
    }

    /// Returns the Nyverune light palette degraded for 16-color ANSI terminals.
    #[inline]
    #[must_use]
    pub const fn light_ansi16() -> Self {
        Self::light().resolve(ColorCapability::Ansi16)
    }

    /// Degrades all 13 semantic palette tokens to match the target [`ColorCapability`].
    #[must_use]
    pub const fn resolve(&self, capability: ColorCapability) -> Self {
        Self {
            bg_primary: capability.resolve_color(self.bg_primary),
            bg_surface: capability.resolve_color(self.bg_surface),
            bg_elevated: capability.resolve_color(self.bg_elevated),
            fg_primary: capability.resolve_color(self.fg_primary),
            fg_muted: capability.resolve_color(self.fg_muted),
            accent: capability.resolve_color(self.accent),
            selection: capability.resolve_color(self.selection),
            border: capability.resolve_color(self.border),
            border_focused: capability.resolve_color(self.border_focused),
            success: capability.resolve_color(self.success),
            warning: capability.resolve_color(self.warning),
            danger: capability.resolve_color(self.danger),
            info: capability.resolve_color(self.info),
        }
    }

    /// Returns a base [`Style`] with [`Self::fg_primary`] foreground.
    #[inline]
    #[must_use]
    pub const fn text_style(&self) -> Style {
        Style::new().fg(self.fg_primary)
    }

    /// Returns a muted [`Style`] with [`Self::fg_muted`] foreground.
    #[inline]
    #[must_use]
    pub const fn muted_style(&self) -> Style {
        Style::new().fg(self.fg_muted)
    }

    /// Returns a primary background [`Style`] with [`Self::fg_primary`] on [`Self::bg_primary`].
    #[inline]
    #[must_use]
    pub const fn primary_style(&self) -> Style {
        Style::new().fg(self.fg_primary).bg(self.bg_primary)
    }

    /// Returns a surface [`Style`] with [`Self::fg_primary`] on [`Self::bg_surface`].
    #[inline]
    #[must_use]
    pub const fn surface_style(&self) -> Style {
        Style::new().fg(self.fg_primary).bg(self.bg_surface)
    }

    /// Returns an elevated [`Style`] with [`Self::fg_primary`] on [`Self::bg_elevated`].
    #[inline]
    #[must_use]
    pub const fn elevated_style(&self) -> Style {
        Style::new().fg(self.fg_primary).bg(self.bg_elevated)
    }

    /// Returns an accent [`Style`] with [`Self::accent`] foreground.
    #[inline]
    #[must_use]
    pub const fn accent_style(&self) -> Style {
        Style::new().fg(self.accent)
    }

    /// Returns a selection highlight [`Style`] with [`Self::fg_primary`] on [`Self::selection`].
    #[inline]
    #[must_use]
    pub const fn selection_style(&self) -> Style {
        Style::new().fg(self.fg_primary).bg(self.selection)
    }

    /// Returns a default border [`Style`] with [`Self::border`] foreground.
    #[inline]
    #[must_use]
    pub const fn border_style(&self) -> Style {
        Style::new().fg(self.border)
    }

    /// Returns a focused border [`Style`] with [`Self::border_focused`] foreground.
    #[inline]
    #[must_use]
    pub const fn border_focused_style(&self) -> Style {
        Style::new().fg(self.border_focused)
    }

    /// Returns a success [`Style`] with [`Self::success`] foreground.
    #[inline]
    #[must_use]
    pub const fn success_style(&self) -> Style {
        Style::new().fg(self.success)
    }

    /// Returns a warning [`Style`] with [`Self::warning`] foreground.
    #[inline]
    #[must_use]
    pub const fn warning_style(&self) -> Style {
        Style::new().fg(self.warning)
    }

    /// Returns a danger [`Style`] with [`Self::danger`] foreground.
    #[inline]
    #[must_use]
    pub const fn danger_style(&self) -> Style {
        Style::new().fg(self.danger)
    }

    /// Returns an info [`Style`] with [`Self::info`] foreground.
    #[inline]
    #[must_use]
    pub const fn info_style(&self) -> Style {
        Style::new().fg(self.info)
    }
}
