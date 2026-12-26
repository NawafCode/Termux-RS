package reference;

import java.util.ArrayList;
import java.util.List;

/**
 * Decisions of the extra keys, the session list and the shortcuts before the port to Rust. Do not
 * change them. Where the original calls Android, there is a number for each call.
 */
public final class InterfaceLogicReference {

    /** From {@code ExtraKeysView.setLongPressTimeout()}. */
    public static int longPressTimeout(int longPressDuration) {
        if (longPressDuration >= 200 && longPressDuration <= 3000) {
            return longPressDuration;
        } else {
            return 400;
        }
    }

    /** From {@code ExtraKeysView.setLongPressRepeatDelay()}, which checks the old value. */
    public static int longPressRepeatDelay(int mLongPressRepeatDelay, int longPressRepeatDelay) {
        if (mLongPressRepeatDelay >= 5 && mLongPressRepeatDelay <= 2000) {
            return longPressRepeatDelay;
        } else {
            return 80;
        }
    }

    /**
     * From the touch listener in {@code ExtraKeysView.reload()}: 1 highlights the button, 2 starts
     * the timers, 4 stops them, 8 removes the highlight, 16 shows the popup, 32 closes it, 64
     * presses the key of the popup and 128 the key itself.
     */
    public static int extraKeyTouch(int action, float y, boolean hasPopup, boolean popupShown, int mLongPressCount) {
        int calls = 0;
        switch (action) {
            case 0: // ACTION_DOWN
                calls |= 1;
                calls |= 2;
                return calls;
            case 2: // ACTION_MOVE
                if (hasPopup) {
                    if (!popupShown && y < 0) {
                        calls |= 4;
                        calls |= 8;
                        calls |= 16;
                        popupShown = true;
                    }
                    if (popupShown && y > 0) {
                        calls |= 1;
                        calls |= 32;
                    }
                }
                return calls;
            case 3: // ACTION_CANCEL
                calls |= 8;
                calls |= 4;
                return calls;
            case 1: // ACTION_UP
                calls |= 8;
                calls |= 4;
                if (mLongPressCount == 0 || popupShown) {
                    if (popupShown) {
                        calls |= 32;
                        if (hasPopup) {
                            calls |= 64;
                        }
                    } else {
                        calls |= 128;
                    }
                }
                return calls;
            default:
                return calls;
        }
    }

    /** From {@code ExtraKeysView.onAnyExtraKeyButtonClick()}. 1 is created, 2 active, 4 locked. */
    public static int tapSpecialButton(int state) {
        boolean isActive = (state & 2) != 0;
        boolean isLocked = (state & 4) != 0;
        isActive = !isActive;
        if (!isActive)
            isLocked = false;
        return (state & 1) | (isActive ? 2 : 0) | (isLocked ? 4 : 0);
    }

    /** From {@code SpecialButtonsLongHoldRunnable.run()}. */
    public static int holdSpecialButton(int state) {
        boolean isActive = (state & 2) != 0;
        boolean isLocked;
        isLocked = !isActive;
        isActive = !isActive;
        return (state & 1) | (isActive ? 2 : 0) | (isLocked ? 4 : 0);
    }

    /** From {@code ExtraKeysView.readSpecialButton()}: the new state, plus 8 if it is pressed. */
    public static int readSpecialButton(int state, boolean autoSetInActive) {
        boolean isCreated = (state & 1) != 0;
        boolean isActive = (state & 2) != 0;
        boolean isLocked = (state & 4) != 0;
        if (!isCreated || !isActive)
            return state & 7;
        if (autoSetInActive && !isLocked)
            isActive = false;
        return 1 | (isActive ? 2 : 0) | (isLocked ? 4 : 0) | 8;
    }

    /**
     * From {@code TerminalExtraKeys.onExtraKeyButtonClick()}: the keys that a macro presses, each
     * after a digit with its modifiers: 1 is ctrl, 2 alt, 4 shift and 8 fn, in hexadecimal.
     */
    public static String[] macroKeys(String macro) {
        List<String> pressed = new ArrayList<>();
        String[] keys = macro.split(" ");
        boolean ctrlDown = false;
        boolean altDown = false;
        boolean shiftDown = false;
        boolean fnDown = false;
        for (String key : keys) {
            if ("CTRL".equals(key)) {
                ctrlDown = true;
            } else if ("ALT".equals(key)) {
                altDown = true;
            } else if ("SHIFT".equals(key)) {
                shiftDown = true;
            } else if ("FN".equals(key)) {
                fnDown = true;
            } else {
                int modifiers = (ctrlDown ? 1 : 0) | (altDown ? 2 : 0) | (shiftDown ? 4 : 0) | (fnDown ? 8 : 0);
                pressed.add(Integer.toHexString(modifiers) + key);
                ctrlDown = false; altDown = false; shiftDown = false; fnDown = false;
            }
        }
        return pressed.toArray(new String[0]);
    }

    /** From {@code TerminalExtraKeys.onTerminalExtraKeyButtonClick()}. */
    public static int extraKeyMetaState(boolean ctrlDown, boolean altDown, boolean shiftDown, boolean fnDown) {
        int metaState = 0;
        if (ctrlDown) metaState |= 0x1000 | 0x2000;
        if (altDown) metaState |= 0x02 | 0x10;
        if (shiftDown) metaState |= 0x1 | 0x40;
        if (fnDown) metaState |= 0x8;
        return metaState;
    }

    /** From {@code TermuxActivity.setTerminalToolbarHeight()}. */
    public static int toolbarHeight(float defaultHeight, int rows, float scaleFactor) {
        return Math.round(defaultHeight * rows * scaleFactor);
    }

    /** From {@code TermuxSessionsListViewController.getView()}. */
    public static String sessionLabel(int position, String name, String sessionTitle) {
        String numberPart = "[" + (position + 1) + "] ";
        String sessionNamePart = (name.isEmpty() ? "" : name);
        String sessionTitlePart = (sessionTitle.isEmpty() ? "" : ((sessionNamePart.isEmpty() ? "" : "\n") + sessionTitle));
        return numberPart + sessionNamePart + sessionTitlePart;
    }

    /** From {@code TermuxSessionsListViewController.getView()}: where the bold text ends. */
    public static int sessionLabelBoldLength(int position, String name) {
        String numberPart = "[" + (position + 1) + "] ";
        return numberPart.length() + name.length();
    }

    /** From {@code TermuxSessionsListViewController.getView()}: 1 is struck through, 2 is red. */
    public static int sessionLabelStyle(boolean sessionRunning, int exitStatus) {
        int style = 0;
        if (!sessionRunning) style |= 1;
        if (!(sessionRunning || exitStatus == 0)) style |= 2;
        return style;
    }

    /** From {@code TermuxTerminalSessionActivityClient.toToastTitle()}. */
    public static String sessionToast(int indexOfSession, boolean hasName, String name, String title) {
        StringBuilder toastTitle = new StringBuilder("[" + (indexOfSession + 1) + "]");
        if (hasName && !name.isEmpty()) {
            toastTitle.append(" ").append(name);
        }
        if (!title.isEmpty()) {
            toastTitle.append(!hasName ? " " : "\n");
            toastTitle.append(title);
        }
        return toastTitle.toString();
    }

    /** From {@code TermuxTerminalSessionActivityClient.switchToSession()}. */
    public static int nextSession(int index, int size, boolean forward) {
        if (forward) {
            if (++index >= size) index = 0;
        } else {
            if (--index < 0) index = size - 1;
        }
        return index;
    }

    /** From {@code removeFinishedSession()}: -1 closes the activity. */
    public static int sessionAfterRemoval(int index, int size) {
        if (size == 0) {
            return -1;
        } else {
            if (index >= size) {
                index = size - 1;
            }
            return index;
        }
    }

    /** From {@code TermuxTerminalSessionActivityClient.onSessionFinished()}. */
    public static boolean closesWhenFinished(boolean isTelevision, int sessions, int exitStatus, boolean hasPendingResult) {
        if (isTelevision) {
            if (sessions > 1 || hasPendingResult) {
                return true;
            }
        } else {
            if (exitStatus == 0 || exitStatus == 130 || hasPendingResult) {
                return true;
            }
        }
        return false;
    }

    /**
     * From {@code TermuxTerminalViewClient.onKeyDown()}, for ctrl+alt and a key: 1 next session, 2
     * previous session, 3 open the drawer, 4 close it, 5 keyboard, 6 menu, 7 rename, 8 new session,
     * 9 links, 10 paste, 11 larger text, 12 smaller text, from 100 the session with that index.
     */
    public static int keyboardShortcut(int keyCode, int unicodeChar, int unicodeCharWithShift) {
        if (keyCode == 20 || unicodeChar == 'n') {
            return 1;
        } else if (keyCode == 19 || unicodeChar == 'p') {
            return 2;
        } else if (keyCode == 22) {
            return 3;
        } else if (keyCode == 21) {
            return 4;
        } else if (unicodeChar == 'k') {
            return 5;
        } else if (unicodeChar == 'm') {
            return 6;
        } else if (unicodeChar == 'r') {
            return 7;
        } else if (unicodeChar == 'c') {
            return 8;
        } else if (unicodeChar == 'u') {
            return 9;
        } else if (unicodeChar == 'v') {
            return 10;
        } else if (unicodeChar == '+' || unicodeCharWithShift == '+') {
            return 11;
        } else if (unicodeChar == '-') {
            return 12;
        } else if (unicodeChar >= '1' && unicodeChar <= '9') {
            int index = unicodeChar - '1';
            return 100 + index;
        }
        return 0;
    }

    /** From {@code TermuxTerminalViewClient.handleVirtualKeys()}: 1 is ctrl and 2 is fn. */
    public static int volumeKey(boolean disabled, boolean fromKeyboard, int keyCode) {
        if (disabled) {
            return 0;
        } else if (fromKeyboard) {
            return 0;
        } else if (keyCode == 25) {
            return 1;
        } else if (keyCode == 24) {
            return 2;
        }
        return 0;
    }

    /**
     * From {@code TermuxTerminalViewClient.onCodePoint()}, for a character while fn is down. The
     * lowest 24 bits are a key code after 1, a character after 2 and one with alt after 3. Without
     * them, 4 shows the volume and 5 toggles the toolbar.
     */
    public static int fnKey(int codePoint) {
        int resultingKeyCode = -1;
        int resultingCodePoint = -1;
        boolean altDown = false;
        int lowerCase = Character.toLowerCase(codePoint);
        switch (lowerCase) {
            case 'w':
                resultingKeyCode = 19;
                break;
            case 'a':
                resultingKeyCode = 21;
                break;
            case 's':
                resultingKeyCode = 20;
                break;
            case 'd':
                resultingKeyCode = 22;
                break;
            case 'p':
                resultingKeyCode = 92;
                break;
            case 'n':
                resultingKeyCode = 93;
                break;
            case 't':
                resultingKeyCode = 61;
                break;
            case 'i':
                resultingKeyCode = 124;
                break;
            case 'h':
                resultingCodePoint = '~';
                break;
            case 'u':
                resultingCodePoint = '_';
                break;
            case 'l':
                resultingCodePoint = '|';
                break;
            case '1':
            case '2':
            case '3':
            case '4':
            case '5':
            case '6':
            case '7':
            case '8':
            case '9':
                resultingKeyCode = (codePoint - '1') + 131;
                break;
            case '0':
                resultingKeyCode = 140;
                break;
            case 'e':
                resultingCodePoint = 27;
                break;
            case '.':
                resultingCodePoint = 28;
                break;
            case 'b':
            case 'f':
            case 'x':
                resultingCodePoint = lowerCase;
                altDown = true;
                break;
            case 'v':
                return 4 << 24;
            case 'q':
            case 'k':
                return 5 << 24;
        }
        if (resultingKeyCode != -1) {
            return (1 << 24) | resultingKeyCode;
        } else if (resultingCodePoint != -1) {
            return ((altDown ? 3 : 2) << 24) | resultingCodePoint;
        }
        return 0;
    }

    /** From {@code TermuxTerminalViewClient.onScale()}: 1 is larger, -1 smaller and 0 no change. */
    public static int fontSizeStep(float scale) {
        if (scale < 0.9f || scale > 1.1f) {
            boolean increase = scale > 1.f;
            return increase ? 1 : -1;
        }
        return 0;
    }

    /**
     * From {@code TermuxTerminalViewClient.onToggleSoftKeyboardRequest()}: 1 disables the keyboard,
     * 2 enables and shows it, 3 enables it and shows it later, 4 keeps it disabled, 5 shows or hides it.
     */
    public static int softKeyboardToggle(boolean toggleDisables, boolean isDisabled, boolean isEnabledInSettings, boolean showWithDelay) {
        if (toggleDisables) {
            if (!isDisabled) {
                return 1;
            } else {
                if (showWithDelay) {
                    return 3;
                } else
                    return 2;
            }
        }
        else {
            if (!isEnabledInSettings) {
                return 4;
            } else {
                return 5;
            }
        }
    }

}
