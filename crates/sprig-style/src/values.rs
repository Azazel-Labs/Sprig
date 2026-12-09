//! Value types and their parsers.

use std::sync::Arc;

pub use crate::calc::Calc;
use crate::calc::{self, Value};
use crate::token::{Tok, Token, lowercase};

/// A length as written. Computed styles keep lengths in this form: relative units resolve against the element's own
/// font size and line height, the root's, or the viewport at layout and paint, through [`LengthCtx`].
///
/// Absolute units (`cm`, `mm`, `Q`, `in`, `pt`, `pc`) are pixels once parsed, at 96 to the inch. The small, large
/// and dynamic viewport units (`svh`, `lvw`, `dvmin` and so on) are the viewport's, which doesn't change with
/// browser chrome here, and so are the logical ones (`vi`, `vb`) in horizontal writing. Container units (`cqw` and
/// so on) are the viewport's too, as CSS has them with no container to query. `ex` and `ch` are half an `em`,
/// `cap` 0.7 of one and `ic` one, as CSS has them when the font doesn't say (and their root forms, `rex` and so
/// on, the same of a `rem`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Px(f32),
    Percent(f32),
    Em(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
    /// Of the element's line height.
    Lh(f32),
    /// Of the root's line height.
    Rlh(f32),
    /// `calc()`, `min()`, `max()` or `clamp()` of more than one unit.
    Calc(Calc),
}

impl Length {
    pub const ZERO: Length = Length::Px(0.0);

    /// Pixels, or `None` for a percentage (which only the caller can resolve), or a calc with one.
    #[inline]
    pub fn to_px(self, ctx: &LengthCtx) -> Option<f32> {
        Some(match self {
            Length::Px(v) => v,
            Length::Percent(_) => return None,
            Length::Em(v) => v * ctx.font_size,
            Length::Rem(v) => v * ctx.root_font_size,
            Length::Vw(v) => v * ctx.viewport.0 / 100.0,
            Length::Vh(v) => v * ctx.viewport.1 / 100.0,
            Length::Vmin(v) => v * ctx.viewport.0.min(ctx.viewport.1) / 100.0,
            Length::Vmax(v) => v * ctx.viewport.0.max(ctx.viewport.1) / 100.0,
            Length::Lh(v) => v * ctx.line_height,
            Length::Rlh(v) => v * ctx.root_line_height,
            Length::Calc(c) => return c.to_px(ctx),
        })
    }

    /// Pixels, with percentages of `basis`.
    #[inline]
    pub fn resolve(self, basis: f32, ctx: &LengthCtx) -> f32 {
        match self {
            Length::Percent(p) => p * basis / 100.0,
            Length::Calc(c) => c.resolve(basis, ctx),
            l => l.to_px(ctx).unwrap_or(0.0),
        }
    }

    /// Whether it's a percentage, or a calc with one.
    pub fn has_percent(self) -> bool {
        match self {
            Length::Percent(_) => true,
            Length::Calc(c) => c.has_percent(),
            _ => false,
        }
    }

    /// Whether it depends on the viewport's size.
    pub fn uses_viewport(self) -> bool {
        match self {
            Length::Vw(_) | Length::Vh(_) | Length::Vmin(_) | Length::Vmax(_) => true,
            Length::Calc(c) => c.uses_viewport(),
            _ => false,
        }
    }
}

/// What relative lengths resolve against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LengthCtx {
    pub font_size: f32,
    /// The element's line height in pixels, for `lh`.
    pub line_height: f32,
    pub root_font_size: f32,
    /// The root's line height in pixels, for `rlh`.
    pub root_line_height: f32,
    pub viewport: (f32, f32),
}

/// The root element's sizes, which root-relative lengths (`rem`, `rlh`) are of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Root {
    pub font_size: f32,
    pub line_height: f32,
}

impl Default for Root {
    fn default() -> Self {
        Root {
            font_size: 16.0,
            line_height: 16.0 * crate::computed::NORMAL_LINE_HEIGHT,
        }
    }
}

/// The length `v` `unit`s is (ASCII case-insensitive), or `None` for a unit that isn't a length's.
pub(crate) fn dimension(v: f32, unit: &str) -> Option<Length> {
    let mut buf = [0u8; 6];
    let bytes = unit.as_bytes();
    if bytes.len() > buf.len() {
        return None;
    }
    let buf = &mut buf[..bytes.len()];
    buf.copy_from_slice(bytes);
    buf.make_ascii_lowercase();
    Some(match &*buf {
        b"px" => Length::Px(v),
        b"em" => Length::Em(v),
        b"rem" => Length::Rem(v),
        b"ex" | b"ch" => Length::Em(v * 0.5),
        b"rex" | b"rch" => Length::Rem(v * 0.5),
        b"cap" => Length::Em(v * 0.7),
        b"rcap" => Length::Rem(v * 0.7),
        b"ic" => Length::Em(v),
        b"ric" => Length::Rem(v),
        b"lh" => Length::Lh(v),
        b"rlh" => Length::Rlh(v),
        b"vw" | b"svw" | b"lvw" | b"dvw" | b"vi" | b"svi" | b"lvi" | b"dvi" | b"cqw" | b"cqi" => Length::Vw(v),
        b"vh" | b"svh" | b"lvh" | b"dvh" | b"vb" | b"svb" | b"lvb" | b"dvb" | b"cqh" | b"cqb" => Length::Vh(v),
        b"vmin" | b"svmin" | b"lvmin" | b"dvmin" | b"cqmin" => Length::Vmin(v),
        b"vmax" | b"svmax" | b"lvmax" | b"dvmax" | b"cqmax" => Length::Vmax(v),
        b"in" => Length::Px(v * 96.0),
        b"cm" => Length::Px(v * 96.0 / 2.54),
        b"mm" => Length::Px(v * 96.0 / 25.4),
        b"q" => Length::Px(v * 96.0 / 101.6),
        b"pt" => Length::Px(v * 4.0 / 3.0),
        b"pc" => Length::Px(v * 16.0),
        _ => return None,
    })
}

/// A width, height, min or max size, or flex basis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Auto,
    /// `none`, for max sizes.
    None,
    Length(Length),
    MinContent,
    MaxContent,
    FitContent,
    /// As wide or high as the space it's in, less its margins.
    Stretch,
    /// `content`, for flex bases only: the item's content size, ignoring its width or height.
    Content,
}

/// A margin or inset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LengthAuto {
    Auto,
    Length(Length),
}

/// A color in sRGB, components 0 to 1, alpha not premultiplied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    pub fn from_hex(rgb: u32) -> Color {
        let c = |s: u32| ((rgb >> s) & 0xff) as f32 / 255.0;
        Color::rgba(c(16), c(8), c(0), 1.0)
    }

    #[inline]
    pub fn is_transparent(self) -> bool {
        self.a <= 0.0
    }

    /// `#rrggbb` or `#rrggbbaa`.
    pub fn to_hex(self) -> String {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.a >= 1.0 {
            format!("#{:02x}{:02x}{:02x}", b(self.r), b(self.g), b(self.b))
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", b(self.r), b(self.g), b(self.b), b(self.a))
        }
    }

    #[inline]
    pub fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
}

/// One function of a `transform` list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformFn {
    /// Percentages are of the element's border box.
    Translate(Length, Length),
    Scale(f32, f32),
    /// Degrees, clockwise.
    Rotate(f32),
    /// Degrees.
    Skew(f32, f32),
    /// `[a, b, c, d, e, f]`: x' = a x + c y + e, y' = b x + d y + f.
    Matrix([f32; 6]),
}

/// A `transform` value: `none`, or functions applied left to right as written (the first is outermost).
pub fn transform_list<'t, 'a>(i: &mut Input<'t, 'a>) -> Option<Arc<[TransformFn]>> {
    if i.eat_ident("none") {
        return Some(Arc::new([]));
    }
    // Most lists are a few functions long: they're gathered here, and only a longer one spills into `more`.
    let mut few = [TransformFn::Scale(1.0, 1.0); 8];
    let mut n = 0;
    let mut more = Vec::new();
    while let Some(Tok::Function(name)) = i.peek() {
        i.next();
        let mut a = i.args()?;
        // No function takes more than six arguments.
        let mut all = [const { Input::new(&[]) }; 6];
        let mut count = 0;
        while !a.at_end() {
            *all.get_mut(count)? = a.until_comma();
            count += 1;
        }
        let args = &all[..count];
        // Each argument is one whole value.
        fn whole<'t, 'a, T>(mut i: Input<'t, 'a>, f: impl FnOnce(&mut Input<'t, 'a>) -> Option<T>) -> Option<T> {
            let v = f(&mut i)?;
            i.at_end().then_some(v)
        }
        let num = |i: &Input<'t, 'a>| whole(i.clone(), Input::number);
        let len = |i: &Input<'t, 'a>| whole(i.clone(), Input::length);
        let angle = |i: &Input<'t, 'a>| whole(i.clone(), Input::angle);
        let scale = |i: &Input<'t, 'a>| {
            whole(i.clone(), |i| match i.peek()? {
                Tok::Percentage(p) => {
                    i.next();
                    Some(p / 100.0)
                }
                _ => i.number(),
            })
        };
        let f = match (lowercase(name).as_str(), args) {
            ("translate", [x]) => TransformFn::Translate(len(x)?, Length::ZERO),
            ("translate", [x, y]) => TransformFn::Translate(len(x)?, len(y)?),
            ("translatex", [x]) => TransformFn::Translate(len(x)?, Length::ZERO),
            ("translatey", [y]) => TransformFn::Translate(Length::ZERO, len(y)?),
            ("scale", [s]) => TransformFn::Scale(scale(s)?, scale(s)?),
            ("scale", [x, y]) => TransformFn::Scale(scale(x)?, scale(y)?),
            ("scalex", [x]) => TransformFn::Scale(scale(x)?, 1.0),
            ("scaley", [y]) => TransformFn::Scale(1.0, scale(y)?),
            ("rotate", [a]) => TransformFn::Rotate(angle(a)?),
            ("skew", [x]) => TransformFn::Skew(angle(x)?, 0.0),
            ("skew", [x, y]) => TransformFn::Skew(angle(x)?, angle(y)?),
            ("skewx", [x]) => TransformFn::Skew(angle(x)?, 0.0),
            ("skewy", [y]) => TransformFn::Skew(0.0, angle(y)?),
            ("matrix", [a, b, c, d, e, f]) => {
                TransformFn::Matrix([num(a)?, num(b)?, num(c)?, num(d)?, num(e)?, num(f)?])
            }
            _ => return None,
        };
        match few.get_mut(n) {
            Some(slot) => *slot = f,
            None => more.push(f),
        }
        n += 1;
    }
    match n {
        0 => None,
        n if n <= few.len() => Some(Arc::from(&few[..n])),
        _ => Some(few.iter().copied().chain(more).collect()),
    }
}

/// A color as written: `currentColor` resolves to the element's `color` when used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorValue {
    Color(Color),
    CurrentColor,
}

impl ColorValue {
    #[inline]
    pub fn resolve(self, current: Color) -> Color {
        match self {
            ColorValue::Color(c) => c,
            ColorValue::CurrentColor => current,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradientStop {
    pub color: ColorValue,
    /// Position along the gradient line; `None` spreads stops evenly between their neighbors.
    pub position: Option<Length>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GradientKind {
    /// Direction in degrees, CSS style: 0 points up, 90 right.
    Linear { angle: f32 },
    Radial {
        circle: bool,
        size: RadialSize,
        center: (Length, Length),
    },
    /// Around `center`, from `from` degrees, CSS style: 0 points up, 90 right. Its stops are at percentages of a
    /// turn, angles made percentages.
    Conic { from: f32, center: (Length, Length) },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
    /// The `repeating-` form: the stops, from the first to the last, repeat along the gradient both ways.
    pub repeating: bool,
}

/// One `background-image` layer: a gradient, or an image by its address.
#[derive(Clone, Debug, PartialEq)]
pub enum BgImage {
    Gradient(Gradient),
    /// The image a `url()` names, which a document loads by that name as it loads an `img`'s `src`. One that
    /// isn't loaded draws nothing.
    Url(Arc<str>),
}

/// One axis of a background layer's `background-repeat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BgRepeat {
    #[default]
    Repeat,
    NoRepeat,
    /// Repeated, the tile scaled so a whole number of them fit.
    Round,
}

/// A background layer's `background-size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BgSize {
    /// Width and height, `None` for `auto`.
    Size(Option<Length>, Option<Length>),
    Cover,
    Contain,
}

impl BgSize {
    pub const AUTO: BgSize = BgSize::Size(None, None);
}

/// The initial `background-position`: the top left corner.
pub const BG_ORIGIN: (Length, Length) = (Length::Percent(0.0), Length::Percent(0.0));

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    pub x: Length,
    pub y: Length,
    pub blur: Length,
    pub spread: Length,
    pub color: ColorValue,
}

/// One end of a grid track's size range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Breadth {
    Length(Length),
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackSize {
    MinMax(Breadth, Breadth),
    FitContent(Length),
}

impl TrackSize {
    /// A track given by one breadth: `1fr` means `minmax(auto, 1fr)`, anything else is both ends.
    pub fn single(b: Breadth) -> TrackSize {
        match b {
            Breadth::Fr(_) => TrackSize::MinMax(Breadth::Auto, b),
            b => TrackSize::MinMax(b, b),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repeat {
    Count(u16),
    AutoFill,
    AutoFit,
}

/// One entry of a track list: a track, tracks repeated, or the names of the line between two tracks.
#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Single(TrackSize),
    /// `repeat()`: its entries are [`Track::Single`] and [`Track::Names`] only.
    Repeat(Repeat, Vec<Track>),
    /// `[a b]`: names for the line here.
    Names(Arc<[Arc<str>]>),
}

/// A grid line: `auto`, a line number, `span n`, or one found by name.
#[derive(Clone, Debug, PartialEq)]
pub enum GridLine {
    Auto,
    Line(i16),
    Span(u16),
    Named(Arc<NamedLine>),
}

impl GridLine {
    /// The line a bare `<custom-ident>` names, if it's one: what the other half of `grid-row`, `grid-column` and
    /// `grid-area` copies when left out.
    pub fn ident(&self) -> Option<&GridLine> {
        match self {
            GridLine::Named(n) if n.index == 0 && !n.span => Some(self),
            _ => None,
        }
    }
}

/// A grid line found by name: the `index`th line named `name` (the first when 0, counting back from the end when
/// negative), or with `span`, the `index`th such line from the item's other edge.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedLine {
    pub name: Arc<str>,
    pub index: i16,
    pub span: bool,
}

/// `grid-template-areas`: its size in cells, and each named area's lines, numbered from 1, each end the line past
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct GridAreas {
    pub rows: u16,
    pub columns: u16,
    pub areas: Vec<GridArea>,
}

/// A named area of [`GridAreas`].
#[derive(Clone, Debug, PartialEq)]
pub struct GridArea {
    pub name: Arc<str>,
    pub row_start: u16,
    pub row_end: u16,
    pub column_start: u16,
    pub column_end: u16,
}

impl<'a> Iterator for Input<'_, 'a> {
    type Item = Tok<'a>;

    fn next(&mut self) -> Option<Tok<'a>> {
        let t = self.peek()?;
        self.pos += 1;
        Some(t)
    }
}

/// The token stream of one value, whitespace skipped.
#[derive(Clone)]
pub struct Input<'t, 'a> {
    toks: &'t [Token<'a>],
    pos: usize,
}

impl<'t, 'a> Input<'t, 'a> {
    pub const fn new(toks: &'t [Token<'a>]) -> Self {
        Input { toks, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.toks.len() && self.toks[self.pos].tok == Tok::Whitespace {
            self.pos += 1;
        }
    }

    pub fn peek(&mut self) -> Option<Tok<'a>> {
        self.skip_ws();
        self.toks.get(self.pos).map(|t| t.tok)
    }

    pub fn at_end(&mut self) -> bool {
        self.peek().is_none()
    }

    /// Consumes `tok` if it's next.
    pub fn eat(&mut self, tok: Tok<'_>) -> bool {
        if self.peek() == Some(tok) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Consumes the identifier `name` (ASCII case-insensitive) if it's next.
    pub fn eat_ident(&mut self, name: &str) -> bool {
        match self.peek() {
            Some(Tok::Ident(s)) if s.eq_ignore_ascii_case(name) => {
                self.pos += 1;
                true
            }
            _ => false,
        }
    }

    pub fn ident(&mut self) -> Option<&'a str> {
        match self.peek()? {
            Tok::Ident(s) => {
                self.pos += 1;
                Some(s)
            }
            _ => None,
        }
    }

    /// After a [`Tok::Function`]: its arguments, up to the matching `)`, which is consumed.
    pub fn args(&mut self) -> Option<Input<'t, 'a>> {
        let start = self.pos;
        let mut depth = 0;
        while self.pos < self.toks.len() {
            match self.toks[self.pos].tok {
                Tok::Function(_) | Tok::LParen => depth += 1,
                Tok::RParen if depth == 0 => {
                    let inner = Input::new(&self.toks[start..self.pos]);
                    self.pos += 1;
                    return Some(inner);
                }
                Tok::RParen => depth -= 1,
                _ => {}
            }
            self.pos += 1;
        }
        None
    }

    /// Splits off the tokens up to the next top-level comma (consumed) or the end.
    /// Whether the input's last token, wherever it's read up to, is a comma: a list can't end in one.
    pub fn ends_in_comma(&self) -> bool {
        matches!(self.toks.last(), Some(t) if t.tok == Tok::Comma)
    }

    pub fn until_comma(&mut self) -> Input<'t, 'a> {
        let start = self.pos;
        let mut depth = 0;
        while self.pos < self.toks.len() {
            match self.toks[self.pos].tok {
                Tok::Function(_) | Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::Comma if depth == 0 => {
                    let part = Input::new(&self.toks[start..self.pos]);
                    self.pos += 1;
                    return part;
                }
                _ => {}
            }
            self.pos += 1;
        }
        Input::new(&self.toks[start..self.pos])
    }

    /// Splits off the tokens up to the next top-level `/` (consumed) or the end.
    pub fn until_slash(&mut self) -> Input<'t, 'a> {
        let start = self.pos;
        let mut depth = 0;
        while self.pos < self.toks.len() {
            match self.toks[self.pos].tok {
                Tok::Function(_) | Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::Delim('/') if depth == 0 => {
                    let part = Input::new(&self.toks[start..self.pos]);
                    self.pos += 1;
                    return part;
                }
                _ => {}
            }
            self.pos += 1;
        }
        Input::new(&self.toks[start..self.pos])
    }

    /// A number, or a math function of numbers (`calc(1 / 3)`).
    pub fn number(&mut self) -> Option<f32> {
        match self.peek()? {
            Tok::Number(v) => {
                self.pos += 1;
                Some(v)
            }
            Tok::Function(f) if calc::is_math(f) => match self.math()? {
                Value::Number(v) => Some(v),
                Value::Length(_) => None,
            },
            _ => None,
        }
    }

    /// A math function, next; `None`, with nothing consumed, if it doesn't parse.
    fn math(&mut self) -> Option<Value> {
        let save = self.pos;
        let v = calc::parse(self);
        if v.is_none() {
            self.pos = save;
        }
        v
    }

    /// Whether a math function is next.
    pub(crate) fn at_math(&mut self) -> bool {
        matches!(self.peek(), Some(Tok::Function(f)) if calc::is_math(f))
    }

    /// A length or percentage, in any unit, or a math function of them (`calc()`, `min()`, `max()`, `clamp()`);
    /// unitless zero counts.
    pub fn length(&mut self) -> Option<Length> {
        let l = match self.peek()? {
            Tok::Number(0.0) => Length::Px(0.0),
            Tok::Percentage(v) => Length::Percent(v),
            Tok::Dimension(v, unit) => dimension(v, unit)?,
            Tok::Function(f) if calc::is_math(f) => {
                let save = self.pos;
                return match self.math()? {
                    Value::Length(l) => Some(l),
                    Value::Number(_) => {
                        self.pos = save;
                        None
                    }
                };
            }
            _ => return None,
        };
        self.pos += 1;
        Some(l)
    }

    /// A length without percentages.
    pub fn length_no_percent(&mut self) -> Option<Length> {
        let save = self.pos;
        match self.length() {
            Some(Length::Percent(_)) => {
                self.pos = save;
                None
            }
            l => l,
        }
    }

    pub fn length_auto(&mut self) -> Option<LengthAuto> {
        if self.eat_ident("auto") {
            return Some(LengthAuto::Auto);
        }
        self.length().map(LengthAuto::Length)
    }

    pub fn size(&mut self, allow_none: bool) -> Option<Size> {
        if let Some(l) = self.length() {
            return Some(Size::Length(l));
        }
        let save = self.pos;
        let s = match lowercase(self.ident()?).as_str() {
            "auto" if !allow_none => Size::Auto,
            "none" if allow_none => Size::None,
            "min-content" => Size::MinContent,
            "max-content" => Size::MaxContent,
            "fit-content" => Size::FitContent,
            "stretch" => Size::Stretch,
            _ => {
                self.pos = save;
                return None;
            }
        };
        Some(s)
    }

    /// An angle in degrees.
    pub fn angle(&mut self) -> Option<f32> {
        let a = match self.peek()? {
            Tok::Number(0.0) => 0.0,
            Tok::Dimension(v, unit) => match lowercase(unit).as_str() {
                "deg" => v,
                "rad" => v.to_degrees(),
                "turn" => v * 360.0,
                "grad" => v * 0.9,
                _ => return None,
            },
            _ => return None,
        };
        self.pos += 1;
        Some(a)
    }

    pub fn color(&mut self) -> Option<ColorValue> {
        let save = self.pos;
        let c = match self.next()? {
            Tok::Hash(h) => hex_color(h).map(ColorValue::Color),
            Tok::Ident(name) if name.eq_ignore_ascii_case("currentcolor") => Some(ColorValue::CurrentColor),
            Tok::Ident(name) if name.eq_ignore_ascii_case("transparent") => Some(ColorValue::Color(Color::TRANSPARENT)),
            Tok::Ident(name) => named_color(&lowercase(name)).map(|c| ColorValue::Color(Color::from_hex(c))),
            Tok::Function(f) => {
                let f = lowercase(f);
                let args = self.args();
                match (f.as_str(), args) {
                    ("rgb" | "rgba", Some(mut a)) => rgb_function(&mut a).map(ColorValue::Color),
                    ("hsl" | "hsla", Some(mut a)) => hsl_function(&mut a).map(ColorValue::Color),
                    _ => None,
                }
            }
            _ => None,
        };
        if c.is_none() {
            self.pos = save;
        }
        c
    }
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn hex_color(h: &str) -> Option<Color> {
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let d = |i: usize, n: usize| u32::from_str_radix(&h[i..i + n], 16).ok();
    let (r, g, b, a) = match h.len() {
        3 | 4 => {
            let x = |i| d(i, 1).map(|v| v * 17);
            (x(0)?, x(1)?, x(2)?, if h.len() == 4 { x(3)? } else { 255 })
        }
        6 | 8 => (d(0, 2)?, d(2, 2)?, d(4, 2)?, if h.len() == 8 { d(6, 2)? } else { 255 }),
        _ => return None,
    };
    Some(Color::rgba(
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ))
}

/// The arguments of a color function, comma- or space-separated, with an optional `/ alpha`.
fn color_args(a: &mut Input<'_, '_>) -> Option<(Vec<Tok<'static>>, Option<f32>)> {
    let mut parts = Vec::new();
    let mut alpha = None;
    while let Some(t) = a.next() {
        match t {
            Tok::Comma => {}
            Tok::Delim('/') => {
                alpha = Some(match a.next()? {
                    Tok::Number(v) => v,
                    Tok::Percentage(p) => p / 100.0,
                    _ => return None,
                });
            }
            Tok::Number(v) => parts.push(Tok::Number(v)),
            Tok::Percentage(v) => parts.push(Tok::Percentage(v)),
            Tok::Dimension(v, u) if u.eq_ignore_ascii_case("deg") => parts.push(Tok::Number(v)),
            _ => return None,
        }
    }
    if parts.len() == 4 && alpha.is_none() {
        alpha = Some(match parts.pop()? {
            Tok::Number(v) => v,
            Tok::Percentage(p) => p / 100.0,
            _ => return None,
        });
    }
    (parts.len() == 3).then_some((parts, alpha))
}

fn rgb_function(a: &mut Input<'_, '_>) -> Option<Color> {
    let (parts, alpha) = color_args(a)?;
    let ch = |t: &Tok<'_>| match *t {
        Tok::Number(v) => v / 255.0,
        Tok::Percentage(p) => p / 100.0,
        _ => 0.0,
    };
    Some(Color::rgba(
        ch(&parts[0]).clamp(0.0, 1.0),
        ch(&parts[1]).clamp(0.0, 1.0),
        ch(&parts[2]).clamp(0.0, 1.0),
        alpha.unwrap_or(1.0).clamp(0.0, 1.0),
    ))
}

fn hsl_function(a: &mut Input<'_, '_>) -> Option<Color> {
    let (parts, alpha) = color_args(a)?;
    let v = |t: &Tok<'_>| match *t {
        Tok::Number(v) | Tok::Percentage(v) => v,
        _ => 0.0,
    };
    let h = v(&parts[0]).rem_euclid(360.0) / 360.0;
    let s = (v(&parts[1]) / 100.0).clamp(0.0, 1.0);
    let l = (v(&parts[2]) / 100.0).clamp(0.0, 1.0);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Some(Color::rgba(
        hue(h + 1.0 / 3.0),
        hue(h),
        hue(h - 1.0 / 3.0),
        alpha.unwrap_or(1.0).clamp(0.0, 1.0),
    ))
}

/// `linear-gradient(...)`, `radial-gradient(...)` or `conic-gradient(...)`, or a `repeating-` form, after its
/// function token.
pub fn gradient(name: &str, args: &mut Input<'_, '_>) -> Option<Gradient> {
    let name = lowercase(name);
    let (repeating, name) = match name.strip_prefix("repeating-") {
        Some(rest) => (true, rest),
        None => (false, name.as_str()),
    };
    let kind = match name {
        "linear-gradient" => {
            let mut head = args.until_comma();
            let angle = if let Some(a) = head.angle() {
                Some(a)
            } else if head.eat_ident("to") {
                let mut x = 0;
                let mut y = 0;
                while let Some(side) = head.ident() {
                    match lowercase(side).as_str() {
                        "left" => x = -1,
                        "right" => x = 1,
                        "top" => y = -1,
                        "bottom" => y = 1,
                        _ => return None,
                    }
                }
                Some(match (x, y) {
                    (0, -1) => 0.0,
                    (1, 0) => 90.0,
                    (0, 1) => 180.0,
                    (-1, 0) => 270.0,
                    (1, -1) => 45.0,
                    (1, 1) => 135.0,
                    (-1, 1) => 225.0,
                    (-1, -1) => 315.0,
                    _ => return None,
                })
            } else {
                None
            };
            match angle {
                Some(angle) if head.at_end() => GradientKind::Linear { angle },
                Some(_) => return None,
                None => {
                    // No direction: the first part was a stop; parse again from the start.
                    *args = Input::new(args.toks);
                    GradientKind::Linear { angle: 180.0 }
                }
            }
        }
        "radial-gradient" => {
            let save = args.pos;
            let mut head = args.until_comma();
            let mut circle = false;
            let mut size = RadialSize::FarthestCorner;
            let mut center = (Length::Percent(50.0), Length::Percent(50.0));
            let mut any = false;
            while let Some(t) = head.peek() {
                match t {
                    Tok::Ident(s) => {
                        head.next();
                        match lowercase(s).as_str() {
                            "circle" => circle = true,
                            "ellipse" => {}
                            "closest-side" => size = RadialSize::ClosestSide,
                            "closest-corner" => size = RadialSize::ClosestCorner,
                            "farthest-side" => size = RadialSize::FarthestSide,
                            "farthest-corner" => size = RadialSize::FarthestCorner,
                            "at" => center = position(&mut head)?,
                            _ => {
                                // Not a shape: it was a color stop.
                                any = false;
                                break;
                            }
                        }
                        any = true;
                    }
                    _ => {
                        any = false;
                        break;
                    }
                }
            }
            if !any {
                args.pos = save;
            }
            GradientKind::Radial { circle, size, center }
        }
        "conic-gradient" => {
            let save = args.pos;
            let mut head = args.until_comma();
            let mut from = 0.0;
            let mut center = (Length::Percent(50.0), Length::Percent(50.0));
            let mut any = false;
            if head.eat_ident("from") {
                from = head.angle()?;
                any = true;
            }
            if head.eat_ident("at") {
                center = position(&mut head)?;
                any = true;
            }
            if !any {
                args.pos = save;
            } else if !head.at_end() {
                return None;
            }
            GradientKind::Conic { from, center }
        }
        _ => return None,
    };
    let conic = matches!(kind, GradientKind::Conic { .. });
    // A conic stop is at an angle or a percentage of a turn; any other at a length or a percentage of the line.
    let at = |part: &mut Input<'_, '_>| -> Option<Length> {
        if !conic {
            return part.length();
        }
        if let Some(a) = part.angle() {
            return Some(Length::Percent(a / 3.6));
        }
        match part.peek()? {
            Tok::Percentage(v) => {
                part.next();
                Some(Length::Percent(v))
            }
            _ => None,
        }
    };
    let mut stops = Vec::new();
    while !args.at_end() {
        let mut part = args.until_comma();
        let color = part.color()?;
        let position = at(&mut part);
        let second = at(&mut part);
        if !part.at_end() {
            return None;
        }
        stops.push(GradientStop { color, position });
        if let Some(p) = second {
            stops.push(GradientStop {
                color,
                position: Some(p),
            });
        }
    }
    (stops.len() >= 2).then_some(Gradient { kind, stops, repeating })
}

/// A `<position>`: one or two of a length, `left`/`center`/`right`, `top`/`center`/`bottom`.
fn position(input: &mut Input<'_, '_>) -> Option<(Length, Length)> {
    let mut x = None;
    let mut y = None;
    for _ in 0..2 {
        if let Some(l) = input.length() {
            if x.is_none() {
                x = Some(l);
            } else {
                y = Some(l);
            }
            continue;
        }
        match input.ident().map(lowercase) {
            Some(s) if s == "left" => x = Some(Length::Percent(0.0)),
            Some(s) if s == "right" => x = Some(Length::Percent(100.0)),
            Some(s) if s == "top" => y = Some(Length::Percent(0.0)),
            Some(s) if s == "bottom" => y = Some(Length::Percent(100.0)),
            Some(s) if s == "center" => {
                if x.is_none() {
                    x = Some(Length::Percent(50.0));
                } else {
                    y = Some(Length::Percent(50.0));
                }
            }
            Some(_) => return None,
            None => break,
        }
    }
    Some((x.unwrap_or(Length::Percent(50.0)), y.unwrap_or(Length::Percent(50.0))))
}

/// A `box-shadow` list.
pub fn shadows(input: &mut Input<'_, '_>) -> Option<Arc<[Shadow]>> {
    shadow_list(input, false)
}

/// A `text-shadow` list: like `box-shadow`'s, without `inset` or a spread.
pub fn text_shadows(input: &mut Input<'_, '_>) -> Option<Arc<[Shadow]>> {
    shadow_list(input, true)
}

fn shadow_list(input: &mut Input<'_, '_>, text: bool) -> Option<Arc<[Shadow]>> {
    if input.eat_ident("none") {
        return input.at_end().then(|| Arc::from([]));
    }
    let mut out = Vec::new();
    while !input.at_end() {
        let mut part = input.until_comma();
        let mut inset = false;
        let mut color = None;
        let mut lengths = Vec::new();
        while !part.at_end() {
            if !text && part.eat_ident("inset") {
                inset = true;
            } else if let Some(l) = part.length_no_percent() {
                lengths.push(l);
            } else {
                color = Some(part.color()?);
            }
        }
        if !(2..=if text { 3 } else { 4 }).contains(&lengths.len()) {
            return None;
        }
        let get = |i: usize| lengths.get(i).copied().unwrap_or(Length::ZERO);
        out.push(Shadow {
            inset,
            x: get(0),
            y: get(1),
            blur: get(2),
            spread: get(3),
            color: color.unwrap_or(ColorValue::CurrentColor),
        });
    }
    Some(out.into())
}

fn breadth(input: &mut Input<'_, '_>) -> Option<Breadth> {
    if let Some(l) = input.length() {
        return Some(Breadth::Length(l));
    }
    match input.peek()? {
        Tok::Dimension(v, u) if u.eq_ignore_ascii_case("fr") => {
            input.next();
            Some(Breadth::Fr(v))
        }
        Tok::Ident(s) => {
            let b = match lowercase(s).as_str() {
                "auto" => Breadth::Auto,
                "min-content" => Breadth::MinContent,
                "max-content" => Breadth::MaxContent,
                _ => return None,
            };
            input.next();
            Some(b)
        }
        _ => None,
    }
}

fn track_size(input: &mut Input<'_, '_>) -> Option<TrackSize> {
    if let Some(Tok::Function(f)) = input.peek() {
        let f = lowercase(f);
        if f == "minmax" {
            input.next();
            let mut a = input.args()?;
            let min = breadth(&mut a.until_comma())?;
            let max = breadth(&mut a)?;
            return Some(TrackSize::MinMax(min, max));
        }
        if f == "fit-content" {
            input.next();
            let mut a = input.args()?;
            let l = a.length()?;
            return a.at_end().then_some(TrackSize::FitContent(l));
        }
    }
    // A length, which may be a math function.
    breadth(input).map(TrackSize::single)
}

/// A `grid-template-columns` or `-rows` track list (`none` is an empty list).
pub fn track_list(input: &mut Input<'_, '_>) -> Option<Vec<Track>> {
    if input.eat_ident("none") {
        return input.at_end().then(Vec::new);
    }
    let mut out = Vec::new();
    while !input.at_end() {
        track_list_entry(input, &mut out, true)?;
    }
    out.iter().any(|t| !matches!(t, Track::Names(_))).then_some(out)
}

/// The next entry of a track list onto `out`: a track, `[names]` (never two in a row), or with `repeat`,
/// `repeat()`.
fn track_list_entry(input: &mut Input<'_, '_>, out: &mut Vec<Track>, repeat: bool) -> Option<()> {
    match input.peek()? {
        Tok::LBracket => {
            if matches!(out.last(), Some(Track::Names(_))) {
                return None;
            }
            out.push(Track::Names(line_names(input)?));
        }
        Tok::Function(f) if repeat && f.eq_ignore_ascii_case("repeat") => {
            input.next();
            let mut a = input.args()?;
            let mut count = a.until_comma();
            let rep = match count.next()? {
                Tok::Number(n) if n >= 1.0 && n.fract() == 0.0 => Repeat::Count(n as u16),
                Tok::Ident(s) if s.eq_ignore_ascii_case("auto-fill") => Repeat::AutoFill,
                Tok::Ident(s) if s.eq_ignore_ascii_case("auto-fit") => Repeat::AutoFit,
                _ => return None,
            };
            if !count.at_end() {
                return None;
            }
            let mut inner = Vec::new();
            while !a.at_end() {
                track_list_entry(&mut a, &mut inner, false)?;
            }
            if !inner.iter().any(|t| matches!(t, Track::Single(_))) {
                return None;
            }
            out.push(Track::Repeat(rep, inner));
        }
        _ => out.push(Track::Single(track_size(input)?)),
    }
    Some(())
}

/// `[a b]`: the names of one grid line (none is allowed).
fn line_names(input: &mut Input<'_, '_>) -> Option<Arc<[Arc<str>]>> {
    if !input.eat(Tok::LBracket) {
        return None;
    }
    let mut names = Vec::new();
    while !input.eat(Tok::RBracket) {
        names.push(Arc::from(custom_ident(input.ident()?)?));
    }
    Some(names.into())
}

/// A name a grid line or area can have: an identifier other than `span`, `auto` and the CSS-wide keywords.
fn custom_ident(s: &str) -> Option<&str> {
    let reserved = [
        "span",
        "auto",
        "initial",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "default",
    ];
    (!reserved.iter().any(|r| s.eq_ignore_ascii_case(r))).then_some(s)
}

/// `grid-template-areas`: `none`, or one string per row of cells, each cell an area's name or `.` (any run of
/// dots) for none, every row as long, and every name filling a rectangle.
pub fn grid_areas(input: &mut Input<'_, '_>) -> Option<Option<Arc<GridAreas>>> {
    if input.eat_ident("none") {
        return input.at_end().then_some(None);
    }
    let mut rows = Vec::new();
    while let Some(Tok::Str(s)) = input.peek() {
        input.next();
        rows.push(s);
    }
    (input.at_end() && !rows.is_empty()).then_some(())?;
    area_rows(&rows).map(|a| Some(Arc::new(a)))
}

/// The `grid-template` shorthand: `none`, `<rows> / <columns>`, or the rows as area strings, each with its line
/// names and height (`auto` if left out), then `/ <columns>` (no `auto-fill` or `auto-fit` there). Gives the rows,
/// the columns and the areas.
pub fn grid_template(input: &mut Input<'_, '_>) -> Option<GridTemplate> {
    if input.eat_ident("none") {
        return input.at_end().then(GridTemplate::default);
    }
    let mut rows_part = input.until_slash();
    if !rows_part.clone().any(|t| matches!(t, Tok::Str(_))) {
        let rows = track_list(&mut rows_part)?;
        let columns = track_list(input)?;
        return Some(GridTemplate {
            rows,
            columns,
            areas: None,
        });
    }
    let mut rows = Vec::new();
    let mut strings = Vec::new();
    loop {
        // Names after one row's height and before the next row's string name the same line.
        if rows_part.peek() == Some(Tok::LBracket) {
            let names = line_names(&mut rows_part)?;
            match rows.last_mut() {
                Some(Track::Names(before)) => *before = before.iter().chain(names.iter()).cloned().collect(),
                _ => rows.push(Track::Names(names)),
            }
        }
        let Some(Tok::Str(s)) = rows_part.next() else {
            return None;
        };
        strings.push(s);
        let size = match rows_part.peek() {
            None | Some(Tok::Str(_) | Tok::LBracket) => TrackSize::single(Breadth::Auto),
            Some(_) => track_size(&mut rows_part)?,
        };
        rows.push(Track::Single(size));
        if rows_part.peek() == Some(Tok::LBracket) {
            rows.push(Track::Names(line_names(&mut rows_part)?));
        }
        if rows_part.at_end() {
            break;
        }
    }
    let areas = area_rows(&strings)?;
    let columns = if input.at_end() {
        Vec::new()
    } else {
        let columns = track_list(input)?;
        let auto = |t: &Track| matches!(t, Track::Repeat(Repeat::AutoFill | Repeat::AutoFit, _));
        (!columns.iter().any(auto)).then_some(columns)?
    };
    Some(GridTemplate {
        rows,
        columns,
        areas: Some(Arc::new(areas)),
    })
}

/// What [`grid_template`] sets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridTemplate {
    pub rows: Vec<Track>,
    pub columns: Vec<Track>,
    pub areas: Option<Arc<GridAreas>>,
}

/// The areas `rows` (one string each) make: see [`grid_areas`].
pub fn area_rows(rows: &[&str]) -> Option<GridAreas> {
    let mut areas: Vec<GridArea> = Vec::new();
    let mut cells = Vec::new();
    let mut columns = None;
    for (r, row) in rows.iter().enumerate() {
        let r = u16::try_from(r + 1).ok()?;
        let mut c = 0u16;
        for cell in area_cells(row)? {
            c += 1;
            let Some(name) = cell else { continue };
            match areas.iter().position(|a| *a.name == *name) {
                Some(i) => {
                    let a = &mut areas[i];
                    a.row_end = r + 1;
                    a.column_start = a.column_start.min(c);
                    a.column_end = a.column_end.max(c + 1);
                    cells[i] += 1;
                }
                None => {
                    areas.push(GridArea {
                        name: Arc::from(name),
                        row_start: r,
                        row_end: r + 1,
                        column_start: c,
                        column_end: c + 1,
                    });
                    cells.push(1u32);
                }
            }
        }
        if c == 0 || *columns.get_or_insert(c) != c {
            return None;
        }
    }
    // Every cell named so lies inside its area's bounds, so it fills them if there are as many cells as they hold.
    let filled = areas
        .iter()
        .zip(&cells)
        .all(|(a, &n)| n == u32::from(a.row_end - a.row_start) * u32::from(a.column_end - a.column_start));
    filled.then_some(GridAreas {
        rows: u16::try_from(rows.len()).ok()?,
        columns: columns?,
        areas,
    })
}

/// The cells of one row of `grid-template-areas`: a name, or `None` for a run of dots (`a...b` is three cells);
/// `None` overall for anything else in it.
fn area_cells(row: &str) -> Option<impl Iterator<Item = Option<&str>>> {
    let name_char = |c: char| c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii();
    let mut cells = Vec::new();
    let mut rest = row.trim_start_matches(|c: char| c.is_ascii_whitespace());
    while let Some(c) = rest.chars().next() {
        let end = if c == '.' {
            rest.find(|c| c != '.').unwrap_or(rest.len())
        } else if name_char(c) {
            rest.find(|c| !name_char(c)).unwrap_or(rest.len())
        } else {
            return None;
        };
        cells.push((c != '.').then_some(&rest[..end]));
        rest = rest[end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
    }
    Some(cells.into_iter())
}

/// The sizes of implicit tracks (`grid-auto-rows`, `grid-auto-columns`): one or more, used in turn.
pub fn track_sizes(input: &mut Input<'_, '_>) -> Option<Vec<TrackSize>> {
    let mut out = Vec::new();
    while !input.at_end() {
        out.push(track_size(input)?);
    }
    (!out.is_empty()).then_some(out)
}

/// One grid line: `auto`, `3`, `-1`, `span 2`, `side`, `2 side`, `span side`, `span 2 side` (`span`, the number
/// and the name in any order).
pub fn grid_line(input: &mut Input<'_, '_>) -> Option<GridLine> {
    if input.eat_ident("auto") {
        return Some(GridLine::Auto);
    }
    let (mut span, mut n, mut name) = (false, None, None);
    loop {
        match input.peek() {
            Some(Tok::Ident(s)) if !span && s.eq_ignore_ascii_case("span") => {
                input.next();
                span = true;
            }
            Some(Tok::Ident(s)) if name.is_none() => {
                name = Some(custom_ident(s)?);
                input.next();
            }
            Some(Tok::Number(_) | Tok::Function(_)) if n.is_none() => {
                let v = input.number()?;
                (v.fract() == 0.0 && v != 0.0 && v.abs() <= f32::from(i16::MAX)).then_some(())?;
                n = Some(v as i16);
            }
            _ => break,
        }
    }
    if span && n.is_some_and(|n| n < 0) {
        return None;
    }
    Some(match (span, n, name) {
        (true, Some(n), None) => GridLine::Span(n as u16),
        (false, Some(n), None) => GridLine::Line(n),
        (span, n, Some(name)) => GridLine::Named(Arc::new(NamedLine {
            name: Arc::from(name),
            index: n.unwrap_or(0),
            span,
        })),
        _ => return None,
    })
}

/// The CSS named colors.
pub fn named_color(name: &str) -> Option<u32> {
    NAMED_COLORS
        .binary_search_by_key(&name, |&(n, _)| n)
        .ok()
        .map(|i| NAMED_COLORS[i].1)
}

/// Sorted by name for binary search.
const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::tokenize;

    fn with<T>(s: &str, f: impl FnOnce(&mut Input<'_, '_>) -> Option<T>) -> Option<T> {
        let toks = tokenize(s);
        let mut i = Input::new(&toks);
        let v = f(&mut i)?;
        i.at_end().then_some(v)
    }

    #[test]
    fn named_colors_are_sorted() {
        assert!(NAMED_COLORS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(NAMED_COLORS.len(), 148);
    }

    #[test]
    fn colors() {
        let c = |s| with(s, |i| i.color());
        assert_eq!(c("#f00"), Some(ColorValue::Color(Color::rgba(1.0, 0.0, 0.0, 1.0))));
        assert_eq!(
            c("#00ff0080").map(|c| c.resolve(Color::BLACK).to_hex()),
            Some("#00ff0080".into())
        );
        assert_eq!(c("rgb(255, 0, 0)"), c("red"));
        assert_eq!(c("rgb(255 0 0 / 50%)"), c("rgba(255,0,0,0.5)"));
        assert_eq!(c("hsl(120 100% 50%)"), c("lime"));
        assert_eq!(c("currentColor"), Some(ColorValue::CurrentColor));
        assert_eq!(c("nope"), None);
    }

    #[test]
    fn gradients() {
        let g = |s: &str| {
            let toks = tokenize(s);
            let mut i = Input::new(&toks);
            let Some(Tok::Function(name)) = i.next() else {
                return None;
            };
            gradient(name, &mut i.args()?)
        };
        let lin = g("linear-gradient(to right, red, blue 80%)").unwrap();
        assert_eq!(lin.kind, GradientKind::Linear { angle: 90.0 });
        assert_eq!(lin.stops[1].position, Some(Length::Percent(80.0)));
        assert_eq!(
            g("linear-gradient(red, blue)").unwrap().kind,
            GradientKind::Linear { angle: 180.0 }
        );
        let rad = g("radial-gradient(circle at top left, white, black)").unwrap();
        assert!(matches!(
            rad.kind,
            GradientKind::Radial {
                circle: true,
                center: (Length::Percent(0.0), Length::Percent(0.0)),
                ..
            }
        ));
        assert_eq!(g("radial-gradient(white, black)").unwrap().stops.len(), 2);
        assert!(!rad.repeating);
        let rep = g("repeating-linear-gradient(45deg, red 0 4px, blue 4px 8px)").unwrap();
        assert!(rep.repeating && rep.kind == GradientKind::Linear { angle: 45.0 } && rep.stops.len() == 4);
        assert!(
            g("REPEATING-RADIAL-GRADIENT(circle, red, blue 10px)")
                .unwrap()
                .repeating
        );
        assert!(g("repeating-conic-gradient(red, blue)").unwrap().repeating);
        assert!(g("conic-gradient(red)").is_none());
        assert!(g("linear-gradient(red)").is_none());
    }

    #[test]
    fn shadows_and_tracks() {
        let s = with("0 2px 4px rgba(0,0,0,.2), inset 0 0 0 1px red", shadows).unwrap();
        assert_eq!(s.len(), 2);
        assert!(s[1].inset);
        assert_eq!(s[0].blur, Length::Px(4.0));
        let s = with("1px 2px red, blue 0 0 3px", text_shadows).unwrap();
        assert_eq!((s.len(), s[1].blur, s[1].spread), (2, Length::Px(3.0), Length::ZERO));
        for v in ["inset 1px 1px", "1px 1px 1px 1px", "1px"] {
            assert!(with(v, text_shadows).is_none(), "{v}");
        }
        let t = with("200px repeat(auto-fill, minmax(100px, 1fr)) auto", track_list).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(
            t[1],
            Track::Repeat(
                Repeat::AutoFill,
                vec![Track::Single(TrackSize::MinMax(
                    Breadth::Length(Length::Px(100.0)),
                    Breadth::Fr(1.0)
                ))]
            )
        );
        assert_eq!(with("span 2", grid_line), Some(GridLine::Span(2)));
    }

    #[test]
    fn line_names() {
        let names = |n: &[&str]| Track::Names(n.iter().map(|&s| Arc::from(s)).collect());
        let t = with(
            "[full-start] 1fr [main-start main] repeat(2, [col] 10px) [full-end]",
            track_list,
        )
        .unwrap();
        assert_eq!(t.len(), 5);
        assert_eq!(t[0], names(&["full-start"]));
        assert_eq!(t[2], names(&["main-start", "main"]));
        let Track::Repeat(Repeat::Count(2), inner) = &t[3] else {
            panic!("{:?}", t[3])
        };
        assert_eq!(inner[0], names(&["col"]));
        assert_eq!(with("[a] 1fr [] 1fr", track_list).map(|t| t.len()), Some(4));
        for v in [
            "[a] [b] 1fr",
            "[a]",
            "[span] 1fr",
            "[a 1fr",
            "1fr [auto]",
            "repeat(2, [a])",
        ] {
            assert!(with(v, track_list).is_none(), "{v}");
        }
    }

    #[test]
    fn named_grid_lines() {
        let named = |name: &str, index, span| {
            Some(GridLine::Named(Arc::new(NamedLine {
                name: Arc::from(name),
                index,
                span,
            })))
        };
        assert_eq!(with("side", grid_line), named("side", 0, false));
        assert_eq!(with("2 side", grid_line), named("side", 2, false));
        assert_eq!(with("side -1", grid_line), named("side", -1, false));
        assert_eq!(with("span side", grid_line), named("side", 0, true));
        assert_eq!(with("span 2 side", grid_line), named("side", 2, true));
        assert_eq!(with("3 span", grid_line), Some(GridLine::Span(3)));
        assert_eq!(with("-2", grid_line), Some(GridLine::Line(-2)));
        for v in [
            "span",
            "0",
            "span -1",
            "span 0 a",
            "a b",
            "span span 1",
            "1 2",
            "1.5",
            "0 a",
            "inherit",
        ] {
            assert!(with(v, grid_line).is_none(), "{v}");
        }
        assert!(with("side", grid_line).unwrap().ident().is_some());
        assert!(with("2 side", grid_line).unwrap().ident().is_none());
    }

    #[test]
    fn grid_template_areas() {
        let a = area_rows(&["head head", "side main", "side ."]).unwrap();
        assert_eq!((a.rows, a.columns), (3, 2));
        let find = |n: &str| {
            a.areas
                .iter()
                .find(|a| &*a.name == n)
                .map(|a| (a.row_start, a.row_end, a.column_start, a.column_end))
        };
        assert_eq!(find("head"), Some((1, 2, 1, 3)));
        assert_eq!(find("side"), Some((2, 4, 1, 2)));
        assert_eq!(find("main"), Some((2, 3, 2, 3)));
        assert_eq!(a.areas.len(), 3);
        let a = area_rows(&["a...b", " a  ...  b "]).unwrap();
        assert_eq!((a.rows, a.columns), (2, 3));
        for rows in [
            &["a b", "a"][..],
            &["a b a"],
            &["a a", "b a"],
            &["a a", "a b"],
            &["a b", "b a"],
            &["a #"],
            &[""],
            &["a b c", "a b c", "c c c"],
        ] {
            assert!(area_rows(rows).is_none(), "{rows:?}");
        }
        assert!(with("none", grid_areas).unwrap().is_none());
        assert!(with("'a b' 'c d'", grid_areas).unwrap().is_some());
        assert!(with("'a b' 1px", grid_areas).is_none());
    }

    #[test]
    fn grid_template_shorthand() {
        let t = with("100px 1fr / [a] 200px", grid_template).unwrap();
        assert_eq!((t.rows.len(), t.columns.len(), t.areas), (2, 2, None));
        let GridTemplate { rows, columns, areas } = with(
            "[top] 'head head' 60px [mid] [body] 'side main' / 200px 1fr",
            grid_template,
        )
        .unwrap();
        let names = |n: &[&str]| Track::Names(n.iter().map(|&s| Arc::from(s)).collect());
        let px = |v| Track::Single(TrackSize::single(Breadth::Length(Length::Px(v))));
        let auto = Track::Single(TrackSize::single(Breadth::Auto));
        assert_eq!(rows, vec![names(&["top"]), px(60.0), names(&["mid", "body"]), auto]);
        assert_eq!(columns.len(), 2);
        assert_eq!(areas.map(|a| (a.rows, a.columns)), Some((2, 2)));
        assert!(with("none", grid_template).is_some());
        for v in [
            "'a' / repeat(auto-fill, 10px)",
            "'a b' 'c' / 1fr",
            "60px 'a'",
            "'a' 1px 2px",
        ] {
            assert!(with(v, grid_template).is_none(), "{v}");
        }
    }
}
