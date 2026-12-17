//! GPU surface, retained scene and presentation for a window owned by the host.

use std::sync::Arc;

use sprig_wgpu::{Renderer, block_on, wgpu};
use winit::window::Window;

use crate::Options;
use crate::gfx::View;

pub(crate) struct Gpu {
    pub(crate) window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    pub(crate) view_format: wgpu::TextureFormat,
    pub(crate) renderer: Renderer,
    canvases: Option<crate::SharedCanvases>,
    #[cfg(feature = "inspector")]
    pub(crate) inspector: Option<crate::inspector::InspectorGpu>,
}

impl Gpu {
    pub(crate) fn open(window: Arc<Window>, options: &Options) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu && crate::gfx::declines_cpu_adapter(options.renderer) {
            return Err(format!(
                "the only GPU adapter, {}, is the CPU standing in for one",
                info.name
            ));
        }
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
            // Copies out too, where the surface allows them, so a backdrop filter blurs what's under it.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | (caps.usages & wgpu::TextureUsages::COPY_SRC),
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
        Ok(Gpu {
            window,
            surface,
            device,
            queue,
            config,
            view_format,
            renderer,
            canvases: options.canvases.clone(),
            #[cfg(feature = "inspector")]
            inspector: None,
        })
    }

    /// Draws what's prepared at `view` and presents it, the canvases as the page is at `time`. Returns false when
    /// the surface had to be configured again and nothing was drawn: the caller tries again.
    pub(crate) fn present(&mut self, view: View, time: f64) -> bool {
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
        match &self.canvases {
            Some(canvases) => {
                let (device, queue) = (&self.device, &self.queue);
                let scale = self.window.scale_factor() as f32;
                self.renderer.render_with(&mut encoder, &target, |draw, encoder| {
                    let canvas = crate::CanvasDraw {
                        device,
                        queue,
                        draw,
                        time,
                        scale,
                    };
                    canvases.0.draw(&canvas, encoder);
                });
            }
            None => self.renderer.render(&mut encoder, &target),
        }
        #[cfg(feature = "inspector")]
        self.render_inspector(view.0, &mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(texture);
        true
    }
}
