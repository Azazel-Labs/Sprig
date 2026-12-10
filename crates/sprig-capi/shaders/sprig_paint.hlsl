// Sprig's paint shader, its math: written by sprig-capi-gen from crates/sprig-render/src/paint.wgsl
// with naga. Don't edit it: change the WGSL and run `cargo run -p sprig-capi-gen`.
//
// It's the math the wgpu renderer runs, so the two can't drift. It compiles as HLSL 2018 and 2021 (dxc) and as
// Slang. It reads records only through the sprig_* functions it declares, which the bindings define:
// sprig_paint_bindings.hlsl binds them as the wgpu renderer does, and an engine that binds its own way writes its
// own. Enter it through sprig_vertex and sprig_fragment. sprig.h's "The paint pipeline" says what the records hold.

#ifndef SPRIG_PAINT_HLSL
#define SPRIG_PAINT_HLSL

struct Globals {
    float2 size;
    float2 origin;
    uint tracks;
    int _end_pad_0;
};

struct Clip {
    float4 rect;
    float4 radii;
    float4 bounds;
    uint parent;
    uint xform;
    uint alpha;
    uint flags;
};

struct Xform {
    float4 m;
    float4 t;
    float4 im;
    float4 it;
};

struct Stop {
    float offset;
    uint color;
};

struct Instance {
    float4 rect : LOC0;
    uint4 head : LOC1;
    uint color : LOC2;
};

struct Cold {
    float4 radii;
    float4 aux0_;
    uint4 aux1_;
    uint4 tail;
};

struct Track {
    uint4 head;
    float4 ease;
    uint4 a;
    uint4 b;
};

struct Varyings {
    float4 position : SV_Position;
    nointerpolation float4 rect : LOC0;
    nointerpolation float4 radii : LOC1;
    nointerpolation float4 aux0_ : LOC2;
    nointerpolation uint4 aux1_ : LOC3;
    nointerpolation uint4 head : LOC4;
    nointerpolation uint4 tail : LOC5;
    nointerpolation float alpha : LOC6;
};

struct Mix {
    uint4 a;
    uint4 b;
    float e;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

static const uint FILL = 0u;
static const uint LINEAR = 1u;
static const uint RADIAL = 2u;
static const uint BORDER = 3u;
static const uint ONE_COLOR = 16u;
static const uint DOTTED = 32u;
static const uint REPEATING = 1u;
static const uint TILED = 2u;
static const uint TILE_X = 4u;
static const uint TILE_Y = 8u;
static const uint SHADOW = 4u;
static const uint INSET = 5u;
static const uint GLYPH = 6u;
static const uint BARE_GLYPH = 16u;
static const uint LAYER = 7u;
static const uint HOST = 8u;
static const uint MASKED = 9u;
static const uint CONIC = 10u;
static const uint IMAGE = 11u;
static const uint BLUR = 12u;
static const uint BLUR_DOWN = 1u;
static const int MAX_BLUR_REACH = int(512);
static const uint FIELD = 13u;
static const float FIELD_RANGE = 8.0;
static const uint LAYER_MATRIX = 1u;
static const uint IMAGE_NEAREST = 1u;
static const uint IMAGE_REPEAT_X = 2u;
static const uint IMAGE_REPEAT_Y = 4u;
static const uint IMAGE_JOIN_TOP = 8u;
static const uint IMAGE_JOIN_RIGHT = 16u;
static const uint IMAGE_JOIN_BOTTOM = 32u;
static const uint IMAGE_JOIN_LEFT = 64u;
static const float JOIN_PAST = 1024.0;
static const float TAU = 6.2831855;
static const uint FADES = 1u;
static const uint ANIMATION = 65536u;

// What the bindings define: each record or texel the math reads, by its index or position.
Globals sprig_globals();
Clip sprig_clip(uint i);
Stop sprig_stop(uint i);
Xform sprig_xform(uint i);
Cold sprig_cold(uint i);
float sprig_atlas(int2 p);
float4 sprig_image(int2 p);
float4 sprig_layer(int2 p);
float4 sprig_mask_layer(int2 p);

Xform ConstructXform(float4 arg0, float4 arg1, float4 arg2, float4 arg3) {
    Xform ret = (Xform)0;
    ret.m = arg0;
    ret.t = arg1;
    ret.im = arg2;
    ret.it = arg3;
    return ret;
}

Xform xform(uint x)
{
    const Xform _e1 = sprig_xform(x);
    if (_e1.it.w == 0.0) {
        const Xform xform_2 = _e1;
        return xform_2;
    }
    const Xform _e9 = sprig_xform(asuint(_e1.it.z));
    float2 d_2 = _e1.t.xy;
    float2 t_9 = float2((((_e9.m.x * d_2.x) + (_e9.m.z * d_2.y)) + _e9.t.x), (((_e9.m.y * d_2.x) + (_e9.m.w * d_2.y)) + _e9.t.y));
    const Xform xform_3 = ConstructXform(_e9.m, float4(t_9, _e9.t.zw), _e9.im, float4((_e9.it.xy - d_2), 0.0, 0.0));
    return xform_3;
}

float2 to_device(Xform f, float2 p)
{
    return float2((((f.m.x * p.x) + (f.m.z * p.y)) + f.t.x), (((f.m.y * p.x) + (f.m.w * p.y)) + f.t.y));
}

float4 device_bounds(uint x_1, float4 b)
{
    if (x_1 == 0u) {
        return b;
    }
    const Xform _e4 = xform(x_1);
    if (_e4.t.w == 0.0) {
        return (b + float4(_e4.t.xy, _e4.t.xy));
    }
    const float2 _e16 = to_device(_e4, b.xy);
    const float2 _e18 = to_device(_e4, b.zy);
    const float2 _e20 = to_device(_e4, b.xw);
    const float2 _e22 = to_device(_e4, b.zw);
    float2 lo_1 = min(min(_e16, _e18), min(_e20, _e22));
    float2 hi_1 = max(max(_e16, _e18), max(_e20, _e22));
    return float4((lo_1 - (1.0).xx), (hi_1 + (1.0).xx));
}

float2 local(uint x_2, float2 c)
{
    if (x_2 == 0u) {
        return c;
    }
    const Xform _e4 = xform(x_2);
    if (_e4.t.w == 0.0) {
        return (c - _e4.t.xy);
    }
    return float2((((_e4.im.x * c.x) + (_e4.im.z * c.y)) + _e4.it.x), (((_e4.im.y * c.x) + (_e4.im.w * c.y)) + _e4.it.y));
}

Cold ConstructCold(float4 arg0, float4 arg1, uint4 arg2, uint4 arg3) {
    Cold ret = (Cold)0;
    ret.radii = arg0;
    ret.aux0_ = arg1;
    ret.aux1_ = arg2;
    ret.tail = arg3;
    return ret;
}

Track ConstructTrack(uint4 arg0, float4 arg1, uint4 arg2, uint4 arg3) {
    Track ret = (Track)0;
    ret.head = arg0;
    ret.ease = arg1;
    ret.a = arg2;
    ret.b = arg3;
    return ret;
}

Track track(uint k)
{
    const Globals _e1 = sprig_globals();
    const Cold _e4 = sprig_cold((_e1.tracks + k));
    const Track track_1 = ConstructTrack(asuint(_e4.radii), _e4.aux0_, _e4.aux1_, _e4.tail);
    return track_1;
}

float bezier(float a, float b_1, float s)
{
    float r_2 = (1.0 - s);
    return ((((((3.0 * r_2) * r_2) * s) * a) + ((((3.0 * r_2) * s) * s) * b_1)) + ((s * s) * s));
}

float ease(Track tr, float t0_)
{
    float step_ = (float)0;
    bool local_1 = (bool)0;
    float jumps = (float)0;
    bool local_2 = (bool)0;
    bool local_3 = (bool)0;
    bool local_4 = (bool)0;
    float lo = 0.0;
    float hi = 1.0;
    uint k_1 = 0u;

    float t_10 = clamp(t0_, 0.0, 1.0);
    if ((tr.head.x & 255u) == 1u) {
        float n_2 = float(max(tr.head.y, 1u));
        uint position_2 = (tr.head.x >> 8u);
        step_ = floor((t_10 * n_2));
        if (!((position_2 == 0u))) {
            local_1 = (position_2 == 3u);
        } else {
            local_1 = true;
        }
        bool _e31 = local_1;
        if (_e31) {
            float _e32 = step_;
            step_ = (_e32 + 1.0);
        }
        jumps = n_2;
        if (position_2 == 2u) {
            jumps = max((n_2 - 1.0), 1.0);
        } else {
            if (position_2 == 3u) {
                jumps = (n_2 + 1.0);
            }
        }
        float _e46 = step_;
        float _e47 = jumps;
        float _e49 = jumps;
        return (min(_e46, _e47) / _e49);
    }
    float4 p_13 = tr.ease;
    if (p_13.x == p_13.y) {
        local_2 = (p_13.z == p_13.w);
    } else {
        local_2 = false;
    }
    bool _e61 = local_2;
    if (!(_e61)) {
        local_3 = (t_10 == 0.0);
    } else {
        local_3 = true;
    }
    bool _e68 = local_3;
    if (!(_e68)) {
        local_4 = (t_10 == 1.0);
    } else {
        local_4 = true;
    }
    bool _e75 = local_4;
    if (_e75) {
        return t_10;
    }
    uint2 loop_bound = uint2(4294967295u, 4294967295u);
    bool loop_init = true;
    while(true) {
        if (all(loop_bound == uint2(0u, 0u))) { break; }
        loop_bound -= uint2(loop_bound.y == 0u, 1u);
        if (!loop_init) {
            uint _e95 = k_1;
            k_1 = (_e95 + 1u);
        }
        loop_init = false;
        uint _e82 = k_1;
        if (_e82 < 20u) {
        } else {
            break;
        }
        {
            float _e85 = lo;
            float _e86 = hi;
            float mid = (0.5 * (_e85 + _e86));
            const float _e92 = bezier(p_13.x, p_13.z, mid);
            if (_e92 < t_10) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
    float _e99 = lo;
    float _e100 = hi;
    const float _e104 = bezier(p_13.y, p_13.w, (0.5 * (_e99 + _e100)));
    return _e104;
}

float progress(Track tr_1)
{
    float t = 1.0;

    const Track _e2 = track(0u);
    float time = asfloat(_e2.head.z);
    float start_2 = asfloat(tr_1.head.z);
    float duration = asfloat(tr_1.head.w);
    if (time < start_2) {
        return 0.0;
    }
    if (duration > 0.0) {
        t = ((time - start_2) / duration);
    }
    float _e20 = t;
    const float _e21 = ease(tr_1, _e20);
    return _e21;
}

float directed(uint d, float n, float f_1)
{
    bool backward = (bool)0;

    bool odd = ((n - (2.0 * floor((n * 0.5)))) == 1.0);
    backward = (d == 1u);
    if (d == 2u) {
        backward = odd;
    } else {
        if (d == 3u) {
            backward = !(odd);
        }
    }
    bool _e21 = backward;
    return (_e21 ? (1.0 - f_1) : f_1);
}

float animation_progress(Track tr_2)
{
    float elapsed = (float)0;
    bool local_5 = (bool)0;
    bool local_6 = (bool)0;
    bool local_7 = (bool)0;
    bool local_8 = (bool)0;
    bool local_9 = (bool)0;

    const Track _e2 = track(0u);
    float time_1 = asfloat(_e2.head.z);
    uint d_3 = ((tr_2.head.y >> 8u) & 3u);
    uint fill = ((tr_2.head.y >> 10u) & 3u);
    elapsed = (time_1 - asfloat(tr_2.head.z));
    if ((tr_2.head.y & 4096u) != 0u) {
        elapsed = tr_2.ease.y;
    }
    float _e31 = elapsed;
    if (_e31 < 0.0) {
        const float _e36 = directed(d_3, 0.0, 0.0);
        return (((fill & 2u) != 0u) ? _e36 : -1.0);
    }
    float duration_1 = asfloat(tr_2.head.w);
    float iterations = tr_2.ease.x;
    if (!((duration_1 <= 0.0))) {
        if (iterations >= 0.0) {
            float _e57 = elapsed;
            local_6 = (_e57 >= (duration_1 * iterations));
        } else {
            local_6 = false;
        }
        bool _e61 = local_6;
        local_5 = _e61;
    } else {
        local_5 = true;
    }
    bool _e63 = local_5;
    if (_e63) {
        if (!(((fill & 1u) == 0u))) {
            local_7 = (iterations < 0.0);
        } else {
            local_7 = true;
        }
        bool _e74 = local_7;
        if (_e74) {
            const float _e77 = directed(d_3, 0.0, 1.0);
            if (iterations < 0.0) {
                local_8 = ((fill & 1u) != 0u);
            } else {
                local_8 = false;
            }
            bool _e87 = local_8;
            return (_e87 ? _e77 : -1.0);
        }
        if (iterations > 0.0) {
            local_9 = (frac(iterations) == 0.0);
        } else {
            local_9 = false;
        }
        bool whole = local_9;
        const float _e106 = directed(d_3, (whole ? (iterations - 1.0) : floor(iterations)), (whole ? 1.0 : frac(iterations)));
        return _e106;
    }
    float _e107 = elapsed;
    float it = (_e107 / duration_1);
    const float _e111 = directed(d_3, floor(it), frac(it));
    return _e111;
}

Mix ConstructMix(uint4 arg0, uint4 arg1, float arg2) {
    Mix ret = (Mix)0;
    ret.a = arg0;
    ret.b = arg1;
    ret.e = arg2;
    return ret;
}

Mix track_mix(uint k_2)
{
    uint at = 0u;
    uint i_2 = 1u;
    float t_1 = 1.0;

    const Track _e1 = track(k_2);
    if ((_e1.head.x & ANIMATION) == 0u) {
        const float _e10 = progress(_e1);
        const Mix mix = ConstructMix(_e1.a, _e1.b, _e10);
        return mix;
    }
    const float _e12 = animation_progress(_e1);
    if (_e12 < 0.0) {
        const Mix mix_1 = ConstructMix(_e1.b, _e1.b, 0.0);
        return mix_1;
    }
    uint first = asuint(_e1.ease.z);
    uint n_3 = (_e1.head.y & 255u);
    uint2 loop_bound_1 = uint2(4294967295u, 4294967295u);
    bool loop_init_1 = true;
    while(true) {
        if (all(loop_bound_1 == uint2(0u, 0u))) { break; }
        loop_bound_1 -= uint2(loop_bound_1.y == 0u, 1u);
        if (!loop_init_1) {
            uint _e43 = i_2;
            i_2 = (_e43 + 1u);
        }
        loop_init_1 = false;
        uint _e30 = i_2;
        if ((_e30 + 1u) < n_3) {
        } else {
            break;
        }
        {
            uint _e34 = i_2;
            const Track _e36 = track((first + _e34));
            if (asfloat(_e36.head.z) <= _e12) {
                uint _e41 = i_2;
                at = _e41;
            }
        }
    }
    uint _e45 = at;
    const Track _e47 = track((first + _e45));
    uint _e48 = at;
    const Track _e55 = track((first + min((_e48 + 1u), (n_3 - 1u))));
    float span = (asfloat(_e55.head.z) - asfloat(_e47.head.z));
    if (span > 0.0) {
        t_1 = ((_e12 - asfloat(_e47.head.z)) / span);
    }
    float _e74 = t_1;
    const float _e75 = ease(_e47, _e74);
    const Mix mix_2 = ConstructMix(_e47.a, _e55.a, _e75);
    return mix_2;
}

float4 premul(uint c_1)
{
    float4 v_5 = (float4(c_1 & 0xFF, c_1 >> 8 & 0xFF, c_1 >> 16 & 0xFF, c_1 >> 24) / 255.0);
    return float4((v_5.xyz * v_5.w), v_5.w);
}

uint mix_color(uint a_1, uint b_2, float e)
{
    const float4 _e3 = premul(a_1);
    const float4 _e4 = premul(b_2);
    float4 m_2 = clamp((_e3 + ((_e4 - _e3) * e)), (0.0).xxxx, (1.0).xxxx);
    if (m_2.w <= 0.0) {
        return 0u;
    }
    float4 _e25 = float4(min((m_2.xyz / (m_2.w).xxx), (1.0).xxx), m_2.w);
    return (uint(round(clamp(_e25[0], 0.0, 1.0) * 255.0)) | uint(round(clamp(_e25[1], 0.0, 1.0) * 255.0)) << 8 | uint(round(clamp(_e25[2], 0.0, 1.0) * 255.0)) << 16 | uint(round(clamp(_e25[3], 0.0, 1.0) * 255.0)) << 24);
}

Clip ConstructClip(float4 arg0, float4 arg1, float4 arg2, uint arg3, uint arg4, uint arg5, uint arg6) {
    Clip ret = (Clip)0;
    ret.rect = arg0;
    ret.radii = arg1;
    ret.bounds = arg2;
    ret.parent = arg3;
    ret.xform = arg4;
    ret.alpha = arg5;
    ret.flags = arg6;
    return ret;
}

float fade_of(uint c_2)
{
    float a_2 = 1.0;
    uint k_3 = (uint)0;
    bool local_10 = (bool)0;
    float o = (float)0;

    const Clip _e3 = sprig_clip(c_2);
    k_3 = _e3.alpha;
    uint2 loop_bound_2 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_2 == uint2(0u, 0u))) { break; }
        loop_bound_2 -= uint2(loop_bound_2.y == 0u, 1u);
        uint _e6 = k_3;
        if (_e6 != 0u) {
            float _e11 = a_2;
            local_10 = (_e11 > 0.0);
        } else {
            local_10 = false;
        }
        bool _e15 = local_10;
        if (_e15) {
        } else {
            break;
        }
        {
            uint _e16 = k_3;
            const Clip _e17 = sprig_clip(_e16);
            o = _e17.rect.x;
            uint t_11 = (_e17.flags >> 16u);
            if (t_11 != 0u) {
                const Mix _e26 = track_mix(t_11);
                float start_3 = asfloat(_e26.a.x);
                o = clamp((start_3 + ((asfloat(_e26.b.x) - start_3) * _e26.e)), 0.0, 1.0);
            }
            float _e40 = a_2;
            float _e41 = o;
            a_2 = (_e40 * _e41);
            const Clip _e44 = sprig_clip(_e17.parent);
            k_3 = _e44.alpha;
        }
    }
    float _e46 = a_2;
    return _e46;
}

Varyings sprig_vertex(uint vi_1, Instance inst_1)
{
    uint kind = (uint)0;
    Cold rest = (Cold)0;
    float4 b_3 = (float4)0;
    Varyings out_ = (Varyings)0;

    kind = (inst_1.head.x & 65535u);
    uint follows = (inst_1.head.x >> 16u);
    uint more = inst_1.head.w;
    uint _e14 = kind;
    if (_e14 == BARE_GLYPH) {
        kind = GLYPH;
        rest.aux0_ = float4(float((more & 65535u)), float((more >> 16u)), 0.0, 0.0);
    } else {
        const Cold _e28 = sprig_cold(more);
        rest = _e28;
    }
    b_3 = float4(inst_1.rect.xy, (inst_1.rect.xy + inst_1.rect.zw));
    uint _e38 = kind;
    if (_e38 == SHADOW) {
        uint _e43 = rest.tail.x;
        float pad = ((3.0 * asfloat(_e43)) + 1.0);
        float4 _e49 = b_3;
        b_3 = (_e49 + float4(-(pad), -(pad), pad, pad));
    }
    float4 _e56 = b_3;
    const float4 _e57 = device_bounds(inst_1.head.z, _e56);
    b_3 = _e57;
    const Clip _e60 = sprig_clip(inst_1.head.y);
    float4 cb = _e60.bounds;
    float4 _e62 = b_3;
    float4 _e66 = b_3;
    b_3 = float4(max(_e62.xy, cb.xy), min(_e66.zw, cb.zw));
    float4 _e71 = b_3;
    float4 _e74 = b_3;
    b_3 = float4(floor(_e71.xy), ceil(_e74.zw));
    float4 _e78 = b_3;
    float4 _e80 = b_3;
    float4 _e82 = b_3;
    b_3 = float4(_e78.xy, max(_e80.zw, _e82.xy));
    const float _e88 = fade_of(inst_1.head.y);
    if (_e88 <= 0.0) {
        float4 _e91 = b_3;
        float4 _e93 = b_3;
        b_3 = float4(_e91.xy, _e93.xy);
    }
    float2 corner_1 = float2(float((vi_1 & 1u)), float((vi_1 >> 1u)));
    float4 _e103 = b_3;
    float4 _e105 = b_3;
    float2 p_14 = lerp(_e103.xy, _e105.zw, corner_1);
    const Globals _e108 = sprig_globals();
    float2 ndc = ((((p_14 - _e108.origin) / _e108.size) * 2.0) - (1.0).xx);
    out_.position = float4(ndc.x, -(ndc.y), 0.0, 1.0);
    out_.rect = inst_1.rect;
    float4 _e130 = rest.radii;
    out_.radii = _e130;
    float4 _e133 = rest.aux0_;
    out_.aux0_ = _e133;
    uint4 _e136 = rest.aux1_;
    out_.aux1_ = _e136;
    uint _e139 = kind;
    out_.head = uint4(inst_1.color, _e139, inst_1.head.yz);
    uint4 _e145 = rest.tail;
    out_.tail = _e145;
    out_.alpha = _e88;
    if (follows != 0u) {
        const Mix _e149 = track_mix(follows);
        float e_1 = _e149.e;
        uint _e151 = kind;
        if (_e151 == LAYER) {
            float a_3 = asfloat(_e149.a.x);
            out_.tail.x = asuint(clamp((a_3 + ((asfloat(_e149.b.x) - a_3) * e_1)), 0.0, 1.0));
        } else {
            uint _e169 = kind;
            if (_e169 == BORDER) {
                const uint _e177 = mix_color(_e149.a.x, _e149.b.x, e_1);
                const uint _e182 = mix_color(_e149.a.y, _e149.b.y, e_1);
                const uint _e187 = mix_color(_e149.a.z, _e149.b.z, e_1);
                const uint _e192 = mix_color(_e149.a.w, _e149.b.w, e_1);
                out_.aux1_ = uint4(_e177, _e182, _e187, _e192);
                uint _e196 = out_.tail.w;
                out_.tail.w = (_e196 & 4294967279u);
            } else {
                const uint _e205 = mix_color(_e149.a.x, _e149.b.x, e_1);
                out_.head.x = _e205;
            }
        }
    }
    Varyings _e206 = out_;
    const Varyings varyings = _e206;
    return varyings;
}

float3 edge(float4 rect, float4 radii, float2 p_1)
{
    float r = (float)0;
    bool local_11 = (bool)0;

    float2 h = (rect.zw * 0.5);
    float2 q0_ = (p_1 - (rect.xy + h));
    if (q0_.x < 0.0) {
        r = ((q0_.y < 0.0) ? radii.x : radii.w);
    } else {
        r = ((q0_.y < 0.0) ? radii.y : radii.z);
    }
    float _e25 = r;
    r = min(_e25, min(h.x, h.y));
    float _e32 = r;
    float2 q = ((abs(q0_) - h) + (_e32).xx);
    float2 s_2 = float2(((q0_.x < 0.0) ? -1.0 : 1.0), ((q0_.y < 0.0) ? -1.0 : 1.0));
    if (q.x > 0.0) {
        local_11 = (q.y > 0.0);
    } else {
        local_11 = false;
    }
    bool _e57 = local_11;
    if (_e57) {
        float l = sqrt(((q.x * q.x) + (q.y * q.y)));
        float _e66 = r;
        return float3((l - _e66), ((s_2 * q) / (l).xx));
    }
    float _e75 = r;
    float d_4 = (max(q.x, q.y) - _e75);
    if (q.x > q.y) {
        return float3(d_4, s_2.x, 0.0);
    }
    return float3(d_4, 0.0, s_2.y);
}

float edge_coverage(float d_1, float2 n_1)
{
    float near = 1.0;

    float2 m_3 = abs(n_1);
    float a_4 = max(m_3.x, m_3.y);
    float b_4 = min(m_3.x, m_3.y);
    float flat = ((a_4 - b_4) * 0.5);
    float end = ((a_4 + b_4) * 0.5);
    float t_12 = abs(d_1);
    if (t_12 <= flat) {
        near = (0.5 + (t_12 / a_4));
    } else {
        if (t_12 < end) {
            float u = (end - t_12);
            near = (1.0 - ((u * u) / ((2.0 * a_4) * b_4)));
        }
    }
    float _e31 = near;
    float _e34 = near;
    return ((d_1 <= 0.0) ? _e34 : (1.0 - _e31));
}

float coverage(float4 rect_1, float4 radii_1, float2 p_2)
{
    if (all((radii_1 <= (0.0).xxxx))) {
        float w_1 = clamp((min((p_2.x + 1.0), (rect_1.x + rect_1.z)) - max(p_2.x, rect_1.x)), 0.0, 1.0);
        float h_1 = clamp((min((p_2.y + 1.0), (rect_1.y + rect_1.w)) - max(p_2.y, rect_1.y)), 0.0, 1.0);
        return (w_1 * h_1);
    }
    const float3 _e39 = edge(rect_1, radii_1, (p_2 + (0.5).xx));
    const float _e42 = edge_coverage(_e39.x, _e39.yz);
    return _e42;
}

float coverage_x(float4 rect_2, float4 radii_2, uint x_3, float2 p_3)
{
    if (x_3 == 0u) {
        const float _e6 = coverage(rect_2, radii_2, p_3);
        return _e6;
    }
    const Xform _e7 = xform(x_3);
    if (_e7.t.w == 0.0) {
        const float _e15 = coverage(rect_2, radii_2, (p_3 - _e7.t.xy));
        return _e15;
    }
    const float2 _e19 = local(x_3, (p_3 + (0.5).xx));
    const float3 _e20 = edge(rect_2, radii_2, _e19);
    float2 g_1 = float2(((_e7.im.x * _e20.y) + (_e7.im.y * _e20.z)), ((_e7.im.z * _e20.y) + (_e7.im.w * _e20.z)));
    float len_2 = sqrt(((g_1.x * g_1.x) + (g_1.y * g_1.y)));
    if (len_2 <= 0.0) {
        return 0.0;
    }
    const float _e55 = edge_coverage((_e20.x * len_2), (g_1 / (len_2).xx));
    return _e55;
}

float joined_coverage(float4 rect_3, float4 radii_3, uint flags, uint x_4, float2 p_4, float2 lc)
{
    bool local_12 = (bool)0;
    bool local_13 = (bool)0;
    bool local_14 = (bool)0;
    bool local_15 = (bool)0;
    bool local_16 = (bool)0;
    bool local_17 = (bool)0;
    bool local_18 = (bool)0;
    bool local_19 = (bool)0;
    bool local_20 = (bool)0;
    bool local_21 = (bool)0;

    bool top = ((flags & IMAGE_JOIN_TOP) != 0u);
    bool right = ((flags & IMAGE_JOIN_RIGHT) != 0u);
    bool bottom = ((flags & IMAGE_JOIN_BOTTOM) != 0u);
    bool left = ((flags & IMAGE_JOIN_LEFT) != 0u);
    if (!(top)) {
        local_12 = right;
    } else {
        local_12 = true;
    }
    bool _e26 = local_12;
    if (!(_e26)) {
        local_13 = bottom;
    } else {
        local_13 = true;
    }
    bool _e31 = local_13;
    if (!(_e31)) {
        local_14 = left;
    } else {
        local_14 = true;
    }
    bool _e36 = local_14;
    if (!(_e36)) {
        const float _e38 = coverage_x(rect_3, radii_3, x_4, p_4);
        return _e38;
    }
    if (top) {
        local_15 = (lc.y < rect_3.y);
    } else {
        local_15 = false;
    }
    bool _e45 = local_15;
    if (!(_e45)) {
        if (right) {
            local_17 = (lc.x >= (rect_3.x + rect_3.z));
        } else {
            local_17 = false;
        }
        bool _e57 = local_17;
        local_16 = _e57;
    } else {
        local_16 = true;
    }
    bool _e59 = local_16;
    if (!(_e59)) {
        if (bottom) {
            local_19 = (lc.y >= (rect_3.y + rect_3.w));
        } else {
            local_19 = false;
        }
        bool _e71 = local_19;
        local_18 = _e71;
    } else {
        local_18 = true;
    }
    bool _e73 = local_18;
    if (!(_e73)) {
        if (left) {
            local_21 = (lc.x < rect_3.x);
        } else {
            local_21 = false;
        }
        bool _e83 = local_21;
        local_20 = _e83;
    } else {
        local_20 = true;
    }
    bool _e85 = local_20;
    if (_e85) {
        return 0.0;
    }
    float t_13 = (top ? JOIN_PAST : 0.0);
    float r_3 = (right ? JOIN_PAST : 0.0);
    float b_5 = (bottom ? JOIN_PAST : 0.0);
    float l_1 = (left ? JOIN_PAST : 0.0);
    const float _e110 = coverage_x(float4((rect_3.x - l_1), (rect_3.y - t_13), ((rect_3.z + r_3) + l_1), ((rect_3.w + t_13) + b_5)), radii_3, x_4, p_4);
    return _e110;
}

int2 naga_f2i32(float2 value) {
    return int2(clamp(value, -2147483600.0, 2147483500.0));
}

float mask_texel(float2 base, float2 size, float2 i_4)
{
    bool local_22 = (bool)0;

    if (!(any((i_4 < (0.0).xx)))) {
        local_22 = any((i_4 >= size));
    } else {
        local_22 = true;
    }
    bool _e13 = local_22;
    if (_e13) {
        return 0.0;
    }
    const float _e17 = sprig_atlas(naga_f2i32((base + i_4)));
    return _e17;
}

float clip_mask(Clip k_4, float2 p_6)
{
    const float2 _e6 = local(k_4.xform, (p_6 + (0.5).xx));
    float2 u_1 = ((_e6 - k_4.rect.xy) - (0.5).xx);
    float2 i_12 = floor(u_1);
    float2 f_2 = (u_1 - i_12);
    float2 base_2 = k_4.radii.xy;
    float2 size_2 = k_4.rect.zw;
    const float _e19 = mask_texel(base_2, size_2, i_12);
    const float _e24 = mask_texel(base_2, size_2, (i_12 + float2(1.0, 0.0)));
    float top_1 = lerp(_e19, _e24, f_2.x);
    const float _e31 = mask_texel(base_2, size_2, (i_12 + float2(0.0, 1.0)));
    const float _e35 = mask_texel(base_2, size_2, (i_12 + (1.0).xx));
    float bottom_1 = lerp(_e31, _e35, f_2.x);
    return lerp(top_1, bottom_1, f_2.y);
}

float clip_coverage(uint clip_, float2 p_7)
{
    float c_3 = 1.0;
    uint i_5 = (uint)0;
    bool local_23 = (bool)0;

    i_5 = clip_;
    uint2 loop_bound_3 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_3 == uint2(0u, 0u))) { break; }
        loop_bound_3 -= uint2(loop_bound_3.y == 0u, 1u);
        uint _e5 = i_5;
        if (_e5 != 0u) {
            float _e10 = c_3;
            local_23 = (_e10 > 0.0);
        } else {
            local_23 = false;
        }
        bool _e14 = local_23;
        if (_e14) {
        } else {
            break;
        }
        {
            uint _e15 = i_5;
            const Clip _e16 = sprig_clip(_e15);
            if ((_e16.flags & FADES) != 0u) {
            } else {
                if (_e16.radii.w < 0.0) {
                    float _e26 = c_3;
                    const float _e27 = clip_mask(_e16, p_7);
                    c_3 = (_e26 * _e27);
                } else {
                    float _e29 = c_3;
                    const float _e33 = coverage_x(_e16.rect, _e16.radii, _e16.xform, p_7);
                    c_3 = (_e29 * _e33);
                }
            }
            i_5 = _e16.parent;
        }
    }
    float _e36 = c_3;
    return _e36;
}

float4 inset_radii(float4 r_1, float4 s_1)
{
    return max(float4((r_1.x - max(s_1.w, s_1.x)), (r_1.y - max(s_1.y, s_1.x)), (r_1.z - max(s_1.y, s_1.z)), (r_1.w - max(s_1.w, s_1.z))), (0.0).xxxx);
}

float erf(float x_5)
{
    float t_2 = (float)0;

    float s_3 = sign(x_5);
    float a_5 = abs(x_5);
    t_2 = (1.0 + ((0.278393 + ((0.230389 + (0.078108 * (a_5 * a_5))) * a_5)) * a_5));
    float _e15 = t_2;
    float _e16 = t_2;
    t_2 = (_e15 * _e16);
    float _e18 = t_2;
    float _e19 = t_2;
    return (s_3 - (s_3 / (_e18 * _e19)));
}

float gaussian(float x_6, float sigma)
{
    return (exp((-((x_6 * x_6)) / ((2.0 * sigma) * sigma))) / (2.5066283 * sigma));
}

float rounded_box_shadow_x(float x_7, float y, float sigma_1, float corner, float2 half_)
{
    float delta = min(((half_.y - corner) - abs(y)), 0.0);
    float curved = ((half_.x - corner) + sqrt(max(((corner * corner) - (delta * delta)), 0.0)));
    float k_5 = (0.70710677 / sigma_1);
    const float _e24 = erf(((x_7 - curved) * k_5));
    float lo_2 = (0.5 + (0.5 * _e24));
    const float _e31 = erf(((x_7 + curved) * k_5));
    float hi_2 = (0.5 + (0.5 * _e31));
    return (hi_2 - lo_2);
}

float shadow_value(float4 rect_4, float4 radii_4, float sigma_2, uint x_8, float2 p_8)
{
    float y_1 = (float)0;
    float value = 0.0;
    int i_6 = int(0);

    if (sigma_2 < 0.05) {
        const float _e7 = coverage_x(rect_4, radii_4, x_8, p_8);
        return _e7;
    }
    float corner_2 = min(max(max(radii_4.x, radii_4.y), max(radii_4.z, radii_4.w)), (min(rect_4.z, rect_4.w) * 0.5));
    float2 half_1 = (rect_4.zw * 0.5);
    const float2 _e27 = local(x_8, (p_8 + (0.5).xx));
    float2 q_1 = (_e27 - (rect_4.xy + half_1));
    float low = (q_1.y - half_1.y);
    float high = (q_1.y + half_1.y);
    float start_4 = clamp((-3.0 * sigma_2), low, high);
    float end_1 = clamp((3.0 * sigma_2), low, high);
    float step_1 = ((end_1 - start_4) / 4.0);
    y_1 = (start_4 + (step_1 * 0.5));
    uint2 loop_bound_4 = uint2(4294967295u, 4294967295u);
    bool loop_init_2 = true;
    while(true) {
        if (all(loop_bound_4 == uint2(0u, 0u))) { break; }
        loop_bound_4 -= uint2(loop_bound_4.y == 0u, 1u);
        if (!loop_init_2) {
            int _e71 = i_6;
            i_6 = asint(asuint(_e71) + asuint(int(1)));
        }
        loop_init_2 = false;
        int _e54 = i_6;
        if (_e54 < int(4)) {
        } else {
            break;
        }
        {
            float _e57 = value;
            float _e60 = y_1;
            const float _e62 = rounded_box_shadow_x(q_1.x, (q_1.y - _e60), sigma_2, corner_2, half_1);
            float _e63 = y_1;
            const float _e64 = gaussian(_e63, sigma_2);
            value = (_e57 + ((_e62 * _e64) * step_1));
            float _e68 = y_1;
            y_1 = (_e68 + step_1);
        }
    }
    float _e73 = value;
    return _e73;
}

int naga_mod(int lhs, int rhs) {
    int divisor = ((lhs == int(-2147483647 - 1) & rhs == -1) | (rhs == 0)) ? 1 : rhs;
    return lhs - (lhs / divisor) * divisor;
}

float4 image_texel(int2 base_1, int2 size_1, uint flags_1, int2 i_7)
{
    int2 wrapped = int2(naga_mod(asint(asuint(naga_mod(i_7.x, size_1.x)) + asuint(size_1.x)), size_1.x), naga_mod(asint(asuint(naga_mod(i_7.y, size_1.y)) + asuint(size_1.y)), size_1.y));
    int2 clamped = clamp(i_7, (int(0)).xx, asint(asuint(size_1) - asuint((int(1)).xx)));
    int x_10 = (((flags_1 & IMAGE_REPEAT_X) != 0u) ? wrapped.x : clamped.x);
    int y_2 = (((flags_1 & IMAGE_REPEAT_Y) != 0u) ? wrapped.y : clamped.y);
    const float4 _e41 = sprig_image(asint(asuint(base_1) + asuint(int2(x_10, y_2))));
    return _e41;
}

float4 color_matrix(Cold m, float4 c_4)
{
    float a_6 = clamp(dot(asfloat(m.tail), c_4), 0.0, 1.0);
    float3 rgb = float3(dot(m.radii, c_4), dot(m.aux0_, c_4), dot(asfloat(m.aux1_), c_4));
    return float4(clamp(rgb, (0.0).xxx, (a_6).xxx), a_6);
}

float4 image_color(Varyings v_1, float2 c_5)
{
    int2 base_3 = int2(uint2((v_1.aux1_.x & 65535u), (v_1.aux1_.x >> 16u)));
    int2 size_3 = int2(uint2((v_1.aux1_.y & 65535u), (v_1.aux1_.y >> 16u)));
    uint flags_2 = v_1.aux1_.z;
    float2 u_2 = ((c_5 - v_1.aux0_.xy) * v_1.aux0_.zw);
    if ((flags_2 & IMAGE_NEAREST) != 0u) {
        const float4 _e36 = image_texel(base_3, size_3, flags_2, naga_f2i32(floor(u_2)));
        return _e36;
    }
    float2 q_2 = (u_2 - (0.5).xx);
    float2 i_13 = floor(q_2);
    float2 f_3 = (q_2 - i_13);
    int2 k_6 = naga_f2i32(i_13);
    const float4 _e43 = image_texel(base_3, size_3, flags_2, k_6);
    const float4 _e48 = image_texel(base_3, size_3, flags_2, asint(asuint(k_6) + asuint(int2(int(1), int(0)))));
    float4 top_2 = lerp(_e43, _e48, f_3.x);
    const float4 _e55 = image_texel(base_3, size_3, flags_2, asint(asuint(k_6) + asuint(int2(int(0), int(1)))));
    const float4 _e60 = image_texel(base_3, size_3, flags_2, asint(asuint(k_6) + asuint(int2(int(1), int(1)))));
    float4 bottom_2 = lerp(_e55, _e60, f_3.x);
    return lerp(top_2, bottom_2, f_3.y);
}

Stop ConstructStop(float arg0, uint arg1) {
    Stop ret = (Stop)0;
    ret.offset = arg0;
    ret.color = arg1;
    return ret;
}

float4 sample_(uint start, uint count, float t_3)
{
    uint i_9 = 1u;

    if (count == 0u) {
        return (0.0).xxxx;
    }
    const Stop _e7 = sprig_stop(start);
    if (t_3 <= _e7.offset) {
        const float4 _e11 = premul(_e7.color);
        return _e11;
    }
    uint2 loop_bound_5 = uint2(4294967295u, 4294967295u);
    bool loop_init_3 = true;
    while(true) {
        if (all(loop_bound_5 == uint2(0u, 0u))) { break; }
        loop_bound_5 -= uint2(loop_bound_5.y == 0u, 1u);
        if (!loop_init_3) {
            uint _e42 = i_9;
            i_9 = (_e42 + 1u);
        }
        loop_init_3 = false;
        uint _e14 = i_9;
        if (_e14 < count) {
        } else {
            break;
        }
        {
            uint _e16 = i_9;
            const Stop _e20 = sprig_stop(((start + _e16) - 1u));
            uint _e21 = i_9;
            const Stop _e23 = sprig_stop((start + _e21));
            if (t_3 <= _e23.offset) {
                float span_1 = (_e23.offset - _e20.offset);
                float f_4 = ((span_1 > 0.0) ? ((t_3 - _e20.offset) / span_1) : 1.0);
                const float4 _e37 = premul(_e20.color);
                const float4 _e39 = premul(_e23.color);
                return lerp(_e37, _e39, f_4);
            }
        }
    }
    const Stop _e47 = sprig_stop(((start + count) - 1u));
    const float4 _e49 = premul(_e47.color);
    return _e49;
}

float4 path_paint(Varyings v_2, float2 c_6)
{
    float t_4 = (float)0;
    bool local_24 = (bool)0;

    float4 m_4 = v_2.radii;
    float2 q_3 = float2((((m_4.x * c_6.x) + (m_4.z * c_6.y)) + v_2.aux0_.z), (((m_4.y * c_6.x) + (m_4.w * c_6.y)) + v_2.aux0_.w));
    t_4 = q_3.x;
    if (v_2.aux1_.z != 0u) {
        float2 f_5 = asfloat(v_2.aux1_.xy);
        float2 d_5 = (q_3 - f_5);
        float a_7 = dot(d_5, d_5);
        float b_6 = dot(f_5, d_5);
        float cc = (dot(f_5, f_5) - 1.0);
        float s_4 = ((-(b_6) + sqrt(max(((b_6 * b_6) - (a_7 * cc)), 0.0))) / a_7);
        if (a_7 > 0.0) {
            local_24 = (s_4 > 0.0);
        } else {
            local_24 = false;
        }
        bool _e57 = local_24;
        t_4 = (_e57 ? (1.0 / s_4) : 0.0);
    }
    switch(v_2.aux1_.w) {
        case 1u: {
            float _e62 = t_4;
            float _e63 = t_4;
            float r_4 = (_e62 - (2.0 * floor((_e63 / 2.0))));
            t_4 = ((r_4 > 1.0) ? (2.0 - r_4) : r_4);
            break;
        }
        case 2u: {
            float _e75 = t_4;
            float _e76 = t_4;
            t_4 = (_e75 - floor(_e76));
            break;
        }
        default: {
            break;
        }
    }
    float _e83 = t_4;
    const float4 _e84 = sample_(v_2.tail.y, v_2.tail.w, _e83);
    return _e84;
}

float2 tiled(uint4 aux1_, float param, float2 lc_1)
{
    if ((aux1_.x & TILED) == 0u) {
        return lc_1;
    }
    float2 o_1 = asfloat(aux1_.yz);
    float2 s_5 = float2(asfloat(aux1_.w), param);
    float2 d_6 = (lc_1 - o_1);
    float2 w_2 = ((o_1 + d_6) - (s_5 * floor((d_6 / s_5))));
    return float2((((aux1_.x & TILE_X) != 0u) ? w_2.x : lc_1.x), (((aux1_.x & TILE_Y) != 0u) ? w_2.y : lc_1.y));
}

float tile_cut(uint4 aux1_1, float param_1, float4 rect_5, uint x_9, float2 p_10)
{
    bool local_25 = (bool)0;
    bool local_26 = (bool)0;
    bool local_27 = (bool)0;
    bool local_28 = (bool)0;
    bool local_29 = (bool)0;
    bool local_30 = (bool)0;
    bool local_31 = (bool)0;

    if ((aux1_1.x & TILED) == 0u) {
        return 1.0;
    }
    float2 o_2 = asfloat(aux1_1.yz);
    float2 e_2 = (o_2 + float2(asfloat(aux1_1.w), param_1));
    float2 lo_3 = rect_5.xy;
    float2 hi_3 = (rect_5.xy + rect_5.zw);
    bool free_x = ((aux1_1.x & TILE_X) == 0u);
    bool free_y = ((aux1_1.x & TILE_Y) == 0u);
    if (free_x) {
        local_25 = (o_2.x > (lo_3.x + 0.001));
    } else {
        local_25 = false;
    }
    bool cut_x0_ = local_25;
    if (free_y) {
        local_26 = (o_2.y > (lo_3.y + 0.001));
    } else {
        local_26 = false;
    }
    bool cut_y0_ = local_26;
    if (free_x) {
        local_27 = (e_2.x < (hi_3.x - 0.001));
    } else {
        local_27 = false;
    }
    bool cut_x1_ = local_27;
    if (free_y) {
        local_28 = (e_2.y < (hi_3.y - 0.001));
    } else {
        local_28 = false;
    }
    bool cut_y1_ = local_28;
    if (!(cut_x0_)) {
        local_29 = cut_y0_;
    } else {
        local_29 = true;
    }
    bool _e71 = local_29;
    if (!(_e71)) {
        local_30 = cut_x1_;
    } else {
        local_30 = true;
    }
    bool _e76 = local_30;
    if (!(_e76)) {
        local_31 = cut_y1_;
    } else {
        local_31 = true;
    }
    bool _e81 = local_31;
    if (!(_e81)) {
        return 1.0;
    }
    float2 a_8 = float2((cut_x0_ ? o_2.x : (lo_3.x - 2.0)), (cut_y0_ ? o_2.y : (lo_3.y - 2.0)));
    float2 b_7 = float2((cut_x1_ ? e_2.x : (hi_3.x + 2.0)), (cut_y1_ ? e_2.y : (hi_3.y + 2.0)));
    const float _e113 = coverage_x(float4(a_8, max((b_7 - a_8), (0.0).xx)), (0.0).xxxx, x_9, p_10);
    return _e113;
}

float dot_coverage(float along, float across, float w, float len)
{
    float center_ = (float)0;

    float r_5 = (0.5 * w);
    float steps = max(floor((((len - w) / (2.0 * w)) + 0.5)), 0.0);
    center_ = (0.5 * len);
    if (steps > 0.0) {
        float step_2 = ((len - w) / steps);
        center_ = (r_5 + (clamp(floor((((along - r_5) / step_2) + 0.5)), 0.0, steps) * step_2));
    }
    float _e31 = center_;
    float dx = (along - _e31);
    float dy = (across - r_5);
    return clamp(((r_5 - sqrt(((dx * dx) + (dy * dy)))) + 0.5), 0.0, 1.0);
}

float wrap(uint start_1, uint count_1, float t_5)
{
    if (count_1 == 0u) {
        return t_5;
    }
    const Stop _e5 = sprig_stop(start_1);
    float first_1 = _e5.offset;
    const Stop _e10 = sprig_stop(((start_1 + count_1) - 1u));
    float span_2 = (_e10.offset - first_1);
    if (span_2 <= 0.0) {
        return t_5;
    }
    float d_7 = (t_5 - first_1);
    return ((first_1 + d_7) - (span_2 * floor((d_7 / span_2))));
}

int naga_neg(int val) {
    return asint(-asuint(val));
}

uint naga_mod(uint lhs, uint rhs) {
    return lhs % (rhs == 0u ? 1u : rhs);
}

int naga_f2i32(float value) {
    return int(clamp(value, -2147483600.0, 2147483500.0));
}

float4 shade(Varyings v_3)
{
    bool local_32 = (bool)0;
    float4 src = (0.0).xxxx;
    float cov = 0.0;
    float t_6 = (float)0;
    float t_7 = (float)0;
    float t_8 = (float)0;
    uint side = 0u;
    uint i_10 = 1u;
    bool local_33 = (bool)0;
    bool local_34 = (bool)0;
    bool local_35 = (bool)0;
    float along_1 = (float)0;
    float across_1 = (float)0;
    float len_1 = (float)0;
    float4 sum = (0.0).xxxx;
    float total = 0.0;
    int i_11 = (int)0;
    bool local_36 = (bool)0;
    bool local_37 = (bool)0;
    bool local_38 = (bool)0;
    float m_1 = 0.0;
    bool local_39 = (bool)0;
    bool local_40 = (bool)0;
    bool local_41 = (bool)0;

    const Globals _e4 = sprig_globals();
    float2 p_15 = (floor(v_3.position.xy) + _e4.origin);
    float2 center_1 = (p_15 + (0.5).xx);
    uint color = v_3.head.x;
    uint kind_1 = v_3.head.y;
    float sigma_3 = asfloat(v_3.tail.x);
    uint x_11 = v_3.head.w;
    if (x_11 != 0u) {
        const Xform _e23 = xform(x_11);
        local_32 = (_e23.t.z <= 0.0);
    } else {
        local_32 = false;
    }
    bool _e29 = local_32;
    if (_e29) {
        return (0.0).xxxx;
    }
    const float2 _e32 = local(x_11, center_1);
    switch(kind_1) {
        case 0u: {
            const float _e40 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            cov = _e40;
            const float4 _e41 = premul(color);
            src = _e41;
            break;
        }
        case 1u: {
            const float _e44 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            cov = _e44;
            const float2 _e46 = tiled(v_3.aux1_, sigma_3, _e32);
            const float _e49 = tile_cut(v_3.aux1_, sigma_3, v_3.rect, x_11, p_15);
            float2 d_8 = (v_3.aux0_.zw - v_3.aux0_.xy);
            float len2_ = dot(d_8, d_8);
            t_6 = ((len2_ > 0.0) ? (dot((_e46 - v_3.aux0_.xy), d_8) / len2_) : 0.0);
            if ((v_3.aux1_.x & REPEATING) != 0u) {
                float _e76 = t_6;
                const float _e77 = wrap(v_3.tail.y, v_3.tail.w, _e76);
                t_6 = _e77;
            }
            float _e82 = t_6;
            const float4 _e83 = sample_(v_3.tail.y, v_3.tail.w, _e82);
            src = (_e83 * _e49);
            break;
        }
        case 2u: {
            const float _e87 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            cov = _e87;
            const float2 _e89 = tiled(v_3.aux1_, sigma_3, _e32);
            const float _e92 = tile_cut(v_3.aux1_, sigma_3, v_3.rect, x_11, p_15);
            t_7 = length(((_e89 - v_3.aux0_.xy) / v_3.aux0_.zw));
            if ((v_3.aux1_.x & REPEATING) != 0u) {
                float _e111 = t_7;
                const float _e112 = wrap(v_3.tail.y, v_3.tail.w, _e111);
                t_7 = _e112;
            }
            float _e117 = t_7;
            const float4 _e118 = sample_(v_3.tail.y, v_3.tail.w, _e117);
            src = (_e118 * _e92);
            break;
        }
        case 10u: {
            const float _e122 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            cov = _e122;
            const float2 _e124 = tiled(v_3.aux1_, sigma_3, _e32);
            const float _e127 = tile_cut(v_3.aux1_, sigma_3, v_3.rect, x_11, p_15);
            float a_9 = atan2((_e124.x - v_3.aux0_.x), (v_3.aux0_.y - _e124.y));
            t_8 = ((a_9 - v_3.aux0_.z) / TAU);
            float _e143 = t_8;
            float _e144 = t_8;
            t_8 = (_e143 - floor(_e144));
            if ((v_3.aux1_.x & REPEATING) != 0u) {
                float _e157 = t_8;
                const float _e158 = wrap(v_3.tail.y, v_3.tail.w, _e157);
                t_8 = _e158;
            }
            float _e163 = t_8;
            const float4 _e164 = sample_(v_3.tail.y, v_3.tail.w, _e163);
            src = (_e164 * _e127);
            break;
        }
        case 3u: {
            float4 ws = v_3.aux0_;
            float4 inner = float4((v_3.rect.xy + ws.wx), max(((v_3.rect.zw - ws.yz) - ws.wx), (0.0).xx));
            const float _e183 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            const float4 _e185 = inset_radii(v_3.radii, ws);
            const float _e186 = coverage_x(inner, _e185, x_11, p_15);
            cov = (_e183 - _e186);
            float4 r_6 = v_3.rect;
            float4 d_9 = float4(((_e32.y - r_6.y) / ws.x), (((r_6.x + r_6.z) - _e32.x) / ws.y), (((r_6.y + r_6.w) - _e32.y) / ws.z), ((_e32.x - r_6.x) / ws.w));
            uint2 loop_bound_6 = uint2(4294967295u, 4294967295u);
            bool loop_init_4 = true;
            while(true) {
                if (all(loop_bound_6 == uint2(0u, 0u))) { break; }
                loop_bound_6 -= uint2(loop_bound_6.y == 0u, 1u);
                if (!loop_init_4) {
                    uint _e245 = i_10;
                    i_10 = (_e245 + 1u);
                }
                loop_init_4 = false;
                uint _e218 = i_10;
                if (_e218 < 4u) {
                } else {
                    break;
                }
                {
                    uint _e221 = i_10;
                    if (ws[min(uint(_e221), 3u)] > 0.0) {
                        uint _e227 = side;
                        if (!((ws[min(uint(_e227), 3u)] <= 0.0))) {
                            uint _e234 = i_10;
                            uint _e236 = side;
                            local_34 = (d_9[min(uint(_e234), 3u)] < d_9[min(uint(_e236), 3u)]);
                        } else {
                            local_34 = true;
                        }
                        bool _e240 = local_34;
                        local_33 = _e240;
                    } else {
                        local_33 = false;
                    }
                    bool _e242 = local_33;
                    if (_e242) {
                        uint _e243 = i_10;
                        side = _e243;
                    }
                }
            }
            uint _e249 = side;
            if (((v_3.tail.w >> _e249) & 1u) != 0u) {
                uint _e255 = side;
                float dw = max(ws[min(uint(_e255), 3u)], 1.0);
                float dash = (3.0 * dw);
                uint _e267 = side;
                float t_14 = ((naga_mod(_e267, 2u) == 0u) ? (_e32.x - r_6.x) : (_e32.y - r_6.y));
                uint _e275 = side;
                float corner_3 = ((naga_mod(_e275, 2u) == 0u) ? ws.w : ws.x);
                float m_5 = ((t_14 - corner_3) - (floor(((t_14 - corner_3) / (2.0 * dash))) * (2.0 * dash)));
                if (t_14 > corner_3) {
                    local_35 = (m_5 >= dash);
                } else {
                    local_35 = false;
                }
                bool _e296 = local_35;
                if (_e296) {
                    cov = 0.0;
                }
            }
            uint _e301 = side;
            if (((v_3.tail.w >> (5u + _e301)) & 1u) != 0u) {
                along_1 = (_e32.x - r_6.x);
                across_1 = (_e32.y - r_6.y);
                len_1 = r_6.z;
                uint _e318 = side;
                if (_e318 == 1u) {
                    along_1 = (_e32.y - r_6.y);
                    across_1 = ((r_6.x + r_6.z) - _e32.x);
                    len_1 = r_6.w;
                } else {
                    uint _e330 = side;
                    if (_e330 == 2u) {
                        across_1 = ((r_6.y + r_6.w) - _e32.y);
                    } else {
                        uint _e338 = side;
                        if (_e338 == 3u) {
                            along_1 = (_e32.y - r_6.y);
                            across_1 = (_e32.x - r_6.x);
                            len_1 = r_6.w;
                        }
                    }
                }
                float _e348 = cov;
                float _e349 = along_1;
                float _e350 = across_1;
                uint _e351 = side;
                float _e353 = len_1;
                const float _e354 = dot_coverage(_e349, _e350, ws[min(uint(_e351), 3u)], _e353);
                cov = min(_e348, _e354);
            }
            uint _e357 = side;
            const float4 _e368 = premul((((v_3.tail.w & ONE_COLOR) != 0u) ? v_3.head.x : v_3.aux1_[min(uint(_e357), 3u)]));
            src = _e368;
            break;
        }
        case 4u: {
            const float _e372 = coverage_x(v_3.aux0_, asfloat(v_3.aux1_), x_11, p_15);
            float outside = (1.0 - _e372);
            if (outside > 0.0) {
                const float _e379 = shadow_value(v_3.rect, v_3.radii, sigma_3, x_11, p_15);
                cov = (_e379 * outside);
            }
            const float4 _e381 = premul(color);
            src = _e381;
            break;
        }
        case 5u: {
            const float _e384 = coverage_x(v_3.rect, v_3.radii, x_11, p_15);
            if (_e384 > 0.0) {
                const float _e390 = shadow_value(v_3.aux0_, asfloat(v_3.aux1_), sigma_3, x_11, p_15);
                cov = ((1.0 - _e390) * _e384);
            }
            const float4 _e394 = premul(color);
            src = _e394;
            break;
        }
        case 6u: {
            if (x_11 == 0u) {
                int2 texel = naga_f2i32((v_3.aux0_.xy + (p_15 - v_3.rect.xy)));
                const float _e404 = sprig_atlas(texel);
                cov = _e404;
            } else {
                float2 u_3 = ((_e32 - v_3.rect.xy) - (0.5).xx);
                float2 i_14 = floor(u_3);
                float2 f_6 = (u_3 - i_14);
                float2 base_4 = v_3.aux0_.xy;
                float2 size_4 = v_3.rect.zw;
                const float _e417 = mask_texel(base_4, size_4, i_14);
                const float _e422 = mask_texel(base_4, size_4, (i_14 + float2(1.0, 0.0)));
                float top_3 = lerp(_e417, _e422, f_6.x);
                const float _e429 = mask_texel(base_4, size_4, (i_14 + float2(0.0, 1.0)));
                const float _e433 = mask_texel(base_4, size_4, (i_14 + (1.0).xx));
                float bottom_3 = lerp(_e429, _e433, f_6.x);
                cov = lerp(top_3, bottom_3, f_6.y);
            }
            if (v_3.tail.w != 0u) {
                const float4 _e442 = path_paint(v_3, _e32);
                src = _e442;
            } else {
                const float4 _e443 = premul(color);
                src = _e443;
            }
            break;
        }
        case 13u: {
            int2 base_5 = int2(uint2((v_3.aux1_.x & 65535u), (v_3.aux1_.x >> 16u)));
            int2 size_5 = int2(uint2((v_3.aux1_.y & 65535u), (v_3.aux1_.y >> 16u)));
            float2 q_4 = (((_e32 - v_3.rect.xy) * v_3.aux0_.z) - (0.5).xx);
            float2 i_15 = floor(q_4);
            float2 f_7 = (q_4 - i_15);
            int2 k_7 = naga_f2i32(i_15);
            const float4 _e477 = image_texel(base_5, size_5, 0u, k_7);
            const float4 _e483 = image_texel(base_5, size_5, 0u, asint(asuint(k_7) + asuint(int2(int(1), int(0)))));
            float4 top_4 = lerp(_e477, _e483, f_7.x);
            const float4 _e491 = image_texel(base_5, size_5, 0u, asint(asuint(k_7) + asuint(int2(int(0), int(1)))));
            const float4 _e497 = image_texel(base_5, size_5, 0u, asint(asuint(k_7) + asuint(int2(int(1), int(1)))));
            float4 bottom_4 = lerp(_e491, _e497, f_7.x);
            float4 s_6 = lerp(top_4, bottom_4, f_7.y);
            float d_10 = (max(min(s_6.x, s_6.y), min(max(s_6.x, s_6.y), s_6.z)) - 0.5);
            const Xform _e513 = xform(x_11);
            float scale = ((x_11 != 0u) ? _e513.t.z : 1.0);
            cov = clamp(((((d_10 * FIELD_RANGE) * scale) / v_3.aux0_.z) + 0.5), 0.0, 1.0);
            const float4 _e531 = premul(color);
            src = _e531;
            break;
        }
        case 7u: {
            int2 texel_1 = naga_f2i32(((p_15 - v_3.rect.xy) + v_3.radii.xy));
            cov = sigma_3;
            const float4 _e539 = sprig_layer(texel_1);
            src = _e539;
            if ((v_3.tail.w & LAYER_MATRIX) != 0u) {
                const Cold _e548 = sprig_cold(v_3.tail.y);
                float4 _e549 = src;
                const float4 _e550 = color_matrix(_e548, _e549);
                src = _e550;
            }
            break;
        }
        case 12u: {
            int reach = min(naga_f2i32(ceil((3.0 * sigma_3))), MAX_BLUR_REACH);
            float2 step_3 = (((v_3.tail.w & BLUR_DOWN) != 0u) ? float2(0.0, 1.0) : float2(1.0, 0.0));
            i_11 = naga_neg(reach);
            uint2 loop_bound_7 = uint2(4294967295u, 4294967295u);
            bool loop_init_5 = true;
            while(true) {
                if (all(loop_bound_7 == uint2(0u, 0u))) { break; }
                loop_bound_7 -= uint2(loop_bound_7.y == 0u, 1u);
                if (!loop_init_5) {
                    int _e630 = i_11;
                    i_11 = asint(asuint(_e630) + asuint(int(1)));
                }
                loop_init_5 = false;
                int _e577 = i_11;
                if (_e577 <= reach) {
                } else {
                    break;
                }
                {
                    int _e579 = i_11;
                    float x_12 = float(_e579);
                    float w_3 = exp((-((x_12 * x_12)) / ((2.0 * sigma_3) * sigma_3)));
                    float _e588 = total;
                    total = (_e588 + w_3);
                    float2 q_5 = ((p_15 + (step_3 * x_12)) - v_3.aux0_.xy);
                    if (q_5.x >= 0.0) {
                        local_36 = (q_5.y >= 0.0);
                    } else {
                        local_36 = false;
                    }
                    bool _e604 = local_36;
                    if (_e604) {
                        local_37 = (q_5.x < v_3.aux0_.z);
                    } else {
                        local_37 = false;
                    }
                    bool _e612 = local_37;
                    if (_e612) {
                        local_38 = (q_5.y < v_3.aux0_.w);
                    } else {
                        local_38 = false;
                    }
                    bool _e620 = local_38;
                    if (_e620) {
                        float4 _e621 = sum;
                        const float4 _e626 = sprig_layer(naga_f2i32((q_5 + v_3.radii.xy)));
                        sum = (_e621 + (w_3 * _e626));
                    }
                }
            }
            float4 _e632 = sum;
            float _e633 = total;
            src = (_e632 / (_e633).xxxx);
            cov = 1.0;
            break;
        }
        case 9u: {
            float2 mp = (p_15 - v_3.aux0_.xy);
            if (mp.x >= 0.0) {
                local_39 = (mp.y >= 0.0);
            } else {
                local_39 = false;
            }
            bool _e651 = local_39;
            if (_e651) {
                local_40 = (mp.x < v_3.aux0_.z);
            } else {
                local_40 = false;
            }
            bool _e659 = local_40;
            if (_e659) {
                local_41 = (mp.y < v_3.aux0_.w);
            } else {
                local_41 = false;
            }
            bool _e667 = local_41;
            if (_e667) {
                const float4 _e672 = sprig_mask_layer(naga_f2i32((mp + v_3.radii.zw)));
                if ((v_3.tail.w & 1u) != 0u) {
                    m_1 = (((0.2125 * _e672.x) + (0.7154 * _e672.y)) + (0.0721 * _e672.z));
                } else {
                    m_1 = _e672.w;
                }
                float _e691 = m_1;
                m_1 = clamp(_e691, 0.0, 1.0);
            }
            if ((v_3.tail.w & 2u) != 0u) {
                float _e701 = m_1;
                m_1 = (1.0 - _e701);
            }
            float _e704 = m_1;
            cov = (sigma_3 * _e704);
            const float4 _e713 = sprig_layer(naga_f2i32(((p_15 - v_3.rect.xy) + v_3.radii.xy)));
            src = _e713;
            break;
        }
        case 11u: {
            const float _e718 = joined_coverage(v_3.rect, v_3.radii, v_3.aux1_.z, x_11, p_15, _e32);
            cov = _e718;
            float4 t_15 = (float4(uint4((v_3.aux1_.w & 255u), ((v_3.aux1_.w >> 8u) & 255u), ((v_3.aux1_.w >> 16u) & 255u), (v_3.aux1_.w >> 24u))) / (255.0).xxxx);
            const float4 _e744 = image_color(v_3, _e32);
            src = (_e744 * float4((t_15.xyz * t_15.w), t_15.w));
            break;
        }
        case 8u: {
            int2 texel_2 = naga_f2i32((p_15 - v_3.aux0_.xy));
            const float _e757 = coverage(v_3.rect, v_3.radii, p_15);
            cov = _e757;
            const float4 _e758 = sprig_layer(texel_2);
            src = _e758;
            break;
        }
        default: {
            break;
        }
    }
    float _e759 = cov;
    const float _e764 = clip_coverage(v_3.head.z, p_15);
    cov = (max(_e759, 0.0) * _e764);
    float4 _e766 = src;
    float _e767 = cov;
    return (_e766 * _e767);
}

float4 sprig_fragment(Varyings v_4)
{
    const float4 _e1 = shade(v_4);
    return (_e1 * v_4.alpha);
}

#endif // SPRIG_PAINT_HLSL
