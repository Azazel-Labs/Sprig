/* A custom C effect: typed CSS inputs, antialiased shapes and explicit host-data ownership. */
#include "sprig.h"
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct EffectData { unsigned *released; } EffectData;

static float reach(const SprigEffectValue *inputs, size_t count, void *data) {
    (void)count; (void)data;
    return fmaxf(inputs[0].number, 0.0f) + 4.0f;
}

static SprigStatus paint(SprigFx *fx, const SprigEffectFrame *frame, void *data) {
    SprigFxPoint center;
    SprigFxPaint fill = {0, 0, 0, 0, 0, false, false};
    (void)data;
    center.x = frame->rect.x + frame->rect.width * 0.5f + (float)sin(frame->time) * 12.0f;
    center.y = frame->rect.y + frame->rect.height * 0.5f;
    fill.color = frame->inputs[1].color;
    fill.glow_radius = 3.0f;
    fill.glow_strength = 0.2f;
    return sprig_fx_disc(fx, center, fmaxf(frame->inputs[0].number, 0.0f), fill);
}

static void release(void *data) {
    EffectData *owned = (EffectData *)data;
    ++*owned->released;
    free(owned);
}

static uint64_t image_hash(SprigDocument *doc) {
    SprigImage image = {0, 0, NULL, 0};
    uint64_t hash = UINT64_C(14695981039346656037);
    size_t i;
    assert(sprig_document_render_cpu(doc, &image) == SPRIG_OK);
    for (i = 0; i < image.len; ++i) hash = (hash ^ image.pixels[i]) * UINT64_C(1099511628211);
    sprig_image_free(&image);
    return hash;
}

int main(void) {
    const char *html = "<body style='margin:0;background:#101020'><div id='dot' "
        "style='width:100px;height:80px;effect:pulse;--pulse-radius:9px;--pulse-color:gold'></div></body>";
    SprigDocument *doc = sprig_document_from_html(html, SPRIG_NUL);
    SprigCore *core = sprig_core_new(1024);
    SprigEffectParam params[] = {
        { {"radius", SPRIG_NUL}, SPRIG_EFFECT_LENGTH, {5.0f, 0} },
        { {"color", SPRIG_NUL}, SPRIG_EFFECT_COLOR, {0, UINT32_C(0xffffffff)} }
    };
    SprigStr name = {"pulse", SPRIG_NUL};
    unsigned released = 0;
    EffectData *data = (EffectData *)malloc(sizeof(*data));
    uint64_t first, animated;
    assert(doc && core && data);
    data->released = &released;
    assert(sprig_document_register_effect(doc, name, params, 2, reach, paint, release, data) == SPRIG_OK);
    assert(sprig_document_update(doc, 200, 160, 2.0f) != SPRIG_DAMAGE_ERROR);
    assert(sprig_core_update(core, doc) == SPRIG_OK);
    first = image_hash(doc);
    assert(sprig_document_set_time(doc, 1.0) == SPRIG_OK);
    assert(sprig_document_update(doc, 200, 160, 2.0f) != SPRIG_DAMAGE_ERROR);
    assert(sprig_core_update(core, doc) == SPRIG_OK);
    animated = image_hash(doc);
    assert(first != animated);
    {
        SprigNode dot = sprig_document_element(doc, "dot", SPRIG_NUL);
        SprigStr radius = {"radius", SPRIG_NUL};
        SprigEffectValue value = {17.0f, 0};
        assert(sprig_document_set_effect_input(doc, dot, name, radius, SPRIG_EFFECT_LENGTH, value) == SPRIG_OK);
        assert(sprig_document_update(doc, 200, 160, 2.0f) != SPRIG_DAMAGE_ERROR);
        assert(image_hash(doc) != animated);
        assert(sprig_document_clear_effect_input(doc, dot, name, radius) == SPRIG_OK);
        assert(sprig_document_update(doc, 200, 160, 2.0f) != SPRIG_DAMAGE_ERROR);
        assert(image_hash(doc) == animated);
    }
    assert(sprig_document_unregister_effect(doc, "pulse", SPRIG_NUL));
    assert(sprig_document_update(doc, 200, 160, 2.0f) != SPRIG_DAMAGE_ERROR);
    assert(image_hash(doc) != animated);
    sprig_document_free(doc);
    sprig_core_free(core);
    assert(released == 1);
    puts("Custom C effect: CSS and typed inputs, animation, CPU rendering and final release passed.");
    return 0;
}
