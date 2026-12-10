#include "Interfaces/IPluginManager.h"
#include "Misc/Paths.h"
#include "Modules/ModuleManager.h"
#include "ShaderCore.h"

#include "SprigShaders.h"

IMPLEMENT_GLOBAL_SHADER(FSprigPaintVS, "/Plugin/SprigUnreal/Private/SprigPaint.usf", "MainVS", SF_Vertex);
IMPLEMENT_GLOBAL_SHADER(FSprigPaintPS, "/Plugin/SprigUnreal/Private/SprigPaint.usf", "MainPS", SF_Pixel);

/** Maps the plugin's Shaders folder to /Plugin/SprigUnreal, before the engine compiles its global shaders. */
class FSprigRenderModule : public IModuleInterface
{
public:
	virtual void StartupModule() override
	{
		const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("SprigUnreal"));
		check(Plugin.IsValid());
		AddShaderSourceDirectoryMapping(TEXT("/Plugin/SprigUnreal"), FPaths::Combine(Plugin->GetBaseDir(), TEXT("Shaders")));
	}
};

IMPLEMENT_MODULE(FSprigRenderModule, SprigRender)
