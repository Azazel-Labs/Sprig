//! The paint index: where each box and text drew in the list, so a change can be painted in place.

use super::*;

/// Where each box's and each text's commands are in a display list, so that a change to an element that
/// doesn't affect layout can repaint just its commands ([`patch`]).
#[derive(Clone, Debug, Default)]
pub struct PaintIndex {
    /// The scroll containers that clip, in box order, with what of their content is drawn.
    pub(crate) windows: Vec<Window>,
    /// The scroll containers' children, each in its container's window.
    pub(crate) units: Vec<Unit>,
    /// Parallel to the layout's boxes, and to its texts: the unit each is in, or [`NO_CMD`] outside any.
    pub(crate) box_units: Vec<u32>,
    pub(crate) text_units: Vec<u32>,
    /// The units a patch changed, kept for the next.
    pub(crate) changed_units: Vec<u32>,
    /// Set by [`scroll`] when a scroll container scrolled into a chunk that draws other children: nothing else
    /// changed since the list was built or patched, so the next build takes its children's reaches from this one.
    pub(crate) reaches_hold: bool,
    /// Parallel to the layout's boxes.
    pub(crate) boxes: Vec<BoxCmds>,
    /// The boxes and texts the last build wrote the commands of, so the next resets just those (see [`rebuild`]):
    /// a scroll container that scrolled into another chunk builds again, and its unseen children cost nothing.
    pub(crate) drawn_boxes: Vec<u32>,
    pub(crate) drawn_texts: Vec<u32>,
    /// Parallel to the layout's texts: all of a text's commands (inline decorations, then glyph runs), as `u32`
    /// positions (see [`PaintIndex::text_cmds`]).
    pub(crate) texts: Vec<Range<u32>>,
    /// Which texts' runs or inline spans take their style from which element, as (element, text) pairs in order:
    /// one list, searched, rather than a list per element.
    pub(crate) node_texts: Vec<(NodeId, u32)>,
    /// Parallel to `texts`: where each text's runs are in `text_runs`, or `STALE_RUNS` when a patch changed how
    /// many it has.
    pub(crate) run_ranges: Vec<Range<u32>>,
    /// What each text drew from, text after text: its inline spans and glyph runs, so a text that's only
    /// recolored is recolored from these and the styles, without reading its layout.
    pub(crate) text_runs: Vec<TextRun>,
    /// Parallel to `texts`: the paragraph and alignment each text's glyph runs were made from, or `NO_KEY` when
    /// a patch redrew them.
    pub(crate) keys: Vec<TextKey>,
    /// The last build's list and index while building the next, and their emptied buffers between builds.
    pub(crate) prev: Prev,
    pub(crate) propagated: Option<NodeId>,
    /// The list's glyphs that patches left in no run, which the next build drops.
    pub(crate) dead: usize,
    /// How many glyph runs the last build moved from the list before it rather than draw again.
    pub(crate) moved: usize,
    /// The commands a patch builds, kept for the next.
    pub(crate) scratch: Vec<Cmd>,
    /// The glyphs a patch draws, kept for the next.
    pub(crate) patch_glyphs: Vec<GlyphPos>,
    /// Svg elements' parsed attributes, and the build that last used them.
    pub(crate) svg: FastMap<NodeId, svg::Parsed>,
    pub(crate) svg_gen: u32,
    /// Working memory for drawing animations, kept between builds.
    pub(crate) lottie: lottie::Scratch,
    /// Working memory for laying out svg text, kept between builds.
    pub(crate) svg_text: svg::TextScratch,
    /// A patch's lists, kept for the next.
    pub(crate) work: PatchWork,
    /// The boxes whose drawing reads an element outside their own svg.
    pub(crate) readers: Vec<NodeId>,
    /// Parallel to `texts`: the box of the group each text is drawn in (or [`NO_CMD`]), and whether its
    /// container may cut it short with an ellipsis (so its width counts, see [`Builder::cut_limit`]).
    pub(crate) text_space: Vec<(u32, bool)>,
    /// Parallel to `texts`: where the room a patch gave a text's one glyph run ends in the list's glyphs, past the
    /// run's end, or 0 when it has none: its glyphs change in number in place, inside that room (see
    /// [`lane_text`]), so a text that keeps changing (a counter, a clock) doesn't leave glyphs behind each time.
    pub(crate) glyph_room: Vec<u32>,
    /// A splice's lists, kept for the next.
    pub(crate) splice: splice::Work,
    /// What the last [`slide`] did to the list, for [`PaintIndex::take_splice`], and whether a renderer can
    /// splice it in (see [`Splice`]).
    pub(crate) edit: Splice,
    pub(crate) edit_ok: bool,
    /// How many times the list was built whole, and spliced.
    pub(crate) builds: u64,
    pub(crate) splices: u64,
    /// Set by a splice, which works out where every unit reaches and which are drawn, for the patch after it to
    /// take as they are.
    pub(crate) reached: bool,
}

impl PaintIndex {
    /// Where the coordinates of group `g` (a box, or [`NO_CMD`] for the page) start in `layout`.
    #[inline]
    pub(crate) fn origin(layout: &LayoutResult, g: u32) -> (f32, f32) {
        match layout.boxes.get(g as usize) {
            Some(b) if g != NO_CMD => group_origin(b.rect),
            _ => (0.0, 0.0),
        }
    }

    /// Whether box `i` is drawn differently in `new` than it was in `old`, which have the same boxes: whether its
    /// border or padding changed, or where it is in the coordinates it's drawn in. A box in a group that moved
    /// with it is drawn the same; a group that moved has its transform rewritten.
    #[inline]
    pub fn box_moved(&self, old: &LayoutResult, new: &LayoutResult, i: usize) -> bool {
        let (a, b) = (&old.boxes[i], &new.boxes[i]);
        if let Some(moved) = self.culled_moved(old, new, Item::Box(i), a.rect, b.rect) {
            return moved;
        }
        self.drawn_box_moved(old, new, i, i, |g| g)
    }

    /// [`PaintIndex::box_moved`] for a box that isn't in a scroll container's child that isn't drawn, at `i` in
    /// `old` and `j` in `new`, `map` taking a box in `old` to where it is in `new`.
    #[inline]
    pub(crate) fn drawn_box_moved(
        &self,
        old: &LayoutResult,
        new: &LayoutResult,
        i: usize,
        j: usize,
        map: impl Fn(u32) -> u32,
    ) -> bool {
        let (a, b) = (&old.boxes[i], &new.boxes[j]);
        if a.border != b.border || a.padding != b.padding {
            return true;
        }
        let Some(bc) = self.boxes.get(i) else {
            return a.rect != b.rect;
        };
        if bc.inert {
            return false;
        }
        let local = |r: Rect, o: (f32, f32)| (r.x - o.0, r.y - o.1, r.w, r.h);
        let space = if bc.space == NO_CMD { NO_CMD } else { map(bc.space) };
        let (oa, ob) = (Self::origin(old, bc.space), Self::origin(new, space));
        if bc.group == NO_CMD {
            return local(a.rect, oa) != local(b.rect, ob);
        }
        let (ga, gb) = (group_origin(a.rect), group_origin(b.rect));
        (ga.0 - oa.0, ga.1 - oa.1) != (gb.0 - ob.0, gb.1 - ob.1) || local(a.rect, ga) != local(b.rect, gb)
    }

    /// Whether text `t` is drawn differently in `new` than it was in `old`, its content the same: where it is in
    /// the coordinates it's drawn in, its paragraph, or how it's aligned in a width that changed. Its width
    /// counts alone only where its container may cut it short.
    #[inline]
    pub fn text_moved(&self, old: &LayoutResult, new: &LayoutResult, t: usize) -> bool {
        let (a, b) = (&old.texts[t], &new.texts[t]);
        if !TextKey::same(a, b) {
            return true;
        }
        if let Some(moved) = self.culled_moved(old, new, Item::Text(t), a.rect, b.rect) {
            return moved;
        }
        self.drawn_text_moved(old, new, t, t, |g| g)
    }

    /// [`PaintIndex::text_moved`] for a text whose paragraph and key are as they were, that isn't in a scroll
    /// container's child that isn't drawn, at `t` in `old` and `u` in `new`, `map` taking a box in `old` to
    /// where it is in `new`.
    #[inline]
    pub(crate) fn drawn_text_moved(
        &self,
        old: &LayoutResult,
        new: &LayoutResult,
        t: usize,
        u: usize,
        map: impl Fn(u32) -> u32,
    ) -> bool {
        let (a, b) = (&old.texts[t], &new.texts[u]);
        let Some(&(space, cut)) = self.text_space.get(t) else {
            return a.rect != b.rect;
        };
        let (oa, ob) = (
            Self::origin(old, space),
            Self::origin(new, if space == NO_CMD { NO_CMD } else { map(space) }),
        );
        (a.rect.x - oa.0, a.rect.y - oa.1) != (b.rect.x - ob.0, b.rect.y - ob.1) || (cut && a.rect != b.rect)
    }

    /// For `item`, at `a` in `old` and `b` in `new`, in a scroll container's child that isn't drawn: whether
    /// the child moved, for the item that's the child, or for what it holds, whether it moved inside it. The
    /// child that moved is checked it still doesn't reach into view; what moves with it draws nothing.
    pub(crate) fn culled_moved(
        &self,
        old: &LayoutResult,
        new: &LayoutResult,
        item: Item,
        a: Rect,
        b: Rect,
    ) -> Option<bool> {
        let (units, i) = match item {
            Item::Box(i) => (&self.box_units, i),
            Item::Text(t) => (&self.text_units, t),
        };
        let unit = units
            .get(i)
            .and_then(|&u| self.units.get(u as usize))
            .filter(|u| !u.drawn)?;
        if unit.item == item {
            return Some(a != b);
        }
        let rect = |l: &LayoutResult| match unit.item {
            Item::Box(r) => l.boxes[r].rect,
            Item::Text(r) => l.texts[r].rect,
        };
        let (ra, rb) = (rect(old), rect(new));
        let local = |r: Rect, o: Rect| (r.x - o.x, r.y - o.y, r.w, r.h);
        Some(local(a, ra) != local(b, rb))
    }

    /// Whether box `i` (or text `i`, when `text`) is a scroll container's child that isn't drawn.
    #[inline]
    pub(crate) fn culled(&self, i: usize, text: bool) -> bool {
        let units = if text { &self.text_units } else { &self.box_units };
        units
            .get(i)
            .and_then(|&u| self.units.get(u as usize))
            .is_some_and(|u| !u.drawn)
    }

    /// Where the window of the scroll container at box `i` is in `windows`, if it's one that clips.
    #[inline]
    pub(crate) fn window(&self, i: usize) -> Option<usize> {
        self.windows.binary_search_by_key(&(i as u32), |w| w.scroller).ok()
    }

    /// Whether window `w`, moved to `rect`, draws the same children as it does.
    pub(crate) fn window_holds(&self, w: usize, rect: [f32; 4]) -> bool {
        let w = &self.windows[w];
        let units = &self.units[w.first as usize..(w.first + w.count) as usize];
        // Sorted, none outside the span it had and the one it would have is drawn, either way.
        let looked = if w.sorted {
            let now = span_of(units, rect);
            &units[w.span.0.min(now.0) as usize..w.span.1.max(now.1) as usize]
        } else {
            units
        };
        looked.iter().all(|u| into_window(u.reach, rect) == u.drawn)
    }

    /// Moves window `w` to `rect`, which [`PaintIndex::window_holds`] found draws the same children.
    pub(crate) fn move_window(&mut self, w: usize, rect: [f32; 4]) {
        let window = &mut self.windows[w];
        window.rect = rect;
        if window.sorted {
            window.span = span_of(
                &self.units[window.first as usize..(window.first + window.count) as usize],
                rect,
            );
        }
    }

    /// The boxes whose drawing reads an element outside their own svg: a `use` of a symbol in another svg, a
    /// `clip-path: url(#id)`, a gradient defined elsewhere. A change in any svg repaints them.
    pub fn readers(&self) -> &[NodeId] {
        &self.readers
    }

    /// How many times [`rebuild`] built the list whole, for telling what a change cost: a patch or a splice
    /// doesn't count.
    pub fn builds(&self) -> u64 {
        self.builds
    }

    /// How many times [`splice`] took a change in what scroll containers hold.
    pub fn splices(&self) -> u64 {
        self.splices
    }

    /// Takes back a list of changed commands that [`patch`] or [`scroll`] handed out, for the next to fill
    /// rather than allocate its own.
    pub fn give_back(&mut self, mut ranges: Vec<Range<usize>>) {
        if ranges.capacity() > self.work.spare.capacity() {
            ranges.clear();
            self.work.spare = ranges;
        }
    }

    /// What the [`slide`] just made did to the list, with `changed` (what the [`scroll`] after it changed in
    /// place), when a renderer can splice it in: `None` (taking `changed` back) when the slide cut or added a
    /// command that doesn't only draw.
    pub fn take_splice(&mut self, changed: Vec<Range<usize>>) -> Option<Splice> {
        if !std::mem::take(&mut self.edit_ok) {
            self.give_back(changed);
            return None;
        }
        let mut edit = std::mem::take(&mut self.edit);
        edit.changed = changed;
        Some(edit)
    }

    /// Takes back a splice that [`PaintIndex::take_splice`] handed out, for the next slide to fill rather than
    /// allocate its own.
    pub fn give_back_splice(&mut self, mut edit: Splice) {
        self.give_back(std::mem::take(&mut edit.changed));
        if edit.cut.capacity() + edit.added.capacity() > self.edit.cut.capacity() + self.edit.added.capacity() {
            edit.cut.clear();
            edit.added.clear();
            self.edit = edit;
        }
    }
}

/// A command range a patch replaces, and where its replacement starts in the builder's commands: indices as
/// `u32`s, half the room of `usize`s, in a list as long as the commands a restyle changes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edit {
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) from: u32,
}

impl Edit {
    #[inline]
    pub(crate) fn new(range: Range<usize>, from: usize) -> Edit {
        Edit {
            start: range.start as u32,
            end: range.end as u32,
            from: from as u32,
        }
    }
}

/// The lists [`patch`] fills: the edits it makes (the range of the list each replaces, and where its commands
/// start in the builder's), the texts it redraws, and the commands that changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct PatchWork {
    pub(crate) edits: Vec<Edit>,
    /// The texts to repaint, and whether each was laid out again.
    pub(crate) texts: Vec<(u32, bool)>,
    /// Glyph runs recolored in place: the command, and its new color.
    pub(crate) recolors: Vec<(usize, Color)>,
    pub(crate) changed: Vec<Range<usize>>,
    /// Animations to draw over what they drew, once nothing else can fail: the box, and the origin it draws from.
    pub(crate) lotties: Vec<(usize, (f32, f32))>,
    /// A bit per command, marking those that changed, to merge many changes in order without sorting them.
    pub(crate) marks: Vec<u64>,
    /// The builder's list of what a text drew from, kept between builds.
    pub(crate) text_runs: Vec<TextRun>,
    /// The list of changed commands the next patch or scroll hands out, given back with
    /// [`PaintIndex::give_back`].
    pub(crate) spare: Vec<Range<usize>>,
    /// The scrollbars a scroll draws, before they replace those in the list.
    pub(crate) bars: Vec<Cmd>,
}

/// One thing a text drew from (see `PaintIndex::text_runs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TextRun {
    /// An inline element over some of its text, which draws a background or border behind it when decorated.
    Span(NodeId),
    /// A glyph run, in the style of `node` (the text's run style `style`), and whether it was drawn (then it's
    /// the text's next `Glyphs`).
    Glyphs { node: NodeId, drawn: bool, style: u32 },
    /// Lines of the text end in an ellipsis, so it's drawn again rather than recolored or moved.
    Cut,
}

/// Where a line of text overflowing a container that asks for an ellipsis is cut: its glyphs from `glyph` on
/// aren't drawn, and the ellipsis is, from `x` on the baseline at `y` (in the paragraph, aligned), shaped in the
/// font, size and style of the glyph that crossed the edge.
#[derive(Clone, Debug)]
pub(crate) struct Cut {
    pub(crate) line: usize,
    pub(crate) glyph: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) style: u32,
    pub(crate) ellipsis: Arc<Paragraph>,
}

impl Cut {
    /// Whether glyph `g` of line `line` is cut, by any of `cuts`.
    pub(crate) fn hides(cuts: &[Cut], line: usize, g: usize) -> bool {
        cuts.iter().any(|c| c.line == line && g >= c.glyph)
    }

    /// The ellipsis's glyphs, placed in the paragraph.
    pub(crate) fn glyphs(&self) -> impl Iterator<Item = GlyphPos> + '_ {
        let base = self.ellipsis.lines.first().map_or(0.0, |l| l.baseline);
        self.ellipsis.glyphs.iter().map(move |e| GlyphPos {
            glyph: e.glyph,
            x: self.x + e.x,
            y: self.y + e.y - base,
        })
    }
}

/// What ends a cut line.
pub(crate) const ELLIPSIS: &str = "\u{2026}";

/// What a text's glyph runs are made from, besides its styles and where it is: its paragraph (by
/// [`Paragraph::id`]) and how its lines are aligned. Text with the same key draws the same glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextKey {
    pub(crate) paragraph: u64,
    pub(crate) align: TextAlign,
    /// The width the lines are aligned in, as bits; 0 for start-aligned text, which doesn't move.
    pub(crate) width: u32,
}

/// The key of no text.
pub(crate) const NO_KEY: TextKey = TextKey {
    paragraph: 0,
    align: TextAlign::Start,
    width: 0,
};

impl TextKey {
    /// Whether `a` and `b` have the same paragraph and key, without reading the paragraph: `a` may be in a
    /// layout that [lent](Held::Lent) it on.
    #[inline]
    pub(crate) fn same(a: &TextLayout, b: &TextLayout) -> bool {
        let width = |t: &TextLayout| {
            if t.align == TextAlign::Start {
                0
            } else {
                t.align_width.to_bits()
            }
        };
        Held::ptr_eq(&a.paragraph, &b.paragraph) && a.align == b.align && width(a) == width(b)
    }

    pub(crate) fn of(t: &TextLayout) -> TextKey {
        TextKey {
            paragraph: t.paragraph.id,
            align: t.align,
            width: if t.align == TextAlign::Start {
                0
            } else {
                t.align_width.to_bits()
            },
        }
    }
}

/// The list a rebuild replaces and where its texts' commands are (see [`PaintIndex`]), to move them from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Prev {
    /// The scroll containers' windows and units, and whether their reaches hold for this build.
    pub(crate) windows: Vec<Window>,
    pub(crate) units: Vec<Unit>,
    pub(crate) reaches_hold: bool,
    pub(crate) cmds: Vec<Cmd>,
    pub(crate) glyphs: Vec<GlyphPos>,
    pub(crate) texts: Vec<Range<u32>>,
    pub(crate) run_ranges: Vec<Range<u32>>,
    pub(crate) text_runs: Vec<TextRun>,
    pub(crate) keys: Vec<TextKey>,
    /// The texts the build that wrote `texts`, `run_ranges` and `keys` wrote: those not at their defaults.
    pub(crate) drawn_texts: Vec<u32>,
}

/// A text's place in `PaintIndex::run_ranges` once a patch changed how many runs it has: recolored from its layout.
pub(crate) const STALE_RUNS: Range<u32> = u32::MAX..u32::MAX;

/// Where one box's commands are in the list. Every rebuild writes one per box, so it's kept small: positions are
/// `u32`, [`NO_CMD`] where the box has no such command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoxCmds {
    /// Whether the box was painted at all (it isn't at `opacity: 0`).
    pub(crate) painted: bool,
    /// Its `PushTransform`, when it has a transform.
    pub(crate) transform: u32,
    /// Its `PushLayer`, when its opacity made one.
    pub(crate) layer: u32,
    /// The clip its `clip-path` makes.
    pub(crate) clip_path: u32,
    /// Its `PushFilter`, when it has a filter.
    pub(crate) filter: u32,
    /// Its `PushClip`, when its overflow clips.
    pub(crate) clip: u32,
    /// The `PushTransform` its content is scrolled through, when it's a scroll container.
    pub(crate) scroll: u32,
    /// Where a scroll container's scrollbars start, right before its `PopClip` (see [`scrollbar_cmds`]).
    pub(crate) bars: u32,
    /// Its mask's commands, from the clip to its region through `MaskContent`, starting at [`NO_CMD`] without one.
    pub(crate) mask: Span,
    /// Its shadows, background and border.
    pub(crate) decor: Span,
    /// An svg's or a lottie's drawing, inside its clip.
    pub(crate) content: Span,
    /// Its outline, after its children and outside its clip.
    pub(crate) outline: Span,
    /// The `PushTransform` its group opens, when it's one (see [`groups`]): what it draws, and what's under it, is
    /// in the group's coordinates.
    pub(crate) group: u32,
    /// The box of the group it's in, or [`NO_CMD`]: its transform, or what it draws when it's no group, is in
    /// that one's coordinates.
    pub(crate) space: u32,
    /// Whether it opens nothing and draws nothing however it's laid out ([`Builder::draws_nothing`]), as a
    /// paragraph in a card doesn't: moving it or resizing it changes no command.
    pub(crate) inert: bool,
    /// Whether its element is of a kind that draws in its content box, an svg or a canvas
    /// ([`Builder::draws_by_kind`]), kept so a restyle needn't look at the element again.
    pub(crate) by_kind: bool,
}

/// A box without one of the commands [`BoxCmds`] keeps the place of.
pub(crate) const NO_CMD: u32 = u32::MAX;

/// No mask, in [`BoxCmds::mask`].
pub(crate) const NO_SPAN: Span = Span {
    start: NO_CMD,
    end: NO_CMD,
};

/// A text's commands' place in the list, from where [`PaintIndex::texts`] keeps it.
#[inline]
pub(crate) fn wide(r: &Range<u32>) -> Range<usize> {
    r.start as usize..r.end as usize
}

/// [`wide`]'s inverse, for a range of the list's commands (which never number past `u32`).
#[inline]
pub(crate) fn narrow(r: Range<usize>) -> Range<u32> {
    r.start as u32..r.end as u32
}

impl PaintIndex {
    /// Text `t`'s commands' place in the list, if the index has it.
    #[inline]
    pub(crate) fn text_cmds(&self, t: usize) -> Option<Range<usize>> {
        self.texts.get(t).map(wide)
    }
}

impl BoxCmds {
    /// Whether it opens anything: a transform, a layer, a clip, a mask, a scroll container's transform or a
    /// group's.
    pub(crate) fn opens(&self) -> bool {
        [
            self.transform,
            self.layer,
            self.clip_path,
            self.filter,
            self.clip,
            self.scroll,
            self.group,
        ]
        .iter()
        .any(|&c| c != NO_CMD)
            || self.mask.start != NO_CMD
    }
}

impl Default for BoxCmds {
    fn default() -> Self {
        BoxCmds {
            painted: false,
            transform: NO_CMD,
            layer: NO_CMD,
            clip_path: NO_CMD,
            filter: NO_CMD,
            clip: NO_CMD,
            scroll: NO_CMD,
            bars: NO_CMD,
            mask: NO_SPAN,
            decor: Span::default(),
            content: Span::default(),
            outline: Span::default(),
            group: NO_CMD,
            inert: false,
            by_kind: false,
            space: NO_CMD,
        }
    }
}

impl BoxCmds {
    pub(crate) fn transform(&self) -> Option<usize> {
        some_cmd(self.transform)
    }

    pub(crate) fn layer(&self) -> Option<usize> {
        some_cmd(self.layer)
    }

    pub(crate) fn clip_path(&self) -> Option<usize> {
        some_cmd(self.clip_path)
    }

    pub(crate) fn filter(&self) -> Option<usize> {
        some_cmd(self.filter)
    }

    pub(crate) fn clip(&self) -> Option<usize> {
        some_cmd(self.clip)
    }

    pub(crate) fn scroll(&self) -> Option<usize> {
        some_cmd(self.scroll)
    }

    pub(crate) fn bars(&self) -> Option<usize> {
        some_cmd(self.bars)
    }

    pub(crate) fn mask(&self) -> Option<Range<usize>> {
        (self.mask.start != NO_CMD).then(|| self.mask.range())
    }

    pub(crate) fn group(&self) -> Option<usize> {
        some_cmd(self.group)
    }
}

/// Whether a box, styled `style`, draws what's under it in coordinates of its own, moved to its place by a
/// translation (see [`group_origin`]): one that holds more than a single item, opening no transform, layer,
/// clip or mask, and not scrolled. When the box moves, its group's transform is all that changes in what it
/// holds: a resize that moves every card in a grid rewrites each card's transform and border, not its text.
pub(crate) fn groups(layout: &LayoutResult, b: &BoxLayout, style: &ComputedStyle) -> bool {
    layout.children(b).len() >= 2 && !style.clips() && !scrolls(style)
}

/// The origin of the group last asked about, kept for the boxes after it in the same one.
#[derive(Clone, Copy)]
pub(crate) struct Origins {
    pub(crate) group: u32,
    pub(crate) origin: (f32, f32),
}

impl Default for Origins {
    fn default() -> Origins {
        Origins {
            group: NO_CMD,
            origin: (0.0, 0.0),
        }
    }
}

impl Origins {
    /// [`PaintIndex::origin`] for box `g`, from the last when it's the same box.
    #[inline]
    pub(crate) fn of(&mut self, layout: &LayoutResult, g: u32) -> (f32, f32) {
        if g != self.group {
            (self.group, self.origin) = (g, PaintIndex::origin(layout, g));
        }
        self.origin
    }
}

/// Where the coordinates of box `rect`'s group start: its corner, down to whole pixels, so that the group's
/// translation is by whole pixels and what's in it lands on the pixels it would without one.
#[inline]
pub(crate) fn group_origin(rect: Rect) -> (f32, f32) {
    (floor_px(rect.x), floor_px(rect.y))
}

/// `x` rounded down, inline: on baseline x86-64, `f32::floor` is a call into libc. One of 2^23 or more is whole
/// already.
#[inline]
pub(crate) fn floor_px(x: f32) -> f32 {
    if x.abs() >= 8_388_608.0 || x.is_nan() {
        return x;
    }
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

/// The transform of a group at `origin` inside coordinates that start at `outer`.
#[inline]
pub(crate) fn group_transform(origin: (f32, f32), outer: (f32, f32)) -> Cmd {
    Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, origin.0 - outer.0, origin.1 - outer.1])
}

/// A place in the list kept by [`BoxCmds`], `None` at [`NO_CMD`].
#[inline]
pub(crate) fn some_cmd(at: u32) -> Option<usize> {
    (at != NO_CMD).then_some(at as usize)
}

/// A place in the list as [`BoxCmds`] keeps it, when there's a command there, or [`NO_CMD`].
#[inline]
pub(crate) fn cmd_at(at: Option<usize>) -> u32 {
    at.map_or(NO_CMD, cmd_index)
}

/// A place in the list as a `u32`. A list of four billion commands (over half a terabyte) can't be built.
#[inline]
pub(crate) fn cmd_index(at: usize) -> u32 {
    u32::try_from(at)
        .ok()
        .filter(|&a| a != NO_CMD)
        .expect("a display list has fewer than 4294967295 commands")
}

/// A range of commands, as [`BoxCmds`] keeps it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Span {
    pub(crate) start: u32,
    pub(crate) end: u32,
}

impl Span {
    #[inline]
    pub(crate) fn new(r: Range<usize>) -> Span {
        Span {
            start: cmd_index(r.start),
            end: cmd_index(r.end),
        }
    }

    #[inline]
    pub(crate) fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    #[inline]
    pub(crate) fn len(self) -> usize {
        (self.end - self.start) as usize
    }
}
