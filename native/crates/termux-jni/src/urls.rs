//! JNI binding of `com.termux.shared.termux.data.TermuxUrlUtils`.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use jni::objects::{JClass, JObject, JString};
use jni::sys::{jobjectArray, jsize};
use jni::JNIEnv;

use termux_core::urls;

use crate::{read_java_string, throw_runtime};

/// Returns the distinct URLs of `text` as a `String[]`, in order of appearance.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_termux_data_TermuxUrlUtils_findUrlsNative(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jobjectArray {
    if text.as_raw().is_null() {
        let _ = env.throw_new("java/lang/NullPointerException", "text");
        return ptr::null_mut();
    }
    let result = catch_unwind(AssertUnwindSafe(|| find_urls(&mut env, &text)))
        .unwrap_or_else(|_| Err("native panic while searching for URLs".to_owned()));
    result.unwrap_or_else(|message| {
        if !env.exception_check().unwrap_or(true) {
            throw_runtime(&mut env, &message);
        }
        ptr::null_mut()
    })
}

fn find_urls(env: &mut JNIEnv, text: &JString) -> Result<jobjectArray, String> {
    let urls = urls::find_urls(read_java_string(env, text)?)?;
    let array = env
        .new_object_array(urls.len() as jsize, "java/lang/String", JObject::null())
        .map_err(|error| error.to_string())?;
    for (index, url) in urls.iter().enumerate() {
        let url = env.new_string(url).map_err(|error| error.to_string())?;
        env.set_object_array_element(&array, index as jsize, &url)
            .map_err(|error| error.to_string())?;
        // A transcript can hold more URLs than the local reference table.
        let _ = env.delete_local_ref(url);
    }
    Ok(array.into_raw())
}
