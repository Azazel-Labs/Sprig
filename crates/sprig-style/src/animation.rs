//! Keyframe animations: `@keyframes` rules and the `animation-*` properties that play them. Like a transition, a
//! running animation is a [`crate::transition::Track`] the renderers evaluate at the frame's time, so it plays
//! without style, layout or paint running again.

use std::sync::Arc;

use crate::computed::ComputedStyle;
use crate::props::{self, Decl};
use crate::sheet::Declaration;
use crate::token::tokenize;
use crate::transition::{Animatable, AnimatedValue, AnimatedValues, Easing, Ops, transform_stops};
use crate::values::{Root, TransformFn};

/// `animation-direction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Normal,
    Reverse,
    /// Forward, then backward, and so on.
    Alternate,
    AlternateReverse,
}

impl Direction {
    pub fn named(name: &str) -> Option<Direction> {
        Some(match name {
            "normal" => Direction::Normal,
            "reverse" => Direction::Reverse,
            "alternate" => Direction::Alternate,
            "alternate-reverse" => Direction::AlternateReverse,
            _ => return None,
        })
    }

    /// Its number, as paint.wgsl reads it.
    pub fn index(self) -> u32 {
        self as u32
    }
}

/// `animation-fill-mode`: whether the animation's values hold before it starts (backwards) and after it ends
/// (forwards).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fill {
    #[default]
    None,
    Forwards,
    Backwards,
    Both,
}

impl Fill {
    pub fn named(name: &str) -> Option<Fill> {
        Some(match name {
            "none" => Fill::None,
            "forwards" => Fill::Forwards,
            "backwards" => Fill::Backwards,
            "both" => Fill::Both,
            _ => return None,
        })
    }

    pub fn backwards(self) -> bool {
        matches!(self, Fill::Backwards | Fill::Both)
    }

    pub fn forwards(self) -> bool {
        matches!(self, Fill::Forwards | Fill::Both)
    }

    /// Its number, as paint.wgsl reads it: bit 0 backwards, bit 1 forwards.
    pub fn bits(self) -> u32 {
        u32::from(self.backwards()) | u32::from(self.forwards()) << 1
    }
}

/// The `animation-*` longhands: each a list, the others' repeated to as long as the names' (as CSS has it).
#[derive(Clone, Debug, PartialEq)]
pub struct Animations {
    /// `None` for a `none` entry (which plays nothing but still takes its place in the lists).
    pub name: Arc<[Option<Arc<str>>]>,
    /// Seconds, none negative.
    pub duration: Arc<[f32]>,
    pub easing: Arc<[Easing]>,
    /// Seconds; negative starts partway.
    pub delay: Arc<[f32]>,
    /// How many times it plays, perhaps a fraction; `f32::INFINITY` for `infinite`.
    pub iterations: Arc<[f32]>,
    pub direction: Arc<[Direction]>,
    pub fill: Arc<[Fill]>,
    /// `animation-play-state: paused`.
    pub paused: Arc<[bool]>,
}

/// How one animation plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Seconds, one iteration.
    pub duration: f32,
    /// Seconds from when it's applied to its start; negative starts partway.
    pub delay: f32,
    /// The easing between keyframes that don't give their own.
    pub easing: Easing,
    pub iterations: f32,
    pub direction: Direction,
    pub fill: Fill,
    pub paused: bool,
}

impl Animations {
    /// The initial value, `none`: nothing plays.
    pub fn initial() -> Animations {
        Animations {
            name: Arc::from([None]),
            duration: Arc::from([0.0]),
            easing: Arc::from([Easing::EASE]),
            delay: Arc::from([0.0]),
            iterations: Arc::from([1.0]),
            direction: Arc::from([Direction::Normal]),
            fill: Arc::from([Fill::None]),
            paused: Arc::from([false]),
        }
    }

    /// Each animation that plays something: its name and timing, in the order of the names (a later one wins
    /// a property both animate).
    pub fn each(&self) -> impl Iterator<Item = (&Arc<str>, Timing)> + '_ {
        self.name.iter().enumerate().filter_map(|(i, name)| {
            let name = name.as_ref()?;
            fn at<T: Copy>(list: &[T], i: usize, or: T) -> T {
                if list.is_empty() { or } else { list[i % list.len()] }
            }
            Some((
                name,
                Timing {
                    duration: at(&self.duration, i, 0.0).max(0.0),
                    delay: at(&self.delay, i, 0.0),
                    easing: at(&self.easing, i, Easing::EASE),
                    iterations: at(&self.iterations, i, 1.0).max(0.0),
                    direction: at(&self.direction, i, Direction::Normal),
                    fill: at(&self.fill, i, Fill::None),
                    paused: at(&self.paused, i, false),
                },
            ))
        })
    }
}

/// A `@keyframes` rule: its keyframes as written, in order, each offset of a selector list on its own.
#[derive(Clone, Debug)]
pub struct Keyframes {
    pub name: Arc<str>,
    pub frames: Vec<Keyframe>,
}

/// One keyframe of a `@keyframes` rule.
#[derive(Clone, Debug)]
pub struct Keyframe {
    /// 0 to 1: `from` is 0, `to` 1.
    pub offset: f32,
    /// What it sets: properties Sprig animates (the others were reported and left out).
    pub declarations: Arc<[Declaration]>,
    /// Its `animation-timing-function`: the easing from it to the next keyframe.
    pub easing: Option<Easing>,
}

/// One keyframe of one property, its value worked out for an element: what a renderer mixes between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// 0 to 1.
    pub offset: f32,
    pub value: AnimatedValue,
    /// The easing from it to the next stop.
    pub easing: Easing,
}

/// A property's keyframes as an element plays them, and how: what a [`crate::transition::Track`] of an
/// animation holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    /// Its `@keyframes` rule's name.
    pub name: Arc<str>,
    /// Seconds from when it's applied (or restarted) to its start.
    pub delay: f32,
    /// In order of offset, from 0 to 1 (missing ends are the element's own value).
    pub stops: Arc<[Stop]>,
    pub iterations: f32,
    pub direction: Direction,
    pub fill: Fill,
    /// While it's paused (`animation-play-state: paused`), how far from its start it's held, in seconds
    /// (negative in its delay).
    pub held: Option<f32>,
    /// For a transform whose keyframes have percentages, the size of the element's border box they're of.
    pub size: Option<(f32, f32)>,
}

/// The most stops one animated property has on the GPU; past it, the stops in between are dropped (reported).
pub const MAX_STOPS: usize = 16;

impl Animation {
    /// How far through its keyframes it is (0 to 1, before easing), `elapsed` seconds after its start with
    /// iterations `duration` long: `None` when it has no effect then (before its start without a backwards fill,
    /// after its end without a forwards one). As paint.wgsl `animation_at`.
    pub fn progress(&self, elapsed: f64, duration: f32) -> Option<f32> {
        if elapsed < 0.0 {
            return self.fill.backwards().then(|| self.directed(0, 0.0));
        }
        let it = if duration > 0.0 {
            elapsed / f64::from(duration)
        } else {
            f64::INFINITY
        };
        let iterations = f64::from(self.iterations);
        if it >= iterations {
            if !self.fill.forwards() {
                return None;
            }
            // Forever, in no time: held at the end of its first.
            if iterations.is_infinite() {
                return Some(self.directed(0, 1.0));
            }
            // Where the last iteration ended: its end, or partway for a fraction.
            let (n, f) = if iterations.fract() == 0.0 && iterations > 0.0 {
                (iterations - 1.0, 1.0)
            } else {
                (iterations.floor(), iterations.fract())
            };
            return Some(self.directed(n as u64, f as f32));
        }
        Some(self.directed(it.floor() as u64, it.fract() as f32))
    }

    /// Iteration `n`'s progress `f` of the way through it, in its direction.
    fn directed(&self, n: u64, f: f32) -> f32 {
        let backward = match self.direction {
            Direction::Normal => false,
            Direction::Reverse => true,
            Direction::Alternate => n % 2 == 1,
            Direction::AlternateReverse => n.is_multiple_of(2),
        };
        if backward { 1.0 - f } else { f }
    }

    /// Its value `p` of the way through its keyframes: between the two stops around `p`, by the first's easing.
    pub fn value_at(&self, p: f32) -> AnimatedValue {
        let stops = &self.stops;
        let k = stops
            .iter()
            .rposition(|s| s.offset <= p)
            .unwrap_or(0)
            .min(stops.len().saturating_sub(2));
        let (a, b) = (stops[k], stops[(k + 1).min(stops.len() - 1)]);
        let span = b.offset - a.offset;
        let t = if span > 0.0 { (p - a.offset) / span } else { 1.0 };
        a.value.mix(b.value, a.easing.at(t))
    }

    /// When it ends, `duration` seconds an iteration: infinity for one that doesn't.
    pub fn length(&self, duration: f32) -> f64 {
        f64::from(duration) * f64::from(self.iterations)
    }
}

/// The keyframes of `property` in `keyframes`, as an element whose style is `style` (its parent's `parent`) plays
/// them: each keyframe that sets the property, its value worked out as the element's style with the keyframe's
/// declarations on it (so `currentColor`, `em` and `var()` are the element's), in order. A missing `0%` or
/// `100%` is the element's own value. `easing` is the animation's, for the keyframes that don't give their own.
/// A transform's percentages are of `size`, the element's border box; with the stops comes whether any was (so
/// they're worked out again when the box changes size). `None` if no keyframe sets the property.
#[allow(clippy::too_many_arguments)]
pub fn stops(
    keyframes: &Keyframes,
    property: Animatable,
    easing: Easing,
    style: &ComputedStyle,
    parent: &ComputedStyle,
    root: Root,
    viewport: (f32, f32),
    size: (f32, f32),
) -> Option<(Arc<[Stop]>, bool)> {
    if property != Animatable::Transform {
        let stops = frames(keyframes, property, easing, style, parent, root, viewport, |s| {
            AnimatedValues::of(s).get(property)
        })?;
        return Some((
            stops
                .into_iter()
                .map(|(offset, value, easing)| Stop { offset, value, easing })
                .collect(),
            false,
        ));
    }
    // A transform's are lined up with each other once they're all known, so each mixes with the next.
    let mut relative = false;
    let lists = frames(keyframes, property, easing, style, parent, root, viewport, |s| {
        relative |= s
            .transform
            .iter()
            .any(|f| matches!(f, TransformFn::Translate(x, y) if x.has_percent() || y.has_percent()));
        Some(Ops::of(&s.transform, size, &s.length_ctx(root, viewport)))
    })?;
    let values = transform_stops(&lists.iter().map(|&(_, ops, _)| ops).collect::<Vec<_>>());
    let stops = lists
        .iter()
        .zip(values)
        .map(|(&(offset, _, easing), v)| Stop {
            offset,
            value: AnimatedValue::Transform(v),
            easing,
        })
        .collect();
    Some((stops, relative))
}

/// [`stops`]' work, with each style's value of the property from `value`: each stop's offset, value and easing.
#[allow(clippy::too_many_arguments)]
fn frames<V: Copy>(
    keyframes: &Keyframes,
    property: Animatable,
    easing: Easing,
    style: &ComputedStyle,
    parent: &ComputedStyle,
    root: Root,
    viewport: (f32, f32),
    mut value: impl FnMut(&ComputedStyle) -> Option<V>,
) -> Option<Vec<(f32, V, Easing)>> {
    let own = value(style)?;
    let mut stops: Vec<(f32, V, Easing)> = Vec::new();
    for frame in &keyframes.frames {
        let mut set = frame
            .declarations
            .iter()
            .filter(|d| Animatable::of_decl(&d.decl) == Some(property))
            .peekable();
        if set.peek().is_none() {
            continue;
        }
        let mut s = style.clone();
        for d in set {
            match &d.decl {
                Decl::Pending { name, value } => {
                    let Some(text) = crate::cascade::substitute(value, style, 0) else {
                        continue;
                    };
                    let Ok(decls) = props::parse(name, &tokenize(&text)) else {
                        continue;
                    };
                    for d in &decls {
                        props::apply(&mut s, d, parent, root, viewport);
                    }
                }
                d => props::apply(&mut s, d, parent, root, viewport),
            }
        }
        stops.push((frame.offset, value(&s)?, frame.easing.unwrap_or(easing)));
    }
    if stops.is_empty() {
        return None;
    }
    // In order, a later keyframe at the same offset winning.
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops.reverse();
    stops.dedup_by(|later, earlier| later.0 == earlier.0);
    stops.reverse();
    if stops[0].0 > 0.0 {
        stops.insert(0, (0.0, own, easing));
    }
    if stops[stops.len() - 1].0 < 1.0 {
        stops.push((1.0, own, easing));
    }
    // Past what the GPU holds, the ones in between go.
    if stops.len() > MAX_STOPS {
        let last = stops[stops.len() - 1];
        stops.truncate(MAX_STOPS - 1);
        stops.push(last);
    }
    Some(stops)
}

/// The properties a `@keyframes` rule sets, each once.
pub fn properties(keyframes: &Keyframes) -> impl Iterator<Item = Animatable> + '_ {
    Animatable::ALL.into_iter().filter(|p| {
        keyframes
            .frames
            .iter()
            .any(|f| f.declarations.iter().any(|d| Animatable::of_decl(&d.decl) == Some(*p)))
    })
}

/// The `@keyframes` rule called `name` in `sheets`: the last one, a page's winning over the user agent's.
pub fn find<'a>(sheets: &'a [crate::StyleSheet], name: &str) -> Option<&'a Keyframes> {
    let mut found = None;
    for sheet in sheets {
        for k in &sheet.keyframes {
            if &*k.name == name && found.is_none_or(|(o, _)| sheet.origin >= o) {
                found = Some((sheet.origin, k));
            }
        }
    }
    found.map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::{Origin, parse_sheet};
    use crate::transition::StepPosition;
    use crate::values::Color;
    use sprig_dom::{Atoms, Diagnostic, SourceId};

    fn sheet(css: &str) -> (crate::StyleSheet, Vec<Diagnostic>) {
        let mut diags = Vec::new();
        let s = parse_sheet(css, SourceId(0), 0, Origin::Author, &mut Atoms::default(), &mut diags);
        (s, diags)
    }

    fn decls(css: &str) -> Vec<Decl> {
        let (name, value) = css.split_once(':').unwrap();
        props::parse(name.trim(), &tokenize(value.trim())).unwrap()
    }

    #[test]
    fn keyframes_parse() {
        let (s, diags) = sheet(
            "@keyframes pulse { from { opacity: 0 } 50%, 75% { opacity: 1; animation-timing-function: step-end; \
             width: 10px } to { opacity: .5 } } p { color: red }",
        );
        assert_eq!(s.rules.len(), 1);
        let k = &s.keyframes[0];
        assert_eq!(&*k.name, "pulse");
        let offsets: Vec<f32> = k.frames.iter().map(|f| f.offset).collect();
        assert_eq!(offsets, [0.0, 0.5, 0.75, 1.0]);
        assert_eq!(k.frames[1].easing, Some(Easing::Steps(1, StepPosition::End)));
        assert_eq!(k.frames[1].declarations.len(), 1, "width is left out");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].code, "not-animated");
        assert!(diags[0].message.contains("`width`"), "{}", diags[0].message);
        let (_, diags) = sheet("@keyframes { to { opacity: 0 } } @keyframes x { 120% { opacity: 0 } }");
        let codes: Vec<&str> = diags.iter().map(|d| d.code).collect();
        assert_eq!(codes, ["expected-keyframes-name", "bad-keyframe-selector"]);
    }

    #[test]
    fn animation_properties_parse() {
        let a = decls("animation: 2s ease-in 1s infinite alternate both spin, fade .5s");
        let mut s = ComputedStyle::default();
        for d in &a {
            props::apply(&mut s, d, &ComputedStyle::default(), Root::default(), (800.0, 600.0));
        }
        let anims = s.animations.unwrap();
        let each: Vec<_> = anims.each().map(|(n, t)| (n.to_string(), t)).collect();
        assert_eq!(each.len(), 2);
        assert_eq!(each[0].0, "spin");
        assert_eq!(
            each[0].1,
            Timing {
                duration: 2.0,
                delay: 1.0,
                easing: Easing::EASE_IN,
                iterations: f32::INFINITY,
                direction: Direction::Alternate,
                fill: Fill::Both,
                paused: false,
            }
        );
        assert_eq!(
            (each[1].0.as_str(), each[1].1.duration, each[1].1.iterations),
            ("fade", 0.5, 1.0)
        );
        // A keyword names the animation once its place is taken.
        let d = decls("animation: 1s reverse reverse");
        assert!(matches!(&d[0], Decl::AnimationName(n) if n[0].as_deref() == Some("reverse")));
        assert!(matches!(&d[5], Decl::AnimationDirection(v) if v[0] == Direction::Reverse));
        assert!(props::parse("animation-iteration-count", &tokenize("-1")).is_err());
        assert!(
            matches!(&decls("animation-name: none, \"a b\"")[0], Decl::AnimationName(n) if n[0].is_none() && n[1].as_deref() == Some("a b"))
        );
    }

    fn opacity(v: f32, offset: f32) -> Stop {
        Stop {
            offset,
            value: AnimatedValue::Opacity(v),
            easing: Easing::LINEAR,
        }
    }

    #[test]
    fn stops_fill_in_the_ends_with_the_element() {
        let (s, _) = sheet(
            ":root { --dim: .25 } @keyframes a { 50% { opacity: var(--dim) } 50% { opacity: .5 } } \
             @keyframes b { to { background-color: currentColor } 30% { opacity: 0 } }",
        );
        let style = ComputedStyle {
            opacity: 0.75,
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            ..ComputedStyle::default()
        };
        let parent = ComputedStyle::default();
        let at = |k: usize, p| {
            stops(
                &s.keyframes[k],
                p,
                Easing::LINEAR,
                &style,
                &parent,
                Root::default(),
                (800.0, 600.0),
                (100.0, 50.0),
            )
            .map(|(s, _)| s)
        };
        // The later 50% wins; the ends are the element's.
        assert_eq!(
            *at(0, Animatable::Opacity).unwrap(),
            [opacity(0.75, 0.0), opacity(0.5, 0.5), opacity(0.75, 1.0)]
        );
        assert_eq!(at(0, Animatable::Color), None);
        let bg = at(1, Animatable::BackgroundColor).unwrap();
        assert_eq!(bg.len(), 2);
        assert_eq!(bg[1].value, AnimatedValue::Colors([style.color; 4]));
        assert_eq!(
            properties(&s.keyframes[1]).collect::<Vec<_>>(),
            [Animatable::BackgroundColor, Animatable::Opacity]
        );
    }

    #[test]
    fn progress_follows_iterations_direction_and_fill() {
        let anim = |iterations, direction, fill| Animation {
            name: Arc::from("a"),
            delay: 0.0,
            stops: Arc::from([opacity(0.0, 0.0), opacity(1.0, 1.0)]),
            iterations,
            direction,
            fill,
            held: None,
            size: None,
        };
        let a = anim(2.0, Direction::Normal, Fill::None);
        assert_eq!(a.progress(-0.5, 1.0), None);
        assert_eq!(a.progress(0.25, 1.0), Some(0.25));
        assert_eq!(a.progress(1.25, 1.0), Some(0.25));
        assert_eq!(a.progress(2.0, 1.0), None);
        let a = anim(2.0, Direction::Alternate, Fill::Both);
        assert_eq!(a.progress(-0.5, 1.0), Some(0.0));
        assert_eq!(a.progress(1.25, 1.0), Some(0.75));
        assert_eq!(a.progress(5.0, 1.0), Some(0.0), "it ends going back");
        let a = anim(1.5, Direction::Reverse, Fill::Forwards);
        assert_eq!(a.progress(0.25, 2.0), Some(0.875));
        assert_eq!(
            a.progress(9.0, 2.0),
            Some(0.5),
            "it holds where the half iteration ended"
        );
        let a = anim(f32::INFINITY, Direction::AlternateReverse, Fill::None);
        assert_eq!(a.progress(1000.25, 1.0), Some(0.75));
        assert_eq!(a.length(1.0), f64::INFINITY);
        assert_eq!(a.value_at(0.25), AnimatedValue::Opacity(0.25));
        // Steps hold each stop's value until the next.
        let blink = Animation {
            name: Arc::from("blink"),
            delay: 0.0,
            stops: Arc::from([
                Stop {
                    easing: Easing::Steps(1, StepPosition::End),
                    ..opacity(1.0, 0.0)
                },
                Stop {
                    easing: Easing::Steps(1, StepPosition::End),
                    ..opacity(0.0, 0.5)
                },
                opacity(1.0, 1.0),
            ]),
            iterations: f32::INFINITY,
            direction: Direction::Normal,
            fill: Fill::None,
            held: None,
            size: None,
        };
        let at = |t: f64| blink.value_at(blink.progress(t, 1.0).unwrap());
        assert_eq!(
            (at(0.1), at(0.49), at(0.5), at(0.99), at(1.0)),
            (
                AnimatedValue::Opacity(1.0),
                AnimatedValue::Opacity(1.0),
                AnimatedValue::Opacity(0.0),
                AnimatedValue::Opacity(0.0),
                AnimatedValue::Opacity(1.0),
            )
        );
    }
}
