
// Godot's bindings for Sprig's effect math (sprig::fx::SHADER_CORE, which comes before this file), as
// paint_godot.wgsl binds the paint math: the shapes and each draw's globals come from storage buffers, and the
// draw's first shape and globals from the immediate (push constant) data.

// One effect draw's globals, as SPRIG_BUFFER_EFFECT_GLOBALS holds them: GLOBALS_STRIDE (256) bytes apart.
struct FxGlobalsSlot {
    g: Globals,
    pad: array<vec4<u32>, 14>,
}

// A shape as SPRIG_BUFFER_EFFECTS holds it, 80 bytes.
struct InstRecord {
    u: vec4<u32>,
    ab: vec4<f32>,
    pn: vec4<f32>,
    rg: vec4<f32>,
    dash: vec4<f32>,
}

struct FxDraw {
    first: u32,
    globals: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<storage, read> fx_globals: array<FxGlobalsSlot>;
@group(0) @binding(1) var<storage, read> shapes: array<InstRecord>;

var<immediate> fx_draw: FxDraw;

fn sprig_fx_globals() -> Globals {
    return fx_globals[fx_draw.globals].g;
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> Vary {
    let r = shapes[fx_draw.first + ii];
    var i: Inst;
    i.u = r.u;
    i.ab = r.ab;
    i.pn = r.pn;
    i.rg = r.rg;
    i.dash = r.dash;
    var v = sprig_fx_vertex(vi, i);
    // +y up in Sprig's clip space, down in RenderingDevice's.
    v.pos.y = -v.pos.y;
    return v;
}

@fragment
fn fs(v: Vary) -> @location(0) vec4<f32> {
    return sprig_fx_fragment(v);
}
