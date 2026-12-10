use super::*;

/// A keyframe animation's moves are drawn at the scale the page is, as a still transform's are.
#[test]
fn keyframe_moves_scale_with_the_page() {
    let page = |rule: &str| {
        format!(
            "<html><head><style>body {{ margin: 0; background: white }} @keyframes go {{ from {{ transform: \
             translate(40px, 10px) rotate(30deg) }} to {{ transform: translate(40px, 10px) rotate(30deg) }} }} \
             div {{ width: 20px; height: 10px; background: #36c; {rule} }}</style></head><body><div></div>\
             </body></html>"
        )
    };
    let draw = |rule: &str| {
        let mut doc = Document::from_html("moves.html", &page(rule));
        let viewport = Viewport {
            width: 120.0,
            height: 60.0,
            auto_height: false,
        };
        doc.set_time(0.3);
        doc.update(viewport);
        let frame = doc.current().unwrap().clone();
        doc.render_on_white(&frame, 2.0).pixels
    };
    let still = draw("transform: translate(40px, 10px) rotate(30deg)");
    assert!(
        draw("animation: go 1s linear infinite") == still,
        "an animation's moves at 2x"
    );
}

/// A registered effect draws from the custom properties its element has now, set live as any style is; the
/// CPU renderer that redraws only what changed draws each frame as a fresh render does; and one taken away
/// draws nothing.
#[test]
fn registered_effects_draw_from_custom_properties_set_live() {
    let html = r#"<html><head><style>body { margin: 0; background: black }
        #z { width: 40px; height: 20px; margin: 12px; effect: lightning }</style></head>
        <body><div id="z"></div></body></html>"#;
    let vp = Viewport {
        width: 100.0,
        height: 60.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("fx.html", html);
    let draw = |doc: &mut Document| {
        doc.update(vp);
        let frame = doc.current().unwrap().clone();
        doc.render_on_white(&frame, 1.0).pixels
    };
    let plain = draw(&mut doc);
    assert!(!doc.is_animating(), "no effect registered: nothing drawn");
    doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    let lit = draw(&mut doc);
    assert!(lit != plain, "the effect drew");
    assert!(doc.is_animating());
    let z = doc.element_by_id("z").unwrap();
    doc.set_attr(z, "style", Some("--lightning-brightness: 0"));
    assert!(draw(&mut doc) == plain, "a brightness of 0 draws nothing");
    doc.set_attr(z, "style", Some("--lightning-color: #f80; --lightning-strikes: 2"));
    let orange = draw(&mut doc);
    assert!(orange != plain && orange != lit, "drawn in its new inputs");
    let mut cpu = sprig_paint::cpu::Renderer::new();
    let mut last: Option<Vec<u8>> = None;
    for t in [0.0, 0.1, 0.25, 0.4] {
        doc.set_time(t);
        let damage = doc.update(vp);
        let frame = doc.current().unwrap().clone();
        let changed = match &damage {
            Damage::None => Some(&[][..]),
            Damage::Paint(ranges) => Some(ranges.as_slice()),
            _ => None,
        };
        let incremental = cpu
            .render(&frame.display_list, doc.engine_mut(), changed)
            .pixels
            .clone();
        assert!(
            incremental == doc.render_on_white(&frame, 1.0).pixels,
            "at {t}: as a fresh render"
        );
        assert!(last.as_ref() != Some(&incremental), "at {t}: a new frame");
        last = Some(incremental);
    }
    assert!(doc.unregister_effect("lightning"));
    assert!(draw(&mut doc) == plain, "taken away: nothing drawn");
    assert!(!doc.is_animating());
}

/// An effect's inputs transition as their params type them: a number eases from where it was, going back
/// partway takes as long as it took to get there, it ends drawing the value the style has, and one without a
/// transition (or set to the same) just changes. Mid-transition the CPU renderer that redraws only what
/// changed draws each frame as a fresh render does.
#[test]
fn effect_inputs_transition() {
    let html = r#"<html><head><style>body { margin: 0; background: black }
        div { width: 40px; height: 20px; margin: 12px; effect: lightning }
        #z { transition: --lightning-brightness 1s linear, --lightning-color 1s linear }
        #z.on { --lightning-brightness: 3; --lightning-color: #f00 }
        #a { transition: all 1s linear } #a.on { --lightning-reach: 20px }
        #n.on { --lightning-brightness: 3 }</style></head>
        <body><div id="z"></div><div id="a"></div><div id="n"></div></body></html>"#;
    let vp = Viewport {
        width: 100.0,
        height: 140.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("ramp.html", html);
    doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    let (z, a, n) = (
        doc.element_by_id("z").unwrap(),
        doc.element_by_id("a").unwrap(),
        doc.element_by_id("n").unwrap(),
    );
    doc.update(vp);
    let call = |doc: &Document, node: NodeId| {
        let list = &doc.current().unwrap().display_list;
        list.cmds
            .iter()
            .find_map(|c| match c {
                Cmd::Effect { node: m, call, .. } if *m == node => Some(call.clone()),
                _ => None,
            })
            .expect("drawn")
    };
    let brightness =
        |doc: &Document, node: NodeId, t: f64| call(doc, node).with_inputs_at(t, |i| i.number("brightness"));
    let start = brightness(&doc, z, 0.0);
    for node in [z, a, n] {
        doc.set_class(node, "on", true);
    }
    doc.update(vp);
    let props = |doc: &Document| {
        let ramps = doc.media.ramps.iter();
        ramps.map(|r| (r.node, r.property.to_string())).collect::<Vec<_>>()
    };
    // In order of element and property.
    let expected: Vec<(NodeId, String)> = vec![
        (z, "--lightning-brightness".into()),
        (z, "--lightning-color".into()),
        (a, "--lightning-reach".into()),
    ];
    assert_eq!(props(&doc), expected);
    assert!((brightness(&doc, z, 0.5) - (start + 3.0) / 2.0).abs() < 1e-4, "halfway");
    assert_eq!(brightness(&doc, n, 0.5), 3.0, "no transition: at once");
    let red = call(&doc, z).with_inputs_at(1.0, |i| i.color("color"));
    assert_eq!(red, sprig_style::values::Color::rgba(1.0, 0.0, 0.0, 1.0));
    let wide = call(&doc, a);
    assert!(wide.reach >= 20.0, "reach covers where it's headed: {}", wide.reach);
    assert!(doc.is_animating());
    // Mid-way frames change nothing but the time, and draw as fresh ones do.
    let mut cpu = sprig_paint::cpu::Renderer::new();
    for t in [0.2, 0.35, 0.5] {
        doc.set_time(t);
        let damage = doc.update(vp);
        assert!(matches!(damage, Damage::None), "at {t}: {damage:?}");
        let frame = doc.current().unwrap().clone();
        let incremental = cpu
            .render(&frame.display_list, doc.engine_mut(), Some(&[]))
            .pixels
            .clone();
        assert!(
            incremental == doc.render_on_white(&frame, 1.0).pixels,
            "at {t}: as a fresh render"
        );
    }
    // Back from halfway: from where it is, in half the time.
    doc.set_class(z, "on", false);
    doc.update(vp);
    let back = &doc.media.ramps[doc.media.ramp(z, "--lightning-brightness").unwrap()];
    assert!((back.ramp.duration - 0.5).abs() < 1e-4, "{}", back.ramp.duration);
    use sprig_fx::effect::Value;
    assert!(matches!(back.ramp.from, Value::Number(v) if (v - (start + 3.0) / 2.0).abs() < 1e-4));
    assert_eq!(back.to, Value::Number(start));
    // Over: the style's values, and nothing left running.
    doc.set_time(1.6);
    doc.update(vp);
    assert!(doc.media.ramps.is_empty(), "{:?}", doc.media.ramps);
    assert!(call(&doc, z).ramps().is_empty() && call(&doc, a).ramps().is_empty());
    assert_eq!(brightness(&doc, z, 1.6), start);
    assert_eq!(call(&doc, a).with_inputs_at(1.6, |i| i.number("reach")), 20.0);
}

/// A transition runs in the renderer, from the list's time: moving the clock paints nothing. Every step of
/// one (starting, turning back, fading out, ending) draws as a fresh frame does.
#[test]
fn transitions_run_from_the_lists_time() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px; color: #000000 }
        #a { width: 20px; height: 20px; background: #ff0000; transition: background-color 1s linear, opacity 1s linear, color 1s linear }
        #a.on { background: #0000ff; color: #ffffff }
        #a.gone { opacity: 0 }
        #b { width: 20px; height: 10px; border: 4px solid transparent; transition: border-color 2s 0.5s linear }
        #b.on { border-color: #00ff00 }
    </style></head><body><div id="a">x<span>y</span><i style="color: #00ff00">z</i></div><div id="b"></div></body></html>"#;
    let mut doc = Document::from_html("tr.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    let props = |doc: &Document| doc.transitions().iter().map(|t| t.property).collect::<Vec<_>>();
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    assert_eq!(props(&doc), [Animatable::Color, Animatable::BackgroundColor]);
    // The background's fill, and the runs of x and y (z sets its own color).
    let list = &doc.current().unwrap().display_list;
    assert_eq!(list.animated.len(), 3, "{:?}", list.animated);
    assert_eq!(pixel(&mut doc, 18, 18), [255, 0, 0, 255]);
    assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);
    let mid = pixel(&mut doc, 18, 18);
    assert!(
        mid[0].abs_diff(128) <= 1 && mid[2].abs_diff(128) <= 1 && mid[1] == 0,
        "{mid:?}"
    );
    // Turning back halfway takes as long as it took to get there.
    step(&mut doc, |d| _ = d.set_class(a, "on", false));
    let bg = &doc.transitions()[1];
    assert_eq!((bg.duration, bg.start), (0.5, 0.5));
    // Fading out keeps the box painted, in a layer, until the fade is over.
    step(&mut doc, |d| _ = d.set_class(a, "gone", true));
    step(&mut doc, |d| d.set_time(0.75));
    assert!(pixel(&mut doc, 18, 18)[1] > 0);
    step(&mut doc, |d| d.set_time(1.6));
    assert!(doc.transitions().is_empty() && !doc.is_animating());
    assert_eq!(pixel(&mut doc, 18, 18), [255, 255, 255, 255]);
    // A delayed border, from transparent, from 2.1s: drawn while it runs.
    step(&mut doc, |d| _ = d.set_class(b, "on", true));
    step(&mut doc, |d| d.set_time(2.0));
    assert_eq!(pixel(&mut doc, 1, 21), [255, 255, 255, 255]);
    step(&mut doc, |d| d.set_time(3.1));
    let half = pixel(&mut doc, 1, 21);
    assert!(half[1] > 255 - 140 && half[0] < 140, "{half:?}");
    step(&mut doc, |d| d.set_time(4.2));
    assert!(doc.transitions().is_empty());
    assert_eq!(pixel(&mut doc, 1, 21), [0, 255, 0, 255]);
    // A change without a transition of it stops one at once.
    step(&mut doc, |d| _ = d.set_class(a, "gone", false));
    step(&mut doc, |d| _ = d.set_class(b, "on", false));
    assert_eq!(props(&doc), [Animatable::Opacity, Animatable::BorderColor]);
    step(&mut doc, |d| _ = d.set_attr(b, "style", Some("transition: none")));
    assert_eq!(props(&doc), [Animatable::Opacity]);
}

/// A keyframe animation runs in the renderer, from the list's time: moving the clock paints nothing. It starts
/// when its name is set, keeps its start through restyles that still name it, ends without starting again,
/// holds where it was while paused, is drawn over a transition of its property, and stops when its name goes.
/// Every step draws as a fresh frame does.
/// With the event log on, each update reports where the page's animations got to since the last: each
/// animation once, however many properties it animates.
#[test]
fn animation_events_report_where_animations_got_to() {
    use crate::{AnimationEvent, AnimationEventKind::*, FocusFrom};
    let html = r#"<html><head><style>
        body { margin: 0 }
        @keyframes pulse { to { opacity: 0.5; background-color: #ff0000 } }
        @keyframes fade { to { opacity: 0 } }
        div { width: 20px; height: 20px; background: #0000ff }
        #a.on { animation: pulse 1s linear 0.5s 3 }
        #b.on { animation: fade 1s linear infinite }
        #c.on { animation: fade 1s linear -0.25s forwards }
        #d.on { animation: pulse 2s linear infinite }
        #d.other { animation: fade 2s linear infinite }
    </style></head><body><div id="a"></div><div id="b"></div><div id="c"></div><div id="d"></div>
    <input id="f"></body></html>"#;
    let mut doc = Document::from_html("events.html", html);
    let id = |doc: &Document, s| doc.element_by_id(s).unwrap();
    let (a, b, c, d) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "c"), id(&doc, "d"));
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let drain = |doc: &mut Document| {
        let out = doc.animation_events().iter();
        out.map(|e| (e.node, e.kind, e.elapsed)).collect::<Vec<_>>()
    };

    // #d plays from before the log is on: it's taken as it is, its start unreported, but its next
    // iteration is; then it's cancelled when its style names another animation in its place, and that
    // one when its style names none.
    step(&mut doc, |d_| _ = d_.set_class(d, "on", true));
    step(&mut doc, |d_| d_.set_time(0.5));
    doc.set_event_log(true);
    assert!(drain(&mut doc).is_empty());
    step(&mut doc, |d_| d_.set_time(2.25));
    assert_eq!(drain(&mut doc), [(d, Iteration, 2.0)]);
    step(&mut doc, |d_| _ = d_.set_class(d, "other", true));
    let out = doc.animation_events();
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out.contains(&AnimationEvent {
        node: d,
        name: "pulse".into(),
        kind: Cancel,
        elapsed: 2.25
    }));
    assert!(out.contains(&AnimationEvent {
        node: d,
        name: "fade".into(),
        kind: Start,
        elapsed: 0.0
    }));
    step(&mut doc, |d_| d_.set_time(3.0));
    step(&mut doc, |d_| {
        d_.set_class(d, "on", false);
        d_.set_class(d, "other", false);
    });
    assert_eq!(drain(&mut doc), [(d, Cancel, 0.75)]);

    // #a waits out its delay, then starts, and each iteration after the first is reported once.
    step(&mut doc, |d_| _ = d_.set_class(a, "on", true));
    assert!(drain(&mut doc).is_empty(), "in its delay");
    step(&mut doc, |d_| d_.set_time(3.6));
    assert_eq!(drain(&mut doc), [(a, Start, 0.0)]);
    step(&mut doc, |d_| d_.set_time(3.9));
    assert!(drain(&mut doc).is_empty());
    step(&mut doc, |d_| d_.set_time(4.6));
    assert_eq!(drain(&mut doc), [(a, Iteration, 1.0)]);
    step(&mut doc, |d_| d_.set_time(5.6));
    assert_eq!(drain(&mut doc), [(a, Iteration, 2.0)]);
    step(&mut doc, |d_| d_.set_time(7.0));
    assert_eq!(drain(&mut doc), [(a, End, 3.0)]);
    step(&mut doc, |d_| d_.set_time(8.0));
    assert!(drain(&mut doc).is_empty(), "ended once");

    // #c starts a quarter in, with a negative delay, and ends held where it ended, reported once.
    step(&mut doc, |d_| _ = d_.set_class(c, "on", true));
    assert_eq!(drain(&mut doc), [(c, Start, 0.25)]);
    step(&mut doc, |d_| d_.set_time(9.0));
    assert_eq!(drain(&mut doc), [(c, End, 1.0)]);
    step(&mut doc, |d_| d_.set_time(10.0));
    assert!(drain(&mut doc).is_empty(), "held, not ended again");

    // #b is cancelled when its style stops naming it.
    step(&mut doc, |d_| _ = d_.set_class(b, "on", true));
    assert_eq!(drain(&mut doc), [(b, Start, 0.0)]);
    step(&mut doc, |d_| d_.set_time(10.5));
    step(&mut doc, |d_| _ = d_.set_class(b, "on", false));
    assert_eq!(drain(&mut doc), [(b, Cancel, 0.5)]);

    // The caret's blink is the user agent's, and reports nothing.
    let f = id(&doc, "f");
    step(&mut doc, |d_| _ = d_.focus(User::FIRST, Some(f), FocusFrom::Keyboard));
    step(&mut doc, |d_| d_.set_time(12.0));
    step(&mut doc, |d_| d_.set_time(14.3));
    assert!(drain(&mut doc).is_empty());

    // Off, nothing is kept.
    doc.set_event_log(false);
    step(&mut doc, |d_| d_.set_time(20.0));
    assert!(drain(&mut doc).is_empty());
}

#[test]
fn keyframe_animations_run_from_the_lists_time() {
    let html = r#"<html><head><style>
        body { margin: 0 }
        @keyframes glow { from { background-color: #000000 } 50% { background-color: #ff0000 } to { background-color: #000000 } }
        @keyframes fade { to { opacity: 0 } }
        #a { width: 20px; height: 20px; background: #0000ff; transition: background-color 1s linear }
        #a.on { animation: glow 1s linear }
        #a.held { animation-play-state: paused }
        #a.tint { color: #00ff00 }
        #b { width: 20px; height: 20px; background: #00ff00; animation: fade 2s linear infinite alternate }
    </style></head><body><div id="a"></div><div id="b"></div></body></html>"#;
    let mut doc = Document::from_html("kf.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    let of = |doc: &Document, n| {
        doc.transitions()
            .iter()
            .filter(|t| t.node == n)
            .cloned()
            .collect::<Vec<_>>()
    };
    // #b fades back and forth forever, from the first update.
    let fade = of(&doc, b);
    assert_eq!(fade.len(), 1);
    assert_eq!((fade[0].property, fade[0].start), (Animatable::Opacity, 0.0));
    assert_eq!(step(&mut doc, |d| d.set_time(1.0)), Damage::None);
    let half = pixel(&mut doc, 10, 30);
    assert!(half[0].abs_diff(128) <= 1 && half[1] == 255, "{half:?}");
    assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);
    assert_eq!(pixel(&mut doc, 10, 30), half, "on its way back");
    // #a's starts when it's named, at 3s, and is drawn from the list's time.
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    let glow = of(&doc, a);
    assert_eq!(glow.len(), 1, "{glow:?}");
    assert!(glow[0].animation.is_some() && glow[0].start == 3.0);
    assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 0, 255]);
    assert_eq!(step(&mut doc, |d| d.set_time(3.5)), Damage::None);
    assert_eq!(pixel(&mut doc, 10, 10), [255, 0, 0, 255]);
    // A restyle that still names it keeps its start.
    step(&mut doc, |d| _ = d.set_class(a, "tint", true));
    assert_eq!(of(&doc, a)[0].start, 3.0);
    // Over, its element's own value is drawn, and it doesn't start again on a restyle.
    assert!(matches!(step(&mut doc, |d| d.set_time(4.2)), Damage::Paint(_)));
    assert!(of(&doc, a).is_empty());
    assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 255, 255]);
    step(&mut doc, |d| _ = d.set_class(a, "tint", false));
    assert!(of(&doc, a).is_empty(), "it played to its end");
    // Named again, it starts again; paused, it holds where it was.
    step(&mut doc, |d| _ = d.set_class(a, "on", false));
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    assert_eq!(of(&doc, a)[0].start, 4.2);
    step(&mut doc, |d| d.set_time(4.45));
    step(&mut doc, |d| _ = d.set_class(a, "held", true));
    let held = pixel(&mut doc, 10, 10);
    assert!(held[0].abs_diff(128) <= 1, "{held:?}");
    step(&mut doc, |d| d.set_time(6.0));
    assert_eq!(pixel(&mut doc, 10, 10), held);
    // Going on from where it was held.
    step(&mut doc, |d| _ = d.set_class(a, "held", false));
    assert!((of(&doc, a)[0].start - 5.75).abs() < 1e-6, "{:?}", of(&doc, a));
    step(&mut doc, |d| d.set_time(6.25));
    assert_eq!(pixel(&mut doc, 10, 10), [255, 0, 0, 255]);
    // Its name gone, the transition it was drawn over doesn't start (the value didn't change), and it stops.
    step(&mut doc, |d| _ = d.set_class(a, "on", false));
    assert!(of(&doc, a).is_empty());
    assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 255, 255]);
    assert!(doc.is_animating(), "#b goes on");
}

/// A transform's transition runs in the renderer too, tied to the box's transform command and turning about
/// its origin: moving the clock paints nothing. One with a clip path inside isn't tied, and is painted again
/// as the clock moves. Every step draws as a fresh frame does.
#[test]
fn transform_transitions_run_from_the_lists_time() {
    let html = r#"<html><head><style>
        body { margin: 0; background: #fff }
        div { width: 20px; height: 20px; position: absolute; left: 0 }
        #a { top: 0; background: #ff0000; transition: transform 1s linear }
        #a.on { transform: translateX(40px) }
        #b { top: 40px; left: 40px; width: 40px; height: 10px; background: #0000ff; transform: rotate(0deg); transition: transform 1s linear }
        #b.on { transform: rotate(90deg) }
        #c { top: 80px; transition: transform 1s linear }
        #c.on { transform: translateX(40px) }
        #c i { display: block; width: 20px; height: 20px; background: #00ff00; clip-path: polygon(0 0, 100% 0, 0 100%) }
    </style></head><body><div id="a"></div><div id="b"></div><div id="c"><i></i></div></body></html>"#;
    let mut doc = Document::from_html("move.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let [a, b, c] = ["a", "b", "c"].map(|id| doc.element_by_id(id).unwrap());
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    let (white, red, blue, green) = ([255; 4], [255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]);
    let tied = |doc: &Document| {
        let list = &doc.current().unwrap().display_list;
        list.animated
            .iter()
            .filter(|&&(cmd, _)| matches!(list.cmds[cmd as usize], Cmd::PushTransform(_)))
            .count()
    };
    // From none, through a transform the box is drawn through while it moves.
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    assert_eq!(doc.transitions().len(), 1);
    assert_eq!(tied(&doc), 1);
    assert_eq!(pixel(&mut doc, 10, 10), red);
    assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);
    assert_eq!((pixel(&mut doc, 10, 10), pixel(&mut doc, 30, 10)), (white, red));
    // Turning about its center: halfway, the bar is on a diagonal (as the first ends, painted again).
    step(&mut doc, |d| _ = d.set_class(b, "on", true));
    assert_eq!(tied(&doc), 2);
    step(&mut doc, |d| d.set_time(1.0));
    assert_eq!(tied(&doc), 1);
    assert_eq!((pixel(&mut doc, 60, 45), pixel(&mut doc, 44, 45)), (blue, white));
    assert_eq!((pixel(&mut doc, 52, 37), pixel(&mut doc, 68, 53)), (blue, blue));
    step(&mut doc, |d| d.set_time(1.6));
    assert_eq!((pixel(&mut doc, 60, 60), pixel(&mut doc, 44, 45)), (blue, white));
    // Back, from where it ended, to none.
    step(&mut doc, |d| _ = d.set_class(a, "on", false));
    step(&mut doc, |d| d.set_time(2.1));
    assert_eq!(pixel(&mut doc, 30, 10), red);
    step(&mut doc, |d| d.set_time(2.7));
    assert!(doc.transitions().is_empty() && !doc.is_animating());
    assert_eq!((pixel(&mut doc, 10, 10), pixel(&mut doc, 50, 10)), (red, white));
    // A clip path inside: painted again each time, at the transition's value then.
    step(&mut doc, |d| _ = d.set_class(c, "on", true));
    assert_eq!(tied(&doc), 0);
    assert!(matches!(step(&mut doc, |d| d.set_time(3.2)), Damage::Paint(_)));
    let c_at = |doc: &mut Document| [(10, 90), (24, 84), (36, 96), (44, 84)].map(|(x, y)| pixel(doc, x, y));
    assert_eq!(c_at(&mut doc), [white, green, white, white]);
    step(&mut doc, |d| d.set_time(4.0));
    assert!(doc.transitions().is_empty());
    assert_eq!(c_at(&mut doc), [white, white, white, green]);
}

/// A transform's keyframes run in the renderer as a transition's do, tied to the box's transform command:
/// moving the clock paints nothing. Percentages are of the box, worked out again when it changes size; a
/// turn goes all the way round. Every step draws as a fresh frame does.
#[test]
fn transform_keyframes_run_from_the_lists_time() {
    let html = r#"<html><head><style>
        body { margin: 0; height: 100px; background: #fff }
        @keyframes slide { from { transform: translateX(0) } to { transform: translateX(100%) } }
        @keyframes spin { to { transform: rotate(360deg) } }
        div { position: absolute; left: 0 }
        #a { top: 0; width: 20px; height: 20px; background: #ff0000; animation: slide 2s linear infinite }
        #a.wide { width: 40px }
        #b { top: 40px; left: 40px; width: 40px; height: 10px; background: #0000ff; animation: spin 4s linear infinite }
    </style></head><body><div id="a"></div><div id="b"></div></body></html>"#;
    let mut doc = Document::from_html("spin.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let a = doc.element_by_id("a").unwrap();
    let pixel = |doc: &mut Document, x, y| {
        let frame = doc.frame(viewport());
        doc.render_on_white(&frame, 1.0).pixel(x, y)
    };
    let (white, red, blue) = ([255; 4], [255, 0, 0, 255], [0, 0, 255, 255]);
    let tied = |doc: &Document| {
        let list = &doc.current().unwrap().display_list;
        list.animated
            .iter()
            .filter(|&&(cmd, _)| matches!(list.cmds[cmd as usize], Cmd::PushTransform(_)))
            .count()
    };
    assert_eq!(doc.transitions().len(), 2);
    assert_eq!(tied(&doc), 2);
    assert_eq!((pixel(&mut doc, 5, 10), pixel(&mut doc, 44, 45)), (red, blue));
    // Halfway, #a is half its width along; a quarter round, #b stands on end about its center.
    assert_eq!(step(&mut doc, |d| d.set_time(1.0)), Damage::None);
    assert_eq!((pixel(&mut doc, 5, 10), pixel(&mut doc, 25, 10)), (white, red));
    assert_eq!((pixel(&mut doc, 60, 30), pixel(&mut doc, 44, 45)), (blue, white));
    // Wider, #a's 100% is its new width, from the same start.
    step(&mut doc, |d| _ = d.set_class(a, "wide", true));
    assert_eq!((pixel(&mut doc, 15, 10), pixel(&mut doc, 55, 10)), (white, red));
    // Half round, #b lies flat again: the turn goes the long way, as written.
    assert_eq!(step(&mut doc, |d| d.set_time(2.0)), Damage::None);
    assert_eq!((pixel(&mut doc, 44, 45), pixel(&mut doc, 60, 30)), (blue, white));
    assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);
    assert_eq!((pixel(&mut doc, 60, 60), pixel(&mut doc, 44, 45)), (blue, white));
}

/// Among many boxes turning in the renderer, the one with a clip path inside is painted again as the clock
/// moves, and only it: each track is told tied or not by the painted commands, whatever its place.
#[test]
fn a_pinned_turn_among_tied_ones_is_painted_again() {
    let tiles = "<i></i>".repeat(40);
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; background: #fff }}
        @keyframes spin {{ to {{ transform: rotate(360deg) }} }}
        i {{ display: block; width: 10px; height: 10px; background: #00f; animation: spin 2s linear infinite }}
        #c {{ width: 20px; height: 20px; animation: spin 2s linear infinite }}
        #c b {{ display: block; width: 20px; height: 20px; background: #0f0; clip-path: polygon(0 0, 100% 0, 0 100%) }}
    </style></head><body>{tiles}<div id="c"><b></b></div>{tiles}</body></html>"#
    );
    let mut doc = Document::from_html("tiles.html", &html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let list = &doc.current().unwrap().display_list;
    let tied = list
        .animated
        .iter()
        .filter(|&&(cmd, _)| matches!(list.cmds[cmd as usize], Cmd::PushTransform(_)))
        .count();
    assert_eq!(tied, 80);
    let c = doc.element_by_id("c").unwrap();
    for t in [0.25, 0.5, 1.3] {
        let damage = step(&mut doc, |d| {
            d.set_time(t);
            assert_eq!(d.translated, [c], "at {t}");
        });
        assert!(matches!(damage, Damage::Paint(_)), "at {t}: {damage:?}");
    }
}

/// Elements with several animations each, named out of order, report each animation's iterations once, and one
/// that starts in the middle of them is reported where it goes.
#[test]
fn animations_of_many_elements_report_each_one() {
    use crate::AnimationEventKind::*;
    let tiles = r#"<i></i><i class="two"></i>"#.repeat(20);
    let html = format!(
        r#"<html><head><style>
        @keyframes zoom {{ to {{ transform: scale(2) }} }}
        @keyframes fade {{ to {{ opacity: 0 }} }}
        @keyframes hue {{ to {{ background-color: #f00 }} }}
        i {{ display: block; width: 10px; height: 10px; background: #00f; animation: zoom 1s linear infinite }}
        i.two {{ animation: zoom 1s linear infinite, fade 1s linear infinite, hue 1s linear infinite }}
        i.late {{ animation: zoom 1s linear infinite, hue 0.5s linear infinite }}
    </style></head><body>{tiles}</body></html>"#
    );
    let mut doc = Document::from_html("many.html", &html);
    doc.set_event_log(true);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let count = |doc: &Document, kind| doc.animation_events().iter().filter(|e| e.kind == kind).count();
    assert_eq!(count(&doc, Start), 80);
    step(&mut doc, |d| d.set_time(1.25));
    assert_eq!((count(&doc, Iteration), doc.animation_events().len()), (80, 80));
    // The fifth tile takes an animation it didn't have, keeps one, and lets go of none.
    let tile = doc
        .tree()
        .descendants(doc.tree().root())
        .filter(|&n| doc.tree().element(n).is_some() && doc.selector(n).starts_with('i'))
        .nth(4)
        .unwrap();
    step(&mut doc, |d| _ = d.set_class(tile, "late", true));
    assert_eq!(
        (count(&doc, Start), count(&doc, Cancel)),
        (1, 0),
        "{:?}",
        doc.animation_events()
    );
    step(&mut doc, |d| d.set_time(2.25));
    assert_eq!(count(&doc, Iteration), 81);
}
