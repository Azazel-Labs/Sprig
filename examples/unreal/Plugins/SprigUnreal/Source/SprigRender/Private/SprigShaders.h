// Sprig's paint pipeline as Unreal global shaders: Shaders/Private/SprigPaint.usf, its vertex and pixel entry
// points sharing one parameter struct.

#pragma once

#include "CoreMinimal.h"
#include "GlobalShader.h"
#include "ShaderCompilerCore.h"
#include "ShaderParameterStruct.h"

/** What a paint draw binds: Sprig's buffers and textures as RHI resources, set per draw inside a raster pass. */
BEGIN_SHADER_PARAMETER_STRUCT(FSprigPaintParameters, )
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigInstances)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigColors)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigColds)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigClips)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigStops)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigXforms)
	SHADER_PARAMETER_SRV(ByteAddressBuffer, SprigGlobals)
	SHADER_PARAMETER_TEXTURE(Texture2D, SprigAtlas)
	SHADER_PARAMETER_TEXTURE(Texture2D, SprigImages)
	SHADER_PARAMETER_TEXTURE(Texture2D, SprigLayer)
	SHADER_PARAMETER_TEXTURE(Texture2D, SprigMaskLayer)
	SHADER_PARAMETER(uint32, SprigFirstInstance)
	SHADER_PARAMETER(uint32, SprigGlobalsOffset)
END_SHADER_PARAMETER_STRUCT()

/** Sprig's math is naga's HLSL, which Sprig checks with dxc (HLSL 2018 and 2021), not fxc: compiled with dxc. */
inline void SprigCompilationEnvironment(FShaderCompilerEnvironment& OutEnvironment)
{
	OutEnvironment.CompilerFlags.Add(CFLAG_ForceDXC);
}

class FSprigPaintVS : public FGlobalShader
{
public:
	DECLARE_GLOBAL_SHADER(FSprigPaintVS);
	using FParameters = FSprigPaintParameters;
	SHADER_USE_PARAMETER_STRUCT(FSprigPaintVS, FGlobalShader);

	static bool ShouldCompilePermutation(const FGlobalShaderPermutationParameters& Parameters)
	{
		return IsFeatureLevelSupported(Parameters.Platform, ERHIFeatureLevel::SM5);
	}

	static void ModifyCompilationEnvironment(const FGlobalShaderPermutationParameters& Parameters, FShaderCompilerEnvironment& OutEnvironment)
	{
		SprigCompilationEnvironment(OutEnvironment);
	}
};

class FSprigPaintPS : public FGlobalShader
{
public:
	DECLARE_GLOBAL_SHADER(FSprigPaintPS);
	using FParameters = FSprigPaintParameters;
	SHADER_USE_PARAMETER_STRUCT(FSprigPaintPS, FGlobalShader);

	static bool ShouldCompilePermutation(const FGlobalShaderPermutationParameters& Parameters)
	{
		return IsFeatureLevelSupported(Parameters.Platform, ERHIFeatureLevel::SM5);
	}

	static void ModifyCompilationEnvironment(const FGlobalShaderPermutationParameters& Parameters, FShaderCompilerEnvironment& OutEnvironment)
	{
		SprigCompilationEnvironment(OutEnvironment);
	}
};
