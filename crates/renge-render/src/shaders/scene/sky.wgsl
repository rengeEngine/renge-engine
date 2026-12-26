// The sky: sun, moon and stars, and fog over everything.

struct SkyOut {
    @invariant @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    var o: SkyOut;
    o.pos = vec4<f32>(x, y, 0.0, 1.0);
    o.ndc = vec2<f32>(x, y);
    return o;
}

/// The camera is in terrain water (fog.z 2; 3 is Atmosphere).
fn under_water() -> bool {
    return g.fog.z > 1.5 && g.fog.z < 2.5;
}

/// How fogged a point `d` studs away is: Lighting's FogStart / FogEnd fog,
/// or under terrain water (fog.z 2) Studio's exp2 curve, 2^(a − k·d) − 1
/// visible. FogStart / FogEnd use the same form (Windows 0.744 Studio:
/// k = 1 / (FogEnd − FogStart), FogParams = (k·FogEnd, 0, −k, 1)), so
/// 2^((FogEnd − d) / (FogEnd − FogStart)) − 1 is visible: not linear
///.
fn fog_amount(d: f32) -> f32 {
    if (g.fog.z > 2.5) {
        // Atmosphere: e^(−k·d), kept in exp2 form.
        return 1.0 - clamp(exp2(min(g.fog.x - g.fog.y * d, 8.0)), 0.0, 1.0);
    }
    if (g.fog.z > 1.5) {
        return 1.0 - clamp(exp2(min(g.fog.x - g.fog.y * d, 8.0)) - 1.0, 0.0, 1.0);
    }
    return 1.0 - clamp(exp2(min((g.fog.y - d) / max(g.fog.y - g.fog.x, 1e-3), 8.0)) - 1.0, 0.0, 1.0);
}

/// The fog's colour; under water the WaterColor lit by ambient and sun.
fn fog_rgb() -> vec3<f32> {
    if (under_water()) {
        return g.fog_color.rgb * (g.ambient.rgb + g.outdoor.rgb + g.sun_color.rgb * g.sun_dir.w * max(g.sun_dir.y, 0.0));
    }
    return g.fog_color.rgb;
}

/// The fog's colour for a point: with an Atmosphere, the sky behind it
/// (Studio's FS samples its sky cube along the view ray when FogParams.w
/// is 0); otherwise fog_rgb.
fn fog_rgb_at(world: vec3<f32>) -> vec3<f32> {
    if (g.fog.z > 2.5) {
        // Studio's part FS: PrefilteredEnvTexture along the view ray at
        // mip max(Offset, visibility) x 5.
        let rel = world - g.cam_pos.xyz;
        let vis = 1.0 - fog_amount(length(rel));
        return env_sky_lod(normalize(rel), max(g.atmos_sky.w, vis) * ATMOS_FOG_MIP);
    }
    return fog_rgb();
}

/// Blends `c` toward `fog_c` by fog amount `f` using `fog_c + (c - fog_c) * (1 - f)`,
/// identical to `mix(c, fog_c, f)` for standard FogColor in [0, 1] while preserving
/// float32 lerp quantization when HDR FogColor values are used for stylized lighting.
fn apply_fog(c: vec3<f32>, fog_c: vec3<f32>, f: f32) -> vec3<f32> {
    let vis = 1.0 - f;
    let diff = c - fog_c;
    return fog_c + diff * vis;
}

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
}

/// Sun celestial body (Studio's AdvSunVS / AdvSunFS): tangent-plane billboard
/// at the astronomical sun direction with angular diameter Sky.SunAngularSize,
/// modulated by Sky.SunTextureId (or a matched procedural disc fallback),
/// attenuated by Atmosphere zenith transmittance exp2(fogOffset.x), and
/// additively blended in Studio's sqrt-encoded HDR scene space so the bright
/// white core clips cleanly into Bloom.
fn add_sun_disc(c: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if (g.sun_disc.w <= 0.0) {
        return c;
    }
    let s = g.sun_disc.xyz;
    let cos_a = dot(dir, s);
    if (cos_a <= 0.0) {
        return c;
    }
    let u_raw = vec3<f32>(0.0, 1.0, 0.0) - s * s.y;
    let sun_up = select(
        normalize(vec3<f32>(0.0, 0.0, 1.0) - s * s.z),
        normalize(u_raw),
        length(u_raw) > 0.001,
    );
    let sun_right = cross(s, sun_up);
    let p = dir / cos_a - s;
    let q = vec2<f32>(dot(p, sun_right), dot(p, sun_up)) / g.sun_disc.w;
    if (abs(q.x) > 1.0 || abs(q.y) > 1.0) {
        return c;
    }

    var tex_rgb = vec3<f32>(1.0);
    var tex_a = 0.0;
    if (g.sun_disc_color.w > 0.5) {
        let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
        let t = textureSampleLevel(tex, tex_sampler, uv, 0.0);
        tex_rgb = t.rgb;
        tex_a = t.a;
    } else {
        // Offline procedural fallback matching Classic's default sun texture (6196665106).
        let r = length(q);
        tex_a = pow(max(1.0 - smoothstep(0.45, 1.0, r), 0.0), 0.95);
    }

    if (tex_a <= 0.0) {
        return c;
    }

    // AdvSunFS / SkyFS: (tex.rgb * color)^2 * exp2(fogOffset.x), then additive
    // blend in Studio's sqrt(clamp(L * 0.25 * exposure, 0, 1)) scene encoding.
    // With Atmosphere (AdvSky), Studio draws the sun quad 3 consecutive times
    // with (ONE, ONE) additive blending; legacy Sky (no Atmosphere) draws 1x.
    let atmos_on = g.atmos.w > 0.5;
    let atmos_atten = select(1.0, exp2(g.atmos_sky.x), atmos_on);
    let draws = select(1.0, 3.0, atmos_on);
    let sun_lin = (tex_rgb * tex_rgb) * g.sun_disc_color.rgb * atmos_atten;
    let k = 0.25 * max(g.params.y, 1e-4);
    let e_sky = sqrt(clamp(max(c, vec3<f32>(0.0)) * k, vec3<f32>(0.0), vec3<f32>(1.0)));
    let e_sun = sqrt(clamp(max(sun_lin, vec3<f32>(0.0)) * k, vec3<f32>(0.0), vec3<f32>(1.0))) * tex_a;
    let e_out = min(e_sky + e_sun * draws, vec3<f32>(1.0));
    return e_out * e_out / k;
}

/// Moon celestial body: tangent-plane billboard at GetMoonDirection with
/// angular diameter Sky.MoonAngularSize, modulated by Sky.MoonTextureId (bound
/// at emissive_tex) or a procedural lunar disc fallback, attenuated by
/// Atmosphere zenith transmittance exp2(fogOffset.x) and additively blended in
/// Studio's sqrt-encoded HDR scene space.
fn add_moon_disc(c: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if (g.moon_disc.w <= 0.0) {
        return c;
    }
    let m = g.moon_disc.xyz;
    let cos_a = dot(dir, m);
    if (cos_a <= 0.0) {
        return c;
    }
    let u_raw = vec3<f32>(0.0, 1.0, 0.0) - m * m.y;
    let moon_up = select(
        normalize(vec3<f32>(0.0, 0.0, 1.0) - m * m.z),
        normalize(u_raw),
        length(u_raw) > 0.001,
    );
    let moon_right = cross(m, moon_up);
    let p = dir / cos_a - m;
    let q = vec2<f32>(dot(p, moon_right), dot(p, moon_up)) / g.moon_disc.w;
    if (abs(q.x) > 1.0 || abs(q.y) > 1.0) {
        return c;
    }

    var tex_rgb = vec3<f32>(1.0);
    var tex_a = 0.0;
    if (g.moon_disc_color.w > 0.5) {
        let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
        let t = textureSampleLevel(emissive_tex, tex_sampler, uv, 0.0);
        tex_rgb = t.rgb;
        tex_a = t.a;
    } else {
        // Offline procedural fallback matching Classic's default moon texture.
        let r = length(q);
        let edge = 1.0 - smoothstep(0.76, 0.92, r);
        let halo = 0.14 * pow(max(1.0 - smoothstep(0.72, 1.0, r), 0.0), 1.8);
        let maria = 0.5 + 0.5 * sin(q.x * 5.2 + 0.8) * cos(q.y * 4.7 - 0.5)
            * sin((q.x - q.y) * 3.1 + 1.2);
        tex_rgb = vec3<f32>(0.93, 0.95, 1.0) * (0.84 + 0.16 * maria);
        tex_a = clamp(edge + halo, 0.0, 1.0);
    }

    if (tex_a <= 0.0) {
        return c;
    }

    let atmos_atten = select(1.0, exp2(g.atmos_sky.x), g.atmos.w > 0.5);
    let moon_lin = (tex_rgb * tex_rgb) * g.moon_disc_color.rgb * atmos_atten;
    let k = 0.25 * max(g.params.y, 1e-4);
    let e_sky = sqrt(clamp(max(c, vec3<f32>(0.0)) * k, vec3<f32>(0.0), vec3<f32>(1.0)));
    let e_moon = sqrt(clamp(max(moon_lin, vec3<f32>(0.0)) * k, vec3<f32>(0.0), vec3<f32>(1.0))) * tex_a;
    let e_out = min(e_sky + e_moon, vec3<f32>(1.0));
    return e_out * e_out / k;
}

/// Night starfield (Sky.StarCount in g.sky_rot.x): jittered cube-face grid
/// weighted by exact cube-to-sphere solid angle so density is uniform across
/// the sky, with resolution-independent ~1 px anti-aliased points and natural
/// stellar brightness/color variation, attenuated by horizon haze.
fn night_stars(dir: vec3<f32>, px_ang: f32) -> vec3<f32> {
    if (g.sky_rot.x <= 0.5 || dir.y <= 0.0 || g.fog.w >= 0.999) {
        return vec3<f32>(0.0);
    }
    let a = abs(dir);
    var face = 0.0;
    var uv = vec2<f32>(0.0);
    if (a.x >= a.y && a.x >= a.z) {
        face = select(1.0, 0.0, dir.x >= 0.0);
        uv = dir.zy / a.x;
    } else if (a.y >= a.z) {
        face = select(3.0, 2.0, dir.y >= 0.0);
        uv = dir.xz / a.y;
    } else {
        face = select(5.0, 4.0, dir.z >= 0.0);
        uv = dir.xy / a.z;
    }
    let grid_n = 48.0;
    let cell = floor((uv * 0.5 + vec2<f32>(0.5)) * grid_n);
    let cell_uv = ((cell + vec2<f32>(0.5)) / grid_n) * 2.0 - vec2<f32>(1.0);
    // Exact solid angle of this cube-face cell: (2 / N)^2 * (1 + u^2 + v^2)^(-3/2).
    let cell_sr = (4.0 / (grid_n * grid_n)) * pow(1.0 + dot(cell_uv, cell_uv), -1.5);
    let seed = vec3<f32>(cell, face * 19.37 + 1.0);
    let prob = clamp(g.sky_rot.x * cell_sr * (1.0 / 12.5663706), 0.0, 0.95);
    if (hash3(seed) >= prob) {
        return vec3<f32>(0.0);
    }
    let jitter = vec2<f32>(
        hash3(seed + vec3<f32>(11.7, 3.1, 5.9)),
        hash3(seed + vec3<f32>(2.3, 17.3, 9.7)),
    ) * 0.70 + vec2<f32>(0.15);
    let star_uv = ((cell + jitter) / grid_n) * 2.0 - vec2<f32>(1.0);
    var star_raw: vec3<f32>;
    if (face < 0.5) {
        star_raw = vec3<f32>(1.0, star_uv.y, star_uv.x);
    } else if (face < 1.5) {
        star_raw = vec3<f32>(-1.0, star_uv.y, star_uv.x);
    } else if (face < 2.5) {
        star_raw = vec3<f32>(star_uv.x, 1.0, star_uv.y);
    } else if (face < 3.5) {
        star_raw = vec3<f32>(star_uv.x, -1.0, star_uv.y);
    } else if (face < 4.5) {
        star_raw = vec3<f32>(star_uv.x, star_uv.y, 1.0);
    } else {
        star_raw = vec3<f32>(star_uv.x, star_uv.y, -1.0);
    }
    let star_dir = normalize(star_raw);
    let dist_px = length(dir - star_dir) / max(px_ang, 1e-5);
    let falloff = clamp(1.0 - dist_px / 1.05, 0.0, 1.0);
    let shape = pow(falloff, 1.6);
    if (shape <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h_mag = hash3(seed + vec3<f32>(7.31, 1.7, 3.9));
    let mag = 0.015 + 0.175 * pow(h_mag, 3.4);
    let h_col = hash3(seed + vec3<f32>(23.1, 13.7, 7.1));
    var tint = vec3<f32>(1.0, 0.99, 0.97);
    if (h_col < 0.30) {
        tint = vec3<f32>(1.0, 0.78, 0.62);
    } else if (h_col > 0.65) {
        tint = vec3<f32>(0.68, 0.82, 1.0);
    }
    let horizon = smoothstep(0.0, 0.06, dir.y);
    // AdvStarsFS attenuates stars by zenith transmittance exp2(fogOffset.x).
    let star_atmos = select(1.0, exp2(g.atmos_sky.x), g.atmos.w > 0.5);
    return tint * (mag * shape * horizon * (1.0 - g.fog.w) * star_atmos);
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    // inv_view_proj is camera-relative, so the far point is the direction
    // (subtracting a far-out cam_pos here made the sky wobble as it moved).
    let far = g.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    let px_ang = max(length(dpdx(dir)), length(dpdy(dir)));
    var c = sky_color_lod_k(dir, 0.0, sky_level(dir));
    if (under_water()) {
        let uw = fog_rgb();
//#if PIXEL_PROBE
        pixel_probe_push(in.pos, 5.0, 128u, 1.0, uw, 0.0, dir, 0.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), uw);
//#endif
        return vec4<f32>(scene_enc(uw), 1.0);
    }
    c += night_stars(dir, px_ang);
    c = add_sun_disc(c, dir);
    c = add_moon_disc(c, dir);
    c = hazed_sky(c, in.ndc);
//#if PIXEL_PROBE
    pixel_probe_push(in.pos, 5.0, 0u, 1.0, c, 0.0, dir, 0.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 1.0, vec3<f32>(0.0), 0.0, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), c);
//#endif
    return vec4<f32>(scene_enc(c), 1.0);
}

