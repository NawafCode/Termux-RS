//! Tests for the render snapshot API used by the JNI bridge
//! (`TerminalEmulator::export_row`, `TerminalBuffer::get_sixel_rect`) and the
//! buffered output used for pull-based embedding.

mod common;

use common::TerminalTestCase;
use termux_core::emulator::{BufferedOutput, TerminalOutput};
use termux_core::screen::text_style;

#[test]
fn export_row_returns_text_and_styles() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("\u{001B}[31mhe\u{001B}[44mllo");

    let row = t.terminal.export_row(0).expect("row 0 is allocated");
    assert!(!row.line_wrap);
    assert_eq!(vec!['h', 'e', 'l', 'l', 'o'], row.text);
    assert_eq!(5, row.styles.len());
    assert_eq!(1, text_style::decode_fore_color(row.styles[0]));
    assert_eq!(1, text_style::decode_fore_color(row.styles[1]));
    assert_eq!(1, text_style::decode_fore_color(row.styles[2]));
    assert_eq!(4, text_style::decode_back_color(row.styles[2]));

    // The transcript rows are not allocated, so they export nothing.
    assert!(t.terminal.export_row(-1).is_none());

    // After scrolling, the exported row moves with the ring buffer.
    t.enter_string("\r\nhi\r\nbye");
    let row = t
        .terminal
        .export_row(-1)
        .expect("scrolled-out row is allocated");
    assert_eq!(vec!['h', 'e', 'l', 'l', 'o'], row.text);

    // Rows beyond the transcript are never allocated.
    assert!(t.terminal.export_row(-2).is_none());
}

#[test]
fn export_row_handles_wide_and_combining() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 3);
    t.enter_string("枝a\u{0302}b");

    let row = t.terminal.export_row(0).expect("row allocated");
    // The packed text: one entry for the wide char, then the base char and
    // its combining mark, and the initial blank cell at the end.
    assert_eq!(vec!['枝', 'a', '\u{0302}', 'b', ' '], row.text);
    assert_eq!(5, row.styles.len());
}

#[test]
fn export_row_line_wrap() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("abcde");
    let row = t.terminal.export_row(0).expect("row allocated");
    assert!(row.line_wrap);
    let row = t.terminal.export_row(1).expect("row allocated");
    assert!(!row.line_wrap);
}

#[test]
fn sixel_rect_from_style() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("\u{001B}Pq~\u{001B}\\");

    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    let rect = t
        .terminal
        .get_screen()
        .get_sixel_rect(style)
        .expect("bitmap registered");
    assert_eq!((0, 0, 13, 15), rect);
    // A non-bitmap style has no rect.
    assert!(t
        .terminal
        .get_screen()
        .get_sixel_rect(text_style::NORMAL)
        .is_none());
}

#[test]
fn buffered_output_captures_callbacks() {
    let mut output = BufferedOutput::default();
    output.write(b"hello");
    output.write(b" ");
    output.write(b"world");
    output.on_bell();
    output.on_bell();
    output.on_colors_changed();
    output.on_copy_text_to_clipboard("first".to_string());
    output.on_copy_text_to_clipboard("second".to_string());
    output.title_changed(None, Some("my title".to_string()));

    assert_eq!(b"hello world".to_vec(), output.take_output());
    assert_eq!(Vec::<u8>::new(), output.take_output(), "output cleared");
    assert_eq!(2, output.take_bell_count());
    assert_eq!(0, output.take_bell_count(), "bell count cleared");
    assert_eq!(1, output.take_colors_changed_count());
    assert_eq!(Some("first".to_string()), output.take_clipboard());
    assert_eq!(Some("second".to_string()), output.take_clipboard());
    assert_eq!(None, output.take_clipboard());
    assert_eq!(Some("my title".to_string()), output.title());
}
