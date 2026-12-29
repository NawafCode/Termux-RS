package com.termux.terminal;

/**
 * Implementation of wcwidth(3) for Unicode 15.
 *
 * Implementation from https://github.com/jquast/wcwidth but we return 0 for unprintable characters.
 *
 * IMPORTANT:
 * Must be kept in sync with the following:
 * https://github.com/termux/wcwidth
 * https://github.com/termux/libandroid-support
 * https://github.com/termux/termux-packages/tree/master/packages/libandroid-support
 */
public final class WcWidth {

    /**
     * The widths of all code points, with four of them in each byte. The tables are in
     * {@code native/crates/termux-core/src/wcwidth_tables.rs}. They are copied once, since a native
     * call for every character would cost more than the lookup.
     */
    private static final byte[] WIDTHS = JNI.characterWidths();

    /** Return the terminal display width of a code point: 0, 1 || 2. */
    public static int width(int ucs) {
        if (ucs < 0) return 0;
        if (ucs > Character.MAX_CODE_POINT) return 1;
        return (WIDTHS[ucs >> 2] >> ((ucs & 3) << 1)) & 3;
    }

    /** The width at an index position in a java char array. */
    public static int width(char[] chars, int index) {
        char c = chars[index];
        return Character.isHighSurrogate(c) ? width(Character.toCodePoint(c, chars[index + 1])) : width(c);
    }

    /**
     * The zero width characters count like combining characters in the `chars` array from start
     * index to end index (exclusive).
     */
    public static int zeroWidthCharsCount(char[] chars, int start, int end) {
        if (start < 0 || start >= chars.length)
            return 0;

        int count = 0;
        for (int i = start; i < end && i < chars.length;) {
            if (Character.isHighSurrogate(chars[i])) {
                if (width(Character.toCodePoint(chars[i], chars[i + 1])) <= 0) {
                    count++;
                }
                i += 2;
            } else {
                if (width(chars[i]) <= 0) {
                    count++;
                }
                i++;
            }
        }
        return count;
    }

}
