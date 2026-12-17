//! What drawing the prepared list asks of the GPU, counted: render passes, draws, instances, and the fragments
//! each kind of instance shades, its quad as the vertex stage places it, inside its pass.

use super::*;

/// The names of the instance kinds [`FrameStats::kinds`] counts, by index.
pub const KIND_NAMES: [&str; 15] = [
    "fill", "linear", "radial", "border", "shadow", "inset", "glyph", "layer", "host", "masked", "conic", "image",
    "blur", "field", "path",
];

/// The instances of one kind (see [`KIND_NAMES`]) a frame draws, and the fragments they shade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindStats {
    pub instances: u64,
    pub fragments: u64,
}

/// One pass of a frame, counted (see [`Pass`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassStats {
    /// Its index in [`RenderCore::passes`], and the texture it draws into ([`Pass::target`]).
    pub pass: usize,
    pub target: usize,
    /// Its rectangle's pixels, its draw calls, their instances, and the fragments they shade.
    pub pixels: u64,
    pub draws: u32,
    pub instances: u64,
    pub fragments: u64,
}

/// What drawing the prepared list asks of the GPU, counted rather than timed (see [`RenderCore::frame_stats`]).
/// Fragments are pixels inside an instance's quad as the vertex stage places it: its rectangle (a shadow's grown
/// by its blur's reach) through its transform, within its clips' bounds and its pass. Values transitions change
/// on the GPU (a color, a shadow's offset) count as built; opacities count as they are at the time last set, so a
/// faded-out instance, whose quad the vertex stage empties, shades nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Render passes a backend begins: one for the frame and each layer texture drawn, and one more for each break
    /// (a backdrop's copy, its filter passes, a canvas the host draws in).
    pub render_passes: u32,
    /// Draw calls, and how many switch to the effects' pipeline and back.
    pub draws: u32,
    pub pipeline_switches: u32,
    /// Instances drawn, and those of them whose quad is empty (clipped out, or faded out).
    pub instances: u64,
    pub empty: u64,
    /// Instances left out: hidden under an opaque one drawn after them in their pass (see
    /// [`RenderCore::draw_items`]). They aren't counted in the others.
    pub hidden: u64,
    /// Fragments shaded, in all passes.
    pub fragments: u64,
    /// The frame's pixels, and the layer textures' (the passes' rectangles in them).
    pub pixels: u64,
    pub layer_pixels: u64,
    /// The fragment shader's loops, summed over the fragments that run them: clip records each tests
    /// (`clip_coverage`), gradient stops each may read (at most), and blur taps each reads.
    pub clip_tests: u64,
    pub stop_reads: u64,
    pub blur_taps: u64,
    /// By kind, as [`KIND_NAMES`] names them.
    pub kinds: [KindStats; KIND_NAMES.len()],
    /// Each pass drawn, in the order a backend draws them.
    pub passes: Vec<PassStats>,
}

impl FrameStats {
    /// Fragments shaded per pixel of the frame: 1 is each pixel shaded once.
    pub fn overdraw(&self) -> f64 {
        self.fragments as f64 / self.pixels.max(1) as f64
    }
}

impl std::fmt::Display for FrameStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} render passes, {} draws, {} pipeline switches; {} instances ({} empty), {} hidden under opaque ones",
            self.render_passes, self.draws, self.pipeline_switches, self.instances, self.empty, self.hidden
        )?;
        writeln!(
            f,
            "{} fragments over {} pixels: overdraw {:.2}; layer textures {} pixels",
            self.fragments,
            self.pixels,
            self.overdraw(),
            self.layer_pixels
        )?;
        writeln!(
            f,
            "per fragment: {:.2} clip tests, {:.2} stop reads, {:.2} blur taps",
            self.clip_tests as f64 / self.fragments.max(1) as f64,
            self.stop_reads as f64 / self.fragments.max(1) as f64,
            self.blur_taps as f64 / self.fragments.max(1) as f64
        )?;
        let mut kinds: Vec<_> = KIND_NAMES
            .iter()
            .zip(&self.kinds)
            .filter(|(_, k)| k.instances > 0)
            .collect();
        kinds.sort_by_key(|(_, k)| std::cmp::Reverse(k.fragments));
        for (name, k) in kinds {
            writeln!(
                f,
                "  {name:<7} {:>7} instances {:>11} fragments ({:.2} a pixel)",
                k.instances,
                k.fragments,
                k.fragments as f64 / self.pixels.max(1) as f64
            )?;
        }
        for p in &self.passes {
            writeln!(
                f,
                "  pass {:>3} (target {}): {} pixels, {} draws, {} instances, {} fragments",
                p.pass, p.target, p.pixels, p.draws, p.instances, p.fragments
            )?;
        }
        Ok(())
    }
}

/// How many fragments each pixel of the frame shades, in all passes (a layer's at the page pixels it's composited
/// to): see [`RenderCore::overdraw`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overdraw {
    /// The frame's size, and each pixel's count, row by row.
    pub size: (u32, u32),
    pub counts: Vec<u32>,
}

impl Overdraw {
    /// The most fragments any pixel shades.
    pub fn max(&self) -> u32 {
        self.counts.iter().copied().max().unwrap_or(0)
    }

    /// A heat map of the counts, RGBA8 row by row, on a fixed scale so maps of different frames compare: black
    /// for none, then blending through dark blue (1), blue (2), cyan (4), green (6), yellow (8), orange (12),
    /// red (16) and magenta (24) to white at 32 or more.
    pub fn heat_map(&self) -> Vec<u8> {
        const RAMP: [(u32, [u8; 3]); 10] = [
            (0, [0, 0, 0]),
            (1, [20, 24, 110]),
            (2, [30, 70, 220]),
            (4, [0, 190, 220]),
            (6, [40, 190, 70]),
            (8, [235, 225, 40]),
            (12, [245, 140, 20]),
            (16, [215, 25, 30]),
            (24, [200, 40, 200]),
            (32, [255, 255, 255]),
        ];
        let color = |n: u32| {
            let k = RAMP.iter().rposition(|s| s.0 <= n).unwrap_or(0);
            let Some(&(to, b)) = RAMP.get(k + 1) else {
                return RAMP[k].1;
            };
            let (from, a) = RAMP[k];
            let t = (n - from) as f32 / (to - from) as f32;
            std::array::from_fn(|c| (f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * t).round() as u8)
        };
        self.counts
            .iter()
            .flat_map(|&n| {
                let [r, g, b] = color(n);
                [r, g, b, 255]
            })
            .collect()
    }
}

/// The fragments a run of plain instances shades at least for [`RenderCore::runs`] to draw it with the plain
/// pipeline: a pipeline switch costs about what the whole shader takes on this many plain fragments (measured on an
/// integrated GPU, where a switch drains it).
pub const PLAIN_RUN: u64 = 32 * 1024;

/// The fragment shader a run of instances draws with ([`RenderCore::runs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    /// `sprig_plain_fragment`: plain items alone ([`RenderCore::plain`]).
    Plain,
    /// `sprig_page_fragment`: anything but a filter's passes ([`RenderCore::filter_shaded`]), paths, and what's in
    /// clip paths covered from their edges.
    Page,
    /// `sprig_path_fragment`: paths alone.
    Path,
    /// `sprig_filter_fragment`: a filter's passes alone ([`RenderCore::filter_shaded`]).
    Filter,
    /// `sprig_fragment`: anything.
    Whole,
}

/// Appends `run` to `out`, joined to the last run when that draws the same way and ends where it starts.
fn push_run(out: &mut Vec<(Range<u32>, Shading)>, run: Range<u32>, shading: Shading) {
    if let Some((last, s)) = out.last_mut()
        && *s == shading
        && last.end == run.start
    {
        last.end = run.end;
        return;
    }
    out.push((run, shading));
}

/// The rectangle `a` and `b` (x0, y0, x1, y1) share, or `None`.
pub(crate) fn overlap(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[2] > r[0] && r[3] > r[1]).then_some(r)
}

pub(crate) fn area(r: [f32; 4]) -> u64 {
    ((r[2] - r[0]) as f64 * (r[3] - r[1]) as f64).round() as u64
}

impl RenderCore {
    /// Counts what drawing the prepared list asks of the GPU (see [`FrameStats`]): nothing before a prepare.
    pub fn frame_stats(&self) -> FrameStats {
        let mut s = FrameStats::default();
        if !self.prepared {
            return s;
        }
        let (_, (w, h)) = self.pass_frame(0);
        s.pixels = u64::from(w) * u64::from(h);
        let mut targets = vec![false; self.targets.len() + 1];
        self.each_pass(|i, late| {
            let pass = &self.passes[i];
            let rect = self.pass_rect(i);
            let mut p = PassStats {
                pass: i,
                target: pass.target,
                pixels: area(rect),
                ..PassStats::default()
            };
            if i > 0 {
                s.layer_pixels += p.pixels;
            }
            if late {
                s.render_passes += 1;
            } else if !targets[pass.target] {
                targets[pass.target] = true;
                s.render_passes += 1;
            }
            s.hidden += self
                .hidden_in(i)
                .iter()
                .map(|r| u64::from(r.end - r.start))
                .sum::<u64>();
            let mut trimmed = None;
            for item in self.draw_items(i) {
                // Where it draws: the pass, or a trimmed instance's rectangle there; a trimmed instance's rectangles
                // after the first are more draws of it, not more instances.
                let (mut within, mut again) = (rect, false);
                let range = match &item {
                    PassItem::Instances(r) => r.clone(),
                    PassItem::Image(_, k) | PassItem::Layer(_, k) | PassItem::Masked(_, _, k) => *k..*k + 1,
                    PassItem::Trimmed(k, t) => {
                        within = overlap(self.trim_page(i, *t), rect).unwrap_or_default();
                        again = trimmed.replace(*k) == Some(*k);
                        *k..*k + 1
                    }
                    PassItem::Effect(e) => {
                        if self.effect_place(i, *e).is_some() {
                            p.draws += 1;
                            s.pipeline_switches += 2;
                        }
                        continue;
                    }
                    PassItem::Host(_) | PassItem::Backdrop(_) => {
                        // The pass ends, and begins again after.
                        s.render_passes += 1;
                        continue;
                    }
                };
                p.draws += 1;
                for k in range {
                    let Some(hot) = self.cpu_hot.get(k as usize) else {
                        continue;
                    };
                    let kind = match hot.kind & KIND {
                        BARE_GLYPH => GLYPH,
                        k => k,
                    } as usize;
                    let n = self.fragments_in(k as usize, within);
                    if !again {
                        p.instances += 1;
                        s.empty += u64::from(n == 0);
                    }
                    p.fragments += n;
                    if let Some(c) = s.kinds.get_mut(kind) {
                        c.instances += u64::from(!again);
                        c.fragments += n;
                    }
                    s.clip_tests += n * u64::from(self.clip_depth(hot.clip));
                    let cold = self.cold_of(hot);
                    match kind as u32 {
                        LINEAR | RADIAL | CONIC => s.stop_reads += n * u64::from(cold.flags),
                        BLUR => s.blur_taps += n * blur_taps(&cold),
                        _ => {}
                    }
                }
            }
            s.draws += p.draws;
            s.instances += p.instances;
            s.fragments += p.fragments;
            s.passes.push(p);
        });
        s
    }

    /// How many fragments each pixel of the frame shades (see [`Overdraw`]): nothing before a prepare.
    pub fn overdraw(&self) -> Overdraw {
        if !self.prepared {
            return Overdraw::default();
        }
        let ((ox, oy), (w, h)) = self.pass_frame(0);
        let frame = [ox, oy, ox + w as f32, oy + h as f32];
        // Each quad adds one at its top-left corner and takes it away past its others; sums across and down
        // then count them.
        let (cols, rows) = (w as usize + 1, h as usize + 1);
        let mut diff = vec![0i32; cols * rows];
        self.each_pass(|i, _| {
            let rect = self.pass_rect(i);
            for item in self.draw_items(i) {
                let mut within = rect;
                let range = match &item {
                    PassItem::Instances(r) => r.clone(),
                    PassItem::Image(_, k) | PassItem::Layer(_, k) | PassItem::Masked(_, _, k) => *k..*k + 1,
                    PassItem::Trimmed(k, t) => {
                        within = overlap(self.trim_page(i, *t), rect).unwrap_or_default();
                        *k..*k + 1
                    }
                    PassItem::Host(_) | PassItem::Effect(_) | PassItem::Backdrop(_) => continue,
                };
                for k in range {
                    let Some(q) = self
                        .quad(k as usize)
                        .and_then(|q| overlap(q, within))
                        .and_then(|q| overlap(q, frame))
                    else {
                        continue;
                    };
                    let mut add = |q: [f32; 4], n: i32| {
                        let [x0, y0, x1, y1] = [q[0] - ox, q[1] - oy, q[2] - ox, q[3] - oy].map(|v| v.round() as usize);
                        diff[y0 * cols + x0] += n;
                        diff[y0 * cols + x1] -= n;
                        diff[y1 * cols + x0] -= n;
                        diff[y1 * cols + x1] += n;
                    };
                    add(q, 1);
                    // A ring leaves its hollow out.
                    if let Some(h) = self.hollow(k as usize).and_then(|h| overlap(h, q)) {
                        add(h, -1);
                    }
                }
            }
        });
        for y in 0..rows {
            for x in 1..cols {
                diff[y * cols + x] += diff[y * cols + x - 1];
            }
        }
        for y in 1..rows {
            for x in 0..cols {
                diff[y * cols + x] += diff[(y - 1) * cols + x];
            }
        }
        let mut counts = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h as usize {
            counts.extend(diff[y * cols..y * cols + w as usize].iter().map(|&n| n.max(0) as u32));
        }
        Overdraw { size: (w, h), counts }
    }

    /// Calls `f` with each pass a backend draws, in its order (deeper textures first, then the frame), and
    /// whether it's a late one, drawn at its backdrop.
    pub(crate) fn each_pass(&self, mut f: impl FnMut(usize, bool)) {
        for t in (0..=self.targets.len()).rev() {
            for i in (0..self.passes.len()).rev() {
                let pass = &self.passes[i];
                let drawn = if i == 0 {
                    t == 0
                } else {
                    t > 0 && pass.composited && !pass.late && pass.target == t
                };
                if !drawn {
                    continue;
                }
                f(i, false);
                for item in &pass.items {
                    if let PassItem::Backdrop(b) = item {
                        for late in self.backdrop_passes(*b) {
                            f(late, true);
                        }
                    }
                }
            }
        }
    }

    /// The page pixels pass `i` may draw: the frame's for the root pass, else its bounds.
    pub(crate) fn pass_rect(&self, i: usize) -> [f32; 4] {
        if i == 0 {
            let ((x, y), (w, h)) = self.pass_frame(0);
            return [x, y, x + w as f32, y + h as f32];
        }
        self.passes[i].bounds.map(|v| v as f32)
    }

    pub(crate) fn cold_of(&self, hot: &Hot) -> Cold {
        if hot.kind & KIND == BARE_GLYPH {
            return Cold::default();
        }
        self.cpu_colds.get(hot.more as usize).copied().unwrap_or_default()
    }

    /// Instance `k`'s quad in page pixels, as `sprig_vertex` in paint.wgsl places it, or `None` when it's empty.
    pub(crate) fn quad(&self, k: usize) -> Option<[f32; 4]> {
        let hot = self.cpu_hot.get(k)?;
        if hot.kind & KIND == BLUR {
            gated_blur(&self.cold_of(hot))?;
        }
        let b = self.raw_quad(k)?;
        let cb = self.cpu_clips.get(hot.clip as usize)?.bounds;
        let b = [
            b[0].max(cb[0]).floor(),
            b[1].max(cb[1]).floor(),
            b[2].min(cb[2]).ceil(),
            b[3].min(cb[3]).ceil(),
        ];
        (b[2] > b[0] && b[3] > b[1] && self.fade_now(hot.clip) > 0.0).then_some(b)
    }

    /// The pixels inside instance `k`'s quad that its ring draw leaves out (paint.wgsl `hollow`, drawn by
    /// `sprig_vertex` from vertex 4): a border's inside, the box an outer shadow is cut out around, or the middle of
    /// an inset shadow's hole, when it's untransformed or only moved. `None` when there are none. From its records as prepared: a transition of
    /// its corners isn't followed.
    pub(crate) fn hollow(&self, k: usize) -> Option<[f32; 4]> {
        let hot = self.cpu_hot.get(k)?;
        let cold = self.cold_of(hot);
        let (inner, r) = match hot.kind & KIND {
            BORDER => {
                let (b, w) = (hot.rect, cold.aux0);
                let inner = [
                    b[0] + w[3],
                    b[1] + w[0],
                    (b[2] - w[1] - w[3]).max(0.0),
                    (b[3] - w[2] - w[0]).max(0.0),
                ];
                let r = cold.radii;
                let inset = [
                    r[0] - w[3].max(w[0]),
                    r[1] - w[1].max(w[0]),
                    r[2] - w[1].max(w[2]),
                    r[3] - w[3].max(w[2]),
                ];
                (inner, inset.map(|v| v.max(0.0)))
            }
            SHADOW => (cold.aux0, cold.aux1.map(f32::from_bits)),
            INSET => {
                // The hole five blurs in, clear of its largest corner: less than `INSET_CLEAR` is left there.
                let (h, reach) = (cold.aux0, 5.0 * cold.param);
                let r = cold.aux1.map(f32::from_bits).into_iter().fold(0.0f32, f32::max);
                let inner = [
                    h[0] + reach,
                    h[1] + reach,
                    (h[2] - 2.0 * reach).max(0.0),
                    (h[3] - 2.0 * reach).max(0.0),
                ];
                (inner, [r; 4])
            }
            _ => return None,
        };
        let across = [
            inner[0] + r[0].max(r[3]),
            inner[1],
            inner[0] + inner[2] - r[1].max(r[2]),
            inner[1] + inner[3],
        ];
        let down = [
            inner[0],
            inner[1] + r[0].max(r[1]),
            inner[0] + inner[2],
            inner[1] + inner[3] - r[2].max(r[3]),
        ];
        // Or in from every side to where each corner's curve is at 45 degrees (paint.wgsl `hollow_round`).
        let c = r.map(|v| v * (1.0 - std::f32::consts::FRAC_1_SQRT_2));
        let round = [
            inner[0] + c[0].max(c[3]),
            inner[1] + c[0].max(c[1]),
            inner[0] + inner[2] - c[1].max(c[2]),
            inner[1] + inner[3] - c[2].max(c[3]),
        ];
        let size = |h: [f32; 4]| (h[2] - h[0]).max(0.0) * (h[3] - h[1]).max(0.0);
        let mut h = if size(across) >= size(down) { across } else { down };
        if size(round) > size(h) {
            h = round;
        }
        if hot.transform != 0 {
            let x = self.xform_record(hot.transform);
            if x.t[3] != 0.0 {
                return None;
            }
            h = [h[0] + x.t[0], h[1] + x.t[1], h[2] + x.t[0], h[3] + x.t[1]];
        }
        let q = self.quad(k)?;
        let h = [
            (h[0].ceil() + 1.0).max(q[0]),
            (h[1].ceil() + 1.0).max(q[1]),
            (h[2].floor() - 1.0).min(q[2]),
            (h[3].floor() - 1.0).min(q[3]),
        ];
        (h[2] > h[0] && h[3] > h[1]).then_some(h)
    }

    /// Whether instance `k` is plain: a fill, a glyph of one color, or a gradient sampled once a pixel (no gaps
    /// between its tiles, and not a repeating linear one, which is filtered), untransformed and in no clip the
    /// shader tests, which `sprig_plain_fragment` in paint.wgsl draws as `sprig_fragment` does, with far less code.
    pub fn plain(&self, k: usize) -> bool {
        let Some(hot) = self.cpu_hot.get(k) else {
            return false;
        };
        let kind = hot.kind & KIND;
        let plain_kind = match kind {
            FILL | BARE_GLYPH => true,
            GLYPH => self.cold_of(hot).flags == 0,
            LINEAR | RADIAL | CONIC => {
                let f = self.cold_of(hot).aux1[0];
                f & TILE_GAPS == 0 && !(kind == LINEAR && f & REPEATING != 0)
            }
            _ => false,
        };
        plain_kind && hot.transform == 0 && self.clip_depth(hot.clip) == 0
    }

    /// Whether instance `k` is a filter's, which `sprig_filter_fragment` in paint.wgsl draws: a BLUR pass, or a
    /// LAYER composite growing a shrunk blur back.
    pub fn filter_shaded(&self, k: usize) -> bool {
        let Some(hot) = self.cpu_hot.get(k) else {
            return false;
        };
        match hot.kind & KIND {
            BLUR => true,
            LAYER => self.cold_of(hot).flags & LAYER_GROW != 0,
            _ => false,
        }
    }

    /// The shading instance `k` draws with when alone: a path's own shader for a path, the whole shader for
    /// anything else in a clip path with a part covered from its edges (`PATH_CLIP`), the page's one
    /// otherwise (never the plain one, which a run must earn: [`RenderCore::runs`]).
    pub fn shading(&self, k: usize) -> Shading {
        let Some(hot) = self.cpu_hot.get(k) else {
            return Shading::Page;
        };
        if hot.kind & KIND == PATH {
            return Shading::Path;
        }
        let mut i = hot.clip;
        while i != 0 {
            let Some(c) = self.cpu_clips.get(i as usize) else { break };
            if c.flags & PATH_CLIP != 0 {
                return Shading::Whole;
            }
            i = c.parent;
        }
        match self.filter_shaded(k) {
            true => Shading::Filter,
            false => Shading::Page,
        }
    }

    /// Instance range `range` cut into runs, in order, each with the fragment shader to draw it with
    /// ([`RenderCore::shading`]), into `out` (emptied first). Of what the page shader can draw, runs of plain
    /// items that shade at least [`PLAIN_RUN`] fragments draw plain: switching pipelines costs more than a small
    /// run saves.
    pub fn runs(&self, range: Range<u32>, out: &mut Vec<(Range<u32>, Shading)>) {
        out.clear();
        let mut k = range.start;
        while k < range.end {
            let shading = self.shading(k as usize);
            let mut end = k + 1;
            while end < range.end && self.shading(end as usize) == shading {
                end += 1;
            }
            match shading {
                Shading::Page => self.plain_runs(k..end, out),
                _ => push_run(out, k..end, shading),
            }
            k = end;
        }
    }

    /// Page range `range` cut into plain runs and page ones, appended to `out`.
    fn plain_runs(&self, range: Range<u32>, out: &mut Vec<(Range<u32>, Shading)>) {
        let mut start = range.start;
        let mut k = range.start;
        while k < range.end {
            if !self.plain(k as usize) {
                k += 1;
                continue;
            }
            let mut end = k;
            let mut worth = 0;
            while end < range.end && self.plain(end as usize) {
                if worth < PLAIN_RUN {
                    worth += self.quad(end as usize).map_or(0, area);
                }
                end += 1;
            }
            if worth >= PLAIN_RUN {
                if start < k {
                    push_run(out, start..k, Shading::Page);
                }
                push_run(out, k..end, Shading::Plain);
                start = end;
            }
            k = end;
        }
        if start < range.end {
            push_run(out, start..range.end, Shading::Page);
        }
    }

    /// The fragments instance `k` shades inside `rect` (page pixels): its quad's pixels but its hollow's.
    pub(crate) fn fragments_in(&self, k: usize, rect: [f32; 4]) -> u64 {
        let Some(q) = self.quad(k).and_then(|q| overlap(q, rect)) else {
            return 0;
        };
        area(q) - self.hollow(k).and_then(|h| overlap(h, q)).map_or(0, area)
    }

    /// Instance `k`'s quad in page pixels before its clips' bounds trim it: its rectangle (a shadow's grown by
    /// its blur) through its transform.
    pub(crate) fn raw_quad(&self, k: usize) -> Option<[f32; 4]> {
        let hot = self.cpu_hot.get(k)?;
        let r = hot.rect;
        let mut b = [r[0], r[1], r[0] + r[2], r[1] + r[3]];
        match hot.kind & KIND {
            SHADOW => {
                let pad = 3.0 * self.cold_of(hot).param + 1.0;
                b = [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
            }
            kind @ (LINEAR | RADIAL) => b = gradient_reach(kind, &self.cold_of(hot), &self.cpu_stops, b),
            _ => {}
        }
        if hot.transform != 0 {
            let x = self.xform_record(hot.transform);
            if x.t[3] == 0.0 {
                b = [b[0] + x.t[0], b[1] + x.t[1], b[2] + x.t[0], b[3] + x.t[1]];
            } else {
                let to = |px: f32, py: f32| (x.m[0] * px + x.m[2] * py + x.t[0], x.m[1] * px + x.m[3] * py + x.t[1]);
                let ps = [to(b[0], b[1]), to(b[2], b[1]), to(b[0], b[3]), to(b[2], b[3])];
                let lo = ps
                    .iter()
                    .fold((f32::INFINITY, f32::INFINITY), |a, p| (a.0.min(p.0), a.1.min(p.1)));
                let hi = ps.iter().fold((f32::NEG_INFINITY, f32::NEG_INFINITY), |a, p| {
                    (a.0.max(p.0), a.1.max(p.1))
                });
                b = [lo.0 - 1.0, lo.1 - 1.0, hi.0 + 1.0, hi.1 + 1.0];
            }
        }
        Some(b)
    }

    /// Transform record `x`, composed with its parent's when it only moves from it (paint.wgsl `xform`).
    pub(crate) fn xform_record(&self, x: u32) -> XformRecord {
        let f = self.cpu_xforms[x as usize];
        if f.it[3] == 0.0 {
            return f;
        }
        let p = self.cpu_xforms[f.it[2].to_bits() as usize];
        let d = [f.t[0], f.t[1]];
        let t = [
            p.m[0] * d[0] + p.m[2] * d[1] + p.t[0],
            p.m[1] * d[0] + p.m[3] * d[1] + p.t[1],
        ];
        XformRecord {
            m: p.m,
            t: [t[0], t[1], p.t[2], p.t[3]],
            im: p.im,
            it: [p.it[0] - d[0], p.it[1] - d[1], 0.0, 0.0],
        }
    }

    /// The alpha the fades around clip record `clip` multiply by now, their transitions at the time last set
    /// (paint.wgsl `fade_of`).
    pub(crate) fn fade_now(&self, clip: u32) -> f32 {
        let clips = &self.cpu_clips;
        let mut a = 1.0;
        let mut k = clips.get(clip as usize).map_or(0, |c| c.alpha);
        while k != 0 && a > 0.0 {
            let Some(r) = clips.get(k as usize) else { break };
            let mut o = r.rect[0];
            let t = r.flags >> 16;
            if t != 0
                && let Some(AnimatedValue::Opacity(v)) = self.track_value(t)
            {
                o = v.clamp(0.0, 1.0);
            }
            a *= o;
            k = clips.get(r.parent as usize).map_or(0, |c| c.alpha);
        }
        a
    }

    /// Track record `k`'s value at the time last set: a track's, or the track a binding names.
    fn track_value(&self, k: u32) -> Option<AnimatedValue> {
        let n = self.cpu_tracks.len() as u32;
        let track = if k <= n {
            k.checked_sub(1)?
        } else {
            self.track_records.get(k as usize)?.head[1].checked_sub(1)?
        };
        Some(self.cpu_tracks.get(track as usize)?.at(self.track_time))
    }

    /// How many clip records the fragment shader tests for an instance in clip record `clip` (fades aren't).
    pub(crate) fn clip_depth(&self, clip: u32) -> u32 {
        let mut n = 0;
        let mut i = clip;
        while i != 0 {
            let Some(c) = self.cpu_clips.get(i as usize) else { break };
            if c.flags & FADES == 0 {
                n += 1;
            }
            i = c.parent;
        }
        n
    }

    /// Whether every clip record from `clip` out that isn't a fade passes every pixel of `quad` (whole device
    /// pixels, as [`RenderCore::quad`] gives it) whole, so the shader tests none for what's drawn there: paint.wgsl
    /// `clips_hold`, which the vertex stage works out for every instance but a canvas.
    pub(crate) fn clips_hold(&self, clip: u32, quad: [f32; 4]) -> bool {
        let mut i = clip;
        while i != 0 {
            let Some(c) = self.cpu_clips.get(i as usize) else { break };
            if c.flags & FADES == 0 && !self.clip_holds(c, quad) {
                return false;
            }
            i = c.parent;
        }
        true
    }

    /// paint.wgsl `clip_holds`: whether clip `c` passes every pixel of `b` whole.
    fn clip_holds(&self, c: &ClipRecord, b: [f32; 4]) -> bool {
        if c.radii[3] < 0.0 {
            return false;
        }
        let mut t = [0.0, 0.0];
        if c.xform != 0 {
            let x = self.xform_record(c.xform);
            if x.t[3] != 0.0 {
                return false;
            }
            t = [x.t[0], x.t[1]];
        }
        let (lo, hi) = ([b[0] - t[0], b[1] - t[1]], [b[2] - t[0], b[3] - t[1]]);
        let r = [c.rect[0], c.rect[1], c.rect[0] + c.rect[2], c.rect[1] + c.rect[3]];
        if lo[0] < r[0] || lo[1] < r[1] || hi[0] > r[2] || hi[1] > r[3] {
            return false;
        }
        // Clear of each corner's square: top left, top right, bottom right, bottom left.
        let [tl, tr, br, bl] = c.radii;
        (tl <= 0.0 || lo[0] >= r[0] + tl || lo[1] >= r[1] + tl)
            && (tr <= 0.0 || hi[0] <= r[2] - tr || lo[1] >= r[1] + tr)
            && (br <= 0.0 || hi[0] <= r[2] - br || hi[1] <= r[3] - br)
            && (bl <= 0.0 || lo[0] >= r[0] + bl || hi[1] <= r[3] - bl)
    }
}

/// A gradient's clear end this far out or more is taken as none: it's infinite (paint.wgsl `REACH_FAR`).
const REACH_FAR: f32 = 1e30;

/// The part of bounds `b` (x0, y0, x1, y1) a linear or radial fill gradient with a ramp can color, as
/// paint.wgsl's `gradient_reach` cuts its quad to: where its t is between the ramp's clear ends ([`strip::clear`]),
/// a unit's margin round it. One without a ramp, repeating, or tiled across or down, colors all of `b`.
pub(crate) fn gradient_reach(kind: u32, cold: &Cold, stops: &[StopRecord], b: [f32; 4]) -> [f32; 4] {
    let flags = cold.aux1[0];
    if flags & GRADIENT_RAMP == 0 || flags & (REPEATING | TILE_X | TILE_Y | TILE_GAPS) != 0 {
        return b;
    }
    let Some(clear) = stops.get((cold.stops + cold.flags) as usize) else {
        return b;
    };
    let (lo, hi) = (clear.offset, f32::from_bits(clear.color));
    let a0 = cold.aux0;
    let mut r = [b[2], b[3], b[0], b[1]];
    let mut take = |q: [f32; 2]| r = [r[0].min(q[0]), r[1].min(q[1]), r[2].max(q[0]), r[3].max(q[1])];
    if kind == RADIAL {
        if !(hi < REACH_FAR && a0[2] > 0.0 && a0[3] > 0.0) {
            return b;
        }
        let e = [a0[2] * hi.max(0.0), a0[3] * hi.max(0.0)];
        take([a0[0] - e[0], a0[1] - e[1]]);
        take([a0[0] + e[0], a0[1] + e[1]]);
    } else {
        let d = [a0[2] - a0[0], a0[3] - a0[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        if !(len2 > 0.0 && (hi < REACH_FAR || lo > -REACH_FAR)) {
            return b;
        }
        let t = |p: [f32; 2]| ((p[0] - a0[0]) * d[0] + (p[1] - a0[1]) * d[1]) / len2;
        let corners = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
        for i in 0..4 {
            let (a, c) = (corners[i], corners[(i + 1) % 4]);
            let (ta, tc) = (t(a), t(c));
            if ta >= lo && ta <= hi {
                take(a);
            }
            for l in [lo, hi] {
                if l.abs() < REACH_FAR && (ta - l) * (tc - l) < 0.0 {
                    let f = (l - ta) / (tc - ta);
                    take([a[0] + (c[0] - a[0]) * f, a[1] + (c[1] - a[1]) * f]);
                }
            }
        }
    }
    let r = [
        (r[0] - 1.0).max(b[0]),
        (r[1] - 1.0).max(b[1]),
        (r[2] + 1.0).min(b[2]),
        (r[3] + 1.0).min(b[3]),
    ];
    [r[0], r[1], r[2].max(r[0]), r[3].max(r[1])]
}
