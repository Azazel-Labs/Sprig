// Sprig's effect shader, its math: written by sprig-capi-gen from crates/sprig-fx/src/fx.wgsl with
// naga. Don't edit it: change the WGSL and run `cargo run -p sprig-capi-gen`.
//
// It's the math the wgpu renderer runs, so the two can't drift. It compiles as HLSL 2018 and 2021 (dxc) and as
// Slang. It reads its uniform through sprig_fx_globals, which the binding defines (sprig_fx_bindings.hlsl binds it
// as the wgpu renderer does). Enter it through sprig_fx_vertex and sprig_fx_fragment.

#ifndef SPRIG_FX_HLSL
#define SPRIG_FX_HLSL

struct Globals {
    float2 size;
    float2 offset;
    float scale;
    float _p0_;
    float _p1_;
    float _p2_;
};

struct Inst {
    uint4 u : LOC0;
    float4 ab : LOC1;
    float4 pn : LOC2;
    float4 rg : LOC3;
    float4 dash : LOC4;
};

struct Vary {
    float4 pos : SV_Position;
    nointerpolation uint4 u : LOC0;
    nointerpolation float4 ab : LOC1;
    nointerpolation float4 pn : LOC2;
    nointerpolation float4 rg : LOC3;
    nointerpolation float4 dash : LOC4;
};

static const uint SEGMENT = 0u;
static const uint DISC = 1u;
static const uint ARC = 2u;
static const uint PIE = 3u;
static const uint RECT = 4u;
static const uint KIND = 255u;
static const uint CAP_START = 8u;
static const uint CAP_END = 10u;
static const uint JOIN_START = 4096u;
static const uint JOIN_END = 8192u;
static const uint ADD = 16384u;
static const uint DASHED = 32768u;

// What the bindings define: each record or texel the math reads, by its index or position.
Globals sprig_fx_globals();

float2 unit(float2 v_1)
{
    float l = length(v_1);
    if (l > 0.0) {
        return (v_1 / (l).xx);
    }
    return float2(1.0, 0.0);
}

float joint_side(float2 v_2, float2 d0_, float2 d1_, float2 p)
{
    float2 n = (float2)0;

    n = (d0_ + d1_);
    float2 _e6 = n;
    float2 _e7 = n;
    if (dot(_e6, _e7) < 1e-12) {
        n = d1_;
    }
    float2 _e12 = n;
    return dot((p - v_2), _e12);
}

float2 thin(float r, float scale)
{
    float px = (r * scale);
    if (px < 0.5) {
        return float2((0.5 / scale), (2.0 * px));
    }
    return float2(r, 1.0);
}

Vary sprig_fx_vertex(uint vi_1, Inst i_1)
{
    bool local = (bool)0;
    bool local_1 = (bool)0;
    bool local_2 = (bool)0;
    float2 p_1 = (float2)0;
    float2 half_ = (float2)0;
    Vary out_ = (Vary)0;

    const Globals _e2 = sprig_fx_globals();
    if (!((vi_1 == 1u))) {
        local = (vi_1 >= 4u);
    } else {
        local = true;
    }
    bool _e11 = local;
    if (!((vi_1 == 2u))) {
        local_1 = (vi_1 == 3u);
    } else {
        local_1 = true;
    }
    bool _e21 = local_1;
    if (!(_e21)) {
        local_2 = (vi_1 == 5u);
    } else {
        local_2 = true;
    }
    bool _e28 = local_2;
    float2 corner = float2(float(_e11), float(_e28));
    uint kind = (i_1.u.x & KIND);
    float pad = (i_1.rg.z + ((i_1.dash.w + 3.0) / _e2.scale));
    if (kind == SEGMENT) {
        float2 a = i_1.ab.xy;
        float2 d_1 = (i_1.ab.zw - a);
        float l_1 = length(d_1);
        const float2 _e53 = unit(d_1);
        float2 n_1 = float2(-(_e53.y), _e53.x);
        float r_1 = (((2.0 * max(i_1.rg.x, i_1.rg.y)) + pad) + (0.5 / _e2.scale));
        p_1 = ((a + (_e53 * lerp(-(r_1), (l_1 + r_1), corner.x))) + (n_1 * lerp(-(r_1), r_1, corner.y)));
    } else {
        float2 c = i_1.ab.xy;
        if (kind == RECT) {
            half_ = (i_1.ab.zw + (((i_1.rg.y + pad) + (0.5 / _e2.scale))).xx);
        } else {
            half_ = ((((i_1.rg.x + i_1.rg.y) + pad) + (0.5 / _e2.scale))).xx;
        }
        float2 _e108 = half_;
        float2 _e110 = half_;
        p_1 = (c + lerp(-(_e108), _e110, corner));
    }
    float2 _e113 = p_1;
    float2 px_1 = ((_e113 * _e2.scale) + _e2.offset);
    out_.pos = float4((((px_1 / _e2.size) * float2(2.0, -2.0)) + float2(-1.0, 1.0)), 0.0, 1.0);
    out_.u = i_1.u;
    out_.ab = i_1.ab;
    out_.pn = i_1.pn;
    out_.rg = i_1.rg;
    out_.dash = i_1.dash;
    Vary _e143 = out_;
    const Vary vary = _e143;
    return vary;
}

float4 sprig_fx_fragment(Vary v_3)
{
    float alpha = 1.0;
    float t = 0.0;
    float d = (float)0;
    bool local_3 = (bool)0;
    bool local_4 = (bool)0;
    float along = (float)0;
    float da = (float)0;
    uint cap = (uint)0;
    bool local_5 = (bool)0;
    float2 q = (float2)0;
    float box_d = (float)0;
    float glow = 0.0;
    float out_a = (float)0;

    const Globals _e1 = sprig_fx_globals();
    float2 p_2 = ((v_3.pos.xy - _e1.offset) / (_e1.scale).xx);
    float scale_1 = _e1.scale;
    uint flags = v_3.u.x;
    uint kind_1 = (flags & KIND);
    if (kind_1 == SEGMENT) {
        float2 a_1 = v_3.ab.xy;
        float2 b = v_3.ab.zw;
        float2 dv = (b - a_1);
        float l_2 = length(dv);
        const float2 _e27 = unit(dv);
        if ((flags & JOIN_START) != 0u) {
            const float2 _e37 = unit((a_1 - v_3.pn.xy));
            const float _e38 = joint_side(a_1, _e37, _e27, p_2);
            local_3 = (_e38 < 0.0);
        } else {
            local_3 = false;
        }
        bool _e42 = local_3;
        if (_e42) {
            return (0.0).xxxx;
        }
        if ((flags & JOIN_END) != 0u) {
            const float2 _e54 = unit((v_3.pn.zw - b));
            const float _e55 = joint_side(b, _e27, _e54, p_2);
            local_4 = (_e55 >= 0.0);
        } else {
            local_4 = false;
        }
        bool _e59 = local_4;
        if (_e59) {
            return (0.0).xxxx;
        }
        float2 q_1 = (p_2 - a_1);
        float u_2 = dot(q_1, _e27);
        float perp = abs(((q_1.x * _e27.y) - (q_1.y * _e27.x)));
        if (l_2 > 0.0) {
            t = clamp((u_2 / l_2), 0.0, 1.0);
        }
        float _e85 = t;
        const float2 _e88 = thin((v_3.rg.x + ((v_3.rg.y - v_3.rg.x) * _e85)), scale_1);
        float r_2 = _e88.x;
        alpha = _e88.y;
        along = max(-(u_2), (u_2 - l_2));
        if ((flags & DASHED) != 0u) {
            float on = v_3.dash.x;
            float off = v_3.dash.y;
            float period = (on + off);
            float s = (v_3.dash.z + clamp(u_2, 0.0, l_2));
            float m = (s - (period * floor((s / period))));
            if (m <= on) {
                da = -(min(m, (on - m)));
            } else {
                da = min((m - on), (period - m));
            }
            float _e121 = along;
            float _e122 = da;
            along = max(_e121, _e122);
        }
        if (u_2 < (l_2 * 0.5)) {
            cap = ((flags >> CAP_START) & 3u);
        } else {
            cap = ((flags >> CAP_END) & 3u);
        }
        uint _e136 = cap;
        if (_e136 == 1u) {
            float _e139 = along;
            d = max(_e139, (perp - r_2));
        } else {
            uint _e142 = cap;
            if (_e142 == 2u) {
                float _e145 = along;
                d = max((_e145 - r_2), (perp - r_2));
            } else {
                float _e149 = along;
                d = (length(float2(max(_e149, 0.0), perp)) - r_2);
            }
        }
    } else {
        if (kind_1 == DISC) {
            float dist = length((p_2 - v_3.ab.xy));
            if (v_3.rg.y > 0.0) {
                const float2 _e167 = thin(v_3.rg.y, scale_1);
                alpha = _e167.y;
                d = (abs((dist - v_3.rg.x)) - _e167.x);
            } else {
                const float2 _e177 = thin(v_3.rg.x, scale_1);
                alpha = (_e177.y * _e177.y);
                d = (dist - _e177.x);
                if (_e177.x > 0.0) {
                    t = min((dist / _e177.x), 1.0);
                }
            }
        } else {
            if (!((kind_1 == ARC))) {
                local_5 = (kind_1 == PIE);
            } else {
                local_5 = true;
            }
            bool _e198 = local_5;
            if (_e198) {
                float2 mid = v_3.pn.xy;
                float2 sc = v_3.pn.zw;
                float2 q0_ = (p_2 - v_3.ab.xy);
                q = float2(dot(q0_, mid), ((-(q0_.x) * mid.y) + (q0_.y * mid.x)));
                float half_1 = atan2(sc.y, sc.x);
                float _e221 = q.y;
                float _e223 = q.x;
                float angle = atan2(_e221, _e223);
                float _e227 = q.y;
                q.y = abs(_e227);
                float _e231 = q.y;
                float _e235 = q.x;
                float cross_ = ((sc.x * _e231) - (sc.y * _e235));
                float r_3 = v_3.rg.x;
                if (kind_1 == ARC) {
                    if (half_1 > 0.0) {
                        t = clamp((0.5 + (angle / (2.0 * half_1))), 0.0, 1.0);
                    }
                    const float2 _e254 = thin(v_3.rg.y, scale_1);
                    alpha = _e254.y;
                    if (cross_ > 0.0) {
                        float2 _e258 = q;
                        d = (length((_e258 - (sc * r_3))) - _e254.x);
                    } else {
                        float2 _e264 = q;
                        d = (abs((length(_e264) - r_3)) - _e254.x);
                    }
                } else {
                    if (r_3 > 0.0) {
                        float2 _e272 = q;
                        t = min((length(_e272) / r_3), 1.0);
                    }
                    float2 _e277 = q;
                    float l_3 = (length(_e277) - r_3);
                    float2 _e280 = q;
                    float k = clamp(dot(_e280, sc), 0.0, r_3);
                    float2 _e284 = q;
                    float m_1 = length((_e284 - (sc * k)));
                    d = max(l_3, (m_1 * sign(cross_)));
                }
            } else {
                float r_4 = v_3.rg.x;
                float2 q_2 = ((abs((p_2 - v_3.ab.xy)) - v_3.ab.zw) + (r_4).xx);
                box_d = ((length(max(q_2, (0.0).xx)) + min(max(q_2.x, q_2.y), 0.0)) - r_4);
                if (v_3.rg.y > 0.0) {
                    const float2 _e320 = thin(v_3.rg.y, scale_1);
                    alpha = _e320.y;
                    float _e322 = box_d;
                    box_d = (abs(_e322) - _e320.x);
                }
                float _e326 = box_d;
                d = _e326;
            }
        }
    }
    float _e327 = d;
    float px_2 = (_e327 * scale_1);
    float ramp = (1.0 + v_3.dash.w);
    float _e339 = alpha;
    float cover = (clamp((0.5 - (px_2 / ramp)), 0.0, 1.0) * _e339);
    if (v_3.rg.z > 0.0) {
        float k_1 = clamp((1.0 - (max(px_2, 0.0) / (v_3.rg.z * scale_1))), 0.0, 1.0);
        float _e362 = alpha;
        glow = ((((k_1 * k_1) * v_3.rg.w) * _e362) * (1.0 - cover));
    }
    uint _e368 = v_3.u.y;
    uint _e371 = v_3.u.z;
    float _e373 = t;
    float4 col = lerp((float4(_e368 & 0xFF, _e368 >> 8 & 0xFF, _e368 >> 16 & 0xFF, _e368 >> 24) / 255.0), (float4(_e371 & 0xFF, _e371 >> 8 & 0xFF, _e371 >> 16 & 0xFF, _e371 >> 24) / 255.0), _e373);
    float a_2 = (col.w * cover);
    float _e378 = glow;
    float light = (a_2 + (col.w * _e378));
    out_a = a_2;
    if ((flags & ADD) != 0u) {
        out_a = 0.0;
    }
    float _e389 = out_a;
    return float4((col.xyz * light), _e389);
}

#endif // SPRIG_FX_HLSL
