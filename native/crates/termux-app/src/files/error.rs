//! What went wrong with a file, in the words of the Java classes.

use std::io;
use std::path::Path;

/// A Java exception to attach to an error.
#[derive(Clone, Debug, PartialEq)]
pub struct Exception {
    pub class: &'static str,
    pub message: String,
    /// The failures behind this one, when several files are involved.
    pub suppressed: Vec<Exception>,
}

impl Exception {
    pub fn new(class: &'static str, message: String) -> Self {
        Self {
            class,
            message,
            suppressed: Vec::new(),
        }
    }

    pub fn io(message: String) -> Self {
        Self::new("java.io.IOException", message)
    }

    /// The exception of `java.nio.file` for a failed system call on `path`.
    pub fn nio(path: &Path, error: &io::Error) -> Self {
        let path = path.to_string_lossy();
        let class = match error.raw_os_error() {
            Some(libc::EACCES) => "java.nio.file.AccessDeniedException",
            Some(libc::ENOENT) => "java.nio.file.NoSuchFileException",
            Some(libc::EEXIST) => "java.nio.file.FileAlreadyExistsException",
            Some(libc::ENOTEMPTY) => "java.nio.file.DirectoryNotEmptyException",
            _ => {
                return Self::new(
                    "java.nio.file.FileSystemException",
                    format!("{path}: {}", description(error)),
                )
            }
        };
        Self::new(class, path.into_owned())
    }

    /// The exception of Guava for a file of which `failures` are left.
    pub fn undeleted(path: &Path, failures: Vec<Exception>) -> Self {
        Self {
            class: "java.nio.file.FileSystemException",
            message: format!(
                "{}: failed to delete one or more files; see suppressed exceptions for details",
                path.display()
            ),
            suppressed: failures,
        }
    }

    /// The exception of `java.io` for a file that cannot be opened.
    pub fn open(path: &Path, error: &io::Error) -> Self {
        Self::new(
            "java.io.FileNotFoundException",
            format!("{}: open failed: {}", path.display(), errno_text(error)),
        )
    }

    /// The exception of `java.io` for a file that cannot be written to.
    pub fn write(error: &io::Error) -> Self {
        Self::io(format!("write failed: {}", errno_text(error)))
    }

    /// The exception of `android.system.Os` for a failed system call.
    pub fn errno(call: &str, error: &io::Error) -> Self {
        Self::new(
            "android.system.ErrnoException",
            format!("{call} failed: {}", errno_text(error)),
        )
    }
}

/// The text of `strerror()`.
pub fn description(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rsplit_once(" (os error ") {
        Some((description, _)) => description.to_owned(),
        None => text,
    }
}

/// An error as Android's `ErrnoException` shows it, such as `ENOENT (No such file or directory)`.
pub fn errno_text(error: &io::Error) -> String {
    let code = error.raw_os_error().unwrap_or(0);
    let name = match code {
        libc::EPERM => "EPERM",
        libc::ENOENT => "ENOENT",
        libc::EIO => "EIO",
        libc::ENXIO => "ENXIO",
        libc::EACCES => "EACCES",
        libc::EBUSY => "EBUSY",
        libc::EEXIST => "EEXIST",
        libc::EXDEV => "EXDEV",
        libc::ENOTDIR => "ENOTDIR",
        libc::EISDIR => "EISDIR",
        libc::EINVAL => "EINVAL",
        libc::ENFILE => "ENFILE",
        libc::EMFILE => "EMFILE",
        libc::ETXTBSY => "ETXTBSY",
        libc::EFBIG => "EFBIG",
        libc::ENOSPC => "ENOSPC",
        libc::EROFS => "EROFS",
        libc::EMLINK => "EMLINK",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::ELOOP => "ELOOP",
        libc::EDQUOT => "EDQUOT",
        _ => return format!("errno {code} ({})", description(error)),
    };
    format!("{name} ({})", description(error))
}

/// An error of the Java classes `FileUtilsErrno` and `FunctionErrno`.
#[derive(Debug)]
pub struct Errno {
    kind: &'static str,
    code: i32,
    /// The arguments are numbered, like `%1$s`.
    message: &'static str,
}

const fn file(code: i32, message: &'static str) -> Errno {
    Errno {
        kind: "FileUtils Error",
        code,
        message,
    }
}

const fn function(code: i32, message: &'static str) -> Errno {
    Errno {
        kind: "Function Error",
        code,
        message,
    }
}

pub const NULL_OR_EMPTY_PARAMETER: Errno = function(
    100,
    "The %1$s parameter passed to \"%2$s\" is null or empty.",
);
pub const INVALID_PARAMETER: Errno = function(
    104,
    "The %1$s parameter passed to \"%2$s\" is invalid.\"%3$s\"",
);
pub const FILE_NOT_FOUND: Errno = file(150, "The %1$s not found at path \"%2$s\".");
pub const NON_REGULAR_FILE: Errno = file(152, "Non-regular file found at %1$s path \"%2$s\".");
pub const NON_DIRECTORY_FILE: Errno = file(154, "Non-directory file found at %1$s path \"%2$s\".");
pub const NOT_ALLOWED_FILE_TYPE: Errno = file(
    158,
    "The %1$s found at path \"%2$s\" of type \"%3$s\" is not one of allowed file types \"%4$s\".",
);
pub const NON_EMPTY_DIRECTORY: Errno =
    file(159, "The %1$s directory at path \"%2$s\" is not empty.");
pub const CREATING_FAILED: Errno = file(200, "Creating %1$s at path \"%2$s\" failed.");
pub const CREATING_FAILED_WITH_EXCEPTION: Errno = file(
    201,
    "Creating %1$s at path \"%2$s\" failed.\nException: %3$s",
);
pub const CANNOT_OVERWRITE_NON_SYMLINK: Errno = file(202, "Cannot overwrite %1$s while creating symlink at \"%2$s\" to \"%3$s\" since destination file type \"%4$s\" is not a symlink.");
pub const WRITING_TEXT_FAILED: Errno = file(
    351,
    "Writing text to %1$s at path \"%2$s\" failed.\nException: %3$s",
);
pub const CREATING_SYMLINK_FAILED: Errno = file(
    203,
    "Creating %1$s at path \"%2$s\" to \"%3$s\" failed.\nException: %4$s",
);
pub const COPYING_OR_MOVING_FAILED: Errno = file(
    250,
    "%1$s from \"%2$s\" to \"%3$s\" failed.\nException: %4$s",
);
pub const SAME_PATH: Errno = file(
    251,
    "%1$s from \"%2$s\" to \"%3$s\" cannot be done since they point to the same path.",
);
pub const CANNOT_OVERWRITE_DIFFERENT_TYPE: Errno = file(252, "Cannot overwrite %1$s while %2$s it from \"%3$s\" to \"%4$s\" since destination file type \"%5$s\" is different from source file type \"%6$s\".");
pub const CANNOT_MOVE_INTO_ITSELF: Errno = file(
    253,
    "Cannot move %1$s from \"%2$s\" to \"%3$s\" since destination is a subdirectory of the source.",
);
pub const CANNOT_OVERWRITE_DIRECTORY_OF_SOURCE: Errno = file(254, "Cannot overwrite %1$s while %2$s it from \"%3$s\" to \"%4$s\" since the destination contains the source.");
pub const DELETING_FAILED: Errno = file(
    301,
    "Deleting %1$s at path \"%2$s\" failed.\nException: %3$s",
);
pub const CLEARING_FAILED: Errno = file(
    302,
    "Clearing %1$s at path \"%2$s\" failed.\nException: %3$s",
);
pub const STILL_EXISTS_AFTER_DELETING: Errno = file(
    303,
    "The %1$s still exists after deleting it from \"%2$s\".",
);
pub const INVALID_PERMISSIONS: Errno = file(400, "The file permission string to check is invalid.");
pub const NOT_READABLE: Errno = file(
    401,
    "The %1$s at path \"%2$s\" is not readable. Permission Denied.",
);
pub const NOT_WRITABLE: Errno = file(
    403,
    "The %1$s at path \"%2$s\" is not writable. Permission Denied.",
);
pub const NOT_EXECUTABLE: Errno = file(
    405,
    "The %1$s at path \"%2$s\" is not executable. Permission Denied.",
);

/// A failed operation. Java turns it into a `com.termux.shared.errors.Error`.
#[derive(Debug, PartialEq)]
pub struct FileError {
    pub kind: &'static str,
    pub code: i32,
    pub message: String,
    pub label: Option<String>,
    pub exception: Option<Box<Exception>>,
}

impl Errno {
    pub fn error(&self, arguments: &[&str]) -> FileError {
        FileError {
            kind: self.kind,
            code: self.code,
            message: self.format(arguments),
            label: None,
            exception: None,
        }
    }

    /// An error on a file that is described by `label`, which the callers can show.
    pub fn labelled(&self, label: String, path: &str) -> FileError {
        FileError {
            label: Some(label.clone()),
            ..self.error(&[&label, path])
        }
    }

    /// An error with the message of the exception as the last argument.
    pub fn caused_by(&self, arguments: &[&str], exception: Exception) -> FileError {
        let mut error = self.error(&[arguments, &[exception.message.as_str()]].concat());
        error.exception = Some(Box::new(exception));
        error
    }

    fn format(&self, arguments: &[&str]) -> String {
        let mut parts = self.message.split('%');
        let mut message = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            // The number of an argument has one digit.
            let argument = part
                .split_once("$s")
                .and_then(|(number, text)| Some((number.parse::<usize>().ok()?, text)));
            match argument.map(|(number, text)| (arguments.get(number - 1), text)) {
                Some((Some(argument), text)) => {
                    message.push_str(argument);
                    message.push_str(text);
                }
                // Java shows the message as it is if an argument is missing.
                _ => return format!("{}: [{}]", self.message, arguments.join(", ")),
            }
        }
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_filled_in_once() {
        let error = FILE_NOT_FOUND.error(&["%2$s", "/a%"]);
        assert_eq!(error.message, "The %2$s not found at path \"/a%\".");
    }

    #[test]
    fn missing_arguments_leave_the_message_as_it_is() {
        let error = NOT_ALLOWED_FILE_TYPE.error(&["a", "b", "c"]);
        assert!(error.message.ends_with("types \"%4$s\".: [a, b, c]"));
    }

    #[test]
    fn errors_of_the_system_are_named() {
        let error = io::Error::from_raw_os_error(libc::ENOENT);
        assert_eq!(errno_text(&error), "ENOENT (No such file or directory)");
        let missing = Exception::nio(Path::new("/a"), &error);
        assert_eq!(missing.message, "/a");
    }
}
