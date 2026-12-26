//! Decisions of the extra keys, the session list and the shortcuts. The Java
//! classes keep the calls to Android.
//!
//! The Rust port of `src/main/java/reference/InterfaceLogicReference.java`.

#![forbid(unsafe_code)]

/// What a touch on an extra key does. The values are added up.
const HIGHLIGHT: i64 = 1;
const START_TIMERS: i64 = 2;
const STOP_TIMERS: i64 = 4;
const REMOVE_HIGHLIGHT: i64 = 8;
const SHOW_POPUP: i64 = 16;
const CLOSE_POPUP: i64 = 32;
const PRESS_POPUP_KEY: i64 = 64;
const PRESS_KEY: i64 = 128;

/// The state of ctrl, alt, shift or fn. The values are added up.
const CREATED: i64 = 1;
const ACTIVE: i64 = 2;
const LOCKED: i64 = 4;
/// Added by [`read_special_button`].
const PRESSED: i64 = 8;

/// The kinds of results of [`fn_key`], above the lowest 24 bits.
const KEY: i64 = 1 << 24;
const CHARACTER: i64 = 2 << 24;
const ALT_CHARACTER: i64 = 3 << 24;
const SHOW_VOLUME: i64 = 4 << 24;
const TOGGLE_TOOLBAR: i64 = 5 << 24;

/// Codes of `KeyEvent`.
mod key {
    pub const UP: i64 = 19;
    pub const DOWN: i64 = 20;
    pub const LEFT: i64 = 21;
    pub const RIGHT: i64 = 22;
    pub const VOLUME_UP: i64 = 24;
    pub const VOLUME_DOWN: i64 = 25;
    pub const TAB: i64 = 61;
    pub const PAGE_UP: i64 = 92;
    pub const PAGE_DOWN: i64 = 93;
    pub const INSERT: i64 = 124;
    pub const F1: i64 = 131;
    pub const F10: i64 = 140;
}

/// How long to hold a key until it repeats, in milliseconds.
pub fn long_press_timeout(long_press_duration: i64) -> Result<i64, String> {
    Ok(match long_press_duration {
        200..=3000 => long_press_duration,
        _ => 400,
    })
}

/// The time between repeated keys. As in the original, the old value is checked
/// and not the new one.
pub fn long_press_repeat_delay(old: i64, new: i64) -> Result<i64, String> {
    Ok(if (5..=2000).contains(&old) { new } else { 80 })
}

/// What a touch event on an extra key does. `y` is negative above the key.
pub fn extra_key_touch(
    action: i64,
    y: f64,
    has_popup: bool,
    popup_shown: bool,
    long_press_count: i64,
) -> Result<i64, String> {
    const DOWN: i64 = 0;
    const UP: i64 = 1;
    const MOVE: i64 = 2;
    const CANCEL: i64 = 3;

    let release = REMOVE_HIGHLIGHT | STOP_TIMERS;
    Ok(match action {
        DOWN => HIGHLIGHT | START_TIMERS,
        MOVE if has_popup && !popup_shown && y < 0.0 => release | SHOW_POPUP,
        MOVE if has_popup && popup_shown && y > 0.0 => HIGHLIGHT | CLOSE_POPUP,
        CANCEL => release,
        UP if popup_shown && has_popup => release | CLOSE_POPUP | PRESS_POPUP_KEY,
        UP if popup_shown => release | CLOSE_POPUP,
        UP if long_press_count == 0 => release | PRESS_KEY,
        UP => release,
        _ => 0,
    })
}

/// A tap switches a special key on or off, which also unlocks it.
pub fn tap_special_button(state: i64) -> Result<i64, String> {
    Ok(if state & ACTIVE != 0 {
        state & CREATED
    } else {
        state & (CREATED | LOCKED) | ACTIVE
    })
}

/// Holding a special key locks it, or switches it off if it was on.
pub fn hold_special_button(state: i64) -> Result<i64, String> {
    Ok(if state & ACTIVE != 0 {
        state & CREATED
    } else {
        state & CREATED | ACTIVE | LOCKED
    })
}

/// Whether a special key is pressed, together with its state after that. Reading
/// uses up a key that is not locked.
pub fn read_special_button(state: i64, use_up: bool) -> Result<i64, String> {
    let state = state & (CREATED | ACTIVE | LOCKED);
    if state & CREATED == 0 || state & ACTIVE == 0 {
        return Ok(state);
    }
    Ok(if use_up && state & LOCKED == 0 {
        CREATED | PRESSED
    } else {
        state | PRESSED
    })
}

/// The keys that a macro such as `CTRL c ALT x` presses. Each follows a hexadecimal
/// digit with its modifiers: 1 is ctrl, 2 alt, 4 shift and 8 fn.
pub fn macro_keys(text: String) -> Result<Vec<String>, String> {
    let mut keys: Vec<&str> = text.split(' ').collect();
    // `String.split()` drops empty texts at the end, but keeps an empty input.
    if keys.len() > 1 {
        while keys.last().is_some_and(|key| key.is_empty()) {
            keys.pop();
        }
    }
    let mut pressed = Vec::new();
    let mut modifiers = 0;
    for key in keys {
        match key {
            "CTRL" => modifiers |= 1,
            "ALT" => modifiers |= 2,
            "SHIFT" => modifiers |= 4,
            "FN" => modifiers |= 8,
            _ => {
                pressed.push(format!("{modifiers:x}{key}"));
                modifiers = 0;
            }
        }
    }
    Ok(pressed)
}

/// The meta state of a `KeyEvent`: each modifier, and that its left key is down.
pub fn extra_key_meta_state(
    ctrl: bool,
    alt: bool,
    shift: bool,
    function: bool,
) -> Result<i64, String> {
    let flag = |down: bool, bits: i64| if down { bits } else { 0 };
    Ok(flag(ctrl, 0x3000) | flag(alt, 0x12) | flag(shift, 0x41) | flag(function, 0x8))
}

/// The height of the toolbar for its rows of keys.
pub fn toolbar_height(default_height: f64, rows: i64, scale_factor: f64) -> Result<i64, String> {
    let height = default_height as f32 * rows as f32 * scale_factor as f32;
    // `Math.round()` rounds a half up, also below 0.
    Ok(i64::from((f64::from(height) + 0.5).floor() as i32))
}

/// The number of a session as the user sees it, which overflows as an `int`.
fn number(index: i64) -> i32 {
    (index as i32).wrapping_add(1)
}

/// The text of a session in the drawer: its number and name, and its title below.
pub fn session_label(position: i64, name: String, title: String) -> Result<String, String> {
    let line_break = if name.is_empty() || title.is_empty() {
        ""
    } else {
        "\n"
    };
    Ok(format!("[{}] {name}{line_break}{title}", number(position)))
}

/// Where the bold part of [`session_label`] ends, in UTF-16 units.
pub fn session_label_bold_length(position: i64, name: String) -> Result<i64, String> {
    let bold = format!("[{}] {name}", number(position));
    Ok(bold.encode_utf16().count() as i64)
}

/// How a session looks in the drawer: 1 is struck through and 2 is red, added up.
pub fn session_label_style(running: bool, exit_status: i64) -> Result<i64, String> {
    Ok(match (running, exit_status) {
        (true, _) => 0,
        (false, 0) => 1,
        (false, _) => 3,
    })
}

/// The text shown for a moment when the session changes. An empty name puts the
/// title on its own line, no name does not.
pub fn session_toast(
    index: i64,
    has_name: bool,
    name: String,
    title: String,
) -> Result<String, String> {
    let mut toast = format!("[{}]", number(index));
    if has_name && !name.is_empty() {
        toast.push(' ');
        toast.push_str(&name);
    }
    if !title.is_empty() {
        toast.push(if has_name { '\n' } else { ' ' });
        toast.push_str(&title);
    }
    Ok(toast)
}

/// The session after or before another one. The last one is next to the first one.
pub fn next_session(index: i64, size: i64, forward: bool) -> Result<i64, String> {
    let (index, size) = (index as i32, size as i32);
    let next = if forward {
        Some(index.wrapping_add(1))
            .filter(|&next| next < size)
            .unwrap_or(0)
    } else {
        Some(index.wrapping_sub(1))
            .filter(|&previous| previous >= 0)
            .unwrap_or(size.wrapping_sub(1))
    };
    Ok(next.into())
}

/// The session to show after one was removed from `index`, -1 if none is left.
pub fn session_after_removal(index: i64, size: i64) -> Result<i64, String> {
    Ok(if size == 0 {
        -1
    } else if index >= size {
        (size as i32).wrapping_sub(1).into()
    } else {
        index
    })
}

/// Whether a finished session closes without waiting for the enter key. 130 is
/// the status after ctrl+c. A television has no enter key.
pub fn closes_when_finished(
    is_television: bool,
    sessions: i64,
    exit_status: i64,
    has_pending_result: bool,
) -> Result<bool, String> {
    Ok(has_pending_result
        || if is_television {
            sessions > 1
        } else {
            matches!(exit_status, 0 | 130)
        })
}

/// What ctrl+alt with a key does, see `InterfaceJni` in Java.
pub fn keyboard_shortcut(
    key_code: i64,
    character: i64,
    character_with_shift: i64,
) -> Result<i64, String> {
    let is = |expected: char| character == i64::from(u32::from(expected));
    let index = character - i64::from(b'1');
    Ok(match key_code {
        key::DOWN => 1,
        _ if is('n') => 1,
        key::UP => 2,
        _ if is('p') => 2,
        key::RIGHT => 3,
        key::LEFT => 4,
        _ if is('k') => 5,
        _ if is('m') => 6,
        _ if is('r') => 7,
        _ if is('c') => 8,
        _ if is('u') => 9,
        _ if is('v') => 10,
        _ if is('+') || character_with_shift == i64::from(b'+') => 11,
        _ if is('-') => 12,
        _ if (0..9).contains(&index) => 100 + index,
        _ => 0,
    })
}

/// What a volume key is used for: 1 is ctrl, 2 is fn and 0 the volume.
pub fn volume_key(disabled: bool, from_keyboard: bool, key_code: i64) -> Result<i64, String> {
    Ok(match key_code {
        _ if disabled || from_keyboard => 0,
        key::VOLUME_DOWN => 1,
        key::VOLUME_UP => 2,
        _ => 0,
    })
}

/// What a character does while fn is down, 0 if nothing.
pub fn fn_key(code_point: i64) -> Result<i64, String> {
    // The dotted capital I and the Kelvin sign also have an ASCII letter in lower case.
    let character = u32::try_from(code_point).ok().and_then(char::from_u32);
    let Some(character) = character.and_then(|character| character.to_lowercase().next()) else {
        return Ok(0);
    };
    let text = |character: char| i64::from(u32::from(character));
    Ok(match character {
        'w' => KEY | key::UP,
        'a' => KEY | key::LEFT,
        's' => KEY | key::DOWN,
        'd' => KEY | key::RIGHT,
        'p' => KEY | key::PAGE_UP,
        'n' => KEY | key::PAGE_DOWN,
        't' => KEY | key::TAB,
        'i' => KEY | key::INSERT,
        'h' => CHARACTER | text('~'),
        'u' => CHARACTER | text('_'),
        'l' => CHARACTER | text('|'),
        '1'..='9' => KEY | (key::F1 + text(character) - text('1')),
        '0' => KEY | key::F10,
        // Escape, and ctrl+. of a terminal
        'e' => CHARACTER | 27,
        '.' => CHARACTER | 28,
        // Jump a word back or forward in readline, and run a command in emacs
        'b' | 'f' | 'x' => ALT_CHARACTER | text(character),
        'v' => SHOW_VOLUME,
        'q' | 'k' => TOGGLE_TOOLBAR,
        _ => 0,
    })
}

/// Whether a pinch makes the text larger (1) or smaller (-1), 0 if it is too small.
pub fn font_size_step(scale: f64) -> Result<i64, String> {
    let scale = scale as f32;
    Ok(if scale > 1.1 {
        1
    } else if scale < 0.9 {
        -1
    } else {
        0
    })
}

/// What the key that toggles the keyboard does: 1 disables the keyboard, 2 enables
/// and shows it, 3 shows it later, 4 keeps it disabled and 5 shows or hides it.
pub fn soft_keyboard_toggle(
    toggle_disables: bool,
    is_disabled: bool,
    is_enabled_in_settings: bool,
    show_with_delay: bool,
) -> Result<i64, String> {
    Ok(match (toggle_disables, is_disabled) {
        (true, false) => 1,
        (true, true) if show_with_delay => 3,
        (true, true) => 2,
        (false, _) if is_enabled_in_settings => 5,
        (false, _) => 4,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_is_used_up_and_a_lock_is_not() {
        let tapped = tap_special_button(CREATED).unwrap();
        assert_eq!(read_special_button(tapped, true), Ok(CREATED | PRESSED));
        let held = hold_special_button(CREATED).unwrap();
        assert_eq!(read_special_button(held, true), Ok(held | PRESSED));
        assert_eq!(tap_special_button(held), Ok(CREATED));
    }

    #[test]
    fn a_macro_applies_modifiers_to_the_next_key_only() {
        let keys = macro_keys("CTRL ALT x y  ".into()).unwrap();
        assert_eq!(keys, ["3x", "0y"]);
        assert_eq!(macro_keys(String::new()).unwrap(), ["0"]);
        assert!(macro_keys("  ".into()).unwrap().is_empty());
    }

    #[test]
    fn sliding_up_opens_the_popup_and_releasing_presses_it() {
        let shown = extra_key_touch(2, -1.0, true, false, 0).unwrap();
        assert_ne!(shown & SHOW_POPUP, 0);
        let released = extra_key_touch(1, -1.0, true, true, 0).unwrap();
        assert_ne!(released & PRESS_POPUP_KEY, 0);
        assert_eq!(released & PRESS_KEY, 0);
    }

    #[test]
    fn sessions_go_round() {
        assert_eq!(next_session(2, 3, true), Ok(0));
        assert_eq!(next_session(0, 3, false), Ok(2));
        assert_eq!(session_after_removal(3, 3), Ok(2));
        assert_eq!(session_after_removal(0, 0), Ok(-1));
    }

    #[test]
    fn the_bold_part_of_a_label_is_counted_like_java() {
        let label = session_label(0, "😀".into(), "vim".into()).unwrap();
        assert_eq!(label, "[1] 😀\nvim");
        assert_eq!(session_label_bold_length(0, "😀".into()), Ok(6));
    }
}
