//! JNI bindings of `com.termux.shared.jni.InterfaceJni`.

use std::ptr;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jfloat, jint, jintArray, jlong, jobjectArray, jsize, jstring};
use jni::JNIEnv;

use termux_app::{interface_logic, layout_logic};

use crate::text_utils::{guarded, new_string, new_string_array, text_argument};

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_longPressTimeout<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    duration: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::long_press_timeout(duration.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_longPressRepeatDelay<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    old: jint,
    new: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::long_press_repeat_delay(old.into(), new.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_extraKeyTouch<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    action: jint,
    y: jfloat,
    has_popup: jboolean,
    popup_shown: jboolean,
    long_press_count: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::extra_key_touch(
            action.into(),
            y.into(),
            has_popup != 0,
            popup_shown != 0,
            long_press_count.into(),
        )? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_tapSpecialButton<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    state: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::tap_special_button(state.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_holdSpecialButton<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    state: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::hold_special_button(state.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_readSpecialButton<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    state: jint,
    use_up: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::read_special_button(state.into(), use_up != 0)? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_macroKeys<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let text = text_argument(env, &text)?;
        let texts = interface_logic::macro_keys(text)?;
        new_string_array(env, &texts)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_extraKeyMetaState<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    ctrl: jboolean,
    alt: jboolean,
    shift: jboolean,
    function: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(
            interface_logic::extra_key_meta_state(ctrl != 0, alt != 0, shift != 0, function != 0)?
                as jint,
        )
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_toolbarHeight<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    default_height: jfloat,
    rows: jint,
    scale_factor: jfloat,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(
            interface_logic::toolbar_height(
                default_height.into(),
                rows.into(),
                scale_factor.into(),
            )? as jint,
        )
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_sessionLabel<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    position: jint,
    name: JString<'local>,
    title: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let name = text_argument(env, &name)?;
        let title = text_argument(env, &title)?;
        let text = interface_logic::session_label(position.into(), name, title)?;
        new_string(env, &text)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_sessionLabelBoldLength<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    position: jint,
    name: JString<'local>,
) -> jint {
    guarded(&mut env, 0, |env| {
        let name = text_argument(env, &name)?;
        Ok(interface_logic::session_label_bold_length(position.into(), name)? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_sessionLabelStyle<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    running: jboolean,
    exit_status: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::session_label_style(running != 0, exit_status.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_sessionToast<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    index: jint,
    has_name: jboolean,
    name: JString<'local>,
    title: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let name = text_argument(env, &name)?;
        let title = text_argument(env, &title)?;
        let text = interface_logic::session_toast(index.into(), has_name != 0, name, title)?;
        new_string(env, &text)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_nextSession<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    index: jint,
    size: jint,
    forward: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::next_session(index.into(), size.into(), forward != 0)? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_sessionAfterRemoval<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    index: jint,
    size: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::session_after_removal(index.into(), size.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_closesWhenFinished<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    is_television: jboolean,
    sessions: jint,
    exit_status: jint,
    has_pending_result: jboolean,
) -> jboolean {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::closes_when_finished(
            is_television != 0,
            sessions.into(),
            exit_status.into(),
            has_pending_result != 0,
        )?
        .into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_keyboardShortcut<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    key_code: jint,
    character: jint,
    character_with_shift: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::keyboard_shortcut(
            key_code.into(),
            character.into(),
            character_with_shift.into(),
        )? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_volumeKey<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    disabled: jboolean,
    from_keyboard: jboolean,
    key_code: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(
            interface_logic::volume_key(disabled != 0, from_keyboard != 0, key_code.into())?
                as jint,
        )
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_fnKey<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    code_point: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::fn_key(code_point.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_fontSizeStep<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    scale: jfloat,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::font_size_step(scale.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_softKeyboardToggle<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    toggle_disables: jboolean,
    is_disabled: jboolean,
    is_enabled_in_settings: jboolean,
    show_with_delay: jboolean,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(interface_logic::soft_keyboard_toggle(
            toggle_disables != 0,
            is_disabled != 0,
            is_enabled_in_settings != 0,
            show_with_delay != 0,
        )? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_bottomMargin<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    window_left: jint,
    window_top: jint,
    window_right: jint,
    window_bottom: jint,
    view_left: jint,
    view_bottom: jint,
    bottom_margin: jint,
    since_reset: jlong,
    since_extra_reset: jlong,
) -> jintArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let changes: Vec<jint> = layout_logic::bottom_margin(
            window_left.into(),
            window_top.into(),
            window_right.into(),
            window_bottom.into(),
            view_left.into(),
            view_bottom.into(),
            bottom_margin.into(),
            since_reset,
            since_extra_reset,
        )?
        .into_iter()
        .map(|value| value as jint)
        .collect();
        let array = env
            .new_int_array(changes.len() as jsize)
            .map_err(|error| error.to_string())?;
        env.set_int_array_region(&array, 0, &changes)
            .map_err(|error| error.to_string())?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_InterfaceJni_fullScreenHeight<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    full_height: jint,
    usable_height: jint,
    nav_bar_height: jint,
) -> jint {
    guarded(&mut env, full_height, |_| {
        Ok(layout_logic::full_screen_height(
            full_height.into(),
            usable_height.into(),
            nav_bar_height.into(),
        )? as jint)
    })
}
