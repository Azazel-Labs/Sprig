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
    nointerpolation float2 tile_gap : LOC7;
};

struct PixelFrame {
    float2 l;
    int _pad1_0;
    int _pad1_1;
    float4 j;
    float w;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

struct Rows {
    float3 r0_;
    int _pad1_0;
    float3 r1_;
    int _pad2_0;
    float3 r2_;
    int _end_pad_0;
};

struct Mix {
    uint4 a;
    uint4 b;
    float e;
    int _pad3_0;
    int _pad3_1;
    int _pad3_2;
    uint4 extra_a;
    uint4 extra_b;
};

struct PathFrame {
    float2 p;
    int _pad1_0;
    int _pad1_1;
    float4 j;
    float smin;
    float smax;
    int _end_pad_0;
    int _end_pad_1;
};

struct Nearest {
    float d;
    int _pad1_0;
    float2 n;
    float w;
    int _end_pad_0;
};

struct Sd {
    float d;
    int _pad1_0;
    float2 n;
};

struct Hit {
    Sd sd;
    float c;
    int _pad2_0;
    float2 cn;
    bool some;
    int _end_pad_0;
};

struct JoinNormals {
    float2 n0_;
    float2 n1_;
    float2 m;
    bool2 valid;
    int _end_pad_0;
};

struct TileSamples {
    float3 points;
    int _pad1_0;
    float3 weights;
    int _end_pad_0;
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
static const uint TILE_GAPS = 16u;
static const uint FILL_JOIN_TOP = 32u;
static const uint GRADIENT_RAMP = 512u;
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
static const uint BLUR_SHRINK = 2u;
static const uint BLUR_GROW = 4u;
static const int MAX_BLUR_REACH = int(512);
static const uint BLUR_GATED = 8u;
static const uint BLUR_FLOOR = 16u;
static const uint BLUR_CEIL = 32u;
static const uint BLUR_LEVEL_SHIFT = 8u;
static const uint FIELD = 13u;
static const uint PATH = 14u;
static const float FIELD_RANGE = 8.0;
static const float INSET_CLEAR = 0.001953125;
static const uint LAYER_MATRIX = 1u;
static const uint LAYER_TINT = 2u;
static const uint LAYER_TRITONE = 16u;
static const uint LAYER_PROJECT = 4u;
static const uint LAYER_GROW = 8u;
static const float NEAR_W = 0.0001;
static const float PROJECTIVE = 2.0;
static const float MAX_PROJECTIVE_REACH = 4096.0;
static const float2 BEHIND = float2(-1000000000.0, -1000000000.0);
static const uint IMAGE_NEAREST = 1u;
static const uint IMAGE_REPEAT_X = 2u;
static const uint IMAGE_REPEAT_Y = 4u;
static const uint IMAGE_JOIN_TOP = 8u;
static const uint IMAGE_JOIN_RIGHT = 16u;
static const uint IMAGE_JOIN_BOTTOM = 32u;
static const uint IMAGE_JOIN_LEFT = 64u;
static const uint IMAGE_CUT = 128u;
static const uint IMAGE_GAPS = 256u;
static const float JOIN_PAST = 1024.0;
static const float TAU = 6.2831855;
static const float REACH_FAR = 1e30;
static const uint FADES = 1u;
static const uint ANIMATION = 65536u;
static const uint RADIUS_TRACK = 131072u;
static const uint SEAM_UNDERLAY = 1u;
static const uint TRACK_BINDING = 262144u;
static const uint SHADOW_TRACK = 524288u;
static const uint FILTER_TRACK = 2097152u;
static const uint FILTER_TINT = 4194304u;
static const uint BORDER_COLOR_TRACK = 8388608u;
static const uint BORDER_SIDE_SHIFT = 24u;
static const uint DISCRETE_TRACK = 1048576u;
static const uint PART_MATRIX = 256u;
static const uint PART_PROGRAM = 512u;
static const uint H_MATRIX = 4u;
static const uint H_ORIGIN = 2u;
static const uint H_INV_TILE = 3u;
static const uint H_GRID = 1u;
static const uint H_AT = 8u;
static const uint TILE_LEFT = 1024u;
static const uint MAX_TILE_ENTRIES = 64u;
static const uint H_MODE = 0u;
static const uint MODE_STROKE = 2u;
static const uint TILE_BACKDROP = 2048u;
static const int BACKDROP_BIAS = int(4096);
static const uint MODE_EVEN_ODD = 1u;
static const uint H_STROKE = 7u;
static const uint PATH_CAP_SHIFT = 2u;
static const uint PATH_JOIN_SHIFT = 4u;
static const float CULL = 0.75;
static const uint ENTRY = 16u;
static const uint ENTRY_MITER = 8u;
static const uint ENTRY_DOT = 9u;
static const float SQRT_2_ = 1.4142135;
static const uint PATH_CAP_ROUND = 1u;
static const float F32_MAX = 3.4028235e38;
static const uint ENTRY_QUAD = 1u;
static const uint PATH_CAP_SQUARE = 2u;
static const uint ENTRY_START_CAP = 2u;
static const uint ENTRY_END_CAP = 4u;
static const uint PATH_JOIN_ROUND = 1u;
static const uint PATH_JOIN_MITER = 0u;
static const uint ENTRY_WINDING = 2u;
static const uint PART_POLYGON = 1u;
static const uint PART_WHOLE = 8u;
static const uint PART_EVEN_ODD = 4u;
static const uint PART_ROUNDED = 3u;
static const uint PART_INVERTED = 128u;

static float2 pixel_center = (float2)0;

// What the bindings define: each record or texel the math reads, by its index or position.
Globals sprig_globals();
Clip sprig_clip(uint i);
Stop sprig_stop(uint i);
Xform sprig_xform(uint i);
Cold sprig_cold(uint i);
float sprig_atlas(int2 p);
float4 sprig_image(int2 p, uint source);
float4 sprig_layer(int2 p, uint source);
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
    float2 d_3 = _e1.t.xy;
    float2 t_17 = float2((((_e9.m.x * d_3.x) + (_e9.m.z * d_3.y)) + _e9.t.x), (((_e9.m.y * d_3.x) + (_e9.m.w * d_3.y)) + _e9.t.y));
    const Xform xform_3 = ConstructXform(_e9.m, float4(t_17, _e9.t.zw), _e9.im, float4((_e9.it.xy - d_3), 0.0, 0.0));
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
    float2 lo_6 = min(min(_e16, _e18), min(_e20, _e22));
    float2 hi_6 = max(max(_e16, _e18), max(_e20, _e22));
    return float4((lo_6 - (1.0).xx), (hi_6 + (1.0).xx));
}

PixelFrame frame(Xform f_1, float2 c)
{
    PixelFrame out_ = (PixelFrame)0;

    out_.w = (((f_1.im.x * c.x) + (f_1.im.y * c.y)) + f_1.im.z);
    float _e17 = out_.w;
    if (_e17 <= 0.0) {
        PixelFrame _e20 = out_;
        const PixelFrame pixelframe = _e20;
        return pixelframe;
    }
    float _e35 = out_.w;
    float _e50 = out_.w;
    out_.l = float2(((((f_1.m.x * c.x) + (f_1.m.z * c.y)) + f_1.t.x) / _e35), ((((f_1.m.y * c.x) + (f_1.m.w * c.y)) + f_1.t.y) / _e50));
    float _e58 = out_.l.x;
    float _e64 = out_.w;
    float _e70 = out_.l.y;
    float _e76 = out_.w;
    float _e82 = out_.l.x;
    float _e88 = out_.w;
    float _e94 = out_.l.y;
    float _e100 = out_.w;
    out_.j = float4(((f_1.m.x - (_e58 * f_1.im.x)) / _e64), ((f_1.m.y - (_e70 * f_1.im.x)) / _e76), ((f_1.m.z - (_e82 * f_1.im.y)) / _e88), ((f_1.m.w - (_e94 * f_1.im.y)) / _e100));
    PixelFrame _e103 = out_;
    const PixelFrame pixelframe_1 = _e103;
    return pixelframe_1;
}

Rows forward(Xform f_2)
{
    Rows out_1 = (Rows)0;

    float a_17 = f_2.m.x;
    float b_21 = f_2.m.y;
    float c_20 = f_2.m.z;
    float d_4 = f_2.m.w;
    float e_5 = f_2.t.x;
    float ff = f_2.t.y;
    float g_3 = f_2.im.x;
    float h_3 = f_2.im.y;
    float i_29 = f_2.im.z;
    float3 r0_ = float3(((d_4 * i_29) - (ff * h_3)), ((e_5 * h_3) - (c_20 * i_29)), ((c_20 * ff) - (e_5 * d_4)));
    float3 r1_ = float3(((ff * g_3) - (b_21 * i_29)), ((a_17 * i_29) - (e_5 * g_3)), ((e_5 * b_21) - (a_17 * ff)));
    float3 r2_ = float3(((b_21 * h_3) - (d_4 * g_3)), ((c_20 * g_3) - (a_17 * h_3)), ((a_17 * d_4) - (c_20 * b_21)));
    float det = (((a_17 * r0_.x) + (c_20 * r1_.x)) + (e_5 * r2_.x));
    float3 m_5 = max(max(abs(r0_), abs(r1_)), abs(r2_));
    float big = max(max(m_5.x, m_5.y), m_5.z);
    float k_16 = (big * sign(det));
    out_1.r0_ = (r0_ / (k_16).xxx);
    out_1.r1_ = (r1_ / (k_16).xxx);
    out_1.r2_ = (r2_ / (k_16).xxx);
    Rows _e79 = out_1;
    const Rows rows = _e79;
    return rows;
}

float corner_reach(Xform f_3, Rows m, float2 p_1)
{
    float w_2 = (((m.r2_.x * p_1.x) + (m.r2_.y * p_1.y)) + m.r2_.z);
    if (w_2 > NEAR_W) {
        float2 d_5 = float2(((((m.r0_.x * p_1.x) + (m.r0_.y * p_1.y)) + m.r0_.z) / w_2), ((((m.r1_.x * p_1.x) + (m.r1_.y * p_1.y)) + m.r1_.z) / w_2));
        const PixelFrame _e44 = frame(f_3, d_5);
        if (_e44.w > 0.0) {
            return sqrt(((((_e44.j.x * _e44.j.x) + (_e44.j.y * _e44.j.y)) + (_e44.j.z * _e44.j.z)) + (_e44.j.w * _e44.j.w)));
        }
    }
    return 0.0;
}

float4 pixel_axes(uint x_2)
{
    if (x_2 == 0u) {
        return float4(1.0, 0.0, 0.0, 1.0);
    }
    const Xform _e8 = xform(x_2);
    if (_e8.t.w == PROJECTIVE) {
        float2 _e14 = pixel_center;
        const PixelFrame _e15 = frame(_e8, _e14);
        return ((_e15.w > 0.0) ? _e15.j : (0.0).xxxx);
    }
    return _e8.im;
}

float pixel_scale(uint x_3)
{
    if (x_3 == 0u) {
        return 1.0;
    }
    const Xform _e4 = xform(x_3);
    if (_e4.t.w != PROJECTIVE) {
        return _e4.t.z;
    }
    const float4 _e11 = pixel_axes(x_3);
    float det_1 = abs(((_e11.x * _e11.w) - (_e11.y * _e11.z)));
    return ((det_1 > 0.0) ? (1.0 / sqrt(det_1)) : 0.0);
}

float2 local(uint x_4, float2 c_1)
{
    if (x_4 == 0u) {
        return c_1;
    }
    const Xform _e4 = xform(x_4);
    if (_e4.t.w == 0.0) {
        return (c_1 - _e4.t.xy);
    }
    if (_e4.t.w == PROJECTIVE) {
        const PixelFrame _e16 = frame(_e4, c_1);
        return ((_e16.w > 0.0) ? _e16.l : BEHIND);
    }
    return float2((((_e4.im.x * c_1.x) + (_e4.im.z * c_1.y)) + _e4.it.x), (((_e4.im.y * c_1.x) + (_e4.im.w * c_1.y)) + _e4.it.y));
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
    const Cold _e6 = sprig_cold((_e1.tracks + (2u * k)));
    const Track track_1 = ConstructTrack(asuint(_e6.radii), _e6.aux0_, _e6.aux1_, _e6.tail);
    return track_1;
}

uint naga_div(uint lhs, uint rhs) {
    return lhs / (rhs == 0u ? 1u : rhs);
}

uint naga_mod(uint lhs, uint rhs) {
    return lhs % (rhs == 0u ? 1u : rhs);
}

float2 linear_point(uint first, uint i_2)
{
    float4 values = (float4)0;

    const Globals _e2 = sprig_globals();
    const Cold _e10 = sprig_cold(((_e2.tracks + (2u * first)) + naga_div(i_2, 8u)));
    uint lane = naga_div(naga_mod(i_2, 8u), 2u);
    values = _e10.radii;
    if (lane == 1u) {
        values = _e10.aux0_;
    } else {
        if (lane == 2u) {
            values = asfloat(_e10.aux1_);
        } else {
            if (lane == 3u) {
                values = asfloat(_e10.tail);
            }
        }
    }
    if ((i_2 & 1u) == 0u) {
        float4 _e32 = values;
        return _e32.xy;
    }
    float4 _e34 = values;
    return _e34.zw;
}

float linear_ease(Track tr, float input, bool before)
{
    bool local_1 = (bool)0;
    bool local_2 = (bool)0;
    uint lo = 0u;
    uint hi = (uint)0;

    uint first_1 = asuint(tr.ease.x);
    uint n_10 = tr.head.y;
    const float2 _e9 = linear_point(first_1, 0u);
    if (!((n_10 == 1u))) {
        if (before) {
            local_2 = (input == _e9.x);
        } else {
            local_2 = false;
        }
        bool _e20 = local_2;
        local_1 = _e20;
    } else {
        local_1 = true;
    }
    bool _e22 = local_1;
    if (_e22) {
        return _e9.y;
    }
    hi = n_10;
    uint2 loop_bound = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound == uint2(0u, 0u))) { break; }
        loop_bound -= uint2(loop_bound.y == 0u, 1u);
        uint _e27 = lo;
        uint _e28 = hi;
        if (_e27 < _e28) {
        } else {
            break;
        }
        {
            uint _e30 = lo;
            uint _e31 = hi;
            uint _e32 = lo;
            uint mid = (_e30 + naga_div((_e31 - _e32), 2u));
            const float2 _e37 = linear_point(first_1, mid);
            if (_e37.x <= input) {
                lo = (mid + 1u);
            } else {
                hi = mid;
            }
        }
    }
    uint _e42 = lo;
    if (_e42 > 0u) {
        uint _e45 = lo;
        const float2 _e48 = linear_point(first_1, (_e45 - 1u));
        if (_e48.x == input) {
            return _e48.y;
        }
    }
    uint _e52 = lo;
    uint right_1 = clamp(_e52, 1u, (n_10 - 1u));
    const float2 _e59 = linear_point(first_1, (right_1 - 1u));
    const float2 _e60 = linear_point(first_1, right_1);
    if (_e59.x == _e60.x) {
        uint _e64 = lo;
        if (_e64 == 0u) {
            return _e59.y;
        }
        return _e60.y;
    }
    return (_e59.y + ((_e60.y - _e59.y) * ((input - _e59.x) / (_e60.x - _e59.x))));
}

float bezier(float a, float b_1, float s)
{
    float r_9 = (1.0 - s);
    return ((((((3.0 * r_9) * r_9) * s) * a) + ((((3.0 * r_9) * s) * s) * b_1)) + ((s * s) * s));
}

float ease(Track tr_1, float t0_, bool before_1)
{
    float step_ = (float)0;
    bool local_3 = (bool)0;
    float jumps = (float)0;
    bool local_4 = (bool)0;
    bool local_5 = (bool)0;
    bool local_6 = (bool)0;
    bool local_7 = (bool)0;
    float lo_1 = 0.0;
    float hi_1 = 1.0;
    uint k_1 = 0u;

    float t_18 = clamp(t0_, 0.0, 1.0);
    if ((tr_1.head.x & 255u) == 2u) {
        const float _e12 = linear_ease(tr_1, t_18, before_1);
        return _e12;
    }
    if ((tr_1.head.x & 255u) == 1u) {
        float n_11 = float(max(tr_1.head.y, 1u));
        uint position_6 = ((tr_1.head.x >> 8u) & 3u);
        step_ = floor((t_18 * n_11));
        if (!((position_6 == 0u))) {
            local_3 = (position_6 == 3u);
        } else {
            local_3 = true;
        }
        bool _e41 = local_3;
        if (_e41) {
            float _e42 = step_;
            step_ = (_e42 + 1.0);
        }
        jumps = n_11;
        if (position_6 == 2u) {
            jumps = max((n_11 - 1.0), 1.0);
        } else {
            if (position_6 == 3u) {
                jumps = (n_11 + 1.0);
            }
        }
        if (before_1) {
            local_4 = (frac((t_18 * n_11)) == 0.0);
        } else {
            local_4 = false;
        }
        bool _e63 = local_4;
        if (_e63) {
            float _e64 = step_;
            step_ = (_e64 - 1.0);
        }
        float _e67 = step_;
        float _e68 = jumps;
        float _e71 = jumps;
        return (clamp(_e67, 0.0, _e68) / _e71);
    }
    float4 p_37 = tr_1.ease;
    if (p_37.x == p_37.y) {
        local_5 = (p_37.z == p_37.w);
    } else {
        local_5 = false;
    }
    bool _e83 = local_5;
    if (!(_e83)) {
        local_6 = (t_18 == 0.0);
    } else {
        local_6 = true;
    }
    bool _e90 = local_6;
    if (!(_e90)) {
        local_7 = (t_18 == 1.0);
    } else {
        local_7 = true;
    }
    bool _e97 = local_7;
    if (_e97) {
        return t_18;
    }
    uint2 loop_bound_1 = uint2(4294967295u, 4294967295u);
    bool loop_init = true;
    while(true) {
        if (all(loop_bound_1 == uint2(0u, 0u))) { break; }
        loop_bound_1 -= uint2(loop_bound_1.y == 0u, 1u);
        if (!loop_init) {
            uint _e117 = k_1;
            k_1 = (_e117 + 1u);
        }
        loop_init = false;
        uint _e104 = k_1;
        if (_e104 < 20u) {
        } else {
            break;
        }
        {
            float _e107 = lo_1;
            float _e108 = hi_1;
            float mid_1 = (0.5 * (_e107 + _e108));
            const float _e114 = bezier(p_37.x, p_37.z, mid_1);
            if (_e114 < t_18) {
                lo_1 = mid_1;
            } else {
                hi_1 = mid_1;
            }
        }
    }
    float _e121 = lo_1;
    float _e122 = hi_1;
    const float _e126 = bezier(p_37.y, p_37.w, (0.5 * (_e121 + _e122)));
    return _e126;
}

float progress(Track tr_2)
{
    bool local_8 = (bool)0;

    const Track _e2 = track(0u);
    float time = asfloat(_e2.head.z);
    float start_7 = asfloat(tr_2.head.z);
    float duration = asfloat(tr_2.head.w);
    if (time < start_7) {
        return 0.0;
    }
    if (!((duration <= 0.0))) {
        local_8 = (time >= (start_7 + duration));
    } else {
        local_8 = true;
    }
    bool _e22 = local_8;
    if (_e22) {
        return 1.0;
    }
    float t_19 = ((time - start_7) / duration);
    const float _e27 = ease(tr_2, t_19, false);
    return _e27;
}

Cold track_extra(uint k_2)
{
    const Globals _e1 = sprig_globals();
    const Cold _e8 = sprig_cold(((_e1.tracks + (2u * k_2)) + 1u));
    const Cold cold_1 = _e8;
    return cold_1;
}

float segment_ease(uint flags, float e)
{
    if ((flags & DISCRETE_TRACK) != 0u) {
        return ((e >= 0.5) ? 1.0 : 0.0);
    }
    return e;
}

float directed(uint d, float n, float f_4)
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
    return (_e21 ? (1.0 - f_4) : f_4);
}

float animation_progress(Track tr_3)
{
    float elapsed = (float)0;
    bool local_9 = (bool)0;
    bool local_10 = (bool)0;
    bool local_11 = (bool)0;
    bool local_12 = (bool)0;
    bool local_13 = (bool)0;

    const Track _e2 = track(0u);
    float time_1 = asfloat(_e2.head.z);
    uint d_6 = ((tr_3.head.y >> 8u) & 3u);
    uint fill = ((tr_3.head.y >> 10u) & 3u);
    elapsed = (time_1 - asfloat(tr_3.head.z));
    if ((tr_3.head.y & 4096u) != 0u) {
        elapsed = tr_3.ease.y;
    }
    float _e31 = elapsed;
    if (_e31 < 0.0) {
        const float _e36 = directed(d_6, 0.0, 0.0);
        return (((fill & 2u) != 0u) ? _e36 : -1.0);
    }
    float duration_1 = asfloat(tr_3.head.w);
    float iterations = tr_3.ease.x;
    if (!((duration_1 <= 0.0))) {
        if (iterations >= 0.0) {
            float _e57 = elapsed;
            local_10 = (_e57 >= (duration_1 * iterations));
        } else {
            local_10 = false;
        }
        bool _e61 = local_10;
        local_9 = _e61;
    } else {
        local_9 = true;
    }
    bool _e63 = local_9;
    if (_e63) {
        if (!(((fill & 1u) == 0u))) {
            local_11 = (iterations < 0.0);
        } else {
            local_11 = true;
        }
        bool _e74 = local_11;
        if (_e74) {
            const float _e77 = directed(d_6, 0.0, 1.0);
            if (iterations < 0.0) {
                local_12 = ((fill & 1u) != 0u);
            } else {
                local_12 = false;
            }
            bool _e87 = local_12;
            return (_e87 ? _e77 : -1.0);
        }
        if (iterations > 0.0) {
            local_13 = (frac(iterations) == 0.0);
        } else {
            local_13 = false;
        }
        bool whole = local_13;
        const float _e106 = directed(d_6, (whole ? (iterations - 1.0) : floor(iterations)), (whole ? 1.0 : frac(iterations)));
        return _e106;
    }
    float _e107 = elapsed;
    float it = (_e107 / duration_1);
    const float _e111 = directed(d_6, floor(it), frac(it));
    return _e111;
}

bool animation_before(Track tr_4)
{
    float elapsed_1 = (float)0;
    bool local_14 = (bool)0;
    bool local_15 = (bool)0;
    float last = 0.0;

    uint d_7 = ((tr_4.head.y >> 8u) & 3u);
    const Track _e8 = track(0u);
    elapsed_1 = (asfloat(_e8.head.z) - asfloat(tr_4.head.z));
    if ((tr_4.head.y & 4096u) != 0u) {
        elapsed_1 = tr_4.ease.y;
    }
    float _e25 = elapsed_1;
    if (_e25 < 0.0) {
        const float _e30 = directed(d_7, 0.0, 0.0);
        return (_e30 == 0.0);
    }
    float duration_2 = asfloat(tr_4.head.w);
    float iterations_1 = tr_4.ease.x;
    if (!((duration_2 <= 0.0))) {
        if (iterations_1 >= 0.0) {
            float _e47 = elapsed_1;
            local_15 = (_e47 >= (duration_2 * iterations_1));
        } else {
            local_15 = false;
        }
        bool _e51 = local_15;
        local_14 = _e51;
    } else {
        local_14 = true;
    }
    bool _e53 = local_14;
    if (_e53) {
        if (iterations_1 >= 0.0) {
            last = max((ceil(iterations_1) - 1.0), 0.0);
        }
        float _e63 = last;
        const float _e65 = directed(d_7, _e63, 0.0);
        return (_e65 == 1.0);
    }
    return false;
}

Mix ConstructMix(uint4 arg0, uint4 arg1, float arg2, uint4 arg3, uint4 arg4) {
    Mix ret = (Mix)0;
    ret.a = arg0;
    ret.b = arg1;
    ret.e = arg2;
    ret.extra_a = arg3;
    ret.extra_b = arg4;
    return ret;
}

Mix track_mix(uint k_3)
{
    uint4 xa = (0u).xxxx;
    uint4 xb = (0u).xxxx;
    uint at = 0u;
    uint i_3 = 1u;
    float t = 1.0;
    bool before_2 = false;

    const Track _e1 = track(k_3);
    bool shadow = ((_e1.head.x & 4718592u) != 0u);
    if ((_e1.head.x & ANIMATION) == 0u) {
        if (shadow) {
            const Cold _e20 = track_extra(k_3);
            xa = asuint(_e20.radii);
            xb = asuint(_e20.aux0_);
        }
        const float _e29 = progress(_e1);
        const float _e30 = segment_ease(_e1.head.x, _e29);
        uint4 _e31 = xa;
        uint4 _e32 = xb;
        const Mix mix = ConstructMix(_e1.a, _e1.b, _e30, _e31, _e32);
        return mix;
    }
    const float _e34 = animation_progress(_e1);
    if (_e34 < 0.0) {
        if (shadow) {
            const Cold _e37 = track_extra(k_3);
            xb = asuint(_e37.aux0_);
        }
        uint4 _e42 = xb;
        uint4 _e43 = xb;
        const Mix mix_1 = ConstructMix(_e1.b, _e1.b, 0.0, _e42, _e43);
        return mix_1;
    }
    uint first_2 = asuint(_e1.ease.z);
    uint n_12 = (_e1.head.y & 255u);
    uint2 loop_bound_2 = uint2(4294967295u, 4294967295u);
    bool loop_init_1 = true;
    while(true) {
        if (all(loop_bound_2 == uint2(0u, 0u))) { break; }
        loop_bound_2 -= uint2(loop_bound_2.y == 0u, 1u);
        if (!loop_init_1) {
            uint _e70 = i_3;
            i_3 = (_e70 + 1u);
        }
        loop_init_1 = false;
        uint _e57 = i_3;
        if ((_e57 + 1u) < n_12) {
        } else {
            break;
        }
        {
            uint _e61 = i_3;
            const Track _e63 = track((first_2 + _e61));
            if (asfloat(_e63.head.z) <= _e34) {
                uint _e68 = i_3;
                at = _e68;
            }
        }
    }
    uint _e72 = at;
    const Track _e74 = track((first_2 + _e72));
    uint _e75 = at;
    const Track _e82 = track((first_2 + min((_e75 + 1u), (n_12 - 1u))));
    float span = (asfloat(_e82.head.z) - asfloat(_e74.head.z));
    if (span > 0.0) {
        t = ((_e34 - asfloat(_e74.head.z)) / span);
    }
    if (shadow) {
        uint _e99 = at;
        const Cold _e101 = track_extra((first_2 + _e99));
        xa = asuint(_e101.radii);
        uint _e104 = at;
        const Cold _e111 = track_extra((first_2 + min((_e104 + 1u), (n_12 - 1u))));
        xb = asuint(_e111.radii);
    }
    if ((_e74.head.x & 255u) != 0u) {
        const bool _e122 = animation_before(_e1);
        before_2 = _e122;
    }
    float _e127 = t;
    bool _e128 = before_2;
    const float _e129 = ease(_e74, _e127, _e128);
    const float _e130 = segment_ease(_e74.head.x, _e129);
    uint4 _e131 = xa;
    uint4 _e132 = xb;
    const Mix mix_2 = ConstructMix(_e74.a, _e82.a, _e130, _e131, _e132);
    return mix_2;
}

float4 premul(uint c_2)
{
    float4 v_33 = (float4(c_2 & 0xFF, c_2 >> 8 & 0xFF, c_2 >> 16 & 0xFF, c_2 >> 24) / 255.0);
    return float4((v_33.xyz * v_33.w), v_33.w);
}

uint mix_color(uint a_1, uint b_2, float e_1)
{
    const float4 _e3 = premul(a_1);
    const float4 _e4 = premul(b_2);
    float4 m_6 = clamp((_e3 + ((_e4 - _e3) * e_1)), (0.0).xxxx, (1.0).xxxx);
    if (m_6.w <= 0.0) {
        return 0u;
    }
    float4 _e25 = float4(min((m_6.xyz / (m_6.w).xxx), (1.0).xxx), m_6.w);
    return (uint(round(clamp(_e25[0], 0.0, 1.0) * 255.0)) | uint(round(clamp(_e25[1], 0.0, 1.0) * 255.0)) << 8 | uint(round(clamp(_e25[2], 0.0, 1.0) * 255.0)) << 16 | uint(round(clamp(_e25[3], 0.0, 1.0) * 255.0)) << 24);
}

float radius_ratio(float sum, float side)
{
    bool local_16 = (bool)0;

    if (sum > side) {
        local_16 = (sum > 0.0);
    } else {
        local_16 = false;
    }
    bool _e8 = local_16;
    if (_e8) {
        return (side / sum);
    }
    return 1.0;
}

float4 outset_radii(float4 r, float spread)
{
    return (max((r + (spread).xxxx), (0.0).xxxx) * sign(max(r, (0.0).xxxx)));
}

float4 sampled_radii(uint k_4)
{
    const Mix _e1 = track_mix(k_4);
    float4 a_18 = asfloat(_e1.a);
    return max((a_18 + ((asfloat(_e1.b) - a_18) * _e1.e)), (0.0).xxxx);
}

float4 bound_radii(uint binding_index)
{
    float4 r_1 = (0.0).xxxx;
    uint n_1 = 0u;
    uint k_5 = (uint)0;
    float4 mask = (float4)0;
    bool local_17 = (bool)0;

    const Cold _e1 = track_extra(binding_index);
    uint4 corners = _e1.aux1_;
    uint2 loop_bound_3 = uint2(4294967295u, 4294967295u);
    bool loop_init_2 = true;
    while(true) {
        if (all(loop_bound_3 == uint2(0u, 0u))) { break; }
        loop_bound_3 -= uint2(loop_bound_3.y == 0u, 1u);
        if (!loop_init_2) {
            uint _e73 = n_1;
            n_1 = (_e73 + 1u);
        }
        loop_init_2 = false;
        uint _e8 = n_1;
        if (_e8 < 5u) {
        } else {
            break;
        }
        {
            uint _e11 = n_1;
            uint c_21 = (_e11 - 1u);
            const Track _e14 = track(binding_index);
            k_5 = _e14.head.y;
            mask = (1.0).xxxx;
            uint _e21 = n_1;
            if (_e21 > 0u) {
                k_5 = ((c_21 == 3u) ? corners.w : ((c_21 == 2u) ? corners.z : ((c_21 == 1u) ? corners.y : corners.x)));
                mask = float4(float((c_21 == 0u)), float((c_21 == 1u)), float((c_21 == 2u)), float((c_21 == 3u)));
            }
            uint _e50 = n_1;
            if (!((_e50 == 0u))) {
                uint _e56 = k_5;
                local_17 = (_e56 != 0u);
            } else {
                local_17 = true;
            }
            bool _e60 = local_17;
            if (_e60) {
                float4 _e61 = r_1;
                float4 _e62 = mask;
                uint _e67 = k_5;
                const float4 _e68 = sampled_radii(_e67);
                float4 _e69 = mask;
                r_1 = ((_e61 * ((1.0).xxxx - _e62)) + (_e68 * _e69));
            }
        }
    }
    float4 _e75 = r_1;
    return _e75;
}

float4 track_radii(uint k_6, float4 r_2, float4 base, float4 rect)
{
    float4 sums = float4((r_2.x + r_2.y), (r_2.y + r_2.z), (r_2.z + r_2.w), (r_2.w + r_2.x));
    float4 sides = base.zwzw;
    const float _e20 = radius_ratio(sums.x, sides.x);
    const float _e23 = radius_ratio(sums.y, sides.y);
    const float _e26 = radius_ratio(sums.z, sides.z);
    const float _e29 = radius_ratio(sums.w, sides.w);
    float4 ratios = float4(_e20, _e23, _e26, _e29);
    float f_10 = min(min(ratios.x, ratios.y), min(ratios.z, ratios.w));
    float4 inset = float4((rect.y - base.y), (((base.x + base.z) - rect.x) - rect.z), (((base.y + base.w) - rect.y) - rect.w), (rect.x - base.x));
    float4 reduced = max(((r_2 * f_10) - float4(max(inset.w, inset.x), max(inset.y, inset.x), max(inset.y, inset.z), max(inset.w, inset.z))), (0.0).xxxx);
    const Cold _e77 = track_extra(k_6);
    uint mask_1 = asuint(_e77.radii).x;
    float4 kept = float4((((mask_1).xxxx >> uint4(0u, 1u, 2u, 3u)) & (1u).xxxx));
    return ((reduced * sign(r_2)) * kept);
}

float4 inset_radii(float4 r_3, float4 s_1)
{
    return max(float4((r_3.x - max(s_1.w, s_1.x)), (r_3.y - max(s_1.y, s_1.x)), (r_3.z - max(s_1.y, s_1.z)), (r_3.w - max(s_1.w, s_1.z))), (0.0).xxxx);
}

float4 hollow_round(float4 inner, float4 r_4, float4 h)
{
    float4 k_17 = (r_4 * 0.29289323);
    float4 round_ = float4((inner.x + max(k_17.x, k_17.w)), (inner.y + max(k_17.x, k_17.y)), ((inner.x + inner.z) - max(k_17.y, k_17.z)), ((inner.y + inner.w) - max(k_17.z, k_17.w)));
    float2 o_1 = max((round_.zw - round_.xy), (0.0).xx);
    float2 e_6 = max((h.zw - h.xy), (0.0).xx);
    if ((o_1.x * o_1.y) > (e_6.x * e_6.y)) {
        return round_;
    }
    return h;
}

float4 hollow(uint kind, Varyings v_5)
{
    float4 inner_1 = (0.0).xxxx;
    float4 r_5 = (0.0).xxxx;
    float4 h_1 = (float4)0;

    if (kind == BORDER) {
        float4 w_3 = v_5.aux0_;
        inner_1 = float4((v_5.rect.xy + w_3.wx), max(((v_5.rect.zw - w_3.yz) - w_3.wx), (0.0).xx));
        const float4 _e26 = inset_radii(v_5.radii, w_3);
        r_5 = _e26;
    } else {
        if (kind == SHADOW) {
            inner_1 = v_5.aux0_;
            r_5 = asfloat(v_5.aux1_);
        } else {
            if (kind == INSET) {
                float reach_2 = (5.0 * asfloat(v_5.tail.x));
                float4 hole = v_5.aux0_;
                float4 hr = asfloat(v_5.aux1_);
                inner_1 = float4((hole.xy + (reach_2).xx), max((hole.zw - ((2.0 * reach_2)).xx), (0.0).xx));
                r_5 = (max(max(hr.x, hr.y), max(hr.z, hr.w))).xxxx;
            } else {
                return (0.0).xxxx;
            }
        }
    }
    float _e65 = inner_1.x;
    float _e67 = r_5.x;
    float _e69 = r_5.w;
    float _e73 = inner_1.y;
    float _e75 = inner_1.x;
    float _e77 = inner_1.z;
    float _e80 = r_5.y;
    float _e82 = r_5.z;
    float _e86 = inner_1.y;
    float _e88 = inner_1.w;
    float4 across_2 = float4((_e65 + max(_e67, _e69)), _e73, ((_e75 + _e77) - max(_e80, _e82)), (_e86 + _e88));
    float _e92 = inner_1.x;
    float _e94 = inner_1.y;
    float _e96 = r_5.x;
    float _e98 = r_5.y;
    float _e102 = inner_1.x;
    float _e104 = inner_1.z;
    float _e107 = inner_1.y;
    float _e109 = inner_1.w;
    float _e112 = r_5.z;
    float _e114 = r_5.w;
    float4 down = float4(_e92, (_e94 + max(_e96, _e98)), (_e102 + _e104), ((_e107 + _e109) - max(_e112, _e114)));
    float2 a_19 = max((across_2.zw - across_2.xy), (0.0).xx);
    float2 d_8 = max((down.zw - down.xy), (0.0).xx);
    h_1 = down;
    if ((a_19.x * a_19.y) >= (d_8.x * d_8.y)) {
        h_1 = across_2;
    }
    float4 _e138 = inner_1;
    float4 _e139 = r_5;
    float4 _e140 = h_1;
    const float4 _e141 = hollow_round(_e138, _e139, _e140);
    return _e141;
}

uint blur_level(float sigma)
{
    bool local_18 = (bool)0;

    if (!((sigma < 4.0))) {
        local_18 = (sigma > 170.66667);
    } else {
        local_18 = true;
    }
    bool _e9 = local_18;
    if (_e9) {
        return 1u;
    }
    if (sigma >= 32.0) {
        return 8u;
    }
    if (sigma >= 14.0) {
        return 4u;
    }
    return 2u;
}

float gated_blur(uint4 tail)
{
    bool local_19 = (bool)0;
    bool local_20 = (bool)0;
    bool local_21 = (bool)0;
    bool local_22 = (bool)0;

    float sigma_5 = asfloat(tail.x);
    uint f_11 = ((tail.w >> BLUR_LEVEL_SHIFT) & 255u);
    const uint _e8 = blur_level(sigma_5);
    if (!((_e8 == f_11))) {
        if (_e8 < f_11) {
            local_20 = ((tail.w & BLUR_FLOOR) != 0u);
        } else {
            local_20 = false;
        }
        bool _e22 = local_20;
        local_19 = _e22;
    } else {
        local_19 = true;
    }
    bool _e24 = local_19;
    if (!(_e24)) {
        if (_e8 > f_11) {
            local_22 = ((tail.w & BLUR_CEIL) != 0u);
        } else {
            local_22 = false;
        }
        bool _e37 = local_22;
        local_21 = _e37;
    } else {
        local_21 = true;
    }
    bool open = local_21;
    if (!(open)) {
        return -1.0;
    }
    if (f_11 == 1u) {
        return sigma_5;
    }
    float ff_1 = float(f_11);
    if ((tail.w & 6u) != 0u) {
        return ff_1;
    }
    return sqrt(max(((((sigma_5 * sigma_5) / (ff_1 * ff_1)) - 0.33333334) - (1.0 / ((6.0 * ff_1) * ff_1))), 0.0));
}

Stop ConstructStop(float arg0, uint arg1) {
    Stop ret = (Stop)0;
    ret.offset = arg0;
    ret.color = arg1;
    return ret;
}

float4 gradient_reach(Varyings v_6, uint kind_1, float4 b_3)
{
    bool local_23 = (bool)0;
    float4 r_6 = (float4)0;
    bool local_24 = (bool)0;
    bool local_25 = (bool)0;
    bool local_26 = (bool)0;
    bool local_27 = (bool)0;
    uint i_5 = 0u;
    bool local_28 = (bool)0;
    bool local_29 = (bool)0;
    bool local_30 = (bool)0;
    bool local_31 = (bool)0;
    bool local_32 = (bool)0;
    bool local_33 = (bool)0;

    if (!(((v_6.aux1_.x & GRADIENT_RAMP) == 0u))) {
        local_23 = ((v_6.aux1_.x & 29u) != 0u);
    } else {
        local_23 = true;
    }
    bool _e19 = local_23;
    if (_e19) {
        return b_3;
    }
    const Stop _e25 = sprig_stop((v_6.tail.y + v_6.tail.w));
    float lo_7 = _e25.offset;
    float hi_7 = asfloat(_e25.color);
    r_6 = float4(b_3.zw, b_3.xy);
    if (kind_1 == RADIAL) {
        float2 size_7 = v_6.aux0_.zw;
        if (hi_7 < REACH_FAR) {
            local_24 = (size_7.x > 0.0);
        } else {
            local_24 = false;
        }
        bool _e45 = local_24;
        if (_e45) {
            local_25 = (size_7.y > 0.0);
        } else {
            local_25 = false;
        }
        bool _e52 = local_25;
        if (!(_e52)) {
            return b_3;
        }
        float2 e_7 = (size_7 * max(hi_7, 0.0));
        r_6 = float4((v_6.aux0_.xy - e_7), (v_6.aux0_.xy + e_7));
    } else {
        float2 s_4 = v_6.aux0_.xy;
        float2 d_9 = (v_6.aux0_.zw - s_4);
        float len2_ = dot(d_9, d_9);
        if (len2_ > 0.0) {
            if (!((hi_7 < REACH_FAR))) {
                local_27 = (lo_7 > -1e30);
            } else {
                local_27 = true;
            }
            bool _e82 = local_27;
            local_26 = _e82;
        } else {
            local_26 = false;
        }
        bool _e84 = local_26;
        if (!(_e84)) {
            return b_3;
        }
        uint2 loop_bound_4 = uint2(4294967295u, 4294967295u);
        bool loop_init_3 = true;
        while(true) {
            if (all(loop_bound_4 == uint2(0u, 0u))) { break; }
            loop_bound_4 -= uint2(loop_bound_4.y == 0u, 1u);
            if (!loop_init_3) {
                uint _e211 = i_5;
                i_5 = (_e211 + 1u);
            }
            loop_init_3 = false;
            uint _e88 = i_5;
            if (_e88 < 4u) {
            } else {
                break;
            }
            {
                uint _e93 = i_5;
                if (!((_e93 == 1u))) {
                    uint _e99 = i_5;
                    local_28 = (_e99 == 2u);
                } else {
                    local_28 = true;
                }
                bool _e103 = local_28;
                uint _e107 = i_5;
                float2 a_20 = float2((_e103 ? b_3.z : b_3.x), ((_e107 >= 2u) ? b_3.w : b_3.y));
                uint _e114 = i_5;
                if (!((_e114 == 0u))) {
                    uint _e120 = i_5;
                    local_29 = (_e120 == 1u);
                } else {
                    local_29 = true;
                }
                bool _e124 = local_29;
                uint _e128 = i_5;
                if (!((_e128 == 1u))) {
                    uint _e134 = i_5;
                    local_30 = (_e134 == 2u);
                } else {
                    local_30 = true;
                }
                bool _e138 = local_30;
                float2 c_22 = float2((_e124 ? b_3.z : b_3.x), (_e138 ? b_3.w : b_3.y));
                float ta_1 = (dot((a_20 - s_4), d_9) / len2_);
                float tc = (dot((c_22 - s_4), d_9) / len2_);
                if (ta_1 >= lo_7) {
                    local_31 = (ta_1 <= hi_7);
                } else {
                    local_31 = false;
                }
                bool _e152 = local_31;
                if (_e152) {
                    float4 _e153 = r_6;
                    float4 _e156 = r_6;
                    r_6 = float4(min(_e153.xy, a_20), max(_e156.zw, a_20));
                }
                if (abs(lo_7) < REACH_FAR) {
                    local_32 = (((ta_1 - lo_7) * (tc - lo_7)) < 0.0);
                } else {
                    local_32 = false;
                }
                bool _e171 = local_32;
                if (_e171) {
                    float2 q_4 = (a_20 + ((c_22 - a_20) * ((lo_7 - ta_1) / (tc - ta_1))));
                    float4 _e178 = r_6;
                    float4 _e181 = r_6;
                    r_6 = float4(min(_e178.xy, q_4), max(_e181.zw, q_4));
                }
                if (abs(hi_7) < REACH_FAR) {
                    local_33 = (((ta_1 - hi_7) * (tc - hi_7)) < 0.0);
                } else {
                    local_33 = false;
                }
                bool _e196 = local_33;
                if (_e196) {
                    float2 q_5 = (a_20 + ((c_22 - a_20) * ((hi_7 - ta_1) / (tc - ta_1))));
                    float4 _e203 = r_6;
                    float4 _e206 = r_6;
                    r_6 = float4(min(_e203.xy, q_5), max(_e206.zw, q_5));
                }
            }
        }
    }
    float4 _e213 = r_6;
    float4 _e220 = r_6;
    r_6 = float4(max((_e213.xy - (1.0).xx), b_3.xy), min((_e220.zw + (1.0).xx), b_3.zw));
    float4 _e228 = r_6;
    float4 _e230 = r_6;
    float4 _e232 = r_6;
    return float4(_e228.xy, max(_e230.zw, _e232.xy));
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

float fade_of(uint c_3)
{
    float a_2 = 1.0;
    uint k_7 = (uint)0;
    bool local_34 = (bool)0;
    float o = (float)0;

    const Clip _e3 = sprig_clip(c_3);
    k_7 = _e3.alpha;
    uint2 loop_bound_5 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_5 == uint2(0u, 0u))) { break; }
        loop_bound_5 -= uint2(loop_bound_5.y == 0u, 1u);
        uint _e6 = k_7;
        if (_e6 != 0u) {
            float _e11 = a_2;
            local_34 = (_e11 > 0.0);
        } else {
            local_34 = false;
        }
        bool _e15 = local_34;
        if (_e15) {
        } else {
            break;
        }
        {
            uint _e16 = k_7;
            const Clip _e17 = sprig_clip(_e16);
            o = _e17.rect.x;
            uint t_20 = (_e17.flags >> 16u);
            if (t_20 != 0u) {
                const Mix _e26 = track_mix(t_20);
                float start_8 = asfloat(_e26.a.x);
                o = clamp((start_8 + ((asfloat(_e26.b.x) - start_8) * _e26.e)), 0.0, 1.0);
            }
            float _e40 = a_2;
            float _e41 = o;
            a_2 = (_e40 * _e41);
            const Clip _e44 = sprig_clip(_e17.parent);
            k_7 = _e44.alpha;
        }
    }
    float _e46 = a_2;
    return _e46;
}

bool clip_holds(Clip k_8, float4 b_4)
{
    float2 t_1 = (0.0).xx;
    bool local_35 = (bool)0;
    bool local_36 = (bool)0;
    bool local_37 = (bool)0;
    bool local_38 = (bool)0;
    bool local_39 = (bool)0;
    bool local_40 = (bool)0;
    bool local_41 = (bool)0;
    bool local_42 = (bool)0;
    bool local_43 = (bool)0;
    bool local_44 = (bool)0;
    bool local_45 = (bool)0;
    bool local_46 = (bool)0;

    if (k_8.radii.w < 0.0) {
        return false;
    }
    if (k_8.xform != 0u) {
        const Xform _e14 = xform(k_8.xform);
        if (_e14.t.w != 0.0) {
            return false;
        }
        t_1 = _e14.t.xy;
    }
    float2 _e23 = t_1;
    float2 lo_8 = (b_4.xy - _e23);
    float2 _e26 = t_1;
    float2 hi_8 = (b_4.zw - _e26);
    float4 r_10 = float4(k_8.rect.xy, (k_8.rect.xy + k_8.rect.zw));
    if (!(any((lo_8 < r_10.xy)))) {
        local_35 = any((hi_8 > r_10.zw));
    } else {
        local_35 = true;
    }
    bool _e46 = local_35;
    if (_e46) {
        return false;
    }
    float4 s_5 = k_8.radii;
    if (!((s_5.x <= 0.0))) {
        local_36 = (lo_8.x >= (r_10.x + s_5.x));
    } else {
        local_36 = true;
    }
    bool _e61 = local_36;
    if (!(_e61)) {
        local_37 = (lo_8.y >= (r_10.y + s_5.x));
    } else {
        local_37 = true;
    }
    bool _e71 = local_37;
    if (_e71) {
        if (!((s_5.y <= 0.0))) {
            local_39 = (hi_8.x <= (r_10.z - s_5.y));
        } else {
            local_39 = true;
        }
        bool _e86 = local_39;
        if (!(_e86)) {
            local_40 = (lo_8.y >= (r_10.y + s_5.y));
        } else {
            local_40 = true;
        }
        bool _e96 = local_40;
        local_38 = _e96;
    } else {
        local_38 = false;
    }
    bool _e98 = local_38;
    if (_e98) {
        if (!((s_5.z <= 0.0))) {
            local_42 = (hi_8.x <= (r_10.z - s_5.z));
        } else {
            local_42 = true;
        }
        bool _e113 = local_42;
        if (!(_e113)) {
            local_43 = (hi_8.y <= (r_10.w - s_5.z));
        } else {
            local_43 = true;
        }
        bool _e123 = local_43;
        local_41 = _e123;
    } else {
        local_41 = false;
    }
    bool _e125 = local_41;
    if (_e125) {
        if (!((s_5.w <= 0.0))) {
            local_45 = (lo_8.x >= (r_10.x + s_5.w));
        } else {
            local_45 = true;
        }
        bool _e140 = local_45;
        if (!(_e140)) {
            local_46 = (hi_8.y <= (r_10.w - s_5.w));
        } else {
            local_46 = true;
        }
        bool _e150 = local_46;
        local_44 = _e150;
    } else {
        local_44 = false;
    }
    bool _e152 = local_44;
    return _e152;
}

bool clips_hold(uint clip_, float4 b_5)
{
    uint i_7 = (uint)0;
    bool local_47 = (bool)0;

    i_7 = clip_;
    uint2 loop_bound_6 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_6 == uint2(0u, 0u))) { break; }
        loop_bound_6 -= uint2(loop_bound_6.y == 0u, 1u);
        uint _e3 = i_7;
        if (_e3 != 0u) {
        } else {
            break;
        }
        {
            uint _e6 = i_7;
            const Clip _e7 = sprig_clip(_e6);
            if ((_e7.flags & FADES) == 0u) {
                const bool _e15 = clip_holds(_e7, b_5);
                local_47 = !(_e15);
            } else {
                local_47 = false;
            }
            bool _e18 = local_47;
            if (_e18) {
                return false;
            }
            i_7 = _e7.parent;
        }
    }
    return true;
}

Varyings sprig_vertex(uint vi_1, Instance inst_1)
{
    uint kind_2 = (uint)0;
    Cold rest = (Cold)0;
    Varyings out_2 = (Varyings)0;
    bool local_48 = (bool)0;
    bool local_49 = (bool)0;
    bool local_50 = (bool)0;
    bool local_51 = (bool)0;
    bool local_52 = (bool)0;
    uint following = (uint)0;
    uint k_9 = (uint)0;
    float4 base_1 = (float4)0;
    bool local_53 = (bool)0;
    bool local_54 = (bool)0;
    bool local_55 = (bool)0;
    bool local_56 = (bool)0;
    bool local_57 = (bool)0;
    bool shut = false;
    bool local_58 = (bool)0;
    float4 b_6 = (float4)0;
    bool local_59 = (bool)0;
    uint quad = (uint)0;
    bool local_60 = (bool)0;
    bool local_61 = (bool)0;
    bool local_62 = (bool)0;
    float2 p_2 = (float2)0;
    float4 h_2 = (float4)0;
    bool flat = (bool)0;
    bool local_63 = (bool)0;
    bool local_64 = (bool)0;
    bool local_65 = (bool)0;

    kind_2 = (inst_1.head.x & 65535u);
    uint follows = (inst_1.head.x >> 16u);
    uint more = inst_1.head.w;
    uint _e14 = kind_2;
    if (_e14 == BARE_GLYPH) {
        kind_2 = GLYPH;
        rest.aux0_ = float4(float((more & 65535u)), float((more >> 16u)), 0.0, 0.0);
    } else {
        const Cold _e28 = sprig_cold(more);
        rest = _e28;
    }
    out_2.rect = inst_1.rect;
    float4 _e34 = rest.radii;
    out_2.radii = _e34;
    float4 _e37 = rest.aux0_;
    out_2.aux0_ = _e37;
    uint4 _e40 = rest.aux1_;
    out_2.aux1_ = _e40;
    uint _e43 = kind_2;
    out_2.head = uint4(inst_1.color, _e43, inst_1.head.yz);
    uint4 _e49 = rest.tail;
    out_2.tail = _e49;
    out_2.tile_gap = (0.0).xx;
    uint _e53 = kind_2;
    if (!((_e53 == LINEAR))) {
        uint _e59 = kind_2;
        local_48 = (_e59 == RADIAL);
    } else {
        local_48 = true;
    }
    bool _e63 = local_48;
    if (!(_e63)) {
        uint _e67 = kind_2;
        local_49 = (_e67 == CONIC);
    } else {
        local_49 = true;
    }
    bool gradient = local_49;
    if (gradient) {
        uint _e76 = rest.aux1_.x;
        local_50 = ((_e76 & TILE_GAPS) != 0u);
    } else {
        local_50 = false;
    }
    bool _e82 = local_50;
    if (!(_e82)) {
        uint _e86 = kind_2;
        if (_e86 == IMAGE) {
            uint _e93 = rest.aux1_.z;
            local_52 = ((_e93 & IMAGE_GAPS) != 0u);
        } else {
            local_52 = false;
        }
        bool _e99 = local_52;
        local_51 = _e99;
    } else {
        local_51 = true;
    }
    bool _e101 = local_51;
    if (_e101) {
        const Cold _e105 = sprig_cold((more + 1u));
        out_2.tile_gap = _e105.radii.xy;
    }
    following = follows;
    uint2 loop_bound_7 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_7 == uint2(0u, 0u))) { break; }
        loop_bound_7 -= uint2(loop_bound_7.y == 0u, 1u);
        uint _e109 = following;
        if (_e109 == 0u) {
            break;
        }
        uint binding_index_1 = following;
        const Track _e113 = track(binding_index_1);
        uint _e114 = following;
        k_9 = _e114;
        base_1 = inst_1.rect;
        following = 0u;
        if ((_e113.head.x & TRACK_BINDING) != 0u) {
            k_9 = _e113.head.y;
            following = _e113.head.z;
            base_1 = asfloat(_e113.a);
        }
        uint _e131 = k_9;
        const Track _e132 = track(_e131);
        if ((_e132.head.x & RADIUS_TRACK) != 0u) {
            const float4 _e139 = bound_radii(binding_index_1);
            uint _e140 = kind_2;
            if (_e140 == HOST) {
                uint _e144 = k_9;
                float4 _e145 = base_1;
                const float4 _e148 = track_radii(_e144, _e139, _e145, asfloat(_e113.b));
                out_2.radii = (_e148 * asfloat(_e113.head.w));
            } else {
                uint _e153 = kind_2;
                if (_e153 == SHADOW) {
                    uint _e160 = rest.tail.w;
                    local_53 = ((_e160 & SEAM_UNDERLAY) != 0u);
                } else {
                    local_53 = false;
                }
                bool _e166 = local_53;
                if (_e166) {
                    float4 bound = asfloat(_e113.b);
                    uint _e169 = k_9;
                    float4 _e170 = base_1;
                    const float4 _e171 = track_radii(_e169, _e139, _e170, bound);
                    float2 lo_9 = max((inst_1.rect.xy - bound.xy), (0.0).xx);
                    float2 hi_9 = max((((bound.xy + bound.zw) - inst_1.rect.xy) - inst_1.rect.zw), (0.0).xx);
                    float4 dx = float4(lo_9.x, hi_9.x, hi_9.x, lo_9.x);
                    float4 dy = float4(lo_9.y, lo_9.y, hi_9.y, hi_9.y);
                    const Cold _e201 = track_extra(binding_index_1);
                    float4 own = _e201.radii;
                    out_2.radii = max(max(own, (((_e171 - dx) - dy) - sqrt(((2.0 * dx) * dy)))), (0.0).xxxx);
                    uint _e216 = k_9;
                    float4 _e217 = base_1;
                    float4 _e219 = rest.aux0_;
                    const float4 _e220 = track_radii(_e216, _e139, _e217, _e219);
                    out_2.aux1_ = asuint(_e220);
                } else {
                    uint _e222 = kind_2;
                    if (_e222 == SHADOW) {
                        uint _e225 = k_9;
                        float4 _e226 = base_1;
                        float4 _e227 = base_1;
                        const float4 _e228 = track_radii(_e225, _e139, _e226, _e227);
                        float _e232 = base_1.z;
                        float spread_1 = ((inst_1.rect.z - _e232) * 0.5);
                        const float4 _e237 = outset_radii(_e228, spread_1);
                        out_2.radii = _e237;
                        uint _e239 = k_9;
                        float4 _e240 = base_1;
                        float4 _e242 = rest.aux0_;
                        const float4 _e243 = track_radii(_e239, _e139, _e240, _e242);
                        out_2.aux1_ = asuint(_e243);
                    } else {
                        uint _e246 = k_9;
                        float4 _e247 = base_1;
                        const float4 _e249 = track_radii(_e246, _e139, _e247, inst_1.rect);
                        out_2.radii = _e249;
                        uint _e250 = kind_2;
                        if (_e250 == INSET) {
                            float _e255 = rest.aux0_.z;
                            float spread_2 = ((_e255 - inst_1.rect.z) * 0.5);
                            float4 _e263 = out_2.radii;
                            const float4 _e264 = outset_radii(_e263, spread_2);
                            out_2.aux1_ = asuint(_e264);
                        }
                    }
                }
            }
        } else {
            uint _e266 = k_9;
            const Mix _e267 = track_mix(_e266);
            float e_8 = _e267.e;
            uint _e269 = k_9;
            const Track _e270 = track(_e269);
            if ((_e270.head.x & SHADOW_TRACK) != 0u) {
                float4 a_21 = asfloat(_e267.a);
                float4 s_6 = (a_21 + ((asfloat(_e267.b) - a_21) * e_8));
                bool present_a = ((_e267.extra_a.y & 1u) != 0u);
                bool present_b = ((_e267.extra_b.y & 1u) != 0u);
                if (!(!(present_a))) {
                    if (present_b) {
                        local_55 = (e_8 >= 0.5);
                    } else {
                        local_55 = false;
                    }
                    bool _e305 = local_55;
                    local_54 = _e305;
                } else {
                    local_54 = true;
                }
                bool use_b = local_54;
                uint flags_5 = (use_b ? _e267.extra_b.y : _e267.extra_a.y);
                bool inset_1 = ((flags_5 & 2u) != 0u);
                if (!(present_a)) {
                    local_56 = present_b;
                } else {
                    local_56 = true;
                }
                bool _e321 = local_56;
                if (_e321) {
                    uint _e324 = kind_2;
                    local_57 = (inset_1 == (_e324 == INSET));
                } else {
                    local_57 = false;
                }
                bool visible_shadow = local_57;
                const uint _e337 = mix_color(_e267.extra_a.x, _e267.extra_b.x, e_8);
                out_2.head.x = (visible_shadow ? _e337 : 0u);
                out_2.tail.x = asuint((max(s_6.z, 0.0) * 0.5));
                uint _e350 = kind_2;
                float spread_3 = ((_e350 == INSET) ? -(s_6.w) : s_6.w);
                float4 _e355 = out_2.rect;
                float4 _e362 = out_2.rect;
                float4 r_11 = float4(((_e355.xy + s_6.xy) - (spread_3).xx), max((_e362.zw + ((2.0 * spread_3)).xx), (0.0).xx));
                float4 _e373 = out_2.radii;
                const float4 _e374 = outset_radii(_e373, spread_3);
                uint _e375 = kind_2;
                if (_e375 == INSET) {
                    out_2.aux0_ = r_11;
                    out_2.aux1_ = asuint(_e374);
                } else {
                    out_2.rect = r_11;
                    out_2.radii = _e374;
                }
            } else {
                uint _e383 = k_9;
                const Track _e384 = track(_e383);
                if ((_e384.head.x & FILTER_TRACK) != 0u) {
                    float4 a_22 = asfloat(_e267.a);
                    float4 value_1 = (a_22 + ((asfloat(_e267.b) - a_22) * e_8));
                    uint _e398 = kind_2;
                    if (_e398 == BLUR) {
                        out_2.tail.x = asuint(max(value_1.x, 0.0));
                    } else {
                        uint _e407 = kind_2;
                        if (_e407 == LAYER) {
                            float4 _e412 = out_2.rect;
                            float4 _e425 = out_2.rect;
                            out_2.rect = float4((_e412.xy + (sign(value_1.yz) * floor((abs(value_1.yz) + (0.5).xx)))), _e425.zw);
                            uint _e428 = k_9;
                            const Track _e429 = track(_e428);
                            if ((_e429.head.x & FILTER_TINT) != 0u) {
                                const uint _e442 = mix_color(_e267.extra_a.x, _e267.extra_b.x, e_8);
                                out_2.head.x = _e442;
                                uint _e445 = out_2.tail.w;
                                out_2.tail.w = (_e445 | LAYER_TINT);
                            }
                        }
                    }
                } else {
                    uint _e448 = kind_2;
                    if (_e448 == LAYER) {
                        float a_23 = asfloat(_e267.a.x);
                        out_2.tail.x = asuint(clamp((a_23 + ((asfloat(_e267.b.x) - a_23) * e_8)), 0.0, 1.0));
                    } else {
                        uint _e466 = kind_2;
                        if (_e466 == BORDER) {
                            uint _e469 = k_9;
                            const Track _e470 = track(_e469);
                            if ((_e470.head.x & BORDER_COLOR_TRACK) != 0u) {
                                uint _e479 = out_2.tail.w;
                                if ((_e479 & ONE_COLOR) != 0u) {
                                    uint _e487 = out_2.head.x;
                                    out_2.aux1_ = (_e487).xxxx;
                                }
                                uint _e489 = k_9;
                                const Track _e490 = track(_e489);
                                uint side_2 = ((_e490.head.x >> BORDER_SIDE_SHIFT) & 3u);
                                const uint _e501 = mix_color(_e267.a.x, _e267.b.x, e_8);
                                bool should_continue = false;
                                switch(side_2) {
                                    case 0u: {
                                        out_2.aux1_.x = _e501;
                                        break;
                                    }
                                    case 1u: {
                                        out_2.aux1_.y = _e501;
                                        break;
                                    }
                                    case 2u: {
                                        out_2.aux1_.z = _e501;
                                        break;
                                    }
                                    default: {
                                        out_2.aux1_.w = _e501;
                                        break;
                                    }
                                }
                            } else {
                                const uint _e515 = mix_color(_e267.a.x, _e267.b.x, e_8);
                                const uint _e520 = mix_color(_e267.a.y, _e267.b.y, e_8);
                                const uint _e525 = mix_color(_e267.a.z, _e267.b.z, e_8);
                                const uint _e530 = mix_color(_e267.a.w, _e267.b.w, e_8);
                                out_2.aux1_ = uint4(_e515, _e520, _e525, _e530);
                            }
                            uint _e534 = out_2.tail.w;
                            out_2.tail.w = (_e534 & 4294967279u);
                        } else {
                            const uint _e543 = mix_color(_e267.a.x, _e267.b.x, e_8);
                            out_2.head.x = _e543;
                        }
                    }
                }
            }
        }
    }
    uint _e546 = kind_2;
    if (_e546 == BLUR) {
        uint _e553 = out_2.tail.w;
        local_58 = ((_e553 & BLUR_GATED) != 0u);
    } else {
        local_58 = false;
    }
    bool _e559 = local_58;
    if (_e559) {
        uint4 _e561 = out_2.tail;
        const float _e562 = gated_blur(_e561);
        shut = (_e562 < 0.0);
        out_2.tail.x = asuint(_e562);
    }
    float4 _e569 = out_2.rect;
    float4 _e572 = out_2.rect;
    float4 _e575 = out_2.rect;
    b_6 = float4(_e569.xy, (_e572.xy + _e575.zw));
    uint _e580 = kind_2;
    if (_e580 == SHADOW) {
        uint _e585 = out_2.tail.x;
        float pad = ((3.0 * asfloat(_e585)) + 1.0);
        float4 _e591 = b_6;
        b_6 = (_e591 + float4(-(pad), -(pad), pad, pad));
    }
    uint _e596 = kind_2;
    if (!((_e596 == LINEAR))) {
        uint _e602 = kind_2;
        local_59 = (_e602 == RADIAL);
    } else {
        local_59 = true;
    }
    bool _e606 = local_59;
    if (_e606) {
        Varyings _e607 = out_2;
        uint _e608 = kind_2;
        float4 _e609 = b_6;
        const float4 _e610 = gradient_reach(_e607, _e608, _e609);
        b_6 = _e610;
    }
    const float _e613 = fade_of(inst_1.head.y);
    quad = vi_1;
    if (vi_1 >= 4u) {
        quad = min((vi_1 - 4u), 3u);
    }
    uint _e621 = quad;
    uint _e625 = quad;
    float2 corner_3 = float2(float((_e621 & 1u)), float((_e625 >> 1u)));
    const Globals _e630 = sprig_globals();
    out_2.alpha = _e613;
    if (inst_1.head.z != 0u) {
        const Xform _e638 = xform(inst_1.head.z);
        if (_e638.t.w == PROJECTIVE) {
            const Rows _e643 = forward(_e638);
            float4 _e644 = b_6;
            const float _e646 = corner_reach(_e638, _e643, _e644.xy);
            float4 _e647 = b_6;
            const float _e649 = corner_reach(_e638, _e643, _e647.zy);
            float4 _e651 = b_6;
            const float _e653 = corner_reach(_e638, _e643, _e651.zw);
            float4 _e654 = b_6;
            const float _e656 = corner_reach(_e638, _e643, _e654.xw);
            float reach_3 = min(max(max(_e646, _e649), max(_e653, _e656)), MAX_PROJECTIVE_REACH);
            float4 _e661 = b_6;
            float4 grown = (_e661 + float4(-(reach_3), -(reach_3), reach_3, reach_3));
            float2 lp = lerp(grown.xy, grown.zw, corner_3);
            float w_4 = (((_e643.r2_.x * lp.x) + (_e643.r2_.y * lp.y)) + _e643.r2_.z);
            float x_22 = (((_e643.r0_.x * lp.x) + (_e643.r0_.y * lp.y)) + _e643.r0_.z);
            float y_3 = (((_e643.r1_.x * lp.x) + (_e643.r1_.y * lp.y)) + _e643.r1_.z);
            out_2.position = float4(((((x_22 - (_e630.origin.x * w_4)) / _e630.size.x) * 2.0) - w_4), -(((((y_3 - (_e630.origin.y * w_4)) / _e630.size.y) * 2.0) - w_4)), 0.0, w_4);
            if (!((_e613 <= 0.0))) {
                local_60 = (_e638.t.z <= 0.0);
            } else {
                local_60 = true;
            }
            bool _e739 = local_60;
            if (_e739) {
                out_2.position = float4(0.0, 0.0, 0.0, 1.0);
            }
            Varyings _e746 = out_2;
            const Varyings varyings = _e746;
            return varyings;
        }
    }
    float4 _e749 = b_6;
    const float4 _e750 = device_bounds(inst_1.head.z, _e749);
    b_6 = _e750;
    const Clip _e753 = sprig_clip(inst_1.head.y);
    float4 cb = _e753.bounds;
    float4 _e755 = b_6;
    float4 _e759 = b_6;
    b_6 = float4(max(_e755.xy, cb.xy), min(_e759.zw, cb.zw));
    float4 _e764 = b_6;
    float4 _e767 = b_6;
    b_6 = float4(floor(_e764.xy), ceil(_e767.zw));
    float4 _e771 = b_6;
    float4 _e773 = b_6;
    float4 _e775 = b_6;
    b_6 = float4(_e771.xy, max(_e773.zw, _e775.xy));
    uint _e779 = kind_2;
    if (_e779 != HOST) {
        float4 _e786 = b_6;
        const bool _e787 = clips_hold(inst_1.head.y, _e786);
        local_61 = _e787;
    } else {
        local_61 = false;
    }
    bool _e789 = local_61;
    if (_e789) {
        out_2.head.z = 0u;
    }
    if (!((_e613 <= 0.0))) {
        bool _e798 = shut;
        local_62 = _e798;
    } else {
        local_62 = true;
    }
    bool _e800 = local_62;
    if (_e800) {
        float4 _e801 = b_6;
        float4 _e803 = b_6;
        b_6 = float4(_e801.xy, _e803.xy);
    }
    float4 _e806 = b_6;
    float4 _e808 = b_6;
    p_2 = lerp(_e806.xy, _e808.zw, corner_3);
    if (vi_1 >= 4u) {
        uint _e814 = kind_2;
        Varyings _e815 = out_2;
        const float4 _e816 = hollow(_e814, _e815);
        h_2 = _e816;
        flat = (inst_1.head.z == 0u);
        bool _e823 = flat;
        if (!(_e823)) {
            const Xform _e827 = xform(inst_1.head.z);
            flat = (_e827.t.w == 0.0);
            float4 _e832 = h_2;
            h_2 = (_e832 + float4(_e827.t.xy, _e827.t.xy));
        }
        float4 _e839 = h_2;
        float4 _e845 = b_6;
        float4 _e848 = h_2;
        float4 _e854 = b_6;
        h_2 = float4(max((ceil(_e839.xy) + (1.0).xx), _e845.xy), min((floor(_e848.zw) - (1.0).xx), _e854.zw));
        bool _e858 = flat;
        if (_e858) {
            float _e862 = h_2.z;
            float _e864 = h_2.x;
            local_63 = (_e862 > _e864);
        } else {
            local_63 = false;
        }
        bool _e867 = local_63;
        if (_e867) {
            float _e871 = h_2.w;
            float _e873 = h_2.y;
            local_64 = (_e871 > _e873);
        } else {
            local_64 = false;
        }
        bool _e876 = local_64;
        if (_e876) {
            uint j_3 = (vi_1 - 4u);
            uint c_23 = ((j_3 >> 1u) & 3u);
            if (!((c_23 == 1u))) {
                local_65 = (c_23 == 2u);
            } else {
                local_65 = true;
            }
            bool _e891 = local_65;
            float2 at_7 = float2(float(_e891), float((c_23 >= 2u)));
            if ((j_3 & 1u) != 0u) {
                float4 _e901 = h_2;
                float4 _e903 = h_2;
                p_2 = lerp(_e901.xy, _e903.zw, at_7);
            } else {
                float4 _e906 = b_6;
                float4 _e908 = b_6;
                p_2 = lerp(_e906.xy, _e908.zw, at_7);
            }
        }
    }
    float2 _e911 = p_2;
    float2 ndc = ((((_e911 - _e630.origin) / _e630.size) * 2.0) - (1.0).xx);
    out_2.position = float4(ndc.x, -(ndc.y), 0.0, 1.0);
    Varyings _e928 = out_2;
    const Varyings varyings_1 = _e928;
    return varyings_1;
}

float3 edge(float4 rect_1, float4 radii, float2 p_3)
{
    float r_7 = (float)0;
    bool local_66 = (bool)0;

    float2 h_4 = (rect_1.zw * 0.5);
    float2 q0_1 = (p_3 - (rect_1.xy + h_4));
    if (q0_1.x < 0.0) {
        r_7 = ((q0_1.y < 0.0) ? radii.x : radii.w);
    } else {
        r_7 = ((q0_1.y < 0.0) ? radii.y : radii.z);
    }
    float _e25 = r_7;
    r_7 = min(_e25, min(h_4.x, h_4.y));
    float _e32 = r_7;
    float2 q_6 = ((abs(q0_1) - h_4) + (_e32).xx);
    float2 s_7 = float2(((q0_1.x < 0.0) ? -1.0 : 1.0), ((q0_1.y < 0.0) ? -1.0 : 1.0));
    if (q_6.x > 0.0) {
        local_66 = (q_6.y > 0.0);
    } else {
        local_66 = false;
    }
    bool _e57 = local_66;
    if (_e57) {
        float l_2 = sqrt(((q_6.x * q_6.x) + (q_6.y * q_6.y)));
        float _e66 = r_7;
        return float3((l_2 - _e66), ((s_7 * q_6) / (l_2).xx));
    }
    float _e75 = r_7;
    float d_10 = (max(q_6.x, q_6.y) - _e75);
    if (q_6.x > q_6.y) {
        return float3(d_10, s_7.x, 0.0);
    }
    return float3(d_10, 0.0, s_7.y);
}

float edge_coverage(float d_1, float2 n_2)
{
    float near = 1.0;

    float2 m_7 = abs(n_2);
    float a_24 = max(m_7.x, m_7.y);
    float b_22 = min(m_7.x, m_7.y);
    float flat_1 = ((a_24 - b_22) * 0.5);
    float end_1 = ((a_24 + b_22) * 0.5);
    float t_21 = abs(d_1);
    if (t_21 <= flat_1) {
        near = (0.5 + (t_21 / a_24));
    } else {
        if (t_21 < end_1) {
            float u_1 = (end_1 - t_21);
            near = (1.0 - ((u_1 * u_1) / ((2.0 * a_24) * b_22)));
        }
    }
    float _e31 = near;
    float _e34 = near;
    return ((d_1 <= 0.0) ? _e34 : (1.0 - _e31));
}

float coverage(float4 rect_2, float4 radii_1, float2 p_4)
{
    if (all((radii_1 <= (0.0).xxxx))) {
        float w_5 = clamp((min((p_4.x + 1.0), (rect_2.x + rect_2.z)) - max(p_4.x, rect_2.x)), 0.0, 1.0);
        float h_5 = clamp((min((p_4.y + 1.0), (rect_2.y + rect_2.w)) - max(p_4.y, rect_2.y)), 0.0, 1.0);
        return (w_5 * h_5);
    }
    const float3 _e39 = edge(rect_2, radii_1, (p_4 + (0.5).xx));
    const float _e42 = edge_coverage(_e39.x, _e39.yz);
    return _e42;
}

float affine_edge_coverage(float d_2, float2 g)
{
    float len2_1 = ((g.x * g.x) + (g.y * g.y));
    if (len2_1 <= 0.0) {
        return 0.0;
    }
    float k_18 = (1.0 / sqrt(len2_1));
    const float _e17 = edge_coverage((d_2 * k_18), (g * k_18));
    return _e17;
}

float coverage_x(float4 rect_3, float4 radii_2, uint x_5, float2 p_5)
{
    if (x_5 == 0u) {
        const float _e6 = coverage(rect_3, radii_2, p_5);
        return _e6;
    }
    const Xform _e7 = xform(x_5);
    if (_e7.t.w == 0.0) {
        const float _e15 = coverage(rect_3, radii_2, (p_5 - _e7.t.xy));
        return _e15;
    }
    if (_e7.t.w == PROJECTIVE) {
        const PixelFrame _e23 = frame(_e7, (p_5 + (0.5).xx));
        if (_e23.w <= 0.0) {
            return 0.0;
        }
        const float3 _e29 = edge(rect_3, radii_2, _e23.l);
        float2 pg = float2(((_e23.j.x * _e29.y) + (_e23.j.y * _e29.z)), ((_e23.j.z * _e29.y) + (_e23.j.w * _e29.z)));
        float plen = sqrt(((pg.x * pg.x) + (pg.y * pg.y)));
        if (!((plen > 0.0))) {
            return 0.0;
        }
        const float _e65 = edge_coverage((_e29.x / plen), (pg / (plen).xx));
        return _e65;
    }
    const float2 _e69 = local(x_5, (p_5 + (0.5).xx));
    const float3 _e70 = edge(rect_3, radii_2, _e69);
    const float _e91 = affine_edge_coverage(_e70.x, float2(((_e7.im.x * _e70.y) + (_e7.im.y * _e70.z)), ((_e7.im.z * _e70.y) + (_e7.im.w * _e70.z))));
    return _e91;
}

float joined_coverage(float4 rect_4, float4 radii_3, uint flags_1, uint x_6, float2 p_6, float2 lc)
{
    float4 j_4 = float4(min(((flags_1).xxxx & uint4(1u, 2u, 4u, 8u)), (1u).xxxx));
    float4 inside_1 = float4(step(rect_4.y, lc.y), (1.0 - step((rect_4.x + rect_4.z), lc.x)), (1.0 - step((rect_4.y + rect_4.w), lc.y)), step(rect_4.x, lc.x));
    float4 keep = lerp((1.0).xxxx, inside_1, j_4);
    float4 g_4 = (j_4 * JOIN_PAST);
    float4 grown_1 = float4((rect_4.x - g_4.w), (rect_4.y - g_4.x), ((rect_4.z + g_4.y) + g_4.w), ((rect_4.w + g_4.x) + g_4.z));
    const float _e67 = coverage_x(grown_1, radii_3, x_6, p_6);
    return ((((keep.x * keep.y) * keep.z) * keep.w) * _e67);
}

float fill_coverage(float4 rect_5, float4 radii_4, uint flags_2, uint x_7, float2 p_7, float2 lc_1)
{
    uint joins = (naga_div(flags_2, FILL_JOIN_TOP) & 15u);
    if (joins == 0u) {
        const float _e12 = coverage_x(rect_5, radii_4, x_7, p_7);
        return _e12;
    }
    const float _e13 = joined_coverage(rect_5, radii_4, joins, x_7, p_7, lc_1);
    return _e13;
}

bool host_masked(float4 radii_5, float alpha, uint clip_1)
{
    bool local_67 = (bool)0;
    uint i_8 = (uint)0;
    bool local_68 = (bool)0;
    bool local_69 = (bool)0;

    if (!((alpha < 1.0))) {
        local_67 = (max(max(radii_5.x, radii_5.y), max(radii_5.z, radii_5.w)) > 0.0);
    } else {
        local_67 = true;
    }
    bool _e18 = local_67;
    if (_e18) {
        return true;
    }
    i_8 = clip_1;
    uint2 loop_bound_8 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_8 == uint2(0u, 0u))) { break; }
        loop_bound_8 -= uint2(loop_bound_8.y == 0u, 1u);
        uint _e21 = i_8;
        if (_e21 != 0u) {
        } else {
            break;
        }
        {
            uint _e24 = i_8;
            const Clip _e25 = sprig_clip(_e24);
            if ((_e25.flags & FADES) == 0u) {
                if (!((_e25.radii.w < 0.0))) {
                    if (_e25.xform != 0u) {
                        const Xform _e44 = xform(_e25.xform);
                        local_69 = (_e44.t.w != 0.0);
                    } else {
                        local_69 = false;
                    }
                    bool _e50 = local_69;
                    local_68 = _e50;
                } else {
                    local_68 = true;
                }
                bool _e52 = local_68;
                if (_e52) {
                    return true;
                }
                float4 r_12 = _e25.radii;
                if (max(max(r_12.x, r_12.y), max(r_12.z, r_12.w)) > 0.0) {
                    return true;
                }
            }
            i_8 = _e25.parent;
        }
    }
    return false;
}

float2 stop_pair(uint i_9)
{
    const Stop _e1 = sprig_stop(i_9);
    return float2(_e1.offset, asfloat(_e1.color));
}

float2 jacobian_extents(float4 j)
{
    float p_38 = ((j.x * j.x) + (j.y * j.y));
    float q_7 = ((j.z * j.z) + (j.w * j.w));
    float r_13 = ((j.x * j.z) + (j.y * j.w));
    float mean = (0.5 * (p_38 + q_7));
    float disc = sqrt((((0.25 * (p_38 - q_7)) * (p_38 - q_7)) + (r_13 * r_13)));
    return float2(sqrt(max((mean - disc), 0.0)), sqrt((mean + disc)));
}

Nearest ConstructNearest(float arg0, float2 arg1, float arg2) {
    Nearest ret = (Nearest)0;
    ret.d = arg0;
    ret.n = arg1;
    ret.w = arg2;
    return ret;
}

Nearest no_nearest()
{
    const Nearest nearest = ConstructNearest(0.75, float2(1.0, 0.0), 1.0);
    return nearest;
}

uint naga_f2u32(float value) {
    return uint(clamp(value, 0.0, 4294967000.0));
}

uint path_entry(uint base_2, uint entries, uint i_10)
{
    const float2 _e7 = stop_pair(((base_2 + entries) + (i_10 >> 1u)));
    return naga_f2u32((((i_10 & 1u) == 1u) ? _e7.y : _e7.x));
}

float path_dot(float2 a_3, float2 b_7)
{
    return ((a_3.x * b_7.x) + (a_3.y * b_7.y));
}

Sd ConstructSd(float arg0, float2 arg1) {
    Sd ret = (Sd)0;
    ret.d = arg0;
    ret.n = arg1;
    return ret;
}

Sd box_distance(float qx, float qy, float2 ux, float2 uy)
{
    float2 n_3 = (float2)0;
    bool local_70 = (bool)0;

    float ox = max(qx, 0.0);
    float oy = max(qy, 0.0);
    float out_4 = sqrt(((ox * ox) + (oy * oy)));
    float d_11 = (out_4 + min(max(qx, qy), 0.0));
    n_3 = uy;
    if (qx > 0.0) {
        local_70 = (qy > 0.0);
    } else {
        local_70 = false;
    }
    bool _e24 = local_70;
    if (_e24) {
        n_3 = (((ux * ox) + (uy * oy)) / (out_4).xx);
    } else {
        if (qx > qy) {
            n_3 = ux;
        }
    }
    float2 _e31 = n_3;
    const Sd sd_1 = ConstructSd(d_11, _e31);
    return sd_1;
}

float path_cross(float2 a_4, float2 b_8)
{
    return ((a_4.x * b_8.y) - (a_4.y * b_8.x));
}

float2 path_perp(float2 u)
{
    return float2(-(u.y), u.x);
}

JoinNormals join_normals(float2 d0_, float2 d1_)
{
    JoinNormals out_3 = (JoinNormals)0;
    bool local_71 = (bool)0;

    const float _e3 = path_cross(d0_, d1_);
    if (abs(_e3) < 1e-6) {
        const float _e9 = path_dot(d0_, d1_);
        local_71 = (_e9 > 0.0);
    } else {
        local_71 = false;
    }
    bool _e13 = local_71;
    if (_e13) {
        out_3.valid = bool2(false, false);
        JoinNormals _e18 = out_3;
        const JoinNormals joinnormals = _e18;
        return joinnormals;
    }
    float s_8 = ((_e3 > 0.0) ? -1.0 : 1.0);
    const float2 _e25 = path_perp(d0_);
    out_3.n0_ = (_e25 * s_8);
    const float2 _e28 = path_perp(d1_);
    out_3.n1_ = (_e28 * s_8);
    float2 _e31 = out_3.n0_;
    float2 _e33 = out_3.n1_;
    float2 ms = (_e31 + _e33);
    const float _e35 = path_dot(ms, ms);
    float ml = sqrt(_e35);
    out_3.m = ((ml > 0.0) ? (ms / (ml).xx) : (0.0).xx);
    out_3.valid = bool2(true, (ml > 0.0));
    JoinNormals _e50 = out_3;
    const JoinNormals joinnormals_1 = _e50;
    return joinnormals_1;
}

float2 path_unit(float2 v_7, float2 fallback)
{
    const float _e2 = path_dot(v_7, v_7);
    float l_3 = sqrt(_e2);
    return ((l_3 > 0.0) ? (v_7 / (l_3).xx) : fallback);
}

float miter_reach(float2 m_1, float2 n1_, float limit)
{
    bool local_72 = (bool)0;

    const float _e3 = path_dot(m_1, n1_);
    if (_e3 > 0.0001) {
        local_72 = ((1.0 / _e3) <= limit);
    } else {
        local_72 = false;
    }
    bool _e12 = local_72;
    if (_e12) {
        return (1.0 / _e3);
    }
    return 0.0;
}

float line_closest(float2 p_8, float2 a_5, float2 b_9)
{
    float2 d_12 = (b_9 - a_5);
    const float _e4 = path_dot(d_12, d_12);
    if (_e4 > 0.0) {
        const float _e8 = path_dot((p_8 - a_5), d_12);
        return clamp((_e8 / _e4), 0.0, 1.0);
    }
    return 0.0;
}

Sd convex_distance(float2 p_9, float2 q0_, float2 q1_, float2 q2_, float2 q3_)
{
    float best = F32_MAX;
    float2 near_1 = (float2)0;
    bool pos = true;
    bool neg = true;
    uint i_11 = 0u;
    float2 a_6 = (float2)0;
    float2 b_10 = (float2)0;
    bool local_73 = (bool)0;
    bool local_74 = (bool)0;
    bool local_75 = (bool)0;

    near_1 = p_9;
    uint2 loop_bound_9 = uint2(4294967295u, 4294967295u);
    bool loop_init_4 = true;
    while(true) {
        if (all(loop_bound_9 == uint2(0u, 0u))) { break; }
        loop_bound_9 -= uint2(loop_bound_9.y == 0u, 1u);
        if (!loop_init_4) {
            uint _e75 = i_11;
            i_11 = (_e75 + 1u);
        }
        loop_init_4 = false;
        uint _e14 = i_11;
        if (_e14 < 4u) {
        } else {
            break;
        }
        {
            a_6 = q0_;
            b_10 = q1_;
            uint _e19 = i_11;
            if (_e19 == 1u) {
                a_6 = q1_;
                b_10 = q2_;
            } else {
                uint _e22 = i_11;
                if (_e22 == 2u) {
                    a_6 = q2_;
                    b_10 = q3_;
                } else {
                    uint _e25 = i_11;
                    if (_e25 == 3u) {
                        a_6 = q3_;
                        b_10 = q0_;
                    }
                }
            }
            float2 _e28 = a_6;
            float2 _e29 = b_10;
            const float _e30 = line_closest(p_9, _e28, _e29);
            float _e32 = a_6.x;
            float _e34 = b_10.x;
            float _e36 = a_6.x;
            float _e41 = a_6.y;
            float _e43 = b_10.y;
            float _e45 = a_6.y;
            float2 c_24 = float2((_e32 + ((_e34 - _e36) * _e30)), (_e41 + ((_e43 - _e45) * _e30)));
            float2 v_34 = (p_9 - c_24);
            const float _e51 = path_dot(v_34, v_34);
            float _e52 = best;
            if (_e51 < _e52) {
                best = _e51;
                near_1 = c_24;
            }
            float2 _e54 = b_10;
            float2 _e55 = a_6;
            float2 _e57 = a_6;
            const float _e59 = path_cross((_e54 - _e55), (p_9 - _e57));
            bool _e60 = pos;
            if (_e60) {
                local_73 = (_e59 >= 0.0);
            } else {
                local_73 = false;
            }
            bool _e66 = local_73;
            pos = _e66;
            bool _e67 = neg;
            if (_e67) {
                local_74 = (_e59 <= 0.0);
            } else {
                local_74 = false;
            }
            bool _e73 = local_74;
            neg = _e73;
        }
    }
    float _e77 = best;
    float d_13 = sqrt(_e77);
    float2 _e79 = near_1;
    float2 v_35 = (p_9 - _e79);
    float2 n_13 = ((d_13 > 0.0) ? (v_35 / (d_13).xx) : float2(1.0, 0.0));
    bool _e89 = pos;
    if (!(_e89)) {
        bool _e93 = neg;
        local_75 = _e93;
    } else {
        local_75 = true;
    }
    bool _e95 = local_75;
    if (_e95) {
        const Sd sd_2 = ConstructSd(-(d_13), -(n_13));
        return sd_2;
    }
    const Sd sd_3 = ConstructSd(d_13, n_13);
    return sd_3;
}

Hit stroke_point(uint base_3, float2 p_10, uint e_2, float hw, float limit_1, uint cap, float reach)
{
    Hit hit = (Hit)0;
    bool local_76 = (bool)0;
    bool local_77 = (bool)0;

    hit.some = false;
    uint at_8 = (base_3 + naga_div(e_2, ENTRY));
    const float2 _e13 = stop_pair(at_8);
    float2 w_6 = (p_10 - _e13);
    const float _e15 = path_dot(w_6, w_6);
    float cd = sqrt(_e15);
    float2 cn_1 = ((cd > 0.0) ? (w_6 / (cd).xx) : float2(1.0, 0.0));
    if (naga_mod(e_2, ENTRY) == ENTRY_DOT) {
        if (cd >= (reach + (hw * SQRT_2_))) {
            Hit _e33 = hit;
            const Hit hit_3 = _e33;
            return hit_3;
        }
        if (cap == PATH_CAP_ROUND) {
            hit.sd = ConstructSd((cd - hw), cn_1);
        } else {
            const Sd _e62 = box_distance((abs(w_6.x) - hw), (abs(w_6.y) - hw), float2(((w_6.x < 0.0) ? -1.0 : 1.0), 0.0), float2(0.0, ((w_6.y < 0.0) ? -1.0 : 1.0)));
            hit.sd = _e62;
        }
        hit.c = cd;
        hit.cn = cn_1;
        hit.some = true;
        Hit _e67 = hit;
        const Hit hit_4 = _e67;
        return hit_4;
    }
    const float2 _e70 = stop_pair((at_8 - 1u));
    const float2 _e73 = stop_pair((at_8 + 1u));
    float2 l0_ = (_e13 - _e70);
    float2 l1_ = (_e73 - _e13);
    const float _e76 = path_dot(l0_, l0_);
    if (!(!((_e76 > 0.0)))) {
        const float _e83 = path_dot(l1_, l1_);
        local_76 = !((_e83 > 0.0));
    } else {
        local_76 = true;
    }
    bool _e88 = local_76;
    if (_e88) {
        Hit _e89 = hit;
        const Hit hit_5 = _e89;
        return hit_5;
    }
    const float2 _e93 = path_unit(l0_, float2(1.0, 0.0));
    const float2 _e97 = path_unit(l1_, float2(1.0, 0.0));
    const JoinNormals _e98 = join_normals(_e93, _e97);
    if (!(!(_e98.valid.x))) {
        local_77 = !(_e98.valid.y);
    } else {
        local_77 = true;
    }
    bool _e109 = local_77;
    if (_e109) {
        Hit _e110 = hit;
        const Hit hit_6 = _e110;
        return hit_6;
    }
    const float _e113 = miter_reach(_e98.m, _e98.n1_, limit_1);
    if (_e113 <= 0.0) {
        Hit _e116 = hit;
        const Hit hit_7 = _e116;
        return hit_7;
    }
    const Sd _e127 = convex_distance(p_10, _e13, (_e13 + (_e98.n0_ * hw)), (_e13 + (_e98.m * (_e113 * hw))), (_e13 + (_e98.n1_ * hw)));
    if (!((_e127.d < reach))) {
        Hit _e131 = hit;
        const Hit hit_8 = _e131;
        return hit_8;
    }
    hit.sd = _e127;
    hit.c = -1.0;
    hit.cn = cn_1;
    hit.some = true;
    Hit _e138 = hit;
    const Hit hit_9 = _e138;
    return hit_9;
}

float2 quad_point(float2 a_7, float2 c_4, float2 b_11, float t_2)
{
    float u_2 = (1.0 - t_2);
    float k0_ = (u_2 * u_2);
    float k1_ = ((2.0 * u_2) * t_2);
    float k2_ = (t_2 * t_2);
    return float2((((a_7.x * k0_) + (c_4.x * k1_)) + (b_11.x * k2_)), (((a_7.y * k0_) + (c_4.y * k1_)) + (b_11.y * k2_)));
}

float2 quad_candidate(float2 p_11, float2 a_8, float2 c_5, float2 b_12, float t0_1, float2 best_1)
{
    float t_22 = clamp(t0_1, 0.0, 1.0);
    const float2 _e9 = quad_point(a_8, c_5, b_12, t_22);
    float2 q_8 = (_e9 - p_11);
    const float _e11 = path_dot(q_8, q_8);
    return ((_e11 < best_1.x) ? float2(_e11, t_22) : best_1);
}

float cbrt_signed(float x_8)
{
    float s_2 = 0.0;

    if (x_8 < 0.0) {
        s_2 = -1.0;
    } else {
        if (x_8 > 0.0) {
            s_2 = 1.0;
        }
    }
    float _e9 = s_2;
    return (_e9 * pow(abs(x_8), 0.33333334));
}

float2 quad_deriv(float2 a_9, float2 c_6, float2 b_13, float t_3)
{
    float u_3 = (2.0 * (1.0 - t_3));
    float v_36 = (2.0 * t_3);
    return float2((((c_6.x - a_9.x) * u_3) + ((b_13.x - c_6.x) * v_36)), (((c_6.y - a_9.y) * u_3) + ((b_13.y - c_6.y) * v_36)));
}

float quad_closest(float2 p_12, float2 a_10, float2 c_7, float2 b_14)
{
    float2 best_2 = float2(3.4028235e38, 0.0);
    float tl = 0.0;
    float v_8 = 0.0;
    int i_12 = int(0);

    float2 e_9 = (c_7 - a_10);
    float2 f_12 = float2(((a_10.x - (2.0 * c_7.x)) + b_14.x), ((a_10.y - (2.0 * c_7.y)) + b_14.y));
    float2 d_14 = (a_10 - p_12);
    const float _e21 = path_dot(e_9, e_9);
    const float _e22 = path_dot(f_12, f_12);
    float2 ch = (b_14 - a_10);
    const float _e24 = path_dot(ch, ch);
    float size2_ = max(_e21, _e24);
    float2 _e31 = best_2;
    const float2 _e32 = quad_candidate(p_12, a_10, c_7, b_14, 0.0, _e31);
    best_2 = _e32;
    float2 _e34 = best_2;
    const float2 _e35 = quad_candidate(p_12, a_10, c_7, b_14, 1.0, _e34);
    best_2 = _e35;
    if (_e22 <= (0.0001 * size2_)) {
        const float _e39 = path_dot(ch, ch);
        if (_e39 > 0.0) {
            const float _e45 = path_dot((p_12 - a_10), ch);
            tl = clamp((_e45 / _e39), 0.0, 1.0);
        }
        float _e50 = tl;
        float2 _e51 = best_2;
        const float2 _e52 = quad_candidate(p_12, a_10, c_7, b_14, _e50, _e51);
        best_2 = _e52;
    } else {
        float kk = (1.0 / _e22);
        const float _e55 = path_dot(e_9, f_12);
        float kx = (kk * _e55);
        const float _e59 = path_dot(d_14, f_12);
        float ky = ((kk * ((2.0 * _e21) + _e59)) / 3.0);
        const float _e64 = path_dot(d_14, e_9);
        float kz = (kk * _e64);
        float pp = (ky - (kx * kx));
        float qq = ((kx * (((2.0 * kx) * kx) - (3.0 * ky))) + kz);
        float h_6 = ((qq * qq) + (((4.0 * pp) * pp) * pp));
        if (h_6 >= 0.0) {
            float hs = sqrt(h_6);
            float sq = ((qq >= 0.0) ? hs : -(hs));
            const float _e92 = cbrt_signed((-0.5 * (qq + sq)));
            if (_e92 != 0.0) {
                v_8 = (-(pp) / _e92);
            }
            float _e99 = v_8;
            float2 _e102 = best_2;
            const float2 _e103 = quad_candidate(p_12, a_10, c_7, b_14, ((_e92 + _e99) - kx), _e102);
            best_2 = _e103;
        } else {
            float z = sqrt(-(pp));
            float ang = (acos(clamp((qq / ((pp * z) * 2.0)), -1.0, 1.0)) / 3.0);
            float m_8 = cos(ang);
            float k_19 = (sin(ang) * 1.7320508);
            float2 _e123 = best_2;
            const float2 _e124 = quad_candidate(p_12, a_10, c_7, b_14, (((m_8 + m_8) * z) - kx), _e123);
            best_2 = _e124;
            float2 _e129 = best_2;
            const float2 _e130 = quad_candidate(p_12, a_10, c_7, b_14, (((-(k_19) - m_8) * z) - kx), _e129);
            best_2 = _e130;
            float2 _e134 = best_2;
            const float2 _e135 = quad_candidate(p_12, a_10, c_7, b_14, (((k_19 - m_8) * z) - kx), _e134);
            best_2 = _e135;
        }
    }
    uint2 loop_bound_10 = uint2(4294967295u, 4294967295u);
    bool loop_init_5 = true;
    while(true) {
        if (all(loop_bound_10 == uint2(0u, 0u))) { break; }
        loop_bound_10 -= uint2(loop_bound_10.y == 0u, 1u);
        if (!loop_init_5) {
            int _e171 = i_12;
            i_12 = asint(asuint(_e171) + asuint(int(1)));
        }
        loop_init_5 = false;
        int _e138 = i_12;
        if (_e138 < int(2)) {
        } else {
            break;
        }
        {
            float _e142 = best_2.y;
            const float2 _e143 = quad_point(a_10, c_7, b_14, _e142);
            float2 q_9 = (_e143 - p_12);
            float _e146 = best_2.y;
            const float2 _e147 = quad_deriv(a_10, c_7, b_14, _e146);
            const float _e148 = path_dot(q_9, _e147);
            const float _e149 = path_dot(_e147, _e147);
            const float _e150 = path_dot(q_9, f_12);
            float gp = (_e149 + (2.0 * _e150));
            if (gp > 0.0) {
                float _e157 = best_2.y;
                float tn = clamp((_e157 - (_e148 / gp)), 0.0, 1.0);
                const float2 _e163 = quad_point(a_10, c_7, b_14, tn);
                float2 qn = (_e163 - p_12);
                const float _e165 = path_dot(qn, qn);
                float _e167 = best_2.x;
                if (_e165 <= _e167) {
                    best_2 = float2(_e165, tn);
                }
            }
        }
    }
    float _e174 = best_2.y;
    return _e174;
}

Sd join_cut(float2 p_13, float2 v_9, float2 d0_1, float2 d1_1, float hw_1, uint join, float limit_2)
{
    bool local_78 = (bool)0;

    Sd none = ConstructSd(-1e30, float2(1.0, 0.0));
    if (join == PATH_JOIN_ROUND) {
        const Sd sd_4 = none;
        return sd_4;
    }
    const JoinNormals _e14 = join_normals(d0_1, d1_1);
    if (!(_e14.valid.x)) {
        const Sd sd_5 = none;
        return sd_5;
    }
    float2 w_7 = (p_13 - v_9);
    if (!(_e14.valid.y)) {
        const float _e22 = path_dot(w_7, d0_1);
        const Sd sd_6 = ConstructSd(_e22, d0_1);
        return sd_6;
    }
    if (join == PATH_JOIN_MITER) {
        const float _e30 = miter_reach(_e14.m, _e14.n1_, limit_2);
        local_78 = (_e30 > 0.0);
    } else {
        local_78 = false;
    }
    bool _e34 = local_78;
    if (_e34) {
        const Sd sd_7 = none;
        return sd_7;
    }
    const float _e36 = path_dot(w_7, _e14.m);
    const float _e39 = path_dot(_e14.n0_, _e14.m);
    const Sd sd_8 = ConstructSd((_e36 - (hw_1 * _e39)), _e14.m);
    return sd_8;
}

Hit stroke_segment(uint base_4, float2 p_14, uint e_3, float hw_2, float limit_3, uint cap_1, uint join_1, float reach_1)
{
    Hit hit_1 = (Hit)0;
    float2 c_8 = (float2)0;
    float2 b_15 = (float2)0;
    uint end = (uint)0;
    float2 ta = (float2)0;
    float2 tb = (float2)0;
    float t_4 = 0.0;
    float2 on = (0.0).xx;
    float2 tangent = (0.0).xx;
    float2 cn = (float2)0;
    bool local_79 = (bool)0;
    bool local_80 = (bool)0;
    bool local_81 = (bool)0;
    bool local_82 = (bool)0;
    Sd sd = (Sd)0;
    bool local_83 = (bool)0;
    bool local_84 = (bool)0;
    bool local_85 = (bool)0;
    bool local_86 = (bool)0;
    bool local_87 = (bool)0;
    bool local_88 = (bool)0;

    hit_1.some = false;
    uint at_9 = (base_4 + naga_div(e_3, ENTRY));
    bool quad_2 = ((e_3 & ENTRY_QUAD) != 0u);
    const float2 _e18 = stop_pair(at_9);
    c_8 = _e18;
    const float2 _e22 = stop_pair((at_9 + 1u));
    b_15 = _e22;
    end = (at_9 + 1u);
    if (quad_2) {
        float2 _e27 = b_15;
        c_8 = _e27;
        const float2 _e30 = stop_pair((at_9 + 2u));
        b_15 = _e30;
        end = (at_9 + 2u);
    }
    float2 _e33 = b_15;
    float2 _e35 = c_8;
    float2 lo_10 = min(min(_e18, _e33), _e35);
    float2 _e37 = b_15;
    float2 _e39 = c_8;
    float2 hi_10 = max(max(_e18, _e37), _e39);
    float2 q_10 = max(max((lo_10 - p_14), (p_14 - hi_10)), (0.0).xx);
    float grown_2 = (reach_1 + (hw_2 * ((cap_1 == PATH_CAP_SQUARE) ? SQRT_2_ : 1.0)));
    const float _e54 = path_dot(q_10, q_10);
    if (_e54 >= (grown_2 * grown_2)) {
        Hit _e57 = hit_1;
        const Hit hit_10 = _e57;
        return hit_10;
    }
    float2 _e58 = b_15;
    const float2 _e63 = path_unit((_e58 - _e18), float2(1.0, 0.0));
    ta = _e63;
    tb = _e63;
    if (quad_2) {
        float2 _e74 = c_8;
        const float2 _e76 = path_unit((_e74 - _e18), _e63);
        ta = _e76;
        float2 _e77 = b_15;
        float2 _e78 = c_8;
        const float2 _e80 = path_unit((_e77 - _e78), _e63);
        tb = _e80;
        float2 _e81 = c_8;
        float2 _e82 = b_15;
        const float _e83 = quad_closest(p_14, _e18, _e81, _e82);
        t_4 = _e83;
        float2 _e84 = c_8;
        float2 _e85 = b_15;
        float _e86 = t_4;
        const float2 _e87 = quad_point(_e18, _e84, _e85, _e86);
        on = _e87;
        float2 _e88 = c_8;
        float2 _e89 = b_15;
        float _e90 = t_4;
        const float2 _e91 = quad_deriv(_e18, _e88, _e89, _e90);
        tangent = _e91;
    } else {
        float2 _e92 = b_15;
        const float _e93 = line_closest(p_14, _e18, _e92);
        t_4 = _e93;
        float2 _e94 = b_15;
        float2 d_15 = (_e94 - _e18);
        float _e98 = t_4;
        float _e103 = t_4;
        on = float2((_e18.x + (d_15.x * _e98)), (_e18.y + (d_15.y * _e103)));
        tangent = d_15;
    }
    float2 _e107 = on;
    float2 v_37 = (p_14 - _e107);
    const float _e109 = path_dot(v_37, v_37);
    float cd_1 = sqrt(_e109);
    float2 _e111 = tangent;
    const float2 _e112 = path_unit(_e111, _e63);
    const float2 _e113 = path_perp(_e112);
    cn = _e113;
    if (cd_1 > 0.0) {
        cn = (v_37 / (cd_1).xx);
    }
    bool start_cap = ((e_3 & ENTRY_START_CAP) != 0u);
    bool end_cap = ((e_3 & ENTRY_END_CAP) != 0u);
    if (start_cap) {
        local_79 = (cap_1 != PATH_CAP_ROUND);
    } else {
        local_79 = false;
    }
    bool plane_a = local_79;
    if (end_cap) {
        local_80 = (cap_1 != PATH_CAP_ROUND);
    } else {
        local_80 = false;
    }
    bool plane_b = local_80;
    if (start_cap) {
        local_81 = (cap_1 == PATH_CAP_SQUARE);
    } else {
        local_81 = false;
    }
    bool _e144 = local_81;
    float ext_a = (_e144 ? hw_2 : 0.0);
    if (end_cap) {
        local_82 = (cap_1 == PATH_CAP_SQUARE);
    } else {
        local_82 = false;
    }
    bool _e152 = local_82;
    float ext_b = (_e152 ? hw_2 : 0.0);
    float2 wa = (p_14 - _e18);
    float2 _e156 = b_15;
    float2 wb = (p_14 - _e156);
    float2 _e158 = ta;
    const float _e159 = path_dot(wa, _e158);
    float2 _e160 = ta;
    const float _e161 = path_cross(_e160, wa);
    float2 _e162 = tb;
    const float _e163 = path_dot(wb, _e162);
    float2 _e164 = tb;
    const float _e165 = path_cross(_e164, wb);
    float2 _e167 = cn;
    sd = ConstructSd((cd_1 - hw_2), _e167);
    float _e170 = t_4;
    if (_e170 <= 0.0) {
        local_83 = plane_a;
    } else {
        local_83 = false;
    }
    bool _e176 = local_83;
    if (_e176) {
        float2 _e181 = ta;
        float2 _e183 = ta;
        const float2 _e184 = path_perp(_e183);
        float2 _e185 = ta;
        const float2 _e186 = path_perp(_e185);
        const Sd _e191 = box_distance((-(_e159) - ext_a), (abs(_e161) - hw_2), -(_e181), ((_e161 < 0.0) ? -(_e186) : _e184));
        sd = _e191;
    } else {
        float _e192 = t_4;
        if (_e192 >= 1.0) {
            local_84 = plane_b;
        } else {
            local_84 = false;
        }
        bool _e198 = local_84;
        if (_e198) {
            float2 _e202 = tb;
            float2 _e203 = tb;
            const float2 _e204 = path_perp(_e203);
            float2 _e205 = tb;
            const float2 _e206 = path_perp(_e205);
            const Sd _e211 = box_distance((_e163 - ext_b), (abs(_e165) - hw_2), _e202, ((_e165 < 0.0) ? -(_e206) : _e204));
            sd = _e211;
        }
    }
    if (plane_a) {
        const float _e214 = path_dot(wa, wa);
        local_85 = (_e214 <= ((hw_2 + ext_a) * (hw_2 + ext_a)));
    } else {
        local_85 = false;
    }
    bool _e220 = local_85;
    if (_e220) {
        float _e226 = sd.d;
        local_86 = ((-(_e159) - ext_a) > _e226);
    } else {
        local_86 = false;
    }
    bool _e229 = local_86;
    if (_e229) {
        float2 _e232 = ta;
        sd = ConstructSd((-(_e159) - ext_a), -(_e232));
    }
    if (plane_b) {
        const float _e237 = path_dot(wb, wb);
        local_87 = (_e237 <= ((hw_2 + ext_b) * (hw_2 + ext_b)));
    } else {
        local_87 = false;
    }
    bool _e243 = local_87;
    if (_e243) {
        float _e248 = sd.d;
        local_88 = ((_e163 - ext_b) > _e248);
    } else {
        local_88 = false;
    }
    bool _e251 = local_88;
    if (_e251) {
        float2 _e253 = tb;
        sd = ConstructSd((_e163 - ext_b), _e253);
    }
    if (!(start_cap)) {
        const float2 _e258 = stop_pair((at_9 - 1u));
        float2 d0_2 = (_e18 - _e258);
        const float _e260 = path_dot(d0_2, d0_2);
        if (_e260 > 0.0) {
            const float2 _e263 = path_unit(d0_2, _e63);
            float2 _e264 = ta;
            const Sd _e265 = join_cut(p_14, _e18, _e263, _e264, hw_2, join_1, limit_3);
            float _e268 = sd.d;
            if (_e265.d > _e268) {
                sd = _e265;
            }
        }
    }
    if (!(end_cap)) {
        uint _e271 = end;
        const float2 _e274 = stop_pair((_e271 + 1u));
        float2 _e275 = b_15;
        float2 d1_2 = (_e274 - _e275);
        const float _e277 = path_dot(d1_2, d1_2);
        if (_e277 > 0.0) {
            float2 _e280 = b_15;
            float2 _e281 = tb;
            const float2 _e282 = path_unit(d1_2, _e63);
            const Sd _e283 = join_cut(p_14, _e280, _e281, _e282, hw_2, join_1, limit_3);
            float _e286 = sd.d;
            if (_e283.d > _e286) {
                sd = _e283;
            }
        }
    }
    Sd _e289 = sd;
    hit_1.sd = _e289;
    hit_1.c = cd_1;
    float2 _e292 = cn;
    hit_1.cn = _e292;
    hit_1.some = true;
    Hit _e295 = hit_1;
    const Hit hit_11 = _e295;
    return hit_11;
}

Nearest device_distance(PathFrame f_5, float len, float2 n_4)
{
    float4 j_5 = f_5.j;
    float2 g_5 = float2(((j_5.x * n_4.x) + (j_5.y * n_4.y)), ((j_5.z * n_4.x) + (j_5.w * n_4.y)));
    const float _e19 = path_dot(g_5, g_5);
    float gl = sqrt(_e19);
    if (!((gl > 0.0))) {
        const Nearest _e24 = no_nearest();
        const Nearest nearest_1 = _e24;
        return nearest_1;
    }
    float w_8 = max(clamp(gl, f_5.smin, f_5.smax), 1e-20);
    const Nearest nearest_2 = ConstructNearest((len / w_8), (g_5 / (gl).xx), w_8);
    return nearest_2;
}

Hit ZeroValueHit() {
    return (Hit)0;
}

float stroke_coverage(uint base_5, uint mode, PathFrame f_6, uint start, uint count, uint entries_1)
{
    float best_3 = CULL;
    float2 best_n = float2(1.0, 0.0);
    Nearest line_ = (Nearest)0;
    float line_hw = 0.0;
    uint k_10 = 0u;
    Hit hit_2 = (Hit)0;
    bool local_89 = (bool)0;
    float cov = 0.0;
    bool local_90 = (bool)0;

    const float2 _e8 = stop_pair((base_5 + H_STROKE));
    float hw_3 = _e8.x;
    float limit_4 = _e8.y;
    uint cap_2 = ((mode >> PATH_CAP_SHIFT) & 3u);
    uint join_2 = ((mode >> PATH_JOIN_SHIFT) & 3u);
    float reach_4 = (CULL * f_6.smax);
    const Nearest _e28 = no_nearest();
    line_ = _e28;
    uint2 loop_bound_11 = uint2(4294967295u, 4294967295u);
    bool loop_init_6 = true;
    while(true) {
        if (all(loop_bound_11 == uint2(0u, 0u))) { break; }
        loop_bound_11 -= uint2(loop_bound_11.y == 0u, 1u);
        if (!loop_init_6) {
            uint _e102 = k_10;
            k_10 = (_e102 + 1u);
        }
        loop_init_6 = false;
        uint _e34 = k_10;
        if (_e34 < MAX_TILE_ENTRIES) {
        } else {
            break;
        }
        {
            uint _e37 = k_10;
            if (_e37 >= count) {
                break;
            }
            uint _e39 = k_10;
            const uint _e41 = path_entry(base_5, entries_1, (start + _e39));
            hit_2 = ZeroValueHit();
            if (naga_mod(_e41, ENTRY) >= ENTRY_MITER) {
                const Hit _e49 = stroke_point(base_5, f_6.p, _e41, hw_3, limit_4, cap_2, reach_4);
                hit_2 = _e49;
            } else {
                const Hit _e51 = stroke_segment(base_5, f_6.p, _e41, hw_3, limit_4, cap_2, join_2, reach_4);
                hit_2 = _e51;
            }
            bool _e53 = hit_2.some;
            if (!(_e53)) {
                continue;
            }
            float _e57 = hit_2.sd.d;
            float2 _e61 = hit_2.sd.n;
            const Nearest _e62 = device_distance(f_6, abs(_e57), _e61);
            float _e68 = hit_2.sd.d;
            float d_16 = ((_e68 < 0.0) ? -(_e62.d) : _e62.d);
            float _e72 = best_3;
            if (d_16 < _e72) {
                best_3 = d_16;
                best_n = _e62.n;
            }
            float _e75 = best_3;
            if (_e75 <= -0.75) {
                local_89 = (hw_3 >= (0.5 * f_6.smax));
            } else {
                local_89 = false;
            }
            bool _e85 = local_89;
            if (_e85) {
                break;
            }
            float _e87 = hit_2.c;
            if (_e87 >= 0.0) {
                float _e91 = hit_2.c;
                float2 _e93 = hit_2.cn;
                const Nearest _e94 = device_distance(f_6, _e91, _e93);
                float _e97 = line_.d;
                if (_e94.d < _e97) {
                    line_ = _e94;
                    line_hw = (hw_3 / _e94.w);
                }
            }
        }
    }
    float _e106 = best_3;
    if (_e106 <= -0.75) {
        cov = 1.0;
    } else {
        float _e110 = best_3;
        if (_e110 < CULL) {
            float _e113 = best_3;
            float2 _e114 = best_n;
            const float _e115 = edge_coverage(_e113, _e114);
            cov = _e115;
        }
    }
    float _e117 = line_.d;
    float _e119 = line_hw;
    if (_e117 < (CULL + _e119)) {
        float _e124 = line_hw;
        local_90 = (_e124 < 0.5);
    } else {
        local_90 = false;
    }
    bool _e128 = local_90;
    if (_e128) {
        float _e130 = line_.d;
        float _e131 = line_hw;
        float2 _e134 = line_.n;
        const float _e135 = edge_coverage((_e130 - _e131), _e134);
        float _e137 = line_.d;
        float _e138 = line_hw;
        float2 _e141 = line_.n;
        const float _e142 = edge_coverage((_e137 + _e138), _e141);
        float band = (_e135 - _e142);
        float _e144 = cov;
        return min(_e144, max(band, 0.0));
    }
    float _e148 = cov;
    return _e148;
}

float mono_root(float a_11, float c_9, float b_16, float y)
{
    float t_5 = 0.0;

    float qa = ((a_11 - (2.0 * c_9)) + b_16);
    float qb = (2.0 * (c_9 - a_11));
    float qc = (a_11 - y);
    if (abs(qa) <= (1e-7 * (abs(qb) + abs(qc)))) {
        if (qb != 0.0) {
            t_5 = (-(qc) / qb);
        }
    } else {
        float s_9 = sqrt(max(((qb * qb) - ((4.0 * qa) * qc)), 0.0));
        float q_11 = (-0.5 * (qb + ((qb >= 0.0) ? s_9 : -(s_9))));
        if (q_11 != 0.0) {
            float t1_1 = (q_11 / qa);
            float t2_1 = (qc / q_11);
            float e1_ = max(max(-(t1_1), (t1_1 - 1.0)), 0.0);
            float e2_ = max(max(-(t2_1), (t2_1 - 1.0)), 0.0);
            t_5 = ((e2_ <= e1_) ? t2_1 : t1_1);
        }
    }
    float _e58 = t_5;
    return clamp(_e58, 0.0, 1.0);
}

int2 edge_crossing(float2 p_15, float2 a_12, float2 c_10, float2 b_17, bool quad_1)
{
    int dir = int(0);
    bool local_91 = (bool)0;
    bool local_92 = (bool)0;
    float lo_2 = (float)0;
    float hi_2 = (float)0;
    bool right = false;
    float x_9 = 0.0;

    if (a_12.y <= p_15.y) {
        local_91 = (b_17.y > p_15.y);
    } else {
        local_91 = false;
    }
    bool _e16 = local_91;
    if (_e16) {
        dir = int(1);
    } else {
        if (a_12.y > p_15.y) {
            local_92 = (b_17.y <= p_15.y);
        } else {
            local_92 = false;
        }
        bool _e27 = local_92;
        if (_e27) {
            dir = int(-1);
        } else {
            return int2(int(0), int(0));
        }
    }
    lo_2 = min(a_12.x, b_17.x);
    hi_2 = max(a_12.x, b_17.x);
    if (quad_1) {
        float _e40 = lo_2;
        lo_2 = min(_e40, c_10.x);
        float _e43 = hi_2;
        hi_2 = max(_e43, c_10.x);
    }
    float _e49 = hi_2;
    if (p_15.x >= _e49) {
        right = false;
    } else {
        float _e53 = lo_2;
        if (p_15.x < _e53) {
            right = true;
        } else {
            if (quad_1) {
                const float _e62 = mono_root(a_12.y, c_10.y, b_17.y, p_15.y);
                float u_4 = (1.0 - _e62);
                x_9 = (((a_12.x * (u_4 * u_4)) + (c_10.x * ((2.0 * u_4) * _e62))) + (b_17.x * (_e62 * _e62)));
            } else {
                x_9 = (a_12.x + (((p_15.y - a_12.y) / (b_17.y - a_12.y)) * (b_17.x - a_12.x)));
            }
            float _e91 = x_9;
            right = (_e91 > p_15.x);
        }
    }
    int _e94 = dir;
    bool _e95 = right;
    return int2(_e94, (_e95 ? int(1) : int(0)));
}

int naga_neg(int val) {
    return asint(-asuint(val));
}

int winding(int2 crossing, bool left)
{
    bool local_93 = (bool)0;
    bool local_94 = (bool)0;

    bool right_2 = (crossing.y == int(1));
    if (!(left)) {
        local_93 = right_2;
    } else {
        local_93 = false;
    }
    bool _e9 = local_93;
    if (_e9) {
        return crossing.x;
    }
    if (left) {
        local_94 = !(right_2);
    } else {
        local_94 = false;
    }
    bool _e15 = local_94;
    if (_e15) {
        return naga_neg(crossing.x);
    }
    return int(0);
}

int naga_mod(int lhs, int rhs) {
    int divisor = ((lhs == int(-2147483647 - 1) & rhs == -1) | (rhs == 0)) ? 1 : rhs;
    return lhs - (lhs / divisor) * divisor;
}

PathFrame ConstructPathFrame(float2 arg0, float4 arg1, float arg2, float arg3) {
    PathFrame ret = (PathFrame)0;
    ret.p = arg0;
    ret.j = arg1;
    ret.smin = arg2;
    ret.smax = arg3;
    return ret;
}

float path_coverage(uint base_6, float2 l, float4 j_1)
{
    bool local_95 = (bool)0;
    bool local_96 = (bool)0;
    bool local_97 = (bool)0;
    int w = (int)0;
    Nearest pos_1 = (Nearest)0;
    Nearest neg_1 = (Nearest)0;
    uint k_11 = 0u;
    float2 c_11 = (float2)0;
    float2 b_18 = (float2)0;
    float2 on_1 = (float2)0;
    float2 tangent_1 = (float2)0;
    float2 n_5 = (float2)0;
    bool on_left = (bool)0;
    bool inside = (bool)0;
    Nearest near_2 = (Nearest)0;
    bool local_98 = (bool)0;

    const float2 _e5 = stop_pair((base_6 + H_MATRIX));
    const float2 _e10 = stop_pair(((base_6 + H_MATRIX) + 1u));
    const float2 _e15 = stop_pair(((base_6 + H_MATRIX) + 2u));
    float2 p_39 = float2((((_e5.x * l.x) + (_e10.x * l.y)) + _e15.x), (((_e5.y * l.x) + (_e10.y * l.y)) + _e15.y));
    const float2 _e37 = stop_pair((base_6 + H_ORIGIN));
    const float2 _e40 = stop_pair((base_6 + H_INV_TILE));
    float tx = floor(((p_39.x - _e37.x) * _e40.x));
    float ty = floor(((p_39.y - _e37.y) * _e40.y));
    const float2 _e55 = stop_pair((base_6 + H_GRID));
    if (tx >= 0.0) {
        local_95 = (ty >= 0.0);
    } else {
        local_95 = false;
    }
    bool _e63 = local_95;
    if (_e63) {
        local_96 = (tx < _e55.x);
    } else {
        local_96 = false;
    }
    bool _e69 = local_96;
    if (_e69) {
        local_97 = (ty < _e55.y);
    } else {
        local_97 = false;
    }
    bool _e75 = local_97;
    if (!(_e75)) {
        return 0.0;
    }
    const float2 _e80 = stop_pair((base_6 + H_AT));
    const float2 _e89 = stop_pair(((base_6 + naga_f2u32(_e80.x)) + naga_f2u32(((ty * _e55.x) + tx))));
    uint entries_2 = naga_f2u32(_e80.y);
    uint start_9 = naga_f2u32(_e89.x);
    uint word = naga_f2u32(_e89.y);
    uint count_7 = min(naga_mod(word, TILE_LEFT), MAX_TILE_ENTRIES);
    const float2 _e102 = stop_pair((base_6 + H_MODE));
    uint mode_1 = naga_f2u32(_e102.x);
    if (count_7 == 0u) {
        if ((mode_1 & 3u) == MODE_STROKE) {
            return 0.0;
        }
        int w0_ = asint(asuint(int(naga_div(word, TILE_BACKDROP))) - asuint(BACKDROP_BIAS));
        if ((mode_1 & 3u) == MODE_EVEN_ODD) {
            return ((naga_mod(w0_, int(2)) != int(0)) ? 1.0 : 0.0);
        }
        return ((w0_ != int(0)) ? 1.0 : 0.0);
    }
    float4 jp = float4(((_e5.x * j_1.x) + (_e10.x * j_1.y)), ((_e5.y * j_1.x) + (_e10.y * j_1.y)), ((_e5.x * j_1.z) + (_e10.x * j_1.w)), ((_e5.y * j_1.z) + (_e10.y * j_1.w)));
    const float2 _e162 = jacobian_extents(jp);
    PathFrame f_13 = ConstructPathFrame(p_39, jp, _e162.x, _e162.y);
    if ((mode_1 & 3u) == MODE_STROKE) {
        const float _e170 = stroke_coverage(base_6, mode_1, f_13, start_9, count_7, entries_2);
        return _e170;
    }
    bool left_1 = (naga_mod(naga_div(word, TILE_LEFT), 2u) == 1u);
    w = asint(asuint(int(naga_div(word, TILE_BACKDROP))) - asuint(BACKDROP_BIAS));
    const Nearest _e183 = no_nearest();
    pos_1 = _e183;
    const Nearest _e185 = no_nearest();
    neg_1 = _e185;
    float reach_5 = (CULL * f_13.smax);
    uint2 loop_bound_12 = uint2(4294967295u, 4294967295u);
    bool loop_init_7 = true;
    while(true) {
        if (all(loop_bound_12 == uint2(0u, 0u))) { break; }
        loop_bound_12 -= uint2(loop_bound_12.y == 0u, 1u);
        if (!loop_init_7) {
            uint _e331 = k_11;
            k_11 = (_e331 + 1u);
        }
        loop_init_7 = false;
        uint _e192 = k_11;
        if (_e192 < MAX_TILE_ENTRIES) {
        } else {
            break;
        }
        {
            uint _e195 = k_11;
            if (_e195 >= count_7) {
                break;
            }
            uint _e197 = k_11;
            const uint _e199 = path_entry(base_6, entries_2, (start_9 + _e197));
            uint pt = (base_6 + naga_div(_e199, ENTRY));
            bool quad_3 = ((_e199 & ENTRY_QUAD) != 0u);
            const float2 _e207 = stop_pair(pt);
            c_11 = _e207;
            const float2 _e211 = stop_pair((pt + 1u));
            b_18 = _e211;
            if (quad_3) {
                float2 _e213 = b_18;
                c_11 = _e213;
                const float2 _e216 = stop_pair((pt + 2u));
                b_18 = _e216;
            }
            float2 _e217 = c_11;
            float2 _e218 = b_18;
            const int2 _e219 = edge_crossing(p_39, _e207, _e217, _e218, quad_3);
            int _e220 = w;
            const int _e221 = winding(_e219, left_1);
            w = asint(asuint(_e220) + asuint(_e221));
            if ((_e199 & ENTRY_WINDING) != 0u) {
                continue;
            }
            float2 _e227 = b_18;
            float2 _e229 = c_11;
            float2 lo_11 = min(min(_e207, _e227), _e229);
            float2 _e231 = b_18;
            float2 _e233 = c_11;
            float2 hi_11 = max(max(_e207, _e231), _e233);
            float2 q_12 = max(max((lo_11 - p_39), (p_39 - hi_11)), (0.0).xx);
            const float _e241 = path_dot(q_12, q_12);
            if (_e241 >= (reach_5 * reach_5)) {
                continue;
            }
            on_1 = (0.0).xx;
            tangent_1 = (0.0).xx;
            if (quad_3) {
                float2 _e250 = c_11;
                float2 _e251 = b_18;
                const float _e252 = quad_closest(p_39, _e207, _e250, _e251);
                float2 _e253 = c_11;
                float2 _e254 = b_18;
                const float2 _e255 = quad_point(_e207, _e253, _e254, _e252);
                on_1 = _e255;
                float2 _e256 = c_11;
                float2 _e257 = b_18;
                const float2 _e258 = quad_deriv(_e207, _e256, _e257, _e252);
                tangent_1 = _e258;
            } else {
                float2 _e259 = b_18;
                const float _e260 = line_closest(p_39, _e207, _e259);
                float2 _e261 = b_18;
                float2 d_17 = (_e261 - _e207);
                on_1 = float2((_e207.x + (d_17.x * _e260)), (_e207.y + (d_17.y * _e260)));
                tangent_1 = d_17;
            }
            float2 _e272 = on_1;
            float2 v_38 = (p_39 - _e272);
            const float _e274 = path_dot(v_38, v_38);
            float len_3 = sqrt(_e274);
            n_5 = (0.0).xx;
            if (len_3 > 0.0) {
                n_5 = (v_38 / (len_3).xx);
            } else {
                float2 _e283 = tangent_1;
                float2 _e284 = tangent_1;
                const float _e285 = path_dot(_e283, _e284);
                float tl_1 = max(sqrt(_e285), 1e-30);
                float _e290 = tangent_1.y;
                float _e294 = tangent_1.x;
                n_5 = float2((-(_e290) / tl_1), (_e294 / tl_1));
            }
            float2 _e297 = n_5;
            const Nearest _e298 = device_distance(f_13, len_3, _e297);
            float _e300 = tangent_1.x;
            float _e304 = tangent_1.y;
            on_left = (((_e300 * v_38.y) - (_e304 * v_38.x)) > 0.0);
            if (_e219.x != int(0)) {
                on_left = ((_e219.y == int(1)) == (_e219.x > int(0)));
            }
            bool _e321 = on_left;
            if (_e321) {
                float _e324 = pos_1.d;
                if (_e298.d < _e324) {
                    pos_1 = _e298;
                }
            } else {
                float _e328 = neg_1.d;
                if (_e298.d < _e328) {
                    neg_1 = _e298;
                }
            }
        }
    }
    int _e333 = w;
    inside = (_e333 != int(0));
    if ((mode_1 & 3u) == MODE_EVEN_ODD) {
        int _e341 = w;
        inside = (naga_mod(_e341, int(2)) != int(0));
    }
    const Nearest _e346 = no_nearest();
    near_2 = _e346;
    if (!(((mode_1 & 3u) == MODE_EVEN_ODD))) {
        int _e355 = w;
        local_98 = (_e355 == int(0));
    } else {
        local_98 = true;
    }
    bool _e359 = local_98;
    if (_e359) {
        float _e361 = neg_1.d;
        float _e363 = pos_1.d;
        if (_e361 < _e363) {
            Nearest _e365 = neg_1;
            near_2 = _e365;
        } else {
            Nearest _e366 = pos_1;
            near_2 = _e366;
        }
    } else {
        int _e367 = w;
        if (_e367 == int(1)) {
            Nearest _e370 = pos_1;
            near_2 = _e370;
        } else {
            int _e371 = w;
            if (_e371 == int(-1)) {
                Nearest _e374 = neg_1;
                near_2 = _e374;
            }
        }
    }
    float _e376 = near_2.d;
    if (_e376 >= CULL) {
        bool _e379 = inside;
        return (_e379 ? 1.0 : 0.0);
    }
    float _e384 = near_2.d;
    float _e386 = near_2.d;
    bool _e388 = inside;
    float2 _e391 = near_2.n;
    const float _e392 = edge_coverage((_e388 ? -(_e386) : _e384), _e391);
    return _e392;
}

float clip_path_coverage(uint base_7, uint x_10, float2 c_12)
{
    float4 j_2 = float4(1.0, 0.0, 0.0, 1.0);

    if (x_10 != 0u) {
        const Xform _e11 = xform(x_10);
        j_2 = _e11.im;
        if (_e11.t.w == PROJECTIVE) {
            const PixelFrame _e17 = frame(_e11, c_12);
            j_2 = ((_e17.w > 0.0) ? _e17.j : (0.0).xxxx);
        }
    }
    const float2 _e25 = local(x_10, c_12);
    float4 _e26 = j_2;
    const float _e27 = path_coverage(base_7, _e25, _e26);
    return _e27;
}

float cut_coverage(uint at_1, uint n_6, uint edges, uint x_11, float2 p_16)
{
    float area = 0.0;
    float2 a_13 = (float2)0;
    uint i_13 = 2u;
    float v_10 = 1.0;
    float2 prev = (float2)0;
    uint i_14 = 0u;
    float edge_1 = (float)0;
    bool local_99 = (bool)0;
    bool local_100 = (bool)0;
    bool local_101 = (bool)0;
    bool local_102 = (bool)0;

    if (n_6 < 3u) {
        return 0.0;
    }
    const Xform _e8 = xform(x_11);
    const float2 _e9 = stop_pair(at_1);
    const float2 _e10 = to_device(_e8, _e9);
    const float2 _e15 = stop_pair((at_1 + 1u));
    const float2 _e16 = to_device(_e8, _e15);
    a_13 = _e16;
    uint2 loop_bound_13 = uint2(4294967295u, 4294967295u);
    bool loop_init_8 = true;
    while(true) {
        if (all(loop_bound_13 == uint2(0u, 0u))) { break; }
        loop_bound_13 -= uint2(loop_bound_13.y == 0u, 1u);
        if (!loop_init_8) {
            uint _e46 = i_13;
            i_13 = (_e46 + 1u);
        }
        loop_init_8 = false;
        uint _e20 = i_13;
        if (_e20 < n_6) {
        } else {
            break;
        }
        {
            uint _e22 = i_13;
            const float2 _e24 = stop_pair((at_1 + _e22));
            const float2 _e25 = to_device(_e8, _e24);
            float _e26 = area;
            float _e28 = a_13.x;
            float _e39 = a_13.y;
            area = (_e26 + (((_e28 - _e10.x) * (_e25.y - _e10.y)) - ((_e25.x - _e10.x) * (_e39 - _e10.y))));
            a_13 = _e25;
        }
    }
    float _e48 = area;
    if (_e48 == 0.0) {
        return 0.0;
    }
    float _e52 = area;
    float turn = ((_e52 > 0.0) ? 1.0 : -1.0);
    float2 c_25 = (p_16 + (0.5).xx);
    prev = _e10;
    uint2 loop_bound_14 = uint2(4294967295u, 4294967295u);
    bool loop_init_9 = true;
    while(true) {
        if (all(loop_bound_14 == uint2(0u, 0u))) { break; }
        loop_bound_14 -= uint2(loop_bound_14.y == 0u, 1u);
        if (!loop_init_9) {
            uint _e169 = i_14;
            i_14 = (_e169 + 1u);
        }
        loop_init_9 = false;
        uint _e66 = i_14;
        if (_e66 < n_6) {
        } else {
            break;
        }
        {
            uint _e68 = i_14;
            const float2 _e73 = stop_pair((at_1 + naga_mod((_e68 + 1u), n_6)));
            const float2 _e74 = to_device(_e8, _e73);
            float2 _e75 = prev;
            float2 e_10 = (_e74 - _e75);
            float len_4 = sqrt(((e_10.x * e_10.x) + (e_10.y * e_10.y)));
            if (len_4 > 0.0) {
                float2 m_9 = float2(((-(e_10.y) * turn) / len_4), ((e_10.x * turn) / len_4));
                float _e97 = prev.x;
                float _e103 = prev.y;
                float d_18 = (((c_25.x - _e97) * m_9.x) + ((c_25.y - _e103) * m_9.y));
                uint _e109 = i_14;
                uint mode_2 = ((edges >> (2u * _e109)) & 3u);
                edge_1 = 0.0;
                if (mode_2 == 0u) {
                    if (!((d_18 > 0.0))) {
                        if (d_18 == 0.0) {
                            if (!((m_9.x > 0.0))) {
                                if (m_9.x == 0.0) {
                                    local_102 = (m_9.y > 0.0);
                                } else {
                                    local_102 = false;
                                }
                                bool _e142 = local_102;
                                local_101 = _e142;
                            } else {
                                local_101 = true;
                            }
                            bool _e144 = local_101;
                            local_100 = _e144;
                        } else {
                            local_100 = false;
                        }
                        bool _e146 = local_100;
                        local_99 = _e146;
                    } else {
                        local_99 = true;
                    }
                    bool _e148 = local_99;
                    if (_e148) {
                        edge_1 = 1.0;
                    }
                } else {
                    if (mode_2 == 1u) {
                        if ((d_18 + (0.5 * (abs(m_9.x) + abs(m_9.y)))) > 0.0) {
                            edge_1 = 1.0;
                        }
                    } else {
                        const float _e164 = edge_coverage(-(d_18), m_9);
                        edge_1 = _e164;
                    }
                }
                float _e165 = v_10;
                float _e166 = edge_1;
                v_10 = min(_e165, _e166);
            }
            prev = _e74;
        }
    }
    float _e171 = v_10;
    return _e171;
}

float mean_clamped(float u0_, float u1_)
{
    float lo_12 = min(u0_, u1_);
    float hi_12 = max(u0_, u1_);
    if (hi_12 <= 0.0) {
        return 0.0;
    }
    if (lo_12 >= 1.0) {
        return 1.0;
    }
    float span_1 = (hi_12 - lo_12);
    if (span_1 < 1e-6) {
        return clamp((0.5 * (lo_12 + hi_12)), 0.0, 1.0);
    }
    float t0_3 = clamp((-(lo_12) / span_1), 0.0, 1.0);
    float t1_2 = clamp(((1.0 - lo_12) / span_1), 0.0, 1.0);
    return ((((t1_2 - t0_3) * 0.5) * (max(lo_12, 0.0) + min(hi_12, 1.0))) + (1.0 - t1_2));
}

float edge_area(float2 p0_, float2 p1_, float2 p_17)
{
    float dir_1 = 1.0;
    float2 a_14 = (float2)0;
    float2 b_19 = (float2)0;

    if (p0_.y == p1_.y) {
        return 0.0;
    }
    a_14 = p0_;
    b_19 = p1_;
    if (p0_.y > p1_.y) {
        dir_1 = -1.0;
        a_14 = p1_;
        b_19 = p0_;
    }
    float _e16 = a_14.y;
    float y0_ = max(_e16, p_17.y);
    float _e20 = b_19.y;
    float y1_ = min(_e20, (p_17.y + 1.0));
    if (y1_ <= y0_) {
        return 0.0;
    }
    float2 _e27 = b_19;
    float2 _e28 = a_14;
    float2 d_19 = (_e27 - _e28);
    float _e31 = a_14.x;
    float _e33 = a_14.y;
    float x0_ = (_e31 + (((y0_ - _e33) / d_19.y) * d_19.x));
    float _e41 = a_14.x;
    float _e43 = a_14.y;
    float x1_ = (_e41 + (((y1_ - _e43) / d_19.y) * d_19.x));
    float _e50 = dir_1;
    const float _e61 = mean_clamped(((p_17.x + 1.0) - x0_), ((p_17.x + 1.0) - x1_));
    return ((_e50 * (y1_ - y0_)) * _e61);
}

float naga_mod(float lhs, float rhs) {
    return lhs - rhs * trunc(lhs / rhs);
}

float polygon_coverage(uint at_2, uint n_7, bool even_odd, uint x_12, float2 p_18)
{
    float2 prev_1 = (float2)0;
    float a_15 = 0.0;
    uint i_15 = 0u;

    if (n_7 == 0u) {
        return 0.0;
    }
    const Xform _e8 = xform(x_12);
    const float2 _e12 = stop_pair(((at_2 + n_7) - 1u));
    const float2 _e13 = to_device(_e8, _e12);
    prev_1 = _e13;
    uint2 loop_bound_15 = uint2(4294967295u, 4294967295u);
    bool loop_init_10 = true;
    while(true) {
        if (all(loop_bound_15 == uint2(0u, 0u))) { break; }
        loop_bound_15 -= uint2(loop_bound_15.y == 0u, 1u);
        if (!loop_init_10) {
            uint _e30 = i_15;
            i_15 = (_e30 + 1u);
        }
        loop_init_10 = false;
        uint _e19 = i_15;
        if (_e19 < n_7) {
        } else {
            break;
        }
        {
            uint _e21 = i_15;
            const float2 _e23 = stop_pair((at_2 + _e21));
            const float2 _e24 = to_device(_e8, _e23);
            float _e25 = a_15;
            float2 _e26 = prev_1;
            const float _e27 = edge_area(_e26, _e24, p_18);
            a_15 = (_e25 + _e27);
            prev_1 = _e24;
        }
    }
    if (!(even_odd)) {
        float _e33 = a_15;
        return min(abs(_e33), 1.0);
    }
    float _e37 = a_15;
    float s_10 = naga_mod(abs(_e37), 2.0);
    return ((s_10 > 1.0) ? (2.0 - s_10) : s_10);
}

float3 ellipse_edge(float2 c_13, float2 r_8, float2 p_19)
{
    float2 u_5 = ((p_19 - c_13) / r_8);
    float2 g_6 = (u_5 / r_8);
    float k1_1 = sqrt(((u_5.x * u_5.x) + (u_5.y * u_5.y)));
    float k2_1 = sqrt(((g_6.x * g_6.x) + (g_6.y * g_6.y)));
    if (k2_1 <= 0.0) {
        return float3(-(min(r_8.x, r_8.y)), 1.0, 0.0);
    }
    return float3(((k1_1 * (k1_1 - 1.0)) / k2_1), (g_6 / (k2_1).xx));
}

float shape_coverage(uint kind_3, uint at_3, bool matrix_, uint x_13, float2 p_20)
{
    float4 radii_6 = (0.0).xxxx;
    uint m_2 = (uint)0;
    float2 l_1 = (float2)0;
    float4 s_3 = float4(1.0, 0.0, 0.0, 1.0);
    float3 e_4 = (float3)0;
    bool local_103 = (bool)0;
    float2 g_1 = (float2)0;

    const float2 _e5 = stop_pair(at_3);
    const float2 _e8 = stop_pair((at_3 + 1u));
    float4 rect_15 = float4(_e5, _e8);
    m_2 = (at_3 + 2u);
    if (kind_3 == PART_ROUNDED) {
        const float2 _e20 = stop_pair((at_3 + 2u));
        const float2 _e23 = stop_pair((at_3 + 3u));
        radii_6 = float4(_e20, _e23);
        m_2 = (at_3 + 4u);
        if (!(matrix_)) {
            float4 _e28 = radii_6;
            const float _e29 = coverage_x(rect_15, _e28, x_13, p_20);
            return _e29;
        }
    }
    const Xform _e30 = xform(x_13);
    bool moves = (_e30.t.w == 0.0);
    const float2 _e38 = local(x_13, (p_20 + (0.5).xx));
    l_1 = _e38;
    if (moves) {
        l_1 = ((p_20 - _e30.t.xy) + (0.5).xx);
    }
    if (matrix_) {
        uint _e52 = m_2;
        const float2 _e53 = stop_pair(_e52);
        uint _e54 = m_2;
        const float2 _e57 = stop_pair((_e54 + 1u));
        s_3 = float4(_e53, _e57);
        uint _e59 = m_2;
        const float2 _e62 = stop_pair((_e59 + 2u));
        float _e64 = s_3.x;
        float _e66 = l_1.x;
        float _e69 = s_3.z;
        float _e71 = l_1.y;
        float _e77 = s_3.y;
        float _e79 = l_1.x;
        float _e82 = s_3.w;
        float _e84 = l_1.y;
        l_1 = float2((((_e64 * _e66) + (_e69 * _e71)) + _e62.x), (((_e77 * _e79) + (_e82 * _e84)) + _e62.y));
    }
    if (kind_3 == PART_ROUNDED) {
        float4 _e93 = radii_6;
        float2 _e94 = l_1;
        const float3 _e95 = edge(rect_15, _e93, _e94);
        e_4 = _e95;
    } else {
        float2 _e96 = l_1;
        const float3 _e97 = ellipse_edge(_e5, _e8, _e96);
        e_4 = _e97;
    }
    if (!(matrix_)) {
        local_103 = moves;
    } else {
        local_103 = false;
    }
    bool _e102 = local_103;
    if (_e102) {
        float _e104 = e_4.x;
        float3 _e105 = e_4;
        const float _e107 = edge_coverage(_e104, _e105.yz);
        return _e107;
    }
    float _e109 = s_3.x;
    float _e111 = e_4.y;
    float _e114 = s_3.y;
    float _e116 = e_4.z;
    float _e120 = s_3.z;
    float _e122 = e_4.y;
    float _e125 = s_3.w;
    float _e127 = e_4.z;
    float2 n_14 = float2(((_e109 * _e111) + (_e114 * _e116)), ((_e120 * _e122) + (_e125 * _e127)));
    g_1 = n_14;
    if (!(moves)) {
        g_1 = float2(((_e30.im.x * n_14.x) + (_e30.im.y * n_14.y)), ((_e30.im.z * n_14.x) + (_e30.im.w * n_14.y)));
    }
    float _e153 = e_4.x;
    float2 _e154 = g_1;
    const float _e155 = affine_edge_coverage(_e153, _e154);
    return _e155;
}

float exact_clip(Clip k_12, float2 p_21, bool paths)
{
    uint at_4 = (uint)0;
    float c_14 = 0.0;
    uint i_16 = 0u;
    float v_11 = (float)0;
    uint next = (uint)0;

    at_4 = naga_f2u32(k_12.radii.x);
    uint parts = naga_f2u32(k_12.radii.y);
    uint2 loop_bound_16 = uint2(4294967295u, 4294967295u);
    bool loop_init_11 = true;
    while(true) {
        if (all(loop_bound_16 == uint2(0u, 0u))) { break; }
        loop_bound_16 -= uint2(loop_bound_16.y == 0u, 1u);
        if (!loop_init_11) {
            uint _e139 = i_16;
            i_16 = (_e139 + 1u);
        }
        loop_init_11 = false;
        uint _e14 = i_16;
        if (_e14 < parts) {
        } else {
            break;
        }
        {
            uint _e16 = at_4;
            const Stop _e17 = sprig_stop(_e16);
            uint word_1 = _e17.color;
            uint kind_8 = (word_1 & 3u);
            bool matrix_1 = ((word_1 & PART_MATRIX) != 0u);
            v_11 = 0.0;
            uint _e27 = at_4;
            next = (_e27 + 1u);
            if ((word_1 & PART_PROGRAM) != 0u) {
                if (paths) {
                    uint _e35 = at_4;
                    const float _e42 = clip_path_coverage((_e35 + 1u), k_12.xform, (p_21 + (0.5).xx));
                    v_11 = _e42;
                }
                uint _e43 = at_4;
                next = ((_e43 + 1u) + (word_1 >> 16u));
            } else {
                if (kind_8 == PART_POLYGON) {
                    uint count_8 = (word_1 >> 16u);
                    if ((word_1 & PART_WHOLE) != 0u) {
                        uint _e57 = at_4;
                        uint _e60 = at_4;
                        const Stop _e63 = sprig_stop((_e60 + 1u));
                        const float _e66 = cut_coverage((_e57 + 2u), count_8, _e63.color, k_12.xform, p_21);
                        v_11 = _e66;
                        uint _e67 = at_4;
                        next = ((_e67 + 2u) + count_8);
                    } else {
                        uint _e71 = at_4;
                        const float _e79 = polygon_coverage((_e71 + 1u), count_8, ((word_1 & PART_EVEN_ODD) != 0u), k_12.xform, p_21);
                        v_11 = _e79;
                        uint _e80 = at_4;
                        next = ((_e80 + 1u) + count_8);
                    }
                } else {
                    if (kind_8 != 0u) {
                        uint _e86 = at_4;
                        const float _e90 = shape_coverage(kind_8, (_e86 + 1u), matrix_1, k_12.xform, p_21);
                        v_11 = _e90;
                        uint _e91 = at_4;
                        next = ((_e91 + ((kind_8 == PART_ROUNDED) ? 5u : 3u)) + (matrix_1 ? 3u : 0u));
                    }
                }
            }
            if ((word_1 & PART_INVERTED) != 0u) {
                float _e106 = v_11;
                v_11 = (1.0 - _e106);
            }
            float _e109 = v_11;
            v_11 = (_e109 * _e17.offset);
            uint op = ((word_1 >> 5u) & 3u);
            if (op == 0u) {
                float _e118 = c_14;
                float _e119 = v_11;
                c_14 = max(_e118, _e119);
            } else {
                if (op == 1u) {
                    float _e123 = c_14;
                    float _e124 = v_11;
                    c_14 = (_e123 * (1.0 - _e124));
                } else {
                    if (op == 2u) {
                        float _e130 = c_14;
                        float _e131 = v_11;
                        c_14 = min(_e130, _e131);
                    } else {
                        float _e133 = c_14;
                        float _e134 = v_11;
                        c_14 = abs((_e133 - _e134));
                    }
                }
            }
            uint _e137 = next;
            at_4 = _e137;
        }
    }
    float _e141 = c_14;
    return _e141;
}

int2 naga_f2i32(float2 value) {
    return int2(clamp(value, -2147483600.0, 2147483500.0));
}

float mask_texel(float2 base_8, float2 size, float2 i_17)
{
    bool local_104 = (bool)0;

    if (!(any((i_17 < (0.0).xx)))) {
        local_104 = any((i_17 >= size));
    } else {
        local_104 = true;
    }
    bool _e13 = local_104;
    if (_e13) {
        return 0.0;
    }
    const float _e17 = sprig_atlas(naga_f2i32((base_8 + i_17)));
    return _e17;
}

float clip_mask(Clip k_13, float2 p_23)
{
    float s_11 = max(k_13.radii.z, 1.0);
    const float2 _e10 = local(k_13.xform, (p_23 + (0.5).xx));
    float2 u_6 = (((_e10 - k_13.rect.xy) / (s_11).xx) - (0.5).xx);
    float2 i_30 = floor(u_6);
    float2 f_14 = (u_6 - i_30);
    float2 base_10 = k_13.radii.xy;
    float2 size_8 = (k_13.rect.zw / (s_11).xx);
    const float _e27 = mask_texel(base_10, size_8, i_30);
    const float _e32 = mask_texel(base_10, size_8, (i_30 + float2(1.0, 0.0)));
    float top = lerp(_e27, _e32, f_14.x);
    const float _e39 = mask_texel(base_10, size_8, (i_30 + float2(0.0, 1.0)));
    const float _e43 = mask_texel(base_10, size_8, (i_30 + (1.0).xx));
    float bottom = lerp(_e39, _e43, f_14.x);
    return lerp(top, bottom, f_14.y);
}

float clip_coverage(uint clip_2, float2 p_24, bool paths_1)
{
    float c_15 = 1.0;
    uint i_18 = (uint)0;
    bool local_105 = (bool)0;

    i_18 = clip_2;
    uint2 loop_bound_17 = uint2(4294967295u, 4294967295u);
    while(true) {
        if (all(loop_bound_17 == uint2(0u, 0u))) { break; }
        loop_bound_17 -= uint2(loop_bound_17.y == 0u, 1u);
        uint _e6 = i_18;
        if (_e6 != 0u) {
            float _e11 = c_15;
            local_105 = (_e11 > 0.0);
        } else {
            local_105 = false;
        }
        bool _e15 = local_105;
        if (_e15) {
        } else {
            break;
        }
        {
            uint _e16 = i_18;
            const Clip _e17 = sprig_clip(_e16);
            if ((_e17.flags & FADES) != 0u) {
            } else {
                if (_e17.radii.w < -1.5) {
                    float _e27 = c_15;
                    const float _e28 = exact_clip(_e17, p_24, paths_1);
                    c_15 = (_e27 * _e28);
                } else {
                    if (_e17.radii.w < 0.0) {
                        float _e34 = c_15;
                        const float _e35 = clip_mask(_e17, p_24);
                        c_15 = (_e34 * _e35);
                    } else {
                        float _e37 = c_15;
                        const float _e41 = coverage_x(_e17.rect, _e17.radii, _e17.xform, p_24);
                        c_15 = (_e37 * _e41);
                    }
                }
            }
            i_18 = _e17.parent;
        }
    }
    float _e44 = c_15;
    return _e44;
}

float erf(float x_14)
{
    float t_6 = (float)0;

    float s_12 = sign(x_14);
    float a_25 = abs(x_14);
    t_6 = (1.0 + ((0.278393 + ((0.230389 + (0.078108 * (a_25 * a_25))) * a_25)) * a_25));
    float _e15 = t_6;
    float _e16 = t_6;
    t_6 = (_e15 * _e16);
    float _e18 = t_6;
    float _e19 = t_6;
    return (s_12 - (s_12 / (_e18 * _e19)));
}

float gaussian(float x_15, float sigma_1)
{
    return (exp((-((x_15 * x_15)) / ((2.0 * sigma_1) * sigma_1))) / (2.5066283 * sigma_1));
}

float rounded_box_shadow_x(float x_16, float y_1, float sigma_2, float corner, float2 half_)
{
    float delta = min(((half_.y - corner) - abs(y_1)), 0.0);
    float curved = ((half_.x - corner) + sqrt(max(((corner * corner) - (delta * delta)), 0.0)));
    float k_20 = (0.70710677 / sigma_2);
    const float _e24 = erf(((x_16 - curved) * k_20));
    float lo_13 = (0.5 + (0.5 * _e24));
    const float _e31 = erf(((x_16 + curved) * k_20));
    float hi_13 = (0.5 + (0.5 * _e31));
    return (hi_13 - lo_13);
}

float shadow_value(float4 rect_6, float4 radii_7, float sigma_3, uint x_17, float2 p_25)
{
    float y_2 = (float)0;
    float value = 0.0;
    int i_19 = int(0);

    if (sigma_3 < 0.05) {
        const float _e7 = coverage_x(rect_6, radii_7, x_17, p_25);
        return _e7;
    }
    float corner_4 = min(max(max(radii_7.x, radii_7.y), max(radii_7.z, radii_7.w)), (min(rect_6.z, rect_6.w) * 0.5));
    float2 half_1 = (rect_6.zw * 0.5);
    const float2 _e27 = local(x_17, (p_25 + (0.5).xx));
    float2 q_13 = (_e27 - (rect_6.xy + half_1));
    float low = (q_13.y - half_1.y);
    float high = (q_13.y + half_1.y);
    float start_10 = clamp((-3.0 * sigma_3), low, high);
    float end_2 = clamp((3.0 * sigma_3), low, high);
    float step_1 = ((end_2 - start_10) / 4.0);
    y_2 = (start_10 + (step_1 * 0.5));
    uint2 loop_bound_18 = uint2(4294967295u, 4294967295u);
    bool loop_init_12 = true;
    while(true) {
        if (all(loop_bound_18 == uint2(0u, 0u))) { break; }
        loop_bound_18 -= uint2(loop_bound_18.y == 0u, 1u);
        if (!loop_init_12) {
            int _e71 = i_19;
            i_19 = asint(asuint(_e71) + asuint(int(1)));
        }
        loop_init_12 = false;
        int _e54 = i_19;
        if (_e54 < int(4)) {
        } else {
            break;
        }
        {
            float _e57 = value;
            float _e60 = y_2;
            const float _e62 = rounded_box_shadow_x(q_13.x, (q_13.y - _e60), sigma_3, corner_4, half_1);
            float _e63 = y_2;
            const float _e64 = gaussian(_e63, sigma_3);
            value = (_e57 + ((_e62 * _e64) * step_1));
            float _e68 = y_2;
            y_2 = (_e68 + step_1);
        }
    }
    float _e73 = value;
    return _e73;
}

float4 image_texel(int2 base_9, int2 size_1, uint flags_3, int2 i_20, uint source_1)
{
    int2 wrapped = int2(naga_mod(asint(asuint(naga_mod(i_20.x, size_1.x)) + asuint(size_1.x)), size_1.x), naga_mod(asint(asuint(naga_mod(i_20.y, size_1.y)) + asuint(size_1.y)), size_1.y));
    int2 clamped = clamp(i_20, (int(0)).xx, asint(asuint(size_1) - asuint((int(1)).xx)));
    int x_23 = (((flags_3 & IMAGE_REPEAT_X) != 0u) ? wrapped.x : clamped.x);
    int y_4 = (((flags_3 & IMAGE_REPEAT_Y) != 0u) ? wrapped.y : clamped.y);
    const float4 _e42 = sprig_image(asint(asuint(base_9) + asuint(int2(x_23, y_4))), source_1);
    return _e42;
}

float4 layer_texel(float2 i_21, float2 size_2, float2 corner_1, uint source_3)
{
    bool local_106 = (bool)0;
    bool local_107 = (bool)0;
    bool local_108 = (bool)0;

    if (!((i_21.x < 0.0))) {
        local_106 = (i_21.y < 0.0);
    } else {
        local_106 = true;
    }
    bool _e14 = local_106;
    if (!(_e14)) {
        local_107 = (i_21.x >= size_2.x);
    } else {
        local_107 = true;
    }
    bool _e22 = local_107;
    if (!(_e22)) {
        local_108 = (i_21.y >= size_2.y);
    } else {
        local_108 = true;
    }
    bool _e30 = local_108;
    if (_e30) {
        return (0.0).xxxx;
    }
    const float4 _e35 = sprig_layer(naga_f2i32((i_21 + corner_1)), source_3);
    return _e35;
}

float4 projected_layer(float2 p_28, float2 corner_2, uint record, uint source_4)
{
    const Cold _e4 = sprig_cold(record);
    float w_9 = (((_e4.aux0_.z * p_28.x) + (_e4.aux0_.w * p_28.y)) + asfloat(_e4.aux1_.x));
    if (w_9 <= NEAR_W) {
        return (0.0).xxxx;
    }
    float2 q_14 = float2(((((_e4.radii.x * p_28.x) + (_e4.radii.z * p_28.y)) + _e4.aux0_.x) / w_9), ((((_e4.radii.y * p_28.x) + (_e4.radii.w * p_28.y)) + _e4.aux0_.y) / w_9));
    float2 origin_3 = float2(asfloat(_e4.aux1_.y), asfloat(_e4.aux1_.z));
    float2 size_9 = float2(asfloat(_e4.aux1_.w), asfloat(_e4.tail.x));
    float2 s_13 = ((q_14 - origin_3) - (0.5).xx);
    float2 i_31 = floor(s_13);
    float2 f_15 = (s_13 - i_31);
    const float4 _e69 = layer_texel(i_31, size_9, corner_2, source_4);
    const float4 _e74 = layer_texel((i_31 + float2(1.0, 0.0)), size_9, corner_2, source_4);
    const float4 _e79 = layer_texel((i_31 + float2(0.0, 1.0)), size_9, corner_2, source_4);
    const float4 _e84 = layer_texel((i_31 + float2(1.0, 1.0)), size_9, corner_2, source_4);
    return lerp(lerp(_e69, _e74, f_15.x), lerp(_e79, _e84, f_15.x), f_15.y);
}

float4 color_matrix(Cold m_3, float4 c_16)
{
    float a_26 = clamp(dot(asfloat(m_3.tail), c_16), 0.0, 1.0);
    float3 rgb = float3(dot(m_3.radii, c_16), dot(m_3.aux0_, c_16), dot(asfloat(m_3.aux1_), c_16));
    return float4(clamp(rgb, (0.0).xxx, (a_26).xxx), a_26);
}

float4 tritone(Cold t_7, float4 c_17)
{
    float3 tone = (float3)0;

    if (c_17.w <= 0.0) {
        return (0.0).xxxx;
    }
    float l_4 = clamp((dot(c_17.xyz, float3(0.2126, 0.7152, 0.0722)) / c_17.w), 0.0, 1.0);
    tone = lerp(t_7.radii.xyz, t_7.aux0_.xyz, (2.0 * l_4));
    if (l_4 >= 0.5) {
        tone = lerp(t_7.aux0_.xyz, asfloat(t_7.aux1_).xyz, ((2.0 * l_4) - 1.0));
    }
    float3 _e38 = tone;
    float3 rgb_1 = lerp((_e38 * c_17.w), c_17.xyz, t_7.radii.w);
    return float4(clamp(rgb_1, (0.0).xxx, (c_17.w).xxx), c_17.w);
}

float4 image_color(Varyings v_12, float2 point_)
{
    uint flags_4 = (uint)0;
    float2 c_18 = (float2)0;

    int2 base_11 = int2(uint2((v_12.aux1_.x & 65535u), (v_12.aux1_.x >> 16u)));
    int2 size_10 = int2(uint2((v_12.aux1_.y & 65535u), (v_12.aux1_.y >> 16u)));
    flags_4 = v_12.aux1_.z;
    c_18 = point_;
    float2 tile_size = (float2(size_10) / v_12.aux0_.zw);
    if (v_12.tile_gap.x > 0.0) {
        float period = (tile_size.x + v_12.tile_gap.x);
        float _e39 = c_18.x;
        float _e41 = c_18.x;
        c_18.x = (_e39 - (period * floor((((_e41 - v_12.aux0_.x) + (v_12.tile_gap.x * 0.5)) / period))));
        uint _e54 = flags_4;
        flags_4 = (_e54 & 4294967293u);
    }
    if (v_12.tile_gap.y > 0.0) {
        float period_1 = (tile_size.y + v_12.tile_gap.y);
        float _e66 = c_18.y;
        float _e68 = c_18.y;
        c_18.y = (_e66 - (period_1 * floor((((_e68 - v_12.aux0_.y) + (v_12.tile_gap.y * 0.5)) / period_1))));
        uint _e81 = flags_4;
        flags_4 = (_e81 & 4294967291u);
    }
    float2 _e84 = c_18;
    float2 u_7 = ((_e84 - v_12.aux0_.xy) * v_12.aux0_.zw);
    uint _e91 = flags_4;
    if ((_e91 & IMAGE_NEAREST) != 0u) {
        uint _e96 = flags_4;
        const float4 _e101 = image_texel(base_11, size_10, _e96, naga_f2i32(floor(u_7)), v_12.tail.z);
        return _e101;
    }
    float2 q_15 = (u_7 - (0.5).xx);
    float2 i_32 = floor(q_15);
    float2 f_16 = (q_15 - i_32);
    int2 k_21 = naga_f2i32(i_32);
    uint _e108 = flags_4;
    const float4 _e111 = image_texel(base_11, size_10, _e108, k_21, v_12.tail.z);
    uint _e112 = flags_4;
    const float4 _e119 = image_texel(base_11, size_10, _e112, asint(asuint(k_21) + asuint(int2(int(1), int(0)))), v_12.tail.z);
    float4 top_1 = lerp(_e111, _e119, f_16.x);
    uint _e122 = flags_4;
    const float4 _e129 = image_texel(base_11, size_10, _e122, asint(asuint(k_21) + asuint(int2(int(0), int(1)))), v_12.tail.z);
    uint _e130 = flags_4;
    const float4 _e137 = image_texel(base_11, size_10, _e130, asint(asuint(k_21) + asuint(int2(int(1), int(1)))), v_12.tail.z);
    float4 bottom_1 = lerp(_e129, _e137, f_16.x);
    return lerp(top_1, bottom_1, f_16.y);
}

float4 sample_(uint start_1, uint count_1, float t_8)
{
    uint i_22 = 1u;

    if (count_1 == 0u) {
        return (0.0).xxxx;
    }
    const Stop _e7 = sprig_stop(start_1);
    if (t_8 <= _e7.offset) {
        const float4 _e11 = premul(_e7.color);
        return _e11;
    }
    uint2 loop_bound_19 = uint2(4294967295u, 4294967295u);
    bool loop_init_13 = true;
    while(true) {
        if (all(loop_bound_19 == uint2(0u, 0u))) { break; }
        loop_bound_19 -= uint2(loop_bound_19.y == 0u, 1u);
        if (!loop_init_13) {
            uint _e42 = i_22;
            i_22 = (_e42 + 1u);
        }
        loop_init_13 = false;
        uint _e14 = i_22;
        if (_e14 < count_1) {
        } else {
            break;
        }
        {
            uint _e16 = i_22;
            const Stop _e20 = sprig_stop(((start_1 + _e16) - 1u));
            uint _e21 = i_22;
            const Stop _e23 = sprig_stop((start_1 + _e21));
            if (t_8 <= _e23.offset) {
                float span_2 = (_e23.offset - _e20.offset);
                float f_17 = ((span_2 > 0.0) ? ((t_8 - _e20.offset) / span_2) : 1.0);
                const float4 _e37 = premul(_e20.color);
                const float4 _e39 = premul(_e23.color);
                return lerp(_e37, _e39, f_17);
            }
        }
    }
    const Stop _e47 = sprig_stop(((start_1 + count_1) - 1u));
    const float4 _e49 = premul(_e47.color);
    return _e49;
}

float4 path_paint(Varyings v_13, float2 c_19)
{
    float t_9 = (float)0;
    bool local_109 = (bool)0;

    float4 m_10 = v_13.radii;
    float2 q_16 = float2((((m_10.x * c_19.x) + (m_10.z * c_19.y)) + v_13.aux0_.z), (((m_10.y * c_19.x) + (m_10.w * c_19.y)) + v_13.aux0_.w));
    t_9 = q_16.x;
    if (v_13.aux1_.z != 0u) {
        float2 f_18 = asfloat(v_13.aux1_.xy);
        float2 d_20 = (q_16 - f_18);
        float a_27 = dot(d_20, d_20);
        float b_23 = dot(f_18, d_20);
        float cc = (dot(f_18, f_18) - 1.0);
        float s_14 = ((-(b_23) + sqrt(max(((b_23 * b_23) - (a_27 * cc)), 0.0))) / a_27);
        if (a_27 > 0.0) {
            local_109 = (s_14 > 0.0);
        } else {
            local_109 = false;
        }
        bool _e57 = local_109;
        t_9 = (_e57 ? (1.0 / s_14) : 0.0);
    }
    switch(v_13.aux1_.w) {
        case 1u: {
            float _e62 = t_9;
            float _e63 = t_9;
            float r_14 = (_e62 - (2.0 * floor((_e63 / 2.0))));
            t_9 = ((r_14 > 1.0) ? (2.0 - r_14) : r_14);
            break;
        }
        case 2u: {
            float _e75 = t_9;
            float _e76 = t_9;
            t_9 = (_e75 - floor(_e76));
            break;
        }
        default: {
            break;
        }
    }
    float _e83 = t_9;
    const float4 _e84 = sample_(v_13.tail.y, v_13.tail.w, _e83);
    return _e84;
}

float2 tiled(uint4 aux1_, float param, float2 gap, float2 lc_2)
{
    if ((aux1_.x & TILED) == 0u) {
        return lc_2;
    }
    float2 o_2 = asfloat(aux1_.yz);
    float2 s_15 = float2(asfloat(aux1_.w), param);
    float2 d_21 = (lc_2 - o_2);
    float2 period_2 = (s_15 + gap);
    float2 w_10 = ((o_2 + d_21) - (period_2 * floor(((d_21 + (gap * 0.5)) / period_2))));
    return float2((((aux1_.x & TILE_X) != 0u) ? w_10.x : lc_2.x), (((aux1_.x & TILE_Y) != 0u) ? w_10.y : lc_2.y));
}

float tile_cut(uint4 aux1_1, float param_1, float4 rect_7, uint x_18, float2 p_29)
{
    bool local_110 = (bool)0;
    bool local_111 = (bool)0;
    bool local_112 = (bool)0;
    bool local_113 = (bool)0;
    bool local_114 = (bool)0;
    bool local_115 = (bool)0;
    bool local_116 = (bool)0;

    if ((aux1_1.x & TILED) == 0u) {
        return 1.0;
    }
    float2 o_3 = asfloat(aux1_1.yz);
    float2 e_11 = (o_3 + float2(asfloat(aux1_1.w), param_1));
    float2 lo_14 = rect_7.xy;
    float2 hi_14 = (rect_7.xy + rect_7.zw);
    bool free_x = ((aux1_1.x & TILE_X) == 0u);
    bool free_y = ((aux1_1.x & TILE_Y) == 0u);
    if (free_x) {
        local_110 = (o_3.x > (lo_14.x + 0.001));
    } else {
        local_110 = false;
    }
    bool cut_x0_ = local_110;
    if (free_y) {
        local_111 = (o_3.y > (lo_14.y + 0.001));
    } else {
        local_111 = false;
    }
    bool cut_y0_ = local_111;
    if (free_x) {
        local_112 = (e_11.x < (hi_14.x - 0.001));
    } else {
        local_112 = false;
    }
    bool cut_x1_ = local_112;
    if (free_y) {
        local_113 = (e_11.y < (hi_14.y - 0.001));
    } else {
        local_113 = false;
    }
    bool cut_y1_ = local_113;
    if (!(cut_x0_)) {
        local_114 = cut_y0_;
    } else {
        local_114 = true;
    }
    bool _e71 = local_114;
    if (!(_e71)) {
        local_115 = cut_x1_;
    } else {
        local_115 = true;
    }
    bool _e76 = local_115;
    if (!(_e76)) {
        local_116 = cut_y1_;
    } else {
        local_116 = true;
    }
    bool _e81 = local_116;
    if (!(_e81)) {
        return 1.0;
    }
    float2 a_28 = float2((cut_x0_ ? o_3.x : (lo_14.x - 2.0)), (cut_y0_ ? o_3.y : (lo_14.y - 2.0)));
    float2 b_24 = float2((cut_x1_ ? e_11.x : (hi_14.x + 2.0)), (cut_y1_ ? e_11.y : (hi_14.y + 2.0)));
    const float _e113 = coverage_x(float4(a_28, max((b_24 - a_28), (0.0).xx)), (0.0).xxxx, x_18, p_29);
    return _e113;
}

float gap_integral(float at_5, float size_3, float gap_1)
{
    float period_3 = (size_3 + gap_1);
    float n_15 = floor((at_5 / period_3));
    return ((n_15 * gap_1) + clamp(((at_5 - (n_15 * period_3)) - size_3), 0.0, gap_1));
}

float gap_axis(float origin, float size_4, float gap_2, float lo_3, float hi_3, float p_30, float footprint)
{
    if (gap_2 <= 0.0) {
        return 1.0;
    }
    float a_29 = max((p_30 - (footprint * 0.5)), lo_3);
    float b_25 = min((p_30 + (footprint * 0.5)), hi_3);
    float len_5 = (b_25 - a_29);
    if (len_5 <= 0.0) {
        return 1.0;
    }
    float period_4 = (size_4 + gap_2);
    float d_22 = (a_29 - origin);
    float start_11 = (d_22 - (period_4 * floor((d_22 / period_4))));
    float full = floor((len_5 / period_4));
    float tail_7 = (len_5 - (full * period_4));
    const float _e34 = gap_integral((start_11 + tail_7), size_4, gap_2);
    const float _e36 = gap_integral(start_11, size_4, gap_2);
    float empty = (((full * gap_2) + _e34) - _e36);
    return clamp((1.0 - (empty / len_5)), 0.0, 1.0);
}

float tile_gaps(float2 origin_1, float2 size_5, float2 gap_3, float4 rect_8, uint x_19, float2 lc_3)
{
    bool local_117 = (bool)0;

    if (gap_3.x <= 0.0) {
        local_117 = (gap_3.y <= 0.0);
    } else {
        local_117 = false;
    }
    bool _e15 = local_117;
    if (_e15) {
        return 1.0;
    }
    const float4 _e17 = pixel_axes(x_19);
    float2 footprint_2 = (abs(_e17.xy) + abs(_e17.zw));
    const float _e32 = gap_axis(origin_1.x, size_5.x, gap_3.x, rect_8.x, (rect_8.x + rect_8.z), lc_3.x, footprint_2.x);
    const float _e42 = gap_axis(origin_1.y, size_5.y, gap_3.y, rect_8.y, (rect_8.y + rect_8.w), lc_3.y, footprint_2.y);
    return (_e32 * _e42);
}

TileSamples ConstructTileSamples(float3 arg0, float3 arg1) {
    TileSamples ret = (TileSamples)0;
    ret.points = arg0;
    ret.weights = arg1;
    return ret;
}

TileSamples tile_samples(float origin_2, float size_6, float gap_4, float lo_4, float hi_4, float p_31, float footprint_1, float placed)
{
    if (gap_4 <= 0.0) {
        const TileSamples tilesamples = ConstructTileSamples(float3(placed, 0.0, 0.0), float3(1.0, 0.0, 0.0));
        return tilesamples;
    }
    float a_30 = max((p_31 - (footprint_1 * 0.5)), lo_4);
    float b_26 = min((p_31 + (footprint_1 * 0.5)), hi_4);
    float len_6 = max((b_26 - a_30), 0.0);
    float period_5 = (size_6 + gap_4);
    float d_23 = (a_30 - origin_2);
    float start_12 = (d_23 - (period_5 * floor((d_23 / period_5))));
    float full_1 = floor((len_6 / period_5));
    float end_3 = ((start_12 + len_6) - (full_1 * period_5));
    float first_3 = max((min(end_3, size_6) - start_12), 0.0);
    float second = clamp((end_3 - period_5), 0.0, size_6);
    float3 weights = float3((full_1 * size_6), first_3, second);
    float sum_3 = ((weights.x + weights.y) + weights.z);
    float3 points = ((origin_2).xxx + float3((size_6 * 0.5), (start_12 + (first_3 * 0.5)), (second * 0.5)));
    if (sum_3 <= 0.0) {
        const TileSamples tilesamples_1 = ConstructTileSamples(points, (0.0).xxx);
        return tilesamples_1;
    }
    const TileSamples tilesamples_2 = ConstructTileSamples(points, (weights / (sum_3).xxx));
    return tilesamples_2;
}

float gradient_t(Varyings v_14, uint kind_4, float2 q)
{
    float t_10 = 0.0;

    if (kind_4 == LINEAR) {
        float2 d_24 = (v_14.aux0_.zw - v_14.aux0_.xy);
        float len2_2 = dot(d_24, d_24);
        t_10 = ((len2_2 > 0.0) ? (dot((q - v_14.aux0_.xy), d_24) / len2_2) : 0.0);
    } else {
        if (kind_4 == RADIAL) {
            t_10 = length(((q - v_14.aux0_.xy) / v_14.aux0_.zw));
        } else {
            float a_31 = atan2(((q.x - v_14.aux0_.x) / v_14.aux0_.w), (v_14.aux0_.y - q.y));
            t_10 = ((a_31 - v_14.aux0_.z) / TAU);
            float _e48 = t_10;
            float _e49 = t_10;
            t_10 = (_e48 - floor(_e49));
        }
    }
    float _e52 = t_10;
    return _e52;
}

float wrap(uint start_2, uint count_2, float t_11)
{
    if (count_2 == 0u) {
        return t_11;
    }
    const Stop _e5 = sprig_stop(start_2);
    float first_4 = _e5.offset;
    const Stop _e10 = sprig_stop(((start_2 + count_2) - 1u));
    float span_3 = (_e10.offset - first_4);
    if (span_3 <= 0.0) {
        return t_11;
    }
    float d_25 = (t_11 - first_4);
    return ((first_4 + d_25) - (span_3 * floor((d_25 / span_3))));
}

float wrapped_t(Varyings v_15, uint kind_5, float2 q_1)
{
    const float _e3 = gradient_t(v_15, kind_5, q_1);
    if ((v_15.aux1_.x & REPEATING) != 0u) {
        const float _e14 = wrap(v_15.tail.y, v_15.tail.w, _e3);
        return _e14;
    }
    return _e3;
}

float4 gradient_segment(Stop a_16, Stop b_20, float lo_5, float hi_5)
{
    bool local_118 = (bool)0;

    float left_2 = max(lo_5, a_16.offset);
    float right_3 = min(hi_5, b_20.offset);
    if (!((right_3 <= left_2))) {
        local_118 = (b_20.offset <= a_16.offset);
    } else {
        local_118 = true;
    }
    bool _e16 = local_118;
    if (_e16) {
        return (0.0).xxxx;
    }
    float mid_2 = ((((left_2 - a_16.offset) + (right_3 - a_16.offset)) * 0.5) / (b_20.offset - a_16.offset));
    const float4 _e31 = premul(a_16.color);
    const float4 _e33 = premul(b_20.color);
    return (lerp(_e31, _e33, mid_2) * (right_3 - left_2));
}

float4 repeated_filtered(uint start_3, uint count_3, float t_12, float width)
{
    bool local_119 = (bool)0;
    float4 color = (0.0).xxxx;
    uint i_23 = 1u;
    bool local_120 = (bool)0;
    bool local_121 = (bool)0;
    bool local_122 = (bool)0;
    bool local_123 = (bool)0;
    bool local_124 = (bool)0;

    if (count_3 == 0u) {
        return (0.0).xxxx;
    }
    const Stop _e8 = sprig_stop(start_3);
    float first_5 = _e8.offset;
    const Stop _e13 = sprig_stop(((start_3 + count_3) - 1u));
    float last_1 = _e13.offset;
    float span_4 = (last_1 - first_5);
    if (!((span_4 <= 0.0))) {
        local_119 = (width <= 0.0);
    } else {
        local_119 = true;
    }
    bool _e24 = local_119;
    if (_e24) {
        const float4 _e25 = sample_(start_3, count_3, t_12);
        return _e25;
    }
    float full_2 = floor((width / span_4));
    float rest_1 = max((width - (full_2 * span_4)), 0.0);
    float phase = (((t_12 - (width * 0.5)) - first_5) / span_4);
    float lo_15 = (first_5 + ((phase - floor(phase)) * span_4));
    float hi_15 = (lo_15 + rest_1);
    float end_4 = (first_5 + max((hi_15 - last_1), 0.0));
    uint2 loop_bound_20 = uint2(4294967295u, 4294967295u);
    bool loop_init_14 = true;
    while(true) {
        if (all(loop_bound_20 == uint2(0u, 0u))) { break; }
        loop_bound_20 -= uint2(loop_bound_20.y == 0u, 1u);
        if (!loop_init_14) {
            uint _e122 = i_23;
            i_23 = (_e122 + 1u);
        }
        loop_init_14 = false;
        uint _e51 = i_23;
        if (_e51 < count_3) {
        } else {
            break;
        }
        {
            uint _e53 = i_23;
            const Stop _e57 = sprig_stop(((start_3 + _e53) - 1u));
            uint _e58 = i_23;
            const Stop _e60 = sprig_stop((start_3 + _e58));
            if (full_2 == 0.0) {
                local_120 = (lo_15 >= _e57.offset);
            } else {
                local_120 = false;
            }
            bool _e68 = local_120;
            if (_e68) {
                local_121 = (hi_15 <= _e60.offset);
            } else {
                local_121 = false;
            }
            bool _e74 = local_121;
            if (_e74) {
                local_122 = (_e60.offset > _e57.offset);
            } else {
                local_122 = false;
            }
            bool _e81 = local_122;
            if (_e81) {
                float mid_3 = (((lo_15 - _e57.offset) + (rest_1 * 0.5)) / (_e60.offset - _e57.offset));
                const float4 _e92 = premul(_e57.color);
                const float4 _e94 = premul(_e60.color);
                return lerp(_e92, _e94, mid_3);
            }
            float4 _e96 = color;
            const float4 _e98 = gradient_segment(_e57, _e60, lo_15, min(hi_15, last_1));
            const float4 _e99 = gradient_segment(_e57, _e60, first_5, end_4);
            color = (_e96 + (_e98 + _e99));
            if (full_2 > 0.0) {
                float4 _e104 = color;
                const float4 _e105 = gradient_segment(_e57, _e60, first_5, last_1);
                color = (_e104 + (full_2 * _e105));
            }
            if (full_2 == 0.0) {
                local_123 = (end_4 == first_5);
            } else {
                local_123 = false;
            }
            bool _e114 = local_123;
            if (_e114) {
                local_124 = (_e60.offset >= hi_15);
            } else {
                local_124 = false;
            }
            bool _e120 = local_124;
            if (_e120) {
                break;
            }
        }
    }
    float4 _e124 = color;
    return clamp((_e124 / (width).xxxx), (0.0).xxxx, (1.0).xxxx);
}

float4 strip_color(uint start_4, uint count_4, float t_13)
{
    float k_14 = (float)0;
    float f_7 = 0.0;

    uint h_7 = (start_4 + count_4);
    const Stop _e6 = sprig_stop((h_7 + 1u));
    float scale_1 = asfloat(_e6.color);
    if (scale_1 == 0.0) {
        const float4 _e11 = sample_(start_4, count_4, t_13);
        return _e11;
    }
    const Stop _e14 = sprig_stop((h_7 + 2u));
    float n_16 = _e14.offset;
    float u_8 = ((t_13 - _e6.offset) * scale_1);
    k_14 = (n_16 + 1.0);
    if (u_8 < n_16) {
        float i_33 = max(floor(u_8), -1.0);
        k_14 = (i_33 + 1.0);
        f_7 = ((i_33 >= 0.0) ? (u_8 - i_33) : 0.0);
    }
    float _e38 = k_14;
    uint at_10 = ((h_7 + 3u) + (2u * naga_f2u32(_e38)));
    const Stop _e42 = sprig_stop(at_10);
    const Stop _e45 = sprig_stop((at_10 + 1u));
    const Stop _e48 = sprig_stop((at_10 + 2u));
    const Stop _e51 = sprig_stop((at_10 + 3u));
    if (_e42.offset != 0.0) {
        const float4 _e55 = sample_(start_4, count_4, t_13);
        return _e55;
    }
    uint _e56 = _e42.color;
    uint _e58 = _e45.color;
    float4 ca = float4((float2(_e56 & 0xFFFF, _e56 >> 16) / 65535.0), (float2(_e58 & 0xFFFF, _e58 >> 16) / 65535.0));
    uint _e61 = _e48.color;
    uint _e63 = _e51.color;
    float4 cb_1 = float4((float2(_e61 & 0xFFFF, _e61 >> 16) / 65535.0), (float2(_e63 & 0xFFFF, _e63 >> 16) / 65535.0));
    float _e66 = f_7;
    return lerp(ca, cb_1, _e66);
}

float4 ramp(uint start_5, uint count_5, bool has, float t_14)
{
    bool local_125 = (bool)0;

    if (!(has)) {
        const float4 _e5 = sample_(start_5, count_5, t_14);
        return _e5;
    }
    const Stop _e7 = sprig_stop((start_5 + count_5));
    if (!((t_14 < _e7.offset))) {
        local_125 = (t_14 > asfloat(_e7.color));
    } else {
        local_125 = true;
    }
    bool _e17 = local_125;
    if (_e17) {
        return (0.0).xxxx;
    }
    const float4 _e20 = strip_color(start_5, count_5, t_14);
    return _e20;
}

float4 gradient_color(Varyings v_16, uint kind_6, float2 q_2, float width_1)
{
    bool local_126 = (bool)0;

    if (kind_6 == LINEAR) {
        local_126 = (width_1 > 0.0);
    } else {
        local_126 = false;
    }
    bool _e11 = local_126;
    if (_e11) {
        const float _e16 = gradient_t(v_16, kind_6, q_2);
        const float4 _e17 = repeated_filtered(v_16.tail.y, v_16.tail.w, _e16, width_1);
        return _e17;
    }
    const float _e28 = wrapped_t(v_16, kind_6, q_2);
    const float4 _e29 = ramp(v_16.tail.y, v_16.tail.w, ((v_16.aux1_.x & GRADIENT_RAMP) != 0u), _e28);
    return _e29;
}

float pick3_(float3 v_17, uint i_24)
{
    return ((i_24 == 2u) ? v_17.z : ((i_24 == 1u) ? v_17.y : v_17.x));
}

float3 put3_(float3 v_18, uint i_25, float x_20)
{
    return float3(((i_25 == 0u) ? x_20 : v_18.x), ((i_25 == 1u) ? x_20 : v_18.y), ((i_25 == 2u) ? x_20 : v_18.z));
}

float4 sample_at(uint start_6, uint count_6, float t_15, uint at_6)
{
    const Stop _e4 = sprig_stop(start_6);
    if (t_15 <= _e4.offset) {
        const float4 _e8 = premul(_e4.color);
        return _e8;
    }
    if (at_6 >= count_6) {
        const Stop _e13 = sprig_stop(((start_6 + count_6) - 1u));
        const float4 _e15 = premul(_e13.color);
        return _e15;
    }
    const Stop _e19 = sprig_stop(((start_6 + at_6) - 1u));
    const Stop _e21 = sprig_stop((start_6 + at_6));
    float span_5 = (_e21.offset - _e19.offset);
    float f_19 = ((span_5 > 0.0) ? ((t_15 - _e19.offset) / span_5) : 1.0);
    const float4 _e33 = premul(_e19.color);
    const float4 _e35 = premul(_e21.color);
    return lerp(_e33, _e35, f_19);
}

float4 gradient_filtered(Varyings v_19, uint kind_7, float param_2, uint x_21, float2 lc_4)
{
    bool local_127 = (bool)0;
    float width_2 = 0.0;
    bool local_128 = (bool)0;
    float3 t0_2 = (0.0).xxx;
    float3 t1_ = (0.0).xxx;
    float3 t2_ = (0.0).xxx;
    uint n_8 = 0u;
    float3 at0_ = (1.0).xxx;
    float3 at1_ = (1.0).xxx;
    float3 at2_ = (1.0).xxx;
    uint k_15 = 1u;
    float4 color_1 = (0.0).xxxx;
    uint n_9 = 0u;

    const float2 _e7 = tiled(v_19.aux1_, param_2, v_19.tile_gap, lc_4);
    if (v_19.tile_gap.x <= 0.0) {
        local_127 = (v_19.tile_gap.y <= 0.0);
    } else {
        local_127 = false;
    }
    bool _e19 = local_127;
    if (_e19) {
        if (kind_7 == LINEAR) {
            local_128 = ((v_19.aux1_.x & REPEATING) != 0u);
        } else {
            local_128 = false;
        }
        bool _e33 = local_128;
        if (_e33) {
            float2 d_26 = (v_19.aux0_.zw - v_19.aux0_.xy);
            float len2_3 = dot(d_26, d_26);
            const float4 _e40 = pixel_axes(x_21);
            if (len2_3 > 0.0) {
                width_2 = ((abs(dot(d_26, _e40.xy)) + abs(dot(d_26, _e40.zw))) / len2_3);
            }
        }
        float _e51 = width_2;
        const float4 _e52 = gradient_color(v_19, kind_7, _e7, _e51);
        return _e52;
    }
    const float4 _e53 = pixel_axes(x_21);
    float2 footprint_3 = (abs(_e53.xy) + abs(_e53.zw));
    float2 origin_4 = asfloat(v_19.aux1_.yz);
    float2 size_11 = float2(asfloat(v_19.aux1_.w), param_2);
    const TileSamples _e80 = tile_samples(origin_4.x, size_11.x, v_19.tile_gap.x, v_19.rect.x, (v_19.rect.x + v_19.rect.z), lc_4.x, footprint_3.x, _e7.x);
    const TileSamples _e95 = tile_samples(origin_4.y, size_11.y, v_19.tile_gap.y, v_19.rect.y, (v_19.rect.y + v_19.rect.w), lc_4.y, footprint_3.y, _e7.y);
    if (v_19.tail.w == 0u) {
        return (0.0).xxxx;
    }
    uint2 loop_bound_21 = uint2(4294967295u, 4294967295u);
    bool loop_init_15 = true;
    while(true) {
        if (all(loop_bound_21 == uint2(0u, 0u))) { break; }
        loop_bound_21 -= uint2(loop_bound_21.y == 0u, 1u);
        if (!loop_init_15) {
            uint _e140 = n_8;
            n_8 = (_e140 + 1u);
        }
        loop_init_15 = false;
        uint _e113 = n_8;
        if (_e113 < 9u) {
        } else {
            break;
        }
        {
            uint _e116 = n_8;
            uint i_34 = naga_div(_e116, 3u);
            uint _e119 = n_8;
            uint j_6 = (_e119 - (i_34 * 3u));
            const float _e124 = pick3_(_e80.points, i_34);
            const float _e126 = pick3_(_e95.points, j_6);
            const float _e128 = wrapped_t(v_19, kind_7, float2(_e124, _e126));
            if (i_34 == 0u) {
                float3 _e131 = t0_2;
                const float3 _e132 = put3_(_e131, j_6, _e128);
                t0_2 = _e132;
            } else {
                if (i_34 == 1u) {
                    float3 _e135 = t1_;
                    const float3 _e136 = put3_(_e135, j_6, _e128);
                    t1_ = _e136;
                } else {
                    float3 _e137 = t2_;
                    const float3 _e138 = put3_(_e137, j_6, _e128);
                    t2_ = _e138;
                }
            }
        }
    }
    uint2 loop_bound_22 = uint2(4294967295u, 4294967295u);
    bool loop_init_16 = true;
    while(true) {
        if (all(loop_bound_22 == uint2(0u, 0u))) { break; }
        loop_bound_22 -= uint2(loop_bound_22.y == 0u, 1u);
        if (!loop_init_16) {
            uint _e189 = k_15;
            k_15 = (_e189 + 1u);
        }
        loop_init_16 = false;
        uint _e153 = k_15;
        if (_e153 < v_19.tail.w) {
        } else {
            break;
        }
        {
            uint _e159 = k_15;
            const Stop _e161 = sprig_stop((v_19.tail.y + _e159));
            float3 o_4 = (_e161.offset).xxx;
            float3 _e164 = at0_;
            float3 _e165 = t0_2;
            at0_ = (_e164 + ((1.0).xxx - float3((_e165 <= o_4))));
            float3 _e172 = at1_;
            float3 _e173 = t1_;
            at1_ = (_e172 + ((1.0).xxx - float3((_e173 <= o_4))));
            float3 _e180 = at2_;
            float3 _e181 = t2_;
            at2_ = (_e180 + ((1.0).xxx - float3((_e181 <= o_4))));
        }
    }
    uint2 loop_bound_23 = uint2(4294967295u, 4294967295u);
    bool loop_init_17 = true;
    while(true) {
        if (all(loop_bound_23 == uint2(0u, 0u))) { break; }
        loop_bound_23 -= uint2(loop_bound_23.y == 0u, 1u);
        if (!loop_init_17) {
            uint _e243 = n_9;
            n_9 = (_e243 + 1u);
        }
        loop_init_17 = false;
        uint _e196 = n_9;
        if (_e196 < 9u) {
        } else {
            break;
        }
        {
            uint _e199 = n_9;
            uint i_35 = naga_div(_e199, 3u);
            uint _e202 = n_9;
            uint j_7 = (_e202 - (i_35 * 3u));
            const float _e207 = pick3_(_e80.weights, i_35);
            const float _e209 = pick3_(_e95.weights, j_7);
            float weight = (_e207 * _e209);
            if (weight > 0.0) {
                float3 _e213 = t0_2;
                float3 _e214 = t1_;
                float3 _e218 = t2_;
                const float _e222 = pick3_(((i_35 == 2u) ? _e218 : ((i_35 == 1u) ? _e214 : _e213)), j_7);
                float3 _e223 = at0_;
                float3 _e224 = at1_;
                float3 _e228 = at2_;
                const float _e232 = pick3_(((i_35 == 2u) ? _e228 : ((i_35 == 1u) ? _e224 : _e223)), j_7);
                float4 _e233 = color_1;
                const float4 _e239 = sample_at(v_19.tail.y, v_19.tail.w, _e222, naga_f2u32(_e232));
                color_1 = (_e233 + (_e239 * weight));
            }
        }
    }
    float4 _e245 = color_1;
    return _e245;
}

float dot_coverage(float along, float across, float w_1, float len_1, float scale)
{
    float center_ = (float)0;

    float r_15 = (0.5 * w_1);
    float steps = max(floor((((len_1 - w_1) / (2.0 * w_1)) + 0.5)), 0.0);
    center_ = (0.5 * len_1);
    if (steps > 0.0) {
        float step_2 = ((len_1 - w_1) / steps);
        center_ = (r_15 + (clamp(floor((((along - r_15) / step_2) + 0.5)), 0.0, steps) * step_2));
    }
    float _e32 = center_;
    float dx_1 = (along - _e32);
    float dy_1 = (across - r_15);
    return clamp((((r_15 - sqrt(((dx_1 * dx_1) + (dy_1 * dy_1)))) * scale) + 0.5), 0.0, 1.0);
}

float4 blur_texel(Varyings v_20, float2 q_3)
{
    bool local_129 = (bool)0;
    bool local_130 = (bool)0;
    bool local_131 = (bool)0;

    if (q_3.x >= 0.0) {
        local_129 = (q_3.y >= 0.0);
    } else {
        local_129 = false;
    }
    bool _e11 = local_129;
    if (_e11) {
        local_130 = (q_3.x < v_20.aux0_.z);
    } else {
        local_130 = false;
    }
    bool _e19 = local_130;
    if (_e19) {
        local_131 = (q_3.y < v_20.aux0_.w);
    } else {
        local_131 = false;
    }
    bool _e27 = local_131;
    if (_e27) {
        const float4 _e34 = sprig_layer(naga_f2i32((q_3 + v_20.radii.xy)), v_20.tail.z);
        return _e34;
    }
    return (0.0).xxxx;
}

float4 grown_texel(Varyings v_21, float2 p_32, float f_8)
{
    float2 u_9 = (((p_32 + (0.5).xx) / (f_8).xx) - (0.5).xx);
    float2 k_22 = floor(u_9);
    float2 t_23 = (u_9 - k_22);
    float2 q_17 = (k_22 - v_21.aux0_.xy);
    const float4 _e16 = blur_texel(v_21, q_17);
    const float4 _e21 = blur_texel(v_21, (q_17 + float2(1.0, 0.0)));
    float4 top_2 = lerp(_e16, _e21, t_23.x);
    const float4 _e28 = blur_texel(v_21, (q_17 + float2(0.0, 1.0)));
    const float4 _e33 = blur_texel(v_21, (q_17 + float2(1.0, 1.0)));
    float4 bottom_2 = lerp(_e28, _e33, t_23.x);
    return lerp(top_2, bottom_2, t_23.y);
}

int naga_f2i32(float value) {
    return int(clamp(value, -2147483600.0, 2147483500.0));
}

float4 blur_resample(Varyings v_22, float2 p_33, float f_9)
{
    float4 sum_1 = (0.0).xxxx;
    int i_26 = int(0);

    if ((v_22.tail.w & BLUR_SHRINK) != 0u) {
        int n_17 = asint(asuint(int(2)) * asuint(naga_f2i32(f_9)));
        float2 step_3 = (((v_22.tail.w & BLUR_DOWN) != 0u) ? float2(0.0, 1.0) : float2(1.0, 0.0));
        float2 first_6 = (lerp(p_33, (((p_33 + (0.5).xx) * f_9) - (f_9).xx), step_3) - v_22.aux0_.xy);
        uint2 loop_bound_24 = uint2(4294967295u, 4294967295u);
        bool loop_init_18 = true;
        while(true) {
            if (all(loop_bound_24 == uint2(0u, 0u))) { break; }
            loop_bound_24 -= uint2(loop_bound_24.y == 0u, 1u);
            if (!loop_init_18) {
                int _e58 = i_26;
                i_26 = asint(asuint(_e58) + asuint(int(1)));
            }
            loop_init_18 = false;
            int _e40 = i_26;
            if (_e40 < n_17) {
            } else {
                break;
            }
            {
                float4 _e42 = sum_1;
                int _e43 = i_26;
                int _e50 = i_26;
                const float4 _e54 = blur_texel(v_22, (first_6 + (step_3 * float(_e50))));
                sum_1 = (_e42 + ((f_9 - abs(((float(_e43) + 0.5) - f_9))) * _e54));
            }
        }
        float4 _e60 = sum_1;
        return (_e60 / ((f_9 * f_9)).xxxx);
    }
    const float4 _e64 = grown_texel(v_22, p_33, f_9);
    return _e64;
}

float4 grown_layer(Varyings v_23, float2 p_34)
{
    const float4 _e12 = grown_texel(v_23, ((p_34 - v_23.rect.xy) + asfloat(v_23.aux1_.yz)), float(v_23.aux1_.x));
    return _e12;
}

bool sprig_filtered(Varyings v_24)
{
    bool local_132 = (bool)0;
    bool local_133 = (bool)0;

    if (!((v_24.head.y == BLUR))) {
        if (v_24.head.y == LAYER) {
            local_133 = ((v_24.tail.w & LAYER_GROW) != 0u);
        } else {
            local_133 = false;
        }
        bool _e21 = local_133;
        local_132 = _e21;
    } else {
        local_132 = true;
    }
    bool _e23 = local_132;
    return _e23;
}

float4 gaussian_pass(Varyings v_25, float2 p_35, float sigma_4)
{
    float4 sum_2 = (0.0).xxxx;
    float total = 0.0;
    int i_27 = (int)0;

    int reach_6 = min(naga_f2i32(ceil((3.0 * sigma_4))), MAX_BLUR_REACH);
    float2 step_4 = (((v_25.tail.w & BLUR_DOWN) != 0u) ? float2(0.0, 1.0) : float2(1.0, 0.0));
    i_27 = naga_neg(reach_6);
    uint2 loop_bound_25 = uint2(4294967295u, 4294967295u);
    bool loop_init_19 = true;
    while(true) {
        if (all(loop_bound_25 == uint2(0u, 0u))) { break; }
        loop_bound_25 -= uint2(loop_bound_25.y == 0u, 1u);
        if (!loop_init_19) {
            int _e54 = i_27;
            i_27 = asint(asuint(_e54) + asuint(int(1)));
        }
        loop_init_19 = false;
        int _e29 = i_27;
        if (_e29 <= reach_6) {
        } else {
            break;
        }
        {
            int _e31 = i_27;
            float x_24 = float(_e31);
            float w_11 = exp((-((x_24 * x_24)) / max(((2.0 * sigma_4) * sigma_4), 1e-12)));
            float _e42 = total;
            total = (_e42 + w_11);
            float4 _e44 = sum_2;
            const float4 _e50 = blur_texel(v_25, ((p_35 + (step_4 * x_24)) - v_25.aux0_.xy));
            sum_2 = (_e44 + (w_11 * _e50));
        }
    }
    float4 _e56 = sum_2;
    float _e57 = total;
    return (_e56 / (_e57).xxxx);
}

float4 filter_shade(Varyings v_26, bool paths_2)
{
    float4 src = (0.0).xxxx;
    float cov_1 = 1.0;

    const Globals _e5 = sprig_globals();
    float2 p_40 = (floor(v_26.position.xy) + _e5.origin);
    pixel_center = (p_40 + (0.5).xx);
    float param_3 = asfloat(v_26.tail.x);
    if (v_26.head.y == BLUR) {
        if ((v_26.tail.w & 6u) != 0u) {
            const float4 _e30 = blur_resample(v_26, p_40, param_3);
            src = _e30;
        } else {
            const float4 _e31 = gaussian_pass(v_26, p_40, param_3);
            src = _e31;
        }
    } else {
        cov_1 = param_3;
        const float4 _e32 = grown_layer(v_26, p_40);
        src = _e32;
        if ((v_26.tail.w & LAYER_TINT) != 0u) {
            const float4 _e41 = premul(v_26.head.x);
            float _e43 = src.w;
            src = (_e41 * _e43);
        } else {
            if ((v_26.tail.w & LAYER_MATRIX) != 0u) {
                const Cold _e53 = sprig_cold(v_26.tail.y);
                float4 _e54 = src;
                const float4 _e55 = color_matrix(_e53, _e54);
                src = _e55;
            }
        }
        if ((v_26.tail.w & LAYER_TRITONE) != 0u) {
            const Cold _e74 = sprig_cold((v_26.tail.y + (((v_26.tail.w & LAYER_MATRIX) != 0u) ? 1u : 0u)));
            float4 _e75 = src;
            const float4 _e76 = tritone(_e74, _e75);
            src = _e76;
        }
    }
    float4 _e77 = src;
    float _e78 = cov_1;
    const float _e83 = clip_coverage(v_26.head.z, p_40, paths_2);
    return (_e77 * ((max(_e78, 0.0) * _e83) * v_26.alpha));
}

float4 sprig_filter_fragment(Varyings v_27)
{
    const float4 _e2 = filter_shade(v_27, false);
    return _e2;
}

float4 sprig_path_fragment(Varyings v_28)
{
    bool local_134 = (bool)0;
    float4 src_1 = (float4)0;

    const Globals _e4 = sprig_globals();
    float2 p_41 = (floor(v_28.position.xy) + _e4.origin);
    float2 center_1 = (p_41 + (0.5).xx);
    pixel_center = center_1;
    uint x_25 = v_28.head.w;
    if (x_25 != 0u) {
        const Xform _e15 = xform(x_25);
        if (_e15.t.z <= 0.0) {
            return (0.0).xxxx;
        }
        if (_e15.t.w == PROJECTIVE) {
            const Clip _e28 = sprig_clip(v_28.head.z);
            float4 cb_2 = _e28.bounds;
            if (!(any(((p_41 + (1.0).xx) <= cb_2.xy)))) {
                local_134 = any((p_41 >= cb_2.zw));
            } else {
                local_134 = true;
            }
            bool _e43 = local_134;
            if (_e43) {
                return (0.0).xxxx;
            }
            if ((((_e15.im.x * center_1.x) + (_e15.im.y * center_1.y)) + _e15.im.z) <= 0.0) {
                return (0.0).xxxx;
            }
        }
    }
    const float2 _e62 = local(x_25, center_1);
    const float4 _e66 = pixel_axes(x_25);
    const float _e67 = path_coverage(naga_f2u32(v_28.aux0_.x), _e62, _e66);
    const float _e73 = clip_coverage(v_28.head.z, p_41, true);
    float cov_4 = (max(_e67, 0.0) * _e73);
    const float4 _e77 = premul(v_28.head.x);
    src_1 = _e77;
    if (v_28.tail.w != 0u) {
        const float4 _e83 = path_paint(v_28, _e62);
        src_1 = _e83;
    }
    float4 _e84 = src_1;
    return ((_e84 * cov_4) * v_28.alpha);
}

float4 shade(Varyings v_29, bool paths_3)
{
    bool local_135 = (bool)0;
    float4 src_2 = (0.0).xxxx;
    float cov_2 = 0.0;
    bool local_136 = (bool)0;
    bool local_137 = (bool)0;
    bool local_138 = (bool)0;
    bool local_139 = (bool)0;
    float t_16 = 0.0;
    bool local_140 = (bool)0;
    uint side_1 = 0u;
    uint i_28 = 1u;
    bool local_141 = (bool)0;
    bool local_142 = (bool)0;
    bool local_143 = (bool)0;
    float along_1 = (float)0;
    float across_1 = (float)0;
    float len_2 = (float)0;
    float m_4 = 0.0;
    bool local_144 = (bool)0;
    bool local_145 = (bool)0;
    bool local_146 = (bool)0;

    const Globals _e5 = sprig_globals();
    float2 p_42 = (floor(v_29.position.xy) + _e5.origin);
    float2 center_2 = (p_42 + (0.5).xx);
    pixel_center = center_2;
    uint color_2 = v_29.head.x;
    uint kind_9 = v_29.head.y;
    float param_4 = asfloat(v_29.tail.x);
    uint x_26 = v_29.head.w;
    if (x_26 != 0u) {
        const Xform _e23 = xform(x_26);
        if (_e23.t.z <= 0.0) {
            return (0.0).xxxx;
        }
        if (_e23.t.w == PROJECTIVE) {
            const Clip _e36 = sprig_clip(v_29.head.z);
            float4 cb_3 = _e36.bounds;
            if (!(any(((p_42 + (1.0).xx) <= cb_3.xy)))) {
                local_135 = any((p_42 >= cb_3.zw));
            } else {
                local_135 = true;
            }
            bool _e51 = local_135;
            if (_e51) {
                return (0.0).xxxx;
            }
            if ((((_e23.im.x * center_2.x) + (_e23.im.y * center_2.y)) + _e23.im.z) <= 0.0) {
                return (0.0).xxxx;
            }
        }
    }
    const float2 _e70 = local(x_26, center_2);
    switch(kind_9) {
        case 0u: {
            const float _e80 = fill_coverage(v_29.rect, v_29.radii, v_29.aux1_.x, x_26, p_42, _e70);
            cov_2 = _e80;
            const float4 _e81 = premul(color_2);
            src_2 = _e81;
            break;
        }
        case 1u:
        case 2u:
        case 10u: {
            if ((v_29.aux1_.x & GRADIENT_RAMP) != 0u) {
                local_136 = (v_29.tile_gap.x <= 0.0);
            } else {
                local_136 = false;
            }
            bool _e95 = local_136;
            if (_e95) {
                local_137 = (v_29.tile_gap.y <= 0.0);
            } else {
                local_137 = false;
            }
            bool _e103 = local_137;
            if (_e103) {
                if (kind_9 == LINEAR) {
                    local_139 = ((v_29.aux1_.x & REPEATING) != 0u);
                } else {
                    local_139 = false;
                }
                bool _e117 = local_139;
                local_138 = !(_e117);
            } else {
                local_138 = false;
            }
            bool once = local_138;
            if (once) {
                const float2 _e125 = tiled(v_29.aux1_, param_4, v_29.tile_gap, _e70);
                const float _e126 = wrapped_t(v_29, kind_9, _e125);
                t_16 = _e126;
                const Stop _e132 = sprig_stop((v_29.tail.y + v_29.tail.w));
                float _e133 = t_16;
                if (!((_e133 < _e132.offset))) {
                    float _e139 = t_16;
                    local_140 = (_e139 > asfloat(_e132.color));
                } else {
                    local_140 = true;
                }
                bool _e144 = local_140;
                if (_e144) {
                    return (0.0).xxxx;
                }
            }
            const float _e151 = fill_coverage(v_29.rect, v_29.radii, v_29.aux1_.x, x_26, p_42, _e70);
            cov_2 = _e151;
            const float _e154 = tile_cut(v_29.aux1_, param_4, v_29.rect, x_26, p_42);
            const float _e164 = tile_gaps(asfloat(v_29.aux1_.yz), float2(asfloat(v_29.aux1_.w), param_4), v_29.tile_gap, v_29.rect, x_26, _e70);
            float cut = (_e154 * _e164);
            if (once) {
                float _e170 = t_16;
                const float4 _e171 = strip_color(v_29.tail.y, v_29.tail.w, _e170);
                src_2 = (_e171 * cut);
            } else {
                const float4 _e173 = gradient_filtered(v_29, kind_9, param_4, x_26, _e70);
                src_2 = (_e173 * cut);
            }
            break;
        }
        case 3u: {
            float4 ws = v_29.aux0_;
            float4 inner_2 = float4((v_29.rect.xy + ws.wx), max(((v_29.rect.zw - ws.yz) - ws.wx), (0.0).xx));
            const float _e192 = coverage_x(v_29.rect, v_29.radii, x_26, p_42);
            const float4 _e194 = inset_radii(v_29.radii, ws);
            const float _e195 = coverage_x(inner_2, _e194, x_26, p_42);
            cov_2 = (_e192 - _e195);
            float4 r_16 = v_29.rect;
            float4 d_27 = float4(((_e70.y - r_16.y) / ws.x), (((r_16.x + r_16.z) - _e70.x) / ws.y), (((r_16.y + r_16.w) - _e70.y) / ws.z), ((_e70.x - r_16.x) / ws.w));
            uint2 loop_bound_26 = uint2(4294967295u, 4294967295u);
            bool loop_init_20 = true;
            while(true) {
                if (all(loop_bound_26 == uint2(0u, 0u))) { break; }
                loop_bound_26 -= uint2(loop_bound_26.y == 0u, 1u);
                if (!loop_init_20) {
                    uint _e254 = i_28;
                    i_28 = (_e254 + 1u);
                }
                loop_init_20 = false;
                uint _e227 = i_28;
                if (_e227 < 4u) {
                } else {
                    break;
                }
                {
                    uint _e230 = i_28;
                    if (ws[min(uint(_e230), 3u)] > 0.0) {
                        uint _e236 = side_1;
                        if (!((ws[min(uint(_e236), 3u)] <= 0.0))) {
                            uint _e243 = i_28;
                            uint _e245 = side_1;
                            local_142 = (d_27[min(uint(_e243), 3u)] < d_27[min(uint(_e245), 3u)]);
                        } else {
                            local_142 = true;
                        }
                        bool _e249 = local_142;
                        local_141 = _e249;
                    } else {
                        local_141 = false;
                    }
                    bool _e251 = local_141;
                    if (_e251) {
                        uint _e252 = i_28;
                        side_1 = _e252;
                    }
                }
            }
            uint _e258 = side_1;
            if (((v_29.tail.w >> _e258) & 1u) != 0u) {
                uint _e264 = side_1;
                float dw = max(ws[min(uint(_e264), 3u)], 1.0);
                float dash = (3.0 * dw);
                uint _e276 = side_1;
                float t_24 = ((naga_mod(_e276, 2u) == 0u) ? (_e70.x - r_16.x) : (_e70.y - r_16.y));
                uint _e284 = side_1;
                float corner_5 = ((naga_mod(_e284, 2u) == 0u) ? ws.w : ws.x);
                float m_11 = ((t_24 - corner_5) - (floor(((t_24 - corner_5) / (2.0 * dash))) * (2.0 * dash)));
                if (t_24 > corner_5) {
                    local_143 = (m_11 >= dash);
                } else {
                    local_143 = false;
                }
                bool _e305 = local_143;
                if (_e305) {
                    cov_2 = 0.0;
                }
            }
            uint _e310 = side_1;
            if (((v_29.tail.w >> (5u + _e310)) & 1u) != 0u) {
                along_1 = (_e70.x - r_16.x);
                across_1 = (_e70.y - r_16.y);
                len_2 = r_16.z;
                uint _e327 = side_1;
                if (_e327 == 1u) {
                    along_1 = (_e70.y - r_16.y);
                    across_1 = ((r_16.x + r_16.z) - _e70.x);
                    len_2 = r_16.w;
                } else {
                    uint _e339 = side_1;
                    if (_e339 == 2u) {
                        across_1 = ((r_16.y + r_16.w) - _e70.y);
                    } else {
                        uint _e347 = side_1;
                        if (_e347 == 3u) {
                            along_1 = (_e70.y - r_16.y);
                            across_1 = (_e70.x - r_16.x);
                            len_2 = r_16.w;
                        }
                    }
                }
                float _e357 = cov_2;
                float _e358 = along_1;
                float _e359 = across_1;
                uint _e360 = side_1;
                float _e362 = len_2;
                const float _e363 = pixel_scale(x_26);
                const float _e364 = dot_coverage(_e358, _e359, ws[min(uint(_e360), 3u)], _e362, _e363);
                cov_2 = min(_e357, _e364);
            }
            uint _e367 = side_1;
            const float4 _e378 = premul((((v_29.tail.w & ONE_COLOR) != 0u) ? v_29.head.x : v_29.aux1_[min(uint(_e367), 3u)]));
            src_2 = _e378;
            break;
        }
        case 4u: {
            const float _e382 = coverage_x(v_29.aux0_, asfloat(v_29.aux1_), x_26, p_42);
            float outside = (1.0 - _e382);
            if (outside > 0.0) {
                const float _e389 = shadow_value(v_29.rect, v_29.radii, param_4, x_26, p_42);
                cov_2 = (_e389 * outside);
            }
            const float4 _e391 = premul(color_2);
            src_2 = _e391;
            break;
        }
        case 5u: {
            const float _e394 = coverage_x(v_29.rect, v_29.radii, x_26, p_42);
            if (_e394 > 0.0) {
                const float _e400 = shadow_value(v_29.aux0_, asfloat(v_29.aux1_), param_4, x_26, p_42);
                float open_1 = (1.0 - _e400);
                cov_2 = (((open_1 >= INSET_CLEAR) ? open_1 : 0.0) * _e394);
            }
            const float4 _e408 = premul(color_2);
            src_2 = _e408;
            break;
        }
        case 6u: {
            if (x_26 == 0u) {
                int2 texel = naga_f2i32((v_29.aux0_.xy + (p_42 - v_29.rect.xy)));
                const float _e418 = sprig_atlas(texel);
                cov_2 = _e418;
            } else {
                float2 u_10 = ((_e70 - v_29.rect.xy) - (0.5).xx);
                float2 i_36 = floor(u_10);
                float2 f_20 = (u_10 - i_36);
                float2 base_12 = v_29.aux0_.xy;
                float2 size_12 = v_29.rect.zw;
                const float _e431 = mask_texel(base_12, size_12, i_36);
                const float _e436 = mask_texel(base_12, size_12, (i_36 + float2(1.0, 0.0)));
                float top_3 = lerp(_e431, _e436, f_20.x);
                const float _e443 = mask_texel(base_12, size_12, (i_36 + float2(0.0, 1.0)));
                const float _e447 = mask_texel(base_12, size_12, (i_36 + (1.0).xx));
                float bottom_3 = lerp(_e443, _e447, f_20.x);
                cov_2 = lerp(top_3, bottom_3, f_20.y);
            }
            if (v_29.tail.w != 0u) {
                const float4 _e456 = path_paint(v_29, _e70);
                src_2 = _e456;
            } else {
                const float4 _e457 = premul(color_2);
                src_2 = _e457;
            }
            break;
        }
        case 13u: {
            int2 base_13 = int2(uint2((v_29.aux1_.x & 65535u), (v_29.aux1_.x >> 16u)));
            int2 size_13 = int2(uint2((v_29.aux1_.y & 65535u), (v_29.aux1_.y >> 16u)));
            float2 q_18 = (((_e70 - v_29.rect.xy) * v_29.aux0_.z) - (0.5).xx);
            float2 i_37 = floor(q_18);
            float2 f_21 = (q_18 - i_37);
            int2 k_23 = naga_f2i32(i_37);
            const float4 _e493 = image_texel(base_13, size_13, 0u, k_23, v_29.tail.z);
            const float4 _e501 = image_texel(base_13, size_13, 0u, asint(asuint(k_23) + asuint(int2(int(1), int(0)))), v_29.tail.z);
            float4 top_4 = lerp(_e493, _e501, f_21.x);
            const float4 _e511 = image_texel(base_13, size_13, 0u, asint(asuint(k_23) + asuint(int2(int(0), int(1)))), v_29.tail.z);
            const float4 _e519 = image_texel(base_13, size_13, 0u, asint(asuint(k_23) + asuint(int2(int(1), int(1)))), v_29.tail.z);
            float4 bottom_4 = lerp(_e511, _e519, f_21.x);
            float4 s_16 = lerp(top_4, bottom_4, f_21.y);
            float d_28 = (max(min(s_16.x, s_16.y), min(max(s_16.x, s_16.y), s_16.z)) - 0.5);
            const float _e535 = pixel_scale(x_26);
            cov_2 = clamp(((d_28 * max(((FIELD_RANGE * _e535) / v_29.aux0_.z), 1.0)) + 0.5), 0.0, 1.0);
            const float4 _e549 = premul(color_2);
            src_2 = _e549;
            break;
        }
        case 7u: {
            int2 texel_1 = naga_f2i32(((p_42 - v_29.rect.xy) + v_29.radii.xy));
            cov_2 = param_4;
            if ((v_29.tail.w & LAYER_PROJECT) != 0u) {
                const float4 _e569 = projected_layer(center_2, v_29.radii.xy, v_29.tail.y, v_29.tail.z);
                src_2 = _e569;
            } else {
                const float4 _e572 = sprig_layer(texel_1, v_29.tail.z);
                src_2 = _e572;
            }
            if ((v_29.tail.w & LAYER_TINT) != 0u) {
                const float4 _e579 = premul(color_2);
                float _e581 = src_2.w;
                src_2 = (_e579 * _e581);
            } else {
                if ((v_29.tail.w & LAYER_MATRIX) != 0u) {
                    const Cold _e591 = sprig_cold(v_29.tail.y);
                    float4 _e592 = src_2;
                    const float4 _e593 = color_matrix(_e591, _e592);
                    src_2 = _e593;
                }
            }
            if ((v_29.tail.w & LAYER_TRITONE) != 0u) {
                const Cold _e612 = sprig_cold((v_29.tail.y + (((v_29.tail.w & LAYER_MATRIX) != 0u) ? 1u : 0u)));
                float4 _e613 = src_2;
                const float4 _e614 = tritone(_e612, _e613);
                src_2 = _e614;
            }
            break;
        }
        case 12u: {
            cov_2 = 1.0;
            if ((v_29.tail.w & 6u) != 0u) {
                const float4 _e622 = blur_resample(v_29, p_42, param_4);
                src_2 = _e622;
            } else {
                const float4 _e623 = gaussian_pass(v_29, p_42, param_4);
                src_2 = _e623;
            }
            break;
        }
        case 9u: {
            float2 mp = (p_42 - v_29.aux0_.xy);
            if (mp.x >= 0.0) {
                local_144 = (mp.y >= 0.0);
            } else {
                local_144 = false;
            }
            bool _e638 = local_144;
            if (_e638) {
                local_145 = (mp.x < v_29.aux0_.z);
            } else {
                local_145 = false;
            }
            bool _e646 = local_145;
            if (_e646) {
                local_146 = (mp.y < v_29.aux0_.w);
            } else {
                local_146 = false;
            }
            bool _e654 = local_146;
            if (_e654) {
                const float4 _e659 = sprig_mask_layer(naga_f2i32((mp + v_29.radii.zw)));
                if ((v_29.tail.w & 1u) != 0u) {
                    m_4 = (((0.2125 * _e659.x) + (0.7154 * _e659.y)) + (0.0721 * _e659.z));
                } else {
                    m_4 = _e659.w;
                }
                float _e678 = m_4;
                m_4 = clamp(_e678, 0.0, 1.0);
            }
            if ((v_29.tail.w & 2u) != 0u) {
                float _e688 = m_4;
                m_4 = (1.0 - _e688);
            }
            float _e691 = m_4;
            cov_2 = (param_4 * _e691);
            const float4 _e702 = sprig_layer(naga_f2i32(((p_42 - v_29.rect.xy) + v_29.radii.xy)), v_29.tail.z);
            src_2 = _e702;
            break;
        }
        case 11u: {
            const float _e711 = joined_coverage(v_29.rect, v_29.radii, (naga_div(v_29.aux1_.z, IMAGE_JOIN_TOP) & 15u), x_26, p_42, _e70);
            cov_2 = _e711;
            if ((v_29.aux1_.z & IMAGE_CUT) != 0u) {
                float2 size_14 = (float2(float((v_29.aux1_.y & 65535u)), float((v_29.aux1_.y >> 16u))) / v_29.aux0_.zw);
                uint flags_6 = ((TILED | (((v_29.aux1_.z & IMAGE_REPEAT_X) != 0u) ? TILE_X : 0u)) | (((v_29.aux1_.z & IMAGE_REPEAT_Y) != 0u) ? TILE_Y : 0u));
                float _e753 = cov_2;
                const float _e765 = tile_cut(uint4(flags_6, asuint(v_29.aux0_.x), asuint(v_29.aux0_.y), asuint(size_14.x)), size_14.y, v_29.rect, x_26, p_42);
                cov_2 = (_e753 * _e765);
            }
            float2 tile_size_1 = (float2(float((v_29.aux1_.y & 65535u)), float((v_29.aux1_.y >> 16u))) / v_29.aux0_.zw);
            float _e781 = cov_2;
            const float _e786 = tile_gaps(v_29.aux0_.xy, tile_size_1, v_29.tile_gap, v_29.rect, x_26, _e70);
            cov_2 = (_e781 * _e786);
            float4 t_25 = (float4(uint4((v_29.aux1_.w & 255u), ((v_29.aux1_.w >> 8u) & 255u), ((v_29.aux1_.w >> 16u) & 255u), (v_29.aux1_.w >> 24u))) / (255.0).xxxx);
            const float4 _e813 = image_color(v_29, _e70);
            src_2 = (_e813 * float4((t_25.xyz * t_25.w), t_25.w));
            break;
        }
        case 8u: {
            int2 texel_2 = naga_f2i32((p_42 - v_29.aux0_.xy));
            const float _e826 = coverage(v_29.rect, v_29.radii, p_42);
            cov_2 = _e826;
            const float4 _e829 = sprig_layer(texel_2, v_29.tail.z);
            src_2 = _e829;
            const bool _e834 = host_masked(v_29.radii, v_29.alpha, v_29.head.z);
            if (!(_e834)) {
                float4 _e836 = src_2;
                return _e836;
            }
            break;
        }
        default: {
            break;
        }
    }
    float _e837 = cov_2;
    const float _e842 = clip_coverage(v_29.head.z, p_42, paths_3);
    cov_2 = (max(_e837, 0.0) * _e842);
    float4 _e844 = src_2;
    float _e845 = cov_2;
    return (_e844 * _e845);
}

float4 sprig_fragment(Varyings v_30)
{
    const bool _e1 = sprig_filtered(v_30);
    if (_e1) {
        const float4 _e3 = filter_shade(v_30, true);
        return _e3;
    }
    if (v_30.head.y == PATH) {
        const float4 _e8 = sprig_path_fragment(v_30);
        return _e8;
    }
    const float4 _e10 = shade(v_30, true);
    return (_e10 * v_30.alpha);
}

float4 sprig_page_fragment(Varyings v_31)
{
    const float4 _e2 = shade(v_31, false);
    return (_e2 * v_31.alpha);
}

float4 sprig_plain_fragment(Varyings v_32)
{
    bool local_147 = (bool)0;
    bool local_148 = (bool)0;
    float4 src_3 = (0.0).xxxx;
    bool local_149 = (bool)0;
    float cov_3 = 0.0;

    const Globals _e4 = sprig_globals();
    float2 p_43 = (floor(v_32.position.xy) + _e4.origin);
    float2 center_3 = (p_43 + (0.5).xx);
    pixel_center = center_3;
    uint kind_10 = v_32.head.y;
    if (!((kind_10 == LINEAR))) {
        local_147 = (kind_10 == RADIAL);
    } else {
        local_147 = true;
    }
    bool _e21 = local_147;
    if (!(_e21)) {
        local_148 = (kind_10 == CONIC);
    } else {
        local_148 = true;
    }
    bool _e28 = local_148;
    if (_e28) {
        float param_5 = asfloat(v_32.tail.x);
        const float2 _e35 = tiled(v_32.aux1_, param_5, (0.0).xx, center_3);
        const float _e36 = wrapped_t(v_32, kind_10, _e35);
        if ((v_32.aux1_.x & GRADIENT_RAMP) != 0u) {
            const Stop _e51 = sprig_stop((v_32.tail.y + v_32.tail.w));
            if (!((_e36 < _e51.offset))) {
                local_149 = (_e36 > asfloat(_e51.color));
            } else {
                local_149 = true;
            }
            bool _e61 = local_149;
            if (_e61) {
                return (0.0).xxxx;
            }
            const float4 _e68 = strip_color(v_32.tail.y, v_32.tail.w, _e36);
            src_3 = _e68;
        } else {
            const float4 _e73 = sample_(v_32.tail.y, v_32.tail.w, _e36);
            src_3 = _e73;
        }
        const float _e79 = fill_coverage(v_32.rect, v_32.radii, v_32.aux1_.x, 0u, p_43, center_3);
        float4 _e80 = src_3;
        const float _e84 = tile_cut(v_32.aux1_, param_5, v_32.rect, 0u, p_43);
        return ((_e80 * _e84) * (max(_e79, 0.0) * v_32.alpha));
    }
    if (kind_10 == GLYPH) {
        const float _e102 = sprig_atlas(naga_f2i32((v_32.aux0_.xy + (p_43 - v_32.rect.xy))));
        cov_3 = _e102;
    } else {
        const float _e108 = fill_coverage(v_32.rect, v_32.radii, v_32.aux1_.x, 0u, p_43, center_3);
        cov_3 = _e108;
    }
    const float4 _e111 = premul(v_32.head.x);
    float _e112 = cov_3;
    return (_e111 * (max(_e112, 0.0) * v_32.alpha));
}

#endif // SPRIG_PAINT_HLSL
