//! Painting an `svg` element: its shapes, painted by their computed `fill` and `stroke` (presentation attributes
//! cascade as CSS) in colors or gradients, as [`Cmd::Path`]s in its content box.
//!
//! Each element's geometry is parsed once and kept, keyed by a hash of its attributes, so a repaint (a hover
//! that changes `fill`, say) only walks the tree and emits commands.

use std::sync::Arc;

use sprig_dom::{Atoms, NodeId, Tree};
use sprig_layout::{BoxLayout, Rect};
use sprig_style::computed::{self, ComputedStyle, Display, SvgFill, Visibility};
use sprig_style::values::{Color, ColorValue, Length};

use crate::vector::{
    self, Dash, FillRule, Fnv, LineCap, LineJoin, Path, PathBuilder, PathStyle, Point, Seg, Stroke, Transform,
};
use crate::{Brush, Builder, Cmd, PathGradient, Spread, Stop};

const IDENTITY: Transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// How many gradients a `href` chain follows before it gives up (on a loop, say).
const MAX_HREFS: usize = 8;

/// What an element of an svg is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// An `svg` or a `g`: its children draw.
    Group,
    /// A shape: it draws.
    Shape,
    /// Anything else: neither it nor its children draw.
    Other,
}

/// What an element's attributes mean, parsed.
#[derive(Clone, Debug)]
pub(crate) struct Parsed {
    /// A hash of the attributes (and of the viewport size percentages are of) these were parsed from.
    hash: u64,
    role: Role,
    path: Option<Arc<Path>>,
    transform: Option<Transform>,
    /// The viewBox, for an `svg`.
    view_box: Option<[f32; 4]>,
    /// How the viewBox fits: the alignment on each axis (0 to 1), and whether it's scaled to cover (`slice`);
    /// `None` stretches it (`none`).
    fit: Option<([f32; 2], bool)>,
    /// A shape's bounds in user units (x0, y0, x1, y1), which `objectBoundingBox` gradients are fractions of.
    bbox: Option<[f32; 4]>,
    /// A `linearGradient`'s or `radialGradient`'s own attributes.
    gradient: Option<GradientDef>,
    /// A gradient `stop`'s offset, 0 to 1.
    offset: Option<f32>,
    /// When it was last used, so a rebuild can drop what's gone.
    pub(crate) seen: u32,
}

/// A gradient element's attributes, each `None` where it doesn't set it (and takes it from the gradient its
/// `href` names, or the default).
#[derive(Clone, Debug, PartialEq)]
struct GradientDef {
    radial: bool,
    /// `gradientUnits`: true for `userSpaceOnUse`.
    user_space: Option<bool>,
    transform: Option<Transform>,
    spread: Option<Spread>,
    /// `x1`, `y1`, `x2`, `y2` for a linear gradient; `cx`, `cy`, `r`, `fx`, `fy` for a radial one. Each is a number
    /// and whether it was a percentage (kept as a fraction).
    coords: [Option<(f32, bool)>; 5],
    /// The id of the gradient this one starts from.
    href: Option<Arc<str>>,
}

/// A gradient coordinate: a number, or a percentage as a fraction.
fn coord(v: &str) -> Option<(f32, bool)> {
    match v.trim().strip_suffix('%') {
        Some(p) => number(p).map(|p| (p / 100.0, true)),
        None => number(v).map(|n| (n, false)),
    }
}

/// A path's tight bounds, from its curves flattened finely for its size.
fn path_bounds(path: &Path) -> Option<[f32; 4]> {
    let mut hull = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let add = |b: &mut [f32; 4], p: Point| {
        *b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    };
    for s in path.segs() {
        match *s {
            Seg::Move(a) | Seg::Line(a) => add(&mut hull, a),
            Seg::Quad(a, b) => {
                add(&mut hull, a);
                add(&mut hull, b);
            }
            Seg::Cubic(a, b, c) => {
                add(&mut hull, a);
                add(&mut hull, b);
                add(&mut hull, c);
            }
            Seg::Close => {}
        }
    }
    if hull[0] > hull[2] {
        return None;
    }
    // The control points' hull holds the curves; flattening finds how far they reach.
    let size = (hull[2] - hull[0]).max(hull[3] - hull[1]);
    if size <= 0.0 || !path.segs().iter().any(|s| matches!(s, Seg::Quad(..) | Seg::Cubic(..))) {
        return Some(hull);
    }
    let s = 1024.0 / size;
    let mut lines = Vec::new();
    vector::flatten(path, &[s, 0.0, 0.0, s, 0.0, 0.0], &IDENTITY, &mut lines);
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (line, _) in &lines {
        for &p in line {
            add(&mut b, p);
        }
    }
    (b[0] <= b[2]).then_some(b)
}

fn number(v: &str) -> Option<f32> {
    let v = v.trim();
    let n: f32 = v.strip_suffix("px").unwrap_or(v).trim().parse().ok()?;
    n.is_finite().then_some(n)
}

/// A length in user units: a number (or `px`), or a percentage of `basis`.
fn length(v: &str, basis: f32) -> Option<f32> {
    match v.trim().strip_suffix('%') {
        Some(p) => number(p).map(|p| p / 100.0 * basis),
        None => number(v),
    }
}

/// `preserveAspectRatio`.
fn fit(v: &str) -> Option<Option<([f32; 2], bool)>> {
    let mut words = v.split_ascii_whitespace();
    let align = words.next()?;
    if align == "none" {
        return Some(None);
    }
    let axis = |s: &str| match s {
        "Min" => Some(0.0),
        "Mid" => Some(0.5),
        "Max" => Some(1.0),
        _ => None,
    };
    let rest = align.strip_prefix('x')?;
    let (x, y) = rest.split_at_checked(3)?;
    let ax = axis(x)?;
    let ay = axis(y.strip_prefix('Y')?)?;
    let slice = match words.next() {
        None | Some("meet") => false,
        Some("slice") => true,
        Some(_) => return None,
    };
    Some(Some(([ax, ay], slice)))
}

/// The transform from an svg's user units to the page: its viewBox fitted to its content box.
fn viewport_transform(content: Rect, view_box: Option<[f32; 4]>, fit: Option<([f32; 2], bool)>) -> Transform {
    let Some([vx, vy, vw, vh]) = view_box else {
        return [1.0, 0.0, 0.0, 1.0, content.x, content.y];
    };
    let (sx, sy) = (content.w / vw, content.h / vh);
    match fit {
        None => [sx, 0.0, 0.0, sy, content.x - vx * sx, content.y - vy * sy],
        Some(([ax, ay], slice)) => {
            let s = if slice { sx.max(sy) } else { sx.min(sy) };
            let tx = content.x - vx * s + (content.w - vw * s) * ax;
            let ty = content.y - vy * s + (content.h - vh * s) * ay;
            [s, 0.0, 0.0, s, tx, ty]
        }
    }
}

/// Parses an element of an svg. `basis` is the size of the viewport its percentages are of.
fn parse(tag: &str, attrs: &[(&str, &str)], hash: u64, basis: [f32; 2]) -> Parsed {
    let role = match tag {
        "svg" | "g" => Role::Group,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => Role::Shape,
        _ => Role::Other,
    };
    let get = |name: &str| attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let diag = (basis[0].hypot(basis[1])) / std::f32::consts::SQRT_2;
    let len = |name: &str, b: f32| get(name).and_then(|v| length(v, b));
    let x = |name: &str| len(name, basis[0]).unwrap_or(0.0);
    let y = |name: &str| len(name, basis[1]).unwrap_or(0.0);
    let path = (role == Role::Shape).then(|| {
        let mut b = PathBuilder::new();
        match tag {
            "path" => return Arc::new(get("d").map(|d| vector::parse_path_data(d).0).unwrap_or_default()),
            "rect" => {
                let (rx, ry) = (len("rx", basis[0]), len("ry", basis[1]));
                let (rx, ry) = match (rx, ry) {
                    (Some(rx), Some(ry)) => (rx, ry),
                    (Some(r), None) | (None, Some(r)) => (r, r),
                    (None, None) => (0.0, 0.0),
                };
                b.rect(x("x"), y("y"), x("width"), y("height"), rx, ry);
            }
            "circle" => {
                let r = len("r", diag).unwrap_or(0.0);
                b.ellipse(x("cx"), y("cy"), r, r);
            }
            "ellipse" => {
                let (rx, ry) = (len("rx", basis[0]), len("ry", basis[1]));
                let (rx, ry) = match (rx, ry) {
                    (Some(rx), Some(ry)) => (rx, ry),
                    (Some(r), None) | (None, Some(r)) => (r, r),
                    (None, None) => (0.0, 0.0),
                };
                b.ellipse(x("cx"), y("cy"), rx, ry);
            }
            "line" => {
                b.move_to([x("x1"), y("y1")]);
                b.line_to([x("x2"), y("y2")]);
            }
            _ => {
                let mut n = Vec::new();
                if let Some(points) = get("points") {
                    // SVG draws the points up to an error, and drops an odd one out.
                    let _ = vector::parse_numbers(points, &mut n);
                }
                let pts: Vec<Point> = n.as_chunks::<2>().0.to_vec();
                b.polyline(&pts, tag == "polygon");
            }
        }
        Arc::new(b.finish())
    });
    let gradient = matches!(tag, "lineargradient" | "radialgradient").then(|| {
        let radial = tag == "radialgradient";
        let names = if radial {
            ["cx", "cy", "r", "fx", "fy"]
        } else {
            ["x1", "y1", "x2", "y2", ""]
        };
        GradientDef {
            radial,
            user_space: get("gradientunits").and_then(|v| match v.trim() {
                "userSpaceOnUse" => Some(true),
                "objectBoundingBox" => Some(false),
                _ => None,
            }),
            transform: get("gradienttransform").and_then(vector::parse_transform),
            spread: get("spreadmethod").and_then(|v| match v.trim() {
                "pad" => Some(Spread::Pad),
                "reflect" => Some(Spread::Reflect),
                "repeat" => Some(Spread::Repeat),
                _ => None,
            }),
            coords: names.map(|n| get(n).and_then(coord)),
            href: get("href")
                .or_else(|| get("xlink:href"))
                .and_then(|v| v.trim().strip_prefix('#'))
                .map(Arc::from),
        }
    });
    let offset = (tag == "stop").then(|| get("offset").and_then(coord).map_or(0.0, |(v, _)| v.clamp(0.0, 1.0)));
    let view_box = (tag == "svg").then(|| get("viewbox")).flatten().and_then(|v| {
        let mut n = Vec::new();
        vector::parse_numbers(v, &mut n)?;
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| [n[0], n[1], n[2], n[3]])
    });
    Parsed {
        hash,
        role,
        bbox: path.as_deref().and_then(path_bounds),
        gradient,
        offset,
        path,
        transform: get("transform").and_then(vector::parse_transform),
        view_box,
        fit: get("preserveaspectratio")
            .and_then(fit)
            .unwrap_or(Some(([0.5, 0.5], false))),
        seen: 0,
    }
}

impl Builder<'_> {
    /// An `svg` box's drawing, if it's an svg and visible.
    pub(crate) fn svg_content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if style.visibility != Visibility::Visible || self.svg_tag.is_none() {
            return;
        }
        if self.tree.element(b.node).is_none_or(|e| Some(e.tag) != self.svg_tag) {
            return;
        }
        let content = b.rect.inset(b.border).inset(b.padding);
        if content.w <= 0.0 || content.h <= 0.0 {
            return;
        }
        let Some(root) = self.svg_parsed(b.node, [content.w, content.h]) else {
            return;
        };
        let (view_box, fit) = (root.view_box, root.fit);
        let basis = view_box.map_or([content.w, content.h], |v| [v[2], v[3]]);
        let t = viewport_transform(content, view_box, fit);
        // The svg's own opacity is its box's layer.
        self.svg_element(b.node, b.node, t, 1.0, basis);
    }

    /// The parsed attributes of `node`, from the cache when they haven't changed.
    fn svg_parsed(&mut self, node: NodeId, basis: [f32; 2]) -> Option<Parsed> {
        let (tree, atoms): (&Tree, &Atoms) = (self.tree, self.atoms);
        let e = tree.element(node)?;
        let mut h = Fnv::new();
        h.f32(basis[0]);
        h.f32(basis[1]);
        h.bytes(atoms.name(e.tag).as_bytes());
        for a in &e.attrs {
            h.bytes(atoms.name(a.name).as_bytes());
            h.u32(0xff);
            h.bytes(a.value.as_bytes());
            h.u32(0xfe);
        }
        let now = self.svg_gen;
        if let Some(p) = self.svg.get_mut(&node)
            && p.hash == h.0
        {
            p.seen = now;
            return Some(p.clone());
        }
        let attrs: Vec<(&str, &str)> = e.attrs.iter().map(|a| (atoms.name(a.name), a.value.as_str())).collect();
        let mut p = parse(atoms.name(e.tag), &attrs, h.0, basis);
        p.seen = now;
        self.svg.insert(node, p.clone());
        Some(p)
    }

    /// The element `id` names: in the svg `root` first, then anywhere in the page.
    fn svg_by_id(&self, root: NodeId, id: &str) -> Option<NodeId> {
        let atom = self.atoms.get(id)?;
        let tree = self.tree;
        let is = |n: &NodeId| tree.element(*n).is_some_and(|e| e.id == Some(atom));
        tree.descendants(root)
            .find(is)
            .or_else(|| tree.descendants(tree.root()).find(is))
    }

    /// What a shape's `fill` or `stroke` paints with: `None` for nothing. `alpha` multiplies every color (the
    /// fill or stroke opacity, and the groups'); `bbox` is the shape's bounds and `t` its transform to the page.
    #[allow(clippy::too_many_arguments)]
    fn svg_brush(
        &mut self,
        paint: &SvgFill,
        current: Color,
        alpha: f32,
        root: NodeId,
        bbox: Option<[f32; 4]>,
        t: &Transform,
        basis: [f32; 2],
    ) -> Option<Brush> {
        let solid = |v: ColorValue| {
            let mut c = v.resolve(current);
            c.a *= alpha;
            (!c.is_transparent()).then_some(Brush::Solid(c))
        };
        match paint {
            SvgFill::None => None,
            SvgFill::Color(v) => solid(*v),
            SvgFill::Url { id, fallback } => match self.svg_gradient(id, alpha, root, bbox, t, basis) {
                Some(found) => found,
                // No such gradient: the fallback, or nothing.
                None => fallback.and_then(solid),
            },
        }
    }

    /// The gradient `id` names, through its `href` chain: `None` when there's no such gradient, `Some(None)` when
    /// it paints nothing.
    #[allow(clippy::too_many_arguments)]
    fn svg_gradient(
        &mut self,
        id: &str,
        alpha: f32,
        root: NodeId,
        bbox: Option<[f32; 4]>,
        t: &Transform,
        basis: [f32; 2],
    ) -> Option<Option<Brush>> {
        let first = self.svg_by_id(root, id)?;
        let def = self.svg_parsed(first, basis)?.gradient?;
        let radial = def.radial;
        let (mut user_space, mut transform, mut spread) = (def.user_space, def.transform, def.spread);
        let mut coords = def.coords;
        let mut stops_from = None;
        let mut node = first;
        let mut href = def.href;
        for i in 0..MAX_HREFS {
            if stops_from.is_none() && self.svg_has_stops(node) {
                stops_from = Some(node);
            }
            let Some(next) = href.take().and_then(|h| self.svg_by_id(root, &h)) else {
                break;
            };
            if i + 1 == MAX_HREFS {
                break;
            }
            let Some(d) = self.svg_parsed(next, basis).and_then(|p| p.gradient) else {
                break;
            };
            user_space = user_space.or(d.user_space);
            transform = transform.or(d.transform);
            spread = spread.or(d.spread);
            // Coordinates carry over from a gradient of the same kind only.
            if d.radial == radial {
                for (c, o) in coords.iter_mut().zip(d.coords) {
                    *c = c.or(o);
                }
            }
            node = next;
            href = d.href;
        }
        let Some(stops) = stops_from.map(|n| self.svg_stops(n, alpha, basis)) else {
            return Some(None);
        };
        let last = |stops: &[Stop]| {
            let c = stops.last().expect("stops").color;
            (!c.is_transparent()).then_some(Brush::Solid(c))
        };
        match stops.len() {
            0 => return Some(None),
            1 => return Some(last(&stops)),
            _ => {}
        }
        let user_space = user_space.unwrap_or(false);
        // From the gradient's coordinates to the shape's user units.
        let units = if user_space {
            IDENTITY
        } else {
            match bbox {
                Some([x0, y0, x1, y1]) if x1 > x0 && y1 > y0 => [x1 - x0, 0.0, 0.0, y1 - y0, x0, y0],
                // Fractions of nothing: the shape isn't painted.
                _ => return Some(None),
            }
        };
        let diag = basis[0].hypot(basis[1]) / std::f32::consts::SQRT_2;
        let at = |i: usize, default: f32, of: f32| match coords[i] {
            None => default,
            Some((v, true)) if user_space => v * of,
            Some((v, _)) => v,
        };
        let page = vector::concat(&vector::concat(t, &units), &transform.unwrap_or(IDENTITY));
        let Some(inv) = vector::invert(&page) else {
            return Some(last(&stops));
        };
        let (to, focal) = if radial {
            let (cx, cy) = (at(0, 0.5, basis[0]), at(1, 0.5, basis[1]));
            let r = at(2, 0.5, diag);
            let (fx, fy) = (at(3, cx, basis[0]), at(4, cy, basis[1]));
            if r < 0.0 {
                return Some(None);
            }
            if r == 0.0 {
                return Some(last(&stops));
            }
            // A focal point on or past the circle is pulled just inside it, as SVG 1.1 does.
            let (mut ux, mut uy) = ((fx - cx) / r, (fy - cy) / r);
            let d = ux.hypot(uy);
            if d > 0.99 {
                (ux, uy) = (ux * 0.99 / d, uy * 0.99 / d);
            }
            ([1.0 / r, 0.0, 0.0, 1.0 / r, -cx / r, -cy / r], Some([ux, uy]))
        } else {
            let (x1, y1) = (at(0, 0.0, basis[0]), at(1, 0.0, basis[1]));
            let (x2, y2) = (at(2, 1.0, basis[0]), at(3, 0.0, basis[1]));
            let (dx, dy) = (x2 - x1, y2 - y1);
            let l2 = dx * dx + dy * dy;
            if l2 <= 0.0 {
                return Some(last(&stops));
            }
            let to = [
                dx / l2,
                -dy / l2,
                dy / l2,
                dx / l2,
                -(dx * x1 + dy * y1) / l2,
                (dy * x1 - dx * y1) / l2,
            ];
            (to, None)
        };
        if stops.iter().all(|s| s.color.is_transparent()) {
            return Some(None);
        }
        Some(Some(Brush::Gradient(PathGradient {
            to_unit: vector::concat(&to, &inv),
            focal,
            spread: spread.unwrap_or(Spread::Pad),
            stops: stops.into(),
        })))
    }

    /// Whether a gradient element has `stop` children.
    fn svg_has_stops(&self, node: NodeId) -> bool {
        let (tree, atoms) = (self.tree, self.atoms);
        let Some(stop) = atoms.get("stop") else { return false };
        tree.children(node)
            .any(|c| tree.element(c).is_some_and(|e| e.tag == stop))
    }

    /// A gradient element's stops, their offsets in order and their colors times `alpha`.
    fn svg_stops(&mut self, node: NodeId, alpha: f32, basis: [f32; 2]) -> Vec<Stop> {
        let (tree, atoms) = (self.tree, self.atoms);
        let Some(stop) = atoms.get("stop") else {
            return Vec::new();
        };
        let mut out: Vec<Stop> = Vec::new();
        for c in tree.children(node) {
            if !tree.element(c).is_some_and(|e| e.tag == stop) {
                continue;
            }
            let offset = self.svg_parsed(c, basis).and_then(|p| p.offset).unwrap_or(0.0);
            // Each offset is at least the one before.
            let offset = out.last().map_or(offset, |l| offset.max(l.offset));
            // `currentColor` is the stop's own color.
            let mut color = self.styles.get(c).map_or(Color::BLACK, |s| {
                let mut c = s.svg.stop_color.resolve(s.color);
                c.a *= s.svg.stop_opacity;
                c
            });
            color.a *= alpha;
            out.push(Stop { offset, color });
        }
        out
    }

    /// Draws `node` and what's in it, in the svg `root`. `opacity` is the product of the group opacities above it
    /// (applied to each shape's color: an approximation of group opacity).
    fn svg_element(&mut self, root: NodeId, node: NodeId, outer: Transform, opacity: f32, basis: [f32; 2]) {
        let Some(style) = self.styles.get(node) else { return };
        if style.display == Display::None {
            return;
        }
        let Some(p) = self.svg_parsed(node, basis) else { return };
        let t = match &p.transform {
            Some(m) => vector::concat(&outer, m),
            None => outer,
        };
        let opacity = if node == root { opacity } else { opacity * style.opacity };
        match p.role {
            Role::Other => {}
            Role::Group => {
                let tree = self.tree;
                for child in tree.children(node) {
                    if tree.element(child).is_some() {
                        self.svg_element(root, child, t, opacity, basis);
                    }
                }
            }
            Role::Shape => {
                let Some(path) = p.path.filter(|p| !p.is_empty()) else {
                    return;
                };
                if style.visibility != Visibility::Visible {
                    return;
                }
                let (current, svg) = (style.color, &style.svg);
                if let Some(brush) =
                    self.svg_brush(&svg.fill, current, svg.fill_opacity * opacity, root, p.bbox, &t, basis)
                {
                    let rule = match svg.fill_rule {
                        computed::FillRule::NonZero => FillRule::NonZero,
                        computed::FillRule::EvenOdd => FillRule::EvenOdd,
                    };
                    self.cmds.push(Cmd::Path {
                        path: path.clone(),
                        transform: t,
                        style: PathStyle::Fill(rule),
                        brush,
                    });
                }
                let ctx = self.ctx(style);
                // A percentage is of the viewport's diagonal over the square root of 2.
                let user = |l: Length| match l {
                    Length::Percent(p) => p / 100.0 * basis[0].hypot(basis[1]) / std::f32::consts::SQRT_2,
                    l => l.to_px(&ctx).unwrap_or(0.0),
                };
                let width = user(svg.stroke_width);
                let brush = if width > 0.0 {
                    self.svg_brush(
                        &svg.stroke,
                        current,
                        svg.stroke_opacity * opacity,
                        root,
                        p.bbox,
                        &t,
                        basis,
                    )
                } else {
                    None
                };
                if let Some(brush) = brush {
                    let line = Stroke {
                        width,
                        cap: match svg.stroke_linecap {
                            computed::LineCap::Butt => LineCap::Butt,
                            computed::LineCap::Round => LineCap::Round,
                            computed::LineCap::Square => LineCap::Square,
                        },
                        join: match svg.stroke_linejoin {
                            computed::LineJoin::Miter => LineJoin::Miter,
                            computed::LineJoin::Round => LineJoin::Round,
                            computed::LineJoin::Bevel => LineJoin::Bevel,
                        },
                        miter_limit: svg.stroke_miterlimit,
                        dash: if svg.stroke_dasharray.is_empty() {
                            None
                        } else {
                            let mut lengths = [0.0; 2 * vector::MAX_DASHES];
                            let n = svg.stroke_dasharray.len().min(lengths.len());
                            for (d, &l) in lengths.iter_mut().zip(svg.stroke_dasharray.iter()) {
                                *d = user(l);
                            }
                            Dash::new(&lengths[..n], user(svg.stroke_dashoffset))
                        },
                    };
                    self.cmds.push(Cmd::Path {
                        path,
                        transform: t,
                        style: PathStyle::Stroke(line),
                        brush,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_boxes_fit_as_asked() {
        let content = Rect::new(10.0, 20.0, 200.0, 100.0);
        // Meet: scaled by the smaller ratio, centered.
        let t = viewport_transform(content, Some([0.0, 0.0, 10.0, 10.0]), Some(([0.5, 0.5], false)));
        assert_eq!(t, [10.0, 0.0, 0.0, 10.0, 60.0, 20.0]);
        // Slice: the larger, aligned to the start.
        let t = viewport_transform(content, Some([0.0, 0.0, 10.0, 10.0]), Some(([0.0, 0.0], true)));
        assert_eq!(t, [20.0, 0.0, 0.0, 20.0, 10.0, 20.0]);
        let t = viewport_transform(content, Some([5.0, 5.0, 10.0, 10.0]), None);
        assert_eq!(t, [20.0, 0.0, 0.0, 10.0, -90.0, -30.0]);
        assert_eq!(fit("xMaxYMin slice"), Some(Some(([1.0, 0.0], true))));
        assert_eq!(fit("xMidYMax"), Some(Some(([0.5, 1.0], false))));
        assert_eq!(fit("none"), Some(None));
        assert_eq!(fit("xMidYMad"), None);
    }

    #[test]
    fn attributes_parse_into_shapes() {
        let p = parse(
            "rect",
            &[
                ("width", "50%"),
                ("height", "10"),
                ("rx", "2"),
                ("fill", "currentColor"),
                ("stroke", "none"),
            ],
            0,
            [40.0, 40.0],
        );
        assert_eq!(p.role, Role::Shape);
        assert!(!p.path.unwrap().is_empty());
        let g = parse(
            "g",
            &[("opacity", "50%"), ("transform", "translate(3)"), ("fill", "bogus")],
            0,
            [1.0, 1.0],
        );
        assert_eq!(g.transform.unwrap()[4], 3.0);
    }
}
