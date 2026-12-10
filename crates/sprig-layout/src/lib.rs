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
    FontStyle, GridAutoFlow, ItemAlign, Overflow, OverflowWrap, Position, TextAlign, TextDirection, TextTransform,
    VerticalAlign, WhiteSpace, WordBreak, stacks,
};
use sprig_style::values::{
    Breadth, Calc, GridAreas, GridLine, Length, LengthAuto, LengthCtx, Repeat, Root, Size, Track, TrackSize,
};
use sprig_text::{FontId, Line, Paragraph, ParagraphParams, TextEngine, TextRun};

mod boxes;
mod builder;
mod built;
mod convert;
mod lanes;
mod layouter;
mod leaf;
mod sizing;
mod walk;

use builder::*;
use convert::*;
pub use layouter::*;
use leaf::*;
use sizing::*;
pub use walk::*;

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
    /// Where the run sits up and down in its line: its elements' `vertical-align`, added up.
    pub align: RunAlign,
}

/// Where a run sits up and down in its line (CSS `vertical-align`): raised, or at the line's top or bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunAlign {
    /// Pixels above the line's baseline (below it if negative).
    pub raise: f32,
    /// For an inline box, raised by these shares of its ascent and descent too, once it's sized: `middle`,
    /// `text-top` and `text-bottom` go by its height. Text has them added into `raise`.
    pub ascent: f32,
    pub descent: f32,
    /// At the line's top or bottom instead, if not `None`.
    pub edge: Edge,
}

/// The edge of its line a run sits at: [`RunAlign::edge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    None,
    Top,
    Bottom,
}

impl RunAlign {
    /// The run's alignment as its text is laid out: an inline box's shares of its height are left to its size.
    pub fn text(&self) -> sprig_text::VerticalAlign {
        match self.edge {
            Edge::None => sprig_text::VerticalAlign::Raise(self.raise),
            Edge::Top => sprig_text::VerticalAlign::Top,
            Edge::Bottom => sprig_text::VerticalAlign::Bottom,
        }
    }

    /// `own`, an element's alignment against its parent, inside this one, its parent's.
    fn within(self, own: RunAlign) -> RunAlign {
        match (own.edge, self.edge) {
            (Edge::None, Edge::None) => RunAlign {
                raise: self.raise + own.raise,
                ..own
            },
            (Edge::None, _) => self,
            _ => own,
        }
    }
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

impl InlineText {
    /// Whether it holds inline boxes (`inline-block`, `inline-flex`, `inline-grid`), each an
    /// [`INLINE_BOX`](sprig_text::INLINE_BOX) glyph that isn't drawn.
    pub fn has_boxes(&self) -> bool {
        self.runs.iter().any(|r| r.inline_box.is_some())
    }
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

#[cfg(test)]
mod tests;
