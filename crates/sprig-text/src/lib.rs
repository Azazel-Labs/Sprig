//! Sprig's text: fonts, shaping and paragraph layout through Glyphux, and glyph outlines for rendering.
//!
//! [`TextEngine`] owns the fonts and a shaper. Layout asks it to measure and lay out paragraphs (styled runs of
//! text); paint asks it for glyph outlines. Inter (variable weight, upright and italic) is built in, so every
//! machine renders the same page the same way; hosts add their own fonts by family name. With
//! [`TextEngine::set_system_fonts`], families are also found among the fonts installed on the machine, as a browser
//! finds them, and characters no chosen font has are drawn from the platform's fallback fonts.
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

use glyphux_gpu::paragraph::{self, ParagraphStyle, Paragraphs, Span};
use glyphux_gpu::text::Align;
use glyphux_gpu::{Shaper, ShapingFont};

mod glyphs;
mod system;

pub use glyphs::{GlyphFont, GlyphSource, Glyphs};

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
    /// Found among the installed fonts, so chosen only while they're used.
    system: bool,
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
    pub cluster: u32,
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
    /// Whether every glyph is known to be in the first's font, size and style (it was laid out as one run of
    /// ASCII): false says nothing either way.
    pub one_style: bool,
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

/// Lays out a single run of printable ASCII on one line straight into `out`, when `run`'s font has every
/// character: false otherwise, with `out` holding nothing to use.
fn ascii_line(
    fonts: &[ShapingFont],
    shaper: &mut Shaper,
    text: &str,
    run: &TextRun,
    line_height: Option<f32>,
    out: &mut Paragraph,
) -> bool {
    // The built-in font is made the first time the general way lays out with it.
    let Some(font) = fonts.get(run.font.0 as usize) else {
        return false;
    };
    let line_spacing = line_spacing(font, run.size, line_height);
    out.glyphs.clear();
    let (id, size, style) = (run.font, run.size, run.style);
    // Shaped straight into the glyphs, one a character, made room for at once (and none left on failure).
    let laid = paragraph::ascii_line_into(
        shaper,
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
            cluster,
        },
    );
    let Some(line) = laid else { return false };
    out.id = paragraph_id();
    out.one_style = true;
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

/// How far apart lines are, as a share of `font`'s own spacing at `size`: one for a line height left to the font.
fn line_spacing(font: &ShapingFont, size: f32, line_height: Option<f32>) -> f32 {
    match line_height {
        Some(px) => {
            let natural = font.metrics().line_height as f32 * size;
            if natural > 0.0 { px / natural } else { 1.0 }
        }
        None => 1.0,
    }
}

/// Sets `out` to what `laid` laid out, each glyph's font by `pick(list, place in it)`. Returns whether a line
/// runs right to left.
fn fill_paragraph(laid: &Paragraphs, pick: impl Fn(usize, usize) -> FontId, out: &mut Paragraph) -> bool {
    out.id = paragraph_id();
    out.one_style = false;
    out.glyphs.clear();
    out.glyphs.extend(laid.glyphs.iter().map(|g| Glyph {
        font: pick(g.fonts, g.font),
        glyph: g.glyph,
        x: g.x,
        y: g.y,
        advance: g.advance,
        size: g.size,
        style: g.style,
        cluster: g.cluster as u32,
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
    laid.lines.iter().any(|l| l.rtl)
}

/// A shaper of its own for a thread laying out text alongside others, on fonts they share (see
/// [`TextEngine::workers`]).
pub struct TextWorker {
    shaper: Shaper,
    laid: Paragraphs,
}

/// An engine's fonts, shared by threads laying out text at once, each with a [`TextWorker`] (see
/// [`TextEngine::workers`]).
#[derive(Clone, Copy)]
pub struct SharedFonts<'a> {
    fonts: &'a [ShapingFont],
    /// The built-in font: every run's fallback.
    fallback: FontId,
    /// Whether characters no font of a run has are looked for in the platform's fonts, which the engine does.
    system_fonts: bool,
}

impl SharedFonts<'_> {
    /// [`TextEngine::unwrapped_into`] on `worker`, for a single run covering `text`. False, with `out` holding
    /// nothing to use, for text the engine lays out itself: with characters neither the run's font nor the
    /// built-in has, when it looks for them in the platform's fonts, or with right-to-left lines.
    pub fn unwrapped_into(
        &self,
        worker: &mut TextWorker,
        text: &str,
        run: &TextRun,
        line_height: Option<f32>,
        out: &mut Paragraph,
    ) -> bool {
        if run.range != (0..text.len()) {
            return false;
        }
        if ascii_line(self.fonts, &mut worker.shaper, text, run, line_height, out) {
            return true;
        }
        // The general way, as the engine's, which also measures the pairs of characters the shortcut lacked.
        let (Some(font), Some(builtin)) = (
            self.fonts.get(run.font.0 as usize),
            self.fonts.get(self.fallback.0 as usize),
        ) else {
            return false;
        };
        let spans = [Span {
            range: run.range.clone(),
            fonts: 0,
            size: run.size,
            style: run.style,
            letter_spacing: run.letter_spacing,
        }];
        let pair = [font, builtin];
        let list = &pair[..if run.font == self.fallback { 1 } else { 2 }];
        let style = ParagraphStyle {
            width: None,
            wrap: false,
            align: Align::Start,
            line_spacing: line_spacing(font, run.size, line_height),
            base_rtl: None,
        };
        let has = |f: &ShapingFont, c| f.has_glyph(c);
        paragraph::layout_into(&mut worker.shaper, text, &spans, &[list], &style, has, &mut worker.laid);
        if self.system_fonts && worker.laid.glyphs.iter().any(|g| g.glyph == 0) {
            return false;
        }
        let (font, fallback) = (run.font, self.fallback);
        !fill_paragraph(&worker.laid, |_, i| if i == 0 { font } else { fallback }, out)
    }
}

/// Fonts, a shaper and caches.
pub struct TextEngine {
    faces: Vec<Face>,
    fonts: Vec<ShapingFont>,
    instances: FastMap<(usize, u16), FontId>,
    shaper: Shaper,
    /// Shapers for laying out on other threads at once (see [`TextEngine::workers`]).
    workers: Vec<TextWorker>,
    /// Every font instance's outline source, in `fonts`' order, and the outlines loaded.
    glyphs: Glyphs,
    builtin: usize,
    /// Shaped paragraphs, by a hash of their text, runs and line height: where each is in `entries`. (The map
    /// keeps room for more than it holds, so it holds only an index.)
    shaped: FastMap<u64, u32>,
    entries: Vec<Shaped>,
    /// The places in `entries` no paragraph has, to fill again.
    free_entries: Vec<u32>,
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
    /// Whether families are looked for among the installed fonts, and which have been, by lowercase name, with
    /// whether any face was found.
    system_fonts: bool,
    looked_up: FastMap<String, bool>,
    /// The platform's fallback fonts loaded so far, in its order, and how many of its families were tried.
    fallback_fonts: Vec<FontId>,
    fallbacks_tried: usize,
    /// The installed fonts looked in: the machine's unless a test gives others.
    installed: Option<&'static system::Fonts>,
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

/// The installed families a generic family stands for on this platform, in order, as browsers choose them; `None`
/// for any other name.
fn platform_families(family: &str) -> Option<&'static [&'static str]> {
    let (windows, mac) = (cfg!(windows), cfg!(target_os = "macos"));
    Some(match family {
        "sans-serif" | "ui-sans-serif" if windows => &["arial"],
        "sans-serif" | "ui-sans-serif" if mac => &["helvetica", "arial"],
        "sans-serif" | "ui-sans-serif" => &["dejavu sans", "liberation sans", "noto sans", "freesans"],
        "serif" | "ui-serif" if windows => &["times new roman"],
        "serif" | "ui-serif" if mac => &["times", "times new roman"],
        "serif" | "ui-serif" => &["dejavu serif", "liberation serif", "noto serif", "freeserif"],
        "monospace" | "ui-monospace" if windows => &["consolas", "courier new"],
        "monospace" | "ui-monospace" if mac => &["sf mono", "menlo", "courier"],
        "monospace" | "ui-monospace" => &["dejavu sans mono", "liberation mono", "noto sans mono", "freemono"],
        "system-ui" if windows => &["segoe ui"],
        "system-ui" | "-apple-system" | "blinkmacsystemfont" if mac => &["sf pro", "sf pro text", "helvetica neue"],
        "system-ui" => &["cantarell", "ubuntu", "noto sans", "dejavu sans"],
        _ => return None,
    })
}

/// The installed families characters are looked for in when no chosen font has them, in order.
fn fallback_families() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "segoe ui",
            "segoe ui symbol",
            "segoe ui emoji",
            "segoe ui historic",
            "microsoft yahei",
            "microsoft jhenghei",
            "yu gothic",
            "malgun gothic",
            "nirmala ui",
            "ebrima",
            "gadugi",
            "leelawadee ui",
            "myanmar text",
            "javanese text",
            "mongolian baiti",
            "microsoft himalaya",
            "sylfaen",
            "cambria math",
            "arial unicode ms",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "helvetica neue",
            "apple symbols",
            "pingfang sc",
            "hiragino sans",
            "apple sd gothic neo",
            "kohinoor devanagari",
            "thonburi",
            "geeza pro",
            "arial unicode ms",
            "apple color emoji",
        ]
    } else {
        &[
            "dejavu sans",
            "noto sans",
            "noto sans cjk sc",
            "noto sans symbols",
            "noto sans symbols2",
            "noto color emoji",
            "droid sans fallback",
            "wenquanyi micro hei",
            "freesans",
            "unifont",
        ]
    }
}

/// Characters that draw nothing, which no font is expected to have: joiners, direction marks, variation
/// selectors and the like.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e0fff}')
}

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

/// The characters words break at when text is set at its min-content width: spaces, tabs and zero-width spaces.
pub const WORD_BREAKS: [char; 3] = [' ', '\t', '\u{200b}'];

/// The widest run of glyphs between breakable spaces (see [`WORD_BREAKS`]) on any line of `p`, laid out unwrapped
/// from `text`: its widest word, as wide as the line breaking measures it, which is its min-content width.
pub fn widest_word(text: &str, p: &Paragraph) -> f32 {
    let bytes = text.as_bytes();
    let mut widest = 0.0f32;
    for line in &p.lines {
        let mut word = 0.0f32;
        for g in &p.glyphs[line.glyphs.clone()] {
            // A zero-width space is E2 80 8B in UTF-8.
            let at = g.cluster as usize;
            let space = match bytes.get(at) {
                Some(b' ' | b'\t') => true,
                Some(0xe2) => bytes[at..].starts_with(&[0xe2, 0x80, 0x8b]),
                _ => false,
            };
            if space {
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
            workers: Vec::new(),
            glyphs: Glyphs::new(),
            builtin: 0,
            shaped: FastMap::default(),
            entries: Vec::new(),
            free_entries: Vec::new(),
            spare: VecDeque::new(),
            chosen: Vec::new(),
            ids: Vec::new(),
            spans: Vec::new(),
            laid: Paragraphs::default(),
            paragraphs: Vec::new(),
            scratch: Paragraph::default(),
            words: String::new(),
            system_fonts: false,
            looked_up: FastMap::default(),
            fallback_fonts: Vec::new(),
            fallbacks_tried: 0,
            installed: None,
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
            system: false,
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
            system: false,
        });
        Some(self.faces.len() - 1)
    }

    /// Whether families no font was added for are looked for among the fonts installed on the machine, as a
    /// browser looks for them. Off, the default, every machine draws a page the same way: generic families and
    /// the usual system font names are the built-in Inter, and other families fall back to it. On:
    ///
    /// - a family is the installed font of that name (any case, any of its localized names), its faces matched by
    ///   weight and style; the first family in a list that's installed is chosen;
    /// - `sans-serif`, `serif`, `monospace`, `system-ui` (and `-apple-system` on macOS) are the platform's
    ///   defaults for them, and a list with none installed falls back to Inter;
    /// - characters neither the chosen font nor Inter has are drawn from the platform's fallback fonts (CJK,
    ///   symbols and other scripts), loaded the first time a page needs them.
    ///
    /// The font directories are read once, the first time a family is looked for, and a family's files when it's
    /// first used. Fonts added with [`TextEngine::add_face`] come first either way.
    pub fn set_system_fonts(&mut self, on: bool) {
        if self.system_fonts == on {
            return;
        }
        self.system_fonts = on;
        // What was chosen and shaped may change.
        self.chosen.clear();
        self.shaped.clear();
        self.entries.clear();
        self.free_entries.clear();
    }

    /// Whether installed fonts are used: see [`TextEngine::set_system_fonts`].
    pub fn system_fonts(&self) -> bool {
        self.system_fonts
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
        let face = if self.system_fonts {
            families
                .iter()
                .find_map(|f| {
                    let f = f.trim();
                    self.registered_face(f, weight, italic)
                        .or_else(|| self.system_face(f, weight, italic))
                })
                .or_else(|| self.registered_face("inter", weight, italic))
        } else {
            families
                .iter()
                .find_map(|f| self.best_face(f.trim(), weight, italic))
                .or_else(|| self.best_face("inter", weight, italic))
        };
        let face = face.unwrap_or(self.builtin);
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

    /// The best face of `family` (any case: names are stored lowercase), generic names standing for the built-in
    /// font when no face of theirs was added.
    fn best_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let generic = GENERIC.iter().any(|g| g.eq_ignore_ascii_case(family));
        let family = if generic && self.registered_face(family, weight, italic).is_none() {
            "inter"
        } else {
            family
        };
        self.registered_face(family, weight, italic)
    }

    /// The best face of `family` the engine has, by style and then weight: added or built in, or, when it has
    /// none of those and installed fonts are used, installed. As a page's own fonts hide a browser's installed
    /// ones of the same name, a family the host added faces to is those faces alone.
    fn registered_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let best = |system: bool| {
            self.faces
                .iter()
                .enumerate()
                .filter(|(_, f)| f.system == system && f.family.eq_ignore_ascii_case(family))
                .min_by_key(|(_, f)| {
                    let w = match f.info.variable_weight {
                        Some((lo, hi)) => weight.clamp(lo, hi),
                        None => f.info.weight,
                    };
                    (u32::from(f.info.italic != italic) * 10_000) + u32::from(w.abs_diff(weight))
                })
                .map(|(i, _)| i)
        };
        best(false).or_else(|| if self.system_fonts { best(true) } else { None })
    }

    /// The best installed face of `family`, or of the platform's fonts for it when it's a generic family.
    fn system_face(&mut self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let family = family.to_lowercase();
        let names = match platform_families(&family) {
            Some(names) => names,
            None => &[family.as_str()][..],
        };
        names.iter().find_map(|name| {
            self.load_system(name)
                .then(|| self.registered_face(name, weight, italic))?
        })
    }

    /// Adds the installed faces of `family` (lowercase), once; whether it has any.
    fn load_system(&mut self, family: &str) -> bool {
        if let Some(&found) = self.looked_up.get(family) {
            return found;
        }
        let mut files: Vec<(&std::path::Path, Arc<Vec<u8>>)> = Vec::new();
        let mut found = false;
        let installed = self.installed.unwrap_or_else(system::Fonts::installed);
        for face in installed.faces(family) {
            let data = match files.iter().find(|(p, _)| *p == face.path) {
                Some((_, data)) => data.clone(),
                None => {
                    let Ok(bytes) = std::fs::read(&face.path) else { continue };
                    let data = Arc::new(bytes);
                    files.push((&face.path, data.clone()));
                    data
                }
            };
            if ShapingFont::new(u32::MAX, data.clone(), face.index).is_none() {
                continue;
            }
            self.faces.push(Face {
                family: family.to_string(),
                data,
                index: face.index,
                info: face.info,
                system: true,
            });
            found = true;
        }
        self.looked_up.insert(family.to_string(), found);
        found
    }

    /// The fallback fonts, in the platform's order, that have characters of `text` no font in `ids` nor the
    /// built-in has; loads more of them as needed. Empty when every character is covered.
    fn fallbacks_for(&mut self, text: &str, ids: &[FontId]) -> Vec<FontId> {
        let builtin = self.instance(self.builtin, 400);
        let mut missing: Vec<char> = Vec::new();
        for c in text.chars() {
            if c.is_control() || c.is_whitespace() || invisible(c) || missing.contains(&c) {
                continue;
            }
            if !ids
                .iter()
                .chain([&builtin])
                .any(|f| self.fonts[f.0 as usize].has_glyph(c))
            {
                missing.push(c);
            }
        }
        let mut extra = Vec::new();
        let mut i = 0;
        while !missing.is_empty() {
            let font = match self.fallback_fonts.get(i) {
                Some(&f) => f,
                None => match self.next_fallback() {
                    Some(f) => f,
                    None => break,
                },
            };
            i += 1;
            let f = &self.fonts[font.0 as usize];
            let before = missing.len();
            missing.retain(|&c| !f.has_glyph(c));
            if missing.len() < before {
                extra.push(font);
            }
        }
        extra
    }

    /// Loads the next of the platform's fallback fonts that's installed.
    fn next_fallback(&mut self) -> Option<FontId> {
        let families = fallback_families();
        while let Some(name) = families.get(self.fallbacks_tried) {
            self.fallbacks_tried += 1;
            if self.load_system(name)
                && let Some(face) = self.registered_face(name, 400, false)
            {
                let font = self.instance(face, 400);
                self.fallback_fonts.push(font);
                return Some(font);
            }
        }
        None
    }

    fn instance(&mut self, face: usize, weight: u16) -> FontId {
        if let Some(&id) = self.instances.get(&(face, weight)) {
            return id;
        }
        let id = FontId(self.fonts.len() as u32);
        let f = &self.faces[face];
        let mut font = ShapingFont::new(id.0, f.data.clone(), f.index).expect("checked when added");
        let wght = f.info.variable_weight.map(|_| f32::from(weight));
        if let Some(w) = wght {
            font = font.with_variations(id.0, &[("wght", w)]);
        }
        self.glyphs.push(GlyphFont::new(f.data.clone(), f.index, wght));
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
        let entry = self.at(key);
        let content_width = entry.unwrapped.as_ref()?.content_width;
        let width = match params.width {
            Some(w) if params.wrap && !fits_unbroken(w, content_width) => w,
            // It fits unbroken.
            _ => return self.at(key).unwrapped.as_ref(),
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
        self.at(key).wrapped.iter().find(|(b, _)| *b == bits).map(|(_, p)| p)
    }

    /// Drops a paragraph from the cache: it's laid out no more. (The next [`TextEngine::trim`] would, but a host
    /// that lays out only what changed may not call it.)
    pub fn forget(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) {
        let bits = line_height.map(f32::to_bits);
        let key = shaped_key(text, runs, bits);
        if self.find(key).is_some_and(|s| s.is(text, runs, bits)) {
            self.remove(key);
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
        self.at(key).unwrapped.clone().map(|p| (key, p))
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

    /// The engine's fonts, to share, and `n` workers to lay out text on them at once, a thread to a worker.
    pub fn workers(&mut self, n: usize) -> (SharedFonts<'_>, &mut [TextWorker]) {
        let fallback = self.instance(self.builtin, 400);
        while self.workers.len() < n {
            self.workers.push(TextWorker {
                shaper: Shaper::new(),
                laid: Paragraphs::default(),
            });
        }
        let fonts = SharedFonts {
            fonts: &self.fonts,
            fallback,
            system_fonts: self.system_fonts,
        };
        (fonts, &mut self.workers[..n])
    }

    /// [`TextEngine::forget`] for a paragraph [`TextEngine::unwrapped`] gave, by its key, without looking at
    /// its text.
    pub fn forget_unwrapped(&mut self, key: u64, paragraph: &Arc<Paragraph>) {
        let same = |s: &Shaped| s.unwrapped.as_ref().is_some_and(|u| Arc::ptr_eq(u, paragraph));
        if self.find(key).is_some_and(same) {
            self.remove(key);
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
        &mut self.entries[self.shaped[&key] as usize]
    }

    /// [`TextEngine::entry`], to read.
    fn at(&self, key: u64) -> &Shaped {
        &self.entries[self.shaped[&key] as usize]
    }

    /// The cache entry under `key`, if there is one.
    fn find(&self, key: u64) -> Option<&Shaped> {
        self.shaped.get(&key).map(|&i| &self.entries[i as usize])
    }

    /// Drops the cache entry under `key`, keeping its buffers.
    fn remove(&mut self, key: u64) {
        if let Some(i) = self.shaped.remove(&key) {
            self.free_entries.push(i);
            let s = std::mem::take(&mut self.entries[i as usize]);
            retire(&mut self.spare, &mut self.paragraphs, s);
        }
    }

    /// The key of the cache entry for a paragraph, with its unwrapped layout, made if it's new.
    fn shaped_entry(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> u64 {
        let bits = line_height.map(f32::to_bits);
        let key = shaped_key(text, runs, bits);
        if let Some(&i) = self.shaped.get(&key)
            && self.entries[i as usize].is(text, runs, bits)
        {
            self.entries[i as usize].used = true;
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
        match self.shaped.get(&key) {
            // Another paragraph with the same key: this one takes its place.
            Some(&i) => {
                let old = std::mem::replace(&mut self.entries[i as usize], s);
                retire(&mut self.spare, &mut self.paragraphs, old);
            }
            None => {
                let i = match self.free_entries.pop() {
                    Some(i) => {
                        self.entries[i as usize] = s;
                        i
                    }
                    None => {
                        self.entries.push(s);
                        self.entries.len() as u32 - 1
                    }
                };
                self.shaped.insert(key, i);
            }
        }
        key
    }

    /// Makes room in the cache for `paragraphs` more, so a first layout of many doesn't grow it over and over.
    pub fn reserve(&mut self, paragraphs: usize) {
        self.shaped.reserve(paragraphs);
        self.entries.reserve(paragraphs.saturating_sub(self.free_entries.len()));
    }

    /// Forgets the paragraphs not laid out (or measured) since the last call, unless their unwrapped layout is
    /// still held (by a caller that keeps it, see [`TextEngine::unwrapped`]). A host that lays out every
    /// paragraph each pass calls this after one, so the cache holds what's on the page.
    pub fn trim(&mut self) {
        let (spare, paragraphs) = (&mut self.spare, &mut self.paragraphs);
        let (entries, free) = (&mut self.entries, &mut self.free_entries);
        self.shaped.retain(|_, &mut i| {
            let s = &mut entries[i as usize];
            let used = std::mem::take(&mut s.used);
            let held = s.unwrapped.as_ref().is_some_and(|p| Arc::strong_count(p) > 1);
            if !used && !held {
                retire(spare, paragraphs, std::mem::take(s));
                free.push(i);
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

        let line_spacing = line_spacing(&self.fonts[runs[0].font.0 as usize], runs[0].size, params.line_height);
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
        // Characters no font in the lists has come out as glyph 0: with installed fonts, laid out again with the
        // platform's fallback fonts that have them after the built-in.
        let extra = if self.system_fonts && self.laid.glyphs.iter().any(|g| g.glyph == 0) {
            self.fallbacks_for(text, &ids)
        } else {
            Vec::new()
        };
        if !extra.is_empty() {
            let fonts = &self.fonts;
            let lists: Vec<Vec<&ShapingFont>> = ids
                .iter()
                .map(|&f| {
                    let mut list = vec![&fonts[f.0 as usize]];
                    if f != fallback {
                        list.push(&fonts[fallback.0 as usize]);
                    }
                    list.extend(extra.iter().map(|e| &fonts[e.0 as usize]));
                    list
                })
                .collect();
            let lists: Vec<&[&ShapingFont]> = lists.iter().map(Vec::as_slice).collect();
            paragraph::layout_into(&mut self.shaper, text, &spans, &lists, &style, has, &mut self.laid);
        }
        // A glyph's font by its span's list and its place in it: the run's font, the built-in unless that's the
        // run's font, then the fallbacks.
        let pick = |k: usize, i: usize| {
            let builtin_at = usize::from(ids[k] != fallback);
            match i {
                0 => ids[k],
                i if i <= builtin_at => fallback,
                i => extra[i - 1 - builtin_at],
            }
        };
        let rtl = fill_paragraph(&self.laid, pick, out);
        (self.ids, self.spans) = (ids, spans);
        rtl
    }

    /// Lays `text`, all in `run`, out on one line into `out` through [`paragraph::ascii_line`], as
    /// [`TextEngine::layout_uncached_into`] would with no width. Returns false, with `out`'s lines as they were,
    /// when the text takes the general way.
    fn ascii_line(&mut self, text: &str, run: &TextRun, line_height: Option<f32>, out: &mut Paragraph) -> bool {
        ascii_line(&self.fonts, &mut self.shaper, text, run, line_height, out)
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
        if !text.contains(WORD_BREAKS)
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
        // Right to left: every breakable space becomes a line break of the same byte length (a zero-width space a
        // line separator), so the runs still fit, and the widest resulting line is the widest word. No-break
        // spaces stay.
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        words.extend(text.chars().map(|c| match c {
            ' ' | '\t' => '\n',
            '\u{200b}' => '\u{2028}',
            c => c,
        }));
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
        self.glyphs.outline(font, glyph)
    }

    /// Every font instance loaded so far, in [`FontId`] order, as outlines need them. Fonts are only ever added:
    /// a [`Glyphs`] on another thread (a renderer's) keeps in step by adding the ones after those it has.
    pub fn glyph_fonts(&self) -> &[GlyphFont] {
        self.glyphs.fonts()
    }

    /// A [`Glyphs`] with every font loaded so far, for a renderer on another thread.
    pub fn glyphs(&self) -> Glyphs {
        let mut g = Glyphs::new();
        g.add_fonts(self.glyph_fonts());
        g
    }
}

impl GlyphSource for TextEngine {
    fn outline(&mut self, font: FontId, glyph: u32) -> Outline {
        self.glyphs.outline(font, glyph)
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

    /// A paragraph said to be in one font, size and style is, however it was laid out.
    #[test]
    fn paragraphs_said_to_be_one_style_are() {
        let mut e = TextEngine::new();
        let texts = ["12.34", "Hello wide world", "Two\nlines", "caf\u{e9} na\u{ef}ve", ""];
        let mut said = 0;
        // Twice: the built-in font is made the first time the general way lays out with it.
        for text in texts.iter().chain(&texts) {
            let runs = run(&mut e, text, 16.0);
            let mut two = run(&mut e, text, 16.0);
            two.extend(run(&mut e, text, 20.0));
            let half = text.len() / 2;
            (two[0].range, two[1].range) = (0..half, half..text.len());
            for (runs, width) in [(&runs, None), (&runs, Some(40.0)), (&two, None)] {
                let params = ParagraphParams { width, ..unwrapped() };
                for p in [e.layout(text, runs, &params), e.layout_uncached(text, runs, &params).0] {
                    if p.one_style && !text.is_empty() {
                        said += 1;
                        let first = &p.glyphs[0];
                        assert!(
                            p.glyphs
                                .iter()
                                .all(|g| (g.font, g.size, g.style) == (first.font, first.size, first.style)),
                            "{text:?}"
                        );
                    }
                }
            }
        }
        assert!(said > 0, "plain ASCII on one line is one style");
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
            "Zero\u{200b}width\u{200b}spaces\u{200b}break words",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd}\u{200b}\u{5e2}\u{5d5}\u{5dc}\u{5dd} \u{5d5}\u{5e2}\u{5d5}\u{5d3}",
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
            // Lines start at the text's start, after a break, or after a space, tab or zero-width space.
            let whole = |p: &Paragraph| {
                p.lines.iter().all(|l| {
                    let before = text[..l.range.start].chars().next_back();
                    matches!(before, None | Some(' ' | '\t' | '\n' | '\u{200b}'))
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

    /// An engine that looks for installed fonts among the built-in fonts' files, copied to a directory, and the
    /// name their files give their family.
    fn with_inter_installed() -> (TextEngine, String) {
        static FONTS: OnceLock<(system::Fonts, String)> = OnceLock::new();
        let (fonts, name) = FONTS.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("sprig-installed-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Inter.ttf"), INTER).unwrap();
            std::fs::write(dir.join("Inter-Italic.ttf"), INTER_ITALIC).unwrap();
            // Left for the engines to read the files from when they're used.
            let fonts = system::Fonts::scan(std::slice::from_ref(&dir));
            let name = system::describe(&mut &INTER[..])[0].1[0].clone();
            (fonts, name)
        });
        let mut e = TextEngine::new();
        e.installed = Some(fonts);
        (e, name.clone())
    }

    #[test]
    fn finds_installed_families_only_when_asked() {
        let (mut e, name) = with_inter_installed();
        assert_ne!(
            name, "inter",
            "the file's family must differ from the built-in's for this test"
        );
        let builtin = e.choose(&[Arc::from("inter")], 400, false);
        let families = [Arc::from(name.to_uppercase().as_str()), Arc::from("serif")];
        // Off, the family isn't found and `serif` stands for the built-in.
        assert_eq!(e.choose(&families, 400, false), builtin);
        e.set_system_fonts(true);
        let upright = e.choose(&families, 400, false);
        let italic = e.choose(&families, 400, true);
        assert_ne!(upright.font, builtin.font, "the installed face, not the built-in");
        assert!(!italic.synthetic_italic, "the installed italic face");
        assert_ne!(italic.font, upright.font);
        // Text in it lays out with its glyphs.
        let text = "Installed";
        let runs = [TextRun {
            range: 0..text.len(),
            font: upright.font,
            size: 16.0,
            style: 0,
            letter_spacing: 0.0,
        }];
        let p = e.layout(text, &runs, &unwrapped());
        assert!(p.glyphs.iter().all(|g| g.font == upright.font && g.glyph != 0));
        // A list with nothing installed falls back to the built-in, and a family added by the host comes first.
        assert_eq!(e.choose(&[Arc::from("no such font")], 400, false), builtin);
        e.add_face(&name, INTER.to_vec(), FaceInfo::default()).unwrap();
        let added = e.choose(&families, 400, false);
        assert_ne!(added.font, upright.font);
        // Off again, installed faces aren't chosen.
        e.set_system_fonts(false);
        assert_eq!(e.choose(&families, 400, false), added);
        assert!(
            e.choose(&families, 400, true).synthetic_italic,
            "the installed italic isn't chosen"
        );
    }

    /// On the machine's own fonts: characters the built-in lacks come from an installed fallback font, when one
    /// has them (CI's Windows and Linux runners have CJK fonts; a machine without any skips the check).
    #[test]
    fn draws_what_the_built_in_lacks_from_installed_fonts() {
        let mut e = TextEngine::new();
        let text = "Sprig \u{4e2d}\u{6587} \u{2603}";
        let runs = run(&mut e, text, 16.0);
        let off = e.layout(text, &runs, &unwrapped());
        assert!(off.glyphs.iter().any(|g| g.glyph == 0), "the built-in lacks CJK");
        e.set_system_fonts(true);
        let runs = run(&mut e, text, 16.0);
        let on = e.layout(text, &runs, &unwrapped());
        let latin = on.glyphs[0];
        assert_ne!(latin.glyph, 0);
        let han = on.glyphs.iter().find(|g| g.cluster == 6).unwrap();
        if han.glyph == 0 {
            eprintln!("no installed fallback font has U+4E2D; not checked");
            return;
        }
        assert_ne!(han.font, runs[0].font);
        assert_ne!(han.font, e.instance(e.builtin, 400));
        // The fallback's glyph outlines like any other.
        assert!(!e.outline(han.font, han.glyph).is_empty());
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

    /// Glyphs of the engine's fonts, on another thread, outline what the engine outlines: at every weight (a
    /// variable font's instances), and for fonts added after they were made, once passed on.
    #[test]
    fn glyphs_outline_what_the_engine_does() {
        let mut e = TextEngine::new();
        let text = "Wave";
        let runs = run(&mut e, text, 16.0);
        let regular = e.layout(text, &runs, &unwrapped()).glyphs.clone();
        let mut glyphs = e.glyphs();
        let heavy_font = e.instance(e.builtin, 900);
        assert_eq!(
            glyphs.fonts().len(),
            e.glyph_fonts().len() - 1,
            "the new weight isn't among them yet"
        );
        glyphs.add_fonts(&e.glyph_fonts()[glyphs.fonts().len()..]);
        let want: Vec<Outline> = regular
            .iter()
            .flat_map(|g| [e.outline(g.font, g.glyph), e.outline(heavy_font, g.glyph)])
            .collect();
        let got: Vec<Outline> = std::thread::spawn(move || {
            regular
                .iter()
                .flat_map(|g| [glyphs.outline(g.font, g.glyph), glyphs.outline(heavy_font, g.glyph)])
                .collect()
        })
        .join()
        .unwrap();
        assert_eq!(got, want);
        assert_ne!(want[0], want[1], "the weights differ");
    }
}
