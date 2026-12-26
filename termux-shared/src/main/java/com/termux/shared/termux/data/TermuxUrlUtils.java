package com.termux.shared.termux.data;

import java.util.Arrays;
import java.util.LinkedHashSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public class TermuxUrlUtils {

    public static Pattern URL_MATCH_REGEX;

    public static Pattern getUrlMatchRegex() {
        if (URL_MATCH_REGEX != null) return URL_MATCH_REGEX;

        StringBuilder regex_sb = new StringBuilder();

        regex_sb.append("(");                       // Begin first matching group.
        regex_sb.append("(?:");                     // Begin scheme group.
        regex_sb.append("dav|");                    // The DAV proto.
        regex_sb.append("dict|");                   // The DICT proto.
        regex_sb.append("dns|");                    // The DNS proto.
        regex_sb.append("file|");                   // File path.
        regex_sb.append("finger|");                 // The Finger proto.
        regex_sb.append("ftp(?:s?)|");              // The FTP proto.
        regex_sb.append("git|");                    // The Git proto.
        regex_sb.append("gemini|");                 // The Gemini proto.
        regex_sb.append("gopher|");                 // The Gopher proto.
        regex_sb.append("http(?:s?)|");             // The HTTP proto.
        regex_sb.append("imap(?:s?)|");             // The IMAP proto.
        regex_sb.append("irc(?:[6s]?)|");           // The IRC proto.
        regex_sb.append("ip[fn]s|");                // The IPFS proto.
        regex_sb.append("ldap(?:s?)|");             // The LDAP proto.
        regex_sb.append("pop3(?:s?)|");             // The POP3 proto.
        regex_sb.append("redis(?:s?)|");            // The Redis proto.
        regex_sb.append("rsync|");                  // The Rsync proto.
        regex_sb.append("rtsp(?:[su]?)|");          // The RTSP proto.
        regex_sb.append("sftp|");                   // The SFTP proto.
        regex_sb.append("smb(?:s?)|");              // The SAMBA proto.
        regex_sb.append("smtp(?:s?)|");             // The SMTP proto.
        regex_sb.append("svn(?:(?:\\+ssh)?)|");     // The Subversion proto.
        regex_sb.append("tcp|");                    // The TCP proto.
        regex_sb.append("telnet|");                 // The Telnet proto.
        regex_sb.append("tftp|");                   // The TFTP proto.
        regex_sb.append("udp|");                    // The UDP proto.
        regex_sb.append("vnc|");                    // The VNC proto.
        regex_sb.append("ws(?:s?)");                // The Websocket proto.
        regex_sb.append(")://");                    // End scheme group.
        regex_sb.append(")");                       // End first matching group.


        // Begin second matching group.
        regex_sb.append("(");

        // User name and/or password in format 'user:pass@'.
        regex_sb.append("(?:\\S+(?::\\S*)?@)?");

        // Begin host group.
        regex_sb.append("(?:");

        // IP address (from http://www.regular-expressions.info/examples.html).
        regex_sb.append("(?:(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\\.){3}(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)|");

        // Host name or domain.
        regex_sb.append("(?:(?:[a-z\\u00a1-\\uffff0-9]-*)*[a-z\\u00a1-\\uffff0-9]+)(?:(?:\\.(?:[a-z\\u00a1-\\uffff0-9]-*)*[a-z\\u00a1-\\uffff0-9]+)*(?:\\.(?:[a-z\\u00a1-\\uffff0-9]-*){1,}[a-z\\u00a1-\\uffff0-9]{1,}))?|");

        // Just path. Used in case of 'file://' scheme.
        regex_sb.append("/(?:(?:[a-z\\u00a1-\\uffff0-9]-*)*[a-z\\u00a1-\\uffff0-9]+)");

        // End host group.
        regex_sb.append(")");

        // Port number.
        regex_sb.append("(?::\\d{1,5})?");

        // Resource path with optional query string.
        regex_sb.append("(?:/[a-zA-Z0-9:@%\\-._~!$&()*+,;=?/]*)?");

        // Fragment.
        regex_sb.append("(?:#[a-zA-Z0-9:@%\\-._~!$&()*+,;=?/]*)?");

        // End second matching group.
        regex_sb.append(")");

        URL_MATCH_REGEX = Pattern.compile(
            regex_sb.toString(),
            Pattern.CASE_INSENSITIVE | Pattern.MULTILINE | Pattern.DOTALL);

        return URL_MATCH_REGEX;
    }

    public static LinkedHashSet<CharSequence> extractUrls(String text) {
        if (URL_MATCH_REGEX == null) {
            return new LinkedHashSet<>(Native.LOADED ? Arrays.asList(findUrlsNative(text)) : findUrls(text));
        }

        // Somebody asked for the public pattern and may have replaced it.
        LinkedHashSet<CharSequence> urlSet = new LinkedHashSet<>();
        Matcher matcher = URL_MATCH_REGEX.matcher(text);

        while (matcher.find()) {
            int matchStart = matcher.start(1);
            int matchEnd = matcher.end();
            String url = text.substring(matchStart, matchEnd);
            urlSet.add(url);
        }

        return urlSet;
    }



    /** Loads the Rust library on first use. It does not exist for a desktop JVM running unit tests. */
    private static final class Native {
        static final boolean LOADED = load();

        private static boolean load() {
            try {
                System.loadLibrary("termux");
                return true;
            } catch (UnsatisfiedLinkError e) {
                return false;
            }
        }
    }

    /** The Rust port of {@link #findUrls(String)} (rust/find-urls-rs), which never backtracks. */
    private static native String[] findUrlsNative(String text);

    /** The URL schemes accepted by {@link #getUrlMatchRegex()}. */
    private static final String[] SCHEMES = {
        "dav", "dict", "dns", "file", "finger", "ftp", "ftps", "git", "gemini", "gopher", "http",
        "https", "imap", "imaps", "irc", "irc6", "ircs", "ipfs", "ipns", "ldap", "ldaps", "pop3",
        "pop3s", "redis", "rediss", "rsync", "rtsp", "rtsps", "rtspu", "sftp", "smb", "smbs",
        "smtp", "smtps", "svn", "svn+ssh", "tcp", "telnet", "tftp", "udp", "vnc", "ws", "wss"
    };

    /**
     * Finds the same URLs as {@link #getUrlMatchRegex()} does on Android, in order of appearance.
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
