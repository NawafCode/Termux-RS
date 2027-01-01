//! A row in a terminal, composed of a fixed number of cells — port of
//! `TerminalRow.java`.
//!
//! Differences from the Java original: the text is stored as a `Vec<char>`
//! where every entry is one complete Unicode code point, so there is no
//! surrogate-pair bookkeeping.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::screen::text_style;
use crate::wcwidth;

static NEXT_ROW_SEED: AtomicU64 = AtomicU64::new(1);

#[inline]
fn alloc_row_generation_seed() -> u64 {
    // Upper 32 bits uniquely identify this row instance across main/alt buffers;
    // lower 32 bits increment locally without any atomic RMW on the hot path.
    let seed = NEXT_ROW_SEED.fetch_add(1, Ordering::Relaxed);
    (seed << 32) | 1
}

#[inline]
fn char_may_require_bidi(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x0590..=0x08FF
            | 0x200E..=0x206F
            | 0xFB1D..=0xFDFF
            | 0xFE70..=0xFEFF
            | 0x10800..=0x10FFF
            | 0x1E800..=0x1EFFF
    )
}

#[inline]
fn is_printable_ascii_char(c: char) -> bool {
    let cp = c as u32;
    (0x20..=0x7E).contains(&cp)
}

const SPARE_CAPACITY_FACTOR: f32 = 1.5;

/// Max combining characters that can exist in a column, separate from the
/// base character itself. Additional combining characters are ignored.
/// See UAX15-D3 (Stream-Safe Text Format): the chosen value of 15 keeps
/// memory usage low while protecting against malicious applications.
const MAX_COMBINING_CHARACTERS_PER_COLUMN: usize = 15;

/// A terminal row of [`columns`] cells.
pub struct TerminalRow {
    columns: usize,
    /// The text filling this terminal row.
    text: Vec<char>,
    /// The number of characters used in `text`.
    space_used: usize,
    /// If this row has been line wrapped due to text output at the end of line.
    line_wrap: bool,
    /// The style bits of each cell in the row. See [`text_style`].
    style: Vec<u64>,
    /// If this row might contain chars with width != 1, used for deactivating
    /// the fast path.
    has_non_one_width_chars: bool,
    /// Conservative hint: true if any RTL or Bidi-control character was written
    /// since the last clear, letting renderers skip Bidi analysis in O(1) on
    /// pure LTR/ASCII rows.
    may_contain_bidi: bool,
    /// If this row has a terminal bitmap. Used for performance only.
    pub has_terminal_bitmap: bool,
    /// Monotonically unique revision bumped whenever this row is created or mutated.
    generation: u64,
    /// Sequential write cursor cache for O(1) amortized writes on rows with
    /// combining marks (e.g. Arabic harakat) or wide characters.
    cache_valid: bool,
    cache_col: usize,
    cache_idx: usize,
    prev_cell_col: usize,
    prev_cell_idx: usize,
    prev_cell_width: usize,
}

impl TerminalRow {
    /// Constructs a blank row (containing only whitespace, ' ') with a
    /// specified style.
    pub fn new(columns: usize, style: u64) -> Self {
        let capacity = (SPARE_CAPACITY_FACTOR * columns as f32) as usize;
        let mut row = Self {
            columns,
            text: vec![' '; capacity],
            space_used: columns,
            line_wrap: false,
            style: vec![style; columns],
            has_non_one_width_chars: false,
            may_contain_bidi: false,
            has_terminal_bitmap: false,
            generation: alloc_row_generation_seed(),
            cache_valid: true,
            cache_col: 0,
            cache_idx: 0,
            prev_cell_col: 0,
            prev_cell_idx: 0,
            prev_cell_width: 0,
        };
        row.clear(style);
        row
    }

    #[inline]
    fn bump_generation(&mut self) {
        let next = self.generation.wrapping_add(1);
        if (next & 0xFFFF_FFFF) == 0 {
            self.generation = alloc_row_generation_seed();
        } else {
            self.generation = next;
        }
    }

    /// Whether this row may contain RTL or Bidi-control characters.
    #[inline]
    pub fn may_contain_bidi(&self) -> bool {
        self.may_contain_bidi
    }

    /// Whether this row only contains width-1 characters (fast 1:1 column mapping).
    #[inline]
    pub fn has_non_one_width_chars(&self) -> bool {
        self.has_non_one_width_chars
    }

    /// The revision counter of this row, bumped on every mutation.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The per-column style slice of this row (`columns` entries).
    pub fn styles(&self) -> &[u64] {
        &self.style
    }

    /// The number of columns in this terminal row.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// The number of characters used in [`Self::text`].
    pub fn space_used(&self) -> usize {
        self.space_used
    }

    /// The text filling this terminal row, only the used part.
    pub fn text(&self) -> &[char] {
        &self.text[..self.space_used]
    }

    pub fn line_wrap(&self) -> bool {
        self.line_wrap
    }

    pub fn set_line_wrap(&mut self, value: bool) {
        if self.line_wrap != value {
            self.line_wrap = value;
            self.bump_generation();
        }
    }

    pub fn get_style(&self, column: usize) -> u64 {
        self.style[column]
    }

    pub fn set_style(&mut self, column: usize, style: u64) {
        if self.style[column] != style {
            self.style[column] = style;
            self.bump_generation();
        }
    }

    /// Copies columns `[source_x1, source_x2)` of `line` into this row
    /// starting at `destination_x`.
    ///
    /// `line` must not be this row; use [`TerminalRow::copy_interval_self`]
    /// for same-row copies, which the buffer dispatches to when the source
    /// and destination rows are identical.
    pub fn copy_interval(
        &mut self,
        line: &TerminalRow,
        source_x1: usize,
        source_x2: usize,
        destination_x: usize,
    ) {
        self.has_non_one_width_chars |= line.has_non_one_width_chars;
        self.may_contain_bidi |= line.may_contain_bidi;
        self.cache_valid = false;
        let x1 = line.find_start_of_column(source_x1);
        let x2 = line.find_start_of_column(source_x2);
        let starting_from_second_half_of_wide_char =
            source_x1 > 0 && line.wide_display_character_starting_at(source_x1 - 1);

        self.copy_interval_impl(
            &line.text,
            &line.style,
            x1,
            x2,
            source_x1,
            destination_x,
            starting_from_second_half_of_wide_char,
        );
    }

    /// Copies columns `[source_x1, source_x2)` within this same row to
    /// `destination_x`.
    ///
    /// Mirrors the Java original, which clones the text (so source indices
    /// stay stable while the row mutates) but reads styles live.
    pub fn copy_interval_self(&mut self, source_x1: usize, source_x2: usize, destination_x: usize) {
        self.cache_valid = false;
        let x1 = self.find_start_of_column(source_x1);
        let x2 = self.find_start_of_column(source_x2);
        let starting_from_second_half_of_wide_char =
            source_x1 > 0 && self.wide_display_character_starting_at(source_x1 - 1);

        let text = self.text.clone();
        let mut destination_x = destination_x;
        let mut source_x1 = source_x1;
        let mut starting_from_second_half_of_wide_char = starting_from_second_half_of_wide_char;
        let mut latest_non_combining_width = 0usize;

        for &raw_code_point in &text[x1..x2] {
            let mut code_point = raw_code_point;
            if starting_from_second_half_of_wide_char {
                // Just treat copying second half of wide char as copying whitespace.
                code_point = ' ';
                starting_from_second_half_of_wide_char = false;
            }
            let w = wcwidth::width(code_point);
            if w > 0 {
                destination_x += latest_non_combining_width;
                source_x1 += latest_non_combining_width;
                latest_non_combining_width = w;
            }
            let style = self.style[source_x1];
            self.set_char(destination_x, code_point, style);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_interval_impl(
        &mut self,
        text: &[char],
        styles: &[u64],
        x1: usize,
        x2: usize,
        source_x1: usize,
        destination_x: usize,
        starting_from_second_half_of_wide_char: bool,
    ) {
        let mut destination_x = destination_x;
        let mut source_x1 = source_x1;
        let mut starting_from_second_half_of_wide_char = starting_from_second_half_of_wide_char;
        let mut latest_non_combining_width = 0usize;

        for &raw_code_point in &text[x1..x2] {
            let mut code_point = raw_code_point;
            if starting_from_second_half_of_wide_char {
                // Just treat copying second half of wide char as copying whitespace.
                code_point = ' ';
                starting_from_second_half_of_wide_char = false;
            }
            let w = wcwidth::width(code_point);
            if w > 0 {
                destination_x += latest_non_combining_width;
                source_x1 += latest_non_combining_width;
                latest_non_combining_width = w;
            }
            let style = styles[source_x1];
            self.set_char(destination_x, code_point, style);
        }
    }

    /// The character index in the text array where `column` starts.
    ///
    /// Note that the column may end on the second half of a wide character.
    pub fn find_start_of_column(&self, column: usize) -> usize {
        if column == self.columns {
            return self.space_used;
        }

        let mut current_column = 0usize;
        let mut current_char_index = 0usize;
        loop {
            let mut new_char_index = current_char_index;
            let c = self.text[new_char_index];
            new_char_index += 1;
            let char_width = wcwidth::width(c);
            if char_width > 0 {
                current_column += char_width;
                if current_column == column {
                    while new_char_index < self.space_used {
                        // Skip combining chars.
                        if wcwidth::width(self.text[new_char_index]) == 0 {
                            new_char_index += 1;
                        } else {
                            break;
                        }
                    }
                    return new_char_index;
                } else if current_column > column {
                    // Wide column going past end.
                    return current_char_index;
                }
            }
            current_char_index = new_char_index;
        }
    }

    fn wide_display_character_starting_at(&self, column: usize) -> bool {
        let mut current_char_index = 0usize;
        let mut current_column = 0usize;
        while current_char_index < self.space_used {
            let c = self.text[current_char_index];
            current_char_index += 1;
            let char_width = wcwidth::width(c);
            if char_width > 0 {
                if current_column == column && char_width == 2 {
                    return true;
                }
                current_column += char_width;
                if current_column > column {
                    return false;
                }
            }
        }
        false
    }

    /// Fills the row with spaces using `style`.
    pub fn clear(&mut self, style: u64) {
        self.text[..self.columns].fill(' ');
        self.style.fill(style);
        self.space_used = self.columns;
        self.has_non_one_width_chars = false;
        self.may_contain_bidi = false;
        self.has_terminal_bitmap = false;
        self.cache_valid = true;
        self.cache_col = 0;
        self.cache_idx = 0;
        self.prev_cell_col = 0;
        self.prev_cell_idx = 0;
        self.prev_cell_width = 0;
        self.bump_generation();
    }

    /// Fast path: writes a contiguous slice of printable ASCII bytes
    /// (`0x20..=0x7E`) starting at `start_col` with a single `style` and a
    /// single generation bump.
    #[inline]
    pub fn set_ascii_run(&mut self, start_col: usize, bytes: &[u8], style: u64) {
        let len = bytes.len();
        if len == 0 {
            return;
        }
        let end_col = start_col + len;
        assert!(
            end_col <= self.columns,
            "TerminalRow.set_ascii_run(): start_col={start_col}, len={len}, columns={}",
            self.columns
        );

        if !self.has_non_one_width_chars {
            for (dst, &b) in self.text[start_col..end_col].iter_mut().zip(bytes.iter()) {
                *dst = b as char;
            }
            self.style[start_col..end_col].fill(style);
            if !self.has_terminal_bitmap && text_style::is_terminal_bitmap(style) {
                self.has_terminal_bitmap = true;
            }
            self.bump_generation();
            return;
        }

        // Fast path even when the row contains combining marks (e.g. Arabic)
        // earlier on the line: if we are writing sequentially at `cache_col`
        // into an ASCII-only (typically blank space) tail, overwrite directly.
        if self.cache_valid
            && start_col == self.cache_col
            && self.cache_idx + len <= self.space_used
            && self.text[self.cache_idx..self.cache_idx + len]
                .iter()
                .all(|&c| is_printable_ascii_char(c))
            && (self.cache_idx + len == self.space_used
                || is_printable_ascii_char(self.text[self.cache_idx + len]))
        {
            let start_idx = self.cache_idx;
            let end_idx = start_idx + len;
            for (dst, &b) in self.text[start_idx..end_idx].iter_mut().zip(bytes.iter()) {
                *dst = b as char;
            }
            self.style[start_col..end_col].fill(style);
            if !self.has_terminal_bitmap && text_style::is_terminal_bitmap(style) {
                self.has_terminal_bitmap = true;
            }
            self.prev_cell_col = end_col - 1;
            self.prev_cell_idx = end_idx - 1;
            self.prev_cell_width = 1;
            self.cache_col = end_col;
            self.cache_idx = end_idx;
            self.bump_generation();
            return;
        }

        const PART: usize = 64;
        for (part, bytes) in bytes.chunks(PART).enumerate() {
            let start_col = start_col + part * PART;
            let mut text = [' '; PART];
            for (dst, &b) in text.iter_mut().zip(bytes) {
                *dst = b as char;
            }
            if !self.set_run(
                start_col,
                &text[..bytes.len()],
                &[1; PART][..bytes.len()],
                style,
            ) {
                for (offset, &b) in bytes.iter().enumerate() {
                    self.set_char(start_col + offset, b as char, style);
                }
            }
        }
    }

    /// Writes `text` from `start_col` on with the same result as [`Self::set_char`] for
    /// each character, but moves the rest of the row only once. `widths` are the display
    /// widths of `text`. The first one must not be zero, and the text has to fit.
    ///
    /// Returns `false` without a change to the row if the text needs special care, like
    /// when it covers half of a wide character. Then use [`Self::set_char`].
    pub fn set_run(&mut self, start_col: usize, text: &[char], widths: &[u8], style: u64) -> bool {
        let mut cells = 0;
        let mut combining = 0;
        let mut has_wide = false;
        for &width in widths {
            if width == 0 {
                combining += 1;
                if combining > MAX_COMBINING_CHARACTERS_PER_COLUMN {
                    return false;
                }
            } else {
                combining = 0;
            }
            has_wide |= width == 2;
            cells += usize::from(width);
        }
        let end_col = start_col + cells;
        debug_assert!(text.len() == widths.len() && widths[0] != 0);
        assert!(
            end_col <= self.columns,
            "TerminalRow.set_run(): start_col={start_col}, cells={cells}, columns={}",
            self.columns
        );
        let all_width_one = !has_wide && cells == text.len();

        // The part of `self.text` to replace.
        let mut start = start_col;
        let mut end = end_col;
        if self.has_non_one_width_chars {
            let Some(index) = self.cell_boundary(start_col) else {
                return false;
            };
            start = index;
            let mut column = start_col;
            let mut new_cells = widths.iter().filter(|&&width| width != 0);
            let mut new_column = start_col;
            end = start;
            while column < end_col {
                let width = wcwidth::width(self.text[end]);
                if has_wide {
                    // `set_char` keeps the marks of a cell that becomes the second half of
                    // a wide character, and styles this half if a wide one started there.
                    if width == 0 {
                        return false;
                    }
                    while new_column < column {
                        new_column += usize::from(*new_cells.next().unwrap());
                    }
                    if width == 2 && new_column > column {
                        return false;
                    }
                }
                column += width;
                end += 1;
            }
            if column > end_col {
                return false;
            }
            while end < self.space_used && wcwidth::width(self.text[end]) == 0 {
                if has_wide {
                    return false;
                }
                end += 1;
            }
        }

        self.bump_generation();
        if text_style::is_terminal_bitmap(style) {
            self.has_terminal_bitmap = true;
        }
        if !self.may_contain_bidi {
            self.may_contain_bidi = text.iter().any(|&c| char_may_require_bidi(c));
        }
        if has_wide {
            // The style of the second half only changes with a combining character.
            let mut column = start_col;
            for &width in widths {
                let styled = if width == 0 { column - 1 } else { column };
                self.style[styled] = style;
                column += usize::from(width);
            }
        } else {
            self.style[start_col..end_col].fill(style);
        }

        let new_end = start + text.len();
        if new_end != end {
            let new_space_used = new_end + (self.space_used - end);
            if new_space_used > self.text.len() {
                self.text.resize(new_space_used + self.columns, ' ');
            }
            self.text.copy_within(end..self.space_used, new_end);
            self.space_used = new_space_used;
        }
        self.text[start..new_end].copy_from_slice(text);

        if !all_width_one {
            self.has_non_one_width_chars = true;
        }
        if self.has_non_one_width_chars {
            let last = widths.iter().rposition(|&width| width != 0).unwrap();
            self.prev_cell_width = usize::from(widths[last]);
            self.prev_cell_col = end_col - self.prev_cell_width;
            self.prev_cell_idx = start + last;
            self.cache_col = end_col;
            self.cache_idx = new_end;
            self.cache_valid = true;
        }
        true
    }

    /// The index in `self.text` of the character that starts at `column`, or `None` if
    /// the column is the second half of a wide character.
    fn cell_boundary(&self, column: usize) -> Option<usize> {
        if self.cache_valid && self.cache_col == column {
            return Some(self.cache_idx);
        }
        let mut current = 0;
        for (index, &c) in self.text[..self.space_used].iter().enumerate() {
            let width = wcwidth::width(c);
            if width > 0 {
                if current >= column {
                    return (current == column).then_some(index);
                }
                current += width;
            }
        }
        None
    }

    #[inline]
    fn scan_cell_end(&self, base_idx: usize) -> usize {
        let mut end = base_idx + 1;
        while end < self.space_used && wcwidth::width(self.text[end]) == 0 {
            end += 1;
        }
        end
    }

    #[inline]
    fn insert_combining_at_cached_end(&mut self, code_point: char) {
        let combining_count = self.cache_idx - self.prev_cell_idx - 1;
        if combining_count >= MAX_COMBINING_CHARACTERS_PER_COLUMN {
            return;
        }
        let insert_idx = self.cache_idx;
        let tail_len = self.space_used - insert_idx;
        if self.space_used + 1 > self.text.len() {
            let mut new_text = vec![' '; self.text.len() + self.columns];
            new_text[..insert_idx].copy_from_slice(&self.text[..insert_idx]);
            new_text[insert_idx + 1..insert_idx + 1 + tail_len]
                .copy_from_slice(&self.text[insert_idx..self.space_used]);
            self.text = new_text;
        } else {
            self.text
                .copy_within(insert_idx..self.space_used, insert_idx + 1);
        }
        self.text[insert_idx] = code_point;
        self.space_used += 1;
        self.cache_idx += 1;
    }

    /// Sets the cell at `column` to `code_point` with the given `style`.
    pub fn set_char(&mut self, column: usize, code_point: char, style: u64) {
        if column >= self.style.len() {
            panic!(
                "TerminalRow.set_char(): column={column}, code_point={:?}, style={style}",
                code_point
            );
        }

        self.bump_generation();
        self.style[column] = style;

        if !self.has_terminal_bitmap && text_style::is_terminal_bitmap(style) {
            self.has_terminal_bitmap = true;
        }
        if !self.may_contain_bidi && char_may_require_bidi(code_point) {
            self.may_contain_bidi = true;
        }

        let new_code_point_display_width = wcwidth::width(code_point);

        // Fast path when we don't have any chars with width != 1.
        if !self.has_non_one_width_chars {
            if new_code_point_display_width != 1 {
                self.has_non_one_width_chars = true;
                // Before mutating `self.text`, every column maps 1:1 to its char index.
                self.cache_valid = true;
                if new_code_point_display_width == 0 {
                    self.prev_cell_col = column;
                    self.prev_cell_idx = column;
                    self.prev_cell_width = 1;
                    self.cache_col = column + 1;
                    self.cache_idx = column + 1;
                } else {
                    self.cache_col = column;
                    self.cache_idx = column;
                    self.prev_cell_width = 0;
                }
            } else {
                self.text[column] = code_point;
                return;
            }
        }

        let new_is_combining = new_code_point_display_width == 0;

        // O(1) fast path for attaching combining marks (e.g. Arabic harakat) to
        // the immediately preceding cell.
        if new_is_combining
            && self.cache_valid
            && self.prev_cell_width > 0
            && (column == self.prev_cell_col
                || (self.prev_cell_width == 2 && column == self.prev_cell_col + 1))
        {
            self.insert_combining_at_cached_end(code_point);
            return;
        }

        // O(1) sequential cell-boundary check for non-combining writes.
        let sequential_boundary_hit =
            !new_is_combining && self.cache_valid && column == self.cache_col;

        let mut column = column;
        let old_start_of_column_index;
        let old_code_point_display_width;
        let old_end_of_column_index;

        if sequential_boundary_hit {
            let start_idx = self.cache_idx;
            let old_w = wcwidth::width(self.text[start_idx]);
            let end_idx = self.scan_cell_end(start_idx);

            // Check if overwriting the first half of a wide char in `column + 1`.
            if new_code_point_display_width == 2
                && old_w == 1
                && column + 1 < self.columns
                && end_idx < self.space_used
                && wcwidth::width(self.text[end_idx]) == 2
            {
                self.cache_valid = false;
                self.set_char(column + 1, ' ', style);
                let recomputed_start = self.find_start_of_column(column);
                old_start_of_column_index = recomputed_start;
                old_code_point_display_width = wcwidth::width(self.text[recomputed_start]);
                old_end_of_column_index = self.scan_cell_end(recomputed_start);
            } else {
                old_start_of_column_index = start_idx;
                old_code_point_display_width = old_w;
                old_end_of_column_index = end_idx;
            }
        } else {
            self.cache_valid = false;
            let was_extra_col_for_wide_char =
                column > 0 && self.wide_display_character_starting_at(column - 1);

            if new_is_combining {
                // When standing at second half of wide character and inserting
                // combining: attach to the wide character.
                if was_extra_col_for_wide_char {
                    column -= 1;
                }
            } else {
                // Check if we are overwriting the second half of a wide character
                // starting at the previous column.
                if was_extra_col_for_wide_char {
                    self.set_char(column - 1, ' ', style);
                }
                // Check if we are overwriting the first half of a wide character
                // starting at the next column.
                let overwriting_wide_char_in_next_column = new_code_point_display_width == 2
                    && self.wide_display_character_starting_at(column + 1);
                if overwriting_wide_char_in_next_column {
                    self.set_char(column + 1, ' ', style);
                }
            }

            old_start_of_column_index = self.find_start_of_column(column);
            old_code_point_display_width = wcwidth::width(self.text[old_start_of_column_index]);
            old_end_of_column_index = self.scan_cell_end(old_start_of_column_index);
        }

        // The number of characters in the text array this column uses now.
        let old_characters_used_for_column = old_end_of_column_index - old_start_of_column_index;

        // If MAX_COMBINING_CHARACTERS_PER_COLUMN already exist in the column,
        // then ignore adding additional combining characters.
        if new_is_combining {
            let combining_chars_count = wcwidth::zero_width_chars_count(
                &self.text,
                old_start_of_column_index,
                old_start_of_column_index + old_characters_used_for_column,
            );
            if combining_chars_count >= MAX_COMBINING_CHARACTERS_PER_COLUMN {
                return;
            }
        }

        // Find how many characters this column will need.
        let mut new_characters_used_for_column = 1;
        if new_is_combining {
            // Combining characters are added to the contents of the column
            // instead of overwriting them, so that they modify the existing
            // contents.
            new_characters_used_for_column += old_characters_used_for_column;
        }

        let old_next_column_index = old_start_of_column_index + old_characters_used_for_column;
        let new_next_column_index = old_start_of_column_index + new_characters_used_for_column;

        let char_difference =
            new_characters_used_for_column as isize - old_characters_used_for_column as isize;
        if char_difference > 0 {
            // Shift the rest of the line right.
            let old_characters_after_column = self.space_used - old_next_column_index;
            if self.space_used + char_difference as usize > self.text.len() {
                // We need to grow the array.
                let mut new_text = vec![' '; self.text.len() + self.columns];
                new_text[..old_next_column_index]
                    .copy_from_slice(&self.text[..old_next_column_index]);
                new_text
                    [new_next_column_index..new_next_column_index + old_characters_after_column]
                    .copy_from_slice(
                        &self.text[old_next_column_index
                            ..old_next_column_index + old_characters_after_column],
                    );
                self.text = new_text;
            } else {
                self.text.copy_within(
                    old_next_column_index..old_next_column_index + old_characters_after_column,
                    new_next_column_index,
                );
            }
        } else if char_difference < 0 {
            // Shift the rest of the line left.
            self.text.copy_within(
                old_next_column_index..self.space_used,
                new_next_column_index,
            );
        }
        self.space_used = (self.space_used as isize + char_difference) as usize;

        // Store char. A combining character is stored at the end of the
        // existing contents so that it modifies them.
        self.text[old_start_of_column_index
            + if new_is_combining {
                old_characters_used_for_column
            } else {
                0
            }] = code_point;

        let mut leaves_combining = false;
        if old_code_point_display_width == 2 && new_code_point_display_width == 1 {
            // Replace second half of wide char with a space, which means that
            // we actually add a ' ' character.
            if self.space_used + 1 > self.text.len() {
                let mut new_text = vec![' '; self.text.len() + self.columns];
                new_text[..new_next_column_index]
                    .copy_from_slice(&self.text[..new_next_column_index]);
                new_text[new_next_column_index + 1
                    ..new_next_column_index + 1 + (self.space_used - new_next_column_index)]
                    .copy_from_slice(&self.text[new_next_column_index..self.space_used]);
                self.text = new_text;
            } else {
                self.text.copy_within(
                    new_next_column_index..self.space_used,
                    new_next_column_index + 1,
                );
            }
            self.text[new_next_column_index] = ' ';

            self.space_used += 1;
        } else if old_code_point_display_width == 1 && new_code_point_display_width == 2 {
            if column == self.columns - 1 {
                panic!("Cannot put wide character in last column");
            } else if column == self.columns - 2 {
                // Truncate the line to the second part of this wide char.
                self.space_used = new_next_column_index;
            } else {
                // Overwrite the contents of the next column, which means we
                // actually remove characters. Due to the check at the
                // beginning of this method we know that we are not
                // overwriting a wide char.
                let next_len = 1;
                self.text.copy_within(
                    new_next_column_index + next_len..self.space_used,
                    new_next_column_index,
                );
                self.space_used -= next_len;
                // Its combining characters stay and now belong to the wide character, so
                // the next column does not start here.
                leaves_combining = new_next_column_index < self.space_used
                    && wcwidth::width(self.text[new_next_column_index]) == 0;
            }
        }

        // Refresh the sequential cursor cache for the next write on this row.
        if new_is_combining {
            self.prev_cell_col = column;
            self.prev_cell_idx = old_start_of_column_index;
            self.prev_cell_width = old_code_point_display_width;
            self.cache_col = column + old_code_point_display_width;
            self.cache_idx = new_next_column_index;
            self.cache_valid = true;
        } else {
            self.prev_cell_col = column;
            self.prev_cell_idx = old_start_of_column_index;
            self.prev_cell_width = new_code_point_display_width;
            self.cache_col = column + new_code_point_display_width;
            self.cache_idx = new_next_column_index;
            self.cache_valid = !leaves_combining;
        }
    }

    /// Whether this row only contains spaces.
    pub fn is_blank(&self) -> bool {
        self.text[..self.space_used].iter().all(|&c| c == ' ')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::text_style;
    use crate::wcwidth;

    /// One Rust char, display width two (CJK ideographs).
    const ONE_CHAR_DISPLAY_WIDTH_TWO_1: u32 = 0x679C;
    const ONE_CHAR_DISPLAY_WIDTH_TWO_2: u32 = 0x679D;
    /// Supplementary code points with display width two.
    const TWO_CHARS_DISPLAY_WIDTH_TWO_1: u32 = 0x2070E;
    const TWO_CHARS_DISPLAY_WIDTH_TWO_2: u32 = 0x20731;
    /// Supplementary code points (musical symbols) with display width one.
    const TWO_CHARS_DISPLAY_WIDTH_ONE_1: u32 = 0x1D11E;
    const TWO_CHARS_DISPLAY_WIDTH_ONE_2: u32 = 0x1D11F;
    /// A combining character.
    const DIARESIS_CODEPOINT: u32 = 0x0308;

    const COLUMNS: usize = 80;

    fn c(code_point: u32) -> char {
        char::from_u32(code_point).expect("valid code point")
    }

    fn new_row() -> TerminalRow {
        TerminalRow::new(COLUMNS, text_style::NORMAL)
    }

    fn assert_line_starts_with(row: &TerminalRow, code_points: &[u32]) {
        for (i, &expected) in code_points.iter().enumerate() {
            let actual = row.text()[i] as u32;
            assert_eq!(expected, actual, "Differing a code point index={i}");
        }
    }

    fn assert_column_char_indices_start_with(row: &TerminalRow, indices: &[usize]) {
        for (i, &expected) in indices.iter().enumerate() {
            let actual = row.find_start_of_column(i);
            assert_eq!(expected, actual, "At index={i}");
        }
    }

    #[test]
    fn simple_diaresis() {
        let mut row = new_row();
        row.set_char(0, c(DIARESIS_CODEPOINT), 0);
        assert_eq!(81, row.space_used());
        row.set_char(0, c(DIARESIS_CODEPOINT), 0);
        assert_eq!(82, row.space_used());
        assert_line_starts_with(
            &row,
            &[
                ' ' as u32,
                DIARESIS_CODEPOINT,
                DIARESIS_CODEPOINT,
                ' ' as u32,
            ],
        );
    }

    #[test]
    fn static_constants() {
        assert_eq!(2, wcwidth::width(c(ONE_CHAR_DISPLAY_WIDTH_TWO_1)));
        assert_eq!(2, wcwidth::width(c(ONE_CHAR_DISPLAY_WIDTH_TWO_2)));

        assert_eq!(1, wcwidth::width(c(TWO_CHARS_DISPLAY_WIDTH_ONE_1)));
        assert_eq!(1, wcwidth::width(c(TWO_CHARS_DISPLAY_WIDTH_ONE_2)));

        assert_eq!(2, wcwidth::width(c(TWO_CHARS_DISPLAY_WIDTH_TWO_1)));
        assert_eq!(2, wcwidth::width(c(TWO_CHARS_DISPLAY_WIDTH_TWO_2)));

        assert_eq!(0, wcwidth::width(c(DIARESIS_CODEPOINT)));
    }

    #[test]
    fn one_column() {
        let mut row = new_row();
        assert_eq!(0, row.find_start_of_column(0));
        row.set_char(0, 'a', 0);
        assert_eq!(0, row.find_start_of_column(0));
    }

    #[test]
    fn ascii() {
        let mut row = new_row();
        assert_eq!(0, row.find_start_of_column(0));
        row.set_char(0, 'a', 0);
        assert_line_starts_with(&row, &['a' as u32, ' ' as u32, ' ' as u32]);
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(80, row.space_used());
        row.set_char(0, 'b', 0);
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));
        assert_eq!(80, row.space_used());
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3]);

        let some_chars = ['a', 'c', 'e', '4', '5', '6', '7', '8'];

        let mut raw_line = [' '; 80];
        // Deterministic PRNG so the test is reproducible.
        let mut state: u64 = 0x5EED_1234;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..1000 {
            let line_index = (next() as usize) % raw_line.len();
            let char_index = (next() as usize) % some_chars.len();
            raw_line[line_index] = some_chars[char_index];
            row.set_char(line_index, some_chars[char_index], 0);
        }
        for (i, (&expected, &actual)) in raw_line.iter().zip(row.text().iter()).enumerate() {
            assert_eq!(expected, actual, "at index {i}");
        }
    }

    #[test]
    fn unicode() {
        let mut row = new_row();
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(80, row.space_used());

        row.set_char(0, c(TWO_CHARS_DISPLAY_WIDTH_ONE_1), 0);
        // Java expects 81 here because it counts UTF-16 units and this
        // supplementary code point occupies two units. Rust counts code
        // points, so replacing one space with one code point keeps the count.
        assert_eq!(80, row.space_used());
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_line_starts_with(
            &row,
            &[TWO_CHARS_DISPLAY_WIDTH_ONE_1, ' ' as u32, ' ' as u32],
        );
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3]);

        row.set_char(0, 'a', 0);
        assert_eq!(80, row.space_used());
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_line_starts_with(&row, &['a' as u32, ' ' as u32, ' ' as u32]);
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3]);

        row.set_char(0, c(TWO_CHARS_DISPLAY_WIDTH_ONE_1), 0);
        row.set_char(1, 'a', 0);
        assert_line_starts_with(
            &row,
            &[TWO_CHARS_DISPLAY_WIDTH_ONE_1, 'a' as u32, ' ' as u32],
        );

        row.set_char(0, c(TWO_CHARS_DISPLAY_WIDTH_ONE_1), 0);
        row.set_char(1, c(TWO_CHARS_DISPLAY_WIDTH_ONE_2), 0);
        assert_line_starts_with(
            &row,
            &[
                TWO_CHARS_DISPLAY_WIDTH_ONE_1,
                TWO_CHARS_DISPLAY_WIDTH_ONE_2,
                ' ' as u32,
            ],
        );
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3]);
        // Java counts UTF-16 units (82), Rust counts code points (80).
        assert_eq!(80, row.space_used());
    }

    #[test]
    fn double_width() {
        let mut row = new_row();
        row.set_char(0, 'a', 0);
        row.set_char(1, c(ONE_CHAR_DISPLAY_WIDTH_TWO_2), 0);
        assert_line_starts_with(
            &row,
            &['a' as u32, ONE_CHAR_DISPLAY_WIDTH_TWO_2, ' ' as u32],
        );
        assert_column_char_indices_start_with(&row, &[0, 1, 1, 2]);
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_line_starts_with(
            &row,
            &[ONE_CHAR_DISPLAY_WIDTH_TWO_1, ' ' as u32, ' ' as u32],
        );
        assert_column_char_indices_start_with(&row, &[0, 0, 1, 2]);

        row.set_char(0, ' ', 0);
        assert_line_starts_with(&row, &[' ' as u32, ' ' as u32, ' ' as u32, ' ' as u32]);
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3, 4]);
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        row.set_char(2, c(ONE_CHAR_DISPLAY_WIDTH_TWO_2), 0);
        assert_line_starts_with(
            &row,
            &[ONE_CHAR_DISPLAY_WIDTH_TWO_1, ONE_CHAR_DISPLAY_WIDTH_TWO_2],
        );
        assert_column_char_indices_start_with(&row, &[0, 0, 1, 1, 2]);
        row.set_char(0, 'a', 0);
        assert_line_starts_with(
            &row,
            &[
                'a' as u32,
                ' ' as u32,
                ONE_CHAR_DISPLAY_WIDTH_TWO_2,
                ' ' as u32,
            ],
        );
    }

    /// Just as [`double_width`] but for supplementary (wide) characters.
    #[test]
    fn double_width_surrogate() {
        let mut row = new_row();
        row.set_char(0, 'a', 0);
        assert_column_char_indices_start_with(&row, &[0, 1, 2, 3, 4]);

        row.set_char(1, c(TWO_CHARS_DISPLAY_WIDTH_TWO_2), 0);
        assert_column_char_indices_start_with(&row, &[0, 1, 1, 2, 3]);
        assert_line_starts_with(
            &row,
            &['a' as u32, TWO_CHARS_DISPLAY_WIDTH_TWO_2, ' ' as u32],
        );
        row.set_char(0, c(TWO_CHARS_DISPLAY_WIDTH_TWO_1), 0);
        assert_column_char_indices_start_with(&row, &[0, 0, 1, 2, 3]);
        assert_line_starts_with(
            &row,
            &[
                TWO_CHARS_DISPLAY_WIDTH_TWO_1,
                ' ' as u32,
                ' ' as u32,
                ' ' as u32,
            ],
        );

        row.set_char(0, ' ', 0);
        assert_line_starts_with(&row, &[' ' as u32, ' ' as u32, ' ' as u32, ' ' as u32]);
        row.set_char(0, c(TWO_CHARS_DISPLAY_WIDTH_TWO_1), 0);
        row.set_char(1, c(TWO_CHARS_DISPLAY_WIDTH_TWO_2), 0);
        assert_line_starts_with(
            &row,
            &[' ' as u32, TWO_CHARS_DISPLAY_WIDTH_TWO_2, ' ' as u32],
        );
        row.set_char(0, 'a', 0);
        assert_line_starts_with(
            &row,
            &['a' as u32, TWO_CHARS_DISPLAY_WIDTH_TWO_2, ' ' as u32],
        );
    }

    #[test]
    fn generation_bumps_on_mutations() {
        let mut row1 = new_row();
        let row2 = new_row();
        assert_ne!(0, row1.generation());
        assert_ne!(row1.generation(), row2.generation());

        let g0 = row1.generation();
        row1.set_char(0, 'a', 0);
        let g1 = row1.generation();
        assert!(g1 > g0);

        row1.set_style(0, 1);
        let g2 = row1.generation();
        assert!(g2 > g1);
        // Setting the same style is a no-op and keeps the generation stable.
        row1.set_style(0, 1);
        assert_eq!(g2, row1.generation());

        row1.set_line_wrap(true);
        let g3 = row1.generation();
        assert!(g3 > g2);
        row1.set_line_wrap(true);
        assert_eq!(g3, row1.generation());

        row1.clear(0);
        assert!(row1.generation() > g3);
    }

    #[test]
    fn replacement_char() {
        let mut row = new_row();
        row.set_char(0, '\u{FFFD}', 0);
        row.set_char(1, 'Y', 0);
        assert_line_starts_with(&row, &[0xFFFD, 'Y' as u32, ' ' as u32, ' ' as u32]);
    }

    #[test]
    fn surrogate_chars_with_normal_display_width() {
        // These are supplementary code points with a display width of one.
        let first = 0x1D306;
        let second = 0x1D307;

        let mut row = new_row();
        row.set_char(0, c(second), 0);
        assert_eq!(second, row.text()[0] as u32);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(1, row.find_start_of_column(1));

        row.set_char(0, c(first), 0);
        assert_eq!(first, row.text()[0] as u32);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(1, row.find_start_of_column(1));

        row.set_char(1, c(second), 0);
        row.set_char(2, 'a', 0);
        assert_eq!(first, row.text()[0] as u32);
        assert_eq!(second, row.text()[1] as u32);
        assert_eq!('a', row.text()[2]);
        assert_eq!(' ', row.text()[3]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));
        assert_eq!(3, row.find_start_of_column(3));
        assert_eq!(4, row.find_start_of_column(4));

        row.set_char(0, ' ', 0);
        assert_eq!(' ', row.text()[0]);
        assert_eq!(second, row.text()[1] as u32);
        assert_eq!('a', row.text()[2]);
        assert_eq!(' ', row.text()[3]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));
        assert_eq!(3, row.find_start_of_column(3));
        assert_eq!(4, row.find_start_of_column(4));

        for i in 0..80 {
            row.set_char(i, c(if i % 2 == 0 { first } else { second }), 0);
        }
        for i in 0..80 {
            let idx = row.find_start_of_column(i);
            assert_eq!(
                if i % 2 == 0 { first } else { second },
                row.text()[idx] as u32
            );
        }
        for i in 0..80 {
            row.set_char(i, if i % 2 == 0 { 'a' } else { 'b' }, 0);
        }
        for i in 0..80 {
            let idx = row.find_start_of_column(i);
            assert_eq!(i, idx);
            assert_eq!(if i % 2 == 0 { 'a' } else { 'b' }, row.text()[i]);
        }
    }

    #[test]
    fn overwriting_double_display_width_with_normal_display_width() {
        let mut row = new_row();
        // Initial "OO "
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(0, row.find_start_of_column(1));
        assert_eq!(1, row.find_start_of_column(2));

        // Setting first column to a clears second: "a  "
        row.set_char(0, 'a', 0);
        assert_eq!('a', row.text()[0]);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));

        // Back to initial "OO "
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(0, row.find_start_of_column(1));
        assert_eq!(1, row.find_start_of_column(2));

        // Setting first column to a clears first: " a "
        row.set_char(1, 'a', 0);
        assert_eq!(' ', row.text()[0]);
        assert_eq!('a', row.text()[1]);
        assert_eq!(' ', row.text()[2]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));
    }

    #[test]
    fn overwriting_double_display_width_with_self() {
        let mut row = new_row();
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(0, row.find_start_of_column(1));
        assert_eq!(1, row.find_start_of_column(2));
    }

    #[test]
    fn normal_chars_with_double_display_width() {
        assert_ne!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, ONE_CHAR_DISPLAY_WIDTH_TWO_2);
        assert_eq!(2, wcwidth::width(c(ONE_CHAR_DISPLAY_WIDTH_TWO_1)));
        assert_eq!(2, wcwidth::width(c(ONE_CHAR_DISPLAY_WIDTH_TWO_2)));

        let mut row = new_row();
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!(0, row.find_start_of_column(1));
        assert_eq!(' ', row.text()[1]);

        row.set_char(0, 'a', 0);
        assert_eq!('a', row.text()[0]);
        assert_eq!(' ', row.text()[1]);
        assert_eq!(1, row.find_start_of_column(1));

        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        // The first character fills both first columns.
        assert_eq!(0, row.find_start_of_column(1));
        row.set_char(2, 'a', 0);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!('a', row.text()[1]);
        assert_eq!(1, row.find_start_of_column(2));

        row.set_char(0, 'c', 0);
        assert_eq!('c', row.text()[0]);
        assert_eq!(' ', row.text()[1]);
        assert_eq!('a', row.text()[2]);
        assert_eq!(' ', row.text()[3]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(2, row.find_start_of_column(2));
    }

    #[test]
    fn normal_chars_with_double_display_width_overlapping() {
        let mut row = new_row();
        row.set_char(0, c(ONE_CHAR_DISPLAY_WIDTH_TWO_1), 0);
        row.set_char(2, c(ONE_CHAR_DISPLAY_WIDTH_TWO_2), 0);
        row.set_char(4, 'a', 0);
        // "OOAAa    "
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(0, row.find_start_of_column(1));
        assert_eq!(1, row.find_start_of_column(2));
        assert_eq!(1, row.find_start_of_column(3));
        assert_eq!(2, row.find_start_of_column(4));
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_1, row.text()[0] as u32);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_2, row.text()[1] as u32);
        assert_eq!('a', row.text()[2]);
        assert_eq!(' ', row.text()[3]);

        row.set_char(1, c(ONE_CHAR_DISPLAY_WIDTH_TWO_2), 0);
        // " AA a    "
        assert_eq!(' ', row.text()[0]);
        assert_eq!(ONE_CHAR_DISPLAY_WIDTH_TWO_2, row.text()[1] as u32);
        assert_eq!(' ', row.text()[2]);
        assert_eq!('a', row.text()[3]);
        assert_eq!(' ', row.text()[4]);
        assert_eq!(0, row.find_start_of_column(0));
        assert_eq!(1, row.find_start_of_column(1));
        assert_eq!(1, row.find_start_of_column(2));
        assert_eq!(2, row.find_start_of_column(3));
        assert_eq!(3, row.find_start_of_column(4));
    }

    /// https://github.com/jackpal/Android-Terminal-Emulator/issues/145
    #[test]
    fn crash_ate145() {
        // 0xC2541 is unassigned; it has display width 1.
        assert_eq!(1, wcwidth::width(c(0xC2541)));
        assert_eq!(2, wcwidth::width(c(0x73EE)));
        assert_eq!(0, wcwidth::width('\u{009F}'));

        let points = [
            0xC2541u32, 'a' as u32, '8' as u32, 0x73EE, 0x009F, 0x881F, 0x8324, 0xD4C9, 0xFFFD,
            'B' as u32, 0x009B, 0x61C9, 'Z' as u32,
        ];
        let mut row = new_row();
        let mut current_column = 0usize;
        for &point in &points {
            let point = c(point);
            row.set_char(current_column, point, 0);
            current_column += wcwidth::width(point);
        }
    }

    #[test]
    fn normalization() {
        let mut row = new_row();
        row.set_char(0, 'n', 0);
        assert_eq!(80, row.space_used());
        row.set_char(0, c(0x0303), 0);
        assert_eq!(81, row.space_used());
        assert_line_starts_with(&row, &['n' as u32, 0x0303, ' ' as u32]);
    }

    #[test]
    fn insert_wide_at_last_column() {
        let mut row = new_row();
        row.set_char(COLUMNS - 2, 'Z', 0);
        row.set_char(COLUMNS - 1, 'a', 0);
        assert_eq!('Z', row.text()[row.find_start_of_column(COLUMNS - 2)]);
        assert_eq!('a', row.text()[row.find_start_of_column(COLUMNS - 1)]);
        row.set_char(COLUMNS - 1, 'ö', 0);
        assert_eq!('Z', row.text()[row.find_start_of_column(COLUMNS - 2)]);
        assert_eq!('ö', row.text()[row.find_start_of_column(COLUMNS - 1)]);
    }
}
