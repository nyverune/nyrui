//! Structured CLI output formatting contracts (**RFC-0002 §5.1**).
//!
//! Actions exposed on the command line never print directly to `stdout`. Instead,
//! their [`Action::Output`](nyrui_core::action::Action::Output) implements [`CliOutput`]
//! so the CLI adapter can render results deterministically as a human-readable table,
//! pipe-friendly plain text, or pretty-printed JSON based on [`OutputFormat`].

use serde::Serialize;
use std::io;

/// Output representation selected by the global `--format` CLI option
/// (**RFC-0002 §5.1**).
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, clap::ValueEnum)]
pub enum OutputFormat {
    /// Human-readable tabular output (`--format table`, default on interactive TTYs).
    #[default]
    Table,
    /// Line-oriented plain text suited for shell pipelines (`--format plain`).
    Plain,
    /// Pretty-printed JSON payload (`--format json`).
    Json,
}

/// Structured output rendering contract for [`CliAction`](crate::CliAction) results
/// (**RFC-0002 §5.1**).
///
/// Implementing types must also implement [`Serialize`] so JSON formatting works
/// out of the box via [`CliOutput::write_json`].
pub trait CliOutput: Serialize {
    /// Renders human-readable tabular output when `--format table` is active.
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()>;

    /// Renders line-oriented plain text for shell piping (`awk`, `grep`, `xargs`).
    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()>;

    /// Renders pretty-printed JSON (`serde_json::to_writer_pretty`) when
    /// `--format json` is active.
    fn write_json(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        serde_json::to_writer_pretty(&mut *writer, self)?;
        writeln!(writer)
    }

    /// Dispatches rendering to [`CliOutput::write_table`], [`CliOutput::write_plain`],
    /// or [`CliOutput::write_json`] according to `format`.
    fn write_format(&self, format: OutputFormat, writer: &mut dyn io::Write) -> io::Result<()> {
        match format {
            OutputFormat::Table => self.write_table(writer),
            OutputFormat::Plain => self.write_plain(writer),
            OutputFormat::Json => self.write_json(writer),
        }
    }
}

/// Unit outputs produce no text for table/plain formats and `null` for JSON.
impl CliOutput for () {
    fn write_table(&self, _writer: &mut dyn io::Write) -> io::Result<()> {
        Ok(())
    }

    fn write_plain(&self, _writer: &mut dyn io::Write) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct SampleRow {
        name: String,
        active: bool,
    }

    impl CliOutput for SampleRow {
        fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "NAME\tACTIVE")?;
            writeln!(writer, "{}\t{}", self.name, self.active)
        }

        fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "{}\t{}", self.name, self.active)
        }
    }

    #[test]
    fn cli_output_dispatches_all_formats() {
        let row = SampleRow {
            name: "work".to_owned(),
            active: true,
        };

        let mut table = Vec::new();
        row.write_format(OutputFormat::Table, &mut table)
            .expect("write table");
        assert_eq!(
            String::from_utf8(table).expect("utf8"),
            "NAME\tACTIVE\nwork\ttrue\n"
        );

        let mut plain = Vec::new();
        row.write_format(OutputFormat::Plain, &mut plain)
            .expect("write plain");
        assert_eq!(String::from_utf8(plain).expect("utf8"), "work\ttrue\n");

        let mut json = Vec::new();
        row.write_format(OutputFormat::Json, &mut json)
            .expect("write json");
        let parsed: serde_json::Value =
            serde_json::from_slice(&json).expect("valid pretty JSON payload");
        assert_eq!(parsed["name"], "work");
        assert_eq!(parsed["active"], true);
    }

    #[test]
    fn unit_cli_output_behaves_cleanly() {
        let mut buf = Vec::new();
        ().write_format(OutputFormat::Table, &mut buf)
            .expect("unit table");
        ().write_format(OutputFormat::Plain, &mut buf)
            .expect("unit plain");
        assert!(buf.is_empty());

        ().write_format(OutputFormat::Json, &mut buf)
            .expect("unit json");
        assert_eq!(String::from_utf8(buf).expect("utf8"), "null\n");
    }
}
