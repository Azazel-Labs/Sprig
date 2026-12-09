//! Lightning around a button: a page from HTML and CSS, with a `canvas` over the button that sprig-fx draws
//! into as Sprig paints the page.
//!
//! `cargo run -p sprig-fx --features wgpu --example lightning [dir]` writes `lightning_0.png` to
//! `lightning_5.png`, a few moments apart, to `dir` (the current directory by default); `[dir] [frames]` writes
//! that many frames at 30 a second instead.

use sprig_document::{Document, Viewport};
use sprig_fx::Fx;
use sprig_fx::cpu::Placement;
use sprig_fx::gpu::FxRenderer;
use sprig_fx::lightning::{Crackle, crackle};
use sprig_layout::RRect;
use sprig_wgpu::{Renderer, headless_device, wgpu};

const PAGE: &str = r#"<html><head><style>
body { margin: 0; height: 240px; background: #0d0f16; color: #e8e6e3; font-family: inter;
       display: flex; align-items: center; justify-content: center }
.slot { position: relative }
button { width: 200px; height: 52px; border: 1px solid #4a5a8a; border-radius: 10px; background: #1b2236;
         color: #dfe8ff; font-size: 18px; letter-spacing: 1px }
canvas { position: absolute; left: -60px; top: -60px; width: 320px; height: 172px; pointer-events: none }
</style></head><body>
<div class="slot"><button id="go">Unleash</button><canvas id="fx"></canvas></div>
</body></html>"#;

fn main() {
    let Some((device, queue)) = headless_device() else {
        eprintln!("no GPU adapter");
        return;
    };
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = (480, 240);
    let mut doc = Document::from_html("lightning.html", PAGE);
    let viewport = Viewport {
        width: size.0 as f32,
        height: size.1 as f32,
        auto_height: false,
    };
    doc.update(viewport);
    let list = doc.current().expect("a frame").display_list.scaled(1.0);
    let canvas = doc.element_by_id("fx").expect("the canvas");
    let button = doc.element_by_id("go").expect("the button");
    let shape = RRect::new(doc.element_rect(button).expect("the button's box"), [10.0; 4]);

    let mut renderer = Renderer::new(&device, format);
    renderer.prepare(&device, &queue, &list, doc.engine_mut());
    let mut effects = FxRenderer::new(&device, format);
    let mut fx = Fx::new();
    let style = Crackle::default();

    let frames: u32 = std::env::args().nth(2).and_then(|n| n.parse().ok()).unwrap_or(6);
    let step = if frames > 6 { 1.0 / 30.0 } else { 0.13 };
    for i in 0..frames {
        let time = 0.37 + f64::from(i) * step;
        fx.clear();
        // The lightning is a function of the time: nothing is kept from one frame to the next.
        crackle(&mut fx, &shape, time, 1, &style);
        let image = renderer.capture_with(&device, &queue, size, |draw, encoder| {
            if draw.node != canvas {
                return;
            }
            // Shapes in page pixels, moved to where the target's corner is.
            let at = Placement {
                offset: [-draw.origin.0, -draw.origin.1],
                scale: 1.0,
            };
            effects.prepare(&device, &queue, &fx, draw.target_size, at);
            effects.draw_into(encoder, draw.target, Some(draw.scissor));
        });
        let path = dir.join(format!("lightning_{i}.png"));
        let file = std::fs::File::create(&path).expect("create the png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(&image.pixels).expect("png data");
        if frames <= 6 {
            println!("wrote {} ({} shapes)", path.display(), fx.len());
        }
    }
}
