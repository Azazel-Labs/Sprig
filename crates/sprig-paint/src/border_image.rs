//! Drawing a `border-image`: its image cut in nine, the corners drawn in the corners of the border image area,
//! the sides along its sides and the middle (with `fill`) inside, as CSS Backgrounds draws it.

use super::*;
use sprig_style::border_image::{BorderImage, ImageRepeat, ImageWidth, Outset, Slice};

/// The most tiles a `space` side is drawn with, one command each; past it, the side repeats instead.
const MAX_SPACED: f32 = 64.0;
/// How near a tile's side is to its piece's to be taken as on it.
const ON: f32 = 1e-3;

/// One piece of a border image: the part of its image (x, y, width, height in the sprite's pixels), where it's
/// drawn, and the sides of that (top, right, bottom, left) another piece meets edge to edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    pub part: [u32; 4],
    pub tile: Tile,
    pub shape: Rect,
    pub joins: [bool; 4],
}

/// An element's `image-tint` as an image command's tint: white for none.
pub(crate) fn tint(style: &ComputedStyle) -> [u8; 4] {
    match style.image_tint {
        Some(c) => Rgba8::pack(c.resolve(style.color)).0.to_le_bytes(),
        None => [255; 4],
    }
}

/// How far a border image reaches past `border_box` on each side (top, right, bottom, left), its border widths
/// `border`.
pub(crate) fn outsets(bi: &BorderImage, border: [f32; 4], ctx: &LengthCtx) -> [f32; 4] {
    map4([0, 1, 2, 3], |k| match bi.outset[k] {
        Outset::Number(n) => n * border[k],
        Outset::Length(l) => px(l, ctx),
    })
    .map(|v| v.max(0.0))
}

/// The pieces a border image draws around `border_box` from an image `size` big, `border` its border widths, each
/// given to `emit`.
pub(crate) fn pieces(
    bi: &BorderImage,
    size: (u32, u32),
    border_box: Rect,
    border: [f32; 4],
    ctx: &LengthCtx,
    mut emit: impl FnMut(Piece),
) {
    let o = outsets(bi, border, ctx);
    let area = Rect::new(
        border_box.x - o[3],
        border_box.y - o[0],
        border_box.w + o[1] + o[3],
        border_box.h + o[0] + o[2],
    );
    let (iw, ih) = (size.0 as f32, size.1 as f32);
    // The cuts, in the image's pixels: a side's past the image is all of it.
    let cut = map4([0, 1, 2, 3], |k| {
        let len = if k % 2 == 0 { ih } else { iw };
        let v = match bi.slice[k] {
            Slice::Number(n) => n,
            Slice::Percent(p) => p * len / 100.0,
        };
        v.clamp(0.0, len).round()
    });
    let mut width = map4([0, 1, 2, 3], |k| match bi.width[k] {
        ImageWidth::Number(n) => n * border[k],
        ImageWidth::Length(l) => l.resolve(if k % 2 == 0 { area.h } else { area.w }, ctx),
        ImageWidth::Auto => cut[k],
    })
    .map(|v| v.max(0.0));
    // Sides too wide for the area are all narrowed by the same factor.
    let f = (area.w / (width[1] + width[3])).min(area.h / (width[0] + width[2]));
    if f < 1.0 {
        width = width.map(|v| v * f);
    }
    let [ct, cr, cb, cl] = cut;
    let [wt, wr, wb, wl] = width;
    // The image's columns and rows (start, length), and the area's.
    let src_x = [(0.0, cl), (cl, iw - cl - cr), (iw - cr, cr)];
    let src_y = [(0.0, ct), (ct, ih - ct - cb), (ih - cb, cb)];
    let dst_x = [(area.x, wl), (area.x + wl, area.w - wl - wr), (area.right() - wr, wr)];
    let dst_y = [(area.y, wt), (area.y + wt, area.h - wt - wb), (area.bottom() - wb, wb)];
    // How much a side scales its slice: by its width over its cut.
    let scale = |w: f32, c: f32| (c > 0.0 && w > 0.0).then_some(w / c);
    // The middle column (top and bottom pieces and the middle) scales across as the top does (or the bottom),
    // the middle row down as the left side does (or the right).
    let across = scale(wt, ct).or(scale(wb, cb));
    let down = scale(wl, cl).or(scale(wr, cr));
    // Corners and the side columns and rows stretch; the middle ones follow `repeat`, their tiles scaled.
    let xs: [Axis; 3] = std::array::from_fn(|col| {
        let ((dx, dw), sw) = (dst_x[col], src_x[col].1);
        match col {
            1 => Axis::new(bi.repeat[0], dx, dw, across.map_or(sw, |s| sw * s)),
            _ => Axis::stretch(dx, dw),
        }
    });
    let ys: [Axis; 3] = std::array::from_fn(|row| {
        let ((dy, dh), sh) = (dst_y[row], src_y[row].1);
        match row {
            1 => Axis::new(bi.repeat[1], dy, dh, down.map_or(sh, |s| sh * s)),
            _ => Axis::stretch(dy, dh),
        }
    });
    let drawn = |row: usize, col: usize| {
        let (sw, sh, dw, dh) = (src_x[col].1, src_y[row].1, dst_x[col].1, dst_y[row].1);
        !(row == 1 && col == 1 && !bi.fill) && sw > 0.0 && sh > 0.0 && dw > 0.0 && dh > 0.0
    };
    // Whether a piece's tiles reach its start and its end, along an axis: not when `space` leaves gaps there.
    let reach = |a: &Axis, (d, len): (f32, f32)| {
        let end = a.start + (a.count.max(1) - 1) as f32 * a.step + a.len;
        (
            a.repeat || (a.start - d).abs() < ON,
            a.repeat || (end - (d + len)).abs() < ON,
        )
    };
    for (row, &(sy, sh)) in src_y.iter().enumerate() {
        for (col, &(sx, sw)) in src_x.iter().enumerate() {
            if !drawn(row, col) {
                continue;
            }
            let ((dx, dw), (dy, dh)) = (dst_x[col], dst_y[row]);
            let part = [sx as u32, sy as u32, sw as u32, sh as u32];
            let (x, y) = (xs[col], ys[row]);
            // The sides a neighbor's tiles meet: where this piece's tile is at its edge, and the neighbor's
            // reach back to it.
            let meets = [
                row > 0 && drawn(row - 1, col) && reach(&ys[row - 1], dst_y[row - 1]).1,
                col < 2 && drawn(row, col + 1) && reach(&xs[col + 1], dst_x[col + 1]).0,
                row < 2 && drawn(row + 1, col) && reach(&ys[row + 1], dst_y[row + 1]).0,
                col > 0 && drawn(row, col - 1) && reach(&xs[col - 1], dst_x[col - 1]).1,
            ];
            for i in 0..x.count {
                for j in 0..y.count {
                    let (tx, ty) = (x.start + i as f32 * x.step, y.start + j as f32 * y.step);
                    // On an axis that repeats, the tile fills the piece; on one that doesn't, it shows only itself.
                    let (sx, sw) = if x.repeat { (dx, dw) } else { (tx, x.len) };
                    let (sy, sh) = if y.repeat { (dy, dh) } else { (ty, y.len) };
                    let joins = [
                        meets[0] && (sy - dy).abs() < ON,
                        meets[1] && (sx + sw - (dx + dw)).abs() < ON,
                        meets[2] && (sy + sh - (dy + dh)).abs() < ON,
                        meets[3] && (sx - dx).abs() < ON,
                    ];
                    emit(Piece {
                        part,
                        tile: Tile {
                            origin: [tx, ty],
                            size: [x.len, y.len],
                            repeat: [x.repeat, y.repeat],
                        },
                        shape: Rect::new(sx, sy, sw, sh),
                        joins,
                    });
                }
            }
        }
    }
}

/// The tiles along one axis of a piece: `count` of them, `len` long, the first at `start` and each `step` past
/// the one before; or one that repeats.
#[derive(Clone, Copy, Debug)]
struct Axis {
    start: f32,
    len: f32,
    step: f32,
    count: u32,
    repeat: bool,
}

impl Axis {
    fn stretch(start: f32, len: f32) -> Axis {
        Axis {
            start,
            len,
            step: 0.0,
            count: 1,
            repeat: false,
        }
    }

    /// A piece starting at `start`, `len` long, with tiles `tile` long.
    fn new(repeat: ImageRepeat, start: f32, len: f32, tile: f32) -> Axis {
        // Out from the middle.
        let repeated = Axis {
            start: start + (len - tile) / 2.0,
            len: tile,
            step: 0.0,
            count: 1,
            repeat: true,
        };
        match repeat {
            _ if tile.is_nan() || tile <= 0.0 => Axis::stretch(start, len),
            ImageRepeat::Stretch => Axis::stretch(start, len),
            ImageRepeat::Repeat => repeated,
            ImageRepeat::Round => {
                let n = (len / tile).round().max(1.0);
                Axis {
                    start,
                    len: len / n,
                    ..repeated
                }
            }
            ImageRepeat::Space => {
                let n = (len / tile).floor();
                if n > MAX_SPACED {
                    return repeated;
                }
                let gap = (len - n * tile) / (n + 1.0);
                Axis {
                    start: start + gap,
                    len: tile,
                    step: tile + gap,
                    count: n as u32,
                    repeat: false,
                }
            }
        }
    }
}

impl Builder<'_> {
    /// An element's border image around `border_box`, if it has one whose image is loaded: `true` when it's drawn
    /// (and its border isn't).
    pub(crate) fn border_image(
        &mut self,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        border_box: Rect,
        border: [f32; 4],
    ) -> bool {
        let Some(bi) = style.border_image.as_deref().filter(|b| b.shows()) else {
            return false;
        };
        let Some(sprite) = bi.url().and_then(|u| self.media.sprite(u)) else {
            return false;
        };
        let (tint, smooth) = (tint(style), style.image_rendering == ImageRendering::Auto);
        let cmds = &mut self.cmds;
        pieces(bi, sprite.size(), border_box, border, ctx, |p| {
            if let Some(part) = sprite.part(p.part) {
                cmds.push(Cmd::Image {
                    image: part.image,
                    region: part.region,
                    tint,
                    tile: p.tile,
                    shape: RRect::new(p.shape, [0.0; 4]),
                    smooth,
                    joins: p.joins,
                });
            }
        });
        true
    }
}
