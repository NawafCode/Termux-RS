//! Control Sequence Introducer (CSI) and DECSET handlers.

#![allow(
    clippy::needless_return,
    clippy::manual_range_contains,
    clippy::manual_range_patterns,
    clippy::nonminimal_bool,
    clippy::manual_strip,
    clippy::needless_late_init,
    clippy::absurd_extreme_comparisons,
    clippy::int_plus_one,
    clippy::manual_memcpy
)]

use crate::emulator::machine::TerminalEmulator;
use crate::emulator::state::*;
use crate::screen::text_style;

impl TerminalEmulator {
    pub(super) fn do_csi_unsupported_parameter_or_intermediate_byte(&mut self, b: u32) {
        if self.escape_state == EscapeState::CsiUnsupportedParameterByte
            && (0x30..=0x3F).contains(&b)
        {
            self.continue_sequence(EscapeState::CsiUnsupportedParameterByte);
        } else if (0x20..=0x2F).contains(&b) {
            self.continue_sequence(EscapeState::CsiUnsupportedIntermediateByte);
        } else if (0x40..=0x7E).contains(&b) {
            self.finish_sequence();
        } else {
            self.unknown_sequence(b);
        }
    }

    /// Processes a byte while in the `EscapeState::CsiQuestionMark` escape state.
    pub(super) fn do_csi_question_mark(&mut self, b: u32) {
        match b {
            b if b == 'J' as u32 || b == 'K' as u32 => {
                // Selective erase in display (DECSED) / in line (DECSEL).
                self.about_to_auto_wrap = false;
                let fill_char = ' ';
                let (start_col, start_row, end_col, end_row);
                let just_row = b == 'K' as u32;
                match self.get_arg0(0) {
                    0 => {
                        start_col = self.cursor_col;
                        start_row = self.cursor_row;
                        end_col = self.columns;
                        end_row = if just_row {
                            self.cursor_row + 1
                        } else {
                            self.rows
                        };
                    }
                    1 => {
                        start_col = 0;
                        start_row = if just_row { self.cursor_row } else { 0 };
                        end_col = self.cursor_col + 1;
                        end_row = self.cursor_row + 1;
                    }
                    2 => {
                        start_col = 0;
                        start_row = if just_row { self.cursor_row } else { 0 };
                        end_col = self.columns;
                        end_row = if just_row {
                            self.cursor_row + 1
                        } else {
                            self.rows
                        };
                    }
                    _ => {
                        self.unknown_sequence(b);
                        return;
                    }
                }
                let style = self.get_style();
                for row in start_row..end_row {
                    for col in start_col..end_col {
                        let current = self.screen_mut().get_style_at(row, col as usize);
                        if text_style::decode_effect(current)
                            & text_style::CHARACTER_ATTRIBUTE_PROTECTED
                            == 0
                        {
                            self.screen_mut()
                                .set_char(col as usize, row, fill_char, style);
                        }
                    }
                }
            }
            b if b == 'h' as u32 || b == 'l' as u32 => {
                let arg_index = usize::min(self.arg_index, self.args.len() - 1);
                for i in 0..=arg_index {
                    self.do_dec_set_or_reset(b == 'h' as u32, self.args[i]);
                }
            }
            b if b == 'n' as u32 => {
                // Device Status Report (DSR, DEC-specific).
                match self.get_arg0(-1) {
                    6 => {
                        // Extended Cursor Position (DECXCPR). Page=1.
                        self.write_string(&format!(
                            "\u{001B}[?{};{};1R",
                            self.cursor_row + 1,
                            self.cursor_col + 1
                        ));
                    }
                    _ => {
                        self.finish_sequence();
                        return;
                    }
                }
            }
            b if b == 'r' as u32 || b == 's' as u32 => {
                let arg_index = usize::min(self.arg_index, self.args.len() - 1);
                for i in 0..=arg_index {
                    let external_bit = self.args[i];
                    let internal_bit = Self::map_dec_set_bit_to_internal_bit(external_bit);
                    if internal_bit == -1 {
                        log::warn!("Ignoring request to save/recall decset bit={external_bit}");
                    } else if b == 's' as u32 {
                        self.saved_dec_set_flags |= internal_bit;
                    } else {
                        let saved = self.saved_dec_set_flags & internal_bit != 0;
                        self.do_dec_set_or_reset(saved, external_bit);
                    }
                }
            }
            b if b == '$' as u32 => {
                self.continue_sequence(EscapeState::CsiQuestionMarkArgDollar);
                return;
            }
            _ => self.parse_arg(b),
        }
    }

    pub fn do_dec_set_or_reset(&mut self, setting: bool, external_bit: i32) {
        let internal_bit = Self::map_dec_set_bit_to_internal_bit(external_bit);
        if internal_bit != -1 {
            self.set_decset_internal_bit(internal_bit, setting);
        }
        match external_bit {
            1 => {} // Application Cursor Keys (DECCKM).
            3 => {
                // 132 column mode (DECCOLM): don't actually set/reset 132
                // cols, but do want the side effects:
                self.left_margin = 0;
                self.top_margin = 0;
                self.bottom_margin = self.rows;
                self.right_margin = self.columns;
                self.set_decset_internal_bit(DECSET_BIT_LEFTRIGHT_MARGIN_MODE, false);
                // Erases all data in page memory.
                self.block_clear(0, 0, self.columns as usize, self.rows as usize);
                self.set_cursor_row_col(0, 0);
            }
            4 => {} // DECSCLM-Scrolling Mode. Ignore.
            5 => {} // Reverse video. No action.
            6 => {
                // Set: Origin Mode. Reset: Normal Cursor Mode (DECOM).
                if setting {
                    self.set_cursor_position(0, 0);
                }
            }
            7 | 8 | 9 | 12 => {} // Wrap-around / autorepeat / X10 mouse / blink.
            25 => {
                // Hide/show cursor - renderer checks shouldCursorBeVisible().
                self.client.on_terminal_cursor_state_change(setting);
            }
            40 | 45 => {} // Allow 80=>132 mode / reverse wrap-around.
            66 => {}      // Application keypad (DECNKM).
            69 => {
                // Left and right margin mode (DECLRMM).
                if !setting {
                    self.left_margin = 0;
                    self.right_margin = self.columns;
                }
            }
            1000 | 1001 | 1002 | 1003 | 1004 | 1005 | 1006 | 1015 | 1034 => {}
            2026 => self.set_synchronized_output(setting),
            1048 => {
                // Set: Save cursor as in DECSC. Reset: Restore cursor as in
                // DECRC.
                if setting {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            47 | 1047 | 1049 => {
                // Set: Save cursor as in DECSC and use Alternate Screen
                // Buffer, clearing it first. Reset: Use Normal Screen Buffer
                // and restore cursor as in DECRC.
                let new_uses_alt_buffer = setting;
                if new_uses_alt_buffer != self.use_alt_buffer {
                    // Port of Java: check whether the *new* screen buffer
                    // needs resizing — the alt buffer when setting, the main
                    // buffer when resetting.
                    let resized = if setting {
                        !(self.alt_buffer.columns() == self.columns as usize
                            && self.alt_buffer.screen_rows() == self.rows as usize)
                    } else {
                        !(self.main_buffer.columns() == self.columns as usize
                            && self.main_buffer.screen_rows() == self.rows as usize)
                    };
                    if setting {
                        self.save_cursor();
                    }
                    self.use_alt_buffer = new_uses_alt_buffer;
                    if !setting {
                        let col = self.saved_state_main.saved_cursor_col;
                        let row = self.saved_state_main.saved_cursor_row;
                        self.restore_cursor();
                        if resized {
                            // Restore cursor position _not_ clipped to the
                            // current screen (let resize_screen() handle
                            // that):
                            self.cursor_col = col;
                            self.cursor_row = row;
                        }
                    }
                    // Check if buffer size needs to be updated.
                    if resized {
                        self.resize_screen();
                    }
                    // Clear new screen if alt buffer.
                    if self.use_alt_buffer {
                        let style = self.get_style();
                        let (columns, rows) = (self.columns, self.rows);
                        self.screen_mut().block_set(
                            0,
                            0,
                            columns as usize,
                            rows as usize,
                            ' ',
                            style,
                        );
                    }
                }
            }
            2004 => {} // Bracketed paste mode - setting bit is enough.
            _ => self.unknown_parameter(external_bit),
        }
    }

    pub(super) fn do_csi_bigger_than(&mut self, b: u32) {
        match b {
            b if b == 'c' as u32 => {
                // Secondary Device Attributes (DA2).
                self.write_string("\u{001B}[>41;320;0c");
            }
            b if b == 'm' as u32 => {
                // Modify keyboard resources - ignored.
                log::warn!(
                    "(ignored) CSI > MODIFY RESOURCE: {} to {}",
                    self.get_arg0(-1),
                    self.get_arg1(-1)
                );
            }
            _ => self.parse_arg(b),
        }
    }

    pub(super) fn do_csi_dollar(&mut self, b: u32) {
        let origin_mode = self.is_decset_internal_bit_set(DECSET_BIT_ORIGIN_MODE);
        let effective_top_margin = if origin_mode { self.top_margin } else { 0 };
        let effective_bottom_margin = if origin_mode {
            self.bottom_margin
        } else {
            self.rows
        };
        let effective_left_margin = if origin_mode { self.left_margin } else { 0 };
        let effective_right_margin = if origin_mode {
            self.right_margin
        } else {
            self.columns
        };

        match b {
            b if b == 'v' as u32 => {
                // Copy rectangular area (DECCRA).
                let top_source = i32::min(
                    self.get_arg(0, 1, true) - 1 + effective_top_margin,
                    self.rows,
                );
                let left_source = i32::min(
                    self.get_arg(1, 1, true) - 1 + effective_left_margin,
                    self.columns,
                );
                // Inclusive, so do not subtract one:
                let bottom_source = i32::min(
                    i32::max(
                        self.get_arg(2, self.rows, true) + effective_top_margin,
                        top_source,
                    ),
                    self.rows,
                );
                let right_source = i32::min(
                    i32::max(
                        self.get_arg(3, self.columns, true) + effective_left_margin,
                        left_source,
                    ),
                    self.columns,
                );
                let destination_top = i32::min(
                    self.get_arg(5, 1, true) - 1 + effective_top_margin,
                    self.rows,
                );
                let destination_left = i32::min(
                    self.get_arg(6, 1, true) - 1 + effective_left_margin,
                    self.columns,
                );
                let height_to_copy =
                    i32::min(self.rows - destination_top, bottom_source - top_source);
                let width_to_copy =
                    i32::min(self.columns - destination_left, right_source - left_source);
                self.screen_mut().block_copy(
                    left_source as usize,
                    top_source as usize,
                    width_to_copy as usize,
                    height_to_copy as usize,
                    destination_left as usize,
                    destination_top as usize,
                );
            }
            b if b == '{' as u32 || b == 'x' as u32 || b == 'z' as u32 => {
                // DECSERA / DECFRA / DECERA: selective erase / fill / erase
                // rectangular area.
                let erase = b != 'x' as u32;
                let selective = b == '{' as u32;
                // Only DECSERA keeps visual attributes, DECERA does not:
                let keep_visual_attributes = erase && selective;
                let mut arg_index = 0usize;
                let fill_char = if erase {
                    ' '
                } else {
                    let arg = self.get_arg(arg_index, -1, true);
                    arg_index += 1;
                    match char::from_u32(arg as u32) {
                        Some(c) => c,
                        None => return,
                    }
                };
                // "Pch can be any value from 32 to 126 or from 160 to 255."
                if (fill_char as u32 >= 32 && fill_char as u32 <= 126)
                    || (fill_char as u32 >= 160 && fill_char as u32 <= 255)
                {
                    let top = i32::min(
                        self.get_arg(arg_index, 1, true) + effective_top_margin,
                        effective_bottom_margin + 1,
                    );
                    arg_index += 1;
                    let left = i32::min(
                        self.get_arg(arg_index, 1, true) + effective_left_margin,
                        effective_right_margin + 1,
                    );
                    arg_index += 1;
                    let bottom = i32::min(
                        self.get_arg(arg_index, self.rows, true) + effective_top_margin,
                        effective_bottom_margin,
                    );
                    arg_index += 1;
                    let right = i32::min(
                        self.get_arg(arg_index, self.columns, true) + effective_left_margin,
                        effective_right_margin,
                    );
                    let style = self.get_style();
                    for row in (top - 1)..bottom {
                        for col in (left - 1)..right {
                            if !selective
                                || text_style::decode_effect(
                                    self.screen_mut().get_style_at(row, col as usize),
                                ) & text_style::CHARACTER_ATTRIBUTE_PROTECTED
                                    == 0
                            {
                                if keep_visual_attributes {
                                    let keep_style =
                                        self.screen_mut().get_style_at(row, col as usize);
                                    self.screen_mut().set_char(
                                        col as usize,
                                        row,
                                        fill_char,
                                        keep_style,
                                    );
                                } else {
                                    self.screen_mut()
                                        .set_char(col as usize, row, fill_char, style);
                                }
                            }
                        }
                    }
                }
            }
            b if b == 'r' as u32 || b == 't' as u32 => {
                // DECCARA / DECRARA: change/reverse attributes in rectangular
                // area.
                let reverse = b == 't' as u32;
                let top = i32::min(self.get_arg(0, 1, true) - 1, effective_bottom_margin)
                    + effective_top_margin;
                let left = i32::min(self.get_arg(1, 1, true) - 1, effective_right_margin)
                    + effective_left_margin;
                let bottom = i32::min(
                    self.get_arg(2, self.rows, true) + 1,
                    effective_bottom_margin - 1,
                ) + effective_top_margin;
                let right = i32::min(
                    self.get_arg(3, self.columns, true) + 1,
                    effective_right_margin - 1,
                ) + effective_left_margin;
                if self.arg_index >= 4 {
                    let arg_index = usize::min(self.arg_index, self.args.len() - 1);
                    for i in 4..=arg_index {
                        let mut bits = 0;
                        let mut set_or_clear = true;
                        match self.get_arg(i, 0, false) {
                            0 => {
                                // Attributes off.
                                bits = text_style::CHARACTER_ATTRIBUTE_BOLD
                                    | text_style::CHARACTER_ATTRIBUTE_UNDERLINE
                                    | text_style::CHARACTER_ATTRIBUTE_BLINK
                                    | text_style::CHARACTER_ATTRIBUTE_INVERSE;
                                if !reverse {
                                    set_or_clear = false;
                                }
                            }
                            1 => bits = text_style::CHARACTER_ATTRIBUTE_BOLD,
                            4 => bits = text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
                            5 => bits = text_style::CHARACTER_ATTRIBUTE_BLINK,
                            7 => bits = text_style::CHARACTER_ATTRIBUTE_INVERSE,
                            22 => {
                                bits = text_style::CHARACTER_ATTRIBUTE_BOLD;
                                set_or_clear = false;
                            }
                            24 => {
                                bits = text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                                set_or_clear = false;
                            }
                            25 => {
                                bits = text_style::CHARACTER_ATTRIBUTE_BLINK;
                                set_or_clear = false;
                            }
                            27 => {
                                bits = text_style::CHARACTER_ATTRIBUTE_INVERSE;
                                set_or_clear = false;
                            }
                            _ => {}
                        }
                        if reverse && !set_or_clear {
                            // Reverse attributes in rectangular area ignores
                            // non-(1,4,5,7) bits.
                        } else {
                            let rectangular_change = self
                                .is_decset_internal_bit_set(DECSET_BIT_RECTANGULAR_CHANGEATTRIBUTE);
                            self.screen_mut().set_or_clear_effect(
                                bits,
                                set_or_clear,
                                reverse,
                                rectangular_change,
                                effective_left_margin,
                                effective_right_margin,
                                top,
                                left,
                                bottom,
                                right,
                            );
                        }
                    }
                }
            }
            _ => self.unknown_sequence(b),
        }
    }

    /// Following a CSI - Control Sequence Introducer, `ESC [`.
    pub(super) fn do_csi(&mut self, b: u32) {
        match b {
            b if b == '!' as u32 => self.continue_sequence(EscapeState::CsiExclamation),
            b if b == '"' as u32 => self.continue_sequence(EscapeState::CsiDoubleQuote),
            b if b == '\'' as u32 => self.continue_sequence(EscapeState::CsiSingleQuote),
            b if b == '$' as u32 => self.continue_sequence(EscapeState::CsiDollar),
            b if b == '*' as u32 => self.continue_sequence(EscapeState::CsiArgsAsterix),
            b if b == '@' as u32 => {
                // CSI{n}@ - Insert n space characters (ICH).
                self.about_to_auto_wrap = false;
                let columns_after_cursor = self.columns - self.cursor_col;
                let spaces_to_insert = i32::min(self.get_arg0(1), columns_after_cursor);
                let chars_to_move = columns_after_cursor - spaces_to_insert;
                let (cursor_col, cursor_row) = (self.cursor_col, self.cursor_row);
                self.screen_mut().block_copy(
                    cursor_col as usize,
                    cursor_row as usize,
                    chars_to_move as usize,
                    1,
                    (cursor_col + spaces_to_insert) as usize,
                    cursor_row as usize,
                );
                self.block_clear_width(
                    cursor_col as usize,
                    cursor_row as usize,
                    spaces_to_insert as usize,
                );
            }
            b if b == 'A' as u32 => {
                // CSI n A - Cursor up (CUU).
                self.set_cursor_row(i32::max(0, self.cursor_row - self.get_arg0(1)));
            }
            b if b == 'B' as u32 => {
                // CSI n B - Cursor down (CUD).
                self.set_cursor_row(i32::min(self.rows - 1, self.cursor_row + self.get_arg0(1)));
            }
            b if b == 'C' as u32 || b == 'a' as u32 => {
                // CSI n C - Cursor forward (CUF) / Horizontal position
                // relative (HPR).
                self.set_cursor_col(i32::min(
                    self.right_margin - 1,
                    self.cursor_col + self.get_arg0(1),
                ));
            }
            b if b == 'D' as u32 => {
                // CSI n D - Cursor backward (CUB).
                self.set_cursor_col(i32::max(
                    self.left_margin,
                    self.cursor_col - self.get_arg0(1),
                ));
            }
            b if b == 'E' as u32 => {
                // CSI n E - Cursor Next Line (CNL).
                self.set_cursor_position(0, self.cursor_row + self.get_arg0(1));
            }
            b if b == 'F' as u32 => {
                // CSI n F - Cursor Previous Line (CPL).
                self.set_cursor_position(0, self.cursor_row - self.get_arg0(1));
            }
            b if b == 'G' as u32 => {
                // CSI n G - Cursor horizontal absolute (CHA).
                self.set_cursor_col(i32::min(i32::max(1, self.get_arg0(1)), self.columns) - 1);
            }
            b if b == 'H' as u32 || b == 'f' as u32 => {
                // CSI ROW;COLUMN H/f - Cursor position (CUP/HVP).
                self.set_cursor_position(self.get_arg1(1) - 1, self.get_arg0(1) - 1);
            }
            b if b == 'I' as u32 => {
                // Cursor Horizontal Forward Tabulation (CHT).
                self.set_cursor_col(self.next_tab_stop(self.get_arg0(1)));
            }
            b if b == 'J' as u32 => {
                // CSI 0,1,2,3 J - Erase in Display (ED).
                match self.get_arg0(0) {
                    0 => {
                        self.block_clear_width(
                            self.cursor_col as usize,
                            self.cursor_row as usize,
                            (self.columns - self.cursor_col) as usize,
                        );
                        self.block_clear(
                            0,
                            (self.cursor_row + 1) as usize,
                            self.columns as usize,
                            (self.rows - (self.cursor_row + 1)) as usize,
                        );
                    }
                    1 => {
                        self.block_clear(0, 0, self.columns as usize, self.cursor_row as usize);
                        self.block_clear_width(
                            0,
                            self.cursor_row as usize,
                            (self.cursor_col + 1) as usize,
                        );
                    }
                    2 => {
                        self.block_clear(0, 0, self.columns as usize, self.rows as usize);
                    }
                    3 => {
                        // Delete all lines saved in the scrollback buffer.
                        self.main_buffer.clear_transcript();
                    }
                    _ => {
                        self.unknown_sequence(b);
                        return;
                    }
                }
                self.about_to_auto_wrap = false;
            }
            b if b == 'K' as u32 => {
                // CSI n K - Erase in line (EL).
                match self.get_arg0(0) {
                    0 => {
                        self.block_clear_width(
                            self.cursor_col as usize,
                            self.cursor_row as usize,
                            (self.columns - self.cursor_col) as usize,
                        );
                    }
                    1 => {
                        self.block_clear_width(
                            0,
                            self.cursor_row as usize,
                            (self.cursor_col + 1) as usize,
                        );
                    }
                    2 => {
                        self.block_clear_width(0, self.cursor_row as usize, self.columns as usize);
                    }
                    _ => {
                        self.unknown_sequence(b);
                        return;
                    }
                }
                self.about_to_auto_wrap = false;
            }
            b if b == 'L' as u32 => {
                // CSI N L - insert N lines (IL).
                let lines_after_cursor = self.bottom_margin - self.cursor_row;
                let lines_to_insert = i32::min(self.get_arg0(1), lines_after_cursor);
                let lines_to_move = lines_after_cursor - lines_to_insert;
                let (cursor_row, columns) = (self.cursor_row, self.columns);
                self.screen_mut().block_copy(
                    0,
                    cursor_row as usize,
                    columns as usize,
                    lines_to_move as usize,
                    0,
                    (cursor_row + lines_to_insert) as usize,
                );
                self.block_clear(
                    0,
                    cursor_row as usize,
                    columns as usize,
                    lines_to_insert as usize,
                );
            }
            b if b == 'M' as u32 => {
                // CSI N M - delete N lines (DL).
                self.about_to_auto_wrap = false;
                let lines_after_cursor = self.bottom_margin - self.cursor_row;
                let lines_to_delete = i32::min(self.get_arg0(1), lines_after_cursor);
                let lines_to_move = lines_after_cursor - lines_to_delete;
                let (cursor_row, columns) = (self.cursor_row, self.columns);
                self.screen_mut().block_copy(
                    0,
                    (cursor_row + lines_to_delete) as usize,
                    columns as usize,
                    lines_to_move as usize,
                    0,
                    cursor_row as usize,
                );
                self.block_clear(
                    0,
                    (cursor_row + lines_to_move) as usize,
                    columns as usize,
                    lines_to_delete as usize,
                );
            }
            b if b == 'P' as u32 => {
                // CSI N P - delete N characters (DCH).
                self.about_to_auto_wrap = false;
                let cells_after_cursor = self.columns - self.cursor_col;
                let cells_to_delete = i32::min(self.get_arg0(1), cells_after_cursor);
                let cells_to_move = cells_after_cursor - cells_to_delete;
                let (cursor_col, cursor_row) = (self.cursor_col, self.cursor_row);
                self.screen_mut().block_copy(
                    (cursor_col + cells_to_delete) as usize,
                    cursor_row as usize,
                    cells_to_move as usize,
                    1,
                    cursor_col as usize,
                    cursor_row as usize,
                );
                self.block_clear_width(
                    (cursor_col + cells_to_move) as usize,
                    cursor_row as usize,
                    cells_to_delete as usize,
                );
            }
            b if b == 'S' as u32 => {
                // CSI N S - scroll up N lines (SU).
                let lines_to_scroll = self.get_arg0(1);
                for _ in 0..lines_to_scroll {
                    self.scroll_down_one_line();
                }
            }
            b if b == 'T' as u32 => {
                if self.arg_index == 0 {
                    // CSI N T - Scroll down N lines (SD).
                    let lines_to_scroll_arg = self.get_arg0(1);
                    let lines_between_margins = self.bottom_margin - self.top_margin;
                    let lines_to_scroll = i32::min(lines_between_margins, lines_to_scroll_arg);
                    let (left, top, right) = (self.left_margin, self.top_margin, self.right_margin);
                    self.screen_mut().block_copy(
                        left as usize,
                        top as usize,
                        (right - left) as usize,
                        (lines_between_margins - lines_to_scroll) as usize,
                        left as usize,
                        (top + lines_to_scroll) as usize,
                    );
                    self.block_clear(
                        left as usize,
                        top as usize,
                        (right - left) as usize,
                        lines_to_scroll as usize,
                    );
                } else {
                    // Initiate highlight mouse tracking - unimplemented.
                    self.unimplemented_sequence(b);
                }
            }
            b if b == 'X' as u32 => {
                // CSI N X - Erase N characters (ECH).
                self.about_to_auto_wrap = false;
                let style = self.get_style();
                let (cursor_col, cursor_row, columns) =
                    (self.cursor_col, self.cursor_row, self.columns);
                let width = i32::min(self.get_arg0(1), columns - cursor_col);
                self.screen_mut().block_set(
                    cursor_col as usize,
                    cursor_row as usize,
                    width as usize,
                    1,
                    ' ',
                    style,
                );
            }
            b if b == 'Z' as u32 => {
                // Cursor Backward Tabulation (CBT).
                let mut number_of_tabs = self.get_arg0(1);
                let mut new_col = self.left_margin;
                for i in (0..self.cursor_col).rev() {
                    if self.tab_stop[i as usize] {
                        number_of_tabs -= 1;
                        if number_of_tabs == 0 {
                            new_col = i32::max(i, self.left_margin);
                            break;
                        }
                    }
                }
                self.cursor_col = new_col;
            }
            b if b == '?' as u32 => self.continue_sequence(EscapeState::CsiQuestionMark),
            b if b == '>' as u32 => self.continue_sequence(EscapeState::CsiBiggerThan),
            b if b == '<' as u32 || b == '=' as u32 => {
                self.continue_sequence(EscapeState::CsiUnsupportedParameterByte);
            }
            b if b == '`' as u32 => {
                // Horizontal position absolute (HPA).
                self.set_cursor_col_respecting_origin_mode(self.get_arg0(1) - 1);
            }
            b if b == 'b' as u32 => {
                // Repeat the preceding graphic character Ps times (REP).
                if let Some(last) = self.last_emitted_code_point {
                    let num_repeat = self.get_arg0(1);
                    for _ in 0..num_repeat {
                        self.emit_code_point(last);
                    }
                }
            }
            b if b == 'c' as u32 => {
                // Primary Device Attributes (DA1).
                if self.get_arg0(0) == 0 {
                    self.write_string("\u{001B}[?64;1;2;4;6;9;15;18;21;22c");
                }
            }
            b if b == 'd' as u32 => {
                // ESC [ Pn d - Vertical Position Absolute.
                self.set_cursor_row(i32::min(i32::max(1, self.get_arg0(1)), self.rows) - 1);
            }
            b if b == 'e' as u32 => {
                // Vertical Position Relative (VPR).
                self.set_cursor_position(self.cursor_col, self.cursor_row + self.get_arg0(1));
            }
            b if b == 'g' as u32 => {
                // Clear tab stop.
                match self.get_arg0(0) {
                    0 => self.tab_stop[self.cursor_col as usize] = false,
                    3 => self.tab_stop.iter_mut().for_each(|stop| *stop = false),
                    _ => {} // Specified to have no effect.
                }
            }
            b if b == 'h' as u32 => {
                // Set Mode.
                self.do_set_mode(true);
            }
            b if b == 'l' as u32 => {
                // Reset Mode.
                self.do_set_mode(false);
            }
            b if b == 'm' as u32 => {
                // Esc [ Pn m - character attributes (SGR).
                self.select_graphic_rendition();
            }
            b if b == 'n' as u32 => {
                // Esc [ Pn n - ECMA-48 Status Report Commands.
                match self.get_arg0(0) {
                    5 => {
                        // Device status report (DSR): Terminal OK.
                        let dsr = [27u8, b'[', b'0', b'n'];
                        self.session.write(&dsr);
                    }
                    6 => {
                        // Cursor position report (CPR).
                        self.write_string(&format!(
                            "\u{001B}[{};{}R",
                            self.cursor_row + 1,
                            self.cursor_col + 1
                        ));
                    }
                    _ => {}
                }
            }
            b if b == 'r' as u32 => {
                // CSI top;bottom r - set top and bottom margins (DECSTBM).
                self.top_margin = i32::max(0, i32::min(self.get_arg0(1) - 1, self.rows - 2));
                self.bottom_margin = i32::max(
                    self.top_margin + 2,
                    i32::min(self.get_arg1(self.rows), self.rows),
                );

                // DECSTBM moves the cursor to column 1, line 1 of the page
                // respecting origin mode.
                self.set_cursor_position(0, 0);
            }
            b if b == 's' as u32 => {
                if self.is_decset_internal_bit_set(DECSET_BIT_LEFTRIGHT_MARGIN_MODE) {
                    // Set left and right margins (DECSLRM).
                    self.left_margin = i32::min(self.get_arg0(1) - 1, self.columns - 2);
                    self.right_margin = i32::max(
                        self.left_margin + 1,
                        i32::min(self.get_arg1(self.columns), self.columns),
                    );
                    // DECSLRM moves the cursor to column 1, line 1 of the
                    // page.
                    self.set_cursor_position(0, 0);
                } else {
                    // Save cursor (ANSI.SYS), available only when DECLRMM is
                    // disabled.
                    self.save_cursor();
                }
            }
            b if b == 't' as u32 => {
                // Window manipulation (from dtterm, as well as extensions).
                match self.get_arg0(0) {
                    11 => self.write_string("\u{001B}[1t"),
                    13 => self.write_string("\u{001B}[3;0;0t"),
                    14 => self.write_string(&format!(
                        "\u{001B}[4;{};{}t",
                        self.rows * self.cell_height_pixels,
                        self.columns * self.cell_width_pixels
                    )),
                    16 => self.write_string(&format!(
                        "\u{001B}[6;{};{}t",
                        self.cell_height_pixels, self.cell_width_pixels
                    )),
                    18 => self.write_string(&format!("\u{001B}[8;{};{}t", self.rows, self.columns)),
                    19 => self.write_string(&format!("\u{001B}[9;{};{}t", self.rows, self.columns)),
                    20 => self.write_string("\u{001B}]LIconLabel\u{001B}\\"),
                    21 => self.write_string("\u{001B}]l\u{001B}\\"),
                    22 => {
                        // Save xterm icon and window title on stack.
                        if let Some(title) = self.title.clone() {
                            self.title_stack.push_back(title);
                            if self.title_stack.len() > 20 {
                                // Limit size.
                                self.title_stack.pop_front();
                            }
                        }
                    }
                    23 => {
                        // Restore from stack.
                        if let Some(title) = self.title_stack.pop_back() {
                            self.set_title(Some(title));
                        }
                    }
                    _ => {} // Ignore window manipulation.
                }
            }
            b if b == 'u' as u32 => {
                // Restore cursor (ANSI.SYS).
                self.restore_cursor();
            }
            b if b == ' ' as u32 => self.continue_sequence(EscapeState::CsiArgsSpace),
            _ => self.parse_arg(b),
        }
    }

    /// `CSI P_m h` for set or `CSI P_m l` for reset ANSI mode.
    pub(super) fn do_set_mode(&mut self, new_value: bool) {
        let mode_bit = self.get_arg0(0);
        match mode_bit {
            4 => {
                // Set="Insert Mode". Reset="Replace Mode" (IRM).
                self.insert_mode = new_value;
            }
            20 => {
                // Normal Linefeed (LNM).
                self.unknown_parameter(mode_bit);
            }
            34 => {
                // Normal cursor visibility - used with TERM=screen.
            }
            _ => self.unknown_parameter(mode_bit),
        }
    }

    /// Processes the next ASCII character of a parameter.
    pub(super) fn parse_arg(&mut self, b: u32) {
        if (b'0' as u32..=b'9' as u32).contains(&b) {
            if self.arg_index < self.args.len() {
                let old_value = self.args[self.arg_index];
                let this_digit = (b - '0' as u32) as i32;
                let value;
                if old_value >= 0 {
                    value = old_value * 10 + this_digit;
                } else {
                    value = this_digit;
                }
                self.args[self.arg_index] = if value > 9999 { 9999 } else { value };
            }
            let state = self.escape_state;
            self.continue_sequence(state);
        } else if b == ';' as u32 || b == ':' as u32 {
            if self.arg_index + 1 < self.args.len() {
                self.arg_index += 1;
                if b == ':' as u32 {
                    self.args_sub_params_bitset |= 1 << self.arg_index;
                }
            } else {
                log::error!("Too many parameters when in state: {:?}", self.escape_state);
            }
            let state = self.escape_state;
            self.continue_sequence(state);
        } else {
            self.unknown_sequence(b);
        }
    }

    pub(super) fn get_arg0(&self, default_value: i32) -> i32 {
        self.get_arg(0, default_value, true)
    }

    pub(super) fn get_arg1(&self, default_value: i32) -> i32 {
        self.get_arg(1, default_value, true)
    }

    pub(super) fn get_arg(
        &self,
        index: usize,
        default_value: i32,
        treat_zero_as_default: bool,
    ) -> i32 {
        let mut result = self.args[index];
        if result < 0 || (result == 0 && treat_zero_as_default) {
            result = default_value;
        }
        result
    }
}
