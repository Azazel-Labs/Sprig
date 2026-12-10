// The demo game: a world subsystem that puts a USprigView over a spinning cube, and runs the selftest when asked.

using UnrealBuildTool;

public class SprigUnrealGame : ModuleRules
{
	public SprigUnrealGame(ReadOnlyTargetRules Target) : base(Target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;
		PublicDependencyModuleNames.AddRange(new string[] { "Core", "CoreUObject", "Engine" });
		PrivateDependencyModuleNames.AddRange(new string[] { "SprigUnreal", "Slate", "SlateCore", "RenderCore" });
	}
}
