//! Sprig's render core: the draw data of a display list, for any GPU API.
//!
//! A [`RenderCore`] turns a [`DisplayList`] into compact instance records, one per fill, border, shadow or glyph,
//! drawn as instanced quads by one shader ([`SHADER`], in WGSL) whose fragment stage computes the same analytic
//! coverage as the CPU reference renderer ([`sprig_paint::cpu`]). Glyphs and vector paths are rasterized once, by
//! the CPU reference's rasterizer, into an atlas of coverage, so text matches it pixel for pixel. The atlas is held
//! to a budget ([`RenderCore::set_atlas_budget`]): past it, the pages of masks a frame doesn't draw are let go of,
//! least recently used first. Images ([`Cmd::Image`]) draw from a second atlas, of RGBA8 texels, which holds the
//! mip level each draws (see [`sprig_paint::cpu::image_sampling`]) and is held to a budget of its own
//! ([`RenderCore::set_image_atlas_budget`]). Opacity layers, masks and rounded canvases draw into textures of their
//! own and composite back.
//!
//! It owns no GPU objects. A backend (Sprig's wgpu renderer, or one for an engine's own renderer) owns seven
//! buffers, two atlas textures and the passes' textures, and after each call that changes the draw data:
//!
//! 1. makes each [`Buffer`] at least [`RenderCore::capacity`] bytes, replacing a smaller one (its contents are
//!    written whole after any growth, so the new one can start empty), and the atlas texture
//!    [`RenderCore::atlas_size`] texels square (R8 unorm; one replaced starts empty, and the core sends every mask
//!    again; a mask may be written over another the core let go of, and its texel of padding isn't written, so
//!    nothing may sample past a mask's own texels), and the image atlas texture [`RenderCore::image_atlas_size`]
//!    texels square (RGBA8 unorm, not sRGB; one replaced starts empty, and the core sends every image again);
//! 2. copies [`RenderCore::atlas_writes`], [`RenderCore::image_writes`] and [`RenderCore::writes`] in order, then
//!    calls [`RenderCore::clear_writes`];
//! 3. after [`RenderCore::prepare`] (or a [`RenderCore::patch`] that returned `false`), makes a texture of
//!    each of [`RenderCore::targets`]' sizes, for the layer passes ([`Pass::target`]) to share;
//! 4. draws the targets from last to first, then the frame: deeper layers' textures come later, so a layer is
//!    finished before the pass that composites it. Each target is one render pass, cleared to transparent and
//!    drawn with the viewport its size, in which each of its passes draws scissored to its own rectangle
//!    ([`Pass::offset`], [`Pass::size`]) with its own uniforms.
//!
//! Writes wait until then, so a backend may make several calls first: each write names its range of the core's
//! own copy, and is read when it's copied.
//!
//! # Bindings
//!
//! The shader's entry points are `vs` and `fs`; it draws a triangle strip of four vertices per instance, blended
//! with premultiplied alpha (`one`, `one - src alpha`) into a non-sRGB target (Sprig blends in sRGB, as browsers
//! do).
//!
//! - Vertex buffer 0: [`Buffer::Instances`], stepped per instance, [`INSTANCE_STRIDE`] bytes: `float32x4` at
//!   location 0 (offset 0) and `uint32x4` at location 1 (offset 16).
//! - Vertex buffer 1: [`Buffer::Colors`], stepped per instance, 4 bytes: `uint32` at location 2.
//! - Group 0: binding 0 is [`Buffer::Globals`], a uniform buffer bound [`GLOBALS_SIZE`] bytes at a time, at
//!   dynamic offset `pass * GLOBALS_STRIDE`; bindings 1, 2, 4 and 5 are the read-only storage buffers
//!   [`Buffer::Clips`], [`Buffer::Stops`], [`Buffer::Xforms`] and [`Buffer::Colds`]; binding 3 is the atlas
//!   and binding 6 the image atlas (2D float textures, read unfiltered: a 1 by 1 texture will do for the image
//!   atlas until an image is written).
//! - Group 1: two 2D float textures read unfiltered, a layer's and a mask's: what [`PassItem::Layer`] and
//!   [`PassItem::Masked`] composite, and a 1 by 1 texture for each otherwise.
//!
//! The root pass is cleared to [`RenderCore::canvas`] (premultiplied); the others to transparent.

use sprig_hash::{FastHasher, FastMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use sprig_paint::cpu::{
    GlyphMask, MaskScratch, Xf, blur_mask, clip_key, clip_mask_with, glyph_mask, host_shape, image_sampling,
    path_mask_with, round_px, snap_glyph, snap_glyph_x, snap_glyph_y, snap_path,
};
use sprig_paint::sprig_image::Image;
use sprig_paint::vector::{self, MaskKey};
use sprig_paint::{
    Brush, ClipPath, Cmd, Dash, DisplayList, GlyphPos, NodeId, Paint, RRect, Rgba8, Splice, Spread, Stop, Tile, fit,
};
use sprig_style::transition::{AnimatedValue, Easing, StepPosition, Track};
use sprig_style::values::Color;
use sprig_text::{FontId, GlyphSource};

/// The paint shader, in WGSL: one pipeline draws everything. Translate it with a shader compiler (naga, Tint)
/// for a backend that doesn't take WGSL.
pub const SHADER: &str = include_str!("paint.wgsl");

/// The bytes of one instance in [`Buffer::Instances`].
pub const INSTANCE_STRIDE: u64 = size_of::<Hot>() as u64;

/// The bytes of one pass's uniforms in [`Buffer::Globals`], as bound.
pub const GLOBALS_SIZE: u64 = size_of::<Globals>() as u64;

const FILL: u32 = 0;
const LINEAR: u32 = 1;
const RADIAL: u32 = 2;
const BORDER: u32 = 3;
const SHADOW: u32 = 4;
const INSET: u32 = 5;
const GLYPH: u32 = 6;
const LAYER: u32 = 7;
const HOST: u32 = 8;
const MASKED: u32 = 9;
const CONIC: u32 = 10;
const IMAGE: u32 = 11;
/// A glyph with nothing but its atlas corner (a text glyph, or a solid path's mask), in the instance buffer only:
/// the shader draws it as a [`GLYPH`] (`BARE_GLYPH` in `paint.wgsl`).
const BARE_GLYPH: u32 = 16;
/// The bits of a [`Hot::kind`] that are the kind; above them is the transition the instance follows, if any (see
/// [`tag`]).
const KIND: u32 = 0xffff;
/// A border's flag, after its four dashed sides': every side is the instance's color (`ONE_COLOR` in
/// `paint.wgsl`), so recoloring it writes only that.
const ONE_COLOR: u32 = 16;
/// A border's flags, after that: its dotted sides, from top to left (`DOTTED` in `paint.wgsl`).
const DOTTED: u32 = 32;
// A gradient's flags in aux1.x: its stops repeat; it's drawn in a tile; the tile repeats across; and down.
const REPEATING: u32 = 1;
const TILED: u32 = 2;
const TILE_X: u32 = 4;
const TILE_Y: u32 = 8;
/// An image's flags, in aux1.z: the nearest texel rather than four blended, and each axis that repeats.
const IMAGE_NEAREST: u32 = 1;
const IMAGE_REPEAT_X: u32 = 2;
const IMAGE_REPEAT_Y: u32 = 4;
/// Side of the glyph atlas texture to start with; it doubles when a page's masks don't fit, up to its budget's side
/// (see [`RenderCore::set_atlas_budget`]).
const ATLAS_SIZE: u32 = 2048;
/// The bytes the atlas of glyph and path masks may take to begin with (see [`RenderCore::set_atlas_budget`]): 16 MiB,
/// a texture 4096 texels square.
pub const ATLAS_BUDGET: u64 = 1 << 24;
/// Side of the image atlas texture to start with; it doubles when a page's images don't fit, up to its budget's
/// side (see [`RenderCore::set_image_atlas_budget`]).
const IMAGE_ATLAS_SIZE: u32 = 1024;
/// The bytes the atlas of images may take to begin with (see [`RenderCore::set_image_atlas_budget`]): 64 MiB, a
/// texture 4096 texels square at four bytes a texel.
pub const IMAGE_ATLAS_BUDGET: u64 = 1 << 26;

/// The side of the biggest atlas `bytes` holds, in whole pages: at least one, at most a `max`-texel texture's.
fn atlas_side(bytes: u64, max: u32) -> u32 {
    let side = bytes.isqrt().min(u64::from(max)) as u32;
    (side / PAGE).max(1) * PAGE
}
/// Stride of the per-pass uniforms (the minimum uniform offset alignment WebGPU guarantees).
pub const GLOBALS_STRIDE: u64 = 256;

/// The texels a frame's layers may have to begin with (see [`RenderCore::set_layer_budget`]): 128 MiB of
/// RGBA8, four 4K frames' worth.
pub const LAYER_BUDGET: u64 = 1 << 25;

/// One item to draw, as a command makes it. Which fields mean what depends on `kind` (see `paint.wgsl`). It's
/// kept in three parts: a [`Hot`] record every instance has, its color in a buffer of colors alone (so a patch
/// that only recolors, a theme or a hover, uploads four bytes an instance), and for all but bare glyphs a [`Cold`]
/// record with the rest. A bare glyph (a text glyph, most of what a page draws) is then 36 bytes.
#[derive(Clone, Copy, Debug, Default)]
struct Instance {
    rect: [f32; 4],
    radii: [f32; 4],
    aux0: [f32; 4],
    aux1: [u32; 4],
    color: u32,
    kind: u32,
    param: f32,
    stops: u32,
    tracks: u32,
    flags: u32,
}

/// A gradient's flags, in aux1.x, and its tile: the origin in aux1.yz, the width in aux1.w and the height in
/// `param` (paint.wgsl `tiled`).
fn gradient_tile(inst: &mut Instance, repeat: bool, tile: &Option<Tile>) {
    inst.aux1[0] = if repeat { REPEATING } else { 0 };
    if let Some(t) = tile {
        inst.aux1[0] |= TILED | [0, TILE_X][usize::from(t.repeat[0])] | [0, TILE_Y][usize::from(t.repeat[1])];
        inst.aux1[1] = t.origin[0].to_bits();
        inst.aux1[2] = t.origin[1].to_bits();
        inst.aux1[3] = t.size[0].to_bits();
        inst.param = t.size[1];
    }
}

impl Instance {
    /// Its record in the instance buffer, `more` left for the caller unless it's a bare glyph, and the rest of
    /// it when it isn't one. A glyph painted with a gradient keeps the rest, as any other kind does.
    fn split(&self, clip: u32, transform: u32) -> (Hot, Option<Cold>) {
        let mut hot = Hot {
            rect: self.rect,
            kind: self.kind,
            clip,
            transform,
            more: 0,
        };
        let cold = Cold {
            radii: self.radii,
            aux0: self.aux0,
            aux1: self.aux1,
            param: self.param,
            stops: self.stops,
            tracks: self.tracks,
            flags: self.flags,
        };
        let mut rest = cold;
        rest.aux0[0] = 0.0;
        rest.aux0[1] = 0.0;
        if self.kind == GLYPH && same_words(cold_words(&rest), cold_words(&Cold::default())) {
            // The atlas is at most the device's largest texture, which is narrower than 65536.
            hot.kind = BARE_GLYPH;
            hot.more = self.aux0[0] as u32 | ((self.aux0[1] as u32) << 16);
            return (hot, None);
        }
        (hot, Some(cold))
    }
}

/// What the shader reads of every instance from the instance buffer: 32 bytes. `more` is a glyph's atlas corner
/// (u in the low 16 bits, v in the high) or, for any other kind, where the rest of it is in the cold records
/// (record 0, all zeros, for an instance that draws nothing). `kind` has the kind in its low 16 bits and the
/// transition it follows in the high ones (see [`tag`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Hot {
    rect: [f32; 4],
    kind: u32,
    clip: u32,
    transform: u32,
    more: u32,
}

/// The rest of an instance that isn't a glyph, in a storage buffer (`Cold` in `paint.wgsl`). `tracks` are
/// reserved for GPU-evaluated animation, so the format won't change when it comes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Cold {
    radii: [f32; 4],
    aux0: [f32; 4],
    aux1: [u32; 4],
    param: f32,
    stops: u32,
    tracks: u32,
    flags: u32,
}

/// A running transition, as the shader evaluates it (`Track` in `paint.wgsl`): `head` is the easing's kind (0 a
/// curve, 1 steps) with its step position in the next byte, the step count, and the start and duration (f32
/// bits, seconds from [`RenderCore::track_base`]); `ease` the curve; `from` and `to` its ends, four packed colors
/// (a border's sides, or one color in the first) or an opacity's f32 bits. Record 0 holds the time, in `head[2]`.
/// They follow the cold records, in their buffer, so they're the same size (WebGPU guarantees only four storage
/// buffers to a shader).
///
/// A keyframe animation's has [`ANIMATION`] in `head[0]`; its `head[1]` holds its stop count, its direction
/// (`<< 8`), fill (`<< 10`) and whether it's paused (`1 << 12`), and `ease` its iteration count, the seconds it's
/// held at while paused, and its first stop's record (u32 bits); an iteration count of -1 is forever. `from` and `to` are both the element's own
/// value. Its stops follow all the tracks' records, one to a record: the easing to the next in `head[0]` and
/// `head[1]` as a transition's, the offset's f32 bits in `head[2]`, the curve in `ease`, and the value in `from`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct TrackRecord {
    head: [u32; 4],
    ease: [f32; 4],
    from: [u32; 4],
    to: [u32; 4],
}

/// A keyframe animation's flag in [`TrackRecord::head`]`[0]`.
const ANIMATION: u32 = 1 << 16;

/// A value as a record holds it (see [`TrackRecord`]).
fn track_value(v: AnimatedValue) -> [u32; 4] {
    match v {
        AnimatedValue::Colors(c) => c.map(pack),
        AnimatedValue::Opacity(o) => [o.to_bits(), 0, 0, 0],
        // A transform's is evaluated here, not in the shader (see `RenderCore::set_time`).
        AnimatedValue::Transform(_) => [0; 4],
    }
}

/// An easing as a record holds it: its kind and step position, its step count, and its curve.
fn track_easing(e: Easing) -> (u32, u32, [f32; 4]) {
    match e {
        Easing::CubicBezier(p) => (0, 0, p),
        Easing::Steps(n, position) => {
            let position = match position {
                StepPosition::Start => 0,
                StepPosition::End => 1,
                StepPosition::None => 2,
                StepPosition::Both => 3,
            };
            (1 | position << 8, n, [0.0; 4])
        }
    }
}

impl TrackRecord {
    /// Track `t`'s record, its time counted from `base`; an animation's stops are pushed to `stops`, whose
    /// first record is `first`.
    fn of(t: &Track, base: f64, first: u32, stops: &mut Vec<TrackRecord>) -> TrackRecord {
        let (kind, steps, ease) = track_easing(t.easing);
        let start = ((t.start - base) as f32).to_bits();
        let Some(a) = &t.animation else {
            return TrackRecord {
                head: [kind, steps, start, t.duration.to_bits()],
                ease,
                from: track_value(t.from),
                to: track_value(t.to),
            };
        };
        let at = first + stops.len() as u32;
        stops.extend(a.stops.iter().map(|s| {
            let (kind, steps, ease) = track_easing(s.easing);
            TrackRecord {
                head: [kind, steps, s.offset.to_bits(), 0],
                ease,
                from: track_value(s.value),
                to: [0; 4],
            }
        }));
        let flags = a.stops.len() as u32
            | (a.direction as u32) << 8
            | (a.fill as u32) << 10
            | u32::from(a.held.is_some()) << 12;
        TrackRecord {
            head: [ANIMATION, flags, start, t.duration.to_bits()],
            // Forever as -1: WGSL leaves infinities to the implementation.
            ease: [
                if a.iterations.is_finite() { a.iterations } else { -1.0 },
                a.held.unwrap_or(0.0),
                f32::from_bits(at),
                0.0,
            ],
            from: track_value(t.from),
            to: track_value(t.to),
        }
    }
}

/// The transition command `cmd` of `list` follows, as instances carry it: its index plus one, or 0 for none (and
/// for any past the 65535th, which draw their end values).
fn track_of(list: &DisplayList, cmd: usize) -> u32 {
    if list.animated.is_empty() {
        return 0;
    }
    match list.animated.binary_search_by_key(&(cmd as u32), |a| a.0) {
        Ok(k) if list.animated[k].1 < KIND => list.animated[k].1 + 1,
        _ => 0,
    }
}

/// The transition that moves transform command `cmd` of `list` (a `PushTransform`), if one does: the renderer
/// evaluates it each frame, rewriting the transform's record (see [`RenderCore::set_time`]).
fn motion_of(list: &DisplayList, cmd: usize) -> Option<usize> {
    if list.animated.is_empty() || !matches!(list.cmds.get(cmd), Some(Cmd::PushTransform(_))) {
        return None;
    }
    let k = list.animated.binary_search_by_key(&(cmd as u32), |a| a.0).ok()?;
    let t = list.animated[k].1 as usize;
    list.tracks
        .get(t)
        .is_some_and(|t| matches!(t.to, AnimatedValue::Transform(_)))
        .then_some(t)
}

/// Sets the transition instances follow (see [`track_of`]) in their kind's high bits, and returns whether that
/// changed any.
fn tag(hot: &mut [Hot], track: u32) -> bool {
    let mut changed = false;
    for h in hot {
        let kind = (h.kind & KIND) | track << 16;
        changed |= kind != h.kind;
        h.kind = kind;
    }
    changed
}

const _: () = assert!(size_of::<TrackRecord>() == size_of::<Cold>());

const HOT_WORDS: usize = size_of::<Hot>() / 4;
const COLD_WORDS: usize = size_of::<Cold>() / 4;

/// Records as words, to compare without calling out to `memcmp` (a patch compares one per glyph).
fn hot_words(h: &Hot) -> &[u32; HOT_WORDS] {
    bytemuck::cast_ref(h)
}

fn cold_words(c: &Cold) -> &[u32; COLD_WORDS] {
    bytemuck::cast_ref(c)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ClipRecord {
    rect: [f32; 4],
    radii: [f32; 4],
    bounds: [f32; 4],
    parent: u32,
    /// The transform its rect is in.
    xform: u32,
    /// The fade (a record with [`FADES`]) that multiplies the alpha of what's drawn in it: itself, for one;
    /// that of its parent, for a clip; 0 for none.
    alpha: u32,
    /// [`FADES`] for a record that fades rather than clips (a `PushOpacity`'s, its opacity in `rect[0]`, or one
    /// that ends the fades around it, whose `alpha` is 0), with the transition of its opacity in the high 16 bits.
    flags: u32,
}

/// [`ClipRecord::flags`]' mark of a record that fades what's drawn in it instead of clipping it.
const FADES: u32 = 1;

impl ClipRecord {
    /// A record that multiplies the alpha of what's drawn in it by `opacity` (or that transition, which isn't 0),
    /// inside clip `parent`, whose bounds it keeps, and its fades.
    fn fade(opacity: f32, track: u32, parent: u32, clips: &[ClipRecord], xform: u32) -> ClipRecord {
        ClipRecord {
            rect: [opacity, 0.0, 0.0, 0.0],
            radii: [0.0; 4],
            bounds: clips[parent as usize].bounds,
            parent,
            xform,
            alpha: clips.len() as u32,
            flags: FADES | track << 16,
        }
    }
}

/// A transform as the shader reads it (`Xform` in `paint.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct XformRecord {
    m: [f32; 4],
    t: [f32; 4],
    im: [f32; 4],
    it: [f32; 4],
}

impl XformRecord {
    /// A record that moves by `t` from its parent's, record `parent` (which isn't one of these): `it.w` marks it
    /// and `it.z` holds `parent`'s bits (`xform` in paint.wgsl). Changing the parent leaves it as it is.
    fn relative(parent: u32, t: [f32; 2]) -> XformRecord {
        XformRecord {
            m: [1.0, 0.0, 0.0, 1.0],
            t: [t[0], t[1], 1.0, 0.0],
            im: [1.0, 0.0, 0.0, 1.0],
            it: [-t[0], -t[1], f32::from_bits(parent), 1.0],
        }
    }

    /// The record for transform `k` of `info`.
    fn at(info: &[XfInfo], k: usize) -> XformRecord {
        let i = &info[k];
        if i.relative {
            XformRecord::relative(i.parent, [i.local[4], i.local[5]])
        } else {
            XformRecord::of(&i.xf)
        }
    }

    fn of(xf: &Xf) -> XformRecord {
        let [a, b, c, d, e, f] = xf.fwd;
        let [ia, ib, ic, id, ie, iff] = xf.inv;
        XformRecord {
            m: [a, b, c, d],
            t: [e, f, xf.scale, if xf.moves_only() { 0.0 } else { 1.0 }],
            im: [ia, ib, ic, id],
            it: [ie, iff, 0.0, 0.0],
        }
    }
}

/// Transform `local` inside `outer`. One that only moves is added to `outer`'s offset, as paint.wgsl `xform`
/// composes a record [`XformRecord::relative`] to its parent's.
fn compose(outer: &Xf, local: &vector::Transform) -> Xf {
    if !vector::is_translation(local) {
        return Xf::new(vector::concat(&outer.fwd, local));
    }
    let [a, b, c, d, e, f] = outer.fwd;
    let [ia, ib, ic, id, ie, iff] = outer.inv;
    let (x, y) = (local[4], local[5]);
    Xf {
        fwd: [a, b, c, d, a * x + c * y + e, b * x + d * y + f],
        inv: [ia, ib, ic, id, ie - x, iff - y],
        scale: outer.scale,
    }
}

/// Transform `k` of `info` composed with those around it. One that's relative moves from its parent's, which
/// isn't.
fn xf_at(info: &[XfInfo], k: usize) -> Xf {
    let i = &info[k];
    if i.relative {
        compose(&info[i.parent as usize].xf, &i.local)
    } else {
        i.xf
    }
}

/// The device bounds of `bounds` through transform `k` of `info`, as [`xf_at`]'s, without composing one that's
/// relative: its move is added to `bounds`, then its parent's taken.
#[inline]
fn device_bounds_at(info: &[XfInfo], k: usize, bounds: Bounds) -> Bounds {
    let i = &info[k];
    if !i.relative {
        return i.xf.device_bounds(bounds);
    }
    let (x, y) = (i.local[4], i.local[5]);
    info[i.parent as usize]
        .xf
        .device_bounds([bounds[0] + x, bounds[1] + y, bounds[2] + x, bounds[3] + y])
}

/// Whether transform `k` of `info` only moves things, as [`xf_at`]'s does.
#[inline]
fn moves_only_at(info: &[XfInfo], k: usize) -> bool {
    let i = &info[k];
    if i.relative { &info[i.parent as usize] } else { i }.xf.moves_only()
}

/// What a transform record came from, to compose it again when a patch changes it or one around it.
#[derive(Clone, Copy, Debug)]
struct XfInfo {
    /// The transform it's inside (0, the identity, for none).
    parent: u32,
    /// Its own matrix, from the display list.
    local: vector::Transform,
    /// It composed with those around it, kept up to date for one that isn't [`XfInfo::relative`] ([`xf_at`]
    /// composes one that is: a patch that moves the transform around it leaves it as it is).
    xf: Xf,
    /// Whether its record only moves from its parent's ([`XformRecord::relative`]): one that only moves with no
    /// transform inside it (a group's, a row's), so rewriting the transform around it (a scroll container's)
    /// leaves its record as it is.
    relative: bool,
    /// Whether a patch can change it by rewriting its record alone: nothing inside it opened a clip, a layer or a
    /// canvas with a texture of its own, whose bounds were worked out through it. (A canvas drawn straight into
    /// its pass is moved along with it.)
    simple: bool,
    /// Whether a transition moves it, each frame, with nothing else rewritten ([`RenderCore::set_time`]): the
    /// clips and layers inside it are bounded by those around it, not through it, and it's never
    /// [`XfInfo::relative`]. A mask, clip path or canvas inside one pins it where it is (paint repaints those).
    moving: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct StopRecord {
    offset: f32,
    color: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    size: [f32; 2],
    origin: [f32; 2],
    /// The cold record the transitions' records start from.
    tracks: u32,
    pad: [u32; 3],
}

/// Straight-alpha RGBA8, red in the low byte (WGSL's `unpack4x8unorm`), as [`Rgba8::pack`] rounds it.
#[inline]
fn pack(c: Color) -> u32 {
    Rgba8::pack(c).0
}

/// A run's origin, rounded to the pixel its glyphs snap from.
#[inline]
fn run_at(origin: [f32; 2]) -> [f32; 2] {
    [round_px(origin[0]), round_px(origin[1])]
}

fn rect4(r: &RRect) -> [f32; 4] {
    [r.rect.x, r.rect.y, r.rect.w, r.rect.h]
}

/// x0, y0, x1, y1.
type Bounds = [f32; 4];

/// Where one display-list command's instances went, so [`RenderCore::patch`] can rewrite them.
#[derive(Clone, Copy, Debug, Default)]
struct CmdRecord {
    /// Its first instance, and how many (a `PushLayer`'s is its layer's composite, if it drew).
    first: u32,
    count: u32,
    /// The clip it was drawn in.
    clip: u32,
    /// The pass it was drawn in.
    pass: u32,
    /// The transform it was drawn through. (A `PushTransform`'s own record is in `first`.)
    xform: u32,
    /// A glyph run's [`glyph_key`] and the pixel its origin snaps to: one with the same key draws the same
    /// instances, but for their color, moved by as many pixels as its origin moved. [`STALE_KEY`] once a patch
    /// gave it other glyphs.
    key: u64,
    at: [f32; 2],
    /// A glyph run's instances from `first` when it placed them all at once, built afresh (through no transform, or one that only moves), or
    /// [`NOT_WHOLE`]: a full build moves those of a run that only moved.
    whole: u32,
}

/// [`CmdRecord::whole`] for any command but a glyph run placed whole.
const NOT_WHOLE: u32 = u32::MAX;

/// How many records either side of where a glyph run's was a full build looks for it, when the commands before it
/// changed in number: about as many as a scroll container's rows that slide in or out at once draw.
const PREV_REACH: isize = 48;

/// [`CmdRecord::first`] of a `PushLayer` that has no composite (yet): one built as a fade past the layer budget
/// has its fade's clip record there, as a `PushOpacity` does.
const NO_COMPOSITE: u32 = u32::MAX;

/// [`CmdRecord::key`] of a glyph run a patch gave other glyphs (text that changes, a counter or a clock): it's
/// written whole the next time it's patched without hashing its glyphs to compare, as the text most likely
/// changed again. No [`glyph_key`] is this.
const STALE_KEY: u64 = u64::MAX;

/// What a glyph run's instances are made from, besides its color and where it is: its font, size, skew and
/// glyphs, placed from its origin (see [`snap_glyph_at`](sprig_paint::cpu::snap_glyph_at)).
/// The record of a bare glyph in `slot` at `(ox, oy)`, its snapped origin, under the clip and transform in
/// `head`, widening `bounds` to hold it.
#[inline(always)]
fn bare_glyph((ox, oy): (f32, f32), slot: AtlasSlot, (clip, transform): (u32, u32), bounds: &mut Bounds) -> Hot {
    let (x, y) = (ox + slot.x, oy + slot.y);
    let (w, h) = (slot.w, slot.h);
    // Compared rather than `min` and `max`, which treat NaN as missing: one instruction each for what's never NaN.
    let lower = |a: f32, b: f32| if a < b { a } else { b };
    let upper = |a: f32, b: f32| if a > b { a } else { b };
    *bounds = [
        lower(x, bounds[0]),
        lower(y, bounds[1]),
        upper(x + w, bounds[2]),
        upper(y + h, bounds[3]),
    ];
    Hot {
        rect: [x, y, w, h],
        kind: BARE_GLYPH,
        clip,
        transform,
        more: slot.uv,
    }
}

/// Writes the glyphs from the start of a run that its face's `pages` have slots for already into `out`, from
/// its start, as [`Build::direct_glyph`] would each, snapped from the run's rounded origin `(rx, ry)`. Stops at
/// the first glyph without a slot, or when `out` is full; a glyph with nothing to draw takes no record. Returns
/// how many glyphs it took and how many records it wrote.
///
/// A loop of its own, away from [`Build::cmd`]'s many locals, so what it carries from glyph to glyph stays in
/// registers. A run's glyphs are mostly on one page of the table and one baseline: the page is looked up, and the
/// baseline snapped, again only when a glyph's differs from the one before.
#[inline(never)]
fn known_glyphs(
    glyphs: &[GlyphPos],
    pages: &Pages,
    (rx, ry): (f32, f32),
    head: (u32, u32),
    out: &mut [Hot],
    bounds: &mut Bounds,
) -> (usize, usize) {
    let mut b = *bounds;
    let mut wrote = 0;
    let mut taken = 0;
    let (mut at, mut page) = (usize::MAX, &NO_PAGE);
    let (mut y, mut oy) = (None, 0.0);
    for g in glyphs {
        let p = g.glyph as usize / DENSE;
        if p != at {
            let Some(Some(dense)) = pages.get(p) else { break };
            (at, page) = (p, &**dense);
        }
        if y != Some(g.y.to_bits()) {
            (y, oy) = (Some(g.y.to_bits()), snap_glyph_y(g.y) + ry);
        }
        let (sx, sub) = snap_glyph_x(g.x);
        let Some(known) = page[g.glyph as usize % DENSE * 4 + usize::from(sub & 3)] else {
            break;
        };
        let Some(slot) = known else {
            taken += 1;
            continue;
        };
        let Some(record) = out.get_mut(wrote) else { break };
        *record = bare_glyph((sx + rx, oy), slot, head, &mut b);
        wrote += 1;
        taken += 1;
    }
    *bounds = b;
    (taken, wrote)
}

fn glyph_key(font: FontId, size: f32, [skew, blur]: [f32; 2], glyphs: &[GlyphPos]) -> u64 {
    let mut h = FastHasher::default();
    font.hash(&mut h);
    h.write_u32(size.to_bits());
    h.write_u32(skew.to_bits());
    h.write_u32(blur.to_bits());
    h.write_usize(glyphs.len());
    // A glyph and where along the line it is make one word; where across, a second hash beside the first, so
    // the two run side by side rather than one after the other.
    let mut across = FastHasher::default();
    for g in glyphs {
        h.write_u64(u64::from(g.glyph) | u64::from(g.x.to_bits()) << 32);
        across.write_u32(g.y.to_bits());
    }
    h.write_u64(across.finish());
    h.finish().min(STALE_KEY - 1)
}

const EVERYWHERE: Bounds = [-1e9, -1e9, 1e9, 1e9];

/// A mask being built: its pass, what it drew (once its content started), and how it masks.
struct MaskOpen {
    pass: usize,
    drawn: Option<[i32; 4]>,
    content: bool,
    luminance: bool,
    inverted: bool,
}

/// The `PopClip` that closes the clip `cmds[start]` opens.
fn clip_end(cmds: &[Cmd], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in cmds.iter().enumerate().skip(start) {
        match c {
            Cmd::PushClip(_) | Cmd::PushClipPath(_) => depth += 1,
            Cmd::PopClip => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn intersect(a: Bounds, b: Bounds) -> Bounds {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn is_empty(b: Bounds) -> bool {
    b[2] <= b[0] || b[3] <= b[1]
}

/// One drawing pass: the root target (pass 0), or a texture of its own for an opacity layer, a mask, what a mask
/// masks, or a rounded canvas. A pass's texture is the size of its bounds and starts transparent; the root target
/// is cleared to [`RenderCore::canvas`].
#[derive(Clone, Debug)]
pub struct Pass {
    /// The page pixels this pass covers, whole: x0, y0, x1, y1.
    pub bounds: [i32; 4],
    /// What it draws, in order.
    pub items: Vec<PassItem>,
    /// Whether anything draws this pass: false for a layer that turned out empty, which needs no texture.
    pub composited: bool,
    /// The texture it draws into: 0 for the frame's (the root pass's), else a layer texture, of
    /// [`RenderCore::targets`]`[target - 1]` in size.
    pub target: usize,
    /// Where its top-left corner is in its target, in pixels: the layers that share a texture each draw in a
    /// rectangle of their own, of [`Pass::size`].
    pub offset: [u32; 2],
}

impl Pass {
    /// The size of its texture: its bounds, at least a pixel each way.
    pub fn size(&self) -> (u32, u32) {
        let [x0, y0, x1, y1] = self.bounds;
        ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
    }
}

/// What a [`Pass`] draws, in order. Every draw is a strip of four vertices per instance, with the paint pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassItem {
    /// These instances, with an empty texture at group 1.
    Instances(Range<u32>),
    /// The composite of a child layer or masked canvas: its pass index, and its compositing instance.
    Layer(usize, u32),
    /// The composite of what a mask masks: its pass, the mask's pass (none when the mask drew nothing), and the
    /// compositing instance.
    Masked(usize, Option<usize>, u32),
    /// Where the host draws: an index into the hosts.
    Host(usize),
    /// An effect's shapes, drawn with the [`sprig_fx::SHADER`] pipeline: an index for
    /// [`RenderCore::effect_place`].
    Effect(usize),
}

/// A `canvas` element's slot, where the host draws, or an effect's.
#[derive(Clone, Debug)]
struct HostSlot {
    node: NodeId,
    /// Its border box in page pixels (an effect draws around it, as far as its reach).
    shape: RRect,
    /// The whole page pixels it may draw: x0, y0, x1, y1.
    bounds: [i32; 4],
    /// The pass it draws in: its own when masked, else the one it's in.
    pass: usize,
    /// Its display-list command.
    cmd: usize,
    /// Whether it draws into a texture of its own, composited with its rounded shape and clips.
    masked: bool,
    /// The effect it draws, for an effect's slot.
    effect: Option<EffectPart>,
}

/// What an effect's slot draws: the effect, its pixels per unit, and its shapes' instances in
/// [`Buffer::Effects`], made again each frame.
#[derive(Clone, Debug)]
struct EffectPart {
    call: Arc<sprig_fx::effect::Call>,
    scale: f32,
    instances: Range<u32>,
}

/// Where an effect draws, for [`PassItem::Effect`].
#[derive(Clone, Debug, PartialEq)]
pub struct EffectPlace {
    /// Its instances in [`Buffer::Effects`]: draw six vertices for each.
    pub instances: Range<u32>,
    /// Where its uniforms are in [`Buffer::EffectGlobals`], in bytes: bind them at this dynamic offset.
    pub globals: u64,
    /// The target pixels it may change: x, y, width, height. Set it as the scissor.
    pub scissor: [u32; 4],
}

/// A mask waiting to be copied into the atlas texture: its top-left texel and size, and where its pixels start.
#[derive(Clone, Copy, Debug)]
struct Pending {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    at: usize,
}

/// Where a glyph's mask is in the atlas, in the forms instances take it: worked out once when the mask is put in,
/// rather than for every glyph drawn with it.
#[derive(Clone, Copy)]
struct AtlasSlot {
    /// Top-left texel in the atlas, x in the low half and y in the high (an instance's `more`).
    uv: u32,
    /// The mask's offset from the snapped origin, and size, in pixels.
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl AtlasSlot {
    /// Its top-left texel.
    fn u(&self) -> u32 {
        self.uv & 0xffff
    }

    fn v(&self) -> u32 {
        self.uv >> 16
    }
}

/// A glyph mask's font, glyph, size, subpixel offset, skew and blur.
type GlyphKey = (FontId, u32, u32, u8, u32, u32);

/// A glyph [`Atlas::recent`] holds, and its slot.
type Recent = (GlyphKey, Option<AtlasSlot>);

/// A run's font, size, skew and blur: what its glyphs share.
type FaceKey = (FontId, u32, u32, u32);

/// The glyph ids a page of a face's dense table holds, each at four subpixel offsets.
const DENSE: usize = 128;

/// A page of a face's slots by glyph id and subpixel offset: `None` until the glyph is looked up.
type Dense = Box<[Option<Option<AtlasSlot>>; DENSE * 4]>;

/// A page with no slots, for [`known_glyphs`] to start from.
static NO_PAGE: [Option<Option<AtlasSlot>>; DENSE * 4] = [None; DENSE * 4];

/// A face's pages, by glyph id / [`DENSE`], made when a run first draws a glyph in them: a page's text uses a
/// few pages of its fonts' glyphs, wherever the font puts them.
type Pages = Vec<Option<Dense>>;

/// The pages a face may have: glyph ids past them go through the shared maps.
const PAGES: usize = 512;

/// How many glyphs [`Atlas::recent`] holds.
const RECENT: usize = 256;

/// How many paths [`Atlas::recent_paths`] holds.
const RECENT_PATHS: usize = 4;

/// Where a glyph goes in [`Atlas::recent`].
fn recent_slot(key: &GlyphKey) -> usize {
    let (_, glyph, size, sub, skew, blur) = *key;
    let h =
        (glyph.wrapping_mul(4) | u32::from(sub)) ^ size.rotate_right(13) ^ skew.rotate_right(7) ^ blur.rotate_right(19);
    h.wrapping_mul(0x9e37_79b9) as usize >> 24 & (RECENT - 1)
}

/// Side of an atlas page, in texels: masks are packed on shelves within a page, a mask bigger than one takes a block
/// of them, and pages are what the atlas lets go of when it's full at its limit (see [`Atlas::evict`]).
const PAGE: u32 = 256;

/// The faces whose tables [`Atlas::dense`] keeps from one build to the next: past this many, a build starts them
/// again (they're a cache of [`Atlas::slots`], so nothing is rasterized again for it).
const FACES: usize = 256;

/// What a page of the atlas holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PageUse {
    Free,
    /// Shelves of masks of a [`Class`].
    Shelves(Class),
    /// Part of one mask bigger than a page, whose block's top-left page is `head`.
    Block {
        head: u32,
        class: Class,
    },
}

/// Masks likely to stay (glyphs, and paths a full build draws) or not (paths an animation's patch draws for the first
/// time): kept on pages of their own, so an animation's leave whole pages behind when it moves on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Stable = 0,
    Churn = 1,
}

#[derive(Clone, Copy)]
struct Page {
    used: PageUse,
    /// The last build that put a mask on it or drew one from it, as far as is known (see [`Atlas::evict`]).
    stamp: u32,
}

const FREE_PAGE: Page = Page {
    used: PageUse::Free,
    stamp: 0,
};

/// The page a class's masks are being packed on: its index, and its shelf being filled (top, height, next free x),
/// in texels from the page's corner.
#[derive(Clone, Copy, Default)]
struct Shelf {
    page: Option<u32>,
    y: u32,
    h: u32,
    x: u32,
}

/// How full the atlas of glyph and path masks is, and what it has let go of (see [`RenderCore::atlas_stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasStats {
    /// Its texture's side, in texels (one byte each).
    pub size: u32,
    /// The side it may grow to: the budget's, or the backend's largest texture if that's less.
    pub limit: u32,
    /// Its pages, [`ATLAS_PAGE`] texels square, and how many hold masks.
    pub pages: u32,
    pub used_pages: u32,
    /// The glyph and path masks it holds.
    pub masks: usize,
    /// Pages let go of to make room at its limit, since it was made.
    pub evicted_pages: u64,
    /// Times it was emptied whole: grown, or full at its limit with what one frame draws.
    pub clears: u64,
}

/// Side of an atlas page, in texels: what [`AtlasStats::pages`] counts.
pub const ATLAS_PAGE: u32 = PAGE;

/// A square texture's pages, packed with rectangles: on the shelves of a page, or (bigger than a page) on a block of
/// pages, each [`Class`] on pages of its own, and each page stamped with the last build that used it, for
/// [`Packer::evict`] to let the least recently used go. The glyph atlas's and the image atlas's.
struct Packer {
    /// Its side, in texels: a multiple of [`PAGE`].
    size: u32,
    /// Its pages, row by row, `size / PAGE` to a row.
    pages: Vec<Page>,
    /// Each class's page being packed.
    shelves: [Shelf; 2],
    /// The build being made, counted: what pages are stamped with.
    build: u32,
    /// The pages, across and down, the last rectangle that found no room wanted.
    wanted: (u32, u32),
    /// Scratch for [`Packer::evict`]: the pages let go of, by index.
    gone: Vec<bool>,
    evicted_pages: u64,
}

impl Packer {
    fn new(size: u32) -> Packer {
        let cols = (size / PAGE) as usize;
        Packer {
            size,
            pages: vec![FREE_PAGE; cols * cols],
            shelves: [Shelf::default(); 2],
            build: 0,
            wanted: (1, 1),
            gone: Vec::new(),
            evicted_pages: 0,
        }
    }

    /// Empties it at `size`, keeping its count of builds and of the pages it let go of.
    fn resize(&mut self, size: u32) {
        let cols = (size / PAGE) as usize;
        self.size = size;
        self.pages.clear();
        self.pages.resize(cols * cols, FREE_PAGE);
        self.shelves = [Shelf::default(); 2];
        self.wanted = (1, 1);
    }

    /// Empties it.
    fn clear(&mut self) {
        self.pages.fill(FREE_PAGE);
        self.shelves = [Shelf::default(); 2];
    }

    /// Its pages to a row.
    fn cols(&self) -> u32 {
        self.size / PAGE
    }

    /// The page texel `(u, v)` is on.
    fn page_at(&self, u: u32, v: u32) -> usize {
        ((v / PAGE) * self.cols() + u / PAGE) as usize
    }

    /// The page whose stamp stands for page `at`'s: the head of its block, if it's in one.
    fn head(&self, at: usize) -> usize {
        match self.pages[at].used {
            PageUse::Block { head, .. } => head as usize,
            _ => at,
        }
    }

    /// The pages that hold something.
    fn used_pages(&self) -> usize {
        self.pages.iter().filter(|p| p.used != PageUse::Free).count()
    }

    /// The [`Class::Stable`] pages that hold something.
    fn stable_pages(&self) -> usize {
        let stable = |p: &&Page| {
            matches!(
                p.used,
                PageUse::Shelves(Class::Stable)
                    | PageUse::Block {
                        class: Class::Stable,
                        ..
                    }
            )
        };
        self.pages.iter().filter(stable).count()
    }

    /// Places a `w` by `h` rectangle of `class`, or `None` when there's no room for it: on the shelves of its
    /// class's page, or a new page's, or (bigger than a page) a block of free pages.
    fn allocate(&mut self, w: u32, h: u32, class: Class) -> Option<(u32, u32)> {
        if w > PAGE || h > PAGE {
            let (kw, kh) = (w.div_ceil(PAGE), h.div_ceil(PAGE));
            let Some(head) = self.free_block(kw, kh) else {
                self.wanted = (kw, kh);
                return None;
            };
            let (cols, head32) = (self.cols() as usize, head as u32);
            for row in 0..kh as usize {
                for col in 0..kw as usize {
                    self.pages[head + row * cols + col] = Page {
                        used: PageUse::Block { head: head32, class },
                        stamp: self.build,
                    };
                }
            }
            return Some(self.corner(head));
        }
        let mut s = self.shelves[class as usize];
        if let Some(page) = s.page {
            if s.x + w > PAGE {
                s.y += s.h;
                s.h = 0;
                s.x = 0;
            }
            if s.y + h <= PAGE {
                let (u, v) = self.corner(page as usize);
                let at = (u + s.x, v + s.y);
                s.x += w;
                s.h = s.h.max(h);
                self.shelves[class as usize] = s;
                self.pages[page as usize].stamp = self.build;
                return Some(at);
            }
        }
        let Some(page) = self.free_block(1, 1) else {
            self.wanted = (1, 1);
            return None;
        };
        self.pages[page] = Page {
            used: PageUse::Shelves(class),
            stamp: self.build,
        };
        self.shelves[class as usize] = Shelf {
            page: Some(page as u32),
            y: 0,
            h,
            x: w,
        };
        Some(self.corner(page))
    }

    /// Page `at`'s top-left texel.
    fn corner(&self, at: usize) -> (u32, u32) {
        let cols = self.cols() as usize;
        ((at % cols) as u32 * PAGE, (at / cols) as u32 * PAGE)
    }

    /// The top-left page of the first `kw` by `kh` block of free pages, if there is one.
    fn free_block(&self, kw: u32, kh: u32) -> Option<usize> {
        self.best_block(kw, kh, |p| (p.used == PageUse::Free).then_some(0))
    }

    /// The top-left page of the `kw` by `kh` block every page of which `cost` takes (`None` for one it can't),
    /// whose costliest page costs least: the first such, on a tie.
    fn best_block(&self, kw: u32, kh: u32, cost: impl Fn(&Page) -> Option<u32>) -> Option<usize> {
        let cols = self.cols();
        if kw > cols || kh > cols {
            return None;
        }
        let mut best: Option<(u32, usize)> = None;
        for row in 0..=cols - kh {
            'at: for col in 0..=cols - kw {
                let mut worst = 0;
                for r in row..row + kh {
                    for c in col..col + kw {
                        let at = (r * cols + c) as usize;
                        let Some(k) = cost(&self.pages[self.head(at)]) else {
                            continue 'at;
                        };
                        worst = worst.max(k);
                    }
                }
                let head = (row * cols + col) as usize;
                if worst == 0 {
                    return Some(head);
                }
                if best.is_none_or(|(b, _)| worst < b) {
                    best = Some((worst, head));
                }
            }
        }
        best.map(|(_, head)| head)
    }

    /// Stamps the page texel `uv` (u in the low half, v in the high) is on with this build.
    fn stamp(&mut self, uv: u32) {
        let at = self.page_at(uv & 0xffff, uv >> 16);
        let head = self.head(at);
        self.pages[head].stamp = self.build;
    }

    /// Lets pages go: of those this build hasn't stamped, the least recently stamped first, until a quarter of the
    /// pages are free and there's a block for the rectangle that wanted one. Unless `at_limit`, only
    /// [`Class::Churn`] pages go. Marks those that went in `gone`, and returns how many did.
    fn evict(&mut self, at_limit: bool) -> usize {
        let build = self.build;
        // What letting a page go costs: 0 for a free one, more the more recently it was stamped, and `None` for one
        // that can't go.
        let cost = |p: &Page| -> Option<u32> {
            let class = match p.used {
                PageUse::Free => return Some(0),
                PageUse::Shelves(class) | PageUse::Block { class, .. } => class,
            };
            (p.stamp != build && (at_limit || class == Class::Churn)).then(|| u32::MAX - build.wrapping_sub(p.stamp))
        };
        self.gone.clear();
        self.gone.resize(self.pages.len(), false);
        let mut free = self.pages.iter().filter(|p| p.used == PageUse::Free).count();
        // The oldest first, among heads (a block goes whole).
        let mut old: Vec<(u32, usize)> = (0..self.pages.len())
            .filter(|&at| self.head(at) == at)
            .filter_map(|at| Some((cost(&self.pages[at]).filter(|&c| c > 0)?, at)))
            .collect();
        old.sort_unstable();
        let mut evicted = 0;
        for &(_, head) in &old {
            if free >= self.pages.len() / 4 {
                break;
            }
            let n = self.free_page(head);
            free += n;
            evicted += n;
        }
        let (kw, kh) = self.wanted;
        if self.free_block(kw, kh).is_none()
            && let Some(head) = self.best_block(kw, kh, cost)
        {
            let cols = self.cols() as usize;
            for row in 0..kh as usize {
                for col in 0..kw as usize {
                    let at = self.head(head + row * cols + col);
                    evicted += self.free_page(at);
                }
            }
        }
        if evicted > 0 {
            self.evicted_pages += evicted as u64;
            for s in &mut self.shelves {
                if s.page.is_some_and(|p| self.gone[p as usize]) {
                    *s = Shelf::default();
                }
            }
        }
        evicted
    }

    /// Whether the page texel `uv` is on went in the last [`Packer::evict`].
    fn gone_uv(&self, uv: u32) -> bool {
        self.gone[self.page_at(uv & 0xffff, uv >> 16)]
    }

    /// Lets page `head` go, with the rest of its block if it heads one, marking them in `gone`. Returns how many
    /// pages went.
    fn free_page(&mut self, head: usize) -> usize {
        match self.pages[head].used {
            PageUse::Free => 0,
            PageUse::Shelves(_) => {
                self.pages[head] = FREE_PAGE;
                self.gone[head] = true;
                1
            }
            PageUse::Block { head: h, .. } => {
                let mut n = 0;
                for at in 0..self.pages.len() {
                    if matches!(self.pages[at].used, PageUse::Block { head, .. } if head == h) {
                        self.pages[at] = FREE_PAGE;
                        self.gone[at] = true;
                        n += 1;
                    }
                }
                n
            }
        }
    }
}

/// An image level waiting for a backend to copy it into the image atlas: its pixels are the image's own.
struct ImagePending {
    x: u32,
    y: u32,
    image: Arc<Image>,
    level: u32,
}

/// The atlas of images (RGBA8, premultiplied and sRGB-encoded, as [`Image::rgba`] gives them), by image and mip
/// level: packed on pages as masks are, without padding (the shader never samples past an image's own texels), and
/// held to a budget the same way.
struct ImageAtlas {
    packer: Packer,
    /// The biggest side it may grow to: a multiple of [`PAGE`], at most the backend's largest texture (see
    /// [`RenderCore::set_image_atlas_budget`]).
    limit: u32,
    /// Each image level's top-left texel (u in the low half, v in the high), by image id and level.
    slots: FastMap<(u64, u32), u32>,
    pending: Vec<ImagePending>,
    /// Whether the build being made may let pages go when it runs out of room: a full build's, which draws every
    /// image it needs (see [`ImageAtlas::evict`]).
    may_evict: bool,
    clears: u64,
}

impl ImageAtlas {
    fn new(limit: u32) -> ImageAtlas {
        ImageAtlas {
            packer: Packer::new(IMAGE_ATLAS_SIZE.min(limit)),
            limit,
            slots: FastMap::default(),
            pending: Vec::new(),
            may_evict: false,
            clears: 0,
        }
    }

    fn size(&self) -> u32 {
        self.packer.size
    }

    /// Starts a full build: a new stamp.
    fn begin(&mut self) {
        self.packer.build = self.packer.build.wrapping_add(1);
    }

    /// Empties it. The images waiting to be copied go too.
    fn clear(&mut self) {
        self.clears += 1;
        self.slots.clear();
        self.pending.clear();
        self.packer.clear();
    }

    /// Empties it at `size` on a side.
    fn resize(&mut self, size: u32) {
        self.packer.resize(size);
        self.clear();
    }

    /// Empties it at twice the size (or its limit, if that's less), when that's bigger. Returns whether it did.
    fn grow(&mut self) -> bool {
        let size = (self.size() * 2).min(self.limit);
        if size <= self.size() {
            return false;
        }
        self.resize(size);
        true
    }

    /// The top-left texel of `image`'s level `level`, put in the first time (and copied by the backend from the
    /// image itself), its page stamped with this build. `Err` when there's no room.
    fn slot(&mut self, image: &Arc<Image>, level: u32) -> Result<u32, ()> {
        let key = (image.id(), level);
        if let Some(&uv) = self.slots.get(&key) {
            self.packer.stamp(uv);
            return Ok(uv);
        }
        let (w, h) = image.level_size(level);
        let (u, v) = self.packer.allocate(w, h, Class::Stable).ok_or(())?;
        let uv = u | v << 16;
        self.slots.insert(key, uv);
        self.pending.push(ImagePending {
            x: u,
            y: v,
            image: image.clone(),
            level,
        });
        Ok(uv)
    }

    /// Makes room, when a full build finds none and it's at its limit: the pages this build hasn't drawn from go,
    /// least recently used first (see [`Packer::evict`]). Below its limit nothing goes: it grows instead. Returns
    /// whether any went; once none can, the rest of the build doesn't ask.
    fn evict(&mut self) -> bool {
        if !self.may_evict || self.packer.evict(self.size() >= self.limit) == 0 {
            self.may_evict = false;
            return false;
        }
        let packer = &self.packer;
        self.slots.retain(|_, uv| !packer.gone_uv(*uv));
        self.pending.retain(|p| !packer.gone_uv(p.x | p.y << 16));
        true
    }

    fn stats(&self) -> AtlasStats {
        AtlasStats {
            size: self.size(),
            limit: self.limit,
            pages: self.packer.pages.len() as u32,
            used_pages: self.packer.used_pages() as u32,
            masks: self.slots.len(),
            evicted_pages: self.packer.evicted_pages,
            clears: self.clears,
        }
    }
}

/// The atlas of glyph and path masks, and beside it the atlas of images.
struct Atlas {
    /// Its pages, and its side, in texels: a multiple of [`PAGE`].
    packer: Packer,
    /// The backend's largest texture.
    max: u32,
    /// The biggest side it may grow to: a multiple of [`PAGE`], at most `max` (see [`RenderCore::set_atlas_budget`]).
    limit: u32,
    /// The masks put in since a backend last copied them: where each goes, and where its pixels start in
    /// `pixels`. Kept from frame to frame for their room.
    pending: Vec<Pending>,
    pixels: Vec<u8>,
    slots: FastMap<GlyphKey, Option<AtlasSlot>>,
    /// The glyphs last looked up, in a slot each by their glyph, subpixel offset and size, ahead of `slots`: a
    /// run of text asks for the same few again and again.
    recent: Box<[Option<Recent>; RECENT]>,
    /// The faces runs have drawn in since their tables were last started again, each with its index in `dense`.
    faces: FastMap<FaceKey, u32>,
    /// The face last looked up in `faces`, and its index: runs side by side are mostly in one.
    last_face: Option<(FaceKey, usize)>,
    /// The faces' slots, looked up ahead of `recent` and `slots`. Kept when the atlas empties, to be filled
    /// again.
    dense: Vec<Pages>,
    /// Vector paths' masks, by [`vector::mask_key`].
    paths: FastMap<MaskKey, Option<AtlasSlot>>,
    /// The paths last looked up, ahead of `paths`, the oldest next to go: copies of an animation or an icon ask
    /// for the same few masks in turn.
    recent_paths: [Option<(MaskKey, Option<AtlasSlot>)>; RECENT_PATHS],
    next_recent_path: usize,
    /// Whether new paths' masks are [`Class::Stable`]: while a full build draws a page, rather than a patch an
    /// animation's next frame (see [`RenderCore::build`]).
    stable_paths: bool,
    /// Whether the build being made may let pages go when it runs out of room: a full build's, which knows every
    /// mask it draws (see [`Build::evict`]).
    may_evict: bool,
    clears: u64,
    /// What rasterizing a path's or a clip's mask works in, kept: an animation asks for new ones every frame.
    mask: MaskScratch,
    /// How many times masks were let go of: a slot found in one epoch is good until the next.
    epoch: u32,
    images: ImageAtlas,
}

impl Atlas {
    fn new(max: u32, limit: u32) -> Atlas {
        Atlas::sized(ATLAS_SIZE.min(limit), max, limit)
    }

    fn sized(size: u32, max: u32, limit: u32) -> Atlas {
        Atlas {
            packer: Packer::new(size),
            max,
            limit,
            pending: Vec::new(),
            pixels: Vec::new(),
            slots: FastMap::default(),
            recent: Box::new([None; RECENT]),
            faces: FastMap::default(),
            last_face: None,
            dense: Vec::new(),
            paths: FastMap::default(),
            recent_paths: [None; RECENT_PATHS],
            next_recent_path: 0,
            stable_paths: true,
            may_evict: false,
            clears: 0,
            mask: MaskScratch::default(),
            epoch: 0,
            images: ImageAtlas::new(atlas_side(IMAGE_ATLAS_BUDGET / 4, max)),
        }
    }

    /// Its side, in texels.
    fn size(&self) -> u32 {
        self.packer.size
    }

    /// Empties it at `size` on a side, keeping what its maps and lists have room for.
    fn resize(&mut self, size: u32) {
        self.packer.resize(size);
        (self.stable_paths, self.may_evict, self.next_recent_path) = (true, false, 0);
        self.clear();
    }

    /// Empties it at twice the size (or its limit, if that's less), when that's bigger. Returns whether it did.
    fn grow(&mut self) -> bool {
        let size = (self.size() * 2).min(self.limit);
        if size <= self.size() {
            return false;
        }
        self.resize(size);
        true
    }

    /// Starts a full build: a new stamp, and the faces' tables started again when there are too many to keep.
    fn begin(&mut self) {
        self.packer.build = self.packer.build.wrapping_add(1);
        if self.faces.len() > FACES {
            self.faces.clear();
            self.last_face = None;
            self.dense.truncate(FACES);
        }
    }

    /// The [`Class::Stable`] pages that hold masks: past half of them, a build grows the atlas (see
    /// [`RenderCore::build`]).
    fn stable_pages(&self) -> usize {
        self.packer.stable_pages()
    }

    fn stats(&self) -> AtlasStats {
        AtlasStats {
            size: self.size(),
            limit: self.limit,
            pages: self.packer.pages.len() as u32,
            used_pages: self.packer.used_pages() as u32,
            masks: self.slots.values().chain(self.paths.values()).flatten().count(),
            evicted_pages: self.packer.evicted_pages,
            clears: self.clears,
        }
    }

    /// Empties it. The masks waiting to be copied go too: nothing draws them any more.
    fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.clears += 1;
        self.pending.clear();
        self.pixels.clear();
        self.slots.clear();
        self.recent.fill(None);
        self.faces.clear();
        self.last_face = None;
        self.paths.clear();
        self.recent_paths = [None; RECENT_PATHS];
        self.packer.clear();
    }

    /// Places a `w` by `h` mask with a texel of padding, or `None` when there's no room for it (see
    /// [`Packer::allocate`]).
    fn allocate(&mut self, w: u32, h: u32, path: bool) -> Option<(u32, u32)> {
        let class = if path && !self.stable_paths {
            Class::Churn
        } else {
            Class::Stable
        };
        self.packer.allocate(w + 1, h + 1, class)
    }

    /// Makes room, when a full build finds none: the pages holding the masks in `live` (all the build has drawn so
    /// far) are stamped with this build, and of the rest, those the build hasn't touched are let go of, the least
    /// recently stamped first, until a quarter of the pages are free and there's a block for the mask that wanted
    /// one. Below its limit, only [`Class::Churn`] pages go: it grows instead. Returns whether any went: a new
    /// epoch, so what found a slot in one of them looks it up again.
    fn evict(&mut self, live: impl Iterator<Item = u32>) -> bool {
        for uv in live {
            self.packer.stamp(uv);
        }
        if self.packer.evict(self.size() >= self.limit) == 0 {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1);
        let packer = &self.packer;
        let kept = |slot: &Option<AtlasSlot>| slot.is_none_or(|s| !packer.gone_uv(s.uv));
        self.slots.retain(|_, slot| kept(slot));
        self.paths.retain(|_, slot| kept(slot));
        for r in self.recent.iter_mut() {
            if r.is_some_and(|(_, slot)| !kept(&slot)) {
                *r = None;
            }
        }
        for r in &mut self.recent_paths {
            if r.is_some_and(|(_, slot)| !kept(&slot)) {
                *r = None;
            }
        }
        for page in self.dense.iter_mut().flatten().flatten() {
            for known in page.iter_mut() {
                if known.is_some_and(|slot| !kept(&slot)) {
                    *known = None;
                }
            }
        }
        // Their pixels stay in `pixels` until the next copy, unread.
        self.pending.retain(|p| !packer.gone_uv(p.x | p.y << 16));
        true
    }

    /// The index in `dense` of a run's face, emptying a kept table for one new since the atlas was emptied.
    fn face(&mut self, font: FontId, size: f32, [skew, blur]: [f32; 2]) -> usize {
        let key = (font, size.to_bits(), skew.to_bits(), blur.to_bits());
        if let Some((last, at)) = self.last_face
            && last == key
        {
            return at;
        }
        let next = self.faces.len();
        let at = *self.faces.entry(key).or_insert(next as u32) as usize;
        if at == next {
            match self.dense.get_mut(at) {
                Some(pages) => pages.iter_mut().flatten().for_each(|page| page.fill(None)),
                None => self.dense.push(Vec::new()),
            }
        }
        self.last_face = Some((key, at));
        at
    }

    /// The slot [`Atlas::face_glyph`] gave a glyph in a face before, if it did: small enough to inline where every
    /// glyph of a run is placed, which almost always finds it.
    #[inline]
    fn known_glyph(&self, face: usize, glyph: u32, sub: u8) -> Option<Option<AtlasSlot>> {
        let page = self.dense[face].get(glyph as usize / DENSE)?.as_ref()?;
        page[glyph as usize % DENSE * 4 + usize::from(sub & 3)]
    }

    /// [`Atlas::glyph`] for a run's glyph, in the face [`Atlas::face`] gave.
    #[allow(clippy::too_many_arguments)]
    fn face_glyph(
        &mut self,
        face: usize,
        engine: &mut dyn GlyphSource,
        font: FontId,
        glyph: u32,
        size: f32,
        style: [f32; 2],
        sub: u8,
    ) -> Result<Option<AtlasSlot>, ()> {
        let (page, at) = (
            glyph as usize / DENSE,
            glyph as usize % DENSE * 4 + usize::from(sub & 3),
        );
        if page >= PAGES {
            return self.glyph(engine, font, glyph, size, style, sub);
        }
        if let Some(Some(p)) = self.dense[face].get(page)
            && let Some(slot) = p[at]
        {
            return Ok(slot);
        }
        let slot = self.glyph(engine, font, glyph, size, style, sub)?;
        let pages = &mut self.dense[face];
        if pages.len() <= page {
            pages.resize_with(page + 1, || None);
        }
        pages[page].get_or_insert_with(|| Box::new([None; DENSE * 4]))[at] = Some(slot);
        Ok(slot)
    }

    /// The glyph's slot, rasterizing and uploading it the first time. `Err` when the atlas is full.
    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        glyph: u32,
        size: f32,
        [skew, blur]: [f32; 2],
        sub: u8,
    ) -> Result<Option<AtlasSlot>, ()> {
        let key = (font, glyph, size.to_bits(), sub, skew.to_bits(), blur.to_bits());
        let at = recent_slot(&key);
        if let Some((k, slot)) = self.recent[at]
            && k == key
        {
            return Ok(slot);
        }
        let slot = match self.slots.get(&key) {
            Some(slot) => *slot,
            None => {
                let mask: GlyphMask = blur_mask(glyph_mask(engine, font, glyph, size, skew, sub), blur);
                let slot = self.upload(&mask, false)?;
                self.slots.insert(key, slot);
                slot
            }
        };
        self.recent[at] = Some((key, slot));
        Ok(slot)
    }

    /// The slot of the path's mask whose key ([`vector::mask_key`]'s) is `key`, if it's one of the last few
    /// looked up: small enough to inline where paths are drawn, and an animation draws the same few in turn.
    #[inline]
    fn known_path(&self, key: &MaskKey) -> Option<Option<AtlasSlot>> {
        self.recent_paths
            .iter()
            .flatten()
            .find(|(k, _)| k == key)
            .map(|&(_, slot)| slot)
    }

    /// The slot of a path's mask, its key `key` ([`vector::mask_key`]'s), rasterizing and uploading it the first
    /// time; ask [`Atlas::known_path`] first. `Err` when the atlas is full.
    fn path(
        &mut self,
        key: MaskKey,
        path: &vector::Path,
        t: &vector::Transform,
        style: &vector::PathStyle,
        sub: [u8; 2],
    ) -> Result<Option<AtlasSlot>, ()> {
        let slot = match self.paths.get(&key) {
            Some(&slot) => slot,
            None => {
                let mut scratch = std::mem::take(&mut self.mask);
                let slot = self.upload(path_mask_with(path, t, style, sub, &mut scratch), true);
                self.mask = scratch;
                let slot = slot?;
                self.paths.insert(key, slot);
                slot
            }
        };
        self.recent_paths[self.next_recent_path] = Some((key, slot));
        self.next_recent_path = (self.next_recent_path + 1) % RECENT_PATHS;
        Ok(slot)
    }

    /// The slot of a clip path's mask, as [`Atlas::path`].
    fn clip(&mut self, clip: &ClipPath, sub: [u8; 2]) -> Result<Option<AtlasSlot>, ()> {
        let key = clip_key(clip, sub);
        if let Some(slot) = self.paths.get(&key) {
            return Ok(*slot);
        }
        let mut scratch = std::mem::take(&mut self.mask);
        let slot = self.upload(clip_mask_with(clip, sub, &mut scratch), true);
        self.mask = scratch;
        let slot = slot?;
        self.paths.insert(key, slot);
        Ok(slot)
    }

    /// Puts a mask in the atlas: `None` if it covers nothing, `Err` when the atlas is full.
    fn upload(&mut self, mask: &GlyphMask, path: bool) -> Result<Option<AtlasSlot>, ()> {
        if mask.w == 0 || mask.h == 0 || mask.cov.iter().all(|&c| c <= 0.0) {
            return Ok(None);
        }
        let (w, h) = (mask.w as u32, mask.h as u32);
        let (u, v) = self.allocate(w, h, path).ok_or(())?;
        let at = self.pixels.len();
        self.pixels
            .extend(mask.cov.iter().map(|&c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
        self.pending.push(Pending { x: u, y: v, w, h, at });
        Ok(Some(AtlasSlot {
            uv: u | v << 16,
            x: mask.x as f32,
            y: mask.y as f32,
            w: w as f32,
            h: h as f32,
        }))
    }
}

/// One of the buffers the shader reads (see the crate's bindings).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Buffer {
    /// The instances, a vertex buffer.
    Instances,
    /// Each instance's color, a vertex buffer.
    Colors,
    /// The rest of each instance that isn't a glyph, then the transitions' records: a storage buffer.
    Colds,
    /// Clip records, a storage buffer.
    Clips,
    /// Gradient stops, a storage buffer.
    Stops,
    /// Transform records, a storage buffer.
    Xforms,
    /// Each pass's uniforms, [`GLOBALS_STRIDE`] bytes apart: a uniform buffer.
    Globals,
    /// The effects' shapes ([`sprig_fx::Instance`]s), a vertex buffer for the [`sprig_fx::SHADER`] pipeline.
    Effects,
    /// The uniforms of each effect's draw, [`GLOBALS_STRIDE`] bytes apart (see [`EffectPlace::globals`]): a
    /// uniform buffer for the [`sprig_fx::SHADER`] pipeline.
    EffectGlobals,
}

impl Buffer {
    /// Every buffer, in order.
    pub const ALL: [Buffer; 9] = [
        Buffer::Instances,
        Buffer::Colors,
        Buffer::Colds,
        Buffer::Clips,
        Buffer::Stops,
        Buffer::Xforms,
        Buffer::Globals,
        Buffer::Effects,
        Buffer::EffectGlobals,
    ];

    /// The bytes it starts with room for.
    const START: [u64; 9] = [
        64 * 1024,
        4 * 1024,
        16 * 1024,
        4 * 1024,
        1024,
        1024,
        4 * GLOBALS_STRIDE,
        1024,
        GLOBALS_STRIDE,
    ];
}

/// What a write copies: one of the core's own records, by element (bytes for the uniforms).
#[derive(Clone, Copy, Debug)]
enum Src {
    Hot,
    Colors,
    Colds,
    Clips,
    Stops,
    Xforms,
    Globals,
    /// The transitions' records, after the cold records.
    Tracks,
    /// The time transitions are drawn at, in the first transition record.
    Time,
    /// The effects' shapes.
    Effects,
    /// The effects' uniforms, in bytes.
    EffectGlobals,
}

/// A write waiting for a backend: a range of a record.
#[derive(Clone, Debug)]
struct Write {
    src: Src,
    range: Range<usize>,
}

/// Bytes for a backend to copy into one of its buffers.
#[derive(Clone, Copy, Debug)]
pub struct BufferWrite<'a> {
    /// The buffer.
    pub buffer: Buffer,
    /// Where in it, in bytes: a multiple of four.
    pub offset: u64,
    /// What to write there: a multiple of four bytes.
    pub data: &'a [u8],
}

/// Coverage for a backend to copy into the atlas texture.
#[derive(Clone, Copy, Debug)]
pub struct AtlasWrite<'a> {
    /// The top-left texel.
    pub x: u32,
    pub y: u32,
    /// The size, in texels.
    pub width: u32,
    pub height: u32,
    /// One byte a texel, row after row, `width` bytes a row.
    pub pixels: &'a [u8],
}

/// Image texels for a backend to copy into the image atlas texture.
#[derive(Clone, Copy, Debug)]
pub struct ImageWrite<'a> {
    /// The top-left texel.
    pub x: u32,
    pub y: u32,
    /// The size, in texels.
    pub width: u32,
    pub height: u32,
    /// Four bytes a texel (premultiplied RGBA, sRGB-encoded), row after row, `width * 4` bytes a row.
    pub pixels: &'a [u8],
}

/// Where the host draws one `canvas`, in its pass's target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostPlace {
    /// The canvas element.
    pub node: NodeId,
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

/// The draw data of a display list, kept from frame to frame and updated in place (see the crate docs for what
/// a backend does with it).
pub struct RenderCore {
    /// The bytes each buffer must have room for.
    capacity: [u64; 9],
    /// The writes waiting for a backend.
    writes: Vec<Write>,
    /// Whether a display list was prepared.
    prepared: bool,
    atlas: Atlas,
    passes: Vec<Pass>,
    /// The sizes of the layer passes' textures (see [`RenderCore::targets`]), and the depths and order
    /// [`place_passes`] works in.
    targets: Vec<(u32, u32)>,
    depths: Vec<u32>,
    order: Vec<usize>,
    /// The texels a build's layers may have before the next one fades what it draws instead (see
    /// [`RenderCore::set_layer_budget`]).
    layer_budget: u64,
    hosts: Vec<HostSlot>,
    /// The effects' shapes, every effect slot's in turn, and the time they were made for.
    fx: sprig_fx::Fx,
    effects_time: f64,
    /// Each slot's effect uniforms, [`GLOBALS_STRIDE`] bytes apart.
    effect_globals: Vec<u8>,
    canvas: Color,
    /// The page size of the display list uploaded last.
    page: (f32, f32),
    /// What was uploaded last, kept to patch.
    cpu_hot: Vec<Hot>,
    cpu_colors: Vec<u32>,
    cpu_colds: Vec<Cold>,
    cpu_clips: Vec<ClipRecord>,
    cpu_stops: Vec<StopRecord>,
    cpu_xforms: Vec<XformRecord>,
    xf_info: Vec<XfInfo>,
    /// The transform records that aren't [`XfInfo::relative`], in order: those a patch composes again (a list of
    /// rows has one, its scroll container's, where it has a transform for each row).
    xf_deep: Vec<u32>,
    records: Vec<CmdRecord>,
    /// The atlas epoch `cpu_hot`'s glyphs were found in, if every one was.
    hot_epoch: Option<u32>,
    /// The instances and records before those, kept for their room.
    back_hot: Vec<Hot>,
    back_records: Vec<CmdRecord>,
    /// A build's working lists, kept for the next.
    build_scratch: Scratch,
    /// The per-pass uniforms.
    cpu_globals: Vec<u8>,
    /// By command, whether it's been patched since the display list last changed length: text that changed
    /// once (a counter, a clock) likely changes again, so the next full build gives its glyph runs more room.
    changing: Vec<bool>,
    /// How many gradient stops the last full upload had: patches append, so they're bounded by it.
    prepared_stops: usize,
    /// Bytes written to buffers by the last prepare or patch.
    uploaded: u64,
    /// The instance ranges a patch writes, whole or (`patch_colors`) only their colors, and the cold records it
    /// rewrites, kept for the next.
    patch_writes: Vec<Range<u32>>,
    patch_colors: Vec<Range<u32>>,
    patch_colds: Vec<Range<u32>>,
    /// A patch's commands to build again (its ranges, widened to whole mask clips) and the clip records it
    /// rewrites, kept for the next.
    patch_visit: Vec<Range<usize>>,
    patch_clips: Vec<usize>,
    /// The transforms transitions move ([`XfInfo::moving`]), in order, and their transitions; and those
    /// [`RenderCore::set_time`] last moved.
    motions: Vec<(u32, u32)>,
    moved: Vec<u32>,
    /// The root target's size and the page pixel at its top-left corner, when set with
    /// [`RenderCore::set_view`]; otherwise the target is the page's size, at the origin.
    view: Option<((u32, u32), (f32, f32))>,
    /// The transitions uploaded, their records (in the cold records' buffer, after them, from record
    /// `track_at`), the time they're drawn at, and the time their records count from (an f32 from there keeps its
    /// precision however long the page has been open).
    cpu_tracks: Vec<Track>,
    track_at: u32,
    track_records: Vec<TrackRecord>,
    /// Scratch for an animation's stop records, kept for its allocation.
    track_stops: Vec<TrackRecord>,
    track_time: f64,
    track_base: f64,
    /// The time last set, as the shader reads it: f32 bits, seconds from `track_base`.
    time: u32,
    /// The instances splices left behind, drawn by nothing, since the last full build; and how many items the root
    /// pass had after it: past a bound on either, a splice builds whole instead, which compacts them.
    dead: usize,
    items_built: usize,
    /// A splice's working lists, kept for the next.
    splice_work: SpliceWork,
}

/// [`RenderCore::splice`]'s working lists: the records of the commands it adds, the items each run of them
/// draws (by run), what replaces an item it splits, each run's anchor (the record of the command beside it, and
/// whether it's before), and the pass and open list it builds them in.
#[derive(Default)]
struct SpliceWork {
    records: Vec<CmdRecord>,
    items: Vec<(usize, PassItem)>,
    seq: Vec<PassItem>,
    anchors: Vec<(CmdRecord, bool)>,
    /// The clip and transform open where each run added goes.
    opened: Vec<(u32, u32)>,
    passes: Vec<Pass>,
    open: Vec<(usize, f32, Bounds, usize)>,
}

/// How many instances splices may leave behind however few are drawn: past both this and as many as are drawn,
/// a splice builds whole instead.
const SPLICE_ROOM: usize = 4096;

/// How far a splice looks either side of a run it adds for a command that drew, to draw the run beside.
const SPLICE_WALK: usize = 64;

impl RenderCore {
    /// An empty core for a backend whose textures may be `max_texture` texels on a side.
    pub fn new(max_texture: u32) -> RenderCore {
        RenderCore {
            capacity: Buffer::START,
            writes: Vec::new(),
            prepared: false,
            atlas: Atlas::new(max_texture, atlas_side(ATLAS_BUDGET, max_texture)),
            passes: Vec::new(),
            targets: Vec::new(),
            depths: Vec::new(),
            order: Vec::new(),
            layer_budget: LAYER_BUDGET,
            hosts: Vec::new(),
            fx: sprig_fx::Fx::new(),
            effects_time: f64::NAN,
            effect_globals: Vec::new(),
            canvas: Color::WHITE,
            page: (0.0, 0.0),
            cpu_hot: Vec::new(),
            cpu_colors: Vec::new(),
            cpu_colds: Vec::new(),
            cpu_clips: Vec::new(),
            cpu_stops: Vec::new(),
            cpu_xforms: Vec::new(),
            xf_info: Vec::new(),
            xf_deep: Vec::new(),
            records: Vec::new(),
            hot_epoch: None,
            back_hot: Vec::new(),
            back_records: Vec::new(),
            build_scratch: Scratch::default(),
            cpu_globals: Vec::new(),
            changing: Vec::new(),
            prepared_stops: 0,
            uploaded: 0,
            patch_writes: Vec::new(),
            patch_colors: Vec::new(),
            patch_colds: Vec::new(),
            patch_visit: Vec::new(),
            motions: Vec::new(),
            moved: Vec::new(),
            patch_clips: Vec::new(),
            view: None,
            cpu_tracks: Vec::new(),
            track_at: 0,
            track_records: Vec::new(),
            track_stops: Vec::new(),
            track_time: 0.0,
            track_base: 0.0,
            time: 0,
            dead: 0,
            items_built: 0,
            splice_work: SpliceWork::default(),
        }
    }

    /// The bytes `buffer` must have room for.
    pub fn capacity(&self, buffer: Buffer) -> u64 {
        self.capacity[buffer as usize]
    }

    /// Makes room for `len` bytes in `buffer`: at least twice what it had, so growing a little at a time costs
    /// few new buffers, and an eighth more than `len`, not the next power of two, so a first build far past
    /// the starting size doesn't make (and the backend clear) up to twice the memory it fills.
    fn fit(&mut self, buffer: Buffer, len: usize) {
        let needed = (len as u64).max(16);
        let capacity = &mut self.capacity[buffer as usize];
        if needed > *capacity {
            *capacity = (needed + needed / 8).next_multiple_of(256).max(*capacity * 2);
        }
    }

    /// Queues a write of `range` of `src`. An empty one writes nothing.
    fn write(&mut self, src: Src, range: Range<usize>) {
        if !range.is_empty() {
            self.writes.push(Write { src, range });
        }
    }

    /// The buffer writes waiting, in order: a later one may write over an earlier.
    pub fn writes(&self) -> impl Iterator<Item = BufferWrite<'_>> {
        self.writes.iter().map(|w| {
            let r = w.range.clone();
            let (buffer, offset, data): (Buffer, usize, &[u8]) = match w.src {
                Src::Hot => (
                    Buffer::Instances,
                    r.start * size_of::<Hot>(),
                    bytemuck::cast_slice(&self.cpu_hot[r]),
                ),
                Src::Colors => (Buffer::Colors, r.start * 4, bytemuck::cast_slice(&self.cpu_colors[r])),
                Src::Colds => (
                    Buffer::Colds,
                    r.start * size_of::<Cold>(),
                    bytemuck::cast_slice(&self.cpu_colds[r]),
                ),
                Src::Clips => (
                    Buffer::Clips,
                    r.start * size_of::<ClipRecord>(),
                    bytemuck::cast_slice(&self.cpu_clips[r]),
                ),
                Src::Stops => (
                    Buffer::Stops,
                    r.start * size_of::<StopRecord>(),
                    bytemuck::cast_slice(&self.cpu_stops[r]),
                ),
                Src::Xforms => (
                    Buffer::Xforms,
                    r.start * size_of::<XformRecord>(),
                    bytemuck::cast_slice(&self.cpu_xforms[r]),
                ),
                Src::Globals => (Buffer::Globals, r.start, &self.cpu_globals[r]),
                Src::Tracks => (
                    Buffer::Colds,
                    (self.track_at as usize + r.start) * size_of::<Cold>(),
                    bytemuck::cast_slice(&self.track_records[r]),
                ),
                // `head[2]` of the first transition record.
                Src::Time => (
                    Buffer::Colds,
                    self.track_at as usize * size_of::<Cold>() + 8,
                    bytemuck::bytes_of(&self.time),
                ),
                Src::Effects => (
                    Buffer::Effects,
                    r.start * size_of::<sprig_fx::Instance>(),
                    bytemuck::cast_slice(&self.fx.instances()[r]),
                ),
                Src::EffectGlobals => (Buffer::EffectGlobals, r.start, &self.effect_globals[r]),
            };
            BufferWrite {
                buffer,
                offset: offset as u64,
                data,
            }
        })
    }

    /// The masks waiting to be copied into the atlas texture, in order.
    pub fn atlas_writes(&self) -> impl Iterator<Item = AtlasWrite<'_>> {
        self.atlas.pending.iter().map(|p| AtlasWrite {
            x: p.x,
            y: p.y,
            width: p.w,
            height: p.h,
            pixels: &self.atlas.pixels[p.at..p.at + (p.w * p.h) as usize],
        })
    }

    /// The images waiting to be copied into the image atlas texture, in order.
    pub fn image_writes(&self) -> impl Iterator<Item = ImageWrite<'_>> {
        self.atlas.images.pending.iter().map(|p| {
            let (width, height) = p.image.level_size(p.level);
            ImageWrite {
                x: p.x,
                y: p.y,
                width,
                height,
                pixels: p.image.rgba(p.level),
            }
        })
    }

    /// Forgets the writes waiting, once a backend copied them. Their memory is kept for the next.
    pub fn clear_writes(&mut self) {
        self.writes.clear();
        self.atlas.pending.clear();
        self.atlas.pixels.clear();
        self.atlas.images.pending.clear();
    }

    /// The side of the atlas texture, in texels.
    pub fn atlas_size(&self) -> u32 {
        self.atlas.size()
    }

    /// The side of the image atlas texture, in texels.
    pub fn image_atlas_size(&self) -> u32 {
        self.atlas.images.size()
    }

    /// Whether a display list was prepared, so there's something to draw.
    pub fn is_prepared(&self) -> bool {
        self.prepared
    }

    /// The passes to draw, from the last to the first. Pass 0 draws into the root target.
    pub fn passes(&self) -> &[Pass] {
        &self.passes
    }

    /// The sizes of the textures the layer passes draw into: [`Pass::target`] `t` is `targets()[t - 1]`. The
    /// layers at one depth (how many layers enclose them) share one, each in its own rectangle, so a backend
    /// draws all of them in one render pass; one a host draws in has its own. A deeper layer's texture comes
    /// later, so drawing the textures from last to first, then the frame, finishes every layer before what
    /// composites it.
    pub fn targets(&self) -> &[(u32, u32)] {
        &self.targets
    }

    /// Caps the texels a frame's layers may have, [`LAYER_BUDGET`] to begin with. Once the `isolation: isolate`
    /// layers composited so far and the textures masks draw in have this many, a layer opened after that fades
    /// each thing it draws on its own, as an opacity without `isolation` does, where what overlaps shows through.
    /// A layer still open when the cap is reached may go past it by as much as the frame. It takes effect from
    /// the next [`prepare`](RenderCore::prepare).
    pub fn set_layer_budget(&mut self, texels: u64) {
        self.layer_budget = texels;
    }

    /// The color the root target is cleared to (straight alpha).
    pub fn canvas(&self) -> Color {
        self.canvas
    }

    /// The root target's size and the page pixel at its top-left corner, if [`RenderCore::set_view`] set them.
    pub fn view(&self) -> Option<((u32, u32), (f32, f32))> {
        self.view
    }

    /// Where the host draws for [`PassItem::Host`] `host`, in pass `pass`: `None` when none of it shows.
    pub fn host_place(&self, pass: usize, host: usize) -> Option<HostPlace> {
        let slot = &self.hosts[host];
        let (origin, size) = self.pass_frame(pass);
        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
        let [x0, y0, x1, y1] = slot.bounds;
        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
        if sx1 <= sx0 || sy1 <= sy0 {
            return None;
        }
        let r = slot.shape.rect;
        Some(HostPlace {
            node: slot.node,
            target_size: size,
            origin,
            rect: [r.x - origin.0, r.y - origin.1, r.w, r.h],
            radii: slot.shape.radii,
            scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
        })
    }

    /// Makes the draw data of a display list (in device pixels: see [`DisplayList::scaled`]): every buffer is
    /// written whole, and the passes are new. Glyphs not drawn before are rasterized into the atlas from the
    /// outlines `engine` gives: the document's [`TextEngine`](sprig_text::TextEngine), or a
    /// [`Glyphs`](sprig_text::Glyphs) of the renderer's own when it draws on another thread.
    pub fn prepare(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource) {
        self.build(list, engine, true);
        self.make_effects(list.time, true);
    }

    /// [`RenderCore::prepare`] as if no view was set, keeping the view for later: to draw the whole page once.
    pub fn prepare_page(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource) {
        let saved = self.view.take();
        self.build(list, engine, true);
        self.make_effects(list.time, true);
        self.view = saved;
    }

    /// `stable`: whether the paths' masks it makes for the first time are likely to stay (a page's), rather than be
    /// let go of soon (an animation's next frame, for a patch that couldn't be made).
    fn build(&mut self, list: &DisplayList, engine: &mut dyn GlyphSource, stable: bool) {
        self.atlas.stable_paths = stable;
        // Every buffer is written whole: what was waiting is superseded.
        self.writes.clear();
        if self.records.len() != list.cmds.len() {
            self.changing.clear();
        }
        // The records before the last list's are replaced: their room is this one's. The last list's are what
        // glyph runs that only moved are moved from.
        let spare = Spare {
            prev: Prev {
                hot: std::mem::take(&mut self.cpu_hot),
                records: std::mem::take(&mut self.records),
                epoch: self.hot_epoch.take(),
            },
            hot: std::mem::take(&mut self.back_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes: std::mem::take(&mut self.passes),
            hosts: std::mem::take(&mut self.hosts),
            records: std::mem::take(&mut self.back_records),
            scratch: std::mem::take(&mut self.build_scratch),
            layer_budget: self.layer_budget,
        };
        // A full build knows every mask it draws, so it may let the atlas's other pages go when there's no room
        // (see [`Build::evict`]).
        self.atlas.begin();
        self.atlas.may_evict = true;
        self.atlas.images.begin();
        self.atlas.images.may_evict = true;
        let mut built = Build::run(list, &mut self.atlas, engine, &self.changing, spare);
        // Still full at its limit: start it again with only this list's masks (what's left of it may be in pieces
        // too small, or this list may draw what eviction let go of). What doesn't fit even then is left out.
        if built.full && self.atlas.size() >= self.atlas.limit {
            self.atlas.clear();
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        // Below it, full grows it instead, and so do glyphs on more than half its pages, so the masks of the next
        // frames of an animation fit beside these and a patch doesn't have to start over.
        while (built.full || self.atlas.stable_pages() > self.atlas.packer.pages.len() / 2) && self.atlas.grow() {
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        // Images that found no room grow the image atlas; at its limit, it starts again with only this list's
        // images. What doesn't fit even then is left out.
        let mut images_cleared = false;
        while built.images_full {
            if !self.atlas.images.grow() {
                if images_cleared {
                    break;
                }
                self.atlas.images.clear();
                images_cleared = true;
            }
            self.atlas.stable_paths = true;
            self.atlas.may_evict = true;
            self.atlas.images.may_evict = true;
            built = Build::run(list, &mut self.atlas, engine, &self.changing, built.spare());
        }
        self.atlas.may_evict = false;
        self.atlas.images.may_evict = false;
        let Build {
            hot,
            colors,
            colds,
            clips,
            stops,
            xforms,
            xf_info,
            passes,
            records,
            hosts,
            prev,
            full,
            colds_written,
            open,
            masks,
            item_pool,
            faded,
            ..
        } = built;
        (self.back_hot, self.back_records) = (prev.hot, prev.records);
        self.build_scratch = Scratch {
            colds_written,
            open,
            masks,
            items: item_pool,
            faded,
        };
        self.hot_epoch = (!full).then_some(self.atlas.epoch);

        // The transitions' records follow the cold records.
        self.track_at = colds.len() as u32;
        let track_bytes = self.make_track_records(list);
        // The layers' textures, and where each layer is in its own: its composite reads it there.
        let mut passes = passes;
        let mut colds = colds;
        place_passes(
            &mut passes,
            self.atlas.max,
            &mut self.depths,
            &mut self.order,
            &mut self.targets,
        );
        for pass in &passes {
            for item in &pass.items {
                let (instance, content, mask) = match *item {
                    PassItem::Layer(c, i) => (i, c, None),
                    PassItem::Masked(c, m, i) => (i, c, m),
                    PassItem::Host(_) | PassItem::Effect(_) | PassItem::Instances(_) => continue,
                };
                // A canvas's composite keeps its corners' radii there: its texture is its own, at no offset.
                if hot[instance as usize].kind & KIND == HOST {
                    continue;
                }
                let at = |k: usize| passes[k].offset.map(|v| v as f32);
                let ([cx, cy], [mx, my]) = (at(content), mask.map_or([0.0; 2], at));
                colds[hot[instance as usize].more as usize].radii = [cx, cy, mx, my];
            }
        }
        // Per-pass uniforms: the pass's size and origin, and where the transitions are.
        let mut globals = std::mem::take(&mut self.cpu_globals);
        globals.clear();
        globals.resize(passes.len() * GLOBALS_STRIDE as usize, 0);
        for (i, pass) in passes.iter().enumerate() {
            let g = if i == 0 {
                self.root_globals(list)
            } else {
                let ((x, y), (w, h)) = frame_of(pass, &self.targets);
                Globals {
                    size: [w as f32, h as f32],
                    origin: [x, y],
                    tracks: self.track_at,
                    pad: [0; 3],
                }
            };
            let at = i * GLOBALS_STRIDE as usize;
            globals[at..at + size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(&g));
        }
        let sizes = [
            size_of_val(hot.as_slice()),
            size_of_val(colors.as_slice()),
            size_of_val(colds.as_slice()) + track_bytes,
            size_of_val(clips.as_slice()),
            size_of_val(stops.as_slice()),
            size_of_val(xforms.as_slice()),
            globals.len(),
        ];
        for (buffer, len) in Buffer::ALL.into_iter().zip(sizes) {
            self.fit(buffer, len);
        }
        let lens = [
            (Src::Hot, hot.len()),
            (Src::Colors, colors.len()),
            (Src::Colds, colds.len()),
            (Src::Clips, clips.len()),
            (Src::Stops, stops.len()),
            (Src::Xforms, xforms.len()),
            (Src::Globals, globals.len()),
            (Src::Tracks, self.track_records.len()),
        ];
        for (src, len) in lens {
            self.write(src, 0..len);
        }
        self.prepared = true;
        self.uploaded = track_bytes as u64
            + (size_of_val(hot.as_slice())
                + size_of_val(colors.as_slice())
                + size_of_val(colds.as_slice())
                + size_of_val(clips.as_slice())
                + size_of_val(stops.as_slice())
                + size_of_val(xforms.as_slice())
                + globals.len()) as u64;
        self.passes = passes;
        self.hosts = hosts;
        self.canvas = list.canvas;
        self.page = list.size;
        self.prepared_stops = stops.len();
        (self.cpu_hot, self.cpu_colors, self.cpu_colds) = (hot, colors, colds);
        fit(&mut self.cpu_hot);
        fit(&mut self.cpu_colors);
        fit(&mut self.cpu_colds);
        self.cpu_clips = clips;
        self.cpu_stops = stops;
        self.cpu_xforms = xforms;
        self.xf_deep.clear();
        self.xf_deep
            .extend((0..xf_info.len() as u32).filter(|&k| !xf_info[k as usize].relative));
        self.xf_info = xf_info;
        self.records = records;
        self.cpu_globals = globals;
        self.dead = 0;
        self.items_built = self.passes[0].items.len();
        self.find_motions(list);
    }

    /// Finds the transforms `list`'s transitions move, built moving ([`XfInfo::moving`]).
    fn find_motions(&mut self, list: &DisplayList) {
        self.motions.clear();
        for &(cmd, _) in &list.animated {
            let Some(track) = motion_of(list, cmd as usize) else {
                continue;
            };
            let k = self.records[cmd as usize].first;
            if self.xf_info.get(k as usize).is_some_and(|x| x.moving) {
                self.motions.push((k, track as u32));
            }
        }
        self.motions.sort_unstable();
    }

    /// Moves the transforms transitions move to where they are at `seconds`, rewriting the records of those that
    /// moved and the transforms inside them that aren't relative.
    fn move_transforms(&mut self, seconds: f64) {
        self.moved.clear();
        for &(k, track) in &self.motions {
            let Some(m) = self
                .cpu_tracks
                .get(track as usize)
                .and_then(|t| t.transform_at(seconds))
            else {
                continue;
            };
            let info = &mut self.xf_info[k as usize];
            if info.local != m {
                info.local = m;
                self.moved.push(k);
            }
        }
        // Transforms are numbered in order, so those inside one follow it, with parents from it on.
        let mut done = 0;
        for i in 0..self.moved.len() {
            let k = self.moved[i] as usize;
            if k < done {
                continue;
            }
            let (mut from, mut to) = (usize::MAX, 0);
            let mut j = k;
            while j < self.xf_info.len() && (j == k || self.xf_info[j].parent as usize >= k) {
                let info = self.xf_info[j];
                if !info.relative {
                    let xf = compose(&self.xf_info[info.parent as usize].xf, &info.local);
                    self.xf_info[j].xf = xf;
                    let record = XformRecord::of(&xf);
                    if record != self.cpu_xforms[j] {
                        self.cpu_xforms[j] = record;
                        (from, to) = (from.min(j), to.max(j + 1));
                    }
                }
                j += 1;
            }
            done = j;
            if from < to {
                self.write(Src::Xforms, from..to);
                self.uploaded += ((to - from) * size_of::<XformRecord>()) as u64;
            }
        }
    }

    /// Updates the commands in `ranges` (indices into `list.cmds`) after they changed in place, with the list's
    /// length and every other command the same (its page size may differ): the display list
    /// [`RenderCore::prepare`] last uploaded, patched.
    /// Only their instances are rewritten, in the room each command was given (glyph runs get some to spare, and
    /// unused instances draw nothing). A change that can't be patched (one that needs more instances than that,
    /// or draws outside its layer's texture) falls back to [`RenderCore::prepare`]; returns whether it patched.
    pub fn patch(&mut self, list: &DisplayList, ranges: &[Range<usize>], engine: &mut dyn GlyphSource) -> bool {
        let patched = self.try_patch(list, ranges, engine);
        if !patched {
            self.build(list, engine, false);
        }
        self.make_effects(list.time, true);
        patched
    }

    /// Draws `list`, the display list last drawn with `edit` spliced in ([`Damage::Splice`](Splice)): what was
    /// cut stops drawing, only what was added is built (its instances after the others, drawn in its place among
    /// them), and what changed in place is patched. One it can't splice (what's added is in a layer, or splices
    /// left more behind than is drawn) falls back to [`RenderCore::prepare`], which compacts what they left;
    /// returns whether it spliced.
    pub fn splice(&mut self, list: &DisplayList, edit: &Splice, engine: &mut dyn GlyphSource) -> bool {
        let spliced = self
            .try_splice(list, edit, engine)
            .filter(|_| self.try_patch(list, edit.changed(), engine));
        let spliced = match spliced {
            Some(bytes) => {
                self.uploaded += bytes;
                true
            }
            None => {
                self.build(list, engine, true);
                false
            }
        };
        self.make_effects(list.time, true);
        spliced
    }

    /// [`RenderCore::splice`] but for what changed in place: the bytes it wrote, or `None` when it can't. Until
    /// its records are spliced last, the instances it appends draw nothing and the core is as it was, for a
    /// build to move runs from.
    fn try_splice(&mut self, list: &DisplayList, edit: &Splice, engine: &mut dyn GlyphSource) -> Option<u64> {
        let (cut, added) = (edit.cut(), edit.added());
        let count = |r: &[Range<usize>]| r.iter().map(|r| r.len()).sum::<usize>();
        if !self.prepared
            || list.size != self.page
            || self.cpu_tracks != list.tracks
            || list.cmds.len() + count(cut) != self.records.len() + count(added)
            || cut.last().is_some_and(|r| r.end > self.records.len())
            || added.last().is_some_and(|r| r.end > list.cmds.len())
            || self.passes[0].items.len() > 2 * self.items_built + 64
            || self.xf_info.iter().any(|x| x.moving)
        {
            return None;
        }
        // A canvas or effect cut leaves a slot behind: a build drops it.
        if self.hosts.iter().any(|h| cut.iter().any(|r| r.contains(&h.cmd))) {
            return None;
        }
        let gone: usize = cut
            .iter()
            .flat_map(|r| &self.records[r.clone()])
            .map(|r| r.count as usize)
            .sum();
        let dead = self.dead + gone;
        if dead > (self.cpu_hot.len() - self.dead).max(SPLICE_ROOM) {
            return None;
        }
        // Each run added draws in the root pass with what was open where it goes (what was open for the command
        // after it, or after the one before it), and in order: right after the instances of the nearest command
        // before it that drew, or else right before those of the nearest after it, with nothing between that
        // draws apart from the root pass's instances (a layer, mask or canvas).
        let mut work = std::mem::take(&mut self.splice_work);
        work.anchors.clear();
        work.opened.clear();
        let kept = |i: usize| edit.was(i).map(|k| self.records[k]).filter(|rec| rec.pass == 0);
        let walks = |cmd: &Cmd| {
            cmd.draws_only()
                || matches!(
                    cmd,
                    Cmd::PushTransform(_)
                        | Cmd::PopTransform
                        | Cmd::PushClip(_)
                        | Cmd::PopClip
                        | Cmd::PushOpacity { .. }
                        | Cmd::PopOpacity
                )
        };
        let drew = |i: usize| match kept(i) {
            Some(rec) if walks(&list.cmds[i]) => Some((rec.count > 0).then_some(rec)),
            _ => None,
        };
        for r in added {
            if !Cmd::draw_in_groups(&list.cmds[r.clone()]) {
                self.splice_work = work;
                return None;
            }
            let open = match (r.end < list.cmds.len()).then(|| kept(r.end)).flatten() {
                Some(rec) => Some((rec.clip, rec.xform)),
                None => match r.start.checked_sub(1).map(|i| (kept(i), &list.cmds[i])) {
                    None => Some((0, 0)),
                    Some((Some(rec), Cmd::PushTransform(_))) => Some((rec.clip, rec.first)),
                    Some((Some(rec), Cmd::PopTransform)) => Some((rec.clip, self.xf_info[rec.xform as usize].parent)),
                    Some((Some(rec), cmd)) if cmd.draws_only() => Some((rec.clip, rec.xform)),
                    _ => None,
                },
            };
            let back = (r.start.saturating_sub(SPLICE_WALK)..r.start)
                .rev()
                .map(drew)
                .take_while(Option::is_some)
                .find_map(|d| d.flatten())
                .map(|rec| (rec, true));
            let anchor = back.or_else(|| {
                (r.end..list.cmds.len().min(r.end + SPLICE_WALK))
                    .map(drew)
                    .take_while(Option::is_some)
                    .find_map(|d| d.flatten())
                    .map(|rec| (rec, false))
            });
            let (Some(open), Some(anchor)) = (open, anchor) else {
                self.splice_work = work;
                return None;
            };
            work.opened.push(open);
            work.anchors.push(anchor);
        }
        // What's added, built after what's there.
        self.atlas.stable_paths = true;
        let (hot_from, colds_from, stops_from) = (self.cpu_hot.len(), self.cpu_colds.len(), self.cpu_stops.len());
        let (clips_were, xforms_were) = (self.cpu_clips.len(), self.cpu_xforms.len());
        let deep_were = self.xf_deep.len();
        let mut passes = std::mem::take(&mut work.passes);
        passes.truncate(1);
        if passes.is_empty() {
            passes.push(Pass {
                bounds: self.passes[0].bounds,
                items: Vec::new(),
                composited: true,
                target: 0,
                offset: [0; 2],
            });
        }
        passes[0].items.clear();
        let mut open = std::mem::take(&mut work.open);
        open.clear();
        open.push((0, 1.0, [0.0; 4], 0));
        let mut b = Build {
            hot: std::mem::take(&mut self.cpu_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            colds_written: Vec::new(),
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes,
            hosts: Vec::new(),
            open,
            masks: Vec::new(),
            item_pool: Vec::new(),
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records: Vec::new(),
            patch: None,
            roomy: false,
            prev: Prev::default(),
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget: self.layer_budget,
            layer_texels: 0,
            faded: Vec::new(),
        };
        work.records.clear();
        work.items.clear();
        for (k, r) in added.iter().enumerate() {
            (b.clip, b.xform) = work.opened[k];
            for i in r.clone() {
                let cmd = &list.cmds[i];
                (b.index, b.run_whole) = (i, NOT_WHOLE);
                let first = b.hot.len() as u32;
                let (clip, xform) = (b.clip, b.xform);
                b.cmd(cmd, &list.glyphs, &mut self.atlas, engine);
                let track = track_of(list, i);
                if track != 0 {
                    tag(&mut b.hot[first as usize..], track);
                }
                let (key, at) = match cmd {
                    Cmd::Glyphs { origin, .. } => (b.run_key, run_at(*origin)),
                    _ => (0, [0.0; 2]),
                };
                let (first, count) = match cmd {
                    Cmd::PushTransform(_) => (b.xform, 0),
                    _ => (first, b.hot.len() as u32 - first),
                };
                work.records.push(CmdRecord {
                    first,
                    count,
                    clip,
                    pass: 0,
                    xform,
                    key,
                    at,
                    whole: b.run_whole,
                });
            }
            work.items.extend(b.passes[0].items.drain(..).map(|item| (k, item)));
        }
        let failed = b.full || b.images_full || b.clips.len() != clips_were;
        (self.cpu_hot, self.cpu_colors, self.cpu_colds) = (b.hot, b.colors, b.colds);
        (self.cpu_clips, self.cpu_stops, self.cpu_xforms, self.xf_info) = (b.clips, b.stops, b.xforms, b.xf_info);
        (work.passes, work.open) = (b.passes, b.open);
        if failed {
            self.cpu_hot.truncate(hot_from);
            self.cpu_colors.truncate(hot_from);
            self.cpu_colds.truncate(colds_from);
            self.cpu_stops.truncate(stops_from);
            self.cpu_xforms.truncate(xforms_were);
            self.xf_info.truncate(xforms_were);
            self.splice_work = work;
            return None;
        }
        // The transforms added that a patch composes again (see `xf_deep`).
        debug_assert_eq!(self.xf_deep.len(), deep_were);
        self.xf_deep
            .extend((xforms_were as u32..self.xf_info.len() as u32).filter(|&k| !self.xf_info[k as usize].relative));
        // What was cut stops drawing: its instances come out of the items that drew them.
        for i in cut.iter().flat_map(|r| r.clone()) {
            let rec = self.records[i];
            if rec.count > 0 {
                carve(
                    &mut self.passes[rec.pass as usize].items,
                    rec.first..rec.first + rec.count,
                );
            }
        }
        // What was added draws beside its anchor.
        for (k, &(rec, after)) in work.anchors.iter().enumerate() {
            let at = if after { rec.first + rec.count - 1 } else { rec.first };
            let items = &mut self.passes[0].items;
            let Some(i) = items
                .iter()
                .position(|item| matches!(item, PassItem::Instances(r) if r.contains(&at)))
            else {
                self.splice_work = work;
                return None;
            };
            let PassItem::Instances(r) = items[i].clone() else {
                unreachable!("an instance range")
            };
            let split = if after { at + 1 } else { at };
            work.seq.clear();
            let put = |seq: &mut Vec<PassItem>, item: PassItem| match (seq.last_mut(), &item) {
                (Some(PassItem::Instances(a)), PassItem::Instances(b)) if a.end == b.start && !b.is_empty() => {
                    a.end = b.end
                }
                _ if matches!(&item, PassItem::Instances(b) if b.is_empty()) => {}
                _ => seq.push(item),
            };
            put(&mut work.seq, PassItem::Instances(r.start..split));
            for (_, item) in work.items.iter().filter(|(run, _)| *run == k) {
                put(&mut work.seq, item.clone());
            }
            put(&mut work.seq, PassItem::Instances(split..r.end));
            items.splice(i..i + 1, work.seq.drain(..));
        }
        // The records last: from here on, the core draws the list as it is now.
        let mut new = work.records.iter().copied();
        let before = self.records.len();
        edit.apply(&mut self.records, |_| {
            new.next().expect("a record for every command added")
        });
        if self.changing.len() == before {
            edit.apply(&mut self.changing, |_| false);
        } else {
            self.changing.clear();
        }
        for h in &mut self.hosts {
            h.cmd = edit.moved(h.cmd).expect("a slot isn't cut");
        }
        self.dead = dead;
        self.splice_work = work;
        // What was appended is written, or the whole buffer when it grew (it starts empty).
        let mut bytes = 0;
        let colds_len = self.cpu_colds.len();
        let tracks_moved = colds_len as u32 != self.track_at;
        self.track_at = colds_len as u32;
        let track_bytes = size_of_val(self.track_records.as_slice());
        let lens = [
            (
                Buffer::Instances,
                Src::Hot,
                hot_from,
                self.cpu_hot.len(),
                size_of::<Hot>(),
                0,
            ),
            (Buffer::Colors, Src::Colors, hot_from, self.cpu_colors.len(), 4, 0),
            (
                Buffer::Colds,
                Src::Colds,
                colds_from,
                colds_len,
                size_of::<Cold>(),
                track_bytes,
            ),
            (
                Buffer::Stops,
                Src::Stops,
                stops_from,
                self.cpu_stops.len(),
                size_of::<StopRecord>(),
                0,
            ),
            (
                Buffer::Xforms,
                Src::Xforms,
                xforms_were,
                self.cpu_xforms.len(),
                size_of::<XformRecord>(),
                0,
            ),
        ];
        for (buffer, src, from, len, size, more) in lens {
            if from == len {
                continue;
            }
            let was = self.capacity(buffer);
            self.fit(buffer, len * size + more);
            let from = if self.capacity(buffer) > was || matches!(src, Src::Stops) {
                0
            } else {
                from
            };
            self.write(src, from..len);
            bytes += ((len - from) * size) as u64;
        }
        // The transitions' records follow the cold records, and every pass says where.
        if tracks_moved {
            for i in 0..self.passes.len() {
                let at = i * GLOBALS_STRIDE as usize;
                let mut g: Globals = bytemuck::pod_read_unaligned(&self.cpu_globals[at..at + size_of::<Globals>()]);
                g.tracks = self.track_at;
                self.cpu_globals[at..at + size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(&g));
            }
            self.write(Src::Globals, 0..self.cpu_globals.len());
            bytes += self.cpu_globals.len() as u64;
            if !self.track_records.is_empty() {
                self.write(Src::Tracks, 0..self.track_records.len());
                self.write(Src::Time, 0..4);
                bytes += track_bytes as u64;
            }
        }
        Some(bytes)
    }

    fn try_patch(&mut self, list: &DisplayList, ranges: &[Range<usize>], engine: &mut dyn GlyphSource) -> bool {
        if !self.prepared || self.records.len() != list.cmds.len() {
            return false;
        }
        // What a patch draws for the first time is mostly an animation's next frame.
        self.atlas.stable_paths = false;
        // Other transitions are written over the old, after the cold records: more than the buffer has room for
        // are uploaded with them.
        let retrack = self.cpu_tracks != list.tracks;
        let room = self.capacity(Buffer::Colds) / size_of::<Cold>() as u64;
        if retrack && u64::from(self.track_at) + 1 + list.tracks.len() as u64 > room {
            return false;
        }
        let mut colds_written = std::mem::take(&mut self.patch_colds);
        colds_written.clear();
        let mut b = Build {
            hot: std::mem::take(&mut self.cpu_hot),
            colors: std::mem::take(&mut self.cpu_colors),
            colds: std::mem::take(&mut self.cpu_colds),
            colds_written,
            clips: std::mem::take(&mut self.cpu_clips),
            stops: std::mem::take(&mut self.cpu_stops),
            xforms: std::mem::take(&mut self.cpu_xforms),
            xf_info: std::mem::take(&mut self.xf_info),
            passes: Vec::new(),
            hosts: Vec::new(),
            open: Vec::new(),
            masks: Vec::new(),
            item_pool: Vec::new(),
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records: Vec::new(),
            patch: Some(Patch::default()),
            roomy: false,
            prev: Prev::default(),
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget: self.layer_budget,
            layer_texels: 0,
            faded: Vec::new(),
        };
        let mut writes = std::mem::take(&mut self.patch_writes);
        writes.clear();
        let mut recolors = std::mem::take(&mut self.patch_colors);
        recolors.clear();
        // A mask clip that changed is rewritten in place, and everything inside it is built again, so what its
        // new bounds show or hide is culled again.
        let mut visit = std::mem::take(&mut self.patch_visit);
        visit.clear();
        let mut clip_writes = std::mem::take(&mut self.patch_clips);
        clip_writes.clear();
        for r in ranges {
            let mut end = r.end;
            for i in r.clone() {
                if let Some(Cmd::PushClipPath(_)) = list.cmds.get(i) {
                    end = end.max(clip_end(&list.cmds, i).map_or(usize::MAX, |e| e + 1));
                }
            }
            match visit.last_mut() {
                Some(last) if last.end >= r.start => last.end = last.end.max(end),
                _ => visit.push(r.start..end),
            }
        }
        // The `PopClip` that closes the mask clip being patched.
        let mut closes = None;
        // The first transform record a changed transform altered, and the first that isn't relative: it and every
        // one after it that isn't are composed again. One that's relative has its record written here.
        let (mut xforms_from, mut deep_from) = (usize::MAX, usize::MAX);
        let (mut written_from, mut written_to) = (usize::MAX, 0);
        let mut ok = true;
        for i in visit.iter().flat_map(|r| r.clone()) {
            let (Some(cmd), Some(&rec)) = (list.cmds.get(i), self.records.get(i)) else {
                ok = false;
                break;
            };
            match cmd {
                Cmd::PushClipPath(c) if closes.is_none() => {
                    let Some(end) = clip_end(&list.cmds, i) else {
                        ok = false;
                        break;
                    };
                    // Only drawing inside: a clip, layer, transform or canvas there was built against the old one.
                    let opens = list.cmds[i + 1..end].iter().any(|c| {
                        matches!(
                            c,
                            Cmd::PushClip(_)
                                | Cmd::PushClipPath(_)
                                | Cmd::PushLayer { .. }
                                | Cmd::PushOpacity { .. }
                                | Cmd::PushMask { .. }
                                | Cmd::PushTransform(_)
                                | Cmd::Host { .. }
                                | Cmd::Effect { .. }
                        )
                    });
                    if opens {
                        ok = false;
                        break;
                    }
                    closes = Some(end);
                    // The clip's record is the one what's inside it was drawn in.
                    if end == i + 1 {
                        continue;
                    }
                    let index = self.records[i + 1].clip as usize;
                    b.clip = rec.clip;
                    b.xform = rec.xform;
                    let record = b.mask_clip(c, &mut self.atlas);
                    if b.full || index >= b.clips.len() {
                        ok = false;
                        break;
                    }
                    b.clips[index] = record;
                    clip_writes.push(index);
                    continue;
                }
                Cmd::PopClip if closes == Some(i) => {
                    closes = None;
                    continue;
                }
                Cmd::PushLayer { opacity } if rec.count == 1 || rec.first == NO_COMPOSITE => {
                    // The composite's opacity is in its cold record, and the transition of it in its kind.
                    if rec.count == 1 {
                        let at = rec.first as usize;
                        let more = b.hot[at].more;
                        b.colds[more as usize].param = *opacity;
                        b.colds_written.push(more..more + 1);
                        if tag(&mut b.hot[at..at + 1], track_of(list, i)) {
                            writes.push(rec.first..rec.first + 1);
                        }
                    }
                    continue;
                }
                // A layer built as a fade past the budget has its fade's record, as a `PushOpacity` does.
                Cmd::PushOpacity { opacity } | Cmd::PushLayer { opacity }
                    if matches!(cmd, Cmd::PushOpacity { .. }) || (rec.count == 0 && rec.first != NO_COMPOSITE) =>
                {
                    // Everything inside refers to its record: rewriting that fades it all.
                    let k = rec.first as usize;
                    match b.clips.get_mut(k) {
                        Some(c) if c.flags & FADES != 0 => {
                            c.rect[0] = *opacity;
                            c.flags = FADES | track_of(list, i) << 16;
                            clip_writes.push(k);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                // The end of a fade holds nothing.
                Cmd::PopOpacity => continue,
                Cmd::PushTransform(t) => {
                    // Everything inside refers to its record: rewriting that moves it all. One that's relative
                    // stays so only while it only moves. One a transition moves is its value now, and one that
                    // starts or stops moving is built again.
                    let k = rec.first as usize;
                    let motion = motion_of(list, i);
                    let t = &match motion {
                        Some(m) => list.tracks[m].transform_at(list.time).unwrap_or(*t),
                        None => *t,
                    };
                    match b.xf_info.get_mut(k) {
                        Some(info) if info.moving != motion.is_some() => {
                            ok = false;
                            break;
                        }
                        // One the same (a range joined across it) changes nothing.
                        Some(info) if info.local == *t => {}
                        Some(info) if info.simple && k > 0 && (!info.relative || vector::is_translation(t)) => {
                            info.local = *t;
                            xforms_from = xforms_from.min(k);
                            if info.relative {
                                b.xforms[k] = XformRecord::at(&b.xf_info, k);
                                (written_from, written_to) = (written_from.min(k), written_to.max(k + 1));
                            } else {
                                deep_from = deep_from.min(k);
                            }
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                // The end of a transform holds nothing: one in a range is the end of a group the range was joined
                // across.
                Cmd::PopTransform => continue,
                Cmd::PushClip(_)
                | Cmd::PushClipPath(_)
                | Cmd::PopClip
                | Cmd::PopLayer
                | Cmd::PushMask { .. }
                | Cmd::MaskContent
                | Cmd::PopMask => {
                    ok = false;
                    break;
                }
                Cmd::Host { node, shape } => {
                    // A canvas drawn straight into its pass moves with no upload. One with a texture of its
                    // own, or one coming into or out of view, needs a new texture or pass.
                    let shape = &host_shape(&xf_at(&b.xf_info, rec.xform as usize), shape);
                    let page = self.passes[rec.pass as usize].bounds;
                    let bounds = host_bounds(shape, b.clips[rec.clip as usize].bounds, page);
                    let Some(h) = self.hosts.iter_mut().find(|h| h.cmd == i) else {
                        ok = false;
                        break;
                    };
                    if h.shape == *shape && h.node == *node {
                        continue;
                    }
                    match bounds {
                        Some(b) if !h.masked && shape.is_rect() && h.node == *node => {
                            h.shape = *shape;
                            h.bounds = b;
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                Cmd::Effect {
                    node,
                    shape,
                    scale,
                    call,
                } => {
                    // An effect that moved, or whose inputs changed (set live, or a transition of them starting or
                    // ending), draws where it is now with what it has now: its shapes are made again each frame. One
                    // drawn another way, or coming into or out of view, is in another pass's items.
                    let shape = host_shape(&xf_at(&b.xf_info, rec.xform as usize), shape);
                    let page = self.passes[rec.pass as usize].bounds;
                    let bounds = host_bounds(
                        &shape.outset(call.reach * scale),
                        b.clips[rec.clip as usize].bounds,
                        page,
                    );
                    let Some(h) = self.hosts.iter_mut().find(|h| h.cmd == i) else {
                        ok = false;
                        break;
                    };
                    match (&mut h.effect, bounds) {
                        (Some(e), Some(bounds)) if h.node == *node && e.scale == *scale => {
                            e.call = call.clone();
                            (h.shape, h.bounds) = (shape, bounds);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                _ => {}
            }
            // A glyph run that only changed color (a theme, a hover) keeps its instances and takes the new color.
            // Inside a mask clip that changed, it's culled against the clip's new bounds again.
            let mut key = 0;
            let mut at = [0.0; 2];
            let stale = rec.key == STALE_KEY;
            if let Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs,
            } = cmd
            {
                at = run_at(*origin);
                key = if stale {
                    STALE_KEY
                } else {
                    glyph_key(*font, *size, [*skew, *blur], list.run(*glyphs))
                };
                if !stale && key == rec.key && at == rec.at && closes.is_none() {
                    let color = pack(*color);
                    let range = rec.first as usize..(rec.first + rec.count) as usize;
                    // It may start or stop following a transition too (see `tag`).
                    let track = track_of(list, i) << 16;
                    let (mut recolored, mut retagged) = (false, false);
                    for (h, c) in b.hot[range.clone()].iter_mut().zip(&mut b.colors[range]) {
                        let kind = (h.kind & KIND) | track;
                        retagged |= kind != h.kind;
                        h.kind = kind;
                        if kind & KIND == BARE_GLYPH && *c != color {
                            *c = color;
                            recolored = true;
                        }
                    }
                    if retagged {
                        writes.push(rec.first..rec.first + rec.count);
                    }
                    if recolored {
                        recolors.push(rec.first..rec.first + rec.count);
                    }
                    continue;
                }
            }
            b.clip = rec.clip;
            b.xform = rec.xform;
            let end = (rec.first + rec.count) as usize;
            b.patch = Some(Patch {
                at: rec.first as usize,
                end,
                within: (rec.pass > 0).then(|| self.passes[rec.pass as usize].bounds.map(|v| v as f32)),
                fits: true,
                // A glyph run with other glyphs draws other instances: they're written without comparing each.
                changed: matches!(cmd, Cmd::Glyphs { .. }) && (stale || key != rec.key || at != rec.at),
                recolored: false,
                run_at: at,
            });
            if self.changing.len() < list.cmds.len() {
                self.changing.resize(list.cmds.len(), false);
            }
            self.changing[i] = true;
            b.cmd(cmd, &list.glyphs, &mut self.atlas, engine);
            let patch = b.patch.expect("patching");
            // Fewer instances than it has room for is fine (the rest draw nothing); more isn't.
            if b.full || b.images_full || !patch.fits {
                ok = false;
                break;
            }
            // The room it no longer fills draws nothing. It's written with the rest: runs side by side (a table of
            // numbers) then make one copy, which costs less than a copy each without their room.
            let blank = Hot::default();
            let mut changed = patch.changed;
            // What it drew follows its transition, if it has one (built afresh, it follows none; what it had on
            // the GPU, compared with that, did or didn't).
            let track = track_of(list, i);
            if track != 0 {
                changed |= tag(&mut b.hot[rec.first as usize..patch.at], track);
            }
            if changed {
                b.hot[patch.at..end].fill(blank);
            } else {
                for h in &mut b.hot[patch.at..end] {
                    changed |= !hot_words(h).iter().all(|&w| w == 0);
                    *h = blank;
                }
            }
            // What draws the same is left as it is on the GPU, and colors that are the same likewise: text that
            // changes in one color has only its instances written.
            if rec.count > 0 && changed {
                writes.push(rec.first..rec.first + rec.count);
            }
            if rec.count > 0 && patch.recolored {
                recolors.push(rec.first..rec.first + rec.count);
            }
            // A run given other glyphs is likely given others again (see [`STALE_KEY`]).
            if matches!(cmd, Cmd::Glyphs { .. }) && key != rec.key {
                key = STALE_KEY;
            }
            let r = &mut self.records[i];
            (r.key, r.at, r.whole) = (key, at, NOT_WHOLE);
        }
        self.cpu_hot = b.hot;
        self.cpu_colors = b.colors;
        self.cpu_colds = b.colds;
        let mut colds_written = b.colds_written;
        self.cpu_clips = b.clips;
        self.cpu_stops = b.stops;
        self.cpu_xforms = b.xforms;
        self.xf_info = b.xf_info;
        self.patch_visit = visit;
        if ok {
            for &k in &clip_writes {
                self.write(Src::Clips, k..k + 1);
            }
        }
        let clips_written = clip_writes.len() * size_of::<ClipRecord>();
        self.patch_clips = clip_writes;
        // The transform records that changed, from the first to the last: those inside a scroll container that
        // only move from it (its rows) stay as they are when it scrolls, and aren't visited.
        if ok && xforms_from < self.xf_info.len() {
            let deep = self.xf_deep.partition_point(|&k| (k as usize) < deep_from);
            for &k in &self.xf_deep[deep..] {
                let k = k as usize;
                let info = self.xf_info[k];
                self.xf_info[k].xf = compose(&self.xf_info[info.parent as usize].xf, &info.local);
                let record = XformRecord::at(&self.xf_info, k);
                if record != self.cpu_xforms[k] {
                    self.cpu_xforms[k] = record;
                    (written_from, written_to) = (written_from.min(k), written_to.max(k + 1));
                }
            }
            // A canvas drawn straight into its pass moves with the transforms around it, as one that moved itself
            // does.
            for h in &mut self.hosts {
                let (shape, reach) = match (self.records.get(h.cmd), list.cmds.get(h.cmd)) {
                    (Some(_), Some(Cmd::Host { shape, .. })) => (shape, 0.0),
                    (Some(_), Some(Cmd::Effect { shape, scale, call, .. })) => (shape, call.reach * scale),
                    _ => {
                        ok = false;
                        break;
                    }
                };
                let rec = self.records[h.cmd];
                if (rec.xform as usize) < xforms_from {
                    continue;
                }
                let shape = host_shape(&xf_at(&self.xf_info, rec.xform as usize), shape);
                if shape == h.shape {
                    continue;
                }
                let page = self.passes[rec.pass as usize].bounds;
                match host_bounds(&shape.outset(reach), self.cpu_clips[rec.clip as usize].bounds, page) {
                    Some(bounds) if !h.masked && (h.effect.is_some() || shape.is_rect()) => {
                        h.shape = shape;
                        h.bounds = bounds;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        // Each patched gradient appends its stops; past a bound, a full upload compacts them.
        if !ok || self.cpu_stops.len() > 2 * self.prepared_stops + 256 {
            self.patch_writes = writes;
            self.patch_colors = recolors;
            self.patch_colds = colds_written;
            return false;
        }
        // The records kept here are what the GPU has: writing a few unchanged ones between two runs of changed
        // ones costs less than another copy (a resize moves a little of everything).
        merge_ranges(&mut writes, HOT_GAP);
        merge_ranges(&mut recolors, COLOR_GAP);
        merge_ranges(&mut colds_written, COLD_GAP);
        self.uploaded = clips_written as u64;
        for r in &writes {
            self.write(Src::Hot, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<Hot>() as u64;
        }
        for r in &recolors {
            self.write(Src::Colors, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<u32>() as u64;
        }
        for r in &colds_written {
            self.write(Src::Colds, r.start as usize..r.end as usize);
            self.uploaded += u64::from(r.end - r.start) * size_of::<Cold>() as u64;
        }
        self.patch_colors = recolors;
        self.patch_writes = writes;
        self.patch_colds = colds_written;
        if self.cpu_stops.len() > self.prepared_stops {
            self.uploaded += size_of_val(self.cpu_stops.as_slice()) as u64;
        }
        if written_from < written_to {
            self.write(Src::Xforms, written_from..written_to);
            self.uploaded += ((written_to - written_from) * size_of::<XformRecord>()) as u64;
        }
        if self.cpu_stops.len() > self.prepared_stops {
            // Written whole, so a bigger buffer can start empty.
            self.fit(Buffer::Stops, size_of_val(self.cpu_stops.as_slice()));
            self.write(Src::Stops, 0..self.cpu_stops.len());
        }
        self.find_motions(list);
        if retrack {
            let bytes = self.make_track_records(list);
            self.write(Src::Tracks, 0..self.track_records.len());
            self.uploaded += bytes as u64;
        } else {
            self.advance(list.time);
        }
        self.canvas = list.canvas;
        // A page that grew or shrank: the root pass covers it, and is its size when no view was set.
        if list.size != self.page {
            self.page = list.size;
            self.passes[0].bounds = [0, 0, list.size.0.ceil() as i32, list.size.1.ceil() as i32];
            // A canvas drawn straight into the root target stays inside the page.
            let page = self.passes[0].bounds;
            for h in self.hosts.iter_mut().filter(|h| h.pass == 0) {
                h.bounds = intersect_px(h.bounds, page);
            }
            if self.view.is_none() {
                let g = self.root_globals(list);
                self.write_root_globals(&g);
                self.uploaded += size_of::<Globals>() as u64;
            }
        }
        true
    }

    /// Makes the records of `list`'s transitions, counting from its time, and returns their size in bytes: none
    /// without transitions, which nothing then reads.
    fn make_track_records(&mut self, list: &DisplayList) -> usize {
        self.cpu_tracks.clone_from(&list.tracks);
        self.track_base = list.time;
        self.track_time = list.time;
        self.track_records.clear();
        if list.tracks.is_empty() {
            return 0;
        }
        let base = list.time;
        self.track_records.push(TrackRecord::default());
        // An animation's stops follow every track's record.
        let first = 1 + list.tracks.len() as u32;
        let mut stops = std::mem::take(&mut self.track_stops);
        stops.clear();
        self.track_records
            .extend(list.tracks.iter().map(|t| TrackRecord::of(t, base, first, &mut stops)));
        self.track_records.extend_from_slice(&stops);
        self.track_stops = stops;
        size_of_val(self.track_records.as_slice())
    }

    /// Sets the time transitions are drawn at, in seconds on the document's clock ([`DisplayList::time`]): a
    /// write of four bytes, and for a transform that moves, its record and those inside it that aren't relative
    /// (the shader evaluates colors and opacities; transforms are worked out here, once each). A host calls it
    /// each frame a transition runs, when the display list didn't change (prepare and patch take the time from
    /// the list).
    pub fn set_time(&mut self, seconds: f64) {
        self.uploaded = 0;
        self.advance(seconds);
        self.make_effects(seconds, false);
    }

    /// Makes the effects' shapes for `seconds` and queues their write, unless they're made for it already and
    /// not `forced` (by a new build or patch, which may have moved them).
    fn make_effects(&mut self, seconds: f64, forced: bool) {
        if !forced && seconds == self.effects_time {
            return;
        }
        self.effects_time = seconds;
        let had = self.fx.len();
        self.fx.clear();
        for h in &mut self.hosts {
            let Some(e) = &mut h.effect else {
                continue;
            };
            let from = self.fx.len();
            // Its border box in its own units, as the CPU renderer gives it.
            let s = if e.scale > 0.0 { e.scale } else { 1.0 };
            let mut r = h.shape.rect;
            (r.x, r.y, r.w, r.h) = (r.x / s, r.y / s, r.w / s, r.h / s);
            let shape = RRect::new(r, h.shape.radii.map(|v| v / s));
            e.call.paint(&mut self.fx, shape, seconds);
            let alpha = self
                .records
                .get(h.cmd)
                .map_or(1.0, |rec| static_fade(&self.cpu_clips, rec.clip));
            self.fx.fade(from, alpha);
            e.instances = from as u32..self.fx.len() as u32;
        }
        if forced {
            self.write_effect_globals();
        }
        if self.fx.is_empty() && had == 0 {
            return;
        }
        // Room for twice as many, as an effect's frames draw more shapes or fewer.
        let bytes = size_of_val(self.fx.instances());
        self.fit(Buffer::Effects, 2 * bytes);
        self.write(Src::Effects, 0..self.fx.len());
        self.uploaded += bytes as u64;
    }

    /// Writes the uniforms of each effect's draw: its pass's target size and origin, and its scale.
    fn write_effect_globals(&mut self) {
        if !self.hosts.iter().any(|h| h.effect.is_some()) {
            return;
        }
        let stride = GLOBALS_STRIDE as usize;
        let len = self.hosts.len() * stride;
        self.effect_globals.clear();
        self.effect_globals.resize(len, 0);
        for (k, h) in self.hosts.iter().enumerate() {
            let Some(e) = &h.effect else {
                continue;
            };
            let (origin, size) = self.pass_frame(h.pass);
            let s = if e.scale > 0.0 { e.scale } else { 1.0 };
            let g = [size.0 as f32, size.1 as f32, -origin.0, -origin.1, s, 0.0, 0.0, 0.0];
            self.effect_globals[k * stride..k * stride + 32].copy_from_slice(bytemuck::bytes_of(&g));
        }
        self.fit(Buffer::EffectGlobals, len);
        self.write(Src::EffectGlobals, 0..len);
        self.uploaded += len as u64;
    }

    /// Where effect `slot` draws ([`PassItem::Effect`]) in pass `pass`: `None` when none of it shows.
    pub fn effect_place(&self, pass: usize, slot: usize) -> Option<EffectPlace> {
        let h = &self.hosts[slot];
        let e = h.effect.as_ref()?;
        if e.instances.is_empty() {
            return None;
        }
        let (origin, size) = self.pass_frame(pass);
        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
        let [x0, y0, x1, y1] = h.bounds;
        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
        if sx1 <= sx0 || sy1 <= sy0 {
            return None;
        }
        Some(EffectPlace {
            instances: e.instances.clone(),
            globals: slot as u64 * GLOBALS_STRIDE,
            scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
        })
    }

    /// [`RenderCore::set_time`], adding what it writes to [`RenderCore::uploaded`].
    fn advance(&mut self, seconds: f64) {
        if seconds == self.track_time || self.cpu_tracks.is_empty() {
            self.track_time = seconds;
            return;
        }
        self.track_time = seconds;
        if !self.motions.is_empty() {
            self.move_transforms(seconds);
        }
        self.time = ((seconds - self.track_base) as f32).to_bits();
        self.uploaded += size_of::<u32>() as u64;
        if !matches!(self.writes.last(), Some(w) if matches!(w.src, Src::Time)) {
            self.writes.push(Write {
                src: Src::Time,
                range: 0..1,
            });
        }
    }

    /// Forgets the glyphs and paths the atlas holds, for a display list whose fonts aren't the last one's: a new
    /// document's text engine numbers its fonts afresh, in the order its page loads them, so a font number may
    /// name another font now. Until
    /// the next [`RenderCore::prepare`] there's nothing to draw, and a patch prepares instead.
    pub fn forget_glyphs(&mut self) {
        self.atlas.clear();
        self.prepared = false;
    }

    /// Caps the bytes the atlas of glyph and path masks may take (one a texel; [`ATLAS_BUDGET`] to begin with): its
    /// texture is the biggest square of whole [`ATLAS_PAGE`] pages that fits, at most the backend's largest. It
    /// grows to that as a page needs, and once there, a build that runs out of room lets go of the pages that
    /// nothing it draws uses, least recently used first, and goes on: only the masks those held are rasterized again,
    /// when something draws them later. An atlas bigger than the new cap starts again, empty, at it: until the
    /// next [`RenderCore::prepare`] there's nothing to draw, and a patch prepares instead.
    pub fn set_atlas_budget(&mut self, bytes: u64) {
        let limit = atlas_side(bytes, self.atlas.max);
        self.atlas.limit = limit;
        if self.atlas.size() > limit {
            self.atlas.resize(limit);
            self.prepared = false;
        }
    }

    /// How full the atlas is, and what it has let go of.
    pub fn atlas_stats(&self) -> AtlasStats {
        self.atlas.stats()
    }

    /// Caps the bytes the image atlas may take, [`IMAGE_ATLAS_BUDGET`] to begin with, at four a texel: its texture
    /// is the biggest square of whole [`ATLAS_PAGE`] pages that fits, at most the backend's largest. It grows to
    /// that as a page needs, and once there, a build that runs out of room lets go of the pages of images nothing
    /// it draws uses, least recently used first; an image bigger than the texture draws from a smaller mip level.
    /// An atlas bigger than the new cap starts again, empty, at it, and the next draw prepares first.
    pub fn set_image_atlas_budget(&mut self, bytes: u64) {
        let limit = atlas_side(bytes / 4, self.atlas.max);
        let images = &mut self.atlas.images;
        images.limit = limit;
        if images.size() > limit {
            images.resize(limit);
            self.prepared = false;
        }
    }

    /// How full the image atlas is, and what it has let go of ([`AtlasStats::masks`] counts image levels).
    pub fn image_atlas_stats(&self) -> AtlasStats {
        self.atlas.images.stats()
    }

    /// Bytes the last [`RenderCore::prepare`], [`RenderCore::patch`] or [`RenderCore::set_time`] wrote to buffers
    /// (not counting glyphs added to the atlas).
    pub fn uploaded(&self) -> u64 {
        self.uploaded
    }

    /// Sets the size of the root target and the page pixel at its top-left corner. It's one small write:
    /// scrolling and resizing the target don't need a new [`RenderCore::prepare`].
    pub fn set_view(&mut self, size: (u32, u32), origin: (f32, f32)) {
        self.view = Some((size, origin));
        if self.prepared {
            let g = Globals {
                size: [size.0.max(1) as f32, size.1.max(1) as f32],
                origin: [origin.0, origin.1],
                tracks: self.track_at,
                pad: [0; 3],
            };
            self.write_root_globals(&g);
            self.write_effect_globals();
        }
    }

    /// Writes the root pass's uniforms.
    fn write_root_globals(&mut self, g: &Globals) {
        self.cpu_globals[..size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(g));
        self.write(Src::Globals, 0..size_of::<Globals>());
    }

    fn root_globals(&self, list: &DisplayList) -> Globals {
        match self.view {
            Some((size, origin)) => Globals {
                size: [size.0.max(1) as f32, size.1.max(1) as f32],
                origin: [origin.0, origin.1],
                tracks: self.track_at,
                pad: [0; 3],
            },
            None => Globals {
                size: [list.size.0.ceil().max(1.0), list.size.1.ceil().max(1.0)],
                origin: [0.0, 0.0],
                tracks: self.track_at,
                pad: [0; 3],
            },
        }
    }

    /// The page pixel at the top-left corner of pass `i`'s target, and the target's size: the view for the root
    /// pass, if one was set.
    pub fn pass_frame(&self, i: usize) -> ((f32, f32), (u32, u32)) {
        let [_, _, x1, y1] = self.passes[i].bounds;
        if i > 0 {
            return frame_of(&self.passes[i], &self.targets);
        }
        match self.view {
            Some((size, origin)) => (origin, (size.0.max(1), size.1.max(1))),
            None => ((0.0, 0.0), (x1.max(1) as u32, y1.max(1) as u32)),
        }
    }
}

/// Turns a display list into instances, clips, stops and passes.
struct Build {
    /// The instances, in parts (see [`Instance`]); cold record 0 is all zeros.
    hot: Vec<Hot>,
    colors: Vec<u32>,
    colds: Vec<Cold>,
    /// When patching: the cold records rewritten.
    colds_written: Vec<Range<u32>>,
    clips: Vec<ClipRecord>,
    stops: Vec<StopRecord>,
    /// Transform records, the identity first, and what each came from.
    xforms: Vec<XformRecord>,
    xf_info: Vec<XfInfo>,
    passes: Vec<Pass>,
    hosts: Vec<HostSlot>,
    /// The open passes, innermost last, with each one's opacity, the union of what it drew, and the command
    /// that opened it.
    open: Vec<(usize, f32, Bounds, usize)>,
    /// The masks open, innermost last.
    masks: Vec<MaskOpen>,
    /// Emptied item lists for the passes it opens.
    item_pool: Vec<Vec<PassItem>>,
    clip: u32,
    /// The transform open.
    xform: u32,
    full: bool,
    /// Whether an image found no room in the image atlas (see [`ImageAtlas`]).
    images_full: bool,
    /// Parallel to the display list's commands.
    records: Vec<CmdRecord>,
    /// When patching: where the command's instances go, and nothing else is recorded.
    patch: Option<Patch>,
    /// Whether the command being built has changed before (see `RenderCore::changing`).
    roomy: bool,
    /// What was uploaded before, for glyph runs that only moved, and how far its records are from this list's:
    /// commands taken out of a list or put into it (a scroll container's rows, sliding) move those after.
    prev: Prev,
    prev_shift: isize,
    /// The command being built, and when it's a glyph run built afresh, its key and whether it was placed whole
    /// (see [`CmdRecord`]).
    index: usize,
    run_key: u64,
    run_whole: u32,
    /// Whether the command being built is a transform a transition moves (see [`XfInfo::moving`]), and whether
    /// one was built yet (until then, nothing is inside one).
    moving: bool,
    any_moving: bool,
    /// The texels the layers may have, those the layers and masks closed so far have, and whether each open
    /// `PushLayer` was built as a fade for want of them (see [`RenderCore::set_layer_budget`]).
    layer_budget: u64,
    layer_texels: u64,
    faded: Vec<bool>,
}

/// The instances and records last uploaded, and the atlas epoch their glyphs are from, if all are: a full build
/// moves a glyph run's instances from there when the run only moved by whole pixels.
#[derive(Default)]
struct Prev {
    hot: Vec<Hot>,
    records: Vec<CmdRecord>,
    epoch: Option<u32>,
}

/// Empties `v` with room for `want` items. When it has to grow, it grows by an eighth more than that, which
/// [`fit`] keeps: a list that grows a little each frame (a feed's) grows its room now and then, not every frame
/// (by doubling it, which `fit` would give back).
fn room<T>(v: &mut Vec<T>, want: usize) {
    v.clear();
    if v.capacity() < want {
        v.reserve_exact(want + want / 8);
    }
}

/// A build's vectors, emptied, for the next build to fill without growing them again, and what it can reuse.
#[derive(Default)]
struct Spare {
    prev: Prev,
    hot: Vec<Hot>,
    colors: Vec<u32>,
    colds: Vec<Cold>,
    clips: Vec<ClipRecord>,
    stops: Vec<StopRecord>,
    xforms: Vec<XformRecord>,
    xf_info: Vec<XfInfo>,
    passes: Vec<Pass>,
    hosts: Vec<HostSlot>,
    records: Vec<CmdRecord>,
    scratch: Scratch,
    layer_budget: u64,
}

/// A build's working lists: the cold records a patch wrote, the open passes, and the open masks.
#[derive(Default)]
struct Scratch {
    colds_written: Vec<Range<u32>>,
    open: Vec<(usize, f32, Bounds, usize)>,
    masks: Vec<MaskOpen>,
    /// The item lists of the passes before, emptied.
    items: Vec<Vec<PassItem>>,
    /// Whether each open `PushLayer` was built as a fade, innermost last.
    faded: Vec<bool>,
}

/// The instances a patched command is drawn into, in place: `at` up to `end`, which it doesn't `fit` when it
/// draws more, or (in a pass with a texture of its own) outside `within`, that texture's bounds. Whether one of
/// them `changed` from what it was, and whether one's color did (`recolored`): each is written only if it did.
#[derive(Clone, Copy, Default)]
struct Patch {
    at: usize,
    end: usize,
    within: Option<[f32; 4]>,
    fits: bool,
    changed: bool,
    recolored: bool,
    /// A glyph run's origin, rounded (see [`run_at`]).
    run_at: [f32; 2],
}

/// Whether two records are the same, word for word.
fn same_words<const N: usize>(a: &[u32; N], b: &[u32; N]) -> bool {
    let mut diff = 0;
    for k in 0..N {
        diff |= a[k] ^ b[k];
    }
    diff == 0
}

/// How many unchanged colors a patch writes rather than start another copy.
const COLOR_GAP: u32 = 64;
/// As [`COLOR_GAP`], for instances: 2 KiB.
const HOT_GAP: u32 = 64;
/// As [`COLOR_GAP`], for cold records: 2 KiB.
const COLD_GAP: u32 = 32;

/// Takes instances `cut` out of the ranges `items` draws.
fn carve(items: &mut Vec<PassItem>, cut: Range<u32>) {
    let mut k = 0;
    while k < items.len() {
        let PassItem::Instances(r) = items[k].clone() else {
            k += 1;
            continue;
        };
        if r.start >= cut.end || cut.start >= r.end {
            k += 1;
            continue;
        }
        let (left, right) = (r.start..cut.start.max(r.start), cut.end.min(r.end)..r.end);
        match (left.is_empty(), right.is_empty()) {
            (true, true) => {
                items.remove(k);
            }
            (false, true) => {
                items[k] = PassItem::Instances(left);
                k += 1;
            }
            (true, false) => {
                items[k] = PassItem::Instances(right);
                k += 1;
            }
            (false, false) => {
                items[k] = PassItem::Instances(left);
                items.insert(k + 1, PassItem::Instances(right));
                k += 2;
            }
        }
    }
}

/// Sorts ranges and merges those that overlap or are at most `gap` apart, in place.
fn merge_ranges(ranges: &mut Vec<Range<u32>>, gap: u32) {
    ranges.sort_unstable_by_key(|r| r.start);
    let mut n = 0;
    for k in 0..ranges.len() {
        let w = ranges[k].clone();
        if n > 0 && ranges[n - 1].end + gap >= w.start {
            ranges[n - 1].end = ranges[n - 1].end.max(w.end);
        } else {
            ranges[n] = w;
            n += 1;
        }
    }
    ranges.truncate(n);
}

impl Build {
    /// What a display list draws; `full` says some glyphs were left out because the atlas filled up.
    /// `changing` tells the commands that have changed before, and `spare` lends its vectors' room.
    fn run(
        list: &DisplayList,
        atlas: &mut Atlas,
        engine: &mut dyn GlyphSource,
        changing: &[bool],
        spare: Spare,
    ) -> Build {
        let page = [0, 0, list.size.0.ceil() as i32, list.size.1.ceil() as i32];
        let Spare {
            layer_budget,
            prev,
            mut hot,
            mut colors,
            mut colds,
            mut clips,
            mut stops,
            mut xforms,
            mut xf_info,
            mut passes,
            mut hosts,
            mut records,
            scratch:
                Scratch {
                    mut colds_written,
                    mut open,
                    mut masks,
                    items: mut item_pool,
                    mut faded,
                },
        } = spare;
        for pass in passes.drain(..) {
            let mut items = pass.items;
            items.clear();
            item_pool.push(items);
        }
        colds_written.clear();
        open.clear();
        open.push((0, 1.0, [0.0; 4], 0));
        masks.clear();
        faded.clear();
        // Room for about as many instances as the last build drew, or for a first, an instance or two per command
        // and one per glyph with a quarter more to grow into: made once, not grown into by copying, and what a first
        // build leaves unused given back after (see [`fit`]). Cold records likewise, at most one per command.
        let instances = match prev.hot.len() {
            0 => 2 * list.cmds.len() + list.glyphs.len() + list.glyphs.len().div_ceil(4),
            drawn => drawn + drawn / 8,
        };
        room(&mut hot, instances);
        room(&mut colors, instances);
        let cold = match colds.len() {
            0 => list.cmds.len() + 1,
            made => (made + made / 8).min(list.cmds.len() + 1),
        };
        room(&mut colds, cold);
        colds.push(Cold::default());
        clips.clear();
        clips.push(ClipRecord {
            rect: [0.0; 4],
            radii: [0.0; 4],
            bounds: EVERYWHERE,
            parent: 0,
            xform: 0,
            alpha: 0,
            flags: 0,
        });
        stops.clear();
        xforms.clear();
        xforms.push(XformRecord::of(&Xf::IDENTITY));
        xf_info.clear();
        xf_info.push(XfInfo {
            parent: 0,
            local: vector::IDENTITY,
            xf: Xf::IDENTITY,
            relative: false,
            simple: false,
            moving: false,
        });
        passes.push(Pass {
            bounds: page,
            items: item_pool.pop().unwrap_or_default(),
            composited: true,
            target: 0,
            offset: [0; 2],
        });
        hosts.clear();
        records.clear();
        records.reserve(list.cmds.len());
        let mut b = Build {
            hot,
            colors,
            colds,
            colds_written,
            clips,
            stops,
            xforms,
            xf_info,
            passes,
            hosts,
            open,
            masks,
            item_pool,
            clip: 0,
            xform: 0,
            full: false,
            images_full: false,
            records,
            patch: None,
            roomy: false,
            prev,
            prev_shift: 0,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
            moving: false,
            any_moving: false,
            layer_budget,
            layer_texels: 0,
            faded,
        };
        if b.prev.epoch != Some(atlas.epoch) {
            b.prev.records.clear();
        }
        let pop_fade = Cmd::PopOpacity;
        for (i, cmd) in list.cmds.iter().enumerate() {
            // Past the budget, a layer is built as a fade: its contents draw in the pass it's in.
            let fade;
            let cmd = match cmd {
                Cmd::PushLayer { opacity } => {
                    let over = b.layer_texels >= b.layer_budget;
                    b.faded.push(over);
                    if over {
                        fade = Cmd::PushOpacity { opacity: *opacity };
                        &fade
                    } else {
                        cmd
                    }
                }
                Cmd::PopLayer if b.faded.pop() == Some(true) => &pop_fade,
                _ => cmd,
            };
            b.roomy = changing.get(i).copied().unwrap_or(false);
            b.index = i;
            b.run_whole = NOT_WHOLE;
            let first = b.hot.len() as u32;
            let (clip, xform) = (b.clip, b.xform);
            let pass = b.open.last().expect("the root pass is open").0 as u32;
            // A layer's composite is drawn when it closes, and follows its `PushLayer`'s transition.
            let owner = match cmd {
                Cmd::PopLayer => b.open.last().map_or(i, |o| o.3),
                _ => i,
            };
            // A transform a transition moves is drawn through its value now (`set_time` moves it from there).
            let motion = motion_of(list, i);
            b.moving = motion.is_some();
            b.any_moving |= b.moving;
            match motion {
                Some(k) => b.cmd(
                    &sprig_paint::animated(cmd, &list.tracks[k], list.time),
                    &list.glyphs,
                    atlas,
                    engine,
                ),
                None => b.cmd(cmd, &list.glyphs, atlas, engine),
            }
            b.moving = false;
            let track = track_of(list, owner);
            if track != 0 {
                let end = b.hot.len();
                tag(&mut b.hot[first as usize..end], track);
            }
            // A `PushOpacity` fades by the transition tied to it.
            if let (Cmd::PushOpacity { .. }, true) = (cmd, track != 0) {
                let c = &mut b.clips[b.clip as usize];
                c.flags = FADES | track << 16;
            }
            // A `PopLayer`'s composite belongs to its `PushLayer` (see `pop_layer`); a `PushOpacity`'s record is
            // its clip record.
            let (first, count) = match cmd {
                Cmd::PushLayer { .. } => (NO_COMPOSITE, 0),
                Cmd::PopLayer | Cmd::PopOpacity => (first, 0),
                Cmd::PushOpacity { .. } => (b.clip, 0),
                Cmd::PushTransform(_) => (b.xform, 0),
                _ => (first, b.hot.len() as u32 - first),
            };
            let (key, at) = match cmd {
                Cmd::Glyphs { origin, .. } => (b.run_key, run_at(*origin)),
                _ => (0, [0.0; 2]),
            };
            b.records.push(CmdRecord {
                first,
                count,
                clip,
                pass,
                xform,
                key,
                at,
                whole: b.run_whole,
            });
        }
        while b.open.len() > 1 {
            b.pop_layer();
        }
        b
    }

    /// This build's vectors, for the next.
    fn spare(self) -> Spare {
        Spare {
            prev: self.prev,
            hot: self.hot,
            colors: self.colors,
            colds: self.colds,
            clips: self.clips,
            stops: self.stops,
            xforms: self.xforms,
            xf_info: self.xf_info,
            passes: self.passes,
            hosts: self.hosts,
            records: self.records,
            scratch: Scratch {
                colds_written: self.colds_written,
                open: self.open,
                masks: self.masks,
                items: self.item_pool,
                faded: self.faded,
            },
            layer_budget: self.layer_budget,
        }
    }

    fn clip_bounds(&self) -> Bounds {
        self.clips[self.clip as usize].bounds
    }

    /// The record of a mask clip inside the current clip and transform: its rect is where the mask lies in its
    /// transform's coordinates, radii.xy its atlas corner, and radii.w is negative to mark it (`clip_mask` in
    /// paint.wgsl). One that covers nothing is an empty rectangle; one the atlas has no room for sets `full`.
    fn mask_clip(&mut self, c: &ClipPath, atlas: &mut Atlas) -> ClipRecord {
        let (ox, oy, sub) = snap_path(&c.transform);
        let (rect, radii) = match self.room(atlas, |a| a.clip(c, sub)) {
            Ok(Some(s)) => ([ox + s.x, oy + s.y, s.w, s.h], [s.u() as f32, s.v() as f32, 0.0, -1.0]),
            Ok(None) => ([0.0; 4], [0.0; 4]),
            Err(()) => {
                self.full = true;
                ([0.0; 4], [0.0; 4])
            }
        };
        let device = self
            .xf()
            .device_bounds([rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]]);
        ClipRecord {
            rect,
            radii,
            bounds: intersect(self.clip_bounds(), device),
            parent: self.clip,
            xform: self.xform,
            alpha: self.clips[self.clip as usize].alpha,
            flags: 0,
        }
    }

    /// Makes room in the atlas when a full build finds none, keeping the masks of everything drawn so far (see
    /// [`Atlas::evict`]). Returns whether to try again: once nothing can go, the rest of the build doesn't ask.
    fn evict(&mut self, atlas: &mut Atlas) -> bool {
        if !atlas.may_evict {
            return false;
        }
        let colds = &self.colds;
        let corner = |u: f32, v: f32| u as u32 | (v as u32) << 16;
        let instances = self.hot.iter().filter_map(|h| match h.kind & KIND {
            BARE_GLYPH => Some(h.more),
            GLYPH => colds.get(h.more as usize).map(|c| corner(c.aux0[0], c.aux0[1])),
            _ => None,
        });
        let clips = self
            .clips
            .iter()
            .filter(|c| c.flags & FADES == 0 && c.radii[3] < 0.0)
            .map(|c| corner(c.radii[0], c.radii[1]));
        if !atlas.evict(instances.chain(clips)) {
            atlas.may_evict = false;
            return false;
        }
        // The last list's glyph runs may draw from what went.
        self.prev.records.clear();
        true
    }

    /// What `put` gives, making room in the atlas and asking again while it finds none.
    fn room<T>(&mut self, atlas: &mut Atlas, mut put: impl FnMut(&mut Atlas) -> Result<T, ()>) -> Result<T, ()> {
        let mut got = put(atlas);
        while got.is_err() && self.evict(atlas) {
            got = put(atlas);
        }
        got
    }

    /// The open transform.
    fn xf(&self) -> Xf {
        xf_at(&self.xf_info, self.xform as usize)
    }

    /// Whether a transition moves an open transform.
    fn in_motion(&self) -> bool {
        if !self.any_moving {
            return false;
        }
        let mut x = self.xform as usize;
        while x != 0 {
            if self.xf_info[x].moving {
                return true;
            }
            x = self.xf_info[x].parent as usize;
        }
        false
    }

    /// Pins the open transforms a transition moves where they are now: something inside them can't be moved by
    /// rewriting their records (paint repaints it each frame instead).
    fn pin_motions(&mut self) {
        if !self.any_moving {
            return;
        }
        let mut x = self.xform as usize;
        while x != 0 {
            self.xf_info[x].moving = false;
            x = self.xf_info[x].parent as usize;
        }
    }

    /// Marks the open transforms as ones a patch can't change alone: something inside them has bounds that were
    /// worked out through them.
    fn bounds_through_transforms(&mut self) {
        let mut x = self.xform as usize;
        while x != 0 {
            self.xf_info[x].simple = false;
            x = self.xf_info[x].parent as usize;
        }
    }

    /// Adds an instance to the current pass, drawn through the open transform, unless its bounds (in that
    /// transform's coordinates) are outside its clips. Layer and canvas composites are in page pixels. Under a
    /// transform, nothing is left out, so changing the transform alone can bring it into view.
    fn push(&mut self, inst: Instance, bounds: Bounds) {
        let xform = if inst.kind == LAYER || inst.kind == HOST || inst.kind == MASKED {
            0
        } else {
            self.xform
        };
        let Some(visible) = self.visible(xform, bounds) else {
            return;
        };
        let (hot, cold) = inst.split(self.clip, xform);
        self.place(hot, cold, inst.color, visible);
    }

    /// [`Build::push`] for a bare glyph, its atlas corner at `u`, `v`: what a page draws most of, so it goes
    /// straight to its record.
    fn push_glyph(&mut self, rect: [f32; 4], u: u32, v: u32, color: u32) {
        let xform = self.xform;
        let bounds = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
        let Some(visible) = self.visible(xform, bounds) else {
            return;
        };
        // The atlas is at most the device's largest texture, which is narrower than 65536.
        let hot = Hot {
            rect,
            kind: BARE_GLYPH,
            clip: self.clip,
            transform: xform,
            more: u | v << 16,
        };
        self.place(hot, None, color, visible);
    }

    /// Where `bounds`, in transform `xform`'s coordinates, are visible in device pixels inside the clips, or
    /// `None` when that's nowhere and no transform could change it.
    #[inline]
    fn visible(&self, xform: u32, bounds: Bounds) -> Option<Bounds> {
        let device = if xform == 0 {
            bounds
        } else {
            device_bounds_at(&self.xf_info, xform as usize, bounds)
        };
        let visible = intersect(device, self.clip_bounds());
        (!is_empty(visible) || xform != 0).then_some(visible)
    }

    /// Writes an instance's parts, in place when patching, and adds it to the pass that draws what's `visible`.
    #[inline]
    fn place(&mut self, mut hot: Hot, cold: Option<Cold>, color: u32, visible: Bounds) {
        if let Some(p) = &mut self.patch {
            let v = visible;
            let inside = p
                .within
                .is_none_or(|[x0, y0, x1, y1]| is_empty(v) || (v[0] >= x0 && v[1] >= y0 && v[2] <= x1 && v[3] <= y1));
            if p.at < p.end && inside {
                let old = self.hot[p.at];
                if let Some(cold) = cold {
                    // The rest goes where the old instance's was; a bare glyph or a blank had none to reuse.
                    if old.kind & KIND == BARE_GLYPH || old.more == 0 {
                        p.fits = false;
                        return;
                    }
                    hot.more = old.more;
                    let slot = &mut self.colds[old.more as usize];
                    if !same_words(cold_words(slot), cold_words(&cold)) {
                        *slot = cold;
                        p.changed = true;
                        self.colds_written.push(old.more..old.more + 1);
                    }
                }
                if !p.changed && !same_words(hot_words(&old), hot_words(&hot)) {
                    p.changed = true;
                }
                if self.colors[p.at] != color {
                    p.recolored = true;
                }
                self.hot[p.at] = hot;
                self.colors[p.at] = color;
                p.at += 1;
            } else {
                p.fits = false;
            }
            return;
        }
        if let Some(cold) = cold {
            hot.more = self.colds.len() as u32;
            self.colds.push(cold);
        }
        let index = self.hot.len() as u32;
        self.hot.push(hot);
        self.colors.push(color);
        let pass = if is_empty(visible) {
            self.open.last().expect("the root pass is open").0
        } else {
            self.grow_drawn(visible)
        };
        let items = &mut self.passes[pass].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == index => r.end += 1,
            _ => items.push(PassItem::Instances(index..index + 1)),
        }
    }

    /// Writes a glyph of a run placed all at once (see [`Build::place_run`]) at `origin`, snapped, to record `at`
    /// and the next, widening `bounds` to hold it.
    #[inline(always)]
    fn direct_glyph(&mut self, at: &mut usize, bounds: &mut Bounds, origin: (f32, f32), slot: AtlasSlot) {
        let hot = bare_glyph(origin, slot, (self.clip, self.xform), bounds);
        if self.patch.is_some() {
            self.hot[*at] = hot;
        } else {
            self.hot.push(hot);
        }
        *at += 1;
    }

    /// Places the bare glyphs a run wrote to records `start..end`, whose union is `bounds`, as
    /// [`Build::push_glyph`] would each: all at once when the clip holds them all with no transform, or else one by
    /// one, leaving out those outside the clip. Built afresh, they're the last records; patched, they're the
    /// command's own slots from where its patch is at, written over without comparing (its glyphs changed).
    /// Returns whether they were placed all at once.
    fn place_run(&mut self, start: usize, end: usize, bounds: Bounds, color: u32) -> bool {
        if start == end {
            return true;
        }
        let c = self.clip_bounds();
        // Through a transform that only moves, each glyph's device bounds are its own moved, so their union is
        // `bounds` moved: they're all inside the clip, as without one, when that is.
        let k = self.xform as usize;
        let bounds = if k == 0 || moves_only_at(&self.xf_info, k) {
            device_bounds_at(&self.xf_info, k, bounds)
        } else {
            [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY]
        };
        let whole = bounds[0] >= c[0] && bounds[1] >= c[1] && bounds[2] <= c[2] && bounds[3] <= c[3];
        if let Some(p) = &mut self.patch {
            let inside =
                |[x0, y0, x1, y1]: [f32; 4]| bounds[0] >= x0 && bounds[1] >= y0 && bounds[2] <= x1 && bounds[3] <= y1;
            if whole && p.within.is_none_or(inside) {
                let colors = &mut self.colors[start..end];
                if colors.iter().any(|&c| c != color) {
                    colors.fill(color);
                    p.recolored = true;
                }
                p.at = end;
                return true;
            }
            // One by one, each written where the patch is at, which is never past where it was read.
            for k in start..end {
                let hot = self.hot[k];
                let [x, y, w, h] = hot.rect;
                if let Some(visible) = self.visible(hot.transform, [x, y, x + w, y + h]) {
                    self.place(hot, None, color, visible);
                }
            }
            return false;
        }
        if whole {
            // Each is visible whole, so together they draw `bounds`.
            self.colors.resize(end, color);
            let pass = self.grow_drawn(bounds);
            let items = &mut self.passes[pass].items;
            let (from, to) = (start as u32, end as u32);
            match items.last_mut() {
                Some(PassItem::Instances(r)) if r.end == from => r.end = to,
                _ => items.push(PassItem::Instances(from..to)),
            }
            return true;
        }
        // Kept in place, in order, without those `push` would leave out.
        let mut kept = start;
        for k in start..end {
            let hot = self.hot[k];
            let [x, y, w, h] = hot.rect;
            let Some(visible) = self.visible(hot.transform, [x, y, x + w, y + h]) else {
                continue;
            };
            self.hot[kept] = hot;
            self.colors.push(color);
            let pass = if is_empty(visible) {
                self.open.last().expect("the root pass is open").0
            } else {
                self.grow_drawn(visible)
            };
            let index = kept as u32;
            let items = &mut self.passes[pass].items;
            match items.last_mut() {
                Some(PassItem::Instances(r)) if r.end == index => r.end += 1,
                _ => items.push(PassItem::Instances(index..index + 1)),
            }
            kept += 1;
        }
        self.hot.truncate(kept);
        false
    }

    /// Grows what the innermost open pass drew by `visible`, and returns the pass.
    fn grow_drawn(&mut self, visible: Bounds) -> usize {
        let (pass, _, drawn, _) = self.open.last_mut().expect("the root pass is open");
        *drawn = if is_empty(*drawn) {
            visible
        } else {
            [
                drawn[0].min(visible[0]),
                drawn[1].min(visible[1]),
                drawn[2].max(visible[2]),
                drawn[3].max(visible[3]),
            ]
        };
        *pass
    }

    /// Whether the current clip, or one it's inside, has rounded corners or is turned or stretched.
    fn clip_rounded(&self) -> bool {
        let mut i = self.clip as usize;
        while i != 0 {
            let c = &self.clips[i];
            let clips = c.flags & FADES == 0;
            if clips && (c.radii.iter().any(|&r| r > 0.0) || !moves_only_at(&self.xf_info, c.xform as usize)) {
                return true;
            }
            i = self.clips[i].parent as usize;
        }
        false
    }

    /// Built afresh, the glyph run being built (its key in `run_key`, its origin `origin`) from the instances the
    /// last upload drew it with, moved, when it drew the same run from the same fraction of a pixel (text that
    /// moved by whole pixels, as a resize moves it), all placed at once with no transform, and this one has no
    /// transform either. Returns whether it did. The same glyphs snap to the same pixels, moved, so it's what
    /// looking up each glyph again would draw.
    fn moved_run(&mut self, origin: [f32; 2], color: u32) -> bool {
        // Where a glyph's record is doesn't depend on the transform it's drawn through. Any record with the run's
        // key will do: the one as far back as the last run found was, or else the nearest within a slide's reach,
        // which then tells where the next are.
        let (key, records) = (self.run_key, &self.prev.records);
        if records.is_empty() {
            return false;
        }
        let fits = |p: isize| {
            usize::try_from(p)
                .ok()
                .and_then(|p| records.get(p))
                .is_some_and(|r| r.whole != NOT_WHOLE && r.key == key)
        };
        let here = self.index as isize + self.prev_shift;
        let Some(p) = std::iter::once(here)
            .chain((1..=PREV_REACH).flat_map(|d| [here + d, here - d]))
            .find(|&p| fits(p))
        else {
            return false;
        };
        self.prev_shift = p - self.index as isize;
        let rec = self.prev.records[p as usize];
        let at = origin.map(round_px);
        let (dx, dy) = (at[0] - rec.at[0], at[1] - rec.at[1]);
        let start = self.hot.len();
        let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        let from = rec.first as usize;
        for k in from..from + rec.whole as usize {
            let mut hot = self.prev.hot[k];
            let [x, y, w, h] = &mut hot.rect;
            (*x, *y) = (*x + dx, *y + dy);
            bounds = [
                bounds[0].min(*x),
                bounds[1].min(*y),
                bounds[2].max(*x + *w),
                bounds[3].max(*y + *h),
            ];
            hot.clip = self.clip;
            hot.transform = self.xform;
            // The transition it followed, if any, isn't necessarily this one's.
            hot.kind &= KIND;
            self.hot.push(hot);
        }
        let end = self.hot.len();
        if self.place_run(start, end, bounds, color) {
            self.run_whole = rec.whole;
        }
        true
    }

    /// How many empty instances a glyph run of `drawn` gets to grow into: a quarter more, or once it has changed
    /// before, half as many again and three at least (a number of up to six digits drawn with four takes any other).
    fn run_spare(&self, drawn: u32) -> u32 {
        if self.roomy {
            drawn.div_ceil(2).max(3)
        } else {
            drawn.div_ceil(4)
        }
    }

    /// Reserves `n` empty instances (a zero-sized rectangle draws nothing) after the last one, for the command
    /// being built to grow into when it's patched. Patching pads its own instances instead.
    fn push_spare(&mut self, n: u32) {
        if self.patch.is_some() {
            return;
        }
        if n == 0 {
            return;
        }
        let pass = self.open.last().expect("the root pass is open").0;
        let index = self.hot.len() as u32;
        let end = index as usize + n as usize;
        self.hot.resize(end, Hot::default());
        self.colors.resize(end, 0);
        let items = &mut self.passes[pass].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == index => r.end += n,
            _ => items.push(PassItem::Instances(index..index + n)),
        }
    }

    fn stops(&mut self, stops: &[Stop]) -> (u32, u32) {
        let start = self.stops.len() as u32;
        self.stops.extend(stops.iter().map(|s| StopRecord {
            offset: s.offset,
            color: pack(s.color),
        }));
        (start, stops.len() as u32)
    }

    /// Draws `cmd`, of a list whose glyphs are `all_glyphs`.
    fn cmd(&mut self, cmd: &Cmd, all_glyphs: &[GlyphPos], atlas: &mut Atlas, engine: &mut dyn GlyphSource) {
        match cmd {
            Cmd::Fill { shape, paint } => {
                let r = shape.rect;
                let mut inst = Instance {
                    rect: rect4(shape),
                    radii: shape.radii,
                    ..Instance::default()
                };
                match paint {
                    Paint::Solid(c) => {
                        inst.kind = FILL;
                        inst.color = pack(*c);
                    }
                    Paint::Linear {
                        start,
                        end,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = LINEAR;
                        inst.aux0 = [start[0], start[1], end[0], end[1]];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                    Paint::Radial {
                        center,
                        radius,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = RADIAL;
                        inst.aux0 = [center[0], center[1], radius[0], radius[1]];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                    Paint::Conic {
                        center,
                        from,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = CONIC;
                        inst.aux0 = [center[0], center[1], *from, 0.0];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                }
                self.push(inst, [r.x, r.y, r.right(), r.bottom()]);
            }
            Cmd::Border {
                outer,
                widths,
                colors,
                dash,
            } => {
                let r = outer.rect;
                let mut flags = dash.iter().enumerate().fold(0, |f, (i, d)| match d {
                    Dash::Solid => f,
                    Dash::Dashed => f | (1 << i),
                    Dash::Dotted => f | (DOTTED << i),
                });
                let (mut color, mut aux1) = (0, colors.map(|c| c.0));
                if aux1.iter().all(|&c| c == aux1[0]) {
                    (color, aux1) = (aux1[0], [0; 4]);
                    flags |= ONE_COLOR;
                }
                self.push(
                    Instance {
                        kind: BORDER,
                        rect: rect4(outer),
                        radii: outer.radii,
                        aux0: *widths,
                        aux1,
                        color,
                        flags,
                        ..Instance::default()
                    },
                    [r.x, r.y, r.right(), r.bottom()],
                );
            }
            Cmd::Shadow {
                shape,
                color,
                sigma,
                clip_out,
            } => {
                let r = shape.rect;
                let pad = 3.0 * sigma + 1.0;
                self.push(
                    Instance {
                        kind: SHADOW,
                        rect: rect4(shape),
                        radii: shape.radii,
                        aux0: rect4(clip_out),
                        aux1: clip_out.radii.map(f32::to_bits),
                        color: pack(*color),
                        param: *sigma,
                        ..Instance::default()
                    },
                    [r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad],
                );
            }
            Cmd::InsetShadow {
                shape,
                hole,
                color,
                sigma,
            } => {
                let r = shape.rect;
                self.push(
                    Instance {
                        kind: INSET,
                        rect: rect4(shape),
                        radii: shape.radii,
                        aux0: rect4(hole),
                        aux1: hole.radii.map(f32::to_bits),
                        color: pack(*color),
                        param: *sigma,
                        ..Instance::default()
                    },
                    [r.x, r.y, r.right(), r.bottom()],
                );
            }
            Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } => {
                let glyphs = &all_glyphs[run.range()];
                let color = pack(*color);
                let start = self.hot.len();
                if self.patch.is_none() {
                    self.run_key = glyph_key(*font, *size, [*skew, *blur], glyphs);
                    if self.moved_run(*origin, color) {
                        let drawn = (self.hot.len() - start) as u32;
                        self.push_spare(self.run_spare(drawn));
                        return;
                    }
                }
                // Built afresh, the run's records go straight on the end, and are placed in a pass all at once
                // when the clip holds every one (most text). Patched with other glyphs than before (text that
                // changed), they go straight into the command's slots, when it has room for every glyph, and are
                // placed the same way. Otherwise each goes in its slot, compared with what was there.
                let direct = match &self.patch {
                    None => Some(start),
                    Some(p) if p.changed && glyphs.len() <= p.end - p.at => Some(p.at),
                    Some(_) => None,
                };
                let mut at = direct.unwrap_or(0);
                let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
                let face = atlas.face(*font, *size, [*skew, *blur]);
                // As `snap_glyph_at`, with the origin rounded once.
                let [rx, ry] = match &self.patch {
                    Some(p) => p.run_at,
                    None => run_at(*origin),
                };
                // Written straight to their slots, glyphs the face has slots for already go through a loop of
                // their own, its page table looked up once; the rest from the first it lacks go the long way.
                let mut rest = glyphs;
                if let Some(from) = direct {
                    // Into the command's slots, or onto the end made room for and cut back to what was written.
                    let end = match &self.patch {
                        Some(p) => p.end,
                        None => {
                            self.hot.resize(from + glyphs.len(), Hot::default());
                            self.hot.len()
                        }
                    };
                    let head = (self.clip, self.xform);
                    let out = &mut self.hot[from..end];
                    let (taken, wrote) = known_glyphs(glyphs, &atlas.dense[face], (rx, ry), head, out, &mut bounds);
                    at = from + wrote;
                    if self.patch.is_none() {
                        self.hot.truncate(at);
                    }
                    rest = &glyphs[taken..];
                }
                for g in rest {
                    let (sx, sy, sub) = snap_glyph(g.x, g.y);
                    let (ox, oy) = (sx + rx, sy + ry);
                    let known = atlas.known_glyph(face, g.glyph, sub).ok_or(());
                    let style = [*skew, *blur];
                    let slot = match known.or_else(|()| {
                        self.room(atlas, |a| a.face_glyph(face, engine, *font, g.glyph, *size, style, sub))
                    }) {
                        Ok(Some(s)) => s,
                        Ok(None) => continue,
                        Err(()) => {
                            self.full = true;
                            continue;
                        }
                    };
                    if direct.is_some() {
                        self.direct_glyph(&mut at, &mut bounds, (ox, oy), slot);
                    } else {
                        let (x, y) = (ox + slot.x, oy + slot.y);
                        self.push_glyph([x, y, slot.w, slot.h], slot.u(), slot.v(), color);
                    }
                }
                if let Some(from) = direct {
                    let whole = self.place_run(from, at, bounds, color);
                    if self.patch.is_none() && whole {
                        self.run_whole = (at - from) as u32;
                    }
                }
                // Room to grow: text that changes (a counter, a clock) is patched in place while it fits.
                let drawn = (self.hot.len() - start) as u32;
                self.push_spare(self.run_spare(drawn));
            }
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            } => {
                let (ox, oy, sub) = snap_path(transform);
                let key = vector::mask_key(path, transform, sub, style);
                let known = atlas.known_path(&key).ok_or(());
                let slot = match known.or_else(|()| self.room(atlas, |a| a.path(key, path, transform, style, sub))) {
                    Ok(Some(s)) => s,
                    Ok(None) => {
                        // Always one instance, so a path that comes into view is patched in place.
                        self.push_spare(1);
                        return;
                    }
                    Err(()) => {
                        self.full = true;
                        self.push_spare(1);
                        return;
                    }
                };
                let (x, y) = (ox + slot.x, oy + slot.y);
                let (w, h) = (slot.w, slot.h);
                let mut inst = Instance {
                    kind: GLYPH,
                    rect: [x, y, w, h],
                    aux0: [slot.u() as f32, slot.v() as f32, 0.0, 0.0],
                    ..Instance::default()
                };
                match brush {
                    Brush::Solid(c) => inst.color = pack(*c),
                    Brush::Gradient(g) => {
                        // The mask's coverage, painted with the gradient (`path_paint` in paint.wgsl): the matrix
                        // to unit space in radii and aux0.zw, the focal point and spread in aux1.
                        let Some(u) = g.to_unit_through(transform) else {
                            self.push_spare(1);
                            return;
                        };
                        inst.radii = [u[0], u[1], u[2], u[3]];
                        inst.aux0[2..].copy_from_slice(&u[4..]);
                        let [fx, fy] = g.focal.unwrap_or([0.0; 2]);
                        let spread = match g.spread {
                            Spread::Pad => 0,
                            Spread::Reflect => 1,
                            Spread::Repeat => 2,
                        };
                        inst.aux1 = [fx.to_bits(), fy.to_bits(), u32::from(g.focal.is_some()), spread];
                        (inst.stops, inst.flags) = self.stops(&g.stops);
                    }
                }
                self.push(inst, [x, y, x + w, y + h]);
            }
            Cmd::PushClip(c) => {
                // Inside a transform that moves, its bounds are those around it: the shader clips to its rect.
                let moving = self.in_motion();
                let bounds = if moving {
                    self.clip_bounds()
                } else {
                    let r = c.rect;
                    let device = self.xf().device_bounds([r.x, r.y, r.right(), r.bottom()]);
                    intersect(self.clip_bounds(), device)
                };
                self.clips.push(ClipRecord {
                    rect: rect4(c),
                    radii: c.radii,
                    bounds,
                    parent: self.clip,
                    xform: self.xform,
                    alpha: self.clips[self.clip as usize].alpha,
                    flags: 0,
                });
                self.clip = self.clips.len() as u32 - 1;
                if !moving {
                    self.bounds_through_transforms();
                }
            }
            Cmd::PushClipPath(c) => {
                self.pin_motions();
                let record = self.mask_clip(c, atlas);
                self.clips.push(record);
                self.clip = self.clips.len() as u32 - 1;
                self.bounds_through_transforms();
            }
            Cmd::PushTransform(t) => {
                if self.patch.is_some() {
                    return;
                }
                let xf = compose(&self.xf(), t);
                self.xforms.push(XformRecord::of(&xf));
                self.xf_info.push(XfInfo {
                    parent: self.xform,
                    local: *t,
                    xf,
                    relative: false,
                    simple: true,
                    moving: self.moving,
                });
                self.xform = self.xf_info.len() as u32 - 1;
            }
            Cmd::PopTransform => {
                let k = self.xform as usize;
                // One that only moves, with no transform inside, moves from its parent (unless a transition
                // moves it otherwise).
                if self.patch.is_none()
                    && k + 1 == self.xf_info.len()
                    && !self.xf_info[k].moving
                    && vector::is_translation(&self.xf_info[k].local)
                {
                    self.xf_info[k].relative = true;
                    self.xforms[k] = XformRecord::at(&self.xf_info, k);
                }
                self.xform = self.xf_info[k].parent;
            }
            Cmd::PopClip => {
                self.clip = self.clips[self.clip as usize].parent;
            }
            Cmd::PushLayer { opacity } => {
                // Inside a transform that moves, it covers its clips (see `pop_layer`).
                if !self.in_motion() {
                    self.bounds_through_transforms();
                }
                let index = self.passes.len();
                // Bounded by its parent until it closes and its contents are known.
                let bounds = self.passes[self.open.last().expect("the root pass is open").0].bounds;
                let items = self.item_pool.pop().unwrap_or_default();
                self.passes.push(Pass {
                    bounds,
                    items,
                    composited: false,
                    target: 0,
                    offset: [0; 2],
                });
                self.open.push((index, *opacity, [0.0; 4], self.records.len()));
            }
            Cmd::PushOpacity { opacity } => {
                // A record of its own, that the shader multiplies the alpha of what's inside by (`fade_of` in
                // paint.wgsl): no pass. Its transition is the one tied to it, which `build` gives it.
                let record = ClipRecord::fade(*opacity, 0, self.clip, &self.clips, self.xform);
                self.clips.push(record);
                self.clip = self.clips.len() as u32 - 1;
            }
            Cmd::PopOpacity => {
                if self.clips[self.clip as usize].flags & FADES != 0 {
                    self.clip = self.clips[self.clip as usize].parent;
                }
            }
            Cmd::PushMask { luminance, inverted } => {
                self.pin_motions();
                self.bounds_through_transforms();
                // A mask's passes cover its clip, not just what they drew, so what's in them can move when a
                // tick patches it.
                let bounds = self.clip_pass_bounds();
                let pass = self.open_pass(bounds);
                self.passes[pass].composited = bounds.is_some();
                self.masks.push(MaskOpen {
                    pass,
                    drawn: bounds,
                    content: false,
                    luminance: *luminance,
                    inverted: *inverted,
                });
                // The mask itself isn't faded by the opacity around it, only what it masks (as in cpu.rs).
                if self.clips[self.clip as usize].alpha != 0 {
                    let mut record = ClipRecord::fade(1.0, 0, self.clip, &self.clips, self.xform);
                    record.alpha = 0;
                    self.clips.push(record);
                    self.clip = self.clips.len() as u32 - 1;
                }
            }
            Cmd::MaskContent => {
                self.end_mask_fade();
                self.mask_content();
            }
            Cmd::PopMask => {
                self.end_mask_fade();
                self.pop_mask();
            }
            Cmd::PopLayer => {
                if self.open.len() > 1 {
                    self.pop_layer();
                }
            }
            Cmd::Image {
                image,
                tile,
                shape,
                smooth,
            } => self.image(image, tile, shape, *smooth, atlas),
            Cmd::Host { node, shape } => self.host(*node, shape),
            Cmd::Effect {
                node,
                shape,
                scale,
                call,
            } => self.effect(*node, shape, *scale, call),
        }
    }

    /// An image: its shape, filled with the level of it [`image_sampling`] picks, as large as the image atlas
    /// takes (a coarser level, for one bigger than its limit), sampled in paint.wgsl as [`image_color`] does.
    fn image(&mut self, image: &Arc<Image>, tile: &Tile, shape: &RRect, smooth: bool, atlas: &mut Atlas) {
        if !(tile.size[0] > 0.0 && tile.size[1] > 0.0) {
            return;
        }
        let mut s = image_sampling(image, tile, self.xf().scale, smooth);
        let limit = atlas.images.limit;
        while s.level + 1 < image.levels() && (s.size.0 > limit || s.size.1 > limit) {
            s.level += 1;
            s.size = image.level_size(s.level);
            s.nearest = false;
        }
        let uv = match self.image_room(atlas, image, s.level) {
            Ok(uv) => uv,
            Err(()) => {
                self.images_full = true;
                return;
            }
        };
        let (lw, lh) = s.size;
        let texels = [lw as f32 / tile.size[0], lh as f32 / tile.size[1]];
        let flags = [0, IMAGE_NEAREST][usize::from(s.nearest)]
            | [0, IMAGE_REPEAT_X][usize::from(tile.repeat[0])]
            | [0, IMAGE_REPEAT_Y][usize::from(tile.repeat[1])];
        let r = shape.rect;
        self.push(
            Instance {
                kind: IMAGE,
                rect: rect4(shape),
                radii: shape.radii,
                aux0: [tile.origin[0], tile.origin[1], texels[0], texels[1]],
                aux1: [uv, lw | lh << 16, flags, 0],
                ..Instance::default()
            },
            [r.x, r.y, r.right(), r.bottom()],
        );
    }

    /// An image level's corner in the image atlas, letting the pages this build hasn't drawn from go while it
    /// finds no room (only in a full build: see [`ImageAtlas::evict`]).
    fn image_room(&mut self, atlas: &mut Atlas, image: &Arc<Image>, level: u32) -> Result<u32, ()> {
        let mut got = atlas.images.slot(image, level);
        while got.is_err() && atlas.images.evict() {
            got = atlas.images.slot(image, level);
        }
        got
    }

    /// A canvas: drawn straight into the pass it's in, or into a texture of its own that's composited with its
    /// rounded corners and clips.
    fn host(&mut self, node: NodeId, shape: &RRect) {
        if self.patch.is_some() {
            return;
        }
        self.pin_motions();
        let shape = &host_shape(&self.xf(), shape);
        let parent = self.open.last().expect("the root pass is open").0;
        let bounds = host_bounds(shape, self.clip_bounds(), self.passes[parent].bounds);
        // One inside a fade has a texture of its own too, as its composite is faded.
        let masked = !shape.is_rect() || self.clip_rounded() || self.clips[self.clip as usize].alpha != 0;
        // One drawn straight into its pass moves with the transforms around it when a patch changes them (see
        // `try_patch`); one out of view, or with a texture of its own, is where they are now.
        if masked || bounds.is_none() {
            self.bounds_through_transforms();
        }
        let Some(bounds) = bounds else {
            return;
        };
        let index = self.hosts.len();
        let cmd = self.records.len();
        if !masked {
            self.grow_drawn(bounds.map(|v| v as f32));
            self.hosts.push(HostSlot {
                node,
                shape: *shape,
                bounds,
                pass: parent,
                cmd,
                masked,
                effect: None,
            });
            self.passes[parent].items.push(PassItem::Host(index));
            return;
        }
        let pass = self.passes.len();
        let mut items = self.item_pool.pop().unwrap_or_default();
        items.push(PassItem::Host(index));
        self.passes.push(Pass {
            bounds,
            items,
            composited: true,
            target: 0,
            offset: [0; 2],
        });
        self.hosts.push(HostSlot {
            node,
            shape: *shape,
            bounds,
            pass,
            cmd,
            masked,
            effect: None,
        });
        let instance = self.hot.len() as u32;
        let r = shape.rect;
        self.push(
            Instance {
                kind: HOST,
                rect: rect4(shape),
                radii: shape.radii,
                aux0: [bounds[0] as f32, bounds[1] as f32, 0.0, 0.0],
                ..Instance::default()
            },
            [r.x, r.y, r.right(), r.bottom()],
        );
        self.composite(PassItem::Layer(pass, instance), instance);
    }

    /// An effect: drawn straight into the pass it's in, around its border box, clipped to the clip's bounds
    /// (not its rounded corners), and faded by the opacities around it as they are when its shapes are made.
    fn effect(&mut self, node: NodeId, shape: &RRect, scale: f32, call: &Arc<sprig_fx::effect::Call>) {
        if self.patch.is_some() {
            return;
        }
        self.pin_motions();
        let shape = host_shape(&self.xf(), shape);
        let parent = self.open.last().expect("the root pass is open").0;
        let bounds = host_bounds(
            &shape.outset(call.reach * scale),
            self.clip_bounds(),
            self.passes[parent].bounds,
        );
        let Some(bounds) = bounds else {
            self.bounds_through_transforms();
            return;
        };
        let index = self.hosts.len();
        self.grow_drawn(bounds.map(|v| v as f32));
        self.hosts.push(HostSlot {
            node,
            shape,
            bounds,
            pass: parent,
            cmd: self.records.len(),
            masked: false,
            effect: Some(EffectPart {
                call: call.clone(),
                scale,
                instances: 0..0,
            }),
        });
        self.passes[parent].items.push(PassItem::Effect(index));
    }

    /// The current clip's bounds in whole pixels inside the current pass, or `None` when they're empty.
    fn clip_pass_bounds(&self) -> Option<[i32; 4]> {
        let c = self.clip_bounds();
        let parent = self.passes[self.open.last().expect("the root pass is open").0].bounds;
        let b = [
            (c[0].floor().max(i32::MIN as f32) as i32).max(parent[0]),
            (c[1].floor().max(i32::MIN as f32) as i32).max(parent[1]),
            (c[2].ceil().min(i32::MAX as f32) as i32).min(parent[2]),
            (c[3].ceil().min(i32::MAX as f32) as i32).min(parent[3]),
        ];
        (b[2] > b[0] && b[3] > b[1]).then_some(b)
    }

    /// Opens a pass for a mask or what it masks, bounded by `bounds` (or an empty rectangle), and returns it.
    fn open_pass(&mut self, bounds: Option<[i32; 4]>) -> usize {
        let index = self.passes.len();
        let items = self.item_pool.pop().unwrap_or_default();
        self.passes.push(Pass {
            bounds: bounds.unwrap_or([0; 4]),
            items,
            composited: false,
            target: 0,
            offset: [0; 2],
        });
        self.open.push((index, 1.0, [0.0; 4], self.records.len()));
        index
    }

    /// Leaves the record a mask's drawing is in that ends the fades around it, if it's in one.
    fn end_mask_fade(&mut self) {
        let c = &self.clips[self.clip as usize];
        if c.flags & FADES != 0 && c.alpha == 0 {
            self.clip = c.parent;
        }
    }

    /// Ends the innermost mask's drawing, and opens a pass for what it masks, over the same rectangle.
    fn mask_content(&mut self) {
        if self.patch.is_some() || self.open.len() < 2 {
            return;
        }
        let Some(m) = self.masks.last_mut().filter(|m| !m.content) else {
            return;
        };
        m.content = true;
        let bounds = m.drawn;
        self.open.pop();
        self.bounds_through_transforms();
        let pass = self.open_pass(bounds);
        self.passes[pass].composited = bounds.is_some();
    }

    /// Closes what the innermost mask masks, and composites it through the mask.
    fn pop_mask(&mut self) {
        if self.patch.is_some() || self.open.len() < 2 {
            return;
        }
        let Some(m) = self.masks.pop() else { return };
        let (index, ..) = self.open.pop().expect("a pass is open");
        let Some(b) = m.drawn.filter(|_| m.content) else {
            return;
        };
        // The mask's texture and what it masks'.
        self.layer_texels += 2 * texels(b);
        let mask = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        // The composite isn't clipped: what it composites was, as it was drawn (as in cpu.rs).
        let saved = self.clip;
        self.clip = 0;
        let instance = self.hot.len() as u32;
        let rect = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        self.push(
            Instance {
                kind: MASKED,
                rect,
                aux0: mask,
                param: 1.0,
                flags: u32::from(m.luminance) | u32::from(m.inverted) << 1,
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.clip = saved;
        self.composite(PassItem::Masked(index, Some(m.pass), instance), instance);
    }

    /// Draws instance `instance`, which `push` just appended to the current pass's instance run, on its own,
    /// as `item`, with the textures it names bound. Returns whether it was drawn at all.
    fn composite(&mut self, item: PassItem, instance: u32) -> bool {
        let parent = self.open.last().expect("the root pass is open").0;
        let items = &mut self.passes[parent].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == instance + 1 => {
                r.end -= 1;
                if r.start == r.end {
                    items.pop();
                }
            }
            _ => return false,
        }
        items.push(item);
        true
    }

    /// Closes the innermost layer and composites it into its parent.
    fn pop_layer(&mut self) {
        let (index, opacity, drawn, cmd) = self.open.pop().expect("a layer is open");
        if is_empty(drawn) {
            return;
        }
        let parent_bounds = self.passes[self.open.last().expect("the root pass is open").0].bounds;
        // Inside a transform that moves, what it draws can be anywhere in its clips.
        let b = if self.in_motion() {
            match self.clip_pass_bounds() {
                Some(b) => b,
                None => return,
            }
        } else {
            [
                (drawn[0].floor() as i32).max(parent_bounds[0]),
                (drawn[1].floor() as i32).max(parent_bounds[1]),
                (drawn[2].ceil() as i32).min(parent_bounds[2]),
                (drawn[3].ceil() as i32).min(parent_bounds[3]),
            ]
        };
        if b[2] <= b[0] || b[3] <= b[1] {
            return;
        }
        self.passes[index].bounds = b;
        self.passes[index].composited = true;
        self.layer_texels += texels(b);
        // The composite isn't clipped: the layer's contents were, as they were drawn (as in cpu.rs).
        let saved = self.clip;
        self.clip = 0;
        let instance = self.hot.len() as u32;
        let rect = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        self.push(
            Instance {
                kind: LAYER,
                rect,
                param: opacity,
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.clip = saved;
        if !self.composite(PassItem::Layer(index, instance), instance) {
            return;
        }
        if let Some(r) = self.records.get_mut(cmd) {
            r.first = instance;
            r.count = 1;
        }
    }
}

/// A layer pass's page pixel at its target's top-left corner, and its target's size.
fn frame_of(pass: &Pass, targets: &[(u32, u32)]) -> ((f32, f32), (u32, u32)) {
    let [x0, y0, ..] = pass.bounds;
    let origin = (x0 as f32 - pass.offset[0] as f32, y0 as f32 - pass.offset[1] as f32);
    match pass.target.checked_sub(1).and_then(|t| targets.get(t)) {
        Some(&size) => (origin, size),
        None => (origin, pass.size()),
    }
}

/// Gives every composited pass but the root a texture and a place in it (see [`RenderCore::targets`]): those at
/// one depth share textures, packed a shelf at a time, tallest first, into no more than `max` pixels each way.
/// One with a canvas in it gets a texture of its own, as the host drawing in it may assume.
fn place_passes(
    passes: &mut [Pass],
    max: u32,
    depths: &mut Vec<u32>,
    order: &mut Vec<usize>,
    targets: &mut Vec<(u32, u32)>,
) {
    targets.clear();
    depths.clear();
    depths.resize(passes.len(), 0);
    // Children come after their parents.
    for p in 0..passes.len() {
        let d = depths[p] + 1;
        for item in &passes[p].items {
            match *item {
                PassItem::Layer(c, _) => depths[c] = d,
                PassItem::Masked(c, m, _) => {
                    depths[c] = d;
                    if let Some(m) = m {
                        depths[m] = d;
                    }
                }
                PassItem::Host(_) | PassItem::Effect(_) | PassItem::Instances(_) => {}
            }
        }
    }
    for pass in passes.iter_mut() {
        (pass.target, pass.offset) = (0, [0; 2]);
    }
    order.clear();
    order.extend((1..passes.len()).filter(|&i| passes[i].composited));
    order.sort_unstable_by_key(|&i| (depths[i], std::cmp::Reverse(passes[i].size().1), i));
    let own = |p: &Pass| p.items.iter().any(|item| matches!(item, PassItem::Host(_)));
    let mut at = 0;
    while at < order.len() {
        let depth = depths[order[at]];
        let end = order[at..]
            .iter()
            .position(|&i| depths[i] != depth)
            .map_or(order.len(), |n| at + n);
        // About square: as wide as the widest, or as the root of their area.
        let (mut widest, mut area) = (0, 0u64);
        for &i in &order[at..end] {
            if !own(&passes[i]) {
                let (w, h) = passes[i].size();
                widest = widest.max(w);
                area += u64::from(w) * u64::from(h);
            }
        }
        let width = ((area as f64).sqrt().ceil() as u32).max(widest).min(max);
        let (mut shared, mut x, mut y, mut shelf) = (0, 0, 0, 0);
        for &i in &order[at..end] {
            let (w, h) = passes[i].size();
            if own(&passes[i]) {
                targets.push((w, h));
                passes[i].target = targets.len();
                continue;
            }
            if x > 0 && x + w > width {
                (x, y, shelf) = (0, y + shelf, 0);
            }
            if shared == 0 || (y > 0 && y + h > max) {
                targets.push((0, 0));
                (shared, x, y, shelf) = (targets.len(), 0, 0, 0);
            }
            (passes[i].target, passes[i].offset) = (shared, [x, y]);
            (x, shelf) = (x + w, shelf.max(h));
            let size = &mut targets[shared - 1];
            *size = (size.0.max(x), size.1.max(y + shelf));
        }
        at = end;
    }
}

/// The whole page pixels a canvas of `shape` may draw, inside `clip` and the pass's `page`, or `None` when
/// that's nothing.
fn host_bounds(shape: &RRect, clip: Bounds, page: [i32; 4]) -> Option<[i32; 4]> {
    let r = shape.rect;
    let v = intersect([r.x, r.y, r.right(), r.bottom()], clip);
    let b = intersect_px(
        [
            v[0].floor() as i32,
            v[1].floor() as i32,
            v[2].ceil() as i32,
            v[3].ceil() as i32,
        ],
        page,
    );
    (b[2] > b[0] && b[3] > b[1]).then_some(b)
}

/// The alpha the fades around clip record `clip` multiply by, as their opacities are (not as their transitions
/// run).
fn static_fade(clips: &[ClipRecord], clip: u32) -> f32 {
    let mut a = 1.0;
    let mut k = clips.get(clip as usize).map_or(0, |c| c.alpha);
    while k != 0 && a > 0.0 {
        let Some(r) = clips.get(k as usize) else {
            break;
        };
        a *= r.rect[0].clamp(0.0, 1.0);
        k = clips.get(r.parent as usize).map_or(0, |c| c.alpha);
    }
    a
}

/// How many pixels whole bounds cover.
fn texels(b: [i32; 4]) -> u64 {
    u64::from((b[2] - b[0]).max(0) as u32) * u64::from((b[3] - b[1]).max(0) as u32)
}

fn intersect_px(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

#[cfg(test)]
mod tests;
