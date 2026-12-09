//! Drawing shape items: collecting geometry, painting it, and trimming paths.

use super::*;

/// A shape's path in its group's coordinates, and the transform from them to the layer's.
#[derive(Clone, Debug)]
pub(crate) struct Geom {
    pub(crate) path: Arc<Path>,
    pub(crate) xform: Transform,
}

/// A fill or stroke: the shapes before it in its group (and in groups before it), its group's transform and the
/// opacity of the groups it's in.
#[derive(Clone, Debug)]
pub(crate) struct Paint<'a> {
    pub(crate) item: &'a Item,
    pub(crate) geoms: std::ops::Range<usize>,
    pub(crate) xform: Transform,
    pub(crate) opacity: f32,
}

pub(crate) fn draw_shapes(
    items: &[Item],
    f: f32,
    world: &Transform,
    opacity: f32,
    out: &mut Vec<Cmd>,
    sc: &mut Scratch,
) {
    let mut paints = reuse(std::mem::take(&mut sc.paints));
    collect(
        items,
        f,
        world,
        IDENTITY,
        opacity,
        &mut sc.geoms,
        &mut paints,
        &mut sc.work,
    );
    // The first item is on top.
    for p in paints.iter().rev() {
        paint(p, &sc.geoms, f, world, out, &mut sc.work);
    }
    sc.paints = reuse(paints);
    for g in sc.geoms.drain(..) {
        recycle(&mut sc.work.paths, g.path);
    }
}

/// Gathers a group's shapes and paints in order. Geometry is final before anything is painted, since a trim
/// changes the shapes before it whether they're painted before or after it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect<'a>(
    items: &'a [Item],
    f: f32,
    world: &Transform,
    xform: Transform,
    opacity: f32,
    geoms: &mut Vec<Geom>,
    paints: &mut Vec<Paint<'a>>,
    w: &mut Work,
) {
    let start = geoms.len();
    for item in items {
        match item {
            Item::Group { items, tr } => {
                let (m, o) = match tr {
                    Some(t) => (t.matrix(f), t.o.get(f, 100.0) / 100.0),
                    None => (IDENTITY, 1.0),
                };
                if o > 0.0 {
                    collect(
                        items,
                        f,
                        world,
                        vector::concat(&xform, &m),
                        opacity * o,
                        geoms,
                        paints,
                        w,
                    );
                }
            }
            Item::Geo { geo, reversed, fixed } => geoms.push(Geom {
                path: match fixed {
                    Some(p) => Arc::clone(p),
                    None => new_path(&mut w.paths, |b| geo.build(f, *reversed, b)),
                },
                xform,
            }),
            Item::Trim { s, e, o, together } => trim(
                &mut geoms[start..],
                world,
                (opt(s, f, 0.0), opt(e, f, 100.0), opt(o, f, 0.0)),
                *together,
                w,
            ),
            _ => paints.push(Paint {
                item,
                geoms: start..geoms.len(),
                xform,
                opacity,
            }),
        }
    }
}

/// The color of a `c` property at `f`, times `alpha`.
pub(crate) fn color(c: &Option<Prop>, f: f32, alpha: f32) -> Color {
    let mut v = [0.0, 0.0, 0.0, 1.0];
    if let Some(c) = c {
        c.value(f, &mut v);
    }
    // Old files write 0 to 255.
    if v[..3].iter().any(|x| *x > 1.0) {
        for x in &mut v[..3] {
            *x /= 255.0;
        }
    }
    Color::rgba(v[0], v[1], v[2], (v[3] * alpha).clamp(0.0, 1.0))
}

pub(crate) fn paint(p: &Paint<'_>, geoms: &[Geom], f: f32, world: &Transform, out: &mut Vec<Cmd>, w: &mut Work) {
    let shapes = &geoms[p.geoms.clone()];
    if shapes.is_empty() {
        return;
    }
    // One path in the paint's coordinates: a shape's own when there's one in the same group.
    let path = if let [g] = shapes
        && g.xform == p.xform
    {
        Arc::clone(&g.path)
    } else {
        let Some(inv) = vector::invert(&p.xform) else { return };
        new_path(&mut w.paths, |b| {
            for g in shapes {
                append(b, &g.path, &vector::concat(&inv, &g.xform));
            }
        })
    };
    if path.is_empty() {
        return recycle(&mut w.paths, path);
    }
    let transform = vector::concat(world, &p.xform);
    let alpha = |o: &Option<Prop>| opt(o, f, 100.0) / 100.0 * p.opacity;
    let (style, brush) = match p.item {
        Item::Fill { c, o, rule } => (PathStyle::Fill(*rule), Brush::Solid(color(c, f, alpha(o)))),
        Item::Stroke { c, o, line } => (PathStyle::Stroke(line.at(f)), Brush::Solid(color(c, f, alpha(o)))),
        Item::GradFill { o, rule, g } => {
            let Some(b) = g.brush(f, &transform, alpha(o), w) else {
                return recycle(&mut w.paths, path);
            };
            (PathStyle::Fill(*rule), b)
        }
        Item::GradStroke { o, line, g } => {
            let Some(b) = g.brush(f, &transform, alpha(o), w) else {
                return recycle(&mut w.paths, path);
            };
            (PathStyle::Stroke(line.at(f)), b)
        }
        _ => return recycle(&mut w.paths, path),
    };
    if let Brush::Solid(c) = brush
        && c.is_transparent()
    {
        return recycle(&mut w.paths, path);
    }
    if let PathStyle::Stroke(s) = &style
        && (s.width.is_nan() || s.width <= 0.0)
    {
        return recycle(&mut w.paths, path);
    }
    out.push(Cmd::Path {
        path,
        transform,
        style,
        brush,
    });
}

/// `path`'s segments through `t`, onto `b`.
pub(crate) fn append(b: &mut PathBuilder, path: &Path, t: &Transform) {
    let a = |p: Point| vector::apply(t, p);
    for s in path.segs() {
        match *s {
            Seg::Move(p) => b.move_to(a(p)),
            Seg::Line(p) => b.line_to(a(p)),
            Seg::Quad(c, p) => b.quad_to(a(c), a(p)),
            Seg::Cubic(c1, c2, p) => b.cubic_to(a(c1), a(c2), a(p)),
            Seg::Close => b.close(),
        }
    }
}

/// Trims `geoms` to the part from `s` to `e` percent of the way along, moved on by `o` degrees of a full turn
/// (`seo`): each shape alike, or all of them as one path when `together`.
pub(crate) fn trim(geoms: &mut [Geom], world: &Transform, (s, e, o): (f32, f32, f32), together: bool, w: &mut Work) {
    let (mut a, mut b) = (s / 100.0, e / 100.0);
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let shift = o / 360.0;
    let (a, b) = (a + shift, b + shift);
    if b - a >= 1.0 {
        return;
    }
    // The kept stretch, as one or two ranges within 0 to 1.
    let base = a.floor();
    let (a, b) = (a - base, b - base);
    let ranges = if b <= 1.0 {
        [(a, b), (0.0, 0.0)]
    } else {
        [(a, 1.0), (0.0, b - 1.0)]
    };
    let Work {
        lines,
        runs,
        lengths,
        paths,
        flats,
        next_flat,
        ..
    } = w;
    // Each shape flattened finely enough for how large it's drawn, or as it was before.
    lines.clear();
    runs.clear();
    lengths.clear();
    for g in geoms.iter() {
        let s = flat_scale(vector::max_scale(&vector::concat(world, &g.xform)));
        let key = g.path.key();
        let k = match flats.iter().position(|f| f.key == key && f.scale == s) {
            Some(k) => k,
            None => {
                let k = if flats.len() < FLATS {
                    flats.push(Flat::default());
                    flats.len() - 1
                } else {
                    let k = *next_flat;
                    *next_flat = (k + 1) % FLATS;
                    k
                };
                let f = &mut flats[k];
                f.lines.clear();
                vector::flatten(&g.path, &[s, 0.0, 0.0, s, 0.0, 0.0], &IDENTITY, &mut f.lines);
                (f.key, f.scale, f.length) = (key, s, polylines_length(&f.lines, 0..f.lines.len()));
                k
            }
        };
        let from = lines.len();
        lines.append(&flats[k].lines);
        runs.push(from..lines.len());
        lengths.push(flats[k].length);
    }
    let total: f32 = lengths.iter().sum();
    let mut before = 0.0;
    for (k, g) in geoms.iter_mut().enumerate() {
        let len = lengths[k];
        let cut_path = new_path(paths, |pb| {
            // Room for the whole shape, twice over (a cut can wrap around): a spare path grows to it once, not
            // frame by frame as a trim animates.
            let points: usize = runs[k].clone().map(|r| lines.get(r).0.len() + 2).sum();
            pb.reserve(2 * points);
            for &(ra, rb) in &ranges {
                if rb <= ra {
                    continue;
                }
                let (from, to) = if together {
                    (ra * total - before, rb * total - before)
                } else {
                    (ra * len, rb * len)
                };
                cut(lines, runs[k].clone(), from, to, pb);
            }
        });
        before += len;
        let old = std::mem::replace(&mut g.path, cut_path);
        recycle(paths, old);
    }
}

/// The scale a shape drawn `scale` times larger is flattened for trimming at: rounded up to one of 32 steps
/// per doubling, so that a shape turning or scaling a little is flattened alike (and still finely enough).
pub(crate) fn flat_scale(scale: f32) -> f32 {
    const LOW: u32 = (1 << 18) - 1;
    f32::from_bits((scale.max(1e-3).to_bits() + LOW) & !LOW)
}

/// The length of runs `range` of `lines`.
pub(crate) fn polylines_length(lines: &Polylines, range: std::ops::Range<usize>) -> f32 {
    range
        .map(|r| {
            let (l, closed) = lines.get(r);
            let n = l.len();
            let segs = if closed { n } else { n.saturating_sub(1) };
            (0..segs)
                .map(|i| {
                    let (p, q) = (l[i], l[(i + 1) % n]);
                    (q[0] - p[0]).hypot(q[1] - p[1])
                })
                .sum::<f32>()
        })
        .sum()
}

/// The stretch of runs `range` of `lines` from length `from` to `to`, as open polylines onto `b`.
pub(crate) fn cut(lines: &Polylines, range: std::ops::Range<usize>, from: f32, to: f32, b: &mut PathBuilder) {
    if to <= from {
        return;
    }
    let mut run = 0.0;
    for r in range {
        let (line, closed) = lines.get(r);
        let n = line.len();
        let segs = if closed { n } else { n.saturating_sub(1) };
        let mut down = false;
        for i in 0..segs {
            let (p, q) = (line[i], line[(i + 1) % n]);
            let l = (q[0] - p[0]).hypot(q[1] - p[1]);
            let (s0, s1) = (run, run + l);
            run = s1;
            if l <= 0.0 {
                continue;
            }
            if s1 > from && s0 < to {
                let t0 = (from - s0).max(0.0) / l;
                let t1 = (to - s0).min(l) / l;
                let at = |t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                if !down {
                    b.move_to(at(t0));
                    down = true;
                }
                b.line_to(at(t1));
            } else {
                down = false;
            }
        }
    }
}
