//! The GPU upload the immediate mode libraries' renderers make every frame, timed with the frame as Sprig's own is:
//! the frame's vertices and indices written into a staging belt and copied into GPU buffers on the same device,
//! as their wgpu backends do. Submitting is the host's part, outside the timed frame, as it is for Sprig.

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
}

thread_local! {
    static UPLOAD: RefCell<Option<Upload>> = const { RefCell::new(None) };
}

/// Staging memory comes in chunks this big: big enough for a whole frame of the biggest scene, so no frame makes
/// a staging buffer of its own.
const CHUNK: u64 = 8 << 20;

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
        });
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
