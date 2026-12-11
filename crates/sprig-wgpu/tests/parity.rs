//! The GPU renderer draws what the CPU reference draws: every example page, and a page exercising every kind of
//! display-list item, rendered both ways and compared pixel by pixel.
//!
//! Without a GPU (or a software rasterizer such as lavapipe or WARP) the tests say so and pass.

use std::path::Path;

use sprig_document::{Document, Viewport};

mod common;
use common::*;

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

#[test]
fn short_line_boxes_keep_ink_on_the_gpu() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html(
        "short-lines",
        "<body style='padding:40px;background:white'><div id='text' style='font:32px/8px sans-serif'>Hg<br>Hg</div></body>",
    );
    let viewport = Viewport {
        width: 240.0,
        height: 160.0,
        auto_height: false,
    };
    let node = doc.element_by_id("text").unwrap();
    for color in ["black", "red", "blue"] {
        doc.set_attr(node, "style", Some(&format!("font:32px/8px sans-serif;color:{color}")));
        compare("short-lines", &mut doc, &mut gpu, viewport, 1.0);
        compare("short-lines-scaled", &mut doc, &mut gpu, viewport, 2.0);
    }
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
