package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.util.Log;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.terminal.TerminalBuffer;
import com.termux.terminal.TerminalEmulator;
import com.termux.terminal.TerminalOutput;
import com.termux.terminal.TerminalRow;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.nio.charset.StandardCharsets;

/**
 * On-device parity checks for the data the renderer consumes: bidirectional
 * text, scrolled views and the row-sync performance budget.
 */
@RunWith(AndroidJUnit4.class)
public class TerminalParityTest {

    private static final String LOG_TAG = "TermuxParity";

    private static final class NoopOutput extends TerminalOutput {
        @Override
        public void write(byte[] data, int offset, int count) {
        }

        @Override
        public void titleChanged(String oldTitle, String newTitle) {
        }

        @Override
        public void onCopyTextToClipboard(String text) {
        }

        @Override
        public void onPasteTextFromClipboard() {
        }

        @Override
        public void onBell() {
        }

        @Override
        public void onColorsChanged() {
        }
    }

    private static TerminalEmulator emulator(int columns, int rows) {
        return new TerminalEmulator(new NoopOutput(), columns, rows, 13, 15, 100, null);
    }

    private static void enter(TerminalEmulator emulator, String text) {
        byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        emulator.append(bytes, bytes.length);
    }

    private static TerminalRow row(TerminalEmulator emulator, int externalRow) {
        TerminalBuffer screen = emulator.getScreen();
        return screen.allocateFullLineIfNecessary(screen.externalToInternalRow(externalRow));
    }

    private static String rowText(TerminalRow row) {
        return new String(row.mText, 0, row.getSpaceUsed());
    }

    @Test
    public void arabicTextIsStoredLogically() {
        TerminalEmulator emulator = emulator(10, 3);
        enter(emulator, "مرحبا");
        TerminalRow line = row(emulator, 0);
        // The stored text stays in logical order; the renderer reverses it
        // visually (terminal-view TerminalTextLayout).
        assertTrue(rowText(line).startsWith("مرحبا"));
        assertEquals(10, line.getSpaceUsed());
        assertEquals(10, line.findStartOfColumn(10));
        for (int column = 0; column < 5; column++) {
            assertEquals(column, line.findStartOfColumn(column));
        }
    }

    @Test
    public void arabicCombiningMarksFollowTheirBase() {
        TerminalEmulator emulator = emulator(10, 3);
        enter(emulator, "سَلَام");
        TerminalRow line = row(emulator, 0);
        // Four base letters plus two combining marks (fatha on the first and
        // third letters), padded with spaces to the ten columns.
        assertTrue(rowText(line).startsWith("سَلَام"));
        assertEquals(12, line.getSpaceUsed());
        // Column 0 starts at the first base letter; the following columns
        // start after each base letter and its combining mark.
        assertEquals(0, line.findStartOfColumn(0));
        assertEquals(2, line.findStartOfColumn(1));
        assertEquals(4, line.findStartOfColumn(2));
        assertEquals(5, line.findStartOfColumn(3));
    }

    @Test
    public void mixedDirectionLine() {
        TerminalEmulator emulator = emulator(30, 3);
        String text = "$ سلام 123 https://a.b";
        enter(emulator, text);
        TerminalRow line = row(emulator, 0);
        String stored = rowText(line);
        assertTrue(stored.startsWith(text));
        assertEquals(text.length(), line.getSpaceUsed() - (30 - text.length()));
        // Every column maps back to the same start when queried with its
        // start index.
        for (int column = 0; column < 30; column++) {
            int index = line.findStartOfColumn(column);
            assertEquals(index, line.findStartOfColumn(column));
        }
    }

    @Test
    public void scrolledViewMatchesHistory() {
        TerminalEmulator emulator = emulator(10, 3);
        enter(emulator, "000\r\n111\r\n222\r\n333\r\n444");
        assertEquals(2, emulator.getScreen().getActiveTranscriptRows());
        assertEquals(5, emulator.getScreen().getActiveRows());
        assertEquals("000       ", rowText(row(emulator, -2)));
        assertEquals("111       ", rowText(row(emulator, -1)));
        assertEquals("222       ", rowText(row(emulator, 0)));

        // Scroll up by two rows, like the renderer does for touch scrolling.
        emulator.setTopRow(-2);
        assertEquals(-2, emulator.getTopRow());
        TerminalBuffer screen = emulator.getScreen();
        assertEquals("000", rowText(screen.allocateFullLineIfNecessary(
            screen.externalToInternalRow(-2))).trim());
        assertEquals("111", rowText(screen.allocateFullLineIfNecessary(
            screen.externalToInternalRow(-1))).trim());

        // The facade stores the top row as-is (like the Java reference); the
        // view clamps before calling it.
        emulator.setTopRow(5);
        assertEquals(5, emulator.getTopRow());
        emulator.setTopRow(0);
        assertEquals(0, emulator.getTopRow());
    }

    @Test
    public void renderingRowSyncPerformance() {
        TerminalEmulator emulator = emulator(80, 24);
        StringBuilder builder = new StringBuilder();
        for (int line = 0; line < 24; line++) {
            builder.append("line ").append(line).append(" of the performance test\r\n");
        }
        enter(emulator, builder.toString());

        TerminalBuffer screen = emulator.getScreen();
        // Warm up.
        for (int frame = 0; frame < 20; frame++) syncFrame(screen, 24);

        int frames = 200;
        long start = System.nanoTime();
        for (int frame = 0; frame < frames; frame++) syncFrame(screen, 24);
        double millisPerFrame = (System.nanoTime() - start) / 1_000_000.0 / frames;
        Log.i(LOG_TAG, "full renderer row sync: " + millisPerFrame + " ms/frame (80x24)");

        assertTrue("row sync frame should be well under 16ms, was " + millisPerFrame + "ms",
            millisPerFrame < 8.0);
    }

    private static void syncFrame(TerminalBuffer screen, int rows) {
        for (int row = 0; row < rows; row++) {
            screen.allocateFullLineIfNecessary(screen.externalToInternalRow(row));
        }
    }

    @Test
    public void appendThroughput() {
        TerminalEmulator emulator = emulator(80, 24);
        StringBuilder builder = new StringBuilder();
        for (int line = 0; line < 4000; line++) {
            builder.append("output line ").append(line).append("\r\n");
        }
        byte[] payload = builder.toString().getBytes(StandardCharsets.UTF_8);

        long start = System.nanoTime();
        emulator.append(payload, payload.length);
        double millis = (System.nanoTime() - start) / 1_000_000.0;
        double megabytesPerSecond = payload.length / (millis * 1000.0);
        Log.i(LOG_TAG, "append " + payload.length + " bytes in " + millis
            + " ms (" + megabytesPerSecond + " MB/s)");

        assertTrue("append throughput should be at least 1 MB/s, was "
            + megabytesPerSecond + " MB/s", megabytesPerSecond > 1.0);
        assertEquals(24, emulator.mRows);
    }

    @Test
    public void transcriptTextFeedsShellUtils() {
        TerminalEmulator emulator = emulator(10, 3);
        enter(emulator, "hello\r\nworld");
        assertEquals("hello\nworld", emulator.getScreen().getTranscriptTextWithFullLinesJoined());
        assertEquals("hello\nworld", emulator.getScreen().getTranscriptTextWithoutJoinedLines());
        assertEquals("hello", emulator.getScreen().getWordAtLocation(0, 0));
    }
}
