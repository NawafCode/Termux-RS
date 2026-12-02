//! Port of `ResizeTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::screen::{text_style, TerminalBuffer};

#[test]
fn horizontal_resize_allocates_only_used_rows_with_current_style() {
    let mut screen = TerminalBuffer::new(80, 10000, 24);
    let style = text_style::encode(119, 129, 0);
    let mut cursor = [0, 0];
    screen.resize(100, 24, 10000, &mut cursor, style, false);
    let allocated = screen.allocated_rows();
    assert_eq!(24, allocated);
    for row in 1..24 {
        for col in 0..100 {
            assert_eq!(style, screen.get_style_at(row, col));
        }
    }
    for _ in 0..30 {
        screen.scroll_down_one_line(0, 24, style);
    }
    assert_eq!(30, screen.active_transcript_rows());
    assert_eq!(style, screen.get_style_at(23, 99));
    let mut cursor = [0, 23];
    screen.resize(60, 24, 10000, &mut cursor, style, false);
    assert_eq!(style, screen.get_style_at(23, 59));
}

#[test]
fn resize_when_has_history() {
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, 3);
    t.enter_string("111222333444555666777888999")
        .assert_cursor_at(2, 2)
        .assert_lines_are(&["777", "888", "999"]);
    t.resize(cols, 5)
        .assert_cursor_at(4, 2)
        .assert_lines_are(&["555", "666", "777", "888", "999"]);
    t.resize(cols, 3)
        .assert_cursor_at(2, 2)
        .assert_lines_are(&["777", "888", "999"]);
}

#[test]
fn resize_when_in_alt_buffer() {
    let rows = 3;
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("a\r\ndef$")
        .assert_lines_are(&["a  ", "def", "$  "])
        .assert_cursor_at(2, 1);

    // Resize and back again while in main buffer:
    t.resize(cols, 5)
        .assert_lines_are(&["a  ", "def", "$  ", "   ", "   "])
        .assert_cursor_at(2, 1);
    t.resize(cols, rows)
        .assert_lines_are(&["a  ", "def", "$  "])
        .assert_cursor_at(2, 1);

    // Switch to alt buffer:
    t.enter_string("\u{001B}[?1049h")
        .assert_lines_are(&["   ", "   ", "   "])
        .assert_cursor_at(2, 1);
    t.enter_string("h")
        .assert_lines_are(&["   ", "   ", " h "])
        .assert_cursor_at(2, 2);

    t.resize(cols, 5).resize(cols, rows);

    // Switch from alt buffer:
    t.enter_string("\u{001B}[?1049l")
        .assert_lines_are(&["a  ", "def", "$  "])
        .assert_cursor_at(2, 1);
}

#[test]
fn shrinking_in_alt_buffer() {
    let rows = 5;
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("A\r\nB\r\nC\r\nD\r\nE")
        .assert_lines_are(&["A  ", "B  ", "C  ", "D  ", "E  "]);
    t.enter_string("\u{001B}[?1049h")
        .assert_lines_are(&["   ", "   ", "   ", "   ", "   "]);
    t.resize(3, 3).enter_string("\u{001B}[?1049lF");
    t.assert_lines_are(&["C  ", "D  ", "EF "]);
}

#[test]
fn resize_after_newline_when_in_alt_buffer() {
    let rows = 3;
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("a\r\nb\r\nc\r\nd\r\ne\r\nf\r\n")
        .assert_lines_are(&["e  ", "f  ", "   "])
        .assert_cursor_at(2, 0);
    t.assert_line_wraps(&[false, false, false]);

    // Switch to alt buffer:
    t.enter_string("\u{001B}[?1049h")
        .assert_lines_are(&["   ", "   ", "   "])
        .assert_cursor_at(2, 0);
    t.enter_string("h")
        .assert_lines_are(&["   ", "   ", "h  "])
        .assert_cursor_at(2, 1);

    // Grow by two rows:
    t.resize(cols, 5)
        .assert_lines_are(&["   ", "   ", "h  ", "   ", "   "])
        .assert_cursor_at(2, 1);
    t.resize(cols, rows)
        .assert_lines_are(&["   ", "   ", "h  "])
        .assert_cursor_at(2, 1);

    // Switch from alt buffer:
    t.enter_string("\u{001B}[?1049l")
        .assert_lines_are(&["e  ", "f  ", "   "])
        .assert_cursor_at(2, 0);
}

#[test]
fn resize_after_history_wraparound() {
    let rows = 3;
    let cols = 10;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    for i in 0..1000 {
        let s = i.to_string();
        let mut line = s.clone();
        while line.chars().count() < cols as usize {
            line.push(' ');
        }
        t.enter_string(&s);
        if i > rows {
            t.assert_line_is(rows - 1, &line);
        }
        t.enter_string("\r\n");
    }
    t.assert_lines_are(&["998       ", "999       ", "          "]);
    t.resize(cols, 2)
        .assert_lines_are(&["999       ", "          "]);
    t.resize(cols, 5).assert_lines_are(&[
        "996       ",
        "997       ",
        "998       ",
        "999       ",
        "          ",
    ]);
    t.resize(cols, rows)
        .assert_lines_are(&["998       ", "999       ", "          "]);
}

#[test]
fn vertical_resize() {
    let rows = 5;
    let cols = 3;

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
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
    t.enter_string("11\r\n22");
    t.assert_lines_are(&["11 ", "22 ", "   ", "   ", "   "]);
    t.assert_line_wraps(&[false, false, false, false, false]);
    t.resize(cols, rows - 2)
        .assert_lines_are(&["11 ", "22 ", "   "]);

    // After resize, screen should still be same color:
    for r in 0..rows - 2 {
        for c in 0..cols {
            let style = t.get_style_at(r, c as usize);
            assert_eq!(119, text_style::decode_fore_color(style));
            assert_eq!(129, text_style::decode_back_color(style));
        }
    }

    // Background color to 200 and grow back size (which should be cleared to
    // the new background color):
    t.enter_string("\u{001B}[48;5;200m");
    t.resize(cols, rows);
    for r in 0..rows {
        for c in 0..cols {
            let style = t.get_style_at(r, c as usize);
            assert_eq!(119, text_style::decode_fore_color(style));
            assert_eq!(
                if r >= 3 { 200 } else { 129 },
                text_style::decode_back_color(style),
                "wrong at row={r}"
            );
        }
    }
}

#[test]
fn horizontal_resize() {
    let rows = 5;
    let cols = 5;

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("1111\r\n2222\r\n3333\r\n4444\r\n5555")
        .assert_cursor_at(4, 4);
    t.assert_lines_are(&["1111 ", "2222 ", "3333 ", "4444 ", "5555 "]);
    t.assert_line_wraps(&[false, false, false, false, false]);
    t.resize(cols + 2, rows)
        .assert_lines_are(&["1111   ", "2222   ", "3333   ", "4444   ", "5555   "])
        .assert_cursor_at(4, 4);
    t.assert_line_wraps(&[false, false, false, false, false]);
    t.resize(cols, rows)
        .assert_lines_are(&["1111 ", "2222 ", "3333 ", "4444 ", "5555 "])
        .assert_cursor_at(4, 4);
    t.assert_line_wraps(&[false, false, false, false, false]);
    t.resize(cols - 1, rows)
        .assert_lines_are(&["2222", "3333", "4444", "5555", "    "])
        .assert_cursor_at(4, 0);
    t.assert_line_wraps(&[false, false, false, true, false]);
    t.resize(cols - 2, rows)
        .assert_lines_are(&["3  ", "444", "4  ", "555", "5  "])
        .assert_cursor_at(4, 1);
    t.assert_line_wraps(&[false, true, false, true, false]);
    // Back to original size:
    t.resize(cols, rows)
        .assert_lines_are(&["1111 ", "2222 ", "3333 ", "4444 ", "5555 "])
        .assert_cursor_at(4, 4);
    t.assert_line_wraps(&[false, false, false, false, false]);
}

#[test]
fn line_wrap() {
    let rows = 3;
    let cols = 5;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("111111")
        .assert_lines_are(&["11111", "1    ", "     "]);
    t.assert_cursor_at(1, 1);
    t.assert_line_wraps(&[true, false, false]);

    t.resize(7, rows)
        .assert_cursor_at(0, 6)
        .assert_lines_are(&["111111 ", "       ", "       "]);
    t.assert_line_wraps(&[false, false, false]);
    t.resize(cols, rows)
        .assert_cursor_at(1, 1)
        .assert_lines_are(&["11111", "1    ", "     "]);
    t.assert_line_wraps(&[true, false, false]);

    t.enter_string("2")
        .assert_lines_are(&["11111", "12   ", "     "]);
    t.assert_line_wraps(&[true, false, false]);
    t.enter_string("123")
        .assert_lines_are(&["11111", "12123", "     "]);
    t.assert_line_wraps(&[true, false, false]);
    t.enter_string("W")
        .assert_lines_are(&["11111", "12123", "W    "]);
    t.assert_line_wraps(&[true, true, false]);

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("1234512345");
    t.assert_lines_are(&["12345", "12345", "     "]);
    t.assert_line_wraps(&[true, false, false]);
    t.enter_string("W")
        .assert_lines_are(&["12345", "12345", "W    "]);
    t.assert_line_wraps(&[true, true, false]);
}

#[test]
fn cursor_position_when_shrinking() {
    let rows = 5;
    let cols = 3;
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("$ ")
        .assert_lines_are(&["$  ", "   ", "   ", "   ", "   "])
        .assert_cursor_at(0, 2);
    t.resize(3, 3)
        .assert_lines_are(&["$  ", "   ", "   "])
        .assert_cursor_at(0, 2);
    t.resize(cols, rows)
        .assert_lines_are(&["$  ", "   ", "   ", "   ", "   "])
        .assert_cursor_at(0, 2);
}

#[test]
fn resize_with_combining_char_in_last_column() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("ABC\u{0302}DEF")
        .assert_lines_are(&["ABC\u{0302}", "DEF", "   "]);
    t.resize(4, 3)
        .assert_lines_are(&["ABC\u{0302}D", "EF  ", "    "]);

    // Same as above but with colors:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string(
        "\u{001B}[37mA\u{001B}[35mB\u{001B}[33mC\u{0302}\u{001B}[32mD\u{001B}[31mE\u{001B}[34mF",
    )
    .assert_lines_are(&["ABC\u{0302}", "DEF", "   "]);
    t.resize(4, 3)
        .assert_lines_are(&["ABC\u{0302}D", "EF  ", "    "]);
    t.assert_foreground_indices(&[&[7, 5, 3, 2], &[1, 4, 4, 4], &[4, 4, 4, 4]]);
}

#[test]
fn resize_with_line_wrapping_continuing() {
    let mut t = TerminalTestCase::with_terminal_sized(5, 3);
    t.enter_string("\r\nAB DE")
        .assert_lines_are(&["     ", "AB DE", "     "]);
    t.resize(4, 3).assert_lines_are(&["AB D", "E   ", "    "]);
    t.resize(3, 3).assert_lines_are(&["AB ", "DE ", "   "]);
    t.resize(5, 3)
        .assert_lines_are(&["     ", "AB DE", "     "]);
}

#[test]
fn resize_with_wide_chars() {
    let rows = 3;
    let cols = 4;
    // Port of TerminalRowTest.TWO_JAVA_CHARS_DISPLAY_WIDTH_ONE_1 (U+1D11E).
    let two_chars_width_one = '\u{1D11E}';
    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string(&two_chars_width_one.to_string())
        .enter_string("\r\n");
    t.enter_string(&two_chars_width_one.to_string());
    t.assert_lines_are(&["\u{1D11E}   ", "\u{1D11E}   ", "    "]);
    t.resize(3, 3)
        .assert_lines_are(&["\u{1D11E}  ", "\u{1D11E}  ", "   "]);
    t.enter_string(&two_chars_width_one.to_string());
    t.assert_lines_are(&["\u{1D11E}  ", "\u{1D11E}\u{1D11E} ", "   "]);
}

#[test]
fn resize_with_more_wide_chars() {
    let rows = 4;
    let cols = 5;

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("qqrr")
        .assert_lines_are(&["qqrr ", "     ", "     ", "     "]);
    t.resize(2, rows)
        .assert_lines_are(&["qq", "rr", "  ", "  "]);
    t.resize(5, rows)
        .assert_lines_are(&["qqrr ", "     ", "     ", "     "]);

    let mut t = TerminalTestCase::with_terminal_sized(cols, rows);
    t.enter_string("ＱＲ")
        .assert_lines_are(&["ＱＲ ", "     ", "     ", "     "]);
    t.resize(2, rows)
        .assert_lines_are(&["Ｑ", "Ｒ", "  ", "  "]);
    t.resize(5, rows)
        .assert_lines_are(&["ＱＲ ", "     ", "     ", "     "]);
}
