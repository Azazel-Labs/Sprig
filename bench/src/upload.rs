//! The GPU upload the immediate mode libraries' renderers make every frame, timed with the frame as Sprig's own is:
//! the frame's vertices and indices written into a staging belt and copied into GPU buffers on the same device,
//! and their font textures written through the queue, as their wgpu backends do. Submitting is the host's part,
//! outside the timed frame, as it is for Sprig.

use std::cell::RefCell;

/// A vertex as both libraries lay theirs out: position, texture coordinates and a packed color.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: u32,
}

struct Upload {
    device: wgpu::Device,
    queue: wgpu::Queue,
    belt: wgpu::util::StagingBelt,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    encoder: Option<wgpu::CommandEncoder>,
    font: Option<wgpu::Texture>,
}

thread_local! {
    static UPLOAD: RefCell<Option<Upload>> = const { RefCell::new(None) };
}

/// Staging memory comes in chunks at least this big (a write bigger than it gets a chunk its size), as Sprig's
/// renderer has it.
const CHUNK: u64 = 256 * 1024;

/// Uploads go to `gpu` from now on; with none, staging does nothing.
pub fn init(gpu: Option<(wgpu::Device, wgpu::Queue)>) {
    UPLOAD.with_borrow_mut(|u| {
        *u = gpu.map(|(device, queue)| Upload {
            belt: wgpu::util::StagingBelt::new(device.clone(), CHUNK),
            device,
            queue,
            vertices: None,
            indices: None,
            encoder: None,
            font: None,
        });
    });
}

/// Lets go of the staging memory and the buffers, as a new renderer starts without them: the next frame makes
/// them again. The font texture stays, as a renderer makes its own when it's made.
pub fn fresh() {
    UPLOAD.with_borrow_mut(|u| {
        let Some(u) = u else { return };
        u.belt = wgpu::util::StagingBelt::new(u.device.clone(), CHUNK);
        u.vertices = None;
        u.indices = None;
    });
}

/// Writes `pixels` to the font texture: `size` texels of `texel` bytes each (4 for RGBA, 1 for coverage) at
/// `origin`, or as the whole texture when there's none, which makes the texture again when its size or format
/// changes.
pub fn texture(origin: Option<[u32; 2]>, size: [u32; 2], texel: u32, pixels: &[u8]) {
    UPLOAD.with_borrow_mut(|u| {
        let Some(u) = u else { return };
        let format = match texel {
            4 => wgpu::TextureFormat::Rgba8Unorm,
            1 => wgpu::TextureFormat::R8Unorm,
            _ => panic!("a font texture of {texel}-byte texels"),
        };
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        if origin.is_none()
            && u.font
                .as_ref()
                .is_none_or(|t| t.size() != extent || t.format() != format)
        {
            u.font = Some(u.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("immediate mode font"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let texture = u.font.as_ref().expect("the whole font texture before a part of it");
        let [x, y] = origin.unwrap_or([0, 0]);
        u.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * texel),
                rows_per_image: Some(size[1]),
            },
            extent,
        );
    });
}

/// Whether frames upload what they draw.
pub fn enabled() -> bool {
    UPLOAD.with_borrow(Option::is_some)
}

const VERTEX: usize = size_of::<Vertex>();

/// Stages a frame of `count` vertices, and `index_bytes` bytes of indices in `indices`' slices, written straight
/// into staging memory, and records their copies into the GPU's buffers.
pub fn stage<'a>(
    count: usize,
    vertices: impl Iterator<Item = Vertex>,
    index_bytes: usize,
    indices: impl Iterator<Item = &'a [u8]>,
) {
    UPLOAD.with_borrow_mut(|u| {
        let Some(u) = u else { return };
        let vertex_bytes = (count * VERTEX) as u64;
        // Copies move whole four-byte words.
        let index_size = (index_bytes as u64).next_multiple_of(4);
        let (Some(vsize), Some(isz)) = (wgpu::BufferSize::new(vertex_bytes), wgpu::BufferSize::new(index_size)) else {
            return;
        };
        let vertex_buffer = grown(&u.device, &mut u.vertices, vertex_bytes, wgpu::BufferUsages::VERTEX);
        let index_buffer = grown(&u.device, &mut u.indices, index_size, wgpu::BufferUsages::INDEX);
        let encoder = u
            .encoder
            .get_or_insert_with(|| u.device.create_command_encoder(&Default::default()));
        let mut vview = u.belt.write_buffer(encoder, &vertex_buffer, 0, vsize);
        let mut iview = u.belt.write_buffer(encoder, &index_buffer, 0, isz);
        let (slots, _) = vview.slice(..).into_chunks::<VERTEX>();
        slots.write_iter(vertices.map(bytemuck::cast::<Vertex, [u8; VERTEX]>));
        let mut rest = iview.slice(..index_bytes);
        for part in indices {
            rest.split_off(..part.len())
                .expect("the indices counted")
                .copy_from_slice(part);
        }
    });
}

/// The buffer in `slot`, made bigger first if it holds less than `size` bytes.
fn grown(device: &wgpu::Device, slot: &mut Option<wgpu::Buffer>, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    if slot.as_ref().is_none_or(|b| b.size() < size) {
        *slot = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("immediate mode upload"),
            size: size.next_power_of_two(),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    slot.clone().expect("a buffer")
}

/// Submits the frame's uploads: the host's part of a frame.
pub fn submit() {
    UPLOAD.with_borrow_mut(|u| {
        let Some(u) = u else { return };
        if let Some(encoder) = u.encoder.take() {
            u.belt.finish();
            u.queue.submit([encoder.finish()]);
            u.belt.recall();
        }
    });
}
