package com.termux.shared.jni;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.termux.shared.shell.NativeProcess;

/**
 * Native methods behind {@code AppShell} and the shell environment, which hold and document the
 * public API. The implementation is in {@code native/crates/termux-core} and {@code termux-app}.
 */
public final class ShellJni {

    static {
        System.loadLibrary("termux");
    }

    private ShellJni() { }

    /** Whether a shell accepts the name of an environment variable. */
    public static native boolean isVariableName(@NonNull String name);

    /** Get the line that sets a variable when a shell reads the file. */
    @NonNull
    public static native String dotEnvLine(@NonNull String name, @NonNull String value, boolean escaped);

    /**
     * Get the name of the program that has to run a file, {@code null} if the file runs by itself
     * or cannot be read.
     */
    @Nullable
    public static native String interpreter(@NonNull String path);

    /**
     * Start a command.
     *
     * @return The process id and the pipes for stdin, stdout and stderr, or only the {@code errno}.
     */
    @NonNull
    public static native int[] spawn(@NonNull String[] command, @NonNull String[] environment, @NonNull String directory);

    /**
     * Report to the process until the command ended and its output is read.
     *
     * @param pipes The pipes for stdin, stdout and stderr, which this closes. The first one is
     *              {@code -1} if there is no input.
     * @param byLine If every line is reported on its own.
     */
    public static native void collect(@NonNull NativeProcess process, int pid, @NonNull int[] pipes, @Nullable String input, boolean byLine);

}
