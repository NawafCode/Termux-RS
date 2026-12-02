//! Port of `ControlSequenceIntroducerTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::screen::text_style;

/// CSI Ps T Scroll down Ps lines (default = 1) (SD).
#[test]
fn csi_t() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 6);
    t.enter_string("1\r\n2\r\n3\r\nhi\u{001B}[2Tyo\r\nA\r\nB")
        .assert_lines_are(&["    ", "    ", "1   ", "2 yo", "A   ", "Bi  "]);
    // Default value (1):
    let mut t = TerminalTestCase::with_terminal_sized(4, 6);
    t.enter_string("1\r\n2\r\n3\r\nhi\u{001B}[Tyo\r\nA\r\nB")
        .assert_lines_are(&["    ", "1   ", "2   ", "3 yo", "Ai  ", "B   "]);
}

/// CSI Ps S Scroll up Ps lines (default = 1) (SU).
#[test]
fn csi_s() {
    // The behaviour here is a bit inconsistent between terminals - this is
    // how the OS X Terminal.app does it:
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("1\r\n2\r\n3\r\nhi\u{001B}[2Sy")
        .assert_lines_are(&["3  ", "hi ", "   ", "  y"]);
    // Default value (1):
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("1\r\n2\r\n3\r\nhi\u{001B}[Sy")
        .assert_lines_are(&["2  ", "3  ", "hi ", "  y"]);
}

/// CSI Ps X Erase Ps Character(s) (default = 1) (ECH).
#[test]
fn csi_x() {
    let mut t = TerminalTestCase::with_terminal_sized(13, 2);
    t.enter_string("abcdefghijkl\u{0008}\u{0008}\u{0008}\u{0008}\u{0008}\u{001B}[X")
        .assert_lines_are(&["abcdefg ijkl ", "             "]);
    let mut t = TerminalTestCase::with_terminal_sized(13, 2);
    t.enter_string("abcdefghijkl\u{0008}\u{0008}\u{0008}\u{0008}\u{0008}\u{001B}[1X")
        .assert_lines_are(&["abcdefg ijkl ", "             "]);
    let mut t = TerminalTestCase::with_terminal_sized(13, 2);
    t.enter_string("abcdefghijkl\u{0008}\u{0008}\u{0008}\u{0008}\u{0008}\u{001B}[2X")
        .assert_lines_are(&["abcdefg  jkl ", "             "]);
    let mut t = TerminalTestCase::with_terminal_sized(13, 2);
    t.enter_string("abcdefghijkl\u{0008}\u{0008}\u{0008}\u{0008}\u{0008}\u{001B}[20X")
        .assert_lines_are(&["abcdefg      ", "             "]);
}

/// CSI Pm m Set SGR parameter(s) from semicolon-separated list Pm.
#[test]
fn csi_sgr_parameters() {
    // Set more parameters (19) than supported (16). Additional parameters
    // should be silently consumed.
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("\u{001B}[0;38;2;255;255;255;48;2;0;0;0;1;2;3;4;5;7;8;9mabc")
        .assert_lines_are(&["abc", "   "]);
}

/// CSI Ps b Repeat the preceding graphic character Ps times (REP).
#[test]
fn repeat() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("a\u{001B}[b")
        .assert_lines_are(&["aa ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("a\u{001B}[2b")
        .assert_lines_are(&["aaa", "   "]);
    // When no char has been output we ignore REP:
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("\u{001B}[b")
        .assert_lines_are(&["   ", "   "]);
    // This shows that REP outputs the last emitted code point and not the one
    // relative to the current cursor position:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("abcde\u{001B}[2G\u{001B}[2b\n")
        .assert_lines_are(&["aeede", "     "]);
}

/// CSI 3 J Clear scrollback (xterm, libvte; non-standard).
#[test]
fn csi_3j() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("a\r\nb\r\nc\r\nd");
    assert_eq!("a\nb\nc\nd", t.terminal.get_screen().get_transcript_text());
    t.enter_string("\u{001B}[3J");
    assert_eq!("c\nd", t.terminal.get_screen().get_transcript_text());

    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("Lorem_ipsum");
    assert_eq!("Lorem_ipsum", t.terminal.get_screen().get_transcript_text());
    t.enter_string("\u{001B}[3J");
    assert_eq!("ipsum", t.terminal.get_screen().get_transcript_text());

    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("w\r\nx\r\ny\r\nz\u{001B}[?1049h\u{001B}[3J\u{001B}[?1049l");
    assert_eq!("y\nz", t.terminal.get_screen().get_transcript_text());
}

#[test]
fn report_pixel_size() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    let cell_width = common::INITIAL_CELL_WIDTH_PIXELS;
    let cell_height = common::INITIAL_CELL_HEIGHT_PIXELS;
    t.assert_entering_string_gives_response(
        "\u{001B}[14t",
        &format!("\u{001B}[4;{};{}t", 3 * cell_height, 3 * cell_width),
    );
    t.assert_entering_string_gives_response(
        "\u{001B}[16t",
        &format!("\u{001B}[6;{cell_height};{cell_width}t"),
    );
    t.resize(23, 33);
    t.assert_entering_string_gives_response(
        "\u{001B}[14t",
        &format!("\u{001B}[4;{};{}t", 33 * cell_height, 23 * cell_width),
    );
    t.assert_entering_string_gives_response(
        "\u{001B}[16t",
        &format!("\u{001B}[6;{cell_height};{cell_width}t"),
    );
    t.terminal.resize(23, 33, 8, 18);
    t.assert_entering_string_gives_response(
        "\u{001B}[14t",
        &format!("\u{001B}[4;{};{}t", 33 * 18, 23 * 8),
    );
    t.assert_entering_string_gives_response("\u{001B}[16t", "\u{001B}[6;18;8t");
}

/// Colored and styled underlines (kitty): the variants are parsed but mapped
/// to normal/no underlines as appropriate.
#[test]
fn underline_variants() {
    for suffix in ["", ":1", ":2", ":3", ":4", ":5"] {
        for stop in ["24", "4:0"] {
            let mut t = TerminalTestCase::with_terminal_sized(3, 3);
            t.enter_string(&format!("\u{001B}[4{suffix}m"))
                .assert_lines_are(&["   ", "   ", "   "]);
            assert_eq!(
                text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
                t.terminal.effect()
            );
            t.enter_string("\u{001B}[4;1m")
                .assert_lines_are(&["   ", "   ", "   "]);
            assert_eq!(
                text_style::CHARACTER_ATTRIBUTE_BOLD | text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
                t.terminal.effect()
            );
            t.enter_string(&format!("\u{001B}[{stop}m"))
                .assert_lines_are(&["   ", "   ", "   "]);
            assert_eq!(text_style::CHARACTER_ATTRIBUTE_BOLD, t.terminal.effect());
        }
    }
}

#[test]
fn many_parameters() {
    let mut b = String::from("\u{001B}[");
    for _ in 0..30 {
        b.push_str("0;");
    }
    b.push_str("4:2");
    // This clearing of underline should be ignored as the parameters pass
    // the threshold for too many parameters:
    b.push_str("4:0m");
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string(&b).assert_lines_are(&["   ", "   ", "   "]);
    assert_eq!(
        text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
        t.terminal.effect()
    );
}
