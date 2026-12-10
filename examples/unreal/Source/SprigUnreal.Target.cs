using UnrealBuildTool;

public class SprigUnrealTarget : TargetRules
{
	public SprigUnrealTarget(TargetInfo Target) : base(Target)
	{
		Type = TargetType.Game;
		DefaultBuildSettings = BuildSettingsVersion.Latest;
		IncludeOrderVersion = EngineIncludeOrderVersion.Latest;
		ExtraModuleNames.Add("SprigUnrealGame");
	}
}
