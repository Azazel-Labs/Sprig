//! The window and its GPU: the surface the page is drawn on and presented to, and the frames a second shown in the
//! window's title when asked for.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sprig_wgpu::{Renderer, block_on, wgpu};
use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::input::Input;
use crate::{Options, density};

/// The root target's size in device pixels, and the page pixel at its top-left corner.
pub(crate) type View = ((u32, u32), (f32, f32));

pub(crate) struct Gfx {
    pub(crate) window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    view_format: wgpu::TextureFormat,
    pub(crate) renderer: Renderer,
    /// Frames a second for the title, when asked for.
    fps: Option<Fps>,
}

/// Counts frames presented, for the window's title: frames a second, and the mean and longest frame time, twice
/// a second.
struct Fps {
    title: String,
    frames: u32,
    since: Instant,
    last: Instant,
    worst: Duration,
}

impl Fps {
    fn new(title: String) -> Fps {
        let now = Instant::now();
        Fps {
            title,
            frames: 0,
            since: now,
            last: now,
            worst: Duration::ZERO,
        }
    }

    /// A frame was presented.
    fn tick(&mut self, window: &Window) {
        let now = Instant::now();
        self.worst = self.worst.max(now - self.last);
        self.last = now;
        self.frames += 1;
        let spent = now - self.since;
        if spent >= Duration::from_millis(500) {
            let fps = f64::from(self.frames) / spent.as_secs_f64();
            let mean = spent.as_secs_f64() * 1000.0 / f64::from(self.frames);
            let worst = self.worst.as_secs_f64() * 1000.0;
            window.set_title(&format!(
                "{} - {fps:.0} fps, {mean:.2} ms a frame, longest {worst:.2} ms",
                self.title
            ));
            self.frames = 0;
            self.since = now;
            self.worst = Duration::ZERO;
        }
    }
}

impl Gfx {
    pub(crate) fn open(event_loop: &ActiveEventLoop, page: &Path, options: &Options) -> Result<Gfx, String> {
        let name = page
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let title = format!("{name} - Sprig");
        let fps = options.show_fps.then(|| Fps::new(title.clone()));
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(options.size.0, options.size.1));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("sprig"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| format!("no GPU device: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or_else(|| caps.formats.first().copied())
            .ok_or("the window's surface has no formats")?;
        let view_format = format.remove_srgb_suffix();
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if options.vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            },
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: if view_format == format {
                Vec::new()
            } else {
                vec![view_format]
            },
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let mut renderer = Renderer::new(&device, view_format);
        // Nothing's under the page in a window of its own: it's on white, as in a browser.
        renderer.set_backdrop(Some(wgpu::Color::WHITE));
        renderer.set_atlas_budget(options.atlas_budget);
        renderer.set_image_atlas_budget(options.image_atlas_budget);
        Ok(Gfx {
            window,
            surface,
            device,
            queue,
            config,
            view_format,
            renderer,
            fps,
        })
    }

    /// What the window tells the page when it opens: its size.
    pub(crate) fn opened(&self) -> Input {
        let size = self.window.inner_size();
        Input::Resized {
            size: (size.width.max(1), size.height.max(1)),
            scale: self.window.scale_factor() as f32,
            density: density::of_window(&self.window),
        }
    }

    /// Draws what's prepared at `view` and presents it. Returns false when the surface had to be configured
    /// again and nothing was drawn: the caller tries again.
    pub(crate) fn present(&mut self, view: View) -> bool {
        if view.0 != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = view.0;
            self.surface.configure(&self.device, &self.config);
        }
        self.renderer.set_view(view.0, view.1);
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                self.surface.configure(&self.device, &self.config);
                t
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            _ => return true,
        };
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer.render(&mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(texture);
        if let Some(fps) = &mut self.fps {
            fps.tick(&self.window);
        }
        true
    }
}
