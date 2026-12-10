//! Reading the layout out into items, in paint order, and reading it again after an update.

use super::*;

/// Reads the computed sprig-flow tree back out into page coordinates.
pub(crate) struct Walk<'a> {
    pub(crate) boxes: &'a Boxes,
    pub(crate) leaves: &'a mut [Leaf],
    pub(crate) engine: &'a mut TextEngine,
    pub(crate) styles: &'a Styles,
    pub(crate) out: &'a mut LayoutResult,
    /// In-flow and positioned children of the boxes being read, innermost last.
    pub(crate) flow: &'a mut Vec<Item>,
    pub(crate) positioned: &'a mut Vec<Item>,
    /// Boxes with a `z-index`, on their way up to the stacking context they're drawn in.
    pub(crate) lifted: &'a mut Vec<Lift>,
    /// The lowest margin edge seen, for automatic page heights.
    pub(crate) bottom: f32,
    /// The lowest margin edge of what [`Walk::reread`] checked, as it was.
    pub(crate) was: f32,
    /// How deep the boxes being read are (the root element's at 0), and whether a box they're in clips them, so
    /// that they don't reach the page's bottom (see [`clips_page`]).
    pub(crate) depth: u32,
    pub(crate) clipped: bool,
    /// Where the next text read out goes in the result's texts. A whole readout writes over the last one's,
    /// which it keeps until the end (see [`Walk::text`]).
    pub(crate) texts: usize,
    /// The texts of the layout the last pass made, for a whole readout to take those that stay the same from
    /// (see [`Walk::text`]); empty otherwise.
    pub(crate) last: &'a mut [TextLayout],
}

/// A box with a `z-index` on its way up to the stacking context it's drawn in (see [`Walk::collect`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lift {
    pub(crate) z: i32,
    pub(crate) item: Item,
}

/// Whether a box with style `s` keeps the boxes with a `z-index` inside it, rather than letting them up to be
/// drawn with its siblings: it's a stacking context (it has a `z-index` itself, `z`, or is drawn through a layer, a
/// transform, a clip path, a mask or an effect, or is fixed), or it clips them. A clip stopping them is Sprig's
/// own: in CSS a box above a scroll container's later siblings is still clipped by it, so it's kept inside.
pub(crate) fn keeps_lifted(s: &ComputedStyle, z: bool) -> bool {
    z || s.position == Position::Fixed || s.contain.paint || s.contain.layout || s.clips() || stacks(s)
}

/// An outermost box [`Layouter::reread`] reads again: where the box holding it is, how deep it is, and whether a
/// box it's in clips it (see [`Walk`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Top {
    pub(crate) node: sprig_flow::NodeId,
    pub(crate) origin: (f32, f32),
    pub(crate) depth: u32,
    pub(crate) clipped: bool,
}

/// Whether element `dom`, `depth` boxes deep, keeps what's in it from reaching an automatic page's bottom: it
/// clips its overflow, as a scroll container does (a box that clips one way scrolls the other), or by paint
/// containment. The root element and its body, at depth 0 and 1, don't: their overflow is the viewport's.
pub(crate) fn clips_page(styles: &Styles, dom: NodeId, depth: u32) -> bool {
    depth >= 2 && styles.get(dom).is_some_and(ComputedStyle::clips)
}

impl Walk<'_> {
    /// Takes `y` as a bottom the page reaches, unless a box clips it.
    pub(crate) fn reach(&mut self, y: f32) {
        if !self.clipped {
            self.bottom = self.bottom.max(y);
        }
    }

    /// Enters element `dom`'s box, at the current depth: returns the depth and clipping to go back to.
    pub(crate) fn enter(&mut self, dom: NodeId) -> (u32, bool) {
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
    pub(crate) fn collect(&mut self, node: sprig_flow::NodeId, origin: (f32, f32), keeps: bool) -> Range<u32> {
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
                    let index = self.text(i as usize, rect, false, None);
                    self.flow.push(Item::Text(index));
                    // Its inline boxes, over it, are the block's it's in.
                    if !boxes.kids_of(child).is_empty() {
                        let r = self.collect(child, (rect.x, rect.y), false);
                        for k in r.clone() {
                            let item = self.out.items[k as usize];
                            self.flow.push(item);
                        }
                        self.out.items.truncate(r.start as usize);
                    }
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
                        let leaf = leaf as usize;
                        // The text fills the content box's width, as an anonymous block child would, and is as
                        // tall as its lines.
                        let content = rect.inset(border).inset(padding);
                        let text = match self.leaves[leaf].place {
                            None => self.text(leaf, content, true, None),
                            Some(place) => self.flex_text(leaf, content, place, None),
                        };
                        if boxes.kids_of(child).is_empty() {
                            let at = self.out.items.len() as u32;
                            self.out.items.push(Item::Text(text));
                            at..at + 1
                        } else {
                            // The text, then its inline boxes over it.
                            let keeps = style.is_some_and(|s| keeps_lifted(s, z.is_some()));
                            let r = self.collect(child, (rect.x, rect.y), keeps);
                            self.out.items.insert(r.start as usize, Item::Text(text));
                            r.start..r.end + 1
                        }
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
    pub(crate) fn reread(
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
                let i = i as usize;
                let Some((index, _)) = self.leaves[i].walked.get() else {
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
                    && boxes
                        .kids_of(node)
                        .iter()
                        .all(|&k| self.reread(k, (rect.x, rect.y), check, moved, texts))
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
                    let leaf = leaf as usize;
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
                    }) && boxes
                        .kids_of(node)
                        .iter()
                        .all(|&k| self.reread(k, (rect.x, rect.y), check, moved, texts))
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
    pub(crate) fn retext_at(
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
    pub(crate) fn flex_text(&mut self, i: usize, c: Rect, place: Place, at: Option<usize>) -> usize {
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
                None => min_content_width(self.engine, &leaf.content, leaf.line_height, leaf.words),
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
        self.leaves[i].walked = Walked::NONE;
        index
    }

    /// Lays out leaf `i`'s text in `rect` and records it (at index `at` of the texts, or after them); with `fit`,
    /// the rect is as tall as the lines.
    pub(crate) fn text(&mut self, i: usize, mut rect: Rect, fit: bool, at: Option<usize>) -> usize {
        let leaf = &mut self.leaves[i];
        let index = at.unwrap_or(self.texts);
        if at.is_none() {
            self.texts += 1;
        }
        let was = std::mem::replace(&mut leaf.read, index as u32);
        leaf.walked = Walked::text(index as u32, rect);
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

/// Whether an element with style `s` is inline content: `display: inline` or an inline box (`inline-block`,
/// `inline-flex`, `inline-grid`), not floated and not absolutely positioned (floating or positioning makes a box
/// block-level whatever its display).
pub(crate) fn joins_runs(s: &ComputedStyle) -> bool {
    (s.display == Display::Inline || s.display.is_inline_box()) && s.float == Float::None && !s.position.out_of_flow()
}
