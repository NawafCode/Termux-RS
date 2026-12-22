//! Skyline-packed GPU Glyph Atlas with O(1) ASCII cache and Color Emoji plane.
//!
//! Maintains two texture planes:
//! - **Mono (`GL_R8`, `2048×2048`)** for crisp antialiased monochrome glyphs.
//! - **Color (`GL_RGBA8`, `1024×1024`)** for full-color emoji glyphs.

use std::collections::HashMap;

use crate::fonts::{wants_bold, FontCatalog};
use crate::types::{AtlasEntry, AtlasKind, AtlasUpload};

pub const MONO_ATLAS_SIZE: u32 = 2048;
pub const COLOR_ATLAS_SIZE: u32 = 1024;
const PADDING: u32 = 1;

#[derive(Debug, Clone, Copy)]
struct SkylineNode {
    x: u32,
    y: u32,
    width: u32,
}

/// Fast bottom-left Skyline rectangle bin packer (zero external deps).
#[derive(Debug, Clone)]
struct SkylinePacker {
    size: u32,
    nodes: Vec<SkylineNode>,
}

impl SkylinePacker {
    fn new(size: u32) -> Self {
        Self {
            size,
            nodes: vec![SkylineNode {
                x: 0,
                y: 0,
                width: size,
            }],
        }
    }

    fn reset(&mut self) {
        self.nodes.clear();
        self.nodes.push(SkylineNode {
            x: 0,
            y: 0,
            width: self.size,
        });
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let w = width + PADDING;
        let h = height + PADDING;
        if w == 0 || h == 0 || w > self.size || h > self.size {
            return None;
        }

        let mut best_y = u32::MAX;
        let mut best_width = u32::MAX;
        let mut best_index: Option<usize> = None;
        let mut best_x = 0u32;

        for i in 0..self.nodes.len() {
            if let Some(y) = self.fit(i, w, h) {
                if y + h < best_y || (y + h == best_y && self.nodes[i].width < best_width) {
                    best_y = y + h;
                    best_width = self.nodes[i].width;
                    best_index = Some(i);
                    best_x = self.nodes[i].x;
                }
            }
        }

        let idx = best_index?;
        let y = best_y - h;
        let new_node = SkylineNode {
            x: best_x,
            y: y + h,
            width: w,
        };
        self.nodes.insert(idx, new_node);

        // Trim or remove nodes overlapped by the newly placed rectangle.
        let i = idx + 1;
        while i < self.nodes.len() {
            let prev = self.nodes[i - 1];
            let prev_right = prev.x + prev.width;
            if self.nodes[i].x < prev_right {
                let shrink = prev_right - self.nodes[i].x;
                if self.nodes[i].width <= shrink {
                    self.nodes.remove(i);
                    continue;
                } else {
                    self.nodes[i].x += shrink;
                    self.nodes[i].width -= shrink;
                    break;
                }
            } else {
                break;
            }
        }

        // Merge adjacent nodes at the same height.
        let mut i = 0;
        while i + 1 < self.nodes.len() {
            if self.nodes[i].y == self.nodes[i + 1].y {
                self.nodes[i].width += self.nodes[i + 1].width;
                self.nodes.remove(i + 1);
            } else {
                i += 1;
            }
        }

        Some((best_x, y))
    }

    fn fit(&self, start_idx: usize, width: u32, height: u32) -> Option<u32> {
        let x = self.nodes[start_idx].x;
        if x + width > self.size {
            return None;
        }
        let mut width_left = width;
        let mut i = start_idx;
        let mut y = self.nodes[start_idx].y;
        while width_left > 0 {
            if i >= self.nodes.len() {
                return None;
            }
            y = y.max(self.nodes[i].y);
            if y + height > self.size {
                return None;
            }
            width_left = width_left.saturating_sub(self.nodes[i].width);
            i += 1;
        }
        Some(y)
    }
}

/// CPU-side glyph atlas cache and dirty-upload queue consumed by `GlesBackend`.
pub struct GlyphAtlas {
    mono_packer: SkylinePacker,
    color_packer: SkylinePacker,
    /// O(1) zero-hash direct cache for printable ASCII (`0..128`) × 4 font styles.
    ascii_cache: [[Option<AtlasEntry>; 128]; 4],
    /// General cache keyed by `(font_id, glyph_id, style_bits & 3)` shared by
    /// direct char rendering and `rustybuzz` shaped Arabic/RTL runs.
    glyph_cache: HashMap<(usize, u16, u8), AtlasEntry>,
    pending_uploads: Vec<AtlasUpload>,
    mono_cleared: bool,
    color_cleared: bool,
    /// Incremented whenever either atlas plane resets/clears so callers
    /// (such as `FrameBuilder` / `RowShaper`) detect mid-frame resets and
    /// never reference stale UV rectangles.
    epoch: u64,
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphAtlas {
    pub fn new() -> Self {
        Self::with_sizes(MONO_ATLAS_SIZE, COLOR_ATLAS_SIZE)
    }

    pub fn with_sizes(mono_size: u32, color_size: u32) -> Self {
        Self {
            mono_packer: SkylinePacker::new(mono_size),
            color_packer: SkylinePacker::new(color_size),
            ascii_cache: [[None; 128]; 4],
            glyph_cache: HashMap::with_capacity(512),
            pending_uploads: Vec::new(),
            mono_cleared: false,
            color_cleared: false,
            epoch: 1,
        }
    }

    #[inline]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[inline]
    pub fn mono_size(&self) -> u32 {
        self.mono_packer.size
    }

    #[inline]
    pub fn color_size(&self) -> u32 {
        self.color_packer.size
    }

    /// Clears both atlas planes (e.g. when font family or text size changes).
    pub fn clear_all(&mut self) {
        self.mono_packer.reset();
        self.color_packer.reset();
        self.ascii_cache = [[None; 128]; 4];
        self.glyph_cache.clear();
        self.pending_uploads.clear();
        self.mono_cleared = true;
        self.color_cleared = true;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Returns `(mono_cleared, color_cleared, pending_uploads)` for the GL thread.
    pub fn take_uploads(&mut self) -> (bool, bool, Vec<AtlasUpload>) {
        let mono = std::mem::take(&mut self.mono_cleared);
        let color = std::mem::take(&mut self.color_cleared);
        let uploads = std::mem::take(&mut self.pending_uploads);
        (mono, color, uploads)
    }

    /// Looks up or rasterizes a single Unicode character `c` with `style_bits`.
    #[inline]
    pub fn get_or_insert_char(
        &mut self,
        fonts: &mut FontCatalog,
        c: char,
        style_bits: u8,
    ) -> Option<AtlasEntry> {
        let style_idx = (style_bits & 3) as usize;
        let cp = c as u32;
        if cp < 128 {
            if let Some(entry) = self.ascii_cache[style_idx][cp as usize] {
                return Some(entry);
            }
            let (font_id, glyph_id) = fonts.font_for_char(c, style_bits)?;
            let entry = self.get_or_insert_glyph(fonts, font_id, glyph_id, style_bits, None)?;
            self.ascii_cache[style_idx][cp as usize] = Some(entry);
            return Some(entry);
        }

        let (font_id, glyph_id) = fonts.font_for_char(c, style_bits)?;
        self.get_or_insert_glyph(fonts, font_id, glyph_id, style_bits, None)
    }

    /// Looks up or rasterizes `(font_id, glyph_id, style_bits)` into the atlas.
    pub fn get_or_insert_glyph(
        &mut self,
        fonts: &mut FontCatalog,
        font_id: usize,
        glyph_id: u16,
        style_bits: u8,
        advance_override: Option<f32>,
    ) -> Option<AtlasEntry> {
        let key = (font_id, glyph_id, style_bits & 3);
        if let Some(&cached) = self.glyph_cache.get(&key) {
            let mut out = cached;
            if let Some(adv) = advance_override {
                out.advance = adv;
            }
            return Some(out);
        }

        let fake_bold = wants_bold(style_bits) && !fonts.has_real_bold(font_id);
        let size_px = fonts.text_size_px();
        let raster = fonts.rasterize_glyph(font_id, glyph_id, size_px, fake_bold)?;

        if raster.width == 0 || raster.height == 0 {
            let cached = AtlasEntry {
                kind: raster.kind,
                bearing_x: raster.bearing_x,
                bearing_y: raster.bearing_y,
                width: 0,
                height: 0,
                advance: raster.advance,
                uv: [0.0; 4],
            };
            self.glyph_cache.insert(key, cached);
            let mut out = cached;
            if let Some(adv) = advance_override {
                out.advance = adv;
            }
            return Some(out);
        }

        let (x, y, atlas_size) = self.allocate_region(raster.kind, raster.width, raster.height)?;
        let inv = 1.0 / atlas_size as f32;
        let cached = AtlasEntry {
            kind: raster.kind,
            bearing_x: raster.bearing_x,
            bearing_y: raster.bearing_y,
            width: raster.width,
            height: raster.height,
            advance: raster.advance,
            uv: [
                x as f32 * inv,
                y as f32 * inv,
                raster.width as f32 * inv,
                raster.height as f32 * inv,
            ],
        };

        self.pending_uploads.push(AtlasUpload {
            kind: raster.kind,
            x,
            y,
            width: raster.width,
            height: raster.height,
            pixels: raster.pixels,
        });
        self.glyph_cache.insert(key, cached);
        let mut out = cached;
        if let Some(adv) = advance_override {
            out.advance = adv;
        }
        Some(out)
    }

    fn allocate_region(&mut self, kind: AtlasKind, w: u32, h: u32) -> Option<(u32, u32, u32)> {
        match kind {
            AtlasKind::Mono => {
                if let Some((x, y)) = self.mono_packer.allocate(w, h) {
                    return Some((x, y, self.mono_packer.size));
                }
                // Atlas full: reset mono plane, bump epoch, and retry once cleanly.
                self.mono_packer.reset();
                for style_row in &mut self.ascii_cache {
                    for slot in style_row.iter_mut() {
                        if slot.is_some_and(|e| e.kind == AtlasKind::Mono) {
                            *slot = None;
                        }
                    }
                }
                self.glyph_cache.retain(|_, v| v.kind != AtlasKind::Mono);
                self.pending_uploads.retain(|u| u.kind != AtlasKind::Mono);
                self.mono_cleared = true;
                self.epoch = self.epoch.wrapping_add(1);
                let (x, y) = self.mono_packer.allocate(w, h)?;
                Some((x, y, self.mono_packer.size))
            }
            AtlasKind::Color => {
                if let Some((x, y)) = self.color_packer.allocate(w, h) {
                    return Some((x, y, self.color_packer.size));
                }
                self.color_packer.reset();
                for style_row in &mut self.ascii_cache {
                    for slot in style_row.iter_mut() {
                        if slot.is_some_and(|e| e.kind == AtlasKind::Color) {
                            *slot = None;
                        }
                    }
                }
                self.glyph_cache.retain(|_, v| v.kind != AtlasKind::Color);
                self.pending_uploads.retain(|u| u.kind != AtlasKind::Color);
                self.color_cleared = true;
                self.epoch = self.epoch.wrapping_add(1);
                let (x, y) = self.color_packer.allocate(w, h)?;
                Some((x, y, self.color_packer.size))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skyline_packs_without_overlap_and_resets_cleanly() {
        let mut packer = SkylinePacker::new(64);
        let mut rects = Vec::new();
        for _ in 0..9 {
            let (x, y) = packer.allocate(16, 16).expect("should fit");
            for &(ox, oy) in &rects {
                let overlap = x < ox + 16 && ox < x + 16 && y < oy + 16 && oy < y + 16;
                assert!(!overlap, "overlapping rects ({x},{y}) and ({ox},{oy})");
            }
            rects.push((x, y));
        }
        // Eventually overflows 64x64 with 1px padding.
        while packer.allocate(16, 16).is_some() {}
        packer.reset();
        assert_eq!(packer.allocate(16, 16), Some((0, 0)));
    }

    #[test]
    fn atlas_caches_ascii_and_emits_valid_uvs() {
        let mut fonts = FontCatalog::new(None, 20.0);
        let mut atlas = GlyphAtlas::with_sizes(256, 128);
        if let Some(entry) = atlas.get_or_insert_char(&mut fonts, 'A', 0) {
            assert!(entry.uv[0] >= 0.0 && entry.uv[0] + entry.uv[2] <= 1.0);
            assert!(entry.uv[1] >= 0.0 && entry.uv[1] + entry.uv[3] <= 1.0);
            let (_, _, uploads) = atlas.take_uploads();
            assert_eq!(uploads.len(), 1);

            // Second lookup hits O(1) ASCII cache without new uploads.
            let entry2 = atlas.get_or_insert_char(&mut fonts, 'A', 0).unwrap();
            assert_eq!(entry, entry2);
            let (_, _, uploads2) = atlas.take_uploads();
            assert!(uploads2.is_empty());
        }
    }
}
