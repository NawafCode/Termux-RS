package reference;

import java.util.LinkedHashSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The Java code that {@code rust/find-urls-rs} was recorded from, when it was part of {@code TermuxUrlUtils}. */
public final class FindUrlsReference {

    /** The URL schemes accepted by {@code TermuxUrlUtils.getUrlMatchRegex()}. */
    private static final String[] SCHEMES = {
        "dav", "dict", "dns", "file", "finger", "ftp", "ftps", "git", "gemini", "gopher", "http",
        "https", "imap", "imaps", "irc", "irc6", "ircs", "ipfs", "ipns", "ldap", "ldaps", "pop3",
        "pop3s", "redis", "rediss", "rsync", "rtsp", "rtsps", "rtspu", "sftp", "smb", "smbs",
        "smtp", "smtps", "svn", "svn+ssh", "tcp", "telnet", "tftp", "udp", "vnc", "ws", "wss"
    };

    /**
     * Finds the same URLs as {@code TermuxUrlUtils.getUrlMatchRegex()} does on Android, in order of appearance.
     *
     * The pattern spells out what Android's regex engine (ICU) takes for white space, digits and
     * letter case, because the engine of a desktop JVM reads {@code \s}, {@code \d} and
     * {@link Pattern#CASE_INSENSITIVE} as ASCII only.
     *
     * This is the reference that the Rust port is recorded from and compared with.
     */
    public static LinkedHashSet<String> findUrls(String text) {
        LinkedHashSet<String> urls = new LinkedHashSet<>();
        Matcher matcher = URL_PATTERN.matcher(text);
        while (matcher.find()) urls.add(matcher.group());
        return urls;
    }

    private static final Pattern URL_PATTERN = Pattern.compile(buildUrlPattern());

    private static String buildUrlPattern() {
        StringBuilder regex = new StringBuilder("(?:");
        for (int i = 0; i < SCHEMES.length; i++) {
            if (i > 0) regex.append('|');
            for (char c : SCHEMES[i].toCharArray()) {
                regex.append('[').append(c);
                if (c >= 'a' && c <= 'z') regex.append((char) (c - 'a' + 'A'));
                if (c == 's') regex.append("\\u017f"); // Long s.
                if (c == 'k') regex.append("\\u212a"); // Kelvin sign.
                regex.append(']');
            }
        }
        regex.append(")://");

        String notSpace = "[^\\t-\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]";
        String letter = "[a-zA-Z\\u00a1-\\uffff0-9]";
        String label = "(?:" + letter + "-*)*" + letter + "+";
        String octet = "(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)";
        String path = "[a-zA-Z\\u017f\\u212a0-9:@%\\-._~!$&()*+,;=?/]*";

        regex.append("(?:").append(notSpace).append("+(?::").append(notSpace).append("*)?@)?"); // User and password.
        regex.append("(?:(?:").append(octet).append("\\.){3}").append(octet); // IP address.
        regex.append('|').append(label).append("(?:(?:\\.").append(label).append(")*") // Host name or domain,
            .append("\\.(?:").append(letter).append("-*)+").append(letter).append("+)?"); // whose last label has two characters or more.
        regex.append("|/").append(label).append(')'); // Just a path, as in 'file:///etc'.
        regex.append("(?::\\p{Nd}{1,5})?(?:/").append(path).append(")?(?:#").append(path).append(")?");

        return regex.toString();
    }

}
