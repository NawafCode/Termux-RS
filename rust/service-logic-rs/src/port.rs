//! Decisions of `TermuxService`, which keeps the calls to Android.
//!
//! The Rust port of `src/main/java/reference/ServiceLogicReference.java`.

#![forbid(unsafe_code)]

/// What to do with a new session. The values are added up.
const STORE_AS_CURRENT: i64 = 1;
const SWITCH: i64 = 2;
const OPEN_ACTIVITY: i64 = 4;
const INVALID: i64 = 8;

/// The text of the notification, such as `2 sessions, 1 task (wake lock held)`.
pub fn notification_text(
    session_count: i64,
    task_count: i64,
    wake_lock_held: bool,
) -> Result<String, String> {
    let counted = |count: i64, name: &str| {
        let plural = if count == 1 { "" } else { "s" };
        format!("{count} {name}{plural}")
    };
    let mut text = counted(session_count, "session");
    if task_count > 0 {
        text.push_str(", ");
        text.push_str(&counted(task_count, "task"));
    }
    if wake_lock_held {
        text.push_str(" (wake lock held)");
    }
    Ok(text)
}

/// What the action in the intent of a plugin means. An unknown one is like 0.
pub fn session_action(session_action: i64, session_count: i64) -> Result<i64, String> {
    // The first session is the current one, whatever the plugin wants.
    let keep = if session_count == 1 {
        STORE_AS_CURRENT
    } else {
        0
    };
    let switch = STORE_AS_CURRENT | SWITCH;
    Ok(match session_action {
        0 => switch | OPEN_ACTIVITY,
        1 => keep | OPEN_ACTIVITY,
        2 => switch,
        3 => keep,
        _ => switch | OPEN_ACTIVITY | INVALID,
    })
}

/// When to create a shell: 0 is always, 1 only if none has the name yet. The other
/// values are errors: 2 is a missing name and 3 an unknown mode.
pub fn shell_create_mode(shell_create_mode: String, shell_name: String) -> Result<i64, String> {
    Ok(match shell_create_mode.as_str() {
        "always" => 0,
        "no-shell-with-name" if shell_name.is_empty() => 2,
        "no-shell-with-name" => 1,
        _ => 3,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_not_plural() {
        assert_eq!(notification_text(1, 0, false).unwrap(), "1 session");
        assert_eq!(
            notification_text(0, 1, true).unwrap(),
            "0 sessions, 1 task (wake lock held)"
        );
    }

    #[test]
    fn the_first_session_becomes_the_current_one() {
        assert_eq!(session_action(3, 1), Ok(STORE_AS_CURRENT));
        assert_eq!(session_action(3, 2), Ok(0));
    }

    #[test]
    fn only_one_mode_needs_a_name() {
        assert_eq!(shell_create_mode("always".into(), String::new()), Ok(0));
        let mode = "no-shell-with-name";
        assert_eq!(shell_create_mode(mode.into(), String::new()), Ok(2));
    }
}
