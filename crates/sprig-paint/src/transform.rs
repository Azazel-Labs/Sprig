//! Transforms and pivots of boxes, as drawn and as hit tested.

use super::*;

/// The matrix a box's `transform` and `transform-origin` make, from the box's coordinates to its parent's (both
/// in page pixels, as the box is laid out); `None` for `transform: none`. Percentages are of the border box.
pub fn box_transform(style: &ComputedStyle, rect: Rect, ctx: &LengthCtx) -> Option<vector::Transform> {
    if style.transform.is_empty() {
        return None;
    }
    let (ox, oy) = style.transform_origin;
    let origin = [rect.x + ox.resolve(rect.w, ctx), rect.y + oy.resolve(rect.h, ctx)];
    let mut m = [1.0, 0.0, 0.0, 1.0, origin[0], origin[1]];
    for f in style.transform.iter() {
        let f = match *f {
            TransformFn::Translate(x, y) => [1.0, 0.0, 0.0, 1.0, x.resolve(rect.w, ctx), y.resolve(rect.h, ctx)],
            TransformFn::Scale(x, y) => [x, 0.0, 0.0, y, 0.0, 0.0],
            TransformFn::Rotate(deg) => {
                let (s, c) = deg.to_radians().sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            TransformFn::Skew(x, y) => [1.0, y.to_radians().tan(), x.to_radians().tan(), 1.0, 0.0, 0.0],
            TransformFn::Matrix(m) => m,
        };
        m = vector::concat(&m, &f);
    }
    let m = vector::concat(&m, &[1.0, 0.0, 0.0, 1.0, -origin[0], -origin[1]]);
    m.iter().all(|v| v.is_finite()).then_some(m)
}

/// [`box_transform`] after a translate the host moved the box by (see [`Media::translate`]), which comes first
/// as CSS's `translate` property does: a box with one has a transform, even a translate by nothing.
pub fn element_transform(
    style: &ComputedStyle,
    rect: Rect,
    ctx: &LengthCtx,
    translate: Option<(f32, f32)>,
) -> Option<vector::Transform> {
    let t = box_transform(style, rect, ctx);
    let Some((x, y)) = translate else { return t };
    let moved = [1.0, 0.0, 0.0, 1.0, x, y];
    let m = match t {
        Some(t) => vector::concat(&moved, &t),
        None => moved,
    };
    m.iter().all(|v| v.is_finite()).then_some(m)
}

/// Whether the commands inside the transform opened at `at` hold something a renderer can't move by rewriting
/// the transform alone (a mask, a clip path, a filter, a backdrop or a canvas, whose textures are where they're drawn): a transition of
/// it then isn't tied to the command, which is painted again each frame instead.
pub(crate) fn pins_transform(cmds: &[Cmd], at: usize) -> bool {
    let mut depth = 0u32;
    for c in &cmds[at..] {
        match c {
            Cmd::PushTransform(_) => depth += 1,
            Cmd::PopTransform => {
                depth -= 1;
                if depth == 0 {
                    return false;
                }
            }
            Cmd::PushMask { .. }
            | Cmd::PushClipPath(_)
            | Cmd::PushFilter(_)
            | Cmd::Backdrop { .. }
            | Cmd::Host { .. }
            | Cmd::Effect { .. } => return true,
            _ => {}
        }
    }
    false
}

/// Where a box's transform turns about, `[x, y, x', y']` as [`Track::pivot`] has it: its `transform-origin`,
/// moved by the translate the host added (see [`element_transform`]).
pub fn transform_pivot(style: &ComputedStyle, rect: Rect, ctx: &LengthCtx, translate: Option<(f32, f32)>) -> [f32; 4] {
    let (ox, oy) = style.transform_origin;
    let (x, y) = (rect.x + ox.resolve(rect.w, ctx), rect.y + oy.resolve(rect.h, ctx));
    let (tx, ty) = translate.unwrap_or_default();
    [x + tx, y + ty, x, y]
}

/// The transform box `node` is drawn through: [`element_transform`], or while its transform transitions, at
/// least the host's translate (the transition's value takes the place of the transform, see [`animated`]).
pub(crate) fn drawn_transform(
    style: &ComputedStyle,
    rect: Rect,
    ctx: &LengthCtx,
    media: &Media,
    node: NodeId,
) -> Option<vector::Transform> {
    let translate = media.translate(node, rect.w, rect.h);
    element_transform(style, rect, ctx, translate).or_else(|| {
        media.moves(node).then(|| {
            let (x, y) = translate.unwrap_or_default();
            [1.0, 0.0, 0.0, 1.0, x, y]
        })
    })
}

/// [`element_transform`] as it's drawn at the media's time: a running transition's value in place of the
/// transform. `rect` is the box in the page.
pub fn transform_now(
    style: &ComputedStyle,
    rect: Rect,
    ctx: &LengthCtx,
    media: &Media,
    node: NodeId,
) -> Option<vector::Transform> {
    let translate = media.translate(node, rect.w, rect.h);
    match media.track(node, Animatable::Transform) {
        Some(k) => Track {
            pivot: transform_pivot(style, rect, ctx, translate),
            ..media.tracks[k].clone()
        }
        .transform_at(media.time),
        None => element_transform(style, rect, ctx, translate),
    }
}
