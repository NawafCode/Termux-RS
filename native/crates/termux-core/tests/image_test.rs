//! End-to-end image tests: Sixel DCS and iTerm2 inline `OSC 1337` images.

mod common;

use common::TerminalTestCase;
use termux_core::screen::text_style;

/// A 1x1 red PNG, base64 encoded.
const RED_PIXEL_PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/// A 1x1 PNG whose payload is not a valid image (invalid base64).
const INVALID_BASE64: &str = "!!!not-base64!!!";

#[test]
fn sixel_basic() {
    // 4x4 terminal, cell 13x15. One sixel data character draws one column of
    // six pixels, which occupies one cell.
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.assert_cursor_at(0, 0);
    t.enter_string("\u{001B}Pq~!3~~\u{001B}\\");
    t.assert_cursor_at(1, 0);

    // The cell under the cursor start is marked with the bitmap style and a
    // placeholder '+' character.
    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    assert_eq!(0, text_style::get_terminal_bitmap_num(style));
    assert_eq!(
        (0, 0),
        (
            text_style::get_terminal_bitmap_x(style),
            text_style::get_terminal_bitmap_y(style)
        )
    );
    t.assert_line_is(0, "+   ");

    let screen = t.terminal.get_screen();
    let image = screen.get_terminal_bitmap(style).expect("image registered");
    // 1 column of 6 pixels is padded to one 13x15 cell.
    assert_eq!(13, image.width);
    assert_eq!(15, image.height);
    assert_eq!(1, image.scroll_lines);
    assert_eq!((0, 0), image.cursor_delta);
}

#[test]
fn sixel_with_raster_attributes() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    // Raster Attributes `" Pan; Pad; Ph; Pv` with a 2x6 pixel image.
    t.enter_string("\u{001B}Pq\"1;1;2;6~~\u{001B}\\");
    t.assert_cursor_at(1, 0);

    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    let screen = t.terminal.get_screen();
    let image = screen.get_terminal_bitmap(style).expect("image registered");
    // 2x6 pixels occupies one cell, padded to 13x15.
    assert_eq!(13, image.width);
    assert_eq!(15, image.height);
    assert_eq!(1, image.scroll_lines);
}

#[test]
fn sixel_scrolls_when_image_exceeds_screen() {
    // A 2-row terminal: a 2-cell-tall image forces scrolling when the cursor
    // moves down by the image height.
    let mut t = TerminalTestCase::with_terminal_sized(4, 2);
    t.enter_string("\u{001B}Pq~-~-~\u{001B}\\");
    // Three lines of sixels => the cursor has moved down three lines, so the
    // screen scrolled and only the last image line remains visible.
    t.assert_cursor_at(1, 0);

    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    assert_eq!(1, text_style::get_terminal_bitmap_y(style));
    let screen = t.terminal.get_screen();
    let image = screen.get_terminal_bitmap(style).expect("image registered");
    assert_eq!(30, image.height);
    assert_eq!(2, image.scroll_lines);
}

#[test]
fn sixel_ignored_after_invalid_data() {
    // A control character is not valid sixel data, so the whole DCS is
    // invalid and nothing is written to the screen.
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("\u{001B}Pq\u{0001}\u{001B}\\hi");
    t.assert_lines_are(&["hi  ", "    ", "    ", "    "]);
    t.assert_cursor_at(0, 2);
}

#[test]
fn iterm_inline_image() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.assert_cursor_at(0, 0);
    t.enter_string(&format!(
        "\u{001B}]1337;File=inline=1;width=13px;height=15px:{RED_PIXEL_PNG_BASE64}\u{0007}"
    ));
    // The cursor moves one column right of the image, staying on the same
    // line since the image does not reach the last column.
    t.assert_cursor_at(0, 1);

    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    assert_eq!(0, text_style::get_terminal_bitmap_num(style));
    t.assert_line_is(0, "+   ");

    let screen = t.terminal.get_screen();
    let image = screen.get_terminal_bitmap(style).expect("image registered");
    assert_eq!(13, image.width);
    assert_eq!(15, image.height);
    assert_eq!((1, 1), image.cursor_delta);
}

#[test]
fn iterm_image_crlf_ignored_inside_osc() {
    // CR and LF received inside an OSC 1337 payload are ignored rather than
    // moving the cursor.
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string(&format!(
        "\u{001B}]1337;File=inline=1;width=13px;height=15px:\r\n{RED_PIXEL_PNG_BASE64}\u{0007}"
    ));
    t.assert_cursor_at(0, 1);
    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
}

#[test]
fn iterm_multipart_image() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.assert_cursor_at(0, 0);
    let payload = RED_PIXEL_PNG_BASE64;
    let (part1, part2) = payload.split_at(20);
    t.enter_string("\u{001B}]1337;MultipartFile=inline=1;width=13px;height=15px\u{0007}");
    t.enter_string(&format!("\u{001B}]1337;FilePart={part1}\u{0007}"));
    t.enter_string(&format!("\u{001B}]1337;FilePart={part2}\u{0007}"));
    t.enter_string("\u{001B}]1337;FileEnd\u{0007}");

    t.assert_cursor_at(0, 1);
    let style = t.get_style_at(0, 0);
    assert!(text_style::is_terminal_bitmap(style));
    let screen = t.terminal.get_screen();
    let image = screen.get_terminal_bitmap(style).expect("image registered");
    assert_eq!(13, image.width);
    assert_eq!(15, image.height);
}

#[test]
fn iterm_invalid_image_ignored() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string(&format!(
        "\u{001B}]1337;File=inline=1;width=13px;height=15px:{INVALID_BASE64}\u{0007}"
    ));
    // No image was placed and the cursor did not move.
    t.assert_cursor_at(0, 0);
    t.assert_lines_are(&["    ", "    ", "    ", "    "]);
}

#[test]
fn iterm_report_cell_size() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.assert_entering_string_gives_response(
        "\u{001B}]1337;ReportCellSize\u{0007}",
        "\u{001B}1337;ReportCellSize=15;13\u{0007}",
    );
}

#[test]
fn iterm_multipart_without_file_part_fails() {
    // A FileEnd without any FilePart must not place an image.
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("\u{001B}]1337;MultipartFile=inline=1;width=13px;height=15px\u{0007}");
    t.enter_string("\u{001B}]1337;FileEnd\u{0007}");
    t.assert_cursor_at(0, 0);
    t.assert_lines_are(&["    ", "    ", "    ", "    "]);
}
