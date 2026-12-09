//! The coverage math of `fx.wgsl`, line for line, for the CPU reference: keep the two in step.

use crate::{ADD, ARC, CAP_END, CAP_START, DASHED, DISC, Instance, JOIN_END, JOIN_START, KIND, PIE, RECT, SEGMENT};

type V2 = [f32; 2];

fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: V2, b: V2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn len(a: V2) -> f32 {
    dot(a, a).sqrt()
}

fn unit(v: V2) -> V2 {
    let l = len(v);
    if l > 0.0 { [v[0] / l, v[1] / l] } else { [1.0, 0.0] }
}

/// WGSL's `sign`: 0 at 0, where Rust's `signum` gives 1.
fn sign(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn unpack(c: u32) -> [f32; 4] {
    let b = |s: u32| ((c >> s) & 0xff) as f32 / 255.0;
    [b(0), b(8), b(16), b(24)]
}

/// Which side of the line halving the angle at a joint `p` is on: the segment before the joint keeps the
/// negative side, the one after it the rest.
fn joint_side(v: V2, d0: V2, d1: V2, p: V2) -> f32 {
    let mut n = [d0[0] + d1[0], d0[1] + d1[1]];
    if dot(n, n) < 1e-12 {
        n = d1;
    }
    dot(sub(p, v), n)
}

/// The margin, in shape units, around a shape that its quad covers: past it, nothing is drawn.
fn pad(i: &Instance, scale: f32) -> f32 {
    i.rg[2] + (i.dash[3] + 3.0) / scale
}

/// The four corners of the quad an instance is drawn over, in shape units.
pub(crate) fn quad(i: &Instance, scale: f32) -> [V2; 4] {
    let kind = i.u[0] & KIND;
    let pad = pad(i, scale);
    if kind == SEGMENT {
        let (a, b) = ([i.ab[0], i.ab[1]], [i.ab[2], i.ab[3]]);
        let d = sub(b, a);
        let l = len(d);
        let dir = if l > 0.0 { [d[0] / l, d[1] / l] } else { [1.0, 0.0] };
        let n = [-dir[1], dir[0]];
        let r = 2.0 * i.rg[0].max(i.rg[1]) + pad + 0.5 / scale;
        let at = |along: f32, across: f32| {
            [
                a[0] + dir[0] * along + n[0] * across,
                a[1] + dir[1] * along + n[1] * across,
            ]
        };
        [at(-r, -r), at(l + r, -r), at(-r, r), at(l + r, r)]
    } else {
        let c = [i.ab[0], i.ab[1]];
        let half = if kind == RECT {
            let m = i.rg[1] + pad + 0.5 / scale;
            [i.ab[2] + m, i.ab[3] + m]
        } else {
            let h = i.rg[0] + i.rg[1] + pad + 0.5 / scale;
            [h, h]
        };
        [
            [c[0] - half[0], c[1] - half[1]],
            [c[0] + half[0], c[1] - half[1]],
            [c[0] - half[0], c[1] + half[1]],
            [c[0] + half[0], c[1] + half[1]],
        ]
    }
}

/// Pixels under a half-width this thin draw it half a pixel and fade by how much thinner it is.
fn thin(r: f32, scale: f32) -> (f32, f32) {
    let px = r * scale;
    if px < 0.5 { (0.5 / scale, 2.0 * px) } else { (r, 1.0) }
}

/// An instance's premultiplied color at `p` (in shape units), drawn `scale` pixels to the unit.
pub(crate) fn shade(i: &Instance, p: V2, scale: f32) -> [f32; 4] {
    let flags = i.u[0];
    let kind = flags & KIND;
    let mut alpha = 1.0;
    let mut t = 0.0;
    let d;
    if kind == SEGMENT {
        let (a, b) = ([i.ab[0], i.ab[1]], [i.ab[2], i.ab[3]]);
        let dv = sub(b, a);
        let l = len(dv);
        let dir = unit(dv);
        if flags & JOIN_START != 0 && joint_side(a, unit(sub(a, [i.pn[0], i.pn[1]])), dir, p) < 0.0 {
            return [0.0; 4];
        }
        if flags & JOIN_END != 0 && joint_side(b, dir, unit(sub([i.pn[2], i.pn[3]], b)), p) >= 0.0 {
            return [0.0; 4];
        }
        let q = sub(p, a);
        let u = dot(q, dir);
        let perp = (q[0] * dir[1] - q[1] * dir[0]).abs();
        t = if l > 0.0 { (u / l).clamp(0.0, 1.0) } else { 0.0 };
        let r;
        (r, alpha) = thin(i.rg[0] + (i.rg[1] - i.rg[0]) * t, scale);
        // Signed distance along the line past its ends (negative between them), then past a dash's.
        let mut along = (-u).max(u - l);
        if flags & DASHED != 0 {
            let (on, off) = (i.dash[0], i.dash[1]);
            let period = on + off;
            let s = i.dash[2] + u.clamp(0.0, l);
            let m = s - period * (s / period).floor();
            let da = if m <= on {
                -m.min(on - m)
            } else {
                (m - on).min(period - m)
            };
            along = along.max(da);
        }
        let cap = if u < l * 0.5 {
            (flags >> CAP_START) & 3
        } else {
            (flags >> CAP_END) & 3
        };
        d = match cap {
            1 => along.max(perp - r),
            2 => (along - r).max(perp - r),
            _ => len([along.max(0.0), perp]) - r,
        };
    } else if kind == DISC {
        let c = [i.ab[0], i.ab[1]];
        let dist = len(sub(p, c));
        if i.rg[1] > 0.0 {
            let rb;
            (rb, alpha) = thin(i.rg[1], scale);
            d = (dist - i.rg[0]).abs() - rb;
        } else {
            let (r, a) = thin(i.rg[0], scale);
            alpha = a * a;
            d = dist - r;
            t = if r > 0.0 { (dist / r).min(1.0) } else { 0.0 };
        }
    } else if kind == ARC || kind == PIE {
        let c = [i.ab[0], i.ab[1]];
        let mid = [i.pn[0], i.pn[1]];
        let sc = [i.pn[2], i.pn[3]];
        let q0 = sub(p, c);
        let mut q = [dot(q0, mid), -q0[0] * mid[1] + q0[1] * mid[0]];
        let half = sc[1].atan2(sc[0]);
        let angle = q[1].atan2(q[0]);
        q[1] = q[1].abs();
        let cross = sc[0] * q[1] - sc[1] * q[0];
        if kind == ARC {
            t = if half > 0.0 {
                (0.5 + angle / (2.0 * half)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let rb;
            (rb, alpha) = thin(i.rg[1], scale);
            let r = i.rg[0];
            d = if cross > 0.0 {
                len(sub(q, [sc[0] * r, sc[1] * r]))
            } else {
                (len(q) - r).abs()
            } - rb;
        } else {
            let r = i.rg[0];
            t = if r > 0.0 { (len(q) / r).min(1.0) } else { 0.0 };
            let l = len(q) - r;
            let k = dot(q, sc).clamp(0.0, r);
            let m = len(sub(q, [sc[0] * k, sc[1] * k]));
            d = l.max(m * sign(cross));
        }
    } else {
        let c = [i.ab[0], i.ab[1]];
        let r = i.rg[0];
        let q = [(p[0] - c[0]).abs() - i.ab[2] + r, (p[1] - c[1]).abs() - i.ab[3] + r];
        let mut box_d = len([q[0].max(0.0), q[1].max(0.0)]) + q[0].max(q[1]).min(0.0) - r;
        if i.rg[1] > 0.0 {
            let rb;
            (rb, alpha) = thin(i.rg[1], scale);
            box_d = box_d.abs() - rb;
        }
        d = box_d;
    }
    let px = d * scale;
    let ramp = 1.0 + i.dash[3];
    let cover = (0.5 - px / ramp).clamp(0.0, 1.0) * alpha;
    let mut glow = 0.0;
    if i.rg[2] > 0.0 {
        let k = (1.0 - px.max(0.0) / (i.rg[2] * scale)).clamp(0.0, 1.0);
        glow = k * k * i.rg[3] * alpha * (1.0 - cover);
    }
    let (c0, c1) = (unpack(i.u[1]), unpack(i.u[2]));
    let col: [f32; 4] = std::array::from_fn(|k| c0[k] + (c1[k] - c0[k]) * t);
    let a = col[3] * cover;
    let light = a + col[3] * glow;
    let out_a = if flags & ADD != 0 { 0.0 } else { a };
    [col[0] * light, col[1] * light, col[2] * light, out_a]
}
