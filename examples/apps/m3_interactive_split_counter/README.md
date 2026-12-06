# Milestone 3 Verification: Interactive Split-Pane Counter

This example app validates the core architectural guarantees of Milestone 3 as specified in **RFC-0001 §8, §9, §10, and §14**:

1. Multi-pane resizable `SplitPane` layout with cached `Rect` geometry and `NativeWidget` Ratatui escape hatches.
2. Cyclic `Tab` / `Shift+Tab` keyboard focus traversal via `FocusManager` with `on_focus` / `on_blur` lifecycle hooks.
3. 3-phase Capture / Target / Bubble event propagation and spatial mouse hit-testing (`EventDispatcher` & `hit_test`).
4. Centralized contextual `Keymap` with human-readable chord parsing and scope precedence (`View("counter")` and `Global`).
5. Automatic suppression of unmodified printable single-character bindings (`j`, `k`, `+`, `-`) when the focused node flags `NodeFlags::TEXT_INPUT`, while modified chords (`ctrl+r`, `ctrl+right`, `ctrl+q`) continue matching.
6. Headless `TestBackend` frame rendering and interactive `CrosstermBackend` + `TerminalGuard` execution.

## Running

Headless verification (`TestBackend`):

```bash
cargo run -p m3_interactive_split_counter
```

Interactive terminal UI (`CrosstermBackend` + `TerminalGuard`):

```bash
cargo run -p m3_interactive_split_counter -- --interactive
```
