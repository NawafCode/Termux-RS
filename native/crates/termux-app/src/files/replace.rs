//! What must be known before a file takes the place of another one.
//!
//! A file can have several paths that are not links: directories are mounted at two places
//! (`/data/data` and `/data/user/0`), and shared storage ignores the case of letters.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::error::Exception;
use super::paths::{canonical, check_access, parent};

fn directory_of(path: &Path) -> &Path {
    parent(path).unwrap_or(Path::new("."))
}

fn are_same(first: io::Result<fs::Metadata>, second: io::Result<fs::Metadata>) -> bool {
    let id = |metadata: fs::Metadata| (metadata.dev(), metadata.ino());
    matches!((first.map(id), second.map(id)), (Ok(first), Ok(second)) if first == second)
}

/// Whether both paths lead to the same file. Links are files of their own.
pub fn is_same_file(first: &Path, second: &Path) -> bool {
    are_same(fs::symlink_metadata(first), fs::symlink_metadata(second))
}

/// Whether both paths lead to the same file, after links are followed.
pub fn leads_to(path: &Path, file: &Path) -> bool {
    are_same(fs::metadata(path), fs::metadata(file))
}

/// Whether the paths of a file differ only in the directories before its name.
pub fn is_same_entry(first: &Path, second: &Path) -> bool {
    first.file_name() == second.file_name() && leads_to(directory_of(first), directory_of(second))
}

/// Whether a file has other names that keep its content when this one is deleted.
pub fn has_hard_links(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_dir() && metadata.nlink() > 1)
}

/// Whether the file at `path`, which does not have to exist, is somewhere in `directory`.
pub fn contains(directory: &Path, path: &Path) -> bool {
    let (Ok(resolved), Ok(parent)) = (canonical(directory), canonical(directory_of(path))) else {
        return false;
    };
    parent
        .ancestors()
        .any(|parent| parent == resolved || is_same_file(parent, directory))
}

/// The path of a file without links and `..` before its name, so that it stays valid when
/// other files are renamed. A link at the end stays.
pub fn resolve_directory(path: &Path) -> Result<PathBuf, Exception> {
    match path.file_name() {
        Some(name) => Ok(canonical(directory_of(path))?.join(name)),
        None => canonical(path),
    }
}

/// Whether there is a directory at the path, and not a link to one.
pub fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Fails like deleting the file would if its directory does not allow it.
pub fn check_replaceable(path: &Path) -> Result<(), Exception> {
    let parent = directory_of(path);
    fs::read_dir(parent).map_err(|error| Exception::nio(parent, &error))?;
    check_access(parent, libc::W_OK | libc::X_OK).map_err(|error| {
        let name = path.file_name().map_or(path, Path::new);
        Exception::undeleted(path, vec![Exception::nio(name, &error)])
    })
}

/// A path in the directory of `path` at which there is no file.
pub fn temporary_path(path: &Path) -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    loop {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!(".termux-{}-{count}.tmp", std::process::id());
        let temporary = directory_of(path).join(name);
        if fs::symlink_metadata(&temporary).is_err() {
            return temporary;
        }
    }
}

/// Shows an error on the temporary file as one on the file it is for.
pub fn with_path(mut exception: Exception, temporary: &Path, path: &Path) -> Exception {
    let (from, to) = (temporary.to_string_lossy(), path.to_string_lossy());
    exception.message = exception.message.replace(&*from, &to);
    exception
}
