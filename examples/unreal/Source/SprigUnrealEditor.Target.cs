using UnrealBuildTool;

public class SprigUnrealEditorTarget : TargetRules
{
	public SprigUnrealEditorTarget(TargetInfo Target) : base(Target)
	{
		Type = TargetType.Editor;
		DefaultBuildSettings = BuildSettingsVersion.Latest;
		IncludeOrderVersion = EngineIncludeOrderVersion.Latest;
		ExtraModuleNames.Add("SprigUnrealGame");
	}
}
