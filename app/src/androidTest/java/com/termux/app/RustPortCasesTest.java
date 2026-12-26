package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import android.os.Build;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.shared.android.AndroidUtils;
import com.termux.shared.data.DataUtils;
import com.termux.shared.file.FileUtils;
import com.termux.shared.file.filesystem.FilePermission;
import com.termux.shared.file.filesystem.FilePermissions;
import com.termux.shared.file.filesystem.FileTypes;
import com.termux.shared.jni.MessagesJni;
import com.termux.shared.jni.AppJni;
import com.termux.shared.jni.InterfaceJni;
import com.termux.shared.jni.SettingsJni;
import com.termux.shared.jni.ShellJni;
import com.termux.shared.logger.Logger;
import com.termux.shared.markdown.MarkdownUtils;
import com.termux.shared.net.url.UrlUtils;
import com.termux.shared.settings.properties.SharedProperties;
import com.termux.shared.shell.ArgumentTokenizer;
import com.termux.shared.shell.command.environment.ShellEnvironmentUtils;
import com.termux.terminal.KeyHandler;
import com.termux.terminal.TerminalViewLogic;

import org.apache.commons.io.IOUtils;
import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumSet;
import java.util.List;
import java.util.Properties;
import java.util.Set;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Replays what the replaced Java code answered on Android, as recorded by
 * rust-anything in {@code rust/<unit>/cases.jsonl}, through the public classes
 * and the native library that ships in the app.
 */
@RunWith(AndroidJUnit4.class)
public class RustPortCasesTest {

    /** Returned for a recorded call that the public classes cannot be asked to make. */
    private static final Object SKIPPED = new Object();

    private interface Call {
        Object run(String function, JSONArray arguments) throws Exception;
    }

    private static void replay(String unit, Call call) throws Exception {
        List<String> differences = new ArrayList<>();
        int count = 0;
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(
            InstrumentationRegistry.getInstrumentation().getContext().getAssets().open(unit + ".jsonl"),
            StandardCharsets.UTF_8))) {
            String line;
            while ((line = reader.readLine()) != null) {
                JSONObject recorded = new JSONObject(line);
                String expected = recorded.has("error")
                    ? recorded.getString("error_type") + ": " + recorded.getString("error")
                    : String.valueOf(recorded.get("ok"));
                String actual;
                try {
                    Object result = call.run(recorded.getString("fn"), recorded.getJSONArray("args"));
                    if (result == SKIPPED) continue;
                    actual = String.valueOf(result);
                } catch (RuntimeException e) {
                    actual = e.getClass().getSimpleName() + ": " + e.getMessage();
                }
                if (!expected.equals(actual)) differences.add(line + " got " + actual);
                count++;
            }
        }
        assertTrue("No cases for " + unit, count > 0);
        assertTrue(differences.size() + " of " + count + " differ: "
            + differences.subList(0, Math.min(5, differences.size())), differences.isEmpty());
    }

    @Test
    public void keyHandler() throws Exception {
        replay("key-handler-rs", (function, arguments) -> KeyHandler.getCode(
            arguments.getInt(0), arguments.getInt(1), arguments.getBoolean(2), arguments.getBoolean(3)));
    }

    @Test
    public void argumentTokenizer() throws Exception {
        replay("argument-tokenizer-rs", (function, arguments) ->
            new JSONArray(ArgumentTokenizer.tokenize(arguments.getString(0), arguments.getBoolean(1))));
        assertThrows(NullPointerException.class, () -> ArgumentTokenizer.tokenize(null));
    }

    @Test
    public void filePermissions() throws Exception {
        replay("file-permissions-rs", (function, arguments) -> {
            if (function.equals("parseMode")) return toMode(FilePermissions.fromString(arguments.getString(0)));
            return FilePermissions.toString(toPermissions(arguments.getInt(0)));
        });
        assertThrows(NullPointerException.class, () -> FilePermissions.fromString(null));
    }

    @Test
    public void fileNames() throws Exception {
        replay("file-names-rs", (function, arguments) -> {
            switch (function) {
                case "normalizePath":
                    return FileUtils.normalizePath(arguments.getString(0));
                case "sanitizeFileName":
                    return FileUtils.sanitizeFileName(arguments.getString(0), arguments.getBoolean(1), false);
                case "isValidPermissionString":
                    return FileUtils.isValidPermissionString(arguments.getString(0));
                case "fileTypeNames":
                    return FileTypes.convertFileTypeFlagsToNamesString(arguments.getInt(0));
                default:
                    // The mode of a file is only read from disk
                    return SKIPPED;
            }
        });
        assertNull(FileUtils.normalizePath(null));
        assertNull(FileUtils.sanitizeFileName(null, true, true));
    }

    @Test
    public void shellText() throws Exception {
        replay("shell-text-rs", (function, arguments) -> {
            switch (function) {
                case "isVariableName":
                    return ShellEnvironmentUtils.isValidEnvironmentVariableName(arguments.getString(0));
                case "dotEnvLine":
                    return ShellJni.dotEnvLine(arguments.getString(0), arguments.getString(1), arguments.getBoolean(2));
                default:
                    // Only part of a larger native function
                    return SKIPPED;
            }
        });
    }

    @Test
    public void serviceLogic() throws Exception {
        replay("service-logic-rs", (function, arguments) -> {
            switch (function) {
                case "notificationText":
                    return AppJni.notificationText(arguments.getInt(0), arguments.getInt(1), arguments.getBoolean(2));
                case "sessionAction":
                    return AppJni.sessionAction(arguments.getInt(0), arguments.getInt(1));
                case "shellCreateMode":
                    return AppJni.shellCreateMode(arguments.getString(0), arguments.getString(1));
                default:
                    throw new IllegalArgumentException(function);
            }
        });
    }

    @Test
    public void viewLogic() throws Exception {
        replay("view-logic-rs", (function, arguments) -> {
            switch (function) {
                case "softKey":
                    return TerminalViewLogic.softKey(arguments.getInt(0));
                case "terminalCodePoint":
                    return TerminalViewLogic.terminalCodePoint(arguments.getInt(0), arguments.getInt(1), arguments.getBoolean(2));
                case "keyModifiers":
                    return TerminalViewLogic.keyModifiers(arguments.getInt(0), arguments.getBoolean(1),
                        arguments.getBoolean(2), arguments.getBoolean(3));
                case "characterMetaState":
                    return TerminalViewLogic.characterMetaState(arguments.getInt(0), arguments.getBoolean(1), arguments.getBoolean(2));
                case "gridColumns":
                    return TerminalViewLogic.gridColumns(arguments.getInt(0), floatArgument(arguments.get(1)));
                case "gridRows":
                    return TerminalViewLogic.gridRows(arguments.getInt(0), arguments.getInt(1), arguments.getInt(2));
                default:
                    // Scrolling needs an emulator, see ViewLogicParityTest
                    return SKIPPED;
            }
        });
    }

    @Test
    public void interfaceLogic() throws Exception {
        replay("interface-logic-rs", (function, arguments) -> {
            switch (function) {
                case "longPressTimeout":
                    return InterfaceJni.longPressTimeout(arguments.getInt(0));
                case "longPressRepeatDelay":
                    return InterfaceJni.longPressRepeatDelay(arguments.getInt(0), arguments.getInt(1));
                case "extraKeyTouch":
                    return InterfaceJni.extraKeyTouch(arguments.getInt(0), floatArgument(arguments.get(1)), arguments.getBoolean(2), arguments.getBoolean(3), arguments.getInt(4));
                case "tapSpecialButton":
                    return InterfaceJni.tapSpecialButton(arguments.getInt(0));
                case "holdSpecialButton":
                    return InterfaceJni.holdSpecialButton(arguments.getInt(0));
                case "readSpecialButton":
                    return InterfaceJni.readSpecialButton(arguments.getInt(0), arguments.getBoolean(1));
                case "macroKeys":
                    return new JSONArray(Arrays.asList(InterfaceJni.macroKeys(arguments.getString(0))));
                case "extraKeyMetaState":
                    return InterfaceJni.extraKeyMetaState(arguments.getBoolean(0), arguments.getBoolean(1), arguments.getBoolean(2), arguments.getBoolean(3));
                case "toolbarHeight":
                    return InterfaceJni.toolbarHeight(floatArgument(arguments.get(0)), arguments.getInt(1), floatArgument(arguments.get(2)));
                case "sessionLabel":
                    return InterfaceJni.sessionLabel(arguments.getInt(0), arguments.getString(1), arguments.getString(2));
                case "sessionLabelBoldLength":
                    return InterfaceJni.sessionLabelBoldLength(arguments.getInt(0), arguments.getString(1));
                case "sessionLabelStyle":
                    return InterfaceJni.sessionLabelStyle(arguments.getBoolean(0), arguments.getInt(1));
                case "sessionToast":
                    return InterfaceJni.sessionToast(arguments.getInt(0), arguments.getBoolean(1), arguments.getString(2), arguments.getString(3));
                case "nextSession":
                    return InterfaceJni.nextSession(arguments.getInt(0), arguments.getInt(1), arguments.getBoolean(2));
                case "sessionAfterRemoval":
                    return InterfaceJni.sessionAfterRemoval(arguments.getInt(0), arguments.getInt(1));
                case "closesWhenFinished":
                    return InterfaceJni.closesWhenFinished(arguments.getBoolean(0), arguments.getInt(1), arguments.getInt(2), arguments.getBoolean(3));
                case "keyboardShortcut":
                    return InterfaceJni.keyboardShortcut(arguments.getInt(0), arguments.getInt(1), arguments.getInt(2));
                case "volumeKey":
                    return InterfaceJni.volumeKey(arguments.getBoolean(0), arguments.getBoolean(1), arguments.getInt(2));
                case "fnKey":
                    return InterfaceJni.fnKey(arguments.getInt(0));
                case "fontSizeStep":
                    return InterfaceJni.fontSizeStep(floatArgument(arguments.get(0)));
                case "softKeyboardToggle":
                    return InterfaceJni.softKeyboardToggle(arguments.getBoolean(0), arguments.getBoolean(1), arguments.getBoolean(2), arguments.getBoolean(3));
                default:
                    throw new IllegalArgumentException(function);
            }
        });
    }

    private static int toMode(Set<FilePermission> permissions) {
        int mode = 0;
        if (permissions.contains(FilePermission.OWNER_READ)) mode |= 0400;
        if (permissions.contains(FilePermission.OWNER_WRITE)) mode |= 0200;
        if (permissions.contains(FilePermission.OWNER_EXECUTE)) mode |= 0100;
        if (permissions.contains(FilePermission.GROUP_READ)) mode |= 040;
        if (permissions.contains(FilePermission.GROUP_WRITE)) mode |= 020;
        if (permissions.contains(FilePermission.GROUP_EXECUTE)) mode |= 010;
        if (permissions.contains(FilePermission.OTHERS_READ)) mode |= 04;
        if (permissions.contains(FilePermission.OTHERS_WRITE)) mode |= 02;
        if (permissions.contains(FilePermission.OTHERS_EXECUTE)) mode |= 01;
        return mode;
    }

    private static Set<FilePermission> toPermissions(int mode) {
        Set<FilePermission> permissions = EnumSet.noneOf(FilePermission.class);
        for (FilePermission permission : FilePermission.values()) {
            if ((mode & toMode(EnumSet.of(permission))) != 0) permissions.add(permission);
        }
        return permissions;
    }

    @Test
    public void urlUtils() throws Exception {
        replay("url-utils-rs", (function, arguments) -> function.equals("removeProtocol")
            ? UrlUtils.removeProtocol(arguments.getString(0))
            : UrlUtils.areUrlsEqual(arguments.getString(0), arguments.getString(1)));
        assertNull(UrlUtils.removeProtocol(null));
        assertTrue(UrlUtils.areUrlsEqual(null, null));
    }

    @Test
    public void dataUtils() throws Exception {
        replay("data-utils-rs", (function, arguments) -> {
            switch (function) {
                case "getIntFromString":
                    return DataUtils.getIntFromString(arguments.getString(0), arguments.getInt(1));
                case "getFloatFromString":
                    return recordedFloat(DataUtils.getFloatFromString(arguments.getString(0), floatArgument(arguments.get(1))));
                case "bytesToHex":
                    JSONArray values = arguments.getJSONArray(0);
                    byte[] bytes = new byte[values.length()];
                    for (int i = 0; i < bytes.length; i++) bytes[i] = (byte) values.getInt(i);
                    return DataUtils.bytesToHex(bytes);
                default:
                    throw new AssertionError(function);
            }
        });
        assertEquals(3, DataUtils.getIntFromString(null, 3));
        assertEquals(1.5f, DataUtils.getFloatFromString(null, 1.5f), 0);
        assertThrows(NullPointerException.class, () -> DataUtils.bytesToHex(null));
    }

    @Test
    public void properties() throws Exception {
        File file = new File(InstrumentationRegistry.getInstrumentation().getTargetContext().getCacheDir(), "cases.properties");
        int[] interpreted = {0};
        replay("properties-rs", (function, arguments) -> {
            switch (function) {
                case "parseProperties":
                    writeText(file, arguments.getString(0));
                    Properties properties = SharedProperties.getPropertiesFromFile(null, file, null);
                    // The class logs the error and returns null.
                    if (properties == null) throw new IllegalArgumentException("Malformed \\uxxxx encoding.");
                    JSONArray entries = new JSONArray();
                    for (String key : new TreeSet<>(properties.stringPropertyNames()))
                        entries.put(key).put(properties.getProperty(key));
                    return entries;
                case "nightModeForBlackUi":
                    String mode = SettingsJni.nightModeForBlackUi(arguments.getString(0), arguments.getBoolean(1));
                    return mode == null ? JSONObject.NULL : mode;
                case "interpretProperty":
                    String key = arguments.getString(0);
                    String value = arguments.isNull(1) ? null : arguments.getString(1);
                    String lowerCase = arguments.isNull(2) ? null : arguments.getString(2);
                    if (!isConsistent(arguments, value)) return SKIPPED;
                    interpreted[0]++;
                    return new JSONArray(SettingsJni.interpretProperty(key, value, lowerCase, arguments.getString(5)));
                default:
                    throw new AssertionError(function);
            }
        });
        assertTrue(file.delete());
        assertTrue("Only " + interpreted[0] + " values compared", interpreted[0] > 450);
    }

    private static void writeText(File file, String text) throws IOException {
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
        }
    }

    /**
     * Whether the recorded numbers and directory are what the library finds out from the value.
     * rust-anything also generates arguments that do not belong together.
     */
    private static boolean isConsistent(JSONArray arguments, String value) throws Exception {
        boolean directory = arguments.getString(0).equals("default-working-directory")
            && value != null && new File(value).isDirectory() && new File(value).canRead();
        if (arguments.getBoolean(6) != directory && arguments.getString(0).equals("default-working-directory")) return false;

        int first = DataUtils.getIntFromString(value, 1), second = DataUtils.getIntFromString(value, 2);
        if (arguments.isNull(3) ? first == second : first != second || first != arguments.getInt(3)) return false;
        float firstFloat = DataUtils.getFloatFromString(value, 1), secondFloat = DataUtils.getFloatFromString(value, 2);
        boolean isFloat = Float.compare(firstFloat, secondFloat) == 0;
        if (arguments.isNull(4)) return !isFloat;
        return isFloat && Float.compare(firstFloat, floatArgument(arguments.get(4))) == 0;
    }

    @Test
    public void preferences() throws Exception {
        replay("preferences-rs", (function, arguments) -> function.equals("changedFontSize")
            ? SettingsJni.changedFontSize(arguments.getInt(0), arguments.getBoolean(1), arguments.getInt(2), arguments.getInt(3))
            : new JSONArray(SettingsJni.defaultFontSizes(floatArgument(arguments.get(0)))));
    }

    @Test
    public void messages() throws Exception {
        replay("messages-rs", (function, arguments) -> {
            switch (function) {
                case "maxConsecutiveBackticks":
                    return MarkdownUtils.getMaxConsecutiveBackTicksCount(arguments.getString(0));
                case "markdownCode":
                    return MarkdownUtils.getMarkdownCodeForString(arguments.getString(0), arguments.getBoolean(1));
                case "markdownLink":
                    return MarkdownUtils.getLinkMarkdownString(arguments.getString(0), arguments.getString(1));
                case "stackTraces":
                    return Logger.getStackTracesString(arguments.getString(0), strings(arguments.getJSONArray(1)));
                case "stackTracesMarkdown":
                    return Logger.getStackTracesMarkdownString(arguments.getString(0), strings(arguments.getJSONArray(1)));
                case "errorLog":
                    return MessagesJni.errorLog(arguments.getString(0), arguments.getInt(1), optString(arguments, 2), strings(arguments.getJSONArray(3)));
                case "minimalErrorLog":
                    return MessagesJni.minimalErrorLog(arguments.getString(0), arguments.getInt(1), optString(arguments, 2));
                case "errorMarkdown":
                    return MessagesJni.errorMarkdown(arguments.getString(0), arguments.getInt(1), optString(arguments, 2), strings(arguments.getJSONArray(3)));
                case "logPartEnds":
                    return new JSONArray(MessagesJni.logPartEnds(arguments.getString(0), arguments.getInt(1)));
                default:
                    throw new AssertionError(function);
            }
        });
    }

    @Test
    public void layoutLogic() throws Exception {
        replay("layout-logic-rs", (function, arguments) -> {
            if (function.equals("fullScreenHeight"))
                return InterfaceJni.fullScreenHeight(arguments.getInt(0), arguments.getInt(1), arguments.getInt(2));
            return new JSONArray(InterfaceJni.bottomMargin(arguments.getInt(0), arguments.getInt(1), arguments.getInt(2),
                arguments.getInt(3), arguments.getInt(4), arguments.getInt(5), arguments.getInt(6),
                Long.parseLong(arguments.getString(7)), Long.parseLong(arguments.getString(8))));
        });
    }

    @Test
    public void systemProperties() throws Exception {
        replay("system-properties-rs", (function, arguments) ->
            new JSONArray(AppJni.systemProperties(arguments.getString(0))));

        // What getprop prints on this device, against the regular expression used before
        String output;
        try (InputStream stream = Runtime.getRuntime().exec("/system/bin/getprop").getInputStream()) {
            output = IOUtils.toString(stream, StandardCharsets.UTF_8);
        }
        List<String> expected = new ArrayList<>();
        Pattern pattern = Pattern.compile("^\\[([^]]+)]: \\[(.+)]$");
        for (String line : output.split("\n")) {
            Matcher matcher = pattern.matcher(line);
            if (matcher.matches()) {
                expected.add(matcher.group(1));
                expected.add(matcher.group(2));
            }
        }
        assertTrue(expected.size() > 100);
        assertEquals(expected, Arrays.asList(AppJni.systemProperties(output)));
        assertEquals(String.valueOf(Build.VERSION.SDK_INT),
            AndroidUtils.getSystemProperties().getProperty("ro.build.version.sdk"));
    }

    private static String optString(JSONArray arguments, int index) throws Exception {
        // A missing value is recorded as {"$undefined": true}.
        return arguments.isNull(index) || arguments.get(index) instanceof JSONObject ? null : arguments.getString(index);
    }

    private static String[] strings(JSONArray recorded) throws Exception {
        String[] strings = new String[recorded.length()];
        for (int i = 0; i < strings.length; i++) strings[i] = recorded.getString(i);
        return strings;
    }

    /** NaN, the infinities and negative zero are recorded as {@code {"$num": "NaN"}}. */
    private static float floatArgument(Object recorded) throws Exception {
        if (recorded instanceof JSONObject) return Float.parseFloat(((JSONObject) recorded).getString("$num"));
        return ((Number) recorded).floatValue();
    }

    /** The recording holds floats as JSON numbers; {@code org.json} prints whole ones as integers. */
    private static Object recordedFloat(float value) throws Exception {
        if (value == 0 && 1 / value < 0) return new JSONObject().put("$num", "-0");
        if (Float.isNaN(value) || Float.isInfinite(value)) return new JSONObject().put("$num", String.valueOf(value));
        return new JSONArray("[" + (double) value + "]").get(0);
    }

}
