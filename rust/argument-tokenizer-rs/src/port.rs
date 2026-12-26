//! The Rust port of `ArgumentTokenizer`: splits a command line into arguments.

#![forbid(unsafe_code)]

#[derive(Clone, Copy, PartialEq)]
enum State {
    Outside,
    Plain,
    SingleQuoted,
    DoubleQuoted,
}

/// `Character.isWhitespace(char)` as Android defines it. Unlike a desktop JVM,
/// that includes U+180E.
fn is_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}

/// Port of `tokenize` (`src/main/java/reference/ArgumentTokenizerReference.java`).
///
/// Quoted text is one argument and a backslash takes the next character as it
/// is. With `stringify`, each argument is quoted and escaped again.
///
/// A backslash that ends the text inside double quotes fails, as in Java.
pub fn tokenize_arguments(arguments: String, stringify: bool) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut state = State::Outside;
    let mut chars = arguments.chars();

    while let Some(c) = chars.next() {
        match (state, c) {
            (State::SingleQuoted, '\'') | (State::DoubleQuoted, '"') => state = State::Plain,
            (State::DoubleQuoted, '\\') => {
                let next = chars.next().ok_or_else(|| past_the_end(&arguments))?;
                // Only quotes and backslashes can be escaped here.
                if next != '"' && next != '\\' {
                    token.push('\\');
                }
                token.push(next);
            }
            (State::SingleQuoted | State::DoubleQuoted, _) => token.push(c),

            (_, '\\') => {
                state = State::Plain;
                // A backslash at the very end stands for itself.
                token.push(chars.next().unwrap_or('\\'));
            }
            (_, '\'') => state = State::SingleQuoted,
            (_, '"') => state = State::DoubleQuoted,
            (State::Plain, _) if is_whitespace(c) => {
                tokens.push(std::mem::take(&mut token));
                state = State::Outside;
            }
            (_, _) if is_whitespace(c) => {}
            (_, _) => {
                token.push(c);
                state = State::Plain;
            }
        }
    }
    if state != State::Outside {
        tokens.push(token);
    }

    if stringify {
        tokens = tokens.iter().map(|token| quote(token)).collect();
    }
    Ok(tokens)
}

/// The exception of `String.charAt()` on Android, which users see in the
/// error of the `am` command. Java counts UTF-16 units.
fn past_the_end(text: &str) -> String {
    let length = text.encode_utf16().count();
    format!("StringIndexOutOfBoundsException: length={length}; index={length}")
}

fn quote(token: &str) -> String {
    let mut quoted = String::with_capacity(token.len() + 2);
    quoted.push('"');
    for c in token.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            '\x08' => quoted.push_str("\\b"),
            '\x0c' => quoted.push_str("\\f"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::tokenize_arguments;

    fn tokens(text: &str) -> Vec<String> {
        tokenize_arguments(text.to_owned(), false).unwrap()
    }

    #[test]
    fn quotes_join_and_keep_empty_arguments() {
        assert_eq!(
            tokens(r#"start -n 'a b'"c d"e '' "#),
            ["start", "-n", "a bc de", ""]
        );
        assert!(tokens(" \t\u{180e}\n").is_empty());
        assert_eq!(tokens("a\u{a0}b"), ["a\u{a0}b"]);
    }

    #[test]
    fn backslash_depends_on_the_quotes() {
        assert_eq!(
            tokens(r#"a\ b "\"\\\n" '\' x\"#),
            ["a b", r#""\\n"#, r"\", r"x\"]
        );
        assert_eq!(
            tokenize_arguments("\"😀\\".to_owned(), false).unwrap_err(),
            "StringIndexOutOfBoundsException: length=4; index=4"
        );
    }

    #[test]
    fn stringify_escapes_each_argument() {
        let quoted = tokenize_arguments("'a\"\\' '\n\t\r\u{8}\u{c}'".to_owned(), true).unwrap();
        assert_eq!(quoted, [r#""a\"\\""#, r#""\n\t\r\b\f""#]);
    }
}
