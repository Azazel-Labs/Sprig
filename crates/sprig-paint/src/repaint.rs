//! Changing a display list in place: patches, scrolling, and their work.

use super::*;

/// Repaints in place the boxes of `nodes` and the text they style, and the texts at `texts` (indices into the
/// layout's texts), after changes to their styles or their layout; of the boxes of `redrawn`, none of them in
/// `nodes`, it repaints only what they draw in their content box (an animation's frame, an svg's drawing), their
/// style and box being as they were. Of `nodes`, those also in `recolored` (in order) changed only in their colors
/// and were laid out where they were: their fills and borders are recolored in place. The layout must have the same boxes and texts in the same order as the one
/// the list was built from. Returns the ranges of commands that changed, merged and
/// in order. `None` means the change altered the list's shape (a box gained or lost a shadow, a layer or its
/// paint, a clip moved, text gained a line, say) and it must be built again; nothing is changed then.
#[allow(clippy::too_many_arguments)]
pub fn patch(
    list: &mut DisplayList,
    index: &mut PaintIndex,
    nodes: &[NodeId],
    recolored: &[NodeId],
    redrawn: &[NodeId],
    texts: &[usize],
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    layout: &LayoutResult,
    engine: &mut TextEngine,
    viewport: (f32, f32),
    media: &Media,
) -> Option<Vec<Range<usize>>> {
    let (canvas, propagated) = canvas_background(tree, atoms, styles);
    // A scroll container scrolled into a chunk that draws other children: built again, from its reaches.
    if index.reaches_hold
        || propagated != index.propagated
        || index.boxes.len() != layout.boxes.len()
        || index.texts.len() != layout.texts.len()
        || index.dead > DEAD_GLYPHS.max(list.glyphs.len().saturating_sub(index.dead))
    {
        return None;
    }
    let mut b = Builder {
        tree,
        atoms,
        canvas_tag: atoms.get("canvas"),
        svg_tag: atoms.get("svg"),
        media,
        glyphs: std::mem::take(&mut index.patch_glyphs),
        prev: None,
        text_runs: std::mem::take(&mut index.work.text_runs),
        cuts: Vec::new(),
        boxes: false,
        svg: std::mem::take(&mut index.svg),
        svg_gen: index.svg_gen,
        styles,
        layout,
        engine,
        viewport,
        propagated,
        cmds: std::mem::take(&mut index.scratch),
        index: None,
        lottie: std::mem::take(&mut index.lottie),
        svg_text: std::mem::take(&mut index.svg_text),
        readers: std::mem::take(&mut index.readers),
        read_outside: std::cell::Cell::new(false),
        origin: (0.0, 0.0),
        space: NO_CMD,
        unit: NO_CMD,
    };
    let mut work = std::mem::take(&mut index.work);
    // A child's change may change what its parent's border lays under its edges: the parent is patched too.
    let seam_nodes = seamed_parents(index, tree, nodes);
    let nodes = seam_nodes.as_deref().unwrap_or(nodes);
    // A change that would draw other children of a scroll container than it does is a rebuild.
    let mut result = if b.windows_hold(index, nodes, texts) {
        patch_with(&mut b, &mut work, list, index, nodes, recolored, redrawn, texts, canvas)
    } else {
        None
    };
    if let Some(ranges) = &mut result {
        let mut tied = Vec::new();
        attach_tracks(list, index, tree, styles, layout, viewport, media, &mut tied);
        if !tied.is_empty() {
            ranges.extend(tied.into_iter().map(|c| c..c + 1));
            ranges.sort_unstable_by_key(|r| r.start);
            let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
            for r in ranges.drain(..) {
                match merged.last_mut() {
                    Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
                    _ => merged.push(r),
                }
            }
            *ranges = merged;
        }
    }
    index.work = work;
    index.work.text_runs = std::mem::take(&mut b.text_runs);
    // Whatever happened, the builder's memory goes back for the next patch.
    recycle_paths(&mut b.lottie, &mut b.cmds);
    b.glyphs.clear();
    (index.patch_glyphs, index.scratch, index.svg, index.lottie) = (b.glyphs, b.cmds, b.svg, b.lottie);
    index.readers = b.readers;
    index.svg_text = b.svg_text;
    result
}

/// `nodes` and the parents of them whose border lays its color under their children's edges, in order, if any
/// are: `None` when it's just `nodes`.
fn seamed_parents(index: &mut PaintIndex, tree: &Tree, nodes: &[NodeId]) -> Option<Vec<NodeId>> {
    if index.seamed.is_empty() {
        return None;
    }
    index.seamed.sort_unstable();
    index.seamed.dedup();
    let seamed = &index.seamed;
    let parent = |n: NodeId| {
        tree.get(n)
            .and_then(|n| n.parent())
            .filter(|p| seamed.binary_search(p).is_ok())
    };
    if !nodes.iter().any(|&n| parent(n).is_some()) {
        return None;
    }
    let mut all: Vec<NodeId> = nodes
        .iter()
        .copied()
        .chain(nodes.iter().filter_map(|&n| parent(n)))
        .collect();
    all.sort_unstable();
    all.dedup();
    Some(all)
}

/// Moves the content of the scroll containers `nodes` to their offsets in `media`, rewriting each one's scroll
/// transform and scrollbars (to their ranges in `media` too) and nothing else. Returns the commands that changed, in order, or `None` if one isn't a scroll
/// container in the list, or one scrolled so far that other children of it are drawn: then [`slide`] its window
/// along, or [`patch`] them instead, or [`rebuild`], with nothing else changed since the list was built or patched.
pub fn scroll(
    list: &mut DisplayList,
    index: &mut PaintIndex,
    layout: &LayoutResult,
    styles: &Styles,
    media: &Media,
    nodes: &[NodeId],
) -> Option<Vec<Range<usize>>> {
    index.reaches_hold = false;
    let mut bars = std::mem::take(&mut index.work.bars);
    bars.clear();
    // Every one is checked first, so nothing changes when one can't be scrolled in place.
    for &node in nodes {
        let b = layout.box_index(node)?;
        let bc = index.boxes.get(b)?;
        let i = bc.scroll()?;
        matches!(list.cmds.get(i), Some(Cmd::PushTransform(_))).then_some(())?;
        if let Some(at) = bc.bars() {
            // Drawn where the clip is, the padding box in the coordinates the box draws in.
            let (Some(Cmd::PushClip(clip)), Some(style)) = (bc.clip().and_then(|c| list.cmds.get(c)), styles.get(node))
            else {
                return None;
            };
            let start = bars.len();
            let range = media.scroll_range.get(&node).copied().unwrap_or_default();
            scrollbar_cmds(&mut bars, clip.rect, media.scroll_offset(node), range, style);
            if !same_bars(&list.cmds, at, bars.len() - start) {
                index.work.bars = bars;
                return None;
            }
        }
        if let Some(w) = index.window(b) {
            let rect = window_rect(layout, media, b);
            if index.windows[w].rect != rect && !index.window_holds(w, rect) {
                index.reaches_hold = true;
                return None;
            }
        }
    }
    // Scrolled into another chunk that draws the same children: the window is the new one from now on.
    for &node in nodes {
        let b = layout.box_index(node)?;
        if let Some(w) = index.window(b) {
            index.move_window(w, window_rect(layout, media, b));
        }
    }
    let mut changed = std::mem::take(&mut index.work.spare);
    changed.clear();
    changed.reserve(nodes.len());
    let mut drawn = bars.drain(..);
    for &node in nodes {
        let bc = index.boxes[layout.box_index(node)?];
        let i = bc.scroll()?;
        let cmd = scroll_transform(media.scroll_offset(node));
        if list.cmds[i] != cmd {
            list.cmds[i] = cmd;
            changed.push(i..i + 1);
        }
        if let Some(at) = bc.bars() {
            let mut end = at;
            while let Some(Cmd::Fill { .. }) = list.cmds.get(end) {
                let cmd = drawn.next()?;
                if list.cmds[end] != cmd {
                    list.cmds[end] = cmd;
                    changed.push(end..end + 1);
                }
                end += 1;
            }
        }
    }
    drop(drawn);
    index.work.bars = bars;
    changed.sort_unstable_by_key(|r| r.start);
    changed.dedup();
    Some(changed)
}

/// Whether a scroll container's scrollbars, at `at` in `cmds`, are `n` commands long, as those that replace them
/// are: fills, and the container's `PopClip` after them.
pub(crate) fn same_bars(cmds: &[Cmd], at: usize, n: usize) -> bool {
    cmds.get(at..at + n)
        .is_some_and(|c| c.iter().all(|c| matches!(c, Cmd::Fill { .. })))
        && matches!(cmds.get(at + n), Some(Cmd::PopClip))
}

/// [`patch`]'s work, with its builder.
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_with(
    b: &mut Builder<'_>,
    work: &mut PatchWork,
    list: &mut DisplayList,
    index: &mut PaintIndex,
    nodes: &[NodeId],
    recolored: &[NodeId],
    redrawn: &[NodeId],
    texts: &[usize],
    canvas: Color,
) -> Option<Vec<Range<usize>>> {
    let (layout, styles) = (b.layout, b.styles);
    // Build every replacement first, so a change that can't be patched leaves the list as it was. Each edit is
    // the range of the list it replaces and where its commands start in `b.cmds`.
    let PatchWork {
        edits,
        texts: redraw,
        recolors,
        decor_colors,
        changed,
        marks,
        spare,
        lotties,
        ..
    } = work;
    edits.clear();
    lotties.clear();
    redraw.clear();
    recolors.clear();
    decor_colors.clear();
    changed.clear();
    redraw.extend(texts.iter().map(|&t| (t as u32, true)));
    let texts = redraw;
    // Nodes in order (as they usually are) find their texts from where the last left off.
    let (mut from, mut last) = (0, None);
    // The last group's origin, as most boxes in a row are in the same group (a card's), or are the group the
    // next ones are in.
    let mut origins = Origins::default();
    for &node in nodes {
        if last.is_some_and(|l| node < l) {
            from = 0;
        }
        last = Some(node);
        let rest = &index.node_texts[from..];
        from += match rest.iter().take(4).position(|&(n, _)| n >= node) {
            Some(k) => k,
            None => rest.partition_point(|&(n, _)| n < node),
        };
        texts.extend(
            index.node_texts[from..]
                .iter()
                .take_while(|&&(n, _)| n == node)
                .map(|&(_, t)| (t, false)),
        );
        let Some(i) = layout.box_index(node) else { continue };
        // A scroll container's child that isn't drawn, and still doesn't reach into view, draws nothing.
        if index.culled(i, false) {
            continue;
        }
        let bc = &index.boxes[i];
        let style = styles.get(node)?;
        let fades = b.media.fades(node);
        let (painted, layered) = (style.opacity > 0.0 || fades, style.opacity < 1.0 || fades);
        if painted != bc.is_painted() || (painted && layered != bc.layer().is_some()) {
            return None;
        }
        if !painted {
            continue;
        }
        // Restyled in its colors alone, and where it was: its fills and borders take them in place.
        if !recolored.is_empty()
            && recolored.binary_search(&node).is_ok()
            && b.recolor_box(list, bc, &layout.boxes[i], style, decor_colors)
        {
            continue;
        }
        let ctx = b.ctx(style);
        b.origin = origins.of(layout, bc.space);
        let outer = b.local(&layout.boxes[i]);
        let transform = drawn_transform(style, outer.rect, &ctx, b.media, node);
        if transform.is_some() != bc.transform().is_some() {
            return None;
        }
        if let (Some(at), Some(t)) = (bc.transform(), transform) {
            edits.push(Edit::new(at..at + 1, b.cmds.len()));
            b.cmds.push(Cmd::PushTransform(t));
        }
        if let Some(l) = bc.layer() {
            // One that became isolated, or stopped being, is a pass more or less: a rebuild.
            let opacity = style.opacity;
            let cmd = match list.cmds.get(l) {
                Some(Cmd::PushLayer { .. }) if style.isolation == Isolation::Isolate => Cmd::PushLayer { opacity },
                Some(Cmd::PushOpacity { .. }) if style.isolation == Isolation::Auto => Cmd::PushOpacity { opacity },
                _ => return None,
            };
            edits.push(Edit::new(l..l + 1, b.cmds.len()));
            b.cmds.push(cmd);
        }
        // Clips aren't patched (on the GPU, everything inside refers to them): one that changed is a rebuild.
        // (Most boxes have none, before or now.)
        let clip_path = !matches!(style.clip_path, ClipPathValue::None);
        if clip_path || bc.clip_path().is_some() {
            match (bc.clip_path(), b.box_clip(&outer, style)) {
                (None, None) => {}
                (Some(at), Some(c)) if list.cmds.get(at) == Some(&c) => {}
                _ => return None,
            }
        }
        if bc.clip().is_some() != style.clips() {
            return None;
        }
        if let Some(c) = bc.clip()
            && list.cmds.get(c) != Some(&Cmd::PushClip(b.clip_shape(&outer, style)))
        {
            return None;
        }
        match bc.scroll() {
            Some(at) if scrolls(style) => {
                edits.push(Edit::new(at..at + 1, b.cmds.len()));
                b.cmds.push(scroll_transform(b.media.scroll_offset(node)));
            }
            None if !scrolls(style) => {}
            _ => return None,
        }
        // A mask whose region or drawing changed shape is a rebuild; what it draws can change in place.
        let at = b.cmds.len();
        let masked = !matches!(style.mask, MaskValue::None) && b.box_mask(&outer, style);
        match bc.mask() {
            None if !masked => {}
            Some(r) if masked && b.cmds.len() - at == r.len() && list.cmds.get(r.start) == b.cmds.get(at) => {
                edits.push(Edit::new(r.clone(), at));
            }
            _ => return None,
        }
        // A filter that came or went is a pass more or less: a rebuild. One that changed is rewritten.
        match (bc.filter(), b.box_filter(style)) {
            (None, None) => {}
            (Some(at), Some(f)) => {
                if list.cmds.get(at) != Some(&f) {
                    edits.push(Edit::new(at..at + 1, b.cmds.len()));
                    b.cmds.push(f);
                }
            }
            _ => return None,
        }
        // A group moves to where it is now, and draws in its own coordinates.
        let group = transform.is_none() && !layered && bc.clip_path().is_none() && !masked && bc.filter().is_none();
        if (group && groups(layout, &outer, style)) != bc.group().is_some() {
            return None;
        }
        if let Some(at) = bc.group() {
            let o = origins.of(layout, i as u32);
            // Restyled where it was (a theme), its transform is as it was. (A group's is only ever a move.)
            let (x, y) = (o.0 - b.origin.0, o.1 - b.origin.1);
            if !matches!(list.cmds.get(at), Some(Cmd::PushTransform([.., tx, ty])) if *tx == x && *ty == y) {
                edits.push(Edit::new(at..at + 1, b.cmds.len()));
                b.cmds.push(group_transform(o, b.origin));
            }
            b.origin = o;
        }
        let inner = b.local(&layout.boxes[i]);
        let at = b.cmds.len();
        if b.box_decor(&inner, style) {
            index.seamed.push(node);
        }
        let bc = &index.boxes[i];
        if b.cmds.len() - at != bc.decor.len() {
            return None;
        }
        edits.push(Edit::new(bc.decor.range(), at));
        let at = b.cmds.len();
        b.content(&inner, style);
        if b.cmds.len() - at != bc.content().len() {
            return None;
        }
        edits.push(Edit::new(bc.content().range(), at));
        if let Some(bars) = bc.bars() {
            let at = b.cmds.len();
            let range = b.media.scroll_range.get(&node).copied().unwrap_or_default();
            scrollbar_cmds(
                &mut b.cmds,
                inner.padding_box(),
                b.media.scroll_offset(node),
                range,
                style,
            );
            let n = b.cmds.len() - at;
            if !same_bars(&list.cmds, bars, n) {
                return None;
            }
            edits.push(Edit::new(bars..bars + n, at));
        }
        let at = b.cmds.len();
        b.box_outline(&inner, style);
        if b.cmds.len() - at != bc.outline.len() {
            return None;
        }
        edits.push(Edit::new(bc.outline.range(), at));
        // Restyled, it may draw something somewhere else (a lottie that started), or nothing anywhere now. One
        // that draws something here, or opens something, isn't.
        let drew = bc.decor.len() + bc.content().len() + bc.outline.len() > 0;
        let inert = !drew && !bc.opens() && b.draws_nothing(node, style, bc.by_kind());
        index.boxes[i].set(BoxCmds::INERT, inert);
    }
    // A box that only draws something else in its content box keeps the rest of what it drew.
    for &node in redrawn {
        let Some(i) = layout.box_index(node) else { continue };
        let bc = &index.boxes[i];
        if !bc.is_painted() {
            continue;
        }
        let style = styles.get(node)?;
        let g = if bc.group().is_none() { bc.space } else { i as u32 };
        b.origin = origins.of(layout, g);
        let at = b.cmds.len();
        let inner = b.local(&layout.boxes[i]);
        // An animation is drawn over what it drew, unchanged commands untouched (a list of spinners).
        if b.lottie_fits(&inner, style, &list.cmds[bc.content().range()]) {
            lotties.push((i, b.origin));
            continue;
        }
        b.content(&inner, style);
        if b.cmds.len() - at != bc.content().len() {
            return None;
        }
        edits.push(Edit::new(bc.content().range(), at));
    }
    // A text laid out again, and restyled too, is laid out again.
    texts.sort_unstable_by_key(|&(t, laid_out)| (t, !laid_out));
    texts.dedup_by_key(|t| t.0);
    // With nothing restyled, text drawn as one glyph run takes its new glyphs straight into its command.
    let lane = nodes.is_empty();
    for &mut (t, laid_out) in texts {
        if index.culled(t as usize, true) {
            continue;
        }
        // Selected text draws its highlights again with its glyphs.
        let lit = !b.highlights(t as usize).is_empty();
        if lane && laid_out && !lit && lane_text(layout, index, list, t as usize, &mut origins, changed) {
            continue;
        }
        // Text that only moved (a row pushed down, in a group whose whole-pixel corner moved by a fraction less
        // or more) moves its glyph runs.
        if laid_out && !lit {
            b.origin = origins.of(layout, index.text_space.get(t as usize).map_or(NO_CMD, |s| s.0));
            if moved_text_in_place(b, index, list, t as usize, changed) {
                continue;
            }
        }
        let range = index.text_cmds(t as usize)?;
        // Text only restyled is where it was: when its color is all that changed, its runs are recolored.
        if !laid_out && !lit {
            let runs = index.run_ranges.get(t as usize).cloned().unwrap_or(STALE_RUNS);
            let recolored = if runs == STALE_RUNS {
                b.recolor(t as usize, &list.cmds[range.clone()], range.start, recolors)
            } else {
                let runs = &index.text_runs[runs.start as usize..runs.end as usize];
                recolor_runs(styles, runs, range.clone(), recolors)
            };
            if recolored {
                continue;
            }
        }
        let at = b.cmds.len();
        b.origin = origins.of(layout, index.text_space.get(t as usize).map_or(NO_CMD, |s| s.0));
        b.text(t as usize);
        if b.cmds.len() - at != range.len() {
            return None;
        }
        // Drawn now from a layout its key may not say (aligned in another width, say): a rebuild makes it again.
        if let Some(k) = index.keys.get_mut(t as usize) {
            *k = NO_KEY;
        }
        // What it draws from now, in place, unless it has more or fewer runs than it had.
        let runs = index.run_ranges.get(t as usize).cloned().unwrap_or(STALE_RUNS);
        if runs != STALE_RUNS && runs.len() == b.text_runs.len() {
            index.text_runs[runs.start as usize..runs.end as usize].copy_from_slice(&b.text_runs);
        } else if let Some(r) = index.run_ranges.get_mut(t as usize) {
            *r = STALE_RUNS;
        }
        edits.push(Edit::new(range, at));
    }
    list.canvas = canvas;
    list.size = layout.size;
    for Edit { start, end, from } in edits.drain(..) {
        let from = from as usize;
        for (k, at) in (start as usize..end as usize).enumerate() {
            if let Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } = b.cmds[from + k]
            {
                let new = &b.glyphs[run.range()];
                match &mut list.cmds[at] {
                    Cmd::Glyphs {
                        font: f,
                        size: s,
                        color: c,
                        skew: sk,
                        blur: bl,
                        origin: o,
                        glyphs,
                    } => {
                        let now = (font, size, color, skew, blur, origin);
                        if (*f, *s, *c, *sk, *bl, *o) != now || list.glyphs[glyphs.range()] != *new {
                            (*f, *s, *c, *sk, *bl, *o) = now;
                            if glyphs.len() == new.len() {
                                list.glyphs[glyphs.range()].copy_from_slice(new);
                            } else {
                                index.dead += glyphs.len();
                                *glyphs = append_run(&mut list.glyphs, new);
                            }
                            changed.push(at..at + 1);
                        }
                    }
                    old => {
                        let cmd = Cmd::Glyphs {
                            font,
                            size,
                            color,
                            skew,
                            blur,
                            origin,
                            glyphs: append_run(&mut list.glyphs, new),
                        };
                        // The replaced command goes back to be emptied with the rest.
                        b.cmds[from + k] = std::mem::replace(old, cmd);
                        changed.push(at..at + 1);
                    }
                }
                continue;
            }
            let cmd = &mut b.cmds[from + k];
            if list.cmds[at] != *cmd {
                if let Cmd::Glyphs { glyphs, .. } = &list.cmds[at] {
                    index.dead += glyphs.len();
                }
                // The replaced command goes back to be emptied with the rest.
                std::mem::swap(&mut list.cmds[at], cmd);
                changed.push(at..at + 1);
            }
        }
    }
    for &(i, origin) in lotties.iter() {
        let b_layout = &layout.boxes[i];
        let range = index.boxes[i].content().range();
        let start = range.start;
        b.origin = origin;
        let inner = b.local(b_layout);
        let drawn = styles.get(b_layout.node).is_some_and(|style| {
            b.lottie_redraw(&inner, style, &mut list.cmds[range], |k| {
                changed.push(start + k..start + k + 1)
            })
        });
        debug_assert!(drawn, "an animation that fit didn't draw");
    }
    write_decor_colors(&mut list.cmds, decor_colors, changed);
    for &(at, color) in recolors.iter() {
        if let Cmd::Glyphs { color: c, .. } = &mut list.cmds[at]
            && *c != color
        {
            *c = color;
            changed.push(at..at + 1);
        }
    }
    Some(merge_changes(changed, marks, &list.cmds, std::mem::take(spare)))
}
