use super::*;
use crate::token::tokenize;

fn parse_str(name: &str, value: &str) -> Result<Vec<Decl>, DeclError> {
    parse(name, &tokenize(value))
}

#[test]
fn table_names_are_unique_and_lowercase() {
    let mut names: Vec<_> = PROPERTIES.iter().map(|p| p.name).collect();
    assert!(
        names
            .iter()
            .all(|n| n.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
    );
    names.sort();
    let n = names.len();
    names.dedup();
    assert_eq!(n, names.len());
}

#[test]
fn every_supported_property_parses_something() {
    let samples: &[(&str, &str)] = &[
        ("inset", "0"),
        ("image-tint", "currentColor"),
        ("border-image", "url(f.png) 8 fill / 4px round"),
        ("border-image-source", "none"),
        ("border-image-slice", "10% 4"),
        ("border-image-width", "auto 2"),
        ("border-image-outset", "1 2px"),
        ("border-image-repeat", "space"),
        ("animation-play-state", "paused"),
        ("aspect-ratio", "16 / 9"),
        ("flex-flow", "column wrap"),
        ("grid-auto-flow", "row dense"),
        ("border-style", "solid"),
        ("border-color", "red"),
        ("border-width", "1px"),
        ("font-family", "\"Inter\", sans-serif"),
        ("cursor", "pointer"),
        ("touch-action", "pan-y pinch-zoom"),
        ("scrollbar-width", "thin"),
        ("scrollbar-color", "#888 transparent"),
        ("background", "red"),
        ("box-shadow", "none"),
        ("position", "absolute"),
        ("box-sizing", "border-box"),
        ("overflow", "hidden"),
        ("overflow-x", "hidden"),
        ("overflow-y", "hidden"),
        ("flex-direction", "column"),
        ("flex-wrap", "wrap"),
        ("font-style", "italic"),
        ("white-space", "nowrap"),
        ("visibility", "hidden"),
        ("object-fit", "cover"),
        ("object-position", "right 20%"),
        ("image-rendering", "pixelated"),
        ("fill-rule", "evenodd"),
        ("clip-rule", "evenodd"),
        ("clip-path", "circle(50%)"),
        ("mask-type", "alpha"),
        ("stroke-linecap", "round"),
        ("text-anchor", "middle"),
        ("dominant-baseline", "central"),
        ("stroke-linejoin", "bevel"),
        ("transform", "rotate(45deg)"),
        ("transform-origin", "left top"),
        ("text-overflow", "ellipsis"),
        ("background-repeat", "no-repeat"),
    ];
    for p in PROPERTIES.iter().filter(|p| p.status == Status::Supported) {
        let value = samples.iter().find(|(n, _)| *n == p.name).map(|(_, v)| *v);
        let candidates: Vec<&str> = match value {
            Some(v) => vec![v],
            None => vec![
                "0",
                "1",
                "auto",
                "red",
                "none",
                "normal",
                "1 / 3",
                "solid",
                "1px solid red",
                "center",
                "1s",
                "ease",
                "ltr",
            ],
        };
        assert!(
            candidates.iter().any(|v| parse_str(p.name, v).is_ok()),
            "{} accepts none of {candidates:?}",
            p.name
        );
    }
}

#[test]
fn flex_wrap_balance_parses() {
    let wrap = |v: &str| parse_str("flex-wrap", v);
    assert_eq!(wrap("balance").unwrap(), [Decl::FlexWrap(FlexWrap::Balance)]);
    assert_eq!(wrap("wrap balance").unwrap(), [Decl::FlexWrap(FlexWrap::Balance)]);
    assert_eq!(
        wrap("balance wrap-reverse").unwrap(),
        [Decl::FlexWrap(FlexWrap::BalanceReverse)]
    );
    assert_eq!(wrap("wrap-reverse").unwrap(), [Decl::FlexWrap(FlexWrap::WrapReverse)]);
    assert_eq!(wrap("nowrap").unwrap(), [Decl::FlexWrap(FlexWrap::NoWrap)]);
    for bad in ["nowrap balance", "balance balance", "wrap wrap-reverse", "no-wrap"] {
        assert!(wrap(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse_str("flex-flow", "column balance").unwrap(),
        [
            Decl::FlexDirection(FlexDirection::Column),
            Decl::FlexWrap(FlexWrap::Balance)
        ]
    );
    assert_eq!(parse_str("flex-line-count", "3").unwrap(), [Decl::FlexLineCount(3)]);
    for bad in ["0", "1.5", "-2", "auto"] {
        assert!(parse_str("flex-line-count", bad).is_err(), "{bad}");
    }
}

#[test]
fn letter_spacing_parses() {
    assert_eq!(
        parse_str("letter-spacing", "normal").unwrap(),
        [Decl::LetterSpacing(Length::ZERO)]
    );
    assert_eq!(
        parse_str("letter-spacing", "-0.5px").unwrap(),
        [Decl::LetterSpacing(Length::Px(-0.5))]
    );
    assert_eq!(
        parse_str("letter-spacing", "0.1em").unwrap(),
        [Decl::LetterSpacing(Length::Em(0.1))]
    );
    assert!(matches!(
        parse_str("letter-spacing", "wide"),
        Err(DeclError::Invalid { .. })
    ));
}

#[test]
fn word_breaking_parses() {
    assert_eq!(
        parse_str("overflow-wrap", "anywhere").unwrap(),
        [Decl::OverflowWrap(OverflowWrap::Anywhere)]
    );
    assert_eq!(
        parse_str("word-wrap", "break-word").unwrap(),
        [Decl::OverflowWrap(OverflowWrap::BreakWord)]
    );
    assert_eq!(
        parse_str("word-break", "break-all").unwrap(),
        [Decl::WordBreak(WordBreak::BreakAll)]
    );
    assert_eq!(
        parse_str("word-break", "keep-all").unwrap(),
        [Decl::WordBreak(WordBreak::Normal)]
    );
    assert!(matches!(
        parse_str("word-break", "loose"),
        Err(DeclError::Invalid { .. })
    ));
}

#[test]
fn alignment_safety_parses() {
    fn a<T>(keyword: T, safety: AlignSafety) -> Option<Aligned<T>> {
        Some(Aligned { keyword, safety })
    }
    assert_eq!(
        parse_str("justify-content", "safe end").unwrap(),
        [Decl::JustifyContent(a(ContentAlign::End, AlignSafety::Safe))]
    );
    assert_eq!(
        parse_str("align-items", "unsafe center").unwrap(),
        [Decl::AlignItems(a(ItemAlign::Center, AlignSafety::Unsafe))]
    );
    assert_eq!(
        parse_str("justify-self", "SAFE self-end").unwrap(),
        [Decl::JustifySelf(a(ItemAlign::SelfEnd, AlignSafety::Safe))]
    );
    assert_eq!(
        parse_str("align-self", "self-start").unwrap(),
        [Decl::AlignSelf(a(ItemAlign::SelfStart, AlignSafety::Default))]
    );
    assert_eq!(
        parse_str("place-content", "center safe end").unwrap(),
        [
            Decl::AlignContent(a(ContentAlign::Center, AlignSafety::Default)),
            Decl::JustifyContent(a(ContentAlign::End, AlignSafety::Safe)),
        ]
    );
    // Only a positional alignment can be safe.
    for (name, value) in [
        ("justify-content", "safe space-between"),
        ("align-content", "unsafe stretch"),
        ("align-items", "safe baseline"),
        ("align-self", "safe auto"),
        ("align-items", "safe normal"),
        ("justify-content", "safe"),
        ("justify-content", "end safe"),
    ] {
        assert!(parse_str(name, value).is_err(), "{name}: {value}");
    }
}

#[test]
fn text_overflow_parses() {
    assert_eq!(
        parse_str("text-overflow", "ellipsis").unwrap(),
        [Decl::TextOverflow(TextOverflow::Ellipsis)]
    );
    assert_eq!(
        parse_str("text-overflow", "CLIP").unwrap(),
        [Decl::TextOverflow(TextOverflow::Clip)]
    );
    assert!(matches!(
        parse_str("text-overflow", "fade"),
        Err(DeclError::Invalid { .. })
    ));
    assert!(matches!(
        parse_str("text-overflow", "\"--\""),
        Err(DeclError::UnsupportedValue { .. })
    ));
}

#[test]
fn text_shadow_parses() {
    let v = parse_str("text-shadow", "0 1px 2px rgba(0,0,0,.5), red 1px 1px").unwrap();
    let [Decl::TextShadow(s)] = &v[..] else { panic!("{v:?}") };
    assert_eq!(
        (s.len(), s[0].blur, s[1].color),
        (2, Length::Px(2.0), ColorValue::Color(Color::from_hex(0xff0000)))
    );
    assert_eq!(
        parse_str("text-shadow", "none").unwrap(),
        [Decl::TextShadow(Arc::from([]))]
    );
    for v in ["inset 1px 1px red", "1px 1px 1px 1px", "1px red"] {
        assert!(
            matches!(parse_str("text-shadow", v), Err(DeclError::Invalid { .. })),
            "{v}"
        );
    }
}

#[test]
fn border_styles_parse() {
    let styles = [
        ("dotted", BorderStyle::Dotted),
        ("double", BorderStyle::Double),
        ("groove", BorderStyle::Groove),
        ("ridge", BorderStyle::Ridge),
        ("inset", BorderStyle::Inset),
        ("outset", BorderStyle::Outset),
    ];
    for (name, style) in styles {
        assert_eq!(
            parse_str("border-top-style", name).unwrap(),
            [Decl::BorderStyle(0, style)]
        );
        assert_eq!(parse_str("outline-style", name).unwrap(), [Decl::OutlineStyle(style)]);
    }
    let border = parse_str("border", "3px RIDGE red").unwrap();
    assert!(
        (0..4).all(|i| border.contains(&Decl::BorderStyle(i, BorderStyle::Ridge))),
        "{border:?}"
    );
}

#[test]
fn outline_parses() {
    let red = ColorValue::Color(Color::from_hex(0xff0000));
    assert_eq!(
        parse_str("outline", "red 2px dashed").unwrap(),
        [
            Decl::OutlineWidth(Length::Px(2.0)),
            Decl::OutlineStyle(BorderStyle::Dashed),
            Decl::OutlineColor(red)
        ]
    );
    assert_eq!(
        parse_str("outline", "none").unwrap(),
        [
            Decl::OutlineWidth(Length::Px(3.0)),
            Decl::OutlineStyle(BorderStyle::None),
            Decl::OutlineColor(ColorValue::CurrentColor)
        ]
    );
    assert_eq!(
        parse_str("outline", "auto").unwrap()[1],
        Decl::OutlineStyle(BorderStyle::Solid)
    );
    assert_eq!(
        parse_str("outline-color", "auto").unwrap(),
        [Decl::OutlineColor(ColorValue::CurrentColor)]
    );
    assert_eq!(
        parse_str("outline-offset", "-2px").unwrap(),
        [Decl::OutlineOffset(Length::Px(-2.0))]
    );
    for (name, value) in [
        ("outline", "2px 3px"),
        ("outline", "solid dashed"),
        ("outline-style", "hidden"),
        ("outline-width", "50%"),
    ] {
        assert!(
            matches!(parse_str(name, value), Err(DeclError::Invalid { .. })),
            "{name}: {value}"
        );
    }
    assert!(matches!(
        parse_str("outline-color", "invert"),
        Err(DeclError::UnsupportedValue { .. })
    ));
}

#[test]
fn line_height_takes_math_of_lengths_and_numbers() {
    let lh = |v| parse_str("line-height", v).unwrap().remove(0);
    assert_eq!(
        lh("calc(20px - 2px)"),
        Decl::LineHeight(LineHeightValue::Length(Length::Px(18.0)))
    );
    assert_eq!(lh("calc(1 + 0.5)"), Decl::LineHeight(LineHeightValue::Number(1.5)));
    assert!(matches!(
        lh("calc(1em + 2px)"),
        Decl::LineHeight(LineHeightValue::Length(Length::Calc(_)))
    ));
}

#[test]
fn font_shorthand_expands() {
    let family = |s| parse_str("font-family", s).unwrap().remove(0);
    assert_eq!(
        parse_str("font", "bold 14px/1.5 Inter, sans-serif").unwrap(),
        [
            Decl::FontStyle(FontStyle::Normal),
            Decl::FontWeight(FontWeightValue::Absolute(700)),
            Decl::FontSize(FontSizeValue::Length(Length::Px(14.0))),
            Decl::LineHeight(LineHeightValue::Number(1.5)),
            family("Inter, sans-serif"),
        ]
    );
    assert_eq!(
        parse_str("font", "600 italic 1.25em \"Fira Code\"").unwrap(),
        [
            Decl::FontStyle(FontStyle::Italic),
            Decl::FontWeight(FontWeightValue::Absolute(600)),
            Decl::FontSize(FontSizeValue::Length(Length::Em(1.25))),
            Decl::LineHeight(LineHeightValue::Normal),
            family("\"Fira Code\""),
        ]
    );
    assert_eq!(
        parse_str("font", "normal normal normal normal small serif").unwrap()[2],
        Decl::FontSize(FontSizeValue::Px(13.0))
    );
    assert_eq!(
        parse_str("font", "0 serif").unwrap()[2],
        Decl::FontSize(FontSizeValue::Length(Length::Px(0.0)))
    );
    for v in [
        "14px",
        "bold serif",
        "italic italic 12px serif",
        "bold 12px/ serif",
        "1001 12px serif",
        "x 12px serif",
    ] {
        assert!(matches!(parse_str("font", v), Err(DeclError::Invalid { .. })), "{v}");
    }
    for v in ["small-caps 12px serif", "condensed 12px serif", "caption"] {
        assert!(
            matches!(parse_str("font", v), Err(DeclError::UnsupportedValue { .. })),
            "{v}"
        );
    }
}

#[test]
fn text_transform_parses() {
    assert_eq!(
        parse_str("text-transform", "Uppercase").unwrap(),
        [Decl::TextTransform(TextTransform::Uppercase)]
    );
    assert_eq!(
        parse_str("text-transform", "capitalize").unwrap(),
        [Decl::TextTransform(TextTransform::Capitalize)]
    );
    assert!(matches!(
        parse_str("text-transform", "full-width"),
        Err(DeclError::UnsupportedValue { .. })
    ));
    assert!(matches!(
        parse_str("text-transform", "upper"),
        Err(DeclError::Invalid { .. })
    ));
    // Each word's first letter, after any punctuation, but not a letter after a digit or an apostrophe.
    let case = |t: TextTransform, s: &str| {
        let mut out = String::new();
        let mut in_word = false;
        for c in s.chars() {
            if c.is_whitespace() {
                in_word = false;
                out.push(c);
            } else {
                t.push(c, &mut in_word, &mut out);
            }
        }
        out
    };
    assert_eq!(
        case(TextTransform::Capitalize, "hello (big) world, it's 1st élan"),
        "Hello (Big) World, It's 1st Élan"
    );
    assert_eq!(case(TextTransform::Uppercase, "straße"), "STRASSE");
    assert_eq!(case(TextTransform::Lowercase, "ÉLAN Now"), "élan now");
    assert_eq!(case(TextTransform::None, "As Is"), "As Is");
}

#[test]
fn text_decoration_parses() {
    let lines = |underline, overline, line_through| DecorationLines {
        underline,
        overline,
        line_through,
    };
    let red = ColorValue::Color(Color::from_hex(0xff0000));
    assert_eq!(
        parse_str("text-decoration", "underline").unwrap(),
        [
            Decl::TextDecorationLine(lines(true, false, false)),
            Decl::TextDecorationColor(ColorValue::CurrentColor),
            Decl::TextDecorationStyle(DecorationStyle::Solid)
        ]
    );
    assert_eq!(
        parse_str("text-decoration", "red wavy overline UNDERLINE").unwrap(),
        [
            Decl::TextDecorationLine(lines(true, true, false)),
            Decl::TextDecorationColor(red),
            Decl::TextDecorationStyle(DecorationStyle::Wavy)
        ]
    );
    assert_eq!(
        parse_str("text-decoration", "none").unwrap()[0],
        Decl::TextDecorationLine(lines(false, false, false))
    );
    assert_eq!(
        parse_str("text-decoration-line", "line-through").unwrap(),
        [Decl::TextDecorationLine(lines(false, false, true))]
    );
    assert_eq!(
        parse_str("text-decoration-color", "red").unwrap(),
        [Decl::TextDecorationColor(red)]
    );
    for (v, style) in [
        ("solid", DecorationStyle::Solid),
        ("double", DecorationStyle::Double),
        ("Dotted", DecorationStyle::Dotted),
        ("dashed", DecorationStyle::Dashed),
        ("wavy", DecorationStyle::Wavy),
    ] {
        assert_eq!(
            parse_str("text-decoration-style", v).unwrap(),
            [Decl::TextDecorationStyle(style)]
        );
    }
    for (name, value) in [
        ("text-decoration", "underline underline"),
        ("text-decoration", "underline dashed wavy"),
        ("text-decoration", "underline red blue"),
        ("text-decoration", "none underline"),
        ("text-decoration-line", "red"),
        ("text-decoration-style", "thick"),
    ] {
        assert!(
            matches!(parse_str(name, value), Err(DeclError::Invalid { .. })),
            "{name}: {value}"
        );
    }
    assert!(matches!(
        parse_str("text-decoration-line", "blink"),
        Err(DeclError::UnsupportedValue { .. })
    ));
}

#[test]
fn shorthands_expand() {
    let d = parse_str("margin", "1px auto").unwrap();
    assert_eq!(d[1], Decl::Margin(1, LengthAuto::Auto));
    assert_eq!(d[2], Decl::Margin(2, LengthAuto::Length(Length::Px(1.0))));
    let d = parse_str("border", "2px dashed #000").unwrap();
    assert_eq!(d.len(), 12);
    let d = parse_str("flex", "1").unwrap();
    assert_eq!(
        d,
        [
            Decl::FlexGrow(1.0),
            Decl::FlexShrink(1.0),
            Decl::FlexBasis(Size::Length(Length::Percent(0.0)))
        ]
    );
    assert_eq!(parse_str("flex", "content").unwrap()[2], Decl::FlexBasis(Size::Content));
    assert_eq!(
        parse_str("flex-basis", "content").unwrap(),
        [Decl::FlexBasis(Size::Content)]
    );
    assert!(parse_str("width", "content").is_err());
    assert_eq!(
        parse_str("border-top-left-radius", "4px").unwrap(),
        [Decl::BorderRadius(0, Length::Px(4.0))]
    );
    assert_eq!(parse_str("border-left-color", "red").unwrap().len(), 1);
}

#[test]
fn dash_arrays_take_commas_or_spaces() {
    let px = Length::Px;
    assert_eq!(
        parse_str("stroke-dasharray", "4, 2 1em").unwrap(),
        [Decl::StrokeDasharray(Arc::from([px(4.0), px(2.0), Length::Em(1.0)]))]
    );
    assert_eq!(
        parse_str("stroke-dasharray", "none").unwrap(),
        [Decl::StrokeDasharray(Arc::from([]))]
    );
    assert!(parse_str("stroke-dasharray", "-1 2").is_err());
    assert!(parse_str("stroke-dasharray", "1 red").is_err());
    assert_eq!(
        parse_str("stroke-dashoffset", "-3").unwrap(),
        [Decl::StrokeDashoffset(px(-3.0))]
    );
}

#[test]
fn svg_paints_name_gradients() {
    let url = |id: &str, fallback| {
        Decl::Fill(SvgFill::Url {
            id: id.into(),
            fallback,
        })
    };
    assert_eq!(parse_str("fill", "url(#sky)").unwrap(), [url("sky", None)]);
    assert_eq!(parse_str("fill", "url(\"#sky\") none").unwrap(), [url("sky", None)]);
    assert_eq!(
        parse_str("fill", "url(#sky) #ff0000").unwrap(),
        [url("sky", Some(ColorValue::Color(Color::from_hex(0xff0000))))]
    );
    assert_eq!(parse_str("stroke", "none").unwrap(), [Decl::Stroke(SvgFill::None)]);
    assert!(parse_str("fill", "url(sky)").is_err());
    assert!(parse_str("fill", "url(#sky) red blue").is_err());
    assert_eq!(parse_str("stop-opacity", "40%").unwrap(), [Decl::StopOpacity(0.4)]);
    assert_eq!(
        parse_str("stop-color", "currentColor").unwrap(),
        [Decl::StopColor(ColorValue::CurrentColor)]
    );
}

#[test]
fn masks_take_urls_and_gradients() {
    assert_eq!(
        parse_str("mask", "url(#fade)").unwrap(),
        [Decl::Mask(MaskValue::Url("fade".into()))]
    );
    assert_eq!(parse_str("mask-image", "none").unwrap(), [Decl::Mask(MaskValue::None)]);
    assert!(matches!(
        &parse_str("mask-image", "linear-gradient(black, transparent)").unwrap()[..],
        [Decl::Mask(MaskValue::Image(_))]
    ));
    assert_eq!(
        parse_str("mask-type", "alpha").unwrap(),
        [Decl::MaskType(MaskType::Alpha)]
    );
    for bad in [
        "url(icon.png)",
        "red",
        "linear-gradient(red, blue), linear-gradient(red, blue)",
    ] {
        assert!(parse_str("mask", bad).is_err(), "{bad}");
    }
}

#[test]
fn clip_paths_take_urls_and_shapes() {
    let shape = |v: &str| match &parse_str("clip-path", v).unwrap()[..] {
        [Decl::ClipPath(ClipPathValue::Shape(s))] => (**s).clone(),
        other => panic!("{v}: {other:?}"),
    };
    assert_eq!(
        parse_str("clip-path", "url(#round)").unwrap(),
        [Decl::ClipPath(ClipPathValue::Url("round".into()))]
    );
    assert_eq!(
        parse_str("clip-path", "none").unwrap(),
        [Decl::ClipPath(ClipPathValue::None)]
    );
    let (px, pc) = (Length::Px, Length::Percent);
    assert_eq!(
        shape("inset(10px 20% round 4px)"),
        BasicShape::Inset {
            insets: [px(10.0), pc(20.0), px(10.0), pc(20.0)],
            radii: [px(4.0); 4]
        }
    );
    assert_eq!(
        shape("circle()"),
        BasicShape::Circle {
            radius: ShapeRadius::ClosestSide,
            at: (pc(50.0), pc(50.0))
        }
    );
    assert_eq!(
        shape("circle(40px at right 10px)"),
        BasicShape::Circle {
            radius: ShapeRadius::Length(px(40.0)),
            at: (pc(100.0), px(10.0))
        }
    );
    assert_eq!(
        shape("ellipse(farthest-side 30% at top)"),
        BasicShape::Ellipse {
            rx: ShapeRadius::FarthestSide,
            ry: ShapeRadius::Length(pc(30.0)),
            at: (pc(50.0), pc(0.0))
        }
    );
    assert_eq!(
        shape("polygon(evenodd, 0 0, 100% 0, 50% 100%)"),
        BasicShape::Polygon {
            rule: FillRule::EvenOdd,
            points: Arc::from([(px(0.0), px(0.0)), (pc(100.0), px(0.0)), (pc(50.0), pc(100.0))])
        }
    );
    assert_eq!(
        shape("path('M0 0 L10 0 L5 10 Z')"),
        BasicShape::Path {
            rule: FillRule::NonZero,
            d: "M0 0 L10 0 L5 10 Z".into()
        }
    );
    for bad in [
        "circle(-1px)",
        "polygon(0 0,)",
        "inset()",
        "url(round)",
        "star(5)",
        "circle(1px at nowhere)",
    ] {
        assert!(parse_str("clip-path", bad).is_err(), "{bad}");
    }
}

#[test]
fn transforms_parse_in_order() {
    use TransformFn::*;
    let d = parse_str(
        "transform",
        "translate(10px, 50%) rotate(0.25turn) scale(2) skewX(10deg)",
    )
    .unwrap();
    let Decl::Transform(t) = &d[0] else { panic!() };
    assert_eq!(
        t[..],
        [
            Translate(Length::Px(10.0), Length::Percent(50.0)),
            Rotate(90.0),
            Scale(2.0, 2.0),
            Skew(10.0, 0.0)
        ]
    );
    let d = parse_str("transform", "matrix(1, 0, 0, 1, 5, 6) translateY(3px) scaleX(50%)").unwrap();
    let Decl::Transform(t) = &d[0] else { panic!() };
    assert_eq!(
        t[..],
        [
            Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 6.0]),
            Translate(Length::ZERO, Length::Px(3.0)),
            Scale(0.5, 1.0)
        ]
    );
    assert_eq!(
        parse_str("transform", "none").unwrap(),
        [Decl::Transform(Arc::from([]))]
    );
    for bad in [
        "rotate(10px)",
        "translate(1px, 2px, 3px)",
        "scale()",
        "rotate(10deg) red",
        "perspective(10px)",
    ] {
        assert!(parse_str("transform", bad).is_err(), "{bad}");
    }
    let origin = |v| parse_str("transform-origin", v).unwrap();
    assert_eq!(
        origin("top left"),
        [Decl::TransformOrigin(Length::Percent(0.0), Length::Percent(0.0))]
    );
    assert_eq!(
        origin("right"),
        [Decl::TransformOrigin(Length::Percent(100.0), Length::Percent(50.0))]
    );
    assert_eq!(
        origin("center bottom"),
        [Decl::TransformOrigin(Length::Percent(50.0), Length::Percent(100.0))]
    );
    assert_eq!(
        origin("4px 25%"),
        [Decl::TransformOrigin(Length::Px(4.0), Length::Percent(25.0))]
    );
}

#[test]
fn repeating_and_conic_gradients_parse() {
    let first = |name, v| match &parse_str(name, v).unwrap()[0] {
        Decl::BackgroundImage(Some(g)) => match &g[0] {
            BgImage::Gradient(g) => g.clone(),
            url => panic!("{url:?}"),
        },
        Decl::Mask(MaskValue::Image(g)) => (**g).clone(),
        other => panic!("{name}: {other:?}"),
    };
    for name in ["background", "background-image", "mask-image"] {
        assert!(
            first(name, "repeating-linear-gradient(red 0 4px, blue 4px 8px)").repeating,
            "{name}"
        );
        let g = first(name, "conic-gradient(red, blue)");
        assert_eq!(
            (g.kind, g.repeating),
            (
                GradientKind::Conic {
                    from: 0.0,
                    center: (Length::Percent(50.0), Length::Percent(50.0))
                },
                false
            ),
            "{name}"
        );
        assert!(first(name, "repeating-conic-gradient(red 0 10deg, blue 10deg 20deg)").repeating);
    }
    // From an angle, at a position; stops at angles and percentages, all percentages of a turn.
    let g = first(
        "background",
        "conic-gradient(from 0.25turn at 10px top, red 90deg, blue 50% 75%, green)",
    );
    assert_eq!(
        g.kind,
        GradientKind::Conic {
            from: 90.0,
            center: (Length::Px(10.0), Length::Percent(0.0))
        }
    );
    let at: Vec<_> = g.stops.iter().map(|s| s.position).collect();
    let pc = |v| Some(Length::Percent(v));
    assert_eq!(at, [pc(25.0), pc(50.0), pc(75.0), None]);
    for v in [
        "conic-gradient(red 10px, blue)",
        "conic-gradient(from 10px, red, blue)",
        "conic-gradient(at left left left, red, blue)",
        "conic-gradient(from 10deg red, blue)",
    ] {
        assert!(parse_str("background-image", v).is_err(), "{v}");
    }
}

#[test]
fn backgrounds_take_image_urls() {
    let urls = |name, v| match &parse_str(name, v).unwrap()[0] {
        Decl::BackgroundImage(Some(l)) => l
            .iter()
            .map(|g| match g {
                BgImage::Url(u) => u.to_string(),
                BgImage::Gradient(_) => "gradient".into(),
            })
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(urls("background-image", "url(a.png)"), ["a.png"]);
    assert_eq!(urls("background-image", "URL( 'b c.png' )"), ["b c.png"]);
    assert_eq!(
        urls(
            "background",
            "url(icons/a.png) center / 10px no-repeat, linear-gradient(red, blue) red"
        ),
        ["icons/a.png", "gradient"]
    );
    let d = parse_str("background", "no-repeat url(\"x.png\") 5px 6px").unwrap();
    assert_eq!(d[4], Decl::BackgroundRepeat(Some([[BgRepeat::NoRepeat; 2]].into())));
    for bad in [
        "url()",
        "url(a b)",
        "url(a.png) url(b.png)",
        "url(\"a\" \"b\")",
        "url(a.png) red",
    ] {
        assert!(parse_str("background-image", bad).is_err(), "{bad}");
    }
    assert!(parse_str("background", "url(a.png) url(b.png)").is_err());
}

#[test]
fn backgrounds_take_image_layers_and_a_color() {
    let red = Decl::BackgroundColor(ColorValue::Color(Color::from_hex(0xff0000)));
    let layers = |d: &Decl| match d {
        Decl::BackgroundImage(Some(l)) => l
            .iter()
            .map(|g| matches!(g, BgImage::Gradient(g) if g.repeating))
            .collect::<Vec<_>>(),
        Decl::BackgroundImage(None) => vec![],
        other => panic!("{other:?}"),
    };
    for v in ["linear-gradient(red, blue), red", "linear-gradient(red, blue) red"] {
        let d = parse_str("background", v).unwrap();
        assert_eq!(layers(&d[0]), [false], "{v}");
        assert_eq!(d[1], red, "{v}");
    }
    let d = parse_str("background", "linear-gradient(red, blue)").unwrap();
    assert_eq!(d[1], Decl::BackgroundColor(ColorValue::Color(Color::TRANSPARENT)));
    // Layers keep their order, the first on top.
    let v = "repeating-linear-gradient(red 0 2px, blue 2px 4px), radial-gradient(red, blue), linear-gradient(red, blue) red";
    let d = parse_str("background", v).unwrap();
    assert_eq!(layers(&d[0]), [true, false, false]);
    assert_eq!(d[1], red);
    let d = parse_str(
        "background-image",
        "linear-gradient(red, blue), repeating-radial-gradient(red, blue 4px)",
    )
    .unwrap();
    assert_eq!((d.len(), layers(&d[0])), (1, vec![false, true]));
    let d = parse_str("background", "red").unwrap();
    assert_eq!((layers(&d[0]), &d[1]), (vec![], &red));
    for (name, v) in [
        ("background", "red, linear-gradient(red, blue)"),
        ("background", "linear-gradient(red, blue),"),
        ("background", "linear-gradient(red, blue), , red"),
        ("background", "linear-gradient(red, blue) linear-gradient(red, blue)"),
        ("background-image", "linear-gradient(red, blue), red"),
        ("background-image", "red"),
        ("background-color", "none"),
        ("background-color", "linear-gradient(red, blue)"),
    ] {
        assert!(
            matches!(parse_str(name, v), Err(DeclError::Invalid { .. })),
            "{name}: {v}"
        );
    }
}

/// Background layers' positions, sizes and repeats, as longhands and in the shorthand, where each layer has
/// its own; lists of only initial values are `None`.
#[test]
fn background_layers_take_positions_sizes_and_repeats() {
    use BgRepeat::{NoRepeat, Repeat, Round};
    let (px, pc) = (Length::Px, Length::Percent);
    let one = |name, v| match parse_str(name, v).unwrap()[..] {
        [ref d] => d.clone(),
        ref d => panic!("{d:?}"),
    };
    let at = |l: &[(Length, Length)]| Decl::BackgroundPosition(Some(l.into()));
    assert_eq!(
        one("background-position", "right bottom"),
        at(&[(pc(100.0), pc(100.0))])
    );
    assert_eq!(one("background-position", "bottom left"), at(&[(pc(0.0), pc(100.0))]));
    assert_eq!(one("background-position", "10px"), at(&[(px(10.0), pc(50.0))]));
    assert_eq!(
        one("background-position", "center 25%, 5px 6px"),
        at(&[(pc(50.0), pc(25.0)), (px(5.0), px(6.0))])
    );
    assert_eq!(one("background-position", "0% 0%"), Decl::BackgroundPosition(None));
    let size = |l: &[BgSize]| Decl::BackgroundSize(Some(l.into()));
    assert_eq!(
        one("background-size", "10px"),
        size(&[BgSize::Size(Some(px(10.0)), None)])
    );
    assert_eq!(
        one("background-size", "auto 50%, cover, contain"),
        size(&[BgSize::Size(None, Some(pc(50.0))), BgSize::Cover, BgSize::Contain])
    );
    assert_eq!(one("background-size", "auto auto"), Decl::BackgroundSize(None));
    let rep = |l: &[[BgRepeat; 2]]| Decl::BackgroundRepeat(Some(l.into()));
    assert_eq!(one("background-repeat", "repeat-x"), rep(&[[Repeat, NoRepeat]]));
    assert_eq!(
        one("background-repeat", "repeat-y, round, no-repeat repeat"),
        rep(&[[NoRepeat, Repeat], [Round, Round], [NoRepeat, Repeat]])
    );
    assert_eq!(one("background-repeat", "repeat repeat"), Decl::BackgroundRepeat(None));

    // The shorthand: each layer's in any order, the size after the position.
    let d = parse_str(
        "background",
        "linear-gradient(red, blue) center / 10px 20px no-repeat, repeat-x 5px 6px radial-gradient(red, blue) red",
    )
    .unwrap();
    assert_eq!(
        d[1..],
        [
            Decl::BackgroundColor(ColorValue::Color(Color::from_hex(0xff0000))),
            at(&[(pc(50.0), pc(50.0)), (px(5.0), px(6.0))]),
            size(&[BgSize::Size(Some(px(10.0)), Some(px(20.0))), BgSize::AUTO]),
            rep(&[[NoRepeat, NoRepeat], [Repeat, NoRepeat]]),
        ]
    );
    // A plain one resets them.
    let d = parse_str("background", "linear-gradient(red, blue)").unwrap();
    assert_eq!(
        d[2..],
        [
            Decl::BackgroundPosition(None),
            Decl::BackgroundSize(None),
            Decl::BackgroundRepeat(None)
        ]
    );
    for (name, v) in [
        ("background-position", "left left"),
        ("background-position", "10px,"),
        ("background-position", "red"),
        ("background-size", "-1px"),
        ("background-size", "1px 2px 3px"),
        ("background-repeat", "repeat-x repeat"),
        ("background", "linear-gradient(red, blue) / 10px"),
        ("background", "linear-gradient(red, blue) left / 10px top"),
        ("background", "linear-gradient(red, blue) no-repeat repeat-x"),
        ("background-image", "linear-gradient(red, blue) center"),
    ] {
        assert!(
            matches!(parse_str(name, v), Err(DeclError::Invalid { .. })),
            "{name}: {v}"
        );
    }
    for (name, v) in [
        ("background-position", "right 10px bottom 5px"),
        ("background-position", "left 10px top"),
        ("background-repeat", "space"),
        ("background", "linear-gradient(red, blue) space"),
    ] {
        assert!(
            matches!(parse_str(name, v), Err(DeclError::UnsupportedValue { .. })),
            "{name}: {v}"
        );
    }
}

#[test]
fn explains_what_it_refuses() {
    assert_eq!(
        parse_str("colr", "red"),
        Err(DeclError::Unknown {
            suggestion: Some("color")
        })
    );
    assert!(matches!(
        parse_str("table-layout", "fixed"),
        Err(DeclError::Unsupported { .. })
    ));
    assert!(matches!(
        parse_str("float", "inline-start"),
        Err(DeclError::UnsupportedValue { .. })
    ));
    assert!(matches!(
        parse_str("clear", "inline-end"),
        Err(DeclError::UnsupportedValue { .. })
    ));
    assert!(matches!(parse_str("float", "up"), Err(DeclError::Invalid { .. })));
    assert_eq!(
        parse_str("contain", "paint style"),
        Ok(vec![Decl::Contain(Contain {
            layout: false,
            paint: true
        })])
    );
    assert_eq!(
        parse_str("contain", "content"),
        Ok(vec![Decl::Contain(Contain {
            layout: true,
            paint: true
        })])
    );
    assert!(matches!(
        parse_str("contain", "layout size"),
        Err(DeclError::UnsupportedValue { .. })
    ));
    assert!(matches!(
        parse_str("contain", "layout layout"),
        Err(DeclError::Invalid { .. })
    ));
    assert!(matches!(
        parse_str("contain", "none paint"),
        Err(DeclError::Invalid { .. })
    ));
    assert_eq!(parse_str("z-index", "-3").unwrap(), [Decl::ZIndex(Some(-3))]);
    assert_eq!(parse_str("z-index", "auto").unwrap(), [Decl::ZIndex(None)]);
    assert!(parse_str("z-index", "1.5").is_err());
    assert_eq!(
        parse_str("position", "fixed").unwrap(),
        [Decl::Position(Position::Fixed)]
    );
    assert_eq!(
        parse_str("position", "static").unwrap(),
        [Decl::Position(Position::Static)]
    );
    assert_eq!(
        parse_str("display", "inline-block").unwrap(),
        [Decl::Display(Display::InlineBlock)]
    );
    assert_eq!(
        parse_str("display", "inline-flex").unwrap(),
        [Decl::Display(Display::InlineFlex)]
    );
    assert_eq!(
        parse_str("display", "inline-grid").unwrap(),
        [Decl::Display(Display::InlineGrid)]
    );
    assert!(matches!(
        parse_str("display", "table"),
        Err(DeclError::UnsupportedValue { .. })
    ));
    assert!(matches!(parse_str("width", "red"), Err(DeclError::Invalid { .. })));
    assert!(matches!(parse_str("padding", "-1px"), Err(DeclError::Invalid { .. })));
    assert!(matches!(
        parse_str("-webkit-box-flex", "1"),
        Err(DeclError::Unsupported { .. })
    ));
}

#[test]
fn transitions() {
    use crate::transition::{Animatable as A, Easing as E, StepPosition as SP, TransitionProperty as TP};
    let t = parse_str("transition", "opacity 200ms ease-in, background-color .5s 1s, 0.1s").unwrap();
    assert_eq!(
        t,
        vec![
            Decl::TransitionProperty(Arc::from([TP::One(A::Opacity), TP::One(A::BackgroundColor), TP::All])),
            Decl::TransitionDuration(Arc::from([0.2, 0.5, 0.1])),
            Decl::TransitionDelay(Arc::from([0.0, 1.0, 0.0])),
            Decl::TransitionTimingFunction(Arc::from([E::EASE_IN, E::EASE, E::EASE])),
        ]
    );
    assert_eq!(
        parse_str("transition", "none").unwrap()[0],
        Decl::TransitionProperty(Arc::from([]))
    );
    assert_eq!(
        parse_str("transition", "1s steps(4, jump-start) border-top-color allow-discrete").unwrap()[3],
        Decl::TransitionTimingFunction(Arc::from([E::Steps(4, SP::Start)]))
    );
    assert_eq!(
        parse_str("transition-property", "width, color").unwrap(),
        vec![Decl::TransitionProperty(Arc::from([
            TP::Other("width".into()),
            TP::One(A::Color)
        ]))]
    );
    // Custom properties keep their case; `all` covers them.
    let t = parse_str("transition", "--Glow-Size 2s linear, opacity 1s").unwrap();
    assert_eq!(
        t[0],
        Decl::TransitionProperty(Arc::from([TP::Custom("--Glow-Size".into()), TP::One(A::Opacity)]))
    );
    let list = Transitions {
        property: Arc::from([TP::Custom("--Glow-Size".into()), TP::One(A::Opacity)]),
        duration: Arc::from([2.0, 1.0]),
        delay: Arc::from([0.0]),
        easing: Arc::from([E::LINEAR, E::EASE]),
    };
    assert_eq!(list.of_custom("--Glow-Size").map(|t| t.duration), Some(2.0));
    assert_eq!(list.of_custom("--glow-size"), None);
    assert_eq!(list.of(A::Opacity).map(|t| t.duration), Some(1.0));
    assert_eq!(
        Transitions {
            property: Arc::from([TP::All]),
            ..list
        }
        .of_custom("--x")
        .map(|t| t.duration),
        Some(2.0)
    );
    assert_eq!(
        parse_str("transition-timing-function", "cubic-bezier(0.1, -0.5, 0.9, 1.5)").unwrap(),
        vec![Decl::TransitionTimingFunction(Arc::from([E::CubicBezier([
            0.1, -0.5, 0.9, 1.5
        ])]))]
    );
    for (name, bad) in [
        ("transition", "none, opacity 1s"),
        ("transition", "opacity 1s 2s 3s"),
        ("transition", "opacity color 1s"),
        ("transition", "-1s"),
        ("transition", "opacity 1s,"),
        ("transition-duration", "0"),
        ("transition-duration", "-1s"),
        ("transition-delay", "1px"),
        ("transition-property", "opacity, none"),
        ("transition-property", "inherit, opacity"),
        ("transition-timing-function", "cubic-bezier(1.5, 0, 1, 1)"),
        ("transition-timing-function", "steps(0)"),
        ("transition-timing-function", "steps(1, jump-none)"),
        ("transition-timing-function", "bounce"),
    ] {
        assert!(
            matches!(parse_str(name, bad), Err(DeclError::Invalid { .. })),
            "{name}: {bad}"
        );
    }
    assert!(matches!(
        parse_str("transition-timing-function", "linear(0, 0.5 50%, 1)"),
        Err(DeclError::UnsupportedValue { .. })
    ));
}

#[test]
fn border_image_parses_its_parts_and_shorthand() {
    use crate::border_image::{ImageRepeat as R, ImageWidth as W, Outset as O, Slice as S};
    let url = |u: &str| Some(BgImage::Url(u.into()));
    assert_eq!(
        parse_str("border-image-slice", "fill 10% 4").unwrap(),
        [Decl::BorderImageSlice(
            [S::Percent(10.0), S::Number(4.0), S::Percent(10.0), S::Number(4.0)],
            true
        )]
    );
    assert_eq!(
        parse_str("border-image-slice", "1 2 3 fill").unwrap(),
        [Decl::BorderImageSlice(
            [S::Number(1.0), S::Number(2.0), S::Number(3.0), S::Number(2.0)],
            true
        )]
    );
    assert_eq!(
        parse_str("border-image-width", "auto 2 10%").unwrap(),
        [Decl::BorderImageWidth([
            W::Auto,
            W::Number(2.0),
            W::Length(Length::Percent(10.0)),
            W::Number(2.0)
        ])]
    );
    assert_eq!(
        parse_str("border-image-repeat", "round").unwrap(),
        [Decl::BorderImageRepeat([R::Round; 2])]
    );
    // The shorthand sets all five, in any order, with widths and outsets after the slice.
    assert_eq!(
        parse_str("border-image", "round url(f.png) 8 fill / 4px / 2").unwrap(),
        [
            Decl::BorderImageSource(url("f.png")),
            Decl::BorderImageSlice([S::Number(8.0); 4], true),
            Decl::BorderImageWidth([W::Length(Length::Px(4.0)); 4]),
            Decl::BorderImageOutset([O::Number(2.0); 4]),
            Decl::BorderImageRepeat([R::Round; 2]),
        ]
    );
    let d = parse_str("border-image", "url('ui.png#xywh=0,0,24,24') 30% // 3px").unwrap();
    assert_eq!(d[0], Decl::BorderImageSource(url("ui.png#xywh=0,0,24,24")));
    assert_eq!(d[2], Decl::BorderImageWidth([W::Number(1.0); 4]));
    assert_eq!(d[3], Decl::BorderImageOutset([O::Length(Length::Px(3.0)); 4]));
    assert_eq!(d[4], Decl::BorderImageRepeat([R::Stretch; 2]));
    assert_eq!(
        parse_str("border-image", "none").unwrap()[0],
        Decl::BorderImageSource(None)
    );
    for bad in [
        "url(a.png) url(b.png)",
        "url(a.png) / 4px",
        "url(a.png) 8 /",
        "url(a.png) -1",
        "repeat stretch round",
        "url(a.png) 8 / -2px",
    ] {
        assert!(parse_str("border-image", bad).is_err(), "{bad}");
    }
    assert!(parse_str("border-image-outset", "10%").is_err());
    assert!(parse_str("border-image-slice", "1 2 3 4 5").is_err());
    assert_eq!(parse_str("image-tint", "none").unwrap(), [Decl::ImageTint(None)]);
    assert_eq!(
        parse_str("image-tint", "#f00").unwrap(),
        [Decl::ImageTint(Some(ColorValue::Color(Color::from_hex(0xff0000))))]
    );
}
