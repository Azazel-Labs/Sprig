//! The display list: its commands, paints, glyph runs and clips, and the splices that edit it.

use super::*;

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
    /// Point `p` brought into the first tile on each axis that repeats (paint.wgsl `tiled`). Where the paint
    /// ends, past the tile on an axis that doesn't, is [`Tile::cut`]'s.
    pub fn place(&self, p: [f32; 2]) -> [f32; 2] {
        let mut q = p;
        for k in 0..2 {
            if self.repeat[k] {
                let d = p[k] - self.origin[k];
                q[k] = self.origin[k] + d - self.size[k] * (d / self.size[k]).floor();
            }
        }
        q
    }

    /// The rectangle the paint ends at, antialiased as a shape's edges are, in a fill of `shape`: the tile's
    /// sides on the axes it doesn't repeat on, those that end inside `shape`; the others reach past it, so the
    /// shape's own edge is the only one there (two edges on one line would each half cover its pixels).
    /// `None` when nothing ends inside it (paint.wgsl `tile_cut`).
    pub fn cut(&self, shape: Rect) -> Option<Rect> {
        const PAST: f32 = 2.0;
        const ON: f32 = 1e-3;
        let (lo, hi) = ([shape.x, shape.y], [shape.right(), shape.bottom()]);
        let (mut a, mut b) = ([lo[0] - PAST, lo[1] - PAST], [hi[0] + PAST, hi[1] + PAST]);
        let mut cuts = false;
        for k in 0..2 {
            if self.repeat[k] {
                continue;
            }
            let (start, end) = (self.origin[k], self.origin[k] + self.size[k]);
            if start > lo[k] + ON {
                (a[k], cuts) = (start, true);
            }
            if end < hi[k] - ON {
                (b[k], cuts) = (end, true);
            }
        }
        cuts.then(|| Rect::new(a[0], a[1], (b[0] - a[0]).max(0.0), (b[1] - a[1]).max(0.0)))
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
    /// Draws what comes until the matching [`Cmd::PopFilter`] into a layer of its own, run through these steps
    /// (`filter`) and composited: offscreen passes, a blur's two more, each the size of what it draws and as far
    /// as the steps reach ([`filter_reach`]).
    PushFilter(Arc<[FilterStep]>),
    PopFilter,
    /// Draws what's been drawn under `rect` so far (in the same layer), run through these steps
    /// (`backdrop-filter`), over itself in `rect`, inside the clips around: an element's frosted glass. Its
    /// element clips it to its rounded border box. The steps read as far around `rect` as they reach
    /// ([`filter_reach`]).
    Backdrop {
        rect: Rect,
        steps: Arc<[FilterStep]>,
    },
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
    /// is) each pixel a square of its color. See [`cpu::image_sampling`] for how it's sampled. Only `region` of the
    /// image is drawn (x, y, width, height in its pixels: a sprite on a sheet, a slice of a border image), as if it
    /// were all there is; its pixels are multiplied by `tint` (sRGB, straight alpha: `image-tint`), white for none.
    /// `joins` are the sides of `shape` (top, right, bottom, left) another image meets edge to edge, as a border
    /// image's pieces meet: a pixel there goes wholly to the one its center is in rather than each covering part of
    /// it, which would leave a seam (cpu.rs `joined_coverage`); its other sides are antialiased.
    Image {
        image: Arc<sprig_image::Image>,
        region: [u32; 4],
        tint: [u8; 4],
        tile: Tile,
        shape: RRect,
        smooth: bool,
        joins: [bool; 4],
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
    /// The canvas color under everything: the root's background, or the body's, or else transparent, so what the
    /// host drew under the page shows (a browser's white, an engine's frame).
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
            canvas: Color::TRANSPARENT,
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
    pub(crate) cut: Vec<Range<usize>>,
    pub(crate) added: Vec<Range<usize>>,
    pub(crate) changed: Vec<Range<usize>>,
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
pub(crate) fn scaled_glyph(g: GlyphPos, s: f32) -> GlyphPos {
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
    pub(crate) fn moved(&self, by: [f32; 2]) -> Cmd {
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
            Cmd::Backdrop { rect, .. } => *rect = r(*rect),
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
            | Cmd::PushFilter(_)
            | Cmd::PopFilter
            | Cmd::PushTransform(_)
            | Cmd::PopTransform => {}
        }
        c
    }

    /// The same command at `s` device pixels per CSS pixel, but for a glyph run's glyphs, which are its list's
    /// (see [`DisplayList::scaled`]).
    pub(crate) fn scaled(&self, s: f32) -> Cmd {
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
                region,
                tint,
                tile,
                shape,
                smooth,
                joins,
            } => Cmd::Image {
                image: image.clone(),
                region: *region,
                tint: *tint,
                tile: Tile {
                    origin: tile.origin.map(|v| v * s),
                    size: tile.size.map(|v| v * s),
                    repeat: tile.repeat,
                },
                shape: rr(*shape),
                smooth: *smooth,
                joins: *joins,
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
            Cmd::PushFilter(steps) => Cmd::PushFilter(steps.iter().map(|f| f.scaled(s)).collect()),
            Cmd::Backdrop { rect, steps } => Cmd::Backdrop {
                rect: r(*rect),
                steps: steps.iter().map(|f| f.scaled(s)).collect(),
            },
            other => other.clone(),
        }
    }
}
