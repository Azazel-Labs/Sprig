// Sprig in Lumina: an HTML/CSS page laid out and animated by Sprig, drawn by Lumina's renderer.
//
// Sprig's C API (sprig.h) hands a backend draw data: nine buffers of records, a mask atlas, an image atlas, layer
// targets and a list of passes. This host is that backend, written against Lumina's RHI: the buffers are RHI::Malloc
// memory reached by device address, the textures sit in Lumina's bindless heap, and every draw takes one root block
// (FSprigArgs) naming them. Paint and effects use Sprig's shared math with SprigPaint.slang/SprigFx.slang bindings.
// Lumina's own drawing goes under the page (a backdrop and a spinning triangle) and inside it (the page's
// <canvas>), between Sprig's passes.
//
//   SprigDemo-Editor-Development.exe            the window
//   SprigDemo-Editor-Development.exe -selftest  renders two fixed times offscreen, compares with Sprig's CPU
//                                               renderer, writes sprig-gpu.ppm, sprig-cpu.ppm and sprig-shot.ppm,
//                                               and exits non-zero if they differ

#include "Core/Application/ApplicationGlobalState.h"
#include "Core/CommandLine/CommandLine.h"
#include "Core/Templates/LuminaTemplate.h"
#include "Core/Windows/Window.h"
#include "Core/Windows/WindowInput.h"
#include "Core/Windows/WindowTypes.h"
#include "Log/Log.h"
#include "Memory/Memory.h"
#include "Renderer/RHI.h"
#include "Renderer/RHICore.h"
#include "Renderer/SwapchainTarget.h"
#include "Renderer/ShaderCompiler.h"
#include "TaskSystem/TaskSystem.h"

#include <sprig.h>
#include "SceneReference.h"
#include "CustomEffect.h"

#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>
#include <unordered_map>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <Windows.h>

using namespace Lumina;
using RHI::GPUPtr;

namespace
{
    // One draw's root block, as SprigPaint.slang's FSprigArgs reads it.
    struct FSprigArgs
    {
        GPUPtr Instances = 0;
        GPUPtr Colors    = 0;
        GPUPtr Colds     = 0;
        GPUPtr Clips     = 0;
        GPUPtr Stops     = 0;
        GPUPtr Xforms    = 0;
        GPUPtr Globals   = 0;
        uint32 Atlas     = 0;
        uint32 Images    = 0;
        uint32 Layer     = 0;
        uint32 MaskLayer = 0;
    };
    static_assert(sizeof(FSprigArgs) == 72, "FSprigArgs matches the shader");

    struct FSprigFxArgs { GPUPtr Instances; GPUPtr Globals; };
    static_assert(sizeof(FSprigFxArgs) == 16, "FSprigFxArgs matches SprigFx.slang");

    // Lumina's own content: a backdrop quad (Mode 0) and a spinning triangle (Mode 1).
    struct FSceneArgs
    {
        float  Time   = 0.0f;
        float  Aspect = 1.0f;
        uint32 Mode   = 0;
        float  AA     = 1.0f;
        float  Width  = 1.0f;
        float  Height = 1.0f;
        float  Pad0   = 0.0f;
        float  Pad1   = 0.0f;
    };
    static_assert(sizeof(FSceneArgs) == 32, "FSceneArgs matches Scene.slang");

    constexpr const char* kPage = R"HTML(<!doctype html>
<html>
<head>
<style>
html, body { background: transparent; margin: 0; }
body { font-family: sans-serif; color: #e8ecf4; padding: 28px; display: flex; flex-wrap: wrap; gap: 24px; align-items: flex-start; }
.panel {
  width: 440px; flex-shrink: 0; padding: 20px; border-radius: 16px;
  background: rgba(18, 22, 34, 0.86);
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.6);
}
h1 { margin: 0 0 2px 0; font-size: 26px; }
.sub { color: #9aa4b8; font-size: 14px; margin-bottom: 12px; }
#view { display: block; width: 400px; height: 190px; border-radius: 14px; border: 2px solid #4f7cff; }
.row { display: flex; align-items: center; margin-top: 12px; }
.row > * { margin-right: 10px; }
button {
  padding: 8px 16px; border-radius: 8px; border: none; color: white; font-size: 14px;
  background-color: #3d63f0; transition: background-color 0.25s;
}
button:hover { background-color: #6b8cff; }
input {
  flex-grow: 1; padding: 7px 9px; border-radius: 8px; font-size: 14px;
  border: 1px solid #39425a; background-color: #0e121c; color: #e8ecf4;
}
.spinner {
  width: 30px; height: 30px; border-radius: 50%;
  background: conic-gradient(#4f7cff, #ff5fa2, #ffd166, #4f7cff);
  animation: spin 1.4s linear infinite;
}
@keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
.chip { padding: 4px 10px; border-radius: 999px; font-size: 12px; }
.a { background: linear-gradient(90deg, #ff5fa2, #ffd166); color: #1a1020; }
.b { background: radial-gradient(circle, #6be3c7, #2a8f7a); color: #08201a; }
.c { border: 2px dashed #ffd166; }
.fade { opacity: 0.55; isolation: isolate; }
.d { background: #ffd166; color: #1a1020; filter: drop-shadow(0 3px 3px rgba(0, 0, 0, 0.8)); }
.e { background: linear-gradient(90deg, #ff5fa2, #6be3c7); color: #1a1020; filter: blur(1px) hue-rotate(120deg); }
.chips { position: relative; }
.glass {
  position: absolute; right: 0; top: -6px; width: 96px; height: 34px; border-radius: 12px;
  background: rgba(255, 255, 255, 0.12); border: 1px solid rgba(255, 255, 255, 0.35);
  backdrop-filter: blur(3px) saturate(1.6);
}
.list {
  height: 84px; overflow: auto; margin-top: 12px; border-radius: 10px; background-color: #0b0f17;
  mask-image: linear-gradient(to bottom, black 65%, transparent);
}
.list div { padding: 4px 10px; font-size: 13px; border-bottom: 1px solid #1c2232; }
#sidebar { width: 300px; flex-shrink: 0; }
#tools { width: 300px; }
.effects { margin-top: 24px; padding: 12px; background: #141c30; }
.fx { width: 230px; height: 80px; effect: orbit; --orbit-color: #72dfef; --orbit-radius: 7px; }
.fxclip { width: 260px; height: 76px; overflow: hidden; border-radius: 14px; margin-top: 10px; filter: blur(0.5px); }
.fxlayer { opacity: 0.65; margin-left: -18px; --orbit-color: #ffcc66; }
#go { effect: lightning; --lightning-reach: 3px; --lightning-glow: 3px; --lightning-arcs: 2; --lightning-strikes: 0; }
#status { margin-top: 10px; font-size: 13px; color: #6be3c7; }
</style>
</head>
<body>
<div class="panel">
  <h1>Sprig in Lumina</h1>
  <div class="sub">HTML and CSS by Sprig, pixels by Lumina's renderer. The triangle is Lumina's, drawn inside the page.</div>
  <canvas id="view"></canvas>
  <div class="row">
    <button id="go">Press me</button>
    <input id="name" value="Type here">
    <div class="spinner"></div>
  </div>
  <div class="row chips">
    <span class="chip a">linear</span>
    <span class="chip b">radial</span>
    <span class="chip c">dashed</span>
    <span class="chip a fade">layer</span>
    <span class="chip d">shadow</span>
    <span class="chip e">filter</span>
    <div class="glass"></div>
  </div>
  <div class="list">
    <div>Scroll this list with the wheel</div>
    <div>Its bottom fades: a mask layer</div>
    <div>Clipped to rounded corners</div>
    <div>Every row is Sprig instances</div>
    <div>Drawn with one Slang pipeline</div>
    <div>Through Lumina's bindless heap</div>
    <div>And device addresses</div>
  </div>
  <div id="status">Not pressed yet</div>
</div>
<div id="sidebar">
  <div id="tools"></div>
  <div class="effects">
    <div>Custom C++ effect</div>
    <div id="host-effect" class="fx"></div>
    <div class="fxclip"><div class="fx fxlayer"></div></div>
    <div>Clipping + filtered opacity layer</div>
    <div>Engine render target as an image</div>
    <img src="engine://preview" style="width:192px;height:144px;border-radius:14px;opacity:0.85">
  </div>
</div>
</body>
</html>
)HTML";

    void Check(bool bOk, const char* What)
    {
        if (!bOk)
        {
            const SprigStr Error = sprig_last_error();
            std::fprintf(stderr, "FAILED: %s: %.*s\n", What, (int)Error.len, Error.ptr ? Error.ptr : "");
            std::exit(1);
        }
    }

    void CheckStatus(SprigStatus Status, const char* What)
    {
        Check(Status == SPRIG_OK, What);
    }

    std::string ExeDirectory()
    {
        char Path[MAX_PATH] = {};
        const DWORD Length = GetModuleFileNameA(nullptr, Path, MAX_PATH);
        std::string Dir(Path, Length);
        const size_t Slash = Dir.find_last_of("\\/");
        return Slash == std::string::npos ? std::string(".") : Dir.substr(0, Slash);
    }

    std::string ReadText(const std::string& Path)
    {
        std::ifstream File(Path, std::ios::binary);
        std::stringstream Text;
        Text << File.rdbuf();
        return Text.str();
    }

    TVector<uint32> CompileSpirv(const std::string& Source, const char* EntryPoint, const char* DebugName)
    {
        TVector<uint32> Spirv;

        FShaderCompileOptions Options;
        Options.DebugName = DebugName;
        Options.EntryPoint = EntryPoint;
        Options.bGenerateReflectionData = false;

        Global::GShaderCompiler->CompilerShaderRaw(FString(Source.c_str()), Options,
            [&Spirv](FShaderHeader Header) { Spirv = Move(Header.Binaries); });
        Global::GShaderCompiler->Flush();

        if (Spirv.IsEmpty())
        {
            std::fprintf(stderr, "Failed to compile '%s'.\n", DebugName);
        }
        return Spirv;
    }

    RHI::FShaderSource ShaderSource(const TVector<uint32>& Spirv, const char* EntryPoint)
    {
        return RHI::FShaderSource
        {
            .Source     = TSpan<const std::byte>(reinterpret_cast<const std::byte*>(Spirv.GetData()),
                                                 Spirv.Num() * sizeof(uint32)),
            .EntryPoint = EntryPoint,
        };
    }

    // A vertex and a fragment program, compiled once, made into a pipeline per color format on demand.
    class FPipelineSet
    {
    public:
        bool Compile(const std::string& Source, const char* Vertex, const char* Fragment, const char* Name,
                     bool bPremultipliedBlend, RHI::ETopology InTopology = RHI::ETopology::TriangleStrip)
        {
            VertexEntry = Vertex;
            FragmentEntry = Fragment;
            bBlend = bPremultipliedBlend;
            Topology = InTopology;
            DebugName = Name;
            const std::string VertexName = std::string(Name) + ".Vertex";
            const std::string FragmentName = std::string(Name) + ".Fragment";
            VertexSpirv = CompileSpirv(Source, Vertex, VertexName.c_str());
            FragmentSpirv = CompileSpirv(Source, Fragment, FragmentName.c_str());
            return !VertexSpirv.IsEmpty() && !FragmentSpirv.IsEmpty();
        }

        RHI::FPipelineH For(EFormat Format)
        {
            for (const FEntry& Entry : Entries)
            {
                if (Entry.Format == Format)
                {
                    return Entry.Pipeline;
                }
            }
            RHI::FColorTarget ColorTarget { .Format = Format };
            if (bBlend)
            {
                // Premultiplied alpha over what's there, as every Sprig backend draws.
                ColorTarget.Blend = RHI::FBlendDesc
                {
                    .bBlendEnable   = true,
                    .ColorOp        = RHI::EBlend::Add,
                    .SrcColorFactor = RHI::EFactor::One,
                    .DstColorFactor = RHI::EFactor::OneMinusSrcAlpha,
                    .AlphaOp        = RHI::EBlend::Add,
                    .SrcAlphaFactor = RHI::EFactor::One,
                    .DstAlphaFactor = RHI::EFactor::OneMinusSrcAlpha,
                };
            }
            RHI::FRasterDesc Raster;
            Raster.Topology = Topology;
            Raster.ColorTargets = TSpan<const RHI::FColorTarget>(&ColorTarget, 1);
            Raster.DebugName = DebugName;
            const RHI::FPipelineH Pipeline = RHI::CreateGraphicsPipeline(
                ShaderSource(VertexSpirv, VertexEntry), ShaderSource(FragmentSpirv, FragmentEntry), Raster);
            Entries.push_back({ Format, Pipeline });
            return Pipeline;
        }

        void Shutdown()
        {
            for (const FEntry& Entry : Entries)
            {
                if (RHI::IsValid(Entry.Pipeline))
                {
                    RHI::Retire(Entry.Pipeline);
                }
            }
            Entries.clear();
        }

    private:
        struct FEntry
        {
            EFormat         Format;
            RHI::FPipelineH Pipeline;
        };

        TVector<uint32>     VertexSpirv;
        TVector<uint32>     FragmentSpirv;
        const char*         VertexEntry = "";
        const char*         FragmentEntry = "";
        const char*         DebugName = "";
        bool                bBlend = false;
        RHI::ETopology      Topology = RHI::ETopology::TriangleStrip;
        std::vector<FEntry> Entries;
    };

    void BeginPass(RHI::FCmdListH CL, RHI::FTextureH Target, uint32 Width, uint32 Height, RHI::ELoadOp Load,
                   const float Clear[4])
    {
        RHI::FRenderAttachment Color
        {
            .Texture = Target,
            .LoadOp  = Load,
            .StoreOp = RHI::EStoreOp::Store,
        };
        for (int Channel = 0; Channel < 4; ++Channel)
        {
            Color.Color[Channel] = Clear ? Clear[Channel] : 0.0f;
        }
        const RHI::FRenderPassDesc Pass
        {
            .ColorAttachments = TSpan<const RHI::FRenderAttachment>(&Color, 1),
            .RenderArea       = FUIntVector2(Width, Height),
        };
        const RHI::FRect Whole { 0, (int)Width, 0, (int)Height };
        RHI::CmdBeginRenderPass(CL, Pass);
        RHI::CmdSetDepthStencil(CL, RHI::FDepthStencilDesc{});
        RHI::CmdSetCullMode(CL, RHI::ECullMode::None);
        RHI::CmdSetFrontFace(CL, RHI::EFrontFace::CCW);
        RHI::CmdSetViewport(CL, Whole);
        RHI::CmdSetScissor(CL, Whole);
    }

    // Lumina's own drawing, in a rectangle of a target: what a game would render.
    class FScene
    {
    public:
        FPipelineSet Pipelines;
        bool Antialias = true;
        float AAWidth = 1.0f;

        // Draws inside an open render pass: the backdrop, then the triangle.
        void Draw(RHI::FCmdListH CL, EFormat Format, float Time, const RHI::FRect& Viewport,
                  const RHI::FRect& Scissor, bool bTriangle)
        {
            RHI::CmdSetViewport(CL, Viewport);
            RHI::CmdSetScissor(CL, Scissor);
            RHI::CmdSetPipeline(CL, Pipelines.For(Format));
            const float Width = float(std::max(Viewport.MaxX - Viewport.MinX, 1));
            const float Height = float(std::max(Viewport.MaxY - Viewport.MinY, 1));
            const float Aspect = Width / Height;
            RHI::CmdDraw(CL, RHI::CopyTransient(FSceneArgs{ Time, Aspect, 0, AAWidth, Width, Height }), 4, 1, 0, 0);
            if (bTriangle)
            {
                RHI::CmdDraw(CL, RHI::CopyTransient(FSceneArgs{ Time, Aspect, Antialias ? 2u : 1u, AAWidth, Width, Height }), Antialias ? 4 : 3, 1, 0, 0);
            }
        }
    };

    // A second front end on the same document: plain C ABI calls, with the markup panel left intact.
    void BuildToolControls(SprigUi* UI, void* Data)
    {
        FScene& Scene = *static_cast<FScene*>(Data);
        sprig_ui_text(UI, SprigStr{ "Host triangle drawing", SPRIG_NUL });
        sprig_ui_checkbox(UI, SprigStr{ "Antialias edges", SPRIG_NUL }, &Scene.Antialias);
        sprig_ui_slider(UI, SprigStr{ "AA width (pixels)", SPRIG_NUL }, &Scene.AAWidth, 0.5f, 2.0f);
        sprig_ui_text(UI, SprigStr{ "Markup and immediate UI share this page.", SPRIG_NUL });
    }

    void BuildTools(SprigUi* UI, void* Data)
    {
        sprig_ui_panel(UI, SprigStr{ "Drawing controls", SPRIG_NUL }, BuildToolControls, Data);
    }

    struct FTexture
    {
        RHI::FTextureH Texture;
        uint32         Slot   = 0;
        uint32         Width  = 0;
        uint32         Height = 0;
    };

    FTexture MakeTexture(uint32 Width, uint32 Height, EFormat Format, RHI::EImageUsageFlags Usage, const char* Name)
    {
        FTexture Out;
        RHI::FTextureDesc Desc;
        Desc.Type = RHI::ETextureType::Tex2D;
        Desc.Dimension = FUIntVector3(Width, Height, 1);
        Desc.Format = Format;
        Desc.Usage = Usage;
        Out.Texture = RHI::CreateTexture(Desc);
        RHI::SetDebugName(Out.Texture, Name);
        Out.Slot = RHI::HeapWriteTexture(RHI::GetGlobalHeap(), Out.Texture);
        Out.Width = Width;
        Out.Height = Height;
        return Out;
    }

    void FreeTexture(FTexture& Texture)
    {
        if (RHI::IsValid(Texture.Texture))
        {
            RHI::RetireSampledSlot(Texture.Slot);
            RHI::Retire(Texture.Texture);
        }
        Texture = FTexture{};
    }

    // Sprig's backend half, on Lumina's RHI.
    class FSprigBackend
    {
    public:
        FPipelineSet Paint;
        FPipelineSet Effects;
        uint32 RootEffects = 0;
        uint32 LayerEffects = 0;
        uint32 TextureDraws = 0;
        // Borrowed bindless slots. The engine owns and synchronizes the textures.
        std::unordered_map<uint64, uint32> TextureSources;

        // The host's drawing for a <canvas>, called between Sprig's render passes with none open.
        using FHostDraw = void (*)(void* User, RHI::FCmdListH CL, RHI::FTextureH Target, EFormat Format,
                                   const SprigHostPlace& Place);

        void Shutdown()
        {
            for (RHI::FGPUAllocation& Buffer : Buffers)
            {
                if (Buffer)
                {
                    RHI::Retire(Buffer);
                }
                Buffer = {};
            }
            FreeTexture(Atlas);
            FreeTexture(Images);
            FreeTexture(Empty);
            for (FTexture& Target : Targets)
            {
                FreeTexture(Target);
            }
            Targets.clear();
            Paint.Shutdown();
            Effects.Shutdown();
        }

        // Steps 1 to 3 of the contract: buffers and atlases big enough, the writes copied, a texture per target.
        // Returns the bytes uploaded.
        uint64 Upload(RHI::FCmdListH CL, SprigCore* Core)
        {
            // Last frame's draws may still be reading what this frame overwrites.
            RHI::CmdBarrier(CL, RHI::EStageFlags::AllCommands, RHI::EAccessFlags::Any,
                            RHI::EStageFlags::Transfer, RHI::EAccessFlags::TransferWrite);
            bool bCleared = false;
            const float Zero[4] = { 0.0f, 0.0f, 0.0f, 0.0f };

            if (!RHI::IsValid(Empty.Texture))
            {
                Empty = MakeTexture(1, 1, EFormat::RGBA8_UNORM,
                                    RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::TransferDst, "Sprig empty");
                RHI::CmdClearTexture(CL, Empty.Texture, Zero);
                bCleared = true;
            }

            for (uint32 B = 0; B < SPRIG_BUFFER_COUNT; ++B)
            {
                const uint64 Need = std::max<uint64>(sprig_core_capacity(Core, B), 256);
                if (Need > Buffers[B].Size)
                {
                    // Sprig writes a grown buffer whole again, so the old contents needn't move.
                    if (Buffers[B])
                    {
                        RHI::Retire(Buffers[B]);
                    }
                    Buffers[B] = RHI::Malloc(Need, RHI::EMemoryType::GPUOnly);
                }
            }

            // A new atlas starts empty; Sprig sends every mask again.
            const uint32 Side = std::max<uint32>(sprig_core_atlas_size(Core), 1);
            if (Atlas.Width != Side)
            {
                FreeTexture(Atlas);
                Atlas = MakeTexture(Side, Side, EFormat::R8_UNORM,
                                    RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::TransferDst, "Sprig atlas");
                RHI::CmdClearTexture(CL, Atlas.Texture, Zero);
                bCleared = true;
            }

            size_t MaskCount = 0;
            const SprigAtlasWrite* Masks = sprig_core_atlas_writes(Core, &MaskCount);
            size_t ImageCount = 0;
            const SprigAtlasWrite* ImageWrites = sprig_core_image_writes(Core, &ImageCount);
            const uint32 ImageSide = sprig_core_image_atlas_size(Core);
            if ((ImageCount > 0 || !RHI::IsValid(Images.Texture)) && Images.Width != std::max<uint32>(ImageSide, 1))
            {
                FreeTexture(Images);
                Images = MakeTexture(std::max<uint32>(ImageSide, 1), std::max<uint32>(ImageSide, 1), EFormat::RGBA8_UNORM,
                                     RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::TransferDst, "Sprig images");
                RHI::CmdClearTexture(CL, Images.Texture, Zero);
                bCleared = true;
            }
            if (bCleared)
            {
                RHI::Barriers::TransferToTransfer(CL);
            }

            size_t WriteCount = 0;
            const SprigBufferWrite* Writes = sprig_core_writes(Core, &WriteCount);

            // Everything staged in one block of the frame's transient memory, or a buffer of its own when big.
            uint64 Total = 0;
            for (size_t I = 0; I < WriteCount; ++I)
            {
                Total += (Writes[I].len + 15) & ~uint64(15);
            }
            for (size_t I = 0; I < MaskCount; ++I)
            {
                Total += (Masks[I].len + 15) & ~uint64(15);
            }
            for (size_t I = 0; I < ImageCount; ++I)
            {
                Total += (ImageWrites[I].len + 15) & ~uint64(15);
            }

            if (Total > 0)
            {
                std::byte* Cpu = nullptr;
                GPUPtr Gpu = 0;
                RHI::FGPUAllocation Staging;
                if (Total <= kTransientLimit)
                {
                    const RHI::FTransientAlloc Alloc = RHI::AllocTransient(Total, 16);
                    Cpu = static_cast<std::byte*>(Alloc.Cpu);
                    Gpu = Alloc.Gpu;
                }
                else
                {
                    Staging = RHI::Malloc(Total, 16, RHI::EMemoryType::CPUWrite);
                    Cpu = Staging.Cpu;
                    Gpu = Staging.Gpu;
                }

                uint64 At = 0;
                std::vector<RHI::FBufferCopy> Copies;
                Copies.reserve(WriteCount);
                for (size_t I = 0; I < WriteCount; ++I)
                {
                    const SprigBufferWrite& W = Writes[I];
                    std::memcpy(Cpu + At, W.data, W.len);
                    Copies.emplace_back(Buffers[W.buffer].Sub(W.offset, W.len), RHI::FGPURange{ Gpu + At, W.len });
                    At += (W.len + 15) & ~uint64(15);
                }
                if (!Copies.empty())
                {
                    RHI::CmdMemcpyBatch(CL, TSpan<const RHI::FBufferCopy>(Copies.data(), (int32)Copies.size()));
                }
                auto CopyTexels = [&](const SprigAtlasWrite* List, size_t Count, const FTexture& Dest)
                {
                    for (size_t I = 0; I < Count; ++I)
                    {
                        const SprigAtlasWrite& W = List[I];
                        std::memcpy(Cpu + At, W.pixels, W.len);
                        RHI::FTextureSlice Slice;
                        Slice.Offset = FUIntVector3(W.x, W.y, 0);
                        Slice.Extent = FUIntVector3(W.width, W.height, 1);
                        RHI::CmdCopyMemoryToTexture(CL, RHI::FGPURange{ Gpu + At, W.len }, W.width, Dest.Texture, Slice);
                        At += (W.len + 15) & ~uint64(15);
                    }
                };
                CopyTexels(Masks, MaskCount, Atlas);
                CopyTexels(ImageWrites, ImageCount, Images);

                if (Staging)
                {
                    RHI::Retire(Staging);
                }
            }
            CheckStatus(sprig_core_clear_writes(Core), "clear the writes");

            // Step 3: a texture for each layer target, of its size.
            size_t TargetCount = 0;
            const SprigSize* Sizes = sprig_core_targets(Core, &TargetCount);
            for (size_t T = TargetCount; T < Targets.size(); ++T)
            {
                FreeTexture(Targets[T]);
            }
            Targets.resize(TargetCount);
            for (size_t T = 0; T < TargetCount; ++T)
            {
                const uint32 W = std::max<uint32>(Sizes[T].width, 1);
                const uint32 H = std::max<uint32>(Sizes[T].height, 1);
                if (Targets[T].Width != W || Targets[T].Height != H)
                {
                    FreeTexture(Targets[T]);
                    // Copies in and out too, for backdrop filters.
                    Targets[T] = MakeTexture(W, H, EFormat::RGBA8_UNORM,
                                             RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::ColorAttachment |
                                                 RHI::EImageUsageFlags::TransferSrc | RHI::EImageUsageFlags::TransferDst,
                                             "Sprig layer");
                }
            }

            RHI::CmdBarrier(CL, RHI::EStageFlags::Transfer, RHI::EAccessFlags::TransferWrite,
                            RHI::EStageFlags::VertexShader | RHI::EStageFlags::PixelShader, RHI::EAccessFlags::ShaderRead);
            return Total;
        }

        // Step 4: the targets from the last to the first, then the root. `bOverlay` keeps what the root has (the
        // engine's frame) and draws over it, where the contract clears it to the canvas color.
        void Draw(RHI::FCmdListH CL, SprigCore* Core, SprigDocument* Doc, RHI::FTextureH Root, EFormat RootFormat,
                  uint32 RootWidth, uint32 RootHeight, bool bOverlay, FHostDraw Host, void* User)
        {
            if (!sprig_core_is_prepared(Core))
            {
                return;
            }
            const uint32 PassCount = sprig_core_pass_count(Core);
            RootEffects = LayerEffects = 0;
            TextureDraws = 0;

            for (size_t T = Targets.size() + 1; T-- > 0;)
            {
                const bool bRoot = T == 0;
                const RHI::FTextureH Target = bRoot ? Root : Targets[T - 1].Texture;
                const EFormat Format = bRoot ? RootFormat : EFormat::RGBA8_UNORM;
                const uint32 Width = bRoot ? RootWidth : Targets[T - 1].Width;
                const uint32 Height = bRoot ? RootHeight : Targets[T - 1].Height;
                const RHI::FPipelineH Pipeline = Paint.For(Format);

                bool bOpen = false;
                // Over the engine's frame, the root is loaded; else, as every layer, cleared to transparent. The
                // page's canvas color, when it has one, is an instance of pass 0.
                RHI::ELoadOp Load = (bRoot && bOverlay) ? RHI::ELoadOp::Load : RHI::ELoadOp::Clear;
                const float* Clear = nullptr;
                RHI::FRect Scissor { 0, (int)Width, 0, (int)Height };
                GPUPtr Globals = 0;

                auto Open = [&]
                {
                    if (!bOpen)
                    {
                        BeginPass(CL, Target, Width, Height, Load, Clear);
                        RHI::CmdSetScissor(CL, Scissor);
                        RHI::CmdSetPipeline(CL, Pipeline);
                        Load = RHI::ELoadOp::Load;
                        bOpen = true;
                    }
                };
                auto Close = [&]
                {
                    if (bOpen)
                    {
                        RHI::CmdEndRenderPass(CL);
                        bOpen = false;
                    }
                };
                auto Args = [&](uint32 Layer, uint32 MaskLayer, uint32 Image = UINT32_MAX)
                {
                    FSprigArgs A;
                    A.Instances = Buffers[SPRIG_BUFFER_INSTANCES].Gpu;
                    A.Colors = Buffers[SPRIG_BUFFER_COLORS].Gpu;
                    A.Colds = Buffers[SPRIG_BUFFER_COLDS].Gpu;
                    A.Clips = Buffers[SPRIG_BUFFER_CLIPS].Gpu;
                    A.Stops = Buffers[SPRIG_BUFFER_STOPS].Gpu;
                    A.Xforms = Buffers[SPRIG_BUFFER_XFORMS].Gpu;
                    A.Globals = Globals;
                    A.Atlas = Atlas.Slot;
                    A.Images = Image == UINT32_MAX ? Images.Slot : Image;
                    A.Layer = Layer;
                    A.MaskLayer = MaskLayer;
                    return RHI::CopyTransient(A);
                };
                auto PassTexture = [&](uint32 Pass, uint32& Slot) -> bool
                {
                    if (Pass == SPRIG_NO_PASS)
                    {
                        return false;
                    }
                    SprigPass Child;
                    CheckStatus(sprig_core_pass(Core, Pass, &Child), "read a pass");
                    if (!Child.composited || Child.target == 0 || Child.target > Targets.size())
                    {
                        return false;
                    }
                    Slot = Targets[Child.target - 1].Slot;
                    return true;
                };

                // A backdrop's passes: each a render pass of its own into its own texture, cleared, drawing the
                // passes before it (the copy first).
                auto DrawLate = [&](uint32 Q)
                {
                    SprigPass Late;
                    CheckStatus(sprig_core_pass(Core, Q, &Late), "read a backdrop's pass");
                    if (Late.target == 0 || Late.target > Targets.size())
                    {
                        return;
                    }
                    const FTexture& Into = Targets[Late.target - 1];
                    BeginPass(CL, Into.Texture, Into.Width, Into.Height, RHI::ELoadOp::Clear, nullptr);
                    RHI::CmdSetScissor(CL, RHI::FRect{ (int)Late.offset[0], (int)(Late.offset[0] + Late.size[0]),
                                                       (int)Late.offset[1], (int)(Late.offset[1] + Late.size[1]) });
                    RHI::CmdSetPipeline(CL, Paint.For(EFormat::RGBA8_UNORM));
                    const GPUPtr Was = Globals;
                    Globals = Buffers[SPRIG_BUFFER_GLOBALS].Gpu + Late.globals_offset;
                    size_t LateCount = 0;
                    const SprigPassItem* LateItems = sprig_core_pass_items(Core, Q, &LateCount);
                    for (size_t I = 0; I < LateCount; ++I)
                    {
                        const SprigPassItem& Item = LateItems[I];
                        uint32 Layer = 0;
                        if (Item.kind == SPRIG_ITEM_INSTANCES && Item.end > Item.first)
                        {
                            RHI::CmdDraw(CL, Args(Empty.Slot, Empty.Slot), 4, Item.end - Item.first, 0, Item.first);
                        }
                        else if (Item.kind == SPRIG_ITEM_LAYER && PassTexture(Item.pass, Layer))
                        {
                            RHI::CmdDraw(CL, Args(Layer, Empty.Slot), 4, 1, 0, Item.first);
                        }
                    }
                    Globals = Was;
                    RHI::CmdEndRenderPass(CL);
                    RHI::Barriers::RasterToRead(CL);
                };

                // The root is cleared even with nothing on it.
                if (bRoot)
                {
                    Open();
                }

                for (uint32 P = PassCount; P-- > 0;)
                {
                    SprigPass Pass;
                    CheckStatus(sprig_core_pass(Core, P, &Pass), "read a pass");
                    // A backdrop's passes (composited 2) are drawn by its item.
                    const bool bDrawn = P == 0 ? bRoot : (!bRoot && Pass.composited == 1 && Pass.target == T);
                    if (!bDrawn)
                    {
                        continue;
                    }
                    Globals = Buffers[SPRIG_BUFFER_GLOBALS].Gpu + Pass.globals_offset;
                    Scissor = bRoot ? RHI::FRect{ 0, (int)Width, 0, (int)Height }
                                    : RHI::FRect{ (int)Pass.offset[0], (int)(Pass.offset[0] + Pass.size[0]),
                                                  (int)Pass.offset[1], (int)(Pass.offset[1] + Pass.size[1]) };
                    // Opened now, not at its first draw: a pass with only a canvas in it still clears its target.
                    if (bOpen)
                    {
                        RHI::CmdSetScissor(CL, Scissor);
                    }
                    Open();

                    size_t ItemCount = 0;
                    const SprigPassItem* Items = sprig_core_pass_items(Core, P, &ItemCount);
                    for (size_t I = 0; I < ItemCount; ++I)
                    {
                        // By value: a backdrop's passes read their items, which reuses the list.
                        const SprigPassItem Item = Items[I];
                        switch (Item.kind)
                        {
                        case SPRIG_ITEM_INSTANCES:
                        {
                            if (Item.end > Item.first)
                            {
                                Open();
                                RHI::CmdDraw(CL, Args(Empty.Slot, Empty.Slot), 4, Item.end - Item.first, 0, Item.first);
                            }
                            break;
                        }
                        case SPRIG_ITEM_IMAGE:
                        {
                            const auto Source = TextureSources.find(Item.texture);
                            Check(Source != TextureSources.end(), "resolve engine texture key");
                            Open();
                            RHI::CmdDraw(CL, Args(Empty.Slot, Empty.Slot, Source->second), 4, Item.end - Item.first, 0, Item.first);
                            ++TextureDraws;
                            break;
                        }
                        case SPRIG_ITEM_LAYER:
                        {
                            uint32 Layer = 0;
                            if (PassTexture(Item.pass, Layer))
                            {
                                Open();
                                RHI::CmdDraw(CL, Args(Layer, Empty.Slot), 4, 1, 0, Item.first);
                            }
                            break;
                        }
                        case SPRIG_ITEM_MASKED:
                        {
                            uint32 Layer = 0;
                            if (PassTexture(Item.pass, Layer))
                            {
                                uint32 Mask = Empty.Slot;
                                PassTexture(Item.mask_pass, Mask);
                                Open();
                                RHI::CmdDraw(CL, Args(Layer, Mask), 4, 1, 0, Item.first);
                            }
                            break;
                        }
                        case SPRIG_ITEM_HOST:
                        {
                            SprigHostPlace Place;
                            CheckStatus(sprig_core_host_place(Core, P, Item.index, &Place), "place a canvas");
                            if (Host && Place.visible)
                            {
                                // The host's render pass goes between Sprig's.
                                Close();
                                Host(User, CL, Target, Format, Place);
                            }
                            break;
                        }
                        case SPRIG_ITEM_BACKDROP:
                        {
                            // All that's drawn under it so far (the engine's frame too) is copied out of the target,
                            // filtered by the backdrop's passes, and the target opened again over what it holds.
                            Open();
                            Close();
                            SprigBackdropCopy Copy;
                            CheckStatus(sprig_core_backdrop_copy(Core, P, Item.index, &Copy), "read a backdrop's copy");
                            SprigPass Into;
                            CheckStatus(sprig_core_pass(Core, Copy.pass, &Into), "read a backdrop's pass");
                            if (Into.target != 0 && Into.target <= Targets.size())
                            {
                                const FTexture& Dest = Targets[Into.target - 1];
                                RHI::Barriers::SceneToTransfer(CL);
                                if (!Copy.covers)
                                {
                                    const float Zero[4] = { 0, 0, 0, 0 };
                                    RHI::CmdClearTexture(CL, Dest.Texture, Zero);
                                    RHI::Barriers::TransferToTransfer(CL);
                                }
                                // A target that can't be copied from shows nothing under the glass.
                                const bool bCopies = EnumHasAnyFlags(RHI::GetTextureDesc(Target).Usage,
                                                                     RHI::EImageUsageFlags::TransferSrc);
                                if (bCopies && Copy.src[2] > 0 && Copy.src[3] > 0)
                                {
                                    RHI::FTextureSlice From, To;
                                    From.Offset = FUIntVector3(Copy.src[0], Copy.src[1], 0);
                                    From.Extent = FUIntVector3(Copy.src[2], Copy.src[3], 1);
                                    To.Offset = FUIntVector3(Copy.dst[0], Copy.dst[1], 0);
                                    To.Extent = From.Extent;
                                    RHI::CmdCopyTexture(CL, Target, From, Dest.Texture, To);
                                }
                                RHI::Barriers::TransferToShaders(CL);
                                for (uint32 Q = Copy.first_pass; Q < Copy.end_pass; ++Q)
                                {
                                    DrawLate(Q);
                                }
                            }
                            break;
                        }
                        case SPRIG_ITEM_EFFECT:
                        {
                            SprigEffectPlace Place {};
                            CheckStatus(sprig_core_effect_place(Core, P, Item.index, &Place), "place an effect");
                            // Bound the scissor to this target too, including a root resized since preparation.
                            const uint32 X = std::min(Place.scissor[0], Width);
                            const uint32 Y = std::min(Place.scissor[1], Height);
                            const uint32 W = std::min(Place.scissor[2], Width - X);
                            const uint32 H = std::min(Place.scissor[3], Height - Y);
                            if (Place.visible && Place.end > Place.first && W && H)
                            {
                                Open();
                                RHI::CmdSetPipeline(CL, Effects.For(Format));
                                RHI::CmdSetScissor(CL, RHI::FRect{ (int)X, (int)(X + W), (int)Y, (int)(Y + H) });
                                const FSprigFxArgs A { Buffers[SPRIG_BUFFER_EFFECTS].Gpu,
                                    Buffers[SPRIG_BUFFER_EFFECT_GLOBALS].Gpu + Place.globals_offset };
                                RHI::CmdDraw(CL, RHI::CopyTransient(A), SPRIG_FX_VERTICES_PER_INSTANCE, Place.end - Place.first, 0, Place.first);
                                // Following text/instances must recover the paint topology, bindings and scissor.
                                RHI::CmdSetPipeline(CL, Pipeline);
                                RHI::CmdSetScissor(CL, Scissor);
                                if (bRoot) ++RootEffects; else ++LayerEffects;
                            }
                            break;
                        }
                        default:
                            Check(false, "unknown Sprig pass item");
                        }
                    }
                }
                Close();
                // Layers are finished before what composites them reads them.
                RHI::Barriers::RasterToRead(CL);
            }
        }

    private:
        static constexpr uint64 kTransientLimit = 4u << 20;

        RHI::FGPUAllocation   Buffers[SPRIG_BUFFER_COUNT] = {};
        FTexture              Atlas;
        FTexture              Images;
        FTexture              Empty;
        std::vector<FTexture> Targets;
    };

    // What a frame's canvas drawing needs.
    struct FHostContext
    {
        FScene* Scene = nullptr;
        float   Time  = 0.0f;
    };

    void DrawCanvas(void* User, RHI::FCmdListH CL, RHI::FTextureH Target, EFormat Format, const SprigHostPlace& Place)
    {
        const FHostContext& Context = *static_cast<const FHostContext*>(User);
        const RHI::FTextureDesc Desc = RHI::GetTextureDesc(Target);
        BeginPass(CL, Target, Desc.Dimension.x, Desc.Dimension.y, RHI::ELoadOp::Load, nullptr);
        const RHI::FRect Viewport { (int)Place.rect[0], (int)(Place.rect[0] + Place.rect[2]),
                                    (int)Place.rect[1], (int)(Place.rect[1] + Place.rect[3]) };
        const RHI::FRect Scissor { (int)Place.scissor[0], (int)(Place.scissor[0] + Place.scissor[2]),
                                   (int)Place.scissor[1], (int)(Place.scissor[1] + Place.scissor[3]) };
        Context.Scene->Draw(CL, Format, Context.Time * 1.5f, Viewport, Scissor, true);
        RHI::CmdEndRenderPass(CL);
    }

    size_t EncodeUtf8(uint32 C, char Out[4])
    {
        if (C < 0x80) { Out[0] = (char)C; return 1; }
        if (C < 0x800) { Out[0] = (char)(0xC0 | (C >> 6)); Out[1] = (char)(0x80 | (C & 0x3F)); return 2; }
        if (C < 0x10000)
        {
            Out[0] = (char)(0xE0 | (C >> 12)); Out[1] = (char)(0x80 | ((C >> 6) & 0x3F)); Out[2] = (char)(0x80 | (C & 0x3F));
            return 3;
        }
        Out[0] = (char)(0xF0 | (C >> 18)); Out[1] = (char)(0x80 | ((C >> 12) & 0x3F));
        Out[2] = (char)(0x80 | ((C >> 6) & 0x3F)); Out[3] = (char)(0x80 | (C & 0x3F));
        return 4;
    }

    // This thread's GLFW window: GLFW lives inside Lumina's runtime DLL, so the host finds the HWND itself.
    HWND ThreadWindow()
    {
        HWND Found = nullptr;
        EnumThreadWindows(GetCurrentThreadId(), [](HWND Window, LPARAM Out) -> BOOL
        {
            wchar_t Class[16] = {};
            GetClassNameW(Window, Class, 16);
            if (std::wcscmp(Class, L"GLFW30") != 0)
            {
                return TRUE;
            }
            *reinterpret_cast<HWND*>(Out) = Window;
            return FALSE;
        }, reinterpret_cast<LPARAM>(&Found));
        return Found;
    }

    // The screen's density from the monitor the window is on (its EDID), as Sprig's own window measures it.
    void SetScreenDensity(SprigDocument* Doc)
    {
        uint32 Measured = SPRIG_DENSITY_UNKNOWN;
        const float PerInch = sprig_screen_density_for_window(ThreadWindow(), &Measured);
        if (Measured == SPRIG_DENSITY_MEASURED)
        {
            CheckStatus(sprig_document_set_screen_density(Doc, PerInch, SPRIG_DENSITY_MEASURED), "set the density");
        }
        uint32 Source = 0;
        const float Density = sprig_document_screen_density(Doc, &Source);
        std::printf("screen: %.1f CSS px per inch (%s), a drag starts at %.1f px\n", Density,
                    Source == SPRIG_DENSITY_MEASURED ? "measured" : Source == SPRIG_DENSITY_GUESSED ? "guessed" : "unknown",
                    sprig_document_inches(Doc, 1.0f / 24.0f));
    }

    void WritePpm(const char* Name, const uint8* Rgba, uint32 Width, uint32 Height)
    {
        FILE* File = std::fopen(Name, "wb");
        if (!File)
        {
            return;
        }
        std::fprintf(File, "P6\n%u %u\n255\n", Width, Height);
        for (size_t I = 0; I < size_t(Width) * Height; ++I)
        {
            std::fwrite(Rgba + I * 4, 1, 3, File);
        }
        std::fclose(File);
    }

    // The GPU frame (premultiplied) against Sprig's CPU renderer (straight alpha), as Sprig's own C example checks.
    bool CompareWithCpu(SprigDocument* Doc, const uint8* Ours, uint32 Width, uint32 Height)
    {
        SprigImage Reference {};
        CheckStatus(sprig_document_render_cpu_over(Doc, 0xff000000u, &Reference), "render on the CPU over black");
        if (Reference.width != Width || Reference.height != Height)
        {
            std::fprintf(stderr, "FAILED: the CPU frame is %ux%u, the GPU's %ux%u\n", Reference.width, Reference.height,
                         Width, Height);
            sprig_image_free(&Reference);
            return false;
        }
        std::vector<uint8> Premultiplied(size_t(Width) * Height * 4);
        unsigned Worst = 0;
        unsigned Off = 0;
        for (size_t I = 0; I < size_t(Width) * Height; ++I)
        {
            const uint8* Ref = Reference.pixels + I * 4;
            const uint8* Gpu = Ours + I * 4;
            unsigned Pixel = 0;
            for (int K = 0; K < 4; ++K)
            {
                const int Want = K < 3 ? (Ref[K] * Ref[3] + 127) / 255 : Ref[3];
                Premultiplied[I * 4 + K] = (uint8)Want;
                const unsigned D = (unsigned)std::abs(Want - (int)Gpu[K]);
                Pixel = std::max(Pixel, D);
            }
            Worst = std::max(Worst, Pixel);
            Off += Pixel > 2 ? 1u : 0u;
        }
        WritePpm("sprig-cpu.ppm", Premultiplied.data(), Width, Height);
        sprig_image_free(&Reference);
        const bool bSame = Worst <= 24 && Off <= Width * Height / 500;
        std::printf("GPU against CPU: max difference %u, %u of %u pixels past 2: %s\n", Worst, Off, Width * Height,
                    bSame ? "match" : "DIFFER");
        return bSame;
    }

    // Input from Lumina's window to the page.
    void ConnectInput(FWindow& Window, SprigDocument* Doc, SprigNode Go, SprigNode Status, int& Presses)
    {
        (void)Window.OnMouseMove.AddLambda([Doc](FWindow*, const FMouseMoveInput& In)
        {
            sprig_document_pointer_move(Doc, In.X, In.Y);
        });
        (void)Window.OnMouseButton.AddLambda([Doc, Go, Status, &Presses](FWindow*, const FMouseButtonInput& In)
        {
            const int Index = (int)In.Button;
            const uint32 Button = Index == 1 ? SPRIG_BUTTON_SECONDARY : Index == 2 ? SPRIG_BUTTON_MIDDLE : SPRIG_BUTTON_PRIMARY;
            const SprigResponse Response = In.bPressed ? sprig_document_pointer_down(Doc, In.X, In.Y, Button)
                                                       : sprig_document_pointer_up(Doc, In.X, In.Y, Button);
            if (Response.outcome == SPRIG_OUTCOME_ACTIVATED && Response.node == Go)
            {
                ++Presses;
                const std::string Text = "Pressed " + std::to_string(Presses) + (Presses == 1 ? " time" : " times");
                sprig_document_set_text(Doc, Status, Text.c_str(), Text.size());
            }
        });
        (void)Window.OnScroll.AddLambda([Doc](FWindow*, const FMouseScrollInput& In)
        {
            // A wheel notch up is positive here and scrolls up; Sprig's dy is a browser's deltaY.
            sprig_document_wheel_lines(Doc, 0.0f, -In.Delta);
        });
        (void)Window.OnChar.AddLambda([Doc](FWindow*, uint32 Codepoint)
        {
            char Text[4];
            const size_t Length = EncodeUtf8(Codepoint, Text);
            sprig_document_text(Doc, Text, Length);
        });
        (void)Window.OnKey.AddLambda([Doc](FWindow*, const FKeyInput& In)
        {
            // Lumina's key codes are GLFW's. What a key types comes through OnChar.
            const SprigStr Name = sprig_key_name_glfw((int32_t)In.Key);
            if (!Name.len)
            {
                return;
            }
            const uint32 Mods = (In.bShift ? SPRIG_MOD_SHIFT : 0u) | (In.bCtrl ? SPRIG_MOD_CTRL : 0u) |
                                (In.bAlt ? SPRIG_MOD_ALT : 0u) | (In.bSuper ? SPRIG_MOD_META : 0u);
            sprig_document_key(Doc, Name.ptr, Name.len, "", 0, In.bPressed, In.bRepeat, Mods);
        });
    }

    struct FReadback
    {
        FTexture            Texture;
        RHI::FGPUAllocation Memory;
        uint32              Width  = 0;
        uint32              Height = 0;

        void Make(uint32 W, uint32 H, const char* Name)
        {
            Width = W;
            Height = H;
            Texture = MakeTexture(W, H, EFormat::RGBA8_UNORM,
                                  RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::ColorAttachment |
                                  RHI::EImageUsageFlags::TransferSrc, Name);
            Memory = RHI::Malloc(uint64(W) * H * 4, 256, RHI::EMemoryType::CPURead);
        }

        void Copy(RHI::FCmdListH CL)
        {
            RHI::Barriers::SceneToTransfer(CL);
            RHI::CmdCopyTextureToMemory(CL, Texture.Texture, RHI::FTextureSlice{}, Memory, 0);
            RHI::CmdBarrier(CL, RHI::EStageFlags::Transfer, RHI::EAccessFlags::TransferWrite,
                            RHI::EStageFlags::Host, RHI::EAccessFlags::HostRead);
        }

        void Free()
        {
            FreeTexture(Texture);
            if (Memory)
            {
                RHI::Retire(Memory);
            }
            Memory = {};
        }
    };

    int Run(FWindow& Window, RHI::FSwapchainTarget& Target, bool bSelfTest, bool bAutoClose)
    {
        if (sprig_abi_version() != SPRIG_ABI_VERSION)
        {
            std::fprintf(stderr, "FAILED: sprig.h is ABI %u, the library %u\n", SPRIG_ABI_VERSION, sprig_abi_version());
            return 1;
        }
        const SprigStr Version = sprig_version();
        std::printf("Sprig %.*s in Lumina\n", (int)Version.len, Version.ptr);

        FScene Scene;
        FSprigBackend Sprig;
        // Sprig's paint math, then Lumina's bindings for it.
        const SprigStr PaintMath = sprig_shader_hlsl();
        const std::string PaintBindings = ReadText(ExeDirectory() + "/SprigPaint.slang");
        const std::string PaintSource = std::string(PaintMath.ptr, PaintMath.len) + "\n" + PaintBindings;
        if (PaintBindings.empty())
        {
            std::fprintf(stderr, "FAILED: SprigPaint.slang isn't beside the executable\n");
            return 1;
        }
        const std::string SceneSource = ReadText(ExeDirectory() + "/Scene.slang");
        const SprigStr FxMath = sprig_fx_shader_hlsl();
        const std::string FxBindings = ReadText(ExeDirectory() + "/SprigFx.slang");
        Check(!FxBindings.empty(), "SprigFx.slang must be beside the executable");
        const std::string FxSource = std::string(FxMath.ptr, FxMath.len) + "\n" + FxBindings;
        if (!Scene.Pipelines.Compile(SceneSource, "VSMain", "PSMain", "LuminaScene", true) ||
            !Sprig.Paint.Compile(PaintSource, "vs", "fs", "SprigPaint", true) ||
            !Sprig.Effects.Compile(FxSource, "vs", "fs", "SprigFx", true, RHI::ETopology::TriangleList))
        {
            return 1;
        }

        SprigDocument* Doc = sprig_document_from_html(kPage, SPRIG_NUL);
        Check(Doc != nullptr, "make the document");
        CheckStatus(CustomEffect::Register(Doc), "register the C++ orbit effect");
        CheckStatus(sprig_document_register_lightning(Doc, "lightning", SPRIG_NUL), "register lightning");
        constexpr uint64 PreviewKey = 0x100000001ull;
        FTexture Preview = MakeTexture(128, 96, EFormat::RGBA8_UNORM,
            RHI::EImageUsageFlags::Sampled | RHI::EImageUsageFlags::ColorAttachment, "Engine preview");
        Sprig.TextureSources[PreviewKey] = Preview.Slot;
        CheckStatus(sprig_document_set_image_texture(Doc, {"engine://preview", SPRIG_NUL}, 128, 96, PreviewKey, nullptr, 0),
            "register engine texture source");
        const SprigNode HostEffect = sprig_document_element(Doc, "host-effect", SPRIG_NUL);
        SprigCore* Core = sprig_core_new(8192);
        Check(Core != nullptr, "make the core");
        const SprigStr Problems = sprig_document_diagnostics(Doc);
        if (Problems.len)
        {
            std::printf("diagnostics:\n%.*s\n", (int)Problems.len, Problems.ptr);
        }
        const SprigNode Tools = sprig_document_element(Doc, "tools", SPRIG_NUL);
        SprigIm* Immediate = sprig_im_new(Doc, Tools);
        Check(Immediate != nullptr, "mount immediate UI alongside markup");
        CheckStatus(sprig_document_set_theme(Doc, "editor", SPRIG_NUL), "set component theme");
        const SprigNode Go = sprig_document_element(Doc, "go", SPRIG_NUL);
        const SprigNode Status = sprig_document_element(Doc, "status", SPRIG_NUL);
        int Presses = 0;
        ConnectInput(Window, Doc, Go, Status, Presses);

        const float Scale = std::max(Window.GetContentScale(), 1.0f);
        SetScreenDensity(Doc);

        FHostContext Host { &Scene, 0.0f };
        FReadback Compare;
        FReadback Shot;
        FReadback Triangles[3];
        int Result = 0;
        bool bDone = false;
        const auto Start = std::chrono::steady_clock::now();

        for (uint32 Frame = 0, FrameSlot = 0; !Window.ShouldClose() && !bDone;
             ++Frame, FrameSlot = (FrameSlot + 1) % RHI::kFramesInFlight)
        {
            RHI::BeginFrame(FrameSlot);
            Window.ProcessMessages();
            Target.Resize(Window.GetExtent());

            const RHI::FTextureH SwapImage = Target.Acquire();
            if (!RHI::IsValid(SwapImage))
            {
                continue;
            }
            const FUIntVector2 Extent = Target.GetExtent();

            // Deterministic times test both initial preparation and time-only effect uploads.
            const double Seconds = std::chrono::duration<double>(std::chrono::steady_clock::now() - Start).count();
            const double Time = bSelfTest ? (Frame < 4 ? 1.0 : 1.7) : Seconds;
            Host.Time = (float)Time;
            CheckStatus(sprig_document_set_time(Doc, Time), "set the time");
            CheckStatus(sprig_im_frame(Immediate, Doc, BuildTools, &Scene), "build immediate UI");
            CheckStatus(sprig_document_set_effect_input(Doc, HostEffect, {"orbit", SPRIG_NUL}, {"radius", SPRIG_NUL},
                SPRIG_EFFECT_LENGTH, {Scene.AAWidth * 5.0f, 0}), "set typed effect radius");
            // The live demo never reads its GPU target back. Self-test supplies an independent CPU reference.
            if (bSelfTest)
            {
                const auto Reference = SceneReference::Render(128, 96, Host.Time, Scene.Antialias ? Scene.AAWidth : 0.0f);
                CheckStatus(sprig_document_set_image_texture(Doc, {"engine://preview", SPRIG_NUL}, 128, 96, PreviewKey,
                    Reference.data(), Reference.size()), "set engine texture CPU reference");
            }
            const SprigDamage Damage = sprig_document_update(Doc, Extent.x, Extent.y, Scale);
            Check(Damage != SPRIG_DAMAGE_ERROR, "update the document");
            CheckStatus(sprig_core_update(Core, Doc), "update the core");

            const RHI::FCmdListH CL = RHI::OpenCommandList();
            RHI::CmdSetTextureHeap(CL, RHI::GetGlobalHeap());
            const uint64 Uploaded = Sprig.Upload(CL, Core);
            BeginPass(CL, Preview.Texture, 128, 96, RHI::ELoadOp::Clear, nullptr);
            const RHI::FRect PreviewRect {0, 128, 0, 96};
            Scene.Draw(CL, EFormat::RGBA8_UNORM, Host.Time, PreviewRect, PreviewRect, true);
            RHI::CmdEndRenderPass(CL);
            RHI::Barriers::RasterToRaster(CL);
            if (Frame == 0)
            {
                std::printf("first frame: %u passes, %llu bytes uploaded\n", sprig_core_pass_count(Core),
                            (unsigned long long)Uploaded);
            }

            const bool bTestFrame = bSelfTest && (Frame == 3 || Frame == 4);
            if (bTestFrame)
            {
                // Sprig alone, as the contract draws it, for the comparison; then the whole frame, for a look.
                Compare.Free();
                Shot.Free();
                Compare.Make(Extent.x, Extent.y, "Sprig compare");
                Shot.Make(Extent.x, Extent.y, "Sprig shot");
                // Straight-alpha RGBA8 cannot keep additive RGB brighter than alpha. Compare on opaque
                // black, composed before both renderers draw, so the reference retains all emitted light.
                const float Black[4] = { 0.0f, 0.0f, 0.0f, 1.0f };
                BeginPass(CL, Compare.Texture.Texture, Extent.x, Extent.y, RHI::ELoadOp::Clear, Black);
                RHI::CmdEndRenderPass(CL);
                RHI::Barriers::RasterToRaster(CL);
                Sprig.Draw(CL, Core, Doc, Compare.Texture.Texture, EFormat::RGBA8_UNORM, Extent.x, Extent.y, true,
                           nullptr, nullptr);
                Compare.Copy(CL);

                BeginPass(CL, Shot.Texture.Texture, Extent.x, Extent.y, RHI::ELoadOp::Clear, Black);
                const RHI::FRect Whole { 0, (int)Extent.x, 0, (int)Extent.y };
                Scene.Draw(CL, EFormat::RGBA8_UNORM, Host.Time, Whole, Whole, true);
                RHI::CmdEndRenderPass(CL);
                RHI::Barriers::RasterToRaster(CL);
                Sprig.Draw(CL, Core, Doc, Shot.Texture.Texture, EFormat::RGBA8_UNORM, Extent.x, Extent.y, true,
                           DrawCanvas, &Host);
                Shot.Copy(CL);

                // Both hard rasterization and two AA widths, independent of Sprig's clipping and paint math.
                const bool SavedAA = Scene.Antialias;
                const float SavedWidth = Scene.AAWidth;
                const float Widths[3] = { 0.0f, 0.5f, 2.0f };
                for (int i = 0; i < 3; ++i)
                {
                    Triangles[i].Free();
                    Triangles[i].Make(96, 80, "Triangle AA check");
                    BeginPass(CL, Triangles[i].Texture.Texture, 96, 80, RHI::ELoadOp::Clear, Black);
                    Scene.Antialias = Widths[i] > 0;
                    Scene.AAWidth = Widths[i];
                    const RHI::FRect Small { 0, 96, 0, 80 };
                    Scene.Draw(CL, EFormat::RGBA8_UNORM, 0.83f, Small, Small, true);
                    RHI::CmdEndRenderPass(CL);
                    Triangles[i].Copy(CL);
                }
                Scene.Antialias = SavedAA;
                Scene.AAWidth = SavedWidth;
            }

            // The engine's frame, then the page over it.
            Target.BarrierToRender(CL);
            const EFormat Format = Target.GetFormat();
            const float Black[4] = { 0.0f, 0.0f, 0.0f, 1.0f };
            BeginPass(CL, SwapImage, Extent.x, Extent.y, RHI::ELoadOp::Clear, Black);
            const RHI::FRect Whole { 0, (int)Extent.x, 0, (int)Extent.y };
            Scene.Draw(CL, Format, Host.Time, Whole, Whole, true);
            RHI::CmdEndRenderPass(CL);
            RHI::Barriers::RasterToRaster(CL);
            Sprig.Draw(CL, Core, Doc, SwapImage, Format, Extent.x, Extent.y, true, DrawCanvas, &Host);

            Target.Present(CL);

            if (bTestFrame)
            {
                RHI::WaitDeviceIdle();
                const uint8* Gpu = reinterpret_cast<const uint8*>(Compare.Memory.Cpu);
                WritePpm("sprig-gpu.ppm", Gpu, Compare.Width, Compare.Height);
                WritePpm("sprig-shot.ppm", reinterpret_cast<const uint8*>(Shot.Memory.Cpu), Shot.Width, Shot.Height);
                std::printf("Self-test at %.2f seconds\n", Time);
                if (!CompareWithCpu(Doc, Gpu, Compare.Width, Compare.Height)) Result = 1;
                const float Widths[3] = { 0.0f, 0.5f, 2.0f };
                for (int i = 0; i < 3; ++i)
                {
                    const auto* Pixels = reinterpret_cast<const uint8*>(Triangles[i].Memory.Cpu);
                    if (!SceneReference::Check(Pixels, 96, 80, 0.83f, Widths[i])) Result = 1;
                    const char* Names[3] = { "triangle-hard.ppm", "triangle-aa-half.ppm", "triangle-aa-wide.ppm" };
                    WritePpm(Names[i], Pixels, 96, 80);
                }
                std::printf("Effect draws: %u root, %u layered\n", Sprig.RootEffects, Sprig.LayerEffects);
                if (!Sprig.RootEffects || !Sprig.LayerEffects) Result = 1;
                std::printf("Engine texture draws: %u\n", Sprig.TextureDraws);
                if (!Sprig.TextureDraws) Result = 1;
                bDone = Frame == 4;
            }
            if (bAutoClose && Seconds > 6.0)
            {
                bDone = true;
            }
        }

        RHI::WaitDeviceIdle();
        Compare.Free();
        Shot.Free();
        for (auto& Triangle : Triangles) Triangle.Free();
        FreeTexture(Preview);
        Sprig.Shutdown();
        Scene.Pipelines.Shutdown();
        sprig_core_free(Core);
        sprig_im_free(Immediate);
        sprig_document_free(Doc);
        return Result;
    }
}

int main(int ArgC, char** ArgV)
{
    Memory::Initialize();

    FApplicationGlobalState GlobalState("SprigDemo Main");
    Jobs::Initialize();

    FCommandLine ParsedCommandLine { ArgC, ArgV };
    Global::GCommandLine = &ParsedCommandLine;

    FWindow Window(FWindowSpecs{ .Title = "Sprig in Lumina", .Extent = { 1400, 960 } });

    RHI::CreateDevice(RHI::FDeviceDesc{ .bValidation = !ParsedCommandLine.Has("novalidation") });

    FSpirVShaderCompiler ShaderCompiler;
    Global::GShaderCompiler = &ShaderCompiler;

    RHI::FSwapchainTarget Target;
    Target.Initialize(RHI::CreateSurface(Window.GetWindow()), Window.GetExtent());

    const int Result = Run(Window, Target, ParsedCommandLine.Has("selftest"), ParsedCommandLine.Has("autoclose"));

    RHI::WaitDeviceIdle();
    Target.Shutdown();

    Global::GShaderCompiler = nullptr;
    RHI::FreeDevice();

    Jobs::Shutdown();
    Global::GCommandLine = nullptr;

    return Result;
}
