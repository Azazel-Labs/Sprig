#include "SSprigView.h"

#include "Engine/TextureRenderTarget2D.h"
#include "Framework/Application/SlateApplication.h"
#include "Rendering/DrawElements.h"

#include "SprigViewBase.h"

void SSprigView::Construct(const FArguments& InArgs, USprigViewBase* InOwner)
{
	Owner = InOwner;
	Brush.DrawAs = ESlateBrushDrawType::Image;
	Brush.Tiling = ESlateBrushTileType::NoTile;
	SetCanTick(true);
}

void SSprigView::Tick(const FGeometry& AllottedGeometry, const double InCurrentTime, const float InDeltaTime)
{
	USprigViewBase* View = Owner.Get();
	if (!View)
	{
		return;
	}
	if (Start < 0.0)
	{
		Start = InCurrentTime;
	}
	// Slate's units are CSS pixels; its scale (the DPI scale) is Sprig's pixels per CSS pixel.
	const float Scale = FMath::Max(AllottedGeometry.Scale, 0.01f);
	const FVector2D Local = AllottedGeometry.GetLocalSize();
	const int32 Width = FMath::Max(1, FMath::RoundToInt(Local.X * Scale));
	const int32 Height = FMath::Max(1, FMath::RoundToInt(Local.Y * Scale));
	View->TickView(Width, Height, Scale, InCurrentTime - Start);
}

int32 SSprigView::OnPaint(const FPaintArgs& Args, const FGeometry& AllottedGeometry, const FSlateRect& MyCullingRect,
	FSlateWindowElementList& OutDrawElements, int32 LayerId, const FWidgetStyle& InWidgetStyle, bool bParentEnabled) const
{
	USprigViewBase* View = Owner.Get();
	UTextureRenderTarget2D* Target = View ? View->GetTarget(0) : nullptr;
	if (!Target)
	{
		return LayerId;
	}
	Brush.SetResourceObject(Target);
	Brush.ImageSize = AllottedGeometry.GetLocalSize();
	// The target holds premultiplied, sRGB-encoded color, as Sprig blends: drawn as it is.
	FSlateDrawElement::MakeBox(OutDrawElements, LayerId, AllottedGeometry.ToPaintGeometry(), &Brush,
		ESlateDrawEffect::PreMultipliedAlpha | ESlateDrawEffect::NoGamma, FLinearColor::White);
	return LayerId + 1;
}

FReply SSprigView::Pointer(int32 Phase, const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	USprigViewBase* View = Owner.Get();
	if (!View)
	{
		return FReply::Unhandled();
	}
	const FVector2D At = MyGeometry.AbsoluteToLocal(MouseEvent.GetScreenSpacePosition());
	const FKey Button = MouseEvent.GetEffectingButton();
	const int32 Index = Button == EKeys::RightMouseButton ? 1
		: Button == EKeys::MiddleMouseButton ? 2
		: Button == EKeys::ThumbMouseButton ? 3
		: Button == EKeys::ThumbMouseButton2 ? 4
		: 0;
	const bool bTaken = View->PointerInput(Phase, (float)At.X, (float)At.Y, Index);
	const bool bCaptured = HasMouseCapture();
	if (Phase == 1 && bTaken)
	{
		return FReply::Handled().CaptureMouse(SharedThis(this)).SetUserFocus(SharedThis(this), EFocusCause::Mouse);
	}
	if (Phase == 2 && bCaptured)
	{
		return FReply::Handled().ReleaseMouseCapture();
	}
	// While a press the page took is held, the page has the pointer.
	return (bTaken && Phase != 0) || bCaptured ? FReply::Handled() : FReply::Unhandled();
}

FReply SSprigView::OnMouseMove(const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	return Pointer(0, MyGeometry, MouseEvent);
}

FReply SSprigView::OnMouseButtonDown(const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	return Pointer(1, MyGeometry, MouseEvent);
}

FReply SSprigView::OnMouseButtonUp(const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	return Pointer(2, MyGeometry, MouseEvent);
}

FReply SSprigView::OnMouseButtonDoubleClick(const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	// Slate sends a double click in place of the second press; Sprig counts clicks itself.
	return Pointer(1, MyGeometry, MouseEvent);
}

void SSprigView::OnMouseLeave(const FPointerEvent& MouseEvent)
{
	if (USprigViewBase* View = Owner.Get(); View && !HasMouseCapture())
	{
		View->PointerInput(3, 0.0f, 0.0f, 0);
	}
}

FReply SSprigView::OnMouseWheel(const FGeometry& MyGeometry, const FPointerEvent& MouseEvent)
{
	USprigViewBase* View = Owner.Get();
	if (!View)
	{
		return FReply::Unhandled();
	}
	const FVector2D At = MyGeometry.AbsoluteToLocal(MouseEvent.GetScreenSpacePosition());
	View->PointerInput(0, (float)At.X, (float)At.Y, 0);
	// Slate's wheel delta is positive away from the user (scrolling up); Sprig's dy is positive scrolling down.
	const float Lines = -MouseEvent.GetWheelDelta();
	const bool bSideways = MouseEvent.IsShiftDown();
	return View->WheelInput(bSideways ? Lines : 0.0f, bSideways ? 0.0f : Lines) ? FReply::Handled() : FReply::Unhandled();
}

bool SSprigView::Key(const FKeyEvent& InKeyEvent, bool bDown)
{
	USprigViewBase* View = Owner.Get();
	if (!View)
	{
		return false;
	}
	const FModifierKeysState& Mods = InKeyEvent.GetModifierKeys();
	const int32 ModBits = (Mods.IsShiftDown() ? 1 : 0) | (Mods.IsControlDown() ? 2 : 0) | (Mods.IsAltDown() ? 4 : 0)
		| (Mods.IsCommandDown() ? 8 : 0);
	const uint32 Char = InKeyEvent.GetCharacter();
	FString Character;
	if (Char >= 32 && Char != 127 && Char < 0xD800)
	{
		Character.AppendChar((TCHAR)Char);
	}
	return View->KeyInput(InKeyEvent.GetKey().GetFName().ToString(), Character, bDown, InKeyEvent.IsRepeat(), ModBits);
}

FReply SSprigView::OnKeyDown(const FGeometry& MyGeometry, const FKeyEvent& InKeyEvent)
{
	return Key(InKeyEvent, true) ? FReply::Handled() : FReply::Unhandled();
}

FReply SSprigView::OnKeyUp(const FGeometry& MyGeometry, const FKeyEvent& InKeyEvent)
{
	return Key(InKeyEvent, false) ? FReply::Handled() : FReply::Unhandled();
}

FReply SSprigView::OnKeyChar(const FGeometry& MyGeometry, const FCharacterEvent& InCharacterEvent)
{
	USprigViewBase* View = Owner.Get();
	const TCHAR Char = InCharacterEvent.GetCharacter();
	if (!View || Char < 32 || Char == 127)
	{
		return FReply::Unhandled();
	}
	FString Text;
	if (Char >= 0xD800 && Char < 0xDC00)
	{
		HighSurrogate = Char;
		return FReply::Handled();
	}
	if (Char >= 0xDC00 && Char < 0xE000)
	{
		if (HighSurrogate == 0)
		{
			return FReply::Unhandled();
		}
		Text.AppendChar(HighSurrogate);
		HighSurrogate = 0;
	}
	Text.AppendChar(Char);
	return View->TextInput(Text) ? FReply::Handled() : FReply::Unhandled();
}

FReply SSprigView::OnFocusReceived(const FGeometry& MyGeometry, const FFocusEvent& InFocusEvent)
{
	if (USprigViewBase* View = Owner.Get())
	{
		View->FocusChanged(true);
	}
	return FReply::Handled();
}

void SSprigView::OnFocusLost(const FFocusEvent& InFocusEvent)
{
	if (USprigViewBase* View = Owner.Get())
	{
		View->FocusChanged(false);
	}
}

FCursorReply SSprigView::OnCursorQuery(const FGeometry& MyGeometry, const FPointerEvent& CursorEvent) const
{
	USprigViewBase* View = Owner.Get();
	return View ? FCursorReply::Cursor(View->GetCursor()) : FCursorReply::Unhandled();
}
