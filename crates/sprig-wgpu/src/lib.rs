//! Sprig's GPU renderer, on wgpu (native and WebGPU).
//!
//! A [`Renderer`] draws the draw data of Sprig's render core ([`sprig_render`]) with wgpu: instance records drawn
//! as instanced quads whose fragment shader computes the same analytic coverage as the CPU reference renderer
//! ([`sprig_paint::cpu`]), glyphs from an atlas the CPU reference's rasterizer fills, and opacity layers in
//! textures sized to their content. The core owns no GPU objects; this crate owns the buffers, textures and
//! pipeline, and is the model for a backend on another renderer (an engine's, a console's).
//!
//! A `canvas` element is where the host draws its own content, such as a game view or a forward-rendered
//! model, between Sprig's: [`Renderer::render_with`] stops at each one and hands the host the command encoder
//! and the target, then draws the rest of the page on top. A rectangular canvas is drawn straight into the
//! target, inside a scissor; a rounded one (or one in a rounded clip) gets a texture of its own, which Sprig
//! composites with antialiased corners.
//!
//! Upload happens in [`Renderer::prepare`], which a host calls only when the display list changed; drawing an
//! unchanged frame again is [`Renderer::render`] alone. When only some commands changed in place (a hover, a
//! color), [`Renderer::patch`] rewrites just their instances. Both stage what they write in memory the renderer
//! keeps from frame to frame, and the copies are recorded into the encoder of the next render.
//!
//! The target must be a non-sRGB format (`Rgba8Unorm`, `Bgra8Unorm`): Sprig blends in sRGB, as browsers do, and
//! an sRGB target would convert its colors.

use std::ops::Range;

mod backdrop;

use sprig_paint::cpu::Image;
use sprig_paint::{DisplayList, NodeId, Splice};
use sprig_render::{Buffer, GLOBALS_SIZE, GLOBALS_STRIDE, INSTANCE_STRIDE, PassItem, RenderCore, SHADER};
use sprig_text::GlyphSource;

pub use sprig_render::{ATLAS_BUDGET, ATLAS_PAGE, AtlasStats, IMAGE_ATLAS_BUDGET};
pub use wgpu;

/// What [`Renderer::render_with`] calls to draw a canvas.
type HostFn<'a> = dyn FnMut(&HostDraw<'_>, &mut wgpu::CommandEncoder) + 'a;

/// Where the host draws one `canvas`, handed to the callback of [`Renderer::render_with`].
#[derive(Debug)]
pub struct HostDraw<'a> {
    /// The canvas element.
    pub node: NodeId,
    /// What to draw into: the frame's target, an opacity layer's texture, or the canvas's own texture. Its
    /// format is the renderer's, and its contents are premultiplied, so draw with premultiplied alpha.
    pub target: &'a wgpu::TextureView,
    /// The target's size in pixels.
    pub target_size: (u32, u32),
    /// The page pixel at the target's top-left corner.
    pub origin: (f32, f32),
    /// The canvas's content box in target pixels: x, y, width, height. Set it as the viewport.
    pub rect: [f32; 4],
    /// Its corner radii, `[top-left, top-right, bottom-right, bottom-left]`. Sprig rounds the corners when it
    /// composites a canvas's own texture, so the host can ignore them.
    pub radii: [f32; 4],
    /// The target pixels the host may change: x, y, width, height. Set it as the scissor: outside it is the
    /// rest of the page.
    pub scissor: [u32; 4],
}

/// A layer texture, reused across frames by any pass it's big enough for: a pass draws into its top-left corner.
struct PoolTexture {
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    in_use: bool,
    /// Which texture it is, for the masks' bindings that name it.
    id: u64,
    /// The passes since one last drew into it: one idle for [`POOL_IDLE`] is let go of.
    idle: u32,
    /// For what a mask masks, drawn into it: it and the mask's texture (by id) bound
    /// together, kept while the mask's texture stays the same.
    masked: Option<(u64, wgpu::BindGroup)>,
}

/// Layer textures are made in steps of this many pixels a side, so a layer whose size changes a little each frame
/// (an animated mask's) draws into the same texture.
const POOL_STEP: u32 = 64;

/// The bytes of an effect draw's uniforms ([`sprig_fx::SHADER`]'s `Globals`).
const FX_GLOBALS_SIZE: u64 = 32;

/// The pipeline that draws effects' shapes into Sprig's targets, and its uniforms' layout (one binding, at a
/// dynamic offset for each draw).
fn fx_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sprig fx"),
        source: wgpu::ShaderSource::Wgsl(sprig_fx::SHADER.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sprig fx"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(FX_GLOBALS_SIZE),
            },
            count: None,
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sprig fx"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let attributes = wgpu::vertex_attr_array![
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
                array_stride: sprig_fx::INSTANCE_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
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
    (pipeline, layout)
}
/// The passes a layer texture is kept through unused, so a layer that shows every other frame or so keeps one.
const POOL_IDLE: u32 = 120;
/// How many times a pass's room (in steps) a pooled texture may have and still be given it, so a small layer
/// doesn't clear and keep a page-sized texture.
const POOL_SLACK: u64 = 4;

/// An atlas texture: the glyph atlas, or the image atlas.
struct AtlasTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: u32,
}

impl AtlasTexture {
    fn new(device: &wgpu::Device, size: u32) -> AtlasTexture {
        AtlasTexture::of(device, size, "sprig glyph atlas", wgpu::TextureFormat::R8Unorm)
    }

    fn of(device: &wgpu::Device, size: u32, label: &str, format: wgpu::TextureFormat) -> AtlasTexture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        AtlasTexture { texture, view, size }
    }
}

/// A growable GPU buffer.
struct GpuBuffer {
    buffer: wgpu::Buffer,
    capacity: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl GpuBuffer {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, capacity: u64) -> GpuBuffer {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        GpuBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage,
                mapped_at_creation: false,
            }),
            capacity,
            usage,
            label,
        }
    }

    /// Makes room for `capacity` bytes, replacing the buffer with an empty one that size if it's smaller.
    /// Returns whether it was replaced (so bind groups that use it must be made again).
    fn fit(&mut self, device: &wgpu::Device, capacity: u64) -> bool {
        let grew = capacity > self.capacity;
        if grew {
            *self = GpuBuffer::new(device, self.label, self.usage, capacity);
        }
        grew
    }
}

/// Buffer writes staged in memory kept from frame to frame, copied over at the start of the next render. A
/// write straight to the queue stages through a buffer of its own, new every time.
///
/// In a browser, the staging is two buffers the queue writes into, taking turns from one render to the next: a
/// belt's chunks there come back only after a trip to the GPU process and back, and a chunk not back in time is
/// a new mapped buffer, every frame the clock moves.
struct Uploads {
    belt: wgpu::util::StagingBelt,
    /// What one staging takes, gathered first: rows padded for an atlas write, every buffer write end to end.
    scratch: Vec<u8>,
    copies: Vec<Copy>,
    texels: Vec<TexelCopy>,
    #[cfg(target_arch = "wasm32")]
    web: WebStaging,
}

/// The browser's staging (see [`Uploads`]): writes since the last render go into one buffer, which the next
/// render's copies read, and later writes into the other, so none lands on what a recorded copy has yet to read.
#[cfg(target_arch = "wasm32")]
struct WebStaging {
    device: wgpu::Device,
    /// Known from the first upload on: [`Renderer::set_view`] and [`Renderer::set_time`] aren't handed it.
    queue: Option<wgpu::Queue>,
    buffers: [Option<(wgpu::Buffer, u64)>; 2],
    which: usize,
    used: u64,
}

#[cfg(target_arch = "wasm32")]
impl WebStaging {
    /// Writes `data` (a multiple of 4 bytes long) at an offset aligned to `align`; returns the buffer and the
    /// offset. A buffer that's outgrown is replaced: copies recorded from the old one keep it until they're done.
    fn stage(&mut self, queue: &wgpu::Queue, data: &[u8], align: u64) -> (wgpu::Buffer, u64) {
        let at = self.used.next_multiple_of(align.max(wgpu::COPY_BUFFER_ALIGNMENT));
        let end = at + data.len() as u64;
        let slot = &mut self.buffers[self.which];
        if slot.as_ref().is_none_or(|(_, capacity)| *capacity < end) {
            let capacity = end.next_power_of_two().max(Uploads::CHUNK);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprig staging"),
                size: capacity,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *slot = Some((buffer, capacity));
        }
        let buffer = slot
            .as_ref()
            .map(|(b, _)| b.clone())
            .expect("a staging buffer was just made");
        queue.write_buffer(&buffer, at, data);
        self.used = end;
        (buffer, at)
    }

    /// The copies from this buffer are recorded: later writes go into the other.
    fn recorded(&mut self) {
        self.which ^= 1;
        self.used = 0;
    }
}

/// A staged atlas write: rows `row` bytes apart from `at` in a staging buffer to a `width` by `height` region
/// of `texture` at (`x`, `y`).
struct TexelCopy {
    from: wgpu::Buffer,
    at: u64,
    row: u32,
    texture: wgpu::Texture,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// A staged write: `size` bytes from `at` in a staging buffer to `offset` in buffer `to`.
struct Copy {
    from: wgpu::Buffer,
    at: u64,
    to: Buffer,
    offset: u64,
    size: u64,
}

impl Uploads {
    /// The memory staging grows in.
    const CHUNK: u64 = 256 * 1024;

    fn new(device: &wgpu::Device) -> Uploads {
        Uploads {
            belt: wgpu::util::StagingBelt::new(device.clone(), Self::CHUNK),
            scratch: Vec::new(),
            copies: Vec::new(),
            texels: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            web: WebStaging {
                device: device.clone(),
                queue: None,
                buffers: [None, None],
                which: 0,
                used: 0,
            },
        }
    }

    /// Stages the core's atlas writes into `texture`, in one piece of staging memory with each row padded to
    /// the copy alignment; returns false, staging nothing, when that outgrows a chunk (a first frame's or a
    /// grown atlas's), which the caller writes to the queue instead: staging keeps what it grows to. Writes
    /// staged and not yet recorded keep later ones staged too, so that none lands before an earlier one.
    fn write_atlas(&mut self, core: &RenderCore, texture: &wgpu::Texture) -> bool {
        let pad = |w: u32| w.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let total: u64 = core
            .atlas_writes()
            .map(|w| u64::from(pad(w.width)) * u64::from(w.height))
            .sum();
        if total > Self::CHUNK && self.texels.is_empty() {
            return false;
        }
        if total == 0 {
            return true;
        }
        self.scratch.clear();
        self.scratch.resize(total as usize, 0);
        let mut at = 0;
        for w in core.atlas_writes() {
            let (width, row) = (w.width as usize, pad(w.width) as usize);
            for (y, src) in w.pixels.chunks_exact(width.max(1)).take(w.height as usize).enumerate() {
                self.scratch[at + y * row..at + y * row + width].copy_from_slice(src);
            }
            at += row * w.height as usize;
        }
        let (from, start) = self.stage(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
        let mut at = 0;
        for w in core.atlas_writes() {
            let row = pad(w.width) as usize;
            self.texels.push(TexelCopy {
                from: from.clone(),
                at: start + at as u64,
                row: row as u32,
                texture: texture.clone(),
                x: w.x,
                y: w.y,
                width: w.width,
                height: w.height,
            });
            at += row * w.height as usize;
        }
        true
    }

    /// Stages the core's buffer writes, all in one piece of staging memory: one staging buffer for a frame
    /// whose writes outgrow a chunk (a first frame's, say), not one for each.
    fn write_all(&mut self, core: &RenderCore) {
        let total: usize = core.writes().map(|w| w.data.len()).sum();
        if total == 0 {
            return;
        }
        // Natively, written straight into the staging memory rather than gathered first and copied again.
        #[cfg(not(target_arch = "wasm32"))]
        let (from, start) = self.stage_with(total, wgpu::MAP_ALIGNMENT, |out| {
            let mut at = 0;
            for w in core.writes() {
                out.slice(at..at + w.data.len()).copy_from_slice(w.data);
                at += w.data.len();
            }
        });
        #[cfg(target_arch = "wasm32")]
        let (from, start) = {
            self.scratch.clear();
            for w in core.writes() {
                self.scratch.extend_from_slice(w.data);
            }
            self.stage(wgpu::MAP_ALIGNMENT)
        };
        let mut at = 0;
        for w in core.writes() {
            self.copies.push(Copy {
                from: from.clone(),
                at: start + at as u64,
                to: w.buffer,
                offset: w.offset,
                size: w.data.len() as u64,
            });
            at += w.data.len();
        }
    }

    /// Stages the scratch at an offset aligned to `align`: returns the buffer it's in and the offset.
    fn stage(&mut self, align: u64) -> (wgpu::Buffer, u64) {
        // Copies and queue writes go in multiples of 4 bytes.
        let len = self
            .scratch
            .len()
            .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT as usize);
        self.scratch.resize(len, 0);
        #[cfg(target_arch = "wasm32")]
        if let Some(queue) = self.web.queue.clone() {
            return self.web.stage(&queue, &self.scratch, align);
        }
        let size = wgpu::BufferSize::new(len as u64).expect("nothing empty is staged");
        let slice = self
            .belt
            .allocate(size, wgpu::BufferSize::new(align).unwrap_or(wgpu::BufferSize::MIN));
        let (from, start) = (slice.buffer().clone(), slice.offset());
        slice
            .get_mapped_range_mut()
            .expect("staging is mapped")
            .slice(..len)
            .copy_from_slice(&self.scratch);
        (from, start)
    }

    /// Stages `len` bytes that `fill` writes, padded with zeros to a multiple of 4, straight into staging
    /// memory at an offset aligned to `align`: returns the buffer they're in and the offset.
    #[cfg(not(target_arch = "wasm32"))]
    fn stage_with(
        &mut self,
        len: usize,
        align: u64,
        fill: impl FnOnce(&mut wgpu::WriteOnly<'_, [u8]>),
    ) -> (wgpu::Buffer, u64) {
        let padded = len.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT as usize);
        let size = wgpu::BufferSize::new(padded as u64).expect("nothing empty is staged");
        let slice = self
            .belt
            .allocate(size, wgpu::BufferSize::new(align).unwrap_or(wgpu::BufferSize::MIN));
        let (from, start) = (slice.buffer().clone(), slice.offset());
        let mut mapped = slice.get_mapped_range_mut().expect("staging is mapped");
        fill(&mut mapped.slice(..len));
        mapped.slice(len..padded).fill(0);
        (from, start)
    }

    /// Records the copies staged into `encoder`; their memory comes back once it's submitted and the GPU is
    /// done with it.
    fn record(&mut self, encoder: &mut wgpu::CommandEncoder, buffers: &[GpuBuffer; 9]) {
        if self.copies.is_empty() && self.texels.is_empty() {
            return;
        }
        for c in self.copies.drain(..) {
            encoder.copy_buffer_to_buffer(&c.from, c.at, &buffers[c.to as usize].buffer, c.offset, c.size);
        }
        for c in self.texels.drain(..) {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &c.from,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: c.at,
                        bytes_per_row: Some(c.row),
                        rows_per_image: Some(c.height),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &c.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: c.x, y: c.y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: c.width,
                    height: c.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.belt.finish_and_recall_on_submit(encoder);
        #[cfg(target_arch = "wasm32")]
        self.web.recorded();
    }
}

/// Draws Sprig display lists with wgpu.
pub struct Renderer {
    /// The draw data.
    core: RenderCore,
    pipeline: wgpu::RenderPipeline,
    /// The target format, which layers and canvas textures share.
    format: wgpu::TextureFormat,
    layout0: wgpu::BindGroupLayout,
    layout1: wgpu::BindGroupLayout,
    /// The core's buffers, by [`Buffer`].
    buffers: [GpuBuffer; 9],
    /// The device, kept to grow the effects' buffer when only the time changes.
    device: wgpu::Device,
    /// What draws the effects' shapes ([`PassItem::Effect`]), and its uniforms' bind group.
    fx_pipeline: wgpu::RenderPipeline,
    fx_layout: wgpu::BindGroupLayout,
    fx_bind: Option<wgpu::BindGroup>,
    uploads: Uploads,
    bind0: Option<wgpu::BindGroup>,
    /// Bound at group 1 when nothing samples a layer.
    no_layer: wgpu::BindGroup,
    /// A 1 by 1 texture, for the bindings nothing samples.
    empty_view: wgpu::TextureView,
    atlas: AtlasTexture,
    /// The image atlas, made when the first image is drawn.
    images: Option<AtlasTexture>,
    pool: Vec<PoolTexture>,
    /// The id the next pool texture gets.
    pool_ids: u64,
    /// By pass, the pool texture it draws into (none for the root, or a pass that draws nothing).
    pass_textures: Vec<Option<usize>>,
    /// By layer target ([`RenderCore::targets`]), its pool texture.
    target_textures: Vec<usize>,
    /// What the root target is cleared to first, if anything (see [`Renderer::set_backdrop`]).
    backdrop: Option<wgpu::Color>,
}

impl Renderer {
    /// A renderer drawing into targets of `format`, which must not be an sRGB format.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Renderer {
        assert!(
            !format.is_srgb(),
            "Sprig blends in sRGB: use a non-sRGB target format or view"
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprig paint"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprig paint"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(GLOBALS_SIZE),
                    },
                    count: None,
                },
                storage(1),
                storage(2),
                texture(3),
                storage(4),
                storage(5),
                texture(6),
            ],
        });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprig layer"),
            entries: &[texture(0), texture(1)],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprig paint"),
            bind_group_layouts: &[Some(&layout0), Some(&layout1)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32x4];
        let color_attrs = wgpu::vertex_attr_array![2 => Uint32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprig paint"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<u32>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &color_attrs,
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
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
        let empty = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig no layer"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let empty_view = empty.create_view(&wgpu::TextureViewDescriptor::default());
        let no_layer = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprig no layer"),
            layout: &layout1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&empty_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&empty_view),
                },
            ],
        });
        let core = RenderCore::new(device.limits().max_texture_dimension_2d);
        let buffer = |b: Buffer, label, usage| GpuBuffer::new(device, label, usage, core.capacity(b));
        let buffers = [
            buffer(Buffer::Instances, "sprig instances", wgpu::BufferUsages::VERTEX),
            buffer(Buffer::Colors, "sprig colors", wgpu::BufferUsages::VERTEX),
            buffer(Buffer::Colds, "sprig cold records", wgpu::BufferUsages::STORAGE),
            buffer(Buffer::Clips, "sprig clips", wgpu::BufferUsages::STORAGE),
            buffer(Buffer::Stops, "sprig stops", wgpu::BufferUsages::STORAGE),
            buffer(Buffer::Xforms, "sprig transforms", wgpu::BufferUsages::STORAGE),
            buffer(Buffer::Globals, "sprig globals", wgpu::BufferUsages::UNIFORM),
            buffer(Buffer::Effects, "sprig effects", wgpu::BufferUsages::VERTEX),
            buffer(
                Buffer::EffectGlobals,
                "sprig effect globals",
                wgpu::BufferUsages::UNIFORM,
            ),
        ];
        let (fx_pipeline, fx_layout) = fx_pipeline(device, format);
        Renderer {
            atlas: AtlasTexture::new(device, core.atlas_size()),
            images: None,
            core,
            pipeline,
            format,
            layout0,
            layout1,
            buffers,
            device: device.clone(),
            fx_pipeline,
            fx_layout,
            fx_bind: None,
            uploads: Uploads::new(device),
            bind0: None,
            no_layer,
            empty_view,
            pool: Vec::new(),
            pool_ids: 0,
            pass_textures: Vec::new(),
            target_textures: Vec::new(),
            backdrop: None,
        }
    }

    /// The draw data it draws.
    pub fn core(&self) -> &RenderCore {
        &self.core
    }

    /// Caps the bytes the atlas of glyph and path masks may take, and lets its least recently used pages go past
    /// that: see [`RenderCore::set_atlas_budget`].
    pub fn set_atlas_budget(&mut self, bytes: u64) {
        self.core.set_atlas_budget(bytes);
    }

    /// How full the atlas is, and what it has let go of: see [`RenderCore::atlas_stats`].
    pub fn atlas_stats(&self) -> AtlasStats {
        self.core.atlas_stats()
    }

    /// Caps the bytes the atlas of images may take: see [`RenderCore::set_image_atlas_budget`]. Its texture is
    /// made only once a page draws an image.
    pub fn set_image_atlas_budget(&mut self, bytes: u64) {
        self.core.set_image_atlas_budget(bytes);
    }

    /// How full the image atlas is: see [`RenderCore::image_atlas_stats`].
    pub fn image_atlas_stats(&self) -> AtlasStats {
        self.core.image_atlas_stats()
    }

    /// What the root target is cleared to before the page is drawn, premultiplied, as wgpu clears: none at
    /// first, so the page draws over what the target holds, an engine's frame say, and shows it where it and its
    /// canvas ([`RenderCore::canvas`]) are see-through. A window with nothing under the page clears it, to white
    /// as a browser does, or to transparent for a window the desktop shows through.
    pub fn set_backdrop(&mut self, backdrop: Option<wgpu::Color>) {
        self.backdrop = backdrop;
    }

    /// Caps the texels the layers of a frame may have: see [`RenderCore::set_layer_budget`].
    pub fn set_layer_budget(&mut self, texels: u64) {
        self.core.set_layer_budget(texels);
    }

    /// Uploads a display list (in device pixels: see [`DisplayList::scaled`]) to draw with [`Renderer::render`].
    /// Glyphs not drawn before are rasterized into the atlas from the outlines `engine` gives: the document's
    /// [`TextEngine`](sprig_text::TextEngine), or a [`Glyphs`](sprig_text::Glyphs) of the renderer's own when it draws on
    /// another thread.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        list: &DisplayList,
        engine: &mut dyn GlyphSource,
    ) {
        self.core.prepare(list, engine);
        self.sync(device, queue, true);
    }

    /// Updates the commands in `ranges` (indices into `list.cmds`) after they changed in place, with the list's
    /// length and every other command the same (its page size may differ): the display list
    /// [`Renderer::prepare`] last uploaded, patched.
    /// Only their instances are rewritten, in the room each command was given (glyph runs get some to spare, and
    /// unused instances draw nothing). A change that can't be patched (one that needs more instances than that,
    /// or draws outside its layer's texture) falls back to [`Renderer::prepare`]; returns whether it patched.
    pub fn patch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        list: &DisplayList,
        ranges: &[Range<usize>],
        engine: &mut dyn GlyphSource,
    ) -> bool {
        let patched = self.core.patch(list, ranges, engine);
        self.sync(device, queue, !patched);
        patched
    }

    /// Updates the display list [`Renderer::prepare`] last uploaded after `edit` took commands out of it and put
    /// others in ([`Splice`]): only what was added is built and uploaded. One that
    /// can't be spliced falls back to [`Renderer::prepare`]; returns whether it spliced.
    pub fn splice(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        list: &DisplayList,
        edit: &Splice,
        engine: &mut dyn GlyphSource,
    ) -> bool {
        let spliced = self.core.splice(list, edit, engine);
        self.sync(device, queue, !spliced);
        spliced
    }

    /// Brings the GPU objects up to the core: buffers and the atlas big enough, its writes staged, and (after a
    /// full build, `passes` true) a texture for each pass.
    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, passes: bool) {
        #[cfg(target_arch = "wasm32")]
        if self.uploads.web.queue.is_none() {
            self.uploads.web.queue = Some(queue.clone());
        }
        let mut rebind = self.bind0.is_none();
        if self.atlas.size != self.core.atlas_size() {
            self.atlas = AtlasTexture::new(device, self.core.atlas_size());
            rebind = true;
        }
        // Small writes go with the buffers' through staging kept from frame to frame; big ones to the queue.
        let staged = self.uploads.write_atlas(&self.core, &self.atlas.texture);
        for w in self.core.atlas_writes().filter(|_| !staged) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: w.x, y: w.y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                w.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w.width),
                    rows_per_image: Some(w.height),
                },
                wgpu::Extent3d {
                    width: w.width,
                    height: w.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        // The image atlas, once something draws an image: one replaced starts empty, and the core sends every image
        // drawn again.
        let size = self.core.image_atlas_size();
        let writes = self.core.image_writes().next().is_some();
        let replace = match &self.images {
            Some(t) => t.size != size,
            None => writes,
        };
        if replace {
            self.images =
                writes.then(|| AtlasTexture::of(device, size, "sprig image atlas", wgpu::TextureFormat::Rgba8Unorm));
            rebind = true;
        }
        if let Some(images) = &self.images {
            for w in self.core.image_writes() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &images.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: w.x, y: w.y, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    w.pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w.width * 4),
                        rows_per_image: Some(w.height),
                    },
                    wgpu::Extent3d {
                        width: w.width,
                        height: w.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        for (b, gpu) in Buffer::ALL.into_iter().zip(&mut self.buffers) {
            // The instances' and colors' buffers are bound per draw, not in the bind group.
            rebind |= gpu.fit(device, self.core.capacity(b))
                && !matches!(b, Buffer::Instances | Buffer::Colors | Buffer::Effects);
        }
        if rebind {
            self.bind(device);
        }
        self.flush();
        if passes {
            self.pass_textures(device);
        }
    }

    /// Stages the core's buffer writes, which fit the buffers as they are.
    fn flush(&mut self) {
        self.uploads.write_all(&self.core);
        self.core.clear_writes();
    }

    /// Gives each layer target a texture from the pool, and each pass the one it draws into.
    fn pass_textures(&mut self, device: &wgpu::Device) {
        // Only here, before any is given out, are textures let go of: the indices given out stay put.
        for t in &mut self.pool {
            t.idle = if t.in_use { 0 } else { t.idle + 1 };
            t.in_use = false;
        }
        self.pool.retain(|t| t.idle < POOL_IDLE);
        let mut targets = std::mem::take(&mut self.target_textures);
        targets.clear();
        for t in 0..self.core.targets().len() {
            let size = self.core.targets()[t];
            targets.push(self.pool_texture(device, size));
        }
        let mut textures = std::mem::take(&mut self.pass_textures);
        textures.clear();
        textures.extend(self.core.passes().iter().enumerate().map(|(i, pass)| {
            let t = pass.target.checked_sub(1).filter(|_| i > 0 && pass.composited);
            t.map(|t| targets[t])
        }));
        self.target_textures = targets;
        // What a mask masks samples its own texture and the mask's (often the same one, shared): bound together
        // once, and again only when it draws with another mask texture. Without a mask, it's the texture's own
        // binding.
        for p in 0..self.core.passes().len() {
            for i in 0..self.core.passes()[p].items.len() {
                let PassItem::Masked(content, mask, _) = self.core.passes()[p].items[i] else {
                    continue;
                };
                let Some(t) = textures[content] else { continue };
                let Some(mask) = mask.and_then(|m| textures[m]) else {
                    continue;
                };
                let id = self.pool[mask].id;
                if self.pool[t].masked.as_ref().is_some_and(|(was, _)| *was == id) {
                    continue;
                }
                let bind = self.layer_bind(device, &self.pool[t].view, &self.pool[mask].view);
                self.pool[t].masked = Some((id, bind));
            }
        }
        self.pass_textures = textures;
    }

    /// Sets the time transitions are drawn at, in seconds on the document's clock ([`DisplayList::time`]): a
    /// write of four bytes, with nothing else uploaded. A host calls it each frame a transition runs, when the
    /// display list didn't change (prepare and patch take the time from the list).
    pub fn set_time(&mut self, seconds: f64) {
        self.core.set_time(seconds);
        // An effect's frame may draw more shapes than the last: a vertex buffer, in no bind group.
        let effects = &mut self.buffers[Buffer::Effects as usize];
        effects.fit(&self.device, self.core.capacity(Buffer::Effects));
        self.flush();
    }

    /// Forgets the glyphs and paths the atlas holds, for a display list whose fonts aren't the last one's (see
    /// [`RenderCore::forget_glyphs`]): after a host reads its page again, say.
    pub fn forget_glyphs(&mut self) {
        self.core.forget_glyphs();
    }

    /// Bytes the last [`Renderer::prepare`] or [`Renderer::patch`] wrote to GPU buffers (not counting glyphs
    /// added to the atlas).
    pub fn uploaded(&self) -> u64 {
        self.core.uploaded()
    }

    /// Makes the bind group of the paint buffers and the atlas again, after a buffer was replaced.
    fn bind(&mut self, device: &wgpu::Device) {
        let buffer = |b: Buffer| self.buffers[b as usize].buffer.as_entire_binding();
        self.bind0 = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprig paint"),
            layout: &self.layout0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.buffers[Buffer::Globals as usize].buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(GLOBALS_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer(Buffer::Clips),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer(Buffer::Stops),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: buffer(Buffer::Xforms),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: buffer(Buffer::Colds),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        self.images.as_ref().map_or(&self.empty_view, |t| &t.view),
                    ),
                },
            ],
        }));
        self.fx_bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprig fx"),
            layout: &self.fx_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.buffers[Buffer::EffectGlobals as usize].buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(FX_GLOBALS_SIZE),
                }),
            }],
        }));
    }

    /// Sets the size of the target [`Renderer::render`] draws into and the page pixel at its top-left corner.
    /// It's one small write: scrolling and resizing the target don't need a new [`Renderer::prepare`].
    pub fn set_view(&mut self, size: (u32, u32), origin: (f32, f32)) {
        self.core.set_view(size, origin);
        self.flush();
    }

    /// A group 1 binding of a layer texture, and a mask's.
    fn layer_bind(
        &self,
        device: &wgpu::Device,
        layer: &wgpu::TextureView,
        mask: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprig layer"),
            layout: &self.layout1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(layer),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
            ],
        })
    }

    /// An unused pool texture at least `size`, the smallest there is (within [`POOL_SLACK`]), or a new one a
    /// step bigger on each side.
    fn pool_texture(&mut self, device: &wgpu::Device, size: (u32, u32)) -> usize {
        let step = |n: u32| n.max(1).div_ceil(POOL_STEP) * POOL_STEP;
        let room = |s: (u32, u32)| u64::from(s.0) * u64::from(s.1);
        let size = (step(size.0), step(size.1));
        let fits = self
            .pool
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.in_use && t.size.0 >= size.0 && t.size.1 >= size.1)
            .filter(|(_, t)| room(t.size) <= POOL_SLACK * room(size))
            .min_by_key(|(_, t)| room(t.size))
            .map(|(i, _)| i);
        if let Some(i) = fits {
            self.pool[i].in_use = true;
            return i;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig layer"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            // Copies too, so a host can fill a canvas with a copy, and a backdrop filter copy what's under it.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.layer_bind(device, &view, &self.empty_view);
        self.pool_ids += 1;
        self.pool.push(PoolTexture {
            size,
            texture,
            view,
            bind_group,
            in_use: true,
            id: self.pool_ids,
            idle: 0,
            masked: None,
        });
        self.pool.len() - 1
    }

    /// Draws the prepared list into `target`, whose top-left corner shows page pixel (0, 0) unless
    /// [`Renderer::set_view`] moved it. The target is cleared to the page's canvas color first. Canvases show
    /// what's under them; [`Renderer::render_with`] lets the host draw into them.
    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        self.draw(encoder, target, None);
    }

    /// Records what [`Renderer::prepare`], [`Renderer::patch`] and [`Renderer::set_view`] staged into
    /// `encoder`, to land when it's submitted. Rendering does this first; a host that submits uploads apart
    /// from drawing calls it itself.
    pub fn record_uploads(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.uploads.record(encoder, &self.buffers);
    }

    /// Draws the prepared list into `target` as [`Renderer::render`] does, calling `host` once for each
    /// visible `canvas` to draw its content with the same encoder: what's under the canvas is drawn by then,
    /// and what's over it is drawn after. The host records its own passes (with its own depth buffer, say) and
    /// keeps to [`HostDraw::scissor`]. A rectangular canvas costs a render pass break; a rounded one, a pass
    /// into its own texture (those are called first, before the passes they're composited into).
    pub fn render_with(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        mut host: impl FnMut(&HostDraw<'_>, &mut wgpu::CommandEncoder),
    ) {
        self.draw(encoder, target, Some(&mut host));
    }

    fn draw(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        mut host: Option<&mut HostFn<'_>>,
    ) {
        self.uploads.record(encoder, &self.buffers);
        let Some(bind0) = &self.bind0 else { return };
        if !self.core.is_prepared() {
            return;
        }
        let instances = &self.buffers[Buffer::Instances as usize].buffer;
        let colors = &self.buffers[Buffer::Colors as usize].buffer;
        let effects = &self.buffers[Buffer::Effects as usize].buffer;
        let root_size = target.texture().size();
        // Deeper layers' targets come later: drawing from the last to the first, then the frame, finishes every
        // layer before the pass that composites it. A target is one render pass, whatever shares it.
        for t in (0..=self.target_textures.len()).rev() {
            // A layer's target starts clear; the root starts as the backdrop, or as it is. The canvas color is an
            // instance of the root pass.
            let (view, first, size) = match t.checked_sub(1) {
                Some(k) => (
                    &self.pool[self.target_textures[k]].view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    Some(self.core.targets()[k]),
                ),
                None => (
                    target,
                    self.backdrop.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    None,
                ),
            };
            let begin = |encoder: &mut wgpu::CommandEncoder, load| {
                let mut rp = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("sprig paint"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    })
                    .forget_lifetime();
                rp.set_pipeline(&self.pipeline);
                // A target draws into the top-left corner of a texture that may be bigger.
                if let Some((w, h)) = size {
                    rp.set_viewport(0.0, 0.0, w.max(1) as f32, h.max(1) as f32, 0.0, 1.0);
                }
                rp.set_bind_group(1, &self.no_layer, &[]);
                rp.set_vertex_buffer(0, instances.slice(..));
                rp.set_vertex_buffer(1, colors.slice(..));
                rp
            };
            let mut rp: Option<wgpu::RenderPass<'static>> = None;
            let mut load = first;
            for (i, pass) in self.core.passes().iter().enumerate().rev() {
                let drawn = if i == 0 {
                    t == 0
                } else {
                    // A backdrop's passes draw when the pass under it gets there.
                    t > 0 && pass.composited && !pass.late && pass.target == t
                };
                if !drawn {
                    continue;
                }
                // Each pass draws with its own uniforms, in its own rectangle of the target.
                let scissor = (t > 0).then(|| {
                    let (w, h) = pass.size();
                    (pass.offset[0], pass.offset[1], w, h)
                });
                let enter = |rp: &mut wgpu::RenderPass<'static>| {
                    rp.set_bind_group(0, bind0, &[(i as u64 * GLOBALS_STRIDE) as u32]);
                    if let Some((x, y, w, h)) = scissor {
                        rp.set_scissor_rect(x, y, w, h);
                    }
                };
                let mut open = |rp: &mut Option<wgpu::RenderPass<'static>>, encoder: &mut wgpu::CommandEncoder| {
                    if rp.is_none() {
                        let mut new = begin(encoder, load);
                        load = wgpu::LoadOp::Load;
                        enter(&mut new);
                        *rp = Some(new);
                    }
                };
                match rp.as_mut() {
                    Some(rp) => enter(rp),
                    // The first opens the target, clearing it or loading it.
                    None => open(&mut rp, encoder),
                }
                for item in &pass.items {
                    match item {
                        PassItem::Instances(range) => {
                            open(&mut rp, encoder);
                            let rp = rp.as_mut().expect("open");
                            rp.draw(0..4, range.clone());
                        }
                        PassItem::Layer(child, instance) => {
                            let Some(c) = self.pass_textures[*child] else { continue };
                            open(&mut rp, encoder);
                            let rp = rp.as_mut().expect("open");
                            rp.set_bind_group(1, &self.pool[c].bind_group, &[]);
                            rp.draw(0..4, *instance..*instance + 1);
                            rp.set_bind_group(1, &self.no_layer, &[]);
                        }
                        PassItem::Masked(content, mask, instance) => {
                            let Some(c) = self.pass_textures[*content] else {
                                continue;
                            };
                            let bind = match mask.and_then(|m| self.pass_textures[m]) {
                                Some(_) => match &self.pool[c].masked {
                                    Some((_, bind)) => bind,
                                    None => continue,
                                },
                                None => &self.pool[c].bind_group,
                            };
                            open(&mut rp, encoder);
                            let rp = rp.as_mut().expect("open");
                            rp.set_bind_group(1, bind, &[]);
                            rp.draw(0..4, *instance..*instance + 1);
                            rp.set_bind_group(1, &self.no_layer, &[]);
                        }
                        PassItem::Effect(e) => {
                            let (Some(fx_bind), Some(place)) = (&self.fx_bind, self.core.effect_place(i, *e)) else {
                                continue;
                            };
                            let Some([x, y, w, h]) = keep_to(place.scissor, t, root_size) else {
                                continue;
                            };
                            open(&mut rp, encoder);
                            let rp = rp.as_mut().expect("open");
                            rp.set_pipeline(&self.fx_pipeline);
                            rp.set_bind_group(0, fx_bind, &[place.globals as u32]);
                            rp.set_vertex_buffer(0, effects.slice(..));
                            rp.set_scissor_rect(x, y, w, h);
                            rp.draw(0..6, place.instances);
                            // Back to the paint pipeline, with the pass's bindings and rectangle.
                            rp.set_pipeline(&self.pipeline);
                            rp.set_bind_group(1, &self.no_layer, &[]);
                            rp.set_vertex_buffer(0, instances.slice(..));
                            rp.set_vertex_buffer(1, colors.slice(..));
                            if scissor.is_none() {
                                rp.set_scissor_rect(0, 0, root_size.width, root_size.height);
                            }
                            enter(rp);
                        }
                        PassItem::Backdrop(k) => {
                            // What's under it is drawn: the target is open (cleared, if it clears) and closed for
                            // the copy, and opens again over what it holds.
                            open(&mut rp, encoder);
                            drop(rp.take());
                            let source = match t.checked_sub(1) {
                                Some(k) => &self.pool[self.target_textures[k]].texture,
                                None => target.texture(),
                            };
                            self.draw_backdrop(encoder, bind0, source, i, *k);
                        }
                        PassItem::Host(h) => {
                            let Some(host) = host.as_mut() else { continue };
                            let Some(place) = self.core.host_place(i, *h) else {
                                continue;
                            };
                            let Some(scissor) = keep_to(place.scissor, t, root_size) else {
                                continue;
                            };
                            // The host's passes go between Sprig's.
                            drop(rp.take());
                            host(
                                &HostDraw {
                                    node: place.node,
                                    target: view,
                                    target_size: place.target_size,
                                    origin: place.origin,
                                    rect: place.rect,
                                    radii: place.radii,
                                    scissor,
                                },
                                encoder,
                            );
                        }
                    }
                }
            }
        }
    }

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

/// A device for headless rendering (tests, `sprig render --gpu`): the default adapter, or `None` when there's
/// no GPU (or software rasterizer) to use.
#[cfg(not(target_arch = "wasm32"))]
pub fn headless_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("sprig"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        trace: wgpu::Trace::Off,
    }))
    .ok()
}

/// A minimal blocking executor: wgpu's native futures resolve after a poll, or at once.
#[cfg(not(target_arch = "wasm32"))]
pub fn block_on<F: Future>(f: F) -> F::Output {
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    struct Thread(std::thread::Thread);
    impl Wake for Thread {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Thread(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// `scissor` kept inside the root target when it's for the root (`target` 0): the root's frame is the list's
/// bounds when no view was set, and they can run past a target smaller than the page. `None` when nothing is left.
fn keep_to(scissor: [u32; 4], target: usize, root: wgpu::Extent3d) -> Option<[u32; 4]> {
    let [x, y, mut w, mut h] = scissor;
    if target == 0 {
        w = w.min(root.width.saturating_sub(x));
        h = h.min(root.height.saturating_sub(y));
    }
    (w > 0 && h > 0).then_some([x, y, w, h])
}
