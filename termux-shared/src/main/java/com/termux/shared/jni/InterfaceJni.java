package com.termux.shared.jni;

import androidx.annotation.NonNull;

/**
 * Decisions of the extra keys, the session list and the shortcuts. The callers do what the numbers
 * say. The implementation is in {@code rust/interface-logic-rs}.
 */
public final class InterfaceJni {

    /** What {@link #extraKeyTouch(int, float, boolean, boolean, int)} returns, added up. */
    public static final int TOUCH_HIGHLIGHT = 1;
    public static final int TOUCH_START_TIMERS = 1 << 1;
    public static final int TOUCH_STOP_TIMERS = 1 << 2;
    public static final int TOUCH_REMOVE_HIGHLIGHT = 1 << 3;
    public static final int TOUCH_SHOW_POPUP = 1 << 4;
    public static final int TOUCH_CLOSE_POPUP = 1 << 5;
    public static final int TOUCH_PRESS_POPUP_KEY = 1 << 6;
    public static final int TOUCH_PRESS_KEY = 1 << 7;

    /** The state of a special button such as ctrl, added up. */
    public static final int BUTTON_CREATED = 1;
    public static final int BUTTON_ACTIVE = 1 << 1;
    public static final int BUTTON_LOCKED = 1 << 2;
    /** Added by {@link #readSpecialButton(int, boolean)}. */
    public static final int BUTTON_PRESSED = 1 << 3;

    /** The modifiers of {@link #macroKeys(String)}, added up. */
    public static final int MODIFIER_CTRL = 1;
    public static final int MODIFIER_ALT = 1 << 1;
    public static final int MODIFIER_SHIFT = 1 << 2;
    public static final int MODIFIER_FN = 1 << 3;

    /** What {@link #sessionLabelStyle(boolean, int)} returns, added up. */
    public static final int LABEL_STRUCK_THROUGH = 1;
    public static final int LABEL_FAILED = 1 << 1;

    /** What {@link #sessionAfterRemoval(int, int)} returns if no session is left. */
    public static final int NO_SESSION = -1;

    /** What {@link #keyboardShortcut(int, int, int)} returns. */
    public static final int SHORTCUT_NEXT_SESSION = 1;
    public static final int SHORTCUT_PREVIOUS_SESSION = 2;
    public static final int SHORTCUT_OPEN_DRAWER = 3;
    public static final int SHORTCUT_CLOSE_DRAWER = 4;
    public static final int SHORTCUT_TOGGLE_KEYBOARD = 5;
    public static final int SHORTCUT_MENU = 6;
    public static final int SHORTCUT_RENAME_SESSION = 7;
    public static final int SHORTCUT_NEW_SESSION = 8;
    public static final int SHORTCUT_SELECT_URL = 9;
    public static final int SHORTCUT_PASTE = 10;
    public static final int SHORTCUT_LARGER_TEXT = 11;
    public static final int SHORTCUT_SMALLER_TEXT = 12;
    /** The first session, and the others after it. */
    public static final int SHORTCUT_SESSION = 100;

    /** What {@link #volumeKey(boolean, boolean, int)} returns. */
    public static final int VOLUME_KEY_CTRL = 1;
    public static final int VOLUME_KEY_FN = 2;

    /** What {@link #fnKey(int)} returns, above the bits of {@link #FN_VALUE}. */
    public static final int FN_KEY_CODE = 1;
    public static final int FN_CHARACTER = 2;
    public static final int FN_ALT_CHARACTER = 3;
    public static final int FN_SHOW_VOLUME = 4;
    public static final int FN_TOGGLE_TOOLBAR = 5;
    public static final int FN_KIND_SHIFT = 24;
    public static final int FN_VALUE = (1 << FN_KIND_SHIFT) - 1;

    /** What {@link #softKeyboardToggle(boolean, boolean, boolean, boolean)} returns. */
    public static final int KEYBOARD_DISABLE = 1;
    public static final int KEYBOARD_ENABLE = 2;
    public static final int KEYBOARD_ENABLE_WITH_DELAY = 3;
    public static final int KEYBOARD_KEEP_DISABLED = 4;
    public static final int KEYBOARD_TOGGLE = 5;

    static {
        System.loadLibrary("termux");
    }

    private InterfaceJni() { }

    public static native int longPressTimeout(int duration);

    public static native int longPressRepeatDelay(int oldDelay, int newDelay);

    /** Get what a touch event on an extra key does. */
    public static native int extraKeyTouch(int action, float y, boolean hasPopup, boolean popupShown, int longPressCount);

    /** Get the state of a special button after a tap. */
    public static native int tapSpecialButton(int state);

    /** Get the state of a special button after a long press. */
    public static native int holdSpecialButton(int state);

    /** Get the state of a special button after a key was typed with it. */
    public static native int readSpecialButton(int state, boolean useUp);

    /** Get the keys that a macro presses, each after a hexadecimal digit with its modifiers. */
    @NonNull
    public static native String[] macroKeys(@NonNull String macro);

    /** Get the meta state of a key event. */
    public static native int extraKeyMetaState(boolean ctrl, boolean alt, boolean shift, boolean fn);

    public static native int toolbarHeight(float defaultHeight, int rows, float scaleFactor);

    /** Get the text of a session in the drawer. Texts that are not set are empty. */
    @NonNull
    public static native String sessionLabel(int position, @NonNull String name, @NonNull String title);

    /** Get where the bold part of {@link #sessionLabel(int, String, String)} ends. */
    public static native int sessionLabelBoldLength(int position, @NonNull String name);

    public static native int sessionLabelStyle(boolean running, int exitStatus);

    /** Get the text shown for a moment when the session changes. Texts that are not set are empty. */
    @NonNull
    public static native String sessionToast(int index, boolean hasName, @NonNull String name, @NonNull String title);

    public static native int nextSession(int index, int size, boolean forward);

    /** Get the session to show after the one at the index was removed. */
    public static native int sessionAfterRemoval(int index, int size);

    /** Get whether a finished session closes without waiting for the enter key. */
    public static native boolean closesWhenFinished(boolean isTelevision, int sessions, int exitStatus, boolean hasPendingResult);

    /** Get what ctrl+alt and a key do, 0 if nothing. */
    public static native int keyboardShortcut(int keyCode, int character, int characterWithShift);

    /** Get what a volume key is used for, 0 if for the volume. */
    public static native int volumeKey(boolean disabled, boolean fromKeyboard, int keyCode);

    /** Get what a character does while fn is down, 0 if nothing. */
    public static native int fnKey(int codePoint);

    /** Get whether a pinch makes the text larger (1) or smaller (-1), 0 if it is too small. */
    public static native int fontSizeStep(float scale);

    /** Get what the key that toggles the soft keyboard does. */
    public static native int softKeyboardToggle(boolean toggleDisables, boolean isDisabled, boolean isEnabledInSettings, boolean showWithDelay);

    /** What {@link #bottomMargin} changes. The values are added up. */
    public static final int MARGIN_SET_NOW = 1;
    public static final int MARGIN_RESET_IN_NEXT_MEASURE = 2;
    public static final int MARGIN_RESTORE_IN_NEXT_MEASURE = 4;
    public static final int MARGIN_STORE_RESET_TIME = 8;
    public static final int MARGIN_STORE_EXTRA_RESET_TIME = 16;
    public static final int MARGIN_FORGET = 32;
    public static final int MARGIN_STORE = 64;

    /**
     * Decide on the margin that keeps the bottom of the app above the soft keyboard.
     *
     * @param sinceReset The milliseconds since {@link #MARGIN_STORE_RESET_TIME}.
     * @param sinceExtraReset The milliseconds since {@link #MARGIN_STORE_EXTRA_RESET_TIME}.
     * @return Returns the changes and the margin they use.
     */
    @NonNull
    public static native int[] bottomMargin(int windowLeft, int windowTop, int windowRight, int windowBottom,
                                            int viewLeft, int viewBottom, int bottomMargin,
                                            long sinceReset, long sinceExtraReset);

    /** Get the height of the app in full screen, where Android does not make room for the keyboard. */
    public static native int fullScreenHeight(int fullHeight, int usableHeight, int navBarHeight);

}
