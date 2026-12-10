/*
 * Sprig from C: a page, its input, and a backend that draws it.
 *
 * This program embeds Sprig the way an engine would. It makes a document from HTML, sends it pointer, wheel and
 * text input, and runs the render core each frame. Its backend follows the contract in sprig.h step by step, but
 * draws on the CPU instead of a GPU: each step says what a GPU backend does in its place. The fragment shading
 * below is a port of part of the paint shader (sprig_shader_wgsl), enough for this page: fills, borders, glyphs,
 * layers, clips, fades and transforms. Every frame is checked against Sprig's own CPU renderer, so the program
 * exits nonzero if the backend contract and the records drift apart.
 *
 * Build the static library, then compile this file against it (from the repository root):
 *
 *   cargo build -p sprig-capi --release
 *
 *   Linux (gcc or clang):
 *     cc -std=c99 -O2 -Wall -Wextra examples/c/main.c -Icrates/sprig-capi/include \
 *        target/release/libsprig_capi.a -lpthread -ldl -lm -o sprig-c
 *   Windows (MSVC, from a developer prompt):
 *     cl /O2 /W3 examples\c\main.c /Icrates\sprig-capi\include target\release\sprig_capi.lib ^
 *        kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib /Fe:sprig-c.exe
 *   Windows (clang, MSVC target):
 *     clang -std=c99 -O2 -Wall -Wextra -D_CRT_SECURE_NO_WARNINGS examples/c/main.c -Icrates/sprig-capi/include ^
 *        target/release/sprig_capi.lib -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization ^
 *        -o sprig-c.exe
 *
 * The system libraries the static library needs on each platform (macOS included) are printed by
 *   cargo rustc -p sprig-capi --release --crate-type staticlib -- --print native-static-libs
 *
 * Run it as `sprig-c` to check every frame, or `sprig-c out-dir` to also write each frame as a PPM image there.
 */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "sprig.h"

/* The page: a panel with a button, a text field, a scrolling list, a faded note, an isolated layer, a rounded
 * clip, a tilted badge, two canvases the host draws in, one rounded, and frosted glass over the note and the layer. It
 * uses nothing this backend doesn't draw: no shadows, gradients, masks or effects. */
static const char PAGE[] =
    "<!doctype html><html><head><style>"
    "body { margin: 0; background: #1d2129; color: #e8e8e8; font: 15px sans-serif; }"
    "h1 { position: absolute; left: 16px; top: 8px; margin: 0; font-size: 20px; color: #ffffff; }"
    "#go { position: absolute; left: 16px; top: 44px; width: 120px; height: 34px; background: #2f8f5b;"
    "      color: #ffffff; border: 2px solid #9fe0bb; border-radius: 8px; font: 15px sans-serif; }"
    "#go:hover { background: #c4632f; border-color: #ffd0b0; }"
    "#status { position: absolute; left: 150px; top: 52px; }"
    "#name { position: absolute; left: 16px; top: 92px; width: 180px; height: 22px; background: #ffffff;"
    "        color: #111111; border: 1px solid #888888; font: 15px sans-serif; }"
    ".list { position: absolute; left: 16px; top: 128px; width: 180px; height: 96px; overflow: auto;"
    "        background: #262b35; border-radius: 10px; }"
    ".row { height: 24px; padding-left: 8px; border-bottom: 1px dashed #4a5262; }"
    ".note { position: absolute; left: 220px; top: 92px; width: 150px; padding: 6px; background: #3b4a6b;"
    "        opacity: 0.6; }"
    ".layer { position: absolute; left: 220px; top: 150px; width: 150px; height: 40px; isolation: isolate;"
    "         opacity: 0.8; background: #6b3b5a; }"
    ".layer span { position: absolute; left: 10px; top: 10px; }"
    ".badge { position: absolute; left: 300px; top: 14px; padding: 2px 8px; background: #d9b74a;"
    "         color: #1d2129; border-radius: 6px; transform: rotate(-8deg); }"
    ".moved { position: absolute; left: 230px; top: 205px; transform: translate(12px, 3px); color: #9fc4ff; }"
    "canvas { position: absolute; top: 236px; width: 120px; height: 36px; }"
    "#flat { left: 16px; }"
    "#round { left: 150px; border-radius: 12px; }"
    ".glass { position: absolute; left: 196px; top: 118px; width: 130px; height: 44px; border-radius: 8px;"
    "         backdrop-filter: blur(3px) saturate(1.6); background: rgba(255, 255, 255, 0.15); }"
    "</style></head><body>"
    "<h1>Sprig from C</h1><span class=\"badge\">new</span>"
    "<button id=\"go\">Press me</button><span id=\"status\">Not pressed</span>"
    "<input id=\"name\">"
    "<div class=\"list\" id=\"list\">"
    "<div class=\"row\">One</div><div class=\"row\">Two</div><div class=\"row\">Three</div>"
    "<div class=\"row\">Four</div><div class=\"row\">Five</div><div class=\"row\">Six</div>"
    "<div class=\"row\">Seven</div><div class=\"row\">Eight</div><div class=\"row\">Nine</div>"
    "</div>"
    "<div class=\"note\">Faded by opacity, with no layer</div>"
    "<div class=\"layer\"><span>An isolated layer</span></div>"
    "<span class=\"moved\">Moved by a transform</span>"
    "<canvas id=\"flat\"></canvas><canvas id=\"round\"></canvas><div class=\"glass\"></div>"
    "</body></html>";

enum { WIDTH = 400, HEIGHT = 284 };

static const char *out_dir;
static int frame_number;

/* Stops with Sprig's last error when a call fails. */
static void fail(const char *what) {
    SprigStr e = sprig_last_error();
    fprintf(stderr, "FAILED: %s (status %u: %.*s)\n", what, sprig_last_status(), (int)e.len, e.ptr ? e.ptr : "");
    exit(1);
}

static void check(int ok, const char *what) {
    if (!ok) {
        fail(what);
    }
}

static void check_status(SprigStatus s, const char *what) {
    if (s != SPRIG_OK) {
        fail(what);
    }
}

/* ---------------------------------------------------------------------------------------------------------------
 * The backend's resources. A GPU backend has the same things as GPU objects: nine buffers, an R8 atlas texture,
 * one RGBA8 texture per layer target, and its own render target.
 */

typedef struct {
    uint8_t *data;
    size_t size;
} Buffer;

/* An RGBA8 texture, premultiplied, as a non-sRGB GPU target holds it. */
typedef struct {
    uint32_t width, height;
    uint8_t *rgba;
} Texture;

static Buffer buffers[SPRIG_BUFFER_COUNT];
static uint8_t *atlas;
static uint32_t atlas_side;
static Texture *layers; /* layers[t - 1] is the texture of target t */
static size_t layer_count; /* allocated */
static size_t target_count; /* in use */
static Texture screen; /* target 0: the backend's own */
static unsigned canvases; /* drawn by the host, in the last frame */
static unsigned unsupported; /* things this backend doesn't draw, in the last frame */
static const char *skipped; /* the last of them */

static void skip(const char *what) {
    unsupported++;
    skipped = what;
}

static void *grow(void *p, size_t bytes) {
    void *q = realloc(p, bytes ? bytes : 1);
    if (!q) {
        fprintf(stderr, "out of memory\n");
        exit(1);
    }
    return q;
}

static void texture_size(Texture *t, uint32_t width, uint32_t height) {
    if (t->width != width || t->height != height || !t->rgba) {
        t->width = width;
        t->height = height;
        t->rgba = grow(t->rgba, (size_t)width * height * 4);
    }
}

/* Step 1 of the contract: make each buffer at least sprig_core_capacity bytes and the atlas
 * sprig_core_atlas_size texels square. A GPU backend creates a bigger buffer (usage: vertex, storage or uniform,
 * plus copy destination) and drops the old one; the core writes a grown buffer's contents whole, so nothing is
 * copied across. A new atlas texture starts empty: the core sends every mask again. */
static void backend_resize(SprigCore *core) {
    for (SprigBuffer b = 0; b < SPRIG_BUFFER_COUNT; b++) {
        size_t need = (size_t)sprig_core_capacity(core, b);
        if (buffers[b].size < need) {
            buffers[b].data = grow(buffers[b].data, need);
            memset(buffers[b].data, 0, need);
            buffers[b].size = need;
        }
    }
    uint32_t side = sprig_core_atlas_size(core);
    if (side != atlas_side) {
        atlas = grow(atlas, (size_t)side * side);
        memset(atlas, 0, (size_t)side * side);
        atlas_side = side;
    }
}

/* Step 2: copy the atlas writes and the buffer writes, in order, then clear them. A GPU backend calls
 * queue.writeTexture / vkCmdCopyBufferToImage / UpdateSubresource for each mask (rows of `width` bytes), and
 * queue.writeBuffer or a staging copy for each byte range. Returns the bytes copied into buffers. */
static size_t backend_upload(SprigCore *core) {
    size_t count = 0, bytes = 0;
    const SprigAtlasWrite *masks = sprig_core_atlas_writes(core, &count);
    for (size_t i = 0; i < count; i++) {
        const SprigAtlasWrite *m = &masks[i];
        check(m->x + m->width <= atlas_side && m->y + m->height <= atlas_side, "an atlas write fits the atlas");
        for (uint32_t row = 0; row < m->height; row++) {
            memcpy(atlas + (size_t)(m->y + row) * atlas_side + m->x, m->pixels + (size_t)row * m->width, m->width);
        }
    }
    const SprigBufferWrite *writes = sprig_core_writes(core, &count);
    for (size_t i = 0; i < count; i++) {
        const SprigBufferWrite *w = &writes[i];
        check(w->buffer < SPRIG_BUFFER_COUNT && w->offset + w->len <= buffers[w->buffer].size,
              "a buffer write fits its buffer");
        memcpy(buffers[w->buffer].data + w->offset, w->data, w->len);
        bytes += w->len;
    }
    check_status(sprig_core_clear_writes(core), "clear the writes");
    return bytes;
}

/* Step 3: a texture for each layer target. A GPU backend makes them RGBA8 unorm (not sRGB), usable as a render
 * attachment and a sampled texture, and may keep them while the sizes stay the same. */
static void backend_targets(SprigCore *core) {
    size_t count = 0;
    const SprigSize *sizes = sprig_core_targets(core, &count);
    if (count > layer_count) {
        layers = grow(layers, count * sizeof *layers);
        memset(layers + layer_count, 0, (count - layer_count) * sizeof *layers);
        layer_count = count;
    }
    for (size_t t = 0; t < count; t++) {
        texture_size(&layers[t], sizes[t].width, sizes[t].height);
    }
    target_count = count;
    SprigView view = sprig_core_view(core);
    texture_size(&screen, view.width, view.height);
}

/* ---------------------------------------------------------------------------------------------------------------
 * Reading the records: what the vertex and fragment shaders read from the buffers. Out-of-range reads give
 * zeros, as a GPU's robust buffer access does.
 */

static void fetch(SprigBuffer b, uint32_t index, size_t stride, void *out, size_t size) {
    size_t at = (size_t)index * stride;
    if (at + size <= buffers[b].size) {
        memcpy(out, buffers[b].data + at, size);
    } else {
        memset(out, 0, size);
    }
}

static SprigInstance instance_at(uint32_t i) {
    SprigInstance r;
    fetch(SPRIG_BUFFER_INSTANCES, i, SPRIG_INSTANCE_STRIDE, &r, sizeof r);
    return r;
}

static uint32_t color_at(uint32_t i) {
    uint32_t c;
    fetch(SPRIG_BUFFER_COLORS, i, SPRIG_COLOR_STRIDE, &c, sizeof c);
    return c;
}

static SprigCold cold_at(uint32_t i) {
    SprigCold r;
    fetch(SPRIG_BUFFER_COLDS, i, SPRIG_COLD_STRIDE, &r, sizeof r);
    return r;
}

static SprigClip clip_at(uint32_t i) {
    SprigClip r;
    fetch(SPRIG_BUFFER_CLIPS, i, SPRIG_CLIP_STRIDE, &r, sizeof r);
    return r;
}

static SprigXform xform_at(uint32_t i) {
    SprigXform r;
    fetch(SPRIG_BUFFER_XFORMS, i, SPRIG_XFORM_STRIDE, &r, sizeof r);
    return r;
}

static uint32_t bits_of(float f) {
    uint32_t u;
    memcpy(&u, &f, sizeof u);
    return u;
}

/* A straight-alpha RGBA8 color, red in the low byte, premultiplied (the shader's `premul`). */
static void premul(uint32_t c, float out[4]) {
    float a = (float)(c >> 24) / 255.0f;
    out[0] = (float)(c & 0xff) / 255.0f * a;
    out[1] = (float)((c >> 8) & 0xff) / 255.0f * a;
    out[2] = (float)((c >> 16) & 0xff) / 255.0f * a;
    out[3] = a;
}

static float atlas_texel(int x, int y) {
    if (x < 0 || y < 0 || (uint32_t)x >= atlas_side || (uint32_t)y >= atlas_side) {
        return 0.0f;
    }
    return (float)atlas[(size_t)y * atlas_side + (size_t)x] / 255.0f;
}

static void texture_load(const Texture *t, int x, int y, float out[4]) {
    if (!t || !t->rgba || x < 0 || y < 0 || (uint32_t)x >= t->width || (uint32_t)y >= t->height) {
        out[0] = out[1] = out[2] = out[3] = 0.0f;
        return;
    }
    const uint8_t *p = t->rgba + ((size_t)y * t->width + (size_t)x) * 4;
    for (int i = 0; i < 4; i++) {
        out[i] = (float)p[i] / 255.0f;
    }
}

/* ---------------------------------------------------------------------------------------------------------------
 * The paint shader's coverage math, ported from sprig_shader_wgsl: the same names, the same steps.
 */

/* Transform record x, composed with its parent's when it only moves from it (the shader's `xform`). */
static SprigXform xform(uint32_t x) {
    SprigXform f = xform_at(x);
    if (f.it[3] == 0.0f) {
        return f;
    }
    SprigXform p = xform_at(bits_of(f.it[2]));
    float dx = f.t[0], dy = f.t[1];
    SprigXform r = p;
    r.t[0] = p.m[0] * dx + p.m[2] * dy + p.t[0];
    r.t[1] = p.m[1] * dx + p.m[3] * dy + p.t[1];
    r.it[0] = p.it[0] - dx;
    r.it[1] = p.it[1] - dy;
    r.it[2] = 0.0f;
    r.it[3] = 0.0f;
    return r;
}

static void to_device(const SprigXform *f, float x, float y, float out[2]) {
    out[0] = f->m[0] * x + f->m[2] * y + f->t[0];
    out[1] = f->m[1] * x + f->m[3] * y + f->t[1];
}

/* The device point (cx, cy) in transform x's local coordinates. */
static void local(uint32_t x, float cx, float cy, float out[2]) {
    if (x == 0) {
        out[0] = cx;
        out[1] = cy;
        return;
    }
    SprigXform f = xform(x);
    if (f.t[3] == 0.0f) {
        out[0] = cx - f.t[0];
        out[1] = cy - f.t[1];
        return;
    }
    out[0] = f.im[0] * cx + f.im[2] * cy + f.it[0];
    out[1] = f.im[1] * cx + f.im[3] * cy + f.it[1];
}

/* The device pixels the local box b (x0, y0, x1, y1) may touch through transform x. */
static void device_bounds(uint32_t x, float b[4]) {
    if (x == 0) {
        return;
    }
    SprigXform f = xform(x);
    if (f.t[3] == 0.0f) {
        b[0] += f.t[0];
        b[1] += f.t[1];
        b[2] += f.t[0];
        b[3] += f.t[1];
        return;
    }
    float p[4][2];
    to_device(&f, b[0], b[1], p[0]);
    to_device(&f, b[2], b[1], p[1]);
    to_device(&f, b[0], b[3], p[2]);
    to_device(&f, b[2], b[3], p[3]);
    float lo[2] = {p[0][0], p[0][1]}, hi[2] = {p[0][0], p[0][1]};
    for (int i = 1; i < 4; i++) {
        for (int k = 0; k < 2; k++) {
            lo[k] = fminf(lo[k], p[i][k]);
            hi[k] = fmaxf(hi[k], p[i][k]);
        }
    }
    b[0] = lo[0] - 1.0f;
    b[1] = lo[1] - 1.0f;
    b[2] = hi[0] + 1.0f;
    b[3] = hi[1] + 1.0f;
}

/* Distance from (px, py) to a rounded rectangle's edge (negative inside), and the edge's outward normal there. */
static float edge(const float rect[4], const float radii[4], float px, float py, float n[2]) {
    float hx = rect[2] * 0.5f, hy = rect[3] * 0.5f;
    float qx0 = px - (rect[0] + hx), qy0 = py - (rect[1] + hy);
    float r = qx0 < 0.0f ? (qy0 < 0.0f ? radii[0] : radii[3]) : (qy0 < 0.0f ? radii[1] : radii[2]);
    r = fminf(r, fminf(hx, hy));
    float qx = fabsf(qx0) - hx + r, qy = fabsf(qy0) - hy + r;
    float sx = qx0 < 0.0f ? -1.0f : 1.0f, sy = qy0 < 0.0f ? -1.0f : 1.0f;
    if (qx > 0.0f && qy > 0.0f) {
        float l = sqrtf(qx * qx + qy * qy);
        n[0] = sx * qx / l;
        n[1] = sy * qy / l;
        return l - r;
    }
    float d = fmaxf(qx, qy) - r;
    n[0] = qx > qy ? sx : 0.0f;
    n[1] = qx > qy ? 0.0f : sy;
    return d;
}

/* How much of a pixel lies inside a straight edge d pixels from its center whose outward normal is n. */
static float edge_coverage(float d, const float n[2]) {
    float mx = fabsf(n[0]), my = fabsf(n[1]);
    float a = fmaxf(mx, my), b = fminf(mx, my);
    float flat = (a - b) * 0.5f, end = (a + b) * 0.5f;
    float t = fabsf(d);
    float near = 1.0f;
    if (t <= flat) {
        near = 0.5f + t / a;
    } else if (t < end) {
        float u = end - t;
        near = 1.0f - u * u / (2.0f * a * b);
    }
    return d <= 0.0f ? near : 1.0f - near;
}

/* How much of the pixel whose top-left corner is (px, py) a rounded rectangle covers. */
static float coverage(const float rect[4], const float radii[4], float px, float py) {
    if (radii[0] <= 0.0f && radii[1] <= 0.0f && radii[2] <= 0.0f && radii[3] <= 0.0f) {
        float w = fminf(fmaxf(fminf(px + 1.0f, rect[0] + rect[2]) - fmaxf(px, rect[0]), 0.0f), 1.0f);
        float h = fminf(fmaxf(fminf(py + 1.0f, rect[1] + rect[3]) - fmaxf(py, rect[1]), 0.0f), 1.0f);
        return w * h;
    }
    float n[2];
    float d = edge(rect, radii, px + 0.5f, py + 0.5f, n);
    return edge_coverage(d, n);
}

/* The same through transform x: the distance and normal carried into device pixels. */
static float coverage_x(const float rect[4], const float radii[4], uint32_t x, float px, float py) {
    if (x == 0) {
        return coverage(rect, radii, px, py);
    }
    SprigXform f = xform(x);
    if (f.t[3] == 0.0f) {
        return coverage(rect, radii, px - f.t[0], py - f.t[1]);
    }
    float l[2], n[2];
    local(x, px + 0.5f, py + 0.5f, l);
    float d = edge(rect, radii, l[0], l[1], n);
    float g[2] = {f.im[0] * n[0] + f.im[1] * n[1], f.im[2] * n[0] + f.im[3] * n[1]};
    float len = sqrtf(g[0] * g[0] + g[1] * g[1]);
    if (len <= 0.0f) {
        return 0.0f;
    }
    g[0] /= len;
    g[1] /= len;
    return edge_coverage(d * len, g);
}

/* Mask texel (ix, iy) of a mask at atlas corner base, size big: 0 outside it. */
static float mask_texel(const float base[2], const float size[2], float ix, float iy) {
    if (ix < 0.0f || iy < 0.0f || ix >= size[0] || iy >= size[1]) {
        return 0.0f;
    }
    return atlas_texel((int)(base[0] + ix), (int)(base[1] + iy));
}

/* A mask at local point (ux + 0.5, uy + 0.5), filtered bilinearly. */
static float bilinear(const float base[2], const float size[2], float ux, float uy) {
    float ix = floorf(ux), iy = floorf(uy), fx = ux - ix, fy = uy - iy;
    float top = mask_texel(base, size, ix, iy) * (1 - fx) + mask_texel(base, size, ix + 1, iy) * fx;
    float bottom = mask_texel(base, size, ix, iy + 1) * (1 - fx) + mask_texel(base, size, ix + 1, iy + 1) * fx;
    return top * (1 - fy) + bottom * fy;
}

static float clip_coverage(uint32_t clip, float px, float py) {
    float c = 1.0f;
    for (uint32_t i = clip; i != 0 && c > 0.0f;) {
        SprigClip k = clip_at(i);
        if (k.flags & SPRIG_CLIP_FADES) {
            /* A fade, which doesn't clip. */
        } else if (k.radii[3] < 0.0f) {
            float l[2];
            local(k.xform, px + 0.5f, py + 0.5f, l);
            c *= bilinear(k.radii, k.rect + 2, l[0] - k.rect[0] - 0.5f, l[1] - k.rect[1] - 0.5f);
        } else {
            c *= coverage_x(k.rect, k.radii, k.xform, px, py);
        }
        i = k.parent;
    }
    return c;
}

/* Transitions and keyframe animations: their records follow the cold records, from the pass' `tracks` on, and
 * record 0 holds the time. */

static uint32_t tracks; /* the pass' SprigGlobals::tracks */

static float float_of(uint32_t u) {
    float f;
    memcpy(&f, &u, sizeof f);
    return f;
}

static float clamp01(float f) {
    return f < 0.0f ? 0.0f : f > 1.0f ? 1.0f : f;
}

static SprigTrack track(uint32_t k) {
    SprigTrack r;
    fetch(SPRIG_BUFFER_COLDS, tracks + k, SPRIG_COLD_STRIDE, &r, sizeof r);
    return r;
}

static float bezier(float a, float b, float s) {
    float r = 1.0f - s;
    return 3.0f * r * r * s * a + 3.0f * r * s * s * b + s * s * s;
}

/* How far along transition tr is at t of the way through: steps, or a curve solved by halving. */
static float ease(const SprigTrack *tr, float t0) {
    float t = clamp01(t0);
    if ((tr->head[0] & 0xff) == 1) {
        float n = (float)(tr->head[1] > 1 ? tr->head[1] : 1);
        uint32_t position = tr->head[0] >> 8;
        float step = floorf(t * n);
        if (position == 0 || position == 3) {
            step += 1.0f;
        }
        float jumps = position == 2 ? fmaxf(n - 1.0f, 1.0f) : position == 3 ? n + 1.0f : n;
        return fminf(step, jumps) / jumps;
    }
    const float *p = tr->ease;
    if ((p[0] == p[1] && p[2] == p[3]) || t == 0.0f || t == 1.0f) {
        return t;
    }
    float lo = 0.0f, hi = 1.0f;
    for (int k = 0; k < 20; k++) {
        float mid = 0.5f * (lo + hi);
        if (bezier(p[0], p[2], mid) < t) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return bezier(p[1], p[3], 0.5f * (lo + hi));
}

static float now(void) {
    SprigTrack clock = track(0);
    return float_of(clock.head[2]);
}

static float progress(const SprigTrack *tr) {
    float time = now(), start = float_of(tr->head[2]), duration = float_of(tr->head[3]);
    if (time < start) {
        return 0.0f;
    }
    return ease(tr, duration > 0.0f ? (time - start) / duration : 1.0f);
}

static float directed(uint32_t d, float n, float f) {
    int odd = (n - 2.0f * floorf(n * 0.5f)) == 1.0f;
    int backward = d == 2 ? odd : d == 3 ? !odd : d == 1;
    return backward ? 1.0f - f : f;
}

/* Where keyframe animation tr is through its keyframes, 0 to 1, or -1 when it has no effect. */
static float animation_progress(const SprigTrack *tr) {
    uint32_t d = (tr->head[1] >> 8) & 3, fill = (tr->head[1] >> 10) & 3;
    float elapsed = (tr->head[1] & 0x1000) ? tr->ease[1] : now() - float_of(tr->head[2]);
    if (elapsed < 0.0f) {
        return (fill & 2) ? directed(d, 0.0f, 0.0f) : -1.0f;
    }
    float duration = float_of(tr->head[3]), iterations = tr->ease[0];
    if (duration <= 0.0f || (iterations >= 0.0f && elapsed >= duration * iterations)) {
        if ((fill & 1) == 0 || iterations < 0.0f) {
            return iterations < 0.0f && (fill & 1) ? directed(d, 0.0f, 1.0f) : -1.0f;
        }
        int whole = iterations > 0.0f && iterations - floorf(iterations) == 0.0f;
        return directed(d, whole ? iterations - 1.0f : floorf(iterations),
                        whole ? 1.0f : iterations - floorf(iterations));
    }
    float it = elapsed / duration;
    return directed(d, floorf(it), it - floorf(it));
}

/* What track k draws now: from a to b, e of the way. */
typedef struct {
    uint32_t a[4], b[4];
    float e;
} Mix;

static Mix track_mix(uint32_t k) {
    SprigTrack tr = track(k);
    Mix m;
    if ((tr.head[0] & SPRIG_TRACK_ANIMATION) == 0) {
        memcpy(m.a, tr.from, sizeof m.a);
        memcpy(m.b, tr.to, sizeof m.b);
        m.e = progress(&tr);
        return m;
    }
    float p = animation_progress(&tr);
    if (p < 0.0f) {
        memcpy(m.a, tr.to, sizeof m.a);
        memcpy(m.b, tr.to, sizeof m.b);
        m.e = 0.0f;
        return m;
    }
    uint32_t first = bits_of(tr.ease[2]), n = tr.head[1] & 0xff, at = 0;
    for (uint32_t i = 1; i + 1 < n; i++) {
        SprigTrack stop = track(first + i);
        if (float_of(stop.head[2]) <= p) {
            at = i;
        }
    }
    SprigTrack a = track(first + at);
    SprigTrack b = track(first + (at + 1 < n - 1 ? at + 1 : n - 1));
    float span = float_of(b.head[2]) - float_of(a.head[2]);
    memcpy(m.a, a.from, sizeof m.a);
    memcpy(m.b, b.from, sizeof m.b);
    m.e = ease(&a, span > 0.0f ? (p - float_of(a.head[2])) / span : 1.0f);
    return m;
}

/* Colors a to b, e of the way, mixed premultiplied. */
static uint32_t mix_color(uint32_t a, uint32_t b, float e) {
    float pa[4], pb[4], m[4];
    premul(a, pa);
    premul(b, pb);
    for (int i = 0; i < 4; i++) {
        m[i] = clamp01(pa[i] + (pb[i] - pa[i]) * e);
    }
    if (m[3] <= 0.0f) {
        return 0;
    }
    uint32_t out = (uint32_t)(m[3] * 255.0f + 0.5f) << 24;
    for (int i = 0; i < 3; i++) {
        out |= (uint32_t)(fminf(m[i] / m[3], 1.0f) * 255.0f + 0.5f) << (8 * i);
    }
    return out;
}

/* The opacities of the fades clip c is in, multiplied, each its transition's now if it has one. */
static float fade_of(uint32_t c) {
    float a = 1.0f;
    uint32_t k = clip_at(c).alpha;
    while (k != 0 && a > 0.0f) {
        SprigClip r = clip_at(k);
        float o = r.rect[0];
        if (r.flags >> 16) {
            Mix m = track_mix(r.flags >> 16);
            float start = float_of(m.a[0]);
            o = clamp01(start + (float_of(m.b[0]) - start) * m.e);
        }
        a *= o;
        k = clip_at(r.parent).alpha;
    }
    return a;
}

static void inset_radii(const float r[4], const float s[4], float out[4]) {
    out[0] = fmaxf(r[0] - fmaxf(s[3], s[0]), 0.0f);
    out[1] = fmaxf(r[1] - fmaxf(s[1], s[0]), 0.0f);
    out[2] = fmaxf(r[2] - fmaxf(s[1], s[2]), 0.0f);
    out[3] = fmaxf(r[3] - fmaxf(s[3], s[2]), 0.0f);
}

static float dot_coverage(float along, float across, float w, float len) {
    float r = 0.5f * w;
    float steps = fmaxf(floorf((len - w) / (2.0f * w) + 0.5f), 0.0f);
    float center = 0.5f * len;
    if (steps > 0.0f) {
        float step = (len - w) / steps;
        center = r + fminf(fmaxf(floorf((along - r) / step + 0.5f), 0.0f), steps) * step;
    }
    float dx = along - center, dy = across - r;
    return fminf(fmaxf(r - sqrtf(dx * dx + dy * dy) + 0.5f, 0.0f), 1.0f);
}

/* What the vertex shader hands the fragment shader for one instance. */
typedef struct {
    float rect[4];
    SprigCold cold;
    uint32_t color, kind, clip, transform;
    float alpha;
} Varyings;

/* The premultiplied color of page pixel (px, py) for instance v, before its fades (the shader's `shade`). */
static void shade(const Varyings *v, const Texture *layer, float px, float py, float out[4]) {
    float src[4] = {0, 0, 0, 0}, cov = 0.0f;
    uint32_t x = v->transform;
    out[0] = out[1] = out[2] = out[3] = 0.0f;
    if (x != 0) {
        SprigXform f = xform(x);
        if (f.t[2] <= 0.0f) {
            return; /* a transform that flattens everything */
        }
    }
    float lc[2];
    local(x, px + 0.5f, py + 0.5f, lc);
    const SprigCold *c = &v->cold;
    switch (v->kind) {
    case SPRIG_KIND_FILL:
        cov = coverage_x(v->rect, c->radii, x, px, py);
        premul(v->color, src);
        break;
    case SPRIG_KIND_BORDER: {
        const float *w = c->aux0, *r = v->rect;
        float inner[4] = {r[0] + w[3], r[1] + w[0], fmaxf(r[2] - w[1] - w[3], 0.0f), fmaxf(r[3] - w[2] - w[0], 0.0f)};
        float iradii[4];
        inset_radii(c->radii, w, iradii);
        cov = coverage_x(r, c->radii, x, px, py) - coverage_x(inner, iradii, x, px, py);
        /* The side whose edge is nearest, in that side's widths: corners split on the diagonal. */
        float d[4] = {(lc[1] - r[1]) / w[0], (r[0] + r[2] - lc[0]) / w[1], (r[1] + r[3] - lc[1]) / w[2],
                      (lc[0] - r[0]) / w[3]};
        uint32_t side = 0;
        for (uint32_t i = 1; i < 4; i++) {
            if (w[i] > 0.0f && (w[side] <= 0.0f || d[i] < d[side])) {
                side = i;
            }
        }
        if ((c->flags >> side) & SPRIG_BORDER_DASHED) {
            float dw = fmaxf(w[side], 1.0f), dash = 3.0f * dw;
            float t = side % 2 == 0 ? lc[0] - r[0] : lc[1] - r[1];
            float corner = side % 2 == 0 ? w[3] : w[0];
            float m = (t - corner) - floorf((t - corner) / (2.0f * dash)) * (2.0f * dash);
            if (t > corner && m >= dash) {
                cov = 0.0f;
            }
        }
        if ((c->flags >> side) & SPRIG_BORDER_DOTTED) {
            float along = lc[0] - r[0], across = lc[1] - r[1], len = r[2];
            if (side == 1) {
                along = lc[1] - r[1];
                across = r[0] + r[2] - lc[0];
                len = r[3];
            } else if (side == 2) {
                across = r[1] + r[3] - lc[1];
            } else if (side == 3) {
                along = lc[1] - r[1];
                across = lc[0] - r[0];
                len = r[3];
            }
            cov = fminf(cov, dot_coverage(along, across, w[side], len));
        }
        premul((c->flags & SPRIG_BORDER_ONE_COLOR) ? v->color : c->aux1[side], src);
        break;
    }
    case SPRIG_KIND_GLYPH:
        if (x == 0) {
            cov = atlas_texel((int)(c->aux0[0] + (px - v->rect[0])), (int)(c->aux0[1] + (py - v->rect[1])));
        } else {
            cov = bilinear(c->aux0, v->rect + 2, lc[0] - v->rect[0] - 0.5f, lc[1] - v->rect[1] - 0.5f);
        }
        if (c->flags != 0) {
            skip("a path gradient (the shader's path_paint)");
        }
        premul(v->color, src);
        break;
    case SPRIG_KIND_LAYER:
        /* The layer's top-left corner is at rect.xy on the page, and at radii.xy in its texture. */
        texture_load(layer, (int)(px - v->rect[0] + c->radii[0]), (int)(py - v->rect[1] + c->radii[1]), src);
        cov = c->param;
        if (c->flags & SPRIG_LAYER_MATRIX) {
            /* A filter's color matrix: its rows in the matrix record's radii, aux0, aux1 and its last four words
             * (f32 bits), clamped to a premultiplied color. */
            SprigCold m = cold_at(c->stops);
            float a4[4] = {m.param, float_of(m.stops), float_of(m.tracks), float_of(m.flags)};
            float b4[4] = {float_of(m.aux1[0]), float_of(m.aux1[1]), float_of(m.aux1[2]), float_of(m.aux1[3])};
            const float *rows[4] = {m.radii, m.aux0, b4, a4};
            float t[4];
            for (int r = 0; r < 4; r++) {
                t[r] = rows[r][0] * src[0] + rows[r][1] * src[1] + rows[r][2] * src[2] + rows[r][3] * src[3];
            }
            float alpha = clamp01(t[3]);
            for (int r = 0; r < 3; r++) {
                src[r] = t[r] < 0.0f ? 0.0f : t[r] > alpha ? alpha : t[r];
            }
            src[3] = alpha;
        }
        break;
    case SPRIG_KIND_BLUR: {
        /* One pass of a Gaussian blur: the layer, whose page rectangle is aux0 and whose corner is at radii.xy
         * in its texture, summed along x (or y) as far as its reach each way, over the sum of the weights. */
        float sigma = c->param;
        int reach = (int)ceilf(3.0f * sigma);
        reach = reach > 512 ? 512 : reach;
        int down = (c->flags & SPRIG_BLUR_DOWN) != 0;
        float total = 0.0f;
        for (int i = -reach; i <= reach; i++) {
            float w = expf(-(float)(i * i) / (2.0f * sigma * sigma));
            total += w;
            float qx = px + 0.5f + (down ? 0.0f : (float)i) - c->aux0[0];
            float qy = py + 0.5f + (down ? (float)i : 0.0f) - c->aux0[1];
            if (qx >= 0.0f && qy >= 0.0f && qx < c->aux0[2] && qy < c->aux0[3]) {
                float t[4];
                texture_load(layer, (int)(qx + c->radii[0]), (int)(qy + c->radii[1]), t);
                for (int k = 0; k < 4; k++) {
                    src[k] += w * t[k];
                }
            }
        }
        for (int k = 0; k < 4; k++) {
            src[k] /= total;
        }
        cov = 1.0f;
        break;
    }
    case SPRIG_KIND_HOST:
        /* A canvas the host drew into a texture of its own, whose top-left corner is page pixel aux0.xy, shown
         * inside its rounded corners. */
        texture_load(layer, (int)(px - c->aux0[0]), (int)(py - c->aux0[1]), src);
        cov = coverage(v->rect, c->radii, px, py);
        break;
    default:
        /* Gradients, shadows, masked composites and host canvases: the rest of the shader. */
        skip("a gradient, shadow, masked composite or host canvas");
        return;
    }
    cov = fmaxf(cov, 0.0f) * clip_coverage(v->clip, px, py);
    for (int i = 0; i < 4; i++) {
        out[i] = src[i] * cov;
    }
}

static uint8_t unorm(float f) {
    f = f < 0.0f ? 0.0f : f > 1.0f ? 1.0f : f;
    return (uint8_t)(f * 255.0f + 0.5f);
}

/* One instance, as the vertex shader places it and the fragment shader colors it, blended with premultiplied
 * alpha (one, one minus source alpha) into `dst`, inside `scissor` (x0, y0, x1, y1 in target pixels). */
static void draw_instance(Texture *dst, const SprigGlobals *g, const uint32_t scissor[4], uint32_t index,
                          const Texture *layer) {
    SprigInstance inst = instance_at(index);
    Varyings v;
    memcpy(v.rect, inst.rect, sizeof v.rect);
    v.kind = inst.kind & SPRIG_KIND_MASK;
    uint32_t follows = inst.kind >> SPRIG_KIND_TRACK_SHIFT;
    if (v.kind == SPRIG_KIND_BARE_GLYPH) {
        memset(&v.cold, 0, sizeof v.cold);
        v.kind = SPRIG_KIND_GLYPH;
        v.cold.aux0[0] = (float)(inst.more & 0xffff);
        v.cold.aux0[1] = (float)(inst.more >> 16);
    } else {
        v.cold = cold_at(inst.more);
    }
    v.color = color_at(index);
    v.clip = inst.clip;
    v.transform = inst.transform;
    /* A transition sets what it changes, from the time: a layer's opacity, a border's colors, or the color of
     * anything else. */
    if (follows != 0) {
        Mix m = track_mix(follows);
        if (v.kind == SPRIG_KIND_LAYER) {
            float a = float_of(m.a[0]);
            v.cold.param = clamp01(a + (float_of(m.b[0]) - a) * m.e);
        } else if (v.kind == SPRIG_KIND_BORDER) {
            for (int i = 0; i < 4; i++) {
                v.cold.aux1[i] = mix_color(m.a[i], m.b[i], m.e);
            }
            v.cold.flags &= ~SPRIG_BORDER_ONE_COLOR;
        } else {
            v.color = mix_color(m.a[0], m.b[0], m.e);
        }
    }

    /* The vertex shader: the pixels it may touch, inside its clips, out to whole pixels. */
    float b[4] = {inst.rect[0], inst.rect[1], inst.rect[0] + inst.rect[2], inst.rect[1] + inst.rect[3]};
    device_bounds(inst.transform, b);
    SprigClip clip = clip_at(inst.clip);
    b[0] = floorf(fmaxf(b[0], clip.bounds[0]));
    b[1] = floorf(fmaxf(b[1], clip.bounds[1]));
    b[2] = ceilf(fminf(b[2], clip.bounds[2]));
    b[3] = ceilf(fminf(b[3], clip.bounds[3]));
    v.alpha = fade_of(inst.clip);
    if (v.alpha <= 0.0f || b[2] <= b[0] || b[3] <= b[1]) {
        return;
    }

    /* Rasterization: the target pixels whose centers the quad covers, page pixel origin + q at target pixel q. */
    long x0 = (long)ceilf(b[0] - g->origin[0] - 0.5f), x1 = (long)ceilf(b[2] - g->origin[0] - 0.5f);
    long y0 = (long)ceilf(b[1] - g->origin[1] - 0.5f), y1 = (long)ceilf(b[3] - g->origin[1] - 0.5f);
    if (x0 < (long)scissor[0]) x0 = (long)scissor[0];
    if (y0 < (long)scissor[1]) y0 = (long)scissor[1];
    if (x1 > (long)scissor[2]) x1 = (long)scissor[2];
    if (y1 > (long)scissor[3]) y1 = (long)scissor[3];
    for (long qy = y0; qy < y1; qy++) {
        for (long qx = x0; qx < x1; qx++) {
            float src[4];
            shade(&v, layer, (float)qx + g->origin[0], (float)qy + g->origin[1], src);
            uint8_t *d = dst->rgba + ((size_t)qy * dst->width + (size_t)qx) * 4;
            float keep = 1.0f - src[3] * v.alpha;
            for (int i = 0; i < 4; i++) {
                d[i] = unorm(src[i] * v.alpha + (float)d[i] / 255.0f * keep);
            }
        }
    }
}

/* The host's own drawing in a canvas: stripes, opaque, in the target pixels `place` lets it draw (a GPU host
 * sets its scissor to them, and its viewport to the canvas' rect). Where the canvas starts on the page, the
 * stripes start too, so they're where they were whichever target the canvas is drawn in. */
static void host_color(const SprigHostPlace *place, long qx, long qy, uint8_t out[4]) {
    long band = (long)floorf(((float)qx - place->rect[0] + (float)qy - place->rect[1]) / 8.0f);
    static const uint8_t stripes[2][4] = {{0xe0, 0x6c, 0x3a, 0xff}, {0x2a, 0x6f, 0xd6, 0xff}};
    memcpy(out, stripes[band & 1], 4);
}

static void host_draw(Texture *dst, const SprigHostPlace *place) {
    const uint32_t *s = place->scissor;
    for (uint32_t qy = s[1]; qy < s[1] + s[3] && qy < dst->height; qy++) {
        for (uint32_t qx = s[0]; qx < s[0] + s[2] && qx < dst->width; qx++) {
            host_color(place, (long)qx, (long)qy, dst->rgba + ((size_t)qy * dst->width + qx) * 4);
        }
    }
}

/* The texture a pass draws into. */
static Texture *target_texture(uint32_t target) {
    if (target == 0) {
        return &screen;
    }
    return target <= target_count ? &layers[target - 1] : NULL;
}

static unsigned draw_pass(SprigCore *core, uint32_t p, long target);

static void clear_texture(Texture *t) {
    memset(t->rgba, 0, (size_t)t->width * t->height * 4);
}

/* A SPRIG_ITEM_BACKDROP: a GPU backend ends the render pass here, copies the rectangle out of the target texture
 * (copy_texture_to_texture, CopySubresourceRegion and the like: the target needs to allow copies out), draws the
 * backdrop's passes, each a render pass of its own into its own cleared texture, and begins its pass again,
 * loading. */
static unsigned draw_backdrop(SprigCore *core, uint32_t p, const SprigPassItem *item, const Texture *src) {
    SprigBackdropCopy copy;
    check_status(sprig_core_backdrop_copy(core, p, item->index, &copy), "read a backdrop's copy");
    check(copy.pass == item->pass, "a backdrop copies into its item's pass");
    SprigPass into;
    check_status(sprig_core_pass(core, copy.pass, &into), "read a backdrop's pass");
    check(into.composited == 2, "a backdrop's passes are its own to draw");
    Texture *dst = target_texture(into.target);
    if (!copy.covers) {
        clear_texture(dst);
    }
    for (uint32_t y = 0; y < copy.src[3]; y++) {
        memcpy(dst->rgba + (((size_t)copy.dst[1] + y) * dst->width + copy.dst[0]) * 4,
               src->rgba + (((size_t)copy.src[1] + y) * src->width + copy.src[0]) * 4, (size_t)copy.src[2] * 4);
    }
    unsigned drawn = 0;
    for (uint32_t q = copy.first_pass; q < copy.end_pass; q++) {
        SprigPass pass;
        check_status(sprig_core_pass(core, q, &pass), "read a backdrop's pass");
        clear_texture(target_texture(pass.target));
        drawn += draw_pass(core, q, (long)pass.target);
    }
    return drawn;
}

/* Draws pass p into target texture `target`: with its uniforms, its items in order. A GPU backend binds group 0
 * at dynamic offset globals_offset and sets the scissor; instances are a draw of four vertices per instance,
 * first..end, as a triangle strip. Returns the items drawn. */
static unsigned draw_pass(SprigCore *core, uint32_t p, long target) {
    Texture *dst = target_texture((uint32_t)target);
    unsigned drawn = 0;
    SprigPass pass;
    check_status(sprig_core_pass(core, p, &pass), "read a pass");
    /* The uniforms as the shader reads them: from the globals buffer, at the pass' dynamic offset. */
    SprigGlobals g;
    check(pass.globals_offset + sizeof g <= buffers[SPRIG_BUFFER_GLOBALS].size, "the globals fit");
    memcpy(&g, buffers[SPRIG_BUFFER_GLOBALS].data + pass.globals_offset, sizeof g);
    tracks = g.tracks;
    check(g.size[0] == (float)pass.frame_size[0] && g.origin[0] == pass.frame_origin[0],
          "a pass' uniforms are what sprig_core_pass says");
    uint32_t scissor[4] = {0, 0, dst->width, dst->height};
    if (target != 0) {
        scissor[0] = pass.offset[0];
        scissor[1] = pass.offset[1];
        scissor[2] = pass.offset[0] + pass.size[0];
        scissor[3] = pass.offset[1] + pass.size[1];
    }
    size_t count = 0;
    const SprigPassItem *items = sprig_core_pass_items(core, p, &count);
    for (size_t i = 0; i < count; i++) {
        /* A backdrop's passes read items too, which reuses the list: keep this one's item by value. */
        SprigPassItem item = items[i];
        if (item.kind == SPRIG_ITEM_INSTANCES) {
            for (uint32_t k = item.first; k < item.end; k++) {
                draw_instance(dst, &g, scissor, k, NULL);
            }
        } else if (item.kind == SPRIG_ITEM_LAYER) {
            /* A composite: bind the child pass' target texture at group 1, draw its one instance. */
            SprigPass child;
            check_status(sprig_core_pass(core, item.pass, &child), "read a layer's pass");
            if (child.composited) {
                draw_instance(dst, &g, scissor, item.first, target_texture(child.target));
            }
        } else if (item.kind == SPRIG_ITEM_HOST) {
            /* A GPU backend ends the render pass here, and the host records its own (loading what's drawn), in
             * the target the place names; then the backend begins its pass again, loading. A rounded canvas is
             * drawn into a layer, which a SPRIG_KIND_HOST instance composites. */
            SprigHostPlace place;
            check_status(sprig_core_host_place(core, p, item.index, &place), "place a canvas");
            check(place.target == (uint32_t)target, "a canvas is drawn in its pass' target");
            if (place.visible) {
                host_draw(dst, &place);
                canvases++;
            }
        } else if (item.kind == SPRIG_ITEM_BACKDROP) {
            drawn += draw_backdrop(core, p, &item, dst);
            items = sprig_core_pass_items(core, p, &count);
        } else {
            /* SPRIG_ITEM_MASKED binds a mask's texture too; SPRIG_ITEM_EFFECT switches to the effect pipeline
             * (sprig_core_effect_place). This page has neither. */
            skip("a masked composite or effect item");
        }
        drawn++;
    }
    return drawn;
}

/* Step 4: draw. Targets from the last to the first, then the backend's own; in each, the passes that draw into
 * it from the last to the first (but not a backdrop's, which its item draws). A GPU backend begins one render
 * pass per target here (a layer's cleared, its own loaded or cleared to a backdrop) and sets the viewport to
 * the target's size. Returns the items drawn. */
static unsigned backend_draw(SprigCore *core) {
    uint32_t passes = sprig_core_pass_count(core);
    unsigned drawn = 0;
    for (long target = (long)target_count; target >= 0; target--) {
        /* Layers start transparent. The backend's own would be loaded, to draw over an engine's frame, or cleared
         * to a backdrop of the host's; here nothing is under the page, so it starts transparent too. The page's
         * canvas color, when it has one, is pass 0's first instance. */
        clear_texture(target_texture((uint32_t)target));
        for (long p = (long)passes - 1; p >= 0; p--) {
            SprigPass pass;
            check_status(sprig_core_pass(core, (uint32_t)p, &pass), "read a pass");
            if (pass.target == (uint32_t)target && pass.composited == 1) {
                drawn += draw_pass(core, (uint32_t)p, target);
            }
        }
    }
    return drawn;
}

/* ---------------------------------------------------------------------------------------------------------------
 * Checking: each frame against Sprig's CPU renderer.
 */

static void write_ppm(const char *name, const Texture *t) {
    if (!out_dir) {
        return;
    }
    char path[1024];
    snprintf(path, sizeof path, "%s/%s", out_dir, name);
    FILE *f = fopen(path, "wb");
    if (!f) {
        fprintf(stderr, "can't write %s\n", path);
        exit(1);
    }
    fprintf(f, "P6\n%u %u\n255\n", t->width, t->height);
    for (size_t i = 0; i < (size_t)t->width * t->height; i++) {
        fwrite(t->rgba + i * 4, 1, 3, f);
    }
    fclose(f);
}

/* Draws a frame: the four steps of the contract, then compares it with Sprig's CPU renderer. */
static void frame(SprigDocument *doc, SprigCore *core, const char *what) {
    check_status(sprig_core_update(core, doc), "update the core");
    backend_resize(core);
    size_t bytes = backend_upload(core);
    backend_targets(core);
    unsupported = 0;
    canvases = 0;
    unsigned items = backend_draw(core);
    if (unsupported) {
        fprintf(stderr, "FAILED: %s: %u things this backend doesn't draw, such as %s\n", what, unsupported, skipped);
        exit(1);
    }

    check(canvases == 2, "the host draws both canvases");

    /* The CPU renderer shows what's under a canvas, so the canvases are compared with the host's stripes, at
     * their middles (inside the rounded one's corners), and left out of the comparison with it. */
    float boxes[2][4];
    const char *ids[2] = {"flat", "round"};
    for (int k = 0; k < 2; k++) {
        SprigNode n = sprig_document_element(doc, ids[k], SPRIG_NUL);
        SprigRect r;
        check_status(sprig_document_element_rect(doc, n, &r), "find a canvas");
        boxes[k][0] = r.x;
        boxes[k][1] = r.y;
        boxes[k][2] = r.x + r.width;
        boxes[k][3] = r.y + r.height;
        SprigHostPlace mid = {0};
        mid.rect[0] = r.x;
        mid.rect[1] = r.y;
        for (long qx = (long)(r.x + r.width / 4); qx < (long)(r.x + 3 * r.width / 4); qx++) {
            long qy = (long)(r.y + r.height / 2);
            uint8_t want[4];
            host_color(&mid, qx, qy, want);
            check(memcmp(screen.rgba + ((size_t)qy * screen.width + (size_t)qx) * 4, want, 4) == 0,
                  "a canvas shows the host's drawing");
        }
    }

    SprigImage reference = {0, 0, NULL, 0};
    check_status(sprig_document_render_cpu(doc, &reference), "render on the CPU");
    check(reference.width == screen.width && reference.height == screen.height, "the frames are the same size");
    unsigned worst = 0, off = 0;
    for (size_t i = 0; i < (size_t)screen.width * screen.height; i++) {
        float px = (float)(i % screen.width) + 0.5f, py = (float)(i / screen.width) + 0.5f;
        int in_canvas = 0;
        for (int k = 0; k < 2; k++) {
            in_canvas |= px > boxes[k][0] && px < boxes[k][2] && py > boxes[k][1] && py < boxes[k][3];
        }
        if (in_canvas) {
            continue;
        }
        const uint8_t *ref = reference.pixels + i * 4;
        const uint8_t *ours = screen.rgba + i * 4;
        unsigned pixel = 0;
        for (int k = 0; k < 4; k++) {
            /* The reference is straight alpha; ours is premultiplied. */
            int want = k < 3 ? (ref[k] * ref[3] + 127) / 255 : ref[3];
            unsigned d = (unsigned)abs(want - (int)ours[k]);
            pixel = d > pixel ? d : pixel;
        }
        worst = pixel > worst ? pixel : worst;
        off += pixel > 2;
    }
    char name[64];
    snprintf(name, sizeof name, "frame%d.ppm", frame_number++);
    write_ppm(name, &screen);
    printf("%-28s %3u passes, %3u items, %6zu bytes uploaded, atlas %u, max difference %u, %u pixels past 2\n",
           what, sprig_core_pass_count(core), items, bytes, atlas_side, worst, off);
    sprig_image_free(&reference);
    if (worst > 24 || off > (unsigned)(screen.width * screen.height / 500)) {
        fprintf(stderr, "FAILED: %s differs from Sprig's CPU renderer\n", what);
        exit(1);
    }
}

/* The middle of element `id`, in target pixels. */
static SprigNode middle(SprigDocument *doc, const char *id, float *x, float *y) {
    SprigNode node = sprig_document_element(doc, id, SPRIG_NUL);
    check(node != SPRIG_NO_NODE, id);
    SprigRect r;
    check_status(sprig_document_element_rect(doc, node, &r), "find an element");
    *x = r.x + r.width / 2;
    *y = r.y + r.height / 2;
    return node;
}

int main(int argc, char **argv) {
    out_dir = argc > 1 ? argv[1] : NULL;
    if (sprig_abi_version() != SPRIG_ABI_VERSION) {
        fprintf(stderr, "FAILED: sprig.h is ABI %u, the library %u\n", SPRIG_ABI_VERSION, sprig_abi_version());
        return 1;
    }
    SprigStr version = sprig_version();
    SprigStr shader = sprig_shader_wgsl();
    printf("Sprig %.*s, C API %u; the paint shader is %zu bytes of WGSL\n", (int)version.len, version.ptr,
           sprig_abi_version(), shader.len);
    /* A GPU backend makes its pipelines here, once: the paint shader with entry points vs and fs, its vertex
     * buffers and bind groups as sprig.h's records section lists them; and the effect shader likewise. */

    /* The three calls: make a document and a core, then update both every frame. */
    SprigDocument *doc = sprig_document_from_html(PAGE, SPRIG_NUL);
    check(doc != NULL, "make the document");
    SprigCore *core = sprig_core_new(8192);
    check(core != NULL, "make the core");
    SprigStr problems = sprig_document_diagnostics(doc);
    if (problems.len) {
        printf("diagnostics:\n%.*s\n", (int)problems.len, problems.ptr);
    }

    check(sprig_document_update(doc, WIDTH, HEIGHT, 1.0f) == SPRIG_DAMAGE_FULL, "the first update is full");
    frame(doc, core, "first frame");

    /* Hovering the button recolors it: a paint, which the core patches in place. */
    float x, y;
    SprigNode go = middle(doc, "go", &x, &y);
    check(sprig_document_pointer_move(doc, x, y).taken, "the page takes a pointer over the button");
    check(sprig_document_update(doc, WIDTH, HEIGHT, 1.0f) == SPRIG_DAMAGE_PAINT, "a hover is a paint");
    frame(doc, core, "hover the button");

    /* Clicking it activates it, and what that does is the host's: here, new text. */
    sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
    SprigResponse up = sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
    check(up.outcome == SPRIG_OUTCOME_ACTIVATED && up.node == go, "a click activates the button");
    SprigNode status = sprig_document_element(doc, "status", SPRIG_NUL);
    check_status(sprig_document_set_text(doc, status, "Pressed once", SPRIG_NUL), "set the status");
    sprig_document_update(doc, WIDTH, HEIGHT, 1.0f);
    frame(doc, core, "click it");

    /* Typing into the text field. */
    SprigNode name = middle(doc, "name", &x, &y);
    sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
    sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
    sprig_document_pointer_leave(doc);
    SprigResponse typed = sprig_document_text(doc, "Hello from C", SPRIG_NUL);
    check(typed.outcome == SPRIG_OUTCOME_EDITED && typed.node == name, "text edits the field");
    SprigStr value = sprig_document_value(doc, name);
    check(value.len == 12 && memcmp(value.ptr, "Hello from C", 12) == 0, "the field has the text");
    sprig_document_update(doc, WIDTH, HEIGHT, 1.0f);
    frame(doc, core, "type into the field");

    /* Scrolling the list. */
    middle(doc, "list", &x, &y);
    sprig_document_pointer_move(doc, x, y);
    sprig_document_wheel(doc, 0.0f, 40.0f);
    check(sprig_document_update(doc, WIDTH, HEIGHT, 1.0f) != SPRIG_DAMAGE_NONE, "a scroll redraws");
    frame(doc, core, "scroll the list");

    /* Building without markup: a row made from a template, and the event log read once a frame. */
    check_status(sprig_document_set_event_log(doc, true), "turn on the event log");
    SprigNode list = sprig_document_element(doc, "list", SPRIG_NUL);
    SprigTemplate row = sprig_document_template(doc, "<p class=\"row\">Made in C</p>", SPRIG_NUL);
    check(row != SPRIG_NO_TEMPLATE, "make a template");
    SprigNode made = sprig_document_insert_template(doc, row, list, sprig_document_first_child(doc, list));
    check(made != SPRIG_NO_NODE && sprig_document_parent(doc, made) == list, "copy it into the list");
    check_status(sprig_document_drop_template(doc, row), "drop the template");
    sprig_document_update(doc, WIDTH, HEIGHT, 1.0f);
    frame(doc, core, "insert a row");
    middle(doc, "go", &x, &y);
    sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
    sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
    int activated = 0;
    for (size_t i = 0; i < sprig_document_event_count(doc); i++) {
        SprigEvent e;
        check(sprig_document_event(doc, i, &e), "read an event");
        activated += e.kind == SPRIG_EVENT_ACTIVATED && e.node == go;
    }
    check(activated == 1, "the log has the click");
    check_status(sprig_document_remove(doc, made), "remove the row");
    check(sprig_document_parent(doc, made) == SPRIG_NO_NODE && sprig_last_status() == SPRIG_ERROR_RANGE,
          "a removed node's handle names nothing");
    sprig_document_update(doc, WIDTH, HEIGHT, 1.0f);
    frame(doc, core, "remove the row");

    /* Twice the pixels: a new scale draws everything again. */
    sprig_document_update(doc, WIDTH * 2, HEIGHT * 2, 2.0f);
    frame(doc, core, "at scale 2");

    sprig_core_free(core);
    sprig_document_free(doc);
    for (int b = 0; b < (int)SPRIG_BUFFER_COUNT; b++) {
        free(buffers[b].data);
    }
    for (size_t t = 0; t < layer_count; t++) {
        free(layers[t].rgba);
    }
    free(layers);
    free(screen.rgba);
    free(atlas);
    printf("ok: every frame matches Sprig's CPU renderer\n");
    return 0;
}
