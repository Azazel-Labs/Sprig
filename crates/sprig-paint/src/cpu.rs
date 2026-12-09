//! The CPU reference renderer: draws a [`DisplayList`] into an RGBA8 image.
//!
//! Pixels are premultiplied sRGB in `f32` and blend source-over in sRGB, as browsers do. Rounded rectangles
//! get analytic coverage from a signed distance; plain rectangles get exact area coverage. Box shadows use
//! Evan Wallace's closed-form gaussian for rounded boxes. Glyph outlines are filled with a signed-area
//! accumulation rasterizer and cached per glyph, size and quarter-pixel offset.

use sprig_hash::FastMap;

use sprig_style::values::Color;
use sprig_text::{FontId, GlyphSource, OutlineSegment};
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
    raster: Raster,
    image: Image,
    /// What the last list was drawn on, and at what time.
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
        let same = (self.image.width, self.image.height) == (w as u32, h as u32)
            && self.canvas == Some(list.canvas)
            && self.bounds.len() == list.cmds.len();
        let r = &mut self.raster;
        r.time = list.time;
        if r.glyphs.len() > KEPT_MASKS {
            r.glyphs.clear();
        }
        if r.paths.len() > KEPT_MASKS {
            r.paths.clear();
        }
        match changed.filter(|_| same) {
            None => {
                self.bounds.clear();
                self.bounds.resize(list.cmds.len(), None);
                r.start(w, h, list.canvas, Region::all(w, h));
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
                // reaches. Only clips and transforms are opened, as only they move or cut what's drawn.
                r.start(w, h, list.canvas, Region::NONE);
                self.open.clear();
                let mut inside = 0;
                let mut dirty: Option<Region> = None;
                for_each_drawn(list, |i, cmd| {
                    let changed = self.changed[i] || inside > 0;
                    match cmd {
                        Cmd::PushClip(_) | Cmd::PushClipPath(_) | Cmd::PushTransform(_) => {
                            r.cmd(cmd, &list.glyphs, engine);
                        }
                        Cmd::PopClip | Cmd::PopTransform => r.cmd(cmd, &list.glyphs, engine),
                        _ => {}
                    }
                    if opens(cmd) {
                        self.open.push(changed);
                        inside += usize::from(changed);
                    } else if closes(cmd) {
                        if self.open.pop() == Some(true) {
                            inside -= 1;
                        }
                    } else if changed && draws(cmd) {
                        dirty = Region::union(dirty, self.bounds[i]);
                        r.touched.set(None);
                        r.cmd(cmd, &list.glyphs, engine);
                        self.bounds[i] = r.touched.get();
                        dirty = Region::union(dirty, self.bounds[i]);
                    }
                });
                r.finish();
                // Then all that reaches there, drawn there.
                if let Some(dirty) = dirty {
                    r.start(w, h, list.canvas, dirty);
                    for_each_drawn(list, |i, cmd| {
                        if !draws(cmd) || self.bounds[i].is_some_and(|b| b.meets(dirty)) {
                            r.cmd(cmd, &list.glyphs, engine);
                        }
                    });
                    r.finish();
                    r.store(&mut self.image, dirty);
                }
            }
        }
        self.canvas = Some(list.canvas);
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
            | Cmd::PushTransform(_)
    )
}

fn closes(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::PopClip | Cmd::PopLayer | Cmd::PopOpacity | Cmd::PopMask | Cmd::PopTransform
    )
}

fn to8(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

fn premul(c: Color) -> [f32; 4] {
    [c.r * c.a, c.g * c.a, c.b * c.a, c.a]
}

struct Layer {
    px: Vec<[f32; 4]>,
    opacity: f32,
    mask: LayerMask,
}

/// What a layer is to a mask ([`Cmd::PushMask`]).
enum LayerMask {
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

/// A transform as the rasterizers apply it: from local coordinates to device pixels and back, and how much it
/// scales distances (the square root of its determinant's size; 0 when it flattens everything).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub fwd: Transform,
    pub inv: Transform,
    pub scale: f32,
}

impl Xf {
    pub const IDENTITY: Xf = Xf {
        fwd: vector::IDENTITY,
        inv: vector::IDENTITY,
        scale: 1.0,
    };

    pub fn new(fwd: Transform) -> Xf {
        match vector::invert(&fwd) {
            Some(inv) => Xf {
                fwd,
                inv,
                scale: (fwd[0] * fwd[3] - fwd[1] * fwd[2]).abs().sqrt(),
            },
            None => Xf {
                fwd,
                inv: [0.0; 6],
                scale: 0.0,
            },
        }
    }

    /// Whether it only moves things: coverage is then exact, as without one.
    #[inline]
    pub fn moves_only(&self) -> bool {
        vector::is_translation(&self.fwd)
    }

    /// Whether it moves by whole pixels only: masks then land on pixels exactly.
    #[inline]
    pub fn whole_pixels(&self) -> bool {
        self.moves_only() && self.fwd[4].fract() == 0.0 && self.fwd[5].fract() == 0.0
    }

    /// The device pixels the local rectangle `x0, y0, x1, y1` may touch: x0, y0, x1, y1. A transform that turns or
    /// stretches grows them by a pixel, for the edges' antialiasing and masks' filtering.
    #[inline]
    pub fn device_bounds(&self, r: [f32; 4]) -> [f32; 4] {
        if self.moves_only() {
            let [_, _, _, _, e, f] = self.fwd;
            return [r[0] + e, r[1] + f, r[2] + e, r[3] + f];
        }
        let b = vector::bounds(&self.fwd, r);
        [b[0] - 1.0, b[1] - 1.0, b[2] + 1.0, b[3] + 1.0]
    }
}

/// A clip as pushed: its shape in its transform's coordinates, and the device bounds of it and the clips around it.
#[derive(Clone, Debug)]
struct Clip {
    shape: ClipShape,
    xf: Xf,
    bounds: [f32; 4],
}

#[derive(Clone, Debug)]
enum ClipShape {
    Rect(RRect),
    /// A clip path's mask, its top-left texel at `at`, and its key in the path cache it goes back to.
    Mask {
        mask: GlyphMask,
        at: [f32; 2],
        key: vector::MaskKey,
    },
}

impl ClipShape {
    /// Whether it's a plain rectangle.
    fn is_rect(&self) -> bool {
        matches!(self, ClipShape::Rect(r) if r.is_rect())
    }
}

#[derive(Default)]
struct Raster {
    w: usize,
    h: usize,
    layers: Vec<Layer>,
    clips: Vec<Clip>,
    /// The transforms open, outermost first; the page's identity is always at the bottom.
    xfs: Vec<Xf>,
    glyphs: FastMap<(FontId, u32, u32, u8, u32, u32), GlyphMask>,
    paths: FastMap<vector::MaskKey, GlyphMask>,
    /// The pixels drawing may change: all of them, but for drawing part of a page again.
    limit: Region,
    /// The pixels what's drawn reaches, inside the page and the clips, whatever the limit: set as it's drawn.
    touched: std::cell::Cell<Option<Region>>,
    /// Layers' memory, to open more in.
    spare: Vec<Vec<[f32; 4]>>,
    /// What the alpha of what's drawn is multiplied by: the `PushOpacity`s open (a mask's source starts again
    /// from 1).
    alpha: f32,
    /// What it was outside each `PushOpacity` and mask source open, innermost last.
    alphas: Vec<f32>,
    /// The list's time, which effects are drawn at.
    time: f64,
    /// What an effect's frame is built in, kept for the next.
    fx: sprig_fx::Fx,
}

/// An integer pixel region: x0..x1, y0..y1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Region {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Region {
    const NONE: Region = Region {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    fn all(w: usize, h: usize) -> Region {
        Region {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }

    fn union(a: Option<Region>, b: Option<Region>) -> Option<Region> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Region {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            }),
            (a, None) => a,
            (None, b) => b,
        }
    }

    fn meets(self, o: Region) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
}

impl Raster {
    /// Starts drawing a `w` by `h` page within `limit`, which starts as `canvas` there; what was drawn outside it
    /// is kept, when the page is the size it was.
    fn start(&mut self, w: usize, h: usize, canvas: Color, limit: Region) {
        while self.layers.len() > 1 {
            let top = self.layers.pop().expect("layer");
            self.keep(top);
        }
        if self.layers.is_empty() {
            self.layers.push(Layer {
                px: Vec::new(),
                opacity: 1.0,
                mask: LayerMask::None,
            });
        }
        let c = premul(canvas);
        let base = &mut self.layers[0].px;
        if (self.w, self.h) != (w, h) || base.len() != w * h {
            base.clear();
            base.resize(w * h, c);
            self.spare.clear();
        } else {
            for y in limit.y0..limit.y1 {
                base[y * w + limit.x0..y * w + limit.x1].fill(c);
            }
        }
        (self.w, self.h, self.limit) = (w, h, limit);
        self.clips.clear();
        self.xfs.clear();
        self.xfs.push(Xf::IDENTITY);
        self.alpha = 1.0;
        self.alphas.clear();
    }

    /// Closes what's left open.
    fn finish(&mut self) {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        while let Some(clip) = self.clips.pop() {
            if let ClipShape::Mask { mask, key, .. } = clip.shape {
                self.paths.insert(key, mask);
            }
        }
    }

    /// Writes the drawing's pixels in `region` into `image`, which is the page's size, straight.
    fn store(&self, image: &mut Image, region: Region) {
        let px = &self.layers[0].px;
        for y in region.y0..region.y1 {
            let row = y * self.w;
            for x in region.x0..region.x1 {
                let p = px[row + x];
                let a = p[3].clamp(0.0, 1.0);
                let un = |c: f32| if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
                let i = (row + x) * 4;
                image.pixels[i..i + 4].copy_from_slice(&[to8(un(p[0])), to8(un(p[1])), to8(un(p[2])), to8(a)]);
            }
        }
    }

    /// A clear layer's pixels, clear within the limit (nothing draws outside it).
    fn new_layer(&mut self) -> Vec<[f32; 4]> {
        let (w, l) = (self.w, self.limit);
        match self.spare.pop() {
            Some(mut px) if px.len() == w * self.h => {
                for y in l.y0..l.y1 {
                    px[y * w + l.x0..y * w + l.x1].fill([0.0; 4]);
                }
                px
            }
            _ => vec![[0.0; 4]; w * self.h],
        }
    }

    /// Keeps a closed layer's memory for the next.
    fn keep(&mut self, layer: Layer) {
        self.spare.push(layer.px);
        if let LayerMask::Masked { px, .. } = layer.mask {
            self.spare.push(px);
        }
    }

    fn xf(&self) -> Xf {
        *self.xfs.last().expect("page transform")
    }

    /// Draws `cmd`, of a list whose glyphs are `glyphs`.
    fn cmd(&mut self, cmd: &Cmd, glyphs: &[GlyphPos], engine: &mut dyn GlyphSource) {
        if self.xf().scale <= 0.0 && !matches!(cmd, Cmd::PopTransform | Cmd::PushTransform(_)) {
            // A transform that flattens everything: nothing inside shows (clips and layers still pair up).
            match cmd {
                Cmd::PushClip(_)
                | Cmd::PushClipPath(_)
                | Cmd::PopClip
                | Cmd::PushLayer { .. }
                | Cmd::PopLayer
                | Cmd::PushOpacity { .. }
                | Cmd::PopOpacity
                | Cmd::PushMask { .. }
                | Cmd::MaskContent
                | Cmd::PopMask => {}
                _ => return,
            }
        }
        match cmd {
            Cmd::Fill { shape, paint } => self.fill(shape, paint),
            Cmd::Border {
                outer,
                widths,
                colors,
                dash,
            } => self.border(outer, *widths, colors.map(Rgba8::color), *dash),
            Cmd::Shadow {
                shape,
                color,
                sigma,
                clip_out,
            } => self.shadow(shape, *color, *sigma, clip_out),
            Cmd::InsetShadow {
                shape,
                hole,
                color,
                sigma,
            } => self.inset_shadow(shape, hole, *color, *sigma),
            Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } => self.glyph_run(
                engine,
                *font,
                *size,
                *color,
                [*skew, *blur],
                *origin,
                &glyphs[run.range()],
            ),
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            } => self.path(path, transform, style, brush),
            Cmd::PushClip(c) => {
                let r = c.rect;
                self.push_clip(ClipShape::Rect(*c), [r.x, r.y, r.right(), r.bottom()]);
            }
            Cmd::PushClipPath(c) => {
                let (ox, oy, sub) = snap_path(&c.transform);
                let key = clip_key(c, sub);
                let mask = self.paths.remove(&key).unwrap_or_else(|| clip_mask(c, sub));
                let at = [ox + mask.x as f32, oy + mask.y as f32];
                let r = [at[0], at[1], at[0] + mask.w as f32, at[1] + mask.h as f32];
                self.push_clip(ClipShape::Mask { mask, at, key }, r);
            }
            Cmd::PopClip => {
                if let Some(Clip {
                    shape: ClipShape::Mask { mask, key, .. },
                    ..
                }) = self.clips.pop()
                {
                    self.paths.insert(key, mask);
                }
            }
            Cmd::PushLayer { opacity } => {
                let px = self.new_layer();
                self.layers.push(Layer {
                    px,
                    opacity: *opacity,
                    mask: LayerMask::None,
                });
            }
            Cmd::PushOpacity { opacity } => {
                self.alphas.push(self.alpha);
                self.alpha *= opacity;
            }
            Cmd::PopOpacity => {
                self.alpha = self.alphas.pop().unwrap_or(1.0);
            }
            Cmd::PushMask { luminance, inverted } => {
                // A mask's own drawing isn't faded by the opacity around it: what it masks is.
                self.alphas.push(self.alpha);
                self.alpha = 1.0;
                let px = self.new_layer();
                self.layers.push(Layer {
                    px,
                    opacity: 1.0,
                    mask: LayerMask::Source {
                        luminance: *luminance,
                        inverted: *inverted,
                    },
                });
            }
            Cmd::MaskContent => {
                if let Some(Layer {
                    mask: LayerMask::Source { luminance, inverted },
                    ..
                }) = self.layers.last()
                {
                    self.alpha = self.alphas.pop().unwrap_or(1.0);
                    let (luminance, inverted) = (*luminance, *inverted);
                    let source = self.layers.pop().expect("the mask's layer");
                    let px = self.new_layer();
                    self.layers.push(Layer {
                        px,
                        opacity: 1.0,
                        mask: LayerMask::Masked {
                            px: source.px,
                            luminance,
                            inverted,
                        },
                    });
                }
            }
            Cmd::PopMask => {
                if self.layers.len() > 1 && matches!(self.layers.last(), Some(l) if !matches!(l.mask, LayerMask::None))
                {
                    self.pop_layer();
                }
            }
            Cmd::PopLayer => {
                if self.layers.len() > 1 {
                    self.pop_layer();
                }
            }
            Cmd::PushTransform(t) => {
                let outer = self.xf();
                self.xfs.push(Xf::new(vector::concat(&outer.fwd, t)));
            }
            Cmd::PopTransform => {
                if self.xfs.len() > 1 {
                    self.xfs.pop();
                }
            }
            Cmd::Image {
                image,
                tile,
                shape,
                smooth,
            } => self.image(image, tile, shape, *smooth),
            // `render_with` draws canvases.
            Cmd::Host { .. } => {}
            Cmd::Effect { shape, scale, call, .. } => self.effect(shape, *scale, call),
        }
    }

    /// Opens a clip whose local bounds are `r` (x0, y0, x1, y1).
    fn push_clip(&mut self, shape: ClipShape, r: [f32; 4]) {
        let xf = self.xf();
        let mut bounds = xf.device_bounds(r);
        if let Some(outer) = self.clips.last() {
            let o = outer.bounds;
            bounds = [
                bounds[0].max(o[0]),
                bounds[1].max(o[1]),
                bounds[2].min(o[2]),
                bounds[3].min(o[3]),
            ];
        }
        self.clips.push(Clip { shape, xf, bounds });
    }

    /// A canvas: the host's image over its region. Through a transform that turns or stretches it, a canvas fills
    /// its box's bounds.
    fn host(&mut self, node: NodeId, shape: &RRect, host: &mut dyn FnMut(&HostSlot) -> Option<Image>) {
        let shape = host_shape(&self.xf(), shape);
        let r = shape.rect;
        let Some(reg) = self.device_region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let (w, h) = (reg.x1 - reg.x0, reg.y1 - reg.y0);
        let slot = HostSlot {
            node,
            shape,
            region: (reg.x0 as u32, reg.y0 as u32, w as u32, h as u32),
        };
        let Some(image) = host(&slot) else { return };
        if image.width as usize != w || image.height as usize != h {
            return;
        }
        let masked =
            !shape.is_rect() || self.alpha < 1.0 || self.clips.iter().any(|c| !c.shape.is_rect() || !c.xf.moves_only());
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let p = image.pixel((x - reg.x0) as u32, (y - reg.y0) as u32);
                let a = f32::from(p[3]) / 255.0;
                let c = [0, 1, 2].map(|i| f32::from(p[i]) / 255.0 * a);
                let color = [c[0], c[1], c[2], a];
                if masked {
                    self.put(x, y, color, coverage(&shape, &Xf::IDENTITY, x, y));
                } else {
                    let w = self.w;
                    blend(&mut self.layers.last_mut().expect("layer").px[y * w + x], color, 1.0);
                }
            }
        }
    }

    /// An effect's frame at the list's time, inside its bounds and the clips' (cut square, as the GPU renderer
    /// cuts it with a scissor), each of its shapes blended in turn.
    fn effect(&mut self, shape: &RRect, scale: f32, call: &sprig_fx::effect::Call) {
        let shape = host_shape(&self.xf(), shape);
        let s = if scale > 0.0 { scale } else { 1.0 };
        let r = shape.rect;
        let page = RRect::new(
            crate::Rect::new(r.x / s, r.y / s, r.w / s, r.h / s),
            shape.radii.map(|v| v / s),
        );
        let Some(reg) = self.device_region(call.bounds(&page).map(|v| v * s)) else {
            return;
        };
        let mut fx = std::mem::take(&mut self.fx);
        fx.clear();
        call.paint(&mut fx, page, self.time);
        let at = sprig_fx::cpu::Placement {
            offset: [0.0, 0.0],
            scale: s,
        };
        let region = [reg.x0, reg.y0, reg.x1, reg.y1].map(|v| v as u32);
        let (w, alpha) = (self.w, self.alpha);
        let px = &mut self.layers.last_mut().expect("layer").px;
        sprig_fx::cpu::each_pixel(&fx, at, region, |x, y, c| {
            let d = &mut px[y as usize * w + x as usize];
            blend(d, c, alpha);
            // A target holds no more than 1: light added past it is lost, as on the GPU.
            *d = d.map(|v| v.min(1.0));
        });
        self.fx = fx;
    }

    fn pop_layer(&mut self) {
        let top = self.layers.pop().expect("layer");
        let (w, l) = (self.w, self.limit);
        let dst = &mut self.layers.last_mut().expect("base layer").px;
        for y in l.y0..l.y1 {
            let row = y * w + l.x0..y * w + l.x1;
            match &top.mask {
                LayerMask::None => {
                    for (d, s) in dst[row.clone()].iter_mut().zip(&top.px[row]) {
                        if s[3] > 0.0 {
                            blend(d, *s, top.opacity);
                        }
                    }
                }
                // A mask that's never shown its content shows nothing.
                LayerMask::Source { .. } => {}
                LayerMask::Masked {
                    px,
                    luminance,
                    inverted,
                } => {
                    for ((d, s), m) in dst[row.clone()].iter_mut().zip(&top.px[row.clone()]).zip(&px[row]) {
                        if s[3] > 0.0 {
                            blend(d, *s, top.opacity * mask_value(*m, *luminance, *inverted));
                        }
                    }
                }
            }
        }
        self.keep(top);
    }

    /// The pixels a shape whose local bounds are `r` (x0, y0, x1, y1) may touch, inside the canvas and the clips.
    fn region(&self, r: [f32; 4]) -> Option<Region> {
        self.device_region(self.xf().device_bounds(r))
    }

    /// [`Raster::region`] for device pixels `x0, y0, x1, y1`.
    fn device_region(&self, [mut x0, mut y0, mut x1, mut y1]: [f32; 4]) -> Option<Region> {
        if let Some(c) = self.clips.last() {
            x0 = x0.max(c.bounds[0]);
            y0 = y0.max(c.bounds[1]);
            x1 = x1.min(c.bounds[2]);
            y1 = y1.min(c.bounds[3]);
        }
        let r = Region {
            x0: x0.floor().max(0.0) as usize,
            y0: y0.floor().max(0.0) as usize,
            x1: (x1.ceil().max(0.0) as usize).min(self.w),
            y1: (y1.ceil().max(0.0) as usize).min(self.h),
        };
        if r.x0 >= r.x1 || r.y0 >= r.y1 {
            return None;
        }
        self.touched.set(Region::union(self.touched.get(), Some(r)));
        let l = self.limit;
        let r = Region {
            x0: r.x0.max(l.x0),
            y0: r.y0.max(l.y0),
            x1: r.x1.min(l.x1),
            y1: r.y1.min(l.y1),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    fn clip_coverage(&self, x: usize, y: usize) -> f32 {
        let mut c = 1.0;
        for clip in &self.clips {
            c *= match &clip.shape {
                ClipShape::Rect(r) => coverage(r, &clip.xf, x, y),
                ClipShape::Mask { mask, at, .. } => {
                    let [lx, ly] = local(&clip.xf, x, y);
                    bilinear(mask, lx - at[0] - 0.5, ly - at[1] - 0.5)
                }
            };
            if c <= 0.0 {
                break;
            }
        }
        c
    }

    fn put(&mut self, x: usize, y: usize, color: [f32; 4], cov: f32) {
        let cov = cov * self.alpha * self.clip_coverage(x, y);
        if cov > 0.0 {
            let w = self.w;
            let px = &mut self.layers.last_mut().expect("layer").px[y * w + x];
            blend(px, color, cov);
        }
    }

    fn fill(&mut self, shape: &RRect, paint: &Paint) {
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let solid = match paint {
            Paint::Solid(c) => Some(premul(*c)),
            _ => None,
        };
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let cov = coverage(shape, &xf, x, y);
                if cov <= 0.0 {
                    continue;
                }
                let color = solid.unwrap_or_else(|| {
                    let [lx, ly] = local(&xf, x, y);
                    paint_at(paint, lx, ly)
                });
                self.put(x, y, color, cov);
            }
        }
    }

    fn image(&mut self, image: &sprig_image::Image, tile: &Tile, shape: &RRect, smooth: bool) {
        if !(tile.size[0] > 0.0 && tile.size[1] > 0.0) {
            return;
        }
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let s = image_sampling(image, tile, xf.scale, smooth);
        let rgba = image.rgba(s.level);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let cov = coverage(shape, &xf, x, y);
                if cov <= 0.0 {
                    continue;
                }
                let color = image_color(rgba, &s, tile, local(&xf, x, y));
                self.put(x, y, color, cov);
            }
        }
    }

    fn border(&mut self, outer: &RRect, widths: [f32; 4], colors: [Color; 4], dash: [Dash; 4]) {
        let inner = outer.inset(widths);
        let r = outer.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let colors = colors.map(premul);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let mut cov = coverage(outer, &xf, x, y) - coverage(&inner, &xf, x, y);
                if cov <= 0.0 {
                    continue;
                }
                let [px, py] = local(&xf, x, y);
                // The side whose edge is nearest, measured in that side's widths: the corners split on the
                // diagonal from the outer to the inner corner.
                let d = [
                    (py - r.y) / widths[0],
                    (r.right() - px) / widths[1],
                    (r.bottom() - py) / widths[2],
                    (px - r.x) / widths[3],
                ];
                let mut side = 0;
                for i in 1..4 {
                    if widths[i] > 0.0 && (widths[side] <= 0.0 || d[i] < d[side]) {
                        side = i;
                    }
                }
                match dash[side] {
                    Dash::Solid => {}
                    Dash::Dashed => {
                        let w = widths[side].max(1.0);
                        let dash = 3.0 * w;
                        let t = if side % 2 == 0 { px - r.x } else { py - r.y };
                        let corner = if side % 2 == 0 { widths[3] } else { widths[0] };
                        if t > corner && (t - corner).rem_euclid(2.0 * dash) >= dash {
                            continue;
                        }
                    }
                    Dash::Dotted => {
                        // Along the side from its start, and in from its outer edge.
                        let (along, across, len) = match side {
                            0 => (px - r.x, py - r.y, r.w),
                            1 => (py - r.y, r.right() - px, r.h),
                            2 => (px - r.x, r.bottom() - py, r.w),
                            _ => (py - r.y, px - r.x, r.h),
                        };
                        cov = cov.min(dot_coverage(along, across, widths[side], len));
                        if cov <= 0.0 {
                            continue;
                        }
                    }
                }
                self.put(x, y, colors[side], cov);
            }
        }
    }

    fn shadow(&mut self, shape: &RRect, color: Color, sigma: f32, clip_out: &RRect) {
        let pad = 3.0 * sigma + 1.0;
        let r = shape.rect;
        let Some(reg) = self.region([r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad]) else {
            return;
        };
        let xf = self.xf();
        let c = premul(color);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let outside = 1.0 - coverage(clip_out, &xf, x, y);
                if outside <= 0.0 {
                    continue;
                }
                let v = shadow_value(shape, sigma, &xf, x, y);
                if v > 0.0 {
                    self.put(x, y, c, v * outside);
                }
            }
        }
    }

    fn inset_shadow(&mut self, shape: &RRect, hole: &RRect, color: Color, sigma: f32) {
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let c = premul(color);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let inside = coverage(shape, &xf, x, y);
                if inside <= 0.0 {
                    continue;
                }
                let v = 1.0 - shadow_value(hole, sigma, &xf, x, y);
                if v > 0.0 {
                    self.put(x, y, c, v * inside);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph_run(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        size: f32,
        color: Color,
        [skew, blur]: [f32; 2],
        origin: [f32; 2],
        glyphs: &[GlyphPos],
    ) {
        let c = premul(color);
        for g in glyphs {
            let (ox, oy, sub) = snap_glyph_at(origin, g.x, g.y);
            let key = (font, g.glyph, size.to_bits(), sub, skew.to_bits(), blur.to_bits());
            // Out of the cache while drawing, so blending can borrow the raster.
            let mask = match self.glyphs.remove(&key) {
                Some(m) => m,
                None => blur_mask(glyph_mask(engine, font, g.glyph, size, skew, sub), blur),
            };
            self.mask(&mask, ox as i32 + mask.x, oy as i32 + mask.y, c, None);
            self.glyphs.insert(key, mask);
        }
    }

    fn path(&mut self, path: &Path, t: &Transform, style: &PathStyle, brush: &Brush) {
        let (ox, oy, sub) = snap_path(t);
        let key = vector::mask_key(path, t, sub, style);
        let mask = match self.paths.remove(&key) {
            Some(m) => m,
            None => path_mask(path, t, style, sub),
        };
        let (mx, my) = (ox as i32 + mask.x, oy as i32 + mask.y);
        match brush {
            Brush::Solid(c) => self.mask(&mask, mx, my, premul(*c), None),
            Brush::Gradient(g) => {
                if let Some(to_unit) = g.to_unit_through(t) {
                    let g = PathGradient {
                        to_unit,
                        ..(**g).clone()
                    };
                    self.mask(&mask, mx, my, [0.0; 4], Some(&g));
                }
            }
        }
        self.paths.insert(key, mask);
    }

    /// Blends `c`, or `gradient` when there is one, through `mask`, with its top-left pixel at (`mx`, `my`) in
    /// local coordinates. Through a transform that doesn't land it on whole pixels, the mask is filtered
    /// bilinearly.
    fn mask(&mut self, mask: &GlyphMask, mx: i32, my: i32, c: [f32; 4], gradient: Option<&PathGradient>) {
        let color = |xf: &Xf, x: usize, y: usize| match gradient {
            None => c,
            Some(g) => sample(&g.stops, g.t(local(xf, x, y))),
        };
        let (mw, mh) = (mask.w as i32, mask.h as i32);
        let Some(reg) = self.region([mx as f32, my as f32, (mx + mw) as f32, (my + mh) as f32]) else {
            return;
        };
        let xf = self.xf();
        if xf.whole_pixels() {
            let (mx, my) = (mx + xf.fwd[4] as i32, my + xf.fwd[5] as i32);
            for y in reg.y0..reg.y1 {
                let row = (y as i32 - my) as usize;
                for x in reg.x0..reg.x1 {
                    let a = mask.cov[row * mask.w + (x as i32 - mx) as usize];
                    if a > 0.0 {
                        self.put(x, y, color(&xf, x, y), a);
                    }
                }
            }
            return;
        }
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let [lx, ly] = local(&xf, x, y);
                let a = bilinear(mask, lx - mx as f32 - 0.5, ly - my as f32 - 0.5);
                if a > 0.0 {
                    self.put(x, y, color(&xf, x, y), a);
                }
            }
        }
    }
}

/// A mask's coverage at texel coordinates (`u`, `v`), where texel (i, j)'s center is at (i, j): bilinear, and 0
/// outside the mask.
pub fn bilinear(mask: &GlyphMask, u: f32, v: f32) -> f32 {
    let (i, j) = (u.floor(), v.floor());
    let (fu, fv) = (u - i, v - j);
    let (i, j) = (i as i64, j as i64);
    let at = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= mask.w as i64 || y >= mask.h as i64 {
            0.0
        } else {
            mask.cov[y as usize * mask.w + x as usize]
        }
    };
    let top = at(i, j) * (1.0 - fu) + at(i + 1, j) * fu;
    let bottom = at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu;
    top * (1.0 - fv) + bottom * fv
}

/// How an image command samples its image (see [`image_sampling`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageSampling {
    /// The mip level it draws, and that level's size.
    pub level: u32,
    pub size: (u32, u32),
    /// The level's texels a unit of the tile spans, across and down.
    pub texels: [f32; 2],
    /// Whether it takes the nearest texel, rather than blending the four around.
    pub nearest: bool,
}

/// How an image drawn in `tile` through a transform that scales by `scale` is sampled, as the GPU renderer
/// samples it: from the mip level with at least one texel for each drawn pixel the less shrunk way
/// ([`sprig_image::Image::level_for`]), blended bilinearly; or, when not `smooth` and drawn at its size or bigger,
/// from the image itself, nearest.
pub fn image_sampling(image: &sprig_image::Image, tile: &Tile, scale: f32, smooth: bool) -> ImageSampling {
    let (w, h) = image.size();
    let per = |n: u32, len: f32| n as f32 / (len * scale).abs();
    let shrink = per(w, tile.size[0]).min(per(h, tile.size[1]));
    let nearest = !smooth && shrink <= 1.0;
    let level = if nearest { 0 } else { image.level_for(shrink) };
    let size = image.level_size(level);
    ImageSampling {
        level,
        size,
        texels: [size.0 as f32 / tile.size[0], size.1 as f32 / tile.size[1]],
        nearest,
    }
}

/// The premultiplied color an image shows at `p` in its tile's coordinates, from `rgba`, the level `s` samples
/// (texel (i, j)'s center at i + 0.5, j + 0.5 in texels): on a repeating axis texels wrap around, on another
/// they stop at the edge, so the level's edge pixels carry on past it. As paint.wgsl's `image_color`.
pub fn image_color(rgba: &[u8], s: &ImageSampling, tile: &Tile, p: [f32; 2]) -> [f32; 4] {
    let (w, h) = (s.size.0 as i64, s.size.1 as i64);
    let u = (p[0] - tile.origin[0]) * s.texels[0];
    let v = (p[1] - tile.origin[1]) * s.texels[1];
    let fetch = |x: i64, y: i64| -> [f32; 4] {
        let x = if tile.repeat[0] {
            x.rem_euclid(w)
        } else {
            x.clamp(0, w - 1)
        };
        let y = if tile.repeat[1] {
            y.rem_euclid(h)
        } else {
            y.clamp(0, h - 1)
        };
        let i = ((y * w + x) * 4) as usize;
        std::array::from_fn(|k| f32::from(rgba[i + k]) / 255.0)
    };
    if s.nearest {
        return fetch(u.floor() as i64, v.floor() as i64);
    }
    let (x, y) = (u - 0.5, v - 0.5);
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let (i, j) = (i as i64, j as i64);
    let (a, b, c, d) = (fetch(i, j), fetch(i + 1, j), fetch(i, j + 1), fetch(i + 1, j + 1));
    std::array::from_fn(|k| {
        let top = a[k] * (1.0 - fx) + b[k] * fx;
        let bottom = c[k] * (1.0 - fx) + d[k] * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// Where a canvas goes in device pixels: its shape moved, or the bounds of its shape through a transform that
/// turns or stretches it (corners scaled by how much it scales).
pub fn host_shape(xf: &Xf, shape: &RRect) -> RRect {
    let r = shape.rect;
    if xf.moves_only() {
        return shape.translate(xf.fwd[4], xf.fwd[5]);
    }
    let b = vector::bounds(&xf.fwd, [r.x, r.y, r.right(), r.bottom()]);
    RRect::new(
        crate::Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1]),
        shape.radii.map(|v| v * xf.scale),
    )
}

fn blend(dst: &mut [f32; 4], src: [f32; 4], cov: f32) {
    let k = 1.0 - src[3] * cov;
    for i in 0..4 {
        dst[i] = src[i] * cov + dst[i] * k;
    }
}

/// The center of device pixel (x, y) in `xf`'s local coordinates.
fn local(xf: &Xf, x: usize, y: usize) -> [f32; 2] {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    if xf.moves_only() {
        return [px - xf.fwd[4], py - xf.fwd[5]];
    }
    vector::apply(&xf.inv, [px, py])
}

/// How much of device pixel (x, y) a rounded rectangle in `xf`'s coordinates covers. A plain rectangle that's
/// only moved, exactly, by area; otherwise as much of the pixel's square as lies inside the edge nearest its
/// center, taken as straight there ([`edge_coverage`]), its distance and direction carried into device pixels
/// through the transform (exact for any affine transform, skews and uneven scales too). As paint.wgsl's
/// `coverage_x`.
fn coverage(s: &RRect, xf: &Xf, x: usize, y: usize) -> f32 {
    if xf.moves_only() {
        let (fx, fy) = (x as f32 - xf.fwd[4], y as f32 - xf.fwd[5]);
        let r = s.rect;
        if s.is_rect() {
            let w = ((fx + 1.0).min(r.right()) - fx.max(r.x)).clamp(0.0, 1.0);
            let h = ((fy + 1.0).min(r.bottom()) - fy.max(r.y)).clamp(0.0, 1.0);
            return w * h;
        }
        let (d, n) = edge(s, fx + 0.5, fy + 0.5);
        return edge_coverage(d, n);
    }
    let [lx, ly] = local(xf, x, y);
    let (d, n) = edge(s, lx, ly);
    // The distance's gradient in device pixels: the normal through the inverse's transpose.
    let i = &xf.inv;
    let g = [i[0] * n[0] + i[1] * n[1], i[2] * n[0] + i[3] * n[1]];
    let len = (g[0] * g[0] + g[1] * g[1]).sqrt();
    if len <= 0.0 {
        return 0.0;
    }
    edge_coverage(d * len, [g[0] / len, g[1] / len])
}

/// How much of a device pixel's square lies inside a straight edge `d` device pixels from its center (negative
/// inside) whose outward normal is `n` (of length 1): the square seen along `n` spreads its area as a trapezoid,
/// so this is where that trapezoid's area is cut. An edge along an axis gives `0.5 - d`; one at an angle spreads
/// further, as a pixel's diagonal is longer. As paint.wgsl's `edge_coverage`.
pub(crate) fn edge_coverage(d: f32, n: [f32; 2]) -> f32 {
    let (nx, ny) = (n[0].abs(), n[1].abs());
    let (a, b) = (nx.max(ny), nx.min(ny));
    let (flat, end) = ((a - b) * 0.5, (a + b) * 0.5);
    let t = d.abs();
    // How much is covered on the side of the edge the center is on.
    let near = if t <= flat {
        0.5 + t / a
    } else if t < end {
        let u = end - t;
        1.0 - u * u / (2.0 * a * b)
    } else {
        1.0
    };
    if d <= 0.0 { near } else { 1.0 - near }
}

/// Distance from (x, y) to a rounded rectangle's edge (negative inside), and the edge's outward normal there:
/// along an axis by a side, out from the corner's center by a corner.
fn edge(s: &RRect, x: f32, y: f32) -> (f32, [f32; 2]) {
    let r = s.rect;
    let (hw, hh) = (r.w / 2.0, r.h / 2.0);
    let (px, py) = (x - (r.x + hw), y - (r.y + hh));
    let radius = match (px < 0.0, py < 0.0) {
        (true, true) => s.radii[0],
        (false, true) => s.radii[1],
        (false, false) => s.radii[2],
        (true, false) => s.radii[3],
    }
    .min(hw.min(hh));
    let qx = px.abs() - hw + radius;
    let qy = py.abs() - hh + radius;
    let (sx, sy) = (if px < 0.0 { -1.0 } else { 1.0 }, if py < 0.0 { -1.0 } else { 1.0 });
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt();
        return (l - radius, [sx * qx / l, sy * qy / l]);
    }
    let d = qx.max(qy) - radius;
    if qx > qy { (d, [sx, 0.0]) } else { (d, [0.0, sy]) }
}

/// The blurred coverage of a rounded box at device pixel (x, y), blurred in the box's own coordinates.
fn shadow_value(shape: &RRect, sigma: f32, xf: &Xf, x: usize, y: usize) -> f32 {
    if sigma < 0.05 {
        return coverage(shape, xf, x, y);
    }
    let r = shape.rect;
    let corner = shape
        .radii
        .iter()
        .fold(0.0f32, |a, &b| a.max(b))
        .min(r.w.min(r.h) / 2.0);
    rounded_box_shadow([r.x, r.y], [r.right(), r.bottom()], local(xf, x, y), sigma, corner)
}

// Evan Wallace, "Fast Rounded Rectangle Shadows" (2015): exact along x through erf, four samples along y.

fn erf(x: f32) -> f32 {
    let s = x.signum();
    let a = x.abs();
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let t = t * t;
    s - s / (t * t)
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    const SQRT_2PI: f32 = 2.506_628_3;
    (-(x * x) / (2.0 * sigma * sigma)).exp() / (SQRT_2PI * sigma)
}

/// How much of a pixel centered `along` a dotted side of width `w` and length `len`, and `across` from its outer
/// edge, its nearest dot covers ([`Dash::Dotted`]; paint.wgsl `dot_coverage`).
fn dot_coverage(along: f32, across: f32, w: f32, len: f32) -> f32 {
    let r = 0.5 * w;
    let steps = ((len - w) / (2.0 * w) + 0.5).floor().max(0.0);
    let mut center = 0.5 * len;
    if steps > 0.0 {
        let step = (len - w) / steps;
        center = r + ((along - r) / step + 0.5).floor().clamp(0.0, steps) * step;
    }
    let (dx, dy) = (along - center, across - r);
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

fn rounded_box_shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half: [f32; 2]) -> f32 {
    let delta = (half[1] - corner - y.abs()).min(0.0);
    let curved = half[0] - corner + (corner * corner - delta * delta).max(0.0).sqrt();
    let k = std::f32::consts::FRAC_1_SQRT_2 / sigma;
    let lo = 0.5 + 0.5 * erf((x - curved) * k);
    let hi = 0.5 + 0.5 * erf((x + curved) * k);
    hi - lo
}

fn rounded_box_shadow(lower: [f32; 2], upper: [f32; 2], point: [f32; 2], sigma: f32, corner: f32) -> f32 {
    let center = [(lower[0] + upper[0]) / 2.0, (lower[1] + upper[1]) / 2.0];
    let half = [(upper[0] - lower[0]) / 2.0, (upper[1] - lower[1]) / 2.0];
    let p = [point[0] - center[0], point[1] - center[1]];
    let low = p[1] - half[1];
    let high = p[1] + half[1];
    let start = (-3.0 * sigma).clamp(low, high);
    let end = (3.0 * sigma).clamp(low, high);
    let step = (end - start) / 4.0;
    let mut y = start + step * 0.5;
    let mut value = 0.0;
    for _ in 0..4 {
        value += rounded_box_shadow_x(p[0], p[1] - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y += step;
    }
    value
}

/// The color of a gradient paint at (x, y), premultiplied.
fn paint_at(paint: &Paint, x: f32, y: f32) -> [f32; 4] {
    match paint {
        Paint::Solid(c) => premul(*c),
        Paint::Linear {
            start,
            end,
            stops,
            repeat,
            tile,
        } => {
            let Some([x, y]) = tile.map_or(Some([x, y]), |t| t.place([x, y])) else {
                return [0.0; 4];
            };
            let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                ((x - start[0]) * dx + (y - start[1]) * dy) / len2
            } else {
                0.0
            };
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
        Paint::Radial {
            center,
            radius,
            stops,
            repeat,
            tile,
        } => {
            let Some([x, y]) = tile.map_or(Some([x, y]), |t| t.place([x, y])) else {
                return [0.0; 4];
            };
            let t = ((x - center[0]) / radius[0]).hypot((y - center[1]) / radius[1]);
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
        Paint::Conic {
            center,
            from,
            stops,
            repeat,
            tile,
        } => {
            let Some([x, y]) = tile.map_or(Some([x, y]), |t| t.place([x, y])) else {
                return [0.0; 4];
            };
            // Clockwise from up, in turns from `from`.
            let a = (x - center[0]).atan2(center[1] - y);
            let t = (a - from) / std::f32::consts::TAU;
            let t = t - t.floor();
            sample(stops, if *repeat { wrap(stops, t) } else { t })
        }
    }
}

/// A repeating gradient's `t` brought into its first repeat, from its first stop to its last (paint.wgsl `wrap`).
fn wrap(stops: &[Stop], t: f32) -> f32 {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return t;
    };
    let span = last.offset - first.offset;
    if span <= 0.0 {
        return t;
    }
    let d = t - first.offset;
    first.offset + d - span * (d / span).floor()
}

/// Interpolates between stops in premultiplied sRGB.
fn sample(stops: &[Stop], t: f32) -> [f32; 4] {
    let Some(first) = stops.first() else { return [0.0; 4] };
    if t <= first.offset {
        return premul(first.color);
    }
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b.offset {
            let span = b.offset - a.offset;
            let f = if span > 0.0 { (t - a.offset) / span } else { 1.0 };
            let (pa, pb) = (premul(a.color), premul(b.color));
            return [0, 1, 2, 3].map(|i| pa[i] + (pb[i] - pa[i]) * f);
        }
    }
    premul(stops.last().expect("stops").color)
}

/// `mask` blurred by a Gaussian of standard deviation `sigma` pixels, grown by three of them on each side (a
/// text shadow's glyph). Unchanged when `sigma` isn't positive.
pub fn blur_mask(mask: GlyphMask, sigma: f32) -> GlyphMask {
    if sigma.is_nan() || sigma <= 0.0 || mask.w == 0 || mask.h == 0 {
        return mask;
    }
    let r = (3.0 * sigma).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=2 * r)
        .map(|i| {
            let d = i as f32 - r as f32;
            (-d * d / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let (w, h) = (mask.w + 2 * r, mask.h + 2 * r);
    // Across, into rows as wide as the result; then down, into the result. Each pixel spreads its coverage
    // over the kernel's width, so empty ones cost nothing.
    let mut across = vec![0.0; w * mask.h];
    for y in 0..mask.h {
        for x in 0..mask.w {
            let c = mask.cov[y * mask.w + x];
            if c != 0.0 {
                for (k, kv) in kernel.iter().enumerate() {
                    across[y * w + x + k] += c * kv;
                }
            }
        }
    }
    let mut cov = vec![0.0; w * h];
    for y in 0..mask.h {
        for x in 0..w {
            let c = across[y * w + x];
            if c != 0.0 {
                for (k, kv) in kernel.iter().enumerate() {
                    cov[(y + k) * w + x] += c * kv;
                }
            }
        }
    }
    GlyphMask {
        x: mask.x - r as i32,
        y: mask.y - r as i32,
        w,
        h,
        cov,
    }
}

/// Fills a glyph outline at `size` pixels per em, sheared by `skew`, shifted right by `sub` quarter pixels.
pub fn glyph_mask(engine: &mut dyn GlyphSource, font: FontId, glyph: u32, size: f32, skew: f32, sub: u8) -> GlyphMask {
    let sub = f32::from(sub) / 4.0;
    let outline = engine.outline(font, glyph);
    let tf = |p: [f32; 2]| [p[0] * size + skew * p[1] * size + sub, -p[1] * size];
    let mut lines: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for contour in outline.iter() {
        for seg in contour {
            match *seg {
                OutlineSegment::Line([a, b]) => lines.push((tf(a), tf(b))),
                OutlineSegment::Quad([a, b, c]) => {
                    let (a, b, c) = (tf(a), tf(b), tf(c));
                    let dev = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                    let n = if dev < 0.333 {
                        1
                    } else {
                        1 + (3.0 * dev).sqrt().sqrt() as usize
                    };
                    let mut prev = a;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let p = [
                            u * u * a[0] + 2.0 * u * t * b[0] + t * t * c[0],
                            u * u * a[1] + 2.0 * u * t * b[1] + t * t * c[1],
                        ];
                        lines.push((prev, p));
                        prev = p;
                    }
                }
                OutlineSegment::Cubic([a, b, c, d]) => {
                    let (a, b, c, d) = (tf(a), tf(b), tf(c), tf(d));
                    let dev1 = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                    let dev2 = (b[0] - 2.0 * c[0] + d[0]).hypot(b[1] - 2.0 * c[1] + d[1]);
                    let dev = dev1.max(dev2);
                    let n = if dev < 0.333 {
                        1
                    } else {
                        1 + (6.0 * dev).sqrt().sqrt() as usize
                    };
                    let mut prev = a;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let p = [
                            k0 * a[0] + k1 * b[0] + k2 * c[0] + k3 * d[0],
                            k0 * a[1] + k1 * b[1] + k2 * c[1] + k3 * d[1],
                        ];
                        lines.push((prev, p));
                        prev = p;
                    }
                }
            }
        }
    }
    if lines.is_empty() {
        return GlyphMask {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            cov: Vec::new(),
        };
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (a, b) in &lines {
        for p in [a, b] {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
    }
    let (mx, my) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
    let w = (x1.ceil() as i32 - mx + 2) as usize;
    let h = (y1.ceil() as i32 - my + 1) as usize;
    let mut acc = vec![0.0f32; w * h + 2];
    for (a, b) in &lines {
        let a = [a[0] - mx as f32, a[1] - my as f32];
        let b = [b[0] - mx as f32, b[1] - my as f32];
        accumulate_line(&mut acc, w, h, a, b);
    }
    let mut sum = 0.0;
    let cov = acc[..w * h]
        .iter()
        .map(|&d| {
            sum += d;
            sum.abs().min(1.0)
        })
        .collect();
    GlyphMask {
        x: mx,
        y: my,
        w,
        h,
        cov,
    }
}

/// Adds a line's signed area to the accumulation buffer (Raph Levien's font-rs method).
fn accumulate_line(acc: &mut [f32], w: usize, h: usize, p0: [f32; 2], p1: [f32; 2]) {
    if (p0[1] - p1[1]).abs() <= f32::EPSILON {
        return;
    }
    let (dir, p0, p1) = if p0[1] < p1[1] { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1[0] - p0[0]) / (p1[1] - p0[1]);
    let mut x = p0[0];
    let y0 = p0[1].max(0.0) as usize;
    if p0[1] < 0.0 {
        x -= p0[1] * dxdy;
    }
    let y_end = (p1[1].ceil() as usize).min(h);
    for y in y0..y_end {
        let ls = y * w;
        let dy = ((y + 1) as f32).min(p1[1]) - (y as f32).max(p0[1]);
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xa_floor = xa.floor();
        let xa_i = xa_floor as i64;
        let xb_ceil = xb.ceil();
        let xb_i = xb_ceil as i64;
        let last = acc.len() as i64 - 1;
        let at = |i: i64| (ls as i64 + i).clamp(0, last) as usize;
        if xb_i <= xa_i + 1 {
            let xmf = 0.5 * (x + xnext) - xa_floor;
            acc[at(xa_i)] += d - d * xmf;
            acc[at(xa_i + 1)] += d * xmf;
        } else {
            let s = (xb - xa).recip();
            let xa_f = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xa_f) * (1.0 - xa_f);
            let xb_f = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xb_f * xb_f;
            acc[at(xa_i)] += d * a0;
            if xb_i == xa_i + 2 {
                acc[at(xa_i + 1)] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - xa_f);
                acc[at(xa_i + 1)] += d * (a1 - a0);
                for xi in xa_i + 2..xb_i - 1 {
                    acc[at(xi)] += d * s;
                }
                let a2 = a1 + (xb_i - xa_i - 3) as f32 * s;
                acc[at(xb_i - 1)] += d * (1.0 - a2 - am);
            }
            acc[at(xb_i)] += d * am;
        }
        x = xnext;
    }
}

/// The largest mask a path is drawn into, on each side: what fits in a renderer's glyph atlas. Past it, the
/// path is cut off at the right and bottom.
pub const MAX_PATH_MASK: usize = 2048;

/// Where a path drawn through `t` is drawn: `t` with its translation cut to a quarter pixel (0 to 3 on each
/// axis), and the whole-pixel origin the mask goes at. Every renderer snaps paths the same way, so their pixels
/// agree.
pub fn snap_path(t: &Transform) -> (f32, f32, [u8; 2]) {
    let snap = |v: f32| {
        // Below 2^23 every float with a fraction converts exactly, so whole pixels and the quarter they round to
        // come from conversions, not the library calls floor and round are on targets without them; the
        // quarter rounds half up in f64, where adding the half is exact, as round has it for a positive value.
        let (o, sub) = if v.abs() < 8_388_608.0 {
            let t = v as i32 as f32;
            let o = if t > v { t - 1.0 } else { t };
            (o, (f64::from((v - o) * 4.0) + 0.5) as u8)
        } else {
            let o = v.floor();
            (o, ((v - o) * 4.0).round() as u8)
        };
        if sub == 4 { (o + 1.0, 0) } else { (o, sub) }
    };
    let (ox, sx) = snap(t[4]);
    let (oy, sy) = snap(t[5]);
    (ox, oy, [sx, sy])
}

/// The key of a clip path's mask, shifted by `sub` quarter pixels.
pub fn clip_key(clip: &ClipPath, sub: [u8; 2]) -> vector::MaskKey {
    vector::clip_key(&clip.parts, &clip.transform, sub)
}

/// A clip path's mask: its parts' coverage combined in order, over the union of their bounds, drawn through its
/// transform's linear part shifted by `sub` quarter pixels, positioned as [`path_mask`]'s.
pub fn clip_mask(clip: &ClipPath, sub: [u8; 2]) -> GlyphMask {
    let mut scratch = MaskScratch::default();
    clip_mask_with(clip, sub, &mut scratch);
    scratch.mask
}

/// [`clip_mask`] in `scratch`, which holds the mask until the next.
pub fn clip_mask_with<'a>(clip: &ClipPath, sub: [u8; 2], scratch: &'a mut MaskScratch) -> &'a GlyphMask {
    let t = &clip.transform;
    let empty = |m: &GlyphMask| m.w == 0 || m.h == 0;
    if let [part] = &clip.parts[..]
        && part.is_plain()
    {
        // The part's mask is the clip's, or nothing when it covers nothing.
        path_mask_with(&part.path, t, &PathStyle::Fill(part.rule), sub, scratch);
        if empty(&scratch.mask) {
            scratch.mask.cov.clear();
            (scratch.mask.x, scratch.mask.y, scratch.mask.w, scratch.mask.h) = (0, 0, 0, 0);
        }
        return &scratch.mask;
    }
    // Each part's mask, swapped out of the one `path_mask_with` fills so that both keep their memory.
    let n = clip.parts.len();
    if scratch.parts.len() < n {
        scratch.parts.resize_with(n, GlyphMask::default);
    }
    for (i, part) in clip.parts.iter().enumerate() {
        path_mask_with(&part.path, t, &PathStyle::Fill(part.rule), sub, scratch);
        std::mem::swap(&mut scratch.mask, &mut scratch.parts[i]);
    }
    let MaskScratch { parts, mask, .. } = scratch;
    let masks = &parts[..n];
    let bounds = masks
        .iter()
        .filter(|m| !empty(m))
        .map(|m| (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    mask.cov.clear();
    let Some((x0, y0, x1, y1)) = bounds else {
        (mask.x, mask.y, mask.w, mask.h) = (0, 0, 0, 0);
        return mask;
    };
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    mask.cov.resize(w * h, 0.0);
    for (part, m) in clip.parts.iter().zip(masks) {
        let (dx, dy) = ((m.x - x0) as usize, (m.y - y0) as usize);
        for row in 0..h {
            let inside = row >= dy && row < dy + m.h;
            for (col, c) in mask.cov[row * w..][..w].iter_mut().enumerate() {
                let v = if inside && col >= dx && col < dx + m.w {
                    m.cov[(row - dy) * m.w + col - dx]
                } else {
                    0.0
                };
                let v = if part.inverted { 1.0 - v } else { v };
                *c = part.op.apply(*c, v * part.alpha);
            }
        }
    }
    (mask.x, mask.y, mask.w, mask.h) = (x0, y0, w, h);
    mask
}

/// Fills or strokes `path` drawn through `t`'s linear part, shifted by `sub` quarter pixels, into a mask
/// positioned relative to the origin [`snap_path`] gives.
pub fn path_mask(path: &Path, t: &Transform, style: &PathStyle, sub: [u8; 2]) -> GlyphMask {
    let mut scratch = MaskScratch::default();
    path_mask_with(path, t, style, sub, &mut scratch);
    scratch.mask
}

/// What [`path_mask_with`] and [`clip_mask_with`] work in and leave their mask in, kept from mask to mask so that making one allocates
/// nothing once they've grown to the biggest.
#[derive(Debug, Default)]
pub struct MaskScratch {
    polys: Polylines,
    lines: Polylines,
    dashes: Polylines,
    acc: Vec<f32>,
    mask: GlyphMask,
    /// A clip's parts' masks, for [`clip_mask_with`] to combine.
    parts: Vec<GlyphMask>,
}

/// [`path_mask`] in `scratch`, which holds the mask until the next.
pub fn path_mask_with<'a>(
    path: &Path,
    t: &Transform,
    style: &PathStyle,
    sub: [u8; 2],
    scratch: &'a mut MaskScratch,
) -> &'a GlyphMask {
    let MaskScratch {
        polys,
        lines,
        dashes,
        acc,
        mask,
        ..
    } = scratch;
    let t = [t[0], t[1], t[2], t[3], f32::from(sub[0]) / 4.0, f32::from(sub[1]) / 4.0];
    // Polygons to fill: every subpath of a fill (fills close them), the outlines of a stroke.
    polys.clear();
    let rule = match style {
        PathStyle::Fill(rule) => {
            flatten(path, &t, &t, polys);
            *rule
        }
        PathStyle::Stroke(s) => {
            lines.clear();
            flatten(path, &t, &vector::IDENTITY, lines);
            let lines = match &s.dash {
                Some(d) => {
                    dashes.clear();
                    vector::dash(lines, d, dashes);
                    &*dashes
                }
                None => &*lines,
            };
            stroke(lines, s, max_scale(&t), polys);
            // Turned the same way, so where the pieces overlap they add instead of cancelling.
            for i in 0..polys.len() {
                let p = polys.get_mut(i);
                for q in p.iter_mut() {
                    *q = vector::apply(&t, *q);
                }
                if signed_area(p) < 0.0 {
                    p.reverse();
                }
            }
            FillRule::NonZero
        }
    };
    mask.cov.clear();
    (mask.x, mask.y, mask.w, mask.h) = (0, 0, 0, 0);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in polys.points() {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    if !(x0 < x1 && y0 < y1) {
        return mask;
    }
    let (mx, my) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
    let w = ((x1.ceil() as i32 - mx + 2) as usize).min(MAX_PATH_MASK);
    let h = ((y1.ceil() as i32 - my + 1) as usize).min(MAX_PATH_MASK);
    // Two spare columns, so what's cut off at the right still ends each row's sum within the row.
    let aw = w + 2;
    acc.clear();
    acc.resize(aw * h + 2, 0.0);
    let right = w as f32;
    for (poly, _) in polys.iter() {
        let n = poly.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let a = [(a[0] - mx as f32).min(right), a[1] - my as f32];
            let b = [(b[0] - mx as f32).min(right), b[1] - my as f32];
            accumulate_line(acc, aw, h, a, b);
        }
    }
    let mut sum = 0.0;
    let cov = &mut mask.cov;
    cov.reserve(w * h);
    for (i, &d) in acc[..aw * h].iter().enumerate() {
        sum += d;
        if i % aw < w {
            cov.push(match rule {
                FillRule::NonZero => sum.abs().min(1.0),
                FillRule::EvenOdd => {
                    let s = sum.abs() % 2.0;
                    if s > 1.0 { 2.0 - s } else { s }
                }
            });
        }
    }
    (mask.x, mask.y, mask.w, mask.h) = (mx, my, w, h);
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paths snap as floor and round would have them, at every quarter, at the edges of each, and far out.
    #[test]
    fn paths_snap_as_floor_and_round_would() {
        let reference = |v: f32| {
            let o = v.floor();
            let sub = ((v - o) * 4.0).round() as u8;
            if sub == 4 { (o + 1.0, 0) } else { (o, sub) }
        };
        let mut values = vec![
            0.0,
            -0.0,
            0.125 - 2f32.powi(-27),
            1e7,
            -1e7,
            8_388_607.5,
            -8_388_607.5,
            1e9,
            -1e9,
        ];
        for whole in [-70_000i32, -3, -1, 0, 1, 2, 999, 70_000] {
            for eighth in 0..8 {
                let v = whole as f32 + eighth as f32 / 8.0;
                values.extend([v, v.next_up(), v.next_down()]);
            }
        }
        let mut x = 0x9e37_79b9u32;
        for _ in 0..100_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            values.push(f32::from_bits(x));
        }
        for v in values.into_iter().filter(|v| v.is_finite()) {
            let (ox, oy, sub) = snap_path(&[1.0, 0.0, 0.0, 1.0, v, -v]);
            let (rx, sx) = reference(v);
            let (ry, sy) = reference(-v);
            assert_eq!((ox, oy, sub), (rx, ry, [sx, sy]), "{v}");
        }
    }

    #[test]
    fn glyphs_snap_to_the_nearest_quarter_pixel() {
        // As whole pixels and the quarter past them, rounded up past an eighth short of the next pixel.
        let old = |x: f32| {
            let ox = x.floor();
            let sub = ((x - ox) * 4.0 + 0.5).floor() as u8;
            if sub == 4 { (ox + 1.0, 0) } else { (ox, sub) }
        };
        for i in -40_000..40_000 {
            for x in [i as f32 * 0.0625, i as f32 * 0.37 + 0.001, i as f32 * 25.123] {
                let (sx, sy, sub) = snap_glyph(x, x);
                assert_eq!((sx, sub), old(x), "{x}");
                assert_eq!(sy, (x + 0.5).floor(), "{x}");
            }
        }
        assert_eq!(snap_glyph(2.874, 0.0), (2.0, 0.0, 3));
        assert_eq!(snap_glyph(2.876, 0.0), (3.0, 0.0, 0));
        assert_eq!(snap_glyph(-0.1, -0.5), (0.0, 0.0, 0));
        assert_eq!(snap_glyph(-0.3, 0.0), (-1.0, 0.0, 3));
    }

    #[test]
    fn floor_i32_is_floor_px_converted() {
        let mut xs = vec![
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            0.0,
            -0.0,
            2_147_483_648.0,
            -2_147_483_648.0,
            -2_147_483_904.0,
            2_147_483_520.0,
            -2_147_483_520.0,
            1e10,
            -1e10,
            0.99999994,
            -0.99999994,
        ];
        // Every quarter of an eighth of a pixel across a page, and the floats either side of each.
        for k in -(1 << 21)..(1 << 21) {
            let x = k as f32 / 32.0;
            xs.extend([x, x.next_up(), x.next_down()]);
        }
        for x in xs {
            assert_eq!(floor_i32(x), floor_px(x) as i32, "{x}");
        }
    }

    #[test]
    fn round_px_rounds_as_f32_round() {
        let mut xs = vec![
            0.0,
            -0.0,
            0.5,
            -0.5,
            1.5,
            -1.5,
            2.5,
            0.49999997,
            -0.49999997,
            8_388_607.5,
            -8_388_607.5,
            8_388_608.0,
            1e10,
            -1e10,
            f32::MAX,
            f32::MIN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE,
        ];
        xs.extend((-40_000..40_000).map(|i| i as f32 * 0.0137));
        xs.extend((0..2000).map(|i| f32::from_bits(0x4AFF_FF00 + i)));
        for x in xs {
            assert_eq!(round_px(x).to_bits(), x.round().to_bits(), "{x}");
        }
        assert!(round_px(f32::NAN).is_nan());
    }

    /// A straight edge's coverage is the area of the pixel's square inside it, at any angle and distance, to
    /// within what 256 × 256 samples of the square can tell; along an axis it's `0.5 - d`, as before.
    #[test]
    fn edge_coverage_is_the_area_inside_a_straight_edge() {
        let n = 256;
        for k in 0..24 {
            let angle = k as f32 * std::f32::consts::TAU / 24.0 + 0.1;
            let normal = [angle.cos(), angle.sin()];
            for step in -10..=10 {
                let d = step as f32 * 0.09;
                let mut inside = 0;
                for i in 0..n {
                    for j in 0..n {
                        let (x, y) = ((i as f32 + 0.5) / n as f32 - 0.5, (j as f32 + 0.5) / n as f32 - 0.5);
                        // A point is inside when it's on the inner side of the edge: its distance along the
                        // normal is less than the center's distance to the edge says.
                        if x * normal[0] + y * normal[1] + d < 0.0 {
                            inside += 1;
                        }
                    }
                }
                let area = inside as f32 / (n * n) as f32;
                let cov = edge_coverage(d, normal);
                assert!((cov - area).abs() < 0.01, "angle {angle}, d {d}: {cov} against {area}");
            }
        }
        for d in [-0.7, -0.5, -0.2, 0.0, 0.3, 0.5, 0.9] {
            for n in [[1.0, 0.0], [0.0, -1.0]] {
                assert_eq!(edge_coverage(d, n), (0.5 - d).clamp(0.0, 1.0), "{d} {n:?}");
            }
        }
    }
}
