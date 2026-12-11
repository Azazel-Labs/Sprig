//! Sprig's render contract on Godot's RenderingDevice: the buffers, atlases and layer targets a render core
//! writes, uploaded as its writes say, and its passes drawn with Sprig's paint and effect shaders (translated to
//! SPIR-V by [`crate::shader`]) into a texture of its own, shown through a [`Texture2Drd`].
//!
//! Every call goes to the main RenderingDevice from the main thread, which Godot's default render thread model
//! allows (see the README).

use godot::classes::rendering_device::{
    BlendFactor, BlendOperation, DataFormat, DrawFlags, Limit, RenderPrimitive, ShaderStage, TextureType,
    TextureUsageBits, UniformType,
};
use godot::classes::{
    RdPipelineColorBlendState, RdPipelineColorBlendStateAttachment, RdPipelineDepthStencilState,
    RdPipelineMultisampleState, RdPipelineRasterizationState, RdShaderSpirv, RdTextureFormat, RdTextureView, RdUniform,
    RenderingDevice, RenderingServer, Texture2Drd,
};
use godot::prelude::*;
use sprig::render::{Buffer, GLOBALS_STRIDE, PassItem, RenderCore};

use crate::shader;

mod backdrop;

/// The usage of every render target, the root's and the layers': the same bits give the same framebuffer
/// format, so one pipeline draws into all of them. Copies from and to them are what backdrop filters take (and the
/// selftest reads the root back).
fn target_usage() -> TextureUsageBits {
    TextureUsageBits::SAMPLING_BIT
        | TextureUsageBits::COLOR_ATTACHMENT_BIT
        | TextureUsageBits::CAN_COPY_FROM_BIT
        | TextureUsageBits::CAN_COPY_TO_BIT
}

/// A texture to draw into, and its framebuffer.
struct Target {
    texture: Rid,
    framebuffer: Rid,
    size: (u32, u32),
}

/// A shader and its pipelines, one per framebuffer format it has drawn into.
struct Program {
    shader: Rid,
    primitive: RenderPrimitive,
    pipelines: Vec<(i64, Rid)>,
}

/// What a draw sets in the shader's immediate data (`Draw` in paint_godot.wgsl and fx_godot.wgsl): its first
/// instance and its globals' slot.
fn immediate(first: u32, globals: u64) -> PackedByteArray {
    let slot = (globals / GLOBALS_STRIDE) as u32;
    let mut bytes = [0u8; 16];
    bytes[..4].copy_from_slice(&first.to_le_bytes());
    bytes[4..8].copy_from_slice(&slot.to_le_bytes());
    PackedByteArray::from(&bytes[..])
}

/// The paint shader's bindings in group 0, by [`Buffer`] (None: a texture or no binding).
const PAINT_BINDING: [Option<i32>; 9] = [
    Some(7), // Instances
    Some(8), // Colors
    Some(5), // Colds
    Some(1), // Clips
    Some(2), // Stops
    Some(4), // Xforms
    Some(0), // Globals
    None,    // Effects
    None,    // EffectGlobals
];

/// Sprig's backend on a RenderingDevice.
pub struct Gpu {
    rd: Gd<RenderingDevice>,
    paint: Program,
    effects: Program,
    /// Each buffer and its size in bytes, by [`Buffer`].
    buffers: [(Rid, u64); 9],
    /// The R8 mask atlas and the RGBA8 image atlas, and their sides.
    atlas: (Rid, u32),
    images: (Rid, u32),
    /// The 1x1 transparent texture bound for no layer and no mask.
    empty: Rid,
    root: Option<Target>,
    targets: Vec<Target>,
    /// The paint and effect shaders' group 0, made again when a buffer or atlas is.
    set0: Option<Rid>,
    fx_set0: Option<Rid>,
    /// Group 1 (layer, mask) of the paint shader, by the textures it binds.
    layer_sets: Vec<((Rid, Rid), Rid)>,
    max_texture: u32,
    /// The texture that shows the root target in Godot's canvas.
    pub texture: Gd<Texture2Drd>,
    /// Canvas items skipped: Sprig leaves `<canvas>` to the host, and this host draws none.
    pub skipped_hosts: usize,
    /// A texture on this device the root starts as each frame, instead of transparent: a SubViewport's picture,
    /// for the page to draw over (and for `backdrop-filter` to see).
    pub scene: Option<Rid>,
    /// The scene blit, and its binding of the scene's texture.
    blit: Program,
    scene_set: Option<(Rid, Rid)>,
}

impl Gpu {
    /// A backend on Godot's main RenderingDevice; an error when there's none (the Compatibility renderer, or
    /// `--headless`) or the shaders don't build.
    pub fn new() -> Result<Gpu, String> {
        let mut rd = RenderingServer::singleton()
            .get_rendering_device()
            .ok_or("no RenderingDevice: run Godot with the Forward+ or Mobile renderer, not headless")?;
        let max_texture = rd.limit_get(Limit::MAX_TEXTURE_SIZE_2D).min(16384) as u32;
        let paint = Program {
            shader: make_shader(&mut rd, shader::paint()?, "paint")?,
            primitive: RenderPrimitive::TRIANGLE_STRIPS,
            pipelines: Vec::new(),
        };
        let effects = Program {
            shader: make_shader(&mut rd, shader::effects()?, "effects")?,
            primitive: RenderPrimitive::TRIANGLES,
            pipelines: Vec::new(),
        };
        let blit = Program {
            shader: make_shader(&mut rd, shader::scene()?, "scene")?,
            primitive: RenderPrimitive::TRIANGLES,
            pipelines: Vec::new(),
        };
        let empty = make_texture(
            &mut rd,
            DataFormat::R8G8B8A8_UNORM,
            (1, 1),
            TextureUsageBits::SAMPLING_BIT | TextureUsageBits::CAN_UPDATE_BIT,
            Some(&[0u8; 4]),
        );
        Ok(Gpu {
            rd,
            paint,
            effects,
            buffers: [(Rid::Invalid, 0); 9],
            atlas: (Rid::Invalid, 0),
            images: (Rid::Invalid, 0),
            empty,
            root: None,
            targets: Vec::new(),
            set0: None,
            fx_set0: None,
            layer_sets: Vec::new(),
            max_texture,
            texture: Texture2Drd::new_gd(),
            skipped_hosts: 0,
            scene: None,
            blit,
            scene_set: None,
        })
    }

    /// The largest texture side the device takes, for [`RenderCore::new`].
    pub fn max_texture(&self) -> u32 {
        self.max_texture
    }

    /// Uploads what the core wrote since last time, then draws its passes into the root target, `size` pixels.
    pub fn render(&mut self, core: &mut RenderCore, size: (u32, u32)) {
        self.size(core, size);
        self.copy(core);
        core.clear_writes();
        self.draw(core);
    }

    /// Step 1 of the contract: buffers, atlases and targets of the sizes the core asks for.
    fn size(&mut self, core: &RenderCore, size: (u32, u32)) {
        for b in Buffer::ALL {
            let need = core.capacity(b);
            let (rid, have) = &mut self.buffers[b as usize];
            if *have < need {
                // A grown buffer is written again whole: the old one's bytes needn't move.
                if rid.is_valid() {
                    self.rd.free_rid(*rid);
                }
                *rid = self.rd.storage_buffer_create(need as u32);
                *have = need;
                self.set0 = None;
                self.fx_set0 = None;
            }
        }
        let side = core.atlas_size().max(1);
        if self.atlas.1 != side {
            free_texture(&mut self.rd, self.atlas.0);
            self.atlas = (self.new_atlas(DataFormat::R8_UNORM, side), side);
            self.set0 = None;
        }
        let side = core.image_atlas_size().max(1);
        if self.images.1 != side {
            free_texture(&mut self.rd, self.images.0);
            self.images = (self.new_atlas(DataFormat::R8G8B8A8_UNORM, side), side);
            self.set0 = None;
        }
        let size = (size.0.max(1), size.1.max(1));
        if self.root.as_ref().is_none_or(|r| r.size != size) {
            let new = self.new_target(size);
            let old = self.root.replace(new);
            let root = self.root.as_ref().expect("made").texture;
            self.texture.set_texture_rd_rid(root);
            if let Some(old) = old {
                self.free_target(old);
            }
        }
        let sizes = core.targets();
        while self.targets.len() > sizes.len() {
            let old = self.targets.pop().expect("there's one");
            self.free_target(old);
        }
        for (k, &s) in sizes.iter().enumerate() {
            let s = (s.0.max(1), s.1.max(1));
            if k == self.targets.len() {
                let t = self.new_target(s);
                self.targets.push(t);
            } else if self.targets[k].size != s {
                let t = self.new_target(s);
                let old = std::mem::replace(&mut self.targets[k], t);
                self.free_target(old);
            }
        }
    }

    /// A new atlas, cleared to zero: Vulkan and D3D12 don't clear new textures.
    fn new_atlas(&mut self, format: DataFormat, side: u32) -> Rid {
        let usage = TextureUsageBits::SAMPLING_BIT
            | TextureUsageBits::CAN_UPDATE_BIT
            | TextureUsageBits::CAN_COPY_TO_BIT
            | TextureUsageBits::CAN_COPY_FROM_BIT;
        let rid = make_texture(&mut self.rd, format, (side, side), usage, None);
        self.rd
            .texture_clear(rid, Color::from_rgba(0.0, 0.0, 0.0, 0.0), 0, 1, 0, 1);
        rid
    }

    fn new_target(&mut self, size: (u32, u32)) -> Target {
        let texture = make_texture(&mut self.rd, DataFormat::R8G8B8A8_UNORM, size, target_usage(), None);
        let mut attachments = Array::new();
        attachments.push(texture);
        let framebuffer = self.rd.framebuffer_create(&attachments);
        Target {
            texture,
            framebuffer,
            size,
        }
    }

    /// Frees a target, and the layer bindings that sampled it first (Godot would free them with it, but the
    /// cache must forget them too).
    fn free_target(&mut self, target: Target) {
        let t = target.texture;
        let rd = &mut self.rd;
        self.layer_sets.retain(|&((a, b), set)| {
            let keep = a != t && b != t;
            if !keep && rd.uniform_set_is_valid(set) {
                rd.free_rid(set);
            }
            keep
        });
        if self.rd.framebuffer_is_valid(target.framebuffer) {
            self.rd.free_rid(target.framebuffer);
        }
        self.rd.free_rid(t);
    }

    /// Step 2: the buffer writes, then the atlas and image writes.
    fn copy(&mut self, core: &RenderCore) {
        // Writes that follow on in one buffer go up as one.
        let mut run: Option<(Buffer, u64, Vec<u8>)> = None;
        for w in core.writes() {
            if let Some((b, offset, bytes)) = &mut run
                && *b == w.buffer
                && *offset + bytes.len() as u64 == w.offset
            {
                bytes.extend_from_slice(w.data);
                continue;
            }
            if let Some(done) = run.take() {
                self.write_buffer(done);
            }
            run = Some((w.buffer, w.offset, w.data.to_vec()));
        }
        if let Some(done) = run {
            self.write_buffer(done);
        }
        let masks: Vec<Region<'_>> = core
            .atlas_writes()
            .map(|w| Region {
                at: (w.x, w.y),
                size: (w.width, w.height),
                pixels: w.pixels,
            })
            .collect();
        let atlas = self.atlas;
        copy_regions(&mut self.rd, atlas, DataFormat::R8_UNORM, 1, &masks, self.max_texture);
        let images: Vec<Region<'_>> = core
            .image_writes()
            .map(|w| Region {
                at: (w.x, w.y),
                size: (w.width, w.height),
                pixels: w.pixels,
            })
            .collect();
        let atlas = self.images;
        copy_regions(
            &mut self.rd,
            atlas,
            DataFormat::R8G8B8A8_UNORM,
            4,
            &images,
            self.max_texture,
        );
    }

    fn write_buffer(&mut self, (buffer, offset, bytes): (Buffer, u64, Vec<u8>)) {
        let rid = self.buffers[buffer as usize].0;
        let data = PackedByteArray::from(&bytes[..]);
        self.rd.buffer_update(rid, offset as u32, bytes.len() as u32, &data);
    }

    /// Group 0 of the paint shader: every buffer it reads and both atlases.
    fn set0(&mut self) -> Rid {
        if let Some(set) = self.set0.filter(|&s| self.rd.uniform_set_is_valid(s)) {
            return set;
        }
        let mut uniforms = Array::new();
        for b in Buffer::ALL {
            if let Some(binding) = PAINT_BINDING[b as usize] {
                uniforms.push(&uniform(
                    UniformType::STORAGE_BUFFER,
                    binding,
                    self.buffers[b as usize].0,
                ));
            }
        }
        uniforms.push(&uniform(UniformType::TEXTURE, 3, self.atlas.0));
        uniforms.push(&uniform(UniformType::TEXTURE, 6, self.images.0));
        let set = self.rd.uniform_set_create(&uniforms, self.paint.shader, 0);
        self.set0 = Some(set);
        set
    }

    /// Group 0 of the effect shader: its globals and shapes.
    fn fx_set0(&mut self) -> Rid {
        if let Some(set) = self.fx_set0.filter(|&s| self.rd.uniform_set_is_valid(s)) {
            return set;
        }
        let mut uniforms = Array::new();
        let globals = self.buffers[Buffer::EffectGlobals as usize].0;
        let shapes = self.buffers[Buffer::Effects as usize].0;
        uniforms.push(&uniform(UniformType::STORAGE_BUFFER, 0, globals));
        uniforms.push(&uniform(UniformType::STORAGE_BUFFER, 1, shapes));
        let set = self.rd.uniform_set_create(&uniforms, self.effects.shader, 0);
        self.fx_set0 = Some(set);
        set
    }

    /// Group 1 of the paint shader: a layer texture and a mask texture.
    fn layer_set(&mut self, layer: Rid, mask: Rid) -> Rid {
        if let Some(&(_, set)) = self.layer_sets.iter().find(|(k, _)| *k == (layer, mask))
            && self.rd.uniform_set_is_valid(set)
        {
            return set;
        }
        self.layer_sets.retain(|(k, _)| *k != (layer, mask));
        let mut uniforms = Array::new();
        uniforms.push(&uniform(UniformType::TEXTURE, 0, layer));
        uniforms.push(&uniform(UniformType::TEXTURE, 1, mask));
        let set = self.rd.uniform_set_create(&uniforms, self.paint.shader, 1);
        self.layer_sets.push(((layer, mask), set));
        set
    }

    /// The target pass `pass` draws into, if it draws: None for the root's pass and an empty layer.
    fn pass_target(&self, core: &RenderCore, pass: usize) -> Option<&Target> {
        let p = core.passes().get(pass)?;
        let t = p.target.checked_sub(1).filter(|_| pass > 0 && p.composited)?;
        self.targets.get(t)
    }

    /// The texture pass `pass` drew into, if it drew: None for an empty layer.
    fn pass_texture(&self, core: &RenderCore, pass: usize) -> Option<Rid> {
        self.pass_target(core, pass).map(|t| t.texture)
    }

    /// Target `t`: the root for 0, else `core.targets()[t - 1]`.
    fn target(&self, t: usize) -> &Target {
        match t {
            0 => self.root.as_ref().expect("sized"),
            _ => &self.targets[t - 1],
        }
    }

    /// Opens a draw list on `framebuffer`, clearing it to transparent or keeping what it holds.
    fn begin(&mut self, framebuffer: Rid, clear: bool) -> i64 {
        let flags = if clear {
            DrawFlags::CLEAR_COLOR_0
        } else {
            DrawFlags::DEFAULT_ALL
        };
        let clear = PackedColorArray::from(&[Color::from_rgba(0.0, 0.0, 0.0, 0.0)][..]);
        self.rd
            .draw_list_begin_ex(framebuffer)
            .draw_flags(flags)
            .clear_color_values(&clear)
            .done()
    }

    /// Draws [`Gpu::scene`] into the root's open draw list `list`, for the page to draw over.
    fn draw_scene(&mut self, list: i64, framebuffer: Rid) {
        let Some(scene) = self.scene.filter(|s| s.is_valid()) else {
            return;
        };
        if !self.rd.texture_is_valid(scene) {
            return;
        }
        // The scene's texture is made again when the viewport is resized, and its binding with it.
        let set = match self.scene_set {
            Some((was, set)) if was == scene && self.rd.uniform_set_is_valid(set) => set,
            old => {
                if let Some((_, set)) = old
                    && self.rd.uniform_set_is_valid(set)
                {
                    self.rd.free_rid(set);
                }
                let mut uniforms = Array::new();
                uniforms.push(&uniform(UniformType::TEXTURE, 0, scene));
                let set = self.rd.uniform_set_create(&uniforms, self.blit.shader, 0);
                self.scene_set = Some((scene, set));
                set
            }
        };
        let blit = pipeline(&mut self.rd, &mut self.blit, framebuffer);
        self.rd.draw_list_bind_render_pipeline(list, blit);
        self.rd.draw_list_bind_uniform_set(list, set, 0);
        self.rd
            .draw_list_draw_ex(list, false, 1)
            .procedural_vertex_count(3)
            .done();
    }

    /// Steps 3 and 4: each target from the last to the first, then the root, each one draw list that clears it
    /// to transparent (the root then gets [`Gpu::scene`] when there is one), with the passes drawn into it from
    /// the last to the first. A backdrop closes the list for its copy and opens it again after.
    fn draw(&mut self, core: &RenderCore) {
        self.skipped_hosts = 0;
        let root_size = self.root.as_ref().map_or((1, 1), |r| r.size);
        let set0 = self.set0();
        let fx_set0 = self.fx_set0();
        let no_layer = self.layer_set(self.empty, self.empty);
        for t in (0..=self.targets.len()).rev() {
            let framebuffer = self.target(t).framebuffer;
            let paint = pipeline(&mut self.rd, &mut self.paint, framebuffer);
            let fx = pipeline(&mut self.rd, &mut self.effects, framebuffer);
            let mut list = self.begin(framebuffer, true);
            if t == 0 {
                self.draw_scene(list, framebuffer);
            }
            if !core.is_prepared() {
                self.rd.draw_list_end();
                continue;
            }
            for (i, pass) in core.passes().iter().enumerate().rev() {
                let drawn = if i == 0 {
                    t == 0
                } else {
                    // A backdrop's late passes draw when the pass under it gets there.
                    t > 0 && pass.composited && !pass.late && pass.target == t
                };
                if !drawn {
                    continue;
                }
                let globals = i as u64 * GLOBALS_STRIDE;
                // A layer draws in its own rectangle of a target it may share.
                let scissor = (t > 0).then(|| {
                    let (w, h) = pass.size();
                    rect(pass.offset[0], pass.offset[1], w, h)
                });
                let enter = |rd: &mut Gd<RenderingDevice>, list: i64| {
                    rd.draw_list_bind_render_pipeline(list, paint);
                    rd.draw_list_bind_uniform_set(list, set0, 0);
                    match scissor {
                        Some(r) => rd.draw_list_enable_scissor_ex(list).rect(r).done(),
                        None => rd.draw_list_disable_scissor(list),
                    }
                };
                enter(&mut self.rd, list);
                for item in &pass.items {
                    match item {
                        PassItem::Instances(range) => {
                            self.draw_paint(list, no_layer, range.start, range.len() as u32, globals);
                        }
                        PassItem::Layer(child, instance) => {
                            let Some(layer) = self.pass_texture(core, *child) else {
                                continue;
                            };
                            let set = self.layer_set(layer, self.empty);
                            self.draw_paint(list, set, *instance, 1, globals);
                        }
                        PassItem::Masked(content, mask, instance) => {
                            let Some(layer) = self.pass_texture(core, *content) else {
                                continue;
                            };
                            let mask = mask.and_then(|m| self.pass_texture(core, m)).unwrap_or(self.empty);
                            let set = self.layer_set(layer, mask);
                            self.draw_paint(list, set, *instance, 1, globals);
                        }
                        PassItem::Effect(e) => {
                            let Some(place) = core.effect_place(i, *e) else {
                                continue;
                            };
                            let Some([x, y, w, h]) = keep_to(place.scissor, t, root_size) else {
                                continue;
                            };
                            let rd = &mut self.rd;
                            rd.draw_list_bind_render_pipeline(list, fx);
                            rd.draw_list_bind_uniform_set(list, fx_set0, 0);
                            rd.draw_list_set_push_constant(list, &immediate(place.instances.start, place.globals), 16);
                            rd.draw_list_enable_scissor_ex(list).rect(rect(x, y, w, h)).done();
                            rd.draw_list_draw_ex(list, false, place.instances.len() as u32)
                                .procedural_vertex_count(6)
                                .done();
                            // Back to the paint pipeline, with the pass's bindings and rectangle.
                            enter(rd, list);
                        }
                        PassItem::Backdrop(k) => {
                            // What's under it is drawn (the list is open, so a clearing target is cleared): the
                            // list closes for the copy and the filter passes, and opens again over what it holds.
                            self.rd.draw_list_end();
                            self.draw_backdrop(core, t, i, *k, set0, no_layer);
                            list = self.begin(framebuffer, false);
                            enter(&mut self.rd, list);
                        }
                        PassItem::Host(_) => self.skipped_hosts += 1,
                        PassItem::Image(_, _) => panic!(
                            "Godot's adapter has no external image registration; use decoded images or the wgpu/Lumina texture hook"
                        ),
                    }
                }
            }
            self.rd.draw_list_end();
        }
    }

    /// One paint draw: `count` instances from `first`, four vertices each, with layer bindings `set`.
    fn draw_paint(&mut self, list: i64, set: Rid, first: u32, count: u32, globals: u64) {
        if count == 0 {
            return;
        }
        self.rd.draw_list_bind_uniform_set(list, set, 1);
        self.rd
            .draw_list_set_push_constant(list, &immediate(first, globals), 16);
        self.rd
            .draw_list_draw_ex(list, false, count)
            .procedural_vertex_count(4)
            .done();
    }

    /// The root target's pixels (premultiplied RGBA8, rows tightly packed), read back from the GPU: slow, for
    /// tests.
    pub fn read_root(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let root = self.root.as_ref()?;
        let (w, h, texture) = (root.size.0, root.size.1, root.texture);
        let data = self.rd.texture_get_data(texture, 0);
        Some((w, h, data.to_vec()))
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let mut rids: Vec<Rid> = self.layer_sets.drain(..).map(|(_, s)| s).collect();
        rids.extend(self.set0.take());
        rids.extend(self.fx_set0.take());
        rids.extend(self.scene_set.take().map(|(_, set)| set));
        for rid in rids {
            if self.rd.uniform_set_is_valid(rid) {
                self.rd.free_rid(rid);
            }
        }
        for program in [&mut self.paint, &mut self.effects, &mut self.blit] {
            for (_, p) in program.pipelines.drain(..) {
                if self.rd.render_pipeline_is_valid(p) {
                    self.rd.free_rid(p);
                }
            }
        }
        let targets: Vec<Target> = self.targets.drain(..).chain(self.root.take()).collect();
        for t in targets {
            self.free_target(t);
        }
        for rid in [self.atlas.0, self.images.0, self.empty] {
            free_texture(&mut self.rd, rid);
        }
        for (rid, _) in self.buffers {
            if rid.is_valid() {
                self.rd.free_rid(rid);
            }
        }
        for shader in [self.paint.shader, self.effects.shader, self.blit.shader] {
            if shader.is_valid() {
                self.rd.free_rid(shader);
            }
        }
    }
}

/// An effect's scissor, kept inside the root target when it draws there (wgpu's backend does the same; a
/// layer's target is the size of what it holds).
fn keep_to(scissor: [u32; 4], target: usize, root: (u32, u32)) -> Option<[u32; 4]> {
    let [x, y, mut w, mut h] = scissor;
    if target == 0 {
        w = w.min(root.0.saturating_sub(x));
        h = h.min(root.1.saturating_sub(y));
    }
    (w > 0 && h > 0).then_some([x, y, w, h])
}

fn rect(x: u32, y: u32, w: u32, h: u32) -> Rect2 {
    Rect2::new(Vector2::new(x as f32, y as f32), Vector2::new(w as f32, h as f32))
}

fn uniform(kind: UniformType, binding: i32, rid: Rid) -> Gd<RdUniform> {
    let mut u = RdUniform::new_gd();
    u.set_uniform_type(kind);
    u.set_binding(binding);
    u.add_id(rid);
    u
}

fn free_texture(rd: &mut Gd<RenderingDevice>, rid: Rid) {
    if rid.is_valid() && rd.texture_is_valid(rid) {
        rd.free_rid(rid);
    }
}

fn make_texture(
    rd: &mut Gd<RenderingDevice>,
    format: DataFormat,
    size: (u32, u32),
    usage: TextureUsageBits,
    data: Option<&[u8]>,
) -> Rid {
    let mut f = RdTextureFormat::new_gd();
    f.set_format(format);
    f.set_texture_type(TextureType::TYPE_2D);
    f.set_width(size.0);
    f.set_height(size.1);
    f.set_usage_bits(usage);
    let view = RdTextureView::new_gd();
    match data {
        Some(bytes) => {
            let mut layers = Array::new();
            layers.push(&PackedByteArray::from(bytes));
            rd.texture_create_ex(&f, &view).data(&layers).done()
        }
        None => rd.texture_create(&f, &view),
    }
}

/// A shader from its two SPIR-V stages.
fn make_shader(rd: &mut Gd<RenderingDevice>, spirv: shader::Spirv, name: &str) -> Result<Rid, String> {
    let bytes = |words: &[u32]| {
        let b: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        PackedByteArray::from(&b[..])
    };
    let mut source = RdShaderSpirv::new_gd();
    source.set_stage_bytecode(ShaderStage::VERTEX, &bytes(&spirv.vertex));
    source.set_stage_bytecode(ShaderStage::FRAGMENT, &bytes(&spirv.fragment));
    let rid = rd.shader_create_from_spirv(&source);
    if rid.is_valid() {
        Ok(rid)
    } else {
        Err(format!(
            "Godot didn't take Sprig's {name} shader (its errors are above)"
        ))
    }
}

/// `program`'s pipeline for `framebuffer`'s format: premultiplied alpha over what's there, no depth.
fn pipeline(rd: &mut Gd<RenderingDevice>, program: &mut Program, framebuffer: Rid) -> Rid {
    let format = rd.framebuffer_get_format(framebuffer);
    if let Some(&(_, p)) = program.pipelines.iter().find(|(f, _)| *f == format) {
        return p;
    }
    let mut blend = RdPipelineColorBlendStateAttachment::new_gd();
    blend.set_enable_blend(true);
    blend.set_src_color_blend_factor(BlendFactor::ONE);
    blend.set_dst_color_blend_factor(BlendFactor::ONE_MINUS_SRC_ALPHA);
    blend.set_color_blend_op(BlendOperation::ADD);
    blend.set_src_alpha_blend_factor(BlendFactor::ONE);
    blend.set_dst_alpha_blend_factor(BlendFactor::ONE_MINUS_SRC_ALPHA);
    blend.set_alpha_blend_op(BlendOperation::ADD);
    let mut attachments = Array::new();
    attachments.push(&blend);
    let mut state = RdPipelineColorBlendState::new_gd();
    state.set_attachments(&attachments);
    let p = rd.render_pipeline_create(
        program.shader,
        format,
        RenderingDevice::INVALID_FORMAT_ID as i64,
        program.primitive,
        &RdPipelineRasterizationState::new_gd(),
        &RdPipelineMultisampleState::new_gd(),
        &RdPipelineDepthStencilState::new_gd(),
        &state,
    );
    program.pipelines.push((format, p));
    p
}

/// Texels to copy into an atlas.
struct Region<'a> {
    at: (u32, u32),
    size: (u32, u32),
    pixels: &'a [u8],
}

/// Copies `regions` into `atlas` in order. RenderingDevice updates a texture layer only whole, so the regions are
/// packed in rows into staging textures as wide as the atlas, then copied from there on the GPU.
fn copy_regions(
    rd: &mut Gd<RenderingDevice>,
    (atlas, side): (Rid, u32),
    format: DataFormat,
    bpp: usize,
    regions: &[Region<'_>],
    max: u32,
) {
    let regions: Vec<&Region<'_>> = regions.iter().filter(|r| r.size.0 > 0 && r.size.1 > 0).collect();
    let mut start = 0;
    while start < regions.len() {
        // Shelves left to right, top to bottom, until the staging texture would be too tall.
        let width = side;
        let (mut x, mut y, mut shelf) = (0u32, 0u32, 0u32);
        let mut placed = Vec::new();
        let mut end = start;
        while end < regions.len() {
            let (w, h) = regions[end].size;
            if x + w > width {
                (x, y, shelf) = (0, y + shelf, 0);
            }
            if y + h > max && !placed.is_empty() {
                break;
            }
            placed.push((x, y));
            x += w;
            shelf = shelf.max(h);
            end += 1;
        }
        let height = (y + shelf).max(1);
        let mut staging = vec![0u8; width as usize * height as usize * bpp];
        for (r, &(px, py)) in regions[start..end].iter().zip(&placed) {
            let row = r.size.0 as usize * bpp;
            for j in 0..r.size.1 as usize {
                let src = &r.pixels[j * row..(j + 1) * row];
                let at = ((py as usize + j) * width as usize + px as usize) * bpp;
                staging[at..at + row].copy_from_slice(src);
            }
        }
        let usage = TextureUsageBits::CAN_COPY_FROM_BIT | TextureUsageBits::CAN_UPDATE_BIT;
        let texture = make_texture(rd, format, (width, height), usage, Some(&staging));
        for (r, &(px, py)) in regions[start..end].iter().zip(&placed) {
            let v = |a: u32, b: u32| Vector3::new(a as f32, b as f32, 0.0);
            rd.texture_copy(
                texture,
                atlas,
                v(px, py),
                v(r.at.0, r.at.1),
                Vector3::new(r.size.0 as f32, r.size.1 as f32, 1.0),
                0,
                0,
                0,
                0,
            );
        }
        rd.free_rid(texture);
        start = end;
    }
}
