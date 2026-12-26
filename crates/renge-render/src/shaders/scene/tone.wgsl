// The tone curve, and how light falls off.

// Local lights (fitted to Studio, RMS ~3 levels): full strength out to
// LIGHT_FADE_START x Range, then x = d - 0.7 Range fades as
// 110 / (110 + x^2) times a smoothstep window to 0 at Range. On top of that
// they are stronger within a few studs (mech::LAMP_NEAR), as real lamps are.
const LIGHT_FADE_START: f32 = 0.71; // Studio light record: inner = 0.71 × Range (mech::LIGHT_INNER)
const LIGHT_FALLOFF_K: f32 = 110.0;
const LAMP_NEAR_GAIN: f32 = 3.0; // mech::LAMP_NEAR_GAIN
const LAMP_NEAR: f32 = 3.0; // mech::LAMP_NEAR
const LAMP_NEAR_SHARE: f32 = 0.25; // mech::LAMP_NEAR_SHARE
const GRID_FALLOFF_K: f32 = 21.6; // the light grid's own: 1.35 voxels² of 16 studs² (lightgrid.rs light_field)

/// ImageProcessFXCompositionLinearFS consumes linear scene values and emits
/// the rational curve directly. Its coefficients already map to display colour;
/// applying a second square root lifted highlights and flattened contrast.
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let y = max(x, vec3<f32>(0.0));
    if (g.params.z >= 0.5) { return sqrt(clamp(y,vec3<f32>(0.0),vec3<f32>(1.0))); }
    let mapped = y * (0.3 * y + vec3<f32>(0.4)) / (y * (0.3 * y + vec3<f32>(0.38)) + vec3<f32>(0.12));
    return clamp(mapped,vec3<f32>(0.0),vec3<f32>(1.0));
}

/// Split-sum environment BRDF terms (A, B) for a roughness and N·V: the
/// analytic fit to the usual lookup table (Karis 2014). Studio reads
/// PrecomputedBRDFTexture at (roughness, N·V).
fn env_brdf(rough: f32, nv: f32) -> vec2<f32> {
    let q = rough * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(q.x * q.x, exp2(-9.28 * nv)) * q.x + q.y;
    return vec2<f32>(-1.04, 1.04) * a004 + q.zw;
}

/// Distance falloff of a local light at distance `d` with range `r`:
/// stronger within a few studs, gone from that by Range (bounce.wgsl has the same).
fn light_falloff(d: f32, r: f32) -> f32 {
    let h = min(LAMP_NEAR, LAMP_NEAR_SHARE * r);
    let left = max(1.0 - d / r, 0.0);
    let near = LAMP_NEAR_GAIN * left * left * h * h / (h * h + d * d);
    return light_falloff_k(d, r, LIGHT_FALLOFF_K) * (1.0 + near);
}
fn light_falloff_k(d: f32, r: f32, falloff: f32) -> f32 {
    let start = LIGHT_FADE_START * r;
    let x = clamp(d, start, r) - start;
    let t = x / max(r - start, 1e-4);
    let window = 2.0 * t * t * t - 3.0 * t * t + 1.0;
    return window * falloff / (falloff + x * x);
}

// Atmosphere: Studio's AdvSkyFS. The
// sky shows through the haze by t = exp2(fogOffset.x / (0.001 +
// max(dir.y, 1e-5)^fogOffset.y)); the haze is the skybox's irradiance cube
// times FogColor, plus the sun's glare; sky = mix(haze, skybox, t).

