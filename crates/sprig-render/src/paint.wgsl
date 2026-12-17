// Sprig's paint shader: one instanced quad per display-list item, with the CPU reference renderer's coverage
// math (sprig-paint/src/cpu.rs and cpu/) ported line for line, so the two agree to within rounding.
//
// Colors are premultiplied sRGB and blend source-over in sRGB (One, OneMinusSrcAlpha), as browsers do; the
// target must be a non-sRGB format so the hardware doesn't convert them.
//
// This is the math alone: it reads its records through the `sprig_*` accessors (`sprig_clip`, `sprig_atlas`, ...)
// and is entered through `sprig_vertex` and `sprig_fragment`. paint_wgpu.wgsl gives the wgpu renderer's bindings
// for them, and sprig-capi-gen translates this part to HLSL for engines that bind their own way.

const FILL: u32 = 0u;
const LINEAR: u32 = 1u;
const RADIAL: u32 = 2u;
const BORDER: u32 = 3u;
// A border's flag: its sides are all the instance's color, not their own in aux1.
const ONE_COLOR: u32 = 16u;
// A border's flags, after that: its dotted sides, from top to left (lib.rs `DOTTED`).
const DOTTED: u32 = 32u;
// A gradient's flags in aux1.x (lib.rs `REPEATING`): its stops repeat; it's drawn in a tile; the tile repeats
// across; and down.
const REPEATING: u32 = 1u;
const TILED: u32 = 2u;
const TILE_X: u32 = 4u;
const TILE_Y: u32 = 8u;
const TILE_GAPS: u32 = 16u;
const FILL_JOIN_TOP: u32 = 32u;
// A fill gradient's ramp header and strip follow its stops (`ramp`).
const GRADIENT_RAMP: u32 = 512u;
const SHADOW: u32 = 4u;
const INSET: u32 = 5u;
const GLYPH: u32 = 6u;
// A GLYPH with nothing but its atlas corner, which is in `more` (lib.rs `BARE_GLYPH`); the vertex shader passes
// it on as a GLYPH.
const BARE_GLYPH: u32 = 16u;
const LAYER: u32 = 7u;
const HOST: u32 = 8u;
const MASKED: u32 = 9u;
const CONIC: u32 = 10u;
const IMAGE: u32 = 11u;
// One pass of a filter's blur (lib.rs `BLUR`), along y with flag BLUR_DOWN, as far each way as MAX_BLUR_REACH at
// most (paint `blur_reach`).
const BLUR: u32 = 12u;
const BLUR_DOWN: u32 = 1u;
// A BLUR that shrinks its layer by its param each way through a tent filter, or grows it back bilinearly (lib.rs
// `BLUR_SHRINK`, `BLUR_GROW`): a big blur runs at a fraction of the size.
const BLUR_SHRINK: u32 = 2u;
const BLUR_GROW: u32 = 4u;
const MAX_BLUR_REACH: i32 = 512;
// A BLUR in one of an animated blur's chains of passes, one for each level of shrinking (lib.rs `BLUR_GATED`,
// `gated_blur`): its chain's factor in the bits from BLUR_LEVEL_SHIFT, the first chain also takes sigmas below its
// level (BLUR_FLOOR), the last those above (BLUR_CEIL).
const BLUR_GATED: u32 = 8u;
const BLUR_FLOOR: u32 = 16u;
const BLUR_CEIL: u32 = 32u;
const BLUR_LEVEL_SHIFT: u32 = 8u;
const FIELD: u32 = 13u;
// A path covered exactly from its edges, by the program in the stops aux0.x names (paths.wgsl `path_coverage`).
const PATH: u32 = 14u;
// How far a glyph field's distances reach, in texels (sprig-text `FIELD_RANGE`).
const FIELD_RANGE: f32 = 8.0;
// The least of an inset shadow that's drawn (cpu `INSET_CLEAR`): less moves no 8-bit channel by half a step. Five
// blurs inside its hole, the four samples down the blur leave under a 600th, so that middle draws nothing.
const INSET_CLEAR: f32 = 1.0 / 512.0;
// A layer composite's flag: its color goes through the matrix in the cold record tail.y names (lib.rs
// `LAYER_MATRIX`).
const LAYER_MATRIX: u32 = 1u;
const LAYER_TINT: u32 = 2u;
// A layer composite's flag: its color goes through the tritone in the cold record after its matrix's, or in the
// one tail.y names when it has no matrix (lib.rs `LAYER_TRITONE`).
const LAYER_TRITONE: u32 = 16u;
// A layer composite that reads its pass through a projection (projection.rs): the cold record tail.y names
// holds its map's rows (a c e), (b d f), (g h i) in radii, aux0 and aux1.x, and the page rectangle its pass
// covers in aux1.yzw and the param word.
const LAYER_PROJECT: u32 = 4u;
// A layer composite that reads a blur still shrunk by the factor in aux1.x, growing it back as it reads (lib.rs
// `LAYER_GROW`, `grown_layer`).
const LAYER_GROW: u32 = 8u;
// How near the eye a point may come before it's taken as behind it (vector.rs NEAR_W).
const NEAR_W: f32 = 0.0001;
// A transform record's t.w when it's seen in perspective (lib.rs `PROJECTIVE`), and the most its quad grows past
// what it draws, in local units (vector.rs `MAX_PROJECTIVE_REACH`). A pixel behind the eye is at BEHIND.
const PROJECTIVE: f32 = 2.0;
const MAX_PROJECTIVE_REACH: f32 = 4096.0;
const BEHIND: vec2<f32> = vec2(-1e9, -1e9);
// An image's flags (lib.rs `IMAGE_NEAREST`, `IMAGE_REPEAT_X`, `IMAGE_REPEAT_Y`).
const IMAGE_NEAREST: u32 = 1u;
const IMAGE_REPEAT_X: u32 = 2u;
const IMAGE_REPEAT_Y: u32 = 4u;
// Its sides another image meets edge to edge, from top to left (lib.rs `IMAGE_JOIN_TOP`).
const IMAGE_JOIN_TOP: u32 = 8u;
const IMAGE_JOIN_RIGHT: u32 = 16u;
const IMAGE_JOIN_BOTTOM: u32 = 32u;
const IMAGE_JOIN_LEFT: u32 = 64u;
const IMAGE_CUT: u32 = 128u;
const IMAGE_GAPS: u32 = 256u;
// How far past a joined side its rectangle is taken to reach (cpu.rs `JOIN_PAST`).
const JOIN_PAST: f32 = 1024.0;
const TAU: f32 = 6.2831855;
// A gradient's clear end this far out or more is taken as none: it's infinite (stats.rs `REACH_FAR`).
const REACH_FAR: f32 = 1e30;

struct Globals {
    // The target's size in pixels, and the page pixel at its top-left corner.
    size: vec2<f32>,
    origin: vec2<f32>,
    // The record in `colds` the transitions' records start from (see `track`).
    tracks: u32,
}

struct Clip {
    rect: vec4<f32>,
    radii: vec4<f32>,
    // The intersection of this clip's rectangle and its ancestors': x0, y0, x1, y1.
    bounds: vec4<f32>,
    parent: u32,
    // The transform its rect is in.
    xform: u32,
    // The fade that multiplies the alpha of what's drawn in it (lib.rs `ClipRecord::alpha`): itself, for one; 0
    // for none.
    alpha: u32,
    // FADES for a record that fades rather than clips (its opacity in rect.x), with its opacity's transition in
    // the high 16 bits.
    flags: u32,
}

// A clip record's mark of one that fades instead of clipping (lib.rs `FADES`).
const FADES: u32 = 1u;

// A transform (cpu.rs `Xf`): x' = m.x x + m.z y + t.x, y' = m.y x + m.w y + t.y; `im` and `it` undo it. t.z is how
// much it scales distances, t.w is 0 when it only moves things (coverage is then exact) and 1 otherwise. Record 0
// is the identity. A record with it.w set only moves by t.xy from record it.z (its bits), its parent (lib.rs
// `XformRecord::relative`): `xform` composes it. One seen in perspective has t.w PROJECTIVE and holds only its
// inverse, whole, rows (m.x m.z t.x), (m.y m.w t.y), (im.x im.y im.z); t.z is then 1 (0 when it flattens
// everything). Each pixel is taken back through it (`frame`).
struct Xform {
    m: vec4<f32>,
    t: vec4<f32>,
    im: vec4<f32>,
    it: vec4<f32>,
}

struct Stop {
    offset: f32,
    color: u32,
}

// What every instance has (lib.rs `Hot`): 32 bytes, with its color from a buffer of its own, so recoloring
// rewrites four bytes an item.
struct Instance {
    @location(0) rect: vec4<f32>,
    // kind, clip, transform, more: a bare glyph's atlas corner (u in the low 16 bits, v in the high) or, for any
    // other kind, its record in `colds`
    @location(1) head: vec4<u32>,
    @location(2) color: u32,
}

// The rest of an instance that isn't a bare glyph (lib.rs `Cold`). Record 0 is all zeros.
struct Cold {
    radii: vec4<f32>,
    aux0: vec4<f32>,
    aux1: vec4<u32>,
    // param (f32 bits), stops start, tracks, flags
    tail: vec4<u32>,
}

// A running transition (lib.rs `TrackRecord`): head is the easing's kind (0 a curve, 1 steps, 2 linear points) | its step
// position << 8, the step count, and the start and duration (f32 bits, seconds from the renderer's base); ease
// the curve's x1, y1, x2, y2; a and b its ends, four colors (a border's sides; one color in x) or an
// opacity (f32 bits, in x). Record 0 holds the time, in head.z. They follow the cold records, in their buffer.
struct Track {
    head: vec4<u32>,
    ease: vec4<f32>,
    a: vec4<u32>,
    b: vec4<u32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec4<f32>,
    @location(2) @interpolate(flat) aux0: vec4<f32>,
    @location(3) @interpolate(flat) aux1: vec4<u32>,
    @location(4) @interpolate(flat) head: vec4<u32>,
    @location(5) @interpolate(flat) tail: vec4<u32>,
    // What its alpha is multiplied by: the fades it's drawn in (see `fade_of`).
    @location(6) @interpolate(flat) alpha: f32,
    @location(7) @interpolate(flat) tile_gap: vec2<f32>,
}

// The device pixels the local rectangle b (x0, y0, x1, y1) may touch through transform x (cpu.rs
// `Xf::device_bounds`).
fn device_bounds(x: u32, b: vec4<f32>) -> vec4<f32> {
    if x == 0u {
        return b;
    }
    let f = xform(x);
    if f.t.w == 0.0 {
        return b + vec4(f.t.xy, f.t.xy);
    }
    let p0 = to_device(f, b.xy);
    let p1 = to_device(f, b.zy);
    let p2 = to_device(f, b.xw);
    let p3 = to_device(f, b.zw);
    let lo = min(min(p0, p1), min(p2, p3));
    let hi = max(max(p0, p1), max(p2, p3));
    return vec4(lo - 1.0, hi + 1.0);
}

// Transform record x, composed with its parent's when it only moves from it (lib.rs `compose`).
fn xform(x: u32) -> Xform {
    let f = sprig_xform(x);
    if f.it.w == 0.0 {
        return f;
    }
    let p = sprig_xform(bitcast<u32>(f.it.z));
    let d = f.t.xy;
    let t = vec2(p.m.x * d.x + p.m.z * d.y + p.t.x, p.m.y * d.x + p.m.w * d.y + p.t.y);
    return Xform(p.m, vec4(t, p.t.zw), p.im, vec4(p.it.xy - d, 0.0, 0.0));
}

// A device point c taken back through a record seen in perspective (vector.rs `projective_frame`, in its order of
// operations): its local point l, how that changes across the device there (j: dx/dpx, dy/dpx, dx/dpy, dy/dpy),
// and w, which isn't above 0 behind the eye.
struct PixelFrame {
    l: vec2<f32>,
    j: vec4<f32>,
    w: f32,
}

fn frame(f: Xform, c: vec2<f32>) -> PixelFrame {
    var out: PixelFrame;
    out.w = f.im.x * c.x + f.im.y * c.y + f.im.z;
    if out.w <= 0.0 {
        return out;
    }
    out.l = vec2((f.m.x * c.x + f.m.z * c.y + f.t.x) / out.w, (f.m.y * c.x + f.m.w * c.y + f.t.y) / out.w);
    out.j = vec4(
        (f.m.x - out.l.x * f.im.x) / out.w,
        (f.m.y - out.l.y * f.im.x) / out.w,
        (f.m.z - out.l.x * f.im.y) / out.w,
        (f.m.w - out.l.y * f.im.y) / out.w,
    );
    return out;
}

// The forward map of a record seen in perspective, as rows: its inverse inverted again, scaled so its largest entry
// is 1 and a point in front of the eye keeps w > 0 (vector.rs `invert_projective`).
struct Rows {
    r0: vec3<f32>,
    r1: vec3<f32>,
    r2: vec3<f32>,
}

fn forward(f: Xform) -> Rows {
    let a = f.m.x;
    let b = f.m.y;
    let c = f.m.z;
    let d = f.m.w;
    let e = f.t.x;
    let ff = f.t.y;
    let g = f.im.x;
    let h = f.im.y;
    let i = f.im.z;
    let r0 = vec3(d * i - ff * h, e * h - c * i, c * ff - e * d);
    let r1 = vec3(ff * g - b * i, a * i - e * g, e * b - a * ff);
    let r2 = vec3(b * h - d * g, c * g - a * h, a * d - c * b);
    let det = a * r0.x + c * r1.x + e * r2.x;
    let m = max(max(abs(r0), abs(r1)), abs(r2));
    let big = max(max(m.x, m.y), m.z);
    let k = big * sign(det);
    var out: Rows;
    out.r0 = r0 / k;
    out.r1 = r1 / k;
    out.r2 = r2 / k;
    return out;
}

// How far past what it draws a record seen in perspective may cover pixels, in local units, at local corner p:
// the size of a device pixel there, if p is in front of the eye (vector.rs `projective_reach`).
fn corner_reach(f: Xform, m: Rows, p: vec2<f32>) -> f32 {
    let w = m.r2.x * p.x + m.r2.y * p.y + m.r2.z;
    if w > NEAR_W {
        let d = vec2((m.r0.x * p.x + m.r0.y * p.y + m.r0.z) / w, (m.r1.x * p.x + m.r1.y * p.y + m.r1.z) / w);
        let fr = frame(f, d);
        if fr.w > 0.0 {
            return sqrt(fr.j.x * fr.j.x + fr.j.y * fr.j.y + fr.j.z * fr.j.z + fr.j.w * fr.j.w);
        }
    }
    return 0.0;
}

// The center of the pixel being shaded, which `pixel_axes` measures at.
var<private> pixel_center: vec2<f32>;

// How transform x's local coordinates change across the device at the pixel being shaded (cpu `Xf::axes`).
fn pixel_axes(x: u32) -> vec4<f32> {
    if x == 0u {
        return vec4(1.0, 0.0, 0.0, 1.0);
    }
    let f = xform(x);
    if f.t.w == PROJECTIVE {
        let fr = frame(f, pixel_center);
        return select(vec4(0.0), fr.j, fr.w > 0.0);
    }
    return f.im;
}

// How many device pixels a unit of transform x is at the pixel being shaded (cpu `Xf::scale_at`).
fn pixel_scale(x: u32) -> f32 {
    if x == 0u {
        return 1.0;
    }
    let f = xform(x);
    if f.t.w != PROJECTIVE {
        return f.t.z;
    }
    let a = pixel_axes(x);
    let det = abs(a.x * a.w - a.y * a.z);
    return select(0.0, 1.0 / sqrt(det), det > 0.0);
}

fn to_device(f: Xform, p: vec2<f32>) -> vec2<f32> {
    return vec2(f.m.x * p.x + f.m.z * p.y + f.t.x, f.m.y * p.x + f.m.w * p.y + f.t.y);
}

// The device point c in transform x's local coordinates (cpu.rs `local`).
fn local(x: u32, c: vec2<f32>) -> vec2<f32> {
    if x == 0u {
        return c;
    }
    let f = xform(x);
    if f.t.w == 0.0 {
        return c - f.t.xy;
    }
    if f.t.w == PROJECTIVE {
        let fr = frame(f, c);
        return select(BEHIND, fr.l, fr.w > 0.0);
    }
    return vec2(f.im.x * c.x + f.im.z * c.y + f.it.x, f.im.y * c.x + f.im.w * c.y + f.it.y);
}

// Transition record k.
fn track(k: u32) -> Track {
    let c = sprig_cold(sprig_globals().tracks + 2u * k);
    return Track(bitcast<vec4<u32>>(c.radii), c.aux0, c.aux1, c.tail);
}

// Sixteen [input, output] pairs per TrackRecord, eight per cold slot. Only linear() uses this data.
fn linear_point(first: u32, i: u32) -> vec2<f32> {
    let cold = sprig_cold(sprig_globals().tracks + 2u * first + i / 8u);
    let lane = (i % 8u) / 2u;
    var values = cold.radii;
    if lane == 1u { values = cold.aux0; }
    else if lane == 2u { values = bitcast<vec4<f32>>(cold.aux1); }
    else if lane == 3u { values = bitcast<vec4<f32>>(cold.tail); }
    if (i & 1u) == 0u { return values.xy; }
    return values.zw;
}

fn linear_ease(tr: Track, input: f32, before: bool) -> f32 {
    let first = bitcast<u32>(tr.ease.x);
    let n = tr.head.y;
    let p0 = linear_point(first, 0u);
    if n == 1u || (before && input == p0.x) { return p0.y; }
    var lo = 0u;
    var hi = n;
    // Upper bound: last authored point wins at duplicate inputs.
    while lo < hi {
        let mid = lo + (hi - lo) / 2u;
        if linear_point(first, mid).x <= input { lo = mid + 1u; }
        else { hi = mid; }
    }
    if lo > 0u {
        let last = linear_point(first, lo - 1u);
        if last.x == input { return last.y; }
    }
    let right = clamp(lo, 1u, n - 1u);
    let a = linear_point(first, right - 1u);
    let b = linear_point(first, right);
    if a.x == b.x {
        if lo == 0u { return a.y; }
        return b.y;
    }
    return a.y + (b.y - a.y) * ((input - a.x) / (b.x - a.x));
}

fn bezier(a: f32, b: f32, s: f32) -> f32 {
    let r = 1.0 - s;
    return 3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s;
}

// How far along transition tr is at t of the way through (transition.rs `Easing::at`): a curve solved by the
// same number of halvings, so the two agree to within rounding.
fn ease(tr: Track, t0: f32, before: bool) -> f32 {
    let t = clamp(t0, 0.0, 1.0);
    if (tr.head.x & 0xffu) == 2u { return linear_ease(tr, t, before); }
    if (tr.head.x & 0xffu) == 1u {
        let n = f32(max(tr.head.y, 1u));
        let position = (tr.head.x >> 8u) & 3u;
        var step = floor(t * n);
        if position == 0u || position == 3u {
            step += 1.0;
        }
        var jumps = n;
        if position == 2u {
            jumps = max(n - 1.0, 1.0);
        } else if position == 3u {
            jumps = n + 1.0;
        }
        if before && fract(t * n) == 0.0 { step -= 1.0; }
        return clamp(step, 0.0, jumps) / jumps;
    }
    let p = tr.ease;
    if (p.x == p.y && p.z == p.w) || t == 0.0 || t == 1.0 {
        return t;
    }
    var lo = 0.0;
    var hi = 1.0;
    for (var k = 0u; k < 20u; k++) {
        let mid = 0.5 * (lo + hi);
        if bezier(p.x, p.z, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return bezier(p.y, p.w, 0.5 * (lo + hi));
}

// How far along transition tr is now (transition.rs `Track::progress`): 0 before it starts.
fn progress(tr: Track) -> f32 {
    let time = bitcast<f32>(track(0u).head.z);
    let start = bitcast<f32>(tr.head.z);
    let duration = bitcast<f32>(tr.head.w);
    if time < start {
        return 0.0;
    }
    if duration <= 0.0 || time >= start + duration { return 1.0; }
    let t = (time - start) / duration;
    return ease(tr, t, false);
}

// A keyframe animation's flag in a track's head.x (lib.rs `ANIMATION`).
const ANIMATION: u32 = 0x10000u;
const RADIUS_TRACK: u32 = 0x20000u;
const SEAM_UNDERLAY: u32 = 1u;
const TRACK_BINDING: u32 = 0x40000u;
const SHADOW_TRACK: u32 = 0x80000u;
const FILTER_TRACK: u32 = 0x200000u;
const FILTER_TINT: u32 = 0x400000u;
const BORDER_COLOR_TRACK: u32 = 0x800000u;
const BORDER_SIDE_SHIFT: u32 = 24u;
const DISCRETE_TRACK: u32 = 0x100000u;

// What track tr draws now: from a to b, e of the way (a transition's ends, or the two stops of a keyframe
// animation it's between).
struct Mix {
    a: vec4<u32>,
    b: vec4<u32>,
    e: f32,
    extra_a: vec4<u32>,
    extra_b: vec4<u32>,
}

fn track_extra(k: u32) -> Cold {
    return sprig_cold(sprig_globals().tracks + 2u * k + 1u);
}

fn segment_ease(flags: u32, e: f32) -> f32 {
    if (flags & DISCRETE_TRACK) != 0u { return select(0.0, 1.0, e >= 0.5); }
    return e;
}

// Iteration n's progress f of the way through it, in direction d (animation.rs `Animation::directed`).
fn directed(d: u32, n: f32, f: f32) -> f32 {
    let odd = (n - 2.0 * floor(n * 0.5)) == 1.0;
    var backward = d == 1u;
    if d == 2u {
        backward = odd;
    } else if d == 3u {
        backward = !odd;
    }
    return select(f, 1.0 - f, backward);
}

// Where keyframe animation tr is through its keyframes, 0 to 1 before easing, or -1 when it has no effect
// (animation.rs `Animation::progress`).
fn animation_progress(tr: Track) -> f32 {
    let time = bitcast<f32>(track(0u).head.z);
    let d = (tr.head.y >> 8u) & 3u;
    let fill = (tr.head.y >> 10u) & 3u;
    var elapsed = time - bitcast<f32>(tr.head.z);
    if (tr.head.y & 0x1000u) != 0u {
        elapsed = tr.ease.y;
    }
    if elapsed < 0.0 {
        return select(-1.0, directed(d, 0.0, 0.0), (fill & 2u) != 0u);
    }
    let duration = bitcast<f32>(tr.head.w);
    let iterations = tr.ease.x;
    if duration <= 0.0 || (iterations >= 0.0 && elapsed >= duration * iterations) {
        if (fill & 1u) == 0u || iterations < 0.0 {
            return select(-1.0, directed(d, 0.0, 1.0), iterations < 0.0 && (fill & 1u) != 0u);
        }
        let whole = iterations > 0.0 && fract(iterations) == 0.0;
        return directed(d, select(floor(iterations), iterations - 1.0, whole), select(fract(iterations), 1.0, whole));
    }
    let it = elapsed / duration;
    return directed(d, floor(it), fract(it));
}

// Which side of an easing discontinuity to use while filling outside the active interval.
fn animation_before(tr: Track) -> bool {
    let d = (tr.head.y >> 8u) & 3u;
    var elapsed = bitcast<f32>(track(0u).head.z) - bitcast<f32>(tr.head.z);
    if (tr.head.y & 0x1000u) != 0u { elapsed = tr.ease.y; }
    if elapsed < 0.0 { return directed(d, 0.0, 0.0) == 0.0; }
    let duration = bitcast<f32>(tr.head.w);
    let iterations = tr.ease.x;
    if duration <= 0.0 || (iterations >= 0.0 && elapsed >= duration * iterations) {
        var last = 0.0;
        if iterations >= 0.0 { last = max(ceil(iterations) - 1.0, 0.0); }
        return directed(d, last, 0.0) == 1.0;
    }
    return false;
}

// What track k draws now (transition.rs `Track::at`).
fn track_mix(k: u32) -> Mix {
    let tr = track(k);
    var xa = vec4(0u);
    var xb = vec4(0u);
    let shadow = (tr.head.x & (SHADOW_TRACK | FILTER_TINT)) != 0u;
    if (tr.head.x & ANIMATION) == 0u {
        if shadow {
            let extra = track_extra(k);
            xa = bitcast<vec4<u32>>(extra.radii);
            xb = bitcast<vec4<u32>>(extra.aux0);
        }
        return Mix(tr.a, tr.b, segment_ease(tr.head.x, progress(tr)), xa, xb);
    }
    let p = animation_progress(tr);
    if p < 0.0 {
        if shadow { xb = bitcast<vec4<u32>>(track_extra(k).aux0); }
        return Mix(tr.b, tr.b, 0.0, xb, xb);
    }
    // The stops around p (animation.rs `Animation::value_at`): the last at or before it, short of the end.
    let first = bitcast<u32>(tr.ease.z);
    let n = tr.head.y & 0xffu;
    var at = 0u;
    for (var i = 1u; i + 1u < n; i++) {
        if bitcast<f32>(track(first + i).head.z) <= p {
            at = i;
        }
    }
    let a = track(first + at);
    let b = track(first + min(at + 1u, n - 1u));
    let span = bitcast<f32>(b.head.z) - bitcast<f32>(a.head.z);
    var t = 1.0;
    if span > 0.0 {
        t = (p - bitcast<f32>(a.head.z)) / span;
    }
    if shadow {
        xa = bitcast<vec4<u32>>(track_extra(first + at).radii);
        xb = bitcast<vec4<u32>>(track_extra(first + min(at + 1u, n - 1u)).radii);
    }
    var before = false;
    if (a.head.x & 0xffu) != 0u { before = animation_before(tr); }
    return Mix(a.a, b.a, segment_ease(a.head.x, ease(a, t, before)), xa, xb);
}

// a to b, e of the way, premultiplied, each channel kept within 0 to 1 (transition.rs `mix_color`).
fn mix_color(a: u32, b: u32, e: f32) -> u32 {
    let pa = premul(a);
    let m = clamp(pa + (premul(b) - pa) * e, vec4(0.0), vec4(1.0));
    if m.a <= 0.0 {
        return 0u;
    }
    return pack4x8unorm(vec4(min(m.rgb / m.a, vec3(1.0)), m.a));
}

// The CSS overlap factor for one pair of corners. Zero sums need no reduction.
fn radius_ratio(sum: f32, side: f32) -> f32 {
    if sum > side && sum > 0.0 { return side / sum; }
    return 1.0;
}

// A square corner stays square when an outset expands a rounded box (paint RRect::outset).
// Arithmetic keeps this common source valid in HLSL 2018, HLSL 2021 and Slang too.
fn outset_radii(r: vec4<f32>, spread: f32) -> vec4<f32> {
    return max(r + spread, vec4(0.0)) * sign(max(r, vec4(0.0)));
}

fn sampled_radii(k: u32) -> vec4<f32> {
    let tr = track_mix(k);
    let a = bitcast<vec4<f32>>(tr.a);
    return max(a + (bitcast<vec4<f32>>(tr.b) - a) * tr.e, vec4(0.0));
}

// Radius interpolation happens before reducing overlapping corners (paint `used_radii`). The binding's
// base rectangle is the border box; backgrounds and clips may use an inset of it.
// Step 0 samples the shared radius track; steps 1-4 replace one corner each from its own track when it has one.
// One sampling call site in a loop, not five inlined ones: FXC inlines every call, and each sample carries the
// easing solvers. The 0/1 mask keeps the merge exact (r * 1 + s * 0, never a vector-of-bool select or mix).
fn bound_radii(binding_index: u32) -> vec4<f32> {
    let corners = track_extra(binding_index).aux1;
    var r = vec4(0.0);
    for (var n = 0u; n < 5u; n++) {
        let c = n - 1u;
        var k = track(binding_index).head.y;
        var mask = vec4(1.0);
        if n > 0u {
            k = select(select(select(corners.x, corners.y, c == 1u), corners.z, c == 2u), corners.w, c == 3u);
            mask = vec4(f32(c == 0u), f32(c == 1u), f32(c == 2u), f32(c == 3u));
        }
        if n == 0u || k != 0u {
            r = r * (vec4(1.0) - mask) + sampled_radii(k) * mask;
        }
    }
    return r;
}

fn track_radii(k: u32, r: vec4<f32>, base: vec4<f32>, rect: vec4<f32>) -> vec4<f32> {
    let sums = vec4(r.x + r.y, r.y + r.z, r.z + r.w, r.w + r.x);
    let sides = base.zwzw;
    let ratios = vec4(radius_ratio(sums.x, sides.x), radius_ratio(sums.y, sides.y),
        radius_ratio(sums.z, sides.z), radius_ratio(sums.w, sides.w));
    let f = min(min(ratios.x, ratios.y), min(ratios.z, ratios.w));
    let inset = vec4(rect.y - base.y, base.x + base.z - rect.x - rect.z,
        base.y + base.w - rect.y - rect.w, rect.x - base.x);
    let reduced = max(r * f - vec4(max(inset.w, inset.x), max(inset.y, inset.x),
        max(inset.y, inset.z), max(inset.w, inset.z)), vec4(0.0));
    let mask = bitcast<vec4<u32>>(track_extra(k).radii).x;
    let kept = vec4<f32>((vec4(mask) >> vec4(0u, 1u, 2u, 3u)) & vec4(1u));
    return reduced * sign(r) * kept;
}

// The box, in the item's own coordinates (x0 y0 x1 y1), inside which an item of `kind` draws nothing: a border's
// inside past its inner corners, or the box an outer shadow is cut out around. Empty (no area) for other kinds.
fn hollow(kind: u32, v: Varyings) -> vec4<f32> {
    var inner = vec4(0.0);
    var r = vec4(0.0);
    if kind == BORDER {
        let w = v.aux0;
        inner = vec4(v.rect.xy + w.wx, max(v.rect.zw - w.yz - w.wx, vec2(0.0)));
        r = inset_radii(v.radii, w);
    } else if kind == SHADOW {
        inner = v.aux0;
        r = bitcast<vec4<f32>>(v.aux1);
    } else if kind == INSET {
        // The hole five blurs in from its sides and clear of its largest corner, where less than INSET_CLEAR of
        // the shadow is left (stats.rs `hollow`).
        let reach = 5.0 * bitcast<f32>(v.tail.x);
        let hole = v.aux0;
        let hr = bitcast<vec4<f32>>(v.aux1);
        inner = vec4(hole.xy + reach, max(hole.zw - 2.0 * reach, vec2(0.0)));
        r = vec4(max(max(hr.x, hr.y), max(hr.z, hr.w)));
    } else {
        return vec4(0.0);
    }
    // Clear of the rounded corners across or down, or in from every side to where each corner's curve is at 45
    // degrees, whichever leaves most.
    let across = vec4(inner.x + max(r.x, r.w), inner.y, inner.x + inner.z - max(r.y, r.z), inner.y + inner.w);
    let down = vec4(inner.x, inner.y + max(r.x, r.y), inner.x + inner.z, inner.y + inner.w - max(r.z, r.w));
    let a = max(across.zw - across.xy, vec2(0.0));
    let d = max(down.zw - down.xy, vec2(0.0));
    var h = down;
    if a.x * a.y >= d.x * d.y {
        h = across;
    }
    return hollow_round(inner, r, h);
}

// The rectangle inside `inner`, whose corners are rounded by r, in from each side by its corners' curves at 45
// degrees (1 - 1/sqrt(2) of the larger radius), or h when that leaves more: a round dial's shadow then skips the
// square inside its circle, rather than only the band between its corners (stats.rs `hollow`).
fn hollow_round(inner: vec4<f32>, r: vec4<f32>, h: vec4<f32>) -> vec4<f32> {
    let k = r * (1.0 - 0.70710678);
    let round = vec4(
        inner.x + max(k.x, k.w),
        inner.y + max(k.x, k.y),
        inner.x + inner.z - max(k.y, k.z),
        inner.y + inner.w - max(k.z, k.w),
    );
    let o = max(round.zw - round.xy, vec2(0.0));
    let e = max(h.zw - h.xy, vec2(0.0));
    if o.x * o.y > e.x * e.y {
        return round;
    }
    return h;
}

// Item `inst`'s corner `vi`: where it is in clip space, +y up as in wgpu, Direct3D and Metal, and what the fragment
// math needs. Vertices 0 to 3 are its quad, a triangle strip. Vertices 4 to 13, a strip of ten, are a ring around
// its hollow (`hollow`), so a border's or a shadow's inside, or an inset shadow's clear middle, isn't shaded at
// all; an item with none draws its quad with them, and the rest of the strip comes to nothing.
// How much a blur of sigma runs shrunk (filter.rs `shrink_factor`): 1 for not at all.
fn blur_level(sigma: f32) -> u32 {
    if sigma < 4.0 || sigma > f32(MAX_BLUR_REACH) / 3.0 {
        return 1u;
    }
    if sigma >= 32.0 {
        return 8u;
    }
    if sigma >= 14.0 {
        return 4u;
    }
    return 2u;
}

// The param a gated BLUR (BLUR_GATED) draws with, from the sigma its tail holds, or -1 when its sigma's level isn't
// its chain's: the factor shrinking or growing, or the sigma left to blur shrunk (filter.rs `shrunk_sigma`).
fn gated_blur(tail: vec4<u32>) -> f32 {
    let sigma = bitcast<f32>(tail.x);
    let f = (tail.w >> BLUR_LEVEL_SHIFT) & 0xffu;
    let level = blur_level(sigma);
    let open = level == f || (level < f && (tail.w & BLUR_FLOOR) != 0u) || (level > f && (tail.w & BLUR_CEIL) != 0u);
    if !open {
        return -1.0;
    }
    if f == 1u {
        return sigma;
    }
    let ff = f32(f);
    if (tail.w & (BLUR_SHRINK | BLUR_GROW)) != 0u {
        return ff;
    }
    return sqrt(max(sigma * sigma / (ff * ff) - 1.0 / 3.0 - 1.0 / (6.0 * ff * ff), 0.0));
}

fn sprig_vertex(vi: u32, inst: Instance) -> Varyings {
    // The kind, and the transition it follows (lib.rs `tag`): its record, or 0 for none.
    var kind = inst.head.x & 0xffffu;
    let follows = inst.head.x >> 16u;
    let more = inst.head.w;
    var rest: Cold;
    if kind == BARE_GLYPH {
        kind = GLYPH;
        rest.aux0 = vec4(f32(more & 0xffffu), f32(more >> 16u), 0.0, 0.0);
    } else {
        rest = sprig_cold(more);
    }
    var out: Varyings;
    out.rect = inst.rect;
    out.radii = rest.radii;
    out.aux0 = rest.aux0;
    out.aux1 = rest.aux1;
    out.head = vec4(inst.color, kind, inst.head.yz);
    out.tail = rest.tail;
    out.tile_gap = vec2(0.0);
    let gradient = kind == LINEAR || kind == RADIAL || kind == CONIC;
    if (gradient && (rest.aux1.x & TILE_GAPS) != 0u) || (kind == IMAGE && (rest.aux1.z & IMAGE_GAPS) != 0u) {
        out.tile_gap = sprig_cold(more + 1u).radii.xy;
    }
    // A transition sets what it changes, from the time (paint `animated`): a layer's opacity, a border's
    // colors, or the color of anything else.
    var following = follows;
    loop {
        if following == 0u { break; }
        let binding_index = following;
        let binding = track(binding_index);
        var k = following;
        var base = inst.rect;
        following = 0u;
        if (binding.head.x & TRACK_BINDING) != 0u {
            k = binding.head.y;
            following = binding.head.z;
            base = bitcast<vec4<f32>>(binding.a);
        }
        if (track(k).head.x & RADIUS_TRACK) != 0u {
            let radii_now = bound_radii(binding_index);
            if kind == HOST {
                out.radii = track_radii(k, radii_now, base, bitcast<vec4<f32>>(binding.b)) * bitcast<f32>(binding.head.w);
            } else if kind == SHADOW && (rest.tail.w & SEAM_UNDERLAY) != 0u {
                // Seam underlay: constrain the grown child's corners to its animated parent.
                let bound = bitcast<vec4<f32>>(binding.b);
                let radii = track_radii(k, radii_now, base, bound);
                let lo = max(inst.rect.xy - bound.xy, vec2(0.0));
                let hi = max(bound.xy + bound.zw - inst.rect.xy - inst.rect.zw, vec2(0.0));
                let dx = vec4(lo.x, hi.x, hi.x, lo.x);
                let dy = vec4(lo.y, lo.y, hi.y, hi.y);
                let own = track_extra(binding_index).radii;
                out.radii = max(max(own, radii - dx - dy - sqrt(2.0 * dx * dy)), vec4(0.0));
                out.aux1 = bitcast<vec4<u32>>(track_radii(k, radii_now, base, rest.aux0));
            } else if kind == SHADOW {
                let radii = track_radii(k, radii_now, base, base);
                let spread = (inst.rect.z - base.z) * 0.5;
                out.radii = outset_radii(radii, spread);
                out.aux1 = bitcast<vec4<u32>>(track_radii(k, radii_now, base, rest.aux0));
            } else {
                out.radii = track_radii(k, radii_now, base, inst.rect);
                if kind == INSET {
                    let spread = (rest.aux0.z - inst.rect.z) * 0.5;
                    out.aux1 = bitcast<vec4<u32>>(outset_radii(out.radii, spread));
                }
            }
        } else {
            let tr = track_mix(k);
            let e = tr.e;
            if (track(k).head.x & SHADOW_TRACK) != 0u {
                let a = bitcast<vec4<f32>>(tr.a);
                let s = a + (bitcast<vec4<f32>>(tr.b) - a) * e;
                let present_a = (tr.extra_a.y & 1u) != 0u;
                let present_b = (tr.extra_b.y & 1u) != 0u;
                let use_b = !present_a || (present_b && e >= 0.5);
                let flags = select(tr.extra_a.y, tr.extra_b.y, use_b);
                let inset = (flags & 2u) != 0u;
                let visible_shadow = (present_a || present_b) && (inset == (kind == INSET));
                out.head.x = select(0u, mix_color(tr.extra_a.x, tr.extra_b.x, e), visible_shadow);
                out.tail.x = bitcast<u32>(max(s.z, 0.0) * 0.5);
                let spread = select(s.w, -s.w, kind == INSET);
                let r = vec4(out.rect.xy + s.xy - vec2(spread), max(out.rect.zw + vec2(2.0 * spread), vec2(0.0)));
                let radii = outset_radii(out.radii, spread);
                if kind == INSET {
                    out.aux0 = r;
                    out.aux1 = bitcast<vec4<u32>>(radii);
                } else {
                    out.rect = r;
                    out.radii = radii;
                }
            } else if (track(k).head.x & FILTER_TRACK) != 0u {
                let a = bitcast<vec4<f32>>(tr.a);
                let value = a + (bitcast<vec4<f32>>(tr.b) - a) * e;
                if kind == BLUR {
                    out.tail.x = bitcast<u32>(max(value.x, 0.0));
                } else if kind == LAYER {
                    // Rust's round is away from zero on a tie; WGSL round may choose ties-to-even.
                    out.rect = vec4(out.rect.xy + sign(value.yz) * floor(abs(value.yz) + vec2(0.5)), out.rect.zw);
                    if (track(k).head.x & FILTER_TINT) != 0u {
                        out.head.x = mix_color(tr.extra_a.x, tr.extra_b.x, e);
                        out.tail.w |= LAYER_TINT;
                    }
                }
            } else if kind == LAYER {
                let a = bitcast<f32>(tr.a.x);
                out.tail.x = bitcast<u32>(clamp(a + (bitcast<f32>(tr.b.x) - a) * e, 0.0, 1.0));
            } else if kind == BORDER {
                if (track(k).head.x & BORDER_COLOR_TRACK) != 0u {
                    // Expand the static one-color border only once. Each track then replaces
                    // its own side, preserving static sides and earlier independent tracks.
                    if (out.tail.w & ONE_COLOR) != 0u { out.aux1 = vec4(out.head.x); }
                    let side = (track(k).head.x >> BORDER_SIDE_SHIFT) & 3u;
                    let color = mix_color(tr.a.x, tr.b.x, e);
                    // Constant component writes also compile on FXC's shader model 5 path.
                    switch side {
                        case 0u: { out.aux1.x = color; }
                        case 1u: { out.aux1.y = color; }
                        case 2u: { out.aux1.z = color; }
                        default: { out.aux1.w = color; }
                    }
                } else {
                    out.aux1 = vec4(
                        mix_color(tr.a.x, tr.b.x, e),
                        mix_color(tr.a.y, tr.b.y, e),
                        mix_color(tr.a.z, tr.b.z, e),
                        mix_color(tr.a.w, tr.b.w, e),
                    );
                }
                out.tail.w &= ~ONE_COLOR;
            } else {
                out.head.x = mix_color(tr.a.x, tr.b.x, e);
            }
        }
    }
    // A pass of an animated blur's chain draws only while its sigma's level is the chain's.
    var shut = false;
    if kind == BLUR && (out.tail.w & BLUR_GATED) != 0u {
        let param = gated_blur(out.tail);
        shut = param < 0.0;
        out.tail.x = bitcast<u32>(param);
    }
    // Geometry tracks must be evaluated before generating the quad, including a shadow's blur reach.
    var b = vec4(out.rect.xy, out.rect.xy + out.rect.zw);
    if kind == SHADOW {
        let pad = 3.0 * bitcast<f32>(out.tail.x) + 1.0;
        b += vec4(-pad, -pad, pad, pad);
    }
    if kind == LINEAR || kind == RADIAL {
        b = gradient_reach(out, kind, b);
    }
    let alpha = fade_of(inst.head.y);
    var quad = vi;
    if vi >= 4u {
        quad = min(vi - 4u, 3u);
    }
    let corner = vec2(f32(quad & 1u), f32(quad >> 1u));
    let g = sprig_globals();
    out.alpha = alpha;
    if inst.head.z != 0u {
        let f = xform(inst.head.z);
        if f.t.w == PROJECTIVE {
            // Seen in perspective: the quad of what it draws, grown by how far its antialiasing reaches, through
            // the forward map in homogeneous coordinates, so the rasterizer clips it where it passes behind the eye
            // (cpu `Xf::grown`).
            let m = forward(f);
            let reach = min(
                max(max(corner_reach(f, m, b.xy), corner_reach(f, m, b.zy)), max(corner_reach(f, m, b.zw), corner_reach(f, m, b.xw))),
                MAX_PROJECTIVE_REACH,
            );
            let grown = b + vec4(-reach, -reach, reach, reach);
            let lp = mix(grown.xy, grown.zw, corner);
            let w = m.r2.x * lp.x + m.r2.y * lp.y + m.r2.z;
            let x = m.r0.x * lp.x + m.r0.y * lp.y + m.r0.z;
            let y = m.r1.x * lp.x + m.r1.y * lp.y + m.r1.z;
            out.position = vec4((x - g.origin.x * w) / g.size.x * 2.0 - w, -((y - g.origin.y * w) / g.size.y * 2.0 - w), 0.0, w);
            if alpha <= 0.0 || f.t.z <= 0.0 {
                out.position = vec4(0.0, 0.0, 0.0, 1.0);
            }
            return out;
        }
    }
    b = device_bounds(inst.head.z, b);
    let cb = sprig_clip(inst.head.y).bounds;
    b = vec4(max(b.xy, cb.xy), min(b.zw, cb.zw));
    b = vec4(floor(b.xy), ceil(b.zw));
    b = vec4(b.xy, max(b.zw, b.xy));
    // Clips that each pass every pixel of the quad whole aren't tested (`clips_hold`); a canvas keeps them, which
    // say whether it's masked (`host_masked`).
    if kind != HOST && clips_hold(inst.head.y, b) {
        out.head.z = 0u;
    }
    if alpha <= 0.0 || shut { b = vec4(b.xy, b.xy); }
    var p = mix(b.xy, b.zw, corner);
    if vi >= 4u {
        // Untransformed or only moved, in whole device pixels a pixel in from where the shader's coverage first
        // reaches 1, so every pixel in it shades to exactly 0.
        var h = hollow(kind, out);
        var flat = inst.head.z == 0u;
        if !flat {
            let f = xform(inst.head.z);
            flat = f.t.w == 0.0;
            h += vec4(f.t.xy, f.t.xy);
        }
        h = vec4(max(ceil(h.xy) + 1.0, b.xy), min(floor(h.zw) - 1.0, b.zw));
        if flat && h.z > h.x && h.w > h.y {
            // Around the ring: the quad's corner, then the hollow's, top left, top right, bottom right, bottom left
            // and top left again.
            let j = vi - 4u;
            let c = (j >> 1u) & 3u;
            let at = vec2(f32(c == 1u || c == 2u), f32(c >= 2u));
            if (j & 1u) != 0u {
                p = mix(h.xy, h.zw, at);
            } else {
                p = mix(b.xy, b.zw, at);
            }
        }
    }
    let ndc = (p - g.origin) / g.size * 2.0 - 1.0;
    out.position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    return out;
}

fn premul(c: u32) -> vec4<f32> {
    let v = unpack4x8unorm(c);
    return vec4(v.rgb * v.a, v.a);
}

// Distance from p to a rounded rectangle's edge (negative inside) in x, and the edge's outward normal there in
// yz: along an axis by a side, out from the corner's center by a corner (cpu.rs `edge`).
fn edge(rect: vec4<f32>, radii: vec4<f32>, p: vec2<f32>) -> vec3<f32> {
    let h = rect.zw * 0.5;
    let q0 = p - (rect.xy + h);
    var r: f32;
    if q0.x < 0.0 {
        r = select(radii.w, radii.x, q0.y < 0.0);
    } else {
        r = select(radii.z, radii.y, q0.y < 0.0);
    }
    r = min(r, min(h.x, h.y));
    let q = abs(q0) - h + r;
    // Selects and remainders are per component in this file, so its HLSL compiles as HLSL 2021 too.
    let s = vec2(select(1.0, -1.0, q0.x < 0.0), select(1.0, -1.0, q0.y < 0.0));
    if q.x > 0.0 && q.y > 0.0 {
        let l = sqrt(q.x * q.x + q.y * q.y);
        return vec3(l - r, s * q / l);
    }
    let d = max(q.x, q.y) - r;
    if q.x > q.y {
        return vec3(d, s.x, 0.0);
    }
    return vec3(d, 0.0, s.y);
}

// How much of a pixel's square lies inside a straight edge d pixels from its center (negative inside) whose
// outward normal is n: where the trapezoid the square spreads its area into along n is cut (cpu.rs
// `edge_coverage`). An edge along an axis gives 0.5 - d.
fn edge_coverage(d: f32, n: vec2<f32>) -> f32 {
    let m = abs(n);
    let a = max(m.x, m.y);
    let b = min(m.x, m.y);
    let flat = (a - b) * 0.5;
    let end = (a + b) * 0.5;
    let t = abs(d);
    var near = 1.0;
    if t <= flat {
        near = 0.5 + t / a;
    } else if t < end {
        let u = end - t;
        near = 1.0 - u * u / (2.0 * a * b);
    }
    return select(1.0 - near, near, d <= 0.0);
}

// How much of the pixel whose top-left corner is p a rounded rectangle covers.
fn coverage(rect: vec4<f32>, radii: vec4<f32>, p: vec2<f32>) -> f32 {
    if all(radii <= vec4(0.0)) {
        let w = clamp(min(p.x + 1.0, rect.x + rect.z) - max(p.x, rect.x), 0.0, 1.0);
        let h = clamp(min(p.y + 1.0, rect.y + rect.w) - max(p.y, rect.y), 0.0, 1.0);
        return w * h;
    }
    let e = edge(rect, radii, p + 0.5);
    return edge_coverage(e.x, e.yz);
}

// How much of device pixel p a rounded rectangle in transform x's coordinates covers (cpu.rs `coverage`): the
// distance and normal carried into device pixels through the inverse's transpose.
fn coverage_x(rect: vec4<f32>, radii: vec4<f32>, x: u32, p: vec2<f32>) -> f32 {
    if x == 0u {
        return coverage(rect, radii, p);
    }
    let f = xform(x);
    if f.t.w == 0.0 {
        return coverage(rect, radii, p - f.t.xy);
    }
    if f.t.w == PROJECTIVE {
        // The distance divided by how many local units a device pixel is along the normal (cpu
        // `projective_coverage`).
        let fr = frame(f, p + 0.5);
        if fr.w <= 0.0 {
            return 0.0;
        }
        let pe = edge(rect, radii, fr.l);
        let pg = vec2(fr.j.x * pe.y + fr.j.y * pe.z, fr.j.z * pe.y + fr.j.w * pe.z);
        let plen = sqrt(pg.x * pg.x + pg.y * pg.y);
        if !(plen > 0.0) {
            return 0.0;
        }
        return edge_coverage(pe.x / plen, pg / plen);
    }
    let e = edge(rect, radii, local(x, p + 0.5));
    return affine_edge_coverage(e.x, vec2(f.im.x * e.y + f.im.y * e.z, f.im.z * e.y + f.im.w * e.z));
}

// `edge_coverage` of an edge d local units from a pixel's center, where g is how fast that distance changes across
// the device (the local normal through the inverse's transpose): d / |g| device pixels away, along g / |g| (cpu.rs
// `affine_edge_coverage`).
fn affine_edge_coverage(d: f32, g: vec2<f32>) -> f32 {
    let len2 = g.x * g.x + g.y * g.y;
    if len2 <= 0.0 {
        return 0.0;
    }
    let k = 1.0 / sqrt(len2);
    return edge_coverage(d * k, g * k);
}

// How much of device pixel p, its center at local point lc, an image's rectangle covers whose sides in flags meet
// another's edge to edge: each pixel there wholly the one's whose side its center is on, at or past the left and top
// sides and before the right and bottom ones, so two that meet split it between them (cpu.rs `joined_coverage`).
// flags is the low four join bits, top/right/bottom/left.
fn joined_coverage(rect: vec4<f32>, radii: vec4<f32>, flags: u32, x: u32, p: vec2<f32>, lc: vec2<f32>) -> f32 {
    // In arithmetic, the joined sides 0 or 1 and the tests steps: FXC, the Direct3D compiler wgpu may use, dropped
    // every text draw from this shader when they were comparisons and selects.
    let j = vec4<f32>(min(vec4(flags) & vec4(1u, 2u, 4u, 8u), vec4(1u)));
    let inside = vec4(
        step(rect.y, lc.y),
        1.0 - step(rect.x + rect.z, lc.x),
        1.0 - step(rect.y + rect.w, lc.y),
        step(rect.x, lc.x),
    );
    let keep = mix(vec4(1.0), inside, j);
    let g = j * JOIN_PAST;
    let grown = vec4(rect.x - g.w, rect.y - g.x, rect.z + g.y + g.w, rect.w + g.x + g.z);
    return keep.x * keep.y * keep.z * keep.w * coverage_x(grown, radii, x, p);
}

// Fill joins occupy aux1.x bits 5..8; ordinary fills take their existing coverage path.
fn fill_coverage(rect: vec4<f32>, radii: vec4<f32>, flags: u32, x: u32, p: vec2<f32>, lc: vec2<f32>) -> f32 {
    let joins = (flags / FILL_JOIN_TOP) & 15u;
    if joins == 0u { return coverage_x(rect, radii, x, p); }
    return joined_coverage(rect, radii, joins, x, p, lc);
}

// A square canvas fills its integer scissor directly. A retained canvas pass at an animation's square
// endpoint must do the same; rounded/transformed clips or a fade still require geometric coverage.
fn host_masked(radii: vec4<f32>, alpha: f32, clip: u32) -> bool {
    if alpha < 1.0 || max(max(radii.x, radii.y), max(radii.z, radii.w)) > 0.0 { return true; }
    var i = clip;
    while i != 0u {
        let k = sprig_clip(i);
        if (k.flags & FADES) == 0u {
            if k.radii.w < 0.0 || (k.xform != 0u && xform(k.xform).t.w != 0.0) { return true; }
            let r = k.radii;
            if max(max(r.x, r.y), max(r.z, r.w)) > 0.0 { return true; }
        }
        i = k.parent;
    }
    return false;
}

// Whether clip record k passes every pixel of b (whole device pixels x0, y0, x1, y1) whole: a rectangle, rounded
// or not, untransformed or only moved, that b lies inside and clear of its corners' squares. Its coverage is 1 at
// each of those pixels (`coverage`: wholly inside the rectangle, or along an axis half a pixel or more inside it,
// away from the corners), so testing it changes nothing (stats.rs `clip_holds`).
fn clip_holds(k: Clip, b: vec4<f32>) -> bool {
    if k.radii.w < 0.0 {
        return false;
    }
    var t = vec2(0.0);
    if k.xform != 0u {
        let f = xform(k.xform);
        if f.t.w != 0.0 {
            return false;
        }
        t = f.t.xy;
    }
    // In the clip's coordinates, as `coverage_x` takes the pixel there.
    let lo = b.xy - t;
    let hi = b.zw - t;
    let r = vec4(k.rect.xy, k.rect.xy + k.rect.zw);
    if any(lo < r.xy) || any(hi > r.zw) {
        return false;
    }
    // Clear of each corner's square: top left, top right, bottom right, bottom left.
    let s = k.radii;
    return (s.x <= 0.0 || lo.x >= r.x + s.x || lo.y >= r.y + s.x)
        && (s.y <= 0.0 || hi.x <= r.z - s.y || lo.y >= r.y + s.y)
        && (s.z <= 0.0 || hi.x <= r.z - s.z || hi.y <= r.w - s.z)
        && (s.w <= 0.0 || lo.x >= r.x + s.w || hi.y <= r.w - s.w);
}

// Whether every clip quad b (whole device pixels) is drawn in, from record `clip` out, holds it whole
// (`clip_holds`), so the fragment shader needn't test any (stats.rs `RenderCore::clips_hold`). Fades are passed
// over: they don't clip. One loop that stops at the first clip that cuts: a vertex stage with more slows the
// draws after it on some GPUs.
fn clips_hold(clip: u32, b: vec4<f32>) -> bool {
    var i = clip;
    while i != 0u {
        let k = sprig_clip(i);
        if (k.flags & FADES) == 0u && !clip_holds(k, b) {
            return false;
        }
        i = k.parent;
    }
    return true;
}

// How much of pixel p the clips from record `clip` out leave; clip paths' parts covered from their edges only when
// `paths` is (`shade`).
fn clip_coverage(clip: u32, p: vec2<f32>, paths: bool) -> f32 {
    var c = 1.0;
    var i = clip;
    while i != 0u && c > 0.0 {
        let k = sprig_clip(i);
        if (k.flags & FADES) != 0u {
            // A fade, which doesn't clip.
        } else if k.radii.w < -1.5 {
            c *= exact_clip(k, p, paths);
        } else if k.radii.w < 0.0 {
            c *= clip_mask(k, p);
        } else {
            c *= coverage_x(k.rect, k.radii, k.xform, p);
        }
        i = k.parent;
    }
    return c;
}

// A clip path's coverage (cpu.rs `ClipShape::Mask`): its mask lies at rect in its transform's coordinates, with its
// atlas corner in radii.xy, filtered bilinearly (cpu.rs `bilinear`). One too big for the atlas is kept at a lower
// resolution, radii.z pixels a side to a texel (0 for one).
fn clip_mask(k: Clip, p: vec2<f32>) -> f32 {
    let s = max(k.radii.z, 1.0);
    let u = (local(k.xform, p + 0.5) - k.rect.xy) / s - 0.5;
    let i = floor(u);
    let f = u - i;
    let base = k.radii.xy;
    let size = k.rect.zw / s;
    let top = mix(mask_texel(base, size, i), mask_texel(base, size, i + vec2(1.0, 0.0)), f.x);
    let bottom = mix(mask_texel(base, size, i + vec2(0.0, 1.0)), mask_texel(base, size, i + 1.0), f.x);
    return mix(top, bottom, f.y);
}

// A clip path's part kinds in its program (exact.rs `PART_POLYGON`, ...), in bits 0 and 1 of its first stop's
// word, and its flags: the even-odd rule in bit 2, a polygon that's a cut in bit 3 (covered edge by edge, a stop
// with its edges word in its color before its points), the op in bits 5 and 6 (union, subtract, intersect, difference), inverted in bit 7, and in bit 8 a transform to the
// shape's coordinates after its shape; a polygon's point count from bit 16.
const PART_POLYGON: u32 = 1u;
const PART_ROUNDED: u32 = 3u;
const PART_EVEN_ODD: u32 = 4u;
const PART_WHOLE: u32 = 8u;
const PART_INVERTED: u32 = 128u;
const PART_MATRIX: u32 = 256u;
// A part covered from its edges, its program after it, as many stops as its count (paths.wgsl `path_coverage`).
const PART_PROGRAM: u32 = 512u;

// The two floats stop i holds: one in its offset, the other's bits in its color (exact.rs `pair`).
fn stop_pair(i: u32) -> vec2<f32> {
    let s = sprig_stop(i);
    return vec2(s.offset, bitcast<f32>(s.color));
}

// A clip path covered exactly (cpu.rs `ClipShape::Exact`, exact.rs `exact_coverage`): the radii.y parts of its
// program, from stop radii.x, each covering the pixel exactly and combined with those before it in order, from 0.
fn exact_clip(k: Clip, p: vec2<f32>, paths: bool) -> f32 {
    var at = u32(k.radii.x);
    let parts = u32(k.radii.y);
    var c = 0.0;
    for (var i = 0u; i < parts; i++) {
        let head = sprig_stop(at);
        let word = head.color;
        let kind = word & 3u;
        let matrix = (word & PART_MATRIX) != 0u;
        var v = 0.0;
        var next = at + 1u;
        if (word & PART_PROGRAM) != 0u {
            if paths {
                v = clip_path_coverage(at + 1u, k.xform, p + 0.5);
            }
            next = at + 1u + (word >> 16u);
        } else if kind == PART_POLYGON {
            let count = word >> 16u;
            if (word & PART_WHOLE) != 0u {
                v = cut_coverage(at + 2u, count, sprig_stop(at + 1u).color, k.xform, p);
                next = at + 2u + count;
            } else {
                v = polygon_coverage(at + 1u, count, (word & PART_EVEN_ODD) != 0u, k.xform, p);
                next = at + 1u + count;
            }
        } else if kind != 0u {
            v = shape_coverage(kind, at + 1u, matrix, k.xform, p);
            next = at + select(3u, 5u, kind == PART_ROUNDED) + select(0u, 3u, matrix);
        }
        if (word & PART_INVERTED) != 0u {
            v = 1.0 - v;
        }
        v *= head.offset;
        let op = (word >> 5u) & 3u;
        if op == 0u {
            c = max(c, v);
        } else if op == 1u {
            c = c * (1.0 - v);
        } else if op == 2u {
            c = min(c, v);
        } else {
            c = abs(c - v);
        }
        at = next;
    }
    return c;
}

// How much of the pixel whose top-left corner is p a polygon covers, its n points from stop at in its transform
// x's coordinates (exact.rs `polygon_coverage`): each edge's signed area to its right within the pixel, in device
// pixels, summed and taken by the fill rule.
fn polygon_coverage(at: u32, n: u32, even_odd: bool, x: u32, p: vec2<f32>) -> f32 {
    if n == 0u {
        return 0.0;
    }
    let f = xform(x);
    var prev = to_device(f, stop_pair(at + n - 1u));
    var a = 0.0;
    for (var i = 0u; i < n; i++) {
        let q = to_device(f, stop_pair(at + i));
        a += edge_area(prev, q, p);
        prev = q;
    }
    if !even_odd {
        return min(abs(a), 1.0);
    }
    let s = abs(a) % 2.0;
    return select(s, 2.0 - s, s > 1.0);
}

// How much of the pixel whose top-left corner is p a convex polygon covers, its n points from stop at in its
// transform x's coordinates, each edge k covering it as bits 2k and 2k + 1 of edges say (0 by its center, 1 any of
// it, 2 antialiased), the pixel taking the least of them (exact.rs `cut_coverage`): a cut through a plane of a 3D
// scene, whose two pieces meet with no seam.
fn cut_coverage(at: u32, n: u32, edges: u32, x: u32, p: vec2<f32>) -> f32 {
    if n < 3u {
        return 0.0;
    }
    let f = xform(x);
    let o = to_device(f, stop_pair(at));
    var area = 0.0;
    var a = to_device(f, stop_pair(at + 1u));
    for (var i = 2u; i < n; i++) {
        let b = to_device(f, stop_pair(at + i));
        area += (a.x - o.x) * (b.y - o.y) - (b.x - o.x) * (a.y - o.y);
        a = b;
    }
    if area == 0.0 {
        return 0.0;
    }
    let turn = select(-1.0, 1.0, area > 0.0);
    let c = p + 0.5;
    var v = 1.0;
    var prev = o;
    for (var i = 0u; i < n; i++) {
        let q = to_device(f, stop_pair(at + (i + 1u) % n));
        let e = q - prev;
        let len = sqrt(e.x * e.x + e.y * e.y);
        if len > 0.0 {
            let m = vec2(-e.y * turn / len, e.x * turn / len);
            let d = (c.x - prev.x) * m.x + (c.y - prev.y) * m.y;
            let mode = (edges >> (2u * i)) & 3u;
            var edge = 0.0;
            if mode == 0u {
                if d > 0.0 || (d == 0.0 && (m.x > 0.0 || (m.x == 0.0 && m.y > 0.0))) {
                    edge = 1.0;
                }
            } else if mode == 1u {
                if d + 0.5 * (abs(m.x) + abs(m.y)) > 0.0 {
                    edge = 1.0;
                }
            } else {
                edge = edge_coverage(-d, m);
            }
            v = min(v, edge);
        }
        prev = q;
    }
    return v;
}

// The signed area of the pixel whose top-left corner is p to the right of the edge from p0 to p1, within the rows
// the edge spans: positive going down (exact.rs `edge_area`).
fn edge_area(p0: vec2<f32>, p1: vec2<f32>, p: vec2<f32>) -> f32 {
    if p0.y == p1.y {
        return 0.0;
    }
    var dir = 1.0;
    var a = p0;
    var b = p1;
    if p0.y > p1.y {
        dir = -1.0;
        a = p1;
        b = p0;
    }
    let y0 = max(a.y, p.y);
    let y1 = min(b.y, p.y + 1.0);
    if y1 <= y0 {
        return 0.0;
    }
    let d = b - a;
    let x0 = a.x + (y0 - a.y) / d.y * d.x;
    let x1 = a.x + (y1 - a.y) / d.y * d.x;
    return dir * (y1 - y0) * mean_clamped(p.x + 1.0 - x0, p.x + 1.0 - x1);
}

// The mean of u clamped to 0..1 as u goes evenly from u0 to u1 (exact.rs `mean_clamped`).
fn mean_clamped(u0: f32, u1: f32) -> f32 {
    let lo = min(u0, u1);
    let hi = max(u0, u1);
    if hi <= 0.0 {
        return 0.0;
    }
    if lo >= 1.0 {
        return 1.0;
    }
    let span = hi - lo;
    if span < 1e-6 {
        return clamp(0.5 * (lo + hi), 0.0, 1.0);
    }
    let t0 = clamp(-lo / span, 0.0, 1.0);
    let t1 = clamp((1.0 - lo) / span, 0.0, 1.0);
    return (t1 - t0) * 0.5 * (max(lo, 0.0) + min(hi, 1.0)) + (1.0 - t1);
}

// How much of device pixel p an ellipse or rounded rectangle covers, its shape from stop at in transform x's
// coordinates, or in those the transform after it takes them to (exact.rs `shape_coverage`).
fn shape_coverage(kind: u32, at: u32, matrix: bool, x: u32, p: vec2<f32>) -> f32 {
    let a = stop_pair(at);
    let b = stop_pair(at + 1u);
    let rect = vec4(a, b);
    var radii = vec4(0.0);
    var m = at + 2u;
    if kind == PART_ROUNDED {
        radii = vec4(stop_pair(at + 2u), stop_pair(at + 3u));
        m = at + 4u;
        if !matrix {
            return coverage_x(rect, radii, x, p);
        }
    }
    let f = xform(x);
    let moves = f.t.w == 0.0;
    var l = local(x, p + 0.5);
    if moves {
        l = p - f.t.xy + 0.5;
    }
    var s = vec4(1.0, 0.0, 0.0, 1.0);
    if matrix {
        s = vec4(stop_pair(m), stop_pair(m + 1u));
        let st = stop_pair(m + 2u);
        l = vec2(s.x * l.x + s.z * l.y + st.x, s.y * l.x + s.w * l.y + st.y);
    }
    var e: vec3<f32>;
    if kind == PART_ROUNDED {
        e = edge(rect, radii, l);
    } else {
        e = ellipse_edge(a, b, l);
    }
    if !matrix && moves {
        return edge_coverage(e.x, e.yz);
    }
    // The normal back through the shape's transform, then the page's: each inverse's transpose.
    let n = vec2(s.x * e.y + s.y * e.z, s.z * e.y + s.w * e.z);
    var g = n;
    if !moves {
        g = vec2(f.im.x * n.x + f.im.y * n.y, f.im.z * n.x + f.im.w * n.y);
    }
    return affine_edge_coverage(e.x, g);
}

// Distance from p to the edge of the ellipse centered at c with radii r (negative inside), to first order (exact
// for a circle), in x, and the edge's outward normal there in yz (exact.rs `ellipse_edge`).
fn ellipse_edge(c: vec2<f32>, r: vec2<f32>, p: vec2<f32>) -> vec3<f32> {
    let u = (p - c) / r;
    let g = u / r;
    let k1 = sqrt(u.x * u.x + u.y * u.y);
    let k2 = sqrt(g.x * g.x + g.y * g.y);
    if k2 <= 0.0 {
        return vec3(-min(r.x, r.y), 1.0, 0.0);
    }
    return vec3(k1 * (k1 - 1.0) / k2, g / k2);
}

// Shrinks by [top, right, bottom, left], shrinking each radius by its larger neighboring side.
fn inset_radii(r: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    return max(vec4(
        r.x - max(s.w, s.x),
        r.y - max(s.y, s.x),
        r.z - max(s.y, s.z),
        r.w - max(s.w, s.z),
    ), vec4(0.0));
}

// Evan Wallace, "Fast Rounded Rectangle Shadows" (2015): exact along x through erf, four samples along y.

fn erf(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    var t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t = t * t;
    return s - s / (t * t);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066283 * sigma);
}

fn rounded_box_shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half: vec2<f32>) -> f32 {
    let delta = min(half.y - corner - abs(y), 0.0);
    let curved = half.x - corner + sqrt(max(corner * corner - delta * delta, 0.0));
    let k = 0.70710678 / sigma;
    let lo = 0.5 + 0.5 * erf((x - curved) * k);
    let hi = 0.5 + 0.5 * erf((x + curved) * k);
    return hi - lo;
}

fn shadow_value(rect: vec4<f32>, radii: vec4<f32>, sigma: f32, x: u32, p: vec2<f32>) -> f32 {
    if sigma < 0.05 {
        return coverage_x(rect, radii, x, p);
    }
    let corner = min(max(max(radii.x, radii.y), max(radii.z, radii.w)), min(rect.z, rect.w) * 0.5);
    let half = rect.zw * 0.5;
    let q = local(x, p + 0.5) - (rect.xy + half);
    let low = q.y - half.y;
    let high = q.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i++) {
        value += rounded_box_shadow_x(q.x, q.y - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y += step;
    }
    return value;
}

// Mask texel i of the glyph whose atlas corner is base and whose size is size: 0 outside it.
fn mask_texel(base: vec2<f32>, size: vec2<f32>, i: vec2<f32>) -> f32 {
    if any(i < vec2(0.0)) || any(i >= size) {
        return 0.0;
    }
    return sprig_atlas(vec2<i32>(base + i));
}

// Texel i of the image level whose atlas corner is base and whose size is size: clamped to its edge texels, or
// wrapped around on an axis that repeats (cpu.rs `image_color`).
fn image_texel(base: vec2<i32>, size: vec2<i32>, flags: u32, i: vec2<i32>, source: u32) -> vec4<f32> {
    let wrapped = vec2(((i.x % size.x) + size.x) % size.x, ((i.y % size.y) + size.y) % size.y);
    let clamped = clamp(i, vec2(0), size - 1);
    let x = select(clamped.x, wrapped.x, (flags & IMAGE_REPEAT_X) != 0u);
    let y = select(clamped.y, wrapped.y, (flags & IMAGE_REPEAT_Y) != 0u);
    return sprig_image(base + vec2(x, y), source);
}

// Premultiplied color c through a filter's matrix, its rows in m's radii, aux0, aux1 and tail (f32 bits), clamped
// to a premultiplied color (paint `apply_matrix`).
// What the page pixel centered on p shows of a projected layer (LAYER_PROJECT): the pass read where the projection
// in cold record `record` takes p from, bilinearly between the four texels around, those outside the pass
// transparent; nothing past the horizon. `corner` is the pass's corner in its texture. As paint's cpu/projection.rs `sample`.
fn projected_layer(p: vec2<f32>, corner: vec2<f32>, record: u32, source: u32) -> vec4<f32> {
    let c = sprig_cold(record);
    let w = c.aux0.z * p.x + c.aux0.w * p.y + bitcast<f32>(c.aux1.x);
    if w <= NEAR_W {
        return vec4(0.0);
    }
    let q = vec2((c.radii.x * p.x + c.radii.z * p.y + c.aux0.x) / w, (c.radii.y * p.x + c.radii.w * p.y + c.aux0.y) / w);
    let origin = vec2(bitcast<f32>(c.aux1.y), bitcast<f32>(c.aux1.z));
    let size = vec2(bitcast<f32>(c.aux1.w), bitcast<f32>(c.tail.x));
    let s = q - origin - vec2(0.5);
    let i = floor(s);
    let f = s - i;
    let t00 = layer_texel(i, size, corner, source);
    let t10 = layer_texel(i + vec2(1.0, 0.0), size, corner, source);
    let t01 = layer_texel(i + vec2(0.0, 1.0), size, corner, source);
    let t11 = layer_texel(i + vec2(1.0, 1.0), size, corner, source);
    return mix(mix(t00, t10, f.x), mix(t01, t11, f.x), f.y);
}

// Texel i of a pass `size` texels big whose corner is at `corner` in its texture: transparent outside it.
fn layer_texel(i: vec2<f32>, size: vec2<f32>, corner: vec2<f32>, source: u32) -> vec4<f32> {
    if i.x < 0.0 || i.y < 0.0 || i.x >= size.x || i.y >= size.y {
        return vec4(0.0);
    }
    return sprig_layer(vec2<i32>(i + corner), source);
}

fn color_matrix(m: Cold, c: vec4<f32>) -> vec4<f32> {
    let a = clamp(dot(bitcast<vec4<f32>>(m.tail), c), 0.0, 1.0);
    let rgb = vec3(dot(m.radii, c), dot(m.aux0, c), dot(bitcast<vec4<f32>>(m.aux1), c));
    return vec4(clamp(rgb, vec3(0.0), vec3(a)), a);
}

// A tritone over premultiplied color c (paint `apply_tritone`): its straight color's luminance picks a tone
// between the dark color (radii.rgb) and the midtone (aux0.rgb) below a half, or the midtone and the bright color
// (aux1.rgb, f32 bits) above, which keeps c's alpha and is mixed radii.w of the way back to c.
fn tritone(t: Cold, c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 {
        return vec4(0.0);
    }
    let l = clamp(dot(c.rgb, vec3(0.2126, 0.7152, 0.0722)) / c.a, 0.0, 1.0);
    var tone = mix(t.radii.rgb, t.aux0.rgb, 2.0 * l);
    if l >= 0.5 {
        tone = mix(t.aux0.rgb, bitcast<vec4<f32>>(t.aux1).rgb, 2.0 * l - 1.0);
    }
    let rgb = mix(tone * c.a, c.rgb, t.radii.w);
    return vec4(clamp(rgb, vec3(0.0), vec3(c.a)), c.a);
}

// An image's color at local point c: its tile's origin in aux0.xy and the level's texels to a unit of it in
// aux0.zw, the level's atlas corner in aux1.x and its size in aux1.y (16 bits each: the corner and size of the
// image's region in that level), its flags in aux1.z (cpu.rs `image_color`).
fn image_color(v: Varyings, point: vec2<f32>) -> vec4<f32> {
    let base = vec2<i32>(vec2(v.aux1.x & 0xffffu, v.aux1.x >> 16u));
    let size = vec2<i32>(vec2(v.aux1.y & 0xffffu, v.aux1.y >> 16u));
    var flags = v.aux1.z;
    var c = point;
    let tile_size = vec2<f32>(size) / v.aux0.zw;
    if v.tile_gap.x > 0.0 {
        let period = tile_size.x + v.tile_gap.x;
        c.x -= period * floor((c.x - v.aux0.x + v.tile_gap.x * 0.5) / period);
        flags &= ~IMAGE_REPEAT_X;
    }
    if v.tile_gap.y > 0.0 {
        let period = tile_size.y + v.tile_gap.y;
        c.y -= period * floor((c.y - v.aux0.y + v.tile_gap.y * 0.5) / period);
        flags &= ~IMAGE_REPEAT_Y;
    }
    let u = (c - v.aux0.xy) * v.aux0.zw;
    if (flags & IMAGE_NEAREST) != 0u {
        return image_texel(base, size, flags, vec2<i32>(floor(u)), v.tail.z);
    }
    let q = u - 0.5;
    let i = floor(q);
    let f = q - i;
    let k = vec2<i32>(i);
    let top = mix(image_texel(base, size, flags, k, v.tail.z), image_texel(base, size, flags, k + vec2(1, 0), v.tail.z), f.x);
    let bottom = mix(image_texel(base, size, flags, k + vec2(0, 1), v.tail.z), image_texel(base, size, flags, k + vec2(1, 1), v.tail.z), f.x);
    return mix(top, bottom, f.y);
}

// A path's gradient at local point c (lib.rs `PathGradient::t`): the matrix to unit space in radii and aux0.zw,
// the focal point in aux1.xy, whether it's radial in aux1.z and the spread in aux1.w.
fn path_paint(v: Varyings, c: vec2<f32>) -> vec4<f32> {
    let m = v.radii;
    let q = vec2(m.x * c.x + m.z * c.y + v.aux0.z, m.y * c.x + m.w * c.y + v.aux0.w);
    var t = q.x;
    if v.aux1.z != 0u {
        let f = bitcast<vec2<f32>>(v.aux1.xy);
        let d = q - f;
        let a = dot(d, d);
        let b = dot(f, d);
        let cc = dot(f, f) - 1.0;
        let s = (-b + sqrt(max(b * b - a * cc, 0.0))) / a;
        t = select(0.0, 1.0 / s, a > 0.0 && s > 0.0);
    }
    switch v.aux1.w {
        case 1u: {
            let r = t - 2.0 * floor(t / 2.0);
            t = select(r, 2.0 - r, r > 1.0);
        }
        case 2u: {
            t = t - floor(t);
        }
        default: {}
    }
    return sample(v.tail.y, v.tail.w, t);
}

// A gradient's point lc brought into the first tile on each axis that repeats, its origin in aux1.yz and its
// size in aux1.w and param (list.rs `Tile::place`).
fn tiled(aux1: vec4<u32>, param: f32, gap: vec2<f32>, lc: vec2<f32>) -> vec2<f32> {
    if (aux1.x & TILED) == 0u {
        return lc;
    }
    let o = bitcast<vec2<f32>>(aux1.yz);
    let s = vec2(bitcast<f32>(aux1.w), param);
    let d = lc - o;
    let period = s + gap;
    let w = o + d - period * floor((d + gap * 0.5) / period);
    return vec2(select(lc.x, w.x, (aux1.x & TILE_X) != 0u), select(lc.y, w.y, (aux1.x & TILE_Y) != 0u));
}

// How much of pixel p a gradient's tile covers in a fill of rect, through transform x: its sides on the axes it
// doesn't repeat on that end inside rect, antialiased as a shape's edges are; the others reach past rect, whose
// own edge is the only one there (list.rs `Tile::cut`).
fn tile_cut(aux1: vec4<u32>, param: f32, rect: vec4<f32>, x: u32, p: vec2<f32>) -> f32 {
    if (aux1.x & TILED) == 0u {
        return 1.0;
    }
    let o = bitcast<vec2<f32>>(aux1.yz);
    let e = o + vec2(bitcast<f32>(aux1.w), param);
    let lo = rect.xy;
    let hi = rect.xy + rect.zw;
    // Scalar conditions only: HLSL has no ternary over vectors of bools.
    let free_x = (aux1.x & TILE_X) == 0u;
    let free_y = (aux1.x & TILE_Y) == 0u;
    let cut_x0 = free_x && o.x > lo.x + 1e-3;
    let cut_y0 = free_y && o.y > lo.y + 1e-3;
    let cut_x1 = free_x && e.x < hi.x - 1e-3;
    let cut_y1 = free_y && e.y < hi.y - 1e-3;
    if !(cut_x0 || cut_y0 || cut_x1 || cut_y1) {
        return 1.0;
    }
    let a = vec2(select(lo.x - 2.0, o.x, cut_x0), select(lo.y - 2.0, o.y, cut_y0));
    let b = vec2(select(hi.x + 2.0, e.x, cut_x1), select(hi.y + 2.0, e.y, cut_y1));
    return coverage_x(vec4(a, max(b - a, vec2(0.0))), vec4(0.0), x, p);
}

// Integral of the empty part of a periodic axis, measured from the first tile's origin.
fn gap_integral(at: f32, size: f32, gap: f32) -> f32 {
    let period = size + gap;
    let n = floor(at / period);
    return n * gap + clamp(at - n * period - size, 0.0, gap);
}

// Box-filtered coverage of one repeating axis. Work does not depend on the number of tiles.
// Clip the footprint first so the outer shape alone covers a shared edge (tile.rs `gap_coverage`).
fn gap_axis(origin: f32, size: f32, gap: f32, lo: f32, hi: f32, p: f32, footprint: f32) -> f32 {
    if gap <= 0.0 { return 1.0; }
    let a = max(p - footprint * 0.5, lo);
    let b = min(p + footprint * 0.5, hi);
    let len = b - a;
    if len <= 0.0 { return 1.0; }
    let period = size + gap;
    let d = a - origin;
    let start = d - period * floor(d / period);
    let full = floor(len / period);
    let tail = len - full * period;
    let empty = full * gap + gap_integral(start + tail, size, gap) - gap_integral(start, size, gap);
    return clamp(1.0 - empty / len, 0.0, 1.0);
}

fn tile_gaps(origin: vec2<f32>, size: vec2<f32>, gap: vec2<f32>, rect: vec4<f32>, x: u32, lc: vec2<f32>) -> f32 {
    if gap.x <= 0.0 && gap.y <= 0.0 { return 1.0; }
    let a = pixel_axes(x);
    let footprint = abs(a.xy) + abs(a.zw);
    return gap_axis(origin.x, size.x, gap.x, rect.x, rect.x + rect.z, lc.x, footprint.x)
        * gap_axis(origin.y, size.y, gap.y, rect.y, rect.y + rect.w, lc.y, footprint.y);
}

// Three centroid samples cover any number of periodic copies: whole copies and two tails.
// Weights exclude gaps; tile_gaps supplies their coverage (Tile::samples).
struct TileSamples { points: vec3<f32>, weights: vec3<f32> }
fn tile_samples(origin: f32, size: f32, gap: f32, lo: f32, hi: f32, p: f32, footprint: f32, placed: f32) -> TileSamples {
    if gap <= 0.0 { return TileSamples(vec3(placed, 0.0, 0.0), vec3(1.0, 0.0, 0.0)); }
    let a = max(p - footprint * 0.5, lo);
    let b = min(p + footprint * 0.5, hi);
    let len = max(b - a, 0.0);
    let period = size + gap;
    let d = a - origin;
    let start = d - period * floor(d / period);
    let full = floor(len / period);
    let end = start + len - full * period;
    let first = max(min(end, size) - start, 0.0);
    let second = clamp(end - period, 0.0, size);
    let weights = vec3(full * size, first, second);
    let sum = weights.x + weights.y + weights.z;
    let points = origin + vec3(size * 0.5, start + first * 0.5, second * 0.5);
    if sum <= 0.0 { return TileSamples(points, vec3(0.0)); }
    return TileSamples(points, weights / sum);
}

// Where q lies along the gradient, before a repeating one wraps.
fn gradient_t(v: Varyings, kind: u32, q: vec2<f32>) -> f32 {
    var t = 0.0;
    if kind == LINEAR {
        let d = v.aux0.zw - v.aux0.xy;
        let len2 = dot(d, d);
        t = select(0.0, dot(q - v.aux0.xy, d) / len2, len2 > 0.0);
    } else if kind == RADIAL {
        t = length((q - v.aux0.xy) / v.aux0.zw);
    } else {
        let a = atan2((q.x - v.aux0.x) / v.aux0.w, v.aux0.y - q.y);
        t = (a - v.aux0.z) / TAU;
        t -= floor(t);
    }
    return t;
}

// The part of bounds b (x0, y0, x1, y1) a linear or radial fill gradient with a ramp can color: where its t is
// between the ramp's clear ends, a pixel's past (stats.rs `gradient_reach`). A radial one fading out by its last
// stops draws the box around the ellipse it colors; a linear one, the box around the band of the rectangle it
// colors. The quad is cut to it, so the clear pixels of a big soft glow aren't shaded at all. One repeating, or
// tiled across or down, colors all of b.
fn gradient_reach(v: Varyings, kind: u32, b: vec4<f32>) -> vec4<f32> {
    if (v.aux1.x & GRADIENT_RAMP) == 0u || (v.aux1.x & (REPEATING | TILE_X | TILE_Y | TILE_GAPS)) != 0u {
        return b;
    }
    let clear = sprig_stop(v.tail.y + v.tail.w);
    let lo = clear.offset;
    let hi = bitcast<f32>(clear.color);
    var r = vec4(b.zw, b.xy);
    if kind == RADIAL {
        let size = v.aux0.zw;
        if !(hi < REACH_FAR && size.x > 0.0 && size.y > 0.0) {
            return b;
        }
        let e = size * max(hi, 0.0);
        r = vec4(v.aux0.xy - e, v.aux0.xy + e);
    } else {
        let s = v.aux0.xy;
        let d = v.aux0.zw - s;
        let len2 = dot(d, d);
        if !(len2 > 0.0 && (hi < REACH_FAR || lo > -REACH_FAR)) {
            return b;
        }
        // The band of the rectangle between t = lo and hi: the corners inside it, and where its sides cross the
        // band's edges.
        for (var i = 0u; i < 4u; i++) {
            let a = vec2(select(b.x, b.z, i == 1u || i == 2u), select(b.y, b.w, i >= 2u));
            let c = vec2(select(b.x, b.z, i == 0u || i == 1u), select(b.y, b.w, i == 1u || i == 2u));
            let ta = dot(a - s, d) / len2;
            let tc = dot(c - s, d) / len2;
            if ta >= lo && ta <= hi {
                r = vec4(min(r.xy, a), max(r.zw, a));
            }
            if abs(lo) < REACH_FAR && (ta - lo) * (tc - lo) < 0.0 {
                let q = a + (c - a) * ((lo - ta) / (tc - ta));
                r = vec4(min(r.xy, q), max(r.zw, q));
            }
            if abs(hi) < REACH_FAR && (ta - hi) * (tc - hi) < 0.0 {
                let q = a + (c - a) * ((hi - ta) / (tc - ta));
                r = vec4(min(r.xy, q), max(r.zw, q));
            }
        }
    }
    // A unit's margin for rounding: a pixel whose center is past it is clear.
    r = vec4(max(r.xy - 1.0, b.xy), min(r.zw + 1.0, b.zw));
    return vec4(r.xy, max(r.zw, r.xy));
}

fn wrapped_t(v: Varyings, kind: u32, q: vec2<f32>) -> f32 {
    let t = gradient_t(v, kind, q);
    if (v.aux1.x & REPEATING) != 0u { return wrap(v.tail.y, v.tail.w, t); }
    return t;
}

fn gradient_color(v: Varyings, kind: u32, q: vec2<f32>, width: f32) -> vec4<f32> {
    if kind == LINEAR && width > 0.0 { return repeated_filtered(v.tail.y, v.tail.w, gradient_t(v, kind, q), width); }
    return ramp(v.tail.y, v.tail.w, (v.aux1.x & GRADIENT_RAMP) != 0u, wrapped_t(v, kind, q));
}

// A fill gradient's header in the stops (strip.rs), right after its stops when it has GRADIENT_RAMP: where it's
// clear, before an offset and past another (f32 bits), its stops there all transparent; its first stop's offset
// and its strip's intervals per unit of t (f32 bits), 0 for no strip; and its strip's interval count. The strip's
// points follow, two stops each: a premultiplied color as two pairs of 16-bit unorms, and in the first offset 1
// when the interval the point starts holds a stop the colors bend at, which the loop then colors.
// sample() at t, from the gradient's strip when it has one: the two points around t mixed, one stop read for
// all of its stops.
fn ramp(start: u32, count: u32, has: bool, t: f32) -> vec4<f32> {
    if !has { return sample(start, count, t); }
    let clear = sprig_stop(start + count);
    if t < clear.offset || t > bitcast<f32>(clear.color) { return vec4(0.0); }
    return strip_color(start, count, t);
}

// ramp() past its clear ends: from the strip, or the loop where there's none or t's interval bends.
fn strip_color(start: u32, count: u32, t: f32) -> vec4<f32> {
    let h = start + count;
    let head = sprig_stop(h + 1u);
    let scale = bitcast<f32>(head.color);
    if scale == 0.0 { return sample(start, count, t); }
    let n = sprig_stop(h + 2u).offset;
    let u = (t - head.offset) * scale;
    // Before the first stop, the interval before the strip (the first stop's color); past the last, or at a
    // NaN t, the one after it (the last's); between, the interval t is in and how far along it.
    var k = n + 1.0;
    var f = 0.0;
    if u < n {
        let i = max(floor(u), -1.0);
        k = i + 1.0;
        f = select(0.0, u - i, i >= 0.0);
    }
    let at = h + 3u + 2u * u32(k);
    let a = sprig_stop(at);
    let a2 = sprig_stop(at + 1u);
    let b = sprig_stop(at + 2u);
    let b2 = sprig_stop(at + 3u);
    if a.offset != 0.0 { return sample(start, count, t); }
    let ca = vec4(unpack2x16unorm(a.color), unpack2x16unorm(a2.color));
    let cb = vec4(unpack2x16unorm(b.color), unpack2x16unorm(b2.color));
    return mix(ca, cb, f);
}

fn pick3(v: vec3<f32>, i: u32) -> f32 {
    return select(select(v.x, v.y, i == 1u), v.z, i == 2u);
}

// v with component i set to x, by scalar selects: FXC aborts on a vector component written at a computed index.
fn put3(v: vec3<f32>, i: u32, x: f32) -> vec3<f32> {
    return vec3(select(v.x, x, i == 0u), select(v.y, x, i == 1u), select(v.z, x, i == 2u));
}

// sample() at t whose segment, the first stop past the first that t isn't beyond, is already known as `at`.
fn sample_at(start: u32, count: u32, t: f32, at: u32) -> vec4<f32> {
    let first = sprig_stop(start);
    if t <= first.offset {
        return premul(first.color);
    }
    if at >= count {
        return premul(sprig_stop(start + count - 1u).color);
    }
    let a = sprig_stop(start + at - 1u);
    let b = sprig_stop(start + at);
    let span = b.offset - a.offset;
    let f = select(1.0, (t - a.offset) / span, span > 0.0);
    return mix(premul(a.color), premul(b.color), f);
}

fn gradient_filtered(v: Varyings, kind: u32, param: f32, x: u32, lc: vec2<f32>) -> vec4<f32> {
    let q = tiled(v.aux1, param, v.tile_gap, lc);
    if v.tile_gap.x <= 0.0 && v.tile_gap.y <= 0.0 {
        var width = 0.0;
        if kind == LINEAR && (v.aux1.x & REPEATING) != 0u {
            let d = v.aux0.zw - v.aux0.xy;
            let len2 = dot(d, d);
            let axes = pixel_axes(x);
            if len2 > 0.0 { width = (abs(dot(d, axes.xy)) + abs(dot(d, axes.zw))) / len2; }
        }
        return gradient_color(v, kind, q, width);
    }
    let a = pixel_axes(x);
    let footprint = abs(a.xy) + abs(a.zw);
    let origin = bitcast<vec2<f32>>(v.aux1.yz);
    let size = vec2(bitcast<f32>(v.aux1.w), param);
    let sx = tile_samples(origin.x, size.x, v.tile_gap.x, v.rect.x, v.rect.x + v.rect.z, lc.x, footprint.x, q.x);
    let sy = tile_samples(origin.y, size.y, v.tile_gap.y, v.rect.y, v.rect.y + v.rect.w, lc.y, footprint.y, q.y);
    if v.tail.w == 0u { return vec4(0.0); }
    // The nine sample pairs (row i, column j) by loops, so each step has one call site: FXC and DXC inline every
    // call, and software Direct3D (WARP) compiles each copy at the first draw. No loop is inside another: WARP
    // loses the device on a loop over stops inside another loop in FXC's output. Stops are in order, so the
    // segment of t is one past the number of later stops t is beyond.
    // Vectors, not arrays: an array constructor becomes a typedef in HLSL, which Unreal's dead-code remover drops.
    var t0 = vec3(0.0);
    var t1 = vec3(0.0);
    var t2 = vec3(0.0);
    for (var n = 0u; n < 9u; n++) {
        let i = n / 3u;
        let j = n - i * 3u;
        let t = wrapped_t(v, kind, vec2(pick3(sx.points, i), pick3(sy.points, j)));
        if i == 0u { t0 = put3(t0, j, t); } else if i == 1u { t1 = put3(t1, j, t); } else { t2 = put3(t2, j, t); }
    }
    var at0 = vec3(1.0);
    var at1 = vec3(1.0);
    var at2 = vec3(1.0);
    for (var k = 1u; k < v.tail.w; k++) {
        let o = vec3(sprig_stop(v.tail.y + k).offset);
        // Not (t <= o), so a NaN t runs past every stop to the last color, as in sample().
        at0 += vec3(1.0) - vec3<f32>(t0 <= o);
        at1 += vec3(1.0) - vec3<f32>(t1 <= o);
        at2 += vec3(1.0) - vec3<f32>(t2 <= o);
    }
    var color = vec4(0.0);
    for (var n = 0u; n < 9u; n++) {
        let i = n / 3u;
        let j = n - i * 3u;
        // Row i, column j by scalar selects (an infinite t times a zero mask would be NaN).
        let weight = pick3(sx.weights, i) * pick3(sy.weights, j);
        if weight > 0.0 {
            let t = pick3(select(select(t0, t1, i == 1u), t2, i == 2u), j);
            let at = pick3(select(select(at0, at1, i == 1u), at2, i == 2u), j);
            color += sample_at(v.tail.y, v.tail.w, t, u32(at)) * weight;
        }
    }
    return color;
}

// How much of a pixel centered `along` a dotted side of width w and length len, and `across` from its outer edge,
// its nearest dot covers, a local unit `scale` device pixels: antialiased over a device pixel (cpu.rs
// `dot_coverage`).
fn dot_coverage(along: f32, across: f32, w: f32, len: f32, scale: f32) -> f32 {
    let r = 0.5 * w;
    let steps = max(floor((len - w) / (2.0 * w) + 0.5), 0.0);
    var center = 0.5 * len;
    if steps > 0.0 {
        let step = (len - w) / steps;
        center = r + clamp(floor((along - r) / step + 0.5), 0.0, steps) * step;
    }
    let dx = along - center;
    let dy = across - r;
    return clamp((r - sqrt(dx * dx + dy * dy)) * scale + 0.5, 0.0, 1.0);
}

// A repeating gradient's t brought into its first repeat, from its first stop to its last (cpu.rs `wrap`).
fn wrap(start: u32, count: u32, t: f32) -> f32 {
    if count == 0u {
        return t;
    }
    let first = sprig_stop(start).offset;
    let span = sprig_stop(start + count - 1u).offset - first;
    if span <= 0.0 {
        return t;
    }
    let d = t - first;
    return first + d - span * floor(d / span);
}

// Projected box integration, shared with cpu/gradient.rs. Work depends on stops, never repeat count.
fn gradient_segment(a: Stop, b: Stop, lo: f32, hi: f32) -> vec4<f32> {
    let left = max(lo, a.offset);
    let right = min(hi, b.offset);
    if right <= left || b.offset <= a.offset { return vec4(0.0); }
    let mid = ((left - a.offset) + (right - a.offset)) * 0.5 / (b.offset - a.offset);
    return mix(premul(a.color), premul(b.color), mid) * (right - left);
}

fn repeated_filtered(start: u32, count: u32, t: f32, width: f32) -> vec4<f32> {
    if count == 0u { return vec4(0.0); }
    let first = sprig_stop(start).offset;
    let last = sprig_stop(start + count - 1u).offset;
    let span = last - first;
    if span <= 0.0 || width <= 0.0 { return sample(start, count, t); }
    let full = floor(width / span);
    let rest = max(width - full * span, 0.0);
    let phase = (t - width * 0.5 - first) / span;
    let lo = first + (phase - floor(phase)) * span;
    let hi = lo + rest;
    let end = first + max(hi - last, 0.0);
    var color = vec4(0.0);
    for (var i = 1u; i < count; i++) {
        let a = sprig_stop(start + i - 1u);
        let b = sprig_stop(start + i);
        if full == 0.0 && lo >= a.offset && hi <= b.offset && b.offset > a.offset {
            let mid = ((lo - a.offset) + rest * 0.5) / (b.offset - a.offset);
            return mix(premul(a.color), premul(b.color), mid);
        }
        color += gradient_segment(a, b, lo, min(hi, last)) + gradient_segment(a, b, first, end);
        if full > 0.0 { color += full * gradient_segment(a, b, first, last); }
        if full == 0.0 && end == first && b.offset >= hi { break; }
    }
    return clamp(color / width, vec4(0.0), vec4(1.0));
}

// Interpolates between stops in premultiplied sRGB.
fn sample(start: u32, count: u32, t: f32) -> vec4<f32> {
    if count == 0u {
        return vec4(0.0);
    }
    let first = sprig_stop(start);
    if t <= first.offset {
        return premul(first.color);
    }
    for (var i = 1u; i < count; i++) {
        let a = sprig_stop(start + i - 1u);
        let b = sprig_stop(start + i);
        if t <= b.offset {
            let span = b.offset - a.offset;
            let f = select(1.0, (t - a.offset) / span, span > 0.0);
            return mix(premul(a.color), premul(b.color), f);
        }
    }
    return premul(sprig_stop(start + count - 1u).color);
}

// How much what's drawn in clip c is faded (lib.rs `ClipRecord::fade`): the opacities of the fades it's in,
// each its transition's now if it has one (paint `animated`), multiplied.
fn fade_of(c: u32) -> f32 {
    var a = 1.0;
    var k = sprig_clip(c).alpha;
    while k != 0u && a > 0.0 {
        let r = sprig_clip(k);
        var o = r.rect.x;
        let t = r.flags >> 16u;
        if t != 0u {
            let tr = track_mix(t);
            let start = bitcast<f32>(tr.a.x);
            o = clamp(start + (bitcast<f32>(tr.b.x) - start) * tr.e, 0.0, 1.0);
        }
        a *= o;
        k = sprig_clip(r.parent).alpha;
    }
    return a;
}

// The premultiplied color fragment v gives its pixel, to blend source-over (One, OneMinusSrcAlpha).
// A BLUR's layer at q, its pixel's offset from the corner of its rectangle (aux0): transparent outside it. In its
// texture, the rectangle's corner is at radii.xy.
fn blur_texel(v: Varyings, q: vec2<f32>) -> vec4<f32> {
    if q.x >= 0.0 && q.y >= 0.0 && q.x < v.aux0.z && q.y < v.aux0.w {
        return sprig_layer(vec2<i32>(q + v.radii.xy), v.tail.z);
    }
    return vec4(0.0);
}

// A BLUR that shrinks its layer by f along one axis, or grows it back (BLUR_SHRINK, BLUR_GROW; filter.rs
// `shrunk_blur`), at pixel p: a pixel shrunk by f covers layer pixels f p to f (p + 1) along x, or along y with
// BLUR_DOWN, and the layer's rectangle (aux0) is in the layer's own pixels. Shrinking, each of the 2f around the
// shrunk pixel's center counts f - |d|, d its center's distance from there.
fn blur_resample(v: Varyings, p: vec2<f32>, f: f32) -> vec4<f32> {
    if (v.tail.w & BLUR_SHRINK) != 0u {
        let n = 2 * i32(f);
        let step = select(vec2(1.0, 0.0), vec2(0.0, 1.0), (v.tail.w & BLUR_DOWN) != 0u);
        // The first layer pixel the tent reaches, from the rectangle's corner.
        let first = mix(p, (p + 0.5) * f - f, step) - v.aux0.xy;
        var sum = vec4(0.0);
        for (var i = 0; i < n; i++) {
            sum += (f - abs(f32(i) + 0.5 - f)) * blur_texel(v, first + step * f32(i));
        }
        return sum / (f * f);
    }
    return grown_texel(v, p, f);
}

// Page pixel p of a blur shrunk by f, grown back: bilinearly between the four shrunk pixels whose centers are
// around its own; the shrunk rectangle (aux0) is in shrunk pixels.
fn grown_texel(v: Varyings, p: vec2<f32>, f: f32) -> vec4<f32> {
    let u = (p + 0.5) / f - 0.5;
    let k = floor(u);
    let t = u - k;
    let q = k - v.aux0.xy;
    let top = mix(blur_texel(v, q), blur_texel(v, q + vec2(1.0, 0.0)), t.x);
    let bottom = mix(blur_texel(v, q + vec2(0.0, 1.0)), blur_texel(v, q + vec2(1.0, 1.0)), t.x);
    return mix(top, bottom, t.y);
}

// What a LAYER_GROW composite shows at page pixel p: the blur it reads grown back, at the page pixel p shows of
// it unmoved (its rectangle's corner shows aux1.yz).
fn grown_layer(v: Varyings, p: vec2<f32>) -> vec4<f32> {
    return grown_texel(v, p - v.rect.xy + bitcast<vec2<f32>>(v.aux1.yz), f32(v.aux1.x));
}

// Whether v is a filter's: a BLUR pass, or a LAYER composite growing a shrunk blur back (LAYER_GROW). The wgpu
// renderer draws them with a pipeline of their own (`sprig_filter_fragment`).
fn sprig_filtered(v: Varyings) -> bool {
    return v.head.y == BLUR || (v.head.y == LAYER && (v.tail.w & LAYER_GROW) != 0u);
}

// What `sprig_fragment` draws for what `sprig_filtered` says is a filter's. Neither is transformed (build.rs
// `push`).
fn sprig_filter_fragment(v: Varyings) -> vec4<f32> {
    return filter_shade(v, false);
}

// A filter's fragment, in a clip that covers paths from their edges when paths is (`sprig_fragment` draws those).
fn filter_shade(v: Varyings, paths: bool) -> vec4<f32> {
    let p = floor(v.position.xy) + sprig_globals().origin;
    pixel_center = p + 0.5;
    let param = bitcast<f32>(v.tail.x);
    var src = vec4(0.0);
    var cov = 1.0;
    if v.head.y == BLUR {
        if (v.tail.w & (BLUR_SHRINK | BLUR_GROW)) != 0u {
            src = blur_resample(v, p, param);
        } else {
            src = gaussian_pass(v, p, param);
        }
    } else {
        // As `shade`'s other LAYER composites, from the blur grown back.
        cov = param;
        src = grown_layer(v, p);
        if (v.tail.w & LAYER_TINT) != 0u {
            src = premul(v.head.x) * src.a;
        } else if (v.tail.w & LAYER_MATRIX) != 0u {
            src = color_matrix(sprig_cold(v.tail.y), src);
        }
        if (v.tail.w & LAYER_TRITONE) != 0u {
            src = tritone(sprig_cold(v.tail.y + select(0u, 1u, (v.tail.w & LAYER_MATRIX) != 0u)), src);
        }
    }
    return src * (max(cov, 0.0) * clip_coverage(v.head.z, p, paths) * v.alpha);
}

// One pass of a Gaussian blur of standard deviation sigma (paint `blur_weight`) at pixel p: the layer, whose page
// rectangle is aux0 (x, y, width, height) and whose corner is at radii.xy in its texture, summed along x (or y,
// BLUR_DOWN) as far as its reach each way, transparent outside it, over the sum of the weights.
fn gaussian_pass(v: Varyings, p: vec2<f32>, sigma: f32) -> vec4<f32> {
    let reach = min(i32(ceil(3.0 * sigma)), MAX_BLUR_REACH);
    let step = select(vec2(1.0, 0.0), vec2(0.0, 1.0), (v.tail.w & BLUR_DOWN) != 0u);
    var sum = vec4(0.0);
    var total = 0.0;
    for (var i = -reach; i <= reach; i++) {
        let x = f32(i);
        let w = exp(-(x * x) / max(2.0 * sigma * sigma, 0.000000000001));
        total += w;
        sum += w * blur_texel(v, p + step * x - v.aux0.xy);
    }
    return sum / total;
}

fn sprig_fragment(v: Varyings) -> vec4<f32> {
    if sprig_filtered(v) {
        return filter_shade(v, true);
    }
    if v.head.y == PATH {
        return sprig_path_fragment(v);
    }
    return shade(v, true) * v.alpha;
}

// What `sprig_fragment` draws for anything but what `sprig_filtered` says, and not a path nor in a clip path
// covered from its edges (`RenderCore::shading`): the wgpu renderer's main pipeline, kept free of a filter's blur
// loops and of the code that covers paths, which take registers the rest of the shader then can't have.
fn sprig_page_fragment(v: Varyings) -> vec4<f32> {
    return shade(v, false) * v.alpha;
}

// What `sprig_fragment` draws for a plain item (`RenderCore::plain`): a fill, a glyph, or a gradient sampled once a
// pixel (no gaps between its tiles, not a repeating linear one), untransformed, in no clip the shader tests. A
// pipeline of its own, so a small shader draws most of a page.
fn sprig_plain_fragment(v: Varyings) -> vec4<f32> {
    let p = floor(v.position.xy) + sprig_globals().origin;
    let center = p + 0.5;
    pixel_center = center;
    let kind = v.head.y;
    if kind == LINEAR || kind == RADIAL || kind == CONIC {
        let param = bitcast<f32>(v.tail.x);
        let t = wrapped_t(v, kind, tiled(v.aux1, param, vec2(0.0), center));
        var src = vec4(0.0);
        if (v.aux1.x & GRADIENT_RAMP) != 0u {
            // As `shade`'s `once`: where it's clear, nothing, with no coverage to work out.
            let clear = sprig_stop(v.tail.y + v.tail.w);
            if t < clear.offset || t > bitcast<f32>(clear.color) { return vec4(0.0); }
            src = strip_color(v.tail.y, v.tail.w, t);
        } else {
            src = sample(v.tail.y, v.tail.w, t);
        }
        let cov = fill_coverage(v.rect, v.radii, v.aux1.x, 0u, p, center);
        return src * tile_cut(v.aux1, param, v.rect, 0u, p) * (max(cov, 0.0) * v.alpha);
    }
    var cov = 0.0;
    if kind == GLYPH {
        cov = sprig_atlas(vec2<i32>(v.aux0.xy + (p - v.rect.xy)));
    } else {
        cov = fill_coverage(v.rect, v.radii, v.aux1.x, 0u, p, center);
    }
    return premul(v.head.x) * (max(cov, 0.0) * v.alpha);
}

// What `sprig_fragment` draws for a path (`RenderCore::runs`), with only the code a path needs: a pipeline of its
// own, so its fragments don't run with the registers the rest of the shader takes.
fn sprig_path_fragment(v: Varyings) -> vec4<f32> {
    let p = floor(v.position.xy) + sprig_globals().origin;
    let center = p + 0.5;
    pixel_center = center;
    let x = v.head.w;
    if x != 0u {
        let f = xform(x);
        if f.t.z <= 0.0 {
            // A transform that flattens everything.
            return vec4(0.0);
        }
        // A quad seen in perspective isn't cut to its clip's bounds as a flat one is (`sprig_vertex`): what's past
        // them, or behind the eye, is skipped here, before any work.
        if f.t.w == PROJECTIVE {
            let cb = sprig_clip(v.head.z).bounds;
            if any(p + 1.0 <= cb.xy) || any(p >= cb.zw) {
                return vec4(0.0);
            }
            if f.im.x * center.x + f.im.y * center.y + f.im.z <= 0.0 {
                return vec4(0.0);
            }
        }
    }
    let lc = local(x, center);
    let cov = max(path_coverage(u32(v.aux0.x), lc, pixel_axes(x)), 0.0) * clip_coverage(v.head.z, p, true);
    var src = premul(v.head.x);
    if v.tail.w != 0u {
        src = path_paint(v, lc);
    }
    return src * cov * v.alpha;
}

// The premultiplied color of the fragment v covers, before the fades it's in (a path's is `sprig_path_fragment`);
// clip paths' parts covered from their edges only when `paths` is (a constant at each call, so each entry point
// has only the code it uses).
fn shade(v: Varyings, paths: bool) -> vec4<f32> {
    // The page pixel this fragment covers, by its top-left corner (cpu.rs works in whole pixels).
    let p = floor(v.position.xy) + sprig_globals().origin;
    let center = p + 0.5;
    pixel_center = center;
    let color = v.head.x;
    let kind = v.head.y;
    let param = bitcast<f32>(v.tail.x);
    let x = v.head.w;
    if x != 0u {
        let f = xform(x);
        if f.t.z <= 0.0 {
            // A transform that flattens everything.
            return vec4(0.0);
        }
        // A quad seen in perspective isn't cut to its clip's bounds as a flat one is (`sprig_vertex`): what's past
        // them, or behind the eye, is skipped here, before any work.
        if f.t.w == PROJECTIVE {
            let cb = sprig_clip(v.head.z).bounds;
            if any(p + 1.0 <= cb.xy) || any(p >= cb.zw) {
                return vec4(0.0);
            }
            if f.im.x * center.x + f.im.y * center.y + f.im.z <= 0.0 {
                return vec4(0.0);
            }
        }
    }
    // The pixel's center in the item's own coordinates.
    let lc = local(x, center);
    var src = vec4(0.0);
    var cov = 0.0;
    switch kind {
        case FILL: {
            cov = fill_coverage(v.rect, v.radii, v.aux1.x, x, p, lc);
            src = premul(color);
        }
        case LINEAR, RADIAL, CONIC: {
            // A gradient with a ramp, sampled once at the pixel's center (not spaced tiles' nine samples, nor a
            // repeating linear gradient's pixel-wide filter): its t, once. Where every stop it would mix is
            // transparent it draws nothing, with no coverage, tile or clip to work out; most of a field of small
            // tiled dots is.
            let once = (v.aux1.x & GRADIENT_RAMP) != 0u && v.tile_gap.x <= 0.0 && v.tile_gap.y <= 0.0
                && !(kind == LINEAR && (v.aux1.x & REPEATING) != 0u);
            var t = 0.0;
            if once {
                t = wrapped_t(v, kind, tiled(v.aux1, param, v.tile_gap, lc));
                let clear = sprig_stop(v.tail.y + v.tail.w);
                if t < clear.offset || t > bitcast<f32>(clear.color) { return vec4(0.0); }
            }
            cov = fill_coverage(v.rect, v.radii, v.aux1.x, x, p, lc);
            let cut = tile_cut(v.aux1, param, v.rect, x, p) * tile_gaps(bitcast<vec2<f32>>(v.aux1.yz), vec2(bitcast<f32>(v.aux1.w), param), v.tile_gap, v.rect, x, lc);
            if once {
                src = strip_color(v.tail.y, v.tail.w, t) * cut;
            } else {
                src = gradient_filtered(v, kind, param, x, lc) * cut;
            }
        }
        case BORDER: {
            let w = v.aux0;
            let inner = vec4(v.rect.xy + w.wx, max(v.rect.zw - w.yz - w.wx, vec2(0.0)));
            cov = coverage_x(v.rect, v.radii, x, p) - coverage_x(inner, inset_radii(v.radii, w), x, p);
            let r = v.rect;
            let center = lc;
            // The side whose edge is nearest, in that side's widths: corners split on the diagonal. Vectors, not
            // arrays: an array constructor becomes a typedef in HLSL, which Unreal's dead-code remover drops.
            let d = vec4(
                (center.y - r.y) / w.x,
                (r.x + r.z - center.x) / w.y,
                (r.y + r.w - center.y) / w.z,
                (center.x - r.x) / w.w,
            );
            let ws = w;
            var side = 0u;
            for (var i = 1u; i < 4u; i++) {
                if ws[i] > 0.0 && (ws[side] <= 0.0 || d[i] < d[side]) {
                    side = i;
                }
            }
            if ((v.tail.w >> side) & 1u) != 0u {
                let dw = max(ws[side], 1.0);
                let dash = 3.0 * dw;
                let t = select(center.y - r.y, center.x - r.x, side % 2u == 0u);
                let corner = select(ws[0], ws[3], side % 2u == 0u);
                let m = (t - corner) - floor((t - corner) / (2.0 * dash)) * (2.0 * dash);
                if t > corner && m >= dash {
                    cov = 0.0;
                }
            }
            if ((v.tail.w >> (5u + side)) & 1u) != 0u {
                // Along the side from its start, and in from its outer edge.
                var along = center.x - r.x;
                var across = center.y - r.y;
                var len = r.z;
                if side == 1u {
                    along = center.y - r.y;
                    across = r.x + r.z - center.x;
                    len = r.w;
                } else if side == 2u {
                    across = r.y + r.w - center.y;
                } else if side == 3u {
                    along = center.y - r.y;
                    across = center.x - r.x;
                    len = r.w;
                }
                cov = min(cov, dot_coverage(along, across, ws[side], len, pixel_scale(x)));
            }
            // Sides all of one color have it in `color`, so a recolor writes only that.
            src = premul(select(v.aux1[side], v.head.x, (v.tail.w & ONE_COLOR) != 0u));
        }
        case SHADOW: {
            let outside = 1.0 - coverage_x(v.aux0, bitcast<vec4<f32>>(v.aux1), x, p);
            if outside > 0.0 {
                cov = shadow_value(v.rect, v.radii, param, x, p) * outside;
            }
            src = premul(color);
        }
        case INSET: {
            let inside = coverage_x(v.rect, v.radii, x, p);
            if inside > 0.0 {
                // Less than INSET_CLEAR is none (cpu.rs `inset_shadow`), so the hole's middle, its ring's hollow,
                // draws nothing.
                let open = 1.0 - shadow_value(v.aux0, bitcast<vec4<f32>>(v.aux1), param, x, p);
                cov = select(0.0, open, open >= INSET_CLEAR) * inside;
            }
            src = premul(color);
        }
        case GLYPH: {
            if x == 0u {
                let texel = vec2<i32>(v.aux0.xy + (p - v.rect.xy));
                cov = sprig_atlas(texel);
            } else {
                // Through a transform, filtered bilinearly (cpu.rs `bilinear`).
                let u = lc - v.rect.xy - 0.5;
                let i = floor(u);
                let f = u - i;
                let base = v.aux0.xy;
                let size = v.rect.zw;
                let top = mix(mask_texel(base, size, i), mask_texel(base, size, i + vec2(1.0, 0.0)), f.x);
                let bottom = mix(mask_texel(base, size, i + vec2(0.0, 1.0)), mask_texel(base, size, i + 1.0), f.x);
                cov = mix(top, bottom, f.y);
            }
            if v.tail.w != 0u {
                src = path_paint(v, lc);
            } else {
                src = premul(color);
            }
        }
        case FIELD: {
            // A glyph drawn from its multi-channel distance field in the image atlas (sprig-text
            // `field_coverage`): the field's top-left texel in aux1.x and size in aux1.y (16 bits each), its
            // texels to a unit in aux0.z. Sampled bilinearly, clamped to its edge texels; the median of red, green
            // and blue is the distance, 0.5 on the outline, over FIELD_RANGE texels, softened over a pixel or over
            // the whole range when that's less, so a glyph drawn tiny doesn't sit in a faint box.
            let base = vec2<i32>(vec2(v.aux1.x & 0xffffu, v.aux1.x >> 16u));
            let size = vec2<i32>(vec2(v.aux1.y & 0xffffu, v.aux1.y >> 16u));
            let q = (lc - v.rect.xy) * v.aux0.z - 0.5;
            let i = floor(q);
            let f = q - i;
            let k = vec2<i32>(i);
            let top = mix(image_texel(base, size, 0u, k, v.tail.z), image_texel(base, size, 0u, k + vec2(1, 0), v.tail.z), f.x);
            let bottom = mix(image_texel(base, size, 0u, k + vec2(0, 1), v.tail.z), image_texel(base, size, 0u, k + vec2(1, 1), v.tail.z), f.x);
            let s = mix(top, bottom, f.y);
            let d = max(min(s.r, s.g), min(max(s.r, s.g), s.b)) - 0.5;
            let scale = pixel_scale(x);
            cov = clamp(d * max(FIELD_RANGE * scale / v.aux0.z, 1.0) + 0.5, 0.0, 1.0);
            src = premul(color);
        }
        case LAYER: {
            // The layer's top-left corner is at rect.xy on the page, and at radii.xy in its texture, which it may
            // share with others.
            let texel = vec2<i32>(p - v.rect.xy + v.radii.xy);
            cov = param;
            if (v.tail.w & LAYER_PROJECT) != 0u {
                src = projected_layer(center, v.radii.xy, v.tail.y, v.tail.z);
            } else {
                src = sprig_layer(texel, v.tail.z);
            }
            if (v.tail.w & LAYER_TINT) != 0u {
                src = premul(color) * src.a;
            } else if (v.tail.w & LAYER_MATRIX) != 0u {
                src = color_matrix(sprig_cold(v.tail.y), src);
            }
            if (v.tail.w & LAYER_TRITONE) != 0u {
                src = tritone(sprig_cold(v.tail.y + select(0u, 1u, (v.tail.w & LAYER_MATRIX) != 0u)), src);
            }
        }
        case BLUR: {
            // The wgpu renderer draws these with `sprig_filter_fragment`, as `sprig_fragment` does. The case stays:
            // without it, this shader compiles to code that's slower for everything else on some GPUs.
            cov = 1.0;
            if (v.tail.w & (BLUR_SHRINK | BLUR_GROW)) != 0u {
                src = blur_resample(v, p, param);
            } else {
                src = gaussian_pass(v, p, param);
            }
        }
        case MASKED: {
            // What a mask masks, its layer's top-left corner at rect.xy, shown as much as the mask's layer (at
            // aux0.xy, aux0.zw in size) says: by its alpha, or by its luminance (flag 1), inverted (flag 2).
            // Outside the mask's layer, the mask is empty. As `mask_value` in cpu.rs. In their textures, the
            // layers' corners are at radii.xy and radii.zw.
            let mp = p - v.aux0.xy;
            var m = 0.0;
            if mp.x >= 0.0 && mp.y >= 0.0 && mp.x < v.aux0.z && mp.y < v.aux0.w {
                let s = sprig_mask_layer(vec2<i32>(mp + v.radii.zw));
                if (v.tail.w & 1u) != 0u {
                    m = 0.2125 * s.r + 0.7154 * s.g + 0.0721 * s.b;
                } else {
                    m = s.a;
                }
                m = clamp(m, 0.0, 1.0);
            }
            if (v.tail.w & 2u) != 0u {
                m = 1.0 - m;
            }
            cov = param * m;
            src = sprig_layer(vec2<i32>(p - v.rect.xy + v.radii.xy), v.tail.z);
        }
        case IMAGE: {
            // Times its tint, sRGB with straight alpha in aux1.w's bytes, red lowest (cpu.rs `tint_factors`).
            cov = joined_coverage(v.rect, v.radii, (v.aux1.z / IMAGE_JOIN_TOP) & 15u, x, p, lc);
            // A non-repeating tile ends inside its rounded area. Shared edges are
            // covered only by the area, as for gradients, avoiding double antialiasing.
            if (v.aux1.z & IMAGE_CUT) != 0u {
                let size = vec2(f32(v.aux1.y & 0xffffu), f32(v.aux1.y >> 16u)) / v.aux0.zw;
                let flags = TILED | select(0u, TILE_X, (v.aux1.z & IMAGE_REPEAT_X) != 0u)
                    | select(0u, TILE_Y, (v.aux1.z & IMAGE_REPEAT_Y) != 0u);
                cov *= tile_cut(vec4(flags, bitcast<u32>(v.aux0.x), bitcast<u32>(v.aux0.y), bitcast<u32>(size.x)), size.y, v.rect, x, p);
            }
            let tile_size = vec2(f32(v.aux1.y & 0xffffu), f32(v.aux1.y >> 16u)) / v.aux0.zw;
            cov *= tile_gaps(v.aux0.xy, tile_size, v.tile_gap, v.rect, x, lc);
            let t = vec4<f32>(vec4(v.aux1.w & 0xffu, (v.aux1.w >> 8u) & 0xffu, (v.aux1.w >> 16u) & 0xffu, v.aux1.w >> 24u)) / 255.0;
            src = image_color(v, lc) * vec4(t.rgb * t.a, t.a);
        }
        case HOST: {
            // A canvas the host drew into a texture whose top-left corner is page pixel aux0.xy.
            let texel = vec2<i32>(p - v.aux0.xy);
            cov = coverage(v.rect, v.radii, p);
            src = sprig_layer(texel, v.tail.z);
            if !host_masked(v.radii, v.alpha, v.head.z) { return src; }
        }
        default: {}
    }
    cov = max(cov, 0.0) * clip_coverage(v.head.z, p, paths);
    return src * cov;
}
