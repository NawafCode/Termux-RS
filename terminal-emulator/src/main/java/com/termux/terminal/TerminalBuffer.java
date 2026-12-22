package com.termux.terminal;

import android.graphics.Bitmap;
import android.graphics.Rect;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.HashMap;
import java.util.Map;

/**
 * A view of the native terminal screen.
 * <p>
 * All state lives in the Rust core; this class exposes the read-only surface
 * used by the renderer and text selection. Rows are cached Java views which
 * are refreshed from the native emulator when the renderer asks for them.
 */
public final class TerminalBuffer {

    public static final String LOG_TAG = "TerminalBuffer";

    /** The bitmap number start for the image map keys. */
    public static final int TERMINAL_BITMAP__NUM_START = 0;

    /** The bitmap number end for the image map keys. */
    public static final int TERMINAL_BITMAP__NUM_END = Integer.MAX_VALUE;

    private final TerminalEmulator mEmulator;

    /** Row views indexed by the internal ring-buffer index. */
    private final TerminalRow[] mRows;

    private final ByteBuffer mCachedGenerations;
    private ByteBuffer mSnapshotBuffer = ByteBuffer.allocateDirect(256 * 1024).order(ByteOrder.LITTLE_ENDIAN);
    private final FrameSnapshot mFrameSnapshot = new FrameSnapshot();

    /** Row returned for out-of-range indices. */
    private TerminalRow mScratchRow;

    private final int[] mSixelRectScratch = new int[6];
    private final Map<Integer, Bitmap> mSixelCache = new HashMap<>();
    private long mSixelCacheGeneration = -1;
    private ByteBuffer mSixelBuffer;

    TerminalBuffer(TerminalEmulator emulator, int totalRows) {
        mEmulator = emulator;
        mRows = new TerminalRow[totalRows];
        mCachedGenerations = ByteBuffer.allocateDirect(totalRows * 8).order(ByteOrder.LITTLE_ENDIAN);
    }

    /** Reused metadata and row views for one captured frame. */
    public static final class FrameSnapshot {
        public int columns;
        public int screenRows;
        public int cursorCol;
        public int cursorRow;
        public int cursorStyle;
        public boolean cursorVisible;
        public boolean reverseVideo;
        public boolean cursorEnabled;
        public boolean altBuffer;
        public int activeRows;
        public int activeTranscriptRows;
        public int scrollCounter;
        public int capturedRowCount;
        public long screenGeneration;
        public long bitmapsGeneration;
        public TerminalRow[] rows = new TerminalRow[0];
    }

    /** The native emulator handle. */
    long getNativeHandle() {
        return mEmulator.getNativeHandle();
    }

    /** The current number of columns. */
    int getColumns() {
        return mEmulator.mColumns;
    }

    public String getTranscriptText() {
        return JNI.emulatorGetTranscriptText(getNativeHandle());
    }

    public String getTranscriptTextWithoutJoinedLines() {
        return JNI.emulatorGetTranscriptTextWithoutJoinedLines(getNativeHandle());
    }

    public String getTranscriptTextWithFullLinesJoined() {
        return JNI.emulatorGetTranscriptTextWithFullLinesJoined(getNativeHandle());
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2) {
        return getSelectedText(selX1, selY1, selX2, selY2, true, false);
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2, boolean joinBackLines) {
        return getSelectedText(selX1, selY1, selX2, selY2, joinBackLines, false);
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2, boolean joinBackLines, boolean joinFullLines) {
        return JNI.emulatorGetSelectedText(getNativeHandle(), selX1, selY1, selX2, selY2, joinBackLines, joinFullLines);
    }

    public String getWordAtLocation(int x, int y) {
        return JNI.emulatorGetWordAtLocation(getNativeHandle(), x, y);
    }

    /** The number of active transcript rows (the history above the screen). */
    public int getActiveTranscriptRows() {
        return JNI.emulatorGetActiveTranscriptRows(getNativeHandle());
    }

    /** The number of active rows, including the transcript and the screen. */
    public int getActiveRows() {
        return JNI.emulatorGetActiveRows(getNativeHandle());
    }

    /**
     * Converts an external row (0 for the top of the screen, negative for the
     * transcript) to the internal ring-buffer index, or -1 if out of range.
     */
    public int externalToInternalRow(int externalRow) {
        return JNI.emulatorExternalToInternalRow(getNativeHandle(), externalRow);
    }

    /**
     * Returns the row view for the internal ring-buffer index, refreshing it
     * from the native emulator. Returns a blank row for out-of-range indices.
     */
    public TerminalRow allocateFullLineIfNecessary(int row) {
        if (row < 0 || row >= mRows.length) {
            if (mScratchRow == null) mScratchRow = TerminalRow.blank(this);
            return mScratchRow;
        }
        TerminalRow line = mRows[row];
        if (line == null) {
            line = new TerminalRow(this, row);
            mRows[row] = line;
        }
        line.sync();
        return line;
    }

    void updateCachedGeneration(int internalRow, long generation) {
        if (internalRow >= 0 && internalRow < mRows.length) {
            mCachedGenerations.putLong(internalRow * 8, generation);
        }
    }

    /** Captures all renderer-visible state with one native call and no steady-state allocations. */
    public FrameSnapshot captureFrameSnapshot(int topRow, int rowCount) {
        long handle = getNativeHandle();
        int result = JNI.emulatorCaptureFrameSnapshot(handle, topRow, rowCount,
            mCachedGenerations, mSnapshotBuffer);
        if (result < 0) {
            mSnapshotBuffer = ByteBuffer.allocateDirect(-result).order(ByteOrder.LITTLE_ENDIAN);
            result = JNI.emulatorCaptureFrameSnapshot(handle, topRow, rowCount,
                mCachedGenerations, mSnapshotBuffer);
        }
        if (result <= 0) return null;

        ByteBuffer src = mSnapshotBuffer;
        src.order(ByteOrder.LITTLE_ENDIAN);
        src.position(0);
        src.limit(Math.min(result, src.capacity()));
        if (src.remaining() < JNI.SNAPSHOT_HEADER_BYTES) return null;

        FrameSnapshot snapshot = mFrameSnapshot;
        snapshot.columns = src.getInt();
        snapshot.screenRows = src.getInt();
        snapshot.cursorCol = src.getInt();
        snapshot.cursorRow = src.getInt();
        snapshot.cursorStyle = src.getInt();
        int headerFlags = src.getInt();
        snapshot.cursorVisible = (headerFlags & JNI.SNAPSHOT_HEADER_FLAG_CURSOR_VISIBLE) != 0;
        snapshot.reverseVideo = (headerFlags & JNI.SNAPSHOT_HEADER_FLAG_REVERSE_VIDEO) != 0;
        snapshot.cursorEnabled = (headerFlags & JNI.SNAPSHOT_HEADER_FLAG_CURSOR_ENABLED) != 0;
        snapshot.altBuffer = (headerFlags & JNI.SNAPSHOT_HEADER_FLAG_ALT_BUFFER) != 0;
        snapshot.activeRows = src.getInt();
        snapshot.activeTranscriptRows = src.getInt();
        snapshot.scrollCounter = src.getInt();
        snapshot.capturedRowCount = src.getInt();
        snapshot.screenGeneration = src.getLong();
        snapshot.bitmapsGeneration = src.getLong();

        int count = snapshot.capturedRowCount;
        if (count < 0 || count > rowCount || src.remaining() < count * 16L) return null;
        if (snapshot.rows.length < count) snapshot.rows = new TerminalRow[count];
        for (int i = 0; i < count; i++) {
            int internalRow = src.getInt();
            int statusAndFlags = src.getInt();
            long generation = src.getLong();
            int status = statusAndFlags & JNI.SNAPSHOT_ROW_STATUS_MASK;
            int utf16Len = 0;
            int styleCount = 0;
            if (status == JNI.SNAPSHOT_ROW_UPDATED) {
                if (src.remaining() < 8) return null;
                utf16Len = src.getInt();
                styleCount = src.getInt();
                long payloadBytes = utf16Len * 2L + styleCount * 8L;
                if (utf16Len < 0 || styleCount < 0 || payloadBytes > src.remaining()) return null;
            }

            TerminalRow row;
            if (internalRow >= 0 && internalRow < mRows.length) {
                row = mRows[internalRow];
                if (row == null) {
                    row = new TerminalRow(this, internalRow);
                    mRows[internalRow] = row;
                }
                if (status == JNI.SNAPSHOT_ROW_UPDATED) {
                    row.applySnapshotUpdated(snapshot.columns, src, utf16Len, styleCount,
                        (statusAndFlags & JNI.SNAPSHOT_ROW_FLAG_LINE_WRAP) != 0,
                        (statusAndFlags & JNI.SNAPSHOT_ROW_FLAG_MAY_CONTAIN_BIDI) != 0,
                        generation);
                } else if (status == JNI.SNAPSHOT_ROW_UNCHANGED) {
                    row.applySnapshotUnchangedMetadata(
                        (statusAndFlags & JNI.SNAPSHOT_ROW_FLAG_LINE_WRAP) != 0,
                        (statusAndFlags & JNI.SNAPSHOT_ROW_FLAG_MAY_CONTAIN_BIDI) != 0);
                } else if (status == JNI.SNAPSHOT_ROW_UNALLOCATED) {
                    row.applySnapshotUnallocated(snapshot.columns);
                }
                updateCachedGeneration(internalRow, generation);
            } else {
                if (mScratchRow == null) mScratchRow = TerminalRow.blank(this);
                row = mScratchRow;
                row.applySnapshotUnallocated(snapshot.columns);
                if (status == JNI.SNAPSHOT_ROW_UPDATED) {
                    src.position(src.position() + utf16Len * 2 + styleCount * 8);
                }
            }
            snapshot.rows[i] = row;
        }
        return snapshot;
    }

    /** Whether the given external row was soft-wrapped. */
    public boolean getLineWrap(int externalRow) {
        int internalRow = externalToInternalRow(externalRow);
        if (internalRow < 0) return false;
        return allocateFullLineIfNecessary(internalRow).getLineWrap();
    }

    /**
     * The bitmap for the cell with the given style, or null if the style does
     * not reference a bitmap. Read-only copy of the native image.
     */
    public Bitmap getSixelBitmap(long style) {
        int[] rect = mSixelRectScratch;
        if (!JNI.emulatorGetSixelRect(getNativeHandle(), style, rect)) return null;
        int width = rect[4];
        int height = rect[5];
        if (width <= 0 || height <= 0) return null;

        maybeInvalidateSixelCache();
        int bitmapNum = TextStyle.getTerminalBitmapNum(style);
        Bitmap cached = mSixelCache.get(bitmapNum);
        if (cached != null) return cached;

        int size = width * height * 4;
        if (mSixelBuffer == null || mSixelBuffer.capacity() < size) {
            mSixelBuffer = ByteBuffer.allocateDirect(size);
        }
        int bytesCopied = JNI.emulatorGetSixelPixels(getNativeHandle(), style, mSixelBuffer);
        if (bytesCopied < size) return null;

        Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        mSixelBuffer.position(0);
        bitmap.copyPixelsFromBuffer(mSixelBuffer);
        mSixelCache.put(bitmapNum, bitmap);
        return bitmap;
    }

    /**
     * The pixel rectangle covered by the bitmap cell with the given style, or
     * null if the style does not reference a bitmap.
     */
    public Rect getSixelRect(long style) {
        int[] rect = mSixelRectScratch;
        if (!JNI.emulatorGetSixelRect(getNativeHandle(), style, rect)) return null;
        return new Rect(rect[0], rect[1], rect[2], rect[3]);
    }

    /** Fills a caller-owned rectangle for a bitmap cell. */
    public boolean fillSixelRect(long style, Rect outRect) {
        int[] rect = mSixelRectScratch;
        if (!JNI.emulatorGetSixelRect(getNativeHandle(), style, rect)) return false;
        outRect.set(rect[0], rect[1], rect[2], rect[3]);
        return true;
    }

    private void maybeInvalidateSixelCache() {
        long generation = JNI.emulatorGetBitmapsGeneration(getNativeHandle());
        if (generation != mSixelCacheGeneration) {
            mSixelCache.clear();
            mSixelCacheGeneration = generation;
        }
    }
}
