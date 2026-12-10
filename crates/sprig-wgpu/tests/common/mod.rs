//! What the GPU comparison tests share: a headless GPU, and comparing its image with the CPU reference's.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use sprig_document::{Document, Image, Viewport};
use sprig_wgpu::{Renderer, headless_device, wgpu};

/// Channel differences up to this are rounding: the GPU blends in 8 bits per draw, the CPU in `f32`.
pub const ROUNDING: u8 = 3;
/// The share of pixels allowed to differ by more than rounding (edge pixels where `f32` math lands on the
/// other side of a coverage threshold).
pub const MAX_OFF: f64 = 0.001;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Renderer,
}

pub fn gpu() -> Option<Gpu> {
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

pub fn out_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("parity");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn compare(name: &str, doc: &mut Document, gpu: &mut Gpu, viewport: Viewport, scale: f32) {
    let frame = doc.frame(viewport);
    let cpu = doc.render(&frame, scale);
    let list = frame.display_list.scaled(scale);
    let gpu_image = gpu
        .renderer
        .render_image(&gpu.device, &gpu.queue, &list, doc.engine_mut());
    check(name, &cpu, &gpu_image, scale);
}

pub fn check(name: &str, cpu: &Image, gpu_image: &Image, scale: f32) {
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

pub fn save(path: &Path, image: &Image) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png_encoder(file, image);
    enc.write_image_data(&image.pixels).unwrap();
}

pub fn png_encoder(file: std::fs::File, image: &Image) -> png::Writer<std::io::BufWriter<std::fs::File>> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap()
}
