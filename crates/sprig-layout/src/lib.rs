//! Sprig's layout: computed styles and text into CSS block, flex and grid boxes with sprig-flow.
//!
//! [`layout`] builds a sprig-flow tree from the document: one node per rendered element, plus one anonymous leaf
//! for each run of inline content (text and inline elements). A leaf is measured by shaping its text with
//! the [`TextEngine`], so block, flex and grid containers size around real glyphs. The result holds every
//! box in absolute page coordinates, each text leaf's final [`Paragraph`], and the order to paint them in.
//!
//! A [`Layouter`] keeps the sprig-flow tree and text leaves between passes. Told which elements' styles and which
//! texts changed, it updates those nodes in place, so sprig-flow re-measures only what they reach; a change it can't
//! take in place (a different `display`, a leaf appearing or going away) builds the tree again.
//!
//! Inline elements do not get boxes of their own: their text joins the surrounding leaf as styled runs, and
//! their extent is kept as an [`InlineSpan`] so backgrounds and borders can be painted line by line.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sprig_dom::{Atom, Atoms, NodeId, NodeKind, Tree};
use sprig_flow::AvailableSpace;
use sprig_jobs::{Jobs, Pool};
use sprig_style::Styles;
use sprig_style::computed::{
    AlignSafety, Aligned, BoxSizing, Clear, ComputedStyle, ContentAlign, Display, FlexDirection, FlexWrap, Float,
    FontStyle, GridAutoFlow, ItemAlign, Overflow, Position, TextAlign, TextDirection, TextTransform, WhiteSpace,
    stacks,
};
use sprig_style::values::{
    Breadth, Calc, GridAreas, GridLine, Length, LengthAuto, LengthCtx, Repeat, Root, Size, Track, TrackSize,
};
use sprig_text::{FontId, Line, Paragraph, ParagraphParams, TextEngine, TextRun};

mod boxes;
use boxes::Boxes;
pub use sprig_dom::SmallString;
pub use sprig_text::Few;

/// A rectangle in page pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[inline]
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// This rectangle shrunk by `[top, right, bottom, left]`.
    pub fn inset(self, s: [f32; 4]) -> Rect {
        Rect {
            x: self.x + s[3],
            y: self.y + s[0],
            w: (self.w - s[1] - s[3]).max(0.0),
            h: (self.h - s[0] - s[2]).max(0.0),
        }
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    #[inline]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

/// A rectangle with circular corner radii, `[top-left, top-right, bottom-right, bottom-left]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RRect {
    pub rect: Rect,
    pub radii: [f32; 4],
}

impl RRect {
    #[inline]
    pub fn new(rect: Rect, radii: [f32; 4]) -> RRect {
        RRect { rect, radii }
    }

    #[inline]
    pub fn is_rect(&self) -> bool {
        self.radii.iter().all(|&r| r <= 0.0)
    }

    /// Shrinks by `[top, right, bottom, left]`, shrinking each radius by its larger neighboring side.
    pub fn inset(&self, s: [f32; 4]) -> RRect {
        let r = self.radii;
        RRect {
            rect: self.rect.inset(s),
            radii: [
                (r[0] - s[3].max(s[0])).max(0.0),
                (r[1] - s[1].max(s[0])).max(0.0),
                (r[2] - s[1].max(s[2])).max(0.0),
                (r[3] - s[3].max(s[2])).max(0.0),
            ],
        }
    }

    /// Grows by `d` on every side (shrinks for negative `d`), keeping square corners square.
    pub fn outset(&self, d: f32) -> RRect {
        let rect = Rect::new(
            self.rect.x - d,
            self.rect.y - d,
            (self.rect.w + 2.0 * d).max(0.0),
            (self.rect.h + 2.0 * d).max(0.0),
        );
        let radii = self.radii.map(|r| if r > 0.0 { (r + d).max(0.0) } else { 0.0 });
        RRect { rect, radii }
    }

    #[inline]
    pub fn translate(&self, dx: f32, dy: f32) -> RRect {
        RRect {
            rect: Rect::new(self.rect.x + dx, self.rect.y + dy, self.rect.w, self.rect.h),
            radii: self.radii,
        }
    }
}

/// Something to paint, in order: an element's box or a text leaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Box(usize),
    Text(usize),
}

/// One element's laid-out box.
#[derive(Clone, Debug)]
pub struct BoxLayout {
    pub node: NodeId,
    /// The border box, in page coordinates.
    pub rect: Rect,
    /// Used border widths, `[top, right, bottom, left]`.
    pub border: [f32; 4],
    /// Used padding, `[top, right, bottom, left]`.
    pub padding: [f32; 4],
    /// Its children in the layout's items (see [`LayoutResult::children`]).
    pub children: Range<u32>,
}

impl BoxLayout {
    #[inline]
    pub fn padding_box(&self) -> Rect {
        self.rect.inset(self.border)
    }

    #[inline]
    pub fn content_box(&self) -> Rect {
        self.padding_box().inset(self.padding)
    }
}

/// The style of one run of a text leaf.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunStyle {
    /// The element whose computed style gives the run its color.
    pub node: NodeId,
    pub font: FontId,
    pub synthetic_italic: bool,
    pub letter_spacing: f32,
}

/// An inline element's share of a text leaf, for painting its background and borders line by line.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineSpan {
    pub node: NodeId,
    pub range: Range<usize>,
}

/// One run of inline content, shaped into lines.
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// The block, flex or grid container the text flows in.
    pub owner: NodeId,
    /// The leaf's box, in page coordinates; the paragraph's origin is its top left.
    pub rect: Rect,
    /// Its text and styles, shared with the layout that keeps them between passes (or its own, while its text
    /// keeps changing).
    pub content: Held<InlineText>,
    /// Shared with the text engine's cache (or its own, likewise), so its lines may not be aligned yet: see
    /// [`TextLayout::shift`].
    pub paragraph: Held<Paragraph>,
    /// The alignment still to apply to the paragraph's lines, and the width to align them in.
    pub align: sprig_text::TextAlign,
    pub align_width: f32,
}

/// What a [`TextLayout`] holds of its text: shared with others, or its own. Text whose characters keep changing
/// (a counter, a clock) holds its own, changed in place without counting who else holds it each time.
#[derive(Debug)]
pub enum Held<T> {
    Shared(Arc<T>),
    Own(Box<T>),
    /// Handed on to the next layout, the same text there: only where it is is kept, for [`Held::ptr_eq`] to
    /// tell the next layout's text is the same. Found only in the layout before the last pass (see
    /// [`Layouter::update`]), where reading it panics.
    Lent(usize),
}

impl<T> Held<T> {
    /// Whether it's `other`, shared.
    #[inline]
    pub fn is(&self, other: &Arc<T>) -> bool {
        matches!(self, Held::Shared(a) if Arc::ptr_eq(a, other))
    }

    /// Whether `a` and `b` are the same one (one may be [lent](Held::Lent) to the other's layout).
    #[inline]
    pub fn ptr_eq(a: &Held<T>, b: &Held<T>) -> bool {
        a.addr() == b.addr()
    }

    /// Where what it holds is (or was, lent).
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        std::ptr::without_provenance(self.addr())
    }

    /// Where what it holds is (or was, lent), as a number.
    #[inline]
    fn addr(&self) -> usize {
        match self {
            Held::Shared(a) => Arc::as_ptr(a).addr(),
            Held::Own(b) => (&raw const **b).addr(),
            Held::Lent(at) => *at,
        }
    }

    /// What it holds, unless it was [lent](Held::Lent).
    #[inline]
    pub fn get(&self) -> Option<&T> {
        match self {
            Held::Shared(a) => Some(a),
            Held::Own(b) => Some(b),
            Held::Lent(_) => None,
        }
    }

    /// It, for the next layout: [`Held::Lent`] is left in its place.
    #[inline]
    fn lend(&mut self) -> Held<T> {
        let at = self.addr();
        std::mem::replace(self, Held::Lent(at))
    }
}

impl<T: Clone + Default> Held<T> {
    /// What it holds, to change: made its own first, if it's shared, in a box from `boxes`, with the shared one
    /// put in `arcs` for [`Held::share`] to fill again.
    fn own(&mut self, boxes: &mut Vec<Box<T>>, arcs: &mut Vec<Arc<T>>) -> &mut T {
        if let Held::Shared(a) = self {
            let mut own = boxes.pop().unwrap_or_default();
            (*own).clone_from(&**a);
            if let Held::Shared(a) = std::mem::replace(self, Held::Own(own)) {
                arcs.push(a);
            }
        }
        match self {
            Held::Own(own) => own,
            Held::Shared(_) | Held::Lent(_) => unreachable!("made its own"),
        }
    }

    /// It, shared: one of its own is copied into an `Arc` from `arcs` that nothing else holds (or a new one), and
    /// its box put in `boxes` for [`Held::own`].
    fn share(&mut self, boxes: &mut Vec<Box<T>>, arcs: &mut Vec<Arc<T>>) -> Arc<T> {
        if let Held::Own(own) = self {
            let mut shared = arcs.pop().unwrap_or_default();
            match Arc::get_mut(&mut shared) {
                Some(c) => c.clone_from(own),
                None => shared = Arc::new((**own).clone()),
            }
            if let Held::Own(own) = std::mem::replace(self, Held::Shared(shared)) {
                boxes.push(own);
            }
        }
        match self {
            Held::Shared(a) => a.clone(),
            Held::Own(_) | Held::Lent(_) => unreachable!("shared"),
        }
    }
}

impl<T> std::ops::Deref for Held<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        match self {
            Held::Shared(a) => a,
            Held::Own(b) => b,
            Held::Lent(_) => panic!("a text lent to the next layout is read from the one before"),
        }
    }
}

impl<T: Clone> Clone for Held<T> {
    fn clone(&self) -> Self {
        match self {
            Held::Shared(a) => Held::Shared(a.clone()),
            Held::Own(b) => Held::Own(b.clone()),
            Held::Lent(at) => Held::Lent(*at),
        }
    }
}

impl<T> From<Arc<T>> for Held<T> {
    fn from(a: Arc<T>) -> Self {
        Held::Shared(a)
    }
}

impl TextLayout {
    /// How far to move a line's glyphs (from the paragraph) right to align them.
    #[inline]
    pub fn shift(&self, line: &Line) -> f32 {
        line.shift(self.align_width, self.align)
    }
}

/// The text of a run of inline content and how it's styled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlineText {
    pub text: SmallString,
    pub runs: Few<TextRun>,
    /// Indexed by each run's and glyph's `style`.
    pub run_styles: Few<RunStyle>,
    pub spans: Vec<InlineSpan>,
}

/// A laid-out document.
#[derive(Clone, Debug, Default)]
pub struct LayoutResult {
    pub boxes: Vec<BoxLayout>,
    pub texts: Vec<TextLayout>,
    /// Every box's children, and the top-level items, each a run of items.
    items: Vec<Item>,
    /// The top-level items in `items`.
    top: Range<u32>,
    /// The page size: the viewport, grown to fit the content when the height is automatic.
    pub size: (f32, f32),
    by_node: Vec<Option<u32>>,
    /// Which of its layouter's passes made it.
    pass: u64,
}

impl LayoutResult {
    /// The document's top-level items (normally just the `html` box), in paint order.
    pub fn root(&self) -> &[Item] {
        &self.items[self.top.start as usize..self.top.end as usize]
    }

    /// A box's children in paint order, and the boxes it holds that aren't its children (an out-of-flow box it's
    /// the containing block of, a box with a `z-index` in the stacking context it makes): those with a negative
    /// `z-index`, in-flow content, floats, positioned boxes, then those with a `z-index` of 0 or more.
    #[inline]
    pub fn children(&self, b: &BoxLayout) -> &[Item] {
        &self.items[b.children.start as usize..b.children.end as usize]
    }

    /// The box of an element, if it rendered.
    #[inline]
    pub fn box_of(&self, node: NodeId) -> Option<&BoxLayout> {
        Some(&self.boxes[self.box_index(node)?])
    }

    /// The index of an element's box in `boxes`, if it rendered.
    #[inline]
    pub fn box_index(&self, node: NodeId) -> Option<usize> {
        let i = (*self.by_node.get(node.index())?)? as usize;
        (self.boxes[i].node == node).then_some(i)
    }
}

/// The page to lay out into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    /// The height; `vh` units and percentage heights at the root resolve against it.
    pub height: f32,
    /// Grow the page to fit the content instead of fixing it at `height`.
    pub auto_height: bool,
}

/// What a sprig-flow node stands for.
#[derive(Clone, Copy)]
enum Kind {
    Document,
    Element(NodeId),
    /// An anonymous text leaf.
    Text(usize),
    /// A block element whose content is one text leaf, laid out as that leaf (sprig-flow measures it directly,
    /// inside the element's padding and border) instead of as a block holding it. Also a flex row whose only
    /// item would be that text (a button's label, say): see [`Place`].
    TextBox(NodeId, usize),
}

/// Where the text of a flex row with no other items goes in its content box, which is where flex layout would
/// put it as the row's one item: shrunk to fit, but not below its min-content width, then aligned.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// How much of the free width goes before the text (`justify-content`).
    justify: f32,
    /// How much of the free height goes above it (`align-items`), or `None` to stretch it.
    align: Option<f32>,
}

/// How a flex container places a lone text item, when it's a row that a [`Place`] describes.
fn flex_place(style: &ComputedStyle) -> Option<Place> {
    if style.display != Display::Flex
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
struct Leaf {
    owner: NodeId,
    /// Its sprig-flow node: its own, or its owner's when the owner is a [`Kind::TextBox`].
    node: sprig_flow::NodeId,
    /// The first and last of the inline-level children of `owner` it was made from (see [`Builder::run_nodes`]).
    run: (NodeId, NodeId),
    content: Arc<InlineText>,
    /// Whether the lane left it without its content, which is in its layout (see [`Lane`]).
    stale: bool,
    wrap: bool,
    align: sprig_text::TextAlign,
    line_height: f32,
    min_content: Option<f32>,
    /// Its paragraph laid out unwrapped, with its key in the engine's cache (`None` when made afresh), once
    /// asked (see [`TextEngine::unwrapped`]): what it measures and lays out as wherever it fits unbroken, without
    /// asking the engine again. `Some(None)` when the engine has none to give.
    unwrapped: Option<Option<(Option<u64>, Arc<Paragraph>)>>,
    /// Whether its content changed since the tree was built: text that changes lays out afresh, out of the
    /// engine's cache (see [`TextEngine::unwrapped_fresh`]).
    fresh: bool,
    /// Whether it asked the engine's cache since it took its content, so has something there to forget.
    cached: bool,
    /// Its last two unwrapped paragraphs, newest first, to lay the next out in once nothing else holds them.
    retired: [Option<Arc<Paragraph>>; 2],
    /// Recent measurements: wrap width (as bits, `None` for unwrapped) to size.
    cache: [Option<(Option<u32>, f32, f32)>; 4],
    /// The cache slot the next measurement goes in.
    cache_next: u8,
    /// Set when the leaf is a flex row's lone item, laid out as the row.
    place: Option<Place>,
    /// Where the last pass put its text.
    walked: Walked,
    /// Where in its layout's texts its text was last read out (even placed by its own widths), or [`NO_TEXT`].
    read: u32,
    /// Whether its nodes were removed (see [`Built::splice`]): nothing reaches it.
    dead: bool,
}

/// Where a pass put a leaf's text: at `index` in its texts, laid out in `rect`. `None` for text placed by its
/// own widths, such as a flex row's.
#[derive(Clone, Copy, Debug, Default)]
enum Walked {
    #[default]
    None,
    Text {
        index: u32,
        rect: Rect,
    },
}

/// [`Leaf::read`] for a leaf whose text wasn't read out.
const NO_TEXT: u32 = u32::MAX;

/// A text leaf's settings, before it has a sprig-flow node.
/// How many replaced leaf contents a layout keeps to fill again.
const SPARE_TEXTS: usize = 4096;

struct LeafContent {
    content: Arc<InlineText>,
    wrap: bool,
    align: sprig_text::TextAlign,
    line_height: f32,
}

impl Leaf {
    fn params(&self, width: Option<f32>, align: sprig_text::TextAlign) -> ParagraphParams {
        ParagraphParams {
            width,
            wrap: self.wrap && width.is_some(),
            align,
            line_height: Some(self.line_height),
        }
    }

    /// Its paragraph laid out in `rect`, and the alignment still to apply to its lines (see
    /// [`TextLayout::shift`]).
    fn paragraph(&mut self, engine: &mut TextEngine, rect: Rect) -> (Arc<Paragraph>, sprig_text::TextAlign) {
        let width = rect.w + 1e-3;
        if let Some(p) = self.fitting(engine, Some(width)) {
            return (p.clone(), self.align);
        }
        let params = self.params(Some(width), self.align);
        self.cached = true;
        engine.layout_unaligned(&self.content.text, &self.content.runs, &params)
    }

    /// Its unwrapped paragraph, if that's how it's laid out at `limit` (or unwrapped): when it doesn't wrap, or
    /// fits unbroken, as [`TextEngine`] has it.
    fn fitting(&mut self, engine: &mut TextEngine, limit: Option<f32>) -> Option<&Arc<Paragraph>> {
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
    fn forget(&self, engine: &mut TextEngine) {
        match &self.unwrapped {
            Some(Some((Some(key), p))) => engine.forget_unwrapped(*key, p),
            _ if self.fresh && !self.cached && self.place.is_none() => {}
            _ => engine.forget(&self.content.text, &self.content.runs, Some(self.line_height)),
        }
    }

    /// Takes new content, dropping what was measured of the old.
    /// Takes new content, keeping the old in `spare` to fill again.
    fn set(&mut self, c: LeafContent, spare: &mut VecDeque<Arc<InlineText>>) {
        let old = std::mem::replace(&mut self.content, c.content);
        if spare.len() < SPARE_TEXTS {
            spare.push_back(old);
        }
        self.wrap = c.wrap;
        self.align = c.align;
        self.line_height = c.line_height;
        self.min_content = None;
        if let Some(Some((_, p))) = self.unwrapped.take() {
            self.retired.rotate_right(1);
            self.retired[0] = Some(p);
        }
        self.fresh = true;
        self.cached = false;
        self.cache = [None; 4];
        self.cache_next = 0;
    }

    /// Its size given `known` and `avail`. Only the width when `width_only` (a width sprig-flow asks for alone): at a
    /// min-content width, its widest word, without wrapping it there for a height nobody reads.
    fn measure(
        &mut self,
        engine: &mut TextEngine,
        known: sprig_flow::Size<Option<f32>>,
        avail: sprig_flow::Size<AvailableSpace>,
        width_only: bool,
    ) -> sprig_flow::Size<f32> {
        if let (Some(width), Some(height)) = (known.width, known.height) {
            return sprig_flow::Size { width, height };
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
    fn flex_width(&mut self, engine: &mut TextEngine, width: f32) -> f32 {
        let max = self.measured(engine, None).0;
        width.max(self.min_content(engine)).min(max)
    }

    /// The size of the text wrapped at `limit` (or not wrapped), remembering the last few.
    fn measured(&mut self, engine: &mut TextEngine, limit: Option<f32>) -> (f32, f32) {
        if let Some(p) = self.fitting(engine, limit) {
            return (limit.map_or(p.content_width, |l| p.content_width.min(l)), p.height);
        }
        let key = limit.map(f32::to_bits);
        match self.cache.iter().flatten().find(|c| c.0 == key) {
            Some(&(_, w, h)) => (w, h),
            None => {
                self.cached = true;
                let (content_width, height) = engine.measure(
                    &self.content.text,
                    &self.content.runs,
                    &self.params(limit, sprig_text::TextAlign::Start),
                );
                let w = limit.map_or(content_width, |l| content_width.min(l));
                self.cache[usize::from(self.cache_next)] = Some((key, w, height));
                self.cache_next = (self.cache_next + 1) % 4;
                (w, height)
            }
        }
    }

    fn min_content(&mut self, engine: &mut TextEngine) -> f32 {
        if let Some(w) = self.min_content {
            return w;
        }
        // Its widest word, as its unwrapped paragraph has it: one word is as wide as the whole text.
        if self.fitting(engine, None).is_some()
            && let Some(Some((_, p))) = &self.unwrapped
        {
            let text = &self.content.text;
            let w = if text.contains(sprig_text::WORD_BREAKS) {
                sprig_text::widest_word(text, p)
            } else {
                p.content_width
            };
            self.min_content = Some(w);
            return w;
        }
        self.cached = true;
        let w = engine.min_content_width(&self.content.text, &self.content.runs, Some(self.line_height));
        self.min_content = Some(w);
        w
    }
}

/// What the last pass made of a DOM node.
#[derive(Clone, Debug, Default)]
struct NodeInfo {
    /// The element's sprig-flow node, if it got a box.
    flow: Option<sprig_flow::NodeId>,
    /// The display it was laid out with: elements with boxes, and inline content.
    display: Option<Display>,
    /// Whether it was floated when laid out (a float is block-level whatever its display).
    floated: bool,
    /// The text leaf holding it, for inline content.
    leaf: Option<u32>,
    /// The leaves made while building its box: its own and its descendants'.
    leaves: Range<u32>,
    /// Whether its style made it a flex row that a lone text item is laid out as (see [`Place`]).
    flex_text: bool,
    /// Whether its sprig-flow style has had a length in viewport units, and it's in [`Built::viewport_boxes`].
    viewport: bool,
}

/// Layout that lasts between passes: the sprig-flow tree and text leaves of the last pass, updated in place when only
/// some styles or some text changed, so sprig-flow reuses what it measured of the rest.
#[derive(Default)]
pub struct Layouter {
    built: Option<Built>,
    /// Lays flex rows of text out as flex containers, as a reference for the tests.
    plain_flex: bool,
    /// Lays every grid out with sprig-flow, as a reference for the tests.
    plain_grid: bool,
    /// A result done with, whose buffers the next pass fills (see [`Layouter::recycle`]).
    spare: Option<LayoutResult>,
    /// Item stacks for reading a pass out: in-flow and positioned children of the boxes being read.
    flow: Vec<Item>,
    positioned: Vec<Item>,
    lifted: Vec<Lift>,
    /// How many passes it has made.
    pass: u64,
    /// The texts an update lays out again in place: leaf, index in the texts, and its new layout.
    retexts: Vec<(u32, u32, Arc<Paragraph>, sprig_text::TextAlign)>,
    /// Kept for [`Built::lane`].
    lane: Lane,
    /// The boxes an update reads out again in place, and the outermost of them, with where the boxes holding
    /// them are (see [`Layouter::reread`]).
    rereads: Vec<sprig_flow::NodeId>,
    reread_tops: Vec<Top>,
    /// The elements holding one of them.
    held: Vec<NodeId>,
    /// What it splits work across threads with.
    jobs: Pool,
    /// Whether [`Layouter::splice`] changed the tree's shape since the last pass, so the next update lays it out
    /// whole.
    spliced: bool,
    /// How many times it built the tree from scratch.
    builds: usize,
}

/// What changed in a document's structure since the last pass, for [`Layouter::splice`].
#[derive(Clone, Copy, Debug)]
pub struct Splice<'a> {
    /// The elements whose children were added, moved or removed.
    pub parents: &'a [NodeId],
    /// The nodes removed, every one of their subtrees', with the ids they had: their slots may hold new nodes now.
    pub removed: &'a [NodeId],
}

/// What [`Built::lane`] works in: each changed text's new paragraph (laid out here first, and swapped with the
/// old, whose buffers the next takes), and its leaf and index in the texts.
///
/// A text the lane takes is held by its layout alone from then on, so it's changed in place there with no other
/// to share it with: its leaf holds `stale` in its place, and is in `left`, with its index in the texts, until
/// [`Layouter::settle`] gives it its content back.
#[derive(Default)]
struct Lane {
    texts: Vec<LaneText>,
    stale: Arc<InlineText>,
    left: Vec<(u32, u32)>,
    /// The boxes its texts' contents were in before they were shared again, and the shared ones they were in
    /// before they were their own, to hold them the next time (see [`Held::own`]). The boxes are what's kept:
    /// each goes into a [`Held::Own`] as it is.
    #[allow(clippy::vec_box)]
    boxes: Vec<Box<InlineText>>,
    arcs: Vec<Arc<InlineText>>,
    /// Has the threads' workers leave every text to the engine, as the tests have it.
    #[cfg(test)]
    declined: bool,
    /// How many texts the workers left to the engine.
    #[cfg(test)]
    retried: usize,
    /// The texts the lane took last, in the order they came, when nothing has been done since: each one's
    /// [`LaneText::place`] holds. Taking the same again, the lane finds nothing again, and leaves the leaves and
    /// boxes as they are (as taking them left them). Anything else done empties it (see [`Layouter::settle`]).
    plan: Vec<NodeId>,
    /// How many texts it took with the plan.
    #[cfg(test)]
    planned: usize,
}

/// A changed text in [`Lane`].
#[derive(Default)]
struct LaneText {
    paragraph: Paragraph,
    at: Laned,
    /// Where it goes, found when it was laid out.
    place: Option<LanePlace>,
}

/// Where a changed text in [`Lane`] goes, and what it's laid out with and in: each as [`Built::lane_place`]
/// found it.
struct LanePlace {
    /// Its leaf, and its index in the texts.
    l: u32,
    index: u32,
    /// Its one run, to give its new characters.
    run: TextRun,
    line_height: f32,
    wrap: bool,
    /// What it lays out within, and the width it was laid out in and its height.
    envelope: boxes::Envelope,
    width: f32,
    height: f32,
}

/// What [`Built::lane_text`] made of a changed text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Laned {
    /// The lane won't do for it.
    #[default]
    No,
    /// A thread's worker couldn't lay it out: the engine lays it out itself.
    Engine,
    /// Laid out, with its leaf and index in the texts.
    At(u32, u32),
}

/// The fewest changed texts [`Built::lane`] gives a thread of their own: enough to be worth waking it. Waking
/// a pool's threads and waiting for the last costs about what laying out a thousand numbers does (measured on
/// four-core runners), so a table of them stays on the calling thread. The tests split far fewer, to run the
/// threads.
#[cfg(not(test))]
const LANE_RUN: usize = 2048;
#[cfg(test)]
const LANE_RUN: usize = 128;

struct Built {
    boxes: Boxes,
    doc: sprig_flow::NodeId,
    leaves: Vec<Leaf>,
    /// Leaf contents that were replaced, oldest first, to fill again once the layouts that shared them are gone
    /// (by the next pass).
    spare: VecDeque<Arc<InlineText>>,
    /// By DOM node index.
    info: Vec<NodeInfo>,
    viewport: Viewport,
    root: Root,
    plain_flex: bool,
    /// The leaves an update takes in, kept for the next.
    dirty: Vec<u32>,
    /// Kept for [`Built::neutral`].
    replay: Replay,
    /// Whether the last update changed more than texts that move nothing.
    moved: bool,
    /// Whether the last update changed an element's style or the viewport, not only texts.
    restyled: bool,
    /// Elements whose sprig-flow styles have had lengths in viewport units, which are pixels there, for a resize to
    /// work out again.
    viewport_boxes: Vec<NodeId>,
    /// The buffers an update gathers leaves' new text in, kept for the next.
    inline: InlineBuilder,
    /// How many boxes and leaves [`Built::splice`] left behind: nothing reaches them, and they're let go of when
    /// the tree is built again, once they're as many as half its boxes.
    dead: usize,
    /// A spliced element's children, and the elements to splice, outermost first, kept for the next splice.
    splice_kids: Vec<sprig_flow::NodeId>,
    splice_parents: Vec<(usize, NodeId)>,
    /// The children of the boxes a splice builds, as it builds them, kept for the next.
    splice_built: Vec<sprig_flow::NodeId>,
    /// The content the leaves a splice let go of hold: one, shared, so letting go of a leaf allocates nothing.
    empty: Arc<InlineText>,
    /// How many leaves took new content without moving anything, and how many of them by their envelope.
    #[cfg(test)]
    kept: usize,
    #[cfg(test)]
    enveloped: usize,
    /// How many leaves took new text without reading their run again (see [`Builder::retexted`]).
    #[cfg(test)]
    retexted: usize,
    /// How many of them [`Built::lane`] took.
    #[cfg(test)]
    laned: usize,
}

/// What [`Built::neutral`] works in: a leaf's new answers, and the grids whose columns it has looked at, with
/// what [`shared_column`] made of them.
#[derive(Default)]
struct Replay {
    answers: Vec<sprig_flow::LayoutOutput>,
    grids: Vec<(sprig_flow::NodeId, Option<f32>)>,
}

/// Lays out a styled document from scratch.
pub fn layout(
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    engine: &mut TextEngine,
    viewport: Viewport,
) -> LayoutResult {
    Layouter::default().layout(tree, atoms, styles, engine, viewport, None)
}

pub use sprig_style::computed::affects_layout;

impl Layouter {
    /// Lays out a styled document. `changed` lists what changed since the last pass: elements whose style
    /// changed in a way that [`affects_layout`], and text nodes whose text did. `None` (or a change the kept
    /// tree can't take in place, such as a different `display`) builds everything again.
    pub fn layout(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: Option<&[NodeId]>,
    ) -> LayoutResult {
        let kept = self.settle(None)
            && match (&mut self.built, changed) {
                (Some(built), Some(changed)) => built.update(tree, atoms, styles, engine, viewport, changed),
                _ => false,
            };
        self.pass(tree, atoms, styles, engine, viewport, kept, None)
    }

    /// Splits big batches of work (a thousand texts changing at once) across threads with `jobs` (see
    /// [`sprig_jobs`]); small ones stay on the calling thread.
    pub fn set_jobs(&mut self, jobs: Pool) {
        self.jobs = jobs;
    }

    /// Gives the leaves the lane left without their content (see [`Lane`]) theirs back from `last`, before
    /// anything reads them, and forgets the lane's [`Lane::plan`]: what's done next may change what it found.
    /// False when `last` isn't the layout they're in, so the tree must be built again.
    fn settle(&mut self, last: Option<&mut LayoutResult>) -> bool {
        let lane = &mut self.lane;
        lane.plan.clear();
        if lane.left.is_empty() {
            return true;
        }
        let pass = self.pass;
        let (Some(b), Some(last)) = (&mut self.built, last.filter(|l| l.pass == pass)) else {
            // What held their contents goes with the layout that had them.
            lane.left.clear();
            lane.arcs.clear();
            return false;
        };
        for (l, index) in lane.left.drain(..) {
            let leaf = &mut b.leaves[l as usize];
            leaf.content = last.texts[index as usize]
                .content
                .share(&mut lane.boxes, &mut lane.arcs);
            leaf.stale = false;
        }
        true
    }

    /// [`Layouter::layout`] for changes since `last`, the result of its last pass, in place where it can: when
    /// the only changes are texts, it lays them out again in `last`, with the boxes they move (on a page of a set
    /// height), and puts the boxes that moved in `moved` and the indices of the texts that changed in `texts`.
    /// Otherwise it returns a new result.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: &[NodeId],
        last: &mut LayoutResult,
        moved: &mut Vec<NodeId>,
        texts: &mut Vec<usize>,
    ) -> Option<LayoutResult> {
        let spliced = std::mem::take(&mut self.spliced);
        if !spliced
            && last.pass == self.pass
            && let Some(built) = &mut self.built
            && built.lane(
                tree,
                styles,
                engine,
                viewport,
                changed,
                last,
                texts,
                &mut self.lane,
                &*self.jobs,
            )
        {
            return None;
        }
        let kept = self.settle(Some(&mut *last))
            && match &mut self.built {
                Some(built) => built.update(tree, atoms, styles, engine, viewport, changed),
                None => false,
            };
        if kept
            && !spliced
            && last.pass == self.pass
            && (self.retext(engine, last, texts) || self.reread(styles, engine, last, moved, texts))
        {
            return None;
        }
        Some(self.pass(tree, atoms, styles, engine, viewport, kept, Some(last)))
    }

    /// Takes in what changed in the document's structure since `last`, the result of its last pass, before
    /// [`Layouter::update`] takes in the styles and texts that changed: the removed nodes' boxes and leaves are let
    /// go of, and each parent's children are made again, from the boxes kept for those it had and new boxes for
    /// the rest, so sprig-flow reuses what it measured of everything else. The next update lays the tree out
    /// whole. Returns false when it can't (inline content added or removed, say), and the next update builds the
    /// tree again.
    #[allow(clippy::too_many_arguments)]
    pub fn splice(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        splice: Splice<'_>,
        last: &mut LayoutResult,
    ) -> bool {
        self.spliced = true;
        let ok = self.settle(Some(last))
            && last.pass == self.pass
            && self
                .built
                .as_mut()
                .is_some_and(|b| b.splice(tree, atoms, styles, engine, viewport, splice));
        if !ok && let Some(b) = &mut self.built {
            // Built again by the next update.
            b.info.clear();
        }
        ok
    }

    /// Lays the kept tree out after an update that changed only texts, and reads out again in `last` only the
    /// boxes that moved or changed size and the texts that changed, with what's under them: every other box and
    /// text is where it was, and the tree has the shape it had, so each has the index it had. Returns false, with
    /// `last` as it was, when that won't do: a text is styled by other nodes than it was (see [`same_nodes`]), or
    /// the page's height is automatic and what's read out again may have been its bottom.
    fn reread(
        &mut self,
        styles: &Styles,
        engine: &mut TextEngine,
        last: &mut LayoutResult,
        moved: &mut Vec<NodeId>,
        texts: &mut Vec<usize>,
    ) -> bool {
        let Some(b) = self.built.as_mut().filter(|b| !b.restyled) else {
            return false;
        };
        b.boxes.track_changes(true);
        b.lay_out_boxes(engine);
        b.boxes.track_changes(false);
        let mut roots = std::mem::take(&mut self.rereads);
        roots.clear();
        roots.extend_from_slice(b.boxes.changed());
        roots.extend(b.dirty.iter().map(|&l| b.leaves[l as usize].node));
        roots.sort_unstable_by_key(|&n| u64::from(n));
        roots.dedup();
        // Only the outermost: what's under one is read with it. Where the box holding each is doesn't change, as
        // it's under none of them.
        let mut tops = std::mem::take(&mut self.reread_tops);
        tops.clear();
        let mut ok = true;
        // Up the tree the items make (see [`Walk::collect`]): an out-of-flow box is under its containing block.
        for &n in &roots {
            let mut up = b.boxes.holder(n);
            let mut under = false;
            while let Some(p) = up {
                if roots.binary_search_by_key(&u64::from(p), |&n| u64::from(n)).is_ok() {
                    under = true;
                    break;
                }
                up = b.boxes.holder(p);
            }
            if under {
                continue;
            }
            let origin = b.boxes.holder(n).and_then(|p| match b.boxes.kind(p) {
                Kind::Document => Some((0.0, 0.0)),
                Kind::Element(dom) | Kind::TextBox(dom, _) => last.box_of(dom).map(|r| (r.rect.x, r.rect.y)),
                Kind::Text(_) => None,
            });
            match origin {
                Some(origin) => {
                    // How deep it is, and whether a box it's in clips it, as [`Walk::collect`] finds them.
                    let mut held = std::mem::take(&mut self.held);
                    held.clear();
                    let mut fixed = b.boxes.style(n).position == sprig_flow::Position::Fixed;
                    let mut up = b.boxes.holder(n);
                    while let Some(p) = up {
                        if let Kind::Element(dom) | Kind::TextBox(dom, _) = b.boxes.kind(p) {
                            held.push(dom);
                        }
                        fixed |= b.boxes.style(p).position == sprig_flow::Position::Fixed;
                        up = b.boxes.holder(p);
                    }
                    let depth = held.len() as u32;
                    // Outermost first, at depth 0.
                    let clipped = fixed
                        || held
                            .iter()
                            .rev()
                            .enumerate()
                            .any(|(d, &dom)| clips_page(styles, dom, d as u32));
                    self.held = held;
                    tops.push(Top {
                        node: n,
                        origin,
                        depth,
                        clipped,
                    });
                }
                None => ok = false,
            }
        }
        let page = last.size.1;
        let read_out = last.texts.len();
        let mut walk = Walk {
            boxes: &b.boxes,
            leaves: &mut b.leaves,
            engine,
            styles,
            out: last,
            flow: &mut self.flow,
            positioned: &mut self.positioned,
            lifted: &mut self.lifted,
            bottom: 0.0,
            was: 0.0,
            depth: 0,
            clipped: false,
            texts: read_out,
            last: &mut [],
        };
        ok = ok
            && tops.iter().all(|top| {
                (walk.depth, walk.clipped) = (top.depth, top.clipped);
                walk.reread(top.node, top.origin, true, moved, texts)
            });
        // An automatic page height is the lowest bottom of all (see [`Built::compute`]). It stays what it was,
        // or grows to a new bottom lower than the rest, when no bottom read out again was the lowest: none of
        // them was lower than the document's own box, which kept its height as it isn't in `roots`, or they
        // all rounded up to less than the page. A bottom margin that changed isn't known as it was.
        if ok && b.viewport.auto_height {
            let doc = b.boxes.layout(b.doc).size.height;
            ok = !b.boxes.margin_moved() && (walk.was <= doc || walk.was.ceil() < page);
        }
        if ok {
            for top in &tops {
                (walk.depth, walk.clipped) = (top.depth, top.clipped);
                walk.reread(top.node, top.origin, false, moved, texts);
            }
            if b.viewport.auto_height {
                walk.out.size.1 = page.max(walk.bottom.ceil());
            }
        }
        self.rereads = roots;
        self.reread_tops = tops;
        ok
    }

    /// Lays out the kept tree, or a new one.
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        kept: bool,
        last: Option<&mut LayoutResult>,
    ) -> LayoutResult {
        // The texts that stay the same are taken from the layout the last pass made, the leaves' texts read out
        // where they say.
        let last = match last {
            Some(last) if last.pass == self.pass => &mut last.texts[..],
            _ => &mut [],
        };
        if !kept {
            self.builds += 1;
            let old = self.built.take();
            self.built = Some(Built::new(tree, atoms, styles, engine, viewport, self.plain_flex, old));
        }
        if let Some(built) = &mut self.built {
            built.boxes.plain_grid = self.plain_grid;
        }
        let mut out = self.spare.take().unwrap_or_default();
        self.pass += 1;
        out.pass = self.pass;
        let stacks = (&mut self.flow, &mut self.positioned, &mut self.lifted);
        self.built
            .as_mut()
            .expect("built")
            .compute(tree, styles, engine, viewport, out, stacks, last)
    }

    /// Lays the texts of the last update out again in `last`, when they're all that changed and every box stays
    /// where it was: each text where the pass put it, as tall as it was. Returns false, with `last` as it was,
    /// when that won't do.
    fn retext(&mut self, engine: &mut TextEngine, last: &mut LayoutResult, texts: &mut Vec<usize>) -> bool {
        let Some(b) = self.built.as_mut().filter(|b| !b.moved) else {
            return false;
        };
        let mut redo = std::mem::take(&mut self.retexts);
        redo.clear();
        let fits = b.dirty.iter().all(|&l| {
            let leaf = &mut b.leaves[l as usize];
            let Walked::Text { index, rect } = leaf.walked else {
                return false;
            };
            let Some(old) = last.texts.get(index as usize).filter(|t| t.owner == leaf.owner) else {
                return false;
            };
            let (paragraph, align) = leaf.paragraph(engine, rect);
            let fits = paragraph.height == old.paragraph.height;
            redo.push((l, index, paragraph, align));
            fits
        });
        if fits {
            for (l, index, paragraph, align) in redo.drain(..) {
                let t = &mut last.texts[index as usize];
                t.content = b.leaves[l as usize].content.clone().into();
                t.paragraph = paragraph.into();
                t.align = align;
                texts.push(index as usize);
            }
        }
        redo.clear();
        self.retexts = redo;
        fits
    }

    /// How many times it built the layout tree from scratch, rather than updating the one it kept: for tests of
    /// what's updated in place.
    pub fn builds(&self) -> usize {
        self.builds
    }

    /// Hands back a result that's no longer needed, so the next pass reuses its memory instead of allocating.
    pub fn recycle(&mut self, mut old: LayoutResult) {
        // Let go of the text now: the layout tree fills what nothing else holds again.
        old.texts.clear();
        self.spare = Some(old);
    }
}

fn doc_style(viewport: Viewport) -> sprig_flow::Style {
    sprig_flow::Style {
        display: sprig_flow::Display::Block,
        size: sprig_flow::Size {
            width: sprig_flow::Dimension::length(viewport.width),
            height: if viewport.auto_height {
                sprig_flow::Dimension::auto()
            } else {
                sprig_flow::Dimension::length(viewport.height)
            },
        },
        ..Default::default()
    }
}

impl Built {
    fn new(
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        plain_flex: bool,
        old: Option<Built>,
    ) -> Built {
        // A tree built before is cleared and filled again, its leaves' contents kept to fill.
        let (
            mut boxes,
            mut leaves,
            mut spare,
            mut info,
            dirty,
            replay,
            mut viewport_boxes,
            splice_kids,
            splice_parents,
            splice_built,
        ) = match old {
            Some(b) => (
                b.boxes,
                b.leaves,
                b.spare,
                b.info,
                b.dirty,
                b.replay,
                b.viewport_boxes,
                b.splice_kids,
                b.splice_parents,
                b.splice_built,
            ),
            None => Default::default(),
        };
        boxes.clear();
        viewport_boxes.clear();
        // But for the shared content of the leaves a splice let go of.
        for leaf in leaves.drain(..) {
            if !leaf.dead && spare.len() < SPARE_TEXTS {
                spare.push_back(leaf.content);
            }
        }
        info.clear();
        info.resize(tree.capacity(), NodeInfo::default());
        // At most a box per element and one for the document; text joins the box it's in.
        boxes.reserve(tree.elements() + 1);
        // A first build expects at most about a leaf per text (most elements hold one text or none): room made once
        // rather than grown into, and the text engine's for as many paragraphs.
        if leaves.capacity() == 0 {
            let texts = tree.len().saturating_sub(tree.elements() + 1);
            leaves.reserve(texts);
            engine.reserve(texts);
        }
        // The document node is the initial containing block.
        let doc = boxes.leaf(doc_style(viewport), Kind::Document);
        let mut built = Built {
            boxes,
            doc,
            leaves,
            spare,
            info,
            viewport,
            root: styles.root,
            plain_flex,
            dirty,
            replay,
            moved: true,
            restyled: true,
            viewport_boxes,
            inline: InlineBuilder::default(),
            dead: 0,
            splice_kids,
            splice_parents,
            splice_built,
            empty: Arc::default(),
            #[cfg(test)]
            kept: 0,
            #[cfg(test)]
            enveloped: 0,
            #[cfg(test)]
            retexted: 0,
            #[cfg(test)]
            laned: 0,
        };
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced: Replaced::new(atoms),
            built: &mut built,
            kids: Vec::new(),
            scratch: InlineBuilder::default(),
            like: [None; LIKE],
            anonymous: None,
        };
        for child in tree.children(tree.root()) {
            if let Some(n) = b.element(child) {
                b.kids.push(n);
            }
        }
        let kids = std::mem::take(&mut b.kids);
        built.boxes.set_children(doc, &kids);
        built
    }

    /// Notes that element `n`'s sprig-flow style has a length in viewport units.
    fn uses_viewport(&mut self, n: NodeId) {
        if let Some(info) = self.info.get_mut(n.index())
            && !info.viewport
        {
            info.viewport = true;
            self.viewport_boxes.push(n);
        }
    }

    /// Takes in `changed`, every one a text whose new characters [`Builder::retexted`] takes and that lays out
    /// within its [`Envelope`] as tall as it was, as [`Built::update`] then [`Layouter::retext`] would, writing
    /// each one's new paragraph and content in place in `last` and putting its index in `texts`. Each is laid out
    /// before anything changes: returns false, with everything as it was, when one won't do.
    ///
    /// The same texts changing again, with nothing else done since, go where they went: the lane keeps where
    /// that was (see [`Lane::plan`]), and has only their new characters to lay out and check.
    #[allow(clippy::too_many_arguments)]
    fn lane(
        &mut self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: &[NodeId],
        last: &mut LayoutResult,
        texts: &mut Vec<usize>,
        lane: &mut Lane,
        jobs: &dyn Jobs,
    ) -> bool {
        if self.info.len() != tree.capacity() || self.root != styles.root || self.viewport != viewport {
            return false;
        }
        let planned = !changed.is_empty() && lane.plan == changed;
        if !planned {
            lane.plan.clear();
        }
        // Each laid out before anything changes, on several threads when there are many.
        let count = changed.len();
        if lane.texts.len() < count {
            lane.texts.resize_with(count, LaneText::default);
        }
        let texts_in = &mut lane.texts[..count];
        let threads = jobs.threads().min(count / LANE_RUN);
        if threads <= 1 {
            // Too few to split: the engine lays each out itself, with nothing to share.
            for (t, &n) in texts_in.iter_mut().zip(changed) {
                let at = self.lane_text(tree, styles, last, n, t, planned, |text, run, lh, p| {
                    Some(engine.unwrapped_into(text, std::slice::from_ref(run), lh, p))
                });
                t.at = at;
                if !matches!(at, Laned::At(..)) {
                    return false;
                }
            }
        } else if !self.lane_split(tree, styles, engine, changed, last, lane, jobs, threads, planned) {
            return false;
        }
        self.take_laned(tree, engine, changed, last, texts, lane, planned);
        if !planned {
            lane.plan.extend_from_slice(changed);
        }
        true
    }

    /// [`Built::lane`]'s laying out of `changed` into `lane` on `threads` threads, each with a worker, and then
    /// on the engine for those a worker left to it. False when one won't do.
    #[allow(clippy::too_many_arguments)]
    fn lane_split(
        &self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        changed: &[NodeId],
        last: &LayoutResult,
        lane: &mut Lane,
        jobs: &dyn Jobs,
        threads: usize,
        planned: bool,
    ) -> bool {
        let count = changed.len();
        let texts_in = &mut lane.texts[..count];
        let (fonts, workers) = engine.workers(threads);
        let (this, seen) = (self, last);
        let stop = AtomicBool::new(false);
        #[cfg(test)]
        let declined = lane.declined;
        #[cfg(not(test))]
        let declined = false;
        sprig_jobs::split(jobs, texts_in, workers, LANE_RUN, |w, start, run| {
            for (k, t) in run.iter_mut().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let at = this.lane_text(
                    tree,
                    styles,
                    seen,
                    changed[start + k],
                    t,
                    planned,
                    |text, run, lh, p| (!declined && fonts.unwrapped_into(w, text, run, lh, p)).then_some(true),
                );
                t.at = at;
                if at == Laned::No {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
            }
        });
        if stop.into_inner() {
            return false;
        }
        for (t, &n) in lane.texts[..count].iter_mut().zip(changed) {
            if t.at == Laned::Engine {
                #[cfg(test)]
                {
                    lane.retried += 1;
                }
                // Where it goes is known by now (a worker found it before leaving the text to the engine).
                let at = self.lane_text(tree, styles, last, n, t, true, |text, run, lh, p| {
                    Some(engine.unwrapped_into(text, std::slice::from_ref(run), lh, p))
                });
                t.at = at;
                if !matches!(at, Laned::At(..)) {
                    return false;
                }
            }
        }
        true
    }

    /// Puts what [`Built::lane`] laid out of `changed` into `last`, in place, and its indices in `texts`. What
    /// was `planned` was taken the same way last time: its leaves and boxes are as that left them.
    #[allow(clippy::too_many_arguments)]
    fn take_laned(
        &mut self,
        tree: &Tree,
        engine: &mut TextEngine,
        changed: &[NodeId],
        last: &mut LayoutResult,
        texts: &mut Vec<usize>,
        lane: &mut Lane,
        planned: bool,
    ) {
        self.moved = false;
        self.restyled = false;
        self.dirty.clear();
        for (k, &n) in changed.iter().enumerate() {
            let Laned::At(l, index) = lane.texts[k].at else {
                unreachable!("laid out")
            };
            let NodeKind::Text(text) = &tree.node(n).kind else {
                unreachable!("a text")
            };
            let t = &mut last.texts[index as usize];
            if !planned {
                let leaf = &mut self.leaves[l as usize];
                leaf.forget(engine);
                // Its content, changed in place once the layout's is the only one that holds it.
                if !leaf.stale {
                    leaf.content = lane.stale.clone();
                    leaf.stale = true;
                    lane.left.push((l, index));
                }
                leaf.min_content = None;
                leaf.unwrapped = None;
                leaf.fresh = true;
                leaf.cached = false;
                leaf.cache = [None; 4];
                leaf.cache_next = 0;
                t.align = leaf.align;
                self.boxes.watch(leaf.node);
            }
            let c = t.content.own(&mut lane.boxes, &mut lane.arcs);
            c.text.clear();
            c.text.push_small(text);
            c.runs[0].range = 0..text.len();
            // Its paragraph, likewise: the lane lays out the next in the one it replaces, if nothing else holds it.
            let laid = &mut lane.texts[k].paragraph;
            match &mut t.paragraph {
                Held::Own(p) => std::mem::swap(&mut **p, laid),
                held => {
                    if let Held::Shared(old) = std::mem::replace(held, Held::Own(Box::new(std::mem::take(laid))))
                        && let Ok(old) = Arc::try_unwrap(old)
                    {
                        *laid = old;
                    }
                }
            }
            texts.push(index as usize);
            #[cfg(test)]
            {
                self.kept += 1;
                self.enveloped += 1;
                self.retexted += 1;
                self.laned += 1;
                lane.planned += usize::from(planned);
            }
        }
        if !planned {
            let leaves = &self.leaves;
            self.boxes
                .kept_answers_all(lane.texts[..changed.len()].iter().map(|t| match t.at {
                    Laned::At(l, _) => leaves[l as usize].node,
                    _ => unreachable!("laid out"),
                }));
        }
    }

    /// Lays changed text `n` out for [`Built::lane`] into `t` with `shape` (which says whether it laid it out,
    /// `None` to leave it to the engine), and finds where it goes, as [`Built::update`] then [`Layouter::retext`]
    /// would put it. Where it goes is `planned` when `t` has it already.
    #[allow(clippy::too_many_arguments)]
    fn lane_text(
        &self,
        tree: &Tree,
        styles: &Styles,
        last: &LayoutResult,
        n: NodeId,
        t: &mut LaneText,
        planned: bool,
        shape: impl FnOnce(&str, &TextRun, Option<f32>, &mut Paragraph) -> Option<bool>,
    ) -> Laned {
        let NodeKind::Text(s) = &tree.node(n).kind else {
            return Laned::No;
        };
        if !plain_text(s.as_bytes()) {
            return Laned::No;
        }
        if !planned {
            match self.lane_place(styles, last, n) {
                Some(place) => t.place = Some(place),
                None => return Laned::No,
            }
        }
        let (Some(place), p) = (&t.place, &mut t.paragraph) else {
            return Laned::No;
        };
        let run = TextRun {
            range: 0..s.len(),
            ..place.run.clone()
        };
        match shape(s, &run, Some(place.line_height), p) {
            Some(true) => {}
            Some(false) => return Laned::No,
            None => return Laned::Engine,
        }
        // As [`Built::neutral`] finds it within the envelope, then [`Leaf::paragraph`] where it was laid out.
        let e = place.envelope;
        let fits = |width: f32| !place.wrap || sprig_text::fits_unbroken(width, p.content_width);
        if (e.width < f32::INFINITY && !fits(e.width))
            || p.height != e.height
            || e.column.is_some_and(|c| p.content_width > c)
            || !fits(place.width + 1e-3)
            || p.height != place.height
        {
            return Laned::No;
        }
        Laned::At(place.l, place.index)
    }

    /// Where changed text `n` goes for [`Built::lane`], and what it's laid out with: `None` when the lane won't do
    /// for it whatever its characters.
    fn lane_place(&self, styles: &Styles, last: &LayoutResult, n: NodeId) -> Option<LanePlace> {
        let l = self.info.get(n.index()).and_then(|i| i.leaf)?;
        let leaf = &self.leaves[l as usize];
        let Walked::Text { index, rect } = leaf.walked else {
            return None;
        };
        // Its content as its layout has it: the leaf's own, or what it holds in its place.
        let before = last.texts.get(index as usize).filter(|t| t.owner == leaf.owner)?;
        let old = &before.content;
        if (!leaf.stale && !old.is(&leaf.content))
            || leaf.run != (n, n)
            || leaf.place.is_some()
            || old.runs.len() != 1
            || old.run_styles.len() != 1
            || !old.spans.is_empty()
            || styles
                .get(old.run_styles[0].node)
                .is_none_or(|s| s.text_transform != TextTransform::None)
        {
            return None;
        }
        Some(LanePlace {
            l,
            index,
            run: old.runs[0].clone(),
            line_height: leaf.line_height,
            wrap: leaf.wrap,
            envelope: self.boxes.envelope(leaf.node)?,
            width: rect.w,
            height: before.paragraph.height,
        })
    }

    /// [`Layouter::splice`]'s work on the kept tree. False when it can't be done in place.
    fn splice(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        splice: Splice<'_>,
    ) -> bool {
        if self.root != styles.root || self.viewport != viewport {
            return false;
        }
        if self.info.len() < tree.capacity() {
            self.info.resize(tree.capacity(), NodeInfo::default());
        }
        // What the removed nodes had goes: nothing reaches their boxes once their parents' children are made again.
        for &n in splice.removed {
            let Some(info) = self.info.get_mut(n.index()) else {
                continue;
            };
            let info = std::mem::take(info);
            if info.viewport {
                self.viewport_boxes.retain(|&v| v != n);
            }
            let boxed = info.flow.map(|f| self.boxes.kind(f));
            if info.flow.is_some() {
                self.dead += 1;
            }
            // A text box's leaf is its box, counted once; an anonymous text leaf is a box of its own.
            let (leaf, own_box) = match boxed {
                Some(Kind::TextBox(_, l)) => (Some(l as u32), false),
                _ => (info.leaf, true),
            };
            if let Some(l) = leaf {
                let leaf = &mut self.leaves[l as usize];
                if !leaf.dead {
                    leaf.dead = true;
                    leaf.forget(engine);
                    let content = std::mem::replace(&mut leaf.content, self.empty.clone());
                    if self.spare.len() < SPARE_TEXTS {
                        self.spare.push_back(content);
                    }
                    leaf.unwrapped = None;
                    leaf.retired = [None, None];
                    self.dead += usize::from(own_box);
                }
            }
        }
        if self.dead * 2 > self.boxes.len() {
            return false;
        }
        let replaced = Replaced::new(atoms);
        let mut parents = std::mem::take(&mut self.splice_parents);
        parents.clear();
        parents.extend(
            splice
                .parents
                .iter()
                .filter(|&&p| tree.get(p).is_some())
                .map(|&p| (tree.ancestors(p).count(), p)),
        );
        parents.sort_unstable();
        parents.dedup();
        let mut kids = std::mem::take(&mut self.splice_kids);
        let built_kids = std::mem::take(&mut self.splice_built);
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced,
            scratch: std::mem::take(&mut self.inline),
            built: self,
            kids: built_kids,
            like: [None; LIKE],
            anonymous: None,
        };
        let mut ok = true;
        'parents: for &(_, p) in &parents {
            // What isn't laid out has no children to make: an element not rendered, or a replaced element's (an
            // svg's drawing).
            let Some(style) = styles.get(p).filter(|s| s.display != Display::None) else {
                continue;
            };
            if replaced.is(tree, p) || tree.ancestors(p).any(|a| replaced.is(tree, a)) {
                continue;
            }
            let Some(flow) = b.built.info[p.index()].flow else {
                ok = false;
                break;
            };
            if !matches!(b.built.boxes.kind(flow), Kind::Element(e) if e == p) {
                ok = false;
                break;
            }
            // Only children that are boxes of their own: inline content would join or leave a leaf.
            let inline_runs = matches!(style.display, Display::Block | Display::FlowRoot | Display::Inline);
            let collapses = matches!(style.white_space, WhiteSpace::Normal | WhiteSpace::NoWrap);
            kids.clear();
            for child in tree.children(p) {
                if let NodeKind::Text(t) = &tree.node(child).kind {
                    if !collapses || !t.bytes().all(|c| c.is_ascii_whitespace()) {
                        ok = false;
                        break 'parents;
                    }
                    continue;
                }
                let child_style = styles.get(child);
                if inline_runs && child_style.is_some_and(joins_runs) && !replaced.is(tree, child) {
                    ok = false;
                    break 'parents;
                }
                if child_style.is_none_or(|s| s.display == Display::None) {
                    continue;
                }
                let kept = b.built.info[child.index()]
                    .flow
                    .filter(|&f| matches!(b.built.boxes.kind(f), Kind::Element(e) | Kind::TextBox(e, _) if e == child));
                if let Some(f) = kept.or_else(|| b.element(child)) {
                    kids.push(f);
                }
            }
            b.built.boxes.set_children(flow, &kids);
        }
        b.built.inline = std::mem::take(&mut b.scratch);
        let mut built = std::mem::take(&mut b.kids);
        built.clear();
        self.splice_built = built;
        kids.clear();
        self.splice_kids = kids;
        self.splice_parents = parents;
        self.moved = true;
        self.restyled = true;
        ok
    }

    /// Takes in `changed` in place. Returns false if it can't, and everything must be built again.
    fn update(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: &[NodeId],
    ) -> bool {
        if self.info.len() != tree.capacity() || self.root != styles.root {
            return false;
        }
        self.moved = false;
        self.restyled = false;
        if self.viewport != viewport {
            if styles.viewport_dependent {
                return false;
            }
            self.boxes.set_style(self.doc, doc_style(viewport));
            self.viewport = viewport;
            self.moved = true;
            self.restyled = true;
            let replaced = Replaced::new(atoms);
            let mut rel = Relative::default();
            for &n in &self.viewport_boxes {
                let (Some(style), Some(t)) = (styles.get(n), self.info.get(n.index()).and_then(|i| i.flow)) else {
                    return false;
                };
                let ctx = style.length_ctx(styles.root, (viewport.width, viewport.height));
                rel.calcs.clear();
                let ts = replaced.style(tree, n, styles, style, &ctx, &mut rel);
                self.boxes.set_calcs(n.index(), &ctx, &rel.calcs);
                self.boxes.set_style(t, ts);
            }
        }
        let mut dirty = std::mem::take(&mut self.dirty);
        dirty.clear();
        for &n in changed {
            let Some(info) = self.info.get(n.index()) else {
                return false;
            };
            match &tree.node(n).kind {
                NodeKind::Text(_) => match info.leaf {
                    Some(l) => dirty.push(l),
                    None => return false,
                },
                NodeKind::Element(_) => {
                    let Some(style) = styles.get(n) else { return false };
                    let flex_text = !self.plain_flex && flex_place(style).is_some();
                    if info.display != Some(style.display)
                        || info.floated != (style.float != Float::None)
                        || info.flex_text != flex_text
                    {
                        return false;
                    }
                    if let Some(l) = info.leaf {
                        dirty.push(l);
                    }
                    self.moved = true;
                    self.restyled = true;
                    let mut viewport_lengths = false;
                    if let Some(t) = info.flow {
                        let ctx = style.length_ctx(styles.root, (viewport.width, viewport.height));
                        let mut rel = Relative::default();
                        let ts = Replaced::new(atoms).style(tree, n, styles, style, &ctx, &mut rel);
                        self.boxes.set_calcs(n.index(), &ctx, &rel.calcs);
                        self.boxes.set_style(t, ts);
                        viewport_lengths = rel.viewport;
                        dirty.extend(info.leaves.clone().filter(|&l| self.leaves[l as usize].owner == n));
                    }
                    if info.leaf.is_none() && info.flow.is_none() {
                        return false;
                    }
                    if viewport_lengths {
                        self.uses_viewport(n);
                    }
                }
                NodeKind::Document => return false,
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced: Replaced::new(atoms),
            scratch: std::mem::take(&mut self.inline),
            built: self,
            kids: Vec::new(),
            like: [None; LIKE],
            anonymous: None,
        };
        for &l in &dirty {
            let leaf = &b.built.leaves[l as usize];
            let (owner, run) = (leaf.owner, leaf.run);
            let content = match b.retexted(l as usize) {
                Some(c) => Some(c),
                None => b.leaf_content(owner, run),
            };
            let leaf = &mut b.built.leaves[l as usize];
            // A leaf that's now only collapsible whitespace goes away: that's a new tree.
            let Some(content) = content else { return false };
            leaf.forget(b.engine);
            leaf.set(content, &mut b.built.spare);
            if leaf.place.is_some() {
                leaf.place = b.styles.get(owner).and_then(flex_place);
            }
        }
        b.built.inline = std::mem::take(&mut b.scratch);
        // A leaf whose new content answers what it was asked as the old did moves nothing; the rest are measured
        // again, with the boxes holding them. Either way, what it's asked is kept from now on.
        for &l in &dirty {
            let node = self.leaves[l as usize].node;
            if !self.neutral(l as usize, engine) {
                self.boxes.mark_dirty(node);
                self.moved = true;
            }
            self.boxes.watch(node);
        }
        self.replay.grids.clear();
        self.dirty = dirty;
        true
    }

    /// Whether leaf `l`'s new content leaves every box where it was. It does when the leaf answers everything it
    /// was asked since it was last measured from scratch as it did, or with a min- or max-content width that
    /// still fits its grid column (see [`grid_column`]): every box was laid out from those answers. Then the
    /// leaf takes its new answers, and the boxes holding it keep what they measured.
    fn neutral(&mut self, l: usize, engine: &mut TextEngine) -> bool {
        let Built {
            boxes, leaves, replay, ..
        } = self;
        let node = leaves[l].node;
        // Text within what its records answer, as they did for the text before, answers them alike: they're
        // left as they are, rather than asked again one by one.
        if let Some(e) = boxes.envelope(node) {
            let limit = (e.width < f32::INFINITY).then_some(e.width);
            let leaf = &mut leaves[l];
            let within = leaf.place.is_none()
                && leaf
                    .fitting(engine, limit)
                    .is_some_and(|p| p.height == e.height && e.column.is_none_or(|c| p.content_width <= c));
            if within {
                boxes.kept_answers(node);
                #[cfg(test)]
                {
                    self.kept += 1;
                    self.enveloped += 1;
                }
                return true;
            }
        }
        let Some(asked) = boxes.asked(node) else {
            return false;
        };
        let (kind, style) = (boxes.kind(node), boxes.style(node));
        replay.answers.clear();
        let mut column = None;
        // Records asking for a width the text picks itself are answered from its unwrapped paragraph: asked
        // first, new text of another width is found out before a record asking for a width wraps it there.
        let unwrapped = |input: &sprig_flow::LayoutInput| {
            intrinsic_width(input)
                || input.known_dimensions.width.is_none()
                    && matches!(input.available_space.width, AvailableSpace::MaxContent)
        };
        for (input, old) in asked.filter(|(input, _)| unwrapped(input)) {
            let new = measure_box(leaves, engine, *input, kind, style);
            if new != *old
                && !(intrinsic_width(input)
                    && column
                        .get_or_insert_with(|| grid_column(boxes, node, &mut replay.grids))
                        .is_some_and(|w| new.size.width <= w))
            {
                return false;
            }
        }
        let asked = boxes.asked(node).expect("it has records");
        // What the records ask, for the envelope: the narrowest width given, and whether any asks for a width
        // its column holds. A record that asks anything else answers with the text's own width.
        let (mut width, mut intrinsic, mut enclosed) = (f32::INFINITY, false, true);
        for (input, old) in asked {
            let new = measure_box(leaves, engine, *input, kind, style);
            let mut fits = || {
                let width = *column.get_or_insert_with(|| grid_column(boxes, node, &mut replay.grids));
                width.is_some_and(|w| new.size.width <= w)
            };
            if new != *old && !(intrinsic_width(input) && fits()) {
                return false;
            }
            if intrinsic_width(input) {
                intrinsic = true;
            } else if let Some(w) = input.known_dimensions.width {
                width = width.min(w);
            } else {
                enclosed = false;
            }
            replay.answers.push(new);
        }
        // The envelope holds where the text stays on one line in a plain box, so that every answer is its
        // line's height, a width it was given, or (within its column) its own width.
        let plain = match kind {
            Kind::Text(_) => true,
            Kind::TextBox(..) => plain_style(style).is_some(),
            _ => false,
        };
        boxes.answered(node, &mut replay.answers);
        let column = match intrinsic {
            true => column.unwrap_or_else(|| grid_column(boxes, node, &mut replay.grids)),
            false => None,
        };
        let leaf = &mut leaves[l];
        let envelope = (enclosed && plain && leaf.place.is_none() && (!intrinsic || column.is_some()))
            .then(|| leaf.fitting(engine, (width < f32::INFINITY).then_some(width)))
            .flatten()
            .map(|p| boxes::Envelope {
                height: p.height,
                width,
                column,
            });
        boxes.set_envelope(node, envelope);
        #[cfg(test)]
        {
            self.kept += 1;
        }
        true
    }

    /// Lays the box tree out in its viewport.
    fn lay_out_boxes(&mut self, engine: &mut TextEngine) {
        let viewport = self.viewport;
        let avail = sprig_flow::Size {
            width: AvailableSpace::Definite(viewport.width),
            height: if viewport.auto_height {
                AvailableSpace::MaxContent
            } else {
                AvailableSpace::Definite(viewport.height)
            },
        };
        let leaves = &mut self.leaves;
        self.boxes.compute(self.doc, avail, |inputs, kind, style| {
            let output = measure_box(leaves, engine, inputs, kind, style);
            let from = match inputs.run_mode {
                sprig_flow::RunMode::PerformLayout => stretch_from(leaves, engine, &inputs, kind, style),
                _ => f32::INFINITY,
            };
            (output, from)
        });
    }

    /// Computes the layout and reads it out.
    #[allow(clippy::too_many_arguments)]
    fn compute(
        &mut self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        mut out: LayoutResult,
        (flow, positioned, lifted): (&mut Vec<Item>, &mut Vec<Item>, &mut Vec<Lift>),
        last: &mut [TextLayout],
    ) -> LayoutResult {
        self.lay_out_boxes(engine);
        out.boxes.clear();
        // Nearly a box laid out per box, so a first readout doesn't grow the list over and over.
        out.boxes.reserve(self.boxes.len());
        // The texts are written over in place (see [`Walk::text`]), and what's left over dropped after.
        out.items.clear();
        // A text laid out per leaf, and an item per box and per text, likewise.
        out.texts.reserve(self.leaves.len().saturating_sub(out.texts.len()));
        out.items.reserve(self.boxes.len() + self.leaves.len());
        out.by_node.clear();
        out.by_node.resize(tree.capacity(), None);
        flow.clear();
        positioned.clear();
        lifted.clear();
        for leaf in &mut self.leaves {
            leaf.walked = Walked::None;
        }
        let mut walk = Walk {
            boxes: &self.boxes,
            leaves: &mut self.leaves,
            engine: &mut *engine,
            styles,
            out: &mut out,
            flow,
            positioned,
            lifted,
            bottom: 0.0,
            was: 0.0,
            depth: 0,
            clipped: false,
            texts: 0,
            last,
        };
        let top = walk.collect(self.doc, (0.0, 0.0), true);
        let bottom = walk.bottom;
        let texts = walk.texts;
        out.texts.truncate(texts);
        out.top = top;
        // Every paragraph on the page was just laid out: the engine can forget the rest.
        engine.trim();
        let doc_height = self.boxes.layout(self.doc).size.height;
        out.size = (
            viewport.width,
            if viewport.auto_height {
                doc_height.max(bottom).ceil()
            } else {
                viewport.height
            },
        );
        out
    }
}

/// Lays out a box with no children: a text leaf, measured, or an empty element.
fn measure_box(
    leaves: &mut [Leaf],
    engine: &mut TextEngine,
    inputs: sprig_flow::LayoutInput,
    kind: Kind,
    style: &sprig_flow::Style,
) -> sprig_flow::LayoutOutput {
    let width_only =
        inputs.run_mode == sprig_flow::RunMode::ComputeSize && inputs.axis == sprig_flow::RequestedAxis::Horizontal;
    let measure = |known, avail| match kind {
        Kind::Text(leaf) | Kind::TextBox(_, leaf) => leaves[leaf].measure(engine, known, avail, width_only),
        _ => sprig_flow::Size::ZERO,
    };
    if let Kind::Text(_) = kind {
        debug_assert!(
            *style == sprig_flow::Style::DEFAULT,
            "a text leaf's style is the default"
        );
        return plain_leaf_layout(inputs, false, measure);
    }
    // A text box as plain as a text leaf (a number in a table, a label) is laid out as one, without resolving
    // what it doesn't have.
    match plain_style(style) {
        Some(collapsible) => plain_leaf_layout(inputs, collapsible, measure),
        None => sprig_flow::compute_leaf_layout(inputs, style, |_, _| 0.0, measure),
    }
}

/// The narrowest a leaf laid out at the width it was given (`inputs`) may be given and lay out alike but for its
/// width: as tall, with its text on the lines it's on now, which holds wherever the text still fits on one line
/// (or doesn't wrap). Infinity when that's not known: for a leaf other than text, or with a style that lays it
/// out by its width.
fn stretch_from(
    leaves: &mut [Leaf],
    engine: &mut TextEngine,
    inputs: &sprig_flow::LayoutInput,
    kind: Kind,
    style: &sprig_flow::Style,
) -> f32 {
    let (Some(width), Kind::Text(l) | Kind::TextBox(_, l)) = (inputs.known_dimensions.width, kind) else {
        return f32::INFINITY;
    };
    let across = match kind {
        Kind::Text(_) => 0.0,
        _ if plain_style(style).is_some() => 0.0,
        _ => match boxes::fixed_edges(style) {
            Some((_, across)) => across,
            None => return f32::INFINITY,
        },
    };
    let leaf = &mut leaves[l];
    if !leaf.wrap {
        return across;
    }
    match leaf.fitting(engine, Some(width - across)) {
        // A hair over, so that the text fits wherever it's taken to hold.
        Some(p) => p.content_width + across + boxes::SAME,
        None => f32::INFINITY,
    }
}

/// Whether a box's style has nothing [`sprig_flow::compute_leaf_layout`] resolves: no padding, border, size, min or
/// max size or aspect ratio, and visible overflow, so it lays out as [`plain_leaf_layout`] has it. Then returns
/// whether it may be collapsed through: when it's a block in flow that doesn't contain its layout or paint.
fn plain_style(style: &sprig_flow::Style) -> Option<bool> {
    use sprig_flow::CoreStyle;
    let zero = sprig_flow::LengthPercentage::length(0.0);
    let auto = sprig_flow::Dimension::auto();
    let none = |r: &sprig_flow::Rect<sprig_flow::LengthPercentage>| [r.left, r.right, r.top, r.bottom] == [zero; 4];
    let auto_size = |s: &sprig_flow::Size<sprig_flow::Dimension>| [s.width, s.height] == [auto; 2];
    let auto = sprig_flow::LengthPercentageAuto::auto();
    let auto_limit = |s: &sprig_flow::Size<sprig_flow::LengthPercentageAuto>| [s.width, s.height] == [auto; 2];
    let plain = none(&style.padding)
        && none(&style.border)
        && auto_size(&style.size)
        && auto_limit(&style.min_size)
        && auto_limit(&style.max_size)
        && style.aspect_ratio.is_none()
        && style.overflow.x == sprig_flow::Overflow::Visible
        && style.overflow.y == sprig_flow::Overflow::Visible;
    plain.then(|| {
        style.is_block()
            && !style.position().is_out_of_flow()
            && !style.contain().establishes_independent_formatting_context()
    })
}

/// [`sprig_flow::compute_leaf_layout`] for a box with a plain style (see [`plain_style`]), as a text leaf's is: no
/// padding, border or size of its own, so it's as big as it's known to be, or else as it measures. A
/// `collapsible` one (a block) with no height is collapsed through; a text leaf, displayed as flex, never is.
fn plain_leaf_layout(
    inputs: sprig_flow::LayoutInput,
    collapsible: bool,
    measure: impl FnOnce(sprig_flow::Size<Option<f32>>, sprig_flow::Size<AvailableSpace>) -> sprig_flow::Size<f32>,
) -> sprig_flow::LayoutOutput {
    let known = inputs.known_dimensions;
    let compute = inputs.run_mode == sprig_flow::RunMode::ComputeSize;
    let kept_open = !collapsible || known.height.is_some_and(|h| h > 0.0);
    let mut measured_height = None;
    let (width, height) = match (known.width, known.height) {
        (Some(w), Some(h)) if compute && kept_open => (w, h),
        _ => {
            let avail = sprig_flow::Size {
                width: known
                    .width
                    .map_or(inputs.available_space.width, AvailableSpace::Definite),
                height: known
                    .height
                    .map_or(inputs.available_space.height, AvailableSpace::Definite),
            };
            let m = measure(if compute { known } else { sprig_flow::Size::NONE }, avail);
            measured_height = Some(m.height);
            (
                known.width.unwrap_or(m.width + 0.0),
                known.height.unwrap_or(m.height + 0.0).max(0.0),
            )
        }
    };
    let size = sprig_flow::Size {
        width: width.max(0.0),
        height: height.max(0.0),
    };
    sprig_flow::LayoutOutput {
        size,
        margins_can_collapse_through: !kept_open && size.height == 0.0 && measured_height == Some(0.0),
        ..sprig_flow::LayoutOutput::DEFAULT
    }
}

/// Whether a box is asked for its min- or max-content width: a grid item's contribution to its column.
fn intrinsic_width(input: &sprig_flow::LayoutInput) -> bool {
    input.run_mode == sprig_flow::RunMode::ComputeSize
        && input.axis == sprig_flow::RequestedAxis::Horizontal
        && input.known_dimensions.width.is_none()
        && matches!(
            input.available_space.width,
            AvailableSpace::MinContent | AvailableSpace::MaxContent
        )
}

/// How wide grid item `n`'s min- and max-content width may be without moving anything: its column's width, less
/// its margins, when the grid's columns are shared out whatever its items' widths, as long as each fits its
/// column (see [`shared_column`]).
fn grid_column(
    boxes: &Boxes,
    n: sprig_flow::NodeId,
    grids: &mut Vec<(sprig_flow::NodeId, Option<f32>)>,
) -> Option<f32> {
    let grid = boxes.parent(n)?;
    let width = match grids.iter().find(|g| g.0 == grid) {
        Some(g) => g.1,
        None => {
            let w = shared_column(boxes, grid);
            grids.push((grid, w));
            w
        }
    }?;
    let margin = boxes.layout(n).margin;
    Some(width - margin.left - margin.right)
}

/// How far apart a grid's columns may be, and how far from filling it, as their positions add up, to be taken as
/// its fr shares. (Were every column instead held this little wider than its share by its items, this is about
/// the most that taking them as shares could put one out.)
const COLUMN_SLACK: f32 = 0.01;

/// The width of each of `grid`'s columns, when the columns are shared out whatever its items' widths, as long as
/// each item's minimum contribution fits its column. That's so when the columns are all the same
/// `minmax(auto, Nfr)` (`1fr` and the like), the grid was always given the width it has, and every item spans one
/// column: then the columns take the fr share unless an item's minimum contribution is wider, so if they came
/// out equal and filled the grid, they took it, and do again with any contributions that fit.
fn shared_column(boxes: &Boxes, grid: sprig_flow::NodeId) -> Option<f32> {
    let style = boxes.style(grid);
    if style.display != sprig_flow::Display::Grid {
        return None;
    }
    let mut first = None;
    let mut shared = |t: &sprig_flow::TrackSizingFunction| {
        *first.get_or_insert(*t) == *t && t.min.is_auto() && t.max.is_fr() && t.max.into_raw().value() >= 1.0
    };
    for c in &style.grid_template_columns {
        let ok = match c {
            sprig_flow::GridTemplateComponent::Single(t) => shared(t),
            sprig_flow::GridTemplateComponent::Repeat(r) => {
                matches!(r.count, sprig_flow::RepetitionCount::Count(_)) && r.tracks.iter().all(&mut shared)
            }
        };
        if !ok {
            return None;
        }
    }
    let one_column = |p: &sprig_flow::Line<sprig_flow::GridPlacement>| {
        use sprig_flow::GridPlacement::{Auto, Line, Span};
        matches!(
            (&p.start, &p.end),
            (Auto | Line(_) | Span(1), Auto) | (Auto | Line(_), Span(1)) | (Auto, Line(_))
        )
    };
    let in_flow = |s: &sprig_flow::Style| !s.position.is_out_of_flow() && s.display != sprig_flow::Display::None;
    if !boxes
        .kids_of(grid)
        .iter()
        .map(|&k| boxes.style(k))
        .all(|s| !in_flow(s) || one_column(&s.grid_column))
    {
        return None;
    }
    // Laid out on the uniform path, whose columns are each the share it worked out.
    if let Some(width) = boxes.uniform_column(grid) {
        let l = boxes.layout(grid);
        return boxes
            .given_width(grid)
            .is_some_and(|w| w == l.size.width)
            .then_some(width);
    }
    let sprig_flow::DetailedLayoutInfo::Grid(info) = boxes.detailed(grid) else {
        return None;
    };
    let columns = &info.columns;
    if columns.negative_implicit_tracks != 0
        || columns.positive_implicit_tracks != 0
        || !columns.collapsed_tracks.is_empty()
    {
        return None;
    }
    let (start, end) = (columns.positions.first()?.start, columns.positions.last()?.end);
    let (mut narrowest, mut widest) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in &columns.positions {
        narrowest = narrowest.min(p.end - p.start);
        widest = widest.max(p.end - p.start);
    }
    let l = boxes.layout(grid);
    let content =
        l.size.width - l.border.left - l.border.right - l.padding.left - l.padding.right - l.scrollbar_size.width;
    let given = boxes.given_width(grid).is_some_and(|w| w == l.size.width);
    (given && widest - narrowest <= COLUMN_SLACK && (end - start - content).abs() <= COLUMN_SLACK).then_some(narrowest)
}

struct Builder<'a> {
    tree: &'a Tree,
    styles: &'a Styles,
    engine: &'a mut TextEngine,
    viewport: Viewport,
    br: Option<Atom>,
    replaced: Replaced,
    built: &'a mut Built,
    /// Children of the elements being built, innermost last: each element's are on top while it's built.
    kids: Vec<sprig_flow::NodeId>,
    /// Reused for every leaf's text.
    scratch: InlineBuilder,
    /// Boxes styled from a computed style, by its address, most recent first: an element sharing one (its
    /// lengths absolute, as each of these is) is styled as the box was, without making or comparing a sprig-flow
    /// style again. Pages repeat a few in turn (a card, its label, its value, its button).
    like: [Option<(usize, sprig_flow::NodeId)>; LIKE],
    /// The first anonymous text leaf, every one of which has the default style.
    anonymous: Option<sprig_flow::NodeId>,
}

/// How many computed styles [`Builder::like`] remembers boxes for.
const LIKE: usize = 8;

/// A new box's sprig-flow style: its own, or the one another box has. (Made and moved once per box: boxing the
/// style would allocate for every one.)
#[allow(clippy::large_enum_variant)]
enum Styled {
    Own(sprig_flow::Style),
    Like(sprig_flow::NodeId),
}

/// Elements whose children aren't laid out: a `canvas` or a `lottie`, whose children are fallback content, an `img`,
/// and an `svg`, whose children are its drawing. And an `input`, whose text box is centered in it top to bottom, as in
/// browsers, whatever its display.
#[derive(Clone, Copy)]
struct Replaced {
    canvas: Option<Atom>,
    input: Option<Atom>,
    svg: Option<Atom>,
    lottie: Option<Atom>,
    img: Option<Atom>,
    width: Option<Atom>,
    height: Option<Atom>,
    viewbox: Option<Atom>,
}

impl Replaced {
    fn new(atoms: &Atoms) -> Replaced {
        Replaced {
            canvas: atoms.get("canvas"),
            input: atoms.get("input"),
            svg: atoms.get("svg"),
            lottie: atoms.get("lottie"),
            img: atoms.get("img"),
            width: atoms.get("width"),
            height: atoms.get("height"),
            viewbox: atoms.get("viewbox"),
        }
    }

    /// Whether `node` is an `svg` or a `lottie`, whose size its attributes give when its style doesn't.
    fn sized_by_attributes(&self, tree: &Tree, node: NodeId) -> bool {
        tree.element(node).is_some_and(|e| {
            (self.svg.is_some() && Some(e.tag) == self.svg) || (self.lottie.is_some() && Some(e.tag) == self.lottie)
        })
    }

    /// Whether `node` is an `img`, sized by its image.
    fn is_img(&self, tree: &Tree, node: NodeId) -> bool {
        self.img.is_some() && tree.element(node).is_some_and(|e| Some(e.tag) == self.img)
    }

    /// Whether `node` is an `input`.
    fn is_input(&self, tree: &Tree, node: NodeId) -> bool {
        self.input.is_some() && tree.element(node).is_some_and(|e| Some(e.tag) == self.input)
    }

    /// Whether `node`'s box is styled apart from others with the same computed style (see [`Builder::like`]).
    fn own_style(&self, tree: &Tree, node: NodeId) -> bool {
        self.sized_by_attributes(tree, node) || self.is_input(tree, node) || self.is_img(tree, node)
    }

    fn is(&self, tree: &Tree, node: NodeId) -> bool {
        tree.element(node).is_some_and(|e| {
            Some(e.tag) == self.canvas
                || (self.svg.is_some() && Some(e.tag) == self.svg)
                || (self.lottie.is_some() && Some(e.tag) == self.lottie)
                || (self.img.is_some() && Some(e.tag) == self.img)
        })
    }

    /// The element's sprig-flow style. An svg takes its size from its `width` and `height` attributes where CSS
    /// leaves it auto, and its aspect ratio from its `viewBox`; without either, it's 300 by 150, as in browsers.
    /// A lottie sizes the same way, without a viewBox (its animation fits in whatever box it gets). An img takes
    /// its size from its `width` and `height` attributes, then from its image's natural size
    /// ([`Styles::natural_sizes`]), and its aspect ratio from the image (or both attributes); one with neither is
    /// empty.
    fn style(
        &self,
        tree: &Tree,
        node: NodeId,
        styles: &Styles,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        rel: &mut Relative,
    ) -> sprig_flow::Style {
        let mut t = to_flow(style, ctx, node, rel);
        if self.is_img(tree, node) {
            self.img_size(tree, node, styles.natural_sizes.get(&node).copied(), &mut t);
            return t;
        }
        if self.is_input(tree, node) && matches!(t.display, sprig_flow::Display::Block | sprig_flow::Display::FlowRoot)
        {
            t.display = sprig_flow::Display::Flex;
            t.flex_direction = sprig_flow::FlexDirection::Column;
            t.justify_content = sprig_flow::AlignContent::CENTER;
            t.align_items = sprig_flow::AlignItems::STRETCH;
        }
        let Some(e) = tree.element(node).filter(|_| self.sized_by_attributes(tree, node)) else {
            return t;
        };
        let attr = |a: Option<Atom>| a.and_then(|a| e.attr(a)).map(|a| a.value.as_str());
        let ratio = attr(self.viewbox).filter(|_| Some(e.tag) == self.svg).and_then(|v| {
            let n: Vec<f32> = v
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().ok())
                .collect::<Option<_>>()?;
            (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| n[2] / n[3])
        });
        for (size, a, fallback) in [
            (&mut t.size.width, self.width, 300.0),
            (&mut t.size.height, self.height, 150.0),
        ] {
            if size.is_auto() {
                match attr(a).and_then(svg_length) {
                    Some(d) => *size = d,
                    None if ratio.is_none() => *size = sprig_flow::Dimension::length(fallback),
                    None => {}
                }
            }
        }
        if t.aspect_ratio.is_none() && !(definite(t.size.width) && definite(t.size.height)) {
            t.aspect_ratio = ratio;
        }
        t
    }
}

impl Replaced {
    /// An img's size where CSS leaves it auto (see [`Replaced::style`]).
    fn img_size(&self, tree: &Tree, node: NodeId, natural: Option<(f32, f32)>, t: &mut sprig_flow::Style) {
        let value = |a: Option<Atom>| {
            let e = tree.element(node)?;
            a.and_then(|a| e.attr(a)).map(|a| a.value.as_str())
        };
        let (vw, vh) = (value(self.width), value(self.height));
        let (aw, ah) = (vw.and_then(svg_length), vh.and_then(svg_length));
        // Pixels, not percentages, give a ratio.
        let px = |v: Option<&str>| {
            v.filter(|v| !v.trim().ends_with('%'))
                .and_then(|v| v.trim().trim_end_matches("px").trim().parse::<f32>().ok())
        };
        let ratio = natural
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .map(|(w, h)| w / h)
            .or_else(|| match (px(vw), px(vh)) {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(w / h),
                _ => None,
            });
        if t.size.width.is_auto()
            && let Some(w) = aw
        {
            t.size.width = w;
        }
        if t.size.height.is_auto()
            && let Some(h) = ah
        {
            t.size.height = h;
        }
        if t.size.width.is_auto() && t.size.height.is_auto() {
            let (w, h) = natural.unwrap_or((0.0, 0.0));
            t.size.width = sprig_flow::Dimension::length(w);
            t.size.height = sprig_flow::Dimension::length(h);
        }
        if t.aspect_ratio.is_none() && !(definite(t.size.width) && definite(t.size.height)) {
            t.aspect_ratio = ratio;
        }
    }
}

/// Whether a sprig-flow size is given (a length or a percentage), not auto.
fn definite(d: sprig_flow::Dimension) -> bool {
    !d.is_auto()
}

/// An svg's `width` or `height`: a number of pixels, with or without `px`, or a percentage.
fn svg_length(v: &str) -> Option<sprig_flow::Dimension> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .map(|p| sprig_flow::Dimension::percent(p / 100.0));
    }
    let n: f32 = v.strip_suffix("px").unwrap_or(v).trim().parse().ok()?;
    (n >= 0.0).then(|| sprig_flow::Dimension::length(n))
}

/// Reads the computed sprig-flow tree back out into page coordinates.
struct Walk<'a> {
    boxes: &'a Boxes,
    leaves: &'a mut [Leaf],
    engine: &'a mut TextEngine,
    styles: &'a Styles,
    out: &'a mut LayoutResult,
    /// In-flow and positioned children of the boxes being read, innermost last.
    flow: &'a mut Vec<Item>,
    positioned: &'a mut Vec<Item>,
    /// Boxes with a `z-index`, on their way up to the stacking context they're drawn in.
    lifted: &'a mut Vec<Lift>,
    /// The lowest margin edge seen, for automatic page heights.
    bottom: f32,
    /// The lowest margin edge of what [`Walk::reread`] checked, as it was.
    was: f32,
    /// How deep the boxes being read are (the root element's at 0), and whether a box they're in clips them, so
    /// that they don't reach the page's bottom (see [`clips_page`]).
    depth: u32,
    clipped: bool,
    /// Where the next text read out goes in the result's texts. A whole readout writes over the last one's,
    /// which it keeps until the end (see [`Walk::text`]).
    texts: usize,
    /// The texts of the layout the last pass made, for a whole readout to take those that stay the same from
    /// (see [`Walk::text`]); empty otherwise.
    last: &'a mut [TextLayout],
}

/// A box with a `z-index` on its way up to the stacking context it's drawn in (see [`Walk::collect`]).
#[derive(Clone, Copy, Debug)]
struct Lift {
    z: i32,
    item: Item,
}

/// Whether a box with style `s` keeps the boxes with a `z-index` inside it, rather than letting them up to be
/// drawn with its siblings: it's a stacking context (it has a `z-index` itself, `z`, or is drawn through a layer, a
/// transform, a clip path, a mask or an effect, or is fixed), or it clips them. A clip stopping them is Sprig's
/// own: in CSS a box above a scroll container's later siblings is still clipped by it, so it's kept inside.
fn keeps_lifted(s: &ComputedStyle, z: bool) -> bool {
    z || s.position == Position::Fixed || s.contain.paint || s.contain.layout || s.clips() || stacks(s)
}

/// An outermost box [`Layouter::reread`] reads again: where the box holding it is, how deep it is, and whether a
/// box it's in clips it (see [`Walk`]).
#[derive(Clone, Copy, Debug)]
struct Top {
    node: sprig_flow::NodeId,
    origin: (f32, f32),
    depth: u32,
    clipped: bool,
}

/// Whether element `dom`, `depth` boxes deep, keeps what's in it from reaching an automatic page's bottom: it
/// clips its overflow, as a scroll container does (a box that clips one way scrolls the other), or by paint
/// containment. The root element and its body, at depth 0 and 1, don't: their overflow is the viewport's.
fn clips_page(styles: &Styles, dom: NodeId, depth: u32) -> bool {
    depth >= 2 && styles.get(dom).is_some_and(ComputedStyle::clips)
}

impl Walk<'_> {
    /// Takes `y` as a bottom the page reaches, unless a box clips it.
    fn reach(&mut self, y: f32) {
        if !self.clipped {
            self.bottom = self.bottom.max(y);
        }
    }

    /// Enters element `dom`'s box, at the current depth: returns the depth and clipping to go back to.
    fn enter(&mut self, dom: NodeId) -> (u32, bool) {
        let was = (self.depth, self.clipped);
        self.clipped |= clips_page(self.styles, dom, self.depth);
        self.depth += 1;
        was
    }

    /// Records `node`'s descendants, and its children in paint order as a run of items, which it returns.
    ///
    /// The items are a tree for paint and hit testing, not the document's: an out-of-flow box is read under its
    /// containing block (sprig-flow places it against that box's border box), so it's clipped and scrolled by
    /// what holds it and not by the boxes between. A box with a `z-index` goes further up, to the nearest box
    /// that [`keeps_lifted`] it (`keeps`, for `node`), where the boxes lifted to it are drawn by `z-index`,
    /// those below 0 under its in-flow content and the rest over its positioned boxes.
    fn collect(&mut self, node: sprig_flow::NodeId, origin: (f32, f32), keeps: bool) -> Range<u32> {
        let (flow, positioned, lifted) = (self.flow.len(), self.positioned.len(), self.lifted.len());
        let boxes = self.boxes;
        // A flex or grid item's `z-index` counts when it isn't positioned, too.
        let items_stack = matches!(
            boxes.style(node).display,
            sprig_flow::Display::Flex | sprig_flow::Display::Grid
        );
        let kids = boxes.kids_of(node);
        let in_flow = kids.iter().filter(|&&k| !boxes.out_of_flow(k));
        for &child in in_flow.chain(boxes.hoisted_of(node)) {
            let l = boxes.layout(child);
            let rect = Rect::new(
                origin.0 + l.location.x,
                origin.1 + l.location.y,
                l.size.width,
                l.size.height,
            );
            let fixed = boxes.style(child).position == sprig_flow::Position::Fixed;
            // A fixed box is the viewport's, and doesn't make the page longer.
            if !fixed {
                self.reach(rect.bottom() + l.margin.bottom.max(0.0));
            }
            let kind = boxes.kind(child);
            match kind {
                Kind::Document => {}
                Kind::Text(i) => {
                    let index = self.text(i, rect, false, None);
                    self.flow.push(Item::Text(index));
                }
                Kind::Element(dom) | Kind::TextBox(dom, _) => {
                    let index = self.out.boxes.len();
                    let border = [l.border.top, l.border.right, l.border.bottom, l.border.left];
                    let padding = [l.padding.top, l.padding.right, l.padding.bottom, l.padding.left];
                    self.out.boxes.push(BoxLayout {
                        node: dom,
                        rect,
                        border,
                        padding,
                        children: 0..0,
                    });
                    if let Some(slot) = self.out.by_node.get_mut(dom.index()) {
                        *slot = Some(index as u32);
                    }
                    let style = self.styles.get(dom);
                    let positioned = style.is_some_and(|s| s.position.positioned());
                    let z = style
                        .and_then(|s| s.z_index)
                        .filter(|_| positioned || (items_stack && !boxes.out_of_flow(child)));
                    let back = self.enter(dom);
                    self.clipped |= fixed;
                    let items = if let Kind::TextBox(_, leaf) = kind {
                        // The text fills the content box's width, as an anonymous block child would, and is as
                        // tall as its lines.
                        let content = rect.inset(border).inset(padding);
                        let text = match self.leaves[leaf].place {
                            None => self.text(leaf, content, true, None),
                            Some(place) => self.flex_text(leaf, content, place, None),
                        };
                        let at = self.out.items.len() as u32;
                        self.out.items.push(Item::Text(text));
                        at..at + 1
                    } else {
                        // The root element is the page's stacking context.
                        let root = matches!(boxes.kind(node), Kind::Document);
                        let keeps = root || style.is_some_and(|s| keeps_lifted(s, z.is_some()));
                        self.collect(child, (rect.x, rect.y), keeps)
                    };
                    (self.depth, self.clipped) = back;
                    self.out.boxes[index].children = items;
                    let item = Item::Box(index);
                    match z {
                        Some(z) => self.lifted.push(Lift { z, item }),
                        None if positioned => self.positioned.push(item),
                        None => self.flow.push(item),
                    }
                }
            }
        }
        // Children are done (theirs went out first): this node's go out together.
        let start = self.out.items.len() as u32;
        // Those lifted to it, by `z-index` and then in the order they were read (sorted stably: a box is read
        // before what's in it, but lifted after, so its index orders them).
        let raised = if keeps && self.lifted.len() > lifted {
            let order = |l: &Lift| match l.item {
                Item::Box(b) => b,
                Item::Text(_) => usize::MAX,
            };
            self.lifted[lifted..].sort_by_key(|l| (l.z, order(l)));
            let below = self.lifted[lifted..].partition_point(|l| l.z < 0);
            let out = &mut *self.out;
            out.items
                .extend(self.lifted[lifted..lifted + below].iter().map(|l| l.item));
            lifted + below
        } else {
            self.lifted.len()
        };
        if boxes.has_floats() {
            // Floats paint over the in-flow blocks beside them (CSS 2.2 appendix E), so they go after them.
            let out = &mut *self.out;
            let styles = self.styles;
            let floated = |item: &Item| match *item {
                Item::Box(b) => styles.get(out.boxes[b].node).is_some_and(|s| s.float != Float::None),
                Item::Text(_) => false,
            };
            let items = &self.flow[flow..];
            let order = items
                .iter()
                .filter(|i| !floated(i))
                .chain(items.iter().filter(|i| floated(i)));
            out.items.extend(order.copied());
            self.flow.truncate(flow);
        } else {
            self.out.items.extend(self.flow.drain(flow..));
        }
        self.out.items.extend(self.positioned.drain(positioned..));
        if keeps {
            self.out.items.extend(self.lifted[raised..].iter().map(|l| l.item));
            self.lifted.truncate(lifted);
        }
        start..self.out.items.len() as u32
    }

    /// Reads `node`, a child of the box whose border box is at `origin`, and what's under it into the result
    /// again, in place: the tree has the shape it had when the result was read, so every box and text has the
    /// index it had. With `check`, it only finds whether it can: each text has its index and is styled by the
    /// nodes it was. Otherwise it puts the boxes that moved in `moved` and the texts that changed in `texts`.
    fn reread(
        &mut self,
        node: sprig_flow::NodeId,
        origin: (f32, f32),
        check: bool,
        moved: &mut Vec<NodeId>,
        texts: &mut Vec<usize>,
    ) -> bool {
        let boxes = self.boxes;
        let l = boxes.layout(node);
        let rect = Rect::new(
            origin.0 + l.location.x,
            origin.1 + l.location.y,
            l.size.width,
            l.size.height,
        );
        // Margins are as they were (see [`Layouter::reread`]).
        let margin = l.margin.bottom.max(0.0);
        let fixed = boxes.style(node).position == sprig_flow::Position::Fixed;
        if !check && !fixed {
            self.reach(rect.bottom() + margin);
        }
        match boxes.kind(node) {
            Kind::Document => false,
            Kind::Text(i) => {
                let Walked::Text { index, .. } = self.leaves[i].walked else {
                    return false;
                };
                let t = index as usize;
                if check
                    && !self.clipped
                    && let Some(old) = self.out.texts.get(t)
                {
                    self.was = self.was.max(old.rect.bottom() + margin);
                }
                self.retext_at(t, i, check, texts, |w| w.text(i, rect, false, Some(t)))
            }
            Kind::Element(dom) | Kind::TextBox(dom, _) => {
                let Some(index) = self.out.box_index(dom) else {
                    return false;
                };
                let border = [l.border.top, l.border.right, l.border.bottom, l.border.left];
                let padding = [l.padding.top, l.padding.right, l.padding.bottom, l.padding.left];
                let b = &mut self.out.boxes[index];
                if check && !self.clipped && !fixed {
                    self.was = self.was.max(b.rect.bottom() + margin);
                }
                if !check && (b.rect != rect || b.border != border || b.padding != padding) {
                    (b.rect, b.border, b.padding) = (rect, border, padding);
                    moved.push(dom);
                }
                let back = self.enter(dom);
                self.clipped |= fixed;
                let ok = if let Kind::TextBox(_, leaf) = boxes.kind(node) {
                    let at = self.out.boxes[index].children.start as usize;
                    let Some(&Item::Text(t)) = self.out.items.get(at) else {
                        return false;
                    };
                    if check
                        && !self.clipped
                        && let Some(old) = self.out.texts.get(t)
                    {
                        self.was = self.was.max(old.rect.bottom());
                    }
                    let content = rect.inset(border).inset(padding);
                    let place = self.leaves[leaf].place;
                    self.retext_at(t, leaf, check, texts, |w| match place {
                        None => w.text(leaf, content, true, Some(t)),
                        Some(p) => w.flex_text(leaf, content, p, Some(t)),
                    })
                } else {
                    // As [`Walk::collect`] reads them: the in-flow children, then the boxes it holds.
                    let kids = boxes.kids_of(node).iter().filter(|&&k| !boxes.out_of_flow(k));
                    kids.chain(boxes.hoisted_of(node))
                        .all(|&k| self.reread(k, (rect.x, rect.y), check, moved, texts))
                };
                (self.depth, self.clipped) = back;
                ok
            }
        }
    }

    /// Lays text `t`, leaf `leaf`'s, out again with `lay`, putting it in `texts` if it changed; with `check`, only
    /// finds whether it can (see [`Walk::reread`]).
    fn retext_at(
        &mut self,
        t: usize,
        leaf: usize,
        check: bool,
        texts: &mut Vec<usize>,
        lay: impl FnOnce(&mut Self) -> usize,
    ) -> bool {
        let Some(old) = self.out.texts.get(t) else {
            return false;
        };
        let leaf = &self.leaves[leaf];
        if check {
            return old.owner == leaf.owner
                && (old.content.is(&leaf.content) || same_nodes(&old.content, &leaf.content));
        }
        // The new content and paragraph were made while the old were held, so they're elsewhere if they're new.
        let was = (
            old.rect,
            old.content.as_ptr(),
            old.paragraph.as_ptr(),
            old.align,
            old.align_width,
        );
        lay(self);
        let new = &self.out.texts[t];
        let now = (
            new.rect,
            new.content.as_ptr(),
            new.paragraph.as_ptr(),
            new.align,
            new.align_width,
        );
        if now != was {
            texts.push(t);
        }
        true
    }

    /// Lays out leaf `i`'s text where a flex row with content box `c` would put it as its one item, and records it
    /// (at index `at` of the texts, or after them).
    fn flex_text(&mut self, i: usize, c: Rect, place: Place, at: Option<usize>) -> usize {
        let start = sprig_text::TextAlign::Start;
        // Its max-content width, shrunk to the row but not past its min-content width (see `Leaf::flex_width`):
        // its unwrapped paragraph's, which it keeps (so a walk after the first needn't look it up), unless it has
        // right-to-left lines.
        let unwrapped = self.leaves[i]
            .fitting(self.engine, None)
            .map(|p| (p.content_width, p.height));
        let leaf = &self.leaves[i];
        let (text, runs) = (&leaf.content.text, &leaf.content.runs);
        let (max, max_h) = match unwrapped {
            Some(size) => size,
            None => self.engine.measure(text, runs, &leaf.params(None, start)),
        };
        let (w, h) = if leaf.wrap && c.w < max {
            let min = match leaf.min_content {
                Some(m) => m,
                None => self.engine.min_content_width(text, runs, Some(leaf.line_height)),
            };
            let w = c.w.max(min).min(max);
            (w, self.engine.measure(text, runs, &leaf.params(Some(w), start)).1)
        } else {
            (max, max_h)
        };
        let x = c.x + (c.w - w) * place.justify;
        let rect = match place.align {
            None => Rect::new(x, c.y, w, c.h),
            Some(a) => Rect::new(x, c.y + (c.h - h) * a, w, h),
        };
        self.reach(rect.bottom());
        let index = self.text(i, rect, false, at);
        // It's placed by its widths, not where its box puts it.
        self.leaves[i].walked = Walked::None;
        index
    }

    /// Lays out leaf `i`'s text in `rect` and records it (at index `at` of the texts, or after them); with `fit`,
    /// the rect is as tall as the lines.
    fn text(&mut self, i: usize, mut rect: Rect, fit: bool, at: Option<usize>) -> usize {
        let leaf = &mut self.leaves[i];
        let index = at.unwrap_or(self.texts);
        if at.is_none() {
            self.texts += 1;
        }
        let was = std::mem::replace(&mut leaf.read, index as u32);
        leaf.walked = Walked::Text {
            index: index as u32,
            rect,
        };
        // The same text there before, with the same lines (moved, or resized without wrapping differently): only
        // where it is changes, and what it shares stays shared without counting it again.
        if let Some(old) = self.out.texts.get_mut(index)
            && old.owner == leaf.owner
            && old.content.is(&leaf.content)
            && leaf
                .fitting(self.engine, Some(rect.w + 1e-3))
                .is_some_and(|p| old.paragraph.is(p))
        {
            if fit {
                rect.h = old.paragraph.height;
                if !self.clipped {
                    self.bottom = self.bottom.max(rect.bottom());
                }
            }
            old.rect = rect;
            old.align = leaf.align;
            old.align_width = rect.w + 1e-3;
            return index;
        }
        // The same text in the last pass's layout, with the same lines: handed on as it is, without counting
        // again who holds what it shares (that layout keeps where they were, to compare; see [`Held::Lent`]).
        if let Some(old) = self.last.get_mut(was as usize)
            && old.owner == leaf.owner
            && old.content.is(&leaf.content)
            && leaf
                .fitting(self.engine, Some(rect.w + 1e-3))
                .is_some_and(|p| old.paragraph.is(p))
        {
            let (content, paragraph) = (old.content.lend(), old.paragraph.lend());
            if fit {
                rect.h = paragraph.height;
                if !self.clipped {
                    self.bottom = self.bottom.max(rect.bottom());
                }
            }
            let t = TextLayout {
                owner: leaf.owner,
                rect,
                content,
                paragraph,
                align: leaf.align,
                align_width: rect.w + 1e-3,
            };
            match self.out.texts.get_mut(index) {
                Some(old) => *old = t,
                None => self.out.texts.push(t),
            }
            return index;
        }
        let (paragraph, align) = leaf.paragraph(self.engine, rect);
        if fit {
            rect.h = paragraph.height;
            if !self.clipped {
                self.bottom = self.bottom.max(rect.bottom());
            }
        }
        let t = TextLayout {
            owner: leaf.owner,
            rect,
            content: leaf.content.clone().into(),
            paragraph: paragraph.into(),
            align,
            align_width: rect.w + 1e-3,
        };
        match self.out.texts.get_mut(index) {
            Some(old) => *old = t,
            None => self.out.texts.push(t),
        }
        index
    }
}

/// Whether two contents of a text are styled by the same nodes, in its runs and spans, so its paint can be
/// patched from one to the other.
pub fn same_nodes(a: &InlineText, b: &InlineText) -> bool {
    a.run_styles
        .iter()
        .map(|r| r.node)
        .eq(b.run_styles.iter().map(|r| r.node))
        && a.spans.iter().map(|s| s.node).eq(b.spans.iter().map(|s| s.node))
}

/// Whether an element with style `s` is inline content: `display: inline`, not floated and not absolutely
/// positioned (floating or positioning makes a box block-level whatever its display).
fn joins_runs(s: &ComputedStyle) -> bool {
    s.display == Display::Inline && s.float == Float::None && !s.position.out_of_flow()
}

impl Builder<'_> {
    /// Builds the sprig-flow node for a rendered element, or `None` for text and `display: none`. Inline elements
    /// that get here (at the root, or as flex and grid items) are block-level.
    fn element(&mut self, node: NodeId) -> Option<sprig_flow::NodeId> {
        let replaced = self.replaced.is(self.tree, node);
        let style = self.styles.get(node)?;
        if style.display == Display::None {
            return None;
        }
        let first_leaf = self.built.leaves.len() as u32;
        let inline_runs = matches!(style.display, Display::Block | Display::FlowRoot | Display::Inline);
        let place = flex_place(style).filter(|_| !self.built.plain_flex);
        let base = self.kids.len();
        let mut run: Option<(NodeId, NodeId)> = None;
        let mut blocks = false;
        for child in self.tree.children(node) {
            if replaced {
                break;
            }
            let child_style = self.styles.get(child);
            let is_text = matches!(&self.tree.node(child).kind, NodeKind::Text(_));
            // A canvas or an svg is never part of a text run, nor is a float: floating makes a box block-level.
            let is_inline = child_style.is_some_and(joins_runs) && !self.replaced.is(self.tree, child);
            if is_text || (is_inline && inline_runs) {
                run = Some((run.map_or(child, |r| r.0), child));
                continue;
            }
            if child_style.is_none_or(|s| s.display == Display::None) {
                continue;
            }
            blocks = true;
            self.flush(node, run.take());
            if let Some(n) = self.element(child) {
                self.kids.push(n);
            }
        }
        let ctx = style.length_ctx(self.styles.root, (self.viewport.width, self.viewport.height));
        let mut rel = Relative::default();
        // A block of nothing but inline content is that content's leaf. (Not when it scrolls or clips: sprig-flow
        // lays out scroll containers' contents its own way.)
        let visible = style.overflow_x == Overflow::Visible && style.overflow_y == Overflow::Visible;
        if !blocks
            && (inline_runs || place.is_some())
            && visible
            && let Some(run) = run
            && let Some(c) = self.leaf_content(node, run)
        {
            let (styled, key) = match self.liked(style) {
                Some(like) => (Styled::Like(like), None),
                None => {
                    let ts = to_flow(style, &ctx, node, &mut rel);
                    self.built.boxes.set_calcs(node.index(), &ctx, &rel.calcs);
                    if rel.viewport {
                        self.built.uses_viewport(node);
                    }
                    (Styled::Own(ts), absolute(&rel).then_some(style))
                }
            };
            let n = self.new_leaf(node, run, c, styled, |leaf| Kind::TextBox(node, leaf));
            if let Some(style) = key {
                self.remember(style, n);
            }
            if let Some(leaf) = self.built.leaves.last_mut() {
                leaf.place = place;
            }
            if let Some(info) = self.built.info.get_mut(node.index()) {
                info.flow = Some(n);
                info.display = Some(style.display);
                info.floated = style.float != Float::None;
                info.leaves = first_leaf..self.built.leaves.len() as u32;
                info.flex_text = place.is_some();
            }
            return Some(n);
        }
        self.flush(node, run.take());

        let sized = self.replaced.own_style(self.tree, node);
        let n = match self.liked(style).filter(|_| !sized) {
            Some(like) => self
                .built
                .boxes
                .node_like(like, Kind::Element(node), &self.kids[base..]),
            None => {
                let ts = self.replaced.style(self.tree, node, self.styles, style, &ctx, &mut rel);
                self.built.boxes.set_calcs(node.index(), &ctx, &rel.calcs);
                if rel.viewport {
                    self.built.uses_viewport(node);
                }
                let n = self.built.boxes.node(ts, Kind::Element(node), &self.kids[base..]);
                if absolute(&rel) && !sized {
                    self.remember(style, n);
                }
                n
            }
        };
        self.kids.truncate(base);
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.flow = Some(n);
            info.display = Some(style.display);
            info.floated = style.float != Float::None;
            info.leaves = first_leaf..self.built.leaves.len() as u32;
            info.flex_text = place.is_some();
        }
        Some(n)
    }

    /// Turns a run of inline content into an anonymous text leaf, unless it is only collapsible whitespace.
    fn flush(&mut self, owner: NodeId, run: Option<(NodeId, NodeId)>) {
        let Some(run) = run else { return };
        let Some(c) = self.leaf_content(owner, run) else {
            return;
        };
        let styled = match self.anonymous {
            Some(like) => Styled::Like(like),
            None => Styled::Own(sprig_flow::Style::default()),
        };
        let n = self.new_leaf(owner, run, c, styled, Kind::Text);
        self.anonymous.get_or_insert(n);
        self.kids.push(n);
    }

    /// A box styled from computed style `style` before, when its lengths were all absolute.
    fn liked(&self, style: &ComputedStyle) -> Option<sprig_flow::NodeId> {
        let key = std::ptr::from_ref(style) as usize;
        self.like.iter().flatten().find(|(k, _)| *k == key).map(|&(_, n)| n)
    }

    /// Remembers that box `n` was styled from computed style `style` alone.
    fn remember(&mut self, style: &ComputedStyle, n: sprig_flow::NodeId) {
        self.like.rotate_right(1);
        self.like[0] = Some((std::ptr::from_ref(style) as usize, n));
    }

    /// Makes a text leaf of `run` with its sprig-flow node, styled `style` and standing for `kind(leaf)`.
    fn new_leaf(
        &mut self,
        owner: NodeId,
        run: (NodeId, NodeId),
        c: LeafContent,
        style: Styled,
        kind: impl FnOnce(usize) -> Kind,
    ) -> sprig_flow::NodeId {
        let leaf = self.built.leaves.len();
        let mut next = Some(run.0);
        while let Some(n) = next {
            next = (n != run.1).then(|| self.tree.node(n).next_sibling()).flatten();
            if self.in_run(owner, n) {
                self.mark(n, leaf as u32);
            }
        }
        let n = match style {
            Styled::Own(style) => self.built.boxes.leaf(style, kind(leaf)),
            Styled::Like(like) => self.built.boxes.leaf_like(like, kind(leaf)),
        };
        self.built.leaves.push(Leaf {
            owner,
            node: n,
            run,
            content: c.content,
            stale: false,
            wrap: c.wrap,
            align: c.align,
            line_height: c.line_height,
            min_content: None,
            unwrapped: None,
            fresh: false,
            cached: false,
            retired: [None, None],
            cache: [None; 4],
            cache_next: 0,
            place: None,
            walked: Walked::None,
            read: NO_TEXT,
            dead: false,
        });
        n
    }

    /// Whether `node`, a child of `owner`, is inline content that joins a leaf: text, or an inline element
    /// unless `owner` lays its children out as flex or grid items.
    fn in_run(&self, owner: NodeId, node: NodeId) -> bool {
        match &self.tree.node(node).kind {
            NodeKind::Text(_) => true,
            NodeKind::Element(_) => {
                let inline_runs = self
                    .styles
                    .get(owner)
                    .is_some_and(|s| matches!(s.display, Display::Block | Display::FlowRoot | Display::Inline));
                inline_runs && self.styles.get(node).is_some_and(joins_runs)
            }
            NodeKind::Document => false,
        }
    }

    /// The text and settings of a leaf made of `run`, or `None` if it's only collapsible whitespace.
    fn leaf_content(&mut self, owner: NodeId, run: (NodeId, NodeId)) -> Option<LeafContent> {
        let style = self.styles.get(owner).expect("owner style");
        let mut b = std::mem::take(&mut self.scratch);
        b.clear();
        let mut next = Some(run.0);
        while let Some(n) = next {
            next = (n != run.1).then(|| self.tree.node(n).next_sibling()).flatten();
            if self.in_run(owner, n) {
                self.inline(n, owner, &mut b);
            }
        }
        // Copied into a spare content: the builder keeps its buffers for the next leaf.
        let mut content = self.spare_content();
        let c = Arc::get_mut(&mut content).expect("not shared");
        b.finish_into(&mut c.runs);
        let blank = b.text.trim_matches(' ').is_empty();
        c.text.clear();
        c.text.push_str(&b.text);
        c.run_styles.clear();
        c.run_styles.extend_from_slice(&b.styles);
        c.spans.clear();
        c.spans.extend_from_slice(&b.spans);
        self.scratch = b;
        if blank {
            self.built.spare.push_front(content);
            return None;
        }
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let font_line_height = self.engine.metrics(choice.font).2;
        Some(LeafContent {
            content,
            wrap: matches!(style.white_space, WhiteSpace::Normal | WhiteSpace::PreWrap),
            // Lines are set left to right: a right-to-left line starts at the right.
            align: match (style.text_align, style.direction) {
                (TextAlign::Left | TextAlign::LegacyLeft, _)
                | (TextAlign::Start, TextDirection::Ltr)
                | (TextAlign::End, TextDirection::Rtl) => sprig_text::TextAlign::Start,
                (TextAlign::Right | TextAlign::LegacyRight, _)
                | (TextAlign::End, TextDirection::Ltr)
                | (TextAlign::Start, TextDirection::Rtl) => sprig_text::TextAlign::End,
                (TextAlign::Center | TextAlign::LegacyCenter, _) => sprig_text::TextAlign::Center,
            },
            line_height: style.line_height_px(font_line_height),
        })
    }

    /// A leaf content to fill: a spare one nothing else holds, or a new one. One still held goes to the back, and
    /// the spares grow until the oldest are let go by the time they come round.
    fn spare_content(&mut self) -> Arc<InlineText> {
        match self.built.spare.pop_front() {
            Some(c) if Arc::strong_count(&c) == 1 && Arc::weak_count(&c) == 0 => c,
            Some(c) => {
                self.built.spare.push_back(c);
                Arc::default()
            }
            None => Arc::default(),
        }
    }

    /// Leaf `l`'s content when only the characters of its text changed, made without reading its run again: when
    /// nothing was restyled, and the leaf is one text node set in one run whose new text no white-space rule
    /// changes (see [`plain_text`]). It's the old content with the new text, as [`Builder::leaf_content`] would
    /// make it. `None` otherwise.
    fn retexted(&mut self, l: usize) -> Option<LeafContent> {
        if self.built.restyled {
            return None;
        }
        let leaf = &self.built.leaves[l];
        let (first, last) = leaf.run;
        let NodeKind::Text(t) = &self.tree.node(first).kind else {
            return None;
        };
        let old = &leaf.content;
        if first != last
            || old.runs.len() != 1
            || old.run_styles.len() != 1
            || !old.spans.is_empty()
            || !plain_text(t.as_bytes())
        {
            return None;
        }
        let (run, style) = (old.runs[0].clone(), old.run_styles[0]);
        // Text drawn in another case is made by reading it again.
        if self
            .styles
            .get(style.node)
            .is_none_or(|s| s.text_transform != TextTransform::None)
        {
            return None;
        }
        let (wrap, align, line_height) = (leaf.wrap, leaf.align, leaf.line_height);
        let mut content = self.spare_content();
        let c = Arc::get_mut(&mut content).expect("not shared");
        c.text.clear();
        c.text.push_small(t);
        c.runs.clear();
        c.runs.push(TextRun {
            range: 0..t.len(),
            ..run
        });
        c.run_styles.clear();
        c.run_styles.push(style);
        c.spans.clear();
        #[cfg(test)]
        {
            self.built.retexted += 1;
        }
        Some(LeafContent {
            content,
            wrap,
            align,
            line_height,
        })
    }

    /// Records that inline content (a node of a leaf's run, and what [`Builder::inline`] reads of it) is in
    /// `leaf`.
    fn mark(&mut self, node: NodeId, leaf: u32) {
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.leaf = Some(leaf);
        }
        let NodeKind::Element(e) = &self.tree.node(node).kind else {
            return;
        };
        let Some(style) = self.styles.get(node) else { return };
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.display = Some(style.display);
            info.floated = style.float != Float::None;
        }
        if style.display == Display::None || Some(e.tag) == self.br {
            return;
        }
        for child in self.tree.children(node) {
            self.mark(child, leaf);
        }
    }

    /// Appends one inline-level node (text or an inline element) to the leaf being built.
    fn inline(&mut self, node: NodeId, parent: NodeId, b: &mut InlineBuilder) {
        match &self.tree.node(node).kind {
            NodeKind::Text(t) => {
                let style = self.styles.get(parent).expect("parent style");
                let s = self.run_style(parent, style);
                b.text(t, style.white_space, style.text_transform, s);
            }
            NodeKind::Element(e) => {
                let Some(style) = self.styles.get(node) else { return };
                if style.display == Display::None {
                    return;
                }
                if Some(e.tag) == self.br {
                    let parent_style = self.styles.get(parent).expect("parent style");
                    let s = self.run_style(parent, parent_style);
                    b.line_break(s);
                    return;
                }
                let start = b.text.len();
                for child in self.tree.children(node) {
                    self.inline(child, node, b);
                }
                b.spans.push(InlineSpan {
                    node,
                    range: start..b.text.len(),
                });
            }
            NodeKind::Document => {}
        }
    }

    fn run_style(&mut self, node: NodeId, style: &ComputedStyle) -> (RunStyle, f32) {
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let run = RunStyle {
            node,
            font: choice.font,
            synthetic_italic: choice.synthetic_italic,
            letter_spacing: style.letter_spacing,
        };
        (run, style.font_size)
    }
}

/// Whether text reads the same under every `white-space`: printable ASCII and single spaces between words,
/// nothing to collapse, trim or expand. Not blank.
fn plain_text(b: &[u8]) -> bool {
    !b.is_empty()
        && b[0] != b' '
        && b[b.len() - 1] != b' '
        && b.iter().all(|&c| c.is_ascii_graphic() || c == b' ')
        && !b.windows(2).any(|w| w == b"  ")
}

/// Collects the text of an inline run, collapsing whitespace the way `white-space` asks.
#[derive(Default)]
struct InlineBuilder {
    text: String,
    /// Run starts: byte offset, style index and font size.
    starts: Vec<(usize, u32, f32)>,
    styles: Vec<RunStyle>,
    spans: Vec<InlineSpan>,
    /// Whether a letter or digit came since the last whitespace, for `text-transform: capitalize`.
    in_word: bool,
}

impl InlineBuilder {
    fn begin(&mut self, (s, size): (RunStyle, f32)) {
        let i = match self.styles.iter().position(|x| *x == s) {
            Some(i) => i,
            None => {
                self.styles.push(s);
                self.styles.len() - 1
            }
        } as u32;
        let at = self.text.len();
        match self.starts.last_mut() {
            Some(last) if last.1 == i && last.2 == size => {}
            Some(last) if last.0 == at => *last = (at, i, size),
            _ => self.starts.push((at, i, size)),
        }
    }

    fn text(&mut self, t: &str, ws: WhiteSpace, case: TextTransform, style: (RunStyle, f32)) {
        self.begin(style);
        match ws {
            WhiteSpace::Normal | WhiteSpace::NoWrap => {
                for c in t.chars() {
                    if c.is_ascii_whitespace() {
                        self.in_word = false;
                        if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
                            self.text.push(' ');
                        }
                    } else {
                        case.push(c, &mut self.in_word, &mut self.text);
                    }
                }
            }
            WhiteSpace::Pre | WhiteSpace::PreWrap => {
                for c in t.chars() {
                    match c {
                        '\r' => {}
                        '\t' => {
                            self.in_word = false;
                            self.text.push_str("        ");
                        }
                        c if c.is_whitespace() => {
                            self.in_word = false;
                            self.text.push(c);
                        }
                        c => case.push(c, &mut self.in_word, &mut self.text),
                    }
                }
            }
        }
    }

    fn line_break(&mut self, style: (RunStyle, f32)) {
        if self.text.ends_with(' ') {
            self.text.pop();
        }
        self.begin(style);
        self.text.push('\n');
        self.in_word = false;
    }

    fn clear(&mut self) {
        self.in_word = false;
        self.text.clear();
        self.starts.clear();
        self.styles.clear();
        self.spans.clear();
    }

    /// Ends the text (trailing spaces collapse away) and writes its runs into `runs`.
    fn finish_into(&mut self, runs: &mut Few<TextRun>) {
        while self.text.ends_with(' ') {
            self.text.pop();
        }
        let len = self.text.len();
        runs.clear();
        for (k, &(start, style, size)) in self.starts.iter().enumerate() {
            let start = start.min(len);
            let end = self.starts.get(k + 1).map_or(len, |n| n.0.min(len));
            if start < end {
                let s = &self.styles[style as usize];
                runs.push(TextRun {
                    range: start..end,
                    font: s.font,
                    size,
                    style,
                    letter_spacing: s.letter_spacing,
                });
            }
        }
        for s in &mut self.spans {
            s.range = s.range.start.min(len)..s.range.end.min(len);
        }
    }
}

/// A length as sprig-flow takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lp {
    Px(f32),
    /// A fraction of the basis.
    Fraction(f32),
    Calc(sprig_flow::CalcHandle),
}

/// Whether a style converted with `rel` is the same for any element with the computed style: no length in it
/// is kept for its element, nor in viewport units.
fn absolute(rel: &Relative) -> bool {
    rel.calcs.is_empty() && !rel.viewport
}

/// What converting an element's style to sprig-flow's finds that layout must keep (see [`Lengths`]).
#[derive(Default)]
struct Relative {
    /// The math functions sprig-flow refers to by [`boxes::kept`] handle, for [`Boxes::set_calcs`].
    calcs: Vec<Calc>,
    /// Whether a length is in viewport units, so a resize must convert it again.
    viewport: bool,
}

/// Turns a computed style's lengths into sprig-flow's: relative units into pixels, and a math function with a
/// percentage in it into a handle that sprig-flow gives back to [`Boxes::resolve_calc`] with the basis. A linear one
/// (pixels plus a fraction of the basis) is packed into its handle; any other is kept in the element `owner`'s
/// list in `out`.
struct Lengths<'a> {
    ctx: &'a LengthCtx,
    owner: NodeId,
    out: &'a mut Relative,
}

impl Lengths<'_> {
    fn of(&mut self, l: Length) -> Lp {
        self.out.viewport |= l.uses_viewport();
        match l {
            Length::Percent(p) => Lp::Fraction(p / 100.0),
            Length::Calc(c) if c.has_percent() => {
                if c.is_linear() {
                    let k = c.resolve(0.0, self.ctx);
                    let a = (c.resolve(100.0, self.ctx) - k) / 100.0;
                    return match (k, a) {
                        (_, 0.0) => Lp::Px(k),
                        (0.0, _) => Lp::Fraction(a),
                        _ => boxes::linear(k, a).map_or(Lp::Px(k), Lp::Calc),
                    };
                }
                let calcs = &mut self.out.calcs;
                let slot = match calcs.iter().position(|&k| k == c) {
                    Some(i) => i,
                    None => {
                        calcs.push(c);
                        calcs.len() - 1
                    }
                };
                Lp::Calc(boxes::kept(self.owner.index(), slot))
            }
            l => Lp::Px(l.to_px(self.ctx).unwrap_or(0.0)),
        }
    }

    fn lp(&mut self, l: Length) -> sprig_flow::LengthPercentage {
        match self.of(l) {
            Lp::Px(v) => sprig_flow::LengthPercentage::length(v),
            Lp::Fraction(f) => sprig_flow::LengthPercentage::percent(f),
            Lp::Calc(h) => sprig_flow::LengthPercentage::calc(h),
        }
    }

    fn lpa(&mut self, l: LengthAuto) -> sprig_flow::LengthPercentageAuto {
        let LengthAuto::Length(l) = l else {
            return sprig_flow::LengthPercentageAuto::auto();
        };
        match self.of(l) {
            Lp::Px(v) => sprig_flow::LengthPercentageAuto::length(v),
            Lp::Fraction(f) => sprig_flow::LengthPercentageAuto::percent(f),
            Lp::Calc(h) => sprig_flow::LengthPercentageAuto::calc(h),
        }
    }

    fn dimension(&mut self, s: Size) -> sprig_flow::Dimension {
        match s {
            Size::Auto | Size::None => sprig_flow::Dimension::auto(),
            Size::Length(l) => match self.of(l) {
                Lp::Px(v) => sprig_flow::Dimension::length(v),
                Lp::Fraction(f) => sprig_flow::Dimension::percent(f),
                Lp::Calc(h) => sprig_flow::Dimension::calc(h),
            },
            Size::MinContent => sprig_flow::Dimension::min_content(),
            Size::MaxContent => sprig_flow::Dimension::max_content(),
            Size::FitContent => sprig_flow::Dimension::fit_content(),
            Size::Stretch => sprig_flow::Dimension::stretch(),
            Size::Content => sprig_flow::Dimension::content(),
        }
    }

    /// Min and max sizes take only lengths in sprig-flow; the content keywords act as `auto` there.
    fn limit(&mut self, s: Size) -> sprig_flow::LengthPercentageAuto {
        match s {
            Size::Length(l) => self.lpa(LengthAuto::Length(l)),
            _ => sprig_flow::LengthPercentageAuto::auto(),
        }
    }

    fn min_breadth(&mut self, b: Breadth) -> sprig_flow::MinTrackSizingFunction {
        use sprig_flow::MinTrackSizingFunction as M;
        match b {
            Breadth::Length(l) => match self.of(l) {
                Lp::Px(v) => M::length(v),
                Lp::Fraction(f) => M::percent(f),
                Lp::Calc(h) => M::calc(h),
            },
            Breadth::Fr(_) | Breadth::Auto => M::auto(),
            Breadth::MinContent => M::min_content(),
            Breadth::MaxContent => M::max_content(),
        }
    }

    fn max_breadth(&mut self, b: Breadth) -> sprig_flow::MaxTrackSizingFunction {
        use sprig_flow::MaxTrackSizingFunction as M;
        match b {
            Breadth::Length(l) => match self.of(l) {
                Lp::Px(v) => M::length(v),
                Lp::Fraction(f) => M::percent(f),
                Lp::Calc(h) => M::calc(h),
            },
            Breadth::Fr(f) => M::fr(f),
            Breadth::Auto => M::auto(),
            Breadth::MinContent => M::min_content(),
            Breadth::MaxContent => M::max_content(),
        }
    }

    fn track_size(&mut self, t: TrackSize) -> sprig_flow::TrackSizingFunction {
        use sprig_flow::MaxTrackSizingFunction as M;
        match t {
            TrackSize::MinMax(a, b) => sprig_flow::MinMax {
                min: self.min_breadth(a),
                max: self.max_breadth(b),
            },
            TrackSize::FitContent(l) => sprig_flow::MinMax {
                min: sprig_flow::MinTrackSizingFunction::auto(),
                max: match self.of(l) {
                    Lp::Px(v) => M::fit_content_px(v),
                    Lp::Fraction(f) => M::fit_content_percent(f),
                    Lp::Calc(h) => M::fit_content_calc(h),
                },
            },
        }
    }

    /// A track list's tracks, and the names of its lines: one set before each track (or `repeat()`) and one
    /// after the last, or none when no line is named.
    fn tracks(&mut self, list: &[Track]) -> (Vec<sprig_flow::GridTemplateComponent<String>>, Vec<Vec<String>>) {
        let mut tracks = Vec::new();
        let names = line_name_sets(list, |t| {
            tracks.push(match t {
                Track::Single(s) => sprig_flow::GridTemplateComponent::Single(self.track_size(*s)),
                Track::Repeat(r, inner) => {
                    let mut sizes = Vec::new();
                    let line_names = line_name_sets(inner, |t| {
                        if let Track::Single(s) = t {
                            sizes.push(self.track_size(*s));
                        }
                    });
                    sprig_flow::GridTemplateComponent::Repeat(sprig_flow::GridTemplateRepetition {
                        count: match *r {
                            Repeat::Count(n) => sprig_flow::RepetitionCount::Count(n),
                            Repeat::AutoFill => sprig_flow::RepetitionCount::AutoFill,
                            Repeat::AutoFit => sprig_flow::RepetitionCount::AutoFit,
                        },
                        tracks: sizes,
                        line_names,
                    })
                }
                Track::Names(_) => unreachable!("names aren't tracks"),
            })
        });
        (tracks, names)
    }
}

/// Calls `track` for each track of `list` (each entry but its names), and gives the names of the lines: one set
/// before each track and one after the last, or none when no line is named.
fn line_name_sets(list: &[Track], mut track: impl FnMut(&Track)) -> Vec<Vec<String>> {
    let mut sets = vec![Vec::new()];
    for t in list {
        match t {
            Track::Names(n) => {
                let last = sets.len() - 1;
                sets[last].extend(n.iter().map(|n| n.to_string()));
            }
            t => {
                track(t);
                sets.push(Vec::new());
            }
        }
    }
    if sets.iter().all(Vec::is_empty) {
        sets.clear();
    }
    sets
}

/// `grid-template-areas` as sprig-flow takes it.
fn areas(a: &GridAreas) -> sprig_flow::GridTemplateAreas<String> {
    sprig_flow::GridTemplateAreas {
        areas: a
            .areas
            .iter()
            .map(|a| sprig_flow::GridTemplateArea {
                name: a.name.to_string(),
                row_start: a.row_start,
                row_end: a.row_end,
                column_start: a.column_start,
                column_end: a.column_end,
            })
            .collect(),
        row_count: a.rows,
        column_count: a.columns,
    }
}

fn sides<T: Copy, U>(s: [T; 4], mut f: impl FnMut(T) -> U) -> sprig_flow::Rect<U> {
    sprig_flow::Rect {
        top: f(s[0]),
        right: f(s[1]),
        bottom: f(s[2]),
        left: f(s[3]),
    }
}

fn safety(s: AlignSafety) -> sprig_flow::AlignmentSafety {
    match s {
        AlignSafety::Default => sprig_flow::AlignmentSafety::Default,
        AlignSafety::Safe => sprig_flow::AlignmentSafety::Safe,
        AlignSafety::Unsafe => sprig_flow::AlignmentSafety::Unsafe,
    }
}

fn content_align(a: Aligned<ContentAlign>) -> sprig_flow::AlignContent {
    use sprig_flow::AlignContent as A;
    let keyword = match a.keyword {
        ContentAlign::Start => A::START,
        ContentAlign::End => A::END,
        ContentAlign::FlexStart => A::FLEX_START,
        ContentAlign::FlexEnd => A::FLEX_END,
        ContentAlign::Center => A::CENTER,
        ContentAlign::Stretch => A::STRETCH,
        ContentAlign::SpaceBetween => A::SPACE_BETWEEN,
        ContentAlign::SpaceAround => A::SPACE_AROUND,
        ContentAlign::SpaceEvenly => A::SPACE_EVENLY,
    };
    A {
        safety: safety(a.safety),
        ..keyword
    }
}

fn item_align(a: Aligned<ItemAlign>) -> sprig_flow::AlignItems {
    use sprig_flow::AlignItems as A;
    let keyword = match a.keyword {
        ItemAlign::Start => A::START,
        ItemAlign::End => A::END,
        ItemAlign::SelfStart => A::SELF_START,
        ItemAlign::SelfEnd => A::SELF_END,
        ItemAlign::FlexStart => A::FLEX_START,
        ItemAlign::FlexEnd => A::FLEX_END,
        ItemAlign::Center => A::CENTER,
        ItemAlign::Baseline => A::BASELINE,
        ItemAlign::Stretch => A::STRETCH,
    };
    A {
        safety: safety(a.safety),
        ..keyword
    }
}

fn overflow(o: Overflow) -> sprig_flow::Overflow {
    match o {
        Overflow::Visible => sprig_flow::Overflow::Visible,
        Overflow::Hidden => sprig_flow::Overflow::Hidden,
        Overflow::Scroll => sprig_flow::Overflow::Scroll,
    }
}

fn placement(l: &GridLine) -> sprig_flow::GridPlacement<String> {
    match l {
        GridLine::Auto => sprig_flow::GridPlacement::Auto,
        GridLine::Line(n) => sprig_flow::GridPlacement::Line((*n).into()),
        GridLine::Span(n) => sprig_flow::GridPlacement::Span(*n),
        GridLine::Named(n) if n.span => sprig_flow::GridPlacement::NamedSpan(n.name.to_string(), n.index.max(1) as u16),
        GridLine::Named(n) => sprig_flow::GridPlacement::NamedLine(n.name.to_string(), n.index),
    }
}

/// Converts element `owner`'s computed style to sprig-flow's, resolving relative lengths through `ctx`, and noting in
/// `out` what layout must keep (see [`Lengths`]). An inline element that gets a box of its own (at the root, or
/// as a flex or grid item) is block-level.
fn to_flow(s: &ComputedStyle, ctx: &LengthCtx, owner: NodeId, out: &mut Relative) -> sprig_flow::Style {
    let mut l = Lengths { ctx, owner, out };
    let size = sprig_flow::Size {
        width: l.dimension(s.width),
        height: l.dimension(s.height),
    };
    let (grid_template_columns, grid_template_column_names) = l.tracks(&s.grid_template_columns);
    let (grid_template_rows, grid_template_row_names) = l.tracks(&s.grid_template_rows);
    sprig_flow::Style {
        display: match s.display {
            Display::None => sprig_flow::Display::None,
            Display::Block | Display::Inline => sprig_flow::Display::Block,
            Display::FlowRoot => sprig_flow::Display::FlowRoot,
            Display::Flex => sprig_flow::Display::Flex,
            Display::Grid => sprig_flow::Display::Grid,
        },
        text_align: match s.text_align {
            TextAlign::LegacyLeft => sprig_flow::TextAlign::LegacyLeft,
            TextAlign::LegacyRight => sprig_flow::TextAlign::LegacyRight,
            TextAlign::LegacyCenter => sprig_flow::TextAlign::LegacyCenter,
            _ => sprig_flow::TextAlign::Auto,
        },
        direction: match s.direction {
            TextDirection::Ltr => sprig_flow::Direction::Ltr,
            TextDirection::Rtl => sprig_flow::Direction::Rtl,
        },
        box_sizing: match s.box_sizing {
            BoxSizing::ContentBox => sprig_flow::BoxSizing::ContentBox,
            BoxSizing::BorderBox => sprig_flow::BoxSizing::BorderBox,
        },
        overflow: sprig_flow::Point {
            x: overflow(s.overflow_x),
            y: overflow(s.overflow_y),
        },
        scrollbar_width: 0.0,
        position: match s.position {
            Position::Static => sprig_flow::Position::Static,
            Position::Relative => sprig_flow::Position::Relative,
            Position::Absolute => sprig_flow::Position::Absolute,
            Position::Fixed => sprig_flow::Position::Fixed,
        },
        inset: sides(s.inset, |v| l.lpa(v)),
        size,
        min_size: sprig_flow::Size {
            width: l.limit(s.min_width),
            height: l.limit(s.min_height),
        },
        max_size: sprig_flow::Size {
            width: l.limit(s.max_width),
            height: l.limit(s.max_height),
        },
        // CSS ignores the ratio when both sizes are given; sprig-flow would stretch the height to it.
        aspect_ratio: s
            .aspect_ratio
            .filter(|_| !(definite(size.width) && definite(size.height))),
        margin: sides(s.margin, |v| l.lpa(v)),
        padding: sides(s.padding, |v| l.lp(v)),
        border: sides([0, 1, 2, 3], |side| {
            sprig_flow::LengthPercentage::length(s.border_px(side, ctx))
        }),
        align_items: s.align_items.map_or(sprig_flow::AlignItems::NORMAL, item_align),
        align_self: s.align_self.map(item_align),
        justify_items: s.justify_items.map_or(sprig_flow::AlignItems::NORMAL, item_align),
        justify_self: s.justify_self.map(item_align),
        align_content: s.align_content.map_or(sprig_flow::AlignContent::NORMAL, content_align),
        justify_content: s
            .justify_content
            .map_or(sprig_flow::AlignContent::NORMAL, content_align),
        gap: sprig_flow::Size {
            width: l.lp(s.column_gap),
            height: l.lp(s.row_gap),
        },
        flex_direction: match s.flex_direction {
            FlexDirection::Row => sprig_flow::FlexDirection::Row,
            FlexDirection::RowReverse => sprig_flow::FlexDirection::RowReverse,
            FlexDirection::Column => sprig_flow::FlexDirection::Column,
            FlexDirection::ColumnReverse => sprig_flow::FlexDirection::ColumnReverse,
        },
        flex_wrap: match s.flex_wrap {
            FlexWrap::NoWrap => sprig_flow::FlexWrap::NoWrap,
            FlexWrap::Wrap => sprig_flow::FlexWrap::Wrap,
            FlexWrap::WrapReverse => sprig_flow::FlexWrap::WrapReverse,
            FlexWrap::Balance => sprig_flow::FlexWrap::Balance,
            FlexWrap::BalanceReverse => sprig_flow::FlexWrap::BalanceReverse,
        },
        flex_line_count: s.flex_line_count,
        flex_basis: l.dimension(s.flex_basis),
        flex_grow: s.flex_grow,
        flex_shrink: s.flex_shrink,
        grid_template_columns,
        grid_template_rows,
        grid_template_column_names,
        grid_template_row_names,
        grid_template_areas: s.grid_template_areas.as_deref().map(areas),
        grid_auto_columns: s.grid_auto_columns.iter().map(|t| l.track_size(*t)).collect(),
        grid_auto_rows: s.grid_auto_rows.iter().map(|t| l.track_size(*t)).collect(),
        grid_auto_flow: match s.grid_auto_flow {
            GridAutoFlow::Row => sprig_flow::GridAutoFlow::Row,
            GridAutoFlow::Column => sprig_flow::GridAutoFlow::Column,
            GridAutoFlow::RowDense => sprig_flow::GridAutoFlow::RowDense,
            GridAutoFlow::ColumnDense => sprig_flow::GridAutoFlow::ColumnDense,
        },
        grid_column: sprig_flow::Line {
            start: placement(&s.grid_column.0),
            end: placement(&s.grid_column.1),
        },
        grid_row: sprig_flow::Line {
            start: placement(&s.grid_row.0),
            end: placement(&s.grid_row.1),
        },
        contain: {
            let mut c = sprig_flow::Contain::NONE;
            if s.contain.layout {
                c |= sprig_flow::Contain::LAYOUT;
            }
            if s.contain.paint {
                c |= sprig_flow::Contain::PAINT;
            }
            // A transform or an effect holds out-of-flow descendants, as in CSS a transform or a filter does.
            if !s.transform.is_empty() || s.effect.is_some() {
                c |= sprig_flow::Contain::POSITIONED;
            }
            c
        },
        // An absolutely positioned box isn't floated (CSS 2.2 9.7).
        float: match (s.float, s.position) {
            (_, Position::Absolute | Position::Fixed) | (Float::None, _) => sprig_flow::Float::None,
            (Float::Left, _) => sprig_flow::Float::Left,
            (Float::Right, _) => sprig_flow::Float::Right,
        },
        clear: match s.clear {
            Clear::None => sprig_flow::Clear::None,
            Clear::Left => sprig_flow::Clear::Left,
            Clear::Right => sprig_flow::Clear::Right,
            Clear::Both => sprig_flow::Clear::Both,
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprig_dom::{Diagnostic, SourceId, parse};
    use sprig_style::{CascadeInput, Origin, RuleIndex, USER_AGENT_CSS, compute, parse_sheet};

    struct Page {
        tree: Tree,
        atoms: Atoms,
        result: LayoutResult,
    }

    fn page(html: &str, css: &str, viewport: Viewport) -> Page {
        let mut atoms = Atoms::default();
        let html = format!("<html><body>{html}</body></html>");
        let m = parse(SourceId(0), &html, &mut atoms);
        let mut diags: Vec<Diagnostic> = m.diagnostics.clone();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            SourceId(1),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
        let sheets = vec![ua, author];
        let index = RuleIndex::new(&sheets);
        let styles = compute(
            CascadeInput {
                tree: &m.tree,
                atoms: &mut atoms,
                sheets: &sheets,
                index: &index,
                source: SourceId(0),
                viewport: (viewport.width, viewport.height),
            },
            &mut diags,
        );
        assert!(diags.is_empty(), "{diags:?}");
        let mut engine = TextEngine::new();
        let result = layout(&m.tree, &atoms, &styles, &mut engine, viewport);
        Page {
            tree: m.tree,
            atoms,
            result,
        }
    }

    fn fixed(w: f32, h: f32) -> Viewport {
        Viewport {
            width: w,
            height: h,
            auto_height: false,
        }
    }

    impl Page {
        fn by_id(&self, id: &str) -> &BoxLayout {
            let a = self.atoms.get(id).unwrap();
            let n = self
                .tree
                .descendants(self.tree.root())
                .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            self.result.box_of(n).unwrap()
        }
    }

    #[test]
    fn blocks_stack_inside_body_margin() {
        let p = page(
            r#"<div id="a"></div><div id="b"></div>"#,
            "div { height: 20px } #b { margin-top: 10px }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("a").rect, Rect::new(8.0, 8.0, 384.0, 20.0));
        assert_eq!(p.by_id("b").rect, Rect::new(8.0, 38.0, 384.0, 20.0));
        assert_eq!(p.result.size, (400.0, 300.0));
    }

    /// Positioning makes an inline box block-level: it's laid out where it says, beside text or alone.
    #[test]
    fn absolute_inline_boxes_are_laid_out() {
        let p = page(
            r#"<div id="t">text<span id="a"></span></div><div id="e"><span id="b"></span></div>"#,
            "body { margin: 0 } div { position: relative; width: 100px }
             span { position: absolute; left: 3px; top: 2px; width: 5px; height: 6px }",
            fixed(400.0, 300.0),
        );
        let t = p.by_id("t").rect;
        assert_eq!(p.by_id("a").rect, Rect::new(3.0, t.y + 2.0, 5.0, 6.0));
        let e = p.by_id("e").rect;
        assert_eq!(e.h, 0.0);
        assert_eq!(p.by_id("b").rect, Rect::new(3.0, e.y + 2.0, 5.0, 6.0));
    }

    impl Page {
        /// The ids of the boxes among `items`, in paint order.
        fn ids(&self, items: &[Item]) -> Vec<&str> {
            items
                .iter()
                .filter_map(|&i| match i {
                    Item::Box(b) => self.tree.element(self.result.boxes[b].node)?.id,
                    Item::Text(_) => None,
                })
                .map(|a| self.atoms.name(a))
                .collect()
        }
    }

    /// An absolute box is placed against its nearest positioned ancestor, not its parent, and read out under it,
    /// so a static box between them that clips doesn't clip it.
    #[test]
    fn absolute_boxes_are_placed_against_the_nearest_positioned_ancestor() {
        let p = page(
            r#"<div id="cb"><div id="mid"><div id="abs"></div></div></div>"#,
            "body { margin: 0 } #cb { position: relative; margin: 20px; height: 100px }
             #mid { margin-left: 30px; height: 50px; overflow: hidden }
             #abs { position: absolute; left: 5px; top: 6px; width: 10px; height: 10px }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("abs").rect, Rect::new(25.0, 26.0, 10.0, 10.0));
        assert_eq!(p.ids(p.result.children(p.by_id("cb"))), ["mid", "abs"]);
        assert!(p.ids(p.result.children(p.by_id("mid"))).is_empty());
    }

    /// `static` is the initial position: its insets do nothing.
    #[test]
    fn static_boxes_ignore_insets() {
        let p = page(
            r#"<div id="s"></div><div id="r"></div>"#,
            "body { margin: 0 } div { height: 10px; left: 7px; top: 3px } #r { position: relative }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("s").rect, Rect::new(0.0, 0.0, 400.0, 10.0));
        assert_eq!(p.by_id("r").rect, Rect::new(7.0, 13.0, 400.0, 10.0));
    }

    /// A fixed box is placed against the viewport and read out at the top, out of every box it's in, unless a
    /// transform holds it.
    #[test]
    fn fixed_boxes_are_placed_against_the_viewport() {
        let p = page(
            r#"<div id="list"><div id="pin"></div></div><div id="moved"><div id="held"></div></div>"#,
            "body { margin: 0 } #list { position: relative; margin: 40px; height: 50px; overflow: auto }
             #pin { position: fixed; right: 10px; bottom: 20px; width: 30px; height: 40px }
             #moved { margin-left: 50px; height: 20px; transform: rotate(0deg) }
             #held { position: fixed; left: 1px; top: 2px; width: 5px; height: 5px }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("pin").rect, Rect::new(360.0, 240.0, 30.0, 40.0));
        assert!(p.ids(p.result.children(p.by_id("list"))).is_empty());
        assert_eq!(p.ids(p.result.root()), ["pin"]);
        assert_eq!(p.by_id("held").rect, Rect::new(51.0, 132.0, 5.0, 5.0));
        assert_eq!(p.ids(p.result.children(p.by_id("moved"))), ["held"]);
    }

    /// Paint order in a stacking context: negative `z-index` under the in-flow boxes, positioned boxes over them,
    /// and positive `z-index` over those, lifted out of a box that isn't a stacking context. A flex item's
    /// `z-index` counts unpositioned.
    #[test]
    fn z_index_orders_and_lifts_boxes() {
        let p = page(
            r#"<div id="sc"><div id="a"><div id="up"></div></div><div id="b"></div><div id="down"></div>
            <div id="rel"></div><div id="kept"><div id="in"></div></div></div>
            <div id="row"><div id="f1"></div><div id="f2"></div></div>"#,
            "#sc { position: relative; z-index: 0 }
             #up { position: relative; z-index: 2 } #down { position: relative; z-index: -1 }
             #rel { position: relative } #kept { opacity: 0.5 } #in { position: relative; z-index: 5 }
             #row { display: flex } #f1 { z-index: 1 }",
            fixed(400.0, 300.0),
        );
        assert_eq!(
            p.ids(p.result.children(p.by_id("sc"))),
            ["down", "a", "b", "kept", "rel", "up"]
        );
        assert!(p.ids(p.result.children(p.by_id("a"))).is_empty());
        assert_eq!(p.ids(p.result.children(p.by_id("kept"))), ["in"]);
        assert_eq!(p.ids(p.result.children(p.by_id("row"))), ["f2"]);
    }

    #[test]
    fn flex_row_with_gap_and_grow() {
        let p = page(
            r#"<div id="row"><div id="a"></div><div id="b"></div></div>"#,
            "body { margin: 0 } #row { display: flex; gap: 10px; height: 50px; padding: 5px }
             #a { width: 100px } #b { flex: 1 }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("a").rect, Rect::new(5.0, 5.0, 100.0, 50.0));
        assert_eq!(p.by_id("b").rect, Rect::new(115.0, 5.0, 280.0, 50.0));
        assert_eq!(p.by_id("row").content_box(), Rect::new(5.0, 5.0, 390.0, 50.0));
    }

    #[test]
    fn grid_columns_share_free_space() {
        let p = page(
            r#"<div id="g"><div id="a"></div><div id="b"></div><div id="c"></div><div id="d"></div></div>"#,
            "body { margin: 0 } #g { display: grid; grid-template-columns: repeat(3, 1fr); column-gap: 6px }
             #g > div { height: 10px } #d { grid-column: span 2 }",
            fixed(306.0, 300.0),
        );
        assert_eq!(p.by_id("b").rect.x, 104.0);
        assert_eq!(p.by_id("c").rect.w, 98.0);
        assert_eq!(p.by_id("d").rect, Rect::new(0.0, 10.0, 202.0, 10.0));
    }

    #[test]
    fn text_wraps_and_sizes_its_container() {
        let words = "word ".repeat(40);
        let p = page(
            &format!(r#"<div id="t">{words}</div>"#),
            "body { margin: 0 } #t { width: 120px; font-size: 16px; line-height: 20px }",
            fixed(400.0, 300.0),
        );
        let t = &p.result.texts[0];
        assert!(t.paragraph.lines.len() > 5, "{} lines", t.paragraph.lines.len());
        assert!(t.paragraph.lines.iter().all(|l| l.width <= 120.0 + 0.01));
        let h = p.by_id("t").rect.h;
        assert!((h - 20.0 * t.paragraph.lines.len() as f32).abs() < 0.5, "height {h}");
    }

    #[test]
    fn a_box_of_only_text_is_its_text() {
        // Laid out as one sprig-flow leaf: the text sits in the content box, as wide as it, and as tall as its lines.
        let p = page(
            r#"<div id="a">some words</div><div id="b">text taller than its box</div><div id="c">after</div>"#,
            "body { margin: 0; font-size: 16px; line-height: 20px }
             #a { padding: 4px 6px; border: 2px solid; width: 200px }
             #b { height: 5px }",
            Viewport {
                width: 400.0,
                height: 10.0,
                auto_height: true,
            },
        );
        let a = p.by_id("a");
        assert_eq!(a.rect, Rect::new(0.0, 0.0, 216.0, 32.0));
        assert_eq!(p.result.children(a), [Item::Text(0)]);
        assert_eq!(p.result.texts[0].rect, Rect::new(8.0, 6.0, 200.0, 20.0));
        // Text overflowing a fixed height still reaches past it, and the next box starts after the box.
        assert_eq!(p.result.texts[1].rect.h, 20.0);
        assert_eq!(p.by_id("c").rect.y, 37.0);
        assert_eq!(p.result.size, (400.0, 57.0));
    }

    #[test]
    fn whitespace_collapses_across_inline_elements() {
        let p = page(
            "<p id=\"p\">\n   Hello   <b> big </b>\n  world <br>  next  </p>",
            "",
            fixed(400.0, 300.0),
        );
        let t = &p.result.texts[0];
        assert_eq!(t.content.text, "Hello big world\nnext");
        assert_eq!(t.content.spans.len(), 1);
        assert_eq!(&t.content.text[t.content.spans[0].range.clone()], "big ");
        assert_eq!(t.content.runs.len(), 3, "{:?}", t.content.runs);
        assert_eq!(t.paragraph.lines.len(), 2);
    }

    #[test]
    fn whitespace_between_blocks_makes_no_leaves() {
        let p = page("<div>\n  <div>a</div>\n  <div>b</div>\n</div>", "", fixed(400.0, 300.0));
        assert_eq!(p.result.texts.len(), 2);
    }

    #[test]
    fn pre_keeps_spaces_and_newlines() {
        let p = page(
            "<div id=\"x\">a  b\nc</div>",
            "#x { white-space: pre }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.result.texts[0].content.text, "a  b\nc");
        assert_eq!(p.result.texts[0].paragraph.lines.len(), 2);
    }

    #[test]
    fn buttons_fit_their_label() {
        let p = page(r#"<button id="b">OK</button>"#, "", fixed(400.0, 300.0));
        let b = p.by_id("b");
        assert!(b.rect.w > 20.0 && b.rect.w < 60.0, "{:?}", b.rect);
        let label = &p.result.texts[0];
        // Centered in the content box.
        let c = b.content_box();
        assert!((label.rect.x - c.x - (c.w - label.rect.w) / 2.0).abs() < 0.5);
    }

    #[test]
    fn automatic_height_fits_content() {
        let p = page(
            r#"<div id="a"></div>"#,
            "div { height: 1000px }",
            Viewport {
                width: 300.0,
                height: 200.0,
                auto_height: true,
            },
        );
        assert_eq!(p.result.size, (300.0, 1016.0));
    }

    #[test]
    fn floats_place_clear_and_paint_after_flow() {
        let p = page(
            r#"<div id="w"><div id="l"></div><div id="r"></div><div id="fr"></div><div id="c"></div><span id="s"></span></div>"#,
            "#w { width: 300px } #l { float: left; width: 50px; height: 40px }
             #r { float: right; width: 60px; height: 20px } #fr { display: flow-root; height: 10px }
             #c { clear: both; height: 10px } #s { float: left; width: 20px; height: 20px }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("l").rect, Rect::new(8.0, 8.0, 50.0, 40.0));
        assert_eq!(p.by_id("r").rect, Rect::new(248.0, 8.0, 60.0, 20.0));
        // A formatting context of its own fits beside the floats.
        assert_eq!(p.by_id("fr").rect, Rect::new(58.0, 8.0, 190.0, 10.0));
        assert_eq!(p.by_id("c").rect, Rect::new(8.0, 48.0, 300.0, 10.0));
        // A floated span is block-level: it takes its width and height.
        assert_eq!(p.by_id("s").rect, Rect::new(8.0, 58.0, 20.0, 20.0));
        // The floats don't make the block they're in, which isn't a formatting context, any taller.
        assert_eq!(p.by_id("w").rect.h, 50.0);
        // The floats paint after the in-flow blocks.
        let w = p.by_id("w");
        let order: Vec<f32> = p
            .result
            .children(w)
            .iter()
            .map(|item| match *item {
                Item::Box(b) => p.result.boxes[b].rect.w,
                Item::Text(_) => 0.0,
            })
            .collect();
        assert_eq!(order, [190.0, 300.0, 50.0, 60.0, 20.0]);
    }

    #[test]
    fn absolute_boxes_paint_after_flow() {
        let p = page(
            r#"<div id="w"><div id="abs"></div><div id="flow"></div></div>"#,
            "#w { position: relative; height: 100px } #abs { position: absolute; left: 10px; top: 20px;
             width: 5px; height: 5px } #flow { height: 10px }",
            fixed(400.0, 300.0),
        );
        let w = p.by_id("w");
        assert_eq!(p.by_id("abs").rect, Rect::new(18.0, 28.0, 5.0, 5.0));
        let last = *p.result.children(w).last().unwrap();
        assert_eq!(
            last,
            Item::Box(p.result.boxes.iter().position(|b| b.rect.w == 5.0).unwrap())
        );
    }

    #[test]
    fn relative_units_resolve() {
        let p = page(
            r#"<div id="a"></div>"#,
            "html { font-size: 20px } body { margin: 0 } #a { width: 50vw; height: 2rem; padding-left: 1em }",
            fixed(400.0, 300.0),
        );
        assert_eq!(p.by_id("a").rect.h, 40.0);
        assert_eq!(p.by_id("a").rect.w, 220.0);
    }
    /// Lays a page out twice with one engine: as a [`Layouter`] does, and with flex rows of text laid out as
    /// flex containers.
    fn fast_and_plain(html: &str, css: &str, viewport: Viewport, engine: &mut TextEngine) -> [LayoutResult; 2] {
        let (tree, atoms, styles) = styled(html, css, viewport);
        [false, true].map(|plain_flex| {
            let mut l = Layouter {
                plain_flex,
                ..Default::default()
            };
            l.layout(&tree, &atoms, &styles, engine, viewport, None)
        })
    }

    /// A page in `body`, styled.
    fn styled(html: &str, css: &str, viewport: Viewport) -> (Tree, Atoms, Styles) {
        let mut atoms = Atoms::default();
        let html = format!("<html><body>{html}</body></html>");
        let m = parse(SourceId(0), &html, &mut atoms);
        let mut diags: Vec<Diagnostic> = m.diagnostics.clone();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            SourceId(1),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
        let sheets = vec![ua, author];
        let index = RuleIndex::new(&sheets);
        let styles = compute(
            CascadeInput {
                tree: &m.tree,
                atoms: &mut atoms,
                sheets: &sheets,
                index: &index,
                source: SourceId(0),
                viewport: (viewport.width, viewport.height),
            },
            &mut diags,
        );
        assert!(diags.is_empty(), "{diags:?}");
        (m.tree, atoms, styles)
    }

    fn assert_same_layout(a: &LayoutResult, b: &LayoutResult, what: &str) {
        let close = |x: f32, y: f32| (x - y).abs() < 1e-3;
        let rect = |x: Rect, y: Rect| close(x.x, y.x) && close(x.y, y.y) && close(x.w, y.w) && close(x.h, y.h);
        assert_eq!(a.size, b.size, "{what}: page size");
        assert_eq!(a.root(), b.root(), "{what}");
        assert_eq!(a.boxes.len(), b.boxes.len(), "{what}: boxes");
        assert_eq!(a.texts.len(), b.texts.len(), "{what}: texts");
        // Every box and text that differs, to find the one that started it.
        let mut bad = String::new();
        for (x, y) in a.boxes.iter().zip(&b.boxes) {
            if !rect(x.rect, y.rect) {
                bad += &format!(
                    "
  box {:?}: {:?} vs {:?}",
                    x.node, x.rect, y.rect
                );
            }
        }
        for (x, y) in a.texts.iter().zip(&b.texts) {
            if !rect(x.rect, y.rect) {
                bad += &format!(
                    "
  {:?}: {:?} vs {:?}",
                    x.content.text, x.rect, y.rect
                );
            }
        }
        assert!(bad.is_empty(), "{what}:{bad}");
        for (x, y) in a.boxes.iter().zip(&b.boxes) {
            assert_eq!(x.node, y.node, "{what}");
            assert_eq!((x.border, x.padding), (y.border, y.padding), "{what}");
            assert_eq!(a.children(x), b.children(y), "{what}");
        }
        for (x, y) in a.texts.iter().zip(&b.texts) {
            let label = &x.content.text;
            assert_eq!(x.owner, y.owner, "{what}");
            assert_eq!(
                x.paragraph.lines.len(),
                y.paragraph.lines.len(),
                "{what}: {label:?} lines"
            );
            for (lx, ly) in x.paragraph.lines.iter().zip(&y.paragraph.lines) {
                assert_eq!(lx.glyphs, ly.glyphs, "{what}: {label:?} line breaks");
                assert!(
                    close(x.shift(lx) + lx.x, y.shift(ly) + ly.x),
                    "{what}: {label:?} line x"
                );
            }
        }
    }

    /// Grids of the shape [`boxes`] lays out without sprig-flow's grid layout come out as sprig-flow lays them out, to the
    /// bit, and so do those of other shapes next to them, laid out afresh and as a resize lays them out again.
    #[test]
    fn uniform_grids_lay_out_as_sprig_flow_does() {
        let mut cards = String::new();
        for i in 0..11 {
            cards += &format!(
                r#"<div class="card c{i}"><p class="label">Label {i}</p><p class="value">{}</p><button>Open</button><div class="nest"><span>deep</span> <span>{i}</span></div></div>"#,
                i * 1234
            );
        }
        let mut numbers = String::new();
        for i in 0..23 {
            numbers += &format!(r#"<span class="n">{}.{:02}</span>"#, i * 37 % 1000, i * 7 % 100);
        }
        let mut words = String::new();
        for i in 0..7 {
            words += &format!("<p>some words that wrap {}</p>", "and more ".repeat(i));
        }
        let card_css = ".card { border: 1px solid; padding: 8px } .label { margin: 0; font-size: 11px }
            .value { margin: 2px 0 6px; font-size: 18px } button { padding: 2px 8px; border: 1px solid }
            .nest { margin: 4px 2px; padding: 3px }";
        let grid = |columns: &str, extra: &str| {
            format!(
                ".grid {{ display: grid; grid-template-columns: {columns}; gap: 8px; padding: 8px }} {card_css} {extra}"
            )
        };
        // Each page, and whether its grids all take the uniform path at some width.
        let pages: Vec<(&str, String, String, bool)> = vec![
            (
                "cards",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(4, 1fr)", ""),
                true,
            ),
            (
                "numbers",
                format!(r#"<div class="grid">{numbers}</div>"#),
                ".grid { display: grid; grid-template-columns: repeat(6, 1fr); gap: 2px 8px; padding: 8px;
                    font-size: 12px } .n { text-align: right }"
                    .into(),
                true,
            ),
            (
                "fixed",
                format!(r#"<div class="grid">{words}</div>"#),
                grid("repeat(5, 40px)", "p { margin: 0 }"),
                true,
            ),
            (
                "singles",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("2fr 2fr 2fr", ""),
                true,
            ),
            (
                "repeats",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(2, 1fr 1fr) 1fr", ""),
                true,
            ),
            (
                "wrapping",
                format!(r#"<div class="grid">{words}</div>"#),
                grid("repeat(3, 1fr)", "p { margin: 0 }"),
                true,
            ),
            (
                "percent",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid(
                    "repeat(3, 1fr)",
                    ".grid { padding: 3% 1%; border: 2px solid } .card { padding: 2% }",
                ),
                true,
            ),
            (
                "nested",
                format!(r#"<div class="grid"><div class="grid">{numbers}</div>{cards}</div>"#),
                grid("repeat(2, 1fr)", ""),
                true,
            ),
            (
                "flex inside",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".nest { display: flex; flex-wrap: wrap; gap: 30px }"),
                true,
            ),
            (
                "baseline",
                format!(r#"<div class="row"><span>Text</span><div class="grid">{cards}</div><span>more</span></div>"#),
                grid(
                    "repeat(2, 1fr)",
                    ".row { display: flex; align-items: baseline } .row > .grid { width: 70% }",
                ),
                true,
            ),
            // Uniform where the cards fit their shares, and sprig-flow's where they don't.
            (
                "too wide",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(8, 1fr)", ""),
                true,
            ),
            // Shapes it leaves to sprig-flow.
            (
                "span",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".c0 { grid-column: span 2 }"),
                false,
            ),
            (
                "margin",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".card { margin: 3px }"),
                false,
            ),
            // Not a box at all, and no item.
            (
                "hidden",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".c1 { display: none }"),
                true,
            ),
            (
                "positioned",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid(
                    "repeat(3, 1fr)",
                    ".grid { position: relative } .c1 { position: absolute; top: 3px }",
                ),
                false,
            ),
            // Each card holds what's positioned inside it, so nothing goes up through the items.
            (
                "positioned inside",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid(
                    "repeat(3, 1fr)",
                    ".card { position: relative } .label { position: absolute; left: 4px }",
                ),
                true,
            ),
            // The cards are static, so the labels go up through them to the page.
            (
                "positioned through",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".label { position: absolute; left: 4px }"),
                false,
            ),
            (
                "centered",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".grid { align-items: center }"),
                false,
            ),
            (
                "tall",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".grid { min-height: 900px }"),
                false,
            ),
            (
                "set height",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".grid { height: 300px }"),
                false,
            ),
            (
                "rows",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".grid { grid-template-rows: 40px 60px }"),
                false,
            ),
            (
                "auto rows",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".grid { grid-auto-rows: 30px minmax(50px, auto) }"),
                false,
            ),
            (
                "mixed",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("1fr 2fr 1fr", ""),
                false,
            ),
            (
                "auto columns",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, auto)", ""),
                false,
            ),
            // Given its own height and the width flex works out.
            (
                "in a flex row",
                format!(r#"<div class="row"><div class="grid">{cards}</div></div>"#),
                grid("repeat(3, 1fr)", ".row { display: flex }"),
                true,
            ),
            (
                "stretched",
                format!(r#"<div class="row"><div class="grid">{cards}</div></div>"#),
                grid(
                    "repeat(3, 1fr)",
                    ".row { display: flex; flex-direction: column; height: 2000px } .grid { flex-grow: 1 }",
                ),
                false,
            ),
            (
                "scrolling",
                format!(r#"<div class="grid">{cards}</div>"#),
                grid("repeat(3, 1fr)", ".card { overflow: hidden }"),
                false,
            ),
        ];
        let widths = [800.0, 420.0, 300.0, 120.0, 61.5, 1000.0];
        let vp = |w| Viewport {
            width: w,
            height: 600.0,
            auto_height: true,
        };
        let strict = |a: &LayoutResult, b: &LayoutResult, what: &str| {
            assert_same_layout(a, b, what);
            for (x, y) in a.boxes.iter().zip(&b.boxes) {
                assert_eq!(x.rect, y.rect, "{what}: {:?}", x.node);
            }
        };
        for (name, html, css, uniform) in &pages {
            let (tree, atoms, styles) = styled(html, css, vp(widths[0]));
            let mut engine = TextEngine::new();
            let mut live = Layouter::default();
            let mut used = 0;
            for (step, &w) in widths.iter().enumerate() {
                let what = format!("{name} at {w}");
                let mut fresh = Layouter::default();
                let fast = fresh.layout(&tree, &atoms, &styles, &mut engine, vp(w), None);
                used += fresh.built.as_ref().unwrap().boxes.uniform_grids;
                let mut reference = Layouter {
                    plain_grid: true,
                    ..Default::default()
                };
                let plain = reference.layout(&tree, &atoms, &styles, &mut engine, vp(w), None);
                assert_eq!(reference.built.as_ref().unwrap().boxes.uniform_grids, 0, "{what}");
                // As sprig-flow lays them out, but for its rounding: items laid out once as their rows are sized
                // add up their heights in another order, and sprig-flow can stretch a row by the last bit of a
                // height it was given. Laid out again after a resize, it's exactly as a fresh layout has it.
                assert_same_layout(&fast, &plain, &what);
                let again = live.layout(
                    &tree,
                    &atoms,
                    &styles,
                    &mut engine,
                    vp(w),
                    (step > 0).then_some(&[][..]),
                );
                strict(&again, &fast, &format!("{what}, resized"));
            }
            assert_eq!(used > 0, *uniform, "{name}: uniform grids laid out");
        }
    }

    #[test]
    fn flex_rows_of_text_lay_out_as_flex_containers() {
        // Labels that fit: sprig-flow sizes a fit-content flex container at its max-content width even when that
        // overflows, where CSS (and Sprig, see the next test) wraps the text.
        let short = r#"<div class="blk"><div class="b">OK</div><div class="b">Save</div><button>Button</button></div>
            <div class="grid"><div class="b">OK</div><div class="b">Wide label</div></div>
            <div class="row"><div class="b">OK</div><div class="b">Label</div></div>
            <div class="abs"><div class="b">positioned</div></div>"#;
        // Percentage widths only in a block: in a grid or flex parent, sprig-flow sizes a flex container's height from
        // its text wrapped at its min-content width, not at the width it gets (as CSS does, and Sprig).
        let block = r#"<div class="blk"><div class="b">OK</div><div class="b">Save changes</div>
            <div class="b">a much longer label that wraps across several lines</div><button>Button</button></div>"#;
        let html = r#"<div class="blk"><div class="b">OK</div><div class="b">Save changes</div>
            <div class="b">a much longer label that wraps across several lines</div>
            <div class="b">supercalifragilisticexpialidocious</div><button>Button</button></div>
            <div class="grid"><div class="b">OK</div><div class="b">a longer label that wraps</div></div>
            <div class="row"><div class="b">OK</div><div class="b">a much longer label that wraps across lines</div>
            </div><div class="abs"><div class="b">positioned label</div></div>"#;
        let base = ".blk { width: 160px } .grid { display: grid; grid-template-columns: 70px 1fr; width: 200px }
            .row { display: flex; width: 180px; align-items: flex-start } .abs { position: relative; height: 40px }
            .abs .b { position: absolute; left: 3px; top: 2px }";
        let aligns = [
            "",
            "align-items: center",
            "align-items: flex-end",
            "align-items: start",
            "align-items: stretch",
        ];
        let justifies = [
            "",
            "justify-content: center",
            "justify-content: flex-end",
            "justify-content: end",
        ];
        let sizes = [
            "",
            "width: fit-content",
            "width: 120px; height: 40px",
            "width: 20px; height: 8px",
            "min-width: 150px",
            "max-width: 40px",
            "width: 50%",
        ];
        let extras = [
            "",
            "padding: 1px 6px; border: 1px solid",
            "white-space: nowrap",
            "text-align: center; padding: 3px",
            "font-size: 20px; line-height: 1.5",
        ];
        let mut engine = TextEngine::new();
        for align in aligns {
            for justify in justifies {
                for size in sizes {
                    for extra in extras {
                        let b = format!("display: flex; {align}; {justify}; {size}; {extra}");
                        let css = format!("{base} .b {{ {b} }} button {{ {align}; {justify}; {size}; {extra} }}");
                        let page = match size {
                            s if s.contains("fit-content") => short,
                            s if s.contains('%') => block,
                            _ => html,
                        };
                        let [fast, plain] = fast_and_plain(page, &css, fixed(400.0, 600.0), &mut engine);
                        assert_same_layout(&fast, &plain, &b);
                    }
                }
            }
        }
    }

    #[test]
    fn fit_content_labels_wrap_in_the_space_they_have() {
        let p = page(
            r#"<div id="w"><div id="a">a much longer label that wraps across several lines</div>
            <button id="b">a much longer button label that wraps</button></div>"#,
            "#w { width: 160px } #a { display: flex; width: fit-content; justify-content: center }",
            fixed(400.0, 300.0),
        );
        let a = p.by_id("a");
        assert_eq!(a.rect.w, 160.0);
        let text = &p.result.texts[p
            .result
            .children(a)
            .iter()
            .find_map(|i| match i {
                Item::Text(t) => Some(*t),
                Item::Box(_) => None,
            })
            .unwrap()];
        assert_eq!(text.rect.w, 160.0);
        assert!(text.paragraph.lines.len() > 1);
        // A button's label wraps too, the button as wide as its container.
        let b = p.by_id("b");
        assert_eq!(b.rect.w, 160.0);
        assert!(p.result.texts.last().unwrap().paragraph.lines.len() > 1);
    }

    #[test]
    fn text_that_moves_nothing_keeps_the_boxes() {
        let mut cells = String::new();
        for i in 0..8 {
            cells += &format!(r#"<span class="n" id="n{i}">{i}.00</span>"#);
        }
        let html = format!(
            r#"<div class="grid">{cells}</div><div class="fixed" id="f">label</div><p id="p">A paragraph</p>
            <div class="row"><span class="n" id="r">1.00</span><span>after</span></div>"#
        );
        let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 2px 8px; padding: 8px }
            .n { text-align: right } .fixed { width: 120px } .row { display: flex; gap: 4px }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(&html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let mut texts = Vec::new();
        let mut moved = Vec::new();
        // Each change, whether it should move nothing, in order: the kept tree carries every one into the next.
        let changes = [
            // A leaf's first change is measured again: what it was asked is kept only from then on.
            ("n2", "2.01", false),
            ("n3", "3.01", false),
            ("n5", "5.01", false),
            ("n6", "6.01", false),
            ("f", "label!", false),
            ("p", "A paragraph!", false),
            ("r", "1.01", false),
            ("n2", "9.99", true),
            ("n3", "12345.67", true),
            ("n2", "a cell long enough to wrap onto more lines", false),
            ("n2", "3.00", false),
            ("n2", "4.00", true),
            // Wider than its column: the columns move, and aren't the fr share until it's gone.
            ("n5", "WWWWWWWWWWWWWWWWWWWW", false),
            ("n5", "5.00", false),
            ("n6", "6.50", true),
            ("f", "other", true),
            ("p", "Another paragraph", true),
            (
                "p",
                "A paragraph that is long enough to wrap onto a second line in this page",
                false,
            ),
            (
                "p",
                "And one more paragraph that is long enough to wrap onto a second line in this page",
                true,
            ),
            // A flex item's width is its text's.
            ("r", "22.00", false),
        ];
        for (id, text_now, kept) in changes {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text_now);
            let before = live.built.as_ref().unwrap().kept;
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("{id} = {text_now:?}");
            assert_eq!(
                live.built.as_ref().unwrap().kept - before,
                kept as usize,
                "{what}: kept"
            );
            // What moves nothing is laid out again where it was, but for text a flex row places by its width. On
            // a page of a set height, what moves boxes reads out again in place only the boxes it moved.
            if kept && id != "r" {
                assert!(new.is_none(), "{what}: in place");
            }
            match new {
                Some(new) => live.recycle(std::mem::replace(&mut last, new)),
                None => {
                    let changed = last.texts.iter().position(|x| x.content.text == text_now).unwrap();
                    if kept && id != "r" {
                        assert_eq!(texts, [changed], "{what}: texts");
                        assert!(moved.is_empty(), "{what}: moved");
                    } else {
                        assert!(texts.contains(&changed), "{what}: texts");
                    }
                }
            }
            moved.clear();
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                &what,
            );
        }
    }

    /// A pass takes the texts that stay the same from the layout the last pass made, which keeps only where they
    /// were to compare (see [`Held::Lent`]); a text whose lines change, or whose content does, is laid out afresh.
    /// What it makes is what a fresh layout makes.
    #[test]
    fn texts_that_stay_the_same_are_handed_on() {
        let html = r#"<p>One</p><div class="row"><span id="a">Two</span><span>words</span></div>
            <p>Three is a longer paragraph of words that wraps onto more lines when narrow</p>"#;
        let css = ".row { display: flex; justify-content: space-between }";
        let (wide, narrow) = (fixed(600.0, 300.0), fixed(200.0, 300.0));
        let (mut tree, atoms, styles) = styled(html, css, wide);
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, wide, None);
        let (mut moved, mut texts) = (Vec::new(), Vec::new());
        let mut step = |tree: &Tree, last: &mut LayoutResult, vp: Viewport, changed: &[NodeId], what: &str| {
            let new = live
                .update(
                    tree,
                    &atoms,
                    &styles,
                    &mut engine,
                    vp,
                    changed,
                    last,
                    &mut moved,
                    &mut texts,
                )
                .unwrap_or_else(|| panic!("{what}: a pass"));
            assert_same_layout(&new, &layout(tree, &atoms, &styles, &mut TextEngine::new(), vp), what);
            let old = std::mem::replace(last, new);
            let lent: Vec<_> = old.texts.iter().map(|t| matches!(t.content, Held::Lent(_))).collect();
            for (a, b) in old.texts.iter().zip(&last.texts) {
                // A text lent on is the same one.
                if let Held::Lent(_) = a.content {
                    assert!(Held::ptr_eq(&a.content, &b.content), "{what}: the same content");
                    assert!(Held::ptr_eq(&a.paragraph, &b.paragraph), "{what}: the same paragraph");
                }
                assert!(
                    !matches!(b.content, Held::Lent(_)),
                    "{what}: nothing lent in the new layout"
                );
            }
            live.recycle(old);
            lent
        };
        // The texts that fit unbroken stay the same; the paragraph wraps differently.
        assert_eq!(step(&tree, &mut last, narrow, &[], "narrow"), [true, true, true, false]);
        assert_eq!(step(&tree, &mut last, wide, &[], "wide"), [true, true, true, false]);
        // A content that changed isn't the one before.
        let a = atoms.get("a").unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        let t = tree.children(el).next().unwrap();
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set("Twenty");
        assert_eq!(
            step(&tree, &mut last, narrow, &[t], "changed"),
            [true, false, true, false]
        );
    }

    /// Blocks whose width changes, and that the boxes in them stretch across, are laid out at the new width from
    /// their elastic records wherever those hold, and as a fresh layout has them at every width: with text that
    /// wraps when narrow, percentages, a flex row or a set width inside, and text changed after.
    #[test]
    fn resized_blocks_stretch_as_laid_out_afresh() {
        let mut cards = String::new();
        for i in 0..12 {
            cards += &format!(
                r#"<div class="card c{i}"><p class="label">Label {i}</p><p class="value" id="v{i}">{}</p><button>Open</button><div class="nest"><p>deep {i}</p></div></div>"#,
                i * 1234
            );
        }
        let html = format!(r#"<div class="grid">{cards}</div>"#);
        let base = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; padding: 8px }
            .card { border: 1px solid; padding: 8px } .label { margin: 0; font-size: 11px }
            .value { margin: 2px 0 6px; font-size: 18px } button { padding: 2px 8px; border: 1px solid }
            .nest { margin: 4px 2px; padding: 3px }";
        let fixtures = [
            ("cards", ""),
            (
                "aligned",
                ".card { text-align: center } .value { text-align: right; margin: 10px 0 } .label { margin: 6px 0 }",
            ),
            ("percent padding", ".card { padding: 2% }"),
            ("percent margin", ".value { margin: 0 5% }"),
            ("flex row", ".nest { display: flex }"),
            ("set width", ".nest { width: 50px }"),
            ("wrapping", ".label { font-size: 24px }"),
        ];
        let widths = [800.0, 700.0, 800.0, 1200.0, 300.0, 120.0, 800.0, 650.0, 651.5];
        for (name, extra) in fixtures {
            let css = format!("{base} {extra}");
            let vp = |w| Viewport {
                width: w,
                height: 600.0,
                auto_height: true,
            };
            let (mut tree, atoms, styles) = styled(&html, &css, vp(widths[0]));
            let mut live = Layouter::default();
            let mut engine = TextEngine::new();
            live.layout(&tree, &atoms, &styles, &mut engine, vp(widths[0]), None);
            for &w in &widths[1..] {
                let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(w), Some(&[]));
                let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(w));
                assert_same_layout(&got, &fresh, &format!("{name} at {w}"));
            }
            let stretched = live.built.as_ref().unwrap().boxes.stretched;
            match name {
                "cards" | "aligned" | "wrapping" => assert!(stretched > 0, "{name}: none stretched"),
                "percent padding" | "percent margin" | "flex row" | "set width" => {
                    assert_eq!(stretched, 0, "{name}: stretched")
                }
                _ => unreachable!(),
            }
            // New text after a resize, longer and shorter, then resized again.
            let a = atoms.get("v3").unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            let t = tree.children(el).next().unwrap();
            for (text, w) in [
                ("a much longer value than before", 651.5),
                ("1", 640.0),
                ("12,345", 800.0),
            ] {
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                s.set(text);
                let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(651.5), Some(&[t]));
                let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(651.5));
                assert_same_layout(&got, &fresh, &format!("{name}: {text:?}"));
                let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(w), Some(&[]));
                let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(w));
                assert_same_layout(&got, &fresh, &format!("{name}: {text:?} at {w}"));
            }
        }
    }

    /// A page of cards keeps a few styles for its boxes, not one each, and lays out as it did.
    #[test]
    fn cards_share_their_box_styles() {
        let mut cards = String::new();
        for i in 0..100 {
            cards += &format!(r#"<div class="card"><p class="label">L{i}</p><p class="value">{i}</p></div>"#);
        }
        let html = format!(r#"<div class="grid">{cards}</div>"#);
        let css = ".grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 8px }
            .card { padding: 8px; border: 1px solid } .label { margin: 0 } .value { margin: 2px 0 6px }";
        let vp = fixed(400.0, 300.0);
        let (tree, atoms, styles) = styled(&html, css, vp);
        let mut live = Layouter::default();
        let last = live.layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp, None);
        let distinct = live.built.as_ref().unwrap().boxes.distinct_styles();
        assert!(distinct < 16, "{distinct} styles");
        assert_same_layout(
            &last,
            &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
            "cards",
        );
    }

    /// A number that changes again within its envelope (on one line, as tall, and within its column) takes it
    /// without its records being asked again; one outside it is measured again, and moves the boxes it must.
    #[test]
    fn numbers_within_their_envelope_keep_their_records() {
        let mut cells = String::new();
        for i in 0..8 {
            cells += &format!(r#"<span class="n" id="n{i}">{i}.00</span>"#);
        }
        let html = format!(r#"<div class="grid">{cells}</div><div class="wrap"><span id="w">1.00</span></div>"#);
        let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 2px 8px; padding: 8px }
            .n { text-align: right } .wrap { width: 60px }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(&html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        // Each change, whether it moves nothing, and whether it's taken by the envelope.
        let changes = [
            // Measured again, then its records asked again: that leaves the envelope.
            ("n1", "1.25", false, false),
            ("n1", "1.50", true, false),
            ("n1", "17.75", true, true),
            ("n1", "3.5", true, true),
            ("n2", "2.50", false, false),
            ("n2", "2.75", true, false),
            // n2 moved the grid, asking n1 again: its envelope went with that.
            ("n1", "88.88", true, false),
            ("n1", "99.99", true, true),
            // Wider than its column: outside it, the columns move.
            ("n1", "WWWWWWWWWWWWWWWWWWWW", false, false),
            ("n1", "1.00", false, false),
            ("n1", "1.10", true, false),
            ("n1", "1.20", true, true),
            // Two lines: outside it, the grid is taller.
            ("n1", "a cell long enough to wrap onto more lines", false, false),
            ("n1", "1.30", false, false),
            ("n1", "1.40", true, false),
            ("n1", "1.50", true, true),
            // A box of a set width holding only text is the text's: not plain, so it has no envelope, and its
            // records are asked again.
            ("w", "2.00", false, false),
            ("w", "3.00", true, false),
            ("w", "4.5", true, false),
            ("w", "a line too long for it", false, false),
        ];
        for (id, text_now, kept, enveloped) in changes {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text_now);
            let built = live.built.as_ref().unwrap();
            let before = (built.kept, built.enveloped);
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("{id} = {text_now:?}");
            let built = live.built.as_ref().unwrap();
            assert_eq!(built.kept - before.0, kept as usize, "{what}: kept");
            assert_eq!(built.enveloped - before.1, enveloped as usize, "{what}: enveloped");
            if kept {
                assert!(new.is_none(), "{what}: in place");
                assert!(moved.is_empty(), "{what}: moved");
            }
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                &what,
            );
        }
    }

    /// Text whose min-content width sprig-flow asks for alone (a grid's fr columns, a flex row's items) answers with
    /// its widest word, and text changes that move it lay out as a fresh layout does: wider and narrower words,
    /// one too wide for its column, and back.
    #[test]
    fn min_content_widths_follow_text_changes() {
        let html = r#"<div class="grid"><div class="card"><p id="g">a label</p><button>Open</button></div>
            <div class="card"><p>two words</p></div><div class="card"><p>three short words</p></div></div>
            <div class="row"><span id="f">some text here</span><span>and more</span></div>"#;
        let css = ".grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px }
            .card { padding: 4px; border: 1px solid } p { margin: 2px 0 6px }
            .row { display: flex; width: 120px } .row span { flex-shrink: 1 }";
        let vp = fixed(300.0, 400.0);
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        let changes = [
            ("g", "a much longer label"),
            ("g", "anextraordinarilylongwordforitscolumn"),
            ("g", "x"),
            ("g", "back to words"),
            ("f", "a"),
            ("f", "unbreakablewordsthatoverflowtherow"),
            ("f", "some text here"),
        ];
        for (id, text_now) in changes {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text_now);
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &format!("{id} = {text_now:?}"));
        }
    }

    /// A table of numbers that all change at once is laid out again in place, every one within its envelope as
    /// tall as it was, as a fresh layout does: each in the lane once it's been measured once since it took its
    /// first new text. One that leaves its envelope, or isn't plain, takes the rest with it the usual way.
    #[test]
    fn number_tables_take_the_lane() {
        let mut html = String::from(r#"<div class="grid">"#);
        for i in 0..12 {
            html.push_str(&format!(r#"<span id="n{i}">{i}.00</span>"#));
        }
        html.push_str("</div>");
        let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 4px } span { text-align: right }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(&html, css, vp);
        let nodes: Vec<NodeId> = (0..12)
            .map(|i| {
                let a = atoms.get(&format!("n{i}")).unwrap();
                let el = tree
                    .descendants(tree.root())
                    .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                    .unwrap();
                tree.children(el).next().unwrap()
            })
            .collect();
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        // Each frame's texts (a number each, `{}` the cell's index), how many cells change, and how many take the
        // lane.
        let frames: [(&str, usize, usize); 12] = [
            ("{}.25", 12, 0),
            ("{}.50", 12, 0),
            ("{}.75", 12, 12),
            ("1{}.5", 12, 12),
            // Two lines in a cell: the grid is taller.
            ("{} a cell long enough to wrap onto more lines", 12, 0),
            ("{}.00", 12, 0),
            ("{}.10", 12, 0),
            ("{}.20", 12, 12),
            // One that leaves the lane, the rest as it left them: they take their texts back.
            ("{} a cell long enough to wrap onto more lines", 1, 0),
            ("{}.30", 12, 0),
            ("{}.40", 12, 0),
            ("{}.45", 12, 12),
        ];
        let mut changed = nodes.clone();
        let mut was_laned = 0;
        for (f, (pattern, cells, laned)) in frames.into_iter().enumerate() {
            changed.truncate(cells);
            changed.extend_from_slice(&nodes[changed.len()..cells]);
            for (i, &t) in changed.iter().enumerate() {
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                s.set(&pattern.replace("{}", &i.to_string()));
            }
            let before = live.built.as_ref().unwrap().laned;
            let planned = live.lane.planned;
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &changed,
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("frame {f}: {pattern:?}");
            assert_eq!(live.built.as_ref().unwrap().laned - before, laned, "{what}");
            // Taken as the frame before took the same, the lane finds nothing again.
            let again = if laned > 0 && was_laned == changed.len() {
                laned
            } else {
                0
            };
            assert_eq!(live.lane.planned - planned, again, "{what}");
            was_laned = laned;
            if laned > 0 {
                assert!(new.is_none(), "{what}");
                assert_eq!(texts.len(), changed.len(), "{what}");
            }
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &what);
            for (a, b) in last.texts.iter().zip(&fresh.texts) {
                assert_eq!(a.content.text, b.content.text, "{what}");
                assert_eq!(a.content.runs, b.content.runs, "{what}");
            }
        }
        // Resized after the lane: the boxes holding what it laid out stretch as they hold now.
        for w in [300.0, 120.0, 520.0, 60.0, 400.0] {
            let got = live.layout(&tree, &atoms, &styles, &mut engine, fixed(w, 300.0), Some(&[]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), fixed(w, 300.0));
            assert_same_layout(&got, &fresh, &format!("resized to {w}"));
        }
        // Laid out whole after the lane, one text changed, with no layout to take the leaves' texts back from:
        // built again, the rest as they were, as a fresh layout is.
        let NodeKind::Text(s) = &mut tree.get_mut(nodes[0]).unwrap().kind else {
            panic!("text")
        };
        s.set("0.50");
        let whole = live.layout(&tree, &atoms, &styles, &mut engine, vp, Some(&nodes[..1]));
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&whole, &fresh, "laid out whole");
        for (a, b) in whole.texts.iter().zip(&fresh.texts) {
            assert_eq!(a.content.text, b.content.text, "laid out whole");
        }
    }

    /// The same texts changing frame after frame are taken by the lane where it found them the frame before,
    /// and lay out as a fresh layout does, with restyles, resizes, other texts changing and a text leaving the
    /// lane between them: each makes the lane find where its texts go again.
    #[test]
    fn lane_plans_hold_only_while_nothing_else_changes() {
        let mut html = String::from(r#"<div class="grid">"#);
        for i in 0..12 {
            html.push_str(&format!(r#"<span id="n{i}">{i}.00</span>"#));
        }
        html.push_str("</div>");
        let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 4px } span { text-align: right }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, plain) = styled(&html, css, vp);
        // The same page styled otherwise: its first number padded, and every number spaced out.
        let css2 = format!("{css} #n0 {{ padding-left: 6px }} span {{ letter-spacing: 1px }}");
        let (_, _, padded) = styled(&html, &css2, vp);
        let els: Vec<NodeId> = (0..12)
            .map(|i| {
                let a = atoms.get(&format!("n{i}")).unwrap();
                tree.descendants(tree.root())
                    .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                    .unwrap()
            })
            .collect();
        let nodes: Vec<NodeId> = els.iter().map(|&el| tree.children(el).next().unwrap()).collect();
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &plain, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        enum Step {
            /// The first so many numbers change, to `{}.` and these digits.
            Numbers(usize, &'static str),
            /// The first number's element is restyled, padded or not.
            Restyle(bool),
            /// Laid out at another width, then this one again.
            Resize(f32),
        }
        use Step::*;
        let steps = [
            Numbers(12, "25"),
            Numbers(12, "50"),
            Numbers(12, "75"),
            Numbers(12, "80"),
            Numbers(12, "85"),
            Numbers(6, "90"),
            Numbers(6, "95"),
            Numbers(6, "10"),
            Numbers(12, "15"),
            Numbers(12, "20"),
            Numbers(12, "30"),
            Restyle(true),
            Numbers(12, "35"),
            Numbers(12, "40"),
            Numbers(12, "45"),
            Numbers(12, "55"),
            Resize(250.0),
            Numbers(12, "60"),
            Numbers(12, "65"),
            Numbers(12, "70"),
            Numbers(12, "71"),
            // One too long for its cell: none is taken.
            Numbers(1, "00 far too long for one cell of the grid"),
            Numbers(12, "72"),
            Numbers(12, "73"),
            Numbers(12, "74"),
            Numbers(12, "76"),
            Restyle(false),
            Numbers(12, "77"),
            Numbers(12, "78"),
            Numbers(12, "79"),
            Numbers(12, "81"),
        ];
        let (mut styles, mut was) = (&plain, Vec::<NodeId>::new());
        for (f, step) in steps.into_iter().enumerate() {
            let what = format!("step {f}");
            let (laned, planned) = (live.built.as_ref().unwrap().laned, live.lane.planned);
            let changed: Vec<NodeId> = match step {
                Numbers(cells, digits) => {
                    for (i, &t) in nodes[..cells].iter().enumerate() {
                        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                            panic!("text")
                        };
                        s.set(&format!("{i}.{digits}"));
                    }
                    nodes[..cells].to_vec()
                }
                Restyle(padded_now) => {
                    styles = if padded_now { &padded } else { &plain };
                    els.clone()
                }
                Resize(w) => {
                    let other = live.layout(&tree, &atoms, styles, &mut engine, fixed(w, 300.0), Some(&[]));
                    let fresh = layout(&tree, &atoms, styles, &mut TextEngine::new(), fixed(w, 300.0));
                    assert_same_layout(&other, &fresh, &what);
                    live.recycle(std::mem::replace(&mut last, other));
                    was.clear();
                    Vec::new()
                }
            };
            texts.clear();
            if let Some(new) = live.update(
                &tree,
                &atoms,
                styles,
                &mut engine,
                vp,
                &changed,
                &mut last,
                &mut moved,
                &mut texts,
            ) {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let laned = live.built.as_ref().unwrap().laned - laned;
            let planned = live.lane.planned - planned;
            // Where the texts go is known only when the step before took the same and nothing else was done.
            assert!(laned == 0 || laned == changed.len(), "{what}");
            assert_eq!(planned, if laned > 0 && was == changed { laned } else { 0 }, "{what}");
            was = if laned > 0 { changed } else { Vec::new() };
            let fresh = layout(&tree, &atoms, styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &what);
            for (a, b) in last.texts.iter().zip(&fresh.texts) {
                assert_eq!(a.content.text, b.content.text, "{what}");
                assert_eq!(a.content.runs, b.content.runs, "{what}");
            }
        }
        assert!(live.lane.planned >= 12 * 6, "planned {}", live.lane.planned);
    }

    /// Cards whose values the lane takes, longer than they were, are then resized as a fresh layout has them,
    /// wider and narrower, down to widths the old values fit at but the new ones wrap at.
    #[test]
    fn lane_texts_resize_as_laid_out_afresh() {
        let mut html = String::from(r#"<div class="grid">"#);
        for i in 0..4 {
            html.push_str(&format!(r#"<div class="card"><p id="v{i}">1 {i}</p></div>"#));
        }
        html.push_str("</div>");
        let css = ".grid { display: flex; flex-direction: column; padding: 4px }
            .card { border: 1px solid; padding: 4px } p { margin: 0 }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(&html, css, vp);
        let nodes: Vec<NodeId> = (0..4)
            .map(|i| {
                let a = atoms.get(&format!("v{i}")).unwrap();
                let el = tree
                    .descendants(tree.root())
                    .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                    .unwrap();
                tree.children(el).next().unwrap()
            })
            .collect();
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        for pattern in ["2 {}", "3 {}", "4 {}", "123456 7890{}"] {
            for (i, &t) in nodes.iter().enumerate() {
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                s.set(&pattern.replace("{}", &i.to_string()));
            }
            if let Some(new) = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &nodes,
                &mut last,
                &mut moved,
                &mut texts,
            ) {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            texts.clear();
        }
        assert!(live.built.as_ref().unwrap().laned >= 8, "the lane took them");
        for w in [200.0, 400.0, 70.0, 300.0, 50.0] {
            let got = live.layout(&tree, &atoms, &styles, &mut engine, fixed(w, 300.0), Some(&[]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), fixed(w, 300.0));
            assert_same_layout(&got, &fresh, &format!("resized to {w}"));
        }
        assert!(live.built.as_ref().unwrap().boxes.stretched > 0, "none stretched");
    }

    /// Text whose characters alone change, in a leaf of that one text node, takes them without its run being read
    /// again, and lays out as a fresh layout does; text a white-space rule would change, or a leaf of more than
    /// one node, is read again as before.
    #[test]
    fn many_texts_lay_out_on_threads_as_on_one() {
        let numbers = 700;
        let html: String = (0..numbers).map(|i| format!("<span>{i}.00</span>")).collect();
        let html = format!(r#"<div class="grid">{html}</div>"#);
        let css = ".grid { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px } span { text-align: right }";
        let vp = fixed(700.0, 3000.0);
        let (mut tree, atoms, styles) = styled(&html, css, vp);
        let spans: Vec<NodeId> = tree
            .descendants(tree.root())
            .filter(|&n| matches!(tree.node(n).kind, NodeKind::Text(_)))
            .collect();
        assert_eq!(spans.len(), numbers);
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        live.set_jobs(Pool::new(sprig_jobs::Scoped(4)));
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        // Each round: what every number becomes, whether the workers leave them to the engine, and whether the
        // lane takes them (once the cells have learned their envelopes, two rounds after a layout).
        type Number<'a> = &'a dyn Fn(usize) -> String;
        let rounds: [(Number<'_>, bool, bool); 8] = [
            (&|i| format!("{}.25", i * 3), false, false),
            (&|i| format!("{}.5", i * 7 % 1000), false, false),
            (&|i| format!("{}.75", i), false, true),
            (&|i| format!("{}.8", i * 11 % 1000), true, true),
            // One too wide for its column, among many that fit: none is taken.
            (
                &|i| {
                    if i == 500 {
                        "a number far too wide for any column".into()
                    } else {
                        format!("{i}.1")
                    }
                },
                false,
                false,
            ),
            (&|i| format!("{i}.0"), false, false),
            (&|i| format!("{i}.2"), false, false),
            (&|i| format!("{i}.3"), false, true),
        ];
        let mut was_laned = false;
        for (k, (number, declined, laned)) in rounds.into_iter().enumerate() {
            for (i, &t) in spans.iter().enumerate() {
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                s.set(&number(i));
            }
            live.lane.declined = declined;
            let before = live.built.as_ref().map_or(0, |b| b.laned);
            let (retried, planned) = (live.lane.retried, live.lane.planned);
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &spans,
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("round {k}");
            let taken = live.built.as_ref().map_or(0, |b| b.laned).saturating_sub(before);
            assert_eq!(taken, if laned { numbers } else { 0 }, "{what}");
            // The workers lay every number out themselves, their shapers learning as the engine's does.
            let left = if laned && declined { numbers } else { 0 };
            assert_eq!(live.lane.retried - retried, left, "{what}");
            // Taken as the round before took them, where each goes is known.
            let again = if laned && was_laned { numbers } else { 0 };
            assert_eq!(live.lane.planned - planned, again, "{what}");
            was_laned = laned;
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &what);
            for (a, b) in last.texts.iter().zip(&fresh.texts) {
                assert_eq!(a.content.text, b.content.text, "{what}");
                assert_eq!(a.paragraph.glyphs, b.paragraph.glyphs, "{what}");
            }
        }
    }

    #[test]
    fn plain_text_changes_skip_reading_the_run() {
        let html = r#"<div class="grid"><span id="n">1.00</span><span id="l">a label</span></div>
            <p id="m">mixed <b>bold</b> text</p><div id="p">pre</div><div class="wrap"><span id="w">short</span></div>"#;
        let css = ".grid { display: grid; grid-template-columns: repeat(2, 1fr); gap: 4px } #n { text-align: right }
            .wrap { width: 80px } b { font-size: 20px } #p { white-space: pre }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        // Each change, and whether it skips reading the run.
        let changes = [
            ("n", "2.50", true),
            ("n", "12345.67", true),
            ("l", "another label here", true),
            ("l", "x", true),
            ("p", "pre text", true),
            // What white-space rules change.
            ("l", " leading", false),
            ("l", "trailing ", false),
            ("l", "two  spaces", false),
            ("l", "a\ttab", false),
            ("p", "a\nnewline", false),
            ("l", "caf\u{e9}", false),
            // Read again, each is still one run: plain text after it skips reading it again.
            ("p", "back", true),
            ("l", "plain again", true),
            // A leaf of more than one node: text in an element in its run.
            ("m", "changed ", false),
            ("w", "a line too long for its box", false),
        ];
        for (id, text_now, retexted) in changes {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text_now);
            let before = live.built.as_ref().unwrap().retexted;
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("{id} = {text_now:?}");
            assert_eq!(
                live.built.as_ref().unwrap().retexted - before,
                retexted as usize,
                "{what}"
            );
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &what);
            for (a, b) in last.texts.iter().zip(&fresh.texts) {
                assert_eq!(a.content.text, b.content.text, "{what}");
                assert_eq!(a.content.runs, b.content.runs, "{what}");
                assert_eq!(a.content.run_styles, b.content.run_styles, "{what}");
            }
        }
    }

    /// Text the lane keeps changing holds its own content and paragraph, changed in place; anything else done
    /// shares the content with its leaf again (from boxes and shared contents the lane keeps, so going back and
    /// forth makes none), and the lane takes it as its own again after. Each step is as laid out afresh.
    #[test]
    fn laned_texts_hold_their_own_and_share_again() {
        let html =
            r#"<div class="grid"><span id="a">1.00</span><span id="b">2.00</span><span id="c">label</span></div>"#;
        let css = ".grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px }";
        let vp = fixed(400.0, 300.0);
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let (a, b, c) = (text(&tree, "a"), text(&tree, "b"), text(&tree, "c"));
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let (mut texts, mut moved) = (Vec::new(), Vec::new());
        let index = |last: &LayoutResult, now: &str| last.texts.iter().position(|t| t.content.text == now).unwrap();
        // Each step: the texts it changes, to what, and whether the lane takes them: `None` while it's measuring
        // them again, and may or may not.
        type Step<'a> = (&'a [(NodeId, &'a str)], Option<bool>);
        let steps: [Step<'_>; 12] = [
            (&[(a, "1.25"), (b, "2.25")], None),
            (&[(a, "1.50"), (b, "2.50")], None),
            (&[(a, "1.75"), (b, "2.75")], Some(true)),
            (&[(a, "1.80"), (b, "2.80")], Some(true)),
            // Not plain text: laid out the general way, the contents shared again first.
            (&[(c, "two  spaces")], Some(false)),
            (&[(a, "3.00"), (b, "4.00")], None),
            (&[(a, "3.10"), (b, "4.10")], None),
            (&[(a, "3.20"), (b, "4.20")], Some(true)),
            (&[(c, "back  again")], Some(false)),
            (&[(a, "5.00"), (b, "6.00")], None),
            (&[(a, "5.10"), (b, "6.10")], None),
            (&[(a, "5.20"), (b, "6.20")], Some(true)),
        ];
        for (k, (changes, laned)) in steps.into_iter().enumerate() {
            for &(n, now) in changes {
                let NodeKind::Text(s) = &mut tree.get_mut(n).unwrap().kind else {
                    panic!("text")
                };
                s.set(now);
            }
            let ids: Vec<NodeId> = changes.iter().map(|c| c.0).collect();
            let before = live.built.as_ref().unwrap().laned;
            texts.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &ids,
                &mut last,
                &mut moved,
                &mut texts,
            );
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            moved.clear();
            let what = format!("step {k}");
            let took = live.built.as_ref().unwrap().laned - before;
            if let Some(laned) = laned {
                assert_eq!(took, if laned { changes.len() } else { 0 }, "{what}");
            }
            if took > 0 {
                for &(_, now) in changes {
                    let t = &last.texts[index(&last, now)];
                    assert!(matches!(t.content, Held::Own(_)), "{what}: own content");
                    assert!(matches!(t.paragraph, Held::Own(_)), "{what}: own paragraph");
                }
            }
            if laned == Some(false) {
                // Every content its leaf's again.
                let built = live.built.as_ref().unwrap();
                for leaf in &built.leaves {
                    if let Walked::Text { index, .. } = leaf.walked {
                        assert!(!leaf.stale, "{what}");
                        assert!(last.texts[index as usize].content.is(&leaf.content), "{what}: shared");
                    }
                }
            }
            // Going back and forth keeps two of each at most, made the first time.
            assert!(live.lane.boxes.len() + live.lane.arcs.len() <= 2, "{what}");
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&last, &fresh, &what);
            for (x, y) in last.texts.iter().zip(&fresh.texts) {
                assert_eq!(x.content.text, y.content.text, "{what}");
                assert_eq!(x.content.runs, y.content.runs, "{what}");
                assert_eq!(x.paragraph.glyphs.len(), y.paragraph.glyphs.len(), "{what}");
            }
        }
    }

    /// On a page of automatic height, texts that move boxes read out again in place only what they moved, as on
    /// a page of a set height, while none of it was the page's bottom: the page grows to a new bottom, and a
    /// text that was the bottom lays the page out again.
    #[test]
    fn texts_that_move_boxes_keep_an_automatic_page() {
        let html = r#"<div class="row"><span id="l">label</span><span id="v">1.00</span></div>
            <div class="tiny"><span id="o">short</span></div><div class="far"></div><p id="end">end</p>"#;
        let css =
            "body { margin: 8px } .row { display: flex; justify-content: space-between; height: 20px; width: 200px }
            .tiny { height: 10px; width: 80px } .far { position: absolute; top: 400px; height: 10px; width: 10px }";
        let vp = Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: true,
        };
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let words = |n: usize| vec!["word"; n].join(" ");
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        // The positioned box is the page's bottom.
        let page = last.size.1;
        assert!(page >= 410.0, "{page}");
        let mut texts = Vec::new();
        let mut moved = Vec::new();
        // Each change, and whether it's read out in place.
        let changes = [
            ("v", "123.45".to_string(), true),
            ("l", "a longer label".to_string(), true),
            // Overflowing its box, above the box that's the page's bottom.
            ("o", words(10), true),
            // Past it: the page grows.
            ("o", words(120), true),
            // What was the bottom isn't any more: the page is laid out again.
            ("o", "short".to_string(), false),
            ("v", "9.99".to_string(), true),
        ];
        for (id, text_now, in_place) in changes {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(&text_now);
            texts.clear();
            moved.clear();
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            let what = format!("{id} = {text_now:?}");
            assert_eq!(new.is_none(), in_place, "{what}: in place");
            if let Some(new) = new {
                live.recycle(std::mem::replace(&mut last, new));
            }
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                &what,
            );
            if text_now == words(120) {
                assert!(last.size.1 > page, "{what}: {:?}", last.size);
            }
        }
        assert_eq!(last.size.1, page);
    }

    /// What a box that clips its overflow holds doesn't reach a page of automatic height's bottom, as a browser's
    /// page doesn't scroll to it. The root element's and the body's overflow is the viewport's, and clips nothing.
    /// Texts in a scroll container read out in place, and leave the page as it was.
    #[test]
    fn clipped_content_stays_off_an_automatic_page() {
        let html = r#"<div class="list"><div class="tall"><span id="t">text</span></div></div>
            <div class="short"><div class="over"></div></div>"#;
        let css = "body { margin: 0; overflow-x: hidden } .list { height: 100px; overflow-y: scroll }
            .tall { height: 5000px } .short { height: 20px } .over { height: 60px }";
        let vp = Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: true,
        };
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        // The list's 100, the short box's 20 and what overflows it, 40 more: the body clips none of it.
        assert_eq!(last.size.1, 160.0);
        let a = atoms.get("t").unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        let t = tree.children(el).next().unwrap();
        let (mut moved, mut texts) = (Vec::new(), Vec::new());
        for text_now in [
            "a longer text",
            "short",
            "words enough to wrap onto more lines in the list's rows",
        ] {
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text_now);
            let new = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            );
            assert!(new.is_none(), "{text_now:?}: in place");
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                text_now,
            );
            assert_eq!(last.size.1, 160.0);
        }
    }

    #[test]
    fn text_that_keeps_changing_lays_out_as_fresh() {
        // Numbers that count, laid out afresh into the paragraphs their last values left: every frame is the frame
        // laid out from scratch, wrapping or not, in a block, a grid cell or a flex row.
        let html = r#"<div class="grid"><span id="a">0</span><span id="b">x</span></div>
            <p id="p">0</p><div class="row"><span id="r">0</span><span>after</span></div>"#;
        let css = ".grid { display: grid; grid-template-columns: repeat(2, 1fr) } #a { text-align: right }
            p { width: 60px } .row { display: flex; gap: 4px }";
        let vp = fixed(300.0, 200.0);
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let mut texts = Vec::new();
        let mut moved = Vec::new();
        for i in 0..24u32 {
            for id in ["a", "p", "r"] {
                let t = text(&tree, id);
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                // Now and then, words enough to wrap in the paragraph.
                *s = if i % 5 == 4 {
                    format!("{i} and then some more words").into()
                } else {
                    format!("{}.{:02}", i * 7, i * 13 % 100).into()
                };
                texts.clear();
                if let Some(new) = live.update(
                    &tree,
                    &atoms,
                    &styles,
                    &mut engine,
                    vp,
                    &[t],
                    &mut last,
                    &mut moved,
                    &mut texts,
                ) {
                    live.recycle(std::mem::replace(&mut last, new));
                }
                assert_same_layout(
                    &last,
                    &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                    &format!("{id} at {i}"),
                );
            }
        }
    }

    #[test]
    fn boxes_of_a_fixed_size_lay_out_alone() {
        // Rows placed absolutely, of a set height or fixed by their insets, whose text changes width: each change
        // lays out its row alone, and every frame is the frame laid out from scratch. A row of automatic height,
        // and one whose text wraps past its height, are laid out with the rest.
        let html = r#"<div class="list">
            <div class="row" id="r0"><span id="a">0</span><span>right</span></div>
            <div class="row" id="r1" style="top: 24px"><span id="b">0</span><div class="pin"><b id="c">0</b></div></div>
            <div class="inset"><span id="d">0</span></div>
            <div class="auto"><span id="e">0</span></div>
        </div>"#;
        let css = ".list { position: relative; height: 200px; margin: 3px }
            .row { position: absolute; top: 0; left: 0; right: 0; height: 24px; display: flex;
                   justify-content: space-between; padding: 2px; box-sizing: border-box }
            .pin { position: absolute; right: 4px; top: 2px }
            .inset { position: absolute; top: 60px; bottom: 100px; left: 10px; right: 50%; display: flex }
            .auto { position: absolute; top: 120px; left: 0; width: 80px }";
        let vp = fixed(300.0, 240.0);
        let (mut tree, atoms, styles) = styled(html, css, vp);
        let text = |tree: &Tree, id: &str| {
            let a = atoms.get(id).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        };
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        let mut texts = Vec::new();
        let mut moved = Vec::new();
        let alone = |live: &Layouter| live.built.as_ref().unwrap().boxes.alone;
        // Only texts change, on a page of a set height: each update reads out again only what it moved.
        let mut in_place = 0;
        for i in 0..16u32 {
            for id in ["a", "b", "c", "d", "e"] {
                let t = text(&tree, id);
                let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                    panic!("text")
                };
                *s = if i % 5 == 4 {
                    format!("{i} and words enough to wrap in a narrow box").into()
                } else {
                    "1".repeat(i as usize % 7 + 1).into()
                };
                let before = alone(&live);
                texts.clear();
                match live.update(
                    &tree,
                    &atoms,
                    &styles,
                    &mut engine,
                    vp,
                    &[t],
                    &mut last,
                    &mut moved,
                    &mut texts,
                ) {
                    Some(new) => live.recycle(std::mem::replace(&mut last, new)),
                    None => in_place += 1,
                }
                assert_same_layout(
                    &last,
                    &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                    &format!("{id} at {i}"),
                );
                if id == "e" {
                    assert_eq!(alone(&live), before, "a box of automatic height lays out with the rest");
                }
            }
        }
        assert!(alone(&live) >= 40, "rows laid out alone: {}", alone(&live));
        assert_eq!(in_place, 80, "read out in place");
    }

    #[test]
    fn math_functions_resolve_against_their_basis() {
        let p = page(
            r#"<div id="c"><div id="a"></div><div id="b"></div><div id="b2"></div><div id="d"></div>
            <div id="e"></div><div id="f"></div><div id="h"></div><div id="i"></div><div id="j"></div>
            <div id="g"><div id="g1"></div><div id="g2"></div></div></div>"#,
            "body { margin: 0 } #c { width: 400px; height: 200px } #c div { height: 1px }
             #a { width: calc(50% - 20px) } #b { width: max(100px, 30%) } #b2 { width: min(100px, 30%) }
             #d { width: clamp(50px, 60% - 150px, 300px) } #e { padding-left: calc(10% + 1em) }
             #f { margin-left: calc(25% + 5px); width: 10px } #h { width: calc(100% / 3) }
             #c #i { height: calc(50% + 2px) } #j { width: 10px; min-width: max(20%, 30px) }
             #g { display: grid; grid-template-columns: calc(25% + 10px) 1fr; column-gap: calc(1% + 1px) }",
            fixed(400.0, 300.0),
        );
        let w = |id| p.by_id(id).rect.w;
        assert_eq!(w("a"), 180.0);
        assert_eq!(w("b"), 120.0);
        assert_eq!(w("b2"), 100.0);
        assert_eq!(w("d"), 90.0);
        assert_eq!(p.by_id("e").padding[3], 56.0);
        assert_eq!(p.by_id("f").rect.x, 105.0);
        assert!((w("h") - 400.0 / 3.0).abs() < 0.01, "{}", w("h"));
        assert_eq!(p.by_id("i").rect.h, 102.0);
        assert_eq!(w("j"), 80.0);
        assert_eq!(w("g1"), 110.0);
        assert_eq!(p.by_id("g2").rect.x, 115.0);
    }

    /// A kept tree laid out at a new viewport, or with an element's style changed, matches a fresh layout.
    #[test]
    fn viewport_lengths_and_math_follow_changes() {
        let html = r#"<div id="a"></div><div id="b"></div><div id="c"><div id="d"></div></div>"#;
        let css = "body { margin: 0 } div { height: 4px } #a { width: calc(50% - 2vw); height: 10vh }
             #b { width: max(10vw, 100px); margin-left: min(5%, 2vh) } #c { width: 25vw; padding: calc(1vmin + 2%) }
             #d { width: clamp(10px, 50% + 1vw, 90%) }";
        let vp = fixed(400.0, 300.0);
        let (tree, atoms, styles) = styled(html, css, vp);
        assert!(!styles.viewport_dependent);
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
        for vp in [fixed(800.0, 600.0), fixed(300.0, 900.0), fixed(400.0, 300.0)] {
            let got = live.layout(&tree, &atoms, &styles, &mut engine, vp, Some(&[]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&got, &fresh, &format!("{vp:?}"));
        }
        let a = {
            let id = atoms.get("a").unwrap();
            tree.descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(id)))
                .unwrap()
        };
        for width in [
            "max(30%, 10px)",
            "calc(20% + 3px)",
            "min(30%, 1vw)",
            "40px",
            "calc(10% + 1em)",
        ] {
            let (_, _, styles) = styled(html, &format!("{css} #a {{ width: {width} }}"), vp);
            let got = live.layout(&tree, &atoms, &styles, &mut engine, vp, Some(&[a]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
            assert_same_layout(&got, &fresh, width);
        }
    }

    /// What a leaf answers from its unwrapped paragraph is what the engine answers, at every width.
    #[test]
    fn leaves_answer_as_the_engine_does() {
        let html = r#"<span id="a">12.50</span><p>two words</p><p style="white-space: nowrap">no wrap here</p>
            <p style="text-align: right">right aligned text</p><p>one-word-hyphenated</p><p>שלום עולם</p>"#;
        let (tree, atoms, styles) = styled(html, "", fixed(400.0, 300.0));
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        live.layout(&tree, &atoms, &styles, &mut engine, fixed(400.0, 300.0), None);
        let built = live.built.as_mut().unwrap();
        assert!(built.leaves.len() >= 6);
        for leaf in &mut built.leaves {
            let (text, runs) = (leaf.content.text.clone(), leaf.content.runs.clone());
            let start = sprig_text::TextAlign::Start;
            let (max, _) = engine.measure(&text, &runs, &leaf.params(None, start));
            for limit in [
                None,
                Some(0.0),
                Some(max * 0.5),
                Some(max - 0.5),
                Some(max),
                Some(max + 10.0),
            ] {
                leaf.cache = [None; 4];
                let (w, h) = engine.measure(&text, &runs, &leaf.params(limit, start));
                let want = (limit.map_or(w, |l| w.min(l)), h);
                assert_eq!(leaf.measured(&mut engine, limit), want, "{text:?} at {limit:?}");
                if let Some(l) = limit {
                    let rect = Rect::new(0.0, 0.0, l, h);
                    let (p, align) = leaf.paragraph(&mut engine, rect);
                    let (q, align_q) = engine.layout_unaligned(&text, &runs, &leaf.params(Some(l + 1e-3), leaf.align));
                    assert_eq!((&*p, align), (&*q, align_q), "{text:?} laid out at {l}");
                }
            }
            leaf.min_content = None;
            let min = engine.min_content_width(&text, &runs, Some(leaf.line_height));
            assert_eq!(leaf.min_content(&mut engine), min, "{text:?} min-content");
        }
    }

    /// A text leaf's layout, and a plain box's, worked out directly, is sprig-flow's for its style, whatever it's
    /// asked.
    #[test]
    fn plain_leaves_lay_out_as_sprig_flow_has_them() {
        use sprig_flow::{AvailableSpace as A, Size};
        let spaces = [
            A::Definite(0.0),
            A::Definite(57.5),
            A::Definite(-3.0),
            A::MinContent,
            A::MaxContent,
        ];
        let knowns = [None, Some(0.0), Some(40.0), Some(-2.0)];
        let text = |known: Size<Option<f32>>, avail: Size<A>| {
            let fit = |a: A| match a {
                A::Definite(w) => w.min(80.0),
                A::MinContent => 30.0,
                A::MaxContent => 80.0,
            };
            Size {
                width: known.width.unwrap_or_else(|| fit(avail.width)),
                height: known
                    .height
                    .unwrap_or(if fit(avail.width) < 40.0 { 38.0 } else { 19.0 }),
            }
        };
        // An empty box measures nothing.
        let empty = |known: Size<Option<f32>>, _: Size<A>| Size {
            width: known.width.unwrap_or(0.0),
            height: known.height.unwrap_or(0.0),
        };
        let block = sprig_flow::Style {
            display: sprig_flow::Display::Block,
            ..sprig_flow::Style::DEFAULT
        };
        let plain = [
            (sprig_flow::Style::DEFAULT, false),
            (block.clone(), true),
            (
                sprig_flow::Style {
                    display: sprig_flow::Display::Grid,
                    ..sprig_flow::Style::DEFAULT
                },
                false,
            ),
            (
                sprig_flow::Style {
                    position: sprig_flow::Position::Absolute,
                    ..block.clone()
                },
                false,
            ),
            (
                sprig_flow::Style {
                    contain: sprig_flow::Contain::PAINT,
                    ..block.clone()
                },
                false,
            ),
        ];
        for (style, collapsible) in &plain {
            assert_eq!(plain_style(style), Some(*collapsible), "{style:?}");
        }
        // What isn't plain is laid out by sprig-flow.
        let lp = sprig_flow::LengthPercentage::length(2.0);
        let not_plain = [
            sprig_flow::Style {
                padding: sprig_flow::Rect {
                    left: lp,
                    right: lp,
                    top: lp,
                    bottom: lp,
                },
                ..block.clone()
            },
            sprig_flow::Style {
                min_size: Size {
                    width: sprig_flow::LengthPercentageAuto::auto(),
                    height: sprig_flow::LengthPercentageAuto::length(10.0),
                },
                ..block.clone()
            },
            sprig_flow::Style {
                overflow: sprig_flow::Point {
                    x: sprig_flow::Overflow::Visible,
                    y: sprig_flow::Overflow::Hidden,
                },
                ..block.clone()
            },
        ];
        for style in &not_plain {
            assert_eq!(plain_style(style), None, "{style:?}");
        }
        for (style, collapsible) in &plain {
            for measure in [&text as &dyn Fn(Size<Option<f32>>, Size<A>) -> Size<f32>, &empty] {
                each_leaf_input(&spaces, &knowns, |input| {
                    let want = sprig_flow::compute_leaf_layout(input, style, |_, _| 0.0, measure);
                    let got = plain_leaf_layout(input, *collapsible, measure);
                    assert_eq!(got, want, "{style:?} {input:?}");
                });
            }
        }
    }

    /// Calls `f` with leaf layout inputs of every run and sizing mode, known size and available space from
    /// those given.
    fn each_leaf_input(spaces: &[AvailableSpace], knowns: &[Option<f32>], mut f: impl FnMut(sprig_flow::LayoutInput)) {
        use sprig_flow::{RunMode, Size};
        for run_mode in [RunMode::ComputeSize, RunMode::PerformLayout] {
            for sizing_mode in [
                sprig_flow::SizingMode::InherentSize,
                sprig_flow::SizingMode::ContentSize,
            ] {
                for (w, h) in knowns.iter().flat_map(|&w| knowns.iter().map(move |&h| (w, h))) {
                    for (aw, ah) in spaces.iter().flat_map(|&w| spaces.iter().map(move |&h| (w, h))) {
                        let input = sprig_flow::LayoutInput {
                            run_mode,
                            sizing_mode,
                            known_dimensions: Size { width: w, height: h },
                            available_space: Size { width: aw, height: ah },
                            parent_size: Size {
                                width: Some(100.0),
                                height: None,
                            },
                            ..sprig_flow::LayoutInput::HIDDEN
                        };
                        f(input);
                    }
                }
            }
        }
    }
}
