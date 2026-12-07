//! A game engine drawing between Sprig's UI: a menu and a framed viewport from HTML and CSS, the engine's own
//! scene (a triangle, with its own pipeline) in the viewport's `canvas`, and a HUD over it.
//!
//! `cargo run -p sprig-wgpu --example engine_canvas` writes `engine_canvas.png` to the current directory.

use sprig_document::{Document, Viewport};
use sprig_wgpu::{Renderer, headless_device, wgpu};

const PAGE: &str = r#"<html><head><style>
body { margin: 0; padding: 16px; background: #14161c; color: #e8e6e3; font-family: inter; font-size: 14px;
       display: flex; gap: 16px }
.menu { width: 160px; display: flex; flex-direction: column; gap: 8px }
.menu button { width: auto; padding: 8px; border: 1px solid #3a3f4b; border-radius: 6px; background: #232733;
               color: #e8e6e3; font-size: 14px }
.frame { position: relative; border: 2px solid #3a3f4b; border-radius: 12px; overflow: hidden }
canvas { width: 420px; height: 280px; background: #0b0c10 }
.hud { position: absolute; left: 12px; top: 12px; padding: 4px 8px; border-radius: 4px;
       background: rgba(0, 0, 0, 0.55); font-size: 12px }
</style></head><body>
<div class="menu"><button>Resume</button><button>Settings</button><button>Quit</button></div>
<div class="frame"><canvas id="view"></canvas><div class="hud">FPS 144 · 3 enemies</div></div>
</body></html>"#;

/// The engine's scene: a triangle colored per vertex, drawn with premultiplied alpha.
const SCENE: &str = r"
struct Out { @builtin(position) pos: vec4<f32>, @location(0) color: vec4<f32> }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    var p = array(vec2(0.0, 0.8), vec2(-0.8, -0.7), vec2(0.8, -0.7));
    var c = array(vec3(1.0, 0.3, 0.2), vec3(0.2, 0.9, 0.4), vec3(0.2, 0.4, 1.0));
    return Out(vec4(p[i], 0.0, 1.0), vec4(c[i], 1.0));
}
@fragment fn fs(o: Out) -> @location(0) vec4<f32> { return o.color; }
";

fn main() {
    let Some((device, queue)) = headless_device() else {
        eprintln!("no GPU adapter");
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut doc = Document::from_html("engine.html", PAGE);
    let viewport = Viewport {
        width: 640.0,
        height: 320.0,
        auto_height: false,
    };
    let frame = doc.frame(viewport);
    let view_node = doc.element_by_id("view").expect("the canvas");
    let mut renderer = Renderer::new(&device, format);
    let list = frame.display_list.scaled(1.0);
    renderer.prepare(&device, &queue, &list, doc.engine_mut());

    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene"),
        source: wgpu::ShaderSource::Wgsl(SCENE.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });

    // Sprig draws the menu and the frame, the engine draws its scene in the canvas, then Sprig draws the HUD.
    let image = renderer.capture_with(&device, &queue, (640, 320), |draw, encoder| {
        if draw.node != view_node {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: draw.target,
                depth_slice: None,
                resolve_target: None,
                // Load: keep what is there (the page under the canvas, or the clear texture of a rounded one).
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = draw.rect;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        let [sx, sy, sw, sh] = draw.scissor;
        pass.set_scissor_rect(sx, sy, sw, sh);
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    });

    let file = std::fs::File::create("engine_canvas.png").expect("create engine_canvas.png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(&image.pixels).expect("png data");
    println!("wrote engine_canvas.png");
}
