//! The box tree sprig-flow lays out: flat arrays that a rebuild clears and fills again, with every node's children in
//! one shared list, so building and laying out allocate only while the arrays grow. What sprig-flow reads most, styles,
//! caches and layouts, each have an array of their own, so going through a box's children reads them close
//! together rather than a whole node apart. Styles are kept once each however many boxes have them (a page of
//! cards has a few, not one per box), so the ones sprig-flow reads stay in cache.

use sprig_flow::{
    AlignContentKeyword, AlignItemsKeyword, AvailableSpace, BlockContext, Cache, CacheSpill, CacheTree, CompactLength,
    DetailedGridInfo, DetailedLayoutInfo, Layout, LayoutBlockContainer, LayoutContainingBlock, LayoutFlexboxContainer,
    LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId, RunMode, Size, Style,
    TraversePartialTree, TraverseTree,
};

use sprig_style::values::{Calc, LengthCtx};

use crate::Kind;

/// A box's bookkeeping; its style (in [`Boxes::styles`], by [`Boxes::style_of`]), cache and layout are at its
/// index in [`Boxes::style_of`], [`Boxes::caches`] and [`Boxes::layouts`].
struct Node {
    kind: Kind,
    parent: Option<NodeId>,
    /// Its children: `len` of them from `at` in [`Boxes::kids`], with room for `room`.
    at: u32,
    len: u32,
    room: u32,
    /// Out-of-flow boxes it's the containing block of.
    hoisted: Vec<NodeId>,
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
    output: LayoutOutput,
    next: u32,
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
    caches: Vec<Cache>,
    /// The measure entries past the few each cache holds, for all of them: grown into once and kept.
    spill: CacheSpill,
    layouts: Vec<Layout>,
    kids: Vec<NodeId>,
    /// Nodes cleared away whose hoisted lists are kept to fill again.
    spare: Vec<Node>,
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
            caches: Vec::new(),
            spill: CacheSpill::new(),
            layouts: Vec::new(),
            kids: Vec::new(),
            spare: Vec::new(),
            asked: Vec::new(),
            free: NONE,
            elastics: Vec::new(),
            free_elastics: Vec::new(),
            inputs: Vec::new(),
            free_inputs: Vec::new(),
            walk: Vec::new(),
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
        // Keep the nodes whose lists have memory.
        self.spare.extend(
            self.nodes
                .drain(..)
                .filter(|n| n.hoisted.capacity() > 0 || matches!(n.detailed, DetailedLayoutInfo::Grid(_))),
        );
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

    /// Makes room for `n` boxes, so a first build fills its arrays without growing them over and over.
    pub(crate) fn reserve(&mut self, n: usize) {
        let more = n.saturating_sub(self.nodes.len());
        self.nodes.reserve(more);
        self.style_of.reserve(more);
        self.caches.reserve(more);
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
                n.hoisted.clear();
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
                n
            }
            None => Node {
                kind,
                parent: None,
                at: 0,
                len: 0,
                room: 0,
                hoisted: Vec::new(),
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
            },
        };
        self.nodes.push(node);
        self.style_of.push(s);
        self.caches.push(Cache::new());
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
        &self.nodes[index(n)].hoisted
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
    pub(crate) fn asked(&self, n: NodeId) -> Option<impl Iterator<Item = (&LayoutInput, &LayoutOutput)>> {
        let node = &self.nodes[index(n)];
        (!node.full && node.asked != NONE).then(|| self.records(node.asked).map(|r| (&r.input, &r.output)))
    }

    /// The records from `first` on.
    fn records(&self, first: u32) -> impl Iterator<Item = &Asked> {
        std::iter::successors((first != NONE).then(|| &self.asked[first as usize]), |r| {
            (r.next != NONE).then(|| &self.asked[r.next as usize])
        })
    }

    /// Takes leaf `n`'s new answers to what it was asked, in the order [`Boxes::asked`] gave, where they leave
    /// every box laid out from the old ones as it is: the boxes holding it keep what they measured, and it
    /// measures afresh when next asked.
    pub(crate) fn answered(&mut self, n: NodeId, answers: &mut Vec<LayoutOutput>) {
        let mut at = self.nodes[index(n)].asked;
        for answer in answers.drain(..) {
            let r = &mut self.asked[at as usize];
            r.output = answer;
            at = r.next;
        }
        self.caches[index(n)].clear(&mut self.spill);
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
        self.caches[index(n)].clear(&mut self.spill);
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
            self.caches[index(n)].clear(&mut self.spill);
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

    /// Forgets how leaf `n` and the boxes holding it stretch: its text changed, and they kept what they
    /// measured.
    fn unstretch_up(&mut self, n: NodeId) {
        let mut next = Some(n);
        while let Some(m) = next {
            self.unstretch(index(m));
            next = self.nodes[index(m)].parent;
        }
    }

    /// Keeps what box `n` was just laid out with if it's of a fixed size, to lay it out again on its own; lets
    /// go of what it kept if not.
    fn keep_input(&mut self, n: NodeId, input: LayoutInput) {
        let i = index(n);
        let kept = self.nodes[i].input;
        if fixed_size(&self.styles[self.style_of[i] as usize]) {
            if kept != NONE {
                self.inputs[kept as usize] = input;
            } else if let Some(k) = self.free_inputs.pop() {
                self.inputs[k as usize] = input;
                self.nodes[i].input = k;
            } else {
                self.nodes[i].input = self.inputs.len() as u32;
                self.inputs.push(input);
            }
        } else if kept != NONE {
            self.free_inputs.push(kept);
            self.nodes[i].input = NONE;
        }
    }

    /// Forgets how box `i` stretches.
    fn unstretch(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        node.stretch_from = f32::INFINITY;
        let e = std::mem::replace(&mut node.elastic, NONE);
        if e != NONE {
            self.free_elastics.push(e);
        }
    }

    /// Notes how block `n`, just laid out from `input` as `output`, lays out at other widths it may be given.
    fn elastic(&mut self, n: NodeId, input: &LayoutInput, output: &LayoutOutput) {
        let i = index(n);
        let Some(width) = input.known_dimensions.width else {
            self.unstretch(i);
            return;
        };
        let from = self.stretches_from(n, width);
        if from == f32::INFINITY {
            self.unstretch(i);
            return;
        }
        let record = Elastic {
            input: *input,
            output: output.clone(),
            width,
        };
        let e = match self.nodes[i].elastic {
            NONE => match self.free_elastics.pop() {
                Some(e) => {
                    self.elastics[e as usize] = record;
                    e
                }
                None => {
                    self.elastics.push(record);
                    (self.elastics.len() - 1) as u32
                }
            },
            e => {
                self.elastics[e as usize] = record;
                e
            }
        };
        let node = &mut self.nodes[i];
        (node.stretch_from, node.elastic) = (from, e);
    }

    /// The narrowest block `n`, just laid out `width` wide, may be given and lay out alike: with the boxes in it
    /// where they are, as tall, and as much narrower or wider as it is. That's so when each box in it in flow
    /// either stretches across it from its content edge and lays out alike itself from some width on (see
    /// [`Node::stretch_from`]), or is a leaf as wide as its content (see [`holds_width`]) with room to spare,
    /// and nothing depends on its width otherwise: percentages, auto margins across, boxes out of flow, or
    /// layout of another kind. Infinity when it isn't.
    fn stretches_from(&self, n: NodeId, width: f32) -> f32 {
        // Floats are placed by the width there is, and push what follows them about. Right to left, boxes are
        // placed from the right edge, which moves with the width.
        if self.floaters > 0 || self.style_at(n).direction == sprig_flow::Direction::Rtl {
            return f32::INFINITY;
        }
        let Some((left, across)) = fixed_edges(self.style_at(n)) else {
            return f32::INFINITY;
        };
        let inner = width - across;
        let mut from = 0.0f32;
        let mut any = false;
        for &k in self.kids_of(n) {
            let ks = self.style_at(k);
            if ks.display == sprig_flow::Display::None {
                continue;
            }
            let leaf = self.nodes[index(k)].len == 0;
            let unlimited = sprig_flow::LengthPercentageAuto::auto();
            let placed = !ks.position.is_out_of_flow()
                && ks.min_size.width == unlimited
                && ks.max_size.width == unlimited
                && [ks.inset.left, ks.inset.right, ks.inset.top, ks.inset.bottom] == [unlimited; 4]
                && [ks.margin.left, ks.margin.right]
                    .iter()
                    .all(|m| tag(m.into_raw()) == LENGTH)
                && [ks.margin.top, ks.margin.bottom]
                    .iter()
                    .all(|m| matches!(tag(m.into_raw()), LENGTH | AUTO));
            let l = &self.layouts[index(k)];
            let margins = l.margin.left + l.margin.right;
            if !placed || (l.location.x - l.margin.left - left).abs() > SAME {
                return f32::INFINITY;
            }
            if holds_width(ks, leaf) {
                // As wide as its content while that fits: so it stays from there on, and is narrowed with less
                // room. A box given all the room there was may be narrowed already.
                if l.size.width + margins > inner - SAME {
                    return f32::INFINITY;
                }
                from = from.max(l.size.width + margins + SAME);
            } else {
                let k_from = self.nodes[index(k)].stretch_from;
                let stretches = (leaf || ks.display == sprig_flow::Display::Block)
                    && ks.size.width == sprig_flow::Dimension::auto();
                if !stretches || k_from == f32::INFINITY || (l.size.width + margins - inner).abs() > SAME {
                    return f32::INFINITY;
                }
                from = from.max(k_from + margins);
            }
            any = true;
        }
        if any { from + across } else { f32::INFINITY }
    }

    /// Block `n` laid out from `input` as it last was from its [`Elastic`] record, at another width it holds
    /// for; `None` when it doesn't hold. Laying it out (rather than measuring it) widens or narrows the boxes
    /// inside it to match.
    fn stretched(&mut self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        let i = index(n);
        let e = self.nodes[i].elastic;
        let width = input.known_dimensions.width?;
        if e == NONE || width < self.nodes[i].stretch_from {
            return None;
        }
        let record = &self.elastics[e as usize];
        let old = &record.input;
        let alike = matches!(input.run_mode, RunMode::PerformLayout | RunMode::ComputeSize)
            && input.sizing_mode == old.sizing_mode
            && input.known_dimensions.height == old.known_dimensions.height
            && input.known_dimensions_are_definite == old.known_dimensions_are_definite
            && input.parent_size.height == old.parent_size.height
            && input.available_space.height == old.available_space.height
            && input.vertical_margins_are_collapsible == old.vertical_margins_are_collapsible;
        if !alike {
            return None;
        }
        let mut output = record.output.clone();
        output.size.width = width;
        if input.run_mode == RunMode::PerformLayout {
            let shift = width - record.width;
            self.elastics[e as usize].width = width;
            self.shift_widths(n, shift);
        }
        #[cfg(test)]
        {
            self.stretched += 1;
        }
        Some(output)
    }

    /// Widens every box inside `n` by `shift`, as each stretches across the box holding it (bar those as wide as
    /// their content, which stay as they are), and has them measure afresh when next asked anything else.
    fn shift_widths(&mut self, n: NodeId, shift: f32) {
        let mut walk = std::mem::take(&mut self.walk);
        walk.clear();
        walk.extend_from_slice(self.kids_of(n));
        while let Some(d) = walk.pop() {
            let i = index(d);
            let style = self.style_at(d);
            if style.display == sprig_flow::Display::None || holds_width(style, self.nodes[i].len == 0) {
                continue;
            }
            let l = &mut self.layouts[i];
            l.size.width += shift;
            if self.track {
                self.changed.push(d);
            }
            self.caches[i].clear(&mut self.spill);
            self.forget_asked(i);
            let e = std::mem::replace(&mut self.nodes[i].elastic, NONE);
            if e != NONE {
                self.free_elastics.push(e);
            }
            let node = &mut self.nodes[i];
            node.widths = Widths::None;
            let input = std::mem::replace(&mut node.input, NONE);
            if input != NONE {
                self.free_inputs.push(input);
            }
            let (at, len) = (node.at as usize, node.len as usize);
            walk.extend_from_slice(&self.kids[at..at + len]);
        }
        self.walk = walk;
    }

    /// Lets go of leaf node `i`'s records.
    fn forget_asked(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        let (first, mut last) = (node.asked, node.asked);
        (node.asked, node.asked_len, node.full) = (NONE, 0, false);
        node.envelope = None;
        if first == NONE {
            return;
        }
        while self.asked[last as usize].next != NONE {
            last = self.asked[last as usize].next;
        }
        self.asked[last as usize].next = self.free;
        self.free = first;
    }

    /// Keeps what leaf `n` is asked from now on, for [`Boxes::asked`].
    pub(crate) fn watch(&mut self, n: NodeId) {
        self.nodes[index(n)].watched = true;
    }

    /// Records that leaf node `i` answered `input` with `output`, if it's watched.
    fn record(&mut self, i: usize, input: LayoutInput, output: &LayoutOutput) {
        let node = &mut self.nodes[i];
        // Its records may answer otherwise from now on. (Its answers to them may be older than its text: see
        // [`Boxes::kept_answers`].)
        node.envelope = None;
        if node.full || !node.watched {
            return;
        }
        let mut at = node.asked;
        while at != NONE {
            let r = &mut self.asked[at as usize];
            if r.input == input {
                r.output.clone_from(output);
                return;
            }
            at = r.next;
        }
        if node.asked_len == ASKED {
            self.forget_asked(i);
            self.nodes[i].full = true;
            return;
        }
        let record = Asked {
            input,
            output: output.clone(),
            next: node.asked,
        };
        let at = if self.free == NONE {
            self.asked.push(record);
            self.asked.len() as u32 - 1
        } else {
            let at = self.free;
            self.free = self.asked[at as usize].next;
            self.asked[at as usize] = record;
            at
        };
        let node = &mut self.nodes[i];
        node.asked = at;
        node.asked_len += 1;
    }

    pub(crate) fn layout(&self, n: NodeId) -> &Layout {
        &self.layouts[index(n)]
    }

    /// Drops what was measured of `n` and the boxes holding it, up to the first that has a fixed size (see
    /// [`fixed_size`]), which [`Boxes::compute`] lays out again on its own.
    pub(crate) fn mark_dirty(&mut self, n: NodeId) {
        // Boxes already emptied have had their ancestors emptied too, up to the first of a fixed size, which is
        // to be laid out again; but for a leaf that took new answers (see [`Boxes::answered`]): its own box may
        // be empty when the boxes holding it aren't.
        let mut next = Some(n);
        let mut first = true;
        while let Some(n) = next {
            self.forget_asked(index(n));
            self.unstretch(index(n));
            let node = &mut self.nodes[index(n)];
            node.widths = Widths::None;
            // While there are floats a block in another's formatting context isn't cached (see
            // [`View::child_layout`]), so an empty one says nothing of the boxes holding it.
            if matches!(
                self.caches[index(n)].clear(&mut self.spill),
                sprig_flow::ClearState::AlreadyEmpty
            ) && !first
                && self.floaters == 0
            {
                break;
            }
            // `n` itself changed, maybe in how it's placed: only a box it's in can be laid out on its own.
            if !first && node.input != NONE && fixed_size(&self.styles[self.style_of[index(n)] as usize]) {
                self.relayout.push(n);
                break;
            }
            first = false;
            next = node.parent;
        }
    }

    /// Drops what was measured of every box holding `n`.
    fn mark_holders_dirty(&mut self, n: NodeId) {
        let mut next = self.nodes[index(n)].parent;
        while let Some(n) = next {
            self.forget_asked(index(n));
            self.unstretch(index(n));
            let node = &mut self.nodes[index(n)];
            node.widths = Widths::None;
            self.caches[index(n)].clear(&mut self.spill);
            next = node.parent;
        }
    }

    /// Starts or stops keeping the boxes [`Boxes::compute`] lays out differently (see [`Boxes::changed`]); starting
    /// forgets those kept before.
    pub(crate) fn track_changes(&mut self, on: bool) {
        self.track = on;
        if on {
            self.changed.clear();
            self.margin_moved = false;
        }
    }

    /// Whether a box laid out differently while changes were tracked has another bottom margin.
    pub(crate) fn margin_moved(&self) -> bool {
        self.margin_moved
    }

    /// The boxes laid out somewhere else or at another size while changes were tracked, in no order, maybe more
    /// than once.
    pub(crate) fn changed(&self) -> &[NodeId] {
        &self.changed
    }

    /// Lays out the tree under `root` in `avail`, measuring leaves with `measure`.
    pub(crate) fn compute<M>(&mut self, root: NodeId, avail: Size<AvailableSpace>, measure: M)
    where
        M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
    {
        let mut view = View { boxes: self, measure };
        sprig_flow::compute_root_layout(&mut view, root, avail);
        // Lay the boxes of a fixed size that changed inside out again on their own, as they were last laid out,
        // unless that was just done. One that comes out a different size after all (its style changed too) has
        // the boxes holding it laid out again.
        let mut relayout = std::mem::take(&mut view.boxes.relayout);
        let mut again = false;
        for &n in &relayout {
            let input = match view.node(n).input {
                NONE => continue,
                i => view.boxes.inputs[i as usize],
            };
            if view.boxes.caches[index(n)].get(&view.boxes.spill, &input).is_some() {
                continue;
            }
            let size = view.boxes.layouts[index(n)].size;
            let out = view.child_layout(n, input, None);
            if out.size != size || !out.oof_candidates.is_empty() {
                view.boxes.mark_holders_dirty(n);
                again = true;
            } else {
                #[cfg(test)]
                {
                    view.boxes.alone += 1;
                }
            }
        }
        relayout.clear();
        view.boxes.relayout = relayout;
        if again {
            sprig_flow::compute_root_layout(&mut view, root, avail);
        }
    }
}

/// The tree with the measure function, as sprig-flow sees it.
struct View<'a, M> {
    boxes: &'a mut Boxes,
    measure: M,
}

impl<M> View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    fn node(&self, n: NodeId) -> &Node {
        &self.boxes.nodes[index(n)]
    }

    fn child_layout(
        &mut self,
        n: NodeId,
        mut inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return sprig_flow::compute_hidden_layout(self, n);
        }
        // Block layout never reads the height it has room for (its children get the room they would under any):
        // questions to a block that differ only there are one question to sprig-flow's cache. A grid asks its items
        // under a min-content height and a max-content one.
        if matches!(
            self.boxes.style_at(n).display,
            sprig_flow::Display::Block | sprig_flow::Display::FlowRoot
        ) && self.node(n).len > 0
        {
            inputs.available_space.height = AvailableSpace::MaxContent;
        }
        if inputs.run_mode == RunMode::PerformLayout {
            self.boxes.keep_input(n, inputs);
        }
        // A leaf asked its width alone answers only that (see `Leaf::measure`), which sprig-flow's cache would give
        // for its size: it's answered afresh, as its records have it.
        if inputs.run_mode == RunMode::ComputeSize
            && inputs.axis == sprig_flow::RequestedAxis::Horizontal
            && self.node(n).len == 0
            && self.boxes.style_at(n).display != sprig_flow::Display::None
        {
            self.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
            let kind = self.boxes.nodes[index(n)].kind;
            let (output, _) = (self.measure)(inputs, kind, self.boxes.style_at(n));
            self.boxes.record(index(n), inputs, &output);
            return output;
        }
        // A block in another's formatting context is laid out by the floats placed before it, and places its own
        // floats there: neither is in what its cache keeps, so while there are floats it's laid out afresh.
        if block_ctx.is_some()
            && self.boxes.floaters > 0
            && self.boxes.style_at(n).display == sprig_flow::Display::Block
            && self.node(n).len > 0
        {
            return self.uncached_layout(n, inputs, block_ctx);
        }
        sprig_flow::compute_cached_layout(self, n, inputs, |tree, n, inputs| {
            tree.uncached_layout(n, inputs, block_ctx)
        })
    }

    /// Lays `n` out from `inputs`, past sprig-flow's cache.
    fn uncached_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        // A block in a formatting context of its own may be laid out at another width from its elastic record.
        let own_context = block_ctx.is_none();
        self.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
        let mut output = match (self.boxes.style_at(n).display, self.node(n).len > 0) {
            (sprig_flow::Display::None, _) => sprig_flow::compute_hidden_layout(self, n),
            (sprig_flow::Display::Block, true) => {
                match own_context.then(|| self.boxes.stretched(n, &inputs)).flatten() {
                    Some(output) => output,
                    None => {
                        let output = sprig_flow::compute_block_layout(self, n, inputs, block_ctx);
                        if inputs.run_mode == RunMode::PerformLayout {
                            self.boxes.elastic(n, &inputs, &output);
                        }
                        output
                    }
                }
            }
            (sprig_flow::Display::FlowRoot, true) => sprig_flow::compute_block_layout(self, n, inputs, None),
            (sprig_flow::Display::Flex, true) => sprig_flow::compute_flexbox_layout(self, n, inputs),
            (sprig_flow::Display::Grid, true) => match self.uniform_grid(n, inputs) {
                Some(output) => output,
                None => sprig_flow::compute_grid_layout(self, n, inputs),
            },
            (_, false) => {
                let kind = self.boxes.nodes[index(n)].kind;
                let (output, from) = (self.measure)(inputs, kind, self.boxes.style_at(n));
                self.boxes.record(index(n), inputs, &output);
                if inputs.run_mode == RunMode::PerformLayout {
                    self.boxes.nodes[index(n)].stretch_from = from;
                }
                output
            }
        };
        if inputs.run_mode == RunMode::PerformLayout {
            sprig_flow::compute_oof_layout(self, n, &mut output);
        }
        output
    }
}

impl<M> View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    /// Lays out a grid of the shape most are, as sprig-flow would, without sprig-flow's bookkeeping for every shape a grid
    /// can take: columns all the same (see [`uniform_columns`]), at the width it's given, and rows made as items
    /// fill them, each as tall as its tallest item, of items that take their place and size from the grid (see
    /// [`uniform_container`] and [`uniform_item`]). `None` for any other grid, or when sprig-flow would size a track
    /// some other way than this does: an item too wide for its fr share, or one of another height under a
    /// min-content than a max-content height. The numbers come out as sprig-flow's do, worked out in the same order.
    fn uniform_grid(&mut self, n: NodeId, inputs: LayoutInput) -> Option<LayoutOutput> {
        if self.boxes.plain_grid
            || (inputs.known_dimensions.height.is_some() && inputs.run_mode == RunMode::ComputeSize)
            || (inputs.run_mode == RunMode::ComputeSize && inputs.axis == sprig_flow::RequestedAxis::Horizontal)
        {
            return None;
        }
        let mut tracks = std::mem::take(&mut self.boxes.tracks);
        let mut edges = std::mem::take(&mut self.boxes.edges);
        let mut once = std::mem::take(&mut self.boxes.once);
        let output = self.uniform_grid_in(n, inputs, &mut tracks, &mut edges, &mut once);
        self.boxes.tracks = tracks;
        self.boxes.edges = edges;
        self.boxes.once = once;
        output
    }

    /// Whether grid item `k` lays out alike at its column's width with its height left to its content and with
    /// that height given: a block (whose layout never reads the height it has room for) with nothing in it whose
    /// size or place is a percentage of its height, and no floats about. Laid out the first way as its row is
    /// sized, it needn't be again when that's the row's height.
    fn alike_unstretched(&self, k: NodeId) -> bool {
        let s = self.boxes.style_at(k);
        if self.boxes.floaters > 0
            || !matches!(s.display, sprig_flow::Display::Block | sprig_flow::Display::FlowRoot)
            || self.node(k).len == 0
        {
            return false;
        }
        let fixed = |raw: CompactLength| matches!(tag(raw), LENGTH | AUTO);
        self.boxes.kids_of(k).iter().all(|&c| {
            let cs = self.boxes.style_at(c);
            let leaf = self.node(c).len == 0;
            cs.display == sprig_flow::Display::None
                || ((leaf || cs.display == sprig_flow::Display::Block)
                    && fixed(cs.size.height.into_raw())
                    && fixed(cs.min_size.height.into_raw())
                    && fixed(cs.max_size.height.into_raw())
                    && fixed(cs.inset.top.into_raw())
                    && fixed(cs.inset.bottom.into_raw()))
        })
    }

    fn uniform_grid_in(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        tracks: &mut Vec<f32>,
        edges: &mut Vec<[f32; 2]>,
        once: &mut Vec<Option<Once>>,
    ) -> Option<LayoutOutput> {
        use sprig_flow::{Line, Point, Rect, RequestedAxis, ResolveOrZero, SizingMode};
        let width = inputs.known_dimensions.width?;
        let style = self.boxes.style_at(n);
        let (columns, count) = uniform_columns(style)?;
        if !uniform_container(style) {
            return None;
        }
        let calc = |v, basis| self.boxes.resolve_calc(v, basis);
        let padding: Rect<f32> = style.padding.resolve_or_zero(inputs.parent_size.width, calc);
        let border: Rect<f32> = style.border.resolve_or_zero(inputs.parent_size.width, calc);
        let (column_gap, row_gap) = (pixels(style.gap.width)?, pixels(style.gap.height)?);
        let baseline_hidden = style.contain.suppresses_baseline();
        let len = self.node(n).len as usize;
        if len == 0
            || !self
                .boxes
                .kids_of(n)
                .iter()
                .all(|&k| uniform_item(self.boxes.style_at(k)))
        {
            return None;
        }
        let inset = padding + border;
        let pb = inset.sum_axes();
        let outer_width = width.max(pb.width);
        let inner = outer_width - inset.horizontal_axis_sum();
        let kid = |view: &Self, i: usize| view.boxes.kids_of(n)[i];
        let definite = Size {
            width: true,
            height: true,
        };

        // The columns: a fr share each, as long as every item's minimum contribution (its min-content width, for
        // these items) fits in it, and leaves room over.
        let column = match columns {
            Columns::Px(w) => w,
            Columns::Fr(factor) => {
                tracks.clear();
                tracks.resize(count, 0.0);
                for i in 0..len {
                    let input = LayoutInput {
                        run_mode: RunMode::ComputeSize,
                        sizing_mode: SizingMode::InherentSize,
                        axis: RequestedAxis::Horizontal,
                        known_dimensions: Size::NONE,
                        known_dimensions_are_definite: definite,
                        parent_size: Size::NONE,
                        available_space: Size {
                            width: AvailableSpace::MinContent,
                            height: AvailableSpace::MinContent,
                        },
                        vertical_margins_are_collapsible: Line::FALSE,
                    };
                    let least = self.compute_child_layout(kid(self, i), input).size.width;
                    let t = &mut tracks[i % count];
                    *t = t.max(least);
                }
                // The tracks in order, with the gutters (none at the edges).
                let (mut used, mut gutters, mut factors) = (0.0f32, 0.0f32, 0.0f32);
                for (c, &base) in tracks.iter().enumerate() {
                    if c > 0 {
                        used += column_gap;
                        gutters += column_gap;
                    }
                    used += base;
                    factors += factor;
                }
                if inner - used <= 0.0 {
                    return None;
                }
                let share = factor * ((inner - gutters) / factors.max(1.0));
                if tracks.iter().any(|&base| share < base) {
                    return None;
                }
                share
            }
        };

        // Where the tracks go, from the start of the content box.
        edges.clear();
        let mut x = padding.left + border.left;
        for c in 0..count {
            if c > 0 {
                x += column_gap;
            }
            let left = x;
            x += column;
            edges.push([left, x]);
        }

        // The rows: each as tall as its tallest item at the column width, the same under a min-content height as
        // a max-content one. Laying the grid out, an item that lays out alike with its height given (see
        // [`View::alike_unstretched`]) is laid out here, at the width it's placed at (the column's, but for
        // rounding), rather than measured.
        let rows = len.div_ceil(count);
        tracks.clear();
        once.clear();
        once.resize(len, None);
        let perform = inputs.run_mode == RunMode::PerformLayout;
        for r in 0..rows {
            let (mut least, mut most) = (0.0f32, 0.0f32);
            for i in r * count..len.min((r + 1) * count) {
                let k = kid(self, i);
                let item = self.boxes.style_at(k);
                let calc = |v, basis| self.boxes.resolve_calc(v, basis);
                let item_pb = (item.padding.resolve_or_zero(Some(column), calc)
                    + item.border.resolve_or_zero(Some(column), calc))
                .sum_axes();
                let mut input = LayoutInput {
                    run_mode: RunMode::ComputeSize,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Vertical,
                    known_dimensions: Size {
                        width: Some(column.max(0.0).max(item_pb.width)),
                        height: None,
                    },
                    known_dimensions_are_definite: definite,
                    parent_size: Size {
                        width: Some(column),
                        height: None,
                    },
                    available_space: Size {
                        width: AvailableSpace::Definite(column.max(0.0)),
                        height: AvailableSpace::MinContent,
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                };
                if perform && self.alike_unstretched(k) {
                    let [left, right] = edges[i % count];
                    let width = right - left;
                    input.run_mode = RunMode::PerformLayout;
                    input.axis = RequestedAxis::Both;
                    input.known_dimensions.width = Some(width.max(0.0).max(item_pb.width));
                    input.parent_size.width = Some(width);
                    input.available_space.width = AvailableSpace::Definite(width.max(0.0));
                    let output = self.compute_child_layout(k, input);
                    let height = output.size.height;
                    once[i] = Some(Once {
                        height,
                        baseline: output.baselines.first,
                        in_flow: output.oof_candidates.is_empty(),
                    });
                    (least, most) = (least.max(height), most.max(height));
                    continue;
                }
                least = least.max(self.compute_child_layout(k, input).size.height);
                input.available_space.height = AvailableSpace::MaxContent;
                most = most.max(self.compute_child_layout(k, input).size.height);
            }
            if least != most.max(least) {
                return None;
            }
            tracks.push(least);
        }
        let mut sum = 0.0f32;
        for (r, &h) in tracks.iter().enumerate() {
            if r > 0 {
                sum += row_gap;
            }
            sum += h;
        }
        let size = Size {
            width: outer_width,
            height: (sum + inset.vertical_axis_sum()).max(pb.height),
        };
        if inputs.run_mode == RunMode::ComputeSize {
            return Some(LayoutOutput::from_outer_size(size));
        }
        // A height it's given (as a flex item's final size is) leaves the rows as they are only when it's the one
        // they make; with room over, sprig-flow stretches them.
        if inputs.known_dimensions.height.is_some_and(|h| h != size.height) {
            return None;
        }

        let mut y = padding.top + border.top;
        let mut baseline = None;
        for (r, &h) in tracks.iter().enumerate() {
            if r > 0 {
                y += row_gap;
            }
            let top = y;
            y += h;
            for i in r * count..len.min((r + 1) * count) {
                let k = kid(self, i);
                let [left, right] = edges[i % count];
                let area = Size {
                    width: right - left,
                    height: y - top,
                };
                let item = self.boxes.style_at(k);
                let calc = |v, basis| self.boxes.resolve_calc(v, basis);
                let item_padding: Rect<f32> = item.padding.resolve_or_zero(Some(area.width), calc);
                let item_border: Rect<f32> = item.border.resolve_or_zero(Some(area.width), calc);
                let item_pb = (item_padding + item_border).sum_axes();
                let item_size = Size {
                    width: area.width.max(0.0).max(item_pb.width),
                    height: area.height.max(0.0).max(item_pb.height),
                };
                // Laid out already as its row was sized, at the height it's given.
                if let Some(o) = once[i].filter(|o| o.height == item_size.height) {
                    if !o.in_flow {
                        return None;
                    }
                    let mut layout = Layout::with_order(i as u32);
                    layout.location = Point { x: left, y: top };
                    layout.size = item_size;
                    layout.padding = item_padding;
                    layout.border = item_border;
                    self.set_unrounded_layout(k, &layout);
                    if i == 0 && !baseline_hidden {
                        baseline = Some(top + o.baseline.unwrap_or(item_size.height));
                    }
                    continue;
                }
                let input = LayoutInput {
                    run_mode: RunMode::PerformLayout,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Both,
                    known_dimensions: item_size.map(Some),
                    known_dimensions_are_definite: definite,
                    parent_size: area.map(Some),
                    available_space: Size {
                        width: AvailableSpace::Definite(area.width.max(0.0)),
                        height: AvailableSpace::Definite(area.height.max(0.0)),
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                };
                let output = self.compute_child_layout(k, input);
                // What's positioned inside goes up through the grid, which sprig-flow's own layout passes on.
                if !output.oof_candidates.is_empty() {
                    return None;
                }
                let mut layout = Layout::with_order(i as u32);
                layout.location = Point { x: left, y: top };
                layout.size = item_size;
                layout.padding = item_padding;
                layout.border = item_border;
                self.set_unrounded_layout(k, &layout);
                if i == 0 && !baseline_hidden {
                    baseline = Some(top + output.baselines.first.unwrap_or(item_size.height));
                }
            }
        }
        self.boxes.nodes[index(n)].uniform = match columns {
            Columns::Fr(_) => Uniform::Shares(column),
            Columns::Px(_) => Uniform::Fixed,
        };
        #[cfg(test)]
        {
            self.boxes.uniform_grids += 1;
        }
        let mut output = LayoutOutput::from_outer_size(size);
        output.baselines = sprig_flow::Baselines::from_first(baseline);
        output.oof_positioning_area = Some(sprig_flow::OofPositioningArea {
            size: Size {
                width: size.width - border.horizontal_axis_sum(),
                height: size.height - border.vertical_axis_sum(),
            },
            offset: Point {
                x: border.left,
                y: border.top,
            },
        });
        Some(output)
    }
}

impl<M> TraversePartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type ChildIter<'a>
        = std::iter::Copied<std::slice::Iter<'a, NodeId>>
    where
        Self: 'a;

    fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
        self.boxes.kids_of(parent).iter().copied()
    }

    fn child_count(&self, parent: NodeId) -> usize {
        self.node(parent).len as usize
    }

    fn get_child_id(&self, parent: NodeId, i: usize) -> NodeId {
        self.boxes.kids_of(parent)[i]
    }
}

impl<M> TraverseTree for View<'_, M> where M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32) {}

impl<M> LayoutPartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn resolve_calc_value(&self, val: sprig_flow::CalcHandle, basis: f32) -> f32 {
        self.boxes.resolve_calc(val, basis)
    }

    fn set_unrounded_layout(&mut self, n: NodeId, layout: &Layout) {
        let old = &mut self.boxes.layouts[index(n)];
        if self.boxes.track && *old != *layout {
            self.boxes.changed.push(n);
            self.boxes.margin_moved |= old.margin.bottom != layout.margin.bottom;
        }
        *old = *layout;
    }

    fn compute_child_layout(&mut self, n: NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.child_layout(n, inputs, None)
    }
}

impl<M> LayoutContainingBlock for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_oof_item_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn clear_hoisted_children(&mut self, n: NodeId) {
        self.boxes.nodes[index(n)].hoisted.clear();
    }

    fn add_hoisted_children(&mut self, n: NodeId, hoisted: &[NodeId]) {
        self.boxes.nodes[index(n)].hoisted.extend_from_slice(hoisted);
    }

    fn get_detailed_layout_info(&self, n: NodeId) -> &DetailedLayoutInfo {
        self.boxes.detailed(n)
    }
}

impl<M> CacheTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    fn cache_get(&self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.boxes.caches[index(n)].get(&self.boxes.spill, input)
    }

    fn cache_store(&mut self, n: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.boxes.caches[index(n)].store(&mut self.boxes.spill, input, output);
    }

    fn cache_clear(&mut self, n: NodeId) {
        self.boxes.caches[index(n)].clear(&mut self.boxes.spill);
        self.boxes.unstretch(index(n));
        self.boxes.nodes[index(n)].widths = Widths::None;
    }
}

impl<M> LayoutBlockContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_block_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_block_child_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn same_block_child_style(&self, a: NodeId, b: NodeId) -> bool {
        self.boxes.style_of[index(a)] == self.boxes.style_of[index(b)]
    }

    fn compute_block_child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.child_layout(n, inputs, block_ctx)
    }

    fn may_have_floats(&self) -> bool {
        self.boxes.floaters > 0
    }
}

impl<M> LayoutFlexboxContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_flexbox_child_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }
}

impl<M> LayoutGridContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> (LayoutOutput, f32),
{
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_grid_child_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn set_detailed_grid_info(&mut self, n: NodeId, info: DetailedGridInfo) {
        self.boxes.nodes[index(n)].uniform = Uniform::No;
        // Into the box it had, when it had one.
        match &mut self.boxes.nodes[index(n)].detailed {
            DetailedLayoutInfo::Grid(b) => **b = info,
            d => *d = DetailedLayoutInfo::Grid(Box::new(info)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(width: f32, height: f32) -> Style {
        Style {
            size: Size {
                width: sprig_flow::Dimension::length(width),
                height: sprig_flow::Dimension::length(height),
            },
            ..Style::default()
        }
    }

    /// Boxes with the same style share it; a style no box has any more is let go of, and its place filled again.
    #[test]
    fn styles_are_kept_once_and_let_go_of() {
        let mut b = Boxes::default();
        let (a, wide, tall) = (Style::default(), sized(10.0, 1.0), sized(1.0, 20.0));
        let n: Vec<NodeId> = (0..6)
            .map(|i| b.leaf(if i % 2 == 0 { a.clone() } else { wide.clone() }, Kind::Document))
            .collect();
        assert_eq!(b.distinct_styles(), 2);
        assert_eq!((b.style(n[0]), b.style(n[1])), (&a, &wide));
        b.set_style(n[0], tall.clone());
        assert_eq!(b.distinct_styles(), 3);
        assert_eq!((b.style(n[0]), b.style(n[2])), (&tall, &a));
        b.set_style(n[0], a.clone());
        assert_eq!(b.distinct_styles(), 2);
        let places = b.styles.len();
        b.set_style(n[1], tall.clone());
        assert_eq!(b.styles.len(), places);
        assert_eq!((b.style(n[1]), b.style(n[3]), b.style(n[0])), (&tall, &wide, &a));
        // Setting a box's own style again keeps it where it is.
        let at = b.style_of[index(n[3])];
        b.set_style(n[3], wide.clone());
        assert_eq!(b.style_of[index(n[3])], at);
        b.clear();
        assert_eq!(b.distinct_styles(), 0);
    }
}
