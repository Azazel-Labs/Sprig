//! Game art on the GPU draws what the CPU reference draws: sprites cut from a sheet by `#xywh=`, images tinted by
//! `image-tint`, and `border-image` frames stretched, repeated, rounded and spaced, at several scales.
//!
//! Without a GPU the tests say so and pass.

use std::sync::Arc;

use sprig_document::sprig_image::Image;
use sprig_document::{Document, Viewport};

mod common;
use common::*;

const ART: &str = r##"<html><head><style>
body { margin: 0; padding: 10px; background: #f4f0e8; font-family: inter; font-size: 14px }
.row { display: flex; gap: 12px; margin-bottom: 14px; flex-wrap: wrap; align-items: flex-start }
.big { width: 48px }
.pix { width: 48px; image-rendering: pixelated }
.tint { width: 40px; image-tint: rgba(255, 140, 0, 0.75) }
.ink { width: 40px; color: #2a6; image-tint: currentColor }
.tiles { width: 70px; height: 40px; background: url("sheet.png#xywh=16,0,16,16") 3px 2px / 11px 9px repeat }
.mip { width: 40px }
.frame { width: 60px; height: 34px; border: 8px solid #000; border-image: url("frame.png") 8 }
.repeat { border-image-repeat: repeat }
.round { border-image: url("frame.png") 8 fill / 10px round }
.space { width: 70px; border-image: url("frame.png") 8 / 1 / 4px space stretch }
.sprite { border-image: url("sheet.png#xywh=0,0,16,16") 5 fill / 6px; image-tint: #9cf }
.thin { border-image: url("frame.png") 25% 33% / 2 auto round repeat }
</style></head><body>
<div class="row">
  <img src="sheet.png#xywh=16,0,16,16" class="big"><img src="sheet.png#xywh=0,0,16,16" class="pix">
  <img src="sheet.png#xywh=percent:50,0,50,100" class="tint"><img src="sheet.png" class="ink">
  <div class="tiles"></div><img src="large.png#xywh=50,40,200,120" class="mip">
</div>
<div class="row">
  <div class="frame"></div><div class="frame repeat"></div><div class="frame round"></div>
  <div class="frame space"></div><div class="frame sprite"></div><div class="frame thin"></div>
</div>
</body></html>"##;

/// Two 16 by 16 sprites side by side, each ringed by a one-texel border of its own color, so a sampler that
/// reaches past a sprite shows the other's ring.
fn sheet() -> Arc<Image> {
    let mut px = Vec::new();
    for y in 0..16u32 {
        for x in 0..32u32 {
            let (sx, right) = (x % 16, x >= 16);
            let ring = sx == 0 || sx == 15 || y == 0 || y == 15;
            px.extend_from_slice(&match (ring, right) {
                (true, false) => [230, 30, 30, 255],
                (true, true) => [30, 30, 230, 255],
                (false, _) => [
                    (sx * 16) as u8,
                    (y * 16) as u8,
                    ((sx ^ y) * 29 % 256) as u8,
                    200 + (y as u8 % 4) * 18,
                ],
            });
        }
    }
    Arc::new(Image::from_rgba8(32, 16, px).unwrap())
}

/// A 24 by 24 frame: each corner its own color, the sides a ramp along them, the middle a checker.
fn frame() -> Arc<Image> {
    let mut px = Vec::new();
    for y in 0..24u32 {
        for x in 0..24u32 {
            let (cx, cy) = (x / 8, y / 8);
            px.extend_from_slice(&match (cx, cy) {
                (0, 0) => [200, 40, 40, 255],
                (2, 0) => [40, 200, 40, 255],
                (0, 2) => [40, 40, 200, 255],
                (2, 2) => [200, 200, 40, 160],
                (1, 1) => [[250, 250, 250, 255], [60, 60, 60, 255]][((x + y) % 2) as usize],
                (1, _) => [(x * 10) as u8, 120, (y * 10) as u8, 255],
                _ => [120, (y * 10) as u8, (x * 10) as u8, 255],
            });
        }
    }
    Arc::new(Image::from_rgba8(24, 24, px).unwrap())
}

fn large() -> Arc<Image> {
    let (w, h) = (300u32, 200u32);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x / 7 + y / 5) % 2 * 200) as u8,
                255,
            ]);
        }
    }
    Arc::new(Image::from_rgba8(w, h, px).unwrap())
}

#[test]
fn sprites_tints_and_border_images_match_the_cpu_reference() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("art.html", ART);
    let errors: Vec<_> = doc
        .diagnostics()
        .into_iter()
        .filter(|d| d.severity == sprig_document::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{}", doc.render_diagnostics(&errors));
    doc.set_image("sheet.png", sheet());
    doc.set_image("frame.png", frame());
    doc.set_image("large.png", large());
    let viewport = Viewport {
        width: 460.0,
        height: 200.0,
        auto_height: true,
    };
    for scale in [1.0, 1.5, 2.0] {
        compare("game-art", &mut doc, &mut gpu, viewport, scale);
    }
}
