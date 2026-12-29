package com.termux.terminal;

import java.util.Map;
import java.util.Properties;

/**
 * Color scheme for a terminal with default colors, which may be overridden (and then reset) from the shell using
 * Operating System Control (OSC) sequences.
 *
 * @see TerminalColors
 */
public final class TerminalColorScheme {

    public final int[] mDefaultColors = new int[TextStyle.NUM_INDEXED_COLORS];

    public TerminalColorScheme() {
        JNI.updateColorScheme(new String[0], mDefaultColors);
    }

    /**
     * Set the default colors, and then those of {@code props}.
     *
     * @throws IllegalArgumentException if an entry is not a color. The colors before it are set.
     */
    public void updateWith(Properties props) {
        String[] entries = new String[props.size() * 2];
        int i = 0;
        for (Map.Entry<Object, Object> entry : props.entrySet()) {
            entries[i++] = (String) entry.getKey();
            entries[i++] = (String) entry.getValue();
        }
        JNI.updateColorScheme(entries, mDefaultColors);
    }

    /**
     * If the "cursor" color is not set by user, we need to decide on the appropriate color that will
     * be visible on the current terminal background. White will not be visible on light backgrounds
     * and black won't be visible on dark backgrounds. So we find the perceived brightness of the
     * background color and if its below the threshold (too dark), we use white cursor and if its
     * above (too bright), we use black cursor.
     */
    public void setCursorColorForBackground() {
        mDefaultColors[TextStyle.COLOR_INDEX_CURSOR] = JNI.cursorColor(
            mDefaultColors[TextStyle.COLOR_INDEX_BACKGROUND], mDefaultColors[TextStyle.COLOR_INDEX_CURSOR]);
    }

}
