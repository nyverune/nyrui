//! Integration tests verifying `nyrui` facade re-exports, `nyrui::prelude::*`,
//! and feature flag isolation (`tui`, `cli`, `--all-features`, `--no-default-features`).

use nyrui::prelude::*;

#[derive(Props, Clone, Debug, PartialEq)]
struct BannerProps {
    label: SharedStr,
    #[prop(default = 1)]
    spacing: u16,
}

#[derive(Clone, Debug, PartialEq, Validate)]
struct FilterInput {
    query: Option<String>,
}

#[component]
fn Greeting(name: SharedStr) -> UiNode {
    ui! {
        Column(spacing: 1) {
            TextNode(format!("Hello, {name}!"))
            Spacer
        }
    }
}

#[action(id = "facade.echo")]
async fn echo_action(_ctx: &AppContext, value: String) -> Result<String, AppError> {
    Ok(value)
}

#[test]
fn core_and_macro_reexports_work_without_optional_features() {
    // Explicit crate re-exports & aliases
    let _explicit_text: nyrui::nyrui_core::node::UiNode = nyrui::core::node::UiNode::empty();
    let _macro_ui: UiNode = nyrui::ui! {
        nyrui::core::layout::Column {
            nyrui::core::node::TextNode("facade")
        }
    };

    // Derived Props & Validate
    let props = BannerProps::builder().label("Nyrui").build();
    assert_eq!(props.label.as_str(), "Nyrui");
    assert_eq!(props.spacing, 1);
    assert!(props.props_eq(&props));

    let filter = FilterInput {
        query: Some(String::from("ssh")),
    };
    assert_eq!(filter.validate(), Ok(()));

    // Functional #[component] + ui! + Runtime mount
    let mut runtime = Runtime::new();
    let root = runtime.mount_root(Greeting::builder().name("World").into_descriptor());
    assert!(runtime.arena.contains(root));
}

#[tokio::test]
async fn core_action_dispatches_via_prelude() {
    let ctx = AppContext::new();
    let output = ActionDispatcher::dispatch::<EchoAction>(
        &ctx,
        EchoActionInput {
            value: String::from("ok"),
        },
    )
    .await
    .expect("echo action succeeds");
    assert_eq!(output, "ok");
    assert_eq!(EchoAction::ID, "facade.echo");
}

#[cfg(feature = "tui")]
#[test]
fn tui_feature_reexports_widgets_ratatui_and_crossterm() {
    // Re-exported crate paths and aliases
    let _area = nyrui::ratatui::layout::Rect::new(0, 0, 40, 10);
    let _code = nyrui::crossterm::event::KeyCode::Enter;
    let _direct_widget = nyrui::nyrui_widgets::TextInput::new().into_node();
    let _alias_widget = nyrui::widgets::Checkbox::new("Active").into_node();

    // Widgets via prelude
    let tree = ui! {
        Column {
            TextInput(placeholder: "Search...")
            Checkbox("Active")
            StatusBar()
        }
    };
    assert!(!tree.is_empty());

    // Command registry & palette via prelude
    let mut registry = CommandRegistry::new();
    registry.register(CommandEntry::new("app.quit", "Quit"));
    assert_eq!(registry.commands().len(), 1);
}

#[cfg(feature = "cli")]
mod cli_tests {
    use nyrui::prelude::*;
    use serde::Serialize;
    use std::io;

    #[derive(Clone, Debug, PartialEq, Serialize)]
    struct PingResult {
        reply: String,
    }

    impl CliOutput for PingResult {
        fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "REPLY\n{}", self.reply)
        }

        fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "{}", self.reply)
        }
    }

    /// Respond with a greeting.
    #[action(id = "facade.ping", cli = "ping", aliases = ["p"])]
    async fn ping(
        _ctx: &AppContext,
        /// Target name to greet.
        #[arg(long, short)]
        target: Option<String>,
    ) -> Result<PingResult, AppError> {
        let who = target.unwrap_or_else(|| String::from("nyrui"));
        Ok(PingResult {
            reply: format!("pong:{who}"),
        })
    }

    #[tokio::test]
    async fn cli_feature_reexports_and_executes_headlessly() {
        assert_eq!(Ping::COMMAND_PATH, &["ping"]);
        assert_eq!(Ping::ALIASES, &["p"]);

        let mut registry = nyrui::cli::CliRegistry::new();
        registry
            .register::<Ping>()
            .expect("register cli action via alias");
        let cmd: nyrui::clap::Command = registry.build_command("facade-test");

        let ctx = AppContext::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let outcome = nyrui::nyrui_cli::CliAdapter::run_with_io(
            &registry,
            cmd,
            &ctx,
            [
                "facade-test",
                "--format",
                "plain",
                "ping",
                "--target",
                "cli",
            ],
            true,
            &mut stdout,
            &mut stderr,
        )
        .await;

        assert_eq!(outcome.raw_exit_code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&stdout).trim(), "pong:cli");
        assert!(stderr.is_empty());
    }

    #[cfg(feature = "tui")]
    #[tokio::test]
    async fn dual_tui_and_cli_application_wires_together() {
        let app = Application::new("dual-test", AppContext::new())
            .version("0.1.0")
            .register_cli_action::<Ping>()
            .tui_root(|| {
                ui! {
                    Column {
                        TextNode("Dual Mode")
                        StatusBar()
                    }
                }
            });

        assert!(app.validate_registry().is_ok());

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = app
            .run_with_args_and_io(
                ["dual-test", "--format", "plain", "p", "--target", "dual"],
                false,
                &mut stdout,
                &mut stderr,
            )
            .await;

        assert_eq!(code, std::process::ExitCode::SUCCESS);
        assert_eq!(String::from_utf8_lossy(&stdout).trim(), "pong:dual");
        assert!(stderr.is_empty());
    }
}
