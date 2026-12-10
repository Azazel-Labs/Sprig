//! A host's drawing in canvases, between Sprig's, matches the CPU reference with the same host: over what's
//! under them, under what's over them, in layers and rounded clips, and behind a backdrop filter.
//!
//! Without a GPU (or a software rasterizer such as lavapipe or WARP) the tests say so and pass.

use sprig_document::{Damage, Document, Image, Viewport};
use sprig_wgpu::wgpu;

mod common;
use common::*;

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

/// A backdrop filter blurs what the host drew under it, in a rectangular canvas and a rounded one, as it does
/// the page.
#[test]
fn backdrop_filters_blur_host_canvases() {
    const GLASS: &str = r#"<html><head><style>
    body { margin: 0; padding: 10px; background: white }
    .stage { position: relative; display: flex; gap: 12px }
    canvas { width: 120px; height: 80px; display: block }
    .round { border-radius: 18px }
    .glass { position: absolute; left: 60px; top: 20px; width: 150px; height: 40px; border-radius: 8px;
             backdrop-filter: blur(4px) saturate(1.5); background: rgba(255, 255, 255, 0.2) }
    </style></head><body><div class="stage"><canvas></canvas><canvas class="round"></canvas>
    <div class="glass"></div></div></body></html>"#;
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html("glass.html", GLASS);
    let viewport = Viewport {
        width: 300.0,
        height: 120.0,
        auto_height: true,
    };
    for scale in [1.0, 1.5] {
        doc.update(viewport);
        let list = doc.current().unwrap().display_list.scaled(scale);
        gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let mut canvases = 0;
        let gpu_image = gpu_with_host(&mut gpu, size, &mut canvases);
        assert_eq!(canvases, 2);
        check("glass-canvases", &cpu_with_host(&mut doc, scale), &gpu_image, scale);
    }
}
