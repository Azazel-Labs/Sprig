//! Sprig's GPU renderer, on wgpu (native and WebGPU).
//!
//! A [`Renderer`] turns a [`DisplayList`] into compact instance records, one per fill, border, shadow or glyph,
//! and draws them as instanced quads whose fragment shader computes the same analytic coverage as the CPU
//! reference renderer ([`sprig_paint::cpu`]). Glyphs are rasterized once by the CPU reference's rasterizer into
//! an atlas texture, so text matches it pixel for pixel. Opacity layers render into textures sized to their
//! content and composite back.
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

use sprig_hash::{FastHasher, FastMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;

use sprig_paint::cpu::{
    GlyphMask, Image, Xf, blur_mask, clip_key, clip_mask, glyph_mask, host_shape, path_mask, round_px, snap_glyph,
    snap_path,
};
use sprig_paint::vector::{self, MaskKey};
use sprig_paint::{Brush, ClipPath, Cmd, Dash, DisplayList, GlyphPos, NodeId, Paint, RRect, Spread, Stop, Tile};
use sprig_style::transition::{AnimatedValue, Easing, StepPosition, Track};
use sprig_style::values::Color;
use sprig_text::{FontId, GlyphSource};

pub use wgpu;

const SHADER: &str = include_str!("paint.wgsl");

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
/// Side of the glyph atlas texture to start with; a page that doesn't fit doubles it, up to the device's limit.
const ATLAS_SIZE: u32 = 2048;
/// Stride of the per-pass uniforms (the minimum uniform offset alignment WebGPU guarantees).
const GLOBALS_STRIDE: u64 = 256;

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
/// bits, seconds from [`Renderer::track_base`]); `ease` the curve; `from` and `to` its ends, four packed colors
/// (a border's sides, or one color in the first) or an opacity's f32 bits. Record 0 holds the time, in `head[2]`.
/// They follow the cold records, in their buffer, so they're the same size (WebGPU guarantees only four storage
/// buffers to a shader).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct TrackRecord {
    head: [u32; 4],
    ease: [f32; 4],
    from: [u32; 4],
    to: [u32; 4],
}

impl TrackRecord {
    fn of(t: &Track, base: f64) -> TrackRecord {
        let value = |v: AnimatedValue| match v {
            AnimatedValue::Colors(c) => c.map(pack),
            AnimatedValue::Opacity(o) => [o.to_bits(), 0, 0, 0],
        };
        let (kind, steps, ease) = match t.easing {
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
        };
        TrackRecord {
            head: [kind, steps, ((t.start - base) as f32).to_bits(), t.duration.to_bits()],
            ease,
            from: value(t.from),
            to: value(t.to),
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
    _pad: [u32; 2],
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

/// Straight-alpha RGBA8, red in the low byte (WGSL's `unpack4x8unorm`). Each channel is rounded to the nearest
/// 255th (half to even) by adding 2^23, which leaves the rounded value in the low bits of the float: no cast, so
/// the four channels stay side by side in one register. A NaN is taken as 0.
#[inline]
#[expect(clippy::manual_clamp, reason = "`clamp` keeps a NaN, `max` makes it 0")]
fn pack(c: Color) -> u32 {
    // Each channel by hand: an array's `map` goes through machinery the optimizer doesn't always see through.
    let byte = |v: f32| (v.max(0.0).min(1.0) * 255.0 + 8_388_608.0).to_bits() & 0xff;
    byte(c.r) | (byte(c.g) << 8) | (byte(c.b) << 16) | (byte(c.a) << 24)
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

/// Where one display-list command's instances went, so [`Renderer::patch`] can rewrite them.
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
    /// instances, but for their color, moved by as many pixels as its origin moved.
    key: u64,
    at: [f32; 2],
    /// A glyph run's instances from `first` when it placed them all at once, built afresh (through no transform, or one that only moves), or
    /// [`NOT_WHOLE`]: a full build moves those of a run that only moved.
    whole: u32,
}

/// [`CmdRecord::whole`] for any command but a glyph run placed whole.
const NOT_WHOLE: u32 = u32::MAX;

/// What a glyph run's instances are made from, besides its color and where it is: its font, size, skew and
/// glyphs, placed from its origin (see [`snap_glyph_at`](sprig_paint::cpu::snap_glyph_at)).
/// The record of a bare glyph in `slot` at `(ox, oy)`, its snapped origin, under the clip and transform in
/// `head`, widening `bounds` to hold it.
#[inline(always)]
fn bare_glyph((ox, oy): (f32, f32), slot: AtlasSlot, (clip, transform): (u32, u32), bounds: &mut Bounds) -> Hot {
    let (x, y) = (ox + slot.x as f32, oy + slot.y as f32);
    let (w, h) = (slot.w as f32, slot.h as f32);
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
        more: slot.u | slot.v << 16,
    }
}

/// Writes the glyphs from the start of a run that its face's `pages` have slots for already into `out`, from
/// its start, as [`Build::direct_glyph`] would each, snapped from the run's rounded origin `(rx, ry)`. Stops at
/// the first glyph without a slot, or when `out` is full; a glyph with nothing to draw takes no record. Returns
/// how many glyphs it took and how many records it wrote.
///
/// A loop of its own, away from [`Build::cmd`]'s many locals, so what it carries from glyph to glyph stays in
/// registers.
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
    for g in glyphs {
        let (sx, sy, sub) = snap_glyph(g.x, g.y);
        let Some(Some(page)) = pages.get(g.glyph as usize / DENSE) else {
            break;
        };
        let Some(known) = page[g.glyph as usize % DENSE * 4 + usize::from(sub & 3)] else {
            break;
        };
        let Some(slot) = known else {
            taken += 1;
            continue;
        };
        let Some(record) = out.get_mut(wrote) else { break };
        *record = bare_glyph((sx + rx, sy + ry), slot, head, &mut b);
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
    h.finish()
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

/// One drawing pass: the root target, an opacity layer's texture, or a masked canvas's texture.
#[derive(Debug)]
struct Pass {
    /// The page pixels this pass covers, whole: x0, y0, x1, y1.
    bounds: [i32; 4],
    /// What it draws, in order.
    items: Vec<PassItem>,
    /// The pool texture a layer renders into.
    texture: Option<usize>,
    /// Whether anything draws this pass: false for a layer that turned out empty.
    composited: bool,
    /// For what a mask masks: its texture and the mask's, bound together for the composite.
    bind: Option<wgpu::BindGroup>,
}

#[derive(Debug)]
enum PassItem {
    Instances(Range<u32>),
    /// The composite of a child layer or masked canvas: its pass index, and its compositing instance.
    Layer(usize, u32),
    /// The composite of what a mask masks: its pass, the mask's pass (none when the mask drew nothing), and the
    /// compositing instance.
    Masked(usize, Option<usize>, u32),
    /// Where the host draws: an index into the hosts.
    Host(usize),
}

/// A `canvas` element's slot, where the host draws.
#[derive(Clone, Debug)]
struct HostSlot {
    node: NodeId,
    shape: RRect,
    /// The whole page pixels it may draw: x0, y0, x1, y1.
    bounds: [i32; 4],
    /// The pass it draws in: its own when masked, else the one it's in.
    pass: usize,
    /// Its display-list command.
    cmd: usize,
    /// Whether it draws into a texture of its own, composited with its rounded shape and clips.
    masked: bool,
}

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

/// A layer texture, reused across frames.
struct PoolTexture {
    size: (u32, u32),
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    in_use: bool,
}

/// Where a glyph's mask is in the atlas.
#[derive(Clone, Copy)]
struct AtlasSlot {
    /// Top-left texel in the atlas.
    u: u32,
    v: u32,
    /// The mask's offset from the snapped origin, and size.
    x: i32,
    y: i32,
    w: u32,
    h: u32,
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

struct Atlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Its side, in texels.
    size: u32,
    slots: FastMap<GlyphKey, Option<AtlasSlot>>,
    /// The glyphs last looked up, in a slot each by their glyph, subpixel offset and size, ahead of `slots`: a
    /// run of text asks for the same few again and again.
    recent: Box<[Option<Recent>; RECENT]>,
    /// The faces runs have drawn in since the atlas was last emptied, each with its index in `dense`.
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
    /// The shelf being filled: its top, height, and the next free x.
    shelf_y: u32,
    shelf_h: u32,
    next_x: u32,
    /// How many times it's been emptied: a slot found in one epoch is good until the next.
    epoch: u32,
}

impl Atlas {
    fn new(device: &wgpu::Device) -> Atlas {
        Atlas::sized(device, ATLAS_SIZE)
    }

    fn sized(device: &wgpu::Device, size: u32) -> Atlas {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprig glyph atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Atlas {
            texture,
            view,
            size,
            slots: FastMap::default(),
            recent: Box::new([None; RECENT]),
            faces: FastMap::default(),
            last_face: None,
            dense: Vec::new(),
            paths: FastMap::default(),
            recent_paths: [None; RECENT_PATHS],
            next_recent_path: 0,
            shelf_y: 0,
            shelf_h: 0,
            next_x: 0,
            epoch: 0,
        }
    }

    /// Replaces it, empty, with one twice the size, when the device allows that. Returns whether it did.
    fn grow(&mut self, device: &wgpu::Device) -> bool {
        let size = self.size * 2;
        if size > device.limits().max_texture_dimension_2d {
            return false;
        }
        let Atlas {
            slots,
            paths,
            epoch,
            faces,
            dense,
            ..
        } = std::mem::replace(self, Atlas::sized(device, size));
        // The maps keep their memory.
        (self.slots, self.paths, self.epoch, self.faces, self.dense) = (slots, paths, epoch, faces, dense);
        self.clear();
        true
    }

    /// How many rows its shelves fill.
    fn used(&self) -> u32 {
        self.shelf_y + self.shelf_h
    }

    fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.slots.clear();
        self.recent.fill(None);
        self.faces.clear();
        self.last_face = None;
        self.paths.clear();
        self.recent_paths = [None; RECENT_PATHS];
        self.shelf_y = 0;
        self.shelf_h = 0;
        self.next_x = 0;
    }

    /// Places a `w` by `h` mask with a texel of padding, or `None` when the atlas is full.
    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (pw, ph) = (w + 1, h + 1);
        if pw > self.size || ph > self.size {
            return None;
        }
        if self.next_x + pw > self.size {
            self.shelf_y += self.shelf_h;
            self.shelf_h = 0;
            self.next_x = 0;
        }
        if self.shelf_y + ph > self.size {
            return None;
        }
        let at = (self.next_x, self.shelf_y);
        self.next_x += pw;
        self.shelf_h = self.shelf_h.max(ph);
        Some(at)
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
        queue: &wgpu::Queue,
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
            return self.glyph(queue, engine, font, glyph, size, style, sub);
        }
        if let Some(Some(p)) = self.dense[face].get(page)
            && let Some(slot) = p[at]
        {
            return Ok(slot);
        }
        let slot = self.glyph(queue, engine, font, glyph, size, style, sub)?;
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
        queue: &wgpu::Queue,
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
                let slot = self.upload(queue, &mask)?;
                self.slots.insert(key, slot);
                slot
            }
        };
        self.recent[at] = Some((key, slot));
        Ok(slot)
    }

    /// The slot of a path's mask, rasterizing and uploading it the first time. `Err` when the atlas is full.
    fn path(
        &mut self,
        queue: &wgpu::Queue,
        path: &vector::Path,
        t: &vector::Transform,
        style: &vector::PathStyle,
        sub: [u8; 2],
    ) -> Result<Option<AtlasSlot>, ()> {
        let key = vector::mask_key(path, t, sub, style);
        if let Some(&(_, slot)) = self.recent_paths.iter().flatten().find(|(k, _)| *k == key) {
            return Ok(slot);
        }
        let slot = match self.paths.get(&key) {
            Some(&slot) => slot,
            None => {
                let slot = self.upload(queue, &path_mask(path, t, style, sub))?;
                self.paths.insert(key, slot);
                slot
            }
        };
        self.recent_paths[self.next_recent_path] = Some((key, slot));
        self.next_recent_path = (self.next_recent_path + 1) % RECENT_PATHS;
        Ok(slot)
    }

    /// The slot of a clip path's mask, as [`Atlas::path`].
    fn clip(&mut self, queue: &wgpu::Queue, clip: &ClipPath, sub: [u8; 2]) -> Result<Option<AtlasSlot>, ()> {
        let key = clip_key(clip, sub);
        if let Some(slot) = self.paths.get(&key) {
            return Ok(*slot);
        }
        let slot = self.upload(queue, &clip_mask(clip, sub))?;
        self.paths.insert(key, slot);
        Ok(slot)
    }

    /// Puts a mask in the atlas: `None` if it covers nothing, `Err` when the atlas is full.
    fn upload(&mut self, queue: &wgpu::Queue, mask: &GlyphMask) -> Result<Option<AtlasSlot>, ()> {
        if mask.w == 0 || mask.h == 0 || mask.cov.iter().all(|&c| c <= 0.0) {
            return Ok(None);
        }
        let (w, h) = (mask.w as u32, mask.h as u32);
        let (u, v) = self.allocate(w, h).ok_or(())?;
        let bytes: Vec<u8> = mask
            .cov
            .iter()
            .map(|&c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: u, y: v, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        Ok(Some(AtlasSlot {
            u,
            v,
            x: mask.x,
            y: mask.y,
            w,
            h,
        }))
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

    /// Writes `data` at the start, growing the buffer first if it's too small. Returns whether it was
    /// replaced (so bind groups that use it must be made again).
    fn write(&mut self, device: &wgpu::Device, up: &mut Uploads, data: &[u8]) -> bool {
        let grew = self.fit(device, data.len());
        up.write(&self.buffer, 0, data);
        grew
    }

    /// Makes room for `len` bytes, replacing the buffer with a bigger one if it's too small. Returns whether it
    /// was replaced (so bind groups that use it must be made again).
    fn fit(&mut self, device: &wgpu::Device, len: usize) -> bool {
        let needed = (len as u64).max(16);
        let grew = needed > self.capacity;
        if grew {
            self.capacity = needed.next_power_of_two();
            self.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: self.capacity,
                usage: self.usage,
                mapped_at_creation: false,
            });
        }
        grew
    }
}

/// Buffer writes staged in memory kept from frame to frame, copied over at the start of the next render. A
/// write straight to the queue stages through a buffer of its own, new every time.
struct Uploads {
    belt: wgpu::util::StagingBelt,
    copies: Vec<Copy>,
}

/// A staged write: `size` bytes from `at` in a staging buffer to `offset` in `to`.
struct Copy {
    from: wgpu::Buffer,
    at: u64,
    to: wgpu::Buffer,
    offset: u64,
    size: u64,
}

impl Uploads {
    /// The memory staging grows in.
    const CHUNK: u64 = 256 * 1024;

    fn new(device: &wgpu::Device) -> Uploads {
        Uploads {
            belt: wgpu::util::StagingBelt::new(device.clone(), Self::CHUNK),
            copies: Vec::new(),
        }
    }

    /// Stages `data` to land at `offset` in `buffer`. Both are multiples of four bytes.
    fn write(&mut self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        let Some(size) = wgpu::BufferSize::new(data.len() as u64) else {
            return;
        };
        let slice = self.belt.allocate(size, wgpu::BufferSize::MIN);
        slice
            .get_mapped_range_mut()
            .expect("staging is mapped")
            .copy_from_slice(data);
        self.copies.push(Copy {
            from: slice.buffer().clone(),
            at: slice.offset(),
            to: buffer.clone(),
            offset,
            size: size.get(),
        });
    }

    /// Stages each `(buffer, data)` to land at the start of its buffer, all in one piece of staging memory: one
    /// staging buffer for a frame whose writes outgrow a chunk (a first frame's, say), not one for each. Each
    /// `data` is a multiple of four bytes long.
    fn write_all(&mut self, writes: &[(&wgpu::Buffer, &[u8])]) {
        let total: usize = writes.iter().map(|(_, data)| data.len()).sum();
        let Some(size) = wgpu::BufferSize::new(total as u64) else {
            return;
        };
        let slice = self.belt.allocate(size, wgpu::BufferSize::MIN);
        let (from, start) = (slice.buffer().clone(), slice.offset());
        let mut view = slice.get_mapped_range_mut().expect("staging is mapped");
        let mut at = 0;
        for &(to, data) in writes {
            if data.is_empty() {
                continue;
            }
            view.slice(at..at + data.len()).copy_from_slice(data);
            self.copies.push(Copy {
                from: from.clone(),
                at: start + at as u64,
                to: to.clone(),
                offset: 0,
                size: data.len() as u64,
            });
            at += data.len();
        }
    }

    /// Records the copies staged into `encoder`; their memory comes back once it's submitted and the GPU is
    /// done with it.
    fn record(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.copies.is_empty() {
            return;
        }
        for c in self.copies.drain(..) {
            encoder.copy_buffer_to_buffer(&c.from, c.at, &c.to, c.offset, c.size);
        }
        self.belt.finish_and_recall_on_submit(encoder);
    }
}

/// Draws Sprig display lists with wgpu.
pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    /// The target format, which layers and canvas textures share.
    format: wgpu::TextureFormat,
    layout0: wgpu::BindGroupLayout,
    layout1: wgpu::BindGroupLayout,
    instances: GpuBuffer,
    /// Each instance's color, as the shader reads it.
    colors: GpuBuffer,
    /// The rest of each instance that isn't a glyph.
    colds: GpuBuffer,
    clips: GpuBuffer,
    stops: GpuBuffer,
    xforms: GpuBuffer,
    globals: GpuBuffer,
    uploads: Uploads,
    bind0: Option<wgpu::BindGroup>,
    /// Bound at group 1 when nothing samples a layer.
    no_layer: wgpu::BindGroup,
    /// A 1 by 1 texture, for the bindings nothing samples.
    empty_view: wgpu::TextureView,
    atlas: Atlas,
    pool: Vec<PoolTexture>,
    passes: Vec<Pass>,
    hosts: Vec<HostSlot>,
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
    /// The per-pass uniforms last uploaded, kept for their room.
    cpu_globals: Vec<u8>,
    /// By command, whether it's been patched since the display list last changed length: text that changed
    /// once (a counter, a clock) likely changes again, so the next full build gives its glyph runs more room.
    changing: Vec<bool>,
    /// How many gradient stops the last full upload had: patches append, so they're bounded by it.
    prepared_stops: usize,
    /// Bytes written to GPU buffers by the last prepare or patch.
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
    /// The root target's size and the page pixel at its top-left corner, when set with
    /// [`Renderer::set_view`]; otherwise the target is the page's size, at the origin.
    view: Option<((u32, u32), (f32, f32))>,
    /// The transitions uploaded, their records (in the cold records' buffer, after them, from record
    /// `track_at`), the time they're drawn at, and the time their records count from (an f32 from there keeps its
    /// precision however long the page has been open).
    cpu_tracks: Vec<Track>,
    track_at: u32,
    track_records: Vec<TrackRecord>,
    track_time: f64,
    track_base: f64,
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
                        min_binding_size: wgpu::BufferSize::new(size_of::<Globals>() as u64),
                    },
                    count: None,
                },
                storage(1),
                storage(2),
                texture(3),
                storage(4),
                storage(5),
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
        let pipeline = |format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("sprig paint"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Hot>() as u64,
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
            })
        };
        let pipeline = pipeline(format);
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
        Renderer {
            pipeline,
            format,
            instances: GpuBuffer::new(device, "sprig instances", wgpu::BufferUsages::VERTEX, 64 * 1024),
            colors: GpuBuffer::new(device, "sprig colors", wgpu::BufferUsages::VERTEX, 4 * 1024),
            colds: GpuBuffer::new(device, "sprig cold records", wgpu::BufferUsages::STORAGE, 16 * 1024),
            clips: GpuBuffer::new(device, "sprig clips", wgpu::BufferUsages::STORAGE, 4 * 1024),
            stops: GpuBuffer::new(device, "sprig stops", wgpu::BufferUsages::STORAGE, 1024),
            xforms: GpuBuffer::new(device, "sprig transforms", wgpu::BufferUsages::STORAGE, 1024),
            globals: GpuBuffer::new(device, "sprig globals", wgpu::BufferUsages::UNIFORM, 4 * GLOBALS_STRIDE),
            uploads: Uploads::new(device),
            layout0,
            layout1,
            bind0: None,
            no_layer,
            empty_view,
            atlas: Atlas::new(device),
            pool: Vec::new(),
            passes: Vec::new(),
            hosts: Vec::new(),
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
            cpu_globals: Vec::new(),
            changing: Vec::new(),
            prepared_stops: 0,
            uploaded: 0,
            patch_writes: Vec::new(),
            patch_colors: Vec::new(),
            patch_colds: Vec::new(),
            patch_visit: Vec::new(),
            patch_clips: Vec::new(),
            view: None,
            cpu_tracks: Vec::new(),
            track_at: 0,
            track_records: Vec::new(),
            track_time: 0.0,
            track_base: 0.0,
        }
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
        self.build(device, queue, list, engine);
    }

    fn build(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, list: &DisplayList, engine: &mut dyn GlyphSource) {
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
        };
        let mut built = Build::run(list, &mut self.atlas, queue, engine, &self.changing, spare);
        let mut grown = false;
        if built.full {
            // The atlas filled up: start it again with only this list's masks, in a bigger one when they don't fit
            // even then. What doesn't fit in the biggest the device allows is left out.
            self.atlas.clear();
            built = Build::run(list, &mut self.atlas, queue, engine, &self.changing, built.spare());
        }
        // One more than half full grows too, so the masks of the next frames of an animation fit beside these and
        // a patch doesn't have to start over.
        while (built.full || self.atlas.used() > self.atlas.size / 2) && self.atlas.grow(device) {
            grown = true;
            built = Build::run(list, &mut self.atlas, queue, engine, &self.changing, built.spare());
        }
        let Build {
            hot,
            colors,
            colds,
            clips,
            stops,
            xforms,
            xf_info,
            mut passes,
            records,
            hosts,
            prev,
            full,
            ..
        } = built;
        (self.back_hot, self.back_records) = (prev.hot, prev.records);
        self.hot_epoch = (!full).then_some(self.atlas.epoch);

        // Layer textures, sized to what each layer covers.
        for t in &mut self.pool {
            t.in_use = false;
        }
        for pass in passes.iter_mut().skip(1).filter(|p| p.composited) {
            let [x0, y0, x1, y1] = pass.bounds;
            let size = ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
            pass.texture = Some(self.pool_texture(device, size));
        }
        // What a mask masks samples its own texture and the mask's.
        for p in 0..passes.len() {
            for k in 0..passes[p].items.len() {
                let PassItem::Masked(content, mask, _) = passes[p].items[k] else {
                    continue;
                };
                let Some(t) = passes[content].texture else { continue };
                let mask = match mask.and_then(|m| passes[m].texture) {
                    Some(m) => &self.pool[m].view,
                    None => &self.empty_view,
                };
                passes[content].bind = Some(self.layer_bind(device, &self.pool[t].view, mask));
            }
        }

        // The transitions' records follow the cold records.
        self.track_at = colds.len() as u32;
        let track_bytes = self.make_track_records(list);
        // Per-pass uniforms: the pass's size and origin, and where the transitions are.
        let mut globals = std::mem::take(&mut self.cpu_globals);
        globals.clear();
        globals.resize(passes.len() * GLOBALS_STRIDE as usize, 0);
        for (i, pass) in passes.iter().enumerate() {
            let [x0, y0, x1, y1] = pass.bounds;
            let g = if i == 0 {
                self.root_globals(list)
            } else {
                Globals {
                    size: [(x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32],
                    origin: [x0 as f32, y0 as f32],
                    tracks: self.track_at,
                    pad: [0; 3],
                }
            };
            let at = i * GLOBALS_STRIDE as usize;
            globals[at..at + size_of::<Globals>()].copy_from_slice(bytemuck::bytes_of(&g));
        }
        let writes: [&[u8]; 7] = [
            bytemuck::cast_slice(&hot),
            bytemuck::cast_slice(&colors),
            bytemuck::cast_slice(&colds),
            bytemuck::cast_slice(&clips),
            bytemuck::cast_slice(&stops),
            bytemuck::cast_slice(&xforms),
            &globals,
        ];
        let mut rebind = false;
        let buffers = [
            &mut self.instances,
            &mut self.colors,
            &mut self.colds,
            &mut self.clips,
            &mut self.stops,
            &mut self.xforms,
            &mut self.globals,
        ];
        // The instances' and colors' buffers are bound per draw, not in the bind group.
        for (i, (buffer, data)) in buffers.into_iter().zip(writes).enumerate() {
            let grew = buffer.fit(device, data.len() + if i == 2 { track_bytes } else { 0 });
            rebind |= grew && i >= 2;
        }
        self.uploads.write_all(&[
            (&self.instances.buffer, writes[0]),
            (&self.colors.buffer, writes[1]),
            (&self.colds.buffer, writes[2]),
            (&self.clips.buffer, writes[3]),
            (&self.stops.buffer, writes[4]),
            (&self.xforms.buffer, writes[5]),
            (&self.globals.buffer, writes[6]),
        ]);
        self.uploads.write(
            &self.colds.buffer,
            u64::from(self.track_at) * size_of::<Cold>() as u64,
            bytemuck::cast_slice(&self.track_records),
        );
        if rebind || grown || self.bind0.is_none() {
            self.bind(device);
        }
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
        self.cpu_hot = hot;
        self.cpu_colors = colors;
        self.cpu_colds = colds;
        self.cpu_clips = clips;
        self.cpu_stops = stops;
        self.cpu_xforms = xforms;
        self.xf_deep.clear();
        self.xf_deep
            .extend((0..xf_info.len() as u32).filter(|&k| !xf_info[k as usize].relative));
        self.xf_info = xf_info;
        self.records = records;
        self.cpu_globals = globals;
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
        let patched = self.try_patch(device, queue, list, ranges, engine);
        if !patched {
            self.build(device, queue, list, engine);
        }
        patched
    }

    fn try_patch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        list: &DisplayList,
        ranges: &[Range<usize>],
        engine: &mut dyn GlyphSource,
    ) -> bool {
        if self.bind0.is_none() || self.records.len() != list.cmds.len() {
            return false;
        }
        // Other transitions are written over the old, after the cold records: more than the buffer has room for
        // are uploaded with them.
        let retrack = self.cpu_tracks != list.tracks;
        let room = self.colds.capacity / size_of::<Cold>() as u64;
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
            clip: 0,
            xform: 0,
            full: false,
            records: Vec::new(),
            patch: Some(Patch::default()),
            roomy: false,
            prev: Prev::default(),
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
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
                                | Cmd::PushMask { .. }
                                | Cmd::PushTransform(_)
                                | Cmd::Host { .. }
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
                    let record = b.mask_clip(c, &mut self.atlas, queue);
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
                Cmd::PushLayer { opacity } => {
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
                Cmd::PushTransform(t) => {
                    // Everything inside refers to its record: rewriting that moves it all. One that's relative
                    // stays so only while it only moves.
                    let k = rec.first as usize;
                    match b.xf_info.get_mut(k) {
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
                _ => {}
            }
            // A glyph run that only changed color (a theme, a hover) keeps its instances and takes the new color.
            // Inside a mask clip that changed, it's culled against the clip's new bounds again.
            let mut key = 0;
            let mut at = [0.0; 2];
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
                key = glyph_key(*font, *size, [*skew, *blur], list.run(*glyphs));
                at = run_at(*origin);
                if key == rec.key && at == rec.at && closes.is_none() {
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
                    } else if recolored {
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
                changed: matches!(cmd, Cmd::Glyphs { .. }) && (key != rec.key || at != rec.at),
                recolored: false,
            });
            if self.changing.len() < list.cmds.len() {
                self.changing.resize(list.cmds.len(), false);
            }
            self.changing[i] = true;
            b.cmd(cmd, &list.glyphs, &mut self.atlas, queue, engine);
            let patch = b.patch.expect("patching");
            // Fewer instances than it has room for is fine (the rest draw nothing); more isn't.
            if b.full || !patch.fits {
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
            // What draws the same is left as it is on the GPU; what's only another color has its colors written.
            if rec.count > 0 && changed {
                writes.push(rec.first..rec.first + rec.count);
            } else if rec.count > 0 && patch.recolored {
                recolors.push(rec.first..rec.first + rec.count);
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
                let record = &self.cpu_clips[k];
                self.uploads.write(
                    &self.clips.buffer,
                    (k * size_of::<ClipRecord>()) as u64,
                    bytemuck::bytes_of(record),
                );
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
                let (Some(rec), Some(Cmd::Host { shape, .. })) = (self.records.get(h.cmd), list.cmds.get(h.cmd)) else {
                    ok = false;
                    break;
                };
                if (rec.xform as usize) < xforms_from {
                    continue;
                }
                let shape = host_shape(&xf_at(&self.xf_info, rec.xform as usize), shape);
                if shape == h.shape {
                    continue;
                }
                let page = self.passes[rec.pass as usize].bounds;
                match host_bounds(&shape, self.cpu_clips[rec.clip as usize].bounds, page) {
                    Some(bounds) if !h.masked && shape.is_rect() => {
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
        // Instances written whole have their colors written too.
        recolors.extend_from_slice(&writes);
        merge_ranges(&mut recolors, COLOR_GAP);
        merge_ranges(&mut colds_written, COLD_GAP);
        self.uploaded = clips_written as u64;
        for r in writes.iter().cloned() {
            let data = &self.cpu_hot[r.start as usize..r.end as usize];
            self.uploads.write(
                &self.instances.buffer,
                r.start as u64 * size_of::<Hot>() as u64,
                bytemuck::cast_slice(data),
            );
            self.uploaded += size_of_val(data) as u64;
        }
        for r in recolors.iter().cloned() {
            let data = &self.cpu_colors[r.start as usize..r.end as usize];
            self.uploads.write(
                &self.colors.buffer,
                r.start as u64 * size_of::<u32>() as u64,
                bytemuck::cast_slice(data),
            );
            self.uploaded += size_of_val(data) as u64;
        }
        for r in colds_written.iter().cloned() {
            let data = &self.cpu_colds[r.start as usize..r.end as usize];
            self.uploads.write(
                &self.colds.buffer,
                r.start as u64 * size_of::<Cold>() as u64,
                bytemuck::cast_slice(data),
            );
            self.uploaded += size_of_val(data) as u64;
        }
        self.patch_colors = recolors;
        self.patch_writes = writes;
        self.patch_colds = colds_written;
        if self.cpu_stops.len() > self.prepared_stops {
            self.uploaded += size_of_val(self.cpu_stops.as_slice()) as u64;
        }
        if written_from < written_to {
            let data = &self.cpu_xforms[written_from..written_to];
            self.uploads.write(
                &self.xforms.buffer,
                (written_from * size_of::<XformRecord>()) as u64,
                bytemuck::cast_slice(data),
            );
            self.uploaded += size_of_val(data) as u64;
        }
        if self.cpu_stops.len() > self.prepared_stops
            && self
                .stops
                .write(device, &mut self.uploads, bytemuck::cast_slice(&self.cpu_stops))
        {
            self.bind(device);
        }
        if retrack {
            let bytes = self.make_track_records(list);
            self.uploads.write(
                &self.colds.buffer,
                u64::from(self.track_at) * size_of::<Cold>() as u64,
                bytemuck::cast_slice(&self.track_records),
            );
            self.uploaded += bytes as u64;
        } else {
            self.set_time(list.time);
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
                self.uploads.write(&self.globals.buffer, 0, bytemuck::bytes_of(&g));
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
        self.track_records
            .extend(list.tracks.iter().map(|t| TrackRecord::of(t, base)));
        size_of_val(self.track_records.as_slice())
    }

    /// Sets the time transitions are drawn at, in seconds on the document's clock ([`DisplayList::time`]): a
    /// write of four bytes, with nothing else uploaded. A host calls it each frame a transition runs, when the
    /// display list didn't change (prepare and patch take the time from the list).
    pub fn set_time(&mut self, seconds: f64) {
        if seconds == self.track_time || self.cpu_tracks.is_empty() {
            self.track_time = seconds;
            return;
        }
        self.track_time = seconds;
        let time = ((seconds - self.track_base) as f32).to_bits();
        let at = u64::from(self.track_at) * size_of::<Cold>() as u64 + 8;
        self.uploads.write(&self.colds.buffer, at, bytemuck::bytes_of(&time));
    }

    /// Bytes the last [`Renderer::prepare`] or [`Renderer::patch`] wrote to GPU buffers (not counting glyphs
    /// added to the atlas).
    pub fn uploaded(&self) -> u64 {
        self.uploaded
    }

    /// Makes the bind group of the paint buffers and the atlas again, after a buffer was replaced.
    fn bind(&mut self, device: &wgpu::Device) {
        {
            self.bind0 = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sprig paint"),
                layout: &self.layout0,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.globals.buffer,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<Globals>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.clips.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.stops.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&self.atlas.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.xforms.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.colds.buffer.as_entire_binding(),
                    },
                ],
            }));
        }
    }

    /// Sets the size of the target [`Renderer::render`] draws into and the page pixel at its top-left corner.
    /// It's one small write: scrolling and resizing the target don't need a new [`Renderer::prepare`].
    pub fn set_view(&mut self, size: (u32, u32), origin: (f32, f32)) {
        self.view = Some((size, origin));
        if self.bind0.is_some() {
            let g = Globals {
                size: [size.0.max(1) as f32, size.1.max(1) as f32],
                origin: [origin.0, origin.1],
                tracks: self.track_at,
                pad: [0; 3],
            };
            self.uploads.write(&self.globals.buffer, 0, bytemuck::bytes_of(&g));
        }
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

    fn pool_texture(&mut self, device: &wgpu::Device, size: (u32, u32)) -> usize {
        if let Some(i) = self.pool.iter().position(|t| !t.in_use && t.size == size) {
            self.pool[i].in_use = true;
            return i;
        }
        // Textures nothing used this frame make room for the new one.
        self.pool.retain(|t| t.in_use);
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
            // Copies too, so a host can fill a canvas with a copy.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.layer_bind(device, &view, &self.empty_view);
        self.pool.push(PoolTexture {
            size,
            view,
            bind_group,
            in_use: true,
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
        self.uploads.record(encoder);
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

    /// The page pixel at the top-left corner of pass `i`'s target, and the target's size.
    fn pass_frame(&self, i: usize) -> ((f32, f32), (u32, u32)) {
        let [x0, y0, x1, y1] = self.passes[i].bounds;
        if i > 0 {
            return (
                (x0 as f32, y0 as f32),
                ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32),
            );
        }
        match self.view {
            Some((size, origin)) => (origin, (size.0.max(1), size.1.max(1))),
            None => ((0.0, 0.0), (x1.max(1) as u32, y1.max(1) as u32)),
        }
    }

    fn draw(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        mut host: Option<&mut HostFn<'_>>,
    ) {
        self.uploads.record(encoder);
        let Some(bind0) = &self.bind0 else { return };
        // Children have higher indices than their parents, so drawing from the last pass to the first
        // finishes every layer before the pass that composites it.
        for (i, pass) in self.passes.iter().enumerate().rev() {
            let (view, clear) = match pass.texture {
                Some(t) => (&self.pool[t].view, wgpu::Color::TRANSPARENT),
                None if i > 0 => continue,
                None => {
                    let c = self.canvas;
                    let clear = wgpu::Color {
                        r: f64::from(c.r * c.a),
                        g: f64::from(c.g * c.a),
                        b: f64::from(c.b * c.a),
                        a: f64::from(c.a),
                    };
                    (target, clear)
                }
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
                rp.set_bind_group(0, bind0, &[(i as u64 * GLOBALS_STRIDE) as u32]);
                rp.set_bind_group(1, &self.no_layer, &[]);
                rp.set_vertex_buffer(0, self.instances.buffer.slice(..));
                rp.set_vertex_buffer(1, self.colors.buffer.slice(..));
                rp
            };
            let mut rp = Some(begin(encoder, wgpu::LoadOp::Clear(clear)));
            for item in &pass.items {
                match item {
                    PassItem::Instances(range) => {
                        let rp = rp.get_or_insert_with(|| begin(encoder, wgpu::LoadOp::Load));
                        rp.draw(0..4, range.clone());
                    }
                    PassItem::Layer(child, instance) => {
                        let Some(t) = self.passes[*child].texture else { continue };
                        let rp = rp.get_or_insert_with(|| begin(encoder, wgpu::LoadOp::Load));
                        rp.set_bind_group(1, &self.pool[t].bind_group, &[]);
                        rp.draw(0..4, *instance..*instance + 1);
                        rp.set_bind_group(1, &self.no_layer, &[]);
                    }
                    PassItem::Masked(content, _, instance) => {
                        let Some(bind) = &self.passes[*content].bind else {
                            continue;
                        };
                        let rp = rp.get_or_insert_with(|| begin(encoder, wgpu::LoadOp::Load));
                        rp.set_bind_group(1, bind, &[]);
                        rp.draw(0..4, *instance..*instance + 1);
                        rp.set_bind_group(1, &self.no_layer, &[]);
                    }
                    PassItem::Host(h) => {
                        let Some(host) = host.as_mut() else { continue };
                        let slot = &self.hosts[*h];
                        let (origin, size) = self.pass_frame(i);
                        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
                        let [x0, y0, x1, y1] = slot.bounds;
                        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
                        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
                        if sx1 <= sx0 || sy1 <= sy0 {
                            continue;
                        }
                        // The host's passes go between Sprig's.
                        drop(rp.take());
                        let r = slot.shape.rect;
                        host(
                            &HostDraw {
                                node: slot.node,
                                target: view,
                                target_size: size,
                                origin,
                                rect: [r.x - origin.0, r.y - origin.1, r.w, r.h],
                                radii: slot.shape.radii,
                                scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
                            },
                            encoder,
                        );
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
        let saved = self.view.take();
        self.prepare(device, queue, list, engine);
        self.view = saved;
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
    clip: u32,
    /// The transform open.
    xform: u32,
    full: bool,
    /// Parallel to the display list's commands.
    records: Vec<CmdRecord>,
    /// When patching: where the command's instances go, and nothing else is recorded.
    patch: Option<Patch>,
    /// Whether the command being built has changed before (see `Renderer::changing`).
    roomy: bool,
    /// What was uploaded before, for glyph runs that only moved.
    prev: Prev,
    /// The command being built, and when it's a glyph run built afresh, its key and whether it was placed whole
    /// (see [`CmdRecord`]).
    index: usize,
    run_key: u64,
    run_whole: u32,
}

/// The instances and records last uploaded, and the atlas epoch their glyphs are from, if all are: a full build
/// moves a glyph run's instances from there when the run only moved by whole pixels.
#[derive(Default)]
struct Prev {
    hot: Vec<Hot>,
    records: Vec<CmdRecord>,
    epoch: Option<u32>,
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
}

/// The instances a patched command is drawn into, in place: `at` up to `end`, which it doesn't `fit` when it
/// draws more, or (in a pass with a texture of its own) outside `within`, that texture's bounds. Whether one of
/// them `changed` from what it was, or only `recolored`.
#[derive(Clone, Copy, Default)]
struct Patch {
    at: usize,
    end: usize,
    within: Option<[f32; 4]>,
    fits: bool,
    changed: bool,
    recolored: bool,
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
        queue: &wgpu::Queue,
        engine: &mut dyn GlyphSource,
        changing: &[bool],
        spare: Spare,
    ) -> Build {
        let page = [0, 0, list.size.0.ceil() as i32, list.size.1.ceil() as i32];
        let Spare {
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
        } = spare;
        // Room for an instance or two per command and one per glyph, with a quarter more to grow into: made once,
        // not grown into by copying. What isn't used is never touched, so costs no memory.
        let instances = 2 * list.cmds.len() + list.glyphs.len() + list.glyphs.len().div_ceil(4);
        hot.clear();
        hot.reserve(instances);
        colors.clear();
        colors.reserve(instances);
        colds.clear();
        colds.reserve(list.cmds.len() + 1);
        colds.push(Cold::default());
        clips.clear();
        clips.push(ClipRecord {
            rect: [0.0; 4],
            radii: [0.0; 4],
            bounds: EVERYWHERE,
            parent: 0,
            xform: 0,
            _pad: [0; 2],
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
        });
        passes.clear();
        passes.push(Pass {
            bounds: page,
            items: Vec::new(),
            texture: None,
            composited: true,
            bind: None,
        });
        hosts.clear();
        records.clear();
        records.reserve(list.cmds.len());
        let mut b = Build {
            hot,
            colors,
            colds,
            colds_written: Vec::new(),
            clips,
            stops,
            xforms,
            xf_info,
            passes,
            hosts,
            open: vec![(0, 1.0, [0.0; 4], 0)],
            masks: Vec::new(),
            clip: 0,
            xform: 0,
            full: false,
            records,
            patch: None,
            roomy: false,
            prev,
            index: 0,
            run_key: 0,
            run_whole: NOT_WHOLE,
        };
        if b.prev.epoch != Some(atlas.epoch) {
            b.prev.records.clear();
        }
        for (i, cmd) in list.cmds.iter().enumerate() {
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
            b.cmd(cmd, &list.glyphs, atlas, queue, engine);
            let track = track_of(list, owner);
            if track != 0 {
                let end = b.hot.len();
                tag(&mut b.hot[first as usize..end], track);
            }
            // A `PopLayer`'s composite belongs to its `PushLayer` (see `pop_layer`).
            let (first, count) = match cmd {
                Cmd::PopLayer | Cmd::PushLayer { .. } => (first, 0),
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
        }
    }

    fn clip_bounds(&self) -> Bounds {
        self.clips[self.clip as usize].bounds
    }

    /// The record of a mask clip inside the current clip and transform: its rect is where the mask lies in its
    /// transform's coordinates, radii.xy its atlas corner, and radii.w is negative to mark it (`clip_mask` in
    /// paint.wgsl). One that covers nothing is an empty rectangle; one the atlas has no room for sets `full`.
    fn mask_clip(&mut self, c: &ClipPath, atlas: &mut Atlas, queue: &wgpu::Queue) -> ClipRecord {
        let (ox, oy, sub) = snap_path(&c.transform);
        let (rect, radii) = match atlas.clip(queue, c, sub) {
            Ok(Some(s)) => (
                [ox + s.x as f32, oy + s.y as f32, s.w as f32, s.h as f32],
                [s.u as f32, s.v as f32, 0.0, -1.0],
            ),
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
            _pad: [0; 2],
        }
    }

    /// The open transform.
    fn xf(&self) -> Xf {
        xf_at(&self.xf_info, self.xform as usize)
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
                if !p.changed {
                    if !same_words(hot_words(&old), hot_words(&hot)) {
                        p.changed = true;
                    } else if self.colors[p.at] != color {
                        p.recolored = true;
                    }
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
                self.colors[start..end].fill(color);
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
            if c.radii.iter().any(|&r| r > 0.0) || !moves_only_at(&self.xf_info, c.xform as usize) {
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
        let Some(&rec) = self.prev.records.get(self.index) else {
            return false;
        };
        // Where a glyph's record is doesn't depend on the transform it's drawn through.
        if rec.whole == NOT_WHOLE || rec.key != self.run_key {
            return false;
        }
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
    fn cmd(
        &mut self,
        cmd: &Cmd,
        all_glyphs: &[GlyphPos],
        atlas: &mut Atlas,
        queue: &wgpu::Queue,
        engine: &mut dyn GlyphSource,
    ) {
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
                let (mut color, mut aux1) = (0, [pack(colors[0]), pack(colors[1]), pack(colors[2]), pack(colors[3])]);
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
                let (rx, ry) = (round_px(origin[0]), round_px(origin[1]));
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
                    let slot = match known
                        .or_else(|()| atlas.face_glyph(face, queue, engine, *font, g.glyph, *size, [*skew, *blur], sub))
                    {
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
                        let (x, y) = (ox + slot.x as f32, oy + slot.y as f32);
                        let (w, h) = (slot.w as f32, slot.h as f32);
                        self.push_glyph([x, y, w, h], slot.u, slot.v, color);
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
                let slot = match atlas.path(queue, path, transform, style, sub) {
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
                let (x, y) = (ox + slot.x as f32, oy + slot.y as f32);
                let (w, h) = (slot.w as f32, slot.h as f32);
                let mut inst = Instance {
                    kind: GLYPH,
                    rect: [x, y, w, h],
                    aux0: [slot.u as f32, slot.v as f32, 0.0, 0.0],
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
                let r = c.rect;
                let device = self.xf().device_bounds([r.x, r.y, r.right(), r.bottom()]);
                let bounds = intersect(self.clip_bounds(), device);
                self.clips.push(ClipRecord {
                    rect: rect4(c),
                    radii: c.radii,
                    bounds,
                    parent: self.clip,
                    xform: self.xform,
                    _pad: [0; 2],
                });
                self.clip = self.clips.len() as u32 - 1;
                self.bounds_through_transforms();
            }
            Cmd::PushClipPath(c) => {
                let record = self.mask_clip(c, atlas, queue);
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
                });
                self.xform = self.xf_info.len() as u32 - 1;
            }
            Cmd::PopTransform => {
                let k = self.xform as usize;
                // One that only moves, with no transform inside, moves from its parent.
                if self.patch.is_none() && k + 1 == self.xf_info.len() && vector::is_translation(&self.xf_info[k].local)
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
                self.bounds_through_transforms();
                let index = self.passes.len();
                // Bounded by its parent until it closes and its contents are known.
                let bounds = self.passes[self.open.last().expect("the root pass is open").0].bounds;
                self.passes.push(Pass {
                    bounds,
                    items: Vec::new(),
                    texture: None,
                    composited: false,
                    bind: None,
                });
                self.open.push((index, *opacity, [0.0; 4], self.records.len()));
            }
            Cmd::PushMask { luminance, inverted } => {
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
            }
            Cmd::MaskContent => self.mask_content(),
            Cmd::PopMask => self.pop_mask(),
            Cmd::PopLayer => {
                if self.open.len() > 1 {
                    self.pop_layer();
                }
            }
            Cmd::Host { node, shape } => self.host(*node, shape),
        }
    }

    /// A canvas: drawn straight into the pass it's in, or into a texture of its own that's composited with its
    /// rounded corners and clips.
    fn host(&mut self, node: NodeId, shape: &RRect) {
        if self.patch.is_some() {
            return;
        }
        let shape = &host_shape(&self.xf(), shape);
        let parent = self.open.last().expect("the root pass is open").0;
        let bounds = host_bounds(shape, self.clip_bounds(), self.passes[parent].bounds);
        let masked = !shape.is_rect() || self.clip_rounded();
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
            });
            self.passes[parent].items.push(PassItem::Host(index));
            return;
        }
        let pass = self.passes.len();
        self.passes.push(Pass {
            bounds,
            items: vec![PassItem::Host(index)],
            texture: None,
            composited: true,
            bind: None,
        });
        self.hosts.push(HostSlot {
            node,
            shape: *shape,
            bounds,
            pass,
            cmd,
            masked,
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
        self.passes.push(Pass {
            bounds: bounds.unwrap_or([0; 4]),
            items: Vec::new(),
            texture: None,
            composited: false,
            bind: None,
        });
        self.open.push((index, 1.0, [0.0; 4], self.records.len()));
        index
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
        let b = [
            (drawn[0].floor() as i32).max(parent_bounds[0]),
            (drawn[1].floor() as i32).max(parent_bounds[1]),
            (drawn[2].ceil() as i32).min(parent_bounds[2]),
            (drawn[3].ceil() as i32).min(parent_bounds[3]),
        ];
        if b[2] <= b[0] || b[3] <= b[1] {
            return;
        }
        self.passes[index].bounds = b;
        self.passes[index].composited = true;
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

fn intersect_px(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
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
