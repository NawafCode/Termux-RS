//! Reads the output of `getprop`, which lists the properties of the system.
//!
//! The Rust port of `src/main/java/reference/SystemPropertiesReference.java`.

#![forbid(unsafe_code)]

/// Characters that end a line for the regular expressions of Android. A value
/// with one of them does not count.
const LINE_ENDS: [char; 7] = [
    '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
];

/// Returns each key and its value. Values with several lines are left out.
pub fn parse(output: String) -> Result<Vec<String>, String> {
    let properties = output.split(['\n', '\r']).filter_map(property);
    Ok(properties
        .flat_map(|(key, value)| [key.to_owned(), value.to_owned()])
        .collect())
}

/// Splits a line such as `[ro.debuggable]: [1]`.
fn property(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.strip_prefix('[')?.split_once(']')?;
    let value = value.strip_prefix(": [")?.strip_suffix(']')?;
    (!key.is_empty() && !value.is_empty() && !value.contains(LINE_ENDS)).then_some((key, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_keys_and_values() {
        let output = "[a.b]: [1]\n[empty]: []\n[list]: [[x], [y]]\nother\n";
        let expected = ["a.b", "1", "list", "[x], [y]"];
        assert_eq!(parse(output.into()).unwrap(), expected);
    }

    #[test]
    fn leaves_out_values_with_several_lines() {
        let output = "[reason]: [reboot,1\nreboot,2]\n[last]: [ok]";
        assert_eq!(parse(output.into()).unwrap(), ["last", "ok"]);
    }
}
