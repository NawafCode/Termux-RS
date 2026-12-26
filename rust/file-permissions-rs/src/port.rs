//! The Rust port of `FilePermissions`, for the mode bits of `stat(2)`.

#![forbid(unsafe_code)]

const SYMBOLS: [char; 9] = ['r', 'w', 'x', 'r', 'w', 'x', 'r', 'w', 'x'];

/// Port of `toString` (`src/main/java/reference/FilePermissionsReference.java`).
///
/// Only the nine permission bits are looked at.
pub fn format_mode(mode: i64) -> Result<String, String> {
    Ok(SYMBOLS
        .iter()
        .enumerate()
        .map(|(index, symbol)| {
            if mode & (0o400 >> index) != 0 {
                *symbol
            } else {
                '-'
            }
        })
        .collect())
}

/// Port of `fromString` (`src/main/java/reference/FilePermissionsReference.java`).
///
/// Accepts text such as `rwxr-x---`.
pub fn parse_mode(perms: String) -> Result<i64, String> {
    let invalid = || "IllegalArgumentException: Invalid mode".to_owned();
    if perms.chars().count() != SYMBOLS.len() {
        return Err(invalid());
    }
    let mut mode = 0;
    for (index, (c, symbol)) in perms.chars().zip(SYMBOLS).enumerate() {
        if c == symbol {
            mode |= 0o400 >> index;
        } else if c != '-' {
            return Err(invalid());
        }
    }
    Ok(mode)
}

#[cfg(test)]
mod tests {
    use super::{format_mode, parse_mode};

    #[test]
    fn every_mode_survives_a_round_trip() {
        for mode in 0..0o1000 {
            assert_eq!(parse_mode(format_mode(mode).unwrap()), Ok(mode));
        }
        assert_eq!(format_mode(0o100750).unwrap(), "rwxr-x---");
    }

    #[test]
    fn other_text_is_refused() {
        for text in [
            "",
            "rwx",
            "rwxrwxrwx-",
            "wrxrwxrwx",
            "RWXRWXRWX",
            "rwsr-xr-x",
        ] {
            assert_eq!(
                parse_mode(text.to_owned()).unwrap_err(),
                "IllegalArgumentException: Invalid mode"
            );
        }
    }
}
