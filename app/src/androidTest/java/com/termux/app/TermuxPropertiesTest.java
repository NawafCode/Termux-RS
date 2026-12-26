package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.shared.settings.properties.SharedProperties;
import com.termux.shared.termux.TermuxConstants;
import com.termux.shared.termux.settings.preferences.TermuxAppSharedPreferences;
import com.termux.shared.termux.settings.properties.TermuxPropertyConstants;
import com.termux.shared.termux.settings.properties.TermuxSharedProperties;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Properties;
import java.util.concurrent.atomic.AtomicReference;

/** Checks how the public properties classes use the Rust code behind them. */
@RunWith(AndroidJUnit4.class)
public class TermuxPropertiesTest {

    /** Reads a file other than the one of the user. */
    private static final class TestProperties extends TermuxSharedProperties {
        TestProperties(Context context, File file) {
            super(context, "Test", Collections.singletonList(file.getAbsolutePath()),
                TermuxPropertyConstants.TERMUX_APP_PROPERTIES_LIST, new SharedPropertiesParserClient());
        }
    }

    private Context mContext;
    private File mFile;
    private Locale mLocale;

    @Before
    public void setUp() {
        mContext = InstrumentationRegistry.getInstrumentation().getTargetContext();
        mFile = new File(mContext.getCacheDir(), "test.properties");
        mLocale = Locale.getDefault();
    }

    @After
    public void tearDown() {
        Locale.setDefault(mLocale);
        mFile.delete();
    }

    private TermuxSharedProperties load(String text) throws Exception {
        try (FileOutputStream out = new FileOutputStream(mFile)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
        }
        return new TestProperties(mContext, mFile);
    }

    private static Object interpret(String key, String value) {
        return TermuxSharedProperties.getInternalTermuxPropertyValueFromValue(null, key, value);
    }

    /** The Rust code has its own copy of the defaults, which must not drift from the public constants. */
    @Test
    public void defaultsMatchTheConstants() {
        Map<String, Object> expected = new HashMap<>();
        for (String key : TermuxPropertyConstants.TERMUX_DEFAULT_FALSE_BOOLEAN_BEHAVIOUR_PROPERTIES_LIST) expected.put(key, false);
        for (String key : TermuxPropertyConstants.TERMUX_DEFAULT_TRUE_BOOLEAN_BEHAVIOUR_PROPERTIES_LIST) expected.put(key, true);
        for (String key : TermuxPropertyConstants.MAP_SESSION_SHORTCUTS.keySet()) expected.put(key, null);
        expected.put(TermuxPropertyConstants.KEY_BELL_BEHAVIOUR, TermuxPropertyConstants.DEFAULT_IVALUE_BELL_BEHAVIOUR);
        expected.put(TermuxPropertyConstants.KEY_DELETE_TMPDIR_FILES_OLDER_THAN_X_DAYS_ON_EXIT, TermuxPropertyConstants.DEFAULT_IVALUE_DELETE_TMPDIR_FILES_OLDER_THAN_X_DAYS_ON_EXIT);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_CURSOR_BLINK_RATE, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_CURSOR_BLINK_RATE);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_CURSOR_STYLE, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_CURSOR_STYLE);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_MARGIN_HORIZONTAL, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_MARGIN_HORIZONTAL);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_MARGIN_VERTICAL, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_MARGIN_VERTICAL);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_TRANSCRIPT_ROWS, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_TRANSCRIPT_ROWS);
        expected.put(TermuxPropertyConstants.KEY_TERMINAL_TOOLBAR_HEIGHT_SCALE_FACTOR, TermuxPropertyConstants.DEFAULT_IVALUE_TERMINAL_TOOLBAR_HEIGHT_SCALE_FACTOR);
        expected.put(TermuxPropertyConstants.KEY_BACK_KEY_BEHAVIOUR, TermuxPropertyConstants.DEFAULT_IVALUE_BACK_KEY_BEHAVIOUR);
        expected.put(TermuxPropertyConstants.KEY_DEFAULT_WORKING_DIRECTORY, TermuxPropertyConstants.DEFAULT_IVALUE_DEFAULT_WORKING_DIRECTORY);
        expected.put(TermuxPropertyConstants.KEY_EXTRA_KEYS, TermuxPropertyConstants.DEFAULT_IVALUE_EXTRA_KEYS);
        expected.put(TermuxPropertyConstants.KEY_EXTRA_KEYS_STYLE, TermuxPropertyConstants.DEFAULT_IVALUE_EXTRA_KEYS_STYLE);
        expected.put(TermuxPropertyConstants.KEY_NIGHT_MODE, TermuxPropertyConstants.DEFAULT_IVALUE_NIGHT_MODE);
        expected.put(TermuxPropertyConstants.KEY_SOFT_KEYBOARD_TOGGLE_BEHAVIOUR, TermuxPropertyConstants.DEFAULT_IVALUE_SOFT_KEYBOARD_TOGGLE_BEHAVIOUR);
        expected.put(TermuxPropertyConstants.KEY_VOLUME_KEYS_BEHAVIOUR, TermuxPropertyConstants.DEFAULT_IVALUE_VOLUME_KEYS_BEHAVIOUR);

        assertEquals(TermuxPropertyConstants.TERMUX_APP_PROPERTIES_LIST, expected.keySet());
        for (Map.Entry<String, Object> entry : expected.entrySet())
            assertEquals(entry.getKey(), entry.getValue(), interpret(entry.getKey(), null));
    }

    /** Values the constants allow must be known to the Rust code, with the same internal value. */
    @Test
    public void choicesAndRangesMatchTheConstants() {
        TermuxPropertyConstants.MAP_BELL_BEHAVIOUR.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_BELL_BEHAVIOUR, text)));
        TermuxPropertyConstants.MAP_TERMINAL_CURSOR_STYLE.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_TERMINAL_CURSOR_STYLE, text)));
        TermuxPropertyConstants.MAP_BACK_KEY_BEHAVIOUR.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_BACK_KEY_BEHAVIOUR, text)));
        TermuxPropertyConstants.MAP_NIGHT_MODE.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_NIGHT_MODE, text)));
        TermuxPropertyConstants.MAP_SOFT_KEYBOARD_TOGGLE_BEHAVIOUR.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_SOFT_KEYBOARD_TOGGLE_BEHAVIOUR, text)));
        TermuxPropertyConstants.MAP_VOLUME_KEYS_BEHAVIOUR.forEach((text, value) -> assertEquals(value, interpret(TermuxPropertyConstants.KEY_VOLUME_KEYS_BEHAVIOUR, text)));

        checkRange(TermuxPropertyConstants.KEY_DELETE_TMPDIR_FILES_OLDER_THAN_X_DAYS_ON_EXIT, TermuxPropertyConstants.IVALUE_DELETE_TMPDIR_FILES_OLDER_THAN_X_DAYS_ON_EXIT_MIN, TermuxPropertyConstants.IVALUE_DELETE_TMPDIR_FILES_OLDER_THAN_X_DAYS_ON_EXIT_MAX);
        checkRange(TermuxPropertyConstants.KEY_TERMINAL_CURSOR_BLINK_RATE, TermuxPropertyConstants.IVALUE_TERMINAL_CURSOR_BLINK_RATE_MIN, TermuxPropertyConstants.IVALUE_TERMINAL_CURSOR_BLINK_RATE_MAX);
        checkRange(TermuxPropertyConstants.KEY_TERMINAL_MARGIN_HORIZONTAL, TermuxPropertyConstants.IVALUE_TERMINAL_MARGIN_HORIZONTAL_MIN, TermuxPropertyConstants.IVALUE_TERMINAL_MARGIN_HORIZONTAL_MAX);
        checkRange(TermuxPropertyConstants.KEY_TERMINAL_MARGIN_VERTICAL, TermuxPropertyConstants.IVALUE_TERMINAL_MARGIN_VERTICAL_MIN, TermuxPropertyConstants.IVALUE_TERMINAL_MARGIN_VERTICAL_MAX);
        checkRange(TermuxPropertyConstants.KEY_TERMINAL_TRANSCRIPT_ROWS, TermuxPropertyConstants.IVALUE_TERMINAL_TRANSCRIPT_ROWS_MIN, TermuxPropertyConstants.IVALUE_TERMINAL_TRANSCRIPT_ROWS_MAX);
    }

    private static void checkRange(String key, int min, int max) {
        assertEquals(min, interpret(key, String.valueOf(min)));
        assertEquals(max, interpret(key, String.valueOf(max)));
        assertEquals(interpret(key, null), interpret(key, String.valueOf(min - 1)));
        assertEquals(interpret(key, null), interpret(key, String.valueOf(max + 1)));
    }

    @Test
    public void fileIsReadIntoSettings() throws Exception {
        TermuxSharedProperties properties = load("# settings\n"
            + "fullscreen = true\n"
            + "terminal-margin-horizontal=7\n"
            + "terminal-toolbar-height: 1.5\n"
            + "shortcut.create-session = ctrl + t\n"
            + "default-working-directory=" + mContext.getCacheDir() + "\n"
            + "extra-keys = [['مرحبا', \\\n   'TAB']]\n"
            + "extra-keys-style=\\uD83D\n"
            + "bell-character=nonsense\n"
            + "use-black-ui=TRUE\n");
        assertTrue(properties.isUsingFullScreen());
        assertEquals(7, properties.getTerminalMarginHorizontal());
        assertEquals(1.5f, properties.getTerminalToolbarHeightScaleFactor(), 0);
        assertEquals((int) 't', properties.getInternalPropertyValue(TermuxPropertyConstants.KEY_SHORTCUT_CREATE_SESSION, true));
        assertEquals(mContext.getCacheDir().toString(), properties.getDefaultWorkingDirectory());
        assertEquals("[['مرحبا', 'TAB']]", properties.getInternalPropertyValue(TermuxPropertyConstants.KEY_EXTRA_KEYS, true));
        // Half a surrogate pair is kept, although a Rust string cannot hold it.
        assertEquals("\uD83D", properties.getInternalPropertyValue(TermuxPropertyConstants.KEY_EXTRA_KEYS_STYLE, true));
        assertEquals(TermuxPropertyConstants.IVALUE_BELL_BEHAVIOUR_VIBRATE, properties.getBellBehaviour());
        assertEquals(TermuxPropertyConstants.IVALUE_NIGHT_MODE_TRUE, properties.getNightMode());
    }

    @Test
    public void unusableDirectoryFallsBackToHome() throws Exception {
        load("");
        for (String path : new String[]{"/does/not/exist", mFile.getAbsolutePath(), ""})
            assertEquals(TermuxConstants.TERMUX_HOME_DIR_PATH, TermuxSharedProperties.getDefaultWorkingDirectoryInternalPropertyValueFromValue(path));
    }

    @Test
    public void malformedFileGivesDefaults() throws Exception {
        // The error is shown as a toast, which needs the main thread.
        AtomicReference<TermuxSharedProperties> properties = new AtomicReference<>();
        InstrumentationRegistry.getInstrumentation().runOnMainSync(() -> {
            try {
                properties.set(load("fullscreen=true\nextra-keys=\\u12\n"));
            } catch (Exception e) {
                throw new AssertionError(e);
            }
        });
        assertFalse(properties.get().isUsingFullScreen());
        assertNull(SharedProperties.getPropertiesFromFile(null, mFile, null));
        assertEquals(new Properties(), SharedProperties.getPropertiesFromFile(null, null, null));
    }

    /** Letter case follows the language of the user, as it did in Java. */
    @Test
    public void lowerCaseFollowsTheLocale() {
        Locale.setDefault(new Locale("tr"));
        assertEquals(TermuxPropertyConstants.IVALUE_BELL_BEHAVIOUR_VIBRATE, interpret(TermuxPropertyConstants.KEY_BELL_BEHAVIOUR, "IGNORE"));
        Locale.setDefault(Locale.ENGLISH);
        assertEquals(TermuxPropertyConstants.IVALUE_BELL_BEHAVIOUR_IGNORE, interpret(TermuxPropertyConstants.KEY_BELL_BEHAVIOUR, "IGNORE"));
    }

    @Test
    public void shortcutsAcceptAnyKeyName() {
        assertEquals(Integer.valueOf('x'), TermuxSharedProperties.getCodePointForSessionShortcuts("custom", "Ctrl+X"));
        assertNull(TermuxSharedProperties.getCodePointForSessionShortcuts("custom", "x"));
        assertNull(TermuxSharedProperties.getCodePointForSessionShortcuts(null, "ctrl+x"));
    }

    @Test
    public void fontSizesAreUsable() {
        int[] sizes = TermuxAppSharedPreferences.getDefaultFontSizes(mContext);
        assertEquals(3, sizes.length);
        assertEquals(0, sizes[0] % 2);
        assertTrue(sizes[1] < sizes[0] && sizes[0] < sizes[2]);
    }

}
