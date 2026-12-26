//! What every shader is told about the frame, as it is laid out on the graphics chip, and which bindings the smaller sets leave out.

use super::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient: [f32; 4],
    pub outdoor: [f32; 4],
    pub sky_top: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub params: [f32; 4],
    pub fog: [f32; 4],
    pub fog_color: [f32; 4],
    pub cc: [f32; 4],
    pub cc_tint: [f32; 4],
    pub bloom: [f32; 4],
    /// The sun's shadow cascades (sun_shadow.rs): world to each tile's
    /// (u, v, depth), each sphere (centre, radius²), each tile in the atlas.
    pub sun_casc: [[[f32; 4]; 4]; 4],
    pub sun_sphere: [[f32; 4]; 4],
    pub sun_rect: [[f32; 4]; 4],
    pub sky_rot: [f32; 4],
    /// Skybox irradiance facing +X, −X, +Y, −Y, +Z, −Z, times EnvironmentDiffuseScale.
    pub env: [[f32; 4]; 6],
    /// The sky's brightness (and its light's) by time of day.
    pub sky_tint: [f32; 4],
    /// Light grid (lightgrid.rs): xyz its first voxel, w studs out along the normal (0 = none yet).
    pub lightgrid: [f32; 4],
    /// Atmosphere (round 26): rgb the haze band colour (linear), w the
    /// band strength at the horizon (0 = no Atmosphere).
    pub atmos: [f32; 4],
    /// x EnvironmentSpecularScale (0 = no sky reflection), y roughness (round 26).
    pub env_spec: [f32; 4],
    /// Parts blocking local lights (round 26, lightocc.rs): xyz the grid's
    /// first voxel, w studs per voxel (0 = no grid).
    pub lightocc: [f32; 4],
    /// Atmosphere haze toward +X, −X, +Y, −Y, +Z, −Z (AdvSkyFS irradiance × FogColor).
    pub atmos_cube: [[f32; 4]; 6],
    /// x fogOffset.x, y fogOffset.y, z Glare, w Offset.
    pub atmos_sky: [f32; 4],
    /// xyz the glare's exponents per channel (from Decay).
    pub atmos_glare: [f32; 4],
    /// Studio's indoor environment light (AmbientCube[6..11]): the
    /// irradiance of textures/sky/indoor512 × EnvironmentDiffuseScale,
    /// +X, −X, +Y, −Y, +Z, −Z (Studio measurements "Environment light and AO").
    pub env_indoor: [[f32; 4]; 6],
    /// SkyGradientTop / Bottom (CB0[30] / [31]): the time-of-day sky
    /// levels c0², c1²; w EnvironmentDiffuse / SpecularScale.
    pub sky_grad: [[f32; 4]; 2],
    /// Lamp1: the back light (faces turned from Lamp0), rgb.
    pub lamp1: [f32; 4],
    /// Screen-space AO: x, y half the projection diagonal, z near plane, w on.
    pub ssao: [f32; 4],
    pub dof: [f32; 4],
    /// Render tuning: x shading detail (2 high, 1 medium, 0 low), y 1 =
    /// RENGE_PROBE_FLAT (a flat colour from every part, measuring the
    /// raster's cost without the shading), z the terrain probe, w Automatic.
    pub perf: [f32; 4],
    /// Studio's low-quality ambient terms with the environment cubes
    /// averaged into indoor and skylight contributions. Ambient .w is
    /// the low vertex shader's gloss byte, from our flat-material roughness.
    pub low_ambient: [f32; 4],
    /// w 1: the light grid holds the lamps of a Realistic place, for the low
    /// shading tiers (shaders/scene grid_lamps).
    pub low_outdoor: [f32; 4],
    /// Sun celestial body: xyz true astronomical sun direction, w tan(SunAngularSize/2) (0 = hidden).
    pub sun_disc: [f32; 4],
    /// Sun celestial body: xyz linear HDR sun colour (pre-texture, pre-atmos), w 1 = sample bound sun tex.
    pub sun_disc_color: [f32; 4],
    /// Moon celestial body: xyz moon direction, w tan(MoonAngularSize/2) (0 = hidden).
    pub moon_disc: [f32; 4],
    /// Moon celestial body: xyz linear HDR moon colour (pre-texture, pre-atmos), w 1 = sample bound moon tex.
    pub moon_disc_color: [f32; 4],
    /// Light that bounces (bounce.rs): xyz each grid's first cell, w studs per cell (0 = none).
    pub bounce: [[f32; 4]; crate::bounce::GRIDS],
    /// xyz: a place in the open in the camera's room (bounce.rs eye).
    pub bounce_eye: [f32; 4],
    /// Reflections of the last frame (mirror.rs): from this camera to where a
    /// point was in it; x on, y its pixels a stud a stud away, z its last mip,
    /// w over 0 (mirror.rs `contact`): shadows where things touch (shaders/scene contact.wgsl) on.
    pub mirror_vp: [[f32; 4]; 4],
    pub mirror: [f32; 4],
    /// x how far haze (haze.rs) is drawn, 0 none; yz reflections (mirror.rs):
    /// steps at most along a ray, and pixels at least between them.
    pub haze: [f32; 4],
}

/// One local light as the shader reads it (see `Light` in shaders/scene).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct LightRaw {
    pub pos_range: [f32; 4],
    pub color: [f32; 4],
    pub dir: [f32; 4],
    pub extra: [f32; 4],
    pub surface_u: [f32; 4],
    pub surface_v: [f32; 4],
}

/// Maximum local lights when the adapter has no storage buffers (OpenGL 4.0 /
/// Intel HD 4000): `lights` is bound as a fixed-size uniform array (`64 * 96 =
/// 6144` bytes < 16 KiB).
pub const UNIFORM_MAX_LIGHTS: usize = 64;

/// shaders/scene with the measured constants from mech.rs put in front.
/// Globals bindings the reduced set leaves out: the local light shadow
/// atlas (15), local light shadow slots (17), the BRDF table (14), the
/// scene probe's blend target (21) and the lights per cell (23; every
/// light is walked there), the light that bounces (24), reflections (25) and haze (26). With them the part pass binds 10 + 3 + 2
/// textures, post 10 + 3 + 3: OpenGL's 16 texture units per pipeline, and
/// zero storage buffers on OpenGL 4.0.
pub const REDUCED_BINDINGS: [u32; 8] = [14, 15, 17, 21, 23, 24, 25, 26];

/// Additional globals bindings dropped in ultra-tight mode (an OpenGL driver with
/// MAX_TEXTURE_IMAGE_UNITS = 13): voxel occupancy (12) and indoor probe (13).
/// Together with dropping group 2's glass snapshots this brings the main part
/// fragment shader down to 11 sampled textures.
pub const TIGHT_BINDINGS: [u32; 2] = [12, 13];

pub(super) fn reduce_bindings<T>(reduced: bool, tight: bool, mut entries: Vec<T>, binding: impl Fn(&T) -> u32) -> Vec<T> {
    if reduced {
        entries.retain(|e| !REDUCED_BINDINGS.contains(&binding(e)));
    }
    if tight {
        entries.retain(|e| !TIGHT_BINDINGS.contains(&binding(e)));
    }
    entries
}
