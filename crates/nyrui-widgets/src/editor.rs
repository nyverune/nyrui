//! UTF-8 extended grapheme-cluster text editing engine shared by `TextInput` and `TextArea`.
//!
//! Guarantees panic-free Unicode editing across multi-byte UTF-8, combining marks
//! (e.g. `e\u{0301}`), ZWJ emoji sequences (`👩‍💻`), regional flag pairs (`🇺🇸`), and
//! double-width CJK characters (`你好`).

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Classification of a grapheme cluster for word-boundary jumps (`Ctrl+Left` / `Ctrl+Right`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum WordClass {
    Whitespace,
    Word,
    Punct,
}

#[inline]
fn classify_grapheme(g: &str) -> WordClass {
    let mut chars = g.chars();
    let Some(first) = chars.next() else {
        return WordClass::Whitespace;
    };
    if first.is_whitespace() {
        WordClass::Whitespace
    } else if first.is_alphanumeric() || first == '_' {
        WordClass::Word
    } else {
        WordClass::Punct
    }
}

/// Returns the display column width of a single grapheme cluster.
#[inline]
#[must_use]
pub fn grapheme_width(g: &str) -> usize {
    UnicodeWidthStr::width(g)
}

/// Returns the display column width of a string slice.
#[inline]
#[must_use]
pub fn str_display_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Returns the number of extended grapheme clusters in `s`.
#[inline]
#[must_use]
pub fn grapheme_count(s: &str) -> usize {
    s.graphemes(true).count()
}

/// Returns the byte offset for extended grapheme index `idx` (clamped to `s.len()`).
#[must_use]
pub fn grapheme_to_byte_offset(s: &str, idx: usize) -> usize {
    s.grapheme_indices(true)
        .nth(idx)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

/// Computes the previous word boundary (in grapheme indices) left of `cursor`.
#[must_use]
pub fn prev_word_boundary(s: &str, cursor: usize) -> usize {
    let graphemes: Vec<&str> = s.graphemes(true).collect();
    let mut pos = cursor.min(graphemes.len());
    if pos == 0 {
        return 0;
    }

    // 1. Skip any whitespace immediately left of cursor.
    while pos > 0 && classify_grapheme(graphemes[pos - 1]) == WordClass::Whitespace {
        pos -= 1;
    }
    if pos == 0 {
        return 0;
    }

    // 2. Skip contiguous graphemes of the same non-whitespace class.
    let target_class = classify_grapheme(graphemes[pos - 1]);
    while pos > 0 && classify_grapheme(graphemes[pos - 1]) == target_class {
        pos -= 1;
    }
    pos
}

/// Computes the next word boundary (in grapheme indices) right of `cursor`.
#[must_use]
pub fn next_word_boundary(s: &str, cursor: usize) -> usize {
    let graphemes: Vec<&str> = s.graphemes(true).collect();
    let len = graphemes.len();
    let mut pos = cursor.min(len);
    if pos >= len {
        return len;
    }

    let start_class = classify_grapheme(graphemes[pos]);
    // 1. Skip current non-whitespace token (if not already on whitespace).
    if start_class != WordClass::Whitespace {
        while pos < len && classify_grapheme(graphemes[pos]) == start_class {
            pos += 1;
        }
    }
    // 2. Skip following whitespace to land at start of next word.
    while pos < len && classify_grapheme(graphemes[pos]) == WordClass::Whitespace {
        pos += 1;
    }
    pos
}

/// Maps a target display column (relative to the start of `s`) to the nearest grapheme index.
#[must_use]
pub fn display_col_to_grapheme(s: &str, target_col: usize, mask_char: Option<char>) -> usize {
    let mut col = 0usize;
    let mask_w = mask_char.map_or(1, |c| {
        let mut buf = [0u8; 4];
        UnicodeWidthStr::width(c.encode_utf8(&mut buf) as &str).max(1)
    });

    for (idx, g) in s.graphemes(true).enumerate() {
        let w = if mask_char.is_some() {
            mask_w
        } else {
            grapheme_width(g)
        };
        if target_col < col + w {
            return idx;
        }
        col += w;
    }
    grapheme_count(s)
}

/// Single-line UTF-8 grapheme-cluster text buffer supporting cursor movement, word jumps,
/// selection, paste sanitization, and optional max-grapheme length limits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SingleLineBuffer {
    text: String,
    /// Cursor position as an extended grapheme cluster index (`0..=grapheme_count(&text)`).
    cursor: usize,
    /// Selection anchor as a grapheme cluster index, if a selection is active.
    anchor: Option<usize>,
    /// Horizontal display-column scroll offset for viewport rendering.
    scroll_col: usize,
}

impl SingleLineBuffer {
    /// Creates a new [`SingleLineBuffer`] initialized with `initial` and cursor at the end.
    #[must_use]
    pub fn new(initial: impl Into<String>) -> Self {
        let text = sanitize_single_line(&initial.into());
        let cursor = grapheme_count(&text);
        Self {
            text,
            cursor,
            anchor: None,
            scroll_col: 0,
        }
    }

    /// Returns the underlying UTF-8 text slice.
    #[inline]
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the current cursor grapheme index.
    #[inline]
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns the active selection range `(start, end)` in grapheme indices, if non-empty.
    #[must_use]
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    /// Returns the currently selected UTF-8 slice, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection_range()?;
        let start_b = grapheme_to_byte_offset(&self.text, start);
        let end_b = grapheme_to_byte_offset(&self.text, end);
        Some(&self.text[start_b..end_b])
    }

    /// Returns the current horizontal scroll offset in display columns.
    #[inline]
    #[must_use]
    pub const fn scroll_col(&self) -> usize {
        self.scroll_col
    }

    /// Replaces the entire buffer contents, clamping cursor to the new length and clearing selection.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = sanitize_single_line(&text.into());
        let len = grapheme_count(&self.text);
        self.cursor = self.cursor.min(len);
        self.anchor = None;
    }

    /// Selects all graphemes in the buffer.
    pub fn select_all(&mut self) {
        let len = grapheme_count(&self.text);
        if len > 0 {
            self.anchor = Some(0);
            self.cursor = len;
        }
    }

    /// Clears the active selection anchor without moving the cursor.
    #[inline]
    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    /// Moves the cursor to grapheme index `pos`, extending or clearing selection per `extend`.
    pub fn move_to(&mut self, pos: usize, extend: bool) {
        let clamped = pos.min(grapheme_count(&self.text));
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = clamped;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    /// Moves the cursor one grapheme cluster left (or collapses selection to its start).
    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((start, _)) = self.selection_range() {
                self.cursor = start;
                self.anchor = None;
                return;
            }
        }
        let target = self.cursor.saturating_sub(1);
        self.move_to(target, extend);
    }

    /// Moves the cursor one grapheme cluster right (or collapses selection to its end).
    pub fn move_right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, end)) = self.selection_range() {
                self.cursor = end;
                self.anchor = None;
                return;
            }
        }
        let len = grapheme_count(&self.text);
        let target = (self.cursor + 1).min(len);
        self.move_to(target, extend);
    }

    /// Jumps cursor to the previous word boundary.
    pub fn move_word_left(&mut self, extend: bool) {
        let target = prev_word_boundary(&self.text, self.cursor);
        self.move_to(target, extend);
    }

    /// Jumps cursor to the next word boundary.
    pub fn move_word_right(&mut self, extend: bool) {
        let target = next_word_boundary(&self.text, self.cursor);
        self.move_to(target, extend);
    }

    /// Moves cursor to the start of the line (`0`).
    pub fn move_home(&mut self, extend: bool) {
        self.move_to(0, extend);
    }

    /// Moves cursor to the end of the line.
    pub fn move_end(&mut self, extend: bool) {
        let len = grapheme_count(&self.text);
        self.move_to(len, extend);
    }

    /// Deletes the active selection if present, returning `true` if text changed.
    pub fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            self.anchor = None;
            return false;
        };
        let start_b = grapheme_to_byte_offset(&self.text, start);
        let end_b = grapheme_to_byte_offset(&self.text, end);
        self.text.replace_range(start_b..end_b, "");
        self.cursor = start;
        self.anchor = None;
        true
    }

    /// Inserts `inserted` (sanitized for single-line input) at the cursor, replacing any
    /// active selection and enforcing optional `max_graphemes`. Returns `true` if text changed.
    pub fn insert_str(&mut self, inserted: &str, max_graphemes: Option<usize>) -> bool {
        let clean = sanitize_single_line(inserted);
        let had_selection = self.selection_range().is_some();
        if clean.is_empty() && !had_selection {
            return false;
        }

        self.delete_selection();

        let to_insert = if let Some(max_len) = max_graphemes {
            let current_len = grapheme_count(&self.text);
            let remaining = max_len.saturating_sub(current_len);
            if remaining == 0 {
                return had_selection;
            }
            clean.graphemes(true).take(remaining).collect::<String>()
        } else {
            clean
        };

        if to_insert.is_empty() {
            return had_selection;
        }

        let added_graphemes = grapheme_count(&to_insert);
        let byte_idx = grapheme_to_byte_offset(&self.text, self.cursor);
        self.text.insert_str(byte_idx, &to_insert);
        self.cursor += added_graphemes;
        true
    }

    /// Inserts a single Unicode scalar value at the cursor.
    pub fn insert_char(&mut self, ch: char, max_graphemes: Option<usize>) -> bool {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.insert_str(s, max_graphemes)
    }

    /// Deletes the active selection, or the grapheme immediately left of the cursor.
    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let start_b = grapheme_to_byte_offset(&self.text, self.cursor - 1);
        let end_b = grapheme_to_byte_offset(&self.text, self.cursor);
        self.text.replace_range(start_b..end_b, "");
        self.cursor -= 1;
        true
    }

    /// Deletes the active selection, or from the previous word boundary up to the cursor.
    pub fn backspace_word(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let target = prev_word_boundary(&self.text, self.cursor);
        let start_b = grapheme_to_byte_offset(&self.text, target);
        let end_b = grapheme_to_byte_offset(&self.text, self.cursor);
        self.text.replace_range(start_b..end_b, "");
        self.cursor = target;
        true
    }

    /// Deletes the active selection, or the grapheme immediately at/right of the cursor.
    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let len = grapheme_count(&self.text);
        if self.cursor >= len {
            return false;
        }
        let start_b = grapheme_to_byte_offset(&self.text, self.cursor);
        let end_b = grapheme_to_byte_offset(&self.text, self.cursor + 1);
        self.text.replace_range(start_b..end_b, "");
        true
    }

    /// Deletes the active selection, or from the cursor up to the next word boundary.
    pub fn delete_word(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let len = grapheme_count(&self.text);
        if self.cursor >= len {
            return false;
        }
        let target = next_word_boundary(&self.text, self.cursor);
        let start_b = grapheme_to_byte_offset(&self.text, self.cursor);
        let end_b = grapheme_to_byte_offset(&self.text, target);
        self.text.replace_range(start_b..end_b, "");
        true
    }

    /// Computes the display column of `self.cursor` (accounting for optional password mask).
    #[must_use]
    pub fn cursor_display_col(&self, mask_char: Option<char>) -> usize {
        if let Some(ch) = mask_char {
            let mut buf = [0u8; 4];
            let w = UnicodeWidthStr::width(ch.encode_utf8(&mut buf) as &str).max(1);
            self.cursor * w
        } else {
            let byte_idx = grapheme_to_byte_offset(&self.text, self.cursor);
            str_display_width(&self.text[..byte_idx])
        }
    }

    /// Adjusts `self.scroll_col` so the cursor remains visible within `viewport_width` columns.
    pub fn ensure_cursor_visible(&mut self, viewport_width: usize, mask_char: Option<char>) {
        if viewport_width == 0 {
            self.scroll_col = 0;
            return;
        }
        let cursor_col = self.cursor_display_col(mask_char);
        if cursor_col < self.scroll_col {
            self.scroll_col = cursor_col;
        } else if cursor_col >= self.scroll_col + viewport_width {
            self.scroll_col = cursor_col.saturating_sub(viewport_width.saturating_sub(1));
        }
    }

    /// Positions the cursor from a viewport-relative clicked column.
    pub fn click_col(&mut self, viewport_col: usize, mask_char: Option<char>) {
        let abs_col = self.scroll_col.saturating_add(viewport_col);
        let idx = display_col_to_grapheme(&self.text, abs_col, mask_char);
        self.move_to(idx, false);
    }
}

/// Sanitizes pasted or external text for single-line inputs (normalizing line breaks to spaces).
fn sanitize_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// 2D grapheme cursor coordinate `(row, col)` inside [`MultiLineBuffer`].
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Cursor2D {
    /// Zero-based line index.
    pub row: usize,
    /// Zero-based grapheme cluster index within `lines[row]`.
    pub col: usize,
}

impl Cursor2D {
    /// Creates a new [`Cursor2D`].
    #[inline]
    #[must_use]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Multi-line UTF-8 grapheme-cluster text buffer backing `TextArea`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiLineBuffer {
    lines: Vec<String>,
    cursor: Cursor2D,
    anchor: Option<Cursor2D>,
    desired_col: usize,
    scroll_row: usize,
    scroll_col: usize,
}

impl Default for MultiLineBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl MultiLineBuffer {
    /// Creates a new [`MultiLineBuffer`] initialized from `initial`, positioning the cursor
    /// at the end of the final line.
    #[must_use]
    pub fn new(initial: &str) -> Self {
        let lines = split_normalized_lines(initial);
        let last_row = lines.len().saturating_sub(1);
        let last_col = grapheme_count(&lines[last_row]);
        Self {
            lines,
            cursor: Cursor2D::new(last_row, last_col),
            anchor: None,
            desired_col: last_col,
            scroll_row: 0,
            scroll_col: 0,
        }
    }

    /// Returns all lines in the buffer (always at least 1 line).
    #[inline]
    #[must_use]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Joins all lines with `'\n'` into a single [`String`].
    #[must_use]
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Returns `true` if the buffer consists of a single empty line.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// Returns the current 2D grapheme cursor position.
    #[inline]
    #[must_use]
    pub const fn cursor(&self) -> Cursor2D {
        self.cursor
    }

    /// Returns the ordered selection range `(start, end)`, if a non-empty selection is active.
    #[must_use]
    pub fn selection_range(&self) -> Option<(Cursor2D, Cursor2D)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    /// Returns the currently selected text joined by `'\n'`, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        if start.row == end.row {
            let line = &self.lines[start.row];
            let s_b = grapheme_to_byte_offset(line, start.col);
            let e_b = grapheme_to_byte_offset(line, end.col);
            return Some(line[s_b..e_b].to_string());
        }
        let mut out = String::new();
        let first_line = &self.lines[start.row];
        let s_b = grapheme_to_byte_offset(first_line, start.col);
        out.push_str(&first_line[s_b..]);
        for line in self.lines.iter().take(end.row).skip(start.row + 1) {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        let last_line = &self.lines[end.row];
        let e_b = grapheme_to_byte_offset(last_line, end.col);
        out.push_str(&last_line[..e_b]);
        Some(out)
    }

    /// Returns `(scroll_row, scroll_col)` viewport offsets.
    #[inline]
    #[must_use]
    pub const fn scroll_offset(&self) -> (usize, usize) {
        (self.scroll_row, self.scroll_col)
    }

    /// Replaces the entire buffer contents, clamping cursor cleanly and clearing selection.
    pub fn set_text(&mut self, text: &str) {
        self.lines = split_normalized_lines(text);
        let row = self.cursor.row.min(self.lines.len() - 1);
        let col = self.cursor.col.min(grapheme_count(&self.lines[row]));
        self.cursor = Cursor2D::new(row, col);
        self.desired_col = col;
        self.anchor = None;
    }

    /// Selects the entire document.
    pub fn select_all(&mut self) {
        if self.is_empty() {
            return;
        }
        let last_row = self.lines.len() - 1;
        let last_col = grapheme_count(&self.lines[last_row]);
        self.anchor = Some(Cursor2D::new(0, 0));
        self.cursor = Cursor2D::new(last_row, last_col);
        self.desired_col = last_col;
    }

    /// Moves cursor to `target`, preserving or clearing selection per `extend`.
    pub fn move_to(&mut self, target: Cursor2D, extend: bool, update_desired: bool) {
        let row = target.row.min(self.lines.len() - 1);
        let col = target.col.min(grapheme_count(&self.lines[row]));
        let clamped = Cursor2D::new(row, col);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = clamped;
        if update_desired {
            self.desired_col = clamped.col;
        }
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    /// Moves cursor one grapheme cluster left (wrapping to end of previous line at col 0).
    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((start, _)) = self.selection_range() {
                self.move_to(start, false, true);
                return;
            }
        }
        if self.cursor.col > 0 {
            self.move_to(
                Cursor2D::new(self.cursor.row, self.cursor.col - 1),
                extend,
                true,
            );
        } else if self.cursor.row > 0 {
            let prev_row = self.cursor.row - 1;
            let prev_len = grapheme_count(&self.lines[prev_row]);
            self.move_to(Cursor2D::new(prev_row, prev_len), extend, true);
        }
    }

    /// Moves cursor one grapheme cluster right (wrapping to start of next line at end).
    pub fn move_right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, end)) = self.selection_range() {
                self.move_to(end, false, true);
                return;
            }
        }
        let line_len = grapheme_count(&self.lines[self.cursor.row]);
        if self.cursor.col < line_len {
            self.move_to(
                Cursor2D::new(self.cursor.row, self.cursor.col + 1),
                extend,
                true,
            );
        } else if self.cursor.row + 1 < self.lines.len() {
            self.move_to(Cursor2D::new(self.cursor.row + 1, 0), extend, true);
        }
    }

    /// Jumps cursor one word left (crossing to previous line when at col 0).
    pub fn move_word_left(&mut self, extend: bool) {
        if self.cursor.col == 0 {
            if self.cursor.row > 0 {
                let prev_row = self.cursor.row - 1;
                let prev_len = grapheme_count(&self.lines[prev_row]);
                self.move_to(Cursor2D::new(prev_row, prev_len), extend, true);
            }
            return;
        }
        let target_col = prev_word_boundary(&self.lines[self.cursor.row], self.cursor.col);
        self.move_to(Cursor2D::new(self.cursor.row, target_col), extend, true);
    }

    /// Jumps cursor one word right (crossing to next line when at end of line).
    pub fn move_word_right(&mut self, extend: bool) {
        let line_len = grapheme_count(&self.lines[self.cursor.row]);
        if self.cursor.col >= line_len {
            if self.cursor.row + 1 < self.lines.len() {
                self.move_to(Cursor2D::new(self.cursor.row + 1, 0), extend, true);
            }
            return;
        }
        let target_col = next_word_boundary(&self.lines[self.cursor.row], self.cursor.col);
        self.move_to(Cursor2D::new(self.cursor.row, target_col), extend, true);
    }

    /// Moves cursor up one line, preserving `desired_col`.
    pub fn move_up(&mut self, extend: bool) {
        if self.cursor.row == 0 {
            self.move_to(Cursor2D::new(0, 0), extend, true);
            return;
        }
        let target_row = self.cursor.row - 1;
        let target_col = self
            .desired_col
            .min(grapheme_count(&self.lines[target_row]));
        self.move_to(Cursor2D::new(target_row, target_col), extend, false);
    }

    /// Moves cursor down one line, preserving `desired_col`.
    pub fn move_down(&mut self, extend: bool) {
        if self.cursor.row + 1 >= self.lines.len() {
            let last_col = grapheme_count(&self.lines[self.cursor.row]);
            self.move_to(Cursor2D::new(self.cursor.row, last_col), extend, true);
            return;
        }
        let target_row = self.cursor.row + 1;
        let target_col = self
            .desired_col
            .min(grapheme_count(&self.lines[target_row]));
        self.move_to(Cursor2D::new(target_row, target_col), extend, false);
    }

    /// Moves cursor to start of current line (or document start when `document == true`).
    pub fn move_home(&mut self, extend: bool, document: bool) {
        let row = if document { 0 } else { self.cursor.row };
        self.move_to(Cursor2D::new(row, 0), extend, true);
    }

    /// Moves cursor to end of current line (or document end when `document == true`).
    pub fn move_end(&mut self, extend: bool, document: bool) {
        let row = if document {
            self.lines.len() - 1
        } else {
            self.cursor.row
        };
        let col = grapheme_count(&self.lines[row]);
        self.move_to(Cursor2D::new(row, col), extend, true);
    }

    /// Deletes any active selection, merging boundary lines when spanning multiple rows.
    pub fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            self.anchor = None;
            return false;
        };

        if start.row == end.row {
            let line = &mut self.lines[start.row];
            let s_b = grapheme_to_byte_offset(line, start.col);
            let e_b = grapheme_to_byte_offset(line, end.col);
            line.replace_range(s_b..e_b, "");
        } else {
            let end_line = &self.lines[end.row];
            let e_b = grapheme_to_byte_offset(end_line, end.col);
            let suffix = end_line[e_b..].to_string();

            let start_line = &mut self.lines[start.row];
            let s_b = grapheme_to_byte_offset(start_line, start.col);
            start_line.truncate(s_b);
            start_line.push_str(&suffix);

            self.lines.drain((start.row + 1)..=end.row);
        }

        self.cursor = start;
        self.desired_col = start.col;
        self.anchor = None;
        true
    }

    /// Inserts arbitrary multi-line UTF-8 text (normalizing `\r\n` / `\r` to `\n`),
    /// replacing any active selection.
    pub fn insert_str(&mut self, text: &str) -> bool {
        let had_selection = self.selection_range().is_some();
        if text.is_empty() && !had_selection {
            return false;
        }
        self.delete_selection();
        if text.is_empty() {
            return had_selection;
        }

        let chunks = split_normalized_lines(text);
        if chunks.len() == 1 {
            let chunk = &chunks[0];
            let line = &mut self.lines[self.cursor.row];
            let byte_idx = grapheme_to_byte_offset(line, self.cursor.col);
            line.insert_str(byte_idx, chunk);
            self.cursor.col += grapheme_count(chunk);
            self.desired_col = self.cursor.col;
            return true;
        }

        // Multi-line insert: split current line at cursor, splice intermediate lines.
        let line = &mut self.lines[self.cursor.row];
        let byte_idx = grapheme_to_byte_offset(line, self.cursor.col);
        let tail = line.split_off(byte_idx);
        line.push_str(&chunks[0]);

        let last_chunk_idx = chunks.len() - 1;
        let last_chunk_graphemes = grapheme_count(&chunks[last_chunk_idx]);
        let mut new_lines = Vec::with_capacity(chunks.len() - 1);
        for chunk in &chunks[1..last_chunk_idx] {
            new_lines.push(chunk.clone());
        }
        let mut final_line = chunks[last_chunk_idx].clone();
        final_line.push_str(&tail);
        new_lines.push(final_line);

        let insert_at = self.cursor.row + 1;
        self.lines.splice(insert_at..insert_at, new_lines);
        self.cursor = Cursor2D::new(self.cursor.row + last_chunk_idx, last_chunk_graphemes);
        self.desired_col = self.cursor.col;
        true
    }

    /// Inserts a single character at the cursor.
    pub fn insert_char(&mut self, ch: char) -> bool {
        let mut buf = [0u8; 4];
        self.insert_str(ch.encode_utf8(&mut buf))
    }

    /// Inserts a newline at the cursor (splitting the current line).
    pub fn insert_newline(&mut self) -> bool {
        self.insert_str("\n")
    }

    /// Deletes the active selection, or the grapheme before the cursor (merging with the
    /// previous line when at column 0).
    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor.col > 0 {
            let line = &mut self.lines[self.cursor.row];
            let s_b = grapheme_to_byte_offset(line, self.cursor.col - 1);
            let e_b = grapheme_to_byte_offset(line, self.cursor.col);
            line.replace_range(s_b..e_b, "");
            self.cursor.col -= 1;
            self.desired_col = self.cursor.col;
            return true;
        }
        if self.cursor.row > 0 {
            let current = self.lines.remove(self.cursor.row);
            let prev_row = self.cursor.row - 1;
            let prev_len = grapheme_count(&self.lines[prev_row]);
            self.lines[prev_row].push_str(&current);
            self.cursor = Cursor2D::new(prev_row, prev_len);
            self.desired_col = prev_len;
            return true;
        }
        false
    }

    /// Deletes the active selection, or from the previous word boundary up to the cursor.
    pub fn backspace_word(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor.col == 0 {
            return self.backspace();
        }
        let target = prev_word_boundary(&self.lines[self.cursor.row], self.cursor.col);
        let line = &mut self.lines[self.cursor.row];
        let s_b = grapheme_to_byte_offset(line, target);
        let e_b = grapheme_to_byte_offset(line, self.cursor.col);
        line.replace_range(s_b..e_b, "");
        self.cursor.col = target;
        self.desired_col = target;
        true
    }

    /// Deletes the active selection, or the grapheme at the cursor (merging the next line
    /// when at the end of the current line).
    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let line_len = grapheme_count(&self.lines[self.cursor.row]);
        if self.cursor.col < line_len {
            let line = &mut self.lines[self.cursor.row];
            let s_b = grapheme_to_byte_offset(line, self.cursor.col);
            let e_b = grapheme_to_byte_offset(line, self.cursor.col + 1);
            line.replace_range(s_b..e_b, "");
            return true;
        }
        if self.cursor.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.cursor.row + 1);
            self.lines[self.cursor.row].push_str(&next);
            return true;
        }
        false
    }

    /// Ensures the cursor stays inside a `(viewport_width, viewport_height)` window.
    pub fn ensure_cursor_visible(&mut self, viewport_width: usize, viewport_height: usize) {
        if viewport_height > 0 {
            if self.cursor.row < self.scroll_row {
                self.scroll_row = self.cursor.row;
            } else if self.cursor.row >= self.scroll_row + viewport_height {
                self.scroll_row = self
                    .cursor
                    .row
                    .saturating_sub(viewport_height.saturating_sub(1));
            }
        }
        if viewport_width > 0 {
            let line = &self.lines[self.cursor.row];
            let byte_idx = grapheme_to_byte_offset(line, self.cursor.col);
            let cursor_col = str_display_width(&line[..byte_idx]);
            if cursor_col < self.scroll_col {
                self.scroll_col = cursor_col;
            } else if cursor_col >= self.scroll_col + viewport_width {
                self.scroll_col = cursor_col.saturating_sub(viewport_width.saturating_sub(1));
            }
        }
    }

    /// Positions the cursor from a viewport-relative click `(col, row)`.
    pub fn click_cell(&mut self, viewport_col: usize, viewport_row: usize) {
        let target_row = self
            .scroll_row
            .saturating_add(viewport_row)
            .min(self.lines.len() - 1);
        let abs_col = self.scroll_col.saturating_add(viewport_col);
        let target_col = display_col_to_grapheme(&self.lines[target_row], abs_col, None);
        self.move_to(Cursor2D::new(target_row, target_col), false, true);
    }
}

fn split_normalized_lines(s: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' => {
                lines.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    lines.push(current);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_grapheme_clusters_word_jumps_and_selection() {
        // Combining acute accent ("e\u{0301}"), ZWJ emoji ("👩\u{200d}💻"), CJK ("你好")
        let mut buf = SingleLineBuffer::new("cafe\u{0301} 👩\u{200d}💻 你好");
        assert_eq!(grapheme_count(buf.text()), 9); // c, a, f, é, ' ', 👩‍💻, ' ', 你, 好
        assert_eq!(buf.cursor(), 9);

        // Backspace deletes whole CJK char '好' cleanly
        assert!(buf.backspace());
        assert_eq!(buf.text(), "cafe\u{0301} 👩\u{200d}💻 你");
        assert_eq!(buf.cursor(), 8);

        // Jump left over '你', then over ZWJ emoji '👩‍💻', then over 'café'
        buf.move_word_left(false);
        assert_eq!(buf.cursor(), 7);
        buf.move_word_left(false);
        assert_eq!(buf.cursor(), 5);
        buf.move_word_left(false);
        assert_eq!(buf.cursor(), 0);

        // Extend selection right by 1 word ("café ")
        buf.move_word_right(true);
        assert_eq!(buf.selected_text(), Some("cafe\u{0301} "));

        // Typing replaces the selected grapheme cluster range
        assert!(buf.insert_str("hi ", None));
        assert_eq!(buf.text(), "hi 👩\u{200d}💻 你");
        assert_eq!(buf.selection_range(), None);
    }

    #[test]
    fn multi_line_buffer_editing_paste_and_selection() {
        let mut buf = MultiLineBuffer::new("line one\nline two");
        assert_eq!(buf.cursor(), Cursor2D::new(1, 8));

        buf.move_up(false);
        assert_eq!(buf.cursor(), Cursor2D::new(0, 8));

        buf.move_home(false, false);
        buf.move_down(true);
        buf.move_word_right(true);
        assert_eq!(buf.selected_text().as_deref(), Some("line one\nline "));

        buf.insert_str("alpha\r\nbeta ");
        assert_eq!(buf.text(), "alpha\nbeta two");
        assert_eq!(buf.cursor(), Cursor2D::new(1, 5));
    }
}
