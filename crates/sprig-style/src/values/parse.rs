//! Parsing colors, gradients, shadows, tracks and grid templates.

use super::*;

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
pub(crate) fn color_args(a: &mut Input<'_, '_>) -> Option<(Vec<Tok<'static>>, Option<f32>)> {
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

pub(crate) fn rgb_function(a: &mut Input<'_, '_>) -> Option<Color> {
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

pub(crate) fn hsl_function(a: &mut Input<'_, '_>) -> Option<Color> {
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

pub(crate) fn shadow_list(input: &mut Input<'_, '_>, text: bool) -> Option<Arc<[Shadow]>> {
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

/// A `filter` list: empty for `none`.
pub fn filters(input: &mut Input<'_, '_>) -> Option<Arc<[FilterFn]>> {
    if input.eat_ident("none") {
        return input.at_end().then(|| Arc::from([]));
    }
    let mut out = Vec::new();
    while !input.at_end() {
        let Tok::Function(name) = input.peek()? else {
            return None;
        };
        let name = lowercase(name);
        input.next();
        let mut a = input.args()?;
        // A number or percentage, 1 when left out; negative is invalid, and some cap at 1.
        let mut amount = |cap: bool| -> Option<f32> {
            if a.at_end() {
                return Some(1.0);
            }
            let v = match a.peek()? {
                Tok::Percentage(p) => {
                    a.next();
                    p / 100.0
                }
                _ => a.number()?,
            };
            (v >= 0.0 && a.at_end()).then_some(if cap { v.min(1.0) } else { v })
        };
        let f = match name.as_str() {
            "blur" => FilterFn::Blur(match a.at_end() {
                true => Length::ZERO,
                false => {
                    let l = a.length_no_percent()?;
                    if !a.at_end() || matches!(l, Length::Px(v) if v < 0.0) {
                        return None;
                    }
                    l
                }
            }),
            "brightness" => FilterFn::Brightness(amount(false)?),
            "contrast" => FilterFn::Contrast(amount(false)?),
            "grayscale" => FilterFn::Grayscale(amount(true)?),
            "invert" => FilterFn::Invert(amount(true)?),
            "opacity" => FilterFn::Opacity(amount(true)?),
            "saturate" => FilterFn::Saturate(amount(false)?),
            "sepia" => FilterFn::Sepia(amount(true)?),
            "hue-rotate" => FilterFn::HueRotate(match a.at_end() {
                true => 0.0,
                false => {
                    let d = a.angle()?;
                    a.at_end().then_some(d)?
                }
            }),
            "drop-shadow" => {
                let mut color = None;
                let mut lengths = Vec::new();
                while !a.at_end() {
                    if let Some(l) = a.length_no_percent() {
                        lengths.push(l);
                    } else if color.is_none() {
                        color = Some(a.color()?);
                    } else {
                        return None;
                    }
                }
                if !(2..=3).contains(&lengths.len()) {
                    return None;
                }
                let get = |i: usize| lengths.get(i).copied().unwrap_or(Length::ZERO);
                FilterFn::DropShadow(Shadow {
                    inset: false,
                    x: get(0),
                    y: get(1),
                    blur: get(2),
                    spread: Length::ZERO,
                    color: color.unwrap_or(ColorValue::CurrentColor),
                })
            }
            _ => return None,
        };
        out.push(f);
    }
    (!out.is_empty()).then(|| out.into())
}

pub(crate) fn breadth(input: &mut Input<'_, '_>) -> Option<Breadth> {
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

pub(crate) fn track_size(input: &mut Input<'_, '_>) -> Option<TrackSize> {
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
pub(crate) fn track_list_entry(input: &mut Input<'_, '_>, out: &mut Vec<Track>, repeat: bool) -> Option<()> {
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
pub(crate) fn line_names(input: &mut Input<'_, '_>) -> Option<Arc<[Arc<str>]>> {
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
pub(crate) fn custom_ident(s: &str) -> Option<&str> {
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
pub(crate) fn area_cells(row: &str) -> Option<impl Iterator<Item = Option<&str>>> {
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
