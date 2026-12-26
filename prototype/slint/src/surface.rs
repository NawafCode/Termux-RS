//! Draws the terminal into textures, in the OpenGL context of Slint.

use std::ffi::CStr;
use std::num::NonZeroU32;

use glow::HasContext;
use slint::{BorrowedOpenGLTextureBuilder, BorrowedOpenGLTextureOrigin, Image};
use termux_render::atlas::{COLOR_ATLAS_SIZE, MONO_ATLAS_SIZE};
use termux_render::gles::{GlesBackend, PreparedFrame};
use termux_render::SixelTextureCache;

struct Target {
    framebuffer: glow::Framebuffer,
    texture: glow::Texture,
    size: (u32, u32),
}

pub struct Surface {
    gl: glow::Context,
    backend: GlesBackend,
    /// Slint only redraws an image that changed, so two textures take turns.
    targets: [Target; 2],
    next: usize,
}

impl Surface {
    pub fn new(
        get_proc_address: &dyn Fn(&CStr) -> *const std::ffi::c_void,
    ) -> Result<Self, String> {
        // SAFETY: Slint made its context current before it called the notifier.
        unsafe {
            let gl = glow::Context::from_loader_function_cstr(get_proc_address);
            let saved = SavedState::new(&gl);
            let backend = GlesBackend::new(MONO_ATLAS_SIZE, COLOR_ATLAS_SIZE);
            let targets = [Target::new(&gl)?, Target::new(&gl)?];
            saved.restore(&gl);
            Ok(Self {
                gl,
                backend: backend?,
                targets,
                next: 0,
            })
        }
    }

    pub fn sixel_cache(&self) -> &SixelTextureCache {
        self.backend.sixel_cache()
    }

    pub fn draw(&mut self, frame: &PreparedFrame) -> Image {
        let target = &mut self.targets[self.next];
        self.next = 1 - self.next;
        let gl = &self.gl;
        let (width, height) = (frame.viewport_width, frame.viewport_height);
        // SAFETY: called from the notifier, so the context is current.
        unsafe {
            let saved = SavedState::new(gl);
            if target.size != (width, height) {
                target.resize(gl, width, height);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            // `GlesBackend` expects a context of its own.
            for capability in CAPABILITIES {
                gl.disable(capability);
            }
            gl.color_mask(true, true, true, true);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            for unit in 0..2 {
                gl.bind_sampler(unit, None);
            }
            gl.active_texture(glow::TEXTURE0);
            self.backend.render_frame(frame);
            saved.restore(gl);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                eprintln!("OpenGL error {error:#x}");
            }
            let id: NonZeroU32 = target.texture.0;
            BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, [width, height].into())
                .origin(BorrowedOpenGLTextureOrigin::BottomLeft)
                .build()
        }
    }
}

impl Target {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
            (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
        Ok(Self {
            framebuffer: gl.create_framebuffer()?,
            texture,
            size: (0, 0),
        })
    }

    unsafe fn resize(&mut self, gl: &glow::Context, width: u32, height: u32) {
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(self.texture),
            0,
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        if status != glow::FRAMEBUFFER_COMPLETE {
            eprintln!("incomplete framebuffer {status:#x}");
        }
        self.size = (width, height);
    }
}

const CAPABILITIES: [u32; 5] = [
    glow::SCISSOR_TEST,
    glow::STENCIL_TEST,
    glow::DEPTH_TEST,
    glow::CULL_FACE,
    glow::BLEND,
];

/// The state of the context that drawing the terminal changes.
///
/// Skia remembers what it set and Slint does not tell it to look again, so without
/// this the rest of the window is drawn with the size and the textures of the terminal.
struct SavedState {
    framebuffer: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    clear_color: [f32; 4],
    enabled: [bool; 5],
    color_mask: [bool; 4],
    blend: [i32; 4],
    program: Option<glow::Program>,
    vertex_array: Option<glow::VertexArray>,
    array_buffer: Option<glow::Buffer>,
    unpack_buffer: Option<glow::Buffer>,
    unpack: [(u32, i32); 2],
    active_texture: u32,
    units: [(Option<glow::Texture>, Option<glow::Sampler>); 2],
}

impl SavedState {
    unsafe fn new(gl: &glow::Context) -> Self {
        let integer = |name| gl.get_parameter_i32(name);
        let name = |parameter| NonZeroU32::new(integer(parameter) as u32);
        let mut viewport = [0; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let mut clear_color = [0.0; 4];
        gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear_color);
        let active_texture = integer(glow::ACTIVE_TEXTURE) as u32;
        let units = [0, 1].map(|unit| {
            gl.active_texture(glow::TEXTURE0 + unit);
            (
                name(glow::TEXTURE_BINDING_2D).map(glow::NativeTexture),
                name(glow::SAMPLER_BINDING).map(glow::NativeSampler),
            )
        });
        gl.active_texture(active_texture);
        Self {
            framebuffer: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
            viewport,
            clear_color,
            enabled: CAPABILITIES.map(|capability| gl.is_enabled(capability)),
            color_mask: gl.get_parameter_bool_array(glow::COLOR_WRITEMASK),
            blend: [
                glow::BLEND_SRC_RGB,
                glow::BLEND_DST_RGB,
                glow::BLEND_SRC_ALPHA,
                glow::BLEND_DST_ALPHA,
            ]
            .map(integer),
            program: name(glow::CURRENT_PROGRAM).map(glow::NativeProgram),
            vertex_array: name(glow::VERTEX_ARRAY_BINDING).map(glow::NativeVertexArray),
            array_buffer: name(glow::ARRAY_BUFFER_BINDING).map(glow::NativeBuffer),
            unpack_buffer: name(glow::PIXEL_UNPACK_BUFFER_BINDING).map(glow::NativeBuffer),
            unpack: [glow::UNPACK_ALIGNMENT, glow::UNPACK_ROW_LENGTH]
                .map(|name| (name, integer(name))),
            active_texture,
            units,
        }
    }

    unsafe fn restore(self, gl: &glow::Context) {
        gl.bind_framebuffer(glow::FRAMEBUFFER, self.framebuffer);
        let [x, y, width, height] = self.viewport;
        gl.viewport(x, y, width, height);
        let [red, green, blue, alpha] = self.clear_color;
        gl.clear_color(red, green, blue, alpha);
        for (capability, enabled) in CAPABILITIES.into_iter().zip(self.enabled) {
            if enabled {
                gl.enable(capability);
            } else {
                gl.disable(capability);
            }
        }
        let [red, green, blue, alpha] = self.color_mask;
        gl.color_mask(red, green, blue, alpha);
        let [source, target, source_alpha, target_alpha] = self.blend.map(|value| value as u32);
        gl.blend_func_separate(source, target, source_alpha, target_alpha);
        gl.use_program(self.program);
        gl.bind_vertex_array(self.vertex_array);
        gl.bind_buffer(glow::ARRAY_BUFFER, self.array_buffer);
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, self.unpack_buffer);
        for (name, value) in self.unpack {
            gl.pixel_store_i32(name, value);
        }
        for (unit, (texture, sampler)) in (0..).zip(self.units) {
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, texture);
            gl.bind_sampler(unit, sampler);
        }
        gl.active_texture(self.active_texture);
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: Slint calls the notifier for the teardown while the context is current.
        unsafe {
            for target in &self.targets {
                self.gl.delete_framebuffer(target.framebuffer);
                self.gl.delete_texture(target.texture);
            }
        }
    }
}
