//! Children against their parent's border: a progress bar's fill inside its track, a slider's.
//!
//! Each shape is antialiased by itself, so where a child's opaque fill meets its parent's opaque border edge to
//! edge, the two cover the pixels along the seam only partly between them, and the parent's background shows
//! through there, a light line on a turned card. Under such a border (see [`Builder::ring_hides_fill`]), the
//! parent lays the border's color under the edges of each child that touches it, in the band from a pixel inside
//! the padding edge to a pixel under the border: the child's soft edge pixels then mix with the border alone.
//! It's drawn in the parent's decor, before its clip, so a child its overflow cuts gets it too.

use super::*;
use sprig_style::computed::Position;

impl Builder<'_> {
    /// Under box `b`'s border, the border's color under the edges of the children that touch it (see the module).
    /// Returns whether its border is one that does this, children or not: a patch of one of its children patches
    /// it too.
    pub(crate) fn seam_underlays(&mut self, b: &BoxLayout, style: &ComputedStyle, shape: RRect) -> bool {
        let (colors, _) = self.border_colors(b.node, style);
        if style.border_image.is_some()
            || scrolls(style)
            || colors.iter().any(|c| *c != colors[0])
            || !self.ring_hides_fill(b.node, style, b.border)
        {
            return false;
        }
        let pad = shape.inset(b.border);
        let clips = style.clips();
        let hole = pad.outset(-1.0);
        let bound = shape.outset(-1.0);
        let layout = self.layout;
        for &item in layout.children(b) {
            let Item::Box(c) = item else { continue };
            let child = &layout.boxes[c];
            if self.tree.get(child.node).and_then(|n| n.parent()) != Some(b.node) {
                continue;
            }
            let Some(cs) = self.styles.get(child.node) else {
                continue;
            };
            if !self.opaque_box(child, cs) {
                continue;
            }
            let ctx = self.ctx(cs);
            let rect = self.local(child).rect;
            let Some(under) = underlay(RRect::new(rect, radii(cs, rect, &ctx)), pad, bound, clips) else {
                continue;
            };
            self.cmds.push(Cmd::Shadow {
                shape: under,
                color: colors[0],
                sigma: 0.0,
                clip_out: hole,
            });
        }
        true
    }

    /// Whether box `b`, styled `style`, covers its whole border box with paint that hides what's under it, drawn
    /// where it's laid out: an opaque background color or gradient, or a border that hides its background, with
    /// nothing that moves it, fades it or draws it elsewhere, and nothing running that may.
    fn opaque_box(&self, b: &BoxLayout, style: &ComputedStyle) -> bool {
        if style.visibility != Visibility::Visible
            || style.opacity < 1.0
            || !style.filter.is_empty()
            || style.effect.is_some()
            || !matches!(style.clip_path, ClipPathValue::None)
            || !matches!(style.mask, MaskValue::None)
            || style.position == Position::Fixed
            || !style.transform.is_empty()
            || self.media.animates(b.node)
            || self.media.translated(b.node)
            || self.propagated == Some(b.node)
        {
            return false;
        }
        let current = style.color;
        if style.background_color.resolve(current).a >= 1.0 || self.ring_hides_fill(b.node, style, b.border) {
            return true;
        }
        // A gradient over the whole box, every color of it opaque.
        let Some(layers) = &style.background_image else {
            return false;
        };
        let ctx = self.ctx(style);
        let area = b.padding_box();
        layers.iter().enumerate().any(|(k, layer)| match layer {
            BgImage::Gradient(g) => {
                g.stops.iter().all(|s| s.color.resolve(current).a >= 1.0)
                    && layer_tile(style, k, area, &ctx, None)
                        .is_some_and(|(rect, repeat)| rect == area || repeat == [true; 2])
            }
            BgImage::Url(_) => false,
        })
    }
}

/// The underlay under child `child` (its border box) of a box whose padding box is `pad`, if the child touches
/// the padding edge: the child, a pixel bigger on the sides it touches (and, when the box clips its overflow,
/// those it passes), held a pixel out from the padding box and its corners rounded enough to stay inside `bound`
/// (the border box a pixel in, so it never shows outside the border).
fn underlay(child: RRect, pad: RRect, bound: RRect, clips: bool) -> Option<RRect> {
    const ON: f32 = 1e-3;
    let c = child.rect;
    let p = pad.rect;
    // Sides top, right, bottom, left: the child's edge against the padding edge, outward positive.
    let past = [p.y - c.y, c.right() - p.right(), c.bottom() - p.bottom(), p.x - c.x];
    let touch = past.map(|d| d.abs() < ON || (clips && d > 0.0));
    if !touch.iter().any(|&t| t) {
        return None;
    }
    let grow = touch.map(|t| if t { 1.0 } else { 0.0 });
    let x0 = (c.x - grow[3]).max(p.x - 1.0);
    let y0 = (c.y - grow[0]).max(p.y - 1.0);
    let x1 = (c.right() + grow[1]).min(p.right() + 1.0);
    let y1 = (c.bottom() + grow[2]).min(p.bottom() + 1.0);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let b = bound.rect;
    // Corners top-left, top-right, bottom-right, bottom-left: the sides each is between, and how far it is in
    // from the bound's corner across and down.
    let sides = [(3, 0), (1, 0), (1, 2), (3, 2)];
    let inward = [
        (x0 - b.x, y0 - b.y),
        (b.right() - x1, y0 - b.y),
        (b.right() - x1, b.bottom() - y1),
        (x0 - b.x, b.bottom() - y1),
    ];
    let radii = std::array::from_fn(|k| {
        let (a, s) = sides[k];
        let own = child.radii[k];
        let own = if own > 0.0 && (touch[a] || touch[s]) {
            own + 1.0
        } else {
            own
        };
        // A corner at (dx, dy) in from the bound's, rounded by r, is inside the bound's corner, rounded by R,
        // when R - r <= dx + dy + sqrt(2 dx dy).
        let (dx, dy) = (inward[k].0.max(0.0), inward[k].1.max(0.0));
        own.max(bound.radii[k] - (dx + dy + (2.0 * dx * dy).sqrt())).max(0.0)
    });
    Some(RRect::new(Rect::new(x0, y0, x1 - x0, y1 - y0), radii))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track 3px thick around a padding box rounded by 7: the border box is rounded by 10, a pixel in by 9.
    fn track() -> (RRect, RRect) {
        let shape = RRect::new(Rect::new(0.0, 0.0, 106.0, 26.0), [10.0; 4]);
        (shape.inset([3.0; 4]), shape.outset(-1.0))
    }

    #[test]
    fn a_fill_on_the_left_grows_on_the_sides_it_touches() {
        let (pad, bound) = track();
        let fill = RRect::new(Rect::new(3.0, 3.0, 52.0, 20.0), [7.0, 0.0, 0.0, 7.0]);
        let u = underlay(fill, pad, bound, false).unwrap();
        assert_eq!(u.rect, Rect::new(2.0, 2.0, 53.0, 22.0));
        assert_eq!(u.radii, [8.0, 0.0, 0.0, 8.0]);
    }

    #[test]
    fn a_square_child_in_a_rounded_box_rounds_to_stay_inside_its_border() {
        let (pad, bound) = track();
        let fill = RRect::new(Rect::new(3.0, 3.0, 52.0, 20.0), [0.0; 4]);
        let u = underlay(fill, pad, bound, false).unwrap();
        let r = 9.0 - (2.0 + 2.0f32.sqrt());
        assert_eq!(u.radii, [r, 0.0, 0.0, r]);
    }

    #[test]
    fn a_child_inside_gets_none() {
        let (pad, bound) = track();
        let fill = RRect::new(Rect::new(10.0, 8.0, 20.0, 5.0), [0.0; 4]);
        assert_eq!(underlay(fill, pad, bound, false), None);
    }

    #[test]
    fn a_child_cut_by_the_overflow_is_held_a_pixel_out() {
        let (pad, bound) = track();
        let fill = RRect::new(Rect::new(-10.0, 3.0, 40.0, 30.0), [0.0; 4]);
        let free = underlay(fill, pad, bound, false).unwrap();
        let cut = underlay(fill, pad, bound, true).unwrap();
        assert_eq!(free.rect, Rect::new(2.0, 2.0, 28.0, 22.0));
        assert_eq!(cut.rect, free.rect);
        // Its corner at the box's is rounded however it got there.
        assert_eq!(free.radii[0], cut.radii[0]);
        assert!(cut.radii[3] > 0.0 && free.radii[3] > 0.0);
    }
}
