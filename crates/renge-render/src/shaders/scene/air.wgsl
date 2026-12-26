// Haze and the light in it (haze.rs), between the camera and what is drawn.

/// The haze up to a point: rgb the light it adds, a the share it lets through.
fn haze_to(world: vec3<f32>) -> vec4<f32> {
//#if FULL_BINDINGS
    if (g.haze.x > 0.0) {
        let p = g.view_proj * vec4<f32>(world - g.cam_pos.xyz, 1.0);
        return haze_at(p.xy / max(p.w, 1e-4) * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5), p.w);
    }
//#endif
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}

fn haze_at(uv: vec2<f32>, deep: f32) -> vec4<f32> {
//#if FULL_BINDINGS
    // (a cell holds the sum up to its far side)
    let z = sqrt(clamp(deep / g.haze.x, 0.0, 1.0)) - 0.5 / f32(textureDimensions(haze_tex).z);
    return textureSampleLevel(haze_tex, sky_sampler, vec3<f32>(uv, z), 0.0);
//#else
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
//#endif
}

fn hazed(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if (g.haze.x <= 0.0) { return c; }
    let h = haze_to(world);
    return c * h.a + h.rgb;
}

/// The same for the sky, behind all of it.
fn hazed_sky(c: vec3<f32>, ndc: vec2<f32>) -> vec3<f32> {
    if (g.haze.x <= 0.0) { return c; }
    let h = haze_at(ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5), g.haze.x);
    return c * h.a + h.rgb;
}

/// Takes the haze up to a point out of a picture that has it already (what is
/// seen through water gets it once more with the water).
fn unhazed(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if (g.haze.x <= 0.0) { return c; }
    let h = haze_to(world);
    return max(c - h.rgb, vec3<f32>(0.0)) / max(h.a, 0.05);
}
