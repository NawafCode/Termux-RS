package com.termux.terminal;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/**
 * Generates a "golden" state dump of the Java emulator for a fixed corpus of
 * inputs.
 *
 * The same corpus is replayed by the Rust port in
 * `native/crates/termux-core/tests/differential_test.rs`, which compares the
 * resulting terminal state — this is the differential test between the Java
 * reference implementation and the Rust port.
 *
 * Each corpus entry is `{columns, rows, input}` where the input starts with
 * `s:` for a Java string (UTF-8 encoded) or `b:` for raw bytes in hex.
 *
 * The golden file is written to the path in the `GOLDEN_PATH` environment
 * variable, and only when it is set, so a regular test run never modifies the
 * committed golden file.
 */
public class DifferentialCorpusTest extends TerminalTestCase {

    private static final String[][] CORPUS = {
        {"3", "3", "s:hello"},
        {"3", "3", "s:hello\r\nworld"},
        {"5", "3", "s:\033[31mred\033[0m"},
        {"5", "3", "s:\033[38;5;119mA\033[48;5;129mB\033[0m"},
        {"5", "3", "s:\033[38;2;255;127;2mX\033[48;2;1;2;254mY\033[0m"},
        {"5", "3", "s:\033[2;3Hx\033[4;4fy"},
        {"5", "3", "s:\033[4A\033[2B\033[3C\033[2Dz"},
        {"3", "3", "s:ABCDEFGHI\033[1J\033[K"},
        {"3", "3", "s:\033[1\"qABCDE\033[0\"qFGHI\033[?2J"},
        {"10", "2", "s:abcdefghij\033[G\033[2X\033[3P\033[4@x"},
        {"3", "3", "s:abc\r\ndef\r\nghi\033[H\033[2M\033[2L"},
        {"3", "4", "s:111222333444\033[2;3r\r\n\r\nCDEF"},
        {"3", "4", "s:1\r\n2\r\n3\r\nhi\033[2Tyo\033[2S"},
        {"5", "3", "s:\u679Cce\r\n\u679C\033[1Da"},
        {"4", "3", "s:ABC\u0302DEF"},
        {"3", "3", "s:abcdef"},
        {"11", "2", "s:01234567890\r\tXX"},
        {"4", "2", "s:t\0337est\r\nme\0338ry "},
        {"3", "3", "s:a\r\ndef$\033[?1049hxyz\033[?1049l"},
        {"7", "3", "s:ABC\r\nDEF\r\nGHI\033[1;1;2;2;1;2;5;1$v"},
        {"3", "3", "s:\033[88;1;1;2;10$x"},
        {"3", "3", "s:ABCDEFGHI\033[1;1;100;2$z"},
        {"3", "3", "s:ABCDEFGHI\033[1;1;2;2;1$r"},
        {"3", "3", "s:\033[2*xABCDEFGHI\033[1;1;2;2;1$t"},
        {"10", "3", "s:\033]0;Hello, world\007x"},
        {"4", "3", "s:\033]4;5;#00FF00\007\033[38;5;5mx"},
        {"3", "3", "s:\033]10;#ABCD00\007\033]11;#0ABCD0\007\033]12;#00ABCD\007"},
        {"5", "5", "s:\033[5n\033[6n"},
        {"4", "2", "s:\033)0\016qwe\017"},
        {"3", "3", "s:\033[?7lABCD\033[!pEF"},
        {"3", "3", "b:E0A020F382958159"},
        {"5", "2", "b:C0A059"},
        {"4", "3", "s:\uD834\uDD1Ex"},
        {"3", "2", "s:AAA\r\nBBB\r\nCCC\033[3J"},
        {"3", "3", "s:hi y\b\b#"},
        {"3", "3", "s:\033[?69h\033[2sABC\033ED"},
        {"4", "3", "s:ABCD\033[?69h\033[2;3s\033[?6h\033M"},
        {"5", "3", "s:\033[4:3mx\033[4:0m"},
        {"5", "3", "s:\033[4;1m\033[24m"},
        {"6", "2", "s:A\033[CB\033[2CC\033[44CB"},
        {"3", "3", "s:1234512345W"},
        {"10", "10", "s:\033[?25l\033[?2004h\033[?2004l"},
        {"4", "4", "s:\033[?69h\033[2;3s\033[`\033[22`"},
        {"3", "3", "s:\033[31m\033[;mX"},
        {"3", "3", "s:\033[31;;mX"},
        {"10", "3", "s:\033[6n"},
        {"2", "5", "s:1\r\n2\r\n3\r\n4\r\n5\033[3r\033[2T"},
        {"4", "4", "s:\033[4;7r\033[3;1Haaa\033[Axxx"},
        {"3", "3", "s:\u679C\u679C\u679C"},
        {"5", "3", "s:a\u0302\u0302b"},
        {"10", "3", "s:\033[88;1;1;3;1$y"},
        {"4", "2", "s:\033]52;c;Zm9vYmFy\007"},
        {"4", "3", "s:\033[1;1;3;3;1;1;3;1$vABC"},
        {"5", "5", "s:test\r\nabc\r\n\u0302\r\ndef\r\n"},
        {"3", "3", "s:AB\033[44DC"},
        {"3", "3", "s:ABCDEFG\033[AH"},
    };

    public void testGenerateGoldenFile() throws IOException {
        // Only generate the golden file when explicitly requested, so a
        // regular test run cannot silently overwrite it:
        //   GOLDEN_PATH=../native/crates/termux-core/tests/data/differential_golden.txt \
        //     ./gradlew :terminal-emulator:testDebugUnitTest \
        //       --tests "com.termux.terminal.DifferentialCorpusTest" --offline
        String path = System.getenv("GOLDEN_PATH");
        if (path == null) {
            return;
        }

        StringBuilder sb = new StringBuilder();

        for (int entryIndex = 0; entryIndex < CORPUS.length; entryIndex++) {
            String[] entry = CORPUS[entryIndex];
            int columns = Integer.parseInt(entry[0]);
            int rows = Integer.parseInt(entry[1]);
            byte[] input = encodeInput(entry[2]);

            // A fresh terminal and output per entry so the captured output
            // does not accumulate across entries.
            mOutput = new MockTerminalOutput();
            mTerminal = new TerminalEmulator(mOutput, columns, rows,
                INITIAL_CELL_WIDTH_PIXELS, INITIAL_CELL_HEIGHT_PIXELS, rows * 2, null);
            mTerminal.append(input, input.length);

            sb.append("ENTRY ").append(entryIndex)
                .append(" SIZE ").append(columns).append(' ').append(rows).append('\n');
            sb.append("INPUT ").append(toHex(input)).append('\n');
            sb.append("CURSOR ").append(mTerminal.getCursorRow()).append(' ')
                .append(mTerminal.getCursorCol()).append('\n');

            TerminalBuffer screen = mTerminal.getScreen();
            sb.append("ROWS ").append(screen.mScreenRows).append('\n');
            for (int row = 0; row < screen.mScreenRows; row++) {
                TerminalRow line = screen.mLines[screen.externalToInternalRow(row)];
                String text = new String(line.mText, 0, line.getSpaceUsed());
                sb.append("ROW ").append(row).append(" TEXT ").append(toHex(text.getBytes(StandardCharsets.UTF_8)));
                sb.append(" STYLES");
                for (int column = 0; column < screen.mColumns; column++) {
                    sb.append(' ').append(String.format("%016X", line.mStyle[column]));
                }
                sb.append('\n');
            }

            sb.append("TRANSCRIPT ").append(toHex(screen.getTranscriptText().getBytes(StandardCharsets.UTF_8))).append('\n');
            sb.append("OUTPUT ").append(toHex(mOutput.baos.toByteArray())).append('\n');
            String title = mTerminal.getTitle();
            sb.append("TITLE ").append(title == null ? "-1" : toHex(title.getBytes(StandardCharsets.UTF_8))).append('\n');
            sb.append("COLORS");
            for (int i = 0; i < mTerminal.mColors.mCurrentColors.length; i++) {
                sb.append(' ').append(String.format("%08X", mTerminal.mColors.mCurrentColors[i]));
            }
            sb.append('\n');
        }

        File file = new File(path);
        File parent = file.getParentFile();
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            throw new IOException("Cannot create parent directory of " + path);
        }
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(sb.toString().getBytes(StandardCharsets.UTF_8));
        }
        System.out.println("Wrote golden file with " + CORPUS.length + " entries to " + file.getAbsolutePath());
    }

    private static byte[] encodeInput(String input) {
        if (input.startsWith("s:")) {
            return input.substring(2).getBytes(StandardCharsets.UTF_8);
        } else if (input.startsWith("b:")) {
            String hex = input.substring(2);
            byte[] result = new byte[hex.length() / 2];
            for (int i = 0; i < result.length; i++) {
                result[i] = (byte) Integer.parseInt(hex.substring(i * 2, i * 2 + 2), 16);
            }
            return result;
        } else {
            throw new IllegalArgumentException("Input must start with s: or b: - " + input);
        }
    }

    private static String toHex(byte[] data) {
        StringBuilder sb = new StringBuilder(data.length * 2);
        for (byte b : data) {
            sb.append(String.format("%02X", b));
        }
        return sb.toString();
    }
}
