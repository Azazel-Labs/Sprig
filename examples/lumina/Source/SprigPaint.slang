// Sprig's paint shader for Lumina: the bindings. The math is Sprig's own, from the C API: SprigDemo.cpp compiles
// sprig_shader_hlsl() (sprig_paint.hlsl, naga's translation of paint.wgsl) followed by this file. The math reads
// records through the sprig_* functions it declares; this file defines them in Lumina's binding model, which has
// no vertex buffers or bind groups. Every draw gets one block of root data (FSprigArgs) through the push constant,
// which holds device addresses of Sprig's buffers and bindless heap slots of its textures.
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
    uint64_t Instances;   // SPRIG_BUFFER_INSTANCES: SprigInstance, 32 bytes each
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

// An instance as SPRIG_BUFFER_INSTANCES holds it; its color is in SPRIG_BUFFER_COLORS.
struct FSprigInstance
{
    float4 Rect;
    uint4 Head;
};

Globals sprig_globals() { return *((Globals*)Args().Globals); }
Clip sprig_clip(uint i) { return ((Clip*)Args().Clips)[i]; }
Stop sprig_stop(uint i) { return ((Stop*)Args().Stops)[i]; }
Xform sprig_xform(uint i) { return ((Xform*)Args().Xforms)[i]; }
Cold sprig_cold(uint i) { return ((Cold*)Args().Colds)[i]; }
float sprig_atlas(int2 p) { return TextureHeap[Args().Atlas].Load(int3(p, 0)).r; }
float4 sprig_image(int2 p) { return TextureHeap[Args().Images].Load(int3(p, 0)); }
float4 sprig_layer(int2 p) { return TextureHeap[Args().Layer].Load(int3(p, 0)); }
float4 sprig_mask_layer(int2 p) { return TextureHeap[Args().MaskLayer].Load(int3(p, 0)); }

[shader("vertex")]
Varyings vs(uint vi : SV_VulkanVertexID, uint ii : SV_VulkanInstanceID)
{
    FSprigInstance Record = ((FSprigInstance*)Args().Instances)[ii];
    Instance inst;
    inst.rect = Record.Rect;
    inst.head = Record.Head;
    inst.color = ((uint*)Args().Colors)[ii];
    Varyings v = sprig_vertex(vi, inst);
    // Sprig's clip space has +y up; Vulkan's has +y down.
    v.position.y = -v.position.y;
    return v;
}

[shader("fragment")]
float4 fs(Varyings v) : SV_Target0
{
    return sprig_fragment(v);
}
