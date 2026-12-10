use super::*;

/// Text only restyled is recolored from the runs and spans it drew from, kept current as it's laid out again
/// in place, and drawn again whenever a run shows or hides, or a span gains or loses a background.
#[test]
fn text_recolors_from_what_it_drew() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px; color: #222 }
        .dark { color: #eee }
        .dark b { color: #f80 }
        .hide b { color: transparent }
        .gone b { visibility: hidden }
        .mark i { background: yellow }
    </style></head><body><p id="t">Hello <b id="b">bold</b> and <i>it</i> too</p></body></html>"#;
    let mut doc = Document::from_html("runs.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let t = doc.element_by_id("t").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let bold = doc.tree().children(b).next().unwrap();
    let toggle = |doc: &mut Document, class: &str, on: bool| step(doc, |d| assert!(d.set_class(t, class, on)));
    assert!(matches!(toggle(&mut doc, "dark", true), Damage::Paint(_)));
    // Laid out again in place, the text's runs are what it draws from next.
    let d = step(&mut doc, |d| _ = d.set_text(bold, "bolt"));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    assert!(matches!(toggle(&mut doc, "dark", false), Damage::Paint(_)));
    // A run that hides or shows, or a span that's decorated or not, draws the text again.
    for class in ["hide", "gone", "mark"] {
        toggle(&mut doc, class, true);
        toggle(&mut doc, class, false);
    }
    assert!(matches!(toggle(&mut doc, "dark", true), Damage::Paint(_)));
    toggle(&mut doc, "mark", true);
    assert!(matches!(toggle(&mut doc, "dark", false), Damage::Paint(_)));
}

/// Conic gradients: stops clockwise from up around the center, or from the `from` angle; turning it draws as a
/// fresh frame does.
#[test]
fn conic_gradients_draw() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #c { width: 40px; height: 40px; background: conic-gradient(#f00 25%, #00f 0 50%, #0f0 0 75%, #000 0) }
        #c.turned { background: conic-gradient(from 90deg, #f00 90deg, #00f 0 180deg, #0f0 0 270deg, #000 0) }
    </style></head><body><div id="c"></div></body></html>"#;
    let mut doc = Document::from_html("conic.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let c = doc.element_by_id("c").unwrap();
    let quadrants = |doc: &mut Document| {
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        [(30, 10), (30, 30), (10, 30), (10, 10)].map(|(x, y)| image.pixel(x, y))
    };
    let (red, blue, green, black) = ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255], [0, 0, 0, 255]);
    // Top right, bottom right, bottom left, top left.
    assert_eq!(quadrants(&mut doc), [red, blue, green, black]);
    step(&mut doc, |doc| assert!(doc.set_class(c, "turned", true)));
    assert_eq!(quadrants(&mut doc), [black, red, blue, green]);
    step(&mut doc, |doc| assert!(doc.set_class(c, "turned", false)));
    assert_eq!(quadrants(&mut doc), [red, blue, green, black]);
}

/// Dotted borders: round dots a border width across, one at each end of a side and a whole number of steps
/// between, its pixels between them clear; switching to and from solid draws as a fresh frame does.
#[test]
fn dotted_borders_draw() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #d { width: 40px; height: 20px; border: 4px solid #f00 }
        #d.dots { border-style: dotted }
    </style></head><body><div id="d"></div></body></html>"#;
    let mut doc = Document::from_html("dots.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let d = doc.element_by_id("d").unwrap();
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render(&frame, 1.0).pixel(x, y)
    };
    let (red, white) = ([255, 0, 0, 255], [255, 255, 255, 255]);
    assert_eq!(pixel(&mut doc, 5, 1), red);
    step(&mut doc, |doc| assert!(doc.set_class(d, "dots", true)));
    // The top side is 48px: dots 4px across centered 2px in, six steps of 44 / 6px between.
    assert_eq!(pixel(&mut doc, 1, 1), red, "the corner's dot");
    assert_eq!(pixel(&mut doc, 5, 1), white, "between dots");
    assert_eq!(pixel(&mut doc, 9, 1), red, "the next dot");
    assert_eq!(pixel(&mut doc, 46, 1), red, "the other corner's");
    // The left side is 28px: steps of 24 / 3px.
    assert_eq!(pixel(&mut doc, 1, 10), red);
    assert_eq!(pixel(&mut doc, 1, 6), white);
    step(&mut doc, |doc| assert!(doc.set_class(d, "dots", false)));
    assert_eq!(pixel(&mut doc, 5, 1), red);
}

/// Background tiles: a gradient drawn in tiles of its size, placed by its position and repeated across, down,
/// both, neither or a whole number of times; switching between them draws as a fresh frame does.
#[test]
fn background_tiles_draw() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #b { width: 40px; height: 40px; background: linear-gradient(to right, #f00 50%, #00f 50%) 0 0 / 10px 10px }
        #b.x { background-repeat: repeat-x }
        #b.once { background-repeat: no-repeat; background-position: right bottom }
        #b.round { background-size: 12px 10px; background-repeat: round }
        #b.dots { background-image: radial-gradient(circle closest-side, #f00 99%, transparent) }
    </style></head><body><div id="b"></div></body></html>"#;
    let mut doc = Document::from_html("tiles.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let b = doc.element_by_id("b").unwrap();
    let (red, blue, white) = ([255, 0, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]);
    let check = |doc: &mut Document, name: &str, pixels: &[((u32, u32), [u8; 4])]| {
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        for &((x, y), want) in pixels {
            assert_eq!(image.pixel(x, y), want, "{name} at {x}, {y}");
        }
    };
    let class = |doc: &mut Document, c: &str, on| step(doc, |d| assert!(d.set_class(b, c, on)));
    let tiled = [((2, 2), red), ((7, 2), blue), ((12, 32), red), ((17, 32), blue)];
    check(&mut doc, "repeat", &tiled);

    class(&mut doc, "x", true);
    check(
        &mut doc,
        "repeat-x",
        &[((12, 2), red), ((17, 2), blue), ((12, 15), white)],
    );
    class(&mut doc, "x", false);

    class(&mut doc, "once", true);
    let once = [
        ((32, 32), red),
        ((37, 37), blue),
        ((2, 2), white),
        ((32, 2), white),
        ((2, 32), white),
    ];
    check(&mut doc, "no-repeat", &once);
    class(&mut doc, "once", false);

    // 40px fits three and a third 12px tiles: three of 13.33px.
    class(&mut doc, "round", true);
    check(
        &mut doc,
        "round",
        &[((5, 2), red), ((8, 2), blue), ((14, 2), red), ((21, 2), blue)],
    );
    class(&mut doc, "round", false);

    // A radial gradient in each tile: a dot in its middle.
    class(&mut doc, "dots", true);
    check(
        &mut doc,
        "dots",
        &[((5, 5), red), ((0, 0), white), ((25, 35), red), ((30, 30), white)],
    );
    class(&mut doc, "dots", false);
    check(&mut doc, "repeat again", &tiled);
}

/// Decoration styles: a double line is two lines centered where the solid one is, dots and dashes are a
/// repeating gradient along it, a wavy line is a stroked path; and switching between them draws as a fresh
/// frame does.
#[test]
fn decoration_styles_draw() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px; color: #000; background: #fff }
        p { margin: 0 0 20px }
        #t { text-decoration: underline #f00 }
        #t.double { text-decoration-style: double }
        #t.dotted { text-decoration-style: dotted }
        #t.dashed { text-decoration-style: dashed }
        #t.wavy { text-decoration-style: wavy }
    </style></head><body><p id="t">Decorated words</p></body></html>"#;
    let mut doc = Document::from_html("styles.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_paint::Paint;
    use sprig_style::values::Color;
    let red = Color::from_hex(0xff0000);
    let solid = |doc: &Document| -> Vec<Rect> {
        doc.current()
            .unwrap()
            .display_list
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Fill {
                    shape,
                    paint: Paint::Solid(c),
                } if *c == red => Some(shape.rect),
                _ => None,
            })
            .collect()
    };
    let [line] = solid(&doc)[..] else {
        panic!("{:?}", solid(&doc))
    };
    let t = doc.element_by_id("t").unwrap();
    let class = |doc: &mut Document, c: &str, on| step(doc, |d| assert!(d.set_class(t, c, on)));

    class(&mut doc, "double", true);
    let lines = solid(&doc);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!((lines[0].y, lines[1].y), (line.y - line.h, line.y + line.h));
    assert!(lines.iter().all(|r| r.x == line.x && r.w == line.w && r.h == line.h));
    class(&mut doc, "double", false);

    for (style, on) in [("dotted", line.h), ("dashed", 3.0 * line.h)] {
        class(&mut doc, style, true);
        assert!(solid(&doc).is_empty());
        let cmds = &doc.current().unwrap().display_list.cmds;
        let Some((rect, start, end)) = cmds.iter().find_map(|c| match c {
            Cmd::Fill {
                shape,
                paint:
                    Paint::Linear {
                        start,
                        end,
                        repeat: true,
                        tile: None,
                        ..
                    },
            } => Some((shape.rect, *start, *end)),
            _ => None,
        }) else {
            panic!("{style}: {cmds:?}")
        };
        assert_eq!(rect, line, "{style}");
        assert_eq!((start[0], end[0] - start[0]), (line.x.round(), 2.0 * on), "{style}");
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let y = line.y as u32;
        // From the second period on, clear of the line's first, partly covered pixel.
        let x = (start[0] + 2.0 * on) as u32;
        let px = |dx: f32| image.pixel(x + dx as u32, y);
        assert_eq!(px(0.0), [255, 0, 0, 255], "{style} on");
        assert_eq!(px(on), [255, 255, 255, 255], "{style} off");
        assert_eq!(px(2.0 * on), [255, 0, 0, 255], "{style} on again");
        class(&mut doc, style, false);
    }

    class(&mut doc, "wavy", true);
    assert!(solid(&doc).is_empty());
    let cmds = &doc.current().unwrap().display_list.cmds;
    assert!(
        cmds.iter().any(|c| matches!(c, Cmd::Path { transform, .. }
            if transform[4] == line.x && transform[5] == line.y + 0.5 * line.h)),
        "{cmds:?}"
    );
    class(&mut doc, "wavy", false);
    assert_eq!(solid(&doc), [line]);
}

/// Decoration lines reach the text of an element and its in-flow descendants, in the color of the element
/// that declared them, are drawn under (or, for line-through, over) the glyphs, and repaint as a fresh frame
/// draws them when they come, go or change color, and when the text changes.
#[test]
fn text_decorations_draw_and_update() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px; color: #000; background: #fff }
        p { width: 300px }
        .u { text-decoration: underline #f00 }
        .u.alt { text-decoration-color: #0f0 }
        .s { text-decoration-line: line-through }
        .o { text-decoration: overline }
        .dark { color: #00f }
        .abs { position: absolute; top: 100px; left: 0 }
    </style></head><body>
        <p id="t">plain <a id="a" class="u">link <b id="b">bold</b></a> <i id="s" class="s">gone</i> end</p>
        <div class="u"><span class="abs" id="free">free</span></div>
    </body></html>"#;
    let mut doc = Document::from_html("deco.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (t, a, b, s) = (id(&doc, "t"), id(&doc, "a"), id(&doc, "b"), id(&doc, "s"));
    use sprig_paint::Paint;
    use sprig_style::values::Color;
    let red = Color::from_hex(0xff0000);
    let fills = |doc: &Document, color: Color| -> Vec<Rect> {
        doc.current()
            .unwrap()
            .display_list
            .flattened()
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Fill {
                    shape,
                    paint: Paint::Solid(c),
                } if *c == color => Some(shape.rect),
                _ => None,
            })
            .collect()
    };
    // "link " and "bold" are two runs, each underlined in the link's red; "free" is out of flow, so isn't.
    let under = fills(&doc, red);
    assert_eq!(under.len(), 2, "{under:?}");
    let text = doc.current().unwrap().layout.box_of(t).unwrap().rect;
    for r in &under {
        assert!(r.h >= 1.0 && r.y == r.y.round(), "{r:?} is whole pixels");
        assert!(
            r.y > text.y + 0.7 * 20.0 && r.y + r.h < text.y + text.h + 1.0,
            "{r:?} under {text:?}"
        );
    }
    assert_eq!(under[0].y, under[1].y);
    assert!(
        (under[0].x + under[0].w - under[1].x).abs() < 0.5,
        "the runs' lines meet"
    );
    // The line-through, in the text's own color, crosses the middle of its letters.
    let through = fills(&doc, Color::from_hex(0x000000));
    assert_eq!(through.len(), 1, "{through:?}");
    assert!(through[0].y < under[0].y - 4.0);
    // Underlines go under the glyphs and line-throughs over them.
    let cmds = &doc.current().unwrap().display_list.flattened().cmds;
    let at = |rect: Rect| {
        cmds.iter()
            .position(|c| matches!(c, Cmd::Fill { shape, .. } if shape.rect == rect))
            .unwrap()
    };
    assert!(matches!(cmds[at(under[0]) + 1], Cmd::Glyphs { .. }));
    assert!(matches!(cmds[at(through[0]) - 1], Cmd::Glyphs { .. }));
    let frame = doc.frame(viewport());
    let image = doc.render(&frame, 1.0);
    let r = under[0];
    assert_eq!(image.pixel((r.x + 0.5 * r.w) as u32, r.y as u32), [255, 0, 0, 255]);

    // Coming, going and changing color, and over text laid out again, they repaint as a fresh frame draws.
    let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
    assert!(matches!(class(&mut doc, a, "alt", true), Damage::Paint(_)));
    assert_eq!(fills(&doc, Color::from_hex(0x00ff00)).len(), 2);
    class(&mut doc, a, "alt", false);
    class(&mut doc, a, "u", false);
    assert!(fills(&doc, red).is_empty());
    class(&mut doc, a, "u", true);
    class(&mut doc, t, "dark", true);
    assert_eq!(
        fills(&doc, Color::from_hex(0x0000ff)).len(),
        1,
        "the line-through follows the color"
    );
    class(&mut doc, t, "dark", false);
    class(&mut doc, s, "o", true);
    class(&mut doc, s, "s", false);
    let bold = doc.tree().children(b).next().unwrap();
    let d = step(&mut doc, |d| _ = d.set_text(bold, "bolder"));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
    step(&mut doc, |d| {
        _ = d.set_text(bold, "a much longer bold text that wraps onto a second line, or more")
    });
    assert!(fills(&doc, red).len() > 2, "each line it's on is underlined");
}

/// An outline rings the border box `outline-offset` out, its corners following the box's, after the box's
/// children and outside its clip; an inline element's rings each line fragment, over its text. Changes to
/// it repaint as a fresh frame draws.
#[test]
fn outlines_draw_and_update() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px; color: #000 }
        #a { width: 100px; height: 40px; margin: 20px; border-radius: 6px; outline: 2px solid #f00;
             outline-offset: 3px }
        #a.dash { outline-style: dashed }
        #a.blue { outline-color: #00f }
        #a.far { outline-offset: 10px }
        #a.off { outline: none }
        #k { width: 300px; height: 50px; overflow: hidden; outline: 4px auto; color: #0a0 }
        #kid { width: 500px; height: 80px; background: #888 }
        p { width: 120px }
        #s { outline: 1px dashed #00f }
        #s.thick { outline-width: 3px }
    </style></head><body>
        <div id="a"></div><div id="k"><div id="kid"></div></div>
        <p id="t">plain <span id="s">outlined words</span> end</p>
    </body></html>"#;
    let mut doc = Document::from_html("outline.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_style::values::Color;
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (a, k, s) = (id(&doc, "a"), id(&doc, "k"), id(&doc, "s"));
    let rect = |doc: &Document, n| doc.current().unwrap().layout.box_of(n).unwrap().rect;
    // Each ring drawn in `color`: where it is in the list, and its shape, widths and dashes.
    let rings = |doc: &Document, color: u32| -> Vec<(usize, RRect, [f32; 4], [sprig_paint::Dash; 4])> {
        let color = Color::from_hex(color);
        let cmds = &doc.current().unwrap().display_list.flattened().cmds;
        cmds.iter()
            .enumerate()
            .filter_map(|(i, c)| match c {
                Cmd::Border {
                    outer,
                    widths,
                    colors,
                    dash,
                } if *colors == [sprig_paint::Rgba8::pack(color); 4] => Some((i, *outer, *widths, *dash)),
                _ => None,
            })
            .collect()
    };
    let red = rings(&doc, 0xff0000);
    assert_eq!(red.len(), 1, "{red:?}");
    let r = rect(&doc, a);
    let (_, outer, widths, dashed) = red[0];
    assert_eq!(outer.rect, Rect::new(r.x - 5.0, r.y - 5.0, r.w + 10.0, r.h + 10.0));
    assert_eq!(
        (outer.radii, widths, dashed),
        ([11.0; 4], [2.0; 4], [sprig_paint::Dash::Solid; 4])
    );
    let frame = doc.frame(viewport());
    let image = doc.render(&frame, 1.0);
    let mid = (r.y + 0.5 * r.h) as u32;
    assert_eq!(image.pixel((r.x - 4.5) as u32, mid), [255, 0, 0, 255]);
    assert_ne!(
        image.pixel((r.x - 1.5) as u32, mid),
        [255, 0, 0, 255],
        "the offset is a gap"
    );

    // `auto` is solid in the current color, drawn after the overflowing child and the clip it's in.
    let green = rings(&doc, 0x00aa00);
    assert_eq!(green.len(), 1, "{green:?}");
    let (at, outer, ..) = green[0];
    let kr = rect(&doc, k);
    assert_eq!(outer.rect, Rect::new(kr.x - 4.0, kr.y - 4.0, kr.w + 8.0, kr.h + 8.0));
    let cmds = doc.current().unwrap().display_list.flattened().cmds;
    assert!(matches!(cmds[at - 1], Cmd::PopClip), "{:?}", &cmds[at - 2..=at]);
    assert!(
        matches!(cmds[at - 2], Cmd::Fill { .. }),
        "the child's background is under it"
    );

    // The inline outline is dashed around each line of the span, over all the text's glyphs.
    let blue = rings(&doc, 0x0000ff);
    assert!(blue.len() >= 2, "one ring a line: {blue:?}");
    let last_glyphs = cmds.iter().rposition(|c| matches!(c, Cmd::Glyphs { .. })).unwrap();
    for (at, outer, widths, dashed) in &blue {
        assert!(*at > last_glyphs, "over the text");
        assert_eq!((*widths, *dashed), ([1.0; 4], [sprig_paint::Dash::Dashed; 4]));
        assert!(outer.rect.h > 20.0 && outer.rect.h < 30.0, "{outer:?}");
    }

    let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
    for c in ["dash", "blue", "far"] {
        assert!(matches!(class(&mut doc, a, c, true), Damage::Paint(_)), "{c}");
        class(&mut doc, a, c, false);
    }
    class(&mut doc, a, "off", true);
    assert!(rings(&doc, 0xff0000).is_empty());
    class(&mut doc, a, "off", false);
    class(&mut doc, s, "thick", true);
    assert!(rings(&doc, 0x0000ff).iter().all(|r| r.2 == [3.0; 4]));
    let words = doc.tree().children(s).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(words, "outlined"));
    assert_eq!(rings(&doc, 0x0000ff).len(), 1);
    step(&mut doc, |d| d.set_hovered(User::FIRST, Some(s)));
    class(&mut doc, s, "thick", false);
}

/// Background layers draw the first on top, over the background color, and adding or dropping a layer
/// draws as a fresh frame does.
#[test]
fn background_layers_stack() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #b { width: 100px; height: 20px;
             background: linear-gradient(90deg, #f00 25%, transparent 25%),
                         linear-gradient(90deg, transparent 50%, #00f 50%) #0f0 }
        #b.two { background-image: linear-gradient(90deg, #f00 25%, transparent 25%) }
        #b.none { background-image: none }
    </style></head><body><div id="b"></div></body></html>"#;
    let mut doc = Document::from_html("layers.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let b = doc.element_by_id("b").unwrap();
    let row = |doc: &mut Document| {
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        [10, 40, 90].map(|x| image.pixel(x, 10))
    };
    let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
    // Red on top at the left, the color between, the bottom layer's blue at the right.
    assert_eq!(row(&mut doc), [red, green, blue]);
    step(&mut doc, |doc| assert!(doc.set_class(b, "two", true)));
    assert_eq!(row(&mut doc), [red, green, green]);
    step(&mut doc, |doc| assert!(doc.set_class(b, "none", true)));
    assert_eq!(row(&mut doc), [green, green, green]);
    step(&mut doc, |doc| assert!(doc.set_class(b, "two", false)));
    step(&mut doc, |doc| assert!(doc.set_class(b, "none", false)));
    assert_eq!(row(&mut doc), [red, green, blue]);
}

/// Repeating gradients repeat their stops, from the first to the last, across the whole box, linear and
/// radial; one finer than half a pixel is its stops' average color; and switching between kinds draws as a
/// fresh frame does.
#[test]
fn repeating_gradients_repeat() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        div { width: 100px; height: 20px }
        #l { background: repeating-linear-gradient(90deg, #f00 0 10px, #00f 10px 20px) }
        #l.plain { background: linear-gradient(90deg, #f00, #00f) }
        #r { width: 41px; height: 41px; background: repeating-radial-gradient(circle, #f00 0 5px, #00f 5px 10px) }
        #f { background: repeating-linear-gradient(90deg, #f00 0 0.1px, #00f 0.1px 0.2px) }
    </style></head><body><div id="l"></div><div id="r"></div><div id="f"></div></body></html>"#;
    let mut doc = Document::from_html("repeating.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_paint::Paint;
    let fills: Vec<Paint> = doc
        .current()
        .unwrap()
        .display_list
        .cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Fill { paint, .. } => Some(paint.clone()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            fills[..],
            [
                Paint::Linear { repeat: true, .. },
                Paint::Radial { repeat: true, .. },
                Paint::Solid(_)
            ]
        ),
        "{fills:?}"
    );

    let rect = |doc: &Document, id: &str| {
        doc.current()
            .unwrap()
            .layout
            .box_of(doc.element_by_id(id).unwrap())
            .unwrap()
            .rect
    };
    let frame = doc.frame(viewport());
    let image = doc.render(&frame, 1.0);
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let l = rect(&doc, "l");
    let y = (l.y + 10.0) as u32;
    for (x, want) in [(5, red), (15, blue), (25, red), (35, blue), (85, red), (95, blue)] {
        assert_eq!(image.pixel(x, y), want, "linear at {x}");
    }
    let r = rect(&doc, "r");
    let (cx, cy) = ((r.x + 20.0) as u32, (r.y + 20.0) as u32);
    for (dx, want) in [(0, red), (7, blue), (13, red), (17, blue)] {
        assert_eq!(image.pixel(cx + dx, cy), want, "radial at {dx}");
    }
    let f = rect(&doc, "f");
    let [pr, pg, pb, pa] = image.pixel(50, (f.y + 10.0) as u32);
    assert!(
        pr.abs_diff(128) <= 1 && pg == 0 && pb.abs_diff(128) <= 1 && pa == 255,
        "{:?}",
        [pr, pg, pb, pa]
    );

    let n = doc.element_by_id("l").unwrap();
    step(&mut doc, |doc| assert!(doc.set_class(n, "plain", true)));
    step(&mut doc, |doc| assert!(doc.set_class(n, "plain", false)));
}

/// Double borders are two rings of a third of the width each; inset and outset shade their sides darker and
/// lighter, grooves and ridges both ways in two halves, borders and outlines alike; and switching styles
/// draws as a fresh frame does.
#[test]
fn border_styles_draw() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        div { width: 40px; height: 20px; margin: 10px }
        #d { border: 6px double #000 }
        #i { border: 4px inset #808080 }
        #g { border: 4px groove #808080 }
        #m { border: 3px solid #00f; border-top-style: double }
        #o { outline: 4px ridge #808080 }
        #d.flip, #i.flip, #g.flip { border-style: outset }
        #o.flip { outline-style: outset }
        #i.red, #g.red { border-color: #f00 }
        #o.red { outline-color: #f00 }
    </style></head><body>
        <div id="d"></div><div id="i"></div><div id="g"></div><div id="m"></div><div id="o"></div>
    </body></html>"#;
    let mut doc = Document::from_html("borders.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_style::values::Color;
    // The rings drawn between `n`'s box's commands and the next box's: shape, widths and colors.
    let rings = |doc: &Document, id: &str| -> Vec<(Rect, [f32; 4], [Color; 4])> {
        let frame = doc.current().unwrap();
        let n = doc.element_by_id(id).unwrap();
        let r = frame.layout.box_of(n).unwrap().rect;
        frame
            .display_list
            .flattened()
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Border {
                    outer, widths, colors, ..
                } if outer.rect.y < r.y + r.h && outer.rect.y + outer.rect.h > r.y => {
                    Some((outer.rect, *widths, colors.map(sprig_paint::Rgba8::color)))
                }
                _ => None,
            })
            .collect()
    };
    let rect = |doc: &Document, id: &str| {
        doc.current()
            .unwrap()
            .layout
            .box_of(doc.element_by_id(id).unwrap())
            .unwrap()
            .rect
    };
    let d = rings(&doc, "d");
    let r = rect(&doc, "d");
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!((d[0].0, d[0].1), (r, [2.0; 4]));
    assert_eq!((d[1].0, d[1].1), (r.inset([4.0; 4]), [2.0; 4]));
    let frame = doc.frame(viewport());
    let image = doc.render(&frame, 1.0);
    let mid = (r.y + 0.5 * r.h) as u32;
    assert_eq!(image.pixel(r.x as u32, mid), [0, 0, 0, 255]);
    assert_eq!(image.pixel(r.x as u32 + 2, mid), [255, 255, 255, 255], "the gap");
    assert_eq!(image.pixel(r.x as u32 + 4, mid), [0, 0, 0, 255]);

    // Inset: top and left darker than the color, bottom and right lighter.
    let i = rings(&doc, "i");
    assert_eq!(i.len(), 1);
    let [top, right, bottom, left] = i[0].2;
    assert_eq!((top, right), (left, bottom));
    assert!(top.r < 0.4 && bottom.r > 0.6, "{top:?} {bottom:?}");
    // A groove: the outer half sunk, the inner raised.
    let g = rings(&doc, "g");
    assert_eq!(g.len(), 2);
    assert_eq!((g[0].2[0], g[1].2[0]), (top, bottom));
    assert_eq!((g[0].1, g[1].1), ([2.0; 4], [2.0; 4]));
    // Mixed: only the top is double.
    let m = rings(&doc, "m");
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].1, m[1].1), ([1.0, 3.0, 3.0, 3.0], [1.0, 0.0, 0.0, 0.0]));
    assert_eq!(m[1].0, rect(&doc, "m").inset([2.0, 3.0, 3.0, 3.0]));
    // An outline ridge: raised outside, sunk inside.
    let o = rings(&doc, "o");
    assert_eq!(o.len(), 2);
    assert_eq!((o[0].2[0], o[1].2[0]), (bottom, top));
    // Black lightens to a gray, so its inset still shows; it doesn't darken.
    let black = Color::from_hex(0);
    let d_now = |doc: &mut Document, on| {
        step(doc, |doc| {
            assert!(doc.set_class(doc.element_by_id("d").unwrap(), "flip", on))
        })
    };
    d_now(&mut doc, true);
    let flipped = rings(&doc, "d");
    assert_eq!(flipped.len(), 1);
    assert_eq!(flipped[0].2[0].r, 84.0 / 255.0, "outset black: top and left a gray");
    assert_eq!(flipped[0].2[2], black);
    d_now(&mut doc, false);
    for id in ["i", "g", "o"] {
        let n = doc.element_by_id(id).unwrap();
        for class in ["red", "flip"] {
            step(&mut doc, |doc| assert!(doc.set_class(n, class, true)));
            step(&mut doc, |doc| assert!(doc.set_class(n, class, false)));
        }
    }
}

/// A line that runs past the end of a clipping container asking for an ellipsis keeps what fits with `…`
/// after it, shadowed as its text is, with decoration lines stopping where it's cut; text that fits draws
/// no ellipsis, and changes to the container or the text draw as a fresh frame does.
#[test]
fn text_overflow_ends_lines_in_an_ellipsis() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px; color: #000 }
        .box { width: 100px; padding: 0 10px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis }
        #c { text-shadow: 1px 1px #f00 }
        #c.clip { text-overflow: clip }
        #c.wide { width: 1000px }
        #c.shown { overflow: visible }
        #u { text-decoration: underline }
    </style></head><body>
        <div id="c" class="box">A long line of <span id="u">surely</span> overflowing text</div>
        <div id="d" class="box">short</div>
    </body></html>"#;
    let mut doc = Document::from_html("ellipsis.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_style::values::Color;
    let (black, red) = (Color::from_hex(0x000000), Color::from_hex(0xff0000));
    // Each glyph run in `color`: its glyphs' x on the page.
    let runs = |doc: &Document, color: Color| -> Vec<Vec<f32>> {
        let list = &doc.current().unwrap().display_list;
        list.cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Glyphs {
                    color: c,
                    origin,
                    glyphs,
                    ..
                } if *c == color => Some(list.run(*glyphs).iter().map(|g| origin[0] + g.x).collect()),
                _ => None,
            })
            .collect()
    };
    let c = doc.element_by_id("c").unwrap();
    let edge = {
        let b = doc.current().unwrap().layout.box_of(c).unwrap().rect;
        b.x + b.w - 10.0
    };
    let text = runs(&doc, black);
    // "short" fits: its five glyphs, and no ellipsis.
    assert_eq!(text.last().unwrap().len(), 5, "{text:?}");
    let c_runs = &text[..text.len() - 1];
    let ellipsis = c_runs.last().unwrap();
    assert_eq!(ellipsis.len(), 1, "the ellipsis is one glyph: {c_runs:?}");
    let x = ellipsis[0];
    assert!(x < edge - 5.0 && x > edge - 30.0, "{x} before {edge}");
    let kept: Vec<f32> = c_runs[..c_runs.len() - 1].iter().flatten().copied().collect();
    assert!(!kept.is_empty() && kept.iter().all(|&g| g < x), "{kept:?} before {x}");
    // Its shadow too, cut the same way.
    let shadows = runs(&doc, red);
    assert_eq!(shadows.last().unwrap(), &vec![x + 1.0]);
    assert_eq!(shadows.iter().flatten().count(), kept.len() + 1);
    // The underlined span is past the cut, so its line isn't drawn.
    let lines = doc
        .current()
        .unwrap()
        .display_list
        .cmds
        .iter()
        .filter(|c| matches!(c, Cmd::Fill { .. }))
        .count();
    assert_eq!(lines, 0, "no underline past the ellipsis");

    let class = |doc: &mut Document, n, name: &str, on| step(doc, |d| assert!(d.set_class(n, name, on)));
    class(&mut doc, c, "clip", true);
    let clipped: usize = runs(&doc, black).iter().map(Vec::len).sum();
    assert!(clipped > kept.len() + 5 + 1, "clipped, it draws every glyph");
    class(&mut doc, c, "clip", false);
    for name in ["wide", "shown"] {
        class(&mut doc, c, name, true);
        assert_eq!(runs(&doc, black).iter().map(Vec::len).sum::<usize>(), clipped, "{name}");
        class(&mut doc, c, name, false);
    }
    let first = doc.tree().children(c).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(first, "A "));
    let u = doc.element_by_id("u").unwrap();
    assert!(
        doc.current()
            .unwrap()
            .display_list
            .cmds
            .iter()
            .any(|c| matches!(c, Cmd::Fill { .. })),
        "the underline shows once its span is before the cut"
    );
    step(&mut doc, |d| _ = d.set_text(first, "A much longer line of "));
    step(&mut doc, |d| d.set_hovered(User::FIRST, Some(u)));
    step(&mut doc, |d| _ = d.set_text(first, "A "));
}

/// Text shadows draw under all of the text, each run's last shadow first, offset and blurred, in pixels as the
/// declaring element computed them; they stay where the text is transparent, and changes repaint as a fresh
/// frame draws. Svg text reports them.
#[test]
fn text_shadows_draw_and_update() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px; color: #000 }
        p { width: 300px; text-shadow: 2px 3px #f00, 0 0 4px #00f }
        .em { text-shadow: 0.1em 0 #0f0 }
        .big { font-size: 40px }
        .clear { color: transparent }
        .plain { text-shadow: none }
    </style></head><body>
        <p id="t">Shadow <b id="b">bold</b> words</p>
        <div class="em"><span class="big">Big</span></div>
    </body></html>"#;
    let mut doc = Document::from_html("shadow.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    use sprig_style::values::Color;
    // Each glyph run: its color, blur and origin.
    let runs = |doc: &Document| -> Vec<(Color, f32, [f32; 2])> {
        let cmds = &doc.current().unwrap().display_list.cmds;
        cmds.iter()
            .filter_map(|c| match c {
                Cmd::Glyphs {
                    color, blur, origin, ..
                } => Some((*color, *blur, *origin)),
                _ => None,
            })
            .collect()
    };
    let (red, blue, green) = (
        Color::from_hex(0xff0000),
        Color::from_hex(0x0000ff),
        Color::from_hex(0x00ff00),
    );
    let black = Color::from_hex(0x000000);
    let all = runs(&doc);
    // "Shadow ", "bold" and " words": the blue shadow, then the red, for each, then the text.
    let p: Vec<_> = all.iter().take(9).collect();
    for k in 0..3 {
        let (b, r, text) = (p[2 * k], p[2 * k + 1], p[6 + k]);
        assert_eq!(
            (b.0, b.1, r.0, r.1, text.0, text.1),
            (blue, 2.0, red, 0.0, black, 0.0),
            "{p:?}"
        );
        assert_eq!(b.2, text.2);
        assert_eq!(r.2, [text.2[0] + 2.0, text.2[1] + 3.0]);
    }
    // 0.1em of the div's 20px, not of the span's 40px.
    let g = all.iter().find(|r| r.0 == green).unwrap();
    let big = all.iter().rfind(|r| r.0 == black).unwrap();
    assert_eq!(g.2, [big.2[0] + 2.0, big.2[1]]);
    let frame = doc.frame(viewport());
    let image = doc.render(&frame, 1.0);
    let count = |want: fn([u8; 4]) -> bool| {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, y)| want(image.pixel(x, y)))
            .count()
    };
    assert!(
        count(|p| p[0] > 200 && p[1] < 60 && p[2] < 60) > 20,
        "the red shadow shows"
    );
    let bluish = |p: [u8; 4]| u16::from(p[2]) > u16::from(p[0].max(p[1])) + 20;
    assert!(
        count(bluish) > 100,
        "the blurred blue one too, fainter over the white canvas"
    );

    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (t, b) = (id(&doc, "t"), id(&doc, "b"));
    let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
    class(&mut doc, t, "clear", true);
    let now = runs(&doc);
    assert_eq!(
        now.iter().filter(|r| r.0 == red).count(),
        3,
        "shadows of transparent text stay"
    );
    assert!(
        now.iter().filter(|r| r.0 == black).count() == 1,
        "only Big's text is drawn"
    );
    class(&mut doc, t, "clear", false);
    class(&mut doc, b, "plain", true);
    assert_eq!(runs(&doc).iter().filter(|r| r.0 == red).count(), 2);
    class(&mut doc, b, "plain", false);
    let bold = doc.tree().children(b).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(bold, "bolder"));
    step(&mut doc, |d| d.set_hovered(User::FIRST, Some(b)));
    step(&mut doc, |d| {
        _ = d.set_text(bold, "a much longer bold text that wraps onto a second line")
    });

    let svg = r#"<html><body><svg viewBox="0 0 10 10">
        <text x="0" y="8" style="text-shadow: 1px 1px red">x</text>
    </svg></body></html>"#;
    let mut doc = Document::from_html("svgshadow.html", svg);
    doc.update(viewport());
    let d = &doc.current().unwrap().diagnostics;
    assert!(d.iter().any(|d| d.message.contains("text shadows")), "{d:?}");
}

/// A filter turned on, changed, and off again: each frame is a fresh frame's, and draws what it should.
#[test]
fn filters_restyled_draw_as_fresh_frames_do() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #f { width: 20px; height: 20px; background: #f00 }
        #f.gray { filter: grayscale(1) }
        #f.blur { filter: blur(2px) }
        #f.blur.gray { filter: blur(2px) grayscale(1) }
    </style></head><body><div id="f"></div></body></html>"#;
    let mut doc = Document::from_html("filters.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let f = doc.element_by_id("f").unwrap();
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    assert_eq!(pixel(&mut doc, 10, 10), [255, 0, 0, 255]);
    step(&mut doc, |doc| assert!(doc.set_class(f, "gray", true)));
    let g = pixel(&mut doc, 10, 10);
    assert!(g[0] == g[1] && g[0] < 64, "{g:?}");
    step(&mut doc, |doc| assert!(doc.set_class(f, "blur", true)));
    step(&mut doc, |doc| assert!(doc.set_class(f, "gray", false)));
    let edge = pixel(&mut doc, 20, 10);
    assert!(edge[1] > 64 && edge[1] < 200, "blurred across its edge: {edge:?}");
    step(&mut doc, |doc| assert!(doc.set_class(f, "blur", false)));
    assert_eq!(pixel(&mut doc, 20, 10), [255, 255, 255, 255]);
}

/// A backdrop filter turned on, changed, and off again, and what's under it restyled: each frame is a fresh
/// frame's, and filters what's under the box.
#[test]
fn backdrop_filters_restyled_draw_as_fresh_frames_do() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #u { width: 20px; height: 40px; background: #f00 }
        #u.blue { background: #00f }
        #g { position: absolute; left: 10px; top: 10px; width: 20px; height: 20px }
        #g.inv { backdrop-filter: invert(1) }
        #g.blur { backdrop-filter: blur(2px) }
    </style></head><body><div id="u"></div><div id="g"></div></body></html>"#;
    let mut doc = Document::from_html("backdrops.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let (u, g) = (doc.element_by_id("u").unwrap(), doc.element_by_id("g").unwrap());
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    assert_eq!(pixel(&mut doc, 15, 15), [255, 0, 0, 255]);
    step(&mut doc, |doc| assert!(doc.set_class(g, "inv", true)));
    assert_eq!(pixel(&mut doc, 15, 15), [0, 255, 255, 255]);
    assert_eq!(pixel(&mut doc, 25, 15), [0, 0, 0, 255]);
    assert_eq!(pixel(&mut doc, 5, 15), [255, 0, 0, 255]);
    step(&mut doc, |doc| assert!(doc.set_class(u, "blue", true)));
    assert_eq!(pixel(&mut doc, 15, 15), [255, 255, 0, 255]);
    step(&mut doc, |doc| assert!(doc.set_class(g, "inv", false)));
    step(&mut doc, |doc| assert!(doc.set_class(g, "blur", true)));
    let edge = pixel(&mut doc, 20, 15);
    assert!(edge[0] > 64 && edge[0] < 200, "blurred across the edge: {edge:?}");
    step(&mut doc, |doc| assert!(doc.set_class(g, "blur", false)));
    assert_eq!(pixel(&mut doc, 20, 15), [255, 255, 255, 255]);
}

/// A fill against its track's border, its edge between pixels: the track's background doesn't show along the
/// seam. Changing the fill, the track and how it clips, each frame is a fresh frame's.
#[test]
fn fills_against_a_border_show_nothing_between_and_follow_changes() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #t { position: relative; left: 10px; top: 10.4px; width: 100px; height: 20px;
             border: 3px solid #000; border-radius: 10px; background: #0f0 }
        #t.red { border-color: #f00 }
        #t.thin { border-width: 1px }
        #t.clip { overflow: hidden }
        #f { position: absolute; left: 0; top: 0; bottom: 0; width: 50%; background: #00f }
        #f.wide { width: 80% }
        #f.glass { background: rgba(0, 0, 255, 0.5) }
        #f.in { left: 4px }
        #f.past { left: -10px; width: 60px }
        #f.ramp { background: linear-gradient(90deg, #00f, #008) }
    </style></head><body><div id="t"><div id="f"></div></div></body></html>"#;
    let mut doc = Document::from_html("seams.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let (t, f) = (doc.element_by_id("t").unwrap(), doc.element_by_id("f").unwrap());
    // Row 13 is two fifths border and three fifths fill: black and blue, no green.
    let seam = |doc: &mut Document| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(40, 13)
    };
    let p = seam(&mut doc);
    assert!(p[1] < 8 && p[2] > 64 && p[2] < 224, "{p:?}");
    step(&mut doc, |doc| assert!(doc.set_class(f, "wide", true)));
    step(&mut doc, |doc| assert!(doc.set_class(t, "red", true)));
    let p = seam(&mut doc);
    assert!(p[1] < 8 && p[0] > 32, "{p:?}");
    step(&mut doc, |doc| assert!(doc.set_class(f, "glass", true)));
    step(&mut doc, |doc| assert!(doc.set_class(f, "glass", false)));
    step(&mut doc, |doc| assert!(doc.set_class(f, "ramp", true)));
    assert!(seam(&mut doc)[1] < 8);
    step(&mut doc, |doc| assert!(doc.set_class(f, "in", true)));
    step(&mut doc, |doc| assert!(doc.set_class(f, "in", false)));
    step(&mut doc, |doc| assert!(doc.set_class(t, "thin", true)));
    step(&mut doc, |doc| assert!(doc.set_class(t, "thin", false)));
    step(&mut doc, |doc| assert!(doc.set_class(t, "clip", true)));
    step(&mut doc, |doc| assert!(doc.set_class(f, "past", true)));
    let p = seam(&mut doc);
    assert!(p[1] < 8, "cut by the overflow: {p:?}");
    step(&mut doc, |doc| assert!(doc.set_class(t, "red", false)));
}

/// A background layer that doesn't repeat ends antialiased where its tile does, not cut at a pixel's edge.
#[test]
fn layers_that_dont_repeat_end_antialiased() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        #g { width: 100px; height: 10px; background: linear-gradient(#00f, #00f) 0 0 / 50.5px 100% no-repeat }
    </style></head><body><div id="g"></div></body></html>"#;
    let mut doc = Document::from_html("tiles.html", html);
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    assert_eq!(image.pixel(49, 5), [0, 0, 255, 255]);
    let edge = image.pixel(50, 5);
    assert!(
        edge[0] > 96 && edge[0] < 160 && edge[2] == 255,
        "half covered: {edge:?}"
    );
    assert_eq!(image.pixel(51, 5), [255, 255, 255, 255]);
}
