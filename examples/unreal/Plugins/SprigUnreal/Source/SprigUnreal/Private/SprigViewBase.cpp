#include "SprigViewBase.h"

#include "Engine/GameViewportClient.h"
#include "Engine/TextureRenderTarget2D.h"
#include "RenderGraphBuilder.h"
#include "RenderGraphUtils.h"
#include "RenderingThread.h"
#include "TextureResource.h"
#include "Widgets/SWeakWidget.h"

#include "SprigRenderer.h"
#include "SSprigView.h"

DEFINE_LOG_CATEGORY_STATIC(LogSprig, Log, All);

USprigViewBase::USprigViewBase(const FObjectInitializer& ObjectInitializer)
	: Super(ObjectInitializer)
{
}

void USprigViewBase::BeginFrame(int32 Slot, int32 Width, int32 Height, TConstArrayView<uint32> Capacities, int32 AtlasSize,
	int32 ImageAtlasSize, TConstArrayView<uint32> LayerTargets)
{
	Width = FMath::Max(Width, 1);
	Height = FMath::Max(Height, 1);
	TObjectPtr<UTextureRenderTarget2D>& Target = RenderTargets.FindOrAdd(Slot);
	if (!Target)
	{
		Target = NewObject<UTextureRenderTarget2D>(this, NAME_None, RF_Transient);
		Target->ClearColor = FLinearColor::Transparent;
		Target->Filter = TF_Nearest;
		Target->AddressX = TA_Clamp;
		Target->AddressY = TA_Clamp;
		// Not sRGB: Sprig blends sRGB-encoded values, as browsers do, so the hardware mustn't convert.
		Target->InitCustomFormat(Width, Height, PF_R8G8B8A8, true);
	}
	else if (Target->SizeX != Width || Target->SizeY != Height)
	{
		Target->ResizeTarget(Width, Height);
	}

	Pending = MakeShared<FSprigFrame>();
	PendingSlot = Slot;
	Pending->Size = FIntPoint(Width, Height);
	for (int32 B = 0; B < FMath::Min<int32>(Capacities.Num(), SprigBuffer::Count); ++B)
	{
		Pending->Capacities[B] = Capacities[B];
	}
	Pending->AtlasSize = (uint32)FMath::Max(AtlasSize, 1);
	Pending->ImageAtlasSize = (uint32)FMath::Max(ImageAtlasSize, 1);
	for (int32 I = 0; I + 1 < LayerTargets.Num(); I += 2)
	{
		Pending->Targets.Add(FIntPoint((int32)LayerTargets[I], (int32)LayerTargets[I + 1]));
	}
}

void USprigViewBase::WriteBuffer(int32 Buffer, uint32 Offset, TConstArrayView<uint8> Data)
{
	if (Pending && Buffer >= 0)
	{
		Pending->AddBufferWrite((uint32)Buffer, Offset, Data);
	}
}

void USprigViewBase::WriteTexels(bool bImage, int32 X, int32 Y, int32 Width, int32 Height, TConstArrayView<uint8> Pixels)
{
	if (Pending && X >= 0 && Y >= 0 && Width > 0 && Height > 0)
	{
		Pending->AddTexelWrite(bImage, (uint32)X, (uint32)Y, (uint32)Width, (uint32)Height, Pixels);
	}
}

void USprigViewBase::SetPasses(TConstArrayView<uint32> Passes)
{
	if (Pending)
	{
		Pending->Passes = TArray<uint32>(Passes.GetData(), Passes.Num());
	}
}

void USprigViewBase::SubmitFrame()
{
	if (!Pending)
	{
		return;
	}
	UTextureRenderTarget2D* Target = RenderTargets.FindRef(PendingSlot);
	FTextureRenderTargetResource* Resource = Target ? Target->GameThread_GetRenderTargetResource() : nullptr;
	if (!Resource)
	{
		Pending.Reset();
		return;
	}
	TSharedPtr<FSprigRenderer, ESPMode::ThreadSafe>& Renderer = Renderers.FindOrAdd(PendingSlot);
	if (!Renderer)
	{
		Renderer = MakeShared<FSprigRenderer, ESPMode::ThreadSafe>();
	}
	ENQUEUE_RENDER_COMMAND(SprigDraw)(
		[Renderer = Renderer, Resource, Frame = MoveTemp(*Pending)](FRHICommandListImmediate& RHICmdList) mutable
		{
			FRHITexture* Texture = Resource->GetRenderTargetTexture();
			if (!Texture)
			{
				return;
			}
			FRDGBuilder GraphBuilder(RHICmdList);
			FRDGTextureRef Into = RegisterExternalTexture(GraphBuilder, Texture, TEXT("Sprig.Target"));
			const uint32 Before = Renderer->Unsupported();
			Renderer->Render(GraphBuilder, MoveTemp(Frame), Into);
			// Slate samples it next.
			GraphBuilder.SetTextureAccessFinal(Into, ERHIAccess::SRVMask);
			GraphBuilder.Execute();
			if (Before == 0 && Renderer->Unsupported() > 0)
			{
				UE_LOG(LogSprig, Warning, TEXT("Sprig: this page has canvases or registered effects, which the Unreal backend doesn't draw yet"));
			}
		});
	Pending.Reset();
}

TArray<uint8> USprigViewBase::ReadPixels(int32 Slot)
{
	TArray<uint8> Pixels;
	UTextureRenderTarget2D* Target = RenderTargets.FindRef(Slot);
	FTextureRenderTargetResource* Resource = Target ? Target->GameThread_GetRenderTargetResource() : nullptr;
	if (!Resource)
	{
		return Pixels;
	}
	TArray<FColor> Colors;
	FReadSurfaceDataFlags Flags(RCM_UNorm, CubeFace_MAX);
	Flags.SetLinearToGamma(false);
	// Flushes the render thread, so every frame submitted before is drawn.
	if (!Resource->ReadPixels(Colors, Flags))
	{
		return Pixels;
	}
	Pixels.SetNumUninitialized(Colors.Num() * 4);
	for (int32 I = 0; I < Colors.Num(); ++I)
	{
		Pixels[I * 4 + 0] = Colors[I].R;
		Pixels[I * 4 + 1] = Colors[I].G;
		Pixels[I * 4 + 2] = Colors[I].B;
		Pixels[I * 4 + 3] = Colors[I].A;
	}
	return Pixels;
}

void USprigViewBase::ReleaseSlot(int32 Slot)
{
	RenderTargets.Remove(Slot);
	TSharedPtr<FSprigRenderer, ESPMode::ThreadSafe> Renderer;
	if (Renderers.RemoveAndCopyValue(Slot, Renderer) && Renderer)
	{
		// Its GPU buffers go on the render thread, after the frames that use them.
		ENQUEUE_RENDER_COMMAND(SprigRelease)([Renderer = MoveTemp(Renderer)](FRHICommandListImmediate&) mutable { Renderer.Reset(); });
	}
}

void USprigViewBase::SetCursor(int32 Shape)
{
	static const EMouseCursor::Type Shapes[] = {
		EMouseCursor::Default,
		EMouseCursor::Hand,
		EMouseCursor::TextEditBeam,
		EMouseCursor::Crosshairs,
		EMouseCursor::CardinalCross,
		EMouseCursor::SlashedCircle,
		EMouseCursor::ResizeLeftRight,
		EMouseCursor::ResizeUpDown,
		EMouseCursor::GrabHandClosed,
		EMouseCursor::None,
	};
	Cursor = Shape >= 0 && Shape < UE_ARRAY_COUNT(Shapes) ? Shapes[Shape] : EMouseCursor::Default;
}

TSharedRef<SWidget> USprigViewBase::TakeWidget()
{
	if (!Widget.IsValid())
	{
		Widget = SNew(SSprigView, this);
	}
	return Widget.ToSharedRef();
}

void USprigViewBase::AddToViewport(UGameViewportClient* Viewport, int32 ZOrder)
{
	if (!Viewport)
	{
		return;
	}
	RemoveFromViewport();
	Viewport->AddViewportWidgetContent(TakeWidget(), ZOrder);
	ShownIn = Viewport;
}

void USprigViewBase::RemoveFromViewport()
{
	if (UGameViewportClient* Viewport = ShownIn.Get(); Viewport && Widget.IsValid())
	{
		Viewport->RemoveViewportWidgetContent(Widget.ToSharedRef());
	}
	ShownIn.Reset();
}

UTextureRenderTarget2D* USprigViewBase::GetTarget(int32 Slot) const
{
	return RenderTargets.FindRef(Slot);
}

void USprigViewBase::BeginDestroy()
{
	RemoveFromViewport();
	Widget.Reset();
	TArray<int32> Slots;
	Renderers.GetKeys(Slots);
	for (int32 Slot : Slots)
	{
		ReleaseSlot(Slot);
	}
	Pending.Reset();
	Super::BeginDestroy();
}
