//! The selftest: Sprig's test pages drawn by Unreal's GPU, through the plugin's render-graph backend, and compared
//! pixel by pixel with Sprig's CPU renderer, the reference every renderer is held to. A frame passes when no
//! channel of more than [`MAX_OFF`] of its pixels differs by more than [`ROUNDING`], as Sprig's own wgpu tests
//! hold it.

use std::fmt::Write as _;

use sprig::{Damage, Document, Image, NodeId, User, Viewport};

use crate::ViewBase;
use crate::frame::Surface;

/// Channel differences up to this are rounding: the GPU blends in 8 bits per draw, the CPU in `f32`.
pub const ROUNDING: u8 = 3;
/// The share of pixels allowed to differ by more than rounding.
pub const MAX_OFF: f64 = 0.001;

/// The render-target slots the selftest draws in; slot 0 is the page on screen.
const FIRST_SLOT: i32 = 100;

/// Text, gradients, borders, shadows, opacity, clips (from Sprig's crates/sprig-wgpu/tests/parity.rs).
const FEATURES: &str = r#"<html><head><style>
body { margin: 0; padding: 16px; background: #f4f1ea; font-family: inter; display: grid;
       grid-template-columns: repeat(4, 1fr); gap: 14px; }
.tile { height: 90px; border-radius: 12px; background: #fff; padding: 8px; font-size: 13px; }
.round { border-radius: 30px 6px 18px 0; background: #3a6ea5; color: white; }
.linear { background: linear-gradient(135deg, #ff7a59, #ffd166 60%, #06d6a0); }
.radial { background: radial-gradient(circle at 30% 40%, #fff 0%, #8ecae6 40%, #023047 100%); }
.stripes { background: repeating-linear-gradient(30deg, #264653 4px, #e9c46a 9px, #264653 14px); }
.conic { background: conic-gradient(from 30deg at 30% 60%, #e63946, #ffb703 120deg, #219ebc 0.6turn, #e63946); }
.border { border: 3px solid #222; border-left-color: #e63946; border-top-width: 7px; border-radius: 14px; }
.dashed { border: 2px dashed #555; border-radius: 0; }
.shadow { box-shadow: 0 6px 18px rgba(0, 0, 0, 0.35), 0 0 0 3px #ffb703; }
.inset { box-shadow: inset 4px 6px 12px rgba(20, 40, 120, 0.6); background: #e0ecff; }
.faded { opacity: 0.5; background: #6a4c93; color: #fff; }
.nested { opacity: 0.7; background: #1d3557; padding: 10px; }
.nested div { opacity: 0.6; background: #e63946; height: 40px; border-radius: 8px; }
.layer { isolation: isolate; opacity: 0.6; background: #2a9d8f; color: #fff; }
.clip { overflow: hidden; border-radius: 24px; background: #ccc; padding: 0; }
.clip div { width: 200px; height: 200px; background: linear-gradient(45deg, #000, #fff); }
.turn { transform: rotate(-8deg) scale(0.9); background: #ffd; border: 2px solid #e76f51; }
.text { font-size: 15px; line-height: 1.3; }
.big { font-size: 34px; font-weight: 800; }
.serif { font-style: italic; font-weight: 300; }
.tiny { font-size: 9px; }
.decos u { text-decoration: underline wavy #6a4c93; }
</style></head><body>
<div class="tile round">Rounded <b>bold</b> corners</div>
<div class="tile linear"></div>
<div class="tile radial"></div>
<div class="tile stripes"></div>
<div class="tile conic"></div>
<div class="tile border">Borders per side</div>
<div class="tile dashed">Dashed</div>
<div class="tile shadow">Shadow and ring</div>
<div class="tile inset">Inset shadow</div>
<div class="tile faded">Half <i>opacity</i></div>
<div class="tile nested"><div></div></div>
<div class="tile layer">An isolated <b>layer</b></div>
<div class="tile clip"><div></div></div>
<div class="tile turn">Turned and scaled</div>
<div class="tile text">Body text wraps across lines, with <code>code</code> and <i>italic</i> runs.</div>
<div class="tile big">Aa 42</div>
<div class="tile serif">Light italic: the quick brown fox</div>
<div class="tile tiny">Tiny text at nine pixels, which is hard to keep crisp.</div>
<div class="tile decos"><u>wavy</u> underline</div>
<div class="tile">Plain</div>
</body></html>"#;

/// Filters: blurs, drop shadows and color matrices, under clips, transforms and opacity, nested (from Sprig's
/// crates/sprig-wgpu/tests/filters.rs).
const FILTERS: &str = r##"<html><head><style>
body { margin: 0; padding: 12px; background: white; font-family: inter; font-size: 14px }
.row { display: flex; gap: 16px; margin-bottom: 16px; flex-wrap: wrap }
.tile { width: 70px; height: 50px; border-radius: 10px; padding: 6px;
        background: linear-gradient(135deg, #e33, #39e); color: white; border: 2px solid #222 }
.blur { filter: blur(3px) }
.wide { filter: blur(9px) }
.shadow { filter: drop-shadow(4px 6px 3px rgba(0, 0, 0, 0.6)) }
.hard { filter: drop-shadow(-5px 3px 0 #0c0) drop-shadow(3px 3px 2px #00f) }
.gray { filter: grayscale(1) }
.many { filter: sepia(0.6) hue-rotate(90deg) saturate(2) contrast(1.4) brightness(0.9) }
.inv { filter: invert(1) opacity(0.7) }
.mixed { filter: grayscale(0.5) blur(2px) drop-shadow(3px 3px 2px #000) invert(0.2) }
.clip { width: 90px; height: 70px; overflow: hidden; border-radius: 16px; background: #eee }
.turn { transform: rotate(12deg) }
.fade { opacity: 0.5 }
.outer { filter: blur(1.5px); padding: 6px; background: #fd8 }
</style></head><body>
<div class="row">
  <div class="tile blur">Blur</div><div class="tile wide">Wide</div><div class="tile shadow">Shadow</div>
  <div class="tile hard">Two</div>
</div>
<div class="row">
  <div class="tile gray">Gray</div><div class="tile many">Many</div><div class="tile inv">Invert</div>
  <div class="tile mixed">Mixed</div>
</div>
<div class="row">
  <div class="clip"><div class="tile blur">Clipped</div></div>
  <div class="tile turn shadow">Turned</div>
  <div class="fade"><div class="tile blur">Faded</div></div>
  <div class="outer"><div class="tile shadow">Nested</div></div>
</div>
</body></html>"##;

/// Backdrop filters: blurs, a saturate, an invert and a drop-shadow over what's under them, turned, faded and
/// clipped (from Sprig's crates/sprig-wgpu/tests/filters.rs).
const BACKDROPS: &str = r##"<html><head><style>
body { margin: 0; padding: 12px; font-family: inter; font-size: 14px;
       background: repeating-linear-gradient(45deg, #e33 0 10px, #fff 10px 20px, #39e 20px 30px) }
.row { display: flex; gap: 16px; margin-bottom: 16px; flex-wrap: wrap }
.card { position: relative; width: 90px; height: 60px; padding: 4px; background: #fd8 }
.card i { display: block; width: 40px; height: 20px; background: #222; border-radius: 4px }
.glass { position: absolute; left: 20px; top: 15px; width: 60px; height: 40px; border-radius: 10px;
         background: rgba(255, 255, 255, 0.25); border: 1px solid rgba(255, 255, 255, 0.6) }
.blur { backdrop-filter: blur(4px) }
.wide { backdrop-filter: blur(10px) saturate(1.8) }
.inv { backdrop-filter: invert(1) }
.shadow { backdrop-filter: drop-shadow(3px 3px 2px #000) grayscale(1) }
.turn { transform: rotate(10deg) }
.fade { opacity: 0.6 }
.clip { overflow: hidden; border-radius: 14px }
</style></head><body>
<div class="row">
  <div class="card"><i></i>Text<div class="glass blur"></div></div>
  <div class="card"><i></i>Wide<div class="glass wide"></div></div>
  <div class="card"><i></i>Invert<div class="glass inv"></div></div>
  <div class="card"><i></i>Shadow<div class="glass shadow"></div></div>
</div>
<div class="row">
  <div class="card turn"><i></i>Turned<div class="glass blur"></div></div>
  <div class="card"><i></i>Faded<div class="glass blur fade"></div></div>
  <div class="card clip"><i></i>Clipped<div class="glass wide"></div></div>
</div>
</body></html>"##;

/// A page changed frame after frame: each change drawn by patching or splicing what the GPU holds, not by
/// sending it all again.
const CHANGING: &str = r##"<html><head><style>
body { margin: 0; padding: 10px; background: white; font-family: inter; font-size: 14px }
#f { width: 140px; padding: 8px; filter: drop-shadow(3px 4px 3px #0008) blur(1px) }
#f.gray { filter: drop-shadow(3px 4px 3px #0008) grayscale(1) }
i { display: block; height: 20px; margin: 4px; background: #36c; border-radius: 6px }
i:hover { background: linear-gradient(90deg, #c63, #fc6) }
.tilt { margin: 8px; padding: 6px; background: #cdf; border-radius: 4px; transform: rotate(3deg) }
.tilt.on { transform: rotate(-8deg) scale(1.1); background: #fdc }
.clip { width: 80px; height: 22px; margin: 4px; overflow: hidden; white-space: nowrap; background: #ffd }
.layer { isolation: isolate; opacity: 0.7; padding: 6px; background: #2a9d8f; color: white }
.layer.dim { opacity: 0.35 }
#g { position: absolute; left: 70px; top: 24px; width: 90px; height: 44px; border-radius: 12px;
     backdrop-filter: blur(3px) }
#g.inv { backdrop-filter: invert(1) blur(1px) }
</style></head><body>
<div id="f"><i id="a"></i><i></i></div>
<div class="tilt" id="t">Tilted <b>text</b></div>
<div class="clip" id="c">Cut off</div>
<div class="layer" id="l">Layer <b id="n">1</b></div>
<div id="g"></div>
</body></html>"##;

/// One frame compared: its name, size, how far it was off, and what it uploaded.
struct Outcome {
    name: String,
    size: (u32, u32),
    worst: u8,
    off: usize,
    upload: u64,
    /// Where the pixels off are, when some are: the first and last column and row, and the first such pixel's
    /// CPU and GPU colors, premultiplied.
    off_at: Option<OffAt>,
}

struct OffAt {
    bounds: (u32, u32, u32, u32),
    cpu: [u8; 4],
    gpu: [u8; 4],
}

impl Outcome {
    fn passed(&self) -> bool {
        self.off as f64 <= MAX_OFF * f64::from(self.size.0 * self.size.1).max(1.0) && self.size.0 > 0
    }
}

/// Runs the selftest on `base`'s GPU, and compares `live` (the page on screen, its surface, size and scale) too
/// when there is one. Returns one line, `PASS ...` or `FAIL ...`, with each frame's numbers.
pub fn run(base: &impl ViewBase, live: Option<(&mut Document, &mut Surface, (u32, u32), f32)>) -> String {
    let mut outcomes = Vec::new();
    let mut slot = FIRST_SLOT;
    for (name, html, width) in [
        ("features", FEATURES, 640.0),
        ("filters", FILTERS, 460.0),
        ("backdrops", BACKDROPS, 460.0),
    ] {
        for scale in [1.0, 1.5] {
            let mut doc = Document::from_html(&format!("{name}.html"), html);
            let viewport = Viewport {
                width,
                height: 300.0,
                auto_height: true,
            };
            let mut surface = Surface::new();
            outcomes.push(frame(
                base,
                slot,
                &format!("{name}@{scale}x"),
                &mut doc,
                &mut surface,
                viewport,
                scale,
            ));
            base.release_slot(slot);
            slot += 1;
        }
    }
    outcomes.extend(changing(base, slot));
    base.release_slot(slot);
    if let Some((doc, surface, size, scale)) = live {
        outcomes.push(live_frame(base, doc, surface, size, scale));
    }

    let failed: Vec<&Outcome> = outcomes.iter().filter(|o| !o.passed()).collect();
    let mut line = String::from(if failed.is_empty() { "PASS" } else { "FAIL" });
    let worst = outcomes.iter().map(|o| o.worst).max().unwrap_or(0);
    let off = outcomes.iter().map(|o| o.off).sum::<usize>();
    let _ = write!(
        line,
        " {} frames, {} failed; worst channel difference {worst}, {off} pixels off by more than {ROUNDING} in all:",
        outcomes.len(),
        failed.len()
    );
    for o in &outcomes {
        let _ = write!(
            line,
            " {} {}x{} worst {} off {} upload {}B",
            o.name, o.size.0, o.size.1, o.worst, o.off, o.upload
        );
        if let Some(at) = &o.off_at {
            let (x0, y0, x1, y1) = at.bounds;
            let _ = write!(line, " at ({x0},{y0})-({x1},{y1}) cpu {:?} gpu {:?}", at.cpu, at.gpu);
        }
        line.push_str(if o.passed() { ";" } else { " FAILED;" });
    }
    line
}

/// Brings `doc` up to date, draws it into `slot` and compares it with the CPU's drawing.
fn frame(
    base: &impl ViewBase,
    slot: i32,
    name: &str,
    doc: &mut Document,
    surface: &mut Surface,
    viewport: Viewport,
    scale: f32,
) -> Outcome {
    let damage = doc.update(viewport);
    let Some(cpu) = cpu_image(doc, scale) else {
        return failure(name);
    };
    let size = (cpu.width, cpu.height);
    surface.follow(doc, damage, scale, size);
    compare(base, slot, name, surface, &cpu)
}

/// Draws what `surface` holds into `slot` and compares it with `cpu`.
fn compare(base: &impl ViewBase, slot: i32, name: &str, surface: &mut Surface, cpu: &Image) -> Outcome {
    let size = (cpu.width, cpu.height);
    surface.send(base, slot, size);
    let upload = surface.last_upload;
    let gpu = base.read_pixels(slot);
    let (worst, off) = difference(&cpu.pixels, &gpu);
    Outcome {
        name: name.to_string(),
        size,
        worst,
        off,
        upload,
        off_at: if off > 0 && cpu.pixels.len() == gpu.len() {
            off_at(&cpu.pixels, &gpu, cpu.width)
        } else {
            None
        },
    }
}

/// The CPU's drawing of `doc`'s current frame at `scale`: straight-alpha RGBA.
fn cpu_image(doc: &mut Document, scale: f32) -> Option<Image> {
    let frame = doc.current()?.clone();
    Some(doc.render(&frame, scale))
}

fn failure(name: &str) -> Outcome {
    Outcome {
        name: format!("{name} (no frame)"),
        size: (0, 0),
        worst: 255,
        off: usize::MAX / 2,
        upload: 0,
        off_at: None,
    }
}

/// The largest channel difference between `cpu` (straight alpha) and `gpu` (premultiplied, as the GPU blends), and
/// how many pixels differ by more than [`ROUNDING`]. Every pixel of a GPU image of the wrong size is off.
///
/// The two are compared premultiplied, as they reach the screen: a see-through page's faint edges (a shadow's last
/// pixels, of alpha 1 or 2) have colors the rounding of their alpha decides, which straight alpha would magnify
/// up to 255 times. On opaque pixels the two ways agree.
pub fn difference(cpu: &[u8], gpu: &[u8]) -> (u8, usize) {
    if cpu.len() != gpu.len() {
        return (255, cpu.len() / 4);
    }
    let mut worst = 0u8;
    let mut off = 0usize;
    for (a, b) in cpu.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0) {
        let d = pixel_difference(*a, *b);
        worst = worst.max(d);
        off += usize::from(d > ROUNDING);
    }
    (worst, off)
}

/// Where the pixels [`difference`] counts off are, in images `width` pixels wide.
fn off_at(cpu: &[u8], gpu: &[u8], width: u32) -> Option<OffAt> {
    let mut at: Option<OffAt> = None;
    for (i, (a, b)) in cpu.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0).enumerate() {
        if pixel_difference(*a, *b) <= ROUNDING {
            continue;
        }
        let (x, y) = (i as u32 % width, i as u32 / width);
        let at = at.get_or_insert(OffAt {
            bounds: (x, y, x, y),
            cpu: premultiply(*a),
            gpu: *b,
        });
        let (x0, y0, x1, y1) = at.bounds;
        at.bounds = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    at
}

/// The largest channel difference between straight-alpha `cpu` and premultiplied `gpu`.
fn pixel_difference(cpu: [u8; 4], gpu: [u8; 4]) -> u8 {
    let cpu = premultiply(cpu);
    (0..4).map(|c| cpu[c].abs_diff(gpu[c])).max().unwrap_or(0)
}

/// A straight-alpha pixel premultiplied, rounded to nearest.
fn premultiply(p: [u8; 4]) -> [u8; 4] {
    let a = u32::from(p[3]);
    let c = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
    [c(p[0]), c(p[1]), c(p[2]), p[3]]
}

/// [`CHANGING`], changed frame after frame and drawn by patching what the GPU holds, each frame compared.
fn changing(base: &impl ViewBase, slot: i32) -> Vec<Outcome> {
    let mut doc = Document::from_html("changing.html", CHANGING);
    let viewport = Viewport {
        width: 240.0,
        height: 200.0,
        auto_height: false,
    };
    let scale = 1.5;
    let mut surface = Surface::new();
    let mut out = vec![frame(
        base,
        slot,
        "changing@1.5x",
        &mut doc,
        &mut surface,
        viewport,
        scale,
    )];
    let id = |doc: &Document, id: &str| doc.element_by_id(id);
    let (Some(f), Some(a), Some(t), Some(c), Some(l), Some(n), Some(g)) = (
        id(&doc, "f"),
        id(&doc, "a"),
        id(&doc, "t"),
        id(&doc, "c"),
        id(&doc, "l"),
        id(&doc, "n"),
        id(&doc, "g"),
    ) else {
        out.push(failure("changing: elements"));
        return out;
    };
    let text_of = |doc: &Document, node: NodeId| doc.tree().children(node).next();
    let (Some(cut), Some(number)) = (text_of(&doc, c), text_of(&doc, n)) else {
        out.push(failure("changing: text"));
        return out;
    };
    type Step = (&'static str, Box<dyn Fn(&mut Document)>);
    let steps: [Step; 11] = [
        ("hover", Box::new(move |d| d.set_hovered(User::FIRST, Some(a)))),
        ("glass-invert", Box::new(move |d| _ = d.set_class(g, "inv", true))),
        ("gray", Box::new(move |d| _ = d.set_class(f, "gray", true))),
        ("tilt", Box::new(move |d| _ = d.set_class(t, "on", true))),
        ("dim", Box::new(move |d| _ = d.set_class(l, "dim", true))),
        ("cut-text", Box::new(move |d| _ = d.set_text(cut, "WWWWWWW"))),
        ("number", Box::new(move |d| _ = d.set_text(number, "2"))),
        ("leave", Box::new(move |d| d.set_hovered(User::FIRST, None))),
        ("blur", Box::new(move |d| _ = d.set_class(f, "gray", false))),
        ("untilt", Box::new(move |d| _ = d.set_class(t, "on", false))),
        ("glass-blur", Box::new(move |d| _ = d.set_class(g, "inv", false))),
    ];
    for (name, change) in steps {
        change(&mut doc);
        let damage = doc.update(viewport);
        let kind = match &damage {
            Damage::None => "none",
            Damage::Paint(_) => "patched",
            Damage::Splice(_) => "spliced",
            _ => "full",
        };
        let Some(cpu) = cpu_image(&mut doc, scale) else {
            out.push(failure(name));
            continue;
        };
        surface.follow(&mut doc, damage, scale, (cpu.width, cpu.height));
        out.push(compare(
            base,
            slot,
            &format!("changing-{name}({kind})"),
            &mut surface,
            &cpu,
        ));
    }
    out
}

/// The page on screen, drawn once more as it is now, and compared.
fn live_frame(
    base: &impl ViewBase,
    doc: &mut Document,
    surface: &mut Surface,
    size: (u32, u32),
    scale: f32,
) -> Outcome {
    let damage = doc.update(Viewport {
        width: size.0 as f32 / scale,
        height: size.1 as f32 / scale,
        auto_height: false,
    });
    let Some(cpu) = cpu_image(doc, scale) else {
        return failure("live");
    };
    // The view's own slot: its renderer holds what the surface sent before. The CPU draws the page's own size,
    // which a fractional scale may round from the view's.
    surface.follow(doc, damage, scale, (cpu.width, cpu.height));
    compare(base, crate::SHOWN, "live", surface, &cpu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_pixels_compare_with_straight_ones() {
        // Half-covered orange; clear (whatever its color); a faint edge whose straight color is meaningless; and
        // an opaque pixel 4 off in blue.
        let cpu = [200, 100, 50, 128, 255, 255, 255, 0, 255, 255, 255, 1, 10, 20, 30, 255];
        let gpu = [100, 50, 25, 128, 0, 0, 0, 0, 0, 0, 0, 0, 10, 20, 34, 255];
        assert_eq!(difference(&cpu, &gpu), (4, 1));
        assert_eq!(difference(&cpu, &gpu[..8]), (255, 4));
    }
}
