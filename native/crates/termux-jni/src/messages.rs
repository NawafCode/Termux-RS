//! JNI bindings of `com.termux.shared.jni.MessagesJni`.
//!
//! Text crosses as UTF-16, so that half a surrogate pair is kept.

use std::ptr;

use jni::objects::{JCharArray, JClass, JObjectArray, JString};
use jni::sys::{jboolean, jint, jintArray, jsize, jstring};
use jni::JNIEnv;

use termux_app::messages::{self, ErrorText, Text};

use crate::text_utils::{guarded, text_argument, utf16_string};

/// Returns `None` for null.
fn read_text(env: &mut JNIEnv, text: &JString) -> jni::errors::Result<Option<Text>> {
    if text.as_raw().is_null() {
        return Ok(None);
    }
    let chars: JCharArray = env
        .call_method(text, "toCharArray", "()[C", &[])?
        .l()?
        .into();
    let mut units = vec![0; env.get_array_length(&chars)? as usize];
    env.get_char_array_region(&chars, 0, &mut units)?;
    env.delete_local_ref(chars)?;
    Ok(Some(units))
}

fn required_text(env: &mut JNIEnv, text: &JString) -> Result<Text, String> {
    read_text(env, text)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "NullPointerException: text".to_owned())
}

/// Null is no texts, and "null" as an element, as when Java appends it.
fn read_texts(env: &mut JNIEnv, array: &JObjectArray) -> jni::errors::Result<Vec<Text>> {
    if array.as_raw().is_null() {
        return Ok(Vec::new());
    }
    (0..env.get_array_length(array)?)
        .map(|index| {
            let text = JString::from(env.get_object_array_element(array, index)?);
            let units = read_text(env, &text)?;
            env.delete_local_ref(text)?;
            Ok(units.unwrap_or_else(|| messages::utf16("null")))
        })
        .collect()
}

/// Runs `call` and returns its text as a Java string.
fn returning_text(
    env: &mut JNIEnv,
    call: impl FnOnce(&mut JNIEnv) -> Result<Text, String>,
) -> jstring {
    guarded(env, ptr::null_mut(), |env| {
        let text = call(env)?;
        utf16_string(env, &text)
            .map(|string| string.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_maxConsecutiveBackticks(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jint {
    guarded(&mut env, 0, |env| {
        Ok(messages::longest_backticks(&required_text(env, &text)?) as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_markdownCode(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
    block: jboolean,
) -> jstring {
    returning_text(&mut env, |env| {
        Ok(messages::code(&required_text(env, &text)?, block != 0))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_markdownLink(
    mut env: JNIEnv,
    _class: JClass,
    label: JString,
    url: JString,
) -> jstring {
    returning_text(&mut env, |env| {
        Ok(messages::link(
            &required_text(env, &label)?,
            &required_text(env, &url)?,
        ))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_stackTraces(
    mut env: JNIEnv,
    _class: JClass,
    label: JString,
    stack_traces: JObjectArray,
    markdown: jboolean,
) -> jstring {
    returning_text(&mut env, |env| {
        let label = required_text(env, &label)?;
        let traces = read_texts(env, &stack_traces).map_err(|error| error.to_string())?;
        Ok(if markdown != 0 {
            messages::stack_traces_report(&label, &traces)
        } else {
            messages::stack_traces_log(&label, &traces)
        })
    })
}

fn read_error(
    env: &mut JNIEnv,
    kind: &JString,
    code: jint,
    message: &JString,
    stack_traces: &JObjectArray,
) -> Result<ErrorText, String> {
    Ok(ErrorText {
        kind: required_text(env, kind)?,
        code,
        message: read_text(env, message).map_err(|error| error.to_string())?,
        stack_traces: read_texts(env, stack_traces).map_err(|error| error.to_string())?,
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_errorLog(
    mut env: JNIEnv,
    _class: JClass,
    kind: JString,
    code: jint,
    message: JString,
    stack_traces: JObjectArray,
) -> jstring {
    returning_text(&mut env, |env| {
        Ok(read_error(env, &kind, code, &message, &stack_traces)?.log())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_minimalErrorLog(
    mut env: JNIEnv,
    _class: JClass,
    kind: JString,
    code: jint,
    message: JString,
) -> jstring {
    returning_text(&mut env, |env| {
        let error = read_error(env, &kind, code, &message, &JObjectArray::default())?;
        Ok(error.minimal_log())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_errorMarkdown(
    mut env: JNIEnv,
    _class: JClass,
    kind: JString,
    code: jint,
    message: JString,
    stack_traces: JObjectArray,
) -> jstring {
    returning_text(&mut env, |env| {
        Ok(read_error(env, &kind, code, &message, &stack_traces)?.markdown())
    })
}

/// Returns where the parts of the message end.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_MessagesJni_logPartEnds(
    mut env: JNIEnv,
    _class: JClass,
    message: JString,
    max_entry_size: jint,
) -> jintArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        // Half a surrogate pair is read as one `?`, which leaves the positions as they are.
        let message = text_argument(env, &message)?;
        let ends: Vec<jint> = messages::log_part_ends(message, max_entry_size.into())?
            .into_iter()
            .map(|end| end as jint)
            .collect();
        let array = env
            .new_int_array(ends.len() as jsize)
            .map_err(|error| error.to_string())?;
        env.set_int_array_region(&array, 0, &ends)
            .map_err(|error| error.to_string())?;
        Ok(array.into_raw())
    })
}
