package com.termux.shared.jni;

import androidx.annotation.Keep;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.termux.shared.errors.Error;
import com.termux.shared.logger.Logger;

import org.apache.commons.io.filefilter.IOFileFilter;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;

/**
 * Native methods behind {@code FileUtils} and {@code FileTypes}, which hold and document the
 * public API. The implementation is in {@code native/crates/termux-app}.
 *
 * Methods that return a {@code String[]} return {@code null} if they succeed. Pass the array to
 * {@link #toError(String[])} otherwise.
 */
public final class FilesJni {

    static {
        System.loadLibrary("termux");
    }

    private static final String LOG_TAG = "FileUtils";

    private FilesJni() { }

    /** Get the value of the {@code FileType} of a file. */
    public static native int fileType(@Nullable String path, boolean followLinks);

    @NonNull
    public static native String fileTypeNames(int flags);

    @NonNull
    public static native String normalizePath(@NonNull String path);

    @NonNull
    public static native String sanitizeFileName(@NonNull String name, boolean whitespace);

    public static native boolean isPermissionText(@NonNull String text);

    @NonNull
    public static native String canonicalPath(@NonNull String path, @Nullable String prefix);

    public static native boolean isPathInDirectories(@NonNull String path, @NonNull String[] directories, boolean ensureUnder);

    /** Whether one of the files, or a file below them, is not ignored. */
    public static native boolean hasOtherFiles(@NonNull String[] paths, @NonNull String[] ignored);

    @Nullable
    public static native String[] checkDirectoryIsEmpty(@Nullable String label, @Nullable String path, @Nullable String[] ignored, boolean ignoreMissing);

    @Nullable
    public static native String[] checkRegularFile(@Nullable String label, @Nullable String path, @Nullable String parent,
                                                   @Nullable String permissions, boolean set, boolean setMissingOnly,
                                                   boolean ignoreErrorsUnderParent);

    @Nullable
    public static native String[] checkDirectory(@Nullable String label, @Nullable String path, @Nullable String parent, boolean create,
                                                 @Nullable String permissions, boolean set, boolean setMissingOnly,
                                                 boolean ignoreErrorsInParent, boolean ignoreNotExecutable);

    @Nullable
    public static native String[] createRegularFile(@Nullable String label, @Nullable String path,
                                                    @Nullable String permissions, boolean set, boolean setMissingOnly);

    @Nullable
    public static native String[] createParentDirectory(@Nullable String label, @Nullable String path);

    @Nullable
    public static native String[] createSymlink(@Nullable String label, @Nullable String target, @Nullable String destination,
                                                boolean allowDangling, boolean overwrite, boolean overwriteLinksOnly);

    /** @param keepTime If copies of regular files get the time but not the mode of the source. */
    @Nullable
    public static native String[] copyOrMove(@Nullable String label, @Nullable String source, @Nullable String destination,
                                             boolean moveFile, boolean ignoreMissingSource, int allowedTypes,
                                             boolean overwrite, boolean overwriteSameTypeOnly, boolean keepTime);

    @Nullable
    public static native String[] delete(@Nullable String label, @Nullable String path, boolean ignoreMissing, boolean ignoreWrongType, int allowedTypes);

    @Nullable
    public static native String[] clearDirectory(@Nullable String label, @Nullable String path);

    /** @param cutoff The time in milliseconds after which a changed file is kept. */
    @Nullable
    public static native String[] deleteOldFiles(@Nullable String label, @Nullable String path, @Nullable IOFileFilter directoryFilter,
                                                 int days, long cutoff, boolean ignoreMissing, int allowedTypes);

    @Nullable
    public static native String[] checkFileToRead(@NonNull String label, @NonNull String path, boolean ignoreMissing);

    @Nullable
    public static native String[] prepareFileToWrite(@NonNull String label, @NonNull String path);

    /**
     * Write text as UTF-8.
     *
     * @param label The label with a space at the end, or an empty text.
     */
    @Nullable
    public static native String[] writeText(@NonNull String label, @NonNull String path, @NonNull String text, boolean append);

    /**
     * Get the default text for a single file with the result of a command.
     *
     * @param texts The stdout, stderr, exit code and error messages. Those that are not set are empty.
     */
    @NonNull
    public static native String resultText(@NonNull String[] texts, int errCode, boolean failed);

    /** Write the result of a command to one file, which appears when it is complete. */
    @Nullable
    public static native String[] writeResultFile(@NonNull String directory, @NonNull String name, @NonNull String text,
                                                   @NonNull String timestamp, boolean keepTime);

    /** Write every part of the result of a command to its own file, the one with the error code last. */
    @Nullable
    public static native String[] writeResultFiles(@NonNull String directory, @NonNull String suffix, @NonNull String[] texts,
                                                    int errCode, @NonNull String timestamp, boolean keepTime);

    @Nullable
    private static native String[] extractBootstrap(@NonNull ByteBuffer archive, @NonNull String directory);

    /**
     * Unpack the bootstrap packages and create the symbolic links that they list.
     *
     * @param archive A direct buffer with the zip file.
     * @return The error if a directory could not be created.
     * @throws IOException If the archive or a file is the problem.
     */
    @Nullable
    public static Error unpackBootstrap(@NonNull ByteBuffer archive, @NonNull String directory) throws IOException {
        String[] result = extractBootstrap(archive, directory);
        if (result != null && result.length == 2) throw new NativeFileException(result[0], result[1]);
        return toError(result);
    }

    /** Always returns {@code null}. */
    @Nullable
    public static native String[] setPermissions(@Nullable String label, @Nullable String path, @Nullable String permissions, boolean missingOnly);

    @Nullable
    public static native String[] checkPermissions(@Nullable String label, @Nullable String path, @Nullable String permissions, boolean ignoreNotExecutable);

    /** Get the {@link Error} for the result of an operation, {@code null} if it succeeded. */
    @Nullable
    public static Error toError(@Nullable String[] result) {
        if (result == null) return null;

        String type = result[0];
        Integer code = Integer.valueOf(result[1]);
        String message = result[2];
        if (result.length == 4) return new Error(type, code, message).setLabel(result[3]);

        NativeFileException exception = new NativeFileException(result[4], result[5]);
        for (int i = 6; i < result.length; i += 2) {
            exception.addSuppressed(new NativeFileException(result[i], result[i + 1]));
        }
        return new Error(type, code, message, exception).setLabel(result[3]);
    }

    /** Shows like the exception that Java has for the failure, which older Android versions lack. */
    private static final class NativeFileException extends IOException {

        private final String mClassName;

        NativeFileException(String className, String message) {
            super(message);
            mClassName = className;
        }

        @NonNull
        @Override
        public String toString() {
            return mClassName + ": " + getMessage();
        }
    }

    // Called by the native code

    @Keep
    private static void logVerbose(String message) {
        Logger.logVerbose(LOG_TAG, message);
    }

    @Keep
    private static void logError(String message) {
        Logger.logError(LOG_TAG, message);
    }

    @Keep
    private static void logUntaggedError(String message) {
        Logger.logError(message);
    }

    @Keep
    private static boolean acceptsDirectory(IOFileFilter filter, String path) {
        return filter.accept(new File(path));
    }

}
