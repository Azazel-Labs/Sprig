
// How wgpu gives fx.wgsl its uniform, and the entry points. An engine that binds its own way replaces this part.

@group(0) @binding(0) var<uniform> g: Globals;

fn sprig_fx_globals() -> Globals {
    return g;
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, i: Inst) -> Vary {
    return sprig_fx_vertex(vi, i);
}

@fragment
fn fs(v: Vary) -> @location(0) vec4<f32> {
    return sprig_fx_fragment(v);
}
