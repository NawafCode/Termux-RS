package reference;

/** Decisions of {@code TerminalView} before the port to Rust. Do not change them. */
public final class ViewLogicReference {

    /** Set in the result of {@link #softKey} if the control key is held. */
    private static final int CONTROL = 1 << 24;

    /** From {@code sendTextToTerminal()}: a character of the soft keyboard as a key. */
    public static int softKey(int codePoint) {
        boolean ctrlHeld = false;
        if (codePoint <= 31 && codePoint != 27) {
            if (codePoint == '\n') {
                codePoint = '\r';
            }
            ctrlHeld = true;
            switch (codePoint) {
                case 31:
                    codePoint = '_';
                    break;
                case 30:
                    codePoint = '^';
                    break;
                case 29:
                    codePoint = ']';
                    break;
                case 28:
                    codePoint = '\\';
                    break;
                default:
                    codePoint += 96;
                    break;
            }
        }
        return ctrlHeld ? codePoint | CONTROL : codePoint;
    }

    /** From {@code inputCodePoint()}: what a key sends. Nothing is sent for a negative result. */
    public static int terminalCodePoint(int eventSource, int codePoint, boolean controlDown) {
        if (controlDown) {
            if (codePoint >= 'a' && codePoint <= 'z') {
                codePoint = codePoint - 'a' + 1;
            } else if (codePoint >= 'A' && codePoint <= 'Z') {
                codePoint = codePoint - 'A' + 1;
            } else if (codePoint == ' ' || codePoint == '2') {
                codePoint = 0;
            } else if (codePoint == '[' || codePoint == '3') {
                codePoint = 27;
            } else if (codePoint == '\\' || codePoint == '4') {
                codePoint = 28;
            } else if (codePoint == ']' || codePoint == '5') {
                codePoint = 29;
            } else if (codePoint == '^' || codePoint == '6') {
                codePoint = 30;
            } else if (codePoint == '_' || codePoint == '7' || codePoint == '/') {
                codePoint = 31;
            } else if (codePoint == '8') {
                codePoint = 127;
            }
        }
        if (codePoint > -1) {
            if (eventSource > 0) {
                switch (codePoint) {
                    case 0x02DC:
                        codePoint = 0x007E;
                        break;
                    case 0x02CB:
                        codePoint = 0x0060;
                        break;
                    case 0x02C6:
                        codePoint = 0x005E;
                        break;
                }
            }
        }
        return codePoint;
    }

    /** From {@code onKeyDown()}: the modifiers for {@code KeyHandler}. */
    public static int keyModifiers(int metaState, boolean controlDown, boolean leftAltDown, boolean shiftDown) {
        int keyMod = 0;
        if (controlDown) keyMod |= 0x40000000;
        if ((metaState & 0x02) != 0 || leftAltDown) keyMod |= 0x80000000;
        if (shiftDown) keyMod |= 0x20000000;
        if ((metaState & 0x200000) != 0) keyMod |= 0x10000000;
        return keyMod;
    }

    /** From {@code onKeyDown()}: the meta state that chooses the character of a key. */
    public static int characterMetaState(int metaState, boolean shiftDown, boolean fnDown) {
        boolean rightAltDownFromEvent = (metaState & 0x20) != 0;
        int bitsToClear = 0x7000;
        if (rightAltDownFromEvent) {
            // Let right Alt/Alt Gr be used to compose characters.
        } else {
            bitsToClear |= 0x02 | 0x10;
        }
        int effectiveMetaState = metaState & ~bitsToClear;
        if (shiftDown) effectiveMetaState |= 0x01 | 0x40;
        if (fnDown) effectiveMetaState |= 0x08;
        return effectiveMetaState;
    }

    /** From {@code updateSize()}. */
    public static int gridColumns(int viewWidth, float fontWidth) {
        return Math.max(4, (int) (viewWidth / fontWidth));
    }

    /** From {@code updateSize()}. */
    public static int gridRows(int viewHeight, int lineSpacing, int lineSpacingAndAscent) {
        return Math.max(4, (viewHeight - lineSpacingAndAscent) / lineSpacing);
    }

    /** From {@code updateSize()}: where a session was scrolled to, if it still has those rows. */
    public static int restoredTopRow(int cachedTopRow, int rowsInHistory) {
        int topRow = 0;
        if (cachedTopRow >= -rowsInHistory) {
            topRow = cachedTopRow;
        }
        return topRow;
    }

    /** From {@code doScroll()}. */
    public static int scrolledTopRow(int topRow, int rowsDown, int rowsInHistory) {
        return Math.min(0, Math.max(-rowsInHistory, topRow + rowsDown));
    }

    /**
     * From {@code onScreenUpdated()}: the new top row times 8, plus a number for each call: 1 stops
     * the selection, 2 moves it with the text and 4 shows the scroll bar.
     */
    public static long screenUpdate(int topRow, int rowsInHistory, int scrollCounter,
                                    boolean selecting, boolean autoScrollDisabled, boolean skipScrolling) {
        int calls = 0;
        if (topRow < -rowsInHistory) topRow = -rowsInHistory;
        if (selecting || autoScrollDisabled) {
            int rowShift = scrollCounter;
            if (-topRow + rowShift > rowsInHistory) {
                if (selecting)
                    calls |= 1;
                if (autoScrollDisabled) {
                    topRow = -rowsInHistory;
                    skipScrolling = true;
                }
            } else {
                skipScrolling = true;
                topRow = topRow - rowShift;
                calls |= 2;
            }
        }
        if (!skipScrolling && topRow != 0) {
            if (topRow < -3) {
                calls |= 4;
            }
            topRow = 0;
        }
        return topRow * 8L + calls;
    }

}
