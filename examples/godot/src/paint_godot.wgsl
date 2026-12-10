
// Godot's bindings for Sprig's paint math (sprig::render::SHADER_CORE, which comes before this file): the
// accessors the math reads its records through, defined in RenderingDevice's binding model, and the entry points.
// shader.rs translates the two to SPIR-V with naga, for RDShaderSPIRV.
//
// RenderingDevice has no dynamic offsets and no first instance in its draws, so where wgpu binds the globals at a
// dynamic offset and steps vertex buffers from the first instance, this reads every record from storage buffers
// and takes the pass's globals and the draw's first instance from the immediate (push constant) data.

// One pass's globals, as SPRIG_BUFFER_GLOBALS holds them: GLOBALS_STRIDE (256) bytes apart.
struct GlobalsSlot {
    g: Globals,
    pad: array<u32, 58>,
}

// An instance as SPRIG_BUFFER_INSTANCES holds it, 32 bytes; its color is in SPRIG_BUFFER_COLORS.
struct InstanceRecord {
    rect: vec4<f32>,
    head: vec4<u32>,
}

// What each draw sets: its first instance, and its pass's globals (globals_offset / 256).
struct Draw {
    first: u32,
    globals: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<storage, read> globals: array<GlobalsSlot>;
@group(0) @binding(1) var<storage, read> clips: array<Clip>;
@group(0) @binding(2) var<storage, read> stops: array<Stop>;
@group(0) @binding(3) var atlas: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> xforms: array<Xform>;
@group(0) @binding(5) var<storage, read> colds: array<Cold>;
@group(0) @binding(6) var images: texture_2d<f32>;
@group(0) @binding(7) var<storage, read> instances: array<InstanceRecord>;
@group(0) @binding(8) var<storage, read> colors: array<u32>;
@group(1) @binding(0) var layer: texture_2d<f32>;
@group(1) @binding(1) var mask_layer: texture_2d<f32>;

var<immediate> draw: Draw;

fn sprig_globals() -> Globals {
    return globals[draw.globals].g;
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

fn sprig_atlas(p: vec2<i32>) -> f32 {
    return textureLoad(atlas, p, 0).r;
}

fn sprig_image(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(images, p, 0);
}

fn sprig_layer(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(layer, p, 0);
}

fn sprig_mask_layer(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(mask_layer, p, 0);
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> Varyings {
    let k = draw.first + ii;
    let record = instances[k];
    var inst: Instance;
    inst.rect = record.rect;
    inst.head = record.head;
    inst.color = colors[k];
    var v = sprig_vertex(vi, inst);
    // Sprig's clip space has +y up; RenderingDevice's, Vulkan's, has +y down (Godot's other drivers follow it).
    v.position.y = -v.position.y;
    return v;
}

@fragment
fn fs(v: Varyings) -> @location(0) vec4<f32> {
    return sprig_fragment(v);
}
