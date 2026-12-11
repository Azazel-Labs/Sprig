// Append to sprig_fx_shader_hlsl(): Sprig's effect math, bound to Lumina's device addresses.
// Separate from paint because its records, uniforms and six-vertex triangle-list topology differ.
struct FRootConstants
{
    uint64_t Args;
    uint64_t SceneRoot;
    uint64_t SceneData;
    uint64_t Instances;
    uint64_t Lights;
};
[[vk::push_constant]] FRootConstants Root;

struct FSprigFxArgs { uint64_t Instances; uint64_t Globals; };
FSprigFxArgs* Args() { return (FSprigFxArgs*)Root.Args; }
Globals sprig_fx_globals() { return *((Globals*)Args().Globals); }

[shader("vertex")]
Vary vs(uint vi : SV_VulkanVertexID, uint ii : SV_VulkanInstanceID)
{
    // InstanceID includes firstInstance, so effects later in the buffer address their own shapes.
    Inst inst = ((Inst*)Args().Instances)[ii];
    Vary v = sprig_fx_vertex(vi, inst);
    v.pos.y = -v.pos.y;
    return v;
}

[shader("fragment")]
float4 fs(Vary v) : SV_Target0 { return sprig_fx_fragment(v); }
