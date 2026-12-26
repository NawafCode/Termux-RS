//! Copies and deletes files like the Java libraries the app used before:
//! `java.nio.file.Files`, Guava's `MoreFiles` and Commons IO.

use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::error::Exception;
use super::paths::{can_write, canonical, create_directories, entries, exists, is_directory};
use super::replace::leads_to;

/// Copies a file or a link, but not a directory. The copy has the mode of the source, but not
/// its time.
pub fn copy_file(source: &Path, destination: &Path) -> Result<(), Exception> {
    let metadata = fs::symlink_metadata(source).map_err(|error| Exception::nio(source, &error))?;
    if metadata.is_symlink() {
        let target = fs::read_link(source).map_err(|error| Exception::nio(source, &error))?;
        return symlink(target, destination).map_err(|error| Exception::nio(destination, &error));
    }

    let mut input = File::open(source).map_err(|error| Exception::nio(source, &error))?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(metadata.mode() & 0o7777)
        .open(destination)
        .map_err(|error| Exception::nio(destination, &error))?;
    transfer(&mut input, &mut output).map_err(|error| {
        // A part of a file must not look like the copy.
        let _ = fs::remove_file(destination);
        Exception::nio(source, &error)
    })
}

/// Copies all bytes.
///
/// Not `std::io::copy()`, which may use `copy_file_range()`. The filter for system
/// calls of older Android versions can kill an app for a call it does not know.
fn transfer(input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0; 128 * 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(length) => output.write_all(&buffer[..length])?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Copies a directory with the times of its files. Links are followed.
///
/// `is_temporary` tells that the copy gets another name later. It then has everything that
/// was in the source, but nothing of the copy itself if that is in the source too.
pub fn copy_directory(
    source: &Path,
    destination: &Path,
    is_temporary: bool,
) -> Result<(), Exception> {
    check_source(source)?;
    let canonical_source = canonical(source)?;
    let canonical_destination = canonical(destination)?;
    // The destination can be below the source. What is copied there is not copied again.
    let mut excluded = Vec::new();
    // Compares text, so `/a` and `/ab` count as well.
    let (from, to) = (
        canonical_source.as_os_str(),
        canonical_destination.as_os_str(),
    );
    if !is_temporary && to.as_bytes().starts_with(from.as_bytes()) {
        for file in entries(source).unwrap_or_default() {
            if let Some(name) = file.file_name() {
                excluded.push(canonical(&destination.join(name))?);
            }
        }
    }
    let temporary = is_temporary.then_some(destination);
    copy_entries(source, destination, &excluded, temporary)
}

fn copy_entries(
    source: &Path,
    destination: &Path,
    excluded: &[PathBuf],
    temporary: Option<&Path>,
) -> Result<(), Exception> {
    let (from, to) = (source.display(), destination.display());
    let failed = |message: String| Err(Exception::io(message));
    let Ok(files) = entries(source) else {
        return failed(format!("Failed to list contents of {from}"));
    };
    if exists(destination) {
        if !is_directory(destination) {
            return failed(format!("Destination '{to}' exists but is not a directory"));
        }
    } else if !create_directories(destination) && !is_directory(destination) {
        return failed(format!("Destination '{to}' directory cannot be created"));
    }
    if !can_write(destination) {
        return failed(format!("Destination '{to}' cannot be written to"));
    }
    for file in files {
        let Some(name) = file.file_name() else {
            continue;
        };
        let copy = destination.join(name);
        if !excluded.is_empty() && excluded.contains(&canonical(&file)?) {
            continue;
        }
        if is_directory(&file) {
            if temporary.is_some_and(|temporary| leads_to(&file, temporary)) {
                continue;
            }
            copy_entries(&file, &copy, excluded, temporary)?;
        } else {
            copy_contents(&file, &copy)?;
        }
    }
    copy_time(source, destination);
    Ok(())
}

/// Fails if the source is gone, which happens if it was in a destination that was overwritten.
pub fn check_source(source: &Path) -> Result<(), Exception> {
    if exists(source) {
        return Ok(());
    }
    Err(Exception::new(
        "java.io.FileNotFoundException",
        format!("Source '{}' does not exist", source.display()),
    ))
}

/// Copies the contents and time of a file. The copy has the default mode.
pub fn copy_contents(source: &Path, destination: &Path) -> Result<(), Exception> {
    if is_directory(destination) {
        return Err(Exception::io(format!(
            "Destination '{}' exists but is a directory",
            destination.display()
        )));
    }
    let input = File::open(source).map_err(|error| Exception::open(source, &error))?;
    let mut output =
        File::create(destination).map_err(|error| Exception::open(destination, &error))?;
    let length = |path: &Path| fs::metadata(path).map_or(0, |metadata| metadata.len());
    transfer(&mut input.take(length(source)), &mut output)
        .map_err(|error| Exception::io(super::error::errno_text(&error)))?;
    let (expected, actual) = (length(source), length(destination));
    if expected != actual {
        return Err(Exception::io(format!(
            "Failed to copy full contents from '{}' to '{}' Expected length: {expected} Actual: {actual}",
            source.display(),
            destination.display()
        )));
    }
    copy_time(source, destination);
    Ok(())
}

/// Sets the modification time, in milliseconds as Java does. Failures are ignored.
fn copy_time(source: &Path, destination: &Path) {
    let (Ok(metadata), Ok(path)) = (
        fs::metadata(source),
        CString::new(destination.as_os_str().as_bytes()),
    ) else {
        return;
    };
    let access = libc::timespec {
        tv_sec: 0,
        tv_nsec: libc::UTIME_OMIT,
    };
    let modification = libc::timespec {
        tv_sec: metadata.mtime() as _,
        tv_nsec: (metadata.mtime_nsec() / 1_000_000 * 1_000_000) as _,
    };
    let times = [access, modification];
    // SAFETY: the path is a valid C string and `times` has the two entries the call reads.
    unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), times.as_ptr(), 0) };
}

/// Deletes a file, or a directory with everything in it. Links are not followed.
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
    // Guava opens the parent first, which fails if the app may not read it.
    fs::read_dir(parent).map_err(|error| Exception::nio(parent, &error))?;
    deletion_result(path, delete_tree(path))
}

/// Deletes everything in a directory.
pub fn delete_contents(path: &Path) -> Result<(), Exception> {
    let files = entries(path).map_err(|error| Exception::nio(path, &error))?;
    deletion_result(
        path,
        files.iter().flat_map(|file| delete_tree(file)).collect(),
    )
}

fn deletion_result(path: &Path, failures: Vec<Exception>) -> Result<(), Exception> {
    if failures.is_empty() {
        return Ok(());
    }
    Err(Exception::undeleted(path, failures))
}

/// Deletes as much as possible and returns what failed.
///
/// Guava deletes relative to an open directory, so the errors show only the name of a file.
fn delete_tree(path: &Path) -> Vec<Exception> {
    let name = path.file_name().map_or(path, Path::new);
    let is_directory = fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir());
    let result = if is_directory {
        match entries(path) {
            Ok(files) => {
                let failures: Vec<_> = files.iter().flat_map(|file| delete_tree(file)).collect();
                if !failures.is_empty() {
                    return failures;
                }
            }
            Err(error) => return vec![Exception::nio(name, &error)],
        }
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    };
    result
        .err()
        .map(|error| Exception::nio(name, &error))
        .into_iter()
        .collect()
}
