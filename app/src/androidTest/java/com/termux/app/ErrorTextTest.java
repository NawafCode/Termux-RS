package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.shared.errors.Errno;
import com.termux.shared.errors.Error;
import com.termux.shared.errors.FunctionErrno;
import com.termux.shared.logger.Logger;
import com.termux.shared.markdown.MarkdownUtils;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Checks how the public error, log and markdown classes use the Rust code behind them. */
@RunWith(AndroidJUnit4.class)
public class ErrorTextTest {

    @Test
    public void errorsWithoutStackTraces() {
        Error error = FunctionErrno.ERRNO_UNSET_PARAMETER.getError("path", "open");
        String message = "The path parameter passed to \"open\" must be set.";
        assertEquals("Error Code: `102`\nError Message (" + error.getType() + "):\n```\n" + message + "\n```\n", error.getErrorLogString());
        assertEquals("Error Code: `102`Error Message (" + error.getType() + "):\n```\n" + message + "\n```\n", error.getMinimalErrorLogString());
        assertEquals("**Error Code**: `102`  \n**Error Message (" + error.getType() + ")**:\n```\n" + message + "\n```\n", error.getErrorMarkdownString());
        assertEquals("(102) " + error.getType() + ": " + message, error.getMinimalErrorString());
        assertEquals(error.getErrorLogString(), error.toString());
        assertEquals("Error Code: `" + Errno.ERRNO_SUCCESS.getCode() + "`\nError Message: -", new Error().toString());
        assertEquals("null", Error.getErrorLogString(null));
    }

    @Test
    public void errorsWithStackTraces() {
        Throwable first = new IllegalStateException("`first`"), second = new RuntimeException("ثانٍ");
        String firstTrace = Logger.getStackTraceString(first), secondTrace = Logger.getStackTraceString(second);
        Error error = Errno.ERRNO_FAILED.getError(Arrays.asList(first, second));
        assertEquals("Error Code: `2`\nError Message:\n```\nFailed\n```\n\nStackTraces:"
            + "\n\nStacktrace 1\n```\n" + firstTrace + "\n```\n"
            + "\n\nStacktrace 2\n```\n" + secondTrace + "\n```\n", error.getErrorLogString());
        assertEquals("**Error Code**: `2`  \n**Error Message**:\n```\nFailed\n```\n\n\n### StackTraces"
            + "\n\n\n#### Stacktrace 1\n\n```\n" + firstTrace + "\n```"
            + "\n\n\n#### Stacktrace 2\n\n```\n" + secondTrace + "\n```\n##\n", error.getErrorMarkdownString());
        // Java appends a missing stack trace as "null".
        assertTrue(new Error(2, "a", (Throwable) null).getErrorLogString().endsWith("\n```\nnull\n```\n"));
    }

    @Test
    public void missingTexts() {
        assertEquals("StackTraces: -", Logger.getStackTracesString(null, null));
        assertEquals("### StackTraces\n\n`-`\n##\n", Logger.getStackTracesMarkdownString(null, null));
        assertNull(MarkdownUtils.getMarkdownCodeForString(null, true));
        assertEquals(0, MarkdownUtils.getMaxConsecutiveBackTicksCount(null));
        assertEquals("a", MarkdownUtils.getLinkMarkdownString("a", null));
        assertThrows(NullPointerException.class, () -> MarkdownUtils.getLinkMarkdownString(null, "a"));
    }

    /** Output that was cut to a length can end in the middle of a character. */
    @Test
    public void halfSurrogatePairsAreKept() {
        assertEquals("`a\uD83D`", MarkdownUtils.getMarkdownCodeForString("a\uD83D", false));
        assertEquals("[\uDE00](\uD83D)", MarkdownUtils.getLinkMarkdownString("\uDE00", "\uD83D"));
        assertTrue(new Error(2, "\uD83D").toString().contains("\n\uD83D\n"));
    }

    @Test
    public void longMessagesAreLoggedInParts() throws Exception {
        String tag = "ErrorTextTest" + System.nanoTime();
        StringBuilder message = new StringBuilder();
        for (int i = 0; i < 1000; i++) message.append("line ").append(i).append('\n');
        Logger.logErrorExtended(tag, message.toString());
        Logger.logErrorExtended(tag, "short");
        Logger.logErrorExtended(tag, "");
        Logger.logErrorExtended(tag, null);

        List<String> lines = new ArrayList<>();
        Process process = new ProcessBuilder("logcat", "-d", "-v", "raw", "-s", Logger.getFullTag(tag)).start();
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(process.getInputStream()))) {
            String line;
            while ((line = reader.readLine()) != null) if (!line.startsWith("-----")) lines.add(line);
        }
        List<String> parts = new ArrayList<>(), logged = new ArrayList<>();
        for (String line : lines) (line.startsWith("(") ? parts : logged).add(line);
        assertEquals(Arrays.asList("(1/3)", "(2/3)", "(3/3)"), parts);
        assertEquals("short", logged.remove(logged.size() - 1));
        logged.removeIf(String::isEmpty);
        assertEquals(message.toString(), String.join("\n", logged) + "\n");
    }

}
