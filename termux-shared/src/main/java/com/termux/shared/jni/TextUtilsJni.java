package com.termux.shared.jni;

/**
 * Native methods behind the text utility classes of this library, which hold
 * the public API. The implementation is in {@code native/crates/termux-jni/src/text_utils.rs}.
 *
 * No argument may be {@code null}.
 */
public final class TextUtilsJni {

    static {
        System.loadLibrary("termux");
    }

    private TextUtilsJni() { }

    public static native String[] tokenizeArguments(String arguments, boolean stringify);

    public static native float parseFloat(String value, float def);

    public static native int parseInt(String value, int def);

    public static native String bytesToHex(byte[] bytes);

    /** Get the distinct URLs of a text in order of appearance. */
    public static native String[] findUrls(String text);

}
