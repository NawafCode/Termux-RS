package com.termux.terminal;

/**
 * What a terminal view decides about keys, scrolling and text selection. The view itself keeps
 * the calls to Android. The implementation is in {@code rust/view-logic-rs} and
 * {@code native/crates/termux-render/src/selection.rs}.
 * <p>
 * Rows are external rows: the screen starts at 0 and the history has negative numbers.
 */
public final class TerminalViewLogic {

    /** Set in the result of {@link #softKey(int)} if the control key is held. */
    public static final int SOFT_KEY_CONTROL = 1 << 24;

    /** Results of {@link #scroll} for programs that handle scrolling themselves. */
    public static final int SCROLL_WITH_WHEEL = 1;
    public static final int SCROLL_WITH_KEYS = 2;

    /** Flags in the result of {@link #screenUpdated}, which has the new top row in the other bits. */
    public static final int UPDATE_STOP_SELECTION = 1;
    public static final int UPDATE_MOVE_SELECTION = 2;
    public static final int UPDATE_SHOW_SCROLL_BAR = 4;
    public static final int UPDATE_ROW_SHIFT = 3;

    private TerminalViewLogic() {
    }

    /** The key for a character of a soft keyboard, with {@link #SOFT_KEY_CONTROL} for control characters. */
    public static int softKey(int codePoint) {
        return JNI.viewSoftKey(codePoint);
    }

    /** The code point that a key sends to the terminal, or a negative number for none. */
    public static int terminalCodePoint(int eventSource, int codePoint, boolean controlDown) {
        return JNI.viewTerminalCodePoint(eventSource, codePoint, controlDown);
    }

    /** The modifiers of a key for {@link KeyHandler#getCode}. */
    public static int keyModifiers(int metaState, boolean controlDown, boolean leftAltDown, boolean shiftDown) {
        return JNI.viewKeyModifiers(metaState, controlDown, leftAltDown, shiftDown);
    }

    /** The meta state for {@code KeyEvent.getUnicodeChar()}. */
    public static int characterMetaState(int metaState, boolean shiftDown, boolean fnDown) {
        return JNI.viewCharacterMetaState(metaState, shiftDown, fnDown);
    }

    public static int gridColumns(int viewWidth, float fontWidth) {
        return JNI.viewGridColumns(viewWidth, fontWidth);
    }

    public static int gridRows(int viewHeight, int lineSpacing, int lineSpacingAndAscent) {
        return JNI.viewGridRows(viewHeight, lineSpacing, lineSpacingAndAscent);
    }

    /** The row that the emulator was scrolled to, or 0 if it lost that row. */
    public static int restoredTopRow(TerminalEmulator emulator) {
        return JNI.viewRestoredTopRow(emulator.getNativeHandle());
    }

    /** The new top row, or a positive {@code SCROLL_WITH} value. */
    public static int scroll(TerminalEmulator emulator, int topRow, int rowsDown) {
        return JNI.viewScroll(emulator.getNativeHandle(), topRow, rowsDown);
    }

    /**
     * What to do after new output. Also resets the scroll counter of the emulator.
     *
     * @param movedRows Receives the rows that the text moved up since the last call.
     */
    public static long screenUpdated(TerminalEmulator emulator, int topRow, boolean selecting,
                                     boolean skipScrolling, int[] movedRows) {
        return JNI.viewScreenUpdated(emulator.getNativeHandle(), topRow, selecting, skipScrolling, movedRows);
    }

    /**
     * Finds the column and the row in the view at a point.
     *
     * @param emulator May be null.
     */
    public static int[] cellAt(TerminalEmulator emulator, boolean bidiEnabled, int topRow, float x, float y,
                               float fontWidth, int lineSpacing, int lineSpacingAndAscent) {
        int[] cell = new int[2];
        long handle = emulator == null ? 0 : emulator.getNativeHandle();
        JNI.viewCellAt(handle, bidiEnabled, topRow, x, y, fontWidth, lineSpacing, lineSpacingAndAscent, cell);
        if (handle == 0 && emulator != null) {
            cell[0] = Math.max(0, Math.min(emulator.mColumns - 1, cell[0]));
        }
        return cell;
    }

    /** The edge in pixels of a selection that starts or ends with a character. */
    public static int selectionX(TerminalEmulator emulator, boolean bidiEnabled, int column, int row,
                                 boolean end, float fontWidth) {
        if (emulator == null || emulator.isClosed()) {
            return Math.round((column + (end ? 1 : 0)) * fontWidth);
        }
        return JNI.viewSelectionX(emulator.getNativeHandle(), bidiEnabled, column, row, end, fontWidth);
    }

    /** The column whose edge is the closest one to {@code x}. */
    public static int selectionColumn(TerminalEmulator emulator, boolean bidiEnabled, float x, int row,
                                      boolean end, int previous, float fontWidth) {
        if (emulator == null || emulator.isClosed()) return Math.round(x / fontWidth) - (end ? 1 : 0);
        return JNI.viewSelectionColumn(emulator.getNativeHandle(), bidiEnabled, x, row, end, previous, fontWidth);
    }

    public static boolean isRtlAt(TerminalEmulator emulator, int column, int row) {
        return emulator != null && !emulator.isClosed()
            && JNI.viewIsRtlAt(emulator.getNativeHandle(), column, row);
    }

    /** The first and last column of the word at a cell, or the cell itself for a space. */
    public static int[] wordAt(TerminalEmulator emulator, int column, int row) {
        int[] columns = new int[2];
        JNI.viewWordAt(emulator.getNativeHandle(), column, row, columns);
        return columns;
    }

    /**
     * Moves one end of the selection to a point, and scrolls if that is at the first or last row.
     *
     * @param selection The start column and row, the end column and row, and the top row.
     */
    public static void dragSelection(TerminalEmulator emulator, boolean bidiEnabled, boolean end, int x, int y,
                                     float fontWidth, int lineSpacing, int lineSpacingAndAscent, int[] selection) {
        JNI.viewDragSelection(emulator.getNativeHandle(), bidiEnabled, end, x, y,
            fontWidth, lineSpacing, lineSpacingAndAscent, selection);
    }
}
