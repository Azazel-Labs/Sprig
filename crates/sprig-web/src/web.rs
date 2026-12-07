//! The browser side: the playground page makes a [`Playground`] on its canvas with [`playground`], loads a page
//! into it, and draws a frame each time the markup, the pane or the clock changes.

use sprig::gpu::wgpu;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::{CPU_MAX_SIDE, Canvas, Page, Screen, draw_on_cpu, drawn_json};

/// Sprig on the playground's canvas.
#[wasm_bindgen]
pub struct Playground {
    gpu: Result<Gpu, String>,
    page: Option<Page>,
    /// The last CPU drawing, RGBA, row by row.
    pixels: Vec<u8>,
}

/// Makes a [`Playground`] that draws into `canvas` with WebGPU, or on the CPU where the browser has no WebGPU
/// (see [`Playground::renderer`]).
#[wasm_bindgen]
pub async fn playground(canvas: HtmlCanvasElement) -> Playground {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));
    Playground {
        gpu: Gpu::open(canvas).await,
        page: None,
        pixels: Vec::new(),
    }
}

#[wasm_bindgen]
impl Playground {
    /// What draws: `webgpu` into the canvas, or `wasm`, the CPU, into [`Playground::pixels`].
    pub fn renderer(&self) -> String {
        if self.gpu.is_ok() { "webgpu" } else { "wasm" }.into()
    }

    /// Why it draws on the CPU, if it does.
    pub fn cpu_reason(&self) -> Option<String> {
        self.gpu.as_ref().err().cloned()
    }

    /// Takes a new page, named `name` in diagnostics: what's drawn of the one before is let go.
    pub fn load(&mut self, name: &str, html: &str) {
        self.page = Some(Page::new(name, html));
        if let Ok(gpu) = &mut self.gpu {
            gpu.screen.forget();
        }
    }

    /// Brings the page up to date at `time` seconds, laid out `width` CSS pixels wide in a pane `height` tall,
    /// and draws it at `scale` device pixels per CSS pixel. Returns what it drew, as JSON (see
    /// [`drawn_json`]): with WebGPU it's in the canvas, sized to it, and on the CPU in [`Playground::pixels`].
    pub fn draw(&mut self, width: f32, height: f32, scale: f32, time: f64) -> Result<String, String> {
        let page = self.page.as_mut().ok_or("no page loaded")?;
        let start = now();
        let damage = page.update(width, height, time);
        let size = page.doc.current().map_or((width, height), |f| f.layout.size);
        let layout_ms = now() - start;
        let start = now();
        let (canvas, renderer) = match &mut self.gpu {
            Ok(gpu) => {
                let canvas = Canvas::new(width, size, height, scale, gpu.max_side);
                gpu.screen.upload(&gpu.device, &gpu.queue, page, damage, canvas.scale);
                gpu.present(&canvas)?;
                (canvas, "webgpu")
            }
            Err(_) => {
                let canvas = Canvas::new(width, size, height, scale, CPU_MAX_SIDE);
                if let Some(image) = draw_on_cpu(page, &canvas, &damage) {
                    self.pixels.clone_from(&image.pixels);
                }
                (canvas, "wasm")
            }
        };
        let draw_ms = now() - start;
        Ok(drawn_json(&canvas, renderer, layout_ms, draw_ms, page))
    }

    /// The last CPU drawing, RGBA, row by row.
    pub fn pixels(&self) -> Vec<u8> {
        self.pixels.clone()
    }
}

/// Milliseconds on the page's clock.
fn now() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

struct Gpu {
    canvas: HtmlCanvasElement,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    view_format: wgpu::TextureFormat,
    screen: Screen,
    /// The largest canvas side the device draws.
    max_side: u32,
}

impl Gpu {
    async fn open(canvas: HtmlCanvasElement) -> Result<Gpu, String> {
        if !wgpu::util::is_browser_webgpu_supported().await {
            return Err("this browser has no WebGPU".into());
        }
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| format!("no WebGPU canvas: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("sprig"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| format!("no GPU device: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or_else(|| caps.formats.first().copied())
            .ok_or("the canvas has no formats")?;
        let view_format = format.remove_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: canvas.width().max(1),
            height: canvas.height().max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            // Where the page leaves its canvas see-through, the checks behind it show.
            alpha_mode: if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else {
                caps.alpha_modes
                    .first()
                    .copied()
                    .unwrap_or(wgpu::CompositeAlphaMode::Auto)
            },
            view_formats: if view_format == format {
                Vec::new()
            } else {
                vec![view_format]
            },
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let screen = Screen::new(&device, view_format);
        let max_side = device.limits().max_texture_dimension_2d;
        Ok(Gpu {
            canvas,
            surface,
            device,
            queue,
            config,
            view_format,
            screen,
            max_side,
        })
    }

    /// Sizes the canvas to `canvas` and draws what's uploaded into it.
    fn present(&mut self, canvas: &Canvas) -> Result<(), String> {
        let size = (canvas.width, canvas.height);
        if size != (self.config.width, self.config.height) {
            self.canvas.set_width(size.0);
            self.canvas.set_height(size.1);
            (self.config.width, self.config.height) = size;
            self.surface.configure(&self.device, &self.config);
        }
        self.screen.renderer.set_view(size, (0.0, 0.0));
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            // Configured again, it's tried once more.
            _ => {
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                    _ => return Err("the canvas has nothing to draw into".into()),
                }
            }
        };
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.screen.renderer.render(&mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        self.queue.present(texture);
        Ok(())
    }
}
