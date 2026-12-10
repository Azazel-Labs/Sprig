#include "SprigDemo.h"

#include "Engine/GameViewportClient.h"
#include "Engine/StaticMesh.h"
#include "Engine/StaticMeshActor.h"
#include "Engine/World.h"
#include "Components/StaticMeshComponent.h"
#include "Framework/Application/SlateApplication.h"
#include "GameFramework/PlayerController.h"
#include "Misc/CommandLine.h"
#include "Misc/Paths.h"
#include "UnrealClient.h"

#include "Ferreal/SprigView.h"

DEFINE_LOG_CATEGORY_STATIC(LogSprigDemo, Log, All);

/** Frames drawn before the screenshot: the page and the scene settle first. */
static constexpr int32 ShotAfter = 30;
/** Frames drawn before the selftest runs, after the screenshot's. */
static constexpr int32 SelftestAfter = 40;

bool USprigDemo::DoesSupportWorldType(const EWorldType::Type WorldType) const
{
	return WorldType == EWorldType::Game || WorldType == EWorldType::PIE;
}

void USprigDemo::OnWorldBeginPlay(UWorld& InWorld)
{
	Super::OnWorldBeginPlay(InWorld);
	bSelftest = FParse::Param(FCommandLine::Get(), TEXT("SprigSelftest"));
	FParse::Value(FCommandLine::Get(), TEXT("SprigShot="), Shot);

	// Something for the page to be over: a cube in front of the camera, turning.
	if (UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("/Engine/BasicShapes/Cube.Cube")))
	{
		FActorSpawnParameters Spawn;
		Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AStaticMeshActor* Actor = InWorld.SpawnActor<AStaticMeshActor>(FVector(400.0, 0.0, 150.0), FRotator::ZeroRotator, Spawn);
		if (Actor)
		{
			Actor->SetMobility(EComponentMobility::Movable);
			Actor->GetStaticMeshComponent()->SetStaticMesh(Mesh);
			Cube = Actor;
		}
	}

	View = NewObject<USprigView>(this);
	const FString Page = FPaths::ConvertRelativePathToFull(FPaths::ProjectDir() / TEXT("Pages/demo.html"));
	if (!View->OpenPage(Page))
	{
		UE_LOG(LogSprigDemo, Error, TEXT("Sprig: couldn't open %s"), *Page);
	}
	if (UGameViewportClient* Viewport = InWorld.GetGameViewport())
	{
		View->AddToViewport(Viewport);
	}
	if (APlayerController* Player = InWorld.GetFirstPlayerController())
	{
		Player->SetShowMouseCursor(true);
		FInputModeGameAndUI Mode;
		Mode.SetHideCursorDuringCapture(false);
		Mode.SetLockMouseToViewportBehavior(EMouseLockMode::DoNotLock);
		Player->SetInputMode(Mode);
	}
}

void USprigDemo::Tick(float DeltaTime)
{
	Super::Tick(DeltaTime);
	Spin += DeltaTime * 45.0;
	if (Cube)
	{
		Cube->SetActorRotation(FRotator(Spin * 0.5, Spin, 0.0));
	}
	if (!View || (!bSelftest && Shot.IsEmpty()))
	{
		return;
	}
	++Frames;
	if (Frames == ShotAfter && !Shot.IsEmpty())
	{
		// With the UI: the page is Slate content over the scene.
		FScreenshotRequest::RequestScreenshot(FPaths::ConvertRelativePathToFull(Shot), true, false);
		UE_LOG(LogSprigDemo, Display, TEXT("Sprig: screenshot to %s"), *Shot);
	}
	if (Frames != SelftestAfter)
	{
		return;
	}
	if (!bSelftest)
	{
		FPlatformMisc::RequestExitWithStatus(false, 0);
		return;
	}
	const FString Report = View->RunSelftest();
	const bool bPassed = Report.StartsWith(TEXT("PASS"));
	UE_LOG(LogSprigDemo, Display, TEXT("SPRIG SELFTEST: %s"), *Report);
	// Also on stdout as one line, for a script reading the output without Unreal's log prefixes.
	FPlatformMisc::LocalPrint(*FString::Printf(TEXT("SPRIG SELFTEST: %s\n"), bPassed ? TEXT("PASS") : TEXT("FAIL")));
	FPlatformMisc::RequestExitWithStatus(false, bPassed ? 0 : 1);
}

TStatId USprigDemo::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(USprigDemo, STATGROUP_Tickables);
}

void USprigDemo::Deinitialize()
{
	if (View)
	{
		View->RemoveFromViewport();
	}
	View = nullptr;
	Super::Deinitialize();
}
