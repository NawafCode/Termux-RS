//! JNI bindings of `com.termux.shared.jni.ShellJni`.

use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::ptr;

use jni::objects::{JClass, JIntArray, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jintArray, jsize, jstring};
use jni::JNIEnv;

use termux_app::shell_text;
use termux_core::process::{self, Event, Process, Stream};

use crate::read_string_array;
use crate::settings::optional_text;
use crate::text_utils::{guarded, new_string, text_argument};

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_ShellJni_isVariableName<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    name: JString<'local>,
) -> jboolean {
    guarded(&mut env, 0, |env| {
        let name = text_argument(env, &name)?;
        Ok(shell_text::is_variable_name(name)?.into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_ShellJni_dotEnvLine<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    name: JString<'local>,
    value: JString<'local>,
    escaped: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let name = text_argument(env, &name)?;
        let value = text_argument(env, &value)?;
        new_string(env, &shell_text::dot_env_line(name, value, escaped != 0)?)
    })
}

/// Returns null if the file runs by itself or cannot be read.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_ShellJni_interpreter<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        match termux_app::files::interpreter(&path) {
            Some(name) => new_string(env, &name),
            None => Ok(ptr::null_mut()),
        }
    })
}

/// Returns the process id and the pipes for stdin, stdout and stderr, or only the `errno`.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_ShellJni_spawn<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    command: JObjectArray<'local>,
    environment: JObjectArray<'local>,
    directory: JString<'local>,
) -> jintArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let command = read_string_array(env, &command)?;
        let environment = read_string_array(env, &environment)?;
        let directory = text_argument(env, &directory)?;
        let result = match process::spawn(&command, &environment, &directory) {
            Ok(Process {
                pid,
                stdin,
                stdout,
                stderr,
            }) => vec![
                pid,
                stdin.into_raw_fd(),
                stdout.into_raw_fd(),
                stderr.into_raw_fd(),
            ],
            Err(error) => vec![error.raw_os_error().unwrap_or(libc::EINVAL)],
        };
        let array = env
            .new_int_array(result.len() as jsize)
            .map_err(|error| error.to_string())?;
        env.set_int_array_region(&array, 0, &result)
            .map_err(|error| error.to_string())?;
        Ok(array.into_raw())
    })
}

/// Reports to the `NativeProcess` until the command ended and its output is read.
/// Takes over the pipes. `stdin` is only used if there is a text for it.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_ShellJni_collect<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    process: JObject<'local>,
    pid: jint,
    pipes: JIntArray<'local>,
    input: JString<'local>,
    by_line: jboolean,
) {
    guarded(&mut env, (), |env| {
        let mut fds = [0; 3];
        env.get_int_array_region(&pipes, 0, &mut fds)
            .map_err(|error| error.to_string())?;
        // SAFETY: Java passes each descriptor from `spawn` once and does not use it again.
        // It keeps `stdin` if there is no input, and passes -1.
        let own = |fd| unsafe { OwnedFd::from_raw_fd(fd) };
        let (stdout, stderr) = (own(fds[1]), own(fds[2]));
        let stdin = (fds[0] >= 0).then(|| own(fds[0]));
        let input = optional_text(env, &input)?;
        let input = stdin.zip(input.map(String::into_bytes));
        process::collect(pid, input, stdout, stderr, by_line != 0, |event| {
            // An exception stays pending, so that the caller in Java gets it.
            report(env, &process, event).ok()
        })
        .map_err(|error| error.to_string())
    });
}

fn report(env: &mut JNIEnv, process: &JObject, event: Event) -> jni::errors::Result<()> {
    match event {
        Event::Ended => {
            env.call_method(process, "onEnded", "()V", &[])?;
        }
        Event::Exit(code) => {
            env.call_method(process, "onExit", "(I)V", &[JValue::Int(code)])?;
        }
        Event::Output(stream, lines) => {
            let lines = env.new_string(lines)?;
            let is_error = JValue::Bool((stream == Stream::Stderr).into());
            env.call_method(
                process,
                "onOutput",
                "(ZLjava/lang/String;)V",
                &[is_error, JValue::Object(&lines)],
            )?;
            env.delete_local_ref(lines)?;
        }
    }
    Ok(())
}
