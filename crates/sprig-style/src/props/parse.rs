//! Parsing a declaration's value into declarations, shorthands expanded.

use super::*;

/// Parses `name: value` into longhand declarations. The name is lowercase; the value has no `var()` (see
/// [`Decl::Pending`]).
/// [`parse`] for an svg presentation attribute, where a length can be a bare number of user units (`font-size="12"`).
pub fn parse_presentation(name: &str, toks: &[Token<'_>]) -> Result<Vec<Decl>, DeclError> {
    if name == "font-size"
        && let [t] = toks
        && let Tok::Number(v) = t.tok
        && v >= 0.0
    {
        return Ok(vec![Decl::FontSize(FontSizeValue::Length(Length::Px(v)))]);
    }
    parse(name, toks)
}

pub fn parse(name: &str, toks: &[Token<'_>]) -> Result<Vec<Decl>, DeclError> {
    let mut out = Vec::new();
    parse_onto(name, toks, &mut out)?;
    Ok(out)
}

/// [`parse`], appending to `out`, which an error leaves as it was.
pub fn parse_onto(name: &str, toks: &[Token<'_>], out: &mut Vec<Decl>) -> Result<(), DeclError> {
    let spec = lookup(name)?;
    if let Some(keyword) = CssWide::parse(toks) {
        wide::expand(spec.name, keyword, out);
        return Ok(());
    }
    let invalid = || DeclError::Invalid { syntax: spec.syntax };
    let mut i = Input::new(toks);
    let len = out.len();
    let parsed = match parse_into(name, &mut i, out) {
        Ok(()) if i.at_end() => Ok(()),
        Ok(()) => Err(invalid()),
        Err(e) => Err(e.unwrap_or_else(invalid)),
    };
    if parsed.is_err() {
        out.truncate(len);
    }
    parsed
}

/// `Err(None)` for "invalid value"; `Err(Some(..))` for a more specific reason.
pub(crate) fn parse_into(name: &str, i: &mut Input<'_, '_>, out: &mut Vec<Decl>) -> Result<(), Option<DeclError>> {
    macro_rules! kw {
        ($($s:literal => $v:expr),+ $(,)?) => {{
            match i.ident().map(lowercase).as_deref() {
                $(Some($s) => $v,)+
                _ => return Err(None),
            }
        }};
    }
    let push = |out: &mut Vec<Decl>, d: Decl| out.push(d);
    if name.starts_with("border-image") && crate::border_image::parse(name, i, out)? {
        return Ok(());
    }
    match name {
        "display" => {
            let d = match i.ident().map(lowercase).as_deref() {
                Some("none") => Display::None,
                Some("block") => Display::Block,
                Some("flow-root") => Display::FlowRoot,
                Some("flex") => Display::Flex,
                Some("grid") => Display::Grid,
                Some("inline") => Display::Inline,
                Some("inline-block") => Display::InlineBlock,
                Some("inline-flex") => Display::InlineFlex,
                Some("inline-grid") => Display::InlineGrid,
                Some("contents" | "table" | "table-row" | "table-cell" | "list-item") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "Sprig supports display: none | block | flow-root | flex | grid | inline | inline-block | inline-flex | inline-grid",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Display(d));
        }
        "position" => {
            let v = kw!("static" => Position::Static, "relative" => Position::Relative, "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" => return Err(Some(DeclError::UnsupportedValue { reason: "sticky positioning isn't supported" })));
            push(out, Decl::Position(v));
        }
        "z-index" => {
            let z = if i.eat_ident("auto") {
                None
            } else {
                let n = i.number().filter(|v| v.fract() == 0.0).ok_or(None)?;
                Some(n.clamp(i32::MIN as f32, i32::MAX as f32) as i32)
            };
            push(out, Decl::ZIndex(z));
        }
        "inset" => four(i, Input::length_auto)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Inset(s, v))),
        "top" | "right" | "bottom" | "left" => push(out, Decl::Inset(side(name), i.length_auto().ok_or(None)?)),
        "width" => push(out, Decl::Width(i.size(false).ok_or(None)?)),
        "height" => push(out, Decl::Height(i.size(false).ok_or(None)?)),
        "min-width" => push(out, Decl::MinWidth(i.size(false).ok_or(None)?)),
        "min-height" => push(out, Decl::MinHeight(i.size(false).ok_or(None)?)),
        "max-width" => push(out, Decl::MaxWidth(i.size(true).ok_or(None)?)),
        "max-height" => push(out, Decl::MaxHeight(i.size(true).ok_or(None)?)),
        "aspect-ratio" => {
            let v = if i.eat_ident("auto") {
                None
            } else {
                let a = i.number().ok_or(None)?;
                let b = if i.eat(Tok::Delim('/')) {
                    i.number().ok_or(None)?
                } else {
                    1.0
                };
                if a <= 0.0 || b <= 0.0 {
                    return Err(None);
                }
                Some(a / b)
            };
            push(out, Decl::AspectRatio(v));
        }
        "box-sizing" => push(
            out,
            Decl::BoxSizing(kw!("content-box" => BoxSizing::ContentBox, "border-box" => BoxSizing::BorderBox)),
        ),
        "float" => {
            let v = match i.ident().map(lowercase).as_deref() {
                Some("none") => Float::None,
                Some("left") => Float::Left,
                Some("right") => Float::Right,
                Some("inline-start" | "inline-end") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "logical float sides aren't supported; use float: left | right",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Float(v));
        }
        "clear" => {
            let v = match i.ident().map(lowercase).as_deref() {
                Some("none") => Clear::None,
                Some("left") => Clear::Left,
                Some("right") => Clear::Right,
                Some("both") => Clear::Both,
                Some("inline-start" | "inline-end") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "logical clear sides aren't supported; use clear: left | right | both",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Clear(v));
        }
        "contain" => {
            let mut v = Contain::default();
            let mut seen = (false, false, false);
            loop {
                let Some(word) = i.ident().map(lowercase) else {
                    return Err(None);
                };
                match word.as_str() {
                    "none" | "content" if !(seen.0 || seen.1 || seen.2) && i.at_end() => {
                        let on = word == "content";
                        v = Contain { layout: on, paint: on };
                        break;
                    }
                    "layout" if !seen.0 => (v.layout, seen.0) = (true, true),
                    "paint" if !seen.1 => seen.1 = true,
                    "style" if !seen.2 => seen.2 = true,
                    "size" | "inline-size" | "strict" => {
                        return Err(Some(DeclError::UnsupportedValue {
                            reason: "size containment isn't supported; give the box a width and height instead",
                        }));
                    }
                    _ => return Err(None),
                }
                if word == "paint" {
                    v.paint = true;
                }
                if i.at_end() {
                    break;
                }
            }
            push(out, Decl::Contain(v));
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            let x = overflow(i)?;
            let y = if name == "overflow" && !i.at_end() {
                overflow(i)?
            } else {
                x
            };
            match name {
                "overflow-x" => push(out, Decl::OverflowX(x)),
                "overflow-y" => push(out, Decl::OverflowY(x)),
                _ => {
                    push(out, Decl::OverflowX(x));
                    push(out, Decl::OverflowY(y));
                }
            }
        }
        "margin" => four(i, Input::length_auto)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Margin(s, v))),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            push(out, Decl::Margin(side(&name[7..]), i.length_auto().ok_or(None)?))
        }
        "padding" => four(i, non_negative)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Padding(s, v))),
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            push(out, Decl::Padding(side(&name[8..]), non_negative(i).ok_or(None)?))
        }
        "gap" => {
            let row = non_negative(i).ok_or(None)?;
            let col = if i.at_end() { row } else { non_negative(i).ok_or(None)? };
            push(out, Decl::RowGap(row));
            push(out, Decl::ColumnGap(col));
        }
        "row-gap" => push(out, Decl::RowGap(non_negative(i).ok_or(None)?)),
        "column-gap" => push(out, Decl::ColumnGap(non_negative(i).ok_or(None)?)),
        "flex" => {
            let (g, s, b) = if i.eat_ident("none") {
                (0.0, 0.0, Size::Auto)
            } else if i.eat_ident("auto") {
                (1.0, 1.0, Size::Auto)
            } else if i.eat_ident("initial") {
                (0.0, 1.0, Size::Auto)
            } else if let Some(g) = i.number() {
                let s = i.number().unwrap_or(1.0);
                let b = if i.at_end() {
                    Size::Length(Length::Percent(0.0))
                } else {
                    flex_basis(i).ok_or(None)?
                };
                (g, s, b)
            } else {
                (1.0, 1.0, flex_basis(i).ok_or(None)?)
            };
            push(out, Decl::FlexGrow(g));
            push(out, Decl::FlexShrink(s));
            push(out, Decl::FlexBasis(b));
        }
        "flex-direction" => push(out, Decl::FlexDirection(flex_direction(i)?)),
        "flex-wrap" => push(out, Decl::FlexWrap(flex_wrap(i)?)),
        "flex-flow" => {
            while !i.at_end() {
                if let Some(Tok::Ident(s)) = i.peek() {
                    if s.contains("wrap") || s.eq_ignore_ascii_case("balance") {
                        push(out, Decl::FlexWrap(flex_wrap(i)?));
                    } else {
                        push(out, Decl::FlexDirection(flex_direction(i)?));
                    }
                } else {
                    return Err(None);
                }
            }
        }
        "flex-line-count" => {
            let n = i.number().filter(|v| *v >= 1.0 && v.fract() == 0.0).ok_or(None)?;
            push(out, Decl::FlexLineCount(n.min(f32::from(u16::MAX)) as u16));
        }
        "flex-grow" => push(out, Decl::FlexGrow(i.number().filter(|v| *v >= 0.0).ok_or(None)?)),
        "flex-shrink" => push(out, Decl::FlexShrink(i.number().filter(|v| *v >= 0.0).ok_or(None)?)),
        "flex-basis" => push(out, Decl::FlexBasis(flex_basis(i).ok_or(None)?)),
        "justify-content" => push(out, Decl::JustifyContent(content_align(i)?)),
        "align-content" => push(out, Decl::AlignContent(content_align(i)?)),
        "align-items" => push(out, Decl::AlignItems(item_align(i)?)),
        "align-self" => push(
            out,
            Decl::AlignSelf(if i.eat_ident("auto") { None } else { item_align(i)? }),
        ),
        "justify-items" => push(out, Decl::JustifyItems(item_align(i)?)),
        "justify-self" => push(
            out,
            Decl::JustifySelf(if i.eat_ident("auto") { None } else { item_align(i)? }),
        ),
        "place-content" => {
            let a = content_align(i)?;
            let j = if i.at_end() { a } else { content_align(i)? };
            push(out, Decl::AlignContent(a));
            push(out, Decl::JustifyContent(j));
        }
        "place-items" => {
            let a = item_align(i)?;
            let j = if i.at_end() { a } else { item_align(i)? };
            push(out, Decl::AlignItems(a));
            push(out, Decl::JustifyItems(j));
        }
        "place-self" => {
            let a = if i.eat_ident("auto") { None } else { item_align(i)? };
            let j = if i.at_end() {
                a
            } else if i.eat_ident("auto") {
                None
            } else {
                item_align(i)?
            };
            push(out, Decl::AlignSelf(a));
            push(out, Decl::JustifySelf(j));
        }
        "grid-template-columns" => push(out, Decl::GridTemplateColumns(track_list(i).ok_or(None)?.into())),
        "grid-template-rows" => push(out, Decl::GridTemplateRows(track_list(i).ok_or(None)?.into())),
        "grid-auto-columns" => push(out, Decl::GridAutoColumns(track_sizes(i).ok_or(None)?.into())),
        "grid-auto-rows" => push(out, Decl::GridAutoRows(track_sizes(i).ok_or(None)?.into())),
        "grid-template-areas" => push(out, Decl::GridTemplateAreas(grid_areas(i).ok_or(None)?)),
        "grid-template" => {
            let t = grid_template(i).ok_or(None)?;
            push(out, Decl::GridTemplateRows(t.rows.into()));
            push(out, Decl::GridTemplateColumns(t.columns.into()));
            push(out, Decl::GridTemplateAreas(t.areas));
        }
        "grid-area" => {
            let mut lines = vec![grid_line(i).ok_or(None)?];
            while lines.len() < 4 && i.eat(Tok::Delim('/')) {
                lines.push(grid_line(i).ok_or(None)?);
            }
            // A side left out copies a name given for the side opposite (rows from rows, columns from columns,
            // the column start from the row start), and is auto otherwise.
            let copy = |l: &GridLine| l.ident().cloned().unwrap_or(GridLine::Auto);
            let row_start = lines[0].clone();
            let column_start = lines.get(1).cloned().unwrap_or_else(|| copy(&row_start));
            let row_end = lines.get(2).cloned().unwrap_or_else(|| copy(&row_start));
            let column_end = lines.get(3).cloned().unwrap_or_else(|| copy(&column_start));
            push(out, Decl::GridRowStart(row_start));
            push(out, Decl::GridColumnStart(column_start));
            push(out, Decl::GridRowEnd(row_end));
            push(out, Decl::GridColumnEnd(column_end));
        }
        "grid-column" | "grid-row" => {
            let start = grid_line(i).ok_or(None)?;
            let end = if i.eat(Tok::Delim('/')) {
                grid_line(i).ok_or(None)?
            } else {
                start.ident().cloned().unwrap_or(GridLine::Auto)
            };
            if name == "grid-column" {
                push(out, Decl::GridColumnStart(start));
                push(out, Decl::GridColumnEnd(end));
            } else {
                push(out, Decl::GridRowStart(start));
                push(out, Decl::GridRowEnd(end));
            }
        }
        "grid-column-start" => push(out, Decl::GridColumnStart(grid_line(i).ok_or(None)?)),
        "grid-column-end" => push(out, Decl::GridColumnEnd(grid_line(i).ok_or(None)?)),
        "grid-row-start" => push(out, Decl::GridRowStart(grid_line(i).ok_or(None)?)),
        "grid-row-end" => push(out, Decl::GridRowEnd(grid_line(i).ok_or(None)?)),
        "grid-auto-flow" => {
            let col = match i.ident().map(lowercase).as_deref() {
                Some("row") => false,
                Some("column") => true,
                Some("dense") => false,
                _ => return Err(None),
            };
            let dense = i.eat_ident("dense");
            push(
                out,
                Decl::GridAutoFlow(match (col, dense) {
                    (false, false) => GridAutoFlow::Row,
                    (true, false) => GridAutoFlow::Column,
                    (false, true) => GridAutoFlow::RowDense,
                    (true, true) => GridAutoFlow::ColumnDense,
                }),
            );
        }
        "background-color" => push(out, Decl::BackgroundColor(i.color().ok_or(None)?)),
        "background" | "background-image" => {
            let shorthand = name == "background";
            if i.eat_ident("none") {
                push(out, Decl::BackgroundImage(None));
                if shorthand {
                    push(out, Decl::BackgroundColor(ColorValue::Color(Color::TRANSPARENT)));
                    push(out, Decl::BackgroundPosition(None));
                    push(out, Decl::BackgroundSize(None));
                    push(out, Decl::BackgroundRepeat(None));
                }
                return Ok(());
            }
            // Layers split by commas, the first on top, each a gradient or an image's url(); `background`'s can also have a position,
            // a size after it and a repeat, and its last a color, or be only one.
            if i.ends_in_comma() {
                return Err(None);
            }
            let mut layers = Vec::new();
            let (mut positions, mut sizes, mut repeats) = (Vec::new(), Vec::new(), Vec::new());
            let mut color = None;
            while !i.at_end() {
                if color.is_some() {
                    // Only the last layer has a color.
                    return Err(None);
                }
                let mut part = i.until_comma();
                if part.at_end() {
                    return Err(None);
                }
                let (mut image, mut at, mut size, mut repeat) = (None, None, None, None);
                while !part.at_end() {
                    if image.is_none()
                        && let Some(url) = take_url(&mut part)
                    {
                        let url = url?;
                        if url.is_empty() {
                            return Err(None);
                        }
                        image = Some(BgImage::Url(url.into()));
                        continue;
                    }
                    if let Some(Tok::Function(f)) = part.peek()
                        && lowercase(f).ends_with("gradient")
                        && image.is_none()
                    {
                        part.next();
                        let g = gradient(f, &mut part.args().ok_or(None)?).ok_or(None)?;
                        image = Some(BgImage::Gradient(g));
                        continue;
                    }
                    if !shorthand {
                        return Err(None);
                    }
                    if at.is_none()
                        && let Some(p) = position(&mut part)
                    {
                        at = Some(p);
                        if part.eat(Tok::Delim('/')) {
                            size = Some(bg_size(&mut part).ok_or(None)?);
                        }
                    } else if repeat.is_none()
                        && let Some(r) = bg_repeat(&mut part)?
                    {
                        repeat = Some(r);
                    } else if color.is_none()
                        && let Some(c) = part.color()
                    {
                        color = Some(c);
                    } else {
                        return Err(None);
                    }
                }
                if let Some(g) = image {
                    layers.push(g);
                    positions.push(at.unwrap_or(BG_ORIGIN));
                    sizes.push(size.unwrap_or(BgSize::AUTO));
                    repeats.push(repeat.unwrap_or_default());
                }
            }
            push(out, Decl::BackgroundImage((!layers.is_empty()).then(|| layers.into())));
            if shorthand {
                push(
                    out,
                    Decl::BackgroundColor(color.unwrap_or(ColorValue::Color(Color::TRANSPARENT))),
                );
                push(out, Decl::BackgroundPosition(layer_list(positions, BG_ORIGIN)));
                push(out, Decl::BackgroundSize(layer_list(sizes, BgSize::AUTO)));
                push(out, Decl::BackgroundRepeat(layer_list(repeats, [BgRepeat::Repeat; 2])));
            }
        }
        "background-position" | "background-size" | "background-repeat" => {
            if i.ends_in_comma() {
                return Err(None);
            }
            let (mut positions, mut sizes, mut repeats) = (Vec::new(), Vec::new(), Vec::new());
            while !i.at_end() {
                let mut part = i.until_comma();
                match name {
                    "background-position" => {
                        positions.push(position(&mut part).ok_or(None)?);
                        if edge_offsets(&mut part) {
                            return Err(Some(DeclError::UnsupportedValue { reason: EDGE_OFFSETS }));
                        }
                    }
                    "background-size" => sizes.push(bg_size(&mut part).ok_or(None)?),
                    _ => repeats.push(bg_repeat(&mut part)?.ok_or(None)?),
                }
                if !part.at_end() {
                    return Err(None);
                }
            }
            push(
                out,
                match name {
                    "background-position" => Decl::BackgroundPosition(layer_list(positions, BG_ORIGIN)),
                    "background-size" => Decl::BackgroundSize(layer_list(sizes, BgSize::AUTO)),
                    _ => Decl::BackgroundRepeat(layer_list(repeats, [BgRepeat::Repeat; 2])),
                },
            );
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut width = None;
            let mut style = None;
            let mut color = None;
            while !i.at_end() {
                if let Some(l) = i.length_no_percent() {
                    width = Some(l);
                } else if let Some(s) = border_style_opt(i)? {
                    style = Some(s);
                } else if let Some(c) = i.color() {
                    color = Some(c);
                } else {
                    return Err(None);
                }
            }
            let sides: &[usize] = if name == "border" {
                &[0, 1, 2, 3]
            } else {
                &[side(&name[7..])]
            };
            for &s in sides {
                push(out, Decl::BorderWidth(s, width.unwrap_or(Length::Px(3.0))));
                push(out, Decl::BorderStyle(s, style.unwrap_or(BorderStyle::None)));
                push(out, Decl::BorderColor(s, color.unwrap_or(ColorValue::CurrentColor)));
            }
        }
        "outline" => {
            let (mut width, mut style, mut color) = (None, None, None);
            while !i.at_end() {
                if width.is_none()
                    && let Some(l) = i.length_no_percent()
                {
                    width = Some(l);
                } else if style.is_none()
                    && let Some(s) = outline_style_opt(i)?
                {
                    style = Some(s);
                } else if color.is_none()
                    && let Some(c) = outline_color_opt(i)?
                {
                    color = Some(c);
                } else {
                    return Err(None);
                }
            }
            push(out, Decl::OutlineWidth(width.unwrap_or(Length::Px(3.0))));
            push(out, Decl::OutlineStyle(style.unwrap_or(BorderStyle::None)));
            push(out, Decl::OutlineColor(color.unwrap_or(ColorValue::CurrentColor)));
        }
        "outline-width" => push(out, Decl::OutlineWidth(i.length_no_percent().ok_or(None)?)),
        "outline-style" => push(out, Decl::OutlineStyle(outline_style_opt(i)?.ok_or(None)?)),
        "outline-color" => push(out, Decl::OutlineColor(outline_color_opt(i)?.ok_or(None)?)),
        "outline-offset" => push(out, Decl::OutlineOffset(i.length_no_percent().ok_or(None)?)),
        "border-width" => four(i, Input::length_no_percent)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::BorderWidth(s, v))),
        "border-style" => {
            // Keeping why a keyword was refused, as the longhands do.
            let mut refused = None;
            let styles = four(i, |i| border_style_opt(i).map_err(|e| refused = e).ok().flatten());
            let styles = styles.map_err(|e| refused.or(e))?;
            for (s, v) in styles.into_iter().enumerate() {
                out.push(Decl::BorderStyle(s, v));
            }
        }
        "border-color" => four(i, Input::color)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::BorderColor(s, v))),
        "border-radius" => {
            let v = four(i, non_negative)?;
            if i.eat(Tok::Delim('/')) {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "elliptical corners (`/`) aren't supported; give one radius per corner",
                }));
            }
            // border-radius goes clockwise from top-left, like the sides from top.
            v.into_iter()
                .enumerate()
                .for_each(|(c, l)| out.push(Decl::BorderRadius(c, l)));
        }
        _ if name.starts_with("border-") && name.ends_with("-radius") => {
            let corner = match &name[7..name.len() - 7] {
                "top-left" => 0,
                "top-right" => 1,
                "bottom-right" => 2,
                "bottom-left" => 3,
                _ => return Err(None),
            };
            push(out, Decl::BorderRadius(corner, non_negative(i).ok_or(None)?));
        }
        _ if name.starts_with("border-") => {
            let rest = &name[7..];
            let (s, what) = rest.split_once('-').ok_or(None)?;
            let s = side(s);
            match what {
                "width" => push(out, Decl::BorderWidth(s, i.length_no_percent().ok_or(None)?)),
                "style" => push(out, Decl::BorderStyle(s, border_style_opt(i)?.ok_or(None)?)),
                "color" => push(out, Decl::BorderColor(s, i.color().ok_or(None)?)),
                _ => return Err(None),
            }
        }
        "box-shadow" => push(out, Decl::BoxShadow(shadows(i).ok_or(None)?)),
        "filter" => push(out, Decl::Filter(filters(i).ok_or(None)?)),
        "backdrop-filter" => push(out, Decl::BackdropFilter(filters(i).ok_or(None)?)),
        "text-shadow" => push(out, Decl::TextShadow(text_shadows(i).ok_or(None)?)),
        "opacity" => {
            let v = match i.next() {
                Some(Tok::Number(v)) => v,
                Some(Tok::Percentage(p)) => p / 100.0,
                _ => return Err(None),
            };
            push(out, Decl::Opacity(v.clamp(0.0, 1.0)));
        }
        "isolation" => push(
            out,
            Decl::Isolation(kw!("auto" => Isolation::Auto, "isolate" => Isolation::Isolate)),
        ),
        "effect" => {
            let v = if i.eat_ident("none") {
                None
            } else {
                Some(comma_list(i, |i| match i.next()? {
                    Tok::Ident(s) if !is_wide_keyword(s) && !s.eq_ignore_ascii_case("none") => Some(Arc::from(s)),
                    _ => None,
                })?)
            };
            push(out, Decl::Effect(v));
        }
        "color" => push(out, Decl::Color(i.color().ok_or(None)?)),
        "transition-property" => {
            let v = if i.eat_ident("none") {
                Arc::from([])
            } else {
                comma_list(i, |i| match i.ident()? {
                    s if s.eq_ignore_ascii_case("none") => None,
                    s => transition_property(s),
                })?
            };
            push(out, Decl::TransitionProperty(v));
        }
        "transition-duration" => push(
            out,
            Decl::TransitionDuration(comma_list(i, |i| time(i).filter(|t| *t >= 0.0))?),
        ),
        "transition-delay" => push(out, Decl::TransitionDelay(comma_list(i, time)?)),
        "transition-timing-function" => push(out, Decl::TransitionTimingFunction(comma_list_err(i, easing)?)),
        "transition-behavior" => {
            // Only properties that change in steps behave differently, and Sprig transitions none of those.
            comma_list(i, |i| match i.ident().map(lowercase).as_deref() {
                Some("normal" | "allow-discrete") => Some(()),
                _ => None,
            })?;
        }
        "transition" => {
            let t = transition_shorthand(i)?;
            out.extend([
                Decl::TransitionProperty(t.property),
                Decl::TransitionDuration(t.duration),
                Decl::TransitionDelay(t.delay),
                Decl::TransitionTimingFunction(t.easing),
            ]);
        }
        "animation-name" => push(out, Decl::AnimationName(comma_list(i, animation_name)?)),
        "animation-duration" => push(
            out,
            Decl::AnimationDuration(comma_list(i, |i| {
                if i.eat_ident("auto") {
                    Some(0.0)
                } else {
                    time(i).filter(|t| *t >= 0.0)
                }
            })?),
        ),
        "animation-timing-function" => push(out, Decl::AnimationTimingFunction(comma_list_err(i, easing)?)),
        "animation-delay" => push(out, Decl::AnimationDelay(comma_list(i, time)?)),
        "animation-iteration-count" => push(out, Decl::AnimationIterationCount(comma_list(i, iteration_count)?)),
        "animation-direction" => push(
            out,
            Decl::AnimationDirection(comma_list(i, |i| Direction::named(&lowercase(i.ident()?)))?),
        ),
        "animation-fill-mode" => push(
            out,
            Decl::AnimationFillMode(comma_list(i, |i| Fill::named(&lowercase(i.ident()?)))?),
        ),
        "animation-play-state" => push(out, Decl::AnimationPlayState(comma_list(i, play_state)?)),
        "animation" => {
            let a = animation_shorthand(i)?;
            out.extend([
                Decl::AnimationName(a.name),
                Decl::AnimationDuration(a.duration),
                Decl::AnimationTimingFunction(a.easing),
                Decl::AnimationDelay(a.delay),
                Decl::AnimationIterationCount(a.iterations),
                Decl::AnimationDirection(a.direction),
                Decl::AnimationFillMode(a.fill),
                Decl::AnimationPlayState(a.paused),
            ]);
        }
        "transform" => push(out, Decl::Transform(transform_list(i).ok_or(None)?)),
        "transform-origin" => {
            let axis = |i: &mut Input<'_, '_>| -> Option<(Length, Option<bool>)> {
                // The keyword's axis: `Some(true)` for x only, `Some(false)` for y only.
                let kw = |v: f32, x: Option<bool>| Some((Length::Percent(v), x));
                if let Some(l) = i.length() {
                    return Some((l, None));
                }
                match lowercase(i.ident()?).as_str() {
                    "left" => kw(0.0, Some(true)),
                    "right" => kw(100.0, Some(true)),
                    "top" => kw(0.0, Some(false)),
                    "bottom" => kw(100.0, Some(false)),
                    "center" => kw(50.0, None),
                    _ => None,
                }
            };
            let (a, ax) = axis(i).ok_or(None)?;
            let (b, bx) = if i.at_end() {
                (Length::Percent(50.0), None)
            } else {
                axis(i).ok_or(None)?
            };
            // `top left` names y first.
            let (x, y) = if ax == Some(false) || bx == Some(true) {
                (b, a)
            } else {
                (a, b)
            };
            push(out, Decl::TransformOrigin(x, y));
        }
        "fill" | "stroke" => {
            let paint = if i.eat_ident("none") {
                SvgFill::None
            } else if let Some(url) = take_url(i) {
                let id = url?.strip_prefix('#').ok_or(None)?;
                let fallback = if i.at_end() || i.eat_ident("none") {
                    None
                } else {
                    Some(i.color().ok_or(None)?)
                };
                SvgFill::Url {
                    id: id.into(),
                    fallback,
                }
            } else {
                SvgFill::Color(i.color().ok_or(None)?)
            };
            push(
                out,
                if name == "fill" {
                    Decl::Fill(paint)
                } else {
                    Decl::Stroke(paint)
                },
            );
        }
        "stop-color" => push(out, Decl::StopColor(i.color().ok_or(None)?)),
        "fill-opacity" | "stroke-opacity" | "stop-opacity" => {
            let v = match i.next() {
                Some(Tok::Number(v)) => v,
                Some(Tok::Percentage(p)) => p / 100.0,
                _ => return Err(None),
            }
            .clamp(0.0, 1.0);
            push(
                out,
                match name {
                    "fill-opacity" => Decl::FillOpacity(v),
                    "stroke-opacity" => Decl::StrokeOpacity(v),
                    _ => Decl::StopOpacity(v),
                },
            );
        }
        "fill-rule" => push(
            out,
            Decl::FillRule(kw!("nonzero" => FillRule::NonZero, "evenodd" => FillRule::EvenOdd)),
        ),
        "clip-rule" => push(
            out,
            Decl::ClipRule(kw!("nonzero" => FillRule::NonZero, "evenodd" => FillRule::EvenOdd)),
        ),
        "clip-path" => push(out, Decl::ClipPath(clip_path(i).ok_or(None)?)),
        "mask" | "mask-image" => push(out, Decl::Mask(mask(i)?)),
        "mask-type" => push(
            out,
            Decl::MaskType(kw!("luminance" => MaskType::Luminance, "alpha" => MaskType::Alpha)),
        ),
        // A bare number is user units, as SVG allows.
        "stroke-width" => match i.peek() {
            Some(Tok::Number(v)) if v >= 0.0 => {
                i.next();
                push(out, Decl::StrokeWidth(Length::Px(v)));
            }
            _ => push(out, Decl::StrokeWidth(non_negative(i).ok_or(None)?)),
        },
        "stroke-dasharray" => {
            if i.eat_ident("none") {
                push(out, Decl::StrokeDasharray(Arc::from([])));
            } else {
                // Commas or spaces between, as SVG allows.
                let mut v = Vec::new();
                while !i.at_end() {
                    let l = user_length(i)
                        .filter(|l| !matches!(l, Length::Px(p) if *p < 0.0))
                        .ok_or(None)?;
                    v.push(l);
                    i.eat(Tok::Comma);
                }
                if v.is_empty() {
                    return Err(None);
                }
                push(out, Decl::StrokeDasharray(v.into()));
            }
        }
        "stroke-dashoffset" => push(out, Decl::StrokeDashoffset(user_length(i).ok_or(None)?)),
        "text-anchor" => push(
            out,
            Decl::TextAnchor(
                kw!("start" => TextAnchor::Start, "middle" => TextAnchor::Middle, "end" => TextAnchor::End),
            ),
        ),
        "dominant-baseline" => push(
            out,
            Decl::DominantBaseline(kw!(
                "auto" => DominantBaseline::Alphabetic,
                "alphabetic" => DominantBaseline::Alphabetic,
                "middle" => DominantBaseline::Middle,
                "central" => DominantBaseline::Central,
                "hanging" => DominantBaseline::Hanging,
                "text-top" => DominantBaseline::TextTop,
                "text-before-edge" => DominantBaseline::TextTop,
                "text-bottom" => DominantBaseline::TextBottom,
                "text-after-edge" => DominantBaseline::TextBottom,
                "ideographic" => DominantBaseline::TextBottom
            )),
        ),
        "stroke-linecap" => push(
            out,
            Decl::StrokeLinecap(kw!("butt" => LineCap::Butt, "round" => LineCap::Round, "square" => LineCap::Square)),
        ),
        "stroke-linejoin" => push(
            out,
            Decl::StrokeLinejoin(
                kw!("miter" => LineJoin::Miter, "round" => LineJoin::Round, "bevel" => LineJoin::Bevel),
            ),
        ),
        "stroke-miterlimit" => match i.next() {
            Some(Tok::Number(v)) if v >= 1.0 => push(out, Decl::StrokeMiterlimit(v)),
            _ => return Err(None),
        },
        "font-family" => {
            let mut families: Vec<Arc<str>> = Vec::new();
            while !i.at_end() {
                let mut part = i.until_comma();
                let name = match part.peek() {
                    Some(Tok::Str(s)) => {
                        part.next();
                        s.to_string()
                    }
                    _ => {
                        let mut words = Vec::new();
                        while let Some(w) = part.ident() {
                            words.push(w);
                        }
                        words.join(" ")
                    }
                };
                if name.is_empty() || !part.at_end() {
                    return Err(None);
                }
                families.push(name.into());
            }
            push(out, Decl::FontFamily(families.into()));
        }
        "font-size" => {
            let v = if let Some(l) = non_negative(i) {
                FontSizeValue::Length(l)
            } else {
                kw!("xx-small" => FontSizeValue::Px(9.0), "x-small" => FontSizeValue::Px(10.0), "small" => FontSizeValue::Px(13.0),
                    "medium" => FontSizeValue::Px(16.0), "large" => FontSizeValue::Px(18.0), "x-large" => FontSizeValue::Px(24.0),
                    "xx-large" => FontSizeValue::Px(32.0), "xxx-large" => FontSizeValue::Px(48.0),
                    "smaller" => FontSizeValue::Smaller, "larger" => FontSizeValue::Larger)
            };
            push(out, Decl::FontSize(v));
        }
        "font-weight" => {
            let v = if let Some(n) = i.number() {
                if !(1.0..=1000.0).contains(&n) {
                    return Err(None);
                }
                FontWeightValue::Absolute(n as u16)
            } else {
                kw!("normal" => FontWeightValue::Absolute(400), "bold" => FontWeightValue::Absolute(700),
                    "bolder" => FontWeightValue::Bolder, "lighter" => FontWeightValue::Lighter)
            };
            push(out, Decl::FontWeight(v));
        }
        "font-style" => push(
            out,
            Decl::FontStyle(
                kw!("normal" => FontStyle::Normal, "italic" => FontStyle::Italic, "oblique" => FontStyle::Italic),
            ),
        ),
        "font" => {
            // Style and weight in either order, or `normal`s, then the size, line height and family. What
            // isn't given is reset, as CSS has it.
            let (mut style, mut weight) = (None, None);
            for _ in 0..4 {
                match i.peek() {
                    Some(Tok::Ident(v)) => {
                        match lowercase(v).as_str() {
                            "normal" => {}
                            "italic" | "oblique" if style.is_none() => style = Some(FontStyle::Italic),
                            "bold" if weight.is_none() => weight = Some(FontWeightValue::Absolute(700)),
                            "bolder" if weight.is_none() => weight = Some(FontWeightValue::Bolder),
                            "lighter" if weight.is_none() => weight = Some(FontWeightValue::Lighter),
                            "small-caps" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "Sprig doesn't draw small capitals; use text-transform: uppercase and a smaller font-size",
                                }));
                            }
                            "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
                            | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "Sprig doesn't stretch fonts; name a condensed or expanded family instead",
                                }));
                            }
                            "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "system fonts aren't read; give a size and a family",
                                }));
                            }
                            _ => break,
                        }
                        i.next();
                    }
                    Some(Tok::Number(n)) if weight.is_none() && n != 0.0 => {
                        if !(1.0..=1000.0).contains(&n) {
                            return Err(None);
                        }
                        weight = Some(FontWeightValue::Absolute(n as u16));
                        i.next();
                    }
                    _ => break,
                }
            }
            push(out, Decl::FontStyle(style.unwrap_or(FontStyle::Normal)));
            push(out, Decl::FontWeight(weight.unwrap_or(FontWeightValue::Absolute(400))));
            parse_into("font-size", i, out)?;
            if i.eat(Tok::Delim('/')) {
                parse_into("line-height", i, out)?;
            } else {
                push(out, Decl::LineHeight(LineHeightValue::Normal));
            }
            if i.at_end() {
                return Err(None);
            }
            parse_into("font-family", i, out)?;
        }
        "line-height" => {
            let v = if i.eat_ident("normal") {
                LineHeightValue::Normal
            } else if let Some(n) = i.number() {
                LineHeightValue::Number(n.max(0.0))
            } else {
                LineHeightValue::Length(non_negative(i).ok_or(None)?)
            };
            push(out, Decl::LineHeight(v));
        }
        "text-align" => push(
            out,
            Decl::TextAlign(
                kw!("start" => TextAlign::Start, "end" => TextAlign::End, "left" => TextAlign::Left,
            "right" => TextAlign::Right, "center" => TextAlign::Center,
            "-webkit-left" => TextAlign::LegacyLeft, "-moz-left" => TextAlign::LegacyLeft,
            "-webkit-right" => TextAlign::LegacyRight, "-moz-right" => TextAlign::LegacyRight,
            "-webkit-center" => TextAlign::LegacyCenter, "-moz-center" => TextAlign::LegacyCenter,
            "justify" => return Err(Some(DeclError::Planned { milestone: "M1" }))),
            ),
        ),
        "direction" => push(
            out,
            Decl::Direction(kw!("ltr" => TextDirection::Ltr, "rtl" => TextDirection::Rtl)),
        ),
        "letter-spacing" => {
            let v = if i.eat_ident("normal") {
                Length::ZERO
            } else {
                i.length().ok_or(None)?
            };
            push(out, Decl::LetterSpacing(v));
        }
        "content" => {
            let content = if i.eat_ident("normal") {
                Content::Normal
            } else if i.eat_ident("none") {
                Content::None
            } else {
                let mut parts = Vec::new();
                while let Some(t) = i.peek() {
                    match t {
                        Tok::Str(s) => {
                            i.pos += 1;
                            parts.push(ContentPart::Text(unescape(s).into()));
                        }
                        Tok::Function(f) if f.eq_ignore_ascii_case("attr") => {
                            i.pos += 1;
                            let mut args = i.args().ok_or(None)?;
                            let name = args.ident().ok_or(None)?;
                            if !args.at_end() {
                                return Err(None);
                            }
                            parts.push(ContentPart::Attr(lowercase(name).as_str().into()));
                        }
                        Tok::Ident(q) if q.to_ascii_lowercase().ends_with("quote") => {
                            return Err(Some(DeclError::UnsupportedValue {
                                reason: "quotes aren't supported in `content`; write the quote marks as a string",
                            }));
                        }
                        Tok::Function(f) if f.eq_ignore_ascii_case("counter") || f.eq_ignore_ascii_case("counters") => {
                            return Err(Some(DeclError::UnsupportedValue {
                                reason: "counters aren't supported in `content`",
                            }));
                        }
                        _ => return Err(None),
                    }
                }
                if parts.is_empty() {
                    return Err(None);
                }
                Content::Parts(parts.into())
            };
            push(out, Decl::Content(content));
        }
        "vertical-align" => {
            let d = if matches!(i.peek(), Some(Tok::Ident(_))) {
                Decl::VerticalAlign(kw!("baseline" => VerticalAlign::Baseline, "sub" => VerticalAlign::Sub,
                    "super" => VerticalAlign::Super, "text-top" => VerticalAlign::TextTop,
                    "text-bottom" => VerticalAlign::TextBottom, "middle" => VerticalAlign::Middle,
                    "top" => VerticalAlign::Top, "bottom" => VerticalAlign::Bottom))
            } else {
                Decl::VerticalAlignLength(i.length().ok_or(None)?)
            };
            push(out, d);
        }
        "text-transform" => {
            if let Some(Tok::Ident(v)) = i.peek()
                && matches!(lowercase(v).as_str(), "full-width" | "full-size-kana" | "math-auto")
            {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig's text transforms are none, uppercase, lowercase and capitalize",
                }));
            }
            push(
                out,
                Decl::TextTransform(
                    kw!("none" => TextTransform::None, "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase, "capitalize" => TextTransform::Capitalize),
                ),
            );
        }
        "text-decoration" => {
            let (mut lines, mut color, mut style) = (None, None, None);
            while !i.at_end() {
                if let Some(l) = decoration_lines_opt(i)? {
                    if lines.replace(l).is_some() {
                        return Err(None);
                    }
                } else if let Some(s) = decoration_style_opt(i) {
                    if style.replace(s).is_some() {
                        return Err(None);
                    }
                } else if let Some(c) = i.color() {
                    if color.replace(c).is_some() {
                        return Err(None);
                    }
                } else {
                    return Err(None);
                }
            }
            push(out, Decl::TextDecorationLine(lines.unwrap_or_default()));
            push(
                out,
                Decl::TextDecorationColor(color.unwrap_or(ColorValue::CurrentColor)),
            );
            push(out, Decl::TextDecorationStyle(style.unwrap_or_default()));
        }
        "text-decoration-line" => push(out, Decl::TextDecorationLine(decoration_lines_opt(i)?.ok_or(None)?)),
        "text-decoration-color" => push(out, Decl::TextDecorationColor(i.color().ok_or(None)?)),
        "text-decoration-style" => push(out, Decl::TextDecorationStyle(decoration_style_opt(i).ok_or(None)?)),
        "text-overflow" => {
            if matches!(i.peek(), Some(Tok::Str(_))) {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig ends an overflowing line with `…` or nothing; use `ellipsis`",
                }));
            }
            push(
                out,
                Decl::TextOverflow(kw!("clip" => TextOverflow::Clip, "ellipsis" => TextOverflow::Ellipsis)),
            );
        }
        "white-space" => push(
            out,
            Decl::WhiteSpace(kw!("normal" => WhiteSpace::Normal, "nowrap" => WhiteSpace::NoWrap,
            "pre" => WhiteSpace::Pre, "pre-wrap" => WhiteSpace::PreWrap, "pre-line" => WhiteSpace::PreWrap,
            "break-spaces" => WhiteSpace::PreWrap)),
        ),
        "overflow-wrap" | "word-wrap" => push(
            out,
            Decl::OverflowWrap(
                kw!("normal" => OverflowWrap::Normal, "break-word" => OverflowWrap::BreakWord,
            "anywhere" => OverflowWrap::Anywhere),
            ),
        ),
        "word-break" => push(
            out,
            Decl::WordBreak(kw!("normal" => WordBreak::Normal, "keep-all" => WordBreak::Normal,
            "break-all" => WordBreak::BreakAll, "break-word" => WordBreak::BreakWord)),
        ),
        "object-fit" => push(
            out,
            Decl::ObjectFit(kw!("fill" => ObjectFit::Fill, "contain" => ObjectFit::Contain,
            "cover" => ObjectFit::Cover, "none" => ObjectFit::None, "scale-down" => ObjectFit::ScaleDown)),
        ),
        "object-position" => {
            let at = position(i).ok_or(None)?;
            if edge_offsets(i) {
                return Err(Some(DeclError::UnsupportedValue { reason: EDGE_OFFSETS }));
            }
            push(out, Decl::ObjectPosition(at));
        }
        "image-rendering" => push(
            out,
            Decl::ImageRendering(kw!("auto" => ImageRendering::Auto, "smooth" => ImageRendering::Auto,
            "high-quality" => ImageRendering::Auto, "pixelated" => ImageRendering::Pixelated,
            "crisp-edges" => ImageRendering::Pixelated)),
        ),
        "image-tint" => push(
            out,
            Decl::ImageTint(match i.eat_ident("none") {
                true => None,
                false => Some(i.color().ok_or(None)?),
            }),
        ),
        "visibility" => push(
            out,
            Decl::Visibility(
                kw!("visible" => Visibility::Visible, "hidden" => Visibility::Hidden, "collapse" => Visibility::Hidden),
            ),
        ),
        "cursor" => push(out, Decl::Cursor(i.ident().ok_or(None)?.to_ascii_lowercase().into())),
        "pointer-events" => push(
            out,
            Decl::PointerEvents(kw!("auto" => PointerEvents::Auto, "none" => PointerEvents::None)),
        ),
        "user-select" => push(
            out,
            Decl::UserSelect(kw!("auto" => None, "none" => Some(UserSelect::None), "text" => Some(UserSelect::Text))),
        ),
        "touch-action" => push(out, Decl::TouchAction(touch_action(i)?)),
        "scrollbar-width" => push(
            out,
            Decl::ScrollbarWidth(
                kw!("auto" => ScrollbarWidth::Auto, "thin" => ScrollbarWidth::Thin, "none" => ScrollbarWidth::None),
            ),
        ),
        "scrollbar-color" => {
            let colors = if i.eat_ident("auto") {
                None
            } else {
                Some((i.color().ok_or(None)?, i.color().ok_or(None)?))
            };
            push(out, Decl::ScrollbarColor(colors))
        }
        _ => return Err(None),
    }
    Ok(())
}
