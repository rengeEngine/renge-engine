// Terrain water.

// Terrain water after Studio's SmoothWater FS / VS (the HQ variant with
// GBufferColor / GBufferDepth; water.rs): the opaque
// scene shows through, bent by the ripples and fading to the lit
// WaterColor with depth; the sky reflects by the same Fresnel term as the
// LQ shader; GGX sun glint (F0 0.02) off the animated normal maps.

struct WaterParams {
    wave: vec4<f32>,       // x wave number, y phase, z amplitude, w frame blend
    frames: vec4<f32>,     // x frame a, y frame b, z depth scale, w depth offset
    view: vec4<f32>,       // xy target size, z wave fade, w near plane
    color_refl: vec4<f32>, // rgb linear WaterColor, a max(WaterReflectance, 0.0)
};

@group(2) @binding(0) var<uniform> wp: WaterParams;
@group(2) @binding(1) var water_normals: texture_2d_array<f32>;
@group(2) @binding(2) var water_sampler: sampler;
@group(2) @binding(3) var scene_color: texture_2d<f32>;
@group(2) @binding(4) var scene_depth: texture_depth_multisampled_2d;

// SmoothWaterVSUnified uses the same projection axes as SmoothCluster.
// Apply each corner's offset before interpolation, without packing large
// integers into the interpolated barycentric coordinates.
fn water_projection(p: vec3<f32>, packed: f32) -> vec3<f32> {
    let axis = min(u32(packed) & 31u, 17u);
    let r = floor(packed / 32.0);
    let uv = vec2<f32>(dot(p, TERRAIN_U[axis]), dot(p, TERRAIN_V[axis])) * 0.05
        + vec2<f32>(r, floor(r * 2.6651442)) * 0.1;
    return vec3<f32>(uv, select(0.0, 1.0, axis >= 8u));
}

fn water_projection_u(p: vec3<f32>, axis_in: u32, rnd_in: u32) -> vec3<f32> {
    let axis = min(axis_in, 17u);
    let r = f32(rnd_in);
    let uv = vec2<f32>(dot(p, TERRAIN_U[axis]), dot(p, TERRAIN_V[axis])) * 0.05
        + vec2<f32>(r, floor(r * 2.6651442)) * 0.1;
    return vec3<f32>(uv, select(0.0, 1.0, axis >= 8u));
}

struct TerrainWaterIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>, // snorm16x4
    @location(2) axes: vec4<u32>,   // xyz corner axes, w corner index (0, 1, 2)
    @location(3) rnd: vec4<u32>,    // xyz corner random bytes
};

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) up_dist: vec4<f32>, // xyz unit normal, w > 0.5 for distant/coarse horizontal quads
    @location(2) p2: vec4<f32>,
    @location(3) p3: vec4<f32>,
    @location(4) p4: vec4<f32>,
    @location(5) @interpolate(flat) color_refl: vec4<f32>, // rgb = linear water color, a = WaterReflectance
};

@vertex
fn vs_water(v: PartIn) -> WaterOut {
    let rel = part_rel(v, g.cam_pos.xyz);
    let p = rel + g.cam_pos.xyz;
    let s = max(v.size.xyz, vec3<f32>(1e-4));
    let n = v.r0.xyz * (v.normal.x / s.x) + v.r1.xyz * (v.normal.y / s.y) + v.r2.xyz * (v.normal.z / s.z);
    let clip0_w = g.view_proj[0].w * rel.x + g.view_proj[1].w * rel.y + g.view_proj[2].w * rel.z + g.view_proj[3].w;
    // Two crossing sine waves (SmoothWater VS), fading with view depth.
    let fade = clamp(1.0 - clip0_w * wp.view.z, 0.0, 1.0);
    let k = wp.wave.x;
    let dy = (sin((p.z - p.x) * k - wp.wave.y) + sin((p.z + p.x) * k + wp.wave.y)) * wp.wave.z * fade;
    let rel_w = vec3<f32>(rel.x, rel.y + dy, rel.z);
    let axes = select(vec3<f32>(8.0), v.projection.xyz, v.projection.w > 0.0);
    let world = rel_w + g.cam_pos.xyz;
    let water_color = select(v.color.rgb, sq(v.vcol.rgb), v.vcol.a > 0.5);
    var o: WaterOut;
    o.clip = g.view_proj * vec4<f32>(rel_w, 1.0);
    o.rel = rel_w;
    o.up_dist = vec4<f32>(normalize(n), 0.0);
    o.p2 = vec4<f32>(water_projection(world, axes.x), v.uv.x);
    o.p3 = vec4<f32>(water_projection(world, axes.y), v.uv.y);
    o.p4 = vec4<f32>(water_projection(world, axes.z), 1.0 - v.uv.x - v.uv.y);
    o.color_refl = vec4<f32>(water_color, max(v.emissive.x, 0.0));
    return o;
}

@vertex
fn vs_terrain_water(v: TerrainWaterIn) -> WaterOut {
    let rel = v.pos - g.cam_pos.xyz;
    let p = rel + g.cam_pos.xyz;
    let is_distant = v.rnd.w != 0u;
    var dy = 0.0;
    if (!is_distant) {
        let clip0_w = g.view_proj[0].w * rel.x + g.view_proj[1].w * rel.y + g.view_proj[2].w * rel.z + g.view_proj[3].w;
        let fade = clamp(1.0 - clip0_w * wp.view.z, 0.0, 1.0);
        let k = wp.wave.x;
        dy = (sin((p.z - p.x) * k - wp.wave.y) + sin((p.z + p.x) * k + wp.wave.y)) * wp.wave.z * fade;
    }
    let rel_w = vec3<f32>(rel.x, rel.y + dy, rel.z);
    let world = rel_w + g.cam_pos.xyz;
    let b0 = f32(v.axes.w == 0u);
    let b1 = f32(v.axes.w == 1u);
    let b2 = 1.0 - b0 - b1;
    let is_distant_top = is_distant && v.axes.x >= 8u && v.axes.y >= 8u && v.axes.z >= 8u;
    var o: WaterOut;
    o.clip = g.view_proj * vec4<f32>(rel_w, 1.0);
    o.rel = rel_w;
    o.up_dist = vec4<f32>(normalize(v.normal.xyz), select(0.0, 1.0, is_distant_top));
    if (is_distant_top) {
        // Pass continuous world-space water UV; fs_water evaluates analytical
        // 4-stud triangular-lattice per-cell detiling + per-vertex phase offsets
        // so coarse 128-stud quads match LOD-0 seamlessly with zero 20-stud
        // periodic grid moire and zero coherent whole-ocean swaying.
        let uv_a = vec2<f32>(-world.x, -world.z) * 0.05;
        o.p2 = vec4<f32>(uv_a, 1.0, 1.0);
        o.p3 = vec4<f32>(uv_a, 1.0, 0.0);
        o.p4 = vec4<f32>(uv_a, 1.0, 0.0);
    } else {
        o.p2 = vec4<f32>(water_projection_u(world, v.axes.x, v.rnd.x), b0);
        o.p3 = vec4<f32>(water_projection_u(world, v.axes.y, v.rnd.y), b1);
        o.p4 = vec4<f32>(water_projection_u(world, v.axes.z, v.rnd.z), b2);
    }
    o.color_refl = wp.color_refl;
    return o;
}

// Every water depth test compares clip W. With infinite reverse Z this
// is NEAR / depth, including for off-axis reflection rays. Avoid two
// inverse projections and a forward projection per ray-march step.
fn water_scene_depth(px: vec2<f32>, max_px: vec2<i32>) -> f32 {
    let c = clamp(vec2<i32>(px), vec2<i32>(0), max_px);
    return wp.view.w / max(textureLoad(scene_depth, c, 0), 1e-7);
}

fn water_scene_encoded(px: vec2<f32>, max_px: vec2<i32>) -> vec3<f32> {
    let c = clamp(vec2<i32>(px), vec2<i32>(0), max_px);
    return textureLoad(scene_color, c, 0).rgb;
}

fn water_cell_hash(c: vec2<i32>) -> u32 {
    var h = u32(c.x) * 374761393u + u32(c.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    return h ^ (h >> 16u);
}

fn water_sample_normal(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, fa: i32, fb: i32, frame_t: f32) -> vec4<f32> {
    let ta = textureSampleGrad(water_normals, water_sampler, uv, fa, dx, dy);
    if (frame_t <= 0.0 || fa == fb) {
        return ta;
    }
    let tb = textureSampleGrad(water_normals, water_sampler, uv, fb, dx, dy);
    return mix(ta, tb, frame_t);
}

fn water_cell_sample(
    uv_base: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
    c: vec2<i32>,
    fa: i32,
    fb: i32,
    frame_t: f32,
    n_layers: i32,
) -> vec4<f32> {
    let h = water_cell_hash(c);
    let r = f32(h & 255u);
    let off = vec2<f32>(r, floor(r * 2.6651442)) * 0.1;
    let phase = i32((h >> 8u) % u32(n_layers));
    let fa_c = (fa + phase) % n_layers;
    let fb_c = (fb + phase) % n_layers;
    return water_sample_normal(uv_base + off, dx, dy, fa_c, fb_c, frame_t);
}

// SmoothWaterFSUnified.7: eight bounded screen-space reflection steps.
// Depth and ray travel use clip W (view depth), matching GBufferDepth.
fn water_reflection(rel: vec3<f32>, ray: vec3<f32>, env: vec3<f32>, view_d: f32, max_px: vec2<i32>) -> vec3<f32> {
    if (view_d * 0.008 >= 3.9) { return env; }
    let direction = g.view_proj * vec4<f32>(ray, 0.0);
    // The final blend gives these rays zero screen-space weight. Avoid
    // marching them, but preserve the projection math for all actual hits.
    if (direction.w <= 0.0) { return env; }
    let origin = g.view_proj * vec4<f32>(rel, 1.0);
    if (origin.w * 0.008 >= 3.9) { return env; }
    let bound = origin.w * 0.2;
    let px_scale = vec2<f32>(0.5, -0.5) * wp.view.xy;
    let px_bias = vec2<f32>(0.5) * wp.view.xy;
    var travel = 1.0;
    var prev_c = vec2<i32>(-1, -1);
    var prev_depth = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let probe = origin + direction * travel;
        let px_i = clamp(vec2<i32>(probe.xy * (1.0 / probe.w) * px_scale + px_bias), vec2<i32>(0), max_px);
        if (any(px_i != prev_c)) {
            prev_c = px_i;
            prev_depth = min(wp.view.w / max(textureLoad(scene_depth, px_i, 0), 1e-7), 500.0);
        }
        let step = clamp(prev_depth - probe.w, -bound, bound);
        if (step == 0.0) { break; }
        travel += step;
    }
    let probe = origin + direction * travel;
    // SmoothWaterFSUnified tests the clamped G-buffer coordinate after
    // the half-texel offset. A bottom-edge ray can still reflect the last
    // row of geometry even if its unbounded UV is off screen.
    let projected = probe.xy * (1.0 / probe.w) * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    let half_texel = vec2<f32>(0.5) / wp.view.xy;
    let uv = clamp(projected + half_texel, vec2<f32>(0.0), vec2<f32>(1.0)) - half_texel;
    if (!(abs(uv.x - 0.5) < 0.55 && abs(uv.y - 0.5) < 0.5)) {
        return env;
    }
    let weight = clamp(3.9 - max(origin.w, probe.w) * 0.008, 0.0, 1.0);
    if (weight <= 0.0) {
        return env;
    }
    let final_c = clamp(vec2<i32>(uv * wp.view.xy), vec2<i32>(0), max_px);
    var depth = prev_depth;
    if (any(final_c != prev_c)) {
        depth = min(wp.view.w / max(textureLoad(scene_depth, final_c, 0), 1e-7), 500.0);
    }
    if (abs(depth - probe.w) >= 10.0) {
        return env;
    }
    return mix(env, scene_dec(textureLoad(scene_color, final_c, 0).rgb), weight);
}

@fragment
fn fs_water(in: WaterOut) -> @location(0) vec4<f32> {
    let px = in.clip.xy;
    let max_px = vec2<i32>(wp.view.xy) - vec2<i32>(1);
    let view_d = 1.0 / in.clip.w;
    // Test the opaque scene snapshot before writing the water depth.
    let scene_d0 = water_scene_depth(px, max_px);
    if (scene_d0 < view_d - 0.05) {
        discard;
    }
    let uv0 = in.p2.xy;
    let uv1 = in.p3.xy;
    let uv2 = in.p4.xy;
    let d0x = dpdx(uv0) * g.fog_color.w;
    let d0y = dpdy(uv0) * g.fog_color.w;
    let d1x = dpdx(uv1) * g.fog_color.w;
    let d1y = dpdy(uv1) * g.fog_color.w;
    let d2x = dpdx(uv2) * g.fog_color.w;
    let d2y = dpdy(uv2) * g.fog_color.w;
    let in_world = in.rel + g.cam_pos.xyz;
    let water_d = length(in.rel);
    // Native captured water uses cull-none and shades every interface.
    // Keep exit walls/bottoms; reverse-Z and scene depth resolve coverage.
    let up = in.up_dist.xyz;
    let v = -in.rel / max(water_d, 1e-6);
    let weights = vec3<f32>(in.p2.w, in.p3.w, in.p4.w);
    let s = dot(weights, vec3<f32>(in.p2.z, in.p3.z, in.p4.z));
    let fa = i32(wp.frames.x);
    let fb = i32(wp.frames.y);
    let frame_t = wp.wave.w;
    var xy: vec2<f32>;
    var rough_tex: f32;
    if (in.up_dist.w > 0.5) {
        // Analytical 4-stud triangular-lattice per-cell detiling matching
        // LOD-0's 4-stud voxel grid, with independent per-vertex animation
        // phases so normal_01..25's oscillating spatial mean cancels out
        // globally (eliminating whole-ocean swaying and 20-stud grid moire).
        let p_cell = in_world.xz * 0.25;
        let cell = floor(p_cell);
        let f = p_cell - cell;
        let upper = (f.x + f.y) >= 1.0;
        let ci = vec2<i32>(cell);
        let c0 = ci + select(vec2<i32>(0, 0), vec2<i32>(1, 1), upper);
        let c1 = ci + vec2<i32>(1, 0);
        let c2 = ci + vec2<i32>(0, 1);
        let w0 = select(1.0 - f.x - f.y, f.x + f.y - 1.0, upper);
        let w1 = select(f.x, 1.0 - f.y, upper);
        let w2 = select(f.y, 1.0 - f.x, upper);
        let n_layers = max(i32(textureNumLayers(water_normals)), 1);
        let t = water_cell_sample(uv0, d0x, d0y, c0, fa, fb, frame_t, n_layers) * w0
            + water_cell_sample(uv0, d0x, d0y, c1, fa, fb, frame_t, n_layers) * w1
            + water_cell_sample(uv0, d0x, d0y, c2, fa, fb, frame_t, n_layers) * w2;
        xy = t.wy * 2.0 - vec2<f32>(1.0);
        rough_tex = t.x;
    } else {
        let same01 = all(uv0 == uv1) && all(d0x == d1x) && all(d0y == d1y);
        let same02 = all(uv0 == uv2) && all(d0x == d2x) && all(d0y == d2y);
        var t: vec4<f32>;
        if (same01 && same02) {
            t = water_sample_normal(uv0, d0x, d0y, fa, fb, frame_t);
        } else {
            var w0 = weights.x;
            var w1 = weights.y;
            var w2 = weights.z;
            if (same01) { w0 += w1; w1 = 0.0; }
            if (same02) { w0 += w2; w2 = 0.0; }
            if (!same01 && !same02 && all(uv1 == uv2) && all(d1x == d2x) && all(d1y == d2y)) {
                w1 += w2;
                w2 = 0.0;
            }
            t = vec4<f32>(0.0);
            if (w0 != 0.0) { t += water_sample_normal(uv0, d0x, d0y, fa, fb, frame_t) * w0; }
            if (w1 != 0.0) { t += water_sample_normal(uv1, d1x, d1y, fa, fb, frame_t) * w1; }
            if (w2 != 0.0) { t += water_sample_normal(uv2, d2x, d2y, fa, fb, frame_t) * w2; }
        }
        xy = t.wy * 2.0 - vec2<f32>(1.0);
        rough_tex = t.x;
    }
    let tz = sqrt(clamp(1.0 - dot(xy, xy), 0.0, 1.0));
    let tan_ = mix(vec3<f32>(up.z, 0.0, -up.x), vec3<f32>(-up.y, up.x, 0.0), s);
    let bit = mix(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, -up.z, up.y), s);
    var nm = normalize(tan_ * xy.x + bit * xy.y + up * tz);
    if (dot(nm, nm) < 0.5) { nm = up; }
    // SmoothWaterFSUnified: the reflection blend deliberately stays unnormalized.
    let nr = mix(up, nm, 0.25);
    // The lit water colour (as the LQ shader: no N·L).
    let lg = light_grid_channels(in_world, up);
    let water_sky = lg.x;
    let sc = sun_cover();
    let shadow = sun_visibility_with_voxel(in_world, in_world, lg.y) * sc;
    let water_env_cube = env_cube(nm, water_sky);
    let lit = in.color_refl.rgb * (g.ambient.rgb
        + or_bounced(g.outdoor.rgb * water_sky * sky_gain() + water_env_cube, in_world, up, nm)
        + g.sun_color.rgb * g.sun_dir.w * shadow * WATER_SUN);
    // Refraction: the scene behind, offset by the ripples (0.05 of the
    // view), unless what's there is in front of the water.
    let size = wp.view.xy;
    let px1 = px + nm.xz * 0.05 * size;
    let scene_d1 = min(water_scene_depth(px1, max_px), 500.0);
    let k1 = clamp(scene_d1 - view_d, 0.0, 1.0);
    // Studio's GBufferDepth holds view depth to 500 studs (× 500).
    let depth = mix(min(scene_d0, 500.0), scene_d1, k1) - view_d;
    // How much water colour covers it: by the depth of water looked
    // through, and all of it far away (view depth × 0.004 − 1).
    let cover = clamp(clamp(depth * wp.frames.z + wp.frames.w, 0.0, 1.0)
        + clamp(view_d * 0.004 - 1.0, 0.0, 1.0), 0.0, 1.0);
    // Captured native underwater draw459 (FS_8e27f425): the same depth
    // blend and Fresnel run on both sides. No exit-interface transmission
    // specialization was present in the executed shader.
    var c: vec3<f32>;
    {
        var under = lit;
        if (cover < 1.0) {
            // SmoothWaterFSUnified blends the encoded samples at a bank before
            // squaring the result. A linear blend makes high-contrast edges too bright.
            var refr_enc: vec3<f32>;
            if (k1 >= 1.0) {
                refr_enc = water_scene_encoded(px1, max_px);
            } else if (k1 <= 0.0) {
                refr_enc = water_scene_encoded(px, max_px);
            } else {
                refr_enc = mix(water_scene_encoded(px, max_px), water_scene_encoded(px1, max_px), k1);
            }
            under = mix(unhazed(scene_dec(refr_enc), in_world), lit, cover);
        }
        let fres = clamp((clamp(0.78 - 2.5 * abs(dot(nr, v)), 0.0, 1.0) + 0.3) * in.color_refl.a, 0.0, 1.0);
        // SmoothWaterFSUnified.8 adds 10% of local diffuse radiance on
        // the reflected side and a separate GGX glint from each light.
        let r = 0.089 + 0.911 * rough_tex;
        var local: LocalPbr;
        if (g.params.x > 0.0 || ((g.sun_color.w > 0.5 || !(g.env_spec.z > 0.5)) && g.lightgrid.w > 0.0)) {
            local = local_pbr(in_world, select(nm, up, g.sun_color.w > 0.5), v, r, vec3<f32>(0.02), 1.0, 0.0);
        }
        if (fres > 0.0) {
            let reflected = reflect(-v, nr);
            let tint = mix(g.sky_grad[1].rgb, g.sky_grad[0].rgb, clamp(reflected.y * 1.5882353, 0.0, 1.0));
            let env = sky_color(reflected) * tint * water_sky;
            c = mix(under, water_reflection(in.rel, reflected, env, view_d, max_px) + local.diffuse * 0.1, fres);
        } else {
            c = under;
        }
        // Sun glint uses the same roughness and F0 as the local lights.
        let spec_fade = clamp(1.0 - view_d * wp.view.z, 0.0, 1.0);
        if (spec_fade > 0.0) {
            let l = normalize(g.sun_dir.xyz);
            let ndl_s = clamp(dot(nm, l) * shadow, 0.0, 1.0);
            var sun_spec = vec3<f32>(0.0);
            if (ndl_s > 0.0) {
                let hv = normalize(v + l);
                let r2 = r * r;
                let a2 = r2 * r2;
                let ndh = max(0.001, dot(nm, hv));
                let ldh = dot(l, hv);
                let f1 = 1.0 - ldh;
                let f2 = f1 * f1;
                let f5 = f2 * f2 * f1;
                let fr = f5 + 0.02 * (1.0 - f5);
                let den = (ndh * a2 - ndh) * ndh + 1.0;
                let dterm = (a2 + a2 * a2) / ((den * den) * (ldh * 3.0 + 0.5) * (ndh * 0.75 + 0.25));
                sun_spec = fr * dterm * ndl_s * g.sun_color.rgb * g.sun_dir.w * sc * sc;
            }
            c += (sun_spec + local.specular) * spec_fade;
        }
    }
    var pp_w_fog = 0.0;
    if (g.fog.z > 0.5) {
        pp_w_fog = fog_amount(water_d);
        c = apply_fog(c, fog_rgb_at(in_world), pp_w_fog);
    }
    c = hazed(c, in_world);
//#if PIXEL_PROBE
    let pp_w_flags = 1u | 8u | select(0u, 128u, pp_w_fog > 0.001) | select(0u, 256u, g.bloom.z > 0.5);
    pixel_probe_push(in.clip, 6.0, pp_w_flags, 1.0, in.color_refl.rgb, 0.1, nm, 0.02, g.ambient.rgb, water_sky, g.outdoor.rgb * water_sky * sky_gain(), lg.y, water_env_cube, shadow, vec3<f32>(0.0), pp_w_fog, g.sun_color.rgb * g.sun_dir.w * shadow * WATER_SUN, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), c);
//#endif
    return vec4<f32>(scene_enc(c), 1.0);
}

// Terrain water: the share of the sun its colour takes (all of it, shadowed,
// as Studio's LQ water: CB0[15] × skylight shadow), and
// how opaque its surface is seen from below (Studio draws it as the lit
// colour; estimated from an offline Studio's underwater shot).
const WATER_SUN: f32 = 1.0;
const WATER_BELOW_ALPHA: f32 = 0.9;
// With the camera under water, Studio draws the surface over it (terrain
// Place A) but none of the water's walls to air (Place B F4, round 25): only
// faces whose normal is at least this upright are drawn then (fog.z 2 is
// the underwater fog).
const WATER_INSIDE_MIN_UP: f32 = 0.5;

