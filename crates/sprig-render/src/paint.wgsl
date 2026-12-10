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
const MAX_BLUR_REACH: i32 = 512;
const FIELD: u32 = 13u;
// How far a glyph field's distances reach, in texels (sprig-text `FIELD_RANGE`).
const FIELD_RANGE: f32 = 8.0;
// A layer composite's flag: its color goes through the matrix in the cold record tail.y names (lib.rs
// `LAYER_MATRIX`).
const LAYER_MATRIX: u32 = 1u;
// An image's flags (lib.rs `IMAGE_NEAREST`, `IMAGE_REPEAT_X`, `IMAGE_REPEAT_Y`).
const IMAGE_NEAREST: u32 = 1u;
const IMAGE_REPEAT_X: u32 = 2u;
const IMAGE_REPEAT_Y: u32 = 4u;
// Its sides another image meets edge to edge, from top to left (lib.rs `IMAGE_JOIN_TOP`).
const IMAGE_JOIN_TOP: u32 = 8u;
const IMAGE_JOIN_RIGHT: u32 = 16u;
const IMAGE_JOIN_BOTTOM: u32 = 32u;
const IMAGE_JOIN_LEFT: u32 = 64u;
// How far past a joined side its rectangle is taken to reach (cpu.rs `JOIN_PAST`).
const JOIN_PAST: f32 = 1024.0;
const TAU: f32 = 6.2831855;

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
// `XformRecord::relative`): `xform` composes it.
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

// A running transition (lib.rs `TrackRecord`): head is the easing's kind (0 a curve, 1 steps) | its step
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
    return vec2(f.im.x * c.x + f.im.z * c.y + f.it.x, f.im.y * c.x + f.im.w * c.y + f.it.y);
}

// Transition record k.
fn track(k: u32) -> Track {
    let c = sprig_cold(sprig_globals().tracks + k);
    return Track(bitcast<vec4<u32>>(c.radii), c.aux0, c.aux1, c.tail);
}

fn bezier(a: f32, b: f32, s: f32) -> f32 {
    let r = 1.0 - s;
    return 3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s;
}

// How far along transition tr is at t of the way through (transition.rs `Easing::at`): a curve solved by the
// same number of halvings, so the two agree to within rounding.
fn ease(tr: Track, t0: f32) -> f32 {
    let t = clamp(t0, 0.0, 1.0);
    if (tr.head.x & 0xffu) == 1u {
        let n = f32(max(tr.head.y, 1u));
        let position = tr.head.x >> 8u;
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
        return min(step, jumps) / jumps;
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
    var t = 1.0;
    if duration > 0.0 {
        t = (time - start) / duration;
    }
    return ease(tr, t);
}

// A keyframe animation's flag in a track's head.x (lib.rs `ANIMATION`).
const ANIMATION: u32 = 0x10000u;

// What track tr draws now: from a to b, e of the way (a transition's ends, or the two stops of a keyframe
// animation it's between).
struct Mix {
    a: vec4<u32>,
    b: vec4<u32>,
    e: f32,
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

// What track k draws now (transition.rs `Track::at`).
fn track_mix(k: u32) -> Mix {
    let tr = track(k);
    if (tr.head.x & ANIMATION) == 0u {
        return Mix(tr.a, tr.b, progress(tr));
    }
    let p = animation_progress(tr);
    if p < 0.0 {
        return Mix(tr.b, tr.b, 0.0);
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
    return Mix(a.a, b.a, ease(a, t));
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

// Item `inst`'s corner `vi` (0 to 3, a triangle strip): where it is in clip space, +y up as in wgpu, Direct3D and
// Metal, and what the fragment math needs.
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
    var b = vec4(inst.rect.xy, inst.rect.xy + inst.rect.zw);
    if kind == SHADOW {
        let pad = 3.0 * bitcast<f32>(rest.tail.x) + 1.0;
        b += vec4(-pad, -pad, pad, pad);
    }
    b = device_bounds(inst.head.z, b);
    // The pixels the item may touch: its bounds inside its clips, out to whole pixels (cpu.rs `region`).
    let cb = sprig_clip(inst.head.y).bounds;
    b = vec4(max(b.xy, cb.xy), min(b.zw, cb.zw));
    b = vec4(floor(b.xy), ceil(b.zw));
    b = vec4(b.xy, max(b.zw, b.xy));
    // One faded out entirely covers nothing.
    let alpha = fade_of(inst.head.y);
    if alpha <= 0.0 {
        b = vec4(b.xy, b.xy);
    }
    let corner = vec2(f32(vi & 1u), f32(vi >> 1u));
    let p = mix(b.xy, b.zw, corner);
    let g = sprig_globals();
    let ndc = (p - g.origin) / g.size * 2.0 - 1.0;
    var out: Varyings;
    out.position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    out.rect = inst.rect;
    out.radii = rest.radii;
    out.aux0 = rest.aux0;
    out.aux1 = rest.aux1;
    out.head = vec4(inst.color, kind, inst.head.yz);
    out.tail = rest.tail;
    out.alpha = alpha;
    // A transition sets what it changes, from the time (paint `animated`): a layer's opacity, a border's
    // colors, or the color of anything else.
    if follows != 0u {
        let tr = track_mix(follows);
        let e = tr.e;
        if kind == LAYER {
            let a = bitcast<f32>(tr.a.x);
            out.tail.x = bitcast<u32>(clamp(a + (bitcast<f32>(tr.b.x) - a) * e, 0.0, 1.0));
        } else if kind == BORDER {
            out.aux1 = vec4(
                mix_color(tr.a.x, tr.b.x, e),
                mix_color(tr.a.y, tr.b.y, e),
                mix_color(tr.a.z, tr.b.z, e),
                mix_color(tr.a.w, tr.b.w, e),
            );
            out.tail.w &= ~ONE_COLOR;
        } else {
            out.head.x = mix_color(tr.a.x, tr.b.x, e);
        }
    }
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
    let e = edge(rect, radii, local(x, p + 0.5));
    let g = vec2(f.im.x * e.y + f.im.y * e.z, f.im.z * e.y + f.im.w * e.z);
    let len = sqrt(g.x * g.x + g.y * g.y);
    if len <= 0.0 {
        return 0.0;
    }
    return edge_coverage(e.x * len, g / len);
}

// How much of device pixel p, its center at local point lc, an image's rectangle covers whose sides in flags meet
// another's edge to edge: each pixel there wholly the one's whose side its center is on, at or past the left and top
// sides and before the right and bottom ones, so two that meet split it between them (cpu.rs `joined_coverage`).
fn joined_coverage(rect: vec4<f32>, radii: vec4<f32>, flags: u32, x: u32, p: vec2<f32>, lc: vec2<f32>) -> f32 {
    // In arithmetic, the joined sides 0 or 1 and the tests steps: FXC, the Direct3D compiler wgpu may use, dropped
    // every text draw from this shader when they were comparisons and selects.
    let j = vec4<f32>(min(vec4(flags) & vec4(IMAGE_JOIN_TOP, IMAGE_JOIN_RIGHT, IMAGE_JOIN_BOTTOM, IMAGE_JOIN_LEFT), vec4(1u)));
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

fn clip_coverage(clip: u32, p: vec2<f32>) -> f32 {
    var c = 1.0;
    var i = clip;
    while i != 0u && c > 0.0 {
        let k = sprig_clip(i);
        if (k.flags & FADES) != 0u {
            // A fade, which doesn't clip.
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
// atlas corner in radii.xy, filtered bilinearly (cpu.rs `bilinear`).
fn clip_mask(k: Clip, p: vec2<f32>) -> f32 {
    let u = local(k.xform, p + 0.5) - k.rect.xy - 0.5;
    let i = floor(u);
    let f = u - i;
    let base = k.radii.xy;
    let size = k.rect.zw;
    let top = mix(mask_texel(base, size, i), mask_texel(base, size, i + vec2(1.0, 0.0)), f.x);
    let bottom = mix(mask_texel(base, size, i + vec2(0.0, 1.0)), mask_texel(base, size, i + 1.0), f.x);
    return mix(top, bottom, f.y);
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
fn image_texel(base: vec2<i32>, size: vec2<i32>, flags: u32, i: vec2<i32>) -> vec4<f32> {
    let wrapped = vec2(((i.x % size.x) + size.x) % size.x, ((i.y % size.y) + size.y) % size.y);
    let clamped = clamp(i, vec2(0), size - 1);
    let x = select(clamped.x, wrapped.x, (flags & IMAGE_REPEAT_X) != 0u);
    let y = select(clamped.y, wrapped.y, (flags & IMAGE_REPEAT_Y) != 0u);
    return sprig_image(base + vec2(x, y));
}

// Premultiplied color c through a filter's matrix, its rows in m's radii, aux0, aux1 and tail (f32 bits), clamped
// to a premultiplied color (paint `apply_matrix`).
fn color_matrix(m: Cold, c: vec4<f32>) -> vec4<f32> {
    let a = clamp(dot(bitcast<vec4<f32>>(m.tail), c), 0.0, 1.0);
    let rgb = vec3(dot(m.radii, c), dot(m.aux0, c), dot(bitcast<vec4<f32>>(m.aux1), c));
    return vec4(clamp(rgb, vec3(0.0), vec3(a)), a);
}

// An image's color at local point c: its tile's origin in aux0.xy and the level's texels to a unit of it in
// aux0.zw, the level's atlas corner in aux1.x and its size in aux1.y (16 bits each: the corner and size of the
// image's region in that level), its flags in aux1.z (cpu.rs `image_color`).
fn image_color(v: Varyings, c: vec2<f32>) -> vec4<f32> {
    let base = vec2<i32>(vec2(v.aux1.x & 0xffffu, v.aux1.x >> 16u));
    let size = vec2<i32>(vec2(v.aux1.y & 0xffffu, v.aux1.y >> 16u));
    let flags = v.aux1.z;
    let u = (c - v.aux0.xy) * v.aux0.zw;
    if (flags & IMAGE_NEAREST) != 0u {
        return image_texel(base, size, flags, vec2<i32>(floor(u)));
    }
    let q = u - 0.5;
    let i = floor(q);
    let f = q - i;
    let k = vec2<i32>(i);
    let top = mix(image_texel(base, size, flags, k), image_texel(base, size, flags, k + vec2(1, 0)), f.x);
    let bottom = mix(image_texel(base, size, flags, k + vec2(0, 1)), image_texel(base, size, flags, k + vec2(1, 1)), f.x);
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
fn tiled(aux1: vec4<u32>, param: f32, lc: vec2<f32>) -> vec2<f32> {
    if (aux1.x & TILED) == 0u {
        return lc;
    }
    let o = bitcast<vec2<f32>>(aux1.yz);
    let s = vec2(bitcast<f32>(aux1.w), param);
    let d = lc - o;
    let w = o + d - s * floor(d / s);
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

// How much of a pixel centered `along` a dotted side of width w and length len, and `across` from its outer edge,
// its nearest dot covers (cpu.rs `dot_coverage`).
fn dot_coverage(along: f32, across: f32, w: f32, len: f32) -> f32 {
    let r = 0.5 * w;
    let steps = max(floor((len - w) / (2.0 * w) + 0.5), 0.0);
    var center = 0.5 * len;
    if steps > 0.0 {
        let step = (len - w) / steps;
        center = r + clamp(floor((along - r) / step + 0.5), 0.0, steps) * step;
    }
    let dx = along - center;
    let dy = across - r;
    return clamp(r - sqrt(dx * dx + dy * dy) + 0.5, 0.0, 1.0);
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
fn sprig_fragment(v: Varyings) -> vec4<f32> {
    return shade(v) * v.alpha;
}

// The premultiplied color of the fragment v covers, before the fades it's in.
fn shade(v: Varyings) -> vec4<f32> {
    // The page pixel this fragment covers, by its top-left corner (cpu.rs works in whole pixels).
    let p = floor(v.position.xy) + sprig_globals().origin;
    let center = p + 0.5;
    let color = v.head.x;
    let kind = v.head.y;
    let param = bitcast<f32>(v.tail.x);
    let x = v.head.w;
    if x != 0u && xform(x).t.z <= 0.0 {
        // A transform that flattens everything.
        return vec4(0.0);
    }
    // The pixel's center in the item's own coordinates.
    let lc = local(x, center);
    var src = vec4(0.0);
    var cov = 0.0;
    switch kind {
        case FILL: {
            cov = coverage_x(v.rect, v.radii, x, p);
            src = premul(color);
        }
        case LINEAR: {
            cov = coverage_x(v.rect, v.radii, x, p);
            let q = tiled(v.aux1, param, lc);
            let cut = tile_cut(v.aux1, param, v.rect, x, p);
            let d = v.aux0.zw - v.aux0.xy;
            let len2 = dot(d, d);
            var t = select(0.0, dot(q - v.aux0.xy, d) / len2, len2 > 0.0);
            if (v.aux1.x & REPEATING) != 0u {
                t = wrap(v.tail.y, v.tail.w, t);
            }
            src = sample(v.tail.y, v.tail.w, t) * cut;
        }
        case RADIAL: {
            cov = coverage_x(v.rect, v.radii, x, p);
            let q = tiled(v.aux1, param, lc);
            let cut = tile_cut(v.aux1, param, v.rect, x, p);
            var t = length((q - v.aux0.xy) / v.aux0.zw);
            if (v.aux1.x & REPEATING) != 0u {
                t = wrap(v.tail.y, v.tail.w, t);
            }
            src = sample(v.tail.y, v.tail.w, t) * cut;
        }
        case CONIC: {
            cov = coverage_x(v.rect, v.radii, x, p);
            let q = tiled(v.aux1, param, lc);
            let cut = tile_cut(v.aux1, param, v.rect, x, p);
            // Clockwise from up, in turns from aux0.z (cpu.rs `paint_at`).
            let a = atan2(q.x - v.aux0.x, v.aux0.y - q.y);
            var t = (a - v.aux0.z) / TAU;
            t = t - floor(t);
            if (v.aux1.x & REPEATING) != 0u {
                t = wrap(v.tail.y, v.tail.w, t);
            }
            src = sample(v.tail.y, v.tail.w, t) * cut;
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
                cov = min(cov, dot_coverage(along, across, ws[side], len));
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
                cov = (1.0 - shadow_value(v.aux0, bitcast<vec4<f32>>(v.aux1), param, x, p)) * inside;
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
            // and blue is the distance, 0.5 on the outline, over FIELD_RANGE texels.
            let base = vec2<i32>(vec2(v.aux1.x & 0xffffu, v.aux1.x >> 16u));
            let size = vec2<i32>(vec2(v.aux1.y & 0xffffu, v.aux1.y >> 16u));
            let q = (lc - v.rect.xy) * v.aux0.z - 0.5;
            let i = floor(q);
            let f = q - i;
            let k = vec2<i32>(i);
            let top = mix(image_texel(base, size, 0u, k), image_texel(base, size, 0u, k + vec2(1, 0)), f.x);
            let bottom = mix(image_texel(base, size, 0u, k + vec2(0, 1)), image_texel(base, size, 0u, k + vec2(1, 1)), f.x);
            let s = mix(top, bottom, f.y);
            let d = max(min(s.r, s.g), min(max(s.r, s.g), s.b)) - 0.5;
            let scale = select(1.0, xform(x).t.z, x != 0u);
            cov = clamp(d * FIELD_RANGE * scale / v.aux0.z + 0.5, 0.0, 1.0);
            src = premul(color);
        }
        case LAYER: {
            // The layer's top-left corner is at rect.xy on the page, and at radii.xy in its texture, which it may
            // share with others.
            let texel = vec2<i32>(p - v.rect.xy + v.radii.xy);
            cov = param;
            src = sprig_layer(texel);
            if (v.tail.w & LAYER_MATRIX) != 0u {
                src = color_matrix(sprig_cold(v.tail.y), src);
            }
        }
        case BLUR: {
            // One pass of a Gaussian blur of standard deviation param (paint `blur_weight`): the layer, whose page
            // rectangle is aux0 (x, y, width, height) and whose corner is at radii.xy in its texture, summed along
            // x (or y) as far as its reach each way, transparent outside it, over the sum of the weights.
            let sigma = param;
            let reach = min(i32(ceil(3.0 * sigma)), MAX_BLUR_REACH);
            let step = select(vec2(1.0, 0.0), vec2(0.0, 1.0), (v.tail.w & BLUR_DOWN) != 0u);
            var sum = vec4(0.0);
            var total = 0.0;
            for (var i = -reach; i <= reach; i++) {
                let x = f32(i);
                let w = exp(-(x * x) / (2.0 * sigma * sigma));
                total += w;
                let q = p + step * x - v.aux0.xy;
                if q.x >= 0.0 && q.y >= 0.0 && q.x < v.aux0.z && q.y < v.aux0.w {
                    sum += w * sprig_layer(vec2<i32>(q + v.radii.xy));
                }
            }
            src = sum / total;
            cov = 1.0;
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
            src = sprig_layer(vec2<i32>(p - v.rect.xy + v.radii.xy));
        }
        case IMAGE: {
            // Times its tint, sRGB with straight alpha in aux1.w's bytes, red lowest (cpu.rs `tint_factors`).
            cov = joined_coverage(v.rect, v.radii, v.aux1.z, x, p, lc);
            let t = vec4<f32>(vec4(v.aux1.w & 0xffu, (v.aux1.w >> 8u) & 0xffu, (v.aux1.w >> 16u) & 0xffu, v.aux1.w >> 24u)) / 255.0;
            src = image_color(v, lc) * vec4(t.rgb * t.a, t.a);
        }
        case HOST: {
            // A canvas the host drew into a texture whose top-left corner is page pixel aux0.xy.
            let texel = vec2<i32>(p - v.aux0.xy);
            cov = coverage(v.rect, v.radii, p);
            src = sprig_layer(texel);
        }
        default: {}
    }
    cov = max(cov, 0.0) * clip_coverage(v.head.z, p);
    return src * cov;
}
