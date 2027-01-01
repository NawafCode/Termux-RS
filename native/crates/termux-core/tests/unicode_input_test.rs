//! Port of `UnicodeInputTest.java` and `HistoryTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::emulator::UNICODE_REPLACEMENT_CHAR;

#[test]
fn ill_formed_utf8_successor_byte_not_consumed() {
    // The Unicode Standard: ill-formed successor bytes that themselves start
    // a well-formed UTF-8 subsequence must not be consumed as part of the
    // ill-formed subsequence.
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.terminal.append(&[0b1110_1111, b'a']);
    let expected: String = format!("{UNICODE_REPLACEMENT_CHAR}a   ");
    t.assert_line_is(0, &expected);

    // https://code.google.com/p/chromium/issues/detail?id=212704
    let input = [
        0x61, 0xF1, 0x80, 0x80, 0xe1, 0x80, 0xc2, 0x62, 0x80, 0x63, 0x80, 0xbf, 0x64,
    ];
    let mut t = TerminalTestCase::with_terminal_sized(10, 2);
    t.terminal.append(&input);
    t.assert_lines_are(&[
        "a\u{FFFD}\u{FFFD}\u{FFFD}b\u{FFFD}c\u{FFFD}\u{FFFD}d",
        "          ",
    ]);

    // Surrogate pairs.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    let input = [
        0xed, 0xa0, 0x80, 0xed, 0xad, 0xbf, 0xed, 0xae, 0x80, 0xed, 0xbf, 0xbf,
    ];
    t.terminal.append(&input);
    t.assert_lines_are(&["\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD} ", "     "]);

    // https://bugzilla.mozilla.org/show_bug.cgi?id=746900: 0xe0 0xa0 is
    // decoded as a single U+FFFD (0xe0 0x80 as two).
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    let input = [0xe0, 0xa0, b' '];
    t.terminal.append(&input);
    t.assert_lines_are(&["\u{FFFD}    ", "     "]);
}

#[test]
fn unassigned_code_point() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    // UTF-8 for U+C2541, an unassigned code point:
    t.terminal.append(&[0xf3, 0x82, 0x95, 0x81]);
    t.enter_string("Y");
    t.assert_line_starts_with(
        0,
        &[UNICODE_REPLACEMENT_CHAR as u32, 'Y' as u32, ' ' as u32],
    );
}

#[test]
fn stuff() {
    let mut t = TerminalTestCase::with_terminal_sized(80, 24);
    let b = [
        0xf3, 0x82, 0x95, 0x81, 0x61, 0x38, 0xe7, 0x8f, 0xae, 0xc2, 0x9f, 0xe8, 0xa0, 0x9f, 0xe8,
        0x8c, 0xa4, 0xed, 0x93, 0x89, 0xef, 0xbf, 0xbd, 0x42, 0xc2, 0x9b, 0xe6, 0x87, 0x89, 0x5a,
    ];
    t.terminal.append(&b);
}

#[test]
fn simple_combining() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string(" a\u{0302} ")
        .assert_lines_are(&[" a\u{0302} ", "   "]);
}

#[test]
fn combining_character_in_first_column() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 3);
    t.enter_string("test\r\nhi\r\n")
        .assert_lines_are(&["test ", "hi   ", "     "]);

    // U+0302 is COMBINING CIRCUMFLEX ACCENT. Test case from mosh.
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.enter_string("test\r\nabc\r\n\u{0302}\r\ndef\r\n");
    t.assert_lines_are(&["test ", "abc  ", " \u{0302}    ", "def  ", "     "]);
}

#[test]
fn combining_character_in_last_column() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("  a\u{0302}")
        .assert_lines_are(&["  a\u{0302}", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("  a\u{0300}\u{0332}")
        .assert_lines_are(&["  a\u{0300}\u{0332}", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("Aa\u{0300}\u{0332}F")
        .assert_lines_are(&["Aa\u{0300}\u{0332}F", "   "]);
}

#[test]
fn wide_character_in_last_column() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("  枝\u{0302}")
        .assert_lines_are(&["   ", "枝\u{0302} "]);

    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string(" 枝")
        .assert_lines_are(&[" 枝", "   "])
        .assert_cursor_at(0, 2);
    t.enter_string("a").assert_lines_are(&[" 枝", "a  "]);
}

#[test]
fn wide_character_deletion() {
    // CSI Ps D Cursor Backward Ps Times.
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("枝\u{001B}[Da")
        .assert_lines_are(&[" a ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("枝\u{001B}[2Da")
        .assert_lines_are(&["a  ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("枝\u{001B}[2D枝")
        .assert_lines_are(&["枝 ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("枝\u{001B}[1D枝")
        .assert_lines_are(&[" 枝", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string(" 枝 \u{001B}[Da")
        .assert_lines_are(&[" 枝a ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("a \u{001B}[D\u{0302}")
        .assert_lines_are(&["a\u{0302}    ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝 \u{001B}[D\u{0302}")
        .assert_lines_are(&["枝\u{0302}   ", "     "]);
    t.enter_string("Z")
        .assert_lines_are(&["枝\u{0302}Z  ", "     "]);
    t.enter_string("\u{001B}[D ")
        .assert_lines_are(&["枝\u{0302}   ", "     "]);
    // Go back two columns, standing at the second half of the wide character:
    t.enter_string("\u{001B}[2DU")
        .assert_lines_are(&[" U   ", "     "]);
}

#[test]
fn wide_char_overwriting() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("abc\u{001B}[3D枝")
        .assert_lines_are(&["枝c", "   "]);
}

#[test]
fn overlong_utf8_encoding() {
    // U+0020 should be encoded as 0x20; 0xc0 0xa0 is an overlong encoding so
    // should be replaced with the replacement char U+FFFD.
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.terminal.append(&[0xc0, 0xa0, b'Y']);
    let expected: String = format!("{UNICODE_REPLACEMENT_CHAR}Y   ");
    t.assert_line_is(0, &expected);
}

#[test]
fn wide_character_without_wrapping() {
    // With wraparound disabled. The behaviour when a wide character is output
    // with cursor in the last column when autowrap is disabled is not
    // obvious, but we expect the wide character to be ignored here.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?7l")
        .enter_string("枝枝枝")
        .assert_lines_are(&["枝 ", "   ", "   "]);
    t.enter_string("a枝")
        .assert_lines_are(&["枝a", "   ", "   "]);
}

#[test]
fn history() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("111222333444555666777888999");
    t.assert_cursor_at(2, 2);
    t.assert_lines_are(&["777", "888", "999"]);
    t.assert_history_starts_with(&["666", "555"]);

    t.resize(3, 2);
    t.assert_history_starts_with(&["777", "666", "555"]);

    t.resize(3, 3);
    t.assert_history_starts_with(&["666", "555"]);
}

#[test]
fn history_with_scroll_region() {
    // "CSI P_s ; P_s r" - set Scrolling Region [top;bottom] (DECSTBM).
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("111222333444");
    t.assert_lines_are(&["111", "222", "333", "444"]);
    t.enter_string("\u{001B}[2;3r");
    // NOTE: "DECSTBM moves the cursor to column 1, line 1 of the page."
    t.assert_cursor_at(0, 0);
    t.enter_string("\nCDEFGH");
    t.assert_lines_are(&["111", "CDE", "FGH", "444"]);
    t.enter_string("IJK");
    t.assert_lines_are(&["111", "FGH", "IJK", "444"]);
    t.assert_history_starts_with(&["CDE"]);
    t.enter_string("LMN");
    t.assert_lines_are(&["111", "IJK", "LMN", "444"]);
    t.assert_history_starts_with(&["FGH", "CDE"]);
}

/// The mark of an overwritten letter stays, and then belongs to the wide character. What
/// is written next has to go behind it.
#[test]
fn wide_character_over_a_letter_with_a_mark() {
    let mut terminal = TerminalTestCase::with_terminal_sized(5, 2);
    terminal.enter_string("ab\u{301}cde\r漢xyz");
    terminal.assert_line_is(0, "漢\u{301}xyz");
}
