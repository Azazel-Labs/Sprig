//! Distance fields of glyphs, for text drawn big or scaled: one field of a glyph draws it sharp at any size.

use glyphux_gpu::glyphux::{
    Bitmap, ColoringStrategy, Contour, DEFAULT_ANGLE_THRESHOLD, Edge, FillRule, GeneratorConfig, Projection, Range,
    Shape, Transform, Vec2, edge_coloring, float_to_byte, generate_msdf,
};

use crate::{FontId, GlyphSource, OutlineSegment};

/// How many texels of a field an em is.
pub const FIELD_EM: f32 = 64.0;

/// How far, in texels, the distances a field holds reach: half each way from the outline, past which a texel holds
/// the nearest end of the range.
pub const FIELD_RANGE: f32 = 8.0;

/// A glyph's multi-channel signed distance field: the median of a texel's red, green and blue is how far it is
/// from the outline, 0.5 on it and more inside, over [`FIELD_RANGE`] texels (so 0 and 1 are half of that out and
/// in). Its texels are [`FIELD_EM`] to an em, and it reaches past the outline by half the range and a texel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphField {
    /// Its top-left corner, in texels from the glyph's origin on its baseline (x right, y down).
    pub x: i32,
    pub y: i32,
    /// Its size in texels: 0 by 0 for a glyph without an outline.
    pub w: u32,
    pub h: u32,
    /// Its texels as RGBA8, rows top to bottom; alpha is 255.
    pub rgba: Vec<u8>,
}

impl GlyphField {
    /// Its red, green and blue (0 to 1) at texel coordinates (`u`, `v`), where texel (i, j)'s center is at (i, j):
    /// bilinear, clamped to its edge texels, as paint.wgsl samples it.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 3] {
        let (i, j) = (u.floor(), v.floor());
        let (fu, fv) = (u - i, v - j);
        let (i, j) = (i as i64, j as i64);
        let (w, h) = (i64::from(self.w), i64::from(self.h));
        let at = |x: i64, y: i64| {
            let o = (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize * 4;
            let t = &self.rgba[o..o + 3];
            [t[0], t[1], t[2]].map(|c| f32::from(c) / 255.0)
        };
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|c| a[c] * (1.0 - t) + b[c] * t);
        let top = mix(at(i, j), at(i + 1, j), fu);
        let bottom = mix(at(i, j + 1), at(i + 1, j + 1), fu);
        mix(top, bottom, fv)
    }
}

/// The distance field of `font`'s glyph `glyph`, sheared by `skew` as [`glyph masks`](crate) are (x moves by
/// `skew` times the height above the baseline).
pub fn glyph_field(engine: &mut dyn GlyphSource, font: FontId, glyph: u32, skew: f32) -> GlyphField {
    let outline = engine.outline(font, glyph);
    let skew = f64::from(skew);
    let p = |q: [f32; 2]| {
        let (x, y) = (f64::from(q[0]), f64::from(q[1]));
        Vec2::new(x + skew * y, y)
    };
    let mut shape = Shape::new();
    for contour in outline.iter() {
        let mut c = Contour::new();
        for seg in contour {
            c.add_edge(match *seg {
                OutlineSegment::Line([a, b]) => Edge::line(p(a), p(b)),
                OutlineSegment::Quad([a, b, d]) => Edge::quadratic(p(a), p(b), p(d)),
                OutlineSegment::Cubic([a, b, d, e]) => Edge::cubic(p(a), p(b), p(d), p(e)),
            });
        }
        if !c.edges.is_empty() {
            shape.add_contour(c);
        }
    }
    let bounds = shape.bounds();
    if shape.contours.is_empty() || bounds.is_empty() {
        return GlyphField::default();
    }
    shape.normalize();
    // Fonts overlap strokes (A's apex, M's notch); a field of overlapping
    // contours shows specks where they cross, so merge them first.
    if shape.resolve_overlaps(FillRule::NonZero) {
        shape.normalize();
    }
    shape.orient_contours(FillRule::NonZero);
    edge_coloring(&mut shape, ColoringStrategy::InkTrap, DEFAULT_ANGLE_THRESHOLD, 0);
    let (em, pad) = (f64::from(FIELD_EM), f64::from(FIELD_RANGE) / 2.0 + 1.0);
    let left = (bounds.left * em - pad).floor();
    let right = (bounds.right * em + pad).ceil();
    let bottom = (bounds.bottom * em - pad).floor();
    let top = (bounds.top * em + pad).ceil();
    let (w, h) = ((right - left) as u32, (top - bottom) as u32);
    // Texel (x, y), y up from the bottom row, is at (shape + translate) * em.
    let projection = Projection::uniform(em, Vec2::new(-left / em, -bottom / em));
    let transform = Transform::new(projection, Range::symmetric(f64::from(FIELD_RANGE) / em));
    let mut msdf = Bitmap::<3>::new(w, h);
    let config = GeneratorConfig {
        sign_correction: Some(FillRule::NonZero),
        ..GeneratorConfig::default()
    }
    .with_threads(1);
    generate_msdf(&mut msdf, &shape, &transform, &config);
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for t in msdf.data().as_chunks::<3>().0 {
        rgba.extend_from_slice(&[float_to_byte(t[0]), float_to_byte(t[1]), float_to_byte(t[2]), 255]);
    }
    GlyphField {
        x: left as i32,
        y: -(top as i32),
        w,
        h,
        rgba,
    }
}

/// Whether a run of glyphs `size` pixels to the em, drawn `scale` times as big by the transforms it's in and
/// blurred by `blur`, is drawn from distance fields rather than masks: big text, unblurred.
pub fn draws_from_fields(size: f32, scale: f32, blur: f32) -> bool {
    blur == 0.0 && size * scale >= FIELD_FROM
}

/// The size, in device pixels to the em, from which glyphs are drawn from their fields: smaller, a mask drawn at
/// the size is sharper, and as cheap.
pub const FIELD_FROM: f32 = 48.0;

/// The median of three numbers: what a field's texel says of the distance.
#[inline]
pub fn median(r: f32, g: f32, b: f32) -> f32 {
    r.min(g).max(r.max(g).min(b))
}

/// The coverage of a pixel whose sample of a field (red, green and blue, 0 to 1) is `rgb`, where a texel is
/// `px_per_texel` device pixels: as paint.wgsl's `field_coverage` works it out.
#[inline]
pub fn field_coverage(rgb: [f32; 3], px_per_texel: f32) -> f32 {
    let d = median(rgb[0], rgb[1], rgb[2]) - 0.5;
    (d * FIELD_RANGE * px_per_texel + 0.5).clamp(0.0, 1.0)
}
