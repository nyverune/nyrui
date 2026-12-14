//! Semantic theme and design token system (**RFC-0001 §11.1**).
//!
//! Styling in Nyrui is built around a typed [`Theme`] struct combining:
//! - [`SemanticPalette`]: The 13 core semantic color tokens (`bg_primary`, `bg_surface`,
//!   `bg_elevated`, `fg_primary`, `fg_muted`, `accent`, `selection`, `border`,
//!   `border_focused`, `success`, `warning`, `danger`, `info`).
//! - [`BorderSet`]: Border glyph sets for standard, focused, and modal containers.
//! - [`ComponentStyles`]: Pre-resolved [`Style`] presets for core UI elements and widgets.
//!
//! [`Runtime`](crate::runtime::Runtime) automatically allocates a root
//! [`Signal<Theme>`](crate::reactivity::Signal) and provides it in the root component
//! context. Reading the theme during [`Component::render`](crate::component::Component::render)
//! (via `theme_signal.get(ctx)`, `theme_signal.with(ctx, ...)`, `ctx.theme()`, or
//! `ctx.with_theme(...)`) subscribes the component so calling `theme_signal.set(cx, new_theme)`
//! automatically invalidates and re-renders subscribed components.

pub mod borders;
pub mod color;
pub mod loader;
pub mod palette;
pub mod styles;

pub use borders::{ASCII_BORDER, BorderSet};
pub use color::{ColorCapability, indexed_to_ansi16, rgb_to_ansi16, rgb_to_ansi256};
pub use loader::{ColorParseError, ThemeLoadError, format_color, parse_color};
pub use palette::SemanticPalette;
pub use ratatui::style::{Color, Modifier, Style};
pub use styles::ComponentStyles;

/// Complete semantic theme combining palette tokens, border sets, and component style presets
/// (**RFC-0001 §11.1**).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Theme {
    /// Core semantic color tokens.
    pub palette: SemanticPalette,
    /// Border glyph sets for normal, focused, and modal containers.
    pub borders: BorderSet,
    /// Pre-resolved Ratatui [`Style`] presets for core UI elements and widgets.
    pub components: ComponentStyles,
}

impl Default for Theme {
    #[inline]
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    /// Returns the built-in dark theme preset.
    #[inline]
    #[must_use]
    pub const fn dark() -> Self {
        Self::from_palette(SemanticPalette::dark())
    }

    /// Returns the built-in light theme preset.
    #[inline]
    #[must_use]
    pub const fn light() -> Self {
        Self::from_palette(SemanticPalette::light())
    }

    /// Returns the built-in dark theme degraded for the given [`ColorCapability`].
    #[inline]
    #[must_use]
    pub const fn dark_for(capability: ColorCapability) -> Self {
        Self::dark().resolve(capability)
    }

    /// Returns the built-in light theme degraded for the given [`ColorCapability`].
    #[inline]
    #[must_use]
    pub const fn light_for(capability: ColorCapability) -> Self {
        Self::light().resolve(capability)
    }

    /// Degrades all palette tokens and component styles to fit within `capability`,
    /// preserving border sets and custom style overrides (**RFC-0001 §11.1**).
    #[inline]
    #[must_use]
    pub const fn resolve(&self, capability: ColorCapability) -> Self {
        Self {
            palette: self.palette.resolve(capability),
            borders: self.borders,
            components: self.components.resolve(capability),
        }
    }

    /// Consuming builder variant of [`Theme::resolve`].
    #[inline]
    #[must_use]
    pub const fn for_capability(self, capability: ColorCapability) -> Self {
        self.resolve(capability)
    }

    /// Builds a [`Theme`] from a custom [`SemanticPalette`], using default rounded borders
    /// and deriving [`ComponentStyles`] automatically from `palette`.
    #[inline]
    #[must_use]
    pub const fn from_palette(palette: SemanticPalette) -> Self {
        let components = ComponentStyles::from_palette(&palette);
        Self {
            palette,
            borders: BorderSet::rounded(),
            components,
        }
    }

    /// Replaces the theme's [`BorderSet`], returning the updated theme.
    #[inline]
    #[must_use]
    pub const fn with_borders(mut self, borders: BorderSet) -> Self {
        self.borders = borders;
        self
    }

    /// Replaces the theme's [`ComponentStyles`], returning the updated theme.
    #[inline]
    #[must_use]
    pub const fn with_components(mut self, components: ComponentStyles) -> Self {
        self.components = components;
        self
    }

    /// Returns the default primary text [`Style`].
    #[inline]
    #[must_use]
    pub const fn text(&self) -> Style {
        self.components.text
    }

    /// Returns the prominent heading [`Style`].
    #[inline]
    #[must_use]
    pub const fn heading(&self) -> Style {
        self.components.heading
    }

    /// Returns the muted/secondary text [`Style`].
    #[inline]
    #[must_use]
    pub const fn muted(&self) -> Style {
        self.components.muted
    }

    /// Returns the primary background [`Style`].
    #[inline]
    #[must_use]
    pub const fn primary_bg(&self) -> Style {
        self.components.primary_bg
    }

    /// Returns the surface panel [`Style`].
    #[inline]
    #[must_use]
    pub const fn surface(&self) -> Style {
        self.components.surface
    }

    /// Returns the elevated layer [`Style`].
    #[inline]
    #[must_use]
    pub const fn elevated(&self) -> Style {
        self.components.elevated
    }

    /// Returns the accent foreground [`Style`].
    #[inline]
    #[must_use]
    pub const fn accent(&self) -> Style {
        self.palette.accent_style()
    }

    /// Returns the selection highlight [`Style`].
    #[inline]
    #[must_use]
    pub const fn selection(&self) -> Style {
        self.components.selection
    }

    /// Returns the unfocused border [`Style`].
    #[inline]
    #[must_use]
    pub const fn border(&self) -> Style {
        self.components.border
    }

    /// Returns the focused border [`Style`].
    #[inline]
    #[must_use]
    pub const fn border_focused(&self) -> Style {
        self.components.border_focused
    }

    /// Returns the success semantic [`Style`].
    #[inline]
    #[must_use]
    pub const fn success(&self) -> Style {
        self.palette.success_style()
    }

    /// Returns the warning semantic [`Style`].
    #[inline]
    #[must_use]
    pub const fn warning(&self) -> Style {
        self.palette.warning_style()
    }

    /// Returns the danger semantic [`Style`].
    #[inline]
    #[must_use]
    pub const fn danger(&self) -> Style {
        self.palette.danger_style()
    }

    /// Returns the informational semantic [`Style`].
    #[inline]
    #[must_use]
    pub const fn info(&self) -> Style {
        self.palette.info_style()
    }
}
