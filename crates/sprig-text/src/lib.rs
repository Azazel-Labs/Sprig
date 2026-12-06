//! Sprig's text: fonts, shaping and paragraph layout through Glyphux, and glyph outlines for rendering.
//!
//! [`TextEngine`] owns the fonts and a shaper. Layout asks it to measure and lay out paragraphs (styled runs of
//! text); paint asks it for glyph outlines. Inter (variable weight, upright and italic) is built in, so every
//! machine renders the same page the same way; hosts add their own fonts by family name.
//!
//! Shaping is the expensive part of text, so the engine keeps every paragraph's unwrapped layout: laying it out
//! again at any width it fits in, aligned any way, reuses it without shaping. Only text that changed, or that
//! actually wraps, is shaped again. [`TextEngine::trim`] forgets paragraphs that are no longer laid out.

pub use sprig_hash::{Few, SmallString};

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

use sprig_hash::{FastHasher, FastMap};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use glyphux_gpu::glyphux::Segment;
use glyphux_gpu::paragraph::{self, ParagraphStyle, Paragraphs, Span};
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
    /// Pixels added after each character (a cluster: a ligature or a letter with its marks takes it once).
    pub letter_spacing: f32,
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

impl Line {
    /// How far aligning the line in `width` moves its glyphs: what [`TextEngine::layout_unaligned`] leaves to
    /// add to their x.
    pub fn shift(&self, width: f32, align: TextAlign) -> f32 {
        // The same sums the line breaker makes, so the glyphs land on the same pixels.
        let x = match align {
            TextAlign::Start => return 0.0,
            TextAlign::End => width - self.width,
            TextAlign::Center => 0.5 * (width - self.width),
        };
        x - self.x
    }
}

/// Laid out text, its lines aligned in the width it was laid out in (or the widest line's).
#[derive(Clone, Debug, Default)]
pub struct Paragraph {
    pub glyphs: Vec<Glyph>,
    /// Mostly one line: held in place then.
    pub lines: Few<Line>,
    /// The lines' height.
    pub height: f32,
    /// The widest line's ink advance, trailing spaces excluded: what the text needs.
    pub content_width: f32,
    /// Which laying out made it: a new one each time it's laid out (0 for none), and a copy's is its original's.
    /// Two paragraphs with the same id are the same, so what's drawn from one can be drawn again for the other.
    pub id: u64,
}

/// Paragraphs are equal when they lay out the same, whichever laying out made them.
impl PartialEq for Paragraph {
    fn eq(&self, other: &Paragraph) -> bool {
        self.glyphs == other.glyphs
            && self.lines == other.lines
            && self.height == other.height
            && self.content_width == other.content_width
    }
}

/// A [`Paragraph::id`] not given before.
///
/// Each thread takes a block of ids at a time, and gives them out without an atomic operation, which every
/// changed text would otherwise pay for.
#[inline]
fn paragraph_id() -> u64 {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};
    const BLOCK: u64 = 1 << 16;
    static NEXT_BLOCK: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        // The next id to give, and the end of the block it's in.
        static IDS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    }
    IDS.with(|ids| {
        let (mut next, mut end) = ids.get();
        if next == end {
            next = NEXT_BLOCK.fetch_add(BLOCK, Ordering::Relaxed);
            end = next + BLOCK;
        }
        ids.set((next + 1, end));
        next
    })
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
    instances: FastMap<(usize, u16), FontId>,
    shaper: Shaper,
    outlines: FastMap<(FontId, u32), Outline>,
    builtin: usize,
    /// Shaped paragraphs, by a hash of their text, runs and line height.
    shaped: FastMap<u64, Shaped>,
    /// Entries [`TextEngine::trim`] dropped, oldest first, kept to fill again: their buffers, and their
    /// paragraphs once nothing else holds them (by the next pass, when the last layout is gone).
    spare: VecDeque<Shaped>,
    /// Laying out's working memory: the distinct fonts of the runs, their spans, and the layout.
    ids: Vec<FontId>,
    spans: Vec<Span>,
    laid: Paragraphs,
    /// Paragraphs let go of, to lay out into again once nothing else holds them (see
    /// [`TextEngine::spare_paragraph`]).
    paragraphs: Vec<Arc<Paragraph>>,
    /// A paragraph to lay out into when only its size is kept, and text to set it from.
    scratch: Paragraph,
    words: String,
    /// Recent [`TextEngine::choose`] calls and what they chose, the newest last: elements styled alike ask with
    /// the same family list.
    chosen: Vec<Chosen>,
}

/// A [`TextEngine::choose`] call and what it chose.
struct Chosen {
    families: Box<[Arc<str>]>,
    weight: u16,
    italic: bool,
    choice: FontChoice,
}

/// How many [`TextEngine::choose`] calls are remembered.
const CHOSEN_KEPT: usize = 8;

/// How many distinct fonts a paragraph's font lists are kept on the stack for.
const STACK_FONTS: usize = 8;

/// A paragraph shaped once, kept for laying it out again.
#[derive(Default)]
struct Shaped {
    text: SmallString,
    runs: Few<TextRun>,
    line_height: Option<u32>,
    /// Laid out unwrapped and start-aligned. `None` if it has right-to-left lines, whose glyphs move with the
    /// box's width even when start-aligned: those are always laid out afresh.
    unwrapped: Option<Arc<Paragraph>>,
    min_content: Option<f32>,
    /// Start-aligned layouts at widths it wraps at (as bits), the most recent last.
    wrapped: Vec<(u32, Arc<Paragraph>)>,
    /// Laid out since the last [`TextEngine::trim`].
    used: bool,
}

impl Shaped {
    fn is(&self, text: &str, runs: &[TextRun], line_height: Option<u32>) -> bool {
        self.line_height == line_height && self.text == *text && *self.runs == *runs
    }
}

fn shaped_key(text: &str, runs: &[TextRun], line_height: Option<u32>) -> u64 {
    let mut h = FastHasher::default();
    text.hash(&mut h);
    line_height.hash(&mut h);
    for r in runs {
        r.range.hash(&mut h);
        r.font.hash(&mut h);
        r.size.to_bits().hash(&mut h);
        r.style.hash(&mut h);
        r.letter_spacing.to_bits().hash(&mut h);
    }
    h.finish()
}

/// How many wrapped layouts a paragraph keeps: layout measures at one width and places at another.
const WRAPPED_KEPT: usize = 2;
/// How many dropped entries the cache keeps to fill again.
const SPARE_KEPT: usize = 4096;

/// How many paragraphs let go of are kept to lay out into again.
const PARAGRAPHS_KEPT: usize = 64;

/// Keeps an entry dropped from the cache, to fill again, its wrapped layouts going straight to `paragraphs` for
/// whatever text wraps next (rather than waiting for the entry to come round).
fn retire(spare: &mut VecDeque<Shaped>, paragraphs: &mut Vec<Arc<Paragraph>>, mut s: Shaped) {
    let room = PARAGRAPHS_KEPT.saturating_sub(paragraphs.len()).min(s.wrapped.len());
    paragraphs.extend(s.wrapped.drain(..room).map(|(_, p)| p));
    if spare.len() < SPARE_KEPT {
        spare.push_back(s);
    }
}

/// Whether nothing but the one holding it holds a paragraph, so it may be laid out into again.
fn unshared(p: &Arc<Paragraph>) -> bool {
    Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0
}

/// How far past a line's width the box may be and still hold it: rounding in the line breaker's sums.
fn fit_slack(width: f32) -> f32 {
    1e-3 + width * 1e-6
}

/// The widest run of glyphs between breakable spaces (spaces and tabs) on any line of `p`, laid out unwrapped
/// from `text`: its widest word, as wide as the line breaking measures it, which is its min-content width.
pub fn widest_word(text: &str, p: &Paragraph) -> f32 {
    let bytes = text.as_bytes();
    let mut widest = 0.0f32;
    for line in &p.lines {
        let mut word = 0.0f32;
        for g in &p.glyphs[line.glyphs.clone()] {
            if matches!(bytes.get(g.cluster), Some(b' ' | b'\t')) {
                widest = widest.max(word);
                word = 0.0;
            } else {
                word += g.advance;
            }
        }
        widest = widest.max(word);
    }
    widest
}

/// Whether text whose widest line is `content_width` fits `width` unbroken, as the engine lays it out: then a
/// wrapping layout at `width` is the unwrapped one.
pub fn fits_unbroken(width: f32, content_width: f32) -> bool {
    width + fit_slack(width) >= content_width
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
            instances: FastMap::default(),
            shaper: Shaper::new(),
            outlines: FastMap::default(),
            builtin: 0,
            shaped: FastMap::default(),
            spare: VecDeque::new(),
            chosen: Vec::new(),
            ids: Vec::new(),
            spans: Vec::new(),
            laid: Paragraphs::default(),
            paragraphs: Vec::new(),
            scratch: Paragraph::default(),
            words: String::new(),
        };
        // Every engine shares the built-in fonts' bytes, copied once.
        static BUILTIN: OnceLock<[Arc<Vec<u8>>; 2]> = OnceLock::new();
        let [upright, italic] = BUILTIN.get_or_init(|| [Arc::new(INTER.to_vec()), Arc::new(INTER_ITALIC.to_vec())]);
        let face = |data: &Arc<Vec<u8>>, italic| Face {
            family: "inter".into(),
            data: data.clone(),
            index: 0,
            info: FaceInfo {
                italic,
                variable_weight: Some((100, 900)),
                ..FaceInfo::default()
            },
        };
        e.faces.push(face(upright, false));
        e.faces.push(face(italic, true));
        e.builtin = 0;
        e
    }

    /// Registers a font file under a family name. Returns its face index, or `None` if it isn't a font.
    pub fn add_face(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> Option<usize> {
        let data = Arc::new(data);
        // Check it parses before keeping it.
        ShapingFont::new(u32::MAX, data.clone(), 0)?;
        // A family may now have a better face.
        self.chosen.clear();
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
        let same = |k: &[Arc<str>]| {
            k.len() == families.len() && k.iter().zip(families).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
        };
        if let Some(c) = self
            .chosen
            .iter()
            .rev()
            .find(|c| c.weight == weight && c.italic == italic && same(&c.families))
        {
            return c.choice;
        }
        let choice = self.choose_uncached(families, weight, italic);
        if self.chosen.len() == CHOSEN_KEPT {
            self.chosen.remove(0);
        }
        self.chosen.push(Chosen {
            families: families.into(),
            weight,
            italic,
            choice,
        });
        choice
    }

    fn choose_uncached(&mut self, families: &[Arc<str>], weight: u16, italic: bool) -> FontChoice {
        let face = families
            .iter()
            .find_map(|f| self.best_face(f.trim(), weight, italic))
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

    /// The best face of `family` (any case: names are stored lowercase).
    fn best_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let generic = GENERIC.iter().any(|g| g.eq_ignore_ascii_case(family));
        let family = if generic && !self.faces.iter().any(|f| f.family.eq_ignore_ascii_case(family)) {
            "inter"
        } else {
            family
        };
        self.faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.family.eq_ignore_ascii_case(family))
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

    /// Where a font's underline goes and how thick it is, in em: its center above the baseline (negative,
    /// below it) and its thickness, from the font's `post` table.
    pub fn underline(&self, font: FontId) -> (f32, f32) {
        let m = self.fonts[font.0 as usize].metrics();
        (m.underline_y as f32, m.underline_thickness as f32)
    }

    /// Lays out `text` in `runs` (which should cover it, in order). Reuses the paragraph's shaping from an
    /// earlier call whenever its lines fit the width unbroken.
    pub fn layout(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Paragraph {
        Arc::unwrap_or_clone(self.layout_shared(text, runs, params))
    }

    /// [`TextEngine::layout`], shared with the cache: start-aligned text that fits its width unbroken costs
    /// nothing to lay out again.
    pub fn layout_shared(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Arc<Paragraph> {
        if runs.is_empty() {
            return Arc::default();
        }
        match self.cached(text, runs, params) {
            Some(p) if params.align == TextAlign::Start => p.clone(),
            Some(p) => Arc::new(realign(p, params.width, params.align)),
            None => Arc::new(self.layout_uncached(text, runs, params).0),
        }
    }

    /// [`TextEngine::layout_shared`] without aligning the lines, which costs a copy of the paragraph: returns
    /// the paragraph and the alignment still to apply to its lines, in `params.width` (or the widest line's),
    /// with [`Line::shift`]. Start-aligned text, and text with right-to-left lines, comes back aligned.
    pub fn layout_unaligned(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
    ) -> (Arc<Paragraph>, TextAlign) {
        if runs.is_empty() {
            return (Arc::default(), TextAlign::Start);
        }
        match self.cached(text, runs, params) {
            Some(p) => (p.clone(), params.align),
            None => (Arc::new(self.layout_uncached(text, runs, params).0), TextAlign::Start),
        }
    }

    /// The size laying out would give, without the glyphs: the widest line's ink advance (trailing spaces
    /// excluded) and the lines' height.
    pub fn measure(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> (f32, f32) {
        if runs.is_empty() {
            return (0.0, 0.0);
        }
        match self.cached(text, runs, params) {
            Some(p) => (p.content_width, p.height),
            None => {
                let mut p = std::mem::take(&mut self.scratch);
                self.layout_uncached_into(text, runs, params, &mut p);
                let size = (p.content_width, p.height);
                self.scratch = p;
                size
            }
        }
    }

    /// The paragraph's start-aligned layout at the width `params` asks for, from the cache, made if need be;
    /// `None` for paragraphs with right-to-left lines.
    fn cached(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Option<&Arc<Paragraph>> {
        let key = self.shaped_entry(text, runs, params.line_height);
        let entry = &self.shaped[&key];
        let content_width = entry.unwrapped.as_ref()?.content_width;
        let width = match params.width {
            Some(w) if params.wrap && !fits_unbroken(w, content_width) => w,
            // It fits unbroken.
            _ => return self.shaped[&key].unwrapped.as_ref(),
        };
        let bits = width.to_bits();
        if !entry.wrapped.iter().any(|(b, _)| *b == bits) {
            let start = ParagraphParams {
                width: Some(width),
                wrap: true,
                align: TextAlign::Start,
                line_height: params.line_height,
            };
            // The oldest layout makes way, its buffers filled again when nothing else holds it.
            let entry = self.entry(key);
            let mut p = match (entry.wrapped.len() >= WRAPPED_KEPT).then(|| entry.wrapped.remove(0).1) {
                Some(p) if unshared(&p) => p,
                Some(p) => {
                    self.keep_paragraph(p);
                    self.spare_paragraph()
                }
                None => self.spare_paragraph(),
            };
            self.layout_uncached_into(text, runs, &start, Arc::get_mut(&mut p).expect("not shared"));
            self.entry(key).wrapped.push((bits, p));
        }
        self.shaped[&key]
            .wrapped
            .iter()
            .find(|(b, _)| *b == bits)
            .map(|(_, p)| p)
    }

    /// Drops a paragraph from the cache: it's laid out no more. (The next [`TextEngine::trim`] would, but a host
    /// that lays out only what changed may not call it.)
    pub fn forget(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) {
        let bits = line_height.map(f32::to_bits);
        let key = shaped_key(text, runs, bits);
        if self.shaped.get(&key).is_some_and(|s| s.is(text, runs, bits))
            && let Some(s) = self.shaped.remove(&key)
        {
            retire(&mut self.spare, &mut self.paragraphs, s);
        }
    }

    /// The paragraph laid out unwrapped and start-aligned, from the cache, made if need be, with its key there
    /// (for [`TextEngine::forget_unwrapped`]); `None` with no runs, or with right-to-left lines. Wherever it
    /// [`fits_unbroken`], it's what every layout of the paragraph is, and its content width the min-content
    /// width of text without spaces: a caller that keeps it needn't ask again.
    pub fn unwrapped(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
    ) -> Option<(u64, Arc<Paragraph>)> {
        if runs.is_empty() {
            return None;
        }
        let key = self.shaped_entry(text, runs, line_height);
        self.shaped[&key].unwrapped.clone().map(|p| (key, p))
    }

    /// [`TextEngine::unwrapped`]'s paragraph made afresh and kept out of the cache, for text that changes (a
    /// number counting, a clock): no key to hash, no entry to make and forget, laid out into `reuse` when
    /// nothing else holds it. `None` with no runs, or with right-to-left lines.
    pub fn unwrapped_fresh(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
        reuse: Option<Arc<Paragraph>>,
    ) -> Option<Arc<Paragraph>> {
        if runs.is_empty() {
            return None;
        }
        let mut p = reuse
            .filter(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0)
            .unwrap_or_default();
        let laid = self.unwrapped_into(text, runs, line_height, Arc::get_mut(&mut p).expect("not shared"));
        laid.then_some(p)
    }

    /// [`TextEngine::unwrapped_fresh`]'s paragraph laid out into `out`. False with no runs, or with right-to-left
    /// lines, when `out` holds nothing to use.
    pub fn unwrapped_into(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
        out: &mut Paragraph,
    ) -> bool {
        if runs.is_empty() {
            return false;
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height,
        };
        !self.layout_uncached_into(text, runs, &params, out)
    }

    /// [`TextEngine::forget`] for a paragraph [`TextEngine::unwrapped`] gave, by its key, without looking at
    /// its text.
    pub fn forget_unwrapped(&mut self, key: u64, paragraph: &Arc<Paragraph>) {
        let same = |s: &Shaped| s.unwrapped.as_ref().is_some_and(|u| Arc::ptr_eq(u, paragraph));
        if self.shaped.get(&key).is_some_and(same)
            && let Some(s) = self.shaped.remove(&key)
        {
            retire(&mut self.spare, &mut self.paragraphs, s);
        }
    }

    /// A paragraph to lay out into: one let go of that nothing holds any more, or a new one.
    fn spare_paragraph(&mut self) -> Arc<Paragraph> {
        match self.paragraphs.iter().rposition(unshared) {
            Some(i) => self.paragraphs.swap_remove(i),
            None => Arc::default(),
        }
    }

    /// Keeps a paragraph let go of, for [`TextEngine::spare_paragraph`].
    fn keep_paragraph(&mut self, p: Arc<Paragraph>) {
        if self.paragraphs.len() < PARAGRAPHS_KEPT {
            self.paragraphs.push(p);
        }
    }

    /// The cache entry [`TextEngine::shaped_entry`] made or found.
    fn entry(&mut self, key: u64) -> &mut Shaped {
        self.shaped.get_mut(&key).expect("shaped")
    }

    /// The key of the cache entry for a paragraph, with its unwrapped layout, made if it's new.
    fn shaped_entry(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> u64 {
        let bits = line_height.map(f32::to_bits);
        let key = shaped_key(text, runs, bits);
        if let Some(s) = self.shaped.get_mut(&key)
            && s.is(text, runs, bits)
        {
            s.used = true;
            return key;
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height,
        };
        // The oldest spare entry, unless a layout still holds its paragraph: then it goes to the back, and the
        // spares grow until the oldest are let go by the time they come round.
        let free = |s: &Shaped| {
            s.unwrapped
                .as_ref()
                .is_none_or(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0)
        };
        let mut s = match self.spare.pop_front() {
            Some(s) if free(&s) => s,
            Some(s) => {
                self.spare.push_back(s);
                Shaped::default()
            }
            None => Shaped::default(),
        };
        let mut p = match s.unwrapped.take() {
            Some(p) => p,
            None => self.spare_paragraph(),
        };
        for (_, w) in s.wrapped.drain(..) {
            self.keep_paragraph(w);
        }
        let rtl = self.layout_uncached_into(text, runs, &params, Arc::get_mut(&mut p).expect("not shared"));
        s.text.set(text);
        s.runs.clear();
        s.runs.extend_from_slice(runs);
        s.line_height = bits;
        s.unwrapped = (!rtl).then_some(p);
        s.min_content = None;
        s.wrapped.clear();
        s.used = true;
        if let Some(old) = self.shaped.insert(key, s) {
            retire(&mut self.spare, &mut self.paragraphs, old);
        }
        key
    }

    /// Makes room in the cache for `paragraphs` more, so a first layout of many doesn't grow it over and over.
    pub fn reserve(&mut self, paragraphs: usize) {
        self.shaped.reserve(paragraphs);
    }

    /// Forgets the paragraphs not laid out (or measured) since the last call, unless their unwrapped layout is
    /// still held (by a caller that keeps it, see [`TextEngine::unwrapped`]). A host that lays out every
    /// paragraph each pass calls this after one, so the cache holds what's on the page.
    pub fn trim(&mut self) {
        let (spare, paragraphs) = (&mut self.spare, &mut self.paragraphs);
        self.shaped.retain(|_, s| {
            let used = std::mem::take(&mut s.used);
            let held = s.unwrapped.as_ref().is_some_and(|p| Arc::strong_count(p) > 1);
            if !used && !held {
                retire(spare, paragraphs, std::mem::take(s));
            }
            used || held
        });
    }

    /// Lays out with no cache, and says whether any line is right to left.
    fn layout_uncached(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> (Paragraph, bool) {
        let mut p = Paragraph::default();
        let rtl = self.layout_uncached_into(text, runs, params, &mut p);
        (p, rtl)
    }

    /// [`TextEngine::layout_uncached`] into `out`, reusing its buffers.
    fn layout_uncached_into(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
        out: &mut Paragraph,
    ) -> bool {
        // The usual label or number, unwrapped: straight into `out`. With no width, one line lands where any
        // alignment puts it.
        if let [run] = runs
            && params.width.is_none()
            && run.range == (0..text.len())
            && self.ascii_line(text, run, params.line_height, out)
        {
            return false;
        }
        // One font list per distinct font: the font, then the built-in as a fallback for characters it lacks.
        let (mut ids, mut spans) = (std::mem::take(&mut self.ids), std::mem::take(&mut self.spans));
        ids.clear();
        spans.clear();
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
                letter_spacing: r.letter_spacing,
            });
        }
        let fallback = self.instance(self.builtin, 400);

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
        // The lists, on the stack for the usual few fonts.
        let fonts = &self.fonts;
        let pair = |f: FontId| [&fonts[f.0 as usize], &fonts[fallback.0 as usize]];
        let list = |k: usize, p: &[&ShapingFont; 2]| -> usize { if ids[k] == fallback { 1 } else { p.len() } };
        let has = |f: &ShapingFont, c| f.has_glyph(c);
        if ids.len() <= STACK_FONTS {
            let pairs: [[&ShapingFont; 2]; STACK_FONTS] =
                std::array::from_fn(|k| pair(ids.get(k).copied().unwrap_or(fallback)));
            let lists: [&[&ShapingFont]; STACK_FONTS] = std::array::from_fn(|k| {
                let p = &pairs[k];
                &p[..if k < ids.len() { list(k, p) } else { 1 }]
            });
            paragraph::layout_into(
                &mut self.shaper,
                text,
                &spans,
                &lists[..ids.len()],
                &style,
                has,
                &mut self.laid,
            );
        } else {
            let pairs: Vec<[&ShapingFont; 2]> = ids.iter().map(|&f| pair(f)).collect();
            let lists: Vec<&[&ShapingFont]> = pairs.iter().enumerate().map(|(k, p)| &p[..list(k, p)]).collect();
            paragraph::layout_into(&mut self.shaper, text, &spans, &lists, &style, has, &mut self.laid);
        }
        let laid = &self.laid;
        out.id = paragraph_id();
        out.glyphs.clear();
        out.glyphs.extend(laid.glyphs.iter().map(|g| Glyph {
            font: if g.font == 0 { ids[g.fonts] } else { fallback },
            glyph: g.glyph,
            x: g.x,
            y: g.y,
            advance: g.advance,
            size: g.size,
            style: g.style,
            cluster: g.cluster,
        }));
        out.lines.clear();
        out.lines.extend(laid.lines.iter().map(|l| Line {
            range: l.range.clone(),
            glyphs: l.glyphs.clone(),
            x: l.x,
            width: l.width,
            top: l.top,
            baseline: l.baseline,
            height: l.height,
        }));
        out.content_width = out.lines.iter().map(|l| l.width).fold(0.0, f32::max);
        out.height = laid.height;
        let rtl = laid.lines.iter().any(|l| l.rtl);
        (self.ids, self.spans) = (ids, spans);
        rtl
    }

    /// Lays `text`, all in `run`, out on one line into `out` through [`paragraph::ascii_line`], as
    /// [`TextEngine::layout_uncached_into`] would with no width. Returns false, with `out`'s lines as they were,
    /// when the text takes the general way.
    fn ascii_line(&mut self, text: &str, run: &TextRun, line_height: Option<f32>, out: &mut Paragraph) -> bool {
        // The built-in font is made the first time the general way lays out with it.
        let Some(font) = self.fonts.get(run.font.0 as usize) else {
            return false;
        };
        let line_spacing = match line_height {
            Some(px) => {
                let natural = font.metrics().line_height as f32 * run.size;
                if natural > 0.0 { px / natural } else { 1.0 }
            }
            None => 1.0,
        };
        out.glyphs.clear();
        let (id, size, style) = (run.font, run.size, run.style);
        // Shaped straight into the glyphs, one a character, made room for at once (and none left on failure).
        let laid = paragraph::ascii_line_into(
            &mut self.shaper,
            text,
            font,
            size,
            run.letter_spacing,
            line_spacing,
            &mut out.glyphs,
            |glyph, x, y, advance, cluster| Glyph {
                font: id,
                glyph,
                x,
                y,
                advance,
                size,
                style,
                cluster: cluster as usize,
            },
        );
        let Some(line) = laid else { return false };
        out.id = paragraph_id();
        out.lines.clear();
        out.lines.push(Line {
            range: 0..text.len(),
            glyphs: 0..out.glyphs.len(),
            x: 0.0,
            width: line.width,
            top: 0.0,
            baseline: line.baseline,
            height: line.height,
        });
        out.content_width = line.width;
        out.height = line.height;
        true
    }

    /// The narrowest the text can be set without breaking inside a word: its widest word.
    pub fn min_content_width(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> f32 {
        if runs.is_empty() {
            return 0.0;
        }
        let key = self.shaped_entry(text, runs, line_height);
        let entry = self.entry(key);
        if let Some(w) = entry.min_content {
            return w;
        }
        // One word: it's as wide as the whole text, already laid out.
        if !text.contains([' ', '\t'])
            && let Some(u) = &entry.unwrapped
        {
            let w = u.content_width;
            entry.min_content = Some(w);
            return w;
        }
        // The widest word as the text shapes whole, which is how lines break: no wider, and none breaks.
        if let Some(u) = &entry.unwrapped {
            let w = widest_word(text, u);
            entry.min_content = Some(w);
            return w;
        }
        // Right to left: every breakable space becomes a line break (same byte length, so the runs still fit),
        // and the widest resulting line is the widest word. No-break spaces stay.
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        words.extend(text.chars().map(|c| if c == ' ' || c == '\t' { '\n' } else { c }));
        let params = ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height,
        };
        let mut p = std::mem::take(&mut self.scratch);
        self.layout_uncached_into(&words, runs, &params, &mut p);
        let w = p.content_width;
        (self.scratch, self.words) = (p, words);
        self.entry(key).min_content = Some(w);
        w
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

/// A start-aligned left-to-right paragraph, laid out unwrapped or at `width`, set in a box `width` wide (the
/// widest line's if `None`) and aligned: what laying it out there would give.
fn realign(p: &Paragraph, width: Option<f32>, align: TextAlign) -> Paragraph {
    let width = width.unwrap_or(p.content_width);
    let mut out = p.clone();
    if align != TextAlign::Start {
        out.id = paragraph_id();
        for line in &mut out.lines {
            let shift = line.shift(width, align);
            for g in &mut out.glyphs[line.glyphs.clone()] {
                g.x += shift;
            }
            line.x += shift;
        }
    }
    out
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
            letter_spacing: 0.0,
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

    /// Text set at its min-content width breaks between words only, and no word breaks; set any narrower, one
    /// does.
    #[test]
    fn min_content_is_the_narrowest_without_breaking_words() {
        let texts = [
            "Hello wide world",
            "Short",
            "Two\nparagraphs here",
            "AVATAR Toyota WAVE Yo, To. Te Tr",
            "Wrapping is a thing that happens to long text",
            "Total: $1,234.56 (12.5%) -> 99 / 100",
            "mixed\tTabs and  doubled  spaces",
        ];
        let mut e = TextEngine::new();
        for text in texts {
            let runs = run(&mut e, text, 14.0);
            let min = e.min_content_width(text, &runs, Some(18.0));
            let at = |e: &mut TextEngine, width: f32| {
                let params = ParagraphParams {
                    width: Some(width),
                    wrap: true,
                    align: TextAlign::Start,
                    line_height: Some(18.0),
                };
                e.layout(text, &runs, &params)
            };
            // Lines start at the text's start, after a break, or after a space or tab.
            let whole = |p: &Paragraph| {
                p.lines.iter().all(|l| {
                    let before = text[..l.range.start].chars().next_back();
                    matches!(before, None | Some(' ' | '\t' | '\n'))
                })
            };
            assert!(
                whole(&at(&mut e, min + 1e-3)),
                "{text:?} at its min-content width {min}"
            );
            assert!(!whole(&at(&mut e, min * 0.95)), "{text:?} narrower than {min}");
        }
    }

    #[test]
    fn cached_layouts_match_fresh_ones() {
        let texts = [
            "Hello wide world",
            "Short",
            "Two\nparagraphs here",
            "",
            "Wrapping is a thing that happens to long text",
        ];
        let widths = [None, Some(30.0), Some(60.0), Some(118.5), Some(400.0)];
        let aligns = [TextAlign::Start, TextAlign::Center, TextAlign::End];
        let mut cached = TextEngine::new();
        for text in texts {
            for &width in &widths {
                for &align in &aligns {
                    for wrap in [false, true] {
                        let params = ParagraphParams {
                            width,
                            wrap,
                            align,
                            line_height: Some(18.0),
                        };
                        let runs = run(&mut cached, text, 14.0);
                        let fresh = TextEngine::new().layout_uncached(text, &runs, &params).0;
                        assert_eq!(cached.layout(text, &runs, &params), fresh, "{text:?} {params:?}");
                    }
                }
            }
            let runs = run(&mut cached, text, 14.0);
            let want = TextEngine::new().min_content_width(text, &runs, Some(18.0));
            assert_eq!(cached.min_content_width(text, &runs, Some(18.0)), want);
        }
        assert_eq!(cached.shaped.len(), texts.len());
        cached.trim();
        assert_eq!(cached.shaped.len(), texts.len(), "all used since the start");
        let runs = run(&mut cached, "Short", 14.0);
        cached.layout("Short", &runs, &unwrapped());
        cached.trim();
        assert_eq!(
            cached.shaped.len(),
            1,
            "only the paragraph laid out since the last trim"
        );
    }

    /// A paragraph forgotten gives its wrapped layouts straight back, for the next text that wraps to lay out
    /// into once nothing holds them, whichever entry is filled again first.
    #[test]
    fn forgotten_wrapped_layouts_are_laid_out_into_again() {
        let mut e = TextEngine::new();
        let wrapped = ParagraphParams {
            width: Some(20.0),
            wrap: true,
            align: TextAlign::Start,
            line_height: None,
        };
        // Entries with no wrapped layout, forgotten first, are the first filled again.
        for text in ["Plain", "Plainer"] {
            let runs = run(&mut e, text, 13.0);
            e.measure(text, &runs, &unwrapped());
        }
        for text in ["Plain", "Plainer"] {
            let runs = run(&mut e, text, 13.0);
            e.forget(text, &runs, None);
        }
        let runs = run(&mut e, "Two words", 13.0);
        let (p, _) = e.layout_unaligned("Two words", &runs, &wrapped);
        assert!(p.lines.len() > 1);
        let at = Arc::as_ptr(&p);
        e.forget("Two words", &runs, None);
        drop(p);
        let runs = run(&mut e, "Other words", 13.0);
        let (q, _) = e.layout_unaligned("Other words", &runs, &wrapped);
        assert_eq!(Arc::as_ptr(&q), at);
        assert_eq!(*q, TextEngine::new().layout_uncached("Other words", &runs, &wrapped).0);
    }

    #[test]
    fn refilled_entries_match_fresh_ones() {
        // Live numbers: each pass lays out new text and trims the last pass's, whose entries are filled again,
        // with their paragraphs once nothing holds them.
        let mut e = TextEngine::new();
        let mut held = Vec::new();
        for pass in 0..6 {
            let mut now = Vec::new();
            for k in 0..4 {
                let text = format!("{}.{:02}", pass * 37 + k * 1000, (pass * 13 + k) % 100);
                let runs = run(&mut e, &text, 13.0);
                let (p, align) = e.layout_unaligned(&text, &runs, &unwrapped());
                assert_eq!(align, TextAlign::Start);
                assert_eq!(
                    *p,
                    TextEngine::new().layout_uncached(&text, &runs, &unwrapped()).0,
                    "{text}"
                );
                now.push(p);
            }
            e.trim();
            // The last pass's paragraphs are let go only now, as a layout is replaced after the next one.
            held = now;
        }
        assert_eq!(held.len(), 4);
        assert!(e.spare.len() <= SPARE_KEPT);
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
