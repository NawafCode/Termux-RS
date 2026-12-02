//! Port of `DeviceControlStringTest.java`.

mod common;

use common::TerminalTestCase;

fn hex_encode(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        result.push_str(&format!("{:02X}", c as u32));
    }
    result
}

fn assert_capability_response(t: &mut TerminalTestCase, cap: &str, expected_response: &str) {
    let input = format!("\u{001B}P+q{}\u{001B}\\", hex_encode(cap));
    let expected = format!(
        "\u{001B}P1+r{}={}\u{001B}\\",
        hex_encode(cap),
        hex_encode(expected_response)
    );
    t.assert_entering_string_gives_response(&input, &expected);
}

#[test]
fn report_colors_and_name() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("A");
    assert_capability_response(&mut t, "Co", "256");
    assert_capability_response(&mut t, "colors", "256");
    assert_capability_response(&mut t, "TN", "xterm");
    assert_capability_response(&mut t, "name", "xterm");
    t.enter_string("B").assert_lines_are(&["AB ", "   ", "   "]);
}

#[test]
fn report_keys() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    assert_capability_response(&mut t, "kB", "\u{001B}[Z");
}

#[test]
fn really_long_device_control_string() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}P");
    for _ in 0..10000 {
        t.enter_string("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    }
    // The terminal should ignore the overlong DCS sequence and continue
    // printing "aaa." and fill at least the first two lines with them:
    t.assert_line_is(0, "aaa");
    t.assert_line_is(1, "aaa");
}
