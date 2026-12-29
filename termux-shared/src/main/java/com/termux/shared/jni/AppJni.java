package com.termux.shared.jni;

import androidx.annotation.Keep;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Native methods behind the services and providers of the app. The implementation is in
 * {@code native/crates/termux-app}.
 */
public final class AppJni {

    /** What {@link #sessionAction(int, int)} returns, added up. */
    public static final int SESSION_STORE_AS_CURRENT = 1;
    public static final int SESSION_SWITCH = 1 << 1;
    public static final int SESSION_OPEN_ACTIVITY = 1 << 2;
    public static final int SESSION_ACTION_INVALID = 1 << 3;

    /** What {@link #shellCreateMode(String, String)} returns. */
    public static final int CREATE_ALWAYS = 0;
    public static final int CREATE_IF_NAME_IS_NEW = 1;
    public static final int CREATE_ERROR_NAME_UNSET = 2;
    public static final int CREATE_ERROR_UNKNOWN_MODE = 3;

    /** How many texts describe a document: its id, name, whether it is a directory, size, time and flags. */
    public static final int DOCUMENT_TEXTS = 6;

    static {
        System.loadLibrary("termux");
    }

    private AppJni() { }

    @NonNull
    public static native String notificationText(int sessions, int tasks, boolean wakeLockHeld);

    /** Get what to do with a new session of a plugin. */
    public static native int sessionAction(int action, int sessions);

    /** Get when to create a shell for a plugin. Texts that are not set are empty. */
    public static native int shellCreateMode(@NonNull String mode, @NonNull String shellName);

    /** Get the {@link #DOCUMENT_TEXTS} of a file. */
    @NonNull
    public static native String[] document(@NonNull String id);

    /** Get the {@link #DOCUMENT_TEXTS} of all files in a directory, {@code null} if it cannot be read. */
    @Nullable
    public static native String[] childDocuments(@NonNull String directory);

    /**
     * Get the {@link #DOCUMENT_TEXTS} of files with the query in their lower case name,
     * {@code null} if a directory cannot be read.
     *
     * @param home Links that leave this directory are not followed.
     * @param hasOwnLetterCase If the language of the user changes the case of ASCII letters differently.
     */
    @Nullable
    public static native String[] searchDocuments(@NonNull String root, @NonNull String query, @NonNull String home, boolean hasOwnLetterCase);

    /**
     * Create a file or directory, with a number in its name if the name is taken.
     *
     * @param path Gets the path in its first element, also after a failure.
     */
    public static native boolean createDocument(@NonNull String parent, @NonNull String name, boolean isDirectory, @NonNull String[] path);

    /** Get each key and its value from the output of {@code getprop}, without values with several lines. */
    @NonNull
    public static native String[] systemProperties(@NonNull String output);

    /** Get the name of a user, {@code null} if it has none. */
    @Nullable
    public static native String userName(int uid);

    /** Get the SELinux context of a process, or of this one for {@code 0}. {@code null} if it cannot be read. */
    @Nullable
    public static native String processContext(int pid);

    /** Get the SELinux context of a file, {@code null} if it cannot be read. */
    @Nullable
    public static native String fileContext(@NonNull String path);

    /** Replace {@code $PREFIX} or {@code ~/} at the start of a path. */
    @NonNull
    public static native String expandPath(@NonNull String path, @NonNull String prefix, @NonNull String home);

    /** The opposite of {@link #expandPath(String, String, String)}, for paths inside of the two directories. */
    @NonNull
    public static native String unexpandPath(@NonNull String path, @NonNull String prefix, @NonNull String home);

    /** Get the directory in which a working directory may be created at a path. */
    @NonNull
    public static native String workingDirectoryParent(@NonNull String path, @NonNull String files, @NonNull String storage, @NonNull String externalStorage);

    // Called by the native code

    @Keep
    private static String toLowerCase(String name) {
        return name.toLowerCase();
    }

}
