//! Recoloring a box in place: when only its colors changed, its fills and borders take them as they are.

use super::*;

/// The colors a recolored box's fill or border takes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DecorColor {
    /// A solid `Fill`'s.
    Fill(Color),
    /// A `Border`'s, per side.
    Border([Rgba8; 4]),
}

impl Builder<'_> {
    /// Box `b`, painted as `bc` and restyled in nothing but its colors with its layout as it was, takes its new
    /// colors into the fills and borders of its decor and outline, each pushed to `out` with the command it goes
    /// to. Returns false, pushing nothing, for one that draws anything else (a shadow, an image, a drawing in its
    /// content box, an effect, or under a transform, a clip path, a mask, a filter or a scroll, or moved, by a
    /// transition or a translate, which may give it a transform), or whose
    /// commands aren't the ones its colors draw now (a ring that went transparent): that one is patched whole.
    pub(crate) fn recolor_box(
        &self,
        list: &DisplayList,
        bc: &BoxCmds,
        b: &BoxLayout,
        style: &ComputedStyle,
        out: &mut Vec<(usize, DecorColor)>,
    ) -> bool {
        if !style.box_shadow.is_empty()
            || style.background_image.is_some()
            || style.border_image.is_some()
            || !style.backdrop_filter.is_empty()
            || !style.filter.is_empty()
            || style.effect.is_some()
            || !matches!(style.mask, MaskValue::None)
            || bc.transform().is_some()
            || (!self.media.translate.is_empty() && self.media.translate.contains_key(&b.node))
            || self.media.moves(b.node)
            || bc.clip_path().is_some()
            || bc.mask().is_some()
            || bc.filter().is_some()
            || bc.scroll().is_some()
            || bc.bars().is_some()
            || bc.by_kind()
            || bc.content().len() != 0
            || (!self.media.playing.is_empty() && self.media.playing.contains_key(&b.node))
            || (!self.media.images.is_empty() && self.media.images.contains_key(&b.node))
        {
            return false;
        }
        let mark = out.len();
        let visible = style.visibility == Visibility::Visible;
        let mut decor = list.cmds[bc.decor.range()].iter().enumerate();
        if visible && !self.bare(b, style) {
            if let Some(bg) = self.bg_fill(b.node, style) {
                match decor.next() {
                    // Filled where it was: inside the border, or out to it, as its colors have it now.
                    Some((
                        k,
                        Cmd::Fill {
                            shape,
                            paint: Paint::Solid(_),
                        },
                    )) if (shape.rect.w < b.rect.w) == self.ring_hides_fill(b.node, style, b.border) => {
                        out.push((bc.decor.start as usize + k, DecorColor::Fill(bg)));
                    }
                    _ => return give_up(out, mark),
                }
            }
            if b.border.iter().any(|&w| w > 0.0) {
                let (colors, always) = self.border_colors(b.node, style);
                if !take_rings(
                    &mut decor,
                    bc.decor.start as usize,
                    rings(b.border, colors, style.border_style, always),
                    out,
                ) {
                    return give_up(out, mark);
                }
            }
        }
        if decor.next().is_some() {
            return give_up(out, mark);
        }
        let mut outline = list.cmds[bc.outline.range()].iter().enumerate();
        if visible
            && style.outline_style != BorderStyle::None
            && let Some((width, color)) = Self::outline_ring(style, &self.ctx(style))
        {
            let ring = rings([width; 4], [color; 4], [style.outline_style; 4], false);
            if !take_rings(&mut outline, bc.outline.start as usize, ring, out) {
                return give_up(out, mark);
            }
        }
        if outline.next().is_some() {
            return give_up(out, mark);
        }
        true
    }
}

/// Takes the next border commands of `cmds` (at `start` in the list) for the rings that show, pushing each with
/// its new colors to `out`: false if one isn't there.
fn take_rings<'a>(
    cmds: &mut impl Iterator<Item = (usize, &'a Cmd)>,
    start: usize,
    rings: [Option<([f32; 4], [Color; 4])>; 2],
    out: &mut Vec<(usize, DecorColor)>,
) -> bool {
    for (_, colors) in rings.into_iter().flatten() {
        match cmds.next() {
            Some((k, Cmd::Border { .. })) => out.push((start + k, DecorColor::Border(Rgba8::pack4(colors)))),
            _ => return false,
        }
    }
    true
}

/// Takes back what a box pushed from `mark` on, and says it can't be recolored in place.
fn give_up(out: &mut Vec<(usize, DecorColor)>, mark: usize) -> bool {
    out.truncate(mark);
    false
}

/// Writes the colors of `recolored` into their commands, pushing each one that changed to `changed`.
pub(crate) fn write_decor_colors(cmds: &mut [Cmd], recolored: &[(usize, DecorColor)], changed: &mut Vec<Range<usize>>) {
    for &(at, color) in recolored {
        let now = match (&mut cmds[at], color) {
            (
                Cmd::Fill {
                    paint: Paint::Solid(c), ..
                },
                DecorColor::Fill(color),
            ) => std::mem::replace(c, color) != color,
            (Cmd::Border { colors, .. }, DecorColor::Border(color)) => std::mem::replace(colors, color) != color,
            _ => unreachable!("a recolored command is a solid fill or a border"),
        };
        if now {
            changed.push(at..at + 1);
        }
    }
}
