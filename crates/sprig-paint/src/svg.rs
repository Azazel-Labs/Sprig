//! Painting an `svg` element: its shapes, painted by their computed `fill` and `stroke` (presentation attributes
//! cascade as CSS) in colors or gradients, as [`Cmd::Path`]s in its content box; `use` and `symbol`, nested
//! viewports, clip paths, masks, and group opacity as a layer.
//!
//! Each element's geometry is parsed once and kept, keyed by a hash of its attributes, so a repaint (a hover
//! that changes `fill`, say) only walks the tree and emits commands.

use std::borrow::Cow;
use std::sync::Arc;

use sprig_dom::{Atoms, NodeId, NodeKind, Tree};
use sprig_layout::{BoxLayout, Rect};
use sprig_style::computed::{
    self, ClipPathValue, ComputedStyle, Display, DominantBaseline, FontStyle, Isolation, MaskType, MaskValue, SvgFill,
    SvgPaint, TextAnchor, Visibility,
};
use sprig_style::values::{Color, ColorValue, Length};
use sprig_text::{FontId, OutlineSegment, ParagraphParams, TextAlign, TextRun};

use crate::clip::{fill_rule, shape_path};
use crate::vector::{
    self, Dash, FillRule, Fnv, IDENTITY, LineCap, LineJoin, Path, PathBuilder, PathStyle, Point, Seg, Stroke, Transform,
};
use crate::{Brush, Builder, ClipPart, ClipPath, Cmd, GlyphPos, ITALIC_SKEW, PathGradient, Spread, Stop};

/// How many gradients a `href` chain follows before it gives up (on a loop, say).
const MAX_HREFS: usize = 8;

/// How many `use` elements deep a drawing goes before it stops (on one that draws itself, say).
const MAX_USES: u32 = 8;

/// How many `tspan` elements deep svg text goes.
const MAX_TSPANS: u32 = 16;

/// What an element of an svg is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// A `g`: its children draw.
    Group,
    /// An `svg`: its children draw in its viewport.
    Viewport,
    /// A shape: it draws.
    Shape,
    /// A `use`: the element its `href` names draws.
    Use,
    /// A `symbol`: its children draw where a `use` names it.
    Symbol,
    /// A `clipPath`: its shapes clip what names it.
    ClipPath,
    /// A `mask`: what it draws masks what names it.
    Mask,
    /// A `text`: its text, and its `tspan`s', draws.
    Text,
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
    /// The id a `use` draws.
    href: Option<Arc<str>>,
    /// `x` and `y` of a `use` or a nested `svg`, and its `width` and `height` where it sets them.
    at: [f32; 2],
    size: [Option<f32>; 2],
    /// Whether a `clipPath`'s coordinates are fractions of the clipped element's bounds (`objectBoundingBox`).
    bbox_units: bool,
    /// A `mask`'s own attributes.
    mask: Option<MaskDef>,
    /// A `text`'s or a `tspan`'s `x` and `y` where it sets them (the first of a list), and its `dx` and `dy`.
    placed: [Option<f32>; 2],
    shift: [f32; 2],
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

/// A `mask` element's attributes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MaskDef {
    /// `maskUnits`: true for `userSpaceOnUse`, where the region is in user units rather than fractions of the
    /// masked element's bounds.
    user_space: bool,
    /// `maskContentUnits`: true for `objectBoundingBox`, where what it draws is in fractions of those bounds.
    content_bbox: bool,
    /// `x`, `y`, `width` and `height` of the region it masks in, where it sets them: each a number and whether it
    /// was a percentage (kept as a fraction).
    region: [Option<(f32, bool)>; 4],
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
    let mut lines = vector::Polylines::default();
    vector::flatten(path, &[s, 0.0, 0.0, s, 0.0, 0.0], &IDENTITY, &mut lines);
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for &p in lines.points() {
        add(&mut b, p);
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
/// The first length of a list of them (svg text's `x`, `y`, `dx` and `dy` can give one per character).
fn first_length(v: &str, basis: f32) -> Option<f32> {
    let first = v
        .split(|c: char| c.is_whitespace() || c == ',')
        .find(|s| !s.is_empty())?;
    length(first, basis)
}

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

/// A viewBox, and how it fits (`preserveAspectRatio`'s alignment and whether it slices).
type ViewFit = (Option<[f32; 4]>, Option<([f32; 2], bool)>);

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
        "g" => Role::Group,
        "svg" => Role::Viewport,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => Role::Shape,
        "use" => Role::Use,
        "symbol" => Role::Symbol,
        "clippath" => Role::ClipPath,
        "mask" => Role::Mask,
        "text" => Role::Text,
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
    let view_box = matches!(tag, "svg" | "symbol")
        .then(|| get("viewbox"))
        .flatten()
        .and_then(|v| {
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
        href: (role == Role::Use)
            .then(|| get("href").or_else(|| get("xlink:href")))
            .flatten()
            .and_then(|v| v.trim().strip_prefix('#'))
            .map(Arc::from),
        at: [x("x"), y("y")],
        size: [len("width", basis[0]), len("height", basis[1])],
        bbox_units: role == Role::ClipPath && get("clippathunits").is_some_and(|v| v.trim() == "objectBoundingBox"),
        mask: (role == Role::Mask).then(|| MaskDef {
            user_space: get("maskunits").is_some_and(|v| v.trim() == "userSpaceOnUse"),
            content_bbox: get("maskcontentunits").is_some_and(|v| v.trim() == "objectBoundingBox"),
            region: ["x", "y", "width", "height"].map(|n| get(n).and_then(coord)),
        }),
        view_box,
        placed: [
            get("x").and_then(|v| first_length(v, basis[0])),
            get("y").and_then(|v| first_length(v, basis[1])),
        ],
        shift: [
            get("dx").and_then(|v| first_length(v, basis[0])).unwrap_or(0.0),
            get("dy").and_then(|v| first_length(v, basis[1])).unwrap_or(0.0),
        ],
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
        self.read_outside.set(false);
        self.svg_element(b.node, b.node, t, 1.0, basis, None, 0);
        if self.read_outside.get() {
            self.note_reader(b.node);
        }
    }

    /// Notes that the box of `node` draws what's in another svg, so a change there repaints it.
    pub(crate) fn note_reader(&mut self, node: NodeId) {
        if !self.readers.contains(&node) {
            self.readers.push(node);
        }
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
        tree.descendants(root).find(is).or_else(|| {
            self.read_outside.set(true);
            tree.descendants(tree.root()).find(is)
        })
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
        let Some(stops): Option<Arc<[Stop]>> = stops_from.map(|n| self.svg_stops(n, alpha, basis).into()) else {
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
        if stops.iter().all(|s| s.color.is_transparent()) {
            return Some(None);
        }
        let spread = spread.unwrap_or(Spread::Pad);
        let gradient = if radial {
            let (cx, cy) = (at(0, 0.5, basis[0]), at(1, 0.5, basis[1]));
            let r = at(2, 0.5, diag);
            let (fx, fy) = (at(3, cx, basis[0]), at(4, cy, basis[1]));
            if r < 0.0 {
                return Some(None);
            }
            PathGradient::radial([cx, cy], r, [fx, fy], &page, spread, Arc::clone(&stops))
        } else {
            let (x1, y1) = (at(0, 0.0, basis[0]), at(1, 0.0, basis[1]));
            let (x2, y2) = (at(2, 1.0, basis[0]), at(3, 0.0, basis[1]));
            PathGradient::linear([x1, y1], [x2, y2], &page, spread, Arc::clone(&stops))
        };
        // A gradient with no length or radius paints its last stop.
        Some(gradient.map(|g| Brush::gradient(g, t)).or_else(|| last(&stops)))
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

    /// Draws `node` and what's in it, in the svg `root`. `opacity` is the product of the opacities above it that
    /// didn't make a layer, applied to each shape's colors; `via` is the `use` it's drawn through, and `depth` how
    /// many uses deep it is.
    #[allow(clippy::too_many_arguments)]
    fn svg_element(
        &mut self,
        root: NodeId,
        node: NodeId,
        outer: Transform,
        opacity: f32,
        basis: [f32; 2],
        via: Option<&Through>,
        depth: u32,
    ) {
        let styles = self.styles;
        let Some(style) = styles.get(node) else { return };
        if style.display == Display::None {
            return;
        }
        let Some(p) = self.svg_parsed(node, basis) else { return };
        let t = match &p.transform {
            Some(m) => vector::concat(&outer, m),
            None => outer,
        };
        let is_root = node == root;
        let target = p.href.as_deref().and_then(|id| self.svg_by_id(root, id));
        // Its clip path and its mask, around everything it draws, in its user space.
        let clipped = !is_root && self.svg_clip_path(root, node, style, &p, &t, basis, depth);
        let masked = match &style.mask {
            MaskValue::Url(id) if !is_root => {
                let bbox = self.svg_bbox(root, node, &p, basis, depth);
                self.svg_mask(root, id, t, bbox, basis, depth)
            }
            _ => false,
        };
        // Opacity on what draws more than one shape is a layer; on a shape, it's in its colors.
        let own = if is_root { 1.0 } else { style.opacity };
        let many = match p.role {
            Role::Group | Role::Viewport => {
                let tree = self.tree;
                tree.children(node)
                    .filter(|&c| tree.element(c).is_some())
                    .take(2)
                    .count()
                    > 1
            }
            Role::Use => target.is_some_and(|t| self.svg_parsed(t, basis).is_some_and(|tp| tp.role != Role::Shape)),
            _ => false,
        };
        // A group fades what it draws, or with `isolation: isolate` is a layer faded whole (as a box is).
        let layer = (own < 1.0 && many).then_some(style.isolation == Isolation::Isolate);
        match layer {
            Some(true) => self.cmds.push(Cmd::PushLayer { opacity: own }),
            Some(false) => self.cmds.push(Cmd::PushOpacity { opacity: own }),
            None => {}
        }
        let inner = if layer.is_some() { opacity } else { opacity * own };
        match p.role {
            Role::Other | Role::ClipPath | Role::Mask | Role::Symbol => {}
            Role::Text => self.svg_text(root, node, &t, inner, basis, via),
            Role::Group => self.svg_children(root, node, t, inner, basis, via, depth),
            Role::Viewport if is_root => self.svg_children(root, node, t, inner, basis, via, depth),
            Role::Viewport => {
                let size = [p.size[0].unwrap_or(basis[0]), p.size[1].unwrap_or(basis[1])];
                let rect = Rect::new(p.at[0], p.at[1], size[0], size[1]);
                self.svg_viewport(root, node, &t, rect, (p.view_box, p.fit), inner, via, depth);
            }
            Role::Use => {
                let Some(target) = target.filter(|_| depth < MAX_USES) else {
                    return self.svg_close(layer, masked, clipped);
                };
                let t = vector::concat(&t, &[1.0, 0.0, 0.0, 1.0, p.at[0], p.at[1]]);
                // What the used element inherits comes from the use, where it doesn't set it itself.
                let (color, svg) = paint_through(style, via);
                let outside = self.tree.node(target).parent().and_then(|q| styles.get(q));
                let through = Through {
                    outside_color: outside.map_or(Color::BLACK, |s| s.color),
                    outside: outside.map_or_else(|| ComputedStyle::initial().svg, |s| s.svg.clone()),
                    color,
                    svg: svg.into_owned(),
                };
                match self.svg_parsed(target, basis).map(|tp| (tp.role, tp.view_box, tp.fit)) {
                    Some((Role::Symbol, view_box, fit)) => {
                        // A symbol draws in a viewport the use's size.
                        let size = [p.size[0].unwrap_or(basis[0]), p.size[1].unwrap_or(basis[1])];
                        let rect = Rect::new(0.0, 0.0, size[0], size[1]);
                        self.svg_viewport(
                            root,
                            target,
                            &t,
                            rect,
                            (view_box, fit),
                            inner,
                            Some(&through),
                            depth + 1,
                        );
                    }
                    Some(_) => self.svg_element(root, target, t, inner, basis, Some(&through), depth + 1),
                    None => {}
                }
            }
            Role::Shape => {
                let (color, svg) = paint_through(style, via);
                self.svg_shape(root, style, p.path, p.bbox, color, &svg, &t, inner, basis);
            }
        }
        self.svg_close(layer, masked, clipped);
    }

    /// Closes the fade or layer (`Some(true)` for a layer), the mask and the clip [`Builder::svg_element`] opened.
    fn svg_close(&mut self, layer: Option<bool>, masked: bool, clipped: bool) {
        match layer {
            Some(true) => self.cmds.push(Cmd::PopLayer),
            Some(false) => self.cmds.push(Cmd::PopOpacity),
            None => {}
        }
        if masked {
            self.cmds.push(Cmd::PopMask);
            self.cmds.push(Cmd::PopClip);
        }
        if clipped {
            self.cmds.push(Cmd::PopClip);
        }
    }

    /// Draws the element children of `node`.
    #[allow(clippy::too_many_arguments)]
    fn svg_children(
        &mut self,
        root: NodeId,
        node: NodeId,
        t: Transform,
        opacity: f32,
        basis: [f32; 2],
        via: Option<&Through>,
        depth: u32,
    ) {
        let tree = self.tree;
        for child in tree.children(node) {
            if tree.element(child).is_some() {
                self.svg_element(root, child, t, opacity, basis, via, depth);
            }
        }
    }

    /// Draws the children of `node` (a nested svg or a used symbol) in a viewport: `rect` in user units, which
    /// its viewBox and its fit map onto, and which clips them, as `overflow: hidden` does.
    #[allow(clippy::too_many_arguments)]
    fn svg_viewport(
        &mut self,
        root: NodeId,
        node: NodeId,
        t: &Transform,
        rect: Rect,
        (view_box, fit): ViewFit,
        opacity: f32,
        via: Option<&Through>,
        depth: u32,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let mut b = PathBuilder::new();
        b.rect(rect.x, rect.y, rect.w, rect.h, 0.0, 0.0);
        self.cmds.push(Cmd::PushClipPath(ClipPath {
            parts: Arc::from([ClipPart::new(Arc::new(b.finish()), FillRule::NonZero)]),
            transform: *t,
        }));
        let inner = vector::concat(t, &viewport_transform(rect, view_box, fit));
        let basis = view_box.map_or([rect.w, rect.h], |v| [v[2], v[3]]);
        self.svg_children(root, node, inner, opacity, basis, via, depth);
        self.cmds.push(Cmd::PopClip);
    }

    /// Opens the clip an svg element's `clip-path` makes, if it has one that clips: `t` is its user space, and a
    /// basic shape's reference box is its bounds.
    #[allow(clippy::too_many_arguments)]
    fn svg_clip_path(
        &mut self,
        root: NodeId,
        node: NodeId,
        style: &ComputedStyle,
        p: &Parsed,
        t: &Transform,
        basis: [f32; 2],
        depth: u32,
    ) -> bool {
        let clip = match &style.clip_path {
            ClipPathValue::None => return false,
            ClipPathValue::Url(id) => {
                let bbox = self.svg_bbox(root, node, p, basis, depth);
                match self.svg_clip(root, id, *t, bbox, basis) {
                    Some(c) => c,
                    None => return false,
                }
            }
            ClipPathValue::Shape(shape) => {
                let Some([x0, y0, x1, y1]) = self.svg_bbox(root, node, p, basis, depth) else {
                    return false;
                };
                let (path, rule) = shape_path(shape, Rect::new(x0, y0, x1 - x0, y1 - y0), &self.ctx(style));
                ClipPath {
                    parts: Arc::from([ClipPart::new(Arc::new(path), rule)]),
                    transform: *t,
                }
            }
        };
        self.cmds.push(Cmd::PushClipPath(clip));
        true
    }

    /// The bounds of `node` (whose attributes are `p`) in its user space: a shape's path's, or the union of what a
    /// group, a nested svg or a use draws. `None` when it draws nothing.
    fn svg_bbox(&mut self, root: NodeId, node: NodeId, p: &Parsed, basis: [f32; 2], depth: u32) -> Option<[f32; 4]> {
        match p.role {
            Role::Shape => p.bbox,
            Role::Text => self.svg_text_layout(node, basis),
            Role::Group => self.svg_children_bounds(root, node, &IDENTITY, basis, depth),
            Role::Viewport => {
                let size = [p.size[0].unwrap_or(basis[0]), p.size[1].unwrap_or(basis[1])];
                let rect = Rect::new(p.at[0], p.at[1], size[0], size[1]);
                let inner = viewport_transform(rect, p.view_box, p.fit);
                let basis = p.view_box.map_or(size, |v| [v[2], v[3]]);
                self.svg_children_bounds(root, node, &inner, basis, depth)
            }
            Role::Use if depth < MAX_USES => {
                let target = p.href.as_deref().and_then(|id| self.svg_by_id(root, id))?;
                let tp = self.svg_parsed(target, basis)?;
                let at = [1.0, 0.0, 0.0, 1.0, p.at[0], p.at[1]];
                if tp.role == Role::Symbol {
                    let size = [p.size[0].unwrap_or(basis[0]), p.size[1].unwrap_or(basis[1])];
                    let inner = vector::concat(
                        &at,
                        &viewport_transform(Rect::new(0.0, 0.0, size[0], size[1]), tp.view_box, tp.fit),
                    );
                    let basis = tp.view_box.map_or(size, |v| [v[2], v[3]]);
                    return self.svg_children_bounds(root, target, &inner, basis, depth + 1);
                }
                let b = self.svg_bbox(root, target, &tp, basis, depth + 1)?;
                Some(vector::bounds(
                    &vector::concat(&at, &tp.transform.unwrap_or(IDENTITY)),
                    b,
                ))
            }
            _ => None,
        }
    }

    /// The union of the bounds of the children of `node` that draw, each through its transform and then `m`.
    fn svg_children_bounds(
        &mut self,
        root: NodeId,
        node: NodeId,
        m: &Transform,
        basis: [f32; 2],
        depth: u32,
    ) -> Option<[f32; 4]> {
        let (tree, styles) = (self.tree, self.styles);
        let mut out: Option<[f32; 4]> = None;
        for child in tree.children(node) {
            if tree.element(child).is_none() || styles.get(child).is_none_or(|s| s.display == Display::None) {
                continue;
            }
            let Some(cp) = self.svg_parsed(child, basis) else {
                continue;
            };
            let Some(b) = self.svg_bbox(root, child, &cp, basis, depth) else {
                continue;
            };
            let b = vector::bounds(&vector::concat(m, &cp.transform.unwrap_or(IDENTITY)), b);
            out = Some(match out {
                Some(o) => [o[0].min(b[0]), o[1].min(b[1]), o[2].max(b[2]), o[3].max(b[3])],
                None => b,
            });
        }
        out
    }

    /// Opens the mask the `mask` element `id` makes for an element whose user space goes to the page through `user`
    /// and whose bounds in it are `bbox`: a clip to the mask's region, then [`Cmd::PushMask`], what the mask draws
    /// and [`Cmd::MaskContent`]. False when there's no such mask, which masks nothing; one whose region is empty
    /// shows nothing.
    pub(crate) fn svg_mask(
        &mut self,
        root: NodeId,
        id: &str,
        user: Transform,
        bbox: Option<[f32; 4]>,
        basis: [f32; 2],
        depth: u32,
    ) -> bool {
        if depth >= MAX_USES {
            return false;
        }
        let Some(node) = self.svg_by_id(root, id) else {
            return false;
        };
        let Some(def) = self.svg_parsed(node, basis).and_then(|p| p.mask) else {
            return false;
        };
        let bbox = bbox.filter(|b| b[2] > b[0] && b[3] > b[1]);
        // The region, in user units: fractions of the bounds by default, -10% to 120% of them.
        let region = if def.user_space {
            let at = |i: usize, default: f32, of: f32| match def.region[i] {
                None => default * of,
                Some((v, true)) => v * of,
                Some((v, false)) => v,
            };
            Some([
                at(0, -0.1, basis[0]),
                at(1, -0.1, basis[1]),
                at(2, 1.2, basis[0]),
                at(3, 1.2, basis[1]),
            ])
        } else {
            bbox.map(|[x0, y0, x1, y1]| {
                let at = |i: usize, default: f32| def.region[i].map_or(default, |(v, _)| v);
                let (w, h) = (x1 - x0, y1 - y0);
                [
                    x0 + at(0, -0.1) * w,
                    y0 + at(1, -0.1) * h,
                    at(2, 1.2) * w,
                    at(3, 1.2) * h,
                ]
            })
        };
        // An empty region (or bounds it needs and doesn't have) still opens the mask, which then shows nothing,
        // so the commands keep their shape when it changes.
        let [x, y, w, h] = region.filter(|r| r[2] > 0.0 && r[3] > 0.0).unwrap_or([0.0; 4]);
        let mut b = PathBuilder::new();
        b.rect(x, y, w, h, 0.0, 0.0);
        self.cmds.push(Cmd::PushClipPath(ClipPath {
            parts: Arc::from([ClipPart::new(Arc::new(b.finish()), FillRule::NonZero)]),
            transform: user,
        }));
        let luminance = self.styles.get(node).is_none_or(|s| s.mask_type == MaskType::Luminance);
        self.cmds.push(Cmd::PushMask {
            luminance,
            inverted: false,
        });
        let content = match (def.content_bbox, bbox) {
            (false, _) => Some(user),
            (true, Some([x0, y0, x1, y1])) => Some(vector::concat(&user, &[x1 - x0, 0.0, 0.0, y1 - y0, x0, y0])),
            (true, None) => None,
        };
        if let Some(content) = content.filter(|_| w > 0.0 && h > 0.0) {
            self.svg_children(root, node, content, 1.0, basis, None, depth + 1);
        }
        self.cmds.push(Cmd::MaskContent);
        true
    }

    /// The clip the `clipPath` `id` makes for an element whose user space goes to the page through `user` and
    /// whose bounds in it are `bbox`: what its visible shapes (and the shapes its uses draw) cover, each by its
    /// `clip-rule`. `None` when there's no such clip path, which clips nothing; one without shapes clips everything.
    pub(crate) fn svg_clip(
        &mut self,
        root: NodeId,
        id: &str,
        user: Transform,
        bbox: Option<[f32; 4]>,
        basis: [f32; 2],
    ) -> Option<ClipPath> {
        let node = self.svg_by_id(root, id)?;
        let p = self.svg_parsed(node, basis)?;
        if p.role != Role::ClipPath {
            return None;
        }
        let mut base = user;
        if p.bbox_units {
            let [x0, y0, x1, y1] = bbox?;
            base = vector::concat(&base, &[x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
        }
        if let Some(m) = &p.transform {
            base = vector::concat(&base, m);
        }
        let (tree, styles) = (self.tree, self.styles);
        let mut parts = Vec::new();
        for child in tree.children(node) {
            let Some(style) = styles.get(child) else { continue };
            if style.display == Display::None || style.visibility != Visibility::Visible {
                continue;
            }
            let Some(cp) = self.svg_parsed(child, basis) else {
                continue;
            };
            // A use draws a shape in the clip, moved.
            let (shape, m) = match cp.role {
                Role::Shape => (cp, IDENTITY),
                Role::Use => {
                    let Some(tp) = cp
                        .href
                        .as_deref()
                        .and_then(|h| self.svg_by_id(root, h))
                        .and_then(|n| self.svg_parsed(n, basis))
                        .filter(|tp| tp.role == Role::Shape)
                    else {
                        continue;
                    };
                    let m = vector::concat(
                        &cp.transform.unwrap_or(IDENTITY),
                        &[1.0, 0.0, 0.0, 1.0, cp.at[0], cp.at[1]],
                    );
                    (tp, m)
                }
                _ => continue,
            };
            let m = vector::concat(&m, &shape.transform.unwrap_or(IDENTITY));
            let Some(path) = shape.path.filter(|p| !p.is_empty()) else {
                continue;
            };
            let path = if m == IDENTITY {
                path
            } else {
                Arc::new(path.transformed(&m))
            };
            parts.push(ClipPart::new(path, fill_rule(style.svg.clip_rule)));
        }
        Some(ClipPath {
            parts: parts.into(),
            transform: base,
        })
    }

    /// Fills and strokes a shape's `path` (whose bounds are `bbox`) through `t`, with `color` and `svg` its
    /// inherited color and paint.
    #[allow(clippy::too_many_arguments)]
    fn svg_shape(
        &mut self,
        root: NodeId,
        style: &ComputedStyle,
        path: Option<Arc<Path>>,
        bbox: Option<[f32; 4]>,
        color: Color,
        svg: &SvgPaint,
        t: &Transform,
        opacity: f32,
        basis: [f32; 2],
    ) {
        let t = *t;
        let Some(path) = path.filter(|p| !p.is_empty()) else {
            return;
        };
        if style.visibility != Visibility::Visible {
            return;
        }
        let current = color;
        if let Some(brush) = self.svg_brush(&svg.fill, current, svg.fill_opacity * opacity, root, bbox, &t, basis) {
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
        let diagonal = basis[0].hypot(basis[1]) / std::f32::consts::SQRT_2;
        let user = |l: Length| l.resolve(diagonal, &ctx);
        let width = user(svg.stroke_width);
        let brush = if width > 0.0 {
            self.svg_brush(
                &svg.stroke,
                current,
                svg.stroke_opacity * opacity,
                root,
                bbox,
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
                    Dash::new(&lengths[..n], user(svg.stroke_dashoffset)).map(Arc::new)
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

/// What laying out an svg `text` fills, kept between builds.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextScratch {
    /// Its characters, white space collapsed, its segments one after another.
    text: String,
    /// Each segment's runs, their ranges in the segment's text.
    runs: Vec<TextRun>,
    /// For each run style: the element it's from, and whether its font is slanted for an italic.
    styles: Vec<(NodeId, bool)>,
    segments: Vec<TextSegment>,
    glyphs: Vec<PlacedGlyph>,
}

/// Svg text set in one go: the `text` element's, or what follows a `tspan` that moves it.
#[derive(Clone, Copy, Debug)]
struct TextSegment {
    /// Where its text and its runs start.
    text: usize,
    runs: usize,
    /// Its `x` and `y`, where it sets them (and so starts a chunk, which `text-anchor` places), and its `dx` and
    /// `dy`.
    placed: [Option<f32>; 2],
    shift: [f32; 2],
    anchor: TextAnchor,
}

/// A glyph of svg text, its origin on the baseline in user units.
#[derive(Clone, Copy, Debug)]
struct PlacedGlyph {
    font: FontId,
    glyph: u32,
    size: f32,
    /// Its run's style, in [`TextScratch::styles`].
    style: u32,
    x: f32,
    y: f32,
    advance: f32,
}

/// Moves a chunk's glyphs (from `first`, set from `x0` to `x1`) by its `text-anchor`.
fn anchor_chunk(glyphs: &mut [PlacedGlyph], (first, x0, anchor): (usize, f32, TextAnchor), x1: f32) {
    let shift = match anchor {
        TextAnchor::Start => return,
        TextAnchor::Middle => 0.5 * (x1 - x0),
        TextAnchor::End => x1 - x0,
    };
    for g in &mut glyphs[first..] {
        g.x -= shift;
    }
}

impl Builder<'_> {
    /// Draws an svg `text`: each run of its glyphs as a glyph run when it's filled with a color in a drawing that's
    /// only moved and scaled, and otherwise (a gradient, a stroke, a turned or skewed drawing) as their outlines,
    /// painted like a shape.
    fn svg_text(
        &mut self,
        root: NodeId,
        node: NodeId,
        t: &Transform,
        opacity: f32,
        basis: [f32; 2],
        via: Option<&Through>,
    ) {
        let Some(bbox) = self.svg_text_layout(node, basis) else {
            return;
        };
        let s = std::mem::take(&mut self.svg_text);
        let styles = self.styles;
        let t = *t;
        let simple = t[1] == 0.0 && t[2] == 0.0 && t[0] == t[3] && t[0] > 0.0;
        let mut i = 0;
        while i < s.glyphs.len() {
            let first = s.glyphs[i];
            let mut j = i + 1;
            while j < s.glyphs.len() {
                let g = &s.glyphs[j];
                if (g.font, g.size, g.style) != (first.font, first.size, first.style) {
                    break;
                }
                j += 1;
            }
            let piece = &s.glyphs[i..j];
            i = j;
            let (element, slanted) = s.styles[first.style as usize];
            let Some(style) = styles.get(element) else { continue };
            if style.visibility != Visibility::Visible {
                continue;
            }
            let (color, mut svg) = paint_through(style, via);
            let skew = if slanted { ITALIC_SKEW } else { 0.0 };
            if simple && svg.stroke == SvgFill::None {
                let alpha = svg.fill_opacity * opacity;
                match self.svg_brush(&svg.fill, color, alpha, root, Some(bbox), &t, basis) {
                    Some(Brush::Solid(c)) => {
                        let k = t[0];
                        let positions = piece.iter().map(|g| GlyphPos {
                            glyph: g.glyph,
                            x: k * g.x + t[4],
                            y: k * g.y + t[5],
                        });
                        // From the page's origin, so drawn text that moves slowly (an animation) moves smoothly.
                        self.push_glyphs(first.font, first.size * k, c, [skew, 0.0], [0.0, 0.0], positions);
                        continue;
                    }
                    None => continue,
                    Some(Brush::Gradient(_)) => {}
                }
            }
            let mut b = PathBuilder::new();
            for g in piece {
                let outline = self.engine.outline(g.font, g.glyph);
                // Em units, y up, to user units.
                let at = |p: [f32; 2]| [g.x + (p[0] + skew * p[1]) * g.size, g.y - p[1] * g.size];
                for contour in outline.iter() {
                    let start = match contour.first() {
                        Some(OutlineSegment::Line(p)) => p[0],
                        Some(OutlineSegment::Quad(p)) => p[0],
                        Some(OutlineSegment::Cubic(p)) => p[0],
                        None => continue,
                    };
                    b.move_to(at(start));
                    for seg in contour {
                        match *seg {
                            OutlineSegment::Line([_, p]) => b.line_to(at(p)),
                            OutlineSegment::Quad([_, c, p]) => b.quad_to(at(c), at(p)),
                            OutlineSegment::Cubic([_, c1, c2, p]) => b.cubic_to(at(c1), at(c2), at(p)),
                        }
                    }
                    b.close();
                }
            }
            // A font's outlines are drawn nonzero, whatever `fill-rule` says.
            if svg.fill_rule != computed::FillRule::NonZero {
                svg.to_mut().fill_rule = computed::FillRule::NonZero;
            }
            self.svg_shape(
                root,
                style,
                Some(Arc::new(b.finish())),
                Some(bbox),
                color,
                &svg,
                &t,
                opacity,
                basis,
            );
        }
        self.svg_text = s;
    }

    /// Lays out the svg `text` at `node` into [`Builder::svg_text`], in its user units, and returns its bounds there:
    /// its glyphs' advances, from their fonts' ascent to their descent. `None` when it has no glyphs.
    fn svg_text_layout(&mut self, node: NodeId, basis: [f32; 2]) -> Option<[f32; 4]> {
        let mut s = std::mem::take(&mut self.svg_text);
        s.text.clear();
        s.runs.clear();
        s.styles.clear();
        s.segments.clear();
        s.glyphs.clear();
        // White space collapses to one space, and none at either end.
        let mut space = true;
        self.svg_text_collect(&mut s, node, basis, &mut space, 0);
        if s.text.ends_with(' ') {
            s.text.pop();
            // The last character is always the last run's.
            if let Some(r) = s.runs.last_mut() {
                r.range.end -= 1;
                if r.range.is_empty() {
                    s.runs.pop();
                }
            }
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            align: TextAlign::Start,
            line_height: None,
        };
        let styles = self.styles;
        let mut pen = [0.0f32; 2];
        // The chunk being set: its first glyph, where it starts, and its anchor.
        let mut chunk = (0, 0.0, TextAnchor::Start);
        for k in 0..s.segments.len() {
            let seg = s.segments[k];
            let text_end = s.segments.get(k + 1).map_or(s.text.len(), |n| n.text);
            let runs_end = s.segments.get(k + 1).map_or(s.runs.len(), |n| n.runs);
            let starts_chunk = seg.placed.iter().any(Option::is_some);
            if starts_chunk {
                anchor_chunk(&mut s.glyphs, chunk, pen[0]);
            }
            pen = [
                seg.placed[0].unwrap_or(pen[0]) + seg.shift[0],
                seg.placed[1].unwrap_or(pen[1]) + seg.shift[1],
            ];
            if starts_chunk {
                chunk = (s.glyphs.len(), pen[0], seg.anchor);
            }
            if seg.runs >= runs_end {
                continue;
            }
            let p = self
                .engine
                .layout_shared(&s.text[seg.text..text_end], &s.runs[seg.runs..runs_end], &params);
            let baseline = p.lines.first().map_or(0.0, |l| l.baseline);
            let mut end = 0.0f32;
            for g in &p.glyphs {
                let element = s.styles[g.style as usize].0;
                let dominant = styles
                    .get(element)
                    .map_or(DominantBaseline::Alphabetic, |st| st.svg.dominant_baseline);
                let (ascent, descent, _) = self.engine.metrics(g.font);
                // How far below `y` the baseline goes, in em.
                let drop = match dominant {
                    DominantBaseline::Alphabetic => 0.0,
                    DominantBaseline::Middle => 0.25,
                    DominantBaseline::Central => 0.5 * (ascent - descent),
                    DominantBaseline::Hanging => 0.8 * ascent,
                    DominantBaseline::TextTop => ascent,
                    DominantBaseline::TextBottom => -descent,
                };
                s.glyphs.push(PlacedGlyph {
                    font: g.font,
                    glyph: g.glyph,
                    size: g.size,
                    style: g.style,
                    x: pen[0] + g.x,
                    y: pen[1] + (g.y - baseline) + drop * g.size,
                    advance: g.advance,
                });
                end = end.max(g.x + g.advance);
            }
            pen[0] += end;
        }
        anchor_chunk(&mut s.glyphs, chunk, pen[0]);
        let mut bounds: Option<[f32; 4]> = None;
        for g in &s.glyphs {
            let (ascent, descent, _) = self.engine.metrics(g.font);
            let b = [g.x, g.y - ascent * g.size, g.x + g.advance, g.y + descent * g.size];
            bounds = Some(match bounds {
                Some(o) => [o[0].min(b[0]), o[1].min(b[1]), o[2].max(b[2]), o[3].max(b[3])],
                None => b,
            });
        }
        self.svg_text = s;
        bounds
    }

    /// Adds the text of `node` (the `text`, or a `tspan` in it, `depth` deep) and of its `tspan`s to `s`, in
    /// document order: a `tspan` that moves starts a segment, and each element's text is a run in its own font.
    fn svg_text_collect(&mut self, s: &mut TextScratch, node: NodeId, basis: [f32; 2], space: &mut bool, depth: u32) {
        let (tree, styles) = (self.tree, self.styles);
        let Some(style) = styles.get(node) else { return };
        if style.display == Display::None || depth > MAX_TSPANS {
            return;
        }
        let (placed, shift) = self
            .svg_parsed(node, basis)
            .map_or(([None; 2], [0.0; 2]), |p| (p.placed, p.shift));
        if depth == 0 || placed.iter().any(Option::is_some) || shift != [0.0; 2] {
            s.segments.push(TextSegment {
                text: s.text.len(),
                runs: s.runs.len(),
                // The text starts a chunk at its `x` and `y`, which are 0 where it doesn't set them.
                placed: if depth == 0 {
                    placed.map(|v| Some(v.unwrap_or(0.0)))
                } else {
                    placed
                },
                shift,
                anchor: style.svg.text_anchor,
            });
        }
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let index = s.styles.len() as u32;
        s.styles.push((node, choice.synthetic_italic));
        let tspan = self.atoms.get("tspan");
        for child in tree.children(node) {
            match &tree.node(child).kind {
                NodeKind::Text(text) => {
                    let Some(&seg) = s.segments.last() else { return };
                    let start = s.text.len();
                    // A word goes on across tspans: one capitalized has its first letter before this text.
                    let mut in_word = s
                        .text
                        .chars()
                        .rev()
                        .take_while(|c| !c.is_whitespace())
                        .any(char::is_alphanumeric);
                    for c in text.chars() {
                        if c.is_whitespace() {
                            in_word = false;
                            if !*space {
                                s.text.push(' ');
                                *space = true;
                            }
                        } else {
                            style.text_transform.push(c, &mut in_word, &mut s.text);
                            *space = false;
                        }
                    }
                    let end = s.text.len();
                    if end == start {
                        continue;
                    }
                    let (a, b) = (start - seg.text, end - seg.text);
                    let in_segment = s.runs.len() > seg.runs;
                    match s.runs.last_mut() {
                        Some(r) if in_segment && r.style == index && r.range.end == a => r.range.end = b,
                        _ => s.runs.push(TextRun {
                            range: a..b,
                            font: choice.font,
                            size: style.font_size,
                            style: index,
                            letter_spacing: style.letter_spacing,
                        }),
                    }
                }
                NodeKind::Element(e) if Some(e.tag) == tspan => {
                    self.svg_text_collect(s, child, basis, space, depth + 1);
                }
                _ => {}
            }
        }
    }
}

/// What a `use` passes the element it draws: the color and svg paint it inherits from the use, and those it would
/// inherit where it is, to tell what it inherits from what it sets.
pub(crate) struct Through {
    outside_color: Color,
    outside: Arc<SvgPaint>,
    color: Color,
    svg: SvgPaint,
}

/// The color and svg paint `style` draws with: its own, but through a use, each that's what it would inherit where
/// it is comes from the use instead.
fn paint_through<'s>(style: &'s ComputedStyle, via: Option<&Through>) -> (Color, Cow<'s, SvgPaint>) {
    let Some(v) = via else {
        return (style.color, Cow::Borrowed(&*style.svg));
    };
    let color = if style.color == v.outside_color {
        v.color
    } else {
        style.color
    };
    let (own, out, from) = (&*style.svg, &*v.outside, &v.svg);
    macro_rules! pick {
        ($($f:ident),* $(,)?) => {
            SvgPaint { $($f: if own.$f == out.$f { from.$f.clone() } else { own.$f.clone() }),* }
        };
    }
    let svg = pick!(
        fill,
        fill_rule,
        clip_rule,
        fill_opacity,
        stroke,
        stroke_width,
        stroke_linecap,
        stroke_linejoin,
        stroke_miterlimit,
        stroke_opacity,
        stroke_dasharray,
        stroke_dashoffset,
        stop_color,
        stop_opacity,
        text_anchor,
        dominant_baseline,
    );
    (color, Cow::Owned(svg))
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
    fn text_positions_take_the_first_of_a_list() {
        let p = parse(
            "text",
            &[("x", "10 20 30"), ("dx", "3,4"), ("y", "50%")],
            0,
            [100.0, 80.0],
        );
        assert_eq!(p.role, Role::Text);
        assert_eq!(p.placed, [Some(10.0), Some(40.0)]);
        assert_eq!(p.shift, [3.0, 0.0]);
        let t = parse("tspan", &[], 0, [100.0, 80.0]);
        assert_eq!((t.role, t.placed), (Role::Other, [None, None]));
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
