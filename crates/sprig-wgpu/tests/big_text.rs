//! Big and scaled text on the GPU, drawn from glyphs' distance fields, draws what the CPU reference draws: at
//! several sizes, through scales, rotations and skews, in colors, beside small text drawn from masks.
//!
//! Without a GPU the tests say so and pass.

use sprig_document::{Document, Viewport};

mod common;
use common::*;

const BIG: &str = r##"<html><head><style>
body { margin: 0; padding: 8px; background: #f4f0e8; font-family: inter; font-size: 14px; color: #222 }
h1 { margin: 0; font-size: 72px; line-height: 1 }
.huge { font-size: 160px; line-height: 1; color: #c33 }
.zoom { transform: scale(4); transform-origin: left top; height: 70px }
.turn { transform: rotate(-8deg); font-size: 56px; color: #26a }
.lean { font-style: italic; font-size: 60px }
.edge { font-size: 47px }
</style></head><body>
<h1>Big &amp; bold?</h1>
<div class="huge">Ag</div>
<div class="zoom">zoomed 14px</div>
<div class="turn">Turned 56</div>
<div class="lean">Leaning</div>
<div class="edge">Just under</div>
<p>Small text from masks beside it.</p>
</body></html>"##;

#[test]
fn big_and_scaled_text_matches_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("big.html", BIG);
    let viewport = Viewport {
        width: 640.0,
        height: 400.0,
        auto_height: true,
    };
    compare("big-text", &mut doc, &mut gpu, viewport, 1.0);
    compare("big-text", &mut doc, &mut gpu, viewport, 1.5);
}
