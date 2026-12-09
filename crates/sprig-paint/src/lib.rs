//! Sprig's paint: the display list and the CPU reference renderer.
//!
//! [`build`] walks a [`LayoutResult`] in paint order and emits a flat [`DisplayList`]: rounded-rect fills
//! (solid or gradient), borders, box shadows, glyph runs, clips, opacity layers, and the slots of `canvas`
//! elements, where the host draws its own content between Sprig's. Every renderer draws the same list;
//! [`cpu::render`] is the reference the GPU renderer is checked against.
//!
//! What a page draws from outside its markup (the Lottie animations of its `lottie` elements, and the clock they
//! play by) comes in as [`Media`].

mod clip;
pub mod cpu;
mod delta;
pub mod lottie;
mod splice;
mod svg;
pub mod vector;

pub use delta::{FrameDelta, Mirror};
pub use splice::{slide, splice};
pub use sprig_dom::NodeId;
pub use sprig_image;

use sprig_hash::FastMap;
use std::ops::Range;
use std::sync::Arc;

use sprig_dom::{Atom, Atoms, Tree};
pub use sprig_layout::RRect;
use sprig_layout::{BoxLayout, Held, InlineSpan, Item, LayoutResult, Rect, TextLayout};
use sprig_style::Styles;
use sprig_style::computed::{
    BorderStyle, ClipPathValue, ComputedStyle, Decoration, DecorationStyle, ImageRendering, Isolation, MaskValue,
    ObjectFit, Overflow, ScrollbarWidth, TextOverflow, UserSelect, Visibility,
};
use sprig_style::transition::{Animatable, Track};
use sprig_style::values::{
    BG_ORIGIN, BgImage, BgRepeat, BgSize, Color, Gradient, GradientKind, Length, LengthCtx, RadialSize, TransformFn,
};
use sprig_text::{FontId, Line, Paragraph, ParagraphParams, TextAlign, TextEngine};

/// A gradient color stop: offset along the gradient (0 to 1) and color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub offset: f32,
    pub color: Color,
}

/// How a gradient goes on past its ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    /// The end colors carry on.
    Pad,
    /// It runs back and forth.
    Reflect,
    /// It starts over.
    Repeat,
}

/// What a [`Cmd::Path`] is painted with. A gradient is shared, so that the commands stay small enough to copy
/// quickly, and moving or scaling one leaves its gradient as it is (it's in the path's own coordinates).
#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    Solid(Color),
    Gradient(Arc<PathGradient>),
}

impl Brush {
    /// A gradient made in the command's coordinates, for a path drawn through `transform`.
    pub fn gradient(mut g: PathGradient, transform: &vector::Transform) -> Brush {
        g.to_unit = vector::concat(&g.to_unit, transform);
        Brush::Gradient(Arc::new(g))
    }
}

/// A gradient across a path, as SVG paints one.
#[derive(Clone, Debug, PartialEq)]
pub struct PathGradient {
    /// From the coordinates it's made in to the gradient's unit space, where a linear gradient runs along x from 0
    /// to 1 and a radial one from its focal point out to the unit circle. Made in the command's coordinates (the
    /// page's, inside any open transforms), and in a [`Brush`], the path's own (before its command's transform).
    pub to_unit: vector::Transform,
    /// A radial gradient's focal point in unit space, inside the unit circle; `None` for a linear gradient.
    pub focal: Option<vector::Point>,
    pub spread: Spread,
    /// At least two.
    pub stops: Arc<[Stop]>,
}

impl PathGradient {
    /// From the command's coordinates to unit space, for a [`Brush`]'s gradient on a path drawn through
    /// `transform`; `None` when `transform` flattens everything (so there's nothing to paint).
    pub fn to_unit_through(&self, transform: &vector::Transform) -> Option<vector::Transform> {
        Some(vector::concat(&self.to_unit, &vector::invert(transform)?))
    }

    /// A linear gradient from `p1` to `p2`, in coordinates `to_cmd` maps to the command's; `None` when its ends
    /// meet or `to_cmd` flattens everything.
    pub fn linear(
        p1: vector::Point,
        p2: vector::Point,
        to_cmd: &vector::Transform,
        spread: Spread,
        stops: Arc<[Stop]>,
    ) -> Option<PathGradient> {
        let inv = vector::invert(to_cmd)?;
        let ([x1, y1], [dx, dy]) = (p1, [p2[0] - p1[0], p2[1] - p1[1]]);
        let l2 = dx * dx + dy * dy;
        if l2.is_nan() || l2 <= 0.0 {
            return None;
        }
        let to = [
            dx / l2,
            -dy / l2,
            dy / l2,
            dx / l2,
            -(dx * x1 + dy * y1) / l2,
            (dy * x1 - dx * y1) / l2,
        ];
        Some(PathGradient {
            to_unit: vector::concat(&to, &inv),
            focal: None,
            spread,
            stops,
        })
    }

    /// A radial gradient: the circle at `center` with radius `r`, seen from `focal`, in coordinates `to_cmd` maps to
    /// the command's. A focal point on or past the circle is pulled just inside it, as SVG 1.1 does. `None` for
    /// a radius that isn't positive or a `to_cmd` that flattens everything.
    pub fn radial(
        center: vector::Point,
        r: f32,
        focal: vector::Point,
        to_cmd: &vector::Transform,
        spread: Spread,
        stops: Arc<[Stop]>,
    ) -> Option<PathGradient> {
        let inv = vector::invert(to_cmd)?;
        if r.is_nan() || r <= 0.0 {
            return None;
        }
        let [cx, cy] = center;
        let (mut ux, mut uy) = ((focal[0] - cx) / r, (focal[1] - cy) / r);
        let d = ux.hypot(uy);
        if d > 0.99 {
            (ux, uy) = (ux * 0.99 / d, uy * 0.99 / d);
        }
        let to = [1.0 / r, 0.0, 0.0, 1.0 / r, -cx / r, -cy / r];
        Some(PathGradient {
            to_unit: vector::concat(&to, &inv),
            focal: Some([ux, uy]),
            spread,
            stops,
        })
    }

    /// Where the point `p` (in the command's coordinates) falls along the gradient, spread applied: 0 to 1 for
    /// reflect and repeat, unbounded for pad (the stops clamp it).
    pub fn t(&self, p: vector::Point) -> f32 {
        let [qx, qy] = vector::apply(&self.to_unit, p);
        let t = match self.focal {
            None => qx,
            Some([fx, fy]) => {
                // Out along the ray from the focal point: t is how far `q` is toward the circle.
                let (dx, dy) = (qx - fx, qy - fy);
                let a = dx * dx + dy * dy;
                let b = fx * dx + fy * dy;
                let c = fx * fx + fy * fy - 1.0;
                let s = (-b + (b * b - a * c).max(0.0).sqrt()) / a;
                if a > 0.0 && s > 0.0 { 1.0 / s } else { 0.0 }
            }
        };
        match self.spread {
            Spread::Pad => t,
            Spread::Repeat => t - t.floor(),
            Spread::Reflect => {
                let m = t.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
        }
    }
}

/// How a side of a [`Cmd::Border`] is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    /// Dashes three widths long, as far apart, from the corner.
    Dashed,
    /// Round dots a width across, their centers half a width in from the outer edge: one at each end of the side
    /// and a whole number of steps of about two widths between.
    Dotted,
}

/// A color as straight-alpha RGBA8, red in the low byte (WGSL's `unpack4x8unorm`): what the GPU renderer
/// draws every color with, and how a [`Cmd::Border`] keeps its four, a quarter of the room of [`Color`]s.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba8(pub u32);

impl Rgba8 {
    /// `c` with each channel rounded to the nearest 255th (half to even) by adding 2^23, which leaves the
    /// rounded value in the low bits of the float: no cast, so the four channels stay side by side in one
    /// register. A NaN is taken as 0.
    #[inline]
    #[expect(clippy::manual_clamp, reason = "`clamp` keeps a NaN, `max` makes it 0")]
    pub fn pack(c: Color) -> Rgba8 {
        // Each channel by hand: an array's `map` goes through machinery the optimizer doesn't always see through.
        let byte = |v: f32| (v.max(0.0).min(1.0) * 255.0 + 8_388_608.0).to_bits() & 0xff;
        Rgba8(byte(c.r) | (byte(c.g) << 8) | (byte(c.b) << 16) | (byte(c.a) << 24))
    }

    /// Four colors packed.
    #[inline]
    pub fn pack4(c: [Color; 4]) -> [Rgba8; 4] {
        [
            Rgba8::pack(c[0]),
            Rgba8::pack(c[1]),
            Rgba8::pack(c[2]),
            Rgba8::pack(c[3]),
        ]
    }

    /// The color, each channel a 255th.
    #[inline]
    pub fn color(self) -> Color {
        let ch = |shift: u32| ((self.0 >> shift) & 0xff) as f32 / 255.0;
        Color {
            r: ch(0),
            g: ch(8),
            b: ch(16),
            a: ch(24),
        }
    }

    /// Whether it's wholly transparent.
    #[inline]
    pub fn is_transparent(self) -> bool {
        self.0 >> 24 == 0
    }
}

/// What a fill is painted with.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    Linear {
        start: [f32; 2],
        end: [f32; 2],
        stops: Arc<[Stop]>,
        /// The stops, from the first to the last, repeat along the gradient both ways.
        repeat: bool,
        /// The gradient is drawn in this tile, `start` and `end` placed in its first.
        tile: Option<Tile>,
    },
    Radial {
        center: [f32; 2],
        radius: [f32; 2],
        stops: Arc<[Stop]>,
        repeat: bool,
        tile: Option<Tile>,
    },
    /// Around `center` clockwise, from `from` radians (0 points up), its stops at fractions of a turn.
    Conic {
        center: [f32; 2],
        from: f32,
        stops: Arc<[Stop]>,
        repeat: bool,
        tile: Option<Tile>,
    },
}

/// A tile a gradient is drawn in, as a background layer's: from `origin`, `size` big, repeated on each axis
/// whose `repeat` is set and drawn once on the others, with nothing past it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub repeat: [bool; 2],
}

impl Tile {
    /// Point `p` brought into the first tile on each axis that repeats, or `None` when it's past the tile on an
    /// axis that doesn't (paint.wgsl `tiled`).
    pub fn place(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let mut q = p;
        for k in 0..2 {
            let d = p[k] - self.origin[k];
            if self.repeat[k] {
                q[k] = self.origin[k] + d - self.size[k] * (d / self.size[k]).floor();
            } else if !(d >= 0.0 && d < self.size[k]) {
                return None;
            }
        }
        Some(q)
    }
}

/// A positioned glyph of a [`Cmd::Glyphs`] run: its origin on the baseline, in pixels from the run's origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlyphPos {
    pub glyph: u32,
    pub x: f32,
    pub y: f32,
}

/// Where a [`Cmd::Glyphs`] run's glyphs are in its list's [`DisplayList::glyphs`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GlyphRun {
    pub start: u32,
    pub end: u32,
}

impl GlyphRun {
    /// The run's glyphs' indices in [`DisplayList::glyphs`].
    #[inline]
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// How many glyphs it has.
    #[inline]
    pub fn len(self) -> usize {
        (self.end - self.start) as usize
    }

    /// Whether it has none.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// A clip to vector shapes, for [`Cmd::PushClipPath`]: its parts' coverage, combined in order.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPath {
    /// The shapes, in the clip's units. The clip reaches as far as the union of their bounds.
    pub parts: Arc<[ClipPart]>,
    /// From the clip's units to the page's, as a [`Cmd::Path`]'s.
    pub transform: vector::Transform,
}

/// One shape of a [`ClipPath`], and how its coverage combines with that of the parts before it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPart {
    /// The shape, filled by `rule`.
    pub path: Arc<vector::Path>,
    pub rule: vector::FillRule,
    pub op: ClipOp,
    /// Whether it covers what the shape doesn't (within the clip's bounds).
    pub inverted: bool,
    /// Its coverage's scale, from 0 to 1. A part at 0 only widens the clip's bounds.
    pub alpha: f32,
}

impl ClipPart {
    /// A shape that adds what it covers.
    pub fn new(path: Arc<vector::Path>, rule: vector::FillRule) -> ClipPart {
        ClipPart {
            path,
            rule,
            op: ClipOp::Union,
            inverted: false,
            alpha: 1.0,
        }
    }

    /// Whether it simply adds what it covers.
    pub fn is_plain(&self) -> bool {
        self.op == ClipOp::Union && !self.inverted && self.alpha == 1.0
    }
}

/// How a [`ClipPart`]'s coverage `m` combines with the coverage `c` so far (0 before the first part).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipOp {
    /// The larger of the two: `max(c, m)`.
    Union,
    /// What it covers is taken away: `c * (1 - m)`.
    Subtract,
    /// The smaller of the two: `min(c, m)`.
    Intersect,
    /// `|c - m|`.
    Difference,
}

impl ClipOp {
    /// `c` combined with `m`.
    pub fn apply(self, c: f32, m: f32) -> f32 {
        match self {
            ClipOp::Union => c.max(m),
            ClipOp::Subtract => c * (1.0 - m),
            ClipOp::Intersect => c.min(m),
            ClipOp::Difference => (c - m).abs(),
        }
    }
}

// Commands are pushed, moved and compared on every rebuild, and past 128 bytes each copy is a call to `memcpy`.
const _: () = assert!(size_of::<Cmd>() <= 128);

/// One drawing command.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Fill {
        shape: RRect,
        paint: Paint,
    },
    /// The ring between `outer` and `outer` inset by `widths`, each side in its own color and dashes. Its colors
    /// are kept as the GPU draws them, in 255ths.
    Border {
        outer: RRect,
        widths: [f32; 4],
        colors: [Rgba8; 4],
        dash: [Dash; 4],
    },
    /// An outer box shadow: `shape` blurred by a gaussian of `sigma`, not drawn inside `clip_out`.
    Shadow {
        shape: RRect,
        color: Color,
        sigma: f32,
        clip_out: RRect,
    },
    /// An inset box shadow: inside `shape`, everywhere outside the blurred `hole`.
    InsetShadow {
        shape: RRect,
        hole: RRect,
        color: Color,
        sigma: f32,
    },
    Glyphs {
        font: FontId,
        size: f32,
        color: Color,
        /// Horizontal shear for synthetic italics: x offset per pixel above the baseline.
        skew: f32,
        /// The standard deviation, in pixels, of a Gaussian blur over its glyphs (a text shadow's); 0 for sharp.
        blur: f32,
        /// Where its glyphs are placed from, in page pixels, snapped to the nearest pixel when drawn (see
        /// [`cpu::snap_glyph_at`]): the same run anywhere draws the same pixels, moved.
        origin: [f32; 2],
        /// Its glyphs, in the list's [`DisplayList::glyphs`]: all of a list's glyphs are in one buffer.
        glyphs: GlyphRun,
    },
    PushClip(RRect),
    /// Clips what comes until the matching [`Cmd::PopClip`] to vector shapes, inside the clips around it.
    PushClipPath(ClipPath),
    PopClip,
    /// Draws what comes until the matching [`Cmd::PopLayer`] into a layer of its own, composited at `opacity`
    /// (`isolation: isolate`): an offscreen pass, so keep these few.
    PushLayer {
        opacity: f32,
    },
    PopLayer,
    /// Multiplies the alpha of everything drawn until the matching [`Cmd::PopOpacity`] by `opacity`, inside the
    /// ones around it: an element's `opacity`, by default. Unlike a layer it needs no pass of its own, but what
    /// overlaps inside shows through.
    PushOpacity {
        opacity: f32,
    },
    PopOpacity,
    /// Masks what comes between the matching [`Cmd::MaskContent`] and [`Cmd::PopMask`] by what comes before
    /// `MaskContent`: each pixel shows as much as the mask's alpha there, or its luminance (times its alpha),
    /// or one minus that when inverted. Both are drawn in layers, composited with the page's clips at the time
    /// they were drawn.
    PushMask {
        luminance: bool,
        inverted: bool,
    },
    /// Ends a mask's drawing and starts what it masks.
    MaskContent,
    PopMask,
    /// What comes until the matching [`Cmd::PopTransform`] is drawn through this transform, from its own
    /// coordinates to those of the enclosing transform (the page's, outside any). Clips pushed inside are in its
    /// coordinates too; layers stay in the page's.
    PushTransform(vector::Transform),
    PopTransform,
    /// A vector path, filled or stroked with a color or a gradient, drawn through `transform` (from the path's
    /// units to the page's).
    Path {
        path: Arc<vector::Path>,
        transform: vector::Transform,
        style: vector::PathStyle,
        brush: Brush,
    },
    /// An image, its whole drawn in `tile` (repeated on the axes it repeats, drawn once on the others), showing
    /// only inside `shape`: an `img`'s content box, or a background's area. Through a transform, it's drawn
    /// in the transform's coordinates. Blended between its pixels when `smooth`, or else (drawn bigger than it
    /// is) each pixel a square of its color. See [`cpu::image_sampling`] for how it's sampled.
    Image {
        image: Arc<sprig_image::Image>,
        tile: Tile,
        shape: RRect,
        smooth: bool,
    },
    /// A `canvas` element's content box, where the host draws (a game view, a 3D model, video) after what came
    /// before and under what comes after, inside the clips and layers that are open.
    Host {
        node: NodeId,
        shape: RRect,
    },
    /// A registered effect drawn over an element (`effect: name`), at the list's time: around `shape`, its
    /// border box, and no further out than its reach. `scale` is the list's pixels per page pixel, which the
    /// effect's own lengths are in (see [`DisplayList::scaled`]).
    Effect {
        node: NodeId,
        shape: RRect,
        scale: f32,
        call: Arc<sprig_fx::effect::Call>,
    },
}

/// A page's drawing commands, in order. Two lists are equal when they draw the same: their glyph runs' glyphs
/// are compared, not where they are in [`DisplayList::glyphs`].
#[derive(Clone, Debug)]
pub struct DisplayList {
    pub size: (f32, f32),
    /// The canvas color under everything: the root's background, or the body's, or white.
    pub canvas: Color,
    pub cmds: Vec<Cmd>,
    /// The glyphs of every [`Cmd::Glyphs`] run, each run's in a [`GlyphRun`] of them; after a [`patch`], some
    /// may be in none.
    pub glyphs: Vec<GlyphPos>,
    /// The time it's drawn at, seconds on the document's clock: what its `tracks` are evaluated at. Moving it
    /// animates them without building or patching the list again.
    pub time: f64,
    /// The running transitions, as [`Media::tracks`] had them when the list was built or patched.
    pub tracks: Vec<Track>,
    /// The commands the transitions change, in order, each with its track (in `tracks`): a background's fill
    /// or a border (its color), a layer (its opacity), a glyph run or a text decoration's fill (its color). A
    /// renderer draws such a command with the track's value at `time` in place of the color or opacity it has.
    pub animated: Vec<(u32, u32)>,
}

impl Default for DisplayList {
    /// An empty white page of no size.
    fn default() -> DisplayList {
        DisplayList {
            size: (0.0, 0.0),
            canvas: Color::WHITE,
            cmds: Vec::new(),
            glyphs: Vec::new(),
            time: 0.0,
            tracks: Vec::new(),
            animated: Vec::new(),
        }
    }
}

impl PartialEq for DisplayList {
    fn eq(&self, other: &Self) -> bool {
        let same_cmd = |(a, b): (&Cmd, &Cmd)| match (a, b) {
            (Cmd::Glyphs { glyphs: x, .. }, Cmd::Glyphs { glyphs: y, .. }) => {
                let mut a = a.clone();
                if let Cmd::Glyphs { glyphs, .. } = &mut a {
                    *glyphs = *y;
                }
                a == *b && self.run(*x) == other.run(*y)
            }
            _ => a == b,
        };
        self.size == other.size
            && self.canvas == other.canvas
            && self.time == other.time
            && self.tracks == other.tracks
            && self.animated == other.animated
            && self.cmds.len() == other.cmds.len()
            && self.cmds.iter().zip(&other.cmds).all(same_cmd)
    }
}

impl DisplayList {
    /// The glyphs of a [`Cmd::Glyphs`] run of this list.
    #[inline]
    pub fn run(&self, run: GlyphRun) -> &[GlyphPos] {
        &self.glyphs[run.range()]
    }

    /// The same page at `s` device pixels per CSS pixel.
    pub fn scaled(&self, s: f32) -> DisplayList {
        DisplayList {
            size: (self.size.0 * s, self.size.1 * s),
            canvas: self.canvas,
            cmds: self.cmds.iter().map(|c| c.scaled(s)).collect(),
            glyphs: self.glyphs.iter().map(|&g| scaled_glyph(g, s)).collect(),
            time: self.time,
            tracks: self.tracks.iter().map(|t| t.scaled(s)).collect(),
            animated: self.animated.clone(),
        }
    }

    /// Makes this list, [`scaled`](Self::scaled) from `from` by `s` before `from` was patched, `from` scaled
    /// again, given the commands the patch changed (as [`patch`] returns them): only those are copied.
    pub fn patch_scaled(&mut self, from: &DisplayList, changed: &[Range<usize>], s: f32) {
        // A patch only adds glyphs, after the ones runs it didn't change keep.
        self.glyphs.resize(from.glyphs.len(), GlyphPos::default());
        for i in changed.iter().flat_map(|r| r.clone()) {
            let cmd = &from.cmds[i];
            if let Cmd::Glyphs { glyphs, .. } = cmd {
                for k in glyphs.range() {
                    self.glyphs[k] = scaled_glyph(from.glyphs[k], s);
                }
            }
            self.cmds[i] = cmd.scaled(s);
        }
        self.canvas = from.canvas;
        self.size = (from.size.0 * s, from.size.1 * s);
        self.time = from.time;
        self.tracks.clear();
        self.tracks.extend(from.tracks.iter().map(|t| t.scaled(s)));
        self.animated.clone_from(&from.animated);
    }

    /// Makes this list, [`scaled`](Self::scaled) from `from` by `s` before `from` was spliced, `from` scaled
    /// again, given the splice: what was cut goes, and only what was added or changed is copied.
    pub fn splice_scaled(&mut self, from: &DisplayList, edit: &Splice, s: f32) {
        edit.apply(&mut self.cmds, |i| from.cmds[i].scaled(s));
        for i in edit.changed.iter().flat_map(|r| r.clone()) {
            self.cmds[i] = from.cmds[i].scaled(s);
        }
        // New runs' glyphs are after the ones the runs that stayed keep.
        self.glyphs.resize(from.glyphs.len(), GlyphPos::default());
        for i in edit.added.iter().chain(&edit.changed).flat_map(|r| r.clone()) {
            if let Cmd::Glyphs { glyphs, .. } = &from.cmds[i] {
                for k in glyphs.range() {
                    self.glyphs[k] = scaled_glyph(from.glyphs[k], s);
                }
            }
        }
        self.canvas = from.canvas;
        self.size = (from.size.0 * s, from.size.1 * s);
        self.time = from.time;
        self.tracks.clear();
        self.tracks.extend(from.tracks.iter().map(|t| t.scaled(s)));
        self.animated.clone_from(&from.animated);
    }
}

/// How a display list changed when a scroll container's children slid into and out of view ([`slide`]):
/// commands taken out, others put in, and some changed in place, every other command the same. A renderer that
/// kept what it drew of the list before can draw this one by dropping what was cut and drawing only what was
/// added, rather than the whole list again. Every range cut or added only draws, or groups draws under
/// transforms it opens and closes itself ([`Cmd::draw_in_groups`]): none opens or closes a clip, layer or mask,
/// and none is a canvas.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Splice {
    cut: Vec<Range<usize>>,
    added: Vec<Range<usize>>,
    changed: Vec<Range<usize>>,
}

impl Splice {
    /// The commands taken out, as indices into the list before: in order, none empty, none touching the next.
    pub fn cut(&self) -> &[Range<usize>] {
        &self.cut
    }

    /// The commands put in, as indices into the list now: in order, none empty, none touching the next.
    pub fn added(&self) -> &[Range<usize>] {
        &self.added
    }

    /// The commands changed in place, as indices into the list now, merged and in order (as [`patch`] returns
    /// them).
    pub fn changed(&self) -> &[Range<usize>] {
        &self.changed
    }

    /// Adds `more` (indices into the list now) to what changed in place, merging them.
    pub fn change(&mut self, more: &[Range<usize>]) {
        self.changed.extend_from_slice(more);
        self.changed.sort_unstable_by_key(|r| r.start);
        let mut n = 0;
        for k in 0..self.changed.len() {
            let r = self.changed[k].clone();
            if n > 0 && r.start <= self.changed[n - 1].end {
                self.changed[n - 1].end = self.changed[n - 1].end.max(r.end);
            } else {
                self.changed[n] = r;
                n += 1;
            }
        }
        self.changed.truncate(n);
    }

    /// How many commands the list had before, given how many it has now.
    pub fn len_before(&self, now: usize) -> usize {
        let count = |r: &[Range<usize>]| r.iter().map(|r| r.len()).sum::<usize>();
        now + count(&self.cut) - count(&self.added)
    }

    /// Where command `i` of the list before is in the list now, or `None` when it was cut.
    pub fn moved(&self, i: usize) -> Option<usize> {
        let mut gone = 0;
        for r in &self.cut {
            if r.start > i {
                break;
            }
            if r.contains(&i) {
                return None;
            }
            gone += r.len();
        }
        // Its place among what stayed, then past what was added before it.
        let mut at = i - gone;
        for r in &self.added {
            if r.start > at {
                break;
            }
            at += r.len();
        }
        Some(at)
    }

    /// Where command `i` of the list now was in the list before, or `None` when it was added.
    pub fn was(&self, i: usize) -> Option<usize> {
        let mut at = i;
        for r in &self.added {
            if r.start > i {
                break;
            }
            if r.contains(&i) {
                return None;
            }
            at -= r.len();
        }
        // Past what was cut before it.
        for r in &self.cut {
            if r.start > at {
                break;
            }
            at += r.len();
        }
        Some(at)
    }

    /// Splices `items`, parallel to the list before, to be parallel to the list now: what was cut goes, and
    /// `new(i)` makes item `i` of what was added.
    pub fn apply<T>(&self, items: &mut Vec<T>, mut new: impl FnMut(usize) -> T) {
        let mut k = 0;
        let mut c = 0;
        items.retain(|_| {
            while c < self.cut.len() && self.cut[c].end <= k {
                c += 1;
            }
            let out = self.cut.get(c).is_some_and(|r| r.start <= k);
            k += 1;
            !out
        });
        // The added from the first: with those before it in, each goes where it is now.
        items.reserve(self.added.iter().map(|r| r.len()).sum());
        for r in &self.added {
            items.splice(r.start..r.start, r.clone().map(&mut new));
        }
    }
}

impl DisplayList {
    /// The same page with every transform that only moves by whole pixels (a group's, a scroll container's)
    /// folded into what it draws: what's drawn, in the page's coordinates as far as each command can be, and
    /// inside any other transform, in that one's. For reading where things are, as a renderer would draw them:
    /// its commands are where they'd be drawn, its colors as built (no transition is tied to them).
    pub fn flattened(&self) -> DisplayList {
        let mut cmds = Vec::with_capacity(self.cmds.len());
        // How far what comes is moved, and for each open transform, whether it was folded and the move outside.
        let mut by = [0.0f32; 2];
        let mut open: Vec<(bool, [f32; 2])> = Vec::new();
        for c in &self.cmds {
            match c {
                Cmd::PushTransform(t) if vector::is_translation(t) && t[4].fract() == 0.0 && t[5].fract() == 0.0 => {
                    open.push((true, by));
                    by = [by[0] + t[4], by[1] + t[5]];
                }
                Cmd::PushTransform(t) => {
                    open.push((false, by));
                    cmds.push(Cmd::PushTransform(vector::concat(
                        &[1.0, 0.0, 0.0, 1.0, by[0], by[1]],
                        t,
                    )));
                    by = [0.0; 2];
                }
                Cmd::PopTransform => {
                    let (folded, outside) = open.pop().unwrap_or((false, [0.0; 2]));
                    if !folded {
                        cmds.push(Cmd::PopTransform);
                    }
                    by = outside;
                }
                c => cmds.push(c.moved(by)),
            }
        }
        DisplayList {
            size: self.size,
            canvas: self.canvas,
            cmds,
            glyphs: self.glyphs.clone(),
            time: self.time,
            tracks: Vec::new(),
            animated: Vec::new(),
        }
    }
}

/// Glyph `g` at `s` device pixels per CSS pixel.
fn scaled_glyph(g: GlyphPos, s: f32) -> GlyphPos {
    GlyphPos {
        glyph: g.glyph,
        x: g.x * s,
        y: g.y * s,
    }
}

impl Cmd {
    /// Whether it only draws: it opens or closes nothing (a clip, layer, mask or transform) and isn't a canvas.
    pub fn draws_only(&self) -> bool {
        matches!(
            self,
            Cmd::Fill { .. }
                | Cmd::Border { .. }
                | Cmd::Shadow { .. }
                | Cmd::InsetShadow { .. }
                | Cmd::Glyphs { .. }
                | Cmd::Path { .. }
                | Cmd::Image { .. }
        )
    }

    /// Whether `cmds` only draw, or group draws under transforms: each [`Cmd::PushTransform`] closed by its
    /// [`Cmd::PopTransform`] within them, and nothing else opened or closed.
    pub fn draw_in_groups(cmds: &[Cmd]) -> bool {
        let mut depth = 0usize;
        for c in cmds {
            match c {
                Cmd::PushTransform(_) => depth += 1,
                Cmd::PopTransform => match depth.checked_sub(1) {
                    Some(d) => depth = d,
                    None => return false,
                },
                c if c.draws_only() => {}
                _ => return false,
            }
        }
        depth == 0
    }

    /// The same command moved by `by`, in its own coordinates (see [`DisplayList::flattened`]).
    fn moved(&self, by: [f32; 2]) -> Cmd {
        if by == [0.0; 2] {
            return self.clone();
        }
        let r = |r: Rect| Rect::new(r.x + by[0], r.y + by[1], r.w, r.h);
        let rr = |q: RRect| RRect::new(r(q.rect), q.radii);
        let p = |v: [f32; 2]| [v[0] + by[0], v[1] + by[1]];
        let tile = |t: &Option<Tile>| {
            t.map(|t| Tile {
                origin: p(t.origin),
                ..t
            })
        };
        let xf = |t: &vector::Transform| vector::concat(&[1.0, 0.0, 0.0, 1.0, by[0], by[1]], t);
        let mut c = self.clone();
        match &mut c {
            Cmd::Fill { shape, paint } => {
                *shape = rr(*shape);
                match paint {
                    Paint::Solid(_) => {}
                    Paint::Linear {
                        start, end, tile: t, ..
                    } => {
                        (*start, *end, *t) = (p(*start), p(*end), tile(t));
                    }
                    Paint::Radial { center, tile: t, .. } | Paint::Conic { center, tile: t, .. } => {
                        (*center, *t) = (p(*center), tile(t));
                    }
                }
            }
            Cmd::Border { outer, .. } => *outer = rr(*outer),
            Cmd::Shadow { shape, clip_out, .. } => (*shape, *clip_out) = (rr(*shape), rr(*clip_out)),
            Cmd::InsetShadow { shape, hole, .. } => (*shape, *hole) = (rr(*shape), rr(*hole)),
            Cmd::Glyphs { origin, .. } => *origin = p(*origin),
            Cmd::PushClip(q) => *q = rr(*q),
            Cmd::PushClipPath(c) => c.transform = xf(&c.transform),
            Cmd::Path { transform, .. } => *transform = xf(transform),
            Cmd::Host { shape, .. } | Cmd::Effect { shape, .. } => *shape = rr(*shape),
            Cmd::Image { tile, shape, .. } => {
                (*shape, tile.origin) = (rr(*shape), p(tile.origin));
            }
            Cmd::PopClip
            | Cmd::PushLayer { .. }
            | Cmd::PopLayer
            | Cmd::PushOpacity { .. }
            | Cmd::PopOpacity
            | Cmd::PushMask { .. }
            | Cmd::MaskContent
            | Cmd::PopMask
            | Cmd::PushTransform(_)
            | Cmd::PopTransform => {}
        }
        c
    }

    /// The same command at `s` device pixels per CSS pixel, but for a glyph run's glyphs, which are its list's
    /// (see [`DisplayList::scaled`]).
    fn scaled(&self, s: f32) -> Cmd {
        let r = |r: Rect| Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let rr = |q: RRect| RRect::new(r(q.rect), q.radii.map(|v| v * s));
        let p = |v: [f32; 2]| [v[0] * s, v[1] * s];
        match self {
            Cmd::Fill { shape, paint } => Cmd::Fill {
                shape: rr(*shape),
                paint: match paint {
                    Paint::Solid(c) => Paint::Solid(*c),
                    Paint::Linear {
                        start,
                        end,
                        stops,
                        repeat,
                        tile,
                    } => Paint::Linear {
                        start: p(*start),
                        end: p(*end),
                        stops: stops.clone(),
                        repeat: *repeat,
                        tile: tile.map(|t| Tile {
                            origin: p(t.origin),
                            size: p(t.size),
                            ..t
                        }),
                    },
                    Paint::Radial {
                        center,
                        radius,
                        stops,
                        repeat,
                        tile,
                    } => Paint::Radial {
                        center: p(*center),
                        radius: p(*radius),
                        stops: stops.clone(),
                        repeat: *repeat,
                        tile: tile.map(|t| Tile {
                            origin: p(t.origin),
                            size: p(t.size),
                            ..t
                        }),
                    },
                    Paint::Conic {
                        center,
                        from,
                        stops,
                        repeat,
                        tile,
                    } => Paint::Conic {
                        center: p(*center),
                        from: *from,
                        stops: stops.clone(),
                        repeat: *repeat,
                        tile: tile.map(|t| Tile {
                            origin: p(t.origin),
                            size: p(t.size),
                            ..t
                        }),
                    },
                },
            },
            Cmd::Border {
                outer,
                widths,
                colors,
                dash,
            } => Cmd::Border {
                outer: rr(*outer),
                widths: widths.map(|w| w * s),
                colors: *colors,
                dash: *dash,
            },
            Cmd::Shadow {
                shape,
                color,
                sigma,
                clip_out,
            } => Cmd::Shadow {
                shape: rr(*shape),
                color: *color,
                sigma: sigma * s,
                clip_out: rr(*clip_out),
            },
            Cmd::InsetShadow {
                shape,
                hole,
                color,
                sigma,
            } => Cmd::InsetShadow {
                shape: rr(*shape),
                hole: rr(*hole),
                color: *color,
                sigma: sigma * s,
            },
            Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs,
            } => Cmd::Glyphs {
                font: *font,
                size: size * s,
                color: *color,
                skew: *skew,
                blur: blur * s,
                origin: origin.map(|v| v * s),
                glyphs: *glyphs,
            },
            Cmd::PushClip(q) => Cmd::PushClip(rr(*q)),
            Cmd::PushClipPath(c) => Cmd::PushClipPath(ClipPath {
                parts: c.parts.clone(),
                transform: c.transform.map(|v| v * s),
            }),
            // A translation by whole pixels (a group's, say) stays one, so what it moves stays on the pixels.
            Cmd::PushTransform(t) if vector::is_translation(t) && t[4].fract() == 0.0 && t[5].fract() == 0.0 => {
                Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, (t[4] * s).round(), (t[5] * s).round()])
            }
            // Device pixels are page pixels times `s` on both sides, so only the offset scales.
            Cmd::PushTransform(t) => Cmd::PushTransform([t[0], t[1], t[2], t[3], t[4] * s, t[5] * s]),
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            } => Cmd::Path {
                path: path.clone(),
                transform: transform.map(|v| v * s),
                style: style.clone(),
                // A gradient is in the path's own coordinates, which don't scale.
                brush: brush.clone(),
            },
            Cmd::Host { node, shape } => Cmd::Host {
                node: *node,
                shape: rr(*shape),
            },
            Cmd::Image {
                image,
                tile,
                shape,
                smooth,
            } => Cmd::Image {
                image: image.clone(),
                tile: Tile {
                    origin: tile.origin.map(|v| v * s),
                    size: tile.size.map(|v| v * s),
                    repeat: tile.repeat,
                },
                shape: rr(*shape),
                smooth: *smooth,
            },
            Cmd::Effect {
                node,
                shape,
                scale,
                call,
            } => Cmd::Effect {
                node: *node,
                shape: rr(*shape),
                scale: scale * s,
                call: call.clone(),
            },
            other => other.clone(),
        }
    }
}

/// The shear of synthetic italics.
const ITALIC_SKEW: f32 = 0.2;

/// How far a host moves a box, as CSS's `translate` property with lengths and percentages: pixels, plus shares of
/// the box's own width and height. Painted alone, with nothing restyled or laid out (see
/// `Document::set_offset`): a slider's fill moved by a percentage of itself, say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Translate {
    pub x: f32,
    pub y: f32,
    /// Percent of the box's width, added to `x`.
    pub x_percent: f32,
    /// Percent of the box's height, added to `y`.
    pub y_percent: f32,
}

impl Translate {
    /// A move of `x` by `y` pixels.
    pub const fn px(x: f32, y: f32) -> Translate {
        Translate {
            x,
            y,
            x_percent: 0.0,
            y_percent: 0.0,
        }
    }

    /// A move by `x` percent of the box's width and `y` percent of its height.
    pub const fn percent(x: f32, y: f32) -> Translate {
        Translate {
            x: 0.0,
            y: 0.0,
            x_percent: x,
            y_percent: y,
        }
    }

    /// The move in pixels, for a box `w` by `h`.
    #[inline]
    pub fn resolve(self, w: f32, h: f32) -> (f32, f32) {
        (self.x + self.x_percent * w / 100.0, self.y + self.y_percent * h / 100.0)
    }
}

/// What a page draws that isn't in its markup: loaded Lottie animations by their `src`, the time they're
/// drawn at, how far its scroll containers are scrolled, and how far the host moved boxes.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub animations: FastMap<String, Arc<lottie::Animation>>,
    /// The `lottie` elements whose `src` is loaded, with what they play: what's drawn. Kept up to date with
    /// their attributes and `animations` by whoever changes those.
    pub playing: FastMap<NodeId, Playing>,
    /// The `img` elements whose `src` is loaded, with their image: what's drawn. Kept up to date with their
    /// attributes by whoever loads images.
    pub images: FastMap<NodeId, Arc<sprig_image::Image>>,
    /// Loaded images by the address that names them: what an `img`'s `src` and a `background-image`'s `url()`
    /// name. Backgrounds whose image is missing draw nothing.
    pub sources: FastMap<String, Arc<sprig_image::Image>>,
    /// Seconds since the animations started.
    pub time: f64,
    /// Each scrolled scroll container's offset, `(x, y)`: how far its content is moved left and up. Those
    /// missing aren't scrolled.
    pub scroll: FastMap<NodeId, (f32, f32)>,
    /// How far each scroll container whose content overflows can be scrolled, `(x, y)`: what its scrollbars
    /// show (see [`scrollbars`]). Those missing have none. Kept up to date by whoever lays the page out.
    pub scroll_range: FastMap<NodeId, (f32, f32)>,
    /// Boxes the host moves, by a translate before their `transform` (see [`element_transform`]).
    pub translate: FastMap<NodeId, Translate>,
    /// The running transitions, in order of element and property, one at most for each: the renderers
    /// evaluate them, and paint keeps what they change drawn (a box fading in from `opacity: 0`, a background
    /// fading to transparent) while they run.
    pub tracks: Vec<Track>,
    /// The selected text, drawn under its glyphs, in order of text. Kept up to date with the layout by whoever
    /// keeps the selection.
    pub highlights: Vec<Highlight>,
    /// The effects elements can name with `effect`, registered by the host.
    pub effects: sprig_fx::effect::Effects,
    /// The running transitions of effects' inputs, in order of element and custom property, one at most for
    /// each: an element's effect is drawn with them (see [`sprig_fx::effect::Call::ramped`]).
    pub ramps: Vec<ParamRamp>,
}

/// A transition of an effect's input, for one element: the custom property it's read from, the value it's headed
/// to (what the property says now), and how it gets there.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamRamp {
    pub node: NodeId,
    pub property: Arc<str>,
    pub to: sprig_fx::effect::Value,
    pub ramp: sprig_fx::effect::Ramp,
}

/// Text selected on the page: bytes of one of the layout's texts, drawn under in a color. Only the glyphs of
/// elements whose `user-select` is `text` are covered.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    /// The text, an index into the layout's texts.
    pub text: u32,
    /// The bytes selected.
    pub range: Range<u32>,
    pub color: Color,
}

/// What a `lottie` element plays: its animation, and whether it loops (its `loop` attribute isn't `false`).
#[derive(Clone, Debug)]
pub struct Playing {
    pub animation: Arc<lottie::Animation>,
    pub looping: bool,
}

impl Media {
    /// How far a scroll container is scrolled.
    #[inline]
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.scroll.get(&node).copied().unwrap_or_default()
    }

    /// How far the host moved a box `w` by `h`, in pixels, if it did.
    #[inline]
    pub fn translate(&self, node: NodeId, w: f32, h: f32) -> Option<(f32, f32)> {
        self.translate.get(&node).map(|t| t.resolve(w, h))
    }

    /// Whether the host moves a box.
    #[inline]
    pub fn translated(&self, node: NodeId) -> bool {
        self.translate.contains_key(&node)
    }

    /// Where `node`'s transition of `p` is in `tracks`, if it has one running.
    #[inline]
    pub fn track(&self, node: NodeId, p: Animatable) -> Option<usize> {
        if self.tracks.is_empty() {
            return None;
        }
        self.tracks
            .binary_search_by(|t| (t.node, t.property).cmp(&(node, p)))
            .ok()
    }

    /// Where `node`'s transition of custom property `property` is in `ramps`, if it has one running.
    #[inline]
    pub fn ramp(&self, node: NodeId, property: &str) -> Option<usize> {
        if self.ramps.is_empty() {
            return None;
        }
        self.ramps
            .binary_search_by(|r| (r.node, &*r.property).cmp(&(node, property)))
            .ok()
    }

    /// Whether `node` has a transition running.
    #[inline]
    pub fn animates(&self, node: NodeId) -> bool {
        !self.tracks.is_empty() && {
            let at = self.tracks.partition_point(|t| t.node < node);
            self.tracks.get(at).is_some_and(|t| t.node == node)
        }
    }

    /// Whether `node`'s opacity is transitioning: it's then painted, in a layer, whatever its opacity is.
    #[inline]
    fn fades(&self, node: NodeId) -> bool {
        self.track(node, Animatable::Opacity).is_some()
    }

    /// Whether `node`'s transform is transitioning: it's then drawn through a transform, even at `none`.
    #[inline]
    fn moves(&self, node: NodeId) -> bool {
        self.track(node, Animatable::Transform).is_some()
    }

    /// The transition of `color` the text styled by `node` follows: `node`'s own, or that of the nearest
    /// element it inherits its color from (through elements that don't set theirs).
    fn color_track(&self, tree: &Tree, styles: &Styles, mut node: NodeId) -> Option<usize> {
        if !self.tracks.iter().any(|t| t.property == Animatable::Color) {
            return None;
        }
        loop {
            if let Some(k) = self.track(node, Animatable::Color) {
                return Some(k);
            }
            if styles.get(node)?.color_set {
                return None;
            }
            node = tree.node(node).parent()?;
        }
    }
}

/// `cmd` as transition `track` draws it at `time`: its color, opacity or transform the track's value then.
pub fn animated(cmd: &Cmd, track: &Track, time: f64) -> Cmd {
    use sprig_style::transition::AnimatedValue as V;
    let mut c = cmd.clone();
    match (&mut c, track.at(time)) {
        (
            Cmd::Fill {
                paint: Paint::Solid(color),
                ..
            }
            | Cmd::Glyphs { color, .. },
            V::Colors(v),
        ) => *color = v[0],
        (Cmd::Border { colors, .. }, V::Colors(v)) => *colors = Rgba8::pack4(v),
        (Cmd::PushLayer { opacity } | Cmd::PushOpacity { opacity }, V::Opacity(o)) => *opacity = o,
        (Cmd::PushTransform(m), V::Transform(v)) => *m = track.pivoted(&v.matrix()),
        _ => {}
    }
    c
}

/// Ties the running transitions of `media` to the commands they change ([`DisplayList::animated`]), after a
/// build or a patch, adding to `changed` each command whose tie changed (a renderer uploads it again).
#[allow(clippy::too_many_arguments)]
fn attach_tracks(
    list: &mut DisplayList,
    index: &PaintIndex,
    tree: &Tree,
    styles: &Styles,
    layout: &LayoutResult,
    viewport: (f32, f32),
    media: &Media,
    changed: &mut Vec<usize>,
) {
    list.time = media.time;
    if media.tracks.is_empty() && list.animated.is_empty() {
        list.tracks.clear();
        return;
    }
    list.tracks.clone_from(&media.tracks);
    let mut now: Vec<(u32, u32)> = Vec::with_capacity(list.animated.len());
    let mut pinned = Vec::new();
    let cmds = &list.cmds;
    let tie = |now: &mut Vec<(u32, u32)>, c: usize, k: usize| now.push((cmd_index(c), k as u32));
    let texts_of = |node: NodeId| {
        let at = index.node_texts.partition_point(|&(n, _)| n < node);
        index.node_texts[at..]
            .iter()
            .take_while(move |&&(n, _)| n == node)
            .map(|&(_, t)| t as usize)
    };
    for (k, t) in media.tracks.iter().enumerate() {
        if t.property == Animatable::Color {
            continue;
        }
        let Some(style) = styles.get(t.node) else { continue };
        let bc = layout
            .box_index(t.node)
            .and_then(|i| index.boxes.get(i))
            .filter(|bc| bc.painted);
        if t.property == Animatable::Opacity {
            if let Some(l) = bc.and_then(|bc| bc.layer()) {
                tie(&mut now, l, k);
            }
            continue;
        }
        // A transform's command turns about the box's origin, where the box is drawn.
        if t.property == Animatable::Transform {
            if let (Some(i), Some(at)) = (layout.box_index(t.node), bc.and_then(|bc| bc.transform())) {
                let o = PaintIndex::origin(layout, index.boxes[i].space);
                let r = layout.boxes[i].rect;
                let rect = Rect::new(r.x - o.0, r.y - o.1, r.w, r.h);
                let ctx = style.length_ctx(styles.root, viewport);
                list.tracks[k].pivot = transform_pivot(style, rect, &ctx, media.translate(t.node, rect.w, rect.h));
                // What a renderer can't move by rewriting the transform alone is drawn at the value now, and
                // painted again each time the clock moves (see `Document::set_time`).
                if pins_transform(cmds, at) {
                    if let Some(m) = list.tracks[k].transform_at(media.time) {
                        pinned.push((at, m));
                    }
                } else {
                    tie(&mut now, at, k);
                }
            }
            continue;
        }
        // A box's background and border are with its shadows; an inline element's, with its text.
        let ranges = bc
            .map(|bc| bc.decor.range())
            .into_iter()
            .chain(texts_of(t.node).filter_map(|i| index.texts.get(i).cloned()));
        for r in ranges {
            for c in r {
                match (&cmds[c], t.property) {
                    (
                        Cmd::Fill {
                            paint: Paint::Solid(color),
                            ..
                        },
                        Animatable::BackgroundColor,
                    ) if *color == style.background_color.resolve(style.color) => {
                        tie(&mut now, c, k);
                        break;
                    }
                    (Cmd::Border { .. }, Animatable::BorderColor) if plain_border(style) => tie(&mut now, c, k),
                    _ => {}
                }
            }
        }
    }
    if media.tracks.iter().any(|t| t.property == Animatable::Color) {
        for &(node, text) in &index.node_texts {
            let Some(k) = media.color_track(tree, styles, node) else {
                continue;
            };
            let (Some(range), Some(style)) = (index.texts.get(text as usize), styles.get(node)) else {
                continue;
            };
            let glyph_cmds = || range.clone().filter(|&c| matches!(cmds[c], Cmd::Glyphs { .. }));
            // The text's glyph runs are its drawn runs, in order, unless a shadow added runs of its own; then
            // they're told by color, as are the lines through the text.
            let runs = index
                .run_ranges
                .get(text as usize)
                .filter(|r| **r != STALE_RUNS)
                .map(|r| &index.text_runs[r.start as usize..r.end as usize]);
            let drawn = |run: &&TextRun| matches!(run, TextRun::Glyphs { drawn: true, .. });
            match runs.filter(|runs| runs.iter().filter(drawn).count() == glyph_cmds().count()) {
                Some(runs) => {
                    for (c, run) in glyph_cmds().zip(runs.iter().filter(drawn)) {
                        if matches!(run, TextRun::Glyphs { node: n, .. } if *n == node) {
                            tie(&mut now, c, k);
                        }
                    }
                }
                None => {
                    for c in glyph_cmds() {
                        if matches!(cmds[c], Cmd::Glyphs { color, blur, .. } if color == style.color && blur == 0.0) {
                            tie(&mut now, c, k);
                        }
                    }
                }
            }
            for c in range.clone() {
                if matches!(&cmds[c], Cmd::Fill { paint: Paint::Solid(color), .. } if *color == style.color)
                    && style.decorations != Default::default()
                {
                    tie(&mut now, c, k);
                }
            }
        }
    }
    for (at, m) in pinned {
        if !matches!(&list.cmds[at], Cmd::PushTransform(t) if *t == m) {
            list.cmds[at] = Cmd::PushTransform(m);
            changed.push(at);
        }
    }
    now.sort_unstable();
    now.dedup_by_key(|e| e.0);
    // The commands whose tie changed, from the two lists in order.
    let (old, mut i, mut j) = (&list.animated, 0, 0);
    while i < old.len() || j < now.len() {
        match (old.get(i), now.get(j)) {
            (Some(a), Some(b)) if a.0 == b.0 => {
                if a.1 != b.1 {
                    changed.push(a.0 as usize);
                }
                i += 1;
                j += 1;
            }
            (Some(a), b) if b.is_none_or(|b| a.0 < b.0) => {
                changed.push(a.0 as usize);
                i += 1;
            }
            (_, Some(b)) => {
                changed.push(b.0 as usize);
                j += 1;
            }
            _ => break,
        }
    }
    list.animated = now;
}

/// Whether a border's sides are drawn in their colors as they are, so a transition of them can be evaluated
/// by mixing them: none is `groove`, `ridge`, `inset` or `outset`, which shade them.
fn plain_border(style: &ComputedStyle) -> bool {
    style.border_style.iter().all(|s| {
        !matches!(
            s,
            BorderStyle::Groove | BorderStyle::Ridge | BorderStyle::Inset | BorderStyle::Outset
        )
    })
}

/// Whether a box is a scroll container: its content moves inside its padding box, through a transform of its
/// own (see [`scroll`]).
pub fn scrolls(style: &ComputedStyle) -> bool {
    style.overflow_x == Overflow::Scroll || style.overflow_y == Overflow::Scroll
}

/// Whether what draws in `reach` draws into `window`, both from the same point.
#[inline]
fn into_window(r: [f32; 4], window: [f32; 4]) -> bool {
    r[2] > window[0] && r[0] < window[2] && r[3] > window[1] && r[1] < window[3]
}

/// A reach for what may draw anywhere.
const ANYWHERE: [f32; 4] = [f32::NEG_INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY];

/// Puts `item` and all it holds in unit `u`, a scroll container's child that isn't drawn.
fn mark_culled(layout: &LayoutResult, index: &mut PaintIndex, item: Item, u: u32) {
    match item {
        Item::Text(t) => index.text_units[t] = u,
        Item::Box(i) => {
            index.box_units[i] = u;
            for &child in layout.children(&layout.boxes[i]) {
                mark_culled(layout, index, child, u);
            }
        }
    }
}

/// The unit `item` was put in, when it's a scroll container's child.
fn box_unit(index: &PaintIndex, item: Item) -> Option<u32> {
    match item {
        Item::Box(i) => index.box_units.get(i).copied(),
        Item::Text(t) => index.text_units.get(t).copied(),
    }
}

/// What of the content of the scroll container at box `i` is drawn: see [`Window`].
fn window_rect(layout: &LayoutResult, media: &Media, i: usize) -> [f32; 4] {
    let b = &layout.boxes[i];
    let p = b.padding_box();
    let (x, y) = media.scroll_offset(b.node);
    let (cx, cy) = (CHUNK, CHUNK);
    let (x0, y0) = ((x / cx).floor() * cx, (y / cy).floor() * cy);
    [x0, y0, x0 + cx + p.w, y0 + cy + p.h]
}

/// A scroll container's scrollbar along one axis, in the coordinates its box is drawn in: the lane along its
/// padding box's edge the thumb moves in, and the thumb, as long as the view is of all there is to see. Scrollbars
/// overlay the content, as on phones, so they take no room from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrollbar {
    pub vertical: bool,
    pub lane: Rect,
    pub thumb: Rect,
}

/// How far a thumb is from the edges of its lane.
pub const SCROLLBAR_INSET: f32 = 2.0;

/// The shortest a thumb gets, so it can still be grabbed.
const MIN_THUMB: f32 = 24.0;

/// The thumb's color when `scrollbar-color` is `auto`: a grey that shows on light and dark pages.
const THUMB: Color = Color::rgba(0.47, 0.47, 0.47, 0.6);

/// How thick a scroll container's scrollbars are, lane and all: none at `scrollbar-width: none`.
pub fn scrollbar_thickness(style: &ComputedStyle) -> Option<f32> {
    match style.scrollbar_width {
        ScrollbarWidth::Auto => Some(12.0),
        ScrollbarWidth::Thin => Some(8.0),
        ScrollbarWidth::None => None,
    }
}

/// The scrollbars of a scroll container with padding box `padding`, scrolled by `offset` of `range`: the
/// vertical one first, then the horizontal one, each where its axis scrolls and there's somewhere to scroll to.
pub fn scrollbars(
    padding: Rect,
    offset: (f32, f32),
    range: (f32, f32),
    style: &ComputedStyle,
) -> [Option<Scrollbar>; 2] {
    let Some(t) = scrollbar_thickness(style) else {
        return [None, None];
    };
    let y = style.overflow_y == Overflow::Scroll && range.1 > 0.0;
    let x = style.overflow_x == Overflow::Scroll && range.0 > 0.0;
    let bar = |vertical: bool| {
        let (lane, view, range, offset) = if vertical {
            let h = padding.h - if x { t } else { 0.0 };
            (
                Rect::new(padding.x + padding.w - t, padding.y, t, h),
                padding.h,
                range.1,
                offset.1,
            )
        } else {
            let w = padding.w - if y { t } else { 0.0 };
            (
                Rect::new(padding.x, padding.y + padding.h - t, w, t),
                padding.w,
                range.0,
                offset.0,
            )
        };
        let i = SCROLLBAR_INSET;
        let along = if vertical { lane.h } else { lane.w } - 2.0 * i;
        if along <= 0.0 || t <= 2.0 * i {
            return None;
        }
        let len = (along * view / (view + range)).max(MIN_THUMB).min(along);
        let at = (along - len) * (offset / range).clamp(0.0, 1.0);
        let thumb = if vertical {
            Rect::new(lane.x + i, lane.y + i + at, t - 2.0 * i, len)
        } else {
            Rect::new(lane.x + i + at, lane.y + i, len, t - 2.0 * i)
        };
        Some(Scrollbar { vertical, lane, thumb })
    };
    [y.then(|| bar(true)).flatten(), x.then(|| bar(false)).flatten()]
}

/// The commands that draw a scroll container's scrollbars (see [`scrollbars`]), over its content and inside its
/// clip: each one's track, when `scrollbar-color` gives it one that shows, then its thumb.
fn scrollbar_cmds(cmds: &mut Vec<Cmd>, padding: Rect, offset: (f32, f32), range: (f32, f32), style: &ComputedStyle) {
    if style.visibility != Visibility::Visible {
        return;
    }
    let (thumb, track) = match style.scrollbar_color {
        Some((thumb, track)) => (thumb.resolve(style.color), track.resolve(style.color)),
        None => (THUMB, Color::TRANSPARENT),
    };
    for bar in scrollbars(padding, offset, range, style).into_iter().flatten() {
        if !track.is_transparent() {
            cmds.push(Cmd::Fill {
                shape: RRect::new(bar.lane, [0.0; 4]),
                paint: Paint::Solid(track),
            });
        }
        if !thumb.is_transparent() {
            let r = bar.thumb.w.min(bar.thumb.h) / 2.0;
            cmds.push(Cmd::Fill {
                shape: RRect::new(bar.thumb, [r; 4]),
                paint: Paint::Solid(thumb),
            });
        }
    }
}

/// The transform a scroll container draws its content through, scrolled by `offset`.
fn scroll_transform((x, y): (f32, f32)) -> Cmd {
    Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, -x, -y])
}

/// No media.
static NO_MEDIA: std::sync::LazyLock<Media> = std::sync::LazyLock::new(Media::default);

struct Builder<'a> {
    tree: &'a Tree,
    atoms: &'a Atoms,
    /// The `canvas` tag.
    canvas_tag: Option<Atom>,
    /// The `svg` tag.
    svg_tag: Option<Atom>,
    media: &'a Media,
    /// Working memory for drawing animations, with spare paths.
    lottie: lottie::Scratch,
    /// Working memory for laying out svg text.
    svg_text: svg::TextScratch,
    /// Svg elements' parsed attributes.
    svg: FastMap<NodeId, svg::Parsed>,
    /// Which build this is, for dropping what a rebuild didn't use from `svg`.
    svg_gen: u32,
    styles: &'a Styles,
    layout: &'a LayoutResult,
    engine: &'a mut TextEngine,
    viewport: (f32, f32),
    /// The element whose background became the canvas, so it is not painted twice.
    propagated: Option<NodeId>,
    cmds: Vec<Cmd>,
    /// Where each box's and text's commands went, when building a whole list.
    index: Option<PaintIndex>,
    /// Where its glyph runs' glyphs go: the list's when building a whole list; when patching, a buffer of the
    /// patch's, copied into the list's in place where a run's glyphs changed and still fit.
    glyphs: Vec<GlyphPos>,
    /// When building a whole list, the list it replaces, whose text commands are moved rather than made again
    /// when their text only moved.
    prev: Option<Prev>,
    /// What the last text drew from, as `PaintIndex::text_runs` keeps it.
    text_runs: Vec<TextRun>,
    /// Where the last text's lines end in an ellipsis.
    cuts: Vec<Cut>,
    /// The boxes whose drawing reads an element outside their own svg (a used symbol, a clip path, a gradient).
    readers: Vec<NodeId>,
    /// Set when an svg lookup found its element outside the svg it searched first.
    read_outside: std::cell::Cell<bool>,
    /// Where the coordinates being drawn in start, on the page: the origin of the group being drawn (see
    /// [`group_origin`]), or the page's.
    origin: (f32, f32),
    /// The box of the group being drawn, or [`NO_CMD`] outside any.
    space: u32,
    /// The scroll container's child being drawn, in the index's units, or [`NO_CMD`] outside any.
    unit: u32,
}

/// Glyphs a patch may leave in no run before the list is built again instead, at least; or as many as are in
/// runs, when that's more.
const DEAD_GLYPHS: usize = 1 << 14;

/// Empties `cmds`, keeping the paths that nothing else holds in `paths`. Only a path's command is moved out;
/// the rest are dropped where they are.
fn recycle_paths(paths: &mut lottie::Scratch, cmds: &mut Vec<Cmd>) {
    for c in cmds.drain(..) {
        paths.recycle_cmd(c);
    }
}

/// A scroll container's culling chunk, in CSS pixels: see [`Window`]. Crossing into a chunk draws about a chunk's
/// worth of children, so a small one keeps those frames short.
const CHUNK: f32 = 32.0;

/// What of a scroll container's content is drawn: from the start of the chunk its scroll offset is in, as far
/// as the scrollport reaches from the end of that chunk, a chunk being [`CHUNK`] pixels. The scrollport is always
/// inside, with at most a chunk more. A child whose drawing is all outside isn't drawn; scrolling only moves the content, unless it's into a chunk where other children are
/// drawn: then the window slides along ([`slide`]), the children that left cut from the list and those that came
/// drawn into it, or the list is drawn again, from the children's reaches. Being a function of the scroll offset
/// alone, a list patched and one built afresh at the same offset draw the same children.
#[derive(Clone, Copy, Debug)]
struct Window {
    /// The scroll container's box.
    scroller: u32,
    /// What's drawn, `[x0, y0, x1, y1]` from the top left of its padding box, unscrolled.
    rect: [f32; 4],
    /// Its children's units, one after another in [`PaintIndex::units`].
    first: u32,
    count: u32,
    /// Whether its children's reaches are in order down the page, the tops and the bottoms each never higher
    /// than the one before, as a list's rows are: then those that reach into any band across it are a run of
    /// them, found by binary search, and moving the window looks at no others ([`span_of`]).
    sorted: bool,
    /// When sorted, the children from `first` that may be drawn: none outside it is.
    span: (u32, u32),
}

/// The units of a sorted window's children that reach into `rect` from top to bottom: the only ones that may be
/// drawn in it (see [`Window::sorted`]).
fn span_of(units: &[Unit], rect: [f32; 4]) -> (u32, u32) {
    let a = units.partition_point(|u| u.reach[3] <= rect[1]);
    let b = units.partition_point(|u| u.reach[1] < rect[3]).max(a);
    (a as u32, b as u32)
}

/// Whether reaches are in order down the page (see [`Window::sorted`]).
#[inline]
fn in_order(above: [f32; 4], below: [f32; 4]) -> bool {
    above[1] <= below[1] && above[3] <= below[3]
}

/// A child of a scroll container, drawn when its drawing reaches into the container's [`Window`]: a patch that
/// changes what's in it checks it still does, or still doesn't.
#[derive(Clone, Copy, Debug)]
struct Unit {
    item: Item,
    /// Its container's window, in [`PaintIndex::windows`].
    window: u32,
    drawn: bool,
    /// Where it and what it holds may draw, `[x0, y0, x1, y1]` from the top left of the container's padding box
    /// ([`ANYWHERE`] when that can't be told): worked out when it's built, and again when a patch changes it.
    reach: [f32; 4],
    /// When drawn, its commands: all it draws, one run of the list, which [`splice`] takes out when it's
    /// removed or scrolled out of the window.
    cmds: Span,
}

/// Where each box's and each text's commands are in a display list, so that a change to an element that
/// doesn't affect layout can repaint just its commands ([`patch`]).
#[derive(Clone, Debug, Default)]
pub struct PaintIndex {
    /// The scroll containers that clip, in box order, with what of their content is drawn.
    windows: Vec<Window>,
    /// The scroll containers' children, each in its container's window.
    units: Vec<Unit>,
    /// Parallel to the layout's boxes, and to its texts: the unit each is in, or [`NO_CMD`] outside any.
    box_units: Vec<u32>,
    text_units: Vec<u32>,
    /// The units a patch changed, kept for the next.
    changed_units: Vec<u32>,
    /// Set by [`scroll`] when a scroll container scrolled into a chunk that draws other children: nothing else
    /// changed since the list was built or patched, so the next build takes its children's reaches from this one.
    reaches_hold: bool,
    /// Parallel to the layout's boxes.
    boxes: Vec<BoxCmds>,
    /// The boxes and texts the last build wrote the commands of, so the next resets just those (see [`rebuild`]):
    /// a scroll container that scrolled into another chunk builds again, and its unseen children cost nothing.
    drawn_boxes: Vec<u32>,
    drawn_texts: Vec<u32>,
    /// Parallel to the layout's texts: all of a text's commands (inline decorations, then glyph runs).
    texts: Vec<Range<usize>>,
    /// Which texts' runs or inline spans take their style from which element, as (element, text) pairs in order:
    /// one list, searched, rather than a list per element.
    node_texts: Vec<(NodeId, u32)>,
    /// Parallel to `texts`: where each text's runs are in `text_runs`, or `STALE_RUNS` when a patch changed how
    /// many it has.
    run_ranges: Vec<Range<u32>>,
    /// What each text drew from, text after text: its inline spans and glyph runs, so a text that's only
    /// recolored is recolored from these and the styles, without reading its layout.
    text_runs: Vec<TextRun>,
    /// Parallel to `texts`: the paragraph and alignment each text's glyph runs were made from, or `NO_KEY` when
    /// a patch redrew them.
    keys: Vec<TextKey>,
    /// The last build's list and index while building the next, and their emptied buffers between builds.
    prev: Prev,
    propagated: Option<NodeId>,
    /// The list's glyphs that patches left in no run, which the next build drops.
    dead: usize,
    /// How many glyph runs the last build moved from the list before it rather than draw again.
    moved: usize,
    /// The commands a patch builds, kept for the next.
    scratch: Vec<Cmd>,
    /// The glyphs a patch draws, kept for the next.
    patch_glyphs: Vec<GlyphPos>,
    /// Svg elements' parsed attributes, and the build that last used them.
    svg: FastMap<NodeId, svg::Parsed>,
    svg_gen: u32,
    /// Working memory for drawing animations, kept between builds.
    lottie: lottie::Scratch,
    /// Working memory for laying out svg text, kept between builds.
    svg_text: svg::TextScratch,
    /// A patch's lists, kept for the next.
    work: PatchWork,
    /// The boxes whose drawing reads an element outside their own svg.
    readers: Vec<NodeId>,
    /// Parallel to `texts`: the box of the group each text is drawn in (or [`NO_CMD`]), and whether its
    /// container may cut it short with an ellipsis (so its width counts, see [`Builder::cut_limit`]).
    text_space: Vec<(u32, bool)>,
    /// Parallel to `texts`: where the room a patch gave a text's one glyph run ends in the list's glyphs, past the
    /// run's end, or 0 when it has none: its glyphs change in number in place, inside that room (see
    /// [`lane_text`]), so a text that keeps changing (a counter, a clock) doesn't leave glyphs behind each time.
    glyph_room: Vec<u32>,
    /// A splice's lists, kept for the next.
    splice: splice::Work,
    /// What the last [`slide`] did to the list, for [`PaintIndex::take_splice`], and whether a renderer can
    /// splice it in (see [`Splice`]).
    edit: Splice,
    edit_ok: bool,
    /// How many times the list was built whole, and spliced.
    builds: u64,
    splices: u64,
    /// Set by a splice, which works out where every unit reaches and which are drawn, for the patch after it to
    /// take as they are.
    reached: bool,
}

impl PaintIndex {
    /// Where the coordinates of group `g` (a box, or [`NO_CMD`] for the page) start in `layout`.
    #[inline]
    fn origin(layout: &LayoutResult, g: u32) -> (f32, f32) {
        match layout.boxes.get(g as usize) {
            Some(b) if g != NO_CMD => group_origin(b.rect),
            _ => (0.0, 0.0),
        }
    }

    /// Whether box `i` is drawn differently in `new` than it was in `old`, which have the same boxes: whether its
    /// border or padding changed, or where it is in the coordinates it's drawn in. A box in a group that moved
    /// with it is drawn the same; a group that moved has its transform rewritten.
    #[inline]
    pub fn box_moved(&self, old: &LayoutResult, new: &LayoutResult, i: usize) -> bool {
        let (a, b) = (&old.boxes[i], &new.boxes[i]);
        if let Some(moved) = self.culled_moved(old, new, Item::Box(i), a.rect, b.rect) {
            return moved;
        }
        self.drawn_box_moved(old, new, i, i, |g| g)
    }

    /// [`PaintIndex::box_moved`] for a box that isn't in a scroll container's child that isn't drawn, at `i` in
    /// `old` and `j` in `new`, `map` taking a box in `old` to where it is in `new`.
    #[inline]
    fn drawn_box_moved(
        &self,
        old: &LayoutResult,
        new: &LayoutResult,
        i: usize,
        j: usize,
        map: impl Fn(u32) -> u32,
    ) -> bool {
        let (a, b) = (&old.boxes[i], &new.boxes[j]);
        if a.border != b.border || a.padding != b.padding {
            return true;
        }
        let Some(bc) = self.boxes.get(i) else {
            return a.rect != b.rect;
        };
        if bc.inert {
            return false;
        }
        let local = |r: Rect, o: (f32, f32)| (r.x - o.0, r.y - o.1, r.w, r.h);
        let space = if bc.space == NO_CMD { NO_CMD } else { map(bc.space) };
        let (oa, ob) = (Self::origin(old, bc.space), Self::origin(new, space));
        if bc.group == NO_CMD {
            return local(a.rect, oa) != local(b.rect, ob);
        }
        let (ga, gb) = (group_origin(a.rect), group_origin(b.rect));
        (ga.0 - oa.0, ga.1 - oa.1) != (gb.0 - ob.0, gb.1 - ob.1) || local(a.rect, ga) != local(b.rect, gb)
    }

    /// Whether text `t` is drawn differently in `new` than it was in `old`, its content the same: where it is in
    /// the coordinates it's drawn in, its paragraph, or how it's aligned in a width that changed. Its width
    /// counts alone only where its container may cut it short.
    #[inline]
    pub fn text_moved(&self, old: &LayoutResult, new: &LayoutResult, t: usize) -> bool {
        let (a, b) = (&old.texts[t], &new.texts[t]);
        if !TextKey::same(a, b) {
            return true;
        }
        if let Some(moved) = self.culled_moved(old, new, Item::Text(t), a.rect, b.rect) {
            return moved;
        }
        self.drawn_text_moved(old, new, t, t, |g| g)
    }

    /// [`PaintIndex::text_moved`] for a text whose paragraph and key are as they were, that isn't in a scroll
    /// container's child that isn't drawn, at `t` in `old` and `u` in `new`, `map` taking a box in `old` to
    /// where it is in `new`.
    #[inline]
    fn drawn_text_moved(
        &self,
        old: &LayoutResult,
        new: &LayoutResult,
        t: usize,
        u: usize,
        map: impl Fn(u32) -> u32,
    ) -> bool {
        let (a, b) = (&old.texts[t], &new.texts[u]);
        let Some(&(space, cut)) = self.text_space.get(t) else {
            return a.rect != b.rect;
        };
        let (oa, ob) = (
            Self::origin(old, space),
            Self::origin(new, if space == NO_CMD { NO_CMD } else { map(space) }),
        );
        (a.rect.x - oa.0, a.rect.y - oa.1) != (b.rect.x - ob.0, b.rect.y - ob.1) || (cut && a.rect != b.rect)
    }

    /// For `item`, at `a` in `old` and `b` in `new`, in a scroll container's child that isn't drawn: whether
    /// the child moved, for the item that's the child, or for what it holds, whether it moved inside it. The
    /// child that moved is checked it still doesn't reach into view; what moves with it draws nothing.
    fn culled_moved(&self, old: &LayoutResult, new: &LayoutResult, item: Item, a: Rect, b: Rect) -> Option<bool> {
        let (units, i) = match item {
            Item::Box(i) => (&self.box_units, i),
            Item::Text(t) => (&self.text_units, t),
        };
        let unit = units
            .get(i)
            .and_then(|&u| self.units.get(u as usize))
            .filter(|u| !u.drawn)?;
        if unit.item == item {
            return Some(a != b);
        }
        let rect = |l: &LayoutResult| match unit.item {
            Item::Box(r) => l.boxes[r].rect,
            Item::Text(r) => l.texts[r].rect,
        };
        let (ra, rb) = (rect(old), rect(new));
        let local = |r: Rect, o: Rect| (r.x - o.x, r.y - o.y, r.w, r.h);
        Some(local(a, ra) != local(b, rb))
    }

    /// Whether box `i` (or text `i`, when `text`) is a scroll container's child that isn't drawn.
    #[inline]
    fn culled(&self, i: usize, text: bool) -> bool {
        let units = if text { &self.text_units } else { &self.box_units };
        units
            .get(i)
            .and_then(|&u| self.units.get(u as usize))
            .is_some_and(|u| !u.drawn)
    }

    /// Where the window of the scroll container at box `i` is in `windows`, if it's one that clips.
    #[inline]
    fn window(&self, i: usize) -> Option<usize> {
        self.windows.binary_search_by_key(&(i as u32), |w| w.scroller).ok()
    }

    /// Whether window `w`, moved to `rect`, draws the same children as it does.
    fn window_holds(&self, w: usize, rect: [f32; 4]) -> bool {
        let w = &self.windows[w];
        let units = &self.units[w.first as usize..(w.first + w.count) as usize];
        // Sorted, none outside the span it had and the one it would have is drawn, either way.
        let looked = if w.sorted {
            let now = span_of(units, rect);
            &units[w.span.0.min(now.0) as usize..w.span.1.max(now.1) as usize]
        } else {
            units
        };
        looked.iter().all(|u| into_window(u.reach, rect) == u.drawn)
    }

    /// Moves window `w` to `rect`, which [`PaintIndex::window_holds`] found draws the same children.
    fn move_window(&mut self, w: usize, rect: [f32; 4]) {
        let window = &mut self.windows[w];
        window.rect = rect;
        if window.sorted {
            window.span = span_of(
                &self.units[window.first as usize..(window.first + window.count) as usize],
                rect,
            );
        }
    }

    /// The boxes whose drawing reads an element outside their own svg: a `use` of a symbol in another svg, a
    /// `clip-path: url(#id)`, a gradient defined elsewhere. A change in any svg repaints them.
    pub fn readers(&self) -> &[NodeId] {
        &self.readers
    }

    /// How many times [`rebuild`] built the list whole, for telling what a change cost: a patch or a splice
    /// doesn't count.
    pub fn builds(&self) -> u64 {
        self.builds
    }

    /// How many times [`splice`] took a change in what scroll containers hold.
    pub fn splices(&self) -> u64 {
        self.splices
    }

    /// Takes back a list of changed commands that [`patch`] or [`scroll`] handed out, for the next to fill
    /// rather than allocate its own.
    pub fn give_back(&mut self, mut ranges: Vec<Range<usize>>) {
        if ranges.capacity() > self.work.spare.capacity() {
            ranges.clear();
            self.work.spare = ranges;
        }
    }

    /// What the [`slide`] just made did to the list, with `changed` (what the [`scroll`] after it changed in
    /// place), when a renderer can splice it in: `None` (taking `changed` back) when the slide cut or added a
    /// command that doesn't only draw.
    pub fn take_splice(&mut self, changed: Vec<Range<usize>>) -> Option<Splice> {
        if !std::mem::take(&mut self.edit_ok) {
            self.give_back(changed);
            return None;
        }
        let mut edit = std::mem::take(&mut self.edit);
        edit.changed = changed;
        Some(edit)
    }

    /// Takes back a splice that [`PaintIndex::take_splice`] handed out, for the next slide to fill rather than
    /// allocate its own.
    pub fn give_back_splice(&mut self, mut edit: Splice) {
        self.give_back(std::mem::take(&mut edit.changed));
        if edit.cut.capacity() + edit.added.capacity() > self.edit.cut.capacity() + self.edit.added.capacity() {
            edit.cut.clear();
            edit.added.clear();
            self.edit = edit;
        }
    }
}

/// A command range a patch replaces, and where its replacement starts in the builder's commands: indices as
/// `u32`s, half the room of `usize`s, in a list as long as the commands a restyle changes.
#[derive(Clone, Copy, Debug)]
struct Edit {
    start: u32,
    end: u32,
    from: u32,
}

impl Edit {
    #[inline]
    fn new(range: Range<usize>, from: usize) -> Edit {
        Edit {
            start: range.start as u32,
            end: range.end as u32,
            from: from as u32,
        }
    }
}

/// The lists [`patch`] fills: the edits it makes (the range of the list each replaces, and where its commands
/// start in the builder's), the texts it redraws, and the commands that changed.
#[derive(Clone, Debug, Default)]
struct PatchWork {
    edits: Vec<Edit>,
    /// The texts to repaint, and whether each was laid out again.
    texts: Vec<(u32, bool)>,
    /// Glyph runs recolored in place: the command, and its new color.
    recolors: Vec<(usize, Color)>,
    changed: Vec<Range<usize>>,
    /// Animations to draw over what they drew, once nothing else can fail: the box, and the origin it draws from.
    lotties: Vec<(usize, (f32, f32))>,
    /// A bit per command, marking those that changed, to merge many changes in order without sorting them.
    marks: Vec<u64>,
    /// The builder's list of what a text drew from, kept between builds.
    text_runs: Vec<TextRun>,
    /// The list of changed commands the next patch or scroll hands out, given back with
    /// [`PaintIndex::give_back`].
    spare: Vec<Range<usize>>,
    /// The scrollbars a scroll draws, before they replace those in the list.
    bars: Vec<Cmd>,
}

/// One thing a text drew from (see `PaintIndex::text_runs`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum TextRun {
    /// An inline element over some of its text, which draws a background or border behind it when decorated.
    Span(NodeId),
    /// A glyph run, in the style of `node` (the text's run style `style`), and whether it was drawn (then it's
    /// the text's next `Glyphs`).
    Glyphs { node: NodeId, drawn: bool, style: u32 },
    /// Lines of the text end in an ellipsis, so it's drawn again rather than recolored or moved.
    Cut,
}

/// Where a line of text overflowing a container that asks for an ellipsis is cut: its glyphs from `glyph` on
/// aren't drawn, and the ellipsis is, from `x` on the baseline at `y` (in the paragraph, aligned), shaped in the
/// font, size and style of the glyph that crossed the edge.
#[derive(Clone, Debug)]
struct Cut {
    line: usize,
    glyph: usize,
    x: f32,
    y: f32,
    style: u32,
    ellipsis: Arc<Paragraph>,
}

impl Cut {
    /// Whether glyph `g` of line `line` is cut, by any of `cuts`.
    fn hides(cuts: &[Cut], line: usize, g: usize) -> bool {
        cuts.iter().any(|c| c.line == line && g >= c.glyph)
    }

    /// The ellipsis's glyphs, placed in the paragraph.
    fn glyphs(&self) -> impl Iterator<Item = GlyphPos> + '_ {
        let base = self.ellipsis.lines.first().map_or(0.0, |l| l.baseline);
        self.ellipsis.glyphs.iter().map(move |e| GlyphPos {
            glyph: e.glyph,
            x: self.x + e.x,
            y: self.y + e.y - base,
        })
    }
}

/// What ends a cut line.
const ELLIPSIS: &str = "\u{2026}";

/// What a text's glyph runs are made from, besides its styles and where it is: its paragraph (by
/// [`Paragraph::id`]) and how its lines are aligned. Text with the same key draws the same glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TextKey {
    paragraph: u64,
    align: TextAlign,
    /// The width the lines are aligned in, as bits; 0 for start-aligned text, which doesn't move.
    width: u32,
}

/// The key of no text.
const NO_KEY: TextKey = TextKey {
    paragraph: 0,
    align: TextAlign::Start,
    width: 0,
};

impl TextKey {
    /// Whether `a` and `b` have the same paragraph and key, without reading the paragraph: `a` may be in a
    /// layout that [lent](Held::Lent) it on.
    #[inline]
    fn same(a: &TextLayout, b: &TextLayout) -> bool {
        let width = |t: &TextLayout| {
            if t.align == TextAlign::Start {
                0
            } else {
                t.align_width.to_bits()
            }
        };
        Held::ptr_eq(&a.paragraph, &b.paragraph) && a.align == b.align && width(a) == width(b)
    }

    fn of(t: &TextLayout) -> TextKey {
        TextKey {
            paragraph: t.paragraph.id,
            align: t.align,
            width: if t.align == TextAlign::Start {
                0
            } else {
                t.align_width.to_bits()
            },
        }
    }
}

/// The list a rebuild replaces and where its texts' commands are (see [`PaintIndex`]), to move them from.
#[derive(Clone, Debug, Default)]
struct Prev {
    /// The scroll containers' windows and units, and whether their reaches hold for this build.
    windows: Vec<Window>,
    units: Vec<Unit>,
    reaches_hold: bool,
    cmds: Vec<Cmd>,
    glyphs: Vec<GlyphPos>,
    texts: Vec<Range<usize>>,
    run_ranges: Vec<Range<u32>>,
    text_runs: Vec<TextRun>,
    keys: Vec<TextKey>,
    /// The texts the build that wrote `texts`, `run_ranges` and `keys` wrote: those not at their defaults.
    drawn_texts: Vec<u32>,
}

/// A text's place in `PaintIndex::run_ranges` once a patch changed how many runs it has: recolored from its layout.
const STALE_RUNS: Range<u32> = u32::MAX..u32::MAX;

/// Where one box's commands are in the list. Every rebuild writes one per box, so it's kept small: positions are
/// `u32`, [`NO_CMD`] where the box has no such command.
#[derive(Clone, Copy, Debug)]
struct BoxCmds {
    /// Whether the box was painted at all (it isn't at `opacity: 0`).
    painted: bool,
    /// Its `PushTransform`, when it has a transform.
    transform: u32,
    /// Its `PushLayer`, when its opacity made one.
    layer: u32,
    /// The clip its `clip-path` makes.
    clip_path: u32,
    /// Its `PushClip`, when its overflow clips.
    clip: u32,
    /// The `PushTransform` its content is scrolled through, when it's a scroll container.
    scroll: u32,
    /// Where a scroll container's scrollbars start, right before its `PopClip` (see [`scrollbar_cmds`]).
    bars: u32,
    /// Its mask's commands, from the clip to its region through `MaskContent`, starting at [`NO_CMD`] without one.
    mask: Span,
    /// Its shadows, background and border.
    decor: Span,
    /// An svg's or a lottie's drawing, inside its clip.
    content: Span,
    /// Its outline, after its children and outside its clip.
    outline: Span,
    /// The `PushTransform` its group opens, when it's one (see [`groups`]): what it draws, and what's under it, is
    /// in the group's coordinates.
    group: u32,
    /// The box of the group it's in, or [`NO_CMD`]: its transform, or what it draws when it's no group, is in
    /// that one's coordinates.
    space: u32,
    /// Whether it opens nothing and draws nothing however it's laid out ([`Builder::draws_nothing`]), as a
    /// paragraph in a card doesn't: moving it or resizing it changes no command.
    inert: bool,
    /// Whether its element is of a kind that draws in its content box, an svg or a canvas
    /// ([`Builder::draws_by_kind`]), kept so a restyle needn't look at the element again.
    by_kind: bool,
}

/// A box without one of the commands [`BoxCmds`] keeps the place of.
const NO_CMD: u32 = u32::MAX;

/// No mask, in [`BoxCmds::mask`].
const NO_SPAN: Span = Span {
    start: NO_CMD,
    end: NO_CMD,
};

impl BoxCmds {
    /// Whether it opens anything: a transform, a layer, a clip, a mask, a scroll container's transform or a
    /// group's.
    fn opens(&self) -> bool {
        [
            self.transform,
            self.layer,
            self.clip_path,
            self.clip,
            self.scroll,
            self.group,
        ]
        .iter()
        .any(|&c| c != NO_CMD)
            || self.mask.start != NO_CMD
    }
}

impl Default for BoxCmds {
    fn default() -> Self {
        BoxCmds {
            painted: false,
            transform: NO_CMD,
            layer: NO_CMD,
            clip_path: NO_CMD,
            clip: NO_CMD,
            scroll: NO_CMD,
            bars: NO_CMD,
            mask: NO_SPAN,
            decor: Span::default(),
            content: Span::default(),
            outline: Span::default(),
            group: NO_CMD,
            inert: false,
            by_kind: false,
            space: NO_CMD,
        }
    }
}

impl BoxCmds {
    fn transform(&self) -> Option<usize> {
        some_cmd(self.transform)
    }

    fn layer(&self) -> Option<usize> {
        some_cmd(self.layer)
    }

    fn clip_path(&self) -> Option<usize> {
        some_cmd(self.clip_path)
    }

    fn clip(&self) -> Option<usize> {
        some_cmd(self.clip)
    }

    fn scroll(&self) -> Option<usize> {
        some_cmd(self.scroll)
    }

    fn bars(&self) -> Option<usize> {
        some_cmd(self.bars)
    }

    fn mask(&self) -> Option<Range<usize>> {
        (self.mask.start != NO_CMD).then(|| self.mask.range())
    }

    fn group(&self) -> Option<usize> {
        some_cmd(self.group)
    }
}

/// Whether a box, styled `style`, draws what's under it in coordinates of its own, moved to its place by a
/// translation (see [`group_origin`]): one that holds more than a single item, opening no transform, layer,
/// clip or mask, and not scrolled. When the box moves, its group's transform is all that changes in what it
/// holds: a resize that moves every card in a grid rewrites each card's transform and border, not its text.
fn groups(layout: &LayoutResult, b: &BoxLayout, style: &ComputedStyle) -> bool {
    layout.children(b).len() >= 2 && !style.clips() && !scrolls(style)
}

/// The origin of the group last asked about, kept for the boxes after it in the same one.
#[derive(Clone, Copy)]
struct Origins {
    group: u32,
    origin: (f32, f32),
}

impl Default for Origins {
    fn default() -> Origins {
        Origins {
            group: NO_CMD,
            origin: (0.0, 0.0),
        }
    }
}

impl Origins {
    /// [`PaintIndex::origin`] for box `g`, from the last when it's the same box.
    #[inline]
    fn of(&mut self, layout: &LayoutResult, g: u32) -> (f32, f32) {
        if g != self.group {
            (self.group, self.origin) = (g, PaintIndex::origin(layout, g));
        }
        self.origin
    }
}

/// Where the coordinates of box `rect`'s group start: its corner, down to whole pixels, so that the group's
/// translation is by whole pixels and what's in it lands on the pixels it would without one.
#[inline]
fn group_origin(rect: Rect) -> (f32, f32) {
    (floor_px(rect.x), floor_px(rect.y))
}

/// `x` rounded down, inline: on baseline x86-64, `f32::floor` is a call into libc. One of 2^23 or more is whole
/// already.
#[inline]
fn floor_px(x: f32) -> f32 {
    if x.abs() >= 8_388_608.0 || x.is_nan() {
        return x;
    }
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

/// The transform of a group at `origin` inside coordinates that start at `outer`.
#[inline]
fn group_transform(origin: (f32, f32), outer: (f32, f32)) -> Cmd {
    Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, origin.0 - outer.0, origin.1 - outer.1])
}

/// A place in the list kept by [`BoxCmds`], `None` at [`NO_CMD`].
#[inline]
fn some_cmd(at: u32) -> Option<usize> {
    (at != NO_CMD).then_some(at as usize)
}

/// A place in the list as [`BoxCmds`] keeps it, when there's a command there, or [`NO_CMD`].
#[inline]
fn cmd_at(at: Option<usize>) -> u32 {
    at.map_or(NO_CMD, cmd_index)
}

/// A place in the list as a `u32`. A list of four billion commands (over half a terabyte) can't be built.
#[inline]
fn cmd_index(at: usize) -> u32 {
    u32::try_from(at)
        .ok()
        .filter(|&a| a != NO_CMD)
        .expect("a display list has fewer than 4294967295 commands")
}

/// A range of commands, as [`BoxCmds`] keeps it.
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    start: u32,
    end: u32,
}

impl Span {
    #[inline]
    fn new(r: Range<usize>) -> Span {
        Span {
            start: cmd_index(r.start),
            end: cmd_index(r.end),
        }
    }

    #[inline]
    fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    #[inline]
    fn len(self) -> usize {
        (self.end - self.start) as usize
    }
}

/// Builds the display list of a laid-out page.
pub fn build(
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    layout: &LayoutResult,
    engine: &mut TextEngine,
    viewport: (f32, f32),
) -> DisplayList {
    build_indexed(tree, atoms, styles, layout, engine, viewport, &NO_MEDIA).0
}

/// Builds the display list of a laid-out page, and the index [`patch`] needs to change it in place.
pub fn build_indexed(
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    layout: &LayoutResult,
    engine: &mut TextEngine,
    viewport: (f32, f32),
    media: &Media,
) -> (DisplayList, PaintIndex) {
    let mut list = DisplayList {
        size: (0.0, 0.0),
        canvas: Color::WHITE,
        cmds: Vec::new(),
        glyphs: Vec::new(),
        time: 0.0,
        tracks: Vec::new(),
        animated: Vec::new(),
    };
    let mut index = PaintIndex::default();
    rebuild(
        &mut list, &mut index, tree, atoms, styles, layout, engine, viewport, media,
    );
    (list, index)
}

/// [`build_indexed`] over a list and its index, reusing their memory: what a change [`patch`] can't take
/// builds again with.
#[allow(clippy::too_many_arguments)]
pub fn rebuild(
    list: &mut DisplayList,
    index: &mut PaintIndex,
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    layout: &LayoutResult,
    engine: &mut TextEngine,
    viewport: (f32, f32),
    media: &Media,
) {
    let (canvas, propagated) = canvas_background(tree, atoms, styles);
    let lottie = std::mem::take(&mut index.lottie);
    index.builds += 1;
    let mut index_now = std::mem::take(index);
    // The old list and where its texts are become the previous build's, and their emptied buffers this one's.
    let mut prev = std::mem::take(&mut index_now.prev);
    let mut cmds = std::mem::replace(&mut prev.cmds, std::mem::take(&mut list.cmds));
    cmds.clear();
    // About as many commands as the last build made, or for a first, up to about two per box (its background and
    // border, or a group's push and pop) and one per text: room made once, not grown into by copying, and what a
    // first build leaves unused given back after (see [`fit`]).
    let made = prev.cmds.len();
    cmds.reserve(if made > 0 {
        made + made / 8
    } else {
        2 * layout.boxes.len() + layout.texts.len()
    });
    let mut glyphs = std::mem::replace(&mut prev.glyphs, std::mem::take(&mut list.glyphs));
    glyphs.clear();
    // About as many glyphs as the last build drew, or for a first, as many as the texts have.
    let drawn = prev.glyphs.len().saturating_sub(index_now.dead);
    glyphs.reserve(if drawn > 0 {
        drawn
    } else {
        layout.texts.iter().map(|t| t.paragraph.glyphs.len()).sum()
    });
    index_now.dead = 0;
    index_now.moved = 0;
    std::mem::swap(&mut prev.texts, &mut index_now.texts);
    std::mem::swap(&mut prev.run_ranges, &mut index_now.run_ranges);
    std::mem::swap(&mut prev.text_runs, &mut index_now.text_runs);
    std::mem::swap(&mut prev.keys, &mut index_now.keys);
    // Every array parallel to the boxes or texts back to its defaults, from the last build or the one before: only
    // where that build wrote when it's as long, so a build that draws a few of many children costs the few.
    let n = layout.texts.len();
    let mut older = std::mem::replace(&mut prev.drawn_texts, std::mem::take(&mut index_now.drawn_texts));
    if index_now.texts.len() == n && index_now.keys.len() == n && index_now.run_ranges.len() == n {
        for &t in &older {
            let t = t as usize;
            index_now.texts[t] = 0..0;
            index_now.keys[t] = NO_KEY;
            index_now.run_ranges[t] = 0..0;
        }
    } else {
        index_now.texts.clear();
        index_now.texts.resize(n, 0..0);
        index_now.keys.clear();
        index_now.keys.resize(n, NO_KEY);
        index_now.run_ranges.clear();
        index_now.run_ranges.resize(n, 0..0);
    }
    older.clear();
    index_now.drawn_texts = older;
    if index_now.text_space.len() == n && index_now.glyph_room.len() == n {
        for &t in &prev.drawn_texts {
            index_now.text_space[t as usize] = (NO_CMD, false);
            index_now.glyph_room[t as usize] = 0;
        }
    } else {
        index_now.text_space.clear();
        index_now.text_space.resize(n, (NO_CMD, false));
        index_now.glyph_room.clear();
        index_now.glyph_room.resize(n, 0);
    }
    if index_now.boxes.len() == layout.boxes.len() {
        for &i in &index_now.drawn_boxes {
            index_now.boxes[i as usize] = BoxCmds::default();
        }
    } else {
        index_now.boxes.clear();
        index_now.boxes.resize(layout.boxes.len(), BoxCmds::default());
    }
    index_now.drawn_boxes.clear();
    index_now.node_texts.clear();
    std::mem::swap(&mut prev.windows, &mut index_now.windows);
    std::mem::swap(&mut prev.units, &mut index_now.units);
    // Built again only because a scroll container scrolled into another chunk: the layout is the one the units
    // were marked from, so every box and text keeps its unit, and only the children that may not are marked again
    // (see [`Builder::units`]).
    prev.reaches_hold = std::mem::take(&mut index_now.reaches_hold)
        && index_now.box_units.len() == layout.boxes.len()
        && index_now.text_units.len() == layout.texts.len();
    let carried = prev.reaches_hold;
    index_now.windows.clear();
    index_now.units.clear();
    if !carried {
        index_now.box_units.clear();
        index_now.box_units.resize(layout.boxes.len(), NO_CMD);
        index_now.text_units.clear();
        index_now.text_units.resize(layout.texts.len(), NO_CMD);
    }
    index_now.text_runs.clear();
    // Each text draws from at least one run and has at least one node.
    index_now.text_runs.reserve(layout.texts.len());
    index_now.node_texts.reserve(layout.texts.len());
    let text_runs = std::mem::take(&mut index_now.work.text_runs);
    index_now.propagated = propagated;
    let svg_cache = std::mem::take(&mut index_now.svg);
    let svg_text = std::mem::take(&mut index_now.svg_text);
    let svg_gen = index_now.svg_gen.wrapping_add(1);
    let mut readers = std::mem::take(&mut index_now.readers);
    readers.clear();
    let mut b = Builder {
        tree,
        atoms,
        canvas_tag: atoms.get("canvas"),
        svg_tag: atoms.get("svg"),
        media,
        glyphs,
        prev: Some(prev),
        text_runs,
        cuts: Vec::new(),
        svg: svg_cache,
        svg_gen,
        styles,
        layout,
        engine,
        viewport,
        propagated,
        cmds,
        index: Some(index_now),
        lottie,
        svg_text,
        readers,
        read_outside: std::cell::Cell::new(false),
        origin: (0.0, 0.0),
        space: NO_CMD,
        unit: NO_CMD,
    };
    for &item in layout.root() {
        b.item(item);
    }
    *index = b.index.take().unwrap_or_default();
    // What wasn't moved from the old list is emptied to fill again, and its buffers kept for the next build.
    let mut prev = b.prev.take().unwrap_or_default();
    recycle_paths(&mut b.lottie, &mut prev.cmds);
    prev.glyphs.clear();
    prev.windows.clear();
    prev.units.clear();
    prev.reaches_hold = false;
    // Its texts, runs and keys stay as they are, at `drawn_texts`, for the next build to reset.
    prev.text_runs.clear();
    index.prev = prev;
    index.work.text_runs = std::mem::take(&mut b.text_runs);
    index.node_texts.sort_unstable();
    index.node_texts.dedup();
    index.lottie = b.lottie;
    index.svg_text = b.svg_text;
    index.readers = b.readers;
    b.svg.retain(|_, p| p.seen == svg_gen);
    (index.svg, index.svg_gen) = (b.svg, svg_gen);
    list.size = layout.size;
    list.canvas = canvas;
    list.cmds = b.cmds;
    list.glyphs = b.glyphs;
    fit(&mut list.cmds);
    // A new list: every command's tie is new.
    list.animated.clear();
    attach_tracks(list, index, tree, styles, layout, viewport, media, &mut Vec::new());
}

/// Repaints in place the boxes of `nodes` and the text they style, and the texts at `texts` (indices into the
/// layout's texts), after changes to their styles or their layout; of the boxes of `redrawn`, none of them in
/// `nodes`, it repaints only what they draw in their content box (an animation's frame, an svg's drawing), their
/// style and box being as they were. The layout must have the same boxes and texts in the same order as the one
/// the list was built from. Returns the ranges of commands that changed, merged and
/// in order. `None` means the change altered the list's shape (a box gained or lost a shadow, a layer or its
/// paint, a clip moved, text gained a line, say) and it must be built again; nothing is changed then.
#[allow(clippy::too_many_arguments)]
pub fn patch(
    list: &mut DisplayList,
    index: &mut PaintIndex,
    nodes: &[NodeId],
    redrawn: &[NodeId],
    texts: &[usize],
    tree: &Tree,
    atoms: &Atoms,
    styles: &Styles,
    layout: &LayoutResult,
    engine: &mut TextEngine,
    viewport: (f32, f32),
    media: &Media,
) -> Option<Vec<Range<usize>>> {
    let (canvas, propagated) = canvas_background(tree, atoms, styles);
    // A scroll container scrolled into a chunk that draws other children: built again, from its reaches.
    if index.reaches_hold
        || propagated != index.propagated
        || index.boxes.len() != layout.boxes.len()
        || index.texts.len() != layout.texts.len()
        || index.dead > DEAD_GLYPHS.max(list.glyphs.len().saturating_sub(index.dead))
    {
        return None;
    }
    let mut b = Builder {
        tree,
        atoms,
        canvas_tag: atoms.get("canvas"),
        svg_tag: atoms.get("svg"),
        media,
        glyphs: std::mem::take(&mut index.patch_glyphs),
        prev: None,
        text_runs: std::mem::take(&mut index.work.text_runs),
        cuts: Vec::new(),
        svg: std::mem::take(&mut index.svg),
        svg_gen: index.svg_gen,
        styles,
        layout,
        engine,
        viewport,
        propagated,
        cmds: std::mem::take(&mut index.scratch),
        index: None,
        lottie: std::mem::take(&mut index.lottie),
        svg_text: std::mem::take(&mut index.svg_text),
        readers: std::mem::take(&mut index.readers),
        read_outside: std::cell::Cell::new(false),
        origin: (0.0, 0.0),
        space: NO_CMD,
        unit: NO_CMD,
    };
    let mut work = std::mem::take(&mut index.work);
    // A change that would draw other children of a scroll container than it does is a rebuild.
    let mut result = if b.windows_hold(index, nodes, texts) {
        patch_with(&mut b, &mut work, list, index, nodes, redrawn, texts, canvas)
    } else {
        None
    };
    if let Some(ranges) = &mut result {
        let mut tied = Vec::new();
        attach_tracks(list, index, tree, styles, layout, viewport, media, &mut tied);
        if !tied.is_empty() {
            ranges.extend(tied.into_iter().map(|c| c..c + 1));
            ranges.sort_unstable_by_key(|r| r.start);
            let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
            for r in ranges.drain(..) {
                match merged.last_mut() {
                    Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
                    _ => merged.push(r),
                }
            }
            *ranges = merged;
        }
    }
    index.work = work;
    index.work.text_runs = std::mem::take(&mut b.text_runs);
    // Whatever happened, the builder's memory goes back for the next patch.
    recycle_paths(&mut b.lottie, &mut b.cmds);
    b.glyphs.clear();
    (index.patch_glyphs, index.scratch, index.svg, index.lottie) = (b.glyphs, b.cmds, b.svg, b.lottie);
    index.readers = b.readers;
    index.svg_text = b.svg_text;
    result
}

/// Moves the content of the scroll containers `nodes` to their offsets in `media`, rewriting each one's scroll
/// transform and scrollbars (to their ranges in `media` too) and nothing else. Returns the commands that changed, in order, or `None` if one isn't a scroll
/// container in the list, or one scrolled so far that other children of it are drawn: then [`slide`] its window
/// along, or [`patch`] them instead, or [`rebuild`], with nothing else changed since the list was built or patched.
pub fn scroll(
    list: &mut DisplayList,
    index: &mut PaintIndex,
    layout: &LayoutResult,
    styles: &Styles,
    media: &Media,
    nodes: &[NodeId],
) -> Option<Vec<Range<usize>>> {
    index.reaches_hold = false;
    let mut bars = std::mem::take(&mut index.work.bars);
    bars.clear();
    // Every one is checked first, so nothing changes when one can't be scrolled in place.
    for &node in nodes {
        let b = layout.box_index(node)?;
        let bc = index.boxes.get(b)?;
        let i = bc.scroll()?;
        matches!(list.cmds.get(i), Some(Cmd::PushTransform(_))).then_some(())?;
        if let Some(at) = bc.bars() {
            // Drawn where the clip is, the padding box in the coordinates the box draws in.
            let (Some(Cmd::PushClip(clip)), Some(style)) = (bc.clip().and_then(|c| list.cmds.get(c)), styles.get(node))
            else {
                return None;
            };
            let start = bars.len();
            let range = media.scroll_range.get(&node).copied().unwrap_or_default();
            scrollbar_cmds(&mut bars, clip.rect, media.scroll_offset(node), range, style);
            if !same_bars(&list.cmds, at, bars.len() - start) {
                index.work.bars = bars;
                return None;
            }
        }
        if let Some(w) = index.window(b) {
            let rect = window_rect(layout, media, b);
            if index.windows[w].rect != rect && !index.window_holds(w, rect) {
                index.reaches_hold = true;
                return None;
            }
        }
    }
    // Scrolled into another chunk that draws the same children: the window is the new one from now on.
    for &node in nodes {
        let b = layout.box_index(node)?;
        if let Some(w) = index.window(b) {
            index.move_window(w, window_rect(layout, media, b));
        }
    }
    let mut changed = std::mem::take(&mut index.work.spare);
    changed.clear();
    changed.reserve(nodes.len());
    let mut drawn = bars.drain(..);
    for &node in nodes {
        let bc = index.boxes[layout.box_index(node)?];
        let i = bc.scroll()?;
        let cmd = scroll_transform(media.scroll_offset(node));
        if list.cmds[i] != cmd {
            list.cmds[i] = cmd;
            changed.push(i..i + 1);
        }
        if let Some(at) = bc.bars() {
            let mut end = at;
            while let Some(Cmd::Fill { .. }) = list.cmds.get(end) {
                let cmd = drawn.next()?;
                if list.cmds[end] != cmd {
                    list.cmds[end] = cmd;
                    changed.push(end..end + 1);
                }
                end += 1;
            }
        }
    }
    drop(drawn);
    index.work.bars = bars;
    changed.sort_unstable_by_key(|r| r.start);
    changed.dedup();
    Some(changed)
}

/// Whether a scroll container's scrollbars, at `at` in `cmds`, are `n` commands long, as those that replace them
/// are: fills, and the container's `PopClip` after them.
fn same_bars(cmds: &[Cmd], at: usize, n: usize) -> bool {
    cmds.get(at..at + n)
        .is_some_and(|c| c.iter().all(|c| matches!(c, Cmd::Fill { .. })))
        && matches!(cmds.get(at + n), Some(Cmd::PopClip))
}

/// [`patch`]'s work, with its builder.
#[allow(clippy::too_many_arguments)]
fn patch_with(
    b: &mut Builder<'_>,
    work: &mut PatchWork,
    list: &mut DisplayList,
    index: &mut PaintIndex,
    nodes: &[NodeId],
    redrawn: &[NodeId],
    texts: &[usize],
    canvas: Color,
) -> Option<Vec<Range<usize>>> {
    let (layout, styles) = (b.layout, b.styles);
    // Build every replacement first, so a change that can't be patched leaves the list as it was. Each edit is
    // the range of the list it replaces and where its commands start in `b.cmds`.
    let PatchWork {
        edits,
        texts: redraw,
        recolors,
        changed,
        marks,
        spare,
        lotties,
        ..
    } = work;
    edits.clear();
    lotties.clear();
    redraw.clear();
    recolors.clear();
    changed.clear();
    redraw.extend(texts.iter().map(|&t| (t as u32, true)));
    let texts = redraw;
    // Nodes in order (as they usually are) find their texts from where the last left off.
    let (mut from, mut last) = (0, None);
    // The last group's origin, as most boxes in a row are in the same group (a card's), or are the group the
    // next ones are in.
    let mut origins = Origins::default();
    for &node in nodes {
        if last.is_some_and(|l| node < l) {
            from = 0;
        }
        last = Some(node);
        let rest = &index.node_texts[from..];
        from += match rest.iter().take(4).position(|&(n, _)| n >= node) {
            Some(k) => k,
            None => rest.partition_point(|&(n, _)| n < node),
        };
        texts.extend(
            index.node_texts[from..]
                .iter()
                .take_while(|&&(n, _)| n == node)
                .map(|&(_, t)| (t, false)),
        );
        let Some(i) = layout.box_index(node) else { continue };
        // A scroll container's child that isn't drawn, and still doesn't reach into view, draws nothing.
        if index.culled(i, false) {
            continue;
        }
        let bc = &index.boxes[i];
        let style = styles.get(node)?;
        let fades = b.media.fades(node);
        let (painted, layered) = (style.opacity > 0.0 || fades, style.opacity < 1.0 || fades);
        if painted != bc.painted || (painted && layered != bc.layer().is_some()) {
            return None;
        }
        if !painted {
            continue;
        }
        let ctx = b.ctx(style);
        b.origin = origins.of(layout, bc.space);
        let outer = b.local(&layout.boxes[i]);
        let transform = drawn_transform(style, outer.rect, &ctx, b.media, node);
        if transform.is_some() != bc.transform().is_some() {
            return None;
        }
        if let (Some(at), Some(t)) = (bc.transform(), transform) {
            edits.push(Edit::new(at..at + 1, b.cmds.len()));
            b.cmds.push(Cmd::PushTransform(t));
        }
        if let Some(l) = bc.layer() {
            // One that became isolated, or stopped being, is a pass more or less: a rebuild.
            let opacity = style.opacity;
            let cmd = match list.cmds.get(l) {
                Some(Cmd::PushLayer { .. }) if style.isolation == Isolation::Isolate => Cmd::PushLayer { opacity },
                Some(Cmd::PushOpacity { .. }) if style.isolation == Isolation::Auto => Cmd::PushOpacity { opacity },
                _ => return None,
            };
            edits.push(Edit::new(l..l + 1, b.cmds.len()));
            b.cmds.push(cmd);
        }
        // Clips aren't patched (on the GPU, everything inside refers to them): one that changed is a rebuild.
        // (Most boxes have none, before or now.)
        let clip_path = !matches!(style.clip_path, ClipPathValue::None);
        if clip_path || bc.clip_path().is_some() {
            match (bc.clip_path(), b.box_clip(&outer, style)) {
                (None, None) => {}
                (Some(at), Some(c)) if list.cmds.get(at) == Some(&c) => {}
                _ => return None,
            }
        }
        if let Some(c) = bc.clip()
            && list.cmds.get(c) != Some(&Cmd::PushClip(b.clip_shape(&outer, style)))
        {
            return None;
        }
        match bc.scroll() {
            Some(at) if scrolls(style) => {
                edits.push(Edit::new(at..at + 1, b.cmds.len()));
                b.cmds.push(scroll_transform(b.media.scroll_offset(node)));
            }
            None if !scrolls(style) => {}
            _ => return None,
        }
        // A mask whose region or drawing changed shape is a rebuild; what it draws can change in place.
        let at = b.cmds.len();
        let masked = !matches!(style.mask, MaskValue::None) && b.box_mask(&outer, style);
        match bc.mask() {
            None if !masked => {}
            Some(r) if masked && b.cmds.len() - at == r.len() && list.cmds.get(r.start) == b.cmds.get(at) => {
                edits.push(Edit::new(r.clone(), at));
            }
            _ => return None,
        }
        // A group moves to where it is now, and draws in its own coordinates.
        let group = transform.is_none() && !layered && bc.clip_path().is_none() && !masked;
        if (group && groups(layout, &outer, style)) != bc.group().is_some() {
            return None;
        }
        if let Some(at) = bc.group() {
            let o = origins.of(layout, i as u32);
            // Restyled where it was (a theme), its transform is as it was. (A group's is only ever a move.)
            let (x, y) = (o.0 - b.origin.0, o.1 - b.origin.1);
            if !matches!(list.cmds.get(at), Some(Cmd::PushTransform([.., tx, ty])) if *tx == x && *ty == y) {
                edits.push(Edit::new(at..at + 1, b.cmds.len()));
                b.cmds.push(group_transform(o, b.origin));
            }
            b.origin = o;
        }
        let inner = b.local(&layout.boxes[i]);
        let at = b.cmds.len();
        b.box_decor(&inner, style);
        if b.cmds.len() - at != bc.decor.len() {
            return None;
        }
        edits.push(Edit::new(bc.decor.range(), at));
        let at = b.cmds.len();
        b.content(&inner, style);
        if b.cmds.len() - at != bc.content.len() {
            return None;
        }
        edits.push(Edit::new(bc.content.range(), at));
        if let Some(bars) = bc.bars() {
            let at = b.cmds.len();
            let range = b.media.scroll_range.get(&node).copied().unwrap_or_default();
            scrollbar_cmds(
                &mut b.cmds,
                inner.padding_box(),
                b.media.scroll_offset(node),
                range,
                style,
            );
            let n = b.cmds.len() - at;
            if !same_bars(&list.cmds, bars, n) {
                return None;
            }
            edits.push(Edit::new(bars..bars + n, at));
        }
        let at = b.cmds.len();
        b.box_outline(&inner, style);
        if b.cmds.len() - at != bc.outline.len() {
            return None;
        }
        edits.push(Edit::new(bc.outline.range(), at));
        // Restyled, it may draw something somewhere else (a lottie that started), or nothing anywhere now. One
        // that draws something here, or opens something, isn't.
        let drew = bc.decor.len() + bc.content.len() + bc.outline.len() > 0;
        let inert = !drew && !bc.opens() && b.draws_nothing(node, style, bc.by_kind);
        index.boxes[i].inert = inert;
    }
    // A box that only draws something else in its content box keeps the rest of what it drew.
    for &node in redrawn {
        let Some(i) = layout.box_index(node) else { continue };
        let bc = &index.boxes[i];
        if !bc.painted {
            continue;
        }
        let style = styles.get(node)?;
        let g = if bc.group == NO_CMD { bc.space } else { i as u32 };
        b.origin = origins.of(layout, g);
        let at = b.cmds.len();
        let inner = b.local(&layout.boxes[i]);
        // An animation is drawn over what it drew, unchanged commands untouched (a list of spinners).
        if b.lottie_fits(&inner, style, &list.cmds[bc.content.range()]) {
            lotties.push((i, b.origin));
            continue;
        }
        b.content(&inner, style);
        if b.cmds.len() - at != bc.content.len() {
            return None;
        }
        edits.push(Edit::new(bc.content.range(), at));
    }
    // A text laid out again, and restyled too, is laid out again.
    texts.sort_unstable_by_key(|&(t, laid_out)| (t, !laid_out));
    texts.dedup_by_key(|t| t.0);
    // With nothing restyled, text drawn as one glyph run takes its new glyphs straight into its command.
    let lane = nodes.is_empty();
    for &mut (t, laid_out) in texts {
        if index.culled(t as usize, true) {
            continue;
        }
        // Selected text draws its highlights again with its glyphs.
        let lit = !b.highlights(t as usize).is_empty();
        if lane && laid_out && !lit && lane_text(layout, index, list, t as usize, &mut origins, changed) {
            continue;
        }
        // Text that only moved (a row pushed down, in a group whose whole-pixel corner moved by a fraction less
        // or more) moves its glyph runs.
        if laid_out && !lit {
            b.origin = origins.of(layout, index.text_space.get(t as usize).map_or(NO_CMD, |s| s.0));
            if moved_text_in_place(b, index, list, t as usize, changed) {
                continue;
            }
        }
        let range = index.texts.get(t as usize)?.clone();
        // Text only restyled is where it was: when its color is all that changed, its runs are recolored.
        if !laid_out && !lit {
            let runs = index.run_ranges.get(t as usize).cloned().unwrap_or(STALE_RUNS);
            let recolored = if runs == STALE_RUNS {
                b.recolor(t as usize, &list.cmds[range.clone()], range.start, recolors)
            } else {
                let runs = &index.text_runs[runs.start as usize..runs.end as usize];
                recolor_runs(styles, runs, range.clone(), recolors)
            };
            if recolored {
                continue;
            }
        }
        let at = b.cmds.len();
        b.origin = origins.of(layout, index.text_space.get(t as usize).map_or(NO_CMD, |s| s.0));
        b.text(t as usize);
        if b.cmds.len() - at != range.len() {
            return None;
        }
        // Drawn now from a layout its key may not say (aligned in another width, say): a rebuild makes it again.
        if let Some(k) = index.keys.get_mut(t as usize) {
            *k = NO_KEY;
        }
        // What it draws from now, in place, unless it has more or fewer runs than it had.
        let runs = index.run_ranges.get(t as usize).cloned().unwrap_or(STALE_RUNS);
        if runs != STALE_RUNS && runs.len() == b.text_runs.len() {
            index.text_runs[runs.start as usize..runs.end as usize].copy_from_slice(&b.text_runs);
        } else if let Some(r) = index.run_ranges.get_mut(t as usize) {
            *r = STALE_RUNS;
        }
        edits.push(Edit::new(range, at));
    }
    list.canvas = canvas;
    list.size = layout.size;
    for Edit { start, end, from } in edits.drain(..) {
        let from = from as usize;
        for (k, at) in (start as usize..end as usize).enumerate() {
            if let Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } = b.cmds[from + k]
            {
                let new = &b.glyphs[run.range()];
                match &mut list.cmds[at] {
                    Cmd::Glyphs {
                        font: f,
                        size: s,
                        color: c,
                        skew: sk,
                        blur: bl,
                        origin: o,
                        glyphs,
                    } => {
                        let now = (font, size, color, skew, blur, origin);
                        if (*f, *s, *c, *sk, *bl, *o) != now || list.glyphs[glyphs.range()] != *new {
                            (*f, *s, *c, *sk, *bl, *o) = now;
                            if glyphs.len() == new.len() {
                                list.glyphs[glyphs.range()].copy_from_slice(new);
                            } else {
                                index.dead += glyphs.len();
                                *glyphs = append_run(&mut list.glyphs, new);
                            }
                            changed.push(at..at + 1);
                        }
                    }
                    old => {
                        let cmd = Cmd::Glyphs {
                            font,
                            size,
                            color,
                            skew,
                            blur,
                            origin,
                            glyphs: append_run(&mut list.glyphs, new),
                        };
                        // The replaced command goes back to be emptied with the rest.
                        b.cmds[from + k] = std::mem::replace(old, cmd);
                        changed.push(at..at + 1);
                    }
                }
                continue;
            }
            let cmd = &mut b.cmds[from + k];
            if list.cmds[at] != *cmd {
                if let Cmd::Glyphs { glyphs, .. } = &list.cmds[at] {
                    index.dead += glyphs.len();
                }
                // The replaced command goes back to be emptied with the rest.
                std::mem::swap(&mut list.cmds[at], cmd);
                changed.push(at..at + 1);
            }
        }
    }
    for &(i, origin) in lotties.iter() {
        let b_layout = &layout.boxes[i];
        let range = index.boxes[i].content.range();
        let start = range.start;
        b.origin = origin;
        let inner = b.local(b_layout);
        let drawn = styles.get(b_layout.node).is_some_and(|style| {
            b.lottie_redraw(&inner, style, &mut list.cmds[range], |k| {
                changed.push(start + k..start + k + 1)
            })
        });
        debug_assert!(drawn, "an animation that fit didn't draw");
    }
    for &(at, color) in recolors.iter() {
        if let Cmd::Glyphs { color: c, .. } = &mut list.cmds[at]
            && *c != color
        {
            *c = color;
            changed.push(at..at + 1);
        }
    }
    Some(merge_changes(changed, marks, &list.cmds, std::mem::take(spare)))
}

/// Draws text `t`, laid out again with nothing restyled, in place in `list`, as [`Builder::text`] and the edit
/// Moves text `t`'s glyph runs in `list` to where it is now, from `b`'s origin, when it's the paragraph it was,
/// drawn as glyph runs alone, as [`Builder::moved_text`] takes it into a new list. Pushes the commands that changed
/// to `changed`; returns false, changing nothing, when it isn't drawn so.
fn moved_text_in_place(
    b: &Builder<'_>,
    index: &PaintIndex,
    list: &mut DisplayList,
    t: usize,
    changed: &mut Vec<Range<usize>>,
) -> bool {
    let (styles, text) = (b.styles, &b.layout.texts[t]);
    let key = TextKey::of(text);
    let (Some(range), Some(runs)) = (index.texts.get(t).cloned(), index.run_ranges.get(t).cloned()) else {
        return false;
    };
    if key.paragraph == 0
        || index.keys.get(t) != Some(&key)
        || runs == STALE_RUNS
        || runs.end as usize > index.text_runs.len()
        || range.end > list.cmds.len()
        || b.cut_limit(text).is_some()
        || text
            .content
            .spans
            .iter()
            .any(|s| !s.range.is_empty() && styles.get(s.node).is_some_and(span_decorated))
        || text
            .content
            .run_styles
            .iter()
            .any(|r| styles.get(r.node).is_some_and(adorned))
        || !list.cmds[range.clone()].iter().all(|c| matches!(c, Cmd::Glyphs { .. }))
    {
        return false;
    }
    let runs = &index.text_runs[runs.start as usize..runs.end as usize];
    let mut drawn = 0;
    for r in runs {
        match *r {
            TextRun::Cut => return false,
            TextRun::Span(_) => {}
            TextRun::Glyphs { drawn: was, style, .. } => {
                let now = text
                    .content
                    .run_styles
                    .get(style as usize)
                    .and_then(|r| styles.get(r.node));
                if now.map(drawn_in) != Some(was) {
                    return false;
                }
                drawn += usize::from(was);
            }
        }
    }
    if drawn != range.len() {
        return false;
    }
    let local = [text.rect.x - b.origin.0, text.rect.y - b.origin.1];
    let mut at = range.start;
    for r in runs {
        let &TextRun::Glyphs { drawn: true, style, .. } = r else {
            continue;
        };
        let run = &text.content.run_styles[style as usize];
        let Some(s) = styles.get(run.node) else { continue };
        let now = (s.color, if run.synthetic_italic { ITALIC_SKEW } else { 0.0 }, local);
        if let Cmd::Glyphs {
            color, skew, origin, ..
        } = &mut list.cmds[at]
            && (*color, *skew, *origin) != now
        {
            (*color, *skew, *origin) = now;
            changed.push(at..at + 1);
        }
        at += 1;
    }
    true
}

/// [`patch_with`] makes of it would, when it was drawn as one glyph run and is laid out as one again, in the same
/// style, on one line with nothing cut: every other command it could draw depends on its style alone. Pushes its
/// command to `changed` if it changed; returns false, changing nothing, when the text isn't drawn so.
fn lane_text(
    layout: &LayoutResult,
    index: &mut PaintIndex,
    list: &mut DisplayList,
    t: usize,
    origins: &mut Origins,
    changed: &mut Vec<Range<usize>>,
) -> bool {
    let (Some(range), Some(&(space, cut)), Some(runs)) =
        (index.texts.get(t), index.text_space.get(t), index.run_ranges.get(t))
    else {
        return false;
    };
    let style = match index.text_runs.get(runs.start as usize) {
        Some(&TextRun::Glyphs { drawn: true, style, .. }) if runs.len() == 1 && !cut && range.len() == 1 => style,
        _ => return false,
    };
    let text = &layout.texts[t];
    let p = &text.paragraph;
    let Some(first) = p.glyphs.first() else { return false };
    if !text.content.spans.is_empty()
        || p.lines.len() > 1
        || first.style != style
        || !p.one_style
            && p.glyphs[1..]
                .iter()
                .any(|g| g.font != first.font || g.size != first.size || g.style != style)
    {
        return false;
    }
    let at = range.start;
    let DisplayList { cmds, glyphs: all, .. } = list;
    let Some(Cmd::Glyphs {
        font,
        size,
        origin,
        glyphs,
        ..
    }) = cmds.get_mut(at)
    else {
        return false;
    };
    let o = origins.of(layout, space);
    let now = [text.rect.x - o.0, text.rect.y - o.1];
    let shift = p.lines.first().map_or(0.0, |l| text.shift(l));
    let place = |g: &sprig_text::Glyph| GlyphPos {
        glyph: g.glyph,
        x: g.x + shift,
        y: g.y,
    };
    let mut same = *font == first.font && *size == first.size && *origin == now;
    // The glyphs past the run's end that are its room, in no run (and so counted dead).
    let n = p.glyphs.len();
    let room = match index.glyph_room.get(t) {
        Some(&end) if end > glyphs.end => end,
        _ => glyphs.end,
    };
    if glyphs.len() == n {
        // Written whether or not it's the same, without a branch on each: most change when any do.
        for (old, g) in all[glyphs.range()].iter_mut().zip(&p.glyphs) {
            let new = place(g);
            same &= *old == new;
            *old = new;
        }
    } else if (room - glyphs.start) as usize >= n {
        // More or fewer, in its room: what it no longer draws is dead, what it draws again isn't.
        index.dead = (index.dead + glyphs.len()).saturating_sub(n);
        let start = glyphs.start as usize;
        for (old, g) in all[start..start + n].iter_mut().zip(&p.glyphs) {
            *old = place(g);
        }
        glyphs.end = glyphs.start + n as u32;
        if let Some(r) = index.glyph_room.get_mut(t) {
            *r = room;
        }
        same = false;
    } else {
        // Moved to the end of the list with room to grow by half again: its room before is all dead now, and
        // its room after.
        let spare = (n / 2).max(2);
        index.dead += (room - glyphs.start) as usize + spare;
        let start = all.len() as u32;
        all.extend(p.glyphs.iter().map(place));
        all.resize(all.len() + spare, GlyphPos::default());
        *glyphs = GlyphRun {
            start,
            end: start + n as u32,
        };
        if let Some(r) = index.glyph_room.get_mut(t) {
            *r = all.len() as u32;
        }
        same = false;
    }
    // Drawn now from a layout its key may not say, as [`patch_with`] has it.
    index.keys[t] = NO_KEY;
    if !same {
        (*font, *size, *origin) = (first.font, first.size, now);
        changed.push(at..at + 1);
    }
    true
}

/// Adds `glyphs` to the end of `to`, as a run.
fn append_run(to: &mut Vec<GlyphPos>, glyphs: &[GlyphPos]) -> GlyphRun {
    let start = to.len() as u32;
    to.extend_from_slice(glyphs);
    GlyphRun {
        start,
        end: to.len() as u32,
    }
}

/// Recolors a text whose commands are `cmds` from what it drew from, `runs`, when its color is all that changed:
/// each run is drawn or not as it was, and no inline element draws a background or border now or did before.
/// Pushes each run's command and color to `out`; returns false, pushing nothing, otherwise.
fn recolor_runs(styles: &Styles, runs: &[TextRun], cmds: Range<usize>, out: &mut Vec<(usize, Color)>) -> bool {
    let mark = out.len();
    let mut at = cmds.start;
    for &run in runs {
        match run {
            TextRun::Cut => {
                out.truncate(mark);
                return false;
            }
            TextRun::Span(node) => {
                if styles.get(node).is_some_and(span_decorated) {
                    out.truncate(mark);
                    return false;
                }
            }
            TextRun::Glyphs { node, drawn, .. } => {
                let style = styles.get(node).filter(|s| drawn_in(s));
                if style.is_some() != drawn || styles.get(node).is_some_and(adorned) {
                    out.truncate(mark);
                    return false;
                }
                if let Some(style) = style {
                    out.push((at, style.color));
                    at += 1;
                }
            }
        }
    }
    // Every command is a run: none was a decoration.
    if at != cmds.end {
        out.truncate(mark);
        return false;
    }
    true
}

/// Changes below this many are merged by sorting them; more, by marking a bit per command.
const SORTED_CHANGES: usize = 256;

/// The most commands between two changed ranges that [`merge_changes`] joins them across.
const JOINED_GAP: usize = 6;

/// Whether two changed ranges with `gap` between them are handed out as one: when it's only the transforms
/// around groups (one group's end and the next one's start, as a theme that recolors every card leaves), which
/// a renderer passes over unchanged, so it has one range to visit rather than one for each group.
fn joins(gap: &[Cmd]) -> bool {
    gap.len() <= JOINED_GAP
        && gap
            .iter()
            .all(|c| matches!(c, Cmd::PushTransform(_) | Cmd::PopTransform))
}

/// Merges changed ranges of `cmds` into ranges in order, joining those that touch or that only transforms
/// separate ([`joins`]), emptying `changed`. Many are marked in `marks` and read back in order, rather than
/// sorted.
fn merge_changes(
    changed: &mut Vec<Range<usize>>,
    marks: &mut Vec<u64>,
    cmds: &[Cmd],
    mut merged: Vec<Range<usize>>,
) -> Vec<Range<usize>> {
    // The one list a patch hands out, given back by the host to fill again, sized once.
    merged.clear();
    merged.reserve(changed.len());
    if changed.len() < SORTED_CHANGES {
        changed.sort_unstable_by_key(|r| r.start);
        for r in changed.drain(..) {
            match merged.last_mut() {
                Some(m) if m.end >= r.start || joins(&cmds[m.end..r.start]) => m.end = m.end.max(r.end),
                _ => merged.push(r),
            }
        }
        return merged;
    }
    marks.clear();
    marks.resize(cmds.len().div_ceil(64), 0);
    for r in changed.drain(..) {
        for i in r {
            marks[i / 64] |= 1 << (i % 64);
        }
    }
    for (w, &word) in marks.iter().enumerate() {
        let mut bits = word;
        while bits != 0 {
            let skip = bits.trailing_zeros() as usize;
            let run = (bits >> skip).trailing_ones() as usize;
            let (start, end) = (w * 64 + skip, w * 64 + skip + run);
            match merged.last_mut() {
                Some(m) if m.end == start || joins(&cmds[m.end..start]) => m.end = end,
                _ => merged.push(start..end),
            }
            bits = if skip + run >= 64 {
                0
            } else {
                bits & !((1 << (skip + run)) - 1)
            };
        }
    }
    merged
}

/// Whether text in this style has decoration lines drawn through it.
fn decorated(style: &ComputedStyle) -> bool {
    !style.decorations.is_none()
}

/// Whether text in this style draws more than its glyphs: decoration lines or shadows (which only drawing it
/// again makes).
fn adorned(style: &ComputedStyle) -> bool {
    decorated(style) || !style.text_shadow.is_empty()
}

/// Whether text in this style is drawn: visible, and not transparent.
fn drawn_in(style: &ComputedStyle) -> bool {
    style.visibility == Visibility::Visible && !style.color.is_transparent()
}

/// The font metrics (as fractions of the font size) and edges an inline element's line fragments are measured
/// with.
struct SpanEdges {
    ascent: f32,
    descent: f32,
    /// Padding plus border, top, right, bottom, left.
    outer: [f32; 4],
    border: [f32; 4],
}

/// Inline element `span`'s fragment on `line` of text `t`, which starts at `at`: around its glyphs there, as tall as its font, out to
/// its border edge and rounded by its radii. None if it has no glyphs on that line.
fn span_fragment(
    t: &TextLayout,
    at: (f32, f32),
    line: &Line,
    span: &InlineSpan,
    style: &ComputedStyle,
    ctx: &LengthCtx,
    edges: &SpanEdges,
) -> Option<RRect> {
    let p = &t.paragraph;
    let shift = t.shift(line);
    let mut x0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    for g in &p.glyphs[line.glyphs.clone()] {
        if span.range.contains(&(g.cluster as usize)) {
            let x = g.x + shift;
            x0 = x0.min(x);
            x1 = x1.max(x + g.advance);
        }
    }
    if x0 >= x1 {
        return None;
    }
    let outer = edges.outer;
    let rect = Rect::new(
        at.0 + x0 - outer[3],
        at.1 + line.baseline - edges.ascent * style.font_size - outer[0],
        x1 - x0 + outer[1] + outer[3],
        (edges.ascent + edges.descent) * style.font_size + outer[0] + outer[2],
    );
    Some(RRect::new(rect, radii(style, rect, ctx)))
}

/// Whether an inline element draws a background, border or outline around its text.
fn span_decorated(style: &ComputedStyle) -> bool {
    let decorated = !style.background_color.resolve(style.color).is_transparent()
        || style.background_image.is_some()
        || !style.box_shadow.is_empty()
        || style.border_style.iter().any(|&s| s != BorderStyle::None)
        || style.outline_style != BorderStyle::None;
    decorated && style.visibility == Visibility::Visible
}

/// A paragraph's glyph runs, as `(start, end)` glyph indices: consecutive glyphs of one font, size and style.
fn glyph_runs(p: &Paragraph) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        let first = p.glyphs.get(i)?;
        let j = p.glyphs[i + 1..]
            .iter()
            .position(|g| g.font != first.font || g.size != first.size || g.style != first.style)
            .map_or(p.glyphs.len(), |k| i + 1 + k);
        let run = (i, j);
        i = j;
        Some(run)
    })
}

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
/// the transform alone (a mask, a clip path or a canvas, whose textures are where they're drawn): a transition of
/// it then isn't tied to the command, which is painted again each frame instead.
fn pins_transform(cmds: &[Cmd], at: usize) -> bool {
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
            Cmd::PushMask { .. } | Cmd::PushClipPath(_) | Cmd::Host { .. } | Cmd::Effect { .. } => return true,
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
fn drawn_transform(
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

/// CSS propagates the root's background to the canvas, or the body's when the root has none.
fn canvas_background(tree: &Tree, atoms: &Atoms, styles: &Styles) -> (Color, Option<NodeId>) {
    let tag = |n: NodeId, name: &str| tree.element(n).is_some_and(|e| Some(e.tag) == atoms.get(name));
    let Some(html) = tree.children(tree.root()).find(|&n| tag(n, "html")) else {
        return (Color::WHITE, None);
    };
    let bg = |n: NodeId| {
        styles
            .get(n)
            .map(|s| s.background_color.resolve(s.color))
            .filter(|c| !c.is_transparent())
    };
    if let Some(c) = bg(html) {
        return (over_white(c), Some(html));
    }
    if let Some(body) = tree.children(html).find(|&n| tag(n, "body"))
        && let Some(c) = bg(body)
    {
        return (over_white(c), Some(body));
    }
    (Color::WHITE, None)
}

fn over_white(c: Color) -> Color {
    let a = c.a;
    Color::rgba(c.r * a + (1.0 - a), c.g * a + (1.0 - a), c.b * a + (1.0 - a), 1.0)
}

impl<'a> Builder<'a> {
    fn ctx(&self, style: &ComputedStyle) -> LengthCtx {
        style.length_ctx(self.styles.root, self.viewport)
    }

    /// Box `b` in the coordinates being drawn in.
    #[inline]
    fn local(&self, b: &BoxLayout) -> BoxLayout {
        let (x, y) = self.origin;
        BoxLayout {
            rect: Rect::new(b.rect.x - x, b.rect.y - y, b.rect.w, b.rect.h),
            ..b.clone()
        }
    }

    /// Where text `t` starts in the coordinates being drawn in.
    #[inline]
    fn text_at(&self, t: &TextLayout) -> (f32, f32) {
        (t.rect.x - self.origin.0, t.rect.y - self.origin.1)
    }

    fn item(&mut self, item: Item) {
        match item {
            Item::Box(i) => self.boxed(i),
            Item::Text(i) => self.text(i),
        }
    }

    fn boxed(&mut self, i: usize) {
        let layout = self.layout;
        let Some(style) = self.styles.get(layout.boxes[i].node) else {
            return;
        };
        let fades = self.media.fades(layout.boxes[i].node);
        if style.opacity <= 0.0 && !fades {
            return;
        }
        let outer = self.local(&layout.boxes[i]);
        let b = &outer;
        let transform = drawn_transform(style, b.rect, &self.ctx(style), self.media, b.node);
        let transform_at = self.cmds.len();
        if let Some(t) = transform {
            self.cmds.push(Cmd::PushTransform(t));
        }
        // Below full opacity, it multiplies the alpha of what it draws, unless it's isolated in a layer of its own.
        let layer = style.opacity < 1.0 || fades;
        let isolated = style.isolation == Isolation::Isolate;
        let layer_at = self.cmds.len();
        if layer {
            self.cmds.push(match isolated {
                true => Cmd::PushLayer { opacity: style.opacity },
                false => Cmd::PushOpacity { opacity: style.opacity },
            });
        }
        let clip_path_at = self.cmds.len();
        let clip_path = self.box_clip(b, style);
        let clipped = clip_path.is_some();
        self.cmds.extend(clip_path);
        let mask_at = self.cmds.len();
        let masked = self.box_mask(b, style);
        let mask = masked.then_some(mask_at..self.cmds.len());
        // A group draws itself and what it holds in its own coordinates.
        let group = transform.is_none() && !layer && !clipped && !masked && groups(layout, b, style);
        let (origin, space) = (self.origin, self.space);
        let group_at = self.cmds.len();
        let inner;
        let b = if group {
            let o = group_origin(layout.boxes[i].rect);
            self.cmds.push(group_transform(o, origin));
            (self.origin, self.space) = (o, i as u32);
            inner = self.local(&layout.boxes[i]);
            &inner
        } else {
            b
        };
        let start = self.cmds.len();
        self.box_decor(b, style);
        let end = self.cmds.len();
        if let Some(index) = &mut self.index {
            index.box_units[i] = self.unit;
            index.drawn_boxes.push(i as u32);
            index.boxes[i] = BoxCmds {
                painted: true,
                transform: cmd_at(transform.map(|_| transform_at)),
                layer: cmd_at(layer.then_some(layer_at)),
                clip_path: cmd_at(clipped.then_some(clip_path_at)),
                clip: NO_CMD,
                scroll: NO_CMD,
                bars: NO_CMD,
                mask: mask.map_or(NO_SPAN, Span::new),
                decor: Span::new(start..end),
                content: Span::default(),
                outline: Span::default(),
                group: cmd_at(group.then_some(group_at)),
                space,
                inert: false,
                by_kind: false,
            };
        }
        let clip = style.clips();
        if clip {
            if let Some(index) = &mut self.index {
                index.boxes[i].clip = cmd_index(self.cmds.len());
            }
            let shape = self.clip_shape(b, style);
            self.cmds.push(Cmd::PushClip(shape));
        }
        let content = self.cmds.len();
        self.content(b, style);
        if let Some(index) = &mut self.index {
            index.boxes[i].content = Span::new(content..self.cmds.len());
        }
        // A scroll container's children move through a transform of their own, even unscrolled, so scrolling
        // rewrites it alone.
        let scrolled = scrolls(style);
        if scrolled {
            if let Some(index) = &mut self.index {
                index.boxes[i].scroll = cmd_index(self.cmds.len());
            }
            self.cmds.push(scroll_transform(self.media.scroll_offset(b.node)));
        }
        let layout = self.layout;
        // A scroll container that clips draws only the children that reach into its window: all of them are
        // units first, one after another, then those drawn are.
        let unit = self.unit;
        let children = layout.children(b);
        let first = match &mut self.index {
            Some(index) if scrolled && clip => {
                let rect = window_rect(layout, self.media, i);
                let first = index.units.len() as u32;
                index.windows.push(Window {
                    scroller: i as u32,
                    rect,
                    first,
                    count: children.len() as u32,
                    sorted: false,
                    span: (0, children.len() as u32),
                });
                Some((first, index.windows.len() as u32 - 1, rect))
            }
            _ => None,
        };
        if let Some((_, w, rect)) = first {
            self.units(i, children, w, rect);
        }
        // Only the children that may be drawn are looked at: those in a sorted window's span.
        let (from, to) = match (&first, &self.index) {
            (Some((_, w, _)), Some(index)) => index.windows[*w as usize].span,
            _ => (0, children.len() as u32),
        };
        let first = first.map(|(first, ..)| first);
        for (k, &child) in children.iter().enumerate().take(to as usize).skip(from as usize) {
            let start = self.cmds.len();
            if let (Some(first), Some(index)) = (first, &self.index) {
                let u = first + k as u32;
                if !index.units[u as usize].drawn {
                    continue;
                }
                self.unit = u;
            }
            self.item(child);
            if let (Some(_), Some(index)) = (first, &mut self.index) {
                index.units[self.unit as usize].cmds = Span::new(start..self.cmds.len());
            }
        }
        self.unit = unit;
        if scrolled {
            self.cmds.push(Cmd::PopTransform);
            if clip {
                if let Some(index) = &mut self.index {
                    index.boxes[i].bars = cmd_index(self.cmds.len());
                }
                let range = self.media.scroll_range.get(&b.node).copied().unwrap_or_default();
                let offset = self.media.scroll_offset(b.node);
                scrollbar_cmds(&mut self.cmds, b.padding_box(), offset, range, style);
            }
        }
        if clip {
            self.cmds.push(Cmd::PopClip);
        }
        let outline = self.cmds.len();
        self.box_outline(b, style);
        if self.index.is_some() {
            let by_kind = self.draws_by_kind(b.node);
            let draws_nothing = self.draws_nothing(b.node, style, by_kind);
            if let Some(index) = &mut self.index {
                let bc = &mut index.boxes[i];
                bc.outline = Span::new(outline..self.cmds.len());
                bc.inert = !bc.opens() && draws_nothing;
                bc.by_kind = by_kind;
            }
        }
        if group {
            self.cmds.push(Cmd::PopTransform);
            (self.origin, self.space) = (origin, space);
        }
        if masked {
            self.cmds.push(Cmd::PopMask);
            self.cmds.push(Cmd::PopClip);
        }
        if clipped {
            self.cmds.push(Cmd::PopClip);
        }
        if layer {
            self.cmds.push(if isolated { Cmd::PopLayer } else { Cmd::PopOpacity });
        }
        if transform.is_some() {
            self.cmds.push(Cmd::PopTransform);
        }
    }

    /// What a replaced element draws in its content box: an svg's shapes, or a lottie's animation.
    fn content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        self.svg_content(b, style);
        self.lottie_content(b, style);
        self.image_content(b, style);
    }

    /// An `img` element's image, sized and placed in its content box by `object-fit` and `object-position`, and
    /// clipped to it, rounded as the padding edge's corners continue inward.
    fn image_content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if self.media.images.is_empty() || style.visibility != Visibility::Visible {
            return;
        }
        let Some(image) = self.media.images.get(&b.node) else {
            return;
        };
        let ctx = self.ctx(style);
        let content = RRect::new(b.rect, radii(style, b.rect, &ctx))
            .inset(b.border)
            .inset(b.padding);
        let c = content.rect;
        let (iw, ih) = (image.width() as f32, image.height() as f32);
        if !(c.w > 0.0 && c.h > 0.0) {
            return;
        }
        let contain = (c.w / iw).min(c.h / ih);
        let (w, h) = match style.object_fit {
            ObjectFit::Fill => (c.w, c.h),
            ObjectFit::Contain => (iw * contain, ih * contain),
            ObjectFit::Cover => {
                let s = (c.w / iw).max(c.h / ih);
                (iw * s, ih * s)
            }
            ObjectFit::None => (iw, ih),
            ObjectFit::ScaleDown => (iw * contain.min(1.0), ih * contain.min(1.0)),
        };
        let (px_, py_) = style.object_position;
        let dest = Rect::new(c.x + px_.resolve(c.w - w, &ctx), c.y + py_.resolve(c.h - h, &ctx), w, h);
        let tile = Tile {
            origin: [dest.x, dest.y],
            size: [w, h],
            repeat: [false; 2],
        };
        let smooth = style.image_rendering == ImageRendering::Auto;
        let image = image.clone();
        let covers = dest.x <= c.x && dest.y <= c.y && dest.right() >= c.right() && dest.bottom() >= c.bottom();
        if covers {
            self.cmds.push(Cmd::Image {
                image,
                tile,
                shape: content,
                smooth,
            });
            return;
        }
        let (x0, y0) = (dest.x.max(c.x), dest.y.max(c.y));
        let (x1, y1) = (dest.right().min(c.right()), dest.bottom().min(c.bottom()));
        if !(x1 > x0 && y1 > y0) {
            return;
        }
        let shape = RRect::new(Rect::new(x0, y0, x1 - x0, y1 - y0), [0.0; 4]);
        let rounded = !content.is_rect();
        if rounded {
            self.cmds.push(Cmd::PushClip(content));
        }
        self.cmds.push(Cmd::Image {
            image,
            tile,
            shape,
            smooth,
        });
        if rounded {
            self.cmds.push(Cmd::PopClip);
        }
    }

    /// A `lottie` element's animation, at the media's time, fitted into its content box and centered. It plays
    /// once and holds its last frame, or loops with a `loop` attribute.
    fn lottie_content(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        let Some((anim, frame, to_page, frame_rect)) = self.lottie_fit(b, style) else {
            return;
        };
        self.cmds.push(Cmd::PushClip(RRect::new(frame_rect, [0.0; 4])));
        anim.draw_with(frame, &to_page, &mut self.cmds, &mut self.lottie);
        self.cmds.push(Cmd::PopClip);
    }

    /// Whether [`Builder::lottie_redraw`] can draw box `b`'s animation over `was`, what it drew in its content
    /// box: an animation drawn in as many commands as before, none of them glyphs.
    fn lottie_fits(&mut self, b: &BoxLayout, style: &ComputedStyle, was: &[Cmd]) -> bool {
        let Some((anim, frame, to_page, _)) = self.lottie_fit(b, style) else {
            return false;
        };
        match was {
            [Cmd::PushClip(_), inner @ .., Cmd::PopClip] => {
                !inner.iter().any(|c| matches!(c, Cmd::Glyphs { .. }))
                    && anim.drawn_len(frame, &to_page, &mut self.lottie) == inner.len()
            }
            _ => false,
        }
    }

    /// Draws box `b`'s animation over `into`, what it drew in its content box, as [`Builder::lottie_content`]
    /// draws it, when [`Builder::lottie_fits`] says it can, calling `changed` with the index in `into` of each
    /// command that changed; returns false, changing nothing, when it can't.
    fn lottie_redraw(
        &mut self,
        b: &BoxLayout,
        style: &ComputedStyle,
        into: &mut [Cmd],
        mut changed: impl FnMut(usize),
    ) -> bool {
        let Some((anim, frame, to_page, frame_rect)) = self.lottie_fit(b, style) else {
            return false;
        };
        let n = into.len();
        if n < 2
            || !anim.draw_in_place(frame, &to_page, &mut into[1..n - 1], &mut self.lottie, |k| {
                changed(k + 1)
            })
        {
            return false;
        }
        let clip = Cmd::PushClip(RRect::new(frame_rect, [0.0; 4]));
        if into[0] != clip {
            into[0] = clip;
            changed(0);
        }
        true
    }

    /// Where a `lottie` element's animation draws, if it does: the animation, its frame at the media's time, the
    /// transform fitting it into the content box, centered, and the composition's frame on the page.
    fn lottie_fit(
        &self,
        b: &BoxLayout,
        style: &ComputedStyle,
    ) -> Option<(&'a lottie::Animation, f32, vector::Transform, Rect)> {
        if style.visibility != Visibility::Visible {
            return None;
        }
        let Playing {
            animation: anim,
            looping,
        } = self.media.playing.get(&b.node)?;
        let content = b.rect.inset(b.border).inset(b.padding);
        if content.w <= 0.0 || content.h <= 0.0 {
            return None;
        }
        let s = (content.w / anim.width).min(content.h / anim.height);
        let to_page = [
            s,
            0.0,
            0.0,
            s,
            content.x + (content.w - anim.width * s) / 2.0,
            content.y + (content.h - anim.height * s) / 2.0,
        ];
        let frame = anim.frame_at(self.media.time, *looping);
        // The composition's frame clips it, as a web player's does; it also bounds what a mask draws into.
        let frame_rect = Rect {
            x: to_page[4],
            y: to_page[5],
            w: anim.width * s,
            h: anim.height * s,
        };
        Some((anim, frame, to_page, frame_rect))
    }

    /// What a box's overflow clips its contents to: its padding box.
    fn clip_shape(&self, b: &BoxLayout, style: &ComputedStyle) -> RRect {
        let ctx = self.ctx(style);
        RRect::new(b.rect, radii(style, b.rect, &ctx)).inset(b.border)
    }

    /// A box's shadows, background and border, if it's visible, and a canvas's host slot.
    fn box_decor(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if style.visibility == Visibility::Visible {
            let ctx = self.ctx(style);
            let shape = RRect::new(b.rect, radii(style, b.rect, &ctx));
            self.decorate(b.node, style, &ctx, shape, shape.inset(b.border), b.border);
            if self.canvas_tag.is_some() && self.tree.element(b.node).map(|e| e.tag) == self.canvas_tag {
                // The host draws in the content box, rounded as the padding edge's corners continue inward.
                let content = shape.inset(b.border).inset(b.padding);
                if content.rect.w > 0.0 && content.rect.h > 0.0 {
                    self.cmds.push(Cmd::Host {
                        node: b.node,
                        shape: content,
                    });
                }
            }
        }
    }

    /// Whether box `node` draws nothing of its own however it's laid out: no background, border, shadow or
    /// outline, no clip path or mask, and no drawing (an svg's, a lottie's, a canvas) in its content box.
    /// `by_kind` is [`Builder::draws_by_kind`]'s answer for it.
    fn draws_nothing(&self, node: NodeId, style: &ComputedStyle, by_kind: bool) -> bool {
        if span_decorated(style)
            || style.effect.is_some()
            || !matches!(style.clip_path, ClipPathValue::None)
            || !matches!(style.mask, MaskValue::None)
        {
            return false;
        }
        if style.visibility != Visibility::Visible {
            return true;
        }
        !by_kind
            && (self.media.playing.is_empty() || !self.media.playing.contains_key(&node))
            && (self.media.images.is_empty() || !self.media.images.contains_key(&node))
            && !self.media.animates(node)
    }

    /// Whether `node`'s element is of a kind that draws in its content box: an svg or a canvas. (A lottie plays
    /// in any element.)
    /// How far outside its box element `style` may draw: its outline, its outer shadows, its text's shadows.
    fn ink_outset(&self, style: &ComputedStyle) -> f32 {
        let outline = style.outline_style != BorderStyle::None;
        if !outline && style.box_shadow.is_empty() && style.text_shadow.is_empty() {
            return 0.0;
        }
        let ctx = self.ctx(style);
        let mut out = if outline {
            (px(style.outline_offset, &ctx) + px(style.outline_width, &ctx).max(0.0)).max(0.0)
        } else {
            0.0
        };
        for s in style.box_shadow.iter().filter(|s| !s.inset) {
            let reach = px(s.x, &ctx).abs().max(px(s.y, &ctx).abs()) + px(s.blur, &ctx).max(0.0);
            out = out.max(reach + px(s.spread, &ctx).max(0.0));
        }
        for s in style.text_shadow.iter() {
            out = out.max(px(s.x, &ctx).abs().max(px(s.y, &ctx).abs()) + px(s.blur, &ctx).max(0.0));
        }
        out
    }

    /// Where `item` and what it holds may draw, `[x0, y0, x1, y1]` on the page: `None` when that can't be told
    /// from the layout (something in it is transformed, transitions, or draws a drawing of its own unclipped).
    fn reach(&self, item: Item) -> Option<[f32; 4]> {
        let grow = |r: Rect, by: f32, into: &mut [f32; 4]| {
            *into = [
                into[0].min(r.x - by),
                into[1].min(r.y - by),
                into[2].max(r.x + r.w + by),
                into[3].max(r.y + r.h + by),
            ];
        };
        let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        match item {
            Item::Text(t) => {
                let t = &self.layout.texts[t];
                let p = &t.paragraph;
                let w = t.rect.w.max(t.align_width).max(p.content_width);
                let rect = Rect {
                    w,
                    h: t.rect.h.max(p.height),
                    ..t.rect
                };
                let nodes = t.content.run_styles.iter().map(|r| r.node);
                let by = nodes
                    .chain(t.content.spans.iter().map(|s| s.node))
                    .filter_map(|n| self.styles.get(n))
                    .map(|s| self.ink_outset(s))
                    .fold(0.0, f32::max);
                grow(rect, by, &mut out);
            }
            Item::Box(i) => {
                let b = &self.layout.boxes[i];
                let Some(style) = self.styles.get(b.node) else {
                    return Some(out);
                };
                if !style.transform.is_empty() || self.media.translated(b.node) || self.media.animates(b.node) {
                    return None;
                }
                let clips = style.clips();
                if !clips && self.draws_by_kind(b.node) {
                    return None;
                }
                grow(
                    b.rect,
                    self.ink_outset(style).max(self.effect_reach(b.node, style)),
                    &mut out,
                );
                if !clips {
                    for &child in self.layout.children(b) {
                        let r = self.reach(child)?;
                        out = [out[0].min(r[0]), out[1].min(r[1]), out[2].max(r[2]), out[3].max(r[3])];
                    }
                }
            }
        }
        Some(out)
    }

    /// [`Builder::reach`] from the top left of the padding box of the scroll container at box `i`.
    fn reach_in(&self, item: Item, i: usize) -> [f32; 4] {
        let p = self.layout.boxes[i].padding_box();
        self.reach(item)
            .map_or(ANYWHERE, |r| [r[0] - p.x, r[1] - p.y, r[2] - p.x, r[3] - p.y])
    }

    /// Adds the units of `children`, those of the scroll container at box `i` with window `w` at `rect`, and
    /// puts what's in each one not drawn in it. Each one's reach is the last build's when only scrolling
    /// changed since, the children the same.
    fn units(&mut self, i: usize, children: &[Item], w: u32, rect: [f32; 4]) {
        if self.units_moved(i, children.len(), w, rect) {
            return;
        }
        let layout = self.layout;
        let held = self.prev.as_ref().filter(|p| p.reaches_hold).and_then(|p| {
            let at = p.windows.binary_search_by_key(&(i as u32), |w| w.scroller).ok()?;
            let old = &p.windows[at];
            p.units.get(old.first as usize..(old.first + old.count) as usize)
        });
        let held = held.filter(|old| old.len() == children.len());
        // Built again for a scroll alone, the boxes and texts keep the units they were in (see [`rebuild`]): a
        // child is marked again unless it's drawn or culled as it was, in the unit it was.
        let carried = self.prev.as_ref().is_some_and(|p| p.reaches_hold);
        let first = self.index.as_ref().map_or(0, |index| index.units.len() as u32);
        let mut sorted = true;
        for (k, &child) in children.iter().enumerate() {
            let old = held.map(|old| old[k]).filter(|old| old.item == child);
            let reach = match old {
                Some(old) => old.reach,
                None => self.reach_in(child, i),
            };
            let drawn = into_window(reach, rect);
            let Some(index) = &mut self.index else { return };
            let u = index.units.len() as u32;
            sorted = sorted
                && index
                    .units
                    .last()
                    .is_none_or(|l| u == first || in_order(l.reach, reach));
            index.units.push(Unit {
                item: child,
                window: w,
                drawn,
                reach,
                cmds: Span::default(),
            });
            // A culled child's boxes and texts are all in its unit; a drawn one's are put in it as they're drawn,
            // from none (what isn't drawn, under `opacity: 0`, stays in none).
            match old {
                Some(old) if old.drawn == drawn && box_unit(index, child) == Some(u) => {}
                _ if carried || !drawn => mark_culled(layout, index, child, if drawn { NO_CMD } else { u }),
                _ => {}
            }
        }
        if let Some(index) = &mut self.index {
            let window = &mut index.windows[w as usize];
            window.sorted = sorted;
            if sorted {
                window.span = span_of(&index.units[first as usize..], rect);
            }
        }
    }

    /// [`Builder::units`] when the list is built again for a scroll alone and the window's children were sorted
    /// (see [`Window::sorted`]), numbered as they are now: their units are the last build's, moved over whole
    /// when they were all it had (or else copied), and only those in the span they had or have now are looked at.
    /// Returns false, doing nothing, otherwise.
    fn units_moved(&mut self, i: usize, count: usize, w: u32, rect: [f32; 4]) -> bool {
        let (Some(prev), Some(index)) = (&mut self.prev, &mut self.index) else {
            return false;
        };
        if !prev.reaches_hold {
            return false;
        }
        let Ok(at) = prev.windows.binary_search_by_key(&(i as u32), |w| w.scroller) else {
            return false;
        };
        let old = prev.windows[at];
        let first = index.units.len() as u32;
        if !old.sorted || old.count as usize != count || old.first != first || at as u32 != w {
            return false;
        }
        let units = old.first as usize..(old.first + old.count) as usize;
        if first == 0 && units.end == prev.units.len() {
            // The empty buffer kept for the next build's.
            std::mem::swap(&mut index.units, &mut prev.units);
        } else {
            index.units.extend_from_slice(&prev.units[units]);
        }
        let layout = self.layout;
        let looked = &index.units[first as usize..];
        let now = span_of(looked, rect);
        for k in old.span.0.min(now.0)..old.span.1.max(now.1) {
            let u = first + k;
            let unit = &mut index.units[u as usize];
            let drawn = into_window(unit.reach, rect);
            if drawn != unit.drawn {
                unit.drawn = drawn;
                let item = unit.item;
                mark_culled(layout, index, item, if drawn { NO_CMD } else { u });
            }
        }
        let window = &mut index.windows[w as usize];
        (window.sorted, window.span) = (true, now);
        true
    }

    /// Whether the scroll containers among `nodes`, and the containers' children that `nodes` and `texts` are
    /// in, draw the same children of them as the index says: the windows the same, and every child changed
    /// still reaching into its window.
    fn windows_hold(&self, index: &mut PaintIndex, nodes: &[NodeId], texts: &[usize]) -> bool {
        if std::mem::take(&mut index.reached) || index.windows.is_empty() {
            return true;
        }
        let mut units = std::mem::take(&mut index.changed_units);
        units.clear();
        let held = self.units_hold(index, nodes, texts, &mut units);
        index.changed_units = units;
        held
    }

    /// [`Builder::windows_hold`], collecting the units changed in `units`.
    fn units_hold(&self, index: &mut PaintIndex, nodes: &[NodeId], texts: &[usize], units: &mut Vec<u32>) -> bool {
        let layout = self.layout;
        for &node in nodes {
            if let Some(i) = layout.box_index(node) {
                units.extend(index.box_units.get(i).filter(|&&u| u != NO_CMD));
            }
            let at = index.node_texts.partition_point(|&(n, _)| n < node);
            let of = index.node_texts[at..].iter().take_while(|&&(n, _)| n == node);
            units.extend(
                of.filter_map(|&(_, t)| index.text_units.get(t as usize))
                    .filter(|&&u| u != NO_CMD),
            );
        }
        units.extend(
            texts
                .iter()
                .filter_map(|&t| index.text_units.get(t))
                .filter(|&&u| u != NO_CMD),
        );
        units.sort_unstable();
        units.dedup();
        // The units changed reach where they do now, kept for the windows' next moves.
        for &u in units.iter() {
            let unit = index.units[u as usize];
            let window = index.windows[unit.window as usize];
            let reach = self.reach_in(unit.item, window.scroller as usize);
            index.units[u as usize].reach = reach;
            // Out of order with the children beside it, its window's children are looked at one by one now.
            let (first, end) = (window.first, window.first + window.count);
            if window.sorted
                && (u > first && !in_order(index.units[u as usize - 1].reach, reach)
                    || u + 1 < end && !in_order(reach, index.units[u as usize + 1].reach))
            {
                index.windows[unit.window as usize].sorted = false;
            }
        }
        // A window that moved (scrolled into another chunk, or resized) holds when every child is drawn or not
        // as it was, and is the new one from then on.
        for &node in nodes {
            if let Some(i) = layout.box_index(node)
                && let Some(w) = index.window(i)
            {
                let rect = window_rect(layout, self.media, i);
                if index.windows[w].rect != rect {
                    if !index.window_holds(w, rect) {
                        return false;
                    }
                    index.move_window(w, rect);
                }
            }
        }
        units.iter().all(|&u| {
            let unit = index.units[u as usize];
            into_window(unit.reach, index.windows[unit.window as usize].rect) == unit.drawn
        })
    }

    fn draws_by_kind(&self, node: NodeId) -> bool {
        let tag = self.tree.element(node).map(|e| e.tag);
        tag.is_some() && (tag == self.svg_tag || tag == self.canvas_tag)
    }

    /// A box's outline, if it's visible and has one, and then its effects.
    fn box_outline(&mut self, b: &BoxLayout, style: &ComputedStyle) {
        if style.visibility == Visibility::Visible && style.outline_style != BorderStyle::None {
            let ctx = self.ctx(style);
            self.outline(style, &ctx, RRect::new(b.rect, radii(style, b.rect, &ctx)));
        }
        if style.effect.is_some() && style.visibility == Visibility::Visible && !self.media.effects.is_empty() {
            let ctx = self.ctx(style);
            let shape = RRect::new(b.rect, radii(style, b.rect, &ctx));
            let names = style.effect.iter().flat_map(|n| n.iter());
            for name in names {
                if let Some(call) = self.effect_call(b.node, style, &ctx, name) {
                    self.cmds.push(Cmd::Effect {
                        node: b.node,
                        shape,
                        scale: 1.0,
                        call: Arc::new(call),
                    });
                }
            }
        }
    }

    /// Effect `name` as `node` draws it, if it's registered: each input from its custom property, or its default
    /// where that's unset or isn't one, and those transitioning on their way there.
    fn effect_call(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        name: &str,
    ) -> Option<sprig_fx::effect::Call> {
        let e = self.media.effects.get(name)?;
        let seed = sprig_fx::effect::seed(node.index() as u32);
        let call = e.call(seed, |i, property| {
            e.params()[i].parse(style.custom_property(property)?, ctx, style.color)
        });
        if self.media.ramps.is_empty() {
            return Some(call);
        }
        let ramps = (0..e.params().len()).filter_map(|i| {
            self.media
                .ramp(node, e.property(i))
                .map(|k| (i, self.media.ramps[k].ramp))
        });
        Some(call.ramped(ramps))
    }

    /// How far past its border box element `style` draws effects.
    fn effect_reach(&self, node: NodeId, style: &ComputedStyle) -> f32 {
        let Some(names) = &style.effect else { return 0.0 };
        if self.media.effects.is_empty() {
            return 0.0;
        }
        let ctx = self.ctx(style);
        names
            .iter()
            .filter_map(|n| self.effect_call(node, style, &ctx, n))
            .map(|c| c.reach)
            .fold(0.0, f32::max)
    }

    /// The outline around `shape` (a border box, or an inline element's line fragment): a ring outside it, its
    /// corners following the shape's.
    fn outline(&mut self, style: &ComputedStyle, ctx: &LengthCtx, shape: RRect) {
        if style.outline_style == BorderStyle::None {
            return;
        }
        let width = px(style.outline_width, ctx).max(0.0);
        let color = style.outline_color.resolve(style.color);
        if width <= 0.0 || color.is_transparent() {
            return;
        }
        let outer = shape.outset(px(style.outline_offset, ctx) + width);
        self.border(outer, [width; 4], [color; 4], [style.outline_style; 4], false);
    }

    /// A border inside `shape`, of `widths`, `colors` and `styles` per side (top, right, bottom, left): one ring,
    /// and a second inside it where a side is double (thirds, with a gap) or a groove or ridge (halves shaded
    /// opposite ways). Nothing when no side shows, unless `always` (its colors are transitioning).
    fn border(&mut self, shape: RRect, widths: [f32; 4], colors: [Color; 4], styles: [BorderStyle; 4], always: bool) {
        use BorderStyle::{Double, Groove, Ridge};
        let shows = |w: [f32; 4], c: [Color; 4]| {
            w.iter()
                .zip(c)
                .any(|(&w, c)| w > 0.0 && (always || !c.is_transparent()))
        };
        let sides = [0, 1, 2, 3];
        let outer = map4(sides, |i| match styles[i] {
            Double => widths[i] / 3.0,
            Groove | Ridge => widths[i] / 2.0,
            _ => widths[i],
        });
        let outer_colors = map4(sides, |i| side_color(colors[i], styles[i], i, false));
        if shows(outer, outer_colors) {
            self.cmds.push(Cmd::Border {
                outer: shape,
                widths: outer,
                colors: Rgba8::pack4(outer_colors),
                dash: map4(styles, |s| match s {
                    BorderStyle::Dashed => Dash::Dashed,
                    BorderStyle::Dotted => Dash::Dotted,
                    _ => Dash::Solid,
                }),
            });
        }
        if !styles
            .iter()
            .zip(widths)
            .any(|(s, w)| w > 0.0 && matches!(s, Double | Groove | Ridge))
        {
            return;
        }
        let inset = map4(sides, |i| match styles[i] {
            Double => widths[i] * 2.0 / 3.0,
            Groove | Ridge => widths[i] / 2.0,
            _ => widths[i],
        });
        let inner = map4(sides, |i| match styles[i] {
            Double => widths[i] / 3.0,
            Groove | Ridge => widths[i] / 2.0,
            _ => 0.0,
        });
        let inner_colors = map4(sides, |i| side_color(colors[i], styles[i], i, true));
        if shows(inner, inner_colors) {
            self.cmds.push(Cmd::Border {
                outer: shape.inset(inset),
                widths: inner,
                colors: Rgba8::pack4(inner_colors),
                dash: [Dash::Solid; 4],
            });
        }
    }

    /// Shadows, background and border of one box (or one line fragment of an inline element).
    fn decorate(
        &mut self,
        node: NodeId,
        style: &ComputedStyle,
        ctx: &LengthCtx,
        shape: RRect,
        padding_shape: RRect,
        border: [f32; 4],
    ) {
        let current = style.color;
        // The first shadow is on top, so they paint last to first.
        for s in style.box_shadow.iter().rev().filter(|s| !s.inset) {
            let color = s.color.resolve(current);
            if color.is_transparent() {
                continue;
            }
            let (x, y) = (px(s.x, ctx), px(s.y, ctx));
            let spread = px(s.spread, ctx);
            self.cmds.push(Cmd::Shadow {
                shape: shape.outset(spread).translate(x, y),
                color,
                sigma: px(s.blur, ctx).max(0.0) / 2.0,
                clip_out: shape,
            });
        }
        let bg = style.background_color.resolve(current);
        let bg_track = self.media.track(node, Animatable::BackgroundColor).is_some();
        if (!bg.is_transparent() || bg_track) && self.propagated != Some(node) {
            self.cmds.push(Cmd::Fill {
                shape,
                paint: Paint::Solid(bg),
            });
        }
        // The image layers, the last at the bottom, each in its tile.
        if let Some(layers) = &style.background_image {
            let area = padding_shape.rect;
            for (k, layer) in layers.iter().enumerate().rev() {
                match layer {
                    BgImage::Gradient(g) => {
                        let Some((rect, repeat)) = layer_tile(style, k, area, ctx, None) else {
                            continue;
                        };
                        // A gradient that fills the area is drawn without a tile.
                        let tile = (rect != area).then_some(Tile {
                            origin: [rect.x, rect.y],
                            size: [rect.w, rect.h],
                            repeat,
                        });
                        self.cmds.push(Cmd::Fill {
                            shape,
                            paint: gradient(g, rect, current, ctx, tile),
                        });
                    }
                    BgImage::Url(src) => {
                        let Some(image) = self.media.sources.get(&**src) else {
                            continue;
                        };
                        let natural = (image.width() as f32, image.height() as f32);
                        let Some((rect, repeat)) = layer_tile(style, k, area, ctx, Some(natural)) else {
                            continue;
                        };
                        let tile = Tile {
                            origin: [rect.x, rect.y],
                            size: [rect.w, rect.h],
                            repeat,
                        };
                        let image = Arc::clone(image);
                        let smooth = style.image_rendering == ImageRendering::Auto;
                        // Drawn once on an axis it doesn't repeat on: only where the tile is.
                        let b = shape.rect;
                        let (x0, x1) = match repeat[0] {
                            true => (b.x, b.right()),
                            false => (rect.x.max(b.x), rect.right().min(b.right())),
                        };
                        let (y0, y1) = match repeat[1] {
                            true => (b.y, b.bottom()),
                            false => (rect.y.max(b.y), rect.bottom().min(b.bottom())),
                        };
                        if !(x1 > x0 && y1 > y0) {
                            continue;
                        }
                        let inside = Rect::new(x0, y0, x1 - x0, y1 - y0);
                        if inside == b {
                            self.cmds.push(Cmd::Image {
                                image,
                                tile,
                                shape,
                                smooth,
                            });
                            continue;
                        }
                        let rounded = !shape.is_rect();
                        if rounded {
                            self.cmds.push(Cmd::PushClip(shape));
                        }
                        self.cmds.push(Cmd::Image {
                            image,
                            tile,
                            shape: RRect::new(inside, [0.0; 4]),
                            smooth,
                        });
                        if rounded {
                            self.cmds.push(Cmd::PopClip);
                        }
                    }
                }
            }
        }
        for s in style.box_shadow.iter().rev().filter(|s| s.inset) {
            let color = s.color.resolve(current);
            if color.is_transparent() {
                continue;
            }
            let (x, y) = (px(s.x, ctx), px(s.y, ctx));
            let spread = px(s.spread, ctx);
            self.cmds.push(Cmd::InsetShadow {
                shape: padding_shape,
                hole: padding_shape.outset(-spread).translate(x, y),
                color,
                sigma: px(s.blur, ctx).max(0.0) / 2.0,
            });
        }
        if border.iter().any(|&w| w > 0.0) {
            let colors = map4(style.border_color, |c| c.resolve(current));
            let always = self.media.track(node, Animatable::BorderColor).is_some();
            self.border(shape, border, colors, style.border_style, always);
        }
    }

    fn text(&mut self, i: usize) {
        let layout = self.layout;
        let t = &layout.texts[i];
        let start = self.cmds.len();
        self.text_runs.clear();
        if !self.moved_text(i, t) {
            self.text_cmds(i, t);
        }
        let end = self.cmds.len();
        let cut = self.index.is_some() && self.may_cut(t);
        if let Some(index) = &mut self.index {
            index.texts[i] = start..end;
            index.drawn_texts.push(i as u32);
            index.text_units[i] = self.unit;
            index.text_space[i] = (self.space, cut);
            index.keys[i] = TextKey::of(t);
            let from = index.text_runs.len() as u32;
            index.text_runs.append(&mut self.text_runs);
            index.run_ranges[i] = from..index.text_runs.len() as u32;
            let nodes = t
                .content
                .run_styles
                .iter()
                .map(|r| r.node)
                .chain(t.content.spans.iter().map(|s| s.node));
            index.node_texts.extend(nodes.map(|node| (node, i as u32)));
        }
    }

    /// The highlights of text `i`.
    fn highlights(&self, i: usize) -> &'a [Highlight] {
        let all = &self.media.highlights[..];
        let from = all.partition_point(|h| (h.text as usize) < i);
        let to = from + all[from..].iter().take_while(|h| h.text as usize == i).count();
        &all[from..to]
    }

    /// Whether the user can select the glyphs of the text's run style `style`, which are drawn.
    fn selectable(&self, t: &TextLayout, style: u32) -> bool {
        t.content
            .run_styles
            .get(style as usize)
            .and_then(|r| self.styles.get(r.node))
            .is_some_and(|s| s.user_select == UserSelect::Text && s.visibility == Visibility::Visible)
    }

    fn text_cmds(&mut self, i: usize, t: &TextLayout) {
        let (ox, oy) = self.text_at(t);
        let p = &t.paragraph;

        // Inline elements' backgrounds and borders, one fragment per line they touch.
        for span in &t.content.spans {
            if span.range.is_empty() {
                continue;
            }
            self.text_runs.push(TextRun::Span(span.node));
            let Some(style) = self.styles.get(span.node) else {
                continue;
            };
            if !span_decorated(style) {
                continue;
            }
            let ctx = self.ctx(style);
            let edges = self.span_edges(p, span, style, &ctx);
            for line in &p.lines {
                if let Some(shape) = span_fragment(t, (ox, oy), line, span, style, &ctx, &edges) {
                    self.decorate(span.node, style, &ctx, shape, shape.inset(edges.border), edges.border);
                }
            }
        }

        // Selected text, over the inline backgrounds and under the glyphs: a rectangle on each line, as tall as
        // the line, from the first selected glyph the user can select to the last.
        let lit = self.highlights(i);
        if !lit.is_empty() {
            // Drawn again whenever it changes, rather than recolored or moved.
            self.text_runs.push(TextRun::Cut);
        }
        for h in lit {
            for line in &p.lines {
                let shift = t.shift(line);
                let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
                for g in &p.glyphs[line.glyphs.clone()] {
                    if h.range.contains(&g.cluster) && self.selectable(t, g.style) {
                        x0 = x0.min(g.x + shift);
                        x1 = x1.max(g.x + shift + g.advance);
                    }
                }
                if x0 < x1 {
                    let rect = Rect::new(ox + x0, oy + line.top, x1 - x0, line.height);
                    self.cmds.push(Cmd::Fill {
                        shape: RRect::new(rect, [0.0; 4]),
                        paint: Paint::Solid(h.color),
                    });
                }
            }
        }

        // Glyph runs: consecutive glyphs of one font, size and style, each moved by its line's alignment.
        let mut line = 0;
        let mut shift = p.lines.first().map_or(0.0, |l| t.shift(l));
        self.cut_lines(t);
        self.text_shadows(t);
        let cuts = std::mem::take(&mut self.cuts);
        if !cuts.is_empty() {
            self.text_runs.push(TextRun::Cut);
        }
        // The font and size the text's decoration lines are placed by: its first decorated run's, so one line
        // stays one line through bold or smaller words.
        let mut placed_by = None;
        for (i, j) in glyph_runs(p) {
            let first = p.glyphs[i];
            let run = t.content.run_styles.get(first.style as usize);
            let style = self.run_style(t, first.style);
            // Lines through the text, drawn even where its color is transparent: underlines and overlines go
            // under the glyphs, and line-throughs over them.
            let decorations = run
                .and_then(|r| self.styles.get(r.node))
                .filter(|s| s.visibility == Visibility::Visible && decorated(s))
                .map(|s| s.decorations);
            if let Some(d) = decorations {
                let by = *placed_by.get_or_insert((first.font, first.size));
                self.decoration(t, i..j, by, [d.underline, d.overline, None], &cuts);
            }
            if let Some(run) = run {
                self.text_runs.push(TextRun::Glyphs {
                    node: run.node,
                    drawn: style.is_some(),
                    style: first.style,
                });
            }
            if let Some(style) = style {
                let skew = if run.is_some_and(|r| r.synthetic_italic) {
                    ITALIC_SKEW
                } else {
                    0.0
                };
                let (font, size, color) = (first.font, first.size, style.color);
                if p.lines.len() <= 1 && cuts.is_empty() {
                    // One line with nothing cut (most text): every glyph, moved by its alignment.
                    let positions = p.glyphs[i..j].iter().map(|g| GlyphPos {
                        glyph: g.glyph,
                        x: g.x + shift,
                        y: g.y,
                    });
                    self.push_glyphs(font, size, color, [skew, 0.0], [ox, oy], positions);
                } else {
                    let positions = p.glyphs[i..j].iter().enumerate().filter_map(|(k, g)| {
                        while line + 1 < p.lines.len() && i + k >= p.lines[line].glyphs.end {
                            line += 1;
                            shift = t.shift(&p.lines[line]);
                        }
                        (!Cut::hides(&cuts, line, i + k)).then_some(GlyphPos {
                            glyph: g.glyph,
                            x: g.x + shift,
                            y: g.y,
                        })
                    });
                    self.push_glyphs(font, size, color, [skew, 0.0], [ox, oy], positions);
                }
            }
            if let Some((d, by)) = decorations.zip(placed_by) {
                self.decoration(t, i..j, by, [None, None, d.line_through], &cuts);
            }
        }
        for c in &cuts {
            if let Some(style) = self.run_style(t, c.style) {
                let skew = self.skew(t, c.style);
                let Some(&sprig_text::Glyph { font, size, .. }) = c.ellipsis.glyphs.first() else {
                    continue;
                };
                self.push_glyphs(font, size, style.color, [skew, 0.0], [ox, oy], c.glyphs());
            }
        }
        self.cuts = cuts;

        // Inline elements' outlines, over their text, one per line fragment.
        for span in &t.content.spans {
            let Some(style) = self.styles.get(span.node) else {
                continue;
            };
            if span.range.is_empty()
                || style.outline_style == BorderStyle::None
                || style.visibility != Visibility::Visible
            {
                continue;
            }
            let ctx = self.ctx(style);
            let edges = self.span_edges(p, span, style, &ctx);
            for line in &p.lines {
                if let Some(shape) = span_fragment(t, (ox, oy), line, span, style, &ctx, &edges) {
                    self.outline(style, &ctx, shape);
                }
            }
        }
    }

    /// The shadows of text `t`, under all of it: each glyph run's shadows, the last first since the first is on
    /// top, drawn even where the text's color is transparent.
    fn text_shadows(&mut self, t: &TextLayout) {
        let p = &t.paragraph;
        let (ox, oy) = self.text_at(t);
        let styles = self.styles;
        let style_of = |s: u32| {
            let run = t.content.run_styles.get(s as usize)?;
            styles
                .get(run.node)
                .filter(|st| st.visibility == Visibility::Visible && !st.text_shadow.is_empty())
        };
        if !t
            .content
            .run_styles
            .iter()
            .enumerate()
            .any(|(s, _)| style_of(s as u32).is_some())
        {
            return;
        }
        let cuts = std::mem::take(&mut self.cuts);
        let mut line = 0;
        let mut shift = p.lines.first().map_or(0.0, |l| t.shift(l));
        for (i, j) in glyph_runs(p) {
            let first = p.glyphs[i];
            let Some(style) = style_of(first.style) else {
                continue;
            };
            let skew = if t.content.run_styles[first.style as usize].synthetic_italic {
                ITALIC_SKEW
            } else {
                0.0
            };
            let ctx = self.ctx(style);
            let from = (line, shift);
            for s in style.text_shadow.iter().rev() {
                let color = s.color.resolve(style.color);
                if color.is_transparent() {
                    continue;
                }
                (line, shift) = from;
                let positions = p.glyphs[i..j].iter().enumerate().filter_map(|(k, g)| {
                    while line + 1 < p.lines.len() && i + k >= p.lines[line].glyphs.end {
                        line += 1;
                        shift = t.shift(&p.lines[line]);
                    }
                    (!Cut::hides(&cuts, line, i + k)).then_some(GlyphPos {
                        glyph: g.glyph,
                        x: g.x + shift,
                        y: g.y,
                    })
                });
                let origin = [ox + px(s.x, &ctx), oy + px(s.y, &ctx)];
                let blur = px(s.blur, &ctx).max(0.0) / 2.0;
                self.push_glyphs(first.font, first.size, color, [skew, blur], origin, positions);
            }
        }
        for c in &cuts {
            let Some(style) = style_of(c.style) else {
                continue;
            };
            let ctx = self.ctx(style);
            let skew = self.skew(t, c.style);
            let Some(&sprig_text::Glyph { font, size, .. }) = c.ellipsis.glyphs.first() else {
                continue;
            };
            for s in style.text_shadow.iter().rev() {
                let color = s.color.resolve(style.color);
                if !color.is_transparent() {
                    let origin = [ox + px(s.x, &ctx), oy + px(s.y, &ctx)];
                    let blur = px(s.blur, &ctx).max(0.0) / 2.0;
                    self.push_glyphs(font, size, color, [skew, blur], origin, c.glyphs());
                }
            }
        }
        self.cuts = cuts;
    }

    /// The shear of text `t`'s glyph runs in run style `style`: synthetic italics lean.
    fn skew(&self, t: &TextLayout, style: u32) -> f32 {
        if t.content
            .run_styles
            .get(style as usize)
            .is_some_and(|r| r.synthetic_italic)
        {
            ITALIC_SKEW
        } else {
            0.0
        }
    }

    /// Where text `t`'s lines end, in its paragraph, when its container clips it and asks for an ellipsis and
    /// a line runs past that end: the container's content edge. None otherwise.
    fn cut_limit(&self, t: &TextLayout) -> Option<f32> {
        if !self.may_cut(t) {
            return None;
        }
        let b = self.layout.box_of(t.owner)?;
        let limit = b.rect.right() - b.border[1] - b.padding[1] - t.rect.x;
        let over = |l: &Line| l.x + t.shift(l) + l.width > limit + 0.01;
        t.paragraph.lines.iter().any(over).then_some(limit)
    }

    /// Whether text `t`'s container clips it and asks for an ellipsis, so that its lines may be cut short.
    fn may_cut(&self, t: &TextLayout) -> bool {
        self.styles
            .get(t.owner)
            .is_some_and(|s| s.text_overflow == TextOverflow::Ellipsis && s.overflow_x != Overflow::Visible)
    }

    /// Fills `cuts` with where text `t`'s lines end in an ellipsis: each line past its container's end (see
    /// [`Builder::cut_limit`]) keeps the glyphs that fit with the ellipsis after them.
    fn cut_lines(&mut self, t: &TextLayout) {
        self.cuts.clear();
        let Some(limit) = self.cut_limit(t) else {
            return;
        };
        let p = &t.paragraph;
        for (n, line) in p.lines.iter().enumerate() {
            let shift = t.shift(line);
            if line.x + shift + line.width <= limit + 0.01 {
                continue;
            }
            let glyphs = &p.glyphs[line.glyphs.clone()];
            let Some(over) = glyphs
                .iter()
                .find(|g| g.x + shift + g.advance > limit)
                .or(glyphs.last())
            else {
                continue;
            };
            let run = [sprig_text::TextRun {
                range: 0..ELLIPSIS.len(),
                font: over.font,
                size: over.size,
                style: over.style,
                letter_spacing: 0.0,
            }];
            let params = ParagraphParams {
                width: None,
                wrap: false,
                align: TextAlign::Start,
                line_height: None,
            };
            let ellipsis = self.engine.layout_shared(ELLIPSIS, &run, &params);
            let width = ellipsis.lines.first().map_or(0.0, |l| l.width);
            let keep = glyphs
                .iter()
                .position(|g| g.x + shift + g.advance > limit - width)
                .unwrap_or(glyphs.len());
            let x = keep.checked_sub(1).map_or(line.x, |k| glyphs[k].x + glyphs[k].advance) + shift;
            self.cuts.push(Cut {
                line: n,
                glyph: line.glyphs.start + keep,
                x,
                y: over.y,
                style: over.style,
                ellipsis,
            });
        }
    }

    /// What inline element `span`'s line fragments are measured with: the ascent and descent of the font its
    /// first glyph is in, and its padding and border widths.
    fn span_edges(&self, p: &Paragraph, span: &InlineSpan, style: &ComputedStyle, ctx: &LengthCtx) -> SpanEdges {
        let font = p
            .glyphs
            .iter()
            .find(|g| span.range.contains(&(g.cluster as usize)))
            .map(|g| g.font);
        let (ascent, descent) = font.map_or((0.8, 0.2), |f| {
            let (a, d, _) = self.engine.metrics(f);
            (a, d)
        });
        let padding = map4(style.padding, |l| l.resolve(0.0, ctx));
        let border = map4([0, 1, 2, 3], |i| style.border_px(i, ctx));
        SpanEdges {
            ascent,
            descent,
            outer: map4([0, 1, 2, 3], |i| padding[i] + border[i]),
            border,
        }
    }

    /// Draws decoration lines (underline, overline, line-through, each in its color and style if drawn) through
    /// the glyphs `glyphs` of text `t`, placed by the metrics of font `by` at its size, on each line they're on:
    /// from the first glyph's start to the last's end, without the spaces that end a line. Each is snapped to
    /// whole pixels, so a thin line is crisp.
    fn decoration(
        &mut self,
        t: &TextLayout,
        glyphs: Range<usize>,
        by: (FontId, f32),
        lines: [Option<Decoration>; 3],
        cuts: &[Cut],
    ) {
        let p = &t.paragraph;
        let (ox, oy) = self.text_at(t);
        let (font, size) = by;
        let (under_y, thickness) = self.engine.underline(font);
        let (ascent, _, _) = self.engine.metrics(font);
        let h = (thickness * size).round().max(1.0);
        // Above the baseline: the underline's center from the font; the overline's top at the ascent; the
        // line-through a third of the ascent up, about half the x-height.
        let centers = [under_y * size, ascent * size - 0.5 * h, ascent * size / 3.0];
        for (n, line) in p.lines.iter().enumerate() {
            let end = cuts.iter().find(|c| c.line == n).map_or(line.glyphs.end, |c| c.glyph);
            let (a, b) = (line.glyphs.start.max(glyphs.start), end.min(glyphs.end));
            if a >= b {
                continue;
            }
            let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
            for g in &p.glyphs[a..b] {
                x0 = x0.min(g.x);
                x1 = x1.max(g.x + g.advance);
            }
            let (x0, x1) = (x0.max(line.x), x1.min(line.x + line.width));
            if x0 >= x1 {
                continue;
            }
            let shift = t.shift(line);
            for (d, center) in lines.iter().zip(centers) {
                let Some(d) = *d else { continue };
                let top = (oy + line.baseline - center - 0.5 * h).round();
                self.decoration_line(d, Rect::new(ox + x0 + shift, top, x1 - x0, h));
            }
        }
    }

    /// Draws one decoration line where a solid one fills `rect`, as thick as it is tall.
    fn decoration_line(&mut self, d: Decoration, rect: Rect) {
        let h = rect.h;
        let fill = |rect: Rect, paint| Cmd::Fill {
            shape: RRect::new(rect, [0.0; 4]),
            paint,
        };
        match d.style {
            DecorationStyle::Solid => self.cmds.push(fill(rect, Paint::Solid(d.color))),
            DecorationStyle::Double => {
                // Centered on where the solid line is.
                for dy in [-h, h] {
                    self.cmds
                        .push(fill(Rect { y: rect.y + dy, ..rect }, Paint::Solid(d.color)));
                }
            }
            DecorationStyle::Dotted | DecorationStyle::Dashed => {
                // A repeating gradient, on and off, from a whole pixel so each dot or dash is crisp.
                let on = if d.style == DecorationStyle::Dotted { h } else { 3.0 * h };
                let x = rect.x.round();
                let clear = d.color.with_alpha(0.0);
                let stops = [(0.0, d.color), (0.5, d.color), (0.5, clear), (1.0, clear)];
                self.cmds.push(fill(
                    rect,
                    Paint::Linear {
                        start: [x, rect.y],
                        end: [x + 2.0 * on, rect.y],
                        stops: stops.map(|(offset, color)| Stop { offset, color }).into(),
                        repeat: true,
                        tile: None,
                    },
                ));
            }
            DecorationStyle::Wavy => {
                // Half waves up and down, a stroke as thick as the line, about its middle.
                let (half, rise) = (2.0 * h.max(1.0), 2.0 * h.max(1.0));
                let mut b = vector::PathBuilder::new();
                b.move_to([0.0, 0.0]);
                let (mut x, mut up) = (0.0, true);
                while x < rect.w {
                    let step = half.min(rect.w - x);
                    let y = if up { -rise } else { rise } * step / half;
                    b.quad_to([x + 0.5 * step, y], [x + step, 0.0]);
                    (x, up) = (x + step, !up);
                }
                self.cmds.push(Cmd::Path {
                    path: Arc::new(b.finish()),
                    transform: [1.0, 0.0, 0.0, 1.0, rect.x, rect.y + 0.5 * h],
                    style: vector::PathStyle::Stroke(vector::Stroke {
                        width: h,
                        ..Default::default()
                    }),
                    brush: Brush::Solid(d.color),
                });
            }
        }
    }

    /// Draws text `i`, laid out as `t`, by moving the glyph runs the previous build drew for it, when it has the
    /// same [`TextKey`], draws the same runs and no inline element's background or border: its glyphs are where
    /// they were in its paragraph, so only its origin, colors and skew are set again. Returns false, drawing
    /// nothing, otherwise; then its old runs are emptied to fill again.
    fn moved_text(&mut self, i: usize, t: &TextLayout) -> bool {
        let styles = self.styles;
        // A patch has no list before to move from; selected text draws more than its glyphs.
        if self.prev.is_none() || !self.highlights(i).is_empty() {
            return false;
        }
        let cut = self.cut_limit(t).is_some();
        let Some(prev) = &mut self.prev else {
            return false;
        };
        let local = (t.rect.x - self.origin.0, t.rect.y - self.origin.1);
        let range = prev.texts.get(i).cloned().unwrap_or(0..0);
        let runs = prev.run_ranges.get(i).cloned().unwrap_or(STALE_RUNS);
        let key = TextKey::of(t);
        let same = key.paragraph != 0
            && prev.keys.get(i) == Some(&key)
            && runs != STALE_RUNS
            && (runs.end as usize) <= prev.text_runs.len()
            && range.end <= prev.cmds.len()
            && prev.cmds[range.clone()].iter().all(|c| matches!(c, Cmd::Glyphs { .. }));
        let spans = t.content.spans.iter().filter(|s| !s.range.is_empty());
        let old = &prev.text_runs[if same {
            runs.start as usize..runs.end as usize
        } else {
            0..0
        }];
        let mut drawn = 0;
        let same = same
            && !spans.clone().any(|s| styles.get(s.node).is_some_and(span_decorated))
            && !t
                .content
                .run_styles
                .iter()
                .any(|r| styles.get(r.node).is_some_and(adorned))
            && !cut
            && old.iter().all(|r| match *r {
                TextRun::Cut => false,
                TextRun::Span(_) => true,
                TextRun::Glyphs { drawn: was, style, .. } => {
                    let now = t
                        .content
                        .run_styles
                        .get(style as usize)
                        .map(|r| styles.get(r.node).is_some_and(drawn_in));
                    drawn += usize::from(was);
                    now == Some(was)
                }
            })
            && drawn == range.len();
        if !same {
            return false;
        }
        self.text_runs.extend(spans.map(|s| TextRun::Span(s.node)));
        let first = self.cmds.len();
        let mut at = range.start;
        for r in &prev.text_runs[runs.start as usize..runs.end as usize] {
            let &TextRun::Glyphs { drawn, style, .. } = r else {
                continue;
            };
            let run = &t.content.run_styles[style as usize];
            self.text_runs.push(TextRun::Glyphs {
                node: run.node,
                drawn,
                style,
            });
            let Some(s) = styles.get(run.node).filter(|_| drawn) else {
                continue;
            };
            let mut cmd = std::mem::replace(&mut prev.cmds[at], Cmd::PopClip);
            at += 1;
            if let Cmd::Glyphs {
                color,
                skew,
                origin,
                glyphs,
                ..
            } = &mut cmd
            {
                *color = s.color;
                *skew = if run.synthetic_italic { ITALIC_SKEW } else { 0.0 };
                *origin = [local.0, local.1];
                *glyphs = append_run(&mut self.glyphs, &prev.glyphs[glyphs.range()]);
            }
            self.cmds.push(cmd);
        }
        if let Some(index) = &mut self.index {
            index.moved += self.cmds.len() - first;
        }
        true
    }

    /// The style a text's glyph run of style `style` is drawn in, if it's drawn: visible, and not transparent.
    fn run_style(&self, t: &TextLayout, style: u32) -> Option<&'a ComputedStyle> {
        let run = t.content.run_styles.get(style as usize)?;
        self.styles.get(run.node).filter(|s| {
            drawn_in(s)
                || (s.visibility == Visibility::Visible
                    && self.media.color_track(self.tree, self.styles, run.node).is_some())
        })
    }

    /// Recolors text `i`, drawn as `old` (at `start` in the list) from the layout it has now, when its color is
    /// all that can have changed: it draws the same glyph runs, and no inline element's background or border.
    /// Pushes each run's command and color to `out`; returns false, pushing nothing, when it draws anything else.
    fn recolor(&self, i: usize, old: &[Cmd], start: usize, out: &mut Vec<(usize, Color)>) -> bool {
        let t = &self.layout.texts[i];
        let p = &t.paragraph;
        let decorated = t
            .content
            .spans
            .iter()
            .any(|span| !span.range.is_empty() && self.styles.get(span.node).is_some_and(span_decorated))
            || t.content
                .run_styles
                .iter()
                .any(|r| self.styles.get(r.node).is_some_and(adorned));
        if decorated {
            return false;
        }
        let mark = out.len();
        let mut old = old.iter().enumerate();
        for (g, end) in glyph_runs(p) {
            let first = p.glyphs[g];
            let Some(style) = self.run_style(t, first.style) else {
                continue;
            };
            let skew = if t.content.run_styles[first.style as usize].synthetic_italic {
                ITALIC_SKEW
            } else {
                0.0
            };
            match old.next() {
                Some((
                    k,
                    Cmd::Glyphs {
                        font,
                        size,
                        skew: s,
                        glyphs,
                        ..
                    },
                )) if (*font, *size, *s, glyphs.len()) == (first.font, first.size, skew, end - g) => {
                    out.push((start + k, style.color));
                }
                _ => {
                    out.truncate(mark);
                    return false;
                }
            }
        }
        if old.next().is_some() {
            out.truncate(mark);
            return false;
        }
        true
    }

    /// Pushes a glyph run, its glyphs at the end of the builder's.
    pub(crate) fn push_glyphs(
        &mut self,
        font: FontId,
        size: f32,
        color: Color,
        [skew, blur]: [f32; 2],
        origin: [f32; 2],
        positions: impl Iterator<Item = GlyphPos>,
    ) {
        let start = self.glyphs.len() as u32;
        // A run with glyphs cut for an ellipsis can't say how many it keeps, only how many at most: room for that
        // many at once, not growing a few at a time.
        let (fewest, most) = positions.size_hint();
        self.glyphs.reserve(most.unwrap_or(fewest));
        self.glyphs.extend(positions);
        let glyphs = GlyphRun {
            start,
            end: self.glyphs.len() as u32,
        };
        self.cmds.push(Cmd::Glyphs {
            font,
            size,
            color,
            skew,
            blur,
            origin,
            glyphs,
        });
    }
}

/// Side `side`'s color (top, right, bottom, left) in border style `style`: the 3D styles shade it darker or
/// lighter, the inner ring of a groove or ridge (`inner`) the other way round.
fn side_color(color: Color, style: BorderStyle, side: usize, inner: bool) -> Color {
    let sunk = match style {
        BorderStyle::Inset => true,
        BorderStyle::Outset => false,
        BorderStyle::Groove => !inner,
        BorderStyle::Ridge => inner,
        _ => return color,
    };
    let top_left = side == 0 || side == 3;
    shade(color, top_left == sunk)
}

/// `color` a third darker or lighter in its brightest channel, for a 3D border's sides. Colors already near
/// black aren't darkened, nor those near white lightened, and black lightens to a dark gray, so a bevel still
/// shows on them.
fn shade(color: Color, darker: bool) -> Color {
    let distance = |c: Color, to: f32| (c.r - to).powi(2) + (c.g - to).powi(2) + (c.b - to).powi(2);
    let v = color.r.max(color.g).max(color.b);
    let scale = if darker {
        if distance(color, 0.0) <= 3.0 * (32.0f32 / 255.0).powi(2) {
            return color;
        }
        (v - 0.33).max(0.0) / v
    } else {
        if distance(color, 1.0) <= 3.0 * (20.0f32 / 255.0).powi(2) {
            return color;
        }
        if v == 0.0 {
            let gray = 84.0 / 255.0;
            return Color::rgba(gray, gray, gray, color.a);
        }
        (v + 0.33).min(1.0) / v
    };
    Color::rgba(color.r * scale, color.g * scale, color.b * scale, color.a)
}

fn px(l: Length, ctx: &LengthCtx) -> f32 {
    l.to_px(ctx).unwrap_or(0.0)
}

/// Used corner radii: percentages of the width, scaled down together when neighbors would overlap.
fn radii(style: &ComputedStyle, rect: Rect, ctx: &LengthCtx) -> [f32; 4] {
    // Square corners (most boxes) are the same in any box.
    if style
        .border_radius
        .iter()
        .all(|l| matches!(l, Length::Px(v) if *v <= 0.0))
    {
        return [0.0; 4];
    }
    let r = map4(style.border_radius, |l| l.resolve(rect.w, ctx).max(0.0));
    let mut f: f32 = 1.0;
    for (sum, side) in [
        (r[0] + r[1], rect.w),
        (r[1] + r[2], rect.h),
        (r[2] + r[3], rect.w),
        (r[3] + r[0], rect.h),
    ] {
        if sum > side && sum > 0.0 {
            f = f.min(side / sum);
        }
    }
    map4(r, |v| v * f)
}

/// Gives back the room of a list well past what it holds (a first build's guess, or a list that shrank), keeping an
/// eighth more to grow into. A list that keeps its length keeps its room.
pub fn fit<T>(v: &mut Vec<T>) {
    let room = v.len() + v.len() / 8 + 16;
    if v.capacity() > room + room / 4 {
        v.shrink_to(room);
    }
}

/// `a.map(f)` for the four sides or corners of a box, built in place: an array's `map` is a loop the compiler
/// leaves as a call of its own, on paths that run for every box.
#[inline]
fn map4<T: Copy, U>(a: [T; 4], mut f: impl FnMut(T) -> U) -> [U; 4] {
    [f(a[0]), f(a[1]), f(a[2]), f(a[3])]
}

/// Where background layer `k` of a box with padding box `area` is drawn: the rect of its first tile, and on which
/// axes it repeats; `None` when it's empty. `natural` is an image's size, `None` for a gradient's.
fn layer_tile(
    style: &ComputedStyle,
    k: usize,
    area: Rect,
    ctx: &LengthCtx,
    natural: Option<(f32, f32)>,
) -> Option<(Rect, [bool; 2])> {
    fn nth<T: Copy>(list: &Option<Arc<[T]>>, k: usize, initial: T) -> T {
        list.as_ref().map_or(initial, |l| l[k % l.len()])
    }
    let size = nth(&style.background_size, k, BgSize::AUTO);
    let repeat = nth(&style.background_repeat, k, [BgRepeat::Repeat; 2]);
    let (x, y) = nth(&style.background_position, k, BG_ORIGIN);
    // A gradient has no size of its own: auto, cover and contain are the area's. An image's auto is its natural
    // size, or its shape when the other side is set, and cover and contain scale it to the area.
    let (w0, h0) = match (size, natural.filter(|&(w, h)| w > 0.0 && h > 0.0)) {
        (BgSize::Size(w, h), natural) => {
            let w = w.map(|l| l.resolve(area.w, ctx));
            let h = h.map(|l| l.resolve(area.h, ctx));
            match (w, h, natural) {
                (Some(w), Some(h), _) => (w, h),
                (Some(w), None, Some((nw, nh))) => (w, w * nh / nw),
                (None, Some(h), Some((nw, nh))) => (h * nw / nh, h),
                (None, None, Some(n)) => n,
                (w, h, None) => (w.unwrap_or(area.w), h.unwrap_or(area.h)),
            }
        }
        (BgSize::Cover | BgSize::Contain, Some((nw, nh))) => {
            let (sx, sy) = (area.w / nw, area.h / nh);
            let s = if size == BgSize::Cover { sx.max(sy) } else { sx.min(sy) };
            (nw * s, nh * s)
        }
        (BgSize::Cover | BgSize::Contain, None) => (area.w, area.h),
    };
    // `round` fits a whole number of tiles; when it's on one axis, an auto size on the other keeps the shape.
    let round = repeat.map(|r| r == BgRepeat::Round);
    let fit = |len: f32, tile: f32| len / (len / tile).round().max(1.0);
    let (mut w, mut h) = (w0, h0);
    if round[0] && w0 > 0.0 {
        w = fit(area.w, w0);
    }
    if round[1] && h0 > 0.0 {
        h = fit(area.h, h0);
    }
    match (size, round) {
        (BgSize::Size(_, None), [true, false]) if w0 > 0.0 => h = h0 * w / w0,
        (BgSize::Size(None, _), [false, true]) if h0 > 0.0 => w = w0 * h / h0,
        _ => {}
    }
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    // A percentage places that point of the tile at that point of the area.
    let rect = Rect::new(
        area.x + x.resolve(area.w - w, ctx),
        area.y + y.resolve(area.h - h, ctx),
        w,
        h,
    );
    Some((rect, repeat.map(|r| r != BgRepeat::NoRepeat)))
}

/// Resolves a gradient against the box it's laid out in, drawn in `tile`. A repeating one whose stops span less
/// than [`FINEST_REPEAT`] is its stops' average color, as CSS allows: finer stripes would only shimmer.
fn gradient(g: &Gradient, rect: Rect, current: Color, ctx: &LengthCtx, tile: Option<Tile>) -> Paint {
    let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let repeat = g.repeating;
    // A color can't stop at a tile's edge.
    let everywhere = tile.is_none_or(|t| t.repeat == [true; 2]);
    let too_fine = |stops: &[Stop], len: f32| match stops {
        [first, .., last] => everywhere && repeat && (last.offset - first.offset) * len < FINEST_REPEAT,
        _ => false,
    };
    match &g.kind {
        GradientKind::Linear { angle } => {
            let a = angle.to_radians();
            let (dx, dy) = (a.sin(), -a.cos());
            let len = (rect.w * a.sin()).abs() + (rect.h * a.cos()).abs();
            let half = len / 2.0;
            let stops = stops(g, len, current, ctx);
            if too_fine(&stops, len) {
                return Paint::Solid(average(&stops));
            }
            Paint::Linear {
                start: [cx - dx * half, cy - dy * half],
                end: [cx + dx * half, cy + dy * half],
                stops,
                repeat,
                tile,
            }
        }
        GradientKind::Radial { circle, size, center } => {
            let c = [
                rect.x + center.0.resolve(rect.w, ctx),
                rect.y + center.1.resolve(rect.h, ctx),
            ];
            let (l, r, t, b) = (c[0] - rect.x, rect.right() - c[0], c[1] - rect.y, rect.bottom() - c[1]);
            let (sx, sy) = match size {
                RadialSize::ClosestSide | RadialSize::ClosestCorner => (l.min(r), t.min(b)),
                RadialSize::FarthestSide | RadialSize::FarthestCorner => (l.max(r), t.max(b)),
            };
            let corner = matches!(size, RadialSize::ClosestCorner | RadialSize::FarthestCorner);
            let radius = if *circle {
                let r = if corner {
                    sx.hypot(sy)
                } else if matches!(size, RadialSize::ClosestSide) {
                    sx.min(sy)
                } else {
                    sx.max(sy)
                };
                [r, r]
            } else if corner {
                // An ellipse through the corner with the side ratio kept.
                [sx * std::f32::consts::SQRT_2, sy * std::f32::consts::SQRT_2]
            } else {
                [sx, sy]
            };
            let len = radius[0].max(1e-3);
            let stops = stops(g, len, current, ctx);
            if too_fine(&stops, len.min(radius[1].max(1e-3))) {
                return Paint::Solid(average(&stops));
            }
            Paint::Radial {
                center: c,
                radius: [len, radius[1].max(1e-3)],
                stops,
                repeat,
                tile,
            }
        }
        GradientKind::Conic { from, center } => Paint::Conic {
            center: [
                rect.x + center.0.resolve(rect.w, ctx),
                rect.y + center.1.resolve(rect.h, ctx),
            ],
            from: from.to_radians(),
            // Its stops are percentages of a turn.
            stops: stops(g, 1.0, current, ctx),
            repeat,
            tile,
        },
    }
}

/// The narrowest span, in pixels, a repeating gradient's stops repeat over; any finer and it's one color.
const FINEST_REPEAT: f32 = 0.5;

/// The average color of one repeat of `stops`, in premultiplied sRGB as they're blended: each stretch between
/// two stops counts by its length, or every stop the same when they're all at one place.
fn average(stops: &[Stop]) -> Color {
    let pm = |c: Color| [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
    let mut sum = [0.0f32; 4];
    let mut total = 0.0;
    for w in stops.windows(2) {
        let len = w[1].offset - w[0].offset;
        let (a, b) = (pm(w[0].color), pm(w[1].color));
        for k in 0..4 {
            sum[k] += len * (a[k] + b[k]) / 2.0;
        }
        total += len;
    }
    if total <= 0.0 {
        sum = [0.0; 4];
        for s in stops {
            let c = pm(s.color);
            for k in 0..4 {
                sum[k] += c[k];
            }
        }
        total = stops.len().max(1) as f32;
    }
    let [r, g, b, a] = sum.map(|v| v / total);
    if a <= 0.0 {
        Color::TRANSPARENT
    } else {
        Color::rgba(r / a, g / a, b / a, a)
    }
}

/// Color stop offsets, per CSS: missing first and last stops at the ends, missing middles spread evenly,
/// and no stop before the one ahead of it.
fn stops(g: &Gradient, len: f32, current: Color, ctx: &LengthCtx) -> Arc<[Stop]> {
    let n = g.stops.len();
    let mut offs: Vec<Option<f32>> = g
        .stops
        .iter()
        .map(|s| {
            s.position
                .map(|p| if len > 0.0 { p.resolve(len, ctx) / len } else { 0.0 })
        })
        .collect();
    if n > 0 {
        offs[0].get_or_insert(0.0);
        offs[n - 1].get_or_insert(1.0);
    }
    let mut prev = f32::NEG_INFINITY;
    for o in offs.iter_mut().flatten() {
        *o = o.max(prev);
        prev = *o;
    }
    let mut i = 0;
    while i < n {
        if offs[i].is_some() {
            i += 1;
            continue;
        }
        let start = i - 1;
        let mut end = i;
        while offs[end].is_none() {
            end += 1;
        }
        let (a, b) = (offs[start].unwrap_or(0.0), offs[end].unwrap_or(1.0));
        for (k, o) in offs.iter_mut().enumerate().take(end).skip(i) {
            *o = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
        }
        i = end;
    }
    g.stops
        .iter()
        .zip(offs)
        .map(|(s, o)| Stop {
            offset: o.unwrap_or(0.0),
            color: s.color.resolve(current),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprig_dom::{SourceId, parse};
    use sprig_layout::Viewport;

    /// A blurred mask keeps its coverage, spread three sigmas further each way, and is unchanged unblurred.
    #[test]
    fn blurred_masks_keep_their_coverage() {
        let mask = cpu::GlyphMask {
            x: -1,
            y: -3,
            w: 3,
            h: 2,
            cov: vec![1.0, 0.5, 0.0, 0.25, 1.0, 1.0],
        };
        assert_eq!(cpu::blur_mask(mask.clone(), 0.0), mask);
        let b = cpu::blur_mask(mask.clone(), 1.5);
        assert_eq!((b.x, b.y, b.w, b.h), (-6, -8, 13, 12));
        let (before, after) = (mask.cov.iter().sum::<f32>(), b.cov.iter().sum::<f32>());
        assert!((before - after).abs() < 1e-4, "{before} then {after}");
        assert!(b.cov.iter().all(|&c| (0.0..1.0).contains(&c)));
        let at = |x: usize, y: usize| b.cov[y * b.w + x];
        assert!(
            at(6, 5) > at(3, 5) && at(3, 5) > at(0, 5),
            "it falls off away from the glyph"
        );
    }

    #[test]
    fn path_gradients_spread_past_their_ends() {
        let stops: Arc<[Stop]> = Arc::from([]);
        let mut g = PathGradient {
            // x from 10 to 30 is 0 to 1.
            to_unit: [0.05, 0.0, 0.0, 0.05, -0.5, 0.0],
            focal: None,
            spread: Spread::Pad,
            stops,
        };
        assert_eq!(g.t([20.0, 7.0]), 0.5);
        assert_eq!(g.t([50.0, 0.0]), 2.0);
        g.spread = Spread::Repeat;
        assert!((g.t([35.0, 0.0]) - 0.25).abs() < 1e-5);
        g.spread = Spread::Reflect;
        assert!((g.t([35.0, 0.0]) - 0.75).abs() < 1e-5);
        assert!((g.t([5.0, 0.0]) - 0.25).abs() < 1e-5);
        // Radial: out from the focal point to the unit circle.
        g.spread = Spread::Pad;
        g.to_unit = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        g.focal = Some([0.0, 0.0]);
        assert!((g.t([0.6, 0.8]) - 1.0).abs() < 1e-5);
        assert!((g.t([0.3, 0.0]) - 0.3).abs() < 1e-5);
        g.focal = Some([0.5, 0.0]);
        assert_eq!(g.t([0.5, 0.0]), 0.0);
        // Halfway from the focal point to the circle, either way.
        assert!((g.t([0.75, 0.0]) - 0.5).abs() < 1e-5);
        assert!((g.t([-0.25, 0.0]) - 0.5).abs() < 1e-5);
    }
    use sprig_style::{CascadeInput, Origin, RuleIndex, USER_AGENT_CSS, compute, parse_sheet};

    fn draw(body: &str, css: &str, w: f32, h: f32) -> (DisplayList, cpu::Image) {
        let mut atoms = Atoms::default();
        let html = format!("<html><body>{body}</body></html>");
        let m = parse(SourceId(0), &html, &mut atoms);
        let mut diags = m.diagnostics.clone();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            SourceId(1),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
        let sheets = vec![ua, author];
        let index = RuleIndex::new(&sheets);
        let styles = compute(
            CascadeInput {
                tree: &m.tree,
                atoms: &mut atoms,
                sheets: &sheets,
                index: &index,
                source: SourceId(0),
                viewport: (w, h),
            },
            &mut diags,
        );
        assert!(diags.is_empty(), "{diags:?}");
        let mut engine = TextEngine::new();
        let viewport = Viewport {
            width: w,
            height: h,
            auto_height: false,
        };
        let layout = sprig_layout::layout(&m.tree, &atoms, &styles, &mut engine, viewport);
        let list = build(&m.tree, &atoms, &styles, &layout, &mut engine, (w, h));
        let image = cpu::render(&list, &mut engine);
        (list, image)
    }

    const BASE: &str = "body { margin: 0 } ";

    /// A rebuild moves the glyph runs of text that only moved, and its list is the one a fresh build makes, as
    /// the page is resized and restyled.
    #[test]
    fn rebuilt_lists_match_a_fresh_build() {
        let mut atoms = Atoms::default();
        let cards: String = (0..9)
            .map(|i| format!("<div class=card><p>Card {i} <span class=s>bold</span></p><p class=c>Middle</p></div>"))
            .collect();
        let html = format!("<html><body><div class=grid>{cards}</div><p class=i>Slanted</p></body></html>");
        let m = parse(SourceId(0), &html, &mut atoms);
        let mut diags = Vec::new();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            SourceId(1),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        let mut engine = TextEngine::new();
        let mut list_index: Option<(DisplayList, PaintIndex)> = None;
        let mut moved = Vec::new();
        let base = ".grid { display: grid; grid-template-columns: repeat(3, 1fr) } .c { text-align: center } \
                    .i { font-style: italic }";
        let steps = [
            (300.0, ""),
            (320.0, ""),
            (321.5, ".s { color: red }"),
            (321.5, ".s { visibility: hidden }"),
            (300.0, ".s { background: yellow }"),
            (300.0, ""),
            (280.0, ".c { text-align: right }"),
        ];
        for (w, css) in steps {
            let author = parse_sheet(
                &format!("{BASE}{base} {css}"),
                SourceId(2),
                0,
                Origin::Author,
                &mut atoms,
                &mut diags,
            );
            let sheets = vec![ua.clone(), author];
            let index = RuleIndex::new(&sheets);
            let styles = compute(
                CascadeInput {
                    tree: &m.tree,
                    atoms: &mut atoms,
                    sheets: &sheets,
                    index: &index,
                    source: SourceId(0),
                    viewport: (w, 400.0),
                },
                &mut diags,
            );
            assert!(diags.is_empty(), "{diags:?}");
            let viewport = Viewport {
                width: w,
                height: 400.0,
                auto_height: false,
            };
            let layout = sprig_layout::layout(&m.tree, &atoms, &styles, &mut engine, viewport);
            let fresh = build(&m.tree, &atoms, &styles, &layout, &mut engine, (w, 400.0));
            match &mut list_index {
                None => {
                    list_index = Some(build_indexed(
                        &m.tree,
                        &atoms,
                        &styles,
                        &layout,
                        &mut engine,
                        (w, 400.0),
                        &NO_MEDIA,
                    ))
                }
                Some((list, index)) => {
                    rebuild(
                        list,
                        index,
                        &m.tree,
                        &atoms,
                        &styles,
                        &layout,
                        &mut engine,
                        (w, 400.0),
                        &NO_MEDIA,
                    );
                    assert_eq!(list.cmds, fresh.cmds, "rebuilt at {w} with {css:?}");
                    assert_eq!(list.glyphs, fresh.glyphs, "rebuilt at {w} with {css:?}");
                    moved.push(index.moved);
                }
            }
        }
        // The same text drawn again moves its runs rather than make new ones: all of it but what's restyled or
        // aligned in another width.
        assert_eq!(moved, [19, 19, 10, 1, 10, 19], "runs moved by each rebuild");
    }

    /// Many changes, marked, merge as few do, sorted.
    #[test]
    fn many_changes_merge_as_few_do() {
        let len = 1000;
        let mut changed: Vec<Range<usize>> = (0..len)
            .filter(|i| i % 7 < 3 || (60..200).contains(i) || i % 64 == 63 || i % 64 == 0)
            .map(|i| i..i + 1)
            .rev()
            .collect();
        changed.push(999..1000);
        assert!(changed.len() >= SORTED_CHANGES);
        let mut want: Vec<Range<usize>> = Vec::new();
        let mut sorted = changed.clone();
        sorted.sort_unstable_by_key(|r| r.start);
        for r in sorted {
            match want.last_mut() {
                Some(m) if m.end >= r.start => m.end = m.end.max(r.end),
                _ => want.push(r),
            }
        }
        let cmds = vec![Cmd::PopLayer; len];
        let got = merge_changes(&mut changed, &mut Vec::new(), &cmds, vec![0..1, 2..3]);
        assert_eq!(got, want);
        assert!(changed.is_empty());
        // Few are sorted, and merge the same.
        let mut few = vec![5..6, 1..2, 2..3, 9..10, 6..7];
        assert_eq!(
            merge_changes(&mut few, &mut Vec::new(), &cmds, Vec::new()),
            vec![1..3, 5..7, 9..10]
        );
        // Only transforms between two (groups side by side) join them, both ways; a gap with anything else, or
        // a longer one, doesn't.
        let mut grouped = cmds.clone();
        for i in [3, 4, 20, 21] {
            grouped[i] = if i % 2 == 1 {
                Cmd::PopTransform
            } else {
                Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, 1.0, 2.0])
            };
        }
        grouped[30..30 + JOINED_GAP + 1].fill(Cmd::PopTransform);
        let mut few = vec![1..3, 5..7, 19..20, 22..23, 29..30, 30 + JOINED_GAP + 1..40];
        let want = vec![1..7, 19..23, 29..30, 30 + JOINED_GAP + 1..40];
        assert_eq!(merge_changes(&mut few, &mut Vec::new(), &grouped, Vec::new()), want);
        let mut many: Vec<Range<usize>> = want
            .iter()
            .flat_map(|r| r.clone())
            .filter(|&i| !matches!(grouped[i], Cmd::PushTransform(_) | Cmd::PopTransform))
            .map(|i| i..i + 1)
            .collect();
        many.extend((100..100 + SORTED_CHANGES).step_by(2).map(|i| i..i + 1));
        let got = merge_changes(&mut many, &mut Vec::new(), &grouped, Vec::new());
        assert_eq!(got[..4], want[..]);
    }

    #[test]
    fn floor_px_is_floor() {
        for x in [
            0.0f32,
            -0.0,
            0.5,
            -0.5,
            1.0,
            -1.0,
            2.999,
            -2.001,
            1e7 + 0.5,
            -1e7,
            8_388_608.0,
            3e9,
            -3e9,
            1e-9,
        ] {
            // (Minus zero comes back as zero, the same to `==`.)
            assert_eq!(floor_px(x), x.floor(), "{x}");
        }
        assert!(floor_px(f32::NAN).is_nan());
    }

    #[test]
    fn fills_boxes_over_a_white_canvas() {
        let (_, img) = draw(
            "<div></div>",
            &format!("{BASE} div {{ width: 10px; height: 10px; background: #ff0000 }}"),
            20.0,
            20.0,
        );
        assert_eq!(img.pixel(5, 5), [255, 0, 0, 255]);
        assert_eq!(img.pixel(15, 15), [255, 255, 255, 255]);
    }

    #[test]
    fn rounded_corners_leave_the_corner_out() {
        let css = format!("{BASE} div {{ width: 40px; height: 40px; background: #000; border-radius: 20px }}");
        let (_, img) = draw("<div></div>", &css, 40.0, 40.0);
        assert_eq!(img.pixel(1, 1), [255, 255, 255, 255]);
        assert_eq!(img.pixel(20, 20), [0, 0, 0, 255]);
        // The edge of the circle is antialiased.
        let edge = img.pixel(20, 0)[0];
        assert!(edge > 0 && edge < 255, "{edge}");
    }

    #[test]
    fn opacity_fades_what_it_draws() {
        let css = format!("{BASE} div {{ width: 10px; height: 10px; background: #000; opacity: 0.5 }}");
        let (list, img) = draw("<div></div>", &css, 10.0, 10.0);
        assert!(matches!(list.cmds[0], Cmd::PushOpacity { opacity: 0.5 }));
        assert!(!list.cmds.iter().any(|c| matches!(c, Cmd::PushLayer { .. })));
        let v = img.pixel(5, 5)[0];
        assert!((126..=129).contains(&v), "{v}");
    }

    #[test]
    fn opacity_fades_each_child_but_isolate_composites_them_once() {
        // Two overlapping black squares at half opacity: faded one by one, the overlap shows both (75% black);
        // isolated, the group is drawn whole and then faded (50% black).
        let base = format!(
            "{BASE} #g {{ position: relative; width: 20px; height: 10px; opacity: 0.5 }}              i {{ position: absolute; top: 0; width: 10px; height: 10px; background: #000 }}              #a {{ left: 0 }} #b {{ left: 5px }}"
        );
        let html = r#"<div id="g"><i id="a"></i><i id="b"></i></div>"#;
        let (_, img) = draw(html, &base, 20.0, 10.0);
        let (one, both) = (img.pixel(2, 5)[0], img.pixel(7, 5)[0]);
        assert!((126..=129).contains(&one), "{one}");
        assert!((62..=65).contains(&both), "{both}");
        let (list, img) = draw(html, &format!("{base} #g {{ isolation: isolate }}"), 20.0, 10.0);
        assert!(matches!(list.cmds[0], Cmd::PushLayer { opacity: 0.5 }));
        let both = img.pixel(7, 5)[0];
        assert!((126..=129).contains(&both), "{both}");
    }

    #[test]
    fn overflow_hidden_clips_children() {
        let css = format!(
            "{BASE} #o {{ width: 10px; height: 10px; overflow: hidden }} #i {{ width: 30px; height: 30px; background: #00f }}"
        );
        let (_, img) = draw(r#"<div id="o"><div id="i"></div></div>"#, &css, 30.0, 30.0);
        assert_eq!(img.pixel(5, 5), [0, 0, 255, 255]);
        assert_eq!(img.pixel(20, 5), [255, 255, 255, 255]);
    }

    #[test]
    fn body_background_becomes_the_canvas() {
        let (list, img) = draw("", "body { background: #102030; height: 5px }", 20.0, 20.0);
        assert_eq!(list.canvas.to_hex(), "#102030");
        assert!(list.cmds.is_empty(), "{:?}", list.cmds);
        assert_eq!(img.pixel(19, 19), [0x10, 0x20, 0x30, 255]);
    }

    #[test]
    fn borders_take_their_side_colors() {
        let css =
            format!("{BASE} div {{ width: 20px; height: 20px; border: 4px solid #f00; border-left-color: #0f0 }}");
        let (_, img) = draw("<div></div>", &css, 40.0, 40.0);
        assert_eq!(img.pixel(14, 1), [255, 0, 0, 255]);
        assert_eq!(img.pixel(1, 14), [0, 255, 0, 255]);
        assert_eq!(img.pixel(14, 14), [255, 255, 255, 255]);
    }

    #[test]
    fn text_puts_ink_inside_its_box() {
        let css = format!("{BASE} p {{ margin: 0; font-size: 20px; color: #000 }}");
        let (list, img) = draw("<p>Hello</p>", &css, 80.0, 30.0);
        assert!(
            list.cmds
                .iter()
                .any(|c| matches!(c, Cmd::Glyphs { glyphs, .. } if glyphs.len() == 5))
        );
        assert_eq!(
            list.cmds
                .iter()
                .map(|c| match c {
                    Cmd::Glyphs { glyphs, .. } => glyphs.len(),
                    _ => 0,
                })
                .sum::<usize>(),
            list.glyphs.len(),
            "every glyph in a run"
        );
        let dark = (0..30)
            .flat_map(|y| (0..80).map(move |x| (x, y)))
            .filter(|&(x, y)| img.pixel(x, y)[0] < 100)
            .count();
        assert!(dark > 40, "{dark} dark pixels");
        assert!(
            (60..80).all(|x| (0..30).all(|y| img.pixel(x, y)[0] > 200)),
            "ink past the word"
        );
    }

    #[test]
    fn shadows_darken_outside_the_box() {
        let css = format!(
            "{BASE} div {{ margin: 20px; width: 20px; height: 20px; background: #fff; box-shadow: 0 0 8px #000 }}"
        );
        let (_, img) = draw("<div></div>", &css, 60.0, 60.0);
        assert_eq!(img.pixel(30, 30), [255, 255, 255, 255]);
        let near = img.pixel(18, 30)[0];
        let far = img.pixel(5, 30)[0];
        assert!(near < far && far > 240 && near < 200, "near {near} far {far}");
    }

    #[test]
    fn scaling_doubles_geometry() {
        let css = format!("{BASE} div {{ width: 10px; height: 10px; background: #f00 }}");
        let (list, _) = draw("<div></div>", &css, 20.0, 20.0);
        let s = list.scaled(2.0);
        assert_eq!(s.size, (40.0, 40.0));
        let Cmd::Fill { shape, .. } = &s.cmds[0] else { panic!() };
        assert_eq!(shape.rect, Rect::new(0.0, 0.0, 20.0, 20.0));
    }

    #[test]
    fn gradient_stops_spread_evenly() {
        let ctx = LengthCtx {
            font_size: 16.0,
            line_height: 19.2,
            root_font_size: 16.0,
            root_line_height: 19.2,
            viewport: (100.0, 100.0),
        };
        let g = Gradient {
            kind: GradientKind::Linear { angle: 90.0 },
            stops: vec![
                sprig_style::values::GradientStop {
                    color: sprig_style::values::ColorValue::Color(Color::BLACK),
                    position: None,
                },
                sprig_style::values::GradientStop {
                    color: sprig_style::values::ColorValue::Color(Color::WHITE),
                    position: None,
                },
                sprig_style::values::GradientStop {
                    color: sprig_style::values::ColorValue::Color(Color::BLACK),
                    position: None,
                },
            ],
            repeating: false,
        };
        let s = stops(&g, 100.0, Color::BLACK, &ctx);
        assert_eq!(s.iter().map(|s| s.offset).collect::<Vec<_>>(), [0.0, 0.5, 1.0]);
    }

    /// A repeat too fine to draw is one color: its stops' average, each stretch counted by its length, blended
    /// premultiplied as the stops are.
    #[test]
    fn too_fine_repeats_average_their_stops() {
        let stop = |offset, color| Stop { offset, color };
        let (red, blue) = (Color::from_hex(0xff0000), Color::from_hex(0x0000ff));
        assert_eq!(
            average(&[stop(0.0, red), stop(1.0, blue)]),
            Color::rgba(0.5, 0.0, 0.5, 1.0)
        );
        // Red for three quarters, then red to blue.
        let a = average(&[stop(0.0, red), stop(0.75, red), stop(1.0, blue)]);
        assert_eq!(a, Color::rgba(0.875, 0.0, 0.125, 1.0));
        // All at one place: every stop the same.
        assert_eq!(
            average(&[stop(0.5, red), stop(0.5, blue)]),
            Color::rgba(0.5, 0.0, 0.5, 1.0)
        );
        // Fading out keeps its color and halves its alpha.
        assert_eq!(
            average(&[stop(0.0, red), stop(1.0, Color::TRANSPARENT)]),
            Color::rgba(1.0, 0.0, 0.0, 0.5)
        );
    }
}
