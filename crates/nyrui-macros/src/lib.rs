//! # Nyrui Macros
//!
//! Procedural macros for the Nyrui declarative TUI and dual-interface CLI framework
//! (**RFC-0001 §5** & **RFC-0002 §4.5**):
//!
//! - [`ui!`]: Span-preserving declarative UI tree macro with native `if`/`match`/`for`
//!   control flow, branch scopes, and named/scoped slots.
//! - [`macro@component`]: Stateless functional component generator with typestate props builders.
//! - [`derive@Props`]: Compile-time required/default/optional typestate builder and `Props` impl.
//! - [`macro@action`] & [`derive@Validate`]: Unified TUI + CLI `Action`, `CliAction`, and
//!   `Validate` declaration from an `async fn`.
//!
//! Emitted paths resolve automatically to `::nyrui_core` / `::nyrui_cli` / `::clap` for direct
//! crate consumers or to `::nyrui::*` when depending solely on the `nyrui` facade crate
//! (**RFC-0001 §12** & **RFC-0002 §7**).
//!
//! ## Example
//!
//! ```rust
//! use nyrui_core::layout::{Column, Row, Spacer};
//! use nyrui_core::node::{TextNode, UiNode};
//! use nyrui_core::props::SharedStr;
//! use nyrui_core::runtime::Runtime;
//! use nyrui_macros::{component, ui};
//!
//! #[component]
//! fn Header(title: SharedStr, #[prop(default = false)] active: bool) -> UiNode {
//!     ui! {
//!         Column {
//!             Row {
//!                 TextNode(title)
//!                 Spacer
//!                 if active {
//!                     TextNode("[ACTIVE]")
//!                 }
//!             }
//!         }
//!     }
//! }
//!
//! let mut runtime = Runtime::new();
//! let root = runtime.mount_root(
//!     Header::builder()
//!         .title("Nyrui")
//!         .active(true)
//!         .into_descriptor(),
//! );
//! assert!(runtime.arena.contains(root));
//! ```

mod action;
mod component;
mod crate_path;
mod props;
mod ui;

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

/// Constructs a `nyrui_core::node::UiNode` tree using declarative Rust-native syntax
/// (**RFC-0001 §3.2 and §5.1**).
///
/// `ui!` is zero-cost syntactic sugar that lowers directly into typed builder chains while
/// preserving exact `proc_macro2::Span` locations on every component path, property name,
/// expression, and key so Rust compiler diagnostics point straight to the offending token.
///
/// # Syntax
///
/// ```text
/// ComponentName(positional_expr..., prop1: expr1, key: key_expr) {
///     ChildComponent(...)
/// }
/// ```
///
/// - **Component Path:** Simple (`Column`), module-qualified (`nyrui_core::layout::Row`), or
///   generic (`DisplayItem::<u32>` / `DisplayItem<u32>`).
/// - **Optional Delimiters:** Parentheses and braces may be omitted when empty (`Spacer`,
///   `Divider()`, `Row { TextNode("a") }`).
/// - **Positional Arguments:** Leading unnamed expressions pass directly to `ComponentName::new(...)`.
/// - **Named Properties:** `name: expr` pairs lower to `.name(expr)` in declaration order.
/// - **Keys:** `key: expr` attaches an explicit reconciliation identity via `.with_key(expr)`.
/// - **Children & Slots:** Direct children inside `{ ... }` populate `.children(...)` (default
///   slot). Named slots (`slot header { ... }`) lower to `.slot_header(...)` and scoped slots
///   (`slot row |item: &RowData| { ... }`) lower to
///   `.slot_row(SlotFn::new(move |item: &RowData| { ... }))` (**RFC-0001 §5.3**).
/// - **Control Flow:** Supports native Rust `if` / `else if` / `else` (including `if let`),
///   `match` (with or-patterns, guards, and braced or single-element arms), and `for pat in iter`
///   inside child lists or at the root. Each syntactic conditional branch receives a distinct
///   compile-time `scope: u16` so positional nodes across branches never alias state during
///   reconciliation (**RFC-0001 §6.3**).
/// - **Fragments & Empty:** Empty `ui! {}` lowers to `UiNode::empty()`; multiple top-level
///   components lower to `UiNode::fragment([...])`.
///
/// # Example
///
/// ```rust
/// use nyrui_core::layout::{Column, Padding, Row, Spacer};
/// use nyrui_core::node::{TextNode, UiNode};
/// use nyrui_macros::ui;
///
/// let is_authenticated = true;
/// let projects = [(1u64, "Alpha"), (2u64, "Beta")];
///
/// let tree: UiNode = ui! {
///     Column(spacing: 1, padding: Padding::horizontal(2), key: "dashboard") {
///         TextNode("Nyrui Dashboard")
///         if is_authenticated {
///             Row {
///                 TextNode("Authenticated")
///                 Spacer
///             }
///         } else {
///             TextNode("Guest")
///         }
///         for (id, name) in projects {
///             TextNode(name, key: id)
///         }
///     }
/// };
/// assert!(!tree.is_empty());
/// ```
///
/// # Compile-Time Diagnostics
///
/// Unknown property names fail to compile at the exact property span:
///
/// ```rust,compile_fail
/// use nyrui_core::layout::Column;
/// use nyrui_macros::ui;
///
/// let _ = ui! { Column(unknown_prop: 1) };
/// ```
///
/// Mismatched property expression types fail to compile:
///
/// ```rust,compile_fail
/// use nyrui_core::layout::Column;
/// use nyrui_macros::ui;
///
/// let _ = ui! { Column(spacing: "not_a_spacing") };
/// ```
///
/// Omitting a required prop on a `#[component]` fails to compile:
///
/// ```rust,compile_fail
/// use nyrui_core::node::UiNode;
/// use nyrui_core::props::SharedStr;
/// use nyrui_macros::{component, ui};
///
/// #[component]
/// pub fn Greeting(name: SharedStr) -> UiNode {
///     UiNode::text(name)
/// }
///
/// let _ = ui! { Greeting() };
/// ```
///
/// Positional arguments after named properties are rejected:
///
/// ```rust,compile_fail
/// use nyrui_core::node::TextNode;
/// use nyrui_macros::ui;
///
/// let _ = ui! { TextNode(key: "a", "hello") };
/// ```
///
/// Invalid `key:` types that do not implement `Into<Key>` fail to compile:
///
/// ```rust,compile_fail
/// use nyrui_core::layout::Spacer;
/// use nyrui_macros::ui;
///
/// let _ = ui! { Spacer(key: vec![1u8, 2u8]) };
/// ```
///
/// Non-exhaustive `match` blocks fail to compile with standard Rust exhaustiveness checking:
///
/// ```rust,compile_fail
/// use nyrui_core::node::TextNode;
/// use nyrui_macros::ui;
///
/// enum Mode {
///     Edit,
///     View,
/// }
///
/// let mode = Mode::Edit;
/// let _ = ui! {
///     match mode {
///         Mode::Edit => { TextNode("Edit") }
///     }
/// };
/// ```
///
/// Non-boolean `if` conditions fail to compile at the condition's exact span:
///
/// ```rust,compile_fail
/// use nyrui_core::node::TextNode;
/// use nyrui_macros::ui;
///
/// let _ = ui! {
///     if 42 {
///         TextNode("Nope")
///     }
/// };
/// ```
///
/// Unknown named slots fail to compile pointing at the slot name:
///
/// ```rust,compile_fail
/// use nyrui_core::layout::Column;
/// use nyrui_core::node::TextNode;
/// use nyrui_macros::ui;
///
/// let _ = ui! {
///     Column {
///         slot nonexistent {
///             TextNode("Nope")
///         }
///     }
/// };
/// ```
///
/// Duplicate slot declarations on the same component are rejected:
///
/// ```rust,compile_fail
/// use nyrui_core::node::{TextNode, UiNode};
/// use nyrui_macros::ui;
///
/// struct Panel;
/// impl Panel {
///     fn new() -> Self { Self }
///     fn slot_header(self, _: UiNode) -> Self { self }
///     fn into_node(self) -> UiNode { UiNode::empty() }
/// }
///
/// let _ = ui! {
///     Panel {
///         slot header { TextNode("A") }
///         slot header { TextNode("B") }
///     }
/// };
/// ```
///
/// Scoped slot parameter type mismatches fail to compile at the parameter span:
///
/// ```rust,compile_fail
/// use nyrui_core::node::{SlotFn, TextNode, UiNode};
/// use nyrui_macros::{component, ui};
///
/// #[component]
/// fn List(slot_row: SlotFn<u32>) -> UiNode {
///     slot_row.render(&1u32)
/// }
///
/// let _ = ui! {
///     List {
///         slot row |item: &String| {
///             TextNode(item.clone())
///         }
///     }
/// };
/// ```
#[proc_macro]
pub fn ui(input: TokenStream) -> TokenStream {
    match ui::expand_ui(input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `nyrui_core::action::Validate` with a default pass-through implementation
/// (**RFC-0002 §4.4 & §4.5**).
///
/// Use this derive on explicit `Action::Input` structs that require no custom semantic domain
/// validation rules beyond syntactic parsing.
///
/// # Example
///
/// ```rust
/// use nyrui_core::action::Validate;
/// use nyrui_macros::Validate;
///
/// #[derive(Clone, Debug, PartialEq, Validate)]
/// struct ListFilterInput {
///     pub provider: Option<String>,
/// }
///
/// let input = ListFilterInput {
///     provider: Some(String::from("github")),
/// };
/// assert_eq!(input.validate(), Ok(()));
/// ```
#[proc_macro_derive(Validate)]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match action::expand_derive_validate(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Transforms an annotated `async fn` into a typed `Action` unit struct, a companion
/// `<ActionName>Input` struct, and—when `cli = "..."` is specified—a `CliAction`
/// implementation with `clap::Args` parsing and `--help` doc metadata (**RFC-0002 §4.5**).
///
/// # Supported Attribute Arguments
///
/// - `id = "..."` *(required)* — Unique static identifier emitted as `Action::ID`
///   (for example `"identity.list"`).
/// - `cli = "..."` *(optional)* — CLI command path. Whitespace separates nested command
///   segments (`cli = "list"` becomes `&["list"]`; `cli = "identity create"` becomes
///   `&["identity", "create"]`). Array syntax (`cli = ["identity", "create"]`) is also
///   accepted. When present, `<ActionName>Input` derives `clap::Args` and `CliAction` is
///   implemented for `<ActionName>`.
/// - `aliases = [...]` *(optional, requires `cli`)* — Visible CLI command aliases emitted as
///   `CliAction::ALIASES` (for example `aliases = ["ls"]`).
/// - `about = "..."` *(optional, requires `cli`)* — Explicit short `--help` summary overriding
///   the summary extracted from function doc comments.
/// - `validate = path::to::fn` *(optional)* — Custom domain validation function with signature
///   `fn(&<ActionName>Input) -> Result<(), ValidationErrors>`. When omitted, `Validate::validate`
///   returns `Ok(())`.
///
/// # Generated Items
///
/// For `pub async fn list_identities(ctx: &AppContext, provider: Option<String>) -> Result<T, AppError>`:
/// 1. `pub struct ListIdentities;` implementing `nyrui_core::action::Action` (and
///    `nyrui_cli::CliAction` when `cli` is specified).
/// 2. `pub struct ListIdentitiesInput { pub provider: Option<String> }` deriving
///    `Clone, Debug, PartialEq` (plus `clap::Args` when `cli` is specified) and implementing
///    `nyrui_core::action::Validate`.
/// 3. Function doc comments extracted into `CliAction::ABOUT` and `clap` command
///    `about`/`long_about`, and parameter doc comments preserved on `<ActionName>Input` fields
///    for `clap` argument `--help` text.
///
/// # Example
///
/// ```rust
/// use clap::Args;
/// use nyrui_cli::{CliAction, CliOutput};
/// use nyrui_core::action::{Action, AppContext, AppError};
/// use nyrui_macros::action;
/// use serde::Serialize;
/// use std::io;
///
/// #[derive(Clone, Debug, PartialEq, Serialize)]
/// pub struct IdentityList(Vec<String>);
///
/// impl CliOutput for IdentityList {
///     fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         for item in &self.0 {
///             writeln!(writer, "{item}")?;
///         }
///         Ok(())
///     }
///
///     fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         self.write_table(writer)
///     }
/// }
///
/// /// List registered SSH identities.
/// #[action(
///     id = "identity.list",
///     cli = "list",
///     aliases = ["ls"],
/// )]
/// pub async fn list_identities(
///     _ctx: &AppContext,
///     /// Filter identities by provider name (e.g., github, gitlab)
///     #[arg(long, short)]
///     provider: Option<String>,
/// ) -> Result<IdentityList, AppError> {
///     let items = match provider {
///         Some(p) => vec![format!("{p}:default")],
///         None => vec![String::from("github:default")],
///     };
///     Ok(IdentityList(items))
/// }
///
/// assert_eq!(ListIdentities::ID, "identity.list");
/// assert_eq!(ListIdentities::COMMAND_PATH, &["list"]);
/// assert_eq!(ListIdentities::ABOUT, "List registered SSH identities.");
/// assert_eq!(ListIdentities::ALIASES, &["ls"]);
///
/// let mut cmd = ListIdentitiesInput::augment_args(clap::Command::new("list"));
/// assert!(cmd.render_help().to_string().contains("Filter identities by provider name"));
/// ```
///
/// # Compile-Time Enforcement
///
/// Non-`async` functions are rejected:
///
/// ```rust,compile_fail
/// use nyrui_core::action::{AppContext, AppError};
/// use nyrui_macros::action;
///
/// #[action(id = "bad.sync")]
/// pub fn sync_action(_ctx: &AppContext) -> Result<(), AppError> {
///     Ok(())
/// }
/// ```
///
/// Missing `id = "..."` is rejected:
///
/// ```rust,compile_fail
/// use nyrui_core::action::{AppContext, AppError};
/// use nyrui_macros::action;
///
/// #[action(cli = "list")]
/// pub async fn missing_id(_ctx: &AppContext) -> Result<(), AppError> {
///     Ok(())
/// }
/// ```
#[proc_macro_attribute]
pub fn action(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemFn);
    match action::expand_action(attr.into(), item) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
