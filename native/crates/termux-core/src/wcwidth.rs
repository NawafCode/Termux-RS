//! Terminal display widths (`wcwidth`) — port of `WcWidth.java`.
//!
//! Character width in terminal cells: 0 (zero width, e.g. combining marks),
//! 1 or 2 (wide East Asian characters). The tables are extracted verbatim
//! from the Java source by `native/tools/generate_wcwidth_tables.py`.

use crate::wcwidth_tables::{WIDE_EASTASIAN, ZERO_WIDTH};

/// The terminal display width of a code point: 0, 1 or 2.
pub fn width(c: char) -> usize {
    let ucs = c as u32;

    if ucs == 0
        || ucs == 0x034F
        || (0x200B..=0x200F).contains(&ucs)
        || ucs == 0x2028
        || ucs == 0x2029
        || (0x202A..=0x202E).contains(&ucs)
        || (0x2060..=0x2063).contains(&ucs)
    {
        return 0;
    }

    // C0/C1 control characters. Termux returns 0 instead of the traditional
    // wcwidth -1.
    if ucs < 32 || (0x7F..0xA0).contains(&ucs) {
        return 0;
    }

    // Combining characters with zero width.
    if intable(ZERO_WIDTH, ucs) {
        return 0;
    }

    if intable(WIDE_EASTASIAN, ucs) {
        2
    } else {
        1
    }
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

/// Binary search over a sorted `(start, end)` range table.
fn intable(table: &[(u32, u32)], c: u32) -> bool {
    if table.is_empty() || c < table[0].0 {
        return false;
    }

    let mut low = 0usize;
    let mut high = table.len();
    while low < high {
        let mid = low + (high - low) / 2;
        let (start, end) = table[mid];
        if end < c {
            low = mid + 1;
        } else if start > c {
            high = mid;
        } else {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_width_is(expected: usize, code_point: u32) {
        let c = char::from_u32(code_point).expect("valid code point");
        assert_eq!(expected, width(c), "U+{code_point:04X}");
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

    #[test]
    fn tables_match_java_wcwidth_source() {
        let java_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../terminal-emulator/src/main/java/com/termux/terminal/WcWidth.java");
        let Ok(src) = std::fs::read_to_string(&java_path) else {
            return;
        };

        fn parse_java_table(src: &str, name: &str) -> Vec<(u32, u32)> {
            let marker = format!("int[][] {name}");
            let start = src
                .find(&marker)
                .unwrap_or_else(|| panic!("missing {name} in WcWidth.java"));
            let body_start = start + src[start..].find('{').unwrap() + 1;
            let body_end = body_start + src[body_start..].find("};").unwrap();
            let body = &src[body_start..body_end];
            let mut pairs = Vec::new();
            let mut cursor = body;
            while let Some(open) = cursor.find('{') {
                cursor = &cursor[open + 1..];
                let close = cursor.find('}').unwrap();
                let entry = &cursor[..close];
                let mut parts = entry.split(',').map(|p| {
                    let s = p.trim();
                    let hex = s
                        .strip_prefix("0x")
                        .or_else(|| s.strip_prefix("0X"))
                        .unwrap();
                    u32::from_str_radix(hex, 16).unwrap()
                });
                let lo = parts.next().unwrap();
                let hi = parts.next().unwrap();
                pairs.push((lo, hi));
                cursor = &cursor[close + 1..];
            }
            pairs
        }

        assert_eq!(
            parse_java_table(&src, "ZERO_WIDTH"),
            ZERO_WIDTH,
            "ZERO_WIDTH out of sync with WcWidth.java — re-run native/tools/generate_wcwidth_tables.py"
        );
        assert_eq!(
            parse_java_table(&src, "WIDE_EASTASIAN"),
            WIDE_EASTASIAN,
            "WIDE_EASTASIAN out of sync with WcWidth.java — re-run native/tools/generate_wcwidth_tables.py"
        );
    }
}
