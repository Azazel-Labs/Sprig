// Sprig's paint shader as an Unreal global shader, and the render-graph backend that draws a RenderCore's frames
// with it. Plain C++: it loads at PostConfigInit, before the engine compiles its global shaders, which a module of
// Rust classes can't (Ferreal registers its classes with the engine's object system, which isn't up yet).

using System.IO;
using UnrealBuildTool;

public class SprigRender : ModuleRules
{
	public SprigRender(ReadOnlyTargetRules Target) : base(Target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;
		PublicDependencyModuleNames.AddRange(new string[] { "Core", "RenderCore", "RHI" });
		PrivateDependencyModuleNames.AddRange(new string[] { "CoreUObject", "Projects" });
		CopyShaderMath();
	}

	/// <summary>
	/// Copies the paint shader's math, crates/sprig-capi/shaders/sprig_paint.hlsl (written by sprig-capi-gen from
	/// the WGSL the wgpu renderer runs), into the plugin's shaders as SprigPaintMath.ush: Unreal compiles only
	/// .usf and .ush files from a mapped folder. The copy is rewritten only when the math changed. Outside Sprig's
	/// repository (the plugin copied elsewhere), the copy already there is used.
	/// </summary>
	private void CopyShaderMath()
	{
		string Source = Path.GetFullPath(Path.Combine(ModuleDirectory, "..", "..", "..", "..", "..", "..", "crates", "sprig-capi", "shaders", "sprig_paint.hlsl"));
		string Copy = Path.GetFullPath(Path.Combine(ModuleDirectory, "..", "..", "Shaders", "Private", "SprigPaintMath.ush"));
		if (!File.Exists(Source))
		{
			if (!File.Exists(Copy))
			{
				throw new BuildException("SprigRender: neither " + Source + " nor its copy " + Copy + " exists");
			}
			return;
		}
		ExternalDependencies.Add(Source);
		string Text = File.ReadAllText(Source);
		if (!File.Exists(Copy) || File.ReadAllText(Copy) != Text)
		{
			Directory.CreateDirectory(Path.GetDirectoryName(Copy));
			File.WriteAllText(Copy, Text);
		}
	}
}
