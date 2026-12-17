//! Timing a captured frame on this machine's GPU, for `sprig capture --gpu-time`.
//!
//! A GPU changes its clock as it likes: in steps that change a frame's time by a quarter or more and hold for many
//! frames, and an integrated one with the power the processor leaves it. So each run of the frame is timed with a
//! fixed reference drawn in the same submission, whose time follows the clock as the frame's does; a part of a
//! frame is timed against the whole, taken out and left in by turns, as a share of the whole. Times are given at
//! the fastest clock the reference saw, and as a multiple of the reference, which is what compares between runs.

use sprig::gpu::{GpuFrameTime, GpuPass, wgpu};
use sprig::render::capture::FrameCapture;

/// How many times each timing is repeated.
const RUNS: usize = 15;

/// The reference: each pixel of the target runs a fixed chain of arithmetic, as the paint shader's fragments do.
const REFERENCE: &str = r"
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    var x = p.x * 0.001;
    var y = p.y * 0.001;
    for (var i = 0; i < 24; i++) {
        x = fract(x * 1.37 + y);
        y = fract(y * 0.73 + x * x);
    }
    return vec4(x, y, 0.0, 1.0);
}
";

/// The reference's target, a side: fixed, so its time is the same work whatever the frame's size.
const REFERENCE_SIZE: u32 = 1024;

/// The reference pass, and the queries that time it.
struct Reference {
    pipeline: wgpu::RenderPipeline,
    target: wgpu::TextureView,
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// Nanoseconds a timestamp tick.
    period: f64,
}

impl Reference {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Reference {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprig gpu reference"),
            source: wgpu::ShaderSource::Wgsl(REFERENCE.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprig gpu reference"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("sprig gpu reference"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprig gpu reference"),
                size: 2 * wgpu::QUERY_SIZE as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        Reference {
            pipeline,
            target: target(device, (REFERENCE_SIZE, REFERENCE_SIZE)),
            queries,
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            readback: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            period: f64::from(queue.get_timestamp_period()),
        }
    }

    /// Records the reference, timed.
    fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sprig gpu reference"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                    query_set: &self.queries,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: Some(1),
                }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.pipeline);
            rp.draw(0..3, 0..1);
        }
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, 2 * wgpu::QUERY_SIZE as u64);
    }

    /// The time the last recorded reference took, in milliseconds, once its submission is done.
    fn read(&self, device: &wgpu::Device) -> Option<f64> {
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let ticks = {
            let view = slice.get_mapped_range().ok()?;
            let stamp = |i: usize| u64::from_le_bytes(view[i * 8..i * 8 + 8].try_into().expect("8 bytes"));
            stamp(1).saturating_sub(stamp(0))
        };
        self.readback.unmap();
        Some(ticks as f64 * self.period / 1e6)
    }
}

/// A target to draw into, `size` big.
fn target(device: &wgpu::Device, (width, height): (u32, u32)) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig capture timing"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            // As a window's: copies out, for backdrop filters.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// One run: the frame's time, pass by pass, and the reference's, in milliseconds.
struct Run {
    frame: GpuFrameTime,
    reference: f64,
}

impl Run {
    /// The frame's time over the reference's.
    fn ratio(&self) -> f64 {
        self.frame.ms / self.reference
    }
}

/// A renderer to time, and the last frame of it timed.
struct Timed {
    renderer: sprig::gpu::Renderer,
    last: Option<u64>,
}

/// Times a capture's frame, and lists drawn from it, on the headless device's GPU (see the [module docs](self)).
pub(crate) struct GpuClock<'a> {
    capture: &'a FrameCapture,
    pub(crate) device: wgpu::Device,
    queue: wgpu::Queue,
    /// One renderer draws the whole frame, one each list it's timed against: each keeps what it can from frame
    /// to frame, as a renderer drawing the same frame again does.
    whole: Timed,
    other: Timed,
    target: wgpu::TextureView,
    reference: Reference,
    /// Every run of the whole frame.
    wholes: Vec<Run>,
}

/// What taking something out of the frame saves, at the fastest clock: the middle of the runs' savings, and how
/// far apart the middle half of them are.
pub(crate) struct Saving {
    pub(crate) ms: f64,
    pub(crate) noise: f64,
}

impl std::fmt::Display for Saving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.ms.abs() <= self.noise.max(0.005) {
            write!(f, "within noise ({:+.3} ms, noise {:.3})", self.ms, self.noise)
        } else {
            write!(f, "{:.3} ms (±{:.3})", self.ms, self.noise / 2.0)
        }
    }
}

/// The whole frame's time: at the fastest clock the reference saw, the middle of the runs as they came, and the
/// middle of the frame's times over the reference's; each render pass's at the fastest clock.
pub(crate) struct FrameTime {
    pub(crate) fastest: f64,
    pub(crate) middle: f64,
    pub(crate) references: f64,
    pub(crate) runs: usize,
    pub(crate) passes: Vec<(GpuPass, f64)>,
}

impl<'a> GpuClock<'a> {
    pub(crate) fn new(capture: &'a FrameCapture) -> Result<GpuClock<'a>, String> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let none = "no GPU adapter for --gpu-time";
        let (device, queue, mut whole) = sprig::gpu::headless_renderer(format).ok_or(none)?;
        let (_, _, mut other) = sprig::gpu::headless_renderer(format).ok_or(none)?;
        if !whole.set_gpu_timing(&queue, true) || !other.set_gpu_timing(&queue, true) {
            return Err("this GPU can't time its work (no timestamp queries)".into());
        }
        // One target for every run, as a window draws into the same few: a new texture's first use costs what a
        // frame doesn't.
        let size = (capture.size.0.max(1), capture.size.1.max(1));
        let list = &capture.page.list.list;
        whole.prepare(&device, &queue, list, &mut capture.page.list.glyphs.clone());
        whole.set_view(size, (0.0, 0.0));
        other.set_view(size, (0.0, 0.0));
        let mut clock = GpuClock {
            capture,
            target: target(&device, size),
            reference: Reference::new(&device, &queue),
            device,
            queue,
            whole: Timed {
                renderer: whole,
                last: None,
            },
            other: Timed {
                renderer: other,
                last: None,
            },
            wholes: Vec::new(),
        };
        // Pipelines, the atlas and the clock warmed up: drawn for a while before any time counts. A frame with
        // more passes than the timer had room for isn't timed, and the next are.
        let start = std::time::Instant::now();
        let mut timed = 0;
        for _ in 0..300 {
            timed += usize::from(clock.run(true).is_some());
            if start.elapsed().as_secs_f64() > 0.5 && timed > 0 {
                break;
            }
        }
        if timed == 0 {
            return Err("the GPU reported no times".into());
        }
        Ok(clock)
    }

    /// Draws the reference, then the whole frame or the other renderer's list, and returns their times: none if
    /// the frame wasn't timed.
    fn run(&mut self, whole: bool) -> Option<Run> {
        let timed = if whole { &mut self.whole } else { &mut self.other };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.reference.record(&mut encoder);
        timed.renderer.render(&mut encoder, &self.target);
        self.queue.submit([encoder.finish()]);
        let reference = self.reference.read(&self.device)?;
        let frame = timed.renderer.gpu_frame_time()?;
        if timed.last.is_some_and(|last| last >= frame.frame) {
            return None;
        }
        timed.last = Some(frame.frame);
        Some(Run { frame, reference })
    }

    /// The reference's fastest time so far.
    fn fastest_reference(&self) -> f64 {
        self.wholes.iter().map(|r| r.reference).fold(f64::INFINITY, f64::min)
    }

    /// The middle of the whole frame's times over the reference's, so far.
    fn frame_ratio(&self) -> f64 {
        let mut ratios: Vec<f64> = self.wholes.iter().map(Run::ratio).collect();
        ratios.sort_by(f64::total_cmp);
        median(&ratios)
    }

    /// The whole frame, `RUNS` times more, over every run so far.
    pub(crate) fn frame(&mut self) -> FrameTime {
        for _ in 0..RUNS {
            if let Some(r) = self.run(true) {
                self.wholes.push(r);
            }
        }
        let mut frames: Vec<f64> = self.wholes.iter().map(|r| r.frame.ms).collect();
        frames.sort_by(f64::total_cmp);
        let fastest = self.fastest_reference();
        // Each pass over its run's reference, in the runs that drew the passes the last one did.
        let shape: Vec<GpuPass> = self
            .wholes
            .last()
            .map_or_else(Vec::new, |r| r.frame.passes.iter().map(|p| p.0).collect());
        let same: Vec<&Run> = self
            .wholes
            .iter()
            .filter(|r| r.frame.passes.iter().map(|p| p.0).eq(shape.iter().copied()))
            .collect();
        let passes = shape
            .iter()
            .enumerate()
            .map(|(i, &what)| {
                let mut ratios: Vec<f64> = same.iter().map(|r| r.frame.passes[i].1 / r.reference).collect();
                ratios.sort_by(f64::total_cmp);
                (what, median(&ratios) * fastest)
            })
            .collect();
        let references = self.frame_ratio();
        FrameTime {
            fastest: references * fastest,
            middle: median(&frames),
            references,
            runs: frames.len(),
            passes,
        }
    }

    /// What taking commands `cmds`' draws out of the frame saves.
    pub(crate) fn without(&mut self, cmds: &[u32]) -> Saving {
        let list = self.capture.list_without(cmds);
        let mut glyphs = self.capture.page.list.glyphs.clone();
        self.other
            .renderer
            .prepare(&self.device, &self.queue, &list, &mut glyphs);
        for _ in 0..3 {
            self.run(false);
        }
        let mut shares = Vec::with_capacity(RUNS);
        for run in 0..RUNS {
            // By turns, which goes first.
            let (whole, part) = if run % 2 == 0 {
                let w = self.run(true);
                (w, self.run(false))
            } else {
                let p = self.run(false);
                (self.run(true), p)
            };
            if let (Some(w), Some(p)) = (whole, part) {
                // Each over its own reference: a clock that changed between them changes both.
                shares.push(1.0 - p.ratio() / w.ratio());
                self.wholes.push(w);
            }
        }
        shares.sort_by(f64::total_cmp);
        let whole = self.frame_ratio() * self.fastest_reference();
        Saving {
            ms: median(&shares) * whole,
            noise: spread(&shares) * whole,
        }
    }
}

fn median(t: &[f64]) -> f64 {
    t.get(t.len() / 2).copied().unwrap_or(0.0)
}

/// How far apart the middle half of sorted runs are.
fn spread(t: &[f64]) -> f64 {
    match t.len() {
        0 => 0.0,
        n => t[(3 * n / 4).min(n - 1)] - t[n / 4],
    }
}
