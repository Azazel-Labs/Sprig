//! The animation as read from its JSON: geometry, transforms, layers, masks, strokes, gradients, shape items.

use super::*;

/// A geometry item: what it is, and whether it's drawn the other way round (`"d": 3`).
#[derive(Clone, Debug)]
pub(crate) enum Geo {
    Path(ShapeProp),
    Rect {
        p: Option<Prop>,
        s: Option<Prop>,
        r: Option<Prop>,
    },
    Ellipse {
        p: Option<Prop>,
        s: Option<Prop>,
    },
    Star {
        star: bool,
        points: Option<Prop>,
        p: Option<Prop>,
        r: Option<Prop>,
        ir: Option<Prop>,
        or: Option<Prop>,
    },
}

impl Geo {
    /// Whether it's the same at every frame.
    pub(crate) fn is_static(&self) -> bool {
        let fixed = |p: &Option<Prop>| !matches!(p, Some(Prop::Keys(_)));
        match self {
            Geo::Path(s) => matches!(s, ShapeProp::Static(_)),
            Geo::Rect { p, s, r } => fixed(p) && fixed(s) && fixed(r),
            Geo::Ellipse { p, s } => fixed(p) && fixed(s),
            Geo::Star {
                points, p, r, ir, or, ..
            } => [points, p, r, ir, or].into_iter().all(fixed),
        }
    }

    /// Draws the shape at frame `f`.
    pub(crate) fn build(&self, f: f32, reversed: bool, b: &mut PathBuilder) {
        let z = [0.0; 2];
        match self {
            Geo::Path(s) => s.build(f, reversed, b),
            Geo::Rect { p, s, r } => {
                let [x, y] = opt2(p, f, [0.0; 2]);
                let [w, h] = opt2(s, f, [0.0; 2]);
                let (w2, h2) = (w / 2.0, h / 2.0);
                let r = opt(r, f, 0.0).max(0.0).min(w2).min(h2);
                // From the top right, clockwise.
                let (l, t, rt, bt) = (x - w2, y - h2, x + w2, y + h2);
                if r <= 0.0 {
                    let v = [[rt, t], [rt, bt], [l, bt], [l, t]];
                    return emit(true, 4, reversed, |k| (v[k], z, z), b);
                }
                let k = r * KAPPA;
                let v = [
                    [rt, t + r],
                    [rt, bt - r],
                    [rt - r, bt],
                    [l + r, bt],
                    [l, bt - r],
                    [l, t + r],
                    [l + r, t],
                    [rt - r, t],
                ];
                let i = [[0.0, -k], z, [k, 0.0], z, [0.0, k], z, [-k, 0.0], z];
                let o = [z, [0.0, k], z, [-k, 0.0], z, [0.0, -k], z, [k, 0.0]];
                emit(true, 8, reversed, |n| (v[n], i[n], o[n]), b);
            }
            Geo::Ellipse { p, s } => {
                let [x, y] = opt2(p, f, [0.0; 2]);
                let [w, h] = opt2(s, f, [0.0; 2]);
                let (rx, ry) = (w / 2.0, h / 2.0);
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                // From the top, clockwise.
                let v = [[x, y - ry], [x + rx, y], [x, y + ry], [x - rx, y]];
                let i = [[-kx, 0.0], [0.0, -ky], [kx, 0.0], [0.0, ky]];
                let o = [[kx, 0.0], [0.0, ky], [-kx, 0.0], [0.0, -ky]];
                emit(true, 4, reversed, |n| (v[n], i[n], o[n]), b);
            }
            Geo::Star {
                star,
                points,
                p,
                r,
                ir,
                or,
            } => {
                let n = opt(points, f, 5.0).round().clamp(3.0, 100.0) as usize;
                let [x, y] = opt2(p, f, [0.0; 2]);
                let turn = opt(r, f, 0.0).to_radians() - std::f32::consts::FRAC_PI_2;
                let (outer, inner) = (opt(or, f, 0.0), opt(ir, f, 0.0));
                let count = if *star { 2 * n } else { n };
                let step = std::f32::consts::TAU / count as f32;
                let vertex = |k: usize| {
                    let rad = if *star && k % 2 == 1 { inner } else { outer };
                    let a = turn + step * k as f32;
                    ([x + rad * a.cos(), y + rad * a.sin()], z, z)
                };
                emit(true, count, reversed, vertex, b);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The model.

/// Transform properties, of a layer or a group.
#[derive(Clone, Debug)]
pub(crate) struct Xform {
    pub(crate) a: Option<Prop>,
    /// Position, or its x and y apart.
    pub(crate) p: Option<Prop>,
    pub(crate) px: Option<Prop>,
    pub(crate) py: Option<Prop>,
    pub(crate) s: Option<Prop>,
    pub(crate) r: Option<Prop>,
    pub(crate) o: Prop,
    pub(crate) sk: Option<Prop>,
    pub(crate) sa: Option<Prop>,
}

impl Xform {
    pub(crate) fn parse(v: &Value, w: &mut Warnings) -> Xform {
        let p = v.at("p");
        let split = p.at("s").as_bool() == Some(true);
        Xform {
            a: Prop::parse(v.at("a"), w),
            p: if split { None } else { Prop::parse(p, w) },
            px: if split { Prop::parse(p.at("x"), w) } else { None },
            py: if split { Prop::parse(p.at("y"), w) } else { None },
            s: Prop::parse(v.at("s"), w),
            r: Prop::parse(v.at("r"), w).or_else(|| Prop::parse(v.at("rz"), w)),
            o: Prop::parse(v.at("o"), w).unwrap_or(Prop::Static(vec![100.0])),
            sk: Prop::parse(v.at("sk"), w),
            sa: Prop::parse(v.at("sa"), w),
        }
    }

    /// The matrix at frame `f`: from the anchor point, scaled, skewed, turned, then to the position.
    pub(crate) fn matrix(&self, f: f32) -> Transform {
        let [ax, ay] = opt2(&self.a, f, [0.0; 2]);
        let [px, py] = match &self.p {
            Some(p) => p.get2(f, [0.0; 2]),
            None => [opt(&self.px, f, 0.0), opt(&self.py, f, 0.0)],
        };
        let [sx, sy] = opt2(&self.s, f, [100.0; 2]).map(|v| v / 100.0);
        let rot = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            [c, s, -s, c, 0.0, 0.0]
        };
        let mut m: Transform = [sx, 0.0, 0.0, sy, -ax * sx, -ay * sy];
        let sk = opt(&self.sk, f, 0.0);
        if sk != 0.0 {
            let sa = opt(&self.sa, f, 0.0);
            let shear = [1.0, 0.0, -sk.to_radians().tan(), 1.0, 0.0, 0.0];
            m = vector::concat(&rot(-sa), &vector::concat(&shear, &vector::concat(&rot(sa), &m)));
        }
        let r = opt(&self.r, f, 0.0);
        if r != 0.0 {
            m = vector::concat(&rot(r), &m);
        }
        m[4] += px;
        m[5] += py;
        m
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Content {
    Null,
    Shapes(Vec<Item>),
    Precomp {
        id: String,
        remap: Option<Prop>,
    },
    /// A solid's color, and its rectangle, made once.
    Solid {
        color: Color,
        rect: Arc<Path>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub(crate) ind: Option<i64>,
    pub(crate) parent: Option<i64>,
    pub(crate) ip: f32,
    pub(crate) op: f32,
    pub(crate) st: f32,
    pub(crate) sr: f32,
    pub(crate) ks: Xform,
    pub(crate) hidden: bool,
    /// A track matte's source, which isn't drawn itself.
    pub(crate) matte: bool,
    /// The track matte over it: whether it's by luminance (or alpha), and inverted.
    pub(crate) track: Option<(bool, bool)>,
    /// The `ind` of its matte's source (`tp`), when it isn't the layer above.
    pub(crate) matte_parent: Option<i64>,
    /// Its masks, in order.
    pub(crate) masks: Vec<Mask>,
    pub(crate) content: Content,
}

/// A layer mask: a path in the layer's coordinates, combined with the masks before it.
#[derive(Clone, Debug)]
pub(crate) struct Mask {
    pub(crate) op: ClipOp,
    pub(crate) inverted: bool,
    pub(crate) shape: ShapeProp,
    pub(crate) opacity: Option<Prop>,
}

/// A layer's masks, leaving out those whose mode is none.
pub(crate) fn masks(v: &Value, w: &mut Warnings) -> Vec<Mask> {
    let mut out = Vec::new();
    for m in v.items() {
        let op = match m.at("mode").as_str().unwrap_or("a") {
            "a" | "l" => ClipOp::Union,
            "s" => ClipOp::Subtract,
            "i" | "d" => ClipOp::Intersect,
            "f" => ClipOp::Difference,
            _ => continue,
        };
        let Some(shape) = ShapeProp::parse(m.at("pt")) else {
            continue;
        };
        let expands = Prop::parse(m.at("x"), w).is_some_and(|x| matches!(x, Prop::Keys(_)) || x.get(0.0, 0.0) != 0.0);
        if expands {
            w.add("mask expansion isn't drawn");
        }
        if m.get("f")
            .is_some_and(|f| Prop::parse(f, w).is_some_and(|p| p.get(0.0, 0.0) != 0.0))
        {
            w.add("mask feathering isn't drawn");
        }
        out.push(Mask {
            op,
            inverted: m.at("inv").as_bool() == Some(true),
            shape,
            opacity: Prop::parse(m.at("o"), w),
        });
    }
    out
}

impl Layer {
    /// The layer's own frame at comp frame `f`.
    pub(crate) fn local(&self, f: f32) -> f32 {
        (f - self.st) / self.sr
    }
}

pub(crate) fn layers(v: &Value, w: &mut Warnings) -> Vec<Layer> {
    v.items().iter().filter_map(|l| layer(l, w)).collect()
}

pub(crate) fn layer(v: &Value, w: &mut Warnings) -> Option<Layer> {
    let ty = v.at("ty").as_f64()? as i64;
    let int = |k: &str| v.at(k).as_f64().map(|n| n as i64);
    let track = match int("tt") {
        None | Some(0) => None,
        Some(1) => Some((false, false)),
        Some(2) => Some((false, true)),
        Some(3) => Some((true, false)),
        Some(4) => Some((true, true)),
        Some(_) => {
            w.add("track matte modes other than alpha and luma aren't drawn");
            None
        }
    };
    if !v.at("ef").items().is_empty() {
        w.add("effects aren't drawn");
    }
    if v.at("ddd").as_f64() == Some(1.0) {
        w.add("3D layers are drawn flat");
    }
    let content = match ty {
        0 => Content::Precomp {
            id: v.at("refId").as_str().unwrap_or_default().to_string(),
            remap: Prop::parse(v.at("tm"), w),
        },
        1 => {
            let mut b = PathBuilder::new();
            let (w, h) = (v.at("sw").as_f32().unwrap_or(0.0), v.at("sh").as_f32().unwrap_or(0.0));
            b.rect(0.0, 0.0, w, h, 0.0, 0.0);
            Content::Solid {
                color: hex(v.at("sc").as_str().unwrap_or("#000000")),
                rect: Arc::new(b.finish()),
            }
        }
        4 => Content::Shapes(items(v.at("shapes"), w)),
        2 => {
            w.add("images aren't drawn");
            Content::Null
        }
        5 => {
            w.add("text layers aren't drawn");
            Content::Null
        }
        _ => Content::Null,
    };
    let sr = v.at("sr").as_f32().filter(|s| *s != 0.0).unwrap_or(1.0);
    Some(Layer {
        ind: int("ind"),
        parent: int("parent"),
        ip: v.at("ip").as_f32().unwrap_or(f32::NEG_INFINITY),
        op: v.at("op").as_f32().unwrap_or(f32::INFINITY),
        st: v.at("st").as_f32().unwrap_or(0.0),
        sr,
        ks: Xform::parse(v.at("ks"), w),
        hidden: v.at("hd").as_bool() == Some(true),
        matte: v.at("td").as_f64().is_some_and(|n| n != 0.0),
        track,
        matte_parent: int("tp"),
        masks: masks(v.at("masksProperties"), w),
        content,
    })
}

/// `#rrggbb`.
pub(crate) fn hex(s: &str) -> Color {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map_or(Color::BLACK, Color::from_hex)
}

/// How a stroke is drawn.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub(crate) w: Option<Prop>,
    pub(crate) cap: LineCap,
    pub(crate) join: LineJoin,
    pub(crate) miter: f32,
    /// Dash, gap and offset lengths in turn, as the file lists them.
    pub(crate) dash: Vec<(DashPart, Prop)>,
    /// The pattern, made once, when none of its lengths is animated: every frame shares it.
    pub(crate) still_dash: Option<Option<Arc<Dash>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DashPart {
    Dash,
    Gap,
    Offset,
}

impl Line {
    pub(crate) fn parse(v: &Value, w: &mut Warnings) -> Line {
        let mut line = Line {
            w: Prop::parse(v.at("w"), w),
            cap: match v.at("lc").as_f64() {
                Some(2.0) => LineCap::Round,
                Some(3.0) => LineCap::Square,
                _ => LineCap::Butt,
            },
            join: match v.at("lj").as_f64() {
                Some(2.0) => LineJoin::Round,
                Some(3.0) => LineJoin::Bevel,
                _ => LineJoin::Miter,
            },
            miter: v.at("ml").as_f32().unwrap_or(4.0),
            dash: v
                .at("d")
                .items()
                .iter()
                .filter_map(|d| {
                    let part = match d.at("n").as_str()? {
                        "d" => DashPart::Dash,
                        "g" => DashPart::Gap,
                        "o" => DashPart::Offset,
                        _ => return None,
                    };
                    Some((part, Prop::parse(d.at("v"), w)?))
                })
                .collect(),
            still_dash: None,
        };
        if line.dash.iter().all(|(_, p)| !matches!(p, Prop::Keys(_))) {
            line.still_dash = Some(line.dash_at(0.0).map(Arc::new));
        }
        line
    }

    pub(crate) fn at(&self, f: f32) -> Stroke {
        Stroke {
            width: opt(&self.w, f, 1.0),
            cap: self.cap,
            join: self.join,
            miter_limit: self.miter,
            dash: match &self.still_dash {
                Some(d) => d.clone(),
                None => self.dash_at(f).map(Arc::new),
            },
        }
    }

    /// The dash pattern at frame `f`.
    pub(crate) fn dash_at(&self, f: f32) -> Option<Dash> {
        let mut lengths = [0.0; vector::MAX_DASHES];
        let (mut n, mut offset) = (0, 0.0);
        for (part, p) in &self.dash {
            match part {
                DashPart::Offset => offset = p.get(f, 0.0),
                _ if n < lengths.len() => {
                    lengths[n] = p.get(f, 0.0);
                    n += 1;
                }
                _ => {}
            }
        }
        if n == 0 { None } else { Dash::new(&lengths[..n], offset) }
    }
}

/// A gradient's properties.
#[derive(Clone, Debug)]
pub(crate) struct Grad {
    pub(crate) radial: bool,
    pub(crate) s: Option<Prop>,
    pub(crate) e: Option<Prop>,
    /// A radial gradient's highlight: how far toward the edge (-100 to 100) and at what angle the focal point is.
    pub(crate) h: Option<Prop>,
    pub(crate) a: Option<Prop>,
    /// How many color stops come first in `g`; alpha stops follow them.
    pub(crate) count: usize,
    pub(crate) g: Option<Prop>,
    /// The stops at full opacity, when they aren't animated.
    pub(crate) fixed: Option<Arc<[Stop]>>,
}

impl Grad {
    pub(crate) fn parse(v: &Value, w: &mut Warnings) -> Grad {
        let g = v.at("g");
        let mut grad = Grad {
            radial: v.at("t").as_f64() == Some(2.0),
            s: Prop::parse(v.at("s"), w),
            e: Prop::parse(v.at("e"), w),
            h: Prop::parse(v.at("h"), w),
            a: Prop::parse(v.at("a"), w),
            count: g.at("p").as_f64().unwrap_or(0.0).max(0.0) as usize,
            g: Prop::parse(g.at("k"), w),
            fixed: None,
        };
        if matches!(grad.g, Some(Prop::Static(_))) {
            grad.fixed = grad.make_stops(0.0, 1.0, &mut Work::default());
        }
        grad
    }

    /// The stops at frame `f`, their colors times `alpha`.
    pub(crate) fn stops(&self, f: f32, alpha: f32, w: &mut Work) -> Option<Arc<[Stop]>> {
        match &self.fixed {
            Some(s) if alpha == 1.0 => Some(Arc::clone(s)),
            _ => self.make_stops(f, alpha, w),
        }
    }

    pub(crate) fn make_stops(&self, f: f32, alpha: f32, w: &mut Work) -> Option<Arc<[Stop]>> {
        let g = self.g.as_ref()?;
        let n = match g {
            Prop::Static(v) => v.len(),
            Prop::Keys(k) => k.first().map_or(0, |k| k.s.len()),
        };
        let v = &mut w.values;
        v.clear();
        v.resize(n, 0.0);
        g.value(f, v);
        let colors = self.count.min(v.len() / 4);
        if colors == 0 {
            return None;
        }
        let (cs, alphas) = v.split_at(colors * 4);
        let color_at = |t: f32| -> [f32; 3] {
            let c = cs.as_chunks::<4>().0;
            let i = c.partition_point(|s| s[0] < t);
            if i == 0 {
                return [c[0][1], c[0][2], c[0][3]];
            }
            if i >= c.len() {
                let l = c[c.len() - 1];
                return [l[1], l[2], l[3]];
            }
            let (a, b) = (c[i - 1], c[i]);
            let k = if b[0] > a[0] { (t - a[0]) / (b[0] - a[0]) } else { 1.0 };
            [1, 2, 3].map(|j| a[j] + (b[j] - a[j]) * k)
        };
        let alpha_pairs = alphas.as_chunks::<2>().0;
        let alpha_at = |t: f32| -> f32 {
            let i = alpha_pairs.partition_point(|s| s[0] < t);
            match (i, alpha_pairs.len()) {
                (_, 0) => 1.0,
                (0, _) => alpha_pairs[0][1],
                (i, n) if i >= n => alpha_pairs[n - 1][1],
                (i, _) => {
                    let (a, b) = (alpha_pairs[i - 1], alpha_pairs[i]);
                    let k = if b[0] > a[0] { (t - a[0]) / (b[0] - a[0]) } else { 1.0 };
                    a[1] + (b[1] - a[1]) * k
                }
            }
        };
        // Every color and alpha stop's offset, in order.
        let offsets = &mut w.offsets;
        offsets.clear();
        offsets.extend(cs.as_chunks::<4>().0.iter().map(|s| s[0]));
        offsets.extend(alpha_pairs.iter().map(|s| s[0]));
        offsets.sort_by(f32::total_cmp);
        offsets.dedup();
        let stops: Arc<[Stop]> = offsets
            .iter()
            .map(|&t| {
                let [r, g, b] = color_at(t);
                Stop {
                    offset: t.clamp(0.0, 1.0),
                    color: Color::rgba(r, g, b, alpha_at(t) * alpha),
                }
            })
            .collect();
        (!stops.iter().all(|s| s.color.is_transparent())).then_some(stops)
    }

    /// The brush at frame `f`, its colors times `alpha`, in coordinates `to_cmd` maps to the command's.
    pub(crate) fn brush(&self, f: f32, to_cmd: &Transform, alpha: f32, w: &mut Work) -> Option<Brush> {
        let stops = self.stops(f, alpha, w)?;
        let s = opt2(&self.s, f, [0.0; 2]);
        let e = opt2(&self.e, f, [0.0; 2]);
        let gradient = if self.radial {
            let r = (e[0] - s[0]).hypot(e[1] - s[1]);
            let h = (opt(&self.h, f, 0.0) / 100.0).clamp(-0.99, 0.99);
            let angle = (e[1] - s[1]).atan2(e[0] - s[0]) + opt(&self.a, f, 0.0).to_radians();
            let focal = [s[0] + angle.cos() * h * r, s[1] + angle.sin() * h * r];
            PathGradient::radial(s, r, focal, to_cmd, Spread::Pad, Arc::clone(&stops))
        } else {
            PathGradient::linear(s, e, to_cmd, Spread::Pad, Arc::clone(&stops))
        };
        Some(match gradient {
            Some(g) => Brush::gradient(g, to_cmd),
            None => Brush::Solid(stops[stops.len() - 1].color),
        })
    }
}

/// A shape layer's content.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Group {
        items: Vec<Item>,
        tr: Option<Xform>,
    },
    Geo {
        geo: Geo,
        reversed: bool,
        /// The path, made once, when nothing about it is animated.
        fixed: Option<Arc<Path>>,
    },
    Fill {
        c: Option<Prop>,
        o: Option<Prop>,
        rule: FillRule,
    },
    Stroke {
        c: Option<Prop>,
        o: Option<Prop>,
        line: Line,
    },
    GradFill {
        o: Option<Prop>,
        rule: FillRule,
        g: Grad,
    },
    GradStroke {
        o: Option<Prop>,
        line: Line,
        g: Grad,
    },
    Trim {
        s: Option<Prop>,
        e: Option<Prop>,
        o: Option<Prop>,
        /// Whether the shapes are trimmed as one path, one after another, instead of each on its own.
        together: bool,
    },
}

pub(crate) fn items(v: &Value, w: &mut Warnings) -> Vec<Item> {
    v.items().iter().filter_map(|i| item(i, w)).collect()
}

pub(crate) fn item(v: &Value, w: &mut Warnings) -> Option<Item> {
    if v.at("hd").as_bool() == Some(true) {
        return None;
    }
    let p = |k: &str, w: &mut Warnings| Prop::parse(v.at(k), w);
    let rule = if v.at("r").as_f64() == Some(2.0) {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    };
    let reversed = v.at("d").as_f64() == Some(3.0);
    let geo = |geo: Geo| {
        let fixed = geo.is_static().then(|| {
            let mut b = PathBuilder::new();
            geo.build(0.0, reversed, &mut b);
            Arc::new(b.finish())
        });
        Some(Item::Geo { geo, reversed, fixed })
    };
    match v.at("ty").as_str()? {
        "gr" => {
            let mut tr = None;
            let mut list = Vec::new();
            for i in v.at("it").items() {
                if i.at("ty").as_str() == Some("tr") {
                    tr = Some(Xform::parse(i, w));
                } else if let Some(it) = item(i, w) {
                    list.push(it);
                }
            }
            Some(Item::Group { items: list, tr })
        }
        "sh" => geo(Geo::Path(ShapeProp::parse(v.at("ks"))?)),
        "rc" => geo(Geo::Rect {
            p: p("p", w),
            s: p("s", w),
            r: p("r", w),
        }),
        "el" => geo(Geo::Ellipse {
            p: p("p", w),
            s: p("s", w),
        }),
        "sr" => {
            let round = |k: &str| v.get(k).is_some_and(|r| nums(r.at("k")).iter().any(|n| *n != 0.0));
            if round("is") || round("os") {
                w.add("rounded star points are drawn sharp");
            }
            geo(Geo::Star {
                star: v.at("sy").as_f64() != Some(2.0),
                points: p("pt", w),
                p: p("p", w),
                r: p("r", w),
                ir: p("ir", w),
                or: p("or", w),
            })
        }
        "fl" => Some(Item::Fill {
            c: p("c", w),
            o: p("o", w),
            rule,
        }),
        "st" => Some(Item::Stroke {
            c: p("c", w),
            o: p("o", w),
            line: Line::parse(v, w),
        }),
        "gf" => Some(Item::GradFill {
            o: p("o", w),
            rule,
            g: Grad::parse(v, w),
        }),
        "gs" => Some(Item::GradStroke {
            o: p("o", w),
            line: Line::parse(v, w),
            g: Grad::parse(v, w),
        }),
        "tm" => Some(Item::Trim {
            s: p("s", w),
            e: p("e", w),
            o: p("o", w),
            together: v.at("m").as_f64() == Some(2.0),
        }),
        "rd" => {
            w.add("round corners aren't drawn");
            None
        }
        "mm" => {
            w.add("merge paths aren't drawn");
            None
        }
        "rp" => {
            w.add("repeaters aren't drawn");
            None
        }
        "op" | "pb" | "tw" | "zz" => {
            w.add("offset, pucker, twist and zig-zag aren't drawn");
            None
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Drawing a shape layer.
