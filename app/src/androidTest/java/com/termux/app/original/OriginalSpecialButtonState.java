// The Java original before the port to Rust, for ExtraKeysParityTest. Do not change it.
package com.termux.app.original;

import com.google.android.material.button.MaterialButton;

import java.util.ArrayList;
import java.util.List;

/** The {@link Class} that maintains a state of a {@link SpecialButton} */
public class OriginalSpecialButtonState {

    /** If special button has been created for the {@link OriginalExtraKeysView}. */
    boolean isCreated = false;
    /** If special button is active. */
    boolean isActive = false;
    /** If special button is locked due to long hold on it and should not be deactivated if its
     * state is read. */
    boolean isLocked = false;

    List<MaterialButton> buttons = new ArrayList<>();

    OriginalExtraKeysView mExtraKeysView;

    /**
     * Initialize a {@link OriginalSpecialButtonState} to maintain state of a {@link SpecialButton}.
     *
     * @param extraKeysView The {@link OriginalExtraKeysView} instance in which the {@link SpecialButton}
     *                      is to be registered.
     */
    public OriginalSpecialButtonState(OriginalExtraKeysView extraKeysView) {
        mExtraKeysView = extraKeysView;
    }

    /** Set {@link #isCreated}. */
    public void setIsCreated(boolean value) {
        isCreated = value;
    }

    /** Set {@link #isActive}. */
    public void setIsActive(boolean value) {
        isActive = value;
        for (MaterialButton button : buttons) {
            button.setTextColor(value ? mExtraKeysView.getButtonActiveTextColor() : mExtraKeysView.getButtonTextColor());
        }
    }

    /** Set {@link #isLocked}. */
    public void setIsLocked(boolean value) {
        isLocked = value;
    }

}
