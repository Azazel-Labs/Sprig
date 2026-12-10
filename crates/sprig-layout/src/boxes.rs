//! The box tree sprig-flow lays out: flat arrays that a rebuild clears and fills again, with every node's children in
//! one shared list, so building and laying out allocate only while the arrays grow. What sprig-flow reads most, styles,
//! caches and layouts, each have an array of their own, so going through a box's children reads them close
//! together rather than a whole node apart. Styles are kept once each however many boxes have them (a page of
//! cards has a few, not one per box), so the ones sprig-flow reads stay in cache.
mod inline;
mod stretch;
mod view;

pub(crate) use inline::Objects;
pub(crate) use view::Measure;

use sprig_flow::{
    AlignContentKeyword, AlignItemsKeyword, AvailableSpace, Baselines, BlockContext, Cache, CacheSpill, CacheTree,
    CollapsibleMarginSet, CompactLength, DetailedGridInfo, DetailedLayoutInfo, Layout, LayoutBlockContainer,
    LayoutContainingBlock, LayoutFlexboxContainer, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree,
    NodeId, Point, RunMode, Size, Style, TraversePartialTree, TraverseTree,
};

use sprig_style::values::{Calc, LengthCtx};

use crate::Kind;

/// A box's bookkeeping; its style (in [`Boxes::styles`], by [`Boxes::style_of`]) and layout are at its index in
/// [`Boxes::style_of`] and [`Boxes::layouts`], and its cache, if it has one, at [`Node::cache`] in
/// [`Boxes::caches`].
struct Node {
    kind: Kind,
    parent: Option<NodeId>,
    /// Its children: `len` of them from `at` in [`Boxes::kids`], with room for `room`.
    at: u32,
    len: u32,
    room: u32,
    /// The out-of-flow boxes it's the containing block of: its list in [`Boxes::hoists`], or [`NONE`]. Few boxes
    /// have any, and a list in each would take 24 bytes.
    hoisted: u32,
    detailed: DetailedLayoutInfo,
    /// Whether [`View::uniform_grid`] laid this grid out last, leaving `detailed` as it was.
    uniform: Uniform,
    /// What a leaf was asked since it was last marked dirty, and what it answered: everything laid out since
    /// was laid out from these answers. The first of its [`Asked`] records in [`Boxes::asked`] ([`NONE`] for
    /// none), `asked_len` of them; kept for up to [`ASKED`] different questions, past which `full` is set.
    asked: u32,
    asked_len: u8,
    full: bool,
    /// What new text in it may measure as and still give each of its records' answers as they hold (see
    /// [`Envelope`]); dropped with any record it's asked again.
    envelope: Option<Envelope>,
    /// The narrowest it may be given and lay out as it last did at the width it was given, but for the widths
    /// of the boxes that stretch across it (all of them, see [`Boxes::stretches_from`]), or infinity when that's
    /// not known; dropped with what it measured.
    stretch_from: f32,
    /// Its [`Elastic`] record in [`Boxes::elastics`], or [`NONE`]: a block it holds for.
    elastic: u32,
    /// Whether to keep its records: set on a leaf once its content changes, as content that changed once
    /// likely changes again. (Most never do, and needn't pay for them.)
    watched: bool,
    /// The [`Boxes::kept_answers_all`] call that last went up through it.
    kept: u32,
    /// The widths it was given since what it measured was last dropped.
    widths: Widths,
    /// What it was last laid out with, for laying a box of a fixed size out again on its own (see
    /// [`fixed_size`]): its place in [`Boxes::inputs`], or `NONE`. Only boxes of a fixed size keep one.
    input: u32,
    /// Its sprig-flow cache in [`Boxes::caches`], or [`NONE`]: taken the first time it keeps something there, which
    /// a leaf doesn't (see [`View::child_layout`]), so only the boxes holding others pay for one.
    cache: u32,
}

/// Whether a box is as big and where it is whatever it holds: an absolutely positioned box whose width and
/// height are each set, or fixed by both insets. The boxes holding it don't lay out what it holds, so a change
/// inside it lays out it alone (see [`Boxes::mark_dirty`]).
fn fixed_size(style: &Style) -> bool {
    let auto = sprig_flow::LengthPercentageAuto::auto();
    let set = |size: sprig_flow::Dimension, a, b| size != sprig_flow::Dimension::auto() || (a != auto && b != auto);
    style.position.is_out_of_flow()
        && style.display != sprig_flow::Display::None
        && set(style.size.width, style.inset.left, style.inset.right)
        && set(style.size.height, style.inset.top, style.inset.bottom)
}

/// How a grid was laid out last, when [`View::uniform_grid`] did it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Uniform {
    /// Not by it: by sprig-flow, or not as a grid.
    #[default]
    No,
    /// Its columns were fr shares this wide.
    Shares(f32),
    /// Its columns had a fixed width.
    Fixed,
}

/// The width of the columns of a grid [`View::uniform_grid`] can lay out: all `minmax(auto, Nfr)` with `N` at
/// least 1 (`1fr` and the like), or all one fixed width.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Columns {
    Fr(f32),
    Px(f32),
}

/// The most columns [`View::uniform_grid`] lays out.
const UNIFORM_COLUMNS: usize = 1000;

/// A grid's columns, and how many, when they're all the same and [`View::uniform_grid`] can lay them out.
fn uniform_columns(style: &Style) -> Option<(Columns, usize)> {
    let mut first = None;
    let mut same = |t: &sprig_flow::TrackSizingFunction| *first.get_or_insert(*t) == *t;
    let mut count = 0;
    for c in &style.grid_template_columns {
        match c {
            sprig_flow::GridTemplateComponent::Single(t) => {
                if !same(t) {
                    return None;
                }
                count += 1;
            }
            sprig_flow::GridTemplateComponent::Repeat(r) => {
                let sprig_flow::RepetitionCount::Count(n) = r.count else {
                    return None;
                };
                if !r.tracks.iter().all(&mut same) {
                    return None;
                }
                count += n as usize * r.tracks.len();
            }
        }
    }
    let t = first?;
    let (min, max) = (t.min.into_raw(), t.max.into_raw());
    let columns = if t.min.is_auto() && t.max.is_fr() && max.value() >= 1.0 {
        Columns::Fr(max.value())
    } else if min.tag() == CompactLength::LENGTH_TAG && max.tag() == CompactLength::LENGTH_TAG && min == max {
        Columns::Px(min.value())
    } else {
        return None;
    };
    (1..=UNIFORM_COLUMNS).contains(&count).then_some((columns, count))
}

/// Whether a length is plain pixels, and how many.
fn pixels(l: sprig_flow::LengthPercentage) -> Option<f32> {
    let raw = l.into_raw();
    (raw.tag() == CompactLength::LENGTH_TAG).then(|| raw.value())
}

/// Whether a grid's own style is one [`View::uniform_grid`] lays out (its columns aside): rows made as needed,
/// `auto` high, items placed row by row and stretched, the tracks from the start, no size limits and no
/// scrollbar room.
fn uniform_container(style: &Style) -> bool {
    let stretch =
        |a: sprig_flow::AlignItems| matches!(a.keyword, AlignItemsKeyword::Normal | AlignItemsKeyword::Stretch);
    let start = |a: sprig_flow::AlignContent| {
        use AlignContentKeyword::{FlexStart, Normal, Start, Stretch};
        matches!(a.keyword, Normal | Start | Stretch | FlexStart)
    };
    let auto = sprig_flow::LengthPercentageAuto::auto();
    style.grid_template_rows.is_empty()
        && style.grid_auto_rows.iter().all(|t| t.min.is_auto() && t.max.is_auto())
        && style.grid_template_areas.is_none()
        && style.grid_auto_flow == sprig_flow::GridAutoFlow::Row
        && style.direction == sprig_flow::Direction::Ltr
        && style.overflow.x != sprig_flow::Overflow::Scroll
        && style.overflow.y != sprig_flow::Overflow::Scroll
        && style.size.height.is_auto()
        && style.min_size.width == auto
        && style.min_size.height == auto
        && style.max_size.width == auto
        && style.max_size.height == auto
        && style.aspect_ratio.is_none()
        && stretch(style.align_items)
        && stretch(style.justify_items)
        && start(style.align_content)
        && start(style.justify_content)
        && pixels(style.gap.width).is_some()
        && pixels(style.gap.height).is_some()
}

/// Whether a grid item is one [`View::uniform_grid`] lays out: placed and sized by the grid alone, without
/// margins, and not a scroll container (whose least size is its own).
fn uniform_item(style: &Style) -> bool {
    let stretch = |a: Option<sprig_flow::AlignSelf>| {
        a.is_none_or(|a| matches!(a.keyword, AlignItemsKeyword::Normal | AlignItemsKeyword::Stretch))
    };
    let auto = sprig_flow::LengthPercentageAuto::auto();
    let zero = sprig_flow::LengthPercentageAuto::length(0.0);
    let placed = |p: &sprig_flow::Line<sprig_flow::GridPlacement<String>>| {
        matches!(
            (&p.start, &p.end),
            (sprig_flow::GridPlacement::Auto, sprig_flow::GridPlacement::Auto)
        )
    };
    let m = style.margin;
    let i = style.inset;
    style.display != sprig_flow::Display::None
        && !style.position.is_out_of_flow()
        && placed(&style.grid_row)
        && placed(&style.grid_column)
        && [m.left, m.right, m.top, m.bottom].iter().all(|&m| m == zero)
        && [i.left, i.right, i.top, i.bottom].iter().all(|&i| i == auto)
        && style.size.width.is_auto()
        && style.size.height.is_auto()
        && style.min_size.width == auto
        && style.min_size.height == auto
        && style.max_size.width == auto
        && style.max_size.height == auto
        && style.aspect_ratio.is_none()
        && stretch(style.align_self)
        && stretch(style.justify_self)
        && !style.item_is_replaced
        && !style.item_is_table
        && style.overflow.x == sprig_flow::Overflow::Visible
        && style.overflow.y == sprig_flow::Overflow::Visible
}

/// A grid item laid out at its column's width with its height left to its content, as the grid sized its row:
/// that height, its first baseline, and whether nothing in it is positioned by the grid.
#[derive(Clone, Copy, Debug)]
struct Once {
    height: f32,
    baseline: Option<f32>,
    in_flow: bool,
}

/// The widths a box was laid out at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Widths {
    #[default]
    None,
    /// Always this one.
    One(f32),
    /// Different ones, or one of its own choosing.
    Many,
}

impl Widths {
    fn see(&mut self, width: Option<f32>) {
        *self = match (*self, width) {
            (Widths::None, Some(w)) => Widths::One(w),
            (Widths::One(v), Some(w)) if v == w => Widths::One(v),
            _ => Widths::Many,
        };
    }
}

/// How many different questions a leaf's answers are kept for.
const ASKED: u8 = 8;

/// No record.
const NONE: u32 = u32::MAX;

/// What a grid [`View::uniform_grid`] laid out tells of its tracks: nothing.
static NO_DETAIL: DetailedLayoutInfo = DetailedLayoutInfo::None;

/// What a text leaf's records answer, as long as its text stays on one line: the line's height, at widths of
/// at least `width`, and widths within `column` where they're its column's (see [`crate::Built::neutral`]). Text
/// laid out unwrapped that fits it answers what's laid out from those records as they did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Envelope {
    pub height: f32,
    pub width: f32,
    pub column: Option<f32>,
}

/// How a block laid out at a width it was given ([`Node::stretch_from`] or wider) lays out at another, and the
/// width the boxes inside it are laid out at now.
struct Elastic {
    input: LayoutInput,
    output: LayoutOutput,
    width: f32,
}

/// Nearly the same, for widths worked out two ways.
pub(crate) const SAME: f32 = 1e-3;

/// One question a leaf was asked and its answer, and the next of the leaf's records (or of the free ones).
struct Asked {
    input: LayoutInput,
    output: Answer,
    next: u32,
}

/// A leaf's answer, as [`Asked`] keeps it: its size, baselines and whether margins collapse through it, without
/// the margins and out-of-flow boxes a leaf never has (under half the room a [`LayoutOutput`] takes, in a record
/// kept for each question every text that changes is asked).
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Answer {
    size: Size<f32>,
    baselines: Baselines,
    through: bool,
}

impl Answer {
    /// `output` as an answer, if it has nothing an answer leaves out.
    pub(crate) fn of(output: &LayoutOutput) -> Option<Self> {
        (output.top_margin == CollapsibleMarginSet::ZERO
            && output.bottom_margin == CollapsibleMarginSet::ZERO
            && output.oof_candidates.is_empty()
            && output.oof_positioning_area.is_none())
        .then_some(Self {
            size: output.size,
            baselines: output.baselines,
            through: output.margins_can_collapse_through,
        })
    }

    /// The layout output it was made from.
    pub(crate) fn output(self) -> LayoutOutput {
        LayoutOutput {
            size: self.size,
            baselines: self.baselines,
            margins_can_collapse_through: self.through,
            ..LayoutOutput::HIDDEN
        }
    }
}

/// The tree of boxes for sprig-flow, by index.
pub(crate) struct Boxes {
    nodes: Vec<Node>,
    /// Each style boxes have, once, with how many boxes have it; those no box has any more are in `free_styles`,
    /// to fill again.
    styles: Vec<Style>,
    style_refs: Vec<u32>,
    free_styles: Vec<u32>,
    /// The styles last given, most recent first ([`NONE`] for none): a new box's style is looked for among them.
    recent_styles: [u32; RECENT_STYLES],
    /// By box: its style in `styles`.
    style_of: Vec<u32>,
    /// How many boxes are floated or clear floats (see [`floats_matter`]). While any are, a block in another's
    /// formatting context is laid out afresh each time it's asked, and no block is laid out from its
    /// [`Elastic`] record.
    floaters: usize,
    /// Where floats narrow a leaf's lines, as it's laid out: grown into once and kept.
    pub(crate) bands: Vec<sprig_text::Band>,
    caches: Vec<Cache>,
    /// The measure entries past the few each cache holds, for all of them: grown into once and kept.
    spill: CacheSpill,
    layouts: Vec<Layout>,
    kids: Vec<NodeId>,
    /// Nodes cleared away whose grid details are kept to fill again.
    spare: Vec<Node>,
    /// The boxes' lists of the out-of-flow boxes they're the containing block of, `hoists_used` of them taken
    /// (see [`Node::hoisted`]); the rest are kept to fill again.
    hoists: Vec<Vec<NodeId>>,
    hoists_used: u32,
    /// Every leaf's [`Asked`] records, in one list so that recording them doesn't allocate once it has grown;
    /// those a leaf let go of are linked from `free`.
    asked: Vec<Asked>,
    free: u32,
    /// Every block's [`Elastic`] record, those let go of listed in `free_elastics`.
    elastics: Vec<Elastic>,
    free_elastics: Vec<u32>,
    /// What each box of a fixed size was last laid out with (see [`Node::input`]), those let go of listed in
    /// `free_inputs`.
    inputs: Vec<LayoutInput>,
    free_inputs: Vec<u32>,
    /// Boxes still to go through, for [`Boxes::shift_widths`].
    walk: Vec<NodeId>,
    /// Inline boxes as [`View::inline_layout`] sizes them, kept to size the next leaf's.
    objects: Objects,
    /// Counts [`Boxes::kept_answers_all`] calls, to mark the boxes each goes up through.
    kept_call: u32,
    /// By DOM node index: the math functions in the element's style that sprig-flow resolves through
    /// [`Boxes::resolve_calc`] by handle (see [`kept`]), and what their relative units are of.
    calcs: Vec<Calcs>,
    /// Boxes of a fixed size that something inside changed in, to lay out again on their own.
    relayout: Vec<NodeId>,
    /// While `track` is set, the boxes [`Boxes::compute`] laid out somewhere else or at another size.
    track: bool,
    changed: Vec<NodeId>,
    /// Whether one of those has another bottom margin.
    margin_moved: bool,
    /// How many of those were laid out on their own, and kept their size.
    #[cfg(test)]
    pub(crate) alone: usize,
    /// How many blocks were laid out at another width from their [`Elastic`] records.
    #[cfg(test)]
    pub(crate) stretched: usize,
    /// Lays every grid out with sprig-flow, as a reference for the tests.
    pub(crate) plain_grid: bool,
    /// Track sizes and column edges, for [`View::uniform_grid`].
    tracks: Vec<f32>,
    edges: Vec<[f32; 2]>,
    /// What [`View::uniform_grid`] laid out of each item as it sized the rows, by item (see [`Once`]).
    once: Vec<Option<Once>>,
    /// How many grids [`View::uniform_grid`] laid out.
    #[cfg(test)]
    pub(crate) uniform_grids: usize,
}

/// An element's math functions, as [`Boxes::set_calcs`] takes them.
struct Calcs {
    ctx: LengthCtx,
    list: Vec<Calc>,
}

impl Default for Boxes {
    fn default() -> Boxes {
        Boxes {
            nodes: Vec::new(),
            styles: Vec::new(),
            style_refs: Vec::new(),
            free_styles: Vec::new(),
            recent_styles: [NONE; RECENT_STYLES],
            style_of: Vec::new(),
            floaters: 0,
            bands: Vec::new(),
            caches: Vec::new(),
            spill: CacheSpill::new(),
            layouts: Vec::new(),
            kids: Vec::new(),
            spare: Vec::new(),
            hoists: Vec::new(),
            hoists_used: 0,
            asked: Vec::new(),
            free: NONE,
            elastics: Vec::new(),
            free_elastics: Vec::new(),
            inputs: Vec::new(),
            free_inputs: Vec::new(),
            walk: Vec::new(),
            objects: Objects::default(),
            kept_call: 0,
            calcs: Vec::new(),
            relayout: Vec::new(),
            track: false,
            changed: Vec::new(),
            margin_moved: false,
            #[cfg(test)]
            alone: 0,
            #[cfg(test)]
            stretched: 0,
            plain_grid: false,
            tracks: Vec::new(),
            edges: Vec::new(),
            once: Vec::new(),
            #[cfg(test)]
            uniform_grids: 0,
        }
    }
}

/// Marks a [`kept`] handle; a [`linear`] one has the bit clear.
const KEPT: u64 = 0b1000;

/// The handle of a linear math function: `px` plus `fraction` of the basis, both in the handle (the fraction's
/// lowest four bits dropped, for sprig-flow's tag and [`KEPT`]). `None` if the fraction is too small to keep.
pub(crate) fn linear(px: f32, fraction: f32) -> Option<sprig_flow::CalcHandle> {
    let low = fraction.to_bits() & !0xF;
    (low != 0).then(|| sprig_flow::CalcHandle::from_bits((u64::from(px.to_bits()) << 32) | u64::from(low)))
}

/// The handle of the `slot`th math function in the list [`Boxes::set_calcs`] keeps for the element at DOM index
/// `owner`.
pub(crate) fn kept(owner: usize, slot: usize) -> sprig_flow::CalcHandle {
    sprig_flow::CalcHandle::from_bits(((owner as u64 + 1) << 32) | ((slot as u64 & 0x0FFF_FFFF) << 4) | KEPT)
}

fn index(n: NodeId) -> usize {
    usize::from(n)
}

const LENGTH: usize = CompactLength::LENGTH_TAG;
const AUTO: usize = CompactLength::AUTO_TAG;

fn tag(l: CompactLength) -> usize {
    l.tag()
}

/// A box's padding and border on its left and across, when it has no percentages there or anywhere else in
/// them (vertical ones are of its width too), and nothing else of its own that lays it out by its width: an
/// aspect ratio, or overflow that scrolls.
pub(crate) fn fixed_edges(style: &Style) -> Option<(f32, f32)> {
    let (p, b) = (&style.padding, &style.border);
    let sides = [p.left, p.right, p.top, p.bottom, b.left, b.right, b.top, b.bottom];
    let fixed = sides.iter().all(|s| tag(s.into_raw()) == LENGTH)
        && style.aspect_ratio.is_none()
        && style.overflow.x == sprig_flow::Overflow::Visible
        && style.overflow.y == sprig_flow::Overflow::Visible;
    let value = |s: sprig_flow::LengthPercentage| s.into_raw().value();
    fixed.then(|| {
        (
            value(p.left) + value(b.left),
            value(p.left) + value(p.right) + value(b.left) + value(b.right),
        )
    })
}

/// Whether a box is a leaf as wide as its content however wide the box holding it is, while that has room
/// (`fit-content`, as buttons are) or regardless (`max-content`): so it neither stretches nor moves with it.
fn holds_width(style: &Style, leaf: bool) -> bool {
    leaf && (style.size.width == sprig_flow::Dimension::fit_content()
        || style.size.width == sprig_flow::Dimension::max_content())
}

impl Boxes {
    /// Whether any box is floated or clears floats.
    pub(crate) fn has_floats(&self) -> bool {
        self.floaters > 0
    }
}

/// Whether a box takes part in float layout: floated, or clearing floats. A block's layout in a formatting context
/// with floats depends on the floats placed before it, which its cached answers don't know.
fn floats_matter(style: &Style) -> bool {
    style.float != sprig_flow::Float::None || style.clear != sprig_flow::Clear::None
}

/// How many styles a new box's is compared with before it's kept as another: a page's boxes mostly repeat a
/// few in turn (a card, its label, its value, its button).
const RECENT_STYLES: usize = 8;

impl Boxes {
    /// Forgets every node, keeping the memory.
    pub(crate) fn clear(&mut self) {
        // Keep the nodes whose grid details have memory.
        self.spare.extend(
            self.nodes
                .drain(..)
                .filter(|n| matches!(n.detailed, DetailedLayoutInfo::Grid(_))),
        );
        self.hoists_used = 0;
        self.styles.clear();
        self.style_refs.clear();
        self.free_styles.clear();
        self.recent_styles = [NONE; RECENT_STYLES];
        self.style_of.clear();
        self.floaters = 0;
        self.caches.clear();
        self.spill.clear();
        self.layouts.clear();
        self.kids.clear();
        self.asked.clear();
        self.elastics.clear();
        self.free_elastics.clear();
        self.inputs.clear();
        self.free_inputs.clear();
        self.relayout.clear();
        self.changed.clear();
        self.free = NONE;
        for c in &mut self.calcs {
            c.list.clear();
        }
    }

    /// How many boxes there are, the document's included.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Makes room for `n` boxes, `holders` of them holding others (and so taking a cache, see [`Node::cache`]), so
    /// a first build fills its arrays without growing them over and over.
    pub(crate) fn reserve(&mut self, n: usize, holders: usize) {
        let more = n.saturating_sub(self.nodes.len());
        self.nodes.reserve(more);
        self.style_of.reserve(more);
        self.caches.reserve(holders.saturating_sub(self.caches.len()));
        self.layouts.reserve(more);
        self.kids.reserve(n.saturating_sub(self.kids.len()));
        // Not the elastic records: how many blocks keep one varies too much with the page (a long list of rows
        // keeps none), so they're grown into, once, and kept with the rest.
    }

    /// Keeps the math functions of the element at DOM index `owner` that its sprig-flow style refers to by [`kept`]
    /// handles, with the context their relative units resolve in, in place of any it had.
    pub(crate) fn set_calcs(&mut self, owner: usize, ctx: &LengthCtx, calcs: &[Calc]) {
        if calcs.is_empty() {
            if let Some(c) = self.calcs.get_mut(owner) {
                c.list.clear();
            }
            return;
        }
        if self.calcs.len() <= owner {
            self.calcs.resize_with(owner + 1, || Calcs {
                ctx: *ctx,
                list: Vec::new(),
            });
        }
        let c = &mut self.calcs[owner];
        c.ctx = *ctx;
        c.list.clear();
        c.list.extend_from_slice(calcs);
    }

    /// The pixels the math function behind `handle` comes to, with percentages of `basis`.
    pub(crate) fn resolve_calc(&self, handle: sprig_flow::CalcHandle, basis: f32) -> f32 {
        let bits = handle.to_bits();
        if bits & KEPT == 0 {
            return f32::from_bits((bits >> 32) as u32) + f32::from_bits(bits as u32) * basis;
        }
        let owner = ((bits >> 32) - 1) as usize;
        let slot = ((bits as u32) >> 4) as usize;
        self.calcs
            .get(owner)
            .and_then(|c| Some(c.list.get(slot)?.resolve(basis, &c.ctx)))
            .unwrap_or(0.0)
    }

    /// A new node without children.
    pub(crate) fn leaf(&mut self, style: Style, kind: Kind) -> NodeId {
        self.floaters += usize::from(floats_matter(&style));
        let s = self.intern(style);
        self.push_node(kind, s)
    }

    /// A new node with no children, styled as `like` is: no style is made or compared.
    pub(crate) fn leaf_like(&mut self, like: NodeId, kind: Kind) -> NodeId {
        let s = self.style_of[index(like)];
        self.floaters += usize::from(floats_matter(&self.styles[s as usize]));
        self.style_refs[s as usize] += 1;
        self.push_node(kind, s)
    }

    /// A new node with `children`, styled as `like` is.
    pub(crate) fn node_like(&mut self, like: NodeId, kind: Kind, children: &[NodeId]) -> NodeId {
        let id = self.leaf_like(like, kind);
        self.set_children(id, children);
        id
    }

    /// A new node of style `s`, which it already holds.
    fn push_node(&mut self, kind: Kind, s: u32) -> NodeId {
        let id = NodeId::from(self.nodes.len());
        let node = match self.spare.pop() {
            Some(mut n) => {
                n.kind = kind;
                n.parent = None;
                (n.at, n.len, n.room) = (0, 0, 0);
                n.hoisted = NONE;
                (n.asked, n.asked_len) = (NONE, 0);
                n.full = false;
                n.envelope = None;
                n.stretch_from = f32::INFINITY;
                n.elastic = NONE;
                n.watched = false;
                n.kept = 0;
                n.widths = Widths::None;
                n.input = NONE;
                n.uniform = Uniform::No;
                n.cache = NONE;
                n
            }
            None => Node {
                kind,
                parent: None,
                at: 0,
                len: 0,
                room: 0,
                hoisted: NONE,
                detailed: DetailedLayoutInfo::None,
                uniform: Uniform::No,
                asked: NONE,
                asked_len: 0,
                full: false,
                envelope: None,
                stretch_from: f32::INFINITY,
                elastic: NONE,
                watched: false,
                kept: 0,
                widths: Widths::None,
                input: NONE,
                cache: NONE,
            },
        };
        self.nodes.push(node);
        self.style_of.push(s);
        self.layouts.push(Layout::new());
        id
    }

    /// A new node with `children`.
    pub(crate) fn node(&mut self, style: Style, kind: Kind, children: &[NodeId]) -> NodeId {
        let id = self.leaf(style, kind);
        self.set_children(id, children);
        id
    }

    /// Sets `parent`'s children, in place when they fit where its old ones were.
    pub(crate) fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
        let node = &self.nodes[index(parent)];
        // Not a child set under another parent since (one moved there by a splice).
        for i in node.at..node.at + node.len {
            let c = self.kids[i as usize];
            let child = &mut self.nodes[index(c)];
            if child.parent == Some(parent) {
                child.parent = None;
            }
        }
        let len = children.len() as u32;
        let node = &self.nodes[index(parent)];
        let at = if len <= node.room {
            node.at
        } else {
            let at = self.kids.len() as u32;
            self.kids.resize(self.kids.len() + children.len(), NodeId::from(0usize));
            self.nodes[index(parent)].room = len;
            at
        };
        self.kids[at as usize..(at + len) as usize].copy_from_slice(children);
        let node = &mut self.nodes[index(parent)];
        (node.at, node.len) = (at, len);
        for &c in children {
            self.nodes[index(c)].parent = Some(parent);
        }
        self.mark_dirty(parent);
    }

    pub(crate) fn kids_of(&self, n: NodeId) -> &[NodeId] {
        let node = &self.nodes[index(n)];
        &self.kids[node.at as usize..(node.at + node.len) as usize]
    }

    pub(crate) fn set_style(&mut self, n: NodeId, style: Style) {
        self.floaters -= usize::from(floats_matter(self.style_at(n)));
        self.floaters += usize::from(floats_matter(&style));
        // Kept before the old is let go of, so that the same style stays where it is.
        let s = self.intern(style);
        let old = std::mem::replace(&mut self.style_of[index(n)], s);
        self.release(old);
        self.mark_dirty(n);
    }

    /// Where `style` is kept, for one more box: where it already is if it's among the recent styles, or in a
    /// new place.
    fn intern(&mut self, style: Style) -> u32 {
        for k in 0..RECENT_STYLES {
            let s = self.recent_styles[k];
            if s != NONE && self.style_refs[s as usize] > 0 && self.styles[s as usize] == style {
                self.recent_styles[..=k].rotate_right(1);
                self.style_refs[s as usize] += 1;
                return s;
            }
        }
        let s = match self.free_styles.pop() {
            Some(s) => {
                self.styles[s as usize] = style;
                s
            }
            None => {
                self.styles.push(style);
                self.style_refs.push(0);
                (self.styles.len() - 1) as u32
            }
        };
        self.style_refs[s as usize] = 1;
        self.recent_styles.rotate_right(1);
        self.recent_styles[0] = s;
        s
    }

    /// Lets go of one box's hold on style `s`.
    fn release(&mut self, s: u32) {
        let refs = &mut self.style_refs[s as usize];
        *refs -= 1;
        if *refs == 0 {
            self.free_styles.push(s);
        }
    }

    /// Box `n`'s style.
    fn style_at(&self, n: NodeId) -> &Style {
        &self.styles[self.style_of[index(n)] as usize]
    }

    /// How many sprig-flow caches the boxes took, and how many boxes hold others.
    #[cfg(test)]
    pub(crate) fn caches_taken(&self) -> (usize, usize) {
        (self.caches.len(), self.nodes.iter().filter(|n| n.len > 0).count())
    }

    /// How many different styles the boxes have between them.
    #[cfg(test)]
    pub(crate) fn distinct_styles(&self) -> usize {
        self.styles.len() - self.free_styles.len()
    }

    pub(crate) fn kind(&self, n: NodeId) -> Kind {
        self.nodes[index(n)].kind
    }

    pub(crate) fn style(&self, n: NodeId) -> &Style {
        self.style_at(n)
    }

    pub(crate) fn parent(&self, n: NodeId) -> Option<NodeId> {
        self.nodes[index(n)].parent
    }

    /// The out-of-flow boxes `n` is the containing block of, in document order, as its last layout found them.
    pub(crate) fn hoisted_of(&self, n: NodeId) -> &[NodeId] {
        match self.nodes[index(n)].hoisted {
            NONE => &[],
            h => &self.hoists[h as usize],
        }
    }

    /// Forgets the out-of-flow boxes `n` is the containing block of.
    pub(crate) fn clear_hoisted(&mut self, n: NodeId) {
        let h = self.nodes[index(n)].hoisted;
        if h != NONE {
            self.hoists[h as usize].clear();
        }
    }

    /// Notes `hoisted` as more out-of-flow boxes `n` is the containing block of, giving it a list if it has none.
    pub(crate) fn add_hoisted(&mut self, n: NodeId, hoisted: &[NodeId]) {
        if hoisted.is_empty() {
            return;
        }
        let node = &mut self.nodes[index(n)];
        if node.hoisted == NONE {
            node.hoisted = self.hoists_used;
            self.hoists_used += 1;
            match self.hoists.get_mut(node.hoisted as usize) {
                Some(list) => list.clear(),
                None => self.hoists.push(Vec::new()),
            }
        }
        self.hoists[node.hoisted as usize].extend_from_slice(hoisted);
    }

    /// Whether `n` is out of flow: `position: absolute` or `fixed`.
    pub(crate) fn out_of_flow(&self, n: NodeId) -> bool {
        self.style_at(n).position.is_out_of_flow()
    }

    /// The box `n` is read out under: its containing block if it's out of flow, its parent otherwise.
    pub(crate) fn holder(&self, n: NodeId) -> Option<NodeId> {
        let parent = self.parent(n)?;
        if !self.out_of_flow(n) {
            return Some(parent);
        }
        let mut up = Some(parent);
        while let Some(p) = up {
            if self.hoisted_of(p).contains(&n) {
                return Some(p);
            }
            up = self.parent(p);
        }
        None
    }

    pub(crate) fn detailed(&self, n: NodeId) -> &DetailedLayoutInfo {
        let node = &self.nodes[index(n)];
        match node.uniform {
            Uniform::No => &node.detailed,
            _ => &NO_DETAIL,
        }
    }

    /// The width of grid `n`'s columns, when [`View::uniform_grid`] laid it out last and they're fr shares.
    pub(crate) fn uniform_column(&self, n: NodeId) -> Option<f32> {
        match self.nodes[index(n)].uniform {
            Uniform::Shares(w) => Some(w),
            _ => None,
        }
    }

    /// The width `n` was always given since what it measured was last dropped, if it was given one width and
    /// never left to choose its own.
    pub(crate) fn given_width(&self, n: NodeId) -> Option<f32> {
        match self.nodes[index(n)].widths {
            Widths::One(w) => Some(w),
            _ => None,
        }
    }

    /// What leaf `n` was asked since it was last marked dirty, with its answers; `None` when it was asked
    /// nothing, or more than it keeps.
    pub(crate) fn asked(&self, n: NodeId) -> Option<impl Iterator<Item = (&LayoutInput, LayoutOutput)>> {
        let node = &self.nodes[index(n)];
        (!node.full && node.asked != NONE).then(|| self.records(node.asked).map(|r| (&r.input, r.output.output())))
    }

    /// The records from `first` on.
    fn records(&self, first: u32) -> impl Iterator<Item = &Asked> {
        std::iter::successors((first != NONE).then(|| &self.asked[first as usize]), |r| {
            (r.next != NONE).then(|| &self.asked[r.next as usize])
        })
    }

    /// Box `i`'s sprig-flow cache, if it has one.
    #[inline]
    fn cache(&self, i: usize) -> Option<&Cache> {
        match self.nodes[i].cache {
            NONE => None,
            c => Some(&self.caches[c as usize]),
        }
    }

    /// What box `i`'s sprig-flow cache has for `input`.
    #[inline]
    pub(crate) fn cached(&self, i: usize, input: &LayoutInput) -> Option<LayoutOutput> {
        self.cache(i).and_then(|c| c.get(&self.spill, input))
    }

    /// Keeps `output` for `input` in box `i`'s sprig-flow cache, which it takes now if it has none.
    #[inline]
    pub(crate) fn store_cache(&mut self, i: usize, input: &LayoutInput, output: LayoutOutput) {
        let mut c = self.nodes[i].cache;
        if c == NONE {
            c = self.caches.len() as u32;
            self.caches.push(Cache::new());
            self.nodes[i].cache = c;
        }
        self.caches[c as usize].store(&mut self.spill, input, output);
    }

    /// Empties box `i`'s sprig-flow cache: one it hasn't taken is empty already.
    #[inline]
    pub(crate) fn clear_cache(&mut self, i: usize) -> sprig_flow::ClearState {
        match self.nodes[i].cache {
            NONE => sprig_flow::ClearState::AlreadyEmpty,
            c => self.caches[c as usize].clear(&mut self.spill),
        }
    }

    /// Takes leaf `n`'s new answers to what it was asked, in the order [`Boxes::asked`] gave, where they leave
    /// every box laid out from the old ones as it is: the boxes holding it keep what they measured, and it
    /// measures afresh when next asked.
    pub(crate) fn answered(&mut self, n: NodeId, answers: &mut Vec<LayoutOutput>) {
        let mut at = self.nodes[index(n)].asked;
        let mut kept = true;
        for answer in answers.drain(..) {
            let r = &mut self.asked[at as usize];
            match Answer::of(&answer) {
                Some(a) => r.output = a,
                None => kept = false,
            }
            at = r.next;
        }
        // An answer a record can't keep (which a leaf's layout doesn't give) leaves it nothing to answer from.
        if !kept {
            self.forget_asked(index(n));
            self.nodes[index(n)].full = true;
        }
        self.clear_cache(index(n));
        self.unstretch_up(n);
    }

    /// What new text in leaf `n` may measure as and leave its records' answers as they are.
    pub(crate) fn envelope(&self, n: NodeId) -> Option<Envelope> {
        self.nodes[index(n)].envelope
    }

    /// Keeps `envelope` for leaf `n`, worked out from the answers it has just taken (see [`Boxes::answered`]).
    pub(crate) fn set_envelope(&mut self, n: NodeId, envelope: Option<Envelope>) {
        self.nodes[index(n)].envelope = envelope;
    }

    /// Lets leaf `n` keep its records' answers as they are, for new text within its [`Envelope`]: it measures
    /// afresh when next asked.
    pub(crate) fn kept_answers(&mut self, n: NodeId) {
        self.clear_cache(index(n));
        self.unstretch_up(n);
    }

    /// [`Boxes::kept_answers`] for each of `leaves`, going up from each only as far as a box a leaf before it went
    /// through: the boxes above it were gone through then. (Siblings, such as the cells of a table, share all
    /// but their first few.)
    pub(crate) fn kept_answers_all(&mut self, leaves: impl IntoIterator<Item = NodeId>) {
        // Each box gone through is marked with the call; a count that comes round again starts the marks over.
        self.kept_call = self.kept_call.wrapping_add(1);
        if self.kept_call == 0 {
            for node in &mut self.nodes {
                node.kept = 0;
            }
            self.kept_call = 1;
        }
        let call = self.kept_call;
        for n in leaves {
            self.clear_cache(index(n));
            let mut next = Some(n);
            while let Some(m) = next {
                let node = &mut self.nodes[index(m)];
                if node.kept == call {
                    break;
                }
                node.kept = call;
                next = node.parent;
                self.unstretch(index(m));
            }
        }
    }
}

#[cfg(test)]
mod tests;
