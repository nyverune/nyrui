//! Structured CLI output formatting and TTY-aware degradation (**RFC-0002 §5.1**).
//!
//! Actions exposed on the command line never print directly to `stdout`. Instead,
//! their [`Action::Output`](nyrui_core::action::Action::Output) implements [`CliOutput`]
//! so the CLI adapter can render results deterministically as:
//! - Human-readable tabular text ([`OutputFormat::Table`]),
//! - Pipe-friendly plain lines ([`OutputFormat::Plain`]), or
//! - Pretty-printed JSON ([`OutputFormat::Json`]).
//!
//! [`OutputFormatter`] coordinates `--format` / `--quiet` options with automatic TTY
//! detection ([`std::io::IsTerminal`]): when `stdout` is piped (`!stdout().is_terminal()`)
//! and `--format` was not explicitly provided, output degrades automatically to
//! [`OutputFormat::Plain`] and strips ANSI escape sequences via [`AnsiStripWriter`].

use crate::registry::GlobalOptions;
use serde::Serialize;
use std::fmt;
use std::io::{self, IsTerminal, Write};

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

impl OutputFormat {
    /// Resolves the effective [`OutputFormat`] given an optional explicit `--format` flag
    /// and whether the destination stream is an interactive terminal (**RFC-0002 §5.1**).
    ///
    /// - If `explicit` is `Some(format)`, that explicit selection is always honored.
    /// - If `explicit` is `None` and `is_terminal` is `true`, defaults to [`Self::Table`].
    /// - If `explicit` is `None` and `is_terminal` is `false` (piped or redirected),
    ///   degrades to [`Self::Plain`].
    #[inline]
    #[must_use]
    pub const fn resolve(explicit: Option<Self>, is_terminal: bool) -> Self {
        match explicit {
            Some(format) => format,
            None if is_terminal => Self::Table,
            None => Self::Plain,
        }
    }

    /// Resolves the effective [`OutputFormat`] by inspecting
    /// [`std::io::stdout().is_terminal()`](std::io::IsTerminal::is_terminal)
    /// (**RFC-0002 §5.1**).
    #[inline]
    #[must_use]
    pub fn resolve_for_stdout(explicit: Option<Self>) -> Self {
        Self::resolve(explicit, io::stdout().is_terminal())
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table => f.write_str("table"),
            Self::Plain => f.write_str("plain"),
            Self::Json => f.write_str("json"),
        }
    }
}

/// Structured output rendering contract for [`CliAction`](crate::CliAction) results
/// (**RFC-0002 §5.1**).
///
/// Implementing types must also implement [`Serialize`] so JSON formatting works out of
/// the box via [`CliOutput::write_json`].
///
/// # Example
///
/// ```rust
/// use nyrui_cli::{CliOutput, OutputFormat};
/// use serde::Serialize;
/// use std::io;
///
/// #[derive(Serialize)]
/// struct Identity {
///     name: String,
///     provider: String,
/// }
///
/// impl CliOutput for Identity {
///     fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(writer, "NAME\tPROVIDER")?;
///         writeln!(writer, "{}\t{}", self.name, self.provider)
///     }
///
///     fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
///         writeln!(writer, "{}\t{}", self.name, self.provider)
///     }
/// }
///
/// let item = Identity {
///     name: "work".to_owned(),
///     provider: "github".to_owned(),
/// };
///
/// let mut buf = Vec::new();
/// item.write_format(OutputFormat::Plain, &mut buf).expect("write plain");
/// assert_eq!(String::from_utf8(buf).expect("utf8"), "work\tgithub\n");
/// ```
pub trait CliOutput: Serialize {
    /// Renders human-readable tabular output when `--format table` is active.
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()>;

    /// Renders line-oriented plain text for shell piping (`awk`, `grep`, `xargs`).
    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()>;

    /// Renders pretty-printed JSON (`serde_json::to_writer_pretty`) followed by a trailing
    /// newline when `--format json` is active.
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

impl CliOutput for str {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{self}")
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        writeln!(writer, "{self}")
    }
}

impl CliOutput for String {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        self.as_str().write_table(writer)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        self.as_str().write_plain(writer)
    }
}

impl<T: CliOutput + ?Sized> CliOutput for &T {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_table(writer)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_plain(writer)
    }

    fn write_json(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_json(writer)
    }
}

impl<T: CliOutput + ?Sized> CliOutput for Box<T> {
    fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_table(writer)
    }

    fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_plain(writer)
    }

    fn write_json(&self, writer: &mut dyn io::Write) -> io::Result<()> {
        (**self).write_json(writer)
    }
}

/// TTY-aware CLI output formatter coordinating [`OutputFormat`] resolution, `--quiet`
/// suppression, and ANSI stripping for non-interactive pipes (**RFC-0002 §5.1**).
///
/// # Degradation Rules
///
/// - When `quiet` is `true`, no output is written.
/// - When `--format` was not explicitly passed and the output stream is not a TTY
///   (`is_terminal == false`), the format degrades automatically to [`OutputFormat::Plain`].
/// - In [`OutputFormat::Plain`], or in [`OutputFormat::Table`] when `!is_terminal`, ANSI
///   escape sequences are stripped via [`AnsiStripWriter`] so shell pipelines receive clean
///   text.
/// - In [`OutputFormat::Json`], pretty-printed JSON is written verbatim.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct OutputFormatter {
    format: OutputFormat,
    quiet: bool,
    is_terminal: bool,
}

impl OutputFormatter {
    /// Creates an [`OutputFormatter`] from [`GlobalOptions`] and an explicit `is_terminal`
    /// flag (useful for deterministic headless testing with in-memory buffers).
    #[inline]
    #[must_use]
    pub const fn from_global(options: GlobalOptions, is_terminal: bool) -> Self {
        Self {
            format: OutputFormat::resolve(options.format, is_terminal),
            quiet: options.quiet,
            is_terminal,
        }
    }

    /// Creates an [`OutputFormatter`] from [`GlobalOptions`], automatically detecting
    /// whether `stdout` is an interactive terminal via
    /// [`std::io::stdout().is_terminal()`](std::io::IsTerminal::is_terminal).
    #[inline]
    #[must_use]
    pub fn for_stdout(options: GlobalOptions) -> Self {
        Self::from_global(options, io::stdout().is_terminal())
    }

    /// Creates an [`OutputFormatter`] configured for an explicit [`OutputFormat`]
    /// targeting an interactive terminal (`quiet = false`, `is_terminal = true`).
    #[inline]
    #[must_use]
    pub const fn new(format: OutputFormat) -> Self {
        Self {
            format,
            quiet: false,
            is_terminal: true,
        }
    }

    /// Enables or disables `--quiet` output suppression.
    #[inline]
    #[must_use]
    pub const fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Sets whether the target writer should be treated as an interactive terminal.
    #[inline]
    #[must_use]
    pub const fn with_terminal(mut self, is_terminal: bool) -> Self {
        self.is_terminal = is_terminal;
        self
    }

    /// Returns the resolved [`OutputFormat`] that will be rendered.
    #[inline]
    #[must_use]
    pub const fn format(&self) -> OutputFormat {
        self.format
    }

    /// Returns `true` if `--quiet` suppression is active.
    #[inline]
    #[must_use]
    pub const fn is_quiet(&self) -> bool {
        self.quiet
    }

    /// Returns `true` if the target stream is treated as an interactive terminal.
    #[inline]
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        self.is_terminal
    }

    /// Returns `true` if ANSI escape sequences are preserved in rendered output
    /// (interactive TTY in [`OutputFormat::Table`] mode).
    #[inline]
    #[must_use]
    pub const fn preserves_ansi(&self) -> bool {
        self.is_terminal && matches!(self.format, OutputFormat::Table)
    }

    /// Renders `output` into `writer` honoring the resolved [`OutputFormat`], `--quiet`
    /// suppression, and non-TTY ANSI stripping.
    pub fn write_output<T: CliOutput + ?Sized>(
        &self,
        output: &T,
        writer: &mut dyn io::Write,
    ) -> io::Result<()> {
        if self.quiet {
            return Ok(());
        }

        match self.format {
            OutputFormat::Json => output.write_json(writer),
            OutputFormat::Table if self.is_terminal => output.write_table(writer),
            OutputFormat::Table => {
                let mut stripped = AnsiStripWriter::new(writer);
                output.write_table(&mut stripped)?;
                stripped.flush()
            }
            OutputFormat::Plain => {
                let mut stripped = AnsiStripWriter::new(writer);
                output.write_plain(&mut stripped)?;
                stripped.flush()
            }
        }
    }

    /// Renders `output` into an in-memory UTF-8 [`String`].
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if writing fails or if the formatted bytes are not valid
    /// UTF-8.
    pub fn render_to_string<T: CliOutput + ?Sized>(&self, output: &T) -> io::Result<String> {
        let mut buf = Vec::new();
        self.write_output(output, &mut buf)?;
        String::from_utf8(buf).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Renders `output` directly to locked standard output (`std::io::stdout()`).
    pub fn write_to_stdout<T: CliOutput + ?Sized>(&self, output: &T) -> io::Result<()> {
        let mut stdout = io::stdout().lock();
        self.write_output(output, &mut stdout)
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum AnsiState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
}

/// Streaming [`io::Write`] adapter that strips ANSI escape sequences (CSI, OSC, and
/// two-byte `ESC` sequences) before forwarding clean bytes to an inner writer.
///
/// Handles escape sequences split arbitrarily across multiple [`io::Write::write`] calls
/// without buffering plain text or using `unsafe`.
#[derive(Debug)]
pub struct AnsiStripWriter<W> {
    inner: W,
    state: AnsiState,
}

impl<W> AnsiStripWriter<W> {
    /// Wraps `inner` in an [`AnsiStripWriter`].
    #[inline]
    #[must_use]
    pub const fn new(inner: W) -> Self {
        Self {
            inner,
            state: AnsiState::Ground,
        }
    }

    /// Consumes this adapter and returns the underlying writer.
    #[inline]
    #[must_use]
    pub fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: io::Write> io::Write for AnsiStripWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Fast path: when starting in Ground with no ESC byte, forward the entire slice.
        if self.state == AnsiState::Ground && !buf.contains(&0x1B) {
            self.inner.write_all(buf)?;
            return Ok(buf.len());
        }

        let mut clean_start: Option<usize> = None;

        for (idx, &byte) in buf.iter().enumerate() {
            match self.state {
                AnsiState::Ground => {
                    if byte == 0x1B {
                        if let Some(start) = clean_start.take() {
                            self.inner.write_all(&buf[start..idx])?;
                        }
                        self.state = AnsiState::Escape;
                    } else if clean_start.is_none() {
                        clean_start = Some(idx);
                    }
                }
                AnsiState::Escape => match byte {
                    b'[' => self.state = AnsiState::Csi,
                    b']' => self.state = AnsiState::Osc,
                    _ => self.state = AnsiState::Ground,
                },
                AnsiState::Csi => {
                    if (0x40..=0x7E).contains(&byte) {
                        self.state = AnsiState::Ground;
                    }
                }
                AnsiState::Osc => match byte {
                    0x07 => self.state = AnsiState::Ground,
                    0x1B => self.state = AnsiState::OscEscape,
                    _ => {}
                },
                AnsiState::OscEscape => match byte {
                    b'\\' => self.state = AnsiState::Ground,
                    0x1B => {}
                    _ => self.state = AnsiState::Osc,
                },
            }
        }

        if let Some(start) = clean_start {
            self.inner.write_all(&buf[start..])?;
        }

        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct StyledRow {
        name: String,
        status: String,
        active: bool,
    }

    impl CliOutput for StyledRow {
        fn write_table(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "\x1b[1mNAME\tSTATUS\tACTIVE\x1b[0m")?;
            writeln!(
                writer,
                "\x1b[32m{}\x1b[0m\t{}\t{}",
                self.name, self.status, self.active
            )
        }

        fn write_plain(&self, writer: &mut dyn io::Write) -> io::Result<()> {
            writeln!(writer, "{}\t{}\t{}", self.name, self.status, self.active)
        }
    }

    #[test]
    fn output_format_display_and_resolution() {
        assert_eq!(OutputFormat::Table.to_string(), "table");
        assert_eq!(OutputFormat::Plain.to_string(), "plain");
        assert_eq!(OutputFormat::Json.to_string(), "json");
        assert_eq!(OutputFormat::default(), OutputFormat::Table);

        assert_eq!(OutputFormat::resolve(None, true), OutputFormat::Table);
        assert_eq!(OutputFormat::resolve(None, false), OutputFormat::Plain);
        assert_eq!(
            OutputFormat::resolve(Some(OutputFormat::Table), false),
            OutputFormat::Table
        );
        assert_eq!(
            OutputFormat::resolve(Some(OutputFormat::Plain), true),
            OutputFormat::Plain
        );
        assert_eq!(
            OutputFormat::resolve(Some(OutputFormat::Json), false),
            OutputFormat::Json
        );
        assert_eq!(
            OutputFormat::resolve_for_stdout(Some(OutputFormat::Json)),
            OutputFormat::Json
        );
    }

    #[test]
    fn cli_output_writes_table_plain_and_json_into_vec_buffer() {
        let row = StyledRow {
            name: "work".to_owned(),
            status: "ready".to_owned(),
            active: true,
        };

        let mut table_buf = Vec::new();
        row.write_format(OutputFormat::Table, &mut table_buf)
            .expect("write table");
        assert_eq!(
            String::from_utf8(table_buf).expect("utf8"),
            "\x1b[1mNAME\tSTATUS\tACTIVE\x1b[0m\n\x1b[32mwork\x1b[0m\tready\ttrue\n"
        );

        let mut plain_buf = Vec::new();
        row.write_format(OutputFormat::Plain, &mut plain_buf)
            .expect("write plain");
        assert_eq!(
            String::from_utf8(plain_buf).expect("utf8"),
            "work\tready\ttrue\n"
        );

        let mut json_buf = Vec::new();
        row.write_format(OutputFormat::Json, &mut json_buf)
            .expect("write json");
        let json_str = String::from_utf8(json_buf).expect("utf8");
        assert!(json_str.ends_with('\n'));
        let parsed: serde_json::Value =
            serde_json::from_str(&json_str).expect("valid pretty JSON payload");
        assert_eq!(parsed["name"], "work");
        assert_eq!(parsed["status"], "ready");
        assert_eq!(parsed["active"], true);
    }

    #[test]
    fn formatter_tty_preserves_table_and_piped_degrades_to_plain() {
        let row = StyledRow {
            name: "work".to_owned(),
            status: "ready".to_owned(),
            active: true,
        };

        // Interactive TTY with no explicit `--format` -> Table with ANSI preserved.
        let tty_fmt = OutputFormatter::from_global(GlobalOptions::default(), true);
        assert_eq!(tty_fmt.format(), OutputFormat::Table);
        assert!(tty_fmt.preserves_ansi());
        let mut tty_buf = Vec::new();
        tty_fmt
            .write_output(&row, &mut tty_buf)
            .expect("write tty table");
        assert_eq!(
            String::from_utf8(tty_buf).expect("utf8"),
            "\x1b[1mNAME\tSTATUS\tACTIVE\x1b[0m\n\x1b[32mwork\x1b[0m\tready\ttrue\n"
        );

        // Piped stdout (`is_terminal == false`) with no explicit `--format` -> Plain, no ANSI.
        let piped_fmt = OutputFormatter::from_global(GlobalOptions::default(), false);
        assert_eq!(piped_fmt.format(), OutputFormat::Plain);
        assert!(!piped_fmt.preserves_ansi());
        let mut piped_buf = Vec::new();
        piped_fmt
            .write_output(&row, &mut piped_buf)
            .expect("write piped plain");
        assert_eq!(
            String::from_utf8(piped_buf).expect("utf8"),
            "work\tready\ttrue\n"
        );

        // Explicit `--format table` on piped stdout keeps table layout but strips ANSI escapes.
        let explicit_piped_table = OutputFormatter::from_global(
            GlobalOptions {
                format: Some(OutputFormat::Table),
                quiet: false,
            },
            false,
        );
        assert_eq!(explicit_piped_table.format(), OutputFormat::Table);
        assert!(!explicit_piped_table.preserves_ansi());
        let mut stripped_table = Vec::new();
        explicit_piped_table
            .write_output(&row, &mut stripped_table)
            .expect("write stripped table");
        assert_eq!(
            String::from_utf8(stripped_table).expect("utf8"),
            "NAME\tSTATUS\tACTIVE\nwork\tready\ttrue\n"
        );

        // Explicit `--format json` on piped stdout emits valid pretty JSON.
        let explicit_json = OutputFormatter::from_global(
            GlobalOptions {
                format: Some(OutputFormat::Json),
                quiet: false,
            },
            false,
        );
        let rendered_json = explicit_json
            .render_to_string(&row)
            .expect("render json string");
        let parsed: serde_json::Value =
            serde_json::from_str(&rendered_json).expect("valid pretty JSON");
        assert_eq!(parsed["name"], "work");
    }

    #[test]
    fn formatter_quiet_mode_suppresses_all_formats() {
        let row = StyledRow {
            name: "work".to_owned(),
            status: "ready".to_owned(),
            active: true,
        };

        for format in [OutputFormat::Table, OutputFormat::Plain, OutputFormat::Json] {
            let formatter = OutputFormatter::new(format).with_quiet(true);
            assert!(formatter.is_quiet());
            let mut buf = Vec::new();
            formatter
                .write_output(&row, &mut buf)
                .expect("quiet write succeeds");
            assert!(buf.is_empty(), "quiet mode must emit nothing for {format}");
        }
    }

    #[test]
    fn ansi_strip_writer_handles_csi_osc_and_chunked_sequences() {
        let mut writer = AnsiStripWriter::new(Vec::new());
        // Split CSI sequence across writes + OSC hyperlink terminated by BEL and ST.
        writer.write_all(b"\x1b[1;3").expect("chunk 1");
        writer.write_all(b"2mhello\x1b[0m ").expect("chunk 2");
        writer
            .write_all(b"\x1b]8;;https://example.com\x07link\x1b]8;;\x1b\\!")
            .expect("chunk 3");
        writer.flush().expect("flush");

        let output = String::from_utf8(writer.into_inner()).expect("utf8");
        assert_eq!(output, "hello link!");
    }

    #[test]
    fn primitive_and_wrapper_cli_output_implementations() {
        let mut buf = Vec::new();
        ().write_format(OutputFormat::Table, &mut buf)
            .expect("unit table");
        ().write_format(OutputFormat::Plain, &mut buf)
            .expect("unit plain");
        assert!(buf.is_empty());

        ().write_format(OutputFormat::Json, &mut buf)
            .expect("unit json");
        assert_eq!(String::from_utf8(buf).expect("utf8"), "null\n");

        let msg = String::from("activated work");
        let formatter = OutputFormatter::new(OutputFormat::Plain);
        assert_eq!(
            formatter.render_to_string(&msg).expect("string plain"),
            "activated work\n"
        );
        assert_eq!(
            OutputFormatter::new(OutputFormat::Json)
                .render_to_string(&Box::new(msg))
                .expect("boxed string json"),
            "\"activated work\"\n"
        );
    }
}
