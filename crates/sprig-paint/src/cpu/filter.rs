//! `filter` on the CPU ([`Cmd::PushFilter`]): what's inside draws into a layer, which the steps run over and the
//! result composites through the clips and fades around it. `backdrop-filter` ([`Cmd::Backdrop`]) runs them over
//! a copy of what's under it. The GPU renderer runs the same steps as passes; this
//! is what they're held to.

use std::sync::Arc;

use super::*;
use crate::filter::{FilterStep, apply_matrix, blur_reach, blur_weight, filter_reach, mul_matrix, shadow_matrix};

/// What a filter's layer set aside while it's open: the clips and fade around it, which its result composites
/// through (what's inside is clipped only to as far as the steps reach past them).
pub(crate) struct FilterLayer {
    steps: Arc<[FilterStep]>,
    /// How much the transform it opened in scales distances: its steps' lengths grow with it.
    scale: f32,
    clips: Vec<Clip>,
    alpha: f32,
    /// What was drawn around it before it opened.
    drawn: Option<Region>,
}

impl Raster {
    pub(crate) fn push_filter(&mut self, steps: &Arc<[FilterStep]>) {
        let scale = self.xf().scale;
        let reach = filter_reach(steps) * scale;
        let clips = std::mem::take(&mut self.clips);
        if let Some(outer) = clips.last() {
            let b = outer.bounds;
            let e = [b[0] - reach, b[1] - reach, b[2] + reach, b[3] + reach];
            self.clips.push(Clip {
                shape: ClipShape::Rect(RRect::new(
                    crate::Rect::new(e[0], e[1], e[2] - e[0], e[3] - e[1]),
                    [0.0; 4],
                )),
                xf: Xf::IDENTITY,
                bounds: e,
            });
        }
        let alpha = std::mem::replace(&mut self.alpha, 1.0);
        let drawn = self.drawn.replace(None);
        let px = self.new_layer();
        self.layers.push(Layer {
            px,
            opacity: 1.0,
            mask: LayerMask::None,
            filter: Some(Box::new(FilterLayer {
                steps: steps.clone(),
                scale,
                clips,
                alpha,
                drawn,
            })),
        });
    }

    /// Closes the innermost filter: runs its steps over its layer and composites the result.
    pub(crate) fn pop_filter(&mut self) {
        if self.layers.len() < 2 || !matches!(self.layers.last(), Some(l) if l.filter.is_some()) {
            return;
        }
        let mut top = self.layers.pop().expect("a filter's layer");
        let f = top.filter.take().expect("a filter");
        self.clips = f.clips;
        self.alpha = f.alpha;
        // Where what the steps so far made isn't transparent, inside the limit: they run only there, growing it as
        // far as they reach, and read transparent pixels everywhere else, as they would running everywhere.
        let Some(area) = self.drawn.replace(f.drawn) else {
            self.keep(top);
            return;
        };
        let (cur, area, m) = self.run_steps(std::mem::take(&mut top.px), area, &f.steps, f.scale);
        self.drawn.set(Region::union(self.drawn.get(), Some(area)));
        self.composite(&cur, area, m);
        top.px = cur;
        self.keep(top);
    }

    /// Draws what's under `rect` so far in this layer, run through `steps`, over itself in `rect` through the
    /// clips and fade ([`Cmd::Backdrop`]). The steps read as far around it as they reach, inside the limit.
    pub(crate) fn backdrop(&mut self, rect: &crate::Rect, steps: &[FilterStep]) {
        let Some(out) = self.region([rect.x, rect.y, rect.right(), rect.bottom()]) else {
            return;
        };
        let scale = self.xf().scale;
        let (w, h, l) = (self.w, self.h, self.limit);
        let read = out.grown(filter_reach(steps) * scale, w, h);
        let read = Region {
            x0: read.x0.max(l.x0),
            y0: read.y0.max(l.y0),
            x1: read.x1.min(l.x1),
            y1: read.y1.min(l.y1),
        };
        let src = self.new_layer();
        let src = copy_region(src, &self.layers.last().expect("base layer").px, w, read);
        let (cur, _, m) = self.run_steps(src, read, steps, scale);
        self.composite(&cur, out, m);
        self.spare.push(cur);
    }

    /// `px`, run through `color` steps first and `m` last, over the layer below in `area`, through the clips
    /// and fade.
    fn composite(&mut self, px: &[[f32; 4]], area: Region, m: Option<[f32; 16]>) {
        let (w, alpha) = (self.w, self.alpha);
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let c = px[y * w + x];
                let c = m.map_or(c, |m| apply_matrix(&m, c));
                if c[3] > 0.0 {
                    let cov = alpha * self.clip_coverage(x, y);
                    if cov > 0.0 {
                        blend(&mut self.layers.last_mut().expect("base layer").px[y * w + x], c, cov);
                    }
                }
            }
        }
    }

    /// Runs `steps` (their lengths times `scale`) over `cur`, transparent outside `area`: what they made, where
    /// it isn't transparent, and the matrix still to apply to it (as the GPU's composite does).
    fn run_steps(
        &mut self,
        mut cur: Vec<[f32; 4]>,
        mut area: Region,
        steps: &[FilterStep],
        scale: f32,
    ) -> (Vec<[f32; 4]>, Region, Option<[f32; 16]>) {
        let (w, h, l) = (self.w, self.h, self.limit);
        let within = |r: Region| Region {
            x0: r.x0.max(l.x0),
            y0: r.y0.max(l.y0),
            x1: r.x1.min(l.x1),
            y1: r.y1.min(l.y1),
        };
        let mut m: Option<[f32; 16]> = None;
        for step in steps {
            match *step {
                FilterStep::Blur(sigma) => {
                    area = within(area.grown(blur_reach(sigma * scale) as f32, w, h));
                    cur = self.blurred(cur, sigma * scale, area);
                }
                FilterStep::Matrix(n) => m = Some(m.map_or(n, |m| mul_matrix(&n, &m))),
                FilterStep::Shadow { offset, sigma, color } => {
                    let source = self.new_layer();
                    let mut source = copy_region(source, &cur, w, area);
                    let reach = blur_reach(sigma * scale) as f32;
                    source = self.blurred(source, sigma * scale, within(area.grown(reach, w, h)));
                    let shadow = mul_matrix(&shadow_matrix(color), &m.unwrap_or(crate::filter::IDENTITY_MATRIX));
                    // Moved by whole pixels, as the GPU moves it.
                    let [dx, dy] = offset.map(|v| (v * scale).round());
                    area = within(area.grown(dx.abs().max(dy.abs()) + reach, w, h));
                    let mut out = self.new_layer();
                    for y in area.y0..area.y1 {
                        let sy = y as f32 - dy;
                        for x in area.x0..area.x1 {
                            let sx = x as f32 - dx;
                            let mut d = [0.0; 4];
                            if sx >= l.x0 as f32 && sy >= l.y0 as f32 && sx < l.x1 as f32 && sy < l.y1 as f32 {
                                let s = source[sy as usize * w + sx as usize];
                                if s[3] > 0.0 {
                                    blend(&mut d, apply_matrix(&shadow, s), 1.0);
                                }
                            }
                            let c = cur[y * w + x];
                            let c = m.map_or(c, |m| apply_matrix(&m, c));
                            blend(&mut d, c, 1.0);
                            out[y * w + x] = d;
                        }
                    }
                    self.spare.push(source);
                    self.spare.push(std::mem::replace(&mut cur, out));
                    m = None;
                }
            }
        }
        (cur, area, m)
    }

    /// `px` blurred by `sigma` inside the limit, along x then y, reading transparent outside it (as the GPU's two
    /// passes do), in a layer of its own; `px`'s memory is kept for the next. Only `area` is worked out: it holds
    /// every pixel the blur makes that isn't transparent.
    fn blurred(&mut self, px: Vec<[f32; 4]>, sigma: f32, area: Region) -> Vec<[f32; 4]> {
        let r = blur_reach(sigma) as i32;
        if r == 0 {
            return px;
        }
        let weights: Vec<f32> = (-r..=r).map(|i| blur_weight(i, sigma)).collect();
        let total: f32 = weights.iter().sum();
        let (w, l) = (self.w, self.limit);
        let mut across = self.new_layer();
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let mut acc = [0.0f32; 4];
                for (k, wt) in weights.iter().enumerate() {
                    let sx = x as i32 + k as i32 - r;
                    if sx >= l.x0 as i32 && sx < l.x1 as i32 {
                        let s = px[y * w + sx as usize];
                        for c in 0..4 {
                            acc[c] += wt * s[c];
                        }
                    }
                }
                across[y * w + x] = acc.map(|v| v / total);
            }
        }
        let mut down = px;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let mut acc = [0.0f32; 4];
                for (k, wt) in weights.iter().enumerate() {
                    let sy = y as i32 + k as i32 - r;
                    if sy >= l.y0 as i32 && sy < l.y1 as i32 {
                        let s = across[sy as usize * w + x];
                        for c in 0..4 {
                            acc[c] += wt * s[c];
                        }
                    }
                }
                down[y * w + x] = acc.map(|v| v / total);
            }
        }
        self.spare.push(across);
        down
    }
}

/// `src`'s pixels inside `l` copied into `dst`.
fn copy_region(mut dst: Vec<[f32; 4]>, src: &[[f32; 4]], w: usize, l: Region) -> Vec<[f32; 4]> {
    for y in l.y0..l.y1 {
        dst[y * w + l.x0..y * w + l.x1].copy_from_slice(&src[y * w + l.x0..y * w + l.x1]);
    }
    dst
}
