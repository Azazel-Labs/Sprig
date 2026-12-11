//! A build: turning display list commands into instances, clips and passes.

use super::*;

/// Turns a display list into instances, clips, stops and passes.
pub(crate) struct Build {
    /// The instances, in parts (see [`Instance`]); cold record 0 is all zeros.
    pub(crate) hot: Vec<Hot>,
    pub(crate) colors: Vec<u32>,
    pub(crate) colds: Vec<Cold>,
    /// When patching: the cold records rewritten.
    pub(crate) colds_written: Vec<Range<u32>>,
    pub(crate) clips: Vec<ClipRecord>,
    pub(crate) stops: Vec<StopRecord>,
    /// Transform records, the identity first, and what each came from.
    pub(crate) xforms: Vec<XformRecord>,
    pub(crate) xf_info: Vec<XfInfo>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) hosts: Vec<HostSlot>,
    /// The open passes, innermost last, with each one's opacity, the union of what it drew, and the command
    /// that opened it.
    pub(crate) open: Vec<(usize, f32, Bounds, usize)>,
    /// The masks open, innermost last.
    pub(crate) masks: Vec<MaskOpen>,
    /// Emptied item lists for the passes it opens.
    pub(crate) item_pool: Vec<Vec<PassItem>>,
    pub(crate) clip: u32,
    /// The transform open.
    pub(crate) xform: u32,
    pub(crate) full: bool,
    /// Whether an image found no room in the image atlas (see [`ImageAtlas`]).
    pub(crate) images_full: bool,
    /// Parallel to the display list's commands.
    pub(crate) records: Vec<CmdRecord>,
    /// When patching: where the command's instances go, and nothing else is recorded.
    pub(crate) patch: Option<Patch>,
    /// Whether the command being built has changed before (see `RenderCore::changing`).
    pub(crate) roomy: bool,
    /// What was uploaded before, for glyph runs that only moved, and how far its records are from this list's:
    /// commands taken out of a list or put into it (a scroll container's rows, sliding) move those after.
    pub(crate) prev: Prev,
    pub(crate) prev_shift: isize,
    /// The command being built, and when it's a glyph run built afresh, its key and whether it was placed whole
    /// (see [`CmdRecord`]).
    pub(crate) index: usize,
    pub(crate) run_key: u64,
    pub(crate) run_whole: u32,
    /// Whether the command being built is a transform a transition moves (see [`XfInfo::moving`]), and whether
    /// one was built yet (until then, nothing is inside one).
    pub(crate) moving: bool,
    pub(crate) any_moving: bool,
    /// The texels the layers may have, those the layers and masks closed so far have, and whether each open
    /// `PushLayer` was built as a fade for want of them (see [`RenderCore::set_layer_budget`]).
    pub(crate) layer_budget: u64,
    pub(crate) layer_texels: u64,
    pub(crate) faded: Vec<bool>,
    /// The filters open, innermost last.
    pub(crate) filters: Vec<FilterOpen>,
    /// The backdrops drawn, for [`PassItem::Backdrop`].
    pub(crate) backdrops: Vec<BackdropPasses>,
}

/// The instances and records last uploaded, and the atlas epoch their glyphs are from, if all are: a full build
/// moves a glyph run's instances from there when the run only moved by whole pixels.
#[derive(Default)]
pub(crate) struct Prev {
    pub(crate) hot: Vec<Hot>,
    pub(crate) records: Vec<CmdRecord>,
    pub(crate) epoch: Option<u32>,
}

/// Empties `v` with room for `want` items. When it has to grow, it grows by an eighth more than that, which
/// [`fit`] keeps: a list that grows a little each frame (a feed's) grows its room now and then, not every frame
/// (by doubling it, which `fit` would give back).
pub(crate) fn room<T>(v: &mut Vec<T>, want: usize) {
    v.clear();
    if v.capacity() < want {
        v.reserve_exact(want + want / 8);
    }
}

/// A build's vectors, emptied, for the next build to fill without growing them again, and what it can reuse.
#[derive(Default)]
pub(crate) struct Spare {
    pub(crate) prev: Prev,
    pub(crate) hot: Vec<Hot>,
    pub(crate) colors: Vec<u32>,
    pub(crate) colds: Vec<Cold>,
    pub(crate) clips: Vec<ClipRecord>,
    pub(crate) stops: Vec<StopRecord>,
    pub(crate) xforms: Vec<XformRecord>,
    pub(crate) xf_info: Vec<XfInfo>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) hosts: Vec<HostSlot>,
    pub(crate) records: Vec<CmdRecord>,
    pub(crate) scratch: Scratch,
    pub(crate) layer_budget: u64,
}

/// A build's working lists: the cold records a patch wrote, the open passes, and the open masks.
#[derive(Default)]
pub(crate) struct Scratch {
    pub(crate) colds_written: Vec<Range<u32>>,
    pub(crate) open: Vec<(usize, f32, Bounds, usize)>,
    pub(crate) masks: Vec<MaskOpen>,
    /// The item lists of the passes before, emptied.
    pub(crate) items: Vec<Vec<PassItem>>,
    /// Whether each open `PushLayer` was built as a fade, innermost last.
    pub(crate) faded: Vec<bool>,
}

/// The instances a patched command is drawn into, in place: `at` up to `end`, which it doesn't `fit` when it
/// draws more, or (in a pass with a texture of its own) outside `within`, that texture's bounds. Whether one of
/// them `changed` from what it was, and whether one's color did (`recolored`): each is written only if it did.
#[derive(Clone, Copy, Default)]
pub(crate) struct Patch {
    pub(crate) at: usize,
    pub(crate) end: usize,
    pub(crate) within: Option<[f32; 4]>,
    pub(crate) fits: bool,
    pub(crate) changed: bool,
    pub(crate) recolored: bool,
    /// A glyph run's origin, rounded (see [`run_at`]).
    pub(crate) run_at: [f32; 2],
}

/// Whether two records are the same, word for word.
pub(crate) fn same_words<const N: usize>(a: &[u32; N], b: &[u32; N]) -> bool {
    let mut diff = 0;
    for k in 0..N {
        diff |= a[k] ^ b[k];
    }
    diff == 0
}

/// How many unchanged colors a patch writes rather than start another copy.
pub(crate) const COLOR_GAP: u32 = 64;
/// As [`COLOR_GAP`], for instances: 2 KiB.
pub(crate) const HOT_GAP: u32 = 64;
/// As [`COLOR_GAP`], for cold records: 2 KiB.
pub(crate) const COLD_GAP: u32 = 32;

/// Takes instances `cut` out of the ranges `items` draws.
pub(crate) fn carve(items: &mut Vec<PassItem>, cut: Range<u32>) {
    let mut k = 0;
    while k < items.len() {
        let PassItem::Instances(r) = items[k].clone() else {
            k += 1;
            continue;
        };
        if r.start >= cut.end || cut.start >= r.end {
            k += 1;
            continue;
        }
        let (left, right) = (r.start..cut.start.max(r.start), cut.end.min(r.end)..r.end);
        match (left.is_empty(), right.is_empty()) {
            (true, true) => {
                items.remove(k);
            }
            (false, true) => {
                items[k] = PassItem::Instances(left);
                k += 1;
            }
            (true, false) => {
                items[k] = PassItem::Instances(right);
                k += 1;
            }
            (false, false) => {
                items[k] = PassItem::Instances(left);
                items.insert(k + 1, PassItem::Instances(right));
                k += 2;
            }
        }
    }
}

/// Sorts ranges and merges those that overlap or are at most `gap` apart, in place.
pub(crate) fn merge_ranges(ranges: &mut Vec<Range<u32>>, gap: u32) {
    ranges.sort_unstable_by_key(|r| r.start);
    let mut n = 0;
    for k in 0..ranges.len() {
        let w = ranges[k].clone();
        if n > 0 && ranges[n - 1].end + gap >= w.start {
            ranges[n - 1].end = ranges[n - 1].end.max(w.end);
        } else {
            ranges[n] = w;
            n += 1;
        }
    }
    ranges.truncate(n);
}

impl Build {
    /// What a display list draws; `full` says some glyphs were left out because the atlas filled up.
    /// `changing` tells the commands that have changed before, and `spare` lends its vectors' room.
    pub(crate) fn run(
        list: &DisplayList,
        atlas: &mut Atlas,
        engine: &mut dyn GlyphSource,
        changing: &[bool],
        spare: Spare,
    ) -> Build {
        let page = [0, 0, list.size.0.ceil() as i32, list.size.1.ceil() as i32];
        let Spare {
            layer_budget,
            prev,
            mut hot,
            mut colors,
            mut colds,
            mut clips,
            mut stops,
            mut xforms,
            mut xf_info,
            mut passes,
            mut hosts,
            mut records,
            scratch:
                Scratch {
                    mut colds_written,
                    mut open,
                    mut masks,
                    items: mut item_pool,
                    mut faded,
                },
        } = spare;
        for pass in passes.drain(..) {
            let mut items = pass.items;
            items.clear();
            item_pool.push(items);
        }
        colds_written.clear();
        open.clear();
        open.push((0, 1.0, [0.0; 4], 0));
        masks.clear();
        faded.clear();
        // Room for about as many instances as the last build drew, or for a first, an instance or two per command
        // and one per glyph with a quarter more to grow into: made once, not grown into by copying, and what a first
        // build leaves unused given back after (see [`fit`]). Cold records likewise, at most one per command.
        let instances = match prev.hot.len() {
            0 => 2 * list.cmds.len() + list.glyphs.len() + list.glyphs.len().div_ceil(4),
            drawn => drawn + drawn / 8,
        };
        room(&mut hot, instances);
        room(&mut colors, instances);
        let cold = match colds.len() {
            0 => list.cmds.len() + 1,
            made => (made + made / 8).min(list.cmds.len() + 1),
        };
        room(&mut colds, cold);
        colds.push(Cold::default());
        clips.clear();
        clips.push(ClipRecord {
            rect: [0.0; 4],
            radii: [0.0; 4],
            bounds: EVERYWHERE,
            parent: 0,
            xform: 0,
            alpha: 0,
            flags: 0,
        });
        stops.clear();
        xforms.clear();
        xforms.push(XformRecord::of(&Xf::IDENTITY));
        xf_info.clear();
        xf_info.push(XfInfo {
            parent: 0,
            local: vector::IDENTITY,
            xf: Xf::IDENTITY,
            relative: false,
            simple: false,
            moving: false,
        });
        passes.push(Pass {
            bounds: page,
            items: item_pool.pop().unwrap_or_default(),
            composited: true,
            target: 0,
            offset: [0; 2],
            late: false,
        });
        hosts.clear();
        records.clear();
        records.reserve(list.cmds.len());
        let mut b = Build {
            hot,
            colors,
            colds,
            colds_written,
            clips,
            stops,
            xforms,
            xf_info,
            passes,
            hosts,
            open,
            masks,
            item_pool,
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records,
            patch: None,
            roomy: false,
            prev,
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget,
            layer_texels: 0,
            faded,
            filters: Vec::new(),
            backdrops: Vec::new(),
        };
        if b.prev.epoch != Some(atlas.epoch) {
            b.prev.records.clear();
        }
        // A canvas color is the root pass's first instance, drawn over what the host drew under the page: a page
        // without one is see-through. It reaches far past any page, the same whatever the page's size, so a view
        // scrolled past an edge shows it and a page that grows needn't move it.
        if !list.canvas.is_transparent() {
            let (w, h) = (page[2] as f32, page[3] as f32);
            let hot = Hot {
                rect: [-CANVAS_REACH, -CANVAS_REACH, 2.0 * CANVAS_REACH, 2.0 * CANVAS_REACH],
                kind: FILL,
                clip: 0,
                transform: 0,
                more: 0,
            };
            b.place(hot, None, pack(list.canvas), [0.0, 0.0, w, h]);
        }
        let pop_fade = Cmd::PopOpacity;
        for (i, cmd) in list.cmds.iter().enumerate() {
            // Past the budget, a layer is built as a fade: its contents draw in the pass it's in.
            let fade;
            let cmd = match cmd {
                Cmd::PushLayer { opacity } => {
                    let over = b.layer_texels >= b.layer_budget;
                    b.faded.push(over);
                    if over {
                        fade = Cmd::PushOpacity { opacity: *opacity };
                        &fade
                    } else {
                        cmd
                    }
                }
                Cmd::PopLayer if b.faded.pop() == Some(true) => &pop_fade,
                _ => cmd,
            };
            b.roomy = changing.get(i).copied().unwrap_or(false);
            b.index = i;
            b.run_whole = NOT_WHOLE;
            let first = b.hot.len() as u32;
            let (clip, xform) = (b.clip, b.xform);
            let pass = b.open.last().expect("the root pass is open").0 as u32;
            // A layer's composite is drawn when it closes, and follows its `PushLayer`'s transition.
            let owner = match cmd {
                Cmd::PopLayer => b.open.last().map_or(i, |o| o.3),
                _ => i,
            };
            // A transform a transition moves is drawn through its value now (`set_time` moves it from there).
            let motion = motion_of(list, i);
            b.moving = motion.is_some();
            b.any_moving |= b.moving;
            match motion {
                Some(k) => b.cmd(
                    &sprig_paint::animated(cmd, &list.tracks[k], list.time),
                    &list.glyphs,
                    atlas,
                    engine,
                ),
                None => b.cmd(cmd, &list.glyphs, atlas, engine),
            }
            b.moving = false;
            let track = track_of(list, owner);
            if track != 0 {
                let end = b.hot.len();
                tag(&mut b.hot[first as usize..end], track);
            }
            // A `PushOpacity` fades by the transition tied to it.
            if let (Cmd::PushOpacity { .. }, true) = (cmd, track != 0) {
                let c = &mut b.clips[b.clip as usize];
                c.flags = FADES | track << 16;
            }
            // A `PopLayer`'s composite belongs to its `PushLayer` (see `pop_layer`); a `PushOpacity`'s record is
            // its clip record.
            let (first, count) = match cmd {
                Cmd::PushLayer { .. } => (NO_COMPOSITE, 0),
                Cmd::PopLayer | Cmd::PopOpacity => (first, 0),
                Cmd::PushOpacity { .. } => (b.clip, 0),
                Cmd::PushTransform(_) => (b.xform, 0),
                _ => (first, b.hot.len() as u32 - first),
            };
            let (key, at) = match cmd {
                Cmd::Glyphs { origin, .. } => (b.run_key, run_at(*origin)),
                _ => (0, [0.0; 2]),
            };
            b.records.push(CmdRecord {
                external: matches!(cmd, Cmd::Image { image, .. } if image.texture_key().is_some()),
                first,
                count,
                clip,
                pass,
                xform,
                key,
                at,
                whole: b.run_whole,
            });
        }
        while b.open.len() > 1 {
            b.pop_layer();
        }
        b
    }

    /// This build's vectors, for the next.
    pub(crate) fn spare(self) -> Spare {
        Spare {
            prev: self.prev,
            hot: self.hot,
            colors: self.colors,
            colds: self.colds,
            clips: self.clips,
            stops: self.stops,
            xforms: self.xforms,
            xf_info: self.xf_info,
            passes: self.passes,
            hosts: self.hosts,
            records: self.records,
            scratch: Scratch {
                colds_written: self.colds_written,
                open: self.open,
                masks: self.masks,
                items: self.item_pool,
                faded: self.faded,
            },
            layer_budget: self.layer_budget,
        }
    }

    pub(crate) fn clip_bounds(&self) -> Bounds {
        self.clips[self.clip as usize].bounds
    }

    /// The record of a mask clip inside the current clip and transform: its rect is where the mask lies in its
    /// transform's coordinates, radii.xy its atlas corner, and radii.w is negative to mark it (`clip_mask` in
    /// paint.wgsl). One that covers nothing is an empty rectangle; one the atlas has no room for sets `full`.
    pub(crate) fn mask_clip(&mut self, c: &ClipPath, atlas: &mut Atlas) -> ClipRecord {
        let (ox, oy, sub) = snap_path(&c.transform);
        let (rect, radii) = match self.room(atlas, |a| a.clip(c, sub)) {
            Ok(Some(s)) => ([ox + s.x, oy + s.y, s.w, s.h], [s.u() as f32, s.v() as f32, 0.0, -1.0]),
            Ok(None) => ([0.0; 4], [0.0; 4]),
            Err(()) => {
                self.full = true;
                ([0.0; 4], [0.0; 4])
            }
        };
        let device = self
            .xf()
            .device_bounds([rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]]);
        ClipRecord {
            rect,
            radii,
            bounds: intersect(self.clip_bounds(), device),
            parent: self.clip,
            xform: self.xform,
            alpha: self.clips[self.clip as usize].alpha,
            flags: 0,
        }
    }

    /// Makes room in the atlas when a full build finds none, keeping the masks of everything drawn so far (see
    /// [`Atlas::evict`]). Returns whether to try again: once nothing can go, the rest of the build doesn't ask.
    pub(crate) fn evict(&mut self, atlas: &mut Atlas) -> bool {
        if !atlas.may_evict {
            return false;
        }
        let colds = &self.colds;
        let corner = |u: f32, v: f32| u as u32 | (v as u32) << 16;
        let instances = self.hot.iter().filter_map(|h| match h.kind & KIND {
            BARE_GLYPH => Some(h.more),
            GLYPH => colds.get(h.more as usize).map(|c| corner(c.aux0[0], c.aux0[1])),
            _ => None,
        });
        let clips = self
            .clips
            .iter()
            .filter(|c| c.flags & FADES == 0 && c.radii[3] < 0.0)
            .map(|c| corner(c.radii[0], c.radii[1]));
        if !atlas.evict(instances.chain(clips)) {
            atlas.may_evict = false;
            return false;
        }
        // The last list's glyph runs may draw from what went.
        self.prev.records.clear();
        true
    }

    /// What `put` gives, making room in the atlas and asking again while it finds none.
    pub(crate) fn room<T>(
        &mut self,
        atlas: &mut Atlas,
        mut put: impl FnMut(&mut Atlas) -> Result<T, ()>,
    ) -> Result<T, ()> {
        let mut got = put(atlas);
        while got.is_err() && self.evict(atlas) {
            got = put(atlas);
        }
        got
    }

    /// The open transform.
    pub(crate) fn xf(&self) -> Xf {
        xf_at(&self.xf_info, self.xform as usize)
    }

    /// Whether a transition moves an open transform.
    pub(crate) fn in_motion(&self) -> bool {
        if !self.any_moving {
            return false;
        }
        let mut x = self.xform as usize;
        while x != 0 {
            if self.xf_info[x].moving {
                return true;
            }
            x = self.xf_info[x].parent as usize;
        }
        false
    }

    /// Pins the open transforms a transition moves where they are now: something inside them can't be moved by
    /// rewriting their records (paint repaints it each frame instead).
    pub(crate) fn pin_motions(&mut self) {
        if !self.any_moving {
            return;
        }
        let mut x = self.xform as usize;
        while x != 0 {
            self.xf_info[x].moving = false;
            x = self.xf_info[x].parent as usize;
        }
    }

    /// Marks the open transforms as ones a patch can't change alone: something inside them has bounds that were
    /// worked out through them.
    pub(crate) fn bounds_through_transforms(&mut self) {
        let mut x = self.xform as usize;
        while x != 0 {
            self.xf_info[x].simple = false;
            x = self.xf_info[x].parent as usize;
        }
    }

    /// Adds an instance to the current pass, drawn through the open transform, unless its bounds (in that
    /// transform's coordinates) are outside its clips. Layer and canvas composites are in page pixels. Under a
    /// transform, nothing is left out, so changing the transform alone can bring it into view.
    pub(crate) fn push(&mut self, inst: Instance, bounds: Bounds) {
        let xform = if matches!(inst.kind, LAYER | HOST | MASKED | BLUR) {
            0
        } else {
            self.xform
        };
        let Some(visible) = self.visible(xform, bounds) else {
            return;
        };
        let (hot, cold) = inst.split(self.clip, xform);
        self.place(hot, cold, inst.color, visible);
    }

    /// [`Build::push`] for a bare glyph, its atlas corner at `u`, `v`: what a page draws most of, so it goes
    /// straight to its record.
    pub(crate) fn push_glyph(&mut self, rect: [f32; 4], u: u32, v: u32, color: u32) {
        let xform = self.xform;
        let bounds = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
        let Some(visible) = self.visible(xform, bounds) else {
            return;
        };
        // The atlas is at most the device's largest texture, which is narrower than 65536.
        let hot = Hot {
            rect,
            kind: BARE_GLYPH,
            clip: self.clip,
            transform: xform,
            more: u | v << 16,
        };
        self.place(hot, None, color, visible);
    }

    /// Where `bounds`, in transform `xform`'s coordinates, are visible in device pixels inside the clips, or
    /// `None` when that's nowhere and no transform could change it.
    #[inline]
    pub(crate) fn visible(&self, xform: u32, bounds: Bounds) -> Option<Bounds> {
        let device = if xform == 0 {
            bounds
        } else {
            device_bounds_at(&self.xf_info, xform as usize, bounds)
        };
        let visible = intersect(device, self.clip_bounds());
        (!is_empty(visible) || xform != 0).then_some(visible)
    }

    /// Writes an instance's parts, in place when patching, and adds it to the pass that draws what's `visible`.
    #[inline]
    pub(crate) fn place(&mut self, mut hot: Hot, cold: Option<Cold>, color: u32, visible: Bounds) {
        if let Some(p) = &mut self.patch {
            let v = visible;
            let inside = p
                .within
                .is_none_or(|[x0, y0, x1, y1]| is_empty(v) || (v[0] >= x0 && v[1] >= y0 && v[2] <= x1 && v[3] <= y1));
            if p.at < p.end && inside {
                let old = self.hot[p.at];
                if let Some(cold) = cold {
                    // The rest goes where the old instance's was; a bare glyph or a blank had none to reuse.
                    if old.kind & KIND == BARE_GLYPH || old.more == 0 {
                        p.fits = false;
                        return;
                    }
                    hot.more = old.more;
                    let slot = &mut self.colds[old.more as usize];
                    if !same_words(cold_words(slot), cold_words(&cold)) {
                        *slot = cold;
                        p.changed = true;
                        self.colds_written.push(old.more..old.more + 1);
                    }
                }
                if !p.changed && !same_words(hot_words(&old), hot_words(&hot)) {
                    p.changed = true;
                }
                if self.colors[p.at] != color {
                    p.recolored = true;
                }
                self.hot[p.at] = hot;
                self.colors[p.at] = color;
                p.at += 1;
            } else {
                p.fits = false;
            }
            return;
        }
        if let Some(cold) = cold {
            hot.more = self.colds.len() as u32;
            self.colds.push(cold);
        }
        let index = self.hot.len() as u32;
        self.hot.push(hot);
        self.colors.push(color);
        let pass = if is_empty(visible) {
            self.open.last().expect("the root pass is open").0
        } else {
            self.grow_drawn(visible)
        };
        let items = &mut self.passes[pass].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == index => r.end += 1,
            _ => items.push(PassItem::Instances(index..index + 1)),
        }
    }

    /// Writes a glyph of a run placed all at once (see [`Build::place_run`]) at `origin`, snapped, to record `at`
    /// and the next, widening `bounds` to hold it.
    #[inline(always)]
    pub(crate) fn direct_glyph(&mut self, at: &mut usize, bounds: &mut Bounds, origin: (f32, f32), slot: AtlasSlot) {
        let hot = bare_glyph(origin, slot, (self.clip, self.xform), bounds);
        if self.patch.is_some() {
            self.hot[*at] = hot;
        } else {
            self.hot.push(hot);
        }
        *at += 1;
    }

    /// Places the bare glyphs a run wrote to records `start..end`, whose union is `bounds`, as
    /// [`Build::push_glyph`] would each: all at once when the clip holds them all with no transform, or else one by
    /// one, leaving out those outside the clip. Built afresh, they're the last records; patched, they're the
    /// command's own slots from where its patch is at, written over without comparing (its glyphs changed).
    /// Returns whether they were placed all at once.
    pub(crate) fn place_run(&mut self, start: usize, end: usize, bounds: Bounds, color: u32) -> bool {
        if start == end {
            return true;
        }
        let c = self.clip_bounds();
        // Through a transform that only moves, each glyph's device bounds are its own moved, so their union is
        // `bounds` moved: they're all inside the clip, as without one, when that is.
        let k = self.xform as usize;
        let bounds = if k == 0 || moves_only_at(&self.xf_info, k) {
            device_bounds_at(&self.xf_info, k, bounds)
        } else {
            [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY]
        };
        let whole = bounds[0] >= c[0] && bounds[1] >= c[1] && bounds[2] <= c[2] && bounds[3] <= c[3];
        if let Some(p) = &mut self.patch {
            let inside =
                |[x0, y0, x1, y1]: [f32; 4]| bounds[0] >= x0 && bounds[1] >= y0 && bounds[2] <= x1 && bounds[3] <= y1;
            if whole && p.within.is_none_or(inside) {
                let colors = &mut self.colors[start..end];
                if colors.iter().any(|&c| c != color) {
                    colors.fill(color);
                    p.recolored = true;
                }
                p.at = end;
                return true;
            }
            // One by one, each written where the patch is at, which is never past where it was read.
            for k in start..end {
                let hot = self.hot[k];
                let [x, y, w, h] = hot.rect;
                if let Some(visible) = self.visible(hot.transform, [x, y, x + w, y + h]) {
                    self.place(hot, None, color, visible);
                }
            }
            return false;
        }
        if whole {
            // Each is visible whole, so together they draw `bounds`.
            self.colors.resize(end, color);
            let pass = self.grow_drawn(bounds);
            let items = &mut self.passes[pass].items;
            let (from, to) = (start as u32, end as u32);
            match items.last_mut() {
                Some(PassItem::Instances(r)) if r.end == from => r.end = to,
                _ => items.push(PassItem::Instances(from..to)),
            }
            return true;
        }
        // Kept in place, in order, without those `push` would leave out.
        let mut kept = start;
        for k in start..end {
            let hot = self.hot[k];
            let [x, y, w, h] = hot.rect;
            let Some(visible) = self.visible(hot.transform, [x, y, x + w, y + h]) else {
                continue;
            };
            self.hot[kept] = hot;
            self.colors.push(color);
            let pass = if is_empty(visible) {
                self.open.last().expect("the root pass is open").0
            } else {
                self.grow_drawn(visible)
            };
            let index = kept as u32;
            let items = &mut self.passes[pass].items;
            match items.last_mut() {
                Some(PassItem::Instances(r)) if r.end == index => r.end += 1,
                _ => items.push(PassItem::Instances(index..index + 1)),
            }
            kept += 1;
        }
        self.hot.truncate(kept);
        false
    }

    /// Grows what the innermost open pass drew by `visible`, and returns the pass.
    pub(crate) fn grow_drawn(&mut self, visible: Bounds) -> usize {
        let (pass, _, drawn, _) = self.open.last_mut().expect("the root pass is open");
        *drawn = if is_empty(*drawn) {
            visible
        } else {
            [
                drawn[0].min(visible[0]),
                drawn[1].min(visible[1]),
                drawn[2].max(visible[2]),
                drawn[3].max(visible[3]),
            ]
        };
        *pass
    }

    /// Whether the current clip, or one it's inside, has rounded corners or is turned or stretched.
    pub(crate) fn clip_rounded(&self) -> bool {
        let mut i = self.clip as usize;
        while i != 0 {
            let c = &self.clips[i];
            let clips = c.flags & FADES == 0;
            if clips && (c.radii.iter().any(|&r| r > 0.0) || !moves_only_at(&self.xf_info, c.xform as usize)) {
                return true;
            }
            i = self.clips[i].parent as usize;
        }
        false
    }

    /// Built afresh, the glyph run being built (its key in `run_key`, its origin `origin`) from the instances the
    /// last upload drew it with, moved, when it drew the same run from the same fraction of a pixel (text that
    /// moved by whole pixels, as a resize moves it), all placed at once with no transform, and this one has no
    /// transform either. Returns whether it did. The same glyphs snap to the same pixels, moved, so it's what
    /// looking up each glyph again would draw.
    pub(crate) fn moved_run(&mut self, origin: [f32; 2], color: u32) -> bool {
        // Where a glyph's record is doesn't depend on the transform it's drawn through. Any record with the run's
        // key will do: the one as far back as the last run found was, or else the nearest within a slide's reach,
        // which then tells where the next are.
        let (key, records) = (self.run_key, &self.prev.records);
        if records.is_empty() {
            return false;
        }
        let fits = |p: isize| {
            usize::try_from(p)
                .ok()
                .and_then(|p| records.get(p))
                .is_some_and(|r| r.whole != NOT_WHOLE && r.key == key)
        };
        let here = self.index as isize + self.prev_shift;
        let Some(p) = std::iter::once(here)
            .chain((1..=PREV_REACH).flat_map(|d| [here + d, here - d]))
            .find(|&p| fits(p))
        else {
            return false;
        };
        self.prev_shift = p - self.index as isize;
        let rec = self.prev.records[p as usize];
        let at = origin.map(round_px);
        let (dx, dy) = (at[0] - rec.at[0], at[1] - rec.at[1]);
        let start = self.hot.len();
        let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        let from = rec.first as usize;
        for k in from..from + rec.whole as usize {
            let mut hot = self.prev.hot[k];
            let [x, y, w, h] = &mut hot.rect;
            (*x, *y) = (*x + dx, *y + dy);
            bounds = [
                bounds[0].min(*x),
                bounds[1].min(*y),
                bounds[2].max(*x + *w),
                bounds[3].max(*y + *h),
            ];
            hot.clip = self.clip;
            hot.transform = self.xform;
            // The transition it followed, if any, isn't necessarily this one's.
            hot.kind &= KIND;
            self.hot.push(hot);
        }
        let end = self.hot.len();
        if self.place_run(start, end, bounds, color) {
            self.run_whole = rec.whole;
        }
        true
    }

    /// How many empty instances a glyph run of `drawn` gets to grow into: a quarter more, or once it has changed
    /// before, half as many again and three at least (a number of up to six digits drawn with four takes any other).
    pub(crate) fn run_spare(&self, drawn: u32) -> u32 {
        if self.roomy {
            drawn.div_ceil(2).max(3)
        } else {
            drawn.div_ceil(4)
        }
    }

    /// Reserves `n` empty instances (a zero-sized rectangle draws nothing) after the last one, for the command
    /// being built to grow into when it's patched. Patching pads its own instances instead.
    pub(crate) fn push_spare(&mut self, n: u32) {
        if self.patch.is_some() {
            return;
        }
        if n == 0 {
            return;
        }
        let pass = self.open.last().expect("the root pass is open").0;
        let index = self.hot.len() as u32;
        let end = index as usize + n as usize;
        self.hot.resize(end, Hot::default());
        self.colors.resize(end, 0);
        let items = &mut self.passes[pass].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == index => r.end += n,
            _ => items.push(PassItem::Instances(index..index + n)),
        }
    }

    pub(crate) fn stops(&mut self, stops: &[Stop]) -> (u32, u32) {
        let start = self.stops.len() as u32;
        self.stops.extend(stops.iter().map(|s| StopRecord {
            offset: s.offset,
            color: pack(s.color),
        }));
        (start, stops.len() as u32)
    }
}
