// Sprig's paint shader for Lumina: a port of Sprig's crates/sprig-render/src/paint.wgsl, the reference every
// backend follows, to Lumina's binding model. Sprig's WGSL takes vertex buffers and bind groups; Lumina has
// neither. Every draw gets one block of root data (FSprigArgs) through the push constant, which holds device
// addresses of Sprig's buffers and bindless heap slots of its textures. The math below is the WGSL's, line for
// line; only how records and texels are fetched differs.
//
// The bindings are Lumina's ABI, written out rather than imported (`import RHI;` needs the engine's virtual file
// system mounted, which a bare host like this one doesn't have): the push constant is FRootConstants, the sampled
// heap is set 0 binding 1.

[[vk::binding(1, 0)]] Texture2D TextureHeap[];

struct FRootConstants
{
    uint64_t Args;
    uint64_t SceneRoot;
    uint64_t SceneData;
    uint64_t Instances;
    uint64_t Lights;
};
[[vk::push_constant]] FRootConstants Root;

// One draw's root data. Mirrors FSprigArgs in SprigDemo.cpp.
struct FSprigArgs
{
    uint64_t Instances;   // SPRIG_BUFFER_INSTANCES: Instance, 32 bytes each
    uint64_t Colors;      // SPRIG_BUFFER_COLORS: uint each
    uint64_t Colds;       // SPRIG_BUFFER_COLDS: Cold or Track, 64 bytes each
    uint64_t Clips;       // SPRIG_BUFFER_CLIPS: Clip, 64 bytes each
    uint64_t Stops;       // SPRIG_BUFFER_STOPS: Stop, 8 bytes each
    uint64_t Xforms;      // SPRIG_BUFFER_XFORMS: Xform, 64 bytes each
    uint64_t Globals;     // this pass's Globals: SPRIG_BUFFER_GLOBALS plus the pass's globals_offset
    uint     Atlas;       // heap slots: the R8 mask atlas, the RGBA8 image atlas,
    uint     Images;
    uint     Layer;       // and the composite's layer and mask textures (a 1 by 1 texture when unused)
    uint     MaskLayer;
};

FSprigArgs* Args() { return (FSprigArgs*)Root.Args; }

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
static const uint IMAGE_NEAREST = 1u;
static const uint IMAGE_REPEAT_X = 2u;
static const uint IMAGE_REPEAT_Y = 4u;
static const float TAU = 6.2831855;
static const uint FADES = 1u;
static const uint ANIMATION = 0x10000u;

struct Globals
{
    float2 size;
    float2 origin;
    uint tracks;
};

struct Clip
{
    float4 rect;
    float4 radii;
    float4 bounds;
    uint parent;
    uint xform;
    uint alpha;
    uint flags;
};

struct Xform
{
    float4 m;
    float4 t;
    float4 im;
    float4 it;
};

struct Stop
{
    float offset;
    uint color;
};

struct Instance
{
    float4 rect;
    uint4 head;
};

struct Cold
{
    float4 radii;
    float4 aux0;
    uint4 aux1;
    uint4 tail;
};

struct Track
{
    uint4 head;
    float4 ease;
    uint4 a;
    uint4 b;
};

struct Mix
{
    uint4 a;
    uint4 b;
    float e;
};

struct Varyings
{
    float4 position : SV_Position;
    nointerpolation float4 rect : RECT;
    nointerpolation float4 radii : RADII;
    nointerpolation float4 aux0 : AUX0;
    nointerpolation uint4 aux1 : AUX1;
    nointerpolation uint4 head : HEAD;
    nointerpolation uint4 tail : TAIL;
    nointerpolation float alpha : ALPHA;
};

// Record fetches: what Sprig's WGSL reads from its bindings.
Globals G() { return *((Globals*)Args().Globals); }
Clip clip_at(uint i) { return ((Clip*)Args().Clips)[i]; }
Stop stop_at(uint i) { return ((Stop*)Args().Stops)[i]; }
Xform xform_at(uint i) { return ((Xform*)Args().Xforms)[i]; }
Cold cold_at(uint i) { return ((Cold*)Args().Colds)[i]; }
float atlas_texel(int2 p) { return TextureHeap[Args().Atlas].Load(int3(p, 0)).r; }
float4 images_texel(int2 p) { return TextureHeap[Args().Images].Load(int3(p, 0)); }
float4 layer_texel(int2 p) { return TextureHeap[Args().Layer].Load(int3(p, 0)); }
float4 mask_layer_texel(int2 p) { return TextureHeap[Args().MaskLayer].Load(int3(p, 0)); }

// WGSL's unpack4x8unorm and pack4x8unorm: red in the low byte.
float4 unpack_color(uint c)
{
    return float4(float(c & 0xffu), float((c >> 8u) & 0xffu), float((c >> 16u) & 0xffu), float(c >> 24u)) / 255.0;
}

uint pack_color(float4 v)
{
    uint4 b = uint4(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
    return b.x | (b.y << 8u) | (b.z << 16u) | (b.w << 24u);
}

Xform xform(uint x)
{
    Xform f = xform_at(x);
    if (f.it.w == 0.0)
    {
        return f;
    }
    Xform p = xform_at(asuint(f.it.z));
    float2 d = f.t.xy;
    float2 t = float2(p.m.x * d.x + p.m.z * d.y + p.t.x, p.m.y * d.x + p.m.w * d.y + p.t.y);
    Xform r;
    r.m = p.m;
    r.t = float4(t, p.t.zw);
    r.im = p.im;
    r.it = float4(p.it.xy - d, 0.0, 0.0);
    return r;
}

float2 to_device(Xform f, float2 p)
{
    return float2(f.m.x * p.x + f.m.z * p.y + f.t.x, f.m.y * p.x + f.m.w * p.y + f.t.y);
}

float4 device_bounds(uint x, float4 b)
{
    if (x == 0u)
    {
        return b;
    }
    Xform f = xform(x);
    if (f.t.w == 0.0)
    {
        return b + float4(f.t.xy, f.t.xy);
    }
    float2 p0 = to_device(f, b.xy);
    float2 p1 = to_device(f, b.zy);
    float2 p2 = to_device(f, b.xw);
    float2 p3 = to_device(f, b.zw);
    float2 lo = min(min(p0, p1), min(p2, p3));
    float2 hi = max(max(p0, p1), max(p2, p3));
    return float4(lo - 1.0, hi + 1.0);
}

float2 local_point(uint x, float2 c)
{
    if (x == 0u)
    {
        return c;
    }
    Xform f = xform(x);
    if (f.t.w == 0.0)
    {
        return c - f.t.xy;
    }
    return float2(f.im.x * c.x + f.im.z * c.y + f.it.x, f.im.y * c.x + f.im.w * c.y + f.it.y);
}

Track track(uint k)
{
    Cold c = cold_at(G().tracks + k);
    Track t;
    t.head = asuint(c.radii);
    t.ease = c.aux0;
    t.a = c.aux1;
    t.b = c.tail;
    return t;
}

float bezier(float a, float b, float s)
{
    float r = 1.0 - s;
    return 3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s;
}

float ease(Track tr, float t0)
{
    float t = clamp(t0, 0.0, 1.0);
    if ((tr.head.x & 0xffu) == 1u)
    {
        float n = float(max(tr.head.y, 1u));
        uint position = tr.head.x >> 8u;
        float stp = floor(t * n);
        if (position == 0u || position == 3u)
        {
            stp += 1.0;
        }
        float jumps = n;
        if (position == 2u)
        {
            jumps = max(n - 1.0, 1.0);
        }
        else if (position == 3u)
        {
            jumps = n + 1.0;
        }
        return min(stp, jumps) / jumps;
    }
    float4 p = tr.ease;
    if ((p.x == p.y && p.z == p.w) || t == 0.0 || t == 1.0)
    {
        return t;
    }
    float lo = 0.0;
    float hi = 1.0;
    for (uint k = 0u; k < 20u; k++)
    {
        float mid = 0.5 * (lo + hi);
        if (bezier(p.x, p.z, mid) < t)
        {
            lo = mid;
        }
        else
        {
            hi = mid;
        }
    }
    return bezier(p.y, p.w, 0.5 * (lo + hi));
}

float progress(Track tr)
{
    float time = asfloat(track(0u).head.z);
    float start = asfloat(tr.head.z);
    float duration = asfloat(tr.head.w);
    if (time < start)
    {
        return 0.0;
    }
    float t = 1.0;
    if (duration > 0.0)
    {
        t = (time - start) / duration;
    }
    return ease(tr, t);
}

float directed(uint d, float n, float f)
{
    bool odd = (n - 2.0 * floor(n * 0.5)) == 1.0;
    bool backward = d == 1u;
    if (d == 2u)
    {
        backward = odd;
    }
    else if (d == 3u)
    {
        backward = !odd;
    }
    return backward ? 1.0 - f : f;
}

float animation_progress(Track tr)
{
    float time = asfloat(track(0u).head.z);
    uint d = (tr.head.y >> 8u) & 3u;
    uint fill = (tr.head.y >> 10u) & 3u;
    float elapsed = time - asfloat(tr.head.z);
    if ((tr.head.y & 0x1000u) != 0u)
    {
        elapsed = tr.ease.y;
    }
    if (elapsed < 0.0)
    {
        return (fill & 2u) != 0u ? directed(d, 0.0, 0.0) : -1.0;
    }
    float duration = asfloat(tr.head.w);
    float iterations = tr.ease.x;
    if (duration <= 0.0 || (iterations >= 0.0 && elapsed >= duration * iterations))
    {
        if ((fill & 1u) == 0u || iterations < 0.0)
        {
            return (iterations < 0.0 && (fill & 1u) != 0u) ? directed(d, 0.0, 1.0) : -1.0;
        }
        bool whole = iterations > 0.0 && frac(iterations) == 0.0;
        return directed(d, whole ? iterations - 1.0 : floor(iterations), whole ? 1.0 : frac(iterations));
    }
    float it = elapsed / duration;
    return directed(d, floor(it), frac(it));
}

Mix make_mix(uint4 a, uint4 b, float e)
{
    Mix m;
    m.a = a;
    m.b = b;
    m.e = e;
    return m;
}

Mix track_mix(uint k)
{
    Track tr = track(k);
    if ((tr.head.x & ANIMATION) == 0u)
    {
        return make_mix(tr.a, tr.b, progress(tr));
    }
    float p = animation_progress(tr);
    if (p < 0.0)
    {
        return make_mix(tr.b, tr.b, 0.0);
    }
    uint first = asuint(tr.ease.z);
    uint n = tr.head.y & 0xffu;
    uint at = 0u;
    for (uint i = 1u; i + 1u < n; i++)
    {
        if (asfloat(track(first + i).head.z) <= p)
        {
            at = i;
        }
    }
    Track a = track(first + at);
    Track b = track(first + min(at + 1u, n - 1u));
    float span = asfloat(b.head.z) - asfloat(a.head.z);
    float t = 1.0;
    if (span > 0.0)
    {
        t = (p - asfloat(a.head.z)) / span;
    }
    return make_mix(a.a, b.a, ease(a, t));
}

float4 premul(uint c)
{
    float4 v = unpack_color(c);
    return float4(v.rgb * v.a, v.a);
}

uint mix_color(uint a, uint b, float e)
{
    float4 pa = premul(a);
    float4 m = clamp(pa + (premul(b) - pa) * e, 0.0, 1.0);
    if (m.a <= 0.0)
    {
        return 0u;
    }
    return pack_color(float4(min(m.rgb / m.a, 1.0), m.a));
}

float fade_of(uint c)
{
    float a = 1.0;
    uint k = clip_at(c).alpha;
    while (k != 0u && a > 0.0)
    {
        Clip r = clip_at(k);
        float o = r.rect.x;
        uint t = r.flags >> 16u;
        if (t != 0u)
        {
            Mix tr = track_mix(t);
            float start = asfloat(tr.a.x);
            o = clamp(start + (asfloat(tr.b.x) - start) * tr.e, 0.0, 1.0);
        }
        a *= o;
        k = clip_at(r.parent).alpha;
    }
    return a;
}

[shader("vertex")]
Varyings vs(uint vi : SV_VulkanVertexID, uint ii : SV_VulkanInstanceID)
{
    Instance inst = ((Instance*)Args().Instances)[ii];
    uint color = ((uint*)Args().Colors)[ii];
    uint kind = inst.head.x & 0xffffu;
    uint follows = inst.head.x >> 16u;
    uint more = inst.head.w;
    Cold rest;
    if (kind == BARE_GLYPH)
    {
        kind = GLYPH;
        rest.radii = float4(0.0);
        rest.aux0 = float4(float(more & 0xffffu), float(more >> 16u), 0.0, 0.0);
        rest.aux1 = uint4(0u);
        rest.tail = uint4(0u);
    }
    else
    {
        rest = cold_at(more);
    }
    float4 b = float4(inst.rect.xy, inst.rect.xy + inst.rect.zw);
    if (kind == SHADOW)
    {
        float pad = 3.0 * asfloat(rest.tail.x) + 1.0;
        b += float4(-pad, -pad, pad, pad);
    }
    b = device_bounds(inst.head.z, b);
    float4 cb = clip_at(inst.head.y).bounds;
    b = float4(max(b.xy, cb.xy), min(b.zw, cb.zw));
    b = float4(floor(b.xy), ceil(b.zw));
    b = float4(b.xy, max(b.zw, b.xy));
    float alpha = fade_of(inst.head.y);
    if (alpha <= 0.0)
    {
        b = float4(b.xy, b.xy);
    }
    float2 corner = float2(float(vi & 1u), float(vi >> 1u));
    float2 p = lerp(b.xy, b.zw, corner);
    Globals g = G();
    float2 ndc = (p - g.origin) / g.size * 2.0 - 1.0;
    Varyings o;
    // Vulkan's clip space has +y down, as page pixels do: no flip, unlike the WGSL (wgpu's +y is up).
    o.position = float4(ndc.x, ndc.y, 0.0, 1.0);
    o.rect = inst.rect;
    o.radii = rest.radii;
    o.aux0 = rest.aux0;
    o.aux1 = rest.aux1;
    o.head = uint4(color, kind, inst.head.yz);
    o.tail = rest.tail;
    o.alpha = alpha;
    if (follows != 0u)
    {
        Mix tr = track_mix(follows);
        float e = tr.e;
        if (kind == LAYER)
        {
            float a = asfloat(tr.a.x);
            o.tail.x = asuint(clamp(a + (asfloat(tr.b.x) - a) * e, 0.0, 1.0));
        }
        else if (kind == BORDER)
        {
            o.aux1 = uint4(
                mix_color(tr.a.x, tr.b.x, e),
                mix_color(tr.a.y, tr.b.y, e),
                mix_color(tr.a.z, tr.b.z, e),
                mix_color(tr.a.w, tr.b.w, e));
            o.tail.w &= ~ONE_COLOR;
        }
        else
        {
            o.head.x = mix_color(tr.a.x, tr.b.x, e);
        }
    }
    return o;
}

float3 edge(float4 rect, float4 radii, float2 p)
{
    float2 h = rect.zw * 0.5;
    float2 q0 = p - (rect.xy + h);
    float r;
    if (q0.x < 0.0)
    {
        r = q0.y < 0.0 ? radii.x : radii.w;
    }
    else
    {
        r = q0.y < 0.0 ? radii.y : radii.z;
    }
    r = min(r, min(h.x, h.y));
    float2 q = abs(q0) - h + r;
    float2 s = float2(q0.x < 0.0 ? -1.0 : 1.0, q0.y < 0.0 ? -1.0 : 1.0);
    if (q.x > 0.0 && q.y > 0.0)
    {
        float l = sqrt(q.x * q.x + q.y * q.y);
        return float3(l - r, s * q / l);
    }
    float d = max(q.x, q.y) - r;
    if (q.x > q.y)
    {
        return float3(d, s.x, 0.0);
    }
    return float3(d, 0.0, s.y);
}

float edge_coverage(float d, float2 n)
{
    float2 m = abs(n);
    float a = max(m.x, m.y);
    float b = min(m.x, m.y);
    float flt = (a - b) * 0.5;
    float end = (a + b) * 0.5;
    float t = abs(d);
    float nr = 1.0;
    if (t <= flt)
    {
        nr = 0.5 + t / a;
    }
    else if (t < end)
    {
        float u = end - t;
        nr = 1.0 - u * u / (2.0 * a * b);
    }
    return d <= 0.0 ? nr : 1.0 - nr;
}

float coverage(float4 rect, float4 radii, float2 p)
{
    if (all(radii <= 0.0))
    {
        float w = clamp(min(p.x + 1.0, rect.x + rect.z) - max(p.x, rect.x), 0.0, 1.0);
        float h = clamp(min(p.y + 1.0, rect.y + rect.w) - max(p.y, rect.y), 0.0, 1.0);
        return w * h;
    }
    float3 e = edge(rect, radii, p + 0.5);
    return edge_coverage(e.x, e.yz);
}

float coverage_x(float4 rect, float4 radii, uint x, float2 p)
{
    if (x == 0u)
    {
        return coverage(rect, radii, p);
    }
    Xform f = xform(x);
    if (f.t.w == 0.0)
    {
        return coverage(rect, radii, p - f.t.xy);
    }
    float3 e = edge(rect, radii, local_point(x, p + 0.5));
    float2 g = float2(f.im.x * e.y + f.im.y * e.z, f.im.z * e.y + f.im.w * e.z);
    float len = sqrt(g.x * g.x + g.y * g.y);
    if (len <= 0.0)
    {
        return 0.0;
    }
    return edge_coverage(e.x * len, g / len);
}

float mask_texel(float2 base, float2 size, float2 i)
{
    if (any(i < 0.0) || any(i >= size))
    {
        return 0.0;
    }
    return atlas_texel(int2(base + i));
}

float clip_mask(Clip k, float2 p)
{
    float2 u = local_point(k.xform, p + 0.5) - k.rect.xy - 0.5;
    float2 i = floor(u);
    float2 f = u - i;
    float2 base = k.radii.xy;
    float2 size = k.rect.zw;
    float top = lerp(mask_texel(base, size, i), mask_texel(base, size, i + float2(1.0, 0.0)), f.x);
    float bottom = lerp(mask_texel(base, size, i + float2(0.0, 1.0)), mask_texel(base, size, i + 1.0), f.x);
    return lerp(top, bottom, f.y);
}

float clip_coverage(uint clip, float2 p)
{
    float c = 1.0;
    uint i = clip;
    while (i != 0u && c > 0.0)
    {
        Clip k = clip_at(i);
        if ((k.flags & FADES) != 0u)
        {
            // A fade, which doesn't clip.
        }
        else if (k.radii.w < 0.0)
        {
            c *= clip_mask(k, p);
        }
        else
        {
            c *= coverage_x(k.rect, k.radii, k.xform, p);
        }
        i = k.parent;
    }
    return c;
}

float4 inset_radii(float4 r, float4 s)
{
    return max(float4(
        r.x - max(s.w, s.x),
        r.y - max(s.y, s.x),
        r.z - max(s.y, s.z),
        r.w - max(s.w, s.z)), 0.0);
}

float erf_approx(float x)
{
    float s = sign(x);
    float a = abs(x);
    float t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t = t * t;
    return s - s / (t * t);
}

float gaussian(float x, float sigma)
{
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066283 * sigma);
}

float rounded_box_shadow_x(float x, float y, float sigma, float corner, float2 hf)
{
    float delta = min(hf.y - corner - abs(y), 0.0);
    float curved = hf.x - corner + sqrt(max(corner * corner - delta * delta, 0.0));
    float k = 0.70710678 / sigma;
    float lo = 0.5 + 0.5 * erf_approx((x - curved) * k);
    float hi = 0.5 + 0.5 * erf_approx((x + curved) * k);
    return hi - lo;
}

float shadow_value(float4 rect, float4 radii, float sigma, uint x, float2 p)
{
    if (sigma < 0.05)
    {
        return coverage_x(rect, radii, x, p);
    }
    float corner = min(max(max(radii.x, radii.y), max(radii.z, radii.w)), min(rect.z, rect.w) * 0.5);
    float2 hf = rect.zw * 0.5;
    float2 q = local_point(x, p + 0.5) - (rect.xy + hf);
    float low = q.y - hf.y;
    float high = q.y + hf.y;
    float start = clamp(-3.0 * sigma, low, high);
    float end = clamp(3.0 * sigma, low, high);
    float stp = (end - start) / 4.0;
    float y = start + stp * 0.5;
    float value = 0.0;
    for (int i = 0; i < 4; i++)
    {
        value += rounded_box_shadow_x(q.x, q.y - y, sigma, corner, hf) * gaussian(y, sigma) * stp;
        y += stp;
    }
    return value;
}

float4 image_texel(int2 base, int2 size, uint flags, int2 i)
{
    int2 wrapped = ((i % size) + size) % size;
    int2 clamped = clamp(i, int2(0, 0), size - 1);
    int2 pick = int2(
        (flags & IMAGE_REPEAT_X) != 0u ? wrapped.x : clamped.x,
        (flags & IMAGE_REPEAT_Y) != 0u ? wrapped.y : clamped.y);
    return images_texel(base + pick);
}

float4 image_color(Varyings v, float2 c)
{
    int2 base = int2(uint2(v.aux1.x & 0xffffu, v.aux1.x >> 16u));
    int2 size = int2(uint2(v.aux1.y & 0xffffu, v.aux1.y >> 16u));
    uint flags = v.aux1.z;
    float2 u = (c - v.aux0.xy) * v.aux0.zw;
    if ((flags & IMAGE_NEAREST) != 0u)
    {
        return image_texel(base, size, flags, int2(floor(u)));
    }
    float2 q = u - 0.5;
    float2 i = floor(q);
    float2 f = q - i;
    int2 k = int2(i);
    float4 top = lerp(image_texel(base, size, flags, k), image_texel(base, size, flags, k + int2(1, 0)), f.x);
    float4 bottom = lerp(image_texel(base, size, flags, k + int2(0, 1)), image_texel(base, size, flags, k + int2(1, 1)), f.x);
    return lerp(top, bottom, f.y);
}

float4 sample_stops(uint start, uint count, float t)
{
    if (count == 0u)
    {
        return float4(0.0);
    }
    Stop first = stop_at(start);
    if (t <= first.offset)
    {
        return premul(first.color);
    }
    for (uint i = 1u; i < count; i++)
    {
        Stop a = stop_at(start + i - 1u);
        Stop b = stop_at(start + i);
        if (t <= b.offset)
        {
            float span = b.offset - a.offset;
            float f = span > 0.0 ? (t - a.offset) / span : 1.0;
            return lerp(premul(a.color), premul(b.color), f);
        }
    }
    return premul(stop_at(start + count - 1u).color);
}

float4 path_paint(Varyings v, float2 c)
{
    float4 m = v.radii;
    float2 q = float2(m.x * c.x + m.z * c.y + v.aux0.z, m.y * c.x + m.w * c.y + v.aux0.w);
    float t = q.x;
    if (v.aux1.z != 0u)
    {
        float2 f = asfloat(v.aux1.xy);
        float2 d = q - f;
        float a = dot(d, d);
        float b = dot(f, d);
        float cc = dot(f, f) - 1.0;
        float s = (-b + sqrt(max(b * b - a * cc, 0.0))) / a;
        t = (a > 0.0 && s > 0.0) ? 1.0 / s : 0.0;
    }
    if (v.aux1.w == 1u)
    {
        float r = t - 2.0 * floor(t / 2.0);
        t = r > 1.0 ? 2.0 - r : r;
    }
    else if (v.aux1.w == 2u)
    {
        t = t - floor(t);
    }
    return sample_stops(v.tail.y, v.tail.w, t);
}

float3 tiled(uint4 aux1, float param, float2 lc)
{
    if ((aux1.x & TILED) == 0u)
    {
        return float3(lc, 1.0);
    }
    float2 o = asfloat(aux1.yz);
    float2 s = float2(asfloat(aux1.w), param);
    float2 d = lc - o;
    bool rx = (aux1.x & TILE_X) != 0u;
    bool ry = (aux1.x & TILE_Y) != 0u;
    bool inside = (rx || (d.x >= 0.0 && d.x < s.x)) && (ry || (d.y >= 0.0 && d.y < s.y));
    float2 w = o + d - s * floor(d / s);
    return float3(rx ? w.x : lc.x, ry ? w.y : lc.y, inside ? 1.0 : 0.0);
}

float dot_coverage(float along, float across, float w, float len)
{
    float r = 0.5 * w;
    float steps = max(floor((len - w) / (2.0 * w) + 0.5), 0.0);
    float center = 0.5 * len;
    if (steps > 0.0)
    {
        float stp = (len - w) / steps;
        center = r + clamp(floor((along - r) / stp + 0.5), 0.0, steps) * stp;
    }
    float dx = along - center;
    float dy = across - r;
    return clamp(r - sqrt(dx * dx + dy * dy) + 0.5, 0.0, 1.0);
}

float wrap(uint start, uint count, float t)
{
    if (count == 0u)
    {
        return t;
    }
    float first = stop_at(start).offset;
    float span = stop_at(start + count - 1u).offset - first;
    if (span <= 0.0)
    {
        return t;
    }
    float d = t - first;
    return first + d - span * floor(d / span);
}

float4 shade(Varyings v)
{
    Globals g = G();
    float2 p = floor(v.position.xy) + g.origin;
    float2 center = p + 0.5;
    uint color = v.head.x;
    uint kind = v.head.y;
    float param = asfloat(v.tail.x);
    uint x = v.head.w;
    if (x != 0u && xform(x).t.z <= 0.0)
    {
        return float4(0.0);
    }
    float2 lc = local_point(x, center);
    float4 src = float4(0.0);
    float cov = 0.0;
    switch (kind)
    {
    case FILL:
    {
        cov = coverage_x(v.rect, v.radii, x, p);
        src = premul(color);
        break;
    }
    case LINEAR:
    {
        cov = coverage_x(v.rect, v.radii, x, p);
        float3 q = tiled(v.aux1, param, lc);
        float2 d = v.aux0.zw - v.aux0.xy;
        float len2 = dot(d, d);
        float t = len2 > 0.0 ? dot(q.xy - v.aux0.xy, d) / len2 : 0.0;
        if ((v.aux1.x & REPEATING) != 0u)
        {
            t = wrap(v.tail.y, v.tail.w, t);
        }
        src = sample_stops(v.tail.y, v.tail.w, t) * q.z;
        break;
    }
    case RADIAL:
    {
        cov = coverage_x(v.rect, v.radii, x, p);
        float3 q = tiled(v.aux1, param, lc);
        float t = length((q.xy - v.aux0.xy) / v.aux0.zw);
        if ((v.aux1.x & REPEATING) != 0u)
        {
            t = wrap(v.tail.y, v.tail.w, t);
        }
        src = sample_stops(v.tail.y, v.tail.w, t) * q.z;
        break;
    }
    case CONIC:
    {
        cov = coverage_x(v.rect, v.radii, x, p);
        float3 q = tiled(v.aux1, param, lc);
        float a = atan2(q.x - v.aux0.x, v.aux0.y - q.y);
        float t = (a - v.aux0.z) / TAU;
        t = t - floor(t);
        if ((v.aux1.x & REPEATING) != 0u)
        {
            t = wrap(v.tail.y, v.tail.w, t);
        }
        src = sample_stops(v.tail.y, v.tail.w, t) * q.z;
        break;
    }
    case BORDER:
    {
        float4 w = v.aux0;
        float4 inner = float4(v.rect.xy + w.wx, max(v.rect.zw - w.yz - w.wx, 0.0));
        cov = coverage_x(v.rect, v.radii, x, p) - coverage_x(inner, inset_radii(v.radii, w), x, p);
        float4 r = v.rect;
        float2 c = lc;
        float d[4] = {
            (c.y - r.y) / w.x,
            (r.x + r.z - c.x) / w.y,
            (r.y + r.w - c.y) / w.z,
            (c.x - r.x) / w.w
        };
        float ws[4] = { w.x, w.y, w.z, w.w };
        uint side = 0u;
        for (uint i = 1u; i < 4u; i++)
        {
            if (ws[i] > 0.0 && (ws[side] <= 0.0 || d[i] < d[side]))
            {
                side = i;
            }
        }
        if (((v.tail.w >> side) & 1u) != 0u)
        {
            float dw = max(ws[side], 1.0);
            float dash = 3.0 * dw;
            float t = side % 2u == 0u ? c.x - r.x : c.y - r.y;
            float corner = side % 2u == 0u ? ws[3] : ws[0];
            float m = (t - corner) - floor((t - corner) / (2.0 * dash)) * (2.0 * dash);
            if (t > corner && m >= dash)
            {
                cov = 0.0;
            }
        }
        if (((v.tail.w >> (5u + side)) & 1u) != 0u)
        {
            float along = c.x - r.x;
            float across = c.y - r.y;
            float len = r.z;
            if (side == 1u)
            {
                along = c.y - r.y;
                across = r.x + r.z - c.x;
                len = r.w;
            }
            else if (side == 2u)
            {
                across = r.y + r.w - c.y;
            }
            else if (side == 3u)
            {
                along = c.y - r.y;
                across = c.x - r.x;
                len = r.w;
            }
            cov = min(cov, dot_coverage(along, across, ws[side], len));
        }
        src = premul((v.tail.w & ONE_COLOR) != 0u ? v.head.x : v.aux1[side]);
        break;
    }
    case SHADOW:
    {
        float outside = 1.0 - coverage_x(v.aux0, asfloat(v.aux1), x, p);
        if (outside > 0.0)
        {
            cov = shadow_value(v.rect, v.radii, param, x, p) * outside;
        }
        src = premul(color);
        break;
    }
    case INSET:
    {
        float inside = coverage_x(v.rect, v.radii, x, p);
        if (inside > 0.0)
        {
            cov = (1.0 - shadow_value(v.aux0, asfloat(v.aux1), param, x, p)) * inside;
        }
        src = premul(color);
        break;
    }
    case GLYPH:
    {
        if (x == 0u)
        {
            cov = atlas_texel(int2(v.aux0.xy + (p - v.rect.xy)));
        }
        else
        {
            float2 u = lc - v.rect.xy - 0.5;
            float2 i = floor(u);
            float2 f = u - i;
            float2 base = v.aux0.xy;
            float2 size = v.rect.zw;
            float top = lerp(mask_texel(base, size, i), mask_texel(base, size, i + float2(1.0, 0.0)), f.x);
            float bottom = lerp(mask_texel(base, size, i + float2(0.0, 1.0)), mask_texel(base, size, i + 1.0), f.x);
            cov = lerp(top, bottom, f.y);
        }
        if (v.tail.w != 0u)
        {
            src = path_paint(v, lc);
        }
        else
        {
            src = premul(color);
        }
        break;
    }
    case LAYER:
    {
        cov = param;
        src = layer_texel(int2(p - v.rect.xy + v.radii.xy));
        break;
    }
    case MASKED:
    {
        float2 mp = p - v.aux0.xy;
        float m = 0.0;
        if (mp.x >= 0.0 && mp.y >= 0.0 && mp.x < v.aux0.z && mp.y < v.aux0.w)
        {
            float4 s = mask_layer_texel(int2(mp + v.radii.zw));
            if ((v.tail.w & 1u) != 0u)
            {
                m = 0.2125 * s.r + 0.7154 * s.g + 0.0721 * s.b;
            }
            else
            {
                m = s.a;
            }
            m = clamp(m, 0.0, 1.0);
        }
        if ((v.tail.w & 2u) != 0u)
        {
            m = 1.0 - m;
        }
        cov = param * m;
        src = layer_texel(int2(p - v.rect.xy + v.radii.xy));
        break;
    }
    case IMAGE:
    {
        cov = coverage_x(v.rect, v.radii, x, p);
        src = image_color(v, lc);
        break;
    }
    case HOST:
    {
        cov = coverage(v.rect, v.radii, p);
        src = layer_texel(int2(p - v.aux0.xy));
        break;
    }
    default:
        break;
    }
    cov = max(cov, 0.0) * clip_coverage(v.head.z, p);
    return src * cov;
}

[shader("fragment")]
float4 fs(Varyings v) : SV_Target0
{
    return shade(v) * v.alpha;
}
