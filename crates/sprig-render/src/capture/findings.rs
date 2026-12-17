//! Findings: what a captured frame spends that it needn't, found by checks over the capture alone, each phrased as
//! what to change and ranked by what it's estimated to cost a frame.
//!
//! GPU findings are counted in plain fill fragments ([`Draw::cost`]), CPU ones in the milliseconds the frame
//! history measured. They're ranked together by a rough exchange rate, [`FRAGMENT_NANOS`]: it orders them, it
//! doesn't say what a GPU takes (time a capture on one for that).
//!
//! What the renderer already skips costs nothing and isn't found: plain clips the shader passes over, draws hidden
//! under a big opaque rectangle, and layers it keeps while nothing in them changes ([`Draw::left_out`]). Only what
//! it still spends is.

use super::*;
use sprig_document::{Fallback, NO_ELEMENT, PaintPath};

/// What a plain fill fragment is taken to cost, in nanoseconds, to rank GPU findings against CPU ones: about a
/// mid-range GPU's rate for Sprig's shader.
pub const FRAGMENT_NANOS: f64 = 0.2;

/// A pixel shaded this many times or more, on average over a tile, is overdrawn.
pub const OVERDRAW_LIMIT: f64 = 6.0;

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    /// A clip that trims none of what it clips: every fragment tests it for nothing.
    IdleClip,
    /// A draw a later opaque draw hides whole.
    Covered,
    /// An offscreen layer the renderer draws again every frame, though nothing in it changed.
    UnchangedLayer,
    /// A gradient over much of the frame that's mostly transparent.
    TransparentGradient,
    /// A box shadow whose blur spreads its quad far past its box.
    HugeShadow,
    /// The frame's display list built again whole (or the renderer's records), and why.
    FullRebuild,
    /// Text laid out again frame after frame.
    TextReshaped,
    /// A region whose pixels are shaded many times over.
    Overdraw,
}

impl FindingKind {
    pub fn name(self) -> &'static str {
        match self {
            FindingKind::IdleClip => "idle clip",
            FindingKind::Covered => "covered draw",
            FindingKind::UnchangedLayer => "unchanged layer",
            FindingKind::TransparentGradient => "transparent gradient",
            FindingKind::HugeShadow => "huge shadow",
            FindingKind::FullRebuild => "full rebuild",
            FindingKind::TextReshaped => "text reshaped",
            FindingKind::Overdraw => "overdraw",
        }
    }
}

/// One finding: what to change, why, what it costs and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: FindingKind,
    /// What to change, in a line, and the numbers behind it.
    pub title: String,
    pub detail: String,
    /// What it costs a frame: GPU work in plain fill fragments, and CPU milliseconds.
    pub gpu: f64,
    pub cpu_ms: f64,
    /// The draws ([`DrawTable::draws`]) and elements ([`PageCapture::elements`]) it's about.
    pub draws: Vec<u32>,
    pub elements: Vec<u32>,
}

impl Finding {
    /// What it's estimated to cost a frame, in microseconds, to rank it (see [`FRAGMENT_NANOS`]).
    pub fn estimate_us(&self) -> f64 {
        self.gpu * FRAGMENT_NANOS / 1000.0 + self.cpu_ms * 1000.0
    }
}

/// Whether a GPU finding is worth showing: it costs at least this many fragments and this share of the frame.
const MIN_FRAGMENTS: f64 = 512.0;
const MIN_SHARE: f64 = 0.002;

impl FrameCapture {
    /// Every check's findings, costliest first.
    ///
    /// ```
    /// use sprig_document::{Document, Viewport};
    /// use sprig_render::capture::{FindingKind, FrameCapture};
    ///
    /// // Too small for the renderer to leave what's under it out (a big one it does: that isn't found).
    /// let html = r#"<body style="margin: 0"><div style="width: 100px; height: 100px; background: red"></div>
    ///     <div style="position: absolute; top: 0; width: 120px; height: 120px; background: blue"></div></body>"#;
    /// let mut doc = Document::from_html("page.html", html);
    /// let viewport = Viewport { width: 320.0, height: 320.0, auto_height: false };
    /// let capture = FrameCapture::next_frame(&mut doc, viewport, 1.0);
    /// assert!(capture.findings().iter().any(|f| f.kind == FindingKind::Covered));
    /// ```
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        self.idle_clips(&mut out);
        self.covered(&mut out);
        self.unchanged_layers(&mut out);
        self.gradients_and_shadows(&mut out);
        self.rebuilds(&mut out);
        self.reshaped_text(&mut out);
        self.overdrawn(&mut out);
        let floor = MIN_FRAGMENTS.max(self.table.cost() * MIN_SHARE);
        out.retain(|f| f.cpu_ms > 0.0 || f.gpu >= floor);
        out.sort_by(|a, b| b.estimate_us().total_cmp(&a.estimate_us()).then(a.kind.cmp(&b.kind)));
        out
    }

    /// The element command `cmd` draws for, as an index, if any.
    fn element_index(&self, cmd: u32) -> Option<u32> {
        let &e = self.page.cmd_elements.get(cmd as usize)?;
        (e != NO_ELEMENT).then_some(e)
    }

    /// An element's label, or what stands in for one.
    fn label(&self, element: Option<u32>) -> String {
        element
            .and_then(|e| self.page.elements.get(e as usize))
            .map_or_else(|| "(no element)".into(), |e| format!("`{}`", e.label))
    }

    /// Where an element's declaration of `part`, or else of a property whose name contains it, was written, if
    /// captured.
    fn declared(&self, element: Option<u32>, part: &str) -> Option<String> {
        let e = self.page.elements.get(element? as usize)?;
        let d = (e.declarations.iter().find(|d| d.property == part))
            .or_else(|| e.declarations.iter().find(|d| d.property.contains(part)))?;
        Some(format!("`{}` ({})", d.text, d.site))
    }

    fn idle_clips(&self, out: &mut Vec<Finding>) {
        // By clip record: the draws it's tested for, those it trims, and what its idle tests cost.
        let mut by_clip: Vec<(u32, u32, f64, Vec<u32>)> = vec![(0, 0, 0.0, Vec::new()); self.table.clips.len()];
        // What the renderer leaves out tests nothing, nor does a draw every clip of which holds it whole, and plain
        // clips aren't tested.
        for (i, d) in (self.table.draws.iter().enumerate()).filter(|(_, d)| d.drawn() && d.clip_depth > 0) {
            for (c, info) in self.table.clip_chain(d.clip) {
                if !info.tested() {
                    continue;
                }
                let e = &mut by_clip[c as usize];
                e.0 += 1;
                if info.holds(d.raw) {
                    e.2 += d.fragments as f64 * CLIP_TEST_WEIGHT;
                    e.3.push(i as u32);
                } else {
                    e.1 += 1;
                }
            }
        }
        // A clip trimming nothing, grouped by the command that pushed it.
        let mut by_cmd: FastMap<u32, Finding> = FastMap::default();
        for (c, (tested, trimmed, cost, draws)) in by_clip.into_iter().enumerate() {
            let info = &self.table.clips[c];
            if tested == 0 || trimmed > 0 || info.cmd == NONE {
                continue;
            }
            let element = self.element_index(info.cmd);
            let f = by_cmd.entry(info.cmd).or_insert_with(|| {
                let what = self
                    .declared(element, "overflow")
                    .or_else(|| self.declared(element, "clip"))
                    .unwrap_or_else(|| format!("its {} clip", info.kind.name()));
                Finding {
                    kind: FindingKind::IdleClip,
                    title: format!("Remove the clip on {}: it trims nothing", self.label(element)),
                    detail: format!(
                        "{what} is tested by every fragment of the {tested} draws inside it, and every one lies \
                         wholly inside it."
                    ),
                    gpu: 0.0,
                    cpu_ms: 0.0,
                    draws: Vec::new(),
                    elements: element.into_iter().collect(),
                }
            });
            f.gpu += cost;
            f.draws.extend(draws);
        }
        let mut found: Vec<Finding> = by_cmd.into_values().collect();
        found.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
        out.extend(found);
    }

    fn covered(&self, out: &mut Vec<Finding>) {
        let draws = &self.table.draws;
        let mut found: FastMap<(u32, u32), Finding> = FastMap::default();
        // What the renderer already leaves out (hidden under a big opaque rectangle, or in a layer it keeps) costs
        // nothing: only what it still draws is found.
        for (i, d) in draws.iter().enumerate() {
            if !d.drawn() || d.fragments == 0 || self.table.passes.iter().any(|p| p.index == d.pass && p.backdrops > 0)
            {
                continue;
            }
            let cover = draws[i + 1..].iter().enumerate().find(|(_, o)| {
                o.pass == d.pass
                    && o.drawn()
                    && o.opaque
                    && o.quad[0] <= d.quad[0]
                    && o.quad[1] <= d.quad[1]
                    && o.quad[2] >= d.quad[2]
                    && o.quad[3] >= d.quad[3]
            });
            let Some((j, o)) = cover else { continue };
            let (under, over) = (self.element_index(d.cmd), self.element_index(o.cmd));
            let f = found.entry((d.cmd, o.cmd)).or_insert_with(|| Finding {
                kind: FindingKind::Covered,
                title: format!(
                    "Drop what {} draws under {}: it's hidden",
                    self.label(under),
                    self.label(over)
                ),
                detail: String::new(),
                gpu: 0.0,
                cpu_ms: 0.0,
                draws: Vec::new(),
                elements: under.into_iter().chain(over).collect(),
            });
            f.gpu += d.cost();
            f.draws.push(i as u32);
            if !f.draws.contains(&((i + 1 + j) as u32)) {
                f.draws.push((i + 1 + j) as u32);
            }
        }
        for f in found.values_mut() {
            let n = f.draws.len() - 1;
            f.detail = format!(
                "{n} of its draws are wholly under an opaque fill drawn later: their {:.0} fragments never show, \
                 and the renderer still draws them (it leaves out only what big plain rectangles hide). Remove the \
                 background (or the element), or make the one on top not opaque if it should show.",
                f.gpu
            );
        }
        let mut found: Vec<Finding> = found.into_values().collect();
        found.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
        out.extend(found);
    }

    fn unchanged_layers(&self, out: &mut Vec<Finding>) {
        let list = &self.page.list.list;
        let record = self.page.record();
        let detail = self.page.detail.as_ref();
        let quiet = record.is_some_and(|r| r.changed == 0 && !r.resized && r.path <= PaintPath::Scroll);
        let animated = |cmd: u32| list.animated.binary_search_by_key(&cmd, |&(c, _)| c).is_ok();
        // A layer the renderer keeps while nothing in it changes costs nothing: only one it draws again each frame
        // anyway is found.
        for p in &self.table.passes {
            if p.target == 0 || p.kept {
                continue;
            }
            let Some((ci, composite)) = self.table.draws.iter().enumerate().find(|(_, d)| d.source == p.index) else {
                continue;
            };
            let inside: Vec<(usize, &Draw)> = self
                .table
                .draws
                .iter()
                .enumerate()
                .filter(|(_, d)| d.pass == p.index)
                .collect();
            if inside.is_empty() || inside.iter().any(|(_, d)| d.cmd != NONE && animated(d.cmd)) {
                continue;
            }
            let unchanged = match detail {
                Some(detail) => inside.iter().all(|(_, d)| {
                    self.element_index(d.cmd).is_none_or(|e| {
                        !detail.repainted.contains(&e)
                            && !detail.scrolled.contains(&e)
                            && !detail.translated.contains(&e)
                    })
                }),
                None => quiet,
            };
            if !unchanged {
                continue;
            }
            let element = self.element_index(composite.cmd);
            let gpu = inside.iter().map(|(_, d)| d.cost()).sum::<f64>() + composite.cost();
            // A 3D transform draws flat into a layer, then projects it: the layer goes with the transform.
            let projected = matches!(
                list.cmds.get(composite.cmd as usize),
                Some(Cmd::PushProjection(_) | Cmd::PopProjection)
            );
            let why = if projected {
                self.declared(element, "transform")
            } else {
                self.declared(element, "isolation")
                    .or_else(|| self.declared(element, "opacity"))
                    .or_else(|| self.declared(element, "filter"))
            };
            let (title, advice) = match projected {
                true => (
                    format!(
                        "Check {} needs its 3D transform: its projected layer is drawn again every frame",
                        self.label(element)
                    ),
                    "Move that out of the transformed group, or with a 2D transform (or none) its draws go \
                     straight into the frame. Keep it if the perspective is the point.",
                ),
                false => (
                    format!(
                        "Draw {} straight into the frame: its layer is drawn again every frame",
                        self.label(element)
                    ),
                    "Move that out of the group, or drop the layer: keep it only for a group opacity, a filter \
                     or a blend that needs it.",
                ),
            };
            let reason = if p.hosts + p.effects + p.backdrops > 0 {
                "it holds a canvas, an effect or a backdrop, which the renderer draws again each frame"
            } else {
                "something in it follows the clock in the shader, or reads the glyph atlas after it changed"
            };
            let why = why.unwrap_or_else(|| "it".into());
            out.push(Finding {
                kind: FindingKind::UnchangedLayer,
                title,
                detail: format!(
                    "{why} puts its {} draws ({} fragments) in an offscreen layer. Nothing in it changed, but \
                     {reason}, so the renderer can't keep the layer and draws and composites it again. {advice}",
                    inside.len(),
                    p.fragments
                ),
                gpu,
                cpu_ms: 0.0,
                draws: inside.iter().map(|&(i, _)| i as u32).chain([ci as u32]).collect(),
                elements: element.into_iter().collect(),
            });
        }
    }

    fn gradients_and_shadows(&self, out: &mut Vec<Finding>) {
        let pixels = f64::from(self.size.0) * f64::from(self.size.1);
        let list = &self.page.list.list;
        let mut seen = FastMap::default();
        let mut veils: Vec<Veil> = Vec::new();
        for (i, d) in self.table.draws.iter().enumerate() {
            let Some(cmd) = list.cmds.get(d.cmd as usize) else {
                continue;
            };
            if !d.drawn() || seen.insert((d.cmd, d.kind), ()).is_some() {
                continue;
            }
            let element = self.element_index(d.cmd);
            match cmd {
                Cmd::Fill { paint, .. } if d.fragments as f64 >= pixels * 0.25 => {
                    let stops = match paint {
                        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Conic { stops, .. } => stops,
                        Paint::Solid(_) => continue,
                    };
                    let alpha = mean_alpha(stops);
                    if alpha >= 0.25 {
                        continue;
                    }
                    // An element's gradient layers are one finding: one `background` to change.
                    let at = match veils.iter().position(|v| v.element == element) {
                        Some(at) => at,
                        None => {
                            veils.push(Veil {
                                element,
                                ..Veil::default()
                            });
                            veils.len() - 1
                        }
                    };
                    let v = &mut veils[at];
                    v.draws.push(i as u32);
                    v.fragments += d.fragments;
                    v.widest = v.widest.max(d.fragments);
                    v.alpha += f64::from(alpha) * d.fragments as f64;
                    v.gpu += d.cost() * f64::from(1.0 - alpha);
                }
                Cmd::Shadow { shape, sigma, .. } => {
                    let r = shape.rect;
                    let boxed = f64::from(r.w * self.page.scale) * f64::from(r.h * self.page.scale);
                    let spread = area(d.raw) as f64;
                    if d.fragments < 65_536 || spread < boxed.max(1.0) * 4.0 {
                        continue;
                    }
                    let what = self
                        .declared(element, "box-shadow")
                        .unwrap_or_else(|| "its box-shadow".into());
                    out.push(Finding {
                        kind: FindingKind::HugeShadow,
                        title: format!(
                            "Make the shadow on {} smaller: its blur spreads it far past its box",
                            self.label(element)
                        ),
                        detail: format!(
                            "{what} blurs by {:.0}px, so its quad covers {:.0}x its box ({} fragments, each \
                             evaluating the blur). A smaller blur or spread, or a shadow on a smaller box, shades \
                             a fraction of that.",
                            sigma * 2.0,
                            spread / boxed.max(1.0),
                            d.fragments
                        ),
                        gpu: d.cost() - boxed.min(d.fragments as f64) * d.cost_per_fragment(),
                        cpu_ms: 0.0,
                        draws: vec![i as u32],
                        elements: element.into_iter().collect(),
                    });
                }
                _ => {}
            }
        }
        for v in veils {
            let alpha = v.alpha / (v.fragments.max(1) as f64);
            let what = self
                .declared(v.element, "background")
                .unwrap_or_else(|| "a gradient".into());
            let layers = if v.draws.len() > 1 {
                format!("{} gradient layers", v.draws.len())
            } else {
                "a gradient".into()
            };
            out.push(Finding {
                kind: FindingKind::TransparentGradient,
                title: format!(
                    "Shrink the gradient on {} to where it shows: it's {:.0}% transparent",
                    self.label(v.element),
                    (1.0 - alpha) * 100.0
                ),
                detail: format!(
                    "{what} paints {layers} over {:.0}% of the frame ({} fragments) at an average opacity of \
                     {alpha:.2}. Draw it only where it's visible (a smaller box, or `background-size` and \
                     `background-position`), or drop the stops that are transparent.",
                    v.widest as f64 / pixels * 100.0,
                    v.fragments,
                ),
                gpu: v.gpu,
                cpu_ms: 0.0,
                draws: v.draws,
                elements: v.element.into_iter().collect(),
            });
        }
    }

    fn rebuilds(&self, out: &mut Vec<Finding>) {
        // Each reason the history rebuilt for: how often, and what it cost.
        let mut by_reason: Vec<(String, u32, f64, bool)> = Vec::new();
        let n = self.page.history.len();
        let last = n.saturating_sub(1);
        for (i, r) in self.page.history.iter().enumerate() {
            let full = matches!(r.path, PaintPath::Full | PaintPath::Rebuild);
            let render = r.render.and_then(|n| n.fallback);
            if r.fallback == Some(Fallback::FirstFrame) {
                continue;
            }
            let mut add = |reason: String, ms: f64| match by_reason.iter_mut().find(|e| e.0 == reason) {
                Some(e) => {
                    e.1 += 1;
                    e.2 += ms;
                    e.3 |= i == last;
                }
                None => by_reason.push((reason, 1, ms, i == last)),
            };
            if full {
                let why = r.fallback.map_or_else(
                    || format!("the paint stage rebuilt the list ({})", r.path.name()),
                    |f| {
                        let fix = if f.fix().is_empty() {
                            String::new()
                        } else {
                            format!("; {}", f.fix())
                        };
                        format!(
                            "the paint stage rebuilt the list ({}) because {}{fix}",
                            r.path.name(),
                            f.why()
                        )
                    },
                );
                add(why, r.timings.paint.as_secs_f64() * 1000.0);
            }
            if let Some(f) = render {
                let why = RenderFallback::from_name(f).map_or_else(
                    || format!("the renderer rebuilt its records: {f}"),
                    |f| format!("the renderer rebuilt its records: {}", f.why()),
                );
                add(why, 0.0);
            }
        }
        for (reason, count, ms, now) in by_reason {
            out.push(Finding {
                kind: FindingKind::FullRebuild,
                title: if now {
                    "Avoid the full rebuild this frame made".into()
                } else {
                    format!("Avoid the full rebuilds in {count} of the last {n} frames")
                },
                detail: format!(
                    "{count} of the last {n} frames, {:.3} ms of paint each: {reason}",
                    ms / f64::from(count.max(1))
                ),
                gpu: 0.0,
                // This frame's rebuild costs this frame; older ones cost the frames they're spread over.
                cpu_ms: if now {
                    ms / f64::from(count.max(1))
                } else {
                    ms / n.max(1) as f64
                }
                .max(0.001),
                draws: Vec::new(),
                elements: Vec::new(),
            });
        }
    }

    fn reshaped_text(&self, out: &mut Vec<Finding>) {
        let history = &self.page.history;
        let recent = &history[history.len().saturating_sub(30)..];
        if recent.len() < 10 {
            return;
        }
        let reshaped: Vec<_> = recent.iter().filter(|r| r.texts > 0).collect();
        if reshaped.len() * 2 < recent.len() {
            return;
        }
        let ms = reshaped
            .iter()
            .map(|r| r.timings.layout.as_secs_f64() * 1000.0)
            .sum::<f64>()
            / reshaped.len() as f64;
        let texts = reshaped.iter().map(|r| r.texts).max().unwrap_or(0);
        let elements: Vec<u32> = self.page.detail.as_ref().map(|d| d.texts.clone()).unwrap_or_default();
        let who = if elements.is_empty() {
            format!("{texts} text blocks")
        } else {
            elements
                .iter()
                .take(4)
                .map(|&e| self.label(Some(e)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push(Finding {
            kind: FindingKind::TextReshaped,
            title: format!("Stop laying out text every frame: {who}"),
            detail: format!(
                "{} of the last {} frames laid text out again (up to {texts} blocks, {ms:.3} ms of layout a \
                 frame on average). Change text only when what it says changes; for a counter, keep its box's \
                 size fixed (a width and `font-variant-numeric: tabular-nums`) so the layout around it stays.",
                reshaped.len(),
                recent.len()
            ),
            gpu: 0.0,
            cpu_ms: ms.max(0.001),
            draws: Vec::new(),
            elements,
        });
    }

    fn overdrawn(&self, out: &mut Vec<Finding>) {
        const TILE: usize = 32;
        let over = self.overdraw();
        let (w, h) = (over.size.0 as usize, over.size.1 as usize);
        if w == 0 || h == 0 {
            return;
        }
        let (cols, rows) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut hot = vec![false; cols * rows];
        for ty in 0..rows {
            for tx in 0..cols {
                let (x0, y0) = (tx * TILE, ty * TILE);
                let (x1, y1) = ((x0 + TILE).min(w), (y0 + TILE).min(h));
                let sum: u64 = (y0..y1)
                    .flat_map(|y| &over.counts[y * w + x0..y * w + x1])
                    .map(|&c| u64::from(c))
                    .sum();
                hot[ty * cols + tx] = sum as f64 / ((x1 - x0) * (y1 - y0)) as f64 >= OVERDRAW_LIMIT;
            }
        }
        // Joined tiles make a region: its bounds, in pixels.
        let mut seen = vec![false; hot.len()];
        let mut regions = Vec::new();
        for start in 0..hot.len() {
            if !hot[start] || seen[start] {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(t) = stack.pop() {
                let (tx, ty) = (t % cols, t / cols);
                x0 = x0.min(tx);
                y0 = y0.min(ty);
                x1 = x1.max(tx + 1);
                y1 = y1.max(ty + 1);
                let near = [
                    (tx > 0).then(|| t - 1),
                    (tx + 1 < cols).then(|| t + 1),
                    (ty > 0).then(|| t - cols),
                    (ty + 1 < rows).then(|| t + cols),
                ];
                for n in near.into_iter().flatten() {
                    if hot[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            regions.push([x0 * TILE, y0 * TILE, (x1 * TILE).min(w), (y1 * TILE).min(h)]);
        }
        for [x0, y0, x1, y1] in regions {
            let rect = [x0 as f32, y0 as f32, x1 as f32, y1 as f32];
            let pixels = ((x1 - x0) * (y1 - y0)) as f64;
            let shaded: u64 = (y0..y1)
                .flat_map(|y| &over.counts[y * w + x0..y * w + x1])
                .map(|&c| u64::from(c))
                .sum();
            let mean = shaded as f64 / pixels;
            // The draws there, the costliest in it first.
            let mut there: Vec<(u32, f64)> = self
                .table
                .draws
                .iter()
                .enumerate()
                .filter(|(_, d)| d.drawn())
                .filter_map(|(i, d)| {
                    let q = overlap(d.quad, rect)?;
                    Some((i as u32, area(q) as f64 * d.cost_per_fragment()))
                })
                .collect();
            there.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut elements: Vec<u32> = Vec::new();
            for &(i, _) in &there {
                if let Some(e) = self.element_index(self.table.draws[i as usize].cmd)
                    && !elements.contains(&e)
                {
                    elements.push(e);
                }
            }
            let names: Vec<String> = elements.iter().take(4).map(|&e| self.label(Some(e))).collect();
            let gpu = there.iter().map(|d| d.1).sum::<f64>() * (1.0 - 1.0 / mean);
            out.push(Finding {
                kind: FindingKind::Overdraw,
                title: format!(
                    "Thin out the layers over {}x{} px at ({x0}, {y0}): each pixel is shaded {mean:.1} times",
                    x1 - x0,
                    y1 - y0
                ),
                detail: format!(
                    "{} draws overlap there, costliest from {}. Drop backgrounds hidden under others, merge \
                     stacked translucent panels, or keep effects (shadows, blurs) off the busiest area.",
                    there.len(),
                    if names.is_empty() {
                        "no element".into()
                    } else {
                        names.join(", ")
                    }
                ),
                gpu,
                cpu_ms: 0.0,
                draws: there.iter().map(|d| d.0).collect(),
                elements,
            });
        }
    }
}

/// One element's mostly transparent gradients, summed.
#[derive(Default)]
struct Veil {
    element: Option<u32>,
    draws: Vec<u32>,
    fragments: u64,
    widest: u64,
    /// Opacity times fragments, over all its draws.
    alpha: f64,
    gpu: f64,
}

/// A gradient's opacity averaged along it, its stops joined by straight lines.
fn mean_alpha(stops: &[Stop]) -> f32 {
    match stops {
        [] => 0.0,
        [one] => one.color.a,
        _ => {
            let (first, last) = (stops[0], stops[stops.len() - 1]);
            let mut sum =
                first.color.a * first.offset.clamp(0.0, 1.0) + last.color.a * (1.0 - last.offset.clamp(0.0, 1.0));
            for pair in stops.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let span = (b.offset.clamp(0.0, 1.0) - a.offset.clamp(0.0, 1.0)).max(0.0);
                sum += span * (a.color.a + b.color.a) / 2.0;
            }
            sum
        }
    }
}
