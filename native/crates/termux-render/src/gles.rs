//! OpenGL ES 3.0 instanced rendering backend.
//!
//! Renders an entire terminal frame in 2 instanced draw calls (backgrounds +
//! glyphs) plus 1 textured draw call per visible Sixel/iTerm2 tile.
//! Compiles to a clean no-op stub on non-Android hosts so `cargo test` runs on Linux.

use crate::sixel_tex::{SixelDraw, SixelImageData};
use crate::types::{AtlasUpload, GlyphInstance, QuadInstance};

/// Everything required by [`GlesBackend::render_frame`] to paint one frame.
pub struct PreparedFrame<'a> {
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub clear_rgba: [f32; 4],
    pub mono_atlas_cleared: bool,
    pub color_atlas_cleared: bool,
    pub atlas_uploads: &'a [AtlasUpload],
    pub bitmaps_generation: u64,
    pub new_sixel_images: &'a [SixelImageData],
    pub bg_quads: &'a [QuadInstance],
    pub sixel_draws: &'a [SixelDraw],
    pub glyph_instances: &'a [GlyphInstance],
}

#[cfg(target_os = "android")]
mod imp {
    use super::PreparedFrame;
    use crate::shaders::{GLYPH_FRAG, GLYPH_VERT, IMAGE_FRAG, IMAGE_VERT, QUAD_FRAG, QUAD_VERT};
    use crate::sixel_tex::SixelTextureCache;
    use crate::types::{AtlasKind, GlyphInstance, QuadInstance};
    use std::ffi::{c_char, c_void};
    use std::mem::{offset_of, size_of};
    use std::ptr;

    type GLenum = u32;
    type GLuint = u32;
    type GLint = i32;
    type GLsizei = i32;
    type GLsizeiptr = isize;
    type GLboolean = u8;
    type GLbitfield = u32;
    type GLfloat = f32;

    const GL_FALSE: GLboolean = 0;
    const GL_TRIANGLE_STRIP: GLenum = 0x0005;
    const GL_ONE: GLenum = 1;
    const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
    const GL_BLEND: GLenum = 0x0BE2;
    const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
    const GL_TEXTURE_2D: GLenum = 0x0DE1;
    const GL_UNSIGNED_BYTE: GLenum = 0x1401;
    const GL_UNSIGNED_INT: GLenum = 0x1405;
    const GL_FLOAT: GLenum = 0x1406;
    const GL_RED: GLenum = 0x1903;
    const GL_RGBA: GLenum = 0x1908;
    const GL_LINEAR: GLint = 0x2601;
    const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
    const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
    const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
    const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
    const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;
    const GL_CLAMP_TO_EDGE: GLint = 0x812F;
    const GL_R8: GLint = 0x8229;
    const GL_RGBA8: GLint = 0x8058;
    const GL_TEXTURE0: GLenum = 0x84C0;
    const GL_TEXTURE1: GLenum = 0x84C1;
    const GL_ARRAY_BUFFER: GLenum = 0x8892;
    const GL_STREAM_DRAW: GLenum = 0x88E0;
    const GL_STATIC_DRAW: GLenum = 0x88E4;
    const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
    const GL_VERTEX_SHADER: GLenum = 0x8B31;
    const GL_COMPILE_STATUS: GLenum = 0x8B81;
    const GL_LINK_STATUS: GLenum = 0x8B82;
    const GL_INFO_LOG_LENGTH: GLenum = 0x8B84;

    #[link(name = "GLESv3")]
    extern "C" {
        fn glViewport(x: GLint, y: GLint, width: GLsizei, height: GLsizei);
        fn glClearColor(r: GLfloat, g: GLfloat, b: GLfloat, a: GLfloat);
        fn glClear(mask: GLbitfield);
        fn glEnable(cap: GLenum);
        fn glBlendFunc(sfactor: GLenum, dfactor: GLenum);
        fn glCreateShader(shader_type: GLenum) -> GLuint;
        fn glShaderSource(
            shader: GLuint,
            count: GLsizei,
            string: *const *const c_char,
            length: *const GLint,
        );
        fn glCompileShader(shader: GLuint);
        fn glGetShaderiv(shader: GLuint, pname: GLenum, params: *mut GLint);
        fn glGetShaderInfoLog(
            shader: GLuint,
            max_length: GLsizei,
            length: *mut GLsizei,
            info_log: *mut c_char,
        );
        fn glDeleteShader(shader: GLuint);
        fn glCreateProgram() -> GLuint;
        fn glAttachShader(program: GLuint, shader: GLuint);
        fn glLinkProgram(program: GLuint);
        fn glGetProgramiv(program: GLuint, pname: GLenum, params: *mut GLint);
        fn glGetProgramInfoLog(
            program: GLuint,
            max_length: GLsizei,
            length: *mut GLsizei,
            info_log: *mut c_char,
        );
        fn glDeleteProgram(program: GLuint);
        fn glUseProgram(program: GLuint);
        fn glGetUniformLocation(program: GLuint, name: *const c_char) -> GLint;
        fn glUniform1i(location: GLint, v0: GLint);
        fn glUniform2f(location: GLint, v0: GLfloat, v1: GLfloat);
        fn glUniform4f(location: GLint, v0: GLfloat, v1: GLfloat, v2: GLfloat, v3: GLfloat);
        fn glGenVertexArrays(n: GLsizei, arrays: *mut GLuint);
        fn glBindVertexArray(array: GLuint);
        fn glDeleteVertexArrays(n: GLsizei, arrays: *const GLuint);
        fn glGenBuffers(n: GLsizei, buffers: *mut GLuint);
        fn glBindBuffer(target: GLenum, buffer: GLuint);
        fn glBufferData(target: GLenum, size: GLsizeiptr, data: *const c_void, usage: GLenum);
        fn glBufferSubData(
            target: GLenum,
            offset: GLsizeiptr,
            size: GLsizeiptr,
            data: *const c_void,
        );
        fn glDeleteBuffers(n: GLsizei, buffers: *const GLuint);
        fn glEnableVertexAttribArray(index: GLuint);
        fn glVertexAttribPointer(
            index: GLuint,
            size: GLint,
            type_: GLenum,
            normalized: GLboolean,
            stride: GLsizei,
            pointer: *const c_void,
        );
        fn glVertexAttribIPointer(
            index: GLuint,
            size: GLint,
            type_: GLenum,
            stride: GLsizei,
            pointer: *const c_void,
        );
        fn glVertexAttribDivisor(index: GLuint, divisor: GLuint);
        fn glGenTextures(n: GLsizei, textures: *mut GLuint);
        fn glBindTexture(target: GLenum, texture: GLuint);
        fn glDeleteTextures(n: GLsizei, textures: *const GLuint);
        fn glActiveTexture(texture: GLenum);
        fn glPixelStorei(pname: GLenum, param: GLint);
        fn glTexParameteri(target: GLenum, pname: GLenum, param: GLint);
        fn glTexImage2D(
            target: GLenum,
            level: GLint,
            internalformat: GLint,
            width: GLsizei,
            height: GLsizei,
            border: GLint,
            format: GLenum,
            type_: GLenum,
            data: *const c_void,
        );
        fn glTexSubImage2D(
            target: GLenum,
            level: GLint,
            xoffset: GLint,
            yoffset: GLint,
            width: GLsizei,
            height: GLsizei,
            format: GLenum,
            type_: GLenum,
            data: *const c_void,
        );
        fn glDrawArrays(mode: GLenum, first: GLint, count: GLsizei);
        fn glDrawArraysInstanced(
            mode: GLenum,
            first: GLint,
            count: GLsizei,
            instancecount: GLsizei,
        );
    }

    pub struct GlesBackend {
        unit_quad_vbo: GLuint,

        quad_prog: GLuint,
        quad_vao: GLuint,
        quad_vbo: GLuint,
        quad_u_viewport: GLint,

        image_prog: GLuint,
        image_vao: GLuint,
        image_u_viewport: GLint,
        image_u_dst_rect: GLint,
        image_u_uv_rect: GLint,
        image_u_tex: GLint,

        glyph_prog: GLuint,
        glyph_vao: GLuint,
        glyph_vbo: GLuint,
        glyph_u_viewport: GLint,
        glyph_u_mono_atlas: GLint,
        glyph_u_color_atlas: GLint,

        mono_atlas_tex: GLuint,
        mono_atlas_size: u32,
        color_atlas_tex: GLuint,
        color_atlas_size: u32,

        sixel_cache: SixelTextureCache,
        context_lost: bool,
    }

    impl GlesBackend {
        pub fn new(mono_atlas_size: u32, color_atlas_size: u32) -> Result<Self, String> {
            unsafe {
                let quad_prog = link_program(QUAD_VERT, QUAD_FRAG)?;
                let image_prog = match link_program(IMAGE_VERT, IMAGE_FRAG) {
                    Ok(p) => p,
                    Err(e) => {
                        glDeleteProgram(quad_prog);
                        return Err(e);
                    }
                };
                let glyph_prog = match link_program(GLYPH_VERT, GLYPH_FRAG) {
                    Ok(p) => p,
                    Err(e) => {
                        glDeleteProgram(quad_prog);
                        glDeleteProgram(image_prog);
                        return Err(e);
                    }
                };

                let mut unit_quad_vbo = 0;
                glGenBuffers(1, &mut unit_quad_vbo);
                let unit_quad: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];
                glBindBuffer(GL_ARRAY_BUFFER, unit_quad_vbo);
                glBufferData(
                    GL_ARRAY_BUFFER,
                    size_of::<[f32; 8]>() as GLsizeiptr,
                    unit_quad.as_ptr().cast(),
                    GL_STATIC_DRAW,
                );

                // Pass 1 VAO: instanced solid quads.
                let mut quad_vao = 0;
                let mut quad_vbo = 0;
                glGenVertexArrays(1, &mut quad_vao);
                glGenBuffers(1, &mut quad_vbo);
                glBindVertexArray(quad_vao);
                glBindBuffer(GL_ARRAY_BUFFER, unit_quad_vbo);
                glEnableVertexAttribArray(0);
                glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, ptr::null());

                glBindBuffer(GL_ARRAY_BUFFER, quad_vbo);
                let q_stride = size_of::<QuadInstance>() as GLsizei;
                glEnableVertexAttribArray(1);
                glVertexAttribPointer(
                    1,
                    4,
                    GL_FLOAT,
                    GL_FALSE,
                    q_stride,
                    offset_of!(QuadInstance, rect) as *const c_void,
                );
                glVertexAttribDivisor(1, 1);
                glEnableVertexAttribArray(2);
                glVertexAttribPointer(
                    2,
                    4,
                    GL_FLOAT,
                    GL_FALSE,
                    q_stride,
                    offset_of!(QuadInstance, color) as *const c_void,
                );
                glVertexAttribDivisor(2, 1);

                // Pass 2 VAO: Sixel/iTerm2 textured quad.
                let mut image_vao = 0;
                glGenVertexArrays(1, &mut image_vao);
                glBindVertexArray(image_vao);
                glBindBuffer(GL_ARRAY_BUFFER, unit_quad_vbo);
                glEnableVertexAttribArray(0);
                glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, ptr::null());

                // Pass 3 VAO: instanced glyphs.
                let mut glyph_vao = 0;
                let mut glyph_vbo = 0;
                glGenVertexArrays(1, &mut glyph_vao);
                glGenBuffers(1, &mut glyph_vbo);
                glBindVertexArray(glyph_vao);
                glBindBuffer(GL_ARRAY_BUFFER, unit_quad_vbo);
                glEnableVertexAttribArray(0);
                glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, ptr::null());

                glBindBuffer(GL_ARRAY_BUFFER, glyph_vbo);
                let g_stride = size_of::<GlyphInstance>() as GLsizei;
                glEnableVertexAttribArray(1);
                glVertexAttribPointer(
                    1,
                    4,
                    GL_FLOAT,
                    GL_FALSE,
                    g_stride,
                    offset_of!(GlyphInstance, dst_rect) as *const c_void,
                );
                glVertexAttribDivisor(1, 1);
                glEnableVertexAttribArray(2);
                glVertexAttribPointer(
                    2,
                    4,
                    GL_FLOAT,
                    GL_FALSE,
                    g_stride,
                    offset_of!(GlyphInstance, uv_rect) as *const c_void,
                );
                glVertexAttribDivisor(2, 1);
                glEnableVertexAttribArray(3);
                glVertexAttribPointer(
                    3,
                    4,
                    GL_FLOAT,
                    GL_FALSE,
                    g_stride,
                    offset_of!(GlyphInstance, color) as *const c_void,
                );
                glVertexAttribDivisor(3, 1);
                glEnableVertexAttribArray(4);
                glVertexAttribIPointer(
                    4,
                    1,
                    GL_UNSIGNED_INT,
                    g_stride,
                    offset_of!(GlyphInstance, flags) as *const c_void,
                );
                glVertexAttribDivisor(4, 1);
                glBindVertexArray(0);

                // Allocate empty R8 mono atlas and RGBA8 color-emoji atlas.
                let mono_atlas_tex = create_atlas_texture(mono_atlas_size, AtlasKind::Mono);
                let color_atlas_tex = create_atlas_texture(color_atlas_size, AtlasKind::Color);

                glEnable(GL_BLEND);
                glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);

                let quad_u_viewport = glGetUniformLocation(quad_prog, c"uViewport".as_ptr());
                let image_u_viewport = glGetUniformLocation(image_prog, c"uViewport".as_ptr());
                let image_u_dst_rect = glGetUniformLocation(image_prog, c"uDstRect".as_ptr());
                let image_u_uv_rect = glGetUniformLocation(image_prog, c"uUvRect".as_ptr());
                let image_u_tex = glGetUniformLocation(image_prog, c"uImageTex".as_ptr());
                let glyph_u_viewport = glGetUniformLocation(glyph_prog, c"uViewport".as_ptr());
                let glyph_u_mono_atlas = glGetUniformLocation(glyph_prog, c"uMonoAtlas".as_ptr());
                let glyph_u_color_atlas = glGetUniformLocation(glyph_prog, c"uColorAtlas".as_ptr());

                Ok(Self {
                    unit_quad_vbo,
                    quad_prog,
                    quad_vao,
                    quad_vbo,
                    quad_u_viewport,
                    image_prog,
                    image_vao,
                    image_u_viewport,
                    image_u_dst_rect,
                    image_u_uv_rect,
                    image_u_tex,
                    glyph_prog,
                    glyph_vao,
                    glyph_vbo,
                    glyph_u_viewport,
                    glyph_u_mono_atlas,
                    glyph_u_color_atlas,
                    mono_atlas_tex,
                    mono_atlas_size,
                    color_atlas_tex,
                    color_atlas_size,
                    sixel_cache: SixelTextureCache::new(),
                    context_lost: false,
                })
            }
        }

        /// Marks the owning EGL context as lost/unbound so `Drop` skips GL calls.
        pub fn mark_context_lost(&mut self) {
            self.context_lost = true;
            let _ = self.sixel_cache.drain_all();
        }

        pub fn sixel_cache(&self) -> &SixelTextureCache {
            &self.sixel_cache
        }

        pub fn render_frame(&mut self, frame: &PreparedFrame<'_>) {
            if frame.viewport_width == 0 || frame.viewport_height == 0 {
                return;
            }
            unsafe {
                // 0. Sync glyph atlas resets and dirty glyph sub-image uploads.
                if frame.mono_atlas_cleared {
                    clear_atlas_texture(self.mono_atlas_tex, self.mono_atlas_size, AtlasKind::Mono);
                }
                if frame.color_atlas_cleared {
                    clear_atlas_texture(
                        self.color_atlas_tex,
                        self.color_atlas_size,
                        AtlasKind::Color,
                    );
                }
                if !frame.atlas_uploads.is_empty() {
                    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
                    for up in frame.atlas_uploads {
                        if up.width == 0 || up.height == 0 {
                            continue;
                        }
                        match up.kind {
                            AtlasKind::Mono => {
                                let expected =
                                    (up.width as usize).saturating_mul(up.height as usize);
                                if up.pixels.len() < expected
                                    || up.x.saturating_add(up.width) > self.mono_atlas_size
                                    || up.y.saturating_add(up.height) > self.mono_atlas_size
                                {
                                    continue;
                                }
                                glBindTexture(GL_TEXTURE_2D, self.mono_atlas_tex);
                                glTexSubImage2D(
                                    GL_TEXTURE_2D,
                                    0,
                                    up.x as GLint,
                                    up.y as GLint,
                                    up.width as GLsizei,
                                    up.height as GLsizei,
                                    GL_RED,
                                    GL_UNSIGNED_BYTE,
                                    up.pixels.as_ptr().cast(),
                                );
                            }
                            AtlasKind::Color => {
                                let expected = (up.width as usize)
                                    .saturating_mul(up.height as usize)
                                    .saturating_mul(4);
                                if up.pixels.len() < expected
                                    || up.x.saturating_add(up.width) > self.color_atlas_size
                                    || up.y.saturating_add(up.height) > self.color_atlas_size
                                {
                                    continue;
                                }
                                glBindTexture(GL_TEXTURE_2D, self.color_atlas_tex);
                                glTexSubImage2D(
                                    GL_TEXTURE_2D,
                                    0,
                                    up.x as GLint,
                                    up.y as GLint,
                                    up.width as GLsizei,
                                    up.height as GLsizei,
                                    GL_RGBA,
                                    GL_UNSIGNED_BYTE,
                                    up.pixels.as_ptr().cast(),
                                );
                            }
                        }
                    }
                }

                // Sync Sixel / iTerm2 inline image textures.
                let stale = self
                    .sixel_cache
                    .invalidate_if_needed(frame.bitmaps_generation);
                if !stale.is_empty() {
                    glDeleteTextures(stale.len() as GLsizei, stale.as_ptr());
                }
                if !frame.new_sixel_images.is_empty() {
                    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
                    for img in frame.new_sixel_images {
                        let expected = (img.width as usize)
                            .saturating_mul(img.height as usize)
                            .saturating_mul(4);
                        if self.sixel_cache.get(img.bitmap_num).is_some()
                            || img.width == 0
                            || img.height == 0
                            || img.rgba_pixels.len() < expected
                        {
                            continue;
                        }
                        let mut tex = 0;
                        glGenTextures(1, &mut tex);
                        glBindTexture(GL_TEXTURE_2D, tex);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
                        glTexImage2D(
                            GL_TEXTURE_2D,
                            0,
                            GL_RGBA8,
                            img.width as GLsizei,
                            img.height as GLsizei,
                            0,
                            GL_RGBA,
                            GL_UNSIGNED_BYTE,
                            img.rgba_pixels.as_ptr().cast(),
                        );
                        self.sixel_cache.insert(img.bitmap_num, tex);
                    }
                }

                // Clear viewport with default terminal background.
                glViewport(
                    0,
                    0,
                    frame.viewport_width as GLsizei,
                    frame.viewport_height as GLsizei,
                );
                glClearColor(
                    frame.clear_rgba[0],
                    frame.clear_rgba[1],
                    frame.clear_rgba[2],
                    frame.clear_rgba[3],
                );
                glClear(GL_COLOR_BUFFER_BIT);
                glEnable(GL_BLEND);
                glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);

                let vw = frame.viewport_width as f32;
                let vh = frame.viewport_height as f32;

                // Pass 1: instanced solid quads (backgrounds, cursor, selection, rules, scrollbar).
                if !frame.bg_quads.is_empty() {
                    let bytes = (frame.bg_quads.len() * size_of::<QuadInstance>()) as GLsizeiptr;
                    glUseProgram(self.quad_prog);
                    glUniform2f(self.quad_u_viewport, vw, vh);
                    glBindVertexArray(self.quad_vao);
                    glBindBuffer(GL_ARRAY_BUFFER, self.quad_vbo);
                    // Buffer orphaning avoids implicit CPU/GPU synchronization stalls.
                    glBufferData(GL_ARRAY_BUFFER, bytes, ptr::null(), GL_STREAM_DRAW);
                    glBufferSubData(GL_ARRAY_BUFFER, 0, bytes, frame.bg_quads.as_ptr().cast());
                    glDrawArraysInstanced(GL_TRIANGLE_STRIP, 0, 4, frame.bg_quads.len() as GLsizei);
                }

                // Pass 2: Sixel / iTerm2 inline image tiles.
                if !frame.sixel_draws.is_empty() {
                    glUseProgram(self.image_prog);
                    glUniform2f(self.image_u_viewport, vw, vh);
                    glUniform1i(self.image_u_tex, 0);
                    glActiveTexture(GL_TEXTURE0);
                    glBindVertexArray(self.image_vao);
                    let mut bound_tex: GLuint = 0;
                    for tile in frame.sixel_draws {
                        if let Some(tex) = self.sixel_cache.get(tile.bitmap_num) {
                            if tex != bound_tex {
                                glBindTexture(GL_TEXTURE_2D, tex);
                                bound_tex = tex;
                            }
                            glUniform4f(
                                self.image_u_dst_rect,
                                tile.dst_rect[0],
                                tile.dst_rect[1],
                                tile.dst_rect[2],
                                tile.dst_rect[3],
                            );
                            glUniform4f(
                                self.image_u_uv_rect,
                                tile.uv_rect[0],
                                tile.uv_rect[1],
                                tile.uv_rect[2],
                                tile.uv_rect[3],
                            );
                            glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
                        }
                    }
                }

                // Pass 3: single instanced draw call for all text glyphs + color emoji.
                if !frame.glyph_instances.is_empty() {
                    let bytes =
                        (frame.glyph_instances.len() * size_of::<GlyphInstance>()) as GLsizeiptr;
                    glUseProgram(self.glyph_prog);
                    glUniform2f(self.glyph_u_viewport, vw, vh);
                    glUniform1i(self.glyph_u_mono_atlas, 0);
                    glUniform1i(self.glyph_u_color_atlas, 1);
                    glActiveTexture(GL_TEXTURE0);
                    glBindTexture(GL_TEXTURE_2D, self.mono_atlas_tex);
                    glActiveTexture(GL_TEXTURE1);
                    glBindTexture(GL_TEXTURE_2D, self.color_atlas_tex);

                    glBindVertexArray(self.glyph_vao);
                    glBindBuffer(GL_ARRAY_BUFFER, self.glyph_vbo);
                    glBufferData(GL_ARRAY_BUFFER, bytes, ptr::null(), GL_STREAM_DRAW);
                    glBufferSubData(
                        GL_ARRAY_BUFFER,
                        0,
                        bytes,
                        frame.glyph_instances.as_ptr().cast(),
                    );
                    glDrawArraysInstanced(
                        GL_TRIANGLE_STRIP,
                        0,
                        4,
                        frame.glyph_instances.len() as GLsizei,
                    );
                }

                glBindVertexArray(0);
            }
        }
    }

    impl Drop for GlesBackend {
        fn drop(&mut self) {
            if self.context_lost {
                let _ = self.sixel_cache.drain_all();
                return;
            }
            unsafe {
                let sixels = self.sixel_cache.drain_all();
                if !sixels.is_empty() {
                    glDeleteTextures(sixels.len() as GLsizei, sixels.as_ptr());
                }
                let textures = [self.mono_atlas_tex, self.color_atlas_tex];
                glDeleteTextures(2, textures.as_ptr());
                let vaos = [self.quad_vao, self.image_vao, self.glyph_vao];
                glDeleteVertexArrays(3, vaos.as_ptr());
                let vbos = [self.unit_quad_vbo, self.quad_vbo, self.glyph_vbo];
                glDeleteBuffers(3, vbos.as_ptr());
                glDeleteProgram(self.quad_prog);
                glDeleteProgram(self.image_prog);
                glDeleteProgram(self.glyph_prog);
            }
        }
    }

    unsafe fn create_atlas_texture(size: u32, kind: AtlasKind) -> GLuint {
        let mut tex = 0;
        glGenTextures(1, &mut tex);
        glBindTexture(GL_TEXTURE_2D, tex);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        clear_atlas_texture(tex, size, kind);
        tex
    }

    unsafe fn clear_atlas_texture(tex: GLuint, size: u32, kind: AtlasKind) {
        glBindTexture(GL_TEXTURE_2D, tex);
        glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
        match kind {
            AtlasKind::Mono => {
                let zeros = vec![0u8; (size * size) as usize];
                glTexImage2D(
                    GL_TEXTURE_2D,
                    0,
                    GL_R8,
                    size as GLsizei,
                    size as GLsizei,
                    0,
                    GL_RED,
                    GL_UNSIGNED_BYTE,
                    zeros.as_ptr().cast(),
                );
            }
            AtlasKind::Color => {
                let zeros = vec![0u8; (size * size * 4) as usize];
                glTexImage2D(
                    GL_TEXTURE_2D,
                    0,
                    GL_RGBA8,
                    size as GLsizei,
                    size as GLsizei,
                    0,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    zeros.as_ptr().cast(),
                );
            }
        }
    }

    unsafe fn compile_shader(shader_type: GLenum, source: &str) -> Result<GLuint, String> {
        let shader = glCreateShader(shader_type);
        let ptr = source.as_ptr() as *const c_char;
        let len = source.len() as GLint;
        glShaderSource(shader, 1, &ptr, &len);
        glCompileShader(shader);
        let mut status = 0;
        glGetShaderiv(shader, GL_COMPILE_STATUS, &mut status);
        if status == 0 {
            let mut log_len = 0;
            glGetShaderiv(shader, GL_INFO_LOG_LENGTH, &mut log_len);
            let mut buf = vec![0u8; log_len.max(1) as usize];
            glGetShaderInfoLog(
                shader,
                buf.len() as GLsizei,
                ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_char,
            );
            glDeleteShader(shader);
            let msg = String::from_utf8_lossy(&buf).into_owned();
            return Err(format!("shader compile failed: {msg}"));
        }
        Ok(shader)
    }

    unsafe fn link_program(vert_src: &str, frag_src: &str) -> Result<GLuint, String> {
        let vs = compile_shader(GL_VERTEX_SHADER, vert_src)?;
        let fs = match compile_shader(GL_FRAGMENT_SHADER, frag_src) {
            Ok(s) => s,
            Err(e) => {
                glDeleteShader(vs);
                return Err(e);
            }
        };
        let prog = glCreateProgram();
        glAttachShader(prog, vs);
        glAttachShader(prog, fs);
        glLinkProgram(prog);
        glDeleteShader(vs);
        glDeleteShader(fs);

        let mut status = 0;
        glGetProgramiv(prog, GL_LINK_STATUS, &mut status);
        if status == 0 {
            let mut log_len = 0;
            glGetProgramiv(prog, GL_INFO_LOG_LENGTH, &mut log_len);
            let mut buf = vec![0u8; log_len.max(1) as usize];
            glGetProgramInfoLog(
                prog,
                buf.len() as GLsizei,
                ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_char,
            );
            glDeleteProgram(prog);
            let msg = String::from_utf8_lossy(&buf).into_owned();
            return Err(format!("program link failed: {msg}"));
        }
        Ok(prog)
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::PreparedFrame;
    use crate::sixel_tex::SixelTextureCache;

    pub struct GlesBackend {
        sixel_cache: SixelTextureCache,
    }

    impl GlesBackend {
        pub fn new(_mono_atlas_size: u32, _color_atlas_size: u32) -> Result<Self, String> {
            Err("GLES3 backend is only available on Android targets".to_string())
        }

        pub fn mark_context_lost(&mut self) {}

        pub fn sixel_cache(&self) -> &SixelTextureCache {
            &self.sixel_cache
        }

        pub fn render_frame(&mut self, _frame: &PreparedFrame<'_>) {}
    }
}

pub use imp::GlesBackend;
