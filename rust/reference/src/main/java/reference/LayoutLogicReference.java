package reference;

/**
 * Decisions on the space around the terminal before the port to Rust. Do not change them. Where
 * the original changes a view or a field, there is a number for each change.
 */
public final class LayoutLogicReference {

    /**
     * From {@code TermuxActivityRootView.onGlobalLayout()}, outside of multi-window mode.
     *
     * @return Returns the changes, added up, and the margin they use: 1 sets the margin now, 2 sets
     * it to 0 in the next measure pass, 4 sets it to the last margin in the next measure pass,
     * 8 and 16 store the time of the reset and of the extra reset, 32 forgets the last margin and
     * 64 stores it.
     */
    public static int[] bottomMargin(int windowLeft, int windowTop, int windowRight, int windowBottom,
                                     int viewLeft, int viewBottom, int bottomMargin,
                                     long sinceReset, long sinceExtraReset) {
        int changes = 0;
        boolean isVisible = windowLeft < windowRight && windowTop < windowBottom
            && windowLeft <= viewLeft && windowBottom >= viewBottom;
        boolean isVisibleBecauseMargin = (windowBottom == viewBottom) && bottomMargin > 0;
        boolean isVisibleBecauseExtraMargin = ((viewBottom - windowBottom) < 0);

        if (isVisible) {
            if (isVisibleBecauseMargin) {
                if (sinceReset > 40) {
                    changes += 8;
                    changes += 2;
                }
                return new int[]{changes, 0};
            }

            boolean setMargin = bottomMargin != 0;
            if (isVisibleBecauseExtraMargin) {
                if (sinceExtraReset > 40) {
                    changes += 16;
                    changes += 32;
                    setMargin = true;
                }
            }

            if (setMargin) {
                changes += 1;
            } else {
                changes += 4;
            }
            return new int[]{changes, 0};
        } else {
            int pxHidden = viewBottom - windowBottom;
            boolean setMargin = bottomMargin != pxHidden;

            if (pxHidden > 0 && bottomMargin > 0) {
                if (pxHidden != bottomMargin) {
                    pxHidden = 0;
                }
                setMargin = true;
            }

            if (pxHidden < 0) {
                pxHidden = 0;
            }

            if (setMargin) {
                changes += 1;
                changes += 64;
            }
            return new int[]{changes, pxHidden};
        }
    }

    /** From {@code FullScreenWorkAround.possiblyResizeChildOfContent()}. */
    public static int fullScreenHeight(int usableHeightSansKeyboard, int usableHeightNow, int navBarHeight) {
        int heightDifference = usableHeightSansKeyboard - usableHeightNow;
        if (heightDifference > (usableHeightSansKeyboard / 4)) {
            return (usableHeightSansKeyboard - heightDifference) + navBarHeight;
        } else {
            return usableHeightSansKeyboard;
        }
    }

}
