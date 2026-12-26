//! Checks, creates, copies, moves and deletes files.
//!
//! The behavior is that of the Java class `FileUtils`, down to the errors. The
//! Java class keeps its API and what works on Java objects: character sets,
//! serialization and the registry of errors.

mod delete;
mod error;
mod operations;
pub mod paths;
mod replace;
mod transfer;

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub use error::{Exception, FileError};
pub use operations::{Copy, Files, Permissions};

use crate::{file_names, shell_text};

/// Whether `path` is a directory, or a link to one, that this process may read.
pub fn is_readable_directory(path: &str) -> bool {
    let path = Path::new(path);
    paths::can_read(path) && paths::is_directory(path)
}

/// Removes repeated slashes, `./` and slashes at the end.
fn normalize_path(path: &str) -> String {
    // The port returns a `Result` only for rust-anything.
    file_names::normalize_path(path.to_owned()).unwrap_or_default()
}

/// The name of the program that has to run the file at `path`, or `None` if the file
/// runs by itself or cannot be read.
pub fn interpreter(path: &str) -> Option<String> {
    let mut header = [0; shell_text::HEADER_LENGTH];
    // One call, as in Java. A script is a regular file, so this reads all there is.
    let length = File::open(paths::file_path(path))
        .ok()?
        .read(&mut header)
        .ok()?;
    shell_text::interpreter(&header[..length])
}

/// What the app does for operations on files.
pub trait Host {
    fn log(&mut self, message: Log);

    /// Whether to look for old files in a directory. `None` stops the search before
    /// anything is deleted.
    fn accepts_directory(&mut self, path: &str) -> Option<bool>;
}

/// A message for the log.
pub enum Log {
    Verbose(String),
    Error(String),
    /// An error that is logged under the default tag of the app.
    UntaggedError(String),
}

/// Returns the type of the file, one of the constants in [`file_names`].
///
/// Returns `NO_EXIST` as well if the type cannot be found out.
pub fn file_type(host: &mut dyn Host, path: &str, follow_links: bool) -> i32 {
    if path.is_empty() {
        return file_names::NO_EXIST;
    }
    let result: io::Result<fs::Metadata> = if follow_links {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    };
    match result {
        Ok(metadata) => file_names::file_type_of_mode(metadata.mode().into())
            .map_or(file_names::UNKNOWN, |file_type| file_type as i32),
        Err(error) => {
            if error.raw_os_error() != Some(libc::ENOENT) {
                let call = if follow_links { "stat" } else { "lstat" };
                host.log(Log::UntaggedError(format!(
                    "Failed to get file type for file at path \"{path}\": Failed to run Os.{call}() on file at path \"{path}\": {}",
                    Exception::errno(call, &error).message
                )));
            }
            file_names::NO_EXIST
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_readable_directory;

    #[test]
    fn only_existing_directories_count() {
        assert!(is_readable_directory("/"));
        assert!(!is_readable_directory("/does/not/exist"));
        assert!(!is_readable_directory("/dev/null"));
        assert!(!is_readable_directory(""));
        assert!(!is_readable_directory("/\0"));
    }
}
