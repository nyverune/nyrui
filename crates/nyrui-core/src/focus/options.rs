//! Declarative focus configuration attached to [`UiNode`](crate::node::UiNode) and
//! [`ComponentDescriptor`](crate::node::ComponentDescriptor) trees.

use crate::runtime::{InstanceNode, NodeFlags};

/// Declarative focus attributes applied to a mounted [`InstanceNode`] during mounting
/// and reconciliation (**RFC-0001 §9.1**).
///
/// Each field is optional so that descriptors which do not explicitly declare focus
/// attributes leave any programmatically configured flags or `tab_index` on the
/// mounted [`InstanceNode`] untouched across re-renders.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FocusOptions {
    /// Whether the node participates in keyboard focus ([`NodeFlags::FOCUSABLE`]).
    pub focusable: Option<bool>,
    /// Whether the node and its subtree are disabled ([`NodeFlags::DISABLED`]).
    pub disabled: Option<bool>,
    /// Whether the node acts as a focus group fallback boundary ([`NodeFlags::FOCUS_GROUP`]).
    pub focus_group: Option<bool>,
    /// Whether the node is actively editing text ([`NodeFlags::TEXT_INPUT`]).
    pub text_input: Option<bool>,
    /// Explicit Tab traversal priority (lower values visited first; default `0`).
    pub tab_index: Option<i16>,
}

impl FocusOptions {
    /// Creates an empty [`FocusOptions`] with no overrides.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            focusable: None,
            disabled: None,
            focus_group: None,
            text_input: None,
            tab_index: None,
        }
    }

    /// Returns `true` if no focus attributes have been explicitly set.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.focusable.is_none()
            && self.disabled.is_none()
            && self.focus_group.is_none()
            && self.text_input.is_none()
            && self.tab_index.is_none()
    }

    /// Sets whether the node is focusable ([`NodeFlags::FOCUSABLE`]).
    #[inline]
    #[must_use]
    pub const fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = Some(focusable);
        self
    }

    /// Sets whether the node is disabled ([`NodeFlags::DISABLED`]).
    #[inline]
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    /// Sets whether the node is a focus group ([`NodeFlags::FOCUS_GROUP`]).
    #[inline]
    #[must_use]
    pub const fn with_focus_group(mut self, focus_group: bool) -> Self {
        self.focus_group = Some(focus_group);
        self
    }

    /// Sets whether the node is actively editing text ([`NodeFlags::TEXT_INPUT`]).
    #[inline]
    #[must_use]
    pub const fn with_text_input(mut self, text_input: bool) -> Self {
        self.text_input = Some(text_input);
        self
    }

    /// Sets the explicit `tab_index` priority.
    #[inline]
    #[must_use]
    pub const fn with_tab_index(mut self, tab_index: i16) -> Self {
        self.tab_index = Some(tab_index);
        self
    }

    /// Applies any explicitly configured focus options onto `node`.
    #[inline]
    pub fn apply_to(&self, node: &mut InstanceNode) {
        if let Some(focusable) = self.focusable {
            node.flags.set(NodeFlags::FOCUSABLE, focusable);
        }
        if let Some(disabled) = self.disabled {
            node.flags.set(NodeFlags::DISABLED, disabled);
        }
        if let Some(focus_group) = self.focus_group {
            node.flags.set(NodeFlags::FOCUS_GROUP, focus_group);
        }
        if let Some(text_input) = self.text_input {
            node.flags.set(NodeFlags::TEXT_INPUT, text_input);
        }
        if let Some(tab_index) = self.tab_index {
            node.tab_index = tab_index;
        }
    }
}
