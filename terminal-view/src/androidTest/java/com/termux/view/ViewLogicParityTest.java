package com.termux.view;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import com.termux.terminal.TerminalBuffer;
import com.termux.terminal.TerminalEmulator;
import com.termux.terminal.TerminalRow;
import com.termux.terminal.TerminalViewLogic;

import org.junit.Test;

import java.text.Bidi;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;

/** Compares text selection and scrolling in Rust with the Java code that it replaced. */
public class ViewLogicParityTest {

    private static final String[] WORDS = {
        "ls -la", "main.rs", "123", "(a+b)", "3.14%", "سلام", "سَلَامٌ", "العربية", "لا", "١٢٣", "؟",
        "שלום", "עִבְרִית", "فارسی", "界面", "한글", "😀", "👨‍👩‍👧", "é", "e\u0301", "a\u0300\u0301\u0302",
        "\u200f", "\u200e", "\u202b", "\u202e", "\u202c", "\u2067", "\u2069", "\u061c", "\u2028", "\u2029",
        "\u0301", "\u00a0", "\u0627\u0654", "[سلام]", "C:\\", "\t", "  ", "𐤀𐤁", "𞤀𞤁", "~/ملف.txt", "\u0085"
    };

    private final Random mRandom = new Random(20261226);
    private final List<String> mDifferences = new ArrayList<>();
    private int mCount;

    private String randomLines(int lines) {
        StringBuilder text = new StringBuilder();
        for (int line = 0; line < lines; line++) {
            for (int word = mRandom.nextInt(7); word > 0; word--) {
                text.append(WORDS[mRandom.nextInt(WORDS.length)]);
                if (mRandom.nextBoolean()) text.append(' ');
            }
            if (mRandom.nextInt(6) == 0) text.append("\033[").append(1 + mRandom.nextInt(12)).append("G\033[K");
            if (line < lines - 1) text.append("\r\n");
        }
        return text.toString();
    }

    /**
     * {@code Bidi.requiresBidi()} misses scripts outside of the basic plane and isolates, so the
     * Java code showed a row with nothing else from left to right.
     */
    private static boolean isMissedByJava(TerminalEmulator emulator, int row) {
        TerminalBuffer screen = emulator.getScreen();
        if (row < -screen.getActiveTranscriptRows() || row >= emulator.mRows) return false;
        TerminalRow line = screen.allocateFullLineIfNecessary(screen.externalToInternalRow(row));
        String text = new String(line.mText, 0, line.getSpaceUsed());
        return !Bidi.requiresBidi(line.mText, 0, line.getSpaceUsed())
            && (text.contains("\u2067") || text.contains("𐤀") || text.contains("𐤁") || text.contains("𞤀") || text.contains("𞤁"));
    }

    private void compare(String call, Object expected, Object actual) {
        mCount++;
        if (!expected.equals(actual)) mDifferences.add(call + " expected " + expected + " got " + actual);
    }

    private void finish() {
        assertTrue(mCount > 1000);
        assertTrue(mDifferences.size() + " of " + mCount + " differ:\n"
            + String.join("\n", mDifferences.subList(0, Math.min(12, mDifferences.size()))), mDifferences.isEmpty());
        android.util.Log.i("ParityTest", "ParityTest: " + mCount + " equal");
    }

    private OriginalViewLogic newView(int columns, int rows, String text) {
        OriginalViewLogic view = new OriginalViewLogic();
        view.mEmulator = new TerminalEmulator(new ArabicLayoutTest.Output(), columns, rows, 10, 20, 100, null);
        ArabicLayoutTest.append(view.mEmulator, text);
        view.mFontWidth = 5 + mRandom.nextFloat() * 30;
        view.mFontLineSpacing = 8 + mRandom.nextInt(60);
        view.mFontLineSpacingAndAscent = mRandom.nextInt(12);
        view.mBidiEnabled = mRandom.nextInt(5) != 0;
        return view;
    }

    @Test
    public void cellsAndSelectionEdges() {
        for (int round = 0; round < 150; round++) {
            int columns = 4 + mRandom.nextInt(40), rows = 3 + mRandom.nextInt(5);
            String text = randomLines(1 + mRandom.nextInt(14));
            OriginalViewLogic view = newView(columns, rows, text);
            TerminalEmulator emulator = view.mEmulator;
            int history = emulator.getScreen().getActiveTranscriptRows();
            view.setTopRow(-mRandom.nextInt(history + 1));
            String name = " of " + escape(text) + " columns=" + columns + " bidi=" + view.mBidiEnabled;
            for (int row = -history - 1; row <= rows; row++) {
                if (view.mBidiEnabled && isMissedByJava(emulator, row)) continue;
                for (int column = -1; column <= columns + 1; column++) {
                    String cell = "(" + column + ", " + row + ")" + name;
                    compare("rtl" + cell, view.isRtlAt(column, row),
                        view.mBidiEnabled && TerminalViewLogic.isRtlAt(emulator, column, row));
                    for (boolean end : new boolean[]{false, true}) {
                        compare("edge " + end + cell, view.getSelectionPointX(column, row, end),
                            TerminalViewLogic.selectionX(emulator, view.mBidiEnabled, column, row, end, view.mFontWidth));
                        float x = (column + mRandom.nextFloat()) * view.mFontWidth;
                        int previous = mRandom.nextInt(columns);
                        compare("column " + end + cell, view.getSelectionColumn(x, row, end, previous),
                            TerminalViewLogic.selectionColumn(emulator, view.mBidiEnabled, x, row, end, previous, view.mFontWidth));
                    }
                }
            }
            for (int i = 0; i < 60; i++) {
                float x = (mRandom.nextFloat() * 1.2f - 0.1f) * columns * view.mFontWidth;
                float y = (mRandom.nextFloat() * 1.2f - 0.1f) * rows * view.mFontLineSpacing;
                int[] expected = view.getColumnAndRow(x, y);
                if (view.mBidiEnabled && isMissedByJava(emulator, expected[1] + view.mTopRow)) continue;
                compare("touch " + x + "," + y + name, Arrays.toString(expected),
                    Arrays.toString(TerminalViewLogic.cellAt(emulator, view.mBidiEnabled, view.mTopRow, x, y,
                        view.mFontWidth, view.mFontLineSpacing, view.mFontLineSpacingAndAscent)));
                int row = expected[1] + view.mTopRow;
                view.setInitialTextSelectionPosition(expected[0], row);
                compare("word " + expected[0] + "," + row + name, Arrays.toString(new int[]{view.mSelX1, view.mSelX2}),
                    Arrays.toString(TerminalViewLogic.wordAt(emulator, expected[0], row)));
            }
            emulator.close();
        }
        finish();
    }

    @Test
    public void draggingTheEndsOfASelection() {
        for (int round = 0; round < 250; round++) {
            int columns = 4 + mRandom.nextInt(40), rows = 3 + mRandom.nextInt(5);
            String text = randomLines(1 + mRandom.nextInt(20));
            if (mRandom.nextInt(5) == 0) text += "\033[?1049h" + randomLines(2);
            OriginalViewLogic view = newView(columns, rows, text);
            TerminalEmulator emulator = view.mEmulator;
            view.setTopRow(-mRandom.nextInt(emulator.getScreen().getActiveTranscriptRows() + 1));
            view.setInitialTextSelectionPosition(mRandom.nextInt(columns), view.mTopRow + mRandom.nextInt(rows));
            for (int move = 0; move < 40; move++) {
                int x = (int) ((mRandom.nextFloat() * 1.2f - 0.1f) * columns * view.mFontWidth);
                int y = (int) ((mRandom.nextFloat() * 1.4f - 0.2f) * rows * view.mFontLineSpacing);
                boolean end = mRandom.nextBoolean();
                if (view.mBidiEnabled && isMissedByJava(emulator, view.getCursorY(y))) continue;
                int[] selection = {view.mSelX1, view.mSelY1, view.mSelX2, view.mSelY2, view.mTopRow};
                String call = "drag " + end + " to " + x + "," + y + " from " + Arrays.toString(selection) + " in " + escape(text);
                TerminalViewLogic.dragSelection(emulator, view.mBidiEnabled, end, x, y,
                    view.mFontWidth, view.mFontLineSpacing, view.mFontLineSpacingAndAscent, selection);
                view.updatePosition(!end, x, y);
                compare(call, Arrays.toString(new int[]{view.mSelX1, view.mSelY1, view.mSelX2, view.mSelY2, view.mTopRow}),
                    Arrays.toString(selection));
            }
            emulator.close();
        }
        finish();
    }

    @Test
    public void scrollingAndNewOutput() {
        for (int round = 0; round < 60; round++) {
            OriginalViewLogic original = newView(20, 5, "");
            TerminalEmulator emulator = new TerminalEmulator(new ArabicLayoutTest.Output(), 20, 5, 10, 20, 100, null);
            int topRow = 0;
            for (int step = 0; step < 80; step++) {
                StringBuilder output = new StringBuilder();
                for (int lines = mRandom.nextInt(mRandom.nextInt(4) == 0 ? 80 : 4); lines > 0; lines--) output.append("line\r\n");
                if (mRandom.nextInt(15) == 0) output.append(mRandom.nextBoolean() ? "\033[?1049h" : "\033[?1049l");
                if (mRandom.nextInt(15) == 0) output.append(mRandom.nextBoolean() ? "\033[?1000h" : "\033[?1000l");
                if (mRandom.nextInt(20) == 0) output.append("\033[3J");
                ArabicLayoutTest.append(original.mEmulator, output.toString());
                ArabicLayoutTest.append(emulator, output.toString());
                if (mRandom.nextInt(10) == 0) {
                    original.mEmulator.toggleAutoScrollDisabled();
                    emulator.toggleAutoScrollDisabled();
                }
                original.mSelecting = mRandom.nextInt(3) == 0;
                original.mCalls = "";
                boolean skip = mRandom.nextInt(5) == 0;
                original.onScreenUpdated(skip);
                int[] moved = new int[1];
                long update = TerminalViewLogic.screenUpdated(emulator, topRow, original.mSelecting, skip, moved);
                topRow = (int) (update >> TerminalViewLogic.UPDATE_ROW_SHIFT);
                String calls = ((update & TerminalViewLogic.UPDATE_STOP_SELECTION) != 0 ? "stop " : "")
                    + ((update & TerminalViewLogic.UPDATE_MOVE_SELECTION) != 0 ? "move" + moved[0] + " " : "")
                    + ((update & TerminalViewLogic.UPDATE_SHOW_SCROLL_BAR) != 0 ? "bar " : "");
                compare("update " + step, original.mTopRow + " " + original.mCalls, topRow + " " + calls);
                assertEquals(0, emulator.getScrollCounter());

                int rowsDown = mRandom.nextInt(3) == 0 ? mRandom.nextInt(200) - 100 : mRandom.nextInt(9) - 6;
                String expected = original.doScroll(rowsDown);
                int result = TerminalViewLogic.scroll(emulator, topRow, rowsDown);
                if (result <= 0) topRow = result;
                compare("scroll " + rowsDown, expected, result == TerminalViewLogic.SCROLL_WITH_WHEEL ? "wheel"
                    : result == TerminalViewLogic.SCROLL_WITH_KEYS ? "keys" : "row " + result);
                emulator.setTopRow(topRow);
                int cached = mRandom.nextInt(4) == 0 ? -mRandom.nextInt(200) : topRow;
                emulator.setTopRow(cached);
                int history = emulator.getScreen().getActiveTranscriptRows();
                compare("restore " + cached, cached >= -history ? cached : 0, TerminalViewLogic.restoredTopRow(emulator));
            }
            original.mEmulator.close();
            emulator.close();
        }
        finish();
    }

    private static String escape(String text) {
        StringBuilder escaped = new StringBuilder("\"");
        for (char c : text.toCharArray()) {
            if (c >= ' ' && c < 127) escaped.append(c);
            else escaped.append(String.format("\\u%04x", (int) c));
        }
        return escaped.append('"').toString();
    }
}
