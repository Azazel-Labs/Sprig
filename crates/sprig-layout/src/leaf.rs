//! Leaves: boxes of text or replaced content, measured for the box layout.

use super::*;
use sprig_text::Band;

/// What a sprig-flow node stands for. Leaves are counted in `u32`s, which keeps it to 16 bytes.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Document,
    Element(NodeId),
    /// An anonymous text leaf.
    Text(u32),
    /// A block element whose content is one text leaf, laid out as that leaf (sprig-flow measures it directly,
    /// inside the element's padding and border) instead of as a block holding it. Also a flex row whose only
    /// item would be that text (a button's label, say): see [`Place`].
    TextBox(NodeId, u32),
}

/// Where the text of a flex row with no other items goes in its content box, which is where flex layout would
/// put it as the row's one item: shrunk to fit, but not below its min-content width, then aligned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    /// How much of the free width goes before the text (`justify-content`).
    pub(crate) justify: f32,
    /// How much of the free height goes above it (`align-items`), or `None` to stretch it.
    pub(crate) align: Option<f32>,
}

/// How a flex container places a lone text item, when it's a row that a [`Place`] describes.
pub(crate) fn flex_place(style: &ComputedStyle) -> Option<Place> {
    if style.display.inner() != Display::Flex
        || style.flex_direction != FlexDirection::Row
        || style.flex_wrap != FlexWrap::NoWrap
    {
        return None;
    }
    // A safe alignment falls back to the start when the text overflows: left to flex layout.
    let safe = |a: Option<AlignSafety>| a == Some(AlignSafety::Safe);
    if safe(style.justify_content.map(|a| a.safety)) || safe(style.align_items.map(|a| a.safety)) {
        return None;
    }
    let justify = match style.justify_content.map(|a| a.keyword) {
        None | Some(ContentAlign::Start | ContentAlign::FlexStart | ContentAlign::Stretch) => 0.0,
        Some(ContentAlign::Center) => 0.5,
        Some(ContentAlign::End | ContentAlign::FlexEnd) => 1.0,
        Some(ContentAlign::SpaceBetween | ContentAlign::SpaceAround | ContentAlign::SpaceEvenly) => return None,
    };
    // A right-to-left row starts at its right edge.
    let justify = match style.direction {
        TextDirection::Ltr => justify,
        TextDirection::Rtl => 1.0 - justify,
    };
    let align = match style.align_items.map(|a| a.keyword) {
        None | Some(ItemAlign::Stretch) => None,
        // The block axis has no direction of its own, so the self- keywords match the plain ones there.
        Some(ItemAlign::Start | ItemAlign::SelfStart | ItemAlign::FlexStart) => Some(0.0),
        Some(ItemAlign::Center) => Some(0.5),
        Some(ItemAlign::End | ItemAlign::SelfEnd | ItemAlign::FlexEnd) => Some(1.0),
        Some(ItemAlign::Baseline) => return None,
    };
    Some(Place { justify, align })
}

/// A text leaf, kept between passes.
pub(crate) struct Leaf {
    pub(crate) owner: NodeId,
    /// Its sprig-flow node: its own, or its owner's when the owner is a [`Kind::TextBox`].
    pub(crate) node: sprig_flow::NodeId,
    /// The first and last of the inline-level children of `owner` it was made from (see [`Builder::run_nodes`]).
    pub(crate) run: (NodeId, NodeId),
    pub(crate) content: Arc<InlineText>,
    /// Whether the lane left it without its content, which is in its layout (see [`Lane`]).
    pub(crate) stale: bool,
    pub(crate) wrap: bool,
    pub(crate) words: Words,
    pub(crate) align: sprig_text::TextAlign,
    pub(crate) line_height: f32,
    pub(crate) min_content: Option<f32>,
    /// Its paragraph laid out unwrapped, with its key in the engine's cache (`None` when made afresh), once
    /// asked (see [`TextEngine::unwrapped`]): what it measures and lays out as wherever it fits unbroken, without
    /// asking the engine again. `Some(None)` when the engine has none to give.
    pub(crate) unwrapped: Option<Option<(Option<u64>, Arc<Paragraph>)>>,
    /// Whether its content changed since the tree was built: text that changes lays out afresh, out of the
    /// engine's cache (see [`TextEngine::unwrapped_fresh`]).
    pub(crate) fresh: bool,
    /// Whether it asked the engine's cache since it took its content, so has something there to forget.
    pub(crate) cached: bool,
    /// Its last two unwrapped paragraphs, newest first, to lay the next out in once nothing else holds them.
    pub(crate) retired: [Option<Arc<Paragraph>>; 2],
    /// Recent measurements: wrap width to size.
    pub(crate) cache: Measures,
    /// Set when the leaf is a flex row's lone item, laid out as the row.
    pub(crate) place: Option<Place>,
    /// Where the last pass put its text.
    pub(crate) walked: Walked,
    /// Where in its layout's texts its text was last read out (even placed by its own widths), or [`NO_TEXT`].
    pub(crate) read: u32,
    /// Whether its nodes were removed (see [`Built::splice`]): nothing reaches it.
    pub(crate) dead: bool,
    /// Where floats beside it narrow its lines, as the last pass laid it out: then it's laid out afresh, past
    /// what's kept of it, each time.
    pub(crate) bands: Option<Arc<[Band]>>,
}

/// Where a pass put a leaf's text: at `index` in its texts, laid out in `rect`. [`Walked::NONE`] for text placed by
/// its own widths, such as a flex row's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walked {
    /// [`NO_TEXT`] for none, which takes less room than an enum's tag.
    index: u32,
    rect: Rect,
}

impl Walked {
    pub(crate) const NONE: Walked = Walked {
        index: NO_TEXT,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        },
    };

    pub(crate) fn text(index: u32, rect: Rect) -> Walked {
        debug_assert!(index != NO_TEXT);
        Walked { index, rect }
    }

    /// Where its text is in the texts, and the rect it was laid out in, if a pass put it there.
    #[inline]
    pub(crate) fn get(self) -> Option<(u32, Rect)> {
        (self.index != NO_TEXT).then_some((self.index, self.rect))
    }
}

/// A leaf's last few measurements: the width it wrapped at (as bits, [`UNWRAPPED`] for none, [`EMPTY`] for a slot
/// not filled) to its size, 12 bytes each rather than an `Option` pair's 16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Measures {
    entries: [(u32, f32, f32); 4],
    /// The slot the next measurement goes in.
    next: u8,
}

/// [`Measures`]' key for a slot not filled, and for text not wrapped: bits of NaNs, which no width kept has.
const EMPTY: u32 = 0x7fc0_0001;
const UNWRAPPED: u32 = 0x7fc0_0002;

impl Measures {
    pub(crate) const NONE: Measures = Measures {
        entries: [(EMPTY, 0.0, 0.0); 4],
        next: 0,
    };

    /// The key of a measurement wrapped at `limit`, or `None` for a width that's NaN, which isn't kept.
    fn key(limit: Option<f32>) -> Option<u32> {
        match limit {
            None => Some(UNWRAPPED),
            Some(l) if l.is_nan() => None,
            Some(l) => Some(l.to_bits()),
        }
    }

    /// The size measured wrapped at `limit`, if it's kept.
    #[inline]
    pub(crate) fn get(&self, limit: Option<f32>) -> Option<(f32, f32)> {
        let key = Self::key(limit)?;
        self.entries.iter().find(|e| e.0 == key).map(|e| (e.1, e.2))
    }

    /// Keeps a size measured wrapped at `limit`, in place of the oldest.
    pub(crate) fn put(&mut self, limit: Option<f32>, width: f32, height: f32) {
        if let Some(key) = Self::key(limit) {
            self.entries[usize::from(self.next)] = (key, width, height);
            self.next = (self.next + 1) % 4;
        }
    }
}

/// [`Leaf::read`] for a leaf whose text wasn't read out.
pub(crate) const NO_TEXT: u32 = u32::MAX;

/// How many replaced leaf contents a layout keeps to fill again.
pub(crate) const SPARE_TEXTS: usize = 4096;

/// How a text's words break, from its `overflow-wrap` and `word-break`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Words {
    /// Where a word too wide for its line breaks, as the lines are broken.
    pub(crate) breaks: sprig_text::BreakWords,
    /// Whether its min-content width is its widest cluster rather than its widest word: when its words may break
    /// anywhere (`overflow-wrap: anywhere`, `word-break: break-all` or `break-word`).
    pub(crate) clusters: bool,
}

impl Words {
    pub(crate) fn of(style: &ComputedStyle) -> Words {
        use sprig_text::BreakWords;
        let (breaks, clusters) = match (style.word_break, style.overflow_wrap) {
            (WordBreak::BreakAll, _) => (BreakWords::Anywhere, true),
            (WordBreak::BreakWord, _) | (_, OverflowWrap::Anywhere) => (BreakWords::Overflowing, true),
            (_, OverflowWrap::BreakWord) => (BreakWords::Overflowing, false),
            _ => (BreakWords::Never, false),
        };
        Words { breaks, clusters }
    }
}

/// A text leaf's settings, before it has a sprig-flow node.
pub(crate) struct LeafContent {
    pub(crate) content: Arc<InlineText>,
    pub(crate) wrap: bool,
    pub(crate) words: Words,
    pub(crate) align: sprig_text::TextAlign,
    pub(crate) line_height: f32,
}

impl Leaf {
    pub(crate) fn params(&self, width: Option<f32>, align: sprig_text::TextAlign) -> ParagraphParams {
        ParagraphParams {
            width,
            wrap: self.wrap && width.is_some(),
            break_words: self.words.breaks,
            align,
            line_height: Some(self.line_height),
        }
    }

    /// Its paragraph laid out in `rect`, and the alignment still to apply to its lines (see
    /// [`TextLayout::shift`]).
    pub(crate) fn paragraph(&mut self, engine: &mut TextEngine, rect: Rect) -> (Arc<Paragraph>, sprig_text::TextAlign) {
        let width = rect.w + 1e-3;
        if let Some(bands) = &self.bands {
            let params = self.params(Some(width), self.align);
            let p = engine.layout_around(&self.content.text, &self.content.runs, &params, bands);
            return (p, sprig_text::TextAlign::Start);
        }
        if let Some(p) = self.fitting(engine, Some(width)) {
            return (p.clone(), self.align);
        }
        let params = self.params(Some(width), self.align);
        self.cached = true;
        engine.layout_unaligned(&self.content.text, &self.content.runs, &params)
    }

    /// Its unwrapped paragraph, if that's how it's laid out at `limit` (or unwrapped): when it doesn't wrap, or
    /// fits unbroken, as [`TextEngine`] has it.
    pub(crate) fn fitting(&mut self, engine: &mut TextEngine, limit: Option<f32>) -> Option<&Arc<Paragraph>> {
        // Beside floats, its lines are wherever they leave room: never the unwrapped ones as they are.
        if self.bands.is_some() && self.wrap && limit.is_some() {
            return None;
        }
        if self.unwrapped.is_none() {
            let (text, runs, line_height) = (&self.content.text, &self.content.runs, Some(self.line_height));
            self.unwrapped = Some(if self.fresh {
                let free = |p: &Option<Arc<Paragraph>>| {
                    p.as_ref()
                        .is_some_and(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0)
                };
                let reuse = self.retired.iter_mut().find(|p| free(p)).and_then(Option::take);
                engine
                    .unwrapped_fresh(text, runs, line_height, reuse)
                    .map(|p| (None, p))
            } else {
                self.cached = true;
                engine.unwrapped(text, runs, line_height).map(|(key, p)| (Some(key), p))
            });
        }
        let p = &self.unwrapped.as_ref()?.as_ref()?.1;
        let fits = !self.wrap || limit.is_none_or(|l| sprig_text::fits_unbroken(l, p.content_width));
        fits.then_some(p)
    }

    /// Lets the engine forget its paragraph: it's laid out no more (unless another leaf has it). A flex row's
    /// text was measured from the cache as the row was laid out (see [`Walk::flex_text`]).
    pub(crate) fn forget(&self, engine: &mut TextEngine) {
        match &self.unwrapped {
            Some(Some((Some(key), p))) => engine.forget_unwrapped(*key, p),
            _ if self.fresh && !self.cached && self.place.is_none() => {}
            _ => engine.forget(&self.content.text, &self.content.runs, Some(self.line_height)),
        }
    }

    /// Takes new content, dropping what was measured of the old.
    /// Takes new content, keeping the old in `spare` to fill again.
    pub(crate) fn set(&mut self, c: LeafContent, spare: &mut VecDeque<Arc<InlineText>>) {
        let old = std::mem::replace(&mut self.content, c.content);
        if spare.len() < SPARE_TEXTS {
            spare.push_back(old);
        }
        self.wrap = c.wrap;
        self.words = c.words;
        self.align = c.align;
        self.line_height = c.line_height;
        self.min_content = None;
        if let Some(Some((_, p))) = self.unwrapped.take() {
            self.retired.rotate_right(1);
            self.retired[0] = Some(p);
        }
        self.fresh = true;
        self.cached = false;
        self.cache = Measures::NONE;
    }

    /// Takes the sizes of the inline boxes in its text, in the text's order, dropping what was measured if they
    /// changed.
    pub(crate) fn set_boxes(&mut self, boxes: &[sprig_text::InlineBox]) {
        let now = self.content.runs.iter().filter_map(|r| r.inline_box.as_deref());
        if now.eq(boxes.iter()) {
            return;
        }
        let c = Arc::make_mut(&mut self.content);
        let mut sizes = boxes.iter();
        for b in c.runs.iter_mut().filter_map(|r| r.inline_box.as_deref_mut()) {
            if let Some(&size) = sizes.next() {
                *b = size;
            }
        }
        // Laid out afresh at each new size, as new text is (see `Leaf::fitting`), rather than kept in the cache.
        self.min_content = None;
        self.unwrapped = None;
        self.fresh = true;
        self.cache = Measures::NONE;
    }

    /// Where its text laid out `width` wide puts its inline boxes: each one's left edge and baseline from the top
    /// left of the text, in the text's order (a right-to-left line has them in the other).
    pub(crate) fn places(&mut self, engine: &mut TextEngine, width: f32, out: &mut Vec<sprig_flow::Point<f32>>) {
        let (p, align) = self.paragraph(engine, Rect::new(0.0, 0.0, width, 0.0));
        let mut found = Vec::new();
        for line in &p.lines {
            let shift = line.shift(width + 1e-3, align);
            for g in &p.glyphs[line.glyphs.clone()] {
                if g.glyph == sprig_text::INLINE_BOX {
                    found.push((g.cluster, sprig_flow::Point { x: g.x + shift, y: g.y }));
                }
            }
        }
        found.sort_unstable_by_key(|f| f.0);
        out.extend(found.iter().map(|f| f.1));
    }

    /// The first and last baselines of its text laid out `width` wide, from its top; `None` with no lines.
    pub(crate) fn baselines(&mut self, engine: &mut TextEngine, width: f32) -> Option<(f32, f32)> {
        let (p, _) = self.paragraph(engine, Rect::new(0.0, 0.0, width, 0.0));
        Some((p.lines.first()?.baseline, p.lines.last()?.baseline))
    }

    /// Its size given `known` and `avail`. Only the width when `width_only` (a width sprig-flow asks for alone): at a
    /// min-content width, its widest word, without wrapping it there for a height nobody reads.
    pub(crate) fn measure(
        &mut self,
        engine: &mut TextEngine,
        known: sprig_flow::Size<Option<f32>>,
        avail: sprig_flow::Size<AvailableSpace>,
        width_only: bool,
        bands: &[Band],
    ) -> sprig_flow::Size<f32> {
        if let (Some(width), Some(height)) = (known.width, known.height) {
            return sprig_flow::Size { width, height };
        }
        // Beside floats, its lines are as the room they leave has them, laid out afresh.
        if !bands.is_empty()
            && self.wrap
            && !width_only
            && let (Some(w), _) | (None, AvailableSpace::Definite(w)) = (known.width, avail.width)
        {
            let params = self.params(Some(w), self.align);
            let (_, height) = engine.measure_around(&self.content.text, &self.content.runs, &params, bands);
            return sprig_flow::Size {
                width: known.width.unwrap_or(w),
                height: known.height.unwrap_or(height),
            };
        }
        // A flex row's lone item is as wide as flex layout makes it, which is the row's width when it shrinks to fit
        // (as CSS fit-content is), not its widest line's.
        if self.wrap
            && self.place.is_some()
            && let (Some(w), _) | (None, AvailableSpace::Definite(w)) = (known.width, avail.width)
        {
            let width = self.flex_width(engine, w);
            let height = self.measured(engine, Some(width)).1;
            return sprig_flow::Size {
                width: known.width.unwrap_or(width),
                height: known.height.unwrap_or(height),
            };
        }
        let limit = if !self.wrap {
            None
        } else {
            match (known.width, avail.width) {
                (Some(w), _) | (None, AvailableSpace::Definite(w)) => Some(w),
                (None, AvailableSpace::MinContent) => {
                    let w = self.min_content(engine);
                    if width_only {
                        return sprig_flow::Size {
                            width: w,
                            height: known.height.unwrap_or(0.0),
                        };
                    }
                    Some(w)
                }
                (None, AvailableSpace::MaxContent) => None,
            }
        };
        let (w, h) = self.measured(engine, limit);
        sprig_flow::Size {
            width: known.width.unwrap_or(w),
            height: known.height.unwrap_or(h),
        }
    }

    /// How wide the text is as the lone item of a flex row `width` wide: its max-content width, shrunk to the
    /// row but not past its min-content width.
    pub(crate) fn flex_width(&mut self, engine: &mut TextEngine, width: f32) -> f32 {
        let max = self.measured(engine, None).0;
        width.max(self.min_content(engine)).min(max)
    }

    /// The size of the text wrapped at `limit` (or not wrapped), remembering the last few.
    pub(crate) fn measured(&mut self, engine: &mut TextEngine, limit: Option<f32>) -> (f32, f32) {
        if let Some(p) = self.fitting(engine, limit) {
            return (limit.map_or(p.content_width, |l| p.content_width.min(l)), p.height);
        }
        match self.cache.get(limit) {
            Some(size) => size,
            None => {
                self.cached = true;
                let (content_width, height) = engine.measure(
                    &self.content.text,
                    &self.content.runs,
                    &self.params(limit, sprig_text::TextAlign::Start),
                );
                let w = limit.map_or(content_width, |l| content_width.min(l));
                self.cache.put(limit, w, height);
                (w, height)
            }
        }
    }

    pub(crate) fn min_content(&mut self, engine: &mut TextEngine) -> f32 {
        if let Some(w) = self.min_content {
            return w;
        }
        // Its widest word, as its unwrapped paragraph has it: one word is as wide as the whole text.
        if self.fitting(engine, None).is_some()
            && let Some(Some((_, p))) = &self.unwrapped
        {
            let text = &self.content.text;
            let w = if self.words.clusters {
                sprig_text::widest_cluster(text, p)
            } else if text.contains(sprig_text::WORD_BREAKS) {
                sprig_text::widest_word(text, p)
            } else {
                p.content_width
            };
            self.min_content = Some(w);
            return w;
        }
        self.cached = true;
        let w = min_content_width(engine, &self.content, self.line_height, self.words);
        self.min_content = Some(w);
        w
    }
}

/// The min-content width of `content`, worked out afresh: its widest word, or with `words.clusters` its widest
/// cluster, which is as wide as its lines are at no width when they break anywhere.
pub(crate) fn min_content_width(engine: &mut TextEngine, content: &InlineText, line_height: f32, words: Words) -> f32 {
    if !words.clusters {
        return engine.min_content_width(&content.text, &content.runs, Some(line_height));
    }
    let params = ParagraphParams {
        width: Some(0.0),
        wrap: true,
        break_words: sprig_text::BreakWords::Anywhere,
        align: sprig_text::TextAlign::Start,
        line_height: Some(line_height),
    };
    engine.measure(&content.text, &content.runs, &params).0
}
