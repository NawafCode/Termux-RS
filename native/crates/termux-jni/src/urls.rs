//! JNI binding of `com.termux.shared.termux.data.TermuxUrlUtils`.

use std::ptr;

use jni::objects::{JClass, JString};
use jni::sys::jobjectArray;
use jni::JNIEnv;

use termux_core::urls;

use crate::text_utils::{guarded, new_string_array, text_argument};

/// Returns the distinct URLs of `text` as a `String[]`, in order of appearance.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_termux_data_TermuxUrlUtils_findUrlsNative(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let urls = urls::find_urls(text_argument(env, &text)?)?;
        new_string_array(env, &urls)
    })
}
