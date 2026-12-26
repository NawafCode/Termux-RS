package com.termux.terminal;

/** The bytes a terminal sends for a key. The implementation is in Rust. */
public final class KeyHandler {

    public static final int KEYMOD_ALT = 0x80000000;
    public static final int KEYMOD_CTRL = 0x40000000;
    public static final int KEYMOD_SHIFT = 0x20000000;
    public static final int KEYMOD_NUM_LOCK = 0x10000000;

    /** Returns {@code null} for a termcap name that is not a key. */
    static String getCodeFromTermcap(String termcap, boolean cursorKeysApplication, boolean keypadApplication) {
        return JNI.keyHandlerGetCodeFromTermcap(termcap, cursorKeysApplication, keypadApplication);
    }

    /**
     * Get the bytes to send for a key.
     *
     * @param keyCode The code of the key in {@link android.view.KeyEvent}.
     * @param keyMode The {@code KEYMOD_} flags of the modifiers that are on.
     * @param cursorApp If the terminal is in application cursor keys mode.
     * @param keypadApplication If the terminal is in application keypad mode.
     * @return Returns {@code null} if the key goes through the normal text input.
     */
    public static String getCode(int keyCode, int keyMode, boolean cursorApp, boolean keypadApplication) {
        return JNI.keyHandlerGetCode(keyCode, keyMode, cursorApp, keypadApplication);
    }

}
