//! Abstract syntax tree for the `ui!` declarative macro (**RFC-0001 §5.1 and §6.3**).

use proc_macro2::Span;
use syn::{Attribute, Expr, Ident, Pat, Path, Token, token};

/// Top-level input passed to `ui! { ... }`, containing zero or more sibling nodes.
#[derive(Debug)]
pub struct UiRoot {
    pub nodes: Vec<UiElement>,
}

/// A single declarative element inside `ui! { ... }`, a component's `{ ... }` children block,
/// or a control-flow branch body.
#[derive(Debug)]
pub enum UiElement {
    /// A component invocation: `ComponentName(positional..., prop: expr, key: expr) { ...children... }`.
    Component(ComponentNode),
    /// A conditional branch: `if cond { ... } else if cond2 { ... } else { ... }`.
    If(IfNode),
    /// A pattern-matching branch: `match expr { pat => { ... }, ... }`.
    Match(MatchNode),
    /// An iterative child generator: `for pat in iter_expr { ... }`.
    For(ForNode),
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

/// A braced `{ ...children / slots... }` block attached to a component invocation.
#[derive(Debug)]
pub struct ChildrenBlock {
    pub brace_token: token::Brace,
    /// Default slot children placed directly inside `{ ... }`.
    pub children: Vec<UiElement>,
    /// Named (`slot header { ... }`) and scoped (`slot row |item: &T| { ... }`) slots.
    pub slots: Vec<SlotNode>,
}

/// A named or scoped slot inside a component's `{ ... }` body (**RFC-0001 §5.3**).
#[derive(Debug)]
pub struct SlotNode {
    /// Slot name identifier (`header` -> `.slot_header(...)`).
    pub name: Ident,
    /// Optional scoped slot closure parameters (`|item: &RowData|`).
    pub scoped: Option<ScopedSlotParams>,
    /// Declarative UI elements rendered inside the slot body.
    pub body: Vec<UiElement>,
}

/// Closure parameter list for a scoped slot (`slot row |item: &RowData| { ... }`).
#[derive(Debug)]
pub struct ScopedSlotParams {
    pub pipe_span: Span,
    pub params: Vec<Pat>,
}

/// A conditional `if cond { ... } [else if ... | else { ... }]` block inside `ui!`.
#[derive(Debug)]
pub struct IfNode {
    pub if_token: Token![if],
    pub cond: Expr,
    pub then_branch: Vec<UiElement>,
    pub else_branch: Option<(Token![else], ElseBranch)>,
}

/// The `else` continuation of an [`IfNode`].
#[derive(Debug)]
pub enum ElseBranch {
    /// Chained `else if cond { ... }`.
    ElseIf(Box<IfNode>),
    /// Terminal `else { ... }` block.
    Block(Vec<UiElement>),
}

/// A `match expr { pat => { ... }, ... }` block inside `ui!`.
#[derive(Debug)]
pub struct MatchNode {
    pub match_token: Token![match],
    pub expr: Expr,
    pub arms: Vec<MatchArm>,
}

/// A single arm inside a [`MatchNode`].
#[derive(Debug)]
pub struct MatchArm {
    pub attrs: Vec<Attribute>,
    pub pat: Pat,
    pub guard: Option<(Token![if], Box<Expr>)>,
    pub fat_arrow_token: Token![=>],
    pub body: MatchArmBody,
}

/// The right-hand side of a [`MatchArm`].
#[derive(Debug)]
pub enum MatchArmBody {
    /// Braced body `{ ...children... }`.
    Block(Vec<UiElement>),
    /// Unbraced single UI element `Component(...)`, `if ...`, `match ...`, or `for ...`.
    Single(Box<UiElement>),
}

/// A `for pat in iter_expr { ... }` loop inside `ui!`.
#[derive(Debug)]
pub struct ForNode {
    pub for_token: Token![for],
    pub pat: Pat,
    pub in_token: Token![in],
    pub iter: Expr,
    pub body: Vec<UiElement>,
}
