//! Builds an immediate-mode UI and draws it to a PNG: `cargo run -p sprig-im --example stats -- out.png`.

use std::fs::File;
use std::io::BufWriter;

use sprig_document::{Document, Viewport};
use sprig_im::Context;

const PAGE: &str = r#"<html><head><style>
body { margin: 0; background: radial-gradient(circle at 20% 0%, #23203a, #0d0f14 70%); }
#ui { height: 330px; }
</style></head><body><div id="ui"></div></body></html>"#;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "stats.png".into());
    let mut doc = Document::from_html("stats.html", PAGE);
    let root = doc.element_by_id("ui").expect("the page has #ui");
    let mut im = Context::mount(&mut doc, root).expect("mounted");

    let (mut vsync, mut volume, mut quality) = (true, 0.62, 1);
    let mut name = String::from("Player One");
    let frame_ms = [
        16.1, 16.8, 15.9, 18.2, 16.4, 22.5, 16.0, 16.6, 17.1, 16.3, 15.8, 19.4, 16.2,
    ];
    let inventory = ["Sword", "Shield", "Potion"];

    for frame in 0..2 {
        im.frame(&mut doc, |ui| {
            ui.window("Performance", |ui| {
                ui.text(format_args!(
                    "{:.1} ms  ·  {:.0} fps",
                    frame_ms[frame],
                    1000.0 / frame_ms[frame]
                ));
                ui.plot_lines("Frame time", &frame_ms);
                ui.progress(0.72);
                ui.separator();
                ui.default_open().collapsing("Inventory", |ui| {
                    for item in inventory {
                        ui.scope(item, |ui| {
                            ui.row(|ui| {
                                ui.text(item);
                                ui.button("Drop");
                            });
                        });
                    }
                });
            });
            ui.window("Settings", |ui| {
                ui.input_text("Name", &mut name);
                ui.checkbox("Vsync", &mut vsync);
                ui.slider("Volume", &mut volume, 0.0..=1.0);
                ui.grid(3, |ui| {
                    ui.radio("Low", &mut quality, 0);
                    ui.radio("Medium", &mut quality, 1);
                    ui.radio("High", &mut quality, 2);
                });
                ui.row(|ui| {
                    ui.button("Apply");
                    ui.class("secondary").button("Cancel");
                });
            });
        });
        for p in im.problems() {
            eprintln!("{p}");
        }
    }
    // Side by side.
    let windows: Vec<_> = doc.tree().children(root).collect();
    if let [_, settings] = windows[..] {
        doc.set_translate(settings, Some((350.0, 40.0)));
    }

    let frame = doc.frame(Viewport {
        width: 680.0,
        height: 330.0,
        auto_height: false,
    });
    for d in doc.diagnostics() {
        eprintln!("{}", doc.render_diagnostics(&[d]));
    }
    let image = doc.render(&frame, 2.0);
    let file = BufWriter::new(File::create(&out).expect("can write the image"));
    let mut enc = png::Encoder::new(file, image.width, image.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&image.pixels))
        .expect("can write the image");
    println!("wrote {out} ({}x{})", image.width, image.height);
}
