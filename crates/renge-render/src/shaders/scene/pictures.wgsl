// The pictures the scene reads: sky, shadows, light grids, the scene behind glass.

@group(0) @binding(2) var sky_tex: texture_cube<f32>;
@group(0) @binding(3) var sky_sampler: sampler;
// The sun's shadow cascades (sun_shadow.rs): EVSM moments, four tiles.
@group(0) @binding(4) var sun_evsm_tex: texture_2d<f32>;
@group(0) @binding(11) var lightgrid_tex: texture_3d<f32>;
// Local light shadows (Studio's Future path, Studio measurements "Local light
// shadows"): EVSM moments per cube face, packed in one atlas.
struct ShadowSlot {
    vp: array<mat4x4<f32>, 6>, // per face (+X, −X, +Y, −Y, +Z, −Z): view-projection
    pos: vec4<f32>,            // light position, w 1 / Range
    tile: vec4<f32>,           // x fade-in, yz the light's face block in the atlas (uv), w a face's side (lshadow.rs)
};
// (Bindings 14, 15, 17 and 21 are left out of the reduced binding set for
// OpenGL's 16 texture units / OpenGL 4.0 without storage buffers: render/
// REDUCED_BINDINGS.)
//#if FULL_BINDINGS
@group(0) @binding(15) var lshadow_tex: texture_2d<f32>;
//#endif
@group(0) @binding(16) var lshadow_sampler: sampler;
//#if FULL_BINDINGS
@group(0) @binding(17) var<storage, read> lshadow_slots: array<ShadowSlot>;
//#endif
@group(0) @binding(20) var localgrid_tex: texture_3d<f32>;
//#if STANDARD_BINDINGS
@group(0) @binding(12) var lightocc_tex: texture_3d<f32>;
// The scene environment probe (env_probe.rs): PrefilteredEnvIndoorTexture
// and PrefilteredEnvBlendTargetTexture, linear RGB, 128 px, 8 levels.
@group(0) @binding(13) var indoor_tex: texture_cube<f32>;
//#endif
//#if FULL_BINDINGS
@group(0) @binding(21) var indoor_next: texture_cube<f32>;
@group(0) @binding(14) var brdf_lut: texture_2d<f32>;
@group(0) @binding(24) var bounce_tex: texture_3d<f32>;
// (a: the distance; below 0 for a part drawn in front)
@group(0) @binding(25) var mirror_tex: texture_2d<f32>;
@group(0) @binding(26) var haze_tex: texture_3d<f32>;
//#endif

