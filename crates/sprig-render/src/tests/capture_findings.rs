use super::*;
use crate::capture::*;

const VIEW: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    auto_height: false,
};

/// Captures the frame after `frames` updates of `html`, `change` run before each update after the first.
fn capture_after(html: &str, frames: usize, mut change: impl FnMut(&mut Document, usize)) -> FrameCapture {
    let mut doc = Document::from_html("page.html", html);
    for i in 0..frames.saturating_sub(1) {
        if i > 0 {
            change(&mut doc, i);
        }
        doc.set_time(i as f64 / 60.0);
        doc.update(VIEW);
    }
    if frames > 1 {
        change(&mut doc, frames - 1);
    }
    doc.set_time(frames as f64 / 60.0);
    FrameCapture::next_frame(&mut doc, VIEW, 1.0)
}

fn kinds(capture: &FrameCapture) -> Vec<FindingKind> {
    capture.findings().iter().map(|f| f.kind).collect()
}

fn found(capture: &FrameCapture, kind: FindingKind) -> Finding {
    let findings = capture.findings();
    findings
        .iter()
        .find(|f| f.kind == kind)
        .cloned()
        .unwrap_or_else(|| panic!("no {} finding in {findings:#?}", kind.name()))
}

fn labels(capture: &FrameCapture, f: &Finding) -> Vec<String> {
    f.elements
        .iter()
        .map(|&e| capture.page.elements[e as usize].label.clone())
        .collect()
}

/// A page with nothing to find: boxes side by side, text, a rounded clip that trims its child.
const CLEAN: &str = r#"<style>
    body { margin: 0; background: white; font: 14px sans-serif }
    .row { display: flex; gap: 8px; padding: 8px }
    .card { width: 100px; height: 60px; background: #ddeeff; border: 1px solid #89a }
    .round { width: 80px; height: 80px; border-radius: 40px; overflow: hidden }
    .round div { width: 80px; height: 80px; background: teal }
    </style><div class="row"><div class="card">One</div><div class="card">Two</div>
    <div class="round"><div></div></div></div><p>Some text under them.</p>"#;

#[test]
fn a_clean_page_has_no_findings() {
    let capture = capture_after(CLEAN, 12, |_, _| {});
    assert_eq!(capture.findings(), Vec::new());
}

#[test]
fn a_clip_that_trims_nothing_is_found() {
    // Rounded, so the renderer can't pass it over as plain; its child is clear of the corners. The clip around it,
    // off whole pixels, cuts the child, so the shader tests both.
    let html = r#"<style>body { margin: 0 } #cut { overflow: hidden; width: 150.5px }
        #box { overflow: hidden; border-radius: 8px; padding: 20px;
        width: 300px; height: 200px } #in { width: 200px; height: 100px; background: red }</style>
        <div id="cut"><div id="box"><div id="in"></div></div></div>"#;
    let capture = capture_after(html, 1, |_, _| {});
    let f = found(&capture, FindingKind::IdleClip);
    assert_eq!(labels(&capture, &f), ["div#box"]);
    assert!(f.gpu >= 130.0 * 100.0 * CLIP_TEST_WEIGHT, "{f:?}");
    // A clip that trims its child isn't.
    let trims = html.replace("height: 100px", "height: 400px");
    assert!(!kinds(&capture_after(&trims, 1, |_, _| {})).contains(&FindingKind::IdleClip));
    // Nor one the shader doesn't test for it: every clip around the child holds it whole.
    let held = capture_after(&html.replace("150.5px", "400.5px"), 1, |_, _| {});
    assert!(!kinds(&held).contains(&FindingKind::IdleClip), "{:#?}", held.findings());
    let red = held
        .table
        .draws
        .iter()
        .find(|d| d.color == 0xff0000ff)
        .expect("the child's fill");
    assert_eq!((red.clip_depth, red.trimming), (0, 0), "{red:?}");
    // Nor one the renderer already passes over: square, on whole pixels.
    let plain = html.replace("border-radius: 8px; ", "");
    let capture = capture_after(&plain, 1, |_, _| {});
    assert!(
        capture.table.clips.iter().any(|c| c.kind == ClipKind::Plain),
        "{:?}",
        capture.table.clips
    );
    assert!(
        !kinds(&capture).contains(&FindingKind::IdleClip),
        "{:#?}",
        capture.findings()
    );
}

#[test]
fn a_draw_hidden_under_an_opaque_one_is_found() {
    // Too small an occluder for the renderer to leave what's under it out.
    let html = r#"<style>body { margin: 0 } div { position: absolute; top: 0; left: 0 }
        #under { width: 100px; height: 100px; background: red }
        #over { width: 120px; height: 120px; background: blue }</style><div id="under"></div><div id="over"></div>"#;
    let capture = capture_after(html, 1, |_, _| {});
    let f = found(&capture, FindingKind::Covered);
    assert_eq!(labels(&capture, &f), ["div#under", "div#over"]);
    assert_eq!(f.gpu, 100.0 * 100.0);
    assert!(f.draws.len() == 2, "{f:?}");
    // A big one the renderer hides it under already: it costs nothing, and isn't found.
    let big = html.replace("width: 120px; height: 120px", "width: 200px; height: 200px");
    let capture = capture_after(&big, 1, |_, _| {});
    assert!(
        !kinds(&capture).contains(&FindingKind::Covered),
        "{:#?}",
        capture.findings()
    );
    assert!(
        capture
            .table
            .draws
            .iter()
            .any(|d| d.left_out == LeftOut::Hidden && d.cost() == 0.0),
        "{:#?}",
        capture.table.draws
    );
}

#[test]
fn a_layer_drawn_again_unchanged_is_found() {
    // A canvas in the group: the renderer can't keep its layer.
    let html = r#"<style>body { margin: 0 } #group { isolation: isolate; opacity: 0.5; width: 300px }
        #group div { height: 100px; background: red } canvas { width: 50px; height: 50px }</style>
        <div id="group"><div id="in"></div><canvas></canvas></div>"#;
    let capture = capture_after(html, 3, |_, _| {});
    let f = found(&capture, FindingKind::UnchangedLayer);
    assert_eq!(labels(&capture, &f), ["div#group"]);
    assert!(f.detail.contains("holds a canvas"), "{}", f.detail);
    // Not when what's in it changes.
    let mut doc = Document::from_html("page.html", html);
    doc.update(VIEW);
    let inner = doc.element_by_id("in").unwrap();
    doc.set_attr(inner, "style", Some("background: green"));
    let capture = FrameCapture::next_frame(&mut doc, VIEW, 1.0);
    assert!(
        !kinds(&capture).contains(&FindingKind::UnchangedLayer),
        "{:#?}",
        capture.findings()
    );
    // Nor when the renderer keeps the layer: then its draws cost nothing.
    let kept = html.replace("<canvas></canvas>", "<div></div>");
    let capture = capture_after(&kept, 3, |_, _| {});
    assert!(
        !kinds(&capture).contains(&FindingKind::UnchangedLayer),
        "{:#?}",
        capture.findings()
    );
    assert!(
        capture.table.passes.iter().any(|p| p.kept),
        "{:?}",
        capture.table.passes
    );
    assert!(
        capture
            .table
            .draws
            .iter()
            .any(|d| d.left_out == LeftOut::KeptLayer && d.cost() == 0.0)
    );
}

#[test]
fn a_mostly_transparent_full_frame_gradient_is_found() {
    let html = r#"<style>body { margin: 0 } #veil { height: 300px;
        background: linear-gradient(transparent, rgba(0, 0, 0, 0.2)) }</style><div id="veil"></div>"#;
    let capture = capture_after(html, 1, |_, _| {});
    let f = found(&capture, FindingKind::TransparentGradient);
    assert_eq!(labels(&capture, &f), ["div#veil"]);
    // A solid one isn't.
    let solid = html.replace("transparent", "black").replace("0.2", "1");
    assert!(!kinds(&capture_after(&solid, 1, |_, _| {})).contains(&FindingKind::TransparentGradient));
    // Two layers on one element are one finding: one `background` to change.
    let layered = html.replace(
        "linear-gradient(transparent, rgba(0, 0, 0, 0.2))",
        "linear-gradient(transparent, rgba(0, 0, 0, 0.2)), radial-gradient(rgba(0, 0, 0, 0.1), transparent)",
    );
    let capture = capture_after(&layered, 1, |_, _| {});
    let all: Vec<_> = capture
        .findings()
        .into_iter()
        .filter(|f| f.kind == FindingKind::TransparentGradient)
        .collect();
    assert_eq!(all.len(), 1, "{all:#?}");
    assert_eq!(all[0].draws.len(), 2, "{all:#?}");
    assert!(all[0].detail.contains("2 gradient layers"), "{}", all[0].detail);
}

#[test]
fn a_projected_layer_drawn_again_unchanged_asks_about_its_3d_transform() {
    // A canvas in a 3D transform makes it a layer, projected, which the renderer can't keep.
    let html = r#"<style>body { margin: 0 } #floor { width: 300px; height: 200px; background: red;
        transform: perspective(400px) rotateX(50deg) } canvas { width: 50px; height: 50px }</style>
        <div id="floor"><canvas></canvas></div>"#;
    let capture = capture_after(html, 3, |_, _| {});
    let f = found(&capture, FindingKind::UnchangedLayer);
    assert_eq!(labels(&capture, &f), ["div#floor"]);
    assert!(
        f.title.starts_with("Check `div#floor` needs its 3D transform"),
        "{}",
        f.title
    );
    // Without one, it's drawn straight into the frame: nothing to find.
    let flat = html.replace("<canvas></canvas>", "");
    assert!(!kinds(&capture_after(&flat, 3, |_, _| {})).contains(&FindingKind::UnchangedLayer));
}

#[test]
fn a_huge_shadow_is_found() {
    let html = r#"<style>body { margin: 0 } #dot { margin: 130px 180px; width: 40px; height: 40px;
        background: white; box-shadow: 0 0 240px black }</style><div id="dot"></div>"#;
    let capture = capture_after(html, 1, |_, _| {});
    let f = found(&capture, FindingKind::HugeShadow);
    assert_eq!(labels(&capture, &f), ["div#dot"]);
    // A tight one isn't.
    let tight = html.replace("240px", "4px");
    assert!(!kinds(&capture_after(&tight, 1, |_, _| {})).contains(&FindingKind::HugeShadow));
}

#[test]
fn a_full_rebuild_says_why() {
    let html = r#"<style>body { margin: 0 } p { font-size: 4vw }</style><p>Grows with the window</p>"#;
    let mut doc = Document::from_html("page.html", html);
    doc.update(VIEW);
    let capture = FrameCapture::next_frame(&mut doc, Viewport { width: 300.0, ..VIEW }, 1.0);
    let f = found(&capture, FindingKind::FullRebuild);
    assert!(
        f.detail.contains(sprig_document::Fallback::ViewportResized.why()),
        "{f:?}"
    );
    assert!(f.title.contains("this frame"), "{f:?}");
}

#[test]
fn text_laid_out_every_frame_is_found() {
    let html = r#"<style>body { margin: 0 }</style><p id="clock">0</p>"#;
    let capture = capture_after(html, 12, |doc, i| {
        let p = doc.element_by_id("clock").unwrap();
        doc.set_text(p, &i.to_string());
    });
    let f = found(&capture, FindingKind::TextReshaped);
    assert_eq!(labels(&capture, &f), ["p#clock"]);
}

#[test]
fn a_region_shaded_many_times_is_found() {
    let html = r#"<style>body { margin: 0 } div { position: absolute; left: 0; top: 0; width: 128px;
        height: 128px; background: rgba(255, 0, 0, 0.1) }</style>"#
        .to_string()
        + &"<div></div>".repeat(8);
    let capture = capture_after(&html, 1, |_, _| {});
    let f = found(&capture, FindingKind::Overdraw);
    assert!(f.title.contains("128x128 px at (0, 0)"), "{f:?}");
    assert!(f.draws.len() >= 8, "{f:?}");
}

#[test]
fn findings_come_costliest_first_and_from_a_loaded_capture_too() {
    let html = r#"<style>body { margin: 0 } div { position: absolute; top: 0; left: 0 }
        #under { width: 100px; height: 100px; background: red }
        #over { width: 120px; height: 120px; background: blue }
        #dot { left: 180px; top: 130px; width: 40px; height: 40px; box-shadow: 0 0 240px black }
        </style><div id="under"></div><div id="over"></div><div id="dot"></div>"#;
    let capture = capture_after(html, 1, |_, _| {});
    let findings = capture.findings();
    assert!(findings.len() >= 2, "{findings:#?}");
    assert!(findings.windows(2).all(|w| w[0].estimate_us() >= w[1].estimate_us()));
    let loaded = FrameCapture::load(&capture.save()).unwrap();
    assert_eq!(loaded.findings(), findings);
}
