//! Transitions: which properties animate when they change, for how long and along what curve, and the values
//! they animate between. A running transition is data the renderer evaluates at the frame's time (see
//! `docs/design.md`, Animation), so what's here is what the shader evaluates too: [`Easing::at`] and
//! [`AnimatedValue::mix`] have twins in `paint.wgsl`. A transform's is worked out on the CPU, once a frame, by the
//! renderer, which uploads the transform's record.

use std::sync::Arc;

use sprig_dom::NodeId;

use crate::computed::ComputedStyle;
use crate::values::{Color, LengthCtx, TransformFn};

/// A property Sprig animates without going back through style, layout or paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Animatable {
    /// `color`, which the text of descendants that inherit it follows.
    Color,
    BackgroundColor,
    /// `border-color`, its four sides together.
    BorderColor,
    Opacity,
    /// `transform`, its functions mixed one by one where the two lists match, as matrices where they don't.
    Transform,
}

impl Animatable {
    pub const ALL: [Animatable; 5] = [
        Animatable::Color,
        Animatable::BackgroundColor,
        Animatable::BorderColor,
        Animatable::Opacity,
        Animatable::Transform,
    ];

    /// The property a declaration sets, if Sprig animates it (a keyframe can set it).
    pub fn of_decl(d: &crate::props::Decl) -> Option<Animatable> {
        use crate::props::Decl;
        match d {
            Decl::Color(_) => Some(Animatable::Color),
            Decl::BackgroundColor(_) => Some(Animatable::BackgroundColor),
            Decl::BorderColor(..) => Some(Animatable::BorderColor),
            Decl::Opacity(_) => Some(Animatable::Opacity),
            Decl::Transform(_) => Some(Animatable::Transform),
            Decl::Pending { name, .. } | Decl::Wide(name, _) => Animatable::from_name(name),
            _ => None,
        }
    }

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
            "transform" => Animatable::Transform,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Animatable::Color => "color",
            Animatable::BackgroundColor => "background-color",
            Animatable::BorderColor => "border-color",
            Animatable::Opacity => "opacity",
            Animatable::Transform => "transform",
        }
    }
}

/// One entry of `transition-property`.
#[derive(Clone, Debug, PartialEq)]
pub enum TransitionProperty {
    /// `all`: every property Sprig animates.
    All,
    One(Animatable),
    /// A custom property, `--name` (as written: custom property names are case-sensitive). Sprig animates those
    /// that are parameters of a registered effect, typed by it (`sprig_fx::effect::Param`); `all` covers them
    /// too.
    Custom(Arc<str>),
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
        self.timing(|q| matches!(q, TransitionProperty::One(a) if *a == p))
    }

    /// How custom property `name` (`--` and all) transitions, if it does: as [`Transitions::of`].
    pub fn of_custom(&self, name: &str) -> Option<Timing> {
        self.timing(|q| matches!(q, TransitionProperty::Custom(n) if **n == *name))
    }

    /// The timing of the last entry that's `all` or `names`, if it runs for any time.
    fn timing(&self, names: impl Fn(&TransitionProperty) -> bool) -> Option<Timing> {
        let i = self
            .property
            .iter()
            .rposition(|q| matches!(q, TransitionProperty::All) || names(q))?;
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
    /// A transform, about the origin (a track's [`Track::pivot`] moves it to the element's `transform-origin`).
    Transform(TransformValue),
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
            (AnimatedValue::Transform(a), AnimatedValue::Transform(b)) => AnimatedValue::Transform(a.mix(b, e)),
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

/// A running transition or keyframe animation of one property of one element: what the renderers evaluate at
/// the frame's time, so it animates without style, layout or paint running again.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub node: NodeId,
    pub property: Animatable,
    pub from: AnimatedValue,
    pub to: AnimatedValue,
    /// The time it starts at (its delay after the change), in seconds of the document's clock.
    pub start: f64,
    /// Seconds: an animation's, one iteration.
    pub duration: f32,
    pub easing: Easing,
    /// A transform's pivot, `[x, y, x', y']`: its value turns about `(x', y')` and is then moved so that point
    /// lands on `(x, y)` (they differ by a translate the host added before the transform). It's in the
    /// coordinates its command is drawn in, so paint sets it in a display list's copy; zeros elsewhere.
    pub pivot: [f32; 4],
    /// Device pixels per CSS pixel its keyframes' moves are drawn at: 1 until [`Track::scaled`] (`from` and `to`
    /// are scaled themselves; the keyframes are shared, and scaled as they're read).
    pub scale: f32,
    /// A keyframe animation's keyframes and how it plays; `from` and `to` are then both the element's own value,
    /// what's drawn while it has no effect. `None` for a transition.
    pub animation: Option<Arc<crate::animation::Animation>>,
}

impl Track {
    /// A transition's: how far along it is at `time`: `from` before it starts, `to` once it's over, and between,
    /// its easing of how far through it is. As paint.wgsl `track_at`.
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
        match &self.animation {
            Some(a) => match a.progress(a.held.map_or(time - self.start, f64::from), self.duration) {
                Some(p) => match a.value_at(p) {
                    AnimatedValue::Transform(t) if self.scale != 1.0 => AnimatedValue::Transform(t.scaled(self.scale)),
                    v => v,
                },
                None => self.to,
            },
            None => self.from.mix(self.to, self.progress(time)),
        }
    }

    /// When it's over: never for an animation that repeats forever or holds its end.
    pub fn end(&self) -> f64 {
        match &self.animation {
            Some(a) if a.fill.forwards() || a.held.is_some() => f64::INFINITY,
            Some(a) => self.start + a.length(self.duration),
            None => self.start + f64::from(self.duration),
        }
    }

    /// A transform's matrix at `time`, about its [`Track::pivot`]: what its command draws through then. `None`
    /// for any other property.
    pub fn transform_at(&self, time: f64) -> Option<[f32; 6]> {
        match self.at(time) {
            AnimatedValue::Transform(v) => Some(self.pivoted(&v.matrix())),
            _ => None,
        }
    }

    /// `m` about the pivot.
    pub fn pivoted(&self, m: &[f32; 6]) -> [f32; 6] {
        let [x, y, ox, oy] = self.pivot;
        concat(&concat(&[1.0, 0.0, 0.0, 1.0, x, y], m), &[1.0, 0.0, 0.0, 1.0, -ox, -oy])
    }

    /// The same track at `s` device pixels per CSS pixel: a transform's moves and pivot scaled (what a scaled
    /// display list draws).
    pub fn scaled(&self, s: f32) -> Track {
        let value = |v: AnimatedValue| match v {
            AnimatedValue::Transform(t) => AnimatedValue::Transform(t.scaled(s)),
            v => v,
        };
        Track {
            from: value(self.from),
            to: value(self.to),
            pivot: self.pivot.map(|v| v * s),
            scale: self.scale * s,
            ..self.clone()
        }
    }
}

/// `a` after `b`: x' = a(b(x)). Matrices are `[a, b, c, d, e, f]`: x' = a x + c y + e, y' = b x + d y + f.
pub fn concat(a: &[f32; 6], b: &[f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// One function of a transform as a transition mixes it, its lengths in pixels: its arguments mix one by one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prim {
    Translate(f32, f32),
    Scale(f32, f32),
    /// Degrees, clockwise.
    Rotate(f32),
    /// Degrees.
    Skew(f32, f32),
}

impl Prim {
    /// Its kind: 0 a translate, 1 a scale, 2 a rotate, 3 a skew.
    pub fn kind(self) -> u32 {
        match self {
            Prim::Translate(..) => 0,
            Prim::Scale(..) => 1,
            Prim::Rotate(_) => 2,
            Prim::Skew(..) => 3,
        }
    }

    /// Its arguments (a rotate's angle, then 0).
    pub fn args(self) -> [f32; 2] {
        match self {
            Prim::Translate(x, y) | Prim::Scale(x, y) | Prim::Skew(x, y) => [x, y],
            Prim::Rotate(a) => [a, 0.0],
        }
    }

    /// The function of its kind that does nothing.
    fn identity(self) -> Prim {
        match self {
            Prim::Translate(..) => Prim::Translate(0.0, 0.0),
            Prim::Scale(..) => Prim::Scale(1.0, 1.0),
            Prim::Rotate(_) => Prim::Rotate(0.0),
            Prim::Skew(..) => Prim::Skew(0.0, 0.0),
        }
    }

    /// Its matrix (paint `box_transform`'s).
    pub fn matrix(self) -> [f32; 6] {
        match self {
            Prim::Translate(x, y) => [1.0, 0.0, 0.0, 1.0, x, y],
            Prim::Scale(x, y) => [x, 0.0, 0.0, y, 0.0, 0.0],
            Prim::Rotate(deg) => {
                let (s, c) = deg.to_radians().sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            Prim::Skew(x, y) => [1.0, y.to_radians().tan(), x.to_radians().tan(), 1.0, 0.0, 0.0],
        }
    }

    /// `e` of the way to `to`, of the same kind (`to` otherwise).
    fn mix(self, to: Prim, e: f32) -> Prim {
        let m = |a: f32, b: f32| a + (b - a) * e;
        match (self, to) {
            (Prim::Translate(a, b), Prim::Translate(c, d)) => Prim::Translate(m(a, c), m(b, d)),
            (Prim::Scale(a, b), Prim::Scale(c, d)) => Prim::Scale(m(a, c), m(b, d)),
            (Prim::Rotate(a), Prim::Rotate(b)) => Prim::Rotate(m(a, b)),
            (Prim::Skew(a, b), Prim::Skew(c, d)) => Prim::Skew(m(a, c), m(b, d)),
            _ => to,
        }
    }
}

/// How many functions a transform transition mixes one by one: lists that pair up into more mix as matrices.
pub const MAX_PRIMS: usize = 4;

/// A transform as a transition animates it: at most [`MAX_PRIMS`] functions, applied left to right (the first
/// outermost), the two ends of a track of the same kinds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformValue {
    len: u8,
    prims: [Prim; MAX_PRIMS],
}

impl TransformValue {
    /// `none`.
    pub const NONE: TransformValue = TransformValue {
        len: 0,
        prims: [Prim::Translate(0.0, 0.0); MAX_PRIMS],
    };

    fn of(prims: &[Prim]) -> TransformValue {
        let mut v = TransformValue::NONE;
        for (k, &p) in prims.iter().take(MAX_PRIMS).enumerate() {
            v.prims[k] = p;
            v.len = k as u8 + 1;
        }
        v
    }

    pub fn prims(&self) -> &[Prim] {
        &self.prims[..usize::from(self.len)]
    }

    /// The functions composed.
    pub fn matrix(&self) -> [f32; 6] {
        self.prims().iter().fold(IDENTITY, |m, p| concat(&m, &p.matrix()))
    }

    /// `e` of the way to `to`, function by function: `to` unless their kinds match, as a track's ends do.
    pub fn mix(self, to: TransformValue, e: f32) -> TransformValue {
        let same = self.len == to.len && self.prims().iter().zip(to.prims()).all(|(a, b)| a.kind() == b.kind());
        if !same {
            return to;
        }
        let mut v = to;
        for k in 0..usize::from(self.len) {
            v.prims[k] = self.prims[k].mix(to.prims[k], e);
        }
        v
    }

    /// The same at `s` device pixels per CSS pixel: its moves scaled (the rest scale the same either way).
    pub fn scaled(self, s: f32) -> TransformValue {
        let mut v = self;
        for p in &mut v.prims {
            if let Prim::Translate(x, y) = p {
                *p = Prim::Translate(*x * s, *y * s);
            }
        }
        v
    }
}

/// One function of a transform with its lengths in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Prim(Prim),
    Matrix([f32; 6]),
}

impl Op {
    fn prim(self) -> Option<Prim> {
        match self {
            Op::Prim(p) => Some(p),
            Op::Matrix(_) => None,
        }
    }

    fn matrix(self) -> [f32; 6] {
        match self {
            Op::Prim(p) => p.matrix(),
            Op::Matrix(m) => m,
        }
    }
}

/// How many functions [`Ops`] keeps: a longer list is kept as its matrix.
const MAX_OPS: usize = 8;

/// A transform list with its lengths in pixels, as a transition starts from it or goes to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ops {
    len: usize,
    ops: [Op; MAX_OPS],
}

impl Ops {
    /// `list`, its percentages of a border box `size` big, its other lengths in `ctx`.
    pub fn of(list: &[TransformFn], size: (f32, f32), ctx: &LengthCtx) -> Ops {
        let op = |f: &TransformFn| match *f {
            TransformFn::Translate(x, y) => Op::Prim(Prim::Translate(x.resolve(size.0, ctx), y.resolve(size.1, ctx))),
            TransformFn::Scale(x, y) => Op::Prim(Prim::Scale(x, y)),
            TransformFn::Rotate(a) => Op::Prim(Prim::Rotate(a)),
            TransformFn::Skew(x, y) => Op::Prim(Prim::Skew(x, y)),
            TransformFn::Matrix(m) => Op::Matrix(m),
        };
        let mut ops = Ops {
            len: 0,
            ops: [Op::Matrix(IDENTITY); MAX_OPS],
        };
        if list.len() > MAX_OPS {
            ops.ops[0] = Op::Matrix(list.iter().fold(IDENTITY, |m, f| concat(&m, &op(f).matrix())));
            ops.len = 1;
            return ops;
        }
        for (k, f) in list.iter().enumerate() {
            ops.ops[k] = op(f);
        }
        ops.len = list.len();
        ops
    }

    /// A transition's value, to start another from.
    pub fn from_value(v: &TransformValue) -> Ops {
        let mut ops = Ops {
            len: v.prims().len(),
            ops: [Op::Matrix(IDENTITY); MAX_OPS],
        };
        for (k, &p) in v.prims().iter().enumerate() {
            ops.ops[k] = Op::Prim(p);
        }
        ops
    }

    fn as_slice(&self) -> &[Op] {
        &self.ops[..self.len]
    }

    /// As a value on its own, drawn without mixing: its functions, or for a list a value can't hold (longer
    /// than [`MAX_PRIMS`], or with a `matrix()`), its matrix taken apart.
    pub fn value(&self) -> TransformValue {
        let prims: Option<Vec<Prim>> = self.as_slice().iter().map(|o| o.prim()).collect();
        match prims {
            Some(p) if p.len() <= MAX_PRIMS => TransformValue::of(&p),
            _ => TransformValue::of(&decompose(&self.matrix())),
        }
    }

    /// The functions composed.
    pub fn matrix(&self) -> [f32; 6] {
        self.as_slice().iter().fold(IDENTITY, |m, o| concat(&m, &o.matrix()))
    }
}

/// The ends of a transition from `from` to `to`, as CSS pairs them: `none` is the other's functions doing
/// nothing; lists whose functions are of the same kinds, the shorter one padded with ones doing nothing, mix
/// function by function; any others (or a pair longer than [`MAX_PRIMS`], or one with a `matrix()`) mix as
/// matrices, each taken apart into a translate, a rotate (turning the short way), a skew and a scale.
pub fn transform_pair(from: &Ops, to: &Ops) -> (TransformValue, TransformValue) {
    let (a, b) = (from.as_slice(), to.as_slice());
    let n = a.len().max(b.len());
    let prim = |o: &Op| match o {
        Op::Prim(p) => Some(*p),
        Op::Matrix(_) => None,
    };
    let paired = n <= MAX_PRIMS
        && a.iter().chain(b).all(|o| prim(o).is_some())
        && a.iter()
            .zip(b)
            .all(|(x, y)| prim(x).map(Prim::kind) == prim(y).map(Prim::kind));
    if paired {
        let mut pa = [Prim::Translate(0.0, 0.0); MAX_PRIMS];
        let mut pb = pa;
        for k in 0..n {
            let (x, y) = (a.get(k).and_then(prim), b.get(k).and_then(prim));
            pa[k] = x.or(y.map(Prim::identity)).unwrap_or(Prim::Translate(0.0, 0.0));
            pb[k] = y.or(x.map(Prim::identity)).unwrap_or(Prim::Translate(0.0, 0.0));
        }
        return (TransformValue::of(&pa[..n]), TransformValue::of(&pb[..n]));
    }
    let pa = decompose(&from.matrix());
    let mut pb = decompose(&to.matrix());
    // The short way round.
    if let (Prim::Rotate(ra), Prim::Rotate(rb)) = (pa[1], &mut pb[1]) {
        while *rb - ra > 180.0 {
            *rb -= 360.0;
        }
        while *rb - ra < -180.0 {
            *rb += 360.0;
        }
    }
    (TransformValue::of(&pa), TransformValue::of(&pb))
}

/// A transform's keyframes, `lists`, as values an animation mixes from one to the next: all of the same kinds, so
/// each mixes with the next function by function. Lists whose functions line up (each one's kinds the first of
/// the longest's, as CSS pairs two, padded with ones doing nothing; `none` lines up with any) keep their
/// functions; any others (or ones longer than [`MAX_PRIMS`], or with a `matrix()`) are taken apart as matrices,
/// each turning the short way from the one before.
pub fn transform_stops(lists: &[Ops]) -> Vec<TransformValue> {
    let longest = lists.iter().max_by_key(|o| o.len).map_or(&[][..], Ops::as_slice);
    let lined = longest.len() <= MAX_PRIMS
        && lists.iter().all(|o| {
            o.as_slice()
                .iter()
                .zip(longest)
                .all(|(x, y)| x.prim().is_some() && x.prim().map(Prim::kind) == y.prim().map(Prim::kind))
        });
    if lined {
        let none: Vec<Prim> = longest.iter().filter_map(|o| o.prim()).map(Prim::identity).collect();
        return lists
            .iter()
            .map(|o| {
                let mut p = none.clone();
                for (k, op) in o.as_slice().iter().enumerate() {
                    p[k] = op.prim().unwrap_or(p[k]);
                }
                TransformValue::of(&p)
            })
            .collect();
    }
    let mut turned: Option<f32> = None;
    lists
        .iter()
        .map(|o| {
            let mut p = decompose(&o.matrix());
            if let Prim::Rotate(r) = &mut p[1] {
                if let Some(before) = turned {
                    while *r - before > 180.0 {
                        *r -= 360.0;
                    }
                    while *r - before < -180.0 {
                        *r += 360.0;
                    }
                }
                turned = Some(*r);
            }
            TransformValue::of(&p)
        })
        .collect()
}

/// `m` taken apart: a translate, a rotate, a skew along x and a scale, which composed make it again (a matrix
/// that flattens everything, as `scale(0)` does, keeps its translate and as much of the rest as it has).
pub fn decompose(m: &[f32; 6]) -> [Prim; 4] {
    let [a, b, c, d, e, f] = *m;
    let sx = a.hypot(b);
    if sx <= f32::EPSILON {
        return [
            Prim::Translate(e, f),
            Prim::Rotate(0.0),
            Prim::Skew(0.0, 0.0),
            Prim::Scale(0.0, c.hypot(d)),
        ];
    }
    let angle = b.atan2(a);
    // What's left once the rotate is undone: [sx, c'; 0, sy], a skew along x after a scale.
    let shear = (a * c + b * d) / sx;
    let sy = (a * d - b * c) / sx;
    let skew = if sy.abs() <= f32::EPSILON {
        0.0
    } else {
        (shear / sy).atan().to_degrees()
    };
    [
        Prim::Translate(e, f),
        Prim::Rotate(angle.to_degrees()),
        Prim::Skew(skew, 0.0),
        Prim::Scale(sx, sy),
    ]
}

/// The values of an element's animatable properties, as [`AnimatedValue`]s of them: what a transition starts
/// from when they change.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedValues {
    pub color: Color,
    pub background_color: Color,
    pub border_color: [Color; 4],
    pub opacity: f32,
    /// As written: its lengths are resolved against the element's box ([`Ops::of`]).
    pub transform: Arc<[TransformFn]>,
    /// The custom properties, as written: those that are a registered effect's parameters transition too.
    pub custom: Arc<[(Arc<str>, Arc<str>)]>,
}

impl AnimatedValues {
    /// `style`'s, `currentColor` resolved.
    pub fn of(style: &ComputedStyle) -> AnimatedValues {
        AnimatedValues {
            color: style.color,
            background_color: style.background_color.resolve(style.color),
            border_color: style.border_color.map(|c| c.resolve(style.color)),
            opacity: style.opacity,
            transform: style.transform.clone(),
            custom: style.custom.clone(),
        }
    }

    /// Property `p`'s value; `None` for a transform, whose lengths are resolved against the element's box
    /// ([`Ops::of`]).
    pub fn get(&self, p: Animatable) -> Option<AnimatedValue> {
        Some(match p {
            Animatable::Color => AnimatedValue::Colors([self.color; 4]),
            Animatable::BackgroundColor => AnimatedValue::Colors([self.background_color; 4]),
            Animatable::BorderColor => AnimatedValue::Colors(self.border_color),
            Animatable::Opacity => AnimatedValue::Opacity(self.opacity),
            Animatable::Transform => return None,
        })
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

    /// The middle of a transform transition, from `from` to `to` (lists of functions, in a 100 by 50 box).
    /// A transform's keyframes line up with each other, so each mixes with the next function by function: as
    /// written when they pair as CSS pairs two, taken apart as matrices otherwise.
    #[test]
    fn transform_keyframes_line_up() {
        use crate::values::Length;
        use TransformFn as F;
        let ctx = LengthCtx {
            font_size: 16.0,
            line_height: 20.0,
            root_font_size: 16.0,
            root_line_height: 20.0,
            viewport: (800.0, 600.0),
        };
        let ops = |list: &[TransformFn]| Ops::of(list, (100.0, 50.0), &ctx);
        let kinds = |v: &TransformValue| v.prims().iter().map(|p| p.kind()).collect::<Vec<_>>();
        let lined = transform_stops(&[
            ops(&[]),
            ops(&[F::Translate(Length::Percent(10.0), Length::ZERO)]),
            ops(&[F::Translate(Length::Px(20.0), Length::ZERO), F::Rotate(720.0)]),
        ]);
        assert!(lined.iter().all(|v| kinds(v) == [0, 2]), "{lined:?}");
        assert_eq!(lined[0].prims(), [Prim::Translate(0.0, 0.0), Prim::Rotate(0.0)]);
        assert_eq!(
            lined[1].prims()[0],
            Prim::Translate(10.0, 0.0),
            "a percentage of the box"
        );
        assert_eq!(lined[2].prims()[1], Prim::Rotate(720.0), "turns as written");
        let apart = transform_stops(&[ops(&[F::Rotate(170.0)]), ops(&[F::Scale(2.0, 2.0), F::Rotate(-170.0)])]);
        assert!(apart.iter().all(|v| kinds(v) == [0, 2, 3, 1]), "{apart:?}");
        let Prim::Rotate(turn) = apart[1].prims()[1] else {
            unreachable!()
        };
        assert!((turn - 190.0).abs() < 1e-3, "the short way: {turn}");
        assert_eq!(
            Ops::value(&ops(&[F::Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 6.0])])).prims()[0],
            Prim::Translate(5.0, 6.0)
        );
    }

    fn halfway(from: &[TransformFn], to: &[TransformFn]) -> [f32; 6] {
        let ctx = LengthCtx {
            font_size: 16.0,
            line_height: 20.0,
            root_font_size: 16.0,
            root_line_height: 20.0,
            viewport: (800.0, 600.0),
        };
        let (a, b) = transform_pair(&Ops::of(from, (100.0, 50.0), &ctx), &Ops::of(to, (100.0, 50.0), &ctx));
        a.mix(b, 0.5).matrix()
    }

    fn near(a: [f32; 6], b: [f32; 6]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    /// Lists of the same functions mix function by function (two turns go round twice, from `none` too, with
    /// percentages of the box); any others as matrices taken apart, turning the short way; and the ends are the
    /// lists' own matrices.
    #[test]
    fn transforms_pair_their_functions() {
        use crate::values::Length;
        use TransformFn as F;
        let turn = |deg: f32| Prim::Rotate(deg).matrix();
        assert!(near(halfway(&[F::Rotate(0.0)], &[F::Rotate(720.0)]), turn(360.0)));
        assert!(near(halfway(&[], &[F::Rotate(720.0)]), turn(360.0)));
        let moved = halfway(&[], &[F::Translate(Length::Percent(50.0), Length::Px(10.0))]);
        assert!(near(moved, [1.0, 0.0, 0.0, 1.0, 25.0, 5.0]), "{moved:?}");
        // A turn of 350deg against a scale: as matrices, 10deg back the other way, halfway at -5deg.
        let m = halfway(&[F::Scale(1.0, 1.0)], &[F::Rotate(350.0)]);
        assert!(near(m, turn(-5.0)), "{m:?}");
        // Matrices taken apart are made again at the ends.
        let ends = [
            [F::Rotate(30.0), F::Scale(2.0, 0.5)],
            [F::Skew(20.0, 0.0), F::Translate(Length::Px(4.0), Length::Px(-3.0))],
        ];
        let ctx = LengthCtx {
            font_size: 16.0,
            line_height: 20.0,
            root_font_size: 16.0,
            root_line_height: 20.0,
            viewport: (800.0, 600.0),
        };
        let (from, to) = (Ops::of(&ends[0], (1.0, 1.0), &ctx), Ops::of(&ends[1], (1.0, 1.0), &ctx));
        let (a, b) = transform_pair(&from, &to);
        assert!(near(a.mix(b, 0.0).matrix(), from.matrix()) && near(a.mix(b, 1.0).matrix(), to.matrix()));
        let (m, back) = (from.matrix(), TransformValue::of(&decompose(&from.matrix())).matrix());
        assert!(near(m, back), "{m:?} {back:?}");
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
