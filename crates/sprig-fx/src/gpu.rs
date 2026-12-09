//! Drawing an [`Fx`] with wgpu: one pipeline, one instance buffer, one draw.
//!
//! In a page's `canvas`, from Sprig's [`render_with`](https://docs.rs/sprig-wgpu) callback:
//!
//! ```ignore
//! renderer.render_with(&mut encoder, &view, |draw, encoder| {
//!     let at = Placement { offset: [draw.rect[0], draw.rect[1]], scale: 2.0 };
//!     fx_renderer.prepare(&device, &queue, &fx, draw.target_size, at);
//!     fx_renderer.draw_into(encoder, draw.target, Some(draw.scissor));
//! });
//! ```

use crate::cpu::{Image, Placement};
use crate::{Fx, INSTANCE_STRIDE, Instance, SHADER};

/// Draws [`Fx`]s into textures of one format, premultiplied, as Sprig's renderer does. Keep one: its buffer
/// grows to the largest frame and is reused.
pub struct FxRenderer {
    pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: Option<wgpu::Buffer>,
    count: u32,
}

impl FxRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> FxRenderer {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprig fx"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprig fx"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprig fx globals"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprig fx"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprig fx"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
            0 => Uint32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprig fx"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_STRIDE,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &ATTRIBUTES,
                })],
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
        FxRenderer {
            pipeline,
            globals,
            bind_group,
            instances: None,
            count: 0,
        }
    }

    /// Uploads `fx`'s shapes, to be drawn on a target of `target_size` pixels where `at` places them: once a
    /// frame, before [`FxRenderer::draw`].
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fx: &Fx,
        target_size: (u32, u32),
        at: Placement,
    ) {
        let globals: [f32; 8] = [
            target_size.0 as f32,
            target_size.1 as f32,
            at.offset[0],
            at.offset[1],
            at.scale,
            0.0,
            0.0,
            0.0,
        ];
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
        let instances: &[Instance] = fx.instances();
        self.count = instances.len() as u32;
        if instances.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(instances);
        let fits = self.instances.as_ref().is_some_and(|b| b.size() >= bytes.len() as u64);
        if !fits {
            // Room for twice as many, so a frame that grows a little doesn't make a new buffer.
            self.instances = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprig fx instances"),
                size: (bytes.len() as u64 * 2).max(INSTANCE_STRIDE * 64),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.instances {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    /// Draws what [`FxRenderer::prepare`] uploaded into a render pass of yours, over what's there.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(buffer) = &self.instances else {
            return;
        };
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..u64::from(self.count) * INSTANCE_STRIDE));
        pass.draw(0..6, 0..self.count);
    }

    /// Draws what [`FxRenderer::prepare`] uploaded into `target`, over what's there, in a pass of its own:
    /// inside `scissor` (x, y, width, height) if given, as a canvas's [`HostDraw::scissor`] keeps it.
    ///
    /// [`HostDraw::scissor`]: https://docs.rs/sprig-wgpu
    pub fn draw_into(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, scissor: Option<[u32; 4]>) {
        if self.count == 0 {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprig fx"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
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
        if let Some([x, y, w, h]) = scissor {
            if w == 0 || h == 0 {
                return;
            }
            pass.set_scissor_rect(x, y, w, h);
        }
        self.draw(&mut pass);
    }

    /// `fx` drawn over `background` into an image of `size` pixels, read back: for tests and thumbnails, as
    /// [`crate::cpu::render`] draws it on the CPU. Needs a renderer made for `Rgba8Unorm`.
    pub fn capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fx: &Fx,
        size: (u32, u32),
        at: Placement,
        background: wgpu::Color,
    ) -> Image {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig fx image"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.prepare(device, queue, fx, (w, h), at);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let premultiplied = wgpu::Color {
                r: background.r * background.a,
                g: background.g * background.a,
                b: background.b * background.a,
                a: background.a,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sprig fx capture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(premultiplied),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw(&mut pass);
        }
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprig fx readback"),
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
