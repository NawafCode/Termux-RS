//! The terminal emulator state machine — port of `TerminalEmulator.java`.
//!
//! Renders text into a screen, containing all terminal-specific knowledge and
//! state. Emulates a subset of the X Window System xterm terminal.
//!
//! Protocol-specific handlers live in sibling submodules:
//! - [`super::state`]: parser states (`EscapeState`), DECSET bits and snapshots
//! - [`super::csi`]: CSI and DECSET/DECRST sequences
//! - [`super::sgr`]: Select Graphic Rendition attributes and colors
//! - [`super::osc`]: OSC, iTerm2 inline images (OSC 1337) and APC sequences
//! - [`super::dcs`]: DCS and Sixel graphics sequences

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

use std::collections::VecDeque;
use std::sync::OnceLock;

use crate::emulator::colors::TerminalColors;
use crate::emulator::iterm_image::ITermImage;
use crate::emulator::state::*;
use crate::emulator::{EmulatorClient, TerminalOutput};
use crate::screen::{text_style, TerminalBuffer};
use crate::wcwidth;
use unicode_properties::UnicodeGeneralCategory;

/// Whether Unicode has no character for `c`.
///
/// Looking up the category takes as long as the rest of the work on a character, so
/// the answers are kept, for 256 characters at a time once one of them is printed.
#[inline]
fn is_unassigned(c: char) -> bool {
    const BLOCK: usize = 256;
    static BLOCKS: [OnceLock<[u64; BLOCK / 64]>; (char::MAX as usize + 1) / BLOCK] =
        [const { OnceLock::new() }; (char::MAX as usize + 1) / BLOCK];

    let index = c as usize % BLOCK;
    let block = BLOCKS[c as usize / BLOCK].get_or_init(|| {
        let mut unassigned = [0; BLOCK / 64];
        let first = c as u32 - index as u32;
        for offset in 0..BLOCK {
            if char::from_u32(first + offset as u32).is_some_and(|c| {
                c.general_category() == unicode_properties::GeneralCategory::Unassigned
            }) {
                unassigned[offset / 64] |= 1 << (offset % 64);
            }
        }
        unassigned
    });
    block[index / 64] >> (index % 64) & 1 != 0
}

/// The character at the start of `bytes` and its length, unless it is ASCII, incomplete or
/// not well-formed.
#[inline]
fn decode_utf8(bytes: &[u8]) -> Option<(char, usize)> {
    let continuation = |index: usize| match bytes.get(index) {
        Some(&b) if b & 0b1100_0000 == 0b1000_0000 => Some(u32::from(b & 0b0011_1111)),
        _ => None,
    };
    let first = u32::from(bytes[0]);
    let (code_point, length, lowest) = match bytes[0] {
        0xC2..=0xDF => ((first & 0x1F) << 6 | continuation(1)?, 2, 0x80),
        0xE0..=0xEF => (
            (first & 0x0F) << 12 | continuation(1)? << 6 | continuation(2)?,
            3,
            0x800,
        ),
        0xF0..=0xF4 => (
            (first & 0x07) << 18
                | continuation(1)? << 12
                | continuation(2)? << 6
                | continuation(3)?,
            4,
            0x1_0000,
        ),
        _ => return None,
    };
    if code_point < lowest {
        return None;
    }
    Some((char::from_u32(code_point)?, length))
}

pub struct TerminalEmulator {
    pub(super) session: Box<dyn TerminalOutput>,
    pub(super) client: Box<dyn EmulatorClient>,

    pub(super) title: Option<String>,
    pub(super) title_stack: VecDeque<String>,

    /// The cursor position. Between (0,0) and (rows-1, columns-1).
    pub(super) cursor_row: i32,
    pub(super) cursor_col: i32,

    /// The number of character rows and columns in the terminal screen.
    pub(super) rows: i32,
    pub(super) columns: i32,

    /// Size of a terminal cell in pixels.
    pub(super) cell_width_pixels: i32,
    pub(super) cell_height_pixels: i32,

    /// The terminal cursor style, one of `TERMINAL_CURSOR_STYLE_*`.
    pub(super) cursor_style: i32,

    /// The normal screen buffer.
    pub(super) main_buffer: TerminalBuffer,
    /// The alternate screen buffer, exactly as large as the display.
    pub(super) alt_buffer: TerminalBuffer,
    /// Whether the alternate buffer is currently active.
    pub(super) use_alt_buffer: bool,

    /// The current argument of the current escape sequence.
    pub(super) arg_index: usize,
    /// The arguments of the current escape sequence.
    pub(super) args: [i32; MAX_ESCAPE_PARAMETERS],
    /// Bit N is set if `args[N]` is a sub parameter (after a colon).
    pub(super) args_sub_params_bitset: i32,

    /// The terminal control arguments string buffer (OSC, DCS, APC).
    pub(super) terminal_control_args: String,
    pub(super) terminal_control_args_max_length: usize,

    /// The integer OSC `type` received as `ESC ] type ;`, or -1 if unknown.
    pub(super) osc_type: i32,

    /// Whether an `ESC` has been received inside the current DCS command.
    pub(super) dcs_esc: bool,

    /// Whether processing a sixel `DCS q s..s ST` or
    /// `DCS P1; P2; P3; q s..s ST` command.
    pub(super) dcs_sixel: bool,
    /// Whether to check if a sixel command is being received when processing
    /// a DCS command.
    pub(super) dcs_check_if_sixel: bool,
    /// The command part number in case a long sixel command was broken into
    /// parts for processing.
    pub(super) sixel_command_part_num: i32,
    /// The capacity to set for [`Self::terminal_control_args`] used to store
    /// sixel commands before processing.
    pub(super) sixel_args_capacity: Option<usize>,
    /// The iTerm image if a multipart iTerm image command is being processed.
    pub(super) iterm_image: Option<ITermImage>,
    /// Whether to ignore CR/LF received inside an OSC command, like for iTerm
    /// images.
    pub(super) ignore_crlf_for_osc: bool,

    /// True if the current escape sequence should continue, false if it
    /// should be terminated. Used when parsing a single character.
    pub(super) continue_sequence: bool,
    /// The current state of the escape sequence state machine.
    pub(super) escape_state: EscapeState,

    pub(super) saved_state_main: SavedScreenState,
    pub(super) saved_state_alt: SavedScreenState,

    /// ISO 2022 character set selection.
    pub(super) use_line_drawing_g0: bool,
    pub(super) use_line_drawing_g1: bool,
    pub(super) use_line_drawing_uses_g0: bool,

    pub(super) current_dec_set_flags: i32,
    pub(super) saved_dec_set_flags: i32,
    pub(super) sync_output_deadline: Option<std::time::Instant>,

    /// If insert mode (as opposed to replace mode) is active.
    pub(super) insert_mode: bool,

    /// An array of tab stops. `tab_stop[i]` is true if there is a tab stop
    /// set for column i.
    pub(super) tab_stop: Vec<bool>,

    /// Margins. Bottom margin is the first row after the scrolling region.
    pub(super) top_margin: i32,
    pub(super) bottom_margin: i32,
    pub(super) left_margin: i32,
    pub(super) right_margin: i32,

    /// If the next character to be emitted will be automatically wrapped to
    /// the next line.
    pub(super) about_to_auto_wrap: bool,

    pub(super) cursor_blinking_enabled: bool,
    pub(super) cursor_blink_state: bool,

    /// Current foreground, background and underline colors. Can either be a
    /// color index in [0,259] or a truecolor (24-bit) value.
    pub(super) fore_color: i32,
    pub(super) back_color: i32,
    pub(super) underline_color: i32,

    /// Current text style effect.
    pub(super) effect: i32,

    /// The number of scrolled lines since the last call to
    /// [`TerminalEmulator::clear_scroll_counter`].
    pub(super) scroll_counter: i32,

    /// The cached value for the top row shown in the view.
    pub(super) top_row: i32,

    /// If automatic scrolling of the terminal is disabled.
    pub(super) auto_scroll_disabled: bool,

    pub(super) utf8_to_follow: u8,
    pub(super) utf8_index: usize,
    pub(super) utf8_input_buffer: [u8; 4],
    pub(super) last_emitted_code_point: Option<char>,

    pub colors: TerminalColors,
}

impl TerminalEmulator {
    pub fn new(
        session: Box<dyn TerminalOutput>,
        columns: i32,
        rows: i32,
        cell_width_pixels: i32,
        cell_height_pixels: i32,
        transcript_rows: Option<i32>,
        client: Box<dyn EmulatorClient>,
    ) -> Self {
        let transcript_rows = match transcript_rows {
            Some(value)
                if value >= TERMINAL_TRANSCRIPT_ROWS_MIN
                    && value <= TERMINAL_TRANSCRIPT_ROWS_MAX =>
            {
                value
            }
            _ => DEFAULT_TERMINAL_TRANSCRIPT_ROWS,
        };

        let mut emulator = Self {
            session,
            client,
            title: None,
            title_stack: VecDeque::new(),
            cursor_row: 0,
            cursor_col: 0,
            rows,
            columns,
            cell_width_pixels,
            cell_height_pixels,
            cursor_style: DEFAULT_TERMINAL_CURSOR_STYLE,
            main_buffer: TerminalBuffer::new(
                columns as usize,
                transcript_rows as usize,
                rows as usize,
            ),
            alt_buffer: TerminalBuffer::new(columns as usize, rows as usize, rows as usize),
            use_alt_buffer: false,
            arg_index: 0,
            args: [0; MAX_ESCAPE_PARAMETERS],
            args_sub_params_bitset: 0,
            terminal_control_args: String::with_capacity(TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY),
            terminal_control_args_max_length: TERMINAL_CONTROL_ARGS_DEFAULT_MAX_LENGTH,
            osc_type: -1,
            dcs_esc: false,
            dcs_sixel: false,
            dcs_check_if_sixel: true,
            sixel_command_part_num: 0,
            sixel_args_capacity: None,
            iterm_image: None,
            ignore_crlf_for_osc: false,
            continue_sequence: false,
            escape_state: EscapeState::None,
            saved_state_main: SavedScreenState::default(),
            saved_state_alt: SavedScreenState::default(),
            use_line_drawing_g0: false,
            use_line_drawing_g1: false,
            use_line_drawing_uses_g0: true,
            current_dec_set_flags: 0,
            saved_dec_set_flags: 0,
            sync_output_deadline: None,
            insert_mode: false,
            tab_stop: vec![false; columns as usize],
            top_margin: 0,
            bottom_margin: rows,
            left_margin: 0,
            right_margin: columns,
            about_to_auto_wrap: false,
            cursor_blinking_enabled: false,
            cursor_blink_state: false,
            fore_color: text_style::COLOR_INDEX_FOREGROUND,
            back_color: text_style::COLOR_INDEX_BACKGROUND,
            underline_color: text_style::COLOR_INDEX_FOREGROUND,
            effect: 0,
            scroll_counter: 0,
            top_row: 0,
            auto_scroll_disabled: false,
            utf8_to_follow: 0,
            utf8_index: 0,
            utf8_input_buffer: [0; 4],
            last_emitted_code_point: None,
            colors: TerminalColors::new(),
        };
        emulator.reset();
        emulator
    }

    /// The currently active screen buffer.
    pub fn get_screen(&self) -> &TerminalBuffer {
        self.screen()
    }

    /// The currently active screen buffer (mutable).
    pub fn get_screen_mut(&mut self) -> &mut TerminalBuffer {
        self.screen_mut()
    }

    /// The current foreground color (an index or a 24-bit ARGB value).
    pub fn fore_color(&self) -> i32 {
        self.fore_color
    }

    /// The current background color (an index or a 24-bit ARGB value).
    pub fn back_color(&self) -> i32 {
        self.back_color
    }

    /// The current text style effect bits.
    pub fn effect(&self) -> i32 {
        self.effect
    }

    pub(super) fn screen(&self) -> &TerminalBuffer {
        if self.use_alt_buffer {
            &self.alt_buffer
        } else {
            &self.main_buffer
        }
    }

    pub(super) fn screen_mut(&mut self) -> &mut TerminalBuffer {
        if self.use_alt_buffer {
            &mut self.alt_buffer
        } else {
            &mut self.main_buffer
        }
    }

    pub fn rows(&self) -> i32 {
        self.rows
    }

    pub fn columns(&self) -> i32 {
        self.columns
    }

    pub fn cell_width_pixels(&self) -> i32 {
        self.cell_width_pixels
    }

    pub fn cell_height_pixels(&self) -> i32 {
        self.cell_height_pixels
    }

    pub fn is_alternate_buffer_active(&self) -> bool {
        self.use_alt_buffer
    }

    pub fn get_cursor_row(&self) -> i32 {
        self.cursor_row
    }

    pub fn get_cursor_col(&self) -> i32 {
        self.cursor_col
    }

    pub fn get_cursor_style(&self) -> i32 {
        self.cursor_style
    }

    pub fn set_cursor_style(&mut self) {
        self.cursor_style = match self.client.get_terminal_cursor_style() {
            Some(
                style @ (TERMINAL_CURSOR_STYLE_BLOCK
                | TERMINAL_CURSOR_STYLE_UNDERLINE
                | TERMINAL_CURSOR_STYLE_BAR),
            ) => style,
            _ => DEFAULT_TERMINAL_CURSOR_STYLE,
        };
    }

    /// Sets the cursor style from a client-provided style — port of
    /// `TerminalEmulator.setCursorStyle()` for embedders which pass the style
    /// explicitly instead of providing an [`EmulatorClient`].
    pub fn set_cursor_style_from_client(&mut self, style: Option<i32>) {
        self.cursor_style = match style {
            Some(
                style @ (TERMINAL_CURSOR_STYLE_BLOCK
                | TERMINAL_CURSOR_STYLE_UNDERLINE
                | TERMINAL_CURSOR_STYLE_BAR),
            ) => style,
            _ => DEFAULT_TERMINAL_CURSOR_STYLE,
        };
    }

    pub fn is_reverse_video(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_REVERSE_VIDEO)
    }

    pub fn is_cursor_enabled(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_CURSOR_ENABLED)
    }

    pub fn should_cursor_be_visible(&self) -> bool {
        if !self.is_cursor_enabled() {
            false
        } else if self.cursor_blinking_enabled {
            self.cursor_blink_state
        } else {
            true
        }
    }

    pub fn set_cursor_blinking_enabled(&mut self, cursor_blinking_enabled: bool) {
        self.cursor_blinking_enabled = cursor_blinking_enabled;
    }

    pub fn set_cursor_blink_state(&mut self, cursor_blink_state: bool) {
        self.cursor_blink_state = cursor_blink_state;
    }

    pub fn is_keypad_application_mode(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_KEYPAD)
    }

    pub fn is_cursor_keys_application_mode(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_CURSOR_KEYS)
    }

    /// If mouse events are being sent as escape codes to the terminal.
    pub fn is_mouse_tracking_active(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE)
            || self.is_decset_internal_bit_set(DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT)
    }

    pub(super) fn is_decset_internal_bit_set(&self, bit: i32) -> bool {
        self.current_dec_set_flags & bit != 0
    }

    pub(super) fn set_decset_internal_bit(&mut self, internal_bit: i32, set: bool) {
        if set {
            // The mouse modes are mutually exclusive.
            if internal_bit == DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE {
                self.set_decset_internal_bit(DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT, false);
            } else if internal_bit == DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT {
                self.set_decset_internal_bit(DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE, false);
            }
        }
        if set {
            self.current_dec_set_flags |= internal_bit;
        } else {
            self.current_dec_set_flags &= !internal_bit;
        }
    }

    pub(super) fn map_dec_set_bit_to_internal_bit(decset_bit: i32) -> i32 {
        match decset_bit {
            1 => DECSET_BIT_APPLICATION_CURSOR_KEYS,
            5 => DECSET_BIT_REVERSE_VIDEO,
            6 => DECSET_BIT_ORIGIN_MODE,
            7 => DECSET_BIT_AUTOWRAP,
            25 => DECSET_BIT_CURSOR_ENABLED,
            66 => DECSET_BIT_APPLICATION_KEYPAD,
            69 => DECSET_BIT_LEFTRIGHT_MARGIN_MODE,
            1000 => DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE,
            1002 => DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT,
            1004 => DECSET_BIT_SEND_FOCUS_EVENTS,
            1006 => DECSET_BIT_MOUSE_PROTOCOL_SGR,
            2004 => DECSET_BIT_BRACKETED_PASTE_MODE,
            2026 => DECSET_BIT_SYNCHRONIZED_OUTPUT,
            _ => -1,
        }
    }

    pub(super) fn set_synchronized_output(&mut self, enabled: bool) {
        self.sync_output_deadline =
            enabled.then(|| std::time::Instant::now() + SYNCHRONIZED_OUTPUT_TIMEOUT);
    }

    pub fn is_synchronized_output_active(&self) -> bool {
        self.is_decset_internal_bit_set(DECSET_BIT_SYNCHRONIZED_OUTPUT)
            && self
                .sync_output_deadline
                .is_some_and(|deadline| std::time::Instant::now() < deadline)
    }

    pub fn sync_output_remaining(&self) -> Option<std::time::Duration> {
        if !self.is_decset_internal_bit_set(DECSET_BIT_SYNCHRONIZED_OUTPUT) {
            return None;
        }
        self.sync_output_deadline
            .and_then(|deadline| deadline.checked_duration_since(std::time::Instant::now()))
    }

    pub fn expire_synchronized_output_if_elapsed(&mut self) -> bool {
        if self.is_decset_internal_bit_set(DECSET_BIT_SYNCHRONIZED_OUTPUT)
            && self
                .sync_output_deadline
                .is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.set_decset_internal_bit(DECSET_BIT_SYNCHRONIZED_OUTPUT, false);
            self.sync_output_deadline = None;
            true
        } else {
            false
        }
    }

    /// Sends a mouse event to the shell.
    ///
    /// `mouse_button` — one of the `MOUSE_*` constants.
    pub fn send_mouse_event(&mut self, mouse_button: i32, column: i32, row: i32, pressed: bool) {
        let mut mouse_button = mouse_button;
        let column = column.clamp(1, self.columns);
        let row = row.clamp(1, self.rows);

        if mouse_button == MOUSE_LEFT_BUTTON_MOVED
            && !self.is_decset_internal_bit_set(DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT)
        {
            // Do not send tracking.
        } else if self.is_decset_internal_bit_set(DECSET_BIT_MOUSE_PROTOCOL_SGR) {
            let suffix = if pressed { 'M' } else { 'm' };
            self.write_string(&format!("\u{001B}[<{mouse_button};{column};{row}{suffix}"));
        } else {
            mouse_button = if pressed { mouse_button } else { 3 }; // 3 for release of all buttons.
                                                                   // Clip to screen, and clip to the limits of 8-bit data.
            let out_of_bounds = column > 255 - 32 || row > 255 - 32;
            if !out_of_bounds {
                let data = [
                    0x1bu8,
                    b'[',
                    b'M',
                    (32 + mouse_button) as u8,
                    (32 + column) as u8,
                    (32 + row) as u8,
                ];
                self.session.write(&data);
            }
        }
    }

    pub fn resize(
        &mut self,
        columns: i32,
        rows: i32,
        cell_width_pixels: i32,
        cell_height_pixels: i32,
    ) {
        self.cell_width_pixels = cell_width_pixels;
        self.cell_height_pixels = cell_height_pixels;

        if self.rows == rows && self.columns == columns {
            return;
        } else if columns < 2 || rows < 2 {
            panic!("rows={rows}, columns={columns}");
        }

        if self.rows != rows {
            self.rows = rows;
            self.top_margin = 0;
            self.bottom_margin = self.rows;
        }
        if self.columns != columns {
            let old_columns = self.columns;
            self.columns = columns;
            let old_tab_stop = std::mem::take(&mut self.tab_stop);
            self.set_default_tab_stops();
            let to_transfer = usize::min(old_columns as usize, columns as usize);
            self.tab_stop[..to_transfer].copy_from_slice(&old_tab_stop[..to_transfer]);
            self.left_margin = 0;
            self.right_margin = self.columns;
        }

        self.resize_screen();
    }

    pub(super) fn resize_screen(&mut self) {
        let mut cursor = [self.cursor_col, self.cursor_row];
        let rows = self.rows as usize;
        let columns = self.columns as usize;
        let alt = self.use_alt_buffer;
        let new_total_rows = if alt {
            rows
        } else {
            self.main_buffer.total_rows()
        };
        let style = self.get_style();
        self.screen_mut()
            .resize(columns, rows, new_total_rows, &mut cursor, style, alt);
        self.cursor_col = cursor[0];
        self.cursor_row = cursor[1];
    }

    pub(super) fn set_default_tab_stops(&mut self) {
        self.tab_stop = (0..self.columns).map(|i| (i & 7) == 0 && i != 0).collect();
    }

    /// Accepts bytes (typically from the pseudo-teletype) and processes them.
    pub fn append(&mut self, buffer: &[u8]) {
        let mut i = 0;
        let len = buffer.len();

        while i < len {
            if self.utf8_to_follow == 0 {
                let consumed = match self.escape_state {
                    EscapeState::None => self.append_fast(&buffer[i..]),
                    EscapeState::Osc => self.collect_osc_run(&buffer[i..]),
                    _ => 0,
                };
                if consumed > 0 {
                    i += consumed;
                    continue;
                }
            }
            self.process_byte(buffer[i]);
            i += 1;
        }

        if self.screen().has_bitmaps() {
            self.screen_mut().do_terminal_bitmaps_gc(300000);
        }
    }

    /// Processes as much of the start of `buffer` as possible at once, outside of any
    /// escape sequence. Returns the number of bytes, 0 if [`Self::process_byte`] has to
    /// take the first one. Both have the same result.
    #[inline]
    fn append_fast(&mut self, buffer: &[u8]) -> usize {
        match buffer[0] {
            b'\r' => {
                self.set_cursor_col(self.left_margin);
                1
            }
            b'\n' => {
                self.do_linefeed();
                1
            }
            0x1B => self.process_csi(buffer),
            0x20..=0x7E if self.can_write_runs() => {
                let length = super::simd::scan_printable_ascii(buffer);
                self.emit_ascii_run(&buffer[..length]);
                length
            }
            0x80..
                if self.can_write_runs()
                    && self.is_decset_internal_bit_set(DECSET_BIT_AUTOWRAP) =>
            {
                self.emit_utf8_run(buffer)
            }
            _ => 0,
        }
    }

    /// Whether characters replace those at the cursor, as they are.
    #[inline]
    fn can_write_runs(&self) -> bool {
        let use_line_drawing = if self.use_line_drawing_uses_g0 {
            self.use_line_drawing_g0
        } else {
            self.use_line_drawing_g1
        };
        !self.insert_mode
            && !use_line_drawing
            && (0..self.right_margin).contains(&self.cursor_col)
            && (0..self.rows).contains(&self.cursor_row)
    }

    /// Processes the control sequence at the start of `buffer`, if it is complete and has
    /// nothing but parameters, maybe after a question mark. Returns its length or 0.
    fn process_csi(&mut self, buffer: &[u8]) -> usize {
        if buffer.get(1) != Some(&b'[') {
            return 0;
        }
        // If the sequence turns out to be another one, it is started again and these are
        // reset.
        self.start_escape_sequence();
        self.escape_state = EscapeState::None;
        let is_private = buffer.get(2) == Some(&b'?');
        let mut index = 0;
        let mut value = -1;
        for (offset, &b) in buffer.iter().enumerate().skip(2 + usize::from(is_private)) {
            match b {
                b'0'..=b'9' => value = i32::min(value.max(0) * 10 + i32::from(b - b'0'), 9999),
                b';' | b':' => {
                    if index + 1 == MAX_ESCAPE_PARAMETERS {
                        return 0;
                    }
                    self.args[index] = value;
                    value = -1;
                    index += 1;
                    if b == b':' {
                        self.args_sub_params_bitset |= 1 << index;
                    }
                }
                0x40..=0x7E => {
                    self.args[index] = value;
                    self.arg_index = index;
                    if b == b'm' && !is_private {
                        self.select_graphic_rendition();
                    } else {
                        self.continue_sequence = false;
                        if is_private {
                            self.escape_state = EscapeState::CsiQuestionMark;
                            self.do_csi_question_mark(b.into());
                        } else {
                            self.escape_state = EscapeState::Csi;
                            self.do_csi(b.into());
                        }
                        if !self.continue_sequence {
                            self.escape_state = EscapeState::None;
                        }
                    }
                    return offset + 1;
                }
                _ => return 0,
            }
        }
        0
    }

    /// Emits the characters at the start of `buffer`, which are not all ASCII, and returns
    /// the number of bytes. Stops at anything that is not well-formed or not printable.
    fn emit_utf8_run(&mut self, buffer: &[u8]) -> usize {
        const MAX_CHARS: usize = 64;
        // From here on `emit_ascii_run` is faster.
        const MAX_ASCII: usize = 16;

        let mut text = [' '; MAX_CHARS];
        let mut widths = [1u8; MAX_CHARS];
        let mut count = 0;
        let mut ascii = 0;
        let mut offset = 0;
        while count < MAX_CHARS && offset < buffer.len() && ascii < MAX_ASCII {
            let b = buffer[offset];
            if b < 0x80 {
                if !(0x20..=0x7E).contains(&b) {
                    break;
                }
                text[count] = b as char;
                ascii += 1;
                offset += 1;
            } else {
                let Some((mut c, length)) = decode_utf8(&buffer[offset..]) else {
                    break;
                };
                if c <= '\u{9F}' {
                    break; // A control character.
                }
                if is_unassigned(c) {
                    c = UNICODE_REPLACEMENT_CHAR;
                }
                text[count] = c;
                widths[count] = wcwidth::width(c) as u8;
                ascii = 0;
                offset += length;
            }
            count += 1;
        }
        self.emit_run(&text[..count], &widths[..count]);
        offset
    }

    /// Like [`Self::emit_code_point`] for each character of `text`, which has the display
    /// widths `widths`. Needs auto wrap and [`Self::can_write_runs`].
    fn emit_run(&mut self, text: &[char], widths: &[u8]) {
        let style = self.get_style();
        let mut start = 0;
        while start < text.len() {
            let is_last_column = self.cursor_col == self.right_margin - 1;
            if is_last_column
                && (widths[start] == 2 || (widths[start] == 1 && self.about_to_auto_wrap))
            {
                self.wrap_line();
            }

            let available = (self.right_margin - self.cursor_col) as usize;
            let mut cells = 0;
            let mut end = start;
            if widths[start] != 0 {
                while end < text.len() && cells + usize::from(widths[end]) <= available {
                    cells += usize::from(widths[end]);
                    end += 1;
                }
            }
            if end == start {
                // Belongs to what was written before, or does not fit at all.
                self.emit_code_point(text[start]);
                start += 1;
                continue;
            }

            let (cursor_col, cursor_row) = (self.cursor_col as usize, self.cursor_row);
            let (run, run_widths) = (&text[start..end], &widths[start..end]);
            if self
                .screen_mut()
                .set_run(cursor_col, cursor_row, run, run_widths, style)
            {
                self.last_emitted_code_point = run.last().copied();
                self.about_to_auto_wrap = cells == available;
                self.cursor_col = i32::min(self.cursor_col + cells as i32, self.right_margin - 1);
            } else {
                for &c in run {
                    self.emit_code_point(c);
                }
            }
            start = end;
        }
    }

    /// Emits `c` `count` times.
    pub(super) fn repeat_code_point(&mut self, c: char, count: usize) {
        const PART: usize = 64;
        let mut count = count;
        if self.is_decset_internal_bit_set(DECSET_BIT_AUTOWRAP) && self.can_write_runs() {
            let (text, widths) = ([c; PART], [wcwidth::width(c) as u8; PART]);
            while count > 0 {
                let part = count.min(PART);
                self.emit_run(&text[..part], &widths[..part]);
                count -= part;
            }
        }
        for _ in 0..count {
            self.emit_code_point(c);
        }
    }

    /// Goes on in the next line, as the current one is full.
    fn wrap_line(&mut self) {
        let cursor_row = self.cursor_row;
        self.screen_mut().set_line_wrap(cursor_row);
        self.cursor_col = self.left_margin;
        if cursor_row + 1 < self.bottom_margin {
            self.cursor_row += 1;
        } else {
            self.scroll_down_one_line();
        }
        self.about_to_auto_wrap = false;
    }

    /// Fast path for emitting a contiguous run of printable ASCII (`0x20..=0x7E`)
    /// when in `EscapeState::None`, not in insert mode, and not using DEC line drawing.
    fn emit_ascii_run(&mut self, mut run: &[u8]) {
        let auto_wrap = self.is_decset_internal_bit_set(DECSET_BIT_AUTOWRAP);
        let style = self.get_style();

        while !run.is_empty() {
            if auto_wrap && self.about_to_auto_wrap && self.cursor_col == self.right_margin - 1 {
                self.wrap_line();
            }

            if self.cursor_col >= self.right_margin {
                // Cursor outside right margin (e.g. DECLRMM): defer to generic path.
                for &b in run {
                    self.emit_code_point(b as char);
                }
                return;
            }

            let available = (self.right_margin - self.cursor_col) as usize;
            let count = run.len().min(available);
            let chunk = &run[..count];
            let cursor_col = self.cursor_col as usize;
            let cursor_row = self.cursor_row;
            self.screen_mut()
                .set_ascii_run(cursor_col, cursor_row, chunk, style);
            self.last_emitted_code_point = Some(chunk[count - 1] as char);

            if count == available {
                self.cursor_col = self.right_margin - 1;
                if auto_wrap {
                    self.about_to_auto_wrap = true;
                }
            } else {
                self.cursor_col += count as i32;
                if auto_wrap {
                    self.about_to_auto_wrap = false;
                }
            }

            run = &run[count..];
        }
    }

    fn process_byte(&mut self, byte_to_process: u8) {
        if self.utf8_to_follow > 0 {
            if (byte_to_process & 0b1100_0000) == 0b1000_0000 {
                // 10xxxxxx, a continuation byte.
                self.utf8_input_buffer[self.utf8_index] = byte_to_process;
                self.utf8_index += 1;
                self.utf8_to_follow -= 1;
                if self.utf8_to_follow == 0 {
                    let first_byte_mask: u8 = match self.utf8_index {
                        2 => 0b0001_1111,
                        3 => 0b0000_1111,
                        _ => 0b0000_0111,
                    };
                    let mut code_point = (self.utf8_input_buffer[0] & first_byte_mask) as u32;
                    for &byte in self.utf8_input_buffer.iter().take(self.utf8_index).skip(1) {
                        code_point = (code_point << 6) | (byte & 0b0011_1111) as u32;
                    }
                    if ((code_point <= 0b1111111) && self.utf8_index > 1)
                        || (code_point < 0b11111111111 && self.utf8_index > 2)
                        || (code_point < 0b1111111111111111 && self.utf8_index > 3)
                    {
                        // Overlong encoding.
                        code_point = UNICODE_REPLACEMENT_CHAR as u32;
                    }

                    self.utf8_index = 0;
                    self.utf8_to_follow = 0;

                    if code_point >= 0x80 && code_point <= 0x9F {
                        // Sequence decoded to a C1 control character which we
                        // ignore, like xterm.
                    } else {
                        // Mirror Character.getType(): unassigned code points
                        // and surrogates are replaced with U+FFFD.
                        match char::from_u32(code_point) {
                            Some(c) if is_unassigned(c) => {
                                self.emit_code_point(UNICODE_REPLACEMENT_CHAR)
                            }
                            Some(c) => self.process_code_point(c),
                            None => self.emit_code_point(UNICODE_REPLACEMENT_CHAR),
                        }
                    }
                }
            } else {
                // Not a UTF-8 continuation byte so replace the entire
                // sequence up to now with the replacement char:
                self.utf8_index = 0;
                self.utf8_to_follow = 0;
                self.emit_code_point(UNICODE_REPLACEMENT_CHAR);
                // The Unicode Standard: ill-formed successor bytes that
                // themselves start a well-formed sequence are not consumed.
                self.process_byte(byte_to_process);
            }
        } else if (byte_to_process & 0b1000_0000) == 0 {
            // 7-bit ASCII character.
            self.process_code_point(byte_to_process as char);
        } else if (byte_to_process & 0b1110_0000) == 0b1100_0000 {
            // 110xxxxx, a two-byte sequence.
            self.utf8_to_follow = 1;
            self.utf8_input_buffer[self.utf8_index] = byte_to_process;
            self.utf8_index += 1;
        } else if (byte_to_process & 0b1111_0000) == 0b1110_0000 {
            // 1110xxxx, a three-byte sequence.
            self.utf8_to_follow = 2;
            self.utf8_input_buffer[self.utf8_index] = byte_to_process;
            self.utf8_index += 1;
        } else if (byte_to_process & 0b1111_1000) == 0b1111_0000 {
            // 11110xxx, a four-byte sequence.
            self.utf8_to_follow = 3;
            self.utf8_input_buffer[self.utf8_index] = byte_to_process;
            self.utf8_index += 1;
        } else {
            // Not a valid UTF-8 sequence start, signal invalid data:
            self.process_code_point(UNICODE_REPLACEMENT_CHAR);
        }
    }

    /// Processes one decoded code point.
    pub fn process_code_point(&mut self, b: char) {
        let b = b as u32;

        // The Application Program-Control (APC) string might be arbitrary
        // non-printable characters, so handle that early.
        match self.escape_state {
            EscapeState::Apc => {
                self.continue_sequence = false;
                self.receive_apc(b);
                if !self.continue_sequence {
                    self.escape_state = EscapeState::None;
                }
                return;
            }
            EscapeState::ApcEsc => {
                self.continue_sequence = false;
                self.receive_apc_esc(b);
                if !self.continue_sequence {
                    self.escape_state = EscapeState::None;
                }
                return;
            }
            _ => {}
        }

        match b {
            0 => {} // Null character (NUL, ^@). Do nothing.
            7 => {
                // Bell (BEL). If in an OSC sequence, BEL may terminate a
                // string; otherwise signal bell.
                if self.escape_state == EscapeState::Osc {
                    self.receive_osc(b);
                } else {
                    self.session.on_bell();
                }
            }
            8 => {
                // Backspace (BS, ^H).
                if self.left_margin == self.cursor_col {
                    // Jump to previous line if it was auto-wrapped.
                    let previous_row = self.cursor_row - 1;
                    if previous_row >= 0 && self.screen().get_line_wrap(previous_row) {
                        self.screen_mut().clear_line_wrap(previous_row);
                        self.set_cursor_row_col(previous_row, self.right_margin - 1);
                    }
                } else {
                    self.set_cursor_col(self.cursor_col - 1);
                }
            }
            9 => {
                // Horizontal tab (HT, \t) - move to next tab stop, but not
                // past edge of screen.
                self.cursor_col = self.next_tab_stop(1);
            }
            10 | 11 | 12 => {
                // Line feed (LF), vertical tab (VT), form feed (FF).
                // Ignore CR/LF inside DCS by default (including sixel) or OSC
                // if requested (like for iTerm).
                if !(self.escape_state == EscapeState::Dcs
                    || ((self.escape_state == EscapeState::Osc
                        || self.escape_state == EscapeState::OscEsc)
                        && self.ignore_crlf_for_osc))
                {
                    self.do_linefeed();
                }
            }
            13 => {
                // Carriage return (CR, \r).
                if !(self.escape_state == EscapeState::Dcs
                    || ((self.escape_state == EscapeState::Osc
                        || self.escape_state == EscapeState::OscEsc)
                        && self.ignore_crlf_for_osc))
                {
                    self.set_cursor_col(self.left_margin);
                }
            }
            14 => {
                // Shift Out (Ctrl-N, SO): invoke the G1 character set.
                self.use_line_drawing_uses_g0 = false;
            }
            15 => {
                // Shift In (Ctrl-O, SI): invoke the G0 character set.
                self.use_line_drawing_uses_g0 = true;
            }
            24 | 26 => {
                // CAN or SUB.
                if self.escape_state != EscapeState::None {
                    self.escape_state = EscapeState::None;
                    self.emit_code_point('\u{007F}');
                }
            }
            27 => {
                // ESC: starts an escape sequence unless we're parsing a
                // string.
                if self.escape_state == EscapeState::Dcs {
                    // Ignore escape when reading device control sequence,
                    // since it may be part of string terminator.
                    self.dcs_esc = true;
                    return;
                } else if self.escape_state != EscapeState::Osc {
                    self.start_escape_sequence();
                } else {
                    self.receive_osc(b);
                }
            }
            _ => {
                self.continue_sequence = false;
                match self.escape_state {
                    EscapeState::None => {
                        if b >= 32 {
                            if let Some(c) = char::from_u32(b) {
                                self.emit_code_point(c);
                            }
                        }
                    }
                    EscapeState::Esc => self.do_esc(b),
                    EscapeState::Pound => self.do_esc_pound(b),
                    EscapeState::SelectLeftParen => {
                        // Designate G0 Character Set (ISO 2022, VT100).
                        self.use_line_drawing_g0 = b == '0' as u32;
                    }
                    EscapeState::SelectRightParen => {
                        // Designate G1 Character Set (ISO 2022, VT100).
                        self.use_line_drawing_g1 = b == '0' as u32;
                    }
                    EscapeState::Csi => self.do_csi(b),
                    EscapeState::CsiUnsupportedParameterByte
                    | EscapeState::CsiUnsupportedIntermediateByte => {
                        self.do_csi_unsupported_parameter_or_intermediate_byte(b)
                    }
                    EscapeState::CsiExclamation => {
                        if b == 'p' as u32 {
                            // Soft terminal reset (DECSTR).
                            self.reset();
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    EscapeState::CsiQuestionMark => self.do_csi_question_mark(b),
                    EscapeState::CsiBiggerThan => self.do_csi_bigger_than(b),
                    EscapeState::CsiDollar => self.do_csi_dollar(b),
                    EscapeState::CsiDoubleQuote => {
                        if b == 'q' as u32 {
                            // DECSCA (select character protection attribute).
                            let arg = self.get_arg0(0);
                            if arg == 0 || arg == 2 {
                                // DECSED and DECSEL can erase characters.
                                self.effect &= !text_style::CHARACTER_ATTRIBUTE_PROTECTED;
                            } else if arg == 1 {
                                // DECSED and DECSEL cannot erase characters.
                                self.effect |= text_style::CHARACTER_ATTRIBUTE_PROTECTED;
                            } else {
                                self.unknown_sequence(b);
                            }
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    EscapeState::CsiSingleQuote => {
                        if b == '}' as u32 {
                            // Insert Ps Column(s) (DECIC), VT420 and up.
                            let columns_after_cursor = self.right_margin - self.cursor_col;
                            let columns_to_insert =
                                i32::min(self.get_arg0(1), columns_after_cursor);
                            let columns_to_move = columns_after_cursor - columns_to_insert;
                            let (cursor_col, rows) = (self.cursor_col, self.rows);
                            self.screen_mut().block_copy(
                                cursor_col as usize,
                                0,
                                columns_to_move as usize,
                                rows as usize,
                                (cursor_col + columns_to_insert) as usize,
                                0,
                            );
                            self.block_clear(
                                cursor_col as usize,
                                0,
                                columns_to_insert as usize,
                                rows as usize,
                            );
                        } else if b == '~' as u32 {
                            // Delete Ps Column(s) (DECDC), VT420 and up.
                            let columns_after_cursor = self.right_margin - self.cursor_col;
                            let columns_to_delete =
                                i32::min(self.get_arg0(1), columns_after_cursor);
                            let columns_to_move = columns_after_cursor - columns_to_delete;
                            let (cursor_col, rows) = (self.cursor_col, self.rows);
                            self.screen_mut().block_copy(
                                (cursor_col + columns_to_delete) as usize,
                                0,
                                columns_to_move as usize,
                                rows as usize,
                                cursor_col as usize,
                                0,
                            );
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    EscapeState::Osc => self.receive_osc(b),
                    EscapeState::OscEsc => self.receive_osc_esc(b),
                    EscapeState::Dcs => self.do_dcs(b),
                    EscapeState::CsiQuestionMarkArgDollar => {
                        if b == 'p' as u32 {
                            // Request DEC private mode (DECRQM).
                            let mode = self.get_arg0(0);
                            let value;
                            if mode == 47 || mode == 1047 || mode == 1049 {
                                // This state is carried by the active buffer.
                                value = if self.use_alt_buffer { 1 } else { 2 };
                            } else {
                                let internal_bit = Self::map_dec_set_bit_to_internal_bit(mode);
                                if internal_bit != -1 {
                                    value = if self.is_decset_internal_bit_set(internal_bit) {
                                        1
                                    } else {
                                        2
                                    };
                                } else {
                                    log::error!(
                                        "Got DECRQM for unrecognized private DEC mode={mode}"
                                    );
                                    value = 0;
                                }
                            }
                            self.write_string(&format!("\u{001B}[?{mode};{value}$y"));
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    EscapeState::CsiArgsSpace => {
                        let arg = self.get_arg0(0);
                        match b {
                            b if b == 'q' as u32 => {
                                // DECSCUSR: set cursor style.
                                match arg {
                                    0 | 1 | 2 => self.cursor_style = TERMINAL_CURSOR_STYLE_BLOCK,
                                    3 | 4 => self.cursor_style = TERMINAL_CURSOR_STYLE_UNDERLINE,
                                    5 | 6 => self.cursor_style = TERMINAL_CURSOR_STYLE_BAR,
                                    _ => {}
                                }
                            }
                            b if b == 't' as u32 || b == 'u' as u32 => {
                                // Set margin-bell volume - ignore.
                            }
                            _ => self.unknown_sequence(b),
                        }
                    }
                    EscapeState::CsiArgsAsterix => {
                        let attribute_change_extent = self.get_arg0(0);
                        if b == 'x' as u32 && (0..=2).contains(&attribute_change_extent) {
                            // DECSACE: select attribute change extent.
                            self.set_decset_internal_bit(
                                DECSET_BIT_RECTANGULAR_CHANGEATTRIBUTE,
                                attribute_change_extent == 2,
                            );
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    EscapeState::Apc | EscapeState::ApcEsc => unreachable!(),
                }
                if !self.continue_sequence {
                    self.escape_state = EscapeState::None;
                }
            }
        }
    }

    /// Port of `TerminalEmulator.ensureTerminalControlArgsCapacity()`.
    pub(super) fn ensure_terminal_control_args_capacity(&mut self, capacity: usize) {
        if self.terminal_control_args.capacity() < capacity {
            self.terminal_control_args
                .reserve(capacity - self.terminal_control_args.capacity());
        }
    }

    pub(super) fn next_tab_stop(&self, num_tabs: i32) -> i32 {
        let mut remaining = num_tabs;
        for i in (self.cursor_col + 1)..self.columns {
            if self.tab_stop[i as usize] {
                remaining -= 1;
                if remaining == 0 {
                    return i32::min(i, self.right_margin);
                }
            }
        }
        self.right_margin - 1
    }

    fn start_escape_sequence(&mut self) {
        self.escape_state = EscapeState::Esc;
        self.arg_index = 0;
        self.args = [-1; MAX_ESCAPE_PARAMETERS];
        self.args_sub_params_bitset = 0;
    }

    pub(super) fn do_linefeed(&mut self) {
        let below_scrolling_region = self.cursor_row >= self.bottom_margin;
        let new_cursor_row = self.cursor_row + 1;
        if below_scrolling_region {
            // Move down (but not scroll) as long as we are above the last
            // row.
            if self.cursor_row != self.rows - 1 {
                self.set_cursor_row(new_cursor_row);
            }
        } else {
            let mut new_cursor_row = new_cursor_row;
            if new_cursor_row == self.bottom_margin {
                self.scroll_down_one_line();
                new_cursor_row = self.bottom_margin - 1;
            }
            self.set_cursor_row(new_cursor_row);
        }
    }

    pub(super) fn continue_sequence(&mut self, state: EscapeState) {
        self.escape_state = state;
        self.continue_sequence = true;
    }

    fn do_esc_pound(&mut self, b: u32) {
        match b {
            b if b == '8' as u32 => {
                // DEC screen alignment test - fill screen with E's.
                let style = self.get_style();
                let (columns, rows) = (self.columns, self.rows);
                self.screen_mut()
                    .block_set(0, 0, columns as usize, rows as usize, 'E', style);
            }
            _ => self.unknown_sequence(b),
        }
    }

    /// Encountering a character in the `ESC` state.
    fn do_esc(&mut self, b: u32) {
        match b {
            b if b == '#' as u32 => self.continue_sequence(EscapeState::Pound),
            b if b == '(' as u32 => self.continue_sequence(EscapeState::SelectLeftParen),
            b if b == ')' as u32 => self.continue_sequence(EscapeState::SelectRightParen),
            b if b == '6' as u32 => {
                // Back index (DECBI). Move left, insert blank column if
                // start.
                if self.cursor_col > self.left_margin {
                    self.cursor_col -= 1;
                } else {
                    let rows = self.bottom_margin - self.top_margin;
                    let (left, top, right) = (self.left_margin, self.top_margin, self.right_margin);
                    let blank_style = text_style::encode(self.fore_color, self.back_color, 0);
                    self.screen_mut().block_copy(
                        left as usize,
                        top as usize,
                        (right - left - 1) as usize,
                        rows as usize,
                        (left + 1) as usize,
                        top as usize,
                    );
                    self.screen_mut().block_set(
                        left as usize,
                        top as usize,
                        1,
                        rows as usize,
                        ' ',
                        blank_style,
                    );
                }
            }
            b if b == '7' as u32 => {
                // DECSC save cursor.
                self.save_cursor();
            }
            b if b == '8' as u32 => {
                // DECRC restore cursor.
                self.restore_cursor();
            }
            b if b == '9' as u32 => {
                // Forward Index (DECFI). Move right, insert blank column if
                // end.
                if self.cursor_col < self.right_margin - 1 {
                    self.cursor_col += 1;
                } else {
                    let rows = self.bottom_margin - self.top_margin;
                    let (left, top, right) = (self.left_margin, self.top_margin, self.right_margin);
                    let blank_style = text_style::encode(self.fore_color, self.back_color, 0);
                    self.screen_mut().block_copy(
                        (left + 1) as usize,
                        top as usize,
                        (right - left - 1) as usize,
                        rows as usize,
                        left as usize,
                        top as usize,
                    );
                    self.screen_mut().block_set(
                        (right - 1) as usize,
                        top as usize,
                        1,
                        rows as usize,
                        ' ',
                        blank_style,
                    );
                }
            }
            b if b == 'c' as u32 => {
                // RIS - Reset to Initial State.
                self.reset();
                self.main_buffer.clear_transcript();
                self.block_clear(0, 0, self.columns as usize, self.rows as usize);
                self.set_cursor_position(0, 0);
            }
            b if b == 'D' as u32 => {
                // INDEX.
                self.do_linefeed();
            }
            b if b == 'E' as u32 => {
                // Next line (NEL).
                let col = if self.is_decset_internal_bit_set(DECSET_BIT_ORIGIN_MODE) {
                    self.left_margin
                } else {
                    0
                };
                self.set_cursor_col(col);
                self.do_linefeed();
            }
            b if b == 'F' as u32 => {
                // Cursor to lower-left corner of screen.
                self.set_cursor_row_col(0, self.bottom_margin - 1);
            }
            b if b == 'H' as u32 => {
                // Tab set.
                self.tab_stop[self.cursor_col as usize] = true;
            }
            b if b == 'M' as u32 => {
                // Reverse index (RI).
                if self.cursor_row <= self.top_margin {
                    let (left, top, right, bottom) = (
                        self.left_margin,
                        self.top_margin,
                        self.right_margin,
                        self.bottom_margin,
                    );
                    self.screen_mut().block_copy(
                        left as usize,
                        top as usize,
                        (right - left) as usize,
                        (bottom - (top + 1)) as usize,
                        left as usize,
                        (top + 1) as usize,
                    );
                    self.block_clear_width(left as usize, top as usize, (right - left) as usize);
                } else {
                    self.cursor_row -= 1;
                }
            }
            b if b == 'N' as u32 || b == '0' as u32 => {
                // SS2, SS3 - ignore.
            }
            b if b == 'P' as u32 => {
                // Device control string.
                self.clear_terminal_control_args();
                self.clear_dcs_type_variables();
                self.continue_sequence(EscapeState::Dcs);
            }
            b if b == '[' as u32 => self.continue_sequence(EscapeState::Csi),
            b if b == '=' as u32 => {
                // DECKPAM.
                self.set_decset_internal_bit(DECSET_BIT_APPLICATION_KEYPAD, true);
            }
            b if b == ']' as u32 => {
                // OSC.
                self.clear_terminal_control_args();
                self.clear_osc_type_variables();
                self.continue_sequence(EscapeState::Osc);
            }
            b if b == '>' as u32 => {
                // DECKPNM.
                self.set_decset_internal_bit(DECSET_BIT_APPLICATION_KEYPAD, false);
            }
            b if b == '_' as u32 => {
                // APC - Application Program Command.
                self.clear_terminal_control_args();
                self.continue_sequence(EscapeState::Apc);
            }
            _ => self.unknown_sequence(b),
        }
    }

    /// DECSC save cursor. See [`TerminalEmulator::restore_cursor`].
    pub(super) fn save_cursor(&mut self) {
        let state = if self.use_alt_buffer {
            &mut self.saved_state_alt
        } else {
            &mut self.saved_state_main
        };
        state.saved_cursor_row = self.cursor_row;
        state.saved_cursor_col = self.cursor_col;
        state.saved_effect = self.effect;
        state.saved_fore_color = self.fore_color;
        state.saved_back_color = self.back_color;
        state.saved_dec_flags = self.current_dec_set_flags;
        state.use_line_drawing_g0 = self.use_line_drawing_g0;
        state.use_line_drawing_g1 = self.use_line_drawing_g1;
        state.use_line_drawing_uses_g0 = self.use_line_drawing_uses_g0;
    }

    /// DECRC restore cursor. See [`TerminalEmulator::save_cursor`].
    pub(super) fn restore_cursor(&mut self) {
        let state = if self.use_alt_buffer {
            self.saved_state_alt
        } else {
            self.saved_state_main
        };
        self.set_cursor_row_col(state.saved_cursor_row, state.saved_cursor_col);
        self.effect = state.saved_effect;
        self.fore_color = state.saved_fore_color;
        self.back_color = state.saved_back_color;
        let mask = DECSET_BIT_AUTOWRAP | DECSET_BIT_ORIGIN_MODE;
        self.current_dec_set_flags =
            (self.current_dec_set_flags & !mask) | (state.saved_dec_flags & mask);
        self.use_line_drawing_g0 = state.use_line_drawing_g0;
        self.use_line_drawing_g1 = state.use_line_drawing_g1;
        self.use_line_drawing_uses_g0 = state.use_line_drawing_uses_g0;
    }

    pub(super) fn block_clear(&mut self, sx: usize, sy: usize, w: usize, h: usize) {
        let style = self.get_style();
        self.screen_mut().block_set(sx, sy, w, h, ' ', style);
    }

    /// Clears a single row segment.
    pub(super) fn block_clear_width(&mut self, sx: usize, sy: usize, w: usize) {
        self.block_clear(sx, sy, w, 1);
    }

    pub(super) fn get_style(&self) -> u64 {
        text_style::encode(self.fore_color, self.back_color, self.effect)
    }

    /// Note: the parameters of this function respect origin mode. Use
    /// [`TerminalEmulator::set_cursor_row_col`] for absolute positions.
    pub(super) fn set_cursor_position(&mut self, x: i32, y: i32) {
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
        let new_row = i32::max(
            effective_top_margin,
            i32::min(effective_top_margin + y, effective_bottom_margin - 1),
        );
        let new_col = i32::max(
            effective_left_margin,
            i32::min(effective_left_margin + x, effective_right_margin - 1),
        );
        self.set_cursor_row_col(new_row, new_col);
    }

    pub(super) fn scroll_down_one_line(&mut self) {
        self.scroll_counter += 1;
        let current_style = self.get_style();
        let (left, top, right, bottom, columns) = (
            self.left_margin,
            self.top_margin,
            self.right_margin,
            self.bottom_margin,
            self.columns,
        );
        if left != 0 || right != columns {
            // Horizontal margin: do not put anything into scroll history,
            // just move the non-margin part of the screen up.
            self.screen_mut().block_copy(
                left as usize,
                (top + 1) as usize,
                (right - left) as usize,
                (bottom - top - 1) as usize,
                left as usize,
                top as usize,
            );
            // .. and blank bottom row between margins:
            self.screen_mut().block_set(
                left as usize,
                (bottom - 1) as usize,
                (right - left) as usize,
                1,
                ' ',
                current_style,
            );
        } else {
            self.screen_mut()
                .scroll_down_one_line(top as usize, bottom as usize, current_style);
        }
    }

    /// Collects a code point in the terminal control args buffer.
    pub(super) fn collect_terminal_control_args(&mut self, b: u32) -> bool {
        if self.terminal_control_args.len() < self.terminal_control_args_max_length {
            if let Some(c) = char::from_u32(b) {
                self.terminal_control_args.push(c);
                let state = self.escape_state;
                self.continue_sequence(state);
                return true;
            }
        } else {
            log::error!(
                "Terminal control args input will overflow max args length {}",
                self.terminal_control_args_max_length
            );
        }

        self.clear_terminal_control_args();
        self.finish_sequence();
        false
    }

    /// Clears the terminal control args buffer.
    pub(super) fn clear_terminal_control_args(&mut self) {
        self.terminal_control_args_max_length = TERMINAL_CONTROL_ARGS_DEFAULT_MAX_LENGTH;
        if self.terminal_control_args.capacity() <= TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY {
            self.terminal_control_args.clear();
        } else {
            // Deallocate extra memory.
            self.terminal_control_args =
                String::with_capacity(TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY);
        }
    }

    pub(super) fn unimplemented_sequence(&mut self, b: u32) {
        log::warn!("Unimplemented sequence char U+{b:04x}");
        self.finish_sequence();
    }

    pub(super) fn unknown_sequence(&mut self, b: u32) {
        log::warn!("Unknown sequence char (numeric value={b})");
        self.finish_sequence();
    }

    pub(super) fn unknown_parameter(&mut self, parameter: i32) {
        log::warn!("Unknown parameter: {parameter}");
        self.finish_sequence();
    }

    pub(super) fn finish_sequence(&mut self) {
        self.escape_state = EscapeState::None;
    }

    /// Sends a Unicode code point to the screen.
    pub(super) fn emit_code_point(&mut self, mut code_point: char) {
        self.last_emitted_code_point = Some(code_point);

        let use_line_drawing = if self.use_line_drawing_uses_g0 {
            self.use_line_drawing_g0
        } else {
            self.use_line_drawing_g1
        };
        if use_line_drawing {
            // http://www.vt100.net/docs/vt102-ug/table5-15.html.
            code_point = match code_point {
                '_' => ' ',
                '`' => '◆',
                '0' => '█',
                'a' => '▒',
                'b' => '␉',
                'c' => '␌',
                'd' => '\r',
                'e' => '␊',
                'f' => '°',
                'g' => '±',
                'h' => '\n',
                'i' => '␋',
                'j' => '┘',
                'k' => '┐',
                'l' => '┌',
                'm' => '└',
                'n' => '┼',
                'o' => '⎺',
                'p' => '⎻',
                'q' => '─',
                'r' => '⎼',
                's' => '⎽',
                't' => '├',
                'u' => '┤',
                'v' => '┴',
                'w' => '┬',
                'x' => '│',
                'y' => '≤',
                'z' => '≥',
                '{' => 'π',
                '|' => '≠',
                '}' => '£',
                '~' => '·',
                other => other,
            };
        }

        let auto_wrap = self.is_decset_internal_bit_set(DECSET_BIT_AUTOWRAP);
        let display_width = wcwidth::width(code_point);
        let cursor_in_last_column = self.cursor_col == self.right_margin - 1;

        if auto_wrap {
            if cursor_in_last_column
                && ((self.about_to_auto_wrap && display_width == 1) || display_width == 2)
            {
                let cursor_row = self.cursor_row;
                self.screen_mut().set_line_wrap(cursor_row);
                self.cursor_col = self.left_margin;
                if cursor_row + 1 < self.bottom_margin {
                    self.cursor_row += 1;
                } else {
                    self.scroll_down_one_line();
                }
            }
        } else if cursor_in_last_column && display_width == 2 {
            // The behaviour when a wide character is output with cursor in
            // the last column when autowrap is disabled is not obvious - it's
            // ignored here.
            return;
        }

        if self.insert_mode && display_width > 0 {
            // Move character to right one space.
            let dest_col = self.cursor_col + display_width as i32;
            if dest_col < self.right_margin {
                let (cursor_col, cursor_row, right_margin) =
                    (self.cursor_col, self.cursor_row, self.right_margin);
                self.screen_mut().block_copy(
                    cursor_col as usize,
                    cursor_row as usize,
                    (right_margin - dest_col) as usize,
                    1,
                    dest_col as usize,
                    cursor_row as usize,
                );
            }
        }

        let offset_due_to_combining_char =
            if display_width == 0 && self.cursor_col > 0 && !self.about_to_auto_wrap {
                1
            } else {
                0
            };
        let column = self.cursor_col - offset_due_to_combining_char;
        let column = i32::max(column, 0);

        let style = self.get_style();
        let cursor_row = self.cursor_row;
        self.screen_mut()
            .set_char(column as usize, cursor_row, code_point, style);

        if auto_wrap && display_width > 0 {
            self.about_to_auto_wrap = self.cursor_col == self.right_margin - display_width as i32;
        }

        self.cursor_col = i32::min(
            self.cursor_col + display_width as i32,
            self.right_margin - 1,
        );
    }

    pub(super) fn set_cursor_row(&mut self, row: i32) {
        self.cursor_row = row;
        self.about_to_auto_wrap = false;
    }

    pub(super) fn set_cursor_col(&mut self, col: i32) {
        self.cursor_col = col;
        self.about_to_auto_wrap = false;
    }

    /// Sets the cursor column, but limits it to the margins if origin mode is
    /// enabled.
    pub(super) fn set_cursor_col_respecting_origin_mode(&mut self, col: i32) {
        self.set_cursor_position(col, self.cursor_row);
    }

    /// Sets the cursor position without respecting origin mode.
    pub(super) fn set_cursor_row_col(&mut self, row: i32, col: i32) {
        self.cursor_row = i32::clamp(row, 0, self.rows - 1);
        self.cursor_col = i32::clamp(col, 0, self.columns - 1);
        self.about_to_auto_wrap = false;
    }

    pub fn get_scroll_counter(&self) -> i32 {
        self.scroll_counter
    }

    pub fn clear_scroll_counter(&mut self) {
        self.scroll_counter = 0;
    }

    pub fn is_auto_scroll_disabled(&self) -> bool {
        self.auto_scroll_disabled
    }

    pub fn toggle_auto_scroll_disabled(&mut self) {
        self.auto_scroll_disabled = !self.auto_scroll_disabled;
    }

    pub fn get_top_row(&self) -> i32 {
        self.top_row
    }

    pub fn set_top_row(&mut self, top_row: i32) {
        self.top_row = top_row;
    }

    /// Resets the terminal state so the user can interact with it regardless
    /// of present state.
    pub fn reset(&mut self) {
        self.set_cursor_style();
        self.arg_index = 0;
        self.continue_sequence = false;
        self.escape_state = EscapeState::None;
        self.insert_mode = false;
        self.top_margin = 0;
        self.left_margin = 0;
        self.bottom_margin = self.rows;
        self.right_margin = self.columns;
        self.about_to_auto_wrap = false;
        self.fore_color = text_style::COLOR_INDEX_FOREGROUND;
        self.back_color = text_style::COLOR_INDEX_BACKGROUND;
        self.saved_state_main.saved_fore_color = self.fore_color;
        self.saved_state_main.saved_back_color = self.back_color;
        self.saved_state_alt.saved_fore_color = self.fore_color;
        self.saved_state_alt.saved_back_color = self.back_color;
        self.set_default_tab_stops();

        self.use_line_drawing_g0 = false;
        self.use_line_drawing_g1 = false;
        self.use_line_drawing_uses_g0 = true;

        self.saved_state_main.saved_cursor_row = 0;
        self.saved_state_main.saved_cursor_col = 0;
        self.saved_state_main.saved_effect = 0;
        self.saved_state_main.saved_dec_flags = 0;
        self.saved_state_alt.saved_cursor_row = 0;
        self.saved_state_alt.saved_cursor_col = 0;
        self.saved_state_alt.saved_effect = 0;
        self.saved_state_alt.saved_dec_flags = 0;
        self.current_dec_set_flags = 0;
        self.sync_output_deadline = None;
        // Initial wrap-around is not accurate but makes the terminal more
        // useful, especially on a small screen:
        self.set_decset_internal_bit(DECSET_BIT_AUTOWRAP, true);
        self.set_decset_internal_bit(DECSET_BIT_CURSOR_ENABLED, true);
        self.saved_dec_set_flags = self.current_dec_set_flags;
        self.saved_state_main.saved_dec_flags = self.current_dec_set_flags;
        self.saved_state_alt.saved_dec_flags = self.current_dec_set_flags;

        self.utf8_index = 0;
        self.utf8_to_follow = 0;

        self.colors.reset();
        self.session.on_colors_changed();

        self.clear_terminal_control_args();
        self.clear_osc_type_variables();
    }

    pub fn get_selected_text(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> String {
        self.screen().get_selected_text(x1, y1, x2, y2)
    }

    /// Exports a renderable snapshot of the row at the given external row,
    /// or `None` if the row is not allocated (rows outside the screen and
    /// transcript are never allocated).
    pub fn export_row(&self, external_row: i32) -> Option<ExportedRow> {
        let screen = self.screen();
        if external_row < -(screen.active_transcript_rows() as i32)
            || external_row >= screen.screen_rows() as i32
        {
            return None;
        }
        let internal_row = screen.external_to_internal_row(external_row);
        let row = screen.row_at(internal_row)?;
        Some(ExportedRow {
            line_wrap: row.line_wrap(),
            text: row.text().to_vec(),
            styles: (0..screen.columns()).map(|c| row.get_style(c)).collect(),
        })
    }

    /// Exports a renderable snapshot of the row at the given internal
    /// ring-buffer index, or `None` if the row is not allocated.
    pub fn export_row_internal(&self, internal_row: usize) -> Option<ExportedRow> {
        let screen = self.screen();
        let row = screen.row_at(internal_row)?;
        Some(ExportedRow {
            line_wrap: row.line_wrap(),
            text: row.text().to_vec(),
            styles: (0..screen.columns()).map(|c| row.get_style(c)).collect(),
        })
    }

    /// The terminal session's title (null if not set).
    pub fn get_title(&self) -> Option<String> {
        self.title.clone()
    }

    /// Changes the terminal session's title.
    pub(super) fn set_title(&mut self, new_title: Option<String>) {
        let old_title = self.title.clone();
        if old_title != new_title {
            self.session.title_changed(old_title, new_title.clone());
        }
        self.title = new_title;
    }

    /// If DECSET 2004 is set, prefix paste with `ESC [200~` and suffix with
    /// `ESC [201~`.
    pub fn paste(&mut self, text: &str) {
        // First: always remove escape key and C1 control characters [0x80,
        // 0x9F].
        let filtered: String = text
            .chars()
            .filter(|&c| !(c == '\u{001B}' || ('\u{0080}'..='\u{009F}').contains(&c)))
            .collect();
        // Second: replace all newlines (\n) or CRLF (\r\n) with carriage
        // returns (\r).
        let mut replaced = String::with_capacity(filtered.len());
        let mut chars = filtered.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    replaced.push('\r');
                }
                '\n' => replaced.push('\r'),
                _ => replaced.push(c),
            }
        }

        // Then: implement bracketed paste mode if enabled.
        let bracketed = self.is_decset_internal_bit_set(DECSET_BIT_BRACKETED_PASTE_MODE);
        if bracketed {
            self.write_string("\u{001B}[200~");
        }
        self.write_string(&replaced);
        if bracketed {
            self.write_string("\u{001B}[201~");
        }
    }

    pub(super) fn write_string(&mut self, s: &str) {
        self.session.write(s.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unassigned_characters_match_their_category() {
        for c in '\0'..=char::MAX {
            assert_eq!(
                c.general_category() == unicode_properties::GeneralCategory::Unassigned,
                is_unassigned(c),
                "U+{:04X}",
                c as u32
            );
        }
    }
}
