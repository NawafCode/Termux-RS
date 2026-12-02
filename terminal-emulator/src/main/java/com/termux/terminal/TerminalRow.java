package com.termux.terminal;

/**
 * A cached view of one native terminal row.
 * <p>
 * The renderer reads {@link #mText}, {@link #getSpaceUsed()} and
 * {@link #getStyle(int)} after {@link TerminalBuffer#allocateFullLineIfNecessary}
 * has refreshed the row from the native emulator.
 */
public final class TerminalRow {

    /** The packed row text (UTF-16), usable with {@link WcWidth#width(char[], int)}. */
    public char[] mText;

    /** One style per column. */
    private long[] mStyle;

    /** The number of UTF-16 units used in {@link #mText}. */
    private int mSpaceUsed;

    private boolean mLineWrap;

    private final TerminalBuffer mBuffer;

    /** The internal ring-buffer index, or -1 for detached/blank rows. */
    private final int mInternalRow;

    /** The number of columns, from the buffer or the detached styles array. */
    private final int mColumns;

    private final int[] mTextLengthScratch = new int[1];
    private final boolean[] mLineWrapScratch = new boolean[1];

    TerminalRow(TerminalBuffer buffer, int internalRow) {
        mBuffer = buffer;
        mInternalRow = internalRow;
        mColumns = Math.max(1, buffer.getColumns());
        mText = new char[mColumns * 2];
        mStyle = new long[mColumns];
    }

    private TerminalRow(char[] text, long[] styles) {
        mBuffer = null;
        mInternalRow = -1;
        mColumns = styles.length;
        // Like the original row storage, pad the packed text with spaces so
        // that it covers the full column count.
        int usedColumns = 0;
        for (int i = 0; i < text.length; ) {
            int codePoint = Character.codePointAt(text, i, text.length);
            usedColumns += Math.max(0, WcWidth.width(codePoint));
            i += Character.charCount(codePoint);
        }
        int padding = Math.max(0, mColumns - usedColumns);
        if (padding > 0) {
            char[] padded = new char[text.length + padding];
            System.arraycopy(text, 0, padded, 0, text.length);
            java.util.Arrays.fill(padded, text.length, padded.length, ' ');
            text = padded;
        }
        mText = text;
        mStyle = styles;
        mSpaceUsed = text.length;
    }

    /**
     * Creates a detached row with the given packed text and per-column styles,
     * not backed by the native emulator. Useful for previews and tests.
     */
    public static TerminalRow detached(char[] text, long[] styles) {
        return new TerminalRow(text, styles);
    }

    /** A blank row not backed by the native emulator. */
    static TerminalRow blank(TerminalBuffer buffer) {
        return new TerminalRow(buffer, -1);
    }

    /** Refreshes the cached text, styles and wrap flag from the native emulator. */
    void sync() {
        if (mBuffer == null || mInternalRow < 0) return;

        int columns = Math.max(1, mBuffer.getColumns());
        if (mStyle.length != columns) mStyle = new long[columns];
        if (mText.length < columns * 2) mText = new char[columns * 2];

        boolean synced = JNI.emulatorSyncRowInternal(mBuffer.getNativeHandle(), mInternalRow,
            mText, mTextLengthScratch, mStyle, mLineWrapScratch);
        if (!synced) {
            mSpaceUsed = 0;
            mLineWrap = false;
            return;
        }

        int length = mTextLengthScratch[0];
        if (length > mText.length) {
            // Rare: combining characters made the packed text exceed the
            // array. Grow and retry once.
            mText = new char[length];
            JNI.emulatorSyncRowInternal(mBuffer.getNativeHandle(), mInternalRow,
                mText, mTextLengthScratch, mStyle, mLineWrapScratch);
            length = mTextLengthScratch[0];
        }
        mSpaceUsed = length;
        mLineWrap = mLineWrapScratch[0];
    }

    public int getSpaceUsed() {
        return mSpaceUsed;
    }

    public long getStyle(int column) {
        return mStyle[column];
    }

    public boolean getLineWrap() {
        return mLineWrap;
    }

    /**
     * The index in {@link #mText} of the first character of the given column.
     * Port of the original `TerminalRow.findStartOfColumn`.
     */
    public int findStartOfColumn(int column) {
        if (column == mColumns) return getSpaceUsed();

        int currentColumn = 0;
        int currentCharIndex = 0;
        while (true) {
            int newCharIndex = currentCharIndex;
            char c = mText[newCharIndex++];
            boolean isHigh = Character.isHighSurrogate(c);
            int codePoint = isHigh ? Character.toCodePoint(c, mText[newCharIndex++]) : c;
            int wcwidth = WcWidth.width(codePoint);
            if (wcwidth > 0) {
                currentColumn += wcwidth;
                if (currentColumn == column) {
                    while (newCharIndex < mSpaceUsed) {
                        // Skip combining chars.
                        if (Character.isHighSurrogate(mText[newCharIndex])) {
                            if (WcWidth.width(Character.toCodePoint(mText[newCharIndex], mText[newCharIndex + 1])) <= 0) {
                                newCharIndex += 2;
                            } else {
                                break;
                            }
                        } else if (WcWidth.width(mText[newCharIndex]) <= 0) {
                            newCharIndex++;
                        } else {
                            break;
                        }
                    }
                    return newCharIndex;
                } else if (currentColumn > column) {
                    // Wide column going past end.
                    return currentCharIndex;
                }
            }
            currentCharIndex = newCharIndex;
        }
    }

}
