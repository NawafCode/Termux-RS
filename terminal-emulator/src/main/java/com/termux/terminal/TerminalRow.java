package com.termux.terminal;

import java.nio.ByteBuffer;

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

    /** Conservative for detached rows; native snapshots provide the precise value. */
    private boolean mMayContainBidi = true;

    private final TerminalBuffer mBuffer;

    /** The internal ring-buffer index, or -1 for detached/blank rows. */
    private final int mInternalRow;

    /** The number of columns, updated on {@link #sync()} after resize. */
    private int mColumns;

    private final int[] mTextLengthScratch = new int[1];
    private final boolean[] mLineWrapScratch = new boolean[1];
    private final long[] mGenerationScratch = new long[1];

    /** Last synced native row generation (0 for detached/unallocated rows). */
    private long mNativeGeneration;

    /** Cached display-only bidi layout (owned by terminal-view) for {@link #mBidiCacheGeneration}. */
    private Object mBidiLayoutCache;
    private long mBidiCacheGeneration = -1;
    private int mBidiCacheColumns = -1;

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
        TerminalRow row = new TerminalRow(buffer, -1);
        row.mMayContainBidi = false;
        return row;
    }

    /** Refreshes the cached text, styles and wrap flag from the native emulator. */
    void sync() {
        if (mBuffer == null || mInternalRow < 0) return;

        int columns = Math.max(1, mBuffer.getColumns());
        boolean resized = (mColumns != columns || mStyle.length != columns);
        mColumns = columns;
        if (mStyle.length != columns) mStyle = new long[columns];
        if (mText.length < columns * 2) mText = new char[columns * 2];
        long expectedGeneration = resized ? 0L : mNativeGeneration;

        int status = JNI.emulatorSyncRowInternal(mBuffer.getNativeHandle(), mInternalRow,
            expectedGeneration, mText, mTextLengthScratch, mStyle, mLineWrapScratch, mGenerationScratch);
        if (status == JNI.ROW_SYNC_UNCHANGED) {
            // The legacy contract cannot prove that this row is bidi-free.
            mMayContainBidi = true;
            return;
        }
        if (status == JNI.ROW_SYNC_UNALLOCATED) {
            mSpaceUsed = 0;
            mLineWrap = false;
            mMayContainBidi = false;
            mNativeGeneration = 0;
            mBidiLayoutCache = null;
            updateCachedGenerationInBuffer();
            return;
        }

        int length = mTextLengthScratch[0];
        if (length > mText.length) {
            // Rare: combining characters made the packed text exceed the
            // array. Grow and retry once with expectedGeneration = 0.
            mText = new char[length];
            JNI.emulatorSyncRowInternal(mBuffer.getNativeHandle(), mInternalRow,
                0L, mText, mTextLengthScratch, mStyle, mLineWrapScratch, mGenerationScratch);
            length = mTextLengthScratch[0];
        }
        mSpaceUsed = length;
        mLineWrap = mLineWrapScratch[0];
        // The legacy row-sync contract does not report bidi metadata.
        mMayContainBidi = true;
        mNativeGeneration = mGenerationScratch[0];
        mBidiLayoutCache = null;
        updateCachedGenerationInBuffer();
    }

    /** Applies an updated row record from a little-endian frame snapshot. */
    void applySnapshotUpdated(int columns, ByteBuffer src, int utf16Len, int styleCount,
                              boolean lineWrap, boolean mayContainBidi, long generation) {
        mColumns = Math.max(1, columns);
        if (mText.length < utf16Len) mText = new char[utf16Len];
        if (mStyle.length < styleCount) mStyle = new long[styleCount];
        for (int i = 0; i < utf16Len; i++) mText[i] = src.getChar();
        for (int i = 0; i < styleCount; i++) mStyle[i] = src.getLong();
        mSpaceUsed = utf16Len;
        mLineWrap = lineWrap;
        mMayContainBidi = mayContainBidi;
        mNativeGeneration = generation;
        mBidiLayoutCache = null;
    }

    /** Applies an unallocated row record from a frame snapshot, leaving spaces so render loops never stall. */
    void applySnapshotUnallocated(int columns) {
        mColumns = Math.max(1, columns);
        if (mText.length < mColumns) mText = new char[mColumns];
        if (mStyle.length < mColumns) mStyle = new long[mColumns];
        java.util.Arrays.fill(mText, 0, mColumns, ' ');
        java.util.Arrays.fill(mStyle, 0, mColumns, TextStyle.NORMAL);
        mSpaceUsed = mColumns;
        mLineWrap = false;
        mMayContainBidi = false;
        mNativeGeneration = 0;
        mBidiLayoutCache = null;
    }

    /** Refreshes cheap snapshot metadata flags on an unchanged cached row. */
    void applySnapshotUnchangedMetadata(boolean lineWrap, boolean mayContainBidi) {
        mLineWrap = lineWrap;
        mMayContainBidi = mayContainBidi;
    }

    /** Keeps the buffer's direct generation table coherent with legacy sync(). */
    void updateCachedGenerationInBuffer() {
        if (mBuffer != null && mInternalRow >= 0) {
            mBuffer.updateCachedGeneration(mInternalRow, mNativeGeneration);
        }
    }

    /** Returns the cached bidi layout for this row if its native generation and column count still match. */
    public Object getBidiLayoutCache(int columns) {
        if (mNativeGeneration != 0 && mBidiCacheGeneration == mNativeGeneration && mBidiCacheColumns == columns) {
            return mBidiLayoutCache;
        }
        return null;
    }

    /** Caches a bidi layout (or sentinel) for the current native row generation. */
    public void setBidiLayoutCache(Object cache, int columns) {
        if (mNativeGeneration != 0) {
            mBidiLayoutCache = cache;
            mBidiCacheGeneration = mNativeGeneration;
            mBidiCacheColumns = columns;
        }
    }

    public long getGeneration() {
        return mNativeGeneration;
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

    public boolean mayContainBidi() {
        return mMayContainBidi;
    }

    /**
     * The index in {@link #mText} of the first character of the given column.
     * Port of the original `TerminalRow.findStartOfColumn`.
     */
    public int findStartOfColumn(int column) {
        if (column <= 0) return 0;
        if (column >= mColumns) return getSpaceUsed();

        int currentColumn = 0;
        int currentCharIndex = 0;
        while (currentCharIndex < mSpaceUsed) {
            int newCharIndex = currentCharIndex;
            char c = mText[newCharIndex++];
            boolean isHigh = Character.isHighSurrogate(c) && newCharIndex < mSpaceUsed;
            int codePoint = isHigh ? Character.toCodePoint(c, mText[newCharIndex++]) : c;
            int wcwidth = WcWidth.width(codePoint);
            if (wcwidth > 0) {
                currentColumn += wcwidth;
                if (currentColumn == column) {
                    while (newCharIndex < mSpaceUsed) {
                        // Skip combining chars.
                        if (Character.isHighSurrogate(mText[newCharIndex]) && newCharIndex + 1 < mSpaceUsed) {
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
        return mSpaceUsed;
    }

}
