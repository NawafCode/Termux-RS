//! Shared geometry, font metrics, glyph atlas, Bidi and GPU instance types
//! exchanged between the text/Bidi/atlas pipeline and the OpenGL ES 3.0 backend.

/// Font style bitmask (bit 0 = bold, bit 1 = italic).
pub const FONT_STYLE_REGULAR: u8 = 0;
pub const FONT_STYLE_BOLD: u8 = 1;
pub const FONT_STYLE_ITALIC: u8 = 2;
pub const FONT_STYLE_BOLD_ITALIC: u8 = 3;

/// Flag bits packed into [`GlyphInstance::flags`].
pub const GLYPH_FLAG_COLOR_EMOJI: u32 = 1 << 0;
pub const GLYPH_FLAG_FAKE_ITALIC: u32 = 1 << 1;
pub const GLYPH_FLAG_FAKE_BOLD: u32 = 1 << 2;

/// Resolved monospace grid metrics in pixels for the current font size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontMetrics {
    pub text_size_px: f32,
    /// Advance width of a single monospace column ('X'), in pixels.
    pub cell_width: f32,
    /// Total line height (`ceil(font_spacing)`), in pixels.
    pub line_spacing: i32,
    /// Negative ascent (`ceil(ascent)` <= 0, matching Android `Paint.ascent()`).
    pub ascent: i32,
    /// `line_spacing + ascent` (top-to-baseline offset inside a row cell).
    pub line_spacing_and_ascent: i32,
    /// Underline vertical offset below baseline in pixels.
    pub underline_offset: f32,
    /// Underline / strikethrough stroke thickness in pixels.
    pub stroke_thickness: f32,
}

impl Default for FontMetrics {
    fn default() -> Self {
        Self {
            text_size_px: 24.0,
            cell_width: 14.0,
            line_spacing: 28,
            ascent: -22,
            line_spacing_and_ascent: 6,
            underline_offset: 3.0,
            stroke_thickness: 1.5,
        }
    }
}

/// Texture atlas target for a rasterized glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AtlasKind {
    /// Single-channel alpha mask (`GL_R8`) tinted with foreground RGBA.
    Mono,
    /// Premultiplied RGBA color glyph (`GL_RGBA8`, e.g. Color Emoji).
    Color,
}

/// One packed glyph entry inside a GPU texture atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasEntry {
    pub kind: AtlasKind,
    /// Pixel offset from pen origin to left edge of glyph bitmap.
    pub bearing_x: f32,
    /// Pixel offset from baseline upward to top edge of glyph bitmap.
    pub bearing_y: f32,
    /// Glyph bitmap width in pixels.
    pub width: u32,
    /// Glyph bitmap height in pixels.
    pub height: u32,
    /// Advance width reported by the font in pixels.
    pub advance: f32,
    /// Normalized texture UV rectangle `[u0, v0, du, dv]`.
    pub uv: [f32; 4],
}

/// Pending texture sub-image upload emitted by `GlyphAtlas` for the GL thread.
#[derive(Debug, Clone)]
pub struct AtlasUpload {
    pub kind: AtlasKind,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Tightly packed pixels: 1 byte/px for `Mono`, 4 bytes/px (RGBA) for `Color`.
    pub pixels: Vec<u8>,
}

/// One positioned glyph ready to emit into the GPU instanced glyph batch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionedGlyph {
    pub entry: AtlasEntry,
    /// Horizontal offset from run origin in pixels (before scaling).
    pub x_offset: f32,
    /// Vertical offset from baseline in pixels (positive = upward).
    pub y_offset: f32,
    /// Font style bits (`FONT_STYLE_*`).
    pub style_bits: u8,
}

/// One cell in a logical/visual Bidi row layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BidiCell {
    /// Logical starting column in the terminal row.
    pub column: usize,
    /// Display column width (1 or 2).
    pub width: usize,
    /// Start index in `TerminalRow::text()` (`&[char]`).
    pub start: usize,
    /// Exclusive end index in `TerminalRow::text()`.
    pub end: usize,
    /// Whether this cell is a Sixel/iTerm2 bitmap tile.
    pub bitmap: bool,
    /// Resolved UAX #9 embedding level (odd = RTL).
    pub level: u8,
    /// Visual column on screen after reordering.
    pub visual_column: usize,
}

impl BidiCell {
    #[inline]
    pub fn is_rtl(&self) -> bool {
        (self.level & 1) != 0
    }
}

/// Contiguous directional run of [`BidiCell`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BidiRun {
    pub cells: Vec<BidiCell>,
}

impl BidiRun {
    #[inline]
    pub fn is_rtl(&self) -> bool {
        self.cells.first().is_some_and(BidiCell::is_rtl)
    }
}

/// Selection highlight range in logical terminal coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionState {
    pub y1: i32,
    pub y2: i32,
    pub x1: i32,
    pub x2: i32,
}

impl SelectionState {
    pub const NONE: Self = Self {
        y1: -1,
        y2: -1,
        x1: -1,
        x2: -1,
    };
}

/// View-level state pushed from Android `TerminalView` to the native renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewState {
    pub top_row: i32,
    pub selection: SelectionState,
    pub bidi_enabled: bool,
    pub scrollbar_alpha: f32,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            top_row: 0,
            selection: SelectionState::NONE,
            bidi_enabled: true,
            scrollbar_alpha: 0.0,
        }
    }
}

/// Per-instance background / cursor / decoration quad sent to Pass 1 shader.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct QuadInstance {
    pub rect: [f32; 4],  // x, y, w, h in pixels
    pub color: [f32; 4], // normalized RGBA
}

/// Per-instance glyph quad sent to Pass 3 shader.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GlyphInstance {
    pub dst_rect: [f32; 4], // x, y, w, h in pixels
    pub uv_rect: [f32; 4],  // u0, v0, du, dv
    pub color: [f32; 4],    // normalized RGBA foreground
    pub flags: u32,         // GLYPH_FLAG_*
}
