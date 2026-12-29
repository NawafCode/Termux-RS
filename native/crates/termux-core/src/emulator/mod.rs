//! Terminal emulator — ports of `TerminalEmulator.java` and its supporting
//! types (`TerminalOutput`, `TerminalSessionClient`, `TerminalColors`,
//! `TerminalColorScheme`, `TerminalSixel`, `ITermImage`, and the termcap part
//! of `KeyHandler`).

mod color_scheme_defaults;
mod colors;
mod csi;
mod dcs;
pub(crate) mod iterm_image;
mod key_handler;
mod machine;
mod osc;
mod sgr;
pub(crate) mod simd;
pub(crate) mod sixel;
mod state;

pub use colors::{cursor_color_for_background, update_color_scheme, TerminalColors};
pub use iterm_image::ITermImage;
pub use key_handler::get_code_from_termcap;
pub use machine::TerminalEmulator;
pub use simd::{scan_printable_ascii, scan_printable_ascii_swar};
pub use sixel::TerminalSixel;
pub use state::{
    ExportedRow, DEFAULT_TERMINAL_CURSOR_STYLE, DEFAULT_TERMINAL_TRANSCRIPT_ROWS,
    MOUSE_LEFT_BUTTON, MOUSE_LEFT_BUTTON_MOVED, MOUSE_WHEELDOWN_BUTTON, MOUSE_WHEELUP_BUTTON,
    SYNCHRONIZED_OUTPUT_TIMEOUT, TERMINAL_CURSOR_STYLE_BAR, TERMINAL_CURSOR_STYLE_BLOCK,
    TERMINAL_CURSOR_STYLE_UNDERLINE, TERMINAL_TRANSCRIPT_ROWS_MAX, TERMINAL_TRANSCRIPT_ROWS_MIN,
    UNICODE_REPLACEMENT_CHAR,
};

/// A client which receives callbacks from events triggered by feeding input
/// to a [`TerminalEmulator`] — port of `TerminalOutput`.
///
/// `Send` is required because sessions feed the emulator from a reader
/// thread while the UI thread renders it.
pub trait TerminalOutput: Send {
    fn write(&mut self, data: &[u8]);

    fn title_changed(&mut self, old_title: Option<String>, new_title: Option<String>);

    fn on_copy_text_to_clipboard(&mut self, text: String);

    fn on_paste_text_from_clipboard(&mut self);

    fn on_bell(&mut self);

    fn on_colors_changed(&mut self);
}

/// Communication from the emulator back to the terminal session client — the
/// minimal subset of `TerminalSessionClient` used by the emulator, with
/// no-op defaults so the emulator can run without an Android client.
pub trait EmulatorClient: Send {
    /// The terminal cursor style configured by the client, if any.
    fn get_terminal_cursor_style(&self) -> Option<i32> {
        None
    }

    /// Called when DECSET 25 (cursor visibility) changes.
    fn on_terminal_cursor_state_change(&self, _state: bool) {}
}

/// A client that does nothing, used when no session client is attached.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopClient;

impl EmulatorClient for NoopClient {}

/// A [`TerminalOutput`] that buffers everything, for use by the JNI bridge
/// and other embedders which pull output instead of receiving callbacks.
///
/// The Java `TerminalOutput` callbacks happen synchronously inside
/// [`TerminalEmulator::append`]; with this implementation the caller instead
/// drains the same data in the same order after the append returns.
#[derive(Default)]
pub struct BufferedOutput {
    output: Vec<u8>,
    title: Option<String>,
    title_changed: bool,
    clipboard: Vec<String>,
    bells: u32,
    colors_changed: u32,
}

impl BufferedOutput {
    /// Whether any output bytes are waiting to be drained.
    pub fn has_output(&self) -> bool {
        !self.output.is_empty()
    }

    /// Removes and returns the pending output bytes.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    /// The current terminal title.
    pub fn title(&self) -> Option<String> {
        self.title.clone()
    }

    /// Whether the title changed since the last drain.
    pub fn has_title_changed(&self) -> bool {
        self.title_changed
    }

    /// Returns whether the title changed since the last check and clears the flag.
    pub fn take_title_changed(&mut self) -> bool {
        std::mem::take(&mut self.title_changed)
    }

    /// Whether any clipboard copies are waiting to be drained.
    pub fn has_clipboard(&self) -> bool {
        !self.clipboard.is_empty()
    }

    /// Removes and returns the first pending clipboard copy, if any.
    pub fn take_clipboard(&mut self) -> Option<String> {
        if self.clipboard.is_empty() {
            None
        } else {
            Some(self.clipboard.remove(0))
        }
    }

    /// Whether any bell events are pending.
    pub fn has_bell(&self) -> bool {
        self.bells > 0
    }

    /// Removes and returns the number of times the bell has rung.
    pub fn take_bell_count(&mut self) -> u32 {
        std::mem::take(&mut self.bells)
    }

    /// Whether any color-change notifications are pending.
    pub fn has_colors_changed(&self) -> bool {
        self.colors_changed > 0
    }

    /// Removes and returns the number of times the colors changed.
    pub fn take_colors_changed_count(&mut self) -> u32 {
        std::mem::take(&mut self.colors_changed)
    }
}

impl TerminalOutput for BufferedOutput {
    fn write(&mut self, data: &[u8]) {
        self.output.extend_from_slice(data);
    }

    fn title_changed(&mut self, _old_title: Option<String>, new_title: Option<String>) {
        self.title = new_title;
        self.title_changed = true;
    }

    fn on_copy_text_to_clipboard(&mut self, text: String) {
        self.clipboard.push(text);
    }

    fn on_paste_text_from_clipboard(&mut self) {}

    fn on_bell(&mut self) {
        self.bells += 1;
    }

    fn on_colors_changed(&mut self) {
        self.colors_changed += 1;
    }
}
