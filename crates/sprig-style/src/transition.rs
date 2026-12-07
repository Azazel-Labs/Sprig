//! Transitions: which properties animate when they change, for how long and along what curve, and the values
//! they animate between. A running transition is data the renderer evaluates at the frame's time (see
//! `docs/design.md`, Animation), so what's here is what the shader evaluates too: [`Easing::at`] and
//! [`AnimatedValue::mix`] have twins in `paint.wgsl`.

use std::sync::Arc;

use sprig_dom::NodeId;

use crate::computed::ComputedStyle;
use crate::values::Color;

/// A property Sprig animates without going back through style, layout or paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Animatable {
    /// `color`, which the text of descendants that inherit it follows.
    Color,
    BackgroundColor,
    /// `border-color`, its four sides together.
    BorderColor,
    Opacity,
}

impl Animatable {
    pub const ALL: [Animatable; 4] = [
        Animatable::Color,
        Animatable::BackgroundColor,
        Animatable::BorderColor,
        Animatable::Opacity,
    ];

    /// The property `name` (lowercase) animates, if Sprig animates it. A side's border color animates all four.
    pub fn from_name(name: &str) -> Option<Animatable> {
        Some(match name {
            "color" => Animatable::Color,
            "background-color" => Animatable::BackgroundColor,
            "border-color"
            | "border-top-color"
            | "border-right-color"
            | "border-bottom-color"
            | "border-left-color" => Animatable::BorderColor,
            "opacity" => Animatable::Opacity,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Animatable::Color => "color",
            Animatable::BackgroundColor => "background-color",
            Animatable::BorderColor => "border-color",
            Animatable::Opacity => "opacity",
        }
    }
}

/// One entry of `transition-property`.
#[derive(Clone, Debug, PartialEq)]
pub enum TransitionProperty {
    /// `all`: every property Sprig animates.
    All,
    One(Animatable),
    /// A property Sprig doesn't animate: it changes at once. Its declaration is reported.
    Other(Arc<str>),
}

/// An easing function: how far along a transition is, from how far through its duration it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    /// `cubic-bezier(x1, y1, x2, y2)`; `linear` and the named curves are ones too.
    CubicBezier([f32; 4]),
    /// `steps(count, position)`.
    Steps(u32, StepPosition),
}

/// Where `steps()` jumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepPosition {
    /// `jump-start` (`start`): at the start of each step.
    Start,
    /// `jump-end` (`end`): at the end of each step.
    End,
    /// `jump-none`: at neither end of the whole.
    None,
    /// `jump-both`: at both ends.
    Both,
}

impl Easing {
    pub const LINEAR: Easing = Easing::CubicBezier([0.0, 0.0, 1.0, 1.0]);
    pub const EASE: Easing = Easing::CubicBezier([0.25, 0.1, 0.25, 1.0]);
    pub const EASE_IN: Easing = Easing::CubicBezier([0.42, 0.0, 1.0, 1.0]);
    pub const EASE_OUT: Easing = Easing::CubicBezier([0.0, 0.0, 0.58, 1.0]);
    pub const EASE_IN_OUT: Easing = Easing::CubicBezier([0.42, 0.0, 0.58, 1.0]);

    /// The named easing `name` (lowercase), if it's one.
    pub fn named(name: &str) -> Option<Easing> {
        Some(match name {
            "linear" => Easing::LINEAR,
            "ease" => Easing::EASE,
            "ease-in" => Easing::EASE_IN,
            "ease-out" => Easing::EASE_OUT,
            "ease-in-out" => Easing::EASE_IN_OUT,
            "step-start" => Easing::Steps(1, StepPosition::Start),
            "step-end" => Easing::Steps(1, StepPosition::End),
            _ => return None,
        })
    }

    /// How far along at `t` of the way through, `t` clamped to 0 to 1 (a transition holds its ends). As
    /// `ease` in paint.wgsl: a curve is solved for `t` by bisection, a fixed number of halvings, so the two
    /// agree to within rounding.
    pub fn at(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        match *self {
            Easing::CubicBezier([x1, y1, x2, y2]) => {
                // The ends are exact, whatever the curve.
                if (x1 == y1 && x2 == y2) || t == 0.0 || t == 1.0 {
                    return t;
                }
                let bezier = |a: f32, b: f32, s: f32| {
                    let r = 1.0 - s;
                    3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
                };
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..BISECTIONS {
                    let mid = 0.5 * (lo + hi);
                    if bezier(x1, x2, mid) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                bezier(y1, y2, 0.5 * (lo + hi))
            }
            Easing::Steps(count, position) => {
                let n = count.max(1) as f32;
                let mut step = (t * n).floor();
                if matches!(position, StepPosition::Start | StepPosition::Both) {
                    step += 1.0;
                }
                let jumps = match position {
                    StepPosition::Start | StepPosition::End => n,
                    StepPosition::None => (n - 1.0).max(1.0),
                    StepPosition::Both => n + 1.0,
                };
                step.min(jumps) / jumps
            }
        }
    }
}

/// How many halvings [`Easing::at`] solves a curve with: past a millionth of the way through.
pub const BISECTIONS: u32 = 20;

/// `transition-property`, `-duration`, `-delay` and `-timing-function`: each a list, the others' repeated to
/// as long as the properties' (as CSS has it).
#[derive(Clone, Debug, PartialEq)]
pub struct Transitions {
    /// Empty for `none`.
    pub property: Arc<[TransitionProperty]>,
    /// Seconds, none negative.
    pub duration: Arc<[f32]>,
    /// Seconds; negative starts partway.
    pub delay: Arc<[f32]>,
    pub easing: Arc<[Easing]>,
}

/// How one property transitions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Seconds.
    pub duration: f32,
    /// Seconds from the change to the start; negative starts partway.
    pub delay: f32,
    pub easing: Easing,
}

impl Transitions {
    /// The initial value, `all 0s ease 0s`: nothing transitions.
    pub fn initial() -> Transitions {
        Transitions {
            property: Arc::from([TransitionProperty::All]),
            duration: Arc::from([0.0]),
            delay: Arc::from([0.0]),
            easing: Arc::from([Easing::EASE]),
        }
    }

    /// How `p` transitions, if it does: the last entry that names it (or `all`), when its duration and delay
    /// add up to more than nothing.
    pub fn of(&self, p: Animatable) -> Option<Timing> {
        let i = self.property.iter().rposition(|q| match q {
            TransitionProperty::All => true,
            TransitionProperty::One(a) => *a == p,
            TransitionProperty::Other(_) => false,
        })?;
        let at = |n: usize| i % n.max(1);
        let duration = self.duration.get(at(self.duration.len())).copied().unwrap_or(0.0);
        let delay = self.delay.get(at(self.delay.len())).copied().unwrap_or(0.0);
        let easing = self.easing.get(at(self.easing.len())).copied().unwrap_or(Easing::EASE);
        (duration.max(0.0) + delay > 0.0).then_some(Timing {
            duration: duration.max(0.0),
            delay,
            easing,
        })
    }
}

/// An animatable property's value, as a transition animates it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnimatedValue {
    /// A color; a border's per side (top, right, bottom, left), anything else's in all four.
    Colors([Color; 4]),
    Opacity(f32),
}

impl AnimatedValue {
    /// The value `e` of the way from `self` to `to` (`e` may pass 0 or 1, as an overshooting curve does). Colors
    /// mix premultiplied, as CSS mixes them, and as paint.wgsl's `track_color` does. Values of different kinds
    /// don't mix: `to` is taken.
    pub fn mix(self, to: AnimatedValue, e: f32) -> AnimatedValue {
        match (self, to) {
            (AnimatedValue::Colors(a), AnimatedValue::Colors(b)) => {
                AnimatedValue::Colors(std::array::from_fn(|k| mix_color(a[k], b[k], e)))
            }
            (AnimatedValue::Opacity(a), AnimatedValue::Opacity(b)) => {
                AnimatedValue::Opacity((a + (b - a) * e).clamp(0.0, 1.0))
            }
            _ => to,
        }
    }
}

/// `a` to `b`, `e` of the way, premultiplied, each channel kept within 0 to 1.
pub fn mix_color(a: Color, b: Color, e: f32) -> Color {
    let (pa, pb) = (
        [a.r * a.a, a.g * a.a, a.b * a.a, a.a],
        [b.r * b.a, b.g * b.a, b.b * b.a, b.a],
    );
    let m: [f32; 4] = std::array::from_fn(|k| (pa[k] + (pb[k] - pa[k]) * e).clamp(0.0, 1.0));
    if m[3] <= 0.0 {
        return Color::TRANSPARENT;
    }
    Color::rgba(
        (m[0] / m[3]).min(1.0),
        (m[1] / m[3]).min(1.0),
        (m[2] / m[3]).min(1.0),
        m[3],
    )
}

/// A running transition of one property of one element: what the renderers evaluate at the frame's time, so
/// it animates without style, layout or paint running again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub node: NodeId,
    pub property: Animatable,
    pub from: AnimatedValue,
    pub to: AnimatedValue,
    /// The time it starts at (its delay after the change), in seconds of the document's clock.
    pub start: f64,
    /// Seconds.
    pub duration: f32,
    pub easing: Easing,
}

impl Track {
    /// How far along it is at `time`: `from` before it starts, `to` once it's over, and between, its easing of
    /// how far through it is. As paint.wgsl `track_at`.
    pub fn progress(&self, time: f64) -> f32 {
        if time < self.start {
            return 0.0;
        }
        let t = if self.duration > 0.0 {
            ((time - self.start) / f64::from(self.duration)) as f32
        } else {
            1.0
        };
        self.easing.at(t)
    }

    /// Its value at `time`.
    pub fn at(&self, time: f64) -> AnimatedValue {
        self.from.mix(self.to, self.progress(time))
    }

    /// When it's over.
    pub fn end(&self) -> f64 {
        self.start + f64::from(self.duration)
    }
}

/// The values of an element's animatable properties, as [`AnimatedValue`]s of them: what a transition starts
/// from when they change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimatedValues {
    pub color: Color,
    pub background_color: Color,
    pub border_color: [Color; 4],
    pub opacity: f32,
}

impl AnimatedValues {
    /// `style`'s, `currentColor` resolved.
    pub fn of(style: &ComputedStyle) -> AnimatedValues {
        AnimatedValues {
            color: style.color,
            background_color: style.background_color.resolve(style.color),
            border_color: style.border_color.map(|c| c.resolve(style.color)),
            opacity: style.opacity,
        }
    }

    /// Property `p`'s value.
    pub fn get(&self, p: Animatable) -> AnimatedValue {
        match p {
            Animatable::Color => AnimatedValue::Colors([self.color; 4]),
            Animatable::BackgroundColor => AnimatedValue::Colors([self.background_color; 4]),
            Animatable::BorderColor => AnimatedValue::Colors(self.border_color),
            Animatable::Opacity => AnimatedValue::Opacity(self.opacity),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings() {
        for e in [
            Easing::LINEAR,
            Easing::EASE,
            Easing::EASE_IN,
            Easing::EASE_OUT,
            Easing::EASE_IN_OUT,
        ] {
            assert_eq!((e.at(-1.0), e.at(0.0)), (0.0, 0.0), "{e:?}");
            assert!(
                (e.at(1.0) - 1.0).abs() < 1e-5 && (e.at(2.0) - 1.0).abs() < 1e-5,
                "{e:?}"
            );
        }
        assert_eq!(Easing::LINEAR.at(0.25), 0.25);
        // ease-in-out is symmetric; ease is ahead of linear by the middle.
        let m = Easing::EASE_IN_OUT;
        assert!((m.at(0.3) + m.at(0.7) - 1.0).abs() < 1e-4);
        assert!((m.at(0.5) - 0.5).abs() < 1e-4);
        assert!((Easing::EASE.at(0.5) - 0.8024).abs() < 1e-3, "{}", Easing::EASE.at(0.5));
        // An overshooting curve passes 1.
        assert!(Easing::CubicBezier([0.3, 1.6, 0.6, 1.0]).at(0.6) > 1.0);
        let steps = |n, p, t| Easing::Steps(n, p).at(t);
        assert_eq!(
            [0.0, 0.24, 0.25, 0.99, 1.0].map(|t| steps(4, StepPosition::End, t)),
            [0.0, 0.0, 0.25, 0.75, 1.0]
        );
        assert_eq!(
            [0.0, 0.24, 0.99, 1.0].map(|t| steps(4, StepPosition::Start, t)),
            [0.25, 0.25, 1.0, 1.0]
        );
        assert_eq!(
            [0.0, 0.5, 1.0].map(|t| steps(3, StepPosition::None, t)),
            [0.0, 0.5, 1.0]
        );
        assert_eq!(
            [0.0, 0.5, 1.0].map(|t| steps(2, StepPosition::Both, t)),
            [1.0 / 3.0, 2.0 / 3.0, 1.0]
        );
    }

    #[test]
    fn colors_mix_premultiplied() {
        let red = Color::rgba(1.0, 0.0, 0.0, 1.0);
        // From transparent, the color doesn't pass through black: it fades in as itself.
        let half = mix_color(Color::TRANSPARENT, red, 0.5);
        assert_eq!((half.r, half.g, half.a), (1.0, 0.0, 0.5));
        let mid = mix_color(red, Color::rgba(0.0, 0.0, 1.0, 1.0), 0.25);
        assert_eq!((mid.r, mid.b, mid.a), (0.75, 0.25, 1.0));
        let a = AnimatedValue::Opacity(0.2).mix(AnimatedValue::Opacity(1.0), 0.5);
        assert_eq!(a, AnimatedValue::Opacity(0.6));
    }

    #[test]
    fn the_last_entry_naming_a_property_wins() {
        let t = Transitions {
            property: Arc::from([
                TransitionProperty::All,
                TransitionProperty::Other("width".into()),
                TransitionProperty::One(Animatable::Opacity),
            ]),
            duration: Arc::from([1.0, 2.0]),
            delay: Arc::from([0.0]),
            easing: Arc::from([Easing::LINEAR]),
        };
        assert_eq!(t.of(Animatable::Opacity).map(|t| t.duration), Some(1.0));
        assert_eq!(t.of(Animatable::Color).map(|t| t.duration), Some(1.0));
        assert_eq!(Transitions::initial().of(Animatable::Color), None);
    }
}
