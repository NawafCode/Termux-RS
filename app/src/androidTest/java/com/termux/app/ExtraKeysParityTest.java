package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.google.android.material.button.MaterialButton;
import com.termux.app.activities.HelpActivity;
import com.termux.app.original.OriginalExtraKeysView;
import com.termux.shared.termux.extrakeys.ExtraKeyButton;
import com.termux.shared.termux.extrakeys.ExtraKeysConstants;
import com.termux.shared.termux.extrakeys.ExtraKeysInfo;
import com.termux.shared.termux.extrakeys.ExtraKeysView;
import com.termux.shared.termux.extrakeys.SpecialButton;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.lang.reflect.Field;
import java.util.Random;

/** Sends the same touches to {@link ExtraKeysView} and its Java original. */
@RunWith(AndroidJUnit4.class)
public class ExtraKeysParityTest {

    private static final String KEYS = "[['ESC', {key: '-', popup: '|'}, 'UP', {macro: 'CTRL f BKSP', popup: 'CTRL'}],"
        + "['CTRL', 'ALT', {key: 'SHIFT', popup: {macro: 'ALT x'}}, 'FN']]";
    private static final SpecialButton[] SPECIAL = {SpecialButton.CTRL, SpecialButton.ALT, SpecialButton.SHIFT, SpecialButton.FN};

    @Test
    public void randomTouches() {
        Instrumentation instrumentation = InstrumentationRegistry.getInstrumentation();
        Activity activity = instrumentation.startActivitySync(
            new Intent(instrumentation.getTargetContext(), HelpActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        StringBuilder expected = new StringBuilder(), actual = new StringBuilder();
        ExtraKeysView[] rust = new ExtraKeysView[1];
        OriginalExtraKeysView[] java = new OriginalExtraKeysView[1];
        try {
            instrumentation.runOnMainSync(() -> {
                rust[0] = new ExtraKeysView(activity, null);
                java[0] = new OriginalExtraKeysView(activity, null);
                rust[0].setExtraKeysViewClient(new ExtraKeysView.IExtraKeysView() {
                    @Override public void onExtraKeyButtonClick(View view, ExtraKeyButton info, MaterialButton button) {
                        actual.append(info.getKey()).append(info.isMacro()).append(';');
                    }
                    @Override public boolean performExtraKeyButtonHapticFeedback(View view, ExtraKeyButton info, MaterialButton button) { return true; }
                });
                java[0].setExtraKeysViewClient(new OriginalExtraKeysView.IExtraKeysView() {
                    @Override public void onExtraKeyButtonClick(View view, ExtraKeyButton info, MaterialButton button) {
                        expected.append(info.getKey()).append(info.isMacro()).append(';');
                    }
                    @Override public boolean performExtraKeyButtonHapticFeedback(View view, ExtraKeyButton info, MaterialButton button) { return true; }
                });
                for (int timeout : new int[]{0, 199, 200, 3001, 3000}) {
                    rust[0].setLongPressTimeout(timeout);
                    java[0].setLongPressTimeout(timeout);
                    assertEquals(java[0].getLongPressTimeout(), rust[0].getLongPressTimeout());
                }
                for (int delay : new int[]{100, 3, 50, 9000, 60, 70}) {
                    rust[0].setLongPressRepeatDelay(delay);
                    java[0].setLongPressRepeatDelay(delay);
                    assertEquals(java[0].getLongPressRepeatDelay(), rust[0].getLongPressRepeatDelay());
                }
                try {
                    ExtraKeysInfo info = new ExtraKeysInfo(KEYS, "default", ExtraKeysConstants.CONTROL_CHARS_ALIASES);
                    rust[0].reload(info, 40);
                    java[0].reload(info, 40);
                } catch (Exception e) {
                    throw new AssertionError(e);
                }
                LinearLayout layout = new LinearLayout(activity);
                layout.setOrientation(LinearLayout.VERTICAL);
                layout.addView(rust[0], new ViewGroup.LayoutParams(800, 200));
                layout.addView(java[0], new ViewGroup.LayoutParams(800, 200));
                activity.setContentView(layout);
            });
            instrumentation.waitForIdleSync();

            Random random = new Random(1);
            for (int round = 0; round < 40; round++) {
                instrumentation.runOnMainSync(() -> {
                    for (int touch = 0; touch < 25; touch++) touchBoth(random, rust[0], java[0], expected, actual);
                });
            }
            assertTrue("Nothing was pressed", expected.length() > 1000);
        } finally {
            instrumentation.runOnMainSync(activity::finish);
        }
    }

    /** Presses one key, with moves, a long press or a second finger in between. */
    private static void touchBoth(Random random, ExtraKeysView rust, OriginalExtraKeysView java, StringBuilder expected, StringBuilder actual) {
        int key = random.nextInt(rust.getChildCount());
        StringBuilder steps = new StringBuilder("key " + key);
        int moves = random.nextInt(4);
        for (int step = 0; step < moves + 2; step++) {
            int action = step == 0 ? MotionEvent.ACTION_DOWN : MotionEvent.ACTION_MOVE;
            if (step == moves + 1) action = random.nextInt(8) == 0 ? MotionEvent.ACTION_CANCEL : MotionEvent.ACTION_UP;
            float y = new float[]{-30, -1, 0, 1, 20}[random.nextInt(5)];
            steps.append(", ").append(action).append(" at ").append(y);
            for (View button : new View[]{rust.getChildAt(key), java.getChildAt(key)}) {
                MotionEvent event = MotionEvent.obtain(1, 1, action, 5, y, 0);
                button.dispatchTouchEvent(event);
                event.recycle();
            }
            if (step == 0 && random.nextInt(4) == 0) {
                steps.append(", held");
                assertEquals(hold(java), hold(rust));
            }
            compare(steps.toString(), rust, java, expected, actual);
        }
        if (random.nextInt(2) == 0) {
            SpecialButton button = SPECIAL[random.nextInt(4)];
            boolean useUp = random.nextInt(4) != 0;
            steps.append(", read ").append(button).append(' ').append(useUp);
            assertEquals(steps.toString(), java.readSpecialButton(button, useUp), rust.readSpecialButton(button, useUp));
            compare(steps.toString(), rust, java, expected, actual);
        }
    }

    private static void compare(String steps, ExtraKeysView rust, OriginalExtraKeysView java, StringBuilder expected, StringBuilder actual) {
        assertEquals(steps, expected.toString(), actual.toString());
        assertEquals(steps, get(java, "mPopupWindow") != null, get(rust, "mPopupWindow") != null);
        assertEquals(steps, get(java, "mLongPressCount"), get(rust, "mLongPressCount"));
        assertEquals(steps, get(java, "mScheduledExecutor") != null, get(rust, "mScheduledExecutor") != null);
        assertEquals(steps, get(java, "mSpecialButtonsLongHoldRunnable") != null, get(rust, "mSpecialButtonsLongHoldRunnable") != null);
        for (SpecialButton button : SPECIAL) {
            for (String field : new String[]{"isCreated", "isActive", "isLocked"}) {
                assertEquals(steps + ": " + button + " " + field,
                    get(java.getSpecialButtons().get(button), field), get(rust.getSpecialButtons().get(button), field));
            }
        }
        for (int i = 0; i < rust.getChildCount(); i++) {
            MaterialButton a = (MaterialButton) java.getChildAt(i), b = (MaterialButton) rust.getChildAt(i);
            assertEquals(steps, a.getCurrentTextColor(), b.getCurrentTextColor());
            assertEquals(steps, String.valueOf(a.getBackgroundTintList()), String.valueOf(b.getBackgroundTintList()));
        }
    }

    /** Runs the timer of a special button now. Returns whether there is one. */
    private static boolean hold(Object view) {
        Runnable runnable = (Runnable) get(view, "mSpecialButtonsLongHoldRunnable");
        if (runnable != null) runnable.run();
        return runnable != null;
    }

    private static Object get(Object object, String name) {
        try {
            Field field = object.getClass().getDeclaredField(name);
            field.setAccessible(true);
            return field.get(object);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

}
