// Smooth terrain and its grass.

// Studio's smooth terrain shader (SmoothCluster VS / FS HQ;
// terrain.rs TerrainVertex, terrain_mat.rs): three corner
// materials per triangle, each projected on its own axis with its own random
// turn and offset, blended by barycentric weight sharpened by the textures'
// heights, recoloured in luma / chroma, lit with GGX (F0 0.04).

struct TerrainSolidIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,  // snorm8: xyz, w = corner / 127
    @location(2) palette: vec4<u32>, // the corners' palette entries
    @location(3) axis: vec4<u32>,    // the corners' projection axes
    @location(4) rnd: vec4<u32>,     // the corners' random bytes
};

struct GrassIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,     // snorm8: xyz
    @location(2) pal_flags: vec4<u32>,  // x = palette[0], y = grass flag, z = near flag
    @location(3) wind_local: vec4<f32>, // xy = local wind, z = amplitude, w = height
};

// MSAA can cover a blade sliver without covering the pixel center. Use a
// covered interpolation point so thin triangles cannot extrapolate root/tip
// lighting and world positions far outside their vertex ranges.
// Packed into 7 inter-stage f32 locations (0..6) with zero integer varyings
// and zero 24-bit bit-packing (every flat value is in 0..255, exact even in
// 16-bit precision on some OpenGL drivers).
struct TerrainOut {
    // (invariant: the depth prepass computes the same position from vs_terrain_depth)
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) t0: vec4<f32>, // xyz = world, w = uv2.x
    @location(1) @interpolate(perspective, centroid) t1: vec4<f32>, // xyz = normal, w = uv2.y
    @location(2) @interpolate(perspective, centroid) bary: vec2<f32>, // xy = bary.xy
    @location(3) @interpolate(perspective, centroid) uv01: vec4<f32>,
    @location(4) @interpolate(flat) palette: vec3<f32>,
    @location(5) @interpolate(flat) axis: vec3<f32>,
    @location(6) @interpolate(flat) rnd: vec3<f32>,
};

struct GrassOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) world: vec3<f32>,
    @location(1) @interpolate(perspective, centroid) normal_ao: vec4<f32>,
    @location(2) @interpolate(flat) blade_base: vec3<f32>,
    @location(3) @interpolate(perspective, centroid) grass_direct: vec3<f32>,
    @location(4) @interpolate(perspective, centroid) grass_view: vec4<f32>,
    @location(5) @interpolate(flat) grass_ambient: vec3<f32>,
    @location(6) @interpolate(flat) grass_outdoor: vec3<f32>,
};

// Per palette entry (material × 3 + face), four vec4s:
// [tiling, detiling, rotation, layer (−1 = none)], [height remap scale,
// offset, sharpness, 0], [luma scale, chroma cos, chroma sin, 0],
// [colour (linear) when the pack isn't loaded, 0].
struct TerrainParams {
    p: array<vec4<f32>, 372>,
};
@group(1) @binding(0) var<uniform> tp: TerrainParams;

// Studio's 18 projection axes (terrain.rs AXIS_U / AXIS_V: its CB2 axisU /
// axisV, 0.7 on the diagonals): 0–7 the XZ plane, 8–12 up, 13–17 down.
const TERRAIN_U = array<vec3<f32>, 18>(
    vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-1.0, 0.0, 0.0),
    vec3<f32>(0.7, 0.0, -0.7), vec3<f32>(-0.7, 0.0, -0.7), vec3<f32>(0.7, 0.0, 0.7), vec3<f32>(-0.7, 0.0, 0.7),
    vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(-0.7, 0.7, 0.0), vec3<f32>(-0.7, -0.7, 0.0), vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(-1.0, 0.0, 0.0),
    vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(-0.7, -0.7, 0.0), vec3<f32>(-0.7, 0.7, 0.0), vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(-1.0, 0.0, 0.0),
);
const TERRAIN_V = array<vec3<f32>, 18>(
    vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0),
    vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0),
    vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 0.7, -0.7), vec3<f32>(0.0, -0.7, -0.7),
    vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.7, 0.7), vec3<f32>(0.0, -0.7, 0.7),
);

/// A corner's texture coordinate at `p` (SmoothCluster VS): (P·U, P·V) ×
/// tiling, turned by (r/128 − 1) × rotation and moved by
/// (r, ⌊2.6651442 r⌋) × 1/detiling, r the corner's cell byte.
fn terrain_uv(p: vec3<f32>, pal: u32, axis: u32, rnd: u32) -> vec2<f32> {
    let a = tp.p[pal * 4u];
    let i = min(axis, 17u);
    let uv = vec2<f32>(dot(p, TERRAIN_U[i]), dot(p, TERRAIN_V[i])) * a.x;
    let r = (f32(rnd) / 128.0 - 1.0) * a.z;
    let turned = uv * sqrt(max(1.0 - r * r, 0.0)) + uv.yx * vec2<f32>(r, -r);
    let k = f32(rnd);
    let offset = vec2<f32>(k, floor(k * 2.6651442)) * a.y;
    return turned + offset;
}

// Decoration grass (terrain.rs grass_blades): a blade's tip sinks into the
// ground with distance (Studio's Grass VS: smoothstep over the fade range
// times the blade's height), so far grass shrinks instead of popping.
// Grass bounds are supplied by the shared Rust configuration.
// Studio blades have an untextured olive albedo, independent of ground texels.
const GRASS_BLADE_COLOR: vec3<f32> = vec3<f32>(106.0, 127.0, 63.0) / 255.0;

// Native Grass VS value noise, validated against retained post-VS capture.
fn grass_hash(cell: vec2<f32>) -> f32 {
    // Clamp preserves the finite coordinate range and prevents multiply-add
    // contraction across the native hash rounding boundary.
    let scaled = clamp(cell * 0.3183099031448364, vec2<f32>(-1e20), vec2<f32>(1e20));
    let a = fract(scaled + vec2<f32>(0.7099999785423279, 0.11299999803304672)) * 50.0;
    return -1.0 + 2.0 * fract((a.x * a.y) * (a.x + a.y));
}
fn grass_noise(q: vec2<f32>) -> f32 {
    let cell = floor(q);
    let f = fract(q);
    let u = (f * f) * (vec2<f32>(3.0) - 2.0 * f);
    let a = grass_hash(cell) * (1.0-u.x) + grass_hash(cell+vec2<f32>(1.0,0.0)) * u.x;
    let b = grass_hash(cell+vec2<f32>(0.0,1.0)) * (1.0-u.x) + grass_hash(cell+vec2<f32>(1.0,1.0)) * u.x;
    return a * (1.0-u.y) + b * u.y;
}
fn grass_wind(local: vec2<f32>, phase: f32, direction: vec2<f32>, offset: vec2<f32>, bias: f32, amplitude: f32) -> vec2<f32> {
    return (direction * 0.4 * amplitude) * (grass_noise(local + vec2<f32>(phase) + 2.0 * offset) + bias);
}
// Sun caster pass: Studio's GrassShadowVS_ (the sun cascades' grass caster,
// VS4426 in checks/grass-full-re/sweep) has no wind term, only the distance
// sink, so blade shadows hold still while the blades sway. Drawing swaying
// blades into the 0.07-stud cascade-0 texels made every frame's shadow
// differ (checks/grass-shadow-stability).
fn grass_position(v: GrassIn, wind: bool) -> vec3<f32> {
    return grass_position_from(v, wind, g.cam_pos.xyz);
}
// `eye`: where the distance sink is measured from. The colour pass uses the
// camera; Studio's sun caster pass has its Globals CameraPosition set to the
// cascade's sphere centre, so blades far from that centre are cast sunk.
fn grass_position_from(v: GrassIn, wind: bool, eye: vec3<f32>) -> vec3<f32> {
    return grass_position_at(v, wind, eye, g.cam_pos.w);
}
fn grass_position_at(v: GrassIn, wind: bool, eye: vec3<f32>, seconds: f32) -> vec3<f32> {
    var p = v.pos;
    if (v.pal_flags.y > 0u) {
        // `seconds`: cam_pos.w is elapsed seconds. Phase is in noise-cell units;
        // one cell/second is the explicit compatibility rate (epoch is local).
        let phase = seconds * 1.0;
        if (wind && v.pal_flags.y == 2u) {
            let w = grass_wind(v.wind_local.xy, phase, vec2<f32>(0.5), vec2<f32>(0.0), 0.0, v.wind_local.z);
            p.x += w.x;
            p.z += w.y;
        }
        let d = length(eye - p);
        let height = v.wind_local.w;
        let fade_end = select(GRASS_RADIUS, GRASS_NEAR_RADIUS, v.pal_flags.z == 1u);
        let fade_len = select(GRASS_FADE_LEN, GRASS_NEAR_FADE_LEN, v.pal_flags.z == 1u);
        let visibility = 1.0 - smoothstep(fade_end - fade_len, fade_end, d);
        p.y -= (1.0 - visibility) * height;
    }
    return p;
}

@vertex
fn vs_terrain(v: TerrainSolidIn) -> TerrainOut {
    var o: TerrainOut;
    let p = v.pos;
    o.clip = g.view_proj * vec4<f32>(p - g.cam_pos.xyz, 1.0);
    let corner = u32(round(v.normal.w * 127.0));
    o.bary = vec2<f32>(f32(corner == 0u), f32(corner == 1u));
    o.uv01 = vec4<f32>(
        terrain_uv(v.pos, v.palette.x, v.axis.x, v.rnd.x),
        terrain_uv(v.pos, v.palette.y, v.axis.y, v.rnd.y),
    );
    let uv2 = terrain_uv(v.pos, v.palette.z, v.axis.z, v.rnd.z);
    o.t0 = vec4<f32>(p, uv2.x);
    o.t1 = vec4<f32>(v.normal.xyz, uv2.y);
    o.palette = vec3<f32>(v.palette.xyz);
    o.axis = vec3<f32>(v.axis.xyz);
    o.rnd = vec3<f32>(v.rnd.xyz);
    return o;
}

@vertex
fn vs_terrain_depth(@location(0) pos: vec3<f32>) -> @builtin(position) @invariant vec4<f32> {
    return g.view_proj * vec4<f32>(pos - g.cam_pos.xyz, 1.0);
}

@vertex
fn vs_grass(v: GrassIn) -> GrassOut {
    var o: GrassOut;
    let p = grass_position(v, true);
    o.clip = g.view_proj * vec4<f32>(p - g.cam_pos.xyz, 1.0);
    o.world = p;
    o.normal_ao = vec4<f32>(v.normal.xyz, select(1.0, 0.0, v.pal_flags.y == 2u));
    let albedo = grass_blade_albedo(v.pal_flags.x);
    o.blade_base = albedo * albedo;
    // Grass frame data.x = 2.2 + 1.7 * Lamp0Dir.y. Lamp0Dir points
    // away from the sun; our sun_dir points toward it.
    // Actual capture draw248 cb2[3]=(1.2,.6) on the tint path.
    // Legacy recolor uses (1,0); attenuation is interpolated after VS.
    // (.w 0.7: the engine's own pictures with that recolor's blades)
    let grass_tint = tp.p[v.pal_flags.x * 4u + 2u].w > 0.9;
    let grass_height = select(vec2<f32>(1.0, 0.0), vec2<f32>(1.2, 0.6), grass_tint);
    let grass_ao = exp2((-select(1.0, 0.0, v.pal_flags.y == 2u) * grass_height.x + grass_height.y) * (2.2 - 1.7 * g.sun_dir.y));
    let grass_l = normalize(g.sun_dir.xyz);
    let grass_nl = abs(dot(v.normal.xyz, grass_l));
    o.grass_direct = g.sun_color.rgb * g.sun_dir.w * clamp((grass_nl + 0.9) / 1.9, 0.0, 1.0) * grass_ao;
    if (!TERRAIN_LOW) {
        let to_cam = g.cam_pos.xyz - p;
        let cam_d = length(to_cam);
        let grass_v = to_cam / max(cam_d, 1e-6);
        let grass_h = normalize(grass_l + grass_v);
        let grass_fade = 1.0 - clamp((cam_d - (GRASS_RADIUS) + 40.0) * 0.025, 0.0, 1.0);
        let ghy = clamp(grass_h.y, 0.0, 1.0);
        let ghy2 = ghy * ghy;
        let ghy4 = ghy2 * ghy2;
        o.grass_view = vec4<f32>(grass_nl * 0.5 + 0.5, abs(dot(grass_h, v.normal.xyz)),
            dot(grass_v, -grass_l) * grass_fade * grass_ao,
            (ghy4 * ghy4) * grass_fade * grass_ao);
        let grass_indoor = (g.env_indoor[0].rgb + g.env_indoor[1].rgb + g.env_indoor[2].rgb
            + g.env_indoor[3].rgb + g.env_indoor[4].rgb + g.env_indoor[5].rgb) * (1.0 / 6.0);
        let grass_sky = (g.env[0].rgb + g.env[1].rgb + g.env[2].rgb
            + g.env[3].rgb + g.env[4].rgb + g.env[5].rgb) * (1.0 / 6.0);
        o.grass_ambient = g.ambient.rgb + grass_indoor;
        o.grass_outdoor = g.outdoor.rgb + grass_sky - grass_indoor;
    }
    return o;
}

/// Local lighting on HQ grass blades: 1-tap LightGrid lookup in Soft/ShadowMap
/// mode (GrassFSUnified LQ/SM) and clustered subsurface + blade-specular
/// evaluation in Realistic/Future mode (GrassFSUnified Future). Zero loop
/// iterations when no local light overlaps the blade's cell.
fn local_grass_lights(world: vec3<f32>, n: vec3<f32>, v: vec3<f32>, tip_ao: f32) -> LocalPbr {
    var result: LocalPbr;
    result.diffuse = vec3<f32>(0.0);
    result.specular = vec3<f32>(0.0);
    if (g.sun_color.w > 0.5 || !(g.env_spec.z > 0.5)) {
        result.diffuse = local_grid_light(world, vec3<f32>(0.0, 1.0, 0.0));
        return result;
    }
    if (g.params.x <= 0.0) {
        return result;
    }
    let span = light_span(world);
    for (var j = span.start; j < span.end; j++) {
        if (light_culled_twosided(span, j, world)) { continue; }
        let li = light_index(span, j);
        let light = lights[li];
        let lp = light_point(light, world);
        let to = lp - world;
        let range = light.pos_range.w;
        if (range <= 0.0) { continue; }
        let d2 = max(dot(to, to), 1e-6);
        if (d2 >= range * range) { continue; }
        let d = sqrt(d2);
        let dir = to / d;
        var atten = light_falloff(d, range);
        let kind = light.color.w;
        if (kind > 0.5) {
            let c = dot(-dir, light.dir.xyz);
            var cone: f32;
            if (kind > 1.5 && light.dir.w >= 0.9999) {
                cone = smoothstep(0.998, 0.9999, c);
            } else {
                cone = clamp((c - light.dir.w) / max(1.0 - light.dir.w, 1e-3), 0.0, 1.0);
            }
            atten *= cone * cone;
            if (kind > 1.5) {
                atten *= step(0.0, c);
            }
        }
        if (atten <= 0.0) { continue; }
        if (light.extra.w >= 0.0) {
            atten *= light_shadow(i32(light.extra.w), world);
        } else if (light.extra.z > 0.5) {
            atten *= light_occlusion(world, vec3<f32>(0.0, 1.0, 0.0), lp);
        }
        if (atten <= 0.0) { continue; }
        let surf_boost = select(0.0, sqrt(light.extra.x * light.extra.y) / max(d, 1e-3), kind > 1.5);
        let ndl = clamp(abs(dot(dir, n) + surf_boost), 0.0, 1.0);
        let blade_trans = exp2(-clamp(tip_ao, 0.0, 1.0) * mix(2.2, 0.5, abs(dir.y)));
        let lcol = light.color.rgb * blade_trans * atten;
        let vh = dir + v;
        let h = vh * inverseSqrt(max(dot(vh, vh), 1e-4));
        let half_ndl = ndl * 0.5 + 0.5;
        let back = clamp(dot(v, -dir) * (half_ndl * half_ndl * half_ndl), 0.0, 1.0);
        let nh2 = dot(n, h) * dot(n, h);
        let nh4 = nh2 * nh2;
        let hy = clamp(h.y, 0.0, 1.0);
        let hy2 = hy * hy;
        let hy4 = hy2 * hy2;
        let hy12 = hy4 * hy4 * hy4;
        result.diffuse += (vec3<f32>(back) + vec3<f32>((ndl + 0.9) * 0.5263158)) * lcol;
        result.specular += vec3<f32>((nh4 * nh4) * hy12) * lcol;
    }
    return result;
}

fn grass_blade_albedo(pal: u32) -> vec3<f32> {
    let rc = tp.p[pal * 4u + 2u];
    if (rc.w > 0.5) {
        let mean = tp.p[pal * 4u + 3u];
        let blade_base = select(vec3<f32>(194.0, 196.0, 188.0) / 255.0, mean.rgb, mean.w > 0.5);
        return blade_base * rc.rgb;
    }
    let y = ycocg(GRASS_BLADE_COLOR);
    let yc = vec3<f32>(y.x * rc.x, rc.y * y.y - rc.z * y.z, rc.z * y.y + rc.y * y.z);
    return vec3<f32>(yc.x - yc.z + yc.y, yc.x + yc.z, yc.x - yc.z - yc.y);
}

@fragment
fn fs_grass(in: GrassOut) -> @location(0) vec4<f32> {
    if (TERRAIN_CAPTURE_ID) {
        return vec4<f32>(0.0, 1.0, 0.0, 1.0);
    }
    if (g.perf.z > 0.5) { return vec4<f32>(scene_enc(vec3<f32>(0.02, 0.03, 0.02)), 1.0); }
    let blade_base = in.blade_base;
    let cheap = TERRAIN_LOW || (g.perf.w > 0.5 && g.perf.x < 1.5);
    if (cheap) {
        let grid_n = vec3<f32>(0.0, 1.0, 0.0);
        let grid = light_grid_channels(in.world, grid_n);
        var shadow = grid.y;
        if (g.bloom.z > 0.5) {
            let visibility = sun_shadow_map(in.world);
            shadow = select(shadow, visibility, visibility >= 0.0);
        }
        let light = low_sky(in.world, grid_n, grid.x)
            + grid_lamps(in.world, grid_n) + in.grass_direct * shadow * sun_cover();
        var c = blade_base * light;
        var pp_g_fog = 0.0;
        if (g.fog.z > 0.5) {
            pp_g_fog = fog_amount(length(in.world - g.cam_pos.xyz));
            c = apply_fog(c, fog_rgb_at(in.world), pp_g_fog);
        }
        c = hazed(c, in.world);
//#if PIXEL_PROBE
        pixel_probe_push(in.clip, 7.0, 2u | select(0u, 128u, pp_g_fog > 0.001), 1.0, blade_base, 0.8, grid_n, 0.04, g.low_ambient.rgb, grid.x, g.low_outdoor.rgb * grid.x * sky_gain(), grid.y, vec3<f32>(0.0), shadow, vec3<f32>(0.0), pp_g_fog, in.grass_direct * shadow * sun_cover(), vec3<f32>(0.0), local_grid_light(in.world, grid_n), vec3<f32>(0.0), c);
//#endif
        return vec4<f32>(scene_enc(c), 1.0);
    }
    // HQ grass: light_grid + sun_shadow + local lights (LightGrid in Soft/SM,
    // clustered subsurface + blade specular in Realistic/Future).
    let grid_n = vec3<f32>(0.0, 1.0, 0.0);
    let lg = light_grid_channels(in.world, grid_n);
    let sv = lg.x;
    var grass_shadow = 1.0;
    if (g.env_spec.z > 0.5) {
        grass_shadow = sun_visibility_with_voxel(in.world, in.world, lg.y) * sun_cover();
    }
    let grass_b = bounced(in.world, grid_n, grid_n);
    let grass_ambient = mix(in.grass_ambient, g.ambient.rgb, grass_b.w) + grass_b.rgb;
    let grass_outdoor = in.grass_outdoor * (1.0 - grass_b.w);
    let to_cam = g.cam_pos.xyz - in.world;
    let cam_d = length(to_cam);
    let grass_v = to_cam / max(cam_d, 1e-6);
    let grass_local = local_grass_lights(in.world, in.normal_ao.xyz, grass_v, in.normal_ao.w);
    var grass_c = blade_base * (grass_ambient + grass_outdoor * sv + grass_local.diffuse + in.grass_direct * grass_shadow) + grass_local.specular;
    if (g.env_spec.z > 0.5) {
        let gvx = in.grass_view.x;
        let transmission = clamp(in.grass_view.z * (gvx * gvx * gvx), 0.0, 1.0);
        let gvy = clamp(in.grass_view.y, 0.0, 1.0);
        let gvy2 = gvy * gvy;
        let gvy4 = gvy2 * gvy2;
        let highlight = (gvy4 * gvy4 * gvy4) * in.grass_view.w;
        grass_c += (blade_base * transmission + vec3<f32>(highlight * sun_cover())) * g.sun_color.rgb * g.sun_dir.w * grass_shadow;
    }
    var pp_g_fog = 0.0;
    if (g.fog.z > 0.5) {
        pp_g_fog = fog_amount(cam_d);
        grass_c = apply_fog(grass_c, fog_rgb_at(in.world), pp_g_fog);
    }
    grass_c = hazed(grass_c, in.world);
//#if PIXEL_PROBE
    pixel_probe_push(in.clip, 7.0, 1u | select(0u, 128u, pp_g_fog > 0.001) | select(0u, 256u, g.bloom.z > 0.5), 1.0, blade_base, 0.8, in.normal_ao.xyz, 0.04, grass_ambient, sv, grass_outdoor * sv, lg.y, vec3<f32>(0.0), grass_shadow, vec3<f32>(0.0), pp_g_fog, in.grass_direct * grass_shadow, vec3<f32>(0.0), grass_local.diffuse, grass_local.specular, grass_c);
//#endif
    return vec4<f32>(scene_enc(grass_c), 1.0);
}

fn ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>((c.r + 2.0 * c.g + c.b) * 0.25, (c.r - c.b) * 0.5, (2.0 * c.g - c.r - c.b) * 0.25);
}

// Studio's terrain arrays are 512² (a 1024² pack drops its top level), which is
// level 1 of the 1024² layer: never finer than fp = max(|dx|, |dy|) * 1024 >= 2.
const TERRAIN_FP2_MAX: f32 = (2.0 / 1024.0) * (2.0 / 1024.0);
const TERRAIN_FP2_MIN: f32 = (1e-6 / 1024.0) * (1e-6 / 1024.0);

fn terrain_grad_scale(fp2: f32) -> f32 {
    if (fp2 < TERRAIN_FP2_MAX) {
        return (2.0 / 1024.0) * inverseSqrt(max(fp2, TERRAIN_FP2_MIN));
    }
    return 1.0;
}

/// Stage 1 of SmoothCluster FS HQ: sample only `mat_albedo` (and compute the
/// clamped mip gradients) so height-blend weights can gate Stage 2.
struct TerrainTap {
    t: vec4<f32>,
    gdx: vec2<f32>,
    gdy: vec2<f32>,
    layer: i32,
};

/// One corner's texels (SmoothCluster FS HQ reads three arrays at the
/// corner's coordinate): recoloured albedo as YCoCg, height, the normal
/// map's X / Y, roughness, metalness and the emissive mask.
struct TerrainSample {
    ycocg: vec3<f32>,
    height: f32,
    nxy: vec2<f32>,
    rough: f32,
    metal: f32,
    glow: f32,
};

fn terrain_sample_cheap(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, fp2: f32, pal: u32) -> vec3<f32> {
    let layer = i32(tp.p[pal * 4u].w);
    let rc = tp.p[pal * 4u + 2u];
    var rgb = tp.p[pal * 4u + 3u].rgb;
    var tint_mask = 0.0;
    if (layer >= 0) {
        let k = terrain_grad_scale(fp2);
        let gdx = dx * k;
        let gdy = dy * k;
        rgb = textureSampleGrad(mat_albedo, low_material_sampler, uv, layer, gdx, gdy).rgb;
        if (rc.w > 0.5) {
            tint_mask = textureSampleGrad(mat_emission, low_material_sampler, uv, layer, gdx, gdy).g;
        }
    }
    if (rc.w > 0.5) {
        return ycocg(rgb * mix(vec3<f32>(1.0), rc.rgb, tint_mask));
    }
    let y = ycocg(rgb);
    return vec3<f32>(y.x * rc.x, rc.y * y.y - rc.z * y.z, rc.z * y.y + rc.y * y.z);
}

fn terrain_tap_albedo(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, fp2: f32, pal: u32) -> TerrainTap {
    var r: TerrainTap;
    let layer = i32(tp.p[pal * 4u].w);
    r.layer = layer;
    if (layer >= 0) {
        let k = terrain_grad_scale(fp2);
        r.gdx = dx * k;
        r.gdy = dy * k;
        r.t = textureSampleGrad(mat_albedo, studs_sampler, uv, layer, r.gdx, r.gdy);
    } else {
        r.gdx = dx;
        r.gdy = dy;
        r.t = vec4<f32>(tp.p[pal * 4u + 3u].rgb, 0.5);
    }
    return r;
}

fn terrain_finish_sample(tap: TerrainTap, uv: vec2<f32>, pal: u32, need_glow: bool) -> TerrainSample {
    var s: TerrainSample;
    let rc = tp.p[pal * 4u + 2u];
    var su = vec4<f32>(0.5, 0.5, 1.0, 0.0);
    var aux = vec2<f32>(0.0);
    if (tap.layer >= 0) {
        su = textureSampleGrad(mat_surface, studs_sampler, uv, tap.layer, tap.gdx, tap.gdy);
        if (rc.w > 0.5 || need_glow) {
            aux = textureSampleGrad(mat_emission, studs_sampler, uv, tap.layer, tap.gdx, tap.gdy).rg;
        }
    }
    // MaterialColors recolour (luma scale, chroma turn): Studio bakes it
    // into the array texels, so it blends as YCoCg.
    // A 2022 or MaterialService override layer takes CB4's tint form instead:
    // albedo × mix(1, MaterialColor, tint mask) (row 2 = colour, .w = 1; the
    // mask rides in the emission texture's green channel).
    if (rc.w > 0.5) {
        s.ycocg = ycocg(tap.t.rgb * mix(vec3<f32>(1.0), rc.rgb, aux.y));
    } else {
        let y = ycocg(tap.t.rgb);
        s.ycocg = vec3<f32>(y.x * rc.x, rc.y * y.y - rc.z * y.z, rc.z * y.y + rc.y * y.z);
    }
    s.height = tap.t.a;
    s.nxy = su.rg;
    s.rough = su.b;
    s.metal = su.a;
    s.glow = aux.x;
    return s;
}

override TERRAIN_LOW: bool = false;

fn terrain_shade(in: TerrainOut) -> vec4<f32> {
    let in_world = in.t0.xyz;
    let in_normal = in.t1.xyz;
    let in_uv2 = vec2<f32>(in.t0.w, in.t1.w);
    let in_bary = vec3<f32>(in.bary.x, in.bary.y, max(1.0 - in.bary.x - in.bary.y, 0.0));
    let in_palette = vec3<u32>(round(in.palette));
    let in_axis = vec3<u32>(round(in.axis));
    let in_rnd = vec3<u32>(round(in.rnd));
    // Opt-in capture: same animated geometry, rasterizer and depth writes.
    // Red = exposed terrain, green = decoration blade. No lighting inference.
    if (TERRAIN_CAPTURE_ID) {
        return vec4<f32>(1.0, 0.0, 0.0, 1.0);
    }
    // RENGE_PROBE_FLAT (see part_shade).
    if (g.perf.z > 0.5) { return vec4<f32>(0.02, 0.03, 0.02, 1.0); }
    let n0 = normalize(in_normal);
    // Keep derivatives in uniform control flow before any non-uniform branch.
    let d0x = dpdx(in.uv01.xy) * g.fog_color.w;
    let d0y = dpdy(in.uv01.xy) * g.fog_color.w;
    let d1x = dpdx(in.uv01.zw) * g.fog_color.w;
    let d1y = dpdy(in.uv01.zw) * g.fog_color.w;
    let d2x = dpdx(in_uv2) * g.fog_color.w;
    let d2y = dpdy(in_uv2) * g.fog_color.w;
    let cheap = TERRAIN_LOW || (g.perf.w > 0.5 && g.perf.x < 1.5);
    let a0 = tp.p[in_palette.x * 4u];
    let same_mat = in_palette.x == in_palette.y && in_palette.y == in_palette.z
        && in_axis.x == in_axis.y && in_axis.y == in_axis.z;
    let d0_fp2 = max(dot(d0x, d0x), dot(d0y, d0y));
    var far = 1.0;
    if (d0_fp2 < (1.0 / 49.0)) {
        far = min(sqrt(d0_fp2) * 7.0, 1.0);
    }
    let single_sample = same_mat && (
        (in_rnd.x == in_rnd.y && in_rnd.y == in_rnd.z)
        || (a0.y == 0.0 && a0.z == 0.0)
        || i32(a0.w) < 0
        || far >= 1.0
    );
    // The low terrain variant blends authored albedo using the triangulated
    // weights, and lights the geometric normal with the same grids as parts.
    if (cheap) {
        var yc = vec3<f32>(0.0);
        if (single_sample) {
            yc = terrain_sample_cheap(in.uv01.xy, d0x, d0y, d0_fp2, in_palette.x);
        } else {
            if (in_bary.x > 0.0) {
                yc += terrain_sample_cheap(in.uv01.xy, d0x, d0y, d0_fp2, in_palette.x) * in_bary.x;
            }
            if (in_bary.y > 0.0) {
                let d1_fp2 = max(dot(d1x, d1x), dot(d1y, d1y));
                yc += terrain_sample_cheap(in.uv01.zw, d1x, d1y, d1_fp2, in_palette.y) * in_bary.y;
            }
            if (in_bary.z > 0.0) {
                let d2_fp2 = max(dot(d2x, d2x), dot(d2y, d2y));
                yc += terrain_sample_cheap(in_uv2, d2x, d2y, d2_fp2, in_palette.z) * in_bary.z;
            }
        }
        let albedo = vec3<f32>(yc.x - yc.z + yc.y, yc.x + yc.z, yc.x - yc.z - yc.y);
        let grid = light_grid_channels(in_world, n0);
        let direct = max(dot(n0, normalize(g.sun_dir.xyz)), 0.0);
        var shadow = grid.y;
        if (g.bloom.z > 0.5 && direct > 0.0) {
            let visibility = sun_shadow_map(in_world);
            shadow = select(shadow, visibility, visibility >= 0.0);
        }
        let sun = g.sun_color.rgb * g.sun_dir.w * direct * shadow;
        let light = low_sky(in_world, n0, grid.x)
            + grid_lamps(in_world, n0) + sun * sun_cover();
        var c = albedo * albedo * light;
        if (g.fog.z > 0.5) {
            c = apply_fog(c, fog_rgb_at(in_world), fog_amount(length(in_world - g.cam_pos.xyz)));
        }
        c = hazed(c, in_world);
        return vec4<f32>(c, 1.0);
    }
    // Stage 1 (FS HQ): tap only mat_albedo to get heights, compute height-blend
    // weights, then Stage 2 fetches mat_surface / mat_emission and runs ycocg
    // only for corners with w[k] > 0.
    let b0 = tp.p[in_palette.x * 4u + 1u];
    let tap0 = terrain_tap_albedo(in.uv01.xy, d0x, d0y, d0_fp2, in_palette.x);
    var w = in_bary;
    var yc = vec3<f32>(0.0);
    var nxy = vec2<f32>(0.0);
    var rough_tex = 0.0;
    var glow_tex = 0.0;
    var glow_k = b0.w;
    var metal = 0.0;
    var edge = f32(in_axis.x > 7u);
    if (single_sample) {
        let s0 = terrain_finish_sample(tap0, in.uv01.xy, in_palette.x, glow_k != 0.0);
        yc = s0.ycocg;
        nxy = s0.nxy;
        rough_tex = s0.rough;
        glow_tex = s0.glow;
        metal = s0.metal;
    } else {
        let b1 = tp.p[in_palette.y * 4u + 1u];
        let b2 = tp.p[in_palette.z * 4u + 1u];
        let d1_fp2 = max(dot(d1x, d1x), dot(d1y, d1y));
        let d2_fp2 = max(dot(d2x, d2x), dot(d2y, d2y));
        let tap1 = terrain_tap_albedo(in.uv01.zw, d1x, d1y, d1_fp2, in_palette.y);
        let tap2 = terrain_tap_albedo(in_uv2, d2x, d2y, d2_fp2, in_palette.z);
        // Height blend (FS HQ): each corner's height remapped and weighted by its
        // barycentric; the highest wins over a softness of bary · sharpness; back
        // to plain barycentrics as the texture gets small on screen.
        let h = in_bary * vec3<f32>(
            clamp(tap0.t.a * b0.x + b0.y, 0.0, 1.0),
            clamp(tap1.t.a * b1.x + b1.y, 0.0, 1.0),
            clamp(tap2.t.a * b2.x + b2.y, 0.0, 1.0),
        );
        let soft = max(dot(in_bary, vec3<f32>(b0.z, b1.z, b2.z)), 1e-4);
        w = clamp((h - vec3<f32>(max(h.y, h.z), max(h.x, h.z), max(h.x, h.y)) + 0.5 * soft) / soft,
            vec3<f32>(0.0), vec3<f32>(1.0));
        w = w / max(w.x + w.y + w.z, 1e-4);
        w = mix(w, in_bary, far);
        glow_k = dot(in_bary, vec3<f32>(b0.w, b1.w, b2.w));
        let need_glow = glow_k != 0.0;
        if (w.x > 0.0) {
            let s0 = terrain_finish_sample(tap0, in.uv01.xy, in_palette.x, need_glow);
            yc += s0.ycocg * w.x;
            nxy += s0.nxy * w.x;
            rough_tex += s0.rough * w.x;
            glow_tex += s0.glow * w.x;
            metal += s0.metal * w.x;
        }
        if (w.y > 0.0) {
            let s1 = terrain_finish_sample(tap1, in.uv01.zw, in_palette.y, need_glow);
            yc += s1.ycocg * w.y;
            nxy += s1.nxy * w.y;
            rough_tex += s1.rough * w.y;
            glow_tex += s1.glow * w.y;
            metal += s1.metal * w.y;
        }
        if (w.z > 0.0) {
            let s2 = terrain_finish_sample(tap2, in_uv2, in_palette.z, need_glow);
            yc += s2.ycocg * w.z;
            nxy += s2.nxy * w.z;
            rough_tex += s2.rough * w.z;
            glow_tex += s2.glow * w.z;
            metal += s2.metal * w.z;
        }
        edge = dot(vec3<f32>(vec3<u32>(in_axis.x, in_axis.y, in_axis.z) > vec3<u32>(7u)), w);
    }
    // Albedo: the corners' YCoCg texels blended, then R = Y − Cg + Co,
    // G = Y + Cg, B = Y − Cg − Co, unclamped (squared below).
    var albedo = vec3<f32>(yc.x - yc.z + yc.y, yc.x + yc.z, yc.x - yc.z - yc.y);
    // Normal (FS HQ): the corners' normal texels blended, the bump
    // strengthened by 1/|w| (blending flattens it), in Studio's fixed frame:
    // tangent (N.z, 0, −N.x) and bitangent (0, 1, 0) for corners on axes
    // 0–7 (the XZ plane), (−N.y, N.x, 0) and (0, −N.z, N.y) for axes 8–17
    // (up and down), blended by the weights.
    let nt = nxy * 2.0 - vec2<f32>(1.0);
    let nz = sqrt(clamp(1.0 - dot(nt, nt), 0.0, 1.0));
    let w_gain = select(inverseSqrt(max(dot(w, w), 1e-4)), 1.0, single_sample);
    let nb = normalize((vec3<f32>(nt, nz) - vec3<f32>(0.0, 0.0, 1.0)) * w_gain + vec3<f32>(0.0, 0.0, 1.0));
    let tan = mix(vec3<f32>(n0.z, 0.0, -n0.x), vec3<f32>(-n0.y, n0.x, 0.0), edge);
    let bit = mix(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, -n0.z, n0.y), edge);
    let n = normalize(tan * nb.x + bit * nb.y + n0 * nb.z);
    let rough = 0.089 + 0.911 * rough_tex;
    // Emission (FS HQ: Σ bary × the material's emissive strength (tint
    // white), × the blended mask).
    let glow = vec3<f32>(glow_k * glow_tex);
    let base = albedo * albedo;

    let l = normalize(g.sun_dir.xyz);
    let ndl = max(dot(n, l), 0.0);
    // The light grid's skylight (.x) and coarse sun (.y) in a single 3D lookup.
    // Bound terrain FS event271 _1136: world - Lamp0Dir * bits981668463
    // before both cascade selection and matrix lookup.
    let lg = light_grid_channels(in_world, n0);
    let sv = lg.x;
    let cover = sun_cover();
    var shadow = 1.0;
    if (ndl > 0.0) {
        shadow = sun_visibility_with_voxel(in_world,
            in_world + g.sun_dir.xyz * bitcast<f32>(981668463u), lg.y) * cover;
    }
    // FS HQ blends dielectric F0 with the squared albedo by metalness.
    // Apply the environment BRDF (PrecomputedBRDF at roughness,
    // N·V), the sun's Schlick Fresnel at L·H; both take their share from the
    // diffuse light, scaled by EnvironmentSpecularScale (fading with distance).
    let to_cam = g.cam_pos.xyz - in_world;
    let cam_d = length(to_cam);
    let v = to_cam / max(cam_d, 1e-6);
    let nv = max(dot(n, v), 1e-4);
    let fade = clamp(1.0 - cam_d * ENV_SPEC_FADE, 0.0, 1.0);
    let sS = select(0.0, g.sky_grad[1].w * fade, g.env_spec.z > 0.5);
    let f0 = mix(vec3<f32>(0.04), base, metal);
    var fe = vec3<f32>(0.0);
    if (sS > 0.0) {
        let ab = brdf_ab(rough, nv);
        fe = (f0 * ab.x + ab.y) / max(ab.x + ab.y, 1e-4);
    }
    let hv = normalize(v + l);
    let vh = dot(l, hv);
    let f1 = 1.0 - clamp(vh, 0.0, 1.0);
    let f2 = f1 * f1;
    let e5 = f2 * f2 * f1;
    let fr = e5 + f0 * (1.0 - e5);
    let terrain_b = bounced(in_world, n0, n);
    let sky_diffuse = (1.0 - fe * sS) * (env_cube(n, sv) * (1.0 - terrain_b.w) + terrain_b.rgb);
    var terrain_local = local_pbr(in_world, select(n, n0, g.sun_color.w > 0.5), v, rough, f0, 1.0 - metal, sS);
    let left = touched(in_world, n0, (g.sun_color.r + g.sun_color.g + g.sun_color.b) * g.sun_dir.w * ndl * shadow, terrain_local);
    shadow *= left.x;
    terrain_local.diffuse -= terrain_local.first * (1.0 - left.y);
    terrain_local.specular -= terrain_local.first_specular * (1.0 - left.y);
    let sun_diffuse = (1.0 - fr * sS) * g.sun_color.rgb * g.sun_dir.w * ndl * shadow;
    var light = (sky_diffuse + sun_diffuse) * (1.0 - metal)
        + g.ambient.rgb + g.outdoor.rgb * sv * sky_gain() * (1.0 - terrain_b.w) + glow;
    // The Voxel terrain path lights back faces with Lamp1; EVSM ShadowMap and
    // Realistic terrain passes only read Lamp0.
    if (g.sun_color.w > 0.5 && g.env_spec.z <= 0.5) {
        light += g.lamp1.rgb * max(-dot(n, l), 0.0);
    }
    light += terrain_local.diffuse;
    var c = base * light;
    // Sun highlight: GGX (a = roughness⁴), and the prefiltered environment
    // along the reflection at mip roughness × 5.
    let r2 = rough * rough;
    let a2 = r2 * r2;
    let nh = max(dot(n, hv), 0.001);
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let spec = fr * (a2 + a2 * a2) / (dd * dd * (vh * 3.0 + 0.5) * (nh * 0.75 + 0.25));
    let spec_cover = cover * select(cover, 1.0, g.sun_color.w > 0.5);
    let terrain_sun_spec = g.sun_color.rgb * g.sun_dir.w * spec * ndl * shadow * fade * spec_cover;
    let terrain_local_spec = terrain_local.specular * fade;
    var terrain_env_spec = vec3<f32>(0.0);
    if (sS > 0.0) {
        terrain_env_spec = env_reflect(reflect(-v, n), rough, sv, false) * fe * sS;
    }
    c += terrain_sun_spec;
    c += terrain_local_spec;
    c += terrain_env_spec;
    var pp_t_fog = 0.0;
    if (g.fog.z > 0.5) {
        pp_t_fog = fog_amount(cam_d);
        c = apply_fog(c, fog_rgb_at(in_world), pp_t_fog);
    }
    c = hazed(c, in_world);
//#if PIXEL_PROBE
    let pp_t_flags = 1u | 64u | select(0u, 128u, pp_t_fog > 0.001) | select(0u, 256u, g.bloom.z > 0.5);
    pixel_probe_push(in.clip, 4.0, pp_t_flags, 1.0, base, rough, n, (f0.r + f0.g + f0.b) / 3.0, g.ambient.rgb, sv, g.outdoor.rgb * sv * sky_gain(), lg.y, sky_diffuse * (1.0 - metal), shadow, terrain_env_spec, pp_t_fog, sun_diffuse * (1.0 - metal), terrain_sun_spec, terrain_local.diffuse, terrain_local_spec, c);
//#endif
    if (g.sky_rot.z > 3.5) {
        // RENGE_SHADE_DEBUG=skylight: the sky a point sees.
        c = vec3<f32>(sv);
    }
    return vec4<f32>(c, 1.0);
}

@fragment
fn fs_terrain(in: TerrainOut) -> @location(0) vec4<f32> {
    return terrain_shade(in);
}

@fragment
fn fs_terrain_enc(in: TerrainOut) -> @location(0) vec4<f32> {
    if (TERRAIN_CAPTURE_ID) {
        return vec4<f32>(1.0, 0.0, 0.0, 1.0);
    }
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return vec4<f32>(scene_enc(terrain_shade(in).rgb), 1.0);
}

