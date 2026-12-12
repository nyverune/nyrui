# Milestone 5 Verification: Dual-Interface CLI + Interactive TUI

This example app validates the dual-interface architecture specified in **RFC-0002 §4.5, §5.1, §6.1, and §6.2**:

1. Single-source `#[action(id = "...", cli = "...", aliases = [...])]` definitions generating `<ActionName>`, `<ActionName>Input` (`clap::Args` + `Validate`), and `CliAction` implementations with doc-comment `--help` metadata.
2. Shared domain validation (`Validate`) enforcing identical rules across headless CLI invocations (`EX_DATAERR` / exit code `65`) and interactive TUI dispatches.
3. Headless CLI mode via `Application` + `CliAdapter` supporting nested subcommands (`identity create`, `identity delete`), aliases (`ls`, `new`, `use`, `rm`), and `--format table|plain|json` without initializing `crossterm` raw mode or the TUI arena.
4. Interactive TUI mode powered by `ComponentContext::dispatch::<A>(input, map_result)` spawning `ActionDispatcher::dispatch` on the Tokio runtime and routing mapped `Result<A::Output, AppError>` messages back to `Component::update` on the UI thread.
5. TUI-only actions (`#[action(id = "tui.refresh_agent_status")]`) registered via `Application::register_action` without exposing CLI subcommands.

## Running

Headless CLI mode:

```bash
cargo run -p m5_dual_cli_tui -- list --format json
cargo run -p m5_dual_cli_tui -- ls --provider github --format table
cargo run -p m5_dual_cli_tui -- identity create --name ci-bot --provider github --email ci@example.com
cargo run -p m5_dual_cli_tui -- activate personal-gitlab
cargo run -p m5_dual_cli_tui -- --help
```

Headless TUI dispatch verification (`TestBackend`, no TTY required):

```bash
cargo run -p m5_dual_cli_tui -- --verify-tui
```

Interactive terminal UI (`CrosstermBackend` + `TerminalGuard`):

```bash
cargo run -p m5_dual_cli_tui
```

### Interactive Controls

- `j` / `Down`, `k` / `Up` — Move selection
- `Enter` / `a` — Activate selected identity (`ctx.dispatch::<ActivateIdentity>`)
- `d` — Delete selected identity (`ctx.dispatch::<DeleteIdentity>`)
- `r` — Reload identities and refresh SSH agent status (`ctx.dispatch::<ListIdentities>` + `ctx.dispatch::<RefreshAgentStatus>`)
- `q` / `Ctrl+C` — Quit
