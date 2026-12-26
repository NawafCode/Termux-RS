//! JNI bindings of `com.termux.shared.net.socket.local.LocalSocketManager`.
//!
//! Every function returns a `JniResult`. When a Java exception is pending the
//! result is null, and the Java wrappers turn the exception into a result.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use jni::errors::Error;
use jni::objects::{JByteArray, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jint, jlong, jobject};
use jni::JNIEnv;

use termux_core::local_socket::{self, SocketError};

use crate::{read_java_string, throw_runtime};

const JNI_RESULT_CLASS: &str = "com/termux/shared/jni/models/JniResult";

/// Why an operation produced no value.
enum Failure {
    Socket(SocketError),
    Jni(String),
}

impl From<SocketError> for Failure {
    fn from(error: SocketError) -> Self {
        Self::Socket(error)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Jni(error.to_string())
    }
}

/// Runs `operation` and converts its outcome to a `JniResult`, whose `intData`
/// is the returned number.
fn respond<'local>(
    env: &mut JNIEnv<'local>,
    title: &JString,
    operation: impl FnOnce(&mut JNIEnv<'local>) -> Result<jint, Failure>,
) -> jobject {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let result = operation(env);
        // No other JNI call is allowed while an exception is pending.
        if env.exception_check().unwrap_or(true) {
            return Ok(ptr::null_mut());
        }
        create_result(env, title, result)
    }));
    let message = match outcome {
        Ok(Ok(object)) => return object,
        Ok(Err(message)) => message,
        Err(_) => "native panic in a local socket call".to_owned(),
    };
    if !env.exception_check().unwrap_or(true) {
        throw_runtime(env, &message);
    }
    ptr::null_mut()
}

fn create_result(
    env: &mut JNIEnv,
    title: &JString,
    result: Result<jint, Failure>,
) -> Result<jobject, String> {
    let (retval, errno, message, int_data) = match result {
        Ok(value) => (0, 0, String::new(), value),
        Err(Failure::Socket(error)) => {
            let message = if title.as_raw().is_null() {
                error.message
            } else {
                format!("{}: {}", read_java_string(env, title)?, error.message)
            };
            (-1, error.errno, message, 0)
        }
        Err(Failure::Jni(message)) => return Err(message),
    };

    let message = env.new_string(message).map_err(|e| e.to_string())?;
    env.new_object(
        JNI_RESULT_CLASS,
        "(IILjava/lang/String;I)V",
        &[
            JValue::Int(retval),
            JValue::Int(errno),
            JValue::Object(&message),
            JValue::Int(int_data),
        ],
    )
    .map(JObject::into_raw)
    .map_err(|e| format!("failed to create JniResult: {e}"))
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_createServerSocketNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    path: JByteArray,
    backlog: jint,
) -> jobject {
    respond(&mut env, &title, |env| {
        let path = if path.as_raw().is_null() {
            None
        } else {
            Some(env.convert_byte_array(&path)?)
        };
        Ok(local_socket::create_server(path.as_deref(), backlog)?)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_closeSocketNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
) -> jobject {
    respond(&mut env, &title, |_| {
        local_socket::close(fd)?;
        Ok(0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_acceptNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
) -> jobject {
    respond(&mut env, &title, |_| Ok(local_socket::accept(fd)?))
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_readNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    data: JByteArray,
    deadline: jlong,
) -> jobject {
    respond(&mut env, &title, |env| {
        local_socket::check_read_fd(fd)?;
        if data.as_raw().is_null() {
            return Err(SocketError::new("readNative(): data passed is null").into());
        }
        let mut buffer = vec![0u8; env.get_array_length(&data)? as usize];
        let mut filled = 0;
        let result = local_socket::read(fd, &mut buffer, deadline, &mut filled);
        // Java also gets the bytes that arrived before a failure.
        let received: Vec<i8> = buffer[..filled].iter().map(|byte| *byte as i8).collect();
        env.set_byte_array_region(&data, 0, &received)?;
        result?;
        Ok(filled as jint)
    })
}

/// Stores the text in the first element of `text`, also after a failure.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_readTextNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    text: JObjectArray,
    deadline: jlong,
) -> jobject {
    respond(&mut env, &title, |env| {
        let mut received = String::new();
        let result = local_socket::read_text(fd, deadline, &mut received);
        let received = env.new_string(received)?;
        env.set_object_array_element(&text, 0, received)?;
        result?;
        Ok(0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_sendNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    data: JByteArray,
    deadline: jlong,
) -> jobject {
    respond(&mut env, &title, |env| {
        local_socket::check_send_fd(fd)?;
        if data.as_raw().is_null() {
            return Err(SocketError::new("sendNative(): data passed is null").into());
        }
        let data = env.convert_byte_array(&data)?;
        local_socket::send(fd, &data, deadline)?;
        Ok(0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_availableNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
) -> jobject {
    respond(&mut env, &title, |_| Ok(local_socket::available(fd)?))
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_setSocketReadTimeoutNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    timeout: jint,
) -> jobject {
    respond(&mut env, &title, |_| {
        local_socket::set_read_timeout(fd, timeout)?;
        Ok(0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_setSocketSendTimeoutNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    timeout: jint,
) -> jobject {
    respond(&mut env, &title, |_| {
        local_socket::set_send_timeout(fd, timeout)?;
        Ok(0)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_net_socket_local_LocalSocketManager_getPeerCredNative(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
    fd: jint,
    peer_cred: JObject,
) -> jobject {
    respond(&mut env, &title, |env| {
        local_socket::check_peer_fd(fd)?;
        if peer_cred.as_raw().is_null() {
            return Err(SocketError::new("getPeerCredNative(): peerCred passed is null").into());
        }
        let peer = local_socket::peer_credentials(fd)?;
        for (field, value) in [("pid", peer.pid), ("uid", peer.uid), ("gid", peer.gid)] {
            env.set_field(&peer_cred, field, "I", JValue::Int(value))?;
        }
        if let Some(process) = peer.process {
            for (field, value) in [("pname", process.name), ("cmdline", process.cmdline)] {
                let value = env.new_string(value)?;
                env.set_field(
                    &peer_cred,
                    field,
                    "Ljava/lang/String;",
                    JValue::Object(&value),
                )?;
            }
        }
        Ok(0)
    })
}
