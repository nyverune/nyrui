//! Bordered, titled surface [`Panel`] widget for framing views, detail cards, bottom bars,
//! and modals with semantic [`Theme`] styling and automatic inner layout padding.

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Container, LayoutNode, Padding, Rect, Stack};
use nyrui_core::node::{Children, ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders};
use std::cell::RefCell;

/// Visual emphasis variant applied to a [`Panel`]'s border and title when explicit styles
/// are not overridden.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum PanelVariant {
    /// Standard subtle panel border (`theme.palette.selection`).
    #[default]
    Default,
    /// Focused / active accent border (`theme.palette.border_focused`).
    Focused,
    /// Destructive / error modal border (`theme.palette.danger`).
    Danger,
    /// Subtle structural border (`theme.palette.border`).
    Muted,
}

/// Properties configuring the decorative frame rendered by [`PanelComponent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelProps {
    /// Optional left-aligned top title.
    pub title: Option<SharedStr>,
    /// Optional right-aligned top title (e.g. version string or item count).
    pub title_right: Option<SharedStr>,
    /// Optional centered top title (useful for modal dialogs).
    pub title_centered: Option<SharedStr>,
    /// Which edges render border glyphs (defaults to [`Borders::ALL`]).
    pub borders: Borders,
    /// Whether border glyphs are drawn (defaults to `true`).
    pub bordered: bool,
    /// Visual emphasis variant for default border styling.
    pub variant: PanelVariant,
    /// Optional explicit border style overriding `variant`.
    pub border_style: Option<Style>,
    /// Optional explicit border symbol set overriding `theme.borders`.
    pub border_set: Option<border::Set>,
    /// Optional explicit title style overriding the theme default.
    pub title_style: Option<Style>,
    /// Optional explicit right-title style overriding the muted theme default.
    pub title_right_style: Option<Style>,
    /// Optional explicit background fill color (defaults to `theme.palette.bg_primary`).
    pub background: Option<Color>,
    /// Whether to fill the panel's area with its background color (defaults to `true`).
    pub fill_background: bool,
}

impl Default for PanelProps {
    fn default() -> Self {
        Self {
            title: None,
            title_right: None,
            title_centered: None,
            borders: Borders::ALL,
            bordered: true,
            variant: PanelVariant::Default,
            border_style: None,
            border_set: None,
            title_style: None,
            title_right_style: None,
            background: None,
            fill_background: true,
        }
    }
}

impl Props for PanelProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

/// Retained runtime leaf component that paints the [`Panel`]'s background fill, border, and titles.
#[derive(Debug)]
pub struct PanelComponent {
    theme: RefCell<Theme>,
}

impl Component for PanelComponent {
    type Props = PanelProps;
    type Message = ();

    fn create(_props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            theme: RefCell::new(Theme::default()),
        }
    }

    fn render(&self, _props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        *self.theme.borrow_mut() = ctx.theme();
        UiNode::empty()
    }

    fn draw(&self, props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }

        let theme = self.theme.borrow();
        let bg = props.background.unwrap_or(theme.palette.bg_primary);

        let mut block = Block::default();
        if props.fill_background {
            block = block.style(Style::default().bg(bg));
        }

        if props.bordered {
            let border_style = props.border_style.unwrap_or_else(|| {
                let fg = match props.variant {
                    PanelVariant::Default => theme.palette.selection,
                    PanelVariant::Focused => theme.palette.border_focused,
                    PanelVariant::Danger => theme.palette.danger,
                    PanelVariant::Muted => theme.palette.border,
                };
                Style::default().fg(fg)
            });

            let border_set = props.border_set.unwrap_or(match props.variant {
                PanelVariant::Focused => theme.borders.focused,
                PanelVariant::Danger => theme.borders.modal,
                PanelVariant::Default | PanelVariant::Muted => theme.borders.normal,
            });

            block = block
                .borders(props.borders)
                .border_set(border_set)
                .border_style(border_style);
        }

        let title_style = props.title_style.unwrap_or_else(|| {
            Style::default()
                .fg(theme.palette.fg_primary)
                .add_modifier(Modifier::BOLD)
        });
        let right_style = props.title_right_style.unwrap_or_else(|| {
            Style::default()
                .fg(theme.palette.fg_muted)
                .add_modifier(Modifier::BOLD)
        });

        if let Some(title) = &props.title {
            block = block.title_top(
                Line::from(format!(" {} ", title.as_str()))
                    .left_aligned()
                    .style(title_style),
            );
        }
        if let Some(centered) = &props.title_centered {
            block = block.title_top(
                Line::from(format!(" {} ", centered.as_str()))
                    .centered()
                    .style(title_style),
            );
        }
        if let Some(right) = &props.title_right {
            block = block.title_top(
                Line::from(format!(" {} ", right.as_str()))
                    .right_aligned()
                    .style(right_style),
            );
        }

        frame.render_widget(block, area);
    }
}

/// Declarative builder for a bordered, titled [`Panel`] container widget.
///
/// Lowers to a z-ordered [`Stack`] pairing [`PanelComponent`] (which draws the themed background,
/// border, and top titles) with a padded [`Container`] hosting the panel's child content inside
/// the border insets.
///
/// Works seamlessly with both typed builders and `ui!` macro syntax:
///
/// ```rust
/// use nyrui_core::layout::Padding;
/// use nyrui_core::node::TextNode;
/// use nyrui_widgets::Panel;
///
/// let panel = Panel::new()
///     .title("Nysh")
///     .title_right("v0.1.0")
///     .padding(Padding::symmetric(1, 2))
///     .child(TextNode::new("SSH Identities"))
///     .into_node();
/// assert!(!panel.is_empty());
/// ```
#[derive(Debug, Default)]
pub struct Panel {
    props: PanelProps,
    padding: Padding,
    children: Children,
    next_slot: u32,
    key: Option<Key>,
    constraint: Option<Constraint>,
}

impl Panel {
    /// Creates a new bordered [`Panel`] builder.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the left-aligned top title.
    #[must_use]
    pub fn title(mut self, title: impl Into<SharedStr>) -> Self {
        self.props.title = Some(title.into());
        self
    }

    /// Sets the right-aligned top title (e.g. version or item count).
    #[must_use]
    pub fn title_right(mut self, title: impl Into<SharedStr>) -> Self {
        self.props.title_right = Some(title.into());
        self
    }

    /// Sets a centered top title (commonly used for confirmation modals).
    #[must_use]
    pub fn title_centered(mut self, title: impl Into<SharedStr>) -> Self {
        self.props.title_centered = Some(title.into());
        self
    }

    /// Controls whether border glyphs are drawn (default `true`).
    #[inline]
    #[must_use]
    pub const fn bordered(mut self, bordered: bool) -> Self {
        self.props.bordered = bordered;
        self
    }

    /// Selects which edges render borders (default [`Borders::ALL`]).
    #[inline]
    #[must_use]
    pub const fn borders(mut self, borders: Borders) -> Self {
        self.props.borders = borders;
        self
    }

    /// Sets the semantic border emphasis variant.
    #[inline]
    #[must_use]
    pub const fn variant(mut self, variant: PanelVariant) -> Self {
        self.props.variant = variant;
        self
    }

    /// Shorthand for `.variant(PanelVariant::Focused)`.
    #[inline]
    #[must_use]
    pub const fn focused(mut self) -> Self {
        self.props.variant = PanelVariant::Focused;
        self
    }

    /// Shorthand for `.variant(PanelVariant::Danger)`.
    #[inline]
    #[must_use]
    pub const fn danger(mut self) -> Self {
        self.props.variant = PanelVariant::Danger;
        self
    }

    /// Overrides the border [`Style`] explicitly.
    #[inline]
    #[must_use]
    pub const fn border_style(mut self, style: Style) -> Self {
        self.props.border_style = Some(style);
        self
    }

    /// Overrides the border foreground [`Color`] explicitly.
    #[inline]
    #[must_use]
    pub fn border_color(mut self, color: Color) -> Self {
        self.props.border_style = Some(Style::default().fg(color));
        self
    }

    /// Overrides the border glyph [`border::Set`].
    #[inline]
    #[must_use]
    pub const fn border_set(mut self, set: border::Set) -> Self {
        self.props.border_set = Some(set);
        self
    }

    /// Overrides the left/centered title [`Style`].
    #[inline]
    #[must_use]
    pub const fn title_style(mut self, style: Style) -> Self {
        self.props.title_style = Some(style);
        self
    }

    /// Overrides the right title [`Style`].
    #[inline]
    #[must_use]
    pub const fn title_right_style(mut self, style: Style) -> Self {
        self.props.title_right_style = Some(style);
        self
    }

    /// Overrides the panel background fill [`Color`].
    #[inline]
    #[must_use]
    pub const fn background(mut self, color: Color) -> Self {
        self.props.background = Some(color);
        self.props.fill_background = true;
        self
    }

    /// Controls whether the panel fills its background (default `true`).
    #[inline]
    #[must_use]
    pub const fn fill_background(mut self, fill: bool) -> Self {
        self.props.fill_background = fill;
        self
    }

    /// Sets inner [`Padding`] inside the panel borders.
    #[inline]
    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    /// Appends a child [`UiNode`] rendered inside the panel.
    #[must_use]
    pub fn child(mut self, child: impl Into<UiNode>) -> Self {
        let slot = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        self.children.push(child.into().with_positional_index(slot));
        self
    }

    /// Appends multiple child nodes (also supports `ui! { Panel { ... } }`).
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

    /// Lowers this [`Panel`] into its underlying [`LayoutNode`].
    #[must_use]
    pub fn into_layout_node(self) -> LayoutNode {
        let (b_top, b_right, b_bottom, b_left) = if self.props.bordered {
            (
                u16::from(self.props.borders.contains(Borders::TOP)),
                u16::from(self.props.borders.contains(Borders::RIGHT)),
                u16::from(self.props.borders.contains(Borders::BOTTOM)),
                u16::from(self.props.borders.contains(Borders::LEFT)),
            )
        } else {
            (0, 0, 0, 0)
        };

        let total_padding = Padding::new(
            self.padding.top.saturating_add(b_top),
            self.padding.right.saturating_add(b_right),
            self.padding.bottom.saturating_add(b_bottom),
            self.padding.left.saturating_add(b_left),
        );

        let frame_desc =
            ComponentDescriptor::of::<PanelComponent>(self.props, NodeKey::positional(0, 0));
        let content = Container::new()
            .padding(total_padding)
            .children(self.children);

        let mut stack = Stack::new()
            .child(UiNode::Component(frame_desc))
            .child(content);
        if let Some(key) = self.key {
            stack = stack.with_key(key);
        }
        if let Some(constraint) = self.constraint {
            stack = stack.constraint(constraint);
        }
        stack.into_layout_node()
    }

    /// Builds a [`ComponentDescriptor`] suitable for mounting as a root or overlay.
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        self.into_layout_node().into_descriptor()
    }

    /// Converts this builder into a [`UiNode`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        self.into_layout_node().into_node()
    }
}

impl From<Panel> for UiNode {
    #[inline]
    fn from(panel: Panel) -> Self {
        panel.into_node()
    }
}
