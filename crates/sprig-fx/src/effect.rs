//! Effects a page names in CSS: an app registers each under a name ([`Effects::register`], or
//! `Document::register_effect`), and an element with `effect: <name>` draws it over itself, every frame, at the
//! document's time.
//!
//! An effect declares its inputs ([`Param`]s), each read from a custom property named for the effect and the
//! input: lightning registered as `lightning` reads its color from `--lightning-color`. They cascade as any
//! custom property does, so a class or `:hover` can change them, and inline styles set them live from code; an
//! input the page doesn't set takes its default.
//!
//! ```
//! use sprig_fx::effect::{Effect, Effects, Frame, Inputs, Param};
//! use sprig_fx::{Fill, Fx};
//! use sprig_style::values::Color;
//!
//! /// A dot that circles an element.
//! struct Orbit;
//!
//! impl Effect for Orbit {
//!     fn params(&self) -> Vec<Param> {
//!         vec![Param::color("color", Color::WHITE), Param::number("speed", 1.0), Param::length("size", 4.0)]
//!     }
//!
//!     fn reach(&self, inputs: &Inputs<'_>) -> f32 {
//!         inputs.number("size") * 2.0
//!     }
//!
//!     fn paint(&self, fx: &mut Fx, frame: &Frame<'_>) {
//!         let r = frame.shape.rect;
//!         let turn = frame.time as f32 * frame.inputs.number("speed") * std::f32::consts::TAU;
//!         let center = [r.x + r.w / 2.0 * (1.0 + turn.cos()), r.y + r.h / 2.0 * (1.0 + turn.sin())];
//!         fx.disc(center, frame.inputs.number("size"), &Fill::new(frame.inputs.color("color")));
//!     }
//! }
//!
//! let mut effects = Effects::new();
//! effects.register("orbit", Orbit);
//! // An element styled `effect: orbit; --orbit-color: gold; --orbit-speed: 2` gets a gold dot circling it twice
//! // a second.
//! assert!(effects.get("orbit").is_some());
//! ```

use std::fmt;
use std::sync::Arc;

use sprig_layout::RRect;
use sprig_style::token::tokenize;
use sprig_style::values::{Color, Input, LengthCtx};

use crate::Fx;

/// Something drawn over an element every frame, from its box, the time and its inputs. Register it with
/// [`Effects::register`]; it keeps no state of its own between frames, so a frame drawn again for the same
/// time is the same, on every renderer.
pub trait Effect: Send + Sync + 'static {
    /// Its inputs, in the order [`Inputs`] has them. Asked once, when it's registered.
    fn params(&self) -> Vec<Param>;

    /// How far past the element's border box it may draw, in pixels, for these inputs. What it draws past that
    /// is cut off, so that every renderer draws the same and knows what to draw again.
    fn reach(&self, inputs: &Inputs<'_>) -> f32;

    /// Draws a frame into `fx`, in page pixels.
    fn paint(&self, fx: &mut Fx, frame: &Frame<'_>);
}

/// What an [`Effect`] draws a frame from.
pub struct Frame<'a> {
    /// The element's border box and corner radii, in page pixels.
    pub shape: RRect,
    /// The document's time, in seconds.
    pub time: f64,
    /// A number of the element's own, the same from frame to frame: two elements with the same effect use it to
    /// look different.
    pub seed: u32,
    pub inputs: Inputs<'a>,
}

/// What an input is, and how its custom property is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number: `4`, `0.5`, `calc(1 / 3)`.
    Number,
    /// A length, in pixels: `12px`, `1.5em`, `2vw`, or a bare number of pixels.
    Length,
    /// A color: `#fd0`, `rgb(0 128 255)`, `gold`, `currentcolor` (the element's `color`).
    Color,
}

/// An input's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// A number, or a length in pixels.
    Number(f32),
    Color(Color),
}

/// One input of an effect: its name, what it is, and its value where the page doesn't set it.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Its name, which with the effect's makes the custom property it's read from: `color` of an effect
    /// registered as `lightning` is `--lightning-color`.
    pub name: Arc<str>,
    pub kind: Kind,
    pub default: Value,
}

impl Param {
    pub fn number(name: impl Into<Arc<str>>, default: f32) -> Param {
        Param {
            name: name.into(),
            kind: Kind::Number,
            default: Value::Number(default),
        }
    }

    /// A length, its default in pixels.
    pub fn length(name: impl Into<Arc<str>>, default: f32) -> Param {
        Param {
            name: name.into(),
            kind: Kind::Length,
            default: Value::Number(default),
        }
    }

    pub fn color(name: impl Into<Arc<str>>, default: Color) -> Param {
        Param {
            name: name.into(),
            kind: Kind::Color,
            default: Value::Color(default),
        }
    }

    /// A custom property's text read as this input, lengths resolved with `ctx` and `currentcolor` as `color`:
    /// `None` when it isn't one.
    pub fn parse(&self, text: &str, ctx: &LengthCtx, color: Color) -> Option<Value> {
        let toks = tokenize(text);
        let mut i = Input::new(&toks);
        let v = match self.kind {
            Kind::Number => Value::Number(i.number()?),
            Kind::Length => match i.number() {
                Some(v) => Value::Number(v),
                None => Value::Number(i.length()?.resolve(0.0, ctx)),
            },
            Kind::Color => Value::Color(i.color()?.resolve(color)),
        };
        let finite = match v {
            Value::Number(v) => v.is_finite(),
            Value::Color(_) => true,
        };
        (i.at_end() && finite).then_some(v)
    }
}

/// An effect's inputs for one element: each of its [`Param`]s' values, by name.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    params: &'a [Param],
    values: &'a [Value],
}

impl<'a> Inputs<'a> {
    /// `values` for `params`, in their order.
    pub fn new(params: &'a [Param], values: &'a [Value]) -> Inputs<'a> {
        Inputs { params, values }
    }

    /// The value of input `name`, if the effect has one.
    pub fn get(&self, name: &str) -> Option<Value> {
        let i = self.params.iter().position(|p| &*p.name == name)?;
        self.values.get(i).copied()
    }

    /// Number or length input `name`: 0 if there's none.
    pub fn number(&self, name: &str) -> f32 {
        match self.get(name) {
            Some(Value::Number(v)) => v,
            _ => 0.0,
        }
    }

    /// Color input `name`: transparent if there's none.
    pub fn color(&self, name: &str) -> Color {
        match self.get(name) {
            Some(Value::Color(c)) => c,
            _ => Color::TRANSPARENT,
        }
    }

    /// The values, in the order of the effect's params.
    pub fn values(&self) -> &'a [Value] {
        self.values
    }
}

/// A registered effect: what it is, and what it reads.
#[derive(Clone)]
pub struct Registered {
    name: Arc<str>,
    effect: Arc<dyn Effect>,
    params: Arc<[Param]>,
    /// Each param's custom property, `--{name}-{param}`.
    properties: Arc<[Box<str>]>,
}

impl Registered {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn params(&self) -> &[Param] {
        &self.params
    }

    /// The custom property param `i` is read from.
    pub fn property(&self, i: usize) -> &str {
        &self.properties[i]
    }

    /// The effect drawn for one element: each input from `read` (given its param index and custom property;
    /// `None` takes the default), seeded with `seed`.
    pub fn call(&self, seed: u32, mut read: impl FnMut(usize, &str) -> Option<Value>) -> Call {
        let values: Box<[Value]> = self
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| read(i, &self.properties[i]).unwrap_or(p.default))
            .collect();
        let reach = self.effect.reach(&Inputs::new(&self.params, &values));
        Call {
            registered: self.clone(),
            values,
            seed,
            reach: if reach.is_finite() { reach.max(0.0) } else { 0.0 },
        }
    }
}

/// The effects a page can name, by name. Cloning shares them.
#[derive(Clone, Default)]
pub struct Effects {
    list: Arc<Vec<Registered>>,
}

impl Effects {
    pub fn new() -> Effects {
        Effects::default()
    }

    /// Registers `effect` as `name`, which `effect: name` draws and its inputs' custom properties start with;
    /// it replaces one registered as `name` before.
    pub fn register(&mut self, name: &str, effect: impl Effect) {
        self.register_shared(name, Arc::new(effect));
    }

    /// [`Effects::register`] with an effect that's shared.
    pub fn register_shared(&mut self, name: &str, effect: Arc<dyn Effect>) {
        let params: Arc<[Param]> = effect.params().into();
        let properties = params
            .iter()
            .map(|p| format!("--{name}-{}", p.name).into_boxed_str())
            .collect();
        let r = Registered {
            name: name.into(),
            effect,
            params,
            properties,
        };
        let list = Arc::make_mut(&mut self.list);
        match list.iter_mut().find(|e| *e.name == *name) {
            Some(e) => *e = r,
            None => list.push(r),
        }
    }

    /// Takes away the effect registered as `name`; returns whether there was one.
    pub fn unregister(&mut self, name: &str) -> bool {
        let Some(i) = self.list.iter().position(|e| &*e.name == name) else {
            return false;
        };
        Arc::make_mut(&mut self.list).remove(i);
        true
    }

    /// The effect registered as `name`.
    pub fn get(&self, name: &str) -> Option<&Registered> {
        self.list.iter().find(|e| &*e.name == name)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether two registries are the same one, shared: nothing registered in either since one was cloned.
    pub fn same(a: &Effects, b: &Effects) -> bool {
        Arc::ptr_eq(&a.list, &b.list)
    }
}

impl fmt::Debug for Effects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.list.iter().map(|e| &e.name)).finish()
    }
}

/// One element's effect, as a display list draws it: the effect, its inputs' values, and its seed. Two are equal
/// when they draw the same: the same effect, registered once, with the same values and seed.
#[derive(Clone)]
pub struct Call {
    registered: Registered,
    values: Box<[Value]>,
    pub seed: u32,
    /// How far past the element's border box it draws, in pixels: [`Effect::reach`] for its inputs.
    pub reach: f32,
}

impl Call {
    pub fn name(&self) -> &str {
        &self.registered.name
    }

    pub fn inputs(&self) -> Inputs<'_> {
        Inputs::new(&self.registered.params, &self.values)
    }

    /// Draws its frame at `time` around `shape` (page pixels) into `fx`, adding to what's there.
    pub fn paint(&self, fx: &mut Fx, shape: RRect, time: f64) {
        self.registered.effect.paint(
            fx,
            &Frame {
                shape,
                time,
                seed: self.seed,
                inputs: self.inputs(),
            },
        );
    }

    /// The pixels it may draw for `shape`, `[x0, y0, x1, y1]`: its border box grown by its reach.
    pub fn bounds(&self, shape: &RRect) -> [f32; 4] {
        let r = shape.rect;
        let d = self.reach;
        [r.x - d, r.y - d, r.right() + d, r.bottom() + d]
    }
}

impl PartialEq for Call {
    fn eq(&self, other: &Call) -> bool {
        Arc::ptr_eq(&self.registered.effect, &other.registered.effect)
            && self.values == other.values
            && self.seed == other.seed
    }
}

impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call")
            .field("name", &self.registered.name)
            .field("values", &self.values)
            .field("seed", &self.seed)
            .field("reach", &self.reach)
            .finish()
    }
}

/// The seed of an element numbered `n` (its node's index): spread out, so that neighbors look unrelated.
pub fn seed(n: u32) -> u32 {
    crate::lightning::hash(0x5eed_f00d, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fill;

    fn ctx() -> LengthCtx {
        LengthCtx {
            font_size: 10.0,
            line_height: 12.0,
            root_font_size: 16.0,
            root_line_height: 20.0,
            viewport: (200.0, 100.0),
        }
    }

    #[test]
    fn inputs_read_numbers_lengths_and_colors() {
        let red = Color::rgba(1.0, 0.0, 0.0, 1.0);
        let n = Param::number("n", 1.0);
        let l = Param::length("l", 1.0);
        let c = Param::color("c", Color::WHITE);
        assert_eq!(n.parse(" 2.5 ", &ctx(), red), Some(Value::Number(2.5)));
        assert_eq!(n.parse("calc(1 / 4)", &ctx(), red), Some(Value::Number(0.25)));
        assert_eq!(n.parse("2px", &ctx(), red), None);
        assert_eq!(n.parse("2 3", &ctx(), red), None);
        assert_eq!(l.parse("12px", &ctx(), red), Some(Value::Number(12.0)));
        assert_eq!(l.parse("1.5em", &ctx(), red), Some(Value::Number(15.0)));
        assert_eq!(l.parse("10vw", &ctx(), red), Some(Value::Number(20.0)));
        assert_eq!(l.parse("7", &ctx(), red), Some(Value::Number(7.0)));
        assert_eq!(l.parse("gold", &ctx(), red), None);
        assert_eq!(c.parse("currentcolor", &ctx(), red), Some(Value::Color(red)));
        assert_eq!(
            c.parse("#00ff00", &ctx(), red),
            Some(Value::Color(Color::rgba(0.0, 1.0, 0.0, 1.0)))
        );
        assert_eq!(c.parse("12px", &ctx(), red), None);
    }

    struct Dot;

    impl Effect for Dot {
        fn params(&self) -> Vec<Param> {
            vec![Param::length("size", 3.0), Param::color("color", Color::WHITE)]
        }

        fn reach(&self, inputs: &Inputs<'_>) -> f32 {
            inputs.number("size")
        }

        fn paint(&self, fx: &mut Fx, frame: &Frame<'_>) {
            let r = frame.shape.rect;
            fx.disc(
                [r.x, r.y],
                frame.inputs.number("size"),
                &Fill::new(frame.inputs.color("color")),
            );
        }
    }

    /// Reach is never negative, nor past finite: a page can't make bounds that aren't.
    struct Wild;

    impl Effect for Wild {
        fn params(&self) -> Vec<Param> {
            vec![Param::number("k", -1.0)]
        }

        fn reach(&self, inputs: &Inputs<'_>) -> f32 {
            inputs.number("k")
        }

        fn paint(&self, _: &mut Fx, _: &Frame<'_>) {}
    }

    #[test]
    fn registered_effects_read_their_own_properties_and_fall_back_to_defaults() {
        let mut effects = Effects::new();
        assert!(effects.is_empty());
        effects.register("dot", Dot);
        effects.register("wild", Wild);
        let dot = effects.get("dot").unwrap();
        assert_eq!(dot.property(0), "--dot-size");
        assert_eq!(dot.property(1), "--dot-color");
        // The size set, the color not.
        let call = dot.call(7, |i, property| {
            assert_eq!(property, dot.property(i));
            (i == 0).then_some(Value::Number(5.0))
        });
        assert_eq!(call.reach, 5.0);
        assert_eq!(call.inputs().number("size"), 5.0);
        assert_eq!(call.inputs().color("color"), Color::WHITE);
        let mut fx = Fx::new();
        call.paint(
            &mut fx,
            RRect::new(sprig_layout::Rect::new(10.0, 10.0, 4.0, 4.0), [0.0; 4]),
            0.0,
        );
        assert_eq!(fx.len(), 1);
        assert_eq!(
            call.bounds(&RRect::new(sprig_layout::Rect::new(10.0, 10.0, 4.0, 4.0), [0.0; 4])),
            [5.0, 5.0, 19.0, 19.0]
        );
        let wild = effects.get("wild").unwrap();
        assert_eq!(wild.call(0, |_, _| None).reach, 0.0);
        assert_eq!(wild.call(0, |_, _| Some(Value::Number(f32::INFINITY))).reach, 0.0);
        // Registering a name again replaces it; taking it away leaves the others.
        effects.register("dot", Wild);
        assert_eq!(effects.len(), 2);
        assert_eq!(effects.get("dot").unwrap().property(0), "--dot-k");
        assert!(effects.unregister("dot"));
        assert!(!effects.unregister("dot"));
        assert!(effects.get("dot").is_none() && effects.get("wild").is_some());
    }

    #[test]
    fn a_fade_scales_alpha_alone() {
        let mut fx = Fx::new();
        fx.disc([0.0, 0.0], 1.0, &Fill::new(Color::rgba(1.0, 0.5, 0.0, 1.0)));
        fx.disc([0.0, 0.0], 1.0, &Fill::new(Color::rgba(1.0, 0.5, 0.0, 1.0)));
        let before = fx.instances()[0].u;
        fx.fade(1, 0.5);
        assert_eq!(fx.instances()[0].u, before, "before `from`: untouched");
        let u = fx.instances()[1].u;
        assert_eq!(u[1] & 0x00ff_ffff, before[1] & 0x00ff_ffff);
        assert_eq!(u[1] >> 24, 128);
    }
}
