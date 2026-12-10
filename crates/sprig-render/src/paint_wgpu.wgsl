
// How the wgpu renderer gives paint.wgsl its records: the bindings, the accessors the math reads them through,
// and the entry points. An engine with its own way of binding them replaces this part and keeps the math (the C
// API gives both, and the math as HLSL: sprig.h `sprig_shader_hlsl`).

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> clips: array<Clip>;
@group(0) @binding(2) var<storage, read> stops: array<Stop>;
@group(0) @binding(3) var atlas: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> xforms: array<Xform>;
@group(0) @binding(5) var<storage, read> colds: array<Cold>;
// Images' mip levels, premultiplied and sRGB-encoded (lib.rs `ImageAtlas`).
@group(0) @binding(6) var images: texture_2d<f32>;
@group(1) @binding(0) var layer: texture_2d<f32>;
// A mask's layer, for what it masks (MASKED).
@group(1) @binding(1) var mask_layer: texture_2d<f32>;

fn sprig_globals() -> Globals {
    return g;
}

fn sprig_clip(i: u32) -> Clip {
    return clips[i];
}

fn sprig_stop(i: u32) -> Stop {
    return stops[i];
}

fn sprig_xform(i: u32) -> Xform {
    return xforms[i];
}

fn sprig_cold(i: u32) -> Cold {
    return colds[i];
}

// The glyph and mask atlas's coverage at texel p.
fn sprig_atlas(p: vec2<i32>) -> f32 {
    return textureLoad(atlas, p, 0).r;
}

fn sprig_image(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(images, p, 0);
}

// The texture of the layer or host canvas being drawn.
fn sprig_layer(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(layer, p, 0);
}

fn sprig_mask_layer(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(mask_layer, p, 0);
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Instance) -> Varyings {
    return sprig_vertex(vi, inst);
}

@fragment
fn fs(v: Varyings) -> @location(0) vec4<f32> {
    return sprig_fragment(v);
}
