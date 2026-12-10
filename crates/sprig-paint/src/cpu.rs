//! The CPU reference renderer: draws a [`DisplayList`] into an RGBA8 image.
//!
//! Pixels are premultiplied sRGB in `f32` and blend source-over in sRGB, as browsers do. Rounded rectangles
//! get analytic coverage from a signed distance; plain rectangles get exact area coverage. Box shadows use
//! Evan Wallace's closed-form gaussian for rounded boxes. Glyph outlines are filled with a signed-area
//! accumulation rasterizer and cached per glyph, size and quarter-pixel offset.
mod coverage;
mod filter;
mod masks;
mod raster;

pub use coverage::*;
pub use masks::*;
pub use raster::*;

use sprig_hash::FastMap;

use sprig_style::values::Color;
use sprig_text::{
    FIELD_EM, FontId, GlyphField, GlyphSource, OutlineSegment, draws_from_fields, field_coverage, glyph_field,
};
use std::ops::Range;

use crate::vector::{self, FillRule, Path, PathStyle, Polylines, Transform, flatten, max_scale, signed_area, stroke};
use crate::{Brush, ClipPath, Cmd, Dash, DisplayList, GlyphPos, NodeId, Paint, PathGradient, RRect, Rgba8, Stop, Tile};

/// An image in straight-alpha RGBA8, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    /// The image over `backdrop`: what a page that's see-through ([`DisplayList::canvas`]) looks like on it.
    pub fn over(&mut self, backdrop: Color) {
        for p in self.pixels.as_chunks_mut::<4>().0 {
            let c = |k: usize| f32::from(p[k]) / 255.0;
            let o = over(Color::rgba(c(0), c(1), c(2), c(3)), backdrop);
            let a = o.a.clamp(0.0, 1.0);
            p.copy_from_slice(&[to8(o.r), to8(o.g), to8(o.b), to8(a)]);
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
}

/// A `canvas`, as [`render_with`] asks the host to fill it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostSlot {
    pub node: NodeId,
    /// The canvas's content box, in the list's pixels.
    pub shape: RRect,
    /// The whole pixels the host's image covers, inside the clips and the page: x, y, width, height.
    pub region: (u32, u32, u32, u32),
}

/// Renders a display list; its size is in device pixels (see [`DisplayList::scaled`]). Canvases show what's
/// under them.
pub fn render(list: &DisplayList, engine: &mut dyn GlyphSource) -> Image {
    render_with(list, engine, &mut |_| None)
}

/// Renders a display list as [`render`] does, asking `host` for each canvas's content: an image the size of
/// the slot's region, drawn over what's under the canvas and under what comes after it. A rectangular canvas's
/// image covers its region whole, as a GPU host's drawing fills its scissor; a rounded one, or one in a
/// rounded clip, is masked by its corners and clips, as the GPU renderer composites it.
pub fn render_with(
    list: &DisplayList,
    engine: &mut dyn GlyphSource,
    host: &mut dyn FnMut(&HostSlot) -> Option<Image>,
) -> Image {
    let (w, h) = list_size(list);
    let mut r = Raster {
        time: list.time,
        ..Raster::default()
    };
    r.start(w, h, list.canvas, Region::all(w, h));
    // A command a transition changes is drawn as it is at the list's time.
    let mut tied = list.animated.iter().peekable();
    for (i, cmd) in list.cmds.iter().enumerate() {
        let now;
        let cmd = match tied.next_if(|&&(c, _)| c as usize == i) {
            Some(&(_, k)) => {
                now = crate::animated(cmd, &list.tracks[k as usize], list.time);
                &now
            }
            None => cmd,
        };
        match cmd {
            Cmd::Host { node, shape } => r.host(*node, shape, host),
            _ => r.cmd(cmd, &list.glyphs, engine),
        }
    }
    r.finish();
    let mut image = Image {
        width: w as u32,
        height: h as u32,
        pixels: vec![0; w * h * 4],
    };
    r.store(&mut image, Region::all(w, h));
    image
}

/// `top` drawn over `under`, both straight.
fn over(top: Color, under: Color) -> Color {
    let a = top.a + under.a * (1.0 - top.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let mix = |t: f32, u: f32| (t * top.a + u * under.a * (1.0 - top.a)) / a;
    Color::rgba(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b), a)
}

/// A list's size in whole device pixels, at least one each way.
fn list_size(list: &DisplayList) -> (usize, usize) {
    (
        list.size.0.ceil().max(1.0) as usize,
        list.size.1.ceil().max(1.0) as usize,
    )
}

/// Draws display list after display list as [`render`] does, keeping what it drew: a list patched in place since
/// the last ([`crate::patch`]) is drawn again only where what changed was or is now, and the glyphs, path masks
/// and layer memory of one drawing are kept for the next. Each drawing is the same, pixel for pixel, as
/// [`render`]'s of the list.
#[derive(Default)]
pub struct Renderer {
    pub(crate) raster: Raster,
    image: Image,
    /// What the host's drawn under the page (see [`Renderer::set_backdrop`]); none is transparent.
    backdrop: Option<Color>,
    /// What the last list was drawn on (its canvas over the backdrop), and at what time.
    canvas: Option<Color>,
    time: f64,
    /// The pixels each of the last list's commands drew in, whatever the limit (none for what draws nothing, or
    /// only opens or closes).
    bounds: Vec<Option<Region>>,
    /// Which commands changed, for the drawing under way.
    changed: Vec<bool>,
    /// What's open while finding what changed: whether each open command changed (what it holds changes with it).
    open: Vec<bool>,
}

/// How many glyph and path masks a [`Renderer`] keeps from drawing to drawing before starting over.
const KEPT_MASKS: usize = 8192;

impl Renderer {
    pub fn new() -> Renderer {
        Renderer::default()
    }

    /// Draws each page over `backdrop`, which is transparent at first: where a page and its canvas
    /// ([`DisplayList::canvas`]) are see-through, what's drawn shows the backdrop. A browser's is white.
    pub fn set_backdrop(&mut self, backdrop: Color) {
        self.backdrop = Some(backdrop);
    }

    /// The last drawing.
    pub fn image(&self) -> &Image {
        &self.image
    }

    /// Draws `list`. `changed` is the commands that changed in place since the list drawn last, which had as many
    /// (a patch's ranges, empty when only the clock moved), or `None` when the list is new: it's drawn whole then,
    /// as it is when its size or canvas color changed.
    pub fn render(
        &mut self,
        list: &DisplayList,
        engine: &mut dyn GlyphSource,
        changed: Option<&[Range<usize>]>,
    ) -> &Image {
        let (w, h) = list_size(list);
        let base = over(list.canvas, self.backdrop.unwrap_or(Color::TRANSPARENT));
        let same = (self.image.width, self.image.height) == (w as u32, h as u32)
            && self.canvas == Some(base)
            && self.bounds.len() == list.cmds.len();
        let r = &mut self.raster;
        r.time = list.time;
        if r.glyphs.len() > KEPT_MASKS {
            r.glyphs.clear();
        }
        if r.paths.len() > KEPT_MASKS {
            r.paths.clear();
        }
        if r.fields.len() > KEPT_MASKS {
            r.fields.clear();
        }
        match changed.filter(|_| same) {
            None => {
                self.bounds.clear();
                self.bounds.resize(list.cmds.len(), None);
                r.start(w, h, base, Region::all(w, h));
                for_each_drawn(list, |i, cmd| {
                    if draws(cmd) {
                        r.touched.set(None);
                        r.cmd(cmd, &list.glyphs, engine);
                        self.bounds[i] = r.touched.get();
                    } else {
                        r.cmd(cmd, &list.glyphs, engine);
                    }
                });
                r.finish();
                self.image.width = w as u32;
                self.image.height = h as u32;
                self.image.pixels.clear();
                self.image.pixels.resize(w * h * 4, 0);
                r.store(&mut self.image, Region::all(w, h));
            }
            Some(ranges) => {
                self.changed.clear();
                self.changed.resize(list.cmds.len(), false);
                for range in ranges {
                    self.changed[range.clone()].fill(true);
                }
                // What a transition ties is drawn as at the list's time, and effects are drawn at it.
                if list.time != self.time {
                    for &(c, _) in &list.animated {
                        self.changed[c as usize] = true;
                    }
                    for (i, cmd) in list.cmds.iter().enumerate() {
                        if matches!(cmd, Cmd::Effect { .. }) {
                            self.changed[i] = true;
                        }
                    }
                }
                // Where what changed was and is now: what changed is drawn where nothing shows, to see where it
                // reaches. Only clips and transforms are opened, as only they move or cut what's drawn. What
                // changed inside filters reaches as far again as they do, and what's that far from where it
                // reaches shows there through them. A backdrop that reads where something changed under it
                // changes where it draws.
                r.start(w, h, base, Region::NONE);
                self.open.clear();
                let mut inside = 0;
                let mut dirty: Option<Region> = None;
                let (mut filters, mut spread, mut reach) = (Vec::new(), 0.0f32, 0.0f32);
                // With backdrops, which read what filters drew and filters read, all they reach adds up.
                let (mut backdrops, mut total) = (false, 0.0f32);
                for_each_drawn(list, |i, cmd| {
                    let changed = self.changed[i] || inside > 0;
                    match cmd {
                        Cmd::PushClip(_) | Cmd::PushClipPath(_) | Cmd::PushTransform(_) => {
                            r.cmd(cmd, &list.glyphs, engine);
                        }
                        Cmd::PopClip | Cmd::PopTransform => r.cmd(cmd, &list.glyphs, engine),
                        Cmd::PushFilter(steps) => {
                            let by = crate::filter_reach(steps) * r.xf().scale;
                            filters.push(by);
                            spread += by;
                            reach = reach.max(spread);
                            total += by;
                        }
                        Cmd::PopFilter => spread -= filters.pop().unwrap_or(0.0),
                        _ => {}
                    }
                    let grow = |b: Option<Region>| b.map(|b| if spread > 0.0 { b.grown(spread, w, h) } else { b });
                    if let Cmd::Backdrop { steps, .. } = cmd {
                        let by = crate::filter_reach(steps) * r.xf().scale;
                        (backdrops, total) = (true, total + spread + by);
                        if !changed
                            && let (Some(d), Some(b)) = (dirty, self.bounds[i])
                            && b.grown(by, w, h).meets(d)
                        {
                            dirty = Region::union(dirty, grow(Some(b)));
                        }
                    }
                    if opens(cmd) {
                        self.open.push(changed);
                        inside += usize::from(changed);
                    } else if closes(cmd) {
                        if self.open.pop() == Some(true) {
                            inside -= 1;
                        }
                    } else if changed && draws(cmd) {
                        dirty = Region::union(dirty, grow(self.bounds[i]));
                        r.touched.set(None);
                        r.cmd(cmd, &list.glyphs, engine);
                        self.bounds[i] = r.touched.get();
                        dirty = Region::union(dirty, grow(self.bounds[i]));
                    }
                });
                r.finish();
                if backdrops {
                    reach = reach.max(total);
                }
                // Then all that reaches there, drawn there (and as far around as filters reach, which they
                // read).
                if let Some(dirty) = dirty {
                    let around = if reach > 0.0 { dirty.grown(reach, w, h) } else { dirty };
                    r.start(w, h, base, around);
                    for_each_drawn(list, |i, cmd| {
                        if !draws(cmd) || self.bounds[i].is_some_and(|b| b.meets(around)) {
                            r.cmd(cmd, &list.glyphs, engine);
                        }
                    });
                    r.finish();
                    r.store(&mut self.image, dirty);
                }
            }
        }
        self.canvas = Some(base);
        self.time = list.time;
        &self.image
    }
}

/// Calls `f` with each of `list`'s commands, as it's drawn at the list's time.
fn for_each_drawn(list: &DisplayList, mut f: impl FnMut(usize, &Cmd)) {
    let mut tied = list.animated.iter().peekable();
    for (i, cmd) in list.cmds.iter().enumerate() {
        match tied.next_if(|&&(c, _)| c as usize == i) {
            Some(&(_, k)) => f(i, &crate::animated(cmd, &list.tracks[k as usize], list.time)),
            None => f(i, cmd),
        }
    }
}

/// Whether `cmd` draws, rather than opening or closing.
fn draws(cmd: &Cmd) -> bool {
    !opens(cmd) && !closes(cmd) && !matches!(cmd, Cmd::MaskContent)
}

fn opens(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::PushClip(_)
            | Cmd::PushClipPath(_)
            | Cmd::PushLayer { .. }
            | Cmd::PushOpacity { .. }
            | Cmd::PushMask { .. }
            | Cmd::PushFilter(_)
            | Cmd::PushTransform(_)
    )
}

fn closes(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::PopClip | Cmd::PopLayer | Cmd::PopOpacity | Cmd::PopMask | Cmd::PopFilter | Cmd::PopTransform
    )
}

fn to8(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

fn premul(c: Color) -> [f32; 4] {
    [c.r * c.a, c.g * c.a, c.b * c.a, c.a]
}

pub(crate) struct Layer {
    px: Vec<[f32; 4]>,
    opacity: f32,
    mask: LayerMask,
    /// A filter's, when it's one ([`Cmd::PushFilter`]).
    filter: Option<Box<filter::FilterLayer>>,
}

/// What a layer is to a mask ([`Cmd::PushMask`]).
pub(crate) enum LayerMask {
    None,
    /// The mask's own drawing.
    Source {
        luminance: bool,
        inverted: bool,
    },
    /// What the mask, drawn earlier, masks.
    Masked {
        px: Vec<[f32; 4]>,
        luminance: bool,
        inverted: bool,
    },
}

/// How much of what's masked a mask pixel `m` (premultiplied) shows. The luminance is CSS Masking's, of the
/// premultiplied color, so it's times the alpha.
pub fn mask_value(m: [f32; 4], luminance: bool, inverted: bool) -> f32 {
    let v = if luminance {
        0.2125 * m[0] + 0.7154 * m[1] + 0.0721 * m[2]
    } else {
        m[3]
    };
    let v = v.clamp(0.0, 1.0);
    if inverted { 1.0 - v } else { v }
}

/// A glyph's coverage, positioned relative to its origin: `cov` is `w` by `h`, row by row, and its top-left
/// pixel is at (`x`, `y`) from the snapped origin (see [`snap_glyph`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphMask {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub cov: Vec<f32>,
}

/// Where a glyph whose origin is at (`x`, `y`) is drawn: a whole-pixel origin and a quarter-pixel horizontal
/// offset (0 to 3) to rasterize it at. Every renderer snaps glyphs the same way, so their pixels agree.
#[inline]
pub fn snap_glyph(x: f32, y: f32) -> (f32, f32, u8) {
    let (sx, sub) = snap_glyph_x(x);
    (sx, snap_glyph_y(y), sub)
}

/// [`snap_glyph`] across: the whole-pixel x and the quarter-pixel offset.
#[inline]
pub fn snap_glyph_x(x: f32) -> (f32, u8) {
    // The nearest quarter pixel, counted in quarters: its whole pixels and the quarters past them. Scaling by 4
    // and adding a half are exact for any page coordinate (under 2^21).
    let quarters = floor_i32(x * 4.0 + 0.5);
    ((quarters >> 2) as f32, (quarters & 3) as u8)
}

/// [`snap_glyph`] down: the whole-pixel y, the nearest.
#[inline]
pub fn snap_glyph_y(y: f32) -> f32 {
    floor_px(y + 0.5)
}

/// `floor_px(x) as i32`, with one conversion rather than two.
#[inline]
fn floor_i32(x: f32) -> i32 {
    let t = x as i32;
    if t as f32 > x { t.saturating_sub(1) } else { t }
}

/// `x.floor()` for a page coordinate (well inside `i32`), by a truncating conversion: `floor` is a call into libm
/// where the CPU has no rounding instruction, and every glyph snaps. (Inline: [`snap_glyph`] is, into other crates.)
#[inline]
fn floor_px(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

/// Where the top-left corner of glyph `g`'s distance field goes, in a run from `origin` drawn from fields `k`
/// pixels a texel: at the glyph's own place, not snapped, as scaled text moves smoothly.
#[inline]
pub fn field_corner(origin: [f32; 2], g: &GlyphPos, field: &GlyphField, k: f32) -> [f32; 2] {
    [
        origin[0] + g.x + field.x as f32 * k,
        origin[1] + g.y + field.y as f32 * k,
    ]
}

/// [`snap_glyph`] for a glyph at (`x`, `y`) from a run's `origin`: the origin snaps to the nearest pixel, and the
/// glyph from there. Glyphs keep their spacing to a quarter pixel, and the same run anywhere draws the same
/// pixels, moved, so text that moves (a resize, an animation) doesn't shimmer.
#[inline]
pub fn snap_glyph_at(origin: [f32; 2], x: f32, y: f32) -> (f32, f32, u8) {
    let (sx, sy, sub) = snap_glyph(x, y);
    (sx + round_px(origin[0]), sy + round_px(origin[1]), sub)
}

/// [`f32::round`] (halves away from zero), the same for every input, in a few instructions rather than a math
/// library call (a CPU without SSE4.1 has no instruction to round with): text rounds its origin with it.
#[inline]
pub fn round_px(x: f32) -> f32 {
    // Past 2^23 every float is whole (and NaN and infinity round to themselves).
    if x.is_nan() || x.abs() >= 8_388_608.0 {
        return x;
    }
    // Truncated toward zero, then the fraction left, which is exact. The step away from zero is worked out
    // without a branch: text's origins fall anywhere in their pixel, so one would be guessed wrong half the time.
    let t = x as i32 as f32;
    let f = x - t;
    let step = f32::from(u8::from(f >= 0.5)) - f32::from(u8::from(f <= -0.5));
    // A negative fraction rounds to -0.
    (t + step).copysign(x)
}

#[cfg(test)]
mod tests;
