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

    /** Formats the permission bits of a {@code stat(2)} mode like {@code rwxr-x---}. */
    public static native String formatMode(int mode);

    /** The reverse of {@link #formatMode(int)}. */
    public static native int parseMode(String permissions);

    public static native String removeProtocol(String url);

    public static native boolean areUrlsEqual(String url1, String url2);

}
