//! EGL 1.4 / OpenGL ES 3.0 surface & context lifecycle over Android's
//! `ANativeWindow`.
//!
//! On non-Android hosts (for unit tests on Linux), compiles to a lightweight
//! no-op stub so the rest of `termux-render` remains testable without EGL.

use std::ffi::c_void;

/// Opaque handle representing Android's `ANativeWindow*`.
pub type NativeWindowPtr = *mut c_void;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapOutcome {
    Presented,
    SurfaceLost,
    ContextLost,
}

#[cfg(target_os = "android")]
mod imp {
    use super::{NativeWindowPtr, SwapOutcome};
    use std::ffi::c_void;
    use std::ptr;

    type EGLDisplay = *mut c_void;
    type EGLConfig = *mut c_void;
    type EGLContext = *mut c_void;
    type EGLSurface = *mut c_void;
    type EGLNativeDisplayType = *mut c_void;
    type EGLNativeWindowType = *mut c_void;
    type EGLint = i32;
    type EGLBoolean = u32;

    const EGL_FALSE: EGLBoolean = 0;
    const EGL_DEFAULT_DISPLAY: EGLNativeDisplayType = ptr::null_mut();
    const EGL_NO_DISPLAY: EGLDisplay = ptr::null_mut();
    const EGL_NO_CONTEXT: EGLContext = ptr::null_mut();
    const EGL_NO_SURFACE: EGLSurface = ptr::null_mut();

    const EGL_SUCCESS: EGLint = 0x3000;
    const EGL_BAD_CONTEXT: EGLint = 0x3006;
    const EGL_BAD_SURFACE: EGLint = 0x300D;
    const EGL_CONTEXT_LOST: EGLint = 0x300E;
    const EGL_RED_SIZE: EGLint = 0x3024;
    const EGL_GREEN_SIZE: EGLint = 0x3023;
    const EGL_BLUE_SIZE: EGLint = 0x3022;
    const EGL_ALPHA_SIZE: EGLint = 0x3021;
    const EGL_SURFACE_TYPE: EGLint = 0x3033;
    const EGL_NONE: EGLint = 0x3038;
    const EGL_RENDERABLE_TYPE: EGLint = 0x3040;
    const EGL_WIDTH: EGLint = 0x3057;
    const EGL_HEIGHT: EGLint = 0x3056;
    const EGL_CONTEXT_CLIENT_VERSION: EGLint = 0x3098;
    const EGL_WINDOW_BIT: EGLint = 0x0004;
    const EGL_OPENGL_ES3_BIT: EGLint = 0x0040;

    #[link(name = "EGL")]
    extern "C" {
        fn eglGetDisplay(display_id: EGLNativeDisplayType) -> EGLDisplay;
        fn eglInitialize(dpy: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> EGLBoolean;
        fn eglChooseConfig(
            dpy: EGLDisplay,
            attrib_list: *const EGLint,
            configs: *mut EGLConfig,
            config_size: EGLint,
            num_config: *mut EGLint,
        ) -> EGLBoolean;
        fn eglCreateContext(
            dpy: EGLDisplay,
            config: EGLConfig,
            share_context: EGLContext,
            attrib_list: *const EGLint,
        ) -> EGLContext;
        fn eglCreateWindowSurface(
            dpy: EGLDisplay,
            config: EGLConfig,
            win: EGLNativeWindowType,
            attrib_list: *const EGLint,
        ) -> EGLSurface;
        fn eglMakeCurrent(
            dpy: EGLDisplay,
            draw: EGLSurface,
            read: EGLSurface,
            ctx: EGLContext,
        ) -> EGLBoolean;
        fn eglSwapInterval(dpy: EGLDisplay, interval: EGLint) -> EGLBoolean;
        fn eglSwapBuffers(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
        fn eglQuerySurface(
            dpy: EGLDisplay,
            surface: EGLSurface,
            attribute: EGLint,
            value: *mut EGLint,
        ) -> EGLBoolean;
        fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
        fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> EGLBoolean;
        fn eglGetError() -> EGLint;
    }

    #[link(name = "android")]
    extern "C" {
        fn ANativeWindow_release(window: *mut c_void);
    }

    pub struct EglState {
        display: EGLDisplay,
        config: EGLConfig,
        context: EGLContext,
        surface: EGLSurface,
        window: NativeWindowPtr,
    }

    impl EglState {
        /// Initializes EGL + an OpenGL ES 3.0 context and binds it to `window`.
        ///
        /// Takes ownership of one reference to `window` (released on drop or
        /// when replaced/detached).
        pub fn new(window: NativeWindowPtr) -> Result<Self, String> {
            if window.is_null() {
                return Err("ANativeWindow is null".to_string());
            }
            unsafe {
                let display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
                if display == EGL_NO_DISPLAY {
                    ANativeWindow_release(window);
                    return Err("eglGetDisplay failed".to_string());
                }
                let mut major = 0;
                let mut minor = 0;
                if eglInitialize(display, &mut major, &mut minor) == EGL_FALSE {
                    ANativeWindow_release(window);
                    return Err(format!("eglInitialize failed: 0x{:x}", eglGetError()));
                }

                let config_attribs: [EGLint; 13] = [
                    EGL_RENDERABLE_TYPE,
                    EGL_OPENGL_ES3_BIT,
                    EGL_SURFACE_TYPE,
                    EGL_WINDOW_BIT,
                    EGL_RED_SIZE,
                    8,
                    EGL_GREEN_SIZE,
                    8,
                    EGL_BLUE_SIZE,
                    8,
                    EGL_ALPHA_SIZE,
                    8,
                    EGL_NONE,
                ];
                let mut config: EGLConfig = ptr::null_mut();
                let mut num_configs: EGLint = 0;
                if eglChooseConfig(
                    display,
                    config_attribs.as_ptr(),
                    &mut config,
                    1,
                    &mut num_configs,
                ) == EGL_FALSE
                    || num_configs < 1
                {
                    let err = eglGetError();
                    // Never call eglTerminate on EGL_DEFAULT_DISPLAY: Android HWUI/Skia
                    // shares the default display across the entire app process.
                    ANativeWindow_release(window);
                    return Err(format!(
                        "eglChooseConfig (GLES3 RGBA8) failed: num={num_configs}, err=0x{err:x}"
                    ));
                }

                let context_attribs: [EGLint; 3] = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
                let context =
                    eglCreateContext(display, config, EGL_NO_CONTEXT, context_attribs.as_ptr());
                if context == EGL_NO_CONTEXT {
                    let err = eglGetError();
                    ANativeWindow_release(window);
                    return Err(format!("eglCreateContext(GLES3) failed: 0x{err:x}"));
                }

                let surface = eglCreateWindowSurface(display, config, window, ptr::null());
                if surface == EGL_NO_SURFACE {
                    let err = eglGetError();
                    eglDestroyContext(display, context);
                    ANativeWindow_release(window);
                    return Err(format!("eglCreateWindowSurface failed: 0x{err:x}"));
                }

                if eglMakeCurrent(display, surface, surface, context) == EGL_FALSE {
                    let err = eglGetError();
                    eglDestroySurface(display, surface);
                    eglDestroyContext(display, context);
                    ANativeWindow_release(window);
                    return Err(format!("eglMakeCurrent failed: 0x{err:x}"));
                }

                // Sync swaps with display VSync; Choreographer pacing avoids
                // back-pressure stalls on 90/120/144Hz panels.
                let _ = eglSwapInterval(display, 1);

                Ok(Self {
                    display,
                    config,
                    context,
                    surface,
                    window,
                })
            }
        }

        pub fn has_surface(&self) -> bool {
            self.surface != EGL_NO_SURFACE && self.context != EGL_NO_CONTEXT
        }

        /// Destroys both the EGL surface and context (e.g. after `EGL_CONTEXT_LOST`),
        /// keeping the shared default display alive for the rest of the process.
        pub fn destroy_context_and_surface(&mut self) {
            self.detach_surface();
            unsafe {
                if self.display != EGL_NO_DISPLAY && self.context != EGL_NO_CONTEXT {
                    let _ = eglDestroyContext(self.display, self.context);
                    self.context = EGL_NO_CONTEXT;
                }
            }
        }

        /// Recreates the EGL context and binds it to `window` (used to recover
        /// cleanly after `EGL_CONTEXT_LOST`).
        pub fn recreate_context(&mut self, window: NativeWindowPtr) -> Result<(), String> {
            self.destroy_context_and_surface();
            if window.is_null() {
                return Err("ANativeWindow is null".to_string());
            }
            unsafe {
                let context_attribs: [EGLint; 3] = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
                let context = eglCreateContext(
                    self.display,
                    self.config,
                    EGL_NO_CONTEXT,
                    context_attribs.as_ptr(),
                );
                if context == EGL_NO_CONTEXT {
                    let err = eglGetError();
                    ANativeWindow_release(window);
                    return Err(format!("eglCreateContext(GLES3) failed: 0x{err:x}"));
                }
                self.context = context;
            }
            self.attach_surface(window)
        }

        /// Detaches and destroys the current window surface while keeping the
        /// EGL context (and all GL textures/shaders) alive across pause/resume.
        pub fn detach_surface(&mut self) {
            unsafe {
                if self.display != EGL_NO_DISPLAY {
                    let _ = eglMakeCurrent(
                        self.display,
                        EGL_NO_SURFACE,
                        EGL_NO_SURFACE,
                        EGL_NO_CONTEXT,
                    );
                    if self.surface != EGL_NO_SURFACE {
                        let _ = eglDestroySurface(self.display, self.surface);
                        self.surface = EGL_NO_SURFACE;
                    }
                }
                if !self.window.is_null() {
                    ANativeWindow_release(self.window);
                    self.window = ptr::null_mut();
                }
            }
        }

        /// Replaces the window surface with a new `ANativeWindow` (taking
        /// ownership of one reference).
        pub fn attach_surface(&mut self, window: NativeWindowPtr) -> Result<(), String> {
            self.detach_surface();
            if window.is_null() {
                return Err("ANativeWindow is null".to_string());
            }
            unsafe {
                let surface =
                    eglCreateWindowSurface(self.display, self.config, window, ptr::null());
                if surface == EGL_NO_SURFACE {
                    let err = eglGetError();
                    ANativeWindow_release(window);
                    return Err(format!("eglCreateWindowSurface failed: 0x{err:x}"));
                }
                if eglMakeCurrent(self.display, surface, surface, self.context) == EGL_FALSE {
                    let err = eglGetError();
                    eglDestroySurface(self.display, surface);
                    ANativeWindow_release(window);
                    return Err(format!("eglMakeCurrent failed: 0x{err:x}"));
                }
                let _ = eglSwapInterval(self.display, 1);
                self.surface = surface;
                self.window = window;
                Ok(())
            }
        }

        pub fn query_size(&self) -> Option<(u32, u32)> {
            if self.surface == EGL_NO_SURFACE {
                return None;
            }
            unsafe {
                let mut w = 0;
                let mut h = 0;
                if eglQuerySurface(self.display, self.surface, EGL_WIDTH, &mut w) == EGL_FALSE
                    || eglQuerySurface(self.display, self.surface, EGL_HEIGHT, &mut h) == EGL_FALSE
                {
                    return None;
                }
                if w > 0 && h > 0 {
                    Some((w as u32, h as u32))
                } else {
                    None
                }
            }
        }

        pub fn swap_buffers(&self) -> SwapOutcome {
            if self.surface == EGL_NO_SURFACE || self.context == EGL_NO_CONTEXT {
                return SwapOutcome::SurfaceLost;
            }
            unsafe {
                if eglSwapBuffers(self.display, self.surface) != EGL_FALSE {
                    return SwapOutcome::Presented;
                }
                match eglGetError() {
                    EGL_CONTEXT_LOST | EGL_BAD_CONTEXT => SwapOutcome::ContextLost,
                    EGL_BAD_SURFACE => SwapOutcome::SurfaceLost,
                    EGL_SUCCESS => {
                        log::warn!("eglSwapBuffers returned false with EGL_SUCCESS");
                        SwapOutcome::SurfaceLost
                    }
                    other => {
                        log::warn!("eglSwapBuffers failed with 0x{other:x}");
                        SwapOutcome::SurfaceLost
                    }
                }
            }
        }
    }

    impl Drop for EglState {
        fn drop(&mut self) {
            // Destroy only our own surface and context; never call eglTerminate
            // on the process-wide EGL_DEFAULT_DISPLAY shared with Android HWUI.
            self.destroy_context_and_surface();
            self.display = EGL_NO_DISPLAY;
        }
    }

    /// Releases a raw `ANativeWindow*` that was never handed to [`EglState`].
    pub fn release_native_window(window: NativeWindowPtr) {
        if !window.is_null() {
            unsafe {
                ANativeWindow_release(window);
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::{NativeWindowPtr, SwapOutcome};

    pub struct EglState;

    impl EglState {
        pub fn new(_window: NativeWindowPtr) -> Result<Self, String> {
            Err("EGL rendering is only available on Android targets".to_string())
        }

        pub fn has_surface(&self) -> bool {
            false
        }

        pub fn detach_surface(&mut self) {}

        pub fn destroy_context_and_surface(&mut self) {}

        pub fn recreate_context(&mut self, _window: NativeWindowPtr) -> Result<(), String> {
            Err("EGL rendering is only available on Android targets".to_string())
        }

        pub fn attach_surface(&mut self, _window: NativeWindowPtr) -> Result<(), String> {
            Err("EGL rendering is only available on Android targets".to_string())
        }

        pub fn query_size(&self) -> Option<(u32, u32)> {
            None
        }

        pub fn swap_buffers(&self) -> SwapOutcome {
            SwapOutcome::SurfaceLost
        }
    }

    pub fn release_native_window(_window: NativeWindowPtr) {}
}

pub use imp::{release_native_window, EglState};
