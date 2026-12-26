package reference;

/** The Java versions of the calculations on preferences that the Rust port replaced. */
public final class PreferencesReference {

    /**
     * {@code getDefaultFontSizes()}: the default, minimum and maximum font size.
     *
     * @param dipInPixels The size of a density independent pixel.
     */
    public static int[] defaultFontSizes(float dipInPixels) {
        int[] sizes = new int[3];

        // This is a bit arbitrary and sub-optimal. We want to give a sensible default for minimum font size
        // to prevent invisible text due to zoom be mistake:
        sizes[1] = (int) (4f * dipInPixels); // min

        // http://www.google.com/design/spec/style/typography.html#typography-line-height
        int defaultFontSize = Math.round(12 * dipInPixels);
        // Make it divisible by 2 since that is the minimal adjustment step:
        if (defaultFontSize % 2 == 1) defaultFontSize--;

        sizes[0] = defaultFontSize; // default

        sizes[2] = 256; // max

        return sizes;
    }

    /** {@code changeFontSize()} */
    public static int changedFontSize(int fontSize, boolean increase, int min, int max) {
        fontSize += (increase ? 1 : -1) * 2;
        return Math.max(min, Math.min(fontSize, max));
    }

}
