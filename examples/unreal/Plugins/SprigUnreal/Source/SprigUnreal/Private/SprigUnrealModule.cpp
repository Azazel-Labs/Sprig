#include "Modules/ModuleManager.h"
#include "Ferreal/FerrealSprigUnreal.h"

class FSprigUnrealModule : public IModuleInterface
{
public:
	virtual void StartupModule() override
	{
		Ferreal::SprigUnreal::Register();
	}
};

IMPLEMENT_MODULE(FSprigUnrealModule, SprigUnreal)
