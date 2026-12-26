package reference;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The Java versions of the texts for errors, reports and the log that the Rust port replaced.
 * They come from {@code Error}, {@code Logger} and {@code MarkdownUtils}.
 */
public final class MessagesReference {

    private static final Pattern BACKTICKS = Pattern.compile("(`+)");

    /** {@code MarkdownUtils.getMaxConsecutiveBackTicksCount()} */
    public static int maxConsecutiveBackticks(String string) {
        int maxCount = 0;
        Matcher matcher = BACKTICKS.matcher(string);
        while (matcher.find()) {
            String match = matcher.group(1);
            int matchCount = match != null ? match.length() : 0;
            if (matchCount > maxCount)
                maxCount = matchCount;
        }
        return maxCount;
    }

    /** {@code MarkdownUtils.getMarkdownCodeForString()} */
    public static String markdownCode(String string, boolean codeBlock) {
        if (string.isEmpty()) return "";

        int maxConsecutiveBackTicksCount = maxConsecutiveBackticks(string);

        // markdown requires surrounding backticks count to be at least one more than the count
        // of consecutive ticks in the string itself
        int backticksCountToUse;
        if (codeBlock)
            backticksCountToUse = maxConsecutiveBackTicksCount + 3;
        else
            backticksCountToUse = maxConsecutiveBackTicksCount + 1;

        StringBuilder backticks = new StringBuilder();
        for (int i = 0; i < backticksCountToUse; i++) backticks.append('`');
        String backticksToUse = backticks.toString();

        if (codeBlock)
            return backticksToUse + "\n" + string + "\n" + backticksToUse;
        else {
            // add a space to any prefixed or suffixed backtick characters
            if (string.startsWith("`"))
                string = " " + string;
            if (string.endsWith("`"))
                string = string + " ";

            return backticksToUse + string + backticksToUse;
        }
    }

    /** {@code MarkdownUtils.getLinkMarkdownString()} */
    public static String markdownLink(String label, String url) {
        return "[" + label.replaceAll("]", "\\\\]") + "](" + url.replaceAll("\\)", "\\\\)") + ")";
    }

    /** {@code Logger.getStackTracesString()} */
    public static String stackTraces(String label, String[] stackTraces) {
        StringBuilder text = new StringBuilder(label);

        if (stackTraces.length == 0) {
            text.append(" -");
        } else {
            for (int i = 0; i != stackTraces.length; i++) {
                if (stackTraces.length > 1)
                    text.append("\n\nStacktrace ").append(i + 1);

                text.append("\n```\n").append(stackTraces[i]).append("\n```\n");
            }
        }

        return text.toString();
    }

    /** {@code Logger.getStackTracesMarkdownString()} */
    public static String stackTracesMarkdown(String label, String[] stackTraces) {
        StringBuilder text = new StringBuilder("### " + label);

        if (stackTraces.length == 0) {
            text.append("\n\n`-`");
        } else {
            for (int i = 0; i != stackTraces.length; i++) {
                if (stackTraces.length > 1)
                    text.append("\n\n\n#### Stacktrace ").append(i + 1);

                text.append("\n\n```\n").append(stackTraces[i]).append("\n```");
            }
        }

        text.append("\n##\n");

        return text.toString();
    }

    /** {@code Error.getErrorLogString()} */
    public static String errorLog(String type, int code, Optional<String> message, String[] stackTraces) {
        String text = "Error Code: `" + code + "`" + "\n" + typeAndMessage(type, message.orElse(null));
        if (stackTraces.length > 0)
            text += "\n" + stackTraces("StackTraces:", stackTraces);
        return text;
    }

    /** {@code Error.getMinimalErrorLogString()} */
    public static String minimalErrorLog(String type, int code, Optional<String> message) {
        return "Error Code: `" + code + "`" + typeAndMessage(type, message.orElse(null));
    }

    private static String typeAndMessage(String type, String message) {
        String label = "Error".equals(type) ? "Error Message" : "Error Message (" + type + ")";
        if (message != null)
            return label + ":\n```\n" + message + "\n```\n";
        else
            return label + ": " + "-";
    }

    /** {@code Error.getErrorMarkdownString()} */
    public static String errorMarkdown(String type, int code, Optional<String> message, String[] stackTraces) {
        String label = "Error".equals(type) ? "Error Message" : "Error Message (" + type + ")";
        String text = "**Error Code**: " + markdownCode(String.valueOf(code), false) + "  " + "\n";
        if (message.isPresent())
            text += "**" + label + "**:\n" + markdownCode(message.get(), true) + "\n";
        else
            text += "**" + label + "**: " + "-" + "\n";
        if (stackTraces.length > 0)
            text += "\n\n" + stackTracesMarkdown("StackTraces", stackTraces);
        return text;
    }

    /**
     * The loop of {@code Logger.logExtendedMessage()}: where the parts of a long message end.
     *
     * @param maxEntrySize The most characters in a part.
     */
    public static int[] logPartEnds(String message, int maxEntrySize) {
        // The original collects empty parts until the memory is full.
        if (maxEntrySize == 0) throw new IllegalArgumentException("No room for the message");

        int offset = 0;
        List<Integer> ends = new ArrayList<>();

        while (!message.isEmpty()) {
            if (message.length() > maxEntrySize) {
                int cutOffIndex = maxEntrySize;
                int nextNewlineIndex = message.lastIndexOf('\n', cutOffIndex);
                if (nextNewlineIndex != -1) {
                    cutOffIndex = nextNewlineIndex + 1;
                }
                offset += cutOffIndex;
                ends.add(offset);
                message = message.substring(cutOffIndex);
            } else {
                ends.add(offset + message.length());
                break;
            }
        }

        int[] result = new int[ends.size()];
        for (int i = 0; i < result.length; i++) result[i] = ends.get(i);
        return result;
    }

    private MessagesReference() { }

}
