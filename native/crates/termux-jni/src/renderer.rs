//! JNI bridge for the native OpenGL ES 3.0 GPU terminal renderer (`termux-render`).
//!
//! Binds Android's `Surface` (`ANativeWindow`) directly to [`GpuRendererHandle`]
//! and hooks into `TerminalSession::set_frame_wake_callback` so PTY output wakes
//! the GL render thread entirely inside Rust without JNI or main-thread hops.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use jni::objects::{JClass, JFloatArray, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::JNIEnv;

use termux_core::fair_mutex::FairMutex;
use termux_core::session::TerminalSession;
use termux_render::{
    release_native_window, CapturedScreen, EmulatorSource, FontMetrics, GpuRendererHandle,
    NativeWindowPtr, SelectionState, SixelTextureCache, ViewState,
};

use crate::emulator::{lookup_emulator, NativeEmulator};
use crate::session::lookup_registered;
use crate::{read_java_string, throw_runtime};

struct NativeEmulatorSource(Arc<FairMutex<NativeEmulator>>);

impl EmulatorSource for NativeEmulatorSource {
    fn capture_screen(
        &self,
        top_row: i32,
        sixel_cache: &SixelTextureCache,
    ) -> Option<CapturedScreen> {
        let guard = self.0.lock().ok()?;
        Some(CapturedScreen::capture_from_emulator(
            &guard.emulator,
            top_row,
            sixel_cache,
        ))
    }

    fn query_bidi_row(&self, external_row: i32) -> Option<(Vec<char>, Vec<u64>, usize)> {
        let guard = self.0.lock().ok()?;
        let screen = guard.emulator.get_screen();
        let min_ext = -(screen.active_transcript_rows() as i32);
        let max_ext = screen.screen_rows() as i32;
        if external_row < min_ext || external_row >= max_ext {
            return None;
        }
        let internal = screen.external_to_internal_row(external_row);
        let row = screen.row_at(internal)?;
        Some((row.text().to_vec(), row.styles().to_vec(), screen.columns()))
    }
}

struct RegisteredRenderer {
    handle: GpuRendererHandle,
    attached_session: Mutex<Option<Arc<TerminalSession>>>,
}

impl RegisteredRenderer {
    fn set_attached_session(&self, next: Option<Arc<TerminalSession>>) {
        let mut slot = self.attached_session.lock().unwrap();
        if let Some(prev) = slot.take() {
            prev.set_frame_wake_callback(None);
        }
        if let Some(session) = next {
            session.set_frame_wake_callback(Some(self.handle.make_dirty_waker()));
            *slot = Some(session);
        }
    }
}

fn registry() -> &'static Mutex<HashMap<i64, Arc<RegisteredRenderer>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<i64, Arc<RegisteredRenderer>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

fn lookup(handle: i64) -> Result<Arc<RegisteredRenderer>, String> {
    registry()
        .lock()
        .map_err(|_| "the renderer registry lock is poisoned".to_string())?
        .get(&handle)
        .cloned()
        .ok_or_else(|| format!("no renderer with handle {handle}"))
}

#[cfg(target_os = "android")]
unsafe fn surface_to_native_window(env: &JNIEnv, surface: &JObject) -> NativeWindowPtr {
    #[link(name = "android")]
    extern "C" {
        fn ANativeWindow_fromSurface(
            env: *mut jni::sys::JNIEnv,
            surface: jni::sys::jobject,
        ) -> NativeWindowPtr;
    }

    if surface.as_raw().is_null() {
        return ptr::null_mut();
    }
    ANativeWindow_fromSurface(env.get_raw(), surface.as_raw())
}

#[cfg(not(target_os = "android"))]
unsafe fn surface_to_native_window(_env: &JNIEnv, _surface: &JObject) -> NativeWindowPtr {
    ptr::null_mut()
}

fn write_metrics(env: &mut JNIEnv, out: &JFloatArray, m: FontMetrics) -> Result<(), String> {
    if out.as_raw().is_null() {
        return Ok(());
    }
    let values: [jfloat; 4] = [
        m.cell_width,
        m.line_spacing as jfloat,
        m.ascent as jfloat,
        m.line_spacing_and_ascent as jfloat,
    ];
    env.set_float_array_region(out, 0, &values)
        .map_err(|e| format!("failed to write font metrics: {e}"))
}

/// Creates a native GLES3 renderer bound to `surface`, returning a non-zero
/// handle on success or `0` on failure (triggering graceful Canvas fallback).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererCreate(
    mut env: JNIEnv,
    _class: JClass,
    emulator: jlong,
    surface: JObject,
    width: jint,
    height: jint,
    text_size_px: jfloat,
    font_path: JString,
    bidi_enabled: jboolean,
    out_metrics: JFloatArray,
) -> jlong {
    if emulator == 0 || surface.as_raw().is_null() {
        return 0;
    }

    let result = catch_unwind(AssertUnwindSafe(|| -> Result<jlong, String> {
        let emu = lookup_emulator(emulator)?;
        let path_opt = if font_path.as_raw().is_null() {
            None
        } else {
            let s = read_java_string(&mut env, &font_path)?;
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        };

        // SAFETY: `surface` is a valid non-null `android.view.Surface` object.
        let window = unsafe { surface_to_native_window(&env, &surface) };
        if window.is_null() {
            return Ok(0);
        }

        let source: Arc<dyn EmulatorSource> = Arc::new(NativeEmulatorSource(emu));
        let renderer = match GpuRendererHandle::new(
            window,
            width.max(0) as u32,
            height.max(0) as u32,
            text_size_px,
            path_opt,
            bidi_enabled != 0,
            source,
        ) {
            Ok(r) => r,
            Err(err) => {
                log::warn!("GLES3 renderer unavailable, falling back to Canvas: {err}");
                return Ok(0);
            }
        };

        write_metrics(&mut env, &out_metrics, renderer.metrics())?;

        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        registry()
            .lock()
            .map_err(|_| "the renderer registry lock is poisoned".to_string())?
            .insert(
                handle,
                Arc::new(RegisteredRenderer {
                    handle: renderer,
                    attached_session: Mutex::new(None),
                }),
            );
        Ok(handle)
    }));

    match result {
        Ok(Ok(handle)) => handle,
        Ok(Err(message)) => {
            log::warn!("rendererCreate failed: {message}");
            0
        }
        Err(_) => {
            throw_runtime(&mut env, "native panic while creating the GPU renderer");
            0
        }
    }
}

/// Connects a `TerminalSession` so its Rust parser thread wakes this GPU
/// renderer directly without crossing JNI. Pass `session = 0` to detach.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererAttachSession(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
    session: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Ok(reg) = lookup(renderer) else {
            return;
        };
        if session == 0 {
            reg.set_attached_session(None);
        } else if let Ok(sess_reg) = lookup_registered(session) {
            reg.set_attached_session(Some(sess_reg.session.clone()));
            reg.handle.notify_dirty();
        }
    }));
}

/// Switches the emulator displayed by this GPU renderer (e.g. session switch).
/// Passing `emulator == 0` detaches the current emulator and paints a blank screen.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererSetEmulator(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
    emulator: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Ok(reg) = lookup(renderer) else {
            return;
        };
        if emulator == 0 {
            reg.handle.set_emulator(None);
        } else if let Ok(emu) = lookup_emulator(emulator) {
            reg.handle
                .set_emulator(Some(Arc::new(NativeEmulatorSource(emu))));
        }
    }));
}

/// Updates the `Surface` and/or viewport dimensions of the GPU renderer.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererResizeSurface(
    env: JNIEnv,
    _class: JClass,
    renderer: jlong,
    surface: JObject,
    width: jint,
    height: jint,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let window = if surface.as_raw().is_null() {
            None
        } else {
            let ptr = unsafe { surface_to_native_window(&env, &surface) };
            if ptr.is_null() {
                None
            } else {
                Some(ptr)
            }
        };
        if let Ok(reg) = lookup(renderer) {
            reg.handle
                .resize_surface(window, width.max(0) as u32, height.max(0) as u32);
        } else if let Some(ptr) = window {
            release_native_window(ptr);
        }
    }));
}

/// Detaches the EGL window surface while keeping the GL context alive.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererDetachSurface(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Ok(reg) = lookup(renderer) {
            reg.handle.detach_surface();
        }
    }));
}

/// Updates font file and text size, writing updated grid metrics to `outMetrics`.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererSetFont(
    mut env: JNIEnv,
    _class: JClass,
    renderer: jlong,
    text_size_px: jfloat,
    font_path: JString,
    out_metrics: JFloatArray,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let reg = lookup(renderer)?;
        let path_opt = if font_path.as_raw().is_null() {
            None
        } else {
            let s = read_java_string(&mut env, &font_path)?;
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        };
        let metrics = reg.handle.set_font(path_opt, text_size_px);
        write_metrics(&mut env, &out_metrics, metrics)
    }));
}

/// Pushes updated view state (scroll topRow, text selection, bidi toggle, scrollbar).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererUpdateViewState(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
    top_row: jint,
    sel_y1: jint,
    sel_y2: jint,
    sel_x1: jint,
    sel_x2: jint,
    bidi_enabled: jboolean,
    scrollbar_alpha: jfloat,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Ok(reg) = lookup(renderer) {
            reg.handle.update_view_state(ViewState {
                top_row,
                selection: SelectionState {
                    y1: sel_y1,
                    y2: sel_y2,
                    x1: sel_x1,
                    x2: sel_x2,
                },
                bidi_enabled: bidi_enabled != 0,
                scrollbar_alpha,
            });
        }
    }));
}

/// Marks the renderer dirty (e.g. cursor blink or theme color update).
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererNotifyDirty(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Ok(reg) = lookup(renderer) {
            reg.handle.notify_dirty();
        }
    }));
}

/// Delivers an Android Choreographer VSync tick to the GPU renderer.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererOnVsync(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Ok(reg) = lookup(renderer) {
            reg.handle.notify_vsync();
        }
    }));
}

/// Stops the GL render thread, clears any attached session wakeups, and frees
/// all EGL/GLES3 resources. Idempotent.
#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_rendererDestroy(
    _env: JNIEnv,
    _class: JClass,
    renderer: jlong,
) {
    if renderer == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let entry = registry()
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&renderer));
        if let Some(entry) = entry {
            entry.set_attached_session(None);
            entry.handle.shutdown();
        }
    }));
}
