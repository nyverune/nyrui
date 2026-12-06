//! Type-erased component description for unmounted visual trees.

use crate::component::Component;
use crate::component::context::ComponentContext;
use crate::focus::FocusOptions;
use crate::id::NodeKey;
use crate::layout::{LayoutKind, LayoutNode};
use crate::node::UiNode;
use crate::props::Props;
use crate::runtime::erased::{ComponentInstance, ErasedComponent};

use ratatui::layout::Constraint;
use std::any::{Any, TypeId, type_name};
use std::fmt;

/// Factory closure used to instantiate a component when mounting into the arena.
pub type ComponentFactory =
    Box<dyn FnOnce(Box<dyn Any>, &mut ComponentContext<()>) -> Box<dyn ErasedComponent>>;

/// A type-erased declarative description of a component awaiting mounting or reconciliation.
///
/// Contains the component's [`TypeId`], its user-assigned or positional [`NodeKey`],
/// its boxed [`Props`], an optional component factory closure, and optional layout metadata.
pub struct ComponentDescriptor {
    /// The unique [`TypeId`] of the component.
    pub type_id: TypeId,
    /// Human-readable type name for debugging and diagnostics.
    pub type_name: &'static str,
    /// Stable reconciliation key (explicit or positional).
    pub key: NodeKey,
    /// Boxed, type-erased component properties.
    pub props: Box<dyn Any>,
    /// Factory closure to instantiate the component if newly mounted.
    pub factory: Option<ComponentFactory>,
    /// Optional layout constraint applied when this node is a child of a `Row` or `Column`.
    pub constraint: Option<Constraint>,
    /// Optional built-in layout primitive specification (`Row`, `Column`, `Stack`, `Container`, `Spacer`).
    pub layout: Option<LayoutKind>,
    /// Inline declarative children for layout primitives (bypassing `Component::render`).
    pub inline_children: Option<Vec<UiNode>>,
    /// Declarative focus configuration applied on mount and reconciliation (**RFC-0001 §9.1**).
    pub focus: FocusOptions,
}

impl ComponentDescriptor {
    /// Creates a new [`ComponentDescriptor`] for a component type `C` and properties `P`.
    #[inline]
    #[must_use]
    pub fn new<C, P>(props: P, key: NodeKey) -> Self
    where
        C: 'static,
        P: Props,
    {
        Self {
            type_id: TypeId::of::<C>(),
            type_name: type_name::<C>(),
            key,
            props: Box::new(props),
            factory: None,
            constraint: None,
            layout: None,
            inline_children: None,
            focus: FocusOptions::new(),
        }
    }

    /// Creates a [`ComponentDescriptor`] with a factory for component type `C`.
    #[inline]
    #[must_use]
    pub fn of<C>(props: C::Props, key: NodeKey) -> Self
    where
        C: Component,
    {
        Self {
            type_id: TypeId::of::<C>(),
            type_name: type_name::<C>(),
            key,
            props: Box::new(props),
            factory: Some(Box::new(|boxed_props, ctx| {
                let p = boxed_props
                    .downcast::<C::Props>()
                    .expect("valid props type");
                let mut typed_ctx = ctx.rebind::<C>();
                let comp = C::create(&p, &mut typed_ctx);
                Box::new(ComponentInstance::new(comp, *p))
            })),
            constraint: None,
            layout: None,
            inline_children: None,
            focus: FocusOptions::new(),
        }
    }

    /// Creates a [`ComponentDescriptor`] backed by a declarative [`LayoutNode`].
    #[inline]
    #[must_use]
    pub fn from_layout(node: LayoutNode) -> Self {
        Self {
            type_id: node.kind.type_id(),
            type_name: node.kind.type_name(),
            key: node.key,
            props: Box::new(()),
            factory: None,
            constraint: node.constraint,
            layout: Some(node.kind),
            inline_children: Some(node.children.into_vec()),
            focus: node.focus,
        }
    }

    /// Attaches a factory closure to this descriptor.
    #[inline]
    #[must_use]
    pub fn with_factory(mut self, factory: ComponentFactory) -> Self {
        self.factory = Some(factory);
        self
    }

    /// Attaches a layout [`Constraint`] to this descriptor.
    #[inline]
    #[must_use]
    pub fn with_constraint(mut self, constraint: Constraint) -> Self {
        self.constraint = Some(constraint);
        self
    }

    /// Attaches a [`LayoutKind`] specification to this descriptor.
    #[inline]
    #[must_use]
    pub fn with_layout(mut self, layout: LayoutKind) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Attaches inline declarative children to this descriptor (used by layout primitives
    /// and stateful layout containers).
    #[inline]
    #[must_use]
    pub fn with_inline_children(mut self, children: Vec<UiNode>) -> Self {
        self.inline_children = Some(children);
        self
    }

    /// Marks whether this node can receive keyboard focus ([`NodeFlags::FOCUSABLE`](crate::runtime::NodeFlags::FOCUSABLE)).
    #[inline]
    #[must_use]
    pub const fn with_focusable(mut self, focusable: bool) -> Self {
        self.focus = self.focus.with_focusable(focusable);
        self
    }

    /// Marks whether this node (and its subtree) is disabled ([`NodeFlags::DISABLED`](crate::runtime::NodeFlags::DISABLED)).
    #[inline]
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.focus = self.focus.with_disabled(disabled);
        self
    }

    /// Marks whether this node acts as a focus group ([`NodeFlags::FOCUS_GROUP`](crate::runtime::NodeFlags::FOCUS_GROUP)).
    #[inline]
    #[must_use]
    pub const fn with_focus_group(mut self, focus_group: bool) -> Self {
        self.focus = self.focus.with_focus_group(focus_group);
        self
    }

    /// Marks whether this node is actively editing text ([`NodeFlags::TEXT_INPUT`](crate::runtime::NodeFlags::TEXT_INPUT)).
    #[inline]
    #[must_use]
    pub const fn with_text_input(mut self, text_input: bool) -> Self {
        self.focus = self.focus.with_text_input(text_input);
        self
    }

    /// Sets the explicit `tab_index` priority for keyboard Tab traversal (**RFC-0001 §9.1**).
    #[inline]
    #[must_use]
    pub const fn with_tab_index(mut self, tab_index: i16) -> Self {
        self.focus = self.focus.with_tab_index(tab_index);
        self
    }

    /// Applies a [`FocusOptions`] bundle directly to this descriptor.
    #[inline]
    #[must_use]
    pub const fn with_focus_options(mut self, focus: FocusOptions) -> Self {
        self.focus = focus;
        self
    }

    /// Downcasts a reference to the inner props if the requested type matches.
    #[inline]
    #[must_use]
    pub fn downcast_props<P: Props>(&self) -> Option<&P> {
        self.props.downcast_ref::<P>()
    }
}

impl fmt::Debug for ComponentDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComponentDescriptor")
            .field("type_name", &self.type_name)
            .field("type_id", &self.type_id)
            .field("key", &self.key)
            .field("constraint", &self.constraint)
            .field("layout", &self.layout)
            .field("focus", &self.focus)
            .field("has_factory", &self.factory.is_some())
            .field(
                "inline_children_len",
                &self.inline_children.as_ref().map(Vec::len),
            )
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dummy;

    #[derive(Debug, PartialEq, Eq)]
    struct DummyProps(u32);

    impl Props for DummyProps {}

    #[test]
    fn component_descriptor_creation_and_downcast() {
        let descriptor =
            ComponentDescriptor::new::<Dummy, _>(DummyProps(42), NodeKey::positional(0, 0));

        assert_eq!(descriptor.type_id, TypeId::of::<Dummy>());
        assert!(descriptor.downcast_props::<DummyProps>().is_some());
        assert_eq!(
            descriptor
                .downcast_props::<DummyProps>()
                .expect("downcast props must succeed")
                .0,
            42
        );
        assert!(descriptor.downcast_props::<()>().is_none());
    }
}
