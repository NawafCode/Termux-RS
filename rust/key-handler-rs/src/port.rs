//! The Rust port of `KeyHandler.getCode()`: the bytes a terminal sends for a key.

#![forbid(unsafe_code)]

pub const KEYMOD_ALT: i32 = i32::MIN; // 0x80000000
pub const KEYMOD_CTRL: i32 = 0x4000_0000;
pub const KEYMOD_SHIFT: i32 = 0x2000_0000;
pub const KEYMOD_NUM_LOCK: i32 = 0x1000_0000;

/// The key codes of `android.view.KeyEvent`.
pub mod key {
    pub const BACK: i32 = 4;
    pub const DPAD_UP: i32 = 19;
    pub const DPAD_DOWN: i32 = 20;
    pub const DPAD_LEFT: i32 = 21;
    pub const DPAD_RIGHT: i32 = 22;
    pub const DPAD_CENTER: i32 = 23;
    pub const TAB: i32 = 61;
    pub const SPACE: i32 = 62;
    pub const ENTER: i32 = 66;
    pub const DEL: i32 = 67;
    pub const PAGE_UP: i32 = 92;
    pub const PAGE_DOWN: i32 = 93;
    pub const ESCAPE: i32 = 111;
    pub const FORWARD_DEL: i32 = 112;
    pub const SYSRQ: i32 = 120;
    pub const BREAK: i32 = 121;
    pub const MOVE_HOME: i32 = 122;
    pub const MOVE_END: i32 = 123;
    pub const INSERT: i32 = 124;
    pub const F1: i32 = 131;
    pub const F2: i32 = 132;
    pub const F3: i32 = 133;
    pub const F4: i32 = 134;
    pub const F5: i32 = 135;
    pub const F6: i32 = 136;
    pub const F7: i32 = 137;
    pub const F8: i32 = 138;
    pub const F9: i32 = 139;
    pub const F10: i32 = 140;
    pub const F11: i32 = 141;
    pub const F12: i32 = 142;
    pub const NUM_LOCK: i32 = 143;
    pub const NUMPAD_0: i32 = 144;
    pub const NUMPAD_1: i32 = 145;
    pub const NUMPAD_2: i32 = 146;
    pub const NUMPAD_3: i32 = 147;
    pub const NUMPAD_4: i32 = 148;
    pub const NUMPAD_5: i32 = 149;
    pub const NUMPAD_6: i32 = 150;
    pub const NUMPAD_7: i32 = 151;
    pub const NUMPAD_8: i32 = 152;
    pub const NUMPAD_9: i32 = 153;
    pub const NUMPAD_DIVIDE: i32 = 154;
    pub const NUMPAD_MULTIPLY: i32 = 155;
    pub const NUMPAD_SUBTRACT: i32 = 156;
    pub const NUMPAD_ADD: i32 = 157;
    pub const NUMPAD_DOT: i32 = 158;
    pub const NUMPAD_COMMA: i32 = 159;
    pub const NUMPAD_ENTER: i32 = 160;
    pub const NUMPAD_EQUALS: i32 = 161;
}

/// Port of `getCode` (`src/main/java/reference/KeyHandlerReference.java`).
///
/// `None` leaves the key to the normal text input.
pub fn find_code(
    key_code: i64,
    key_mode: i64,
    cursor_app: bool,
    keypad_application: bool,
) -> Result<Option<String>, String> {
    // Java passes `int` values, which the bridge widens.
    Ok(code(
        key_code as i32,
        key_mode as i32,
        cursor_app,
        keypad_application,
    ))
}

fn code(key: i32, modifiers: i32, cursor_app: bool, keypad_app: bool) -> Option<String> {
    let num_lock = modifiers & KEYMOD_NUM_LOCK != 0;
    let modifiers = modifiers & !KEYMOD_NUM_LOCK;
    let has = |modifier: i32| modifiers & modifier != 0;

    let modified = |start: &str, last: char| with_modifiers(start, modifiers, last);
    // Arrows, home and end.
    let cursor = |last: char| match (modifiers, cursor_app) {
        (0, true) => format!("\x1bO{last}"),
        (0, false) => format!("\x1b[{last}"),
        _ => modified("\x1b[1", last),
    };
    // Vim knows F1 to F4 both as vt100 and as xterm keys; send the vt100 form.
    let function = |last: char| match modifiers {
        0 => format!("\x1bO{last}"),
        _ => modified("\x1b[1", last),
    };
    let keypad = |last: char, plain: &str| {
        if keypad_app {
            modified("\x1bO", last)
        } else {
            plain.to_owned()
        }
    };

    Some(match key {
        key::DPAD_CENTER => "\r".to_owned(),
        key::DPAD_UP => cursor('A'),
        key::DPAD_DOWN => cursor('B'),
        key::DPAD_RIGHT => cursor('C'),
        key::DPAD_LEFT => cursor('D'),
        // The system handles KEYCODE_HOME. FN+Left on a Logitech k810 sends this.
        key::MOVE_HOME => cursor('H'),
        key::MOVE_END => cursor('F'),

        key::F1 => function('P'),
        key::F2 => function('Q'),
        key::F3 => function('R'),
        key::F4 => function('S'),
        key::F5 => modified("\x1b[15", '~'),
        key::F6 => modified("\x1b[17", '~'),
        key::F7 => modified("\x1b[18", '~'),
        key::F8 => modified("\x1b[19", '~'),
        key::F9 => modified("\x1b[20", '~'),
        key::F10 => modified("\x1b[21", '~'),
        key::F11 => modified("\x1b[23", '~'),
        key::F12 => modified("\x1b[24", '~'),

        key::SYSRQ => "\x1b[32~".to_owned(),
        key::BREAK => "\x1b[34~".to_owned(),
        key::ESCAPE | key::BACK => "\x1b".to_owned(),
        key::INSERT => modified("\x1b[2", '~'),
        key::FORWARD_DEL => modified("\x1b[3", '~'),
        key::PAGE_UP => modified("\x1b[5", '~'),
        key::PAGE_DOWN => modified("\x1b[6", '~'),

        // Do what xterm and gnome-terminal do.
        key::DEL => {
            let prefix = if has(KEYMOD_ALT) { "\x1b" } else { "" };
            let code = if has(KEYMOD_CTRL) { '\x08' } else { '\x7f' };
            format!("{prefix}{code}")
        }
        key::NUM_LOCK if keypad_app => "\x1bOP".to_owned(),
        // Without ctrl, space can be part of a combining accent.
        key::SPACE if has(KEYMOD_CTRL) => "\0".to_owned(),
        key::TAB if has(KEYMOD_SHIFT) => "\x1b[Z".to_owned(),
        key::TAB => "\t".to_owned(),
        key::ENTER if has(KEYMOD_ALT) => "\x1b\r".to_owned(),
        key::ENTER => "\r".to_owned(),

        key::NUMPAD_ENTER => keypad('M', "\n"),
        key::NUMPAD_MULTIPLY => keypad('j', "*"),
        key::NUMPAD_ADD => keypad('k', "+"),
        key::NUMPAD_COMMA => ",".to_owned(),
        key::NUMPAD_SUBTRACT => keypad('m', "-"),
        key::NUMPAD_DIVIDE => keypad('o', "/"),
        key::NUMPAD_EQUALS => keypad('X', "="),
        key::NUMPAD_5 => keypad('u', "5"),

        key::NUMPAD_DOT if num_lock && keypad_app => "\x1bOn".to_owned(),
        key::NUMPAD_DOT if num_lock => ".".to_owned(),
        key::NUMPAD_0 if num_lock => keypad('p', "0"),
        key::NUMPAD_1 if num_lock => keypad('q', "1"),
        key::NUMPAD_2 if num_lock => keypad('r', "2"),
        key::NUMPAD_3 if num_lock => keypad('s', "3"),
        key::NUMPAD_4 if num_lock => keypad('t', "4"),
        key::NUMPAD_6 if num_lock => keypad('v', "6"),
        key::NUMPAD_7 if num_lock => keypad('w', "7"),
        key::NUMPAD_8 if num_lock => keypad('x', "8"),
        key::NUMPAD_9 if num_lock => keypad('y', "9"),

        key::NUMPAD_DOT => modified("\x1b[3", '~'), // Delete.
        key::NUMPAD_0 => modified("\x1b[2", '~'),   // Insert.
        key::NUMPAD_1 => cursor('F'),               // End.
        key::NUMPAD_2 => cursor('B'),               // Down.
        key::NUMPAD_3 => "\x1b[6~".to_owned(),      // Page down.
        key::NUMPAD_4 => cursor('D'),               // Left.
        key::NUMPAD_6 => cursor('C'),               // Right.
        key::NUMPAD_7 => cursor('H'),               // Home.
        key::NUMPAD_8 => cursor('A'),               // Up.
        key::NUMPAD_9 => "\x1b[5~".to_owned(),      // Page up.

        _ => return None,
    })
}

fn with_modifiers(start: &str, modifiers: i32, last: char) -> String {
    const SHIFT_ALT: i32 = KEYMOD_SHIFT | KEYMOD_ALT;
    const SHIFT_CTRL: i32 = KEYMOD_SHIFT | KEYMOD_CTRL;
    const ALT_CTRL: i32 = KEYMOD_ALT | KEYMOD_CTRL;
    const ALL: i32 = SHIFT_ALT | KEYMOD_CTRL;

    let parameter = match modifiers {
        KEYMOD_SHIFT => 2,
        KEYMOD_ALT => 3,
        SHIFT_ALT => 4,
        KEYMOD_CTRL => 5,
        SHIFT_CTRL => 6,
        ALT_CTRL => 7,
        ALL => 8,
        _ => return format!("{start}{last}"),
    };
    format!("{start};{parameter}{last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(key: i32, modifiers: i32, cursor_app: bool, keypad_app: bool) -> Option<String> {
        find_code(key.into(), modifiers.into(), cursor_app, keypad_app).unwrap()
    }

    #[test]
    fn arrows_follow_the_cursor_mode_until_modified() {
        assert_eq!(sent(key::DPAD_UP, 0, false, false).unwrap(), "\x1b[A");
        assert_eq!(sent(key::DPAD_UP, 0, true, false).unwrap(), "\x1bOA");
        assert_eq!(
            sent(key::DPAD_UP, KEYMOD_CTRL | KEYMOD_ALT, true, false).unwrap(),
            "\x1b[1;7A"
        );
    }

    #[test]
    fn number_pad_depends_on_num_lock_and_keypad_mode() {
        assert_eq!(sent(key::NUMPAD_7, 0, false, false).unwrap(), "\x1b[H");
        assert_eq!(
            sent(key::NUMPAD_7, KEYMOD_NUM_LOCK, false, false).unwrap(),
            "7"
        );
        assert_eq!(
            sent(key::NUMPAD_7, KEYMOD_NUM_LOCK, false, true).unwrap(),
            "\x1bOw"
        );
    }

    #[test]
    fn keys_without_a_code_go_to_text_input() {
        assert_eq!(sent(key::SPACE, 0, false, false), None);
        assert_eq!(sent(key::SPACE, KEYMOD_CTRL, false, false).unwrap(), "\0");
        assert_eq!(sent(key::NUM_LOCK, 0, false, false), None);
        assert_eq!(sent(29, 0, false, false), None);
    }
}
