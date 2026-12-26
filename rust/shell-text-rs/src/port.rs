//! The Rust port of the texts around shell commands: variables, interpreters,
//! output that is too long, and the files with results.

/// Whether a shell accepts the name of an environment variable.
pub fn is_variable_name(name: String) -> Result<bool, String> {
    Ok(is_name(&name))
}

pub(crate) fn is_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// A line that sets a variable when a shell reads the file.
pub fn dot_env_line(name: String, value: String, escaped: bool) -> Result<String, String> {
    let mut line = format!("export {name}=\"");
    for character in value.chars() {
        if !escaped && matches!(character, '"' | '`' | '\\' | '$') {
            line.push('\\');
        }
        line.push(character);
    }
    line.push_str("\"\n");
    Ok(line)
}

/// The name of the program that runs a file which starts with `header`.
/// Empty if the file runs by itself.
pub fn interpreter_name(header: Vec<i64>) -> Result<String, String> {
    let header: Vec<u8> = header.iter().map(|byte| *byte as u8).collect();
    Ok(interpreter(&header).unwrap_or_default())
}

/// How many bytes at the start of a file [`interpreter`] looks at.
pub(crate) const HEADER_LENGTH: usize = 256;

pub(crate) fn interpreter(header: &[u8]) -> Option<String> {
    let header = &header[..header.len().min(HEADER_LENGTH)];
    if header.len() <= 4 || header.starts_with(b"\x7fELF") {
        return None;
    }
    let Some(line) = header.strip_prefix(b"#!") else {
        return Some("sh".to_owned());
    };
    let is_blank = |byte: &u8| matches!(byte, b' ' | b'\n');
    let start = line.iter().position(|byte| !is_blank(byte))?;
    let line = &line[start..];
    // Without an end the path may be cut off.
    let path = &line[..line.iter().position(is_blank)?];
    if !path.starts_with(b"/usr") && !path.starts_with(b"/bin") {
        return None;
    }
    let name = path
        .split(|byte| *byte == b'/')
        .rfind(|name| !name.is_empty())?;
    // Java widens a signed byte to a character.
    let widen = |byte: &u8| char::from_u32(u32::from(*byte as i8 as u16));
    name.iter().map(widen).collect()
}

/// [`cut`] for rust-anything.
pub fn truncate(
    text: String,
    max_length: i64,
    from_end: bool,
    on_newline: bool,
    add_prefix: bool,
) -> Result<Vec<i64>, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let units = cut(&units, max_length, from_end, on_newline, add_prefix);
    Ok(units.into_iter().map(i64::from).collect())
}

/// Cuts text to about `max_length` UTF-16 units, at the end if `from_end` is set.
/// This can leave half a surrogate pair.
pub(crate) fn cut(
    text: &[u16],
    max_length: i64,
    from_end: bool,
    on_newline: bool,
    add_prefix: bool,
) -> Vec<u16> {
    let prefix = if add_prefix { "(truncated) " } else { "" };
    let Ok(max_length) = usize::try_from(max_length - prefix.len() as i64) else {
        return text.to_vec();
    };
    let Some(mut start) = text.len().checked_sub(max_length) else {
        return text.to_vec();
    };
    let rest = if from_end {
        &text[..max_length]
    } else {
        if on_newline {
            let newline = text[start..]
                .iter()
                .position(|unit| *unit == u16::from(b'\n'));
            if let Some(index) = newline.filter(|index| start + index + 1 != text.len()) {
                start += index + 1;
            }
        }
        &text[start..]
    };
    prefix.encode_utf16().chain(rest.iter().copied()).collect()
}

/// Joins the parts of a result file, with a gap that is easy to find in between.
fn sections(parts: &[String]) -> String {
    parts.join(&"\n".repeat(4)) + "\n"
}

fn block(name: &str, text: &str) -> String {
    format!("{name}=\n{text}")
}

/// The result file of a command that failed.
pub fn failed_result(
    err: String,
    errmsg: String,
    stdout: String,
    stderr: String,
    exit_code: String,
) -> Result<String, String> {
    Ok(sections(&[
        format!("err={err}"),
        block("errmsg", &errmsg),
        block("stdout", &stdout),
        block("stderr", &stderr),
        format!("exit_code={exit_code}"),
    ]))
}

/// The result file of a command that wrote to `stderr`.
pub fn full_result(stdout: String, stderr: String, exit_code: String) -> Result<String, String> {
    Ok(sections(&[
        block("stdout", &stdout),
        block("stderr", &stderr),
        format!("exit_code={exit_code}"),
    ]))
}

/// The result file of a command that only wrote to `stdout`.
pub fn stdout_result(stdout: String, exit_code: String) -> Result<String, String> {
    Ok(sections(&[stdout, format!("exit_code={exit_code}")]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_use_the_interpreter_of_termux() {
        assert_eq!(interpreter(b"#!/usr/bin/env python\n"), Some("env".into()));
        assert_eq!(interpreter(b"echo hi\n"), Some("sh".into()));
        assert_eq!(interpreter(b"#!/data/bin/sh\n"), None);
        assert_eq!(interpreter(b"\x7fELF\x02"), None);
    }

    #[test]
    fn special_characters_are_escaped() {
        let line = dot_env_line("A".into(), "$x`".into(), false);
        assert_eq!(line, Ok("export A=\"\\$x\\`\"\n".into()));
    }
}
