//! Clips that hold a draw whole aren't tested for its fragments (paint.wgsl `clips_hold`): a grid of tiles in
//! rounded clips with a different radius at each corner, in clips off whole pixels, and in moved ones, draws what
//! the CPU does, so a tile at a corner or an edge is still cut there and one inside isn't.

use sprig_document::{Document, Viewport};

use crate::common::*;

const HTML: &str = r#"<style>
body { margin: 0; background: #f4f0e8 }
.box { position: absolute; overflow: hidden; display: flex; flex-wrap: wrap; align-content: flex-start }
.box div { width: 9px; height: 9px; margin: 0 1px 1px 0; background: #3a6ea5 }
.box div:nth-child(3n) { background: #e64 }
.box div:nth-child(7n) { background: #2a6c }
#round { left: 6px; top: 6px; width: 180px; height: 130px; border-radius: 34px 8px 46px 20px }
#frac { left: 196.5px; top: 6.25px; width: 170.5px; height: 120.75px }
#moved { left: 10px; top: 150px; width: 160px; height: 120px; border-radius: 18px; transform: translate(0.5px, 0.25px) }
#nest { left: 196px; top: 140px; width: 180px; height: 140px; border-radius: 26px }
#nest .box { position: relative; left: 12.5px; top: 10.5px; width: 150.5px; height: 110.5px; border-radius: 4px }
</style>"#;

/// Tiles enough to fill a box and run past it.
fn tiles(n: usize) -> String {
    "<div></div>".repeat(n)
}

#[test]
fn held_clips_draw_what_the_cpu_does() {
    let Some(mut gpu) = gpu() else { return };
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    };
    let html = format!(
        r#"{HTML}<div class="box" id="round">{t}</div><div class="box" id="frac">{t}</div>
        <div class="box" id="moved">{t}</div><div class="box" id="nest"><div class="box">{t}</div></div>"#,
        t = tiles(300)
    );
    for scale in [1.0, 1.5, 2.0] {
        let mut doc = Document::from_html("held-clips.html", &html);
        doc.update(vp);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        compare("held-clips", &mut doc, &mut gpu, vp, scale);
    }
}
