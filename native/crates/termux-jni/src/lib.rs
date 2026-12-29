//! JNI bridge for the Termux Rust core.
//!
//! This crate exports the same native symbols that the former
//! `terminal-emulator/src/main/jni/termux.c` provided, so
//! `com.termux.terminal.JNI` keeps working without changes:
//!
//! * `Java_com_termux_terminal_JNI_createSubprocess`
//! * `Java_com_termux_terminal_JNI_setPtyWindowSize`
//! * `Java_com_termux_terminal_JNI_setPtyUTF8Mode`
//! * `Java_com_termux_terminal_JNI_waitFor`
//! * `Java_com_termux_terminal_JNI_close`
//!
//! The `emulator` module additionally exposes the native facade for the Rust
//! `TerminalEmulator` (`Java_com_termux_terminal_JNI_emulator*` and
//! `Java_com_termux_terminal_JNI_createEmulator`).

mod android_log;
mod app;
mod emulator;
mod fair_mutex;
mod files;
mod interface;
mod local_socket;
mod messages;
mod renderer;
mod session;
mod settings;
mod shell;
mod text_utils;
mod urls;
mod view;

use std::ffi::c_void;
use std::os::fd::{IntoRawFd, RawFd};
use std::panic::{catch_unwind, AssertUnwindSafe};

use jni::objects::{JByteArray, JClass, JIntArray, JObjectArray, JString};
use jni::sys::{jint, JavaVM, JNI_VERSION_1_6};
use jni::JNIEnv;

use termux_core::pty::{self, SpawnOptions};

/// Initializes the native library when loaded by ART (`System.loadLibrary("termux")`).
#[no_mangle]
pub extern "system" fn JNI_OnLoad(_vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    android_log::init();
    JNI_VERSION_1_6
}

/// Java exception class used by the original native code for every failure.
const RUNTIME_EXCEPTION: &str = "java/lang/RuntimeException";

/// Throws a `RuntimeException`, ignoring the (unlikely) case where throwing
/// itself fails because the JVM is already in an error state.
fn throw_runtime(env: &mut JNIEnv, message: &str) {
    let _ = env.throw_new(RUNTIME_EXCEPTION, message);
}

/// Reads a Java string as standard UTF-8.
///
/// JNI's `GetStringUTFChars` exposes a Modified UTF-8 (CESU-8) view of the
/// string, which cannot represent supplementary code points as valid UTF-8.
/// Asking the JVM for `String.getBytes()` avoids that mismatch and matches the
/// conversion the original `local-socket.cpp` helper used.
///
/// The temporary `byte[]` local reference is deleted before returning so loops
/// over large string arrays cannot overflow ART's local reference table.
fn read_java_string(env: &mut JNIEnv, value: &JString) -> Result<String, String> {
    if value.as_raw().is_null() {
        return Err("received a null Java string".to_string());
    }

    let result = env
        .call_method(value, "getBytes", "()[B", &[])
        .map_err(|error| format!("String.getBytes() failed: {error}"))?;
    let bytes_obj = result
        .l()
        .map_err(|error| format!("String.getBytes() returned a non-object: {error}"))?;
    let bytes_array: JByteArray = bytes_obj.into();
    let converted = env
        .convert_byte_array(&bytes_array)
        .map_err(|error| format!("failed to read String.getBytes() result: {error}"));
    let _ = env.delete_local_ref(bytes_array);
    let bytes = converted?;

    String::from_utf8(bytes).map_err(|error| format!("Java string is not valid UTF-8: {error}"))
}

/// Reads a Java `String[]`, treating a null array as empty.
///
/// Deletes each element's JNI local reference as soon as it is converted so
/// large environment arrays (250+ entries) cannot overflow the 512-entry JNI
/// local reference table on Android API 21–25.
fn read_string_array(env: &mut JNIEnv, array: &JObjectArray) -> Result<Vec<String>, String> {
    if array.as_raw().is_null() {
        return Ok(Vec::new());
    }

    let length = env
        .get_array_length(array)
        .map_err(|error| format!("failed to read Java array length: {error}"))?;

    let mut values = Vec::with_capacity(length as usize);
    for index in 0..length {
        let element = env
            .get_object_array_element(array, index)
            .map_err(|error| format!("failed to read Java array element {index}: {error}"))?;

        if element.as_raw().is_null() {
            values.push(String::new());
            continue;
        }

        let element = JString::from(element);
        let read_result = read_java_string(env, &element);
        let _ = env.delete_local_ref(element);
        values.push(read_result?);
    }

    Ok(values)
}

/// Writes the child process id into the single-element `int[]` supplied by Java.
fn write_process_id(env: &mut JNIEnv, array: &JIntArray, pid: jint) -> Result<(), String> {
    if array.as_raw().is_null() {
        return Err("processIdArray must not be null".to_string());
    }

    env.set_int_array_region(array, 0, &[pid])
        .map_err(|error| format!("failed to write the child process id: {error}"))
}

/// Creates a subprocess attached to a new pseudoterminal.
///
/// Mirrors `JNI.createSubprocess`: returns the PTY master file descriptor and
/// stores the child pid in `processIdArray[0]`. On failure a
/// `RuntimeException` is thrown and `-1` is returned.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_createSubprocess(
    mut env: JNIEnv,
    _class: JClass,
    command: JString,
    cwd: JString,
    arguments: JObjectArray,
    environment: JObjectArray,
    process_id_array: JIntArray,
    rows: jint,
    columns: jint,
    cell_width: jint,
    cell_height: jint,
) -> jint {
    let result = create_subprocess(
        &mut env,
        &command,
        &cwd,
        &arguments,
        &environment,
        &process_id_array,
        rows,
        columns,
        cell_width,
        cell_height,
    );

    match result {
        Ok(fd) => fd,
        Err(message) => {
            // Match the old native code: on failure the pid array contains 0
            // and a RuntimeException describes the problem.
            let _ = write_process_id(&mut env, &process_id_array, 0);
            throw_runtime(&mut env, &message);
            -1
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn create_subprocess(
    env: &mut JNIEnv,
    command: &JString,
    cwd: &JString,
    arguments: &JObjectArray,
    environment: &JObjectArray,
    process_id_array: &JIntArray,
    rows: jint,
    columns: jint,
    cell_width: jint,
    cell_height: jint,
) -> Result<jint, String> {
    let command = read_java_string(env, command)?;
    let cwd = read_java_string(env, cwd)?;
    let args = read_string_array(env, arguments)?;
    let environment = read_string_array(env, environment)?;

    let options = SpawnOptions {
        command,
        cwd,
        args,
        env: environment,
        rows: rows as u16,
        cols: columns as u16,
        cell_width: cell_width as u16,
        cell_height: cell_height as u16,
    };

    let spawned = catch_unwind(AssertUnwindSafe(|| pty::spawn(&options)))
        .map_err(|_| "native panic while creating the PTY subprocess".to_string())?
        .map_err(|error| format!("failed to create the PTY subprocess: {error}"))?;

    let (master, pid) = spawned.into_parts();
    let fd = master.into_raw_fd();

    if let Err(message) = write_process_id(env, process_id_array, pid) {
        // The Java caller will never see the descriptor, so close it here
        // instead of leaking it.
        pty::close(fd);
        return Err(message);
    }

    Ok(fd)
}

/// Updates the window size of a PTY.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_setPtyWindowSize(
    _env: JNIEnv,
    _class: JClass,
    fd: jint,
    rows: jint,
    columns: jint,
    cell_width: jint,
    cell_height: jint,
) {
    // The original implementation ignored ioctl failures as well: resizing is
    // best-effort and must not crash the UI thread.
    let _ = pty::resize(
        fd as RawFd,
        rows as u16,
        columns as u16,
        cell_width as u16,
        cell_height as u16,
    );
}

/// Enables UTF-8 mode on an existing PTY.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_setPtyUTF8Mode(
    _env: JNIEnv,
    _class: JClass,
    fd: jint,
) {
    let _ = pty::set_utf8_mode(fd as RawFd);
}

/// Waits for the process to finish and returns its exit status.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_waitFor(
    _env: JNIEnv,
    _class: JClass,
    pid: jint,
) -> jint {
    pty::wait_for(pid)
}

/// Closes a file descriptor through `close(2)`.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_close(_env: JNIEnv, _class: JClass, fd: jint) {
    pty::close(fd as RawFd);
}
