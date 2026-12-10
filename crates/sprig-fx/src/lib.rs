//! Fast vector effects: lines, polylines, discs, rings, arcs, pies and rounded rectangles, each drawn as one
//! instance whose shader works out its coverage from a signed distance, so a frame of thousands of lines is one
//! buffer write and one draw, with nothing rasterized on the CPU.
//!
//! Build a frame's shapes in an [`Fx`], then draw it: on the GPU with [`gpu::FxRenderer`] (feature `wgpu`),
//! in a `canvas` of the page or any render pass of your own, or on the CPU with [`cpu::render`], the reference
//! the GPU is tested against. Strokes take a width that can taper along a polyline, caps, dashes, a gradient
//! along their length and a glow; anything can be drawn as additive light ([`Blend::Add`]), which brightens
//! what's under it. Widths under a pixel draw a pixel wide and fade instead of breaking up.
//!
//! [`lightning`] builds bolts and the crackle of lightning around an element's outline from these shapes. It
//! keeps no state: what it draws is a function of a seed and the time, so drawing a frame again draws the same.
//!
//! ```
//! use sprig_fx::{Fill, Fx, Stroke, cpu};
//! use sprig_style::values::Color;
//!
//! let mut fx = Fx::new();
//! let blue = Color::rgba(0.4, 0.7, 1.0, 1.0);
//! fx.line([10.0, 10.0], [90.0, 30.0], &Stroke::new(3.0, blue).glow(6.0, 0.8).add());
//! fx.polyline(&[[10.0, 50.0], [40.0, 70.0], [70.0, 50.0], [90.0, 70.0]], false, &Stroke::new(2.0, blue).dash(6.0, 4.0));
//! fx.disc([50.0, 85.0], 6.0, &Fill::new(Color::WHITE));
//! let image = cpu::render(&fx, (100, 100), cpu::Placement::default(), Color::BLACK);
//! assert_eq!(image.width, 100);
//! ```

use sprig_style::values::Color;

pub mod cpu;
pub mod effect;
#[cfg(feature = "wgpu")]
pub mod gpu;
pub mod lightning;
mod shade;

#[cfg(test)]
mod tests;

/// The WGSL that draws [`Instance`]s: entry points `vs` and `fs`. [`gpu::FxRenderer`] uses it; a renderer of
/// your own can too. Its layout:
///
/// - Bind group 0, binding 0: a uniform of 32 bytes, `size: vec2<f32>` (the target's size in pixels),
///   `offset: vec2<f32>` and `scale: f32` (a shape's point `p` is drawn at `p * scale + offset`), padded.
/// - Vertex buffer 0, stepped per instance, [`INSTANCE_STRIDE`] bytes: a `uint32x4` at location 0, then four
///   `float32x4` at locations 1 to 4. Draw 6 vertices per instance, as a triangle list.
/// - Output: premultiplied color, blended `One, OneMinusSrcAlpha` (premultiplied alpha over).
pub const SHADER: &str = concat!(include_str!("fx.wgsl"), include_str!("fx_wgpu.wgsl"));
/// The effect math alone, without its binding or entry points: [`SHADER`] is it and the wgpu binding. It reads
/// its uniform through `sprig_fx_globals`, which whoever binds it defines (see fx_wgpu.wgsl).
pub const SHADER_CORE: &str = include_str!("fx.wgsl");

/// The bytes of one [`Instance`] in a vertex buffer.
pub const INSTANCE_STRIDE: u64 = size_of::<Instance>() as u64;

/// What an instance draws.
pub(crate) const SEGMENT: u32 = 0;
pub(crate) const DISC: u32 = 1;
pub(crate) const ARC: u32 = 2;
pub(crate) const PIE: u32 = 3;
pub(crate) const RECT: u32 = 4;
pub(crate) const KIND: u32 = 0xff;
/// A segment's cap at its start, in bits 8 and 9, and at its end, in bits 10 and 11: [`Cap`] as a number.
pub(crate) const CAP_START: u32 = 8;
pub(crate) const CAP_END: u32 = 10;
/// A segment of a polyline that meets another at its start (or end): it draws only its side of the line that
/// halves the angle between them, so the two cover each pixel there once.
pub(crate) const JOIN_START: u32 = 1 << 12;
pub(crate) const JOIN_END: u32 = 1 << 13;
/// Drawn as additive light: alpha 0.
pub(crate) const ADD: u32 = 1 << 14;
pub(crate) const DASHED: u32 = 1 << 15;

/// One shape, as the shader takes it: 80 bytes.
///
/// `u` is `[kind and flags, start color, end color, 0]`, colors in straight-alpha RGBA8 (red in the low byte).
/// Then, by kind: a segment's `ab` is its two ends and `pn` the points before and after them on its polyline; a
/// disc, ring, arc or pie's `ab.xy` is its center, `pn` its middle direction and the cosine and sine of half its
/// sweep; a rectangle's `ab` is its center and half its size. `rg` is two radii (a segment's half widths at
/// each end; a disc's radius and, for a ring or arc, half its thickness; a rectangle's corner radius and half
/// its stroke), the glow's radius and strength. `dash` is the dash and gap lengths, the distance along the line
/// at the segment's start (with the dash's phase), and the feather: pixels added to the edge's 1-pixel ramp.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub u: [u32; 4],
    pub ab: [f32; 4],
    pub pn: [f32; 4],
    pub rg: [f32; 4],
    pub dash: [f32; 4],
}

/// How a stroke's open ends are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    /// A half disc past the end.
    #[default]
    Round,
    /// Flat, at the end.
    Butt,
    /// Flat, half the width past the end.
    Square,
}

impl Cap {
    fn bits(self) -> u32 {
        match self {
            Cap::Round => 0,
            Cap::Butt => 1,
            Cap::Square => 2,
        }
    }
}

/// How a shape is drawn over what's under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    /// Over it, as paint is.
    #[default]
    Over,
    /// Added to it, as light is: what's under shows through, brighter.
    Add,
}

/// Dashes along a stroke: `on` drawn, `off` skipped, starting `phase` into the pattern. Each dash gets the
/// stroke's caps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dash {
    pub on: f32,
    pub off: f32,
    pub phase: f32,
}

/// Light around a shape: its color, at `strength` at the edge, fading to nothing `radius` past it. It's
/// added to what's under it, so it brightens; it's drawn in the shader, with no blur pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glow {
    pub radius: f32,
    pub strength: f32,
}

/// How a line, polyline, ring or arc is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Its width: a polyline's widths, given per point, take its place.
    pub width: f32,
    pub color: Color,
    /// The color at its end, for a gradient along it.
    pub end_color: Option<Color>,
    pub cap: Cap,
    pub dash: Option<Dash>,
    pub glow: Glow,
    pub blend: Blend,
    /// Pixels added to the 1-pixel ramp across its edge, for a soft one.
    pub feather: f32,
}

impl Stroke {
    pub fn new(width: f32, color: Color) -> Stroke {
        Stroke {
            width,
            color,
            end_color: None,
            cap: Cap::Round,
            dash: None,
            glow: Glow::default(),
            blend: Blend::Over,
            feather: 0.0,
        }
    }

    /// This stroke fading from its color to `end` along its length.
    pub fn gradient(mut self, end: Color) -> Stroke {
        self.end_color = Some(end);
        self
    }

    pub fn cap(mut self, cap: Cap) -> Stroke {
        self.cap = cap;
        self
    }

    /// This stroke dashed: `on` drawn, `off` skipped.
    pub fn dash(mut self, on: f32, off: f32) -> Stroke {
        self.dash = Some(Dash { on, off, phase: 0.0 });
        self
    }

    /// The dash pattern started `phase` in: move it over time and the dashes march.
    pub fn phase(mut self, phase: f32) -> Stroke {
        if let Some(d) = &mut self.dash {
            d.phase = phase;
        }
        self
    }

    pub fn glow(mut self, radius: f32, strength: f32) -> Stroke {
        self.glow = Glow { radius, strength };
        self
    }

    /// This stroke drawn as additive light ([`Blend::Add`]).
    pub fn add(mut self) -> Stroke {
        self.blend = Blend::Add;
        self
    }

    pub fn feather(mut self, pixels: f32) -> Stroke {
        self.feather = pixels;
        self
    }

    fn color_at(&self, t: f32) -> Color {
        match self.end_color {
            Some(end) => mix(self.color, end, t),
            None => self.color,
        }
    }

    fn flags(&self) -> u32 {
        let mut f = 0;
        if self.blend == Blend::Add {
            f |= ADD;
        }
        if self.dash.is_some_and(|d| d.on > 0.0 && d.off > 0.0) {
            f |= DASHED;
        }
        f
    }

    fn dash_lengths(&self) -> [f32; 2] {
        match self.dash {
            Some(d) if d.on > 0.0 && d.off > 0.0 => [d.on, d.off],
            _ => [0.0, 0.0],
        }
    }
}

/// How a disc, pie or rectangle is filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub color: Color,
    /// The color at its edge, for a gradient from its center (a disc or pie's).
    pub edge_color: Option<Color>,
    pub glow: Glow,
    pub blend: Blend,
    /// Pixels added to the 1-pixel ramp across its edge: a soft dot, as a particle is, with a few.
    pub feather: f32,
}

impl Fill {
    pub fn new(color: Color) -> Fill {
        Fill {
            color,
            edge_color: None,
            glow: Glow::default(),
            blend: Blend::Over,
            feather: 0.0,
        }
    }

    /// This fill fading from its color at the center to `edge` at the edge.
    pub fn gradient(mut self, edge: Color) -> Fill {
        self.edge_color = Some(edge);
        self
    }

    pub fn glow(mut self, radius: f32, strength: f32) -> Fill {
        self.glow = Glow { radius, strength };
        self
    }

    /// This fill drawn as additive light ([`Blend::Add`]).
    pub fn add(mut self) -> Fill {
        self.blend = Blend::Add;
        self
    }

    pub fn feather(mut self, pixels: f32) -> Fill {
        self.feather = pixels;
        self
    }

    fn flags(&self) -> u32 {
        if self.blend == Blend::Add { ADD } else { 0 }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

/// `c` as straight-alpha RGBA8, red in the low byte, each channel rounded to the nearest 255th (adding a half
/// and truncating, as `round` does for what isn't negative, without a call into libm).
fn pack(c: Color) -> u32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    byte(c.r) | (byte(c.g) << 8) | (byte(c.b) << 16) | (byte(c.a) << 24)
}

/// How far apart two points are. Not `hypot`, which guards against overflow (no worry at page coordinates) at
/// many times the cost.
fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

/// A frame's shapes, in the order they're drawn. Keep one and [`Fx::clear`] it each frame: its buffers are
/// reused.
#[derive(Clone, Debug, Default)]
pub struct Fx {
    instances: Vec<Instance>,
    points: Vec<[f32; 2]>,
    widths: Vec<f32>,
    /// What the generators (lightning) build their shapes in, kept for the next frame's.
    pub(crate) scratch: lightning::Scratch,
}

impl Fx {
    pub fn new() -> Fx {
        Fx::default()
    }

    /// Takes every shape away, keeping the buffers.
    pub fn clear(&mut self) {
        self.instances.clear();
    }

    pub fn len(&self) -> usize {
        self.instances.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// The shapes as the shader takes them, one instance each (a polyline has one per segment).
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// Multiplies the alpha of the shapes from shape `from` on by `alpha` (an opacity around them).
    pub fn fade(&mut self, from: usize, alpha: f32) {
        if alpha >= 1.0 {
            return;
        }
        let k = alpha.max(0.0);
        let fade = |c: u32| {
            let a = ((c >> 24) as f32 * k + 0.5) as u32;
            (c & 0x00ff_ffff) | (a << 24)
        };
        for i in self.instances.iter_mut().skip(from) {
            i.u[1] = fade(i.u[1]);
            i.u[2] = fade(i.u[2]);
        }
    }

    /// A line from `a` to `b`.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], stroke: &Stroke) {
        self.stroke_points(&[a, b], None, false, stroke);
    }

    /// A line through `points`, the segments meeting in round joins, back to the first when `closed`. Where
    /// segments meet each pixel is covered once, so a translucent polyline has no darker joints. A gradient
    /// and dashes run along its whole length.
    pub fn polyline(&mut self, points: &[[f32; 2]], closed: bool, stroke: &Stroke) {
        self.stroke_points(points, None, closed, stroke);
    }

    /// [`Fx::polyline`] with its width given at each point, changing smoothly between them: a bolt that's
    /// thin at its ends, a brush stroke. `widths` has a width per point (the stroke's width for any missing).
    pub fn polyline_widths(&mut self, points: &[[f32; 2]], widths: &[f32], closed: bool, stroke: &Stroke) {
        self.stroke_points(points, Some(widths), closed, stroke);
    }

    fn stroke_points(&mut self, points: &[[f32; 2]], widths: Option<&[f32]>, closed: bool, stroke: &Stroke) {
        // Points that repeat the one before draw nothing and have no direction: they're left out.
        let (mut pts, mut ws) = (std::mem::take(&mut self.points), std::mem::take(&mut self.widths));
        pts.clear();
        ws.clear();
        for (i, &p) in points.iter().enumerate() {
            let w = widths.and_then(|w| w.get(i).copied()).unwrap_or(stroke.width);
            if pts.last() == Some(&p) {
                continue;
            }
            pts.push(p);
            ws.push(w.max(0.0));
        }
        if closed && pts.len() > 2 && pts.first() == pts.last() {
            pts.pop();
            ws.pop();
        }
        let n = pts.len();
        if n == 1 {
            // A polyline of one point is a dot, as a zero-length line with round caps draws.
            if stroke.cap != Cap::Butt {
                let r = ws[0] / 2.0;
                let mut fill = Fill::new(stroke.color);
                fill.glow = stroke.glow;
                fill.blend = stroke.blend;
                fill.feather = stroke.feather;
                if stroke.cap == Cap::Round {
                    self.disc(pts[0], r, &fill);
                } else {
                    self.rect([pts[0][0] - r, pts[0][1] - r], [2.0 * r; 2], 0.0, &fill);
                }
            }
        } else if n >= 2 {
            let closed = closed && n > 2;
            let segments = if closed { n } else { n - 1 };
            // A gradient runs along the whole length; a stroke of one color is packed once.
            let gradient = stroke.end_color.is_some();
            let total: f32 = if gradient {
                (0..segments).map(|i| dist(pts[i], pts[(i + 1) % n])).sum()
            } else {
                0.0
            };
            let color = pack(stroke.color);
            let [on, off] = stroke.dash_lengths();
            let phase = stroke.dash.map_or(0.0, |d| d.phase);
            let cap = stroke.cap.bits();
            let flags = stroke.flags();
            let mut along = 0.0;
            for i in 0..segments {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let len = dist(a, b);
                let joined_start = closed || i > 0;
                let joined_end = closed || i + 1 < segments;
                let prev = if joined_start { pts[(i + n - 1) % n] } else { a };
                let next = if joined_end { pts[(i + 2) % n] } else { b };
                let mut f = flags | SEGMENT;
                // A joint is round; only open ends get the stroke's cap.
                if joined_start {
                    f |= JOIN_START;
                } else {
                    f |= cap << CAP_START;
                }
                if joined_end {
                    f |= JOIN_END;
                } else {
                    f |= cap << CAP_END;
                }
                let t = |s: f32| if total > 0.0 { s / total } else { 0.0 };
                let (c0, c1) = if gradient {
                    (pack(stroke.color_at(t(along))), pack(stroke.color_at(t(along + len))))
                } else {
                    (color, color)
                };
                self.instances.push(Instance {
                    u: [f, c0, c1, 0],
                    ab: [a[0], a[1], b[0], b[1]],
                    pn: [prev[0], prev[1], next[0], next[1]],
                    rg: [
                        ws[i] / 2.0,
                        ws[(i + 1) % n] / 2.0,
                        stroke.glow.radius,
                        stroke.glow.strength,
                    ],
                    dash: [on, off, phase + along, stroke.feather],
                });
                along += len;
            }
        }
        self.points = pts;
        self.widths = ws;
    }

    /// A filled disc.
    pub fn disc(&mut self, center: [f32; 2], radius: f32, fill: &Fill) {
        self.instances.push(Instance {
            u: [
                DISC | fill.flags(),
                pack(fill.color),
                pack(fill.edge_color.unwrap_or(fill.color)),
                0,
            ],
            ab: [center[0], center[1], 0.0, 0.0],
            pn: [1.0, 0.0, -1.0, 0.0],
            rg: [radius.max(0.0), 0.0, fill.glow.radius, fill.glow.strength],
            dash: [0.0, 0.0, 0.0, fill.feather],
        });
    }

    /// A circle's outline, the stroke centered on it. Its dashes and gradient aren't drawn.
    pub fn ring(&mut self, center: [f32; 2], radius: f32, stroke: &Stroke) {
        self.instances.push(Instance {
            u: [DISC | (stroke.flags() & ADD), pack(stroke.color), pack(stroke.color), 0],
            ab: [center[0], center[1], 0.0, 0.0],
            pn: [1.0, 0.0, -1.0, 0.0],
            rg: [
                radius.max(0.0),
                stroke.width.max(0.0) / 2.0,
                stroke.glow.radius,
                stroke.glow.strength,
            ],
            dash: [0.0, 0.0, 0.0, stroke.feather],
        });
    }

    /// Part of a circle's outline, from angle `start` through `sweep` (radians, clockwise on the screen from
    /// the x axis, as y grows down), with round caps; a gradient runs from its start to its end. A sweep of a
    /// whole turn or more is a [`Fx::ring`].
    pub fn arc(&mut self, center: [f32; 2], radius: f32, start: f32, sweep: f32, stroke: &Stroke) {
        if sweep.abs() >= std::f32::consts::TAU {
            return self.ring(center, radius, stroke);
        }
        let (mut c0, mut c1) = (stroke.color, stroke.end_color.unwrap_or(stroke.color));
        let (mut start, mut sweep) = (start, sweep);
        if sweep < 0.0 {
            (start, sweep) = (start + sweep, -sweep);
            (c0, c1) = (c1, c0);
        }
        let mid = start + sweep / 2.0;
        let half = sweep / 2.0;
        self.instances.push(Instance {
            u: [ARC | (stroke.flags() & ADD), pack(c0), pack(c1), 0],
            ab: [center[0], center[1], 0.0, 0.0],
            pn: [mid.cos(), mid.sin(), half.cos(), half.sin()],
            rg: [
                radius.max(0.0),
                stroke.width.max(0.0) / 2.0,
                stroke.glow.radius,
                stroke.glow.strength,
            ],
            dash: [0.0, 0.0, 0.0, stroke.feather],
        });
    }

    /// A filled slice of a disc, from angle `start` through `sweep` (as [`Fx::arc`]'s). A sweep of a whole
    /// turn or more is a [`Fx::disc`].
    pub fn pie(&mut self, center: [f32; 2], radius: f32, start: f32, sweep: f32, fill: &Fill) {
        if sweep.abs() >= std::f32::consts::TAU {
            return self.disc(center, radius, fill);
        }
        let (mut start, mut sweep) = (start, sweep);
        if sweep < 0.0 {
            (start, sweep) = (start + sweep, -sweep);
        }
        let mid = start + sweep / 2.0;
        let half = sweep / 2.0;
        self.instances.push(Instance {
            u: [
                PIE | fill.flags(),
                pack(fill.color),
                pack(fill.edge_color.unwrap_or(fill.color)),
                0,
            ],
            ab: [center[0], center[1], 0.0, 0.0],
            pn: [mid.cos(), mid.sin(), half.cos(), half.sin()],
            rg: [radius.max(0.0), 0.0, fill.glow.radius, fill.glow.strength],
            dash: [0.0, 0.0, 0.0, fill.feather],
        });
    }

    /// A filled rectangle at `origin` of `size`, its corners rounded by `radius`.
    pub fn rect(&mut self, origin: [f32; 2], size: [f32; 2], radius: f32, fill: &Fill) {
        self.push_rect(
            origin,
            size,
            radius,
            0.0,
            fill.flags(),
            fill.color,
            fill.glow,
            fill.feather,
        );
    }

    /// A rectangle's outline, the stroke centered on its edge, its corners rounded by `radius`. Its dashes and
    /// gradient aren't drawn.
    pub fn rect_stroke(&mut self, origin: [f32; 2], size: [f32; 2], radius: f32, stroke: &Stroke) {
        let half = stroke.width.max(0.0) / 2.0;
        let flags = stroke.flags() & ADD;
        self.push_rect(
            origin,
            size,
            radius,
            half,
            flags,
            stroke.color,
            stroke.glow,
            stroke.feather,
        );
    }

    #[expect(clippy::too_many_arguments, reason = "the two public kinds of rectangle share it")]
    fn push_rect(
        &mut self,
        origin: [f32; 2],
        size: [f32; 2],
        radius: f32,
        half_stroke: f32,
        flags: u32,
        color: Color,
        glow: Glow,
        feather: f32,
    ) {
        let half = [size[0].max(0.0) / 2.0, size[1].max(0.0) / 2.0];
        let radius = radius.clamp(0.0, half[0].min(half[1]));
        self.instances.push(Instance {
            u: [RECT | flags, pack(color), pack(color), 0],
            ab: [origin[0] + half[0], origin[1] + half[1], half[0], half[1]],
            pn: [0.0; 4],
            rg: [radius, half_stroke, glow.radius, glow.strength],
            dash: [0.0, 0.0, 0.0, feather],
        });
    }
}
