//! Building frames: a fresh one, or an update that repaints only what changed.

use super::*;

impl Document {
    /// Computes styles, lays out and paints, from scratch.
    pub fn frame(&mut self, viewport: Viewport) -> Frame {
        self.sync_selects();
        self.sync_areas();
        self.run(viewport, false).0
    }

    /// Brings the live frame up to date with every change since the last update, for `viewport`, and returns
    /// what changed in its display list. The first update, and any after a style sheet or font was added,
    /// runs the whole pipeline.
    ///
    /// It also starts the next frame's [`Document::events`], and lists where animations got to in
    /// [`Document::animation_events`].
    pub fn update(&mut self, viewport: Viewport) -> Damage {
        self.sync_focus_domain();
        self.next_frame_events();
        self.next_frame_drops();
        self.sync_selects();
        self.sync_areas();
        let mut damage = self.update_pass(viewport);
        // Carets and on-screen keyboards go where the text and fields were laid out, and an open select's list
        // under it: translates, painted by a second pass with nothing to restyle or lay out but a selection's
        // width.
        let marks = self.fields.placing() && self.place_marks();
        let pickers = self.selects.any_open() && self.place_pickers();
        if marks || pickers {
            damage = field::join(damage, self.update_pass(viewport));
        }
        damage
    }

    pub(crate) fn update_pass(&mut self, viewport: Viewport) -> Damage {
        let mut work = std::mem::take(&mut self.work);
        std::mem::swap(&mut self.restyle, &mut work.roots);
        self.restyle_at.clear();
        std::mem::swap(&mut self.texts_changed, &mut work.texts_changed);
        std::mem::swap(&mut self.svgs_changed, &mut work.svgs_changed);
        std::mem::swap(&mut self.scrolled, &mut work.scrolled);
        std::mem::swap(&mut self.translated, &mut work.translated);
        work.translated.sort_unstable();
        work.translated.dedup();
        std::mem::swap(&mut self.repainted, &mut work.repainted);
        work.repainted.sort_unstable();
        work.repainted.dedup();
        let damage = self.update_with(viewport, &mut work);
        work.clear();
        self.work = work;
        damage
    }

    /// [`Document::update`]'s work, with the changes it takes in and its lists.
    pub(crate) fn update_with(&mut self, viewport: Viewport, work: &mut UpdateWork) -> Damage {
        let UpdateWork {
            roots,
            texts_changed,
            svgs_changed,
            scrolled,
            translated,
            repainted,
            moved,
            nodes,
            recolored,
            texts,
            changes,
            path,
            tied: _,
        } = work;
        let Some((frame, paint_index)) = self
            .current
            .as_mut()
            .filter(|_| self.index.is_some() && !self.restructured)
        else {
            self.current = Some(self.run(viewport, true));
            return Damage::Full;
        };
        let resized = frame.viewport != viewport;
        if resized && frame.styles.viewport_dependent {
            self.current = Some(self.run(viewport, true));
            return Damage::Full;
        }
        // What was added or moved is styled whole. When a selector tests where a child is among its siblings, so
        // are the elements it was added to if one tests it of an ancestor; if selectors test it only of the
        // element they style, each child of theirs is matched again, and its subtree restyled as its style says.
        let spliced = !self.splices.is_empty();
        if spliced {
            let index = self.index.as_ref().expect("the rule index");
            let (positional, deep) = (index.positional(), index.positional_ancestors());
            let parents: &[NodeId] = if positional && deep { &self.splices.parents } else { &[] };
            for &node in self.splices.inserted.iter().chain(&self.splices.moved).chain(parents) {
                if self.tree.element(node).is_none() {
                    continue;
                }
                match roots.iter_mut().find(|r| r.node == node) {
                    Some(r) => r.deep = true,
                    None => roots.push(RestyleRoot { node, deep: true }),
                }
            }
            self.splices.inserted.sort_unstable();
            if positional && !deep {
                for &p in &self.splices.parents {
                    if self.tree.get(p).is_none() {
                        continue;
                    }
                    for node in self.tree.children(p) {
                        // What was added is styled whole already; anything else in twice is only styled twice.
                        if self.tree.element(node).is_some() && self.splices.inserted.binary_search(&node).is_err() {
                            roots.push(RestyleRoot { node, deep: false });
                        }
                    }
                }
            }
        }
        if !roots.is_empty() {
            sprig_style::restyle_into(
                CascadeInput {
                    tree: &self.tree,
                    atoms: &mut self.atoms,
                    sheets: &self.sheets,
                    index: self.index.as_ref().expect("the rule index"),
                    source: self.page,
                    viewport: (viewport.width, viewport.height),
                },
                &mut frame.styles,
                roots,
                &mut frame.diagnostics,
                changes,
            );
        }
        // Generated boxes follow their elements' new styles; one made or taken away is a splice.
        if !frame.styles.generated.is_empty() || self.tree.has_generated() {
            let restyled: Vec<NodeId> = changes.iter().map(|c| c.node).collect();
            generated::sync(
                &mut self.tree,
                &mut self.atoms,
                &mut frame.styles,
                &restyled,
                Some(generated::Changed {
                    splices: &mut self.splices,
                    changes,
                    texts: texts_changed,
                }),
            );
        }
        let spliced = !self.splices.is_empty();
        // Keyframe animations start, change or stop with the styles, and end with the clock; so do transitions.
        // The boxes whose drawing that changes (painted or not, in a layer or not) are painted again.
        let animated = (!changes.is_empty() || !self.animating.idle(&self.media))
            && self.animating.sync(
                &mut self.media,
                &animate::Ctx {
                    styles: &frame.styles,
                    sheets: &self.sheets,
                    tree: &self.tree,
                    viewport: (viewport.width, viewport.height),
                    layout: &frame.layout,
                },
                changes.iter().map(|c| c.node),
                translated,
            );
        let mut from = std::mem::take(&mut frame.styles.transition_from);
        let transitioned = animated
            | (!from.is_empty() || !self.media.tracks.is_empty() || !self.media.ramps.is_empty())
            && transition(
                &mut self.media,
                &frame.styles,
                &frame.layout,
                (viewport.width, viewport.height),
                &mut from,
                !changes.is_empty(),
                translated,
            );
        frame.styles.transition_from = from;
        // A restyled box may clip what it didn't: what scrolled containers' content reaches is measured again.
        if !changes.is_empty() {
            self.extents.clear();
            self.extents_stale = true;
        }
        // What layout has to take in: styles that change it (or that appeared or went away), and text; but for
        // what was added, which is laid out from its new styles and text.
        moved.extend(changes.iter().filter(|c| c.layout).map(|c| c.node));
        moved.append(texts_changed);
        if spliced {
            let (tree, inserted) = (&self.tree, &self.splices.inserted);
            moved.retain(|&n| {
                !std::iter::once(n)
                    .chain(tree.ancestors(n))
                    .any(|a| inserted.binary_search(&a).is_ok())
            });
        }
        let relayout = resized || spliced || !moved.is_empty();
        let size = (viewport.width, viewport.height);
        // What paint has to redo: the restyled elements, and what moved.
        nodes.extend(changes.iter().map(|c| c.node));
        // What's drawn in an svg is painted with the svg's box (in a document with one).
        if self.has_svg
            && let Some(svg) = self.atoms.get("svg")
        {
            svg_roots(&self.tree, svg, nodes, path, svgs_changed);
            // What reads from an svg (a use, a clip path, a gradient) is repainted when any svg changes.
            let readers = paint_index.readers();
            if !readers.is_empty()
                && svgs_changed
                    .iter()
                    .any(|&n| self.tree.element(n).is_some_and(|e| e.tag == svg))
            {
                nodes.extend_from_slice(readers);
            }
        }
        // Moved boxes are repainted as restyled ones are.
        let restyled = !changes.is_empty()
            || !svgs_changed.is_empty()
            || !translated.is_empty()
            || !repainted.is_empty()
            || transitioned;
        // Boxes restyled in their colors alone, laid out where they were, are recolored in place (paint tells apart
        // those a translate or a transition moved, which may give them a transform).
        if !relayout && svgs_changed.is_empty() && scrolled.is_empty() {
            recolored.extend(
                changes
                    .iter()
                    .filter(|c| c.recolor && repainted.binary_search(&c.node).is_err())
                    .map(|c| c.node),
            );
            recolored.sort_unstable();
        }
        nodes.append(translated);
        nodes.append(repainted);
        let mut patchable = true;
        // Whether the list took the layout's new shape in a splice: then the whole list is new to a renderer.
        let mut reshaped = false;
        // Whether the layout was made again rather than changed in place.
        let mut replaced = false;
        if relayout {
            self.scroll_ranges.clear();
            frame.viewport = viewport;
            // Structure edits are spliced into the layout tree (or it's built again).
            if spliced {
                let splice = sprig_layout::Splice {
                    parents: &self.splices.parents,
                    removed: &self.splices.removed,
                };
                self.layouter.splice(
                    &self.tree,
                    &self.atoms,
                    &frame.styles,
                    &mut self.engine,
                    viewport,
                    splice,
                    &mut frame.layout,
                );
                self.splices.clear();
            }
            // Texts that move nothing are laid out again in place; anything else makes a new layout, compared
            // with the old for what moved.
            let boxes = nodes.len();
            match self.layouter.update(
                &self.tree,
                &self.atoms,
                &frame.styles,
                &mut self.engine,
                viewport,
                moved,
                &mut frame.layout,
                nodes,
                texts,
            ) {
                Some(layout) => {
                    replaced = true;
                    let old = std::mem::replace(&mut frame.layout, layout);
                    let (restyled, laid_out) = (nodes.len(), texts.len());
                    patchable = layout_moves(&old, &frame.layout, paint_index, nodes, texts);
                    if !patchable {
                        nodes.truncate(restyled);
                        texts.truncate(laid_out);
                    }
                    clamp_scrolls(
                        &frame.styles,
                        &frame.layout,
                        &mut self.media,
                        nodes,
                        &mut self.scroll_ranges,
                        &mut self.extents,
                        true,
                        None,
                    );
                    self.extents_stale = false;
                    // Rows added to a scroll container or taken out of it are spliced into the list, with
                    // where they went, and what moved patched after.
                    if !patchable {
                        reshaped = sprig_paint::splice(
                            &mut frame.display_list,
                            paint_index,
                            &old,
                            nodes,
                            texts,
                            &self.tree,
                            &self.atoms,
                            &frame.styles,
                            &frame.layout,
                            &mut self.engine,
                            size,
                            &self.media,
                        );
                        patchable = reshaped;
                    }
                    self.layouter.recycle(old);
                }
                // Boxes or texts laid out again in place: how far what they're in scrolls may have changed.
                None if (nodes.len() > boxes || !texts.is_empty())
                    && (self.extents_stale || !self.extents.is_empty()) =>
                {
                    clamp_scrolls(
                        &frame.styles,
                        &frame.layout,
                        &mut self.media,
                        nodes,
                        &mut self.scroll_ranges,
                        &mut self.extents,
                        self.extents_stale,
                        Some((boxes, texts.as_slice())),
                    );
                    self.extents_stale = false;
                }
                None => {}
            }
            // Transform animations of percentages of boxes that changed size are worked out again.
            self.animating.resize(
                &mut self.media,
                &animate::Ctx {
                    styles: &frame.styles,
                    sheets: &self.sheets,
                    tree: &self.tree,
                    viewport: (viewport.width, viewport.height),
                    layout: &frame.layout,
                },
                nodes,
            );
        } else if !restyled && !self.selections.stale {
            if scrolled.is_empty() {
                return Damage::None;
            }
            // Scrolling alone rewrites each scroll container's transform.
            if let Some(ranges) = sprig_paint::scroll(
                &mut frame.display_list,
                paint_index,
                &frame.layout,
                &frame.styles,
                &self.media,
                scrolled,
            ) {
                return if ranges.is_empty() {
                    Damage::None
                } else {
                    Damage::Paint(ranges)
                };
            }
            // Into a chunk that draws other children: those that left go and those that came are drawn, and then
            // the content moves; a list that took other children is new whatever finishes it.
            reshaped = sprig_paint::slide(
                &mut frame.display_list,
                paint_index,
                scrolled,
                &self.tree,
                &self.atoms,
                &frame.styles,
                &frame.layout,
                &mut self.engine,
                size,
                &self.media,
            );
            if reshaped
                && let Some(ranges) = sprig_paint::scroll(
                    &mut frame.display_list,
                    paint_index,
                    &frame.layout,
                    &frame.styles,
                    &self.media,
                    scrolled,
                )
            {
                return paint_index.take_splice(ranges).map_or(Damage::Full, Damage::Splice);
            }
        }
        // Selected text is highlighted where it's laid out now: the texts whose highlights changed are drawn
        // again, and every text when the layout was made again (their indices may have moved).
        if self.selections.stale || (relayout && (self.selections.any() || !self.media.highlights.is_empty())) {
            self.selections.stale = false;
            let changed = select::highlights(
                &self.selections,
                &frame.layout,
                &frame.styles,
                &mut self.media.highlights,
                texts,
            );
            if replaced && (changed || !self.media.highlights.is_empty()) {
                patchable = false;
            }
        }
        nodes.extend_from_slice(scrolled);
        if patchable {
            nodes.sort_unstable();
            nodes.dedup();
            // Boxes that only draw something else in their content box (an animation's next frame, an svg's
            // drawing), unless they're repainted whole anyway.
            svgs_changed.sort_unstable();
            svgs_changed.dedup();
            svgs_changed.retain(|n| nodes.binary_search(n).is_err());
            let canvas = frame.display_list.canvas;
            if let Some(ranges) = sprig_paint::patch(
                &mut frame.display_list,
                paint_index,
                nodes,
                recolored,
                svgs_changed,
                texts,
                &self.tree,
                &self.atoms,
                &frame.styles,
                &frame.layout,
                &mut self.engine,
                size,
                &self.media,
            ) {
                if reshaped {
                    paint_index.give_back(ranges);
                    return Damage::Full;
                }
                // A canvas color that changed alone is a patch of no commands.
                return if ranges.is_empty() && frame.display_list.canvas == canvas {
                    Damage::None
                } else {
                    Damage::Paint(ranges)
                };
            }
        }
        sprig_paint::rebuild(
            &mut frame.display_list,
            paint_index,
            &self.tree,
            &self.atoms,
            &frame.styles,
            &frame.layout,
            &mut self.engine,
            size,
            &self.media,
        );
        Damage::Full
    }

    /// The live frame, as of the last [`Document::update`].
    pub fn current(&self) -> Option<&Frame> {
        self.current.as_ref().map(|c| &c.0)
    }

    /// Records into `delta` what the update that returned `damage` changed in the live frame's display list,
    /// [`scaled`](DisplayList::scaled) by `scale`, with the fonts the text engine gained: for a renderer on
    /// another thread, which applies it to its [`Mirror`] and patches (or prepares) from that. Record every
    /// update's delta, in order, and apply them all; [`Damage::None`] records the clock alone. When `scale`
    /// differs from the last delta's, pass [`Damage::Full`]: every command is scaled anew.
    ///
    /// # Panics
    ///
    /// Before the first [`Document::update`].
    pub fn record_delta(&mut self, damage: &Damage, scale: f32, delta: &mut FrameDelta) {
        let frame = &self.current.as_ref().expect("a frame: record after an update").0;
        let changed = match damage {
            Damage::None => Some(&[][..]),
            Damage::Paint(ranges) => Some(&ranges[..]),
            Damage::Splice(splice) => {
                delta.record_splice(
                    &frame.display_list,
                    splice,
                    scale,
                    self.engine.glyph_fonts(),
                    &mut self.fonts_sent,
                );
                return;
            }
            Damage::Full => None,
        };
        delta.record(
            &frame.display_list,
            changed,
            scale,
            self.engine.glyph_fonts(),
            &mut self.fonts_sent,
        );
    }

    /// The live frame with the text engine, for a renderer to draw the frame's display list (rasterizing new
    /// glyphs with the engine) without copying it.
    pub fn current_with_engine(&mut self) -> Option<(&Frame, &mut TextEngine)> {
        Some((&self.current.as_ref()?.0, &mut self.engine))
    }
}

impl Document {
    /// Records that `node` must be restyled at the next update, with its whole subtree when selectors test any
    /// of `features` from an ancestor's position.
    pub(crate) fn restyle_from(&mut self, node: NodeId, features: &[Feature]) {
        let deep = self
            .index
            .as_ref()
            .is_some_and(|i| features.iter().any(|&f| i.affects_descendants(f)));
        match self.restyle_at.get(&node) {
            Some(&at) => self.restyle[at as usize].deep |= deep,
            None => {
                self.restyle_at.insert(node, self.restyle.len() as u32);
                self.restyle.push(RestyleRoot { node, deep });
            }
        }
    }

    /// Computes styles, lays out and paints, from scratch.
    /// Runs the whole pipeline. `live` keeps its layout tree for updates; otherwise it's built aside.
    pub(crate) fn run(&mut self, viewport: Viewport, live: bool) -> (Frame, PaintIndex) {
        if live {
            self.restructured = false;
            self.splices.clear();
        }
        self.restyle.clear();
        self.restyle_at.clear();
        self.texts_changed.clear();
        self.svgs_changed.clear();
        let sheets = &self.sheets;
        let index = self.index.get_or_insert_with(|| RuleIndex::new(sheets));
        let mut diagnostics = Vec::new();
        let styles = sprig_style::compute(
            CascadeInput {
                tree: &self.tree,
                atoms: &mut self.atoms,
                sheets,
                index,
                source: self.page,
                viewport: (viewport.width, viewport.height),
            },
            &mut diagnostics,
        );
        let mut styles = styles;
        let owners: Vec<NodeId> = self.tree.generated_owners().collect();
        generated::sync(&mut self.tree, &mut self.atoms, &mut styles, &owners, None);
        styles
            .natural_sizes
            .extend(self.media.images.iter().map(|(&n, image)| (n, natural_size(image))));
        if live {
            self.scrolled.clear();
            self.translated.clear();
            self.repainted.clear();
            self.scroll_ranges.clear();
        }
        let mut aside = Layouter::default();
        let layouter = if live { &mut self.layouter } else { &mut aside };
        let layout = layouter.layout(&self.tree, &self.atoms, &styles, &mut self.engine, viewport, None);
        // Every element's animations, those already running going on as they were (a transform's percentages of
        // the boxes just laid out).
        if live {
            let tree = &self.tree;
            let mut nodes: Vec<NodeId> = tree
                .descendants(tree.root())
                .filter(|&n| styles.get(n).is_some())
                .collect();
            nodes.extend(
                self.media
                    .tracks
                    .iter()
                    .filter(|t| t.animation.is_some())
                    .map(|t| t.node),
            );
            nodes.sort_unstable();
            nodes.dedup();
            let cx = animate::Ctx {
                styles: &styles,
                sheets: &self.sheets,
                tree,
                viewport: (viewport.width, viewport.height),
                layout: &layout,
            };
            self.animating
                .sync(&mut self.media, &cx, nodes.into_iter(), &mut Vec::new());
        }
        if live {
            clamp_scrolls(
                &styles,
                &layout,
                &mut self.media,
                &mut Vec::new(),
                &mut self.scroll_ranges,
                &mut self.extents,
                true,
                None,
            );
            self.extents_stale = false;
        }
        // Selected text is highlighted; aside, afresh, the live highlights kept.
        let mut lit = Vec::new();
        select::highlights(&self.selections, &layout, &styles, &mut lit, &mut Vec::new());
        let kept_lit = if live {
            self.selections.stale = false;
            self.media.highlights = lit;
            None
        } else {
            Some(std::mem::replace(&mut self.media.highlights, lit))
        };
        // Aside, the scrollbars show ranges measured afresh, the live ones kept.
        let kept = (!live).then(|| {
            let fresh = layout
                .boxes
                .iter()
                .filter(|b| styles.get(b.node).is_some_and(sprig_paint::scrolls))
                .filter_map(|b| {
                    let r = scroll_range_in(&styles, &layout, b.node)?;
                    (r.0 > 0.0 || r.1 > 0.0).then_some((b.node, r))
                })
                .collect();
            std::mem::replace(&mut self.media.scroll_range, fresh)
        });
        let (display_list, paint_index) = sprig_paint::build_indexed(
            &self.tree,
            &self.atoms,
            &styles,
            &layout,
            &mut self.engine,
            (viewport.width, viewport.height),
            &self.media,
        );
        if let Some(kept) = kept {
            self.media.scroll_range = kept;
        }
        if let Some(kept) = kept_lit {
            self.media.highlights = kept;
        }
        let frame = Frame {
            viewport,
            styles,
            layout,
            display_list,
            diagnostics,
        };
        (frame, paint_index)
    }
}
