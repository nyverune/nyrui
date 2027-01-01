<p align="center">
  <img src="assets/nyrui-banner.svg" alt="Nyrui Banner" width="100%" />
</p>

<h1 align="center">Nyrui</h1>

<p align="center">
  <strong>Declarative, component-based TUI &amp; dual-interface (TUI + CLI) application framework for Rust</strong><br/>
  Built on <a href="https://github.com/ratatui/ratatui">ratatui</a>, <a href="https://github.com/crossterm-rs/crossterm">crossterm</a>, and <a href="https://github.com/clap-rs/clap">clap</a>.
</p>

<p align="center">
  <a href="https://github.com/nyverune/nyrui/actions/workflows/ci.yml"><img src="https://github.com/nyverune/nyrui/actions/workflows/ci.yml/badge.svg" alt="CI Status" height="28" /></a>
  <a href="https://github.com/nyverune/brand"><img src="assets/badges/ecosystem-nyverune.svg" alt="Ecosystem: Nyverune" /></a>
  <a href="Cargo.toml"><img src="assets/badges/rust-1.85.svg" alt="Rust 1.85+ Edition 2024" /></a>
  <a href="Cargo.toml"><img src="assets/badges/unsafe-forbid.svg" alt="unsafe: forbid" /></a>
  <a href="docs/rfcs/0002-dual-interface-architecture.md"><img src="assets/badges/interface-tui-cli.svg" alt="Interface: TUI + CLI" /></a>
  <a href="#license"><img src="assets/badges/license-mit-apache.svg" alt="License: MIT / Apache-2.0" /></a>
</p>

---

**Nyrui** (`nyrui`) is engineered for medium-to-large terminal applications that need retained component state, fine-grained reactivity, structured keyboard/mouse event routing, focus-trapping modals, typed forms, semantic theming, and a shared action layer that exposes domain operations simultaneously as **interactive TUI views** and **headless CLI subcommands**—without duplicating validation or initializing raw terminal mode in pipes and scripts.

---

## Highlights

- **Declarative `ui!` Macro & 1:1 Typed Builders**: Rust-native syntax supporting `if`/`else`, `match`, `for`, compile-time branch scopes, named/scoped slots, and exact span-preserving diagnostics (`#[component]`, `#[derive(Props)]`).
- **Single-Threaded Generational Arena (`nyrui-core`)**: Retained component instances stored in a generational `NodeId` arena with keyed reconciliation, dirty-subtree bailout, and zero `Arc<Mutex<...>>` UI lock contention.
- **Hybrid Fine-Grained Reactivity**: `Signal<T>` and lazy diamond-safe `Computed<T>` automatically track dependencies during `render()` and batch invalidations per frame.
- **Dual-Interface Action Layer (`nyrui-cli`)**: Define domain operations once with `#[action(id = "...", cli = "...")]` and shared `Validate` rules. Run them interactively via `ctx.dispatch::<A>(...)` or headlessly via `clap` subcommands with `--format table|plain|json`, automatic pipe degradation, and deterministic exit codes.
- **Rich Widget Library (`nyrui-widgets`)**: `Panel`, `Divider`, `TextInput`, `TextArea`, `Checkbox`, `RadioGroup`, `Select`, `VirtualList`, `DataTable`, `Tabs`, `TreeView`, `StatusBar`, and fuzzy-matching `CommandPalette` (`Ctrl+P`).
- **App Primitives Included**: 3-phase event dispatch (`Capture -> Target -> Bubble`), contextual `Keymap` with automatic text-editing suppression, `FocusManager`, focus-trapping `OverlayManager`, typed `Router<R>`, `FormState<T>`, reactive `Theme` tokens (TrueColor -> ANSI 256 -> ANSI 16 fallback + TOML loading), and `NativeWidget`/`CanvasDraw` escape hatches to raw `ratatui::Frame`.

---

## Quick Start

Add the single public `nyrui` facade crate to your `Cargo.toml`:

```toml
[dependencies]
nyrui = "0.3"
serde = { version = "1.0", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

### Feature Flags

| Configuration | Cargo Dependency | Included |
| :--- | :--- | :--- |
| **Full (Default)** | `nyrui = "0.3"` | `nyrui-core`, `nyrui-macros`, `nyrui-widgets`, `nyrui-cli`, `ratatui`, `crossterm`, `clap` |
| **TUI Only** | `nyrui = { version = "0.3", default-features = false, features = ["tui"] }` | `nyrui-core`, `nyrui-macros`, `nyrui-widgets`, `ratatui`, `crossterm` |
| **CLI Only** | `nyrui = { version = "0.3", default-features = false, features = ["cli"] }` | `nyrui-core`, `nyrui-macros`, `nyrui-cli`, `clap` |

### Minimal Dual-Interface Example

```rust
use nyrui::prelude::*;
use serde::Serialize;
use std::io;
use std::process::ExitCode;

#[derive(Clone, Debug, Serialize)]
struct GreetingOutput(String);

impl CliOutput for GreetingOutput {
    fn write_table(&self, w: &mut dyn io::Write) -> io::Result<()> { writeln!(w, "{}", self.0) }
    fn write_plain(&self, w: &mut dyn io::Write) -> io::Result<()> { writeln!(w, "{}", self.0) }
}

/// Greet a target from either the CLI or TUI.
#[action(id = "app.greet", cli = "greet")]
async fn greet(
    _ctx: &AppContext,
    #[arg(long, default_value = "Nyrui")]
    name: String,
) -> Result<GreetingOutput, AppError> {
    Ok(GreetingOutput(format!("Hello, {name}!")))
}

#[component]
fn Banner(title: SharedStr) -> UiNode {
    ui! {
        Column(spacing: 1) {
            TextNode(title)
            StatusBar(left: "Ready", hints: [KeyHint::new("Ctrl+Q", "Quit")])
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    Application::new("demo", AppContext::new())
        .register_cli_action::<Greet>()
        .tui_root(|| ui! { Banner(title: "Welcome to Nyrui") })
        .run()
        .await
}
```

---

## Production Apps Built with Nyrui

- [**`nyverune/nysh`**](https://github.com/nyverune/nysh) ([crate](https://crates.io/crates/nysh)) — Flagship dual-interface SSH identity & Git repository manager exercising `Router`, `DataTable`, `FormState` validation, focus-trapping `OverlayManager` modals, `CommandPalette` (`Ctrl+P`), runtime Nyverune/Light `Theme` switching, and headless CLI actions.
- [**`nyverune/nyscope`**](https://github.com/nyverune/nyscope) ([crate](https://crates.io/crates/nyscope)) — Dual-interface source code size & hotspot analyzer combining layered TOML configuration (`ConfigLoader`), interactive inspector views, CI gates, and token-efficient `--ai` digests.

```bash
# Try Nysh (headless CLI or interactive TUI)
cargo install nysh
nysh list --format table
nysh

# Try NyScope (headless CLI or interactive TUI)
cargo install nyscope
nyscope check
nyscope
```

---

## Workspace Architecture

| Crate / Example | Path | Responsibility |
| :--- | :--- | :--- |
| **`nyrui`** | [`crates/nyrui`](crates/nyrui/) | Public facade crate with `default = ["tui", "cli"]` features and `nyrui::prelude::*` |
| **`nyrui-core`** | [`crates/nyrui-core`](crates/nyrui-core/) | Generational arena, reconciler, reactivity, layout, events, focus, theme, overlays, router, forms, actions |
| **`nyrui-macros`** | [`crates/nyrui-macros`](crates/nyrui-macros/) | Procedural macros: `ui!`, `#[component]`, `#[derive(Props)]`, `#[derive(Validate)]`, `#[action]` |
| **`nyrui-widgets`** | [`crates/nyrui-widgets`](crates/nyrui-widgets/) | Primitive & composite TUI widgets (`TextInput`, `TextArea`, `DataTable`, `VirtualList`, `CommandPalette`, etc.) |
| **`nyrui-cli`** | [`crates/nyrui-cli`](crates/nyrui-cli/) | `CliAction`, `CliOutput` (`table`/`plain`/`json`), dynamic `clap` tree builder, `Application` dual-mode router |
| **`nysh`** | [`nyverune/nysh`](https://github.com/nyverune/nysh) | Standalone dual-interface SSH identity manager reference app built with `nyrui` |
| **Milestone Apps** | [`examples/apps/`](examples/apps/) | Focused runnable apps (`m1`–`m6`) verifying each architectural layer in isolation |

---

## Performance Benchmarks

Reconciliation and reactivity benchmarks live in [`crates/nyrui-core/benches/reconciler.rs`](crates/nyrui-core/benches/reconciler.rs) (powered by `criterion`):

| Benchmark | Workload | Typical Median |
| :--- | :--- | :---: |
| `reconciler/mount_1000_node_tree` | Initial mount & flush of a 1,000-node component tree | `~333 µs` |
| `reconciler/single_signal_granular_update_1000_nodes` | Single reactive `Signal` update inside a 1,000-node tree | `~2.55 µs` |
| `reconciler/keyed_permutation_500_items` | Full keyed permutation of a 500-item stateful list | `~85 µs` |

```bash
cargo bench -p nyrui-core --bench reconciler
```

---

## Architecture Specifications (RFCs)

All architectural decisions and invariants are documented in [`docs/rfcs/`](docs/rfcs/):

| RFC | Title | Status |
| :--- | :--- | :---: |
| [RFC-0001](docs/rfcs/0001-declarative-ui-runtime.md) | Declarative Architecture and Runtime for Nyrui | Accepted |
| [RFC-0002](docs/rfcs/0002-dual-interface-architecture.md) | Dual-Interface Architecture (TUI + CLI Action Layer) | Accepted |

---

## Development & Verification

### Prerequisites

- **Rust `1.85+`** (Edition 2024) with `rustfmt` and `clippy` components installed.

### Activate Shared Git Hooks

```bash
git config core.hooksPath .githooks
```

### Workspace Checks

```bash
# Formatting
cargo fmt --all -- --check

# Clippy (strict, warnings denied)
cargo clippy --workspace --all-targets --all-features -- -D warnings

# Facade feature-flag isolation checks
cargo check -p nyrui --all-targets --no-default-features --features cli
cargo check -p nyrui --all-targets --no-default-features --features tui

# Unit, integration, trybuild, TestBackend snapshot, and CLI subprocess tests
cargo test --workspace --all-targets --all-features

# Doctests & rustdoc verification
cargo test --doc --workspace --all-features
RUSTDOCFLAGS="-Dwarnings" cargo doc --workspace --no-deps --all-features
```

---

## Brand & Assets

Nyrui follows the official [Nyverune Brand Guidelines](https://github.com/nyverune/brand). Project visual assets live in [`assets/`](assets/):

<p align="center">
  <img src="assets/nyrui-logo.svg" alt="Nyrui Horizontal Logo" width="420" />
</p>

| Asset | File | Usage |
| :--- | :--- | :--- |
| **Banner** | [`assets/nyrui-banner.svg`](assets/nyrui-banner.svg) | Repository hero banner (1280×460) |
| **Horizontal Logo** | [`assets/nyrui-logo.svg`](assets/nyrui-logo.svg) | Canonical emblem + geometric wordmark |
| **Icon** | [`assets/nyrui-icon.svg`](assets/nyrui-icon.svg) | Standalone 512×512 diamond-rune terminal icon |
| **Built with Nyrui Badge** | [`assets/badges/built-with-nyrui.svg`](assets/badges/built-with-nyrui.svg) | Badge for applications built with Nyrui |

---

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for branch conventions, Conventional Commits rules, and engineering standards (`#![forbid(unsafe_code)]`, zero `.unwrap()` in runtime paths, headless `TestBackend` verification).

---

## Nyverune Ecosystem

| Repository | Role |
| :--- | :--- |
| [**`nyverune/brand`**](https://github.com/nyverune/brand) | Official visual identity, 14 TrueColor/ANSI tokens & UI guidelines |
| [**`nyverune/nysh`**](https://github.com/nyverune/nysh) | SSH identity & Git repository manager built with Nyrui |
| [**`nyverune/nyscope`**](https://github.com/nyverune/nyscope) | Lightweight source code size & hotspot analyzer built with Nyrui |
| [**`nyverune/nyvim`**](https://github.com/nyverune/nyvim) | AI-native Neovim distribution integrating `agy`, `nyscope`, `nysh`, and LazyGit |
| [**`nyverune/dotfiles`**](https://github.com/nyverune/dotfiles) | Arch Linux + Hyprland + Quickshell Wayland desktop environment |
| [**`nyverune/nyverune-corne`**](https://github.com/nyverune/nyverune-corne) | Custom 42-key Corne (crkbd) QMK firmware, combos, OLED & SVG diagrams |

---

## License

Dual-licensed under either [MIT](https://opensource.org/licenses/MIT) or [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) at your option.
