// What every pass is given: the frame's globals, the lamps, the pixel probe.

const VIEWPORT_SAMPLES: i32 = 4;

//#if PIXEL_PROBE
struct PixelProbeEvent {
    info: vec4<f32>,
    albedo_rough: vec4<f32>,
    normal_f0: vec4<f32>,
    ambient_sky: vec4<f32>,
    outdoor_lgsun: vec4<f32>,
    env_diff_shadow: vec4<f32>,
    env_spec_fog: vec4<f32>,
    sun_diff_pad: vec4<f32>,
    sun_spec_pad: vec4<f32>,
    local_diff_pad: vec4<f32>,
    local_spec_pad: vec4<f32>,
    out_rgb_pad: vec4<f32>,
};
struct PixelProbeBuf {
    target_x: u32,
    target_y: u32,
    count: atomic<u32>,
    _pad: u32,
    events: array<PixelProbeEvent, 16>,
};
@group(3) @binding(0) var<storage, read_write> pixel_probe: PixelProbeBuf;

fn pixel_probe_push(
    clip_pos: vec4<f32>,
    stage: f32,
    flags: u32,
    alpha: f32,
    albedo: vec3<f32>,
    rough: f32,
    normal: vec3<f32>,
    f0: f32,
    ambient: vec3<f32>,
    sv: f32,
    outdoor: vec3<f32>,
    lgy: f32,
    env_diff: vec3<f32>,
    shadow: f32,
    env_spec: vec3<f32>,
    fog_f: f32,
    sun_diff: vec3<f32>,
    sun_spec: vec3<f32>,
    local_diff: vec3<f32>,
    local_spec: vec3<f32>,
    out_rgb: vec3<f32>,
) {
    if (u32(clip_pos.x) == pixel_probe.target_x && u32(clip_pos.y) == pixel_probe.target_y) {
        let idx = atomicAdd(&pixel_probe.count, 1u);
        if (idx < 16u) {
            pixel_probe.events[idx] = PixelProbeEvent(
                vec4<f32>(stage, f32(flags), clip_pos.z, alpha),
                vec4<f32>(albedo, rough),
                vec4<f32>(normal, f0),
                vec4<f32>(ambient, sv),
                vec4<f32>(outdoor, lgy),
                vec4<f32>(env_diff, shadow),
                vec4<f32>(env_spec, fog_f),
                vec4<f32>(sun_diff, 0.0),
                vec4<f32>(sun_spec, 0.0),
                vec4<f32>(local_diff, 0.0),
                vec4<f32>(local_spec, 0.0),
                vec4<f32>(out_rgb, 0.0),
            );
        }
    }
}
//#endif

// renge viewport shader: sky, parts, lines, shadows and the final image.
//
// Lighting follows Studio's own shaders and measurements (see
// ): colours are linearised by squaring (gamma 2.0),
// light = Ambient + max(OutdoorAmbient - Ambient, 0) x sky visibility
// + sun x shadow + local lights, the scene is drawn into a float target,
// and the post pass applies exposure, the tone mapper (Default: Studio's
// measured curve; Retro: sqrt), colour correction and bloom.

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>, // camera-relative (camera at the origin): world = cam_pos + (inv * ndc).xyz / w
    cam_pos: vec4<f32>,
    sun_dir: vec4<f32>,      // xyz toward the sun, w irradiance (0.5 x Brightness)
    sun_color: vec4<f32>,    // rgb (ColorShift_Top hue, average 1), w LightingStyle (0 Realistic, 1 Soft)
    ambient: vec4<f32>,      // Ambient (squared)
    outdoor: vec4<f32>,      // max(OutdoorAmbient - Ambient, 0) (squared)
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    params: vec4<f32>,       // x lights, y exposure (2^ExposureCompensation), z tonemapper (0 Default, 1 Retro, -1 Film), w sky (0 gradient, 1 box)
    fog: vec4<f32>,          // x FogStart, y FogEnd, z on, w sky brightness
    fog_color: vec4<f32>,    // w how much finer textures are read (upscale.rs), 1 = as they are
    cc: vec4<f32>,           // ColorCorrection Brightness, Contrast, Saturation, on
    cc_tint: vec4<f32>,      // TintColor, w Bloom Intensity
    bloom: vec4<f32>,        // x Threshold, y Size (BloomEffect units, 24 = Studio's glow), z shadows on
    sun_casc: array<mat4x4<f32>, 4>, // the sun's shadow cascades: world to the tile's (u, v, depth)
    sun_sphere: array<vec4<f32>, 4>, // each cascade's sphere: centre, radius squared
    sun_rect: array<vec4<f32>, 4>,   // each tile in the atlas: corner, size (UV)
    sky_rot: vec4<f32>,      // x stars (0/1), y blur size, z debug view, w 1 = the drawn sky takes the time-of-day levels (a custom Sky)
    env: array<vec4<f32>, 6>, // skybox irradiance x EnvironmentDiffuseScale (+X, -X, +Y, -Y, +Z, -Z)
    sky_tint: vec4<f32>,     // the sky (and its light) by time of day: 1 by day, a dim blue at dusk, 0 deep at night
    lightgrid: vec4<f32>,    // xyz Studio's light grid's first voxel, w studs out along the normal (0 = none yet)
    atmos: vec4<f32>,        // Atmosphere: rgb haze band colour, w band strength at the horizon (0 = none)
    env_spec: vec4<f32>,     // x EnvironmentSpecularScale (0 when the Technology has no sky reflection), y roughness
    lightocc: vec4<f32>,     // xyz the light occupancy grid's first voxel, w studs per voxel (0 = no grid)
    atmos_cube: array<vec4<f32>, 6>, // Atmosphere haze toward +X, -X, +Y, -Y, +Z, -Z (irradiance x FogColor)
    atmos_sky: vec4<f32>,    // x fogOffset.x, y fogOffset.y, z Glare, w Offset
    atmos_glare: vec4<f32>,  // xyz glare exponents (from Decay)
    env_indoor: array<vec4<f32>, 6>, // AmbientCube[6..11]: indoor environment irradiance x EnvironmentDiffuseScale
    sky_grad: array<vec4<f32>, 2>,   // SkyGradientTop (c0^2, w EnvDiffuse), SkyGradientBottom (c1^2, w EnvSpecular)
    lamp1: vec4<f32>,        // Lamp1: the back light (faces turned away from the sun / moon), rgb
    ssao: vec4<f32>,         // half projection diagonal, near plane, SSAO on
    dof: vec4<f32>,
    perf: vec4<f32>,         // x shading detail, y 1 = flat probe (see render/), z/w spare
    low_ambient: vec4<f32>,
    low_outdoor: vec4<f32>,
    sun_disc: vec4<f32>,       // xyz true astronomical sun direction, w tan(SunAngularSize/2) (0 = hidden)
    sun_disc_color: vec4<f32>, // xyz linear HDR sun colour (pre-texture, pre-atmos), w 1 = sample bound sun tex, 0 = procedural disc
    moon_disc: vec4<f32>,      // xyz moon direction, w tan(MoonAngularSize/2) (0 = hidden)
    moon_disc_color: vec4<f32>, // xyz linear HDR moon colour (pre-texture, pre-atmos), w 1 = sample bound moon tex, 0 = procedural disc
    bounce: array<vec4<f32>, 2>, // light that bounces (bounce.rs): each grid's first cell, w studs per cell (0 = none)
    bounce_eye: vec4<f32>,     // a place in the open in the camera's room (bounce.rs eye)
    mirror_vp: mat4x4<f32>,    // reflections (mirror.rs): from the camera to clip space in the last frame
    mirror: vec4<f32>,         // x reflections on, y the kept picture's pixels a stud a stud away, z its last mip, w contact shadows on
    haze: vec4<f32>,           // x how far haze (haze.rs) is drawn, 0 none; yz a reflected ray's steps at most, and pixels between them
};

struct Light {
    pos_range: vec4<f32>,    // position, Range
    color: vec4<f32>,        // rgb colour^2 x Brightness, w kind (0 point, 1 spot, 2 surface)
    dir: vec4<f32>,          // spot / surface direction, w cos(half angle)
    extra: vec4<f32>,        // surface: half width / height of the face, z 1 = Shadows (parts block it), w unused
    surface_u: vec4<f32>,
    surface_v: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;

// This pixel is of a part drawn in front of everything (part_vertex.wgsl).
var<private> part_in_front: bool = false;
//#if STORAGE_LIGHTS
@group(0) @binding(1) var<storage, read> lights: array<Light>;
//#else
@group(0) @binding(1) var<uniform> lights: array<Light, 64>;
//#endif

//#if FULL_BINDINGS
// The lights per world cell (light_cells.rs): 28-word header for three nested
// cascades (near, mid, and tight-AABB far), cell start tables, concatenated
// light indices, then cull records.
@group(0) @binding(23) var<storage, read> light_cells: array<vec4<u32>>;
//#endif

