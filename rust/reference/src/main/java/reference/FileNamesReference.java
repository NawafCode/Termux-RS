package reference;

import java.util.regex.Pattern;

/** The Java versions of the functions on file names, types and permissions that the Rust port replaced. */
public final class FileNamesReference {

    /** {@code FileUtils.normalizePath()} */
    public static String normalizePath(String path) {
        path = path.replaceAll("/+", "/");
        path = path.replaceAll("\\./", "");

        if (path.endsWith("/")) {
            path = path.replaceAll("/+$", "");
        }

        return path;
    }

    /** {@code FileUtils.sanitizeFileName()} without the change to lower case */
    public static String sanitizeFileName(String fileName, boolean sanitizeWhitespaces) {
        if (sanitizeWhitespaces)
            return fileName.replaceAll("[\\\\/:*?\"<>| \t\n]", "_");
        else
            return fileName.replaceAll("[\\\\/:*?\"<>|]", "_");
    }

    /** {@code FileUtils.isValidPermissionString()} */
    public static boolean isValidPermissionString(String string) {
        if (string.isEmpty()) return false;
        return Pattern.compile("^([r-])[w-][x-]$", 0).matcher(string).matches();
    }

    /** {@code FileTypes.convertFileTypeFlagsToNamesString()} */
    public static String fileTypeNames(int fileTypeFlags) {
        StringBuilder names = new StringBuilder();

        String[] types = {"regular", "directory", "symlink", "character", "fifo", "block", "unknown"};
        int[] values = {1, 2, 4, 16, 32, 64, 128};
        for (int i = 0; i < types.length; i++) {
            if ((fileTypeFlags & values[i]) > 0)
                names.append(types[i]).append(",");
        }

        String result = names.toString();

        if (result.endsWith(","))
            result = result.substring(0, result.lastIndexOf(","));

        return result;
    }

    /** {@code FileTypes.getFileType()} for the mode of a file */
    public static int fileTypeOfMode(int mode) {
        int type = mode & 0170000;
        if (type == 0100000) return 1; // regular
        else if (type == 0040000) return 2; // directory
        else if (type == 0120000) return 4; // symlink
        else if (type == 0140000) return 8; // socket
        else if (type == 0020000) return 16; // character
        else if (type == 0010000) return 32; // fifo
        else if (type == 0060000) return 64; // block
        else return 128; // unknown
    }

    private FileNamesReference() { }

}
