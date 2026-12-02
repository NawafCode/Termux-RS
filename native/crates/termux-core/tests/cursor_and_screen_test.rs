//! Port of `CursorAndScreenTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::screen::text_style;

#[test]
fn delete_lines_keeps_styles() {
    let cols = 5;
    let rows = 5;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    for row in 0..5 {
        for col in 0..5 {
            // Foreground color to col, background to row:
            t.enter_string(&format!("\u{001B}[38;5;{col}m"));
            t.enter_string(&format!("\u{001B}[48;5;{row}m"));
            t.enter_string(&String::from(
                char::from_u32('A' as u32 + col as u32 + row as u32 * 5).unwrap(),
            ));
        }
    }
    t.assert_lines_are(&["ABCDE", "FGHIJ", "KLMNO", "PQRST", "UVWXY"]);
    for row in 0..5 {
        for col in 0..5 {
            let s = t.get_style_at(row, col as usize);
            assert_eq!(col, text_style::decode_fore_color(s));
            assert_eq!(row, text_style::decode_back_color(s));
        }
    }
    // "${CSI}H" - place cursor at 1,1, then "${CSI}2M" to delete two lines.
    t.enter_string("\u{001B}[H\u{001B}[2M");
    t.assert_lines_are(&["KLMNO", "PQRST", "UVWXY", "     ", "     "]);
    for row in 0..3 {
        for col in 0..5 {
            let s = t.get_style_at(row, col as usize);
            assert_eq!(col, text_style::decode_fore_color(s));
            assert_eq!(row + 2, text_style::decode_back_color(s));
        }
    }
    // Set default fg and background for the new blank lines:
    t.enter_string("\u{001B}[38;5;98m");
    t.enter_string("\u{001B}[48;5;99m");
    // "${CSI}B" to go down one line, then "${CSI}2L" to insert two lines:
    t.enter_string("\u{001B}[B\u{001B}[2L");
    t.assert_lines_are(&["KLMNO", "     ", "     ", "PQRST", "UVWXY"]);
    for row in 0..5 {
        for col in 0..5 {
            let wanted_foreground = if row == 1 || row == 2 { 98 } else { col };
            let wanted_background = if row == 1 || row == 2 {
                99
            } else if row == 0 {
                2
            } else {
                row
            };
            let s = t.get_style_at(row, col as usize);
            assert_eq!(wanted_foreground, text_style::decode_fore_color(s));
            assert_eq!(wanted_background, text_style::decode_back_color(s));
        }
    }
}

#[test]
fn delete_characters() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce").assert_lines_are(&["枝ce ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("a枝ce")
        .assert_lines_are(&["a枝ce", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[P")
        .assert_lines_are(&["ice  ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[2P")
        .assert_lines_are(&["ce   ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[2G\u{001B}[2P")
        .assert_lines_are(&["ne   ", "     "]);
    // "${CSI}${n}P, the delete characters (DCH) sequence should cap
    // characters to delete.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[99P")
        .assert_lines_are(&["     ", "     "]);
    // With combining char U+0302.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[G\u{001B}[2P")
        .assert_lines_are(&["ce   ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[G\u{001B}[P")
        .assert_lines_are(&["ice  ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[2G\u{001B}[2P")
        .assert_lines_are(&["n\u{0302}e   ", "     "]);
    // With wide 枝 char, checking that putting char at part replaces other
    // with whitespace:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[Ga")
        .assert_lines_are(&["a ce ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[2Ga")
        .assert_lines_are(&[" ace ", "     "]);
    // With wide 枝 char, deleting either part replaces other with whitespace:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[G\u{001B}[P")
        .assert_lines_are(&[" ce  ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[2G\u{001B}[P")
        .assert_lines_are(&[" ce  ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[2G\u{001B}[2P")
        .assert_lines_are(&[" e   ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("枝ce")
        .enter_string("\u{001B}[G\u{001B}[2P")
        .assert_lines_are(&["ce   ", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("a枝ce")
        .enter_string("\u{001B}[G\u{001B}[P")
        .assert_lines_are(&["枝ce ", "     "]);
}

#[test]
fn insert_mode() {
    // "${CSI}4h" enables insert mode.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[4hA")
        .assert_lines_are(&["Anice", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[2G\u{001B}[4hA")
        .assert_lines_are(&["nAice", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[4hABC")
        .assert_lines_are(&["ABCni", "     "]);
    // With combining char U+0302.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[G\u{001B}[4hA")
        .assert_lines_are(&["An\u{0302}ice", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[G\u{001B}[4hAB")
        .assert_lines_are(&["ABn\u{0302}ic", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ic\u{0302}e")
        .enter_string("\u{001B}[2G\u{001B}[4hA")
        .assert_lines_are(&["n\u{0302}Aic\u{0302}e", "     "]);
    // ... but without insert mode, combining char should be overwritten:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}ice")
        .enter_string("\u{001B}[GA")
        .assert_lines_are(&["Aice ", "     "]);
    // ... also with two combining:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}\u{0302}i\u{0302}ce")
        .enter_string("\u{001B}[GA")
        .assert_lines_are(&["Ai\u{0302}ce ", "     "]);
    // ... and in last column:
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n\u{0302}\u{0302}ice!\u{0302}")
        .enter_string("\u{001B}[5GA")
        .assert_lines_are(&["n\u{0302}\u{0302}iceA", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nic\u{0302}e!\u{0302}")
        .enter_string("\u{001B}[4G枝")
        .assert_lines_are(&["nic\u{0302}枝", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nic枝\u{0302}")
        .enter_string("\u{001B}[3GA")
        .assert_lines_are(&["niA枝\u{0302}", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nic枝\u{0302}")
        .enter_string("\u{001B}[3GA")
        .assert_lines_are(&["niA枝\u{0302}", "     "]);
    // With wide 枝 char.
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[G\u{001B}[4h枝")
        .assert_lines_are(&["枝nic", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("nice")
        .enter_string("\u{001B}[2G\u{001B}[4h枝")
        .assert_lines_are(&["n枝ic", "     "]);
    let mut t = TerminalTestCase::with_terminal_sized(5, 2);
    t.enter_string("n枝ce")
        .enter_string("\u{001B}[G\u{001B}[4ha")
        .assert_lines_are(&["an枝c", "     "]);
}

/// HPA—Horizontal Position Absolute (http://www.vt100.net/docs/vt510-rm/HPA)
#[test]
fn cursor_horizontal_position_absolute() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("ABC\u{001B}[`").assert_cursor_at(0, 0);
    t.enter_string("\u{001B}[1`").assert_cursor_at(0, 0);
    t.enter_string("\u{001B}[2`").assert_cursor_at(0, 1);
    t.enter_string("\r\n\u{001B}[3`").assert_cursor_at(1, 2);
    t.enter_string("\u{001B}[22`").assert_cursor_at(1, 3);
    // Enable and configure right and left margins, first without origin mode:
    t.enter_string("\u{001B}[?69h\u{001B}[2;3s\u{001B}[`")
        .assert_cursor_at(0, 0);
    t.enter_string("\u{001B}[22`").assert_cursor_at(0, 3);
    // .. now with origin mode:
    t.enter_string("\u{001B}[?6h\u{001B}[`")
        .assert_cursor_at(0, 1);
    t.enter_string("\u{001B}[22`").assert_cursor_at(0, 2);
}

#[test]
fn cursor_forward() {
    // "${CSI}${N:=1}C" moves cursor forward N columns:
    let mut t = TerminalTestCase::with_terminal_sized(6, 2);
    t.enter_string("A\u{001B}[CB\u{001B}[2CC")
        .assert_lines_are(&["A B  C", "      "]);
    // If an attempt is made to move the cursor to the right of the right
    // margin, the cursor stops at the right margin:
    let mut t = TerminalTestCase::with_terminal_sized(6, 2);
    t.enter_string("A\u{001B}[44CB")
        .assert_lines_are(&["A    B", "      "]);
    // Enable right margin and verify that CUF ends at the set right margin:
    let mut t = TerminalTestCase::with_terminal_sized(6, 2);
    t.enter_string("\u{001B}[?69h\u{001B}[1;3s\u{001B}[44CAB")
        .assert_lines_are(&["  A   ", "B     "]);
}

#[test]
fn cursor_back() {
    // "${CSI}${N:=1}D" moves cursor back N columns:
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("A\u{001B}[DB")
        .assert_lines_are(&["B  ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("AB\u{001B}[2DC")
        .assert_lines_are(&["CB ", "   "]);
    // If an attempt is made to move the cursor to the left of the left
    // margin, the cursor stops at the left margin:
    let mut t = TerminalTestCase::with_terminal_sized(3, 2);
    t.enter_string("AB\u{001B}[44DC")
        .assert_lines_are(&["CB ", "   "]);
    // Enable left margin and verify that CUB ends at the set left margin:
    let mut t = TerminalTestCase::with_terminal_sized(6, 2);
    t.enter_string("ABCD\u{001B}[?69h\u{001B}[2;6s\u{001B}[44DE")
        .assert_lines_are(&["AECD  ", "      "]);
}

#[test]
fn cursor_up() {
    // "${CSI}${N:=1}A" moves cursor up N rows:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFG\u{001B}[AH")
        .assert_lines_are(&["ABC", "DHF", "G  "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFG\u{001B}[2AH")
        .assert_lines_are(&["AHC", "DEF", "G  "]);
    // If an attempt is made to move the cursor above the top margin, the
    // cursor stops at the top margin:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFG\u{001B}[44AH")
        .assert_lines_are(&["AHC", "DEF", "G  "]);
}

#[test]
fn cursor_down() {
    // "${CSI}${N:=1}B" moves cursor down N rows:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("AB\u{001B}[BC")
        .assert_lines_are(&["AB ", "  C", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("AB\u{001B}[2BC")
        .assert_lines_are(&["AB ", "   ", "  C"]);
    // If an attempt is made to move the cursor below the bottom margin, the
    // cursor stops at the bottom margin:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("AB\u{001B}[44BC")
        .assert_lines_are(&["AB ", "   ", "  C"]);
}

#[test]
fn report_cursor_position() {
    let mut t = TerminalTestCase::with_terminal_sized(10, 10);
    for i in 0..10 {
        for j in 0..10 {
            t.enter_string(&format!("\u{001B}[{};{}H", i + 1, j + 1)); // CUP cursor position.
            t.assert_cursor_at(i, j);
            // Device Status Report (DSR):
            t.assert_entering_string_gives_response(
                "\u{001B}[6n",
                &format!("\u{001B}[{};{}R", i + 1, j + 1),
            );
            // DECXCPR — Extended Cursor Position. Note that
            // http://www.vt100.net/docs/vt510-rm/DECXCPR says the response
            // is "${CSI}${LINE};${COLUMN};${PAGE}R" while xterm drops the
            // question mark. Expect xterm behaviour here.
            t.assert_entering_string_gives_response(
                "\u{001B}[?6n",
                &format!("\u{001B}[?{};{};1R", i + 1, j + 1),
            );
        }
    }
}

/// Test interactions between the cursor overflow bit and various escape
/// sequences.
///
/// Adapted from hterm:
/// https://chromium.googlesource.com/chromiumos/platform/assets/+/2337afa5c063127d5ce40ec7fec9b602d096df86%5E%21/#F2
#[test]
fn clearing_of_autowrap() {
    let mut t = TerminalTestCase::with_terminal_sized(15, 6);

    // Fill a row with the last hyphen wrong, then run a command that
    // modifies the screen, then add a hyphen. The wrap bit should be
    // cleared, so the extra hyphen can fix the row.
    t.enter_string("-----  1  ----X");
    t.enter_string("\u{001B}[K-"); // EL

    t.enter_string("-----  2  ----X");
    t.enter_string("\u{001B}[J-"); // ED

    t.enter_string("-----  3  ----X");
    t.enter_string("\u{001B}[@-"); // ICH

    t.enter_string("-----  4  ----X");
    t.enter_string("\u{001B}[P-"); // DCH

    t.enter_string("-----  5  ----X");
    t.enter_string("\u{001B}[X-"); // ECH

    // DL will delete the entire line but clear the wrap bit, so we
    // expect a hyphen at the end and nothing else.
    t.enter_string("XXXXXXXXXXXXXXX");
    t.enter_string("\u{001B}[M-"); // DL

    t.assert_lines_are(&[
        "-----  1  -----",
        "-----  2  -----",
        "-----  3  -----",
        "-----  4  -----",
        "-----  5  -----",
        "              -",
    ]);
}

#[test]
fn backspace_across_wrapped_lines() {
    // Backspace should not go to previous line if not auto-wrapped:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("hi\r\n\u{0008}\u{0008}you")
        .assert_lines_are(&["hi ", "you", "   "]);
    // Backspace should go to previous line if auto-wrapped:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("hi y")
        .assert_lines_are(&["hi ", "y  ", "   "]);
    t.enter_string("\u{0008}\u{0008}#")
        .assert_lines_are(&["hi#", "y  ", "   "]);
    // Initial backspace should do nothing:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{0008}\u{0008}\u{0008}\u{0008}hi")
        .assert_lines_are(&["hi ", "   ", "   "]);
}

#[test]
fn cursor_save_restore_location() {
    // DEC save/restore
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("t\u{001B}7est\r\nme\u{001B}8ry ")
        .assert_lines_are(&["try ", "me  "]);
    // ANSI.SYS save/restore
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("t\u{001B}[sest\r\nme\u{001B}[ury ")
        .assert_lines_are(&["try ", "me  "]);
    // Alternate screen enter/exit
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("t\u{001B}[?1049h\u{001B}[Hest\r\nme")
        .assert_lines_are(&["est ", "me  "]);
    t.enter_string("\u{001B}[?1049lry")
        .assert_lines_are(&["try ", "    "]);
}

#[test]
fn cursor_save_restore_text_style() {
    // DEC save/restore
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("\u{001B}[31;42;4m..\u{001B}7\u{001B}[36;47;24m\u{001B}8..");
    let s = t.get_style_at(0, 3);
    assert_eq!(1, text_style::decode_fore_color(s));
    assert_eq!(2, text_style::decode_back_color(s));
    assert_eq!(
        text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
        text_style::decode_effect(s)
    );

    // ANSI.SYS save/restore
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("\u{001B}[31;42;4m..\u{001B}[s\u{001B}[36;47;24m\u{001B}[u..");
    let s = t.get_style_at(0, 3);
    assert_eq!(1, text_style::decode_fore_color(s));
    assert_eq!(2, text_style::decode_back_color(s));
    assert_eq!(
        text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
        text_style::decode_effect(s)
    );

    // Alternate screen enter/exit
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("\u{001B}[31;42;4m..\u{001B}[?1049h\u{001B}[H\u{001B}[36;47;24m.");
    let s = t.get_style_at(0, 0);
    assert_eq!(6, text_style::decode_fore_color(s));
    assert_eq!(7, text_style::decode_back_color(s));
    assert_eq!(0, text_style::decode_effect(s));
    t.enter_string("\u{001B}[?1049l..");
    let s = t.get_style_at(0, 3);
    assert_eq!(1, text_style::decode_fore_color(s));
    assert_eq!(2, text_style::decode_back_color(s));
    assert_eq!(
        text_style::CHARACTER_ATTRIBUTE_UNDERLINE,
        text_style::decode_effect(s)
    );
}
