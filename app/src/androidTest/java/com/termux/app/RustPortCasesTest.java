package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.shared.data.DataUtils;
import com.termux.shared.file.filesystem.FilePermission;
import com.termux.shared.file.filesystem.FilePermissions;
import com.termux.shared.net.url.UrlUtils;
import com.termux.shared.shell.ArgumentTokenizer;
import com.termux.terminal.KeyHandler;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.EnumSet;
import java.util.List;
import java.util.Set;

/**
 * Replays what the replaced Java code answered on Android, as recorded by
 * rust-anything in {@code rust/<unit>/cases.jsonl}, through the public classes
 * and the native library that ships in the app.
 */
@RunWith(AndroidJUnit4.class)
public class RustPortCasesTest {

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
                    actual = String.valueOf(call.run(recorded.getString("fn"), recorded.getJSONArray("args")));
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
