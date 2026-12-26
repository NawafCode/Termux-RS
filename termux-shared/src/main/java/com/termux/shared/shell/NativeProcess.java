package com.termux.shared.shell;

import android.os.ParcelFileDescriptor;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import androidx.annotation.Keep;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.termux.shared.jni.ShellJni;
import com.termux.shared.logger.Logger;

import java.io.BufferedOutputStream;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * A command that native code starts and reads the output of.
 *
 * The output is only available from {@link #collect}, so {@link #getInputStream()} and
 * {@link #getErrorStream()} are empty.
 */
public final class NativeProcess extends Process {

    private static final String LOG_TAG = "NativeProcess";

    private final int mPid;
    private final int mStdoutFd;
    private final int mStderrFd;
    private final ParcelFileDescriptor mStdin;
    private final OutputStream mOutputStream;

    /** Set while {@link #collect} runs. */
    private StringBuilder mStdout;
    private StringBuilder mStderr;
    private boolean mLogOutput;

    /** Set when the command ended, after which its id can belong to another process. */
    private boolean mHasEnded;

    /** {@code null} while the command runs. */
    @Nullable
    private Integer mExitCode;

    private NativeProcess(int[] process) {
        mPid = process[0];
        mStdin = ParcelFileDescriptor.adoptFd(process[1]);
        mOutputStream = new BufferedOutputStream(new ParcelFileDescriptor.AutoCloseOutputStream(mStdin));
        mStdoutFd = process[2];
        mStderrFd = process[3];
    }

    /**
     * Start a command. {@link #collect} must be called afterwards.
     *
     * @param environment The variables as {@code NAME=value}.
     * @throws IOException If the directory or the program cannot be used.
     */
    @NonNull
    public static NativeProcess start(@NonNull String[] command, @NonNull String[] environment, @NonNull File directory) throws IOException {
        for (String argument : command) {
            if (argument.indexOf('\0') >= 0)
                throw new IOException("invalid null character in command");
        }

        int[] process = ShellJni.spawn(command, environment, directory.getPath());
        if (process.length == 1) {
            String reason = "error=" + process[0] + ", " + Os.strerror(process[0]);
            throw new IOException("Cannot run program \"" + command[0] + "\" (in directory \"" + directory + "\"): " + reason,
                new IOException(reason));
        }
        return new NativeProcess(process);
    }

    /**
     * Wait for the command to end and collect its output. Must be called once.
     *
     * @param input The text to write to the command. If empty, then its input stays open until it
     *              ends and can be written to with {@link #getOutputStream()}.
     * @param stdout Where to append the lines of stdout as they arrive.
     * @param stderr Where to append the lines of stderr as they arrive.
     * @param logLevel The custom log level that decides if the output is logged.
     * @return The exit code, or 128 and the number of the signal that ended the command.
     */
    public int collect(@Nullable String input, @NonNull StringBuilder stdout, @NonNull StringBuilder stderr, @Nullable Integer logLevel) {
        mStdout = stdout;
        mStderr = stderr;
        mLogOutput = Logger.shouldEnableLoggingForCustomLogLevel(logLevel);
        if (mLogOutput)
            Logger.logVerbose(LOG_TAG, "Using custom log level: " + logLevel + ", current log level: " + Logger.getLogLevel());

        boolean hasInput = input != null && !input.isEmpty();
        int[] pipes = {hasInput ? mStdin.detachFd() : -1, mStdoutFd, mStderrFd};
        ShellJni.collect(this, mPid, pipes, hasInput ? input + "\n" : null, mLogOutput);
        return exitValue();
    }

    @Keep
    private void onOutput(boolean isError, String lines) {
        (isError ? mStderr : mStdout).append(lines);
        if (mLogOutput) {
            // This will get truncated by LOGGER_ENTRY_MAX_LEN, likely 4KB
            Logger.logVerboseForce(Logger.getDefaultLogTag() + "Command",
                "[" + mPid + (isError ? "-stderr] " : "-stdout] ") + lines.substring(0, lines.length() - 1));
        }
    }

    /** Called before the id of the process is free. */
    @Keep
    private synchronized void onEnded() {
        mHasEnded = true;
    }

    @Keep
    private void onExit(int exitCode) {
        synchronized (this) {
            mExitCode = exitCode;
            notifyAll();
        }
        // Programs that the command left behind get no more input
        closeInput();
    }

    private void closeInput() {
        try {
            mOutputStream.close();
        } catch (IOException e) {
            // Closed already, or the command did not read everything
        }
    }

    public int getPid() {
        return mPid;
    }

    @Override
    public OutputStream getOutputStream() {
        return mOutputStream;
    }

    @Override
    public InputStream getInputStream() {
        return new ByteArrayInputStream(new byte[0]);
    }

    @Override
    public InputStream getErrorStream() {
        return new ByteArrayInputStream(new byte[0]);
    }

    @Override
    public synchronized int waitFor() throws InterruptedException {
        while (mExitCode == null) wait();
        return mExitCode;
    }

    @Override
    public synchronized int exitValue() {
        if (mExitCode == null) throw new IllegalThreadStateException("process hasn't exited");
        return mExitCode;
    }

    /**
     * Send a signal to the command, unless it ended. Programs that it left behind can keep
     * {@link #collect} running for longer, while the id of the command belongs to another process.
     *
     * @return {@code false} if the command ended before.
     */
    public synchronized boolean kill(int signal) throws ErrnoException {
        if (mHasEnded) return false;
        Os.kill(mPid, signal);
        return true;
    }

    @Override
    public void destroy() {
        try {
            if (!kill(OsConstants.SIGTERM)) return;
        } catch (ErrnoException e) {
            Logger.logWarn(LOG_TAG, "Failed to stop process " + mPid + ": " + e.getMessage());
        }
        // A shell only ends after the program it waits for
        closeInput();
    }

}
