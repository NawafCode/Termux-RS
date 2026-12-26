package reference;

/** The Java versions of the {@code UrlUtils} methods that the Rust port replaced. */
public final class UrlUtilsReference {

    public static String removeProtocol(String urlString) {
        if (urlString == null) return null;
        return urlString.replaceFirst("^(http[s]?://www\\.|http[s]?://|www\\.)","");
    }

    public static boolean areUrlsEqual(String url1, String url2) {
        if (url1 == null && url2 == null) return true;
        if (url1 == null || url2 == null) return false;
        return removeProtocol(url1).replaceAll("/+$", "").equals(removeProtocol(url2).replaceAll("/+$", ""));
    }

}
