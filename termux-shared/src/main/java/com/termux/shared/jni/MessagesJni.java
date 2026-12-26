package com.termux.shared.jni;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Native methods behind {@code Error}, {@code Logger} and {@code MarkdownUtils}, which hold the
 * public API. The implementation is in {@code native/crates/termux-app}.
 */
public final class MessagesJni {

    static {
        System.loadLibrary("termux");
    }

    private MessagesJni() { }

    /** Get the length of the longest run of backticks. */
    public static native int maxConsecutiveBackticks(@NonNull String text);

    /** Get the text as a markdown code block, or as inline code. */
    @NonNull
    public static native String markdownCode(@NonNull String text, boolean block);

    @NonNull
    public static native String markdownLink(@NonNull String label, @NonNull String url);

    /** Get the stack traces as text for the log, or for a report in markdown. */
    @NonNull
    public static native String stackTraces(@NonNull String label, @Nullable String[] stackTraces, boolean markdown);

    /** Get the text of an error for the log. */
    @NonNull
    public static native String errorLog(@NonNull String type, int code, @Nullable String message, @Nullable String[] stackTraces);

    /** Get the text of an error for a toast. */
    @NonNull
    public static native String minimalErrorLog(@NonNull String type, int code, @Nullable String message);

    /** Get the text of an error for a report in markdown. */
    @NonNull
    public static native String errorMarkdown(@NonNull String type, int code, @Nullable String message, @Nullable String[] stackTraces);

    /**
     * Splits a message that is too long for one entry of the log, after a line if possible.
     *
     * @param maxEntrySize The most characters in a part.
     * @return Returns the indexes at which the parts end.
     */
    @NonNull
    public static native int[] logPartEnds(@NonNull String message, int maxEntrySize);

}
