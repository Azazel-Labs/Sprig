use super::*;

#[test]
fn a_canvas_is_a_host_slot() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .game { width: 200px; height: 100px; border: 2px solid black; padding: 3px; border-radius: 10px }
        .shift { margin-left: 30px }
    </style></head><body>
        <canvas id="plain">fallback</canvas><canvas class="game" id="game"><p>fallback</p></canvas>
        <p id="p">After</p>
    </body></html>"#;
    let mut doc = Document::from_html("canvas.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let (plain, game) = (doc.element_by_id("plain").unwrap(), doc.element_by_id("game").unwrap());
    let frame = doc.current().unwrap();
    // A canvas is a block, 300 by 150 unless styled, and its children are fallback that isn't laid out.
    let rect = |n| frame.layout.box_of(n).unwrap().rect;
    assert_eq!(rect(plain), Rect::new(0.0, 0.0, 300.0, 150.0));
    assert_eq!(rect(game), Rect::new(0.0, 150.0, 210.0, 110.0));
    assert_eq!(frame.layout.texts.len(), 1, "only the paragraph after has text");
    // The host draws in the content box, with the padding edge's corners continued inward.
    let hosts: Vec<_> = frame
        .display_list
        .cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Host { node, shape } => Some((*node, *shape)),
            _ => None,
        })
        .collect();
    assert_eq!(
        hosts,
        [
            (plain, RRect::new(Rect::new(0.0, 0.0, 300.0, 150.0), [0.0; 4])),
            (game, RRect::new(Rect::new(5.0, 155.0, 200.0, 100.0), [5.0; 4])),
        ]
    );
    // A canvas that moves is patched in place.
    let d = step(&mut doc, |d| _ = d.set_class(game, "shift", true));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
}

const SVG: &str = r##"<html><head><style>
    body { margin: 0; font-size: 14px; color: #0000ff }
    .icon { width: 40px; color: #00ff00 }
    .icon:hover { color: #ff0000 }
    .hot { color: #ff00ff }
</style></head><body>
    <svg id="plain"></svg>
    <svg id="pic" width="100" height="50" viewBox="0 0 20 10">
        <rect id="r" x="0" y="0" width="10" height="10" fill="#ff0000"/>
        <g fill="none" stroke="currentColor" stroke-width="2" transform="translate(10 0)">
            <circle id="c" cx="5" cy="5" r="3"/>
        </g>
    </svg>
    <svg class="icon" id="icon" viewBox="0 0 10 10"><path id="tri" d="M0 0H10V10Z" fill="currentColor"/></svg>
    <p>After</p>
</body></html>"##;

#[test]
fn svg_draws_its_shapes() {
    let mut doc = Document::from_html("svg.html", SVG);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (plain, pic, icon) = (id(&doc, "plain"), id(&doc, "pic"), id(&doc, "icon"));
    let frame = doc.frame(viewport());
    let rect = |n| frame.layout.box_of(n).unwrap().rect;
    // Sized like an image: 300 by 150 with nothing to go on, by its attributes, or by CSS and its viewBox.
    assert_eq!(rect(plain), Rect::new(0.0, 0.0, 300.0, 150.0));
    assert_eq!(rect(pic), Rect::new(0.0, 150.0, 100.0, 50.0));
    assert_eq!(rect(icon), Rect::new(0.0, 200.0, 40.0, 40.0));
    assert_eq!(frame.layout.texts.len(), 1, "an svg's children aren't laid out");
    let paths = frame
        .display_list
        .cmds
        .iter()
        .filter(|c| matches!(c, Cmd::Path { .. }))
        .count();
    assert_eq!(paths, 3);
    let image = doc.render_on_white(&frame, 1.0);
    // The viewBox scales by 5: the red square fills the left half, the ring is drawn in the inherited
    // `currentColor` (the body's blue), and the triangle in the icon's green.
    assert_eq!(image.pixel(25, 175), [255, 0, 0, 255]);
    assert_eq!(image.pixel(75, 175), [255, 255, 255, 255], "the ring's middle is empty");
    assert_eq!(image.pixel(75, 160), [0, 0, 255, 255], "the ring");
    assert_eq!(image.pixel(35, 205), [0, 255, 0, 255]);
    assert_eq!(image.pixel(5, 235), [255, 255, 255, 255], "below the diagonal");
}

#[test]
fn svg_updates_match_a_fresh_frame() {
    let mut doc = Document::from_html("svg.html", SVG);
    doc.update(viewport());
    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (pic, icon, r, c, tri) = (
        id(&doc, "pic"),
        id(&doc, "icon"),
        id(&doc, "r"),
        id(&doc, "c"),
        id(&doc, "tri"),
    );
    // Hovering the svg recolors its `currentColor` shapes, in place.
    let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(icon)));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| d.set_hovered(User::FIRST, None));
    // A class on a shape, tested by a selector, repaints the svg it's in.
    let d = step(&mut doc, |d| _ = d.set_class(c, "hot", true));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // Attributes change the drawing: a new color, new geometry, a shape that stops drawing.
    let d = step(&mut doc, |d| _ = d.set_attr(r, "fill", Some("#00ff00")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    let d = step(&mut doc, |d| _ = d.set_attr(tri, "d", Some("M0 0H5V5Z")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| _ = d.set_attr(r, "fill", Some("none")));
    step(&mut doc, |d| _ = d.set_attr(r, "fill", None));
    // The svg's own size lays it out again.
    step(&mut doc, |d| _ = d.set_attr(pic, "width", Some("200")));
    step(&mut doc, |d| _ = d.set_attr(pic, "viewBox", Some("0 0 10 10")));
    assert_eq!(
        doc.current().unwrap().layout.box_of(pic).unwrap().rect,
        Rect::new(0.0, 150.0, 200.0, 50.0),
        "both sizes are given, so the viewBox's ratio doesn't apply"
    );
    step(&mut doc, |d| _ = d.set_attr(pic, "height", None));
    assert_eq!(doc.current().unwrap().layout.box_of(pic).unwrap().rect.h, 200.0);
}

#[test]
fn transform_updates_match_a_fresh_frame() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        .card { margin: 10px; padding: 8px; background: #eee; transform: rotate(2deg) }
        .card:hover { transform: rotate(-4deg) scale(1.1) translate(5%, 2px) }
        .flat { transform: none }
        .wide { transform-origin: left top }
        .up .inner { transform: translateY(-3px) }
    </style></head><body>
        <div class="card" id="a"><p>Card <b>text</b></p><div class="inner" id="i">inner</div></div>
    </body></html>"#;
    let mut doc = Document::from_html("t.html", html);
    doc.update(viewport());
    let a = doc.element_by_id("a").unwrap();
    // A transform that changes repaints one command: everything inside moves with it.
    let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
    assert!(
        matches!(d, Damage::Paint(ref r) if r.len() == 1 && r[0].len() == 1),
        "{d:?}"
    );
    let d = step(&mut doc, |d| _ = d.set_class(a, "wide", true));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| d.set_hovered(User::FIRST, None));
    // Gaining or losing a transform changes the list's shape.
    step(&mut doc, |d| _ = d.set_class(a, "up", true));
    step(&mut doc, |d| _ = d.set_class(a, "flat", true));
    step(&mut doc, |d| _ = d.set_class(a, "flat", false));
}

#[test]
fn svg_gradients_paint_and_patch() {
    let html = r##"<html><head><style>
        body { margin: 0 }
        svg { width: 100px; height: 20px }
        .warm stop:first-child { stop-color: #ffff00 }
    </style></head><body>
        <svg id="s" viewBox="0 0 100 20">
            <defs>
                <linearGradient id="g">
                    <stop offset="0" stop-color="#ff0000"/>
                    <stop offset="1" stop-color="#0000ff"/>
                </linearGradient>
                <linearGradient id="back" href="#g" x1="1" x2="0"/>
                <radialGradient id="r"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#000000"/></radialGradient>
            </defs>
            <rect id="a" width="50" height="10" fill="url(#g)"/>
            <rect id="b" x="50" width="50" height="10" fill="url(#back)"/>
            <rect id="c" y="10" width="10" height="10" fill="url(#none) #00ff00"/>
            <rect id="d" x="10" y="10" width="10" height="10" fill="url(#none)"/>
            <rect id="e" x="20" y="10" width="20" height="10" fill="url(#r)"/>
        </svg>
    </body></html>"##;
    let mut doc = Document::from_html("grad.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    // Across each shape's own bounds; the second runs backward from the first's stops.
    let [r, _, b, _] = image.pixel(1, 5);
    assert!(r > 240 && b < 15, "{r} {b}");
    let [r, _, b, _] = image.pixel(48, 5);
    assert!(r < 15 && b > 240, "{r} {b}");
    let [r, _, b, _] = image.pixel(51, 5);
    assert!(r < 15 && b > 240, "{r} {b}");
    // A missing gradient paints the fallback, or nothing.
    assert_eq!(image.pixel(5, 15), [0, 255, 0, 255]);
    assert_eq!(image.pixel(15, 15), [255, 255, 255, 255]);
    // Radial: white at the center of its box, black past its edge.
    assert!(image.pixel(30, 15)[0] > 200);
    assert!(image.pixel(21, 11)[0] < 30, "{:?}", image.pixel(21, 11));
    // A stop's style changing repaints the shapes that use it.
    let s = doc.element_by_id("s").unwrap();
    let damage = step(&mut doc, |d| _ = d.set_class(s, "warm", true));
    assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    let a = doc.element_by_id("a").unwrap();
    step(&mut doc, |d| _ = d.set_attr(a, "fill", Some("url(#r)")));
    step(&mut doc, |d| _ = d.set_attr(a, "stroke", Some("url(#back)")));
    step(&mut doc, |d| _ = d.set_attr(a, "fill", Some("#123456")));
    let frame = doc.current().unwrap().clone();
    let image = doc.render_on_white(&frame, 1.0);
    assert_eq!(image.pixel(25, 5), [0x12, 0x34, 0x56, 255]);
}

/// A 100 by 100, one-second animation at 10 fps: a 20 by 20 red square sliding from x 10 to x 90.
const SLIDE: &str = r##"{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[
    {"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},"shapes":[
        {"ty":"rc","p":{"a":1,"k":[{"t":0,"s":[10,50],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":10,"s":[90,50]}]},
         "s":{"a":0,"k":[20,20]},"r":{"a":0,"k":0}},
        {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100},"r":1}]}]}"##;

/// A 4 by 2 image: red on the left half, blue on the right.
fn halves() -> Arc<sprig_image::Image> {
    let mut px = Vec::new();
    for _ in 0..2 {
        for x in 0..4 {
            px.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    Arc::new(sprig_image::Image::from_rgba8(4, 2, px).unwrap())
}

#[test]
fn imgs_show_their_images_sized_and_fitted() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #a { width: 40px }
        #b { width: 40px; height: 40px; object-fit: contain }
        #d { width: 40px; image-rendering: pixelated }
    </style></head><body>
        <img id="a" src="halves.png">
        <img id="b" src="halves.png">
        <img id="c" src="missing.png" width="10" height="10">
        <img id="d" src="halves.png">
        <img id="e" src="halves.png">
    </body></html>"#;
    let mut doc = Document::from_html("img.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let height = |doc: &Document, id: &str| {
        let n = doc.element_by_id(id).unwrap();
        doc.current().unwrap().layout.box_of(n).unwrap().rect.h
    };
    // Nothing to show yet: empty, but for the one whose attributes size it.
    assert_eq!(height(&doc, "a"), 0.0);
    assert_eq!(height(&doc, "c"), 10.0);
    step(&mut doc, |d| d.set_image("halves.png", halves()));
    // Its width given, its height keeps the image's shape; with neither, it's the image's size.
    assert_eq!(height(&doc, "a"), 20.0);
    assert_eq!(height(&doc, "b"), 40.0);
    assert_eq!(height(&doc, "e"), 2.0);
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(5, 10), [255, 0, 0, 255]);
    assert_eq!(image.pixel(35, 10), [0, 0, 255, 255]);
    // Contained, centered in its 40 by 40 box (from y 20): white above and below the image.
    assert_eq!(image.pixel(5, 25), [255, 255, 255, 255]);
    assert_eq!(image.pixel(5, 40), [255, 0, 0, 255]);
    assert_eq!(image.pixel(5, 55), [255, 255, 255, 255]);
    // Smooth blends the halves where they meet; pixelated doesn't (it starts at y 70).
    let blended = image.pixel(19, 10);
    assert!(blended[0] < 255 && blended[2] > 0, "{blended:?}");
    assert_eq!(image.pixel(19, 80), [255, 0, 0, 255]);
    assert_eq!(image.pixel(20, 80), [0, 0, 255, 255]);

    // Another src shows what's loaded under it: nothing, until it's back.
    let a = doc.element_by_id("a").unwrap();
    step(&mut doc, |d| _ = d.set_attr(a, "src", Some("missing.png")));
    assert_eq!(height(&doc, "a"), 0.0);
    step(&mut doc, |d| _ = d.set_attr(a, "src", Some("halves.png")));
    assert_eq!(height(&doc, "a"), 20.0);
    // A load that fails says why.
    assert!(doc.load_image("bad.png", b"not an image").is_err());
    step(&mut doc, |d| d.remove_image("halves.png"));
    assert_eq!(height(&doc, "e"), 0.0);
}

#[test]
fn backgrounds_show_images_sized_placed_and_repeated() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        div { width: 40px; image-rendering: pixelated }
        #t { height: 20px; background: url(halves.png) }
        #c { height: 40px; background: url("halves.png") center / contain no-repeat }
        #s { height: 10px; background: url(halves.png) 0 0 / 20px auto repeat-x }
        #s.other { background-image: url(other.png) }
        #s:hover { background-image: url(hover.png) }
    </style></head><body>
        <div id="t"></div><div id="c"></div><div id="s"></div>
        <div id="i" style="height: 10px; background: url(inline.png), linear-gradient(#0f0, #0f0)"></div>
    </body></html>"#;
    let mut doc = Document::from_html("bg.html", html);
    // What the sheets and inline styles name, whether a rule matches yet or not.
    let mut asked = Vec::new();
    doc.load_images_with(|src| {
        asked.push(src.to_string());
        Err("not here".into())
    });
    asked.sort();
    assert_eq!(asked, ["halves.png", "hover.png", "inline.png", "other.png"]);
    assert_eq!(
        doc.diagnostics().iter().filter(|d| d.code == "missing-image").count(),
        4
    );
    doc.update(viewport());
    let pixels = |doc: &mut Document, at: &[(u32, u32)]| {
        let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
        at.iter().map(|&(x, y)| image.pixel(x, y)).collect::<Vec<_>>()
    };
    const R: [u8; 4] = [255, 0, 0, 255];
    const B: [u8; 4] = [0, 0, 255, 255];
    const W: [u8; 4] = [255, 255, 255, 255];
    const G: [u8; 4] = [0, 255, 0, 255];
    // Nothing loaded: the image layers draw nothing, the gradient under one still does.
    assert_eq!(pixels(&mut doc, &[(1, 10), (5, 40), (5, 65), (5, 75)]), [W, W, W, G]);
    step(&mut doc, |d| d.set_image("halves.png", halves()));
    // Its natural size, repeated; contained and centered, once; 20 px wide keeping its shape, across only.
    let at = [
        (0, 1),
        (2, 1),
        (4, 19),
        (6, 19),
        (5, 25),
        (5, 35),
        (35, 35),
        (5, 55),
        (5, 65),
        (15, 65),
        (25, 65),
        (35, 65),
    ];
    assert_eq!(pixels(&mut doc, &at), [R, B, R, B, W, R, B, W, R, B, R, B]);
    let s = doc.element_by_id("s").unwrap();
    step(&mut doc, |d| _ = d.set_class(s, "other", true));
    assert_eq!(pixels(&mut doc, &[(5, 65)]), [W]);
    step(&mut doc, |d| d.set_image("other.png", halves()));
    assert_eq!(pixels(&mut doc, &[(5, 65), (15, 65)]), [R, B]);
    step(&mut doc, |d| d.set_image("inline.png", halves()));
    assert_eq!(pixels(&mut doc, &[(0, 75), (2, 75)]), [R, B]);
    step(&mut doc, |d| d.remove_image("halves.png"));
    assert_eq!(pixels(&mut doc, &[(0, 1), (5, 35), (5, 65)]), [W, W, R]);
}

#[test]
fn lottie_plays_by_the_clock() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #wide { width: 100px; height: 50px }
    </style></head><body>
        <lottie id="l" src="slide.json" width="200" height="200">fallback text</lottie>
        <lottie id="wide" src="slide.json" loop></lottie>
    </body></html>"#;
    let mut doc = Document::from_html("lottie.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    assert!(!doc.is_animating());
    let warnings = doc.set_animation("slide.json", SLIDE).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(doc.set_animation("bad.json", "{}").is_err());
    step(&mut doc, |_| {});
    assert!(doc.is_animating());
    let frame = doc.current().unwrap().clone();
    // Its children are fallback content, not laid out.
    assert!(frame.layout.texts.is_empty());
    let image = doc.render_on_white(&frame, 1.0);
    // Twice its size in the 200 by 200 box: the square spans 0 to 40 across, 80 to 120 down.
    assert_eq!(image.pixel(20, 100), [255, 0, 0, 255]);
    assert_eq!(image.pixel(60, 100), [255, 255, 255, 255]);
    // Half its size, centered in the 100 by 50 box below: x 25 to 75, the square at 25 to 35.
    assert_eq!(image.pixel(30, 225), [255, 0, 0, 255]);
    assert_eq!(image.pixel(20, 225), [255, 255, 255, 255]);

    // Half way, the square has moved; only its command changes.
    let d = step(&mut doc, |d| d.set_time(0.5));
    assert!(matches!(d, Damage::Paint(ref r) if r.len() == 2), "{d:?}");
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(100, 100), [255, 0, 0, 255]);
    assert_eq!(image.pixel(20, 100), [255, 255, 255, 255]);
    // The same time again repaints nothing.
    assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);

    // Past the end, the first holds its last frame and the looping one goes round again.
    step(&mut doc, |d| d.set_time(1.25));
    assert!(doc.is_animating());
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(179, 100), [255, 0, 0, 255]);
    assert_eq!(image.pixel(36, 225), [255, 0, 0, 255]);
    let wide = doc.element_by_id("wide").unwrap();
    step(&mut doc, |d| _ = d.set_attr(wide, "loop", None));
    assert!(!doc.is_animating());
    assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);

    // Another src plays what's loaded under it: nothing, until it's back.
    let l = doc.element_by_id("l").unwrap();
    step(&mut doc, |d| _ = d.set_attr(l, "src", Some("missing.json")));
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(179, 100), [255, 255, 255, 255]);
    step(&mut doc, |d| _ = d.set_attr(l, "src", Some("slide.json")));
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(179, 100), [255, 0, 0, 255]);

    // A new size refits it; a new animation replaces it.
    step(&mut doc, |d| _ = d.set_attr(l, "width", Some("100")));
    step(&mut doc, |d| {
        d.set_animation("slide.json", &SLIDE.replace("[1,0,0,1]", "[0,0,1,1]"))
            .unwrap();
    });
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(89, 100), [0, 0, 255, 255]);
}

/// Many copies of an animation, at a few sizes, draw each frame as a fresh frame does, as they play, move,
/// resize and hide.
#[test]
fn many_animations_draw_as_fresh_frames() {
    let mut copies = String::new();
    for i in 0..12 {
        let size = [40, 40, 60, 40][i % 4];
        copies.push_str(&format!(
            r#"<lottie id="l{i}" src="slide.json" width="{size}" height="{size}" loop></lottie>"#
        ));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0 }}
        #row {{ display: flex; flex-wrap: wrap; gap: 3px }}
        #row.wide {{ padding-left: 7px }}
        .hidden {{ visibility: hidden }}
    </style></head><body><div id="row">{copies}</div></body></html>"#
    );
    let mut doc = Document::from_html("spinners.html", &html);
    doc.update(viewport());
    doc.set_animation("slide.json", SLIDE).unwrap();
    step(&mut doc, |_| {});
    let row = doc.element_by_id("row").unwrap();
    let (l3, l5) = (doc.element_by_id("l3").unwrap(), doc.element_by_id("l5").unwrap());
    for f in 1..16 {
        let d = step(&mut doc, |d| {
            d.set_time(f as f64 * 0.07);
            match f {
                4 | 9 => _ = d.set_class(row, "wide", f == 4),
                6 => _ = d.set_attr(l3, "width", Some("50")),
                11 | 13 => _ = d.set_class(l5, "hidden", f == 11),
                _ => {}
            }
        });
        assert!(matches!(d, Damage::Paint(_) | Damage::Full), "{f}: {d:?}");
        if [1, 2, 3, 8].contains(&f) {
            assert!(matches!(d, Damage::Paint(_)), "{f}: {d:?}");
        }
    }
}

#[test]
fn svg_paint_is_css() {
    let html = r##"<html><head><style>
        body { margin: 0; color: #0000ff }
        svg { width: 30px; height: 30px; fill: #00ff00 }
        .css rect { fill: #ff0000 }
        .outline { fill: none; stroke: currentColor; stroke-width: 4 }
        .outline:hover { stroke: #ff00ff }
    </style></head><body>
        <svg id="a" viewBox="0 0 30 30"><rect width="30" height="30"/></svg>
        <svg id="b" viewBox="0 0 30 30"><rect width="30" height="30" fill="#000000"/></svg>
        <svg id="c" class="css" viewBox="0 0 30 30"><rect width="30" height="30" fill="#000000"/></svg>
        <svg id="d" class="outline" viewBox="0 0 30 30"><rect x="5" y="5" width="20" height="20"/></svg>
    </body></html>"##;
    let mut doc = Document::from_html("svgcss.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    // Inherited from the svg's CSS; an attribute beats inheritance; an author rule beats the attribute.
    assert_eq!(image.pixel(15, 15), [0, 255, 0, 255]);
    assert_eq!(image.pixel(15, 45), [0, 0, 0, 255]);
    assert_eq!(image.pixel(15, 75), [255, 0, 0, 255]);
    // A stroke from CSS in `currentColor`, its width in user units, the inside unfilled.
    assert_eq!(image.pixel(5, 95), [0, 0, 255, 255]);
    assert_eq!(image.pixel(15, 105), [255, 255, 255, 255]);
    // Hovering restyles the stroke, a paint-only patch.
    let d = doc.element_by_id("d").unwrap();
    let damage = step(&mut doc, |doc| doc.set_hovered(User::FIRST, Some(d)));
    assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    let rect = doc
        .tree()
        .children(d)
        .find(|&n| doc.tree().element(n).is_some())
        .unwrap();
    step(&mut doc, |doc| _ = doc.set_attr(rect, "stroke-width", Some("1")));
    let frame = doc.current().unwrap().clone();
    let image = doc.render_on_white(&frame, 1.0);
    assert_eq!(image.pixel(5, 95), [255, 0, 255, 255]);
}

const CLIPS: &str = r##"<html><head><style>
    body { margin: 0 }
    .box { width: 40px; height: 40px; background: #ff0000 }
    .round { clip-path: circle(50%) }
    .corner { clip-path: polygon(0 0, 100% 0, 0 100%) }
    .cut { clip-path: url(#c) }
    .pic { display: block; width: 60px; height: 40px; color: #0000ff }
    .hot { fill: #ff8800 }
</style></head><body>
    <svg width="0" height="0"><defs>
        <clipPath id="c"><rect id="cr" width="20" height="40"/><rect x="30" width="10" height="40"/></clipPath>
        <symbol id="s" viewBox="0 0 10 10"><rect id="sr" width="10" height="10" fill="currentColor"/></symbol>
        <rect id="p" width="20" height="20"/>
        <rect id="q" width="10" height="10" fill="#ff00ff"/>
    </defs></svg>
    <div class="box round" id="a"></div>
    <div class="box cut" id="b"></div>
    <svg class="pic" id="u" viewBox="0 0 60 40">
        <use href="#s" width="20" height="20"/>
        <use href="#p" x="20" fill="#00ff00"/>
        <use href="#q" x="45" y="5" fill="#00ff00"/>
        <use id="self" href="#self"/>
        <g opacity="0.5">
            <rect y="20" width="30" height="20" fill="#000"/>
            <rect x="10" y="20" width="30" height="20" fill="#000"/>
        </g>
        <g opacity="0.5" style="isolation: isolate">
            <rect x="42" y="20" width="10" height="20" fill="#000"/>
            <rect x="47" y="20" width="10" height="20" fill="#000"/>
        </g>
    </svg>
</body></html>"##;

#[test]
fn clip_paths_and_uses_paint_and_patch() {
    let mut doc = Document::from_html("clips.html", CLIPS);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    let white = [255, 255, 255, 255];
    // `circle(50%)` of a 40 pixel square is the circle in it.
    assert_eq!(image.pixel(20, 20), [255, 0, 0, 255]);
    assert_eq!(image.pixel(2, 2), white, "outside the circle");
    // `url(#c)` is both its rects, in the box's pixels.
    assert_eq!(image.pixel(10, 60), [255, 0, 0, 255]);
    assert_eq!(image.pixel(25, 60), white, "between the clip's rects");
    assert_eq!(image.pixel(35, 60), [255, 0, 0, 255]);
    // A used symbol fills its viewport with the use's `currentColor`; a used rect takes the use's fill unless
    // it sets its own.
    assert_eq!(image.pixel(10, 90), [0, 0, 255, 255]);
    assert_eq!(image.pixel(30, 90), [0, 255, 0, 255]);
    assert_eq!(image.pixel(50, 90), [255, 0, 255, 255]);
    // A half-opaque group fades each rect, so where they overlap is darker; isolated, it's one layer, and
    // where they overlap is no darker.
    let gray = image.pixel(5, 110);
    assert!(gray[0] > 100 && gray[0] < 160, "{gray:?}");
    let both = image.pixel(20, 110);
    assert!(both[0] > 50 && both[0] < 80, "{both:?}");
    assert_eq!(image.pixel(44, 110), gray);
    assert_eq!(image.pixel(50, 110), gray);

    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (a, c, cr, sr, p) = (
        id(&doc, "a"),
        id(&doc, "c"),
        id(&doc, "cr"),
        id(&doc, "sr"),
        id(&doc, "p"),
    );
    // Changes in the svg of definitions repaint what uses them in other svgs and boxes.
    step(&mut doc, |d| _ = d.set_attr(cr, "width", Some("30")));
    let d = step(&mut doc, |d| _ = d.set_attr(sr, "fill", Some("#ffff00")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| _ = d.set_class(p, "hot", true));
    step(&mut doc, |d| _ = d.set_attr(c, "id", Some("gone")));
    step(&mut doc, |d| _ = d.set_attr(c, "id", Some("c")));
    // A box's clip changes kind, and goes.
    step(&mut doc, |d| _ = d.set_class(a, "corner", true));
    step(&mut doc, |d| _ = d.set_class(a, "round", false));
    step(&mut doc, |d| _ = d.set_class(a, "corner", false));
    step(&mut doc, |d| _ = d.set_class(a, "round", true));
}

const MASKS: &str = r##"<html><head><style>
    body { margin: 0 }
    .box { width: 40px; height: 40px; background: #ff0000 }
    .fade { mask-image: linear-gradient(to right, black, transparent) }
    .solid { mask-image: linear-gradient(black, black) }
    .holes { mask: url(#m) }
    .pic { display: block; width: 60px; height: 40px }
</style></head><body>
    <svg width="0" height="0"><defs>
        <mask id="m"><rect id="mr" width="20" height="40" fill="white"/></mask>
        <mask id="a" mask-type="alpha"><rect id="ar" x="30" width="30" height="40" fill="#000"/></mask>
    </defs></svg>
    <div class="box fade" id="f"></div>
    <div class="box holes" id="h"></div>
    <svg class="pic" viewBox="0 0 60 40">
        <g mask="url(#a)">
            <rect id="gr" width="60" height="40" fill="#00ff00"/>
            <circle cx="45" cy="20" r="5" fill="#0000ff"/>
        </g>
    </svg>
    <svg class="pic" viewBox="0 0 60 40">
        <g clip-path="inset(10px)"><rect x="10" width="40" height="40" fill="#000"/></g>
    </svg>
</body></html>"##;

#[test]
fn masks_paint_and_patch() {
    let mut doc = Document::from_html("masks.html", MASKS);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    let white = [255, 255, 255, 255];
    // A gradient's alpha fades the box out to the right.
    let left = image.pixel(1, 20);
    assert!(left[1] < 20 && left[0] == 255, "{left:?}");
    let right = image.pixel(38, 20);
    assert!(right[1] > 230, "{right:?}");
    // A white rect in a luminance mask shows its part of the box, in the box's pixels.
    assert_eq!(image.pixel(10, 60), [255, 0, 0, 255]);
    assert_eq!(image.pixel(30, 60), white, "outside the mask's rect");
    // An alpha mask shows the group where its black rect is, its region the group's bounds and more.
    assert_eq!(image.pixel(50, 100), [0, 255, 0, 255]);
    assert_eq!(image.pixel(45, 100), [0, 0, 255, 255]);
    assert_eq!(image.pixel(10, 100), white);
    // A group's bounds are its children's, so a basic shape clips it.
    assert_eq!(image.pixel(30, 140), [0, 0, 0, 255]);
    assert_eq!(image.pixel(15, 140), white, "inset from the group's left");
    assert_eq!(image.pixel(30, 125), white, "inset from the group's top");

    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (f, h, m, a, mr, gr) = (
        id(&doc, "f"),
        id(&doc, "h"),
        id(&doc, "m"),
        id(&doc, "a"),
        id(&doc, "mr"),
        id(&doc, "gr"),
    );
    // What a mask draws and what it masks change in place.
    let d = step(&mut doc, |d| _ = d.set_attr(mr, "width", Some("30")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    let d = step(&mut doc, |d| _ = d.set_attr(gr, "fill", Some("#ffff00")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    let d = step(&mut doc, |d| _ = d.set_class(f, "solid", true));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // By luminance, its black rect hides everything.
    step(&mut doc, |d| _ = d.set_attr(a, "mask-type", Some("luminance")));
    // The group's bounds, and so the mask's region, change.
    step(&mut doc, |d| _ = d.set_attr(gr, "width", Some("20")));
    // A mask that goes, comes back, and changes kind.
    step(&mut doc, |d| _ = d.set_attr(m, "id", Some("gone")));
    step(&mut doc, |d| _ = d.set_attr(m, "id", Some("m")));
    step(&mut doc, |d| _ = d.set_class(f, "fade", false));
    step(&mut doc, |d| _ = d.set_class(h, "holes", false));
    step(&mut doc, |d| _ = d.set_class(h, "solid", true));
    step(&mut doc, |d| _ = d.set_class(f, "solid", false));
}

const SVG_TEXT: &str = r##"<html><head><style>
    body { margin: 0 }
    .pic { display: block; width: 200px; height: 100px }
</style></head><body>
    <svg class="pic" viewBox="0 0 200 100">
        <defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/>
        </linearGradient></defs>
        <text id="a" x="100" y="30" text-anchor="end" font-size="20" fill="#000">
            Left <tspan id="s" fill="#f00">Red</tspan></text>
        <text id="b" x="100" y="70" font-size="20" fill="url(#g)">Right</text>
    </svg>
</body></html>"##;

#[test]
fn text_looks_for_an_svg_only_when_the_tree_has_one() {
    let mut doc = Document::from_html("plain.html", "<body><p>a</p></body>");
    assert!(!doc.has_svg);
    let body = doc.tree().children(doc.tree().root()).next().unwrap();
    doc.append_element(body, "svg");
    assert!(doc.has_svg, "an svg added later is found");
    assert!(Document::from_html("svg.html", SVG_TEXT).has_svg);
}

#[test]
fn svg_text_paints_and_patches() {
    let mut doc = Document::from_html("text.html", SVG_TEXT);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let frame = doc.frame(viewport());
    let image = doc.render_on_white(&frame, 1.0);
    let any = |x0: u32, x1: u32, y0: u32, y1: u32, f: &dyn Fn([u8; 4]) -> bool| {
        (y0..y1).any(|y| (x0..x1).any(|x| f(image.pixel(x, y))))
    };
    let dark = |p: [u8; 4]| p[0] < 100 && p[1] < 100 && p[2] < 100;
    let red = |p: [u8; 4]| p[0] > 200 && p[1] < 80 && p[2] < 80;
    let colored = |p: [u8; 4]| p[1] < 120 && (p[0] > 120 || p[2] > 120);
    // Anchored at its end: all of it left of x = 100, the tspan in its own fill.
    assert!(any(0, 100, 12, 32, &dark));
    assert!(any(0, 100, 12, 32, &red));
    assert!(!any(102, 200, 8, 34, &|p| p != [255, 255, 255, 255]));
    // A gradient fill, from x = 100 on.
    assert!(any(100, 200, 52, 72, &colored));
    assert!(!any(0, 98, 48, 74, &|p| p != [255, 255, 255, 255]));

    let id = |d: &Document, s| d.element_by_id(s).unwrap();
    let (a, b, s) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "s"));
    let word = doc.tree().children(b).next().unwrap();
    // A tspan's fill, and text inside an svg, repaint in place.
    let d = step(&mut doc, |d| _ = d.set_attr(s, "fill", Some("#00ff00")));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    let d = step(&mut doc, |d| _ = d.set_text(word, "Changed"));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    step(&mut doc, |d| _ = d.set_attr(a, "text-anchor", Some("middle")));
    step(&mut doc, |d| _ = d.set_attr(a, "font-size", Some("30")));
    step(&mut doc, |d| _ = d.set_attr(s, "x", Some("20")));
    step(&mut doc, |d| _ = d.set_attr(s, "dy", Some("-5")));
    // Turned, or stroked, text draws its outlines.
    step(&mut doc, |d| _ = d.set_attr(a, "transform", Some("rotate(10 100 30)")));
    step(&mut doc, |d| _ = d.set_attr(b, "stroke", Some("#000")));
    step(&mut doc, |d| _ = d.set_attr(b, "dominant-baseline", Some("central")));
    step(&mut doc, |d| _ = d.set_text(word, "   "));
    step(&mut doc, |d| _ = d.set_attr(s, "style", Some("display: none")));
}

/// Sprites (`#xywh=` regions of one file), tints and border images: the file is loaded once, a sprite is its
/// region's size, a border image draws in place of the border once it's loaded, and loading it repaints.
#[test]
fn sprites_tints_and_border_images_draw_from_one_file() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        img { image-rendering: pixelated }
        #f { width: 20px; height: 10px; border: 3px solid #000; border-image: url("halves.png#xywh=0,0,4,2") 1 }
        #t { image-tint: rgba(0, 255, 0, 0.5) }
    </style></head><body>
        <img id="l" src="halves.png#xywh=0,0,2,2"><img id="t" src="halves.png#xywh=2,0,2,2"><div id="f"></div>
    </body></html>"#;
    let mut doc = Document::from_html("art.html", html);
    let mut asked = Vec::new();
    doc.load_images_with(|src| {
        asked.push(src.to_string());
        Err("not here".into())
    });
    assert_eq!(asked, ["halves.png"]);
    doc.update(viewport());
    let cmds = |doc: &Document| doc.current().unwrap().display_list.cmds.clone();
    // Not loaded: the border draws.
    assert!(cmds(&doc).iter().any(|c| matches!(c, Cmd::Border { .. })));
    assert_ne!(step(&mut doc, |d| d.set_image("halves.png", halves())), Damage::None);
    let frame = doc.current().unwrap();
    let rect = |id: &str| frame.layout.box_of(doc.element_by_id(id).unwrap()).unwrap().rect;
    assert_eq!(
        (rect("l").w, rect("l").h),
        (2.0, 2.0),
        "a sprite's natural size is its region's"
    );
    let (tx, ty) = (rect("t").x as u32, rect("t").y as u32);
    let images: Vec<_> = cmds(&doc)
        .into_iter()
        .filter_map(|c| match c {
            Cmd::Image { region, tint, .. } => Some((region, tint)),
            _ => None,
        })
        .collect();
    assert!(
        !cmds(&doc).iter().any(|c| matches!(c, Cmd::Border { .. })),
        "the border image replaces it"
    );
    assert_eq!(images[0], ([0, 0, 2, 2], [255; 4]));
    assert_eq!(images[1], ([2, 0, 2, 2], [0, 255, 0, 128]));
    // The frame: the 4 by 2 image cut 1 px in has no middle row, so four corners, the top and the bottom.
    assert_eq!(images.len(), 2 + 6);
    let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
    assert_eq!(image.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(image.pixel(tx, ty), [127, 127, 127, 255], "blue under half green");
}

/// A border image whose widths are lengths draws on a box with no border, background or shadow of its own.
#[test]
fn border_images_draw_without_a_border() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        #f { width: 20px; height: 10px; border-image: url("halves.png") 1 fill / 1px }
    </style></head><body><div id="f"></div></body></html>"#;
    let mut doc = Document::from_html("art.html", html);
    doc.load_images_with(|_| Err("not here".into()));
    doc.update(viewport());
    let d = step(&mut doc, |d| d.set_image("halves.png", halves()));
    let images = doc
        .current()
        .unwrap()
        .display_list
        .cmds
        .iter()
        .filter(|c| matches!(c, Cmd::Image { .. }))
        .count();
    assert_eq!(
        (images, d == Damage::None),
        (6, false),
        "the 4 by 2 image cut 1 px in: corners, top and bottom"
    );
}

/// A border image's nine pieces meet without a seam: cut at fractions of a pixel, and turned so its cuts cross
/// pixels at an angle, every pixel inside it is its image's color, none of what's under it showing between pieces.
#[test]
fn border_image_pieces_meet_without_seams() {
    let blue = Arc::new(sprig_image::Image::from_rgba8(6, 6, [0, 0, 255, 255].repeat(36)).unwrap());
    for turn in [0.0f32, 13.0, 45.0] {
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; height: 48px }}
            #f {{ position: absolute; left: 6.3px; top: 7.6px; width: 23.3px; height: 17.7px;
                border-image: url("b.png") 2 fill / 2.45px 3.3px 2.7px 1.6px repeat round;
                transform: rotate({turn}deg) }}
            </style></head><body><div id="f"></div></body></html>"#
        );
        let mut doc = Document::from_html("art.html", &html);
        doc.load_images_with(|_| Err("not here".into()));
        doc.set_image("b.png", blue.clone());
        doc.update(viewport());
        let image = doc.render_on_white(&doc.current().unwrap().clone(), 1.0);
        // The box turns about its center: a pixel's center turned back, and taken in by one and a half pixels.
        let (cx, cy, hw, hh) = (6.3 + 23.3 / 2.0, 7.6 + 17.7 / 2.0, 23.3 / 2.0 - 1.5, 17.7 / 2.0 - 1.5);
        let (s, c) = turn.to_radians().sin_cos();
        let mut inside = 0;
        for y in 0..48u32 {
            for x in 0..48u32 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let (lx, ly) = (c * dx + s * dy, -s * dx + c * dy);
                if lx.abs() < hw && ly.abs() < hh {
                    inside += 1;
                    assert_eq!(image.pixel(x, y), [0, 0, 255, 255], "{turn} deg at {x}, {y}");
                }
            }
        }
        assert!(inside > 200, "{inside}");
    }
}
