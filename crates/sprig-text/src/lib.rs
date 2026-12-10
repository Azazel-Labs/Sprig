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

pub use glyphux_gpu::paragraph::Band;
use glyphux_gpu::paragraph::{self, ParagraphStyle, Paragraphs, Span};
use glyphux_gpu::text::Align;
use glyphux_gpu::{Shaper, ShapingFont};

mod field;
mod fonts;
mod glyphs;
mod shaping;
mod system;

pub use field::{
    FIELD_EM, FIELD_FROM, FIELD_RANGE, GlyphField, draws_from_fields, field_coverage, glyph_field, median,
};
pub use glyphs::{GlyphFont, GlyphSource, Glyphs};
pub use glyphux_gpu::paragraph::{BreakWords, INLINE_BOX, InlineBox, VerticalAlign};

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
    /// A box laid out in the line as one glyph, if the run is one: its text is one U+FFFC, and it's laid out as a
    /// glyph of id [`INLINE_BOX`] (CSS `inline-block`). Boxed: few runs are one, and the rest stay small.
    pub inline_box: Option<Box<InlineBox>>,
    /// Where the run sits up and down in its line (CSS `vertical-align`).
    pub vertical_align: VerticalAlign,
    /// Pixels before its first character and after its last, in logical order: the margins, borders and padding
    /// of the inline elements it starts and ends (CSS's inline-start and inline-end edges). Lines break as if they
    /// were glyphs.
    pub edges: [f32; 2],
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
    /// Where a word too wide for its line may break when wrapping (CSS `overflow-wrap` and `word-break`).
    pub break_words: BreakWords,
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
    /// How far in from the paragraph's left and right edges the room the line is set in starts: 0 unless floats
    /// beside it narrow it (see [`TextEngine::layout_around`]).
    pub inset: [f32; 2],
}

impl Line {
    /// How far aligning the line in `width` moves its glyphs: what [`TextEngine::layout_unaligned`] leaves to
    /// add to their x.
    pub fn shift(&self, width: f32, align: TextAlign) -> f32 {
        // The same sums the line breaker makes, so the glyphs land on the same pixels.
        let [left, right] = self.inset;
        let x = match align {
            TextAlign::Start => return 0.0,
            TextAlign::End => width - right - self.width,
            TextAlign::Center => left + 0.5 * (width - left - right - self.width),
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
        inset: [0.0; 2],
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
        inset: l.inset,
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
        if run.range != (0..text.len()) || run.vertical_align != VerticalAlign::default() || run.edges != [0.0; 2] {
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
            inline_box: None,
            vertical_align: run.vertical_align,
            edges: run.edges,
        }];
        let pair = [font, builtin];
        let list = &pair[..if run.font == self.fallback { 1 } else { 2 }];
        let style = ParagraphStyle {
            width: None,
            wrap: false,
            break_words: BreakWords::Overflowing,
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
    /// What [`TextEngine::layout_around`] sets lines beside while it lays out.
    bands: Vec<Band>,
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
///
/// There's one for every paragraph laid out, so it's kept small (120 bytes): its line height and min-content width
/// are kept with sentinels rather than as `Option`s, and its wrapped layouts, which most paragraphs never have,
/// behind a pointer.
struct Shaped {
    text: SmallString,
    runs: Few<TextRun>,
    /// Its line height as [`line_bits`] has it.
    line_height: u32,
    /// Laid out unwrapped and start-aligned. `None` if it has right-to-left lines, whose glyphs move with the
    /// box's width even when start-aligned: those are always laid out afresh.
    unwrapped: Option<Arc<Paragraph>>,
    /// Its min-content width once worked out, NaN before.
    min_content: f32,
    /// Start-aligned layouts at widths it wraps at (as bits), the most recent last.
    wrapped: Option<Box<Wrapped>>,
    /// Laid out since the last [`TextEngine::trim`].
    used: bool,
}

impl Default for Shaped {
    fn default() -> Shaped {
        Shaped {
            text: SmallString::new(),
            runs: Few::default(),
            line_height: NO_LINE_HEIGHT,
            unwrapped: None,
            min_content: f32::NAN,
            wrapped: None,
            used: false,
        }
    }
}

impl Shaped {
    fn is(&self, text: &str, runs: &[TextRun], line_height: u32) -> bool {
        self.line_height == line_height && self.text == *text && *self.runs == *runs
    }

    /// Its wrapped layouts.
    fn wrapped(&self) -> &[(u64, Arc<Paragraph>)] {
        self.wrapped.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Its wrapped layouts, to change.
    fn wrapped_mut(&mut self) -> &mut Wrapped {
        self.wrapped.get_or_insert_default()
    }
}

/// A paragraph's start-aligned layouts at widths it wraps at (as bits), the most recent last.
type Wrapped = Vec<(u64, Arc<Paragraph>)>;

/// [`Shaped::line_height`] for no line height.
const NO_LINE_HEIGHT: u32 = u32::MAX;

/// A line height as a cache key has it: its bits, every NaN alike (so none is [`NO_LINE_HEIGHT`]), or
/// [`NO_LINE_HEIGHT`] for none.
fn line_bits(line_height: Option<f32>) -> u32 {
    match line_height {
        None => NO_LINE_HEIGHT,
        Some(h) if h.is_nan() => f32::NAN.to_bits(),
        Some(h) => h.to_bits(),
    }
}

const _: () = assert!(size_of::<usize>() != 8 || size_of::<Shaped>() == 120);

fn shaped_key(text: &str, runs: &[TextRun], line_height: u32) -> u64 {
    let mut h = FastHasher::default();
    text.hash(&mut h);
    line_height.hash(&mut h);
    for r in runs {
        r.range.hash(&mut h);
        r.font.hash(&mut h);
        r.size.to_bits().hash(&mut h);
        r.style.hash(&mut h);
        r.letter_spacing.to_bits().hash(&mut h);
        if let Some(b) = &r.inline_box {
            [b.width, b.ascent, b.descent].map(f32::to_bits).hash(&mut h);
        }
        r.edges.map(f32::to_bits).hash(&mut h);
        match r.vertical_align {
            VerticalAlign::Raise(by) => by.to_bits().hash(&mut h),
            VerticalAlign::Top => 1u8.hash(&mut h),
            VerticalAlign::Bottom => 2u8.hash(&mut h),
        }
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
    if let Some(wrapped) = s.wrapped.as_deref_mut() {
        let room = PARAGRAPHS_KEPT.saturating_sub(paragraphs.len()).min(wrapped.len());
        paragraphs.extend(wrapped.drain(..room).map(|(_, p)| p));
    }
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

/// The widest cluster (a character with its marks, or a ligature) on any line of `p`, laid out unwrapped from
/// `text`, spaces aside: the min-content width of text whose words may break anywhere.
pub fn widest_cluster(text: &str, p: &Paragraph) -> f32 {
    let bytes = text.as_bytes();
    let mut widest = 0.0f32;
    for line in &p.lines {
        let (mut at, mut width) = (u32::MAX, 0.0f32);
        for g in &p.glyphs[line.glyphs.clone()] {
            if g.cluster != at {
                widest = widest.max(width);
                (at, width) = (g.cluster, 0.0);
            }
            if !matches!(bytes.get(g.cluster as usize), Some(b' ' | b'\t')) {
                width += g.advance;
            }
        }
        widest = widest.max(width);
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
            bands: Vec::new(),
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
}

#[cfg(test)]
mod tests;
