//! Host textures use the ordinary image sampling, clipping and composition path without atlas copies.
use sprig_document::{Document, Viewport, sprig_image::Image};
use sprig_wgpu::wgpu;
use std::sync::Arc;
mod common;
use common::*;

fn reference(blue: bool) -> Image {
    let mut pixels = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            pixels.extend_from_slice(&[if blue { 0 } else { x * 32 }, y * 32, if blue { 220 } else { 20 }, 180]);
        }
    }
    Image::from_rgba8(8, 8, pixels).unwrap().with_texture(42).unwrap()
}

#[test]
fn engine_textures_match_references_and_change_without_prepare() {
    let Some(mut gpu) = gpu() else { return };
    let mut doc = Document::from_html(
        "engine-textures",
        r#"<style>
        body {margin:0;background:#283040;padding:15px}
        #layer {opacity:0.7;isolation:isolate;transform:rotate(5deg);width:160px}
        img {width:51px;height:37px;border-radius:8px;image-tint:#aaffcc}
        #repeat {width:91px;height:26px;background-image:url(engine);background-size:19px 13px}
        #frame {width:90px;height:24px;border-image:url(engine) 2 fill / 5px round repeat}
        </style><body><div id='layer'><img id='img' src='engine#xywh=1,1,6,6'><div id='repeat'></div><div id='frame'></div></div><span>Atlas text after image</span></body>"#,
    );
    let vp = Viewport {
        width: 220.0,
        height: 180.0,
        auto_height: false,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("engine texture"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let upload = |image: &Image| {
        gpu.queue.write_texture(
            texture.as_image_copy(),
            image.rgba(0),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(32),
                rows_per_image: Some(8),
            },
            texture.size(),
        )
    };
    let first = Arc::new(reference(false));
    upload(&first);
    gpu.renderer.set_texture(&gpu.queue, 42, Some(texture.clone())).unwrap();
    doc.set_image("engine", first);
    compare("engine-texture", &mut doc, &mut gpu, vp, 1.0);
    assert!(
        gpu.renderer.core().image_writes().next().is_none(),
        "host pixels bypass the atlas"
    );
    let changed = Arc::new(reference(true));
    gpu.queue.write_texture(
        texture.as_image_copy(),
        changed.rgba(0),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32),
            rows_per_image: Some(8),
        },
        texture.size(),
    );
    // Only the engine texture changed on the GPU: no prepare, patch or document update.
    let actual = gpu.renderer.capture(&gpu.device, &gpu.queue, (220, 180));
    doc.set_image("engine", changed.clone());
    let frame = doc.frame(vp);
    check("engine-texture-live", &doc.render(&frame, 1.0), &actual, 1.0);
    // Removing a binding uses the reference; replacing it after preparation needs no document change.
    compare("engine-texture-new-reference", &mut doc, &mut gpu, vp, 1.0);
    gpu.renderer.set_texture(&gpu.queue, 42, None).unwrap();
    let fallback = gpu.renderer.capture(&gpu.device, &gpu.queue, (220, 180));
    check("engine-texture-fallback", &doc.render(&frame, 1.0), &fallback, 1.0);
    gpu.renderer.set_texture(&gpu.queue, 42, Some(texture)).unwrap();
    let layer = doc.element_by_id("layer").unwrap();
    doc.update(vp);
    let base = doc.current().unwrap().clone();
    gpu.renderer
        .prepare(&gpu.device, &gpu.queue, &base.display_list, doc.engine_mut());
    doc.set_translate(layer, Some((7.0, 3.0)));
    let damage = doc.update(vp);
    let moved = doc.current().unwrap().clone();
    match damage {
        sprig_document::Damage::Paint(ref ranges) => {
            gpu.renderer
                .patch(&gpu.device, &gpu.queue, &moved.display_list, ranges, doc.engine_mut());
        }
        _ => gpu
            .renderer
            .prepare(&gpu.device, &gpu.queue, &moved.display_list, doc.engine_mut()),
    }
    check(
        "engine-texture-moved",
        &doc.render(&moved, 1.0),
        &gpu.renderer.capture(&gpu.device, &gpu.queue, (220, 180)),
        1.0,
    );
    // A host-only source never materializes CPU pixels when the GPU binding exists.
    let external = Arc::new(Image::external(8, 8, 42).unwrap());
    doc.set_image("engine", external.clone());
    let frame = doc.frame(vp);
    gpu.renderer
        .prepare(&gpu.device, &gpu.queue, &frame.display_list, doc.engine_mut());
    assert!(!external.has_level(0));
    // Replacing an external image with ordinary pixels must remove its texture binding on patch.
    doc.update(vp);
    let ordinary = Arc::new(Image::from_rgba8(8, 8, vec![255; 8 * 8 * 4]).unwrap());
    doc.set_image("engine", ordinary);
    let damage = doc.update(vp);
    let frame = doc.current().unwrap().clone();
    if let sprig_document::Damage::Paint(ranges) = damage {
        assert!(
            !gpu.renderer
                .patch(&gpu.device, &gpu.queue, &frame.display_list, &ranges, doc.engine_mut())
        );
    } else {
        gpu.renderer
            .prepare(&gpu.device, &gpu.queue, &frame.display_list, doc.engine_mut());
    }
    check(
        "engine-texture-replaced",
        &doc.render(&frame, 1.0),
        &gpu.renderer.capture(&gpu.device, &gpu.queue, (220, 180)),
        1.0,
    );
}
