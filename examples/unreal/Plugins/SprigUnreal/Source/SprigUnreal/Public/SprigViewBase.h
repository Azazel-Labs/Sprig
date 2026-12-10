// The C++ parent of USprigView, which the Rust crate (../../Rust) declares: the Slate widget that shows the page
// and takes its input, the render targets it draws into, and what hands each frame of Sprig's draw data to the
// render thread (FSprigRenderer, in the SprigRender module).
//
// A game makes a USprigView, opens a page and puts it in the viewport:
//
//     USprigView* View = NewObject<USprigView>(this);
//     View->OpenPage(FPaths::ProjectDir() / TEXT("Pages/demo.html"));
//     View->AddToViewport(GetWorld()->GetGameViewport());

#pragma once

#include "CoreMinimal.h"
#include "GenericPlatform/ICursor.h"
#include "UObject/Object.h"
#include "SprigViewBase.generated.h"

class FSprigRenderer;
class SSprigView;
class SWidget;
class UGameViewportClient;
class UTextureRenderTarget2D;
struct FSprigFrame;

UCLASS(Abstract, BlueprintType)
class SPRIGUNREAL_API USprigViewBase : public UObject
{
	GENERATED_BODY()

public:
	USprigViewBase(const FObjectInitializer& ObjectInitializer);

	// Overridden in Rust (SprigView in ../../Rust/src/lib.rs, which documents each).

	virtual bool OpenPage(const FString& Path) { return false; }
	virtual void TickView(int32 Width, int32 Height, float Scale, double Time) {}
	virtual bool PointerInput(int32 Phase, float X, float Y, int32 Button) { return false; }
	virtual bool WheelInput(float Dx, float Dy) { return false; }
	virtual bool KeyInput(const FString& Key, const FString& Character, bool bDown, bool bRepeat, int32 Mods) { return false; }
	virtual bool TextInput(const FString& Text) { return false; }
	virtual void FocusChanged(bool bFocused) {}
	virtual FString RunSelftest() { return TEXT("FAIL: no selftest"); }

	// Called by the Rust (the ViewBase trait): one frame of a render core, for a slot's render target.

	void BeginFrame(int32 Slot, int32 Width, int32 Height, TConstArrayView<uint32> Capacities, int32 AtlasSize, int32 ImageAtlasSize,
		TConstArrayView<uint32> LayerTargets);
	void WriteBuffer(int32 Buffer, uint32 Offset, TConstArrayView<uint8> Data);
	void WriteTexels(bool bImage, int32 X, int32 Y, int32 Width, int32 Height, TConstArrayView<uint8> Pixels);
	void SetPasses(TConstArrayView<uint32> Passes);
	void SubmitFrame();
	/** The slot's render target, RGBA (premultiplied, as drawn), rows top to bottom. Waits for the GPU. */
	TArray<uint8> ReadPixels(int32 Slot);
	void ReleaseSlot(int32 Slot);
	void SetCursor(int32 Shape);

	// For the game.

	/** The widget that shows the page (slot 0) and takes its input. */
	TSharedRef<SWidget> TakeWidget();
	/** Shows the page over the game, filling the viewport. */
	void AddToViewport(UGameViewportClient* Viewport, int32 ZOrder = 10);
	void RemoveFromViewport();
	/** The render target a slot draws into (slot 0 is the page shown), if it has drawn. */
	UTextureRenderTarget2D* GetTarget(int32 Slot = 0) const;
	EMouseCursor::Type GetCursor() const { return Cursor; }

	virtual void BeginDestroy() override;

private:
	UPROPERTY(Transient)
	TMap<int32, TObjectPtr<UTextureRenderTarget2D>> RenderTargets;

	/** Each slot's backend, which keeps its buffers and atlases on the GPU. Used on the render thread. */
	TMap<int32, TSharedPtr<FSprigRenderer, ESPMode::ThreadSafe>> Renderers;

	/** The frame being filled, between BeginFrame and SubmitFrame, and its slot. */
	TSharedPtr<FSprigFrame> Pending;
	int32 PendingSlot = 0;

	TSharedPtr<SSprigView> Widget;
	TWeakObjectPtr<UGameViewportClient> ShownIn;
	EMouseCursor::Type Cursor = EMouseCursor::Default;
};
