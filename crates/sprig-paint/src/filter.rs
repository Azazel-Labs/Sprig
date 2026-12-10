//! `filter`: what an element's drawing passes through as a whole ([`Cmd::PushFilter`](crate::Cmd::PushFilter)), as steps a renderer runs
//! in order.
//!
//! Color functions are each a matrix over premultiplied color, and blurs are Gaussian, so both are linear: they
//! commute, and a run of them between drop shadows is at most one blur (the root of the sum of their variances)
//! and one matrix. A browser clamps color after each function; a run's matrix is clamped once, at its end.

use std::sync::Arc;

use sprig_style::values::{FilterFn, LengthCtx};

use crate::Color;
use crate::decor::px;

/// One step of a filter, in order (see [`Cmd::PushFilter`](crate::Cmd::PushFilter)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterStep {
    /// A Gaussian blur of this standard deviation, in the list's pixels (see [`blur_weight`]).
    Blur(f32),
    /// Each premultiplied color (r, g, b, a) times this matrix, by rows, clamped (see [`apply_matrix`]).
    Matrix([f32; 16]),
    /// What came so far drawn over a shadow of it: its alpha, blurred by `sigma`, in `color`, moved by `offset`.
    Shadow { offset: [f32; 2], sigma: f32, color: Color },
}

impl FilterStep {
    /// The same step at `s` device pixels per CSS pixel.
    pub(crate) fn scaled(&self, s: f32) -> FilterStep {
        match *self {
            FilterStep::Blur(sigma) => FilterStep::Blur(sigma * s),
            FilterStep::Matrix(m) => FilterStep::Matrix(m),
            FilterStep::Shadow { offset, sigma, color } => FilterStep::Shadow {
                offset: [offset[0] * s, offset[1] * s],
                sigma: sigma * s,
                color,
            },
        }
    }
}

/// The furthest a blur of standard deviation `sigma` reaches, in whole pixels: three deviations, at most
/// [`MAX_BLUR_REACH`].
pub fn blur_reach(sigma: f32) -> u32 {
    if sigma.is_nan() || sigma <= 0.0 {
        return 0;
    }
    ((3.0 * sigma).ceil() as u32).min(MAX_BLUR_REACH)
}

/// How far, at most, a blur reaches each way: its kernel has at most twice this and one taps.
pub const MAX_BLUR_REACH: u32 = 512;

/// The weight of a blur's tap `i` pixels from the center, before the taps are scaled to sum to one:
/// `exp(-i² / 2σ²)`. Each pass of a blur sums the [`blur_reach`] taps each side and the center, reading
/// transparent past what it blurs, and divides by the sum of all their weights (the GPU's `BLUR` does the same).
pub fn blur_weight(i: i32, sigma: f32) -> f32 {
    let x = i as f32;
    (-(x * x) / (2.0 * sigma * sigma)).exp()
}

/// How far the steps can move what they draw, in pixels: what's this far outside an area may show in it.
pub fn filter_reach(steps: &[FilterStep]) -> f32 {
    steps
        .iter()
        .map(|s| match *s {
            FilterStep::Blur(sigma) => blur_reach(sigma) as f32,
            FilterStep::Matrix(_) => 0.0,
            FilterStep::Shadow { offset, sigma, .. } => {
                offset[0].abs().max(offset[1].abs()).ceil() + blur_reach(sigma) as f32
            }
        })
        .sum()
}

/// `m` applied to premultiplied color `c`, clamped to a premultiplied color.
pub fn apply_matrix(m: &[f32; 16], c: [f32; 4]) -> [f32; 4] {
    let row = |r: usize| m[r * 4] * c[0] + m[r * 4 + 1] * c[1] + m[r * 4 + 2] * c[2] + m[r * 4 + 3] * c[3];
    let a = row(3).clamp(0.0, 1.0);
    [row(0).clamp(0.0, a), row(1).clamp(0.0, a), row(2).clamp(0.0, a), a]
}

/// A drop shadow's matrix: any color to `color` (straight) at its alpha.
pub fn shadow_matrix(color: Color) -> [f32; 16] {
    let (r, g, b, a) = (color.r * color.a, color.g * color.a, color.b * color.a, color.a);
    [0.0, 0.0, 0.0, r, 0.0, 0.0, 0.0, g, 0.0, 0.0, 0.0, b, 0.0, 0.0, 0.0, a]
}

/// `a` after `b`: `a · b`.
pub fn mul_matrix(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[r * 4 + c] = (0..4).map(|k| a[r * 4 + k] * b[k * 4 + c]).sum();
        }
    }
    out
}

pub const IDENTITY_MATRIX: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// A color function's matrix over premultiplied color: its straight-color matrix `rgb` and offset `add` (times
/// alpha, premultiplied), alpha times `alpha`.
fn premultiplied(rgb: [[f32; 3]; 3], add: f32, alpha: f32) -> [f32; 16] {
    let [r, g, b] = rgb;
    [
        r[0] * alpha,
        r[1] * alpha,
        r[2] * alpha,
        add * alpha,
        g[0] * alpha,
        g[1] * alpha,
        g[2] * alpha,
        add * alpha,
        b[0] * alpha,
        b[1] * alpha,
        b[2] * alpha,
        add * alpha,
        0.0,
        0.0,
        0.0,
        alpha,
    ]
}

fn scale(k: f32) -> [[f32; 3]; 3] {
    [[k, 0.0, 0.0], [0.0, k, 0.0], [0.0, 0.0, k]]
}

/// A color function's matrix (Filter Effects 1, in sRGB, as browsers apply them), or `None` for a blur or a
/// drop shadow.
fn matrix(f: &FilterFn) -> Option<[f32; 16]> {
    Some(match *f {
        FilterFn::Brightness(k) => premultiplied(scale(k), 0.0, 1.0),
        FilterFn::Contrast(k) => premultiplied(scale(k), 0.5 - 0.5 * k, 1.0),
        FilterFn::Invert(k) => premultiplied(scale(1.0 - 2.0 * k), k, 1.0),
        FilterFn::Opacity(k) => premultiplied(scale(1.0), 0.0, k),
        FilterFn::Grayscale(k) => {
            let s = 1.0 - k;
            premultiplied(
                [
                    [0.2126 + 0.7874 * s, 0.7152 - 0.7152 * s, 0.0722 - 0.0722 * s],
                    [0.2126 - 0.2126 * s, 0.7152 + 0.2848 * s, 0.0722 - 0.0722 * s],
                    [0.2126 - 0.2126 * s, 0.7152 - 0.7152 * s, 0.0722 + 0.9278 * s],
                ],
                0.0,
                1.0,
            )
        }
        FilterFn::Sepia(k) => {
            let s = 1.0 - k;
            premultiplied(
                [
                    [0.393 + 0.607 * s, 0.769 - 0.769 * s, 0.189 - 0.189 * s],
                    [0.349 - 0.349 * s, 0.686 + 0.314 * s, 0.168 - 0.168 * s],
                    [0.272 - 0.272 * s, 0.534 - 0.534 * s, 0.131 + 0.869 * s],
                ],
                0.0,
                1.0,
            )
        }
        FilterFn::Saturate(s) => premultiplied(
            [
                [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
            ],
            0.0,
            1.0,
        ),
        FilterFn::HueRotate(deg) => {
            let (s, c) = deg.to_radians().sin_cos();
            premultiplied(
                [
                    [
                        0.213 + 0.787 * c - 0.213 * s,
                        0.715 - 0.715 * c - 0.715 * s,
                        0.072 - 0.072 * c + 0.928 * s,
                    ],
                    [
                        0.213 - 0.213 * c + 0.143 * s,
                        0.715 + 0.285 * c + 0.140 * s,
                        0.072 - 0.072 * c - 0.283 * s,
                    ],
                    [
                        0.213 - 0.213 * c - 0.787 * s,
                        0.715 - 0.715 * c + 0.715 * s,
                        0.072 + 0.928 * c + 0.072 * s,
                    ],
                ],
                0.0,
                1.0,
            )
        }
        FilterFn::Blur(_) | FilterFn::DropShadow(_) => return None,
    })
}

/// A style's `filter` as steps, its lengths resolved with `ctx` and `currentcolor` as `current`: each run between
/// drop shadows folded into at most a blur and a matrix. Empty when it changes nothing.
pub fn filter_steps(fns: &[FilterFn], ctx: &LengthCtx, current: Color) -> Arc<[FilterStep]> {
    let mut out = Vec::new();
    let (mut variance, mut m) = (0.0f32, IDENTITY_MATRIX);
    let flush = |out: &mut Vec<FilterStep>, variance: &mut f32, m: &mut [f32; 16]| {
        if *variance > 0.0 {
            out.push(FilterStep::Blur(variance.sqrt()));
        }
        if *m != IDENTITY_MATRIX {
            out.push(FilterStep::Matrix(*m));
        }
        (*variance, *m) = (0.0, IDENTITY_MATRIX);
    };
    for f in fns {
        match f {
            FilterFn::Blur(l) => {
                let s = px(*l, ctx).max(0.0);
                variance += s * s;
            }
            FilterFn::DropShadow(s) => {
                flush(&mut out, &mut variance, &mut m);
                out.push(FilterStep::Shadow {
                    offset: [px(s.x, ctx), px(s.y, ctx)],
                    sigma: px(s.blur, ctx).max(0.0) / 2.0,
                    color: s.color.resolve(current),
                });
            }
            f => {
                if let Some(fm) = matrix(f) {
                    m = mul_matrix(&fm, &m);
                }
            }
        }
    }
    flush(&mut out, &mut variance, &mut m);
    out.into()
}
