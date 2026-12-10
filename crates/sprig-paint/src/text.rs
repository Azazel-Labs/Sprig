//! Drawing text: glyph runs, decorations, shadows, highlights, and text moved or recolored in place.

use super::*;

/// The shear of synthetic italics.
pub(crate) const ITALIC_SKEW: f32 = 0.2;

/// Draws text `t`, laid out again with nothing restyled, in place in `list`, as [`Builder::text`] and the edit
/// Moves text `t`'s glyph runs in `list` to where it is now, from `b`'s origin, when it's the paragraph it was,
/// drawn as glyph runs alone, as [`Builder::moved_text`] takes it into a new list. Pushes the commands that changed
/// to `changed`; returns false, changing nothing, when it isn't drawn so.
pub(crate) fn moved_text_in_place(
    b: &Builder<'_>,
    index: &PaintIndex,
    list: &mut DisplayList,
    t: usize,
    changed: &mut Vec<Range<usize>>,
) -> bool {
    let (styles, text) = (b.styles, &b.layout.texts[t]);
    let key = TextKey::of(text);
    let (Some(range), Some(runs)) = (index.text_cmds(t), index.run_ranges.get(t).cloned()) else {
        return false;
    };
    if key.paragraph == 0
        || text.content.has_boxes()
        || index.keys.get(t) != Some(&key)
        || runs == STALE_RUNS
        || runs.end as usize > index.text_runs.len()
        || range.end > list.cmds.len()
        || b.cut_limit(text).is_some()
        || text
            .content
            .spans
            .iter()
            .any(|s| !s.range.is_empty() && styles.get(s.node).is_some_and(span_decorated))
        || text
            .content
            .run_styles
            .iter()
            .any(|r| styles.get(r.node).is_some_and(adorned))
        || !list.cmds[range.clone()].iter().all(|c| matches!(c, Cmd::Glyphs { .. }))
    {
        return false;
    }
    let runs = &index.text_runs[runs.start as usize..runs.end as usize];
    let mut drawn = 0;
    for r in runs {
        match *r {
            TextRun::Cut => return false,
            TextRun::Span(_) => {}
            TextRun::Glyphs { drawn: was, style, .. } => {
                let now = text
                    .content
                    .run_styles
                    .get(style as usize)
                    .and_then(|r| styles.get(r.node));
                if now.map(drawn_in) != Some(was) {
                    return false;
                }
                drawn += usize::from(was);
            }
        }
    }
    if drawn != range.len() {
        return false;
    }
    let local = [text.rect.x - b.origin.0, text.rect.y - b.origin.1];
    let mut at = range.start;
    for r in runs {
        let &TextRun::Glyphs { drawn: true, style, .. } = r else {
            continue;
        };
        let run = &text.content.run_styles[style as usize];
        let Some(s) = styles.get(run.node) else { continue };
        let now = (s.color, if run.synthetic_italic { ITALIC_SKEW } else { 0.0 }, local);
        if let Cmd::Glyphs {
            color, skew, origin, ..
        } = &mut list.cmds[at]
            && (*color, *skew, *origin) != now
        {
            (*color, *skew, *origin) = now;
            changed.push(at..at + 1);
        }
        at += 1;
    }
    true
}

/// [`patch_with`] makes of it would, when it was drawn as one glyph run and is laid out as one again, in the same
/// style, on one line with nothing cut: every other command it could draw depends on its style alone. Pushes its
/// command to `changed` if it changed; returns false, changing nothing, when the text isn't drawn so.
pub(crate) fn lane_text(
    layout: &LayoutResult,
    index: &mut PaintIndex,
    list: &mut DisplayList,
    t: usize,
    origins: &mut Origins,
    changed: &mut Vec<Range<usize>>,
) -> bool {
    let (Some(range), Some(&(space, cut)), Some(runs)) =
        (index.text_cmds(t), index.text_space.get(t), index.run_ranges.get(t))
    else {
        return false;
    };
    let style = match index.text_runs.get(runs.start as usize) {
        Some(&TextRun::Glyphs { drawn: true, style, .. }) if runs.len() == 1 && !cut && range.len() == 1 => style,
        _ => return false,
    };
    let text = &layout.texts[t];
    let p = &text.paragraph;
    let Some(first) = p.glyphs.first() else { return false };
    if !text.content.spans.is_empty()
        || p.lines.len() > 1
        || first.style != style
        || !p.one_style
            && p.glyphs[1..]
                .iter()
                .any(|g| g.font != first.font || g.size != first.size || g.style != style)
    {
        return false;
    }
    let at = range.start;
    let DisplayList { cmds, glyphs: all, .. } = list;
    let Some(Cmd::Glyphs {
        font,
        size,
        origin,
        glyphs,
        ..
    }) = cmds.get_mut(at)
    else {
        return false;
    };
    let o = origins.of(layout, space);
    let now = [text.rect.x - o.0, text.rect.y - o.1];
    let shift = p.lines.first().map_or(0.0, |l| text.shift(l));
    let place = |g: &sprig_text::Glyph| GlyphPos {
        glyph: g.glyph,
        x: g.x + shift,
        y: g.y,
    };
    let mut same = *font == first.font && *size == first.size && *origin == now;
    // The glyphs past the run's end that are its room, in no run (and so counted dead).
    let n = p.glyphs.len();
    let room = match index.glyph_room.get(t) {
        Some(&end) if end > glyphs.end => end,
        _ => glyphs.end,
    };
    if glyphs.len() == n {
        // Written whether or not it's the same, without a branch on each: most change when any do.
        for (old, g) in all[glyphs.range()].iter_mut().zip(&p.glyphs) {
            let new = place(g);
            same &= *old == new;
            *old = new;
        }
    } else if (room - glyphs.start) as usize >= n {
        // More or fewer, in its room: what it no longer draws is dead, what it draws again isn't.
        index.dead = (index.dead + glyphs.len()).saturating_sub(n);
        let start = glyphs.start as usize;
        for (old, g) in all[start..start + n].iter_mut().zip(&p.glyphs) {
            *old = place(g);
        }
        glyphs.end = glyphs.start + n as u32;
        if let Some(r) = index.glyph_room.get_mut(t) {
            *r = room;
        }
        same = false;
    } else {
        // Moved to the end of the list with room to grow by half again: its room before is all dead now, and
        // its room after.
        let spare = (n / 2).max(2);
        index.dead += (room - glyphs.start) as usize + spare;
        let start = all.len() as u32;
        all.extend(p.glyphs.iter().map(place));
        all.resize(all.len() + spare, GlyphPos::default());
        *glyphs = GlyphRun {
            start,
            end: start + n as u32,
        };
        if let Some(r) = index.glyph_room.get_mut(t) {
            *r = all.len() as u32;
        }
        same = false;
    }
    // Drawn now from a layout its key may not say, as [`patch_with`] has it.
    index.keys[t] = NO_KEY;
    if !same {
        (*font, *size, *origin) = (first.font, first.size, now);
        changed.push(at..at + 1);
    }
    true
}

/// Adds `glyphs` to the end of `to`, as a run.
pub(crate) fn append_run(to: &mut Vec<GlyphPos>, glyphs: &[GlyphPos]) -> GlyphRun {
    let start = to.len() as u32;
    to.extend_from_slice(glyphs);
    GlyphRun {
        start,
        end: to.len() as u32,
    }
}

/// Recolors a text whose commands are `cmds` from what it drew from, `runs`, when its color is all that changed:
/// each run is drawn or not as it was, and no inline element draws a background or border now or did before.
/// Pushes each run's command and color to `out`; returns false, pushing nothing, otherwise.
pub(crate) fn recolor_runs(
    styles: &Styles,
    runs: &[TextRun],
    cmds: Range<usize>,
    out: &mut Vec<(usize, Color)>,
) -> bool {
    let mark = out.len();
    let mut at = cmds.start;
    for &run in runs {
        match run {
            TextRun::Cut => {
                out.truncate(mark);
                return false;
            }
            TextRun::Span(node) => {
                if styles.get(node).is_some_and(span_decorated) {
                    out.truncate(mark);
                    return false;
                }
            }
            TextRun::Glyphs { node, drawn, .. } => {
                let style = styles.get(node).filter(|s| drawn_in(s));
                if style.is_some() != drawn || styles.get(node).is_some_and(adorned) {
                    out.truncate(mark);
                    return false;
                }
                if let Some(style) = style {
                    out.push((at, style.color));
                    at += 1;
                }
            }
        }
    }
    // Every command is a run: none was a decoration.
    if at != cmds.end {
        out.truncate(mark);
        return false;
    }
    true
}

/// Changes below this many are merged by sorting them; more, by marking a bit per command.
pub(crate) const SORTED_CHANGES: usize = 256;

/// The most commands between two changed ranges that [`merge_changes`] joins them across.
pub(crate) const JOINED_GAP: usize = 6;

/// Whether two changed ranges with `gap` between them are handed out as one: when it's only the transforms
/// around groups (one group's end and the next one's start, as a theme that recolors every card leaves), which
/// a renderer passes over unchanged, so it has one range to visit rather than one for each group.
pub(crate) fn joins(gap: &[Cmd]) -> bool {
    gap.len() <= JOINED_GAP
        && gap
            .iter()
            .all(|c| matches!(c, Cmd::PushTransform(_) | Cmd::PopTransform))
}

/// Merges changed ranges of `cmds` into ranges in order, joining those that touch or that only transforms
/// separate ([`joins`]), emptying `changed`. Many are marked in `marks` and read back in order, rather than
/// sorted.
pub(crate) fn merge_changes(
    changed: &mut Vec<Range<usize>>,
    marks: &mut Vec<u64>,
    cmds: &[Cmd],
    mut merged: Vec<Range<usize>>,
) -> Vec<Range<usize>> {
    // The one list a patch hands out, given back by the host to fill again, sized once.
    merged.clear();
    merged.reserve(changed.len());
    if changed.len() < SORTED_CHANGES {
        changed.sort_unstable_by_key(|r| r.start);
        for r in changed.drain(..) {
            match merged.last_mut() {
                Some(m) if m.end >= r.start || joins(&cmds[m.end..r.start]) => m.end = m.end.max(r.end),
                _ => merged.push(r),
            }
        }
        return merged;
    }
    marks.clear();
    marks.resize(cmds.len().div_ceil(64), 0);
    for r in changed.drain(..) {
        for i in r {
            marks[i / 64] |= 1 << (i % 64);
        }
    }
    for (w, &word) in marks.iter().enumerate() {
        let mut bits = word;
        while bits != 0 {
            let skip = bits.trailing_zeros() as usize;
            let run = (bits >> skip).trailing_ones() as usize;
            let (start, end) = (w * 64 + skip, w * 64 + skip + run);
            match merged.last_mut() {
                Some(m) if m.end == start || joins(&cmds[m.end..start]) => m.end = end,
                _ => merged.push(start..end),
            }
            bits = if skip + run >= 64 {
                0
            } else {
                bits & !((1 << (skip + run)) - 1)
            };
        }
    }
    merged
}

/// Whether text in this style has decoration lines drawn through it.
pub(crate) fn decorated(style: &ComputedStyle) -> bool {
    !style.decorations.is_none()
}

/// Whether text in this style draws more than its glyphs: decoration lines or shadows (which only drawing it
/// again makes).
pub(crate) fn adorned(style: &ComputedStyle) -> bool {
    decorated(style) || !style.text_shadow.is_empty()
}

/// Whether text in this style is drawn: visible, and not transparent.
pub(crate) fn drawn_in(style: &ComputedStyle) -> bool {
    style.visibility == Visibility::Visible && !style.color.is_transparent()
}

/// The font metrics (as fractions of the font size) and edges an inline element's line fragments are measured
/// with.
pub(crate) struct SpanEdges {
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    /// Padding plus border, top, right, bottom, left.
    pub(crate) outer: [f32; 4],
    pub(crate) border: [f32; 4],
}

/// Inline element `span`'s fragment on `line` of text `t`, which starts at `at`: around its glyphs there, as tall as its font, out to
/// its border edge and rounded by its radii, and its border widths there. Broken over lines, it's sliced: its
/// start edge (padding, border and rounded corners) is only on the line it starts on, its end edge only on the
/// line it ends on. None if it has no glyphs on that line.
pub(crate) fn span_fragment(
    t: &TextLayout,
    at: (f32, f32),
    line: &Line,
    span: &InlineSpan,
    style: &ComputedStyle,
    ctx: &LengthCtx,
    edges: &SpanEdges,
) -> Option<(RRect, [f32; 4])> {
    let p = &t.paragraph;
    let shift = t.shift(line);
    let mut x0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    for g in &p.glyphs[line.glyphs.clone()] {
        if span.range.contains(&(g.cluster as usize)) {
            let x = g.x + shift;
            x0 = x0.min(x);
            x1 = x1.max(x + g.advance);
        }
    }
    if x0 >= x1 {
        return None;
    }
    let (mut outer, mut border) = (edges.outer, edges.border);
    let starts = line.range.contains(&span.range.start);
    let ends = span.range.end > 0 && line.range.contains(&(span.range.end - 1));
    let (left, right) = if style.direction == sprig_style::computed::TextDirection::Rtl {
        (ends, starts)
    } else {
        (starts, ends)
    };
    for (side, kept) in [(3, left), (1, right)] {
        if !kept {
            (outer[side], border[side]) = (0.0, 0.0);
        }
    }
    let rect = Rect::new(
        at.0 + x0 - outer[3],
        at.1 + line.baseline - edges.ascent * style.font_size - outer[0],
        x1 - x0 + outer[1] + outer[3],
        (edges.ascent + edges.descent) * style.font_size + outer[0] + outer[2],
    );
    // Top-left, top-right, bottom-right, bottom-left.
    let mut r = radii(style, rect, ctx);
    for (corner, kept) in [left, right, right, left].into_iter().enumerate() {
        if !kept {
            r[corner] = 0.0;
        }
    }
    Some((RRect::new(rect, r), border))
}

/// Whether an inline element draws a background, border or outline around its text.
pub(crate) fn span_decorated(style: &ComputedStyle) -> bool {
    let decorated = !style.background_color.resolve(style.color).is_transparent()
        || style.background_image.is_some()
        || !style.box_shadow.is_empty()
        || style.border_style.iter().any(|&s| s != BorderStyle::None)
        || style.outline_style != BorderStyle::None
        || style.border_image.as_deref().is_some_and(|b| b.shows());
    decorated && style.visibility == Visibility::Visible
}

/// A paragraph's glyph runs, as `(start, end)` glyph indices: consecutive glyphs of one font, size and style.
pub(crate) fn glyph_runs(p: &Paragraph) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        let first = p.glyphs.get(i)?;
        let j = p.glyphs[i + 1..]
            .iter()
            .position(|g| g.font != first.font || g.size != first.size || g.style != first.style)
            .map_or(p.glyphs.len(), |k| i + 1 + k);
        let run = (i, j);
        i = j;
        Some(run)
    })
}

impl<'a> Builder<'a> {
    pub(crate) fn text(&mut self, i: usize) {
        let layout = self.layout;
        let t = &layout.texts[i];
        let start = self.cmds.len();
        self.text_runs.clear();
        if !self.moved_text(i, t) {
            self.boxes = t.content.has_boxes();
            self.text_cmds(i, t);
            self.boxes = false;
        }
        let end = self.cmds.len();
        let cut = self.index.is_some() && self.may_cut(t);
        if let Some(index) = &mut self.index {
            index.texts[i] = narrow(start..end);
            index.drawn_texts.push(i as u32);
            index.text_units[i] = self.unit;
            index.text_space[i] = (self.space, cut);
            index.keys[i] = TextKey::of(t);
            let from = index.text_runs.len() as u32;
            index.text_runs.append(&mut self.text_runs);
            index.run_ranges[i] = from..index.text_runs.len() as u32;
            let nodes = t
                .content
                .run_styles
                .iter()
                .map(|r| r.node)
                .chain(t.content.spans.iter().map(|s| s.node));
            index.node_texts.extend(nodes.map(|node| (node, i as u32)));
        }
    }

    /// The highlights of text `i`.
    pub(crate) fn highlights(&self, i: usize) -> &'a [Highlight] {
        let all = &self.media.highlights[..];
        let from = all.partition_point(|h| (h.text as usize) < i);
        let to = from + all[from..].iter().take_while(|h| h.text as usize == i).count();
        &all[from..to]
    }

    /// Whether the user can select the glyphs of the text's run style `style`, which are drawn.
    pub(crate) fn selectable(&self, t: &TextLayout, style: u32) -> bool {
        t.content
            .run_styles
            .get(style as usize)
            .and_then(|r| self.styles.get(r.node))
            .is_some_and(|s| s.user_select == UserSelect::Text && s.visibility == Visibility::Visible)
    }

    pub(crate) fn text_cmds(&mut self, i: usize, t: &TextLayout) {
        let (ox, oy) = self.text_at(t);
        let p = &t.paragraph;

        // Inline elements' backgrounds and borders, one fragment per line they touch.
        for span in &t.content.spans {
            if span.range.is_empty() {
                continue;
            }
            self.text_runs.push(TextRun::Span(span.node));
            let Some(style) = self.styles.get(span.node) else {
                continue;
            };
            if !span_decorated(style) {
                continue;
            }
            let ctx = self.ctx(style);
            let edges = self.span_edges(p, span, style, &ctx);
            for line in &p.lines {
                if let Some((shape, border)) = span_fragment(t, (ox, oy), line, span, style, &ctx, &edges) {
                    self.decorate(span.node, style, &ctx, shape, shape.inset(border), border);
                }
            }
        }

        // Selected text, over the inline backgrounds and under the glyphs: a rectangle on each line, as tall as
        // the line, from the first selected glyph the user can select to the last.
        let lit = self.highlights(i);
        if !lit.is_empty() {
            // Drawn again whenever it changes, rather than recolored or moved.
            self.text_runs.push(TextRun::Cut);
        }
        for h in lit {
            for line in &p.lines {
                let shift = t.shift(line);
                let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
                for g in &p.glyphs[line.glyphs.clone()] {
                    if h.range.contains(&g.cluster) && self.selectable(t, g.style) {
                        x0 = x0.min(g.x + shift);
                        x1 = x1.max(g.x + shift + g.advance);
                    }
                }
                if x0 < x1 {
                    let rect = Rect::new(ox + x0, oy + line.top, x1 - x0, line.height);
                    self.cmds.push(Cmd::Fill {
                        shape: RRect::new(rect, [0.0; 4]),
                        paint: Paint::Solid(h.color),
                    });
                }
            }
        }

        // Glyph runs: consecutive glyphs of one font, size and style, each moved by its line's alignment.
        let mut line = 0;
        let mut shift = p.lines.first().map_or(0.0, |l| t.shift(l));
        self.cut_lines(t);
        self.text_shadows(t);
        let cuts = std::mem::take(&mut self.cuts);
        if !cuts.is_empty() {
            self.text_runs.push(TextRun::Cut);
        }
        // The font and size the text's decoration lines are placed by: its first decorated run's, so one line
        // stays one line through bold or smaller words.
        let mut placed_by = None;
        for (i, j) in glyph_runs(p) {
            let first = p.glyphs[i];
            let run = t.content.run_styles.get(first.style as usize);
            let style = self.run_style(t, first.style);
            // Lines through the text, drawn even where its color is transparent: underlines and overlines go
            // under the glyphs, and line-throughs over them.
            let decorations = run
                .and_then(|r| self.styles.get(r.node))
                .filter(|s| s.visibility == Visibility::Visible && decorated(s))
                .map(|s| s.decorations);
            if let Some(d) = decorations {
                let by = *placed_by.get_or_insert((first.font, first.size));
                self.decoration(t, i..j, by, [d.underline, d.overline, None], &cuts);
            }
            if let Some(run) = run {
                self.text_runs.push(TextRun::Glyphs {
                    node: run.node,
                    drawn: style.is_some(),
                    style: first.style,
                });
            }
            if let Some(style) = style {
                let skew = if run.is_some_and(|r| r.synthetic_italic) {
                    ITALIC_SKEW
                } else {
                    0.0
                };
                let (font, size, color) = (first.font, first.size, style.color);
                if p.lines.len() <= 1 && cuts.is_empty() {
                    // One line with nothing cut (most text): every glyph, moved by its alignment.
                    let positions = p.glyphs[i..j].iter().map(|g| GlyphPos {
                        glyph: g.glyph,
                        x: g.x + shift,
                        y: g.y,
                    });
                    self.push_glyphs(font, size, color, [skew, 0.0], [ox, oy], positions);
                } else {
                    let positions = p.glyphs[i..j].iter().enumerate().filter_map(|(k, g)| {
                        while line + 1 < p.lines.len() && i + k >= p.lines[line].glyphs.end {
                            line += 1;
                            shift = t.shift(&p.lines[line]);
                        }
                        (!Cut::hides(&cuts, line, i + k)).then_some(GlyphPos {
                            glyph: g.glyph,
                            x: g.x + shift,
                            y: g.y,
                        })
                    });
                    self.push_glyphs(font, size, color, [skew, 0.0], [ox, oy], positions);
                }
            }
            if let Some((d, by)) = decorations.zip(placed_by) {
                self.decoration(t, i..j, by, [None, None, d.line_through], &cuts);
            }
        }
        for c in &cuts {
            if let Some(style) = self.run_style(t, c.style) {
                let skew = self.skew(t, c.style);
                let Some(&sprig_text::Glyph { font, size, .. }) = c.ellipsis.glyphs.first() else {
                    continue;
                };
                self.push_glyphs(font, size, style.color, [skew, 0.0], [ox, oy], c.glyphs());
            }
        }
        self.cuts = cuts;

        // Inline elements' outlines, over their text, one per line fragment.
        for span in &t.content.spans {
            let Some(style) = self.styles.get(span.node) else {
                continue;
            };
            if span.range.is_empty()
                || style.outline_style == BorderStyle::None
                || style.visibility != Visibility::Visible
            {
                continue;
            }
            let ctx = self.ctx(style);
            let edges = self.span_edges(p, span, style, &ctx);
            for line in &p.lines {
                if let Some((shape, _)) = span_fragment(t, (ox, oy), line, span, style, &ctx, &edges) {
                    self.outline(style, &ctx, shape);
                }
            }
        }
    }

    /// The shadows of text `t`, under all of it: each glyph run's shadows, the last first since the first is on
    /// top, drawn even where the text's color is transparent.
    pub(crate) fn text_shadows(&mut self, t: &TextLayout) {
        let p = &t.paragraph;
        let (ox, oy) = self.text_at(t);
        let styles = self.styles;
        let style_of = |s: u32| {
            let run = t.content.run_styles.get(s as usize)?;
            styles
                .get(run.node)
                .filter(|st| st.visibility == Visibility::Visible && !st.text_shadow.is_empty())
        };
        if !t
            .content
            .run_styles
            .iter()
            .enumerate()
            .any(|(s, _)| style_of(s as u32).is_some())
        {
            return;
        }
        let cuts = std::mem::take(&mut self.cuts);
        let mut line = 0;
        let mut shift = p.lines.first().map_or(0.0, |l| t.shift(l));
        for (i, j) in glyph_runs(p) {
            let first = p.glyphs[i];
            let Some(style) = style_of(first.style) else {
                continue;
            };
            let skew = if t.content.run_styles[first.style as usize].synthetic_italic {
                ITALIC_SKEW
            } else {
                0.0
            };
            let ctx = self.ctx(style);
            let from = (line, shift);
            for s in style.text_shadow.iter().rev() {
                let color = s.color.resolve(style.color);
                if color.is_transparent() {
                    continue;
                }
                (line, shift) = from;
                let positions = p.glyphs[i..j].iter().enumerate().filter_map(|(k, g)| {
                    while line + 1 < p.lines.len() && i + k >= p.lines[line].glyphs.end {
                        line += 1;
                        shift = t.shift(&p.lines[line]);
                    }
                    (!Cut::hides(&cuts, line, i + k)).then_some(GlyphPos {
                        glyph: g.glyph,
                        x: g.x + shift,
                        y: g.y,
                    })
                });
                let origin = [ox + px(s.x, &ctx), oy + px(s.y, &ctx)];
                let blur = px(s.blur, &ctx).max(0.0) / 2.0;
                self.push_glyphs(first.font, first.size, color, [skew, blur], origin, positions);
            }
        }
        for c in &cuts {
            let Some(style) = style_of(c.style) else {
                continue;
            };
            let ctx = self.ctx(style);
            let skew = self.skew(t, c.style);
            let Some(&sprig_text::Glyph { font, size, .. }) = c.ellipsis.glyphs.first() else {
                continue;
            };
            for s in style.text_shadow.iter().rev() {
                let color = s.color.resolve(style.color);
                if !color.is_transparent() {
                    let origin = [ox + px(s.x, &ctx), oy + px(s.y, &ctx)];
                    let blur = px(s.blur, &ctx).max(0.0) / 2.0;
                    self.push_glyphs(font, size, color, [skew, blur], origin, c.glyphs());
                }
            }
        }
        self.cuts = cuts;
    }

    /// The shear of text `t`'s glyph runs in run style `style`: synthetic italics lean.
    pub(crate) fn skew(&self, t: &TextLayout, style: u32) -> f32 {
        if t.content
            .run_styles
            .get(style as usize)
            .is_some_and(|r| r.synthetic_italic)
        {
            ITALIC_SKEW
        } else {
            0.0
        }
    }

    /// Where text `t`'s lines end, in its paragraph, when its container clips it and asks for an ellipsis and
    /// a line runs past that end: the container's content edge. None otherwise.
    pub(crate) fn cut_limit(&self, t: &TextLayout) -> Option<f32> {
        if !self.may_cut(t) {
            return None;
        }
        let b = self.layout.box_of(t.owner)?;
        let limit = b.rect.right() - b.border[1] - b.padding[1] - t.rect.x;
        let over = |l: &Line| l.x + t.shift(l) + l.width > limit + 0.01;
        t.paragraph.lines.iter().any(over).then_some(limit)
    }

    /// Whether text `t`'s container clips it and asks for an ellipsis, so that its lines may be cut short.
    pub(crate) fn may_cut(&self, t: &TextLayout) -> bool {
        self.styles
            .get(t.owner)
            .is_some_and(|s| s.text_overflow == TextOverflow::Ellipsis && s.overflow_x != Overflow::Visible)
    }

    /// Fills `cuts` with where text `t`'s lines end in an ellipsis: each line past its container's end (see
    /// [`Builder::cut_limit`]) keeps the glyphs that fit with the ellipsis after them.
    pub(crate) fn cut_lines(&mut self, t: &TextLayout) {
        self.cuts.clear();
        let Some(limit) = self.cut_limit(t) else {
            return;
        };
        let p = &t.paragraph;
        for (n, line) in p.lines.iter().enumerate() {
            let shift = t.shift(line);
            if line.x + shift + line.width <= limit + 0.01 {
                continue;
            }
            let glyphs = &p.glyphs[line.glyphs.clone()];
            let Some(over) = glyphs
                .iter()
                .find(|g| g.x + shift + g.advance > limit)
                .or(glyphs.last())
            else {
                continue;
            };
            let run = [sprig_text::TextRun {
                range: 0..ELLIPSIS.len(),
                font: over.font,
                size: over.size,
                style: over.style,
                letter_spacing: 0.0,
                inline_box: None,
                vertical_align: sprig_text::VerticalAlign::default(),
                edges: [0.0; 2],
            }];
            let params = ParagraphParams {
                width: None,
                wrap: false,
                break_words: sprig_text::BreakWords::Overflowing,
                align: TextAlign::Start,
                line_height: None,
            };
            let ellipsis = self.engine.layout_shared(ELLIPSIS, &run, &params);
            let width = ellipsis.lines.first().map_or(0.0, |l| l.width);
            let keep = glyphs
                .iter()
                .position(|g| g.x + shift + g.advance > limit - width)
                .unwrap_or(glyphs.len());
            let x = keep.checked_sub(1).map_or(line.x, |k| glyphs[k].x + glyphs[k].advance) + shift;
            self.cuts.push(Cut {
                line: n,
                glyph: line.glyphs.start + keep,
                x,
                y: over.y,
                style: over.style,
                ellipsis,
            });
        }
    }

    /// What inline element `span`'s line fragments are measured with: the ascent and descent of the font its
    /// first glyph is in, and its padding and border widths.
    pub(crate) fn span_edges(
        &self,
        p: &Paragraph,
        span: &InlineSpan,
        style: &ComputedStyle,
        ctx: &LengthCtx,
    ) -> SpanEdges {
        let font = p
            .glyphs
            .iter()
            .find(|g| span.range.contains(&(g.cluster as usize)))
            .map(|g| g.font);
        let (ascent, descent) = font.map_or((0.8, 0.2), |f| {
            let (a, d, _) = self.engine.metrics(f);
            (a, d)
        });
        let padding = map4(style.padding, |l| l.resolve(0.0, ctx));
        let border = map4([0, 1, 2, 3], |i| style.border_px(i, ctx));
        SpanEdges {
            ascent,
            descent,
            outer: map4([0, 1, 2, 3], |i| padding[i] + border[i]),
            border,
        }
    }

    /// Draws decoration lines (underline, overline, line-through, each in its color and style if drawn) through
    /// the glyphs `glyphs` of text `t`, placed by the metrics of font `by` at its size, on each line they're on:
    /// from the first glyph's start to the last's end, without the spaces that end a line. Each is snapped to
    /// whole pixels, so a thin line is crisp.
    pub(crate) fn decoration(
        &mut self,
        t: &TextLayout,
        glyphs: Range<usize>,
        by: (FontId, f32),
        lines: [Option<Decoration>; 3],
        cuts: &[Cut],
    ) {
        let p = &t.paragraph;
        let (ox, oy) = self.text_at(t);
        let (font, size) = by;
        let (under_y, thickness) = self.engine.underline(font);
        let (ascent, _, _) = self.engine.metrics(font);
        let h = (thickness * size).round().max(1.0);
        // Above the baseline: the underline's center from the font; the overline's top at the ascent; the
        // line-through a third of the ascent up, about half the x-height.
        let centers = [under_y * size, ascent * size - 0.5 * h, ascent * size / 3.0];
        for (n, line) in p.lines.iter().enumerate() {
            let end = cuts.iter().find(|c| c.line == n).map_or(line.glyphs.end, |c| c.glyph);
            let (a, b) = (line.glyphs.start.max(glyphs.start), end.min(glyphs.end));
            if a >= b {
                continue;
            }
            let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
            for g in &p.glyphs[a..b] {
                x0 = x0.min(g.x);
                x1 = x1.max(g.x + g.advance);
            }
            let (x0, x1) = (x0.max(line.x), x1.min(line.x + line.width));
            if x0 >= x1 {
                continue;
            }
            let shift = t.shift(line);
            for (d, center) in lines.iter().zip(centers) {
                let Some(d) = *d else { continue };
                let top = (oy + line.baseline - center - 0.5 * h).round();
                self.decoration_line(d, Rect::new(ox + x0 + shift, top, x1 - x0, h));
            }
        }
    }

    /// Draws one decoration line where a solid one fills `rect`, as thick as it is tall.
    pub(crate) fn decoration_line(&mut self, d: Decoration, rect: Rect) {
        let h = rect.h;
        let fill = |rect: Rect, paint| Cmd::Fill {
            shape: RRect::new(rect, [0.0; 4]),
            paint,
        };
        match d.style {
            DecorationStyle::Solid => self.cmds.push(fill(rect, Paint::Solid(d.color))),
            DecorationStyle::Double => {
                // Centered on where the solid line is.
                for dy in [-h, h] {
                    self.cmds
                        .push(fill(Rect { y: rect.y + dy, ..rect }, Paint::Solid(d.color)));
                }
            }
            DecorationStyle::Dotted | DecorationStyle::Dashed => {
                // A repeating gradient, on and off, from a whole pixel so each dot or dash is crisp.
                let on = if d.style == DecorationStyle::Dotted { h } else { 3.0 * h };
                let x = rect.x.round();
                let clear = d.color.with_alpha(0.0);
                let stops = [(0.0, d.color), (0.5, d.color), (0.5, clear), (1.0, clear)];
                self.cmds.push(fill(
                    rect,
                    Paint::Linear {
                        start: [x, rect.y],
                        end: [x + 2.0 * on, rect.y],
                        stops: stops.map(|(offset, color)| Stop { offset, color }).into(),
                        repeat: true,
                        tile: None,
                    },
                ));
            }
            DecorationStyle::Wavy => {
                // Half waves up and down, a stroke as thick as the line, about its middle.
                let (half, rise) = (2.0 * h.max(1.0), 2.0 * h.max(1.0));
                let mut b = vector::PathBuilder::new();
                b.move_to([0.0, 0.0]);
                let (mut x, mut up) = (0.0, true);
                while x < rect.w {
                    let step = half.min(rect.w - x);
                    let y = if up { -rise } else { rise } * step / half;
                    b.quad_to([x + 0.5 * step, y], [x + step, 0.0]);
                    (x, up) = (x + step, !up);
                }
                self.cmds.push(Cmd::Path {
                    path: Arc::new(b.finish()),
                    transform: [1.0, 0.0, 0.0, 1.0, rect.x, rect.y + 0.5 * h],
                    style: vector::PathStyle::Stroke(vector::Stroke {
                        width: h,
                        ..Default::default()
                    }),
                    brush: Brush::Solid(d.color),
                });
            }
        }
    }

    /// Draws text `i`, laid out as `t`, by moving the glyph runs the previous build drew for it, when it has the
    /// same [`TextKey`], draws the same runs and no inline element's background or border: its glyphs are where
    /// they were in its paragraph, so only its origin, colors and skew are set again. Returns false, drawing
    /// nothing, otherwise; then its old runs are emptied to fill again.
    pub(crate) fn moved_text(&mut self, i: usize, t: &TextLayout) -> bool {
        let styles = self.styles;
        // A patch has no list before to move from; selected text draws more than its glyphs.
        if self.prev.is_none() || !self.highlights(i).is_empty() {
            return false;
        }
        let cut = self.cut_limit(t).is_some();
        let Some(prev) = &mut self.prev else {
            return false;
        };
        let local = (t.rect.x - self.origin.0, t.rect.y - self.origin.1);
        let range = prev.texts.get(i).map_or(0..0, wide);
        let runs = prev.run_ranges.get(i).cloned().unwrap_or(STALE_RUNS);
        let key = TextKey::of(t);
        let same = key.paragraph != 0
            && !t.content.has_boxes()
            && prev.keys.get(i) == Some(&key)
            && runs != STALE_RUNS
            && (runs.end as usize) <= prev.text_runs.len()
            && range.end <= prev.cmds.len()
            && prev.cmds[range.clone()].iter().all(|c| matches!(c, Cmd::Glyphs { .. }));
        let spans = t.content.spans.iter().filter(|s| !s.range.is_empty());
        let old = &prev.text_runs[if same {
            runs.start as usize..runs.end as usize
        } else {
            0..0
        }];
        let mut drawn = 0;
        let same = same
            && !spans.clone().any(|s| styles.get(s.node).is_some_and(span_decorated))
            && !t
                .content
                .run_styles
                .iter()
                .any(|r| styles.get(r.node).is_some_and(adorned))
            && !cut
            && old.iter().all(|r| match *r {
                TextRun::Cut => false,
                TextRun::Span(_) => true,
                TextRun::Glyphs { drawn: was, style, .. } => {
                    let now = t
                        .content
                        .run_styles
                        .get(style as usize)
                        .map(|r| styles.get(r.node).is_some_and(drawn_in));
                    drawn += usize::from(was);
                    now == Some(was)
                }
            })
            && drawn == range.len();
        if !same {
            return false;
        }
        self.text_runs.extend(spans.map(|s| TextRun::Span(s.node)));
        let first = self.cmds.len();
        let mut at = range.start;
        for r in &prev.text_runs[runs.start as usize..runs.end as usize] {
            let &TextRun::Glyphs { drawn, style, .. } = r else {
                continue;
            };
            let run = &t.content.run_styles[style as usize];
            self.text_runs.push(TextRun::Glyphs {
                node: run.node,
                drawn,
                style,
            });
            let Some(s) = styles.get(run.node).filter(|_| drawn) else {
                continue;
            };
            let mut cmd = std::mem::replace(&mut prev.cmds[at], Cmd::PopClip);
            at += 1;
            if let Cmd::Glyphs {
                color,
                skew,
                origin,
                glyphs,
                ..
            } = &mut cmd
            {
                *color = s.color;
                *skew = if run.synthetic_italic { ITALIC_SKEW } else { 0.0 };
                *origin = [local.0, local.1];
                *glyphs = append_run(&mut self.glyphs, &prev.glyphs[glyphs.range()]);
            }
            self.cmds.push(cmd);
        }
        if let Some(index) = &mut self.index {
            index.moved += self.cmds.len() - first;
        }
        true
    }

    /// The style a text's glyph run of style `style` is drawn in, if it's drawn: visible, and not transparent.
    pub(crate) fn run_style(&self, t: &TextLayout, style: u32) -> Option<&'a ComputedStyle> {
        let run = t.content.run_styles.get(style as usize)?;
        self.styles.get(run.node).filter(|s| {
            drawn_in(s)
                || (s.visibility == Visibility::Visible
                    && self.media.color_track(self.tree, self.styles, run.node).is_some())
        })
    }

    /// Recolors text `i`, drawn as `old` (at `start` in the list) from the layout it has now, when its color is
    /// all that can have changed: it draws the same glyph runs, and no inline element's background or border.
    /// Pushes each run's command and color to `out`; returns false, pushing nothing, when it draws anything else.
    pub(crate) fn recolor(&self, i: usize, old: &[Cmd], start: usize, out: &mut Vec<(usize, Color)>) -> bool {
        let t = &self.layout.texts[i];
        let p = &t.paragraph;
        let decorated = t
            .content
            .spans
            .iter()
            .any(|span| !span.range.is_empty() && self.styles.get(span.node).is_some_and(span_decorated))
            || t.content
                .run_styles
                .iter()
                .any(|r| self.styles.get(r.node).is_some_and(adorned));
        if decorated {
            return false;
        }
        let mark = out.len();
        let mut old = old.iter().enumerate();
        for (g, end) in glyph_runs(p) {
            let first = p.glyphs[g];
            let Some(style) = self.run_style(t, first.style) else {
                continue;
            };
            let skew = if t.content.run_styles[first.style as usize].synthetic_italic {
                ITALIC_SKEW
            } else {
                0.0
            };
            match old.next() {
                Some((
                    k,
                    Cmd::Glyphs {
                        font,
                        size,
                        skew: s,
                        glyphs,
                        ..
                    },
                )) if (*font, *size, *s, glyphs.len()) == (first.font, first.size, skew, end - g) => {
                    out.push((start + k, style.color));
                }
                _ => {
                    out.truncate(mark);
                    return false;
                }
            }
        }
        if old.next().is_some() {
            out.truncate(mark);
            return false;
        }
        true
    }

    /// Pushes a glyph run, its glyphs at the end of the builder's.
    pub(crate) fn push_glyphs(
        &mut self,
        font: FontId,
        size: f32,
        color: Color,
        [skew, blur]: [f32; 2],
        origin: [f32; 2],
        positions: impl Iterator<Item = GlyphPos>,
    ) {
        let start = self.glyphs.len() as u32;
        // A run with glyphs cut for an ellipsis can't say how many it keeps, only how many at most: room for that
        // many at once, not growing a few at a time.
        let (fewest, most) = positions.size_hint();
        self.glyphs.reserve(most.unwrap_or(fewest));
        if self.boxes {
            // An inline box's glyph holds its place in the text; the box draws itself.
            self.glyphs
                .extend(positions.filter(|g| g.glyph != sprig_text::INLINE_BOX));
        } else {
            self.glyphs.extend(positions);
        }
        let glyphs = GlyphRun {
            start,
            end: self.glyphs.len() as u32,
        };
        self.cmds.push(Cmd::Glyphs {
            font,
            size,
            color,
            skew,
            blur,
            origin,
            glyphs,
        });
    }
}
