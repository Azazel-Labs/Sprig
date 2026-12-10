// Sprig's effect shader: the binding, for sprig_fx.hlsl (the math, which declares what this defines). Compile the
// two as one source, the math first: #include "sprig_fx.hlsl" above this, or append this to it.
//
// This binds the uniform as the wgpu renderer does (fx_wgpu.wgsl): 32 bytes at binding 0 of group 0.
//
// - sprig_fx_vertex's position has +y up, as Direct3D, Metal and wgpu want. Vulkan's clip space has +y down:
//   define SPRIG_CLIP_Y_DOWN (or flip the viewport) there.
// - The vertex inputs are `Inst`'s, one per instance, at semantics LOC0 to LOC4 (Vulkan locations 0 to 4): the
//   SPRIG_BUFFER_EFFECTS records. Draw 6 vertices per instance, as a triangle list.
// - The output is premultiplied, to blend One, OneMinusSrcAlpha into a target that isn't sRGB.

// Vulkan's set and binding, for dxc -spirv and Slang (dxc warns about them otherwise).
#if defined(__spirv__) || defined(__SLANG__)
#define SPRIG_VK_BINDING(b, s) [[vk::binding(b, s)]]
#else
#define SPRIG_VK_BINDING(b, s)
#endif

SPRIG_VK_BINDING(0, 0) cbuffer SprigFxGlobals : register(b0, space0) { Globals sprig_fx_globals_record; }

Globals sprig_fx_globals() { return sprig_fx_globals_record; }

Vary vs(uint vi : SV_VertexID, Inst i)
{
    Vary v = sprig_fx_vertex(vi, i);
#ifdef SPRIG_CLIP_Y_DOWN
    v.pos.y = -v.pos.y;
#endif
    return v;
}

float4 fs(Vary v) : SV_Target0
{
    return sprig_fx_fragment(v);
}
