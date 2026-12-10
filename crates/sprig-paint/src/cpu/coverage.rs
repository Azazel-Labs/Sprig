//! Coverage and color: rounded boxes, edges, shadows, paints, gradients, images and blur.

use super::*;

/// A mask's coverage at texel coordinates (`u`, `v`), where texel (i, j)'s center is at (i, j): bilinear, and 0
/// outside the mask.
pub fn bilinear(mask: &GlyphMask, u: f32, v: f32) -> f32 {
    let (i, j) = (u.floor(), v.floor());
    let (fu, fv) = (u - i, v - j);
    let (i, j) = (i as i64, j as i64);
    let at = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= mask.w as i64 || y >= mask.h as i64 {
            0.0
        } else {
            mask.cov[y as usize * mask.w + x as usize]
        }
    };
    let top = at(i, j) * (1.0 - fu) + at(i + 1, j) * fu;
    let bottom = at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu;
    top * (1.0 - fv) + bottom * fv
}

/// How an image command samples its image (see [`image_sampling`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageSampling {
    /// The mip level it draws, the region's corner and size in that level (see [`level_region`]), and the
    /// level's width.
    pub level: u32,
    pub offset: (u32, u32),
    pub size: (u32, u32),
    pub pitch: u32,
    /// The level's texels a unit of the tile spans, across and down.
    pub texels: [f32; 2],
    /// Whether it takes the nearest texel, rather than blending the four around.
    pub nearest: bool,
}

/// How `region` of an image (x, y, width, height in its pixels), drawn in `tile` through a transform that scales
/// by `scale`, is sampled, as the GPU renderer samples it: from the mip level with at least one texel for each
/// drawn pixel the less shrunk way ([`sprig_image::Image::level_for`]), blended bilinearly; or, when not `smooth`
/// and drawn at its size or bigger, from the image itself, nearest.
pub fn image_sampling(
    image: &sprig_image::Image,
    region: [u32; 4],
    tile: &Tile,
    scale: f32,
    smooth: bool,
) -> ImageSampling {
    let per = |n: u32, len: f32| n as f32 / (len * scale).abs();
    let shrink = per(region[2], tile.size[0]).min(per(region[3], tile.size[1]));
    let nearest = !smooth && shrink <= 1.0;
    let level = if nearest { 0 } else { image.level_for(shrink) };
    level_sampling(image, region, tile, level, nearest)
}

/// [`image_sampling`] from mip `level`.
pub fn level_sampling(
    image: &sprig_image::Image,
    region: [u32; 4],
    tile: &Tile,
    level: u32,
    nearest: bool,
) -> ImageSampling {
    let full = image.level_size(level);
    let (offset, size) = level_region(region, level, full);
    ImageSampling {
        level,
        offset,
        size,
        pitch: full.0,
        texels: [size.0 as f32 / tile.size[0], size.1 as f32 / tile.size[1]],
        nearest,
    }
}

/// `region` (x, y, width, height in an image's pixels) in its mip `level`, which is `full` big: its corner and
/// size there, each edge halved for each level and rounded to the nearest texel, never empty.
pub fn level_region(region: [u32; 4], level: u32, full: (u32, u32)) -> ((u32, u32), (u32, u32)) {
    let edge = |v: u32| ((u64::from(v) + ((1u64 << level) >> 1)) >> level) as u32;
    let axis = |start: u32, len: u32, n: u32| {
        let a = edge(start).min(n.saturating_sub(1));
        let b = edge(start + len).clamp(a + 1, n.max(a + 1));
        (a, b - a)
    };
    let (x, w) = axis(region[0], region[2], full.0);
    let (y, h) = axis(region[1], region[3], full.1);
    ((x, y), (w, h))
}

/// What an image's pixels are multiplied by for `tint` (sRGB, straight alpha), premultiplied, as paint.wgsl's
/// `IMAGE` case does.
pub fn tint_factors(tint: [u8; 4]) -> [f32; 4] {
    let a = f32::from(tint[3]) / 255.0;
    let c = |k: usize| f32::from(tint[k]) / 255.0 * a;
    [c(0), c(1), c(2), a]
}

/// The premultiplied color an image shows at `p` in its tile's coordinates, from `rgba`, the level `s` samples
/// (texel (i, j)'s center at i + 0.5, j + 0.5 in texels): on a repeating axis texels wrap around, on another
/// they stop at the edge, so the level's edge pixels carry on past it. As paint.wgsl's `image_color`.
pub fn image_color(rgba: &[u8], s: &ImageSampling, tile: &Tile, p: [f32; 2]) -> [f32; 4] {
    let (w, h) = (s.size.0 as i64, s.size.1 as i64);
    let (ox, oy, pitch) = (s.offset.0 as i64, s.offset.1 as i64, s.pitch as i64);
    let u = (p[0] - tile.origin[0]) * s.texels[0];
    let v = (p[1] - tile.origin[1]) * s.texels[1];
    let fetch = |x: i64, y: i64| -> [f32; 4] {
        let x = if tile.repeat[0] {
            x.rem_euclid(w)
        } else {
            x.clamp(0, w - 1)
        };
        let y = if tile.repeat[1] {
            y.rem_euclid(h)
        } else {
            y.clamp(0, h - 1)
        };
        let i = (((y + oy) * pitch + x + ox) * 4) as usize;
        std::array::from_fn(|k| f32::from(rgba[i + k]) / 255.0)
    };
    if s.nearest {
        return fetch(u.floor() as i64, v.floor() as i64);
    }
    let (x, y) = (u - 0.5, v - 0.5);
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let (i, j) = (i as i64, j as i64);
    let (a, b, c, d) = (fetch(i, j), fetch(i + 1, j), fetch(i, j + 1), fetch(i + 1, j + 1));
    std::array::from_fn(|k| {
        let top = a[k] * (1.0 - fx) + b[k] * fx;
        let bottom = c[k] * (1.0 - fx) + d[k] * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// Where a canvas goes in device pixels: its shape moved, or the bounds of its shape through a transform that
/// turns or stretches it (corners scaled by how much it scales).
pub fn host_shape(xf: &Xf, shape: &RRect) -> RRect {
    let r = shape.rect;
    if xf.moves_only() {
        return shape.translate(xf.fwd[4], xf.fwd[5]);
    }
    let b = vector::bounds(&xf.fwd, [r.x, r.y, r.right(), r.bottom()]);
    RRect::new(
        crate::Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1]),
        shape.radii.map(|v| v * xf.scale),
    )
}

pub(crate) fn blend(dst: &mut [f32; 4], src: [f32; 4], cov: f32) {
    let k = 1.0 - src[3] * cov;
    for i in 0..4 {
        dst[i] = src[i] * cov + dst[i] * k;
    }
}

/// The center of device pixel (x, y) in `xf`'s local coordinates.
pub(crate) fn local(xf: &Xf, x: usize, y: usize) -> [f32; 2] {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    if xf.moves_only() {
        return [px - xf.fwd[4], py - xf.fwd[5]];
    }
    vector::apply(&xf.inv, [px, py])
}

/// How much of device pixel (x, y) a rounded rectangle in `xf`'s coordinates covers. A plain rectangle that's
/// only moved, exactly, by area; otherwise as much of the pixel's square as lies inside the edge nearest its
/// center, taken as straight there ([`edge_coverage`]), its distance and direction carried into device pixels
/// through the transform (exact for any affine transform, skews and uneven scales too). As paint.wgsl's
/// `coverage_x`.
pub(crate) fn coverage(s: &RRect, xf: &Xf, x: usize, y: usize) -> f32 {
    if xf.moves_only() {
        let (fx, fy) = (x as f32 - xf.fwd[4], y as f32 - xf.fwd[5]);
        let r = s.rect;
        if s.is_rect() {
            let w = ((fx + 1.0).min(r.right()) - fx.max(r.x)).clamp(0.0, 1.0);
            let h = ((fy + 1.0).min(r.bottom()) - fy.max(r.y)).clamp(0.0, 1.0);
            return w * h;
        }
        let (d, n) = edge(s, fx + 0.5, fy + 0.5);
        return edge_coverage(d, n);
    }
    let [lx, ly] = local(xf, x, y);
    let (d, n) = edge(s, lx, ly);
    // The distance's gradient in device pixels: the normal through the inverse's transpose.
    let i = &xf.inv;
    let g = [i[0] * n[0] + i[1] * n[1], i[2] * n[0] + i[3] * n[1]];
    let len = (g[0] * g[0] + g[1] * g[1]).sqrt();
    if len <= 0.0 {
        return 0.0;
    }
    edge_coverage(d * len, [g[0] / len, g[1] / len])
}

/// How far past a joined side its rectangle is taken to reach, in its own units, so that side's antialiasing
/// doesn't reach back to where it is (paint.wgsl `JOIN_PAST`).
const JOIN_PAST: f32 = 1024.0;

/// How much of device pixel (x, y) a rectangle in `xf`'s coordinates covers whose sides `joins` (top, right, bottom,
/// left) meet another's edge to edge: each pixel there wholly the one's whose side its center is on, at or past the left and top
/// sides and before the right and bottom ones, so two that meet split it between them; its other sides as
/// [`coverage`] has them. As paint.wgsl's `joined_coverage`.
pub(crate) fn joined_coverage(s: &RRect, joins: [bool; 4], xf: &Xf, x: usize, y: usize) -> f32 {
    if joins == [false; 4] {
        return coverage(s, xf, x, y);
    }
    let [lx, ly] = local(xf, x, y);
    let r = s.rect;
    let out = (joins[0] && ly < r.y)
        || (joins[1] && lx >= r.x + r.w)
        || (joins[2] && ly >= r.y + r.h)
        || (joins[3] && lx < r.x);
    if out {
        return 0.0;
    }
    let past = joins.map(|j| if j { JOIN_PAST } else { 0.0 });
    let mut grown = *s;
    grown.rect.x -= past[3];
    grown.rect.y -= past[0];
    grown.rect.w += past[1] + past[3];
    grown.rect.h += past[0] + past[2];
    coverage(&grown, xf, x, y)
}

/// How much of a device pixel's square lies inside a straight edge `d` device pixels from its center (negative
/// inside) whose outward normal is `n` (of length 1): the square seen along `n` spreads its area as a trapezoid,
/// so this is where that trapezoid's area is cut. An edge along an axis gives `0.5 - d`; one at an angle spreads
/// further, as a pixel's diagonal is longer. As paint.wgsl's `edge_coverage`.
pub(crate) fn edge_coverage(d: f32, n: [f32; 2]) -> f32 {
    let (nx, ny) = (n[0].abs(), n[1].abs());
    let (a, b) = (nx.max(ny), nx.min(ny));
    let (flat, end) = ((a - b) * 0.5, (a + b) * 0.5);
    let t = d.abs();
    // How much is covered on the side of the edge the center is on.
    let near = if t <= flat {
        0.5 + t / a
    } else if t < end {
        let u = end - t;
        1.0 - u * u / (2.0 * a * b)
    } else {
        1.0
    };
    if d <= 0.0 { near } else { 1.0 - near }
}

/// Distance from (x, y) to a rounded rectangle's edge (negative inside), and the edge's outward normal there:
/// along an axis by a side, out from the corner's center by a corner.
pub(crate) fn edge(s: &RRect, x: f32, y: f32) -> (f32, [f32; 2]) {
    let r = s.rect;
    let (hw, hh) = (r.w / 2.0, r.h / 2.0);
    let (px, py) = (x - (r.x + hw), y - (r.y + hh));
    let radius = match (px < 0.0, py < 0.0) {
        (true, true) => s.radii[0],
        (false, true) => s.radii[1],
        (false, false) => s.radii[2],
        (true, false) => s.radii[3],
    }
    .min(hw.min(hh));
    let qx = px.abs() - hw + radius;
    let qy = py.abs() - hh + radius;
    let (sx, sy) = (if px < 0.0 { -1.0 } else { 1.0 }, if py < 0.0 { -1.0 } else { 1.0 });
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt();
        return (l - radius, [sx * qx / l, sy * qy / l]);
    }
    let d = qx.max(qy) - radius;
    if qx > qy { (d, [sx, 0.0]) } else { (d, [0.0, sy]) }
}

/// The blurred coverage of a rounded box at device pixel (x, y), blurred in the box's own coordinates.
pub(crate) fn shadow_value(shape: &RRect, sigma: f32, xf: &Xf, x: usize, y: usize) -> f32 {
    if sigma < 0.05 {
        return coverage(shape, xf, x, y);
    }
    let r = shape.rect;
    let corner = shape
        .radii
        .iter()
        .fold(0.0f32, |a, &b| a.max(b))
        .min(r.w.min(r.h) / 2.0);
    rounded_box_shadow([r.x, r.y], [r.right(), r.bottom()], local(xf, x, y), sigma, corner)
}

// Evan Wallace, "Fast Rounded Rectangle Shadows" (2015): exact along x through erf, four samples along y.

pub(crate) fn erf(x: f32) -> f32 {
    let s = x.signum();
    let a = x.abs();
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let t = t * t;
    s - s / (t * t)
}

pub(crate) fn gaussian(x: f32, sigma: f32) -> f32 {
    const SQRT_2PI: f32 = 2.506_628_3;
    (-(x * x) / (2.0 * sigma * sigma)).exp() / (SQRT_2PI * sigma)
}

/// How much of a pixel centered `along` a dotted side of width `w` and length `len`, and `across` from its outer
/// edge, its nearest dot covers ([`Dash::Dotted`]; paint.wgsl `dot_coverage`).
pub(crate) fn dot_coverage(along: f32, across: f32, w: f32, len: f32) -> f32 {
    let r = 0.5 * w;
    let steps = ((len - w) / (2.0 * w) + 0.5).floor().max(0.0);
    let mut center = 0.5 * len;
    if steps > 0.0 {
        let step = (len - w) / steps;
        center = r + ((along - r) / step + 0.5).floor().clamp(0.0, steps) * step;
    }
    let (dx, dy) = (along - center, across - r);
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

pub(crate) fn rounded_box_shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half: [f32; 2]) -> f32 {
    let delta = (half[1] - corner - y.abs()).min(0.0);
    let curved = half[0] - corner + (corner * corner - delta * delta).max(0.0).sqrt();
    let k = std::f32::consts::FRAC_1_SQRT_2 / sigma;
    let lo = 0.5 + 0.5 * erf((x - curved) * k);
    let hi = 0.5 + 0.5 * erf((x + curved) * k);
    hi - lo
}

pub(crate) fn rounded_box_shadow(lower: [f32; 2], upper: [f32; 2], point: [f32; 2], sigma: f32, corner: f32) -> f32 {
    let center = [(lower[0] + upper[0]) / 2.0, (lower[1] + upper[1]) / 2.0];
    let half = [(upper[0] - lower[0]) / 2.0, (upper[1] - lower[1]) / 2.0];
    let p = [point[0] - center[0], point[1] - center[1]];
    let low = p[1] - half[1];
    let high = p[1] + half[1];
    let start = (-3.0 * sigma).clamp(low, high);
    let end = (3.0 * sigma).clamp(low, high);
    let step = (end - start) / 4.0;
    let mut y = start + step * 0.5;
    let mut value = 0.0;
    for _ in 0..4 {
        value += rounded_box_shadow_x(p[0], p[1] - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y += step;
    }
    value
}

/// The color of a gradient paint at (x, y), premultiplied, as if its tile went on (where it ends is
/// [`Tile::cut`]'s).
pub(crate) fn paint_at(paint: &Paint, x: f32, y: f32) -> [f32; 4] {
    match paint {
        Paint::Solid(c) => premul(*c),
        Paint::Linear {
            start,
            end,
            stops,
            repeat,
            tile,
        } => {
            let [x, y] = tile.map_or([x, y], |t| t.place([x, y]));
            let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                ((x - start[0]) * dx + (y - start[1]) * dy) / len2
            } else {
                0.0
            };
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
        Paint::Radial {
            center,
            radius,
            stops,
            repeat,
            tile,
        } => {
            let [x, y] = tile.map_or([x, y], |t| t.place([x, y]));
            let t = ((x - center[0]) / radius[0]).hypot((y - center[1]) / radius[1]);
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
        Paint::Conic {
            center,
            from,
            stops,
            repeat,
            tile,
        } => {
            let [x, y] = tile.map_or([x, y], |t| t.place([x, y]));
            // Clockwise from up, in turns from `from`.
            let a = (x - center[0]).atan2(center[1] - y);
            let t = (a - from) / std::f32::consts::TAU;
            let t = t - t.floor();
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
    }
}

/// A repeating gradient's `t` brought into its first repeat, from its first stop to its last (paint.wgsl `wrap`).
pub(crate) fn wrap(stops: &[Stop], t: f32) -> f32 {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return t;
    };
    let span = last.offset - first.offset;
    if span <= 0.0 {
        return t;
    }
    let d = t - first.offset;
    first.offset + d - span * (d / span).floor()
}

/// Interpolates between stops in premultiplied sRGB.
pub(crate) fn sample(stops: &[Stop], t: f32) -> [f32; 4] {
    let Some(first) = stops.first() else { return [0.0; 4] };
    if t <= first.offset {
        return premul(first.color);
    }
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b.offset {
            let span = b.offset - a.offset;
            let f = if span > 0.0 { (t - a.offset) / span } else { 1.0 };
            let (pa, pb) = (premul(a.color), premul(b.color));
            return [0, 1, 2, 3].map(|i| pa[i] + (pb[i] - pa[i]) * f);
        }
    }
    premul(stops.last().expect("stops").color)
}

/// `mask` blurred by a Gaussian of standard deviation `sigma` pixels, grown by three of them on each side (a
/// text shadow's glyph). Unchanged when `sigma` isn't positive.
pub fn blur_mask(mask: GlyphMask, sigma: f32) -> GlyphMask {
    if sigma.is_nan() || sigma <= 0.0 || mask.w == 0 || mask.h == 0 {
        return mask;
    }
    let r = (3.0 * sigma).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=2 * r)
        .map(|i| {
            let d = i as f32 - r as f32;
            (-d * d / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let (w, h) = (mask.w + 2 * r, mask.h + 2 * r);
    // Across, into rows as wide as the result; then down, into the result. Each pixel spreads its coverage
    // over the kernel's width, so empty ones cost nothing.
    let mut across = vec![0.0; w * mask.h];
    for y in 0..mask.h {
        for x in 0..mask.w {
            let c = mask.cov[y * mask.w + x];
            if c != 0.0 {
                for (k, kv) in kernel.iter().enumerate() {
                    across[y * w + x + k] += c * kv;
                }
            }
        }
    }
    let mut cov = vec![0.0; w * h];
    for y in 0..mask.h {
        for x in 0..w {
            let c = across[y * w + x];
            if c != 0.0 {
                for (k, kv) in kernel.iter().enumerate() {
                    cov[(y + k) * w + x] += c * kv;
                }
            }
        }
    }
    GlyphMask {
        x: mask.x - r as i32,
        y: mask.y - r as i32,
        w,
        h,
        cov,
    }
}
