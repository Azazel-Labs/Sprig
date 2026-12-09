//! The GPU renderer draws what the CPU reference draws: every example page, and a page exercising every kind of
//! display-list item, rendered both ways and compared pixel by pixel.
//!
//! Without a GPU (or a software rasterizer such as lavapipe or WARP) the tests say so and pass.

use std::path::{Path, PathBuf};

use sprig_document::{Damage, Document, Image, User, Viewport};
use sprig_wgpu::{Renderer, headless_device, wgpu};

/// Channel differences up to this are rounding: the GPU blends in 8 bits per draw, the CPU in `f32`.
const ROUNDING: u8 = 3;
/// The share of pixels allowed to differ by more than rounding (edge pixels where `f32` math lands on the
/// other side of a coverage threshold).
const MAX_OFF: f64 = 0.001;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
}

fn gpu() -> Option<Gpu> {
    let Some((device, queue)) = headless_device() else {
        eprintln!("no GPU adapter: skipping the GPU comparison");
        return None;
    };
    let renderer = Renderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    Some(Gpu {
        device,
        queue,
        renderer,
    })
}

fn out_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("parity");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compare(name: &str, doc: &mut Document, gpu: &mut Gpu, viewport: Viewport, scale: f32) {
    let frame = doc.frame(viewport);
    let cpu = doc.render(&frame, scale);
    let list = frame.display_list.scaled(scale);
    let gpu_image = gpu
        .renderer
        .render_image(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    check(name, &cpu, &gpu_image, scale);
}

fn check(name: &str, cpu: &Image, gpu_image: &Image, scale: f32) {
    assert_eq!(
        (cpu.width, cpu.height),
        (gpu_image.width, gpu_image.height),
        "{name}: size"
    );
    let mut off = 0usize;
    let mut worst = 0u8;
    let mut diff = vec![0u8; cpu.pixels.len()];
    for (i, (a, b)) in cpu.pixels.chunks(4).zip(gpu_image.pixels.chunks(4)).enumerate() {
        let d = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap();
        worst = worst.max(d);
        if d > ROUNDING {
            off += 1;
        }
        let v = (u32::from(d) * 16).min(255) as u8;
        diff[i * 4..i * 4 + 4].copy_from_slice(&[v, v, v, 255]);
    }
    let total = (cpu.width * cpu.height) as usize;
    let share = off as f64 / total as f64;
    eprintln!(
        "{name} @{scale}x: {}x{}, {off} of {total} pixels off by more than {ROUNDING} ({:.4}%), worst {worst}",
        cpu.width,
        cpu.height,
        share * 100.0
    );
    // SPRIG_PARITY_IMAGES=1 keeps the images of passing pages too.
    if share > MAX_OFF || std::env::var_os("SPRIG_PARITY_IMAGES").is_some() {
        let dir = out_dir();
        save(&dir.join(format!("{name}-{scale}x-cpu.png")), cpu);
        save(&dir.join(format!("{name}-{scale}x-gpu.png")), gpu_image);
        save(
            &dir.join(format!("{name}-{scale}x-diff.png")),
            &Image {
                width: cpu.width,
                height: cpu.height,
                pixels: diff,
            },
        );
    }
    if share > MAX_OFF {
        panic!(
            "{name}: {:.3}% of pixels differ from the CPU reference (images in {})",
            share * 100.0,
            out_dir().display()
        );
    }
}

fn save(path: &Path, image: &Image) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png_encoder(file, image);
    enc.write_image_data(&image.pixels).unwrap();
}

fn png_encoder(file: std::fs::File, image: &Image) -> png::Writer<std::io::BufWriter<std::fs::File>> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap()
}

#[test]
fn examples_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut pages: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    pages.sort();
    assert!(!pages.is_empty());
    for page in pages {
        let name = page.file_stem().unwrap().to_string_lossy().into_owned();
        let mut doc = Document::open(&page).unwrap();
        let viewport = Viewport {
            width: 1000.0,
            height: 750.0,
            auto_height: true,
        };
        // Each document numbers its fonts afresh, so one's font may be another's number.
        gpu.renderer.forget_glyphs();
        compare(&name, &mut doc, &mut gpu, viewport, 1.0);
        compare(&name, &mut doc, &mut gpu, viewport, 2.0);
    }
}

const FEATURES: &str = r#"<html><head><style>
body { margin: 0; padding: 16px; background: #f4f1ea; font-family: inter; display: grid;
       grid-template-columns: repeat(4, 1fr); gap: 14px; }
.tile { height: 90px; border-radius: 12px; background: #fff; padding: 8px; font-size: 13px; }
.round { border-radius: 30px 6px 18px 0; background: #3a6ea5; color: white; }
.linear { background: linear-gradient(135deg, #ff7a59, #ffd166 60%, #06d6a0); }
.radial { background: radial-gradient(circle at 30% 40%, #fff 0%, #8ecae6 40%, #023047 100%); }
.stripes { background: repeating-linear-gradient(30deg, #264653 4px, #e9c46a 9px, #264653 14px); }
.rings { background: repeating-radial-gradient(circle at 40% 60%, #fff 0 3px, #e76f51 3px 7px, #fff 11px),
         linear-gradient(rgba(0, 0, 80, 0.4), transparent); }
.border { border: 3px solid #222; border-left-color: #e63946; border-top-width: 7px; border-radius: 14px; }
.dashed { border: 2px dashed #555; border-radius: 0; }
.conic { background: conic-gradient(from 30deg at 30% 60%, #e63946, #ffb703 120deg, #219ebc 0.6turn, #e63946),
         repeating-conic-gradient(#0002 0 15deg, #0000 0 30deg) center / 24px 24px; }
.dotted { border: 3px dotted #2a9d8f; border-radius: 0; border-left: 5px dotted #e76f51; outline: 2px dotted #264653; outline-offset: 2px; }
.mixed { border-width: 4px 1px 6px 10px; border-style: solid dashed solid dashed;
         border-color: #2a9d8f #e9c46a #f4a261 #264653; }
.shadow { box-shadow: 0 6px 18px rgba(0, 0, 0, 0.35), 0 0 0 3px #ffb703; }
.inset { box-shadow: inset 4px 6px 12px rgba(20, 40, 120, 0.6); background: #e0ecff; }
.faded { opacity: 0.5; background: #6a4c93; color: #fff; }
.nested { opacity: 0.7; background: #1d3557; padding: 10px; }
.nested div { opacity: 0.6; background: #e63946; height: 40px; border-radius: 8px; }
.clip { overflow: hidden; border-radius: 24px; background: #ccc; padding: 0; }
.clip div { width: 200px; height: 200px; background: linear-gradient(45deg, #000, #fff); }
.text { font-size: 15px; line-height: 1.3; }
.big { font-size: 34px; font-weight: 800; letter-spacing: 0; }
.serif { font-style: italic; font-weight: 300; }
.tiny { font-size: 9px; }
.decos { font-size: 16px; line-height: 1.4; }
.decos b { text-decoration: underline double #e63946; font-weight: 400; }
.decos i { text-decoration: underline dotted #264653; font-style: normal; }
.decos s { text-decoration: line-through dashed #2a9d8f; }
.decos u { text-decoration: underline wavy #6a4c93; }
.grid { background: linear-gradient(#0000 7px, #8ecae6 7px) 3px 2px / 9px 9px, linear-gradient(90deg, #0000 7px, #219ebc 7px) 0 0 / 9px 9px #fff; border: 2px solid #023047; }
.dots { background: radial-gradient(circle closest-side, #fb8500 80%, #0000) center / 14px 11px round, linear-gradient(45deg, #ffb703, #fff) center / 40px 30px repeat-y; }
</style></head><body>
<div class="tile decos"><b>double</b> <i>dotted</i><br><s>dashed</s> <u>wavy</u></div>
<div class="tile grid"></div>
<div class="tile dots"></div>
<div class="tile round">Rounded <b>bold</b> corners</div>
<div class="tile linear"></div>
<div class="tile radial"></div>
<div class="tile stripes"></div>
<div class="tile rings"></div>
<div class="tile border">Borders per side</div>
<div class="tile dashed">Dashed</div>
<div class="tile conic"></div>
<div class="tile dotted">Dotted</div>
<div class="tile mixed">Mixed sides</div>
<div class="tile shadow">Shadow and ring</div>
<div class="tile inset">Inset shadow</div>
<div class="tile faded">Half <i>opacity</i></div>
<div class="tile nested"><div></div></div>
<div class="tile clip"><div></div></div>
<div class="tile text">Body text wraps across lines, with <code>code</code> and <i>italic</i> runs.</div>
<div class="tile big">Aa 42</div>
<div class="tile serif">Light italic: the quick brown fox</div>
<div class="tile tiny">Tiny text at nine pixels, which is hard to keep crisp.</div>
<div class="tile">Plain</div>
</body></html>"#;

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

#[test]
fn every_item_kind_matches_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("features.html", FEATURES);
    let errors: Vec<_> = doc
        .diagnostics()
        .into_iter()
        .filter(|d| d.severity == sprig_document::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{}", doc.render_diagnostics(&errors));
    let viewport = Viewport {
        width: 900.0,
        height: 600.0,
        auto_height: true,
    };
    compare("features", &mut doc, &mut gpu, viewport, 1.0);
    compare("features", &mut doc, &mut gpu, viewport, 1.5);
    compare("features", &mut doc, &mut gpu, viewport, 2.0);
}

const VECTORS: &str = r##"<html><head><style>
body { margin: 0; padding: 10px; background: #f4f1ea; font-size: 14px }
svg { margin: 4px; background: white }
.big { width: 260px }
.tint { color: #3a6 }
</style></head><body>
<svg class="big" viewBox="0 0 130 60">
  <rect x="5" y="5" width="50" height="30" rx="6" fill="#48c" stroke="#123" stroke-width="2"/>
  <circle cx="80" cy="20" r="14" fill="rgba(200, 40, 40, 0.6)"/>
  <ellipse cx="110" cy="20" rx="14" ry="8" fill="none" stroke="#a52" stroke-width="3"/>
  <path d="M5 45 Q20 35 35 45 T65 45" fill="none" stroke="#264" stroke-width="2.5" stroke-linecap="round"/>
  <path d="M70 40 l10 15 l10 -15 l10 15" fill="none" stroke="#000" stroke-width="3" stroke-linejoin="miter"/>
  <path d="M105 40 l8 15 l8 -15" fill="none" stroke="#06c" stroke-width="3" stroke-linejoin="round"
        stroke-linecap="square"/>
  <polyline points="5 55 15 50 25 57" fill="none" stroke="#909" stroke-width="2" stroke-linejoin="bevel"/>
</svg>
<svg width="120" height="120" viewBox="-60 -60 120 120" class="tint">
  <path fill-rule="evenodd" fill="currentColor"
        d="M-50 0 A50 50 0 1 0 50 0 A50 50 0 1 0 -50 0 Z M-25 0 A25 25 0 1 1 25 0 A25 25 0 1 1 -25 0 Z"/>
  <g transform="rotate(30) skewX(10)" opacity="0.7">
    <rect x="-40" y="-6" width="80" height="12" fill="#f80"/>
  </g>
  <polygon points="0,-58 8,-44 -8,-44" fill="#222"/>
</svg>
<svg width="80" height="40" viewBox="0 0 10 10" preserveAspectRatio="xMinYMid slice">
  <circle cx="5" cy="5" r="5" fill="#c3c"/>
</svg>
<svg width="60" height="60" style="overflow: visible"><circle cx="50" cy="50" r="20" fill="#0aa"/></svg>
<svg width="160" height="60" viewBox="0 0 80 30">
  <circle cx="15" cy="15" r="11" fill="none" stroke="#c40" stroke-width="3" stroke-dasharray="5 3"/>
  <path d="M32 5 H75 V25 H32 Z" fill="none" stroke="#048" stroke-width="2" stroke-dasharray="6,2,1,2"
        stroke-dashoffset="3" stroke-linejoin="round"/>
  <line x1="36" y1="15" x2="72" y2="15" stroke="#262" stroke-width="3" stroke-linecap="round"
        style="stroke-dasharray: 0 6"/>
</svg>
<svg width="200" height="80" viewBox="0 0 100 40" style="transform: rotate(6deg)">
  <defs>
    <linearGradient id="sun">
      <stop offset="0" stop-color="#f30"/>
      <stop offset="60%" stop-color="#fc0" stop-opacity="0.8"/>
      <stop offset="1" stop-color="#3a6"/>
    </linearGradient>
    <linearGradient id="stripes" href="#sun" x2="0.25" spreadMethod="reflect" gradientTransform="rotate(30)"/>
    <radialGradient id="glow" gradientUnits="userSpaceOnUse" cx="75" cy="20" r="18" fx="68" fy="14">
      <stop offset="0" stop-color="white"/>
      <stop offset="1" stop-color="#36c"/>
    </radialGradient>
    <radialGradient id="rings" href="#glow" spreadMethod="repeat" r="6" fx="73" fy="19"/>
  </defs>
  <rect x="2" y="2" width="40" height="16" rx="3" fill="url(#sun)"/>
  <rect x="2" y="22" width="40" height="16" fill="url(#stripes)" stroke="url(#sun)" stroke-width="1.5"/>
  <circle cx="75" cy="20" r="18" fill="url(#glow)"/>
  <circle cx="75" cy="20" r="8" fill="url(#rings)" fill-opacity="0.7"/>
  <rect x="48" y="30" width="6" height="6" fill="url(#missing) #909"/>
</svg>
</body></html>"##;

#[test]
fn vector_drawings_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("vectors.html", VECTORS);
    let viewport = Viewport {
        width: 600.0,
        height: 400.0,
        auto_height: true,
    };
    compare("vectors", &mut doc, &mut gpu, viewport, 1.0);
    compare("vectors", &mut doc, &mut gpu, viewport, 1.5);
    compare("vectors", &mut doc, &mut gpu, viewport, 2.0);
}

const TRANSFORMS: &str = r##"<html><head><style>
body { margin: 0; padding: 16px; background: #f4f1ea; font-family: inter; font-size: 14px }
.card { width: 150px; margin: 14px; padding: 10px; background: #fff; border: 2px solid #345;
        border-radius: 8px; box-shadow: 0 3px 8px rgba(0, 0, 0, 0.3) }
.turn { transform: rotate(12deg) }
.big { transform: scale(1.4, 0.8); transform-origin: left top }
.lean { transform: skewX(-15deg) translate(6.5px, 0.25px); background: linear-gradient(90deg, #fd8, #8df) }
.moved { transform: translate(30px, 3.5px) }
.dash { border: 3px dashed #a33 }
.inset { box-shadow: inset 0 0 6px rgba(0, 0, 80, 0.6) }
.clip { overflow: hidden; height: 30px; border-radius: 10px }
.ring { width: 60px; height: 60px; border-radius: 50%; background: radial-gradient(#fa0, #a20) }
.fade { opacity: 0.6 }
svg { width: 40px; color: #283 }
</style></head><body>
<div class="card turn">Turned <b>card</b> with text
  <div class="card moved" style="width: 60px; transform: rotate(-30deg) translateX(4px)">nested</div>
</div>
<div class="card big dash">Scaled from the corner</div>
<div class="card lean inset">Leaning gradient</div>
<div class="card moved">Moved by fractions</div>
<div class="card turn clip"><div style="height: 80px; background: #39c">clipped inside</div></div>
<div class="ring" style="transform: rotate(45deg) scale(0.75)"></div>
<div class="card fade" style="transform: rotate(-6deg)">A layer, turned
  <svg viewBox="0 0 24 24"><path d="M4 4L20 12L4 20Z" fill="currentColor"/></svg></div>
<div class="card" style="transform: matrix(1, 0.2, -0.1, 1, 10, 0)">matrix()</div>
<div class="card" style="transform: scale(0)">gone</div>
</body></html>"##;

#[test]
fn transforms_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("transforms.html", TRANSFORMS);
    let errors: Vec<_> = doc
        .diagnostics()
        .into_iter()
        .filter(|d| d.severity == sprig_document::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{}", doc.render_diagnostics(&errors));
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: true,
    };
    compare("transforms", &mut doc, &mut gpu, viewport, 1.0);
    compare("transforms", &mut doc, &mut gpu, viewport, 1.5);
    compare("transforms", &mut doc, &mut gpu, viewport, 2.0);
}

const CANVASES: &str = r#"<html><head><style>
body { margin: 0; padding: 10px; background: #f4f1ea; font-family: inter; font-size: 14px }
.panel { padding: 2px }
.view { width: 200px; height: 120px; background: #333; border: 3px solid #222; padding: 4px }
.hud { position: absolute; left: 20px; top: 20px; background: rgba(255, 255, 255, 0.7); padding: 4px;
       border-radius: 4px }
.moved { margin-left: 9px }
.round { width: 90px; height: 90px; border-radius: 50%; background: #333; margin-top: 8px }
.fade { opacity: 0.6; margin-top: 8px }
.clip { overflow: hidden; border-radius: 16px; width: 150px; height: 60px; margin-top: 8px }
.clip canvas { width: 300px; height: 100px }
</style></head><body>
<div class="panel" id="panel"><canvas class="view" id="v">fallback text</canvas><div class="hud">HUD over the view</div></div>
<canvas class="round" id="r"></canvas>
<div class="fade"><canvas id="f" style="width: 120px; height: 40px"></canvas></div>
<div class="clip"><canvas id="c"></canvas></div>
</body></html>"#;

/// What the test host draws at page pixel (x, y) of canvas `node`: a pattern, so a canvas drawn a pixel off
/// shows.
fn host_pixel(node: u32, x: u32, y: u32) -> [u8; 4] {
    [(x * 7 % 256) as u8, (y * 5 % 256) as u8, (node * 40 % 256) as u8, 255]
}

/// The CPU reference with the test host.
fn cpu_with_host(doc: &mut Document, scale: f32) -> Image {
    let list = doc.current().unwrap().display_list.scaled(scale);
    sprig_paint::cpu::render_with(&list, doc.engine_mut(), &mut |slot| {
        let (x0, y0, w, h) = slot.region;
        let node = slot.node.index() as u32;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                pixels.extend_from_slice(&host_pixel(node, x, y));
            }
        }
        Some(Image {
            width: w,
            height: h,
            pixels,
        })
    })
}

/// The GPU renderer with the test host, which copies its pattern into each canvas's scissor.
fn gpu_with_host(gpu: &mut Gpu, size: (u32, u32), canvases: &mut usize) -> Image {
    let device = &gpu.device;
    gpu.renderer.capture_with(device, &gpu.queue, size, |draw, encoder| {
        *canvases += 1;
        let [sx, sy, w, h] = draw.scissor;
        let node = draw.node.index() as u32;
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut data = vec![0u8; (row * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (sx + x + draw.origin.0 as u32, sy + y + draw.origin.1 as u32);
                let at = (y * row + x * 4) as usize;
                // Targets hold premultiplied color; the pattern is opaque.
                data[at..at + 4].copy_from_slice(&host_pixel(node, px, py));
            }
        }
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("test host"),
                contents: &data,
                usage: wgpu::BufferUsages::COPY_SRC,
            },
        );
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: draw.target.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d { x: sx, y: sy, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    })
}

/// The host draws into canvases between Sprig's drawing: over what's under them, under what's over them,
/// inside layers and rounded clips, and where they moved to after a patch.
#[test]
fn host_canvases_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("canvases.html", CANVASES);
    let viewport = Viewport {
        width: 320.0,
        height: 240.0,
        auto_height: true,
    };
    let scale = 1.5;
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    let size = |list: &sprig_paint::DisplayList| (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
    let mut canvases = 0;
    let gpu_image = gpu_with_host(&mut gpu, size(&list), &mut canvases);
    assert_eq!(canvases, 4, "every canvas is drawn once");
    check("canvases", &cpu_with_host(&mut doc, scale), &gpu_image, scale);

    // The first canvas moves: its slot moves with it, with no upload.
    let panel = doc.element_by_id("panel").unwrap();
    doc.set_class(panel, "moved", true);
    let Damage::Paint(ranges) = doc.update(viewport) else {
        panic!("expected a paint-only update")
    };
    let frame = doc.current().unwrap();
    list.patch_scaled(&frame.display_list, &ranges, scale);
    assert!(
        gpu.renderer
            .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut())
    );
    let gpu_image = gpu_with_host(&mut gpu, size(&list), &mut canvases);
    check("canvases-moved", &cpu_with_host(&mut doc, scale), &gpu_image, scale);
}

/// A Lottie animation (trims, parenting, gradient fills and strokes, dashes, stars) at several moments.
#[test]
fn lottie_frames_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/loader.html");
    let mut doc = Document::open(&page).unwrap();
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let viewport = Viewport {
        width: 900.0,
        height: 400.0,
        auto_height: true,
    };
    for (i, t) in [0.0, 0.37, 0.9, 1.6].into_iter().enumerate() {
        doc.set_time(t);
        compare(&format!("lottie{i}"), &mut doc, &mut gpu, viewport, 1.0);
        compare(&format!("lottie{i}"), &mut doc, &mut gpu, viewport, 1.5);
    }
}

/// Svg text: anchored and baseline-shifted runs, tspans that move, in a symbol, italic, as glyph runs and (in a
/// gradient, outlined, turned, clipped) as outlines, at two scales.
#[test]
fn svg_text_matches_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/text.html");
    let mut doc = Document::open(&page).unwrap();
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let viewport = Viewport {
        width: 1100.0,
        height: 500.0,
        auto_height: true,
    };
    compare("text", &mut doc, &mut gpu, viewport, 1.0);
    compare("text", &mut doc, &mut gpu, viewport, 2.0);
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

/// Isolated layers in layers, and masks beside them: the layers at each depth share a texture, each in its own
/// rectangle, and every one composites from where it is in it. Not isolated, the same page fades what it draws
/// with no layers but the masks', and a mask inside a fade isn't faded twice.
#[test]
fn layers_sharing_textures_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let page = r##"<html><head><style>
        body { margin: 0; background: white; font-size: 13px }
        .row { display: flex; gap: 6px; padding: 6px }
        .fade { opacity: 0.7; padding: 6px; background: #36c; border-radius: 8px }
        .fade .fade { opacity: 0.6; background: #c63 }
        .fade .fade .fade { opacity: 0.5; background: #3a3 }
        .masked { width: 70px; height: 50px; background: linear-gradient(90deg, #f0c, #0cf);
                  mask-image: linear-gradient(180deg, black, transparent) }
    </style></head><body>
        <div class="row">
            <div class="fade">A<div class="fade">B<div class="fade">C</div></div></div>
            <div class="fade">D<div class="fade">E</div></div>
            <div class="masked"></div><div class="masked"></div>
            <div class="fade"><div class="masked"></div></div>
        </div>
        <div class="row"><div class="fade">F</div><div class="fade">G<div class="fade">H</div></div></div>
    </body></html>"##;
    let viewport = Viewport {
        width: 400.0,
        height: 160.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("faded.html", page);
    compare("faded", &mut doc, &mut gpu, viewport, 1.0);
    compare("faded", &mut doc, &mut gpu, viewport, 1.5);
    assert_eq!(
        gpu.renderer.core().targets().len(),
        1,
        "only the masks' layers, which share a texture"
    );
    let html = page.replace("border-radius: 8px }", "border-radius: 8px; isolation: isolate }");
    let mut doc = Document::from_html("shared.html", &html);
    compare("shared", &mut doc, &mut gpu, viewport, 1.0);
    compare("shared", &mut doc, &mut gpu, viewport, 1.5);
    let core = gpu.renderer.core();
    assert!(
        core.targets().len() >= 3,
        "a texture for each depth: {:?}",
        core.targets()
    );
    assert!(
        core.passes().len() > core.targets().len() + 4,
        "layers share textures: {} passes, {} targets",
        core.passes().len(),
        core.targets().len()
    );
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

const IMAGES: &str = r#"<html><head><style>
body { margin: 0; padding: 6px; background: #f4f1ea }
img { margin: 3px }
.big { width: 120px }
.pix { width: 96px; image-rendering: pixelated }
.small { width: 10px }
.cover { width: 80px; height: 80px; object-fit: cover; border-radius: 20px }
.contain { width: 80px; height: 80px; object-fit: contain; object-position: left top; background: #ccd }
.none { width: 30px; height: 30px; object-fit: none; object-position: 30% 70% }
.fade { opacity: 0.5 }
.tilt { width: 60px; transform: rotate(25deg) scale(1.3) }
.ring { width: 70px; height: 50px; border: 4px solid #345; padding: 3px; border-radius: 12px }
</style></head><body>
<img src="p.png"><img class="big" src="p.png"><img class="pix" src="p.png"><img class="small" src="p.png">
<img class="cover" src="p.png"><img class="contain" src="p.png"><img class="none" src="p.png">
<img class="fade" src="p.png"><img class="tilt" src="p.png"><img class="ring" src="p.png">
<img src="large.png" style="width: 75px">
</body></html>"#;

/// A `w` by `h` image that changes at every texel, with an edge that fades out.
fn pattern(w: u32, h: u32) -> std::sync::Arc<sprig_document::sprig_image::Image> {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if x + 2 >= w { 96 } else { 255 };
            px.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x ^ y) * 37 % 256) as u8, a]);
        }
    }
    std::sync::Arc::new(sprig_document::sprig_image::Image::from_rgba8(w, h, px).unwrap())
}

#[test]
fn images_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("images.html", IMAGES);
    doc.set_image("p.png", pattern(24, 16));
    // Drawn small, it's drawn from a smaller level.
    doc.set_image("large.png", pattern(300, 200));
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: true,
    };
    for scale in [1.0, 1.5, 2.0] {
        compare("images", &mut doc, &mut gpu, viewport, scale);
    }
}
