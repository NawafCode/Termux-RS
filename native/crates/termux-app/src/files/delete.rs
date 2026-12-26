//! Deletes files like Guava's `MoreFiles`, which the app used before.
//!
//! Everything is deleted relative to open directories, and links are never followed. If
//! another program replaces a directory with a link meanwhile, nothing behind it is lost.

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;

use super::error::Exception;

/// Deletes a file, or a directory with everything in it.
pub fn delete(path: &Path) -> Result<(), Exception> {
    let parent = match path.parent() {
        None => {
            return Err(Exception::new(
                "java.nio.file.FileSystemException",
                format!("{}: can't delete recursively", path.display()),
            ))
        }
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
    };
    // This fails if the app may not read the parent, as in Guava.
    let directory = open_path(parent).map_err(|error| Exception::nio(parent, &error))?;
    let name = path.components().next_back().map(|name| name.as_os_str());
    let failures = match c_string(name.unwrap_or_default()) {
        Ok(name) => delete_all(directory.as_raw_fd(), vec![name]),
        Err(error) => vec![Exception::nio(path, &error)],
    };
    result(path, failures)
}

/// Deletes everything in a directory.
pub fn delete_contents(path: &Path) -> Result<(), Exception> {
    let failed = |error| Exception::nio(path, &error);
    let directory = Directory::new(open_path(path).map_err(failed)?).map_err(failed)?;
    let names = directory.names().map_err(failed)?;
    result(path, delete_all(directory.fd(), names))
}

fn result(path: &Path, failures: Vec<Exception>) -> Result<(), Exception> {
    if failures.is_empty() {
        return Ok(());
    }
    Err(Exception::undeleted(path, failures))
}

/// A directory of which the content is being deleted.
struct Level {
    name: CString,
    directory: Directory,
    names: std::vec::IntoIter<CString>,
    /// Whether something in it is left, so that it cannot be deleted.
    is_kept: bool,
}

/// Deletes as much as possible and returns what failed, with only the names of files.
///
/// Does not call itself for directories in directories, as a deep tree would fill the stack.
fn delete_all(root: RawFd, names: Vec<CString>) -> Vec<Exception> {
    let mut failures = Vec::new();
    let mut failed = |name: &CStr, error: io::Error| {
        failures.push(Exception::nio(
            Path::new(OsStr::from_bytes(name.to_bytes())),
            &error,
        ));
    };
    let mut root_names = names.into_iter();
    let mut levels: Vec<Level> = Vec::new();
    loop {
        let (parent, next) = match levels.last_mut() {
            Some(level) => (level.directory.fd(), level.names.next()),
            None => (root, root_names.next()),
        };
        if let Some(name) = next {
            match open_or_delete(parent, &name) {
                Ok(None) => {}
                Ok(Some((directory, names))) => levels.push(Level {
                    name,
                    directory,
                    names: names.into_iter(),
                    is_kept: false,
                }),
                Err(error) => {
                    failed(&name, error);
                    if let Some(level) = levels.last_mut() {
                        level.is_kept = true;
                    }
                }
            }
            continue;
        }
        let Some(done) = levels.pop() else {
            return failures;
        };
        let parent = levels.last().map_or(root, |level| level.directory.fd());
        let is_kept = done.is_kept
            || unlink(parent, &done.name, libc::AT_REMOVEDIR)
                .map_err(|error| failed(&done.name, error))
                .is_err();
        if let Some(level) = levels.last_mut() {
            level.is_kept |= is_kept;
        }
    }
}

/// Deletes a file that is not a directory. Opens a directory and returns what is in it.
fn open_or_delete(parent: RawFd, name: &CStr) -> io::Result<Option<(Directory, Vec<CString>)>> {
    if !is_directory(parent, name) {
        return unlink(parent, name, 0).map(|()| None);
    }
    // Fails if it is a link by now.
    let directory = Directory::new(open(parent, name, libc::O_NOFOLLOW)?)?;
    let names = directory.names()?;
    Ok(Some((directory, names)))
}

fn c_string(text: &OsStr) -> io::Result<CString> {
    Ok(CString::new(text.as_bytes())?)
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

fn open_path(path: &Path) -> io::Result<OwnedFd> {
    open(libc::AT_FDCWD, &c_string(path.as_os_str())?, 0)
}

fn open(parent: RawFd, name: &CStr, flags: libc::c_int) -> io::Result<OwnedFd> {
    let flags = flags | libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    // SAFETY: `name` is a valid C string for the duration of the call.
    let fd = check(unsafe { libc::openat(parent, name.as_ptr(), flags) })?;
    // SAFETY: the descriptor is new, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn unlink(parent: RawFd, name: &CStr, flags: libc::c_int) -> io::Result<()> {
    // SAFETY: `name` is a valid C string for the duration of the call.
    check(unsafe { libc::unlinkat(parent, name.as_ptr(), flags) }).map(|_| ())
}

fn is_directory(parent: RawFd, name: &CStr) -> bool {
    // SAFETY: `stat` is plain data for which zeros are valid.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    let flags = libc::AT_SYMLINK_NOFOLLOW;
    // SAFETY: `name` is a valid C string and `stat` can be written to.
    let result = unsafe { libc::fstatat(parent, name.as_ptr(), &mut stat, flags) };
    // The constants of `libc` have another type on 32 bit Android.
    const TYPE_MASK: u32 = 0o170_000;
    const DIRECTORY: u32 = 0o040_000;
    result == 0 && stat.st_mode & TYPE_MASK == DIRECTORY
}

/// An open directory.
struct Directory(NonNull<libc::DIR>);

impl Directory {
    fn new(fd: OwnedFd) -> io::Result<Self> {
        let fd = fd.into_raw_fd();
        // SAFETY: the descriptor is open and belongs to the new stream if this succeeds.
        match NonNull::new(unsafe { libc::fdopendir(fd) }) {
            Some(directory) => Ok(Self(directory)),
            None => {
                let error = io::Error::last_os_error();
                // SAFETY: the call failed, so the descriptor still belongs to this function.
                drop(unsafe { OwnedFd::from_raw_fd(fd) });
                Err(error)
            }
        }
    }

    fn fd(&self) -> RawFd {
        // SAFETY: the stream is open.
        unsafe { libc::dirfd(self.0.as_ptr()) }
    }

    /// The names in the directory, without `.` and `..`.
    fn names(&self) -> io::Result<Vec<CString>> {
        let mut names = Vec::new();
        loop {
            clear_errno();
            // SAFETY: the stream is open and only used by this thread.
            let entry = unsafe { libc::readdir(self.0.as_ptr()) };
            if entry.is_null() {
                let error = io::Error::last_os_error();
                return match error.raw_os_error() {
                    None | Some(0) => Ok(names),
                    _ => Err(error),
                };
            }
            // SAFETY: the entry is valid until the next call, and its name ends with a zero.
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if !matches!(name.to_bytes(), b"." | b"..") {
                names.push(name.to_owned());
            }
        }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // SAFETY: the stream is open, and nothing uses it afterwards.
        unsafe { libc::closedir(self.0.as_ptr()) };
    }
}

/// `readdir()` shows an error only in `errno`, which it does not change otherwise.
fn clear_errno() {
    // SAFETY: the pointer is to the variable of this thread.
    unsafe {
        #[cfg(target_os = "android")]
        let errno = libc::__errno();
        #[cfg(not(target_os = "android"))]
        let errno = libc::__errno_location();
        *errno = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A new directory of this test. Fails if it exists.
    fn new_directory(name: &str) -> PathBuf {
        let name = format!("termux-delete-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn a_deep_tree_is_deleted_with_a_small_stack() {
        let root = new_directory("deep");
        let mut parent = open_path(&root).unwrap();
        for _ in 0..800 {
            // SAFETY: the name is a valid C string.
            check(unsafe { libc::mkdirat(parent.as_raw_fd(), c"d".as_ptr(), 0o700) }).unwrap();
            parent = open(parent.as_raw_fd(), c"d", 0).unwrap();
        }
        drop(parent);
        let path = root.join("d");
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || assert_eq!(delete(&path), Ok(())))
            .unwrap()
            .join()
            .unwrap();
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn a_directory_that_becomes_a_link_is_not_followed() {
        let root = new_directory("race");
        let (outside, tree) = (root.join("outside"), root.join("tree"));
        fs::create_dir(&outside).unwrap();
        fs::create_dir(&tree).unwrap();
        fs::write(outside.join("file"), "text").unwrap();
        let inside = tree.join("sub");
        let is_done = AtomicBool::new(false);
        let is_kept = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !is_done.load(Ordering::Relaxed) {
                    let _ = fs::create_dir(&inside);
                    let _ = fs::remove_dir(&inside);
                    let _ = symlink(&outside, &inside);
                    let _ = fs::remove_file(&inside);
                }
            });
            let is_kept = (0..20_000).all(|_| {
                let _ = delete_contents(&tree);
                outside.join("file").exists()
            });
            is_done.store(true, Ordering::Relaxed);
            is_kept
        });
        assert!(is_kept);
        assert_eq!(delete(&root), Ok(()));
    }

    #[test]
    fn what_cannot_be_deleted_is_named() {
        let root = new_directory("missing");
        let error = delete(&root.join("file")).unwrap_err();
        assert_eq!(error.suppressed[0].message, "file");
        assert!(delete(&root.join("directory/file")).is_err());
        fs::remove_dir(&root).unwrap();
    }
}
