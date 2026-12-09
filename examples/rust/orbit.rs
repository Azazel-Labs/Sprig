//! Orbit: comets that circle an element on an ellipse around its box, each with a tail that fades behind it.
//!
//! An effect keeps nothing between frames: where each comet is comes from the time alone, so a frame drawn
//! again for the same time is the same. A page turns it on with `effect: orbit` once the app registers it:
//!
//! ```rust,ignore
//! effects.register("orbit", Orbit);
//! ```
//!
//! and sets its inputs with custom properties, `--orbit-color: gold; --orbit-comets: 3`, which cascade and
//! transition like any other property.

use std::f32::consts::TAU;

use sprig::fx::effect::{Effect, Frame, Inputs, Param};
use sprig::fx::{Fill, Fx, Stroke};
use sprig::style::values::Color;

/// How many points each tail is drawn with: enough that it curves smoothly.
const TAIL_POINTS: usize = 24;

pub struct Orbit;

impl Effect for Orbit {
    /// The inputs, read from `--orbit-color`, `--orbit-comets` and the rest, with their defaults.
    fn params(&self) -> Vec<Param> {
        vec![
            Param::color("color", Color::rgba(0.55, 0.85, 1.0, 1.0)),
            Param::number("comets", 2.0),
            // Turns per second; negative goes the other way.
            Param::number("speed", 0.35),
            // How far outside the box the ellipse runs.
            Param::length("gap", 14.0),
            // The comet's head, and how much of a turn its tail covers.
            Param::length("size", 3.5),
            Param::number("tail", 0.22),
            // How bright the path the comets follow is drawn, 0 to hide it.
            Param::number("track", 0.18),
        ]
    }

    /// How far past the border box it draws: the gap, the head and its glow.
    fn reach(&self, inputs: &Inputs<'_>) -> f32 {
        inputs.number("gap").max(0.0) + 4.0 * inputs.number("size").max(0.0)
    }

    fn paint(&self, fx: &mut Fx, frame: &Frame<'_>) {
        let i = &frame.inputs;
        let color = i.color("color");
        let comets = i.number("comets").clamp(0.0, 16.0) as u32;
        let speed = i.number("speed");
        let gap = i.number("gap").max(0.0);
        let size = i.number("size").max(0.0);
        let tail = i.number("tail").clamp(0.0, 1.0);
        let track = i.number("track").clamp(0.0, 1.0);

        // The ellipse: centered on the box, its radii half the box plus the gap.
        let r = frame.shape.rect;
        let center = [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let radii = [r.w / 2.0 + gap, r.h / 2.0 + gap];
        let at = |turn: f32| {
            let a = turn * TAU;
            [center[0] + radii[0] * a.cos(), center[1] + radii[1] * a.sin()]
        };

        if track > 0.0 {
            let path: Vec<[f32; 2]> = (0..64).map(|k| at(k as f32 / 64.0)).collect();
            fx.polyline(&path, true, &Stroke::new(1.0, color.with_alpha(color.a * track)));
        }

        // Each element starts its comets somewhere of its own, from its seed.
        let start = (frame.seed % 1000) as f32 / 1000.0;
        let now = (frame.time as f32 * speed + start).rem_euclid(1.0);
        for c in 0..comets {
            let head = now + c as f32 / comets as f32;
            // The tail runs back from the head, thinning and fading; `gradient` blends along the line.
            let back = if speed < 0.0 { -tail } else { tail };
            let points: Vec<[f32; 2]> = (0..TAIL_POINTS)
                .map(|k| at(head - back * k as f32 / (TAIL_POINTS - 1) as f32))
                .collect();
            let widths: Vec<f32> = (0..TAIL_POINTS)
                .map(|k| size * 1.4 * (1.0 - k as f32 / TAIL_POINTS as f32))
                .collect();
            let stroke = Stroke::new(size, color)
                .gradient(color.with_alpha(0.0))
                .glow(size * 2.0, 0.5)
                .add();
            fx.polyline_widths(&points, &widths, false, &stroke);
            // The head: a hot white core in a glow of the comet's color.
            fx.disc(
                at(head),
                size,
                &Fill::new(Color::WHITE).gradient(color).glow(size * 3.0, 0.8).add(),
            );
        }
    }
}
