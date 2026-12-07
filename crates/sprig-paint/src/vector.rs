//! Vector paths: SVG path data and shapes, flattened to lines and stroked, for [`crate::cpu::path_mask`] to fill.
//!
//! A path is kept in its own coordinates and drawn through an affine [`Transform`]. Curves are flattened in device
//! space to a tenth of a pixel, and strokes are outlined before the transform, so a stretched stroke is stretched
//! as SVG stretches it.

use std::f32::consts::PI;
use std::sync::Arc;

pub type Point = [f32; 2];

/// An affine transform `[a, b, c, d, e, f]`, in SVG's order: x' = a x + c y + e, y' = b x + d y + f.
pub type Transform = [f32; 6];

pub const IDENTITY: Transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `p` through `t`.
pub fn apply(t: &Transform, p: Point) -> Point {
    [t[0] * p[0] + t[2] * p[1] + t[4], t[1] * p[0] + t[3] * p[1] + t[5]]
}

/// `inner`, then `outer`.
pub fn concat(outer: &Transform, inner: &Transform) -> Transform {
    let [a1, b1, c1, d1, e1, f1] = *outer;
    let [a2, b2, c2, d2, e2, f2] = *inner;
    [
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    ]
}

/// The transform that undoes `t`, if it has one.
pub fn invert(t: &Transform) -> Option<Transform> {
    let [a, b, c, d, e, f] = *t;
    let det = a * d - b * c;
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let (a2, b2, c2, d2) = (d / det, -b / det, -c / det, a / det);
    Some([a2, b2, c2, d2, -(a2 * e + c2 * f), -(b2 * e + d2 * f)])
}

/// Whether `t` only moves things.
#[inline]
pub fn is_translation(t: &Transform) -> bool {
    t[0] == 1.0 && t[1] == 0.0 && t[2] == 0.0 && t[3] == 1.0
}

/// The bounds of the rectangle `x0, y0, x1, y1` through `t`.
pub fn bounds(t: &Transform, r: [f32; 4]) -> [f32; 4] {
    let ps = [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]].map(|p| apply(t, p));
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in ps {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    b
}

/// How much `t` scales lengths at most (its largest singular value).
pub fn max_scale(t: &Transform) -> f32 {
    let [a, b, c, d, ..] = *t;
    let s = a * a + b * b + c * c + d * d;
    let det = a * d - b * c;
    let disc = (s * s - 4.0 * det * det).max(0.0).sqrt();
    ((s + disc) / 2.0).sqrt()
}

/// One step of a path. `Move` starts a subpath, `Close` ends one with a line back to its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

/// A path in its own coordinates, with a hash of its segments that renderers key cached masks by.
#[derive(Clone, Debug, Default)]
pub struct Path {
    segs: Vec<Seg>,
    key: u64,
}

/// Paths with different keys differ, found without reading their segments.
impl PartialEq for Path {
    fn eq(&self, other: &Path) -> bool {
        // The same path (one `Arc` in two lists) is equal without reading its points.
        std::ptr::eq(self, other) || (self.key == other.key && self.segs == other.segs)
    }
}

impl Path {
    pub fn segs(&self) -> &[Seg] {
        &self.segs
    }

    /// The path with every point moved through `t`.
    pub fn transformed(&self, t: &Transform) -> Path {
        let p = |q: &Point| apply(t, *q);
        let segs: Vec<Seg> = self
            .segs
            .iter()
            .map(|s| match s {
                Seg::Move(a) => Seg::Move(p(a)),
                Seg::Line(a) => Seg::Line(p(a)),
                Seg::Quad(c, a) => Seg::Quad(p(c), p(a)),
                Seg::Cubic(c1, c2, a) => Seg::Cubic(p(c1), p(c2), p(a)),
                Seg::Close => Seg::Close,
            })
            .collect();
        Path { key: key(&segs), segs }
    }

    /// A hash of the segments: equal paths have equal keys.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn is_empty(&self) -> bool {
        self.segs.iter().all(|s| matches!(s, Seg::Move(_) | Seg::Close))
    }
}

/// FNV-1a, 64-bit: a stable hash with no dependency.
pub(crate) struct Fnv(pub u64);

impl Fnv {
    pub fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    pub fn u32(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    pub fn bytes(&mut self, v: &[u8]) {
        for &b in v {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Builds a [`Path`].
#[derive(Default)]
pub struct PathBuilder {
    segs: Vec<Seg>,
    start: Point,
    cur: Point,
    /// Whether a subpath is open (the last step wasn't `Close`, and there's been a `Move`).
    open: bool,
}

impl PathBuilder {
    pub fn new() -> PathBuilder {
        PathBuilder::default()
    }

    /// The current point.
    pub fn current(&self) -> Point {
        self.cur
    }

    pub fn move_to(&mut self, p: Point) {
        self.segs.push(Seg::Move(p));
        (self.start, self.cur, self.open) = (p, p, true);
    }

    /// Starts a subpath at the current point when drawing follows a `Close` (or nothing).
    fn ensure_open(&mut self) {
        if !self.open {
            let p = self.cur;
            self.move_to(p);
        }
    }

    pub fn line_to(&mut self, p: Point) {
        self.ensure_open();
        self.segs.push(Seg::Line(p));
        self.cur = p;
    }

    pub fn quad_to(&mut self, c: Point, p: Point) {
        self.ensure_open();
        self.segs.push(Seg::Quad(c, p));
        self.cur = p;
    }

    pub fn cubic_to(&mut self, c1: Point, c2: Point, p: Point) {
        self.ensure_open();
        self.segs.push(Seg::Cubic(c1, c2, p));
        self.cur = p;
    }

    pub fn close(&mut self) {
        if self.open {
            self.segs.push(Seg::Close);
            self.cur = self.start;
            self.open = false;
        }
    }

    /// An elliptical arc to `p`, as SVG's `A` command draws it: radii `rx`, `ry`, the ellipse turned by `rotation`
    /// degrees, taking the large or small way round, and sweeping clockwise (in y-down coordinates) or not.
    pub fn arc_to(&mut self, rx: f32, ry: f32, rotation: f32, large: bool, sweep: bool, p: Point) {
        let p0 = self.cur;
        if p0 == p {
            return;
        }
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx == 0.0 || ry == 0.0 {
            self.line_to(p);
            return;
        }
        // SVG's conversion from endpoints to a center (its implementation notes, F.6.5).
        let (s, c) = rotation.to_radians().sin_cos();
        let (dx, dy) = ((p0[0] - p[0]) / 2.0, (p0[1] - p[1]) / 2.0);
        let (x1, y1) = (c * dx + s * dy, -s * dx + c * dy);
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            let k = lambda.sqrt();
            rx *= k;
            ry *= k;
        }
        let (rx2, ry2) = (rx * rx, ry * ry);
        let num = rx2 * ry2 - rx2 * y1 * y1 - ry2 * x1 * x1;
        let den = rx2 * y1 * y1 + ry2 * x1 * x1;
        let mut k = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
        if large == sweep {
            k = -k;
        }
        let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
        let (cx, cy) = (
            c * cx1 - s * cy1 + (p0[0] + p[0]) / 2.0,
            s * cx1 + c * cy1 + (p0[1] + p[1]) / 2.0,
        );
        let angle = |u: Point, v: Point| (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
        let u = [(x1 - cx1) / rx, (y1 - cy1) / ry];
        let v = [(-x1 - cx1) / rx, (-y1 - cy1) / ry];
        let theta = angle([1.0, 0.0], u);
        let mut delta = angle(u, v);
        if !sweep && delta > 0.0 {
            delta -= 2.0 * PI;
        } else if sweep && delta < 0.0 {
            delta += 2.0 * PI;
        }
        // Quarter turns at most, each a cubic.
        let n = (delta.abs() / (PI / 2.0) - 1e-4).ceil().max(1.0) as usize;
        let step = delta / n as f32;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let map = |q: Point| [cx + c * rx * q[0] - s * ry * q[1], cy + s * rx * q[0] + c * ry * q[1]];
        for i in 0..n {
            let (s1, c1) = (theta + i as f32 * step).sin_cos();
            let (s2, c2) = (theta + (i + 1) as f32 * step).sin_cos();
            let end = if i + 1 == n { p } else { map([c2, s2]) };
            self.cubic_to(map([c1 - k * s1, s1 + k * c1]), map([c2 + k * s2, s2 - k * c2]), end);
        }
    }

    /// A rectangle, with corners rounded by `rx` and `ry` as SVG's `rect` rounds them.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
        if rx == 0.0 || ry == 0.0 {
            self.move_to([x, y]);
            self.line_to([x + w, y]);
            self.line_to([x + w, y + h]);
            self.line_to([x, y + h]);
            self.close();
            return;
        }
        self.move_to([x + rx, y]);
        self.line_to([x + w - rx, y]);
        self.arc_to(rx, ry, 0.0, false, true, [x + w, y + ry]);
        self.line_to([x + w, y + h - ry]);
        self.arc_to(rx, ry, 0.0, false, true, [x + w - rx, y + h]);
        self.line_to([x + rx, y + h]);
        self.arc_to(rx, ry, 0.0, false, true, [x, y + h - ry]);
        self.line_to([x, y + ry]);
        self.arc_to(rx, ry, 0.0, false, true, [x + rx, y]);
        self.close();
    }

    /// An ellipse, drawn clockwise from its rightmost point as SVG's `ellipse` and `circle` are.
    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        // The usual four cubics, each a quarter turn.
        let k = 0.552_284_8;
        let (kx, ky) = (k * rx, k * ry);
        self.move_to([cx + rx, cy]);
        self.cubic_to([cx + rx, cy + ky], [cx + kx, cy + ry], [cx, cy + ry]);
        self.cubic_to([cx - kx, cy + ry], [cx - rx, cy + ky], [cx - rx, cy]);
        self.cubic_to([cx - rx, cy - ky], [cx - kx, cy - ry], [cx, cy - ry]);
        self.cubic_to([cx + kx, cy - ry], [cx + rx, cy - ky], [cx + rx, cy]);
        self.close();
    }

    /// A polyline through `points`, closed into a polygon with `close`.
    pub fn polyline(&mut self, points: &[Point], close: bool) {
        let Some((&first, rest)) = points.split_first() else {
            return;
        };
        self.move_to(first);
        for &p in rest {
            self.line_to(p);
        }
        if close {
            self.close();
        }
    }

    /// Makes room for `n` more segments.
    pub fn reserve(&mut self, n: usize) {
        self.segs.reserve(n);
    }

    /// A builder that fills `path` again, reusing its memory: [`PathBuilder::finish_into`] puts it back.
    pub fn reuse(path: &mut Path) -> PathBuilder {
        let mut segs = std::mem::take(&mut path.segs);
        segs.clear();
        PathBuilder {
            segs,
            ..PathBuilder::default()
        }
    }

    /// Finishes into `path`, replacing what it held.
    pub fn finish_into(self, path: &mut Path) {
        path.key = key(&self.segs);
        path.segs = self.segs;
    }

    pub fn finish(self) -> Path {
        Path {
            key: key(&self.segs),
            segs: self.segs,
        }
    }
}

/// The content hash of a path's segments, a word at a time (a path is hashed whenever one is built, as
/// animations do every frame).
fn key(segs: &[Seg]) -> u64 {
    let mut h = Words::new();
    let point = |h: &mut Words, p: &Point| {
        h.u32(p[0].to_bits());
        h.u32(p[1].to_bits());
    };
    for s in segs {
        match s {
            Seg::Move(p) => {
                h.u32(0);
                point(&mut h, p);
            }
            Seg::Line(p) => {
                h.u32(1);
                point(&mut h, p);
            }
            Seg::Quad(c, p) => {
                h.u32(2);
                point(&mut h, c);
                point(&mut h, p);
            }
            Seg::Cubic(a, b, p) => {
                h.u32(3);
                point(&mut h, a);
                point(&mut h, b);
                point(&mut h, p);
            }
            Seg::Close => h.u32(4),
        }
    }
    h.finish()
}

/// A 64-bit hash of 32-bit words: each multiplied in and its high bits folded down, and the whole mixed at the
/// end (MurmurHash3's finalizer).
struct Words(u64);

impl Words {
    fn new() -> Words {
        Words(0xcbf2_9ce4_8422_2325)
    }

    fn u32(&mut self, v: u32) {
        let h = (self.0 ^ u64::from(v)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = h ^ (h >> 32);
    }

    fn finish(self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

/// Reads SVG path data (`d`). Like SVG, it draws up to the first error, and reports whether there was one.
pub fn parse_path_data(d: &str) -> (Path, bool) {
    let mut p = PathBuilder::new();
    let mut r = Numbers::new(d);
    let mut cmd = 0u8;
    // The last curve's second control point, for `S` and `T` to reflect.
    let mut last_cubic: Option<Point> = None;
    let mut last_quad: Option<Point> = None;
    let mut ok = true;
    loop {
        r.skip_separators();
        let Some(&c) = r.bytes.get(r.pos) else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            r.pos += 1;
            if matches!(c, b'Z' | b'z') {
                p.close();
                (last_cubic, last_quad) = (None, None);
                continue;
            }
        } else if cmd == 0 || matches!(cmd, b'Z' | b'z') {
            ok = false;
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let o = if rel { p.current() } else { [0.0, 0.0] };
        let pt = |r: &mut Numbers<'_>| -> Option<Point> { Some([r.number()? + o[0], r.number()? + o[1]]) };
        let done = (|| -> Option<()> {
            let (mut cubic, mut quad) = (None, None);
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    p.move_to(pt(&mut r)?);
                    // Pairs after a moveto are linetos.
                    cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => p.line_to(pt(&mut r)?),
                b'H' => {
                    let x = r.number()? + o[0];
                    p.line_to([x, p.current()[1]]);
                }
                b'V' => {
                    let y = r.number()? + o[1];
                    p.line_to([p.current()[0], y]);
                }
                b'C' => {
                    let (c1, c2, e) = (pt(&mut r)?, pt(&mut r)?, pt(&mut r)?);
                    p.cubic_to(c1, c2, e);
                    cubic = Some(c2);
                }
                b'S' => {
                    let cur = p.current();
                    let c1 = last_cubic.map_or(cur, |c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]);
                    let (c2, e) = (pt(&mut r)?, pt(&mut r)?);
                    p.cubic_to(c1, c2, e);
                    cubic = Some(c2);
                }
                b'Q' => {
                    let (c, e) = (pt(&mut r)?, pt(&mut r)?);
                    p.quad_to(c, e);
                    quad = Some(c);
                }
                b'T' => {
                    let cur = p.current();
                    let c = last_quad.map_or(cur, |c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]);
                    let e = pt(&mut r)?;
                    p.quad_to(c, e);
                    quad = Some(c);
                }
                b'A' => {
                    let (rx, ry, rot) = (r.number()?, r.number()?, r.number()?);
                    let (large, sweep) = (r.flag()?, r.flag()?);
                    let e = pt(&mut r)?;
                    p.arc_to(rx, ry, rot, large, sweep, e);
                }
                _ => return None,
            }
            (last_cubic, last_quad) = (cubic, quad);
            Some(())
        })();
        if done.is_none() {
            ok = false;
            break;
        }
    }
    (p.finish(), ok)
}

/// Numbers in SVG's attribute syntax: separated by whitespace or commas, or by nothing where a sign or a second
/// decimal point starts the next.
pub(crate) struct Numbers<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Numbers<'a> {
    pub fn new(s: &'a str) -> Numbers<'a> {
        Numbers {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    pub fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.pos += 1;
        }
    }

    pub fn at_end(&mut self) -> bool {
        self.skip_separators();
        self.pos >= self.bytes.len()
    }

    pub fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let b = self.bytes;
        let start = self.pos;
        let mut i = start;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let digits = |i: &mut usize| {
            let s = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            *i > s
        };
        let int = digits(&mut i);
        let mut frac = false;
        if b.get(i) == Some(&b'.') {
            i += 1;
            frac = digits(&mut i);
        }
        if !int && !frac {
            return None;
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            if matches!(b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if digits(&mut j) {
                i = j;
            }
        }
        let v = std::str::from_utf8(&b[start..i]).ok()?.parse().ok()?;
        self.pos = i;
        Some(v)
    }

    /// An arc flag: one `0` or `1`, which needn't be separated from what follows.
    pub fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        let f = match self.bytes.get(self.pos)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.pos += 1;
        Some(f)
    }
}

/// A list of numbers, as `points` and `viewBox` hold; `None` if anything else is in it.
pub fn parse_numbers(s: &str, out: &mut Vec<f32>) -> Option<()> {
    out.clear();
    let mut r = Numbers::new(s);
    while !r.at_end() {
        out.push(r.number()?);
    }
    Some(())
}

/// SVG's `transform` attribute: `matrix`, `translate`, `scale`, `rotate`, `skewX` and `skewY`, applied left to
/// right as written (the first is outermost).
pub fn parse_transform(s: &str) -> Option<Transform> {
    let mut t = IDENTITY;
    let mut rest = s.trim();
    let mut args = [0.0f32; 6];
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open..].find(')')? + open;
        let name = rest[..open].trim();
        let mut r = Numbers::new(&rest[open + 1..close]);
        let mut n = 0;
        while !r.at_end() {
            if n == 6 {
                return None;
            }
            args[n] = r.number()?;
            n += 1;
        }
        let a = &args[..n];
        let m: Transform = match (name, a.len()) {
            ("matrix", 6) => [a[0], a[1], a[2], a[3], a[4], a[5]],
            ("translate", 1) => [1.0, 0.0, 0.0, 1.0, a[0], 0.0],
            ("translate", 2) => [1.0, 0.0, 0.0, 1.0, a[0], a[1]],
            ("scale", 1) => [a[0], 0.0, 0.0, a[0], 0.0, 0.0],
            ("scale", 2) => [a[0], 0.0, 0.0, a[1], 0.0, 0.0],
            ("rotate", 1 | 3) => {
                let (s, c) = a[0].to_radians().sin_cos();
                let r = [c, s, -s, c, 0.0, 0.0];
                if a.len() == 3 {
                    let (cx, cy) = (a[1], a[2]);
                    concat(
                        &concat(&[1.0, 0.0, 0.0, 1.0, cx, cy], &r),
                        &[1.0, 0.0, 0.0, 1.0, -cx, -cy],
                    )
                } else {
                    r
                }
            }
            ("skewX", 1) => [1.0, 0.0, a[0].to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", 1) => [1.0, a[0].to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => return None,
        };
        t = concat(&t, &m);
        rest = rest[close + 1..].trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    Some(t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

/// How a path is stroked, in its own units.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f32,
    /// `None` for a solid stroke. Shared, as most strokes have none and a command keeps its size down.
    pub dash: Option<Arc<Dash>>,
}

impl Default for Stroke {
    fn default() -> Stroke {
        Stroke {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dash: None,
        }
    }
}

/// Longest dash pattern kept: SVG's odd-length patterns are doubled, so this is four values written.
pub const MAX_DASHES: usize = 8;

/// A dash pattern: dash and gap lengths in turn, in the path's units, repeated along each subpath from `offset`
/// into the pattern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dash {
    array: [f32; MAX_DASHES],
    len: u8,
    pub offset: f32,
}

impl Dash {
    /// A pattern as SVG reads `stroke-dasharray`: an odd count repeats once more, and `None` (a solid stroke) for
    /// no lengths, a negative one, or all zeros. Past [`MAX_DASHES`] lengths, the rest are dropped (an even count
    /// kept).
    pub fn new(lengths: &[f32], offset: f32) -> Option<Dash> {
        if lengths.is_empty() || lengths.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return None;
        }
        if lengths.iter().sum::<f32>() <= 0.0 || !offset.is_finite() {
            return None;
        }
        let mut array = [0.0; MAX_DASHES];
        let mut len = 0;
        let doubled = if lengths.len() % 2 == 1 { 2 } else { 1 };
        for &v in lengths.iter().cycle().take(lengths.len() * doubled).take(MAX_DASHES) {
            array[len] = v;
            len += 1;
        }
        len -= len % 2;
        Some(Dash {
            array,
            len: len as u8,
            offset,
        })
    }

    pub fn lengths(&self) -> &[f32] {
        &self.array[..self.len as usize]
    }
}

/// Cuts `polylines` into their dashes: open polylines, a single point for a dash of zero length (which round and
/// square caps draw as a dot). The pattern starts again on each subpath; a closed one whose first and last dash
/// meet at its start joins them.
pub fn dash(polylines: &Polylines, d: &Dash, out: &mut Polylines) {
    let lengths = d.lengths();
    let period: f32 = lengths.iter().sum();
    // A pattern so fine it would make more dashes than pixels: drawn solid.
    let total: f32 = polylines
        .iter()
        .map(|(l, closed)| {
            let open: f32 = l.windows(2).map(|w| dist(w[0], w[1])).sum();
            let back = match (closed, l.first(), l.last()) {
                (true, Some(&a), Some(&b)) => dist(a, b),
                _ => 0.0,
            };
            open + back
        })
        .sum();
    if total / period > 100_000.0 {
        for (l, closed) in polylines.iter() {
            out.push_run(l.iter().copied(), closed);
        }
        return;
    }
    for (line, closed) in polylines.iter() {
        if line.is_empty() {
            continue;
        }
        let first_out = out.len();
        // Where the start falls in the pattern.
        let mut k = 0;
        let mut left = d.offset.rem_euclid(period);
        // Past whole dashes and gaps; one of zero length right at the start still counts (a dot).
        while left > lengths[k] || (left == lengths[k] && left > 0.0) {
            left -= lengths[k];
            k = (k + 1) % lengths.len();
        }
        let mut remain = lengths[k] - left;
        let starts_on = k % 2 == 0;
        if starts_on {
            out.push(line[0]);
        }
        let n = line.len();
        let segs = if closed { n } else { n - 1 };
        for i in 0..segs {
            let (a, b) = (line[i], line[(i + 1) % n]);
            let l = dist(a, b);
            let mut t = 0.0;
            // Each end of a dash or a gap inside this segment. The pattern's total is positive, so this ends.
            while l - t >= remain {
                t += remain;
                let p = if l > 0.0 { lerp(a, b, t / l) } else { a };
                out.push(p);
                if k % 2 == 0 {
                    out.end(false);
                }
                k = (k + 1) % lengths.len();
                remain = lengths[k];
            }
            remain -= l - t;
            if k % 2 == 0 {
                out.push(b);
            }
        }
        if k % 2 == 0 && !out.open().is_empty() {
            if closed && starts_on && out.len() == first_out {
                // Never off: the whole subpath, still closed.
                out.discard_open();
                out.push_run(line.iter().copied(), true);
            } else if closed && starts_on {
                // The last dash runs into the first, through the start.
                out.join_open_before(first_out);
            } else {
                out.end(false);
            }
        } else {
            // Points of a gap's end that no dash took up.
            out.discard_open();
        }
    }
}

fn dist(a: Point, b: Point) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Whether a path is filled or stroked.
#[derive(Clone, Debug, PartialEq)]
pub enum PathStyle {
    Fill(FillRule),
    Stroke(Stroke),
}

impl PathStyle {
    /// A hash of the style, for keying cached masks.
    pub fn key(&self) -> u64 {
        let mut h = Fnv::new();
        match self {
            PathStyle::Fill(rule) => {
                h.u32(0);
                h.u32(*rule as u32);
            }
            PathStyle::Stroke(s) => {
                h.u32(1);
                h.f32(s.width);
                h.u32(s.cap as u32);
                h.u32(s.join as u32);
                h.f32(s.miter_limit);
                if let Some(d) = &s.dash {
                    for &v in d.lengths() {
                        h.f32(v);
                    }
                    h.f32(d.offset);
                }
            }
        }
        h.0
    }
}

/// What a path's mask is cached by: the path, the linear part of its transform, its quarter-pixel offset and
/// its style. Equal keys draw equal masks.
pub type MaskKey = (u64, [u32; 4], [u8; 2], u64);

pub fn mask_key(path: &Path, t: &Transform, sub: [u8; 2], style: &PathStyle) -> MaskKey {
    (
        path.key(),
        [t[0].to_bits(), t[1].to_bits(), t[2].to_bits(), t[3].to_bits()],
        sub,
        style.key(),
    )
}

/// The key of a clip path's mask ([`crate::ClipPath`]): its parts, drawn through `t` shifted by `sub`.
pub fn clip_key(parts: &[crate::ClipPart], t: &Transform, sub: [u8; 2]) -> MaskKey {
    let mut h = Fnv::new();
    for p in parts {
        h.bytes(&p.path.key().to_le_bytes());
        let rule = match p.rule {
            FillRule::NonZero => 0,
            FillRule::EvenOdd => 1,
        };
        h.u32(rule | (p.op as u32) << 1 | u32::from(p.inverted) << 3);
        h.u32(p.alpha.to_bits());
    }
    // Apart from every path style's key.
    const CLIP: u64 = 0x636c_6970_5f6d_6b31;
    (
        h.0,
        [t[0].to_bits(), t[1].to_bits(), t[2].to_bits(), t[3].to_bits()],
        sub,
        CLIP,
    )
}

/// The largest distance, in device pixels, a flattened curve strays from the curve.
const TOLERANCE: f32 = 0.1;

/// Polylines in one buffer: each is a run of points and whether it's closed. Cleared and filled again, it keeps
/// its memory.
#[derive(Clone, Debug, Default)]
pub struct Polylines {
    points: Vec<Point>,
    /// Where each run ends in `points`, and whether it's closed.
    runs: Vec<(usize, bool)>,
    /// Where the open run starts.
    start: usize,
}

impl Polylines {
    pub fn clear(&mut self) {
        self.points.clear();
        self.runs.clear();
        self.start = 0;
    }

    /// How many runs there are.
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Run `i`.
    pub fn get(&self, i: usize) -> (&[Point], bool) {
        let from = if i == 0 { 0 } else { self.runs[i - 1].0 };
        let (to, closed) = self.runs[i];
        (&self.points[from..to], closed)
    }

    /// Run `i`'s points, to change in place.
    pub fn get_mut(&mut self, i: usize) -> &mut [Point] {
        let from = if i == 0 { 0 } else { self.runs[i - 1].0 };
        &mut self.points[from..self.runs[i].0]
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[Point], bool)> {
        (0..self.runs.len()).map(|i| self.get(i))
    }

    /// Appends `other`'s runs (when neither has one open).
    pub fn append(&mut self, other: &Polylines) {
        let base = self.points.len();
        self.points.extend_from_slice(&other.points);
        self.runs
            .extend(other.runs.iter().map(|&(end, closed)| (base + end, closed)));
        self.start = self.points.len();
    }

    /// Every run's points, one after another.
    pub fn points(&self) -> &[Point] {
        &self.points[..self.start]
    }

    /// Adds a point to the open run.
    pub fn push(&mut self, p: Point) {
        self.points.push(p);
    }

    /// Adds a whole run.
    pub fn push_run(&mut self, points: impl IntoIterator<Item = Point>, closed: bool) {
        self.points.extend(points);
        self.flush(closed);
    }

    /// Ends the open run: kept when it has two points, or one that isn't closed.
    pub fn end(&mut self, closed: bool) {
        self.flush(closed);
    }

    /// The open run's points.
    fn open(&self) -> &[Point] {
        &self.points[self.start..]
    }

    /// Drops the open run.
    fn discard_open(&mut self) {
        self.points.truncate(self.start);
    }

    /// Ends the open run by putting it, less its last point, in front of run `first`.
    fn join_open_before(&mut self, first: usize) {
        self.points.pop();
        let n = self.points.len() - self.start;
        let from = if first == 0 { 0 } else { self.runs[first - 1].0 };
        self.points[from..].rotate_right(n);
        for r in &mut self.runs[first..] {
            r.0 += n;
        }
        self.start = self.points.len();
    }

    fn flush(&mut self, closed: bool) {
        let n = self.points.len() - self.start;
        if n > 1 || (n == 1 && !closed) {
            self.runs.push((self.points.len(), closed));
        } else {
            self.points.truncate(self.start);
        }
        self.start = self.points.len();
    }
}

/// Flattens `path` into polylines: points through `out_t`, with as many as the curves need to stay within
/// `TOLERANCE` once drawn through `device`. Each polyline comes with whether its subpath was closed; they go after
/// what `out` holds.
pub fn flatten(path: &Path, device: &Transform, out_t: &Transform, out: &mut Polylines) {
    let cur = out;
    let mut at = [0.0, 0.0];
    let mut start = [0.0, 0.0];
    let dev = |p: Point| apply(device, p);
    for seg in path.segs() {
        match *seg {
            Seg::Move(p) => {
                cur.flush(false);
                cur.push(apply(out_t, p));
                (at, start) = (p, p);
            }
            Seg::Line(p) => {
                cur.push(apply(out_t, p));
                at = p;
            }
            Seg::Quad(c, p) => {
                let (a, b, e) = (dev(at), dev(c), dev(p));
                let d = (a[0] - 2.0 * b[0] + e[0]).hypot(a[1] - 2.0 * b[1] + e[1]);
                let n = ((d / (4.0 * TOLERANCE)).sqrt().ceil() as usize).clamp(1, 256);
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let q = [
                        u * u * at[0] + 2.0 * u * t * c[0] + t * t * p[0],
                        u * u * at[1] + 2.0 * u * t * c[1] + t * t * p[1],
                    ];
                    cur.push(apply(out_t, q));
                }
                at = p;
            }
            Seg::Cubic(c1, c2, p) => {
                let (a, b, c, e) = (dev(at), dev(c1), dev(c2), dev(p));
                let d1 = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                let d2 = (b[0] - 2.0 * c[0] + e[0]).hypot(b[1] - 2.0 * c[1] + e[1]);
                let n = ((0.75 * d1.max(d2) / TOLERANCE).sqrt().ceil() as usize).clamp(1, 256);
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let q = [
                        k0 * at[0] + k1 * c1[0] + k2 * c2[0] + k3 * p[0],
                        k0 * at[1] + k1 * c1[1] + k2 * c2[1] + k3 * p[1],
                    ];
                    cur.push(apply(out_t, q));
                }
                at = p;
            }
            Seg::Close => {
                cur.flush(true);
                at = start;
            }
        }
    }
    cur.flush(false);
}

/// Outlines strokes of `polylines` (in the path's units) as closed polygons that, filled with the nonzero rule once
/// each is turned the same way, cover the stroke. `scale` is how much the drawing scales lengths, to choose how
/// finely to draw round joins and caps.
pub fn stroke(polylines: &Polylines, s: &Stroke, scale: f32, out: &mut Polylines) {
    let hw = s.width / 2.0;
    if hw <= 0.0 {
        return;
    }
    // Enough sides that a round join strays less than the tolerance once drawn.
    let r = (hw * scale).max(TOLERANCE * 2.0);
    let sides = ((PI / (1.0 - TOLERANCE / r).clamp(-1.0, 1.0).acos()).ceil() as usize).clamp(8, 256);
    let circle = |c: Point, out: &mut Polylines| {
        out.push_run(
            (0..sides).map(|i| {
                let (sn, cs) = (2.0 * PI * i as f32 / sides as f32).sin_cos();
                [c[0] + hw * cs, c[1] + hw * sn]
            }),
            true,
        );
    };
    let add = |p: Point, d: Point, k: f32| [p[0] + d[0] * k, p[1] + d[1] * k];
    let mut pts: Vec<Point> = Vec::new();
    for (line, closed) in polylines.iter() {
        pts.clear();
        for &p in line {
            if pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        let mut closed = closed;
        if closed && pts.len() > 2 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() < 2 {
            // A zero-length subpath: a dot, where its caps draw one.
            if let Some(&p) = pts.first() {
                match s.cap {
                    LineCap::Round => circle(p, out),
                    LineCap::Square => out.push_run(
                        [
                            [p[0] - hw, p[1] - hw],
                            [p[0] + hw, p[1] - hw],
                            [p[0] + hw, p[1] + hw],
                            [p[0] - hw, p[1] + hw],
                        ],
                        true,
                    ),
                    LineCap::Butt => {}
                }
            }
            continue;
        }
        if pts.len() == 2 {
            closed = false;
        }
        let n = pts.len();
        let segs = if closed { n } else { n - 1 };
        let dir = |i: usize| {
            let (a, b) = (pts[i % n], pts[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l = dx.hypot(dy);
            [dx / l, dy / l]
        };
        for i in 0..segs {
            let d = dir(i);
            let nrm = [-d[1] * hw, d[0] * hw];
            let (mut a, mut b) = (pts[i], pts[(i + 1) % n]);
            if !closed && s.cap == LineCap::Square {
                if i == 0 {
                    a = add(a, d, -hw);
                }
                if i + 1 == segs {
                    b = add(b, d, hw);
                }
            }
            out.push_run(
                [add(a, nrm, 1.0), add(b, nrm, 1.0), add(b, nrm, -1.0), add(a, nrm, -1.0)],
                true,
            );
        }
        // Joins at every vertex between two segments.
        let joins = if closed { 0..n } else { 1..n - 1 };
        for v in joins {
            let (d0, d1) = (dir((v + n - 1) % n), dir(v));
            let p = pts[v];
            let cross = d0[0] * d1[1] - d0[1] * d1[0];
            let dot = d0[0] * d1[0] + d0[1] * d1[1];
            if cross.abs() < 1e-6 && dot > 0.0 {
                continue;
            }
            let (n0, n1) = ([-d0[1], d0[0]], [-d1[1], d1[0]]);
            // The outer side of the turn: the one its offsets open away from.
            let side = if n0[0] * d1[0] + n0[1] * d1[1] > 0.0 { -1.0 } else { 1.0 };
            let (q0, q1) = (add(p, n0, side * hw), add(p, n1, side * hw));
            match s.join {
                LineJoin::Round => circle(p, out),
                LineJoin::Bevel => out.push_run([p, q0, q1], true),
                LineJoin::Miter => {
                    // The miter's length over the stroke width is 1 / sin(half the angle between segments).
                    let ratio = 1.0 / ((1.0 + dot) / 2.0).max(0.0).sqrt();
                    let bis = [n0[0] + n1[0], n0[1] + n1[1]];
                    let bl = bis[0].hypot(bis[1]);
                    if ratio <= s.miter_limit && bl > 1e-6 {
                        let tip = add(p, [bis[0] / bl, bis[1] / bl], side * hw * ratio);
                        out.push_run([p, q0, tip, q1], true);
                    } else {
                        out.push_run([p, q0, q1], true);
                    }
                }
            }
        }
        if !closed && s.cap == LineCap::Round {
            circle(pts[0], out);
            circle(pts[n - 1], out);
        }
    }
}

/// Twice a polygon's signed area.
pub fn signed_area(poly: &[Point]) -> f32 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn path_data_reads_every_command() {
        let (p, ok) = parse_path_data("M10 20 l5-5h3v4 C1,2 3,4 5,6 s1 1 2 2 Q0 0 1 1 t2 2 a5 5 0 0 1 10 0 z m1 1");
        assert!(ok);
        let s = p.segs();
        assert_eq!(s[0], Seg::Move([10.0, 20.0]));
        assert_eq!(s[1], Seg::Line([15.0, 15.0]));
        assert_eq!(s[2], Seg::Line([18.0, 15.0]));
        assert_eq!(s[3], Seg::Line([18.0, 19.0]));
        assert_eq!(s[4], Seg::Cubic([1.0, 2.0], [3.0, 4.0], [5.0, 6.0]));
        // `s` reflects the last control point about the current point.
        assert_eq!(s[5], Seg::Cubic([7.0, 8.0], [6.0, 7.0], [7.0, 8.0]));
        assert!(matches!(s.last(), Some(Seg::Move(_))));
        assert!(s.contains(&Seg::Close));
    }

    #[test]
    fn packed_numbers_and_flags() {
        let (p, ok) = parse_path_data("M0,0L.5.5-1-1e1 A1 1 0 0110 0");
        assert!(ok);
        assert_eq!(p.segs()[1], Seg::Line([0.5, 0.5]));
        assert_eq!(p.segs()[2], Seg::Line([-1.0, -10.0]));
        assert!(matches!(p.segs().last(), Some(Seg::Cubic(_, _, [10.0, 0.0]))));
    }

    #[test]
    fn path_data_draws_up_to_an_error() {
        let (p, ok) = parse_path_data("M0 0 L10 10 L 5 x 20 20");
        assert!(!ok);
        assert_eq!(p.segs(), &[Seg::Move([0.0, 0.0]), Seg::Line([10.0, 10.0])]);
    }

    #[test]
    fn arcs_end_where_asked_and_bulge_the_right_way() {
        let mut b = PathBuilder::new();
        b.move_to([0.0, 0.0]);
        b.arc_to(5.0, 5.0, 0.0, false, true, [10.0, 0.0]);
        let p = b.finish();
        let mut lines = Polylines::default();
        flatten(&p, &IDENTITY, &IDENTITY, &mut lines);
        let pts = lines.get(0).0;
        assert_eq!(*pts.last().unwrap(), [10.0, 0.0]);
        // Sweep on, from left to right in y-down coordinates: the arc goes up (negative y).
        let top = pts.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        assert!(close(top, -5.0), "{top}");
    }

    #[test]
    fn transforms_compose_left_to_right() {
        let t = parse_transform("translate(10 20) scale(2)").unwrap();
        assert_eq!(apply(&t, [1.0, 1.0]), [12.0, 22.0]);
        let r = parse_transform("rotate(90, 10, 10)").unwrap();
        let p = apply(&r, [20.0, 10.0]);
        assert!(close(p[0], 10.0) && close(p[1], 20.0), "{p:?}");
        assert!(close(max_scale(&t), 2.0));
        assert!(parse_transform("spin(3)").is_none());
    }

    #[test]
    fn strokes_cover_their_width() {
        // A horizontal line stroked 4 wide with square caps is a 14 by 4 rectangle.
        let lines = runs(&[(&[[0.0, 0.0], [10.0, 0.0]], false)]);
        let mut out = Polylines::default();
        let s = Stroke {
            width: 4.0,
            cap: LineCap::Square,
            ..Stroke::default()
        };
        stroke(&lines, &s, 1.0, &mut out);
        assert_eq!(out.len(), 1);
        assert!(close(signed_area(out.get(0).0).abs() / 2.0, 56.0));
        // A right-angle miter adds a square at the corner.
        let lines = runs(&[(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], false)]);
        out.clear();
        stroke(
            &lines,
            &Stroke {
                width: 2.0,
                ..Stroke::default()
            },
            1.0,
            &mut out,
        );
        assert_eq!(out.len(), 3);
        assert!(close(signed_area(out.get(2).0).abs() / 2.0, 1.0));
    }

    fn area(path: &Path, t: &Transform, style: &PathStyle) -> f32 {
        let (_, _, sub) = crate::cpu::snap_path(t);
        crate::cpu::path_mask(path, t, style, sub).cov.iter().sum()
    }

    #[test]
    fn masks_cover_the_shape() {
        let fill = PathStyle::Fill(FillRule::NonZero);
        let mut b = PathBuilder::new();
        b.rect(0.0, 0.0, 10.0, 10.0, 0.0, 0.0);
        let rect = b.finish();
        assert!(close(area(&rect, &IDENTITY, &fill), 100.0));
        // Shifted by a fraction of a pixel, the coverage spreads but its total doesn't change.
        assert!(close(area(&rect, &[1.0, 0.0, 0.0, 1.0, 3.25, 7.5], &fill), 100.0));
        assert!(close(area(&rect, &[2.0, 0.0, 0.0, 3.0, 0.0, 0.0], &fill), 600.0));
        let mut b = PathBuilder::new();
        b.ellipse(20.0, 20.0, 10.0, 10.0);
        let circle = b.finish();
        // Flattened to within a tenth of a pixel, so a little under the true area.
        let a = area(&circle, &IDENTITY, &fill);
        assert!(a < PI * 100.0 && a > PI * 100.0 - 5.0, "{a}");
        // A stroke 2 wide around the circle covers the ring between radii 9 and 11.
        let ring = area(
            &circle,
            &IDENTITY,
            &PathStyle::Stroke(Stroke {
                width: 2.0,
                ..Stroke::default()
            }),
        );
        assert!((ring - PI * (121.0 - 81.0)).abs() < 3.0, "{ring}");
    }

    #[test]
    fn fill_rules_differ_on_holes() {
        // Two squares wound the same way: nonzero fills the inner one, evenodd leaves a hole.
        let (p, _) = parse_path_data("M0 0h20v20h-20z M5 5h10v10h-10z");
        assert!(close(area(&p, &IDENTITY, &PathStyle::Fill(FillRule::NonZero)), 400.0));
        assert!(close(area(&p, &IDENTITY, &PathStyle::Fill(FillRule::EvenOdd)), 300.0));
    }

    #[test]
    fn huge_paths_are_cut_off_at_the_mask_limit() {
        let mut b = PathBuilder::new();
        b.rect(0.0, 0.0, 5000.0, 10.0, 0.0, 0.0);
        let m = crate::cpu::path_mask(&b.finish(), &IDENTITY, &PathStyle::Fill(FillRule::NonZero), [0, 0]);
        assert_eq!(m.w, crate::cpu::MAX_PATH_MASK);
        // Every row inside is fully covered up to the cut.
        let row = &m.cov[5 * m.w..6 * m.w];
        assert!(row[1..].iter().all(|&c| close(c, 1.0)), "{:?}", &row[..4]);
    }

    fn spans(out: &Polylines) -> Vec<(f32, f32)> {
        out.iter().map(|(l, _)| (l[0][0], l[l.len() - 1][0])).collect()
    }

    fn runs(lines: &[(&[Point], bool)]) -> Polylines {
        let mut out = Polylines::default();
        for &(l, closed) in lines {
            out.push_run(l.iter().copied(), closed);
        }
        out
    }

    #[test]
    fn dash_patterns_read_as_svg_does() {
        assert_eq!(Dash::new(&[2.0], 0.0).unwrap().lengths(), [2.0, 2.0]);
        assert_eq!(
            Dash::new(&[1.0, 2.0, 3.0], 0.0).unwrap().lengths(),
            [1.0, 2.0, 3.0, 1.0, 2.0, 3.0]
        );
        assert_eq!(Dash::new(&[0.0, 0.0], 0.0), None);
        assert_eq!(Dash::new(&[1.0, -1.0], 0.0), None);
        assert_eq!(Dash::new(&[], 0.0), None);
        assert_eq!(Dash::new(&[1.0; 11], 0.0).unwrap().lengths().len(), MAX_DASHES);
    }

    #[test]
    fn dashes_cut_lines_from_their_offset() {
        let line = runs(&[(&[[0.0, 0.0], [4.0, 0.0], [10.0, 0.0]], false)]);
        let mut out = Polylines::default();
        dash(&line, &Dash::new(&[2.0, 1.0], 0.0).unwrap(), &mut out);
        assert_eq!(spans(&out), [(0.0, 2.0), (3.0, 5.0), (6.0, 8.0), (9.0, 10.0)]);
        // The dash across the corner keeps it.
        assert_eq!(out.get(1).0, [[3.0, 0.0], [4.0, 0.0], [5.0, 0.0]]);
        out.clear();
        dash(&line, &Dash::new(&[2.0, 1.0], 1.0).unwrap(), &mut out);
        assert_eq!(spans(&out), [(0.0, 1.0), (2.0, 4.0), (5.0, 7.0), (8.0, 10.0)]);
        // A negative offset counts back into the pattern.
        out.clear();
        dash(&line, &Dash::new(&[2.0, 1.0], -1.0).unwrap(), &mut out);
        assert_eq!(spans(&out)[0], (1.0, 3.0));
        // A dash of zero length is a dot.
        out.clear();
        dash(&line, &Dash::new(&[0.0, 5.0], 0.0).unwrap(), &mut out);
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|(l, _)| l.iter().all(|p| *p == l[0])));
    }

    #[test]
    fn closed_dashes_meet_at_the_start() {
        let ring: &[Point] = &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let square = runs(&[(ring, true)]);
        let mut out = Polylines::default();
        dash(&square, &Dash::new(&[3.0, 1.0], 2.0).unwrap(), &mut out);
        assert_eq!(out.len(), 4, "{out:?}");
        // The last dash, up the left side, runs on through the start to (1, 0).
        assert_eq!(out.get(0).0.first(), Some(&[0.0, 2.0]));
        assert_eq!(out.get(0).0.last(), Some(&[1.0, 0.0]));
        // The others are as cut.
        assert_eq!(spans(&out)[1..], [(2.0, 4.0), (4.0, 3.0), (2.0, 0.0)]);
        // Always on: still a closed ring.
        out.clear();
        dash(&square, &Dash::new(&[100.0, 1.0], 0.0).unwrap(), &mut out);
        assert_eq!(out.iter().collect::<Vec<_>>(), [(ring, true)]);
    }

    /// Paths hash apart however little they differ: a point nudged by one bit, a segment of another kind, or
    /// the same points in another order.
    #[test]
    fn path_keys_tell_paths_apart() {
        let mut keys = std::collections::HashSet::new();
        let mut n = 0;
        for i in 0..64u32 {
            for j in 0..64u32 {
                let (x, y) = (f32::from_bits(0x4120_0000 + i), f32::from_bits(0x4120_0000 + j));
                let mut a = PathBuilder::new();
                a.move_to([x, y]);
                a.line_to([y, x]);
                let mut b = PathBuilder::new();
                b.move_to([x, y]);
                b.quad_to([y, x], [y, x]);
                let mut c = PathBuilder::new();
                c.move_to([y, x]);
                c.line_to([x, y]);
                c.close();
                for p in [a, b, c] {
                    keys.insert(p.finish().key());
                    n += 1;
                }
            }
        }
        assert_eq!(keys.len(), n);
    }
}
