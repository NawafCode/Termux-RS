package com.termux.terminal;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicLong;

/**
 * A terminal emulator writing to a {@link TerminalOutput}.
 * <p>
 * This class keeps the public API of the original Java implementation, but
 * all terminal state and escape-sequence processing lives in the Rust core
 * (`native/crates/termux-core/src/emulator`) and is reached through
 * {@link JNI}. Output bytes and callbacks are drained after every operation
 * that may produce them, which preserves the synchronous
 * {@link TerminalOutput} contract.
 */
public final class TerminalEmulator implements AutoCloseable {

    /**
     * Button codes to be used when calling {@link #sendMouseEvent(int, int, int, boolean)}.
     */
    public static final int MOUSE_LEFT_BUTTON = 0;
    /**
     * The code for a moved left button.
     */
    public static final int MOUSE_LEFT_BUTTON_MOVED = 32;
    public static final int MOUSE_WHEELUP_BUTTON = 64;
    public static final int MOUSE_WHEELDOWN_BUTTON = 65;

    /**
     * The Unicode replacement character.
     */
    public static final int UNICODE_REPLACEMENT_CHAR = 0xFFFD;

    /** The minimum allowed number of transcript rows. */
    public static final int TERMINAL_TRANSCRIPT_ROWS_MIN = 100;
    /** The maximum allowed number of transcript rows. */
    public static final int TERMINAL_TRANSCRIPT_ROWS_MAX = 50000;
    /** The default number of transcript rows. */
    public static final int DEFAULT_TERMINAL_TRANSCRIPT_ROWS = 2000;

    /** The cursor shape constants (DECSCUSR). */
    public static final int TERMINAL_CURSOR_STYLE_BLOCK = 0;
    public static final int TERMINAL_CURSOR_STYLE_UNDERLINE = 1;
    public static final int TERMINAL_CURSOR_STYLE_BAR = 2;
    public static final int DEFAULT_TERMINAL_CURSOR_STYLE = TERMINAL_CURSOR_STYLE_BLOCK;
    public static final Integer[] TERMINAL_CURSOR_STYLES_LIST = new Integer[]{
        TERMINAL_CURSOR_STYLE_BLOCK, TERMINAL_CURSOR_STYLE_UNDERLINE, TERMINAL_CURSOR_STYLE_BAR};

    /** The terminal rows and columns, updated on {@link #resize}. */
    public int mRows, mColumns;

    /** The current terminal colors, normally from the theme but settable with OSC 4. */
    public final TerminalColors mColors = new TerminalColors();

    /** Last color table pushed to or pulled from the native emulator to avoid redundant JNI copies. */
    private final int[] mSyncedColors = new int[TextStyle.NUM_INDEXED_COLORS];

    /** The native emulator handle, 0 if creation failed or after {@link #close}. */
    private final AtomicLong mNativeEmulator = new AtomicLong(0);

    /** Where output bytes and callbacks are delivered. */
    private final TerminalOutput mSession;

    /** The Java view of the native screen. */
    private final TerminalBuffer mScreen;

    /** Reusable direct buffer for draining output bytes. */
    private final ByteBuffer mOutputBuffer = ByteBuffer.allocateDirect(16 * 1024);

    private TerminalSessionClient mClient;

    private int mCellWidthPixels;
    private int mCellHeightPixels;

    /** The terminal title, synced from the native emulator. */
    private String mTitle;

    /** The last reported cursor-enabled state, for the client callback. */
    private boolean mLastCursorEnabled;

    /**
     * @param session          The {@link TerminalOutput} where output and callbacks are delivered.
     * @param columns          The number of columns.
     * @param rows             The number of rows.
     * @param cellWidthPixels  The width of a single cell in pixels.
     * @param cellHeightPixels The height of a single cell in pixels.
     * @param transcriptRows   The number of transcript rows, or null for the default.
     * @param client           The session client, may be null.
     */
    public TerminalEmulator(TerminalOutput session, int columns, int rows, int cellWidthPixels, int cellHeightPixels, Integer transcriptRows, TerminalSessionClient client) {
        mSession = session;
        mClient = client;
        mColumns = columns;
        mRows = rows;
        mCellWidthPixels = cellWidthPixels;
        mCellHeightPixels = cellHeightPixels;

        int totalRows = (transcriptRows != null
            && transcriptRows >= TERMINAL_TRANSCRIPT_ROWS_MIN
            && transcriptRows <= TERMINAL_TRANSCRIPT_ROWS_MAX)
            ? transcriptRows : DEFAULT_TERMINAL_TRANSCRIPT_ROWS;
        long handle = JNI.createEmulator(columns, rows, totalRows, cellWidthPixels, cellHeightPixels);
        if (handle == 0) {
            throw new IllegalStateException("Failed to create the native terminal emulator");
        }
        mNativeEmulator.set(handle);

        mScreen = new TerminalBuffer(this, totalRows);
        mTitle = JNI.emulatorGetTitle(handle);
        mLastCursorEnabled = JNI.emulatorIsCursorEnabled(handle);
        syncColorsFromNative();
        setCursorStyle();
    }

    /**
     * Deterministically frees the native emulator (screen buffer, transcript
     * and loaded Sixel/iTerm images). Idempotent.
     */
    @Override
    public void close() {
        long handle = mNativeEmulator.getAndSet(0);
        if (handle != 0) {
            JNI.destroyEmulator(handle);
        }
    }

    /** Whether {@link #close()} has already released the native emulator. */
    public boolean isClosed() {
        return mNativeEmulator.get() == 0;
    }

    @Override
    protected void finalize() throws Throwable {
        try {
            close();
        } finally {
            super.finalize();
        }
    }

    /** The native emulator handle, used by {@link TerminalBuffer}. */
    long getNativeHandle() {
        return mNativeEmulator.get();
    }

    public void updateTerminalSessionClient(TerminalSessionClient client) {
        mClient = client;
        setCursorStyle();
    }

    public TerminalBuffer getScreen() {
        return mScreen;
    }

    public int getRows() {
        return mRows;
    }

    public int getColumns() {
        return mColumns;
    }

    public int getCellWidthPixels() {
        return mCellWidthPixels;
    }

    public int getCellHeightPixels() {
        return mCellHeightPixels;
    }

    public boolean isAlternateBufferActive() {
        return JNI.emulatorIsAlternateBufferActive(getNativeHandle());
    }

    /**
     * Send mouse events.
     *
     * @param mouseButton one of the MOUSE_* constants of this class.
     * @param column      the column (0-based, from the left of the screen).
     * @param row         the row (0-based, from the top of the screen).
     * @param pressed     whether the button was pressed.
     */
    public void sendMouseEvent(int mouseButton, int column, int row, boolean pressed) {
        long handle = getNativeHandle();
        int flags = JNI.emulatorSendMouseEvent(handle, mouseButton, column, row, pressed);
        drainOutput(handle, flags);
    }

    /** Inform the attached pty of the new size. */
    public void resize(int columns, int rows, int cellWidthPixels, int cellHeightPixels) {
        mCellWidthPixels = cellWidthPixels;
        mCellHeightPixels = cellHeightPixels;
        if (mRows == rows && mColumns == columns) return;
        if (columns < 2 || rows < 2) {
            throw new IllegalArgumentException("rows=" + rows + ", columns=" + columns);
        }
        mColumns = columns;
        mRows = rows;
        long handle = getNativeHandle();
        int flags = JNI.emulatorResize(handle, columns, rows, cellWidthPixels, cellHeightPixels);
        drainOutput(handle, flags);
    }

    public int getCursorRow() {
        return JNI.emulatorGetCursorRow(getNativeHandle());
    }

    public int getCursorCol() {
        return JNI.emulatorGetCursorCol(getNativeHandle());
    }

    public int getCursorStyle() {
        return JNI.emulatorGetCursorStyle(getNativeHandle());
    }

    /** Set the cursor style from the client, or the default if unset or invalid. */
    public void setCursorStyle() {
        Integer cursorStyle = (mClient == null) ? null : mClient.getTerminalCursorStyle();
        int style = (cursorStyle == null || !Arrays.asList(TERMINAL_CURSOR_STYLES_LIST).contains(cursorStyle))
            ? DEFAULT_TERMINAL_CURSOR_STYLE : cursorStyle;
        JNI.emulatorSetCursorStyle(getNativeHandle(), style);
    }

    public boolean isReverseVideo() {
        return JNI.emulatorIsReverseVideo(getNativeHandle());
    }

    public boolean isCursorEnabled() {
        return JNI.emulatorIsCursorEnabled(getNativeHandle());
    }

    public boolean shouldCursorBeVisible() {
        return JNI.emulatorShouldCursorBeVisible(getNativeHandle());
    }

    public void setCursorBlinkingEnabled(boolean cursorBlinkingEnabled) {
        JNI.emulatorSetCursorBlinkingEnabled(getNativeHandle(), cursorBlinkingEnabled);
    }

    public void setCursorBlinkState(boolean cursorBlinkState) {
        JNI.emulatorSetCursorBlinkState(getNativeHandle(), cursorBlinkState);
    }

    public boolean isKeypadApplicationMode() {
        return JNI.emulatorIsKeypadApplicationMode(getNativeHandle());
    }

    public boolean isCursorKeysApplicationMode() {
        return JNI.emulatorIsCursorKeysApplicationMode(getNativeHandle());
    }

    /** Whether mouse tracking (DECSET 1000 and friends) is active. */
    public boolean isMouseTrackingActive() {
        return JNI.emulatorIsMouseTrackingActive(getNativeHandle());
    }

    /** Accepts bytes (typically from the pseudo-teletype) and processes them. */
    public void append(byte[] buffer, int length) {
        long handle = getNativeHandle();
        pushColorsIfModified(handle);
        int flags = JNI.emulatorAppend(handle, buffer, length);
        drainOutput(handle, flags);
    }

    /**
     * Accepts bytes from a direct {@link ByteBuffer} without copying them into
     * a Java array (the fast path used by the session reader).
     */
    void append(ByteBuffer buffer, int length) {
        long handle = getNativeHandle();
        pushColorsIfModified(handle);
        int flags = JNI.emulatorAppendBuffer(handle, buffer, length);
        drainOutput(handle, flags);
    }

    /** The terminal scroll counter (bumped on scroll). */
    public int getScrollCounter() {
        return JNI.emulatorGetScrollCounter(getNativeHandle());
    }

    public void clearScrollCounter() {
        JNI.emulatorClearScrollCounter(getNativeHandle());
    }

    public boolean isAutoScrollDisabled() {
        return JNI.emulatorIsAutoScrollDisabled(getNativeHandle());
    }

    public void toggleAutoScrollDisabled() {
        JNI.emulatorToggleAutoScrollDisabled(getNativeHandle());
    }

    public int getTopRow() {
        return JNI.emulatorGetTopRow(getNativeHandle());
    }

    public void setTopRow(int topRow) {
        JNI.emulatorSetTopRow(getNativeHandle(), topRow);
    }

    /**
     * Reset state for terminal emulator state.
     */
    public void reset() {
        long handle = getNativeHandle();
        int flags = JNI.emulatorReset(handle);
        drainOutput(handle, flags);
        syncColorsFromNative();
    }

    public String getSelectedText(int x1, int y1, int x2, int y2) {
        return JNI.emulatorGetSelectedText(getNativeHandle(), x1, y1, x2, y2, true, false);
    }

    /** The terminal session title as set through escape sequences, or null. */
    public String getTitle() {
        return mTitle;
    }

    /**
     * If DECSET 2004 is set, prefix paste with "\033[200~" and suffix with
     * "\033[201~".
     */
    public void paste(String text) {
        long handle = getNativeHandle();
        int flags = JNI.emulatorPaste(handle, text);
        drainOutput(handle, flags);
    }

    @Override
    public String toString() {
        if (isClosed()) return "TerminalEmulator[closed]";
        return "TerminalEmulator[size=" + mColumns + "x" + mRows + ", cursorRow=" + getCursorRow() + ", cursorCol=" + getCursorCol() + "]";
    }

    /** Pushes {@link #mColors} to the native emulator only when externally modified. */
    private void pushColorsIfModified(long handle) {
        if (!Arrays.equals(mColors.mCurrentColors, mSyncedColors)) {
            JNI.emulatorSetColors(handle, mColors.mCurrentColors);
            System.arraycopy(mColors.mCurrentColors, 0, mSyncedColors, 0, mSyncedColors.length);
        }
    }

    /** Pushes Java-side color edits to the native emulator when modified externally. */
    public void pushColorsToNativeIfModified() {
        long handle = getNativeHandle();
        if (handle != 0) pushColorsIfModified(handle);
    }

    /** Copies the current native color table into {@link #mColors}. */
    private void syncColorsFromNative() {
        JNI.emulatorGetColors(getNativeHandle(), mColors.mCurrentColors);
        System.arraycopy(mColors.mCurrentColors, 0, mSyncedColors, 0, mSyncedColors.length);
    }

    /**
     * Drains pending output bytes and callbacks indicated by the event bitmask
     * returned from the preceding native operation.
     */
    private void drainOutput(long handle, int flags) {
        if ((flags & JNI.EVENT_FLAG_HAS_OUTPUT) != 0) {
            for (; ; ) {
                int bytesRead = JNI.emulatorDrainOutput(handle, mOutputBuffer);
                if (bytesRead <= 0) break;
                byte[] bytes = new byte[bytesRead];
                mOutputBuffer.position(0);
                mOutputBuffer.get(bytes, 0, bytesRead);
                mSession.write(bytes, 0, bytesRead);
            }
        }

        if ((flags & JNI.EVENT_FLAG_HAS_BELL) != 0) {
            int bellCount = JNI.emulatorDrainBellCount(handle);
            for (int i = 0; i < bellCount; i++) mSession.onBell();
        }

        if ((flags & JNI.EVENT_FLAG_HAS_CLIPBOARD) != 0) {
            String clipboardText;
            while ((clipboardText = JNI.emulatorDrainClipboard(handle)) != null) {
                mSession.onCopyTextToClipboard(clipboardText);
            }
        }

        if ((flags & JNI.EVENT_FLAG_HAS_COLORS_CHANGED) != 0) {
            int colorsChangedCount = JNI.emulatorDrainColorsChangedCount(handle);
            if (colorsChangedCount > 0) {
                syncColorsFromNative();
                for (int i = 0; i < colorsChangedCount; i++) mSession.onColorsChanged();
            }
        }

        if ((flags & JNI.EVENT_FLAG_TITLE_CHANGED) != 0) {
            String title = JNI.emulatorGetTitle(handle);
            if (!Objects.equals(title, mTitle)) {
                String oldTitle = mTitle;
                mTitle = title;
                mSession.titleChanged(oldTitle, title);
            }
        }

        boolean cursorEnabled = (flags & JNI.EVENT_FLAG_CURSOR_ENABLED) != 0;
        if (cursorEnabled != mLastCursorEnabled) {
            mLastCursorEnabled = cursorEnabled;
            if (mClient != null) mClient.onTerminalCursorStateChange(cursorEnabled);
        }
    }

    /** Delivers callbacks accumulated by an attached native session. */
    void drainPendingCallbacks(int flags) {
        long handle = getNativeHandle();
        if (handle != 0) drainOutput(handle, flags);
    }
}
