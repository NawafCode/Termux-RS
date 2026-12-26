package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import android.os.SystemClock;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.shared.termux.data.TermuxUrlUtils;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;
import java.util.regex.Matcher;

/** Compares the Rust URL search with the original pattern on Android's own regex engine. */
@RunWith(AndroidJUnit4.class)
public class UrlUtilsNativeTest {

    private static final String[] PARTS = {
        "http://", "HtTpS://", "svn+ssh://", "file://", "ws\u017f://", "r\u212a://", "g\u0131t://", "ip", "a", "Z", "k",
        "-", ".", "..", ":", "@", "/", "#", "?", "%", "_", "1", "255", "256", "1.2.3.4", "\u0661", "\uff11", " ", "\n",
        "\t", "\u000b", "\u0085", "\u00a0", "\u180e", "\u200b", "\u2028", "\u3000", "\ufeff", "\u001c", "\u00a1",
        "\u0645", "\ud83d\ude00", "\uffff", "\\", "|", "\"", "(", ")"
    };

    @Before
    public void useNativeSearch() {
        System.loadLibrary("termux");
        TermuxUrlUtils.URL_MATCH_REGEX = null;
    }

    private static List<String> original(String text) {
        List<String> urls = new ArrayList<>();
        Matcher matcher = TermuxUrlUtils.getUrlMatchRegex().matcher(text);
        while (matcher.find()) {
            if (!urls.contains(matcher.group())) urls.add(matcher.group());
        }
        TermuxUrlUtils.URL_MATCH_REGEX = null;
        return urls;
    }

    @Test
    public void matchesTheOriginalPattern() {
        Random random = new Random(42);
        for (int i = 0; i < 20000; i++) {
            StringBuilder text = new StringBuilder(PARTS[random.nextInt(5)]);
            for (int j = random.nextInt(14); j >= 0; j--) text.append(PARTS[random.nextInt(PARTS.length)]);
            assertEquals(text.toString(), original(text.toString()),
                new ArrayList<>(TermuxUrlUtils.extractUrls(text.toString())));
        }
    }

    @Test
    public void manyUrlsAndLongInputAreFast() {
        StringBuilder many = new StringBuilder();
        for (int i = 0; i < 20000; i++) many.append("http://h").append(i).append(".example/\n");
        assertEquals(20000, TermuxUrlUtils.extractUrls(many.toString()).size());

        char[] colons = new char[60000];
        for (int i = 0; i < colons.length; i++) colons[i] = i % 2 == 0 ? 'a' : ':';
        long start = SystemClock.elapsedRealtime();
        assertEquals(Arrays.asList("http://a"),
            new ArrayList<>(TermuxUrlUtils.extractUrls("http://" + new String(colons))));
        long elapsed = SystemClock.elapsedRealtime() - start;
        assertTrue("took " + elapsed + " ms", elapsed < 1000);
    }

    @Test
    public void nullIsRejected() {
        assertThrows(NullPointerException.class, () -> TermuxUrlUtils.extractUrls(null));
    }
}
