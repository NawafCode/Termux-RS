//! Terminal display widths (`wcwidth`) — port of `WcWidth.java`.
//!
//! Character width in terminal cells: 0 (zero width, e.g. combining marks),
//! 1 or 2 (wide East Asian characters). `WcWidth.java` reads the widths from
//! [`packed_widths`].

use std::sync::LazyLock;

use crate::wcwidth_tables::{WIDE_EASTASIAN, ZERO_WIDTH};

/// Code points without a width that are not in `ZERO_WIDTH`.
const ZERO_WIDTH_SPECIAL: [(u32, u32); 6] = [
    // C0/C1 control characters. Termux returns 0 instead of the traditional
    // wcwidth -1.
    (0, 0x1F),
    (0x7F, 0x9F),
    (0x034F, 0x034F),
    (0x200B, 0x200F),
    (0x2028, 0x202E),
    (0x2060, 0x2063),
];

/// The terminal display width of a code point: 0, 1 or 2.
#[inline]
pub fn width(c: char) -> usize {
    if matches!(c, ' '..='~') {
        return 1;
    }
    let c = c as usize;
    usize::from(packed_widths()[c / 4] >> ((c % 4) * 2) & 0b11)
}

/// The widths of all code points, with four of them in each byte and the lowest
/// in its lowest bits.
///
/// Java keeps a copy to look widths up in, since a native call for every character
/// would cost more than the lookup.
pub fn packed_widths() -> &'static [u8] {
    static WIDTHS: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let mut widths = vec![0b01_01_01_01; (char::MAX as usize + 1) / 4];
        let mut set = |ranges: &[(u32, u32)], width: u8| {
            for &(start, end) in ranges {
                for code_point in start..=end {
                    let shift = (code_point % 4) * 2;
                    let byte = &mut widths[code_point as usize / 4];
                    *byte = *byte & !(0b11 << shift) | width << shift;
                }
            }
        };
        set(WIDE_EASTASIAN, 2);
        set(ZERO_WIDTH, 0);
        set(&ZERO_WIDTH_SPECIAL, 0);
        widths
    });
    &WIDTHS
}

/// The number of zero-width code points in `text[start..end]`.
pub fn zero_width_chars_count(text: &[char], start: usize, end: usize) -> usize {
    if start >= text.len() {
        return 0;
    }

    let mut count = 0;
    for &c in text.iter().take(end.min(text.len())).skip(start) {
        if width(c) == 0 {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_width_is(expected: usize, code_point: u32) {
        let c = char::from_u32(code_point).expect("valid code point");
        assert_eq!(expected, width(c), "U+{code_point:04X}");
    }

    #[test]
    fn widths_match_the_tables() {
        let within = |table: &[(u32, u32)], code_point: u32| {
            table
                .binary_search_by(|&(start, end)| {
                    if end < code_point {
                        std::cmp::Ordering::Less
                    } else if start > code_point {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok()
        };
        assert_eq!(0x11_0000 / 4, packed_widths().len());
        for c in '\0'..=char::MAX {
            let code_point = c as u32;
            let expected =
                if within(&ZERO_WIDTH_SPECIAL, code_point) || within(ZERO_WIDTH, code_point) {
                    0
                } else if within(WIDE_EASTASIAN, code_point) {
                    2
                } else {
                    1
                };
            assert_eq!(expected, width(c), "U+{code_point:04X}");
        }
        // Half a surrogate pair takes a cell, as in Java.
        assert!(packed_widths()[0xD800 / 4..0xE000 / 4]
            .iter()
            .all(|&widths| widths == 0b01_01_01_01));
    }

    #[test]
    fn printable_ascii() {
        for i in 0x20..=0x7E {
            assert_width_is(1, i);
        }
    }

    #[test]
    fn some_width_one() {
        assert_width_is(1, 'å' as u32);
        assert_width_is(1, 'ä' as u32);
        assert_width_is(1, 'ö' as u32);
        assert_width_is(1, 0x23F2);
    }

    #[test]
    fn some_wide() {
        assert_width_is(2, 'Ａ' as u32);
        assert_width_is(2, 'Ｂ' as u32);
        assert_width_is(2, 'Ｃ' as u32);
        assert_width_is(2, '中' as u32);
        assert_width_is(2, '文' as u32);

        assert_width_is(2, 0x679C);
        assert_width_is(2, 0x679D);

        assert_width_is(2, 0x2070E);
        assert_width_is(2, 0x20731);

        assert_width_is(1, 0x1F781);
    }

    #[test]
    fn some_non_wide() {
        assert_width_is(1, 0x1D11E);
        assert_width_is(1, 0x1D11F);
    }

    #[test]
    fn combining() {
        assert_width_is(0, 0x0302);
        assert_width_is(0, 0x0308);
        assert_width_is(0, 0xFE0F);
    }

    #[test]
    fn word_joiner() {
        assert_width_is(0, 0x2060);
    }

    #[test]
    fn soft_hyphen() {
        // Terminals keep wcwidth(SOFT HYPHEN) = 1: it advances the cursor.
        assert_width_is(1, 0x00AD);
    }

    #[test]
    fn hangul() {
        assert_width_is(1, 0x11A3);
    }

    #[test]
    fn emojis() {
        assert_width_is(2, 0x1F428); // KOALA.
        assert_width_is(2, 0x231A); // WATCH.
        assert_width_is(2, 0x1F643); // UPSIDE-DOWN FACE (Unicode 8).
    }

    #[test]
    fn zero_width_chars_count_counts_combining_marks() {
        // "e" + combining diaresis + combining tilde + "x".
        let text = ['e', '\u{0308}', '\u{0303}', 'x'];
        assert_eq!(zero_width_chars_count(&text, 0, text.len()), 2);
        assert_eq!(zero_width_chars_count(&text, 1, 3), 2);
        assert_eq!(zero_width_chars_count(&text, 3, 4), 0);
        assert_eq!(zero_width_chars_count(&text, 4, 9), 0);
        assert_eq!(zero_width_chars_count(&text, 9, 10), 0);
    }
}
