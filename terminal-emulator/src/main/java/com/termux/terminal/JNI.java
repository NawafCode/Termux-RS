package com.termux.terminal;

import android.view.Surface;

import java.nio.ByteBuffer;

/**
 * Native methods for creating and managing pseudoterminal subprocesses, and
 * the native facade for the Rust terminal emulator. The implementation lives
 * in the Cargo workspace under `native/crates/termux-jni/`.
 */
final class JNI {

    static {
        System.loadLibrary("termux");
    }

    /**
     * Create a subprocess. Differs from {@link ProcessBuilder} in that a pseudoterminal is used to communicate with the
     * subprocess.
     * <p/>
     * The returned file descriptor is normally transferred to
     * {@link #sessionCreate(int, int)}, which takes ownership of it; on
     * {@link #sessionCreate} failure the native side has already closed it.
     *
     * @param cmd       The command to execute
     * @param cwd       The current working directory for the executed command
     * @param args      An array of arguments to the command
     * @param envVars   An array of strings of the form "VAR=value" to be added to the environment of the process
     * @param processId A one-element array to which the process ID of the started process will be written.
     * @return the file descriptor resulting from opening /dev/ptmx master device. The sub process will have opened the
     * slave device counterpart (/dev/pts/$N) and have it as stdint, stdout and stderr.
     */
    public static native int createSubprocess(String cmd, String cwd, String[] args, String[] envVars, int[] processId, int rows, int columns, int cellWidth, int cellHeight);

    /** See {@link KeyHandler#getCode(int, int, boolean, boolean)}. */
    static native String keyHandlerGetCode(int keyCode, int keyMode, boolean cursorApp, boolean keypadApplication);

    /** See {@link KeyHandler#getCodeFromTermcap(String, boolean, boolean)}. */
    static native String keyHandlerGetCodeFromTermcap(String termcap, boolean cursorApp, boolean keypadApplication);

    /** Returns the widths of all code points, with four of them in each byte and the lowest in its lowest bits. */
    static native byte[] characterWidths();

    /** Returns 0 for a text that is not a color. */
    static native int parseColor(String text);

    static native int perceivedBrightness(int color);

    /** Returns a cursor color that is visible on a background, which can be the given one. */
    static native int cursorColor(int background, int cursor);

    /** Sets {@code colors} to the defaults, and then to those of keys that are followed by their value. */
    static native void updateColorScheme(String[] entries, int[] colors);

    /*
     * Native facade for the Rust terminal emulator (see native/crates/termux-jni/src/emulator.rs).
     * The Java `TerminalEmulator` keeps the public API and delegates to these functions.
     */

    /** Event bitmask flags returned by mutating emulator calls. */
    public static final int EVENT_FLAG_HAS_OUTPUT = 1 << 0;
    public static final int EVENT_FLAG_HAS_BELL = 1 << 1;
    public static final int EVENT_FLAG_HAS_CLIPBOARD = 1 << 2;
    public static final int EVENT_FLAG_HAS_COLORS_CHANGED = 1 << 3;
    public static final int EVENT_FLAG_TITLE_CHANGED = 1 << 4;
    public static final int EVENT_FLAG_CURSOR_ENABLED = 1 << 5;

    /** Status codes returned by {@link #emulatorSyncRowInternal}. */
    public static final int ROW_SYNC_UNALLOCATED = 0;
    public static final int ROW_SYNC_UNCHANGED = 1;
    public static final int ROW_SYNC_UPDATED = 2;

    /** Status codes and feature flags packed in {@link #emulatorCaptureFrameSnapshot}. */
    public static final int SNAPSHOT_ROW_UNALLOCATED = 0;
    public static final int SNAPSHOT_ROW_UNCHANGED = 1;
    public static final int SNAPSHOT_ROW_UPDATED = 2;
    public static final int SNAPSHOT_ROW_STATUS_MASK = 0xFF;
    public static final int SNAPSHOT_ROW_FLAG_LINE_WRAP = 1 << 8;
    public static final int SNAPSHOT_ROW_FLAG_MAY_CONTAIN_BIDI = 1 << 9;
    public static final int SNAPSHOT_ROW_FLAG_HAS_BITMAP = 1 << 10;

    /** Header flag bits written by {@link #emulatorCaptureFrameSnapshot}. */
    public static final int SNAPSHOT_HEADER_FLAG_CURSOR_VISIBLE = 1 << 0;
    public static final int SNAPSHOT_HEADER_FLAG_REVERSE_VIDEO = 1 << 1;
    public static final int SNAPSHOT_HEADER_FLAG_CURSOR_ENABLED = 1 << 2;
    public static final int SNAPSHOT_HEADER_FLAG_ALT_BUFFER = 1 << 3;

    /** Fixed byte length of the little-endian header written by {@link #emulatorCaptureFrameSnapshot}. */
    public static final int SNAPSHOT_HEADER_BYTES = 56;

    /** Creates a native emulator and returns its handle, or 0 on failure. */
    public static native long createEmulator(int columns, int rows, int transcriptRows, int cellWidthPixels, int cellHeightPixels);

    /** Destroys a native emulator. */
    public static native void destroyEmulator(long emulator);

    /** Appends input bytes to the emulator and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorAppend(long emulator, byte[] buffer, int length);

    /** Appends input bytes from a direct ByteBuffer (the fast reader-thread path) and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorAppendBuffer(long emulator, ByteBuffer buffer, int length);

    /** Copies pending emulator output into `dst`, returning the number of bytes copied. */
    public static native int emulatorDrainOutput(long emulator, ByteBuffer dst);

    /** The current terminal title, or null. */
    public static native String emulatorGetTitle(long emulator);

    /** Returns and clears the number of times the bell has rung. */
    public static native int emulatorDrainBellCount(long emulator);

    /** Returns the next pending clipboard copy or null. */
    public static native String emulatorDrainClipboard(long emulator);

    /** Returns and clears the number of times the colors changed. */
    public static native int emulatorDrainColorsChangedCount(long emulator);

    /** Resizes the emulator and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorResize(long emulator, int columns, int rows, int cellWidthPixels, int cellHeightPixels);

    /** Pastes text, handling bracketed paste mode, and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorPaste(long emulator, String text);

    /** Sends a mouse event and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorSendMouseEvent(long emulator, int button, int column, int row, boolean pressed);

    /** Resets the emulator and returns pending {@code EVENT_FLAG_*} bits. */
    public static native int emulatorReset(long emulator);

    /** Replaces the 259-entry color table. */
    public static native void emulatorSetColors(long emulator, int[] colors);

    /** Reads the 259-entry color table. */
    public static native void emulatorGetColors(long emulator, int[] colors);

    public static native int emulatorGetCursorRow(long emulator);

    public static native int emulatorGetCursorCol(long emulator);

    public static native int emulatorGetCursorStyle(long emulator);

    /** Sets the cursor style; -1 selects the default style. */
    public static native void emulatorSetCursorStyle(long emulator, int style);

    public static native boolean emulatorIsCursorEnabled(long emulator);

    public static native boolean emulatorShouldCursorBeVisible(long emulator);

    public static native boolean emulatorIsMouseTrackingActive(long emulator);

    public static native boolean emulatorIsKeypadApplicationMode(long emulator);

    public static native boolean emulatorIsCursorKeysApplicationMode(long emulator);

    public static native boolean emulatorIsAlternateBufferActive(long emulator);

    public static native boolean emulatorIsReverseVideo(long emulator);

    public static native int emulatorGetTopRow(long emulator);

    public static native void emulatorSetTopRow(long emulator, int topRow);

    public static native int emulatorGetScrollCounter(long emulator);

    public static native void emulatorClearScrollCounter(long emulator);

    public static native boolean emulatorIsAutoScrollDisabled(long emulator);

    public static native void emulatorToggleAutoScrollDisabled(long emulator);

    public static native void emulatorSetCursorBlinkingEnabled(long emulator, boolean enabled);

    public static native void emulatorSetCursorBlinkState(long emulator, boolean state);

    /** The number of active rows, including the transcript. */
    public static native int emulatorGetActiveRows(long emulator);

    /** The number of transcript rows. */
    public static native int emulatorGetActiveTranscriptRows(long emulator);

    /** Maps an external row to the internal ring-buffer index, or -1 if out of range. */
    public static native int emulatorExternalToInternalRow(long emulator, int externalRow);

    /** The transcript text of the current screen. */
    public static native String emulatorGetTranscriptText(long emulator);

    /** The word at the given screen location. */
    public static native String emulatorGetWordAtLocation(long emulator, int x, int y);

    /** The transcript text without joining wrapped lines. */
    public static native String emulatorGetTranscriptTextWithoutJoinedLines(long emulator);

    /** The transcript text with full wrapped lines joined. */
    public static native String emulatorGetTranscriptTextWithFullLinesJoined(long emulator);

    /** The selected text between two screen coordinates. */
    public static native String emulatorGetSelectedText(long emulator, int selX1, int selY1, int selX2, int selY2, boolean joinBackLines, boolean joinFullLines);

    /**
     * Fills the row snapshot arrays for the given internal ring-buffer row.
     * When {@code expectedGeneration} is non-zero and matches the native row's
     * generation, returns {@link #ROW_SYNC_UNCHANGED} without copying.
     * Otherwise returns {@link #ROW_SYNC_UNALLOCATED} or {@link #ROW_SYNC_UPDATED}
     * and writes the new generation to {@code outGeneration[0]}.
     * `textLength[0]` receives the full number of UTF-16 units; if it exceeds
     * `text.length` the caller must grow the array and retry with generation 0.
     */
    public static native int emulatorSyncRowInternal(long emulator, int internalRow, long expectedGeneration, char[] text, int[] textLength, long[] styles, boolean[] lineWrap, long[] outGeneration);

    /**
     * Captures the visible terminal header and all modified visible rows in a single
     * JNI call (acquiring the native emulator lock once).
     *
     * <p>Binary layout written to {@code dst} in little-endian byte order:
     * <pre>
     * Header (56 bytes):
     *   [0..4)   int  columns
     *   [4..8)   int  screenRows
     *   [8..12)  int  cursorCol
     *   [12..16) int  cursorRow
     *   [16..20) int  cursorStyle
     *   [20..24) int  headerFlags (SNAPSHOT_HEADER_FLAG_*)
     *   [24..28) int  activeRows
     *   [28..32) int  activeTranscriptRows
     *   [32..36) int  scrollCounter
     *   [36..40) int  capturedRowCount
     *   [40..48) long screenGeneration
     *   [48..56) long bitmapsGeneration
     *
     * Followed by capturedRowCount records (for externalRow = topRow .. topRow + rowCount):
     *   int  internalRow    (-1 if out of range)
     *   int  statusAndFlags (low 8 bits = SNAPSHOT_ROW_*, upper bits = SNAPSHOT_ROW_FLAG_*)
     *   long generation     (0 if unallocated)
     *   If (statusAndFlags &amp; SNAPSHOT_ROW_STATUS_MASK) == SNAPSHOT_ROW_UPDATED:
     *     int  utf16Len
     *     int  styleCount   (equals columns)
     *     char[utf16Len]    little-endian UTF-16 code units
     *     long[styleCount]  little-endian per-column styles
     * </pre>
     *
     * @param cachedGenerations direct ByteBuffer of {@code totalRows * 8} bytes (little-endian
     *                          long per internal row) holding Java's cached row generations;
     *                          may be null to force copying every visible row.
     * @param dst               direct ByteBuffer receiving the snapshot.
     * @return positive total bytes written, negative {@code -requiredBytes} if {@code dst} is
     *         too small, or 0 if the handle is invalid.
     */
    public static native int emulatorCaptureFrameSnapshot(long emulator, int topRow, int rowCount, ByteBuffer cachedGenerations, ByteBuffer dst);

    /** Copies the RGBA pixels of the bitmap cell with the given style, returning the byte count. */
    public static native int emulatorGetSixelPixels(long emulator, long style, ByteBuffer dst);

    /** Fills `rect` with `[left, top, right, bottom, width, height]` of the bitmap cell and image. Returns false if not a bitmap. */
    public static native boolean emulatorGetSixelRect(long emulator, long style, int[] rect);

    /** The generation counter of the loaded images, bumped whenever they change. */
    public static native long emulatorGetBitmapsGeneration(long emulator);

    /*
     * Native facade for the Rust terminal session (see native/crates/termux-jni/src/session.rs).
     * The Java `TerminalSession` keeps the public API and delegates the IO
     * threads and descriptor ownership to these functions.
     */

    /**
     * Creates a native session owning the given PTY master descriptor and
     * starts the reader/writer/waiter threads. Returns the session handle, or
     * 0 on failure (after throwing). On success the descriptor is owned by the
     * native session and must not be closed from Java.
     */
    public static native long sessionCreate(int fileDescriptor, int pid);

    /**
     * Blocks until the next session event. Returns {@link #EVENT_CLOSED},
     * {@link #EVENT_INPUT_AVAILABLE} or {@link #EVENT_PROCESS_EXITED}.
     */
    public static native int sessionWaitEvent(long session);

    /** Copies queued PTY output into the direct buffer without blocking; 0 when empty, -1 when closed. */
    public static native int sessionReadAvailableBuffer(long session, ByteBuffer buffer, int length);

    /** Writes input bytes to the shell process through the PTY. */
    public static native void sessionWrite(long session, byte[] buffer, int offset, int length);

    /** Updates the PTY window size. */
    public static native void sessionResize(long session, int rows, int columns, int cellWidth, int cellHeight);

    /** Sends SIGKILL to the shell process if it is still running. */
    public static native void sessionFinish(long session);

    /** The waitpid status, valid once the process exited. */
    public static native int sessionGetExitStatus(long session);

    /** Shuts the session down and removes it from the native registry. */
    public static native void sessionDestroy(long session);

    /**
     * Attaches a native emulator to this session so the Rust PTY reader thread
     * parses VT/ANSI bytes directly on the background thread, forwards terminal
     * replies directly to the PTY writer, coalesces dirty frames (honoring DEC
     * Mode 2026), and emits {@link #EVENT_FRAME_READY} and
     * {@link #EVENT_CALLBACKS_PENDING}.
     */
    public static native void sessionAttachEmulator(long session, long emulator);

    /**
     * Clears the coalesced dirty-frame flag on an attached session. Call before
     * rendering/reading the screen so concurrent background updates are never lost.
     */
    public static native void sessionAckFrame(long session);

    /**
     * Clears the coalesced callback-pending flag on an attached session and returns
     * the attached emulator's pending {@code EVENT_FLAG_*} bitmask.
     */
    public static native int sessionAckCallbacks(long session);

    /**
     * Drains any remaining buffered/readable PTY output into the attached emulator
     * before shutdown (called when {@link #EVENT_PROCESS_EXITED} arrives) and returns
     * the attached emulator's pending {@code EVENT_FLAG_*} bitmask.
     */
    public static native int sessionFlushAttached(long session);

    /** Event code returned by {@link #sessionWaitEvent}: the session was shut down. */
    public static final int EVENT_CLOSED = 0;
    /** Event code returned by {@link #sessionWaitEvent}: PTY output is queued. */
    public static final int EVENT_INPUT_AVAILABLE = 1;
    /** Event code returned by {@link #sessionWaitEvent}: the shell process exited. */
    public static final int EVENT_PROCESS_EXITED = 2;
    /** Event code returned by {@link #sessionWaitEvent}: attached emulator has a new frame ready. */
    public static final int EVENT_FRAME_READY = 3;
    /** Event code returned by {@link #sessionWaitEvent}: attached emulator has UI callbacks pending. */
    public static final int EVENT_CALLBACKS_PENDING = 4;

    /*
     * Native OpenGL ES 3.0 GPU renderer facade (see native/crates/termux-jni/src/renderer.rs).
     */

    /** Creates a native GLES3 renderer bound to {@code surface}; returns 0 if unavailable. */
    public static native long rendererCreate(long emulator, Surface surface, int width, int height,
                                             float textSizePx, String fontPath, boolean bidiEnabled,
                                             float[] outMetrics);

    /** Connects a session so its Rust PTY reader wakes the GL render thread directly. */
    public static native void rendererAttachSession(long renderer, long session);

    /** Switches the emulator rendered by this GPU renderer. */
    public static native void rendererSetEmulator(long renderer, long emulator);

    /** Replaces the EGL surface and/or viewport size. */
    public static native void rendererResizeSurface(long renderer, Surface surface, int width, int height);

    /** Detaches the EGL window surface while keeping the GL context alive. */
    public static native void rendererDetachSurface(long renderer);

    /** Updates font path and text size, writing `[cellWidth, lineSpacing, ascent, lineSpacingAndAscent]` into {@code outMetrics}. */
    public static native void rendererSetFont(long renderer, float textSizePx, String fontPath, float[] outMetrics);

    /** Updates scroll, text selection, bidi mode, and scrollbar visibility. */
    public static native void rendererUpdateViewState(long renderer, int topRow, int selY1, int selY2,
                                                      int selX1, int selX2, boolean bidiEnabled,
                                                      float scrollbarAlpha);

    /** Marks the GPU renderer dirty (e.g. cursor blink, color palette change). */
    public static native void rendererNotifyDirty(long renderer);

    /** Delivers a Choreographer VSync tick to the GPU renderer. */
    public static native void rendererOnVsync(long renderer);

    /** Destroys the GPU renderer and stops its GL thread. Idempotent. */
    public static native void rendererDestroy(long renderer);

    /*
     * Decisions of the terminal view (see native/crates/termux-jni/src/view.rs), used by
     * {@link TerminalViewLogic}.
     */

    static native int viewSoftKey(int codePoint);

    static native int viewTerminalCodePoint(int eventSource, int codePoint, boolean controlDown);

    static native int viewKeyModifiers(int metaState, boolean controlDown, boolean leftAltDown, boolean shiftDown);

    static native int viewCharacterMetaState(int metaState, boolean shiftDown, boolean fnDown);

    static native int viewGridColumns(int viewWidth, float fontWidth);

    static native int viewGridRows(int viewHeight, int lineSpacing, int lineSpacingAndAscent);

    static native int viewRestoredTopRow(long emulator);

    static native int viewScroll(long emulator, int topRow, int rowsDown);

    static native long viewScreenUpdated(long emulator, int topRow, boolean selecting, boolean skipScrolling, int[] movedRows);

    static native void viewCellAt(long emulator, boolean bidiEnabled, int topRow, float x, float y, float fontWidth, int lineSpacing, int lineSpacingAndAscent, int[] cell);

    static native int viewSelectionX(long emulator, boolean bidiEnabled, int column, int row, boolean end, float fontWidth);

    static native int viewSelectionColumn(long emulator, boolean bidiEnabled, float x, int row, boolean end, int previous, float fontWidth);

    static native boolean viewIsRtlAt(long emulator, int column, int row);

    static native void viewWordAt(long emulator, int column, int row, int[] columns);

    static native void viewDragSelection(long emulator, boolean bidiEnabled, boolean end, int x, int y, float fontWidth, int lineSpacing, int lineSpacingAndAscent, int[] selection);
}
