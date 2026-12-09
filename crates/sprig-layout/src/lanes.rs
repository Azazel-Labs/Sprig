//! Lanes: rows of texts laid out once and shared, so a table of changing numbers re-lays out one row.

use super::*;

impl Built {
    /// Takes in `changed`, every one a text whose new characters [`Builder::retexted`] takes and that lays out
    /// within its [`Envelope`] as tall as it was, as [`Built::update`] then [`Layouter::retext`] would, writing
    /// each one's new paragraph and content in place in `last` and putting its index in `texts`. Each is laid out
    /// before anything changes: returns false, with everything as it was, when one won't do.
    ///
    /// The same texts changing again, with nothing else done since, go where they went: the lane keeps where
    /// that was (see [`Lane::plan`]), and has only their new characters to lay out and check.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lane(
        &mut self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        viewport: Viewport,
        changed: &[NodeId],
        last: &mut LayoutResult,
        texts: &mut Vec<usize>,
        lane: &mut Lane,
        jobs: &dyn Jobs,
    ) -> bool {
        if self.info.len() != tree.capacity() || self.root != styles.root || self.viewport != viewport {
            return false;
        }
        let planned = !changed.is_empty() && lane.plan == changed;
        if !planned {
            lane.plan.clear();
        }
        // Each laid out before anything changes, on several threads when there are many.
        let count = changed.len();
        if lane.texts.len() < count {
            lane.texts.resize_with(count, LaneText::default);
        }
        let texts_in = &mut lane.texts[..count];
        let threads = jobs.threads().min(count / LANE_RUN);
        if threads <= 1 {
            // Too few to split: the engine lays each out itself, with nothing to share.
            for (t, &n) in texts_in.iter_mut().zip(changed) {
                let at = self.lane_text(tree, styles, last, n, t, planned, |text, run, lh, p| {
                    Some(engine.unwrapped_into(text, std::slice::from_ref(run), lh, p))
                });
                t.at = at;
                if !matches!(at, Laned::At(..)) {
                    return false;
                }
            }
        } else if !self.lane_split(tree, styles, engine, changed, last, lane, jobs, threads, planned) {
            return false;
        }
        self.take_laned(tree, engine, changed, last, texts, lane, planned);
        if !planned {
            lane.plan.extend_from_slice(changed);
        }
        true
    }

    /// [`Built::lane`]'s laying out of `changed` into `lane` on `threads` threads, each with a worker, and then
    /// on the engine for those a worker left to it. False when one won't do.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lane_split(
        &self,
        tree: &Tree,
        styles: &Styles,
        engine: &mut TextEngine,
        changed: &[NodeId],
        last: &LayoutResult,
        lane: &mut Lane,
        jobs: &dyn Jobs,
        threads: usize,
        planned: bool,
    ) -> bool {
        let count = changed.len();
        let texts_in = &mut lane.texts[..count];
        let (fonts, workers) = engine.workers(threads);
        let (this, seen) = (self, last);
        let stop = AtomicBool::new(false);
        #[cfg(test)]
        let declined = lane.declined;
        #[cfg(not(test))]
        let declined = false;
        sprig_jobs::split(jobs, texts_in, workers, LANE_RUN, |w, start, run| {
            for (k, t) in run.iter_mut().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let at = this.lane_text(
                    tree,
                    styles,
                    seen,
                    changed[start + k],
                    t,
                    planned,
                    |text, run, lh, p| (!declined && fonts.unwrapped_into(w, text, run, lh, p)).then_some(true),
                );
                t.at = at;
                if at == Laned::No {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
            }
        });
        if stop.into_inner() {
            return false;
        }
        for (t, &n) in lane.texts[..count].iter_mut().zip(changed) {
            if t.at == Laned::Engine {
                #[cfg(test)]
                {
                    lane.retried += 1;
                }
                // Where it goes is known by now (a worker found it before leaving the text to the engine).
                let at = self.lane_text(tree, styles, last, n, t, true, |text, run, lh, p| {
                    Some(engine.unwrapped_into(text, std::slice::from_ref(run), lh, p))
                });
                t.at = at;
                if !matches!(at, Laned::At(..)) {
                    return false;
                }
            }
        }
        true
    }

    /// Puts what [`Built::lane`] laid out of `changed` into `last`, in place, and its indices in `texts`. What
    /// was `planned` was taken the same way last time: its leaves and boxes are as that left them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take_laned(
        &mut self,
        tree: &Tree,
        engine: &mut TextEngine,
        changed: &[NodeId],
        last: &mut LayoutResult,
        texts: &mut Vec<usize>,
        lane: &mut Lane,
        planned: bool,
    ) {
        self.moved = false;
        self.restyled = false;
        self.dirty.clear();
        for (k, &n) in changed.iter().enumerate() {
            let Laned::At(l, index) = lane.texts[k].at else {
                unreachable!("laid out")
            };
            let NodeKind::Text(text) = &tree.node(n).kind else {
                unreachable!("a text")
            };
            let t = &mut last.texts[index as usize];
            if !planned {
                let leaf = &mut self.leaves[l as usize];
                leaf.forget(engine);
                // Its content, changed in place once the layout's is the only one that holds it.
                if !leaf.stale {
                    leaf.content = lane.stale.clone();
                    leaf.stale = true;
                    lane.left.push((l, index));
                }
                leaf.min_content = None;
                leaf.unwrapped = None;
                leaf.fresh = true;
                leaf.cached = false;
                leaf.cache = [None; 4];
                leaf.cache_next = 0;
                t.align = leaf.align;
                self.boxes.watch(leaf.node);
            }
            let c = t.content.own(&mut lane.boxes, &mut lane.arcs);
            c.text.clear();
            c.text.push_small(text);
            c.runs[0].range = 0..text.len();
            // Its paragraph, likewise: the lane lays out the next in the one it replaces, if nothing else holds it.
            let laid = &mut lane.texts[k].paragraph;
            match &mut t.paragraph {
                Held::Own(p) => std::mem::swap(&mut **p, laid),
                held => {
                    if let Held::Shared(old) = std::mem::replace(held, Held::Own(Box::new(std::mem::take(laid))))
                        && let Ok(old) = Arc::try_unwrap(old)
                    {
                        *laid = old;
                    }
                }
            }
            texts.push(index as usize);
            #[cfg(test)]
            {
                self.kept += 1;
                self.enveloped += 1;
                self.retexted += 1;
                self.laned += 1;
                lane.planned += usize::from(planned);
            }
        }
        if !planned {
            let leaves = &self.leaves;
            self.boxes
                .kept_answers_all(lane.texts[..changed.len()].iter().map(|t| match t.at {
                    Laned::At(l, _) => leaves[l as usize].node,
                    _ => unreachable!("laid out"),
                }));
        }
    }

    /// Lays changed text `n` out for [`Built::lane`] into `t` with `shape` (which says whether it laid it out,
    /// `None` to leave it to the engine), and finds where it goes, as [`Built::update`] then [`Layouter::retext`]
    /// would put it. Where it goes is `planned` when `t` has it already.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lane_text(
        &self,
        tree: &Tree,
        styles: &Styles,
        last: &LayoutResult,
        n: NodeId,
        t: &mut LaneText,
        planned: bool,
        shape: impl FnOnce(&str, &TextRun, Option<f32>, &mut Paragraph) -> Option<bool>,
    ) -> Laned {
        let NodeKind::Text(s) = &tree.node(n).kind else {
            return Laned::No;
        };
        if !plain_text(s.as_bytes()) {
            return Laned::No;
        }
        if !planned {
            match self.lane_place(styles, last, n) {
                Some(place) => t.place = Some(place),
                None => return Laned::No,
            }
        }
        let (Some(place), p) = (&t.place, &mut t.paragraph) else {
            return Laned::No;
        };
        let run = TextRun {
            range: 0..s.len(),
            ..place.run.clone()
        };
        match shape(s, &run, Some(place.line_height), p) {
            Some(true) => {}
            Some(false) => return Laned::No,
            None => return Laned::Engine,
        }
        // As [`Built::neutral`] finds it within the envelope, then [`Leaf::paragraph`] where it was laid out.
        let e = place.envelope;
        let fits = |width: f32| !place.wrap || sprig_text::fits_unbroken(width, p.content_width);
        if (e.width < f32::INFINITY && !fits(e.width))
            || p.height != e.height
            || e.column.is_some_and(|c| p.content_width > c)
            || !fits(place.width + 1e-3)
            || p.height != place.height
        {
            return Laned::No;
        }
        Laned::At(place.l, place.index)
    }

    /// Where changed text `n` goes for [`Built::lane`], and what it's laid out with: `None` when the lane won't do
    /// for it whatever its characters.
    pub(crate) fn lane_place(&self, styles: &Styles, last: &LayoutResult, n: NodeId) -> Option<LanePlace> {
        let l = self.info.get(n.index()).and_then(|i| i.leaf)?;
        let leaf = &self.leaves[l as usize];
        let Walked::Text { index, rect } = leaf.walked else {
            return None;
        };
        // Its content as its layout has it: the leaf's own, or what it holds in its place.
        let before = last.texts.get(index as usize).filter(|t| t.owner == leaf.owner)?;
        let old = &before.content;
        if (!leaf.stale && !old.is(&leaf.content))
            || leaf.run != (n, n)
            || leaf.place.is_some()
            || old.runs.len() != 1
            || old.run_styles.len() != 1
            || !old.spans.is_empty()
            || styles
                .get(old.run_styles[0].node)
                .is_none_or(|s| s.text_transform != TextTransform::None)
        {
            return None;
        }
        Some(LanePlace {
            l,
            index,
            run: old.runs[0].clone(),
            line_height: leaf.line_height,
            wrap: leaf.wrap,
            envelope: self.boxes.envelope(leaf.node)?,
            width: rect.w,
            height: before.paragraph.height,
        })
    }
}
