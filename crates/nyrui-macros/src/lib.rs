//! Procedural macros for the Nyrui declarative TUI framework (**RFC-0001 §5**).
//!
//! This crate emits code targeting `::nyrui_core` paths without depending on `nyrui-core`
//! at runtime (**RFC-0001 §12**).

mod props;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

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
