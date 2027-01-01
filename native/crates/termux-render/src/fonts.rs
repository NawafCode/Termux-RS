//! Font discovery, Android `fonts.xml` fallback resolution, metrics, and
//! pure-Rust glyph rasterization via `swash` (including Color Emoji scaling).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use swash::scale::{image::Content, Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;
use swash::{tag_from_bytes, CacheKey, FontRef};
use unicode_properties::{EmojiStatus, UnicodeEmoji};

use crate::colr;
use crate::types::{AtlasKind, FontMetrics, FONT_STYLE_BOLD, FONT_STYLE_ITALIC};

/// Output of rasterizing a single glyph into CPU pixels ready for atlas upload.
#[derive(Debug, Clone)]
pub struct RasterizedGlyph {
    pub kind: AtlasKind,
    pub width: u32,
    pub height: u32,
    pub bearing_x: f32,
    pub bearing_y: f32,
    pub advance: f32,
    pub pixels: Vec<u8>,
}

struct LoadedFont {
    data: Vec<u8>,
    index: u32,
    key: CacheKey,
    is_bold: bool,
    is_italic: bool,
    has_color: bool,
}

impl LoadedFont {
    fn as_ref(&self) -> Option<FontRef<'_>> {
        let mut r = FontRef::from_index(&self.data, self.index as usize)?;
        r.key = self.key;
        Some(r)
    }
}

/// Manages the primary monospace terminal font, lazily loaded system fallback
/// fonts (Arabic, CJK, symbols, Color Emoji), and `swash` rasterization state.
pub struct FontCatalog {
    primary_path: Option<String>,
    text_size_px: f32,
    metrics: FontMetrics,
    fonts: Vec<LoadedFont>,
    /// Candidate `(path, face_index)` fallback entries discovered from Android
    /// `fonts.xml` and system font directories, loaded lazily on first cache miss.
    pending_fallbacks: Vec<(PathBuf, u32)>,
    loaded_faces: HashSet<(PathBuf, u32)>,
    char_cache: HashMap<(char, u8), Option<(usize, u16)>>,
    scale_context: ScaleContext,
}

impl FontCatalog {
    pub fn new(primary_path: Option<&str>, text_size_px: f32) -> Self {
        let mut catalog = Self {
            primary_path: None,
            text_size_px: text_size_px.max(6.0),
            metrics: FontMetrics::default(),
            fonts: Vec::new(),
            pending_fallbacks: Vec::new(),
            loaded_faces: HashSet::new(),
            char_cache: HashMap::new(),
            scale_context: ScaleContext::new(),
        };
        catalog.set_font(primary_path, text_size_px);
        catalog
    }

    /// Replaces the primary font and/or text size and recomputes grid metrics.
    pub fn set_font(&mut self, primary_path: Option<&str>, text_size_px: f32) -> FontMetrics {
        let clamped_size = text_size_px.clamp(6.0, 256.0);
        let path_changed = self.primary_path.as_deref() != primary_path || self.fonts.is_empty();

        self.text_size_px = clamped_size;
        if path_changed {
            self.primary_path = primary_path.map(ToOwned::to_owned);
            self.fonts.clear();
            self.loaded_faces.clear();
            self.char_cache.clear();
            self.pending_fallbacks.clear();

            // 1. Load primary monospace font.
            let mut loaded_primary = false;
            if let Some(path) = primary_path {
                if !path.is_empty() && self.try_load_font_file(Path::new(path), 0, false, false) {
                    loaded_primary = true;
                }
            }
            if !loaded_primary {
                for candidate in PRIMARY_MONOSPACE_CANDIDATES {
                    if self.try_load_font_file(Path::new(candidate), 0, false, false) {
                        break;
                    }
                }
            }

            // 2. Discover fallback candidates (Arabic, CJK, Symbols, Color Emoji).
            self.pending_fallbacks = discover_fallback_paths(&self.loaded_faces);
        }

        self.metrics = self.compute_metrics();
        self.metrics
    }

    #[inline]
    pub fn metrics(&self) -> FontMetrics {
        self.metrics
    }

    #[inline]
    pub fn text_size_px(&self) -> f32 {
        self.text_size_px
    }

    /// Maps `c` to `(font_id, glyph_id)`, probing the primary font first and
    /// lazily loading fallback fonts until one contains a glyph for `c`. Emojis
    /// like ✅ come from a color font, even if a font before it has them too.
    pub fn font_for_char(&mut self, c: char, style_bits: u8) -> Option<(usize, u16)> {
        let key = (c, style_bits & 3);
        if let Some(&cached) = self.char_cache.get(&key) {
            return cached;
        }

        if is_color_by_default(c) {
            if let Some(result) = self.color_font_for_char(c) {
                self.char_cache.insert(key, Some(result));
                return Some(result);
            }
        }

        // Probe already-loaded fonts first.
        for (idx, font) in self.fonts.iter().enumerate() {
            if let Some(fref) = font.as_ref() {
                let gid = fref.charmap().map(c);
                if gid != 0 {
                    let result = Some((idx, gid));
                    self.char_cache.insert(key, result);
                    return result;
                }
            }
        }

        // Lazily load fallback fonts until one covers `c`.
        while let Some((path, face_index)) = self.pending_fallbacks.pop() {
            let new_id = self.fonts.len();
            if self.try_load_font_file(&path, face_index, false, false) {
                if let Some(fref) = self.fonts[new_id].as_ref() {
                    let gid = fref.charmap().map(c);
                    if gid != 0 {
                        let result = Some((new_id, gid));
                        self.char_cache.insert(key, result);
                        return result;
                    }
                }
            }
        }

        self.char_cache.insert(key, None);
        None
    }

    /// Finds a color font for `c`. Fonts are loaded in the same order as for other
    /// characters, because that order decides which font those get.
    fn color_font_for_char(&mut self, c: char) -> Option<(usize, u16)> {
        let mut next = 0;
        loop {
            for (idx, font) in self.fonts.iter().enumerate().skip(next) {
                if font.has_color {
                    let gid = font.as_ref().map_or(0, |fref| fref.charmap().map(c));
                    if gid != 0 {
                        return Some((idx, gid));
                    }
                }
            }
            next = self.fonts.len();
            if !self.pending_fallbacks.iter().any(|(p, _)| is_emoji_font(p)) {
                return None;
            }
            let (path, face_index) = self.pending_fallbacks.pop()?;
            self.try_load_font_file(&path, face_index, false, false);
        }
    }

    /// Chooses the best `font_id` covering the first visible character in
    /// `text` (used by `rustybuzz` shaping of Arabic/RTL and complex runs).
    pub fn font_for_text(&mut self, text: &str, style_bits: u8) -> Option<usize> {
        for c in text.chars() {
            if c.is_whitespace() || c.is_control() || is_bidi_control(c) {
                continue;
            }
            if let Some((font_id, _)) = self.font_for_char(c, style_bits) {
                return Some(font_id);
            }
        }
        if !self.fonts.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    /// Returns raw font bytes and TTC face index for `rustybuzz::Face`.
    pub fn font_data(&self, font_id: usize) -> Option<(&[u8], u32)> {
        let font = self.fonts.get(font_id)?;
        Some((&font.data, font.index))
    }

    pub fn has_real_bold(&self, font_id: usize) -> bool {
        self.fonts.get(font_id).is_some_and(|f| f.is_bold)
    }

    pub fn has_real_italic(&self, font_id: usize) -> bool {
        self.fonts.get(font_id).is_some_and(|f| f.is_italic)
    }

    /// Rasterizes `(font_id, glyph_id)` at `size_px` using `swash`.
    pub fn rasterize_glyph(
        &mut self,
        font_id: usize,
        glyph_id: u16,
        size_px: f32,
        fake_bold: bool,
    ) -> Option<RasterizedGlyph> {
        let font = self.fonts.get(font_id)?;

        // `swash` returns an empty glyph for these.
        let limits = colr::Limits {
            advance: self.metrics.cell_width * 2.0,
            side: self.metrics.line_spacing.max(12) as f32 * 1.15,
        };
        if let Some(image) = colr::render(&font.data, font.index, glyph_id, size_px, limits) {
            return Some(RasterizedGlyph {
                kind: AtlasKind::Color,
                width: image.width,
                height: image.height,
                bearing_x: image.left as f32,
                bearing_y: image.top as f32,
                advance: image.advance,
                pixels: image.pixels,
            });
        }

        let fref = font.as_ref()?;
        let advance = fref
            .glyph_metrics(&[])
            .scale(size_px)
            .advance_width(glyph_id);

        let mut scaler = self
            .scale_context
            .builder(fref)
            .size(size_px)
            .hint(true)
            .build();

        let image = Render::new(&[
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::ColorOutline(0),
            Source::Bitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .render(&mut scaler, glyph_id)?;

        let mut width = image.placement.width;
        let mut height = image.placement.height;
        let mut bearing_x = image.placement.left as f32;
        let mut bearing_y = image.placement.top as f32;

        match image.content {
            Content::Color => {
                let mut pixels = image.data;
                // Android NotoColorEmoji CBDT strikes can be 128x128px regardless
                // of requested size; downscale cleanly to fit the terminal cell.
                let max_dim = (self.metrics.line_spacing.max(12) as f32 * 1.15).ceil() as u32;
                if width > max_dim || height > max_dim {
                    let scale = (max_dim as f32 / width.max(height).max(1) as f32).min(1.0);
                    let new_w = ((width as f32 * scale).round() as u32).max(1);
                    let new_h = ((height as f32 * scale).round() as u32).max(1);
                    pixels = downscale_rgba(&pixels, width, height, new_w, new_h);
                    bearing_x = 0.0;
                    bearing_y = (new_h as f32 * 0.85).round();
                    width = new_w;
                    height = new_h;
                }
                Some(RasterizedGlyph {
                    kind: AtlasKind::Color,
                    width,
                    height,
                    bearing_x,
                    bearing_y,
                    advance,
                    pixels,
                })
            }
            Content::Mask => {
                let mut pixels = image.data;
                if fake_bold && width > 0 && height > 0 {
                    pixels = dilate_alpha_1px(&pixels, width, height);
                    width += 1;
                }
                Some(RasterizedGlyph {
                    kind: AtlasKind::Mono,
                    width,
                    height,
                    bearing_x,
                    bearing_y,
                    advance,
                    pixels,
                })
            }
            Content::SubpixelMask => {
                // Convert RGB subpixel mask to grayscale alpha coverage.
                let mut pixels = Vec::with_capacity((width * height) as usize);
                for rgb in image.data.chunks_exact(3) {
                    let cov = ((rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) / 3) as u8;
                    pixels.push(cov);
                }
                if fake_bold && width > 0 && height > 0 {
                    pixels = dilate_alpha_1px(&pixels, width, height);
                    width += 1;
                }
                Some(RasterizedGlyph {
                    kind: AtlasKind::Mono,
                    width,
                    height,
                    bearing_x,
                    bearing_y,
                    advance,
                    pixels,
                })
            }
        }
    }

    fn try_load_font_file(
        &mut self,
        path: &Path,
        face_index: u32,
        is_bold: bool,
        is_italic: bool,
    ) -> bool {
        let face_key = (path.to_path_buf(), face_index);
        if self.loaded_faces.contains(&face_key) || !path.is_file() {
            return false;
        }
        let Ok(data) = fs::read(path) else {
            return false;
        };
        let Some(fref) = FontRef::from_index(&data, face_index as usize) else {
            return false;
        };
        let has_color = [b"COLR", b"CBDT", b"sbix"]
            .into_iter()
            .any(|tag| fref.table(tag_from_bytes(tag)).is_some());
        self.loaded_faces.insert(face_key);
        self.fonts.push(LoadedFont {
            data,
            index: face_index,
            key: CacheKey::new(),
            is_bold,
            is_italic,
            has_color,
        });
        true
    }

    fn compute_metrics(&self) -> FontMetrics {
        let size = self.text_size_px;
        if let Some(fref) = self.fonts.first().and_then(LoadedFont::as_ref) {
            let m = fref.metrics(&[]).scale(size);
            let gid_x = fref.charmap().map('X');
            let cell_width = if gid_x != 0 {
                let adv = fref.glyph_metrics(&[]).scale(size).advance_width(gid_x);
                if adv > 1.0 {
                    adv
                } else {
                    size * 0.6
                }
            } else {
                size * 0.6
            };
            let raw_spacing = (m.ascent + m.descent + m.leading).max(size * 1.1);
            let line_spacing = raw_spacing.ceil().max(1.0) as i32;
            // Match Android Paint.ascent() sign convention (negative, rounded toward 0 via ceil).
            let ascent = (-m.ascent).ceil() as i32;
            let line_spacing_and_ascent = (line_spacing + ascent).max(1);
            let underline_offset = if m.underline_offset != 0.0 {
                m.underline_offset.abs()
            } else {
                (size * 0.12).max(1.0)
            };
            let stroke_thickness = if m.stroke_size > 0.5 {
                m.stroke_size
            } else {
                (size * 0.07).max(1.0)
            };
            return FontMetrics {
                text_size_px: size,
                cell_width,
                line_spacing,
                ascent,
                line_spacing_and_ascent,
                underline_offset,
                stroke_thickness,
            };
        }

        let cell_width = (size * 0.6).max(4.0);
        let line_spacing = (size * 1.2).ceil().max(8.0) as i32;
        let ascent = -((size * 0.9).floor() as i32);
        FontMetrics {
            text_size_px: size,
            cell_width,
            line_spacing,
            ascent,
            line_spacing_and_ascent: (line_spacing + ascent).max(1),
            underline_offset: (size * 0.12).max(1.0),
            stroke_thickness: (size * 0.07).max(1.0),
        }
    }
}

/// Helper checking whether `style_bits` asks for bold/italic.
#[inline]
pub fn wants_bold(style_bits: u8) -> bool {
    (style_bits & FONT_STYLE_BOLD) != 0
}

#[inline]
pub fn wants_italic(style_bits: u8) -> bool {
    (style_bits & FONT_STYLE_ITALIC) != 0
}

#[inline]
fn is_bidi_control(c: char) -> bool {
    matches!(
        c as u32,
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
    )
}

/// Whether Unicode shows `c` in color when no variation selector follows. The
/// letters that flags are made of are left out, as they are no emojis alone.
fn is_color_by_default(c: char) -> bool {
    !matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
        && matches!(
            c.emoji_status(),
            EmojiStatus::EmojiPresentation
                | EmojiStatus::EmojiPresentationAndModifierBase
                | EmojiStatus::EmojiPresentationAndEmojiComponent
                | EmojiStatus::EmojiPresentationAndModifierAndEmojiComponent
        )
}

fn is_emoji_font(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().contains("Emoji"))
}

/// Synthetic 1-pixel horizontal emboldening for monospace fonts without a
/// dedicated bold face.
fn dilate_alpha_1px(src: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let nw = w + 1;
    let mut dst = vec![0u8; nw * h];
    for y in 0..h {
        let srow = &src[y * w..(y + 1) * w];
        let drow = &mut dst[y * nw..(y + 1) * nw];
        for x in 0..w {
            let a = srow[x];
            drow[x] = drow[x].max(a);
            drow[x + 1] = drow[x + 1].max(a);
        }
    }
    dst
}

/// Bilinear RGBA downscaler for oversized bitmap emoji strikes (e.g. 128x128
/// NotoColorEmoji CBDT).
fn downscale_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let dw_f = dw.max(1) as f32;
    let dh_f = dh.max(1) as f32;
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * sh_f / dh_f - 0.5).clamp(0.0, sh_f - 1.0);
        let y0 = (sy.floor() as u32).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * sw_f / dw_f - 0.5).clamp(0.0, sw_f - 1.0);
            let x0 = (sx.floor() as u32).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;

            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let out = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - fx) + src[i10 + c] as f32 * fx;
                let bot = src[i01 + c] as f32 * (1.0 - fx) + src[i11 + c] as f32 * fx;
                dst[out + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

const PRIMARY_MONOSPACE_CANDIDATES: &[&str] = &[
    // Android system monospace fonts
    "/system/fonts/DroidSansMono.ttf",
    "/system/fonts/RobotoMono-Regular.ttf",
    "/system/fonts/CutiveMono.ttf",
    // Linux host monospace fonts (for desktop unit tests)
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
];

/// Priority fallback fonts (Arabic first, then Symbols, Emoji, CJK).
const PRIORITY_FALLBACK_CANDIDATES: &[&str] = &[
    // Android Arabic & RTL fonts
    "/system/fonts/NotoNaskhArabic-Regular.ttf",
    "/system/fonts/NotoNaskhArabicUI-Regular.ttf",
    "/system/fonts/NotoSansArabic-Regular.ttf",
    "/system/fonts/NotoSansArabicUI-Regular.ttf",
    "/system/fonts/DroidNaskh-Regular.ttf",
    "/system/fonts/NotoSansHebrew-Regular.ttf",
    // Android Symbols & Color Emoji
    "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf",
    "/system/fonts/NotoSansSymbols-Regular-Subsetted2.ttf",
    "/system/fonts/NotoColorEmoji.ttf",
    "/system/fonts/NotoSansCJK-Regular.ttc",
    "/system/fonts/Roboto-Regular.ttf",
    // Linux host Arabic & Unicode fallbacks (for tests)
    "/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
];

/// Builds a priority-ordered stack of fallback `(path, face_index)` entries
/// (popped from the end, so highest-priority Arabic/Emoji fonts sit at the tail).
fn discover_fallback_paths(already_loaded: &HashSet<(PathBuf, u32)>) -> Vec<(PathBuf, u32)> {
    let mut ordered: Vec<(PathBuf, u32)> = Vec::new();
    let mut seen: HashSet<(PathBuf, u32)> = already_loaded.clone();

    // High-priority hardcoded candidates first.
    for path_str in PRIORITY_FALLBACK_CANDIDATES {
        let p = PathBuf::from(path_str);
        if p.is_file() && seen.insert((p.clone(), 0)) {
            ordered.push((p, 0));
        }
    }

    // Parse Android `/system/etc/fonts.xml` and `/product/etc/fonts_customization.xml`
    // for any remaining system fallback fonts (including Android 12+ variable fonts
    // with `<axis .../>` child elements and `.ttc` `index="N"` attributes).
    for (xml_path, font_dir) in [
        ("/system/etc/fonts.xml", "/system/fonts"),
        ("/product/etc/fonts_customization.xml", "/product/fonts"),
    ] {
        if let Ok(xml) = fs::read_to_string(xml_path) {
            for (filename, face_index) in extract_font_entries_from_xml(&xml) {
                let p = Path::new(font_dir).join(filename);
                if p.is_file() && seen.insert((p.clone(), face_index)) {
                    ordered.push((p, face_index));
                }
            }
        }
    }

    // Reverse so `.pop()` yields highest-priority candidates first.
    ordered.reverse();
    ordered
}

/// Zero-dependency scanner extracting regular-weight `(filename, face_index)`
/// entries from Android's `fonts.xml`, handling both classic `<font>Name.ttf</font>`
/// and Android 12+ variable font elements `<font weight="400">Name.ttf<axis .../></font>`.
fn extract_font_entries_from_xml(xml: &str) -> Vec<(&str, u32)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(open_idx) = rest.find("<font") {
        rest = &rest[open_idx + 5..];
        // Ensure we matched `<font` and not `<font-family` or similar.
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            continue;
        }
        let Some(gt_idx) = rest.find('>') else {
            break;
        };
        let attrs = &rest[..gt_idx];
        rest = &rest[gt_idx + 1..];
        if attrs.trim_end().ends_with('/') {
            // Self-closing `<font .../>`: skip without searching for `</font>`.
            continue;
        }
        let Some(close_idx) = rest.find("</font>") else {
            break;
        };
        let raw_body = &rest[..close_idx];
        rest = &rest[close_idx + 7..];

        // Take only text before any nested child elements like `<axis tag="wght" .../>`.
        let filename = raw_body.split('<').next().unwrap_or("").trim();

        // Prefer regular weight (400 or unspecified) and normal style.
        let is_italic = attrs.contains("style=\"italic\"");
        let is_non_regular = attrs.contains("weight=\"") && !attrs.contains("weight=\"400\"");
        if is_italic || is_non_regular {
            continue;
        }
        if filename.ends_with(".ttf") || filename.ends_with(".otf") || filename.ends_with(".ttc") {
            let face_index = parse_xml_u32_attr(attrs, "index").unwrap_or(0);
            out.push((filename, face_index));
        }
    }
    out
}

fn parse_xml_u32_attr(attrs: &str, name: &str) -> Option<u32> {
    let needle = format!("{name}=\"");
    let start = attrs.find(&needle)? + needle.len();
    let end = attrs[start..].find('"')?;
    attrs[start..start + end].parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_parser_extracts_regular_android12_variable_and_ttc_fonts() {
        let sample = r#"
        <familyset>
            <family lang="ar">
                <font weight="400" style="normal">NotoNaskhArabic-VF.ttf<axis tag="wght" stylevalue="400"/></font>
                <font weight="700" style="normal">NotoNaskhArabic-Bold.ttf</font>
                <font weight="400" style="italic">NotoNaskhArabic-Italic.ttf</font>
                <font weight="400" style="normal"/>
            </family>
            <family lang="zh-Hans">
                <font weight="400" style="normal" index="2">NotoSansCJK-Regular.ttc</font>
            </family>
            <family>
                <font>NotoColorEmoji.ttf</font>
            </family>
        </familyset>
        "#;
        assert_eq!(
            extract_font_entries_from_xml(sample),
            vec![
                ("NotoNaskhArabic-VF.ttf", 0),
                ("NotoSansCJK-Regular.ttc", 2),
                ("NotoColorEmoji.ttf", 0),
            ]
        );
    }

    #[test]
    fn catalog_draws_color_outlines_of_version_1() {
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/TestColorEmoji.ttf");
        let mut catalog = FontCatalog::new(Some(font), 24.0);
        let (font_id, glyph_id) = catalog.font_for_char('A', 0).unwrap();
        let glyph = catalog
            .rasterize_glyph(font_id, glyph_id, 24.0, false)
            .unwrap();
        assert_eq!(glyph.kind, AtlasKind::Color);
        assert_eq!((glyph.width, glyph.height), (24, 24));
        assert_eq!(glyph.pixels.len(), 24 * 24 * 4);
        assert_eq!(glyph.pixels[..4], [255, 0, 0, 255]);
    }

    #[test]
    fn emojis_come_from_the_color_font_and_symbols_do_not() {
        let testdata = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata");
        let plain = testdata.join("TestSymbols.ttf");
        let mut catalog = FontCatalog::new(plain.to_str(), 24.0);
        // The last one is the first to be loaded.
        let other = PathBuf::from("/no/such/font.ttf");
        catalog.pending_fallbacks = vec![
            (other.clone(), 0),
            (testdata.join("TestColorEmoji.ttf"), 0),
            (other.clone(), 0),
        ];

        // Both fonts have all of these.
        assert_eq!(catalog.font_for_char('❤', 0).unwrap().0, 0);
        assert_eq!(catalog.font_for_char('✅', 0).unwrap().0, 1);
        assert_eq!(catalog.font_for_char('❌', 0).unwrap().0, 1);
        assert_eq!(catalog.font_for_char('✔', 0).unwrap().0, 0);
        // No font after the last emoji font was needed.
        assert_eq!(catalog.pending_fallbacks, [(other, 0)]);
        // Only the plain font has this one.
        assert_eq!(catalog.font_for_char('⭐', 0).unwrap().0, 0);
    }

    #[test]
    fn unicode_decides_what_is_in_color() {
        for c in "✅❌⭐⚡✨🚀👍🏽".chars() {
            assert!(is_color_by_default(c), "{c}");
        }
        for c in "❤✔☀©1#aب漢🇸".chars() {
            assert!(!is_color_by_default(c), "{c}");
        }
    }

    #[test]
    fn catalog_computes_sane_metrics() {
        let catalog = FontCatalog::new(None, 24.0);
        let m = catalog.metrics();
        assert!(m.cell_width > 4.0);
        assert!(m.line_spacing >= 10);
        assert!(m.ascent < 0);
        assert!(m.line_spacing_and_ascent > 0);
    }
}
