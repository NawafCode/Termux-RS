//! Dedicated native OpenGL ES 3.0 render thread with zero-JNI dirty wakeups.
//!
//! When the Rust PTY reader thread finishes parsing a batch of terminal bytes,
//! it calls [`GpuRendererHandle::notify_dirty`] directly inside Rust—waking
//! this render thread in microseconds without touching the Android main thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use crate::atlas::GlyphAtlas;
use crate::bidi::BidiLayout;
use crate::egl::{release_native_window, EglState, NativeWindowPtr, SwapOutcome};
use crate::fonts::FontCatalog;
use crate::frame_builder::{CapturedScreen, FrameBuilder, ScreenSignature};
use crate::gles::{GlesBackend, PreparedFrame};
use crate::shaper::RowShaper;
use crate::sixel_tex::SixelTextureCache;
use crate::types::{FontMetrics, ViewState};

/// Source providing lock-minimal terminal snapshots to the render thread.
pub trait EmulatorSource: Send + Sync {
    fn capture_screen(
        &self,
        top_row: i32,
        sixel_cache: &SixelTextureCache,
    ) -> Option<CapturedScreen>;

    fn query_bidi_row(&self, external_row: i32) -> Option<(Vec<char>, Vec<u64>, usize)>;
}

/// Wrapper making `NativeWindowPtr` (`*mut c_void`) transferable to the GL thread.
struct SendWindow(NativeWindowPtr);

// SAFETY: Android `ANativeWindow*` is ref-counted and thread-safe to pass from
// the UI thread (where `ANativeWindow_fromSurface` acquires a ref) to the GL
// thread (which owns and releases that ref).
unsafe impl Send for SendWindow {}

enum RenderCommand {
    UpdateViewState(ViewState),
    SetEmulator(Option<Arc<dyn EmulatorSource>>),
    SetFont {
        font_path: Option<String>,
        text_size_px: f32,
        reply: Sender<FontMetrics>,
    },
    ResizeSurface {
        window: Option<SendWindow>,
        width: u32,
        height: u32,
    },
    DetachSurface(Sender<()>),
    Shutdown,
}

/// Shared wakeup primitives allowing lock-free dirty signaling from the PTY thread.
struct WakeState {
    dirty: AtomicBool,
    has_commands: AtomicBool,
    shutdown: AtomicBool,
    lock: Mutex<()>,
    condvar: Condvar,
}

impl WakeState {
    fn new() -> Self {
        Self {
            dirty: AtomicBool::new(true),
            has_commands: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            lock: Mutex::new(()),
            condvar: Condvar::new(),
        }
    }

    fn wake_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
        let _guard = self.lock.lock().unwrap();
        self.condvar.notify_one();
    }

    fn wake_command(&self) {
        self.has_commands.store(true, Ordering::Release);
        let _guard = self.lock.lock().unwrap();
        self.condvar.notify_one();
    }
}

/// Handle owned by the JNI registry for one active native GLES3 renderer.
pub struct GpuRendererHandle {
    tx: Mutex<Option<Sender<RenderCommand>>>,
    wake: Arc<WakeState>,
    emulator: Mutex<Option<Arc<dyn EmulatorSource>>>,
    metrics: Mutex<FontMetrics>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl GpuRendererHandle {
    /// Spawns the GL render thread, initializes EGL 1.4 + OpenGL ES 3.0 on
    /// `window`, and returns the handle on success. On failure (e.g. headless
    /// test environment or unsupported GPU), releases `window` cleanly and
    /// returns `Err(...)` so the caller can fall back to `Canvas`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window: NativeWindowPtr,
        width: u32,
        height: u32,
        text_size_px: f32,
        font_path: Option<String>,
        bidi_enabled: bool,
        emulator: Arc<dyn EmulatorSource>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<RenderCommand>();
        let (init_tx, init_rx) = mpsc::channel::<Result<FontMetrics, String>>();
        let wake = Arc::new(WakeState::new());
        let wake_clone = wake.clone();
        let emu_clone = emulator.clone();
        let send_win = SendWindow(window);

        let handle = thread::Builder::new()
            .name("TermuxGpuRender".to_string())
            .spawn(move || {
                run_render_loop(
                    send_win,
                    width,
                    height,
                    text_size_px,
                    font_path,
                    bidi_enabled,
                    emu_clone,
                    rx,
                    wake_clone,
                    init_tx,
                );
            })
            .map_err(|e| {
                release_native_window(window);
                format!("failed to spawn TermuxGpuRender thread: {e}")
            })?;

        match init_rx.recv() {
            Ok(Ok(metrics)) => Ok(Self {
                tx: Mutex::new(Some(tx)),
                wake,
                emulator: Mutex::new(Some(emulator)),
                metrics: Mutex::new(metrics),
                thread: Mutex::new(Some(handle)),
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("TermuxGpuRender thread exited during initialization".to_string())
            }
        }
    }

    pub fn metrics(&self) -> FontMetrics {
        *self.metrics.lock().unwrap()
    }

    /// Returns a lightweight closure suitable for `TerminalSession::set_frame_wake_callback`.
    pub fn make_dirty_waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let wake = self.wake.clone();
        Arc::new(move || wake.wake_dirty())
    }

    /// Marks the frame dirty and wakes the GL thread (lock-free atomic + condvar).
    pub fn notify_dirty(&self) {
        self.wake.wake_dirty();
    }

    /// Invoked on display VSync (if driven from Android `Choreographer`).
    pub fn notify_vsync(&self) {
        if self.wake.dirty.load(Ordering::Acquire) {
            let _guard = self.wake.lock.lock().unwrap();
            self.wake.condvar.notify_one();
        }
    }

    pub fn update_view_state(&self, state: ViewState) {
        self.send_cmd(RenderCommand::UpdateViewState(state));
    }

    pub fn set_emulator(&self, source: Option<Arc<dyn EmulatorSource>>) {
        *self.emulator.lock().unwrap() = source.clone();
        self.send_cmd(RenderCommand::SetEmulator(source));
    }

    pub fn set_font(&self, font_path: Option<String>, text_size_px: f32) -> FontMetrics {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send_cmd(RenderCommand::SetFont {
            font_path,
            text_size_px,
            reply: reply_tx,
        });
        if let Ok(m) = reply_rx.recv() {
            *self.metrics.lock().unwrap() = m;
            m
        } else {
            self.metrics()
        }
    }

    pub fn resize_surface(&self, window: Option<NativeWindowPtr>, width: u32, height: u32) {
        self.send_cmd(RenderCommand::ResizeSurface {
            window: window.map(SendWindow),
            width,
            height,
        });
    }

    /// Synchronously detaches the EGL surface on the GL thread before returning,
    /// satisfying Android's `SurfaceHolder.Callback.surfaceDestroyed` contract.
    pub fn detach_surface(&self) {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send_cmd(RenderCommand::DetachSurface(reply_tx));
        let _ = reply_rx.recv();
    }

    /// Computes Bidi layout for `external_row` on demand (only called during
    /// touch selection drag so selection handles match the GPU renderer).
    pub fn query_bidi_layout(&self, external_row: i32) -> Option<BidiLayout> {
        let emu = self.emulator.lock().unwrap().clone()?;
        let (text, styles, columns) = emu.query_bidi_row(external_row)?;
        BidiLayout::compute(&text, &styles, columns)
    }

    pub fn shutdown(&self) {
        if self.wake.shutdown.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(tx) = self.tx.lock().unwrap().take() {
            let _ = tx.send(RenderCommand::Shutdown);
        }
        self.wake.wake_command();
        if let Some(handle) = self.thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }

    fn send_cmd(&self, cmd: RenderCommand) {
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(cmd);
            self.wake.wake_command();
        } else if let RenderCommand::ResizeSurface {
            window: Some(SendWindow(ptr)),
            ..
        } = cmd
        {
            release_native_window(ptr);
        }
    }
}

impl Drop for GpuRendererHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_render_loop(
    window: SendWindow,
    mut width: u32,
    mut height: u32,
    text_size_px: f32,
    font_path: Option<String>,
    bidi_enabled: bool,
    emulator: Arc<dyn EmulatorSource>,
    rx: Receiver<RenderCommand>,
    wake: Arc<WakeState>,
    init_tx: Sender<Result<FontMetrics, String>>,
) {
    let mut egl = match EglState::new(window.0) {
        Ok(egl) => egl,
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let mut atlas = GlyphAtlas::new();
    let mut gles: Option<GlesBackend> =
        match GlesBackend::new(atlas.mono_size(), atlas.color_size()) {
            Ok(gles) => Some(gles),
            Err(err) => {
                let _ = init_tx.send(Err(err));
                return;
            }
        };
    let mut emulator: Option<Arc<dyn EmulatorSource>> = Some(emulator);
    let mut context_lost = false;

    let mut fonts = FontCatalog::new(font_path.as_deref(), text_size_px);
    let mut shaper = RowShaper::new();
    let mut builder = FrameBuilder::new();
    let mut view = ViewState {
        bidi_enabled,
        ..ViewState::default()
    };

    if let Some((sw, sh)) = egl.query_size() {
        width = sw;
        height = sh;
    }

    let _ = init_tx.send(Ok(fonts.metrics()));

    // The screen that the surface shows, if it was drawn with the current state.
    let mut shown: Option<ScreenSignature> = None;

    loop {
        // Wait until either a command arrived, dirty was raised, or shutdown requested.
        {
            let mut guard = wake.lock.lock().unwrap();
            while !wake.shutdown.load(Ordering::Acquire)
                && !wake.has_commands.load(Ordering::Acquire)
                && !(wake.dirty.load(Ordering::Acquire)
                    && egl.has_surface()
                    && gles.is_some()
                    && width > 0
                    && height > 0)
            {
                guard = wake.condvar.wait(guard).unwrap();
            }
        }

        // Drain all queued control commands first.
        wake.has_commands.store(false, Ordering::Release);
        let mut should_exit = wake.shutdown.load(Ordering::Acquire);
        let mut force_redraw = false;

        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                RenderCommand::UpdateViewState(next) => {
                    if view != next {
                        view = next;
                        force_redraw = true;
                    }
                }
                RenderCommand::SetEmulator(next) => {
                    emulator = next;
                    builder.clear_caches();
                    shaper.clear_cache();
                    force_redraw = true;
                }
                RenderCommand::SetFont {
                    font_path,
                    text_size_px,
                    reply,
                } => {
                    let metrics = fonts.set_font(font_path.as_deref(), text_size_px);
                    atlas.clear_all();
                    shaper.clear_cache();
                    builder.clear_caches();
                    let _ = reply.send(metrics);
                    force_redraw = true;
                }
                RenderCommand::ResizeSurface {
                    window,
                    width: new_w,
                    height: new_h,
                } => {
                    if let Some(SendWindow(win_ptr)) = window {
                        let attach_res = if context_lost || gles.is_none() {
                            egl.recreate_context(win_ptr)
                        } else {
                            egl.attach_surface(win_ptr)
                        };
                        match attach_res {
                            Ok(()) => {
                                if context_lost || gles.is_none() {
                                    atlas.clear_all();
                                    shaper.clear_cache();
                                    builder.clear_caches();
                                    match GlesBackend::new(atlas.mono_size(), atlas.color_size()) {
                                        Ok(new_gles) => {
                                            gles = Some(new_gles);
                                            context_lost = false;
                                        }
                                        Err(err) => {
                                            log::error!(
                                                "TermuxGpuRender GlesBackend rebuild failed: {err}"
                                            );
                                            gles = None;
                                            egl.destroy_context_and_surface();
                                            context_lost = true;
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                log::error!("TermuxGpuRender attach_surface failed: {err}");
                            }
                        }
                    }
                    width = new_w;
                    height = new_h;
                    if let Some((sw, sh)) = egl.query_size() {
                        width = sw;
                        height = sh;
                    }
                    force_redraw = true;
                }
                RenderCommand::DetachSurface(reply) => {
                    egl.detach_surface();
                    shown = None;
                    let _ = reply.send(());
                }
                RenderCommand::Shutdown => {
                    should_exit = true;
                }
            }
        }

        if should_exit {
            break;
        }
        if force_redraw {
            shown = None;
        }

        if !egl.has_surface() || gles.is_none() || width == 0 || height == 0 {
            if force_redraw {
                wake.dirty.store(true, Ordering::Release);
            }
            continue;
        }

        let was_dirty = wake.dirty.swap(false, Ordering::AcqRel);
        if !was_dirty && !force_redraw {
            continue;
        }

        let Some(gles_ref) = gles.as_mut() else {
            continue;
        };

        let Some(emu_ref) = emulator.as_ref() else {
            // Detached emulator during session switch: present clean black frame.
            let blank = PreparedFrame {
                viewport_width: width,
                viewport_height: height,
                clear_rgba: [0.0, 0.0, 0.0, 1.0],
                mono_atlas_cleared: false,
                color_atlas_cleared: false,
                atlas_uploads: &[],
                bitmaps_generation: gles_ref.sixel_cache().generation(),
                new_sixel_images: &[],
                bg_quads: &[],
                sixel_draws: &[],
                glyph_instances: &[],
            };
            shown = None;
            gles_ref.render_frame(&blank);
            let _ = egl.swap_buffers();
            continue;
        };

        let Some(screen) = emu_ref.capture_screen(view.top_row, gles_ref.sixel_cache()) else {
            wake.dirty.store(true, Ordering::Release);
            continue;
        };

        // Output wakes this thread directly and once more through the view, which
        // may have to scroll. Most of the time the second frame would be the same.
        let signature = screen.signature();
        if screen.new_sixel_images.is_empty() && shown.as_ref() == Some(&signature) {
            continue;
        }

        builder.build_frame(
            &screen,
            &view,
            width,
            height,
            &mut fonts,
            &mut atlas,
            &mut shaper,
        );
        let (mono_cleared, color_cleared, atlas_uploads) = atlas.take_uploads();

        let frame = PreparedFrame {
            viewport_width: width,
            viewport_height: height,
            clear_rgba: builder.clear_rgba,
            mono_atlas_cleared: mono_cleared,
            color_atlas_cleared: color_cleared,
            atlas_uploads: &atlas_uploads,
            bitmaps_generation: screen.bitmaps_generation,
            new_sixel_images: &screen.new_sixel_images,
            bg_quads: &builder.bg_quads,
            sixel_draws: &builder.sixel_draws,
            glyph_instances: &builder.glyph_instances,
        };

        gles_ref.render_frame(&frame);
        shown = None;
        match egl.swap_buffers() {
            SwapOutcome::Presented => shown = Some(signature),
            SwapOutcome::SurfaceLost => {
                egl.detach_surface();
                wake.dirty.store(true, Ordering::Release);
            }
            SwapOutcome::ContextLost => {
                log::warn!("TermuxGpuRender observed EGL_CONTEXT_LOST; tearing down GL state");
                if let Some(mut dead_gles) = gles.take() {
                    dead_gles.mark_context_lost();
                }
                egl.destroy_context_and_surface();
                context_lost = true;
                atlas.clear_all();
                shaper.clear_cache();
                builder.clear_caches();
                wake.dirty.store(true, Ordering::Release);
            }
        }
    }

    // Tear down GL objects before EGL context is destroyed; skip GL calls if
    // no surface/context is currently bound on this thread. `egl` drops right
    // after at function exit.
    if let Some(mut g) = gles.take() {
        if !egl.has_surface() {
            g.mark_context_lost();
        }
    }
}
