package com.termux.shared.jni;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Native methods behind the properties and preferences classes of this library,
 * which hold the public API. The implementation is in {@code native/crates/termux-app}.
 */
public final class SettingsJni {

    static {
        System.loadLibrary("termux");
    }

    private SettingsJni() { }

    /**
     * Reads text in the format of {@link java.util.Properties#load(java.io.Reader)}.
     *
     * @return Returns each key followed by its value.
     * @throws IllegalArgumentException if a unicode escape is malformed.
     */
    @NonNull
    public static native String[] parseProperties(@NonNull String text);

    /**
     * Get the night mode that replaces the deprecated {@code use-black-ui}.
     *
     * @param lowerCase The value of {@code use-black-ui} in lower case.
     * @param nightModeSet If the night mode is set as well, which then wins.
     */
    @Nullable
    public static native String nightModeForBlackUi(@NonNull String lowerCase, boolean nightModeSet);

    /**
     * Interprets a property of {@code termux.properties}.
     *
     * @param key The key of the property.
     * @param value The text in the file, or {@code null} if the key is not there.
     * @param lowerCase The {@code value} in lower case.
     * @param home The directory to use if the default working directory is not usable.
     * @return Returns the type of the internal value, the value as text, and the error to log if
     * the text is invalid. The type is {@code boolean}, {@code int}, {@code float}, {@code string},
     * {@code null}, or {@code input} for {@code value} itself.
     */
    @NonNull
    public static native String[] interpretProperty(@NonNull String key, @Nullable String value,
                                                    @Nullable String lowerCase, @NonNull String home);

    /** Get the default, minimum and maximum font size. */
    @NonNull
    public static native int[] defaultFontSizes(float dipInPixels);

    /** Get the next larger or smaller font size. */
    public static native int changedFontSize(int fontSize, boolean increase, int min, int max);

}
