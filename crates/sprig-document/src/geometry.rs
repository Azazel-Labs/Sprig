//! Where elements are drawn, and where a point of the page is in an element's own box. Each goes through the
//! boxes the element is drawn in as painting and hit testing go through them: those that hold its box, which
//! for an out-of-flow box (a popup, `position: fixed`) aren't its parents in the tree.

use sprig_dom::NodeId;
use sprig_layout::{Item, LayoutResult, Rect};

use crate::Document;

impl Document {
    /// Where element `node` is drawn in the live frame, in page pixels: its border box, or for an inline
    /// element, what its text covers. The scroll containers it's drawn in move it; transforms don't (see
    /// [`Document::drawn_rect`]). `None` when it isn't rendered or there's no frame yet.
    pub fn element_rect(&self, node: NodeId) -> Option<Rect> {
        let (frame, _) = self.current.as_ref()?;
        let mut rect = self.laid_out_rect(node)?;
        for a in self.holders(&frame.layout, node).skip(1) {
            let (sx, sy) = self.media.scroll_offset(a);
            rect.x -= sx;
            rect.y -= sy;
        }
        Some(rect)
    }

    /// Where element `node` is drawn in the live frame, in page pixels, moved by the scroll containers it's drawn
    /// in and by the transforms it's drawn through, its own and those of the boxes holding it (a host's
    /// translates, running transitions): the box around its corners. A window placed with a translate has its
    /// fields here. A fixed box in it isn't moved by it, as it isn't drawn in it: the window's translate, unlike
    /// a CSS transform, doesn't hold fixed boxes.
    pub fn drawn_rect(&self, node: NodeId) -> Option<Rect> {
        let rect = self.laid_out_rect(node)?;
        let (frame, _) = self.current.as_ref()?;
        let viewport = (frame.viewport.width, frame.viewport.height);
        let mut corners = [
            [rect.x, rect.y],
            [rect.right(), rect.y],
            [rect.x, rect.bottom()],
            [rect.right(), rect.bottom()],
        ];
        // From the element out, as hit testing goes in: each box's transform maps its own coordinates to its
        // holder's content, which its holder's scroll moves.
        for a in self.holders(&frame.layout, node) {
            if a != node {
                let (sx, sy) = self.media.scroll_offset(a);
                for c in &mut corners {
                    c[0] -= sx;
                    c[1] -= sy;
                }
            }
            let (Some(b), Some(style)) = (frame.layout.box_of(a), frame.styles.get(a)) else {
                continue;
            };
            let ctx = style.length_ctx(frame.styles.root, viewport);
            if let Some(t) = sprig_paint::transform_now(style, b.rect, &ctx, &self.media, a) {
                for c in &mut corners {
                    *c = sprig_paint::vector::apply(&t, *c);
                }
            }
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for [x, y] in corners {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Where page point (`x`, `y`) is in element `node`'s box: pixels right and down from its border box's
    /// top-left corner, in the element's own pixels as it's laid out (a box a transform draws twice its size
    /// still measures its own width). The point is taken back through everything the element is drawn
    /// through, as hit testing takes it: the scroll containers it's in, transforms, the translates a host set
    /// (a dragged window), and a fixed box's place. What a press or a drag ([`crate::EventKind::Press`],
    /// [`crate::EventKind::Drag`]) means to the element it's on, with no page, layout or screen coordinates to
    /// mix up. `None` when it isn't rendered, there's no frame yet, or a transform flattens the point away.
    pub fn point_in(&self, node: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let rect = self.laid_out_rect(node)?;
        let (px, py) = self.to_laid_out(node, x, y)?;
        Some((px - rect.x, py - rect.y))
    }

    /// How far across element `node`'s box page point (`x`, `y`) is, `(across, down)`: each 0 at its border
    /// box's left or top edge and 1 at its right or bottom edge, held to that range, so a drag past an edge
    /// stays at it. [`Document::point_in`] over the box's size: the same wherever the element is moved,
    /// scrolled, scaled or turned to. What a slider's track or a color picker's square sets from a press or a
    /// drag on it. An axis the box has no size on is 0. `None` as for [`Document::point_in`].
    pub fn fraction_in(&self, node: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let rect = self.laid_out_rect(node)?;
        let (px, py) = self.to_laid_out(node, x, y)?;
        let share = |p: f32, start: f32, len: f32| {
            if len > 0.0 {
                ((p - start) / len).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Some((share(px, rect.x, rect.w), share(py, rect.y, rect.h)))
    }

    /// Page point (`x`, `y`) in the coordinates `node`'s box is laid out in, before scrolling and transforms: the
    /// point taken back through the transforms `node` is drawn through, its own and those of the boxes holding
    /// it, and their scrolls, as hit testing takes it. `None` when there's no frame, or a transform flattens the
    /// point away.
    fn to_laid_out(&self, node: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let (frame, _) = self.current.as_ref()?;
        let viewport = (frame.viewport.width, frame.viewport.height);
        let chain: Vec<NodeId> = self.holders(&frame.layout, node).collect();
        let mut p = [x, y];
        // From the outside in, undoing what drawn_rect does from the inside out.
        for &a in chain.iter().rev() {
            if let (Some(b), Some(style)) = (frame.layout.box_of(a), frame.styles.get(a)) {
                let ctx = style.length_ctx(frame.styles.root, viewport);
                if let Some(t) = sprig_paint::transform_now(style, b.rect, &ctx, &self.media, a) {
                    p = sprig_paint::vector::apply(&sprig_paint::vector::invert(&t)?, p);
                }
            }
            if a != node {
                let (sx, sy) = self.media.scroll_offset(a);
                p[0] += sx;
                p[1] += sy;
            }
        }
        Some((p[0], p[1]))
    }

    /// `node`, then the elements whose boxes hold it, from the innermost out: what it's drawn and hit in.
    fn holders<'a>(&'a self, layout: &'a LayoutResult, node: NodeId) -> impl Iterator<Item = NodeId> + 'a {
        std::iter::successors(Some(node), move |&n| self.holder(layout, n))
    }

    /// The element whose box holds `node`'s as painting and hit testing find it: the nearest up the tree whose
    /// box has it among its children. That's its containing block for an out-of-flow box (the page's root for a
    /// fixed box, unless a transform or a filter holds it) and its stacking context for one with a `z-index`.
    /// For an element with no box (an inline element), the nearest with one, which draws its text. `None` at
    /// the top.
    fn holder(&self, layout: &LayoutResult, node: NodeId) -> Option<NodeId> {
        let own = layout.box_index(node).map(Item::Box);
        self.tree.ancestors(node).find(|&a| {
            layout
                .box_of(a)
                .is_some_and(|b| own.is_none_or(|i| layout.children(b).contains(&i)))
        })
    }

    /// Element `node`'s box (or its text's) as laid out, before scrolling and transforms.
    fn laid_out_rect(&self, node: NodeId) -> Option<Rect> {
        let (frame, _) = self.current.as_ref()?;
        let rect = match frame.layout.box_of(node) {
            Some(b) => b.rect,
            None => {
                let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
                let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
                for t in &frame.layout.texts {
                    let p = &t.paragraph;
                    for span in t.content.spans.iter().filter(|s| s.node == node) {
                        for line in &p.lines {
                            let shift = t.shift(line);
                            for g in &p.glyphs[line.glyphs.clone()] {
                                if span.range.contains(&(g.cluster as usize)) {
                                    x0 = x0.min(t.rect.x + g.x + shift);
                                    x1 = x1.max(t.rect.x + g.x + shift + g.advance);
                                    y0 = y0.min(t.rect.y + line.top);
                                    y1 = y1.max(t.rect.y + line.top + line.height);
                                }
                            }
                        }
                    }
                }
                if x0 > x1 {
                    return None;
                }
                Rect::new(x0, y0, x1 - x0, y1 - y0)
            }
        };
        Some(rect)
    }
}
