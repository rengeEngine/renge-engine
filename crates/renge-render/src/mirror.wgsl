// Keeps the finished scene for the next frame's reflections (mirror.rs):
// linear colour, and how far away it is in alpha.

struct Keep { near: f32, k: f32, two: vec2<f32> };
@group(0) @binding(0) var<uniform> keep: Keep;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var linear: sampler;
@group(0) @binding(3) var depth: DEPTH_TEXTURE;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

const FRONT_DEPTH: f32 = 0.9; // mech.rs

@fragment
fn fs_first(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    let uv = at.xy * 2.0 / size;
    let e = textureSampleLevel(scene, linear, min(uv, vec2<f32>(1.0)), 0.0).rgb;
    let p = min(vec2<i32>(at.xy * 2.0), vec2<i32>(size) - vec2<i32>(1));
    // Reversed depth without a far end: near / distance, 0 for the sky.
    let z = textureLoad(depth, p, 0);
    // A part drawn in front (part_vertex.wgsl in_front): its own depth, below 0
    // to tell it from the rest.
    if (z > FRONT_DEPTH) {
        return vec4<f32>(e * e / keep.k, -min(keep.near * (1.0 - FRONT_DEPTH) / max(z - FRONT_DEPTH, 1e-7), FAR));
    }
    return vec4<f32>(e * e / keep.k, min(keep.near / max(z, 1e-7), FAR));
}

@fragment
fn fs_smaller(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(scene));
    let uv = at.xy * 2.0 * texel;
    // Wider than the four texels under it, or rough reflections show squares.
    var c = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let side = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1) * 2.0 - 1.0);
        c += textureSampleLevel(scene, linear, uv + side * texel, 0.0);
    }
    return c * 0.25;
}
