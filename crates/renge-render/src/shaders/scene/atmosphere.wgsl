// The air and the sky's colour.

/// How much of the skybox shows through the haze in this direction (1 = no Atmosphere).
fn atmos_t(dir: vec3<f32>) -> f32 {
    if (g.atmos.w < 0.5) {
        return 1.0;
    }
    let y = max(dir.y, 1e-5);
    return clamp(exp2(g.atmos_sky.x / (ATMOS_T_EPS + pow(y, g.atmos_sky.y))), 0.0, 1.0);
}

/// The haze in this direction: the irradiance cube weighted by dir² (AdvSkyFS).
fn atmos_haze(dir: vec3<f32>) -> vec3<f32> {
    let p = clamp(dir, vec3<f32>(0.0), vec3<f32>(1.0));
    let n = clamp(-dir, vec3<f32>(0.0), vec3<f32>(1.0));
    let p2 = p * p;
    let n2 = n * n;
    return g.atmos_cube[0].rgb * p2.x + g.atmos_cube[1].rgb * n2.x
        + g.atmos_cube[2].rgb * p2.y + g.atmos_cube[3].rgb * n2.y
        + g.atmos_cube[4].rgb * p2.z + g.atmos_cube[5].rgb * n2.z;
}

fn sky_color(dir: vec3<f32>) -> vec3<f32> {
    return sky_color_lod(dir, 0.0);
}

/// The sky as a surface of this roughness reflects it: Studio reads its
/// prefiltered cube at mip roughness × ENV_SPEC_LOD_SPAN; here that span
/// ends at the skybox's coarsest mip.
fn sky_rough(dir: vec3<f32>, rough: f32) -> vec3<f32> {
    let top = f32(textureNumLevels(sky_tex)) - 1.0;
    return sky_color_lod(dir, max(top - ENV_SPEC_LOD_SPAN * (1.0 - rough), 0.0));
}

fn sky_color_lod(dir: vec3<f32>, lod: f32) -> vec3<f32> {
    return sky_color_lod_k(dir, lod, vec3<f32>(1.0));
}

/// Studio's PrefilteredEnvTexture at `lod_from_base` (0..5 from the 128px
/// base mip). When Atmosphere is baked into the prefiltered mips of `sky_tex`
/// (`g.atmos_glare.w > 0.5`), those mips already contain AdvSkyEnvFS
/// (sky + haze + sun glare) GGX-prefiltered and sqrt(lin / 4) encoded, so
/// sampling stays smooth across the horizon instead of dropping to haze at
/// dir.y <= 0.
fn env_sky_lod(dir: vec3<f32>, lod_from_base: f32) -> vec3<f32> {
    let top = f32(textureNumLevels(sky_tex)) - 1.0;
    let lod = min(max(top - (ATMOS_ENV_CUBE_LEVELS - 1.0), 0.0) + lod_from_base, top);
    if (g.atmos_glare.w > 0.5 && g.params.w > 0.5) {
        let t = textureSampleLevel(sky_tex, sky_sampler, dir, lod).rgb;
        return 4.0 * sq(t);
    }
    return sky_color_lod(dir, lod);
}

/// The drawn sky's time-of-day level in this direction, squared: Studio's
/// SkyVS / AdvSkyVS multiply the skybox texel by
/// mix(c1, c0, clamp(worldY / 1700, 0, 1)) and the FS squares it (c0, c1 from
/// SkyGradientTop / Bottom, unsquared). The skybox mesh is a cube centered on
/// the camera with half-extent 1350 for AdvSky (with Atmosphere) and 2700 for
/// plain Sky (without Atmosphere).
fn sky_level(dir: vec3<f32>) -> vec3<f32> {
    if (g.sky_rot.w <= 0.0) {
        return vec3<f32>(1.0);
    }
    let m = max(max(abs(dir.x), abs(dir.y)), abs(dir.z));
    let half_extent = select(2700.0, 1350.0, g.atmos.w > 0.5);
    let cube_y = dir.y * half_extent / max(m, 1e-5);
    let q = clamp(cube_y * (1.0 / 1700.0), 0.0, 1.0);
    let l = mix(sqrt(max(g.sky_grad[1].rgb, vec3<f32>(0.0))), sqrt(max(g.sky_grad[0].rgb, vec3<f32>(0.0))), q);
    return l * l;
}

/// sky_color_lod with the skybox's texels (before any haze) times `k`.
fn sky_color_lod_k(dir: vec3<f32>, lod: f32, k: vec3<f32>) -> vec3<f32> {
    var c: vec3<f32>;
    if (g.params.w > 0.5) {
        // Skybox faces (custom or default sky512_*), dimmed by time-of-day levels.
        let t = textureSampleLevel(sky_tex, sky_sampler, dir, lod).rgb;
        c = sq(t) * k;
    } else {
        let h = clamp(dir.y, -1.0, 1.0);
        c = mix(g.sky_horizon.rgb, g.sky_top.rgb, pow(clamp(h, 0.0, 1.0), 0.55));
        if (h < 0.0) {
            c = mix(g.sky_horizon.rgb, g.sky_horizon.rgb * 0.55, clamp(-h * 3.0, 0.0, 1.0));
        }
        c = c * k;
    }
    if (g.atmos.w < 0.5) {
        return c;
    }
    let t = atmos_t(dir);
    // The sun's glare: Lamp0Color x clamp((0.5 + 0.5 dot(dir, toward sun))^exp x (1 - t)) x Glare.
    let gl = clamp(pow(vec3<f32>(0.5 + 0.5 * dot(dir, normalize(g.sun_dir.xyz))), g.atmos_glare.xyz) * (1.0 - t),
        vec3<f32>(0.0), vec3<f32>(1.0)) * g.atmos_sky.z;
    let haze = atmos_haze(dir) + g.sun_color.rgb * g.sun_dir.w * gl;
    return mix(haze, c, t);
}

