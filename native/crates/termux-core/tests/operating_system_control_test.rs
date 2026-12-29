//! Port of `OperatingSystemControlTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::emulator::TerminalColors;
use termux_core::screen::text_style;

#[test]
fn set_title() {
    let mut expected_title_changes: Vec<(Option<String>, Option<String>)> = Vec::new();

    let mut t = TerminalTestCase::with_terminal_sized(10, 10);
    t.enter_string("\u{001B}]0;Hello, world\u{0007}");
    assert_eq!(Some("Hello, world".to_string()), t.terminal.get_title());
    expected_title_changes.push((None, Some("Hello, world".to_string())));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}]0;Goodbye, world\u{0007}");
    assert_eq!(Some("Goodbye, world".to_string()), t.terminal.get_title());
    expected_title_changes.push((
        Some("Hello, world".to_string()),
        Some("Goodbye, world".to_string()),
    ));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}]0;Goodbye, \u{00F1} world\u{0007}");
    assert_eq!(
        Some("Goodbye, \u{00F1} world".to_string()),
        t.terminal.get_title()
    );
    expected_title_changes.push((
        Some("Goodbye, world".to_string()),
        Some("Goodbye, \u{00F1} world".to_string()),
    ));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    // 2 should work as well (0 sets both title and icon).
    t.enter_string("\u{001B}]2;Updated\u{0007}");
    assert_eq!(Some("Updated".to_string()), t.terminal.get_title());
    expected_title_changes.push((
        Some("Goodbye, \u{00F1} world".to_string()),
        Some("Updated".to_string()),
    ));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}[22;0t");
    t.enter_string("\u{001B}]0;FIRST\u{0007}");
    expected_title_changes.push((Some("Updated".to_string()), Some("FIRST".to_string())));
    assert_eq!(Some("FIRST".to_string()), t.terminal.get_title());
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}[22;0t");
    t.enter_string("\u{001B}]0;SECOND\u{0007}");
    assert_eq!(Some("SECOND".to_string()), t.terminal.get_title());
    expected_title_changes.push((Some("FIRST".to_string()), Some("SECOND".to_string())));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}[23;0t");
    assert_eq!(Some("FIRST".to_string()), t.terminal.get_title());
    expected_title_changes.push((Some("SECOND".to_string()), Some("FIRST".to_string())));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}[23;0t");
    expected_title_changes.push((Some("FIRST".to_string()), Some("Updated".to_string())));
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );

    t.enter_string("\u{001B}[22;0t");
    t.enter_string("\u{001B}[22;0t");
    t.enter_string("\u{001B}[22;0t");
    // Popping to same title should not cause changes.
    t.enter_string("\u{001B}[23;0t");
    t.enter_string("\u{001B}[23;0t");
    t.enter_string("\u{001B}[23;0t");
    assert_eq!(
        expected_title_changes,
        t.output.lock().unwrap().title_changes
    );
}

#[test]
fn title_stack() {
    let mut t = TerminalTestCase::with_terminal_sized(10, 10);
    t.enter_string("\u{001B}]0;InitialTitle\u{0007}");
    assert_eq!(Some("InitialTitle".to_string()), t.terminal.get_title());
    t.enter_string("\u{001B}[22t");
    assert_eq!(Some("InitialTitle".to_string()), t.terminal.get_title());
    t.enter_string("\u{001B}]0;UpdatedTitle\u{0007}");
    assert_eq!(Some("UpdatedTitle".to_string()), t.terminal.get_title());
    t.enter_string("\u{001B}[23t");
    assert_eq!(Some("InitialTitle".to_string()), t.terminal.get_title());
    t.enter_string("\u{001B}[23t\u{001B}[23t\u{001B}[23t");
    assert_eq!(Some("InitialTitle".to_string()), t.terminal.get_title());
}

#[test]
fn set_color() {
    // "OSC 4; $INDEX; $COLORSPEC BEL" => Change color $INDEX to the color
    // specified by $COLORSPEC.
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("\u{001B}]4;5;#00FF00\u{0007}");
    assert_eq!(0xFF_00_FF_00u32 as i32, t.terminal.colors.current_colors[5]);
    t.enter_string("\u{001B}]4;5;#00FFAB\u{0007}");
    assert_eq!(0xFF_00_FF_ABu32 as i32, t.terminal.colors.current_colors[5]);
    t.enter_string("\u{001B}]4;255;#ABFFAB\u{0007}");
    assert_eq!(
        0xFF_AB_FF_ABu32 as i32,
        t.terminal.colors.current_colors[255]
    );
    // Two indexed colors at once:
    t.enter_string("\u{001B}]4;7;#00FF00;8;#0000FF\u{0007}");
    assert_eq!(0xFF_00_FF_00u32 as i32, t.terminal.colors.current_colors[7]);
    assert_eq!(0xFF_00_00_FFu32 as i32, t.terminal.colors.current_colors[8]);
}

#[test]
fn reset_color() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    let mut expected_colors = *TerminalColors::default_colors();

    // Deterministic PRNG replacing java.util.Random.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for end_type in 0..3 {
        // Both BEL (7) and ST (ESC \) can end an OSC sequence.
        let ender = if end_type == 0 {
            "\u{0007}"
        } else {
            "\u{001B}\\"
        };
        for i in 0..255 {
            expected_colors[i] = 0xFF00_0000u32 as i32 + ((next() as i32) & 0xFF_FF_FF);
            let r = (expected_colors[i] >> 16) & 0xFF;
            let g = (expected_colors[i] >> 8) & 0xFF;
            let b = expected_colors[i] & 0xFF;
            let rgb_hex = format!("{r:02x}{g:02x}{b:02x}");
            t.enter_string(&format!("\u{001B}]4;{i};#{rgb_hex}{ender}"));
            assert_eq!(expected_colors[i], t.terminal.colors.current_colors[i]);
        }
    }

    t.enter_string("\u{001B}]104;0\u{0007}");
    expected_colors[0] = TerminalColors::default_color(0);
    t.assert_index_colors_match(&expected_colors);
    t.enter_string("\u{001B}]104;1;2\u{0007}");
    expected_colors[1] = TerminalColors::default_color(1);
    expected_colors[2] = TerminalColors::default_color(2);
    t.assert_index_colors_match(&expected_colors);
    t.enter_string("\u{001B}]104\u{0007}"); // Reset all colors.
    t.assert_index_colors_match(TerminalColors::default_colors());
}

#[test]
fn resetting_terminal_resets_color() {
    let mut t = TerminalTestCase::with_terminal_sized(4, 4);
    t.enter_string("\u{001B}]4;5;#00FF00\u{0007}");
    t.enter_string("\u{001B}]4;5;#00FFAB\u{0007}")
        .assert_color(5, 0xFF_00_FF_ABu32 as i32);
    t.enter_string("\u{001B}]4;255;#ABFFAB\u{0007}")
        .assert_color(255, 0xFF_AB_FF_ABu32 as i32);
    t.terminal.reset();
    t.assert_index_colors_match(TerminalColors::default_colors());
}

#[test]
fn setting_dynamic_colors() {
    // DYNAMIC=10: Text foreground color. 11: Text background. 12: Cursor.
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}]10;#ABCD00\u{0007}")
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_AB_CD_00u32 as i32);
    t.enter_string("\u{001B}]11;#0ABCD0\u{0007}")
        .assert_color(text_style::COLOR_INDEX_BACKGROUND, 0xFF_0A_BC_D0u32 as i32);
    t.enter_string("\u{001B}]12;#00ABCD\u{0007}")
        .assert_color(text_style::COLOR_INDEX_CURSOR, 0xFF_00_AB_CDu32 as i32);
    // Two special colors at once:
    t.enter_string("\u{001B}]10;#FF0000;#00FF00\u{0007}")
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_FF_00_00u32 as i32);
    t.assert_color(text_style::COLOR_INDEX_BACKGROUND, 0xFF_00_FF_00u32 as i32);
    // Three at once:
    t.enter_string("\u{001B}]10;#0000FF;#00FF00;#FF0000\u{0007}")
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_00_00_FFu32 as i32);
    t.assert_color(text_style::COLOR_INDEX_BACKGROUND, 0xFF_00_FF_00u32 as i32)
        .assert_color(text_style::COLOR_INDEX_CURSOR, 0xFF_FF_00_00u32 as i32);

    // Without ending semicolon:
    t.enter_string("\u{001B}]10;#FF0000\u{0007}")
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_FF_00_00u32 as i32);
    // For background and cursor:
    t.enter_string("\u{001B}]11;#FFFF00;\u{0007}")
        .assert_color(text_style::COLOR_INDEX_BACKGROUND, 0xFF_FF_FF_00u32 as i32);
    t.enter_string("\u{001B}]12;#00FFFF;\u{0007}")
        .assert_color(text_style::COLOR_INDEX_CURSOR, 0xFF_00_FF_FFu32 as i32);

    // Using string terminator:
    let string_terminator = "\u{001B}\\";
    t.enter_string(&format!("\u{001B}]10;#FF0000{string_terminator}"))
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_FF_00_00u32 as i32);
    t.enter_string(&format!("\u{001B}]11;#FFFF00;{string_terminator}"))
        .assert_color(text_style::COLOR_INDEX_BACKGROUND, 0xFF_FF_FF_00u32 as i32);
    t.enter_string(&format!("\u{001B}]12;#00FFFF;{string_terminator}"))
        .assert_color(text_style::COLOR_INDEX_CURSOR, 0xFF_00_FF_FFu32 as i32);
}

#[test]
fn report_special_colors() {
    // "${OSC}${DYNAMIC};?${BEL}" => Terminal responds with the control
    // sequence which would set the current color. xterm and libvte use the
    // longest color representation: "${OSC}rgb:RRRR/GGGG/BBBB".
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}]10;#ABCD00\u{0007}")
        .assert_color(text_style::COLOR_INDEX_FOREGROUND, 0xFF_AB_CD_00u32 as i32);
    t.assert_entering_string_gives_response(
        "\u{001B}]10;?\u{0007}",
        "\u{001B}]10;rgb:abab/cdcd/0000\u{0007}",
    );
    // Same as above but with string terminator. xterm uses the same string
    // terminator in the response.
    t.assert_entering_string_gives_response(
        "\u{001B}]10;?\u{001B}\\",
        "\u{001B}]10;rgb:abab/cdcd/0000\u{001B}\\",
    );
}

#[test]
fn color_too_short_for_its_separators_is_ignored() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    let colors = t.terminal.colors.current_colors;
    for spec in ["rgb:", "rgb:x", "rgb:/"] {
        t.enter_string(&format!("\u{1b}]4;1;{spec}\u{7}"));
        t.enter_string(&format!("\u{1b}]11;{spec}\u{7}"));
    }
    assert_eq!(colors, t.terminal.colors.current_colors);
}
