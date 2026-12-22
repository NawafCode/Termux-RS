//! Port of `DecSetTest.java`.

mod common;

use common::TerminalTestCase;
use termux_core::emulator::SYNCHRONIZED_OUTPUT_TIMEOUT;

/// DECSET 25, DECTCEM, controls visibility of the cursor.
#[test]
fn enable_disable_cursor() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    assert!(
        t.terminal.is_cursor_enabled(),
        "Initially the cursor should be enabled"
    );
    t.enter_string("\u{001B}[?25l"); // Disable Cursor (DECTCEM).
    assert!(!t.terminal.is_cursor_enabled());
    t.enter_string("\u{001B}[?25h"); // Enable Cursor (DECTCEM).
    assert!(t.terminal.is_cursor_enabled());

    t.enter_string("\u{001B}[?25l"); // Disable Cursor (DECTCEM), again.
    assert!(!t.terminal.is_cursor_enabled());
    t.terminal.reset();
    assert!(
        t.terminal.is_cursor_enabled(),
        "Resetting the terminal should enable the cursor"
    );

    t.enter_string("\u{001B}[?25l");
    assert!(!t.terminal.is_cursor_enabled());
    t.enter_string("\u{001B}c"); // RIS resetting should enable cursor.
    assert!(t.terminal.is_cursor_enabled());
}

/// DECSET 2004, controls bracketed paste mode.
#[test]
fn bracketed_paste_mode() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);

    t.terminal.paste("a");
    assert_eq!(
        "a",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting 'a' should output 'a' when bracketed paste mode is disabled"
    );

    t.enter_string("\u{001B}[?2004h"); // Enable bracketed paste mode.
    t.terminal.paste("a");
    assert_eq!(
        "\u{001B}[200~a\u{001B}[201~",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting when in bracketed paste mode should be bracketed"
    );

    t.enter_string("\u{001B}[?2004l"); // Disable bracketed paste mode.
    t.terminal.paste("a");
    assert_eq!(
        "a",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting 'a' should output 'a' when bracketed paste mode is disabled"
    );

    t.enter_string("\u{001B}[?2004h"); // Enable bracketed paste mode, again.
    t.terminal.paste("a");
    assert_eq!(
        "\u{001B}[200~a\u{001B}[201~",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting when in bracketed paste mode again should be bracketed"
    );

    t.terminal.paste("\u{001B}ab\u{001B}cd\u{001B}");
    assert_eq!(
        "\u{001B}[200~abcd\u{001B}[201~",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting an escape character should not input it"
    );
    t.terminal.paste("\u{0081}ab\u{0081}cd\u{009F}");
    assert_eq!(
        "\u{001B}[200~abcd\u{001B}[201~",
        t.output.lock().unwrap().output_and_clear(),
        "Pasting C1 control codes should not input it"
    );

    t.terminal.reset();
    t.terminal.paste("a");
    assert_eq!(
        "a",
        t.output.lock().unwrap().output_and_clear(),
        "Terminal reset() should disable bracketed paste mode"
    );
}

/// DECSET 7, DECAWM, controls wraparound mode.
#[test]
fn wrap_around_mode() {
    // Default with wraparound:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("abcd")
        .assert_lines_are(&["abc", "d  ", "   "]);
    // With wraparound disabled:
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?7labcd")
        .assert_lines_are(&["abd", "   ", "   "]);
    t.enter_string("efg")
        .assert_lines_are(&["abg", "   ", "   "]);
    // Re-enabling wraparound:
    t.enter_string("\u{001B}[?7hhij")
        .assert_lines_are(&["abh", "ij ", "   "]);
}

#[test]
fn synchronized_output_set_reset_and_decrqm() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    assert!(!t.terminal.is_synchronized_output_active());

    t.enter_string("\u{001B}[?2026h");
    assert!(t.terminal.is_synchronized_output_active());
    assert!(t.terminal.sync_output_remaining().is_some());
    t.assert_entering_string_gives_response("\u{001B}[?2026$p", "\u{001B}[?2026;1$y");

    t.enter_string("\u{001B}[?2026l");
    assert!(!t.terminal.is_synchronized_output_active());
    assert_eq!(None, t.terminal.sync_output_remaining());
    t.assert_entering_string_gives_response("\u{001B}[?2026$p", "\u{001B}[?2026;2$y");
}

#[test]
fn reset_clears_synchronized_output() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?2026h");
    assert!(t.terminal.is_synchronized_output_active());

    t.terminal.reset();

    assert!(!t.terminal.is_synchronized_output_active());
    assert_eq!(None, t.terminal.sync_output_remaining());
    t.assert_entering_string_gives_response("\u{001B}[?2026$p", "\u{001B}[?2026;2$y");
}

#[test]
fn synchronized_output_expires() {
    let mut t = TerminalTestCase::with_terminal_sized(3, 3);
    t.enter_string("\u{001B}[?2026h");
    assert!(t.terminal.is_synchronized_output_active());

    std::thread::sleep(SYNCHRONIZED_OUTPUT_TIMEOUT + std::time::Duration::from_millis(25));

    assert!(!t.terminal.is_synchronized_output_active());
    assert_eq!(None, t.terminal.sync_output_remaining());
    assert!(t.terminal.expire_synchronized_output_if_elapsed());
    assert!(!t.terminal.expire_synchronized_output_if_elapsed());
    t.assert_entering_string_gives_response("\u{001B}[?2026$p", "\u{001B}[?2026;2$y");
}
