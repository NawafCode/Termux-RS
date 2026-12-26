//! The files that other apps see through `TermuxDocumentsProvider`.

use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::files::paths;

/// Flags of `DocumentsContract.Document`.
const SUPPORTS_WRITE: i32 = 1 << 1;
const SUPPORTS_DELETE: i32 = 1 << 2;
const DIRECTORY_SUPPORTS_CREATE: i32 = 1 << 3;

const MAX_SEARCH_RESULTS: usize = 50;

/// A file as another app sees it. The type comes from Android, which knows the extensions.
#[derive(Debug, PartialEq)]
pub struct Document {
    pub id: String,
    pub name: String,
    pub is_directory: bool,
    pub size: u64,
    /// In milliseconds.
    pub modified: i64,
    pub flags: i32,
}

impl Document {
    /// Describes the file with the name `id`. A file that is gone has no size and time.
    pub fn new(id: &str) -> Self {
        Self::of(&paths::file_path(id), id.to_owned())
    }

    fn of(path: &Path, id: String) -> Self {
        let metadata = fs::metadata(path).ok();
        let is_directory = metadata.as_ref().is_some_and(fs::Metadata::is_dir);
        let mut flags = 0;
        if paths::can_write(path) {
            flags |= if is_directory {
                DIRECTORY_SUPPORTS_CREATE
            } else {
                SUPPORTS_WRITE
            };
        }
        if paths::parent(path).is_some_and(paths::can_write) {
            flags |= SUPPORTS_DELETE;
        }
        Self {
            id,
            name: name(path),
            is_directory,
            size: metadata.as_ref().map_or(0, fs::Metadata::len),
            modified: metadata.map_or(0, |metadata| {
                metadata.mtime() * 1000 + metadata.mtime_nsec() / 1_000_000
            }),
            flags,
        }
    }

    fn at(path: &Path) -> Self {
        let id = paths::absolute(path).to_string_lossy().into_owned();
        Self::of(path, id)
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The files in a directory, or `None` if it cannot be read.
fn entries(directory: &Path) -> Option<Vec<PathBuf>> {
    let entries = paths::entries(directory).ok()?;
    // Java cannot open names that are not UTF-8, so they must not work here either.
    let to_java = |path: PathBuf| match path.into_os_string().into_string() {
        Ok(path) => path.into(),
        Err(path) => path.to_string_lossy().into_owned().into(),
    };
    Some(entries.into_iter().map(to_java).collect())
}

/// The documents in a directory, or `None` if it cannot be read.
pub fn children(directory: &str) -> Option<Vec<Document>> {
    let entries = entries(&paths::file_path(directory))?;
    Some(entries.iter().map(|path| Document::at(path)).collect())
}

/// Searches `root` for files with `query` in their name, which `lowercase` converts first.
///
/// Links that leave `home` are not followed, to avoid a search through the whole SD card.
/// Returns `None` if a directory cannot be read or `lowercase` fails.
pub fn search(
    root: &str,
    query: &str,
    home: &str,
    mut lowercase: impl FnMut(String) -> Option<String>,
) -> Option<Vec<Document>> {
    let mut found = Vec::new();
    let mut pending = VecDeque::from([paths::file_path(root)]);
    while let Some(path) = pending.pop_front() {
        let is_outside = paths::canonical(&path)
            .is_ok_and(|resolved| !resolved.to_string_lossy().starts_with(home));
        if is_outside {
            continue;
        }
        if paths::is_directory(&path) {
            pending.extend(entries(&path)?);
        } else if lowercase(name(&path))?.contains(query) {
            found.push(Document::at(&path));
            if found.len() == MAX_SEARCH_RESULTS {
                break;
            }
        }
    }
    Some(found)
}

/// Creates a file or directory with a name that is not taken yet.
///
/// Returns its path, and whether that worked.
pub fn create(parent: &str, name: &str, is_directory: bool) -> (String, bool) {
    let path_of = |name: &str| paths::file_path(&format!("{parent}/{name}"));
    let mut path = path_of(name);
    let mut number = 2;
    while paths::exists(&path) {
        path = path_of(&format!("{name} ({number})"));
        number += 1;
    }
    let created = if is_directory {
        fs::create_dir(&path).is_ok()
    } else {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(&path)
            .is_ok()
    };
    (path.to_string_lossy().into_owned(), created)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Directory(PathBuf);

    impl Directory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }

        fn path(&self) -> &str {
            self.0.to_str().unwrap()
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_document_does_not_replace_another() {
        let directory = Directory::new("termux-documents-create");
        for expected in ["a.txt", "a.txt (2)", "a.txt (3)"] {
            let path = format!("{}/{expected}", directory.path());
            assert_eq!(create(directory.path(), "a.txt", false), (path, true));
        }
        let (_, created) = create(&format!("{}/missing", directory.path()), "a", true);
        assert!(!created);
    }

    #[test]
    fn a_search_stays_at_home() {
        let directory = Directory::new("termux-documents-search");
        let home = format!("{}/home", directory.path());
        fs::create_dir_all(format!("{home}/sub")).unwrap();
        fs::write(format!("{home}/sub/FILE"), "abc").unwrap();
        fs::write(format!("{}/file", directory.path()), "").unwrap();
        std::os::unix::fs::symlink("..", format!("{home}/out")).unwrap();
        let found = search(&home, "file", &home, |name| Some(name.to_lowercase())).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].name.as_str(), found[0].size), ("FILE", 3));
        assert_eq!(search(&home, "file", &home, |_| None), None);
    }
}
