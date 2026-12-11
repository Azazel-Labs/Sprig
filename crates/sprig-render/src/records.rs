//! What the shader reads: instances, clips, transforms, stops, tracks and globals, as records.

use super::*;

/// One item to draw, as a command makes it. Which fields mean what depends on `kind` (see `paint.wgsl`). It's
/// kept in three parts: a [`Hot`] record every instance has, its color in a buffer of colors alone (so a patch
/// that only recolors, a theme or a hover, uploads four bytes an instance), and for all but bare glyphs a [`Cold`]
/// record with the rest. A bare glyph (a text glyph, most of what a page draws) is then 36 bytes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Instance {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) aux0: [f32; 4],
    pub(crate) aux1: [u32; 4],
    pub(crate) color: u32,
    pub(crate) kind: u32,
    pub(crate) param: f32,
    pub(crate) stops: u32,
    pub(crate) tracks: u32,
    pub(crate) flags: u32,
}

/// A gradient's flags, in aux1.x, and its tile: the origin in aux1.yz, the width in aux1.w and the height in
/// `param` (paint.wgsl `tiled`).
pub(crate) fn gradient_tile(inst: &mut Instance, repeat: bool, tile: &Option<Tile>) {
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
    pub(crate) fn split(&self, clip: u32, transform: u32) -> (Hot, Option<Cold>) {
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
pub(crate) struct Hot {
    pub(crate) rect: [f32; 4],
    pub(crate) kind: u32,
    pub(crate) clip: u32,
    pub(crate) transform: u32,
    pub(crate) more: u32,
}

/// The rest of an instance that isn't a glyph, in a storage buffer (`Cold` in `paint.wgsl`). `tracks` are
/// reserved for GPU-evaluated animation, so the format won't change when it comes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Cold {
    pub(crate) radii: [f32; 4],
    pub(crate) aux0: [f32; 4],
    pub(crate) aux1: [u32; 4],
    pub(crate) param: f32,
    pub(crate) stops: u32,
    pub(crate) tracks: u32,
    pub(crate) flags: u32,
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
pub(crate) struct TrackRecord {
    pub(crate) head: [u32; 4],
    pub(crate) ease: [f32; 4],
    pub(crate) from: [u32; 4],
    pub(crate) to: [u32; 4],
}

/// A keyframe animation's flag in [`TrackRecord::head`]`[0]`.
pub(crate) const ANIMATION: u32 = 1 << 16;

/// A value as a record holds it (see [`TrackRecord`]).
pub(crate) fn track_value(v: AnimatedValue) -> [u32; 4] {
    match v {
        AnimatedValue::Colors(c) => c.map(pack),
        AnimatedValue::Opacity(o) => [o.to_bits(), 0, 0, 0],
        // A transform's is evaluated here, not in the shader (see `RenderCore::set_time`).
        AnimatedValue::Transform(_) => [0; 4],
    }
}

/// An easing as a record holds it: its kind and step position, its step count, and its curve.
pub(crate) fn track_easing(e: Easing) -> (u32, u32, [f32; 4]) {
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
    pub(crate) fn of(t: &Track, base: f64, first: u32, stops: &mut Vec<TrackRecord>) -> TrackRecord {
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
pub(crate) fn track_of(list: &DisplayList, cmd: usize) -> u32 {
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
pub(crate) fn motion_of(list: &DisplayList, cmd: usize) -> Option<usize> {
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
pub(crate) fn tag(hot: &mut [Hot], track: u32) -> bool {
    let mut changed = false;
    for h in hot {
        let kind = (h.kind & KIND) | track << 16;
        changed |= kind != h.kind;
        h.kind = kind;
    }
    changed
}

const _: () = assert!(size_of::<TrackRecord>() == size_of::<Cold>());

pub(crate) const HOT_WORDS: usize = size_of::<Hot>() / 4;
pub(crate) const COLD_WORDS: usize = size_of::<Cold>() / 4;

/// Records as words, to compare without calling out to `memcmp` (a patch compares one per glyph).
pub(crate) fn hot_words(h: &Hot) -> &[u32; HOT_WORDS] {
    bytemuck::cast_ref(h)
}

pub(crate) fn cold_words(c: &Cold) -> &[u32; COLD_WORDS] {
    bytemuck::cast_ref(c)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ClipRecord {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) bounds: [f32; 4],
    pub(crate) parent: u32,
    /// The transform its rect is in.
    pub(crate) xform: u32,
    /// The fade (a record with [`FADES`]) that multiplies the alpha of what's drawn in it: itself, for one;
    /// that of its parent, for a clip; 0 for none.
    pub(crate) alpha: u32,
    /// [`FADES`] for a record that fades rather than clips (a `PushOpacity`'s, its opacity in `rect[0]`, or one
    /// that ends the fades around it, whose `alpha` is 0), with the transition of its opacity in the high 16 bits.
    pub(crate) flags: u32,
}

/// [`ClipRecord::flags`]' mark of a record that fades what's drawn in it instead of clipping it.
pub(crate) const FADES: u32 = 1;

impl ClipRecord {
    /// A record that multiplies the alpha of what's drawn in it by `opacity` (or that transition, which isn't 0),
    /// inside clip `parent`, whose bounds it keeps, and its fades.
    pub(crate) fn fade(opacity: f32, track: u32, parent: u32, clips: &[ClipRecord], xform: u32) -> ClipRecord {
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
pub(crate) struct XformRecord {
    pub(crate) m: [f32; 4],
    pub(crate) t: [f32; 4],
    pub(crate) im: [f32; 4],
    pub(crate) it: [f32; 4],
}

impl XformRecord {
    /// A record that moves by `t` from its parent's, record `parent` (which isn't one of these): `it.w` marks it
    /// and `it.z` holds `parent`'s bits (`xform` in paint.wgsl). Changing the parent leaves it as it is.
    pub(crate) fn relative(parent: u32, t: [f32; 2]) -> XformRecord {
        XformRecord {
            m: [1.0, 0.0, 0.0, 1.0],
            t: [t[0], t[1], 1.0, 0.0],
            im: [1.0, 0.0, 0.0, 1.0],
            it: [-t[0], -t[1], f32::from_bits(parent), 1.0],
        }
    }

    /// The record for transform `k` of `info`.
    pub(crate) fn at(info: &[XfInfo], k: usize) -> XformRecord {
        let i = &info[k];
        if i.relative {
            XformRecord::relative(i.parent, [i.local[4], i.local[5]])
        } else {
            XformRecord::of(&i.xf)
        }
    }

    pub(crate) fn of(xf: &Xf) -> XformRecord {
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
pub(crate) fn compose(outer: &Xf, local: &vector::Transform) -> Xf {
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
pub(crate) fn xf_at(info: &[XfInfo], k: usize) -> Xf {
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
pub(crate) fn device_bounds_at(info: &[XfInfo], k: usize, bounds: Bounds) -> Bounds {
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
pub(crate) fn moves_only_at(info: &[XfInfo], k: usize) -> bool {
    let i = &info[k];
    if i.relative { &info[i.parent as usize] } else { i }.xf.moves_only()
}

/// What a transform record came from, to compose it again when a patch changes it or one around it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct XfInfo {
    /// The transform it's inside (0, the identity, for none).
    pub(crate) parent: u32,
    /// Its own matrix, from the display list.
    pub(crate) local: vector::Transform,
    /// It composed with those around it, kept up to date for one that isn't [`XfInfo::relative`] ([`xf_at`]
    /// composes one that is: a patch that moves the transform around it leaves it as it is).
    pub(crate) xf: Xf,
    /// Whether its record only moves from its parent's ([`XformRecord::relative`]): one that only moves with no
    /// transform inside it (a group's, a row's), so rewriting the transform around it (a scroll container's)
    /// leaves its record as it is.
    pub(crate) relative: bool,
    /// Whether a patch can change it by rewriting its record alone: nothing inside it opened a clip, a layer or a
    /// canvas with a texture of its own, whose bounds were worked out through it. (A canvas drawn straight into
    /// its pass is moved along with it.)
    pub(crate) simple: bool,
    /// Whether a transition moves it, each frame, with nothing else rewritten ([`RenderCore::set_time`]): the
    /// clips and layers inside it are bounded by those around it, not through it, and it's never
    /// [`XfInfo::relative`]. A mask, clip path or canvas inside one pins it where it is (paint repaints those).
    pub(crate) moving: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct StopRecord {
    pub(crate) offset: f32,
    pub(crate) color: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Globals {
    pub(crate) size: [f32; 2],
    pub(crate) origin: [f32; 2],
    /// The cold record the transitions' records start from.
    pub(crate) tracks: u32,
    pub(crate) pad: [u32; 3],
}

/// Straight-alpha RGBA8, red in the low byte (WGSL's `unpack4x8unorm`), as [`Rgba8::pack`] rounds it.
#[inline]
pub(crate) fn pack(c: Color) -> u32 {
    Rgba8::pack(c).0
}

/// A run's origin, rounded to the pixel its glyphs snap from.
#[inline]
pub(crate) fn run_at(origin: [f32; 2]) -> [f32; 2] {
    [round_px(origin[0]), round_px(origin[1])]
}

pub(crate) fn rect4(r: &RRect) -> [f32; 4] {
    [r.rect.x, r.rect.y, r.rect.w, r.rect.h]
}

/// x0, y0, x1, y1.
pub(crate) type Bounds = [f32; 4];

/// Where one display-list command's instances went, so [`RenderCore::patch`] can rewrite them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CmdRecord {
    /// An image with a host texture binding; changing it rebuilds the pass item as well as its instance.
    pub(crate) external: bool,
    /// Its first instance, and how many (a `PushLayer`'s is its layer's composite, if it drew).
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// The clip it was drawn in.
    pub(crate) clip: u32,
    /// The pass it was drawn in.
    pub(crate) pass: u32,
    /// The transform it was drawn through. (A `PushTransform`'s own record is in `first`.)
    pub(crate) xform: u32,
    /// A glyph run's [`glyph_key`] and the pixel its origin snaps to: one with the same key draws the same
    /// instances, but for their color, moved by as many pixels as its origin moved. [`STALE_KEY`] once a patch
    /// gave it other glyphs.
    pub(crate) key: u64,
    pub(crate) at: [f32; 2],
    /// A glyph run's instances from `first` when it placed them all at once, built afresh (through no transform, or one that only moves), or
    /// [`NOT_WHOLE`]: a full build moves those of a run that only moved.
    pub(crate) whole: u32,
}

/// [`CmdRecord::whole`] for any command but a glyph run placed whole.
pub(crate) const NOT_WHOLE: u32 = u32::MAX;

/// How many records either side of where a glyph run's was a full build looks for it, when the commands before it
/// changed in number: about as many as a scroll container's rows that slide in or out at once draw.
pub(crate) const PREV_REACH: isize = 48;

/// [`CmdRecord::first`] of a `PushLayer` that has no composite (yet): one built as a fade past the layer budget
/// has its fade's clip record there, as a `PushOpacity` does.
pub(crate) const NO_COMPOSITE: u32 = u32::MAX;

/// [`CmdRecord::key`] of a glyph run a patch gave other glyphs (text that changes, a counter or a clock): it's
/// written whole the next time it's patched without hashing its glyphs to compare, as the text most likely
/// changed again. No [`glyph_key`] is this.
pub(crate) const STALE_KEY: u64 = u64::MAX;

/// What a glyph run's instances are made from, besides its color and where it is: its font, size, skew and
/// glyphs, placed from its origin (see [`snap_glyph_at`](sprig_paint::cpu::snap_glyph_at)).
/// The record of a bare glyph in `slot` at `(ox, oy)`, its snapped origin, under the clip and transform in
/// `head`, widening `bounds` to hold it.
#[inline(always)]
pub(crate) fn bare_glyph(
    (ox, oy): (f32, f32),
    slot: AtlasSlot,
    (clip, transform): (u32, u32),
    bounds: &mut Bounds,
) -> Hot {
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
pub(crate) fn known_glyphs(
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

pub(crate) fn glyph_key(font: FontId, size: f32, [skew, blur]: [f32; 2], glyphs: &[GlyphPos]) -> u64 {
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

pub(crate) const EVERYWHERE: Bounds = [-1e9, -1e9, 1e9, 1e9];

/// A mask being built: its pass, what it drew (once its content started), and how it masks.
pub(crate) struct MaskOpen {
    pub(crate) pass: usize,
    pub(crate) drawn: Option<[i32; 4]>,
    pub(crate) content: bool,
    pub(crate) luminance: bool,
    pub(crate) inverted: bool,
}

/// The `PopClip` that closes the clip `cmds[start]` opens.
pub(crate) fn clip_end(cmds: &[Cmd], start: usize) -> Option<usize> {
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

pub(crate) fn intersect(a: Bounds, b: Bounds) -> Bounds {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

pub(crate) fn is_empty(b: Bounds) -> bool {
    b[2] <= b[0] || b[3] <= b[1]
}
