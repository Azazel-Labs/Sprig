//! What a layout keeps between frames, and how a change is laid out again in place.

use super::*;

impl Built {
    pub(crate) fn new(
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        plain_flex: bool,
        old: Option<Built>,
    ) -> Built {
        // A tree built before is cleared and filled again, its leaves' contents kept to fill.
        let (
            mut boxes,
            mut leaves,
            mut spare,
            mut info,
            dirty,
            replay,
            mut viewport_boxes,
            splice_kids,
            splice_parents,
            splice_built,
        ) = match old {
            Some(b) => (
                b.boxes,
                b.leaves,
                b.spare,
                b.info,
                b.dirty,
                b.replay,
                b.viewport_boxes,
                b.splice_kids,
                b.splice_parents,
                b.splice_built,
            ),
            None => Default::default(),
        };
        boxes.clear();
        viewport_boxes.clear();
        // But for the shared content of the leaves a splice let go of.
        for leaf in leaves.drain(..) {
            if !leaf.dead && spare.len() < SPARE_TEXTS {
                spare.push_back(leaf.content);
            }
        }
        info.clear();
        info.resize(tree.capacity(), NodeInfo::default());
        // At most a box per element and one for the document; text joins the box it's in. A first build expects at
        // most about a leaf per text (most elements hold one text or none): room made once rather than grown into,
        // and the text engine's for as many paragraphs. The boxes that don't hold a text mostly hold others, and
        // take a cache (a few more for those that hold both).
        let (boxes_at_most, texts) = (tree.elements() + 1, tree.len().saturating_sub(tree.elements() + 1));
        boxes.reserve(
            boxes_at_most,
            boxes_at_most.saturating_sub(texts) + boxes_at_most / 32 + 8,
        );
        if leaves.capacity() == 0 {
            leaves.reserve(texts);
            engine.reserve(texts);
        }
        // The document node is the initial containing block.
        let doc = boxes.leaf(doc_style(viewport), Kind::Document);
        let mut built = Built {
            boxes,
            doc,
            leaves,
            spare,
            info,
            viewport,
            root: styles.root,
            plain_flex,
            dirty,
            replay,
            moved: true,
            restyled: true,
            viewport_boxes,
            inline: InlineBuilder::default(),
            dead: 0,
            splice_kids,
            splice_parents,
            splice_built,
            empty: Arc::default(),
            #[cfg(test)]
            kept: 0,
            #[cfg(test)]
            enveloped: 0,
            #[cfg(test)]
            retexted: 0,
            #[cfg(test)]
            laned: 0,
        };
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced: Replaced::new(atoms),
            built: &mut built,
            kids: Vec::new(),
            scratch: InlineBuilder::default(),
            like: [None; LIKE],
            anonymous: None,
        };
        for child in tree.children(tree.root()) {
            if let Some(n) = b.element(child) {
                b.kids.push(n);
            }
        }
        let kids = std::mem::take(&mut b.kids);
        built.boxes.set_children(doc, &kids);
        built
    }

    /// Notes that element `n`'s sprig-flow style has a length in viewport units.
    pub(crate) fn uses_viewport(&mut self, n: NodeId) {
        if let Some(info) = self.info.get_mut(n.index())
            && !info.viewport
        {
            info.viewport = true;
            self.viewport_boxes.push(n);
        }
    }
}

impl Built {
    /// [`Layouter::splice`]'s work on the kept tree. False when it can't be done in place.
    pub(crate) fn splice(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        splice: Splice<'_>,
    ) -> bool {
        if self.root != styles.root || self.viewport != viewport {
            return false;
        }
        if self.info.len() < tree.capacity() {
            self.info.resize(tree.capacity(), NodeInfo::default());
        }
        // What the removed nodes had goes: nothing reaches their boxes once their parents' children are made again.
        for &n in splice.removed {
            let Some(info) = self.info.get_mut(n.index()) else {
                continue;
            };
            let info = std::mem::take(info);
            if info.viewport {
                self.viewport_boxes.retain(|&v| v != n);
            }
            let boxed = info.flow.map(|f| self.boxes.kind(f));
            if info.flow.is_some() {
                self.dead += 1;
            }
            // A text box's leaf is its box, counted once; an anonymous text leaf is a box of its own.
            let (leaf, own_box) = match boxed {
                Some(Kind::TextBox(_, l)) => (Some(l), false),
                _ => (info.leaf, true),
            };
            if let Some(l) = leaf {
                let leaf = &mut self.leaves[l as usize];
                if !leaf.dead {
                    leaf.dead = true;
                    leaf.forget(engine);
                    let content = std::mem::replace(&mut leaf.content, self.empty.clone());
                    if self.spare.len() < SPARE_TEXTS {
                        self.spare.push_back(content);
                    }
                    leaf.unwrapped = None;
                    leaf.retired = [None, None];
                    self.dead += usize::from(own_box);
                }
            }
        }
        if self.dead * 2 > self.boxes.len() {
            return false;
        }
        let replaced = Replaced::new(atoms);
        let mut parents = std::mem::take(&mut self.splice_parents);
        parents.clear();
        parents.extend(
            splice
                .parents
                .iter()
                .filter(|&&p| tree.get(p).is_some())
                .map(|&p| (tree.ancestors(p).count(), p)),
        );
        parents.sort_unstable();
        parents.dedup();
        let mut kids = std::mem::take(&mut self.splice_kids);
        let built_kids = std::mem::take(&mut self.splice_built);
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced,
            scratch: std::mem::take(&mut self.inline),
            built: self,
            kids: built_kids,
            like: [None; LIKE],
            anonymous: None,
        };
        let mut ok = true;
        'parents: for &(_, p) in &parents {
            // What isn't laid out has no children to make: an element not rendered, or a replaced element's (an
            // svg's drawing).
            let Some(style) = styles.get(p).filter(|s| s.display != Display::None) else {
                continue;
            };
            if replaced.is(tree, p) || tree.ancestors(p).any(|a| replaced.is(tree, a)) {
                continue;
            }
            let Some(flow) = b.built.info[p.index()].flow else {
                ok = false;
                break;
            };
            if !matches!(b.built.boxes.kind(flow), Kind::Element(e) if e == p) {
                ok = false;
                break;
            }
            // Only children that are boxes of their own: inline content would join or leave a leaf.
            let inline_runs = matches!(
                style.display.inner(),
                Display::Block | Display::FlowRoot | Display::Inline
            );
            let collapses = matches!(style.white_space, WhiteSpace::Normal | WhiteSpace::NoWrap);
            kids.clear();
            for child in tree.rendered(p) {
                if let NodeKind::Text(t) = &tree.node(child).kind {
                    if !collapses || !t.bytes().all(|c| c.is_ascii_whitespace()) {
                        ok = false;
                        break 'parents;
                    }
                    continue;
                }
                let child_style = styles.get(child);
                if inline_runs && child_style.is_some_and(joins_runs) {
                    ok = false;
                    break 'parents;
                }
                if child_style.is_none_or(|s| s.display == Display::None) {
                    continue;
                }
                let kept = b.built.info[child.index()]
                    .flow
                    .filter(|&f| matches!(b.built.boxes.kind(f), Kind::Element(e) | Kind::TextBox(e, _) if e == child));
                if let Some(f) = kept.or_else(|| b.element(child)) {
                    kids.push(f);
                }
            }
            b.built.boxes.set_children(flow, &kids);
        }
        b.built.inline = std::mem::take(&mut b.scratch);
        let mut built = std::mem::take(&mut b.kids);
        built.clear();
        self.splice_built = built;
        kids.clear();
        self.splice_kids = kids;
        self.splice_parents = parents;
        self.moved = true;
        self.restyled = true;
        ok
    }

    /// Takes in `changed` in place. Returns false if it can't, and everything must be built again.
    pub(crate) fn update(
        &mut self,
        tree: &Tree,
        atoms: &Atoms,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: &[NodeId],
    ) -> bool {
        if self.info.len() != tree.capacity() || self.root != styles.root {
            return false;
        }
        self.moved = false;
        self.restyled = false;
        if self.viewport != viewport {
            if styles.viewport_dependent {
                return false;
            }
            self.boxes.set_style(self.doc, doc_style(viewport));
            self.viewport = viewport;
            self.moved = true;
            self.restyled = true;
            let replaced = Replaced::new(atoms);
            let mut rel = Relative::default();
            for &n in &self.viewport_boxes {
                let (Some(style), Some(t)) = (styles.get(n), self.info.get(n.index()).and_then(|i| i.flow)) else {
                    return false;
                };
                let ctx = style.length_ctx(styles.root, (viewport.width, viewport.height));
                rel.calcs.clear();
                let ts = replaced.style(tree, n, styles, style, &ctx, &mut rel);
                self.boxes.set_calcs(n.index(), &ctx, &rel.calcs);
                self.boxes.set_style(t, ts);
            }
        }
        let mut dirty = std::mem::take(&mut self.dirty);
        dirty.clear();
        for &n in changed {
            let Some(info) = self.info.get(n.index()) else {
                return false;
            };
            match &tree.node(n).kind {
                NodeKind::Text(_) => match info.leaf {
                    Some(l) => dirty.push(l),
                    None => return false,
                },
                NodeKind::Element(_) => {
                    let Some(style) = styles.get(n) else { return false };
                    let flex_text = !self.plain_flex && flex_place(style).is_some();
                    if info.display != Some(style.display)
                        || info.floated != (style.float != Float::None)
                        || info.flex_text != flex_text
                    {
                        return false;
                    }
                    if let Some(l) = info.leaf {
                        dirty.push(l);
                    }
                    self.moved = true;
                    self.restyled = true;
                    let mut viewport_lengths = false;
                    if let Some(t) = info.flow {
                        let ctx = style.length_ctx(styles.root, (viewport.width, viewport.height));
                        let mut rel = Relative::default();
                        let ts = Replaced::new(atoms).style(tree, n, styles, style, &ctx, &mut rel);
                        self.boxes.set_calcs(n.index(), &ctx, &rel.calcs);
                        self.boxes.set_style(t, ts);
                        viewport_lengths = rel.viewport;
                        dirty.extend(info.leaves.clone().filter(|&l| self.leaves[l as usize].owner == n));
                    }
                    if info.leaf.is_none() && info.flow.is_none() {
                        return false;
                    }
                    if viewport_lengths {
                        self.uses_viewport(n);
                    }
                }
                NodeKind::Document => return false,
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        let mut b = Builder {
            tree,
            styles,
            engine,
            viewport,
            br: atoms.get("br"),
            replaced: Replaced::new(atoms),
            scratch: std::mem::take(&mut self.inline),
            built: self,
            kids: Vec::new(),
            like: [None; LIKE],
            anonymous: None,
        };
        for &l in &dirty {
            let leaf = &b.built.leaves[l as usize];
            let (owner, run) = (leaf.owner, leaf.run);
            let content = match b.retexted(l as usize) {
                Some(c) => Some(c),
                None => b.leaf_content(owner, run),
            };
            let leaf = &mut b.built.leaves[l as usize];
            // A leaf that's now only collapsible whitespace goes away: that's a new tree.
            let Some(content) = content else { return false };
            leaf.forget(b.engine);
            leaf.set(content, &mut b.built.spare);
            if leaf.place.is_some() {
                leaf.place = b.styles.get(owner).and_then(flex_place);
            }
        }
        b.built.inline = std::mem::take(&mut b.scratch);
        // A leaf whose new content answers what it was asked as the old did moves nothing; the rest are measured
        // again, with the boxes holding them. Either way, what it's asked is kept from now on.
        for &l in &dirty {
            let node = self.leaves[l as usize].node;
            if !self.neutral(l as usize, engine) {
                self.boxes.mark_dirty(node);
                self.moved = true;
            }
            self.boxes.watch(node);
        }
        self.replay.grids.clear();
        self.dirty = dirty;
        true
    }

    /// Whether leaf `l`'s new content leaves every box where it was. It does when the leaf answers everything it
    /// was asked since it was last measured from scratch as it did, or with a min- or max-content width that
    /// still fits its grid column (see [`grid_column`]): every box was laid out from those answers. Then the
    /// leaf takes its new answers, and the boxes holding it keep what they measured.
    pub(crate) fn neutral(&mut self, l: usize, engine: &mut TextEngine) -> bool {
        let Built {
            boxes, leaves, replay, ..
        } = self;
        let node = leaves[l].node;
        // Text around inline boxes places them, and text beside floats is set by where they are: it's laid out
        // again with them.
        if !boxes.kids_of(node).is_empty() || leaves[l].bands.is_some() {
            return false;
        }
        // Text within what its records answer, as they did for the text before, answers them alike: they're
        // left as they are, rather than asked again one by one.
        if let Some(e) = boxes.envelope(node) {
            let limit = (e.width < f32::INFINITY).then_some(e.width);
            let leaf = &mut leaves[l];
            let within = leaf.place.is_none()
                && leaf
                    .fitting(engine, limit)
                    .is_some_and(|p| p.height == e.height && e.column.is_none_or(|c| p.content_width <= c));
            if within {
                boxes.kept_answers(node);
                #[cfg(test)]
                {
                    self.kept += 1;
                    self.enveloped += 1;
                }
                return true;
            }
        }
        let Some(asked) = boxes.asked(node) else {
            return false;
        };
        let (kind, style) = (boxes.kind(node), boxes.style(node));
        replay.answers.clear();
        let mut column = None;
        // Records asking for a width the text picks itself are answered from its unwrapped paragraph: asked
        // first, new text of another width is found out before a record asking for a width wraps it there.
        let unwrapped = |input: &sprig_flow::LayoutInput| {
            intrinsic_width(input)
                || input.known_dimensions.width.is_none()
                    && matches!(input.available_space.width, AvailableSpace::MaxContent)
        };
        for (input, old) in asked.filter(|(input, _)| unwrapped(input)) {
            let new = measure_box(leaves, engine, *input, kind, style, &[]);
            if new != old
                && !(intrinsic_width(input)
                    && column
                        .get_or_insert_with(|| grid_column(boxes, node, &mut replay.grids))
                        .is_some_and(|w| new.size.width <= w))
            {
                return false;
            }
        }
        let asked = boxes.asked(node).expect("it has records");
        // What the records ask, for the envelope: the narrowest width given, and whether any asks for a width
        // its column holds. A record that asks anything else answers with the text's own width.
        let (mut width, mut intrinsic, mut enclosed) = (f32::INFINITY, false, true);
        for (input, old) in asked {
            let new = measure_box(leaves, engine, *input, kind, style, &[]);
            let mut fits = || {
                let width = *column.get_or_insert_with(|| grid_column(boxes, node, &mut replay.grids));
                width.is_some_and(|w| new.size.width <= w)
            };
            if new != old && !(intrinsic_width(input) && fits()) {
                return false;
            }
            if intrinsic_width(input) {
                intrinsic = true;
            } else if let Some(w) = input.known_dimensions.width {
                width = width.min(w);
            } else {
                enclosed = false;
            }
            replay.answers.push(new);
        }
        // The envelope holds where the text stays on one line in a plain box, so that every answer is its
        // line's height, a width it was given, or (within its column) its own width.
        let plain = match kind {
            Kind::Text(_) => true,
            Kind::TextBox(..) => plain_style(style).is_some(),
            _ => false,
        };
        boxes.answered(node, &mut replay.answers);
        let column = match intrinsic {
            true => column.unwrap_or_else(|| grid_column(boxes, node, &mut replay.grids)),
            false => None,
        };
        let leaf = &mut leaves[l];
        let envelope = (enclosed && plain && leaf.place.is_none() && (!intrinsic || column.is_some()))
            .then(|| leaf.fitting(engine, (width < f32::INFINITY).then_some(width)))
            .flatten()
            .map(|p| boxes::Envelope {
                height: p.height,
                width,
                column,
            });
        boxes.set_envelope(node, envelope);
        #[cfg(test)]
        {
            self.kept += 1;
        }
        true
    }

    /// Lays the box tree out in its viewport.
    pub(crate) fn lay_out_boxes(&mut self, engine: &mut TextEngine) {
        let viewport = self.viewport;
        let avail = sprig_flow::Size {
            width: AvailableSpace::Definite(viewport.width),
            height: if viewport.auto_height {
                AvailableSpace::MaxContent
            } else {
                AvailableSpace::Definite(viewport.height)
            },
        };
        let measure = Measurer {
            leaves: &mut self.leaves,
            engine,
        };
        self.boxes.compute(self.doc, avail, measure);
    }

    /// Computes the layout and reads it out.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compute(
        &mut self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        mut out: LayoutResult,
        (flow, positioned, lifted): (&mut Vec<Item>, &mut Vec<Item>, &mut Vec<Lift>),
        last: &mut [TextLayout],
    ) -> LayoutResult {
        self.lay_out_boxes(engine);
        out.boxes.clear();
        // Nearly a box laid out per box, so a first readout doesn't grow the list over and over.
        out.boxes.reserve(self.boxes.len());
        // The texts are written over in place (see [`Walk::text`]), and what's left over dropped after.
        out.items.clear();
        // A text laid out per leaf, and an item per box and per text, likewise.
        out.texts.reserve(self.leaves.len().saturating_sub(out.texts.len()));
        out.items.reserve(self.boxes.len() + self.leaves.len());
        out.by_node.clear();
        out.by_node.resize(tree.capacity(), None);
        flow.clear();
        positioned.clear();
        lifted.clear();
        for leaf in &mut self.leaves {
            leaf.walked = Walked::NONE;
        }
        let mut walk = Walk {
            boxes: &self.boxes,
            leaves: &mut self.leaves,
            engine: &mut *engine,
            styles,
            out: &mut out,
            flow,
            positioned,
            lifted,
            bottom: 0.0,
            was: 0.0,
            depth: 0,
            clipped: false,
            texts: 0,
            last,
        };
        let top = walk.collect(self.doc, (0.0, 0.0), true);
        let bottom = walk.bottom;
        let texts = walk.texts;
        out.texts.truncate(texts);
        out.top = top;
        // Every paragraph on the page was just laid out: the engine can forget the rest.
        engine.trim();
        let doc_height = self.boxes.layout(self.doc).size.height;
        out.size = (
            viewport.width,
            if viewport.auto_height {
                doc_height.max(bottom).ceil()
            } else {
                viewport.height
            },
        );
        out
    }
}

/// Lays out the leaves' text for [`Boxes::compute`].
struct Measurer<'a> {
    leaves: &'a mut [Leaf],
    engine: &'a mut TextEngine,
}

impl Measurer<'_> {
    /// Leaf `kind`'s text, and the engine to lay it out with.
    fn of(&mut self, kind: Kind) -> Option<(&mut Leaf, &mut TextEngine)> {
        match kind {
            Kind::Text(l) | Kind::TextBox(_, l) => Some((self.leaves.get_mut(l as usize)?, &mut *self.engine)),
            _ => None,
        }
    }
}

impl boxes::Measure for Measurer<'_> {
    fn leaf(
        &mut self,
        inputs: sprig_flow::LayoutInput,
        kind: Kind,
        style: &sprig_flow::Style,
        bands: &[sprig_text::Band],
    ) -> (sprig_flow::LayoutOutput, f32) {
        let output = measure_box(self.leaves, self.engine, inputs, kind, style, bands);
        let performed = inputs.run_mode == sprig_flow::RunMode::PerformLayout;
        if performed && let Some((leaf, _)) = self.of(kind) {
            leaf.bands = (!bands.is_empty()).then(|| bands.into());
        }
        let from = match inputs.run_mode {
            // Beside floats, it lays out by where it is, not by its width alone.
            _ if !bands.is_empty() => f32::INFINITY,
            sprig_flow::RunMode::PerformLayout => stretch_from(self.leaves, self.engine, &inputs, kind, style),
            _ => f32::INFINITY,
        };
        (output, from)
    }

    fn text(
        &mut self,
        kind: Kind,
        boxes: &[sprig_text::InlineBox],
        known: sprig_flow::Size<Option<f32>>,
        avail: sprig_flow::Size<AvailableSpace>,
        width_only: bool,
    ) -> sprig_flow::Size<f32> {
        let Some((leaf, engine)) = self.of(kind) else {
            return sprig_flow::Size::ZERO;
        };
        leaf.set_boxes(boxes);
        leaf.measure(engine, known, avail, width_only, &[])
    }

    fn places(
        &mut self,
        kind: Kind,
        boxes: &[sprig_text::InlineBox],
        width: f32,
        out: &mut Vec<sprig_flow::Point<f32>>,
    ) {
        out.clear();
        if let Some((leaf, engine)) = self.of(kind) {
            leaf.set_boxes(boxes);
            leaf.places(engine, width, out);
        }
    }

    fn baselines(&mut self, kind: Kind, width: f32) -> Option<(f32, f32)> {
        let (leaf, engine) = self.of(kind)?;
        leaf.baselines(engine, width)
    }

    fn box_align(&mut self, kind: Kind, i: usize) -> (f32, f32) {
        let Some((leaf, _)) = self.of(kind) else {
            return (0.0, 0.0);
        };
        let c = &leaf.content;
        let run = c.runs.iter().filter(|r| r.inline_box.is_some()).nth(i);
        run.and_then(|r| c.run_styles.get(r.style as usize))
            .map_or((0.0, 0.0), |s| (s.align.ascent, s.align.descent))
    }
}
