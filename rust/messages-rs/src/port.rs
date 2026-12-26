//! The Rust port of the texts for errors, reports and long log messages.
//!
//! The functions on `String` are what rust-anything compares. The app uses those
//! on UTF-16, which also keep half a surrogate pair, as Java does. Output of a
//! command that was cut to a length can hold one.

#![forbid(unsafe_code)]

const BACKTICK: u16 = b'`' as u16;
const NEWLINE: u16 = b'\n' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// The type of errors that name no other.
const DEFAULT_TYPE: &str = "Error";

/// Text as Java stores it.
pub type Text = Vec<u16>;

pub fn utf16(text: &str) -> Text {
    text.encode_utf16().collect()
}

/// Joins literal text and text from Java.
macro_rules! join {
    ($($part:expr),+ $(,)?) => {{
        let mut text = Text::new();
        $(text.extend_from_slice(&$part);)+
        text
    }};
}

fn string(text: &[u16]) -> Result<String, String> {
    String::from_utf16(text).map_err(|error| error.to_string())
}

fn texts(values: &[String]) -> Vec<Text> {
    values.iter().map(|value| utf16(value)).collect()
}

/// Port of `maxConsecutiveBackticks` (`src/main/java/reference/MessagesReference.java`).
pub fn max_consecutive_backticks(string: String) -> Result<i64, String> {
    Ok(longest_backticks(&utf16(&string)) as i64)
}

pub fn longest_backticks(text: &[u16]) -> usize {
    text.split(|unit| *unit != BACKTICK)
        .map(<[u16]>::len)
        .max()
        .unwrap_or(0)
}

/// Port of `markdownCode` (`src/main/java/reference/MessagesReference.java`).
pub fn markdown_code(string: String, code_block: bool) -> Result<String, String> {
    self::string(&code(&utf16(&string), code_block))
}

/// Text as a markdown code block or inline code, whatever backticks it contains.
pub fn code(text: &[u16], block: bool) -> Text {
    if text.is_empty() {
        return Text::new();
    }
    // Markdown needs more backticks around the text than there are in a row inside.
    let fence = vec![BACKTICK; longest_backticks(text) + if block { 3 } else { 1 }];
    let space = |next_to_backtick: bool| utf16(if next_to_backtick { " " } else { "" });
    let (before, after) = if block {
        (vec![NEWLINE], vec![NEWLINE])
    } else {
        (
            space(text.first() == Some(&BACKTICK)),
            space(text.last() == Some(&BACKTICK)),
        )
    };
    join![fence, before, text, after, fence]
}

/// Port of `markdownLink` (`src/main/java/reference/MessagesReference.java`).
pub fn markdown_link(label: String, url: String) -> Result<String, String> {
    string(&link(&utf16(&label), &utf16(&url)))
}

/// A markdown link.
pub fn link(label: &[u16], url: &[u16]) -> Text {
    let escaped = |text: &[u16], closing: char| -> Text {
        let mut escaped = Text::new();
        for unit in text {
            if *unit == closing as u16 {
                escaped.push(BACKSLASH);
            }
            escaped.push(*unit);
        }
        escaped
    };
    join![
        utf16("["),
        escaped(label, ']'),
        utf16("]("),
        escaped(url, ')'),
        utf16(")")
    ]
}

/// Port of `stackTraces` (`src/main/java/reference/MessagesReference.java`).
pub fn stack_traces(label: String, stack_traces: Vec<String>) -> Result<String, String> {
    string(&stack_traces_log(&utf16(&label), &texts(&stack_traces)))
}

/// Stack traces for the log.
pub fn stack_traces_log(label: &[u16], traces: &[Text]) -> Text {
    let mut text = label.to_vec();
    if traces.is_empty() {
        text.extend(utf16(" -"));
    }
    for (index, trace) in traces.iter().enumerate() {
        if traces.len() > 1 {
            text.extend(utf16(&format!("\n\nStacktrace {}", index + 1)));
        }
        text.extend(join![utf16("\n```\n"), trace, utf16("\n```\n")]);
    }
    text
}

/// Port of `stackTracesMarkdown` (`src/main/java/reference/MessagesReference.java`).
pub fn stack_traces_markdown(label: String, stack_traces: Vec<String>) -> Result<String, String> {
    string(&stack_traces_report(&utf16(&label), &texts(&stack_traces)))
}

/// Stack traces for a report in markdown.
pub fn stack_traces_report(label: &[u16], traces: &[Text]) -> Text {
    let mut text = join![utf16("### "), label];
    if traces.is_empty() {
        text.extend(utf16("\n\n`-`"));
    }
    for (index, trace) in traces.iter().enumerate() {
        if traces.len() > 1 {
            text.extend(utf16(&format!("\n\n\n#### Stacktrace {}", index + 1)));
        }
        text.extend(join![utf16("\n\n```\n"), trace, utf16("\n```")]);
    }
    text.extend(utf16("\n##\n"));
    text
}

/// What an error says about itself. The Java class `Error` keeps it.
pub struct ErrorText {
    pub kind: Text,
    pub code: i32,
    pub message: Option<Text>,
    pub stack_traces: Vec<Text>,
}

impl ErrorText {
    fn new(
        kind: &str,
        code: i64,
        message: Option<String>,
        stack_traces: &[String],
    ) -> Result<Self, String> {
        Ok(Self {
            kind: utf16(kind),
            code: i32::try_from(code).map_err(|error| error.to_string())?,
            message: message.as_deref().map(utf16),
            stack_traces: texts(stack_traces),
        })
    }

    fn label(&self) -> Text {
        if self.kind == utf16(DEFAULT_TYPE) {
            return utf16("Error Message");
        }
        join![utf16("Error Message ("), self.kind, utf16(")")]
    }

    fn message_log(&self) -> Text {
        let label = self.label();
        match &self.message {
            Some(message) => join![label, utf16(":\n```\n"), message, utf16("\n```\n")],
            None => join![label, utf16(": -")],
        }
    }

    /// The text for the log.
    pub fn log(&self) -> Text {
        let code = utf16(&format!("Error Code: `{}`\n", self.code));
        let mut text = join![code, self.message_log()];
        if !self.stack_traces.is_empty() {
            text.push(NEWLINE);
            text.extend(stack_traces_log(&utf16("StackTraces:"), &self.stack_traces));
        }
        text
    }

    /// The text for a toast.
    pub fn minimal_log(&self) -> Text {
        let code = utf16(&format!("Error Code: `{}`", self.code));
        join![code, self.message_log()]
    }

    /// The text for a report in markdown.
    pub fn markdown(&self) -> Text {
        let start = utf16(&format!("**Error Code**: `{}`  \n**", self.code));
        let mut text = join![start, self.label()];
        text.extend(match &self.message {
            Some(message) => join![utf16("**:\n"), code(message, true), [NEWLINE]],
            None => utf16("**: -\n"),
        });
        if !self.stack_traces.is_empty() {
            text.extend([NEWLINE, NEWLINE]);
            text.extend(stack_traces_report(
                &utf16("StackTraces"),
                &self.stack_traces,
            ));
        }
        text
    }
}

/// Port of `errorLog` (`src/main/java/reference/MessagesReference.java`).
pub fn error_log(
    r#type: String,
    code: i64,
    message: Option<String>,
    stack_traces: Vec<String>,
) -> Result<String, String> {
    string(&ErrorText::new(&r#type, code, message, &stack_traces)?.log())
}

/// Port of `minimalErrorLog` (`src/main/java/reference/MessagesReference.java`).
pub fn minimal_error_log(
    r#type: String,
    code: i64,
    message: Option<String>,
) -> Result<String, String> {
    string(&ErrorText::new(&r#type, code, message, &[])?.minimal_log())
}

/// Port of `errorMarkdown` (`src/main/java/reference/MessagesReference.java`).
pub fn error_markdown(
    r#type: String,
    code: i64,
    message: Option<String>,
    stack_traces: Vec<String>,
) -> Result<String, String> {
    string(&ErrorText::new(&r#type, code, message, &stack_traces)?.markdown())
}

/// Port of `logPartEnds` (`src/main/java/reference/MessagesReference.java`).
///
/// Splits a message that is too long for one entry of the log, after a line if
/// possible. Returns where the parts end, in UTF-16 units.
pub fn log_part_ends(message: String, max_entry_size: i64) -> Result<Vec<i64>, String> {
    if max_entry_size == 0 {
        return Err("IllegalArgumentException: No room for the message".to_owned());
    }
    let message = utf16(&message);
    let mut ends = Vec::new();
    let mut start = 0;
    while start < message.len() {
        let rest = &message[start..];
        let Ok(size) = usize::try_from(max_entry_size) else {
            return Err(format!(
                "StringIndexOutOfBoundsException: length={}; index={max_entry_size}",
                rest.len()
            ));
        };
        start += if rest.len() > size {
            // The newline itself may be one more than the size.
            let line = rest[..=size].iter().rposition(|unit| *unit == NEWLINE);
            line.map_or(size, |newline| newline + 1)
        } else {
            rest.len()
        };
        ends.push(start as i64);
    }
    Ok(ends)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_survives_the_backticks_inside() {
        assert_eq!(markdown_code("a`b".into(), false).unwrap(), "``a`b``");
        assert_eq!(markdown_code("`a`".into(), false).unwrap(), "`` `a` ``");
        assert_eq!(
            markdown_code("```".into(), true).unwrap(),
            "``````\n```\n``````"
        );
        assert_eq!(markdown_code(String::new(), true).unwrap(), "");
    }

    #[test]
    fn half_surrogate_pairs_are_kept() {
        assert_eq!(code(&[0xD83D], false), [BACKTICK, 0xD83D, BACKTICK]);
    }

    #[test]
    fn long_messages_are_split_after_a_line() {
        assert_eq!(log_part_ends("ab\ncd\nef".into(), 4).unwrap(), [3, 6, 8]);
        assert_eq!(log_part_ends("abcdef".into(), 4).unwrap(), [4, 6]);
        assert_eq!(log_part_ends(String::new(), 4).unwrap(), [0; 0]);
        assert!(log_part_ends("a".into(), 0).is_err());
    }

    #[test]
    fn errors_without_a_message_show_a_dash() {
        let text = minimal_error_log("Error".into(), 2, None).unwrap();
        assert_eq!(text, "Error Code: `2`Error Message: -");
    }
}
