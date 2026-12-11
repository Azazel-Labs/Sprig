//! The render core: preparing a display list, its view, budgets and the globals it draws with.

use super::*;

/// The draw data of a display list, kept from frame to frame and updated in place (see the crate docs for what
/// a backend does with it).
pub struct RenderCore {
    /// The bytes each buffer must have room for.
    pub(crate) capacity: [u64; 9],
    /// The writes waiting for a backend.
    pub(crate) writes: Vec<Write>,
    /// Whether a display list was prepared.
    pub(crate) prepared: bool,
    pub(crate) atlas: Atlas,
    pub(crate) passes: Vec<Pass>,
    /// The sizes of the layer passes' textures (see [`RenderCore::targets`]), and the depths and order
    /// [`place_passes`] works in.
    pub(crate) targets: Vec<(u32, u32)>,
    pub(crate) depths: Vec<u32>,
    pub(crate) order: Vec<usize>,
    /// The texels a build's layers may have before the next one fades what it draws instead (see
    /// [`RenderCore::set_layer_budget`]).
    pub(crate) layer_budget: u64,
    pub(crate) hosts: Vec<HostSlot>,
    /// The effects' shapes, every effect slot's in turn, and the time they were made for.
    pub(crate) fx: sprig_fx::Fx,
    pub(crate) effects_time: f64,
    /// Each slot's effect uniforms, [`GLOBALS_STRIDE`] bytes apart.
    pub(crate) effect_globals: Vec<u8>,
    pub(crate) canvas: Color,
    /// The last build's backdrops (see [`PassItem::Backdrop`]).
    pub(crate) backdrops: Vec<BackdropPasses>,
    /// The page size of the display list uploaded last.
    pub(crate) page: (f32, f32),
    /// What was uploaded last, kept to patch.
    pub(crate) cpu_hot: Vec<Hot>,
    pub(crate) cpu_colors: Vec<u32>,
    pub(crate) cpu_colds: Vec<Cold>,
    pub(crate) cpu_clips: Vec<ClipRecord>,
    pub(crate) cpu_stops: Vec<StopRecord>,
    pub(crate) cpu_xforms: Vec<XformRecord>,
    pub(crate) xf_info: Vec<XfInfo>,
    /// The transform records that aren't [`XfInfo::relative`], in order: those a patch composes again (a list of
    /// rows has one, its scroll container's, where it has a transform for each row).
    pub(crate) xf_deep: Vec<u32>,
    pub(crate) records: Vec<CmdRecord>,
    /// The atlas epoch `cpu_hot`'s glyphs were found in, if every one was.
    pub(crate) hot_epoch: Option<u32>,
    /// The instances and records before those, kept for their room.
    pub(crate) back_hot: Vec<Hot>,
    pub(crate) back_records: Vec<CmdRecord>,
    /// A build's working lists, kept for the next.
    pub(crate) build_scratch: Scratch,
    /// The per-pass uniforms.
    pub(crate) cpu_globals: Vec<u8>,
    /// By command, whether it's been patched since the display list last changed length: text that changed
    /// once (a counter, a clock) likely changes again, so the next full build gives its glyph runs more room.
    pub(crate) changing: Vec<bool>,
    /// How many gradient stops the last full upload had: patches append, so they're bounded by it.
    pub(crate) prepared_stops: usize,
    /// Bytes written to buffers by the last prepare or patch.
    pub(crate) uploaded: u64,
    /// The instance ranges a patch writes, whole or (`patch_colors`) only their colors, and the cold records it
    /// rewrites, kept for the next.
    pub(crate) patch_writes: Vec<Range<u32>>,
    pub(crate) patch_colors: Vec<Range<u32>>,
    pub(crate) patch_colds: Vec<Range<u32>>,
    /// A patch's commands to build again (its ranges, widened to whole mask clips) and the clip records it
    /// rewrites, kept for the next.
    pub(crate) patch_visit: Vec<Range<usize>>,
    pub(crate) patch_clips: Vec<usize>,
    /// The transforms transitions move ([`XfInfo::moving`]), in order, and their transitions; and those
    /// [`RenderCore::set_time`] last moved.
    pub(crate) motions: Vec<(u32, u32)>,
    pub(crate) moved: Vec<u32>,
    /// The root target's size and the page pixel at its top-left corner, when set with
    /// [`RenderCore::set_view`]; otherwise the target is the page's size, at the origin.
    pub(crate) view: Option<((u32, u32), (f32, f32))>,
    /// The transitions uploaded, their records (in the cold records' buffer, after them, from record
    /// `track_at`), the time they're drawn at, and the time their records count from (an f32 from there keeps its
    /// precision however long the page has been open).
    pub(crate) cpu_tracks: Vec<Track>,
    pub(crate) track_at: u32,
    pub(crate) track_records: Vec<TrackRecord>,
    /// Scratch for an animation's stop records, kept for its allocation.
    pub(crate) track_stops: Vec<TrackRecord>,
    pub(crate) track_time: f64,
    pub(crate) track_base: f64,
    /// The time last set, as the shader reads it: f32 bits, seconds from `track_base`.
    pub(crate) time: u32,
    /// The instances splices left behind, drawn by nothing, since the last full build; and how many items the root
    /// pass had after it: past a bound on either, a splice builds whole instead, which compacts them.
    pub(crate) dead: usize,
    pub(crate) items_built: usize,
    /// A splice's working lists, kept for the next.
    pub(crate) splice_work: SpliceWork,
}

/// [`RenderCore::splice`]'s working lists: the records of the commands it adds, the items each run of them
/// draws (by run), what replaces an item it splits, each run's anchor (the record of the command beside it, and
/// whether it's before), and the pass and open list it builds them in.
#[derive(Default)]
pub(crate) struct SpliceWork {
    pub(crate) records: Vec<CmdRecord>,
    pub(crate) items: Vec<(usize, PassItem)>,
    pub(crate) seq: Vec<PassItem>,
    pub(crate) anchors: Vec<(CmdRecord, bool)>,
    /// The clip and transform open where each run added goes.
    pub(crate) opened: Vec<(u32, u32)>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) open: Vec<(usize, f32, Bounds, usize)>,
}

/// How many instances splices may leave behind however few are drawn: past both this and as many as are drawn,
/// a splice builds whole instead.
pub(crate) const SPLICE_ROOM: usize = 4096;

/// How far a splice looks either side of a run it adds for a command that drew, to draw the run beside.
pub(crate) const SPLICE_WALK: usize = 64;

impl RenderCore {
    /// An empty core for a backend whose textures may be `max_texture` texels on a side.
    pub fn new(max_texture: u32) -> RenderCore {
        RenderCore {
            capacity: Buffer::START,
            writes: Vec::new(),
            prepared: false,
            atlas: Atlas::new(max_texture, atlas_side(ATLAS_BUDGET, max_texture)),
            passes: Vec::new(),
            targets: Vec::new(),
            depths: Vec::new(),
            order: Vec::new(),
            layer_budget: LAYER_BUDGET,
            hosts: Vec::new(),
            fx: sprig_fx::Fx::new(),
            effects_time: f64::NAN,
            effect_globals: Vec::new(),
            canvas: Color::WHITE,
            backdrops: Vec::new(),
            page: (0.0, 0.0),
            cpu_hot: Vec::new(),
            cpu_colors: Vec::new(),
            cpu_colds: Vec::new(),
            cpu_clips: Vec::new(),
            cpu_stops: Vec::new(),
            cpu_xforms: Vec::new(),
            xf_info: Vec::new(),
            xf_deep: Vec::new(),
            records: Vec::new(),
            hot_epoch: None,
            back_hot: Vec::new(),
            back_records: Vec::new(),
            build_scratch: Scratch::default(),
            cpu_globals: Vec::new(),
            changing: Vec::new(),
            prepared_stops: 0,
            uploaded: 0,
            patch_writes: Vec::new(),
            patch_colors: Vec::new(),
            patch_colds: Vec::new(),
            patch_visit: Vec::new(),
            motions: Vec::new(),
            moved: Vec::new(),
            patch_clips: Vec::new(),
            view: None,
            cpu_tracks: Vec::new(),
            track_at: 0,
            track_records: Vec::new(),
            track_stops: Vec::new(),
            track_time: 0.0,
            track_base: 0.0,
            time: 0,
            dead: 0,
            items_built: 0,
            splice_work: SpliceWork::default(),
        }
    }

    /// The bytes `buffer` must have room for.
    pub fn capacity(&self, buffer: Buffer) -> u64 {
        self.capacity[buffer as usize]
    }

    /// Makes room for `len` bytes in `buffer`: at least twice what it had, so growing a little at a time costs
    /// few new buffers, and an eighth more than `len`, not the next power of two, so a first build far past
    /// the starting size doesn't make (and the backend clear) up to twice the memory it fills.
    pub(crate) fn fit(&mut self, buffer: Buffer, len: usize) {
        let needed = (len as u64).max(16);
        let capacity = &mut self.capacity[buffer as usize];
        if needed > *capacity {
            *capacity = (needed + needed / 8).next_multiple_of(256).max(*capacity * 2);
        }
    }

    /// Queues a write of `range` of `src`. An empty one writes nothing.
    pub(crate) fn write(&mut self, src: Src, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        // One that starts where the last of the same records ends, or inside it, makes it longer instead: a page
        // of thousands of turning boxes writes each box's transform after the one before, and a backend copies
        // each write on its own. Writes copy the records as they are when flushed, so it copies the same bytes.
        if let Some(last) = self.writes.last_mut()
            && last.src == src
            && (last.range.start..=last.range.end).contains(&range.start)
        {
            last.range.end = last.range.end.max(range.end);
            return;
        }
        self.writes.push(Write { src, range });
    }

    /// The buffer writes waiting, in order: a later one may write over an earlier.
    pub fn writes(&self) -> impl Iterator<Item = BufferWrite<'_>> {
        self.writes.iter().map(|w| {
            let r = w.range.clone();
            let (buffer, offset, data): (Buffer, usize, &[u8]) = match w.src {
                Src::Hot => (
                    Buffer::Instances,
                    r.start * size_of::<Hot>(),
                    bytemuck::cast_slice(&self.cpu_hot[r]),
                ),
                Src::Colors => (Buffer::Colors, r.start * 4, bytemuck::cast_slice(&self.cpu_colors[r])),
                Src::Colds => (
                    Buffer::Colds,
                    r.start * size_of::<Cold>(),
                    bytemuck::cast_slice(&self.cpu_colds[r]),
                ),
                Src::Clips => (
                    Buffer::Clips,
                    r.start * size_of::<ClipRecord>(),
                    bytemuck::cast_slice(&self.cpu_clips[r]),
                ),
                Src::Stops => (
                    Buffer::Stops,
                    r.start * size_of::<StopRecord>(),
                    bytemuck::cast_slice(&self.cpu_stops[r]),
                ),
                Src::Xforms => (
                    Buffer::Xforms,
                    r.start * size_of::<XformRecord>(),
                    bytemuck::cast_slice(&self.cpu_xforms[r]),
                ),
                Src::Globals => (Buffer::Globals, r.start, &self.cpu_globals[r]),
                Src::Tracks => (
                    Buffer::Colds,
                    (self.track_at as usize + r.start) * size_of::<Cold>(),
                    bytemuck::cast_slice(&self.track_records[r]),
                ),
                // `head[2]` of the first transition record.
                Src::Time => (
                    Buffer::Colds,
                    self.track_at as usize * size_of::<Cold>() + 8,
                    bytemuck::bytes_of(&self.time),
                ),
                Src::Effects => (
                    Buffer::Effects,
                    r.start * size_of::<sprig_fx::Instance>(),
                    bytemuck::cast_slice(&self.fx.instances()[r]),
                ),
                Src::EffectGlobals => (Buffer::EffectGlobals, r.start, &self.effect_globals[r]),
            };
            BufferWrite {
                buffer,
                offset: offset as u64,
                data,
            }
        })
    }

    /// The masks waiting to be copied into the atlas texture, in order.
    pub fn atlas_writes(&self) -> impl Iterator<Item = AtlasWrite<'_>> {
        self.atlas.pending.iter().map(|p| AtlasWrite {
            x: p.x,
            y: p.y,
            width: p.w,
            height: p.h,
            pixels: &self.atlas.pixels[p.at..p.at + (p.w * p.h) as usize],
        })
    }

    /// The images waiting to be copied into the image atlas texture, in order.
    pub fn image_writes(&self) -> impl Iterator<Item = ImageWrite<'_>> {
        self.atlas.images.pending.iter().map(|p| {
            let (width, height) = p.image.level_size(p.level);
            ImageWrite {
                x: p.x,
                y: p.y,
                width,
                height,
                pixels: p.image.rgba(p.level),
            }
        })
    }

    /// Forgets the writes waiting, once a backend copied them. Their memory is kept for the next.
    pub fn clear_writes(&mut self) {
        self.writes.clear();
        self.atlas.pending.clear();
        self.atlas.pixels.clear();
        self.atlas.images.pending.clear();
    }

    /// The side of the atlas texture, in texels.
    pub fn atlas_size(&self) -> u32 {
        self.atlas.size()
    }

    /// The side of the image atlas texture, in texels.
    pub fn image_atlas_size(&self) -> u32 {
        self.atlas.images.size()
    }

    /// Whether a display list was prepared, so there's something to draw.
    pub fn is_prepared(&self) -> bool {
        self.prepared
    }

    /// The passes to draw, from the last to the first. Pass 0 draws into the root target.
    pub fn passes(&self) -> &[Pass] {
        &self.passes
    }

    /// The sizes of the textures the layer passes draw into: [`Pass::target`] `t` is `targets()[t - 1]`. The
    /// layers at one depth (how many layers enclose them) share one, each in its own rectangle, so a backend
    /// draws all of them in one render pass; one a host draws in has its own. A deeper layer's texture comes
    /// later, so drawing the textures from last to first, then the frame, finishes every layer before what
    /// composites it.
    pub fn targets(&self) -> &[(u32, u32)] {
        &self.targets
    }

    /// Caps the texels a frame's layers may have, [`LAYER_BUDGET`] to begin with. Once the `isolation: isolate`
    /// layers composited so far and the textures masks draw in have this many, a layer opened after that fades
    /// each thing it draws on its own, as an opacity without `isolation` does, where what overlaps shows through.
    /// A layer still open when the cap is reached may go past it by as much as the frame. It takes effect from
    /// the next [`prepare`](RenderCore::prepare).
    pub fn set_layer_budget(&mut self, texels: u64) {
        self.layer_budget = texels;
    }

    /// The page's canvas color (straight alpha): its root's background, or its body's, or else transparent. When
    /// it isn't transparent, it's the root pass's first instance, so a backend draws it with the rest, over what
    /// the root target held: it needn't clear to it.
    pub fn canvas(&self) -> Color {
        self.canvas
    }

    /// The root target's size and the page pixel at its top-left corner, if [`RenderCore::set_view`] set them.
    pub fn view(&self) -> Option<((u32, u32), (f32, f32))> {
        self.view
    }

    /// Where the host draws for [`PassItem::Host`] `host`, in pass `pass`: `None` when none of it shows.
    pub fn host_place(&self, pass: usize, host: usize) -> Option<HostPlace> {
        let slot = &self.hosts[host];
        let (origin, size) = self.pass_frame(pass);
        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
        let [x0, y0, x1, y1] = slot.bounds;
        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
        if sx1 <= sx0 || sy1 <= sy0 {
            return None;
        }
        let r = slot.shape.rect;
        Some(HostPlace {
            node: slot.node,
            target_size: size,
            origin,
            rect: [r.x - origin.0, r.y - origin.1, r.w, r.h],
            radii: slot.shape.radii,
            scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
        })
    }

    /// Makes the draw data of a display list (in device pixels: see [`DisplayList::scaled`]): every buffer is
    /// written whole, and the passes are new. Glyphs not drawn before are rasterized into the atlas from the
    /// outlines `engine` gives: the document's [`TextEngine`](sprig_text::TextEngine), or a
    /// [`Glyphs`](sprig_text::Glyphs) of the renderer's own when it draws on another thread.
    pub fn prepare(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource) {
        self.build(list, engine, true);
        self.make_effects(list.time, true);
    }

    /// [`RenderCore::prepare`] as if no view was set, keeping the view for later: to draw the whole page once.
    pub fn prepare_page(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource) {
        let saved = self.view.take();
        self.build(list, engine, true);
        self.make_effects(list.time, true);
        self.view = saved;
    }

    /// `stable`: whether the paths' masks it makes for the first time are likely to stay (a page's), rather than be
    /// let go of soon (an animation's next frame, for a patch that couldn't be made).
    pub(crate) fn build(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource, stable: bool) {
        self.atlas.stable_paths = stable;
        // Every buffer is written whole: what was waiting is superseded.
        self.writes.clear();
        if self.records.len() != list.cmds.len() {
            self.changing.clear();
        }
        // The records before the last list's are replaced: their room is this one's. The last list's are what
        // glyph runs that only moved are moved from.
        let spare = Spare {
            prev: Prev {
                hot: std::mem::take(&mut self.cpu_hot),
                records: std::mem::take(&mut self.records),
                epoch: self.hot_epoch.take(),
            },
            hot: std::mem::take(&mut self.back_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes: std::mem::take(&mut self.passes),
            hosts: std::mem::take(&mut self.hosts),
            records: std::mem::take(&mut self.back_records),
            scratch: std::mem::take(&mut self.build_scratch),
            layer_budget: self.layer_budget,
        };
        // A full build knows every mask it draws, so it may let the atlas's other pages go when there's no room
        // (see [`Build::evict`]).
        self.atlas.begin();
        self.atlas.may_evict = true;
        self.atlas.images.begin();
        self.atlas.images.may_evict = true;
        let mut built = Build::run(list, &mut self.atlas, engine, &self.changing, spare);
        // Still full at its limit: start it again with only this list's masks (what's left of it may be in pieces
        // too small, or this list may draw what eviction let go of). What doesn't fit even then is left out.
        if built.full && self.atlas.size() >= self.atlas.limit {
            self.atlas.clear();
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        // Below it, full grows it instead, and so do glyphs on more than half its pages, so the masks of the next
        // frames of an animation fit beside these and a patch doesn't have to start over.
        while (built.full || self.atlas.stable_pages() > self.atlas.packer.pages.len() / 2) && self.atlas.grow() {
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        // Images that found no room grow the image atlas; at its limit, it starts again with only this list's
        // images. What doesn't fit even then is left out.
        let mut images_cleared = false;
        while built.images_full {
            if !self.atlas.images.grow() {
                if images_cleared {
                    break;
                }
                self.atlas.images.clear();
                images_cleared = true;
            }
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            self.atlas.images.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        self.atlas.may_evict = false;
        self.atlas.images.may_evict = false;
        let Build {
            hot,
            colors,
            colds,
            clips,
            stops,
            xforms,
            xf_info,
            passes,
            records,
            hosts,
            prev,
            full,
            colds_written,
            open,
            masks,
            item_pool,
            faded,
            backdrops,
            ..
        } = built;
        self.backdrops = backdrops;
        (self.back_hot, self.back_records) = (prev.hot, prev.records);
        self.build_scratch = Scratch {
            colds_written,
            open,
            masks,
            items: item_pool,
            faded,
        };
        self.hot_epoch = (!full).then_some(self.atlas.epoch);

        // The transitions' records follow the cold records.
        self.track_at = colds.len() as u32;
        let track_bytes = self.make_track_records(list);
        // The layers' textures, and where each layer is in its own: its composite reads it there.
        let mut passes = passes;
        let mut colds = colds;
        place_passes(
            &mut passes,
            self.atlas.max,
            &mut self.depths,
            &mut self.order,
            &mut self.targets,
        );
        for pass in &passes {
            for item in &pass.items {
                let (instance, content, mask) = match *item {
                    PassItem::Layer(c, i) => (i, c, None),
                    PassItem::Masked(c, m, i) => (i, c, m),
                    PassItem::Host(_)
                    | PassItem::Effect(_)
                    | PassItem::Instances(_)
                    | PassItem::Image(_, _)
                    | PassItem::Backdrop(_) => {
                        continue;
                    }
                };
                // A canvas's composite keeps its corners' radii there: its texture is its own, at no offset.
                if hot[instance as usize].kind & KIND == HOST {
                    continue;
                }
                let at = |k: usize| passes[k].offset.map(|v| v as f32);
                let ([cx, cy], [mx, my]) = (at(content), mask.map_or([0.0; 2], at));
                colds[hot[instance as usize].more as usize].radii = [cx, cy, mx, my];
            }
        }
        // Per-pass uniforms: the pass's size and origin, and where the transitions are.
        let mut globals = std::mem::take(&mut self.cpu_globals);
        globals.clear();
        globals.resize(passes.len() * GLOBALS_STRIDE as usize, 0);
        for (i, pass) in passes.iter().enumerate() {
            let g = if i == 0 {
                self.root_globals(list)
            } else {
                let ((x, y), (w, h)) = frame_of(pass, &self.targets);
                Globals {
                    size: [w as f32, h as f32],
                    origin: [x, y],
                    tracks: self.track_at,
                    pad: [0; 3],
                }
            };
            let at = i * GLOBALS_STRIDE as usize;
            globals[at..at + size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(&g));
        }
        let sizes = [
            size_of_val(hot.as_slice()),
            size_of_val(colors.as_slice()),
            size_of_val(colds.as_slice()) + track_bytes,
            size_of_val(clips.as_slice()),
            size_of_val(stops.as_slice()),
            size_of_val(xforms.as_slice()),
            globals.len(),
        ];
        for (buffer, len) in Buffer::ALL.into_iter().zip(sizes) {
            self.fit(buffer, len);
        }
        let lens = [
            (Src::Hot, hot.len()),
            (Src::Colors, colors.len()),
            (Src::Colds, colds.len()),
            (Src::Clips, clips.len()),
            (Src::Stops, stops.len()),
            (Src::Xforms, xforms.len()),
            (Src::Globals, globals.len()),
            (Src::Tracks, self.track_records.len()),
        ];
        for (src, len) in lens {
            self.write(src, 0..len);
        }
        self.prepared = true;
        self.uploaded = track_bytes as u64
            + (size_of_val(hot.as_slice())
                + size_of_val(colors.as_slice())
                + size_of_val(colds.as_slice())
                + size_of_val(clips.as_slice())
                + size_of_val(stops.as_slice())
                + size_of_val(xforms.as_slice())
                + globals.len()) as u64;
        self.passes = passes;
        self.hosts = hosts;
        self.canvas = list.canvas;
        self.page = list.size;
        self.prepared_stops = stops.len();
        (self.cpu_hot, self.cpu_colors, self.cpu_colds) = (hot, colors, colds);
        fit(&mut self.cpu_hot);
        fit(&mut self.cpu_colors);
        fit(&mut self.cpu_colds);
        self.cpu_clips = clips;
        self.cpu_stops = stops;
        self.cpu_xforms = xforms;
        self.xf_deep.clear();
        self.xf_deep
            .extend((0..xf_info.len() as u32).filter(|&k| !xf_info[k as usize].relative));
        self.xf_info = xf_info;
        self.records = records;
        self.cpu_globals = globals;
        self.dead = 0;
        self.items_built = self.passes[0].items.len();
        self.find_motions(list);
    }

    /// Finds the transforms `list`'s transitions move, built moving ([`XfInfo::moving`]).
    pub(crate) fn find_motions(&mut self, list: &DisplayList) {
        self.motions.clear();
        for &(cmd, _) in &list.animated {
            let Some(track) = motion_of(list, cmd as usize) else {
                continue;
            };
            let k = self.records[cmd as usize].first;
            if self.xf_info.get(k as usize).is_some_and(|x| x.moving) {
                self.motions.push((k, track as u32));
            }
        }
        self.motions.sort_unstable();
    }

    /// Moves the transforms transitions move to where they are at `seconds`, rewriting the records of those that
    /// moved and the transforms inside them that aren't relative.
    pub(crate) fn move_transforms(&mut self, seconds: f64) {
        self.moved.clear();
        for &(k, track) in &self.motions {
            let Some(m) = self
                .cpu_tracks
                .get(track as usize)
                .and_then(|t| t.transform_at(seconds))
            else {
                continue;
            };
            let info = &mut self.xf_info[k as usize];
            if info.local != m {
                info.local = m;
                self.moved.push(k);
            }
        }
        // Transforms are numbered in order, so those inside one follow it, with parents from it on.
        let mut done = 0;
        for i in 0..self.moved.len() {
            let k = self.moved[i] as usize;
            if k < done {
                continue;
            }
            let (mut from, mut to) = (usize::MAX, 0);
            let mut j = k;
            while j < self.xf_info.len() && (j == k || self.xf_info[j].parent as usize >= k) {
                let info = self.xf_info[j];
                if !info.relative {
                    let xf = compose(&self.xf_info[info.parent as usize].xf, &info.local);
                    self.xf_info[j].xf = xf;
                    let record = XformRecord::of(&xf);
                    if record != self.cpu_xforms[j] {
                        self.cpu_xforms[j] = record;
                        (from, to) = (from.min(j), to.max(j + 1));
                    }
                }
                j += 1;
            }
            done = j;
            if from < to {
                self.write(Src::Xforms, from..to);
                self.uploaded += ((to - from) * size_of::<XformRecord>()) as u64;
            }
        }
    }
}

impl RenderCore {
    /// Forgets the glyphs and paths the atlas holds, for a display list whose fonts aren't the last one's: a new
    /// document's text engine numbers its fonts afresh, in the order its page loads them, so a font number may
    /// name another font now. Until
    /// the next [`RenderCore::prepare`] there's nothing to draw, and a patch prepares instead.
    pub fn forget_glyphs(&mut self) {
        self.atlas.clear();
        self.atlas.fields.clear();
        self.prepared = false;
    }

    /// Caps the bytes the atlas of glyph and path masks may take (one a texel; [`ATLAS_BUDGET`] to begin with): its
    /// texture is the biggest square of whole [`ATLAS_PAGE`] pages that fits, at most the backend's largest. It
    /// grows to that as a page needs, and once there, a build that runs out of room lets go of the pages that
    /// nothing it draws uses, least recently used first, and goes on: only the masks those held are rasterized again,
    /// when something draws them later. An atlas bigger than the new cap starts again, empty, at it: until the
    /// next [`RenderCore::prepare`] there's nothing to draw, and a patch prepares instead.
    pub fn set_atlas_budget(&mut self, bytes: u64) {
        let limit = atlas_side(bytes, self.atlas.max);
        self.atlas.limit = limit;
        if self.atlas.size() > limit {
            self.atlas.resize(limit);
            self.prepared = false;
        }
    }

    /// How full the atlas is, and what it has let go of.
    pub fn atlas_stats(&self) -> AtlasStats {
        self.atlas.stats()
    }

    /// Caps the bytes the image atlas may take, [`IMAGE_ATLAS_BUDGET`] to begin with, at four a texel: its texture
    /// is the biggest square of whole [`ATLAS_PAGE`] pages that fits, at most the backend's largest. It grows to
    /// that as a page needs, and once there, a build that runs out of room lets go of the pages of images nothing
    /// it draws uses, least recently used first; an image bigger than the texture draws from a smaller mip level.
    /// An atlas bigger than the new cap starts again, empty, at it, and the next draw prepares first.
    pub fn set_image_atlas_budget(&mut self, bytes: u64) {
        let limit = atlas_side(bytes / 4, self.atlas.max);
        let images = &mut self.atlas.images;
        images.limit = limit;
        if images.size() > limit {
            images.resize(limit);
            self.prepared = false;
        }
    }

    /// How full the image atlas is, and what it has let go of ([`AtlasStats::masks`] counts image levels).
    pub fn image_atlas_stats(&self) -> AtlasStats {
        self.atlas.images.stats()
    }

    /// Bytes the last [`RenderCore::prepare`], [`RenderCore::patch`] or [`RenderCore::set_time`] wrote to buffers
    /// (not counting glyphs added to the atlas).
    pub fn uploaded(&self) -> u64 {
        self.uploaded
    }

    /// Sets the size of the root target and the page pixel at its top-left corner. It's one small write:
    /// scrolling and resizing the target don't need a new [`RenderCore::prepare`].
    pub fn set_view(&mut self, size: (u32, u32), origin: (f32, f32)) {
        self.view = Some((size, origin));
        if self.prepared {
            let g = Globals {
                size: [size.0.max(1) as f32, size.1.max(1) as f32],
                origin: [origin.0, origin.1],
                tracks: self.track_at,
                pad: [0; 3],
            };
            self.write_root_globals(&g);
            self.write_effect_globals();
        }
    }

    /// Writes the root pass's uniforms.
    pub(crate) fn write_root_globals(&mut self, g: &Globals) {
        self.cpu_globals[..size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(g));
        self.write(Src::Globals, 0..size_of::<Globals>());
    }

    pub(crate) fn root_globals(&self, list: &DisplayList) -> Globals {
        match self.view {
            Some((size, origin)) => Globals {
                size: [size.0.max(1) as f32, size.1.max(1) as f32],
                origin: [origin.0, origin.1],
                tracks: self.track_at,
                pad: [0; 3],
            },
            None => Globals {
                size: [list.size.0.ceil().max(1.0), list.size.1.ceil().max(1.0)],
                origin: [0.0, 0.0],
                tracks: self.track_at,
                pad: [0; 3],
            },
        }
    }

    /// The page pixel at the top-left corner of pass `i`'s target, and the target's size: the view for the root
    /// pass, if one was set.
    /// What [`PassItem::Backdrop`] `backdrop` of pass `pass` copies, and the passes it draws then: `None` when
    /// it copies nothing (they still draw, over nothing).
    pub fn backdrop_copy(&self, pass: usize, backdrop: usize) -> Option<BackdropCopy> {
        let b = *self.backdrops.get(backdrop)?;
        let (origin, size) = self.pass_frame(pass);
        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
        let [x0, y0, x1, y1] = self.passes[b.copy].bounds;
        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
        if sx1 <= sx0 || sy1 <= sy0 {
            return None;
        }
        // Where that lands in the copy's texture: it may start past the copy's top-left corner, when the target
        // doesn't reach there.
        let (corigin, _) = self.pass_frame(b.copy);
        let dst = |s: u32, o: f32, c: f32| (s as f32 + o - c).max(0.0) as u32;
        Some(BackdropCopy {
            src: [sx0, sy0, sx1 - sx0, sy1 - sy0],
            pass: b.copy,
            dst: [dst(sx0, origin.0, corigin.0), dst(sy0, origin.1, corigin.1)],
            passes: b.copy + 1..b.end,
        })
    }

    /// The late passes [`PassItem::Backdrop`] `backdrop` draws after its copy, in order.
    pub fn backdrop_passes(&self, backdrop: usize) -> Range<usize> {
        self.backdrops.get(backdrop).map_or(0..0, |b| b.copy + 1..b.end)
    }

    pub fn pass_frame(&self, i: usize) -> ((f32, f32), (u32, u32)) {
        let [_, _, x1, y1] = self.passes[i].bounds;
        if i > 0 {
            return frame_of(&self.passes[i], &self.targets);
        }
        match self.view {
            Some((size, origin)) => (origin, (size.0.max(1), size.1.max(1))),
            None => ((0.0, 0.0), (x1.max(1) as u32, y1.max(1) as u32)),
        }
    }
}
