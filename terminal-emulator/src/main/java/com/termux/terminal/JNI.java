package com.termux.terminal;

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

    /** The child process id, or -1 once reaped. */
    public static native int sessionGetPid(long session);

    /** The waitpid status, valid once the process exited. */
    public static native int sessionGetExitStatus(long session);

    /** Stops the IO threads and closes the descriptors. Idempotent. */
    public static native void sessionShutdown(long session);

    /** Shuts the session down and removes it from the native registry. */
    public static native void sessionDestroy(long session);

    /** Event code returned by {@link #sessionWaitEvent}: the session was shut down. */
    public static final int EVENT_CLOSED = 0;
    /** Event code returned by {@link #sessionWaitEvent}: PTY output is queued. */
    public static final int EVENT_INPUT_AVAILABLE = 1;
    /** Event code returned by {@link #sessionWaitEvent}: the shell process exited. */
    public static final int EVENT_PROCESS_EXITED = 2;

}
