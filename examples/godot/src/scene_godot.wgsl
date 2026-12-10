// The scene a page is drawn over (a SubViewport's picture), copied into the root target texel for texel, opaque:
// Godot leaves a 3D viewport's alpha at zero when its background isn't transparent. One triangle covers the
// target; shader.rs translates this to SPIR-V with naga.

@group(0) @binding(0) var scene: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = textureDimensions(scene);
    let texel = vec2<u32>(at.xy);
    // Past the scene's edge (it's a frame behind a resize), the target stays clear.
    if texel.x >= size.x || texel.y >= size.y {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(textureLoad(scene, texel, 0).rgb, 1.0);
}
