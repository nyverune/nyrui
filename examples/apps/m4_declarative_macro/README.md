# Milestone 4 Verification: Declarative `ui!` Macro & Props

This example app validates the core architectural guarantees of Milestone 4 as specified in **RFC-0001 §5, §6.1, §6.3, and §14**:

1. `#[derive(Props)]` typestate builders enforcing required props at compile time with `props_eq` reconciliation bailout.
2. `#[component]` stateless functional components with default/optional props and generics (`DataTable<T>`).
3. Declarative `ui!` syntax with positional arguments, named properties, and explicit reconciliation `key:`s.
4. Native Rust `if`/`else`, `match`, and `for` control flow with automatic compile-time `scope: u16` branch isolation so switching `if`/`else` branches with identical component types never aliases state.
5. Default children, named slots (`slot header { ... }`, `slot footer { ... }`), and scoped slots (`slot row |svc: &ServiceItem| { ... }`, optional `slot empty |_| { ... }`) rendered on Ratatui's `TestBackend` and interactively via `CrosstermBackend` + `TerminalGuard`.

## Running

Headless verification (`TestBackend`):

```bash
cargo run -p m4_declarative_macro
```

Interactive terminal UI (`CrosstermBackend` + `TerminalGuard`):

```bash
cargo run -p m4_declarative_macro -- --interactive
```

### Interactive Controls

- `e` — Toggle `EDIT` / `VIEW` (`if`/`else` branch-scope switch, increments `ModeBanner` instance `#N`)
- `f` — Toggle `All Services` / `Issues Only` (`match` filter arm)
- `r` — Rotate service order (keyed rows inside scoped `slot row`)
- `h` — Toggle all services healthy vs. degraded (triggers `slot empty` when filtered to issues)
- `q` / `Ctrl+Q` / `Esc` — Quit
