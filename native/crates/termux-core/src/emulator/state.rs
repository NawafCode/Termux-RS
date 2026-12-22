//! Shared state definitions, constants and snapshot types for [`super::TerminalEmulator`].

pub const MOUSE_LEFT_BUTTON: i32 = 0;

/// Mouse moving while having left mouse button pressed.
pub const MOUSE_LEFT_BUTTON_MOVED: i32 = 32;
pub const MOUSE_WHEELUP_BUTTON: i32 = 64;
pub const MOUSE_WHEELDOWN_BUTTON: i32 = 65;

/// Used for invalid data.
pub const UNICODE_REPLACEMENT_CHAR: char = '\u{FFFD}';

/// Escape-sequence parser states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EscapeState {
    None,
    Esc,
    Pound,
    SelectLeftParen,
    SelectRightParen,
    Csi,
    CsiQuestionMark,
    CsiDollar,
    Osc,
    OscEsc,
    CsiBiggerThan,
    Dcs,
    CsiQuestionMarkArgDollar,
    CsiArgsSpace,
    CsiArgsAsterix,
    CsiDoubleQuote,
    CsiSingleQuote,
    CsiExclamation,
    Apc,
    ApcEsc,
    CsiUnsupportedParameterByte,
    CsiUnsupportedIntermediateByte,
}

/// The number of parameter arguments including colon separated sub-parameters.
pub(super) const MAX_ESCAPE_PARAMETERS: usize = 32;

// DECSET bits.
pub(super) const DECSET_BIT_APPLICATION_CURSOR_KEYS: i32 = 1;
pub(super) const DECSET_BIT_REVERSE_VIDEO: i32 = 1 << 1;
pub(super) const DECSET_BIT_ORIGIN_MODE: i32 = 1 << 2;
pub(super) const DECSET_BIT_AUTOWRAP: i32 = 1 << 3;
pub(super) const DECSET_BIT_CURSOR_ENABLED: i32 = 1 << 4;
pub(super) const DECSET_BIT_APPLICATION_KEYPAD: i32 = 1 << 5;
pub(super) const DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE: i32 = 1 << 6;
pub(super) const DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT: i32 = 1 << 7;
pub(super) const DECSET_BIT_SEND_FOCUS_EVENTS: i32 = 1 << 8;
pub(super) const DECSET_BIT_MOUSE_PROTOCOL_SGR: i32 = 1 << 9;
pub(super) const DECSET_BIT_BRACKETED_PASTE_MODE: i32 = 1 << 10;
pub(super) const DECSET_BIT_LEFTRIGHT_MARGIN_MODE: i32 = 1 << 11;
pub(super) const DECSET_BIT_RECTANGULAR_CHANGEATTRIBUTE: i32 = 1 << 12;
pub(super) const DECSET_BIT_SYNCHRONIZED_OUTPUT: i32 = 1 << 13;

/// Maximum time synchronized output may remain enabled without being refreshed.
pub const SYNCHRONIZED_OUTPUT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(200);

/// The number of terminal transcript rows that can be scrolled back to.
pub const TERMINAL_TRANSCRIPT_ROWS_MIN: i32 = 100;
pub const TERMINAL_TRANSCRIPT_ROWS_MAX: i32 = 50000;
pub const DEFAULT_TERMINAL_TRANSCRIPT_ROWS: i32 = 2000;

/// The supported terminal cursor styles.
pub const TERMINAL_CURSOR_STYLE_BLOCK: i32 = 0;
pub const TERMINAL_CURSOR_STYLE_UNDERLINE: i32 = 1;
pub const TERMINAL_CURSOR_STYLE_BAR: i32 = 2;
pub const DEFAULT_TERMINAL_CURSOR_STYLE: i32 = TERMINAL_CURSOR_STYLE_BLOCK;

pub(super) const TERMINAL_CONTROL_ARGS_INITIAL_CAPACITY: usize = 16;
pub(super) const TERMINAL_CONTROL_ARGS_DEFAULT_MAX_LENGTH: usize = 16384;
pub(super) const SIXEL_ARGS_INITIAL_CAPACITY: usize = 256;

/// A renderable snapshot of a terminal row — the data the renderer needs to
/// draw one line: the line wrap flag, the packed code points and one style
/// per column. Filled by [`super::TerminalEmulator::export_row`].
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
pub(super) struct SavedScreenState {
    pub(super) saved_cursor_row: i32,
    pub(super) saved_cursor_col: i32,
    pub(super) saved_effect: i32,
    pub(super) saved_fore_color: i32,
    pub(super) saved_back_color: i32,
    pub(super) saved_dec_flags: i32,
    pub(super) use_line_drawing_g0: bool,
    pub(super) use_line_drawing_g1: bool,
    pub(super) use_line_drawing_uses_g0: bool,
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
