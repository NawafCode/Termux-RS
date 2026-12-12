//! JNI facade for the Rust terminal session — the native side of the
//! threading-model replacement in `TerminalSession.java`.
//!
//! The Java side keeps the public `TerminalSession` API. The three IO threads
//! (reader, writer, waiter) and the PTY file descriptor now live in Rust:
//!
//! * the Java poller thread blocks in `sessionWaitEvent`,
//! * the main thread pulls PTY output with `sessionReadAvailable` and feeds
//!   the emulator (emulation and callbacks stay on the main thread), and
//! * user input goes through `sessionWrite`.
//!
//! Every session is owned by a global registry keyed by a `jlong` handle.
//! `sessionShutdown` stops the threads; `sessionDestroy` shuts down and
//! removes the entry.

use std::collections::HashMap;
use std::os::fd::{FromRawFd, OwnedFd};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use jni::objects::{JByteArray, JByteBuffer, JClass, JObject};
use jni::sys::{jint, jlong};
use jni::JNIEnv;

use termux_core::session::{SessionEvent, TerminalSession};

use crate::throw_runtime;

/// Event codes returned by `sessionWaitEvent`, mirrored in
/// `TerminalSession.java` and `JNI.java`.
pub const EVENT_CLOSED: jint = 0;
pub const EVENT_INPUT_AVAILABLE: jint = 1;
pub const EVENT_PROCESS_EXITED: jint = 2;

fn registry() -> &'static Mutex<HashMap<i64, Arc<TerminalSession>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<i64, Arc<TerminalSession>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Looks up a session and clones its `Arc`; the caller must not hold the
/// result while blocking (see `sessionWaitEvent`).
fn lookup(handle: i64) -> Result<Arc<TerminalSession>, String> {
    registry()
        .lock()
        .map_err(|_| "the session registry lock is poisoned".to_string())?
        .get(&handle)
        .cloned()
        .ok_or_else(|| format!("no session with handle {handle}"))
}

/// Creates a native session owning the given PTY master descriptor and starts
/// the IO threads. Returns the session handle, or 0 after throwing.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionCreate(
    mut env: JNIEnv,
    _class: JClass,
    fd: jint,
    pid: jint,
) -> jlong {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<i64, String> {
        // SAFETY: the Java caller transfers ownership of the descriptor.
        let master = unsafe { OwnedFd::from_raw_fd(fd) };
        let session = TerminalSession::new(master, pid)
            .map_err(|error| format!("failed to start the terminal session: {error}"))?;
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        registry()
            .lock()
            .map_err(|_| "the session registry lock is poisoned".to_string())?
            .insert(handle, Arc::new(session));
        Ok(handle)
    }));

    match result {
        Ok(Ok(handle)) => handle,
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            0
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while creating the session");
            0
        }
    }
}

/// Blocks until the next session event, or returns `EVENT_CLOSED` once the
/// session is shut down. Called from the dedicated Java poller thread.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionWaitEvent(
    _env: JNIEnv,
    _class: JClass,
    session: jlong,
) -> jint {
    // Do not hold the registry lock while blocked in wait_event: shutdown
    // only touches the sender side, but destroy needs the registry lock.
    let result =
        lookup(session).map(
            |entry| match catch_unwind(AssertUnwindSafe(|| entry.wait_event())) {
                Ok(SessionEvent::InputAvailable) => EVENT_INPUT_AVAILABLE,
                Ok(SessionEvent::Exited(_)) => EVENT_PROCESS_EXITED,
                Ok(SessionEvent::Closed) => EVENT_CLOSED,
                Err(_) => EVENT_CLOSED,
            },
        );

    match result {
        Ok(event) => event,
        // The session handle was freed while the poller was still running.
        Err(_) => EVENT_CLOSED,
    }
}

/// Copies queued PTY output into the direct `buffer` without blocking.
/// Returns the number of bytes copied, 0 when the queue is empty, or -1 when
/// closed.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionReadAvailableBuffer(
    mut env: JNIEnv,
    _class: JClass,
    session: jlong,
    buffer: JObject,
    length: jint,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<jint, String> {
        let entry = lookup(session)?;
        if length <= 0 || buffer.as_raw().is_null() {
            return Ok(0);
        }
        let buffer = JByteBuffer::from(buffer);
        let address = env
            .get_direct_buffer_address(&buffer)
            .map_err(|error| format!("the buffer is not a direct ByteBuffer: {error}"))?;
        if address.is_null() {
            return Err("the direct buffer has a null address".to_string());
        }
        let capacity = env
            .get_direct_buffer_capacity(&buffer)
            .map_err(|error| format!("failed to read the buffer capacity: {error}"))?;
        let length = (length as usize).min(capacity);
        // SAFETY: the JVM guarantees the direct buffer memory stays valid and
        // writable for as long as the buffer is alive, which is the case for
        // the duration of this call.
        let slice = unsafe { std::slice::from_raw_parts_mut(address, length) };
        Ok(entry.read_available(slice))
    }));

    match result {
        Ok(Ok(read)) => read,
        // A freed handle (a race with sessionDestroy) behaves like a closed
        // session rather than crashing the main thread.
        Ok(Err(_)) => -1,
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading session output");
            -1
        }
    }
}

/// Writes input bytes to the shell process through the PTY. Failures are
/// ignored, matching the original writer thread which treated the pipe as
/// best effort.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionWrite(
    env: JNIEnv,
    _class: JClass,
    session: jlong,
    buffer: JByteArray,
    offset: jint,
    length: jint,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let entry = lookup(session)?;
        let bytes = env
            .convert_byte_array(&buffer)
            .map_err(|error| format!("failed to read the input bytes: {error}"))?;
        let offset = offset.max(0) as usize;
        let length = length.max(0) as usize;
        if offset > bytes.len() || offset + length > bytes.len() {
            return Err("offset + length exceeds the input buffer".to_string());
        }
        let _ = entry.write(&bytes[offset..offset + length]);
        Ok(())
    }));

    // Like the original writer thread, failures (including a freed handle in
    // a race with sessionDestroy) are silently ignored.
}

/// Updates the PTY window size (best effort).
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionResize(
    _env: JNIEnv,
    _class: JClass,
    session: jlong,
    rows: jint,
    columns: jint,
    cell_width: jint,
    cell_height: jint,
) {
    if session == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        if let Ok(entry) = lookup(session) {
            entry.resize(
                rows.max(0) as u16,
                columns.max(0) as u16,
                cell_width.max(0) as u16,
                cell_height.max(0) as u16,
            );
        }
        Ok(())
    }));
}

/// Sends SIGKILL to the shell process if it is still running.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionFinish(
    _env: JNIEnv,
    _class: JClass,
    session: jlong,
) {
    if session == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        if let Ok(entry) = lookup(session) {
            entry.finish();
        }
        Ok(())
    }));
}

/// The child process id, or -1 once it has been reaped.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionGetPid(
    mut env: JNIEnv,
    _class: JClass,
    session: jlong,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<jint, String> {
        Ok(lookup(session)?.pid())
    }));
    match result {
        Ok(Ok(pid)) => pid,
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            -1
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the session pid");
            -1
        }
    }
}

/// The waitpid status, only valid after the process exited.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionGetExitStatus(
    mut env: JNIEnv,
    _class: JClass,
    session: jlong,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<jint, String> {
        Ok(lookup(session)?.exit_status())
    }));
    match result {
        Ok(Ok(status)) => status,
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            0
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the exit status");
            0
        }
    }
}

/// Stops the IO threads and closes the descriptors. Idempotent.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionShutdown(
    mut env: JNIEnv,
    _class: JClass,
    session: jlong,
) {
    if session == 0 {
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        if let Ok(entry) = lookup(session) {
            entry.shutdown();
        }
        Ok(())
    }));

    if let Ok(Err(message)) = result {
        throw_runtime(&mut env, &message);
    }
}

/// Shuts the session down and removes it from the registry. Idempotent:
/// destroying an already-destroyed or zero handle is a no-op.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_sessionDestroy(
    mut env: JNIEnv,
    _class: JClass,
    session: jlong,
) {
    if session == 0 {
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let entry = registry()
            .lock()
            .map_err(|_| "the session registry lock is poisoned".to_string())?
            .remove(&session);
        if let Some(entry) = entry {
            entry.shutdown();
        }
        Ok(())
    }));

    if let Ok(Err(message)) = result {
        throw_runtime(&mut env, &message);
    }
}
