//! Port of `ApcTest.java`.

mod common;

use common::TerminalTestCase;

#[test]
fn apc_consumed() {
    // At time of writing this is part of what yazi sends for probing for
    // kitty graphics protocol support. This should not result in anything
    // being written to the screen.
    let mut t = TerminalTestCase::with_terminal_sized(2, 2);
    t.enter_string("\u{001B}_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\u{001B}\\")
        .assert_lines_are(&["  ", "  "]);

    // It is ok for the APC content to be non printable characters:
    let mut t = TerminalTestCase::with_terminal_sized(12, 2);
    t.enter_string("hello \u{001B}_some\u{0013}\u{001B}_\\apc#end\u{001B}\\ world")
        .assert_lines_are(&["hello  world", "            "]);
}
