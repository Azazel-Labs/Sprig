// Sprig's vector effects: one instance per shape, its coverage from a signed distance. The math is mirrored
// line for line by shade.rs, the CPU reference: keep the two in step.
//
// This is the math alone: it reads its uniform through `sprig_fx_globals` and is entered through `sprig_fx_vertex`
// and `sprig_fx_fragment`. fx_wgpu.wgsl gives the wgpu bindings, and sprig-capi-gen translates this part to HLSL.

struct Globals {
    size: vec2<f32>,
    offset: vec2<f32>,
    scale: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
}

const SEGMENT: u32 = 0u;
const DISC: u32 = 1u;
const ARC: u32 = 2u;
const PIE: u32 = 3u;
const RECT: u32 = 4u;
const KIND: u32 = 0xffu;
const CAP_START: u32 = 8u;
const CAP_END: u32 = 10u;
const JOIN_START: u32 = 4096u;
const JOIN_END: u32 = 8192u;
const ADD: u32 = 16384u;
const DASHED: u32 = 32768u;

struct Inst {
    @location(0) u: vec4<u32>,
    @location(1) ab: vec4<f32>,
    @location(2) pn: vec4<f32>,
    @location(3) rg: vec4<f32>,
    @location(4) dash: vec4<f32>,
}

struct Vary {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) u: vec4<u32>,
    @location(1) @interpolate(flat) ab: vec4<f32>,
    @location(2) @interpolate(flat) pn: vec4<f32>,
    @location(3) @interpolate(flat) rg: vec4<f32>,
    @location(4) @interpolate(flat) dash: vec4<f32>,
}

fn unit(v: vec2<f32>) -> vec2<f32> {
    let l = length(v);
    if l > 0.0 {
        return v / l;
    }
    return vec2(1.0, 0.0);
}

fn joint_side(v: vec2<f32>, d0: vec2<f32>, d1: vec2<f32>, p: vec2<f32>) -> f32 {
    var n = d0 + d1;
    if dot(n, n) < 1e-12 {
        n = d1;
    }
    return dot(p - v, n);
}

// Pixels under a half-width this thin draw it half a pixel and fade by how much thinner it is: (r, alpha).
fn thin(r: f32, scale: f32) -> vec2<f32> {
    let px = r * scale;
    if px < 0.5 {
        return vec2(0.5 / scale, 2.0 * px);
    }
    return vec2(r, 1.0);
}

// Shape `i`'s corner `vi` (0 to 5, a triangle list), in clip space with +y up as in wgpu, Direct3D and Metal.
fn sprig_fx_vertex(vi: u32, i: Inst) -> Vary {
    let g = sprig_fx_globals();
    // (0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1): worked out rather than looked up, as an array constructor
    // becomes a typedef in HLSL, which Unreal's dead-code remover drops.
    let corner = vec2(f32(vi == 1u || vi >= 4u), f32(vi == 2u || vi == 3u || vi == 5u));
    let kind = i.u.x & KIND;
    let pad = i.rg.z + (i.dash.w + 3.0) / g.scale;
    var p: vec2<f32>;
    if kind == SEGMENT {
        let a = i.ab.xy;
        let d = i.ab.zw - a;
        let l = length(d);
        let dir = unit(d);
        let n = vec2(-dir.y, dir.x);
        let r = 2.0 * max(i.rg.x, i.rg.y) + pad + 0.5 / g.scale;
        p = a + dir * mix(-r, l + r, corner.x) + n * mix(-r, r, corner.y);
    } else {
        let c = i.ab.xy;
        var half: vec2<f32>;
        if kind == RECT {
            half = i.ab.zw + vec2(i.rg.y + pad + 0.5 / g.scale);
        } else {
            half = vec2(i.rg.x + i.rg.y + pad + 0.5 / g.scale);
        }
        p = c + mix(-half, half, corner);
    }
    let px = p * g.scale + g.offset;
    var out: Vary;
    out.pos = vec4(px / g.size * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    out.u = i.u;
    out.ab = i.ab;
    out.pn = i.pn;
    out.rg = i.rg;
    out.dash = i.dash;
    return out;
}

// The premultiplied color fragment v gives its pixel, to blend source-over (One, OneMinusSrcAlpha).
fn sprig_fx_fragment(v: Vary) -> vec4<f32> {
    let g = sprig_fx_globals();
    let p = (v.pos.xy - g.offset) / g.scale;
    let scale = g.scale;
    let flags = v.u.x;
    let kind = flags & KIND;
    var alpha = 1.0;
    var t = 0.0;
    var d: f32;
    if kind == SEGMENT {
        let a = v.ab.xy;
        let b = v.ab.zw;
        let dv = b - a;
        let l = length(dv);
        let dir = unit(dv);
        if (flags & JOIN_START) != 0u && joint_side(a, unit(a - v.pn.xy), dir, p) < 0.0 {
            return vec4(0.0);
        }
        if (flags & JOIN_END) != 0u && joint_side(b, dir, unit(v.pn.zw - b), p) >= 0.0 {
            return vec4(0.0);
        }
        let q = p - a;
        let u = dot(q, dir);
        let perp = abs(q.x * dir.y - q.y * dir.x);
        if l > 0.0 {
            t = clamp(u / l, 0.0, 1.0);
        }
        let th = thin(v.rg.x + (v.rg.y - v.rg.x) * t, scale);
        let r = th.x;
        alpha = th.y;
        var along = max(-u, u - l);
        if (flags & DASHED) != 0u {
            let on = v.dash.x;
            let off = v.dash.y;
            let period = on + off;
            let s = v.dash.z + clamp(u, 0.0, l);
            let m = s - period * floor(s / period);
            var da: f32;
            if m <= on {
                da = -min(m, on - m);
            } else {
                da = min(m - on, period - m);
            }
            along = max(along, da);
        }
        var cap: u32;
        if u < l * 0.5 {
            cap = (flags >> CAP_START) & 3u;
        } else {
            cap = (flags >> CAP_END) & 3u;
        }
        if cap == 1u {
            d = max(along, perp - r);
        } else if cap == 2u {
            d = max(along - r, perp - r);
        } else {
            d = length(vec2(max(along, 0.0), perp)) - r;
        }
    } else if kind == DISC {
        let dist = length(p - v.ab.xy);
        if v.rg.y > 0.0 {
            let th = thin(v.rg.y, scale);
            alpha = th.y;
            d = abs(dist - v.rg.x) - th.x;
        } else {
            let th = thin(v.rg.x, scale);
            alpha = th.y * th.y;
            d = dist - th.x;
            if th.x > 0.0 {
                t = min(dist / th.x, 1.0);
            }
        }
    } else if kind == ARC || kind == PIE {
        let mid = v.pn.xy;
        let sc = v.pn.zw;
        let q0 = p - v.ab.xy;
        var q = vec2(dot(q0, mid), -q0.x * mid.y + q0.y * mid.x);
        let half = atan2(sc.y, sc.x);
        let angle = atan2(q.y, q.x);
        q.y = abs(q.y);
        let cross = sc.x * q.y - sc.y * q.x;
        let r = v.rg.x;
        if kind == ARC {
            if half > 0.0 {
                t = clamp(0.5 + angle / (2.0 * half), 0.0, 1.0);
            }
            let th = thin(v.rg.y, scale);
            alpha = th.y;
            if cross > 0.0 {
                d = length(q - sc * r) - th.x;
            } else {
                d = abs(length(q) - r) - th.x;
            }
        } else {
            if r > 0.0 {
                t = min(length(q) / r, 1.0);
            }
            let l = length(q) - r;
            let k = clamp(dot(q, sc), 0.0, r);
            let m = length(q - sc * k);
            d = max(l, m * sign(cross));
        }
    } else {
        let r = v.rg.x;
        let q = abs(p - v.ab.xy) - v.ab.zw + vec2(r);
        var box_d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
        if v.rg.y > 0.0 {
            let th = thin(v.rg.y, scale);
            alpha = th.y;
            box_d = abs(box_d) - th.x;
        }
        d = box_d;
    }
    let px = d * scale;
    let ramp = 1.0 + v.dash.w;
    let cover = clamp(0.5 - px / ramp, 0.0, 1.0) * alpha;
    var glow = 0.0;
    if v.rg.z > 0.0 {
        let k = clamp(1.0 - max(px, 0.0) / (v.rg.z * scale), 0.0, 1.0);
        glow = k * k * v.rg.w * alpha * (1.0 - cover);
    }
    let col = mix(unpack4x8unorm(v.u.y), unpack4x8unorm(v.u.z), t);
    let a = col.a * cover;
    let light = a + col.a * glow;
    var out_a = a;
    if (flags & ADD) != 0u {
        out_a = 0.0;
    }
    return vec4(col.rgb * light, out_a);
}
