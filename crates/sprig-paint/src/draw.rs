//! Drawing boxes: their decoration, content, clips and children.

use super::*;

impl<'a> Builder<'a> {
    pub(crate) fn ctx(&self, style: &ComputedStyle) -> LengthCtx {
        style.length_ctx(self.styles.root, self.viewport)
    }

    /// Box `b` in the coordinates being drawn in.
    #[inline]
    pub(crate) fn local(&self, b: &BoxLayout) -> BoxLayout {
        let (x, y) = self.origin;
        BoxLayout {
            rect: Rect::new(b.rect.x - x, b.rect.y - y, b.rect.w, b.rect.h),
            ..b.clone()
        }
    }

    /// Where text `t` starts in the coordinates being drawn in.
    #[inline]
    pub(crate) fn text_at(&self, t: &TextLayout) -> (f32, f32) {
        (t.rect.x - self.origin.0, t.rect.y - self.origin.1)
    }

    pub(crate) fn item(&mut self, item: Item) {
        match item {
            Item::Box(i) => self.boxed(i),
            Item::Text(i) => self.text(i),
        }
    }

    pub(crate) fn boxed(&mut self, i: usize) {
        let layout = self.layout;
        let Some(style) = self.styles.get(layout.boxes[i].node) else {
            return;
        };
        let fades = self.media.fades(layout.boxes[i].node);
        if style.opacity <= 0.0 && !fades {
            return;
        }
        let outer = self.local(&layout.boxes[i]);
        let b = &outer;
        let transform = drawn_transform(style, b.rect, &self.ctx(style), self.media, b.node);
        let transform_at = self.cmds.len();
        if let Some(t) = transform {
            self.cmds.push(Cmd::PushTransform(t));
        }
        // Below full opacity, it multiplies the alpha of what it draws, unless it's isolated in a layer of its own.
        let layer = style.opacity < 1.0 || fades;
        let isolated = style.isolation == Isolation::Isolate;
        let layer_at = self.cmds.len();
        if layer {
            self.cmds.push(match isolated {
                true => Cmd::PushLayer { opacity: style.opacity },
                false => Cmd::PushOpacity { opacity: style.opacity },
            });
        }
        let clip_path_at = self.cmds.len();
        let clip_path = self.box_clip(b, style);
        let clipped = clip_path.is_some();
        self.cmds.extend(clip_path);
        let mask_at = self.cmds.len();
        let masked = self.box_mask(b, style);
        let mask = masked.then_some(mask_at..self.cmds.len());
        // A filter runs over what the box and what it holds draw, inside its clip path and mask.
        let filter_at = self.cmds.len();
        let filter = self.box_filter(style);
        let filtered = filter.is_some();
        self.cmds.extend(filter);
        // A group draws itself and what it holds in its own coordinates.
        let group = transform.is_none() && !layer && !clipped && !masked && !filtered && groups(layout, b, style);
        let (origin, space) = (self.origin, self.space);
        let group_at = self.cmds.len();
        let inner;
        let b = if group {
            let o = group_origin(layout.boxes[i].rect);
            self.cmds.push(group_transform(o, origin));
            (self.origin, self.space) = (o, i as u32);
            inner = self.local(&layout.boxes[i]);
            &inner
        } else {
            b
        };
        let start = self.cmds.len();
        let seamed = self.box_decor(b, style);
        let end = self.cmds.len();
        if let Some(index) = &mut self.index {
            if seamed {
                index.seamed.push(b.node);
            }
            index.box_units[i] = self.unit;
            index.drawn_boxes.push(i as u32);
            let flag = |on: bool, flag: u16| if on { flag } else { 0 };
            let flags = flag(transform.is_some(), BoxCmds::TRANSFORM)
                | flag(layer, BoxCmds::LAYER)
                | flag(clipped, BoxCmds::CLIP_PATH)
                | flag(masked, BoxCmds::MASK)
                | flag(filtered, BoxCmds::FILTER)
                | flag(group, BoxCmds::GROUP);
            let bc = BoxCmds::painted(flags, mask.as_ref().map_or(0, |m| m.len()), start..end, space);
            // Its places before its decor are found back from it.
            debug_assert_eq!(
                (
                    bc.transform(),
                    bc.layer(),
                    bc.clip_path(),
                    bc.mask(),
                    bc.filter(),
                    bc.group()
                ),
                (
                    transform.map(|_| transform_at),
                    layer.then_some(layer_at),
                    clipped.then_some(clip_path_at),
                    mask,
                    filtered.then_some(filter_at),
                    group.then_some(group_at)
                )
            );
            index.boxes[i] = bc;
        }
        let clip = style.clips();
        if clip {
            if let Some(index) = &mut self.index {
                let bc = &mut index.boxes[i];
                debug_assert_eq!(
                    bc.decor.end as usize,
                    self.cmds.len(),
                    "a box's clip is where its decor ends"
                );
                bc.set(BoxCmds::CLIP, true);
            }
            let shape = self.clip_shape(b, style);
            self.cmds.push(Cmd::PushClip(shape));
        }
        let content = self.cmds.len();
        self.content(b, style);
        if let Some(index) = &mut self.index {
            let bc = &mut index.boxes[i];
            debug_assert_eq!(
                bc.content().start as usize,
                content,
                "a box's content is after its decor and clip"
            );
            bc.content_end = cmd_index(self.cmds.len());
        }
        // A scroll container's children move through a transform of their own, even unscrolled, so scrolling
        // rewrites it alone.
        let scrolled = scrolls(style);
        if scrolled {
            if let Some(index) = &mut self.index {
                let bc = &mut index.boxes[i];
                debug_assert_eq!(
                    bc.content_end as usize,
                    self.cmds.len(),
                    "a box scrolls where its content ends"
                );
                bc.set(BoxCmds::SCROLL, true);
            }
            self.cmds.push(scroll_transform(self.media.scroll_offset(b.node)));
        }
        let layout = self.layout;
        // A scroll container that clips draws only the children that reach into its window: all of them are
        // units first, one after another, then those drawn are.
        let unit = self.unit;
        let children = layout.children(b);
        let first = match &mut self.index {
            Some(index) if scrolled && clip => {
                let rect = window_rect(layout, self.media, i);
                let first = index.units.len() as u32;
                index.windows.push(Window {
                    scroller: i as u32,
                    rect,
                    first,
                    count: children.len() as u32,
                    sorted: false,
                    span: (0, children.len() as u32),
                });
                Some((first, index.windows.len() as u32 - 1, rect))
            }
            _ => None,
        };
        if let Some((_, w, rect)) = first {
            self.units(i, children, w, rect);
        }
        // Only the children that may be drawn are looked at: those in a sorted window's span.
        let (from, to) = match (&first, &self.index) {
            (Some((_, w, _)), Some(index)) => index.windows[*w as usize].span,
            _ => (0, children.len() as u32),
        };
        let first = first.map(|(first, ..)| first);
        for (k, &child) in children.iter().enumerate().take(to as usize).skip(from as usize) {
            let start = self.cmds.len();
            if let (Some(first), Some(index)) = (first, &self.index) {
                let u = first + k as u32;
                if !index.units[u as usize].drawn {
                    continue;
                }
                self.unit = u;
            }
            self.item(child);
            if let (Some(_), Some(index)) = (first, &mut self.index) {
                index.units[self.unit as usize].cmds = Span::new(start..self.cmds.len());
            }
        }
        self.unit = unit;
        if scrolled {
            self.cmds.push(Cmd::PopTransform);
            if clip {
                if let Some(index) = &mut self.index {
                    index.boxes[i].bars = cmd_index(self.cmds.len());
                }
                let range = self.media.scroll_range.get(&b.node).copied().unwrap_or_default();
                let offset = self.media.scroll_offset(b.node);
                scrollbar_cmds(&mut self.cmds, b.padding_box(), offset, range, style);
            }
        }
        if clip {
            self.cmds.push(Cmd::PopClip);
        }
        let outline = self.cmds.len();
        self.box_outline(b, style);
        if self.index.is_some() {
            let by_kind = self.draws_by_kind(b.node);
            let draws_nothing = self.draws_nothing(b.node, style, by_kind);
            if let Some(index) = &mut self.index {
                let bc = &mut index.boxes[i];
                bc.outline = Span::new(outline..self.cmds.len());
                bc.set(BoxCmds::INERT, !bc.opens() && draws_nothing);
                bc.set(BoxCmds::BY_KIND, by_kind);
            }
        }
        if group {
            self.cmds.push(Cmd::PopTransform);
            (self.origin, self.space) = (origin, space);
        }
        if filtered {
            self.cmds.push(Cmd::PopFilter);
        }
        if masked {
            self.cmds.push(Cmd::PopMask);
            self.cmds.push(Cmd::PopClip);
        }
        if clipped {
            self.cmds.push(Cmd::PopClip);
        }
        if layer {
            self.cmds.push(if isolated { Cmd::PopLayer } else { Cmd::PopOpacity });
        }
        if transform.is_some() {
            self.cmds.push(Cmd::PopTransform);
        }
    }

    /// What a replaced element draws in its content box: an svg's shapes, or a lottie's animation.
    pub(crate) fn content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        self.svg_content(b, style);
        self.lottie_content(b, style);
        self.image_content(b, style);
    }

    /// An `img` element's image, sized and placed in its content box by `object-fit` and `object-position`, and
    /// clipped to it, rounded as the padding edge's corners continue inward.
    pub(crate) fn image_content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if self.media.images.is_empty() || style.visibility != Visibility::Visible {
            return;
        }
        let Some(sprite) = self.media.images.get(&b.node) else {
            return;
        };
        let ctx = self.ctx(style);
        let content = RRect::new(b.rect, radii(style, b.rect, &ctx))
            .inset(b.border)
            .inset(b.padding);
        let c = content.rect;
        let (iw, ih) = (sprite.size().0 as f32, sprite.size().1 as f32);
        if !(c.w > 0.0 && c.h > 0.0) {
            return;
        }
        let contain = (c.w / iw).min(c.h / ih);
        let (w, h) = match style.object_fit {
            ObjectFit::Fill => (c.w, c.h),
            ObjectFit::Contain => (iw * contain, ih * contain),
            ObjectFit::Cover => {
                let s = (c.w / iw).max(c.h / ih);
                (iw * s, ih * s)
            }
            ObjectFit::None => (iw, ih),
            ObjectFit::ScaleDown => (iw * contain.min(1.0), ih * contain.min(1.0)),
        };
        let (px_, py_) = style.object_position;
        let dest = Rect::new(c.x + px_.resolve(c.w - w, &ctx), c.y + py_.resolve(c.h - h, &ctx), w, h);
        let tile = Tile {
            origin: [dest.x, dest.y],
            size: [w, h],
            repeat: [false; 2],
        };
        let smooth = style.image_rendering == ImageRendering::Auto;
        let (image, region, tint) = (sprite.image.clone(), sprite.region, border_image::tint(style));
        let covers = dest.x <= c.x && dest.y <= c.y && dest.right() >= c.right() && dest.bottom() >= c.bottom();
        if covers {
            self.cmds.push(Cmd::Image {
                image,
                region,
                tint,
                tile,
                shape: content,
                smooth,
                joins: [false; 4],
            });
            return;
        }
        let (x0, y0) = (dest.x.max(c.x), dest.y.max(c.y));
        let (x1, y1) = (dest.right().min(c.right()), dest.bottom().min(c.bottom()));
        if !(x1 > x0 && y1 > y0) {
            return;
        }
        let shape = RRect::new(Rect::new(x0, y0, x1 - x0, y1 - y0), [0.0; 4]);
        let rounded = !content.is_rect();
        if rounded {
            self.cmds.push(Cmd::PushClip(content));
        }
        self.cmds.push(Cmd::Image {
            image,
            region,
            tint,
            tile,
            shape,
            smooth,
            joins: [false; 4],
        });
        if rounded {
            self.cmds.push(Cmd::PopClip);
        }
    }

    /// A `lottie` element's animation, at the media's time, fitted into its content box and centered. It plays
    /// once and holds its last frame, or loops with a `loop` attribute.
    pub(crate) fn lottie_content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        let Some((anim, frame, to_page, frame_rect)) = self.lottie_fit(b, style) else {
            return;
        };
        self.cmds.push(Cmd::PushClip(RRect::new(frame_rect, [0.0; 4])));
        anim.draw_with(frame, &to_page, &mut self.cmds, &mut self.lottie);
        self.cmds.push(Cmd::PopClip);
    }

    /// Whether [`Builder::lottie_redraw`] can draw box `b`'s animation over `was`, what it drew in its content
    /// box: an animation drawn in as many commands as before, none of them glyphs.
    pub(crate) fn lottie_fits(&mut self, b: &BoxLayout, style: &ComputedStyle, was: &[Cmd]) -> bool {
        let Some((anim, frame, to_page, _)) = self.lottie_fit(b, style) else {
            return false;
        };
        match was {
            [Cmd::PushClip(_), inner @ .., Cmd::PopClip] => {
                !inner.iter().any(|c| matches!(c, Cmd::Glyphs { .. }))
                    && anim.drawn_len(frame, &to_page, &mut self.lottie) == inner.len()
            }
            _ => false,
        }
    }

    /// Draws box `b`'s animation over `into`, what it drew in its content box, as [`Builder::lottie_content`]
    /// draws it, when [`Builder::lottie_fits`] says it can, calling `changed` with the index in `into` of each
    /// command that changed; returns false, changing nothing, when it can't.
    pub(crate) fn lottie_redraw(
        &mut self,
        b: &BoxLayout,
        style: &ComputedStyle,
        into: &mut [Cmd],
        mut changed: impl FnMut(usize),
    ) -> bool {
        let Some((anim, frame, to_page, frame_rect)) = self.lottie_fit(b, style) else {
            return false;
        };
        let n = into.len();
        if n < 2
            || !anim.draw_in_place(frame, &to_page, &mut into[1..n - 1], &mut self.lottie, |k| {
                changed(k + 1)
            })
        {
            return false;
        }
        let clip = Cmd::PushClip(RRect::new(frame_rect, [0.0; 4]));
        if into[0] != clip {
            into[0] = clip;
            changed(0);
        }
        true
    }

    /// Where a `lottie` element's animation draws, if it does: the animation, its frame at the media's time, the
    /// transform fitting it into the content box, centered, and the composition's frame on the page.
    pub(crate) fn lottie_fit(
        &self,
        b: &BoxLayout,
        style: &ComputedStyle,
    ) -> Option<(&'a lottie::Animation, f32, vector::Transform, Rect)> {
        if style.visibility != Visibility::Visible {
            return None;
        }
        let Playing {
            animation: anim,
            looping,
        } = self.media.playing.get(&b.node)?;
        let content = b.rect.inset(b.border).inset(b.padding);
        if content.w <= 0.0 || content.h <= 0.0 {
            return None;
        }
        let s = (content.w / anim.width).min(content.h / anim.height);
        let to_page = [
            s,
            0.0,
            0.0,
            s,
            content.x + (content.w - anim.width * s) / 2.0,
            content.y + (content.h - anim.height * s) / 2.0,
        ];
        let frame = anim.frame_at(self.media.time, *looping);
        // The composition's frame clips it, as a web player's does; it also bounds what a mask draws into.
        let frame_rect = Rect {
            x: to_page[4],
            y: to_page[5],
            w: anim.width * s,
            h: anim.height * s,
        };
        Some((anim, frame, to_page, frame_rect))
    }

    /// What a box's overflow clips its contents to: its padding box.
    pub(crate) fn clip_shape(&self, b: &BoxLayout, style: &ComputedStyle) -> RRect {
        let ctx = self.ctx(style);
        RRect::new(b.rect, radii(style, b.rect, &ctx)).inset(b.border)
    }

    /// A box's shadows, background and border, if it's visible, and a canvas's host slot. Returns whether its
    /// border lays its color under the edges of children that touch it ([`Builder::seam_underlays`]).
    pub(crate) fn box_decor(&mut self, b: &BoxLayout, style: &ComputedStyle) -> bool {
        let mut seamed = false;
        if style.visibility == Visibility::Visible {
            // Most boxes (a paragraph, a row) draw none of it: told apart before their shape is worked out.
            if self.bare(b, style) {
                return false;
            }
            let ctx = self.ctx(style);
            let shape = RRect::new(b.rect, radii(style, b.rect, &ctx));
            if let Some(backdrop) = self.box_backdrop(style, b.rect) {
                // What's under the border box, filtered, cut to its rounded shape, under all it draws.
                self.cmds.extend([Cmd::PushClip(shape), backdrop, Cmd::PopClip]);
            }
            self.decorate(b.node, style, &ctx, shape, shape.inset(b.border), b.border);
            seamed = self.seam_underlays(b, style, shape);
            if self.canvas_tag.is_some() && self.tree.element(b.node).map(|e| e.tag) == self.canvas_tag {
                // The host draws in the content box, rounded as the padding edge's corners continue inward.
                let content = shape.inset(b.border).inset(b.padding);
                if content.rect.w > 0.0 && content.rect.h > 0.0 {
                    self.cmds.push(Cmd::Host {
                        node: b.node,
                        shape: content,
                    });
                }
            }
        }
        seamed
    }

    /// Whether a visible box draws no decor at all: [`plain`], with no transition that may draw it, and not a
    /// canvas (whose host slot is in its decor).
    #[inline]
    pub(crate) fn bare(&self, b: &BoxLayout, style: &ComputedStyle) -> bool {
        plain(style, b.border)
            && !self.media.animates(b.node)
            && (self.canvas_tag.is_none() || self.tree.element(b.node).map(|e| e.tag) != self.canvas_tag)
    }

    /// The color of the background box `node` fills, if it fills one: not when it's transparent (unless it's
    /// transitioning), nor when the canvas took it.
    #[inline]
    pub(crate) fn bg_fill(&self, node: NodeId, style: &ComputedStyle) -> Option<Color> {
        let bg = style.background_color.resolve(style.color);
        let bg_track = self.media.track(node, Animatable::BackgroundColor).is_some();
        ((!bg.is_transparent() || bg_track) && self.propagated != Some(node)).then_some(bg)
    }

    /// The colors of box `node`'s border sides, and whether they're transitioning (when a ring is drawn even
    /// where it's transparent now).
    #[inline]
    pub(crate) fn border_colors(&self, node: NodeId, style: &ComputedStyle) -> ([Color; 4], bool) {
        let colors = map4(style.border_color, |c| c.resolve(style.color));
        (colors, self.media.track(node, Animatable::BorderColor).is_some())
    }

    /// The width and color of the ring an outline draws, if it draws one (see [`Builder::outline`]).
    #[inline]
    pub(crate) fn outline_ring(style: &ComputedStyle, ctx: &LengthCtx) -> Option<(f32, Color)> {
        if style.outline_style == BorderStyle::None {
            return None;
        }
        let width = px(style.outline_width, ctx).max(0.0);
        let color = style.outline_color.resolve(style.color);
        (width > 0.0 && !color.is_transparent()).then_some((width, color))
    }

    /// A box's `PushFilter`, when its filter changes anything.
    pub(crate) fn box_filter(&self, style: &ComputedStyle) -> Option<Cmd> {
        if style.filter.is_empty() {
            return None;
        }
        let steps = filter_steps(&style.filter, &self.ctx(style), style.color);
        (!steps.is_empty()).then_some(Cmd::PushFilter(steps))
    }

    /// A box's `Backdrop` over `rect`, when its `backdrop-filter` changes anything.
    pub(crate) fn box_backdrop(&self, style: &ComputedStyle, rect: Rect) -> Option<Cmd> {
        if style.backdrop_filter.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return None;
        }
        let steps = filter_steps(&style.backdrop_filter, &self.ctx(style), style.color);
        (!steps.is_empty()).then_some(Cmd::Backdrop { rect, steps })
    }

    /// Whether box `node` draws nothing of its own however it's laid out: no background, border, shadow or
    /// outline, no clip path or mask, and no drawing (an svg's, a lottie's, a canvas) in its content box.
    /// `by_kind` is [`Builder::draws_by_kind`]'s answer for it.
    pub(crate) fn draws_nothing(&self, node: NodeId, style: &ComputedStyle, by_kind: bool) -> bool {
        if span_decorated(style)
            || style.effect.is_some()
            || !style.backdrop_filter.is_empty()
            || !matches!(style.clip_path, ClipPathValue::None)
            || !matches!(style.mask, MaskValue::None)
        {
            return false;
        }
        if style.visibility != Visibility::Visible {
            return true;
        }
        !by_kind
            && (self.media.playing.is_empty() || !self.media.playing.contains_key(&node))
            && (self.media.images.is_empty() || !self.media.images.contains_key(&node))
            && !self.media.animates(node)
    }

    /// Whether `node`'s element is of a kind that draws in its content box: an svg or a canvas. (A lottie plays
    /// in any element.)
    /// How far outside its box element `style` may draw: its outline, its outer shadows, its text's shadows, its
    /// border image's outset.
    pub(crate) fn ink_outset(&self, style: &ComputedStyle) -> f32 {
        let outline = style.outline_style != BorderStyle::None;
        let image = style.border_image.as_deref().filter(|b| b.shows());
        if !outline && image.is_none() && style.box_shadow.is_empty() && style.text_shadow.is_empty() {
            return 0.0;
        }
        let ctx = self.ctx(style);
        let mut out = if outline {
            (px(style.outline_offset, &ctx) + px(style.outline_width, &ctx).max(0.0)).max(0.0)
        } else {
            0.0
        };
        if let Some(bi) = image {
            let border = map4([0, 1, 2, 3], |k| match style.border_style[k] {
                BorderStyle::None => 0.0,
                _ => px(style.border_width[k], &ctx).max(0.0),
            });
            out = border_image::outsets(bi, border, &ctx).into_iter().fold(out, f32::max);
        }
        for s in style.box_shadow.iter().filter(|s| !s.inset) {
            let reach = px(s.x, &ctx).abs().max(px(s.y, &ctx).abs()) + px(s.blur, &ctx).max(0.0);
            out = out.max(reach + px(s.spread, &ctx).max(0.0));
        }
        for s in style.text_shadow.iter() {
            out = out.max(px(s.x, &ctx).abs().max(px(s.y, &ctx).abs()) + px(s.blur, &ctx).max(0.0));
        }
        out
    }

    /// Where `item` and what it holds may draw, `[x0, y0, x1, y1]` on the page: `None` when that can't be told
    /// from the layout (something in it is transformed, transitions, or draws a drawing of its own unclipped).
    pub(crate) fn reach(&self, item: Item) -> Option<[f32; 4]> {
        let grow = |r: Rect, by: f32, into: &mut [f32; 4]| {
            *into = [
                into[0].min(r.x - by),
                into[1].min(r.y - by),
                into[2].max(r.x + r.w + by),
                into[3].max(r.y + r.h + by),
            ];
        };
        let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        match item {
            Item::Text(t) => {
                let t = &self.layout.texts[t];
                let p = &t.paragraph;
                let w = t.rect.w.max(t.align_width).max(p.content_width);
                let rect = Rect {
                    w,
                    h: t.rect.h.max(p.height),
                    ..t.rect
                };
                let nodes = t.content.run_styles.iter().map(|r| r.node);
                let by = nodes
                    .chain(t.content.spans.iter().map(|s| s.node))
                    .filter_map(|n| self.styles.get(n))
                    .map(|s| self.ink_outset(s))
                    .fold(0.0, f32::max);
                grow(rect, by, &mut out);
            }
            Item::Box(i) => {
                let b = &self.layout.boxes[i];
                let Some(style) = self.styles.get(b.node) else {
                    return Some(out);
                };
                // A filter's reach is the sum of its steps' (see `filter_reach`): told apart, not here.
                if !style.transform.is_empty()
                    || !style.filter.is_empty()
                    || self.media.translated(b.node)
                    || self.media.animates(b.node)
                {
                    return None;
                }
                let clips = style.clips();
                if !clips && self.draws_by_kind(b.node) {
                    return None;
                }
                grow(
                    b.rect,
                    self.ink_outset(style).max(self.effect_reach(b.node, style)),
                    &mut out,
                );
                if !clips {
                    for &child in self.layout.children(b) {
                        let r = self.reach(child)?;
                        out = [out[0].min(r[0]), out[1].min(r[1]), out[2].max(r[2]), out[3].max(r[3])];
                    }
                }
            }
        }
        Some(out)
    }

    /// [`Builder::reach`] from the top left of the padding box of the scroll container at box `i`.
    pub(crate) fn reach_in(&self, item: Item, i: usize) -> [f32; 4] {
        let p = self.layout.boxes[i].padding_box();
        self.reach(item)
            .map_or(ANYWHERE, |r| [r[0] - p.x, r[1] - p.y, r[2] - p.x, r[3] - p.y])
    }

    /// Adds the units of `children`, those of the scroll container at box `i` with window `w` at `rect`, and
    /// puts what's in each one not drawn in it. Each one's reach is the last build's when only scrolling
    /// changed since, the children the same.
    pub(crate) fn units(&mut self, i: usize, children: &[Item], w: u32, rect: [f32; 4]) {
        if self.units_moved(i, children.len(), w, rect) {
            return;
        }
        let layout = self.layout;
        let held = self.prev.as_ref().filter(|p| p.reaches_hold).and_then(|p| {
            let at = p.windows.binary_search_by_key(&(i as u32), |w| w.scroller).ok()?;
            let old = &p.windows[at];
            p.units.get(old.first as usize..(old.first + old.count) as usize)
        });
        let held = held.filter(|old| old.len() == children.len());
        // Built again for a scroll alone, the boxes and texts keep the units they were in (see [`rebuild`]): a
        // child is marked again unless it's drawn or culled as it was, in the unit it was.
        let carried = self.prev.as_ref().is_some_and(|p| p.reaches_hold);
        let first = self.index.as_ref().map_or(0, |index| index.units.len() as u32);
        let mut sorted = true;
        for (k, &child) in children.iter().enumerate() {
            let old = held.map(|old| old[k]).filter(|old| old.item == child);
            let reach = match old {
                Some(old) => old.reach,
                None => self.reach_in(child, i),
            };
            let drawn = into_window(reach, rect);
            let Some(index) = &mut self.index else { return };
            let u = index.units.len() as u32;
            sorted = sorted
                && index
                    .units
                    .last()
                    .is_none_or(|l| u == first || in_order(l.reach, reach));
            index.units.push(Unit {
                item: child,
                window: w,
                drawn,
                reach,
                cmds: Span::default(),
            });
            // A culled child's boxes and texts are all in its unit; a drawn one's are put in it as they're drawn,
            // from none (what isn't drawn, under `opacity: 0`, stays in none).
            match old {
                Some(old) if old.drawn == drawn && box_unit(index, child) == Some(u) => {}
                _ if carried || !drawn => mark_culled(layout, index, child, if drawn { NO_CMD } else { u }),
                _ => {}
            }
        }
        if let Some(index) = &mut self.index {
            let window = &mut index.windows[w as usize];
            window.sorted = sorted;
            if sorted {
                window.span = span_of(&index.units[first as usize..], rect);
            }
        }
    }

    /// [`Builder::units`] when the list is built again for a scroll alone and the window's children were sorted
    /// (see [`Window::sorted`]), numbered as they are now: their units are the last build's, moved over whole
    /// when they were all it had (or else copied), and only those in the span they had or have now are looked at.
    /// Returns false, doing nothing, otherwise.
    pub(crate) fn units_moved(&mut self, i: usize, count: usize, w: u32, rect: [f32; 4]) -> bool {
        let (Some(prev), Some(index)) = (&mut self.prev, &mut self.index) else {
            return false;
        };
        if !prev.reaches_hold {
            return false;
        }
        let Ok(at) = prev.windows.binary_search_by_key(&(i as u32), |w| w.scroller) else {
            return false;
        };
        let old = prev.windows[at];
        let first = index.units.len() as u32;
        if !old.sorted || old.count as usize != count || old.first != first || at as u32 != w {
            return false;
        }
        let units = old.first as usize..(old.first + old.count) as usize;
        if first == 0 && units.end == prev.units.len() {
            // The empty buffer kept for the next build's.
            std::mem::swap(&mut index.units, &mut prev.units);
        } else {
            index.units.extend_from_slice(&prev.units[units]);
        }
        let layout = self.layout;
        let looked = &index.units[first as usize..];
        let now = span_of(looked, rect);
        for k in old.span.0.min(now.0)..old.span.1.max(now.1) {
            let u = first + k;
            let unit = &mut index.units[u as usize];
            let drawn = into_window(unit.reach, rect);
            if drawn != unit.drawn {
                unit.drawn = drawn;
                let item = unit.item;
                mark_culled(layout, index, item, if drawn { NO_CMD } else { u });
            }
        }
        let window = &mut index.windows[w as usize];
        (window.sorted, window.span) = (true, now);
        true
    }

    /// Whether the scroll containers among `nodes`, and the containers' children that `nodes` and `texts` are
    /// in, draw the same children of them as the index says: the windows the same, and every child changed
    /// still reaching into its window.
    pub(crate) fn windows_hold(&self, index: &mut PaintIndex, nodes: &[NodeId], texts: &[usize]) -> bool {
        if std::mem::take(&mut index.reached) || index.windows.is_empty() {
            return true;
        }
        let mut units = std::mem::take(&mut index.changed_units);
        units.clear();
        let held = self.units_hold(index, nodes, texts, &mut units);
        index.changed_units = units;
        held
    }

    /// [`Builder::windows_hold`], collecting the units changed in `units`.
    pub(crate) fn units_hold(
        &self,
        index: &mut PaintIndex,
        nodes: &[NodeId],
        texts: &[usize],
        units: &mut Vec<u32>,
    ) -> bool {
        let layout = self.layout;
        for &node in nodes {
            if let Some(i) = layout.box_index(node) {
                units.extend(index.box_units.get(i).filter(|&&u| u != NO_CMD));
            }
            let at = index.node_texts.partition_point(|&(n, _)| n < node);
            let of = index.node_texts[at..].iter().take_while(|&&(n, _)| n == node);
            units.extend(
                of.filter_map(|&(_, t)| index.text_units.get(t as usize))
                    .filter(|&&u| u != NO_CMD),
            );
        }
        units.extend(
            texts
                .iter()
                .filter_map(|&t| index.text_units.get(t))
                .filter(|&&u| u != NO_CMD),
        );
        units.sort_unstable();
        units.dedup();
        // The units changed reach where they do now, kept for the windows' next moves.
        for &u in units.iter() {
            let unit = index.units[u as usize];
            let window = index.windows[unit.window as usize];
            let reach = self.reach_in(unit.item, window.scroller as usize);
            index.units[u as usize].reach = reach;
            // Out of order with the children beside it, its window's children are looked at one by one now.
            let (first, end) = (window.first, window.first + window.count);
            if window.sorted
                && (u > first && !in_order(index.units[u as usize - 1].reach, reach)
                    || u + 1 < end && !in_order(reach, index.units[u as usize + 1].reach))
            {
                index.windows[unit.window as usize].sorted = false;
            }
        }
        // A window that moved (scrolled into another chunk, or resized) holds when every child is drawn or not
        // as it was, and is the new one from then on.
        for &node in nodes {
            if let Some(i) = layout.box_index(node)
                && let Some(w) = index.window(i)
            {
                let rect = window_rect(layout, self.media, i);
                if index.windows[w].rect != rect {
                    if !index.window_holds(w, rect) {
                        return false;
                    }
                    index.move_window(w, rect);
                }
            }
        }
        units.iter().all(|&u| {
            let unit = index.units[u as usize];
            into_window(unit.reach, index.windows[unit.window as usize].rect) == unit.drawn
        })
    }

    pub(crate) fn draws_by_kind(&self, node: NodeId) -> bool {
        let tag = self.tree.element(node).map(|e| e.tag);
        tag.is_some() && (tag == self.svg_tag || tag == self.canvas_tag)
    }

    /// A box's outline, if it's visible and has one, and then its effects.
    pub(crate) fn box_outline(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if style.visibility == Visibility::Visible && style.outline_style != BorderStyle::None {
            let ctx = self.ctx(style);
            self.outline(style, &ctx, RRect::new(b.rect, radii(style, b.rect, &ctx)));
        }
        if style.effect.is_some() && style.visibility == Visibility::Visible && !self.media.effects.is_empty() {
            let ctx = self.ctx(style);
            let shape = RRect::new(b.rect, radii(style, b.rect, &ctx));
            let names = style.effect.iter().flat_map(|n| n.iter());
            for name in names {
                if let Some(call) = self.effect_call(b.node, style, &ctx, name) {
                    self.cmds.push(Cmd::Effect {
                        node: b.node,
                        shape,
                        scale: 1.0,
                        call: Arc::new(call),
                    });
                }
            }
        }
    }

    /// Effect `name` as `node` draws it, if it's registered: each input from its custom property, or its default
    /// where that's unset or isn't one, and those transitioning on their way there.
    pub(crate) fn effect_call(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        name: &str,
    ) -> Option<sprig_fx::effect::Call> {
        let e = self.media.effects.get(name)?;
        let seed = sprig_fx::effect::seed(node.index() as u32);
        let call = e.call(seed, |i, property| {
            self.media
                .effect_input(node, name, &e.params()[i].name)
                .or_else(|| e.params()[i].parse(style.custom_property(property)?, ctx, style.color))
        });
        if self.media.ramps.is_empty() {
            return Some(call);
        }
        let ramps = (0..e.params().len()).filter_map(|i| {
            if self.media.effect_input(node, name, &e.params()[i].name).is_some() {
                return None;
            }
            self.media
                .ramp(node, e.property(i))
                .map(|k| (i, self.media.ramps[k].ramp))
        });
        Some(call.ramped(ramps))
    }

    /// How far past its border box element `style` draws effects.
    pub(crate) fn effect_reach(&self, node: NodeId, style: &ComputedStyle) -> f32 {
        let Some(names) = &style.effect else { return 0.0 };
        if self.media.effects.is_empty() {
            return 0.0;
        }
        let ctx = self.ctx(style);
        names
            .iter()
            .filter_map(|n| self.effect_call(node, style, &ctx, n))
            .map(|c| c.reach)
            .fold(0.0, f32::max)
    }

    /// The outline around `shape` (a border box, or an inline element's line fragment): a ring outside it, its
    /// corners following the shape's.
    pub(crate) fn outline(&mut self, style: &ComputedStyle, ctx: &LengthCtx, shape: RRect) {
        let Some((width, color)) = Self::outline_ring(style, ctx) else {
            return;
        };
        let outer = shape.outset(px(style.outline_offset, ctx) + width);
        self.border(outer, [width; 4], [color; 4], [style.outline_style; 4], false);
    }

    /// A border inside `shape`, of `widths`, `colors` and `styles` per side (top, right, bottom, left): one ring,
    /// and a second inside it where a side is double (thirds, with a gap) or a groove or ridge (halves shaded
    /// opposite ways). Nothing when no side shows, unless `always` (its colors are transitioning).
    pub(crate) fn border(
        &mut self,
        shape: RRect,
        widths: [f32; 4],
        colors: [Color; 4],
        styles: [BorderStyle; 4],
        always: bool,
    ) {
        let [outer, inner] = rings(widths, colors, styles, always);
        if let Some((widths, colors)) = outer {
            self.cmds.push(Cmd::Border {
                outer: shape,
                widths,
                colors: Rgba8::pack4(colors),
                dash: map4(styles, |s| match s {
                    BorderStyle::Dashed => Dash::Dashed,
                    BorderStyle::Dotted => Dash::Dotted,
                    _ => Dash::Solid,
                }),
            });
        }
        if let Some((inner, colors)) = inner {
            let inset = map4([0, 1, 2, 3], |i| match styles[i] {
                BorderStyle::Double => widths[i] * 2.0 / 3.0,
                BorderStyle::Groove | BorderStyle::Ridge => widths[i] / 2.0,
                _ => widths[i],
            });
            self.cmds.push(Cmd::Border {
                outer: shape.inset(inset),
                widths: inner,
                colors: Rgba8::pack4(colors),
                dash: [Dash::Solid; 4],
            });
        }
    }

    /// Where an outer shadow of the box `shape` isn't drawn, and the shape its background fills. CSS has both be
    /// the box, but two layers cut along the same antialiased edge add up short of the whole pixel: a hard shadow
    /// the color of the border shows a light seam along it, and a background under a border bleeds into its
    /// outer edge. So when the edge is opaque (a solid background, or solid borders 2px wide or more all round)
    /// the shadow's hole is a pixel smaller, reaching under the edge's soft pixels, and under such a border the
    /// background is a pixel smaller too, its edge hidden under the border's solid middle.
    fn edge_shapes(&self, node: NodeId, style: &ComputedStyle, shape: RRect, border: [f32; 4]) -> (RRect, RRect) {
        let still = self.media.track(node, Animatable::BackgroundColor).is_none();
        let bg = self.bg_fill(node, style).is_some_and(|c| c.a >= 1.0) && still;
        let ring = self.ring_hides_fill(node, style, border);
        let inner = shape.outset(-1.0);
        (if bg || ring { inner } else { shape }, if ring { inner } else { shape })
    }

    /// Whether the box's border is solid, opaque, still and 2px wide or more all round, so its background is
    /// filled a pixel inside it (see [`Builder::edge_shapes`]).
    pub(crate) fn ring_hides_fill(&self, node: NodeId, style: &ComputedStyle, border: [f32; 4]) -> bool {
        let (colors, moving) = self.border_colors(node, style);
        !moving && (0..4).all(|k| border[k] >= 2.0 && colors[k].a >= 1.0 && style.border_style[k] == BorderStyle::Solid)
    }

    /// Shadows, background and border of one box (or one line fragment of an inline element).
    pub(crate) fn decorate(
        &mut self,
        node: NodeId,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        shape: RRect,
        padding_shape: RRect,
        border: [f32; 4],
    ) {
        let current = style.color;
        let (clip_out, fill) = self.edge_shapes(node, style, shape, border);
        // The first shadow is on top, so they paint last to first.
        for s in style.box_shadow.iter().rev().filter(|s| !s.inset) {
            let color = s.color.resolve(current);
            if color.is_transparent() {
                continue;
            }
            let (x, y) = (px(s.x, ctx), px(s.y, ctx));
            let spread = px(s.spread, ctx);
            self.cmds.push(Cmd::Shadow {
                shape: shape.outset(spread).translate(x, y),
                color,
                sigma: px(s.blur, ctx).max(0.0) / 2.0,
                clip_out,
            });
        }
        if let Some(bg) = self.bg_fill(node, style) {
            self.cmds.push(Cmd::Fill {
                shape: fill,
                paint: Paint::Solid(bg),
            });
        }
        // The image layers, the last at the bottom, each in its tile.
        if let Some(layers) = &style.background_image {
            let area = padding_shape.rect;
            // Under a border that hides what's under it, the fill stops inside it ([`Self::edge_shapes`]).
            let ring = fill.rect != shape.rect;
            for (k, layer) in layers.iter().enumerate().rev() {
                match layer {
                    BgImage::Gradient(g) => {
                        let Some((rect, repeat)) = layer_tile(style, k, area, ctx, None) else {
                            continue;
                        };
                        // A gradient that fills the area is drawn without a tile.
                        let tile = (rect != area).then(|| {
                            let tile = Tile {
                                origin: [rect.x, rect.y],
                                size: [rect.w, rect.h],
                                repeat,
                            };
                            if ring { under_ring(tile, area, shape.rect) } else { tile }
                        });
                        self.cmds.push(Cmd::Fill {
                            shape: fill,
                            paint: gradient(g, rect, current, ctx, tile),
                        });
                    }
                    BgImage::Url(src) => {
                        let Some(sprite) = self.media.sprite(src) else {
                            continue;
                        };
                        let natural = (sprite.size().0 as f32, sprite.size().1 as f32);
                        let Some((rect, repeat)) = layer_tile(style, k, area, ctx, Some(natural)) else {
                            continue;
                        };
                        let tile = Tile {
                            origin: [rect.x, rect.y],
                            size: [rect.w, rect.h],
                            repeat,
                        };
                        let (image, region) = (sprite.image, sprite.region);
                        let tint = border_image::tint(style);
                        let smooth = style.image_rendering == ImageRendering::Auto;
                        // Drawn once on an axis it doesn't repeat on: only where the tile is.
                        let b = shape.rect;
                        let (x0, x1) = match repeat[0] {
                            true => (b.x, b.right()),
                            false => (rect.x.max(b.x), rect.right().min(b.right())),
                        };
                        let (y0, y1) = match repeat[1] {
                            true => (b.y, b.bottom()),
                            false => (rect.y.max(b.y), rect.bottom().min(b.bottom())),
                        };
                        if !(x1 > x0 && y1 > y0) {
                            continue;
                        }
                        let inside = Rect::new(x0, y0, x1 - x0, y1 - y0);
                        if inside == b {
                            self.cmds.push(Cmd::Image {
                                image,
                                region,
                                tint,
                                tile,
                                shape,
                                smooth,
                                joins: [false; 4],
                            });
                            continue;
                        }
                        let rounded = !shape.is_rect();
                        if rounded {
                            self.cmds.push(Cmd::PushClip(shape));
                        }
                        self.cmds.push(Cmd::Image {
                            image,
                            region,
                            tint,
                            tile,
                            shape: RRect::new(inside, [0.0; 4]),
                            smooth,
                            joins: [false; 4],
                        });
                        if rounded {
                            self.cmds.push(Cmd::PopClip);
                        }
                    }
                }
            }
        }
        for s in style.box_shadow.iter().rev().filter(|s| s.inset) {
            let color = s.color.resolve(current);
            if color.is_transparent() {
                continue;
            }
            let (x, y) = (px(s.x, ctx), px(s.y, ctx));
            let spread = px(s.spread, ctx);
            self.cmds.push(Cmd::InsetShadow {
                shape: padding_shape,
                hole: padding_shape.outset(-spread).translate(x, y),
                color,
                sigma: px(s.blur, ctx).max(0.0) / 2.0,
            });
        }
        if self.border_image(style, ctx, shape.rect, border) {
            return;
        }
        if border.iter().any(|&w| w > 0.0) {
            let (colors, always) = self.border_colors(node, style);
            self.border(shape, border, colors, style.border_style, always);
        }
    }
}

/// Whether a box with style `style` and `border` widths draws no shadow, background, border, border image or
/// backdrop filter (with no transition running, which may draw a background or border that's transparent now).
#[inline]
pub(crate) fn plain(style: &ComputedStyle, border: [f32; 4]) -> bool {
    style.box_shadow.is_empty()
        && style.background_image.is_none()
        && style.border_image.is_none()
        && style.backdrop_filter.is_empty()
        && !border.iter().any(|&w| w > 0.0)
        && style.background_color.resolve(style.color).is_transparent()
}

/// Tile `tile` of a layer positioned in `area` (the padding box), taken on under an opaque border out to `outer`
/// (the border box) on the axes it doesn't repeat on, where it ends at the area's edge: the border hides what's
/// there, and the tile's own edge, on the border's inner edge, would each half cover the pixels there with it
/// (what's under both showing through between).
fn under_ring(mut tile: Tile, area: Rect, outer: Rect) -> Tile {
    const ON: f32 = 1e-3;
    let (lo, hi) = ([area.x, area.y], [area.right(), area.bottom()]);
    let (out_lo, out_hi) = ([outer.x, outer.y], [outer.right(), outer.bottom()]);
    for k in 0..2 {
        if tile.repeat[k] {
            continue;
        }
        if (tile.origin[k] + tile.size[k] - hi[k]).abs() < ON {
            tile.size[k] += out_hi[k] - hi[k];
        }
        if (tile.origin[k] - lo[k]).abs() < ON {
            tile.size[k] += lo[k] - out_lo[k];
            tile.origin[k] = out_lo[k];
        }
    }
    tile
}
