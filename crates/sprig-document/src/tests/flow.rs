use super::*;

/// Floats and what clears them lay out again as a fresh frame does: a float, in a block it overhangs, made
/// wider and floated and not, a span floated and not, a block clearing it and not, and text changed beside it.
#[test]
fn floats_update_as_fresh_frames() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        #w { width: 300px }
        .f { float: left; width: 50px; height: 40px; background: red }
        .wide { width: 120px }
        .fr { display: flow-root; background: blue }
        .cl { clear: left }
    </style></head><body><div id="w">
        <div><div id="f" class="f"></div></div>
        <p id="beside" class="fr">beside</p>
        <p id="after">some <span id="s">span</span> text</p>
    </div></body></html>"#;
    let mut doc = Document::from_html("floats.html", html);
    doc.update(viewport());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let rect = |d: &Document, n| d.current().unwrap().layout.box_of(n).unwrap().rect;
    let (f, beside, after, span) = (id(&doc, "f"), id(&doc, "beside"), id(&doc, "after"), id(&doc, "s"));
    assert_eq!(rect(&doc, beside).x, 50.0);
    step(&mut doc, |d| assert!(d.set_class(f, "wide", true)));
    assert_eq!(rect(&doc, beside).x, 120.0);
    step(&mut doc, |d| assert!(d.set_class(after, "cl", true)));
    assert!(rect(&doc, after).y >= 40.0);
    step(&mut doc, |d| assert!(d.set_class(after, "cl", false)));
    step(&mut doc, |d| assert!(d.set_class(span, "f", true)));
    assert_eq!(rect(&doc, span).w, 50.0);
    let text = doc.tree().children(beside).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(text, "beside the float, at more length"));
    step(&mut doc, |d| assert!(d.set_class(span, "f", false)));
    step(&mut doc, |d| assert!(d.set_class(f, "f", false)));
    assert_eq!(rect(&doc, beside).x, 0.0);
    step(&mut doc, |d| assert!(d.set_class(f, "f", true)));
    assert_eq!(rect(&doc, beside).x, 120.0);
}

/// Text beside a float wraps around it: its lines beside the float start past it and those below it take the
/// whole width, aligned in the room they have. Moving, widening and removing the float, aligning the text and
/// changing it lay out as a fresh frame does.
#[test]
fn text_wraps_around_floats() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        #w { width: 300px }
        #f { float: left; width: 80px; height: 40px; background: red }
        #f.wide { width: 140px }
        #f.right { float: right }
        .center { text-align: center }
        .gone { display: none }
    </style></head><body><div id="w">
        <div id="f"></div>
        <p id="p">Lines beside a float start past it, and lines below it take the whole width of the paragraph
        again, as a page of text set around a picture does.</p>
    </div></body></html>"#;
    let mut doc = Document::from_html("wrap.html", html);
    doc.update(viewport());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (f, p) = (id(&doc, "f"), id(&doc, "p"));
    // Each line's left and right ink edges, and its top, in the paragraph's own coordinates.
    let lines = |d: &Document| -> Vec<(f32, f32, f32)> {
        let t = &d.current().unwrap().layout.texts[0];
        t.paragraph
            .lines
            .iter()
            .map(|l| {
                let x = l.x + l.shift(t.align_width, t.align);
                (x, x + l.width, l.top)
            })
            .collect()
    };
    // Every line in the room the float leaves beside it (`left` and `right` in), and some below it.
    let check = |d: &Document, left: f32, right: f32| {
        let layout = &d.current().unwrap().layout;
        let (t, float) = (&layout.texts[0], layout.box_of(f).unwrap().rect);
        let (top, bottom) = (float.y - t.rect.y, float.bottom() - t.rect.y);
        let ls = lines(d);
        assert!(ls.iter().any(|l| l.2 >= bottom), "{ls:?}");
        for (x0, x1, y) in ls {
            let beside = y < bottom && y + 1.0 > top;
            let (l, r) = if beside { (left, 300.0 - right) } else { (0.0, 300.0) };
            assert!(x0 >= l - 0.01 && x1 <= r + 0.01, "{x0}..{x1} at {y}, room {l}..{r}");
        }
    };
    check(&doc, 80.0, 0.0);
    assert!(lines(&doc)[0].0 >= 80.0 && lines(&doc).last().unwrap().0 < 1.0);
    step(&mut doc, |d| assert!(d.set_class(f, "wide", true)));
    check(&doc, 140.0, 0.0);
    step(&mut doc, |d| assert!(d.set_class(f, "right", true)));
    check(&doc, 0.0, 140.0);
    step(&mut doc, |d| assert!(d.set_class(p, "center", true)));
    check(&doc, 0.0, 140.0);
    // Centered in the room beside the float.
    let first = lines(&doc)[0];
    assert!((first.0 - (160.0 - first.1)).abs() < 1.0, "{first:?}");
    let text = doc.tree().children(p).next().unwrap();
    step(&mut doc, |d| {
        _ = d.set_text(text, "Other words now, set beside the float where it leaves room, and set past it below at the full width once the lines reach its bottom edge.")
    });
    check(&doc, 0.0, 140.0);
    step(&mut doc, |d| assert!(d.set_class(f, "gone", true)));
    assert!(lines(&doc).iter().all(|l| l.0 >= 0.0 && l.1 <= 300.01));
    step(&mut doc, |d| assert!(d.set_class(f, "gone", false)));
    check(&doc, 0.0, 140.0);
}

/// Boxes placed against an ancestor that isn't their parent, fixed boxes and boxes lifted by `z-index` lay out
/// and paint again as a fresh frame does: their text changed (laid out again in place), a scroll container
/// between them scrolled, their `z-index`, position and the transform holding them switched.
#[test]
fn positioned_boxes_update_as_fresh_frames() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        #cb { position: relative; margin: 10px; height: 200px }
        #list { height: 60px; overflow: auto }
        .row { height: 30px; background: #ddd }
        #abs { position: absolute; right: 4px; top: 4px; background: red }
        #pin { position: fixed; left: 2px; bottom: 2px; background: blue }
        #up { position: relative; background: green }
        .z { z-index: 3 } .under { z-index: -2 } .turned { transform: rotate(10deg) }
        .static { position: static }
    </style></head><body><div id="cb"><div id="list">
        <div class="row"><span id="abs">placed</span></div><div class="row" id="up">up</div>
        <div class="row"><span id="pin">pinned</span></div><div class="row"></div>
    </div></div></body></html>"#;
    let mut doc = Document::from_html("positioned.html", html);
    doc.update(viewport());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (cb, list, abs, pin, up) = (
        id(&doc, "cb"),
        id(&doc, "list"),
        id(&doc, "abs"),
        id(&doc, "pin"),
        id(&doc, "up"),
    );
    let text = doc.tree().children(abs).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(text, "placed with more words"));
    let text = doc.tree().children(pin).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(text, "pinned down"));
    step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 30.0)));
    step(&mut doc, |d| assert!(d.set_class(up, "z", true)));
    step(&mut doc, |d| assert!(d.set_class(up, "under", true)));
    step(&mut doc, |d| assert!(d.set_class(list, "turned", true)));
    step(&mut doc, |d| assert!(d.set_class(list, "turned", false)));
    step(&mut doc, |d| assert!(d.set_class(cb, "static", true)));
    step(&mut doc, |d| assert!(d.set_class(abs, "static", true)));
    step(&mut doc, |d| assert!(d.set_class(cb, "static", false)));
}

/// A float inside an inline element is laid out with its text, and says so; one in a block doesn't.
#[test]
fn float_in_inline_warns() {
    let html = r#"<html><head><style>
        .f { float: left; width: 20px }
    </style></head><body><p><span><b class="f">in</b></span></p><div class="f">out</div></body></html>"#;
    let mut doc = Document::from_html("floatinline.html", html);
    doc.update(viewport());
    let d = &doc.current().unwrap().diagnostics;
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].message.contains("inside an inline element"), "{d:?}");
}

/// `letter-spacing` goes after each character, page and svg text alike. An `em` is of the font size where
/// it's declared, and descendants inherit those pixels. Changing it, or the text, lays out as a fresh frame
/// does.
#[test]
fn letter_spacing_spaces_characters() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 16px }
        .wide { letter-spacing: 2px }
        .tight { letter-spacing: -1px }
        .em { font-size: 8px; letter-spacing: 0.25em }
        .big { font-size: 32px }
    </style></head><body>
        <p id="a">Hello</p>
        <p id="b" class="wide">Hello</p>
        <p class="em"><b class="big">Hello</b></p>
        <p class="big"><b>Hello</b></p>
        <svg viewBox="0 0 200 20" width="200" height="20">
            <text x="0" y="15">abc</text><text x="100" y="15" class="wide">abc</text>
        </svg>
    </body></html>"#;
    let mut doc = Document::from_html("spacing.html", html);
    doc.update(viewport());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    // Each text's glyph positions, and its first line's width.
    let texts = |doc: &Document| -> Vec<(Vec<f32>, f32)> {
        let layout = &doc.current().unwrap().layout;
        let x = |t: &sprig_layout::TextLayout| t.paragraph.glyphs.iter().map(|g| g.x).collect();
        layout
            .texts
            .iter()
            .map(|t| (x(t), t.paragraph.lines[0].width))
            .collect()
    };
    let spaced = |plain: &(Vec<f32>, f32), spaced: &(Vec<f32>, f32), by: f32| {
        assert_eq!(plain.0.len(), spaced.0.len());
        for (i, (p, s)) in plain.0.iter().zip(&spaced.0).enumerate() {
            assert!((s - p - by * i as f32).abs() < 0.01, "glyph {i}: {p} then {s}, by {by}");
        }
        assert!((spaced.1 - plain.1 - by * plain.0.len() as f32).abs() < 0.01);
    };
    let t = texts(&doc);
    let plain = t[0].clone();
    spaced(&plain, &t[1], 2.0);
    // A quarter of 8px, inherited by the 32px text as 2px.
    spaced(&t[3], &t[2], 2.0);
    // The svg's spaced text is the plain one moved 100 and spaced 2 more per character.
    let svg_x = |doc: &Document| -> Vec<Vec<f32>> {
        let list = &doc.current().unwrap().display_list;
        let runs: Vec<Vec<f32>> = list
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Glyphs { glyphs, origin, .. } => Some(list.run(*glyphs).iter().map(|g| origin[0] + g.x).collect()),
                _ => None,
            })
            .collect();
        runs[runs.len() - 2..].to_vec()
    };
    let s = svg_x(&doc);
    let (plain_svg, wide_svg) = (&s[0], &s[1]);
    assert_eq!(plain_svg.len(), 3);
    for i in 0..3 {
        let moved = wide_svg[i] - plain_svg[i] - 100.0;
        assert!((moved - 2.0 * i as f32).abs() < 0.01, "{plain_svg:?} {wide_svg:?}");
    }
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (a, b) = (id(&doc, "a"), id(&doc, "b"));
    step(&mut doc, |d| assert!(d.set_class(a, "tight", true)));
    spaced(&plain, &texts(&doc)[0], -1.0);
    step(&mut doc, |d| assert!(d.set_class(b, "wide", false)));
    assert_eq!(texts(&doc)[1], plain);
    step(&mut doc, |d| assert!(d.set_class(b, "wide", true)));
    let hello = doc.tree().children(b).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(hello, "Hello"));
    spaced(&plain, &texts(&doc)[1], 2.0);
    step(&mut doc, |d| _ = d.set_text(hello, "Hi"));
    assert_eq!(texts(&doc)[1].0.len(), 2);
}

/// `text-transform` changes the text laid out, across inline elements, and a change to it or to the text
/// lays out as a fresh frame does. Svg text takes it too.
#[test]
fn text_transform_changes_case() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 16px }
        .up { text-transform: uppercase }
        .cap { text-transform: capitalize }
        .low b { text-transform: lowercase }
    </style></head><body>
        <p id="t" class="cap">hello <b id="b">wor</b>ld and more</p>
        <p id="u">quiet</p>
        <svg viewBox="0 0 100 20" width="100" height="20">
            <text id="s" x="0" y="15" class="up">abc</text><text id="r" x="50" y="15">ABC</text>
        </svg>
    </body></html>"#;
    let mut doc = Document::from_html("case.html", html);
    doc.update(viewport());
    assert!(doc.current().unwrap().diagnostics.is_empty());
    let texts = |doc: &Document| -> Vec<String> {
        let layout = &doc.current().unwrap().layout;
        layout.texts.iter().map(|t| t.content.text.to_string()).collect()
    };
    // A word goes on through the `b`: "world" has one capital.
    assert_eq!(texts(&doc), ["Hello World And More", "quiet"]);
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (t, u, b) = (id(&doc, "t"), id(&doc, "u"), id(&doc, "b"));
    step(&mut doc, |d| assert!(d.set_class(t, "low", true)));
    assert_eq!(texts(&doc)[0], "Hello world And More");
    step(&mut doc, |d| assert!(d.set_class(t, "cap", false)));
    step(&mut doc, |d| assert!(d.set_class(u, "up", true)));
    assert_eq!(texts(&doc), ["hello world and more", "QUIET"]);
    // New text in a transformed element is read again, not copied as it's written.
    let quiet = doc.tree().children(u).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(quiet, "loud now"));
    assert_eq!(texts(&doc)[1], "LOUD NOW");
    let wor = doc.tree().children(b).next().unwrap();
    step(&mut doc, |d| _ = d.set_text(wor, "WOR"));
    assert_eq!(texts(&doc)[0], "hello world and more");
    // The svg's two texts draw the same glyphs: "abc" in upper case is "ABC".
    let list = &doc.current().unwrap().display_list;
    let glyphs: Vec<Vec<u32>> = list
        .cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Glyphs { glyphs, .. } => Some(list.run(*glyphs).iter().map(|g| g.glyph).collect()),
            _ => None,
        })
        .collect();
    let n = glyphs.len();
    assert!(n >= 2);
    assert_eq!(glyphs[n - 2], glyphs[n - 1]);
}

/// Svg text doesn't draw decoration lines, so declaring one there is a warning.
#[test]
fn svg_text_decorations_are_reported() {
    let html = r#"<html><body><svg viewBox="0 0 10 10">
        <text x="0" y="8" style="text-decoration: underline">x</text>
    </svg></body></html>"#;
    let mut doc = Document::from_html("svgdeco.html", html);
    doc.update(viewport());
    let d = &doc.current().unwrap().diagnostics;
    assert!(d.iter().any(|d| d.code == "unsupported-value"), "{d:?}");
}

/// Setting a class spells the `class` attribute again, as a fresh parse of it would have it.
#[test]
fn set_class_spells_the_attribute() {
    let html = r#"<html><head><style>.on { color: red }</style></head><body><p id="p">a</p><p id="q" class="x">b</p></body></html>"#;
    let mut doc = Document::from_html("classes.html", html);
    doc.update(viewport());
    let class = |doc: &Document, id: &str| {
        let name = doc.atoms.get("class")?;
        let e = doc.tree().element(doc.element_by_id(id)?)?;
        Some(e.attr(name)?.value.to_string())
    };
    let (p, q) = (doc.element_by_id("p").unwrap(), doc.element_by_id("q").unwrap());
    step(&mut doc, |doc| assert!(doc.set_class(p, "on", true)));
    assert_eq!(class(&doc, "p").as_deref(), Some("on"));
    step(&mut doc, |doc| assert!(doc.set_class(q, "on", true)));
    assert_eq!(class(&doc, "q").as_deref(), Some("x on"));
    step(&mut doc, |doc| {
        assert!(doc.set_class(q, "a-class-long-enough-to-leave-the-inline-bytes", true))
    });
    assert_eq!(
        class(&doc, "q").as_deref(),
        Some("x on a-class-long-enough-to-leave-the-inline-bytes")
    );
    step(&mut doc, |doc| assert!(doc.set_class(q, "x", false)));
    assert_eq!(
        class(&doc, "q").as_deref(),
        Some("on a-class-long-enough-to-leave-the-inline-bytes")
    );
    step(&mut doc, |doc| assert!(doc.set_class(p, "on", false)));
    assert_eq!(class(&doc, "p").as_deref(), Some(""));
}

/// The ranges a host gives back are the ones the next patch fills.
#[test]
fn given_back_ranges_are_filled_again() {
    let mut doc = Document::from_html("live.html", LIVE);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let a = doc.element_by_id("a").unwrap();
    let mut hovered = None;
    let mut last = None;
    for _ in 0..4 {
        let now = if hovered.is_some() { None } else { Some(a) };
        let Damage::Paint(ranges) = step(&mut doc, |d| d.set_hovered(User::FIRST, now)) else {
            panic!("a hover repaints in place");
        };
        hovered = now;
        if let Some(last) = last {
            assert_eq!(ranges.as_ptr(), last);
        }
        last = Some(ranges.as_ptr());
        doc.give_back(ranges);
    }
}

#[test]
fn updates_match_a_fresh_frame() {
    let mut doc = Document::from_html("live.html", LIVE);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert_eq!(doc.update(viewport()), Damage::None);
    let a = doc.element_by_id("a").unwrap();
    let c = doc.element_by_id("c").unwrap();
    let t = doc.element_by_id("t").unwrap();

    // Hovering repaints the card's background and border, in place.
    let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
    assert!(
        matches!(d, Damage::Paint(ref r) if r.len() == 1 && r[0].len() == 2),
        "{d:?}"
    );
    let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(c)));
    assert!(matches!(d, Damage::Paint(ref r) if r.len() == 2), "{d:?}");
    step(&mut doc, |d| d.set_hovered(User::FIRST, None));
    // A class tested from an ancestor recolors the text inside: only its glyph runs.
    let d = step(&mut doc, |d| assert!(d.set_class(a, "dark", true)));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // A box that grows repaints its background and border, in place; nothing else moved. (Before it, the
    // first card, then the title's group, opened by a transform.)
    assert_eq!(
        step(&mut doc, |d| _ = d.set_class(c, "wide", true)),
        Damage::Paint(std::iter::once(5..7).collect())
    );
    // New text the same shape as the old repaints its glyph runs, and the bold run it pushed along.
    let text = doc.tree().children(t).next().unwrap();
    let d = step(&mut doc, |d| _ = d.set_text(text, "Goodbye "));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // Wrapping onto more lines moves most of this small page: it's built again.
    step(&mut doc, |d| _ = d.set_class(a, "wide", true));
    let long = "Goodbye and so long, it has been a pleasure to know you all this time ";
    assert_eq!(step(&mut doc, |d| _ = d.set_text(text, long)), Damage::Full);
    // A new layer and a new shadow change the list's shape: it's built again.
    assert_eq!(step(&mut doc, |d| _ = d.set_class(c, "faded", true)), Damage::Full);
    assert_eq!(step(&mut doc, |d| _ = d.set_class(a, "shadow", true)), Damage::Full);
    // Changes that cancel out cost nothing.
    assert_eq!(
        step(&mut doc, |d| {
            d.set_class(c, "dark", true);
            d.set_class(c, "dark", false);
        }),
        Damage::None
    );
    // Attributes: an id, and the class attribute as a whole.
    step(&mut doc, |d| _ = d.set_attr(c, "class", Some("card dark wide")));
    step(&mut doc, |d| _ = d.set_attr(a, "style", Some("background: teal")));
    // A resize lays out again.
    doc.update(Viewport {
        width: 500.0,
        ..viewport()
    });
    assert_eq!(doc.current().unwrap().viewport.width, 500.0);
}

/// A translate the host sets moves a box without restyling it, before its own transform, and hit testing
/// follows it; taking it away draws the box as its style has it.
#[test]
fn translates_move_boxes_without_restyling() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .card { width: 60px; height: 30px; background: #48c; border-radius: 4px }
        #spun { transform: rotate(90deg) }
    </style></head><body><div class="card" id="a">A</div><div class="card" id="spun">B</div>
    <p id="p">text</p></body></html>"#;
    let mut doc = Document::from_html("translate.html", html);
    doc.update(viewport());
    let (a, spun) = (doc.element_by_id("a").unwrap(), doc.element_by_id("spun").unwrap());
    assert_eq!(doc.hit_test(10.0, 10.0), Some(a));
    // A box without a transform gains one: the list is built again.
    assert_eq!(
        step(&mut doc, |d| assert!(d.set_translate(a, Some((100.0, 0.0))))),
        Damage::Full
    );
    assert_eq!(doc.translate(a), Some((100.0, 0.0)));
    assert_ne!(doc.hit_test(10.0, 10.0), Some(a));
    assert_eq!(doc.hit_test(110.0, 10.0), Some(a));
    // Moving it again rewrites its transform in place, and the same offset moves nothing.
    for x in [140.0, 20.0, 200.5] {
        let d = step(&mut doc, |d| assert!(d.set_translate(a, Some((x, 5.0)))));
        assert!(matches!(d, Damage::Paint(_)), "{x}: {d:?}");
    }
    assert!(!doc.set_translate(a, Some((200.5, 5.0))));
    assert_eq!(doc.update(viewport()), Damage::None);
    assert_eq!(doc.hit_test(210.0, 30.0), Some(a));
    // The translate comes before the box's own transform: the spun box is moved, not its turn.
    step(&mut doc, |d| _ = d.set_translate(spun, Some((0.0, 50.0))));
    let t = doc.translate(spun).unwrap();
    assert_eq!(t, (0.0, 50.0));
    assert_eq!(doc.hit_test(30.0, 95.0), Some(spun));
    // A text node can't be moved, and taking the translate away draws the box where its style has it.
    let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
    assert!(!doc.set_translate(text, Some((1.0, 1.0))));
    step(&mut doc, |d| assert!(d.set_translate(a, None)));
    assert_eq!(doc.hit_test(10.0, 10.0), Some(a));
    assert!(!doc.set_translate(a, None));

    // Percentages are of the box's own size, as a style's would be: 50% of 60px wide, 100% of 30px tall,
    // plus pixels. A box moved by both hits where its style's translate would put it.
    let by = Translate {
        x: 10.0,
        ..Translate::percent(50.0, 100.0)
    };
    step(&mut doc, |d| assert!(d.set_offset(a, Some(by))));
    assert_eq!(doc.offset(a), Some(by));
    assert_eq!(doc.translate(a), Some((10.0, 0.0)), "the pixels alone");
    assert_ne!(doc.hit_test(5.0, 5.0), Some(a));
    assert_eq!(doc.hit_test(45.0, 35.0), Some(a));
    let d = step(&mut doc, |d| {
        assert!(d.set_offset(a, Some(Translate::percent(100.0, 0.0))))
    });
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    assert_eq!(doc.hit_test(65.0, 5.0), Some(a));
    // It draws as the same move written in the style does.
    let live = doc.current().unwrap().display_list.clone();
    let styled = html.replace(r#"id="a">"#, r#"id="a" style="transform: translateX(100%)">"#);
    let mut fresh = Document::from_html("translate.html", &styled);
    assert_eq!(live.cmds.len(), fresh.frame(viewport()).display_list.cmds.len());
}

/// `dir="rtl"` lays a flex row out from the right, puts a line's start at the right, and mirrors back as
/// `dir` goes; every step draws as a fresh frame does.
#[test]
fn right_to_left_mirrors_rows_and_lines() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 10px; line-height: 10px }
        #row { display: flex; width: 200px; height: 20px; gap: 10px }
        #row > div { width: 40px; background: red }
        #t { width: 200px }
        #f { display: flex; width: 200px }
    </style></head><body><div id="row"><div id="a"></div><div id="b"></div></div><p id="t">Hi</p>
    <div id="f">Hi</div></body></html>"#;
    let mut doc = Document::from_html("rtl.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let x = |doc: &Document, id: &str| {
        let node = doc.element_by_id(id).unwrap();
        doc.current()
            .unwrap()
            .layout
            .boxes
            .iter()
            .find(|b| b.node == node)
            .unwrap()
            .rect
            .x
    };
    let align = |doc: &Document| doc.current().unwrap().layout.texts[0].align;
    let f = doc.element_by_id("f").unwrap();
    // A flex row's lone text goes where its one item would: at the row's start.
    let flex_text_x = |doc: &Document| {
        let texts = &doc.current().unwrap().layout.texts;
        texts.iter().find(|t| t.owner == f).unwrap().rect.x
    };
    assert_eq!((x(&doc, "a"), x(&doc, "b")), (0.0, 50.0));
    assert_eq!(align(&doc), sprig_text::TextAlign::Start);
    assert_eq!(flex_text_x(&doc), 0.0);
    step(&mut doc, |d| assert!(d.set_attr(f, "dir", Some("rtl"))));
    assert!(flex_text_x(&doc) > 150.0, "{}", flex_text_x(&doc));
    step(&mut doc, |d| assert!(d.set_attr(f, "dir", None)));
    assert_eq!(flex_text_x(&doc), 0.0);
    let row = doc.element_by_id("row").unwrap();
    step(&mut doc, |d| assert!(d.set_attr(row, "dir", Some("rtl"))));
    assert_eq!((x(&doc, "a"), x(&doc, "b")), (160.0, 110.0));
    let t = doc.element_by_id("t").unwrap();
    step(&mut doc, |d| assert!(d.set_attr(t, "dir", Some("rtl"))));
    assert_eq!(align(&doc), sprig_text::TextAlign::End);
    step(&mut doc, |d| assert!(d.set_attr(row, "dir", None)));
    assert_eq!((x(&doc, "a"), x(&doc, "b")), (0.0, 50.0));
    step(&mut doc, |d| assert!(d.set_attr(t, "dir", Some("ltr"))));
    assert_eq!(align(&doc), sprig_text::TextAlign::Start);
}

/// A safe alignment puts an item that overflows its container at the start; an unsafe one, or neither, keeps
/// the alignment and lets it overflow past the start edge.
#[test]
fn safe_alignment_keeps_overflow_at_the_start() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #row { display: flex; width: 100px; height: 20px; justify-content: end }
        #row.safe { justify-content: safe end }
        #row.unsafe { justify-content: unsafe end }
        #a { width: 150px; flex-shrink: 0 }
    </style></head><body><div id="row"><div id="a"></div></div></body></html>"#;
    let mut doc = Document::from_html("safe.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let x = |doc: &Document| {
        let node = doc.element_by_id("a").unwrap();
        let layout = &doc.current().unwrap().layout;
        layout.boxes.iter().find(|b| b.node == node).unwrap().rect.x
    };
    assert_eq!(x(&doc), -50.0);
    let row = doc.element_by_id("row").unwrap();
    step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("safe"))));
    assert_eq!(x(&doc), 0.0);
    step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("unsafe"))));
    assert_eq!(x(&doc), -50.0);
    step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("safe"))));
    assert_eq!(x(&doc), 0.0);
}

/// Items placed in named grid areas move when they change area and when the grid's template does, and draw as
/// a fresh frame does.
#[test]
fn grid_areas_place_items() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #g { display: grid; width: 300px;
             grid-template: [top] "head head" 20px [mid] "side main" 50px / [left] 100px [split] 1fr [right] }
        #g.flip { grid-template-areas: "head side" "main main" }
        #h { grid-area: head; background: red }
        #s { grid-area: side; background: green }
        #m { grid-area: main; background: blue }
        #f { grid-row: mid / -1; grid-column: split / right; background: gray }
        #m.top { grid-area: head }
    </style></head><body><div id="g"><div id="h"></div><div id="s"></div><div id="m"></div><div id="f"></div>
    </div></body></html>"#;
    let mut doc = Document::from_html("areas.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let rect = |doc: &Document, id: &str| {
        let node = doc.element_by_id(id).unwrap();
        let b = doc
            .current()
            .unwrap()
            .layout
            .boxes
            .iter()
            .find(|b| b.node == node)
            .unwrap();
        (b.rect.x, b.rect.y, b.rect.w, b.rect.h)
    };
    assert_eq!(rect(&doc, "h"), (0.0, 0.0, 300.0, 20.0));
    assert_eq!(rect(&doc, "s"), (0.0, 20.0, 100.0, 50.0));
    assert_eq!(rect(&doc, "m"), (100.0, 20.0, 200.0, 50.0));
    assert_eq!(rect(&doc, "f"), (100.0, 20.0, 200.0, 50.0));
    let (g, m) = (doc.element_by_id("g").unwrap(), doc.element_by_id("m").unwrap());
    step(&mut doc, |d| assert!(d.set_class(m, "top", true)));
    assert_eq!(rect(&doc, "m"), (0.0, 0.0, 300.0, 20.0));
    step(&mut doc, |d| assert!(d.set_class(m, "top", false)));
    step(&mut doc, |d| assert!(d.set_class(g, "flip", true)));
    assert_eq!(rect(&doc, "h"), (0.0, 0.0, 100.0, 20.0));
    assert_eq!(rect(&doc, "s"), (100.0, 0.0, 200.0, 20.0));
    assert_eq!(rect(&doc, "m"), (0.0, 20.0, 300.0, 50.0));
    step(&mut doc, |d| assert!(d.set_class(g, "flip", false)));
    assert_eq!(rect(&doc, "m"), (100.0, 20.0, 200.0, 50.0));
}

/// `set_text` on an element sets its first text child's text, as the C API's does; on an element with no text,
/// nothing changes.
#[test]
fn set_text_on_an_element_sets_its_text() {
    let mut doc = Document::from_html(
        "text.html",
        "<html><body><h1 id='t'>Old</h1><div id='e'></div></body></html>",
    );
    doc.update(viewport());
    let h1 = doc.element_by_id("t").unwrap();
    assert!(doc.set_text(h1, "New title"));
    assert!(!doc.set_text(h1, "New title"), "the same text again changes nothing");
    let empty = doc.element_by_id("e").unwrap();
    assert!(!doc.set_text(empty, "x"));
    doc.update(viewport());
    let text = doc.tree().children(h1).next().unwrap();
    assert!(matches!(&doc.tree().get(text).unwrap().kind, NodeKind::Text(t) if &**t == "New title"));
}
