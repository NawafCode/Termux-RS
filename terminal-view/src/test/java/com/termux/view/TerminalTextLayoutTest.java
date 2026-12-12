package com.termux.view;

import com.termux.terminal.TerminalRow;
import com.termux.terminal.TextStyle;

import org.junit.Test;

import static org.junit.Assert.*;

public class TerminalTextLayoutTest {
    private static TerminalRow row(String text, int columns) {
        return TerminalRow.detached(text.toCharArray(), new long[columns]);
    }

    private static TerminalRow row(String text, int columns, long[] styles) {
        return TerminalRow.detached(text.toCharArray(), styles);
    }

    @Test
    public void arabicCellsReverseButMarksAndStoredTextStayLogical() {
        TerminalRow row = row("سَلَام", 8);
        String original = new String(row.mText, 0, row.getSpaceUsed());
        TerminalTextLayout layout = TerminalTextLayout.forRow(row, 8);
        assertNotNull(layout);
        for (int i = 0; i < 4; i++) {
            assertEquals(3 - i, layout.logicalColumn(i));
            assertEquals(3 - i, layout.visualColumn(i));
            assertEquals(4 - i, layout.selectionEdge(i, false));
            assertEquals(3 - i, layout.selectionEdge(i, true));
            assertEquals(i, layout.selectionColumn(4 - i, false, i));
            assertEquals(i, layout.selectionColumn(3 - i, true, i));
        }
        assertEquals(4, layout.visualColumn(4));
        assertEquals(original, new String(row.mText, 0, row.getSpaceUsed()));
        assertEquals("سَ", new String(row.mText, layout.runs[0].cells[0].start,
            layout.runs[0].cells[0].end - layout.runs[0].cells[0].start));
    }

    @Test
    public void mixedDirectionsKeepPromptDigitsAndUrlReadable() {
        TerminalRow row = row("$ سلام 123 https://a.b", 30);
        TerminalTextLayout layout = TerminalTextLayout.forRow(row, 30);
        StringBuilder visual = new StringBuilder();
        for (int i = 0; i < 30; i++) visual.append(row.mText[row.findStartOfColumn(layout.logicalColumn(i))]);
        assertEquals("$ 123 مالس https://a.b", visual.toString().trim());
        for (int i = 0; i < 30; i++) assertEquals(i, layout.logicalColumn(layout.visualColumn(i)));
    }

    @Test
    public void wideAndSupplementaryCharactersRemainWhole() {
        TerminalRow row = row("😀 سَلام 界", 15);
        TerminalTextLayout layout = TerminalTextLayout.forRow(row, 15);
        assertEquals(0, layout.logicalColumn(0));
        assertEquals(1, layout.logicalColumn(1));
        assertEquals(6, layout.logicalColumn(3));
        assertEquals(3, layout.logicalColumn(6));
        assertEquals(2, layout.selectionEdge(1, true));
        assertEquals(10, layout.selectionEdge(8, true));
    }

    @Test
    public void ltrRowsKeepFastPathAndBitmapCoordinatesStayFixed() {
        assertNull(TerminalTextLayout.forRow(row("ascii 界 😀", 20), 20));
        long[] styles = new long[12];
        styles[4] = TextStyle.encodeTerminalBitmap(0, 0, 0);
        TerminalRow row = row("سلام سلام", 12, styles);
        TerminalTextLayout layout = TerminalTextLayout.forRow(row, 12);
        assertEquals(4, layout.logicalColumn(4));
        assertEquals(3, layout.logicalColumn(0));
        assertEquals(0, layout.logicalColumn(3));
        assertEquals(8, layout.logicalColumn(5));
        assertEquals(5, layout.logicalColumn(8));
    }

    @Test
    public void handlesWideCharAtTrailingEdgeAndShortRowsSafely() {
        // Wide character whose width would extend past the requested column count.
        TerminalRow wideAtEdge = row("سلا界", 4);
        TerminalTextLayout edgeLayout = TerminalTextLayout.forRow(wideAtEdge, 4);
        assertNotNull(edgeLayout);
        for (int col = 0; col < 4; col++) {
            int logical = edgeLayout.logicalColumn(col);
            assertTrue(logical >= 0 && logical < 4);
        }

        // Row shorter than the requested column count (e.g. mid-resize mismatch).
        TerminalRow shortRow = row("سلام", 4);
        TerminalTextLayout paddedLayout = TerminalTextLayout.forRow(shortRow, 8);
        assertNotNull(paddedLayout);
        for (int col = 0; col < 8; col++) {
            assertTrue(paddedLayout.visualColumn(col) >= 0 && paddedLayout.visualColumn(col) < 8);
            assertTrue(paddedLayout.logicalColumn(col) >= 0 && paddedLayout.logicalColumn(col) < 8);
        }

        // Out-of-bounds findStartOfColumn calls must never throw.
        assertEquals(0, shortRow.findStartOfColumn(-1));
        assertEquals(shortRow.getSpaceUsed(), shortRow.findStartOfColumn(100));
    }
}
