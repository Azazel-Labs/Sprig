use super::*;

/// The playground's samples but the stress page, whose thousands of animated tiles would take these tests
/// minutes to draw again and again; `animation.html` animates the same properties.
/// The pane the tests lay samples out in: what [`Page::update`] lays out in, 320 by 200.
const PANE: Viewport = Viewport {
    width: 320.0,
    height: 200.0,
    auto_height: true,
};

fn samples() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    samples::SAMPLES.iter().filter(|(name, _)| *name != "stress.html")
}

/// Each sample loaded, then brought up to date frame after frame as its clock runs, has the frame a fresh
/// page has at that time.
#[test]
fn every_sample_updates_as_drawn_afresh() {
    for (name, html) in samples() {
        let mut page = Page::new(name, html);
        for time in [0.0, 0.25, 0.5, 1.0, 1.75] {
            page.update(320.0, 200.0, time);
            // Built afresh by the same page, whose animations started when it was first shown.
            let fresh = page.doc.frame(PANE).display_list;
            let live = &page.doc.current().unwrap().display_list;
            assert_eq!(*live, fresh, "{name} at {time}");
        }
        let json = page.diagnostics_json();
        assert!(!json.contains('\n'), "{name}");
        assert!(!json.contains("\"severity\":\"error\""), "{name}: {json}");
    }
}

#[test]
fn a_page_with_problems_answers_on_one_line() {
    let mut page = Page::new("typo.html", "<body style=\"justify-\n<p>one</p><p>two</p>");
    page.update(200.0, 100.0, 0.0);
    let canvas = Canvas::new(200.0, (200.0, 100.0), 100.0, 1.0, CPU_MAX_SIDE);
    let json = drawn_json(&canvas, "wasm", true, 1.0, 2.0, None, &mut page, "null");
    assert!(json.starts_with("{\"width\":200,\"height\":100,"), "{json}");
    assert!(!json.contains('\n'), "{json}");
    assert!(json.contains("\"severity\":\"error\""), "{json}");
    // The next drawing leaves them out, as they're the same.
    page.update(200.0, 100.0, 0.1);
    let json = drawn_json(&canvas, "wasm", true, 1.0, 2.0, None, &mut page, "null");
    assert!(json.ends_with("\"diagnostics\":null,\"inspector\":null}"), "{json}");
}

#[test]
fn a_drawing_says_what_the_gpu_took_and_how_it_was_measured() {
    let mut page = Page::new("plain.html", "<p>one</p>");
    page.update(200.0, 100.0, 0.0);
    let canvas = Canvas::new(200.0, (200.0, 100.0), 100.0, 1.0, CPU_MAX_SIDE);
    let busy = drawn_json(
        &canvas,
        "webgpu",
        true,
        1.0,
        2.0,
        Some(GpuTime::Busy(0.5)),
        &mut page,
        "null",
    );
    assert!(busy.contains("\"gpu_ms\":0.500,\"gpu\":\"busy\","), "{busy}");
    let latency = drawn_json(
        &canvas,
        "webgpu",
        true,
        1.0,
        2.0,
        Some(GpuTime::Latency(4.0)),
        &mut page,
        "null",
    );
    assert!(latency.contains("\"gpu_ms\":4.000,\"gpu\":\"latency\","), "{latency}");
    let none = drawn_json(&canvas, "wasm", true, 1.0, 2.0, None, &mut page, "null");
    assert!(none.contains("\"gpu_ms\":null,\"gpu\":null,"), "{none}");
}

#[test]
fn canvases_fill_the_pane_and_keep_within_the_largest_side() {
    // A short page fills the pane.
    let c = Canvas::new(300.0, (300.0, 50.0), 200.0, 2.0, 4096);
    assert_eq!((c.width, c.height, c.scale), (600, 400, 2.0));
    assert!(c.notes.is_empty());
    // A tall one is cut off, and said to be.
    let c = Canvas::new(300.0, (300.0, 5000.0), 200.0, 2.0, 4096);
    assert_eq!((c.width, c.height), (600, 4096));
    assert_eq!(c.notes.len(), 1);
    // A wide one is drawn at a smaller scale.
    let c = Canvas::new(3000.0, (3000.0, 100.0), 100.0, 2.0, 4096);
    assert_eq!(c.width, 4096);
    assert!(c.scale < 2.0);
}

#[test]
fn cpu_drawings_are_the_canvas_size() {
    for (name, html) in samples() {
        let mut page = Page::new(name, html);
        let damage = page.update(320.0, 200.0, 0.5);
        let size = page.doc.current().unwrap().layout.size;
        let canvas = Canvas::new(320.0, size, 200.0, 1.0, CPU_MAX_SIDE);
        let image = draw_on_cpu(&mut page, &canvas, &damage).unwrap();
        assert_eq!((image.width, image.height), (canvas.width, canvas.height), "{name}");
        assert_eq!(image.pixels.len(), (image.width * image.height * 4) as usize, "{name}");
    }
}

#[test]
fn retained_cpu_scaling_survives_patches_clock_changes_splices_and_canvas_resize() {
    let mut page = Page::new(
        "retained.html",
        "<style>body{margin:0}div{width:40px;height:30px;background:red}div:hover{background:blue}</style><div id='a'>A</div>",
    );
    let a = page.doc.element_by_id("a").unwrap();
    let mut storage = None;
    for step in 0..8 {
        match step {
            2 => page.doc.set_hovered(User::FIRST, Some(a)),
            3 => {
                page.doc.insert_html(a, None, "<span>Added</span>").unwrap();
            }
            _ => {}
        }
        let damage = page.update(120.0, 60.0, f64::from(step) * 0.15);
        let canvas = Canvas {
            width: if step < 5 { 180 } else { 240 },
            height: if step < 4 { 90 } else { 160 },
            scale: if step < 5 { 1.5 } else { 2.0 },
            notes: Vec::new(),
        };
        let drawn = draw_on_cpu(&mut page, &canvas, &damage).unwrap().clone();
        let (cached, scale) = page.cpu_list.get().unwrap();
        assert_eq!(scale, canvas.scale);
        if step == 1 || step == 2 {
            assert_eq!(Some(cached.cmds.as_ptr()), storage, "idle/paint reuses scaled storage");
        }
        storage = Some(cached.cmds.as_ptr());
        let mut fresh_list = page.doc.current().unwrap().display_list.scaled(canvas.scale);
        fresh_list.size = (canvas.width as f32, canvas.height as f32);
        assert_eq!(*cached, fresh_list, "step {step}");
        let fresh = on_white().render(&fresh_list, page.doc.engine_mut(), None).clone();
        assert_eq!(drawn, fresh, "step {step}");
    }
}

/// What the CPU draws again where a sample's frames changed, frame after frame as its clock runs, is what it
/// draws afresh.
#[test]
fn cpu_drawings_redrawn_in_part_match_fresh_ones() {
    let mut partial = 0;
    for (name, html) in samples() {
        let mut page = Page::new(name, html);
        for frame in 0..8 {
            let damage = page.update(320.0, 200.0, f64::from(frame) * 0.1);
            partial += usize::from(matches!(damage, Damage::None | Damage::Paint(_)));
            let size = page.doc.current().unwrap().layout.size;
            let canvas = Canvas::new(320.0, size, 200.0, 1.5, CPU_MAX_SIDE);
            let drawn = draw_on_cpu(&mut page, &canvas, &damage).unwrap().clone();
            let mut list = page.doc.current().unwrap().display_list.scaled(canvas.scale);
            list.size = (canvas.width as f32, canvas.height as f32);
            // On white, as the page's renderer draws, with what the app draws in its canvases.
            let fresh = match page.canvases.clone() {
                Some(canvases) => {
                    let paint = &mut |slot: &_| canvases.paint(slot, list.time, canvas.scale);
                    let mut image = sprig::paint::cpu::render_with(&list, page.doc.engine_mut(), paint);
                    image.over(sprig::style::values::Color::WHITE);
                    image
                }
                None => on_white().render(&list, page.doc.engine_mut(), None).clone(),
            };
            assert!(drawn == fresh, "{name}, frame {frame}: {damage:?}");
        }
    }
    // Most frames after the first redraw only what changed.
    assert!(partial > samples().count() * 4, "{partial} partial frames");
}

/// A page whose every animation plays from the clock (a turn, a color, a fade) updates with no damage, and the
/// CPU still draws it again as the clock moves, as it would draw it afresh; a page that draws nothing from the
/// clock isn't drawn again.
#[test]
fn cpu_drawings_move_with_animations_played_from_the_clock() {
    let html = r#"<html><head><style>
        body { margin: 0; display: grid; grid-template-columns: repeat(4, 20px); gap: 4px }
        @keyframes turn { to { transform: rotate(90deg) } }
        @keyframes hue { to { background-color: #f00 } }
        @keyframes breathe { to { opacity: 0.2 } }
        i { display: block; height: 20px; background: #00f; animation: turn 1s linear infinite, hue 1s linear infinite, breathe 1s linear infinite }
    </style></head><body><i></i><i></i><i></i><i></i></body></html>"#;
    let mut page = Page::new("clock.html", html);
    let mut last: Option<Vec<u8>> = None;
    for frame in 0..5 {
        let damage = page.update(120.0, 60.0, f64::from(frame) * 0.15);
        let size = page.doc.current().unwrap().layout.size;
        let canvas = Canvas::new(120.0, size, 60.0, 1.0, CPU_MAX_SIDE);
        if frame > 0 {
            assert_eq!(damage, Damage::None, "frame {frame}");
        }
        assert!(page.cpu_behind(&damage, canvas.scale), "frame {frame}");
        let drawn = draw_on_cpu(&mut page, &canvas, &damage).unwrap().clone();
        assert!(
            !page.cpu_behind(&Damage::None, canvas.scale),
            "frame {frame}: drawn already"
        );
        let mut list = page.doc.current().unwrap().display_list.scaled(canvas.scale);
        list.size = (canvas.width as f32, canvas.height as f32);
        let fresh = on_white().render(&list, page.doc.engine_mut(), None).clone();
        assert!(drawn == fresh, "frame {frame}");
        assert!(
            last.as_ref() != Some(&drawn.pixels),
            "frame {frame} looks as the one before"
        );
        last = Some(drawn.pixels);
    }
    let mut still = Page::new(
        "still.html",
        "<div style='width: 20px; height: 20px; background: #00f'></div>",
    );
    let damage = still.update(120.0, 60.0, 0.0);
    let canvas = Canvas::new(120.0, still.doc.current().unwrap().layout.size, 60.0, 1.0, CPU_MAX_SIDE);
    draw_on_cpu(&mut still, &canvas, &damage);
    let damage = still.update(120.0, 60.0, 0.5);
    assert!(!still.cpu_behind(&damage, canvas.scale));
}

/// What the screen keeps on the GPU, uploaded frame after frame as each sample's clock runs (the changed
/// commands patched in), draws what a screen that uploads the whole frame afresh does.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn screens_patched_frame_after_frame_draw_as_uploaded_afresh() {
    let Some((device, queue)) = sprig::gpu::headless_device() else {
        eprintln!("no GPU: skipped");
        return;
    };
    // One compile of the paint shader for every sample: on software Direct3D each takes many seconds.
    let base = Screen::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    for (name, html) in samples() {
        let mut page = Page::new(name, html);
        let mut screen = base.sibling();
        for time in [0.0, 0.1, 0.2, 0.4, 0.8, 1.5] {
            let damage = page.update(320.0, 200.0, time);
            let size = page.doc.current().unwrap().layout.size;
            let canvas = Canvas::new(320.0, size, 200.0, 1.0, 2048);
            screen.upload(&device, &queue, &mut page, damage, canvas.scale);
            let live = screen.renderer.capture(&device, &queue, (canvas.width, canvas.height));
            let mut fresh = screen.sibling();
            fresh.upload(&device, &queue, &mut page, Damage::Full, canvas.scale);
            let want = fresh.renderer.capture(&device, &queue, (canvas.width, canvas.height));
            assert!(live.pixels == want.pixels, "{name} at {time}");
        }
    }
}

/// The game HUD's world, which its app draws in a canvas under the HUD (a shader of its own on the GPU, the
/// same math in Rust on the CPU), looks the same drawn either way, as it moves.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn the_huds_world_draws_alike_on_the_gpu_and_the_cpu() {
    let Some((device, queue)) = sprig::gpu::headless_device() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let world = Page::new("hud.rs", "").canvases.expect("the HUD draws its world");
    let mut doc = Document::from_html(
        "world",
        "<style>body { margin: 0 } canvas { display: block; width: 100%; height: 100vh }</style><canvas></canvas>",
    );
    let viewport = Viewport {
        width: 640.0,
        height: 360.0,
        auto_height: false,
    };
    let scale = 1.5;
    let mut renderer = Renderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    for time in [0.4, 2.9, 6.3] {
        doc.set_time(time);
        let frame = doc.frame(viewport);
        let list = frame.display_list.scaled(scale);
        renderer.prepare(&device, &queue, &list, doc.engine_mut());
        let size = (list.size.0 as u32, list.size.1 as u32);
        let gpu = renderer.capture_with(&device, &queue, size, |draw, encoder| {
            let canvas = samples::CanvasDraw {
                device: &device,
                queue: &queue,
                draw,
                time,
                scale,
            };
            world.draw(&canvas, encoder);
        });
        let paint = &mut |slot: &_| world.paint(slot, list.time, scale);
        let cpu = sprig::paint::cpu::render_with(&list, doc.engine_mut(), paint);
        assert_eq!((gpu.width, gpu.height), (cpu.width, cpu.height));
        let diffs: Vec<u8> = gpu
            .pixels
            .iter()
            .zip(&cpu.pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .collect();
        let most = diffs.iter().copied().max().unwrap_or(0);
        let off = diffs.iter().filter(|&&d| d > 2).count();
        let mean = diffs.iter().map(|&d| f64::from(d)).sum::<f64>() / diffs.len() as f64;
        eprintln!(
            "at {time}: most {most}, over 2 in {off} of {}, mean {mean:.4}",
            diffs.len()
        );
        assert!(
            mean < 0.05 && off * 2000 < diffs.len(),
            "at {time}: most {most}, {off} over 2, mean {mean}"
        );
    }
}

/// The browser's input goes in and says what it did: a click activates, a field being typed into says where it
/// is for the hidden text box, text goes in, and the wheel past a list's end scrolls the pane.
#[test]
fn input_answers_for_the_browser() {
    let html = samples::SAMPLES.iter().find(|(n, _)| *n == "input.html").unwrap().1;
    let mut page = Page::new("input.html", html);
    page.update(800.0, 600.0, 0.0);
    let center = |page: &Page, id: &str| {
        let r = page.doc.element_rect(page.doc.element_by_id(id).unwrap()).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let mouse = |at: (f32, f32), t: f64| pointer("mouse", false, 1, at, 0.0, (0.0, 0.0), 0.0, (1.0, 1.0), t);
    let save = center(&page, "save");
    let json = page.input(1, Input::PointerMove(mouse(save, 0.0)));
    assert!(
        json.contains("\"taken\":true") && json.contains("\"cursor\":\"default\""),
        "{json}"
    );
    page.input(
        1,
        Input::PointerDown {
            pointer: mouse(save, 0.1),
            button: sprig::Button::Primary,
        },
    );
    let json = page.input(
        1,
        Input::PointerUp {
            pointer: mouse(save, 0.2),
            button: sprig::Button::Primary,
        },
    );
    assert!(
        json.contains("\"outcome\":\"activated\"") && json.contains("button#save"),
        "{json}"
    );
    assert!(json.contains("\"typing\":null"), "{json}");
    let email = center(&page, "email");
    page.input(1, Input::PointerMove(mouse(email, 1.0)));
    page.input(
        1,
        Input::PointerDown {
            pointer: mouse(email, 1.1),
            button: sprig::Button::Primary,
        },
    );
    let json = page.input(
        1,
        Input::PointerUp {
            pointer: mouse(email, 1.2),
            button: sprig::Button::Primary,
        },
    );
    assert!(json.contains("\"cursor\":\"text\""), "{json}");
    assert!(json.contains("\"mode\":\"email\""), "{json}");
    assert!(json.contains("\"autocorrect\":false,\"secret\":false"), "{json}");
    let json = page.input(1, Input::Text("me@here"));
    assert!(
        json.contains("\"outcome\":\"edited\"") && json.contains("\"value\":\"me@here\""),
        "{json}"
    );
    // Ctrl+A on a Cyrillic layout, then copy: the clipboard's event takes what was copied.
    page.input(
        1,
        Input::Key(sprig::KeyEvent::down("ф", "KeyA").with_mods(modifiers(2))),
    );
    let json = page.input(
        1,
        Input::Key(sprig::KeyEvent::down("c", "KeyC").with_mods(modifiers(2))),
    );
    assert!(json.contains("\"outcome\":\"copied\""), "{json}");
    assert_eq!(page.doc.copied(), "me@here");
    // On Sprig's keyboard, the browser's isn't asked for.
    page.set_on_screen_keyboard(true);
    let json = page.input(1, Input::Text("x"));
    assert!(json.contains("\"typing\":null"), "{json}");
    assert_eq!(
        pointer("pen", true, 2, (0.0, 0.0), 0.5, (0.0, 0.0), 0.0, (0.0, 0.0), 0.0).kind,
        PointerKind::Eraser
    );
    assert_eq!(
        modifiers(16 | 1),
        Modifiers::new(true, false, false, false).with_alt_graph(true)
    );
}

/// The animation stress page fades 4800 turning tiles: each multiplies its own alpha, with no layer (which,
/// inside a turning transform, would cover the page: 4800 of those ran out of GPU memory, after a long hitch).
#[test]
fn stress_page_fades_without_layers() {
    let html = samples::SAMPLES.iter().find(|(n, _)| *n == "stress.html").unwrap().1;
    let mut page = Page::new("stress.html", html);
    let damage = page.update(900.0, 700.0, 0.0);
    let list = &page.doc.current().unwrap().display_list;
    let fades = list
        .cmds
        .iter()
        .filter(|c| matches!(c, sprig::paint::Cmd::PushOpacity { .. }))
        .count();
    assert!(fades >= 4800, "{fades}");
    assert!(
        !list
            .cmds
            .iter()
            .any(|c| matches!(c, sprig::paint::Cmd::PushLayer { .. }))
    );
    let Some((device, queue)) = sprig::gpu::headless_device() else {
        return;
    };
    let size = page.doc.current().unwrap().layout.size;
    let canvas = Canvas::new(900.0, size, 700.0, 2.0, 8192);
    let mut screen = Screen::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    screen.upload(&device, &queue, &mut page, damage, canvas.scale);
    assert!(
        screen.renderer.core().targets().is_empty(),
        "{:?}",
        screen.renderer.core().targets()
    );
}

/// A phone's long press, as its browser sends it, anywhere on each sample: a finger-sized touch that comes down,
/// wobbles a pixel or two (with coalesced moves whose times step back), is held across frames, and is taken
/// away (the browser's menu) or let go; then the page goes on animating.
#[test]
fn long_presses_on_a_phone_leave_every_sample_working() {
    for (name, html) in samples() {
        for (fx, fy) in [(0.1, 0.1), (0.5, 0.2), (0.3, 0.5), (0.7, 0.7), (0.5, 0.9)] {
            for cancel in [true, false] {
                let run = std::panic::catch_unwind(|| {
                    let mut page = Page::new(name, html);
                    page.update(412.0, 700.0, 0.0);
                    let size = page.doc.current().unwrap().layout.size;
                    let (x, y) = (size.0 * fx, (size.1.min(700.0)) * fy);
                    let user = 1;
                    let at = |dx: f32, dy: f32, t: f64| {
                        pointer(
                            "touch",
                            false,
                            7,
                            (x + dx, y + dy),
                            0.6,
                            (0.0, 0.0),
                            0.0,
                            (38.0, 41.0),
                            t,
                        )
                    };
                    let base = 1234.5;
                    page.input(
                        user,
                        Input::PointerDown {
                            pointer: at(0.0, 0.0, base),
                            button: sprig::Button::Primary,
                        },
                    );
                    let mut time = 0.0;
                    for k in 0..40 {
                        time += 1.0 / 60.0;
                        page.update(412.0, 700.0, time);
                        if k % 3 == 0 {
                            let w = (k as f32 * 0.7).sin();
                            for (j, back) in [0.0, -0.004, 0.002].iter().enumerate() {
                                let t = base + time + back;
                                page.input(user, Input::PointerMove(at(w * 1.5 + j as f32 * 0.3, -w, t)));
                            }
                        }
                    }
                    let end = at(0.4, -0.2, base + time);
                    if cancel {
                        page.input(user, Input::PointerCancel(end));
                    } else {
                        page.input(
                            user,
                            Input::PointerUp {
                                pointer: end,
                                button: sprig::Button::Primary,
                            },
                        );
                    }
                    for _ in 0..30 {
                        time += 1.0 / 60.0;
                        page.update(412.0, 700.0, time);
                    }
                });
                assert!(run.is_ok(), "{name} at ({fx}, {fy}), cancel {cancel}");
            }
        }
    }
}

/// The text in `node` and everything under it.
fn text_in(doc: &Document, node: sprig::NodeId) -> String {
    let tree = doc.tree();
    std::iter::once(node)
        .chain(tree.descendants(node))
        .filter_map(|n| tree.get(n)?.text())
        .collect()
}

/// Clicks the button labeled `label` with the mouse, as the browser would hand it over, and brings the page up
/// to date at `time`.
fn click_button(page: &mut Page, label: &str, time: f64) {
    let body = page.doc.tree().root();
    let button = page
        .doc
        .tree()
        .descendants(body)
        .find(|&n| page.doc.selector(n).contains("sp-button") && text_in(&page.doc, n) == label)
        .unwrap_or_else(|| panic!("no button {label:?}"));
    // Where it's drawn: its box, moved by its window's translate.
    let r = page.doc.element_rect(button).unwrap();
    let mut at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let mut n = Some(button);
    while let Some(node) = n {
        if let Some((dx, dy)) = page.doc.translate(node) {
            at = (at.0 + dx, at.1 + dy);
        }
        n = page.doc.tree().node(node).parent();
    }
    let mouse = |t: f64| pointer("mouse", false, 1, at, 0.0, (0.0, 0.0), 0.0, (1.0, 1.0), t);
    page.input(1, Input::PointerMove(mouse(time)));
    let button = sprig::Button::Primary;
    page.input(
        1,
        Input::PointerDown {
            pointer: mouse(time),
            button,
        },
    );
    let json = page.input(
        1,
        Input::PointerUp {
            pointer: mouse(time),
            button,
        },
    );
    assert!(json.contains("\"outcome\":\"activated\""), "{label}: {json}");
    page.update(800.0, 600.0, time);
}

/// Clicks the middle of `node` with the mouse, as the browser hands it over, and returns what the release did.
fn click_node(page: &mut Page, node: sprig::NodeId, time: f64) -> String {
    let r = page.doc.element_rect(node).unwrap();
    let mut at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let mut n = Some(node);
    while let Some(k) = n {
        if let Some((dx, dy)) = page.doc.translate(k) {
            at = (at.0 + dx, at.1 + dy);
        }
        n = page.doc.tree().node(k).parent();
    }
    let mouse = |t: f64| pointer("mouse", false, 1, at, 0.0, (0.0, 0.0), 0.0, (1.0, 1.0), t);
    // Frames run between the browser's events, as they do there.
    page.input(1, Input::PointerMove(mouse(time)));
    page.update(800.0, 600.0, time + 0.01);
    let button = sprig::Button::Primary;
    page.input(
        1,
        Input::PointerDown {
            pointer: mouse(time + 0.01),
            button,
        },
    );
    page.update(800.0, 600.0, time + 0.02);
    page.update(800.0, 600.0, time + 0.03);
    page.input(
        1,
        Input::PointerUp {
            pointer: mouse(time + 0.03),
            button,
        },
    )
}

/// Typing in a field, then clicking a button: the click isn't lost to the field letting go of the focus.
#[test]
fn a_click_on_a_button_while_typing_in_a_field_goes_through() {
    for name in ["im.rs", "widgets.rs"] {
        let html = samples::SAMPLES.iter().find(|(n, _)| *n == name).unwrap().1;
        let mut page = Page::new(name, html);
        page.update(800.0, 600.0, 0.0);
        page.update(800.0, 600.0, 0.05);
        let field = page
            .doc
            .tree()
            .descendants(page.doc.tree().root())
            .find(|&n| page.doc.is_text_field(n))
            .unwrap();
        let json = click_node(&mut page, field, 0.1);
        assert!(json.contains("\"typing\":{"), "{name}: {json}");
        page.update(800.0, 600.0, 0.12);
        // The click put the caret by the character under it, mid-value: End takes it to the end.
        page.input(
            1,
            Input::Nav {
                key: sprig::Key::End,
                down: true,
                shift: false,
            },
        );
        page.input(1, Input::Text("!"));
        page.update(800.0, 600.0, 0.14);
        let label = if name == "im.rs" { "Buy potion" } else { "Post quest" };
        let button = page
            .doc
            .tree()
            .descendants(page.doc.tree().root())
            .find(|&n| page.doc.selector(n).contains("sp-button") && text_in(&page.doc, n) == label)
            .unwrap();
        let json = click_node(&mut page, button, 0.2);
        assert!(json.contains("\"outcome\":\"activated\""), "{name}: {json}");
        page.update(800.0, 600.0, 0.22);
        page.update(800.0, 600.0, 0.24);
        let text = settled(&mut page);
        let done = if name == "im.rs" {
            "Potions: 4"
        } else {
            "Escort the caravan!"
        };
        assert!(text.contains(done), "{name}: {text}");
    }
}

/// The page's live frame is the one a fresh one would have, and what it says.
fn settled(page: &mut Page) -> String {
    let fresh = page
        .doc
        .frame(Viewport {
            width: 800.0,
            height: 600.0,
            auto_height: true,
        })
        .display_list;
    assert_eq!(page.doc.current().unwrap().display_list, fresh);
    text_in(&page.doc, page.doc.tree().root())
}

/// The immediate-mode sample's Rust runs every frame and answers clicks on the widgets it built.
#[test]
fn the_immediate_mode_sample_runs_and_answers_clicks() {
    let html = samples::SAMPLES.iter().find(|(n, _)| *n == "im.rs").unwrap().1;
    let mut page = Page::new("im.rs", html);
    page.update(800.0, 600.0, 0.0);
    page.update(800.0, 600.0, 0.05);
    let text = settled(&mut page);
    assert!(text.contains("Potions: 3") && text.contains("Ayla · Knight"), "{text}");
    click_button(&mut page, "Buy potion", 0.1);
    // The click is seen by the next frame's build, which changes the label.
    page.update(800.0, 600.0, 0.15);
    let text = settled(&mut page);
    assert!(
        text.contains("Potions: 4") && text.contains("A potion is bought."),
        "{text}"
    );
}

/// The retained-widgets sample's quest board follows its values as its buttons change them.
#[test]
fn the_widgets_sample_follows_its_values() {
    let html = samples::SAMPLES.iter().find(|(n, _)| *n == "widgets.rs").unwrap().1;
    let mut page = Page::new("widgets.rs", html);
    page.update(800.0, 600.0, 0.0);
    let text = settled(&mut page);
    assert!(text.contains("40 gold") && text.contains("0 of 3 done"), "{text}");
    click_button(&mut page, "Complete", 0.1);
    page.update(800.0, 600.0, 0.15);
    let text = settled(&mut page);
    assert!(text.contains("55 gold") && text.contains("1 of 3 done"), "{text}");
    click_button(&mut page, "Clear finished", 0.2);
    page.update(800.0, 600.0, 0.25);
    let text = settled(&mut page);
    assert!(text.contains("0 of 2 done") && !text.contains("cellar"), "{text}");
}

/// Retained widgets and immediate mode on one page: a click in either goes to it, and what the overlay writes to
/// the menu's values, the menu shows.
#[test]
fn both_front_ends_on_one_page_take_their_clicks() {
    let mut page = Page::new("both.rs", "");
    page.update(800.0, 600.0, 0.0);
    page.update(800.0, 600.0, 0.05);
    let button = |page: &Page, label: &str| {
        let doc = &page.doc;
        doc.tree()
            .descendants(doc.tree().root())
            .find(|&n| doc.selector(n).contains("sp-button") && text_in(doc, n) == label)
            .unwrap()
    };
    // The menu's button, a retained widget: the overlay, built every frame, reads the run it started.
    let new_game = button(&page, "New game");
    let json = click_node(&mut page, new_game, 0.1);
    assert!(json.contains("\"outcome\":\"activated\""), "{json}");
    page.update(800.0, 600.0, 0.12);
    page.update(800.0, 600.0, 0.14);
    let text = settled(&mut page);
    assert!(text.contains("Run 1 started."), "{text}");
    assert!(text.contains("Runs started: 1"), "{text}");
    // The overlay's checkbox, an immediate-mode widget, takes its click too.
    let pause = page
        .doc
        .tree()
        .descendants(page.doc.tree().root())
        .find(|&n| page.doc.selector(n).contains("sp-check") && text_in(&page.doc, n).contains("Pause plot"))
        .unwrap();
    click_node(&mut page, pause, 0.2);
    page.update(800.0, 600.0, 0.22);
    page.update(800.0, 600.0, 0.24);
    let classes = page.doc.selector(pause);
    assert!(classes.split('.').any(|c| c == "on"), "{classes}");
    // A quiet frame runs no bindings, and the overlay says so.
    page.update(800.0, 600.0, 0.26);
    page.update(800.0, 600.0, 0.28);
    let text = settled(&mut page);
    assert!(text.contains("Widgets: 0 bindings run"), "{text}");
}

/// What a browser's drag carries reads as the page's drag data: files by type while they hover, by name at the
/// drop, and of the strings, the link, else the text.
#[test]
fn browser_drags_read_as_drag_data() {
    let hover = drag_data("file\u{1f}image/png\u{1f}\u{1f}\u{1e}file\u{1f}image/jpeg\u{1f}\u{1f}");
    assert_eq!(hover.items.len(), 2);
    assert!(hover.accepted_by("files image/*") && !hover.accepted_by("text"));
    let dropped = drag_data("file\u{1f}image/png\u{1f}hero.png\u{1f}");
    assert_eq!(
        (dropped.items[0].name.as_str(), dropped.items[0].extension()),
        ("hero.png", "png")
    );
    let link = drag_data(
        "string\u{1f}text/plain\u{1f}\u{1f}https://a.example/\u{1e}string\u{1f}text/uri-list\u{1f}\u{1f}# c\r\nhttps://a.example/\u{1e}string\u{1f}text/html\u{1f}\u{1f}<a>",
    );
    assert_eq!(link.items, vec![DragItem::url("https://a.example/")]);
    let text = drag_data("string\u{1f}text/plain\u{1f}\u{1f}hi\u{1e}string\u{1f}text/html\u{1f}\u{1f}<b>hi</b>");
    assert_eq!(text.items, vec![DragItem::text("hi")]);
    assert!(drag_data("").items.is_empty());
    assert_eq!(
        drag_json(&dropped),
        r#"[{"kind":"file","type":"image/png","name":"hero.png","value":""}]"#
    );
}

/// The drag sample: a task dragged to a column that takes it drops there, and images from the desktop drop on
/// their target, answering as the browser needs.
#[test]
fn the_drag_sample_takes_tasks_and_images() {
    let html = samples::SAMPLES.iter().find(|(n, _)| *n == "drag.html").unwrap().1;
    let mut page = Page::new("drag.html", html);
    page.update(800.0, 600.0, 0.0);
    let center = |page: &Page, id: &str| {
        let r = page.doc.element_rect(page.doc.element_by_id(id).unwrap()).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let mouse = |at: (f32, f32), t: f64| pointer("mouse", false, 1, at, 0.0, (0.0, 0.0), 0.0, (1.0, 1.0), t);
    // "Add tests" in Doing, to Done.
    let from = center(&page, "tests");
    let done = center(&page, "done");
    page.input(1, Input::PointerMove(mouse(from, 0.0)));
    page.input(
        1,
        Input::PointerDown {
            pointer: mouse(from, 0.1),
            button: sprig::Button::Primary,
        },
    );
    page.input(1, Input::PointerMove(mouse(done, 0.2)));
    page.update(800.0, 600.0, 0.2);
    let json = page.input(
        1,
        Input::PointerUp {
            pointer: mouse(done, 0.3),
            button: sprig::Button::Primary,
        },
    );
    assert!(
        json.contains("\"outcome\":\"dropped\"") && json.contains("#done"),
        "{json}"
    );
    let (_, data) = page.doc.dropped(User::FIRST).unwrap();
    assert_eq!(data.items[0].value, "tests");
    // Images from the desktop: the cursor says whether they'd drop.
    let hover = drag_data("file\u{1f}image/png\u{1f}\u{1f}");
    let (x, y) = center(&page, "todo");
    let json = page.input(1, Input::DragEnter { data: &hover, x, y });
    assert!(json.contains("\"taken\":false"), "{json}");
    let (x, y) = center(&page, "images");
    let json = page.input(1, Input::DragOver { x, y });
    assert!(json.contains("\"taken\":true"), "{json}");
    page.update(800.0, 600.0, 0.4);
    let full = drag_data("file\u{1f}image/png\u{1f}cat.png\u{1f}");
    let json = page.input(
        1,
        Input::Drop {
            data: Some(&full),
            x,
            y,
        },
    );
    assert!(
        json.contains("\"outcome\":\"dropped\"") && json.contains("#images"),
        "{json}"
    );
    assert_eq!(page.doc.dropped(User::FIRST).unwrap().1.items[0].name, "cat.png");
}

/// What a page's script says of the screen: a guess as a guess, a measure as a measure, nonsense as unknown.
#[test]
fn a_page_says_how_dense_its_screen_is() {
    use sprig::DensitySource;
    assert_eq!(screen_density(150.0, "guessed").source, DensitySource::Guessed);
    assert_eq!(screen_density(150.0, "guessed").css_px_per_inch, 150.0);
    assert_eq!(screen_density(171.0, "measured").source, DensitySource::Measured);
    assert_eq!(screen_density(f32::NAN, "guessed"), ScreenDensity::UNKNOWN);
    assert_eq!(screen_density(2.0, "measured"), ScreenDensity::UNKNOWN);
    assert_eq!(screen_density(150.0, "who knows"), ScreenDensity::UNKNOWN);
}
