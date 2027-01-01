//! A circular buffer of [`TerminalRow`]s — port of `TerminalBuffer.java`.
//!
//! Keeps track of what is visible on the logical screen and the scroll
//! history. See [`TerminalBuffer::external_to_internal_row`] for how to map
//! from logical screen rows to array indices.
//!
//! Null (never allocated) rows are represented by `None` entries, and image
//! (bitmap/sixel) content by [`TerminalImage`]. The sixel and image protocol
//! parsing itself is ported separately; this module manages the lifecycles.

use std::collections::HashMap;
use std::time::Instant;

use crate::emulator::sixel::TerminalSixel;
use crate::screen::text_style;
use crate::screen::{TerminalImage, TerminalRow, MAX_BITMAP_SIZE};
use crate::wcwidth;

/// The bitmap number start for the image map keys.
pub const TERMINAL_BITMAP_NUM_START: i32 = 0;
/// The bitmap number end for the image map keys.
pub const TERMINAL_BITMAP_NUM_END: i32 = i32::MAX;

pub struct TerminalBuffer {
    lines: Vec<Option<Box<TerminalRow>>>,
    /// The length of `lines`.
    total_rows: usize,
    /// The number of rows and columns visible on the screen.
    screen_rows: usize,
    columns: usize,
    /// The number of rows kept in history.
    active_transcript_rows: usize,
    /// The index in the circular buffer where the visible screen starts.
    screen_first_row: usize,
    /// The map from bitmap number to the [`TerminalImage`] loaded in the
    /// terminal.
    bitmaps: HashMap<i32, TerminalImage>,
    /// The time since the last garbage collection of loaded images.
    bitmaps_last_gc: Instant,
    /// Bumped whenever the set of loaded images changes, so embedders can
    /// invalidate their copies of the image pixels.
    bitmaps_generation: u64,
    /// Monotonically bumped on any screen mutation so renderers can check in O(1)
    /// whether the visible buffer changed.
    screen_generation: u64,
    /// The sixel currently being received, if any.
    current_sixel: Option<TerminalSixel>,
}

impl TerminalBuffer {
    /// The width of the screen in characters.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// The height of just the visible screen.
    pub fn screen_rows(&self) -> usize {
        self.screen_rows
    }

    /// The height of the entire text area in rows, including the transcript.
    pub fn total_rows(&self) -> usize {
        self.total_rows
    }

    /// Creates a transcript screen.
    ///
    /// * `columns` — the width of the screen in characters.
    /// * `total_rows` — the height of the entire text area in rows, including
    ///   the transcript holding lines scrolled off the top of the screen.
    /// * `screen_rows` — the height of just the visible screen.
    pub fn new(columns: usize, total_rows: usize, screen_rows: usize) -> Self {
        let mut buffer = Self {
            lines: (0..total_rows).map(|_| None).collect(),
            total_rows,
            screen_rows,
            columns,
            active_transcript_rows: 0,
            screen_first_row: 0,
            bitmaps: HashMap::new(),
            bitmaps_last_gc: Instant::now(),
            bitmaps_generation: 0,
            screen_generation: 1,
            current_sixel: None,
        };
        buffer.block_set(0, 0, columns, screen_rows, ' ', text_style::NORMAL);
        buffer
    }

    pub fn get_transcript_text(&self) -> String {
        trim_java(&self.get_selected_text(
            0,
            -(self.active_transcript_rows as i32),
            self.columns as i32,
            self.screen_rows as i32,
        ))
        .to_string()
    }

    pub fn get_transcript_text_without_joined_lines(&self) -> String {
        trim_java(&self.get_selected_text_join_back(
            0,
            -(self.active_transcript_rows as i32),
            self.columns as i32,
            self.screen_rows as i32,
            false,
        ))
        .to_string()
    }

    pub fn get_transcript_text_with_full_lines_joined(&self) -> String {
        trim_java(&self.get_selected_text_full(
            0,
            -(self.active_transcript_rows as i32),
            self.columns as i32,
            self.screen_rows as i32,
            true,
            true,
        ))
        .to_string()
    }

    pub fn get_selected_text(&self, sel_x1: i32, sel_y1: i32, sel_x2: i32, sel_y2: i32) -> String {
        self.get_selected_text_join_back(sel_x1, sel_y1, sel_x2, sel_y2, true)
    }

    pub fn get_selected_text_join_back(
        &self,
        sel_x1: i32,
        sel_y1: i32,
        sel_x2: i32,
        sel_y2: i32,
        join_back_lines: bool,
    ) -> String {
        self.get_selected_text_full(sel_x1, sel_y1, sel_x2, sel_y2, join_back_lines, false)
    }

    pub fn get_selected_text_full(
        &self,
        sel_x1: i32,
        sel_y1: i32,
        sel_x2: i32,
        sel_y2: i32,
        join_back_lines: bool,
        join_full_lines: bool,
    ) -> String {
        self.selected_text_chars(
            sel_x1,
            sel_y1,
            sel_x2,
            sel_y2,
            join_back_lines,
            join_full_lines,
        )
        .into_iter()
        .collect()
    }

    fn selected_text_chars(
        &self,
        sel_x1: i32,
        sel_y1: i32,
        sel_x2: i32,
        sel_y2: i32,
        join_back_lines: bool,
        join_full_lines: bool,
    ) -> Vec<char> {
        let mut builder = Vec::new();
        let columns = self.columns as i32;

        let sel_y1 = i32::max(sel_y1, -(self.active_transcript_rows as i32));
        let sel_y2 = i32::min(sel_y2, self.screen_rows as i32 - 1);

        for row in sel_y1..=sel_y2 {
            let x1 = if row == sel_y1 { sel_x1 } else { 0 };
            let x2 = if row == sel_y2 {
                i32::min(sel_x2 + 1, columns)
            } else {
                columns
            };

            let line = match self.lines[self.external_to_internal_row(row)].as_ref() {
                Some(line) => line,
                None => {
                    // Unallocated rows are blank; treat them as an empty
                    // non-wrapped line.
                    if row < sel_y2 && row < self.screen_rows as i32 - 1 {
                        builder.push('\n');
                    }
                    continue;
                }
            };

            let x1_index = line.find_start_of_column(x1 as usize);
            let mut x2_index = if (x2 as usize) < self.columns {
                line.find_start_of_column(x2 as usize)
            } else {
                line.space_used()
            };
            if x2_index == x1_index {
                // Selected the start of a wide character.
                x2_index = line.find_start_of_column((x2 + 1) as usize);
            }

            let line_text = line.text();
            let mut last_printing_char_index: i32 = -1;
            let row_line_wrap = self.get_line_wrap(row);
            if row_line_wrap && x2 == columns {
                // If the line was wrapped, we shouldn't lose trailing space.
                last_printing_char_index = x2_index as i32 - 1;
            } else {
                for (i, &c) in line_text.iter().enumerate().take(x2_index).skip(x1_index) {
                    if c != ' ' {
                        last_printing_char_index = i as i32;
                    }
                }
            }

            let len = last_printing_char_index - x1_index as i32 + 1;
            if last_printing_char_index != -1 && len > 0 {
                builder.extend_from_slice(&line_text[x1_index..(x1_index as i32 + len) as usize]);
            }

            let line_fills_width = last_printing_char_index == x2_index as i32 - 1;
            if (!join_back_lines || !row_line_wrap)
                && (!join_full_lines || !line_fills_width)
                && row < sel_y2
                && row < self.screen_rows as i32 - 1
            {
                builder.push('\n');
            }
        }
        builder
    }

    pub fn get_word_at_location(&self, x: i32, y: i32) -> String {
        if x < 0
            || x >= self.columns as i32
            || y < -(self.active_transcript_rows as i32)
            || y >= self.screen_rows as i32
        {
            return String::new();
        }

        // Set y1 and y2 to the lines where the wrapped line starts and ends.
        let mut y1 = y;
        let mut y2 = y;
        while y1 > -(self.active_transcript_rows as i32)
            && !self
                .selected_text_chars(0, y1 - 1, self.columns as i32, y, true, true)
                .contains(&'\n')
        {
            y1 -= 1;
        }
        while y2 < self.screen_rows as i32 - 1
            && !self
                .selected_text_chars(0, y, self.columns as i32, y2 + 1, true, true)
                .contains(&'\n')
        {
            y2 += 1;
        }

        // Get the text for the whole wrapped line.
        let text = self.selected_text_chars(0, y1, self.columns as i32, y2, true, true);
        // The index of x in text.
        let mut text_offset = match self.lines[self.external_to_internal_row(y)].as_ref() {
            Some(line) => line.find_start_of_column(x as usize),
            None => return String::new(),
        };
        for row in y1..y {
            text_offset += match self.lines[self.external_to_internal_row(row)].as_ref() {
                Some(line) => line.space_used(),
                None => 0,
            };
        }

        if text_offset >= text.len() {
            // The click was to the right of the last word on the line, so
            // there's no word to return.
            return String::new();
        }

        // Set x1 and x2 to the indices of the last space before x and the
        // first space after x in text respectively.
        let x1 = text[..=text_offset]
            .iter()
            .rposition(|&c| c == ' ')
            .map(|i| i as i32)
            .unwrap_or(-1);
        let x2 = text[text_offset..]
            .iter()
            .position(|&c| c == ' ')
            .map(|i| (i + text_offset) as i32)
            .unwrap_or(text.len() as i32);

        if x1 == x2 {
            // The click was on a space, so there's no word to return.
            return String::new();
        }
        text[(x1 + 1) as usize..x2 as usize].iter().collect()
    }

    pub fn active_transcript_rows(&self) -> usize {
        self.active_transcript_rows
    }

    pub fn active_rows(&self) -> usize {
        self.active_transcript_rows + self.screen_rows
    }

    /// Converts a row value from the public external coordinate system to the
    /// internal private coordinate system.
    ///
    /// * External coordinate system: `-active_transcript_rows` to
    ///   `screen_rows - 1`, with the screen being `0..screen_rows - 1`.
    /// * Internal coordinate system: the `screen_rows` lines starting at
    ///   `screen_first_row` comprise the screen, while the
    ///   `active_transcript_rows` lines ending at `screen_first_row - 1` form
    ///   the transcript (as a circular buffer).
    pub fn external_to_internal_row(&self, external_row: i32) -> usize {
        if external_row < -(self.active_transcript_rows as i32)
            || external_row > self.screen_rows as i32
        {
            panic!(
                "extRow={external_row}, mScreenRows={}, mActiveTranscriptRows={}",
                self.screen_rows, self.active_transcript_rows
            );
        }
        let internal_row = self.screen_first_row as i64 + external_row as i64;
        if internal_row < 0 {
            (self.total_rows as i64 + internal_row) as usize
        } else {
            (internal_row as usize) % self.total_rows
        }
    }

    /// Monotonic counter bumped whenever any row or layout in this buffer mutates.
    #[inline]
    pub fn screen_generation(&self) -> u64 {
        self.screen_generation
    }

    /// Whether any Sixel/iTerm2 bitmaps are currently retained in this buffer.
    #[inline]
    pub fn has_bitmaps(&self) -> bool {
        !self.bitmaps.is_empty()
    }

    pub fn set_line_wrap(&mut self, row: i32) {
        let row = self.external_to_internal_row(row);
        if let Some(line) = self.lines[row].as_mut() {
            line.set_line_wrap(true);
            self.screen_generation = self.screen_generation.wrapping_add(1);
        }
    }

    pub fn get_line_wrap(&self, row: i32) -> bool {
        self.lines[self.external_to_internal_row(row)]
            .as_ref()
            .is_some_and(|line| line.line_wrap())
    }

    pub fn clear_line_wrap(&mut self, row: i32) {
        let row = self.external_to_internal_row(row);
        if let Some(line) = self.lines[row].as_mut() {
            line.set_line_wrap(false);
            self.screen_generation = self.screen_generation.wrapping_add(1);
        }
    }

    /// Resizes the screen which this transcript backs. Currently, this only
    /// works if the number of columns does not change or the rows expand
    /// (that is, it only works when shrinking the number of rows).
    ///
    /// * `cursor` — a `(column, row)` pair with the cursor location.
    pub fn resize(
        &mut self,
        new_columns: usize,
        new_rows: usize,
        new_total_rows: usize,
        cursor: &mut [i32; 2],
        current_style: u64,
        alt_screen: bool,
    ) {
        // new_rows > total_rows should not normally happen since total_rows
        // is TRANSCRIPT_ROWS (10000):
        if new_columns == self.columns && new_rows <= self.total_rows {
            // Fast resize where just the rows changed.
            let mut shift_down_of_top_row = self.screen_rows as i64 - new_rows as i64;
            if shift_down_of_top_row > 0 && (shift_down_of_top_row as usize) < self.screen_rows {
                // Shrinking. Check if we can skip blank rows at bottom below
                // cursor.
                let mut i = self.screen_rows as i32 - 1;
                while i > 0 {
                    if cursor[1] >= i {
                        break;
                    }
                    let r = self.external_to_internal_row(i);
                    if self.lines[r].as_ref().is_none_or(|line| line.is_blank()) {
                        shift_down_of_top_row -= 1;
                        if shift_down_of_top_row == 0 {
                            break;
                        }
                    }
                    i -= 1;
                }
            } else if shift_down_of_top_row < 0 {
                // Negative shift down = expanding. Only move screen up if
                // there is transcript to show.
                let actual_shift =
                    i64::max(shift_down_of_top_row, -(self.active_transcript_rows as i64));
                if shift_down_of_top_row != actual_shift {
                    // The new lines revealed by the resizing are not all from
                    // the transcript. Blank the below ones.
                    for i in 0..(actual_shift - shift_down_of_top_row) {
                        let row = (self.screen_first_row + self.screen_rows + i as usize)
                            % self.total_rows;
                        self.allocate_full_line_if_necessary(row)
                            .clear(current_style);
                    }
                    shift_down_of_top_row = actual_shift;
                }
            }
            self.screen_first_row = (self.screen_first_row as i64 + shift_down_of_top_row)
                .rem_euclid(self.total_rows as i64) as usize;
            self.total_rows = new_total_rows;
            self.active_transcript_rows = if alt_screen {
                0
            } else {
                i64::max(
                    0,
                    self.active_transcript_rows as i64 + shift_down_of_top_row,
                ) as usize
            };
            cursor[1] -= shift_down_of_top_row as i32;
            self.screen_rows = new_rows;
        } else {
            // Copy away old state and update new.
            let old_lines = std::mem::take(&mut self.lines);
            self.lines = (0..new_total_rows).map(|_| None).collect();
            // Allocate history only as it is populated by scrolling during
            // reflow.
            for line in self.lines.iter_mut().take(new_rows) {
                *line = Some(Box::new(TerminalRow::new(new_columns, current_style)));
            }

            let old_active_transcript_rows = self.active_transcript_rows;
            let old_screen_first_row = self.screen_first_row;
            let old_screen_rows = self.screen_rows;
            let old_total_rows = self.total_rows;
            self.total_rows = new_total_rows;
            self.screen_rows = new_rows;
            self.active_transcript_rows = 0;
            self.screen_first_row = 0;
            self.columns = new_columns;

            let mut new_cursor_row: i32 = -1;
            let mut new_cursor_column: i32 = -1;
            let old_cursor_row = cursor[1];
            let old_cursor_column = cursor[0];
            let mut new_cursor_placed = false;

            let mut current_output_external_row: i32 = 0;
            let mut current_output_external_column: usize = 0;

            // Loop over every character in the initial state. Blank lines are
            // skipped only if at the end of the transcript, so we keep track
            // of how many blank lines we have skipped in case a non-blank
            // line follows.
            let mut skipped_blank_lines: i32 = 0;
            for external_old_row in -(old_active_transcript_rows as i32)..old_screen_rows as i32 {
                // Do what external_to_internal_row() does but for the old
                // state:
                let mut internal_old_row = old_screen_first_row as i64 + external_old_row as i64;
                internal_old_row = if internal_old_row < 0 {
                    old_total_rows as i64 + internal_old_row
                } else {
                    internal_old_row % old_total_rows as i64
                };
                let internal_old_row = internal_old_row as usize;

                let cursor_at_this_row = external_old_row == old_cursor_row;
                let old_line = match old_lines[internal_old_row].as_ref() {
                    None => {
                        skipped_blank_lines += 1;
                        continue;
                    }
                    Some(line) => line,
                };
                // The cursor may only be on a non-null line, which we should
                // not skip:
                if !(!new_cursor_placed && cursor_at_this_row) && old_line.is_blank() {
                    skipped_blank_lines += 1;
                    continue;
                } else if skipped_blank_lines > 0 {
                    // After skipping some blank lines we encounter a
                    // non-blank line. Insert the skipped blank lines.
                    for _ in 0..skipped_blank_lines {
                        if current_output_external_row == self.screen_rows as i32 - 1 {
                            self.scroll_down_one_line(0, self.screen_rows, current_style);
                        } else {
                            current_output_external_row += 1;
                        }
                        current_output_external_column = 0;
                    }
                    skipped_blank_lines = 0;
                }

                let mut last_non_space_index: usize = 0;
                let mut just_to_cursor = false;
                if cursor_at_this_row || old_line.line_wrap() {
                    // Take the whole line, either because of cursor on it, or
                    // if line wrapping.
                    last_non_space_index = old_line.space_used();
                    if cursor_at_this_row {
                        just_to_cursor = true;
                    }
                } else {
                    for i in 0..old_line.space_used() {
                        // Mirrors the Java code, which only checks text and
                        // not styles.
                        if old_line.text()[i] != ' ' {
                            last_non_space_index = i + 1;
                        }
                    }
                }

                let mut current_old_col: usize = 0;
                let mut style_at_col: u64 = 0;
                for i in 0..last_non_space_index {
                    // Note that we loop over code points, not cells.
                    let code_point = old_line.text()[i];
                    let display_width = wcwidth::width(code_point);
                    // Use the last style if this is a zero-width character.
                    if display_width > 0 {
                        style_at_col = old_line.get_style(current_old_col);
                    }

                    // Line wrap as necessary.
                    if current_output_external_column + display_width > self.columns {
                        self.set_line_wrap(current_output_external_row);
                        if current_output_external_row == self.screen_rows as i32 - 1 {
                            if new_cursor_placed {
                                new_cursor_row -= 1;
                            }
                            self.scroll_down_one_line(0, self.screen_rows, current_style);
                        } else {
                            current_output_external_row += 1;
                        }
                        current_output_external_column = 0;
                    }

                    let offset_due_to_combining_char =
                        if display_width == 0 && current_output_external_column > 0 {
                            1
                        } else {
                            0
                        };
                    let output_column =
                        current_output_external_column - offset_due_to_combining_char;
                    self.set_char(
                        output_column,
                        current_output_external_row,
                        code_point,
                        style_at_col,
                    );

                    if display_width > 0 {
                        if old_cursor_row == external_old_row
                            && old_cursor_column == current_old_col as i32
                        {
                            new_cursor_column = current_output_external_column as i32;
                            new_cursor_row = current_output_external_row;
                            new_cursor_placed = true;
                        }
                        current_old_col += display_width;
                        current_output_external_column += display_width;
                        if just_to_cursor && new_cursor_placed {
                            break;
                        }
                    }
                }

                // Old row has been copied. Check if we need to insert newline
                // if old line was not wrapping.
                if external_old_row != old_screen_rows as i32 - 1 && !old_line.line_wrap() {
                    if current_output_external_row == self.screen_rows as i32 - 1 {
                        if new_cursor_placed {
                            new_cursor_row -= 1;
                        }
                        self.scroll_down_one_line(0, self.screen_rows, current_style);
                    } else {
                        current_output_external_row += 1;
                    }
                    current_output_external_column = 0;
                }
            }

            cursor[0] = new_cursor_column;
            cursor[1] = new_cursor_row;
        }

        // Handle cursor scrolling off screen.
        if cursor[0] < 0 || cursor[1] < 0 {
            cursor[0] = 0;
            cursor[1] = 0;
        }
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    /// Block copies lines and associated metadata from one location to
    /// another in the circular buffer, taking wraparound into account.
    fn block_copy_lines_down(&mut self, src_internal: usize, len: usize) {
        if len == 0 {
            return;
        }

        let start = len - 1;
        // Save away the line to be overwritten.
        let line_to_be_overwritten =
            self.lines[(src_internal + start + 1) % self.total_rows].take();
        // Do the copy from bottom to top.
        for i in (0..=start).rev() {
            let from = (src_internal + i) % self.total_rows;
            let to = (src_internal + i + 1) % self.total_rows;
            self.lines[to] = self.lines[from].take();
        }
        // Put back the overwritten line, now above the block.
        self.lines[src_internal % self.total_rows] = line_to_be_overwritten;
    }

    /// Scrolls the screen down one line. To scroll the whole screen of a
    /// 24 line screen, the arguments would be (0, 24).
    ///
    /// * `top_margin` — first line that is scrolled.
    /// * `bottom_margin` — one line after the last line that is scrolled.
    /// * `style` — the style for the newly exposed line.
    pub fn scroll_down_one_line(&mut self, top_margin: usize, bottom_margin: usize, style: u64) {
        if top_margin > bottom_margin - 1 || bottom_margin > self.screen_rows {
            panic!(
                "topMargin={top_margin}, bottomMargin={bottom_margin}, mScreenRows={}",
                self.screen_rows
            );
        }

        // Copy the fixed topMargin lines one line down so that they remain on
        // screen in the same position.
        self.block_copy_lines_down(self.screen_first_row, top_margin);
        // Copy the fixed screen_rows-bottom_margin lines one line down so
        // that they remain on screen in the same position.
        self.block_copy_lines_down(
            self.external_to_internal_row(bottom_margin as i32),
            self.screen_rows - bottom_margin,
        );

        // Update the screen location in the ring buffer.
        self.screen_first_row = (self.screen_first_row + 1) % self.total_rows;
        // Note that the history has grown if not already full.
        if self.active_transcript_rows < self.total_rows - self.screen_rows {
            self.active_transcript_rows += 1;
        }

        // Blank the newly revealed line above the bottom margin.
        let blank_row = self.external_to_internal_row(bottom_margin as i32 - 1);
        let has_terminal_bitmap = self.lines[blank_row]
            .as_ref()
            .is_some_and(|line| line.has_terminal_bitmap);
        if has_terminal_bitmap {
            // Remove bitmaps that are completely scrolled out.
            self.remove_scrolled_out_terminal_bitmaps(blank_row);
        }
        match self.lines[blank_row].as_mut() {
            None => self.lines[blank_row] = Some(Box::new(TerminalRow::new(self.columns, style))),
            Some(line) => line.clear(style),
        }
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    /// Block copies characters from one position in the screen to another.
    /// The two positions can overlap. All characters of the source and
    /// destination must be within the bounds of the screen.
    pub fn block_copy(&mut self, sx: usize, sy: usize, w: usize, h: usize, dx: usize, dy: usize) {
        if w == 0 {
            return;
        }
        if sx + w > self.columns
            || sy + h > self.screen_rows
            || dx + w > self.columns
            || dy + h > self.screen_rows
        {
            panic!();
        }

        let copying_up = sy > dy;
        for y in 0..h {
            let y2 = if copying_up { y } else { h - (y + 1) };
            let source_row_index = self.external_to_internal_row((sy + y2) as i32);
            let destination_row_index = self.external_to_internal_row((dy + y2) as i32);

            if source_row_index == destination_row_index {
                self.allocate_full_line_if_necessary(source_row_index)
                    .copy_interval_self(sx, sx + w, dx);
            } else {
                let split = usize::max(source_row_index, destination_row_index);
                let (low, high) = self.lines.split_at_mut(split);
                let (source_slot, destination_slot) = if source_row_index < destination_row_index {
                    (&mut low[source_row_index], &mut high[0])
                } else {
                    (&mut high[0], &mut low[destination_row_index])
                };
                let source =
                    source_slot.get_or_insert_with(|| Box::new(TerminalRow::new(self.columns, 0)));
                let destination = destination_slot
                    .get_or_insert_with(|| Box::new(TerminalRow::new(self.columns, 0)));
                destination.copy_interval(source, sx, sx + w, dx);
            }
        }
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    /// Block sets characters. Typically called with `val` = `' '` to clear a
    /// block of characters.
    pub fn block_set(&mut self, sx: usize, sy: usize, w: usize, h: usize, val: char, style: u64) {
        if sx + w > self.columns || sy + h > self.screen_rows {
            panic!(
                "Illegal arguments! block_set({sx}, {sy}, {w}, {h}, {val}, {}, {})",
                self.columns, self.screen_rows
            );
        }
        let columns = self.columns;
        let full_row_space_clear = sx == 0 && w == columns && val == ' ';
        let is_ascii_width_one = (val as u32) >= 0x20 && (val as u32) <= 0x7E;
        for y in 0..h {
            let ext_row = (sy + y) as i32;
            let internal_row = self.external_to_internal_row(ext_row);
            if full_row_space_clear {
                match self.lines[internal_row].as_mut() {
                    None => {
                        self.lines[internal_row] = Some(Box::new(TerminalRow::new(columns, style)));
                    }
                    Some(line) => {
                        line.clear(style);
                        line.set_line_wrap(false);
                    }
                }
            } else {
                let line = self.allocate_full_line_if_necessary(internal_row);
                if is_ascii_width_one && !line.has_non_one_width_chars() {
                    let chunk = [val as u8; 64];
                    let mut col = sx;
                    let end = sx + w;
                    while col < end {
                        let step = (end - col).min(chunk.len());
                        line.set_ascii_run(col, &chunk[..step], style);
                        col += step;
                    }
                } else {
                    for x in 0..w {
                        line.set_char(sx + x, val, style);
                    }
                }
                if sx + w == columns && val == ' ' {
                    line.set_line_wrap(false);
                }
            }
        }
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    /// Fast path: writes a contiguous slice of printable ASCII bytes
    /// (`0x20..=0x7E`) into `row` starting at `start_col`.
    #[inline]
    pub fn set_ascii_run(&mut self, start_col: usize, row: i32, bytes: &[u8], style: u64) {
        if row < 0 || row >= self.screen_rows as i32 || start_col + bytes.len() > self.columns {
            panic!(
                "TerminalBuffer.set_ascii_run(): row={row}, start_col={start_col}, len={}, mScreenRows={}, mColumns={}",
                bytes.len(),
                self.screen_rows,
                self.columns
            );
        }
        let internal_row = self.external_to_internal_row(row);
        self.allocate_full_line_if_necessary(internal_row)
            .set_ascii_run(start_col, bytes, style);
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    /// See [`TerminalRow::set_run`].
    #[inline]
    pub fn set_run(
        &mut self,
        start_col: usize,
        row: i32,
        text: &[char],
        widths: &[u8],
        style: u64,
    ) -> bool {
        let internal_row = self.external_to_internal_row(row);
        self.screen_generation = self.screen_generation.wrapping_add(1);
        self.allocate_full_line_if_necessary(internal_row)
            .set_run(start_col, text, widths, style)
    }

    /// The row at the internal index, if allocated.
    pub fn row_at(&self, internal_row: usize) -> Option<&TerminalRow> {
        self.lines[internal_row].as_deref()
    }

    /// The number of allocated (non-null) lines — mainly used by tests to
    /// verify that lines are only allocated when needed.
    pub fn allocated_rows(&self) -> usize {
        self.lines.iter().filter(|line| line.is_some()).count()
    }

    pub fn allocate_full_line_if_necessary(&mut self, row: usize) -> &mut TerminalRow {
        self.lines[row].get_or_insert_with(|| Box::new(TerminalRow::new(self.columns, 0)))
    }

    pub fn set_char(&mut self, column: usize, row: i32, code_point: char, style: u64) {
        if row < 0 || row >= self.screen_rows as i32 || column >= self.columns {
            panic!(
                "TerminalBuffer.set_char(): row={row}, column={column}, mScreenRows={}, mColumns={}",
                self.screen_rows, self.columns
            );
        }
        let row = self.external_to_internal_row(row);
        self.allocate_full_line_if_necessary(row)
            .set_char(column, code_point, style);
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    pub fn get_style_at(&mut self, external_row: i32, column: usize) -> u64 {
        self.allocate_full_line_if_necessary(self.external_to_internal_row(external_row))
            .get_style(column)
    }

    /// Support for DECCARA (change attributes in rectangular area).
    #[allow(clippy::too_many_arguments)]
    pub fn set_or_clear_effect(
        &mut self,
        bits: i32,
        set_or_clear: bool,
        reverse: bool,
        rectangular: bool,
        left_margin: i32,
        right_margin: i32,
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
    ) {
        for y in top..bottom {
            let start_of_line = if rectangular || y == top {
                left
            } else {
                left_margin
            };
            let end_of_line = if rectangular || y + 1 == bottom {
                right
            } else {
                right_margin
            };
            for x in start_of_line..end_of_line {
                let line = self.allocate_full_line_if_necessary(self.external_to_internal_row(y));
                let current_style = line.get_style(x as usize);
                let fore_color = text_style::decode_fore_color(current_style);
                let back_color = text_style::decode_back_color(current_style);
                let mut effect = text_style::decode_effect(current_style);
                if reverse {
                    // Clear out the bits to reverse and add them back in
                    // reversed.
                    effect = (effect & !bits) | (bits & !effect);
                } else if set_or_clear {
                    effect |= bits;
                } else {
                    effect &= !bits;
                }
                line.set_style(
                    x as usize,
                    text_style::encode(fore_color, back_color, effect),
                );
            }
        }
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    pub fn clear_transcript(&mut self) {
        if self.screen_first_row < self.active_transcript_rows {
            let from = self.total_rows + self.screen_first_row - self.active_transcript_rows;
            for line in &mut self.lines[from..] {
                *line = None;
            }
            for line in &mut self.lines[..self.screen_first_row] {
                *line = None;
            }
        } else {
            let from = self.screen_first_row - self.active_transcript_rows;
            for line in &mut self.lines[from..self.screen_first_row] {
                *line = None;
            }
        }
        self.active_transcript_rows = 0;
        self.clear_terminal_bitmaps();
        self.screen_generation = self.screen_generation.wrapping_add(1);
    }

    pub fn get_terminal_bitmap(&self, style: u64) -> Option<&TerminalImage> {
        let bitmap_num = text_style::get_terminal_bitmap_num(style);
        if bitmap_num >= TERMINAL_BITMAP_NUM_START {
            self.bitmaps.get(&bitmap_num)
        } else {
            None
        }
    }

    /// The pixel rectangle covered by the bitmap cell with the given style —
    /// port of `TerminalBuffer.getSixelRect()`.
    pub fn get_sixel_rect(&self, style: u64) -> Option<(i32, i32, i32, i32)> {
        let bitmap = self.get_terminal_bitmap(style)?;
        let x = text_style::get_terminal_bitmap_x(style);
        let y = text_style::get_terminal_bitmap_y(style);
        Some((
            x * bitmap.cell_width,
            y * bitmap.cell_height,
            (x + 1) * bitmap.cell_width,
            (y + 1) * bitmap.cell_height,
        ))
    }

    pub fn clear_terminal_bitmaps(&mut self) {
        if !self.bitmaps.is_empty() {
            self.bitmaps.clear();
            self.bitmaps_generation += 1;
        }
    }

    /// Monotonically increasing counter bumped whenever the loaded images
    /// change.
    pub fn bitmaps_generation(&self) -> u64 {
        self.bitmaps_generation
    }

    /// Removes bitmaps that are completely scrolled out.
    pub fn remove_scrolled_out_terminal_bitmaps(&mut self, row: usize) {
        let mut bitmaps_to_remove: Vec<i32> = Vec::new();

        if let Some(line) = self.lines[row].as_ref() {
            for column in 0..self.columns {
                let bitmap_num = text_style::get_terminal_bitmap_num(line.get_style(column));
                if bitmap_num >= TERMINAL_BITMAP_NUM_START {
                    bitmaps_to_remove.push(bitmap_num);
                }
            }
        }

        if row + 1 < self.total_rows {
            if let Some(next_line) = self.lines[row + 1].as_ref() {
                if next_line.has_terminal_bitmap {
                    for column in 0..self.columns {
                        let bitmap_num =
                            text_style::get_terminal_bitmap_num(next_line.get_style(column));
                        if bitmap_num >= TERMINAL_BITMAP_NUM_START {
                            bitmaps_to_remove.push(bitmap_num);
                        }
                    }
                }
            }
        }

        for bitmap_num in bitmaps_to_remove {
            if self.bitmaps.remove(&bitmap_num).is_some() {
                self.bitmaps_generation += 1;
            }
        }
    }

    /// Garbage-collects images that are no longer referenced by any cell.
    pub fn do_terminal_bitmaps_gc(&mut self, time_delta_ms: u64) {
        if self.bitmaps.is_empty()
            || self.bitmaps_last_gc.elapsed().as_millis() < time_delta_ms as u128
        {
            return;
        }

        let mut bitmaps_to_keep: Vec<i32> = Vec::new();
        for line in self.lines.iter().flatten() {
            if line.has_terminal_bitmap {
                for column in 0..self.columns {
                    let bitmap_num = text_style::get_terminal_bitmap_num(line.get_style(column));
                    if bitmap_num >= TERMINAL_BITMAP_NUM_START {
                        bitmaps_to_keep.push(bitmap_num);
                    }
                }
            }
        }

        let len_before = self.bitmaps.len();
        self.bitmaps
            .retain(|bitmap_num, _| bitmaps_to_keep.contains(bitmap_num));
        if self.bitmaps.len() != len_before {
            self.bitmaps_generation += 1;
        }
        self.bitmaps_last_gc = Instant::now();
    }

    /// Starts receiving a sixel — port of `TerminalBuffer.sixelStart()`.
    pub fn sixel_start(&mut self, width: i32, height: i32) {
        self.current_sixel = TerminalSixel::build(width, height);
    }

    /// Finishes the sixel being received, placing it at `(x, y)`. Returns the
    /// number of lines scrolled — port of `TerminalBuffer.sixelEnd()`.
    pub fn sixel_end(&mut self, x: i32, y: i32, cell_w: i32, cell_h: i32) -> i32 {
        let sixel = match self.current_sixel.take() {
            None => return 0,
            Some(sixel) => sixel,
        };

        let bitmap_num = self.get_free_terminal_bitmap_num();
        if bitmap_num < TERMINAL_BITMAP_NUM_START {
            log::error!("Cannot create more than {TERMINAL_BITMAP_NUM_END} bitmaps");
            return 0;
        }

        let (pixels, buf_width, buf_height, used_width, used_height) = sixel.into_parts();
        let available_columns = self.columns as i32 - x;
        let (pixels, width, height) = match resize_bitmap_constrained(
            pixels,
            buf_width,
            buf_height,
            used_width,
            used_height,
            cell_w,
            cell_h,
            available_columns,
        ) {
            Some(resized) => resized,
            None => return 0,
        };

        let image = match self
            .build_terminal_bitmap(bitmap_num, pixels, width, height, x, y, cell_w, cell_h)
        {
            Some(image) => image,
            None => return 0,
        };
        let scroll_lines = image.scroll_lines;

        self.bitmaps.insert(bitmap_num, image);
        self.bitmaps_generation += 1;
        self.do_terminal_bitmaps_gc(30000);
        scroll_lines
    }

    /// Clears the current sixel — port of `TerminalBuffer.sixelClear()`.
    pub fn sixel_clear(&mut self) {
        self.current_sixel = None;
    }

    /// Ignores the rest of the current sixel — port of
    /// `TerminalBuffer.sixelIgnore()`.
    pub fn sixel_ignore(&mut self) {
        log::error!("Ignoring sixel rendering");
        self.current_sixel = None;
    }

    /// Port of `TerminalBuffer.sixelReadData()`. The remaining sixel command
    /// is still read after an error, but is ignored.
    pub fn sixel_read_data(&mut self, code_point: u32, repeat: i32) -> bool {
        if let Some(sixel) = self.current_sixel.as_mut() {
            if !sixel.read_data(code_point, repeat) {
                self.sixel_ignore();
                return false;
            }
        }
        true
    }

    /// Port of `TerminalBuffer.sixelResize()`.
    pub fn sixel_resize(&mut self, sixel_width: i32, sixel_height: i32) -> bool {
        if let Some(sixel) = self.current_sixel.as_mut() {
            if !sixel.resize(sixel_width, sixel_height) {
                self.sixel_ignore();
                return false;
            }
        }
        true
    }

    /// Port of `TerminalBuffer.sixelSetColor()`.
    pub fn sixel_set_color(&mut self, color: i32) {
        if let Some(sixel) = self.current_sixel.as_mut() {
            sixel.set_color(color);
        }
    }

    /// Port of `TerminalBuffer.sixelSetRGBColor()`.
    pub fn sixel_set_rgb_color(&mut self, color: i32, r: i32, g: i32, b: i32) {
        if let Some(sixel) = self.current_sixel.as_mut() {
            sixel.set_rgb_color(color, r, g, b);
        }
    }

    fn get_free_terminal_bitmap_num(&self) -> i32 {
        let mut bitmap_num = TERMINAL_BITMAP_NUM_START;
        while self.bitmaps.contains_key(&bitmap_num) {
            bitmap_num += 1;
            if bitmap_num == TERMINAL_BITMAP_NUM_END {
                return -1;
            }
        }
        bitmap_num
    }

    /// Adds an iTerm image, placing it at `(x, y)`. Returns the cursor delta
    /// `(scroll lines, columns)` — port of
    /// `TerminalBuffer.addTerminalBitmapForImage()`.
    #[allow(clippy::too_many_arguments)] // Mirrors the Java signature.
    pub fn add_terminal_bitmap_for_image(
        &mut self,
        image: &[u8],
        x: i32,
        y: i32,
        cell_w: i32,
        cell_h: i32,
        width: i32,
        height: i32,
        should_preserve_aspect_ratio: bool,
    ) -> (i32, i32) {
        let bitmap_num = self.get_free_terminal_bitmap_num();
        if bitmap_num < TERMINAL_BITMAP_NUM_START {
            log::error!("Cannot create more than {TERMINAL_BITMAP_NUM_END} bitmaps");
            return (0, 0);
        }

        let available_columns = self.columns as i32 - x;
        let (pixels, bitmap_width, bitmap_height) = match decode_image_bytes(
            image,
            width,
            height,
            should_preserve_aspect_ratio,
            (available_columns * cell_w) as u32,
        ) {
            Some(decoded) => decoded,
            None => return (0, 0),
        };
        let (pixels, width, height) = match resize_bitmap_constrained(
            pixels,
            bitmap_width,
            bitmap_height,
            bitmap_width,
            bitmap_height,
            cell_w,
            cell_h,
            available_columns,
        ) {
            Some(resized) => resized,
            None => return (0, 0),
        };

        let mut image = match self
            .build_terminal_bitmap(bitmap_num, pixels, width, height, x, y, cell_w, cell_h)
        {
            Some(image) => image,
            None => return (0, 0),
        };
        image.cursor_delta = (image.scroll_lines, (width + cell_w - 1) / cell_w);
        let cursor_delta = image.cursor_delta;

        self.bitmaps.insert(bitmap_num, image);
        self.bitmaps_generation += 1;
        self.do_terminal_bitmaps_gc(30000);
        cursor_delta
    }

    /// Places an image at `(x, y)`, scrolling down if needed and marking the
    /// occupied cells with the bitmap style — port of
    /// `TerminalBitmap.buildOrThrow()`.
    #[allow(clippy::too_many_arguments)] // Mirrors the Java signature.
    fn build_terminal_bitmap(
        &mut self,
        bitmap_num: i32,
        pixels: Vec<u8>,
        bitmap_width: i32,
        bitmap_height: i32,
        x: i32,
        y: i32,
        cell_width: i32,
        cell_height: i32,
    ) -> Option<TerminalImage> {
        let width = usize::min(
            self.columns - x as usize,
            ((bitmap_width + cell_width - 1) / cell_width) as usize,
        );
        let height = (bitmap_height + cell_height - 1) / cell_height;
        let mut scroll = 0;

        for i in 0..height {
            if y + i - scroll == self.screen_rows as i32 {
                self.scroll_down_one_line(0, self.screen_rows, text_style::NORMAL);
                scroll += 1;
            }
            for j in 0..width {
                self.set_char(
                    (x + j as i32) as usize,
                    y + i - scroll,
                    '+',
                    text_style::encode_terminal_bitmap(bitmap_num, j as i32, i),
                );
            }
        }

        // Crop the right part of the bitmap that does not fill a whole cell.
        let cropped_width = i32::min(bitmap_width, width as i32 * cell_width);
        let pixels = if cropped_width < bitmap_width {
            crop_pixels(
                pixels,
                bitmap_width,
                bitmap_height,
                cropped_width,
                bitmap_height,
            )
        } else {
            pixels
        };

        let scroll_lines = height - scroll;

        Some(TerminalImage {
            pixels: pixels.into_boxed_slice(),
            width: cropped_width.max(0) as u32,
            height: bitmap_height.max(0) as u32,
            cell_width,
            cell_height,
            scroll_lines,
            cursor_delta: (0, 0),
        })
    }
}

/// Java `String.trim()` semantics: removes characters `<= ' '` from both
/// ends, which is stricter than Rust's Unicode-aware `str::trim`.
fn trim_java(s: &str) -> &str {
    let start = s
        .char_indices()
        .find(|&(_, c)| c > ' ')
        .map_or(s.len(), |(i, _)| i);
    let end = s
        .char_indices()
        .rev()
        .find(|&(_, c)| c > ' ')
        .map_or(start, |(i, c)| i + c.len_utf8());
    &s[start..end]
}

/// Copies the top-left region of an RGBA pixel buffer into a resized
/// (transparent) buffer — port of `TerminalBitmap.resizeBitmap()`.
fn resize_bitmap_pixels(
    pixels: &[u8],
    old_width: i32,
    old_height: i32,
    new_width: i32,
    new_height: i32,
) -> Option<Vec<u8>> {
    let new_size = (new_width as u64)
        .checked_mul(new_height as u64)?
        .checked_mul(4)?;
    if new_size > MAX_BITMAP_SIZE as u64 {
        log::error!(
            "The new bitmap after resize with width {new_width} and height {new_height} \
             has size {new_size} greater than max bitmap size {MAX_BITMAP_SIZE}"
        );
        return None;
    }

    let mut new_pixels = Vec::new();
    new_pixels.try_reserve_exact(new_size as usize).ok()?;
    new_pixels.resize(new_size as usize, 0);

    let copy_width = usize::min(old_width as usize, new_width as usize);
    let copy_height = usize::min(old_height as usize, new_height as usize);
    for row in 0..copy_height {
        let src_start = row * old_width as usize * 4;
        let dst_start = row * new_width as usize * 4;
        new_pixels[dst_start..dst_start + copy_width * 4]
            .copy_from_slice(&pixels[src_start..src_start + copy_width * 4]);
    }
    Some(new_pixels)
}

/// Crops an RGBA pixel buffer to a smaller top-left region.
fn crop_pixels(
    pixels: Vec<u8>,
    old_width: i32,
    old_height: i32,
    new_width: i32,
    new_height: i32,
) -> Vec<u8> {
    let copy_width = usize::min(old_width as usize, new_width as usize);
    let copy_height = usize::min(old_height as usize, new_height as usize);
    let mut new_pixels = Vec::with_capacity(new_width as usize * new_height as usize * 4);
    for row in 0..copy_height {
        let src_start = row * old_width as usize * 4;
        new_pixels.extend_from_slice(&pixels[src_start..src_start + copy_width * 4]);
    }
    new_pixels
}

/// Ensures the bitmap dimensions are multiples of the cell dimensions and
/// that the bitmap does not extend beyond the screen width — port of
/// `TerminalBitmap.resizeBitmapConstrained()`.
#[allow(clippy::too_many_arguments)] // Mirrors the Java signature.
fn resize_bitmap_constrained(
    pixels: Vec<u8>,
    src_width: i32,
    src_height: i32,
    bitmap_width: i32,
    bitmap_height: i32,
    cell_width: i32,
    cell_height: i32,
    columns: i32,
) -> Option<(Vec<u8>, i32, i32)> {
    if bitmap_width > cell_width * columns
        || (bitmap_width % cell_width) != 0
        || (bitmap_height % cell_height) != 0
    {
        let new_bitmap_width = i32::min(
            cell_width * columns,
            ((bitmap_width - 1) / cell_width) * cell_width + cell_width,
        );
        let new_bitmap_height = ((bitmap_height - 1) / cell_height) * cell_height + cell_height;
        match resize_bitmap_pixels(
            &pixels,
            src_width,
            src_height,
            new_bitmap_width,
            new_bitmap_height,
        ) {
            Some(new_pixels) => Some((new_pixels, new_bitmap_width, new_bitmap_height)),
            // Only a minor display glitch if the resize failed.
            None => Some((pixels, src_width, src_height)),
        }
    } else {
        Some((pixels, src_width, src_height))
    }
}

/// Decodes an image byte array to RGBA pixels — port of the
/// `BitmapFactory`-based part of `TerminalBitmap.build()`.
///
/// The Java `inSampleSize` subsampling is a pure memory optimization and is
/// skipped; the returned pixels are equivalent.
fn decode_image_bytes(
    image: &[u8],
    width: i32,
    height: i32,
    should_preserve_aspect_ratio: bool,
    max_width_pixels: u32,
) -> Option<(Vec<u8>, i32, i32)> {
    use image::imageops::FilterType;

    if height <= 0 && width <= 0 {
        // Create the bitmap from the image without scaling.
        let rgba = image::load_from_memory(image).ok()?.to_rgba8();
        let (w, h) = rgba.dimensions();
        return Some((rgba.into_raw(), w as i32, h as i32));
    }

    let rgba = image::load_from_memory(image).ok()?.to_rgba8();
    let (image_width, image_height) = rgba.dimensions();
    let (image_width_i, image_height_i) = (image_width as i32, image_height as i32);

    let mut new_width = width;
    let mut new_height = height;
    if should_preserve_aspect_ratio {
        let w_factor = if width > 0 {
            width as f64 / image_width as f64
        } else {
            9999.0
        };
        let h_factor = if height > 0 {
            height as f64 / image_height as f64
        } else {
            9999.0
        };
        let factor = w_factor.min(h_factor);
        new_width = (factor * image_width as f64) as i32;
        new_height = (factor * image_height as f64) as i32;
    } else {
        if height <= 0 {
            new_height = image_height_i;
        }
        if width <= 0 {
            new_width = image_width_i;
        }
    }

    // Java crops the (subsampled) source before scaling when it exceeds the
    // terminal bounds; cropping the source by the same ratio and then scaling
    // is equivalent.
    let mut rgba = rgba;
    if new_width > max_width_pixels as i32 && new_width > 0 {
        let crop_width = (image_width as u64 * max_width_pixels as u64 / new_width as u64)
            .min(image_width as u64) as u32;
        rgba = image::imageops::crop_imm(&rgba, 0, 0, crop_width, image_height).to_image();
        new_width = max_width_pixels as i32;
    }

    if new_width < 1 || new_height < 1 {
        // Java's `Bitmap.createScaledBitmap()` throws on non-positive
        // dimensions and the image is ignored.
        return None;
    }

    let scaled = image::imageops::resize(
        &rgba,
        new_width as u32,
        new_height as u32,
        FilterType::Triangle,
    );
    Some((scaled.into_raw(), new_width, new_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let mut screen = TerminalBuffer::new(5, 3, 3);
        assert_eq!("", screen.get_transcript_text());
        screen.set_char(0, 0, 'a', 0);
        assert_eq!("a", screen.get_transcript_text());
        screen.set_char(0, 0, 'b', 0);
        assert_eq!("b", screen.get_transcript_text());
        screen.set_char(2, 0, 'c', 0);
        assert_eq!("b c", screen.get_transcript_text());
        screen.set_char(2, 2, 'f', 0);
        assert_eq!("b c\n\n  f", screen.get_transcript_text());
        screen.block_set(0, 0, 2, 2, 'X', 0);
    }

    #[test]
    fn block_set() {
        let mut screen = TerminalBuffer::new(5, 3, 3);
        screen.block_set(0, 0, 2, 2, 'X', 0);
        assert_eq!("XX\nXX", screen.get_transcript_text());
        screen.block_set(1, 1, 2, 2, 'Y', 0);
        assert_eq!("XX\nXYY\n YY", screen.get_transcript_text());
    }
}
