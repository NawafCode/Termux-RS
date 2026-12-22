//! GPU texture cache for Sixel and iTerm2 inline images.
//!
//! Tracks uploaded textures by `(bitmap_num, bitmaps_generation)` so each
//! inline image is uploaded once and reused across frames until replaced or
//! garbage-collected by `TerminalBuffer`.

use std::collections::HashMap;

/// Metadata for a Sixel/iTerm2 tile emitted by [`crate::frame_builder::FrameBuilder`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SixelDraw {
    pub bitmap_num: i32,
    /// Destination pixel rectangle `[x, y, w, h]`.
    pub dst_rect: [f32; 4],
    /// Normalized source UV rectangle `[u0, v0, du, dv]`.
    pub uv_rect: [f32; 4],
}

/// CPU-side image payload captured during the short emulator snapshot lock when
/// a bitmap tile's texture is not yet present on the GPU.
#[derive(Debug, Clone)]
pub struct SixelImageData {
    pub bitmap_num: i32,
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Vec<u8>,
}

/// Bookkeeping table mapping `bitmap_num -> GL texture ID`, automatically
/// evicting stale entries whenever `bitmaps_generation` changes.
#[derive(Debug, Default)]
pub struct SixelTextureCache {
    generation: u64,
    textures: HashMap<i32, u32>,
}

impl SixelTextureCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns true if `bitmap_num` is already uploaded for `generation`.
    pub fn contains(&self, generation: u64, bitmap_num: i32) -> bool {
        self.generation == generation && self.textures.contains_key(&bitmap_num)
    }

    pub fn get(&self, bitmap_num: i32) -> Option<u32> {
        self.textures.get(&bitmap_num).copied()
    }

    pub fn insert(&mut self, bitmap_num: i32, tex_id: u32) {
        self.textures.insert(bitmap_num, tex_id);
    }

    /// If `generation` changed, returns all stale GL texture IDs to delete and
    /// clears the cache.
    pub fn invalidate_if_needed(&mut self, generation: u64) -> Vec<u32> {
        if self.generation == generation {
            return Vec::new();
        }
        self.generation = generation;
        self.textures.drain().map(|(_, tex)| tex).collect()
    }

    /// Drains all GL texture IDs for teardown or EGL context loss.
    pub fn drain_all(&mut self) -> Vec<u32> {
        self.generation = 0;
        self.textures.drain().map(|(_, tex)| tex).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_invalidates_on_generation_change() {
        let mut cache = SixelTextureCache::new();
        assert!(cache.invalidate_if_needed(1).is_empty());
        cache.insert(7, 101);
        cache.insert(8, 102);
        assert!(cache.contains(1, 7));
        assert!(!cache.contains(2, 7));

        let mut deleted = cache.invalidate_if_needed(2);
        deleted.sort_unstable();
        assert_eq!(deleted, vec![101, 102]);
        assert!(!cache.contains(2, 7));
    }
}
