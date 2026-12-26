package reference;

/** Decisions of {@code TermuxService} before the port to Rust. Do not change them. */
public final class ServiceLogicReference {

    /** From {@code buildNotification()}. */
    public static String notificationText(int sessionCount, int taskCount, boolean wakeLockHeld) {
        String notificationText = sessionCount + " session" + (sessionCount == 1 ? "" : "s");
        if (taskCount > 0) {
            notificationText += ", " + taskCount + " task" + (taskCount == 1 ? "" : "s");
        }
        if (wakeLockHeld) notificationText += " (wake lock held)";
        return notificationText;
    }

    /**
     * From {@code handleSessionAction()}, with a number for each call: 1 stores the session as the
     * current one, 2 switches to it, 4 opens the activity and 8 reports an invalid action.
     */
    public static int sessionAction(int sessionAction, int sessionCount) {
        int calls = 0;
        switch (sessionAction) {
            case 0:
                calls |= 1;
                calls |= 2;
                calls |= 4;
                break;
            case 1:
                if (sessionCount == 1)
                    calls |= 1;
                calls |= 4;
                break;
            case 2:
                calls |= 1;
                calls |= 2;
                break;
            case 3:
                if (sessionCount == 1)
                    calls |= 1;
                break;
            default:
                calls |= 8;
                calls |= sessionAction(0, sessionCount);
                break;
        }
        return calls;
    }

    /**
     * From {@code processShellCreateMode()}: 0 always creates a shell, 1 only if none has the
     * name, 2 is a missing name and 3 an unknown mode.
     */
    public static int shellCreateMode(String shellCreateMode, String shellName) {
        if ("always".equals(shellCreateMode))
            return 0;
        else if ("no-shell-with-name".equals(shellCreateMode))
            if (shellName.isEmpty()) {
                return 2;
            } else {
                return 1;
            }
        else {
            return 3;
        }
    }

}
