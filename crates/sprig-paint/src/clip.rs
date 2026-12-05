//! `clip-path`: basic shapes and `clipPath` elements, as the clips around what an element draws.
//!
//! On a box, `inset()` and `circle()` are rounded-rectangle clips, exact and as cheap as `overflow: hidden`; the
//! other shapes and `url(#id)` are masks ([`Cmd::PushClipPath`]). A box's `mask` opens here too.

use std::sync::Arc;

use sprig_layout::{BoxLayout, Rect};
use sprig_style::computed::{self, BasicShape, ClipPathValue, ComputedStyle, MaskValue, ShapeRadius};
use sprig_style::values::{Length, LengthCtx};

use crate::vector::{self, FillRule, IDENTITY, Path, PathBuilder, Point};
use crate::{Builder, ClipPart, ClipPath, Cmd, RRect};

/// How far along each side a cubic's control points reach to draw a quarter circle, as a fraction of its radius.
const KAPPA: f32 = 0.552_284_8;

pub(crate) fn fill_rule(r: computed::FillRule) -> FillRule {
    match r {
        computed::FillRule::NonZero => FillRule::NonZero,
        computed::FillRule::EvenOdd => FillRule::EvenOdd,
    }
}

/// An `inset()`'s box in `r`: x0, y0, x1, y1. Insets that cross meet.
fn inset_box(insets: &[Length; 4], r: Rect, ctx: &LengthCtx) -> [f32; 4] {
    let x0 = r.x + insets[3].resolve(r.w, ctx);
    let y0 = r.y + insets[0].resolve(r.h, ctx);
    let x1 = (r.x + r.w - insets[1].resolve(r.w, ctx)).max(x0);
    let y1 = (r.y + r.h - insets[2].resolve(r.h, ctx)).max(y0);
    [x0, y0, x1, y1]
}

/// Corner radii (top left on) of a `w` by `h` box, scaled down together where neighbors would overlap, as CSS does.
fn corner_radii(radii: &[Length; 4], w: f32, h: f32, ctx: &LengthCtx) -> [f32; 4] {
    let r = radii.map(|l| l.resolve(w, ctx).max(0.0));
    let mut f: f32 = 1.0;
    for (sum, side) in [(r[0] + r[1], w), (r[1] + r[2], h), (r[2] + r[3], w), (r[3] + r[0], h)] {
        if sum > side && sum > 0.0 {
            f = f.min(side / sum);
        }
    }
    r.map(|v| v * f)
}

/// A circle's center and radius in `r`.
fn circle(radius: ShapeRadius, at: (Length, Length), r: Rect, ctx: &LengthCtx) -> (Point, f32) {
    let c = [r.x + at.0.resolve(r.w, ctx), r.y + at.1.resolve(r.h, ctx)];
    let sides = [c[0] - r.x, r.x + r.w - c[0], c[1] - r.y, r.y + r.h - c[1]].map(f32::abs);
    let radius = match radius {
        ShapeRadius::ClosestSide => sides.into_iter().fold(f32::INFINITY, f32::min),
        ShapeRadius::FarthestSide => sides.into_iter().fold(0.0, f32::max),
        ShapeRadius::Length(l) => l.resolve(r.w.hypot(r.h) / std::f32::consts::SQRT_2, ctx),
    };
    (c, radius.max(0.0))
}

/// An ellipse's center and radii in `r`.
fn ellipse(rx: ShapeRadius, ry: ShapeRadius, at: (Length, Length), r: Rect, ctx: &LengthCtx) -> (Point, f32, f32) {
    let c = [r.x + at.0.resolve(r.w, ctx), r.y + at.1.resolve(r.h, ctx)];
    let one = |radius: ShapeRadius, near: f32, far: f32, basis: f32| match radius {
        ShapeRadius::ClosestSide => near.abs().min(far.abs()),
        ShapeRadius::FarthestSide => near.abs().max(far.abs()),
        ShapeRadius::Length(l) => l.resolve(basis, ctx).max(0.0),
    };
    let rx = one(rx, c[0] - r.x, r.x + r.w - c[0], r.w);
    let ry = one(ry, c[1] - r.y, r.y + r.h - c[1], r.h);
    (c, rx, ry)
}

/// A rectangle with each corner (top left on) rounded by its radius.
fn rounded(b: &mut PathBuilder, [x0, y0, x1, y1]: [f32; 4], [tl, tr, br, bl]: [f32; 4]) {
    let k = 1.0 - KAPPA;
    b.move_to([x0 + tl, y0]);
    b.line_to([x1 - tr, y0]);
    if tr > 0.0 {
        b.cubic_to([x1 - tr * k, y0], [x1, y0 + tr * k], [x1, y0 + tr]);
    }
    b.line_to([x1, y1 - br]);
    if br > 0.0 {
        b.cubic_to([x1, y1 - br * k], [x1 - br * k, y1], [x1 - br, y1]);
    }
    b.line_to([x0 + bl, y1]);
    if bl > 0.0 {
        b.cubic_to([x0 + bl * k, y1], [x0, y1 - bl * k], [x0, y1 - bl]);
    }
    b.line_to([x0, y0 + tl]);
    if tl > 0.0 {
        b.cubic_to([x0, y0 + tl * k], [x0 + tl * k, y0], [x0 + tl, y0]);
    }
    b.close();
}

/// A basic shape in the coordinates its reference box `r` is in, and its fill rule.
pub(crate) fn shape_path(shape: &BasicShape, r: Rect, ctx: &LengthCtx) -> (Path, FillRule) {
    let mut b = PathBuilder::new();
    let rule = match shape {
        BasicShape::Inset { insets, radii } => {
            let bx = inset_box(insets, r, ctx);
            rounded(&mut b, bx, corner_radii(radii, bx[2] - bx[0], bx[3] - bx[1], ctx));
            FillRule::NonZero
        }
        BasicShape::Circle { radius, at } => {
            let (c, radius) = circle(*radius, *at, r, ctx);
            b.ellipse(c[0], c[1], radius, radius);
            FillRule::NonZero
        }
        BasicShape::Ellipse { rx, ry, at } => {
            let (c, rx, ry) = ellipse(*rx, *ry, *at, r, ctx);
            b.ellipse(c[0], c[1], rx, ry);
            FillRule::NonZero
        }
        BasicShape::Polygon { rule, points } => {
            let pts: Vec<Point> = points
                .iter()
                .map(|(x, y)| [r.x + x.resolve(r.w, ctx), r.y + y.resolve(r.h, ctx)])
                .collect();
            b.polyline(&pts, true);
            fill_rule(*rule)
        }
        BasicShape::Path { rule, d } => {
            let path = vector::parse_path_data(d).0;
            return (path.transformed(&[1.0, 0.0, 0.0, 1.0, r.x, r.y]), fill_rule(*rule));
        }
    };
    (b.finish(), rule)
}

impl Builder<'_> {
    /// The clip a box's `clip-path` makes, around everything it draws: `None` without one, or when its `url()`
    /// names no `clipPath` (which, as in CSS, clips nothing).
    /// Opens a box's `mask`, if it has one: a clip to where it masks, [`Cmd::PushMask`], what masks and
    /// [`Cmd::MaskContent`]. A gradient's alpha masks the border box; an svg `mask`'s user space is the border box's,
    /// in pixels from its corner, as a clip path's is.
    pub(crate) fn box_mask(&mut self, b: &BoxLayout, style: &ComputedStyle) -> bool {
        let r = b.rect;
        match &style.mask {
            MaskValue::None => false,
            MaskValue::Image(g) => {
                let shape = RRect::new(r, [0.0; 4]);
                self.cmds.push(Cmd::PushClip(shape));
                self.cmds.push(Cmd::PushMask {
                    luminance: false,
                    inverted: false,
                });
                let ctx = self.ctx(style);
                self.cmds.push(Cmd::Fill {
                    shape,
                    paint: crate::gradient(g, r, style.color, &ctx, None),
                });
                self.cmds.push(Cmd::MaskContent);
                true
            }
            MaskValue::Url(id) => {
                let user = [1.0, 0.0, 0.0, 1.0, r.x, r.y];
                let root = self.tree.root();
                self.note_reader(b.node);
                self.svg_mask(root, id, user, Some([0.0, 0.0, r.w, r.h]), [r.w, r.h], 0)
            }
        }
    }

    pub(crate) fn box_clip(&mut self, b: &BoxLayout, style: &ComputedStyle) -> Option<Cmd> {
        let r = b.rect;
        match &style.clip_path {
            ClipPathValue::None => None,
            ClipPathValue::Shape(shape) => {
                let ctx = self.ctx(style);
                Some(match &**shape {
                    BasicShape::Inset { insets, radii } => {
                        let [x0, y0, x1, y1] = inset_box(insets, r, &ctx);
                        let (w, h) = (x1 - x0, y1 - y0);
                        Cmd::PushClip(RRect::new(Rect { x: x0, y: y0, w, h }, corner_radii(radii, w, h, &ctx)))
                    }
                    BasicShape::Circle { radius, at } => {
                        let (c, radius) = circle(*radius, *at, r, &ctx);
                        let square = Rect {
                            x: c[0] - radius,
                            y: c[1] - radius,
                            w: 2.0 * radius,
                            h: 2.0 * radius,
                        };
                        Cmd::PushClip(RRect::new(square, [radius; 4]))
                    }
                    shape => {
                        let (path, rule) = shape_path(shape, r, &ctx);
                        Cmd::PushClipPath(ClipPath {
                            parts: Arc::from([ClipPart::new(Arc::new(path), rule)]),
                            transform: IDENTITY,
                        })
                    }
                })
            }
            ClipPathValue::Url(id) => {
                // The clip path's user space is the border box's, in pixels from its corner.
                let user = [1.0, 0.0, 0.0, 1.0, r.x, r.y];
                let root = self.tree.root();
                self.note_reader(b.node);
                self.svg_clip(root, id, user, Some([0.0, 0.0, r.w, r.h]), [r.w, r.h])
                    .map(Cmd::PushClipPath)
            }
        }
    }
}
