// Sprig's paint shader: the bindings, for sprig_paint.hlsl (the math, which declares what this defines). Compile
// the two as one source, the math first: #include "sprig_paint.hlsl" above this, or append this to it.
//
// These bind the records as the wgpu renderer does (paint_wgpu.wgsl): a register's number and [[vk::binding]] are
// the binding, and its space the bind group (the descriptor set). An engine that fetches records
// its own way (bindless, buffer addresses, push constants) writes its own accessors and keeps the math.
//
// - sprig_vertex's position has +y up, as Direct3D, Metal and wgpu want. Vulkan's clip space has +y down: define
//   SPRIG_CLIP_Y_DOWN (or flip the viewport) there.
// - The vertex inputs are `Instance`'s, one per instance, at semantics LOC0 to LOC2 (Vulkan locations 0 to 2):
//   sprig.h's SPRIG_BUFFER_INSTANCES and SPRIG_BUFFER_COLORS records. Draw 4 vertices per instance, as a strip.
// - The output is premultiplied, to blend One, OneMinusSrcAlpha into a target that isn't sRGB.

// Vulkan's set and binding, for dxc -spirv and Slang (dxc warns about them otherwise).
#if defined(__spirv__) || defined(__SLANG__)
#define SPRIG_VK_BINDING(b, s) [[vk::binding(b, s)]]
#else
#define SPRIG_VK_BINDING(b, s)
#endif

SPRIG_VK_BINDING(0, 0) cbuffer SprigGlobals : register(b0, space0) { Globals sprig_globals_record; }
SPRIG_VK_BINDING(1, 0) StructuredBuffer<Clip> sprig_clips : register(t1, space0);
SPRIG_VK_BINDING(2, 0) StructuredBuffer<Stop> sprig_stops : register(t2, space0);
SPRIG_VK_BINDING(3, 0) Texture2D<float4> sprig_atlas_texture : register(t3, space0);
SPRIG_VK_BINDING(4, 0) StructuredBuffer<Xform> sprig_xforms : register(t4, space0);
SPRIG_VK_BINDING(5, 0) StructuredBuffer<Cold> sprig_colds : register(t5, space0);
SPRIG_VK_BINDING(6, 0) Texture2D<float4> sprig_image_texture : register(t6, space0);
SPRIG_VK_BINDING(0, 1) Texture2D<float4> sprig_layer_texture : register(t0, space1);
SPRIG_VK_BINDING(1, 1) Texture2D<float4> sprig_mask_texture : register(t1, space1);

Globals sprig_globals() { return sprig_globals_record; }
Clip sprig_clip(uint i) { return sprig_clips[i]; }
Stop sprig_stop(uint i) { return sprig_stops[i]; }
Xform sprig_xform(uint i) { return sprig_xforms[i]; }
Cold sprig_cold(uint i) { return sprig_colds[i]; }
float sprig_atlas(int2 p) { return sprig_atlas_texture.Load(int3(p, 0)).r; }
float4 sprig_image(int2 p) { return sprig_image_texture.Load(int3(p, 0)); }
float4 sprig_layer(int2 p) { return sprig_layer_texture.Load(int3(p, 0)); }
float4 sprig_mask_layer(int2 p) { return sprig_mask_texture.Load(int3(p, 0)); }

Varyings vs(uint vi : SV_VertexID, Instance inst)
{
    Varyings v = sprig_vertex(vi, inst);
#ifdef SPRIG_CLIP_Y_DOWN
    v.position.y = -v.position.y;
#endif
    return v;
}

float4 fs(Varyings v) : SV_Target0
{
    return sprig_fragment(v);
}
