//! Procedural macros for the Nyrui declarative TUI framework (**RFC-0001 §5**).
//!
//! This crate emits code targeting `::nyrui_core` paths without depending on `nyrui-core`
//! at runtime (**RFC-0001 §12**).

mod component;
mod props;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemFn, parse_macro_input};

/// Derives `nyrui_core::props::Props` and generates a compile-time typestate builder
/// (`<StructName>Builder`) as specified in **RFC-0001 §5.2**.
///
/// # Supported Field Attributes
///
/// - *(none)* — Required property enforced at compile time; omitting it prevents calling `.build()`.
/// - `#[prop(default)]` — Optional property initialized via `Default::default()` when omitted.
/// - `#[prop(default = expr)]` — Optional property initialized lazily via `expr` when omitted.
/// - `#[prop(optional)]` — Optional property; for `Option<T>` fields, the primary setter accepts
///   `impl Into<T>` and wraps in `Some(...)`, while a companion `<field>_opt(Option<impl Into<T>>)`
///   setter accepts optional values directly.
///
/// All generated setters accept `impl Into<T>` for ergonomic construction (for example, passing
/// `&'static str` or `String` directly into `SharedStr`).
///
/// # Example
///
/// ```rust
/// use nyrui_core::callback::Callback;
/// use nyrui_core::props::{Props, SharedStr};
/// use nyrui_macros::Props;
///
/// #[derive(Copy, Clone, Debug, Eq, PartialEq)]
/// enum ButtonVariant {
///     Primary,
///     Danger,
/// }
///
/// #[derive(Props, Clone, Debug, PartialEq)]
/// struct ButtonProps {
///     pub label: SharedStr,
///     #[prop(default = false)]
///     pub disabled: bool,
///     #[prop(default = ButtonVariant::Primary)]
///     pub variant: ButtonVariant,
///     #[prop(optional)]
///     pub on_press: Option<Callback<()>>,
/// }
///
/// let props = ButtonProps::builder()
///     .label("Deploy")
///     .build();
///
/// assert_eq!(props.label.as_str(), "Deploy");
/// assert!(!props.disabled);
/// assert_eq!(props.variant, ButtonVariant::Primary);
/// assert!(props.on_press.is_none());
/// assert!(props.props_eq(&props));
/// ```
///
/// # Compile-Time Enforcement
///
/// Omitting a required field fails to compile:
///
/// ```rust,compile_fail
/// use nyrui_core::props::SharedStr;
/// use nyrui_macros::Props;
///
/// #[derive(Props)]
/// struct RequiredProps {
///     pub label: SharedStr,
///     #[prop(default)]
///     pub count: u32,
/// }
///
/// // Error: `label` was not provided so `build()` is unavailable on the builder typestate.
/// let _ = RequiredProps::builder().count(1u32).build();
/// ```
///
/// Unknown `#[prop(...)]` options produce a compile-time error:
///
/// ```rust,compile_fail
/// use nyrui_macros::Props;
///
/// #[derive(Props)]
/// struct InvalidAttrProps {
///     #[prop(bogus)]
///     pub value: u32,
/// }
/// ```
#[proc_macro_derive(Props, attributes(prop))]
pub fn derive_props(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match props::expand_derive_props(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Transforms a stateless functional component into a zero-sized component struct, a generated
/// `<Name>Props` struct with typestate builder, and a `nyrui_core::component::Component`
/// implementation with `type Message = ()` (**RFC-0001 §6.1**).
///
/// Function parameters become public fields on `<Name>Props` and support all `#[prop(...)]`
/// attributes (`#[prop(default)]`, `#[prop(default = expr)]`, `#[prop(optional)]`). An optional
/// `ctx: &RenderContext<Self>` parameter may also be included to read reactive signals or scoped
/// contexts during rendering.
///
/// # Example
///
/// ```rust
/// use nyrui_core::node::UiNode;
/// use nyrui_core::props::SharedStr;
/// use nyrui_core::runtime::Runtime;
/// use nyrui_macros::component;
///
/// #[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
/// pub enum BadgeKind {
///     #[default]
///     Info,
///     Success,
/// }
///
/// #[component]
/// pub fn Badge(label: SharedStr, #[prop(default)] kind: BadgeKind) -> UiNode {
///     UiNode::text(format!("[{kind:?}] {label}"))
/// }
///
/// let mut runtime = Runtime::new();
/// let root = runtime.mount_root(Badge::builder().label("Ready").into_descriptor());
/// assert!(runtime.arena.contains(root));
/// ```
///
/// # Compile-Time Enforcement
///
/// Omitting a required prop parameter fails to compile:
///
/// ```rust,compile_fail
/// use nyrui_core::node::UiNode;
/// use nyrui_core::props::SharedStr;
/// use nyrui_macros::component;
///
/// #[component]
/// pub fn Greeting(name: SharedStr) -> UiNode {
///     UiNode::text(name)
/// }
///
/// let _ = Greeting::builder().into_node();
/// ```
///
/// Async functions are rejected:
///
/// ```rust,compile_fail
/// use nyrui_core::node::UiNode;
/// use nyrui_macros::component;
///
/// #[component]
/// pub async fn BadComponent() -> UiNode {
///     UiNode::empty()
/// }
/// ```
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemFn);
    match component::expand_component(attr.into(), item) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
