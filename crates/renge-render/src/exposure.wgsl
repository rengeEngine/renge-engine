// How bright the finished scene is, as a tiny picture (exposure.rs): each
// pixel the brightness of one tile of the screen, in stops from LOW to HIGH.

struct Measure { k: f32, pad: vec3<f32> };
@group(0) @binding(0) var<uniform> m: Measure;
@group(0) @binding(1) var scene: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    let tile = size / TILES;
    var stops = 0.0;
    for (var i = 0; i < 16; i++) {
        let inside = (vec2<f32>(f32(i & 3), f32(i >> 2)) + 0.5) * 0.25;
        let p = min(vec2<i32>((floor(at.xy) + inside) * tile), vec2<i32>(size) - vec2<i32>(1));
        let e = textureLoad(scene, p, 0).rgb;
        let light = dot(e * e, vec3<f32>(0.2126, 0.7152, 0.0722)) / m.k;
        stops += clamp(log2(max(light, 1e-9)), LOW, HIGH);
    }
    return vec4<f32>((stops / 16.0 - LOW) / (HIGH - LOW), 0.0, 0.0, 1.0);
}
