// Parts at the Low shading detail.

/// Studio's 4×4-stud checkerboard placeholder for empty/unloaded MeshParts.
fn placeholder_checker(base: vec3<f32>, objn: vec3<f32>, c: vec3<f32>, size_y: f32, oblique: u32, oblique_uv: vec2<f32>) -> vec3<f32> {
    let cell = floor(face_studs(objn, c, size_y, oblique, oblique_uv) * 0.25);
    let odd = abs(fract(cell.x * 0.5) - fract(cell.y * 0.5)) > 0.25;
    return base * select(0.55, 0.95, odd);
}

/// The share of diffuse light a metal shows on Low and Medium. High gives
/// metal no diffuse light, only highlights and reflections, which those
/// leave out: this stands in for them, so metal is as bright as on High.
const METAL_LOW_SHARE: f32 = 0.35; // mech::METAL_LOW_SHARE
fn metal_share(metal: f32) -> f32 {
    return mix(1.0, METAL_LOW_SHARE, metal);
}

/// How metallic a material is on the whole: the last mip of its map.
fn layer_metal(layer: i32) -> f32 {
    if (layer < 0) { return 0.0; }
    return textureSampleLevel(mat_surface, low_material_sampler, vec2<f32>(0.5), layer, 16.0).a;
}

/// The sky's light on the low shading tiers, `sky` of it open.
fn low_sky(world: vec3<f32>, n: vec3<f32>, sky: f32) -> vec3<f32> {
    let b = bounced(world, n, n);
    return mix(g.low_ambient.rgb + g.low_outdoor.rgb * sky * sky_gain(), g.ambient.rgb, b.w) + b.rgb;
}

/// Performance > Shading detail "Low": the sun (one shadow-map tap), its
/// ambient, the lamps (grid_lamps) and the fog. No material maps, sky
/// reflection or specular. Called from part_shade after the box faces' surfaces.
fn part_shade_low(in: PartOut, base: vec3<f32>, alpha: f32, kind: f32, metal: f32) -> vec4<f32> {
    let pd = unpack_part(in);
    let in_world = pd.world;
    let in_normal = pd.normal;
    var c: vec3<f32>;
    if (kind > 0.5 && kind < 1.5) {
        // Neon: its own colour, unlit (cheap and the same as the full path).
        c = base * base * NEON_GLOW;
    } else {
        let n = normalize(in_normal);
        let l = normalize(g.sun_dir.xyz);
        let ndl = max(dot(n, l), 0.0);
        let grid = light_grid_channels(in_world, n);
        let share = metal_share(metal);
        var light = low_sky(in_world, n, grid.x) + grid_lamps(in_world, n) * share;
        let coarse_shadow = grid.y;
        if (ndl > 0.0) {
            var shadow = coarse_shadow;
            if (g.bloom.z > 0.5) {
                let m = sun_shadow_map(in_world);
                if (m >= 0.0) { shadow = m; }
            }
            light += g.sun_color.rgb * g.sun_dir.w * ndl * shadow * sun_cover() * share;
        }
        c = base * light;
    }
    let see_through_neon = kind > 0.5 && kind < 1.5 && alpha < 0.999;
    var visibility = 1.0;
    if (g.fog.z > 0.5) {
        let f = fog_amount(length(in_world - g.cam_pos.xyz));
        visibility = 1.0 - f;
        c = apply_fog(c, fog_rgb_at(in_world), f);
    }
    c = hazed(c, in_world);
    if (see_through_neon) {
        // neon shader transparent variant (#460): _1033 = vis * alpha.
        let a = visibility * alpha;
        if (ENC_OUT) { return see_out(c, a, a); }
        return neon_over_scene(c, a, in.clip.xy);
    }
    return see_out(c, alpha, alpha);
}

// The low Studio material programs share the compact 8-varying PartOut layout.
@vertex
fn vs_part_opaque_low(v: PartIn) -> PartOut {
    return part_out(v);
}

/// The lowest solid-part pipelines' lamp cosine (x) and Blinn lobe (y).
/// Studio's low material VS puts the lobe in VARYING5.w; here both are
/// worked out per fragment (the packed PartOut has no varying to spare).
/// The flat-material gloss is computed once with the ambient constants.
fn low_lobe(world: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let nl = dot(n, g.sun_dir.xyz);
    let gloss = g.low_ambient.w;
    let h = normalize(g.sun_dir.xyz + normalize(g.cam_pos.xyz - world));
    return vec2<f32>(nl, max(nl, 0.0) * (gloss * 0.055556) * exp2(gloss * 0.50359976 * (dot(n, h) - 1.0)));
}

/// The lowest solid-part pipelines' light on a surface: what multiplies its
/// colour, and the sun's highlight added to it. `nl` is the lamp cosine,
/// `lobe` the Blinn lobe (low_lobe).
struct LowLight {
    light: vec3<f32>,
    highlight: vec3<f32>,
}

fn low_light(world: vec3<f32>, n: vec3<f32>, nl: f32, lobe: f32, share: f32, use_shadow_map: bool) -> LowLight {
    let grid = light_grid_channels(world, n);
    let ndl = max(nl, 0.0);
    let back_light = max(-nl, 0.0);
    var shadow = grid.y;
    if (use_shadow_map && (ndl > 0.0 || back_light > 0.0) && g.bloom.z > 0.5) {
        let mapped = sun_shadow_map(world);
        shadow = select(shadow, mapped, mapped >= 0.0);
    }
    let lamp = g.sun_color.rgb * g.sun_dir.w;
    let direct = lamp * ndl + select(vec3<f32>(0.0), g.lamp1.rgb * back_light, !use_shadow_map);
    var out: LowLight;
    out.light = low_sky(world, n, grid.x)
        + (grid_lamps(world, n) + direct * shadow * sun_cover()) * share;
    out.highlight = lamp * (0.1 * lobe * shadow * sun_cover());
    return out;
}

// The lowest solid-part pipeline has no transparent branches, normal maps
// or per-pixel light lists. Opaque fragments can keep early depth testing.
fn shade_opaque_low(in: PartOut, use_shadow_map: bool) -> vec4<f32> {
    if (g.perf.y > 0.5) { return vec4<f32>(scene_enc(vec3<f32>(0.02, 0.03, 0.02)), 1.0); }
    let pd = unpack_part(in);
    let in_world = pd.world;
    let in_normal = pd.normal;
    let in_uv = pd.uv;
    let in_corner = pd.corner;
    let in_emissive_albedo = pd.emissive_albedo;
    let code = u32(pd.extra.x + 0.5);
    let kind = f32(code & 7u);
    let layer = i32(code >> 4u) - 1;
    let mode = u32(pd.extra.w + 0.5);
    let mapped = (code & 8u) != 0u;
    let projected = face_studs(pd.objn, in_corner, pd.size_y, pd.oblique, pd.oblique_uv) * pd.mscale.xy + pd.mscale.zw;
    let mat_uv = select(projected, in_uv, mapped);
    let uv_dx = dpdx(in_uv) * g.fog_color.w;
    let uv_dy = dpdy(in_uv) * g.fog_color.w;
    let mat_dx = dpdx(mat_uv) * g.fog_color.w;
    let mat_dy = dpdy(mat_uv) * g.fog_color.w;
    let local_dx = dpdx(in_corner);
    let local_dy = dpdy(in_corner);
    let vertex_tint = sq(pd.vtint.rgb);
    var base = pd.color.rgb * vertex_tint;
    var is_plastic = mode == 0u && (kind == 2.0 || (kind == 0.0 && layer < 0));
    if (mode != 0u) {
        let sample = textureSampleGrad(tex, tex_sampler, in_uv, uv_dx, uv_dy);
        let raw = select(1.055 * pow(sample.rgb, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055),
            12.92 * sample.rgb, sample.rgb <= vec3<f32>(0.0031308));
        let squared = raw * raw;
        if (mode == 1u && pd.tint.w > 0.5) {
            let under = sqrt(max(pd.color.rgb, vec3<f32>(0.0))) * pd.vtint.rgb;
            base = sq(mix(under, raw * pd.tint.rgb * sqrt(max(in_emissive_albedo, 0.0)), sample.a));
        } else if (mode == 1u) {
            base = mix(base, squared * in_emissive_albedo * vertex_tint, sample.a);
        } else if (mode == 5u) {
            base *= squared;
        } else if (mode == 6u) {
            base = sq(raw * mix(vec3<f32>(1.0), pd.tint.rgb, sample.a)) * max(in_emissive_albedo, 0.0);
        } else {
            base = squared * in_emissive_albedo * vertex_tint;
        }
    } else if (layer >= 0 && u32(layer) < MAT_PARAM_LAYERS) {
        let kind_params = mat_params[5u * u32(layer) + 1u];
        let shader_type = u32(kind_params.z + 0.5);
        if (shader_type == 0u) {
            is_plastic = kind == 0.0;
        } else {
            let tiling = mat_params[5u * u32(layer)].w;
            let a = textureSampleGrad(mat_albedo, low_material_sampler,
                mat_uv * tiling, layer, mat_dx * tiling, mat_dy * tiling);
            let tint = select(1.0, a.a, kind_params.w > 0.5 && shader_type != 10u && shader_type != 11u);
            base = sq(mix(vec3<f32>(1.0), sqrt(max(base, vec3<f32>(0.0))), vec3<f32>(tint)) * a.rgb);
        }
    }
    let packed = u32(pd.extra.y + 0.5);
    let faces = (packed >> 1u) & 0x3FFFFu;
    var surface_applied = false;
    if (faces != 0u) {
        let ss = surface_sample(faces, pd.objn, in_corner, local_dx, local_dy);
        if (ss.has_surface) {
            surface_applied = true;
            base *= ss.legacy_albedo;
        }
    }
    // Plastic/SmoothPlastic always modulate albedo by the surface diffuse atlas
    // (sampled at the smooth-face wrap coordinate (0, 0.75) when no stud band is active).
    if (is_plastic && !surface_applied) {
        let t = textureSampleLevel(studs_tex, studs_sampler, vec2<f32>(0.0, 0.75), 0.0);
        base *= sq(vec3<f32>(t.a * 2.0));
    }
    if ((packed & 1u) != 0u) {
        base = placeholder_checker(base, pd.objn, in_corner, pd.size_y, pd.oblique, pd.oblique_uv);
    }
    let n = normalize(in_normal);
    let lobe = low_lobe(in_world, n);
    let ll = low_light(in_world, n, lobe.x, lobe.y, metal_share(select(0.0, layer_metal(layer), mode == 0u)), use_shadow_map);
    var color = select(base * ll.light + ll.highlight, base * base * NEON_GLOW, kind > 0.5 && kind < 1.5);
    var pp_fog = 0.0;
    if (g.fog.z > 0.5) {
        pp_fog = fog_amount(length(in_world - g.cam_pos.xyz));
        color = apply_fog(color, fog_rgb_at(in_world), pp_fog);
    }
    color = hazed(color, in_world);
//#if PIXEL_PROBE
    let pp_flags = 2u | select(0u, 32u, kind > 0.5 && kind < 1.5) | select(0u, 64u, mode != 0u) | select(0u, 128u, pp_fog > 0.001) | select(0u, 256u, use_shadow_map);
    pixel_probe_push(in.clip, 2.0, pp_flags, 1.0, base, 0.5, n, 0.04, g.low_ambient.rgb, lobe.x, g.low_outdoor.rgb * lobe.x, lobe.y, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), pp_fog, ll.light, ll.highlight, vec3<f32>(0.0), vec3<f32>(0.0), color);
//#endif
    return vec4<f32>(scene_enc(color), 1.0);
}

@fragment
fn fs_part_opaque_low(in: PartOut) -> @location(0) vec4<f32> {
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return shade_opaque_low(in, false);
}

@fragment
fn fs_part_opaque_shadowed(in: PartOut) -> @location(0) vec4<f32> {
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return shade_opaque_low(in, true);
}

// A Decal / Texture on a part the lowest solid-part pipelines draw: lit by
// exactly the light of the face under it (low_light, the same lamp terms),
// so it shows the face's shadow and nothing else. Studio's decal material
// is a technique of the host's own shader group
// (MaterialGenerator::createDecalMaterial → setupTechniquesWithShaderGroup,
// with the shadow-map and SSAO stages bound).
@vertex
fn vs_decal_low(v: PartIn) -> PartOut {
    return part_out(v);
}

fn shade_decal_low(in: PartOut, use_shadow_map: bool) -> vec4<f32> {
    if (g.perf.y > 0.5) { return see_out(vec3<f32>(0.02, 0.03, 0.02), 1.0, 1.0); }
    let pd = unpack_part(in);
    // (as part_shade: an untiled Decal clamps at the image's edges)
    let edge_px = 0.5 / vec2<f32>(textureDimensions(tex));
    let suv = select(pd.uv, clamp(pd.uv, edge_px, vec2<f32>(1.0) - edge_px), pd.decal_clamp);
    let t_s = textureSampleGrad(tex, tex_sampler, suv, dpdx(suv) * g.fog_color.w, dpdy(suv) * g.fog_color.w);
    let t_raw = select(1.055 * pow(max(t_s.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055), 12.92 * t_s.rgb, t_s.rgb <= vec3<f32>(0.0031308));
    let base = t_raw * t_raw * pd.color.rgb * sq(pd.vtint.rgb);
    let alpha = pd.color.a * t_s.a;
    let n = normalize(pd.normal);
    let lobe = low_lobe(pd.world, n);
    let ll = low_light(pd.world, n, lobe.x, lobe.y, 1.0, use_shadow_map);
    var color = base * ll.light + ll.highlight;
    var pp_fog = 0.0;
    if (g.fog.z > 0.5) {
        pp_fog = fog_amount(length(pd.world - g.cam_pos.xyz));
        color = apply_fog(color, fog_rgb_at(pd.world), pp_fog);
    }
    color = hazed(color, pd.world);
//#if PIXEL_PROBE
    let pp_flags = 2u | 64u | select(0u, 128u, pp_fog > 0.001) | select(0u, 256u, use_shadow_map) | select(0u, 512u, alpha < 0.999);
    pixel_probe_push(in.clip, 3.0, pp_flags, alpha, base, 0.5, n, 0.04, g.low_ambient.rgb, lobe.x, g.low_outdoor.rgb * lobe.x, lobe.y, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), pp_fog, ll.light, ll.highlight, vec3<f32>(0.0), vec3<f32>(0.0), color);
//#endif
    return see_out(color, alpha, alpha);
}

@fragment
fn fs_decal_low(in: PartOut) -> @location(0) vec4<f32> {
    return shade_decal_low(in, false);
}

@fragment
fn fs_decal_low_shadowed(in: PartOut) -> @location(0) vec4<f32> {
    return shade_decal_low(in, true);
}

@fragment
fn fs_decal_low_enc(in: PartOut) -> @location(0) vec4<f32> {
    ENC_OUT = true;
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return shade_decal_low(in, false);
}

@fragment
fn fs_decal_low_shadowed_enc(in: PartOut) -> @location(0) vec4<f32> {
    ENC_OUT = true;
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return shade_decal_low(in, true);
}

