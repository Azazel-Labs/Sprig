//! The box tree taffy lays out: flat arrays that a rebuild clears and fills again, with every node's children in
//! one shared list, so building and laying out allocate only while the arrays grow. What taffy reads most, styles,
//! caches and layouts, each have an array of their own, so going through a box's children reads them close
//! together rather than a whole node apart. Styles are kept once each however many boxes have them (a page of
//! cards has a few, not one per box), so the ones taffy reads stay in cache.

use taffy::{
    AvailableSpace, BlockContext, Cache, CacheTree, DetailedGridInfo, DetailedLayoutInfo, Layout, LayoutBlockContainer,
    LayoutContainingBlock, LayoutFlexboxContainer, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree,
    NodeId, RunMode, Size, Style, TraversePartialTree, TraverseTree,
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
    /// What a leaf was asked since it was last marked dirty, and what it answered: everything laid out since
    /// was laid out from these answers. The first of its [`Asked`] records in [`Boxes::asked`] ([`NONE`] for
    /// none), `asked_len` of them; kept for up to [`ASKED`] different questions, past which `full` is set.
    asked: u32,
    asked_len: u8,
    full: bool,
    /// What new text in it may measure as and still give each of its records' answers as they hold (see
    /// [`Envelope`]); dropped with any record it's asked again.
    envelope: Option<Envelope>,
    /// Whether to keep its records: set on a leaf once its content changes, as content that changed once
    /// likely changes again. (Most never do, and needn't pay for them.)
    watched: bool,
    /// The widths it was given since what it measured was last dropped.
    widths: Widths,
    /// What it was last laid out with, for laying a box of a fixed size out again on its own (see
    /// [`fixed_size`]).
    input: Option<LayoutInput>,
}

/// Whether a box is as big and where it is whatever it holds: an absolutely positioned box whose width and
/// height are each set, or fixed by both insets. The boxes holding it don't lay out what it holds, so a change
/// inside it lays out it alone (see [`Boxes::mark_dirty`]).
fn fixed_size(style: &Style) -> bool {
    let auto = taffy::LengthPercentageAuto::auto();
    let set = |size: taffy::Dimension, a, b| size != taffy::Dimension::auto() || (a != auto && b != auto);
    style.position == taffy::Position::Absolute
        && style.display != taffy::Display::None
        && set(style.size.width, style.inset.left, style.inset.right)
        && set(style.size.height, style.inset.top, style.inset.bottom)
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

/// What a text leaf's records answer, as long as its text stays on one line: the line's height, at widths of
/// at least `width`, and widths within `column` where they're its column's (see [`crate::Built::neutral`]). Text
/// laid out unwrapped that fits it answers what's laid out from those records as they did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Envelope {
    pub height: f32,
    pub width: f32,
    pub column: Option<f32>,
}

/// One question a leaf was asked and its answer, and the next of the leaf's records (or of the free ones).
struct Asked {
    input: LayoutInput,
    output: LayoutOutput,
    next: u32,
}

/// The tree of boxes for taffy, by index.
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
    caches: Vec<Cache>,
    layouts: Vec<Layout>,
    kids: Vec<NodeId>,
    /// Nodes cleared away whose hoisted lists are kept to fill again.
    spare: Vec<Node>,
    /// Every leaf's [`Asked`] records, in one list so that recording them doesn't allocate once it has grown;
    /// those a leaf let go of are linked from `free`.
    asked: Vec<Asked>,
    free: u32,
    /// By DOM node index: the math functions in the element's style that taffy resolves through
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
            caches: Vec::new(),
            layouts: Vec::new(),
            kids: Vec::new(),
            spare: Vec::new(),
            asked: Vec::new(),
            free: NONE,
            calcs: Vec::new(),
            relayout: Vec::new(),
            track: false,
            changed: Vec::new(),
            margin_moved: false,
            #[cfg(test)]
            alone: 0,
        }
    }
}

/// Marks a [`kept`] handle; a [`linear`] one has the bit clear.
const KEPT: u64 = 0b1000;

/// The handle of a linear math function: `px` plus `fraction` of the basis, both in the handle (the fraction's
/// lowest four bits dropped, for taffy's tag and [`KEPT`]). `None` if the fraction is too small to keep.
pub(crate) fn linear(px: f32, fraction: f32) -> Option<taffy::CalcHandle> {
    let low = fraction.to_bits() & !0xF;
    (low != 0).then(|| taffy::CalcHandle::from_bits((u64::from(px.to_bits()) << 32) | u64::from(low)))
}

/// The handle of the `slot`th math function in the list [`Boxes::set_calcs`] keeps for the element at DOM index
/// `owner`.
pub(crate) fn kept(owner: usize, slot: usize) -> taffy::CalcHandle {
    taffy::CalcHandle::from_bits(((owner as u64 + 1) << 32) | ((slot as u64 & 0x0FFF_FFFF) << 4) | KEPT)
}

fn index(n: NodeId) -> usize {
    usize::from(n)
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
        self.caches.clear();
        self.layouts.clear();
        self.kids.clear();
        self.asked.clear();
        self.relayout.clear();
        self.changed.clear();
        self.free = NONE;
        for c in &mut self.calcs {
            c.list.clear();
        }
    }

    /// Keeps the math functions of the element at DOM index `owner` that its taffy style refers to by [`kept`]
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
    pub(crate) fn resolve_calc(&self, handle: taffy::CalcHandle, basis: f32) -> f32 {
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
                n.watched = false;
                n.widths = Widths::None;
                n.input = None;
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
                asked: NONE,
                asked_len: 0,
                full: false,
                envelope: None,
                watched: false,
                widths: Widths::None,
                input: None,
            },
        };
        self.nodes.push(node);
        let s = self.intern(style);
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
        for i in node.at..node.at + node.len {
            let c = self.kids[i as usize];
            self.nodes[index(c)].parent = None;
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

    pub(crate) fn detailed(&self, n: NodeId) -> &DetailedLayoutInfo {
        &self.nodes[index(n)].detailed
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
        self.caches[index(n)].clear();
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
        self.caches[index(n)].clear();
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
            let node = &mut self.nodes[index(n)];
            node.widths = Widths::None;
            if matches!(self.caches[index(n)].clear(), taffy::ClearState::AlreadyEmpty) && !first {
                break;
            }
            // `n` itself changed, maybe in how it's placed: only a box it's in can be laid out on its own.
            if !first && node.input.is_some() && fixed_size(&self.styles[self.style_of[index(n)] as usize]) {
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
            let node = &mut self.nodes[index(n)];
            node.widths = Widths::None;
            self.caches[index(n)].clear();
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
        M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
    {
        let mut view = View { boxes: self, measure };
        taffy::compute_root_layout(&mut view, root, avail);
        // Lay the boxes of a fixed size that changed inside out again on their own, as they were last laid out,
        // unless that was just done. One that comes out a different size after all (its style changed too) has
        // the boxes holding it laid out again.
        let mut relayout = std::mem::take(&mut view.boxes.relayout);
        let mut again = false;
        for &n in &relayout {
            let Some(input) = view.node(n).input else { continue };
            if view.boxes.caches[index(n)].get(&input).is_some() {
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
            taffy::compute_root_layout(&mut view, root, avail);
        }
    }
}

/// The tree with the measure function, as taffy sees it.
struct View<'a, M> {
    boxes: &'a mut Boxes,
    measure: M,
}

impl<M> View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    fn node(&self, n: NodeId) -> &Node {
        &self.boxes.nodes[index(n)]
    }

    fn child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return taffy::compute_hidden_layout(self, n);
        }
        if inputs.run_mode == RunMode::PerformLayout {
            self.boxes.nodes[index(n)].input = Some(inputs);
        }
        taffy::compute_cached_layout(self, n, inputs, |tree, n, inputs| {
            tree.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
            let mut output = match (tree.boxes.style_at(n).display, tree.node(n).len > 0) {
                (taffy::Display::None, _) => taffy::compute_hidden_layout(tree, n),
                (taffy::Display::Block, true) => taffy::compute_block_layout(tree, n, inputs, block_ctx),
                (taffy::Display::FlowRoot, true) => taffy::compute_block_layout(tree, n, inputs, None),
                (taffy::Display::Flex, true) => taffy::compute_flexbox_layout(tree, n, inputs),
                (taffy::Display::Grid, true) => taffy::compute_grid_layout(tree, n, inputs),
                (_, false) => {
                    let kind = tree.boxes.nodes[index(n)].kind;
                    let output = (tree.measure)(inputs, kind, tree.boxes.style_at(n));
                    tree.boxes.record(index(n), inputs, &output);
                    output
                }
            };
            if inputs.run_mode == RunMode::PerformLayout {
                taffy::compute_oof_layout(tree, n, &mut output);
            }
            output
        })
    }
}

impl<M> TraversePartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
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

impl<M> TraverseTree for View<'_, M> where M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput {}

impl<M> LayoutPartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn resolve_calc_value(&self, val: taffy::CalcHandle, basis: f32) -> f32 {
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
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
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
        &self.node(n).detailed
    }
}

impl<M> CacheTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    fn cache_get(&self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.boxes.caches[index(n)].get(input)
    }

    fn cache_store(&mut self, n: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.boxes.caches[index(n)].store(input, output);
    }

    fn cache_clear(&mut self, n: NodeId) {
        self.boxes.caches[index(n)].clear();
        self.boxes.nodes[index(n)].widths = Widths::None;
    }
}

impl<M> LayoutBlockContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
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

    fn compute_block_child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.child_layout(n, inputs, block_ctx)
    }
}

impl<M> LayoutFlexboxContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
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
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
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
                width: taffy::Dimension::length(width),
                height: taffy::Dimension::length(height),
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
