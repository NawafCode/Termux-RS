//! Paths as users of Termux write them, with `$PREFIX` and `~`.

/// Replaces `$PREFIX` or `~/` at the start of a path.
pub fn expand(path: &str, prefix: &str, home: &str) -> String {
    if let Some(rest) = path.strip_prefix("$PREFIX") {
        if rest.starts_with('/') || is_end(rest) {
            return format!("{prefix}{rest}");
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        let slash = if is_end(rest) { "" } else { "/" };
        return format!("{home}{slash}{rest}");
    }
    path.to_owned()
}

/// Whether `$` in the original pattern matches here, which it also does before
/// a line break at the end.
fn is_end(rest: &str) -> bool {
    matches!(
        rest,
        "" | "\n" | "\r" | "\r\n" | "\u{b}" | "\u{c}" | "\u{85}" | "\u{2028}" | "\u{2029}"
    )
}

/// The opposite of [`expand`], for paths inside of the two directories.
pub fn unexpand(path: &str, prefix: &str, home: &str) -> String {
    for (directory, short) in [(prefix, "$PREFIX"), (home, "~")] {
        if let Some(rest) = path.strip_prefix(directory) {
            if rest.starts_with('/') {
                return format!("{short}{rest}");
            }
        }
    }
    path.to_owned()
}

/// The directory in which Termux may create a working directory at `path`.
pub fn working_directory_parent<'a>(
    path: &str,
    files: &'a str,
    storage: &'a str,
    external_storage: &'a str,
) -> &'a str {
    [storage, external_storage, "/sdcard"]
        .into_iter()
        .find(|parent| {
            path.strip_prefix(parent)
                .is_some_and(|rest| rest.starts_with('/'))
        })
        .unwrap_or(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "/data/data/com.termux/files/usr";
    const HOME: &str = "/data/data/com.termux/files/home";

    #[test]
    fn short_paths_are_expanded() {
        for (path, expanded) in [
            ("$PREFIX", PREFIX.to_owned()),
            ("$PREFIX\n", format!("{PREFIX}\n")),
            ("$PREFIX/bin", format!("{PREFIX}/bin")),
            ("~/", HOME.to_owned()),
            ("~/\n", format!("{HOME}\n")),
            ("~/a/~/b", format!("{HOME}/a/~/b")),
            ("~//", format!("{HOME}//")),
        ] {
            assert_eq!(expanded, expand(path, PREFIX, HOME), "{path:?}");
        }
        for path in [
            "",
            "~",
            "~user/",
            "$PREFIXES",
            "$HOME/",
            " ~/",
            "/$PREFIX",
            "$PREFIX\n\n",
        ] {
            assert_eq!(path, expand(path, PREFIX, HOME));
        }
    }

    #[test]
    fn long_paths_are_shortened() {
        assert_eq!(
            "$PREFIX/etc",
            unexpand(&format!("{PREFIX}/etc"), PREFIX, HOME)
        );
        assert_eq!(
            "~/.termux",
            unexpand(&format!("{HOME}/.termux"), PREFIX, HOME)
        );
        for path in [PREFIX, HOME, "/data/data/com.termux/files/usr2/a", ""] {
            assert_eq!(path, unexpand(path, PREFIX, HOME));
        }
    }

    #[test]
    fn working_directories_belong_to_a_storage() {
        let parent = |path| {
            working_directory_parent(path, "/files", "/files/home/storage", "/storage/emulated/0")
        };
        assert_eq!("/files/home/storage", parent("/files/home/storage/shared"));
        assert_eq!("/storage/emulated/0", parent("/storage/emulated/0/a"));
        assert_eq!("/sdcard", parent("/sdcard/"));
        for path in [
            "",
            "/",
            "/sdcard",
            "/sdcard2/a",
            "/files/home/a",
            "/storage/emulated/0",
        ] {
            assert_eq!("/files", parent(path));
        }
    }
}
