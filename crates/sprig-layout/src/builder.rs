//! Building the box tree from the document: elements, replaced content, runs of inline text.

use super::*;

pub(crate) struct Builder<'a> {
    pub(crate) tree: &'a Tree,
    pub(crate) styles: &'a Styles,
    pub(crate) engine: &'a mut TextEngine,
    pub(crate) viewport: Viewport,
    pub(crate) br: Option<Atom>,
    pub(crate) replaced: Replaced,
    pub(crate) built: &'a mut Built,
    /// Children of the elements being built, innermost last: each element's are on top while it's built.
    pub(crate) kids: Vec<sprig_flow::NodeId>,
    /// Reused for every leaf's text.
    pub(crate) scratch: InlineBuilder,
    /// Boxes styled from a computed style, by its address, most recent first: an element sharing one (its
    /// lengths absolute, as each of these is) is styled as the box was, without making or comparing a sprig-flow
    /// style again. Pages repeat a few in turn (a card, its label, its value, its button).
    pub(crate) like: [Option<(usize, sprig_flow::NodeId)>; LIKE],
    /// The first anonymous text leaf, every one of which has the default style.
    pub(crate) anonymous: Option<sprig_flow::NodeId>,
}

/// How many computed styles [`Builder::like`] remembers boxes for.
pub(crate) const LIKE: usize = 8;

/// The character an inline box takes in its text: U+FFFC OBJECT REPLACEMENT CHARACTER.
pub(crate) const OBJECT: char = '\u{fffc}';

/// A new box's sprig-flow style: its own, or the one another box has. (Made and moved once per box: boxing the
/// style would allocate for every one.)
#[allow(clippy::large_enum_variant)]
pub(crate) enum Styled {
    Own(sprig_flow::Style),
    Like(sprig_flow::NodeId),
}

/// Elements whose children aren't laid out: a `canvas` or a `lottie`, whose children are fallback content, an `img`,
/// and an `svg`, whose children are its drawing. And an `input`, whose text box is centered in it top to bottom, as in
/// browsers, whatever its display.
#[derive(Clone, Copy)]
pub(crate) struct Replaced {
    pub(crate) canvas: Option<Atom>,
    pub(crate) input: Option<Atom>,
    pub(crate) svg: Option<Atom>,
    pub(crate) lottie: Option<Atom>,
    pub(crate) img: Option<Atom>,
    pub(crate) width: Option<Atom>,
    pub(crate) height: Option<Atom>,
    pub(crate) viewbox: Option<Atom>,
}

impl Replaced {
    pub(crate) fn new(atoms: &Atoms) -> Replaced {
        Replaced {
            canvas: atoms.get("canvas"),
            input: atoms.get("input"),
            svg: atoms.get("svg"),
            lottie: atoms.get("lottie"),
            img: atoms.get("img"),
            width: atoms.get("width"),
            height: atoms.get("height"),
            viewbox: atoms.get("viewbox"),
        }
    }

    /// Whether `node` is an `svg` or a `lottie`, whose size its attributes give when its style doesn't.
    pub(crate) fn sized_by_attributes(&self, tree: &Tree, node: NodeId) -> bool {
        tree.element(node).is_some_and(|e| {
            (self.svg.is_some() && Some(e.tag) == self.svg) || (self.lottie.is_some() && Some(e.tag) == self.lottie)
        })
    }

    /// Whether `node` is an `img`, sized by its image.
    pub(crate) fn is_img(&self, tree: &Tree, node: NodeId) -> bool {
        self.img.is_some() && tree.element(node).is_some_and(|e| Some(e.tag) == self.img)
    }

    /// Whether `node` is an `input`.
    pub(crate) fn is_input(&self, tree: &Tree, node: NodeId) -> bool {
        self.input.is_some() && tree.element(node).is_some_and(|e| Some(e.tag) == self.input)
    }

    /// Whether `node`'s box is styled apart from others with the same computed style (see [`Builder::like`]).
    pub(crate) fn own_style(&self, tree: &Tree, node: NodeId) -> bool {
        self.sized_by_attributes(tree, node) || self.is_input(tree, node) || self.is_img(tree, node)
    }

    pub(crate) fn is(&self, tree: &Tree, node: NodeId) -> bool {
        tree.element(node).is_some_and(|e| {
            Some(e.tag) == self.canvas
                || (self.svg.is_some() && Some(e.tag) == self.svg)
                || (self.lottie.is_some() && Some(e.tag) == self.lottie)
                || (self.img.is_some() && Some(e.tag) == self.img)
        })
    }

    /// The element's sprig-flow style. An svg takes its size from its `width` and `height` attributes where CSS
    /// leaves it auto, and its aspect ratio from its `viewBox`; without either, it's 300 by 150, as in browsers.
    /// A lottie sizes the same way, without a viewBox (its animation fits in whatever box it gets). An img takes
    /// its size from its `width` and `height` attributes, then from its image's natural size
    /// ([`Styles::natural_sizes`]), and its aspect ratio from the image (or both attributes); one with neither is
    /// empty.
    pub(crate) fn style(
        &self,
        tree: &Tree,
        node: NodeId,
        styles: &Styles,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        rel: &mut Relative,
    ) -> sprig_flow::Style {
        let mut t = to_flow(style, ctx, node, rel);
        if self.is_img(tree, node) {
            self.img_size(tree, node, styles.natural_sizes.get(&node).copied(), &mut t);
            return t;
        }
        if self.is_input(tree, node) && matches!(t.display, sprig_flow::Display::Block | sprig_flow::Display::FlowRoot)
        {
            t.display = sprig_flow::Display::Flex;
            t.flex_direction = sprig_flow::FlexDirection::Column;
            t.justify_content = sprig_flow::AlignContent::CENTER;
            t.align_items = sprig_flow::AlignItems::STRETCH;
        }
        let Some(e) = tree.element(node).filter(|_| self.sized_by_attributes(tree, node)) else {
            return t;
        };
        let attr = |a: Option<Atom>| a.and_then(|a| e.attr(a)).map(|a| a.value.as_str());
        let ratio = attr(self.viewbox).filter(|_| Some(e.tag) == self.svg).and_then(|v| {
            let n: Vec<f32> = v
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().ok())
                .collect::<Option<_>>()?;
            (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| n[2] / n[3])
        });
        for (size, a, fallback) in [
            (&mut t.size.width, self.width, 300.0),
            (&mut t.size.height, self.height, 150.0),
        ] {
            if size.is_auto() {
                match attr(a).and_then(svg_length) {
                    Some(d) => *size = d,
                    None if ratio.is_none() => *size = sprig_flow::Dimension::length(fallback),
                    None => {}
                }
            }
        }
        if t.aspect_ratio.is_none() && !(definite(t.size.width) && definite(t.size.height)) {
            t.aspect_ratio = ratio;
        }
        t
    }
}

impl Replaced {
    /// An img's size where CSS leaves it auto (see [`Replaced::style`]).
    pub(crate) fn img_size(&self, tree: &Tree, node: NodeId, natural: Option<(f32, f32)>, t: &mut sprig_flow::Style) {
        let value = |a: Option<Atom>| {
            let e = tree.element(node)?;
            a.and_then(|a| e.attr(a)).map(|a| a.value.as_str())
        };
        let (vw, vh) = (value(self.width), value(self.height));
        let (aw, ah) = (vw.and_then(svg_length), vh.and_then(svg_length));
        // Pixels, not percentages, give a ratio.
        let px = |v: Option<&str>| {
            v.filter(|v| !v.trim().ends_with('%'))
                .and_then(|v| v.trim().trim_end_matches("px").trim().parse::<f32>().ok())
        };
        let ratio = natural
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .map(|(w, h)| w / h)
            .or_else(|| match (px(vw), px(vh)) {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(w / h),
                _ => None,
            });
        if t.size.width.is_auto()
            && let Some(w) = aw
        {
            t.size.width = w;
        }
        if t.size.height.is_auto()
            && let Some(h) = ah
        {
            t.size.height = h;
        }
        if t.size.width.is_auto() && t.size.height.is_auto() {
            let (w, h) = natural.unwrap_or((0.0, 0.0));
            t.size.width = sprig_flow::Dimension::length(w);
            t.size.height = sprig_flow::Dimension::length(h);
        }
        if t.aspect_ratio.is_none() && !(definite(t.size.width) && definite(t.size.height)) {
            t.aspect_ratio = ratio;
        }
    }
}

/// Whether a sprig-flow size is given (a length or a percentage), not auto.
pub(crate) fn definite(d: sprig_flow::Dimension) -> bool {
    !d.is_auto()
}

/// An svg's `width` or `height`: a number of pixels, with or without `px`, or a percentage.
pub(crate) fn svg_length(v: &str) -> Option<sprig_flow::Dimension> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .map(|p| sprig_flow::Dimension::percent(p / 100.0));
    }
    let n: f32 = v.strip_suffix("px").unwrap_or(v).trim().parse().ok()?;
    (n >= 0.0).then(|| sprig_flow::Dimension::length(n))
}

impl Builder<'_> {
    /// Builds the sprig-flow node for a rendered element, or `None` for text and `display: none`. Inline elements
    /// that get here (at the root, or as flex and grid items) are block-level.
    pub(crate) fn element(&mut self, node: NodeId) -> Option<sprig_flow::NodeId> {
        let replaced = self.replaced.is(self.tree, node);
        let style = self.styles.get(node)?;
        if style.display == Display::None {
            return None;
        }
        let first_leaf = self.built.leaves.len() as u32;
        let inline_runs = matches!(
            style.display.inner(),
            Display::Block | Display::FlowRoot | Display::Inline
        );
        let place = flex_place(style).filter(|_| !self.built.plain_flex);
        let base = self.kids.len();
        let mut run: Option<(NodeId, NodeId)> = None;
        let mut blocks = false;
        for child in self.tree.rendered(node) {
            if replaced {
                break;
            }
            let child_style = self.styles.get(child);
            let is_text = matches!(&self.tree.node(child).kind, NodeKind::Text(_));
            // A float is never part of a text run: floating makes a box block-level. A replaced element made
            // inline is, as an inline box.
            let is_inline = child_style.is_some_and(joins_runs);
            if is_text || (is_inline && inline_runs) {
                run = Some((run.map_or(child, |r| r.0), child));
                continue;
            }
            if child_style.is_none_or(|s| s.display == Display::None) {
                continue;
            }
            blocks = true;
            self.flush(node, run.take());
            if let Some(n) = self.element(child) {
                self.kids.push(n);
            }
        }
        let ctx = style.length_ctx(self.styles.root, (self.viewport.width, self.viewport.height));
        let mut rel = Relative::default();
        // A block of nothing but inline content is that content's leaf. (Not when it scrolls or clips: sprig-flow
        // lays out scroll containers' contents its own way.)
        let visible = style.overflow_x == Overflow::Visible && style.overflow_y == Overflow::Visible;
        if !blocks
            && (inline_runs || place.is_some())
            && visible
            && let Some(run) = run
            && let Some(c) = self.leaf_content(node, run)
        {
            let (styled, key) = match self.liked(style) {
                Some(like) => (Styled::Like(like), None),
                None => {
                    let ts = to_flow(style, &ctx, node, &mut rel);
                    self.built.boxes.set_calcs(node.index(), &ctx, &rel.calcs);
                    if rel.viewport {
                        self.built.uses_viewport(node);
                    }
                    (Styled::Own(ts), absolute(&rel).then_some(style))
                }
            };
            let n = self.new_leaf(node, run, c, styled, |leaf| Kind::TextBox(node, leaf));
            self.objects(n);
            if let Some(style) = key {
                self.remember(style, n);
            }
            if let Some(leaf) = self.built.leaves.last_mut() {
                leaf.place = place;
            }
            if let Some(info) = self.built.info.get_mut(node.index()) {
                info.flow = Some(n);
                info.display = Some(style.display);
                info.floated = style.float != Float::None;
                info.leaves = first_leaf..self.built.leaves.len() as u32;
                info.flex_text = place.is_some();
            }
            return Some(n);
        }
        self.flush(node, run.take());

        let sized = self.replaced.own_style(self.tree, node);
        let n = match self.liked(style).filter(|_| !sized) {
            Some(like) => self
                .built
                .boxes
                .node_like(like, Kind::Element(node), &self.kids[base..]),
            None => {
                let ts = self.replaced.style(self.tree, node, self.styles, style, &ctx, &mut rel);
                self.built.boxes.set_calcs(node.index(), &ctx, &rel.calcs);
                if rel.viewport {
                    self.built.uses_viewport(node);
                }
                let n = self.built.boxes.node(ts, Kind::Element(node), &self.kids[base..]);
                if absolute(&rel) && !sized {
                    self.remember(style, n);
                }
                n
            }
        };
        self.kids.truncate(base);
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.flow = Some(n);
            info.display = Some(style.display);
            info.floated = style.float != Float::None;
            info.leaves = first_leaf..self.built.leaves.len() as u32;
            info.flex_text = place.is_some();
        }
        Some(n)
    }

    /// Turns a run of inline content into an anonymous text leaf, unless it is only collapsible whitespace.
    pub(crate) fn flush(&mut self, owner: NodeId, run: Option<(NodeId, NodeId)>) {
        let Some(run) = run else { return };
        let Some(c) = self.leaf_content(owner, run) else {
            return;
        };
        let styled = match self.anonymous {
            Some(like) => Styled::Like(like),
            None => Styled::Own(sprig_flow::Style::default()),
        };
        let n = self.new_leaf(owner, run, c, styled, Kind::Text);
        self.objects(n);
        self.anonymous.get_or_insert(n);
        self.kids.push(n);
    }

    /// Makes the boxes of the inline boxes in the text of leaf `n`, just made, its children.
    pub(crate) fn objects(&mut self, n: sprig_flow::NodeId) {
        if self.scratch.objects.is_empty() {
            return;
        }
        let mut objects = std::mem::take(&mut self.scratch.objects);
        let base = self.kids.len();
        for &o in &objects {
            if let Some(k) = self.element(o) {
                self.kids.push(k);
            }
        }
        self.built.boxes.set_children(n, &self.kids[base..]);
        self.kids.truncate(base);
        objects.clear();
        self.scratch.objects = objects;
    }

    /// A box styled from computed style `style` before, when its lengths were all absolute.
    pub(crate) fn liked(&self, style: &ComputedStyle) -> Option<sprig_flow::NodeId> {
        let key = std::ptr::from_ref(style) as usize;
        self.like.iter().flatten().find(|(k, _)| *k == key).map(|&(_, n)| n)
    }

    /// Remembers that box `n` was styled from computed style `style` alone.
    pub(crate) fn remember(&mut self, style: &ComputedStyle, n: sprig_flow::NodeId) {
        self.like.rotate_right(1);
        self.like[0] = Some((std::ptr::from_ref(style) as usize, n));
    }

    /// Makes a text leaf of `run` with its sprig-flow node, styled `style` and standing for `kind(leaf)`.
    pub(crate) fn new_leaf(
        &mut self,
        owner: NodeId,
        run: (NodeId, NodeId),
        c: LeafContent,
        style: Styled,
        kind: impl FnOnce(u32) -> Kind,
    ) -> sprig_flow::NodeId {
        let leaf = self.built.leaves.len();
        let mut next = Some(run.0);
        while let Some(n) = next {
            next = (n != run.1).then(|| self.tree.next_rendered(n)).flatten();
            if self.in_run(owner, n) {
                self.mark(n, leaf as u32);
            }
        }
        let n = match style {
            Styled::Own(style) => self.built.boxes.leaf(style, kind(leaf as u32)),
            Styled::Like(like) => self.built.boxes.leaf_like(like, kind(leaf as u32)),
        };
        self.built.leaves.push(Leaf {
            owner,
            node: n,
            run,
            content: c.content,
            stale: false,
            wrap: c.wrap,
            words: c.words,
            align: c.align,
            line_height: c.line_height,
            min_content: None,
            unwrapped: None,
            fresh: false,
            cached: false,
            retired: [None, None],
            cache: Measures::NONE,
            place: None,
            walked: Walked::NONE,
            read: NO_TEXT,
            dead: false,
            bands: None,
        });
        n
    }

    /// Whether `node`, a child of `owner`, is inline content that joins a leaf: text, or an inline element
    /// unless `owner` lays its children out as flex or grid items.
    pub(crate) fn in_run(&self, owner: NodeId, node: NodeId) -> bool {
        match &self.tree.node(node).kind {
            NodeKind::Text(_) => true,
            NodeKind::Element(_) => {
                let inline_runs = self
                    .styles
                    .get(owner)
                    .is_some_and(|s| matches!(s.display.inner(), Display::Block | Display::FlowRoot | Display::Inline));
                inline_runs && self.styles.get(node).is_some_and(joins_runs)
            }
            NodeKind::Document => false,
        }
    }

    /// The text and settings of a leaf made of `run`, or `None` if it's only collapsible whitespace.
    pub(crate) fn leaf_content(&mut self, owner: NodeId, run: (NodeId, NodeId)) -> Option<LeafContent> {
        let style = self.styles.get(owner).expect("owner style");
        let mut b = std::mem::take(&mut self.scratch);
        b.clear();
        let mut next = Some(run.0);
        while let Some(n) = next {
            next = (n != run.1).then(|| self.tree.next_rendered(n)).flatten();
            if self.in_run(owner, n) {
                self.inline(n, owner, &mut b);
            }
        }
        // Copied into a spare content: the builder keeps its buffers for the next leaf.
        let mut content = self.spare_content();
        let c = Arc::get_mut(&mut content).expect("not shared");
        b.finish_into(&mut c.runs);
        let blank = b.text.trim_matches(' ').is_empty();
        c.text.clear();
        c.text.push_str(&b.text);
        c.run_styles.clear();
        c.run_styles.extend_from_slice(&b.styles);
        c.spans.clear();
        c.spans.extend_from_slice(&b.spans);
        self.scratch = b;
        if blank {
            self.built.spare.push_front(content);
            return None;
        }
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let font_line_height = self.engine.metrics(choice.font).2;
        Some(LeafContent {
            content,
            wrap: matches!(style.white_space, WhiteSpace::Normal | WhiteSpace::PreWrap),
            words: Words::of(style),
            // Lines are set left to right: a right-to-left line starts at the right.
            align: match (style.text_align, style.direction) {
                (TextAlign::Left | TextAlign::LegacyLeft, _)
                | (TextAlign::Start, TextDirection::Ltr)
                | (TextAlign::End, TextDirection::Rtl) => sprig_text::TextAlign::Start,
                (TextAlign::Right | TextAlign::LegacyRight, _)
                | (TextAlign::End, TextDirection::Ltr)
                | (TextAlign::Start, TextDirection::Rtl) => sprig_text::TextAlign::End,
                (TextAlign::Center | TextAlign::LegacyCenter, _) => sprig_text::TextAlign::Center,
            },
            line_height: style.line_height_px(font_line_height),
        })
    }

    /// A leaf content to fill: a spare one nothing else holds, or a new one. One still held goes to the back, and
    /// the spares grow until the oldest are let go by the time they come round.
    pub(crate) fn spare_content(&mut self) -> Arc<InlineText> {
        match self.built.spare.pop_front() {
            Some(c) if Arc::strong_count(&c) == 1 && Arc::weak_count(&c) == 0 => c,
            Some(c) => {
                self.built.spare.push_back(c);
                Arc::default()
            }
            None => Arc::default(),
        }
    }

    /// Leaf `l`'s content when only the characters of its text changed, made without reading its run again: when
    /// nothing was restyled, and the leaf is one text node set in one run whose new text no white-space rule
    /// changes (see [`plain_text`]). It's the old content with the new text, as [`Builder::leaf_content`] would
    /// make it. `None` otherwise.
    pub(crate) fn retexted(&mut self, l: usize) -> Option<LeafContent> {
        if self.built.restyled {
            return None;
        }
        let leaf = &self.built.leaves[l];
        let (first, last) = leaf.run;
        let NodeKind::Text(t) = &self.tree.node(first).kind else {
            return None;
        };
        let old = &leaf.content;
        if first != last
            || old.runs.len() != 1
            || old.run_styles.len() != 1
            || !old.spans.is_empty()
            || !plain_text(t.as_bytes())
        {
            return None;
        }
        let (run, style) = (old.runs[0].clone(), old.run_styles[0]);
        // Text drawn in another case is made by reading it again.
        if self
            .styles
            .get(style.node)
            .is_none_or(|s| s.text_transform != TextTransform::None)
        {
            return None;
        }
        let (wrap, words, align, line_height) = (leaf.wrap, leaf.words, leaf.align, leaf.line_height);
        let mut content = self.spare_content();
        let c = Arc::get_mut(&mut content).expect("not shared");
        c.text.clear();
        c.text.push_small(t);
        c.runs.clear();
        c.runs.push(TextRun {
            range: 0..t.len(),
            ..run
        });
        c.run_styles.clear();
        c.run_styles.push(style);
        c.spans.clear();
        #[cfg(test)]
        {
            self.built.retexted += 1;
        }
        Some(LeafContent {
            content,
            wrap,
            words,
            align,
            line_height,
        })
    }

    /// Records that inline content (a node of a leaf's run, and what [`Builder::inline`] reads of it) is in
    /// `leaf`.
    pub(crate) fn mark(&mut self, node: NodeId, leaf: u32) {
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.leaf = Some(leaf);
        }
        let NodeKind::Element(e) = &self.tree.node(node).kind else {
            return;
        };
        let Some(style) = self.styles.get(node) else { return };
        if let Some(info) = self.built.info.get_mut(node.index()) {
            info.display = Some(style.display);
            info.floated = style.float != Float::None;
        }
        // What's in an inline box is its own, not the text's, as is a replaced element's.
        if style.display == Display::None
            || style.display.is_inline_box()
            || Some(e.tag) == self.br
            || self.replaced.is(self.tree, node)
        {
            return;
        }
        for child in self.tree.rendered(node) {
            self.mark(child, leaf);
        }
    }

    /// Appends one inline-level node (text or an inline element) to the leaf being built.
    pub(crate) fn inline(&mut self, node: NodeId, parent: NodeId, b: &mut InlineBuilder) {
        match &self.tree.node(node).kind {
            NodeKind::Text(t) => {
                let style = self.styles.get(parent).expect("parent style");
                let mut s = self.run_style(parent, style);
                s.0.align = b.align;
                b.text(t, style.white_space, style.text_transform, s);
            }
            NodeKind::Element(e) => {
                let Some(style) = self.styles.get(node) else { return };
                if style.display == Display::None {
                    return;
                }
                if Some(e.tag) == self.br {
                    let parent_style = self.styles.get(parent).expect("parent style");
                    let mut s = self.run_style(parent, parent_style);
                    s.0.align = b.align;
                    b.line_break(s);
                    return;
                }
                // An inline box is one object in the text, a box of its own laid out where the text puts it. So is
                // an inline replaced element (an `img`, `svg`, `canvas` or `lottie` made `inline`).
                if style.display.is_inline_box() || self.replaced.is(self.tree, node) {
                    let parent_style = self.styles.get(parent).expect("parent style");
                    let mut s = self.run_style(parent, parent_style);
                    s.0.align = b.align.within(self.own_align(style, parent_style, true));
                    b.inline_box(node, s);
                    return;
                }
                let (start, outer) = (b.text.len(), b.align);
                if style.vertical_align != VerticalAlign::Baseline {
                    let parent_style = self.styles.get(parent).expect("parent style");
                    b.align = outer.within(self.own_align(style, parent_style, false));
                }
                let [before, after] = self.inline_edges(style);
                if before != 0.0 {
                    b.edge(false, before);
                }
                for child in self.tree.rendered(node) {
                    self.inline(child, node, b);
                }
                if after != 0.0 {
                    b.edge(true, after);
                }
                b.align = outer;
                b.spans.push(InlineSpan {
                    node,
                    range: start..b.text.len(),
                });
            }
            NodeKind::Document => {}
        }
    }

    pub(crate) fn run_style(&mut self, node: NodeId, style: &ComputedStyle) -> (RunStyle, f32) {
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let run = RunStyle {
            node,
            font: choice.font,
            synthetic_italic: choice.synthetic_italic,
            letter_spacing: style.letter_spacing,
            align: RunAlign::default(),
        };
        (run, style.font_size)
    }

    /// What an inline element (`style`) puts before and after its text, in logical order: its margin, border and
    /// padding at its inline start and end. Percentages are of nothing, as the text is built before its width is
    /// known.
    fn inline_edges(&self, style: &ComputedStyle) -> [f32; 2] {
        let ctx = style.length_ctx(self.styles.root, (self.viewport.width, self.viewport.height));
        let side = |i: usize| {
            let margin = match style.margin[i] {
                LengthAuto::Length(l) => l.resolve(0.0, &ctx),
                LengthAuto::Auto => 0.0,
            };
            margin + style.border_px(i, &ctx) + style.padding[i].resolve(0.0, &ctx)
        };
        let (left, right) = (side(3), side(1));
        if style.direction == TextDirection::Rtl {
            [right, left]
        } else {
            [left, right]
        }
    }

    /// An element's own `vertical-align` (`style`), against its parent's baseline and font (`parent`): for an
    /// inline box (`boxed`), with the shares of its height left to when it's sized; for an element of text, worked
    /// out in its own font.
    fn own_align(&mut self, style: &ComputedStyle, parent: &ComputedStyle, boxed: bool) -> RunAlign {
        let mut metrics = |s: &ComputedStyle| {
            let choice = self
                .engine
                .choose(&s.font_family, s.font_weight, s.font_style == FontStyle::Italic);
            let (ascent, descent, line) = self.engine.metrics(choice.font);
            (ascent * s.font_size, descent * s.font_size, s.line_height_px(line))
        };
        let size = parent.font_size;
        let mut a = RunAlign::default();
        match style.vertical_align {
            VerticalAlign::Baseline => {}
            VerticalAlign::Sub => a.raise = -size / 5.0,
            VerticalAlign::Super => a.raise = size / 3.0,
            VerticalAlign::Px(px) => a.raise = px,
            VerticalAlign::Percent(p) => a.raise = p / 100.0 * metrics(style).2,
            // Half an x-height above the baseline, an x-height taken as half an em.
            VerticalAlign::Middle => {
                a.raise = 0.25 * size;
                a.ascent = -0.5;
                a.descent = 0.5;
            }
            VerticalAlign::TextTop => {
                a.raise = metrics(parent).0;
                a.ascent = -1.0;
            }
            VerticalAlign::TextBottom => {
                a.raise = -metrics(parent).1;
                a.descent = 1.0;
            }
            VerticalAlign::Top => a.edge = Edge::Top,
            VerticalAlign::Bottom => a.edge = Edge::Bottom,
        }
        if !boxed && (a.ascent != 0.0 || a.descent != 0.0) {
            let (ascent, descent, _) = metrics(style);
            a.raise += a.ascent * ascent + a.descent * descent;
            (a.ascent, a.descent) = (0.0, 0.0);
        }
        a
    }
}

/// Whether text reads the same under every `white-space`: printable ASCII and single spaces between words,
/// nothing to collapse, trim or expand. Not blank.
pub(crate) fn plain_text(b: &[u8]) -> bool {
    !b.is_empty()
        && b[0] != b' '
        && b[b.len() - 1] != b' '
        && b.iter().all(|&c| c.is_ascii_graphic() || c == b' ')
        && !b.windows(2).any(|w| w == b"  ")
}

/// Collects the text of an inline run, collapsing whitespace the way `white-space` asks.
#[derive(Default)]
pub(crate) struct InlineBuilder {
    pub(crate) text: String,
    /// Run starts: byte offset, style index and font size.
    pub(crate) starts: Vec<(usize, u32, f32)>,
    pub(crate) styles: Vec<RunStyle>,
    pub(crate) spans: Vec<InlineSpan>,
    /// Where its inline boxes are: the byte offset of each one's U+FFFC, in order.
    pub(crate) boxes: Vec<usize>,
    /// Its inline boxes' elements, in order, for the builder to make their boxes.
    pub(crate) objects: Vec<NodeId>,
    /// Whether a letter or digit came since the last whitespace, for `text-transform: capitalize`.
    pub(crate) in_word: bool,
    /// Where the inline elements it's in put its text up and down (`vertical-align`), added up.
    pub(crate) align: RunAlign,
    /// The inline elements' edges ([`TextRun::edges`]): at which byte, whether it's an end edge, and how wide.
    pub(crate) edges: Vec<(usize, bool, f32)>,
}

impl InlineBuilder {
    pub(crate) fn begin(&mut self, (s, size): (RunStyle, f32)) {
        let i = match self.styles.iter().position(|x| *x == s) {
            Some(i) => i,
            None => {
                self.styles.push(s);
                self.styles.len() - 1
            }
        } as u32;
        let at = self.text.len();
        match self.starts.last_mut() {
            Some(last) if last.1 == i && last.2 == size => {}
            Some(last) if last.0 == at => *last = (at, i, size),
            _ => self.starts.push((at, i, size)),
        }
    }

    pub(crate) fn text(&mut self, t: &str, ws: WhiteSpace, case: TextTransform, style: (RunStyle, f32)) {
        self.begin(style);
        match ws {
            WhiteSpace::Normal | WhiteSpace::NoWrap => {
                for c in t.chars() {
                    if c.is_ascii_whitespace() {
                        self.in_word = false;
                        if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
                            self.text.push(' ');
                        }
                    } else {
                        case.push(c, &mut self.in_word, &mut self.text);
                    }
                }
            }
            WhiteSpace::Pre | WhiteSpace::PreWrap => {
                for c in t.chars() {
                    match c {
                        '\r' => {}
                        '\t' => {
                            self.in_word = false;
                            self.text.push_str("        ");
                        }
                        c if c.is_whitespace() => {
                            self.in_word = false;
                            self.text.push(c);
                        }
                        c => case.push(c, &mut self.in_word, &mut self.text),
                    }
                }
            }
        }
    }

    /// An inline box, in the font and size of the text it's in (its line is at least as tall as that text's): a
    /// U+FFFC that is a run of its own.
    pub(crate) fn inline_box(&mut self, node: NodeId, style: (RunStyle, f32)) {
        self.begin(style);
        self.objects.push(node);
        self.boxes.push(self.text.len());
        self.text.push(OBJECT);
        self.in_word = false;
    }

    pub(crate) fn line_break(&mut self, style: (RunStyle, f32)) {
        if self.text.ends_with(' ') {
            self.text.pop();
            // What was marked after the space is where it was.
            let len = self.text.len();
            for s in &mut self.starts {
                s.0 = s.0.min(len);
            }
            for e in &mut self.edges {
                e.0 = e.0.min(len);
            }
        }
        self.begin(style);
        self.text.push('\n');
        self.in_word = false;
    }

    pub(crate) fn clear(&mut self) {
        self.in_word = false;
        self.align = RunAlign::default();
        self.text.clear();
        self.starts.clear();
        self.styles.clear();
        self.spans.clear();
        self.boxes.clear();
        self.objects.clear();
        self.edges.clear();
    }

    /// An inline element's start (or `end`) edge, `width` wide, where the text is: a run starts (or ends) there.
    pub(crate) fn edge(&mut self, end: bool, width: f32) {
        let at = self.text.len();
        self.edges.push((at, end, width));
        if let Some(&last) = self.starts.last()
            && last.0 < at
        {
            self.starts.push((at, last.1, last.2));
        }
    }

    /// Ends the text (trailing spaces collapse away) and writes its runs into `runs`.
    pub(crate) fn finish_into(&mut self, runs: &mut Few<TextRun>) {
        while self.text.ends_with(' ') {
            self.text.pop();
        }
        let len = self.text.len();
        runs.clear();
        let mut boxes = self.boxes.iter().copied().peekable();
        let edges = &self.edges;
        // The edges a run of bytes `range` starts and ends with.
        let edged = |range: &Range<usize>| {
            let mut e = [0.0; 2];
            for &(at, end, width) in edges {
                if (!end && at == range.start) || (end && at.min(len) == range.end) {
                    e[end as usize] += width;
                }
            }
            e
        };
        for (k, &(start, style, size)) in self.starts.iter().enumerate() {
            let start = start.min(len);
            let end = self.starts.get(k + 1).map_or(len, |n| n.0.min(len));
            if start < end {
                let s = &self.styles[style as usize];
                let run = |range: Range<usize>, inline_box| TextRun {
                    edges: if edges.is_empty() { [0.0; 2] } else { edged(&range) },
                    range,
                    font: s.font,
                    size,
                    style,
                    letter_spacing: s.letter_spacing,
                    inline_box,
                    vertical_align: s.align.text(),
                };
                // Each inline box is a run of its own, sized when it's laid out.
                let mut at = start;
                while let Some(b) = boxes.next_if(|&b| b < end) {
                    if at < b {
                        runs.push(run(at..b, None));
                    }
                    at = b + OBJECT.len_utf8();
                    runs.push(run(b..at, Some(Box::default())));
                }
                if at < end {
                    runs.push(run(at..end, None));
                }
            }
        }
        for s in &mut self.spans {
            s.range = s.range.start.min(len)..s.range.end.min(len);
        }
    }
}

/// A length as sprig-flow takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lp {
    Px(f32),
    /// A fraction of the basis.
    Fraction(f32),
    Calc(sprig_flow::CalcHandle),
}
