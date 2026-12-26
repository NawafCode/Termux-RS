package reference;

import java.io.IOException;
import java.io.StringReader;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.Properties;
import java.util.TreeSet;

/**
 * The Java versions of the parts of {@code SharedProperties} and
 * {@code TermuxSharedProperties} that the Rust port replaced.
 *
 * Values and log messages are returned as text, since neither an {@code Object}
 * nor the logger can cross the bridge.
 */
public final class PropertiesReference {

    private static final String DEFAULT_EXTRA_KEYS = "[['ESC','/',{key: '-', popup: '|'},'HOME','UP','END','PGUP'], ['TAB','CTRL','ALT','LEFT','DOWN','RIGHT','PGDN']]";

    /** Returns the keys, sorted, each followed by its value. */
    public static List<String> parseProperties(String text) throws IOException {
        Properties properties = new Properties();
        properties.load(new StringReader(text));
        List<String> result = new ArrayList<>();
        for (String key : new TreeSet<>(properties.stringPropertyNames())) {
            result.add(key);
            result.add(properties.getProperty(key));
        }
        return result;
    }

    /** Returns the night mode that replaces the deprecated {@code use-black-ui}, if any. */
    public static Optional<String> nightModeForBlackUi(String lowerCase, boolean nightModeSet) {
        if (!nightModeSet && (lowerCase.equals("true") || lowerCase.equals("false"))) return Optional.of(lowerCase);
        return Optional.empty();
    }

    /**
     * Returns the type of the internal value, the value, and the message to log if there is one.
     * The type {@code input} stands for {@code value} itself, which may be null.
     *
     * @param lowerCase {@code value.toLowerCase()}, which depends on the locale.
     * @param intValue {@code value} as {@code Integer.parseInt()} reads it, if it is valid.
     * @param floatValue {@code value} as {@code Float.parseFloat()} reads it, if it is valid.
     * @param usableDirectory If {@code value} is the path of a readable directory.
     */
    public static List<String> interpretProperty(String key, Optional<String> value, Optional<String> lowerCase,
                                                 Optional<Integer> intValue, Optional<Double> floatValue,
                                                 String home, boolean usableDirectory) {
        List<String> log = new ArrayList<>();
        List<String> result = new ArrayList<>(interpret(key, value.orElse(null), lowerCase.orElse(null),
            intValue, floatValue, home, usableDirectory, log));
        result.addAll(log);
        return result;
    }

    private static List<String> interpret(String key, String value, String lower, Optional<Integer> intValue, Optional<Double> floatValue,
                                          String home, boolean usableDirectory, List<String> log) {
        switch (key) {
            case "bell-character":
                return list("int", inMap(key, lower, log, "vibrate", "1", "beep", "2", "ignore", "3"));
            case "delete-tmpdir-files-older-than-x-days-on-exit":
                return list("int", inRange(key, intValue.orElse(3), 3, -1, 100000, log));
            case "terminal-cursor-blink-rate":
                return list("int", inRange(key, intValue.orElse(0), 0, 100, 2000, log));
            case "terminal-cursor-style":
                return list("int", inMap(key, lower, log, "block", "0", "underline", "1", "bar", "2"));
            case "terminal-margin-horizontal":
                return list("int", inRange(key, intValue.orElse(3), 3, 0, 100, log));
            case "terminal-margin-vertical":
                return list("int", inRange(key, intValue.orElse(0), 0, 0, 100, log));
            case "terminal-transcript-rows":
                return list("int", inRange(key, intValue.orElse(2000), 2000, 100, 50000, log));

            case "terminal-toolbar-height":
                return list("float", inRange(key, floatValue.orElse(1.0).floatValue(), 1, 0.4f, 3, log));

            case "shortcut.create-session":
            case "shortcut.next-session":
            case "shortcut.previous-session":
            case "shortcut.rename-session":
                Integer codePoint = getCodePointForSessionShortcuts(key, lower, log);
                return codePoint == null ? list("null", "") : list("int", String.valueOf(codePoint));

            case "back-key":
                return list("string", inMap(key, lower, log, "back", "back", "escape", "escape"));
            case "default-working-directory":
                if (value == null || value.isEmpty()) return list("string", home);
                if (!usableDirectory) {
                    log.add("The path \"" + value + "\" for the key \"" + key + "\" does not exist, is not a directory or is not readable. Using default value \"" + home + "\" instead.");
                    return list("string", home);
                }
                return list("input", "");
            case "extra-keys":
                return value == null || value.isEmpty() ? list("string", DEFAULT_EXTRA_KEYS) : list("input", "");
            case "extra-keys-style":
                return value == null || value.isEmpty() ? list("string", "default") : list("input", "");
            case "night-mode":
                return list("string", inMap(key, lower, log, "system", "system", "true", "true", "false", "false"));
            case "soft-keyboard-toggle-behaviour":
                return list("string", inMap(key, lower, log, "show/hide", "show/hide", "enable/disable", "enable/disable"));
            case "volume-keys":
                return list("string", inMap(key, lower, log, "virtual", "virtual", "volume", "volume"));

            case "disable-file-share-receiver":
            case "disable-file-view-receiver":
            case "disable-hardware-keyboard-shortcuts":
            case "disable-terminal-session-change-toast":
            case "enforce-char-based-input":
            case "hide-soft-keyboard-on-startup":
            case "terminal-onclick-url-open":
            case "ctrl-space-workaround":
            case "fullscreen":
            case "use-fullscreen-workaround":
            case "allow-external-apps":
                return list("boolean", inMap(key, lower, log, "false", "false", "true", "true"));
            case "extra-keys-text-all-caps":
            case "run-termux-am-socket-server":
                return list("boolean", inMap(key, lower, log, "true", "true", "false", "false"));

            default:
                return list("input", "");
        }
    }

    private static List<String> list(String type, String value) {
        List<String> list = new ArrayList<>();
        list.add(type);
        list.add(value);
        return list;
    }

    /** {@code getDefaultIfNotInMap()}. The first entry is the default. */
    private static String inMap(String key, String inputValue, List<String> log, String... entries) {
        for (int i = 0; i < entries.length; i += 2) {
            if (entries[i].equals(inputValue)) return entries[i + 1];
        }
        if (inputValue != null)
            log.add("The value \"" + inputValue + "\" for the key \"" + key + "\" is invalid. Using default value \"" + entries[0] + "\" instead.");
        return entries[1];
    }

    /** {@code getDefaultIfNotInRange()} */
    private static String inRange(String key, int value, int def, int min, int max, List<String> log) {
        if (value < min || value > max) {
            if (value != 0)
                log.add("The value \"" + value + "\" for the key \"" + key + "\" is not within the range " + min +  "-" + max +  " (inclusive). Using default value \"" + def + "\" instead.");
            return String.valueOf(def);
        } else {
            return String.valueOf(value);
        }
    }

    /** {@code getDefaultIfNotInRange()} */
    private static String inRange(String key, float value, float def, float min, float max, List<String> log) {
        if (value < min || value > max) {
            if (value != 0)
                log.add("The value \"" + value + "\" for the key \"" + key + "\" is not within the range " + min +  "-" + max +  " (inclusive). Using default value \"" + def + "\" instead.");
            return String.valueOf(def);
        } else {
            return String.valueOf(value);
        }
    }

    private static Integer getCodePointForSessionShortcuts(String key, String lower, List<String> log) {
        if (lower == null) return null;
        String[] parts = lower.trim().split("\\+");
        String input = parts.length == 2 ? parts[1].trim() : null;
        if (!(parts.length == 2 && parts[0].trim().equals("ctrl")) || input.isEmpty() || input.length() > 2) {
            log.add("Keyboard shortcut '" + key + "' is not Ctrl+<something>");
            return null;
        }

        char c = input.charAt(0);
        int codePoint = c;
        if (Character.isLowSurrogate(c)) {
            if (input.length() != 2 || Character.isHighSurrogate(input.charAt(1))) {
                log.add("Keyboard shortcut '" + key + "' is not Ctrl+<something>");
                return null;
            } else {
                codePoint = Character.toCodePoint(input.charAt(1), c);
            }
        }

        return codePoint;
    }

}
