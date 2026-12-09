//! Parsers for the values properties share: times, easings, shapes, positions, alignment, lines.

use super::*;

/// A comma-separated list, none of it empty.
pub(crate) fn comma_list<T>(
    i: &mut Input<'_, '_>,
    item: impl Fn(&mut Input<'_, '_>) -> Option<T>,
) -> Result<Arc<[T]>, Option<DeclError>> {
    comma_list_err(i, |i| item(i).ok_or(None))
}

/// [`comma_list`] with an item that can say why it's wrong.
pub(crate) fn comma_list_err<T>(
    i: &mut Input<'_, '_>,
    item: impl Fn(&mut Input<'_, '_>) -> Result<T, Option<DeclError>>,
) -> Result<Arc<[T]>, Option<DeclError>> {
    if i.ends_in_comma() {
        return Err(None);
    }
    let mut out = Vec::new();
    while !i.at_end() {
        let mut part = i.until_comma();
        out.push(item(&mut part)?);
        if !part.at_end() {
            return Err(None);
        }
    }
    if out.is_empty() {
        return Err(None);
    }
    Ok(out.into())
}

/// A `<time>` in seconds: `s` or `ms` (a bare number isn't one, not even 0).
pub(crate) fn time(i: &mut Input<'_, '_>) -> Option<f32> {
    let Some(Tok::Dimension(v, unit)) = i.peek() else {
        return None;
    };
    let v = match lowercase(unit).as_ref() {
        "s" => v,
        "ms" => v / 1000.0,
        _ => return None,
    };
    i.next();
    Some(v)
}

/// A `transition-property` name other than `none`: one Sprig animates, or one it doesn't (reported, see
/// [`crate::sheet`]). The CSS-wide keywords aren't names.
pub(crate) fn transition_property(name: &str) -> Option<TransitionProperty> {
    if name.starts_with("--") && name.len() > 2 {
        return Some(TransitionProperty::Custom(Arc::from(name)));
    }
    let name = lowercase(name);
    if matches!(
        name.as_ref(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    ) {
        return None;
    }
    Some(match name.as_ref() {
        "all" => TransitionProperty::All,
        n => match Animatable::from_name(n) {
            Some(a) => TransitionProperty::One(a),
            None => TransitionProperty::Other(Arc::from(n)),
        },
    })
}

/// An easing function.
pub(crate) fn easing(i: &mut Input<'_, '_>) -> Result<Easing, Option<DeclError>> {
    match i.peek().ok_or(None)? {
        Tok::Ident(s) => {
            let e = Easing::named(&lowercase(s)).ok_or(None)?;
            i.next();
            Ok(e)
        }
        Tok::Function(f) => {
            let f = lowercase(f);
            i.next();
            let mut a = i.args().ok_or(None)?;
            let e = match f.as_ref() {
                "cubic-bezier" => {
                    let mut v = [0.0; 4];
                    for (k, slot) in v.iter_mut().enumerate() {
                        if k > 0 && !a.eat(Tok::Comma) {
                            return Err(None);
                        }
                        *slot = a.number().ok_or(None)?;
                    }
                    if !(0.0..=1.0).contains(&v[0]) || !(0.0..=1.0).contains(&v[2]) {
                        return Err(None);
                    }
                    Easing::CubicBezier(v)
                }
                "steps" => {
                    let n = a.number().ok_or(None)?;
                    if n < 1.0 || n.fract() != 0.0 {
                        return Err(None);
                    }
                    let position = if a.eat(Tok::Comma) {
                        match a.ident().map(lowercase).as_deref() {
                            Some("jump-start" | "start") => StepPosition::Start,
                            Some("jump-end" | "end") => StepPosition::End,
                            Some("jump-none") => StepPosition::None,
                            Some("jump-both") => StepPosition::Both,
                            _ => return Err(None),
                        }
                    } else {
                        StepPosition::End
                    };
                    if position == StepPosition::None && n < 2.0 {
                        return Err(None);
                    }
                    Easing::Steps(n as u32, position)
                }
                "linear" => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "linear() with stops isn't supported yet; use cubic-bezier() or steps()",
                    }));
                }
                _ => return Err(None),
            };
            if !a.at_end() {
                return Err(None);
            }
            Ok(e)
        }
        _ => Err(None),
    }
}

/// Whether `s` is a CSS-wide keyword, which isn't a name.
pub(crate) fn is_wide_keyword(s: &str) -> bool {
    matches!(
        lowercase(s).as_ref(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    )
}

/// An `animation-name` entry: `None` for `none`. The CSS-wide keywords aren't names.
pub(crate) fn animation_name(i: &mut Input<'_, '_>) -> Option<Option<Arc<str>>> {
    match i.next()? {
        Tok::Str(s) => Some(Some(Arc::from(s))),
        Tok::Ident(s) => match lowercase(s).as_ref() {
            "none" => Some(None),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default" => None,
            _ => Some(Some(Arc::from(s))),
        },
        _ => None,
    }
}

/// An `animation-iteration-count` entry: `infinite` or a number, not negative.
pub(crate) fn iteration_count(i: &mut Input<'_, '_>) -> Option<f32> {
    if i.eat_ident("infinite") {
        return Some(f32::INFINITY);
    }
    i.number().filter(|n| *n >= 0.0)
}

/// An `animation-play-state` entry: whether it's `paused`.
pub(crate) fn play_state(i: &mut Input<'_, '_>) -> Option<bool> {
    match lowercase(i.ident()?).as_ref() {
        "running" => Some(false),
        "paused" => Some(true),
        _ => None,
    }
}

/// The `animation` shorthand: per entry, a name, a duration, an easing, a delay, a count, a direction, a fill and
/// a play state, in any order, the first time the duration. A keyword is taken as a direction, fill or state
/// before it's taken as the name, as CSS has it.
pub(crate) fn animation_shorthand(i: &mut Input<'_, '_>) -> Result<Animations, Option<DeclError>> {
    type Entry = (Option<Arc<str>>, f32, Easing, f32, f32, Direction, Fill, bool);
    let entries: Arc<[Entry]> = comma_list_err(i, |i| {
        let (mut name, mut times, mut ease) = (None, Vec::new(), None);
        let (mut count, mut direction, mut fill, mut paused) = (None, None, None, None);
        while !i.at_end() {
            if let Some(t) = time(i) {
                if times.len() == 2 {
                    return Err(None);
                }
                times.push(t);
                continue;
            }
            if count.is_none()
                && let Some(n) = match i.peek() {
                    Some(Tok::Number(_)) => i.number(),
                    Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("infinite") => iteration_count(i),
                    _ => None,
                }
            {
                if n < 0.0 {
                    return Err(None);
                }
                count = Some(n);
                continue;
            }
            let is_easing = match i.peek() {
                Some(Tok::Function(_)) => true,
                Some(Tok::Ident(s)) => Easing::named(&lowercase(s)).is_some(),
                _ => false,
            };
            if is_easing && ease.is_none() {
                ease = Some(easing(i)?);
                continue;
            }
            if let Some(Tok::Ident(s)) = i.peek() {
                let s = lowercase(s);
                if direction.is_none()
                    && let Some(d) = Direction::named(&s)
                {
                    i.next();
                    direction = Some(d);
                    continue;
                }
                if fill.is_none()
                    && s != "none"
                    && let Some(f) = Fill::named(&s)
                {
                    i.next();
                    fill = Some(f);
                    continue;
                }
                if paused.is_none() && matches!(s.as_ref(), "running" | "paused") {
                    paused = play_state(i);
                    continue;
                }
            }
            if name.is_some() {
                return Err(None);
            }
            name = Some(animation_name(i).ok_or(None)?);
        }
        let duration = times.first().copied().unwrap_or(0.0);
        if duration < 0.0 {
            return Err(None);
        }
        Ok((
            name.flatten(),
            duration,
            ease.unwrap_or(Easing::EASE),
            times.get(1).copied().unwrap_or(0.0),
            count.unwrap_or(1.0),
            direction.unwrap_or_default(),
            fill.unwrap_or_default(),
            paused.unwrap_or(false),
        ))
    })?;
    Ok(Animations {
        name: entries.iter().map(|e| e.0.clone()).collect(),
        duration: entries.iter().map(|e| e.1).collect(),
        easing: entries.iter().map(|e| e.2).collect(),
        delay: entries.iter().map(|e| e.3).collect(),
        iterations: entries.iter().map(|e| e.4).collect(),
        direction: entries.iter().map(|e| e.5).collect(),
        fill: entries.iter().map(|e| e.6).collect(),
        paused: entries.iter().map(|e| e.7).collect(),
    })
}

/// The `transition` shorthand: per entry, a property (or `none`, alone), a duration, an easing and a delay, in
/// any order, the first time the duration.
pub(crate) fn transition_shorthand(i: &mut Input<'_, '_>) -> Result<Transitions, Option<DeclError>> {
    let entries = comma_list_err(i, |i| {
        let (mut property, mut times, mut ease, mut behavior) = (None, Vec::new(), None, false);
        while !i.at_end() {
            if let Some(t) = time(i) {
                if times.len() == 2 {
                    return Err(None);
                }
                times.push(t);
                continue;
            }
            let is_easing = match i.peek() {
                Some(Tok::Function(_)) => true,
                Some(Tok::Ident(s)) => Easing::named(&lowercase(s)).is_some(),
                _ => false,
            };
            if is_easing && ease.is_none() {
                ease = Some(easing(i)?);
                continue;
            }
            let name = i.ident().ok_or(None)?;
            if !behavior && matches!(lowercase(name).as_ref(), "normal" | "allow-discrete") {
                behavior = true;
                continue;
            }
            if property.is_some() {
                return Err(None);
            }
            property = Some(if name.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(transition_property(name).ok_or(None)?)
            });
        }
        let duration = times.first().copied().unwrap_or(0.0);
        if duration < 0.0 {
            return Err(None);
        }
        Ok((
            property.unwrap_or(Some(TransitionProperty::All)),
            duration,
            times.get(1).copied().unwrap_or(0.0),
            ease.unwrap_or(Easing::EASE),
        ))
    })?;
    // `none` only on its own.
    if entries.len() > 1 && entries.iter().any(|e| e.0.is_none()) {
        return Err(None);
    }
    Ok(Transitions {
        property: entries.iter().filter_map(|e| e.0.clone()).collect(),
        duration: entries.iter().map(|e| e.1).collect(),
        delay: entries.iter().map(|e| e.2).collect(),
        easing: entries.iter().map(|e| e.3).collect(),
    })
}

pub(crate) fn side(name: &str) -> usize {
    match name {
        "top" => 0,
        "right" => 1,
        "bottom" => 2,
        _ => 3,
    }
}

/// A `mask` value: `none`, `url(#id)` or one gradient.
pub(crate) fn mask(i: &mut Input<'_, '_>) -> Result<MaskValue, Option<DeclError>> {
    if i.eat_ident("none") {
        return Ok(MaskValue::None);
    }
    if let Some(url) = take_url(i) {
        let id = url?.strip_prefix('#').ok_or(Some(DeclError::UnsupportedValue {
            reason: "a mask's url() names an svg mask element by #id; images aren't loaded",
        }))?;
        return Ok(MaskValue::Url(id.into()));
    }
    let Some(Tok::Function(f)) = i.next() else {
        return Err(None);
    };
    let lower = lowercase(f);
    let mut a = i.args().ok_or(None)?;
    if !lower.ends_with("gradient") {
        return Err(None);
    }
    let g = gradient(f, &mut a).ok_or(None)?;
    if i.eat(Tok::Comma) {
        return Err(Some(DeclError::UnsupportedValue {
            reason: "Sprig masks with one layer",
        }));
    }
    Ok(MaskValue::Image(Arc::new(g)))
}

/// A `url()`, unquoted or quoted, if one is next: the address it names, or `Err` when it's malformed.
pub(crate) fn take_url<'a>(i: &mut Input<'_, 'a>) -> Option<Result<&'a str, Option<DeclError>>> {
    match i.peek()? {
        Tok::Url(s) => {
            i.next();
            Some(Ok(s))
        }
        Tok::Function(f) if f.eq_ignore_ascii_case("url") => {
            i.next();
            let Some(mut a) = i.args() else {
                return Some(Err(None));
            };
            Some(match a.next() {
                Some(Tok::Str(s)) if a.at_end() => Ok(s),
                _ => Err(None),
            })
        }
        _ => None,
    }
}

/// A `clip-path` value.
pub(crate) fn clip_path(i: &mut Input<'_, '_>) -> Option<ClipPathValue> {
    if i.eat_ident("none") {
        return Some(ClipPathValue::None);
    }
    if let Some(url) = take_url(i) {
        return Some(ClipPathValue::Url(url.ok()?.strip_prefix('#')?.into()));
    }
    let Some(Tok::Function(f)) = i.next() else {
        return None;
    };
    let mut a = i.args()?;
    let shape = match lowercase(f).as_str() {
        "inset" => {
            let lengths = |a: &mut Input<'_, '_>| {
                let mut v = Vec::with_capacity(4);
                while v.len() < 4
                    && let Some(l) = a.length()
                {
                    v.push(l);
                }
                Some(match v[..] {
                    [a] => [a, a, a, a],
                    [a, b] => [a, b, a, b],
                    [a, b, c] => [a, b, c, b],
                    [a, b, c, d] => [a, b, c, d],
                    _ => return None,
                })
            };
            let insets = lengths(&mut a)?;
            let radii = if a.eat_ident("round") {
                lengths(&mut a)?
            } else {
                [Length::ZERO; 4]
            };
            BasicShape::Inset { insets, radii }
        }
        "circle" => BasicShape::Circle {
            radius: shape_radius(&mut a).unwrap_or(ShapeRadius::ClosestSide),
            at: at_position(&mut a)?,
        },
        "ellipse" => {
            let (rx, ry) = match shape_radius(&mut a) {
                Some(rx) => (rx, shape_radius(&mut a)?),
                None => (ShapeRadius::ClosestSide, ShapeRadius::ClosestSide),
            };
            BasicShape::Ellipse {
                rx,
                ry,
                at: at_position(&mut a)?,
            }
        }
        "polygon" => {
            let rule = shape_rule(&mut a)?;
            let mut points = Vec::new();
            loop {
                points.push((a.length()?, a.length()?));
                if !a.eat(Tok::Comma) {
                    break;
                }
            }
            BasicShape::Polygon {
                rule,
                points: points.into(),
            }
        }
        "path" => {
            let rule = shape_rule(&mut a)?;
            let Some(Tok::Str(d)) = a.next() else {
                return None;
            };
            BasicShape::Path { rule, d: d.into() }
        }
        _ => return None,
    };
    a.at_end().then(|| ClipPathValue::Shape(Arc::new(shape)))
}

/// A basic shape's radius, if one is next.
pub(crate) fn shape_radius(i: &mut Input<'_, '_>) -> Option<ShapeRadius> {
    if i.eat_ident("closest-side") {
        return Some(ShapeRadius::ClosestSide);
    }
    if i.eat_ident("farthest-side") {
        return Some(ShapeRadius::FarthestSide);
    }
    if matches!(i.peek(), Some(Tok::Dimension(v, _) | Tok::Percentage(v) | Tok::Number(v)) if v < 0.0) {
        return None;
    }
    i.length().map(ShapeRadius::Length)
}

/// A basic shape's `at <position>`, centered without one; `None` when what follows `at` isn't a position.
pub(crate) fn at_position(i: &mut Input<'_, '_>) -> Option<(Length, Length)> {
    if !i.eat_ident("at") {
        return Some((Length::Percent(50.0), Length::Percent(50.0)));
    }
    position(i)
}

/// A `<position>` of one or two values, if one is next (nothing is consumed when it isn't): each a length or a
/// keyword, which says which axis it's on; lengths and `center` fill x first, then y, and a side left out is
/// centered.
pub(crate) fn position(i: &mut Input<'_, '_>) -> Option<(Length, Length)> {
    let mut t = i.clone();
    let mut x = None;
    let mut y = None;
    let mut either = Vec::new();
    for _ in 0..2 {
        if let Some(l) = t.length() {
            either.push(l);
            continue;
        }
        let Some(Tok::Ident(k)) = t.peek() else { break };
        let v = match lowercase(k).as_str() {
            "left" => (Some(0.0), None),
            "right" => (Some(100.0), None),
            "top" => (None, Some(0.0)),
            "bottom" => (None, Some(100.0)),
            "center" => (None, None),
            _ => break,
        };
        t.next();
        let taken = match v {
            (Some(p), _) => x.replace(Length::Percent(p)).is_some(),
            (_, Some(p)) => y.replace(Length::Percent(p)).is_some(),
            _ => {
                either.push(Length::Percent(50.0));
                false
            }
        };
        if taken {
            return None;
        }
    }
    if x.is_none() && y.is_none() && either.is_empty() {
        return None;
    }
    for l in either {
        if x.is_none() {
            x = Some(l);
        } else if y.is_none() {
            y = Some(l);
        } else {
            return None;
        }
    }
    *i = t;
    let center = Length::Percent(50.0);
    Some((x.unwrap_or(center), y.unwrap_or(center)))
}

/// Why a three or four value position is refused.
pub(crate) const EDGE_OFFSETS: &str = "positions from an edge (`right 10px bottom 5px`) aren't supported; use \
                            `calc(100% - 10px) calc(100% - 5px)`";

/// Whether a position's third value is next: a length or a position keyword.
pub(crate) fn edge_offsets(i: &mut Input<'_, '_>) -> bool {
    let mut t = i.clone();
    t.length().is_some()
        || ["left", "right", "top", "bottom", "center"]
            .iter()
            .any(|k| t.eat_ident(k))
}

/// One background layer's `background-size`, if one is next.
pub(crate) fn bg_size(i: &mut Input<'_, '_>) -> Option<BgSize> {
    if i.eat_ident("cover") {
        return Some(BgSize::Cover);
    }
    if i.eat_ident("contain") {
        return Some(BgSize::Contain);
    }
    // A side: `Some(None)` for auto, `None` when neither is next.
    fn side(i: &mut Input<'_, '_>) -> Option<Option<Length>> {
        if i.eat_ident("auto") {
            return Some(None);
        }
        if matches!(i.peek(), Some(Tok::Dimension(v, _) | Tok::Percentage(v) | Tok::Number(v)) if v < 0.0) {
            return None;
        }
        i.length().map(Some)
    }
    let w = side(i)?;
    Some(BgSize::Size(w, side(i).flatten()))
}

/// Why `background-repeat: space` is refused.
pub(crate) const SPACE: &str = "`space` would need gaps between tiles; use `repeat` or `round`";

/// One background layer's `background-repeat`, x then y, if one is next; `space` is refused with a reason.
pub(crate) fn bg_repeat(i: &mut Input<'_, '_>) -> Result<Option<[BgRepeat; 2]>, Option<DeclError>> {
    if i.eat_ident("repeat-x") {
        return Ok(Some([BgRepeat::Repeat, BgRepeat::NoRepeat]));
    }
    if i.eat_ident("repeat-y") {
        return Ok(Some([BgRepeat::NoRepeat, BgRepeat::Repeat]));
    }
    fn one(i: &mut Input<'_, '_>) -> Result<Option<BgRepeat>, Option<DeclError>> {
        let Some(Tok::Ident(s)) = i.peek() else {
            return Ok(None);
        };
        let r = match lowercase(s).as_str() {
            "repeat" => BgRepeat::Repeat,
            "no-repeat" => BgRepeat::NoRepeat,
            "round" => BgRepeat::Round,
            "space" => return Err(Some(DeclError::UnsupportedValue { reason: SPACE })),
            _ => return Ok(None),
        };
        i.next();
        Ok(Some(r))
    }
    let Some(x) = one(i)? else {
        return Ok(None);
    };
    Ok(Some([x, one(i)?.unwrap_or(x)]))
}

/// A list of background layers' values, `None` when every one is the initial value.
pub(crate) fn layer_list<T: PartialEq>(list: Vec<T>, initial: T) -> Option<Arc<[T]>> {
    list.iter().any(|v| *v != initial).then(|| list.into())
}

/// A polygon's or path's leading `nonzero,` or `evenodd,`.
pub(crate) fn shape_rule(i: &mut Input<'_, '_>) -> Option<FillRule> {
    let rule = if i.eat_ident("evenodd") {
        FillRule::EvenOdd
    } else if i.eat_ident("nonzero") {
        FillRule::NonZero
    } else {
        return Some(FillRule::NonZero);
    };
    i.eat(Tok::Comma).then_some(rule)
}

/// One to four values expanded to top, right, bottom, left.
pub(crate) fn four<'t, 'a, T: Copy>(
    i: &mut Input<'t, 'a>,
    mut one: impl FnMut(&mut Input<'t, 'a>) -> Option<T>,
) -> Result<[T; 4], Option<DeclError>> {
    let mut v = Vec::with_capacity(4);
    while v.len() < 4 && !i.at_end() {
        v.push(one(i).ok_or(None)?);
    }
    Ok(match v[..] {
        [a] => [a, a, a, a],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return Err(None),
    })
}

/// A length in SVG's user units: a CSS length, or a bare number of pixels.
pub(crate) fn user_length(i: &mut Input<'_, '_>) -> Option<Length> {
    match i.peek()? {
        Tok::Number(v) => {
            i.next();
            Some(Length::Px(v))
        }
        _ => i.length(),
    }
}

/// A length that can't be negative. A negative one doesn't parse, but a math function's is clamped to 0, as CSS
/// has it (when it's known only at layout, by `max(0, ...)`).
pub(crate) fn non_negative(i: &mut Input<'_, '_>) -> Option<Length> {
    let math = i.at_math();
    let l = i.length()?;
    let v = match l {
        Length::Calc(c) => return c.at_least_zero(),
        Length::Px(v)
        | Length::Percent(v)
        | Length::Em(v)
        | Length::Rem(v)
        | Length::Vw(v)
        | Length::Vh(v)
        | Length::Vmin(v)
        | Length::Vmax(v)
        | Length::Lh(v)
        | Length::Rlh(v) => v,
    };
    match v >= 0.0 {
        true => Some(l),
        false => math.then_some(Length::ZERO),
    }
}

pub(crate) fn overflow(i: &mut Input<'_, '_>) -> Result<Overflow, Option<DeclError>> {
    match i.ident().map(lowercase).as_deref() {
        Some("visible") => Ok(Overflow::Visible),
        Some("hidden" | "clip") => Ok(Overflow::Hidden),
        Some("scroll" | "auto") => Ok(Overflow::Scroll),
        _ => Err(None),
    }
}

pub(crate) fn flex_direction(i: &mut Input<'_, '_>) -> Result<FlexDirection, Option<DeclError>> {
    match i.ident().map(lowercase).as_deref() {
        Some("row") => Ok(FlexDirection::Row),
        Some("row-reverse") => Ok(FlexDirection::RowReverse),
        Some("column") => Ok(FlexDirection::Column),
        Some("column-reverse") => Ok(FlexDirection::ColumnReverse),
        _ => Err(None),
    }
}

/// `nowrap`, or `wrap` or `wrap-reverse` and `balance` in either order (each at most once, at least one of them).
pub(crate) fn flex_wrap(i: &mut Input<'_, '_>) -> Result<FlexWrap, Option<DeclError>> {
    let (mut wrap, mut balance) = (None, false);
    while let Some(Tok::Ident(s)) = i.peek() {
        match lowercase(s).as_ref() {
            "nowrap" if wrap.is_none() && !balance => {
                i.next();
                return Ok(FlexWrap::NoWrap);
            }
            "wrap" if wrap.is_none() => wrap = Some(FlexWrap::Wrap),
            "wrap-reverse" if wrap.is_none() => wrap = Some(FlexWrap::WrapReverse),
            "balance" if !balance => balance = true,
            _ => break,
        }
        i.next();
    }
    match (wrap, balance) {
        (Some(FlexWrap::WrapReverse), true) => Ok(FlexWrap::BalanceReverse),
        (_, true) => Ok(FlexWrap::Balance),
        (Some(w), false) => Ok(w),
        (None, false) => Err(None),
    }
}

/// A `safe` or `unsafe` before a positional alignment, consumed, if one is next.
pub(crate) fn align_safety(i: &mut Input<'_, '_>) -> AlignSafety {
    if i.eat_ident("safe") {
        AlignSafety::Safe
    } else if i.eat_ident("unsafe") {
        AlignSafety::Unsafe
    } else {
        AlignSafety::Default
    }
}

pub(crate) fn content_align(i: &mut Input<'_, '_>) -> Result<Option<Aligned<ContentAlign>>, Option<DeclError>> {
    let safety = align_safety(i);
    let positional = |keyword| Ok(Some(Aligned { keyword, safety }));
    let distributed = |keyword| match safety {
        AlignSafety::Default => Ok(Some(Aligned { keyword, safety })),
        _ => Err(None),
    };
    match i.ident().map(lowercase).as_deref() {
        Some("normal") if safety == AlignSafety::Default => Ok(None),
        Some("start" | "left") => positional(ContentAlign::Start),
        Some("end" | "right") => positional(ContentAlign::End),
        Some("flex-start") => positional(ContentAlign::FlexStart),
        Some("flex-end") => positional(ContentAlign::FlexEnd),
        Some("center") => positional(ContentAlign::Center),
        Some("stretch") => distributed(ContentAlign::Stretch),
        Some("space-between") => distributed(ContentAlign::SpaceBetween),
        Some("space-around") => distributed(ContentAlign::SpaceAround),
        Some("space-evenly") => distributed(ContentAlign::SpaceEvenly),
        _ => Err(None),
    }
}

/// A flex basis: a size, or `content`.
pub(crate) fn flex_basis(i: &mut Input<'_, '_>) -> Option<Size> {
    if i.eat_ident("content") {
        return Some(Size::Content);
    }
    i.size(false)
}

pub(crate) fn item_align(i: &mut Input<'_, '_>) -> Result<Option<Aligned<ItemAlign>>, Option<DeclError>> {
    let safety = align_safety(i);
    let positional = |keyword| Ok(Some(Aligned { keyword, safety }));
    let plain = |keyword| match safety {
        AlignSafety::Default => Ok(Some(Aligned { keyword, safety })),
        _ => Err(None),
    };
    match i.ident().map(lowercase).as_deref() {
        Some("normal") if safety == AlignSafety::Default => Ok(None),
        Some("start" | "left") => positional(ItemAlign::Start),
        Some("end" | "right") => positional(ItemAlign::End),
        Some("self-start") => positional(ItemAlign::SelfStart),
        Some("self-end") => positional(ItemAlign::SelfEnd),
        Some("flex-start") => positional(ItemAlign::FlexStart),
        Some("flex-end") => positional(ItemAlign::FlexEnd),
        Some("center") => positional(ItemAlign::Center),
        Some("baseline") => plain(ItemAlign::Baseline),
        Some("stretch") => plain(ItemAlign::Stretch),
        _ => Err(None),
    }
}

/// A border style keyword, consumed, if one is next.
pub(crate) fn border_style_opt(i: &mut Input<'_, '_>) -> Result<Option<BorderStyle>, Option<DeclError>> {
    let Some(Tok::Ident(s)) = i.peek() else { return Ok(None) };
    let v = match lowercase(s).as_str() {
        "none" | "hidden" => BorderStyle::None,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        "dotted" => BorderStyle::Dotted,
        _ => return Ok(None),
    };
    i.next();
    Ok(Some(v))
}

/// An outline's style, if next: a border style, or `auto`, which Sprig draws solid.
pub(crate) fn outline_style_opt(i: &mut Input<'_, '_>) -> Result<Option<BorderStyle>, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(Some(BorderStyle::Solid));
    }
    if i.eat_ident("hidden") {
        return Err(None);
    }
    border_style_opt(i)
}

/// An outline's color, if next: a color, or `auto`, the current color.
pub(crate) fn outline_color_opt(i: &mut Input<'_, '_>) -> Result<Option<ColorValue>, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(Some(ColorValue::CurrentColor));
    }
    if let Some(Tok::Ident(v)) = i.peek()
        && lowercase(v) == "invert"
    {
        return Err(Some(DeclError::UnsupportedValue {
            reason: "Sprig doesn't invert what's behind an outline; name a color",
        }));
    }
    Ok(i.color())
}

/// `none`, or any of `underline`, `overline` and `line-through` once each, if next.
pub(crate) fn decoration_lines_opt(i: &mut Input<'_, '_>) -> Result<Option<DecorationLines>, Option<DeclError>> {
    if i.eat_ident("none") {
        return Ok(Some(DecorationLines::default()));
    }
    let mut lines = DecorationLines::default();
    let mut any = false;
    while let Some(Tok::Ident(s)) = i.peek() {
        let slot = match lowercase(s).as_str() {
            "underline" => &mut lines.underline,
            "overline" => &mut lines.overline,
            "line-through" => &mut lines.line_through,
            "blink" => {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig doesn't blink text",
                }));
            }
            _ => break,
        };
        if std::mem::replace(slot, true) {
            return Err(None);
        }
        any = true;
        i.next();
    }
    Ok(any.then_some(lines))
}

/// A `touch-action` value.
pub(crate) fn touch_action(i: &mut Input<'_, '_>) -> Result<TouchAction, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(TouchAction::AUTO);
    }
    if i.eat_ident("manipulation") {
        return Ok(TouchAction::AUTO);
    }
    if i.eat_ident("none") {
        return Ok(TouchAction::NONE);
    }
    let mut t = TouchAction::NONE;
    let mut any = false;
    while let Some(Tok::Ident(s)) = i.peek() {
        let slot = match lowercase(s).as_str() {
            "pan-x" => &mut t.pan_x,
            "pan-y" => &mut t.pan_y,
            "pinch-zoom" => &mut t.pinch_zoom,
            "pan-left" | "pan-right" | "pan-up" | "pan-down" => {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig lets a touch pan both ways along an axis or neither; use `pan-x` or `pan-y`",
                }));
            }
            _ => break,
        };
        if std::mem::replace(slot, true) {
            return Err(None);
        }
        any = true;
        i.next();
    }
    if any { Ok(t) } else { Err(None) }
}

/// A decoration style, consumed, if one is next.
pub(crate) fn decoration_style_opt(i: &mut Input<'_, '_>) -> Option<DecorationStyle> {
    let Some(Tok::Ident(s)) = i.peek() else {
        return None;
    };
    let style = match lowercase(s).as_str() {
        "solid" => DecorationStyle::Solid,
        "double" => DecorationStyle::Double,
        "dotted" => DecorationStyle::Dotted,
        "dashed" => DecorationStyle::Dashed,
        "wavy" => DecorationStyle::Wavy,
        _ => return None,
    };
    i.next();
    Some(style)
}
