//! Growable GPU buffers, and the staging that carries the core's writes into them and the atlas.

use sprig_render::{Buffer, RenderCore};

/// A growable GPU buffer.
pub(crate) struct GpuBuffer {
    pub(crate) buffer: wgpu::Buffer,
    capacity: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl GpuBuffer {
    pub(crate) fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        capacity: u64,
    ) -> GpuBuffer {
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
    pub(crate) fn fit(&mut self, device: &wgpu::Device, capacity: u64) -> bool {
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
pub(crate) struct Uploads {
    belt: wgpu::util::StagingBelt,
    /// What one staging takes, gathered first: rows padded for an atlas write, every buffer write end to end.
    scratch: Vec<u8>,
    copies: Vec<Copy>,
    texels: Vec<TexelCopy>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) web: WebStaging,
}

/// The browser's staging (see [`Uploads`]): writes since the last render go into one buffer, which the next
/// render's copies read, and later writes into the other, so none lands on what a recorded copy has yet to read.
#[cfg(target_arch = "wasm32")]
pub(crate) struct WebStaging {
    device: wgpu::Device,
    /// Known from the first upload on: [`Renderer::set_view`](crate::Renderer::set_view) and
    /// [`Renderer::set_time`](crate::Renderer::set_time) aren't handed it.
    pub(crate) queue: Option<wgpu::Queue>,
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

    pub(crate) fn new(device: &wgpu::Device) -> Uploads {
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
    pub(crate) fn write_atlas(&mut self, core: &RenderCore, texture: &wgpu::Texture) -> bool {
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
    pub(crate) fn write_all(&mut self, core: &RenderCore) {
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
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, buffers: &[GpuBuffer; 9]) {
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
