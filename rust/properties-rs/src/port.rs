//! The Rust port of `termux.properties`: its file format and its settings.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Display;

const DEFAULT_EXTRA_KEYS: &str = "[['ESC','/',{key: '-', popup: '|'},'HOME','UP','END','PGUP'], ['TAB','CTRL','ALT','LEFT','DOWN','RIGHT','PGDN']]";

const BACKSLASH: u16 = b'\\' as u16;
const LINE_ENDS: [u16; 2] = [b'\n' as u16, b'\r' as u16];
const SEPARATORS: [u16; 2] = [b'=' as u16, b':' as u16];
const COMMENTS: [u16; 2] = [b'#' as u16, b'!' as u16];

/// Properties as UTF-16, which can hold half a surrogate pair from an escape.
pub type Utf16Properties = BTreeMap<Vec<u16>, Vec<u16>>;

/// Port of `parseProperties` (`src/main/java/reference/PropertiesReference.java`).
///
/// Returns the keys, sorted, each followed by its value.
pub fn parse_properties(text: String) -> Result<Vec<String>, String> {
    Ok(parse_utf16(&text)?
        .iter()
        .flat_map(|(key, value)| [key, value])
        .map(|text| String::from_utf16_lossy(text))
        .collect())
}

/// `java.util.Properties.load()`. The last value of a key wins.
pub fn parse_utf16(text: &str) -> Result<Utf16Properties, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut properties = Utf16Properties::new();
    let mut rest = units.as_slice();
    while let Some(line) = next_line(&mut rest) {
        let key_end = unescaped_position(&line, |unit| {
            SEPARATORS.contains(&unit) || is_whitespace(unit)
        });
        let (key, value) = line.split_at(key_end);
        // Whitespace and at most one separator stand between key and value.
        let value = skip_whitespace(value);
        let value = match value.split_first() {
            Some((first, after)) if SEPARATORS.contains(first) => skip_whitespace(after),
            _ => value,
        };
        properties.insert(unescape(key)?, unescape(value)?);
    }
    Ok(properties)
}

/// Takes the next line that is not blank or a comment, joined with the lines
/// it continues on. Blank lines do not end a continued line.
fn next_line(rest: &mut &[u16]) -> Option<Vec<u16>> {
    let mut line = Vec::new();
    loop {
        *rest = skip_whitespace(rest);
        if rest.is_empty() {
            return (!line.is_empty()).then_some(line);
        }
        let end = rest.iter().position(|unit| LINE_ENDS.contains(unit));
        let (part, after) = rest.split_at(end.unwrap_or(rest.len()));
        *rest = after.get(1..).unwrap_or_default();
        if line.is_empty() && COMMENTS.contains(&part[0]) {
            continue;
        }

        let backslashes = part.iter().rev().take_while(|unit| **unit == BACKSLASH);
        let continued = backslashes.count() % 2 == 1;
        line.extend_from_slice(&part[..part.len() - usize::from(continued)]);
        // At the end of the text, a lone backslash still makes a line.
        if !continued || rest.is_empty() {
            return Some(line);
        }
    }
}

/// `Character.isWhitespace()`, which Android uses where a desktop JVM only
/// knows space, tab and form feed. It includes line ends.
fn is_whitespace(unit: u16) -> bool {
    matches!(unit, 0x09..=0x0d | 0x1c..=0x20 | 0x1680 | 0x180e | 0x2000..=0x2006
        | 0x2008..=0x200a | 0x2028 | 0x2029 | 0x205f | 0x3000)
}

fn skip_whitespace(text: &[u16]) -> &[u16] {
    let start = text.iter().position(|unit| !is_whitespace(*unit));
    &text[start.unwrap_or(text.len())..]
}

fn unescaped_position(text: &[u16], matches: impl Fn(u16) -> bool) -> usize {
    let mut escaped = false;
    text.iter()
        .position(|unit| {
            let found = !escaped && matches(*unit);
            escaped = *unit == BACKSLASH && !escaped;
            found
        })
        .unwrap_or(text.len())
}

fn unescape(text: &[u16]) -> Result<Vec<u16>, String> {
    let mut result = Vec::with_capacity(text.len());
    let mut units = text.iter().copied();
    while let Some(unit) = units.next() {
        if unit != BACKSLASH {
            result.push(unit);
            continue;
        }
        let Some(escaped) = units.next() else { break };
        result.push(match u8::try_from(escaped) {
            Ok(b't') => u16::from(b'\t'),
            Ok(b'n') => u16::from(b'\n'),
            Ok(b'r') => u16::from(b'\r'),
            Ok(b'f') => 0x0c,
            Ok(b'u') => {
                let digits: Vec<u32> = units
                    .by_ref()
                    .take(4)
                    .map_while(|unit| char::from_u32(unit.into())?.to_digit(16))
                    .collect();
                if digits.len() != 4 {
                    return Err("IllegalArgumentException: Malformed \\uxxxx encoding.".to_owned());
                }
                digits
                    .iter()
                    .fold(0, |code, digit| code << 4 | *digit as u16)
            }
            _ => escaped,
        });
    }
    Ok(result)
}

/// Port of `nightModeForBlackUi` (`src/main/java/reference/PropertiesReference.java`).
///
/// Returns the night mode that replaces the deprecated `use-black-ui`, if any.
pub fn night_mode_for_black_ui(
    lower_case: String,
    night_mode_set: bool,
) -> Result<Option<String>, String> {
    let valid = lower_case == "true" || lower_case == "false";
    Ok((valid && !night_mode_set).then_some(lower_case))
}

/// The internal value of a property.
enum Value {
    /// The text of the file as it is, which is null for a missing property.
    Input,
    Null,
    Boolean(bool),
    Int(i64),
    Float(f32),
    Text(String),
}

/// Port of `interpretProperty` (`src/main/java/reference/PropertiesReference.java`).
///
/// Returns the type of the internal value, the value, and the message to log if
/// the property is invalid. The type `input` stands for `value` itself.
///
/// `lower_case` is `value` in lower case, which depends on the locale.
/// `int_value` and `float_value` are `value` as a number if it is a valid one.
/// `usable_directory` tells if `value` is the path of a readable directory.
pub fn interpret_property(
    key: String,
    value: Option<String>,
    lower_case: Option<String>,
    int_value: Option<i64>,
    float_value: Option<f64>,
    home: String,
    usable_directory: bool,
) -> Result<Vec<String>, String> {
    let property = Property {
        key: &key,
        value,
        lower_case,
        int_value,
        float_value,
    };
    let mut log = None;
    let value = property.interpret(home, usable_directory, &mut log);
    let (kind, text) = match value {
        Value::Input => ("input", String::new()),
        Value::Null => ("null", String::new()),
        Value::Boolean(value) => ("boolean", value.to_string()),
        Value::Int(value) => ("int", value.to_string()),
        Value::Float(value) => ("float", java_float(value)),
        Value::Text(value) => ("string", value),
    };
    Ok([kind.to_owned(), text].into_iter().chain(log).collect())
}

struct Property<'a> {
    key: &'a str,
    value: Option<String>,
    lower_case: Option<String>,
    int_value: Option<i64>,
    float_value: Option<f64>,
}

impl Property<'_> {
    fn interpret(self, home: String, usable_directory: bool, log: &mut Option<String>) -> Value {
        let unset = self.value.as_ref().is_none_or(String::is_empty);
        match self.key {
            "bell-character" => {
                Value::Int(self.choice(&["vibrate", "beep", "ignore"], log) as i64 + 1)
            }
            "terminal-cursor-style" => {
                Value::Int(self.choice(&["block", "underline", "bar"], log) as i64)
            }
            "delete-tmpdir-files-older-than-x-days-on-exit" => self.int(3, -1, 100_000, log),
            "terminal-cursor-blink-rate" => self.int(0, 100, 2000, log),
            "terminal-margin-horizontal" => self.int(3, 0, 100, log),
            "terminal-margin-vertical" => self.int(0, 0, 100, log),
            "terminal-transcript-rows" => self.int(2000, 100, 50_000, log),
            "terminal-toolbar-height" => {
                let height = self.float_value.unwrap_or(1.0) as f32;
                // NaN is not outside of the range.
                if !(height < 0.4 || height > 3.0) {
                    return Value::Float(height);
                }
                if height != 0.0 {
                    *log = Some(self.out_of_range(java_float(height), "0.4", "3.0", "1.0"));
                }
                Value::Float(1.0)
            }

            "shortcut.create-session"
            | "shortcut.next-session"
            | "shortcut.previous-session"
            | "shortcut.rename-session" => match self.lower_case.as_deref().map(shortcut_code) {
                Some(Some(code)) => Value::Int(code.into()),
                Some(None) => {
                    let key = self.key;
                    *log = Some(format!("Keyboard shortcut '{key}' is not Ctrl+<something>"));
                    Value::Null
                }
                None => Value::Null,
            },

            "back-key" => self.text(&["back", "escape"], log),
            "night-mode" => self.text(&["system", "true", "false"], log),
            "soft-keyboard-toggle-behaviour" => self.text(&["show/hide", "enable/disable"], log),
            "volume-keys" => self.text(&["virtual", "volume"], log),

            "extra-keys" if unset => Value::Text(DEFAULT_EXTRA_KEYS.to_owned()),
            "extra-keys-style" if unset => Value::Text("default".to_owned()),
            "default-working-directory" if unset => Value::Text(home),
            "default-working-directory" if !usable_directory => {
                *log = Some(format!(
                    "The path \"{}\" for the key \"{}\" does not exist, is not a directory or is not readable. Using default value \"{home}\" instead.",
                    self.value.unwrap_or_default(),
                    self.key
                ));
                Value::Text(home)
            }

            "allow-external-apps"
            | "ctrl-space-workaround"
            | "disable-file-share-receiver"
            | "disable-file-view-receiver"
            | "disable-hardware-keyboard-shortcuts"
            | "disable-terminal-session-change-toast"
            | "enforce-char-based-input"
            | "fullscreen"
            | "hide-soft-keyboard-on-startup"
            | "terminal-onclick-url-open"
            | "use-fullscreen-workaround" => {
                Value::Boolean(self.choice(&["false", "true"], log) == 1)
            }
            "extra-keys-text-all-caps" | "run-termux-am-socket-server" => {
                Value::Boolean(self.choice(&["true", "false"], log) == 0)
            }

            _ => Value::Input,
        }
    }

    /// Returns the index of the value. The first choice is the default.
    fn choice(&self, choices: &[&str], log: &mut Option<String>) -> usize {
        let Some(lower_case) = &self.lower_case else {
            return 0;
        };
        let index = choices.iter().position(|choice| lower_case == choice);
        index.unwrap_or_else(|| {
            *log = Some(format!(
                "The value \"{lower_case}\" for the key \"{}\" is invalid. Using default value \"{}\" instead.",
                self.key, choices[0]
            ));
            0
        })
    }

    fn text(&self, choices: &[&str], log: &mut Option<String>) -> Value {
        Value::Text(choices[self.choice(choices, log)].to_owned())
    }

    fn int(&self, default: i64, min: i64, max: i64, log: &mut Option<String>) -> Value {
        let number = self.int_value.unwrap_or(default);
        if (min..=max).contains(&number) {
            return Value::Int(number);
        }
        // Zero turns some settings off, so it is not worth a message.
        if number != 0 {
            *log = Some(self.out_of_range(number, min, max, default));
        }
        Value::Int(default)
    }

    fn out_of_range<T: Display>(&self, value: impl Display, min: T, max: T, default: T) -> String {
        format!(
            "The value \"{value}\" for the key \"{}\" is not within the range {min}-{max} (inclusive). Using default value \"{default}\" instead.",
            self.key
        )
    }
}

/// The first UTF-16 unit of the key in `ctrl+<key>`.
fn shortcut_code(lower_case: &str) -> Option<u16> {
    // `String.trim()` removes all control characters.
    let trim = |text: &str| text.trim_matches(|c| c <= ' ').to_owned();
    let shortcut = trim(lower_case);
    // `String.split()` drops empty parts at the end.
    let (modifier, key) = shortcut.trim_end_matches('+').split_once('+')?;
    let key = trim(key);
    if trim(modifier) != "ctrl" || key.contains('+') || key.encode_utf16().count() > 2 {
        return None;
    }
    key.encode_utf16().next()
}

/// `Float.toString()`
fn java_float(value: f32) -> String {
    let size = value.abs();
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let plain = value.is_nan() || size == 0.0 || (1e-3..1e7).contains(&size);
    let shortest = if plain {
        format!("{value}")
    } else {
        format!("{value:E}")
    };
    // Java writes at least one decimal. The shortest digits only tell how many it
    // writes: it rounds a tie to even, as Rust does for a given precision.
    let decimals = shortest.split_once('.').map_or(1, |(_, rest)| {
        rest.bytes().take_while(u8::is_ascii_digit).count()
    });
    if plain {
        format!("{value:.decimals$}")
    } else {
        format!("{value:.decimals$E}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Vec<String> {
        parse_properties(text.to_owned()).unwrap()
    }

    fn interpreted(key: &str, value: &str) -> Vec<String> {
        let (key, text, home) = (key.to_owned(), Some(value.to_owned()), "/home".to_owned());
        let (int, float) = (value.parse().ok(), value.parse().ok());
        interpret_property(key, text.clone(), text, int, float, home, false).unwrap()
    }

    #[test]
    fn separators_comments_and_order() {
        assert_eq!(
            parsed("# note\n! note\r\nb = 2\na:1\r c  3\nb=4\nd\n"),
            ["a", "1", "b", "4", "c", "3", "d", ""]
        );
        assert_eq!(
            parsed("a\u{2009}b\u{a0}c\u{85}\u{3000}\n"),
            ["a", "b\u{a0}c\u{85}\u{3000}"]
        );
        assert_eq!(parsed("k\\ e\\=y == v \n"), ["k e=y", "= v "]);
    }

    #[test]
    fn continued_lines_and_escapes() {
        assert_eq!(
            parsed("a=1,\\\n   2,\\\r\n\t3\\\\\nb=\\"),
            ["a", "1,2,3\\", "b", ""]
        );
        assert_eq!(parsed("a=\\u00e9\\t\\q\\uD83D\\uDE00"), ["a", "é\tq😀"]);
        assert_eq!(
            parse_properties("a=\\u12".to_owned()).unwrap_err(),
            "IllegalArgumentException: Malformed \\uxxxx encoding."
        );
    }

    #[test]
    fn invalid_values_use_the_default_and_are_logged() {
        assert_eq!(interpreted("bell-character", "beep"), ["int", "2"]);
        assert_eq!(
            interpreted("bell-character", "x"),
            [
                "int",
                "1",
                "The value \"x\" for the key \"bell-character\" is invalid. Using default value \"vibrate\" instead."
            ]
        );
        assert_eq!(interpreted("terminal-cursor-blink-rate", "0"), ["int", "0"]);
        assert_eq!(
            interpreted("terminal-toolbar-height", "1e10")[2],
            "The value \"1.0E10\" for the key \"terminal-toolbar-height\" is not within the range 0.4-3.0 (inclusive). Using default value \"1.0\" instead."
        );
        assert_eq!(interpreted("default-working-directory", "/x")[1], "/home");
    }

    #[test]
    fn shortcuts() {
        assert_eq!(shortcut_code(" ctrl + t "), Some(b't'.into()));
        assert_eq!(shortcut_code("ctrl+ab"), Some(b'a'.into()));
        for invalid in [
            "", "ctrl", "ctrl+", "ctrl++", "alt+t", "ctrl+abc", "ctrl+a+b", "ctrl+ ",
        ] {
            assert_eq!(shortcut_code(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn unknown_keys_keep_their_text() {
        assert_eq!(interpreted("other", "Text"), ["input", ""]);
    }
}
