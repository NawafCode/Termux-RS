//! Port of `ScrollRegionTest.java` and `RectangularAreasTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::screen::text_style;

#[test]
fn scroll_region_top() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("111222333444");
    t.assert_lines_are(&["111", "222", "333", "444"]);
    t.enter_string("\u{001B}[2r").assert_cursor_at(0, 0);
    t.enter_string("\r\n\r\n\r\n\r\nCDEFGH");
    t.assert_lines_are(&["111", "444", "CDE", "FGH"]);
    t.assert_history_starts_with(&["333"]);
    t.enter_string("IJK");
    t.assert_lines_are(&["111", "CDE", "FGH", "IJK"]);
    t.assert_history_starts_with(&["444"]);
    // Reset scroll region and enter line:
    t.enter_string("\u{001B}[r")
        .enter_string("\r\n\r\n\r\n")
        .enter_string("LMNOPQ");
    t.assert_lines_are(&["CDE", "FGH", "LMN", "OPQ"]);
}

#[test]
fn scroll_region_bottom() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("111222333444");
    t.assert_lines_are(&["111", "222", "333", "444"]);
    t.enter_string("\u{001B}[1;3r").assert_cursor_at(0, 0);
    t.enter_string("\r\n\r\nCDEFGH");
    t.assert_lines_are(&["222", "CDE", "FGH", "444"]);
    t.assert_history_starts_with(&["111"]);
    // Reset scroll region and enter line:
    t.enter_string("\u{001B}[r")
        .enter_string("\r\n\r\n\r\n")
        .enter_string("IJKLMN");
    t.assert_lines_are(&["CDE", "FGH", "IJK", "LMN"]);
}

#[test]
fn scroll_region_reset_with_origin_mode() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("111222333444");
    t.assert_lines_are(&["111", "222", "333", "444"]);
    // "\033[?6h" sets origin mode, so that the later DECSTBM resets cursor to
    // below margin:
    t.enter_string("\u{001B}[?6h\u{001B}[2r")
        .assert_cursor_at(1, 0);
}

#[test]
fn scroll_region_left() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?69h\u{001B}[2sABCDEFG");
    t.assert_lines_are(&["ABC", " DE", " FG"]);
    t.enter_string("HI");
    t.assert_lines_are(&["ADE", " FG", " HI"]);
    t.enter_string("JK");
    t.assert_lines_are(&["AFG", " HI", " JK"]);
    t.enter_string("\n");
    t.assert_lines_are(&["AHI", " JK", "   "]);
}

#[test]
fn scroll_region_right() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("YYY\u{001B}[?69h\u{001B}[1;2sABCDEF");
    t.assert_lines_are(&["ABY", "CD ", "EF "]);
    t.enter_string("GH");
    t.assert_lines_are(&["CDY", "EF ", "GH "]);
    t.enter_string("IJ");
    t.assert_lines_are(&["EFY", "GH ", "IJ "]);
    t.enter_string("\n");
    t.assert_lines_are(&["GHY", "IJ ", "   "]);
}

#[test]
fn scroll_region_on_all_sides() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("ABCDEFGHIJKLMNOP");
    t.assert_lines_are(&["ABCD", "EFGH", "IJKL", "MNOP"]);
    // http://www.vt100.net/docs/vt510-rm/DECOM
    t.enter_string("\u{001B}[?6h\u{001B}[2;3r")
        .assert_cursor_at(1, 0);
    t.enter_string("\u{001B}[?69h\u{001B}[2;3s")
        .assert_cursor_at(1, 1);
    t.enter_string("QRST");
    t.assert_lines_are(&["ABCD", "EQRH", "ISTL", "MNOP"]);
    t.enter_string("UV");
    t.assert_lines_are(&["ABCD", "ESTH", "IUVL", "MNOP"]);
}

#[test]
fn deccolm_resets_scroll_margin() {
    // DECCOLM has the important side effect to clear scroll margins, which
    // is useful for e.g. the "reset" utility to clear scroll margins.
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("111222333444");
    t.assert_lines_are(&["111", "222", "333", "444"]);
    t.enter_string("\u{001B}[2r\u{001B}[?3h\r\nABCDEFGHIJKL");
    t.assert_lines_are(&["ABC", "DEF", "GHI", "JKL"]);
}

#[test]
fn scroll_outside_vertical_region() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 4);
    t.enter_string("\u{001B}[0;2rhi\u{001B}[4;0Hyou");
    t.assert_lines_are(&["hi ", "   ", "   ", "you"]);
}

#[test]
fn nel_respects_left_margin() {
    // The NEL (ESC E) sequence moves cursor to first position on next line,
    // where first position depends on origin mode and margin.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?69h\u{001B}[2sABC\u{001B}ED");
    t.assert_lines_are(&["ABC", "D  ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?69h\u{001B}[2sABC\u{001B}[?6h\u{001B}ED");
    t.assert_lines_are(&["ABC", " D ", "   "]);
}

#[test]
fn ri_respects_left_margin() {
    // Reverse Index (RI), ESC M, should respect horizontal margins:
    let mut t = TerminalTestCase::with_terminal_sized(4, 3);
    t.enter_string("ABCD\u{001B}[?69h\u{001B}[2;3s\u{001B}[?6h\u{001B}M");
    t.assert_lines_are(&["A  D", " BC ", "    "]);
}

#[test]
fn sd_respects_left_margin() {
    // Scroll Down (SD), CSI N T, should respect horizontal margins:
    let mut t = TerminalTestCase::with_terminal_sized(4, 3);
    t.enter_string("ABCD\u{001B}[?69h\u{001B}[2;3s\u{001B}[?6h\u{001B}[2T");
    t.assert_lines_are(&["A  D", "    ", " BC "]);
}

#[test]
fn backward_index() {
    // vttest "Menu 11.3.2: VT420 Cursor-Movement Test", test 7.
    // Without margins:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEF\u{001B}6H");
    t.assert_lines_are(&["ABC", "DHF", "   "]);
    t.enter_string("\u{001B}6\u{001B}6I");
    t.assert_lines_are(&["ABC", "IHF", "   "]);
    t.enter_string("\u{001B}6\u{001B}6");
    t.assert_lines_are(&[" AB", " IH", "   "]);
    // With left margin:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?69h\u{001B}[2sABCDEF\u{001B}6\u{001B}6");
    t.assert_lines_are(&["A B", "  D", "  F"]);
}

#[test]
fn forward_index() {
    // vttest "Menu 11.3.2: VT420 Cursor-Movement Test", test 8.
    // Without margins:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCD\u{001B}9E");
    t.assert_lines_are(&["ABC", "D E", "   "]);
    t.enter_string("\u{001B}9");
    t.assert_lines_are(&["BC ", " E ", "   "]);
    // With right margin:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?69h\u{001B}[0;2sABCD\u{001B}9");
    t.assert_lines_are(&["B  ", "D  ", "   "]);
}

#[test]
fn scroll_down_with_scroll_region() {
    let mut t = TerminalTestCase::with_terminal_sized(2, 5);
    t.enter_string("1\r\n2\r\n3\r\n4\r\n5");
    t.assert_lines_are(&["1 ", "2 ", "3 ", "4 ", "5 "]);
    t.enter_string("\u{001B}[3r").enter_string("\u{001B}[2T");
    t.assert_lines_are(&["1 ", "2 ", "  ", "  ", "3 "]);
}

#[test]
fn scroll_down_below_scroll_region() {
    let mut t = TerminalTestCase::with_terminal_sized(2, 5);
    t.enter_string("1\r\n2\r\n3\r\n4\r\n5");
    t.assert_lines_are(&["1 ", "2 ", "3 ", "4 ", "5 "]);
    t.enter_string("\u{001B}[1;3r"); // DECSTBM margins.
    t.enter_string("\u{001B}[4;1H"); // Place cursor just below bottom margin.
    t.enter_string("QQ\r\nRR\r\n\r\n\r\nYY");
    t.assert_lines_are(&["1 ", "2 ", "3 ", "QQ", "YY"]);
}

/// See https://github.com/termux/termux-app/issues/1340
#[test]
fn scroll_region_does_not_limit_cursor_movement() {
    let mut t = TerminalTestCase::with_terminal_sized(6, 4);
    t.enter_string("\u{001B}[4;7r\u{001B}[3;1Haaa\u{001B}[Axxx");
    t.assert_lines_are(&["      ", "   xxx", "aaa   ", "      "]);

    let mut t = TerminalTestCase::with_terminal_sized(6, 4);
    t.enter_string("\u{001B}[1;3r\u{001B}[3;1Haaa\u{001B}[Bxxx");
    t.assert_lines_are(&["      ", "      ", "aaa   ", "   xxx"]);
}

/// See https://github.com/termux/termux-packages/issues/12556
#[test]
fn clearing_when_scrolling_with_margins() {
    let new_foreground = 2;
    let new_background = 3;
    let size = 3;
    let mut t = TerminalTestCase::with_terminal_sized(size, size);
    // Enable horizontal margin and set left margin to 1:
    t.enter_string("\u{001B}[?69h\u{001B}[2s");
    // Set foreground and background color:
    t.enter_string(&format!(
        "\u{001B}[{};{}m",
        30 + new_foreground,
        40 + new_background
    ));
    // Enter newlines to scroll down:
    t.enter_string("\r\n\r\n\r\n\r\n\r\n");
    for row in 0..size {
        for col in 0..size {
            // The first column (outside of the scrolling area, due to us
            // setting a left scroll margin of 1) should be unmodified, the
            // others should use the current style:
            let expected_foreground = if col == 0 {
                text_style::COLOR_INDEX_FOREGROUND
            } else {
                new_foreground
            };
            let expected_background = if col == 0 {
                text_style::COLOR_INDEX_BACKGROUND
            } else {
                new_background
            };
            t.assert_foreground_color_at(row, col as usize, expected_foreground);
            t.assert_background_color_at(row, col as usize, expected_background);
        }
    }
}

/// http://www.vt100.net/docs/vt510-rm/DECFRA
#[test]
fn fill_rectangular_area() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88$x")
        .assert_lines_are(&["XXX", "XXX", "XXX"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88;1;1;2;10$x")
        .assert_lines_are(&["XXX", "XXX", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88;2;1;3;10$x")
        .assert_lines_are(&["   ", "XXX", "XXX"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88;1;1;100;1$x")
        .assert_lines_are(&["X  ", "X  ", "X  "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88;1;1;100;2$x")
        .assert_lines_are(&["XX ", "XX ", "XX "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[88;100;1;100;2$x")
        .assert_lines_are(&["   ", "   ", "   "]);
}

/// http://www.vt100.net/docs/vt510-rm/DECERA
#[test]
fn erase_rectangular_area() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[$z")
        .assert_lines_are(&["   ", "   ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;2;10$z")
        .assert_lines_are(&["   ", "   ", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[2;1;3;10$z")
        .assert_lines_are(&["ABC", "   ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;100;1$z")
        .assert_lines_are(&[" BC", " EF", " HI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;100;2$z")
        .assert_lines_are(&["  C", "  F", "  I"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[100;1;100;2$z")
        .assert_lines_are(&["ABC", "DEF", "GHI"]);

    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("A\u{001B}[$zBC")
        .assert_lines_are(&[" BC", "   ", "   "]);
}

/// http://www.vt100.net/docs/vt510-rm/DECSED
#[test]
fn selective_erase_in_display() {
    // CSI 1"q enables protection, CSI 0"q disables it.
    // CSI ?0,1,2 J erases (0=cursor to end, 1=start to cursor, 2=complete
    // display).
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[?2J")
        .assert_lines_are(&["   ", "   ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABC\u{001B}[1\"qDE\u{001B}[0\"qFGHI\u{001B}[?2J")
        .assert_lines_are(&["   ", "DE ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[1\"qABCDE\u{001B}[0\"qFGHI\u{001B}[?2J")
        .assert_lines_are(&["ABC", "DE ", "   "]);
}

/// http://vt100.net/docs/vt510-rm/DECSEL
#[test]
fn selective_erase_in_line() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[?2K")
        .assert_lines_are(&["ABC", "DEF", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDE\u{001B}[?0KFGHI")
        .assert_lines_are(&["ABC", "DEF", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDE\u{001B}[?1KFGHI")
        .assert_lines_are(&["ABC", "  F", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDE\u{001B}[?2KFGHI")
        .assert_lines_are(&["ABC", "  F", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[2;2H\u{001B}[?0K")
        .assert_lines_are(&["ABC", "D  ", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABC\u{001B}[1\"qD\u{001B}[0\"qE\u{001B}[?2KFGHI")
        .assert_lines_are(&["ABC", "D F", "GHI"]);
}

/// http://www.vt100.net/docs/vt510-rm/DECSERA
#[test]
fn selective_erase_in_rectangle() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[${")
        .assert_lines_are(&["   ", "   ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;2;10${")
        .assert_lines_are(&["   ", "   ", "GHI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[2;1;3;10${")
        .assert_lines_are(&["ABC", "   ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;100;1${")
        .assert_lines_are(&[" BC", " EF", " HI"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;100;2${")
        .assert_lines_are(&["  C", "  F", "  I"]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[100;1;100;2${")
        .assert_lines_are(&["ABC", "DEF", "GHI"]);

    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCD\u{001B}[1\"qE\u{001B}[0\"qFGHI\u{001B}[${")
        .assert_lines_are(&["   ", " E ", "   "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCD\u{001B}[1\"qE\u{001B}[0\"qFGHI\u{001B}[1;1;2;10${")
        .assert_lines_are(&["   ", " E ", "GHI"]);
}

/// http://vt100.net/docs/vt510-rm/DECCRA
#[test]
fn rectangular_copy() {
    let mut t = TerminalTestCase::with_terminal_sized(7, 3);
    t.enter_string("ABC\r\nDEF\r\nGHI\u{001B}[1;1;2;2;1;2;5;1$v")
        .assert_lines_are(&["ABC    ", "DEF AB ", "GHI DE "]);
    let mut t = TerminalTestCase::with_terminal_sized(7, 3);
    t.enter_string("ABC\r\nDEF\r\nGHI\u{001B}[1;1;3;3;1;1;4;1$v")
        .assert_lines_are(&["ABCABC ", "DEFDEF ", "GHIGHI "]);
    let mut t = TerminalTestCase::with_terminal_sized(7, 3);
    t.enter_string("ABC\r\nDEF\r\nGHI\u{001B}[1;1;3;3;1;1;3;1$v")
        .assert_lines_are(&["ABABC  ", "DEDEF  ", "GHGHI  "]);
    let mut t = TerminalTestCase::with_terminal_sized(7, 3);
    t.enter_string("   ABC\r\n   DEF\r\n   GHI\u{001B}[1;4;3;6;1;1;1;1$v")
        .assert_lines_are(&["ABCABC ", "DEFDEF ", "GHIGHI "]);
    let mut t = TerminalTestCase::with_terminal_sized(7, 3);
    t.enter_string("   ABC\r\n   DEF\r\n   GHI\u{001B}[1;4;3;6;1;1;2;1$v")
        .assert_lines_are(&[" ABCBC ", " DEFEF ", " GHIHI "]);
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABC\r\nDEF\r\nGHI\u{001B}[1;1;2;2;1;2;2;1$v")
        .assert_lines_are(&["ABC", "DAB", "GDE"]);

    // Enable origin mode (DECOM) and left/right margin (DECLRMM), and set
    // margins with DECSLRM.
    let mut t = TerminalTestCase::with_terminal_sized(5, 5);
    t.enter_string("\u{001B}[?6h\u{001B}[?69h\u{001B}[2;4s");
    t.enter_string("ABCDEFGHIJK");
    t.assert_lines_are(&[" ABC ", " DEF ", " GHI ", " JK  ", "     "]);
    t.enter_string("\u{001B}[1;1;2;2;1;2;2;1$v");
    t.assert_lines_are(&[" ABC ", " DAB ", " GDE ", " JK  ", "     "]);
}

/// http://vt100.net/docs/vt510-rm/DECCARA
#[test]
fn change_attributes_in_rectangular_area() {
    let b = text_style::CHARACTER_ATTRIBUTE_BOLD;
    // CSI TOP;LEFT;BOTTOM;RIGHT;ATTRIBUTES $r.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;2;2;1$r");
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, b, b], &[b, b, 0], &[0, 0, 0]]);

    // Now with DECSACE ("CSI 2*x") specifying rectangle:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[2*xABCDEFGHI\u{001B}[1;1;2;2;1$r");
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, b, 0], &[b, b, 0], &[0, 0, 0]]);
}

/// http://vt100.net/docs/vt510-rm/DECCARA
#[test]
fn reverse_attributes_in_rectangular_area() {
    let b = text_style::CHARACTER_ATTRIBUTE_BOLD;
    let u = text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
    let bu = text_style::CHARACTER_ATTRIBUTE_BOLD | text_style::CHARACTER_ATTRIBUTE_UNDERLINE;
    // CSI TOP;LEFT;BOTTOM;RIGHT;ATTRIBUTES $t.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABCDEFGHI\u{001B}[1;1;2;2;1$t");
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, b, b], &[b, b, 0], &[0, 0, 0]]);

    // Now with DECSACE ("CSI 2*x") specifying rectangle:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[2*xABCDEFGHI\u{001B}[1;1;2;2;1$t");
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, b, 0], &[b, b, 0], &[0, 0, 0]]);

    // Check reversal by initially bolding the B:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[2*xA\u{001B}[1mB\u{001B}[0mCDEFGHI\u{001B}[1;1;2;2;1$t");
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, 0, 0], &[b, b, 0], &[0, 0, 0]]);

    // Check reversal by initially underlining A, bolding B, then reversing
    // both bold and underline:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string(
        "\u{001B}[2*x\u{001B}[4mA\u{001B}[0m\u{001B}[1mB\u{001B}[0mCDEFGHI\u{001B}[1;1;2;2;1;4$t",
    );
    t.assert_lines_are(&["ABC", "DEF", "GHI"]);
    t.assert_effect_attributes_set(&[&[b, u, 0], &[bu, bu, 0], &[0, 0, 0]]);
}
