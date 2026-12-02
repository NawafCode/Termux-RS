//! Port of `TerminalTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::emulator::{
    TerminalColors, MOUSE_LEFT_BUTTON, TERMINAL_CURSOR_STYLE_BAR, TERMINAL_CURSOR_STYLE_BLOCK,
    TERMINAL_CURSOR_STYLE_UNDERLINE,
};
use termux_core::screen::text_style;
use termux_core::wcwidth;

fn assert_foreground_color_at(t: &mut TerminalTestCase, row: i32, col: usize, expected: i32) {
    let style = t.get_style_at(row, col);
    assert_eq!(expected, text_style::decode_fore_color(style));
}

#[test]
fn cursor_positioning() {
    TerminalTestCase::with_terminal_sized(10, 10)
        .place_cursor_and_assert(1, 2)
        .place_cursor_and_assert(3, 5)
        .place_cursor_and_assert(2, 2)
        .enter_string("A")
        .assert_cursor_at(2, 3);
}

#[test]
fn screen() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.assert_lines_are(&["   ", "   ", "   "]);

    assert_eq!("", t.terminal.get_screen().get_transcript_text());
    t.enter_string("hi")
        .assert_lines_are(&["hi ", "   ", "   "]);
    assert_eq!("hi", t.terminal.get_screen().get_transcript_text());
    t.enter_string("\r\nu");
    assert_eq!("hi\nu", t.terminal.get_screen().get_transcript_text());
    t.terminal.reset();
    assert_eq!("hi\nu", t.terminal.get_screen().get_transcript_text());

    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("hello");
    assert_eq!("hello", t.terminal.get_screen().get_transcript_text());
    t.enter_string("\r\nworld");
    assert_eq!(
        "hello\nworld",
        t.terminal.get_screen().get_transcript_text()
    );
}

#[test]
fn scroll_down_in_alt_buffer() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?1049h");
    t.enter_string("\u{001B}[38;5;111m1\r\n");
    t.enter_string("\u{001B}[38;5;112m2\r\n");
    t.enter_string("\u{001B}[38;5;113m3\r\n");
    t.enter_string("\u{001B}[38;5;114m4\r\n");
    t.enter_string("\u{001B}[38;5;115m5");
    t.assert_lines_are(&["3  ", "4  ", "5  "]);
    assert_foreground_color_at(&mut t, 0, 0, 113);
    assert_foreground_color_at(&mut t, 1, 0, 114);
    assert_foreground_color_at(&mut t, 2, 0, 115);
}

#[test]
fn mouse_click() {
    let mut t = TerminalTestCase::with_terminal_sized(10, 10);
    assert!(!t.terminal.is_mouse_tracking_active());
    t.enter_string("\u{001B}[?1000h");
    assert!(t.terminal.is_mouse_tracking_active());
    t.enter_string("\u{001B}[?1000l");
    assert!(!t.terminal.is_mouse_tracking_active());
    t.enter_string("\u{001B}[?1000h");
    assert!(t.terminal.is_mouse_tracking_active());

    t.enter_string("\u{001B}[?1006h");
    t.terminal.send_mouse_event(MOUSE_LEFT_BUTTON, 3, 4, true);
    assert_eq!(
        "\u{001B}[<0;3;4M",
        t.output.lock().unwrap().output_and_clear()
    );
    t.terminal.send_mouse_event(MOUSE_LEFT_BUTTON, 3, 4, false);
    assert_eq!(
        "\u{001B}[<0;3;4m",
        t.output.lock().unwrap().output_and_clear()
    );

    // When the client says that a click is outside (which could happen when
    // pixels are outside the terminal area) the terminal sends a click at the
    // edge.
    t.terminal.send_mouse_event(MOUSE_LEFT_BUTTON, 0, 0, true);
    assert_eq!(
        "\u{001B}[<0;1;1M",
        t.output.lock().unwrap().output_and_clear()
    );
    t.terminal
        .send_mouse_event(MOUSE_LEFT_BUTTON, 11, 11, false);
    assert_eq!(
        "\u{001B}[<0;10;10m",
        t.output.lock().unwrap().output_and_clear()
    );
}

#[test]
fn normalization() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.assert_lines_are(&["   ", "   ", "   "]);
    t.enter_string("\u{006E}\u{0303}");
    assert_eq!(1, wcwidth::width('\u{006E}'));
    t.assert_lines_are(&["\u{006E}\u{0303}  ", "   ", "   "]);
}

/// On `\e[18t` xterm replies with `\e[8;${HEIGHT};${WIDTH}t`.
#[test]
fn report_terminal_size() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.assert_entering_string_gives_response("\u{001B}[18t", "\u{001B}[8;5;5t");
    for width in 3..12 {
        for height in 3..12 {
            t.resize(width, height);
            t.assert_entering_string_gives_response(
                "\u{001B}[18t",
                &format!("\u{001B}[8;{height};{width}t"),
            );
        }
    }
}

/// Device Status Report (DSR) and Report Cursor Position (CPR).
#[test]
fn device_status_report() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.assert_entering_string_gives_response("\u{001B}[5n", "\u{001B}[0n");

    t.assert_entering_string_gives_response("\u{001B}[6n", "\u{001B}[1;1R");
    t.enter_string("AB");
    t.assert_entering_string_gives_response("\u{001B}[6n", "\u{001B}[1;3R");
    t.enter_string("\r\n");
    t.assert_entering_string_gives_response("\u{001B}[6n", "\u{001B}[2;1R");
}

/// Test the cursor shape changes using DECSCUSR.
#[test]
fn set_cursor_style() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    assert_eq!(TERMINAL_CURSOR_STYLE_BLOCK, t.terminal.get_cursor_style());
    t.enter_string("\u{001B}[3 q");
    assert_eq!(
        TERMINAL_CURSOR_STYLE_UNDERLINE,
        t.terminal.get_cursor_style()
    );
    t.enter_string("\u{001B}[5 q");
    assert_eq!(TERMINAL_CURSOR_STYLE_BAR, t.terminal.get_cursor_style());
    t.enter_string("\u{001B}[0 q");
    assert_eq!(TERMINAL_CURSOR_STYLE_BLOCK, t.terminal.get_cursor_style());
    t.enter_string("\u{001B}[6 q");
    assert_eq!(TERMINAL_CURSOR_STYLE_BAR, t.terminal.get_cursor_style());
    t.enter_string("\u{001B}[4 q");
    assert_eq!(
        TERMINAL_CURSOR_STYLE_UNDERLINE,
        t.terminal.get_cursor_style()
    );
    t.enter_string("\u{001B}[1 q");
    assert_eq!(TERMINAL_CURSOR_STYLE_BLOCK, t.terminal.get_cursor_style());
    t.enter_string("\u{001B}[4 q");
    assert_eq!(
        TERMINAL_CURSOR_STYLE_UNDERLINE,
        t.terminal.get_cursor_style()
    );
    t.enter_string("\u{001B}[2 q");
    assert_eq!(TERMINAL_CURSOR_STYLE_BLOCK, t.terminal.get_cursor_style());
}

#[test]
fn paste() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.terminal.paste("hi");
    assert_eq!("hi", t.output.lock().unwrap().output_and_clear());

    t.enter_string("\u{001B}[?2004h");
    t.terminal.paste("hi");
    assert_eq!(
        "\u{001B}[200~hi\u{001B}[201~",
        t.output.lock().unwrap().output_and_clear()
    );

    t.enter_string("\u{001B}[?2004l");
    t.terminal.paste("hi");
    assert_eq!("hi", t.output.lock().unwrap().output_and_clear());
}

#[test]
fn select_graphics() {
    select_graphics_test_run(';');
    select_graphics_test_run(':');
}

fn select_graphics_test_run(separator: char) {
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.enter_string("\u{001B}[31m");
    assert_eq!(1, t.terminal.fore_color());
    t.enter_string("\u{001B}[32m");
    assert_eq!(2, t.terminal.fore_color());
    t.enter_string("\u{001B}[43m");
    assert_eq!(2, t.terminal.fore_color());
    assert_eq!(3, t.terminal.back_color());

    // SGR 0 should reset both foreground and background color.
    t.enter_string("\u{001B}[0m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());

    // Test CSI resetting to default if sequence starts with ; or has
    // sequential ;; - check TerminalEmulator.parseArg().
    t.enter_string("\u{001B}[31m\u{001B}[m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    let seq = "\u{001B}[31m\u{001B}[;m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    t.enter_string("\u{001B}[31m\u{001B}[0m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    let seq = "\u{001B}[31m\u{001B}[0;m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    t.enter_string("\u{001B}[31;;m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    t.enter_string("\u{001B}[31::m");
    assert_eq!(1, t.terminal.fore_color());
    t.enter_string("\u{001B}[31;m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    t.enter_string("\u{001B}[31:m");
    assert_eq!(1, t.terminal.fore_color());
    t.enter_string("\u{001B}[31;;41m");
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    assert_eq!(1, t.terminal.back_color());
    t.enter_string("\u{001B}[0m");
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());

    // 256 colors:
    let seq = "\u{001B}[38;5;119m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(119, t.terminal.fore_color());
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());
    let seq = "\u{001B}[48;5;129m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(119, t.terminal.fore_color());
    assert_eq!(129, t.terminal.back_color());

    // Invalid parameter:
    let seq = "\u{001B}[48;8;129m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(119, t.terminal.fore_color());
    assert_eq!(129, t.terminal.back_color());

    // Multiple parameters at once:
    let seq = format!(
        "{};{}m",
        "\u{001B}[38;5;178".replace(';', &separator.to_string()),
        "48;5;179".replace(';', &separator.to_string())
    );
    t.enter_string(&seq);
    assert_eq!(178, t.terminal.fore_color());
    assert_eq!(179, t.terminal.back_color());

    // Omitted parameter means zero:
    let seq = "\u{001B}[38;5;m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(0, t.terminal.fore_color());
    assert_eq!(179, t.terminal.back_color());
    let seq = "\u{001B}[48;5;m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(0, t.terminal.fore_color());
    assert_eq!(0, t.terminal.back_color());

    // 24 bit colors:
    t.enter_string("\u{001B}[0m"); // Reset fg and bg colors.
    let seq = "\u{001B}[38;2;255;127;2m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    let expected_foreground = 0xff00_0000u32 as i32 | (255 << 16) | (127 << 8) | 2;
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());
    let seq = "\u{001B}[48;2;1;2;254m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    let expected_background = 0xff00_0000u32 as i32 | (1 << 16) | (2 << 8) | 254;
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(expected_background, t.terminal.back_color());

    // 24 bit colors, set fg and bg at once:
    t.enter_string("\u{001B}[0m"); // Reset fg and bg colors.
    assert_eq!(text_style::COLOR_INDEX_FOREGROUND, t.terminal.fore_color());
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());
    let seq = format!(
        "{};{}m",
        "\u{001B}[38;2;255;127;2".replace(';', &separator.to_string()),
        "48;2;1;2;254".replace(';', &separator.to_string())
    );
    t.enter_string(&seq);
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(expected_background, t.terminal.back_color());

    // 24 bit colors, invalid input:
    let seq = "\u{001B}[38;2;300;127;2;48;2;1;300;254m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(expected_background, t.terminal.back_color());

    // 24 bit colors, omitted parameter means zero:
    let seq = "\u{001B}[38;2;255;127;m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    let expected_foreground = 0xff00_0000u32 as i32 | (255 << 16) | (127 << 8);
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(expected_background, t.terminal.back_color());
    let seq = "\u{001B}[38;2;123;;77m".replace(';', &separator.to_string());
    t.enter_string(&seq);
    let expected_foreground = 0xff00_0000u32 as i32 | (123 << 16) | 77;
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(expected_background, t.terminal.back_color());

    // 24 bit colors, extra sub-parameters are skipped:
    let expected_foreground = 0xff00_0000u32 as i32 | (255 << 16) | (127 << 8) | 2;
    t.enter_string("\u{001B}[0;38:2:255:127:2:48:2:1:2:254m");
    assert_eq!(expected_foreground, t.terminal.fore_color());
    assert_eq!(text_style::COLOR_INDEX_BACKGROUND, t.terminal.back_color());
}

#[test]
fn background_color_erase() {
    let rows = 3;
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    for r in 0..rows {
        for c in 0..cols {
            let style = t.get_style_at(r, c as usize);
            assert_eq!(
                text_style::COLOR_INDEX_FOREGROUND,
                text_style::decode_fore_color(style)
            );
            assert_eq!(
                text_style::COLOR_INDEX_BACKGROUND,
                text_style::decode_back_color(style)
            );
        }
    }
    // Foreground color to 119:
    t.enter_string("\u{001B}[38;5;119m");
    // Background color to 129:
    t.enter_string("\u{001B}[48;5;129m");
    // Clear with ED, Erase in Display:
    t.enter_string("\u{001B}[2J");
    for r in 0..rows {
        for c in 0..cols {
            let style = t.get_style_at(r, c as usize);
            assert_eq!(119, text_style::decode_fore_color(style));
            assert_eq!(129, text_style::decode_back_color(style));
        }
    }
    // Background color to 139:
    t.enter_string("\u{001B}[48;5;139m");
    // Insert two blank lines.
    t.enter_string("\u{001B}[2L");
    for r in 0..rows {
        for c in 0..cols {
            let style = t.get_style_at(r, c as usize);
            assert_eq!(
                if r == 0 || r == 1 { 139 } else { 129 },
                text_style::decode_back_color(style)
            );
        }
    }

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    // Background color to 129:
    t.enter_string("\u{001B}[48;5;129m");
    // Erase two characters, filling them with background color:
    t.enter_string("\u{001B}[2X");
    assert_eq!(129, text_style::decode_back_color(t.get_style_at(0, 0)));
    assert_eq!(129, text_style::decode_back_color(t.get_style_at(0, 1)));
    assert_eq!(
        text_style::COLOR_INDEX_BACKGROUND,
        text_style::decode_back_color(t.get_style_at(0, 2))
    );
}

#[test]
fn parse_color() {
    assert_eq!(
        Some(0xFF_00_00_FAu32 as i32),
        TerminalColors::parse("#0000FA")
    );
    assert_eq!(
        Some(0xFF_00_00_00u32 as i32),
        TerminalColors::parse("#000000")
    );
    assert_eq!(Some(0xFF_00_00_00u32 as i32), TerminalColors::parse("#000"));
    assert_eq!(
        Some(0xFF_00_00_00u32 as i32),
        TerminalColors::parse("#000000000")
    );
    assert_eq!(
        Some(0xFF_53_18_6Fu32 as i32),
        TerminalColors::parse("#53186f")
    );

    assert_eq!(
        Some(0xFF_FF_00_FFu32 as i32),
        TerminalColors::parse("rgb:F/0/F")
    );
    assert_eq!(
        Some(0xFF_00_00_FAu32 as i32),
        TerminalColors::parse("rgb:00/00/FA")
    );
    assert_eq!(
        Some(0xFF_53_18_6Fu32 as i32),
        TerminalColors::parse("rgb:53/18/6f")
    );

    assert_eq!(None, TerminalColors::parse("invalid_0000FA"));
    assert_eq!(None, TerminalColors::parse("#3456"));
}

/// The ncurses library still uses this.
#[test]
fn line_drawing() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("q\u{001B})0q\u{000E}q\u{000F}q")
        .assert_lines_are(&["qq─q", "    "]);
    // ESC 7, saving cursor should save G0, G1 and invoked charset and ESC 8
    // should restore.
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("\u{001B})0\u{000E}qqq\u{001B}7\u{000F}\u{001B}8q")
        .assert_lines_are(&["────", "    "]);
}

#[test]
fn soft_terminal_reset() {
    // See DECSTR: "\033[?7l" disables wrap-around, and DECSTR ("\033[!p")
    // should reset it.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?7lABCD")
        .assert_lines_are(&["ABD", "   ", "   "]);
    t.enter_string("\u{001B}[!pEF")
        .assert_lines_are(&["ABE", "F  ", "   "]);
}

#[test]
fn bel() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    assert_eq!(0, t.output.lock().unwrap().bells_rung);
    t.enter_string("\u{0007}");
    assert_eq!(1, t.output.lock().unwrap().bells_rung);
    t.enter_string("hello\u{0007}");
    assert_eq!(2, t.output.lock().unwrap().bells_rung);
    t.enter_string("\u{0007}hello");
    assert_eq!(3, t.output.lock().unwrap().bells_rung);
    t.enter_string("hello\u{0007}world");
    assert_eq!(4, t.output.lock().unwrap().bells_rung);
}

#[test]
fn automargins() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("abc")
        .assert_lines_are(&["abc", "   ", "   "])
        .assert_cursor_at(0, 2);
    t.enter_string("d")
        .assert_lines_are(&["abc", "d  ", "   "])
        .assert_cursor_at(1, 1);

    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("abc\r ")
        .assert_lines_are(&[" bc", "   ", "   "])
        .assert_cursor_at(0, 1);
}

#[test]
fn tab() {
    let mut t = TerminalTestCase::with_terminal_sized(11, 2);
    t.enter_string("01234567890\r\tXX")
        .assert_lines_are(&["01234567XX0", "           "]);
    let mut t = TerminalTestCase::with_terminal_sized(11, 2);
    t.enter_string("01234567890\u{001B}[44m\r\tXX")
        .assert_lines_are(&["01234567XX0", "           "]);
}
