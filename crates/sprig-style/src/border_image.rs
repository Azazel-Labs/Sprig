//! `border-image`: an image cut in nine and drawn around a box in place of its border (a game panel's frame), and
//! its parts' values.

use crate::props::Decl;
use crate::token::Tok;
use crate::values::{BgImage, Input, Length};

/// One side's `border-image-slice`: how far in from the image's edge the cut is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slice {
    /// The image's pixels.
    Number(f32),
    /// Percent of the image's width (left and right) or height (top and bottom).
    Percent(f32),
}

/// One side's `border-image-width`: how wide the side's part is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageWidth {
    /// A length; a percentage is of the border image area's width (left and right) or height.
    Length(Length),
    /// Times the side's border width.
    Number(f32),
    /// As wide as the side's slice of the image.
    Auto,
}

/// One side's `border-image-outset`: how far past the border box the image reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outset {
    Length(Length),
    /// Times the side's border width.
    Number(f32),
}

/// How the sides and the middle fill their length (`border-image-repeat`), across and then down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageRepeat {
    /// One slice, stretched.
    Stretch,
    /// Slices at their scaled size, repeated out from the middle and cut at the ends.
    Repeat,
    /// Slices repeated a whole number of times, stretched or squeezed to fit.
    Round,
    /// Slices repeated a whole number of times at their scaled size, the room left shared out between them.
    Space,
}

/// An element's `border-image`: what's drawn around it, in place of the border its `border-style` draws,
/// whenever its image is loaded. Sides are top, right, bottom, left.
#[derive(Clone, Debug, PartialEq)]
pub struct BorderImage {
    /// The image, by its `url()` (a gradient is taken but not drawn yet).
    pub source: Option<BgImage>,
    pub slice: [Slice; 4],
    /// Whether the middle part is drawn too (`fill`), over the background.
    pub fill: bool,
    pub width: [ImageWidth; 4],
    pub outset: [Outset; 4],
    pub repeat: [ImageRepeat; 2],
}

impl BorderImage {
    /// The values before any `border-image` declaration: no image, cut at 100%, as wide as the border.
    pub fn initial() -> BorderImage {
        BorderImage {
            source: None,
            slice: [Slice::Percent(100.0); 4],
            fill: false,
            width: [ImageWidth::Number(1.0); 4],
            outset: [Outset::Number(0.0); 4],
            repeat: [ImageRepeat::Stretch; 2],
        }
    }

    /// Whether it draws anything: it has an image.
    #[inline]
    pub fn shows(&self) -> bool {
        self.source.is_some()
    }

    /// The `url()` of its image, if it's one.
    pub fn url(&self) -> Option<&str> {
        match &self.source {
            Some(BgImage::Url(u)) => Some(u),
            _ => None,
        }
    }
}

type Parsed<T> = Result<T, Option<crate::props::DeclError>>;

/// One to four values, top first, spread to four sides as `margin`'s are.
fn sides<T: Copy>(i: &mut Input<'_, '_>, mut one: impl FnMut(&mut Input<'_, '_>) -> Option<T>) -> Option<[T; 4]> {
    let mut v = Vec::with_capacity(4);
    while v.len() < 4 {
        match one(i) {
            Some(x) => v.push(x),
            None => break,
        }
    }
    Some(match v[..] {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

fn non_negative(v: f32) -> Option<f32> {
    (v >= 0.0).then_some(v)
}

fn slice_one(i: &mut Input<'_, '_>) -> Option<Slice> {
    match i.peek()? {
        Tok::Number(v) => {
            i.next();
            non_negative(v).map(Slice::Number)
        }
        Tok::Percentage(v) => {
            i.next();
            non_negative(v).map(Slice::Percent)
        }
        _ => None,
    }
}

/// `border-image-slice`: one to four cuts, and `fill` before or after them.
fn slice(i: &mut Input<'_, '_>) -> Option<([Slice; 4], bool)> {
    let fill = i.eat_ident("fill");
    let cuts = sides(i, slice_one)?;
    Some((cuts, fill || i.eat_ident("fill")))
}

fn width_one(i: &mut Input<'_, '_>) -> Option<ImageWidth> {
    if i.eat_ident("auto") {
        return Some(ImageWidth::Auto);
    }
    if let Some(Tok::Number(v)) = i.peek() {
        i.next();
        return non_negative(v).map(ImageWidth::Number);
    }
    let l = i.length()?;
    (!negative(l)).then_some(ImageWidth::Length(l))
}

fn outset_one(i: &mut Input<'_, '_>) -> Option<Outset> {
    if let Some(Tok::Number(v)) = i.peek() {
        i.next();
        return non_negative(v).map(Outset::Number);
    }
    let l = i.length_no_percent()?;
    (!negative(l)).then_some(Outset::Length(l))
}

fn negative(l: Length) -> bool {
    matches!(l, Length::Px(v) | Length::Em(v) | Length::Rem(v) | Length::Percent(v) | Length::Vw(v) | Length::Vh(v)
        | Length::Vmin(v) | Length::Vmax(v) | Length::Lh(v) | Length::Rlh(v) if v < 0.0)
}

fn repeat_one(i: &mut Input<'_, '_>) -> Option<ImageRepeat> {
    let r = match i.peek()? {
        Tok::Ident(s) => match s.to_ascii_lowercase().as_str() {
            "stretch" => ImageRepeat::Stretch,
            "repeat" => ImageRepeat::Repeat,
            "round" => ImageRepeat::Round,
            "space" => ImageRepeat::Space,
            _ => return None,
        },
        _ => return None,
    };
    i.next();
    Some(r)
}

/// `border-image-repeat`: across, and down (the same, if left out).
fn repeat(i: &mut Input<'_, '_>) -> Option<[ImageRepeat; 2]> {
    let a = repeat_one(i)?;
    Some([a, repeat_one(i).unwrap_or(a)])
}

/// `border-image-source`: `none`, or an image's `url()` or a gradient.
fn source(i: &mut Input<'_, '_>) -> Parsed<Option<Option<BgImage>>> {
    if i.eat_ident("none") {
        return Ok(Some(None));
    }
    if let Some(url) = crate::props::take_url(i) {
        let url = url?;
        return match url.is_empty() {
            true => Err(None),
            false => Ok(Some(Some(BgImage::Url(url.into())))),
        };
    }
    if let Some(Tok::Function(f)) = i.peek()
        && f.to_ascii_lowercase().ends_with("gradient")
    {
        i.next();
        let g = crate::values::gradient(f, &mut i.args().ok_or(None)?).ok_or(None)?;
        return Ok(Some(Some(BgImage::Gradient(g))));
    }
    Ok(None)
}

/// Parses a `border-image` property's value into its longhands' declarations, the shorthand's setting all five
/// (those it leaves out to their initial values). `Ok(false)` when `name` isn't one of them.
pub(crate) fn parse(name: &str, i: &mut Input<'_, '_>, out: &mut Vec<Decl>) -> Parsed<bool> {
    match name {
        "border-image-source" => out.push(Decl::BorderImageSource(source(i)?.ok_or(None)?)),
        "border-image-slice" => {
            let (cuts, fill) = slice(i).ok_or(None)?;
            out.push(Decl::BorderImageSlice(cuts, fill));
        }
        "border-image-width" => out.push(Decl::BorderImageWidth(sides(i, width_one).ok_or(None)?)),
        "border-image-outset" => out.push(Decl::BorderImageOutset(sides(i, outset_one).ok_or(None)?)),
        "border-image-repeat" => out.push(Decl::BorderImageRepeat(repeat(i).ok_or(None)?)),
        "border-image" => {
            let init = BorderImage::initial();
            let (mut src, mut cut, mut rep) = (None, None, None);
            let (mut width, mut outset) = (None, None);
            while !i.at_end() {
                if src.is_none()
                    && let Some(s) = source(i)?
                {
                    src = Some(s);
                } else if cut.is_none()
                    && let Some(c) = slice(i)
                {
                    cut = Some(c);
                    // `slice / width`, `slice / width / outset` or `slice // outset`.
                    if i.eat(Tok::Delim('/')) {
                        if !matches!(i.peek(), Some(Tok::Delim('/'))) {
                            width = Some(sides(i, width_one).ok_or(None)?);
                        }
                        if i.eat(Tok::Delim('/')) {
                            outset = Some(sides(i, outset_one).ok_or(None)?);
                        } else if width.is_none() {
                            return Err(None);
                        }
                    }
                } else if rep.is_none()
                    && let Some(r) = repeat(i)
                {
                    rep = Some(r);
                } else {
                    return Err(None);
                }
            }
            let (cuts, fill) = cut.unwrap_or((init.slice, init.fill));
            out.push(Decl::BorderImageSource(src.unwrap_or(None)));
            out.push(Decl::BorderImageSlice(cuts, fill));
            out.push(Decl::BorderImageWidth(width.unwrap_or(init.width)));
            out.push(Decl::BorderImageOutset(outset.unwrap_or(init.outset)));
            out.push(Decl::BorderImageRepeat(rep.unwrap_or(init.repeat)));
        }
        _ => return Ok(false),
    }
    Ok(true)
}
