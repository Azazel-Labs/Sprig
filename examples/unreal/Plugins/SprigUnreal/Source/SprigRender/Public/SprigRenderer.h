// The render-graph backend of Sprig's RenderCore: it keeps a core's buffers and atlases on the GPU between frames,
// copies what each frame's writes changed, and draws the frame's passes with Sprig's paint shader. It implements
// the backend's contract in crates/sprig-capi/src/records.rs (steps 1 to 4); the game thread fills an FSprigFrame
// from the core (the Rust in Plugins/SprigUnreal/Rust/src/frame.rs) and the render thread draws it.

#pragma once

#include "CoreMinimal.h"
#include "RenderGraphDefinitions.h"
#include "RenderGraphResources.h"

/** Sprig's buffers, in the contract's order (SPRIG_BUFFER_INSTANCES to SPRIG_BUFFER_EFFECT_GLOBALS). */
namespace SprigBuffer
{
	enum : uint32
	{
		Instances,
		Colors,
		Colds,
		Clips,
		Stops,
		Xforms,
		Globals,
		Effects,
		EffectGlobals,
		Count
	};
}

/** What a pass item is, as FSprigFrame::Passes holds it (PassItem in sprig-render). */
namespace SprigItem
{
	enum : uint32
	{
		Instances,
		Layer,
		Masked,
		Host,
		Effect,
		Backdrop
	};

	/** No pass: a masked item whose mask drew nothing. */
	constexpr uint32 NoPass = MAX_uint32;
}

/** One frame of a RenderCore, from the game thread to the render thread: what to grow, what to copy, what to draw. */
struct SPRIGRENDER_API FSprigFrame
{
	/** The size of the frame's own target, in pixels. */
	FIntPoint Size = FIntPoint(1, 1);
	/** The bytes each buffer must hold at least (RenderCore::capacity). */
	uint64 Capacities[SprigBuffer::Count] = {};
	/** The sides of the atlas (R8) and image atlas (RGBA8) textures. */
	uint32 AtlasSize = 1;
	uint32 ImageAtlasSize = 1;
	/** The layer targets' sizes (RenderCore::targets): target T is Targets[T - 1]. */
	TArray<FIntPoint> Targets;

	/** The bytes of every write, each 16-byte aligned. */
	TArray<uint8> Bytes;
	/** A buffer write: Size bytes at At in Bytes, to Offset in Buffer. Writes never overlap. */
	struct FBufferWrite
	{
		uint32 Buffer;
		uint64 Offset;
		uint32 Size;
		uint32 At;
	};
	TArray<FBufferWrite> BufferWrites;
	/** Texels for the atlas (bImage false, one byte each) or the image atlas (four bytes each), rows tightly packed. */
	struct FTexelWrite
	{
		bool bImage;
		uint32 X, Y, Width, Height;
		uint32 At;
	};
	TArray<FTexelWrite> TexelWrites;

	/**
	 * The passes, flattened: their count, then for each pass `flags (composited 1, late 2), target, offset x,
	 * offset y, width, height, item count`, and four numbers per item: `kind, a, b, c` (instances: first, end;
	 * layer: pass, instance; masked: pass, mask pass or NoPass, instance; host, effect and backdrop: index). Then
	 * the backdrops: their count, and ten numbers each, `copies, x, y, width, height` of the target to copy,
	 * `copy pass, x, y` where it goes, and the late passes `first, end` (RenderCore::backdrop_copy).
	 */
	TArray<uint32> Passes;

	void AddBufferWrite(uint32 Buffer, uint64 Offset, TConstArrayView<uint8> Data);
	void AddTexelWrite(bool bImage, uint32 X, uint32 Y, uint32 Width, uint32 Height, TConstArrayView<uint8> Pixels);
	/** The bytes of buffer and texel writes the frame copies. */
	uint64 UploadBytes() const;
};

/**
 * Draws one RenderCore's frames. Its buffers and atlases persist between frames, so each frame copies only what
 * the core's writes say changed. Used on the render thread only.
 */
class SPRIGRENDER_API FSprigRenderer
{
public:
	/**
	 * Adds the passes that grow the buffers and atlases, copy Frame's writes and draw its passes into Target, which
	 * is cleared to transparent first. The graph takes the frame: its passes may run after this returns.
	 */
	void Render(FRDGBuilder& GraphBuilder, FSprigFrame&& Frame, FRDGTextureRef Target);

	/** Items it skipped since it was made: host canvases and registered effects (their pipelines aren't ported). */
	uint32 Unsupported() const { return UnsupportedItems; }

private:
	TRefCountPtr<FRDGPooledBuffer> Buffers[SprigBuffer::Count];
	uint64 BufferSizes[SprigBuffer::Count] = {};
	TRefCountPtr<IPooledRenderTarget> Atlas;
	TRefCountPtr<IPooledRenderTarget> Images;
	/** The 1 by 1 transparent texture an item without a layer or mask binds. */
	TRefCountPtr<IPooledRenderTarget> Empty;
	uint32 UnsupportedItems = 0;
};
