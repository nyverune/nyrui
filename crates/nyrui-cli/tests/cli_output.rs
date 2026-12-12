//! Integration tests for `nyrui-cli` output formatting and TTY degradation
//! (**RFC-0002 §5.1**).

use clap::Args;
use nyrui_cli::{
    AnsiStripWriter, CliAction, CliOutput, CliRegistry, GlobalOptions, OutputFormat,
    OutputFormatter,
};
use nyrui_core::action::{Action, AppContext, AppError, BoxFuture, Validate, ValidationErrors};
use serde::{Deserialize, Serialize};
use std::io::{self, IsTerminal, Write};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct SshIdentity {
    name: String,
    provider: String,
    active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct IdentityTable(Vec<SshIdentity>);

impl CliOutput for IdentityTable {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "\x1b[1;36mNAME\tPROVIDER\tACTIVE\x1b[0m")?;
        for row in &self.0 {
            let marker = if row.active {
                "\x1b[32myes\x1b[0m"
            } else {
                "\x1b[2mno\x1b[0m"
            };
            writeln!(writer, "{}\t{}\t{marker}", row.name, row.provider)?;
        }
        Ok(())
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        for row in &self.0 {
            writeln!(writer, "{}\t{}\t{}", row.name, row.provider, row.active)?;
        }
        Ok(())
    }
}

fn sample_identities() -> IdentityTable {
    IdentityTable(vec![
        SshIdentity {
            name: "work".to_owned(),
            provider: "github".to_owned(),
            active: true,
        },
        SshIdentity {
            name: "personal".to_owned(),
            provider: "gitlab".to_owned(),
            active: false,
        },
    ])
}

#[test]
fn cli_output_renders_table_plain_and_json_into_in_memory_vec_buffers() {
    let data = sample_identities();

    // Table format into Vec<u8>.
    let mut table_buf: Vec<u8> = Vec::new();
    data.write_table(&mut table_buf).expect("write_table");
    let table_text = String::from_utf8(table_buf).expect("valid utf8");
    assert_eq!(
        table_text,
        "\x1b[1;36mNAME\tPROVIDER\tACTIVE\x1b[0m\n\
         work\tgithub\t\x1b[32myes\x1b[0m\n\
         personal\tgitlab\t\x1b[2mno\x1b[0m\n"
    );

    // Plain format into Vec<u8>.
    let mut plain_buf: Vec<u8> = Vec::new();
    data.write_plain(&mut plain_buf).expect("write_plain");
    let plain_text = String::from_utf8(plain_buf).expect("valid utf8");
    assert_eq!(plain_text, "work\tgithub\ttrue\npersonal\tgitlab\tfalse\n");

    // Default JSON format into Vec<u8> using serde_json::to_writer_pretty + newline.
    let mut json_buf: Vec<u8> = Vec::new();
    data.write_json(&mut json_buf).expect("write_json");
    let json_text = String::from_utf8(json_buf).expect("valid utf8");
    assert!(json_text.ends_with('\n'));
    assert!(json_text.contains('\n'));
    let roundtrip: IdentityTable = serde_json::from_str(&json_text).expect("valid JSON roundtrip");
    assert_eq!(roundtrip, data);
}

#[test]
fn output_formatter_degrades_automatically_when_piped_and_honors_explicit_format() {
    let data = sample_identities();

    // 1. No `--format`, interactive TTY -> styled Table preserved.
    let tty_default = OutputFormatter::from_global(GlobalOptions::default(), true);
    assert_eq!(tty_default.format(), OutputFormat::Table);
    assert!(tty_default.is_terminal());
    assert!(tty_default.preserves_ansi());

    let mut tty_buf = Vec::new();
    tty_default
        .write_output(&data, &mut tty_buf)
        .expect("tty table");
    let tty_str = String::from_utf8(tty_buf).expect("utf8");
    assert!(tty_str.contains("\x1b[1;36m"));
    assert!(tty_str.contains("NAME\tPROVIDER\tACTIVE"));

    // 2. No `--format`, piped (`is_terminal == false`) -> degrades to Plain without ANSI.
    let piped_default = OutputFormatter::from_global(GlobalOptions::default(), false);
    assert_eq!(piped_default.format(), OutputFormat::Plain);
    assert!(!piped_default.is_terminal());
    assert!(!piped_default.preserves_ansi());

    let mut piped_buf = Vec::new();
    piped_default
        .write_output(&data, &mut piped_buf)
        .expect("piped plain");
    let piped_str = String::from_utf8(piped_buf).expect("utf8");
    assert!(!piped_str.contains('\x1b'));
    assert_eq!(piped_str, "work\tgithub\ttrue\npersonal\tgitlab\tfalse\n");

    // 3. Explicit `--format table`, piped -> keeps Table layout but strips ANSI escape codes.
    let piped_table = OutputFormatter::from_global(
        GlobalOptions {
            format: Some(OutputFormat::Table),
            quiet: false,
        },
        false,
    );
    assert_eq!(piped_table.format(), OutputFormat::Table);
    assert!(!piped_table.preserves_ansi());

    let mut piped_table_buf = Vec::new();
    piped_table
        .write_output(&data, &mut piped_table_buf)
        .expect("piped stripped table");
    let piped_table_str = String::from_utf8(piped_table_buf).expect("utf8");
    assert!(!piped_table_str.contains('\x1b'));
    assert_eq!(
        piped_table_str,
        "NAME\tPROVIDER\tACTIVE\nwork\tgithub\tyes\npersonal\tgitlab\tno\n"
    );

    // 4. Explicit `--format json`, piped -> emits pretty JSON untouched.
    let piped_json = OutputFormatter::from_global(
        GlobalOptions {
            format: Some(OutputFormat::Json),
            quiet: false,
        },
        false,
    );
    let mut piped_json_buf = Vec::new();
    piped_json
        .write_output(&data, &mut piped_json_buf)
        .expect("piped json");
    let parsed: IdentityTable = serde_json::from_slice(&piped_json_buf).expect("valid JSON");
    assert_eq!(parsed, data);
}

#[test]
fn stdout_tty_detection_matches_std_io_is_terminal() {
    let stdout_is_tty = io::stdout().is_terminal();
    let expected_default = if stdout_is_tty {
        OutputFormat::Table
    } else {
        OutputFormat::Plain
    };

    assert_eq!(OutputFormat::resolve_for_stdout(None), expected_default);
    assert_eq!(
        GlobalOptions::default().resolve_format_for_stdout(),
        expected_default
    );

    let formatter = OutputFormatter::for_stdout(GlobalOptions::default());
    assert_eq!(formatter.is_terminal(), stdout_is_tty);
    assert_eq!(formatter.format(), expected_default);

    // Explicit `--format` always overrides automatic stdout detection.
    let explicit_json = OutputFormatter::for_stdout(GlobalOptions {
        format: Some(OutputFormat::Json),
        quiet: false,
    });
    assert_eq!(explicit_json.format(), OutputFormat::Json);
}

#[test]
fn ansi_strip_writer_preserves_utf8_and_strips_color_codes() {
    let mut writer = AnsiStripWriter::new(Vec::new());
    writer
        .write_all("\x1b[38;5;82m✓\x1b[0m \x1b[1mwork\x1b[0m — ok\n".as_bytes())
        .expect("write styled utf8");
    let plain = String::from_utf8(writer.into_inner()).expect("valid utf8");
    assert_eq!(plain, "✓ work — ok\n");
}

#[derive(Clone, Debug, Args)]
struct ListArgs;

impl Validate for ListArgs {
    fn validate(&self) -> Result<(), ValidationErrors> {
        Ok(())
    }
}

struct ListAction;

impl Action for ListAction {
    const ID: &'static str = "identity.list";
    type Input = ListArgs;
    type Output = IdentityTable;

    fn execute<'a>(
        _ctx: &'a AppContext,
        _input: Self::Input,
    ) -> BoxFuture<'a, Result<Self::Output, AppError>> {
        Box::pin(async { Ok(sample_identities()) })
    }
}

impl CliAction for ListAction {
    const COMMAND_PATH: &'static [&'static str] = &["list"];
    const ABOUT: &'static str = "List identities";
}

#[test]
fn cli_registry_global_options_drive_output_formatter() {
    let mut registry = CliRegistry::new();
    registry.register::<ListAction>().expect("register");
    let cmd = registry.build_command("nysh");
    let data = sample_identities();

    // Unspecified `--format` on piped stream -> degrades to Plain.
    let m_piped = cmd
        .clone()
        .try_get_matches_from(["nysh", "list"])
        .expect("parse list");
    let r_piped = registry
        .resolve_matches(&m_piped)
        .expect("global opts")
        .expect("matched list");
    let rendered_piped = OutputFormatter::from_global(r_piped.global(), false)
        .render_to_string(&data)
        .expect("render piped");
    assert_eq!(
        rendered_piped,
        "work\tgithub\ttrue\npersonal\tgitlab\tfalse\n"
    );

    // `--format json --quiet` -> suppresses all output.
    let m_quiet = cmd
        .try_get_matches_from(["nysh", "list", "--format", "json", "--quiet"])
        .expect("parse list --quiet");
    let r_quiet = registry
        .resolve_matches(&m_quiet)
        .expect("global opts")
        .expect("matched list");
    let rendered_quiet = OutputFormatter::from_global(r_quiet.global(), false)
        .render_to_string(&data)
        .expect("render quiet");
    assert!(rendered_quiet.is_empty());
}
