//! JNI bindings of `com.termux.shared.jni.SettingsJni`.

use std::ptr;

use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint, jintArray, jobjectArray, jsize, jstring};
use jni::JNIEnv;

use termux_app::{preferences, properties, settings};

use crate::read_java_string;
use crate::text_utils::{guarded, new_string, new_string_array, text_argument};

fn optional_text(env: &mut JNIEnv, text: &JString) -> Result<Option<String>, String> {
    if text.as_raw().is_null() {
        return Ok(None);
    }
    read_java_string(env, text).map(Some)
}

/// Returns each key followed by its value.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_SettingsJni_parseProperties(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let properties = properties::parse_utf16(&text_argument(env, &text)?)?;
        let length = properties.len() * 2;
        let array = env
            .new_object_array(length as jsize, "java/lang/String", JObject::null())
            .map_err(|error| error.to_string())?;
        let texts = properties.iter().flat_map(|(key, value)| [key, value]);
        for (index, text) in texts.enumerate() {
            let text = utf16_string(env, text).map_err(|error| error.to_string())?;
            env.set_object_array_element(&array, index as jsize, &text)
                .map_err(|error| error.to_string())?;
            let _ = env.delete_local_ref(text);
        }
        Ok(array.into_raw())
    })
}

/// Creates a Java string, also from text with half a surrogate pair.
fn utf16_string<'local>(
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

/// Returns null if there is no night mode to set.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_SettingsJni_nightModeForBlackUi(
    mut env: JNIEnv,
    _class: JClass,
    lower_case: JString,
    night_mode_set: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let lower_case = text_argument(env, &lower_case)?;
        properties::night_mode_for_black_ui(lower_case, night_mode_set != 0)?
            .map_or(Ok(ptr::null_mut()), |mode| new_string(env, &mode))
    })
}

/// Returns the type of the value, the value, and the error to log if any.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_SettingsJni_interpretProperty(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
    value: JString,
    lower_case: JString,
    home: JString,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let key = text_argument(env, &key)?;
        let value = optional_text(env, &value)?;
        let lower_case = optional_text(env, &lower_case)?;
        let home = text_argument(env, &home)?;
        let result = settings::interpret(key, value, lower_case, home)?;
        new_string_array(env, &result)
    })
}

/// Returns the default, minimum and maximum font size.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_SettingsJni_defaultFontSizes(
    mut env: JNIEnv,
    _class: JClass,
    dip_in_pixels: jfloat,
) -> jintArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let sizes: Vec<jint> = preferences::default_font_sizes(dip_in_pixels.into())?
            .into_iter()
            .map(|size| size as jint)
            .collect();
        let array = env
            .new_int_array(sizes.len() as jsize)
            .map_err(|error| error.to_string())?;
        env.set_int_array_region(&array, 0, &sizes)
            .map_err(|error| error.to_string())?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_SettingsJni_changedFontSize(
    mut env: JNIEnv,
    _class: JClass,
    font_size: jint,
    increase: jboolean,
    min: jint,
    max: jint,
) -> jint {
    guarded(&mut env, font_size, |_| {
        let size =
            preferences::changed_font_size(font_size.into(), increase != 0, min.into(), max.into());
        Ok(size? as jint)
    })
}
