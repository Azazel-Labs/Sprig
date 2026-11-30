//! Painting an `svg` element: its shapes, painted by their computed `fill` and `stroke` (presentation attributes
//! cascade as CSS), as [`Cmd::Path`]s in its content box.
//!
//! Each element's geometry is parsed once and kept, keyed by a hash of its attributes, so a repaint (a hover
//! that changes `fill`, say) only walks the tree and emits commands.

use std::sync::Arc;

use sprig_dom::{Atoms, NodeId, Tree};
use sprig_layout::{BoxLayout, Rect};
use sprig_style::computed::{self, ComputedStyle, Display, Visibility};
use sprig_style::values::{ColorValue, Length};

use crate::vector::{
    self, Dash, FillRule, Fnv, LineCap, LineJoin, Path, PathBuilder, PathStyle, Point, Stroke, Transform,
};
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
    /// When it was last used, so a rebuild can drop what's gone.
    pub(crate) seen: u32,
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
    let view_box = (tag == "svg").then(|| get("viewbox")).flatten().and_then(|v| {
        let mut n = Vec::new();
        vector::parse_numbers(v, &mut n)?;
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| [n[0], n[1], n[2], n[3]])
    });
    Parsed {
        hash,
        role,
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
        self.svg_element(b.node, t, 1.0, basis, true);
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

    /// Draws `node` and what's in it. `opacity` is the product of the group opacities above it (applied to each
    /// shape's color: an approximation of group opacity).
    fn svg_element(&mut self, node: NodeId, outer: Transform, opacity: f32, basis: [f32; 2], root: bool) {
        let Some(style) = self.styles.get(node) else { return };
        if style.display == Display::None {
            return;
        }
        let Some(p) = self.svg_parsed(node, basis) else { return };
        let t = match &p.transform {
            Some(m) => vector::concat(&outer, m),
            None => outer,
        };
        let opacity = if root { opacity } else { opacity * style.opacity };
        match p.role {
            Role::Other => {}
            Role::Group => {
                let tree = self.tree;
                for child in tree.children(node) {
                    if tree.element(child).is_some() {
                        self.svg_element(child, t, opacity, basis, false);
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
                let color = |paint: ColorValue, alpha: f32| {
                    let mut c = paint.resolve(current);
                    c.a *= alpha * opacity;
                    c
                };
                if let Some(fill) = svg.fill {
                    let c = color(fill, svg.fill_opacity);
                    if !c.is_transparent() {
                        let rule = match svg.fill_rule {
                            computed::FillRule::NonZero => FillRule::NonZero,
                            computed::FillRule::EvenOdd => FillRule::EvenOdd,
                        };
                        self.cmds.push(Cmd::Path {
                            path: path.clone(),
                            transform: t,
                            style: PathStyle::Fill(rule),
                            color: c,
                        });
                    }
                }
                let ctx = self.ctx(style);
                // A percentage is of the viewport's diagonal over the square root of 2.
                let user = |l: Length| match l {
                    Length::Percent(p) => p / 100.0 * basis[0].hypot(basis[1]) / std::f32::consts::SQRT_2,
                    l => l.to_px(&ctx).unwrap_or(0.0),
                };
                let width = user(svg.stroke_width);
                if let Some(stroke) = svg.stroke
                    && width > 0.0
                {
                    let c = color(stroke, svg.stroke_opacity);
                    if !c.is_transparent() {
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
