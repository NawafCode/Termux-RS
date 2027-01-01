//! Draws color glyphs of the COLR version 1 format, which `swash` cannot draw.
//! `NotoColorEmoji.ttf` has only this format on recent versions of Android.

use std::rc::Rc;

use skrifa::color::{
    Brush, ColorGlyphFormat, ColorPainter, ColorStop, CompositeMode, Extend, Transform as Matrix,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlineGlyphCollection, OutlinePen};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, SweepGradient, Transform,
};

/// The palette index that means the color of the text. The atlas keeps one
/// picture of a glyph for all colors of text, so this is always white.
const FOREGROUND_INDEX: u16 = 0xFFFF;

/// The limits for the size of a picture, in pixels.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub advance: f32,
    pub side: f32,
}

/// A drawn glyph. The pixels are RGBA and not multiplied by alpha.
#[derive(Debug, Clone)]
pub struct ColorImage {
    pub width: u32,
    pub height: u32,
    /// From the origin of the glyph to the left edge.
    pub left: i32,
    /// From the baseline up to the top edge.
    pub top: i32,
    pub advance: f32,
    pub pixels: Vec<u8>,
}

/// Draws `glyph_id`, smaller than `size_px` when `limits` need it. Returns
/// `None` if the font has no COLR version 1 data for the glyph.
pub fn render(
    data: &[u8],
    face_index: u32,
    glyph_id: u16,
    size_px: f32,
    limits: Limits,
) -> Option<ColorImage> {
    let font = FontRef::from_index(data, face_index).ok()?;
    let glyph_id = GlyphId::from(glyph_id);
    let glyph = font
        .color_glyphs()
        .get_with_format(glyph_id, ColorGlyphFormat::ColrV1)?;

    let location = LocationRef::default();
    let metrics = font.metrics(Size::unscaled(), location);
    let advance = font
        .glyph_metrics(Size::unscaled(), location)
        .advance_width(glyph_id)
        .unwrap_or(0.0);
    let bounds = glyph
        .bounding_box(location, Size::unscaled())
        .unwrap_or(BoundingBox {
            x_min: 0.0,
            y_min: metrics.descent,
            x_max: advance,
            y_max: metrics.ascent,
        });
    let box_width = bounds.x_max - bounds.x_min;
    let box_height = bounds.y_max - bounds.y_min;
    if !(box_width > 0.0 && box_height > 0.0) {
        return None;
    }

    let mut scale = size_px / f32::from(metrics.units_per_em.max(1));
    scale = scale.min(limits.side / box_width.max(box_height));
    if advance > 0.0 {
        scale = scale.min(limits.advance / advance);
    }

    let left = (bounds.x_min * scale).floor();
    let top = (bounds.y_max * scale).ceil();
    let width = ((bounds.x_max * scale).ceil() - left).max(1.0) as u32;
    let height = (top - (bounds.y_min * scale).floor()).max(1.0) as u32;

    let palettes = font.color_palettes();
    let palette = palettes.get(0);
    let mut painter = Painter {
        outlines: font.outline_glyphs(),
        palette: palette.as_ref().map_or(&[], |p| p.colors()),
        // Font units have y up, and pixels have y down.
        transforms: vec![Transform::from_row(scale, 0.0, 0.0, -scale, -left, top)],
        clips: vec![None],
        layers: vec![(Pixmap::new(width, height)?, BlendMode::SourceOver)],
    };
    if let Err(error) = glyph.paint(location, &mut painter) {
        log::warn!("Cannot draw color glyph {glyph_id}: {error}");
        return None;
    }

    let (pixmap, _) = painter.layers.swap_remove(0);
    Some(ColorImage {
        width,
        height,
        left: left as i32,
        top: top as i32,
        advance: advance * scale,
        pixels: pixmap.take_demultiplied(),
    })
}

/// Each stack has one entry at the start that is never taken away.
struct Painter<'a> {
    outlines: OutlineGlyphCollection<'a>,
    palette: &'a [skrifa::color::Color],
    transforms: Vec<Transform>,
    clips: Vec<Option<Rc<Mask>>>,
    layers: Vec<(Pixmap, BlendMode)>,
}

impl Painter<'_> {
    fn transform(&self) -> Transform {
        *self.transforms.last().expect("never empty")
    }

    fn clip(&self) -> Option<Rc<Mask>> {
        self.clips.last().expect("never empty").clone()
    }

    fn canvas(&mut self) -> &mut Pixmap {
        &mut self.layers.last_mut().expect("never empty").0
    }

    fn outline(&self, glyph_id: GlyphId) -> Option<Path> {
        let mut pen = PathPen(PathBuilder::new());
        self.outlines
            .get(glyph_id)?
            .draw(
                DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                &mut pen,
            )
            .ok()?;
        pen.0.finish()
    }

    /// Makes the clip smaller. Nothing is visible with no `path`.
    fn push_clip(&mut self, path: Option<&Path>) {
        let transform = self.transform();
        let (width, height) = (self.canvas().width(), self.canvas().height());
        let mask = match (self.clip(), path) {
            (Some(outer), Some(path)) => {
                let mut mask = (*outer).clone();
                mask.intersect_path(path, FillRule::Winding, true, transform);
                Some(mask)
            }
            (_, path) => Mask::new(width, height).map(|mut mask| {
                if let Some(path) = path {
                    mask.fill_path(path, FillRule::Winding, true, transform);
                }
                mask
            }),
        };
        self.clips.push(mask.map(Rc::new));
    }

    fn color(&self, palette_index: u16, alpha: f32) -> Color {
        let (r, g, b, a) = match self.palette.get(usize::from(palette_index)) {
            Some(c) => (c.red, c.green, c.blue, c.alpha),
            None if palette_index == FOREGROUND_INDEX => (255, 255, 255, 255),
            None => (0, 0, 0, 0),
        };
        let mut color = Color::from_rgba8(r, g, b, a);
        color.apply_opacity(alpha.clamp(0.0, 1.0));
        color
    }

    /// Returns `None` if the brush draws nothing.
    fn shader(&self, brush: &Brush<'_>, transform: Transform) -> Option<Shader<'static>> {
        match *brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(Shader::SolidColor(self.color(palette_index, alpha))),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => LinearGradient::new(
                Point::from_xy(p0.x, p0.y),
                Point::from_xy(p1.x, p1.y),
                gradient_stops(self.color_line(color_stops)),
                spread_mode(extend),
                transform,
            ),
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let start = (Point::from_xy(c0.x, c0.y), r0);
                let end = (Point::from_xy(c1.x, c1.y), r1);
                let stops = self.color_line(color_stops);
                let (start, end, stops) = cut_negative_radius(start, end, stops)?;
                RadialGradient::new(
                    start.0,
                    start.1,
                    end.0,
                    end.1,
                    gradient_stops(stops),
                    spread_mode(extend),
                    transform,
                )
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => SweepGradient::new(
                Point::from_xy(c0.x, c0.y),
                start_angle,
                end_angle,
                gradient_stops(self.color_line(color_stops)),
                spread_mode(extend),
                // The angles are clockwise, but y is up in font units.
                transform.pre_concat(Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 2.0 * c0.y)),
            ),
        }
    }

    fn color_line(&self, stops: &[ColorStop]) -> ColorLine {
        stops
            .iter()
            .map(|s| (s.offset, self.color(s.palette_index, s.alpha)))
            .collect()
    }
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, transform: Matrix) {
        let current = self.transform();
        self.transforms
            .push(current.pre_concat(to_transform(transform)));
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let path = self.outline(glyph_id);
        self.push_clip(path.as_ref());
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        // The picture has the size of the outer box, which needs no mask.
        if self.clips.len() == 1 {
            self.clips.push(None);
            return;
        }
        let path = Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max).map(PathBuilder::from_rect);
        self.push_clip(path.as_ref());
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(shader) = self.shader(&brush, self.transform()) else {
            return;
        };
        let clip = self.clip();
        let canvas = self.canvas();
        let (width, height) = (canvas.width() as f32, canvas.height() as f32);
        if let Some(all) = Rect::from_xywh(0.0, 0.0, width, height) {
            canvas.fill_rect(all, &paint(shader), Transform::identity(), clip.as_deref());
        }
    }

    /// Does what the three calls of the default do, without a mask for the glyph.
    fn fill_glyph(&mut self, glyph_id: GlyphId, brush_transform: Option<Matrix>, brush: Brush<'_>) {
        let brush_transform = brush_transform.map_or_else(Transform::identity, to_transform);
        let (Some(path), Some(shader)) =
            (self.outline(glyph_id), self.shader(&brush, brush_transform))
        else {
            return;
        };
        let transform = self.transform();
        let clip = self.clip();
        self.canvas().fill_path(
            &path,
            &paint(shader),
            FillRule::Winding,
            transform,
            clip.as_deref(),
        );
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let (width, height) = (self.canvas().width(), self.canvas().height());
        let layer = Pixmap::new(width, height).expect("same size as the first layer");
        self.layers.push((layer, blend_mode(mode)));
    }

    fn pop_layer(&mut self) {
        let Some((layer, blend_mode)) = self.layers.pop() else {
            return;
        };
        let paint = PixmapPaint {
            blend_mode,
            ..PixmapPaint::default()
        };
        // What is in the layer is already clipped.
        self.canvas()
            .draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
    }
}

struct PathPen(PathBuilder);

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn paint(shader: Shader<'static>) -> Paint<'static> {
    Paint {
        shader,
        ..Paint::default()
    }
}

fn to_transform(m: Matrix) -> Transform {
    Transform::from_row(m.xx, m.yx, m.xy, m.yy, m.dx, m.dy)
}

fn spread_mode(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

type Circle = (Point, f32);
type ColorLine = Vec<(f32, Color)>;

fn gradient_stops(line: ColorLine) -> Vec<GradientStop> {
    line.into_iter()
        .map(|(offset, color)| GradientStop::new(offset, color))
        .collect()
}

/// `skrifa` can move the ends of a gradient so far out that a radius is
/// negative. This moves that end to where the radius is 0.
fn cut_negative_radius(
    start: Circle,
    end: Circle,
    stops: ColorLine,
) -> Option<(Circle, Circle, ColorLine)> {
    if start.1 >= 0.0 && end.1 >= 0.0 {
        return Some((start, end, stops));
    }
    if start.1 <= 0.0 && end.1 <= 0.0 {
        return None;
    }
    let zero = start.1 / (start.1 - end.1);
    let center = Point::from_xy(
        start.0.x + (end.0.x - start.0.x) * zero,
        start.0.y + (end.0.y - start.0.y) * zero,
    );
    let color = color_at(&stops, zero)?;
    if start.1 < 0.0 {
        let mut cut = vec![(0.0, color)];
        cut.extend(
            stops
                .into_iter()
                .filter(|s| s.0 > zero)
                .map(|(offset, c)| ((offset - zero) / (1.0 - zero), c)),
        );
        Some(((center, 0.0), end, cut))
    } else {
        let mut cut: ColorLine = stops
            .into_iter()
            .filter(|s| s.0 < zero)
            .map(|(offset, c)| (offset / zero, c))
            .collect();
        cut.push((1.0, color));
        Some((start, (center, 0.0), cut))
    }
}

fn color_at(stops: &[(f32, Color)], offset: f32) -> Option<Color> {
    let after = stops.iter().position(|s| s.0 >= offset);
    let (from, to) = match after {
        None => return stops.last().map(|s| s.1),
        Some(0) => return stops.first().map(|s| s.1),
        Some(i) => (stops[i - 1], stops[i]),
    };
    let t = (offset - from.0) / (to.0 - from.0);
    let mix = |a: f32, b: f32| (a + (b - a) * t).clamp(0.0, 1.0);
    Color::from_rgba(
        mix(from.1.red(), to.1.red()),
        mix(from.1.green(), to.1.green()),
        mix(from.1.blue(), to.1.blue()),
        mix(from.1.alpha(), to.1.alpha()),
    )
}

fn blend_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made by `testdata/make_test_fonts.py`, which says what each letter shows.
    const FONT: &[u8] = include_bytes!("../testdata/TestColorEmoji.ttf");
    const NO_LIMITS: Limits = Limits {
        advance: 1000.0,
        side: 1000.0,
    };
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NOTHING: [u8; 4] = [0; 4];

    fn draw(c: char, limits: Limits) -> Option<ColorImage> {
        let glyph_id = FontRef::new(FONT).unwrap().charmap().map(c).unwrap();
        render(FONT, 0, glyph_id.to_u32() as u16, 20.0, limits)
    }

    /// Returns the color at a part of the width, and of the height from the top.
    fn at(image: &ColorImage, x: f32, y: f32) -> [u8; 4] {
        let x = (x * image.width as f32) as usize;
        let y = (y * image.height as f32) as usize;
        let i = (y * image.width as usize + x) * 4;
        image.pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn layers_lie_over_each_other() {
        let image = draw('A', NO_LIMITS).unwrap();
        assert_eq!((image.width, image.height), (20, 20));
        assert_eq!((image.left, image.top), (0, 20));
        assert_eq!(image.advance, 20.0);
        assert_eq!(at(&image, 0.5, 0.2), RED);
        assert_eq!(at(&image, 0.5, 0.8), GREEN);
    }

    #[test]
    fn gradients_go_in_the_right_direction() {
        let linear = draw('B', NO_LIMITS).unwrap();
        assert!(at(&linear, 0.0, 0.5)[0] > 240 && at(&linear, 0.0, 0.5)[2] < 15);
        assert!(at(&linear, 0.99, 0.5)[2] > 240 && at(&linear, 0.99, 0.5)[0] < 15);

        let radial = draw('C', NO_LIMITS).unwrap();
        assert!(at(&radial, 0.5, 0.5)[0] > 220);
        assert!(at(&radial, 0.5, 0.25)[0].abs_diff(128) < 20);
        assert_eq!(at(&radial, 0.0, 0.0), BLUE);

        let sweep = draw('D', NO_LIMITS).unwrap();
        for x in [0.2, 0.8] {
            assert_eq!(at(&sweep, x, 0.2), RED);
            assert_eq!(at(&sweep, x, 0.8), BLUE);
        }
    }

    #[test]
    fn transforms_move_up_and_colors_stay_straight() {
        let image = draw('E', NO_LIMITS).unwrap();
        let [r, g, b, a] = at(&image, 0.5, 0.2);
        assert_eq!((r, g, b), (255, 0, 0));
        assert!(a.abs_diff(128) <= 1);
        assert_eq!(at(&image, 0.5, 0.8), NOTHING);
    }

    #[test]
    fn composites_and_clips_cut_the_picture() {
        let composite = draw('F', NO_LIMITS).unwrap();
        assert_eq!(at(&composite, 0.2, 0.5), BLUE);
        assert_eq!(at(&composite, 0.8, 0.5), NOTHING);

        // This one has no clip box, so its picture has the height of the line.
        let clip = draw('G', NO_LIMITS).unwrap();
        assert_eq!((clip.width, clip.height, clip.top), (20, 24, 20));
        assert_eq!(at(&clip, 0.2, 0.2), RED);
        assert_eq!(at(&clip, 0.2, 0.7), GREEN);
        assert_eq!(at(&clip, 0.8, 0.5), NOTHING);
    }

    #[test]
    fn limits_make_the_picture_smaller() {
        let limits = Limits {
            advance: 10.0,
            side: 1000.0,
        };
        let image = draw('A', limits).unwrap();
        assert_eq!((image.width, image.height, image.advance), (10, 10, 10.0));
        let limits = Limits {
            advance: 1000.0,
            side: 5.0,
        };
        assert_eq!(draw('A', limits).unwrap().height, 5);
    }

    #[test]
    fn glyph_without_color_is_left_to_swash() {
        assert!(draw('H', NO_LIMITS).is_none());
        assert!(render(b"no font", 0, 1, 20.0, NO_LIMITS).is_none());
    }
}
