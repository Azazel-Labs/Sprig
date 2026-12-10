// The demo: in every game world, a cube spins under a USprigView showing Pages/demo.html over the whole viewport.
// The page takes the pointer and keys where it has something; the game gets them everywhere else.
//
// -SprigSelftest on the command line runs the selftest once the page has drawn a few frames, logs its line
// ("SPRIG SELFTEST: PASS ..." or "... FAIL ...") and quits with exit code 0 when it passed, 1 when it didn't.
// -SprigShot=<file.png> saves a screenshot of the viewport, the page over the scene, first (and quits after it
// when there's no selftest).

#pragma once

#include "CoreMinimal.h"
#include "Subsystems/WorldSubsystem.h"
#include "SprigDemo.generated.h"

class AActor;
class USprigView;

UCLASS()
class USprigDemo : public UTickableWorldSubsystem
{
	GENERATED_BODY()

public:
	virtual void OnWorldBeginPlay(UWorld& InWorld) override;
	virtual void Tick(float DeltaTime) override;
	virtual TStatId GetStatId() const override;
	virtual void Deinitialize() override;

protected:
	virtual bool DoesSupportWorldType(const EWorldType::Type WorldType) const override;

private:
	UPROPERTY(Transient)
	TObjectPtr<USprigView> View;

	UPROPERTY(Transient)
	TObjectPtr<AActor> Cube;

	bool bSelftest = false;
	FString Shot;
	int32 Frames = 0;
	double Spin = 0.0;
};
