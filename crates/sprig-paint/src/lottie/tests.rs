use super::*;

/// A one-second, 10 fps animation of a 100 by 100 composition.
fn anim(layers: &str) -> Animation {
    let text = format!(r##"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[{layers}]}}"##);
    Animation::parse(&text).unwrap()
}

fn paths(a: &Animation, f: f32) -> Vec<Cmd> {
    let mut out = Vec::new();
    a.draw(f, &IDENTITY, &mut out);
    out
}

#[test]
fn easing_follows_the_curve() {
    assert_eq!(ease((0.0, 0.0), (1.0, 1.0), 0.3), 0.3);
    // Ease in and out: slow at the ends, half way at the middle.
    let e = |p| ease((0.42, 0.0), (0.58, 1.0), p);
    assert!(e(0.1) < 0.05);
    assert!((e(0.5) - 0.5).abs() < 1e-4);
    assert!(e(0.9) > 0.95);
    // A curve that overshoots.
    assert!(ease((0.3, 0.0), (0.7, 1.5), 0.8) > 1.0);
}

#[test]
fn keyframes_interpolate_and_hold() {
    let mut w = Warnings::default();
    let v = json::parse(
        r#"{"a":1,"k":[{"t":0,"s":[0,10],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},
            {"t":10,"s":[100,20],"h":1},{"t":20,"s":[50,50]}]}"#,
    )
    .unwrap();
    let p = Prop::parse(&v, &mut w).unwrap();
    assert_eq!(p.get2(-5.0, [0.0; 2]), [0.0, 10.0]);
    assert_eq!(p.get2(5.0, [0.0; 2]), [50.0, 15.0]);
    assert_eq!(p.get2(15.0, [0.0; 2]), [100.0, 20.0]);
    assert_eq!(p.get2(25.0, [0.0; 2]), [50.0, 50.0]);
    // Older files give each key's end value.
    let v = json::parse(r#"{"a":1,"k":[{"t":0,"s":[0],"e":[10]},{"t":10}]}"#).unwrap();
    let p = Prop::parse(&v, &mut w).unwrap();
    assert_eq!(p.get(5.0, 0.0), 5.0);
    assert_eq!(p.get(50.0, 0.0), 10.0);
    // A motion path bends through its tangents.
    let v = json::parse(r#"{"a":1,"k":[{"t":0,"s":[0,0],"to":[0,50],"ti":[0,50]},{"t":10,"s":[100,0]}]}"#).unwrap();
    let p = Prop::parse(&v, &mut w).unwrap();
    let [x, y] = p.get2(5.0, [0.0; 2]);
    assert!((x - 50.0).abs() < 0.5 && y > 30.0, "{x} {y}");
}

#[test]
fn layers_draw_their_shapes_in_order() {
    let a = anim(
        r##"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{"p":{"a":0,"k":[50,50]},"a":{"a":0,"k":[0,0]}},
            "shapes":[{"ty":"gr","it":[
                {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[20,10]},"r":{"a":0,"k":0}},
                {"ty":"st","c":{"a":0,"k":[0,0,1,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":2},"lc":2,"lj":1},
                {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":50},"r":1},
                {"ty":"tr","p":{"a":0,"k":[0,0]},"a":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},
                 "r":{"a":0,"k":90},"o":{"a":0,"k":100}}]}]},
           {"ty":1,"ind":2,"ip":0,"op":5,"st":0,"ks":{},"sc":"#00ff00","sw":100,"sh":100}"##,
    );
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let cmds = paths(&a, 0.0);
    // The solid is the bottom layer; then the fill, under the stroke that comes before it.
    assert_eq!(cmds.len(), 3);
    let Cmd::Path { brush, .. } = &cmds[0] else { panic!() };
    assert_eq!(*brush, Brush::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)));
    let Cmd::Path {
        brush,
        transform,
        style,
        ..
    } = &cmds[1]
    else {
        panic!()
    };
    assert_eq!(*brush, Brush::Solid(Color::rgba(1.0, 0.0, 0.0, 0.5)));
    assert!(matches!(style, PathStyle::Fill(FillRule::NonZero)));
    // Turned a quarter, about the layer's position.
    let [x, y] = vector::apply(transform, [10.0, 0.0]);
    assert!((x - 50.0).abs() < 1e-4 && (y - 60.0).abs() < 1e-4, "{x} {y}");
    let Cmd::Path { style, .. } = &cmds[2] else { panic!() };
    assert!(matches!(style, PathStyle::Stroke(s) if s.width == 2.0 && s.cap == LineCap::Round));
    // Past the solid's out point, only the shapes.
    assert_eq!(paths(&a, 6.0).len(), 2);
}

#[test]
fn masks_clip_their_layers() {
    let square = r#"{"a":0,"k":{"c":true,"v":[[10,10],[30,10],[30,30],[10,30]],
        "i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}"#;
    let solid = |masks: &str| {
        format!(
            r##"{{"ty":1,"ind":1,"ip":0,"op":10,"st":0,"ks":{{}},"sc":"#ff0000","sw":100,"sh":100,
            "hasMask":true,"masksProperties":[{masks}]}}"##
        )
    };
    // One that adds: the square, and nothing else.
    let a = anim(&solid(&format!(
        r#"{{"mode":"a","pt":{square},"o":{{"a":0,"k":100}}}}"#
    )));
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let cmds = paths(&a, 0.0);
    assert_eq!(cmds.len(), 3);
    let Cmd::PushClipPath(c) = &cmds[0] else {
        panic!("{:?}", cmds[0])
    };
    assert_eq!(c.parts.len(), 1);
    assert!(c.parts[0].is_plain());
    assert!(matches!(cmds[1], Cmd::Path { .. }) && cmds[2] == Cmd::PopClip);
    // One that subtracts, at half opacity, starts from the whole frame.
    let a = anim(&solid(&format!(r#"{{"mode":"s","pt":{square},"o":{{"a":0,"k":50}}}}"#)));
    let Cmd::PushClipPath(c) = &paths(&a, 0.0)[0] else {
        panic!()
    };
    assert_eq!(c.parts.len(), 2);
    assert!(c.parts[0].is_plain(), "the frame");
    assert_eq!((c.parts[1].op, c.parts[1].alpha), (ClipOp::Subtract, 0.5));
    // An inverted one that adds marks the frame, at no coverage, for how far it reaches.
    let a = anim(&solid(&format!(r#"{{"mode":"a","inv":true,"pt":{square}}}"#)));
    let Cmd::PushClipPath(c) = &paths(&a, 0.0)[0] else {
        panic!()
    };
    assert_eq!(c.parts.len(), 2);
    assert_eq!(c.parts[0].alpha, 0.0);
    assert!(c.parts[1].inverted);
    // Its coverage: inside the frame but outside the square.
    let m = crate::cpu::clip_mask(c, [0, 0]);
    let at = |x: i32, y: i32| m.cov[((y - m.y) as usize) * m.w + (x - m.x) as usize];
    assert_eq!((at(20, 20), at(5, 5), at(50, 50)), (0.0, 1.0, 1.0));
    // Masks whose mode is none don't clip.
    let a = anim(&solid(&format!(r#"{{"mode":"n","pt":{square}}}"#)));
    assert_eq!(paths(&a, 0.0).len(), 1);
}

#[test]
fn track_mattes_mask_the_layer_below() {
    let a = anim(
        r##"{"ty":1,"ind":1,"td":1,"ip":0,"op":10,"st":0,"ks":{},"sc":"#ffffff","sw":50,"sh":50},
           {"ty":1,"ind":2,"tt":3,"ip":0,"op":10,"st":0,"ks":{},"sc":"#ff0000","sw":100,"sh":100},
           {"ty":1,"ind":3,"ip":0,"op":10,"st":0,"ks":{},"sc":"#00ff00","sw":100,"sh":100,"tt":2,"tp":1}"##,
    );
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let cmds = paths(&a, 0.0);
    let kinds: Vec<&str> = cmds
        .iter()
        .map(|c| match c {
            Cmd::PushMask {
                luminance: true,
                inverted: false,
            } => "luma",
            Cmd::PushMask {
                luminance: false,
                inverted: true,
            } => "alpha inverted",
            Cmd::MaskContent => "content",
            Cmd::PopMask => "pop",
            Cmd::Path { .. } => "path",
            _ => "other",
        })
        .collect();
    // Bottom first: the green solid, inverted by the white one it names; then the red one, by the white one
    // above it, which isn't drawn on its own.
    assert_eq!(
        kinds,
        [
            "alpha inverted",
            "path",
            "content",
            "path",
            "pop",
            "luma",
            "path",
            "content",
            "path",
            "pop"
        ]
    );
}

#[test]
fn parents_precomps_and_trims() {
    let text = r#"{"fr":10,"ip":0,"op":20,"w":100,"h":100,
        "assets":[{"id":"inner","layers":[
            {"ty":4,"ind":1,"ip":0,"op":100,"st":0,"ks":{},
             "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[10,10]}},
                       {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":1}},
                       {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[100]}]},
                        "o":{"a":0,"k":0},"m":1}]}]}],
        "layers":[
            {"ty":3,"ind":1,"ip":0,"op":20,"st":0,"ks":{"p":{"a":0,"k":[30,40]}}},
            {"ty":0,"ind":2,"parent":1,"refId":"inner","ip":0,"op":20,"st":5,"ks":{"p":{"a":0,"k":[5,0]}},
             "w":100,"h":100},
            {"ty":4,"ind":3,"ip":0,"op":20,"st":0,"ks":{},"hasMask":true,"shapes":[]}]}"#;
    let a = Animation::parse(text).unwrap();
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    // The precomp starts at frame 5, so its trim is empty before then.
    assert!(paths(&a, 4.0).is_empty());
    let cmds = paths(&a, 10.0);
    assert_eq!(cmds.len(), 1);
    let Cmd::Path { path, transform, .. } = &cmds[0] else {
        panic!()
    };
    // Its parent moves it, then its own position.
    assert_eq!([transform[4], transform[5]], [35.0, 40.0]);
    // Half the circle's length: from the top, clockwise round to the bottom.
    let mut lines = Polylines::default();
    vector::flatten(path, &IDENTITY, &IDENTITY, &mut lines);
    let len = polylines_length(&lines, 0..lines.len());
    assert!((len - std::f32::consts::PI * 5.0).abs() < 0.2, "{len}");
    let last = *lines.get(lines.len() - 1).0.last().unwrap();
    assert!(last[0].abs() < 0.01 && (last[1] - 5.0).abs() < 0.01, "{last:?}");
    assert!(paths(&a, 19.0).len() == 1);
}

/// Trims of shapes flattened before, by this animation or another, cut the same paths as fresh ones: a
/// spinning, trimmed arc drawn twice over with one scratch, frame by frame, against each frame drawn alone.
#[test]
fn trims_of_shapes_flattened_before_are_fresh() {
    let a = anim(
        r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,
            "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
            "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                      {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":1,"k":[{"t":0,"s":[10,10]},{"t":10,"s":[30,20]}]},
                       "r":{"a":0,"k":2}},
                      {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                      {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[60]}]},"e":{"a":0,"k":75},
                       "o":{"a":0,"k":0},"m":1}]}"#,
    );
    let mut scratch = Scratch::default();
    let mut trimmed = 0;
    for pass in 0..2 {
        for i in 0..40 {
            let f = i as f32 / 4.0;
            let s = 1.0 + pass as f32 * 3.0;
            let to_page = [s, 0.0, 0.0, s, 10.0 * pass as f32, 0.0];
            let mut again = Vec::new();
            a.draw_with(f, &to_page, &mut again, &mut scratch);
            let mut fresh = Vec::new();
            a.draw_with(f, &to_page, &mut fresh, &mut Scratch::default());
            assert_eq!(again, fresh, "pass {pass}, frame {f}");
            trimmed += fresh.iter().filter(|c| matches!(c, Cmd::Path { .. })).count();
        }
    }
    assert!(trimmed >= 80, "{trimmed}");
}

/// A frame that draws a path just as the last frame did keeps the last frame's path, so the lists holding
/// them compare it by identity; it still draws what the frame drawn alone does. A spinning arc whose trim
/// holds still: only its transform changes from frame to frame.
#[test]
fn unchanged_paths_are_last_frames() {
    let a = anim(
        r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,
            "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
            "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                      {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                      {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":4,"s":[30]},{"t":10,"s":[30]}]},
                       "e":{"a":0,"k":75},"o":{"a":0,"k":0},"m":1}]}"#,
    );
    let path_of = |cmds: &[Cmd]| {
        cmds.iter()
            .find_map(|c| match c {
                Cmd::Path { path, .. } => Some(Arc::clone(path)),
                _ => None,
            })
            .expect("a path")
    };
    let mut scratch = Scratch::default();
    let mut last: Option<(Vec<Cmd>, f32)> = None;
    let mut kept = 0;
    for i in 0..10 {
        let f = i as f32;
        let to_page = [1.0, 0.0, 0.0, 1.0, 5.0, 0.0];
        let mut again = Vec::new();
        a.draw_with(f, &to_page, &mut again, &mut scratch);
        let mut fresh = Vec::new();
        a.draw_with(f, &to_page, &mut fresh, &mut Scratch::default());
        assert_eq!(again, fresh, "frame {f}");
        if let Some((was, wf)) = &last {
            let (p, q) = (path_of(&again), path_of(was));
            // From frame 4 on, the trim holds: the same path, drawn again.
            assert_eq!(Arc::ptr_eq(&p, &q), *wf >= 4.0, "frame {f}");
            kept += usize::from(Arc::ptr_eq(&p, &q));
        }
        last = Some((again, f));
    }
    assert_eq!(kept, 5);
}

/// Copies of an animation, drawn at the same frame and size with one scratch, draw what each draws alone,
/// moved into place: masks, gradients and trims, at frames and sizes that come round again.
#[test]
fn copies_draw_as_alone() {
    let a = anim(
        r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"hasMask":true,
            "masksProperties":[{"mode":"s","inv":false,"o":{"a":0,"k":100},
              "pt":{"a":0,"k":{"c":true,"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]],"v":[[0,0],[60,0],[0,60]]}}}],
            "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
            "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                      {"ty":"gf","o":{"a":0,"k":100},"r":1,"t":1,"s":{"a":0,"k":[-20,0]},"e":{"a":0,"k":[20,0]},
                       "g":{"p":2,"k":{"a":0,"k":[0,1,0,0, 1,0,0,1]}}},
                      {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                      {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[60]}]},"e":{"a":0,"k":75},
                       "o":{"a":0,"k":0},"m":1}]}"#,
    );
    let b = Animation::parse(&format!(
        r##"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[{}]}}"##,
        r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},
            "shapes":[{"ty":"rc","p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[30,30]},"r":{"a":0,"k":0}},
                      {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100}}]}"#
    ))
    .unwrap();
    let mut scratch = Scratch::default();
    let mut drew = 0;
    for f in [0.0, 2.5, 2.5, 7.0, 0.0] {
        for copy in 0..6 {
            let s = if copy % 3 == 2 { 0.5 } else { 1.5 };
            let to_page = [s, 0.0, 0.0, s, 37.25 * copy as f32, -11.5 * copy as f32];
            for anim in [&a, &b] {
                let mut shared = Vec::new();
                anim.draw_with(f, &to_page, &mut shared, &mut scratch);
                let mut alone = Vec::new();
                anim.draw_with(f, &to_page, &mut alone, &mut Scratch::default());
                assert_eq!(shared, alone, "frame {f}, copy {copy}");
                drew += alone.len();
            }
        }
    }
    assert!(drew > 100, "{drew}");
    // The gradient moves with its shape: it's where it is when drawn at the origin, then moved.
    let mut at = |x: f32| {
        let mut out = Vec::new();
        a.draw_with(1.0, &[1.0, 0.0, 0.0, 1.0, x, 0.0], &mut out, &mut scratch);
        out.into_iter()
            .find_map(|c| match c {
                Cmd::Path {
                    brush: Brush::Gradient(g),
                    transform,
                    ..
                } => Some((g.to_unit_through(&transform).unwrap(), transform)),
                _ => None,
            })
            .unwrap()
    };
    let ((u0, t0), (u1, t1)) = (at(0.0), at(25.0));
    let p = [3.0, 4.0];
    let (q0, q1) = (vector::apply(&t0, p), vector::apply(&t1, p));
    assert!((q1[0] - q0[0] - 25.0).abs() < 1e-4);
    let (g0, g1) = (vector::apply(&u0, q0), vector::apply(&u1, q1));
    assert!(
        (g0[0] - g1[0]).abs() < 1e-5 && (g0[1] - g1[1]).abs() < 1e-5,
        "{g0:?} {g1:?}"
    );
}

#[test]
fn gradients_take_color_and_alpha_stops() {
    let a = anim(
        r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},"shapes":[
            {"ty":"rc","p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0}},
            {"ty":"gf","o":{"a":0,"k":100},"r":1,"t":1,"s":{"a":0,"k":[0,0]},"e":{"a":0,"k":[100,0]},
             "g":{"p":2,"k":{"a":0,"k":[0,1,0,0, 1,0,0,1, 0,1, 0.5,0]}}}]}"#,
    );
    let cmds = paths(&a, 0.0);
    let Cmd::Path {
        brush: Brush::Gradient(g),
        ..
    } = &cmds[0]
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(g.stops.len(), 3);
    assert_eq!(g.stops[1].offset, 0.5);
    assert_eq!(g.stops[1].color.a, 0.0);
    assert_eq!(g.stops[2].color.a, 0.0);
    assert!((g.t([25.0, 7.0]) - 0.25).abs() < 1e-5);
}

#[test]
fn frames_loop_or_hold() {
    let a = anim("");
    assert_eq!(a.duration(), 1.0);
    assert!((a.frame_at(0.25, true) - 2.5).abs() < 1e-5);
    assert!((a.frame_at(1.25, true) - 2.5).abs() < 1e-4);
    assert!(a.frame_at(3.0, false) < 10.0 && a.frame_at(3.0, false) > 9.99);
    assert!(Animation::parse("{}").is_err());
    assert!(Animation::parse("[").is_err());
}
