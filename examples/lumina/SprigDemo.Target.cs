using LuminaBuildTool.Configuration;

public class SprigDemoTarget : LuminaTargetRules
{
    public SprigDemoTarget(TargetInfo Target)
        : base(Target)
    {
        Type = Target.Type;
        LaunchModuleName = "SprigDemo";

        PreBuildTargetNames.Add("Reflector");

        bMonolithic = false;
        bBuildByDefault = false;
    }
}
