#include "SprigRenderer.h"

#include "CommonRenderResources.h"
#include "GlobalShader.h"
#include "PipelineStateCache.h"
#include "RenderGraphBuilder.h"
#include "RenderGraphUtils.h"
#include "RHIStaticStates.h"

#include "SprigShaders.h"

void FSprigFrame::AddBufferWrite(uint32 Buffer, uint64 Offset, TConstArrayView<uint8> Data)
{
	if (Data.Num() == 0 || Buffer >= SprigBuffer::Count)
	{
		return;
	}
	const uint32 At = Bytes.Num();
	Bytes.Append(Data.GetData(), Data.Num());
	Bytes.SetNumZeroed(Align(Bytes.Num(), 16));
	BufferWrites.Add({ Buffer, Offset, (uint32)Data.Num(), At });
}

void FSprigFrame::AddTexelWrite(bool bImage, uint32 X, uint32 Y, uint32 Width, uint32 Height, TConstArrayView<uint8> Pixels)
{
	const uint64 Expected = uint64(Width) * Height * (bImage ? 4 : 1);
	if (Width == 0 || Height == 0 || uint64(Pixels.Num()) < Expected)
	{
		return;
	}
	const uint32 At = Bytes.Num();
	Bytes.Append(Pixels.GetData(), (int32)Expected);
	Bytes.SetNumZeroed(Align(Bytes.Num(), 16));
	TexelWrites.Add({ bImage, X, Y, Width, Height, At });
}

uint64 FSprigFrame::UploadBytes() const
{
	uint64 Total = 0;
	for (const FBufferWrite& W : BufferWrites)
	{
		Total += W.Size;
	}
	for (const FTexelWrite& W : TexelWrites)
	{
		Total += uint64(W.Width) * W.Height * (W.bImage ? 4 : 1);
	}
	return Total;
}

namespace
{
	/** A pass as FSprigFrame::Passes holds it. */
	struct FSprigPass
	{
		bool bComposited = false;
		/** Drawn at a backdrop item, not with the other passes of its target. */
		bool bLate = false;
		uint32 Target = 0;
		FIntRect Rect;
		const uint32* Items = nullptr;
		uint32 ItemCount = 0;
	};

	/** A backdrop item's copy and late passes (RenderCore::backdrop_copy). */
	struct FSprigBackdrop
	{
		bool bCopies = false;
		FUintVector4 Source;
		uint32 CopyPass = SprigItem::NoPass;
		FUintVector2 Dest;
		uint32 FirstLate = 0;
		uint32 EndLate = 0;
	};

	/** The passes of Data and the backdrops they name, or none when it doesn't parse (a frame cut short draws nothing rather than garbage). */
	bool ReadPasses(const TArray<uint32>& Data, TArray<FSprigPass>& Passes, TArray<FSprigBackdrop>& Backdrops)
	{
		if (Data.Num() == 0)
		{
			return false;
		}
		const uint32 Count = Data[0];
		int32 At = 1;
		for (uint32 P = 0; P < Count; ++P)
		{
			if (At + 7 > Data.Num())
			{
				return false;
			}
			FSprigPass Pass;
			Pass.bComposited = (Data[At] & 1) != 0;
			Pass.bLate = (Data[At] & 2) != 0;
			Pass.Target = Data[At + 1];
			const int32 X = (int32)Data[At + 2];
			const int32 Y = (int32)Data[At + 3];
			Pass.Rect = FIntRect(X, Y, X + (int32)Data[At + 4], Y + (int32)Data[At + 5]);
			Pass.ItemCount = Data[At + 6];
			At += 7;
			if (At + int32(Pass.ItemCount) * 4 > Data.Num())
			{
				return false;
			}
			Pass.Items = Data.GetData() + At;
			At += Pass.ItemCount * 4;
			Passes.Add(Pass);
		}
		if (At >= Data.Num() || At + 1 + int32(Data[At]) * 10 > Data.Num())
		{
			return false;
		}
		const uint32 BackdropCount = Data[At++];
		for (uint32 B = 0; B < BackdropCount; ++B, At += 10)
		{
			const uint32* E = Data.GetData() + At;
			FSprigBackdrop Backdrop;
			Backdrop.bCopies = E[0] != 0;
			Backdrop.Source = FUintVector4(E[1], E[2], E[3], E[4]);
			Backdrop.CopyPass = E[5];
			Backdrop.Dest = FUintVector2(E[6], E[7]);
			Backdrop.FirstLate = E[8];
			Backdrop.EndLate = E[9];
			Backdrops.Add(Backdrop);
		}
		return true;
	}

	/** One paint draw: instances First to First + Count, with a pass's globals and scissor and an item's textures. */
	struct FSprigDraw
	{
		uint32 First;
		uint32 Count;
		uint32 GlobalsOffset;
		FIntRect Scissor;
		FRDGTextureRef Layer;
		FRDGTextureRef Mask;
	};
}

BEGIN_SHADER_PARAMETER_STRUCT(FSprigCopyParameters, )
	RDG_BUFFER_ACCESS(Upload, ERHIAccess::CopySrc)
	RDG_BUFFER_ACCESS_ARRAY(Buffers)
END_SHADER_PARAMETER_STRUCT()

BEGIN_SHADER_PARAMETER_STRUCT(FSprigTexelParameters, )
	RDG_TEXTURE_ACCESS(Atlas, ERHIAccess::CopyDest)
	RDG_TEXTURE_ACCESS(Images, ERHIAccess::CopyDest)
END_SHADER_PARAMETER_STRUCT()

BEGIN_SHADER_PARAMETER_STRUCT(FSprigDrawParameters, )
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Instances)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Colors)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Colds)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Clips)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Stops)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Xforms)
	SHADER_PARAMETER_RDG_BUFFER_SRV(ByteAddressBuffer, Globals)
	SHADER_PARAMETER_RDG_TEXTURE(Texture2D, Atlas)
	SHADER_PARAMETER_RDG_TEXTURE(Texture2D, Images)
	SHADER_PARAMETER_RDG_TEXTURE(Texture2D, Empty)
	RDG_TEXTURE_ACCESS_ARRAY(Layers)
	RENDER_TARGET_BINDING_SLOTS()
END_SHADER_PARAMETER_STRUCT()

void FSprigRenderer::Render(FRDGBuilder& GraphBuilder, FSprigFrame&& InFrame, FRDGTextureRef Target)
{
	RDG_EVENT_SCOPE(GraphBuilder, "Sprig");
	// The graph owns the frame: its passes run when the graph executes, maybe after this returns.
	const FSprigFrame* Frame = GraphBuilder.AllocObject<FSprigFrame>(MoveTemp(InFrame));

	// Step 1: buffers big enough. Sprig writes a grown buffer whole again, so a new one starts empty.
	FRDGBufferRef Buffer[SprigBuffer::Count];
	for (uint32 B = 0; B < SprigBuffer::Count; ++B)
	{
		const uint64 Need = Align(FMath::Max<uint64>(Frame->Capacities[B], 256), 16);
		if (!Buffers[B] || Need > BufferSizes[B])
		{
			Buffer[B] = GraphBuilder.CreateBuffer(FRDGBufferDesc::CreateByteAddressDesc((uint32)Need), TEXT("Sprig.Buffer"));
			AddClearUAVPass(GraphBuilder, GraphBuilder.CreateUAV(Buffer[B]), 0u);
			Buffers[B] = GraphBuilder.ConvertToExternalBuffer(Buffer[B]);
			BufferSizes[B] = Need;
		}
		else
		{
			Buffer[B] = GraphBuilder.RegisterExternalBuffer(Buffers[B]);
		}
	}

	// The atlases: a new one starts empty, and the core sends everything in it again.
	auto Persistent = [&GraphBuilder](TRefCountPtr<IPooledRenderTarget>& Pooled, uint32 Side, EPixelFormat Format, const TCHAR* Name)
	{
		Side = FMath::Max(Side, 1u);
		if (Pooled.IsValid() && Pooled->GetDesc().Extent == FIntPoint(Side, Side))
		{
			return GraphBuilder.RegisterExternalTexture(Pooled);
		}
		const FRDGTextureDesc Desc = FRDGTextureDesc::Create2D(FIntPoint(Side, Side), Format, FClearValueBinding::Transparent,
			TexCreate_ShaderResource | TexCreate_RenderTargetable);
		FRDGTextureRef Made = GraphBuilder.CreateTexture(Desc, Name);
		AddClearRenderTargetPass(GraphBuilder, Made, FLinearColor::Transparent);
		Pooled = GraphBuilder.ConvertToExternalTexture(Made);
		return Made;
	};
	bool bImageWrites = false;
	for (const FSprigFrame::FTexelWrite& W : Frame->TexelWrites)
	{
		bImageWrites |= W.bImage;
	}
	FRDGTextureRef AtlasTexture = Persistent(Atlas, Frame->AtlasSize, PF_G8, TEXT("Sprig.Atlas"));
	// The image atlas is 1 by 1 until there's an image in it.
	const uint32 ImageSide = (bImageWrites || Images.IsValid()) ? Frame->ImageAtlasSize : 1;
	FRDGTextureRef ImageTexture = (Images.IsValid() && !bImageWrites)
		? GraphBuilder.RegisterExternalTexture(Images)
		: Persistent(Images, ImageSide, PF_R8G8B8A8, TEXT("Sprig.Images"));
	FRDGTextureRef EmptyTexture = Persistent(Empty, 1, PF_R8G8B8A8, TEXT("Sprig.Empty"));

	// Step 2: the writes, in order. The game thread merged overlapping buffer writes, so the copies can't race.
	if (Frame->TexelWrites.Num() > 0)
	{
		FSprigTexelParameters* Parameters = GraphBuilder.AllocParameters<FSprigTexelParameters>();
		Parameters->Atlas = AtlasTexture;
		Parameters->Images = ImageTexture;
		GraphBuilder.AddPass(RDG_EVENT_NAME("Sprig.Texels"), Parameters, ERDGPassFlags::Copy | ERDGPassFlags::NeverCull,
			[Parameters, Frame](FRHICommandList& RHICmdList)
			{
				for (const FSprigFrame::FTexelWrite& W : Frame->TexelWrites)
				{
					FRHITexture* Dest = (W.bImage ? Parameters->Images : Parameters->Atlas)->GetRHI();
					const FUpdateTextureRegion2D Region(W.X, W.Y, 0, 0, W.Width, W.Height);
					RHICmdList.UpdateTexture2D(Dest, 0, Region, W.Width * (W.bImage ? 4 : 1), Frame->Bytes.GetData() + W.At);
				}
			});
	}
	if (Frame->BufferWrites.Num() > 0)
	{
		FRDGBufferRef Upload = CreateUploadBuffer(GraphBuilder, TEXT("Sprig.Upload"), sizeof(uint32), Frame->Bytes.Num() / sizeof(uint32),
			Frame->Bytes.GetData(), Frame->Bytes.Num(), ERDGInitialDataFlags::NoCopy);
		FSprigCopyParameters* Parameters = GraphBuilder.AllocParameters<FSprigCopyParameters>();
		Parameters->Upload = Upload;
		bool bWritten[SprigBuffer::Count] = {};
		for (const FSprigFrame::FBufferWrite& W : Frame->BufferWrites)
		{
			bWritten[W.Buffer] = true;
		}
		TStaticArray<FRDGBufferRef, SprigBuffer::Count> Dests;
		for (uint32 B = 0; B < SprigBuffer::Count; ++B)
		{
			Dests[B] = Buffer[B];
			if (bWritten[B])
			{
				Parameters->Buffers.Emplace(Buffer[B], ERHIAccess::CopyDest);
			}
		}
		GraphBuilder.AddPass(RDG_EVENT_NAME("Sprig.Copy"), Parameters, ERDGPassFlags::Copy | ERDGPassFlags::NeverCull,
			[Parameters, Frame, Dests](FRHICommandList& RHICmdList)
			{
				FRHIBuffer* Source = Parameters->Upload->GetRHI();
				for (const FSprigFrame::FBufferWrite& W : Frame->BufferWrites)
				{
					RHICmdList.CopyBufferRegion(Dests[W.Buffer]->GetRHI(), W.Offset, Source, W.At, W.Size);
				}
			});
	}

	// Step 3: a texture for each layer target, of its size, cleared to transparent when its pass begins.
	TArray<FSprigPass> Passes;
	TArray<FSprigBackdrop> Backdrops;
	if (!ReadPasses(Frame->Passes, Passes, Backdrops))
	{
		Passes.Reset();
		Backdrops.Reset();
	}
	TArray<FRDGTextureRef> Layers;
	for (const FIntPoint& Size : Frame->Targets)
	{
		const FRDGTextureDesc Desc = FRDGTextureDesc::Create2D(FIntPoint(FMath::Max(Size.X, 1), FMath::Max(Size.Y, 1)), PF_R8G8B8A8,
			FClearValueBinding::Transparent, TexCreate_ShaderResource | TexCreate_RenderTargetable);
		Layers.Add(GraphBuilder.CreateTexture(Desc, TEXT("Sprig.Layer")));
	}
	// The texture pass P draws into, if it has one.
	auto PassTexture = [&Passes, &Layers](uint32 P) -> FRDGTextureRef
	{
		if (P == SprigItem::NoPass || P >= (uint32)Passes.Num())
		{
			return nullptr;
		}
		const FSprigPass& Pass = Passes[P];
		if (!Pass.bComposited || Pass.Target == 0 || Pass.Target > (uint32)Layers.Num())
		{
			return nullptr;
		}
		return Layers[Pass.Target - 1];
	};
	// Targets that late passes draw into are drawn at their backdrops, not with the others.
	TBitArray<> LateTarget(false, Layers.Num() + 1);
	for (const FSprigPass& Pass : Passes)
	{
		if (Pass.bLate && Pass.Target > 0 && Pass.Target <= (uint32)Layers.Num())
		{
			LateTarget[Pass.Target] = true;
		}
	}

	// The frame's own target starts transparent: the page's canvas color, when it has one, is pass 0's first
	// instance. A host that wants the page over its own drawing would load it instead.
	AddClearRenderTargetPass(GraphBuilder, Target, FLinearColor::Transparent);

	const FGlobalShaderMap* ShaderMap = GetGlobalShaderMap(GMaxRHIFeatureLevel);
	TShaderMapRef<FSprigPaintVS> VertexShader(ShaderMap);
	TShaderMapRef<FSprigPaintPS> PixelShader(ShaderMap);

	// The draws of one raster pass into one texture, and the layer textures they read.
	struct FSegment
	{
		FRDGTextureRef Into = nullptr;
		TArray<FSprigDraw>* Draws = nullptr;
		TArray<FRDGTextureRef, TInlineAllocator<8>> Read;
	};
	auto Begin = [&GraphBuilder](FRDGTextureRef Into)
	{
		FSegment Segment;
		Segment.Into = Into;
		Segment.Draws = GraphBuilder.AllocObject<TArray<FSprigDraw>>();
		return Segment;
	};
	// Adds an instances, layer or masked item to Segment; false for any other kind.
	auto AddItem = [&PassTexture](FSegment& Segment, const uint32* Item, uint32 GlobalsOffset, const FIntRect& Scissor)
	{
		auto Reads = [&Segment](FRDGTextureRef Source)
		{
			if (!Source || Source == Segment.Into)
			{
				return false;
			}
			Segment.Read.AddUnique(Source);
			return true;
		};
		switch (Item[0])
		{
		case SprigItem::Instances:
			if (Item[2] > Item[1])
			{
				Segment.Draws->Add({ Item[1], Item[2] - Item[1], GlobalsOffset, Scissor, nullptr, nullptr });
			}
			return true;
		case SprigItem::Layer:
			if (FRDGTextureRef Layer = PassTexture(Item[1]); Reads(Layer))
			{
				Segment.Draws->Add({ Item[2], 1, GlobalsOffset, Scissor, Layer, nullptr });
			}
			return true;
		case SprigItem::Masked:
			if (FRDGTextureRef Layer = PassTexture(Item[1]); Reads(Layer))
			{
				FRDGTextureRef Mask = PassTexture(Item[2]);
				Segment.Draws->Add({ Item[3], 1, GlobalsOffset, Scissor, Layer, Reads(Mask) ? Mask : nullptr });
			}
			return true;
		default:
			return false;
		}
	};
	// The raster pass that draws Segment, loading or clearing its texture first.
	auto Flush = [&](const FSegment& Segment, ERenderTargetLoadAction Load)
	{
		FSprigDrawParameters* Parameters = GraphBuilder.AllocParameters<FSprigDrawParameters>();
		Parameters->Instances = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Instances]);
		Parameters->Colors = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Colors]);
		Parameters->Colds = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Colds]);
		Parameters->Clips = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Clips]);
		Parameters->Stops = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Stops]);
		Parameters->Xforms = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Xforms]);
		Parameters->Globals = GraphBuilder.CreateSRV(Buffer[SprigBuffer::Globals]);
		Parameters->Atlas = AtlasTexture;
		Parameters->Images = ImageTexture;
		Parameters->Empty = EmptyTexture;
		for (FRDGTextureRef Source : Segment.Read)
		{
			Parameters->Layers.Emplace(Source, ERHIAccess::SRVGraphics);
		}
		Parameters->RenderTargets[0] = FRenderTargetBinding(Segment.Into, Load);
		const FIntPoint Size = Segment.Into->Desc.Extent;
		TArray<FSprigDraw>* DrawList = Segment.Draws;

		GraphBuilder.AddPass(
			RDG_EVENT_NAME("Sprig.Draw %s", Segment.Into->Name),
			Parameters, ERDGPassFlags::Raster | ERDGPassFlags::NeverCull,
			[Parameters, DrawList, VertexShader, PixelShader, Size](FRHICommandList& RHICmdList)
			{
				RHICmdList.SetViewport(0.0f, 0.0f, 0.0f, (float)Size.X, (float)Size.Y, 1.0f);
				FGraphicsPipelineStateInitializer Pipeline;
				RHICmdList.ApplyCachedRenderTargets(Pipeline);
				Pipeline.BlendState = TStaticBlendState<CW_RGBA, BO_Add, BF_One, BF_InverseSourceAlpha, BO_Add, BF_One, BF_InverseSourceAlpha>::GetRHI();
				Pipeline.RasterizerState = TStaticRasterizerState<FM_Solid, CM_None>::GetRHI();
				Pipeline.DepthStencilState = TStaticDepthStencilState<false, CF_Always>::GetRHI();
				Pipeline.BoundShaderState.VertexDeclarationRHI = GEmptyVertexDeclaration.VertexDeclarationRHI;
				Pipeline.BoundShaderState.VertexShaderRHI = VertexShader.GetVertexShader();
				Pipeline.BoundShaderState.PixelShaderRHI = PixelShader.GetPixelShader();
				Pipeline.PrimitiveType = PT_TriangleStrip;
				SetGraphicsPipelineState(RHICmdList, Pipeline, 0);

				FSprigPaintParameters Shader;
				Shader.SprigInstances = Parameters->Instances->GetRHI();
				Shader.SprigColors = Parameters->Colors->GetRHI();
				Shader.SprigColds = Parameters->Colds->GetRHI();
				Shader.SprigClips = Parameters->Clips->GetRHI();
				Shader.SprigStops = Parameters->Stops->GetRHI();
				Shader.SprigXforms = Parameters->Xforms->GetRHI();
				Shader.SprigGlobals = Parameters->Globals->GetRHI();
				Shader.SprigAtlas = Parameters->Atlas->GetRHI();
				Shader.SprigImages = Parameters->Images->GetRHI();
				FRHITexture* Empty = Parameters->Empty->GetRHI();
				for (const FSprigDraw& Draw : *DrawList)
				{
					RHICmdList.SetScissorRect(true, Draw.Scissor.Min.X, Draw.Scissor.Min.Y, Draw.Scissor.Max.X, Draw.Scissor.Max.Y);
					Shader.SprigLayer = Draw.Layer ? Draw.Layer->GetRHI() : Empty;
					Shader.SprigMaskLayer = Draw.Mask ? Draw.Mask->GetRHI() : Empty;
					Shader.SprigFirstInstance = Draw.First;
					Shader.SprigGlobalsOffset = Draw.GlobalsOffset;
					SetShaderParameters(RHICmdList, VertexShader, VertexShader.GetVertexShader(), Shader);
					SetShaderParameters(RHICmdList, PixelShader, PixelShader.GetPixelShader(), Shader);
					RHICmdList.DrawPrimitive(0, 2, Draw.Count);
				}
			});
	};
	// A backdrop item (backdrop-filter) of a pass drawing into Source: copies what Source holds under the box
	// into the copy pass's texture, then draws the late passes after it, each into its own texture, for the pass
	// to composite the last one when it goes on. As sprig-wgpu's backdrop.rs does.
	auto DrawBackdrop = [&](uint32 Index, FRDGTextureRef Source)
	{
		if (Index >= (uint32)Backdrops.Num())
		{
			return;
		}
		const FSprigBackdrop& B = Backdrops[Index];
		if (FRDGTextureRef Into = PassTexture(B.CopyPass))
		{
			const FIntPoint SourceSize = Source->Desc.Extent;
			const FIntPoint IntoSize = Into->Desc.Extent;
			const int64 X = B.bCopies ? B.Source.X : 0;
			const int64 Y = B.bCopies ? B.Source.Y : 0;
			const int64 Dx = B.bCopies ? B.Dest.X : 0;
			const int64 Dy = B.bCopies ? B.Dest.Y : 0;
			int64 W = B.bCopies ? B.Source.Z : 0;
			int64 H = B.bCopies ? B.Source.W : 0;
			W = FMath::Max<int64>(FMath::Min3<int64>(W, SourceSize.X - X, IntoSize.X - Dx), 0);
			H = FMath::Max<int64>(FMath::Min3<int64>(H, SourceSize.Y - Y, IntoSize.Y - Dy), 0);
			const FIntRect Rect = Passes[B.CopyPass].Rect;
			// What the copy doesn't reach (past the target's edge) is clear.
			if (Dx > Rect.Min.X || Dy > Rect.Min.Y || Dx + W < Rect.Max.X || Dy + H < Rect.Max.Y)
			{
				AddClearRenderTargetPass(GraphBuilder, Into, FLinearColor::Transparent);
			}
			if (W > 0 && H > 0)
			{
				FRHICopyTextureInfo Copy;
				Copy.Size = FIntVector((int32)W, (int32)H, 1);
				Copy.SourcePosition = FIntVector((int32)X, (int32)Y, 0);
				Copy.DestPosition = FIntVector((int32)Dx, (int32)Dy, 0);
				AddCopyTexturePass(GraphBuilder, Source, Into, Copy);
			}
		}
		for (uint32 L = B.FirstLate; L < B.EndLate && L < (uint32)Passes.Num(); ++L)
		{
			FRDGTextureRef LateInto = PassTexture(L);
			if (!LateInto)
			{
				continue;
			}
			const FSprigPass& Pass = Passes[L];
			FSegment Segment = Begin(LateInto);
			for (uint32 I = 0; I < Pass.ItemCount; ++I)
			{
				// A filter's passes composite the passes before them, and nothing else.
				AddItem(Segment, Pass.Items + I * 4, L * 256, Pass.Rect);
			}
			Flush(Segment, ERenderTargetLoadAction::EClear);
		}
	};

	// Step 4: the layer targets from the last to the first, then the frame's: one raster pass each, drawing the
	// passes whose target it is from the last to the first, split where a backdrop copies what it holds.
	for (int32 T = Layers.Num(); T >= 0; --T)
	{
		const bool bRoot = T == 0;
		if (!bRoot && LateTarget[T])
		{
			continue;
		}
		FRDGTextureRef Into = bRoot ? Target : Layers[T - 1];
		// Layers clear at their start, even with nothing drawn; the frame's target was cleared above.
		ERenderTargetLoadAction Load = bRoot ? ERenderTargetLoadAction::ELoad : ERenderTargetLoadAction::EClear;
		FSegment Segment = Begin(Into);
		for (int32 P = Passes.Num() - 1; P >= 0; --P)
		{
			const FSprigPass& Pass = Passes[P];
			const bool bDrawn = P == 0 ? bRoot : (!bRoot && Pass.bComposited && !Pass.bLate && Pass.Target == (uint32)T);
			if (!bDrawn)
			{
				continue;
			}
			const FIntRect Scissor = bRoot ? FIntRect(FIntPoint::ZeroValue, Into->Desc.Extent) : Pass.Rect;
			const uint32 GlobalsOffset = uint32(P) * 256;
			for (uint32 I = 0; I < Pass.ItemCount; ++I)
			{
				const uint32* Item = Pass.Items + I * 4;
				if (AddItem(Segment, Item, GlobalsOffset, Scissor))
				{
					continue;
				}
				if (Item[0] == SprigItem::Backdrop)
				{
					Flush(Segment, Load);
					Load = ERenderTargetLoadAction::ELoad;
					DrawBackdrop(Item[1], Into);
					Segment = Begin(Into);
					continue;
				}
				// Host canvases and registered effects: their pipelines aren't ported.
				++UnsupportedItems;
			}
		}
		Flush(Segment, Load);
	}
}
