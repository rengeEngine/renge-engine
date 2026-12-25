// What glass and see-through Neon show of the scene behind them.

//#if STANDARD_BINDINGS
@group(2) @binding(0) var glass_scene: texture_2d<f32>;
@group(2) @binding(1) var glass_depth: texture_2d<f32>;

fn glass_scene_at(rel: vec3<f32>, normal: vec3<f32>, alpha: f32) -> vec4<f32> {
    let delta = -rel;
    let eta = mix(0.66, 1.0, (1.0 - alpha) * (1.0 - alpha));
    let projected = g.view_proj * vec4<f32>(rel, 1.0);
    let displaced = g.view_proj * vec4<f32>(
        -(delta * (1.0 + 3.0 * eta / max(dot(delta, normal), 0.01)) + normal * (3.0 * (1.0 - eta))), 1.0);
    let uv = projected.xy / projected.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    let refracted = displaced.xy / displaced.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    let edge = refracted - vec2<f32>(0.5);
    let offset = (refracted - uv) * clamp(vec2<f32>(1.0) - 4.0 * edge * edge, vec2<f32>(0.0), vec2<f32>(1.0));
    let size = vec2<f32>(textureDimensions(glass_scene));
    // Studio 0.750 sets RefractionBias
    // to the sum of the inverse dimensions. Both taps use the same UV
    // radius, including on a non-square target.
    let radius = 1.0 / size.x + 1.0 / size.y;
    let bias = offset * (radius / max(length(offset), 1e-8));
    // Studio 0.750 GlassTransparentFS reads normalized G-buffer depth
    // scaled by 500 studs. Beyond that limit the ray stays unshifted,
    // even against the sky (zero in our reversed-Z depth texture).
    var behind = 500.0;
    for (var side = -1; side <= 1; side += 2) {
        let test_uv = clamp(refracted + f32(side) * bias, vec2<f32>(0.0), vec2<f32>(1.0));
        let pixel = clamp(vec2<i32>(test_uv * size), vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
        // Reversed-Z infinite-far depth (near / view_z) -> linear view_z (matching projected.w).
        let z = textureLoad(glass_depth, pixel, 0).r;
        if (z > 0.0) {
            behind = min(behind, g.ssao.z / z);
        }
    }
    let s = textureSampleLevel(glass_scene, sky_sampler, uv + offset * clamp(behind - projected.w, 0.0, 1.0), 0.0);
    return vec4<f32>(scene_dec(s.rgb), s.a);
}
//#endif

fn sq(c: vec3<f32>) -> vec3<f32> {
    return c * c;
}

// neon shader.0..3: 4 * pow(1.35 * encoded Color3, 4).
// Instance colours are already squared, so square again in linear space.
const NEON_GLOW: f32 = 13.286025; // 4 * 1.35^4

// See-through Neon, as Studio draws it (Laser Tag RenderDoc captures,
// ): neon shader writes
// e = sqrt(clamp(L × Exposure_DoFDistance.y)) (CB0[20].y = 0.25 × exposure)
// with alpha 1 − visibility × Transparency, and the pipeline blends
// SrcAlpha / InvSrcAlpha into the R10G10B10A2_UNORM scene, i.e. in that
// square-root encoding; ImageProcessFXCompositionLinearFS decodes 4 e².
// The scene here is linear float, so the encoded blend is done against the
// opaque snapshot (glass_scene) and returned premultiplied: exact over the
// opaque scene, see-through layers between keep their (1 − alpha) share.
fn neon_over_scene(glow: vec3<f32>, a: f32, frag: vec2<f32>) -> vec4<f32> {
//#if STANDARD_BINDINGS
    let k = 0.25 * max(g.params.y, 1e-4);
    let size = vec2<i32>(textureDimensions(glass_scene));
    let behind = max(textureLoad(glass_scene, clamp(vec2<i32>(frag), vec2<i32>(0), size - vec2<i32>(1)), 0).rgb, vec3<f32>(0.0));
    let e = a * sqrt(clamp(glow * k, vec3<f32>(0.0), vec3<f32>(1.0)))
        + (1.0 - a) * sqrt(clamp(behind * k, vec3<f32>(0.0), vec3<f32>(1.0)));
    let blended = e * e / k;
    return vec4<f32>(max(blended - (1.0 - a) * behind, vec3<f32>(0.0)), a);
//#else
    return vec4<f32>(glow * a, a);
//#endif
}

