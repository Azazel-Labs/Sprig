//! Masks: glyphs, clip paths and paths rasterized into coverage.

use super::*;

/// Fills a glyph outline at `size` pixels per em, sheared by `skew`, shifted right by `sub` quarter pixels.
pub fn glyph_mask(engine: &mut dyn GlyphSource, font: FontId, glyph: u32, size: f32, skew: f32, sub: u8) -> GlyphMask {
    let sub = f32::from(sub) / 4.0;
    let outline = engine.outline(font, glyph);
    let tf = |p: [f32; 2]| [p[0] * size + skew * p[1] * size + sub, -p[1] * size];
    let mut lines: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for contour in outline.iter() {
        for seg in contour {
            match *seg {
                OutlineSegment::Line([a, b]) => lines.push((tf(a), tf(b))),
                OutlineSegment::Quad([a, b, c]) => {
                    let (a, b, c) = (tf(a), tf(b), tf(c));
                    let dev = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                    let n = if dev < 0.333 {
                        1
                    } else {
                        1 + (3.0 * dev).sqrt().sqrt() as usize
                    };
                    let mut prev = a;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let p = [
                            u * u * a[0] + 2.0 * u * t * b[0] + t * t * c[0],
                            u * u * a[1] + 2.0 * u * t * b[1] + t * t * c[1],
                        ];
                        lines.push((prev, p));
                        prev = p;
                    }
                }
                OutlineSegment::Cubic([a, b, c, d]) => {
                    let (a, b, c, d) = (tf(a), tf(b), tf(c), tf(d));
                    let dev1 = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                    let dev2 = (b[0] - 2.0 * c[0] + d[0]).hypot(b[1] - 2.0 * c[1] + d[1]);
                    let dev = dev1.max(dev2);
                    let n = if dev < 0.333 {
                        1
                    } else {
                        1 + (6.0 * dev).sqrt().sqrt() as usize
                    };
                    let mut prev = a;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let p = [
                            k0 * a[0] + k1 * b[0] + k2 * c[0] + k3 * d[0],
                            k0 * a[1] + k1 * b[1] + k2 * c[1] + k3 * d[1],
                        ];
                        lines.push((prev, p));
                        prev = p;
                    }
                }
            }
        }
    }
    if lines.is_empty() {
        return GlyphMask {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            cov: Vec::new(),
        };
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (a, b) in &lines {
        for p in [a, b] {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
    }
    let (mx, my) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
    let w = (x1.ceil() as i32 - mx + 2) as usize;
    let h = (y1.ceil() as i32 - my + 1) as usize;
    let mut acc = vec![0.0f32; w * h + 2];
    for (a, b) in &lines {
        let a = [a[0] - mx as f32, a[1] - my as f32];
        let b = [b[0] - mx as f32, b[1] - my as f32];
        accumulate_line(&mut acc, w, h, a, b);
    }
    let mut sum = 0.0;
    let cov = acc[..w * h]
        .iter()
        .map(|&d| {
            sum += d;
            sum.abs().min(1.0)
        })
        .collect();
    GlyphMask {
        x: mx,
        y: my,
        w,
        h,
        cov,
    }
}

/// Adds a line's signed area to the accumulation buffer (Raph Levien's font-rs method).
pub(crate) fn accumulate_line(acc: &mut [f32], w: usize, h: usize, p0: [f32; 2], p1: [f32; 2]) {
    if (p0[1] - p1[1]).abs() <= f32::EPSILON {
        return;
    }
    let (dir, p0, p1) = if p0[1] < p1[1] { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1[0] - p0[0]) / (p1[1] - p0[1]);
    let mut x = p0[0];
    let y0 = p0[1].max(0.0) as usize;
    if p0[1] < 0.0 {
        x -= p0[1] * dxdy;
    }
    let y_end = (p1[1].ceil() as usize).min(h);
    for y in y0..y_end {
        let ls = y * w;
        let dy = ((y + 1) as f32).min(p1[1]) - (y as f32).max(p0[1]);
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xa_floor = xa.floor();
        let xa_i = xa_floor as i64;
        let xb_ceil = xb.ceil();
        let xb_i = xb_ceil as i64;
        let last = acc.len() as i64 - 1;
        let at = |i: i64| (ls as i64 + i).clamp(0, last) as usize;
        if xb_i <= xa_i + 1 {
            let xmf = 0.5 * (x + xnext) - xa_floor;
            acc[at(xa_i)] += d - d * xmf;
            acc[at(xa_i + 1)] += d * xmf;
        } else {
            let s = (xb - xa).recip();
            let xa_f = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xa_f) * (1.0 - xa_f);
            let xb_f = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xb_f * xb_f;
            acc[at(xa_i)] += d * a0;
            if xb_i == xa_i + 2 {
                acc[at(xa_i + 1)] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - xa_f);
                acc[at(xa_i + 1)] += d * (a1 - a0);
                for xi in xa_i + 2..xb_i - 1 {
                    acc[at(xi)] += d * s;
                }
                let a2 = a1 + (xb_i - xa_i - 3) as f32 * s;
                acc[at(xb_i - 1)] += d * (1.0 - a2 - am);
            }
            acc[at(xb_i)] += d * am;
        }
        x = xnext;
    }
}

/// The largest mask a path is drawn into, on each side: what fits in a renderer's glyph atlas. Past it, the
/// path is cut off at the right and bottom.
pub const MAX_PATH_MASK: usize = 2048;

/// Where a path drawn through `t` is drawn: `t` with its translation cut to a quarter pixel (0 to 3 on each
/// axis), and the whole-pixel origin the mask goes at. Every renderer snaps paths the same way, so their pixels
/// agree.
pub fn snap_path(t: &Transform) -> (f32, f32, [u8; 2]) {
    let snap = |v: f32| {
        // Below 2^23 every float with a fraction converts exactly, so whole pixels and the quarter they round to
        // come from conversions, not the library calls floor and round are on targets without them; the
        // quarter rounds half up in f64, where adding the half is exact, as round has it for a positive value.
        let (o, sub) = if v.abs() < 8_388_608.0 {
            let t = v as i32 as f32;
            let o = if t > v { t - 1.0 } else { t };
            (o, (f64::from((v - o) * 4.0) + 0.5) as u8)
        } else {
            let o = v.floor();
            (o, ((v - o) * 4.0).round() as u8)
        };
        if sub == 4 { (o + 1.0, 0) } else { (o, sub) }
    };
    let (ox, sx) = snap(t[4]);
    let (oy, sy) = snap(t[5]);
    (ox, oy, [sx, sy])
}

/// The key of a clip path's mask, shifted by `sub` quarter pixels.
pub fn clip_key(clip: &ClipPath, sub: [u8; 2]) -> vector::MaskKey {
    vector::clip_key(&clip.parts, &clip.transform, sub)
}

/// A clip path's mask: its parts' coverage combined in order, over the union of their bounds, drawn through its
/// transform's linear part shifted by `sub` quarter pixels, positioned as [`path_mask`]'s.
pub fn clip_mask(clip: &ClipPath, sub: [u8; 2]) -> GlyphMask {
    let mut scratch = MaskScratch::default();
    clip_mask_with(clip, sub, &mut scratch);
    scratch.mask
}

/// [`clip_mask`] in `scratch`, which holds the mask until the next.
pub fn clip_mask_with<'a>(clip: &ClipPath, sub: [u8; 2], scratch: &'a mut MaskScratch) -> &'a GlyphMask {
    let t = &clip.transform;
    let empty = |m: &GlyphMask| m.w == 0 || m.h == 0;
    if let [part] = &clip.parts[..]
        && part.is_plain()
    {
        // The part's mask is the clip's, or nothing when it covers nothing.
        path_mask_with(&part.path, t, &PathStyle::Fill(part.rule), sub, scratch);
        if empty(&scratch.mask) {
            scratch.mask.cov.clear();
            (scratch.mask.x, scratch.mask.y, scratch.mask.w, scratch.mask.h) = (0, 0, 0, 0);
        }
        return &scratch.mask;
    }
    // Each part's mask, swapped out of the one `path_mask_with` fills so that both keep their memory.
    let n = clip.parts.len();
    if scratch.parts.len() < n {
        scratch.parts.resize_with(n, GlyphMask::default);
    }
    for (i, part) in clip.parts.iter().enumerate() {
        path_mask_with(&part.path, t, &PathStyle::Fill(part.rule), sub, scratch);
        std::mem::swap(&mut scratch.mask, &mut scratch.parts[i]);
    }
    let MaskScratch { parts, mask, .. } = scratch;
    let masks = &parts[..n];
    let bounds = masks
        .iter()
        .filter(|m| !empty(m))
        .map(|m| (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    mask.cov.clear();
    let Some((x0, y0, x1, y1)) = bounds else {
        (mask.x, mask.y, mask.w, mask.h) = (0, 0, 0, 0);
        return mask;
    };
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    mask.cov.resize(w * h, 0.0);
    for (part, m) in clip.parts.iter().zip(masks) {
        let (dx, dy) = ((m.x - x0) as usize, (m.y - y0) as usize);
        for row in 0..h {
            let inside = row >= dy && row < dy + m.h;
            for (col, c) in mask.cov[row * w..][..w].iter_mut().enumerate() {
                let v = if inside && col >= dx && col < dx + m.w {
                    m.cov[(row - dy) * m.w + col - dx]
                } else {
                    0.0
                };
                let v = if part.inverted { 1.0 - v } else { v };
                *c = part.op.apply(*c, v * part.alpha);
            }
        }
    }
    (mask.x, mask.y, mask.w, mask.h) = (x0, y0, w, h);
    mask
}

/// Fills or strokes `path` drawn through `t`'s linear part, shifted by `sub` quarter pixels, into a mask
/// positioned relative to the origin [`snap_path`] gives.
pub fn path_mask(path: &Path, t: &Transform, style: &PathStyle, sub: [u8; 2]) -> GlyphMask {
    let mut scratch = MaskScratch::default();
    path_mask_with(path, t, style, sub, &mut scratch);
    scratch.mask
}

/// What [`path_mask_with`] and [`clip_mask_with`] work in and leave their mask in, kept from mask to mask so that making one allocates
/// nothing once they've grown to the biggest.
#[derive(Debug, Default)]
pub struct MaskScratch {
    pub(crate) polys: Polylines,
    pub(crate) lines: Polylines,
    pub(crate) dashes: Polylines,
    pub(crate) acc: Vec<f32>,
    pub(crate) mask: GlyphMask,
    /// A clip's parts' masks, for [`clip_mask_with`] to combine.
    pub(crate) parts: Vec<GlyphMask>,
}

/// [`path_mask`] in `scratch`, which holds the mask until the next.
pub fn path_mask_with<'a>(
    path: &Path,
    t: &Transform,
    style: &PathStyle,
    sub: [u8; 2],
    scratch: &'a mut MaskScratch,
) -> &'a GlyphMask {
    let MaskScratch {
        polys,
        lines,
        dashes,
        acc,
        mask,
        ..
    } = scratch;
    let t = [t[0], t[1], t[2], t[3], f32::from(sub[0]) / 4.0, f32::from(sub[1]) / 4.0];
    // Polygons to fill: every subpath of a fill (fills close them), the outlines of a stroke.
    polys.clear();
    let rule = match style {
        PathStyle::Fill(rule) => {
            flatten(path, &t, &t, polys);
            *rule
        }
        PathStyle::Stroke(s) => {
            lines.clear();
            flatten(path, &t, &vector::IDENTITY, lines);
            let lines = match &s.dash {
                Some(d) => {
                    dashes.clear();
                    vector::dash(lines, d, dashes);
                    &*dashes
                }
                None => &*lines,
            };
            stroke(lines, s, max_scale(&t), polys);
            // Turned the same way, so where the pieces overlap they add instead of cancelling.
            for i in 0..polys.len() {
                let p = polys.get_mut(i);
                for q in p.iter_mut() {
                    *q = vector::apply(&t, *q);
                }
                if signed_area(p) < 0.0 {
                    p.reverse();
                }
            }
            FillRule::NonZero
        }
    };
    mask.cov.clear();
    (mask.x, mask.y, mask.w, mask.h) = (0, 0, 0, 0);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in polys.points() {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    if !(x0 < x1 && y0 < y1) {
        return mask;
    }
    let (mx, my) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
    let w = ((x1.ceil() as i32 - mx + 2) as usize).min(MAX_PATH_MASK);
    let h = ((y1.ceil() as i32 - my + 1) as usize).min(MAX_PATH_MASK);
    // Two spare columns, so what's cut off at the right still ends each row's sum within the row.
    let aw = w + 2;
    acc.clear();
    acc.resize(aw * h + 2, 0.0);
    let right = w as f32;
    for (poly, _) in polys.iter() {
        let n = poly.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let a = [(a[0] - mx as f32).min(right), a[1] - my as f32];
            let b = [(b[0] - mx as f32).min(right), b[1] - my as f32];
            accumulate_line(acc, aw, h, a, b);
        }
    }
    let mut sum = 0.0;
    let cov = &mut mask.cov;
    cov.reserve(w * h);
    for (i, &d) in acc[..aw * h].iter().enumerate() {
        sum += d;
        if i % aw < w {
            cov.push(match rule {
                FillRule::NonZero => sum.abs().min(1.0),
                FillRule::EvenOdd => {
                    let s = sum.abs() % 2.0;
                    if s > 1.0 { 2.0 - s } else { s }
                }
            });
        }
    }
    (mask.x, mask.y, mask.w, mask.h) = (mx, my, w, h);
    mask
}
