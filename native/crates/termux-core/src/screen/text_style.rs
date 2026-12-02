//! Style encoding for terminal cells — port of `TextStyle.java`.
//!
//! Effects, foreground and background colors are encoded into a 64 bit value,
//! stored for each cell in a terminal row. The bit layout:
//!
//! - 16 flags (11 currently used),
//! - 24 for the foreground color (only the first 9 bits if an indexed color),
//! - 24 for the background color (only the first 9 bits if an indexed color).

pub const CHARACTER_ATTRIBUTE_BOLD: i32 = 1;
pub const CHARACTER_ATTRIBUTE_ITALIC: i32 = 1 << 1;
pub const CHARACTER_ATTRIBUTE_UNDERLINE: i32 = 1 << 2;
pub const CHARACTER_ATTRIBUTE_BLINK: i32 = 1 << 3;
pub const CHARACTER_ATTRIBUTE_INVERSE: i32 = 1 << 4;
pub const CHARACTER_ATTRIBUTE_INVISIBLE: i32 = 1 << 5;
pub const CHARACTER_ATTRIBUTE_STRIKETHROUGH: i32 = 1 << 6;

/// Set by DECSCA (Select Character Protection Attribute) for characters that
/// only selective erase functions (DECSED/DECSEL) may erase.
pub const CHARACTER_ATTRIBUTE_PROTECTED: i32 = 1 << 7;

/// Dim colors. Also known as faint or half intensity.
pub const CHARACTER_ATTRIBUTE_DIM: i32 = 1 << 8;

/// If true (24-bit) color is used for the cell foreground.
const CHARACTER_ATTRIBUTE_TRUECOLOR_FOREGROUND: u64 = 1 << 9;
/// If true (24-bit) color is used for the cell background.
const CHARACTER_ATTRIBUTE_TRUECOLOR_BACKGROUND: u64 = 1 << 10;

/// If true, the cell represents a [`crate::screen::TerminalImage`] slice, not text.
pub const TERMINAL_BITMAP: u64 = 1 << 15;

pub const COLOR_INDEX_FOREGROUND: i32 = 256;
pub const COLOR_INDEX_BACKGROUND: i32 = 257;
pub const COLOR_INDEX_CURSOR: i32 = 258;

/// The 256 standard color entries and the three special (foreground,
/// background and cursor) ones.
pub const NUM_INDEXED_COLORS: i32 = 259;

/// Normal foreground and background colors and no effects.
pub const NORMAL: u64 = encode(COLOR_INDEX_FOREGROUND, COLOR_INDEX_BACKGROUND, 0);

/// The alpha channel bit pattern that marks an ARGB (24-bit) color.
const TRUE_COLOR_ALPHA_MASK: i32 = 0xff00_0000u32 as i32;

/// Encodes foreground, background colors and effects into a 64 bit style.
pub const fn encode(fore_color: i32, back_color: i32, effect: i32) -> u64 {
    let mut result = (effect as u64) & 0b111111111;

    if (TRUE_COLOR_ALPHA_MASK & fore_color) == TRUE_COLOR_ALPHA_MASK {
        // 24-bit color.
        result |=
            CHARACTER_ATTRIBUTE_TRUECOLOR_FOREGROUND | ((fore_color as u64 & 0x00ff_ffff) << 40);
    } else {
        // Indexed color.
        result |= ((fore_color as u64) & 0b111111111) << 40;
    }

    if (TRUE_COLOR_ALPHA_MASK & back_color) == TRUE_COLOR_ALPHA_MASK {
        // 24-bit color.
        result |=
            CHARACTER_ATTRIBUTE_TRUECOLOR_BACKGROUND | ((back_color as u64 & 0x00ff_ffff) << 16);
    } else {
        // Indexed color.
        result |= ((back_color as u64) & 0b111111111) << 16;
    }

    result
}

pub fn decode_fore_color(style: u64) -> i32 {
    if style & CHARACTER_ATTRIBUTE_TRUECOLOR_FOREGROUND == 0 {
        ((style >> 40) & 0b111111111) as i32
    } else {
        TRUE_COLOR_ALPHA_MASK | ((style >> 40) & 0x00ff_ffff) as i32
    }
}

pub fn decode_back_color(style: u64) -> i32 {
    if style & CHARACTER_ATTRIBUTE_TRUECOLOR_BACKGROUND == 0 {
        ((style >> 16) & 0b111111111) as i32
    } else {
        TRUE_COLOR_ALPHA_MASK | ((style >> 16) & 0x00ff_ffff) as i32
    }
}

pub fn decode_effect(style: u64) -> i32 {
    (style & 0b11111111111) as i32
}

pub fn encode_terminal_bitmap(num: i32, x: i32, y: i32) -> u64 {
    ((x as u64) << 48) | ((y as u64) << 32) | ((num as u64) << 16) | TERMINAL_BITMAP
}

pub fn is_terminal_bitmap(style: u64) -> bool {
    style & TERMINAL_BITMAP != 0
}

/// The bitmap num, x or y may be `0`, so only return a value (especially `0`)
/// if the bitmap bit is set.
pub fn get_terminal_bitmap_num(style: u64) -> i32 {
    if is_terminal_bitmap(style) {
        ((style & 0xffff_0000) >> 16) as i32
    } else {
        -1
    }
}

pub fn get_terminal_bitmap_x(style: u64) -> i32 {
    if is_terminal_bitmap(style) {
        ((style >> 48) & 0xfff) as i32
    } else {
        -1
    }
}

pub fn get_terminal_bitmap_y(style: u64) -> i32 {
    if is_terminal_bitmap(style) {
        ((style >> 32) & 0xfff) as i32
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_EFFECTS: [i32; 10] = [
        0,
        CHARACTER_ATTRIBUTE_BOLD,
        CHARACTER_ATTRIBUTE_ITALIC,
        CHARACTER_ATTRIBUTE_UNDERLINE,
        CHARACTER_ATTRIBUTE_BLINK,
        CHARACTER_ATTRIBUTE_INVERSE,
        CHARACTER_ATTRIBUTE_INVISIBLE,
        CHARACTER_ATTRIBUTE_STRIKETHROUGH,
        CHARACTER_ATTRIBUTE_PROTECTED,
        CHARACTER_ATTRIBUTE_DIM,
    ];

    #[test]
    fn encoding_single() {
        for &fx in &ALL_EFFECTS {
            for fg in 0..NUM_INDEXED_COLORS {
                for bg in 0..NUM_INDEXED_COLORS {
                    let encoded = encode(fg, bg, fx);
                    assert_eq!(fg, decode_fore_color(encoded));
                    assert_eq!(bg, decode_back_color(encoded));
                    assert_eq!(fx, decode_effect(encoded));
                }
            }
        }
    }

    #[test]
    fn encoding_24bit() {
        let values = [255, 240, 127, 1, 0];
        for &red in &values {
            for &green in &values {
                for &blue in &values {
                    let argb = TRUE_COLOR_ALPHA_MASK | (red << 16) | (green << 8) | blue;
                    let encoded = encode(argb, 0, 0);
                    assert_eq!(argb, decode_fore_color(encoded));
                    let encoded = encode(0, argb, 0);
                    assert_eq!(argb, decode_back_color(encoded));
                }
            }
        }
    }

    #[test]
    fn encoding_combinations() {
        for &f1 in &ALL_EFFECTS {
            for &f2 in &ALL_EFFECTS {
                let combined = f1 | f2;
                assert_eq!(combined, decode_effect(encode(0, 0, combined)));
            }
        }
    }

    #[test]
    fn encoding_strike_through() {
        let encoded = encode(
            COLOR_INDEX_FOREGROUND,
            COLOR_INDEX_BACKGROUND,
            CHARACTER_ATTRIBUTE_STRIKETHROUGH,
        );
        assert_ne!(
            0,
            decode_effect(encoded) & CHARACTER_ATTRIBUTE_STRIKETHROUGH
        );
    }

    #[test]
    fn encoding_protected() {
        let encoded = encode(
            COLOR_INDEX_FOREGROUND,
            COLOR_INDEX_BACKGROUND,
            CHARACTER_ATTRIBUTE_STRIKETHROUGH,
        );
        assert_eq!(0, decode_effect(encoded) & CHARACTER_ATTRIBUTE_PROTECTED);

        let encoded = encode(
            COLOR_INDEX_FOREGROUND,
            COLOR_INDEX_BACKGROUND,
            CHARACTER_ATTRIBUTE_STRIKETHROUGH | CHARACTER_ATTRIBUTE_PROTECTED,
        );
        assert_ne!(0, decode_effect(encoded) & CHARACTER_ATTRIBUTE_PROTECTED);
    }
}
