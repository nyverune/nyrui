//! Terminal color capability detection and graceful RGB -> ANSI 256 -> ANSI 16 fallback
//! (**RFC-0001 §11.1**).
//!
//! Official Nyverune brand TrueColor tokens degrade to the exact calibrated ANSI 256 and
//! ANSI 16 codes defined in the Nyverune visual guidelines, while arbitrary custom
//! [`Color::Rgb`] values fall back to the perceptually nearest color in the xterm-256
//! cube/grayscale ramp or the standard 16-color ANSI palette.

use ratatui::style::{Color, Style};

/// Detected or configured terminal color depth (**RFC-0001 §11.1**).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ColorCapability {
    /// Standard 16-color ANSI palette (`Color::Black`..`Color::White`).
    Ansi16,
    /// 256-color xterm indexed palette (`Color::Indexed(0..=255)`).
    Ansi256,
    /// 24-bit TrueColor RGB (`Color::Rgb(r, g, b)`).
    #[default]
    TrueColor,
}

impl ColorCapability {
    /// Detects terminal color capability from standard environment variables
    /// (`COLORTERM`, `TERM`, and `TERM_PROGRAM`).
    #[must_use]
    pub fn detect() -> Self {
        let colorterm = std::env::var("COLORTERM").ok();
        let term = std::env::var("TERM").ok();
        let term_program = std::env::var("TERM_PROGRAM").ok();
        Self::detect_from_env(
            colorterm.as_deref(),
            term.as_deref(),
            term_program.as_deref(),
        )
    }

    /// Pure, deterministic color capability detection from explicit environment variable values.
    #[must_use]
    pub fn detect_from_env(
        colorterm: Option<&str>,
        term: Option<&str>,
        term_program: Option<&str>,
    ) -> Self {
        if let Some(ct) = colorterm {
            let ct_lower = ct.to_ascii_lowercase();
            if ct_lower.contains("truecolor") || ct_lower.contains("24bit") {
                return Self::TrueColor;
            }
        }

        if let Some(t) = term {
            let t_lower = t.to_ascii_lowercase();
            if t_lower.contains("truecolor")
                || t_lower.contains("24bit")
                || t_lower.contains("-direct")
            {
                return Self::TrueColor;
            }
        }

        if let Some(prog) = term_program {
            if matches!(
                prog.to_ascii_lowercase().as_str(),
                "iterm.app"
                    | "wezterm"
                    | "alacritty"
                    | "ghostty"
                    | "kitty"
                    | "vscode"
                    | "hyper"
                    | "rio"
                    | "warpterminal"
            ) {
                return Self::TrueColor;
            }
        }

        if let Some(t) = term {
            let t_lower = t.to_ascii_lowercase();
            if t_lower.contains("256color") || t_lower.contains("256") {
                return Self::Ansi256;
            }
        }

        Self::Ansi16
    }

    /// Degrades a [`Color`] to fit within this [`ColorCapability`].
    #[inline]
    #[must_use]
    pub const fn resolve_color(self, color: Color) -> Color {
        match self {
            Self::TrueColor => color,
            Self::Ansi256 => match color {
                Color::Rgb(r, g, b) => Color::Indexed(rgb_to_ansi256(r, g, b)),
                other => other,
            },
            Self::Ansi16 => match color {
                Color::Rgb(r, g, b) => rgb_to_ansi16(r, g, b),
                Color::Indexed(idx) => indexed_to_ansi16(idx),
                other => other,
            },
        }
    }

    /// Degrades foreground and background colors of a [`Style`] to fit within
    /// this [`ColorCapability`], preserving all text [`Modifier`](ratatui::style::Modifier)s.
    #[inline]
    #[must_use]
    pub const fn resolve_style(self, mut style: Style) -> Style {
        if let Some(fg) = style.fg {
            style.fg = Some(self.resolve_color(fg));
        }
        if let Some(bg) = style.bg {
            style.bg = Some(self.resolve_color(bg));
        }
        style
    }
}

/// Maps a 24-bit RGB triplet to an ANSI 256-color index (`0..=255`).
///
/// Official Nyverune brand RGB tokens return their exact calibrated ANSI 256 codes from the
/// Nyverune visual guidelines; all other colors resolve to the nearest entry in the xterm
/// 6×6×6 color cube (`16..=231`) or 24-step grayscale ramp (`232..=255`).
#[must_use]
pub const fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    // Official Nyverune brand calibrated ANSI 256 fallbacks
    match (r, g, b) {
        (16, 13, 22) => return 233,    // background (#100D16)
        (246, 240, 252) => return 255, // foreground (#F6F0FC)
        (24, 18, 36) => return 234,    // surface (#181224)
        (33, 24, 43) => return 235,    // surface_muted (#21182B)
        (168, 85, 247) => return 135,  // primary (#A855F7)
        (255, 92, 184) => return 205,  // secondary (#FF5CB8)
        (192, 132, 252) => return 183, // accent (#C084FC)
        (139, 130, 151) => return 245, // muted (#8B8297)
        (76, 50, 104) => return 60,    // selection (#4C3268)
        (46, 34, 66) => return 238,    // border (#2E2242)
        (255, 92, 114) => return 203,  // error (#FF5C72)
        (255, 195, 107) => return 215, // warning (#FFC36B)
        (117, 214, 163) => return 114, // success (#75D6A3)
        (114, 183, 255) => return 75,  // info (#72B7FF)
        _ => {}
    }

    // Nearest 6x6x6 xterm color cube index (16..=231)
    let ri = nearest_cube_component(r);
    let gi = nearest_cube_component(g);
    let bi = nearest_cube_component(b);
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;
    let cube_dist = color_dist_sq(
        r,
        g,
        b,
        CUBE_LEVELS[ri as usize],
        CUBE_LEVELS[gi as usize],
        CUBE_LEVELS[bi as usize],
    );

    // Nearest 24-level grayscale ramp index (232..=255)
    let avg = ((r as u32 + g as u32 + b as u32) / 3) as u8;
    let gray_step = if avg < 8 {
        0u8
    } else if avg > 238 {
        23u8
    } else {
        ((avg as u32 - 8 + 5) / 10) as u8
    };
    let gray_val = 8 + gray_step * 10;
    let gray_idx = 232 + gray_step;
    let gray_dist = color_dist_sq(r, g, b, gray_val, gray_val, gray_val);

    if gray_dist < cube_dist {
        gray_idx
    } else {
        cube_idx
    }
}

/// Maps a 24-bit RGB triplet to a standard 16-color ANSI [`Color`].
///
/// Official Nyverune brand RGB tokens return their exact calibrated ANSI 16 variants from the
/// Nyverune visual guidelines; all other colors resolve to the nearest standard ANSI 16 color.
#[must_use]
pub const fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> Color {
    // Official Nyverune brand calibrated ANSI 16 fallbacks
    match (r, g, b) {
        (16, 13, 22) | (24, 18, 36) => return Color::Black,
        (246, 240, 252) => return Color::White,
        (33, 24, 43) | (139, 130, 151) | (76, 50, 104) | (46, 34, 66) => return Color::DarkGray,
        (168, 85, 247) => return Color::Magenta,
        (255, 92, 184) => return Color::LightMagenta,
        (192, 132, 252) => return Color::LightCyan,
        (255, 92, 114) => return Color::Red,
        (255, 195, 107) => return Color::Yellow,
        (117, 214, 163) => return Color::Green,
        (114, 183, 255) => return Color::Blue,
        _ => {}
    }

    nearest_ansi16_from_rgb(r, g, b)
}

/// Maps an xterm 256-color index (`0..=255`) to its nearest 16-color ANSI [`Color`].
#[must_use]
pub const fn indexed_to_ansi16(idx: u8) -> Color {
    match idx {
        0 => Color::Black,
        1 => Color::Red,
        2 => Color::Green,
        3 => Color::Yellow,
        4 => Color::Blue,
        5 => Color::Magenta,
        6 => Color::Cyan,
        7 => Color::Gray,
        8 => Color::DarkGray,
        9 => Color::LightRed,
        10 => Color::LightGreen,
        11 => Color::LightYellow,
        12 => Color::LightBlue,
        13 => Color::LightMagenta,
        14 => Color::LightCyan,
        15 => Color::White,
        16..=231 => {
            let offset = idx - 16;
            let ri = offset / 36;
            let gi = (offset % 36) / 6;
            let bi = offset % 6;
            nearest_ansi16_from_rgb(
                CUBE_LEVELS[ri as usize],
                CUBE_LEVELS[gi as usize],
                CUBE_LEVELS[bi as usize],
            )
        }
        232..=255 => {
            let v = 8 + (idx - 232) * 10;
            nearest_ansi16_from_rgb(v, v, v)
        }
    }
}

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

const ANSI16_TABLE: [(Color, u8, u8, u8); 16] = [
    (Color::Black, 0, 0, 0),
    (Color::Red, 187, 0, 0),
    (Color::Green, 0, 187, 0),
    (Color::Yellow, 187, 187, 0),
    (Color::Blue, 0, 0, 187),
    (Color::Magenta, 187, 0, 187),
    (Color::Cyan, 0, 187, 187),
    (Color::Gray, 187, 187, 187),
    (Color::DarkGray, 85, 85, 85),
    (Color::LightRed, 255, 85, 85),
    (Color::LightGreen, 85, 255, 85),
    (Color::LightYellow, 255, 255, 85),
    (Color::LightBlue, 85, 85, 255),
    (Color::LightMagenta, 255, 85, 255),
    (Color::LightCyan, 85, 255, 255),
    (Color::White, 255, 255, 255),
];

#[inline]
const fn nearest_cube_component(v: u8) -> u8 {
    let mut best = 0u8;
    let mut best_diff = u8::MAX;
    let mut i = 0usize;
    while i < CUBE_LEVELS.len() {
        let diff = v.abs_diff(CUBE_LEVELS[i]);
        if diff < best_diff {
            best_diff = diff;
            best = i as u8;
        }
        i += 1;
    }
    best
}

#[inline]
const fn color_dist_sq(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u32 {
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    (dr * dr + dg * dg + db * db) as u32
}

#[inline]
const fn nearest_ansi16_from_rgb(r: u8, g: u8, b: u8) -> Color {
    let mut best_color = Color::Black;
    let mut best_dist = u32::MAX;
    let mut i = 0usize;
    while i < ANSI16_TABLE.len() {
        let (color, tr, tg, tb) = ANSI16_TABLE[i];
        let dist = color_dist_sq(r, g, b, tr, tg, tb);
        if dist < best_dist {
            best_dist = dist;
            best_color = color;
        }
        i += 1;
    }
    best_color
}
