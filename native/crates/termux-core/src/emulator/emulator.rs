//! The terminal emulator state machine — port of `TerminalEmulator.java`.
//!
//! Renders text into a screen, containing all terminal-specific knowledge and
//! state. Emulates a subset of the X Window System xterm terminal.
//!
//! The Android-specific image rendering (Sixel bitmaps and iTerm2 inline
//! images) is ported separately; the corresponding escape sequences are
//! consumed but not rendered yet.
//!
//! The code is kept as close to the Java original as possible so behavior can
//! be compared side by side; the following style lints are therefore allowed
//! here deliberately.

#![allow(
    clippy::module_inception,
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

use crate::emulator::colors::TerminalColors;
use crate::emulator::iterm_image::ITermImage;
use crate::emulator::sixel::SIXEL_MAX_REPEAT;
use crate::emulator::{EmulatorClient, TerminalOutput};
use crate::screen::MAX_BITMAP_SIZE;
use crate::screen::{text_style, TerminalBuffer};
use crate::wcwidth;
use unicode_properties::UnicodeGeneralCategory;

pub const MOUSE_LEFT_BUTTON: i32 = 0;

/// Mouse moving while having left mouse button pressed.
pub const MOUSE_LEFT_BUTTON_MOVED: i32 = 32;
pub const MOUSE_WHEELUP_BUTTON: i32 = 64;
pub const MOUSE_WHEELDOWN_BUTTON: i32 = 65;

/// Used for invalid data.
pub const UNICODE_REPLACEMENT_CHAR: char = '\u{FFFD}';

// Escape processing states.
const ESC_NONE: u8 = 0;
const ESC: u8 = 1;
const ESC_POUND: u8 = 2;
const ESC_SELECT_LEFT_PAREN: u8 = 3;
const ESC_SELECT_RIGHT_PAREN: u8 = 4;
const ESC_CSI: u8 = 6;
const ESC_CSI_QUESTIONMARK: u8 = 7;
const ESC_CSI_DOLLAR: u8 = 8;
const ESC_PERCENT: u8 = 9;
const ESC_OSC: u8 = 10;
const ESC_OSC__ESC: u8 = 11;
const ESC_CSI_BIGGERTHAN: u8 = 12;
const ESC_DCS: u8 = 13;
const ESC_CSI_QUESTIONMARK_ARG_DOLLAR: u8 = 14;
const ESC_CSI_ARGS_SPACE: u8 = 15;
const ESC_CSI_ARGS_ASTERIX: u8 = 16;
const ESC_CSI_DOUBLE_QUOTE: u8 = 17;
const ESC_CSI_SINGLE_QUOTE: u8 = 18;
const ESC_CSI_EXCLAMATION: u8 = 19;
const ESC_APC: u8 = 20;
const ESC_APC__ESC: u8 = 21;
const ESC_CSI_UNSUPPORTED_PARAMETER_BYTE: u8 = 22;
const ESC_CSI_UNSUPPORTED_INTERMEDIATE_BYTE: u8 = 23;

/// The number of parameter arguments including colon separated sub-parameters.
const MAX_ESCAPE_PARAMETERS: usize = 32;

// DECSET bits.
const DECSET_BIT_APPLICATION_CURSOR_KEYS: i32 = 1;
const DECSET_BIT_REVERSE_VIDEO: i32 = 1 << 1;
const DECSET_BIT_ORIGIN_MODE: i32 = 1 << 2;
const DECSET_BIT_AUTOWRAP: i32 = 1 << 3;
const DECSET_BIT_CURSOR_ENABLED: i32 = 1 << 4;
const DECSET_BIT_APPLICATION_KEYPAD: i32 = 1 << 5;
const DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE: i32 = 1 << 6;
const DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT: i32 = 1 << 7;
const DECSET_BIT_SEND_FOCUS_EVENTS: i32 = 1 << 8;
const DECSET_BIT_MOUSE_PROTOCOL_SGR: i32 = 1 << 9;
const DECSET_BIT_BRACKETED_PASTE_MODE: i32 = 1 << 10;
const DECSET_BIT_LEFTRIGHT_MARGIN_MODE: i32 = 1 << 11;
const DECSET_BIT_RECTANGULAR_CHANGEATTRIBUTE: i32 = 1 << 12;

/// The number of terminal transcript rows that can be scrolled back to.
pub const TERMINAL_TRANSCRIPT_ROWS_MIN: i32 = 100;
pub const TERMINAL_TRANSCRIPT_ROWS_MAX: i32 = 50000;
pub const DEFAULT_TERMINAL_TRANSCRIPT_ROWS: i32 = 2000;

/// The supported terminal cursor styles.
pub const TERMINAL_CURSOR_STYLE_BLOCK: i32 = 0;
pub const TERMINAL_CURSOR_STYLE_UNDERLINE: i32 = 1;
pub const TERMINAL_CURSOR_STYLE_BAR: i32 = 2;
pub const DEFAULT_TERMINAL_CURSOR_STYLE: i32 = TERMINAL_CURSOR_STYLE_BLOCK;

const TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY: usize = 16;
const TERMINAL_CONTROL_ARGS_DEFAULT_MAX_LENGTH: usize = 16384;
const SIXEL_ARGS_INITIAL_CAPACITY: usize = 256;

/// A renderable snapshot of a terminal row — the data the renderer needs to
/// draw one line: the line wrap flag, the packed code points and one style
/// per column. Filled by [`TerminalEmulator::export_row`].
#[derive(Debug, Clone)]
pub struct ExportedRow {
    pub line_wrap: bool,
    /// The packed row text: one entry per used character slot. Wide
    /// characters occupy one entry spanning two columns, and combining
    /// characters follow their base character.
    pub text: Vec<char>,
    /// One style per column, always `columns` entries.
    pub styles: Vec<u64>,
}

/// Saved cursor and character state for DECSC/DECRC — port of
/// `TerminalEmulator.SavedScreenState`.
#[derive(Debug, Clone, Copy)]
struct SavedScreenState {
    saved_cursor_row: i32,
    saved_cursor_col: i32,
    saved_effect: i32,
    saved_fore_color: i32,
    saved_back_color: i32,
    saved_dec_flags: i32,
    use_line_drawing_g0: bool,
    use_line_drawing_g1: bool,
    use_line_drawing_uses_g0: bool,
}

impl Default for SavedScreenState {
    fn default() -> Self {
        Self {
            saved_cursor_row: 0,
            saved_cursor_col: 0,
            saved_effect: 0,
            saved_fore_color: 0,
            saved_back_color: 0,
            saved_dec_flags: 0,
            use_line_drawing_g0: false,
            use_line_drawing_g1: false,
            use_line_drawing_uses_g0: true,
        }
    }
}

pub struct TerminalEmulator {
    session: Box<dyn TerminalOutput>,
    client: Box<dyn EmulatorClient>,

    title: Option<String>,
    title_stack: VecDeque<String>,

    /// The cursor position. Between (0,0) and (rows-1, columns-1).
    cursor_row: i32,
    cursor_col: i32,

    /// The number of character rows and columns in the terminal screen.
    rows: i32,
    columns: i32,

    /// Size of a terminal cell in pixels.
    cell_width_pixels: i32,
    cell_height_pixels: i32,

    /// The terminal cursor style, one of `TERMINAL_CURSOR_STYLE_*`.
    cursor_style: i32,

    /// The normal screen buffer.
    main_buffer: TerminalBuffer,
    /// The alternate screen buffer, exactly as large as the display.
    alt_buffer: TerminalBuffer,
    /// Whether the alternate buffer is currently active.
    use_alt_buffer: bool,

    /// The current argument of the current escape sequence.
    arg_index: usize,
    /// The arguments of the current escape sequence.
    args: [i32; MAX_ESCAPE_PARAMETERS],
    /// Bit N is set if `args[N]` is a sub parameter (after a colon).
    args_sub_params_bitset: i32,

    /// The terminal control arguments string buffer (OSC, DCS, APC).
    terminal_control_args: String,
    terminal_control_args_max_length: usize,

    /// The integer OSC `type` received as `ESC ] type ;`, or -1 if unknown.
    osc_type: i32,

    /// Whether an `ESC` has been received inside the current DCS command.
    dcs_esc: bool,

    /// Whether processing a sixel `DCS q s..s ST` or
    /// `DCS P1; P2; P3; q s..s ST` command.
    dcs_sixel: bool,
    /// Whether to check if a sixel command is being received when processing
    /// a DCS command.
    dcs_check_if_sixel: bool,
    /// The command part number in case a long sixel command was broken into
    /// parts for processing.
    sixel_command_part_num: i32,
    /// The capacity to set for [`Self::terminal_control_args`] used to store
    /// sixel commands before processing.
    sixel_args_capacity: Option<usize>,
    /// The iTerm image if a multipart iTerm image command is being processed.
    iterm_image: Option<ITermImage>,
    /// Whether to ignore CR/LF received inside an OSC command, like for iTerm
    /// images.
    ignore_crlf_for_osc: bool,

    /// True if the current escape sequence should continue, false if it
    /// should be terminated. Used when parsing a single character.
    continue_sequence: bool,
    /// The current state of the escape sequence state machine.
    escape_state: u8,

    saved_state_main: SavedScreenState,
    saved_state_alt: SavedScreenState,

    /// ISO 2022 character set selection.
    use_line_drawing_g0: bool,
    use_line_drawing_g1: bool,
    use_line_drawing_uses_g0: bool,

    current_dec_set_flags: i32,
    saved_dec_set_flags: i32,

    /// If insert mode (as opposed to replace mode) is active.
    insert_mode: bool,

    /// An array of tab stops. `tab_stop[i]` is true if there is a tab stop
    /// set for column i.
    tab_stop: Vec<bool>,

    /// Margins. Bottom margin is the first row after the scrolling region.
    top_margin: i32,
    bottom_margin: i32,
    left_margin: i32,
    right_margin: i32,

    /// If the next character to be emitted will be automatically wrapped to
    /// the next line.
    about_to_auto_wrap: bool,

    cursor_blinking_enabled: bool,
    cursor_blink_state: bool,

    /// Current foreground, background and underline colors. Can either be a
    /// color index in [0,259] or a truecolor (24-bit) value.
    fore_color: i32,
    back_color: i32,
    underline_color: i32,

    /// Current text style effect.
    effect: i32,

    /// The number of scrolled lines since the last call to
    /// [`TerminalEmulator::clear_scroll_counter`].
    scroll_counter: i32,

    /// The cached value for the top row shown in the view.
    top_row: i32,

    /// If automatic scrolling of the terminal is disabled.
    auto_scroll_disabled: bool,

    utf8_to_follow: u8,
    utf8_index: usize,
    utf8_input_buffer: [u8; 4],
    last_emitted_code_point: Option<char>,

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
            escape_state: ESC_NONE,
            saved_state_main: SavedScreenState::default(),
            saved_state_alt: SavedScreenState::default(),
            use_line_drawing_g0: false,
            use_line_drawing_g1: false,
            use_line_drawing_uses_g0: true,
            current_dec_set_flags: 0,
            saved_dec_set_flags: 0,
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

    fn screen(&self) -> &TerminalBuffer {
        if self.use_alt_buffer {
            &self.alt_buffer
        } else {
            &self.main_buffer
        }
    }

    fn screen_mut(&mut self) -> &mut TerminalBuffer {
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

    fn is_decset_internal_bit_set(&self, bit: i32) -> bool {
        self.current_dec_set_flags & bit != 0
    }

    fn set_decset_internal_bit(&mut self, internal_bit: i32, set: bool) {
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

    fn map_dec_set_bit_to_internal_bit(decset_bit: i32) -> i32 {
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
            _ => -1,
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

    fn resize_screen(&mut self) {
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

    fn set_default_tab_stops(&mut self) {
        self.tab_stop = (0..self.columns).map(|i| (i & 7) == 0 && i != 0).collect();
    }

    /// Accepts bytes (typically from the pseudo-teletype) and processes them.
    pub fn append(&mut self, buffer: &[u8]) {
        for &byte in buffer {
            self.process_byte(byte);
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
                            Some(c)
                                if c.general_category()
                                    == unicode_properties::GeneralCategory::Unassigned =>
                            {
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
        self.screen_mut().do_terminal_bitmaps_gc(300000);

        // The Application Program-Control (APC) string might be arbitrary
        // non-printable characters, so handle that early.
        match self.escape_state {
            ESC_APC => {
                self.continue_sequence = false;
                self.receive_apc(b);
                if !self.continue_sequence {
                    self.escape_state = ESC_NONE;
                }
                return;
            }
            ESC_APC__ESC => {
                self.continue_sequence = false;
                self.receive_apc_esc(b);
                if !self.continue_sequence {
                    self.escape_state = ESC_NONE;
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
                if self.escape_state == ESC_OSC {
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
                if !(self.escape_state == ESC_DCS
                    || ((self.escape_state == ESC_OSC || self.escape_state == ESC_OSC__ESC)
                        && self.ignore_crlf_for_osc))
                {
                    self.do_linefeed();
                }
            }
            13 => {
                // Carriage return (CR, \r).
                if !(self.escape_state == ESC_DCS
                    || ((self.escape_state == ESC_OSC || self.escape_state == ESC_OSC__ESC)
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
                if self.escape_state != ESC_NONE {
                    self.escape_state = ESC_NONE;
                    self.emit_code_point('\u{007F}');
                }
            }
            27 => {
                // ESC: starts an escape sequence unless we're parsing a
                // string.
                if self.escape_state == ESC_DCS {
                    // Ignore escape when reading device control sequence,
                    // since it may be part of string terminator.
                    self.dcs_esc = true;
                    return;
                } else if self.escape_state != ESC_OSC {
                    self.start_escape_sequence();
                } else {
                    self.receive_osc(b);
                }
            }
            _ => {
                self.continue_sequence = false;
                match self.escape_state {
                    ESC_NONE => {
                        if b >= 32 {
                            if let Some(c) = char::from_u32(b) {
                                self.emit_code_point(c);
                            }
                        }
                    }
                    ESC => self.do_esc(b),
                    ESC_POUND => self.do_esc_pound(b),
                    ESC_SELECT_LEFT_PAREN => {
                        // Designate G0 Character Set (ISO 2022, VT100).
                        self.use_line_drawing_g0 = b == '0' as u32;
                    }
                    ESC_SELECT_RIGHT_PAREN => {
                        // Designate G1 Character Set (ISO 2022, VT100).
                        self.use_line_drawing_g1 = b == '0' as u32;
                    }
                    ESC_CSI => self.do_csi(b),
                    ESC_CSI_UNSUPPORTED_PARAMETER_BYTE | ESC_CSI_UNSUPPORTED_INTERMEDIATE_BYTE => {
                        self.do_csi_unsupported_parameter_or_intermediate_byte(b)
                    }
                    ESC_CSI_EXCLAMATION => {
                        if b == 'p' as u32 {
                            // Soft terminal reset (DECSTR).
                            self.reset();
                        } else {
                            self.unknown_sequence(b);
                        }
                    }
                    ESC_CSI_QUESTIONMARK => self.do_csi_question_mark(b),
                    ESC_CSI_BIGGERTHAN => self.do_csi_bigger_than(b),
                    ESC_CSI_DOLLAR => self.do_csi_dollar(b),
                    ESC_CSI_DOUBLE_QUOTE => {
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
                    ESC_CSI_SINGLE_QUOTE => {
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
                    ESC_PERCENT => {}
                    ESC_OSC => self.receive_osc(b),
                    ESC_OSC__ESC => self.receive_osc_esc(b),
                    ESC_DCS => self.do_dcs(b),
                    ESC_CSI_QUESTIONMARK_ARG_DOLLAR => {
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
                    ESC_CSI_ARGS_SPACE => {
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
                    ESC_CSI_ARGS_ASTERIX => {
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
                    _ => self.unknown_sequence(b),
                }
                if !self.continue_sequence {
                    self.escape_state = ESC_NONE;
                }
            }
        }
    }

    /// Processes a byte received while in the DCS state.
    fn do_dcs(&mut self, b: u32) {
        // End of DCS if string terminator ST `ESC \` received.
        //
        // If sixel continuation after sixel start and a Color Introducer `#`,
        // Graphics Repeat Introducer `!` or Raster Attributes `"` command is
        // received, then process any previous commands: the current byte is
        // re-collected below as the start of the next command.
        //
        // We wait till at least `terminal_control_args_max_length / 2`
        // commands string has been received. The divide by 2 is done since if
        // near the max length, a new command starts and it does not end
        // before the max length, then terminal control args overflow error
        // would occur.
        //
        // If the first command has been fully received, then we run it
        // immediately in case it is the Raster Attributes command containing
        // the "rough" horizontal and vertical size of image, which is used to
        // set the capacity of the `terminal_control_args` buffer and also
        // resize the bitmap, so that memory allocations are avoided if
        // possible.
        let args_length = self.terminal_control_args.chars().count();
        let sixel_part = self.dcs_sixel
            && (b == '#' as u32 || b == '!' as u32 || b == '"' as u32)
            && (args_length >= self.terminal_control_args_max_length / 2
                || (args_length > 1 && self.sixel_command_part_num == 1));

        if (self.dcs_esc && b == '\\' as u32) || sixel_part {
            let dcs = self.terminal_control_args.clone();

            // Request Selection or Setting (DECRQSS) `DCS $ q P t ST`.
            if dcs.starts_with("$q") {
                if dcs == "$q\"p" {
                    // DECSCL, conformance level.
                    let csi_string = "64;1\"p";
                    self.write_string(&format!("\u{001B}P1$r{csi_string}\u{001B}\\"));
                } else {
                    log::warn!("Unrecognized DECRQSS string: '{dcs}'");
                }
            } else if dcs.starts_with("+q") {
                // Request Termcap/Terminfo String.
                for part in dcs[2..].split(';') {
                    if part.len() % 2 == 0 {
                        let mut trans = String::new();
                        let mut valid = true;
                        for i in (0..part.len()).step_by(2) {
                            match u8::from_str_radix(&part[i..i + 2], 16) {
                                Ok(value) => trans.push(value as char),
                                Err(_) => {
                                    valid = false;
                                    break;
                                }
                            }
                        }
                        if !valid {
                            log::error!("Invalid device termcap/terminfo encoded name \"{part}\"");
                            continue;
                        }

                        let response_value = match trans.as_str() {
                            "Co" | "colors" => Some("256".to_string()),
                            "TN" | "name" => Some("xterm".to_string()),
                            _ => crate::emulator::key_handler::get_code_from_termcap(
                                &trans,
                                self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_CURSOR_KEYS),
                                self.is_decset_internal_bit_set(DECSET_BIT_APPLICATION_KEYPAD),
                            ),
                        };

                        match response_value {
                            None => {
                                match trans.as_str() {
                                    "%1" | "&8" => {} // Help/Undo keys - ignore.
                                    _ => log::warn!("Unhandled termcap/terminfo name: '{trans}'"),
                                }
                                // Respond with invalid request.
                                self.write_string(&format!("\u{001B}P0+r{part}\u{001B}\\"));
                            }
                            Some(value) => {
                                let mut hex_encoded = String::new();
                                for c in value.chars() {
                                    hex_encoded.push_str(&format!("{:02X}", c as u32));
                                }
                                self.write_string(&format!(
                                    "\u{001B}P1+r{part}={hex_encoded}\u{001B}\\"
                                ));
                            }
                        }
                    } else {
                        log::error!("Invalid device termcap/terminfo name of odd length: {part}");
                    }
                }
            } else if self.dcs_sixel {
                // Sixel Device Control String
                // `DCS q s..s ST` or `DCS P1; P2; P3; q s..s ST`.
                self.sixel_command_part_num += 1;

                let is_valid_dcs = self.process_sixel_dcs(&dcs);

                if !is_valid_dcs {
                    self.clear_terminal_control_args();
                    self.clear_dcs_type_variables();
                    self.finish_sequence();
                    return;
                }

                if self.dcs_esc && b == '\\' as u32 {
                    let (cursor_col, cursor_row, cell_width, cell_height) = (
                        self.cursor_col,
                        self.cursor_row,
                        self.cell_width_pixels,
                        self.cell_height_pixels,
                    );
                    let mut n = self.screen_mut().sixel_end(
                        cursor_col,
                        cursor_row,
                        cell_width,
                        cell_height,
                    );
                    while n > 0 {
                        self.do_linefeed();
                        n -= 1;
                    }
                } else {
                    self.dcs_esc = false;

                    // Clear DCS args buffer to receive further new input in
                    // an empty buffer.
                    self.clear_terminal_control_args();

                    // Increase capacity to the expected capacity if a Raster
                    // Attributes command was sent with the image width and
                    // height, or to the default initial capacity.
                    if let Some(capacity) = self.sixel_args_capacity {
                        self.ensure_terminal_control_args_capacity(capacity);
                    }

                    // If `b` is a Color Introducer `#`, Graphics Repeat
                    // Introducer `!` or Raster Attributes `"` command, then
                    // add it to the buffer and wait for more input as further
                    // arguments need to be received for its command before it
                    // can be processed.
                    if !self.collect_terminal_control_args(b) {
                        return;
                    }
                    return;
                }
            } else {
                log::warn!("Unrecognized device control string: {dcs}");
            }

            // Clear DCS args buffer and variables and finish sequence.
            self.clear_terminal_control_args();
            self.clear_dcs_type_variables();
            self.finish_sequence();
        } else {
            self.dcs_esc = false;
            if !self.collect_terminal_control_args(b) {
                return;
            }

            if self.dcs_check_if_sixel && !self.dcs_sixel {
                // Check if `DCS q` or `DCS P1; P2; P3; q` received from Sixel
                // Device Control String. If received, wait for more input
                // after `q`.
                if b == 'q' as u32 {
                    self.start_if_sixel_dcs();
                } else if b == ';' as u32 || (b'0' as u32..=b'9' as u32).contains(&b) {
                    // Ignore.
                } else {
                    self.dcs_check_if_sixel = false;
                }
            }
        }
    }

    /// Clears the DCS type variables — port of
    /// `TerminalEmulator.clearDcsTypeVariables()`.
    fn clear_dcs_type_variables(&mut self) {
        self.dcs_esc = false;
        self.dcs_sixel = false;
        self.dcs_check_if_sixel = true;
        self.sixel_command_part_num = 0;
        self.sixel_args_capacity = None;
        self.screen_mut().sixel_clear();
    }

    /// Starts a sixel DCS if the collected args match `q` or
    /// `P1; P2; P3; q` — port of `TerminalEmulator.startIfSixelDcs()`.
    fn start_if_sixel_dcs(&mut self) {
        if self.get_sixel_dcs_setup_args(0).is_some() {
            self.dcs_sixel = true;
            self.dcs_check_if_sixel = false;
            self.sixel_command_part_num = 1;

            // Do not actually increase capacity yet, as it will be increased
            // after the first command has been received, which is checked to
            // see if it is a Raster Attributes command with the image width
            // and height to calculate the expected capacity.
            self.sixel_args_capacity = Some(SIXEL_ARGS_INITIAL_CAPACITY);

            // The `P1; P2; P3;` arguments are ignored as they are not
            // supported currently (if ever).
            self.screen_mut().sixel_start(100, 100);
            self.clear_terminal_control_args();
        }
    }

    /// Port of `TerminalEmulator.getSixelDcsSetupArgs()`.
    fn get_sixel_dcs_setup_args(&mut self, index: usize) -> Option<[i32; 3]> {
        let mut args = [0i32; 3];

        let chars: Vec<char> = self.terminal_control_args.chars().collect();
        if index < chars.len() && chars[index] == 'q' {
            return Some(args);
        }

        let mut arg = 0usize;
        let mut inc_arg = false;
        let mut i = index;
        while i < chars.len() {
            let ch = chars[i];
            if ch.is_ascii_digit() {
                if inc_arg {
                    arg += 1;
                    inc_arg = false;
                }
                args[arg] = args[arg]
                    .wrapping_mul(10)
                    .wrapping_add(ch as i32 - '0' as i32);
                if args[arg] < 0 {
                    // Overflow.
                    break;
                }
                i += 1;
            } else if ch == ';' {
                i += 1;

                if arg == 2 {
                    if i < chars.len() {
                        if chars[i] == 'q' {
                            return Some(args);
                        } else {
                            // Must be some other command, so no need to check
                            // again.
                            self.dcs_check_if_sixel = false;
                        }
                    }
                    break;
                }

                inc_arg = true;
            } else if ch == 'q' {
                // If optional parameters `P1`, `P2` or `P3` are not all
                // passed, or a parameter did not end with a `;`, but is
                // followed by `q`.
                return Some(args);
            } else {
                break;
            }
        }

        None
    }

    /// Port of `TerminalEmulator.processSixelDcs()`.
    fn process_sixel_dcs(&mut self, dcs: &str) -> bool {
        let chars: Vec<char> = dcs.chars().collect();
        let mut index = 0;

        let mut repeat = 1;
        let mut is_valid_dcs = true;

        while index < chars.len() {
            let ch = chars[index];

            if ('?'..='~').contains(&ch) || ch == '$' || ch == '-' {
                // Sixel data characters are in the range of `?` (0x3F) to
                // `~` (0x7E). Graphics Carriage Return `$`. Graphics New
                // Line `-`.
                self.screen_mut().sixel_read_data(ch as u32, repeat);
                index += 1;
                repeat = 1;
            } else if ch == '#' {
                // Color Introducer `#`.
                index += 1; // Consume '#'.

                let mut color: i32 = 0;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        color = color.wrapping_mul(10).wrapping_add(c as i32 - '0' as i32);
                        if color < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel color command Pc value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        index += 1;
                    } else {
                        break;
                    }
                }

                if color > 255 {
                    log::error!(
                        "The sixel color command Pc value {color} is not between 0-255 at index {index} of sixel input"
                    );
                    is_valid_dcs = false;
                    break;
                }

                if !is_valid_dcs {
                    break;
                }

                // Basic Colors `# Pc`.
                if index == chars.len() || chars[index] != ';' {
                    self.screen_mut().sixel_set_color(color);
                } else {
                    // HLS or RGB Colors `# Pc; Pu; Px; Py; Pz`.
                    index += 1; // Consume ';'.

                    let mut args = [0i32; 4];
                    let mut arg = 0usize;
                    let mut inc_arg = false;
                    while index < chars.len() {
                        let c = chars[index];
                        if c.is_ascii_digit() {
                            if inc_arg {
                                arg += 1;
                                inc_arg = false;
                            }
                            args[arg] = args[arg]
                                .wrapping_mul(10)
                                .wrapping_add(c as i32 - '0' as i32);
                            if args[arg] < 0 {
                                // Overflow.
                                log::error!(
                                    "The sixel non-basic color command value overflow at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        } else if c == ';' {
                            if arg == 3 {
                                // Pz must not end with a ';'.
                                log::error!(
                                    "The sixel non-basic color command Pz value {} must not end with a semicolon ';' at index {index} of sixel input",
                                    args[3]
                                );
                                is_valid_dcs = false;
                                break;
                            }
                            inc_arg = true;
                        } else {
                            break;
                        }
                        index += 1;
                    }

                    if !is_valid_dcs {
                        break;
                    }

                    for (i, &value) in args.iter().enumerate() {
                        if i == 0 {
                            // Pu must equal 1 or 2.
                            if value != 1 && value != 2 {
                                log::error!(
                                    "The sixel non-basic color command Pu value {value} is not 1 or 2 at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        } else {
                            let mut limit = 100;
                            if args[0] == 1 && i == 1 {
                                limit = 360;
                            }
                            if value < 0 || value > limit {
                                log::error!(
                                    "The sixel non-basic color command value {value} is not between 0-{limit} at index {index} of sixel input"
                                );
                                is_valid_dcs = false;
                                break;
                            }
                        }
                    }

                    if is_valid_dcs && arg == 3 {
                        // If the complete spec is received and is valid.
                        if args[0] == 2 {
                            // Only RGB is supported.
                            self.screen_mut()
                                .sixel_set_rgb_color(color, args[1], args[2], args[3]);
                        } else if args[0] == 1 {
                            // HLS is not supported.
                            log::error!(
                                "The sixel non-basic color command Pu value {} is not supported at index {index} of sixel input",
                                args[0]
                            );
                            self.screen_mut().sixel_ignore();
                            break;
                        }
                    } else {
                        if is_valid_dcs {
                            log::error!(
                                "The sixel non-basic color command expected 4 arguments at index {index} of sixel input"
                            );
                        }
                        is_valid_dcs = false;
                        break;
                    }
                }
            } else if ch == '!' {
                // Graphics Repeat Introducer `! Pn character`.
                index += 1; // Consume '!'.

                repeat = 0;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        repeat = repeat.wrapping_mul(10).wrapping_add(c as i32 - '0' as i32);
                        if repeat < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel repeat command Pn value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        index += 1;
                    } else {
                        break;
                    }
                }

                if repeat > SIXEL_MAX_REPEAT {
                    log::error!(
                        "The sixel repeat command Pn value {repeat} is greater than max repeat value {SIXEL_MAX_REPEAT} at index {index} of sixel input"
                    );
                    self.screen_mut().sixel_ignore();
                    break;
                }

                if !is_valid_dcs {
                    break;
                }
            } else if ch == '"' {
                // Raster Attributes `" Pan; Pad; Ph; Pv`.
                index += 1; // Consume '"'.

                let mut args = [0i32; 4];
                let mut arg = 0usize;
                let mut inc_arg = false;
                while index < chars.len() {
                    let c = chars[index];
                    if c.is_ascii_digit() {
                        if inc_arg {
                            arg += 1;
                            inc_arg = false;
                        }
                        args[arg] = args[arg]
                            .wrapping_mul(10)
                            .wrapping_add(c as i32 - '0' as i32);
                        if args[arg] < 0 {
                            // Overflow.
                            log::error!(
                                "The sixel raster command value overflow at index {index} of sixel input"
                            );
                            is_valid_dcs = false;
                            break;
                        }
                    } else if c == ';' {
                        if arg == 3 {
                            // Pv must not end with a ';'.
                            log::error!(
                                "The sixel raster command Pv value {} must not end with a semicolon ';' at index {index} of sixel input",
                                args[3]
                            );
                            is_valid_dcs = false;
                            break;
                        }
                        inc_arg = true;
                    } else {
                        break;
                    }
                    index += 1;
                }

                if is_valid_dcs && arg == 3 {
                    // If the complete spec is received and is valid.
                    //
                    // Raster pixel aspect ratio is not supported currently.
                    // The raster "rough" horizontal and vertical size of the
                    // image may be sent at the start of the sixel data string,
                    // like done by `img2sixel`, so resize the sixel bitmap at
                    // start instead of having to keep resizing as more sixel
                    // data is received.
                    let sixel_width = args[2]; // `Ph`.
                    let sixel_height = args[3]; // `Pv`.
                    if sixel_width > 0 && sixel_height > 0 {
                        // 2% extra for sixel commands/parameters in addition
                        // to image data.
                        let sixel_args_expected_length =
                            (sixel_width as f64 * sixel_height as f64 * 1.02) as i64;
                        // If sixel commands are too long, they are divided
                        // into parts, and if a new command starts near
                        // `max_length / 2`, it could contain image data for
                        // 1 pixel line of image width, so add that.
                        let sixel_args_parts_expected_length =
                            (((self.terminal_control_args_max_length / 2) as f64
                                + sixel_width as f64)
                                * 1.02) as i64;
                        let sixel_args_expected_capacity =
                            i64::min(sixel_args_parts_expected_length, sixel_args_expected_length);
                        if sixel_args_expected_capacity > SIXEL_ARGS_INITIAL_CAPACITY as i64 {
                            self.sixel_args_capacity = Some(sixel_args_expected_capacity as usize);
                        }

                        self.screen_mut().sixel_resize(sixel_width, sixel_height);
                    }
                } else {
                    if is_valid_dcs {
                        log::error!(
                            "The sixel raster command expected 4 arguments at index {index} of sixel input"
                        );
                    }
                    is_valid_dcs = false;
                    break;
                }
            } else if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\u{000C}' || ch == '\r' {
                index += 1;
            } else {
                // Invalid character.
                log::error!("Invalid character '{ch}' at index {index} of sixel input");
                is_valid_dcs = false;
                break;
            }
        }

        is_valid_dcs
    }

    /// Port of `TerminalEmulator.ensureTerminalControlArgsCapacity()`.
    fn ensure_terminal_control_args_capacity(&mut self, capacity: usize) {
        if self.terminal_control_args.capacity() < capacity {
            self.terminal_control_args
                .reserve(capacity - self.terminal_control_args.capacity());
        }
    }

    fn next_tab_stop(&self, num_tabs: i32) -> i32 {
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

    fn do_csi_unsupported_parameter_or_intermediate_byte(&mut self, b: u32) {
        if self.escape_state == ESC_CSI_UNSUPPORTED_PARAMETER_BYTE && (0x30..=0x3F).contains(&b) {
            self.continue_sequence(ESC_CSI_UNSUPPORTED_PARAMETER_BYTE);
        } else if (0x20..=0x2F).contains(&b) {
            self.continue_sequence(ESC_CSI_UNSUPPORTED_INTERMEDIATE_BYTE);
        } else if (0x40..=0x7E).contains(&b) {
            self.finish_sequence();
        } else {
            self.unknown_sequence(b);
        }
    }

    /// Processes a byte while in the `ESC_CSI_QUESTIONMARK` escape state.
    fn do_csi_question_mark(&mut self, b: u32) {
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
                self.continue_sequence(ESC_CSI_QUESTIONMARK_ARG_DOLLAR);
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

    fn do_csi_bigger_than(&mut self, b: u32) {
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

    fn do_csi_dollar(&mut self, b: u32) {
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

    fn start_escape_sequence(&mut self) {
        self.escape_state = ESC;
        self.arg_index = 0;
        self.args = [-1; MAX_ESCAPE_PARAMETERS];
        self.args_sub_params_bitset = 0;
    }

    fn do_linefeed(&mut self) {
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

    fn continue_sequence(&mut self, state: u8) {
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
            b if b == '#' as u32 => self.continue_sequence(ESC_POUND),
            b if b == '(' as u32 => self.continue_sequence(ESC_SELECT_LEFT_PAREN),
            b if b == ')' as u32 => self.continue_sequence(ESC_SELECT_RIGHT_PAREN),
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
                self.continue_sequence(ESC_DCS);
            }
            b if b == '[' as u32 => self.continue_sequence(ESC_CSI),
            b if b == '=' as u32 => {
                // DECKPAM.
                self.set_decset_internal_bit(DECSET_BIT_APPLICATION_KEYPAD, true);
            }
            b if b == ']' as u32 => {
                // OSC.
                self.clear_terminal_control_args();
                self.clear_osc_type_variables();
                self.continue_sequence(ESC_OSC);
            }
            b if b == '>' as u32 => {
                // DECKPNM.
                self.set_decset_internal_bit(DECSET_BIT_APPLICATION_KEYPAD, false);
            }
            b if b == '_' as u32 => {
                // APC - Application Program Command.
                self.clear_terminal_control_args();
                self.continue_sequence(ESC_APC);
            }
            _ => self.unknown_sequence(b),
        }
    }

    /// DECSC save cursor. See [`TerminalEmulator::restore_cursor`].
    fn save_cursor(&mut self) {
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
    fn restore_cursor(&mut self) {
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

    /// Following a CSI - Control Sequence Introducer, `ESC [`.
    fn do_csi(&mut self, b: u32) {
        match b {
            b if b == '!' as u32 => self.continue_sequence(ESC_CSI_EXCLAMATION),
            b if b == '"' as u32 => self.continue_sequence(ESC_CSI_DOUBLE_QUOTE),
            b if b == '\'' as u32 => self.continue_sequence(ESC_CSI_SINGLE_QUOTE),
            b if b == '$' as u32 => self.continue_sequence(ESC_CSI_DOLLAR),
            b if b == '*' as u32 => self.continue_sequence(ESC_CSI_ARGS_ASTERIX),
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
            b if b == '?' as u32 => self.continue_sequence(ESC_CSI_QUESTIONMARK),
            b if b == '>' as u32 => self.continue_sequence(ESC_CSI_BIGGERTHAN),
            b if b == '<' as u32 || b == '=' as u32 => {
                self.continue_sequence(ESC_CSI_UNSUPPORTED_PARAMETER_BYTE);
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
            b if b == ' ' as u32 => self.continue_sequence(ESC_CSI_ARGS_SPACE),
            _ => self.parse_arg(b),
        }
    }

    /// Select Graphic Rendition (SGR).
    fn select_graphic_rendition(&mut self) {
        let arg_index = usize::min(self.arg_index, self.args.len() - 1);
        let mut i = 0usize;
        while i <= arg_index {
            // Skip leading sub parameters.
            if self.args_sub_params_bitset & (1 << i) != 0 {
                i += 1;
                continue;
            }

            let mut code = self.get_arg(i, 0, false);
            if code < 0 {
                if self.arg_index > 0 {
                    i += 1;
                    continue;
                } else {
                    code = 0;
                }
            }
            if code == 0 {
                // Reset.
                self.fore_color = text_style::COLOR_INDEX_FOREGROUND;
                self.back_color = text_style::COLOR_INDEX_BACKGROUND;
                self.effect = 0;
            } else if code == 1 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_BOLD;
            } else if code == 2 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_DIM;
            } else if code == 3 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_ITALIC;
            } else if code == 4 {
                if i + 1 <= arg_index && self.args_sub_params_bitset & (1 << (i + 1)) != 0 {
                    // Sub parameter (kitty underlines).
                    i += 1;
                    if self.args[i] == 0 {
                        self.effect &= !text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                    } else {
                        self.effect |= text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                    }
                } else {
                    self.effect |= text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
                }
            } else if code == 5 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_BLINK;
            } else if code == 7 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_INVERSE;
            } else if code == 8 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_INVISIBLE;
            } else if code == 9 {
                self.effect |= text_style::CHARACTER_ATTRIBUTE_STRIKETHROUGH;
            } else if code == 10 || code == 11 {
                // Exit/enter alt charset (TERM=linux) - ignore.
            } else if code == 22 {
                // Normal color or intensity, neither bright, bold nor faint.
                self.effect &=
                    !(text_style::CHARACTER_ATTRIBUTE_BOLD | text_style::CHARACTER_ATTRIBUTE_DIM);
            } else if code == 23 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_ITALIC;
            } else if code == 24 {
                // Underline: none.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
            } else if code == 25 {
                // Blink: none.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_BLINK;
            } else if code == 27 {
                // Image: positive.
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_INVERSE;
            } else if code == 28 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_INVISIBLE;
            } else if code == 29 {
                self.effect &= !text_style::CHARACTER_ATTRIBUTE_STRIKETHROUGH;
            } else if (30..=37).contains(&code) {
                self.fore_color = code - 30;
            } else if code == 38 || code == 48 || code == 58 {
                // Extended set foreground(38)/background(48)/underline(58)
                // color.
                if i + 2 > arg_index {
                    i += 1;
                    continue;
                }
                let first_arg = self.args[i + 1];
                if first_arg == 2 {
                    if i + 4 > arg_index {
                        log::warn!("Too few CSI{code};2 RGB arguments");
                    } else {
                        let red = self.get_arg(i + 2, 0, false);
                        let green = self.get_arg(i + 3, 0, false);
                        let blue = self.get_arg(i + 4, 0, false);

                        if !(0..=255).contains(&red)
                            || !(0..=255).contains(&green)
                            || !(0..=255).contains(&blue)
                        {
                            log::warn!("Invalid RGB: {red},{green},{blue}");
                        } else {
                            let argb_color =
                                (0xff_00_00_00u32 as i32) | (red << 16) | (green << 8) | blue;
                            match code {
                                38 => self.fore_color = argb_color,
                                48 => self.back_color = argb_color,
                                _ => self.underline_color = argb_color,
                            }
                        }
                        i += 4; // "2;P_r;P_g;P_r"
                    }
                } else if first_arg == 5 {
                    let color = self.get_arg(i + 2, 0, false);
                    i += 2; // "5;P_s"
                    if color >= 0 && color < text_style::NUM_INDEXED_COLORS {
                        match code {
                            38 => self.fore_color = color,
                            48 => self.back_color = color,
                            _ => self.underline_color = color,
                        }
                    }
                } else {
                    log::warn!("Invalid ISO-8613-3 SGR first argument: {first_arg}");
                }
            } else if code == 39 {
                // Set default foreground color.
                self.fore_color = text_style::COLOR_INDEX_FOREGROUND;
            } else if (40..=47).contains(&code) {
                // Set background color.
                self.back_color = code - 40;
            } else if code == 49 {
                // Set default background color.
                self.back_color = text_style::COLOR_INDEX_BACKGROUND;
            } else if code == 59 {
                // Set default underline color.
                self.underline_color = text_style::COLOR_INDEX_FOREGROUND;
            } else if (90..=97).contains(&code) {
                // Bright foreground colors (aixterm codes).
                self.fore_color = code - 90 + 8;
            } else if (100..=107).contains(&code) {
                // Bright background color (aixterm codes).
                self.back_color = code - 100 + 8;
            }
            i += 1;
        }
    }

    /// Receives a code point while in the `ESC_APC` state.
    fn receive_apc(&mut self, b: u32) {
        match b {
            27 => self.continue_sequence(ESC_APC__ESC),
            _ => {
                if !self.collect_terminal_control_args(b) {
                    return;
                }
            }
        }
    }

    /// Receives a code point while in the `ESC_APC__ESC` state.
    fn receive_apc_esc(&mut self, b: u32) {
        match b {
            b if b == '\\' as u32 => {
                // doApc() - no APC commands are supported.
            }
            _ => {
                // The ESC character was not followed by a \, so insert the
                // ESC and the current character in the arg buffer.
                if !self.collect_terminal_control_args(27) {
                    return;
                }
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                self.continue_sequence(ESC_APC);
            }
        }
    }

    /// Receives a code point while in the `ESC_OSC` state.
    fn receive_osc(&mut self, b: u32) {
        match b {
            7 => {
                // Bell.
                self.do_osc("\u{0007}");
                self.clear_osc_type_variables();
            }
            27 => {
                // Escape.
                self.continue_sequence(ESC_OSC__ESC);
            }
            _ => {
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                if self.osc_type == -1 {
                    self.set_osc_type_variables();
                }
            }
        }
    }

    /// Receives a code point while in the `ESC_OSC__ESC` state.
    fn receive_osc_esc(&mut self, b: u32) {
        match b {
            b if b == '\\' as u32 => {
                self.do_osc("\u{001B}\\");
                self.clear_osc_type_variables();
            }
            _ => {
                // The ESC character was not followed by a \, so insert the
                // ESC and the current character in the arg buffer.
                if !self.collect_terminal_control_args(27) {
                    return;
                }
                if !self.collect_terminal_control_args(b) {
                    return;
                }
                self.continue_sequence(ESC_OSC);
            }
        }
    }

    /// Sets the OSC type variables once the `ESC ] type ;` prefix has been
    /// received.
    fn set_osc_type_variables(&mut self) {
        if self.osc_type >= 0 {
            return;
        }
        if !self.terminal_control_args.contains(':') {
            return;
        }

        let mut value = -1;
        for b in self.terminal_control_args.chars() {
            if b == ';' {
                self.osc_type = value;
                break;
            } else if b.is_ascii_digit() {
                value = if value < 0 { 0 } else { value * 10 } + (b as i32 - '0' as i32);
            } else {
                self.osc_type = -2; // Unknown sequence.
                return;
            }
        }

        if self.osc_type >= 0 {
            match self.osc_type {
                52 => {
                    // Android has a ~100KB limit for binder transactions,
                    // including clipboard.
                    self.terminal_control_args_max_length = 100 * 1024 + 10;
                }
                1337 => {
                    // iTerm image command sends the base64 encoded image, do
                    // not run complex logic for each byte and ignore CR/LF
                    // received inside it (the payload may be split into
                    // chunks).
                    self.ignore_crlf_for_osc = true;
                    // Expect a large amount of data for the image bytes:
                    // `imgcat` splits image bytes into 200-byte chunks when
                    // sending with `FilePart=` commands, and the full image
                    // may be up to the max bitmap size.
                    self.terminal_control_args_max_length = MAX_BITMAP_SIZE as usize + 150;
                    self.ensure_terminal_control_args_capacity(256);
                }
                _ => {}
            }
        }
    }

    /// Clears the OSC type variables.
    fn clear_osc_type_variables(&mut self) {
        self.osc_type = -1;
        self.ignore_crlf_for_osc = false;
    }

    /// Handles an OSC (Set Text Parameters) command.
    fn do_osc(&mut self, bell_or_string_terminator: &str) {
        // Parse the leading `value` of `value;...` without copying the args:
        // the args may hold a large iTerm image payload.
        let mut value = -1;
        let mut text_parameter_start = 0usize;
        let mut has_semicolon = false;
        for (index, b) in self.terminal_control_args.char_indices() {
            if b == ';' {
                text_parameter_start = index + 1;
                has_semicolon = true;
                break;
            } else if b.is_ascii_digit() {
                value = if value < 0 { 0 } else { value * 10 } + (b as i32 - '0' as i32);
            } else {
                self.unknown_sequence(b as u32);
                self.finish_sequence();
                return;
            }
        }

        if value == 1337 {
            self.do_osc_1337();
            return;
        }

        let args = self.terminal_control_args.clone();
        let text_parameter = if has_semicolon {
            &args[text_parameter_start..]
        } else {
            ""
        };

        match value {
            0 | 1 | 2 => {
                // Change icon name and/or window title.
                self.set_title(Some(text_parameter.to_string()));
            }
            4 => {
                // OSC 4 ; c ; spec - change color number c.
                let mut color_index = -1;
                let mut parsing_pair_start: i32 = -1;
                let mut i = 0usize;
                loop {
                    let end_of_input = i == text_parameter.len();
                    let b = if end_of_input {
                        ';'
                    } else {
                        text_parameter.chars().nth(i).unwrap_or(';')
                    };
                    if b == ';' {
                        if parsing_pair_start < 0 {
                            parsing_pair_start = (i + 1) as i32;
                        } else {
                            if !(0..=255).contains(&color_index) {
                                self.unknown_sequence(b as u32);
                                self.finish_sequence();
                                return;
                            }
                            let spec = &text_parameter
                                [parsing_pair_start as usize..i.min(text_parameter.len())];
                            self.colors.try_parse_color(color_index, spec);
                            self.session.on_colors_changed();
                            color_index = -1;
                            parsing_pair_start = -1;
                        }
                    } else if parsing_pair_start >= 0 {
                        // We have passed a color index and are now going
                        // through the color spec.
                    } else if b.is_ascii_digit() {
                        color_index = if color_index < 0 { 0 } else { color_index * 10 }
                            + (b as i32 - '0' as i32);
                    } else {
                        self.unknown_sequence(b as u32);
                        self.finish_sequence();
                        return;
                    }
                    if end_of_input {
                        break;
                    }
                    i += 1;
                }
            }
            10 | 11 | 12 => {
                // Set foreground/background/cursor color.
                let mut special_index = text_style::COLOR_INDEX_FOREGROUND + (value - 10);
                let mut last_semi_index = 0usize;
                let mut char_index = 0usize;
                loop {
                    let end_of_input = char_index == text_parameter.len();
                    let b = text_parameter.chars().nth(char_index);
                    if end_of_input || b == Some(';') {
                        let color_spec =
                            &text_parameter[last_semi_index..char_index.min(text_parameter.len())];
                        if color_spec == "?" {
                            // Report current color in the same format xterm
                            // and gnome-terminal do.
                            let rgb = self.colors.current_colors[special_index as usize];
                            let r = (65535 * ((rgb & 0x00FF_0000u32 as i32) >> 16)) / 255;
                            let g = (65535 * ((rgb & 0x0000_FF00) >> 8)) / 255;
                            let b = (65535 * (rgb & 0x0000_00FF)) / 255;
                            self.write_string(&format!(
                                "\u{001B}]{value};rgb:{r:04x}/{g:04x}/{b:04x}{bell_or_string_terminator}"
                            ));
                        } else {
                            self.colors.try_parse_color(special_index, color_spec);
                            self.session.on_colors_changed();
                        }
                        special_index += 1;
                        if end_of_input
                            || special_index > text_style::COLOR_INDEX_CURSOR
                            || char_index + 1 >= text_parameter.len()
                        {
                            break;
                        }
                        char_index += 1;
                        last_semi_index = char_index;
                        continue;
                    }
                    char_index += 1;
                }
            }
            52 => {
                // Manipulate Selection Data. Skip the optional first
                // selection parameter(s).
                if let Some(start_index) = text_parameter.find(';') {
                    let encoded = &text_parameter[start_index + 1..];
                    match base64_decode(encoded) {
                        Some(decoded) => {
                            if let Ok(text) = String::from_utf8(decoded) {
                                self.session.on_copy_text_to_clipboard(text);
                            }
                        }
                        None => {
                            log::error!(
                                "OSC Manipulate selection, invalid string '{text_parameter}'"
                            );
                        }
                    }
                }
            }
            104 => {
                // 104;c - Reset Color Number c.
                if text_parameter.is_empty() {
                    self.colors.reset();
                    self.session.on_colors_changed();
                } else {
                    let mut last_index = 0usize;
                    let mut char_index = 0usize;
                    loop {
                        let end_of_input = char_index == text_parameter.len();
                        let b = text_parameter.chars().nth(char_index);
                        if end_of_input || b == Some(';') {
                            let value_str =
                                &text_parameter[last_index..char_index.min(text_parameter.len())];
                            if let Ok(color_to_reset) = value_str.parse::<i32>() {
                                self.colors.reset_index(color_to_reset);
                                self.session.on_colors_changed();
                            }
                            if end_of_input {
                                break;
                            }
                            char_index += 1;
                            last_index = char_index;
                            continue;
                        }
                        char_index += 1;
                    }
                }
            }
            110 | 111 | 112 => {
                // Reset foreground/background/cursor color.
                self.colors
                    .reset_index(text_style::COLOR_INDEX_FOREGROUND + (value - 110));
                self.session.on_colors_changed();
            }
            119 => {
                // Reset highlight color - not supported.
            }
            1337 => {
                // iTerm image protocol. Handled by `do_osc_1337` before the
                // args are copied above, so this arm is never reached.
                unreachable!();
            }
            _ => self.unknown_parameter(value),
        }

        // Free the image from memory if an incomplete `MultipartFile` command
        // was received without a `FileEnd`. The image cannot be cleared in
        // `clear_osc_type_variables()` as sequential OSC commands are
        // received for `MultipartFile` commands, and the image is required
        // to be set until the final `FileEnd` command is received.
        if self.iterm_image.is_some() && value != 1337 {
            self.iterm_image = None;
        }

        self.finish_sequence();
    }

    /// Handles an iTerm `OSC 1337` command — port of the corresponding part
    /// of `TerminalEmulator.doOsc()`.
    ///
    /// - https://iterm2.com/documentation-images.html
    /// - https://iterm2.com/documentation-escape-codes.html
    fn do_osc_1337(&mut self) {
        let args_chars: Vec<char> = self.terminal_control_args.chars().collect();
        let args_length = args_chars.len();
        let prefix_end = usize::min(19, args_length);
        let control_command_prefix: String = args_chars[5..prefix_end].iter().collect();

        if control_command_prefix.starts_with("File=")
            || control_command_prefix.starts_with("MultipartFile=")
            || control_command_prefix.starts_with("FilePart=")
            || control_command_prefix == "FileEnd"
        {
            let mut i_term_image: Option<ITermImage> = None;
            let mut osc_args_cleared = false;

            // `File = [optional arguments] : base-64 encoded file contents ^G`
            if control_command_prefix.starts_with("File=") {
                if self.iterm_image.is_some() {
                    log::warn!(
                        "A new iTerm 'File' command received while already processing a 'MultipartFile' command"
                    );
                    self.iterm_image = None; // Unset old image.
                }

                let mut image = ITermImage::new(false);
                let (cell_width, columns, cell_height, rows) = (
                    self.cell_width_pixels(),
                    self.columns(),
                    self.cell_height_pixels(),
                    self.rows(),
                );
                let index =
                    image.read_arguments(cell_width, columns, cell_height, rows, &args_chars, 10);
                if index < 10 || !image.read_image(&args_chars, index as usize) {
                    // The image is dropped.
                } else {
                    // Free the image data from memory held in the osc command
                    // arguments as it is no longer needed.
                    self.clear_terminal_control_args();
                    osc_args_cleared = true;
                    if image.decode_image() {
                        i_term_image = Some(image);
                    }
                }
            }
            // `MultipartFile = [optional arguments] ^G`
            else if control_command_prefix.starts_with("MultipartFile=") {
                if self.iterm_image.is_some() {
                    log::warn!(
                        "A new iTerm 'MultipartFile' command received while already processing a 'MultipartFile' command"
                    );
                    self.iterm_image = None; // Unset old image.
                }

                let mut image = ITermImage::new(true);
                let (cell_width, columns, cell_height, rows) = (
                    self.cell_width_pixels(),
                    self.columns(),
                    self.cell_height_pixels(),
                    self.rows(),
                );
                if image.read_arguments(cell_width, columns, cell_height, rows, &args_chars, 19)
                    >= 19
                {
                    self.iterm_image = Some(image);
                }
            }
            // `FilePart = base64 encoded file contents ^G`
            else if control_command_prefix.starts_with("FilePart=") {
                let mut invalid = false;
                match self.iterm_image.as_mut() {
                    None => {
                        // Java returns from `doOsc()` here without finishing
                        // the sequence, which is preserved for parity.
                        log::error!(
                            "An iTerm 'FilePart' command received without a 'MultipartFile' command preceding it"
                        );
                        return;
                    }
                    Some(image) => {
                        if !image.read_image(&args_chars, 14) {
                            invalid = true;
                        }
                    }
                }
                if invalid {
                    self.iterm_image = None;
                }
            }
            // `FileEnd ^G`
            else {
                let mut image = match self.iterm_image.take() {
                    None => {
                        // Java returns from `doOsc()` here without finishing
                        // the sequence, which is preserved for parity.
                        log::error!(
                            "An iTerm 'FileEnd' command received without a 'MultipartFile' command preceding it"
                        );
                        return;
                    }
                    Some(image) => image,
                };
                if !image.set_multipart_image_read() || !image.decode_image() {
                    // The image is dropped.
                } else {
                    i_term_image = Some(image);
                }
            }

            // Free image data from memory held in the osc command arguments
            // as it is no longer needed.
            if !osc_args_cleared {
                self.clear_terminal_control_args();
            }

            if let Some(image) = i_term_image {
                // Display the image inline in the terminal.
                if image.is_inline() {
                    let (cursor_col, cursor_row, cell_width, cell_height) = (
                        self.cursor_col,
                        self.cursor_row,
                        self.cell_width_pixels,
                        self.cell_height_pixels,
                    );
                    if let Some(decoded) = image.decoded_image() {
                        let mut cursor_delta = self.screen_mut().add_terminal_bitmap_for_image(
                            decoded,
                            cursor_col,
                            cursor_row,
                            cell_width,
                            cell_height,
                            image.width(),
                            image.height(),
                            image.should_preserve_aspect_ratio(),
                        );

                        let mut col = cursor_delta.1 + self.cursor_col;
                        if col < self.columns - 1 {
                            cursor_delta.0 -= 1;
                        } else {
                            col = 0;
                        }
                        while cursor_delta.0 > 0 {
                            self.do_linefeed();
                            cursor_delta.0 -= 1;
                        }
                        self.cursor_col = col;
                    }
                }
                // Saving files in the downloads folder is not supported
                // currently.
            }
        } else if control_command_prefix.starts_with("ReportCellSize") {
            self.write_string(&format!(
                "\u{001B}1337;ReportCellSize={};{}\u{0007}",
                self.cell_height_pixels(),
                self.cell_width_pixels()
            ));
            self.iterm_image = None;
        } else {
            // Free the image from memory for any non `MultipartFile=`
            // related commands.
            self.iterm_image = None;
        }

        self.finish_sequence();
    }

    fn block_clear(&mut self, sx: usize, sy: usize, w: usize, h: usize) {
        let style = self.get_style();
        self.screen_mut().block_set(sx, sy, w, h, ' ', style);
    }

    /// Clears a single row segment.
    fn block_clear_width(&mut self, sx: usize, sy: usize, w: usize) {
        self.block_clear(sx, sy, w, 1);
    }

    fn get_style(&self) -> u64 {
        text_style::encode(self.fore_color, self.back_color, self.effect)
    }

    /// `CSI P_m h` for set or `CSI P_m l` for reset ANSI mode.
    fn do_set_mode(&mut self, new_value: bool) {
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

    /// Note: the parameters of this function respect origin mode. Use
    /// [`TerminalEmulator::set_cursor_row_col`] for absolute positions.
    fn set_cursor_position(&mut self, x: i32, y: i32) {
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

    fn scroll_down_one_line(&mut self) {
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

    /// Processes the next ASCII character of a parameter.
    fn parse_arg(&mut self, b: u32) {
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
                log::error!("Too many parameters when in state: {}", self.escape_state);
            }
            let state = self.escape_state;
            self.continue_sequence(state);
        } else {
            self.unknown_sequence(b);
        }
    }

    fn get_arg0(&self, default_value: i32) -> i32 {
        self.get_arg(0, default_value, true)
    }

    fn get_arg1(&self, default_value: i32) -> i32 {
        self.get_arg(1, default_value, true)
    }

    fn get_arg(&self, index: usize, default_value: i32, treat_zero_as_default: bool) -> i32 {
        let mut result = self.args[index];
        if result < 0 || (result == 0 && treat_zero_as_default) {
            result = default_value;
        }
        result
    }

    /// Collects a code point in the terminal control args buffer.
    fn collect_terminal_control_args(&mut self, b: u32) -> bool {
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
    fn clear_terminal_control_args(&mut self) {
        self.terminal_control_args_max_length = TERMINAL_CONTROL_ARGS_DEFAULT_MAX_LENGTH;
        if self.terminal_control_args.capacity() <= TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY {
            self.terminal_control_args.clear();
        } else {
            // Deallocate extra memory.
            self.terminal_control_args =
                String::with_capacity(TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY);
        }
    }

    fn unimplemented_sequence(&mut self, b: u32) {
        log::warn!("Unimplemented sequence char U+{b:04x}");
        self.finish_sequence();
    }

    fn unknown_sequence(&mut self, b: u32) {
        log::warn!("Unknown sequence char (numeric value={b})");
        self.finish_sequence();
    }

    fn unknown_parameter(&mut self, parameter: i32) {
        log::warn!("Unknown parameter: {parameter}");
        self.finish_sequence();
    }

    fn finish_sequence(&mut self) {
        self.escape_state = ESC_NONE;
    }

    /// Sends a Unicode code point to the screen.
    fn emit_code_point(&mut self, mut code_point: char) {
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

    fn set_cursor_row(&mut self, row: i32) {
        self.cursor_row = row;
        self.about_to_auto_wrap = false;
    }

    fn set_cursor_col(&mut self, col: i32) {
        self.cursor_col = col;
        self.about_to_auto_wrap = false;
    }

    /// Sets the cursor column, but limits it to the margins if origin mode is
    /// enabled.
    fn set_cursor_col_respecting_origin_mode(&mut self, col: i32) {
        self.set_cursor_position(col, self.cursor_row);
    }

    /// Sets the cursor position without respecting origin mode.
    fn set_cursor_row_col(&mut self, row: i32, col: i32) {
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
        self.escape_state = ESC_NONE;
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
    fn set_title(&mut self, new_title: Option<String>) {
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

    fn write_string(&mut self, s: &str) {
        self.session.write(s.as_bytes());
    }
}

/// Decodes base64 with the Java `Base64.DEFAULT` semantics (tolerates CR/LF,
/// ignores padding errors where Java would).
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    // Java's DEFAULT decoder ignores line separators.
    let filtered: String = input.chars().filter(|&c| c != '\r' && c != '\n').collect();
    base64::engine::general_purpose::STANDARD
        .decode(filtered)
        .ok()
}
