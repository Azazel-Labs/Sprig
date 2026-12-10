//! Rendering into an image read back from the GPU, for tests and `sprig render --gpu`.

use sprig_paint::DisplayList;
use sprig_paint::cpu::Image;
use sprig_text::GlyphSource;

use crate::{HostDraw, Renderer};

impl Renderer {
    /// Renders a display list into a new RGBA8 image, as [`sprig_paint::cpu::render`] does. The renderer must
    /// have been made for `Rgba8Unorm`.
    pub fn render_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        list: &DisplayList,
        engine: &mut dyn GlyphSource,
    ) -> Image {
        self.core.prepare_page(list, engine);
        self.sync(device, queue, true);
        let size = (list.size.0.ceil().max(1.0) as u32, list.size.1.ceil().max(1.0) as u32);
        self.capture(device, queue, size)
    }

    /// Renders what was last prepared or patched into a new RGBA8 image of `size`, from the page's top left
    /// unless [`Renderer::set_view`] moved it. The renderer must have been made for `Rgba8Unorm`.
    pub fn capture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, size: (u32, u32)) -> Image {
        self.capture_with(device, queue, size, |_, _| {})
    }

    /// [`Renderer::capture`] with a host drawing into the canvases, as in [`Renderer::render_with`]. Targets
    /// can be copied into.
    pub fn capture_with(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        host: impl FnMut(&HostDraw<'_>, &mut wgpu::CommandEncoder),
    ) -> Image {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig image"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.render_with(&mut encoder, &view, host);
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprig readback"),
            size: u64::from(row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the readback finishes");
        let data = slice.get_mapped_range().expect("the readback is mapped");
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for r in data.chunks(row as usize) {
            for p in r[..(w * 4) as usize].chunks(4) {
                // Premultiplied to straight alpha, as the CPU reference writes it.
                let a = p[3];
                if a == 0 || a == 255 {
                    pixels.extend_from_slice(&[p[0], p[1], p[2], a]);
                } else {
                    let un = |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                    pixels.extend_from_slice(&[un(p[0]), un(p[1]), un(p[2]), a]);
                }
            }
        }
        drop(data);
        staging.unmap();
        Image {
            width: w,
            height: h,
            pixels,
        }
    }
}
