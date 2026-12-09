//! Lightning, built from [`Fx`] polylines: a [`bolt`] between two points, and the [`crackle`] of arcs that
//! jump along an element's outline and strike out from it.
//!
//! Nothing is kept between frames. A bolt's shape is a function of its seed; the crackle's bolts are picked by
//! the time, each living for a short slot of it and flickering out, re-rolled in the next. Draw a frame for a
//! time and you get the same lightning whenever you draw it.
//!
//! [`Lightning`] is the crackle as an [`Effect`] a page names in CSS, once the app registers it.

use sprig_layout::RRect;
use sprig_style::values::Color;

use crate::effect::{Effect, Frame, Inputs, Param};
use crate::{Fill, Fx, Stroke};

/// How a bolt looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bolt {
    /// Its width at the thickest, in the middle; it thins toward its ends.
    pub width: f32,
    /// The color of its glow and outer edge.
    pub color: Color,
    /// The color of its hot core.
    pub core: Color,
    /// How far its glow reaches past its edge.
    pub glow: f32,
    /// How jagged it is: how far each midpoint moves off the line, as a share of the piece it splits.
    pub jag: f32,
    /// How many times it's split in half: 2 to the power of this many segments.
    pub detail: u32,
    /// The chance that a piece sprouts a fork, at the coarser splits.
    pub fork: f32,
    /// How bright it is, 0 to 1: a flickering bolt fades with this.
    pub brightness: f32,
}

impl Default for Bolt {
    fn default() -> Bolt {
        Bolt {
            width: 3.0,
            color: Color::rgba(0.3, 0.55, 1.0, 1.0),
            core: Color::rgba(0.92, 0.96, 1.0, 1.0),
            glow: 10.0,
            jag: 0.32,
            detail: 5,
            fork: 0.3,
            brightness: 1.0,
        }
    }
}

/// A number from `seed` and `n`, spread over all of `u32`: the same two give the same number.
pub(crate) fn hash(seed: u32, n: u32) -> u32 {
    // lowbias32, by Chris Wellons.
    let mut x = seed ^ n.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// A number in [0, 1) from `seed` and `n`.
fn rand(seed: u32, n: u32) -> f32 {
    (hash(seed, n) >> 8) as f32 / (1u32 << 24) as f32
}

/// A number in [-1, 1) from `seed` and `n`.
fn signed(seed: u32, n: u32) -> f32 {
    rand(seed, n) * 2.0 - 1.0
}

/// The buffers lightning is built in, kept in the [`Fx`] from frame to frame: a frame like the one before
/// allocates nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scratch {
    points: Vec<[f32; 2]>,
    next: Vec<[f32; 2]>,
    forks: Vec<([f32; 2], [f32; 2])>,
    widths: Vec<f32>,
    core: Vec<f32>,
}

#[cfg(test)]
impl Scratch {
    pub(crate) fn capacities(&self) -> [usize; 5] {
        [
            self.points.capacity(),
            self.next.capacity(),
            self.forks.capacity(),
            self.widths.capacity(),
            self.core.capacity(),
        ]
    }
}

/// A bolt from `from` to `to`, its shape picked by `seed`.
pub fn bolt(fx: &mut Fx, from: [f32; 2], to: [f32; 2], seed: u32, style: &Bolt) {
    let mut s = std::mem::take(&mut fx.scratch);
    bolt_in(fx, &mut s, from, to, seed, style);
    fx.scratch = s;
}

fn bolt_in(fx: &mut Fx, s: &mut Scratch, from: [f32; 2], to: [f32; 2], seed: u32, style: &Bolt) {
    s.points.clear();
    s.points.extend([from, to]);
    s.forks.clear();
    split(&mut s.points, &mut s.next, seed, style, Some(&mut s.forks));
    draw(fx, s, style.width, style);
    for i in 0..s.forks.len() {
        let (start, end) = s.forks[i];
        s.points.clear();
        s.points.extend([start, end]);
        let fork_style = Bolt {
            jag: style.jag,
            detail: style.detail.saturating_sub(1),
            brightness: style.brightness * 0.7,
            ..*style
        };
        split(
            &mut s.points,
            &mut s.next,
            hash(seed, 1000 + i as u32),
            &fork_style,
            None,
        );
        draw(fx, s, style.width * 0.55, &fork_style);
    }
}

/// Splits each piece of `points` in half `style.detail` times, moving each midpoint off its piece; forks
/// sprouted at the coarser splits go in `forks`, from where they sprout to where they end. `next` is where
/// each split is built.
fn split(
    points: &mut Vec<[f32; 2]>,
    next: &mut Vec<[f32; 2]>,
    seed: u32,
    style: &Bolt,
    mut forks: Option<&mut Vec<([f32; 2], [f32; 2])>>,
) {
    let mut n = 0u32;
    for level in 0..style.detail {
        next.clear();
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let off = signed(seed, n) * style.jag;
            let along = signed(seed, n + 1) * 0.15;
            n += 2;
            let mid = [
                a[0] + dx * (0.5 + along) - dy * off,
                a[1] + dy * (0.5 + along) + dx * off,
            ];
            next.push(a);
            next.push(mid);
            if let Some(forks) = forks.as_deref_mut()
                && level < 2
                && rand(seed, n) < style.fork
            {
                // A fork carries on roughly the way the bolt was going, turned aside, shorter.
                let turn = signed(seed, n + 1) * 0.8;
                let (c, s) = (turn.cos(), turn.sin());
                let reach = 0.7;
                let end = [mid[0] + (dx * c - dy * s) * reach, mid[1] + (dx * s + dy * c) * reach];
                forks.push((mid, end));
            }
            n += 2;
        }
        next.push(*points.last().unwrap_or(&[0.0; 2]));
        std::mem::swap(points, next);
    }
}

/// A bolt's points (`s.points`) drawn: a glowing outer stroke and a hot core, both light, thinning toward the
/// ends.
fn draw(fx: &mut Fx, s: &mut Scratch, width: f32, style: &Bolt) {
    let points = &s.points;
    let n = points.len();
    if n < 2 || style.brightness <= 0.0 {
        return;
    }
    let taper = |i: usize| {
        let t = i as f32 / (n - 1) as f32;
        0.3 + 0.7 * (std::f32::consts::PI * t).sin()
    };
    s.widths.clear();
    s.widths.extend((0..n).map(|i| width * taper(i)));
    let widths = &s.widths;
    let fade = |c: Color| Color::rgba(c.r, c.g, c.b, c.a * style.brightness.clamp(0.0, 1.0));
    // A wide faint halo, the bolt's glowing body, and a hot core: all light, so they brighten what's under them.
    let halo = Color::rgba(style.color.r, style.color.g, style.color.b, style.color.a * 0.25);
    fx.polyline_widths(
        points,
        widths,
        false,
        &Stroke::new(width, fade(halo)).glow(style.glow * 2.5, 0.9).add(),
    );
    fx.polyline_widths(
        points,
        widths,
        false,
        &Stroke::new(width, fade(style.color)).glow(style.glow, 0.9).add(),
    );
    s.core.clear();
    s.core.extend(widths.iter().map(|w| w * 0.4));
    fx.polyline_widths(
        points,
        &s.core,
        false,
        &Stroke::new(width * 0.4, fade(style.core)).add(),
    );
}

/// Lightning around an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crackle {
    /// How many arcs crawl along the outline at once.
    pub arcs: u32,
    /// How many bolts strike out from the outline at once.
    pub strikes: u32,
    /// How many times a second each is re-rolled.
    pub rate: f32,
    /// How far the arcs bow out from the outline, and strikes reach.
    pub reach: f32,
    /// The longest an arc runs along the outline, as a share of all of it.
    pub span: f32,
    /// How brightly the outline itself glows, charged, flickering with the arcs: 0 for not at all.
    pub aura: f32,
    pub bolt: Bolt,
}

impl Default for Crackle {
    fn default() -> Crackle {
        Crackle {
            arcs: 4,
            strikes: 2,
            rate: 9.0,
            reach: 16.0,
            span: 0.22,
            aura: 0.6,
            bolt: Bolt {
                width: 2.6,
                glow: 10.0,
                detail: 4,
                jag: 0.28,
                fork: 0.25,
                ..Bolt::default()
            },
        }
    }
}

/// A piece of a rounded rectangle's outline: its length, its corner's center, starting angle and radius if it's
/// a corner, and where an edge starts and which way it runs.
type Piece = (f32, Option<([f32; 2], f32, f32)>, [f32; 2], [f32; 2]);

/// A point on a rounded rectangle's outline and the way out of it there, `s` of the way around (wrapping),
/// clockwise from the top edge's left end.
pub fn outline_point(shape: &RRect, s: f32) -> ([f32; 2], [f32; 2]) {
    let r = shape.rect;
    let max_r = r.w.min(r.h) / 2.0;
    let [tl, tr, br, bl] = shape.radii.map(|x| x.clamp(0.0, max_r));
    let quarter = std::f32::consts::FRAC_PI_2;
    // The outline's pieces in order: an edge's length, or a corner's (with its center and starting angle).
    let pieces: [Piece; 8] = [
        (r.w - tl - tr, None, [r.x + tl, r.y], [1.0, 0.0]),
        (
            tr * quarter,
            Some(([r.x + r.w - tr, r.y + tr], -quarter, tr)),
            [0.0; 2],
            [0.0; 2],
        ),
        (r.h - tr - br, None, [r.x + r.w, r.y + tr], [0.0, 1.0]),
        (
            br * quarter,
            Some(([r.x + r.w - br, r.y + r.h - br], 0.0, br)),
            [0.0; 2],
            [0.0; 2],
        ),
        (r.w - br - bl, None, [r.x + r.w - br, r.y + r.h], [-1.0, 0.0]),
        (
            bl * quarter,
            Some(([r.x + bl, r.y + r.h - bl], quarter, bl)),
            [0.0; 2],
            [0.0; 2],
        ),
        (r.h - bl - tl, None, [r.x, r.y + r.h - bl], [0.0, -1.0]),
        (
            tl * quarter,
            Some(([r.x + tl, r.y + tl], 2.0 * quarter, tl)),
            [0.0; 2],
            [0.0; 2],
        ),
    ];
    let total: f32 = pieces.iter().map(|p| p.0.max(0.0)).sum();
    if total <= 0.0 {
        return ([r.x, r.y], [0.0, -1.0]);
    }
    let mut at = (s - s.floor()) * total;
    for (len, corner, start, dir) in pieces {
        let len = len.max(0.0);
        if at <= len || len > 0.0 && at - len < 1e-4 {
            return match corner {
                Some((c, angle0, radius)) => {
                    let a = angle0 + if radius > 0.0 { at / radius } else { 0.0 };
                    let n = [a.cos(), a.sin()];
                    ([c[0] + n[0] * radius, c[1] + n[1] * radius], n)
                }
                // The way out of an edge is its direction turned a quarter counterclockwise on the screen.
                None => ([start[0] + dir[0] * at, start[1] + dir[1] * at], [dir[1], -dir[0]]),
            };
        }
        at -= len;
    }
    ([r.x + tl, r.y], [0.0, -1.0])
}

/// Lightning around `shape` (an element's border box and radii, as the page lays it out) at `time` seconds:
/// arcs that crawl along its outline, bowing out, and bolts that strike out from it, each re-rolled
/// `rate` times a second and flickering out before it is. `seed` tells two elements' lightning apart.
pub fn crackle(fx: &mut Fx, shape: &RRect, time: f64, seed: u32, style: &Crackle) {
    if style.aura > 0.0 {
        // The outline charged: a glow that flickers, quickly and a little, never quite out.
        let t = time as f32;
        let flicker = 0.75 + 0.15 * (t * 23.0).sin() + 0.1 * (t * 37.0 + 1.3).sin();
        let c = style.bolt.color;
        let r = shape.rect;
        let radius = shape.radii.iter().copied().fold(0.0, f32::max);
        let stroke = Stroke::new(1.0, Color::rgba(c.r, c.g, c.b, c.a * style.aura * flicker))
            .glow(style.bolt.glow * 1.2, 0.8)
            .add();
        fx.rect_stroke([r.x, r.y], [r.w, r.h], radius, &stroke);
    }
    let mut buf = std::mem::take(&mut fx.scratch);
    for k in 0..style.arcs + style.strikes {
        // Each bolt keeps its own clock, offset from the others', so they don't all change at once.
        let clock = time * f64::from(style.rate) + f64::from(rand(seed, k * 7919));
        let slot = clock.floor() as u32;
        let life = (clock - clock.floor()) as f32;
        let s = hash(seed, k.wrapping_mul(31).wrapping_add(slot.wrapping_mul(977)));
        // Some slots are dark: lightning flickers.
        if rand(s, 0) < 0.25 {
            continue;
        }
        // Bright as it strikes, holding, then gone.
        let brightness = 1.0 - life * life;
        let bolt_style = Bolt {
            brightness: style.bolt.brightness * brightness,
            ..style.bolt
        };
        let start = rand(s, 1);
        if k < style.arcs {
            // An arc: along the outline from `start`, bowed out from it, jittered.
            let span = (0.25 + 0.75 * rand(s, 2)) * style.span;
            let steps = 8;
            buf.points.clear();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let (p, n) = outline_point(shape, start + span * t);
                let bow = style.reach * (std::f32::consts::PI * t).sin() * (0.4 + 0.6 * rand(s, 3));
                buf.points.push([p[0] + n[0] * bow, p[1] + n[1] * bow]);
            }
            let jitter = Bolt {
                detail: 2,
                fork: 0.0,
                ..bolt_style
            };
            split(&mut buf.points, &mut buf.next, s, &jitter, None);
            draw(fx, &mut buf, bolt_style.width, &bolt_style);
            let (first, last) = (buf.points[0], *buf.points.last().unwrap_or(&buf.points[0]));
            spark(fx, first, &bolt_style, life);
            spark(fx, last, &bolt_style, life);
        } else {
            // A strike: out from the outline, turned aside a little.
            let (p, n) = outline_point(shape, start);
            let turn = signed(s, 4) * 0.6;
            let (c, sn) = (turn.cos(), turn.sin());
            let reach = style.reach * (1.5 + rand(s, 5));
            let end = [
                p[0] + (n[0] * c - n[1] * sn) * reach,
                p[1] + (n[0] * sn + n[1] * c) * reach,
            ];
            bolt_in(fx, &mut buf, p, end, s, &bolt_style);
            spark(fx, p, &bolt_style, life);
        }
    }
    fx.scratch = buf;
}

/// A glowing dot where a bolt touches the outline.
fn spark(fx: &mut Fx, at: [f32; 2], style: &Bolt, life: f32) {
    let c = style.core;
    let a = c.a * style.brightness.clamp(0.0, 1.0);
    let r = style.width * (1.2 - 0.6 * life);
    fx.disc(
        at,
        r,
        &Fill::new(Color::rgba(c.r, c.g, c.b, a))
            .glow(style.glow * 0.8, 0.6)
            .feather(1.0)
            .add(),
    );
}

/// The [`crackle`] as an [`Effect`]: register it, and style an element `effect: lightning`.
///
/// ```
/// use sprig_fx::effect::Effects;
/// use sprig_fx::lightning::Lightning;
///
/// let mut effects = Effects::new();
/// effects.register("lightning", Lightning::default());
/// ```
///
/// Its inputs, read from custom properties named for what it's registered as (`--lightning-color` and so on),
/// default to [`Lightning::style`]'s: `color` and `core` (the bolts' glow and hot center), `arcs` and `strikes`
/// (how many at once), `rate` (re-rolls a second), `reach` (a length), `span`, `aura`, `width` and `glow`
/// (lengths), and `brightness` (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lightning {
    /// What the inputs are where a page doesn't set them.
    pub style: Crackle,
}

impl Effect for Lightning {
    fn params(&self) -> Vec<Param> {
        let s = &self.style;
        vec![
            Param::color("color", s.bolt.color),
            Param::color("core", s.bolt.core),
            Param::number("arcs", s.arcs as f32),
            Param::number("strikes", s.strikes as f32),
            Param::number("rate", s.rate),
            Param::length("reach", s.reach),
            Param::number("span", s.span),
            Param::number("aura", s.aura),
            Param::length("width", s.bolt.width),
            Param::length("glow", s.bolt.glow),
            Param::number("brightness", s.bolt.brightness),
        ]
    }

    fn reach(&self, inputs: &Inputs<'_>) -> f32 {
        // A strike runs out up to 2.5 reaches, and its jags and forks a little past that; then the halo's glow.
        let strike = 2.5 * inputs.number("reach").max(0.0);
        strike * 1.5 + 2.5 * inputs.number("glow").max(0.0) + inputs.number("width").max(0.0)
    }

    fn paint(&self, fx: &mut Fx, frame: &Frame<'_>) {
        let i = &frame.inputs;
        let count = |v: f32| v.clamp(0.0, 64.0) as u32;
        let style = Crackle {
            arcs: count(i.number("arcs")),
            strikes: count(i.number("strikes")),
            rate: i.number("rate").max(0.0),
            reach: i.number("reach").max(0.0),
            span: i.number("span").clamp(0.0, 1.0),
            aura: i.number("aura").max(0.0),
            bolt: Bolt {
                width: i.number("width").max(0.0),
                color: i.color("color"),
                core: i.color("core"),
                glow: i.number("glow").max(0.0),
                brightness: i.number("brightness").clamp(0.0, 1.0),
                ..self.style.bolt
            },
        };
        if style.bolt.brightness > 0.0 {
            crackle(fx, &frame.shape, frame.time, frame.seed, &style);
        }
    }
}
