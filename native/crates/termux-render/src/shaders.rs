//! Embedded GLSL ES 3.00 shaders for the 3-pass OpenGL ES 3.0 terminal renderer.
//!
//! * **Pass 1 (`QUAD_*`)**: instanced solid-color quads for non-default cell
//!   backgrounds, selection highlights, cursor (block/underline/bar),
//!   underline/strikethrough rules, and the translucent scrollbar thumb.
//! * **Pass 2 (`IMAGE_*`)**: textured quads for Sixel and iTerm2 inline images.
//! * **Pass 3 (`GLYPH_*`)**: single instanced draw call rendering both
//!   monochrome `GL_R8` glyphs (tinted with cell foreground RGBA) and full-color
//!   `GL_RGBA8` emoji glyphs using premultiplied alpha blending.

/// Pass 1 vertex shader: instanced solid rectangles.
pub const QUAD_VERT: &str = r#"#version 300 es
precision highp float;

layout(location = 0) in vec2 aUnitQuad;
layout(location = 1) in vec4 aRect;   // x, y, w, h in pixels
layout(location = 2) in vec4 aColor;  // normalized RGBA

uniform vec2 uViewport;
out vec4 vColor;

void main() {
    vec2 pos = aRect.xy + aUnitQuad * aRect.zw;
    vec2 ndc = (pos / uViewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    vColor = aColor;
}
"#;

/// Pass 1 fragment shader: premultiplied RGBA output.
pub const QUAD_FRAG: &str = r#"#version 300 es
precision mediump float;

in vec4 vColor;
out vec4 oColor;

void main() {
    oColor = vec4(vColor.rgb * vColor.a, vColor.a);
}
"#;

/// Pass 2 vertex shader: Sixel / iTerm2 inline image tile quad.
pub const IMAGE_VERT: &str = r#"#version 300 es
precision highp float;

layout(location = 0) in vec2 aUnitQuad;

uniform vec2 uViewport;
uniform vec4 uDstRect; // x, y, w, h in pixels
uniform vec4 uUvRect;  // u0, v0, du, dv

out vec2 vUv;

void main() {
    vec2 pos = uDstRect.xy + aUnitQuad * uDstRect.zw;
    vec2 ndc = (pos / uViewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    vUv = uUvRect.xy + aUnitQuad * uUvRect.zw;
}
"#;

/// Pass 2 fragment shader: premultiplied RGBA image sample.
/// Uses `highp` so UV coordinates stay exact across large Sixel/iTerm2 textures.
pub const IMAGE_FRAG: &str = r#"#version 300 es
precision highp float;

uniform sampler2D uImageTex;
in vec2 vUv;
out vec4 oColor;

void main() {
    vec4 c = texture(uImageTex, vUv);
    oColor = vec4(c.rgb * c.a, c.a);
}
"#;

/// Pass 3 vertex shader: instanced monochrome + color-emoji glyph atlas.
pub const GLYPH_VERT: &str = r#"#version 300 es
precision highp float;

layout(location = 0) in vec2 aUnitQuad;
layout(location = 1) in vec4 aDstRect; // x, y, w, h in pixels
layout(location = 2) in vec4 aUvRect;  // u0, v0, du, dv
layout(location = 3) in vec4 aColor;   // normalized RGBA foreground
layout(location = 4) in uint aFlags;   // bit0=color_emoji, bit1=fake_italic, bit2=fake_bold

uniform vec2 uViewport;

out vec2 vUv;
out vec4 vColor;
flat out uint vFlags;

void main() {
    // Synthetic italic skew matching Android Paint.setTextSkewX(-0.35f).
    float skew = ((aFlags & 2u) != 0u) ? (1.0 - aUnitQuad.y) * 0.35 * aDstRect.w : 0.0;
    vec2 pos = aDstRect.xy + aUnitQuad * aDstRect.zw + vec2(skew, 0.0);
    vec2 ndc = (pos / uViewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    vUv = aUvRect.xy + aUnitQuad * aUvRect.zw;
    vColor = aColor;
    vFlags = aFlags;
}
"#;

/// Pass 3 fragment shader: samples either `uMonoAtlas` (R8) or `uColorAtlas` (RGBA8)
/// and emits premultiplied RGBA so both coexist in a single instanced draw call.
/// Uses `highp` so 2048x2048 atlas UV lookups stay pixel-exact on fp16-mediump GPUs.
pub const GLYPH_FRAG: &str = r#"#version 300 es
precision highp float;

uniform sampler2D uMonoAtlas;
uniform sampler2D uColorAtlas;

in vec2 vUv;
in vec4 vColor;
flat in uint vFlags;

out vec4 oColor;

void main() {
    if ((vFlags & 1u) != 0u) {
        vec4 c = texture(uColorAtlas, vUv);
        float a = c.a * vColor.a;
        oColor = vec4(c.rgb * a, a);
    } else {
        float coverage = texture(uMonoAtlas, vUv).r;
        float a = coverage * vColor.a;
        oColor = vec4(vColor.rgb * a, a);
    }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_target_gles_300() {
        for src in [
            QUAD_VERT, QUAD_FRAG, IMAGE_VERT, IMAGE_FRAG, GLYPH_VERT, GLYPH_FRAG,
        ] {
            assert!(src.starts_with("#version 300 es"));
            assert!(src.contains("void main()"));
        }
    }
}
