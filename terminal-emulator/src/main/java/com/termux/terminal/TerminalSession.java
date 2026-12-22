package com.termux.terminal;

import android.annotation.SuppressLint;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicLong;

/**
 * A terminal session, consisting of a process coupled to a terminal interface.
 * <p>
 * The subprocess will be executed by {@link #initializeEmulator}, and when the size is made known by a call to
 * {@link #updateSize(int, int, int, int)} terminal emulation will begin.
 * <p>
 * All terminal emulation and callback methods will be performed on the main thread: the IO threads
 * (reader, writer, waiter) and the PTY descriptor live in the Rust core
 * (`native/crates/termux-core/src/session.rs`) and are reached through {@link JNI}; a single Java
 * poller thread forwards native events (input available, process exited) to the main handler, which
 * pulls the output bytes and feeds the emulator.
 * <p>
 * The child process may be exited forcefully by using the {@link #finishIfRunning()} method.
 * <p>
 * NOTE: The terminal session may outlive the EmulatorView, so be careful with callbacks!
 */
public final class TerminalSession extends TerminalOutput implements AutoCloseable {

    private static final int MSG_NEW_INPUT = JNI.EVENT_INPUT_AVAILABLE;
    private static final int MSG_PROCESS_EXITED = JNI.EVENT_PROCESS_EXITED;
    private static final int MSG_FRAME_READY = JNI.EVENT_FRAME_READY;
    private static final int MSG_CALLBACKS_PENDING = JNI.EVENT_CALLBACKS_PENDING;

    public final String mHandle = UUID.randomUUID().toString();

    TerminalEmulator mEmulator;

    /** The native session handle, 0 before {@link #initializeEmulator} and after {@link #close}. */
    private final AtomicLong mNativeSession = new AtomicLong(0);

    /** Callback which gets notified when a session finishes or changes title. */
    TerminalSessionClient mClient;

    /** The pid of the shell process. 0 if not started and -1 if finished running. */
    int mShellPid;

    /** The exit status of the shell process. Only valid if {@link #mShellPid} is -1. */
    int mShellExitStatus;

    /** Buffer to write translate code points into utf8 before writing to the process. */
    private final byte[] mUtf8InputBuffer = new byte[5];

    /** Set by the application for user identification of session, not by terminal. */
    public String mSessionName;

    final Handler mMainThreadHandler = new MainThreadHandler();

    private final String mShellPath;
    private final String mCwd;
    private final String[] mArgs;
    private final String[] mEnv;
    private final Integer mTranscriptRows;


    private static final String LOG_TAG = "TerminalSession";

    public TerminalSession(String shellPath, String cwd, String[] args, String[] env, Integer transcriptRows, TerminalSessionClient client) {
        this.mShellPath = shellPath;
        this.mCwd = cwd;
        this.mArgs = args;
        this.mEnv = env;
        this.mTranscriptRows = transcriptRows;
        this.mClient = client;
    }

    /** The native session handle, used by {@link TerminalGpuRenderer}. */
    long getNativeHandle() {
        return mNativeSession.get();
    }

    /**
     * Releases the native session: stops the IO threads, closes the PTY and
     * removes the session from the native registry. Idempotent. It is called
     * deterministically from {@link #cleanupResources} when the shell process
     * exits, instead of relying on the deprecated {@code finalize()} and the
     * GC's timing to reclaim the native resources.
     */
    @Override
    public void close() {
        long handle = mNativeSession.getAndSet(0);
        if (handle != 0) {
            JNI.sessionDestroy(handle);
        }
    }

    /**
     * @param client The {@link TerminalSessionClient} interface implementation to allow
     *               for communication between {@link TerminalSession} and its client.
     */
    public void updateTerminalSessionClient(TerminalSessionClient client) {
        mClient = client;

        if (mEmulator != null)
            mEmulator.updateTerminalSessionClient(client);
    }

    /** Inform the attached pty of the new size and reflow or initialize the emulator. */
    public void updateSize(int columns, int rows, int cellWidthPixels, int cellHeightPixels) {
        if (mEmulator == null) {
            initializeEmulator(columns, rows, cellWidthPixels, cellHeightPixels);
        } else {
            // The native session may already have been released (e.g. when the shell
            // process exited and {@link #cleanupResources} ran). The emulator itself
            // stays alive so the transcript remains viewable, but no native call may
            // be made against handle 0 - the registry would reject it and throw.
            long handle = mNativeSession.get();
            if (handle != 0)
                JNI.sessionResize(handle, rows, columns, cellWidthPixels, cellHeightPixels);
            mEmulator.resize(columns, rows, cellWidthPixels, cellHeightPixels);
        }
    }

    /** The terminal title as set through escape sequences or null if none set. */
    public String getTitle() {
        return (mEmulator == null) ? null : mEmulator.getTitle();
    }

    /**
     * Set the terminal emulator's window size and start terminal emulation.
     *
     * @param columns The number of columns in the terminal window.
     * @param rows    The number of rows in the terminal window.
     */
    public void initializeEmulator(int columns, int rows, int cellWidthPixels, int cellHeightPixels) {
        mEmulator = new TerminalEmulator(this, columns, rows, cellWidthPixels, cellHeightPixels, mTranscriptRows, mClient);

        int[] processId = new int[1];
        int terminalFileDescriptor = JNI.createSubprocess(mShellPath, mCwd, mArgs, mEnv, processId, rows, columns, cellWidthPixels, cellHeightPixels);
        mShellPid = processId[0];

        final long sessionHandle = JNI.sessionCreate(terminalFileDescriptor, mShellPid);
        if (sessionHandle == 0) {
            // On failure the native side has already closed the descriptor.
            throw new IllegalStateException("Failed to create the native terminal session");
        }
        mNativeSession.set(sessionHandle);
        mEmulator.pushColorsToNativeIfModified();
        JNI.sessionAttachEmulator(sessionHandle, mEmulator.getNativeHandle());

        mClient.setTerminalShellPid(this, mShellPid);

        new Thread("TermSessionPoller[pid=" + mShellPid + "]") {
            @Override
            public void run() {
                while (true) {
                    int event = JNI.sessionWaitEvent(sessionHandle);
                    if (event == JNI.EVENT_CLOSED) return;
                    mMainThreadHandler.sendEmptyMessage(event);
                }
            }
        }.start();
    }

    /** Write data to the shell process. */
    @Override
    public void write(byte[] data, int offset, int count) {
        long handle = mNativeSession.get();
        if (mShellPid > 0 && handle != 0) JNI.sessionWrite(handle, data, offset, count);
    }

    /** Write the Unicode code point to the terminal encoded in UTF-8. */
    public void writeCodePoint(boolean prependEscape, int codePoint) {
        if (codePoint > 1114111 || (codePoint >= 0xD800 && codePoint <= 0xDFFF)) {
            // 1114111 (= 2**16 + 1024**2 - 1) is the highest code point, [0xD800,0xDFFF] is the surrogate range.
            throw new IllegalArgumentException("Invalid code point: " + codePoint);
        }

        int bufferPosition = 0;
        if (prependEscape) mUtf8InputBuffer[bufferPosition++] = 27;

        if (codePoint <= /* 7 bits */0b1111111) {
            mUtf8InputBuffer[bufferPosition++] = (byte) codePoint;
        } else if (codePoint <= /* 11 bits */0b11111111111) {
            /* 110xxxxx leading byte with leading 5 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b11000000 | (codePoint >> 6));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | (codePoint & 0b111111));
        } else if (codePoint <= /* 16 bits */0b1111111111111111) {
            /* 1110xxxx leading byte with leading 4 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b11100000 | (codePoint >> 12));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | ((codePoint >> 6) & 0b111111));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | (codePoint & 0b111111));
        } else { /* We have checked codePoint <= 1114111 above, so we have max 21 bits = 0b111111111111111111111 */
            /* 11110xxx leading byte with leading 3 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b11110000 | (codePoint >> 18));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | ((codePoint >> 12) & 0b111111));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | ((codePoint >> 6) & 0b111111));
            /* 10xxxxxx continuation byte with following 6 bits */
            mUtf8InputBuffer[bufferPosition++] = (byte) (0b10000000 | (codePoint & 0b111111));
        }
        write(mUtf8InputBuffer, 0, bufferPosition);
    }

    public TerminalEmulator getEmulator() {
        return mEmulator;
    }

    /** Notify the {@link #mClient} that the screen has changed. */
    protected void notifyScreenUpdate() {
        mClient.onTextChanged(this);
    }

    /** Reset state for terminal emulator state. */
    public void reset() {
        mEmulator.reset();
        notifyScreenUpdate();
    }

    /** Finish this terminal session by sending SIGKILL to the shell. */
    public void finishIfRunning() {
        if (isRunning()) {
            long handle = mNativeSession.get();
            if (handle != 0) {
                JNI.sessionFinish(handle);
            }
        }
    }

    /** Cleanup resources when the process exits. */
    void cleanupResources(int exitStatus) {
        synchronized (this) {
            mShellPid = -1;
            mShellExitStatus = exitStatus;
        }

        // Stop the native reader/writer/waiter threads, close the PTY and
        // remove the session from the native registry.
        close();
    }

    @Override
    public void titleChanged(String oldTitle, String newTitle) {
        mClient.onTitleChanged(this);
    }

    public synchronized boolean isRunning() {
        return mShellPid != -1;
    }

    /** Only valid if not {@link #isRunning()}. */
    public synchronized int getExitStatus() {
        return mShellExitStatus;
    }

    @Override
    public void onCopyTextToClipboard(String text) {
        mClient.onCopyTextToClipboard(this, text);
    }

    @Override
    public void onPasteTextFromClipboard() {
        mClient.onPasteTextFromClipboard(this);
    }

    @Override
    public void onBell() {
        mClient.onBell(this);
    }

    @Override
    public void onColorsChanged() {
        mClient.onColorsChanged(this);
    }

    public int getPid() {
        return mShellPid;
    }

    /** Returns the shell's working directory or null if it was unavailable. */
    public String getCwd() {
        if (mShellPid < 1) {
            return null;
        }
        try {
            final String cwdSymlink = String.format("/proc/%s/cwd/", mShellPid);
            String outputPath = new File(cwdSymlink).getCanonicalPath();
            String outputPathWithTrailingSlash = outputPath;
            if (!outputPath.endsWith("/")) {
                outputPathWithTrailingSlash += '/';
            }
            if (!cwdSymlink.equals(outputPathWithTrailingSlash)) {
                return outputPath;
            }
        } catch (IOException | SecurityException e) {
            Logger.logStackTraceWithMessage(mClient, LOG_TAG, "Error getting current directory", e);
        }
        return null;
    }

    @SuppressLint("HandlerLeak")
    class MainThreadHandler extends Handler {

        final ByteBuffer mReceiveBuffer = ByteBuffer.allocateDirect(64 * 1024);

        MainThreadHandler() {
            super(Looper.myLooper() != null ? Looper.myLooper() : Looper.getMainLooper());
        }

        /** Pulls all queued output into the emulator on the main thread. */
        private void drainOutput() {
            long handle = mNativeSession.get();
            if (handle == 0) return;
            int bytesRead;
            boolean changed = false;
            while ((bytesRead = JNI.sessionReadAvailableBuffer(handle, mReceiveBuffer, mReceiveBuffer.capacity())) > 0) {
                mEmulator.append(mReceiveBuffer, bytesRead);
                changed = true;
            }
            if (changed) notifyScreenUpdate();
        }

        @Override
        public void handleMessage(Message msg) {
            if (msg.what == MSG_FRAME_READY) {
                long handle = mNativeSession.get();
                if (handle != 0) JNI.sessionAckFrame(handle);
                notifyScreenUpdate();
            } else if (msg.what == MSG_CALLBACKS_PENDING) {
                long handle = mNativeSession.get();
                if (handle != 0) {
                    int flags = JNI.sessionAckCallbacks(handle);
                    if (mEmulator != null) mEmulator.drainPendingCallbacks(flags);
                }
            } else if (msg.what == MSG_NEW_INPUT) {
                drainOutput();
            } else if (msg.what == MSG_PROCESS_EXITED) {
                long handle = mNativeSession.get();
                if (handle != 0) {
                    int flags = JNI.sessionFlushAttached(handle);
                    if (mEmulator != null) mEmulator.drainPendingCallbacks(flags);
                }
                // The reader may have queued the last output before the exit
                // event; drain it before the session is shut down, matching
                // the original handler which read the queue on every message.
                drainOutput();

                int exitStatus = (handle != 0) ? JNI.sessionGetExitStatus(handle) : mShellExitStatus;
                cleanupResources(exitStatus);

                String exitDescription = "\r\n[Process completed";
                if (exitStatus > 0) {
                    // Non-zero process exit.
                    exitDescription += " (code " + exitStatus + ")";
                } else if (exitStatus < 0) {
                    // Negated signal.
                    exitDescription += " (signal " + (-exitStatus) + ")";
                }
                exitDescription += " - press Enter]";

                byte[] bytesToWrite = exitDescription.getBytes(StandardCharsets.UTF_8);
                mEmulator.append(bytesToWrite, bytesToWrite.length);
                notifyScreenUpdate();

                mClient.onSessionFinished(TerminalSession.this);
            }
        }

    }

}
