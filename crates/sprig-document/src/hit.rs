//! Hit testing, scrolling, and offsets set from code.

use super::*;

impl Document {
    /// The topmost element at a point of the live frame, in page pixels; `None` outside every box, or when
    /// there's no frame yet. Over text, it's the innermost inline element the glyph there is in (a link, a
    /// `span`). Elements with `pointer-events: none` or that aren't visible are passed over. A transformed
    /// element is hit where it's drawn.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_without(x, y, None)
    }

    /// [`Document::hit_test`] as if `skip`, and everything in it, weren't there: what's under an element being
    /// dragged.
    pub(crate) fn hit_test_without(&self, x: f32, y: f32, skip: Option<NodeId>) -> Option<NodeId> {
        let (frame, _) = self.current.as_ref()?;
        /// The innermost inline element of text `t` whose glyph is at the point.
        fn inline_at(frame: &Frame, t: usize, x: f32, y: f32) -> Option<NodeId> {
            let t = &frame.layout.texts[t];
            let spans = &t.content.spans;
            if spans.is_empty() {
                return None;
            }
            let p = &t.paragraph;
            let (x, y) = (x - t.rect.x, y - t.rect.y);
            let line = p.lines.iter().find(|l| y >= l.top && y < l.top + l.height)?;
            let shift = t.shift(line);
            let g = p.glyphs[line.glyphs.clone()]
                .iter()
                .find(|g| x >= g.x + shift && x < g.x + shift + g.advance)?;
            let at = g.cluster as usize;
            spans
                .iter()
                .rev()
                .filter(|s| s.range.contains(&at))
                .min_by_key(|s| s.range.len())
                .map(|s| s.node)
                .filter(|&n| {
                    frame
                        .styles
                        .get(n)
                        .is_some_and(|s| s.pointer_events != PointerEvents::None && s.visibility == Visibility::Visible)
                })
        }
        fn search(
            frame: &Frame,
            media: &Media,
            items: &[Item],
            x: f32,
            y: f32,
            skip: Option<NodeId>,
        ) -> Option<NodeId> {
            let viewport = (frame.viewport.width, frame.viewport.height);
            for &item in items.iter().rev() {
                let i = match item {
                    Item::Box(i) => i,
                    Item::Text(t) => match inline_at(frame, t, x, y) {
                        Some(n) => return Some(n),
                        None => continue,
                    },
                };
                let b = &frame.layout.boxes[i];
                if Some(b.node) == skip {
                    continue;
                }
                let style = frame.styles.get(b.node);
                // The point in the box's own coordinates.
                let (mut x, mut y) = (x, y);
                if let Some(t) = style.and_then(|s| {
                    let ctx = s.length_ctx(frame.styles.root, viewport);
                    sprig_paint::transform_now(s, b.rect, &ctx, media, b.node)
                }) {
                    // A transform that flattens it leaves nothing to hit.
                    let Some(inv) = sprig_paint::vector::invert(&t) else {
                        continue;
                    };
                    [x, y] = sprig_paint::vector::apply(&inv, [x, y]);
                }
                // What its overflow clips is hit only inside its padding box, and a scroll container's content
                // where it's scrolled to.
                let clips = style.is_some_and(ComputedStyle::clips);
                if !clips || b.padding_box().contains(x, y) {
                    let (sx, sy) = media.scroll_offset(b.node);
                    if let Some(n) = search(frame, media, frame.layout.children(b), x + sx, y + sy, skip) {
                        return Some(n);
                    }
                }
                let Some(style) = style else {
                    continue;
                };
                if b.rect.contains(x, y)
                    && style.pointer_events != PointerEvents::None
                    && style.visibility == Visibility::Visible
                {
                    return Some(b.node);
                }
            }
            None
        }
        // A generated box is hit as its element.
        search(frame, &self.media, frame.layout.root(), x, y, skip).map(|n| self.tree.outside_generated(n))
    }

    /// How far scroll container `node` is scrolled, `(x, y)`: how far its content is moved left and up.
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.media.scroll_offset(node)
    }

    /// How far scroll container `node` can scroll in the live frame, `(x, y)`: how far its content reaches past
    /// its padding box, with its end padding, on each axis that scrolls. `None` when it isn't a scroll container
    /// (`overflow: scroll` or `auto`) in the live frame.
    pub fn scroll_range(&self, node: NodeId) -> Option<(f32, f32)> {
        let (frame, _) = self.current.as_ref()?;
        scroll_range_in(&frame.styles, &frame.layout, node)
    }

    /// [`Document::scroll_range`], kept until the next layout.
    pub(crate) fn kept_scroll_range(&mut self, node: NodeId) -> Option<(f32, f32)> {
        if let Some(&(_, r)) = self.scroll_ranges.iter().find(|(n, _)| *n == node) {
            return Some(r);
        }
        let r = self.scroll_range(node)?;
        self.scroll_ranges.push((node, r));
        Some(r)
    }

    /// Scrolls scroll container `node` to `offset`, kept within its range in the live frame. Returns whether
    /// it moved. The next update moves its content by rewriting one transform.
    pub fn scroll_to(&mut self, node: NodeId, offset: (f32, f32)) -> bool {
        let Some((w, h)) = self.kept_scroll_range(node) else {
            return false;
        };
        let to = (offset.0.clamp(0.0, w), offset.1.clamp(0.0, h));
        if to == self.media.scroll_offset(node) {
            return false;
        }
        if to == (0.0, 0.0) {
            self.media.scroll.remove(&node);
        } else {
            self.media.scroll.insert(node, to);
        }
        if !self.scrolled.contains(&node) {
            self.scrolled.push(node);
        }
        true
    }

    /// Moves element `node`'s box by `offset`, `(x, y)` in pixels, through a translate before its `transform`,
    /// as CSS's `translate` property does; `None` takes it away. Nothing is restyled or laid out: the next update
    /// repaints the box alone, and hit testing follows it. What places or animates many boxes every frame (a
    /// virtual list's rows, a dragged item) moves them this way. Returns whether it moved.
    pub fn set_translate(&mut self, node: NodeId, offset: Option<(f32, f32)>) -> bool {
        self.set_offset(node, offset.map(|(x, y)| Translate::px(x, y)))
    }

    /// Moves element `node`'s box as [`Document::set_translate`] does, by pixels and percentages of its own size
    /// ([`Translate`]): what CSS's `translate: 40% 0` would, without the style text, its parsing or a restyle. A
    /// slider's fill or a progress bar's moves this way each time its value changes. Returns whether it moved.
    pub fn set_offset(&mut self, node: NodeId, offset: Option<Translate>) -> bool {
        if self.tree.element(node).is_none() || self.media.translate.get(&node).copied() == offset {
            return false;
        }
        match offset {
            Some(o) => self.media.translate.insert(node, o),
            None => self.media.translate.remove(&node),
        };
        // Each node once: the list is sorted and deduplicated as the update takes it.
        self.translated.push(node);
        true
    }

    /// How far [`Document::set_translate`] moved element `node`, in pixels, if it did (not counting the
    /// percentages [`Document::set_offset`] can add: see [`Document::offset`]).
    pub fn translate(&self, node: NodeId) -> Option<(f32, f32)> {
        self.media.translate.get(&node).map(|t| (t.x, t.y))
    }

    /// How far [`Document::set_offset`] or [`Document::set_translate`] moved element `node`, if they did.
    pub fn offset(&self, node: NodeId) -> Option<Translate> {
        self.media.translate.get(&node).copied()
    }

    /// Scrolls scroll container `node` by `delta`, as [`Document::scroll_to`] does.
    pub fn scroll_by(&mut self, node: NodeId, delta: (f32, f32)) -> bool {
        let (x, y) = self.media.scroll_offset(node);
        self.scroll_to(node, (x + delta.0, y + delta.1))
    }

    /// The innermost scroll container at a point of the live frame that can scroll some way by `delta`: what a
    /// wheel there scrolls. `None` when none can, and the page scrolls instead.
    pub fn scroller_at(&mut self, x: f32, y: f32, delta: (f32, f32)) -> Option<NodeId> {
        let at = self.hit_test(x, y);
        self.scroller_from(at, delta)
    }

    /// The innermost scroll container from `node` out that can scroll some way by `delta`.
    pub(crate) fn scroller_from(&mut self, node: Option<NodeId>, delta: (f32, f32)) -> Option<NodeId> {
        let mut at = node;
        while let Some(n) = at {
            if let Some((w, h)) = self.kept_scroll_range(n) {
                let (sx, sy) = self.media.scroll_offset(n);
                let moves = |d: f32, s: f32, range: f32| (d < 0.0 && s > 0.0) || (d > 0.0 && s < range);
                if moves(delta.0, sx, w) || moves(delta.1, sy, h) {
                    return Some(n);
                }
            }
            at = self.tree.node(n).parent();
        }
        None
    }
}
