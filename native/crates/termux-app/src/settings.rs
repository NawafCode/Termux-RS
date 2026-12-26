//! Reads the settings of `termux.properties`.

use termux_core::conversions::{parse_float, parse_int};

use crate::files::is_readable_directory;
use crate::properties::interpret_property;

const DEFAULT_WORKING_DIRECTORY: &str = "default-working-directory";

/// Interprets the text of a property, see [`interpret_property`].
///
/// `lower_case` is `value` in lower case for the locale of the user, and `home`
/// the working directory if the user did not set a usable one.
pub fn interpret(
    key: String,
    value: Option<String>,
    lower_case: Option<String>,
    home: String,
) -> Result<Vec<String>, String> {
    let text = value.as_deref();
    let int = text.and_then(parse_int).map(i64::from);
    let float = text.and_then(parse_float).map(f64::from);
    let usable_directory =
        key == DEFAULT_WORKING_DIRECTORY && text.is_some_and(is_readable_directory);
    interpret_property(key, value, lower_case, int, float, home, usable_directory)
}

#[cfg(test)]
mod tests {
    use super::interpret;

    fn interpreted(key: &str, value: Option<&str>) -> Vec<String> {
        let value = value.map(str::to_owned);
        interpret(key.to_owned(), value.clone(), value, "/home".to_owned()).unwrap()
    }

    #[test]
    fn numbers_are_parsed_like_in_java() {
        assert_eq!(
            interpreted("terminal-margin-vertical", Some("٣")),
            ["int", "3"]
        );
        assert_eq!(
            interpreted("terminal-toolbar-height", Some(" 2.5f ")),
            ["float", "2.5"]
        );
        assert_eq!(interpreted("terminal-margin-vertical", None), ["int", "0"]);
    }

    #[test]
    fn working_directory_must_be_usable() {
        assert_eq!(
            interpreted("default-working-directory", Some("/")),
            ["input", ""]
        );
        let missing = interpreted("default-working-directory", Some("/does/not/exist"));
        assert_eq!(missing[..2], ["string", "/home"]);
        assert_eq!(missing.len(), 3);
    }
}
