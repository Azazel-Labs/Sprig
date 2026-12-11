// The host's own triangle. Mode 0 is the backdrop, 1 is hard rasterization, 2 is analytic edge AA.
// AA draws a padded quad so fragments outside the triangle can contribute coverage. Blending is premultiplied.
struct FRootConstants { uint64_t Args; uint64_t SceneRoot; uint64_t SceneData; uint64_t Instances; uint64_t Lights; };
[[vk::push_constant]] FRootConstants Root;
struct FSceneArgs { float Time; float Aspect; uint Mode; float AA; float Width; float Height; float Pad0; float Pad1; };
struct FVertexOut { float4 Position : SV_Position; float3 Color : COLOR; float2 Local : TEXCOORD0; };

float2 TrianglePoint(uint i, FSceneArgs* a)
{
    float angle = a->Time + float(i) * 2.0943951;
    return float2(sin(angle) / a->Aspect, -cos(angle)) * 0.75;
}

float Cross2(float2 a, float2 b) { return a.x * b.y - a.y * b.x; }

[shader("vertex")]
FVertexOut VSMain(uint VertexID : SV_VulkanVertexID)
{
    FSceneArgs* a = (FSceneArgs*)Root.Args;
    FVertexOut o;
    float2 corner = float2(float(VertexID & 1u), float(VertexID >> 1u));
    float2 p = corner * 2.0 - 1.0;
    o.Color = lerp(float3(0.05, 0.08, 0.14), float3(0.16, 0.05, 0.20), corner.y);
    if (a->Mode == 1u)
    {
        p = TrianglePoint(VertexID, a);
        float3 colors[3] = { float3(1.0, 0.25, 0.3), float3(0.3, 1.0, 0.45), float3(0.3, 0.45, 1.0) };
        o.Color = colors[min(VertexID, 2u)];
    }
    else if (a->Mode == 2u)
    {
        float2 p0 = TrianglePoint(0u, a), p1 = TrianglePoint(1u, a), p2 = TrianglePoint(2u, a);
        float2 padding = 2.0 * a->AA / float2(a->Width, a->Height);
        p = lerp(min(p0, min(p1, p2)) - padding, max(p0, max(p1, p2)) + padding, corner);
    }
    o.Position = float4(p, 0.5, 1.0);
    o.Local = (p + 1.0) * 0.5 * float2(a->Width, a->Height);
    return o;
}

[shader("fragment")]
float4 PSMain(FVertexOut input) : SV_Target
{
    FSceneArgs* a = (FSceneArgs*)Root.Args;
    if (a->Mode != 2u) return float4(input.Color, 1.0);
    float2 size = float2(a->Width, a->Height);
    float2 p0 = (TrianglePoint(0u,a)+1.0)*0.5*size;
    float2 p1 = (TrianglePoint(1u,a)+1.0)*0.5*size;
    float2 p2 = (TrianglePoint(2u,a)+1.0)*0.5*size;
    float area = Cross2(p1-p0,p2-p0);
    float3 bary = float3(Cross2(p1-input.Local,p2-input.Local),
                        Cross2(p2-input.Local,p0-input.Local),
                        Cross2(p0-input.Local,p1-input.Local)) / area;
    // Signed perpendicular distances in target pixels. AA is the full transition width in pixels,
    // independent of viewport origin, aspect, UI scale, or whether the canvas is rendered in a layer.
    float3 distances = bary * abs(area) / float3(length(p2-p1),length(p0-p2),length(p1-p0));
    float coverage = saturate(min(distances.x,min(distances.y,distances.z))/max(a->AA,0.01)+0.5);
    float3 weights = max(bary,0.0);
    weights /= max(weights.x+weights.y+weights.z,0.00001);
    float3 color = weights.x*float3(1.0,0.25,0.3) + weights.y*float3(0.3,1.0,0.45) + weights.z*float3(0.3,0.45,1.0);
    return float4(color*coverage,coverage);
}
