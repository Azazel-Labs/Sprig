//! The browser side: the playground makes a [`Playground`] on its canvas with [`playground`] (in the page) or
//! [`playground_offscreen`] (in a worker the canvas was handed to), sends it [`crate::protocol::Message`]s, and
//! draws a frame each display frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sprig::gpu::wgpu;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

use crate::protocol::Message;
use crate::{CPU_MAX_SIDE, Canvas, GpuTime, Screen, Session, draw_on_cpu, drawn_json};

/// The frames in a row the canvas may have nothing to draw into before drawing fails: a second's worth.
const MISSED_FRAMES: u32 = 60;

/// Sprig on the playground's canvas.
#[wasm_bindgen]
pub struct Playground {
    gpu: Result<Gpu, String>,
    session: Session,
    /// The last CPU drawing, RGBA, row by row.
    pixels: Vec<u8>,
}

/// The message of the panic that stopped this module, if one did.
static PANIC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// What panicked, where, if anything did: a panic stops the module, after which every call into a
/// [`Playground`] fails with wasm-bindgen's own message, so the page asks here what went wrong.
#[wasm_bindgen]
pub fn last_panic() -> Option<String> {
    PANIC.lock().ok()?.clone()
}

/// Makes a [`Playground`] that draws into `canvas`, a canvas in the page, with WebGPU, or on the CPU where the
/// browser has no WebGPU (see [`Playground::renderer`]).
#[wasm_bindgen]
pub async fn playground(canvas: HtmlCanvasElement) -> Playground {
    Playground::open(Target::Element(canvas)).await
}

/// Makes a [`Playground`] that draws into `canvas`, an offscreen canvas a worker was handed: the page's canvas
/// shows what's drawn into it.
#[wasm_bindgen]
pub async fn playground_offscreen(canvas: OffscreenCanvas) -> Playground {
    Playground::open(Target::Offscreen(canvas)).await
}

impl Playground {
    async fn open(target: Target) -> Playground {
        std::panic::set_hook(Box::new(|info| {
            let message = info.to_string();
            web_sys::console::error_1(&message.as_str().into());
            if let Ok(mut last) = PANIC.lock() {
                last.get_or_insert(message);
            }
        }));
        Playground {
            gpu: Gpu::open(target).await,
            session: Session::new(),
            pixels: Vec::new(),
        }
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

    /// Takes a message, encoded (see [`crate::protocol`]), at `time` seconds on the page's clock, and answers as
    /// [`Session::message`] does, with an empty string for no answer. Fails on a message that doesn't read.
    pub fn message(&mut self, message: &str, time: f64) -> Result<String, String> {
        let m = Message::decode(message)?;
        let reply = self.session.message(&m, time);
        // A new page: what's drawn of the one before is let go.
        if matches!(m, Message::Load { .. })
            && let Ok(gpu) = &mut self.gpu
        {
            gpu.screen.forget();
        }
        Ok(reply.unwrap_or_default())
    }

    /// Brings the page up to date at `time` seconds, laid out in the pane the last `size` message gave, and draws
    /// it. Returns what it drew, as JSON (see [`drawn_json`]): with WebGPU it's in the canvas, sized to it, and
    /// on the CPU in [`Playground::pixels`]. With WebGPU it says what the GPU took for the newest frame it
    /// finished, too (see [`GpuTime`]).
    pub fn draw(&mut self, time: f64) -> Result<String, String> {
        let pane = self.session.pane;
        let (width, height, scale) = (pane.width, pane.height, pane.scale);
        let page = self.session.page.as_mut().ok_or("no page loaded")?;
        let start = now();
        page.doc
            .set_media_resolution(sprig::MediaResolution::dppx(scale).ok_or("scale must be positive and finite")?);
        let damage = page.update(width, height, time);
        let mut changed = !matches!(damage, sprig::Damage::None);
        let size = page.doc.current().map_or((width, height), |f| f.layout.size);
        let layout_ms = now() - start;
        let start = now();
        let (canvas, renderer) = match &mut self.gpu {
            Ok(gpu) => {
                let canvas = Canvas::new(width, size, height, scale, gpu.max_side);
                gpu.screen.upload(&gpu.device, &gpu.queue, page, damage, canvas.scale);
                gpu.present(&canvas, page.canvases(), time)?;
                (canvas, "webgpu")
            }
            Err(_) => {
                let canvas = Canvas::new(width, size, height, scale, CPU_MAX_SIDE);
                changed |= page.cpu_behind(&damage, canvas.scale);
                // A frame that changed nothing leaves the last pixels as they are, for the page not to copy them.
                if changed && let Some(image) = draw_on_cpu(page, &canvas, &damage) {
                    self.pixels.clone_from(&image.pixels);
                }
                (canvas, "wasm")
            }
        };
        let draw_ms = now() - start;
        let gpu = self.gpu.as_mut().ok().and_then(Gpu::time);
        page.report_timing(layout_ms, draw_ms, gpu);
        Ok(drawn_json(&canvas, renderer, changed, layout_ms, draw_ms, gpu, page))
    }

    /// The last CPU drawing, RGBA, row by row.
    pub fn pixels(&self) -> Vec<u8> {
        self.pixels.clone()
    }
}

#[wasm_bindgen]
extern "C" {
    /// Milliseconds on the clock of the page or the worker this runs in: both have `performance`.
    #[wasm_bindgen(js_namespace = performance)]
    fn now() -> f64;
}

/// The canvas drawn into: one in the page, or one handed to a worker.
enum Target {
    Element(HtmlCanvasElement),
    Offscreen(OffscreenCanvas),
}

impl Target {
    fn size(&self) -> (u32, u32) {
        match self {
            Target::Element(c) => (c.width(), c.height()),
            Target::Offscreen(c) => (c.width(), c.height()),
        }
    }

    fn set_size(&self, (width, height): (u32, u32)) {
        match self {
            Target::Element(c) => {
                c.set_width(width);
                c.set_height(height);
            }
            Target::Offscreen(c) => {
                c.set_width(width);
                c.set_height(height);
            }
        }
    }

    fn surface(&self) -> wgpu::SurfaceTarget<'static> {
        match self {
            Target::Element(c) => wgpu::SurfaceTarget::Canvas(c.clone()),
            Target::Offscreen(c) => wgpu::SurfaceTarget::OffscreenCanvas(c.clone()),
        }
    }
}

struct Gpu {
    canvas: Target,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    view_format: wgpu::TextureFormat,
    screen: Screen,
    /// The largest canvas side the device draws.
    max_side: u32,
    /// The frames in a row the canvas had nothing to draw into: a few are skipped (a phone's browser busy with a
    /// gesture of its own, the canvas resized under it), a run of them is an error.
    missed: u32,
    /// Frames are timed on the GPU with timestamp queries ([`sprig::gpu::Renderer::set_gpu_timing`]).
    timestamps: bool,
    /// Without them, the milliseconds from submitting the last frame finished to the GPU saying it's done, as
    /// `f64` bits; NaN before the first.
    latency: Arc<AtomicU64>,
}

impl Gpu {
    async fn open(canvas: Target) -> Result<Gpu, String> {
        if !wgpu::util::is_browser_webgpu_supported().await {
            return Err("this browser has no WebGPU".into());
        }
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(canvas.surface())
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
                // Timestamps where the browser has them, to time frames on the GPU.
                required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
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
            // Copies out too, where the surface allows them, so a backdrop filter blurs what's under it.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & wgpu::TextureUsages::COPY_SRC),
            format,
            width: canvas.size().0.max(1),
            height: canvas.size().1.max(1),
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
        let mut screen = Screen::new(&device, view_format);
        let timestamps = screen.renderer.set_gpu_timing(&queue, true);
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
            missed: 0,
            timestamps,
            latency: Arc::new(AtomicU64::new(f64::NAN.to_bits())),
        })
    }

    /// What the GPU took for the newest frame it finished: by timestamps where the browser has them, else from
    /// submitting it to done.
    fn time(&mut self) -> Option<GpuTime> {
        if self.timestamps {
            return self.screen.renderer.gpu_time().map(GpuTime::Busy);
        }
        let ms = f64::from_bits(self.latency.load(Ordering::Relaxed));
        (!ms.is_nan()).then_some(GpuTime::Latency(ms))
    }

    /// Sizes the canvas to `canvas` and draws what's uploaded into it, the page's canvases by `canvases` as they
    /// are at `time`.
    fn present(
        &mut self,
        canvas: &Canvas,
        canvases: Option<&dyn crate::samples::Canvases>,
        time: f64,
    ) -> Result<(), String> {
        let size = (canvas.width, canvas.height);
        if size != (self.config.width, self.config.height) {
            self.canvas.set_size(size);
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
                    _ => {
                        self.missed += 1;
                        if self.missed < MISSED_FRAMES {
                            return Ok(());
                        }
                        return Err("the canvas has nothing to draw into".into());
                    }
                }
            }
        };
        self.missed = 0;
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        match canvases {
            Some(canvases) => {
                let (device, queue, scale) = (&self.device, &self.queue, canvas.scale);
                self.screen
                    .renderer
                    .render_with(&mut encoder, &target, |draw, encoder| {
                        let canvas = crate::samples::CanvasDraw {
                            device,
                            queue,
                            draw,
                            time,
                            scale,
                        };
                        canvases.draw(&canvas, encoder);
                    });
            }
            None => self.screen.renderer.render(&mut encoder, &target),
        }
        self.queue.submit([encoder.finish()]);
        if !self.timestamps {
            let (submitted, latency) = (now(), self.latency.clone());
            self.queue.on_submitted_work_done(move || {
                latency.store((now() - submitted).to_bits(), Ordering::Relaxed);
            });
        }
        self.queue.present(texture);
        Ok(())
    }
}
