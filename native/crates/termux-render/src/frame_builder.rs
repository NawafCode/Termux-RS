//! Platform-independent frame compiler converting a lock-minimal terminal
//! snapshot into GPU draw batches (`QuadInstance`, `SixelDraw`, `GlyphInstance`).
//!
//! Keeping frame compilation completely independent of EGL/GLES allows thorough
//! unit testing of ASCII fast paths, Arabic/Bidi runs, selection, cursor styles,
//! truecolor/dim/inverse, and Sixel tile geometry on Linux hosts.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use termux_core::emulator::{
    TerminalEmulator, TERMINAL_CURSOR_STYLE_BAR, TERMINAL_CURSOR_STYLE_BLOCK,
    TERMINAL_CURSOR_STYLE_UNDERLINE,
};
use termux_core::screen::text_style;
use termux_core::wcwidth;

use crate::atlas::GlyphAtlas;
use crate::bidi::BidiLayout;
use crate::fonts::{wants_bold, wants_italic, FontCatalog};
use crate::shaper::{RowShaper, ShapedRun};
use crate::sixel_tex::{SixelDraw, SixelImageData, SixelTextureCache};
use crate::types::{
    AtlasKind, BidiRun, FontMetrics, GlyphInstance, QuadInstance, ViewState, FONT_STYLE_BOLD,
    FONT_STYLE_ITALIC, GLYPH_FLAG_COLOR_EMOJI, GLYPH_FLAG_FAKE_BOLD, GLYPH_FLAG_FAKE_ITALIC,
};

const MAX_BIDI_CACHE_ENTRIES: usize = 128;

/// Pre-extracted Sixel/iTerm2 tile placement for one column in a captured row.
#[derive(Debug, Clone, Copy)]
pub struct CapturedSixelTile {
    pub column: usize,
    pub bitmap_num: i32,
    pub uv_rect: [f32; 4],
}

/// Immutable snapshot of one visible row copied under the brief emulator lock.
#[derive(Debug, Clone)]
pub struct CapturedRow {
    pub generation: u64,
    pub may_contain_bidi: bool,
    pub text: Vec<char>,
    pub styles: Vec<u64>,
    pub sixel_tiles: Vec<CapturedSixelTile>,
}

/// Immutable snapshot of all visible terminal state captured in `< 50µs` so the
/// emulator mutex can be released before glyph rasterization and GL drawing.
#[derive(Debug, Clone)]
pub struct CapturedScreen {
    pub columns: usize,
    pub rows: usize,
    pub cursor_col: i32,
    pub cursor_row: i32,
    pub cursor_style: i32,
    pub cursor_visible: bool,
    pub reverse_video: bool,
    pub active_rows: usize,
    pub active_transcript_rows: usize,
    pub top_row: i32,
    pub palette: [i32; text_style::NUM_INDEXED_COLORS as usize],
    pub screen_generation: u64,
    pub bitmaps_generation: u64,
    pub new_sixel_images: Vec<SixelImageData>,
    pub visible_rows: Vec<Option<CapturedRow>>,
}

/// What a [`CapturedScreen`] looks like, to tell whether drawing it again would
/// change anything. The generation of a row changes with every write to it and is
/// never used for another row.
#[derive(Debug, PartialEq)]
pub struct ScreenSignature {
    size: (usize, usize),
    /// Column, row and style, or `None` if the cursor is not visible.
    cursor: Option<(i32, i32, i32)>,
    reverse_video: bool,
    /// Rows in total and in the history, for the scroll bar.
    active_rows: (usize, usize),
    top_row: i32,
    palette: [i32; text_style::NUM_INDEXED_COLORS as usize],
    bitmaps_generation: u64,
    row_generations: Vec<Option<u64>>,
}

impl CapturedScreen {
    pub fn signature(&self) -> ScreenSignature {
        ScreenSignature {
            size: (self.columns, self.rows),
            cursor: self.cursor_visible.then_some((
                self.cursor_col,
                self.cursor_row,
                self.cursor_style,
            )),
            reverse_video: self.reverse_video,
            active_rows: (self.active_rows, self.active_transcript_rows),
            top_row: self.top_row,
            palette: self.palette,
            bitmaps_generation: self.bitmaps_generation,
            row_generations: self
                .visible_rows
                .iter()
                .map(|row| row.as_ref().map(|row| row.generation))
                .collect(),
        }
    }

    /// Copies the currently visible rows and any uncached Sixel/iTerm2 images
    /// from `emu` while the caller holds the emulator mutex.
    pub fn capture_from_emulator(
        emu: &TerminalEmulator,
        top_row: i32,
        sixel_cache: &SixelTextureCache,
    ) -> Self {
        let screen = emu.get_screen();
        let columns = emu.columns().max(1) as usize;
        let rows = emu.rows().max(1) as usize;
        let active_transcript_rows = screen.active_transcript_rows();
        let active_rows = screen.active_rows();
        let bitmaps_generation = screen.bitmaps_generation();
        let min_ext = -(active_transcript_rows as i32);
        let max_ext = screen.screen_rows() as i32;

        let mut visible_rows = Vec::with_capacity(rows);
        let mut new_sixel_images = Vec::new();
        let mut queued_bitmap_nums: Vec<i32> = Vec::new();

        for row_idx in 0..rows {
            let ext_row = top_row + row_idx as i32;
            if ext_row < min_ext || ext_row >= max_ext {
                visible_rows.push(None);
                continue;
            }
            let internal_row = screen.external_to_internal_row(ext_row);
            let Some(row) = screen.row_at(internal_row) else {
                visible_rows.push(None);
                continue;
            };

            let styles = row.styles().to_vec();
            let mut sixel_tiles = Vec::new();
            if row.has_terminal_bitmap {
                for (col, &style) in styles.iter().enumerate().take(columns) {
                    if text_style::is_terminal_bitmap(style) {
                        if let Some(img) = screen.get_terminal_bitmap(style) {
                            if let Some((l, t, r, b)) = screen.get_sixel_rect(style) {
                                let bitmap_num = text_style::get_terminal_bitmap_num(style);
                                let iw = img.width.max(1) as f32;
                                let ih = img.height.max(1) as f32;
                                let uv = [
                                    l as f32 / iw,
                                    t as f32 / ih,
                                    (r - l) as f32 / iw,
                                    (b - t) as f32 / ih,
                                ];
                                sixel_tiles.push(CapturedSixelTile {
                                    column: col,
                                    bitmap_num,
                                    uv_rect: uv,
                                });
                                if !sixel_cache.contains(bitmaps_generation, bitmap_num)
                                    && !queued_bitmap_nums.contains(&bitmap_num)
                                {
                                    queued_bitmap_nums.push(bitmap_num);
                                    new_sixel_images.push(SixelImageData {
                                        bitmap_num,
                                        width: img.width,
                                        height: img.height,
                                        rgba_pixels: img.pixels.to_vec(),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            visible_rows.push(Some(CapturedRow {
                generation: row.generation(),
                may_contain_bidi: row.may_contain_bidi(),
                text: row.text().to_vec(),
                styles,
                sixel_tiles,
            }));
        }

        Self {
            columns,
            rows,
            cursor_col: emu.get_cursor_col(),
            cursor_row: emu.get_cursor_row(),
            cursor_style: emu.get_cursor_style(),
            cursor_visible: emu.should_cursor_be_visible(),
            reverse_video: emu.is_reverse_video(),
            active_rows,
            active_transcript_rows,
            top_row,
            palette: emu.colors.current_colors,
            screen_generation: screen.screen_generation(),
            bitmaps_generation,
            new_sixel_images,
            visible_rows,
        }
    }
}

/// Reusable frame compiler producing Pass 1/2/3 GPU batches with minimal heap churn.
pub struct FrameBuilder {
    pub clear_rgba: [f32; 4],
    pub bg_quads: Vec<QuadInstance>,
    pub sixel_draws: Vec<SixelDraw>,
    pub glyph_instances: Vec<GlyphInstance>,
    bidi_cache: HashMap<(u64, usize), Option<Arc<BidiLayout>>>,
    bidi_order: VecDeque<(u64, usize)>,
}

impl Default for FrameBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameBuilder {
    pub fn new() -> Self {
        Self {
            clear_rgba: [0.0, 0.0, 0.0, 1.0],
            bg_quads: Vec::with_capacity(256),
            sixel_draws: Vec::new(),
            glyph_instances: Vec::with_capacity(4096),
            bidi_cache: HashMap::with_capacity(64),
            bidi_order: VecDeque::with_capacity(64),
        }
    }

    pub fn clear_caches(&mut self) {
        self.bidi_cache.clear();
        self.bidi_order.clear();
    }

    /// Compiles `screen` + `view` into GPU draw instances using `fonts`, `atlas`,
    /// and `shaper`. If an atlas plane fills and resets mid-frame, automatically
    /// rebuilds the frame once against the fresh atlas epoch so zero stale UVs
    /// are ever emitted.
    #[allow(clippy::too_many_arguments)]
    pub fn build_frame(
        &mut self,
        screen: &CapturedScreen,
        view: &ViewState,
        viewport_width: u32,
        viewport_height: u32,
        fonts: &mut FontCatalog,
        atlas: &mut GlyphAtlas,
        shaper: &mut RowShaper,
    ) {
        for attempt in 0..2 {
            let start_epoch = atlas.epoch();
            self.build_frame_pass(
                screen,
                view,
                viewport_width,
                viewport_height,
                fonts,
                atlas,
                shaper,
            );
            if atlas.epoch() == start_epoch || attempt == 1 {
                break;
            }
            shaper.clear_cache();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_frame_pass(
        &mut self,
        screen: &CapturedScreen,
        view: &ViewState,
        viewport_width: u32,
        viewport_height: u32,
        fonts: &mut FontCatalog,
        atlas: &mut GlyphAtlas,
        shaper: &mut RowShaper,
    ) {
        self.bg_quads.clear();
        self.sixel_draws.clear();
        self.glyph_instances.clear();

        let metrics = fonts.metrics();
        let cell_w = metrics.cell_width;
        let line_h = metrics.line_spacing as f32;
        let top_pad = metrics.line_spacing_and_ascent as f32;
        let palette = &screen.palette;

        let default_bg_argb = palette[text_style::COLOR_INDEX_BACKGROUND as usize];
        let default_fg_argb = palette[text_style::COLOR_INDEX_FOREGROUND as usize];
        let cursor_argb = palette[text_style::COLOR_INDEX_CURSOR as usize];
        let clear_argb = if screen.reverse_video {
            default_fg_argb
        } else {
            default_bg_argb
        };
        self.clear_rgba = argb_to_rgba(clear_argb);

        let columns = screen.columns;
        let sel = view.selection;

        for (row_idx, maybe_row) in screen.visible_rows.iter().enumerate() {
            let ext_row = screen.top_row + row_idx as i32;
            // Match TerminalRenderer.java exact vertical geometry:
            // row_top = top_pad + row_idx * line_h,
            // row_bottom = row_top + line_h,
            // baseline = row_bottom - top_pad = (row_idx + 1) * line_h.
            let row_top = top_pad + row_idx as f32 * line_h;
            let row_bottom = row_top + line_h;
            let baseline = row_bottom - top_pad;

            let cursor_x = if ext_row == screen.cursor_row && screen.cursor_visible {
                screen.cursor_col
            } else {
                -1
            };

            // Selection rows can be negative (scrollback history); when inactive,
            // Termux passes `(-1, -1, -1, -1)` so `sel.x2 < 0` distinguishes inactive
            // selection from an active selection in history row -1.
            let (sel_x1, sel_x2) = if sel.x2 >= 0 && ext_row >= sel.y1 && ext_row <= sel.y2 {
                let x1 = if ext_row == sel.y1 { sel.x1 } else { 0 };
                let x2 = if ext_row == sel.y2 {
                    sel.x2
                } else {
                    columns as i32
                };
                (x1, x2)
            } else {
                (-1, -1)
            };

            let Some(row) = maybe_row.as_ref() else {
                continue;
            };

            let bidi_layout = if view.bidi_enabled && row.may_contain_bidi {
                self.get_or_compute_bidi(row, columns)
            } else {
                None
            };

            if let Some(layout) = bidi_layout {
                self.emit_bidi_row(
                    row,
                    &layout,
                    palette,
                    clear_argb,
                    cursor_argb,
                    screen.cursor_style,
                    screen.reverse_video,
                    cursor_x,
                    sel_x1,
                    sel_x2,
                    row_top,
                    row_bottom,
                    baseline,
                    metrics,
                    fonts,
                    atlas,
                    shaper,
                );
            } else {
                self.emit_ltr_row(
                    row,
                    columns,
                    palette,
                    clear_argb,
                    cursor_argb,
                    screen.cursor_style,
                    screen.reverse_video,
                    cursor_x,
                    sel_x1,
                    sel_x2,
                    row_top,
                    row_bottom,
                    baseline,
                    metrics,
                    fonts,
                    atlas,
                );
            }
        }

        // Optional translucent scrollbar thumb on right edge when scrolling history.
        if view.scrollbar_alpha > 0.01 && screen.active_transcript_rows > 0 && viewport_height > 0 {
            let total = screen.active_rows.max(1) as f32;
            let extent = screen.rows.max(1) as f32;
            let offset =
                (screen.active_rows as i32 + screen.top_row - screen.rows as i32).max(0) as f32;
            let vh = viewport_height as f32;
            let thumb_h = ((extent / total) * vh).clamp(24.0, vh);
            let max_offset = (total - extent).max(1.0);
            let thumb_y = (offset / max_offset) * (vh - thumb_h);
            let thumb_w = (cell_w * 0.35).clamp(4.0, 10.0);
            let mut thumb_color = argb_to_rgba(default_fg_argb);
            thumb_color[3] = 0.45 * view.scrollbar_alpha.clamp(0.0, 1.0);
            self.bg_quads.push(QuadInstance {
                rect: [
                    viewport_width as f32 - thumb_w - 2.0,
                    thumb_y,
                    thumb_w,
                    thumb_h,
                ],
                color: thumb_color,
            });
        }
    }

    fn get_or_compute_bidi(
        &mut self,
        row: &CapturedRow,
        columns: usize,
    ) -> Option<Arc<BidiLayout>> {
        let key = (row.generation, columns);
        if row.generation != 0 {
            if let Some(cached) = self.bidi_cache.get(&key) {
                return cached.clone();
            }
        }
        let computed = BidiLayout::compute(&row.text, &row.styles, columns).map(Arc::new);
        let is_new = !self.bidi_cache.contains_key(&key);
        if is_new && self.bidi_cache.len() >= MAX_BIDI_CACHE_ENTRIES {
            if let Some(oldest) = self.bidi_order.pop_front() {
                self.bidi_cache.remove(&oldest);
            }
        }
        if is_new {
            self.bidi_order.push_back(key);
        }
        self.bidi_cache.insert(key, computed.clone());
        computed
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_ltr_row(
        &mut self,
        row: &CapturedRow,
        columns: usize,
        palette: &[i32; text_style::NUM_INDEXED_COLORS as usize],
        clear_argb: i32,
        cursor_argb: i32,
        cursor_style: i32,
        reverse_video: bool,
        cursor_x: i32,
        sel_x1: i32,
        sel_x2: i32,
        row_top: f32,
        row_bottom: f32,
        baseline: f32,
        metrics: FontMetrics,
        fonts: &mut FontCatalog,
        atlas: &mut GlyphAtlas,
    ) {
        let cell_w = metrics.cell_width;
        let line_h = metrics.line_spacing as f32;
        let text = &row.text;
        let text_len = text.len();

        let mut col = 0usize;
        let mut char_idx = 0usize;

        // Track current batched background quad to merge adjacent same-color cells.
        let mut pending_bg: Option<(f32, f32, [f32; 4])> = None;

        while col < columns && char_idx < text_len {
            let style = row.styles.get(col).copied().unwrap_or(text_style::NORMAL);
            if text_style::is_terminal_bitmap(style) {
                flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
                if let Some(tile) = row.sixel_tiles.iter().find(|t| t.column == col) {
                    self.sixel_draws.push(SixelDraw {
                        bitmap_num: tile.bitmap_num,
                        dst_rect: [col as f32 * cell_w, row_top, cell_w, line_h],
                        uv_rect: tile.uv_rect,
                    });
                }
                col += 1;
                char_idx += 1;
                continue;
            }

            let base_char = text[char_idx];
            let wc_w = wcwidth::width(base_char).max(1);
            let cluster_start = char_idx;
            char_idx += 1;
            while char_idx < text_len && wcwidth::width(text[char_idx]) == 0 {
                char_idx += 1;
            }

            let col_i32 = col as i32;
            let inside_cursor = cursor_x == col_i32 || (wc_w == 2 && cursor_x == col_i32 + 1);
            let inside_selection =
                sel_x2 >= 0 && col_i32 + wc_w as i32 > sel_x1 && col_i32 <= sel_x2;
            let invert_cursor_text = inside_cursor && cursor_style == TERMINAL_CURSOR_STYLE_BLOCK;
            let cell_reverse = reverse_video || invert_cursor_text || inside_selection;

            let resolved = resolve_cell_colors(style, palette, cell_reverse);
            let left = col as f32 * cell_w;
            let width_px = wc_w as f32 * cell_w;

            // Background quad (batched across contiguous same-color cells).
            if resolved.back_argb != clear_argb {
                let rgba = argb_to_rgba(resolved.back_argb);
                match pending_bg.as_mut() {
                    Some((_, end_x, prev_rgba))
                        if (*end_x - left).abs() < 0.01 && *prev_rgba == rgba =>
                    {
                        *end_x = left + width_px;
                    }
                    _ => {
                        flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
                        pending_bg = Some((left, left + width_px, rgba));
                    }
                }
            } else {
                flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
            }

            // Cursor quad.
            if inside_cursor {
                flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
                emit_cursor_quad(
                    &mut self.bg_quads,
                    left,
                    width_px,
                    row_top,
                    row_bottom,
                    cursor_style,
                    argb_to_rgba(cursor_argb),
                );
            }

            // Underline & strikethrough rules.
            if !resolved.invisible {
                emit_decorations(
                    &mut self.bg_quads,
                    left,
                    width_px,
                    baseline,
                    metrics,
                    resolved.underline,
                    resolved.strikethrough,
                    resolved.fore_rgba,
                );
            }

            // Foreground glyph(s).
            if !resolved.invisible && !(base_char == ' ' && char_idx == cluster_start + 1) {
                for &ch in &text[cluster_start..char_idx] {
                    if ch == ' ' {
                        continue;
                    }
                    if let Some(entry) = atlas.get_or_insert_char(fonts, ch, resolved.style_bits) {
                        emit_glyph_instance(
                            &mut self.glyph_instances,
                            entry,
                            left,
                            baseline,
                            width_px,
                            resolved.fore_rgba,
                            resolved.style_bits,
                        );
                    }
                }
            }

            col += wc_w;
        }

        // Paint any remaining trailing columns (e.g. cursor at EOL or colored
        // BCE blanks on a short/unpadded row) with consistent bg/cursor/selection.
        while col < columns {
            let style = row.styles.get(col).copied().unwrap_or(text_style::NORMAL);
            let col_i32 = col as i32;
            let inside_cursor = cursor_x == col_i32;
            let inside_selection = sel_x2 >= 0 && col_i32 + 1 > sel_x1 && col_i32 <= sel_x2;
            let invert_cursor_text = inside_cursor && cursor_style == TERMINAL_CURSOR_STYLE_BLOCK;
            let cell_reverse = reverse_video || invert_cursor_text || inside_selection;
            let resolved = resolve_cell_colors(style, palette, cell_reverse);
            let left = col as f32 * cell_w;

            if resolved.back_argb != clear_argb {
                let rgba = argb_to_rgba(resolved.back_argb);
                match pending_bg.as_mut() {
                    Some((_, end_x, prev_rgba))
                        if (*end_x - left).abs() < 0.01 && *prev_rgba == rgba =>
                    {
                        *end_x = left + cell_w;
                    }
                    _ => {
                        flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
                        pending_bg = Some((left, left + cell_w, rgba));
                    }
                }
            } else {
                flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
            }

            if inside_cursor {
                flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
                emit_cursor_quad(
                    &mut self.bg_quads,
                    left,
                    cell_w,
                    row_top,
                    row_bottom,
                    cursor_style,
                    argb_to_rgba(cursor_argb),
                );
            }
            if !resolved.invisible {
                emit_decorations(
                    &mut self.bg_quads,
                    left,
                    cell_w,
                    baseline,
                    metrics,
                    resolved.underline,
                    resolved.strikethrough,
                    resolved.fore_rgba,
                );
            }
            col += 1;
        }

        flush_bg(&mut self.bg_quads, &mut pending_bg, row_top, line_h);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_bidi_row(
        &mut self,
        row: &CapturedRow,
        layout: &BidiLayout,
        palette: &[i32; text_style::NUM_INDEXED_COLORS as usize],
        clear_argb: i32,
        cursor_argb: i32,
        cursor_style: i32,
        reverse_video: bool,
        cursor_x: i32,
        sel_x1: i32,
        sel_x2: i32,
        row_top: f32,
        row_bottom: f32,
        baseline: f32,
        metrics: FontMetrics,
        fonts: &mut FontCatalog,
        atlas: &mut GlyphAtlas,
        shaper: &mut RowShaper,
    ) {
        let cell_w = metrics.cell_width;
        let line_h = metrics.line_spacing as f32;

        for (run_idx, run) in layout.runs().iter().enumerate() {
            let is_rtl = run.is_rtl();
            if is_rtl {
                // 1. Emit per-cell backgrounds, cursor, selection, and rules at each cell's visual column.
                let mut cell_colors = Vec::with_capacity(run.cells.len());

                for cell in &run.cells {
                    let style = row
                        .styles
                        .get(cell.column)
                        .copied()
                        .unwrap_or(text_style::NORMAL);
                    if cell.bitmap {
                        if let Some(tile) = row.sixel_tiles.iter().find(|t| t.column == cell.column)
                        {
                            self.sixel_draws.push(SixelDraw {
                                bitmap_num: tile.bitmap_num,
                                dst_rect: [
                                    cell.visual_column as f32 * cell_w,
                                    row_top,
                                    cell_w,
                                    line_h,
                                ],
                                uv_rect: tile.uv_rect,
                            });
                        }
                        cell_colors.push(resolve_cell_colors(style, palette, reverse_video));
                        continue;
                    }

                    let col_i32 = cell.column as i32;
                    let w_i32 = cell.width as i32;
                    let at_cursor = cursor_x >= col_i32 && cursor_x < col_i32 + w_i32;
                    let selected = sel_x2 >= 0 && col_i32 + w_i32 > sel_x1 && col_i32 <= sel_x2;
                    let cell_reverse = reverse_video
                        || selected
                        || (at_cursor && cursor_style == TERMINAL_CURSOR_STYLE_BLOCK);
                    let resolved = resolve_cell_colors(style, palette, cell_reverse);

                    let left = cell.visual_column as f32 * cell_w;
                    let width_px = cell.width as f32 * cell_w;
                    if resolved.back_argb != clear_argb {
                        self.bg_quads.push(QuadInstance {
                            rect: [left, row_top, width_px, line_h],
                            color: argb_to_rgba(resolved.back_argb),
                        });
                    }
                    if at_cursor {
                        emit_cursor_quad(
                            &mut self.bg_quads,
                            left,
                            width_px,
                            row_top,
                            row_bottom,
                            cursor_style,
                            argb_to_rgba(cursor_argb),
                        );
                    }
                    if !resolved.invisible {
                        emit_decorations(
                            &mut self.bg_quads,
                            left,
                            width_px,
                            baseline,
                            metrics,
                            resolved.underline,
                            resolved.strikethrough,
                            resolved.fore_rgba,
                        );
                    }
                    cell_colors.push(resolved);
                }

                // 2. Shape the entire RTL run via HarfBuzz (`rustybuzz`) so Arabic
                //    contextual joining and ligatures remain intact across style spans.
                let run_style_bits = cell_colors.iter().fold(0u8, |acc, c| acc | c.style_bits);
                let shaped = shaper.shape_run(
                    fonts,
                    atlas,
                    row.generation,
                    run_idx,
                    &row.text,
                    run,
                    run_style_bits,
                );

                emit_shaped_run(
                    &mut self.glyph_instances,
                    shaped,
                    run,
                    &cell_colors,
                    cell_w,
                    baseline,
                );
            } else {
                // LTR run inside a mixed Bidi row: place each cell at its visual column.
                for cell in &run.cells {
                    let style = row
                        .styles
                        .get(cell.column)
                        .copied()
                        .unwrap_or(text_style::NORMAL);
                    if cell.bitmap {
                        if let Some(tile) = row.sixel_tiles.iter().find(|t| t.column == cell.column)
                        {
                            self.sixel_draws.push(SixelDraw {
                                bitmap_num: tile.bitmap_num,
                                dst_rect: [
                                    cell.visual_column as f32 * cell_w,
                                    row_top,
                                    cell_w,
                                    line_h,
                                ],
                                uv_rect: tile.uv_rect,
                            });
                        }
                        continue;
                    }

                    let col_i32 = cell.column as i32;
                    let w_i32 = cell.width as i32;
                    let at_cursor = cursor_x >= col_i32 && cursor_x < col_i32 + w_i32;
                    let selected = sel_x2 >= 0 && col_i32 + w_i32 > sel_x1 && col_i32 <= sel_x2;
                    let cell_reverse = reverse_video
                        || selected
                        || (at_cursor && cursor_style == TERMINAL_CURSOR_STYLE_BLOCK);
                    let resolved = resolve_cell_colors(style, palette, cell_reverse);

                    let left = cell.visual_column as f32 * cell_w;
                    let width_px = cell.width as f32 * cell_w;

                    if resolved.back_argb != clear_argb {
                        self.bg_quads.push(QuadInstance {
                            rect: [left, row_top, width_px, line_h],
                            color: argb_to_rgba(resolved.back_argb),
                        });
                    }
                    if at_cursor {
                        emit_cursor_quad(
                            &mut self.bg_quads,
                            left,
                            width_px,
                            row_top,
                            row_bottom,
                            cursor_style,
                            argb_to_rgba(cursor_argb),
                        );
                    }
                    if !resolved.invisible {
                        emit_decorations(
                            &mut self.bg_quads,
                            left,
                            width_px,
                            baseline,
                            metrics,
                            resolved.underline,
                            resolved.strikethrough,
                            resolved.fore_rgba,
                        );
                    }

                    if !resolved.invisible && cell.start < cell.end.min(row.text.len()) {
                        for &ch in &row.text[cell.start..cell.end.min(row.text.len())] {
                            if ch == ' ' {
                                continue;
                            }
                            if let Some(entry) =
                                atlas.get_or_insert_char(fonts, ch, resolved.style_bits)
                            {
                                emit_glyph_instance(
                                    &mut self.glyph_instances,
                                    entry,
                                    left,
                                    baseline,
                                    width_px,
                                    resolved.fore_rgba,
                                    resolved.style_bits,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ResolvedStyle {
    fore_rgba: [f32; 4],
    back_argb: i32,
    style_bits: u8,
    underline: bool,
    strikethrough: bool,
    invisible: bool,
}

#[inline]
fn resolve_cell_colors(
    style: u64,
    palette: &[i32; text_style::NUM_INDEXED_COLORS as usize],
    reverse_video: bool,
) -> ResolvedStyle {
    let mut fore = text_style::decode_fore_color(style);
    let mut back = text_style::decode_back_color(style);
    let effect = text_style::decode_effect(style);

    let bold = (effect
        & (text_style::CHARACTER_ATTRIBUTE_BOLD | text_style::CHARACTER_ATTRIBUTE_BLINK))
        != 0;
    let italic = (effect & text_style::CHARACTER_ATTRIBUTE_ITALIC) != 0;
    let underline = (effect & text_style::CHARACTER_ATTRIBUTE_UNDERLINE) != 0;
    let strikethrough = (effect & text_style::CHARACTER_ATTRIBUTE_STRIKETHROUGH) != 0;
    let dim = (effect & text_style::CHARACTER_ATTRIBUTE_DIM) != 0;
    let invisible = (effect & text_style::CHARACTER_ATTRIBUTE_INVISIBLE) != 0;

    if (fore as u32 & 0xFF00_0000) != 0xFF00_0000 {
        if bold && (0..8).contains(&fore) {
            fore += 8;
        }
        fore = palette
            .get(fore as usize)
            .copied()
            .unwrap_or(palette[text_style::COLOR_INDEX_FOREGROUND as usize]);
    }
    if (back as u32 & 0xFF00_0000) != 0xFF00_0000 {
        back = palette
            .get(back as usize)
            .copied()
            .unwrap_or(palette[text_style::COLOR_INDEX_BACKGROUND as usize]);
    }

    let inverse = (effect & text_style::CHARACTER_ATTRIBUTE_INVERSE) != 0;
    if reverse_video ^ inverse {
        std::mem::swap(&mut fore, &mut back);
    }

    if dim {
        let r = ((fore >> 16) & 0xFF) * 2 / 3;
        let g = ((fore >> 8) & 0xFF) * 2 / 3;
        let b = (fore & 0xFF) * 2 / 3;
        fore = (0xFF00_0000u32 as i32) | (r << 16) | (g << 8) | b;
    }

    let style_bits =
        (if bold { FONT_STYLE_BOLD } else { 0 }) | (if italic { FONT_STYLE_ITALIC } else { 0 });

    ResolvedStyle {
        fore_rgba: argb_to_rgba(fore),
        back_argb: back,
        style_bits,
        underline,
        strikethrough,
        invisible,
    }
}

#[inline]
fn argb_to_rgba(argb: i32) -> [f32; 4] {
    let u = argb as u32;
    let a = ((u >> 24) & 0xFF) as f32 / 255.0;
    let r = ((u >> 16) & 0xFF) as f32 / 255.0;
    let g = ((u >> 8) & 0xFF) as f32 / 255.0;
    let b = (u & 0xFF) as f32 / 255.0;
    [r, g, b, a]
}

#[inline]
fn flush_bg(
    out: &mut Vec<QuadInstance>,
    pending: &mut Option<(f32, f32, [f32; 4])>,
    row_top: f32,
    line_h: f32,
) {
    if let Some((start_x, end_x, color)) = pending.take() {
        out.push(QuadInstance {
            rect: [start_x, row_top, end_x - start_x, line_h],
            color,
        });
    }
}

#[inline]
fn emit_cursor_quad(
    out: &mut Vec<QuadInstance>,
    left: f32,
    width_px: f32,
    row_top: f32,
    row_bottom: f32,
    cursor_style: i32,
    color: [f32; 4],
) {
    let line_h = row_bottom - row_top;
    let (x, y, w, h) = match cursor_style {
        TERMINAL_CURSOR_STYLE_UNDERLINE => {
            let ch = (line_h / 4.0).max(2.0);
            (left, row_bottom - ch, width_px, ch)
        }
        TERMINAL_CURSOR_STYLE_BAR => (left, row_top, (width_px / 4.0).max(2.0), line_h),
        _ => (left, row_top, width_px, line_h),
    };
    out.push(QuadInstance {
        rect: [x, y, w, h],
        color,
    });
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn emit_decorations(
    out: &mut Vec<QuadInstance>,
    left: f32,
    width_px: f32,
    baseline: f32,
    metrics: FontMetrics,
    underline: bool,
    strikethrough: bool,
    color: [f32; 4],
) {
    let thickness = metrics.stroke_thickness.max(1.0);
    if underline {
        out.push(QuadInstance {
            rect: [
                left,
                baseline + metrics.underline_offset,
                width_px,
                thickness,
            ],
            color,
        });
    }
    if strikethrough {
        let strike_y = baseline + (metrics.ascent as f32 * 0.35);
        out.push(QuadInstance {
            rect: [left, strike_y, width_px, thickness],
            color,
        });
    }
}

/// Fits each cell's part of a shaped run into that cell, as
/// `TerminalTextLayout.ShapedRun.drawSpan` does. A glyph is cut where it crosses
/// into another cell, so that its colors match the background.
fn emit_shaped_run(
    out: &mut Vec<GlyphInstance>,
    shaped: &ShapedRun,
    run: &BidiRun,
    cell_colors: &[ResolvedStyle],
    cell_w: f32,
    baseline: f32,
) {
    let last = run.cells.len() - 1;
    for overlaps in shaped.overlaps.chunk_by(|a, b| a.0 == b.0) {
        let index = overlaps[0].0;
        let (cell, color) = (&run.cells[index], &cell_colors[index]);
        let from = shaped.cell_edges[index + 1].min(shaped.cell_edges[index]);
        let advance = (shaped.cell_edges[index + 1] - shaped.cell_edges[index]).abs();
        if cell.bitmap || color.invisible || advance < 0.01 {
            continue;
        }
        let left = cell.visual_column as f32 * cell_w;
        let scale_x = cell.width as f32 * cell_w / advance;
        // Ink may reach out of the run at its two ends.
        let clip_left = if index == last { f32::MIN } else { from };
        let clip_right = if index == 0 { f32::MAX } else { from + advance };

        for &(_, glyph_index) in overlaps {
            let sg = &shaped.glyphs[glyph_index];
            let glyph_left = sg.x_pos + sg.entry.bearing_x;
            let glyph_w = sg.entry.width as f32;
            let part_left = glyph_left.max(clip_left);
            let part_right = (glyph_left + glyph_w).min(clip_right);
            if part_right - part_left < 0.01 {
                continue;
            }

            let mut flags = 0u32;
            if sg.entry.kind == AtlasKind::Color {
                flags |= GLYPH_FLAG_COLOR_EMOJI;
            }
            if sg.fake_italic || wants_italic(color.style_bits) {
                flags |= GLYPH_FLAG_FAKE_ITALIC;
            }
            if sg.fake_bold || wants_bold(color.style_bits) {
                flags |= GLYPH_FLAG_FAKE_BOLD;
            }

            let [u, v, du, dv] = sg.entry.uv;
            out.push(GlyphInstance {
                dst_rect: [
                    left + (part_left - from) * scale_x,
                    baseline - sg.y_offset - sg.entry.bearing_y,
                    (part_right - part_left) * scale_x,
                    sg.entry.height as f32,
                ],
                uv_rect: [
                    u + du * (part_left - glyph_left) / glyph_w,
                    v,
                    du * (part_right - part_left) / glyph_w,
                    dv,
                ],
                color: color.fore_rgba,
                flags,
            });
        }
    }
}

#[inline]
fn emit_glyph_instance(
    out: &mut Vec<GlyphInstance>,
    entry: crate::types::AtlasEntry,
    cell_left: f32,
    baseline: f32,
    cell_width_px: f32,
    color: [f32; 4],
    style_bits: u8,
) {
    if entry.width == 0 || entry.height == 0 {
        return;
    }

    // Scale glyph horizontally only if it overflows its grid slot (matching
    // TerminalRenderer's font-width mismatch scaling).
    let scale_x = if entry.advance > cell_width_px * 1.02 && entry.advance > 0.01 {
        cell_width_px / entry.advance
    } else {
        1.0
    };

    let dst_x = cell_left + entry.bearing_x * scale_x;
    let dst_y = baseline - entry.bearing_y;
    let dst_w = entry.width as f32 * scale_x;
    let dst_h = entry.height as f32;

    let mut flags = 0u32;
    if entry.kind == AtlasKind::Color {
        flags |= GLYPH_FLAG_COLOR_EMOJI;
    }
    if wants_italic(style_bits) {
        flags |= GLYPH_FLAG_FAKE_ITALIC;
    }
    if wants_bold(style_bits) {
        flags |= GLYPH_FLAG_FAKE_BOLD;
    }

    out.push(GlyphInstance {
        dst_rect: [dst_x, dst_y, dst_w, dst_h],
        uv_rect: entry.uv,
        color,
        flags,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaper::ShapedGlyph;
    use crate::types::AtlasEntry;
    use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator};

    #[test]
    fn signature_changes_with_everything_that_is_visible() {
        let mut emu = TerminalEmulator::new(
            Box::new(BufferedOutput::default()),
            10,
            4,
            10,
            20,
            Some(100),
            Box::new(NoopClient),
        );
        let sixel_cache = SixelTextureCache::new();
        let signature = |emu: &TerminalEmulator, top_row| {
            CapturedScreen::capture_from_emulator(emu, top_row, &sixel_cache).signature()
        };
        emu.append(b"1\r\n2\r\n3\r\n4\r\n5");
        let mut last = signature(&emu, 0);
        assert_eq!(last, signature(&emu, 0));
        assert_ne!(last, signature(&emu, -1), "scrolled");

        for change in [
            "a",                        // text
            "\x1b[H",                   // cursor position
            "\x1b[4 q",                 // cursor style
            "\x1b[?5h",                 // reverse video
            "\x1b]4;1;#123456\x07",     // palette
            "\x1b[1;1;1;3;7$r",         // attributes of written cells
            "\x1b[2;1H\x1b[K",          // erased row
            "\x1b[S",                   // scrolled text
            "\x1bPq#0;2;9;9;9~~\x1b\\", // image
            "\x1b[?1049h",              // alternate screen
            "\x1b[?25l",                // hidden cursor
        ] {
            emu.append(change.as_bytes());
            let next = signature(&emu, 0);
            assert_ne!(last, next, "{change:?}");
            last = next;
        }

        // Neither visible nor a change.
        emu.append(b"\x1b[3;3H\x1b[31m\x1b]0;title\x07");
        assert_eq!(last, signature(&emu, 0));
        emu.resize(12, 4, 10, 20);
        assert_ne!(last, signature(&emu, 0));
    }

    #[test]
    fn builds_gpu_batches_for_ascii_arabic_and_cursor() {
        let mut emu = TerminalEmulator::new(
            Box::new(BufferedOutput::default()),
            40,
            10,
            10,
            20,
            Some(100),
            Box::new(NoopClient),
        );
        emu.append(b"\x1b[48;2;20;40;60mHello\x1b[0m\r\n");
        emu.append("سَلَام 123\r\n".as_bytes());

        let sixel_cache = SixelTextureCache::new();
        let captured = CapturedScreen::capture_from_emulator(&emu, 0, &sixel_cache);
        let mut fonts = FontCatalog::new(None, 20.0);
        let mut atlas = GlyphAtlas::new();
        let mut shaper = RowShaper::new();
        let mut builder = FrameBuilder::new();
        let view = ViewState::default();

        builder.build_frame(
            &captured,
            &view,
            800,
            400,
            &mut fonts,
            &mut atlas,
            &mut shaper,
        );

        // Expect merged background quad for "Hello" plus cursor block quad.
        assert!(builder.bg_quads.len() >= 2);
        // If a system monospace font is present on the host, glyphs were emitted.
        if fonts.font_data(0).is_some() {
            assert!(!builder.glyph_instances.is_empty());
        }
    }

    /// A narrow letter next to a wide one, as in proportional Arabic fonts: each
    /// takes the colors of its own cell and stays inside it.
    #[test]
    fn letters_of_any_width_stay_inside_their_cells() {
        let text: Vec<char> = "با".chars().collect();
        let layout = BidiLayout::compute(&text, &[text_style::NORMAL; 2], 2).expect("bidi");
        let run = &layout.runs()[0];
        // The first letter is 15 pixels wide on the right, the second 5 on the left.
        // The first one's ink reaches 1 pixel into the second.
        let glyph = |cell_index: usize, x: f32, width: u32| ShapedGlyph {
            entry: AtlasEntry {
                uv: [0.0, 0.0, 0.5, 0.5],
                width: width as _,
                height: 10,
                bearing_x: 0.0,
                bearing_y: 10.0,
                advance: width as f32,
                kind: AtlasKind::Mono,
            },
            x_pos: x,
            y_offset: 0.0,
            cell_index,
            fake_bold: false,
            fake_italic: false,
        };
        let shaped = ShapedRun::new(
            vec![glyph(1, 0.0, 5), glyph(0, 4.0, 16)],
            20.0,
            vec![20.0, 5.0, 0.0],
        );
        let palette = [0; text_style::NUM_INDEXED_COLORS as usize];
        let mut colors = [resolve_cell_colors(text_style::NORMAL, &palette, false); 2];
        colors[0].fore_rgba = [1.0; 4];
        colors[1].fore_rgba = [0.5; 4];
        let mut out = Vec::new();
        emit_shaped_run(&mut out, &shaped, run, &colors, 10.0, 20.0);

        let parts: Vec<_> = (out.iter())
            .map(|part| (part.color[0], part.dst_rect[0], part.dst_rect[2]))
            .collect();
        // 1 of the 16 pixels is drawn in the second cell, twice as wide as before.
        assert_eq!(
            parts,
            [(1.0, 10.0, 10.0), (0.5, 0.0, 10.0), (0.5, 8.0, 2.0)]
        );
        assert_eq!(out[0].uv_rect, [0.5 / 16.0, 0.0, 0.5 * 15.0 / 16.0, 0.5]);
        assert_eq!(out[2].uv_rect, [0.0, 0.0, 0.5 / 16.0, 0.5]);
    }

    /// Only looking at the cells that a glyph reaches must not lose any part of it.
    #[test]
    fn overlaps_have_all_visible_parts() {
        let mut fonts = FontCatalog::new(None, 20.0);
        let mut atlas = GlyphAtlas::new();
        let mut shaper = RowShaper::new();
        let palette = [0; text_style::NUM_INDEXED_COLORS as usize];
        let texts = [
            "مرحبا بالعالم",
            "سَلَامٌ",
            "لا لإ فلا الله",
            "שלום עִבְרִית",
            "ـــپژوهش😀لا",
        ];
        for (generation, text) in (1..).zip(texts) {
            let text: Vec<char> = text.chars().collect();
            let styles = vec![text_style::NORMAL; text.len()];
            let layout = BidiLayout::compute(&text, &styles, text.len()).expect("bidi");
            for (index, run) in layout.runs().iter().enumerate() {
                if !run.is_rtl() {
                    continue;
                }
                let mut shaped = shaper
                    .shape_run(&mut fonts, &mut atlas, generation, index, &text, run, 0)
                    .clone();
                let colors =
                    vec![resolve_cell_colors(text_style::NORMAL, &palette, false); run.cells.len()];
                let mut actual = Vec::new();
                emit_shaped_run(&mut actual, &shaped, run, &colors, 10.0, 20.0);

                let count = shaped.overlaps.len();
                shaped.overlaps = (0..run.cells.len())
                    .flat_map(|cell| (0..shaped.glyphs.len()).map(move |glyph| (cell, glyph)))
                    .collect();
                let mut expected = Vec::new();
                emit_shaped_run(&mut expected, &shaped, run, &colors, 10.0, 20.0);
                // Empty glyphs have no visible part, which `emit_shaped_run` relies on.
                expected.retain(|part| part.dst_rect[3] > 0.0);
                assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
                assert!(count <= 4 * shaped.glyphs.len() + run.cells.len());
            }
        }
    }
}
