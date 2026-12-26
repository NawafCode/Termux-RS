//! Termcap names of keys — port of the termcap part of `KeyHandler.java`, used
//! for DCS `+q` (Request Termcap/Terminfo String) responses.

use crate::key_codes::{find_code, key, KEYMOD_ALT, KEYMOD_CTRL, KEYMOD_NUM_LOCK, KEYMOD_SHIFT};

/// Maps a termcap/terminfo capability name to an Android keycode with
/// modifier bits — port of `KeyHandler.TERMCAP_TO_KEYCODE`.
fn termcap_to_keycode(termcap: &str) -> Option<i32> {
    Some(match termcap {
        "%i" => KEYMOD_SHIFT | key::DPAD_RIGHT,
        "#2" => KEYMOD_SHIFT | key::MOVE_HOME, // Shifted home.
        "#4" => KEYMOD_SHIFT | key::DPAD_LEFT,
        "*7" => KEYMOD_SHIFT | key::MOVE_END, // Shifted end key.

        "k1" => key::F1,
        "k2" => key::F2,
        "k3" => key::F3,
        "k4" => key::F4,
        "k5" => key::F5,
        "k6" => key::F6,
        "k7" => key::F7,
        "k8" => key::F8,
        "k9" => key::F9,
        "k;" => key::F10,
        "F1" => key::F11,
        "F2" => key::F12,
        "F3" => KEYMOD_SHIFT | key::F1,
        "F4" => KEYMOD_SHIFT | key::F2,
        "F5" => KEYMOD_SHIFT | key::F3,
        "F6" => KEYMOD_SHIFT | key::F4,
        "F7" => KEYMOD_SHIFT | key::F5,
        "F8" => KEYMOD_SHIFT | key::F6,
        "F9" => KEYMOD_SHIFT | key::F7,
        "FA" => KEYMOD_SHIFT | key::F8,
        "FB" => KEYMOD_SHIFT | key::F9,
        "FC" => KEYMOD_SHIFT | key::F10,
        "FD" => KEYMOD_SHIFT | key::F11,
        "FE" => KEYMOD_SHIFT | key::F12,

        "kb" => key::DEL, // Backspace key.

        "kd" => key::DPAD_DOWN, // terminfo=kcud1, down-arrow key.
        "kh" => key::MOVE_HOME,
        "kl" => key::DPAD_LEFT,
        "kr" => key::DPAD_RIGHT,

        // K1=Upper left of keypad:
        "K1" => key::MOVE_HOME,
        "K3" => key::PAGE_UP,
        "K4" => key::MOVE_END,
        "K5" => key::PAGE_DOWN,

        "ku" => key::DPAD_UP,

        "kB" => KEYMOD_SHIFT | key::TAB, // termcap=kB, terminfo=kcbt: Back-tab.
        "kD" => key::FORWARD_DEL,        // terminfo=kdch1, delete-character key.
        "kDN" => KEYMOD_SHIFT | key::DPAD_DOWN, // Non-standard shifted arrow down.
        "kF" => KEYMOD_SHIFT | key::DPAD_DOWN, // terminfo=kind, scroll-forward key.
        "kI" => key::INSERT,
        "kP" => key::PAGE_UP,
        "kN" => key::PAGE_DOWN,
        "kR" => KEYMOD_SHIFT | key::DPAD_UP, // terminfo=kri, scroll-backward key.
        "kUP" => KEYMOD_SHIFT | key::DPAD_UP, // Non-standard shifted up.

        "@7" => key::MOVE_END,
        "@8" => key::NUMPAD_ENTER,
        _ => return None,
    })
}

/// The escape sequence to send for the termcap capability, or `None` for an
/// invalid request — port of `KeyHandler.getCodeFromTermcap`.
pub fn get_code_from_termcap(
    termcap: &str,
    cursor_keys_application: bool,
    keypad_application: bool,
) -> Option<String> {
    let key_code_and_mod = termcap_to_keycode(termcap)?;
    let mut key_code = key_code_and_mod;
    let mut key_mod = 0;

    if key_code & KEYMOD_SHIFT != 0 {
        key_mod |= KEYMOD_SHIFT;
        key_code &= !KEYMOD_SHIFT;
    }
    if key_code & KEYMOD_CTRL != 0 {
        key_mod |= KEYMOD_CTRL;
        key_code &= !KEYMOD_CTRL;
    }
    if key_code & KEYMOD_ALT != 0 {
        key_mod |= KEYMOD_ALT;
        key_code &= !KEYMOD_ALT;
    }
    if key_code & KEYMOD_NUM_LOCK != 0 {
        key_mod |= KEYMOD_NUM_LOCK;
        key_code &= !KEYMOD_NUM_LOCK;
    }

    find_code(
        key_code.into(),
        key_mod.into(),
        cursor_keys_application,
        keypad_application,
    )
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_tab() {
        assert_eq!(
            Some("\u{001B}[Z".to_string()),
            get_code_from_termcap("kB", false, false)
        );
    }

    #[test]
    fn cursor_keys_with_and_without_application_mode() {
        assert_eq!(
            Some("\u{001B}OA".to_string()),
            get_code_from_termcap("ku", true, false)
        );
        assert_eq!(
            Some("\u{001B}[A".to_string()),
            get_code_from_termcap("ku", false, false)
        );
        assert_eq!(
            Some("\u{001B}[1;2B".to_string()),
            get_code_from_termcap("kDN", false, false)
        );
    }

    #[test]
    fn unknown_capability() {
        assert_eq!(None, get_code_from_termcap("unknown", false, false));
    }
}
