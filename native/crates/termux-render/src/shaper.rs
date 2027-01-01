//! HarfBuzz (`rustybuzz`) contextual text shaping for Arabic/RTL runs and
//! combining-mark clusters, cached per `(row_generation, run_index, style_bits)`.

use std::collections::{HashMap, VecDeque};

use rustybuzz::{script, Direction, Face, Script, ShapePlan, UnicodeBuffer};

use crate::atlas::GlyphAtlas;
use crate::fonts::{wants_bold, wants_italic, FontCatalog};
use crate::types::{AtlasEntry, BidiRun};

/// More than the runs of a whole screen on which Arabic and Latin words alternate. With
/// less space every frame would shape all of them again.
const MAX_CACHED_SHAPED_RUNS: usize = 1024;

/// One shaped glyph inside a [`ShapedRun`], linked back to its logical cell index.
#[derive(Debug, Clone, Copy)]
pub struct ShapedGlyph {
    pub entry: AtlasEntry,
    /// Visual X pen position from the left edge of the shaped run (pixels).
    pub x_pos: f32,
    /// Vertical offset from the baseline (pixels, positive = upward).
    pub y_offset: f32,
    /// Index into `BidiRun::cells` that originated this glyph cluster.
    pub cell_index: usize,
    pub fake_bold: bool,
    pub fake_italic: bool,
}

/// Cached result of shaping a [`BidiRun`] with `rustybuzz`.
#[derive(Debug, Clone)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    /// Total visual advance width of the shaped run in pixels.
    pub total_advance: f32,
    /// Per-cell cumulative horizontal advance bounds (`len == run.cells.len() + 1`).
    /// For RTL runs, `cell_edges[0]` sits on the right (`total_advance`) and
    /// `cell_edges[n]` sits on the left (`0.0`), mirroring `TerminalTextLayout.ShapedRun`.
    pub cell_edges: Vec<f32>,
    /// The cell and glyph indices of all glyphs that may be visible in a cell, in this
    /// order. Glyphs often reach into the cells next to them.
    pub overlaps: Vec<(usize, usize)>,
}

impl ShapedRun {
    pub fn new(glyphs: Vec<ShapedGlyph>, total_advance: f32, cell_edges: Vec<f32>) -> Self {
        let cell_count = cell_edges.len() - 1;
        let is_descending = cell_edges.windows(2).all(|pair| pair[0] >= pair[1]);
        let mut overlaps = Vec::with_capacity(2 * glyphs.len());
        for (index, glyph) in glyphs.iter().enumerate() {
            if glyph.entry.width == 0 || glyph.entry.height == 0 {
                continue;
            }
            let cells = if is_descending && cell_count > 0 {
                // Ink that reaches out of the run belongs to its first or last cell.
                let left = glyph.x_pos + glyph.entry.bearing_x;
                let right = left + glyph.entry.width as f32;
                let first = cell_edges[1..cell_count].partition_point(|&edge| edge >= right);
                let end = 1 + cell_edges[1..cell_count].partition_point(|&edge| edge > left);
                first..end
            } else {
                0..cell_count
            };
            overlaps.extend(cells.map(|cell| (cell, index)));
        }
        overlaps.sort_unstable();
        Self {
            glyphs,
            total_advance,
            cell_edges,
            overlaps,
        }
    }
}

type ShaperCacheKey = (u64, usize, u8, u32, u64);

/// Bounded LRU-ish cache of shaped runs to keep steady-state Arabic/RTL rendering
/// allocation-free across frames. Automatically invalidates on font-size or
/// glyph-atlas epoch changes.
pub struct RowShaper {
    cache: HashMap<ShaperCacheKey, ShapedRun>,
    order: VecDeque<ShaperCacheKey>,
    /// By font, script and direction. Making one takes as long as shaping a short text.
    plans: Vec<((usize, Script, Direction), ShapePlan)>,
    last_atlas_epoch: u64,
    last_size_bits: u32,
}

impl Default for RowShaper {
    fn default() -> Self {
        Self::new()
    }
}

impl RowShaper {
    pub fn new() -> Self {
        Self {
            cache: HashMap::with_capacity(64),
            order: VecDeque::with_capacity(64),
            plans: Vec::new(),
            last_atlas_epoch: 0,
            last_size_bits: 0,
        }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.order.clear();
        self.plans.clear();
    }

    /// Returns a cached [`ShapedRun`] for `(row_generation, run_index, style_bits,
    /// text_size_px, atlas_epoch)`, shaping via `rustybuzz` and rasterizing
    /// missing glyphs into `atlas` on miss.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_run(
        &mut self,
        fonts: &mut FontCatalog,
        atlas: &mut GlyphAtlas,
        row_generation: u64,
        run_index: usize,
        text: &[char],
        run: &BidiRun,
        style_bits: u8,
    ) -> &ShapedRun {
        let size_bits = fonts.text_size_px().to_bits();
        let atlas_epoch = atlas.epoch();
        if self.last_atlas_epoch != atlas_epoch || self.last_size_bits != size_bits {
            self.clear_cache();
            self.last_atlas_epoch = atlas_epoch;
            self.last_size_bits = size_bits;
        }

        let key = (
            row_generation,
            run_index,
            style_bits & 3,
            size_bits,
            atlas_epoch,
        );
        if row_generation != 0 && self.cache.contains_key(&key) {
            return &self.cache[&key];
        }

        let shaped = compute_shaped_run(fonts, atlas, &mut self.plans, text, run, style_bits);
        let post_epoch = atlas.epoch();
        let store_key = (
            row_generation,
            run_index,
            style_bits & 3,
            size_bits,
            post_epoch,
        );
        if post_epoch != atlas_epoch {
            self.clear_cache();
            self.last_atlas_epoch = post_epoch;
        }

        let is_new = !self.cache.contains_key(&store_key);
        if is_new && self.cache.len() >= MAX_CACHED_SHAPED_RUNS {
            if let Some(oldest) = self.order.pop_front() {
                self.cache.remove(&oldest);
            }
        }
        if is_new {
            self.order.push_back(store_key);
        }
        self.cache.insert(store_key, shaped);
        &self.cache[&store_key]
    }
}

#[inline]
fn is_stripped_bidi_control(c: char) -> bool {
    matches!(
        c as u32,
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069 | 0x2028 | 0x2029
    )
}

fn compute_shaped_run(
    fonts: &mut FontCatalog,
    atlas: &mut GlyphAtlas,
    plans: &mut Vec<((usize, Script, Direction), ShapePlan)>,
    text: &[char],
    run: &BidiRun,
    style_bits: u8,
) -> ShapedRun {
    let cell_count = run.cells.len();
    if cell_count == 0 {
        return ShapedRun::new(Vec::new(), 0.0, vec![0.0]);
    }

    // Build a plain string preview to select the best covering font (e.g. Arabic
    // fallback font for RTL Arabic runs).
    let mut preview = String::new();
    for cell in &run.cells {
        if cell.bitmap || cell.start >= cell.end {
            continue;
        }
        for &ch in &text[cell.start..cell.end.min(text.len())] {
            if !is_stripped_bidi_control(ch) {
                preview.push(ch);
            }
        }
    }

    let is_rtl = run.is_rtl();
    let size_px = fonts.text_size_px();
    let fallback_cell_w = fonts.metrics().cell_width;

    // Try shaping the entire run with a single HarfBuzz face for proper Arabic
    // cursive joining and ligatures (e.g. لا).
    if let Some(font_id) = fonts.font_for_text(&preview, style_bits) {
        if let Some(shaped) = shape_with_face(
            fonts, atlas, plans, font_id, text, run, style_bits, is_rtl, size_px,
        ) {
            return shaped;
        }
    }

    // Fallback: emit one glyph per cell without shaping.
    let mut glyphs = Vec::with_capacity(cell_count);
    let mut cell_edges = vec![0.0f32; cell_count + 1];
    let mut pen_x = 0.0f32;
    let fake_bold = wants_bold(style_bits);
    let fake_italic = wants_italic(style_bits);

    for (idx, cell) in run.cells.iter().enumerate() {
        let cell_w = cell.width as f32 * fallback_cell_w;
        cell_edges[idx] = pen_x;
        if !cell.bitmap && cell.start < cell.end.min(text.len()) {
            let ch = text[cell.start];
            if let Some(entry) = atlas.get_or_insert_char(fonts, ch, style_bits) {
                glyphs.push(ShapedGlyph {
                    entry,
                    x_pos: pen_x,
                    y_offset: 0.0,
                    cell_index: idx,
                    fake_bold,
                    fake_italic,
                });
            }
        }
        pen_x += cell_w;
    }
    cell_edges[cell_count] = pen_x;
    ShapedRun::new(glyphs, pen_x, cell_edges)
}

#[allow(clippy::too_many_arguments)]
fn shape_with_face(
    fonts: &mut FontCatalog,
    atlas: &mut GlyphAtlas,
    plans: &mut Vec<((usize, Script, Direction), ShapePlan)>,
    font_id: usize,
    text: &[char],
    run: &BidiRun,
    style_bits: u8,
    is_rtl: bool,
    size_px: f32,
) -> Option<ShapedRun> {
    let cell_count = run.cells.len();
    let (units_per_em, infos_and_positions) = {
        let (font_bytes, face_index) = fonts.font_data(font_id)?;
        let face = Face::from_slice(font_bytes, face_index)?;
        let upem = face.units_per_em().max(1) as f32;

        let mut buffer = UnicodeBuffer::new();
        buffer.set_direction(if is_rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });

        for (cell_idx, cell) in run.cells.iter().enumerate() {
            if cell.bitmap || cell.start >= cell.end {
                buffer.add(' ', cell_idx as u32);
                continue;
            }
            let end = cell.end.min(text.len());
            for &ch in &text[cell.start..end] {
                if !is_stripped_bidi_control(ch) {
                    buffer.add(ch, cell_idx as u32);
                }
            }
        }

        buffer.guess_segment_properties();
        let key = (font_id, buffer.script(), buffer.direction());
        let plan_index = plans
            .iter()
            .position(|(other, _)| *other == key)
            .unwrap_or_else(|| {
                let script = Some(key.1).filter(|&script| script != script::UNKNOWN);
                let language = buffer.language();
                let plan = ShapePlan::new(&face, key.2, script, language.as_ref(), &[]);
                plans.push((key, plan));
                plans.len() - 1
            });
        let output = rustybuzz::shape_with_plan(&face, &plans[plan_index].1, buffer);
        let items: Vec<(u16, usize, i32, i32, i32)> = output
            .glyph_infos()
            .iter()
            .zip(output.glyph_positions().iter())
            .map(|(info, pos)| {
                (
                    info.glyph_id as u16,
                    (info.cluster as usize).min(cell_count.saturating_sub(1)),
                    pos.x_advance,
                    pos.x_offset,
                    pos.y_offset,
                )
            })
            .collect();
        (upem, items)
    };

    let scale = size_px / units_per_em;
    let fake_bold = wants_bold(style_bits) && !fonts.has_real_bold(font_id);
    let fake_italic = wants_italic(style_bits) && !fonts.has_real_italic(font_id);

    let mut glyphs = Vec::with_capacity(infos_and_positions.len());
    let mut cell_advances = vec![0.0f32; cell_count];
    let mut fallback_emitted = vec![false; cell_count];
    let mut pen_x = 0.0f32;

    for (glyph_id, cell_idx, x_adv, x_off, y_off) in infos_and_positions {
        let adv_px = x_adv as f32 * scale;
        let x_off_px = x_off as f32 * scale;
        let y_off_px = y_off as f32 * scale;

        if glyph_id != 0 {
            if let Some(entry) =
                atlas.get_or_insert_glyph(fonts, font_id, glyph_id, style_bits, Some(adv_px))
            {
                glyphs.push(ShapedGlyph {
                    entry,
                    x_pos: pen_x + x_off_px,
                    y_offset: y_off_px,
                    cell_index: cell_idx,
                    fake_bold,
                    fake_italic,
                });
            }
        } else if !fallback_emitted[cell_idx] {
            fallback_emitted[cell_idx] = true;
            // Missing glyph in primary run font (e.g. an emoji or ASCII digit
            // inside an Arabic run): look up in fallback fonts once per cell.
            let cell = run.cells[cell_idx];
            if !cell.bitmap && cell.start < cell.end.min(text.len()) {
                let ch = text[cell.start];
                if let Some(entry) = atlas.get_or_insert_char(fonts, ch, style_bits) {
                    // `adv_px` is that of the box for missing glyphs in the font of the
                    // run. With it this glyph would be stretched over its neighbors.
                    let fb_adv = if entry.advance > 0.0 {
                        entry.advance
                    } else {
                        adv_px
                    };
                    glyphs.push(ShapedGlyph {
                        entry,
                        x_pos: pen_x + x_off_px,
                        y_offset: y_off_px,
                        cell_index: cell_idx,
                        fake_bold,
                        fake_italic,
                    });
                    cell_advances[cell_idx] += fb_adv;
                    pen_x += fb_adv;
                    continue;
                }
            }
        }

        cell_advances[cell_idx] += adv_px;
        pen_x += adv_px;
    }

    let total_advance = pen_x;
    let mut cell_edges = vec![0.0f32; cell_count + 1];
    if is_rtl {
        // Logical cell 0 starts at the right edge (`total_advance`) and moves left.
        let mut cursor = total_advance;
        for i in 0..cell_count {
            cell_edges[i] = cursor;
            cursor = (cursor - cell_advances[i]).max(0.0);
        }
        cell_edges[cell_count] = cursor;
    } else {
        let mut cursor = 0.0f32;
        for i in 0..cell_count {
            cell_edges[i] = cursor;
            cursor += cell_advances[i];
        }
        cell_edges[cell_count] = cursor;
    }

    // Divide ligature cluster advances across zero-advance cells (e.g. Arabic لا)
    // so selection and per-cell clipping never collapse a cell to zero width.
    let mut i = 0;
    while i < cell_count {
        let mut limit = i + 1;
        while limit < cell_count && (cell_edges[limit + 1] - cell_edges[limit]).abs() < 1e-4 {
            limit += 1;
        }
        if (cell_edges[limit] - cell_edges[i]).abs() < 1e-4 && limit < cell_count {
            limit += 1;
        }
        let from = cell_edges[i];
        let to = cell_edges[limit];
        let span = (limit - i) as f32;
        for (offset, edge) in cell_edges[(i + 1)..limit].iter_mut().enumerate() {
            *edge = from + (to - from) * ((offset + 1) as f32 / span);
        }
        i = limit;
    }

    Some(ShapedRun::new(glyphs, total_advance, cell_edges))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bidi::BidiLayout;
    use termux_core::screen::text_style;

    #[test]
    fn shapes_arabic_run_and_caches_by_generation() {
        let mut fonts = FontCatalog::new(None, 24.0);
        let mut atlas = GlyphAtlas::new();
        let mut shaper = RowShaper::new();

        let text: Vec<char> = "سَلَام    ".chars().collect();
        let styles = vec![text_style::NORMAL; 8];
        let layout = BidiLayout::compute(&text, &styles, 8).expect("bidi layout");
        let rtl_run = &layout.runs()[0];
        assert!(rtl_run.is_rtl());

        let first_len = shaper
            .shape_run(&mut fonts, &mut atlas, 42, 0, &text, rtl_run, 0)
            .cell_edges
            .len();
        assert_eq!(first_len, rtl_run.cells.len() + 1);

        // Second call with the same generation hits cache.
        let cached = shaper.shape_run(&mut fonts, &mut atlas, 42, 0, &text, rtl_run, 0);
        assert_eq!(cached.cell_edges.len(), first_len);
    }

    #[test]
    fn emoji_in_arabic_text_keeps_its_own_width() {
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/TestColorEmoji.ttf");
        let mut fonts = FontCatalog::new(Some(font), 24.0);
        let mut atlas = GlyphAtlas::new();
        let text: Vec<char> = "ب🚀ب".chars().collect();
        let layout = BidiLayout::compute(&text, &[text_style::NORMAL; 4], 4).expect("bidi");
        let run = &layout.runs()[0];
        let emoji = run
            .cells
            .iter()
            .position(|cell| text[cell.start] == '🚀')
            .unwrap();

        let mut shaper = RowShaper::new();
        let shaped = shaper.shape_run(&mut fonts, &mut atlas, 1, 0, &text, run, 0);
        let width = shaped.cell_edges[emoji] - shaped.cell_edges[emoji + 1];
        assert!((width - 24.0).abs() < 0.01, "{width}");
    }
}
