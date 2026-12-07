//! Declarative text node wrapper and primitive component.

use crate::component::{Component, ComponentContext, RenderContext, ShouldRender};
use crate::focus::FocusOptions;
use crate::id::{Key, NodeKey};
use crate::node::UiNode;
use crate::node::component::ComponentDescriptor;
use crate::props::{Props, SharedStr};

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::Style;
use ratatui::text::Text;

/// A declarative text node holding a [`SharedStr`], optional [`Style`], a [`NodeKey`],
/// and an optional [`Constraint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextNode {
    /// Text content to be rendered.
    pub content: SharedStr,
    /// Visual style applied when rendering the text into a Ratatui frame.
    pub style: Style,
    /// Stable reconciliation key.
    pub key: NodeKey,
    /// Optional layout constraint applied when inside a `Row` or `Column`.
    pub constraint: Option<Constraint>,
    /// Declarative focus configuration applied on mount and reconciliation (**RFC-0001 §9.1**).
    pub focus: FocusOptions,
}

impl TextNode {
    /// Creates a new [`TextNode`] with default style and positional identity.
    #[inline]
    #[must_use]
    pub fn new(content: impl Into<SharedStr>) -> Self {
        Self {
            content: content.into(),
            style: Style::default(),
            key: NodeKey::positional(0, 0),
            constraint: None,
            focus: FocusOptions::new(),
        }
    }

    /// Applies a Ratatui [`Style`] to this text node.
    #[inline]
    #[must_use]
    pub fn style(mut self, style: impl Into<Style>) -> Self {
        self.style = style.into();
        self
    }

    /// Attaches a layout [`Constraint`] to this text node.
    #[inline]
    #[must_use]
    pub fn constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Attaches a layout [`Constraint`] to this text node.
    #[inline]
    #[must_use]
    pub fn with_constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Assigns an explicit reconciliation [`Key`] to this text node.
    #[inline]
    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = NodeKey::explicit(key);
        self
    }

    /// Converts this text node directly into a [`UiNode::Text`].
    #[inline]
    #[must_use]
    pub fn into_node(self) -> UiNode {
        UiNode::Text(self)
    }

    /// Converts this text node into a [`ComponentDescriptor`] backed by [`TextComponent`].
    #[inline]
    #[must_use]
    pub fn into_descriptor(self) -> ComponentDescriptor {
        let mut desc = ComponentDescriptor::of::<TextComponent>(
            TextProps {
                content: self.content,
                style: self.style,
            },
            self.key,
        );
        desc.constraint = self.constraint;
        desc.focus = self.focus;
        desc
    }
}

/// Properties consumed by [`TextComponent`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextProps {
    /// Text content to render.
    pub content: SharedStr,
    /// Visual style applied to the rendered text.
    pub style: Style,
}

impl Props for TextProps {
    #[inline]
    fn props_eq(&self, other: &Self) -> bool {
        self == other
    }
}

/// Built-in leaf component rendering text into a [`ratatui::Frame`] during Phase 5.
#[derive(Debug)]
pub struct TextComponent {
    /// Cached text content.
    pub content: SharedStr,
    /// Cached text style.
    pub style: Style,
}

impl Component for TextComponent {
    type Props = TextProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            content: props.content.clone(),
            style: props.style,
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        if self.content != new_props.content || self.style != new_props.style {
            self.content = new_props.content.clone();
            self.style = new_props.style;
            ShouldRender::Yes
        } else {
            ShouldRender::No
        }
    }

    fn render(&self, _props: &Self::Props, _ctx: &RenderContext<Self>) -> UiNode {
        UiNode::Empty
    }

    fn draw(&self, _props: &Self::Props, frame: &mut Frame<'_>, area: Rect) {
        if area.is_empty() {
            return;
        }
        let text = Text::styled(self.content.as_str(), self.style);
        frame.render_widget(text, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn text_node_creation() {
        let node = TextNode::new("hello").style(Style::new().fg(Color::Cyan));
        assert_eq!(node.content, "hello");
        assert_eq!(node.style, Style::new().fg(Color::Cyan));
        assert_eq!(node.key, NodeKey::positional(0, 0));

        let descriptor = node.into_descriptor();
        assert_eq!(descriptor.type_name, std::any::type_name::<TextComponent>());
    }
}
