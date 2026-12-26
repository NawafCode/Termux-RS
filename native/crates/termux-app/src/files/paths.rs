//! Paths as `java.io.File` treats them.

use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::error::{description, Exception};
use super::normalize_path;

/// The path of `new File(path)`: without repeated slashes or one at the end.
pub fn file_path(path: &str) -> PathBuf {
    // Only a single slash is the root on Android.
    if path.len() > 1 && path.bytes().all(|byte| byte == b'/') {
        return PathBuf::new();
    }
    let mut normalized = String::with_capacity(path.len());
    for character in path.chars() {
        if character != '/' || !normalized.ends_with('/') {
            normalized.push(character);
        }
    }
    if normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    normalized.into()
}

/// The directory of a path from [`file_path`], or `None` for the root and a single name.
pub fn parent(path: &Path) -> Option<&Path> {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
}

/// `File.getAbsolutePath()`. The working directory of Java on Android is the root.
pub fn absolute(path: &Path) -> PathBuf {
    Path::new("/").join(path)
}

fn has_access(path: &Path, mode: libc::c_int) -> bool {
    check_access(path, mode).is_ok()
}

/// Fails if this process may not use a file in the ways of `mode`, such as `W_OK`.
pub fn check_access(path: &Path, mode: libc::c_int) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a valid C string for the duration of the call.
    if unsafe { libc::access(path.as_ptr(), mode) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn exists(path: &Path) -> bool {
    has_access(path, libc::F_OK)
}

pub fn can_read(path: &Path) -> bool {
    has_access(path, libc::R_OK)
}

pub fn can_write(path: &Path) -> bool {
    has_access(path, libc::W_OK)
}

pub fn can_execute(path: &Path) -> bool {
    has_access(path, libc::X_OK)
}

/// Whether the path is a directory or a link to one.
pub fn is_directory(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// `File.getCanonicalPath()`: resolves links, also if the end of the path does not exist.
pub fn canonical(path: &Path) -> Result<PathBuf, Exception> {
    let path = absolute(path);
    if path.as_os_str().as_bytes().contains(&0) {
        return Err(Exception::io("Invalid file path".to_owned()));
    }
    let bytes = path.as_os_str().as_bytes();
    let mut end = bytes.len();
    // Removes names from the end until the rest exists.
    while end > 0 {
        match fs::canonicalize(OsStr::from_bytes(&bytes[..end])) {
            Ok(resolved) => {
                let mut resolved = resolved.into_os_string().into_vec();
                if resolved.last() == Some(&b'/') {
                    resolved.pop();
                }
                resolved.extend(&bytes[end..]);
                return Ok(collapse(&resolved));
            }
            Err(error) => match error.raw_os_error() {
                Some(libc::ENOENT | libc::ENOTDIR | libc::EACCES) => {}
                _ => return Err(Exception::io(description(&error))),
            },
        }
        end = bytes[..end]
            .iter()
            .rposition(|byte| *byte == b'/')
            .unwrap_or(0);
    }
    Ok(collapse(bytes))
}

/// Removes `.` and `..` from an absolute path without looking at the files.
fn collapse(path: &[u8]) -> PathBuf {
    let mut names: Vec<&[u8]> = Vec::new();
    for name in path.split(|byte| *byte == b'/').skip(1) {
        match name {
            b"." => {}
            b".." if names.last().is_some_and(|last| *last != b"..") => {
                names.pop();
            }
            _ => names.push(name),
        }
    }
    let joined = [b"/", names.join(&b'/').as_slice()].concat();
    OsString::from_vec(joined).into()
}

/// `FileUtils.getCanonicalPath()`. A relative path starts at `prefix`.
pub fn canonical_path(path: &str, prefix: Option<&str>) -> String {
    let absolute = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("{}/{path}", prefix.unwrap_or_default())
    };
    canonical(&file_path(&absolute))
        .map(|resolved| resolved.to_string_lossy().into_owned())
        .unwrap_or(absolute)
}

/// Whether `path` is below one of `directories`, after links in `path` are resolved.
pub fn is_path_in_directories(path: &str, directories: &[String], ensure_under: bool) -> bool {
    if path.is_empty() {
        return false;
    }
    let Ok(path) = canonical(&file_path(path)) else {
        return false;
    };
    let path = path.to_string_lossy();
    directories.iter().any(|directory| {
        let directory = normalize_path(directory);
        // A directory is not in itself, whether or not `ensure_under` is set.
        (!ensure_under || path != directory) && path.starts_with(&format!("{directory}/"))
    })
}

/// `File.mkdirs()`: whether the directory was created.
pub fn create_directories(path: &Path) -> bool {
    if exists(path) {
        return false;
    }
    if fs::create_dir(path).is_ok() {
        return true;
    }
    let Ok(canonical) = canonical(path) else {
        return false;
    };
    let Some(parent) = canonical.parent() else {
        return false;
    };
    (create_directories(parent) || exists(parent)) && fs::create_dir(&canonical).is_ok()
}

/// The files in a directory. Java also reads all names before it uses one.
pub fn entries(path: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_java_files() {
        assert_eq!(file_path("//a//b/"), Path::new("/a/b"));
        assert_eq!(file_path("//").as_os_str(), "");
        assert_eq!(file_path("/").as_os_str(), "/");
        assert_eq!(parent(Path::new("a")), None);
        assert_eq!(parent(Path::new("/a")), Some(Path::new("/")));
    }

    #[test]
    fn missing_ends_of_paths_are_resolved() {
        assert_eq!(canonical_path("/missing/./a/../b", None), "/missing/b");
        assert_eq!(canonical_path("a", Some("/missing")), "/missing/a");
        assert_eq!(canonical_path("", None), "/");
    }

    #[test]
    fn a_directory_is_not_in_itself() {
        let directories = ["/missing/a".to_owned()];
        assert!(is_path_in_directories("/missing/a/b", &directories, true));
        assert!(!is_path_in_directories("/missing/ab", &directories, false));
        assert!(!is_path_in_directories("/missing/a", &directories, false));
    }
}
