package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.graphics.Bitmap;
import android.graphics.Rect;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.terminal.TerminalBuffer;
import com.termux.terminal.TerminalEmulator;
import com.termux.terminal.TerminalOutput;
import com.termux.terminal.TerminalRow;
import com.termux.terminal.TextStyle;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * In-process tests for the Java facade over the Rust terminal emulator.
 * These run on a device/emulator with the native library loaded.
 */
@RunWith(AndroidJUnit4.class)
public class TerminalFacadeTest {

    private static final int CELL_WIDTH = 13;
    private static final int CELL_HEIGHT = 15;

    static final class RecordingOutput extends TerminalOutput {
        final ByteArrayOutputStream output = new ByteArrayOutputStream();
        final List<String> clipboard = new ArrayList<>();
        String title;
        int bells;
        int colorsChanged;

        @Override
        public void write(byte[] data, int offset, int count) {
            output.write(data, offset, count);
        }

        @Override
        public void titleChanged(String oldTitle, String newTitle) {
            title = newTitle;
        }

        @Override
        public void onCopyTextToClipboard(String text) {
            clipboard.add(text);
        }

        @Override
        public void onPasteTextFromClipboard() {
        }

        @Override
        public void onBell() {
            bells++;
        }

        @Override
        public void onColorsChanged() {
            colorsChanged++;
        }

        String outputString() {
            return new String(output.toByteArray(), StandardCharsets.UTF_8);
        }
    }

    private static TerminalEmulator newEmulator(RecordingOutput output, int columns, int rows) {
        return new TerminalEmulator(output, columns, rows, CELL_WIDTH, CELL_HEIGHT, 100, null);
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
    public void basicTextAndCursor() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        enter(emulator, "hello");

        assertEquals(0, emulator.getCursorRow());
        assertEquals(5, emulator.getCursorCol());
        assertEquals("hello", emulator.getScreen().getTranscriptText());
        assertEquals("hello     ", rowText(row(emulator, 0)));
        assertEquals("", output.outputString());
    }

    @Test
    public void stylesAreExported() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        enter(emulator, "\u001b[31;44mAB");

        TerminalRow line = row(emulator, 0);
        assertEquals(1, TextStyle.decodeForeColor(line.getStyle(0)));
        assertEquals(4, TextStyle.decodeBackColor(line.getStyle(0)));
        assertEquals(1, TextStyle.decodeForeColor(line.getStyle(1)));
        assertEquals("AB        ", rowText(line));
    }

    @Test
    public void responseOutputIsDrained() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);

        // Device Status Report.
        enter(emulator, "\u001b[5n");
        assertEquals("\u001b[0n", output.outputString());

        // Cursor Position Report.
        output.output.reset();
        enter(emulator, "\u001b[2;3H\u001b[6n");
        assertEquals("\u001b[2;3R", output.outputString());
    }

    @Test
    public void titleChangesAreReported() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        assertNull(emulator.getTitle());
        enter(emulator, "\u001b]0;Facade Title\u0007");
        assertEquals("Facade Title", emulator.getTitle());
        assertEquals("Facade Title", output.title);
    }

    @Test
    public void wideAndCombiningChars() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 5, 3);
        enter(emulator, "\u679Ca\u0302b");

        TerminalRow line = row(emulator, 0);
        assertEquals("\u679Ca\u0302b ", rowText(line));
        // The wide character occupies two columns.
        assertEquals(0, line.findStartOfColumn(0));
        assertEquals(1, line.findStartOfColumn(2));
        assertEquals(3, line.findStartOfColumn(3));
    }

    @Test
    public void scrollbackAndTranscript() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 3, 3);
        // Explicit newlines (not wrapping) keep the transcript lines separate.
        enter(emulator, "111\r\n222\r\n333\r\n444");
        assertTrue(emulator.getScreen().getActiveTranscriptRows() > 0);
        assertEquals("222", rowText(row(emulator, 0)));
        assertEquals("333", rowText(row(emulator, 1)));
        assertEquals("444", rowText(row(emulator, 2)));
        assertEquals("111", rowText(row(emulator, -1)));
        assertEquals("111\n222\n333\n444", emulator.getScreen().getTranscriptText());
    }

    @Test
    public void resizeReflows() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 3, 3);
        enter(emulator, "111222333444555");
        assertEquals(3, emulator.mColumns);
        assertEquals(3, emulator.mRows);

        emulator.resize(5, 5, CELL_WIDTH, CELL_HEIGHT);
        assertEquals(5, emulator.mColumns);
        assertEquals(5, emulator.mRows);
        assertTrue(emulator.getScreen().getTranscriptText().contains("44555"));
    }

    @Test
    public void sixelImageIsPlaced() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        enter(emulator, "\u001bPq~\u001b\\");

        TerminalRow line = row(emulator, 0);
        long style = line.getStyle(0);
        assertTrue(TextStyle.isTerminalBitmap(style));

        Bitmap bitmap = emulator.getScreen().getSixelBitmap(style);
        assertNotNull(bitmap);
        assertEquals(CELL_WIDTH, bitmap.getWidth());
        assertEquals(CELL_HEIGHT, bitmap.getHeight());

        Rect rect = emulator.getScreen().getSixelRect(style);
        assertNotNull(rect);
        assertEquals(0, rect.left);

        // The cursor moved down by the image height.
        assertEquals(1, emulator.getCursorRow());
    }

    @Test
    public void pasteHonorsBracketedMode() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);

        emulator.paste("hi");
        assertEquals("hi", output.outputString());

        output.output.reset();
        enter(emulator, "\u001b[?2004h");
        emulator.paste("hi");
        assertEquals("\u001b[200~hi\u001b[201~", output.outputString());

        output.output.reset();
        enter(emulator, "\u001b[?2004l");
        emulator.paste("hi");
        assertEquals("hi", output.outputString());
    }

    @Test
    public void bellAndClipboardCallbacks() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);

        enter(emulator, "\u0007");
        assertEquals(1, output.bells);

        // OSC 52 clipboard copy ("foobar" in base64).
        enter(emulator, "\u001b]52;c;Zm9vYmFy\u0007");
        assertEquals(1, output.clipboard.size());
        assertEquals("foobar", output.clipboard.get(0));
    }

    @Test
    public void alternateBufferAndModes() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        enter(emulator, "main");
        assertFalse(emulator.isAlternateBufferActive());

        enter(emulator, "\u001b[?1049h");
        assertTrue(emulator.isAlternateBufferActive());
        enter(emulator, "alt");
        enter(emulator, "\u001b[?1049l");
        assertFalse(emulator.isAlternateBufferActive());
        assertEquals("main      ", rowText(row(emulator, 0)));

        assertTrue(emulator.isCursorEnabled());
        enter(emulator, "\u001b[?25l");
        assertFalse(emulator.isCursorEnabled());
        assertFalse(emulator.shouldCursorBeVisible());

        enter(emulator, "\u001b[?1000h");
        assertTrue(emulator.isMouseTrackingActive());
        enter(emulator, "\u001b[?1000l");
        assertFalse(emulator.isMouseTrackingActive());

        enter(emulator, "\u001b=");
        assertTrue(emulator.isKeypadApplicationMode());
        enter(emulator, "\u001b>");
        assertFalse(emulator.isKeypadApplicationMode());
    }

    @Test
    public void colorsAreSynced() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);

        int defaultForeground = emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND];
        enter(emulator, "\u001b]10;#ABCD00\u0007");
        assertEquals(0xFFABCD00, emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND]);
        assertTrue(output.colorsChanged >= 1);

        // The Java-side reset must reach the native emulator.
        emulator.mColors.reset();
        enter(emulator, "\u001b]10;?\u0007");
        String response = output.outputString();
        assertTrue(response.startsWith("\u001b]10;rgb:"));

        emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND] = defaultForeground;
        enter(emulator, "\u001b]10;#ABCD00\u0007");
    }

    @Test
    public void selectedTextAndWord() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 20, 3);
        enter(emulator, "hello world");
        assertEquals("hello", emulator.getSelectedText(0, 0, 4, 0));
        assertEquals("world", emulator.getScreen().getWordAtLocation(8, 0));
    }

    @Test
    public void resetRestoresStateButKeepsText() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        int defaultForeground = emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND];
        enter(emulator, "\u001b]10;#ABCD00\u0007some text");
        assertEquals(0xFFABCD00, emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND]);

        // reset() restores the terminal state but (like the Java reference)
        // does not clear the screen; only RIS does that.
        emulator.reset();
        assertEquals(defaultForeground, emulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_FOREGROUND]);
        assertTrue(emulator.getScreen().getTranscriptText().contains("some text"));
        assertTrue(emulator.isCursorEnabled());
    }

    @Test
    public void mouseEventOutput() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 10);
        enter(emulator, "\u001b[?1000h\u001b[?1006h");
        emulator.sendMouseEvent(TerminalEmulator.MOUSE_LEFT_BUTTON, 3, 4, true);
        assertEquals("\u001b[<0;3;4M", output.outputString());
    }

    @Test
    public void sixelPixelDataIsRgba() {
        RecordingOutput output = new RecordingOutput();
        TerminalEmulator emulator = newEmulator(output, 10, 3);
        // One sixel column with all six pixels set, default color (black).
        enter(emulator, "\u001bPq~\u001b\\");
        long style = row(emulator, 0).getStyle(0);
        Bitmap bitmap = emulator.getScreen().getSixelBitmap(style);
        assertNotNull(bitmap);
        assertTrue("drawn pixel must be opaque black", bitmap.getPixel(0, 0) != 0);
        assertEquals("pixel below the sixel data must be transparent",
            0, bitmap.getPixel(0, 6) & 0xFF000000);
    }
}
