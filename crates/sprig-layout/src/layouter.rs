//! The layouter: laying out a document, updating it, and handing back what a frame no longer needs.

use super::*;

/// What the last pass made of a DOM node.
#[derive(Clone, Debug, Default)]
pub(crate) struct NodeInfo {
    /// The element's sprig-flow node, if it got a box.
    pub(crate) flow: Option<sprig_flow::NodeId>,
    /// The display it was laid out with: elements with boxes, and inline content.
    pub(crate) display: Option<Display>,
    /// Whether it was floated when laid out (a float is block-level whatever its display).
    pub(crate) floated: bool,
    /// The text leaf holding it, for inline content.
    pub(crate) leaf: Option<u32>,
    /// The leaves made while building its box: its own and its descendants'.
    pub(crate) leaves: Range<u32>,
    /// Whether its style made it a flex row that a lone text item is laid out as (see [`Place`]).
    pub(crate) flex_text: bool,
    /// Whether its sprig-flow style has had a length in viewport units, and it's in [`Built::viewport_boxes`].
    pub(crate) viewport: bool,
}

/// Layout that lasts between passes: the sprig-flow tree and text leaves of the last pass, updated in place when only
/// some styles or some text changed, so sprig-flow reuses what it measured of the rest.
#[derive(Default)]
pub struct Layouter {
    pub(crate) built: Option<Built>,
    /// Lays flex rows of text out as flex containers, as a reference for the tests.
    pub(crate) plain_flex: bool,
    /// Lays every grid out with sprig-flow, as a reference for the tests.
    pub(crate) plain_grid: bool,
    /// A result done with, whose buffers the next pass fills (see [`Layouter::recycle`]).
    pub(crate) spare: Option<LayoutResult>,
    /// Item stacks for reading a pass out: in-flow and positioned children of the boxes being read.
    pub(crate) flow: Vec<Item>,
    pub(crate) positioned: Vec<Item>,
    pub(crate) lifted: Vec<Lift>,
    /// How many passes it has made.
    pub(crate) pass: u64,
    /// The texts an update lays out again in place: leaf, index in the texts, and its new layout.
    pub(crate) retexts: Vec<(u32, u32, Arc<Paragraph>, sprig_text::TextAlign)>,
    /// Kept for [`Built::lane`].
    pub(crate) lane: Lane,
    /// The boxes an update reads out again in place, and the outermost of them, with where the boxes holding
    /// them are (see [`Layouter::reread`]).
    pub(crate) rereads: Vec<sprig_flow::NodeId>,
    pub(crate) reread_tops: Vec<Top>,
    /// The elements holding one of them.
    pub(crate) held: Vec<NodeId>,
    /// What it splits work across threads with.
    pub(crate) jobs: Pool,
    /// Whether [`Layouter::splice`] changed the tree's shape since the last pass, so the next update lays it out
    /// whole.
    pub(crate) spliced: bool,
    /// How many times it built the tree from scratch.
    pub(crate) builds: usize,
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
pub(crate) struct Lane {
    pub(crate) texts: Vec<LaneText>,
    pub(crate) stale: Arc<InlineText>,
    pub(crate) left: Vec<(u32, u32)>,
    /// The boxes its texts' contents were in before they were shared again, and the shared ones they were in
    /// before they were their own, to hold them the next time (see [`Held::own`]). The boxes are what's kept:
    /// each goes into a [`Held::Own`] as it is.
    #[allow(clippy::vec_box)]
    pub(crate) boxes: Vec<Box<InlineText>>,
    pub(crate) arcs: Vec<Arc<InlineText>>,
    /// Has the threads' workers leave every text to the engine, as the tests have it.
    #[cfg(test)]
    pub(crate) declined: bool,
    /// How many texts the workers left to the engine.
    #[cfg(test)]
    pub(crate) retried: usize,
    /// The texts the lane took last, in the order they came, when nothing has been done since: each one's
    /// [`LaneText::place`] holds. Taking the same again, the lane finds nothing again, and leaves the leaves and
    /// boxes as they are (as taking them left them). Anything else done empties it (see [`Layouter::settle`]).
    pub(crate) plan: Vec<NodeId>,
    /// How many texts it took with the plan.
    #[cfg(test)]
    pub(crate) planned: usize,
}

/// A changed text in [`Lane`].
#[derive(Default)]
pub(crate) struct LaneText {
    pub(crate) paragraph: Paragraph,
    pub(crate) at: Laned,
    /// Where it goes, found when it was laid out.
    pub(crate) place: Option<LanePlace>,
}

/// Where a changed text in [`Lane`] goes, and what it's laid out with and in: each as [`Built::lane_place`]
/// found it.
pub(crate) struct LanePlace {
    /// Its leaf, and its index in the texts.
    pub(crate) l: u32,
    pub(crate) index: u32,
    /// Its one run, to give its new characters.
    pub(crate) run: TextRun,
    pub(crate) line_height: f32,
    pub(crate) wrap: bool,
    /// What it lays out within, and the width it was laid out in and its height.
    pub(crate) envelope: boxes::Envelope,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// What [`Built::lane_text`] made of a changed text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Laned {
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
pub(crate) const LANE_RUN: usize = 2048;
#[cfg(test)]
pub(crate) const LANE_RUN: usize = 128;

pub(crate) struct Built {
    pub(crate) boxes: Boxes,
    pub(crate) doc: sprig_flow::NodeId,
    pub(crate) leaves: Vec<Leaf>,
    /// Leaf contents that were replaced, oldest first, to fill again once the layouts that shared them are gone
    /// (by the next pass).
    pub(crate) spare: VecDeque<Arc<InlineText>>,
    /// By DOM node index.
    pub(crate) info: Vec<NodeInfo>,
    pub(crate) viewport: Viewport,
    pub(crate) root: Root,
    pub(crate) plain_flex: bool,
    /// The leaves an update takes in, kept for the next.
    pub(crate) dirty: Vec<u32>,
    /// Kept for [`Built::neutral`].
    pub(crate) replay: Replay,
    /// Whether the last update changed more than texts that move nothing.
    pub(crate) moved: bool,
    /// Whether the last update changed an element's style or the viewport, not only texts.
    pub(crate) restyled: bool,
    /// Elements whose sprig-flow styles have had lengths in viewport units, which are pixels there, for a resize to
    /// work out again.
    pub(crate) viewport_boxes: Vec<NodeId>,
    /// The buffers an update gathers leaves' new text in, kept for the next.
    pub(crate) inline: InlineBuilder,
    /// How many boxes and leaves [`Built::splice`] left behind: nothing reaches them, and they're let go of when
    /// the tree is built again, once they're as many as half its boxes.
    pub(crate) dead: usize,
    /// A spliced element's children, and the elements to splice, outermost first, kept for the next splice.
    pub(crate) splice_kids: Vec<sprig_flow::NodeId>,
    pub(crate) splice_parents: Vec<(usize, NodeId)>,
    /// The children of the boxes a splice builds, as it builds them, kept for the next.
    pub(crate) splice_built: Vec<sprig_flow::NodeId>,
    /// The content the leaves a splice let go of hold: one, shared, so letting go of a leaf allocates nothing.
    pub(crate) empty: Arc<InlineText>,
    /// How many leaves took new content without moving anything, and how many of them by their envelope.
    #[cfg(test)]
    pub(crate) kept: usize,
    #[cfg(test)]
    pub(crate) enveloped: usize,
    /// How many leaves took new text without reading their run again (see [`Builder::retexted`]).
    #[cfg(test)]
    pub(crate) retexted: usize,
    /// How many of them [`Built::lane`] took.
    #[cfg(test)]
    pub(crate) laned: usize,
}

/// What [`Built::neutral`] works in: a leaf's new answers, and the grids whose columns it has looked at, with
/// what [`shared_column`] made of them.
#[derive(Default)]
pub(crate) struct Replay {
    pub(crate) answers: Vec<sprig_flow::LayoutOutput>,
    pub(crate) grids: Vec<(sprig_flow::NodeId, Option<f32>)>,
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
    pub(crate) fn settle(&mut self, last: Option<&mut LayoutResult>) -> bool {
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
    pub(crate) fn reread(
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
    pub(crate) fn pass(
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
    pub(crate) fn retext(&mut self, engine: &mut TextEngine, last: &mut LayoutResult, texts: &mut Vec<usize>) -> bool {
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

pub(crate) fn doc_style(viewport: Viewport) -> sprig_flow::Style {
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
