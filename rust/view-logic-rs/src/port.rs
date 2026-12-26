//! Decisions of `TerminalView`, which keeps the calls to Android: what a key sends,
//! how many cells fit and where the view is scrolled to.
//!
//! The Rust port of `src/main/java/reference/ViewLogicReference.java`. Rows, columns
//! and key codes are `int` in Java, so sums wrap at 32 bits.

#![forbid(unsafe_code)]

/// Set in the result of [`soft_key`] if the control key is held.
pub const CONTROL: i64 = 1 << 24;

/// Set in the result of [`screen_update`], below the row.
pub const STOP_SELECTION: i64 = 1;
pub const MOVE_SELECTION: i64 = 2;
pub const SHOW_SCROLL_BAR: i64 = 4;

/// The smallest terminal, also if fewer cells fit.
const MIN_CELLS: i32 = 4;

// Bits of `KeyEvent.getMetaState()`.
const META_SHIFT: i32 = 0x01 | 0x40;
const META_ALT_ON: i32 = 0x02;
const META_FUNCTION_ON: i32 = 0x08;
const META_ALT_LEFT_ON: i32 = 0x10;
const META_ALT_RIGHT_ON: i32 = 0x20;
const META_CTRL_MASK: i32 = 0x7000;
const META_NUM_LOCK_ON: i32 = 0x20_0000;

// Modifiers of `KeyHandler`.
const KEYMOD_ALT: i32 = i32::MIN;
const KEYMOD_CTRL: i32 = 0x4000_0000;
const KEYMOD_SHIFT: i32 = 0x2000_0000;
const KEYMOD_NUM_LOCK: i32 = 0x1000_0000;

/// A character of the soft keyboard as a key: some keyboards send control
/// characters for a key with control, and a line feed for enter.
pub fn soft_key(code_point: i64) -> Result<i64, String> {
    const ESCAPE: i64 = 27;
    if code_point > 31 || code_point == ESCAPE {
        return Ok(code_point);
    }
    let key = match code_point {
        10 => i64::from(b'\r') + 96,
        28..=31 => code_point + 64,
        _ => code_point + 96,
    };
    Ok(key | CONTROL)
}

/// What a key sends to the terminal. Nothing is sent for a negative result.
pub fn terminal_code_point(
    event_source: i64,
    code_point: i64,
    control_down: bool,
) -> Result<i64, String> {
    let code_point = match u8::try_from(code_point) {
        Ok(key) if control_down => i64::from(with_control(key)),
        _ => code_point,
    };
    // Bluetooth keyboards send characters that look like the ones of ASCII, which
    // programs expect. Virtual and soft keyboards have no positive source.
    Ok(match code_point {
        0x02DC if event_source > 0 => i64::from(b'~'),
        0x02CB if event_source > 0 => i64::from(b'`'),
        0x02C6 if event_source > 0 => i64::from(b'^'),
        _ => code_point,
    })
}

fn with_control(key: u8) -> u8 {
    match key {
        b'a'..=b'z' => key - b'a' + 1,
        b'A'..=b'Z' => key - b'A' + 1,
        b' ' | b'2' => 0,
        b'[' | b'3' => 27,
        b'\\' | b'4' => 28,
        b']' | b'5' => 29,
        b'^' | b'6' => 30,
        b'_' | b'7' | b'/' => 31,
        b'8' => 127,
        _ => key,
    }
}

/// The modifiers for `KeyHandler`.
pub fn key_modifiers(
    meta_state: i64,
    control_down: bool,
    left_alt_down: bool,
    shift_down: bool,
) -> Result<i64, String> {
    let meta_state = meta_state as i32;
    let modifiers = [
        (control_down, KEYMOD_CTRL),
        (left_alt_down || meta_state & META_ALT_ON != 0, KEYMOD_ALT),
        (shift_down, KEYMOD_SHIFT),
        (meta_state & META_NUM_LOCK_ON != 0, KEYMOD_NUM_LOCK),
    ];
    let held = modifiers.iter().filter(|(held, _)| *held);
    Ok(held.fold(0, |all, (_, modifier)| all | modifier).into())
}

/// The meta state that chooses the character of a key. The terminal handles control
/// and the left alt key itself, while the right one composes characters.
pub fn character_meta_state(
    meta_state: i64,
    shift_down: bool,
    fn_down: bool,
) -> Result<i64, String> {
    let mut state = meta_state as i32 & !META_CTRL_MASK;
    if state & META_ALT_RIGHT_ON == 0 {
        state &= !(META_ALT_ON | META_ALT_LEFT_ON);
    }
    if shift_down {
        state |= META_SHIFT;
    }
    if fn_down {
        state |= META_FUNCTION_ON;
    }
    Ok(state.into())
}

pub fn grid_columns(view_width: i64, font_width: f64) -> Result<i64, String> {
    let columns = (view_width as i32 as f32 / font_width as f32) as i32;
    Ok(columns.max(MIN_CELLS).into())
}

pub fn grid_rows(
    view_height: i64,
    line_spacing: i64,
    line_spacing_and_ascent: i64,
) -> Result<i64, String> {
    if line_spacing == 0 {
        return Err("ArithmeticException: divide by zero".to_owned());
    }
    let height = (view_height as i32).wrapping_sub(line_spacing_and_ascent as i32);
    let rows = height.wrapping_div(line_spacing as i32);
    Ok(rows.max(MIN_CELLS).into())
}

/// Where a session was scrolled to, if it still has those rows. The rows of the
/// history have negative numbers.
pub fn restored_top_row(cached_top_row: i64, rows_in_history: i64) -> Result<i64, String> {
    let is_kept = cached_top_row as i32 >= (rows_in_history as i32).wrapping_neg();
    Ok(if is_kept { cached_top_row } else { 0 })
}

pub fn scrolled_top_row(top_row: i64, rows_down: i64, rows_in_history: i64) -> Result<i64, String> {
    let first = (rows_in_history as i32).wrapping_neg();
    let row = (top_row as i32).wrapping_add(rows_down as i32);
    Ok(row.max(first).min(0).into())
}

/// What new output does to the view: the new top row times 8, plus [`STOP_SELECTION`],
/// [`MOVE_SELECTION`] and [`SHOW_SCROLL_BAR`].
///
/// The view follows the output, except while text is selected or scrolling is
/// disabled: then it stays at its text until that leaves the history.
pub fn screen_update(
    top_row: i64,
    rows_in_history: i64,
    scroll_counter: i64,
    selecting: bool,
    auto_scroll_disabled: bool,
    skip_scrolling: bool,
) -> Result<i64, String> {
    let history = rows_in_history as i32;
    let scrolled = scroll_counter as i32;
    let first = history.wrapping_neg();
    let mut top_row = (top_row as i32).max(first);
    let mut follow = !skip_scrolling;
    let mut calls = 0;
    if selecting || auto_scroll_disabled {
        if top_row.wrapping_neg().wrapping_add(scrolled) <= history {
            top_row = top_row.wrapping_sub(scrolled);
            calls |= MOVE_SELECTION;
            follow = false;
        } else {
            if selecting {
                calls |= STOP_SELECTION;
            }
            if auto_scroll_disabled {
                top_row = first;
                follow = false;
            }
        }
    }
    if follow {
        // Typing moves the view by single rows, which needs no scroll bar.
        if top_row < -3 {
            calls |= SHOW_SCROLL_BAR;
        }
        top_row = 0;
    }
    Ok(i64::from(top_row) * 8 + calls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_of_a_soft_keyboard_becomes_control_m() {
        let key = soft_key(10).unwrap();
        assert_eq!(key, i64::from(b'm') | CONTROL);
        assert_eq!(terminal_code_point(0, key & !CONTROL, true), Ok(13));
        assert_eq!(soft_key(27), Ok(27));
        assert_eq!(soft_key(0x633), Ok(0x633));
    }

    #[test]
    fn only_hardware_keyboards_are_corrected() {
        assert_eq!(terminal_code_point(3, 0x02DC, false), Ok(0x7E));
        assert_eq!(terminal_code_point(0, 0x02DC, false), Ok(0x02DC));
        assert_eq!(terminal_code_point(0, -1, true), Ok(-1));
    }

    #[test]
    fn the_right_alt_key_composes_characters() {
        assert_eq!(character_meta_state(0x22, false, false), Ok(0x22));
        assert_eq!(character_meta_state(0x12, false, false), Ok(0));
        assert_eq!(character_meta_state(0x7000, true, true), Ok(0x49));
    }

    #[test]
    fn a_terminal_has_at_least_four_cells() {
        assert_eq!(grid_columns(1080, 19.2), Ok(56));
        assert_eq!(grid_columns(10, 19.2), Ok(4));
        assert_eq!(grid_rows(1000, 40, 8), Ok(24));
        assert!(grid_rows(1000, 0, 8).is_err());
    }

    #[test]
    fn scrolling_ends_at_the_history_and_the_screen() {
        assert_eq!(scrolled_top_row(-5, -10, 8), Ok(-8));
        assert_eq!(scrolled_top_row(-5, 10, 8), Ok(0));
        assert_eq!(restored_top_row(-9, 8), Ok(0));
        assert_eq!(restored_top_row(-8, 8), Ok(-8));
    }

    #[test]
    fn output_moves_the_view_unless_text_is_selected() {
        assert_eq!(
            screen_update(-9, 20, 2, false, false, false),
            Ok(SHOW_SCROLL_BAR)
        );
        assert_eq!(
            screen_update(-9, 20, 2, true, false, false),
            Ok(-11 * 8 + MOVE_SELECTION)
        );
        assert_eq!(
            screen_update(-20, 20, 2, true, false, false),
            Ok(STOP_SELECTION | SHOW_SCROLL_BAR)
        );
        assert_eq!(
            screen_update(-20, 20, 2, true, true, false),
            Ok(-20 * 8 + STOP_SELECTION)
        );
    }
}
