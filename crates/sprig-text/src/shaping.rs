//! Shaping and laying out paragraphs, with the caches that keep them between frames.

use super::*;

impl TextEngine {
    /// Lays out `text` in `runs` (which should cover it, in order). Reuses the paragraph's shaping from an
    /// earlier call whenever its lines fit the width unbroken.
    pub fn layout(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Paragraph {
        Arc::unwrap_or_clone(self.layout_shared(text, runs, params))
    }

    /// [`TextEngine::layout`], shared with the cache: start-aligned text that fits its width unbroken costs
    /// nothing to lay out again.
    pub fn layout_shared(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Arc<Paragraph> {
        if runs.is_empty() {
            return Arc::default();
        }
        match self.cached(text, runs, params) {
            Some(p) if params.align == TextAlign::Start => p.clone(),
            Some(p) => Arc::new(realign(p, params.width, params.align)),
            None => Arc::new(self.layout_uncached(text, runs, params).0),
        }
    }

    /// [`TextEngine::layout_shared`] without aligning the lines, which costs a copy of the paragraph: returns
    /// the paragraph and the alignment still to apply to its lines, in `params.width` (or the widest line's),
    /// with [`Line::shift`]. Start-aligned text, and text with right-to-left lines, comes back aligned.
    pub fn layout_unaligned(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
    ) -> (Arc<Paragraph>, TextAlign) {
        if runs.is_empty() {
            return (Arc::default(), TextAlign::Start);
        }
        match self.cached(text, runs, params) {
            Some(p) => (p.clone(), params.align),
            None => (Arc::new(self.layout_uncached(text, runs, params).0), TextAlign::Start),
        }
    }

    /// [`TextEngine::layout_unaligned`] with its lines set beside `bands` (see [`Band`]): laid out afresh, past the
    /// cache, and aligned.
    pub fn layout_around(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
        bands: &[Band],
    ) -> Arc<Paragraph> {
        if runs.is_empty() {
            return Arc::default();
        }
        self.bands.clear();
        self.bands.extend_from_slice(bands);
        let p = self.layout_uncached(text, runs, params).0;
        self.bands.clear();
        Arc::new(p)
    }

    /// [`TextEngine::measure`] with its lines set beside `bands`, past the cache.
    pub fn measure_around(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
        bands: &[Band],
    ) -> (f32, f32) {
        if runs.is_empty() {
            return (0.0, 0.0);
        }
        self.bands.clear();
        self.bands.extend_from_slice(bands);
        let mut p = std::mem::take(&mut self.scratch);
        self.layout_uncached_into(text, runs, params, &mut p);
        self.bands.clear();
        let size = (p.content_width, p.height);
        self.scratch = p;
        size
    }

    /// The size laying out would give, without the glyphs: the widest line's ink advance (trailing spaces
    /// excluded) and the lines' height.
    pub fn measure(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> (f32, f32) {
        if runs.is_empty() {
            return (0.0, 0.0);
        }
        match self.cached(text, runs, params) {
            Some(p) => (p.content_width, p.height),
            None => {
                let mut p = std::mem::take(&mut self.scratch);
                self.layout_uncached_into(text, runs, params, &mut p);
                let size = (p.content_width, p.height);
                self.scratch = p;
                size
            }
        }
    }

    /// The paragraph's start-aligned layout at the width `params` asks for, from the cache, made if need be;
    /// `None` for paragraphs with right-to-left lines.
    pub(crate) fn cached(&mut self, text: &str, runs: &[TextRun], params: &ParagraphParams) -> Option<&Arc<Paragraph>> {
        let key = self.shaped_entry(text, runs, params.line_height);
        let entry = self.at(key);
        let content_width = entry.unwrapped.as_ref()?.content_width;
        let width = match params.width {
            Some(w) if params.wrap && !fits_unbroken(w, content_width) => w,
            // It fits unbroken.
            _ => return self.at(key).unwrapped.as_ref(),
        };
        // Its width and how its words break.
        let bits = width.to_bits() as u64 | (params.break_words as u64) << 32;
        if !entry.wrapped().iter().any(|(b, _)| *b == bits) {
            let start = ParagraphParams {
                width: Some(width),
                wrap: true,
                break_words: params.break_words,
                align: TextAlign::Start,
                line_height: params.line_height,
            };
            // The oldest layout makes way, its buffers filled again when nothing else holds it.
            let wrapped = self.entry(key).wrapped_mut();
            let mut p = match (wrapped.len() >= WRAPPED_KEPT).then(|| wrapped.remove(0).1) {
                Some(p) if unshared(&p) => p,
                Some(p) => {
                    self.keep_paragraph(p);
                    self.spare_paragraph()
                }
                None => self.spare_paragraph(),
            };
            self.layout_uncached_into(text, runs, &start, Arc::get_mut(&mut p).expect("not shared"));
            self.entry(key).wrapped_mut().push((bits, p));
        }
        self.at(key).wrapped().iter().find(|(b, _)| *b == bits).map(|(_, p)| p)
    }

    /// Drops a paragraph from the cache: it's laid out no more. (The next [`TextEngine::trim`] would, but a host
    /// that lays out only what changed may not call it.)
    pub fn forget(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) {
        let bits = line_bits(line_height);
        let key = shaped_key(text, runs, bits);
        if self.find(key).is_some_and(|s| s.is(text, runs, bits)) {
            self.remove(key);
        }
    }

    /// The paragraph laid out unwrapped and start-aligned, from the cache, made if need be, with its key there
    /// (for [`TextEngine::forget_unwrapped`]); `None` with no runs, or with right-to-left lines. Wherever it
    /// [`fits_unbroken`], it's what every layout of the paragraph is, and its content width the min-content
    /// width of text without spaces: a caller that keeps it needn't ask again.
    pub fn unwrapped(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
    ) -> Option<(u64, Arc<Paragraph>)> {
        if runs.is_empty() {
            return None;
        }
        let key = self.shaped_entry(text, runs, line_height);
        self.at(key).unwrapped.clone().map(|p| (key, p))
    }

    /// [`TextEngine::unwrapped`]'s paragraph made afresh and kept out of the cache, for text that changes (a
    /// number counting, a clock): no key to hash, no entry to make and forget, laid out into `reuse` when
    /// nothing else holds it. `None` with no runs, or with right-to-left lines.
    pub fn unwrapped_fresh(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
        reuse: Option<Arc<Paragraph>>,
    ) -> Option<Arc<Paragraph>> {
        if runs.is_empty() {
            return None;
        }
        let mut p = reuse
            .filter(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0)
            .unwrap_or_default();
        let laid = self.unwrapped_into(text, runs, line_height, Arc::get_mut(&mut p).expect("not shared"));
        laid.then_some(p)
    }

    /// [`TextEngine::unwrapped_fresh`]'s paragraph laid out into `out`. False with no runs, or with right-to-left
    /// lines, when `out` holds nothing to use.
    pub fn unwrapped_into(
        &mut self,
        text: &str,
        runs: &[TextRun],
        line_height: Option<f32>,
        out: &mut Paragraph,
    ) -> bool {
        if runs.is_empty() {
            return false;
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            break_words: BreakWords::Overflowing,
            align: TextAlign::Start,
            line_height,
        };
        !self.layout_uncached_into(text, runs, &params, out)
    }

    /// The engine's fonts, to share, and `n` workers to lay out text on them at once, a thread to a worker.
    pub fn workers(&mut self, n: usize) -> (SharedFonts<'_>, &mut [TextWorker]) {
        let fallback = self.instance(self.builtin, 400);
        while self.workers.len() < n {
            self.workers.push(TextWorker {
                shaper: Shaper::new(),
                laid: Paragraphs::default(),
            });
        }
        let fonts = SharedFonts {
            fonts: &self.fonts,
            fallback,
            system_fonts: self.system_fonts,
        };
        (fonts, &mut self.workers[..n])
    }

    /// [`TextEngine::forget`] for a paragraph [`TextEngine::unwrapped`] gave, by its key, without looking at
    /// its text.
    pub fn forget_unwrapped(&mut self, key: u64, paragraph: &Arc<Paragraph>) {
        let same = |s: &Shaped| s.unwrapped.as_ref().is_some_and(|u| Arc::ptr_eq(u, paragraph));
        if self.find(key).is_some_and(same) {
            self.remove(key);
        }
    }

    /// A paragraph to lay out into: one let go of that nothing holds any more, or a new one.
    pub(crate) fn spare_paragraph(&mut self) -> Arc<Paragraph> {
        match self.paragraphs.iter().rposition(unshared) {
            Some(i) => self.paragraphs.swap_remove(i),
            None => Arc::default(),
        }
    }

    /// Keeps a paragraph let go of, for [`TextEngine::spare_paragraph`].
    pub(crate) fn keep_paragraph(&mut self, p: Arc<Paragraph>) {
        if self.paragraphs.len() < PARAGRAPHS_KEPT {
            self.paragraphs.push(p);
        }
    }

    /// The cache entry [`TextEngine::shaped_entry`] made or found.
    pub(crate) fn entry(&mut self, key: u64) -> &mut Shaped {
        &mut self.entries[self.shaped[&key] as usize]
    }

    /// [`TextEngine::entry`], to read.
    pub(crate) fn at(&self, key: u64) -> &Shaped {
        &self.entries[self.shaped[&key] as usize]
    }

    /// The cache entry under `key`, if there is one.
    pub(crate) fn find(&self, key: u64) -> Option<&Shaped> {
        self.shaped.get(&key).map(|&i| &self.entries[i as usize])
    }

    /// Drops the cache entry under `key`, keeping its buffers.
    pub(crate) fn remove(&mut self, key: u64) {
        if let Some(i) = self.shaped.remove(&key) {
            self.free_entries.push(i);
            let s = std::mem::take(&mut self.entries[i as usize]);
            retire(&mut self.spare, &mut self.paragraphs, s);
        }
    }

    /// The key of the cache entry for a paragraph, with its unwrapped layout, made if it's new.
    pub(crate) fn shaped_entry(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> u64 {
        let bits = line_bits(line_height);
        let key = shaped_key(text, runs, bits);
        if let Some(&i) = self.shaped.get(&key)
            && self.entries[i as usize].is(text, runs, bits)
        {
            self.entries[i as usize].used = true;
            return key;
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            break_words: BreakWords::Overflowing,
            align: TextAlign::Start,
            line_height,
        };
        // The oldest spare entry, unless a layout still holds its paragraph: then it goes to the back, and the
        // spares grow until the oldest are let go by the time they come round.
        let free = |s: &Shaped| {
            s.unwrapped
                .as_ref()
                .is_none_or(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0)
        };
        let mut s = match self.spare.pop_front() {
            Some(s) if free(&s) => s,
            Some(s) => {
                self.spare.push_back(s);
                Shaped::default()
            }
            None => Shaped::default(),
        };
        let mut p = match s.unwrapped.take() {
            Some(p) => p,
            None => self.spare_paragraph(),
        };
        if let Some(wrapped) = s.wrapped.as_deref_mut() {
            for (_, w) in wrapped.drain(..) {
                self.keep_paragraph(w);
            }
        }
        let rtl = self.layout_uncached_into(text, runs, &params, Arc::get_mut(&mut p).expect("not shared"));
        s.text.set(text);
        s.runs.clear();
        s.runs.extend_from_slice(runs);
        s.line_height = bits;
        s.unwrapped = (!rtl).then_some(p);
        s.min_content = f32::NAN;
        s.used = true;
        match self.shaped.get(&key) {
            // Another paragraph with the same key: this one takes its place.
            Some(&i) => {
                let old = std::mem::replace(&mut self.entries[i as usize], s);
                retire(&mut self.spare, &mut self.paragraphs, old);
            }
            None => {
                let i = match self.free_entries.pop() {
                    Some(i) => {
                        self.entries[i as usize] = s;
                        i
                    }
                    None => {
                        self.entries.push(s);
                        self.entries.len() as u32 - 1
                    }
                };
                self.shaped.insert(key, i);
            }
        }
        key
    }

    /// Makes room in the cache for `paragraphs` more, so a first layout of many doesn't grow it over and over.
    pub fn reserve(&mut self, paragraphs: usize) {
        self.shaped.reserve(paragraphs);
        self.entries.reserve(paragraphs.saturating_sub(self.free_entries.len()));
    }

    /// Forgets the paragraphs not laid out (or measured) since the last call, unless their unwrapped layout is
    /// still held (by a caller that keeps it, see [`TextEngine::unwrapped`]). A host that lays out every
    /// paragraph each pass calls this after one, so the cache holds what's on the page.
    pub fn trim(&mut self) {
        let (spare, paragraphs) = (&mut self.spare, &mut self.paragraphs);
        let (entries, free) = (&mut self.entries, &mut self.free_entries);
        self.shaped.retain(|_, &mut i| {
            let s = &mut entries[i as usize];
            let used = std::mem::take(&mut s.used);
            let held = s.unwrapped.as_ref().is_some_and(|p| Arc::strong_count(p) > 1);
            if !used && !held {
                retire(spare, paragraphs, std::mem::take(s));
                free.push(i);
            }
            used || held
        });
    }

    /// Lays out with no cache, and says whether any line is right to left.
    pub(crate) fn layout_uncached(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
    ) -> (Paragraph, bool) {
        let mut p = Paragraph::default();
        let rtl = self.layout_uncached_into(text, runs, params, &mut p);
        (p, rtl)
    }

    /// [`TextEngine::layout_uncached`] into `out`, reusing its buffers.
    pub(crate) fn layout_uncached_into(
        &mut self,
        text: &str,
        runs: &[TextRun],
        params: &ParagraphParams,
        out: &mut Paragraph,
    ) -> bool {
        // The usual label or number, unwrapped: straight into `out`. With no width, one line lands where any
        // alignment puts it.
        if let [run] = runs
            && params.width.is_none()
            && run.range == (0..text.len())
            && run.vertical_align == VerticalAlign::default()
            && run.edges == [0.0; 2]
            && self.ascii_line(text, run, params.line_height, out)
        {
            return false;
        }
        // One font list per distinct font: the font, then the built-in as a fallback for characters it lacks.
        let (mut ids, mut spans) = (std::mem::take(&mut self.ids), std::mem::take(&mut self.spans));
        ids.clear();
        spans.clear();
        for r in runs {
            let k = ids.iter().position(|&f| f == r.font).unwrap_or_else(|| {
                ids.push(r.font);
                ids.len() - 1
            });
            spans.push(Span {
                range: r.range.clone(),
                fonts: k,
                size: r.size,
                style: r.style,
                letter_spacing: r.letter_spacing,
                inline_box: r.inline_box.as_deref().copied(),
                vertical_align: r.vertical_align,
                edges: r.edges,
            });
        }
        let fallback = self.instance(self.builtin, 400);

        let line_spacing = line_spacing(&self.fonts[runs[0].font.0 as usize], runs[0].size, params.line_height);
        let style = ParagraphStyle {
            width: params.width,
            wrap: params.wrap,
            break_words: params.break_words,
            align: match params.align {
                TextAlign::Start => Align::Start,
                TextAlign::End => Align::End,
                TextAlign::Center => Align::Center,
            },
            line_spacing,
            base_rtl: None,
        };
        // The lists, on the stack for the usual few fonts.
        let fonts = &self.fonts;
        let pair = |f: FontId| [&fonts[f.0 as usize], &fonts[fallback.0 as usize]];
        let list = |k: usize, p: &[&ShapingFont; 2]| -> usize { if ids[k] == fallback { 1 } else { p.len() } };
        let has = |f: &ShapingFont, c| f.has_glyph(c);
        if ids.len() <= STACK_FONTS {
            let pairs: [[&ShapingFont; 2]; STACK_FONTS] =
                std::array::from_fn(|k| pair(ids.get(k).copied().unwrap_or(fallback)));
            let lists: [&[&ShapingFont]; STACK_FONTS] = std::array::from_fn(|k| {
                let p = &pairs[k];
                &p[..if k < ids.len() { list(k, p) } else { 1 }]
            });
            paragraph::layout_around_into(
                &mut self.shaper,
                text,
                &spans,
                &lists[..ids.len()],
                &style,
                &self.bands,
                has,
                &mut self.laid,
            );
        } else {
            let pairs: Vec<[&ShapingFont; 2]> = ids.iter().map(|&f| pair(f)).collect();
            let lists: Vec<&[&ShapingFont]> = pairs.iter().enumerate().map(|(k, p)| &p[..list(k, p)]).collect();
            paragraph::layout_around_into(
                &mut self.shaper,
                text,
                &spans,
                &lists,
                &style,
                &self.bands,
                has,
                &mut self.laid,
            );
        }
        // Characters no font in the lists has come out as glyph 0: with installed fonts, laid out again with the
        // platform's fallback fonts that have them after the built-in.
        let extra = if self.system_fonts && self.laid.glyphs.iter().any(|g| g.glyph == 0) {
            self.fallbacks_for(text, &ids)
        } else {
            Vec::new()
        };
        if !extra.is_empty() {
            let fonts = &self.fonts;
            let lists: Vec<Vec<&ShapingFont>> = ids
                .iter()
                .map(|&f| {
                    let mut list = vec![&fonts[f.0 as usize]];
                    if f != fallback {
                        list.push(&fonts[fallback.0 as usize]);
                    }
                    list.extend(extra.iter().map(|e| &fonts[e.0 as usize]));
                    list
                })
                .collect();
            let lists: Vec<&[&ShapingFont]> = lists.iter().map(Vec::as_slice).collect();
            paragraph::layout_around_into(
                &mut self.shaper,
                text,
                &spans,
                &lists,
                &style,
                &self.bands,
                has,
                &mut self.laid,
            );
        }
        // A glyph's font by its span's list and its place in it: the run's font, the built-in unless that's the
        // run's font, then the fallbacks.
        let pick = |k: usize, i: usize| {
            let builtin_at = usize::from(ids[k] != fallback);
            match i {
                0 => ids[k],
                i if i <= builtin_at => fallback,
                i => extra[i - 1 - builtin_at],
            }
        };
        let rtl = fill_paragraph(&self.laid, pick, out);
        (self.ids, self.spans) = (ids, spans);
        rtl
    }

    /// Lays `text`, all in `run`, out on one line into `out` through [`paragraph::ascii_line`], as
    /// [`TextEngine::layout_uncached_into`] would with no width. Returns false, with `out`'s lines as they were,
    /// when the text takes the general way.
    pub(crate) fn ascii_line(
        &mut self,
        text: &str,
        run: &TextRun,
        line_height: Option<f32>,
        out: &mut Paragraph,
    ) -> bool {
        ascii_line(&self.fonts, &mut self.shaper, text, run, line_height, out)
    }

    /// The narrowest the text can be set without breaking inside a word: its widest word.
    pub fn min_content_width(&mut self, text: &str, runs: &[TextRun], line_height: Option<f32>) -> f32 {
        if runs.is_empty() {
            return 0.0;
        }
        let key = self.shaped_entry(text, runs, line_height);
        let entry = self.entry(key);
        if !entry.min_content.is_nan() {
            return entry.min_content;
        }
        // One word: it's as wide as the whole text, already laid out.
        if !text.contains(WORD_BREAKS)
            && let Some(u) = &entry.unwrapped
        {
            let w = u.content_width;
            entry.min_content = w;
            return w;
        }
        // The widest word as the text shapes whole, which is how lines break: no wider, and none breaks.
        if let Some(u) = &entry.unwrapped {
            let w = widest_word(text, u);
            entry.min_content = w;
            return w;
        }
        // Right to left: every breakable space becomes a line break of the same byte length (a zero-width space a
        // line separator), so the runs still fit, and the widest resulting line is the widest word. No-break
        // spaces stay.
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        words.extend(text.chars().map(|c| match c {
            ' ' | '\t' => '\n',
            '\u{200b}' => '\u{2028}',
            c => c,
        }));
        let params = ParagraphParams {
            width: None,
            wrap: false,
            break_words: BreakWords::Overflowing,
            align: TextAlign::Start,
            line_height,
        };
        let mut p = std::mem::take(&mut self.scratch);
        self.layout_uncached_into(&words, runs, &params, &mut p);
        let w = p.content_width;
        (self.scratch, self.words) = (p, words);
        self.entry(key).min_content = w;
        w
    }

    /// A glyph's outline, in em units with y up; empty for glyphs without one (spaces).
    pub fn outline(&mut self, font: FontId, glyph: u32) -> Outline {
        self.glyphs.outline(font, glyph)
    }

    /// Every font instance loaded so far, in [`FontId`] order, as outlines need them. Fonts are only ever added:
    /// a [`Glyphs`] on another thread (a renderer's) keeps in step by adding the ones after those it has.
    pub fn glyph_fonts(&self) -> &[GlyphFont] {
        self.glyphs.fonts()
    }

    /// A [`Glyphs`] with every font loaded so far, for a renderer on another thread.
    pub fn glyphs(&self) -> Glyphs {
        let mut g = Glyphs::new();
        g.add_fonts(self.glyph_fonts());
        g
    }
}

impl GlyphSource for TextEngine {
    fn outline(&mut self, font: FontId, glyph: u32) -> Outline {
        self.glyphs.outline(font, glyph)
    }
}

/// A start-aligned left-to-right paragraph, laid out unwrapped or at `width`, set in a box `width` wide (the
/// widest line's if `None`) and aligned: what laying it out there would give.
pub(crate) fn realign(p: &Paragraph, width: Option<f32>, align: TextAlign) -> Paragraph {
    let width = width.unwrap_or(p.content_width);
    let mut out = p.clone();
    if align != TextAlign::Start {
        out.id = paragraph_id();
        for line in &mut out.lines {
            let shift = line.shift(width, align);
            for g in &mut out.glyphs[line.glyphs.clone()] {
                g.x += shift;
            }
            line.x += shift;
        }
    }
    out
}
