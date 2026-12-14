//! Pre-resolved Ratatui component styles derived from a [`SemanticPalette`] (**RFC-0001 §11.1**).

use super::{ColorCapability, SemanticPalette};

use ratatui::style::{Modifier, Style};

/// Typed style presets for core UI elements and standard widgets (**RFC-0001 §11.1**).
///
/// Built automatically from a [`SemanticPalette`] via [`ComponentStyles::from_palette`],
/// while allowing applications to customize individual component styles without modifying
/// the underlying palette tokens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComponentStyles {
    /// Default body text style.
    pub text: Style,
    /// Prominent heading text style.
    pub heading: Style,
    /// Muted/secondary text style for captions and metadata.
    pub muted: Style,
    /// Primary application viewport background style.
    pub primary_bg: Style,
    /// Surface panel/container style.
    pub surface: Style,
    /// Elevated container style for popovers and floating panels.
    pub elevated: Style,
    /// Default border style for unfocused containers.
    pub border: Style,
    /// Highlighted border style for focused containers.
    pub border_focused: Style,
    /// Selection highlight style for active list items or rows.
    pub selection: Style,
    /// Primary call-to-action button style.
    pub button_primary: Style,
    /// Secondary button style.
    pub button_secondary: Style,
    /// Ghost/borderless button style.
    pub button_ghost: Style,
    /// Destructive/danger action button style.
    pub button_danger: Style,
    /// Disabled button style.
    pub button_disabled: Style,
    /// Focused button style.
    pub button_focused: Style,
    /// Default text input style.
    pub input: Style,
    /// Focused text input style.
    pub input_focused: Style,
    /// Placeholder text style inside an empty text input.
    pub input_placeholder: Style,
    /// Disabled text input style.
    pub input_disabled: Style,
    /// Invalid/error text input style.
    pub input_error: Style,
    /// Success status badge style.
    pub badge_success: Style,
    /// Warning status badge style.
    pub badge_warning: Style,
    /// Danger/error status badge style.
    pub badge_danger: Style,
    /// Informational status badge style.
    pub badge_info: Style,
    /// Table header row style.
    pub table_header: Style,
    /// Default table row style.
    pub table_row: Style,
    /// Alternating (striped) table row style.
    pub table_row_alt: Style,
    /// Selected table row style.
    pub table_row_selected: Style,
    /// Modal dialog container style.
    pub modal: Style,
    /// Modal dialog title bar style.
    pub modal_title: Style,
    /// Dimmed backdrop style behind active modals.
    pub modal_backdrop: Style,
}

impl Default for ComponentStyles {
    #[inline]
    fn default() -> Self {
        Self::dark()
    }
}

impl ComponentStyles {
    /// Derives a complete set of component [`Style`] presets from a [`SemanticPalette`].
    #[must_use]
    pub const fn from_palette(p: &SemanticPalette) -> Self {
        Self {
            text: Style::new().fg(p.fg_primary),
            heading: Style::new().fg(p.fg_primary).add_modifier(Modifier::BOLD),
            muted: Style::new().fg(p.fg_muted),
            primary_bg: Style::new().fg(p.fg_primary).bg(p.bg_primary),
            surface: Style::new().fg(p.fg_primary).bg(p.bg_surface),
            elevated: Style::new().fg(p.fg_primary).bg(p.bg_elevated),
            border: Style::new().fg(p.border),
            border_focused: Style::new()
                .fg(p.border_focused)
                .add_modifier(Modifier::BOLD),
            selection: Style::new()
                .fg(p.fg_primary)
                .bg(p.selection)
                .add_modifier(Modifier::BOLD),
            button_primary: Style::new()
                .fg(p.bg_primary)
                .bg(p.accent)
                .add_modifier(Modifier::BOLD),
            button_secondary: Style::new().fg(p.fg_primary).bg(p.bg_elevated),
            button_ghost: Style::new().fg(p.fg_primary),
            button_danger: Style::new()
                .fg(p.bg_primary)
                .bg(p.danger)
                .add_modifier(Modifier::BOLD),
            button_disabled: Style::new()
                .fg(p.fg_muted)
                .bg(p.bg_surface)
                .add_modifier(Modifier::DIM),
            button_focused: Style::new()
                .fg(p.bg_primary)
                .bg(p.accent)
                .add_modifier(Modifier::BOLD)
                .add_modifier(Modifier::UNDERLINED),
            input: Style::new().fg(p.fg_primary).bg(p.bg_surface),
            input_focused: Style::new().fg(p.fg_primary).bg(p.bg_elevated),
            input_placeholder: Style::new()
                .fg(p.fg_muted)
                .bg(p.bg_surface)
                .add_modifier(Modifier::ITALIC),
            input_disabled: Style::new()
                .fg(p.fg_muted)
                .bg(p.bg_primary)
                .add_modifier(Modifier::DIM),
            input_error: Style::new().fg(p.danger).bg(p.bg_surface),
            badge_success: Style::new()
                .fg(p.bg_primary)
                .bg(p.success)
                .add_modifier(Modifier::BOLD),
            badge_warning: Style::new()
                .fg(p.bg_primary)
                .bg(p.warning)
                .add_modifier(Modifier::BOLD),
            badge_danger: Style::new()
                .fg(p.bg_primary)
                .bg(p.danger)
                .add_modifier(Modifier::BOLD),
            badge_info: Style::new()
                .fg(p.bg_primary)
                .bg(p.info)
                .add_modifier(Modifier::BOLD),
            table_header: Style::new()
                .fg(p.fg_primary)
                .bg(p.bg_surface)
                .add_modifier(Modifier::BOLD),
            table_row: Style::new().fg(p.fg_primary).bg(p.bg_primary),
            table_row_alt: Style::new().fg(p.fg_primary).bg(p.bg_surface),
            table_row_selected: Style::new()
                .fg(p.fg_primary)
                .bg(p.selection)
                .add_modifier(Modifier::BOLD),
            modal: Style::new().fg(p.fg_primary).bg(p.bg_elevated),
            modal_title: Style::new()
                .fg(p.border_focused)
                .bg(p.bg_elevated)
                .add_modifier(Modifier::BOLD),
            modal_backdrop: Style::new()
                .fg(p.fg_muted)
                .bg(p.bg_primary)
                .add_modifier(Modifier::DIM),
        }
    }

    /// Returns component styles derived from [`SemanticPalette::dark`].
    #[inline]
    #[must_use]
    pub const fn dark() -> Self {
        let palette = SemanticPalette::dark();
        Self::from_palette(&palette)
    }

    /// Returns component styles derived from [`SemanticPalette::light`].
    #[inline]
    #[must_use]
    pub const fn light() -> Self {
        let palette = SemanticPalette::light();
        Self::from_palette(&palette)
    }

    /// Degrades every component [`Style`] in this struct to match the target [`ColorCapability`],
    /// preserving custom style overrides and text modifiers.
    #[must_use]
    pub const fn resolve(&self, capability: ColorCapability) -> Self {
        Self {
            text: capability.resolve_style(self.text),
            heading: capability.resolve_style(self.heading),
            muted: capability.resolve_style(self.muted),
            primary_bg: capability.resolve_style(self.primary_bg),
            surface: capability.resolve_style(self.surface),
            elevated: capability.resolve_style(self.elevated),
            border: capability.resolve_style(self.border),
            border_focused: capability.resolve_style(self.border_focused),
            selection: capability.resolve_style(self.selection),
            button_primary: capability.resolve_style(self.button_primary),
            button_secondary: capability.resolve_style(self.button_secondary),
            button_ghost: capability.resolve_style(self.button_ghost),
            button_danger: capability.resolve_style(self.button_danger),
            button_disabled: capability.resolve_style(self.button_disabled),
            button_focused: capability.resolve_style(self.button_focused),
            input: capability.resolve_style(self.input),
            input_focused: capability.resolve_style(self.input_focused),
            input_placeholder: capability.resolve_style(self.input_placeholder),
            input_disabled: capability.resolve_style(self.input_disabled),
            input_error: capability.resolve_style(self.input_error),
            badge_success: capability.resolve_style(self.badge_success),
            badge_warning: capability.resolve_style(self.badge_warning),
            badge_danger: capability.resolve_style(self.badge_danger),
            badge_info: capability.resolve_style(self.badge_info),
            table_header: capability.resolve_style(self.table_header),
            table_row: capability.resolve_style(self.table_row),
            table_row_alt: capability.resolve_style(self.table_row_alt),
            table_row_selected: capability.resolve_style(self.table_row_selected),
            modal: capability.resolve_style(self.modal),
            modal_title: capability.resolve_style(self.modal_title),
            modal_backdrop: capability.resolve_style(self.modal_backdrop),
        }
    }
}
