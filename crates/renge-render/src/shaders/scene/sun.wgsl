// The sun's light and its shadow.

/// Sun shadow: 1 lit, 0 shadowed. As Studio's part FS
/// (DefaultUnifiedFlatOpaqueFS 8): the cascades' visibility, handed to the voxel sun over
/// SUN_DIST .. SUN_DIST + 1 / HYBRID_LERP_SLOPE studs from the camera.
fn sun_shadow(world: vec3<f32>, n: vec3<f32>) -> f32 {
    return sun_visibility(world, n) * sun_cover();
}

/// Terrain.Clouds' sun cover (clouds.rs; 1 = clear), Studio's SkyAmbient.w:
/// its surface shaders scale direct sunlight by cover and SkyAmbientNoIBL
/// by skylight × (2 − cover). `sun_shadow` carries this first cover factor.
/// The Realistic part and terrain highlights apply two more factors.
fn sun_cover() -> f32 {
    return g.outdoor.w;
}

/// The outdoor ambient's gain under the clouds (2 − cover).
fn sky_gain() -> f32 {
    return 2.0 - g.outdoor.w;
}

fn sun_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    return sun_visibility_at(world, n, world);
}

fn sun_visibility_with_voxel(world: vec3<f32>, receiver: vec3<f32>, voxel: f32) -> f32 {
    if (g.bloom.z < 0.5) { return 1.0; }
    if (g.sun_color.w > 0.5 && g.env_spec.z <= 0.5) { return voxel; }
    let mapped = sun_shadow_map(receiver);
    if (mapped < 0.0) { return voxel; }
    // Captured Soft/ShadowMap grass FS4438 _645..740 uses the same
    // distance hand-off when the map gate is enabled (cb0[53].x > 0).
    return mix(mapped, voxel, clamp((length(world - g.cam_pos.xyz) - SUN_DIST) * HYBRID_LERP_SLOPE, 0.0, 1.0));
}

fn sun_visibility_at(world: vec3<f32>, n: vec3<f32>, receiver: vec3<f32>) -> f32 {
    if (g.bloom.z < 0.5) { return 1.0; }
    let voxel = light_grid_sun(world, n);
    return sun_visibility_with_voxel(world, receiver, voxel);
}

/// The cascades alone (sun_shadow.rs): the first whose sphere holds the
/// point, else the last; its EVSM moments at the point. −1 outside its tile.
fn sun_shadow_map(world: vec3<f32>) -> f32 {
    let d0 = world - g.sun_sphere[0].xyz;
    let d1 = world - g.sun_sphere[1].xyz;
    let d2 = world - g.sun_sphere[2].xyz;
    var i = 3;
    if (dot(d0, d0) < g.sun_sphere[0].w) {
        i = 0;
    } else if (dot(d1, d1) < g.sun_sphere[1].w) {
        i = 1;
    } else if (dot(d2, d2) < g.sun_sphere[2].w) {
        i = 2;
    }
    let p = g.sun_casc[i] * vec4<f32>(world - g.sun_sphere[i].xyz, 1.0);
    if (any(p.xy <= vec2<f32>(0.0)) || any(p.xy >= vec2<f32>(1.0))) {
        return -1.0;
    }
    let r = g.sun_rect[i];
    let half_texel = 0.5 / vec2<f32>(textureDimensions(sun_evsm_tex));
    let uv = clamp(r.xy + p.xy * r.zw, r.xy + half_texel, r.xy + r.zw - half_texel);
    let m = textureSampleLevel(sun_evsm_tex, lshadow_sampler, uv, 0.0);
    return evsm_visibility(m, 2.0 * p.z - 1.0);
}

/// Studio's EVSM test (the sun's cascades and the local lights' cube faces
/// alike): Chebyshev on the positive and the negative warp of depth `z`
/// (−1..1) with the bias as minimum variance, light-bleed cut
/// (p − 0.2) × 1.25, the lesser of the two.
fn evsm_visibility(m: vec4<f32>, z: f32) -> f32 {
    let ep = exp(EVSM_POS_EXP * z);
    let en = -exp(-EVSM_NEG_EXP * z);
    let mv = vec2<f32>(EVSM_POS_EXP, EVSM_NEG_EXP) * EVSM_SHADOW_BIAS * vec2<f32>(ep, en);
    let mv2 = mv * mv;
    let vp = max(m.y - m.x * m.x, mv2.x);
    let dp = ep - m.x;
    let vn = max(m.w - m.z * m.z, mv2.y);
    let dn = en - m.z;
    let pp = select(clamp((vp / (vp + dp * dp) - EVSM_BLEED_CUT) / (1.0 - EVSM_BLEED_CUT), 0.0, 1.0), 1.0, ep <= m.x);
    let pn = select(clamp((vn / (vn + dn * dn) - EVSM_BLEED_CUT) / (1.0 - EVSM_BLEED_CUT), 0.0, 1.0), 1.0, en <= m.z);
    return min(pp, pn);
}

