//! Painting an `svg` element: its shapes, with their presentation attributes, as [`Cmd::Path`]s in its content
//! box.
//!
//! What each element's attributes mean is parsed once and kept, keyed by a hash of the attributes, so a
//! repaint (a hover that changes `color`, say) only walks the tree and emits commands.

use std::sync::Arc;

use sprig_dom::{Atoms, NodeId, Tree};
use sprig_layout::{BoxLayout, Rect};
use sprig_style::computed::{ComputedStyle, Display, Visibility};
use sprig_style::token::tokenize;
use sprig_style::values::{Color, ColorValue, Input};

use crate::vector::{self, FillRule, Fnv, LineCap, LineJoin, Path, PathBuilder, PathStyle, Point, Stroke, Transform};
use crate::{Builder, Cmd};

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

/// A paint as written: `none` or a color.
type PaintValue = Option<ColorValue>;

/// Presentation attributes an element sets, each `None` when it inherits.
#[derive(Clone, Debug, Default, PartialEq)]
struct Props {
    fill: Option<PaintValue>,
    stroke: Option<PaintValue>,
    fill_rule: Option<FillRule>,
    fill_opacity: Option<f32>,
    stroke_opacity: Option<f32>,
    stroke_width: Option<f32>,
    cap: Option<LineCap>,
    join: Option<LineJoin>,
    miter_limit: Option<f32>,
}

/// What an element's attributes mean, parsed.
#[derive(Clone, Debug)]
pub(crate) struct Parsed {
    /// A hash of the attributes (and of the viewport size percentages are of) these were parsed from.
    hash: u64,
    role: Role,
    path: Option<Arc<Path>>,
    props: Props,
    opacity: f32,
    transform: Option<Transform>,
    /// The viewBox, for an `svg`.
    view_box: Option<[f32; 4]>,
    /// How the viewBox fits: the alignment on each axis (0 to 1), and whether it's scaled to cover (`slice`);
    /// `None` stretches it (`none`).
    fit: Option<([f32; 2], bool)>,
    /// When it was last used, so a rebuild can drop what's gone.
    pub(crate) seen: u32,
}

/// The inherited presentation state while walking an svg.
#[derive(Clone, Copy)]
struct State {
    fill: PaintValue,
    stroke: PaintValue,
    fill_rule: FillRule,
    fill_opacity: f32,
    stroke_opacity: f32,
    line: Stroke,
    /// The product of the group opacities above (applied to each shape: an approximation of group opacity).
    opacity: f32,
}

impl State {
    fn initial() -> State {
        State {
            fill: Some(ColorValue::Color(Color::BLACK)),
            stroke: None,
            fill_rule: FillRule::NonZero,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            line: Stroke::default(),
            opacity: 1.0,
        }
    }

    fn apply(mut self, p: &Props, opacity: f32) -> State {
        self.fill = p.fill.unwrap_or(self.fill);
        self.stroke = p.stroke.unwrap_or(self.stroke);
        self.fill_rule = p.fill_rule.unwrap_or(self.fill_rule);
        self.fill_opacity = p.fill_opacity.unwrap_or(self.fill_opacity);
        self.stroke_opacity = p.stroke_opacity.unwrap_or(self.stroke_opacity);
        self.line.width = p.stroke_width.unwrap_or(self.line.width);
        self.line.cap = p.cap.unwrap_or(self.line.cap);
        self.line.join = p.join.unwrap_or(self.line.join);
        self.line.miter_limit = p.miter_limit.unwrap_or(self.line.miter_limit);
        self.opacity *= opacity;
        self
    }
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

fn opacity(v: &str) -> Option<f32> {
    let v = v.trim();
    let n = match v.strip_suffix('%') {
        Some(p) => number(p)? / 100.0,
        None => number(v)?,
    };
    Some(n.clamp(0.0, 1.0))
}

fn paint(v: &str) -> Option<PaintValue> {
    let v = v.trim();
    if v == "none" {
        return Some(None);
    }
    let toks = tokenize(v);
    let mut input = Input::new(&toks);
    let c = input.color()?;
    input.at_end().then_some(Some(c))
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
    let mut p = Props::default();
    for &(name, v) in attrs {
        match name {
            "fill" => p.fill = paint(v),
            "stroke" => p.stroke = paint(v),
            "fill-rule" => {
                p.fill_rule = match v.trim() {
                    "nonzero" => Some(FillRule::NonZero),
                    "evenodd" => Some(FillRule::EvenOdd),
                    _ => None,
                }
            }
            "fill-opacity" => p.fill_opacity = opacity(v),
            "stroke-opacity" => p.stroke_opacity = opacity(v),
            "stroke-width" => p.stroke_width = length(v, diag).filter(|w| *w >= 0.0),
            "stroke-linecap" => {
                p.cap = match v.trim() {
                    "butt" => Some(LineCap::Butt),
                    "round" => Some(LineCap::Round),
                    "square" => Some(LineCap::Square),
                    _ => None,
                }
            }
            "stroke-linejoin" => {
                p.join = match v.trim() {
                    "miter" => Some(LineJoin::Miter),
                    "round" => Some(LineJoin::Round),
                    "bevel" => Some(LineJoin::Bevel),
                    _ => None,
                }
            }
            "stroke-miterlimit" => p.miter_limit = number(v).filter(|m| *m >= 1.0),
            _ => {}
        }
    }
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
    let view_box = (tag == "svg").then(|| get("viewbox")).flatten().and_then(|v| {
        let mut n = Vec::new();
        vector::parse_numbers(v, &mut n)?;
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| [n[0], n[1], n[2], n[3]])
    });
    Parsed {
        hash,
        role,
        path,
        props: p,
        opacity: get("opacity").and_then(opacity).unwrap_or(1.0),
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
        self.svg_element(b.node, t, State::initial(), basis);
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

    fn svg_element(&mut self, node: NodeId, outer: Transform, state: State, basis: [f32; 2]) {
        let Some(style) = self.styles.get(node) else { return };
        if style.display == Display::None {
            return;
        }
        let Some(p) = self.svg_parsed(node, basis) else { return };
        let t = match &p.transform {
            Some(m) => vector::concat(&outer, m),
            None => outer,
        };
        let state = state.apply(&p.props, p.opacity);
        match p.role {
            Role::Other => {}
            Role::Group => {
                let tree = self.tree;
                for child in tree.children(node) {
                    if tree.element(child).is_some() {
                        self.svg_element(child, t, state, basis);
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
                let current = style.color;
                let color = |paint: ColorValue, alpha: f32| {
                    let mut c = paint.resolve(current);
                    c.a *= alpha * state.opacity;
                    c
                };
                if let Some(fill) = state.fill {
                    let c = color(fill, state.fill_opacity);
                    if !c.is_transparent() {
                        self.cmds.push(Cmd::Path {
                            path: path.clone(),
                            transform: t,
                            style: PathStyle::Fill(state.fill_rule),
                            color: c,
                        });
                    }
                }
                if let Some(stroke) = state.stroke
                    && state.line.width > 0.0
                {
                    let c = color(stroke, state.stroke_opacity);
                    if !c.is_transparent() {
                        self.cmds.push(Cmd::Path {
                            path,
                            transform: t,
                            style: PathStyle::Stroke(state.line),
                            color: c,
                        });
                    }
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
    fn attributes_parse_into_shapes_and_paints() {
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
        assert_eq!(p.props.fill, Some(Some(ColorValue::CurrentColor)));
        assert_eq!(p.props.stroke, Some(None));
        assert!(!p.path.unwrap().is_empty());
        let g = parse(
            "g",
            &[("opacity", "50%"), ("transform", "translate(3)"), ("fill", "bogus")],
            0,
            [1.0, 1.0],
        );
        assert_eq!(g.opacity, 0.5);
        assert_eq!(g.transform.unwrap()[4], 3.0);
        assert_eq!(g.props.fill, None);
    }
}
