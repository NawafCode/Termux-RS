//! JNI bindings of the functions behind `KeyHandler`, `WcWidth`, `TerminalColors`,
//! `TerminalColorScheme`, `ArgumentTokenizer` and `DataUtils`.
//!
//! The Java classes keep their API and call `com.termux.shared.jni.TextUtilsJni`
//! or `com.termux.terminal.JNI`.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use jni::objects::{JByteArray, JClass, JIntArray, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jobjectArray, jsize, jstring};
use jni::JNIEnv;

use termux_core::emulator::{self, TerminalColors};
use termux_core::{arguments, conversions, key_codes, wcwidth};

use crate::{read_java_string, read_string_array, throw_runtime};

/// Exceptions a port can name at the start of its error, as `Name: message`.
const EXCEPTIONS: [&str; 4] = [
    "ArithmeticException",
    "IllegalArgumentException",
    "NullPointerException",
    "StringIndexOutOfBoundsException",
];

/// Runs `call` and throws its error, or a panic, as a Java exception.
pub(crate) fn guarded<'local, T>(
    env: &mut JNIEnv<'local>,
    default: T,
    call: impl FnOnce(&mut JNIEnv<'local>) -> Result<T, String>,
) -> T {
    catch_unwind(AssertUnwindSafe(|| call(env)))
        .unwrap_or_else(|_| Err("native panic in a text function".to_owned()))
        .unwrap_or_else(|error| {
            throw(env, &error);
            default
        })
}

fn throw(env: &mut JNIEnv, error: &str) {
    if env.exception_check().unwrap_or(true) {
        return;
    }
    match error.split_once(": ") {
        Some((name, message)) if EXCEPTIONS.contains(&name) => {
            let _ = env.throw_new(format!("java/lang/{name}"), message);
        }
        _ => throw_runtime(env, error),
    }
}

pub(crate) fn text_argument(env: &mut JNIEnv, text: &JString) -> Result<String, String> {
    if text.as_raw().is_null() {
        return Err("NullPointerException: text".to_owned());
    }
    read_java_string(env, text)
}

pub(crate) fn new_string(env: &mut JNIEnv, text: &str) -> Result<jstring, String> {
    env.new_string(text)
        .map(JString::into_raw)
        .map_err(|error| error.to_string())
}

pub(crate) fn new_string_array(
    env: &mut JNIEnv,
    values: &[String],
) -> Result<jobjectArray, String> {
    let array = env
        .new_object_array(values.len() as jsize, "java/lang/String", JObject::null())
        .map_err(|error| error.to_string())?;
    for (index, value) in values.iter().enumerate() {
        let value = env.new_string(value).map_err(|error| error.to_string())?;
        env.set_object_array_element(&array, index as jsize, &value)
            .map_err(|error| error.to_string())?;
        // The array can be longer than the local reference table.
        let _ = env.delete_local_ref(value);
    }
    Ok(array.into_raw())
}

/// Creates a Java string, also from text with half a surrogate pair.
pub(crate) fn utf16_string<'local>(
    env: &mut JNIEnv<'local>,
    text: &[u16],
) -> jni::errors::Result<JObject<'local>> {
    if let Ok(text) = String::from_utf16(text) {
        return env.new_string(text).map(JObject::from);
    }
    let chars = env.new_char_array(text.len() as jsize)?;
    env.set_char_array_region(&chars, 0, text)?;
    let string = env.new_object("java/lang/String", "([C)V", &[JValue::Object(&chars)])?;
    env.delete_local_ref(chars)?;
    Ok(string)
}

/// Returns null for a key that has no code of its own.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_keyHandlerGetCode(
    mut env: JNIEnv,
    _class: JClass,
    key_code: jint,
    key_mode: jint,
    cursor_app: jboolean,
    keypad_application: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let code = key_codes::find_code(
            key_code.into(),
            key_mode.into(),
            cursor_app != 0,
            keypad_application != 0,
        )?;
        code.map_or(Ok(ptr::null_mut()), |code| new_string(env, &code))
    })
}

/// Returns null for an unknown termcap name.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_keyHandlerGetCodeFromTermcap(
    mut env: JNIEnv,
    _class: JClass,
    termcap: JString,
    cursor_app: jboolean,
    keypad_application: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        if termcap.as_raw().is_null() {
            return Ok(ptr::null_mut());
        }
        let termcap = read_java_string(env, &termcap)?;
        emulator::get_code_from_termcap(&termcap, cursor_app != 0, keypad_application != 0)
            .map_or(Ok(ptr::null_mut()), |code| new_string(env, &code))
    })
}

/// Returns the widths of all code points, see [`wcwidth::packed_widths`].
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_characterWidths(
    mut env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        env.byte_array_from_slice(&wcwidth::packed_widths())
            .map(JByteArray::into_raw)
            .map_err(|error| error.to_string())
    })
}

/// Returns 0 for a text that is not a color. Colors are never 0.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_parseColor(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jint {
    guarded(&mut env, 0, |env| {
        Ok(TerminalColors::parse(&text_argument(env, &text)?).unwrap_or(0))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_perceivedBrightness(
    mut env: JNIEnv,
    _class: JClass,
    color: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(TerminalColors::perceived_brightness(color))
    })
}

/// Returns `cursor` if it is visible on the background.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_cursorColor(
    mut env: JNIEnv,
    _class: JClass,
    background: jint,
    cursor: jint,
) -> jint {
    guarded(&mut env, cursor, |_| {
        Ok(emulator::cursor_color_for_background(background).unwrap_or(cursor))
    })
}

/// Sets `colors` from keys that are followed by their value. Also sets them if
/// an entry is invalid, up to that one.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_updateColorScheme(
    mut env: JNIEnv,
    _class: JClass,
    entries: JObjectArray,
    colors: JIntArray,
) {
    guarded(&mut env, (), |env| {
        let entries = read_string_array(env, &entries)?;
        let mut scheme = *TerminalColors::default_colors();
        let entries = entries
            .chunks_exact(2)
            .map(|entry| (entry[0].as_str(), entry[1].as_str()));
        let result = emulator::update_color_scheme(&mut scheme, entries);
        env.set_int_array_region(&colors, 0, &scheme)
            .map_err(|error| error.to_string())?;
        result
    });
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_TextUtilsJni_tokenizeArguments(
    mut env: JNIEnv,
    _class: JClass,
    arguments: JString,
    stringify: jboolean,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let arguments = text_argument(env, &arguments)?;
        let tokens = arguments::tokenize_arguments(arguments, stringify != 0)?;
        new_string_array(env, &tokens)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_TextUtilsJni_parseFloat(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
    default: jfloat,
) -> jfloat {
    guarded(&mut env, default, |env| {
        let value = text_argument(env, &value)?;
        Ok(conversions::get_float_from_string(value, default.into())? as jfloat)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_TextUtilsJni_parseInt(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
    default: jint,
) -> jint {
    guarded(&mut env, default, |env| {
        let value = text_argument(env, &value)?;
        Ok(conversions::get_int_from_string(value, default.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_TextUtilsJni_bytesToHex(
    mut env: JNIEnv,
    _class: JClass,
    bytes: JByteArray,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        if bytes.as_raw().is_null() {
            return Err("NullPointerException: bytes".to_owned());
        }
        let bytes = env
            .convert_byte_array(&bytes)
            .map_err(|error| error.to_string())?;
        let hex = conversions::bytes_to_hex(bytes.into_iter().map(i64::from).collect())?;
        new_string(env, &hex)
    })
}
