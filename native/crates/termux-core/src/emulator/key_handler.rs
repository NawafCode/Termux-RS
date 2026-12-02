//! Key encoding — port of the termcap response part of `KeyHandler.java`.
//!
//! Only the functionality needed for DCS `+q` (Request Termcap/Terminfo
//! String) responses is ported here; the full key handler used for the
//! virtual keyboard comes with the session layer.

pub const KEYMOD_ALT: i32 = i32::MIN; // 0x80000000
pub const KEYMOD_CTRL: i32 = 0x4000_0000;
pub const KEYMOD_SHIFT: i32 = 0x2000_0000;
pub const KEYMOD_NUM_LOCK: i32 = 0x1000_0000;

// Android KeyEvent codes, referenced only as internal identifiers.
const KEYCODE_DPAD_CENTER: i32 = 1;
const KEYCODE_DPAD_DOWN: i32 = 2;
const KEYCODE_DPAD_LEFT: i32 = 3;
const KEYCODE_DPAD_RIGHT: i32 = 4;
const KEYCODE_DPAD_UP: i32 = 5;
const KEYCODE_MOVE_HOME: i32 = 6;
const KEYCODE_MOVE_END: i32 = 7;
const KEYCODE_F1: i32 = 8;
const KEYCODE_F2: i32 = 9;
const KEYCODE_F3: i32 = 10;
const KEYCODE_F4: i32 = 11;
const KEYCODE_F5: i32 = 12;
const KEYCODE_F6: i32 = 13;
const KEYCODE_F7: i32 = 14;
const KEYCODE_F8: i32 = 15;
const KEYCODE_F9: i32 = 16;
const KEYCODE_F10: i32 = 17;
const KEYCODE_F11: i32 = 18;
const KEYCODE_F12: i32 = 19;
const KEYCODE_SYSRQ: i32 = 20;
const KEYCODE_BREAK: i32 = 21;
const KEYCODE_ESCAPE: i32 = 22;
const KEYCODE_BACK: i32 = 23;
const KEYCODE_INSERT: i32 = 24;
const KEYCODE_FORWARD_DEL: i32 = 25;
const KEYCODE_PAGE_UP: i32 = 26;
const KEYCODE_PAGE_DOWN: i32 = 27;
const KEYCODE_DEL: i32 = 28;
const KEYCODE_NUM_LOCK: i32 = 29;
const KEYCODE_SPACE: i32 = 30;
const KEYCODE_TAB: i32 = 31;
const KEYCODE_ENTER: i32 = 32;
const KEYCODE_NUMPAD_0: i32 = 33;
const KEYCODE_NUMPAD_1: i32 = 34;
const KEYCODE_NUMPAD_2: i32 = 35;
const KEYCODE_NUMPAD_3: i32 = 36;
const KEYCODE_NUMPAD_4: i32 = 37;
const KEYCODE_NUMPAD_5: i32 = 38;
const KEYCODE_NUMPAD_6: i32 = 39;
const KEYCODE_NUMPAD_7: i32 = 40;
const KEYCODE_NUMPAD_8: i32 = 41;
const KEYCODE_NUMPAD_9: i32 = 42;
const KEYCODE_NUMPAD_ADD: i32 = 43;
const KEYCODE_NUMPAD_COMMA: i32 = 44;
const KEYCODE_NUMPAD_DIVIDE: i32 = 45;
const KEYCODE_NUMPAD_DOT: i32 = 46;
const KEYCODE_NUMPAD_ENTER: i32 = 47;
const KEYCODE_NUMPAD_EQUALS: i32 = 48;
const KEYCODE_NUMPAD_MULTIPLY: i32 = 49;
const KEYCODE_NUMPAD_SUBTRACT: i32 = 50;

/// Maps a termcap/terminfo capability name to an Android keycode with
/// modifier bits — port of `KeyHandler.TERMCAP_TO_KEYCODE`.
fn termcap_to_keycode(termcap: &str) -> Option<i32> {
    Some(match termcap {
        "%i" => KEYMOD_SHIFT | KEYCODE_DPAD_RIGHT,
        "#2" => KEYMOD_SHIFT | KEYCODE_MOVE_HOME, // Shifted home.
        "#4" => KEYMOD_SHIFT | KEYCODE_DPAD_LEFT,
        "*7" => KEYMOD_SHIFT | KEYCODE_MOVE_END, // Shifted end key.

        "k1" => KEYCODE_F1,
        "k2" => KEYCODE_F2,
        "k3" => KEYCODE_F3,
        "k4" => KEYCODE_F4,
        "k5" => KEYCODE_F5,
        "k6" => KEYCODE_F6,
        "k7" => KEYCODE_F7,
        "k8" => KEYCODE_F8,
        "k9" => KEYCODE_F9,
        "k;" => KEYCODE_F10,
        "F1" => KEYCODE_F11,
        "F2" => KEYCODE_F12,
        "F3" => KEYMOD_SHIFT | KEYCODE_F1,
        "F4" => KEYMOD_SHIFT | KEYCODE_F2,
        "F5" => KEYMOD_SHIFT | KEYCODE_F3,
        "F6" => KEYMOD_SHIFT | KEYCODE_F4,
        "F7" => KEYMOD_SHIFT | KEYCODE_F5,
        "F8" => KEYMOD_SHIFT | KEYCODE_F6,
        "F9" => KEYMOD_SHIFT | KEYCODE_F7,
        "FA" => KEYMOD_SHIFT | KEYCODE_F8,
        "FB" => KEYMOD_SHIFT | KEYCODE_F9,
        "FC" => KEYMOD_SHIFT | KEYCODE_F10,
        "FD" => KEYMOD_SHIFT | KEYCODE_F11,
        "FE" => KEYMOD_SHIFT | KEYCODE_F12,

        "kb" => KEYCODE_DEL, // Backspace key.

        "kd" => KEYCODE_DPAD_DOWN, // terminfo=kcud1, down-arrow key.
        "kh" => KEYCODE_MOVE_HOME,
        "kl" => KEYCODE_DPAD_LEFT,
        "kr" => KEYCODE_DPAD_RIGHT,

        // K1=Upper left of keypad:
        "K1" => KEYCODE_MOVE_HOME,
        "K3" => KEYCODE_PAGE_UP,
        "K4" => KEYCODE_MOVE_END,
        "K5" => KEYCODE_PAGE_DOWN,

        "ku" => KEYCODE_DPAD_UP,

        "kB" => KEYMOD_SHIFT | KEYCODE_TAB, // termcap=kB, terminfo=kcbt: Back-tab.
        "kD" => KEYCODE_FORWARD_DEL,        // terminfo=kdch1, delete-character key.
        "kDN" => KEYMOD_SHIFT | KEYCODE_DPAD_DOWN, // Non-standard shifted arrow down.
        "kF" => KEYMOD_SHIFT | KEYCODE_DPAD_DOWN, // terminfo=kind, scroll-forward key.
        "kI" => KEYCODE_INSERT,
        "kP" => KEYCODE_PAGE_UP,
        "kN" => KEYCODE_PAGE_DOWN,
        "kR" => KEYMOD_SHIFT | KEYCODE_DPAD_UP, // terminfo=kri, scroll-backward key.
        "kUP" => KEYMOD_SHIFT | KEYCODE_DPAD_UP, // Non-standard shifted up.

        "@7" => KEYCODE_MOVE_END,
        "@8" => KEYCODE_NUMPAD_ENTER,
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

    get_code(
        key_code,
        key_mod,
        cursor_keys_application,
        keypad_application,
    )
}

/// Port of `KeyHandler.getCode`.
fn get_code(
    key_code: i32,
    key_mod: i32,
    cursor_app: bool,
    keypad_application: bool,
) -> Option<String> {
    let num_lock_on = key_mod & KEYMOD_NUM_LOCK != 0;
    let key_mod = key_mod & !KEYMOD_NUM_LOCK;

    let cursor_code = |suffix: char| {
        if key_mod == 0 {
            if cursor_app {
                format!("\u{001B}O{suffix}")
            } else {
                format!("\u{001B}[{suffix}")
            }
        } else {
            transform_for_modifiers("\u{001B}[1", key_mod, suffix)
        }
    };

    Some(match key_code {
        KEYCODE_DPAD_CENTER => "\r".to_string(),

        KEYCODE_DPAD_UP => cursor_code('A'),
        KEYCODE_DPAD_DOWN => cursor_code('B'),
        KEYCODE_DPAD_RIGHT => cursor_code('C'),
        KEYCODE_DPAD_LEFT => cursor_code('D'),

        // KEYCODE_HOME is handled by the system and never delivered to
        // applications; on a Logitech k810 keyboard KEYCODE_MOVE_HOME is sent
        // by FN+LeftArrow.
        KEYCODE_MOVE_HOME => cursor_code('H'),
        KEYCODE_MOVE_END => cursor_code('F'),

        KEYCODE_F1 => {
            if key_mod == 0 {
                "\u{001B}OP".to_string()
            } else {
                transform_for_modifiers("\u{001B}[1", key_mod, 'P')
            }
        }
        KEYCODE_F2 => {
            if key_mod == 0 {
                "\u{001B}OQ".to_string()
            } else {
                transform_for_modifiers("\u{001B}[1", key_mod, 'Q')
            }
        }
        KEYCODE_F3 => {
            if key_mod == 0 {
                "\u{001B}OR".to_string()
            } else {
                transform_for_modifiers("\u{001B}[1", key_mod, 'R')
            }
        }
        KEYCODE_F4 => {
            if key_mod == 0 {
                "\u{001B}OS".to_string()
            } else {
                transform_for_modifiers("\u{001B}[1", key_mod, 'S')
            }
        }
        KEYCODE_F5 => transform_for_modifiers("\u{001B}[15", key_mod, '~'),
        KEYCODE_F6 => transform_for_modifiers("\u{001B}[17", key_mod, '~'),
        KEYCODE_F7 => transform_for_modifiers("\u{001B}[18", key_mod, '~'),
        KEYCODE_F8 => transform_for_modifiers("\u{001B}[19", key_mod, '~'),
        KEYCODE_F9 => transform_for_modifiers("\u{001B}[20", key_mod, '~'),
        KEYCODE_F10 => transform_for_modifiers("\u{001B}[21", key_mod, '~'),
        KEYCODE_F11 => transform_for_modifiers("\u{001B}[23", key_mod, '~'),
        KEYCODE_F12 => transform_for_modifiers("\u{001B}[24", key_mod, '~'),

        KEYCODE_SYSRQ => "\u{001B}[32~".to_string(), // Sys Request / Print.
        KEYCODE_BREAK => "\u{001B}[34~".to_string(), // Pause/Break.

        KEYCODE_ESCAPE | KEYCODE_BACK => "\u{001B}".to_string(),

        KEYCODE_INSERT => transform_for_modifiers("\u{001B}[2", key_mod, '~'),
        KEYCODE_FORWARD_DEL => transform_for_modifiers("\u{001B}[3", key_mod, '~'),

        KEYCODE_PAGE_UP => transform_for_modifiers("\u{001B}[5", key_mod, '~'),
        KEYCODE_PAGE_DOWN => transform_for_modifiers("\u{001B}[6", key_mod, '~'),

        KEYCODE_DEL => {
            let prefix = if key_mod & KEYMOD_ALT == 0 {
                ""
            } else {
                "\u{001B}"
            };
            // Just do what xterm and gnome-terminal does:
            let suffix = if key_mod & KEYMOD_CTRL == 0 {
                "\u{007F}"
            } else {
                "\u{0008}"
            };
            format!("{prefix}{suffix}")
        }

        KEYCODE_NUM_LOCK => {
            if keypad_application {
                "\u{001B}OP".to_string()
            } else {
                return None;
            }
        }

        // If ctrl is not down, return None so that it goes through normal
        // input processing (which may e.g. cause a combining accent to be
        // written):
        KEYCODE_SPACE => {
            if key_mod & KEYMOD_CTRL == 0 {
                return None;
            }
            "\0".to_string()
        }

        // This is back-tab when shifted:
        KEYCODE_TAB => {
            if key_mod & KEYMOD_SHIFT == 0 {
                "\t".to_string()
            } else {
                "\u{001B}[Z".to_string()
            }
        }

        KEYCODE_ENTER => {
            if key_mod & KEYMOD_ALT == 0 {
                "\r".to_string()
            } else {
                "\u{001B}\r".to_string()
            }
        }

        KEYCODE_NUMPAD_ENTER => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'M')
            } else {
                "\n".to_string()
            }
        }
        KEYCODE_NUMPAD_MULTIPLY => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'j')
            } else {
                "*".to_string()
            }
        }
        KEYCODE_NUMPAD_ADD => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'k')
            } else {
                "+".to_string()
            }
        }
        KEYCODE_NUMPAD_COMMA => ",".to_string(),
        KEYCODE_NUMPAD_DOT => {
            if num_lock_on {
                if keypad_application {
                    "\u{001B}On".to_string()
                } else {
                    ".".to_string()
                }
            } else {
                // DELETE.
                transform_for_modifiers("\u{001B}[3", key_mod, '~')
            }
        }
        KEYCODE_NUMPAD_SUBTRACT => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'm')
            } else {
                "-".to_string()
            }
        }
        KEYCODE_NUMPAD_DIVIDE => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'o')
            } else {
                "/".to_string()
            }
        }
        KEYCODE_NUMPAD_0 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'p')
                } else {
                    "0".to_string()
                }
            } else {
                // INSERT.
                transform_for_modifiers("\u{001B}[2", key_mod, '~')
            }
        }
        KEYCODE_NUMPAD_1 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'q')
                } else {
                    "1".to_string()
                }
            } else {
                // END.
                cursor_code('F')
            }
        }
        KEYCODE_NUMPAD_2 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'r')
                } else {
                    "2".to_string()
                }
            } else {
                // DOWN.
                cursor_code('B')
            }
        }
        KEYCODE_NUMPAD_3 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 's')
                } else {
                    "3".to_string()
                }
            } else {
                // PGDN.
                "\u{001B}[6~".to_string()
            }
        }
        KEYCODE_NUMPAD_4 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 't')
                } else {
                    "4".to_string()
                }
            } else {
                // LEFT.
                cursor_code('D')
            }
        }
        KEYCODE_NUMPAD_5 => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'u')
            } else {
                "5".to_string()
            }
        }
        KEYCODE_NUMPAD_6 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'v')
                } else {
                    "6".to_string()
                }
            } else {
                // RIGHT.
                cursor_code('C')
            }
        }
        KEYCODE_NUMPAD_7 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'w')
                } else {
                    "7".to_string()
                }
            } else {
                // HOME.
                cursor_code('H')
            }
        }
        KEYCODE_NUMPAD_8 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'x')
                } else {
                    "8".to_string()
                }
            } else {
                // UP.
                cursor_code('A')
            }
        }
        KEYCODE_NUMPAD_9 => {
            if num_lock_on {
                if keypad_application {
                    transform_for_modifiers("\u{001B}O", key_mod, 'y')
                } else {
                    "9".to_string()
                }
            } else {
                // PGUP.
                "\u{001B}[5~".to_string()
            }
        }
        KEYCODE_NUMPAD_EQUALS => {
            if keypad_application {
                transform_for_modifiers("\u{001B}O", key_mod, 'X')
            } else {
                "=".to_string()
            }
        }

        _ => return None,
    })
}

/// Port of `KeyHandler.transformForModifiers`.
fn transform_for_modifiers(start: &str, key_mod: i32, last_char: char) -> String {
    const SHIFT_ALT: i32 = KEYMOD_SHIFT | KEYMOD_ALT;
    const SHIFT_CTRL: i32 = KEYMOD_SHIFT | KEYMOD_CTRL;
    const ALT_CTRL: i32 = KEYMOD_ALT | KEYMOD_CTRL;
    const SHIFT_ALT_CTRL: i32 = KEYMOD_SHIFT | KEYMOD_ALT | KEYMOD_CTRL;

    let modifier = match key_mod {
        KEYMOD_SHIFT => 2,
        KEYMOD_ALT => 3,
        SHIFT_ALT => 4,
        KEYMOD_CTRL => 5,
        SHIFT_CTRL => 6,
        ALT_CTRL => 7,
        SHIFT_ALT_CTRL => 8,
        _ => return format!("{start}{last_char}"),
    };
    format!("{start};{modifier}{last_char}")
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
