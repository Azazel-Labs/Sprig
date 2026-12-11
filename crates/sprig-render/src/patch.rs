//! Patching and splicing a prepared list in place, as a fresh prepare would draw it.

use super::*;

impl RenderCore {
    /// Updates the commands in `ranges` (indices into `list.cmds`) after they changed in place, with the list's
    /// length and every other command the same (its page size may differ): the display list
    /// [`RenderCore::prepare`] last uploaded, patched.
    /// Only their instances are rewritten, in the room each command was given (glyph runs get some to spare, and
    /// unused instances draw nothing). A change that can't be patched (one that needs more instances than that,
    /// or draws outside its layer's texture) falls back to [`RenderCore::prepare`]; returns whether it patched.
    pub fn patch(&mut self, list: &DisplayList, ranges: &[Range<usize>], engine: &mut dyn GlyphSource) -> bool {
        let patched = self.try_patch(list, ranges, engine);
        if !patched {
            self.build(list, engine, false);
        }
        self.make_effects(list.time, true);
        patched
    }

    /// Draws `list`, the display list last drawn with `edit` spliced in ([`Damage::Splice`](Splice)): what was
    /// cut stops drawing, only what was added is built (its instances after the others, drawn in its place among
    /// them), and what changed in place is patched. One it can't splice (what's added is in a layer, or splices
    /// left more behind than is drawn) falls back to [`RenderCore::prepare`], which compacts what they left;
    /// returns whether it spliced.
    pub fn splice(&mut self, list: &DisplayList, edit: &Splice, engine: &mut dyn GlyphSource) -> bool {
        let spliced = self
            .try_splice(list, edit, engine)
            .filter(|_| self.try_patch(list, edit.changed(), engine));
        let spliced = match spliced {
            Some(bytes) => {
                self.uploaded += bytes;
                true
            }
            None => {
                self.build(list, engine, true);
                false
            }
        };
        self.make_effects(list.time, true);
        spliced
    }

    /// [`RenderCore::splice`] but for what changed in place: the bytes it wrote, or `None` when it can't. Until
    /// its records are spliced last, the instances it appends draw nothing and the core is as it was, for a
    /// build to move runs from.
    pub(crate) fn try_splice(
        &mut self,
        list: &DisplayList,
        edit: &Splice,
        engine: &mut dyn GlyphSource,
    ) -> Option<u64> {
        let (cut, added) = (edit.cut(), edit.added());
        let count = |r: &[Range<usize>]| r.iter().map(|r| r.len()).sum::<usize>();
        if !self.prepared
            || list.size != self.page
            || self.cpu_tracks != list.tracks
            || list.cmds.len() + count(cut) != self.records.len() + count(added)
            || cut.last().is_some_and(|r| r.end > self.records.len())
            || added.last().is_some_and(|r| r.end > list.cmds.len())
            || self.passes[0].items.len() > 2 * self.items_built + 64
            || self.xf_info.iter().any(|x| x.moving)
        {
            return None;
        }
        // External image draws have their own texture binding and are rebuilt across structural splices.
        if self
            .passes
            .iter()
            .any(|p| p.items.iter().any(|i| matches!(i, PassItem::Image(_, _))))
            || added
                .iter()
                .flat_map(|r| &list.cmds[r.clone()])
                .any(|c| matches!(c, Cmd::Image { image, .. } if image.texture_key().is_some()))
        {
            return None;
        }
        // A canvas or effect cut leaves a slot behind: a build drops it.
        if self.hosts.iter().any(|h| cut.iter().any(|r| r.contains(&h.cmd))) {
            return None;
        }
        let gone: usize = cut
            .iter()
            .flat_map(|r| &self.records[r.clone()])
            .map(|r| r.count as usize)
            .sum();
        let dead = self.dead + gone;
        if dead > (self.cpu_hot.len() - self.dead).max(SPLICE_ROOM) {
            return None;
        }
        // Each run added draws in the root pass with what was open where it goes (what was open for the command
        // after it, or after the one before it), and in order: right after the instances of the nearest command
        // before it that drew, or else right before those of the nearest after it, with nothing between that
        // draws apart from the root pass's instances (a layer, mask or canvas).
        let mut work = std::mem::take(&mut self.splice_work);
        work.anchors.clear();
        work.opened.clear();
        let kept = |i: usize| edit.was(i).map(|k| self.records[k]).filter(|rec| rec.pass == 0);
        let walks = |cmd: &Cmd| {
            cmd.draws_only()
                || matches!(
                    cmd,
                    Cmd::PushTransform(_)
                        | Cmd::PopTransform
                        | Cmd::PushClip(_)
                        | Cmd::PopClip
                        | Cmd::PushOpacity { .. }
                        | Cmd::PopOpacity
                )
        };
        let drew = |i: usize| match kept(i) {
            Some(rec) if walks(&list.cmds[i]) => Some((rec.count > 0).then_some(rec)),
            _ => None,
        };
        for r in added {
            if !Cmd::draw_in_groups(&list.cmds[r.clone()]) {
                self.splice_work = work;
                return None;
            }
            let open = match (r.end < list.cmds.len()).then(|| kept(r.end)).flatten() {
                Some(rec) => Some((rec.clip, rec.xform)),
                None => match r.start.checked_sub(1).map(|i| (kept(i), &list.cmds[i])) {
                    None => Some((0, 0)),
                    Some((Some(rec), Cmd::PushTransform(_))) => Some((rec.clip, rec.first)),
                    Some((Some(rec), Cmd::PopTransform)) => Some((rec.clip, self.xf_info[rec.xform as usize].parent)),
                    Some((Some(rec), cmd)) if cmd.draws_only() => Some((rec.clip, rec.xform)),
                    _ => None,
                },
            };
            let back = (r.start.saturating_sub(SPLICE_WALK)..r.start)
                .rev()
                .map(drew)
                .take_while(Option::is_some)
                .find_map(|d| d.flatten())
                .map(|rec| (rec, true));
            let anchor = back.or_else(|| {
                (r.end..list.cmds.len().min(r.end + SPLICE_WALK))
                    .map(drew)
                    .take_while(Option::is_some)
                    .find_map(|d| d.flatten())
                    .map(|rec| (rec, false))
            });
            let (Some(open), Some(anchor)) = (open, anchor) else {
                self.splice_work = work;
                return None;
            };
            work.opened.push(open);
            work.anchors.push(anchor);
        }
        // What's added, built after what's there.
        self.atlas.stable_paths = true;
        let (hot_from, colds_from, stops_from) = (self.cpu_hot.len(), self.cpu_colds.len(), self.cpu_stops.len());
        let (clips_were, xforms_were) = (self.cpu_clips.len(), self.cpu_xforms.len());
        let deep_were = self.xf_deep.len();
        let mut passes = std::mem::take(&mut work.passes);
        passes.truncate(1);
        if passes.is_empty() {
            passes.push(Pass {
                bounds: self.passes[0].bounds,
                items: Vec::new(),
                composited: true,
                target: 0,
                offset: [0; 2],
                late: false,
            });
        }
        passes[0].items.clear();
        let mut open = std::mem::take(&mut work.open);
        open.clear();
        open.push((0, 1.0, [0.0; 4], 0));
        let mut b = Build {
            hot: std::mem::take(&mut self.cpu_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            colds_written: Vec::new(),
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes,
            hosts: Vec::new(),
            open,
            masks: Vec::new(),
            item_pool: Vec::new(),
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records: Vec::new(),
            patch: None,
            roomy: false,
            prev: Prev::default(),
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget: self.layer_budget,
            layer_texels: 0,
            faded: Vec::new(),
            filters: Vec::new(),
            backdrops: Vec::new(),
        };
        work.records.clear();
        work.items.clear();
        for (k, r) in added.iter().enumerate() {
            (b.clip, b.xform) = work.opened[k];
            for i in r.clone() {
                let cmd = &list.cmds[i];
                (b.index, b.run_whole) = (i, NOT_WHOLE);
                let first = b.hot.len() as u32;
                let (clip, xform) = (b.clip, b.xform);
                b.cmd(cmd, &list.glyphs, &mut self.atlas, engine);
                let track = track_of(list, i);
                if track != 0 {
                    tag(&mut b.hot[first as usize..], track);
                }
                let (key, at) = match cmd {
                    Cmd::Glyphs { origin, .. } => (b.run_key, run_at(*origin)),
                    _ => (0, [0.0; 2]),
                };
                let (first, count) = match cmd {
                    Cmd::PushTransform(_) => (b.xform, 0),
                    _ => (first, b.hot.len() as u32 - first),
                };
                work.records.push(CmdRecord {
                    external: false,
                    first,
                    count,
                    clip,
                    pass: 0,
                    xform,
                    key,
                    at,
                    whole: b.run_whole,
                });
            }
            work.items.extend(b.passes[0].items.drain(..).map(|item| (k, item)));
        }
        let failed = b.full || b.images_full || b.clips.len() != clips_were;
        (self.cpu_hot, self.cpu_colors, self.cpu_colds) = (b.hot, b.colors, b.colds);
        (self.cpu_clips, self.cpu_stops, self.cpu_xforms, self.xf_info) = (b.clips, b.stops, b.xforms, b.xf_info);
        (work.passes, work.open) = (b.passes, b.open);
        if failed {
            self.cpu_hot.truncate(hot_from);
            self.cpu_colors.truncate(hot_from);
            self.cpu_colds.truncate(colds_from);
            self.cpu_stops.truncate(stops_from);
            self.cpu_xforms.truncate(xforms_were);
            self.xf_info.truncate(xforms_were);
            self.splice_work = work;
            return None;
        }
        // The transforms added that a patch composes again (see `xf_deep`).
        debug_assert_eq!(self.xf_deep.len(), deep_were);
        self.xf_deep
            .extend((xforms_were as u32..self.xf_info.len() as u32).filter(|&k| !self.xf_info[k as usize].relative));
        // What was cut stops drawing: its instances come out of the items that drew them.
        for i in cut.iter().flat_map(|r| r.clone()) {
            let rec = self.records[i];
            if rec.count > 0 {
                carve(
                    &mut self.passes[rec.pass as usize].items,
                    rec.first..rec.first + rec.count,
                );
            }
        }
        // What was added draws beside its anchor.
        for (k, &(rec, after)) in work.anchors.iter().enumerate() {
            let at = if after { rec.first + rec.count - 1 } else { rec.first };
            let items = &mut self.passes[0].items;
            let Some(i) = items
                .iter()
                .position(|item| matches!(item, PassItem::Instances(r) if r.contains(&at)))
            else {
                self.splice_work = work;
                return None;
            };
            let PassItem::Instances(r) = items[i].clone() else {
                unreachable!("an instance range")
            };
            let split = if after { at + 1 } else { at };
            work.seq.clear();
            let put = |seq: &mut Vec<PassItem>, item: PassItem| match (seq.last_mut(), &item) {
                (Some(PassItem::Instances(a)), PassItem::Instances(b)) if a.end == b.start && !b.is_empty() => {
                    a.end = b.end
                }
                _ if matches!(&item, PassItem::Instances(b) if b.is_empty()) => {}
                _ => seq.push(item),
            };
            put(&mut work.seq, PassItem::Instances(r.start..split));
            for (_, item) in work.items.iter().filter(|(run, _)| *run == k) {
                put(&mut work.seq, item.clone());
            }
            put(&mut work.seq, PassItem::Instances(split..r.end));
            items.splice(i..i + 1, work.seq.drain(..));
        }
        // The records last: from here on, the core draws the list as it is now.
        let mut new = work.records.iter().copied();
        let before = self.records.len();
        edit.apply(&mut self.records, |_| {
            new.next().expect("a record for every command added")
        });
        if self.changing.len() == before {
            edit.apply(&mut self.changing, |_| false);
        } else {
            self.changing.clear();
        }
        for h in &mut self.hosts {
            h.cmd = edit.moved(h.cmd).expect("a slot isn't cut");
        }
        self.dead = dead;
        self.splice_work = work;
        // What was appended is written, or the whole buffer when it grew (it starts empty).
        let mut bytes = 0;
        let colds_len = self.cpu_colds.len();
        let tracks_moved = colds_len as u32 != self.track_at;
        self.track_at = colds_len as u32;
        let track_bytes = size_of_val(self.track_records.as_slice());
        let lens = [
            (
                Buffer::Instances,
                Src::Hot,
                hot_from,
                self.cpu_hot.len(),
                size_of::<Hot>(),
                0,
            ),
            (Buffer::Colors, Src::Colors, hot_from, self.cpu_colors.len(), 4, 0),
            (
                Buffer::Colds,
                Src::Colds,
                colds_from,
                colds_len,
                size_of::<Cold>(),
                track_bytes,
            ),
            (
                Buffer::Stops,
                Src::Stops,
                stops_from,
                self.cpu_stops.len(),
                size_of::<StopRecord>(),
                0,
            ),
            (
                Buffer::Xforms,
                Src::Xforms,
                xforms_were,
                self.cpu_xforms.len(),
                size_of::<XformRecord>(),
                0,
            ),
        ];
        for (buffer, src, from, len, size, more) in lens {
            if from == len {
                continue;
            }
            let was = self.capacity(buffer);
            self.fit(buffer, len * size + more);
            let from = if self.capacity(buffer) > was || matches!(src, Src::Stops) {
                0
            } else {
                from
            };
            self.write(src, from..len);
            bytes += ((len - from) * size) as u64;
        }
        // The transitions' records follow the cold records, and every pass says where.
        if tracks_moved {
            for i in 0..self.passes.len() {
                let at = i * GLOBALS_STRIDE as usize;
                let mut g: Globals = bytemuck::pod_read_unaligned(&self.cpu_globals[at..at + size_of::<Globals>()]);
                g.tracks = self.track_at;
                self.cpu_globals[at..at + size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(&g));
            }
            self.write(Src::Globals, 0..self.cpu_globals.len());
            bytes += self.cpu_globals.len() as u64;
            if !self.track_records.is_empty() {
                self.write(Src::Tracks, 0..self.track_records.len());
                self.write(Src::Time, 0..4);
                bytes += track_bytes as u64;
            }
        }
        Some(bytes)
    }

    pub(crate) fn try_patch(
        &mut self,
        list: &DisplayList,
        ranges: &[Range<usize>],
        engine: &mut dyn GlyphSource,
    ) -> bool {
        // A changed image can change its texture binding even when its instance bytes stay identical.
        // Other commands, including transforms around external images, retain their incremental path.
        for r in ranges {
            for i in r.clone() {
                if matches!(list.cmds.get(i), Some(Cmd::Image { image, .. }) if image.texture_key().is_some()) {
                    return false;
                }
                if self.records.get(i).is_some_and(|r| r.external) {
                    return false;
                }
            }
        }
        // A canvas color that comes or goes adds or takes away the first instance.
        if !self.prepared
            || self.records.len() != list.cmds.len()
            || list.canvas.is_transparent() != self.canvas.is_transparent()
        {
            return false;
        }
        // What a patch draws for the first time is mostly an animation's next frame.
        self.atlas.stable_paths = false;
        // Other transitions are written over the old, after the cold records: more than the buffer has room for
        // are uploaded with them.
        let retrack = self.cpu_tracks != list.tracks;
        let room = self.capacity(Buffer::Colds) / size_of::<Cold>() as u64;
        if retrack && u64::from(self.track_at) + 1 + list.tracks.len() as u64 > room {
            return false;
        }
        let mut colds_written = std::mem::take(&mut self.patch_colds);
        colds_written.clear();
        let mut b = Build {
            hot: std::mem::take(&mut self.cpu_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            colds_written,
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes: Vec::new(),
            hosts: Vec::new(),
            open: Vec::new(),
            masks: Vec::new(),
            item_pool: Vec::new(),
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records: Vec::new(),
            patch: Some(Patch::default()),
            roomy: false,
            prev: Prev::default(),
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget: self.layer_budget,
            layer_texels: 0,
            faded: Vec::new(),
            filters: Vec::new(),
            backdrops: Vec::new(),
        };
        let mut writes = std::mem::take(&mut self.patch_writes);
        writes.clear();
        let mut recolors = std::mem::take(&mut self.patch_colors);
        recolors.clear();
        // A mask clip that changed is rewritten in place, and everything inside it is built again, so what its
        // new bounds show or hide is culled again.
        let mut visit = std::mem::take(&mut self.patch_visit);
        visit.clear();
        let mut clip_writes = std::mem::take(&mut self.patch_clips);
        clip_writes.clear();
        for r in ranges {
            let mut end = r.end;
            for i in r.clone() {
                if let Some(Cmd::PushClipPath(_)) = list.cmds.get(i) {
                    end = end.max(clip_end(&list.cmds, i).map_or(usize::MAX, |e| e + 1));
                }
            }
            match visit.last_mut() {
                Some(last) if last.end >= r.start => last.end = last.end.max(end),
                _ => visit.push(r.start..end),
            }
        }
        // The `PopClip` that closes the mask clip being patched.
        let mut closes = None;
        // The first transform record a changed transform altered, and the first that isn't relative: it and every
        // one after it that isn't are composed again. One that's relative has its record written here.
        let (mut xforms_from, mut deep_from) = (usize::MAX, usize::MAX);
        let (mut written_from, mut written_to) = (usize::MAX, 0);
        let mut ok = true;
        for i in visit.iter().flat_map(|r| r.clone()) {
            let (Some(cmd), Some(&rec)) = (list.cmds.get(i), self.records.get(i)) else {
                ok = false;
                break;
            };
            match cmd {
                Cmd::PushClipPath(c) if closes.is_none() => {
                    let Some(end) = clip_end(&list.cmds, i) else {
                        ok = false;
                        break;
                    };
                    // Only drawing inside: a clip, layer, transform or canvas there was built against the old one.
                    let opens = list.cmds[i + 1..end].iter().any(|c| {
                        matches!(
                            c,
                            Cmd::PushClip(_)
                                | Cmd::PushClipPath(_)
                                | Cmd::PushLayer { .. }
                                | Cmd::PushOpacity { .. }
                                | Cmd::PushMask { .. }
                                | Cmd::PushFilter(_)
                                | Cmd::Backdrop { .. }
                                | Cmd::PushTransform(_)
                                | Cmd::Host { .. }
                                | Cmd::Effect { .. }
                        )
                    });
                    if opens {
                        ok = false;
                        break;
                    }
                    closes = Some(end);
                    // The clip's record is the one what's inside it was drawn in.
                    if end == i + 1 {
                        continue;
                    }
                    let index = self.records[i + 1].clip as usize;
                    b.clip = rec.clip;
                    b.xform = rec.xform;
                    let record = b.mask_clip(c, &mut self.atlas);
                    if b.full || index >= b.clips.len() {
                        ok = false;
                        break;
                    }
                    b.clips[index] = record;
                    clip_writes.push(index);
                    continue;
                }
                Cmd::PopClip if closes == Some(i) => {
                    closes = None;
                    continue;
                }
                Cmd::PushLayer { opacity } if rec.count == 1 || rec.first == NO_COMPOSITE => {
                    // The composite's opacity is in its cold record, and the transition of it in its kind.
                    if rec.count == 1 {
                        let at = rec.first as usize;
                        let more = b.hot[at].more;
                        b.colds[more as usize].param = *opacity;
                        b.colds_written.push(more..more + 1);
                        if tag(&mut b.hot[at..at + 1], track_of(list, i)) {
                            writes.push(rec.first..rec.first + 1);
                        }
                    }
                    continue;
                }
                // A layer built as a fade past the budget has its fade's record, as a `PushOpacity` does.
                Cmd::PushOpacity { opacity } | Cmd::PushLayer { opacity }
                    if matches!(cmd, Cmd::PushOpacity { .. }) || (rec.count == 0 && rec.first != NO_COMPOSITE) =>
                {
                    // Everything inside refers to its record: rewriting that fades it all.
                    let k = rec.first as usize;
                    match b.clips.get_mut(k) {
                        Some(c) if c.flags & FADES != 0 => {
                            c.rect[0] = *opacity;
                            c.flags = FADES | track_of(list, i) << 16;
                            clip_writes.push(k);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                // The end of a fade holds nothing.
                Cmd::PopOpacity => continue,
                Cmd::PushTransform(t) => {
                    // Everything inside refers to its record: rewriting that moves it all. One that's relative
                    // stays so only while it only moves. One a transition moves is its value now, and one that
                    // starts or stops moving is built again.
                    let k = rec.first as usize;
                    let motion = motion_of(list, i);
                    let t = &match motion {
                        Some(m) => list.tracks[m].transform_at(list.time).unwrap_or(*t),
                        None => *t,
                    };
                    match b.xf_info.get_mut(k) {
                        Some(info) if info.moving != motion.is_some() => {
                            ok = false;
                            break;
                        }
                        // One the same (a range joined across it) changes nothing.
                        Some(info) if info.local == *t => {}
                        Some(info) if info.simple && k > 0 && (!info.relative || vector::is_translation(t)) => {
                            info.local = *t;
                            xforms_from = xforms_from.min(k);
                            if info.relative {
                                b.xforms[k] = XformRecord::at(&b.xf_info, k);
                                (written_from, written_to) = (written_from.min(k), written_to.max(k + 1));
                            } else {
                                deep_from = deep_from.min(k);
                            }
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                // The end of a transform holds nothing: one in a range is the end of a group the range was joined
                // across.
                Cmd::PopTransform => continue,
                Cmd::PushClip(_)
                | Cmd::PushClipPath(_)
                | Cmd::PopClip
                | Cmd::PopLayer
                | Cmd::PushMask { .. }
                | Cmd::MaskContent
                | Cmd::PopMask
                | Cmd::PushFilter(_)
                | Cmd::PopFilter
                | Cmd::Backdrop { .. } => {
                    ok = false;
                    break;
                }
                Cmd::Host { node, shape } => {
                    // A canvas drawn straight into its pass moves with no upload. One with a texture of its
                    // own, or one coming into or out of view, needs a new texture or pass.
                    let shape = &host_shape(&xf_at(&b.xf_info, rec.xform as usize), shape);
                    let page = self.passes[rec.pass as usize].bounds;
                    let bounds = host_bounds(shape, b.clips[rec.clip as usize].bounds, page);
                    let Some(h) = self.hosts.iter_mut().find(|h| h.cmd == i) else {
                        ok = false;
                        break;
                    };
                    if h.shape == *shape && h.node == *node {
                        continue;
                    }
                    match bounds {
                        Some(b) if !h.masked && shape.is_rect() && h.node == *node => {
                            h.shape = *shape;
                            h.bounds = b;
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                Cmd::Effect {
                    node,
                    shape,
                    scale,
                    call,
                } => {
                    // An effect that moved, or whose inputs changed (set live, or a transition of them starting or
                    // ending), draws where it is now with what it has now: its shapes are made again each frame. One
                    // drawn another way, or coming into or out of view, is in another pass's items.
                    let shape = host_shape(&xf_at(&b.xf_info, rec.xform as usize), shape);
                    let page = self.passes[rec.pass as usize].bounds;
                    let bounds = host_bounds(
                        &shape.outset(call.reach * scale),
                        b.clips[rec.clip as usize].bounds,
                        page,
                    );
                    let Some(h) = self.hosts.iter_mut().find(|h| h.cmd == i) else {
                        ok = false;
                        break;
                    };
                    match (&mut h.effect, bounds) {
                        (Some(e), Some(bounds)) if h.node == *node && e.scale == *scale => {
                            e.call = call.clone();
                            (h.shape, h.bounds) = (shape, bounds);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                _ => {}
            }
            // A box that only changed color keeps its instance and takes the new color.
            if rec.count == 1 && closes.is_none() && track_of(list, i) == 0 {
                let at = rec.first as usize;
                if let Some(color) = cmd::only_recolored(cmd, &b.hot[at], &b.colds) {
                    if b.colors[at] != color {
                        b.colors[at] = color;
                        recolors.push(rec.first..rec.first + 1);
                    }
                    if self.changing.len() < list.cmds.len() {
                        self.changing.resize(list.cmds.len(), false);
                    }
                    self.changing[i] = true;
                    let r = &mut self.records[i];
                    (r.key, r.at, r.whole) = (0, [0.0; 2], NOT_WHOLE);
                    continue;
                }
            }
            // A glyph run that only changed color (a theme, a hover) keeps its instances and takes the new color.
            // Inside a mask clip that changed, it's culled against the clip's new bounds again.
            let mut key = 0;
            let mut at = [0.0; 2];
            let stale = rec.key == STALE_KEY;
            if let Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs,
            } = cmd
            {
                at = run_at(*origin);
                key = if stale {
                    STALE_KEY
                } else {
                    glyph_key(*font, *size, [*skew, *blur], list.run(*glyphs))
                };
                if !stale && key == rec.key && at == rec.at && closes.is_none() {
                    let color = pack(*color);
                    let range = rec.first as usize..(rec.first + rec.count) as usize;
                    // It may start or stop following a transition too (see `tag`).
                    let track = track_of(list, i) << 16;
                    let (mut recolored, mut retagged) = (false, false);
                    for (h, c) in b.hot[range.clone()].iter_mut().zip(&mut b.colors[range]) {
                        let kind = (h.kind & KIND) | track;
                        retagged |= kind != h.kind;
                        h.kind = kind;
                        if kind & KIND == BARE_GLYPH && *c != color {
                            *c = color;
                            recolored = true;
                        }
                    }
                    if retagged {
                        writes.push(rec.first..rec.first + rec.count);
                    }
                    if recolored {
                        recolors.push(rec.first..rec.first + rec.count);
                    }
                    continue;
                }
            }
            b.clip = rec.clip;
            b.xform = rec.xform;
            let end = (rec.first + rec.count) as usize;
            b.patch = Some(Patch {
                at: rec.first as usize,
                end,
                within: (rec.pass > 0).then(|| self.passes[rec.pass as usize].bounds.map(|v| v as f32)),
                fits: true,
                // A glyph run with other glyphs draws other instances: they're written without comparing each.
                changed: matches!(cmd, Cmd::Glyphs { .. }) && (stale || key != rec.key || at != rec.at),
                recolored: false,
                run_at: at,
            });
            if self.changing.len() < list.cmds.len() {
                self.changing.resize(list.cmds.len(), false);
            }
            self.changing[i] = true;
            b.cmd(cmd, &list.glyphs, &mut self.atlas, engine);
            let patch = b.patch.expect("patching");
            // Fewer instances than it has room for is fine (the rest draw nothing); more isn't.
            if b.full || b.images_full || !patch.fits {
                ok = false;
                break;
            }
            // The room it no longer fills draws nothing. It's written with the rest: runs side by side (a table of
            // numbers) then make one copy, which costs less than a copy each without their room.
            let blank = Hot::default();
            let mut changed = patch.changed;
            // What it drew follows its transition, if it has one (built afresh, it follows none; what it had on
            // the GPU, compared with that, did or didn't).
            let track = track_of(list, i);
            if track != 0 {
                changed |= tag(&mut b.hot[rec.first as usize..patch.at], track);
            }
            if changed {
                b.hot[patch.at..end].fill(blank);
            } else {
                for h in &mut b.hot[patch.at..end] {
                    changed |= !hot_words(h).iter().all(|&w| w == 0);
                    *h = blank;
                }
            }
            // What draws the same is left as it is on the GPU, and colors that are the same likewise: text that
            // changes in one color has only its instances written.
            if rec.count > 0 && changed {
                writes.push(rec.first..rec.first + rec.count);
            }
            if rec.count > 0 && patch.recolored {
                recolors.push(rec.first..rec.first + rec.count);
            }
            // A run given other glyphs is likely given others again (see [`STALE_KEY`]).
            if matches!(cmd, Cmd::Glyphs { .. }) && key != rec.key {
                key = STALE_KEY;
            }
            let r = &mut self.records[i];
            (r.key, r.at, r.whole) = (key, at, NOT_WHOLE);
        }
        self.cpu_hot = b.hot;
        self.cpu_colors = b.colors;
        self.cpu_colds = b.colds;
        let mut colds_written = b.colds_written;
        self.cpu_clips = b.clips;
        self.cpu_stops = b.stops;
        self.cpu_xforms = b.xforms;
        self.xf_info = b.xf_info;
        self.patch_visit = visit;
        if ok {
            for &k in &clip_writes {
                self.write(Src::Clips, k..k + 1);
            }
        }
        let clips_written = clip_writes.len() * size_of::<ClipRecord>();
        self.patch_clips = clip_writes;
        // The transform records that changed, from the first to the last: those inside a scroll container that
        // only move from it (its rows) stay as they are when it scrolls, and aren't visited.
        if ok && xforms_from < self.xf_info.len() {
            let deep = self.xf_deep.partition_point(|&k| (k as usize) < deep_from);
            for &k in &self.xf_deep[deep..] {
                let k = k as usize;
                let info = self.xf_info[k];
                self.xf_info[k].xf = compose(&self.xf_info[info.parent as usize].xf, &info.local);
                let record = XformRecord::at(&self.xf_info, k);
                if record != self.cpu_xforms[k] {
                    self.cpu_xforms[k] = record;
                    (written_from, written_to) = (written_from.min(k), written_to.max(k + 1));
                }
            }
            // A canvas drawn straight into its pass moves with the transforms around it, as one that moved itself
            // does.
            for h in &mut self.hosts {
                let (shape, reach) = match (self.records.get(h.cmd), list.cmds.get(h.cmd)) {
                    (Some(_), Some(Cmd::Host { shape, .. })) => (shape, 0.0),
                    (Some(_), Some(Cmd::Effect { shape, scale, call, .. })) => (shape, call.reach * scale),
                    _ => {
                        ok = false;
                        break;
                    }
                };
                let rec = self.records[h.cmd];
                if (rec.xform as usize) < xforms_from {
                    continue;
                }
                let shape = host_shape(&xf_at(&self.xf_info, rec.xform as usize), shape);
                if shape == h.shape {
                    continue;
                }
                let page = self.passes[rec.pass as usize].bounds;
                match host_bounds(&shape.outset(reach), self.cpu_clips[rec.clip as usize].bounds, page) {
                    Some(bounds) if !h.masked && (h.effect.is_some() || shape.is_rect()) => {
                        h.shape = shape;
                        h.bounds = bounds;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        // Each patched gradient appends its stops; past a bound, a full upload compacts them.
        if !ok || self.cpu_stops.len() > 2 * self.prepared_stops + 256 {
            self.patch_writes = writes;
            self.patch_colors = recolors;
            self.patch_colds = colds_written;
            return false;
        }
        // The records kept here are what the GPU has: writing a few unchanged ones between two runs of changed
        // ones costs less than another copy (a resize moves a little of everything).
        merge_ranges(&mut writes, HOT_GAP);
        merge_ranges(&mut recolors, COLOR_GAP);
        merge_ranges(&mut colds_written, COLD_GAP);
        self.uploaded = clips_written as u64;
        for r in &writes {
            self.write(Src::Hot, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<Hot>() as u64;
        }
        for r in &recolors {
            self.write(Src::Colors, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<u32>() as u64;
        }
        for r in &colds_written {
            self.write(Src::Colds, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<Cold>() as u64;
        }
        self.patch_colors = recolors;
        self.patch_writes = writes;
        self.patch_colds = colds_written;
        if self.cpu_stops.len() > self.prepared_stops {
            self.uploaded += size_of_val(self.cpu_stops.as_slice()) as u64;
        }
        if written_from < written_to {
            self.write(Src::Xforms, written_from..written_to);
            self.uploaded += ((written_to - written_from) * size_of::<XformRecord>()) as u64;
        }
        if self.cpu_stops.len() > self.prepared_stops {
            // Written whole, so a bigger buffer can start empty.
            self.fit(Buffer::Stops, size_of_val(self.cpu_stops.as_slice()));
            self.write(Src::Stops, 0..self.cpu_stops.len());
        }
        self.find_motions(list);
        if retrack {
            let bytes = self.make_track_records(list);
            self.write(Src::Tracks, 0..self.track_records.len());
            self.uploaded += bytes as u64;
        } else {
            self.advance(list.time);
        }
        if list.canvas != self.canvas {
            self.canvas = list.canvas;
            self.cpu_colors[0] = pack(list.canvas);
            self.write(Src::Colors, 0..1);
            self.uploaded += 4;
        }
        // A page that grew or shrank: the root pass covers it, and is its size when no view was set.
        if list.size != self.page {
            self.page = list.size;
            self.passes[0].bounds = [0, 0, list.size.0.ceil() as i32, list.size.1.ceil() as i32];
            // A canvas drawn straight into the root target stays inside the page.
            let page = self.passes[0].bounds;
            for h in self.hosts.iter_mut().filter(|h| h.pass == 0) {
                h.bounds = intersect_px(h.bounds, page);
            }
            if self.view.is_none() {
                let g = self.root_globals(list);
                self.write_root_globals(&g);
                self.uploaded += size_of::<Globals>() as u64;
            }
        }
        true
    }
}
