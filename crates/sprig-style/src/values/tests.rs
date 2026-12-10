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

#[test]
fn filter_lists() {
    let f = |s| with(s, filters).map(|v| v.to_vec());
    assert_eq!(f("none"), Some(vec![]));
    assert_eq!(
        f("blur(2px) grayscale(50%) hue-rotate(0.5turn)"),
        Some(vec![
            FilterFn::Blur(Length::Px(2.0)),
            FilterFn::Grayscale(0.5),
            FilterFn::HueRotate(180.0)
        ])
    );
    // Amounts default to 1 and some cap there; a blur and a turn default to none.
    assert_eq!(
        f("invert() opacity(3) brightness(150%) blur() hue-rotate()"),
        Some(vec![
            FilterFn::Invert(1.0),
            FilterFn::Opacity(1.0),
            FilterFn::Brightness(1.5),
            FilterFn::Blur(Length::Px(0.0)),
            FilterFn::HueRotate(0.0),
        ])
    );
    let shadow = |s| match f(s)?.as_slice() {
        [FilterFn::DropShadow(s)] => Some(*s),
        _ => None,
    };
    let s = shadow("drop-shadow(1px 2px 3px red)").unwrap();
    assert_eq!((s.x, s.y, s.blur), (Length::Px(1.0), Length::Px(2.0), Length::Px(3.0)));
    assert_eq!(s.color, ColorValue::Color(Color::rgba(1.0, 0.0, 0.0, 1.0)));
    let s = shadow("drop-shadow(1px 2px)").unwrap();
    assert_eq!((s.blur, s.color), (Length::Px(0.0), ColorValue::CurrentColor));
    for bad in [
        "blur(-1px)",
        "blur(10%)",
        "saturate(-1)",
        "none blur(1px)",
        "glow(1)",
        "drop-shadow(1px)",
        "",
    ] {
        assert_eq!(f(bad), None, "{bad}");
    }
}
