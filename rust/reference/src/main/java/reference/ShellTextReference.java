package reference;

/** The Java versions of the functions on shell commands and their results that the Rust port replaced. */
public final class ShellTextReference {

    /** {@code ShellEnvironmentUtils.isValidEnvironmentVariableName()} */
    public static boolean isVariableName(String name) {
        return !name.contains("\0") && name.matches("[a-zA-Z_][a-zA-Z0-9_]*");
    }

    /** {@code ShellEnvironmentUtils.convertEnvironmentToDotEnvFile()} for one variable */
    public static String dotEnvLine(String name, String value, boolean escaped) {
        StringBuilder environment = new StringBuilder();
        environment.append("export ").append(name).append("=\"")
            .append(escaped ? value : value.replaceAll("([\"`\\\\$])", "\\\\$1"))
            .append("\"\n");
        return environment.toString();
    }

    /**
     * {@code TermuxShellUtils.setupShellCommandArguments()}: the name of the interpreter for the
     * bytes at the start of a file, empty if the file runs by itself
     */
    public static String interpreterName(int[] header) {
        byte[] buffer = new byte[256];
        int bytesRead = Math.min(header.length, buffer.length);
        for (int i = 0; i < bytesRead; i++) buffer[i] = (byte) header[i];

        String interpreter = "";
        if (bytesRead > 4) {
            if (buffer[0] == 0x7F && buffer[1] == 'E' && buffer[2] == 'L' && buffer[3] == 'F') {
                // Elf file, do nothing.
            } else if (buffer[0] == '#' && buffer[1] == '!') {
                // Try to parse shebang.
                StringBuilder builder = new StringBuilder();
                for (int i = 2; i < bytesRead; i++) {
                    char c = (char) buffer[i];
                    if (c == ' ' || c == '\n') {
                        if (builder.length() == 0) {
                            // Skip whitespace after shebang.
                        } else {
                            // End of shebang.
                            String shebangExecutable = builder.toString();
                            if (shebangExecutable.startsWith("/usr") || shebangExecutable.startsWith("/bin")) {
                                String[] parts = shebangExecutable.split("/");
                                interpreter = parts[parts.length - 1];
                            }
                            break;
                        }
                    } else {
                        builder.append(c);
                    }
                }
            } else {
                // No shebang and no ELF, use standard shell.
                interpreter = "sh";
            }
        }
        return interpreter;
    }

    /** {@code DataUtils.getTruncatedCommandOutput()} as UTF-16 units, since it can cut a character in half */
    public static int[] truncate(String text, int maxLength, boolean fromEnd, boolean onNewline, boolean addPrefix) {
        return getTruncatedCommandOutput(text, maxLength, fromEnd, onNewline, addPrefix).chars().toArray();
    }

    private static String getTruncatedCommandOutput(String text, int maxLength, boolean fromEnd, boolean onNewline, boolean addPrefix) {
        String prefix = "(truncated) ";

        if (addPrefix)
            maxLength = maxLength - prefix.length();

        if (maxLength < 0 || text.length() < maxLength) return text;

        if (fromEnd) {
            text = text.substring(0, maxLength);
        } else {
            int cutOffIndex = text.length() - maxLength;

            if (onNewline) {
                int nextNewlineIndex = text.indexOf('\n', cutOffIndex);
                if (nextNewlineIndex != -1 && nextNewlineIndex != text.length() - 1) {
                    cutOffIndex = nextNewlineIndex + 1;
                }
            }
            text = text.substring(cutOffIndex);
        }

        if (addPrefix)
            text = prefix + text;

        return text;
    }

    /** {@code RESULT_SENDER.FORMAT_FAILED_ERR__ERRMSG__STDOUT__STDERR__EXIT_CODE} */
    public static String failedResult(String err, String errmsg, String stdout, String stderr, String exitCode) {
        return String.format("err=%1$s%n%n%n%nerrmsg=%n%2$s%n%n%n%nstdout=%n%3$s%n%n%n%nstderr=%n%4$s%n%n%n%nexit_code=%5$s%n",
            err, errmsg, stdout, stderr, exitCode);
    }

    /** {@code RESULT_SENDER.FORMAT_SUCCESS_STDOUT__STDERR__EXIT_CODE} */
    public static String fullResult(String stdout, String stderr, String exitCode) {
        return String.format("stdout=%n%1$s%n%n%n%nstderr=%n%2$s%n%n%n%nexit_code=%3$s%n", stdout, stderr, exitCode);
    }

    /** {@code RESULT_SENDER.FORMAT_SUCCESS_STDOUT__EXIT_CODE} */
    public static String stdoutResult(String stdout, String exitCode) {
        return String.format("%1$s%n%n%n%nexit_code=%2$s%n", stdout, exitCode);
    }
}
