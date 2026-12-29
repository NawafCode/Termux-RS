//! What the system knows about users, processes and files.

use std::ffi::{CStr, CString};
use std::fs;
use std::io;
use std::mem::MaybeUninit;
use std::ptr;

/// The longest entry of the user database that is read.
const MAX_USER_ENTRY: usize = 64 * 1024;
/// The longest SELinux context that is read. The kernel allows a page.
const MAX_CONTEXT: usize = 4096;

/// The name of a user, such as `u0_a123` for an app.
pub fn user_name(uid: u32) -> Option<String> {
    let mut buffer: Vec<libc::c_char> = vec![0; 1024];
    loop {
        let mut entry = MaybeUninit::<libc::passwd>::uninit();
        let mut result = ptr::null_mut();
        // SAFETY: all pointers are valid for the call, and `buffer` has the given length.
        let error = unsafe {
            libc::getpwuid_r(
                uid,
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut result,
            )
        };
        if error == libc::ERANGE && buffer.len() < MAX_USER_ENTRY {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if error == libc::EINTR {
            continue;
        }
        if error != 0 || result.is_null() {
            return None;
        }
        // SAFETY: `result` is not null, so it points to `entry`, which the call has filled.
        // Its name is null or a C string in `buffer`.
        let name = unsafe { (*result).pw_name };
        if name.is_null() {
            return None;
        }
        // SAFETY: see above.
        let name = unsafe { CStr::from_ptr(name) };
        return Some(name.to_string_lossy().into_owned());
    }
}

/// The SELinux context of a process, or of this one.
pub fn process_context(pid: Option<i32>) -> Option<String> {
    let pid = pid.map_or("self".to_owned(), |pid| pid.to_string());
    context(&fs::read(format!("/proc/{pid}/attr/current")).ok()?)
}

/// The SELinux context of a file, or of the target of a link.
pub fn file_context(path: &str) -> Option<String> {
    context(&extended_attribute(path, c"security.selinux").ok()?)
}

fn extended_attribute(path: &str, name: &CStr) -> io::Result<Vec<u8>> {
    let path = CString::new(path)?;
    let mut value = vec![0_u8; MAX_CONTEXT];
    // SAFETY: both names are C strings, and `value` has the given length.
    let length = unsafe {
        libc::getxattr(
            path.as_ptr(),
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    let length = usize::try_from(length).map_err(|_| io::Error::last_os_error())?;
    value.truncate(length);
    Ok(value)
}

/// The text before the null byte that the kernel can add.
fn context(value: &[u8]) -> Option<String> {
    let text = value.split(|&byte| byte == 0).next().unwrap_or_default();
    let text = String::from_utf8_lossy(text);
    let text = text.trim_end_matches('\n');
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn users_have_names() {
        assert_eq!(Some("root"), user_name(0).as_deref());
        assert_eq!(None, user_name(u32::MAX - 7));
    }

    #[test]
    fn contexts_end_at_a_null_byte() {
        assert_eq!(Some("u:r:shell:s0"), context(b"u:r:shell:s0\0").as_deref());
        assert_eq!(Some("u:r:shell:s0"), context(b"u:r:shell:s0").as_deref());
        assert_eq!(Some("unconfined"), context(b"unconfined\n").as_deref());
        assert_eq!(None, context(b""));
        assert_eq!(None, context(b"\0"));
    }

    #[test]
    fn missing_processes_and_files_have_no_context() {
        assert_eq!(None, process_context(Some(i32::MAX)));
        assert_eq!(None, file_context("/does/not/exist"));
        assert_eq!(None, file_context("/\0"));
    }

    #[test]
    fn extended_attributes_are_read() {
        let path = std::env::temp_dir().join(format!("termux-xattr-{}", std::process::id()));
        fs::write(&path, "").unwrap();
        let c_path = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: the names are C strings, and the value has the given length.
        let set = unsafe {
            libc::setxattr(
                c_path.as_ptr(),
                c"user.test".as_ptr(),
                c"abc".as_ptr().cast(),
                4,
                0,
            )
        };
        let value = extended_attribute(path.to_str().unwrap(), c"user.test");
        fs::remove_file(&path).unwrap();
        // Not every file system has them.
        if set == 0 {
            assert_eq!(b"abc\0".as_slice(), value.unwrap());
        }
    }
}
