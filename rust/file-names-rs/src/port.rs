//! The Rust port of the functions on file names, types and permissions.

#![forbid(unsafe_code)]

/// The values of the Java enum `FileType`, which are also flags.
pub const NO_EXIST: i32 = 0;
pub const REGULAR: i32 = 1;
pub const DIRECTORY: i32 = 2;
pub const SYMLINK: i32 = 4;
pub const SOCKET: i32 = 8;
pub const CHARACTER: i32 = 16;
pub const FIFO: i32 = 32;
pub const BLOCK: i32 = 64;
pub const UNKNOWN: i32 = 128;

const NAMES: [(i32, &str); 9] = [
    (NO_EXIST, "no exist"),
    (REGULAR, "regular"),
    (DIRECTORY, "directory"),
    (SYMLINK, "symlink"),
    (SOCKET, "socket"),
    (CHARACTER, "character"),
    (FIFO, "fifo"),
    (BLOCK, "block"),
    (UNKNOWN, "unknown"),
];

/// The name of one type of file.
pub fn type_name(file_type: i32) -> &'static str {
    let known = NAMES.iter().find(|(value, _)| *value == file_type);
    known.map_or("unknown", |(_, name)| name)
}

/// Port of `normalizePath` (`src/main/java/reference/FileNamesReference.java`).
///
/// Removes `./` anywhere, so `../a` becomes `.a`, as the original does.
pub fn normalize_path(path: String) -> Result<String, String> {
    let mut normalized = String::with_capacity(path.len());
    for character in path.chars() {
        if character != '/' || !normalized.ends_with('/') {
            normalized.push(character);
        }
    }
    let normalized = normalized.replace("./", "");
    Ok(normalized.trim_end_matches('/').to_owned())
}

/// Port of `sanitizeFileName` (`src/main/java/reference/FileNamesReference.java`).
pub fn sanitize_file_name(file_name: String, sanitize_whitespaces: bool) -> Result<String, String> {
    let unsafe_characters: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    let whitespace: &[char] = &[' ', '\t', '\n'];
    Ok(file_name.replace(
        |character| {
            unsafe_characters.contains(&character)
                || sanitize_whitespaces && whitespace.contains(&character)
        },
        "_",
    ))
}

/// Port of `isValidPermissionString` (`src/main/java/reference/FileNamesReference.java`).
pub fn is_valid_permission_string(string: String) -> Result<bool, String> {
    Ok(is_permission_text(&string))
}

/// Whether the text is like `r-x`.
pub fn is_permission_text(text: &str) -> bool {
    matches!(text.as_bytes(), [b'r' | b'-', b'w' | b'-', b'x' | b'-'])
}

/// Port of `fileTypeNames` (`src/main/java/reference/FileNamesReference.java`).
///
/// Leaves out sockets, as the original does.
pub fn file_type_names(file_type_flags: i64) -> Result<String, String> {
    let names: Vec<&str> = NAMES
        .iter()
        .filter(|(value, _)| *value != SOCKET && file_type_flags & i64::from(*value) != 0)
        .map(|(_, name)| *name)
        .collect();
    Ok(names.join(","))
}

/// Port of `fileTypeOfMode` (`src/main/java/reference/FileNamesReference.java`).
pub fn file_type_of_mode(mode: i64) -> Result<i64, String> {
    let file_type = match mode & 0o170000 {
        0o100000 => REGULAR,
        0o040000 => DIRECTORY,
        0o120000 => SYMLINK,
        0o140000 => SOCKET,
        0o020000 => CHARACTER,
        0o010000 => FIFO,
        0o060000 => BLOCK,
        _ => UNKNOWN,
    };
    Ok(file_type.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_lose_repeated_slashes_and_dots() {
        assert_eq!(normalize_path("//a/./b//".into()).unwrap(), "/a/b");
        assert_eq!(normalize_path("/a/../b".into()).unwrap(), "/a/.b");
        assert_eq!(normalize_path("/".into()).unwrap(), "");
    }

    #[test]
    fn names_of_types() {
        assert_eq!(file_type_names(7).unwrap(), "regular,directory,symlink");
        assert_eq!(file_type_names(i64::from(SOCKET)).unwrap(), "");
        assert_eq!(type_name(SOCKET), "socket");
    }
}
