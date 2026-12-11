//! `calc()`, `min()`, `max()` and `clamp()`: lengths worked out from other lengths.
//!
//! An expression that comes to one unit when parsed (`calc(2 * 1.5em)`, `calc(100% / 3)`, `calc(1in - 16px)`)
//! is just that length. Any other is interned for the life of the process as a [`Calc`]: a small stack program
//! in a table that only grows, so that a [`Length`] stays `Copy` and eight bytes. A linear one (without `min()`,
//! `max()` or `clamp()`) is kept as a sum with one term for each unit, so `calc(50% + 1em)` and
//! `calc(1em + 50%)` are the same expression.

use std::sync::{LazyLock, Mutex, OnceLock};

use sprig_hash::FastMap;

use crate::token::{Tok, lowercase};
use crate::values::{Input, Length, LengthCtx, dimension};

/// An interned expression. Two equal expressions are the same `Calc`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Calc(u32);

impl std::fmt::Debug for Calc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "calc{:?}", self.program().ops)
    }
}

/// One step of a program, which works on a stack of numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    /// Pushes a length (never a calc), resolved.
    Len(Length),
    Num(f32),
    Add,
    Sub,
    Mul,
    Div,
    /// Pops that many and pushes the least, or the greatest.
    Min(u8),
    Max(u8),
    /// Pops the least, the value and the greatest, and pushes the value between them.
    Clamp,
}

struct Program {
    ops: Box<[Op]>,
    percent: bool,
    viewport: bool,
    linear: bool,
}

/// The most a program's stack holds. Deeper expressions don't parse.
const DEPTH: usize = 16;
/// How deep parentheses and functions may nest.
const NESTING: u32 = 32;

impl Program {
    fn eval(&self, leaf: impl Fn(Length) -> f32) -> f32 {
        let mut stack = [0.0f32; DEPTH];
        let mut n = 0;
        for op in &self.ops {
            match *op {
                Op::Len(l) => {
                    stack[n] = leaf(l);
                    n += 1;
                }
                Op::Num(v) => {
                    stack[n] = v;
                    n += 1;
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div => {
                    n -= 1;
                    let b = stack[n];
                    let a = &mut stack[n - 1];
                    match op {
                        Op::Add => *a += b,
                        Op::Sub => *a -= b,
                        Op::Mul => *a *= b,
                        _ => *a /= b,
                    }
                }
                Op::Min(k) | Op::Max(k) => {
                    let from = n - k as usize;
                    let values = stack[from..n].iter().copied();
                    stack[from] = match op {
                        Op::Min(_) => values.fold(f32::INFINITY, f32::min),
                        _ => values.fold(f32::NEG_INFINITY, f32::max),
                    };
                    n = from + 1;
                }
                Op::Clamp => {
                    n -= 2;
                    let (lo, v, hi) = (stack[n - 1], stack[n], stack[n + 1]);
                    stack[n - 1] = v.min(hi).max(lo);
                }
            }
        }
        finite(stack[0])
    }
}

/// `v`, or 0 for NaN, and no further than layout can go for infinities.
fn finite(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(-1e9, 1e9) }
}

impl Calc {
    fn program(self) -> &'static Program {
        let i = self.0 as usize;
        TABLE[i / CHUNK]
            .get()
            .and_then(|chunk| chunk[i % CHUNK].get())
            .expect("a Calc is made only once its program is in the table")
    }

    /// Whether it has a percentage, which only who lays it out can resolve.
    pub fn has_percent(self) -> bool {
        self.program().percent
    }

    /// Whether it depends on the viewport's size.
    pub fn uses_viewport(self) -> bool {
        self.program().viewport
    }

    /// Whether it has no `min()`, `max()` or `clamp()`, so that it is `a * basis + b` for a percentage basis.
    pub fn is_linear(self) -> bool {
        self.program().linear
    }

    /// Pixels, or `None` when it has a percentage.
    pub fn to_px(self, ctx: &LengthCtx) -> Option<f32> {
        let p = self.program();
        (!p.percent).then(|| p.eval(|l| l.to_px(ctx).unwrap_or(0.0)))
    }

    /// Pixels, with percentages of `basis`.
    pub fn resolve(self, basis: f32, ctx: &LengthCtx) -> f32 {
        self.program().eval(|l| l.resolve(basis, ctx))
    }

    /// Freeze relative units for explicit inheritance, retaining percentage expressions.
    pub(crate) fn computed(self, ctx: &LengthCtx) -> Length {
        let ops = self
            .program()
            .ops
            .iter()
            .map(|op| match *op {
                Op::Len(l) => Op::Len(l.to_px(ctx).map_or(l, Length::Px)),
                other => other,
            })
            .collect();
        simplify(ops).expect("resolving units preserves a valid length expression")
    }

    /// `max(0, self)`, for properties that can't be negative: CSS clamps a calc there rather than reject it.
    pub(crate) fn at_least_zero(self) -> Option<Length> {
        let p = self.program();
        let mut ops = Vec::with_capacity(p.ops.len() + 2);
        ops.push(Op::Num(0.0));
        ops.extend_from_slice(&p.ops);
        ops.push(Op::Max(2));
        intern(ops)
    }
}

const CHUNK: usize = 256;
const CHUNKS: usize = 256;

/// Every interned program, by [`Calc`]: chunks that are only ever added, so that reading one takes no lock.
static TABLE: [OnceLock<Box<[OnceLock<Program>]>>; CHUNKS] = [const { OnceLock::new() }; CHUNKS];

/// What's in [`TABLE`], by the programs' ops written as bits.
static INTERNED: LazyLock<Mutex<FastMap<Box<[u32]>, u32>>> = LazyLock::new(Mutex::default);

/// What a value in an expression is.
#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Number,
    Length,
}

/// What a math function comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    Number(f32),
    Length(Length),
}

/// Whether `name` is a math function this parses.
pub(crate) fn is_math(name: &str) -> bool {
    ["calc", "min", "max", "clamp"]
        .iter()
        .any(|f| name.eq_ignore_ascii_case(f))
}

/// Parses a math function, next in `i`. `None` (with `i` anywhere) when it isn't one or doesn't parse.
pub(crate) fn parse(i: &mut Input<'_, '_>) -> Option<Value> {
    let Some(Tok::Function(name)) = i.next() else {
        return None;
    };
    let args = i.args()?;
    let mut p = Parser::default();
    let ty = p.function(name, args)?;
    (p.most <= DEPTH).then_some(())?;
    match ty {
        Ty::Number => Some(Value::Number(finite(run(&p.ops, |_| 0.0)))),
        Ty::Length => simplify(p.ops).map(Value::Length),
    }
}

fn run(ops: &[Op], leaf: impl Fn(Length) -> f32) -> f32 {
    let p = Program {
        ops: ops.into(),
        percent: false,
        viewport: false,
        linear: false,
    };
    p.eval(leaf)
}

/// The units a linear expression is a sum of, each a term.
const UNITS: usize = 10;

fn unit(l: Length) -> (usize, f32) {
    match l {
        Length::Px(v) => (0, v),
        Length::Percent(v) => (1, v),
        Length::Em(v) => (2, v),
        Length::Rem(v) => (3, v),
        Length::Vw(v) => (4, v),
        Length::Vh(v) => (5, v),
        Length::Vmin(v) => (6, v),
        Length::Vmax(v) => (7, v),
        Length::Lh(v) => (8, v),
        Length::Rlh(v) => (9, v),
        Length::Calc(_) => unreachable!("a program's lengths aren't calcs"),
    }
}

fn of_unit(u: usize, v: f32) -> Length {
    [
        Length::Px,
        Length::Percent,
        Length::Em,
        Length::Rem,
        Length::Vw,
        Length::Vh,
        Length::Vmin,
        Length::Vmax,
        Length::Lh,
        Length::Rlh,
    ][u](v)
}

/// A length expression as a length: one unit if it comes to that, else interned.
fn simplify(ops: Vec<Op>) -> Option<Length> {
    let linear = !ops.iter().any(|op| matches!(op, Op::Min(_) | Op::Max(_) | Op::Clamp));
    if !linear {
        // Absolute lengths alone come to pixels.
        if ops
            .iter()
            .all(|op| !matches!(op, Op::Len(l) if !matches!(l, Length::Px(_))))
        {
            return Some(Length::Px(finite(run(&ops, |l| unit(l).1))));
        }
        return intern(ops);
    }
    // A linear expression is a sum of one term for each unit: each term is what it comes to with that unit 1 and
    // the others 0.
    let mut terms = Vec::new();
    for u in 0..UNITS {
        if !ops.iter().any(|op| matches!(*op, Op::Len(l) if unit(l).0 == u)) {
            continue;
        }
        let c = finite(run(&ops, |l| {
            let (k, v) = unit(l);
            if k == u { v } else { 0.0 }
        }));
        if c != 0.0 {
            terms.push(of_unit(u, c));
        }
    }
    match terms[..] {
        [] => Some(Length::ZERO),
        [l] => Some(l),
        _ => {
            let mut ops = Vec::with_capacity(terms.len() * 2);
            for (k, l) in terms.into_iter().enumerate() {
                ops.push(Op::Len(l));
                if k > 0 {
                    ops.push(Op::Add);
                }
            }
            intern(ops)
        }
    }
}

/// The [`Calc`] of `ops`, interned; `None` once the table is full.
fn intern(ops: Vec<Op>) -> Option<Length> {
    let mut key = Vec::with_capacity(ops.len() * 2);
    for op in &ops {
        let (tag, v) = match *op {
            Op::Len(l) => {
                let (u, v) = unit(l);
                (u as u32, v)
            }
            Op::Num(v) => (16, v),
            Op::Add => (17, 0.0),
            Op::Sub => (18, 0.0),
            Op::Mul => (19, 0.0),
            Op::Div => (20, 0.0),
            Op::Min(k) => (21 + 256 * k as u32, 0.0),
            Op::Max(k) => (22 + 256 * k as u32, 0.0),
            Op::Clamp => (23, 0.0),
        };
        key.extend([tag, v.to_bits()]);
    }
    let mut interned = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&id) = interned.get(&key[..]) {
        return Some(Length::Calc(Calc(id)));
    }
    let id = interned.len();
    if id >= CHUNK * CHUNKS {
        return None;
    }
    let program = Program {
        percent: ops.iter().any(|op| matches!(op, Op::Len(Length::Percent(_)))),
        viewport: ops.iter().any(|op| {
            matches!(
                op,
                Op::Len(Length::Vw(_) | Length::Vh(_) | Length::Vmin(_) | Length::Vmax(_))
            )
        }),
        linear: !ops.iter().any(|op| matches!(op, Op::Min(_) | Op::Max(_) | Op::Clamp)),
        ops: ops.into(),
    };
    let chunk = TABLE[id / CHUNK].get_or_init(|| (0..CHUNK).map(|_| OnceLock::new()).collect());
    if chunk[id % CHUNK].set(program).is_err() {
        return None;
    }
    interned.insert(key.into(), id as u32);
    Some(Length::Calc(Calc(id as u32)))
}

#[derive(Default)]
struct Parser {
    ops: Vec<Op>,
    depth: usize,
    most: usize,
    nesting: u32,
}

impl Parser {
    fn push(&mut self, op: Op) {
        match op {
            Op::Len(_) | Op::Num(_) => {
                self.depth += 1;
                self.most = self.most.max(self.depth);
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div => self.depth -= 1,
            Op::Min(k) | Op::Max(k) => self.depth -= k as usize - 1,
            Op::Clamp => self.depth -= 2,
        }
        self.ops.push(op);
    }

    /// A math function's arguments.
    fn function(&mut self, name: &str, mut args: Input<'_, '_>) -> Option<Ty> {
        self.nesting += 1;
        if self.nesting > NESTING {
            return None;
        }
        let ty = if name.eq_ignore_ascii_case("calc") {
            let ty = self.sum(&mut args)?;
            args.at_end().then_some(ty)?
        } else {
            let (mut n, mut ty) = (0u8, None);
            while !args.at_end() {
                let mut part = args.until_comma();
                let t = self.sum(&mut part)?;
                if !part.at_end() || ty.is_some_and(|ty| ty != t) || n == u8::MAX {
                    return None;
                }
                (n, ty) = (n + 1, Some(t));
            }
            let op = match lowercase(name).as_str() {
                "min" if n > 0 => Op::Min(n),
                "max" if n > 0 => Op::Max(n),
                "clamp" if n == 3 => Op::Clamp,
                _ => return None,
            };
            self.push(op);
            ty?
        };
        self.nesting -= 1;
        Some(ty)
    }

    fn sum(&mut self, i: &mut Input<'_, '_>) -> Option<Ty> {
        let ty = self.product(i)?;
        loop {
            let op = match i.peek() {
                Some(Tok::Delim('+')) => Op::Add,
                Some(Tok::Delim('-')) => Op::Sub,
                _ => return Some(ty),
            };
            i.next();
            if self.product(i)? != ty {
                return None;
            }
            self.push(op);
        }
    }

    fn product(&mut self, i: &mut Input<'_, '_>) -> Option<Ty> {
        let mut ty = self.value(i)?;
        loop {
            match i.peek() {
                Some(Tok::Delim('*')) => {
                    i.next();
                    let t = self.value(i)?;
                    if ty == Ty::Length && t == Ty::Length {
                        return None;
                    }
                    self.push(Op::Mul);
                    if t == Ty::Length {
                        ty = Ty::Length;
                    }
                }
                Some(Tok::Delim('/')) => {
                    i.next();
                    if self.value(i)? != Ty::Number {
                        return None;
                    }
                    self.push(Op::Div);
                }
                _ => return Some(ty),
            }
        }
    }

    fn value(&mut self, i: &mut Input<'_, '_>) -> Option<Ty> {
        match i.next()? {
            Tok::Number(v) => {
                self.push(Op::Num(v));
                Some(Ty::Number)
            }
            Tok::Percentage(v) => {
                self.push(Op::Len(Length::Percent(v)));
                Some(Ty::Length)
            }
            Tok::Dimension(v, u) => {
                self.push(Op::Len(dimension(v, u)?));
                Some(Ty::Length)
            }
            Tok::Ident(s) => {
                let v = match lowercase(s).as_str() {
                    "pi" => std::f32::consts::PI,
                    "e" => std::f32::consts::E,
                    "infinity" => f32::INFINITY,
                    "-infinity" => f32::NEG_INFINITY,
                    _ => return None,
                };
                self.push(Op::Num(v));
                Some(Ty::Number)
            }
            Tok::LParen => {
                let mut inner = i.args()?;
                self.nesting += 1;
                if self.nesting > NESTING {
                    return None;
                }
                let ty = self.sum(&mut inner)?;
                self.nesting -= 1;
                inner.at_end().then_some(ty)
            }
            Tok::Function(name) if is_math(name) => {
                let args = i.args()?;
                self.function(name, args)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::tokenize;

    fn parse_str(s: &str) -> Option<Value> {
        let toks = tokenize(s);
        let mut i = Input::new(&toks);
        let v = parse(&mut i)?;
        i.at_end().then_some(v)
    }

    fn len(s: &str) -> Length {
        match parse_str(s) {
            Some(Value::Length(l)) => l,
            v => panic!("{s}: {v:?}"),
        }
    }

    const CTX: LengthCtx = LengthCtx {
        font_size: 20.0,
        line_height: 30.0,
        root_font_size: 16.0,
        root_line_height: 24.0,
        viewport: (800.0, 600.0),
    };

    #[test]
    fn single_units_fold() {
        assert_eq!(len("calc(2 * 1.5em)"), Length::Em(3.0));
        assert_eq!(len("calc(1in - 16px)"), Length::Px(80.0));
        assert_eq!(len("calc((100% - 10%) / 3)"), Length::Percent(30.0));
        assert_eq!(len("calc(10px - 10px)"), Length::ZERO);
        assert_eq!(len("max(1px, 2mm)"), Length::Px(2.0 * 96.0 / 25.4));
        assert_eq!(len("calc(100vw * 2 / 4)"), Length::Vw(50.0));
    }

    #[test]
    fn numbers_fold() {
        assert_eq!(parse_str("calc(1 + 2 * 3)"), Some(Value::Number(7.0)));
        assert_eq!(parse_str("min(3, 1, 2)"), Some(Value::Number(1.0)));
        assert_eq!(parse_str("clamp(0, 5, 1)"), Some(Value::Number(1.0)));
    }

    #[test]
    fn mixed_units_resolve() {
        let l = len("calc(50% + 1em - 4px)");
        assert!(matches!(l, Length::Calc(c) if c.has_percent() && c.is_linear()));
        assert_eq!(l.resolve(200.0, &CTX), 100.0 + 20.0 - 4.0);
        assert_eq!(l.to_px(&CTX), None);
        assert_eq!(len("calc(1em + 50% - 4px)"), l, "terms are kept in one order");
        let v = len("calc(100vh - 2rem)");
        assert_eq!(v.to_px(&CTX), Some(600.0 - 32.0));
        assert!(matches!(v, Length::Calc(c) if c.uses_viewport()));
        assert_eq!(len("calc(2lh + 1rlh)").to_px(&CTX), Some(84.0));
    }

    #[test]
    fn min_max_clamp_resolve() {
        let l = len("min(100%, 30em)");
        assert_eq!(l.resolve(400.0, &CTX), 400.0);
        assert_eq!(l.resolve(1000.0, &CTX), 600.0);
        let c = len("clamp(1rem, 2.5vw, 2rem)");
        assert_eq!(c.to_px(&CTX), Some(20.0));
        assert_eq!(
            c.to_px(&LengthCtx {
                viewport: (100.0, 100.0),
                ..CTX
            }),
            Some(16.0)
        );
        assert_eq!(
            c.to_px(&LengthCtx {
                viewport: (4000.0, 100.0),
                ..CTX
            }),
            Some(32.0)
        );
        assert_eq!(len("max(10px, calc(50% - 1em), 2vw)").resolve(100.0, &CTX), 30.0);
    }

    #[test]
    fn wrong_types_and_syntax_fail() {
        for s in [
            "calc(1px * 2px)",
            "calc(1px / 2px)",
            "calc(1px + 2)",
            "calc(1px 2px)",
            "calc()",
            "min()",
            "clamp(1px, 2px)",
            "calc(1px + )",
            "min(1px, 2)",
            "calc(1foo)",
        ] {
            assert_eq!(parse_str(s), None, "{s}");
        }
        assert_eq!(parse_str("calc(1)"), Some(Value::Number(1.0)));
    }

    #[test]
    fn deep_nesting_fails_without_overflowing() {
        let deep = format!("{}1px{}", "calc(".repeat(200), ")".repeat(200));
        assert_eq!(parse_str(&deep), None);
        let wide = format!("calc({})", vec!["(1px + "; 40].concat() + "1px" + &")".repeat(40));
        assert_eq!(parse_str(&wide), None);
    }

    #[test]
    fn divide_by_zero_is_finite() {
        assert_eq!(len("calc(1px / 0)"), Length::Px(1e9));
        assert_eq!(len("calc(50% + 1px / 0)").resolve(100.0, &CTX), 1e9);
    }

    #[test]
    fn at_least_zero_clamps() {
        let Length::Calc(c) = len("calc(50% - 20px)") else {
            panic!()
        };
        let l = c.at_least_zero().unwrap();
        assert_eq!(l.resolve(10.0, &CTX), 0.0);
        assert_eq!(l.resolve(100.0, &CTX), 30.0);
    }
}
