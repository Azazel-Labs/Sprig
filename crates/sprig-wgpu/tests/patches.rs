//! Incremental frames (patched instances, recolors, scrolls, splices, resizes, a renderer on another thread)
//! draw what the CPU reference draws, and what drawing the whole list again would.
//!
//! Without a GPU (or a software rasterizer such as lavapipe or WARP) the tests say so and pass.

use sprig_document::{Damage, Document, Image, User, Viewport};
use sprig_wgpu::{Renderer, wgpu};

mod common;
use common::*;

/// Patching instances after a paint-only update draws what drawing the whole list again would.
#[test]
fn patched_frames_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let html = r##"<html><head><style>
        body { margin: 0; font-size: 14px; background: white }
        .card { margin: 8px; padding: 12px; background: #eee; border: 2px solid #ccc; border-radius: 6px;
                box-shadow: 0 2px 6px rgba(0,0,0,0.25) }
        .card:hover { background: linear-gradient(90deg, #ddf, #fdd); border-color: #88f;
                      box-shadow: 0 4px 12px rgba(0,0,40,0.35) }
        .fade { opacity: 0.8 }
        .fade:hover { opacity: 0.4; box-shadow: 0 2px 6px rgba(0,0,0,0.25) }
        .dark .title { color: #a0a }
        .grow { padding: 20px }
        .row { display: flex; gap: 4px; font-size: 10px }
        .dim .row span { color: #448 }
        .icon { width: 30px; color: #262 }
        .icon:hover { color: #c22 }
        .tilt { margin: 8px; padding: 6px; background: #cdf; border-radius: 4px; transform: rotate(3deg) }
        .tilt:hover { transform: rotate(-8deg) scale(1.2); background: #fdc }
        .clip { width: 60px; height: 20px; margin: 4px; overflow: hidden; white-space: nowrap; background: #ffd }
    </style></head><body id="page">
        <div class="tilt" id="t">Tilted <b>text</b></div>
        <div class="clip" id="c">Cut off</div>
        <svg class="icon" id="i" viewBox="0 0 24 24"><path id="ip" d="M4 4L20 12L4 20Z" fill="currentColor"/>
            <circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.5"/>
            <defs><radialGradient id="ig"><stop offset="0.2" stop-color="#fc0"/>
                <stop offset="1" stop-color="currentColor"/></radialGradient></defs>
            <rect x="15" y="15" width="8" height="8" fill="url(#ig)"/></svg>
        <div class="row"><span>one</span><span>two</span><span>three</span><span>four</span></div>
        <div class="row"><span>five</span><span>six</span><span>seven</span><span>eight</span></div>
        <div class="card fade" id="b"><p>Faded <b>card</b></p></div>
        <div class="card" id="a"><p class="title" id="p">Hover me</p></div>
    </body></html>"##;
    let mut doc = Document::from_html("patch.html", html);
    let viewport = Viewport {
        width: 320.0,
        height: 240.0,
        // The page is as tall as its content, so a card that grows makes the page taller.
        auto_height: true,
    };
    let scale = 1.5;
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let a = doc.element_by_id("a").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
    let (icon, icon_path) = (doc.element_by_id("i").unwrap(), doc.element_by_id("ip").unwrap());
    let tilt = doc.element_by_id("t").unwrap();
    let tilted = doc.tree().children(tilt).next().unwrap();
    let cut = doc.tree().children(doc.element_by_id("c").unwrap()).next().unwrap();
    let page = doc.element_by_id("page").unwrap();
    type Step = (&'static str, Box<dyn Fn(&mut Document)>);
    let steps: [Step; 20] = [
        // A transform that changes moves everything in it by rewriting one record.
        ("tilt-hover", Box::new(move |d| d.set_hovered(User::FIRST, Some(tilt)))),
        ("tilt-leave", Box::new(move |d| d.set_hovered(User::FIRST, None))),
        // An svg's `currentColor` shapes and gradient stops recolor, and its geometry changes, in place.
        ("svg-hover", Box::new(move |d| d.set_hovered(User::FIRST, Some(icon)))),
        (
            "svg-path",
            Box::new(move |d| _ = d.set_attr(icon_path, "d", Some("M4 12L12 4L20 12L12 20Z"))),
        ),
        ("svg-leave", Box::new(move |d| d.set_hovered(User::FIRST, None))),
        ("hover-a", Box::new(move |d| d.set_hovered(User::FIRST, Some(a)))),
        ("hover-b", Box::new(move |d| d.set_hovered(User::FIRST, Some(b)))),
        // Text that only changes color keeps its glyphs' instances and takes the new color, there and back.
        ("dark", Box::new(move |d| _ = d.set_class(a, "dark", true))),
        ("light", Box::new(move |d| _ = d.set_class(a, "dark", false))),
        ("dark-again", Box::new(move |d| _ = d.set_class(a, "dark", true))),
        ("leave", Box::new(move |d| d.set_hovered(User::FIRST, None))),
        // Geometry: the last card grows, and its text moves. (Moving what's in a layer, like the faded card,
        // can leave the layer's texture: that's a full upload.)
        ("grow", Box::new(move |d| _ = d.set_class(a, "grow", true))),
        // A glyph more than before, drawn in the run's spare instances.
        ("longer", Box::new(move |d| _ = d.set_text(text, "Hover me!"))),
        // Fewer glyphs: the room they leave is blanked, and only as far as it was filled is written.
        ("shorter", Box::new(move |d| _ = d.set_text(text, "Hi"))),
        ("longer-again", Box::new(move |d| _ = d.set_text(text, "Hover me!"))),
        // Other text under a transform, and text (no more glyphs than its run has room for) that its box's clip
        // cuts off, whose glyphs past it are left out.
        ("tilted-text", Box::new(move |d| _ = d.set_text(tilted, "Turned "))),
        ("cut-text", Box::new(move |d| _ = d.set_text(cut, "WWWWWWW"))),
        ("cut-shorter", Box::new(move |d| _ = d.set_text(cut, "Cut"))),
        // Both rows (groups side by side) restyled: one range across the end of one and the start of the next.
        ("rows-dim", Box::new(move |d| _ = d.set_class(page, "dim", true))),
        ("rows-light", Box::new(move |d| _ = d.set_class(page, "dim", false))),
    ];
    for (name, change) in steps {
        change(&mut doc);
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("{name}: expected a paint-only update")
        };
        let frame = doc.current().unwrap();
        list.patch_scaled(&frame.display_list, &ranges, scale);
        assert!(
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
            "{name}: patched"
        );
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&format!("patch-{name}"), &cpu, &gpu_image, scale);
    }
}

/// A box that only changes color has only its colors uploaded, four bytes for its background and four for its
/// border, whose sides are one color, and still matches; changing it back is the same, and setting the same
/// colors uploads nothing.
#[test]
fn recolors_upload_only_colors() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; background: white }
        div { width: 50px; height: 30px; margin: 4px; background: #36c; border: 3px solid #123 }
        .on { background: #c63; border-color: #c00 } .same { background: #36c }</style></head>
        <body><div id="d"></div></body></html>"#;
    let mut doc = Document::from_html("recolor.html", html);
    let viewport = Viewport {
        width: 100.0,
        height: 60.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.clone();
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let d = doc.element_by_id("d").unwrap();
    for (name, class, on, uploaded) in [
        ("on", "on", true, 8),
        ("off", "on", false, 8),
        ("same", "same", true, 0),
    ] {
        doc.set_class(d, class, on);
        let damage = doc.update(viewport);
        let ranges = match damage {
            Damage::Paint(ranges) => ranges,
            Damage::None => Vec::new(),
            Damage::Full | Damage::Splice(_) => panic!("{name}: expected a paint-only update"),
        };
        let frame = doc.current().unwrap();
        list.patch_scaled(&frame.display_list, &ranges, 1.0);
        assert!(
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
            "{name}: patched"
        );
        assert_eq!(gpu.renderer.uploaded(), uploaded, "{name}: bytes uploaded");
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, 1.0);
        check(&format!("recolor-{name}"), &cpu, &gpu_image, 1.0);
    }
}

/// Text that outgrows its room is uploaded again, with more room for it the next time, so it then grows in
/// place, and still matches.
#[test]
fn changing_text_gets_room_to_grow() {
    let Some(mut gpu) = gpu() else { return };
    let html = r#"<html><head><style>body { margin: 0; font-size: 14px; background: white }</style></head>
        <body><p>Static label</p><p id="n">12</p></body></html>"#;
    let mut doc = Document::from_html("room.html", html);
    let viewport = Viewport {
        width: 200.0,
        height: 100.0,
        auto_height: false,
    };
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.clone();
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let text = doc.tree().children(doc.element_by_id("n").unwrap()).next().unwrap();
    // Two glyphs have room for three: seven don't fit, and then eleven do, though twelve wouldn't.
    for (value, patched) in [("1234567", false), ("12345678901", true), ("98", true)] {
        doc.set_text(text, value);
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("{value}: expected a paint-only update")
        };
        let frame = doc.current().unwrap();
        list.patch_scaled(&frame.display_list, &ranges, 1.0);
        assert_eq!(
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
            patched,
            "{value}: patched"
        );
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, 1.0);
        check(&format!("room-{value}"), &cpu, &gpu_image, 1.0);
    }
}

/// A scroll container scrolled by GPU patches, which rewrite the transform its content is drawn through,
/// draws what drawing the whole list again would.
#[test]
fn scrolled_frames_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut rows = String::new();
    // The list scrolls less than a window chunk, so all its rows are drawn wherever it's scrolled: drawing only
    // some is tested on fresh frames with the document's.
    for i in 0..12 {
        rows.push_str(&format!(
            r#"<div class="row"><span>Row {i}</span><span class="badge">{}</span></div>"#,
            i * 37 % 100
        ));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 13px; background: white }}
        .list {{ margin: 10px; height: 266px; overflow-y: auto; padding: 6px; border: 2px solid #88a;
                 border-radius: 10px; background: #f8f8ff }}
        .row {{ display: flex; justify-content: space-between; height: 16px; padding: 3px;
                border-bottom: 1px solid #ccd }}
        .badge {{ background: #dde; border-radius: 6px; padding: 0 6px; color: #225 }}
        .tall {{ padding: 9px 3px }}
    </style></head><body><div class="list" id="list">{rows}</div><p>Below the list</p></body></html>"#
    );
    let mut doc = Document::from_html("scroll.html", &html);
    let viewport = Viewport {
        width: 240.0,
        height: 320.0,
        auto_height: false,
    };
    let scale = 1.5;
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let scroller = doc.element_by_id("list").unwrap();
    let row = doc.tree().children(scroller).nth(3).unwrap();
    // Scrolls, and between them a row that grows: those below it move down, their records (which move from
    // the scroll container's) are rewritten, and the next scroll moves them with the rest.
    let steps = [Some(37.5), None, Some(200.0), Some(-90.25), Some(10_000.0)];
    for (i, dy) in steps.into_iter().enumerate() {
        match dy {
            Some(dy) => assert!(doc.scroll_by(scroller, (0.0, dy))),
            None => assert!(doc.set_class(row, "tall", true)),
        }
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("scroll {i}: expected a paint-only update")
        };
        let frame = doc.current().unwrap();
        list.patch_scaled(&frame.display_list, &ranges, scale);
        assert!(
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
            "scroll {i}: patched"
        );
        // Only the scroll container's transform record and its thumb's: each row is a group, whose record moves
        // from it.
        if dy.is_some() {
            assert_eq!(gpu.renderer.uploaded(), 96, "scroll {i}: bytes uploaded");
        }
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&format!("scroll-{i}"), &cpu, &gpu_image, scale);
    }
}

/// A long list scrolled across chunks: rows slide into and out of the display list, and the renderer splices
/// them into what it drew (appending what came, writing only that) rather than building it again, and draws
/// what drawing the whole list would.
#[test]
fn spliced_frames_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut rows = String::new();
    for i in 0..400 {
        let class = ["", " g", " r"][i % 3];
        rows.push_str(&format!(
            r#"<div class="row{class}"><span>Row {i}</span><span class="badge">{}</span></div>"#,
            i * 37 % 1000
        ));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 13px; background: white }}
        .list {{ margin: 10px; height: 200px; overflow-y: auto; padding: 6px; border: 2px solid #88a;
                 border-radius: 10px; background: #f8f8ff }}
        .row {{ display: flex; justify-content: space-between; padding: 3px; border-bottom: 1px solid #ccd }}
        .g {{ background: linear-gradient(90deg, #fff, #ccf) }} .r {{ border-radius: 5px; background: #eef }}
        .badge {{ background: #dde; border-radius: 6px; padding: 0 6px; color: #225 }}
    </style></head><body><div class="list" id="list">{rows}</div><p>Below the list</p></body></html>"#
    );
    let mut doc = Document::from_html("splice.html", &html);
    let viewport = Viewport {
        width: 240.0,
        height: 240.0,
        auto_height: false,
    };
    let scale = 1.5;
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let scroller = doc.element_by_id("list").unwrap();
    let mut spliced = 0;
    for (i, y) in [37.0, 160.0, 300.0, 333.0, 700.0, 520.0, 3000.0, 2950.0, 0.0]
        .into_iter()
        .enumerate()
    {
        doc.scroll_to(scroller, (0.0, y));
        let damage = doc.update(viewport);
        let frame = doc.current().unwrap();
        match &damage {
            Damage::Splice(edit) => {
                list.splice_scaled(&frame.display_list, edit, scale);
                spliced += usize::from(
                    gpu.renderer
                        .splice(&gpu.device, &gpu.queue, &list, edit, doc.engine_mut()),
                );
            }
            Damage::Paint(ranges) => {
                list.patch_scaled(&frame.display_list, ranges, scale);
                gpu.renderer
                    .patch(&gpu.device, &gpu.queue, &list, ranges, doc.engine_mut());
            }
            Damage::Full => {
                list = frame.display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
            }
            Damage::None => {}
        }
        doc.give_back_damage(damage);
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let gpu_image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        check(&format!("splice-{i}"), &cpu, &gpu_image, scale);
    }
    assert!(spliced >= 4, "{spliced} spliced");
}

#[test]
fn resized_frames_match_a_fresh_build() {
    let Some(mut gpu) = gpu() else { return };
    let mut cards = String::new();
    for i in 0..12 {
        cards.push_str(&format!(
            r#"<div class="card" id="card{i}">Card {i}<br><i>{}</i></div>"#,
            i * 37 % 100
        ));
    }
    // Cards in fractional columns move by whole pixels and by fractions as the page resizes, the text in
    // the clip moves out of it, and the turned text stays put but draws through a transform.
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 13px; background: white }}
        .grid {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 3px; margin: 4px }}
        .card {{ background: #eef; padding: 2px }}
        .clip {{ width: 120px; height: 20px; overflow: hidden; white-space: nowrap; background: #ffd }}
        .clip div {{ margin-left: 25vw }}
        .turn {{ transform: rotate(10deg); margin: 6px }}
    </style></head><body><div class="grid">{cards}</div>
    <div class="clip"><div>Moving text</div></div><p class="turn">Turned</p></body></html>"#
    );
    let mut doc = Document::from_html("resize.html", &html);
    let card = doc.tree().children(doc.element_by_id("card1").unwrap()).next().unwrap();
    let scale = 1.5;
    let mut width = 200.0;
    // Widths, and text that changes in between (patched, so the next full build places its run afresh).
    let steps: [(f32, Option<&str>); 9] = [
        (200.0, None),
        (204.0, None),
        (240.0, None),
        (240.0, Some("Changed")),
        (200.5, None),
        (200.0, None),
        (200.0, Some("Card 1")),
        (201.0, None),
        (203.3, None),
    ];
    for (i, (w, text)) in steps.into_iter().enumerate() {
        let viewport = Viewport {
            width: w,
            height: 240.0,
            auto_height: false,
        };
        let (list, frame) = match text {
            Some(text) => {
                assert_eq!(w, width);
                _ = doc.set_text(card, text);
                let Damage::Paint(ranges) = doc.update(viewport) else {
                    panic!("step {i}: expected a paint-only update")
                };
                let list = doc.current().unwrap().display_list.scaled(scale);
                assert!(
                    gpu.renderer
                        .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
                    "step {i}: patched"
                );
                (list, doc.current().unwrap().clone())
            }
            None => {
                width = w;
                doc.update(viewport);
                let frame = doc.current().unwrap().clone();
                let list = frame.display_list.scaled(scale);
                gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
                (list, frame)
            }
        };
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let moved = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
        let mut fresh = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        fresh.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        let built = fresh.capture(&gpu.device, &gpu.queue, size);
        assert!(moved.pixels == built.pixels, "step {i}: same as a fresh build");
        let cpu = doc.render(&frame, scale);
        check(&format!("resize-{i}"), &cpu, &moved, scale);
    }
}

/// The document on one thread, the renderer on another: each update's frame delta crosses over, the renderer's
/// thread brings its copy of the list and its own glyph outlines in step, patches or prepares from them while the
/// document's thread goes on to the next update, and draws what the CPU reference draws.
#[test]
fn a_renderer_thread_matches_the_cpu_reference() {
    use std::sync::mpsc;

    use sprig_document::{FrameDelta, Mirror};

    let Some(gpu) = gpu() else { return };
    let html = r##"<html><head><style>
        body { margin: 0; font-size: 14px; background: white }
        .card { margin: 8px; padding: 12px; background: #eee; border: 2px solid #ccc; border-radius: 6px }
        .card:hover { background: linear-gradient(90deg, #ddf, #fdd); border-color: #88f }
        .heavy { font-weight: 800 }
        .fade { transition: background-color 1s linear }
        @keyframes turn { from { transform: translate(6px, 4px) rotate(0deg) scale(0.5) }
                          to { transform: translate(6px, 4px) rotate(360deg) scale(1.2) } }
        .turn { width: 40px; height: 24px; margin: 30px 0 0 200px; background: #36c; animation: turn 2s linear infinite }
    </style></head><body>
        <div class="card fade" id="a"><p id="p">Hover me</p></div>
        <div class="turn"></div>
        <div class="card" id="b">Second <b>card</b></div>
    </body></html>"##;
    let mut doc = Document::from_html("threads.html", html);
    let viewport = Viewport {
        width: 320.0,
        height: 200.0,
        auto_height: true,
    };
    let scale = 1.5;
    let a = doc.element_by_id("a").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
    type Step = (&'static str, Box<dyn Fn(&mut Document) + Send>);
    let steps: Vec<Step> = vec![
        ("first", Box::new(|_| {})),
        ("hover", Box::new(move |d| d.set_hovered(User::FIRST, Some(b)))),
        ("text", Box::new(move |d| _ = d.set_text(text, "Quickly jumping foxes"))),
        ("heavy", Box::new(move |d| _ = d.set_class(a, "heavy", true))),
        ("fade", Box::new(move |d| d.set_hovered(User::FIRST, Some(a)))),
        ("tick", Box::new(move |d| d.set_time(0.5))),
        ("turned", Box::new(move |d| d.set_time(0.8))),
        ("shorter", Box::new(move |d| _ = d.set_text(text, "Fox"))),
    ];
    let (send, frames) = mpsc::sync_channel::<(&'static str, FrameDelta, Image)>(1);
    let (give_back, spare) = mpsc::channel::<FrameDelta>();
    for _ in 0..2 {
        give_back.send(FrameDelta::new()).unwrap();
    }
    std::thread::scope(|s| {
        s.spawn(move || {
            for (name, change) in steps {
                change(&mut doc);
                let damage = doc.update(viewport);
                let mut delta = spare.recv().unwrap();
                doc.record_delta(&damage, scale, &mut delta);
                if let Damage::Paint(ranges) = damage {
                    doc.give_back(ranges);
                }
                let frame = doc.current().unwrap().clone();
                send.send((name, delta, doc.render(&frame, scale))).unwrap();
            }
        });
        s.spawn(move || {
            let Gpu {
                device,
                queue,
                mut renderer,
            } = gpu;
            let mut mirror = Mirror::new();
            for (name, delta, cpu) in frames {
                mirror.apply(&delta);
                let (list, glyphs) = (&mirror.list, &mut mirror.glyphs);
                if delta.is_full() || !renderer.patch(&device, &queue, list, delta.ranges(), glyphs) {
                    renderer.prepare(&device, &queue, list, glyphs);
                }
                renderer.set_time(delta.time());
                let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
                let gpu_image = renderer.capture(&device, &queue, size);
                check(&format!("thread-{name}"), &cpu, &gpu_image, scale);
                _ = give_back.send(delta);
            }
        });
    });
}
