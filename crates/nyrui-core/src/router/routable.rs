//! Typed route enum contract (**RFC-0001 §11.4**).

use crate::node::UiNode;

/// Contract implemented by typed route enums for structured top-level view navigation
/// (**RFC-0001 §11.4**).
///
/// Unlike string-path routers, Nyrui routes are strongly typed Rust enums carrying
/// structured parameters directly in their variants.
///
/// # Example
///
/// ```rust
/// use nyrui_core::node::UiNode;
/// use nyrui_core::router::Routable;
///
/// #[derive(Clone, PartialEq, Eq)]
/// enum AppRoute {
///     IdentityList,
///     IdentityDetail { id: u64 },
///     Settings,
/// }
///
/// impl Routable for AppRoute {
///     fn render(&self) -> UiNode {
///         match self {
///             Self::IdentityList => UiNode::text("Identities"),
///             Self::IdentityDetail { id } => UiNode::text(format!("Identity #{id}")),
///             Self::Settings => UiNode::text("Settings"),
///         }
///     }
///
///     fn keep_alive(&self) -> bool {
///         matches!(self, Self::IdentityList)
///     }
/// }
/// ```
pub trait Routable: Clone + PartialEq + Eq + 'static {
    /// Builds the declarative root [`UiNode`] representing this route's view.
    fn render(&self) -> UiNode;

    /// Returns `true` if this route's mounted component subtree should remain alive in the
    /// [`Arena`](crate::runtime::Arena) when navigating away (with rendering, focus, and
    /// event dispatch suspended via [`NodeFlags::SUSPENDED`](crate::runtime::NodeFlags::SUSPENDED))
    /// rather than being unmounted (**RFC-0001 §11.4**).
    ///
    /// Defaults to `false`.
    #[inline]
    fn keep_alive(&self) -> bool {
        false
    }

    /// Optional static view scope identifier (e.g. for contextual [`KeyScope::View`](crate::events::KeyScope::View)
    /// keybindings or diagnostics). Defaults to `None`.
    #[inline]
    fn view_name(&self) -> Option<&'static str> {
        None
    }
}
