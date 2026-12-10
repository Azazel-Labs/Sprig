//! `filter` ([`Cmd::PushFilter`]) as passes: what's inside draws into a pass of its own; a blur is two more, along
//! x then y ([`BLUR`]); a drop shadow is a pass that composites the shadow and then what it's under; the result
//! composites into the pass the filter is in, through the clips and fades around it. Color matrices aren't passes:
//! the composite that reads a pass applies the matrix still to come ([`LAYER_MATRIX`]), as linear steps commute.
//! Each pass covers what it draws, and no more than what can still reach the clips the result shows in.

use super::*;
use sprig_paint::{FilterStep, blur_reach, filter_reach, mul_matrix, shadow_matrix};

/// A filter open while building: its steps, how much the transform it opened in scales distances, and the clip
/// it opened in (what its result composites through).
pub(crate) struct FilterOpen {
    pub(crate) steps: Arc<[FilterStep]>,
    pub(crate) scale: f32,
    pub(crate) clip: u32,
}

/// Whole page pixels grown by `by` each way.
fn grow(b: [i32; 4], by: i32) -> [i32; 4] {
    [
        b[0].saturating_sub(by),
        b[1].saturating_sub(by),
        b[2].saturating_add(by),
        b[3].saturating_add(by),
    ]
}

fn rect_of(b: [i32; 4]) -> [f32; 4] {
    [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32]
}

fn empty_px(b: [i32; 4]) -> bool {
    b[2] <= b[0] || b[3] <= b[1]
}

/// A matrix as the cold record a [`LAYER_MATRIX`] composite names: its rows in `radii`, `aux0`, `aux1` and the
/// four words after (f32 bits where they're words).
fn matrix_cold(m: &[f32; 16]) -> Cold {
    Cold {
        radii: [m[0], m[1], m[2], m[3]],
        aux0: [m[4], m[5], m[6], m[7]],
        aux1: [m[8].to_bits(), m[9].to_bits(), m[10].to_bits(), m[11].to_bits()],
        param: m[12],
        stops: m[13].to_bits(),
        tracks: m[14].to_bits(),
        flags: m[15].to_bits(),
    }
}

impl Build {
    /// Opens a filter: a pass for what's inside, which is clipped only to as far as the steps reach past the
    /// clips around (they clip the result), and isn't faded by the fades around (they fade the result).
    pub(crate) fn push_filter(&mut self, steps: &Arc<[FilterStep]>) {
        // Its passes are where it is now: a transition can't move what's inside alone.
        self.pin_motions();
        self.bounds_through_transforms();
        let scale = self.xf().scale;
        let reach = filter_reach(steps) * scale;
        let parent = self.passes[self.open.last().expect("the root pass is open").0].bounds;
        let c = intersect(self.clip_bounds(), parent.map(|v| v as f32));
        let e = [c[0] - reach, c[1] - reach, c[2] + reach, c[3] + reach];
        let outer = self.clip;
        self.clips.push(ClipRecord {
            rect: [e[0], e[1], (e[2] - e[0]).max(0.0), (e[3] - e[1]).max(0.0)],
            radii: [0.0; 4],
            bounds: e,
            parent: 0,
            xform: 0,
            alpha: 0,
            flags: 0,
        });
        self.clip = self.clips.len() as u32 - 1;
        let index = self.passes.len();
        let items = self.item_pool.pop().unwrap_or_default();
        self.passes.push(Pass {
            bounds: parent,
            items,
            composited: false,
            target: 0,
            offset: [0; 2],
        });
        self.open.push((index, 1.0, [0.0; 4], self.records.len()));
        self.filters.push(FilterOpen {
            steps: steps.clone(),
            scale,
            clip: outer,
        });
    }

    /// Closes the innermost filter: runs its steps as passes and composites the result.
    pub(crate) fn pop_filter(&mut self) {
        let Some(f) = self.filters.pop() else { return };
        let (index, _, drawn, _) = self.open.pop().expect("a filter's pass is open");
        self.clip = f.clip;
        if is_empty(drawn) {
            return;
        }
        // Where the result can show, and how far each step and those after it reach.
        let Some(view) = self.clip_pass_bounds() else { return };
        let s = f.scale;
        let reaches: Vec<i32> = f
            .steps
            .iter()
            .map(|step| (filter_reach(std::slice::from_ref(step)) * s).ceil() as i32)
            .collect();
        let after = |k: usize| reaches[k..].iter().sum::<i32>();
        let content = [
            drawn[0].floor() as i32,
            drawn[1].floor() as i32,
            drawn[2].ceil() as i32,
            drawn[3].ceil() as i32,
        ];
        let b = intersect_px(content, grow(view, after(0)));
        if empty_px(b) {
            return;
        }
        self.passes[index].bounds = b;
        self.passes[index].composited = true;
        self.layer_texels += texels(b);
        let (mut cur, mut cur_b) = (index, b);
        let mut m: Option<[f32; 16]> = None;
        for (k, step) in f.steps.iter().enumerate() {
            match *step {
                FilterStep::Blur(sigma) => {
                    let Some(out) = self.blur(cur, cur_b, sigma * s, grow(view, after(k)), grow(view, after(k + 1)))
                    else {
                        return;
                    };
                    (cur, cur_b) = out;
                }
                FilterStep::Matrix(n) => m = Some(m.map_or(n, |m| mul_matrix(&n, &m))),
                FilterStep::Shadow { offset, sigma, color } => {
                    let limit = grow(view, after(k));
                    let Some((src, src_b)) = self.blur(cur, cur_b, sigma * s, limit, limit) else {
                        return;
                    };
                    // Moved by whole pixels, so it reads its pass texel for texel (as cpu.rs does).
                    let [dx, dy] = offset.map(|v| (v * s).round());
                    let r = rect_of(src_b);
                    let shifted = [r[0] + dx, r[1] + dy, r[2], r[3]];
                    let moved = [
                        shifted[0].floor() as i32,
                        shifted[1].floor() as i32,
                        (shifted[0] + shifted[2]).ceil() as i32,
                        (shifted[1] + shifted[3]).ceil() as i32,
                    ];
                    let both = [
                        cur_b[0].min(moved[0]),
                        cur_b[1].min(moved[1]),
                        cur_b[2].max(moved[2]),
                        cur_b[3].max(moved[3]),
                    ];
                    let d_b = intersect_px(both, grow(view, after(k + 1)));
                    if empty_px(d_b) {
                        return;
                    }
                    let d = self.open_pass(Some(d_b));
                    self.passes[d].composited = true;
                    self.layer_texels += texels(d_b);
                    let saved = self.clip;
                    self.clip = 0;
                    let shadow = mul_matrix(&shadow_matrix(color), &m.unwrap_or(sprig_paint::IDENTITY_MATRIX));
                    self.layer_composite(src, shifted, Some(shadow));
                    self.layer_composite(cur, rect_of(cur_b), m);
                    self.clip = saved;
                    self.open.pop();
                    (cur, cur_b, m) = (d, d_b, None);
                }
            }
        }
        self.layer_composite(cur, rect_of(cur_b), m);
    }

    /// Pass `src`, whose whole page pixels are `src_b`, blurred by `sigma`: along x into a pass inside `across`,
    /// then along y into one inside `down`. The last pass and its pixels, or `None` when they're nothing.
    fn blur(
        &mut self,
        src: usize,
        src_b: [i32; 4],
        sigma: f32,
        across: [i32; 4],
        down: [i32; 4],
    ) -> Option<(usize, [i32; 4])> {
        let r = blur_reach(sigma) as i32;
        if r == 0 {
            return Some((src, src_b));
        }
        let a_b = intersect_px([src_b[0] - r, src_b[1], src_b[2] + r, src_b[3]], across);
        if empty_px(a_b) {
            return None;
        }
        let a = self.blur_pass(src, src_b, a_b, sigma, false);
        let d_b = intersect_px([a_b[0], a_b[1] - r, a_b[2], a_b[3] + r], down);
        if empty_px(d_b) {
            return None;
        }
        Some((self.blur_pass(a, a_b, d_b, sigma, true), d_b))
    }

    /// A pass over `bounds` holding one [`BLUR`] of pass `src` (over `src_b`) along x, or y when `down`.
    fn blur_pass(&mut self, src: usize, src_b: [i32; 4], bounds: [i32; 4], sigma: f32, down: bool) -> usize {
        let pass = self.open_pass(Some(bounds));
        self.passes[pass].composited = true;
        self.layer_texels += texels(bounds);
        let saved = self.clip;
        self.clip = 0;
        let rect = rect_of(bounds);
        let instance = self.hot.len() as u32;
        self.push(
            Instance {
                kind: BLUR,
                rect,
                aux0: rect_of(src_b),
                param: sigma,
                flags: if down { BLUR_DOWN } else { 0 },
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.composite(PassItem::Layer(src, instance), instance);
        self.clip = saved;
        self.open.pop();
        pass
    }

    /// Composites pass `pass` over page rectangle `rect` (x, y, width, height) into the current pass, through
    /// matrix `m` when there's one, in the current clip.
    fn layer_composite(&mut self, pass: usize, rect: [f32; 4], m: Option<[f32; 16]>) {
        let (flags, stops) = match m {
            Some(m) => {
                self.colds.push(matrix_cold(&m));
                (LAYER_MATRIX, self.colds.len() as u32 - 1)
            }
            None => (0, 0),
        };
        let instance = self.hot.len() as u32;
        self.push(
            Instance {
                kind: LAYER,
                rect,
                param: 1.0,
                flags,
                stops,
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.composite(PassItem::Layer(pass, instance), instance);
    }
}
