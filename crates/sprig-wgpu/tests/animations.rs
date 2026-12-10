//! What the GPU draws along transitions, keyframe animations, animated masks and registered effects matches the
//! CPU reference at each point along them.
//!
//! Without a GPU (or a software rasterizer such as lavapipe or WARP) the tests say so and pass.

use std::path::Path;

use sprig_document::{Damage, Document, Viewport};

mod common;
use common::*;

/// Transitions the GPU draws from the time alone (a clock that moved uploads four bytes) match the CPU's at
/// each point along them: colors, a border's sides, text inheriting a color, and a fading layer, on curves and in
/// steps, before a delay is up, turned back halfway, and at their ends.
#[test]
fn transitions_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; background: white; font-size: 16px }
        #d { width: 60px; height: 30px; margin: 4px; background: #36c; border: 4px solid #123;
             color: #222; transition: background-color 1s, border-color 1s ease-in 0.25s, color 1s steps(4) }
        #d.on { background: #c63; border-color: #c00 #0c0 #00c #cc0; color: #e33 }
        #f { width: 40px; height: 20px; background: #393; opacity: 0.2; transition: opacity 0.5s linear }
        #f.on { opacity: 1 }</style></head>
        <body><div id="d"><span>Ab</span></div><div id="f"></div></body></html>"#;
    let mut doc = Document::from_html("transitions.html", html);
    let viewport = Viewport {
        width: 120.0,
        height: 90.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let scale = 1.5;
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let (d, f) = (doc.element_by_id("d").unwrap(), doc.element_by_id("f").unwrap());
    // At each time, maybe the classes turned on or off first.
    let steps: [(f64, Option<bool>); 9] = [
        (0.0, Some(true)),
        (0.2, None),
        (0.4, None),
        (0.5, Some(false)),
        (0.7, None),
        (0.9, None),
        (1.3, None),
        (1.8, None),
        (2.5, None),
    ];
    let (mut clock_only, mut last): (usize, Option<Vec<u8>>) = (0, None);
    for (time, turn) in steps {
        doc.set_time(time);
        if let Some(on) = turn {
            doc.set_class(d, "on", on);
            doc.set_class(f, "on", on);
        }
        let name = format!("transition-{time}");
        match doc.update(viewport) {
            Damage::None => {
                gpu.renderer.set_time(doc.current().unwrap().display_list.time);
                clock_only += 1;
            }
            Damage::Paint(ranges) => {
                let frame = doc.current().unwrap();
                list.patch_scaled(&frame.display_list, &ranges, scale);
                gpu.renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
            }
            Damage::Full | Damage::Splice(_) => {
                list = doc.current().unwrap().display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
            }
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&name, &cpu, &gpu_image, scale);
        // Each point along them draws something else (the last three, after they're over, the same).
        if time < 1.5 {
            assert!(last.as_ref() != Some(&gpu_image.pixels), "{name}: moved");
        }
        last = Some(gpu_image.pixels);
    }
    assert!(clock_only >= 4, "{clock_only} frames drawn from the clock alone");
    assert!(!doc.is_animating(), "all over by the end");
}

/// Keyframe animations the GPU draws from the time alone match the CPU's along them: several stops on a curve,
/// steps going back and forth forever, a border's sides, a fade held before its delay and after its end, and one
/// paused partway.
#[test]
fn keyframe_animations_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; background: white; font-size: 16px }
        @keyframes shift { 0% { background-color: #36c } 30% { background-color: #c63 } 70% { background-color: #3c6 } }
        @keyframes blink { 50% { color: transparent } }
        @keyframes sides { to { border-color: #c00 #0c0 #00c #cc0 } }
        @keyframes fade { from { opacity: 0.1 } to { opacity: 0.9 } }
        #d { width: 60px; height: 30px; margin: 4px; background: #222; border: 4px solid #123; color: #222;
             animation: shift 1s ease-in-out infinite, blink 0.5s steps(2, jump-none) infinite alternate,
                        sides 0.8s linear 0.2s 2 alternate-reverse both }
        #f { width: 40px; height: 20px; background: #393; opacity: 0.5; animation: fade 0.6s linear 0.3s both }
        #p { width: 40px; height: 20px; background: #933; animation: shift 1s linear -0.5s paused }</style></head>
        <body><div id="d"><span>Ab</span></div><div id="f"></div><div id="p"></div></body></html>"#;
    let mut doc = Document::from_html("keyframes.html", html);
    let viewport = Viewport {
        width: 120.0,
        height: 110.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let scale = 1.5;
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let (mut clock_only, mut last): (usize, Option<Vec<u8>>) = (0, None);
    for time in [0.1, 0.25, 0.45, 0.7, 0.95, 1.2, 1.6, 2.05, 3.3] {
        doc.set_time(time);
        let name = format!("keyframes-{time}");
        match doc.update(viewport) {
            Damage::None => {
                gpu.renderer.set_time(doc.current().unwrap().display_list.time);
                clock_only += 1;
            }
            Damage::Paint(ranges) => {
                let frame = doc.current().unwrap();
                list.patch_scaled(&frame.display_list, &ranges, scale);
                gpu.renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
            }
            Damage::Full | Damage::Splice(_) => {
                list = doc.current().unwrap().display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
            }
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&name, &cpu, &gpu_image, scale);
        assert!(last.as_ref() != Some(&gpu_image.pixels), "{name}: moved");
        last = Some(gpu_image.pixels);
    }
    assert!(clock_only >= 7, "{clock_only} frames drawn from the clock alone");
    assert!(doc.is_animating(), "the ones that repeat forever still run");
}

/// Transform transitions, worked out on the CPU at each time and uploaded as the transform records they change
/// (nothing else), match the CPU reference along them: a rounded box turning and growing about its origin, with a
/// fading, turned child inside, and one only moving, with text; started, turned back halfway, and over.
#[test]
fn transform_transitions_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; background: white; font-size: 16px }
        #t { width: 50px; height: 30px; margin: 12px; background: #36c; border-radius: 8px; overflow: hidden;
             transition: transform 1s }
        #t.on { transform: rotate(30deg) scale(1.4) }
        #t i { display: block; width: 30px; height: 20px; background: #c63; opacity: 0.6; transform: rotate(10deg) }
        #m { width: 40px; height: 20px; background: #393; color: #fff; transition: transform 0.5s linear }
        #m.on { transform: translate(30px, 5px) }</style></head>
        <body><div id="t"><i>A</i></div><div id="m">Ab</div></body></html>"#;
    let mut doc = Document::from_html("transforms.html", html);
    let viewport = Viewport {
        width: 120.0,
        height: 100.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let scale = 1.5;
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let (t, m) = (doc.element_by_id("t").unwrap(), doc.element_by_id("m").unwrap());
    let steps: [(f64, Option<bool>); 8] = [
        (0.0, Some(true)),
        (0.2, None),
        (0.4, None),
        (0.5, Some(false)),
        (0.6, None),
        (0.8, None),
        (1.2, None),
        (2.0, None),
    ];
    let (mut clock_only, mut last): (usize, Option<Vec<u8>>) = (0, None);
    for (time, turn) in steps {
        doc.set_time(time);
        if let Some(on) = turn {
            doc.set_class(t, "on", on);
            doc.set_class(m, "on", on);
        }
        let name = format!("transform-{time}");
        match doc.update(viewport) {
            Damage::None => {
                gpu.renderer.set_time(doc.current().unwrap().display_list.time);
                // The time, and the records of the transforms that moved: the boxes' and the child's.
                let bytes = gpu.renderer.uploaded();
                assert!((4..=4 + 3 * 64).contains(&bytes), "{name}: {bytes} bytes uploaded");
                clock_only += 1;
            }
            Damage::Paint(ranges) => {
                let frame = doc.current().unwrap();
                list.patch_scaled(&frame.display_list, &ranges, scale);
                gpu.renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
            }
            Damage::Full | Damage::Splice(_) => {
                list = doc.current().unwrap().display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
            }
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&name, &cpu, &gpu_image, scale);
        if time > 0.0 && time < 1.0 {
            assert!(last.as_ref() != Some(&gpu_image.pixels), "{name}: moved");
        }
        last = Some(gpu_image.pixels);
    }
    assert!(clock_only >= 3, "{clock_only} frames drawn from the clock alone");
    assert!(!doc.is_animating(), "all over by the end");
}

/// Lottie layer masks (adding, subtracting at an animated opacity, inverted, differences), drawn whole at several
/// moments, then ticked with GPU patches that rewrite the mask clips in place.
#[test]
fn lottie_masks_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/clips.html");
    let mut doc = Document::open(&page).unwrap();
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let viewport = Viewport {
        width: 1000.0,
        height: 750.0,
        auto_height: true,
    };
    for (i, t) in [0.4, 1.1, 2.5].into_iter().enumerate() {
        doc.set_time(t);
        compare(&format!("masks{i}"), &mut doc, &mut gpu, viewport, 1.0);
    }
    let scale = 1.5;
    doc.set_time(0.0);
    doc.update(viewport);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    for (i, t) in [0.2, 0.7, 1.3, 1.9, 2.6].into_iter().enumerate() {
        doc.set_time(t);
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("tick {i}: expected a paint-only update")
        };
        let frame = doc.current().unwrap();
        list.patch_scaled(&frame.display_list, &ranges, scale);
        assert!(
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
            "tick {i}: patched"
        );
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&format!("masks-tick{i}"), &cpu, &gpu_image, scale);
    }
}

/// An animation's masks, new every frame, fill the atlas's path shelves until a patch can't place one: then
/// they're let go of without the glyphs and the page's own paths, and what's drawn still matches, frame after
/// frame, both sides of it.
#[test]
fn animated_masks_that_fill_the_atlas_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r##"<html><head><style>body { margin: 0; font-size: 14px; background: white }</style></head><body>
        <p>Words drawn before the animation, kept when its masks go.</p>
        <svg width="24" height="24"><path d="M2 2H22L12 22Z" fill="#c63"/></svg>
        <svg width="300" height="300"><path id="m" d="M0 0H300L150 300Z" fill="#36c"/>
            <defs><clipPath id="k"><path id="k1" d="M0 0H150V150Z"/><path id="k2" d="M300 300H150V150Z"/></clipPath>
            </defs><rect width="300" height="300" fill="#3a3" fill-opacity="0.5" clip-path="url(#k)"/></svg>
    </body></html>"##;
    let mut doc = Document::from_html("atlas-fill.html", html);
    let viewport = Viewport {
        width: 320.0,
        height: 400.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.clone();
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let (m, k1, k2) = (
        doc.element_by_id("m").unwrap(),
        doc.element_by_id("k1").unwrap(),
        doc.element_by_id("k2").unwrap(),
    );
    let mut rebuilt = 0;
    for step in 1..=60 {
        let x = 4 * step;
        _ = doc.set_attr(m, "d", Some(&format!("M0 0H300L{x} 300Z")));
        _ = doc.set_attr(k1, "d", Some(&format!("M0 0H{}V150Z", 150 + x / 2)));
        _ = doc.set_attr(k2, "d", Some(&format!("M300 300H{}V150Z", 150 - x / 2)));
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("step {step}: expected a paint-only update")
        };
        list.patch_scaled(&doc.current().unwrap().display_list, &ranges, 1.0);
        if !gpu
            .renderer
            .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut())
        {
            rebuilt += 1;
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, 1.0);
        check(&format!("atlas-fill-{step}"), &cpu, &gpu_image, 1.0);
    }
    assert!(rebuilt > 0, "the masks never filled the atlas");
}

/// A registered effect the GPU draws matches the CPU's, frame after frame from the clock alone, through a
/// parameter changed live, a box that moved, an opacity around it and rounded corners.
#[test]
fn effects_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; background: #102 }
        .zap { width: 60px; height: 30px; margin: 18px; background: #224; effect: lightning;
               --lightning-color: #8cf; --lightning-reach: 8px }
        .zap.hot { --lightning-color: #fc6; --lightning-strikes: 3 }
        #r { border-radius: 12px }
        #o { opacity: 0.5 }
        #m.moved { margin-left: 40px }
        #r { transition: --lightning-reach 0.4s ease-out, --lightning-color 0.4s linear }
        #r.wide { --lightning-reach: 16px; --lightning-color: #f6a }</style></head>
        <body><div class="zap" id="z"></div><div class="zap" id="r"></div>
        <div id="o"><div class="zap"></div></div><div class="zap" id="m"></div></body></html>"#;
    let mut doc = Document::from_html("effects.html", html);
    doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    let viewport = Viewport {
        width: 160.0,
        height: 300.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    assert!(doc.is_animating(), "an effect draws a new frame each time");
    let scale = 1.5;
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let (z, m) = (doc.element_by_id("z").unwrap(), doc.element_by_id("m").unwrap());
    let r = doc.element_by_id("r").unwrap();
    type Step = (f64, Option<Box<dyn Fn(&mut Document)>>);
    let steps: Vec<Step> = vec![
        (0.0, None),
        (0.1, None),
        (0.25, Some(Box::new(move |d| _ = d.set_class(z, "hot", true)))),
        (0.4, None),
        (0.5, Some(Box::new(move |d| _ = d.set_class(m, "moved", true)))),
        (0.7, None),
        (0.8, Some(Box::new(move |d| _ = d.set_class(r, "wide", true)))),
        (0.95, None),
        (1.1, None),
        (1.4, None),
    ];
    let (mut clock_only, mut last): (usize, Option<Vec<u8>>) = (0, None);
    for (time, change) in steps {
        doc.set_time(time);
        if let Some(change) = change {
            change(&mut doc);
        }
        match doc.update(viewport) {
            Damage::None => {
                gpu.renderer.set_time(doc.current().unwrap().display_list.time);
                clock_only += 1;
            }
            Damage::Paint(ranges) => {
                let frame = doc.current().unwrap();
                list.patch_scaled(&frame.display_list, &ranges, scale);
                gpu.renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
            }
            Damage::Full | Damage::Splice(_) => {
                list = doc.current().unwrap().display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
            }
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&format!("effects-{time}"), &cpu, &gpu_image, scale);
        assert!(last.as_ref() != Some(&gpu_image.pixels), "{time}: a new frame");
        last = Some(gpu_image.pixels);
    }
    assert!(clock_only >= 3, "{clock_only} frames drawn from the clock alone");
}
