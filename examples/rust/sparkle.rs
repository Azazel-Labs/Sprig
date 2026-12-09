//! Sparkle: four-pointed stars that twinkle in and out over an element, a few at a time.
//!
//! Like every effect it keeps nothing between frames. Time is cut into slots; in each slot every star has a
//! place and a size picked by hashing its number, the slot and the element's seed, and it grows and shrinks over
//! the slot. Draw the same time again and you get the same stars. A page turns it on with `effect: sparkle`
//! and sets `--sparkle-color`, `--sparkle-stars` and the rest.

use std::f32::consts::PI;

use sprig::fx::effect::{Effect, Frame, Inputs, Param};
use sprig::fx::{Fill, Fx, Stroke};
use sprig::style::values::Color;

pub struct Sparkle;

impl Effect for Sparkle {
    fn params(&self) -> Vec<Param> {
        vec![
            Param::color("color", Color::rgba(1.0, 0.86, 0.45, 1.0)),
            Param::number("stars", 6.0),
            // Twinkles per star per second.
            Param::number("rate", 0.8),
            // The longest a star's points reach.
            Param::length("size", 9.0),
            // How far outside the box stars may land.
            Param::length("spill", 6.0),
        ]
    }

    fn reach(&self, inputs: &Inputs<'_>) -> f32 {
        inputs.number("spill").max(0.0) + 2.0 * inputs.number("size").max(0.0)
    }

    fn paint(&self, fx: &mut Fx, frame: &Frame<'_>) {
        let i = &frame.inputs;
        let color = i.color("color");
        let stars = i.number("stars").clamp(0.0, 64.0) as u32;
        let rate = i.number("rate").max(0.01) as f64;
        let size = i.number("size").max(0.0);
        let spill = i.number("spill").max(0.0);
        let r = frame.shape.rect;

        for n in 0..stars {
            // Each star runs on a clock of its own, offset so they don't all twinkle together.
            let t = frame.time * rate + rand(frame.seed, n * 7) as f64;
            let slot = t.floor() as u32;
            let life = t.fract() as f32;
            let key = n.wrapping_mul(0x1000).wrapping_add(slot);
            // Where and how big, picked anew each slot.
            let x = r.x - spill + rand(frame.seed, key * 3) * (r.w + 2.0 * spill);
            let y = r.y - spill + rand(frame.seed, key * 3 + 1) * (r.h + 2.0 * spill);
            let scale = 0.5 + 0.5 * rand(frame.seed, key * 3 + 2);
            // Up and back down over its life: 0, then 1 halfway, then 0.
            let grow = (life * PI).sin();
            star(fx, [x, y], size * scale * grow, color.with_alpha(color.a * grow));
        }
    }
}

/// A four-pointed star: two crossing lines thinning to points, a glow, and a small bright center.
fn star(fx: &mut Fx, at: [f32; 2], size: f32, color: Color) {
    if size <= 0.2 {
        return;
    }
    let [x, y] = at;
    let thick = (size * 0.22).max(0.8);
    let glow = Stroke::new(thick, color).glow(size * 0.8, 0.6).add();
    fx.polyline_widths(
        &[[x - size, y], [x, y], [x + size, y]],
        &[0.0, thick, 0.0],
        false,
        &glow,
    );
    fx.polyline_widths(
        &[[x, y - size], [x, y], [x, y + size]],
        &[0.0, thick, 0.0],
        false,
        &glow,
    );
    fx.disc(
        at,
        thick * 0.9,
        &Fill::new(Color::WHITE.with_alpha(color.a)).glow(size * 0.5, 0.7).add(),
    );
}

/// A number in [0, 1) from `seed` and `n`: the same two always give the same number.
fn rand(seed: u32, n: u32) -> f32 {
    let mut x = seed ^ n.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}
