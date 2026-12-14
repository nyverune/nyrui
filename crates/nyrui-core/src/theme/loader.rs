//! TOML theme deserialization, serialization, and hex/ANSI color string parsing
//! (**RFC-0001 §11.1**).
//!
//! Supports both the canonical Nyrui theme schema (`[palette]`, `[borders]`, `[components]`)
//! and the Nyverune brand token format (`[theme]` + `[colors]`). Every field is optional and
//! merges cleanly over the selected base preset (`"dark"` or `"light"`, defaulting to `"dark"`).

use super::{ASCII_BORDER, BorderSet, ColorCapability, ComponentStyles, SemanticPalette, Theme};

use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

/// Error returned when parsing a color token string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorParseError {
    /// The input color string was empty or whitespace-only.
    Empty,
    /// A `#`-prefixed hexadecimal color had invalid length or non-hex digits.
    InvalidHex(String),
    /// An `rgb(r, g, b)` color expression could not be parsed into three `u8` channels.
    InvalidRgb(String),
    /// An indexed 256-color value was out of `0..=255` range or malformed.
    InvalidIndexed(String),
    /// The color name did not match any supported named ANSI color.
    UnknownColor(String),
}

impl fmt::Display for ColorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "color string cannot be empty"),
            Self::InvalidHex(s) => {
                write!(f, "invalid hex color `{s}` (expected #RRGGBB or #RGB)")
            }
            Self::InvalidRgb(s) => {
                write!(f, "invalid rgb(...) color `{s}` (expected rgb(r, g, b))")
            }
            Self::InvalidIndexed(s) => {
                write!(f, "invalid ANSI 256 color index `{s}` (expected 0..=255)")
            }
            Self::UnknownColor(s) => write!(f, "unknown named color `{s}`"),
        }
    }
}

impl std::error::Error for ColorParseError {}

/// Error returned when loading or deserializing a [`Theme`] from TOML.
#[derive(Debug)]
pub enum ThemeLoadError {
    /// Failed to read a TOML theme file from disk.
    Io(std::io::Error),
    /// Failed to parse TOML syntax or deserialize the theme schema.
    Toml(toml::de::Error),
    /// A color value in the TOML document was invalid.
    InvalidColor {
        /// Dotted TOML field path where the error occurred (e.g. `palette.accent`).
        field: String,
        /// Underlying color parsing error.
        source: ColorParseError,
    },
    /// The base theme variant was neither `"dark"` nor `"light"`.
    InvalidVariant(String),
    /// A border preset name was unrecognized.
    InvalidBorderStyle(String),
    /// A text modifier name inside `[components]` was unrecognized.
    InvalidModifier {
        /// Dotted TOML field path where the error occurred.
        field: String,
        /// The unrecognized modifier string.
        value: String,
    },
}

impl fmt::Display for ThemeLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "failed to read theme file: {err}"),
            Self::Toml(err) => write!(f, "failed to parse theme TOML: {err}"),
            Self::InvalidColor { field, source } => {
                write!(f, "invalid color for `{field}`: {source}")
            }
            Self::InvalidVariant(v) => {
                write!(
                    f,
                    "invalid theme variant `{v}` (expected `dark` or `light`)"
                )
            }
            Self::InvalidBorderStyle(b) => write!(
                f,
                "invalid border style `{b}` (expected `rounded`, `plain`, `double`, `thick`, or `ascii`)"
            ),
            Self::InvalidModifier { field, value } => {
                write!(f, "invalid style modifier `{value}` in `{field}`")
            }
        }
    }
}

impl std::error::Error for ThemeLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Toml(err) => Some(err),
            Self::InvalidColor { source, .. } => Some(source),
            Self::InvalidVariant(_)
            | Self::InvalidBorderStyle(_)
            | Self::InvalidModifier { .. } => None,
        }
    }
}

impl From<std::io::Error> for ThemeLoadError {
    #[inline]
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<toml::de::Error> for ThemeLoadError {
    #[inline]
    fn from(err: toml::de::Error) -> Self {
        Self::Toml(err)
    }
}

/// Parses a color string into a Ratatui [`Color`].
///
/// Supported formats (case-insensitive, leading/trailing whitespace ignored):
/// - **24-bit hex**: `#RRGGBB` (e.g. `"#A855F7"`) and 3-digit shorthand `#RGB` (e.g. `"#f0a"`)
/// - **RGB functional**: `rgb(r, g, b)` (e.g. `"rgb(168, 85, 247)"`)
/// - **Named ANSI 16**: `reset`/`default`, `black`, `red`, `green`, `yellow`, `blue`,
///   `magenta`/`purple`, `cyan`, `gray`/`grey`, `dark_gray`/`bright_black`,
///   `light_red`/`bright_red`, `light_green`/`bright_green`, `light_yellow`/`bright_yellow`,
///   `light_blue`/`bright_blue`, `light_magenta`/`bright_magenta`,
///   `light_cyan`/`bright_cyan`, `white`/`bright_white` (hyphenated and spaceless spellings
///   such as `light-cyan` or `darkgray` are also accepted)
/// - **Indexed ANSI 256**: `indexed(N)`, `ansi256(N)`, `color256(N)`, or bare `0..=255` integer
pub fn parse_color(input: &str) -> Result<Color, ColorParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ColorParseError::Empty);
    }

    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex_color(hex, trimmed);
    }

    let lower = trimmed.to_ascii_lowercase();

    if let Some(inner) = lower.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        return parse_rgb_fn(inner, trimmed);
    }

    if let Some(inner) = lower
        .strip_prefix("indexed(")
        .or_else(|| lower.strip_prefix("ansi256("))
        .or_else(|| lower.strip_prefix("color256("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let idx = inner
            .trim()
            .parse::<u8>()
            .map_err(|_| ColorParseError::InvalidIndexed(trimmed.to_string()))?;
        return Ok(Color::Indexed(idx));
    }

    if lower.bytes().all(|b| b.is_ascii_digit()) {
        let idx = lower
            .parse::<u8>()
            .map_err(|_| ColorParseError::InvalidIndexed(trimmed.to_string()))?;
        return Ok(Color::Indexed(idx));
    }

    let normalized: String = lower
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect();

    match normalized.as_str() {
        "reset" | "default" => Ok(Color::Reset),
        "black" => Ok(Color::Black),
        "red" => Ok(Color::Red),
        "green" => Ok(Color::Green),
        "yellow" => Ok(Color::Yellow),
        "blue" => Ok(Color::Blue),
        "magenta" | "purple" => Ok(Color::Magenta),
        "cyan" => Ok(Color::Cyan),
        "gray" | "grey" => Ok(Color::Gray),
        "dark_gray" | "darkgray" | "dark_grey" | "darkgrey" | "bright_black" | "brightblack" => {
            Ok(Color::DarkGray)
        }
        "light_red" | "lightred" | "bright_red" | "brightred" => Ok(Color::LightRed),
        "light_green" | "lightgreen" | "bright_green" | "brightgreen" => Ok(Color::LightGreen),
        "light_yellow" | "lightyellow" | "bright_yellow" | "brightyellow" => Ok(Color::LightYellow),
        "light_blue" | "lightblue" | "bright_blue" | "brightblue" => Ok(Color::LightBlue),
        "light_magenta" | "lightmagenta" | "bright_magenta" | "brightmagenta" | "light_purple"
        | "bright_purple" => Ok(Color::LightMagenta),
        "light_cyan" | "lightcyan" | "bright_cyan" | "brightcyan" => Ok(Color::LightCyan),
        "white" | "bright_white" | "brightwhite" => Ok(Color::White),
        _ => Err(ColorParseError::UnknownColor(trimmed.to_string())),
    }
}

fn parse_hex_color(hex: &str, original: &str) -> Result<Color, ColorParseError> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ColorParseError::InvalidHex(original.to_string()));
    }

    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?;
            Ok(Color::Rgb(r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?
                * 17;
            let g = u8::from_str_radix(&hex[1..2], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?
                * 17;
            let b = u8::from_str_radix(&hex[2..3], 16)
                .map_err(|_| ColorParseError::InvalidHex(original.to_string()))?
                * 17;
            Ok(Color::Rgb(r, g, b))
        }
        _ => Err(ColorParseError::InvalidHex(original.to_string())),
    }
}

fn parse_rgb_fn(inner: &str, original: &str) -> Result<Color, ColorParseError> {
    let mut parts = inner.split(',');
    let r_str = parts
        .next()
        .ok_or_else(|| ColorParseError::InvalidRgb(original.to_string()))?;
    let g_str = parts
        .next()
        .ok_or_else(|| ColorParseError::InvalidRgb(original.to_string()))?;
    let b_str = parts
        .next()
        .ok_or_else(|| ColorParseError::InvalidRgb(original.to_string()))?;
    if parts.next().is_some() {
        return Err(ColorParseError::InvalidRgb(original.to_string()));
    }

    let r = r_str
        .trim()
        .parse::<u8>()
        .map_err(|_| ColorParseError::InvalidRgb(original.to_string()))?;
    let g = g_str
        .trim()
        .parse::<u8>()
        .map_err(|_| ColorParseError::InvalidRgb(original.to_string()))?;
    let b = b_str
        .trim()
        .parse::<u8>()
        .map_err(|_| ColorParseError::InvalidRgb(original.to_string()))?;
    Ok(Color::Rgb(r, g, b))
}

/// Formats a Ratatui [`Color`] into a canonical string accepted by [`parse_color`].
#[must_use]
pub fn format_color(color: Color) -> String {
    match color {
        Color::Reset => "reset".to_string(),
        Color::Black => "black".to_string(),
        Color::Red => "red".to_string(),
        Color::Green => "green".to_string(),
        Color::Yellow => "yellow".to_string(),
        Color::Blue => "blue".to_string(),
        Color::Magenta => "magenta".to_string(),
        Color::Cyan => "cyan".to_string(),
        Color::Gray => "gray".to_string(),
        Color::DarkGray => "dark_gray".to_string(),
        Color::LightRed => "light_red".to_string(),
        Color::LightGreen => "light_green".to_string(),
        Color::LightYellow => "light_yellow".to_string(),
        Color::LightBlue => "light_blue".to_string(),
        Color::LightMagenta => "light_magenta".to_string(),
        Color::LightCyan => "light_cyan".to_string(),
        Color::White => "white".to_string(),
        Color::Rgb(r, g, b) => format!("#{r:02X}{g:02X}{b:02X}"),
        Color::Indexed(idx) => format!("indexed({idx})"),
    }
}

// ---------------------------------------------------------------------------
// Serde TOML intermediate representation
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(untagged)]
enum TomlColor {
    Str(String),
    Indexed(u8),
    Rgb([u8; 3]),
}

impl TomlColor {
    fn into_color(self, field: &str) -> Result<Color, ThemeLoadError> {
        match self {
            Self::Str(s) => parse_color(&s).map_err(|source| ThemeLoadError::InvalidColor {
                field: field.to_string(),
                source,
            }),
            Self::Indexed(idx) => Ok(Color::Indexed(idx)),
            Self::Rgb([r, g, b]) => Ok(Color::Rgb(r, g, b)),
        }
    }
}

#[derive(Deserialize)]
struct TomlThemeMeta {
    variant: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TomlBorders {
    Preset(String),
    Table {
        normal: Option<String>,
        focused: Option<String>,
        modal: Option<String>,
    },
}

#[derive(Deserialize)]
struct TomlPalette {
    #[serde(alias = "background")]
    bg_primary: Option<TomlColor>,
    #[serde(alias = "surface")]
    bg_surface: Option<TomlColor>,
    #[serde(alias = "surface_muted")]
    bg_elevated: Option<TomlColor>,
    #[serde(alias = "foreground")]
    fg_primary: Option<TomlColor>,
    #[serde(alias = "muted")]
    fg_muted: Option<TomlColor>,
    accent: Option<TomlColor>,
    selection: Option<TomlColor>,
    border: Option<TomlColor>,
    #[serde(alias = "primary")]
    border_focused: Option<TomlColor>,
    success: Option<TomlColor>,
    warning: Option<TomlColor>,
    #[serde(alias = "error")]
    danger: Option<TomlColor>,
    info: Option<TomlColor>,
}

#[derive(Deserialize)]
struct TomlStyle {
    fg: Option<TomlColor>,
    bg: Option<TomlColor>,
    modifiers: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct TomlComponentStyles {
    text: Option<TomlStyle>,
    heading: Option<TomlStyle>,
    muted: Option<TomlStyle>,
    primary_bg: Option<TomlStyle>,
    surface: Option<TomlStyle>,
    elevated: Option<TomlStyle>,
    border: Option<TomlStyle>,
    border_focused: Option<TomlStyle>,
    selection: Option<TomlStyle>,
    button_primary: Option<TomlStyle>,
    button_secondary: Option<TomlStyle>,
    button_ghost: Option<TomlStyle>,
    button_danger: Option<TomlStyle>,
    button_disabled: Option<TomlStyle>,
    button_focused: Option<TomlStyle>,
    input: Option<TomlStyle>,
    input_focused: Option<TomlStyle>,
    input_placeholder: Option<TomlStyle>,
    input_disabled: Option<TomlStyle>,
    input_error: Option<TomlStyle>,
    badge_success: Option<TomlStyle>,
    badge_warning: Option<TomlStyle>,
    badge_danger: Option<TomlStyle>,
    badge_info: Option<TomlStyle>,
    table_header: Option<TomlStyle>,
    table_row: Option<TomlStyle>,
    table_row_alt: Option<TomlStyle>,
    table_row_selected: Option<TomlStyle>,
    modal: Option<TomlStyle>,
    modal_title: Option<TomlStyle>,
    modal_backdrop: Option<TomlStyle>,
}

#[derive(Deserialize)]
struct TomlThemeDoc {
    variant: Option<String>,
    theme: Option<TomlThemeMeta>,
    colors: Option<TomlPalette>,
    palette: Option<TomlPalette>,
    borders: Option<TomlBorders>,
    components: Option<TomlComponentStyles>,
}

fn parse_border_glyphs(name: &str) -> Result<border::Set, ThemeLoadError> {
    match name.trim().to_ascii_lowercase().as_str() {
        "rounded" => Ok(border::ROUNDED),
        "plain" => Ok(border::PLAIN),
        "double" => Ok(border::DOUBLE),
        "thick" => Ok(border::THICK),
        "ascii" => Ok(ASCII_BORDER),
        _ => Err(ThemeLoadError::InvalidBorderStyle(name.to_string())),
    }
}

fn parse_border_preset(name: &str) -> Result<BorderSet, ThemeLoadError> {
    match name.trim().to_ascii_lowercase().as_str() {
        "rounded" => Ok(BorderSet::rounded()),
        "plain" => Ok(BorderSet::plain()),
        "double" => Ok(BorderSet::double()),
        "thick" => Ok(BorderSet::thick()),
        "ascii" => Ok(BorderSet::ascii()),
        _ => Err(ThemeLoadError::InvalidBorderStyle(name.to_string())),
    }
}

fn format_border_glyphs(set: border::Set) -> &'static str {
    if set == border::ROUNDED {
        "rounded"
    } else if set == border::PLAIN {
        "plain"
    } else if set == border::DOUBLE {
        "double"
    } else if set == border::THICK {
        "thick"
    } else if set == ASCII_BORDER {
        "ascii"
    } else {
        "rounded"
    }
}

fn parse_modifier(name: &str, field: &str) -> Result<Modifier, ThemeLoadError> {
    let normalized: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect();
    match normalized.as_str() {
        "bold" => Ok(Modifier::BOLD),
        "dim" => Ok(Modifier::DIM),
        "italic" => Ok(Modifier::ITALIC),
        "underlined" | "underline" => Ok(Modifier::UNDERLINED),
        "slow_blink" => Ok(Modifier::SLOW_BLINK),
        "rapid_blink" => Ok(Modifier::RAPID_BLINK),
        "reversed" | "reverse" => Ok(Modifier::REVERSED),
        "hidden" => Ok(Modifier::HIDDEN),
        "crossed_out" | "strikethrough" => Ok(Modifier::CROSSED_OUT),
        _ => Err(ThemeLoadError::InvalidModifier {
            field: field.to_string(),
            value: name.to_string(),
        }),
    }
}

fn format_modifiers(modifier: Modifier) -> Vec<&'static str> {
    let mut out = Vec::new();
    if modifier.contains(Modifier::BOLD) {
        out.push("bold");
    }
    if modifier.contains(Modifier::DIM) {
        out.push("dim");
    }
    if modifier.contains(Modifier::ITALIC) {
        out.push("italic");
    }
    if modifier.contains(Modifier::UNDERLINED) {
        out.push("underlined");
    }
    if modifier.contains(Modifier::SLOW_BLINK) {
        out.push("slow_blink");
    }
    if modifier.contains(Modifier::RAPID_BLINK) {
        out.push("rapid_blink");
    }
    if modifier.contains(Modifier::REVERSED) {
        out.push("reversed");
    }
    if modifier.contains(Modifier::HIDDEN) {
        out.push("hidden");
    }
    if modifier.contains(Modifier::CROSSED_OUT) {
        out.push("crossed_out");
    }
    out
}

fn apply_toml_palette(
    palette: &mut SemanticPalette,
    src: TomlPalette,
    section: &str,
) -> Result<(), ThemeLoadError> {
    macro_rules! apply_token {
        ($field:ident) => {
            if let Some(val) = src.$field {
                palette.$field = val.into_color(&format!("{section}.{}", stringify!($field)))?;
            }
        };
    }

    apply_token!(bg_primary);
    apply_token!(bg_surface);
    apply_token!(bg_elevated);
    apply_token!(fg_primary);
    apply_token!(fg_muted);
    apply_token!(accent);
    apply_token!(selection);
    apply_token!(border);
    apply_token!(border_focused);
    apply_token!(success);
    apply_token!(warning);
    apply_token!(danger);
    apply_token!(info);
    Ok(())
}

fn apply_toml_style(target: &mut Style, src: TomlStyle, field: &str) -> Result<(), ThemeLoadError> {
    if let Some(fg) = src.fg {
        target.fg = Some(fg.into_color(&format!("{field}.fg"))?);
    }
    if let Some(bg) = src.bg {
        target.bg = Some(bg.into_color(&format!("{field}.bg"))?);
    }
    if let Some(mods) = src.modifiers {
        let mut combined = Modifier::empty();
        for m in mods {
            combined |= parse_modifier(&m, &format!("{field}.modifiers"))?;
        }
        target.add_modifier = combined;
    }
    Ok(())
}

fn apply_toml_components(
    components: &mut ComponentStyles,
    src: TomlComponentStyles,
) -> Result<(), ThemeLoadError> {
    macro_rules! apply_comp {
        ($field:ident) => {
            if let Some(style) = src.$field {
                apply_toml_style(
                    &mut components.$field,
                    style,
                    &format!("components.{}", stringify!($field)),
                )?;
            }
        };
    }

    apply_comp!(text);
    apply_comp!(heading);
    apply_comp!(muted);
    apply_comp!(primary_bg);
    apply_comp!(surface);
    apply_comp!(elevated);
    apply_comp!(border);
    apply_comp!(border_focused);
    apply_comp!(selection);
    apply_comp!(button_primary);
    apply_comp!(button_secondary);
    apply_comp!(button_ghost);
    apply_comp!(button_danger);
    apply_comp!(button_disabled);
    apply_comp!(button_focused);
    apply_comp!(input);
    apply_comp!(input_focused);
    apply_comp!(input_placeholder);
    apply_comp!(input_disabled);
    apply_comp!(input_error);
    apply_comp!(badge_success);
    apply_comp!(badge_warning);
    apply_comp!(badge_danger);
    apply_comp!(badge_info);
    apply_comp!(table_header);
    apply_comp!(table_row);
    apply_comp!(table_row_alt);
    apply_comp!(table_row_selected);
    apply_comp!(modal);
    apply_comp!(modal_title);
    apply_comp!(modal_backdrop);
    Ok(())
}

// ---------------------------------------------------------------------------
// Serialization helpers
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct SerializedTheme {
    palette: SerializedPalette,
    borders: SerializedBorders,
    components: SerializedComponentStyles,
}

#[derive(Serialize)]
struct SerializedPalette {
    bg_primary: String,
    bg_surface: String,
    bg_elevated: String,
    fg_primary: String,
    fg_muted: String,
    accent: String,
    selection: String,
    border: String,
    border_focused: String,
    success: String,
    warning: String,
    danger: String,
    info: String,
}

#[derive(Serialize)]
struct SerializedBorders {
    normal: &'static str,
    focused: &'static str,
    modal: &'static str,
}

#[derive(Serialize)]
struct SerializedStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bg: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modifiers: Vec<&'static str>,
}

impl SerializedStyle {
    fn from_style(style: Style) -> Self {
        Self {
            fg: style.fg.map(format_color),
            bg: style.bg.map(format_color),
            modifiers: format_modifiers(style.add_modifier),
        }
    }
}

#[derive(Serialize)]
struct SerializedComponentStyles {
    text: SerializedStyle,
    heading: SerializedStyle,
    muted: SerializedStyle,
    primary_bg: SerializedStyle,
    surface: SerializedStyle,
    elevated: SerializedStyle,
    border: SerializedStyle,
    border_focused: SerializedStyle,
    selection: SerializedStyle,
    button_primary: SerializedStyle,
    button_secondary: SerializedStyle,
    button_ghost: SerializedStyle,
    button_danger: SerializedStyle,
    button_disabled: SerializedStyle,
    button_focused: SerializedStyle,
    input: SerializedStyle,
    input_focused: SerializedStyle,
    input_placeholder: SerializedStyle,
    input_disabled: SerializedStyle,
    input_error: SerializedStyle,
    badge_success: SerializedStyle,
    badge_warning: SerializedStyle,
    badge_danger: SerializedStyle,
    badge_info: SerializedStyle,
    table_header: SerializedStyle,
    table_row: SerializedStyle,
    table_row_alt: SerializedStyle,
    table_row_selected: SerializedStyle,
    modal: SerializedStyle,
    modal_title: SerializedStyle,
    modal_backdrop: SerializedStyle,
}

impl Theme {
    /// Deserializes a [`Theme`] from a TOML string (**RFC-0001 §11.1**).
    ///
    /// Accepts both the standard Nyrui `[palette]` / `[borders]` / `[components]` schema and
    /// the Nyverune brand `[theme]` / `[colors]` token schema. Unspecified fields inherit from
    /// the base preset (`variant = "dark"` by default, or `"light"`).
    ///
    /// # Errors
    ///
    /// Returns a [`ThemeLoadError`] if the TOML syntax, variant name, border style, color
    /// token, or modifier name is invalid.
    pub fn from_toml(input: &str) -> Result<Self, ThemeLoadError> {
        let doc: TomlThemeDoc = toml::from_str(input)?;

        let variant_name = doc
            .variant
            .as_deref()
            .or_else(|| doc.theme.as_ref().and_then(|m| m.variant.as_deref()));

        let mut palette = match variant_name
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            None | Some("dark") => SemanticPalette::dark(),
            Some("light") => SemanticPalette::light(),
            Some(other) => return Err(ThemeLoadError::InvalidVariant(other.to_string())),
        };

        if let Some(colors) = doc.colors {
            apply_toml_palette(&mut palette, colors, "colors")?;
        }
        if let Some(pal) = doc.palette {
            apply_toml_palette(&mut palette, pal, "palette")?;
        }

        let borders = match doc.borders {
            None => BorderSet::rounded(),
            Some(TomlBorders::Preset(name)) => parse_border_preset(&name)?,
            Some(TomlBorders::Table {
                normal,
                focused,
                modal,
            }) => {
                let mut set = BorderSet::rounded();
                if let Some(n) = normal {
                    set.normal = parse_border_glyphs(&n)?;
                }
                if let Some(f) = focused {
                    set.focused = parse_border_glyphs(&f)?;
                }
                if let Some(m) = modal {
                    set.modal = parse_border_glyphs(&m)?;
                }
                set
            }
        };

        let mut components = ComponentStyles::from_palette(&palette);
        if let Some(comp_overrides) = doc.components {
            apply_toml_components(&mut components, comp_overrides)?;
        }

        Ok(Self {
            palette,
            borders,
            components,
        })
    }

    /// Deserializes a [`Theme`] from TOML and immediately degrades its colors to fit within
    /// the target [`ColorCapability`].
    ///
    /// # Errors
    ///
    /// Returns a [`ThemeLoadError`] if deserialization fails.
    pub fn from_toml_for(input: &str, capability: ColorCapability) -> Result<Self, ThemeLoadError> {
        Ok(Self::from_toml(input)?.resolve(capability))
    }

    /// Reads and deserializes a [`Theme`] from a TOML file on disk (**RFC-0001 §11.1**).
    ///
    /// # Errors
    ///
    /// Returns [`ThemeLoadError::Io`] if reading the file fails, or a parse error if the
    /// TOML contents are invalid.
    pub fn from_toml_file(path: impl AsRef<Path>) -> Result<Self, ThemeLoadError> {
        let content = std::fs::read_to_string(path)?;
        Self::from_toml(&content)
    }

    /// Reads and deserializes a [`Theme`] from a TOML file and degrades its colors for the
    /// specified [`ColorCapability`].
    ///
    /// # Errors
    ///
    /// Returns a [`ThemeLoadError`] if reading or parsing fails.
    pub fn from_toml_file_for(
        path: impl AsRef<Path>,
        capability: ColorCapability,
    ) -> Result<Self, ThemeLoadError> {
        Ok(Self::from_toml_file(path)?.resolve(capability))
    }

    /// Serializes this [`Theme`] into a pretty-printed TOML string that round-trips cleanly
    /// through [`Theme::from_toml`].
    ///
    /// # Errors
    ///
    /// Returns [`toml::ser::Error`] if TOML serialization fails.
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        let p = &self.palette;
        let c = &self.components;
        let serialized = SerializedTheme {
            palette: SerializedPalette {
                bg_primary: format_color(p.bg_primary),
                bg_surface: format_color(p.bg_surface),
                bg_elevated: format_color(p.bg_elevated),
                fg_primary: format_color(p.fg_primary),
                fg_muted: format_color(p.fg_muted),
                accent: format_color(p.accent),
                selection: format_color(p.selection),
                border: format_color(p.border),
                border_focused: format_color(p.border_focused),
                success: format_color(p.success),
                warning: format_color(p.warning),
                danger: format_color(p.danger),
                info: format_color(p.info),
            },
            borders: SerializedBorders {
                normal: format_border_glyphs(self.borders.normal),
                focused: format_border_glyphs(self.borders.focused),
                modal: format_border_glyphs(self.borders.modal),
            },
            components: SerializedComponentStyles {
                text: SerializedStyle::from_style(c.text),
                heading: SerializedStyle::from_style(c.heading),
                muted: SerializedStyle::from_style(c.muted),
                primary_bg: SerializedStyle::from_style(c.primary_bg),
                surface: SerializedStyle::from_style(c.surface),
                elevated: SerializedStyle::from_style(c.elevated),
                border: SerializedStyle::from_style(c.border),
                border_focused: SerializedStyle::from_style(c.border_focused),
                selection: SerializedStyle::from_style(c.selection),
                button_primary: SerializedStyle::from_style(c.button_primary),
                button_secondary: SerializedStyle::from_style(c.button_secondary),
                button_ghost: SerializedStyle::from_style(c.button_ghost),
                button_danger: SerializedStyle::from_style(c.button_danger),
                button_disabled: SerializedStyle::from_style(c.button_disabled),
                button_focused: SerializedStyle::from_style(c.button_focused),
                input: SerializedStyle::from_style(c.input),
                input_focused: SerializedStyle::from_style(c.input_focused),
                input_placeholder: SerializedStyle::from_style(c.input_placeholder),
                input_disabled: SerializedStyle::from_style(c.input_disabled),
                input_error: SerializedStyle::from_style(c.input_error),
                badge_success: SerializedStyle::from_style(c.badge_success),
                badge_warning: SerializedStyle::from_style(c.badge_warning),
                badge_danger: SerializedStyle::from_style(c.badge_danger),
                badge_info: SerializedStyle::from_style(c.badge_info),
                table_header: SerializedStyle::from_style(c.table_header),
                table_row: SerializedStyle::from_style(c.table_row),
                table_row_alt: SerializedStyle::from_style(c.table_row_alt),
                table_row_selected: SerializedStyle::from_style(c.table_row_selected),
                modal: SerializedStyle::from_style(c.modal),
                modal_title: SerializedStyle::from_style(c.modal_title),
                modal_backdrop: SerializedStyle::from_style(c.modal_backdrop),
            },
        };
        toml::to_string_pretty(&serialized)
    }
}
