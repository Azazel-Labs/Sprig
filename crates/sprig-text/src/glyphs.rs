//! Glyph outlines, apart from shaping and layout: what a renderer needs from the fonts to draw glyphs.

use std::sync::Arc;

use glyphux_gpu::glyphux::Segment;
use glyphux_gpu::glyphux::io::font::{Font, FontScaling};
use sprig_hash::FastMap;

use crate::{FontId, Outline, OutlineSegment};

/// Where a renderer gets the outlines of the glyphs it hasn't drawn before: a [`TextEngine`](crate::TextEngine),
/// or a [`Glyphs`] of its own, to draw on another thread while the engine lays out the next frame.
pub trait GlyphSource {
    /// A glyph's outline, in em units with y up; empty for glyphs without one (spaces).
    fn outline(&mut self, font: FontId, glyph: u32) -> Outline;
}

/// A loaded font instance as outlines need it: the font file's data (shared, not copied), which face of it and
/// at which weight.
#[derive(Clone, Debug)]
pub struct GlyphFont {
    data: Arc<Vec<u8>>,
    index: u32,
    weight: Option<f32>,
}

impl GlyphFont {
    pub(crate) fn new(data: Arc<Vec<u8>>, index: u32, weight: Option<f32>) -> GlyphFont {
        GlyphFont { data, index, weight }
    }

    /// Parses the font's tables (a few microseconds) and loads one glyph: fine for a glyph new to an atlas.
    fn outline(&self, glyph: u32) -> Outline {
        let p = |v: glyphux_gpu::glyphux::Vec2| [v.x as f32, v.y as f32];
        let shape = Font::from_bytes(&self.data, self.index, FontScaling::EmNormalized)
            .ok()
            .and_then(|mut f| {
                if let Some(w) = self.weight {
                    f.set_variation("wght", w);
                }
                Some(f.glyph_by_index(u16::try_from(glyph).ok()?).ok()?.shape)
            });
        let contours: Vec<Vec<OutlineSegment>> = shape
            .map(|shape| {
                shape
                    .contours
                    .iter()
                    .map(|c| {
                        c.edges
                            .iter()
                            .map(|e| match e.segment {
                                Segment::Linear([a, b]) => OutlineSegment::Line([p(a), p(b)]),
                                Segment::Quadratic([a, b, c]) => OutlineSegment::Quad([p(a), p(b), p(c)]),
                                Segment::Cubic([a, b, c, d]) => OutlineSegment::Cubic([p(a), p(b), p(c), p(d)]),
                            })
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        contours.into()
    }
}

/// Glyph outlines for a list of fonts, each loaded once and kept. A [`TextEngine`](crate::TextEngine) only ever
/// adds fonts, so a renderer on another thread keeps its own `Glyphs` in step by adding the ones
/// [`TextEngine::glyph_fonts`](crate::TextEngine::glyph_fonts) gained since it last looked.
#[derive(Clone, Debug, Default)]
pub struct Glyphs {
    fonts: Vec<GlyphFont>,
    outlines: FastMap<(FontId, u32), Outline>,
}

impl Glyphs {
    /// No fonts yet.
    pub fn new() -> Glyphs {
        Glyphs::default()
    }

    /// The fonts it has, in [`FontId`] order.
    pub fn fonts(&self) -> &[GlyphFont] {
        &self.fonts
    }

    /// Adds fonts after the ones it has: the next [`FontId`]s.
    pub fn add_fonts(&mut self, fonts: &[GlyphFont]) {
        self.fonts.extend_from_slice(fonts);
    }

    pub(crate) fn push(&mut self, font: GlyphFont) {
        self.fonts.push(font);
    }

    /// Forgets the outlines it loaded (not its fonts).
    pub fn clear_outlines(&mut self) {
        self.outlines.clear();
    }
}

impl GlyphSource for Glyphs {
    /// # Panics
    ///
    /// If `font` isn't one of its fonts: a font the engine added that wasn't passed on with
    /// [`add_fonts`](Self::add_fonts).
    fn outline(&mut self, font: FontId, glyph: u32) -> Outline {
        if let Some(o) = self.outlines.get(&(font, glyph)) {
            return o.clone();
        }
        let f = self.fonts.get(font.0 as usize).unwrap_or_else(|| {
            panic!(
                "font {} isn't among the {} fonts given to these glyphs: pass on what the engine's glyph_fonts gained",
                font.0,
                self.fonts.len()
            )
        });
        let o = f.outline(glyph);
        self.outlines.insert((font, glyph), o.clone());
        o
    }
}
