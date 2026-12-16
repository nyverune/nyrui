//! Horizontal [`Divider`] separator widget rendered with semantic [`Theme`] styling.

use nyrui_core::component::{Component, ComponentContext, RenderContext};
use nyrui_core::id::{Key, NodeKey};
use nyrui_core::layout::{Constraint, Rect};
use nyrui_core::node::{ComponentDescriptor, UiNode};
use nyrui_core::props::{Props, SharedStr};
use nyrui_core::theme::Theme;

use ratatui::Frame;
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders};
use std::cell::RefCell;

/// Properties configuring a [`DividerComponent`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DividerProps {
    /// Optional centered label embedded in the horizontal rule.
    pub label: Option<SharedStr>,
    /// Optional explicit line style overriding `theme.palette.selection`.
    pub style: Option<Style>,
}

impl Props for DividerProps {
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

/// Retained runtime component implementing [`Divider`].
#[derive(Debug)]
pub struct DividerComponent {
    theme: RefCell<Theme>,
}

impl Component for DividerComponent {
    type Props = DividerProps;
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
        let line_style = props
            .style
            .unwrap_or_else(|| Style::default().fg(theme.palette.selection));

        let mut block = Block::default()
            .borders(Borders::TOP)
            .border_set(theme.borders.normal)
            .border_style(line_style);

        if let Some(label) = &props.label {
            block = block.title_top(
                Line::from(format!(" {} ", label.as_str()))
                    .centered()
                    .style(Style::default().fg(theme.palette.fg_muted)),
            );
        }

        frame.render_widget(block, area);
    }
}

/// Declarative builder for a themed 1-row horizontal [`Divider`] line.
#[derive(Clone, Debug, Default)]
pub struct Divider {
    props: DividerProps,
    key: Option<Key>,
    constraint: Option<Constraint>,
}

impl Divider {
    /// Creates a new [`Divider`] builder (defaults to `Constraint::Length(1)`).
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets an optional centered label on the divider line.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedStr>) -> Self {
        self.props.label = Some(label.into());
        self
    }

    /// Overrides the divider line [`Style`].
    #[inline]
    #[must_use]
    pub const fn style(mut self, style: Style) -> Self {
        self.props.style = Some(style);
        self
    }

    /// Overrides the divider line foreground [`Color`].
    #[inline]
    #[must_use]
    pub fn color(mut self, color: Color) -> Self {
        self.props.style = Some(Style::default().fg(color));
        self
    }

    /// Assigns an explicit reconciliation [`Key`].
    #[must_use]
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Overrides the layout [`Constraint`] (defaults to `Constraint::Length(1)`).
    #[inline]
    #[must_use]
    pub const fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Builds a [`ComponentDescriptor`].
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let node_key = self
            .key
            .map_or(NodeKey::positional(0, 0), NodeKey::Explicit);
        let mut desc = ComponentDescriptor::of::<DividerComponent>(self.props, node_key);
        desc.constraint = Some(self.constraint.unwrap_or(Constraint::Length(1)));
        desc
    }

    /// Converts this builder into a [`UiNode`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Component(self.into_descriptor())
    }
}

impl From<Divider> for UiNode {
    #[inline]
    fn from(divider: Divider) -> Self {
        divider.into_node()
    }
}
