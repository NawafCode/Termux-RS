//! `libtermux-bootstrap.so`: the bootstrap packages installed on first start.
//!
//! This is a library of its own, so the app maps the large archive only while
//! installing and the published terminal libraries do not contain it.

use std::ptr;

use jni::objects::JClass;
use jni::sys::jbyteArray;
use jni::JNIEnv;

static BOOTSTRAP_ZIP: &[u8] = include_bytes!(env!("BOOTSTRAP_ZIP_PATH"));

/// Returns a copy of the bootstrap ZIP, or null with a pending
/// `OutOfMemoryError` when the Java heap cannot hold it.
#[no_mangle]
pub extern "system" fn Java_com_termux_app_TermuxInstaller_getZip(
    env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    env.byte_array_from_slice(BOOTSTRAP_ZIP)
        .map_or(ptr::null_mut(), |array| array.into_raw())
}
