//! JNI facade for the Rust terminal emulator — the native side of the
//! drop-in replacement for the Java `TerminalEmulator`.
//!
//! The Java side keeps the public `TerminalEmulator` API and delegates to the
//! native functions below. Data flows:
//!
//! * input bytes in (`emulatorAppend`/`emulatorAppendBuffer`), and
//! * state out via pull-based getters and the row snapshots used by the
//!   renderer (`emulatorSyncRowInternal`).
//!
//! Every emulator is owned by a global registry keyed by a `jlong` handle.
//! Calls may arrive from the session parser thread and the UI thread, so each
//! emulator is wrapped in a mutex.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use jni::objects::{
    JBooleanArray, JByteArray, JByteBuffer, JCharArray, JClass, JIntArray, JLongArray, JObject,
    JString,
};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::fair_mutex::FairMutex;
use termux_core::session::{AttachedEmulator, AttachedFeedResult};

use crate::{read_java_string, throw_runtime};

/// Bitmask flags returned by mutating emulator JNI calls so Java only
/// drains events that actually occurred (mirrored in `JNI.java`).
const FLAG_HAS_OUTPUT: jint = 1 << 0;
const FLAG_HAS_BELL: jint = 1 << 1;
const FLAG_HAS_CLIPBOARD: jint = 1 << 2;
const FLAG_HAS_COLORS_CHANGED: jint = 1 << 3;
const FLAG_TITLE_CHANGED: jint = 1 << 4;
const FLAG_CURSOR_ENABLED: jint = 1 << 5;

/// Status codes returned by `emulatorSyncRowInternal` (mirrored in `JNI.java`).
const ROW_SYNC_UNALLOCATED: jint = 0;
const ROW_SYNC_UNCHANGED: jint = 1;
const ROW_SYNC_UPDATED: jint = 2;

/// Status codes and flags written by `emulatorCaptureFrameSnapshot` (mirrored in `JNI.java`).
const SNAPSHOT_ROW_UNALLOCATED: i32 = 0;
const SNAPSHOT_ROW_UNCHANGED: i32 = 1;
const SNAPSHOT_ROW_UPDATED: i32 = 2;
const SNAPSHOT_ROW_FLAG_LINE_WRAP: i32 = 1 << 8;
const SNAPSHOT_ROW_FLAG_MAY_CONTAIN_BIDI: i32 = 1 << 9;
const SNAPSHOT_ROW_FLAG_HAS_BITMAP: i32 = 1 << 10;

const SNAPSHOT_HEADER_FLAG_CURSOR_VISIBLE: i32 = 1 << 0;
const SNAPSHOT_HEADER_FLAG_REVERSE_VIDEO: i32 = 1 << 1;
const SNAPSHOT_HEADER_FLAG_CURSOR_ENABLED: i32 = 1 << 2;
const SNAPSHOT_HEADER_FLAG_ALT_BUFFER: i32 = 1 << 3;

const SNAPSHOT_HEADER_BYTES: usize = 56;

/// How much output is parsed before other threads get their turn. This takes well
/// below a millisecond, even for text that is slow to parse.
const FEED_CHUNK_BYTES: usize = 8 * 1024;

/// One registered native emulator with its pull-based output buffer.
pub(crate) struct NativeEmulator {
    pub(crate) emulator: TerminalEmulator,
    pub(crate) output: Arc<Mutex<BufferedOutput>>,
    last_reported_cursor_enabled: bool,
}

impl NativeEmulator {
    /// Collects pending event flags and current cursor-enabled state in a
    /// single lock hold so Java skips unnecessary JNI drain round-trips.
    pub(crate) fn pending_event_flags(&mut self) -> jint {
        let mut flags: jint = 0;
        let mut output = self.output.lock().unwrap();
        if output.has_output() {
            flags |= FLAG_HAS_OUTPUT;
        }
        if output.has_bell() {
            flags |= FLAG_HAS_BELL;
        }
        if output.has_clipboard() {
            flags |= FLAG_HAS_CLIPBOARD;
        }
        if output.has_colors_changed() {
            flags |= FLAG_HAS_COLORS_CHANGED;
        }
        if output.take_title_changed() {
            flags |= FLAG_TITLE_CHANGED;
        }
        let cursor_enabled = self.emulator.is_cursor_enabled();
        self.last_reported_cursor_enabled = cursor_enabled;
        if cursor_enabled {
            flags |= FLAG_CURSOR_ENABLED;
        }
        flags
    }
}

/// Adapter letting a [`termux_core::session::TerminalSession`] feed PTY output
/// directly into a registered [`NativeEmulator`] on the background parser thread.
pub(crate) struct NativeAttachedEmulator(pub(crate) Arc<FairMutex<NativeEmulator>>);

impl AttachedEmulator for NativeAttachedEmulator {
    fn feed(&self, bytes: &[u8], reply_out: &mut Vec<u8>) -> AttachedFeedResult {
        let mut result = AttachedFeedResult::default();
        let mut chunks = bytes.chunks(FEED_CHUNK_BYTES).peekable();
        while chunks.peek().is_some() {
            let Ok(mut native) = self.0.lock() else {
                return result;
            };
            // Nobody should see half of a synchronized update.
            for chunk in chunks.by_ref() {
                native.emulator.append(chunk);
                if !native.emulator.is_synchronized_output_active() {
                    break;
                }
            }
            let callbacks_pending = {
                let mut out = native.output.lock().unwrap();
                if out.has_output() {
                    reply_out.extend_from_slice(&out.take_output());
                }
                let cursor_changed =
                    native.emulator.is_cursor_enabled() != native.last_reported_cursor_enabled;
                out.has_bell()
                    || out.has_clipboard()
                    || out.has_colors_changed()
                    || out.has_title_changed()
                    || cursor_changed
            };
            result = AttachedFeedResult {
                synchronized_output: native.emulator.is_synchronized_output_active(),
                sync_remaining: native.emulator.sync_output_remaining(),
                callbacks_pending,
            };
        }
        result
    }

    fn expire_synchronized_output(&self) -> bool {
        let Ok(mut native) = self.0.lock() else {
            return false;
        };
        native.emulator.expire_synchronized_output_if_elapsed()
    }
}

/// Forwards [`TerminalOutput`] calls into the shared [`BufferedOutput`].
struct SharedOutput(Arc<Mutex<BufferedOutput>>);

impl TerminalOutput for SharedOutput {
    fn write(&mut self, data: &[u8]) {
        self.0.lock().unwrap().write(data);
    }

    fn title_changed(&mut self, old_title: Option<String>, new_title: Option<String>) {
        self.0.lock().unwrap().title_changed(old_title, new_title);
    }

    fn on_copy_text_to_clipboard(&mut self, text: String) {
        self.0.lock().unwrap().on_copy_text_to_clipboard(text);
    }

    fn on_paste_text_from_clipboard(&mut self) {}

    fn on_bell(&mut self) {
        self.0.lock().unwrap().on_bell();
    }

    fn on_colors_changed(&mut self) {
        self.0.lock().unwrap().on_colors_changed();
    }
}

fn registry() -> &'static Mutex<HashMap<i64, Arc<FairMutex<NativeEmulator>>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<i64, Arc<FairMutex<NativeEmulator>>>>> =
        OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Looks up a registered native emulator handle without locking it.
pub(crate) fn lookup_emulator(handle: i64) -> Result<Arc<FairMutex<NativeEmulator>>, String> {
    registry()
        .lock()
        .map_err(|_| "the emulator registry lock is poisoned".to_string())?
        .get(&handle)
        .cloned()
        .ok_or_else(|| format!("no emulator with handle {handle}"))
}

/// Looks up an emulator and calls `f` with it while holding its lock.
pub(crate) fn with_emulator<T>(
    handle: i64,
    f: impl FnOnce(&mut NativeEmulator) -> T,
) -> Result<T, String> {
    let entry = lookup_emulator(handle)?;
    let mut guard = entry
        .lock()
        .map_err(|_| format!("the lock of emulator {handle} is poisoned"))?;
    Ok(f(&mut guard))
}

/// Runs a closure over the registry and converts failures to a thrown
/// `RuntimeException`, mirroring the style of the original native code.
fn call_or_throw<T: Default>(env: &mut JNIEnv, result: Result<T, String>) -> T {
    match result {
        Ok(value) => value,
        Err(message) => {
            throw_runtime(env, &message);
            T::default()
        }
    }
}

/// Like [`call_or_throw`] for functions which return nothing on success.
fn call_or_throw_unit(env: &mut JNIEnv, result: Result<(), String>) {
    if let Err(message) = result {
        throw_runtime(env, &message);
    }
}

/// Encodes `text` as UTF-16 into `stack` if it fits, or spills into `heap`.
/// Returns `(slice_to_copy, total_utf16_len)`.
fn encode_utf16_into<'a>(
    text: &[char],
    stack: &'a mut [u16; 256],
    heap: &'a mut Vec<u16>,
) -> &'a [u16] {
    let mut len = 0usize;
    let mut spilled = false;
    for &c in text {
        let mut units = [0u16; 2];
        let encoded = c.encode_utf16(&mut units);
        if !spilled {
            if len + encoded.len() <= stack.len() {
                stack[len..len + encoded.len()].copy_from_slice(encoded);
                len += encoded.len();
            } else {
                heap.reserve(text.len() + 16);
                heap.extend_from_slice(&stack[..len]);
                heap.extend_from_slice(encoded);
                spilled = true;
            }
        } else {
            heap.extend_from_slice(encoded);
        }
    }
    if spilled {
        heap.as_slice()
    } else {
        &stack[..len]
    }
}

/// Creates a native emulator and returns its handle.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_createEmulator(
    mut env: JNIEnv,
    _class: JClass,
    columns: jint,
    rows: jint,
    transcript_rows: jint,
    cell_width_pixels: jint,
    cell_height_pixels: jint,
) -> jlong {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let output = Arc::new(Mutex::new(BufferedOutput::default()));
        let emulator = TerminalEmulator::new(
            Box::new(SharedOutput(output.clone())),
            columns,
            rows,
            cell_width_pixels,
            cell_height_pixels,
            Some(transcript_rows),
            Box::new(NoopClient),
        );
        let last_reported_cursor_enabled = emulator.is_cursor_enabled();
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        registry().lock().unwrap().insert(
            handle,
            Arc::new(FairMutex::new(NativeEmulator {
                emulator,
                output,
                last_reported_cursor_enabled,
            })),
        );
        handle
    }));

    match result {
        Ok(handle) => handle,
        Err(_) => {
            throw_runtime(&mut env, "native panic while creating the emulator");
            0
        }
    }
}

/// Destroys a native emulator. Idempotent; handle 0 is a no-op.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_destroyEmulator(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) {
    if emulator == 0 {
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        registry()
            .lock()
            .map_err(|_| "the emulator registry lock is poisoned".to_string())?
            .remove(&emulator);
        Ok(())
    }));
    call_or_throw(
        &mut env,
        result.unwrap_or_else(|_| Err("native panic while destroying the emulator".to_string())),
    );
}

/// Appends input bytes to the emulator and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorAppend(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    buffer: JByteArray,
    length: jint,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if length <= 0 {
            return with_emulator(emulator, |native| native.pending_event_flags());
        }
        if buffer.as_raw().is_null() {
            return Err("buffer must not be null".to_string());
        }
        let bytes = env
            .convert_byte_array(&buffer)
            .map_err(|error| format!("failed to read input bytes: {error}"))?;
        let length = (length as usize).min(bytes.len());
        with_emulator(emulator, |native| {
            native.emulator.append(&bytes[..length]);
            native.pending_event_flags()
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while appending input".to_string()));
    call_or_throw(&mut env, result)
}

/// Appends input bytes from a direct `ByteBuffer` (the fast path used by the
/// session parser thread) and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorAppendBuffer(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    buffer: JObject,
    length: jint,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if length <= 0 {
            return with_emulator(emulator, |native| native.pending_event_flags());
        }
        if buffer.as_raw().is_null() {
            return Err("buffer must not be null".to_string());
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
        // readable for as long as the buffer is alive, which is the case for
        // the duration of this call.
        let bytes = unsafe { std::slice::from_raw_parts(address as *const u8, length) };
        with_emulator(emulator, |native| {
            native.emulator.append(bytes);
            native.pending_event_flags()
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while appending input".to_string()));
    call_or_throw(&mut env, result)
}

/// Copies pending emulator output into the direct `dst` buffer, returning the
/// number of bytes copied. The caller loops until zero is returned.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorDrainOutput(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    dst: JObject,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if dst.as_raw().is_null() {
            return Err("dst must not be null".to_string());
        }
        let dst = JByteBuffer::from(dst);
        let address = env
            .get_direct_buffer_address(&dst)
            .map_err(|error| format!("dst is not a direct ByteBuffer: {error}"))?;
        if address.is_null() {
            return Err("the direct buffer has a null address".to_string());
        }
        let capacity = env
            .get_direct_buffer_capacity(&dst)
            .map_err(|error| format!("failed to read the buffer capacity: {error}"))?;

        with_emulator(emulator, |native| {
            let mut output = native.output.lock().unwrap();
            let pending = output.take_output();
            let copied = pending.len().min(capacity);
            if copied > 0 {
                // SAFETY: the JVM guarantees the direct buffer memory stays
                // valid and writable for as long as the buffer is alive.
                let target = unsafe { std::slice::from_raw_parts_mut(address, capacity) };
                target[..copied].copy_from_slice(&pending[..copied]);
                if copied < pending.len() {
                    // Put back the bytes which did not fit.
                    output.write(&pending[copied..]);
                }
            }
            copied as jint
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while draining output".to_string()));
    call_or_throw(&mut env, result)
}

/// The current terminal title, or null.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetTitle(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| native.emulator.get_title())
    }));
    match result {
        Ok(Ok(Some(title))) => match env.new_string(&title) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Ok(None)) => std::ptr::null_mut(),
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the title");
            std::ptr::null_mut()
        }
    }
}

/// Returns and clears the number of times the bell has rung.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorDrainBellCount(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.output.lock().unwrap().take_bell_count() as jint
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while draining the bell count".to_string()));
    call_or_throw(&mut env, result)
}

/// Returns the next pending clipboard copy or null.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorDrainClipboard(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.output.lock().unwrap().take_clipboard()
        })
    }));
    match result {
        Ok(Ok(Some(text))) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Ok(None)) => std::ptr::null_mut(),
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while draining the clipboard");
            std::ptr::null_mut()
        }
    }
}

/// Returns and clears the number of times the colors changed.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorDrainColorsChangedCount(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.output.lock().unwrap().take_colors_changed_count() as jint
        })
    }));
    let result = result.unwrap_or_else(|_| {
        Err("native panic while draining the colors-changed count".to_string())
    });
    call_or_throw(&mut env, result)
}

/// Resizes the emulator and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorResize(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    columns: jint,
    rows: jint,
    cell_width_pixels: jint,
    cell_height_pixels: jint,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native
                .emulator
                .resize(columns, rows, cell_width_pixels, cell_height_pixels);
            native.pending_event_flags()
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while resizing the emulator".to_string()));
    call_or_throw(&mut env, result)
}

/// Pastes text, handling bracketed paste mode, and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorPaste(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    text: JString,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let text = read_java_string(&mut env, &text)?;
        with_emulator(emulator, |native| {
            native.emulator.paste(&text);
            native.pending_event_flags()
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while pasting".to_string()));
    call_or_throw(&mut env, result)
}

/// Sends a mouse event and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorSendMouseEvent(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    button: jint,
    column: jint,
    row: jint,
    pressed: jboolean,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native
                .emulator
                .send_mouse_event(button, column, row, pressed != 0);
            native.pending_event_flags()
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while sending a mouse event".to_string()));
    call_or_throw(&mut env, result)
}

/// Resets the emulator and returns pending event flags.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorReset(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.reset();
            native.pending_event_flags()
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while resetting the emulator".to_string()));
    call_or_throw(&mut env, result)
}

/// Replaces the 259-entry color table.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorSetColors(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    colors: JIntArray,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if colors.as_raw().is_null() {
            return Err("colors must not be null".to_string());
        }
        let mut values = [0i32; 259];
        env.get_int_array_region(&colors, 0, &mut values)
            .map_err(|error| format!("failed to read colors: {error}"))?;
        with_emulator(emulator, |native| {
            native.emulator.colors.current_colors = values;
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while setting colors".to_string()));
    call_or_throw_unit(&mut env, result);
}

/// Reads the 259-entry color table.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetColors(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    colors: JIntArray,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if colors.as_raw().is_null() {
            return Err("colors must not be null".to_string());
        }
        with_emulator(emulator, |native| {
            env.set_int_array_region(&colors, 0, &native.emulator.colors.current_colors)
                .map_err(|error| format!("failed to write colors: {error}"))
        })
    }));
    let result = result
        .unwrap_or_else(|_| Err("native panic while reading colors".to_string()))
        .and_then(|inner| inner);
    call_or_throw_unit(&mut env, result);
}

macro_rules! emulator_getter {
    ($name:ident, $jni_name:ident, $ret:ty, $default:expr, |$emulator:ident| $body:expr) => {
        #[no_mangle]
        pub extern "system" fn $jni_name(mut env: JNIEnv, _class: JClass, emulator: jlong) -> $ret {
            let result = catch_unwind(AssertUnwindSafe(|| {
                with_emulator(emulator, |native| {
                    let $emulator = &native.emulator;
                    $body
                })
            }));
            let result =
                result.unwrap_or_else(|_| Err(stringify!($name).to_string() + " panicked"));
            call_or_throw(&mut env, result)
        }
    };
}

emulator_getter!(
    cursor_row,
    Java_com_termux_terminal_JNI_emulatorGetCursorRow,
    jint,
    0,
    |emulator| emulator.get_cursor_row()
);
emulator_getter!(
    cursor_col,
    Java_com_termux_terminal_JNI_emulatorGetCursorCol,
    jint,
    0,
    |emulator| emulator.get_cursor_col()
);
emulator_getter!(
    cursor_style,
    Java_com_termux_terminal_JNI_emulatorGetCursorStyle,
    jint,
    0,
    |emulator| emulator.get_cursor_style()
);
emulator_getter!(
    is_cursor_enabled,
    Java_com_termux_terminal_JNI_emulatorIsCursorEnabled,
    jboolean,
    0,
    |emulator| emulator.is_cursor_enabled() as jboolean
);
emulator_getter!(
    should_cursor_be_visible,
    Java_com_termux_terminal_JNI_emulatorShouldCursorBeVisible,
    jboolean,
    0,
    |emulator| emulator.should_cursor_be_visible() as jboolean
);
emulator_getter!(
    is_mouse_tracking_active,
    Java_com_termux_terminal_JNI_emulatorIsMouseTrackingActive,
    jboolean,
    0,
    |emulator| emulator.is_mouse_tracking_active() as jboolean
);
emulator_getter!(
    is_alternate_buffer_active,
    Java_com_termux_terminal_JNI_emulatorIsAlternateBufferActive,
    jboolean,
    0,
    |emulator| emulator.is_alternate_buffer_active() as jboolean
);
emulator_getter!(
    is_keypad_application_mode,
    Java_com_termux_terminal_JNI_emulatorIsKeypadApplicationMode,
    jboolean,
    0,
    |emulator| emulator.is_keypad_application_mode() as jboolean
);
emulator_getter!(
    is_cursor_keys_application_mode,
    Java_com_termux_terminal_JNI_emulatorIsCursorKeysApplicationMode,
    jboolean,
    0,
    |emulator| emulator.is_cursor_keys_application_mode() as jboolean
);
emulator_getter!(
    is_reverse_video,
    Java_com_termux_terminal_JNI_emulatorIsReverseVideo,
    jboolean,
    0,
    |emulator| emulator.is_reverse_video() as jboolean
);
emulator_getter!(
    top_row,
    Java_com_termux_terminal_JNI_emulatorGetTopRow,
    jint,
    0,
    |emulator| emulator.get_top_row()
);
emulator_getter!(
    scroll_counter,
    Java_com_termux_terminal_JNI_emulatorGetScrollCounter,
    jint,
    0,
    |emulator| emulator.get_scroll_counter()
);
emulator_getter!(
    is_auto_scroll_disabled,
    Java_com_termux_terminal_JNI_emulatorIsAutoScrollDisabled,
    jboolean,
    0,
    |emulator| emulator.is_auto_scroll_disabled() as jboolean
);
emulator_getter!(
    active_rows,
    Java_com_termux_terminal_JNI_emulatorGetActiveRows,
    jint,
    0,
    |emulator| emulator.get_screen().active_rows() as jint
);
emulator_getter!(
    active_transcript_rows,
    Java_com_termux_terminal_JNI_emulatorGetActiveTranscriptRows,
    jint,
    0,
    |emulator| emulator.get_screen().active_transcript_rows() as jint
);

macro_rules! emulator_setter {
    ($name:ident, $jni_name:ident, |$emulator:ident, $value:ident| $body:expr) => {
        #[no_mangle]
        pub extern "system" fn $jni_name(
            mut env: JNIEnv,
            _class: JClass,
            emulator: jlong,
            value: jint,
        ) {
            let result = catch_unwind(AssertUnwindSafe(|| {
                with_emulator(emulator, |native| {
                    let $emulator = &mut native.emulator;
                    let $value = value;
                    $body
                })
            }));
            let result =
                result.unwrap_or_else(|_| Err(stringify!($name).to_string() + " panicked"));
            call_or_throw_unit(&mut env, result);
        }
    };
}

emulator_setter!(
    set_top_row,
    Java_com_termux_terminal_JNI_emulatorSetTopRow,
    |emulator, value| emulator.set_top_row(value)
);
emulator_setter!(
    set_cursor_style,
    Java_com_termux_terminal_JNI_emulatorSetCursorStyle,
    |emulator, value| emulator.set_cursor_style_from_client(if value < 0 {
        None
    } else {
        Some(value)
    })
);

/// Clears the scroll counter.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorClearScrollCounter(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| native.emulator.clear_scroll_counter())
    }));
    let result = result
        .unwrap_or_else(|_| Err("native panic while clearing the scroll counter".to_string()));
    call_or_throw_unit(&mut env, result);
}

/// Toggles the auto-scroll-disabled flag.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorToggleAutoScrollDisabled(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.toggle_auto_scroll_disabled()
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while toggling auto scroll".to_string()));
    call_or_throw_unit(&mut env, result);
}

macro_rules! emulator_bool_setter {
    ($name:ident, $jni_name:ident, |$emulator:ident, $value:ident| $body:expr) => {
        #[no_mangle]
        pub extern "system" fn $jni_name(
            mut env: JNIEnv,
            _class: JClass,
            emulator: jlong,
            value: jboolean,
        ) {
            let result = catch_unwind(AssertUnwindSafe(|| {
                with_emulator(emulator, |native| {
                    let $emulator = &mut native.emulator;
                    let $value = value != 0;
                    $body
                })
            }));
            let result =
                result.unwrap_or_else(|_| Err(stringify!($name).to_string() + " panicked"));
            call_or_throw_unit(&mut env, result);
        }
    };
}

emulator_bool_setter!(
    set_cursor_blinking_enabled,
    Java_com_termux_terminal_JNI_emulatorSetCursorBlinkingEnabled,
    |emulator, value| emulator.set_cursor_blinking_enabled(value)
);
emulator_bool_setter!(
    set_cursor_blink_state,
    Java_com_termux_terminal_JNI_emulatorSetCursorBlinkState,
    |emulator, value| emulator.set_cursor_blink_state(value)
);

/// Maps an external row to the internal ring-buffer index, or `-1` if the
/// row is out of range.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorExternalToInternalRow(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    external_row: jint,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            let screen = native.emulator.get_screen();
            if external_row < -(screen.active_transcript_rows() as i32)
                || external_row > screen.screen_rows() as i32
            {
                -1
            } else {
                screen.external_to_internal_row(external_row) as jint
            }
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while mapping a row".to_string()));
    call_or_throw(&mut env, result)
}

/// The transcript text of the current screen.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetTranscriptText(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.get_screen().get_transcript_text()
        })
    }));
    match result {
        Ok(Ok(text)) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the transcript");
            std::ptr::null_mut()
        }
    }
}

/// The selected text between two screen coordinates.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetSelectedText(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    sel_x1: jint,
    sel_y1: jint,
    sel_x2: jint,
    sel_y2: jint,
    join_back_lines: jboolean,
    join_full_lines: jboolean,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.get_screen().get_selected_text_full(
                sel_x1,
                sel_y1,
                sel_x2,
                sel_y2,
                join_back_lines != 0,
                join_full_lines != 0,
            )
        })
    }));
    match result {
        Ok(Ok(text)) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while selecting text");
            std::ptr::null_mut()
        }
    }
}

/// The word at the given screen location.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetWordAtLocation(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    x: jint,
    y: jint,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.get_screen().get_word_at_location(x, y)
        })
    }));
    match result {
        Ok(Ok(text)) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading a word");
            std::ptr::null_mut()
        }
    }
}

/// The transcript text of the current screen without joining wrapped lines.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetTranscriptTextWithoutJoinedLines(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native
                .emulator
                .get_screen()
                .get_transcript_text_without_joined_lines()
        })
    }));
    match result {
        Ok(Ok(text)) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the transcript");
            std::ptr::null_mut()
        }
    }
}

/// The transcript text of the current screen with full wrapped lines joined.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetTranscriptTextWithFullLinesJoined(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native
                .emulator
                .get_screen()
                .get_transcript_text_with_full_lines_joined()
        })
    }));
    match result {
        Ok(Ok(text)) => match env.new_string(&text) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Ok(Err(message)) => {
            throw_runtime(&mut env, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while reading the transcript");
            std::ptr::null_mut()
        }
    }
}

/// Fills the row snapshot arrays for the given internal ring-buffer row without
/// cloning the row in Rust. When `expected_generation` is non-zero and matches
/// the native row's current generation, returns `ROW_SYNC_UNCHANGED` immediately
/// without encoding UTF-16 or copying any arrays.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorSyncRowInternal(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    internal_row: jint,
    expected_generation: jlong,
    text: JCharArray,
    text_length: JIntArray,
    styles: JLongArray,
    line_wrap: JBooleanArray,
    out_generation: JLongArray,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if internal_row < 0 {
            return Err("internalRow must not be negative".to_string());
        }
        if text.as_raw().is_null()
            || text_length.as_raw().is_null()
            || styles.as_raw().is_null()
            || line_wrap.as_raw().is_null()
            || out_generation.as_raw().is_null()
        {
            return Err("snapshot arrays must not be null".to_string());
        }
        with_emulator(emulator, |native| {
            let screen = native.emulator.get_screen();
            let row = match screen.row_at(internal_row as usize) {
                Some(row) => row,
                None => return Ok(ROW_SYNC_UNALLOCATED),
            };
            let generation = row.generation() as jlong;
            if expected_generation != 0 && generation == expected_generation {
                return Ok(ROW_SYNC_UNCHANGED);
            }

            let mut utf16_stack = [0u16; 256];
            let mut utf16_heap = Vec::new();
            let text_units = encode_utf16_into(row.text(), &mut utf16_stack, &mut utf16_heap);
            let text_capacity = env
                .get_array_length(&text)
                .map_err(|error| format!("failed to read the text array length: {error}"))?
                as usize;
            let copied_units = text_units.len().min(text_capacity);
            env.set_char_array_region(&text, 0, &text_units[..copied_units])
                .map_err(|error| format!("failed to write row text: {error}"))?;
            // Report the full UTF-16 length so Java can grow and retry if truncated.
            env.set_int_array_region(&text_length, 0, &[text_units.len() as jint])
                .map_err(|error| format!("failed to write row text length: {error}"))?;

            let raw_styles = row.styles();
            let styles_capacity = env
                .get_array_length(&styles)
                .map_err(|error| format!("failed to read the styles array length: {error}"))?
                as usize;
            let style_count = raw_styles.len().min(screen.columns()).min(styles_capacity);
            let mut style_stack = [0 as jlong; 256];
            if style_count <= style_stack.len() {
                for (dst, &src) in style_stack[..style_count].iter_mut().zip(raw_styles) {
                    *dst = src as jlong;
                }
                env.set_long_array_region(&styles, 0, &style_stack[..style_count])
                    .map_err(|error| format!("failed to write row styles: {error}"))?;
            } else {
                let style_values: Vec<jlong> = raw_styles[..style_count]
                    .iter()
                    .map(|&style| style as jlong)
                    .collect();
                env.set_long_array_region(&styles, 0, &style_values)
                    .map_err(|error| format!("failed to write row styles: {error}"))?;
            }

            env.set_boolean_array_region(&line_wrap, 0, &[u8::from(row.line_wrap())])
                .map_err(|error| format!("failed to write line wrap: {error}"))?;
            env.set_long_array_region(&out_generation, 0, &[generation])
                .map_err(|error| format!("failed to write row generation: {error}"))?;
            Ok(ROW_SYNC_UPDATED)
        })
    }));
    let result = result.unwrap_or_else(|_| Err("native panic while syncing a row".to_string()));
    call_or_throw(&mut env, result.and_then(|inner| inner))
}

/// Copies the RGBA pixels of the bitmap cell with the given style into the
/// direct `dst` buffer, returning the number of bytes copied.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetSixelPixels(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    style: jlong,
    dst: JObject,
) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if dst.as_raw().is_null() {
            return Err("dst must not be null".to_string());
        }
        let dst = JByteBuffer::from(dst);
        let address = env
            .get_direct_buffer_address(&dst)
            .map_err(|error| format!("dst is not a direct ByteBuffer: {error}"))?;
        if address.is_null() {
            return Err("the direct buffer has a null address".to_string());
        }
        let capacity = env
            .get_direct_buffer_capacity(&dst)
            .map_err(|error| format!("failed to read the buffer capacity: {error}"))?;

        with_emulator(emulator, |native| {
            let screen = native.emulator.get_screen();
            match screen.get_terminal_bitmap(style as u64) {
                None => 0,
                Some(image) => {
                    let copied = image.pixels.len().min(capacity);
                    if copied > 0 {
                        // SAFETY: the JVM guarantees the direct buffer memory
                        // stays valid and writable for as long as the buffer
                        // is alive.
                        let target = unsafe { std::slice::from_raw_parts_mut(address, capacity) };
                        target[..copied].copy_from_slice(&image.pixels[..copied]);
                    }
                    copied as jint
                }
            }
        })
    }));
    let result =
        result.unwrap_or_else(|_| Err("native panic while reading sixel pixels".to_string()));
    call_or_throw(&mut env, result)
}

/// Fills the pixel rectangle `[left, top, right, bottom]` of the bitmap cell
/// with the given style. Returns false if the style is not a bitmap.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetSixelRect(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    style: jlong,
    rect: JIntArray,
) -> jboolean {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if rect.as_raw().is_null() {
            return Err("rect must not be null".to_string());
        }
        with_emulator(emulator, |native| {
            let screen = native.emulator.get_screen();
            match screen.get_sixel_rect(style as u64) {
                None => Ok(false),
                Some((left, top, right, bottom)) => {
                    let (width, height) = screen
                        .get_terminal_bitmap(style as u64)
                        .map(|image| (image.width as jint, image.height as jint))
                        .unwrap_or((0, 0));
                    env.set_int_array_region(&rect, 0, &[left, top, right, bottom, width, height])
                        .map_err(|error| format!("failed to write the sixel rect: {error}"))?;
                    Ok(true)
                }
            }
        })
    }));
    let result = result
        .unwrap_or_else(|_| Err("native panic while reading a sixel rect".to_string()))
        .and_then(|inner| inner);
    call_or_throw(&mut env, result) as jboolean
}

/// The generation counter of the loaded images, bumped whenever images are
/// added or removed.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorGetBitmapsGeneration(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
) -> jlong {
    let result = catch_unwind(AssertUnwindSafe(|| {
        with_emulator(emulator, |native| {
            native.emulator.get_screen().bitmaps_generation() as jlong
        })
    }));
    let result = result
        .unwrap_or_else(|_| Err("native panic while reading the bitmap generation".to_string()));
    call_or_throw(&mut env, result)
}

struct SnapshotWriter<'a> {
    dst: &'a mut [u8],
    offset: usize,
    overflowed: bool,
}

impl<'a> SnapshotWriter<'a> {
    fn new(dst: &'a mut [u8]) -> Self {
        Self {
            dst,
            offset: 0,
            overflowed: false,
        }
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        let end = self.offset + bytes.len();
        if !self.overflowed && end <= self.dst.len() {
            self.dst[self.offset..end].copy_from_slice(bytes);
        } else {
            self.overflowed = true;
        }
        self.offset = end;
    }

    #[inline]
    fn write_i32(&mut self, value: i32) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    fn write_i64(&mut self, value: i64) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    fn write_u16_slice(&mut self, units: &[u16]) {
        let byte_len = units.len() * 2;
        let end = self.offset + byte_len;
        if !self.overflowed && end <= self.dst.len() {
            let mut pos = self.offset;
            for &u in units {
                self.dst[pos..pos + 2].copy_from_slice(&u.to_le_bytes());
                pos += 2;
            }
        } else {
            self.overflowed = true;
        }
        self.offset = end;
    }

    #[inline]
    fn write_u64_slice(&mut self, values: &[u64]) {
        let byte_len = values.len() * 8;
        let end = self.offset + byte_len;
        if !self.overflowed && end <= self.dst.len() {
            let mut pos = self.offset;
            for &v in values {
                self.dst[pos..pos + 8].copy_from_slice(&v.to_le_bytes());
                pos += 8;
            }
        } else {
            self.overflowed = true;
        }
        self.offset = end;
    }
}

/// Captures the visible terminal header and all modified visible rows into a
/// single little-endian direct `ByteBuffer`, acquiring the emulator lock once.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_emulatorCaptureFrameSnapshot(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    top_row: jint,
    row_count: jint,
    cached_generations: JObject,
    dst: JObject,
) -> jint {
    if emulator == 0 || row_count < 0 || dst.as_raw().is_null() {
        return 0;
    }

    let result = catch_unwind(AssertUnwindSafe(|| -> Result<jint, String> {
        let dst_buf = JByteBuffer::from(dst);
        let dst_ptr = env
            .get_direct_buffer_address(&dst_buf)
            .map_err(|error| format!("dst is not a direct ByteBuffer: {error}"))?;
        if dst_ptr.is_null() {
            return Err("dst direct ByteBuffer has a null address".to_string());
        }
        let dst_cap = env
            .get_direct_buffer_capacity(&dst_buf)
            .map_err(|error| format!("failed to read dst capacity: {error}"))?;

        let cached_gens_slice: Option<&[u8]> = if cached_generations.as_raw().is_null() {
            None
        } else {
            let gens_buf = JByteBuffer::from(cached_generations);
            let gens_ptr = env.get_direct_buffer_address(&gens_buf).map_err(|error| {
                format!("cachedGenerations is not a direct ByteBuffer: {error}")
            })?;
            let gens_cap = env
                .get_direct_buffer_capacity(&gens_buf)
                .map_err(|error| format!("failed to read cachedGenerations capacity: {error}"))?;
            if gens_ptr.is_null() || gens_cap == 0 {
                None
            } else {
                // SAFETY: the JVM keeps direct ByteBuffer memory valid for the
                // duration of this JNI call.
                Some(unsafe { std::slice::from_raw_parts(gens_ptr, gens_cap) })
            }
        };

        // SAFETY: the JVM guarantees `dst` stays valid and writable for this call.
        let dst_slice = unsafe { std::slice::from_raw_parts_mut(dst_ptr, dst_cap) };

        with_emulator(emulator, |native| {
            let emu = &native.emulator;
            let screen = emu.get_screen();
            let columns = emu.columns();
            let screen_rows = emu.rows();
            let active_rows = screen.active_rows() as i32;
            let active_transcript_rows = screen.active_transcript_rows() as i32;
            let captured_row_count = row_count.max(0);

            let mut header_flags = 0i32;
            if emu.should_cursor_be_visible() {
                header_flags |= SNAPSHOT_HEADER_FLAG_CURSOR_VISIBLE;
            }
            if emu.is_reverse_video() {
                header_flags |= SNAPSHOT_HEADER_FLAG_REVERSE_VIDEO;
            }
            if emu.is_cursor_enabled() {
                header_flags |= SNAPSHOT_HEADER_FLAG_CURSOR_ENABLED;
            }
            if emu.is_alternate_buffer_active() {
                header_flags |= SNAPSHOT_HEADER_FLAG_ALT_BUFFER;
            }

            let mut writer = SnapshotWriter::new(dst_slice);
            writer.write_i32(columns);
            writer.write_i32(screen_rows);
            writer.write_i32(emu.get_cursor_col());
            writer.write_i32(emu.get_cursor_row());
            writer.write_i32(emu.get_cursor_style());
            writer.write_i32(header_flags);
            writer.write_i32(active_rows);
            writer.write_i32(active_transcript_rows);
            writer.write_i32(emu.get_scroll_counter());
            writer.write_i32(captured_row_count);
            writer.write_i64(screen.screen_generation() as i64);
            writer.write_i64(screen.bitmaps_generation() as i64);
            debug_assert_eq!(writer.offset, SNAPSHOT_HEADER_BYTES);

            let mut utf16_stack = [0u16; 256];
            let mut utf16_heap = Vec::new();
            let min_external = -active_transcript_rows;
            let max_external = screen.screen_rows() as i32;
            let col_count = screen.columns();

            for i in 0..captured_row_count {
                let external_row = top_row + i;
                if external_row < min_external || external_row >= max_external {
                    writer.write_i32(-1);
                    writer.write_i32(SNAPSHOT_ROW_UNALLOCATED);
                    writer.write_i64(0);
                    continue;
                }
                let internal_row = screen.external_to_internal_row(external_row);
                let row = match screen.row_at(internal_row) {
                    Some(row) => row,
                    None => {
                        writer.write_i32(internal_row as i32);
                        writer.write_i32(SNAPSHOT_ROW_UNALLOCATED);
                        writer.write_i64(0);
                        continue;
                    }
                };

                let mut flags = 0i32;
                if row.line_wrap() {
                    flags |= SNAPSHOT_ROW_FLAG_LINE_WRAP;
                }
                if row.may_contain_bidi() {
                    flags |= SNAPSHOT_ROW_FLAG_MAY_CONTAIN_BIDI;
                }
                if row.has_terminal_bitmap {
                    flags |= SNAPSHOT_ROW_FLAG_HAS_BITMAP;
                }

                let generation = row.generation() as i64;
                let expected_gen = cached_gens_slice
                    .and_then(|bytes| {
                        let byte_off = internal_row.checked_mul(8)?;
                        let end = byte_off.checked_add(8)?;
                        let raw = bytes.get(byte_off..end)?;
                        Some(i64::from_le_bytes(raw.try_into().ok()?))
                    })
                    .unwrap_or(0);

                if expected_gen != 0 && expected_gen == generation {
                    writer.write_i32(internal_row as i32);
                    writer.write_i32(SNAPSHOT_ROW_UNCHANGED | flags);
                    writer.write_i64(generation);
                    continue;
                }

                utf16_heap.clear();
                let text_units = encode_utf16_into(row.text(), &mut utf16_stack, &mut utf16_heap);
                let styles = row.styles();
                let style_count = styles.len().min(col_count);

                writer.write_i32(internal_row as i32);
                writer.write_i32(SNAPSHOT_ROW_UPDATED | flags);
                writer.write_i64(generation);
                writer.write_i32(text_units.len() as i32);
                writer.write_i32(style_count as i32);
                writer.write_u16_slice(text_units);
                writer.write_u64_slice(&styles[..style_count]);
            }

            if writer.overflowed {
                -(writer.offset.min(i32::MAX as usize) as jint)
            } else {
                writer.offset as jint
            }
        })
    }));

    let result =
        result.unwrap_or_else(|_| Err("native panic while capturing frame snapshot".to_string()));
    call_or_throw(&mut env, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attached() -> NativeAttachedEmulator {
        let output = Arc::new(Mutex::new(BufferedOutput::default()));
        let emulator = TerminalEmulator::new(
            Box::new(SharedOutput(output.clone())),
            80,
            24,
            10,
            20,
            Some(2000),
            Box::new(NoopClient),
        );
        NativeAttachedEmulator(Arc::new(FairMutex::new(NativeEmulator {
            emulator,
            output,
            last_reported_cursor_enabled: true,
        })))
    }

    #[test]
    fn feeding_in_parts_is_like_feeding_at_once() {
        // The length of a line has no common divisor with the size of a part, so parts
        // end inside of characters and escape sequences.
        let line = "\x1b[1;38;2;10;20;30mمرحبا\x1b[0m 中文 text\x1b[6n\r\n";
        let bytes = line.repeat(3 * FEED_CHUNK_BYTES / line.len()).into_bytes();
        let (parts, whole) = (attached(), attached());

        let mut replies = Vec::new();
        parts.feed(&bytes, &mut replies);
        let parts = parts.0.lock().unwrap();
        let mut whole = whole.0.lock().unwrap();
        whole.emulator.append(&bytes);

        assert_eq!(whole.output.lock().unwrap().take_output(), replies);
        let (parts, whole) = (&parts.emulator, &whole.emulator);
        assert_eq!(
            whole.get_screen().get_transcript_text(),
            parts.get_screen().get_transcript_text()
        );
        for row in 0..24 {
            let styles = |emulator: &TerminalEmulator| {
                let screen = emulator.get_screen();
                let row = screen.row_at(screen.external_to_internal_row(row)).unwrap();
                row.styles().to_vec()
            };
            assert_eq!(styles(whole), styles(parts), "row {row}");
        }
    }

    /// Feeds `bytes` while another thread waits for the emulator, and returns the text
    /// that the other thread sees once it gets its turn.
    fn seen_while_feeding(bytes: &[u8]) -> String {
        let attached = attached();
        std::thread::scope(|scope| {
            let guard = attached.0.lock().unwrap();
            let feeding = scope.spawn(|| attached.feed(bytes, &mut Vec::new()));
            while !attached.0.has_waiter() {
                std::thread::yield_now();
            }
            // Gets in line behind the feeding thread, which may only have one turn.
            let seeing = scope.spawn(|| {
                let native = attached.0.lock().unwrap();
                native.emulator.get_screen().get_transcript_text()
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(guard);
            feeding.join().unwrap();
            seeing.join().unwrap()
        })
    }

    #[test]
    fn other_threads_get_a_turn_between_two_parts() {
        let mut bytes = b"start".to_vec();
        bytes.resize(40 * FEED_CHUNK_BYTES, 0);
        bytes.extend_from_slice(b"end");
        assert_eq!("start", seen_while_feeding(&bytes));

        // Synchronized output is not interrupted.
        bytes.splice(0..0, *b"\x1b[?2026h");
        assert_eq!("startend", seen_while_feeding(&bytes));
    }
}
