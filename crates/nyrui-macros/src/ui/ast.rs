//! Abstract syntax tree for the `ui!` declarative macro (**RFC-0001 §5.1**).

use syn::{Expr, Ident, Path, token};

/// Top-level input passed to `ui! { ... }`, containing zero or more sibling nodes.
#[derive(Debug)]
pub struct UiRoot {
    pub nodes: Vec<UiElement>,
}

/// A single declarative element inside `ui! { ... }` or a component's `{ ... }` children block.
#[derive(Debug)]
pub enum UiElement {
    /// A component invocation: `ComponentName(positional..., prop: expr, key: expr) { ...children... }`.
    Component(ComponentNode),
}

/// A parsed component invocation in `ui!`.
#[derive(Debug)]
pub struct ComponentNode {
    /// Component path, optionally module-qualified and/or parameterized with generic arguments.
    pub path: Path,
    /// Optional parenthesized argument delimiter `(...)`.
    pub paren_token: Option<token::Paren>,
    /// Positional arguments passed to `ComponentName::new(arg0, arg1, ...)`.
    pub positional_args: Vec<Expr>,
    /// Named property setters lowered to `.prop_name(expr)` in declaration order.
    pub props: Vec<PropArg>,
    /// Optional explicit reconciliation key (`key: expr`) lowered to `.with_key(expr)`.
    pub key: Option<KeyArg>,
    /// Optional braced child list `{ ...children... }`.
    pub children: Option<ChildrenBlock>,
}

/// A named `name: value` property argument preserving exact source spans.
#[derive(Debug)]
pub struct PropArg {
    pub name: Ident,
    pub value: Expr,
}

/// An explicit `key: value` reconciliation key argument preserving exact source spans.
#[derive(Debug)]
pub struct KeyArg {
    pub name: Ident,
    pub value: Expr,
}

/// A braced `{ ...children... }` block attached to a component invocation.
#[derive(Debug)]
pub struct ChildrenBlock {
    pub brace_token: token::Brace,
    pub children: Vec<UiElement>,
}
