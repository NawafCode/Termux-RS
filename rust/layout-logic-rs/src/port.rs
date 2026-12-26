//! Decisions on the space around the terminal. The Java classes keep the views
//! and the times.
//!
//! The Rust port of `src/main/java/reference/LayoutLogicReference.java`.

#![forbid(unsafe_code)]

/// What to change after a layout. The values are added up.
const SET_NOW: i64 = 1;
const RESET_IN_NEXT_MEASURE: i64 = 2;
const RESTORE_IN_NEXT_MEASURE: i64 = 4;
const STORE_RESET_TIME: i64 = 8;
const STORE_EXTRA_RESET_TIME: i64 = 16;
const FORGET_MARGIN: i64 = 32;
const STORE_MARGIN: i64 = 64;

/// A margin is not reset again within this time, in milliseconds. Setting a margin
/// causes another layout, so two layouts could keep undoing each other, for example
/// while the divider of a split screen moves.
const RESET_DELAY: i64 = 40;

/// Decides on the margin that keeps the bottom of the app above the keyboard.
/// Returns the changes and the margin they use.
#[expect(clippy::too_many_arguments, reason = "the arguments of the original")]
pub fn bottom_margin(
    window_left: i64,
    window_top: i64,
    window_right: i64,
    window_bottom: i64,
    view_left: i64,
    view_bottom: i64,
    bottom_margin: i64,
    since_reset: i64,
    since_extra_reset: i64,
) -> Result<Vec<i64>, String> {
    let hidden = i64::from((view_bottom as i32).wrapping_sub(window_bottom as i32));
    let is_visible = window_left < window_right
        && window_top < window_bottom
        && window_left <= view_left
        && window_bottom >= view_bottom;

    if !is_visible {
        // A margin that does not help is wrong, so start again without one. This
        // happens when the extra keys are switched on or off.
        let margin = if bottom_margin > 0 && hidden != bottom_margin {
            0
        } else {
            hidden.max(0)
        };
        let is_needed = bottom_margin != hidden || hidden > 0;
        let changes = if is_needed { SET_NOW + STORE_MARGIN } else { 0 };
        return Ok(vec![changes, margin]);
    }

    let changes = if hidden == 0 && bottom_margin > 0 {
        // Visible because of the margin. Measure without it next time: if the layout
        // changes again, such as for the symbols of the keyboard, Android would add
        // the margin below a position that is already above the keyboard.
        if since_reset > RESET_DELAY {
            STORE_RESET_TIME + RESET_IN_NEXT_MEASURE
        } else {
            0
        }
    } else if hidden < 0 && since_extra_reset > RESET_DELAY {
        // The last margin is too large, such as after a change of the keyboard.
        STORE_EXTRA_RESET_TIME + FORGET_MARGIN + SET_NOW
    } else if bottom_margin != 0 {
        SET_NOW
    } else {
        // The keyboard probably has the same size next time, so its margin can be
        // there from the first layout.
        RESTORE_IN_NEXT_MEASURE
    };
    Ok(vec![changes, 0])
}

/// The height of the app in full screen, where Android does not make room for
/// the keyboard.
pub fn full_screen_height(
    usable_height_sans_keyboard: i64,
    usable_height_now: i64,
    nav_bar_height: i64,
) -> Result<i64, String> {
    let full = usable_height_sans_keyboard as i32;
    let difference = full.wrapping_sub(usable_height_now as i32);
    let has_keyboard = difference > full / 4;
    Ok(i64::from(if has_keyboard {
        full.wrapping_sub(difference)
            .wrapping_add(nav_bar_height as i32)
    } else {
        full
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn margin(hidden: i64, margin: i64, since_reset: i64) -> Vec<i64> {
        bottom_margin(0, 128, 1080, 1500, 0, 1500 + hidden, margin, since_reset, 0).unwrap()
    }

    #[test]
    fn makes_room_for_the_keyboard() {
        assert_eq!(margin(900, 0, 0), [SET_NOW + STORE_MARGIN, 900]);
        // The margin did not help
        assert_eq!(margin(63, 900, 0), [SET_NOW + STORE_MARGIN, 0]);
    }

    #[test]
    fn resets_the_margin_once_in_a_while() {
        assert_eq!(margin(0, 900, 40), [0, 0]);
        assert_eq!(
            margin(0, 900, 41),
            [STORE_RESET_TIME + RESET_IN_NEXT_MEASURE, 0]
        );
        assert_eq!(margin(0, 0, 41), [RESTORE_IN_NEXT_MEASURE, 0]);
    }

    #[test]
    fn shrinks_full_screen_for_the_keyboard() {
        assert_eq!(full_screen_height(2400, 1500, 63), Ok(1563));
        assert_eq!(full_screen_height(2400, 1800, 63), Ok(2400));
    }
}
