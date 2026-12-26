//! `libtermux-bootstrap.so`: the bootstrap packages installed on first start.
//!
//! This is a library of its own, so the app maps the large archive only while
//! installing and the published terminal libraries do not contain it.

use std::ptr;

use jni::objects::JClass;
use jni::sys::jobject;
use jni::JNIEnv;

static BOOTSTRAP_ZIP: &[u8] = include_bytes!(env!("BOOTSTRAP_ZIP_PATH"));

/// Returns a `ByteBuffer` over the bootstrap ZIP in this library, without a copy.
/// The memory is read-only, so Java must not write to it.
#[no_mangle]
pub extern "system" fn Java_com_termux_app_TermuxInstaller_getZip(
    mut env: JNIEnv,
    _class: JClass,
) -> jobject {
    // SAFETY: the static lives as long as the library, which is never unloaded, and
    // `TermuxInstaller` only gives out a read-only view of the buffer.
    unsafe { env.new_direct_byte_buffer(BOOTSTRAP_ZIP.as_ptr().cast_mut(), BOOTSTRAP_ZIP.len()) }
        .map_or(ptr::null_mut(), |buffer| buffer.into_raw())
}
