//! Value types and their parsers.
mod colors;
mod input;
mod parse;

pub use colors::*;
pub use input::*;
pub use parse::*;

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

/// One `filter` function. Amounts are as written, percentages as fractions; those the syntax caps at 1 are
/// capped when parsed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterFn {
    /// A Gaussian blur, of this standard deviation.
    Blur(Length),
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    /// Degrees.
    HueRotate(f32),
    Invert(f32),
    Opacity(f32),
    Saturate(f32),
    Sepia(f32),
    /// A shadow of the element's shape (`inset` and spread unused), drawn under it.
    DropShadow(Shadow),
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

#[cfg(test)]
mod tests;
