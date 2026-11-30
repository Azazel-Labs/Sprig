//! Sprig's text: fonts, shaping and paragraph layout through Glyphux, and glyph outlines for rendering.
//!
//! [`TextEngine`] owns the fonts and a shaper. Layout asks it to measure and lay out paragraphs (styled runs of
//! text); paint asks it for glyph outlines. Inter (variable weight, upright and italic) is built in, so every
//! machine renders the same page the same way; hosts add their own fonts by family name.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glyphux_gpu::glyphux::Segment;
use glyphux_gpu::paragraph::{self, ParagraphStyle, Span};
use glyphux_gpu::text::Align;
use glyphux_gpu::{Shaper, ShapingFont};

/// Inter 4.1, the built-in font: variable weight 100 to 900, optical size pinned at text size, subset to Latin,
/// Greek, punctuation, currency, arrows, math, box drawing, shapes and symbols. SIL Open Font License
/// (`fonts/Inter-OFL.txt`).
pub const INTER: &[u8] = include_bytes!("../fonts/InterVariable.ttf");

/// Inter's italic, subset the same way.
pub const INTER_ITALIC: &[u8] = include_bytes!("../fonts/InterVariable-Italic.ttf");

/// Family names that resolve to the built-in font when no font of that name is registered.
const GENERIC: &[&str] = &[
    "sans-serif",
    "serif",
    "monospace",
    "system-ui",
    "ui-sans-serif",
    "ui-serif",
    "ui-monospace",
    "-apple-system",
    "blinkmacsystemfont",
    "segoe ui",
    "helvetica",
    "helvetica neue",
    "arial",
    "roboto",
    "inter",
];

/// A font instance: a face at a weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(u32);

/// What a registered face is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceInfo {
    /// The weight of a static face; ignored when `variable_weight` is set.
    pub weight: u16,
    pub italic: bool,
    /// The face has a `wght` axis spanning this range.
    pub variable_weight: Option<(u16, u16)>,
}

impl Default for FaceInfo {
    fn default() -> Self {
        FaceInfo {
            weight: 400,
            italic: false,
            variable_weight: None,
        }
    }
}

struct Face {
    family: String,
    data: Arc<Vec<u8>>,
    index: u32,
    info: FaceInfo,
}

/// The font chosen for a run of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontChoice {
    pub font: FontId,
    /// No italic face matched, so glyphs are slanted when drawn.
    pub synthetic_italic: bool,
}

/// A run of text in one font and size.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// Byte range in the paragraph's text.
    pub range: Range<usize>,
    pub font: FontId,
    /// Pixels per em.
    pub size: f32,
    /// The caller's style index, carried to the run's glyphs.
    pub style: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    End,
    Center,
}

/// How a paragraph is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParagraphParams {
    /// Width to wrap and align in; `None` for the widest line's.
    pub width: Option<f32>,
    pub wrap: bool,
    pub align: TextAlign,
    /// Line height in pixels; `None` for the font's own.
    pub line_height: Option<f32>,
}

/// A laid out glyph: its origin on the baseline, in pixels from the paragraph's top-left, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub font: FontId,
    pub glyph: u32,
    pub x: f32,
    pub y: f32,
    /// Advance and size, in pixels.
    pub advance: f32,
    pub size: f32,
    pub style: u32,
    /// Byte offset of its cluster in the text.
    pub cluster: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub range: Range<usize>,
    pub glyphs: Range<usize>,
    pub x: f32,
    pub width: f32,
    pub top: f32,
    pub baseline: f32,
    pub height: f32,
}

/// Laid out text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    pub glyphs: Vec<Glyph>,
    pub lines: Vec<Line>,
    /// The box: the given width (or the widest line) by the lines' height.
    pub width: f32,
    pub height: f32,
    /// The widest line's ink advance, trailing spaces excluded: what the text needs.
    pub content_width: f32,
}

/// A glyph outline segment in em units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineSegment {
    Line([[f32; 2]; 2]),
    Quad([[f32; 2]; 3]),
    Cubic([[f32; 2]; 4]),
}

/// A glyph's closed contours.
pub type Outline = Arc<[Vec<OutlineSegment>]>;

/// Fonts, a shaper and caches.
pub struct TextEngine {
    faces: Vec<Face>,
    fonts: Vec<ShapingFont>,
    instances: HashMap<(usize, u16), FontId>,
    shaper: Shaper,
    outlines: HashMap<(FontId, u32), Outline>,
    builtin: usize,
}

impl Default for TextEngine {
    fn default() -> Self {
        TextEngine::new()
    }
}

impl TextEngine {
    /// An engine with the built-in font.
    pub fn new() -> TextEngine {
        let mut e = TextEngine {
            faces: Vec::new(),
            fonts: Vec::new(),
            instances: HashMap::new(),
            shaper: Shaper::new(),
            outlines: HashMap::new(),
            builtin: 0,
        };
        e.builtin = e
            .add_face(
                "inter",
                INTER.to_vec(),
                FaceInfo {
                    variable_weight: Some((100, 900)),
                    ..FaceInfo::default()
                },
            )
            .expect("the built-in font parses");
        e.add_face(
            "inter",
            INTER_ITALIC.to_vec(),
            FaceInfo {
                italic: true,
                variable_weight: Some((100, 900)),
                ..FaceInfo::default()
            },
        )
        .expect("the built-in italic parses");
        e
    }

    /// Registers a font file under a family name. Returns its face index, or `None` if it isn't a font.
    pub fn add_face(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> Option<usize> {
        let data = Arc::new(data);
        // Check it parses before keeping it.
        ShapingFont::new(u32::MAX, data.clone(), 0)?;
        self.faces.push(Face {
            family: family.trim().to_ascii_lowercase(),
            data,
            index: 0,
            info,
        });
        Some(self.faces.len() - 1)
    }

    /// The font for the first family in `families` that's registered (generic names fall back to the built-in),
    /// at the nearest weight, italic if asked and available.
    pub fn choose(&mut self, families: &[Arc<str>], weight: u16, italic: bool) -> FontChoice {
        let face = families
            .iter()
            .find_map(|f| self.best_face(&f.trim().to_ascii_lowercase(), weight, italic))
            .unwrap_or_else(|| self.best_face("inter", weight, italic).unwrap_or(self.builtin));
        let synthetic_italic = italic && !self.faces[face].info.italic;
        let w = match self.faces[face].info.variable_weight {
            Some((lo, hi)) => weight.clamp(lo, hi),
            None => self.faces[face].info.weight,
        };
        FontChoice {
            font: self.instance(face, w),
            synthetic_italic,
        }
    }

    fn best_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let family = if GENERIC.contains(&family) && !self.faces.iter().any(|f| f.family == family) {
            "inter"
        } else {
            family
        };
        self.faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.family == family)
            .min_by_key(|(_, f)| {
                let w = match f.info.variable_weight {
                    Some((lo, hi)) => weight.clamp(lo, hi),
                    None => f.info.weight,
                };
                (u32::from(f.info.italic != italic) * 10_000) + u32::from(w.abs_diff(weight))
            })
            .map(|(i, _)| i)
    }

    fn instance(&mut self, face: usize, weight: u16) -> FontId {
        if let Some(&id) = self.instances.get(&(face, weight)) {
            return id;
        }
        let id = FontId(self.fonts.len() as u32);
        let f = &self.faces[face];
        let mut font = ShapingFont::new(id.0, f.data.clone(), f.index).expect("checked when added");
        if f.info.variable_weight.is_some() {
            font = font.with_variations(id.0, &[("wght", f32::from(weight))]);
        }
        self.fonts.push(font);
        self.instances.insert((face, weight), id);
        id
    }

    /// Ascender, descender (positive, below the baseline) and line height, in em.
    pub fn metrics(&self, font: FontId) -> (f32, f32, f32) {
        let m = self.fonts[font.0 as usize].metrics();
        (m.ascender as f32, -m.descender as f32, m.line_height as f32)
    }

    /// Lays out `text` in `runs` (which should cover it, in order).
    pub fn layout(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Paragraph {
        if runs.is_empty() {
            return Paragraph::default();
        }
        // One font list per distinct font: the font, then the built-in as a fallback for characters it lacks.
        let mut ids: Vec<FontId> = Vec::new();
        let mut spans = Vec::with_capacity(runs.len());
        for r in runs {
            let k = ids.iter().position(|&f| f == r.font).unwrap_or_else(|| {
                ids.push(r.font);
                ids.len() - 1
            });
            spans.push(Span {
                range: r.range.clone(),
                fonts: k,
                size: r.size,
                style: r.style,
            });
        }
        let fallback = self.instance(self.builtin, 400);
        let lists: Vec<Vec<FontId>> = ids
            .iter()
            .map(|&f| if f == fallback { vec![f] } else { vec![f, fallback] })
            .collect();
        let font_refs: Vec<Vec<&ShapingFont>> = lists
            .iter()
            .map(|l| l.iter().map(|f| &self.fonts[f.0 as usize]).collect())
            .collect();
        let list_refs: Vec<&[&ShapingFont]> = font_refs.iter().map(|l| l.as_slice()).collect();

        let first = &self.fonts[runs[0].font.0 as usize];
        let line_spacing = match params.line_height {
            Some(px) => {
                let natural = first.metrics().line_height as f32 * runs[0].size;
                if natural > 0.0 { px / natural } else { 1.0 }
            }
            None => 1.0,
        };
        let style = ParagraphStyle {
            width: params.width,
            wrap: params.wrap,
            align: match params.align {
                TextAlign::Start => Align::Start,
                TextAlign::End => Align::End,
                TextAlign::Center => Align::Center,
            },
            line_spacing,
            base_rtl: None,
        };
        let laid = paragraph::layout(&mut self.shaper, text, &spans, &list_refs, &style, |f, c| {
            f.has_glyph(c)
        });
        let glyphs = laid
            .glyphs
            .iter()
            .map(|g| Glyph {
                font: lists[g.fonts][g.font],
                glyph: g.glyph,
                x: g.x,
                y: g.y,
                advance: g.advance,
                size: g.size,
                style: g.style,
                cluster: g.cluster,
            })
            .collect();
        let lines: Vec<Line> = laid
            .lines
            .iter()
            .map(|l| Line {
                range: l.range.clone(),
                glyphs: l.glyphs.clone(),
                x: l.x,
                width: l.width,
                top: l.top,
                baseline: l.baseline,
                height: l.height,
            })
            .collect();
        let content_width = lines.iter().map(|l| l.width).fold(0.0, f32::max);
        Paragraph {
            glyphs,
            lines,
            width: laid.width,
            height: laid.height,
            content_width,
        }
    }

    /// The narrowest the text can be set without breaking inside a word: its widest word.
    pub fn min_content_width(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> f32 {
        // Every breakable space becomes a line break (same byte length, so the runs still fit), and the widest
        // resulting line is the widest word. No-break spaces stay.
        let words: String = text
            .chars()
            .map(|c| if c == ' ' || c == '\t' { '\n' } else { c })
            .collect();
        let params = ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height,
        };
        self.layout(&words, runs, &params).content_width
    }

    /// A glyph's outline, in em units with y up; empty for glyphs without one (spaces).
    pub fn outline(&mut self, font: FontId, glyph: u32) -> Outline {
        if let Some(o) = self.outlines.get(&(font, glyph)) {
            return o.clone();
        }
        let p = |v: glyphux_gpu::glyphux::Vec2| [v.x as f32, v.y as f32];
        let contours: Vec<Vec<OutlineSegment>> = self.fonts[font.0 as usize]
            .outline(glyph)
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
        let o: Outline = contours.into();
        self.outlines.insert((font, glyph), o.clone());
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(e: &mut TextEngine, text: &str, size: f32) -> Vec<TextRun> {
        let f = e.choose(&[Arc::from("sans-serif")], 400, false).font;
        vec![TextRun {
            range: 0..text.len(),
            font: f,
            size,
            style: 0,
        }]
    }

    fn unwrapped() -> ParagraphParams {
        ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height: None,
        }
    }

    #[test]
    fn lays_out_and_wraps() {
        let mut e = TextEngine::new();
        let text = "Hello wide world";
        let runs = run(&mut e, text, 16.0);
        let one = e.layout(text, &runs, &unwrapped());
        assert_eq!(one.lines.len(), 1);
        assert!(
            one.content_width > 80.0 && one.content_width < 160.0,
            "{}",
            one.content_width
        );
        let narrow = ParagraphParams {
            width: Some(one.content_width * 0.6),
            wrap: true,
            align: TextAlign::Start,
            line_height: Some(20.0),
        };
        let two = e.layout(text, &runs, &narrow);
        assert!(two.lines.len() >= 2);
        assert!(
            (two.height - 20.0 * two.lines.len() as f32).abs() < 0.01,
            "{}",
            two.height
        );
        let min = e.min_content_width(text, &runs, None);
        assert!(min < one.content_width && min > 20.0);
    }

    #[test]
    fn chooses_weights_and_italics() {
        let mut e = TextEngine::new();
        let regular = e.choose(&[Arc::from("Inter")], 400, false);
        let bold_italic = e.choose(&[Arc::from("nonexistent"), Arc::from("sans-serif")], 700, true);
        assert_ne!(regular.font, bold_italic.font);
        assert!(!bold_italic.synthetic_italic, "the built-in has a real italic");
        assert_eq!(e.choose(&[Arc::from("inter")], 400, false), regular);

        // A family without an italic face gets a synthetic one.
        e.add_face("upright", INTER.to_vec(), FaceInfo::default()).unwrap();
        let fake = e.choose(&[Arc::from("upright")], 400, true);
        assert!(fake.synthetic_italic);
        assert_ne!(fake.font, regular.font);
    }

    #[test]
    fn outlines_glyphs() {
        let mut e = TextEngine::new();
        let text = "o";
        let runs = run(&mut e, text, 16.0);
        let p = e.layout(text, &runs, &unwrapped());
        let g = p.glyphs[0];
        let o = e.outline(g.font, g.glyph);
        assert_eq!(o.len(), 2, "an o has an outer and an inner contour");
    }
}
