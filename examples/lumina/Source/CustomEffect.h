#pragma once
#include <sprig.h>
#include <algorithm>
#include <cmath>

// A host-authored effect. CSS resolves its typed inputs; the callback emits Sprig shapes, not GPU commands.
// No mutable global state: CPU and GPU preparation may evaluate it concurrently or more than once.
namespace CustomEffect
{
    inline float Reach(const SprigEffectValue* Inputs, size_t, void*)
    {
        return 12.0f + std::max(Inputs[1].number, 0.0f);
    }

    inline SprigStatus Paint(SprigFx* Fx, const SprigEffectFrame* Frame, void*)
    {
        const float X = Frame->rect.x, Y = Frame->rect.y;
        const float Radius = std::max(Frame->inputs[1].number, 0.0f);
        const float Turn = (float)(Frame->time * Frame->inputs[2].number);
        SprigFxPaint Paint {};
        Paint.color = Frame->inputs[0].color;
        Paint.glow_radius = 3.0f;
        Paint.glow_strength = 0.3f;
        SprigFxStroke Stroke {};
        Stroke.paint = Paint;
        Stroke.width = 2.5f;
        const SprigFxPoint Center { X + Frame->rect.width * 0.5f, Y + Frame->rect.height * 0.5f };
        sprig_fx_ring(Fx, Center, 23.0f, Stroke);
        sprig_fx_arc(Fx, Center, 30.0f, Turn, 1.7f, Stroke);
        sprig_fx_disc(Fx, { Center.x + 23.0f * std::cos(Turn), Center.y + 23.0f * std::sin(Turn) }, Radius, Paint);
        SprigFxPaint Fill = Paint;
        Fill.gradient = true;
        Fill.end_color = 0x30ffffff;
        sprig_fx_pie(Fx, { X + 30.0f, Center.y }, 19.0f, -0.8f, 1.6f, Fill);
        sprig_fx_rect(Fx, { X + 6.0f, Y + 7.0f }, { 15.0f, 8.0f }, 3.0f, Paint);
        sprig_fx_rect_stroke(Fx, { X + 178.0f, Y + 6.0f }, { 30.0f, 16.0f }, 5.0f, Stroke);
        Stroke.paint.gradient = true;
        Stroke.paint.end_color = 0xff8855ff;
        Stroke.dash_on = 5.0f;
        Stroke.dash_off = 3.0f;
        Stroke.dash_phase = Turn;
        const SprigFxPoint Points[] = { {X - 10, Y + 62}, {X + 40, Y + 70}, {X + 80, Y + 60} };
        const float Widths[] = { 1.0f, 4.0f, 2.0f };
        sprig_fx_polyline(Fx, Points, Widths, 3, false, Stroke);
        return sprig_fx_line(Fx, {X + 170, Y + 60}, {X + 220, Y + 70}, Stroke);
    }

    inline SprigStatus Register(SprigDocument* Doc)
    {
        const SprigEffectParam Params[] = {
            { {"color", SPRIG_NUL}, SPRIG_EFFECT_COLOR, {0, 0xffefdf72} },
            { {"radius", SPRIG_NUL}, SPRIG_EFFECT_LENGTH, {7.0f, 0} },
            { {"speed", SPRIG_NUL}, SPRIG_EFFECT_NUMBER, {1.2f, 0} },
        };
        return sprig_document_register_effect(Doc, {"orbit", SPRIG_NUL}, Params, 3, Reach, Paint, nullptr, nullptr);
    }
}
