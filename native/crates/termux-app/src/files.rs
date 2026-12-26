//! Questions about files.

use std::ffi::CString;
use std::fs;

/// Whether `path` is a directory, or a link to one, that this process may read.
pub fn is_readable_directory(path: &str) -> bool {
    let Ok(c_path) = CString::new(path) else {
        return false;
    };
    // SAFETY: `c_path` is a valid C string for the duration of the call.
    let readable = unsafe { libc::access(c_path.as_ptr(), libc::R_OK) } == 0;
    readable && fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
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
