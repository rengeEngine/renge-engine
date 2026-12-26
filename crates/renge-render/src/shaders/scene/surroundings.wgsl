// Light from all around: the light grid, light that bounces, reflections.

/// Studio's light grid skylight (lightgrid.rs; Studio measurements "Light grid
/// (skylight)"): LightGridSkylight .x, read trilinearly at the point moved
/// LIGHTGRID_NORMAL_OFFSET studs out along `n` (DefaultUnified*VS,
/// SmoothClusterVS: pos + normal × 6). As Studio's FS, open sky (1) beyond
/// LIGHTGRID_BORDER of the grid's size from its centre on any axis (CB0
/// LightConfig2 / 3). Open air inside the grid reads 252 / 255. The texture
/// is (X, Z, Y).
fn light_grid(world: vec3<f32>, n: vec3<f32>) -> f32 {
    if (g.lightgrid.w <= 0.0) {
        return 1.0;
    }
    let p = (world + n * g.lightgrid.w) * 0.25 - g.lightgrid.xyz;
    let t = vec3<f32>(p.x, p.z, p.y) / vec3<f32>(textureDimensions(lightgrid_tex));
    if (any(abs(t - vec3<f32>(0.5)) >= vec3<f32>(LIGHTGRID_BORDER))) {
        return 1.0;
    }
    return textureSampleLevel(lightgrid_tex, sky_sampler, t, 0.0).r;
}

// Automatic's lower shading tiers read sky ambient and coarse sun
// visibility together from the voxel field.
fn light_grid_channels(world: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    if (g.lightgrid.w <= 0.0) { return vec2<f32>(1.0); }
    let p = (world + n * g.lightgrid.w) * 0.25 - g.lightgrid.xyz;
    let t = p.xzy / vec3<f32>(textureDimensions(lightgrid_tex));
    if (any(abs(t - vec3<f32>(0.5)) >= vec3<f32>(LIGHTGRID_BORDER))) { return vec2<f32>(1.0); }
    return textureSampleLevel(lightgrid_tex, sky_sampler, t, 0.0).rg;
}

/// The light grid's sun channel (.y), read as the skylight; 1 outside it.
fn light_grid_sun(world: vec3<f32>, n: vec3<f32>) -> f32 {
    if (g.lightgrid.w <= 0.0) {
        return 1.0;
    }
    let p = (world + n * g.lightgrid.w) * 0.25 - g.lightgrid.xyz;
    let t = vec3<f32>(p.x, p.z, p.y) / vec3<f32>(textureDimensions(lightgrid_tex));
    if (any(abs(t - vec3<f32>(0.5)) >= vec3<f32>(LIGHTGRID_BORDER))) {
        return 1.0;
    }
    return textureSampleLevel(lightgrid_tex, sky_sampler, t, 0.0).g;
}

/// Environment diffuse light (EnvironmentDiffuseScale): Studio's two ambient
/// cubes, AmbientCube[0..5] (the sky's irradiance x the time-of-day sky
/// level) blended with AmbientCube[6..11] (the indoor environment) by the
/// skylight, each weighted by the normal's positive / negative parts squared
/// (DefaultUnified*FS HQ, Studio measurements "Environment light and AO").
fn env_cube(n: vec3<f32>, sky: f32) -> vec3<f32> {
    let w = n * n;
    let x = select(1, 0, n.x > 0.0);
    let y = select(3, 2, n.y > 0.0);
    let z = select(5, 4, n.z > 0.0);
    let outside = g.env[x].rgb * w.x + g.env[y].rgb * w.y + g.env[z].rgb * w.z;
    let inside = g.env_indoor[x].rgb * w.x + g.env_indoor[y].rgb * w.y + g.env_indoor[z].rgb * w.z;
    return mix(inside, outside, sky);
}

//#if FULL_BINDINGS
/// The bounced light around `at` (cells, from the world's middle) facing `n`;
/// w how much of what is around it is open. Solid cells hold nothing. `layer`
/// is the grid's first slice.
fn bounce_tap(at: vec3<f32>, layer: f32, n: vec3<f32>) -> vec4<f32> {
    let tall = f32(BOUNCE_CELLS.y) + 2.0;
    let across = vec3<f32>(at.xz / vec2<f32>(BOUNCE_CELLS.xz),
        (layer + 1.0 + at.y - floor(at.y / f32(BOUNCE_CELLS.y)) * f32(BOUNCE_CELLS.y)) / (tall * 12.0));
    let side = select(vec3<f32>(1.0, 3.0, 5.0), vec3<f32>(0.0, 2.0, 4.0), n > vec3<f32>(0.0)) / 12.0;
    // (sides seen at under 14 degrees are left out: most surfaces need one)
    var k = max(n * n - 0.06, vec3<f32>(0.0));
    k /= k.x + k.y + k.z;
    var sum = vec4<f32>(0.0);
    if (k.x > 0.0) { sum += k.x * textureSampleLevel(bounce_tex, low_material_sampler, across + vec3<f32>(0.0, 0.0, side.x), 0.0); }
    if (k.y > 0.0) { sum += k.y * textureSampleLevel(bounce_tex, low_material_sampler, across + vec3<f32>(0.0, 0.0, side.y), 0.0); }
    if (k.z > 0.0) { sum += k.z * textureSampleLevel(bounce_tex, low_material_sampler, across + vec3<f32>(0.0, 0.0, side.z), 0.0); }
    return sum;
}

/// How far to trust a reading that is open for `w`: a little of it can lie
/// behind a thin wall.
fn bounce_share(w: f32) -> f32 {
    return clamp((w - 0.25) * 4.0, 0.0, 1.0);
}

/// One grid's light at a surface, and how much of it that is (w: 0 outside
/// the grid, less than 1 toward its edge).
fn bounce_in(grid: vec4<f32>, layer: f32, world: vec3<f32>, flat_n: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let at = world / grid.w + flat_n * BOUNCE_OFFSET;
    let q = at - grid.xyz;
    let edge = min(q, vec3<f32>(BOUNCE_CELLS) - q);
    let inside = clamp((min(min(edge.x, edge.y), edge.z) - 1.0) / BOUNCE_EDGE, 0.0, 1.0);
    if (inside <= 0.0) { return vec4<f32>(0.0); }
    var tap = bounce_tap(at, layer, n);
    let share = bounce_share(tap.w);
    if (share == 1.0) { return vec4<f32>(tap.rgb / tap.w, inside); }
    // In a corner, where a floor fills more of its cell than it should: what
    // is between a surface and the eye is always open.
    tap = vec4<f32>(tap.rgb / max(tap.w, 1e-3) * share, share);
    let eye = normalize(g.cam_pos.xyz - world) + flat_n * 0.5;
    // But along a wall that way stays in the wall's cells: so first to the
    // room's side of them, no further than a place that is in the open there.
    // (not `bounce_eye / grid.w - at`: Apple's compiler crashes on that)
    let open = (g.bounce_eye.xyz - world) / grid.w;
    for (var i = 1.0; i < 6.0 && tap.w < 0.99; i += 1.0) {
        let far = vec3<f32>(i * BOUNCE_ASIDE);
        let way = select(eye * (i * 1.25 - 2.75), clamp(open, -far, far), i < 2.5);
        let other = bounce_tap(at + way, layer, n);
        let more = bounce_share(other.w) * (1.0 - tap.w);
        tap += vec4<f32>(other.rgb / max(other.w, 1e-3) * more, more);
    }
    // (nothing found: the plain sky's light, or the next grid's)
    return vec4<f32>(tap.rgb / max(tap.w, 1e-3), inside * clamp(tap.w * 20.0, 0.0, 1.0));
}
//#endif

/// The light that reaches a surface from the sky and from what is around it
/// (bounce.rs): xyz the light, w its share against the plain sky's light,
/// which is all there is outside the grids. `flat_n` is the surface's own
/// direction, `n` with its relief.
fn bounced(world: vec3<f32>, flat_n: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
//#if FULL_BINDINGS
    if (g.bounce[0].w <= 0.0) { return vec4<f32>(0.0); }
    let near = bounce_in(g.bounce[0], 0.0, world, flat_n, n);
    if (near.w == 1.0 || g.bounce[1].w <= 0.0) { return vec4<f32>(near.rgb * near.w, near.w); }
    let far = bounce_in(g.bounce[1], (f32(BOUNCE_CELLS.y) + 2.0) * 6.0, world, flat_n, n);
    let rest = far.w * (1.0 - near.w);
    return vec4<f32>(near.rgb * near.w + far.rgb * rest, near.w + rest);
//#else
    return vec4<f32>(0.0);
//#endif
}
/// The plain sky's light where the grids don't reach.
fn or_bounced(sky: vec3<f32>, world: vec3<f32>, flat_n: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let b = bounced(world, flat_n, n);
    return sky * (1.0 - b.w) + b.rgb;
}

/// Studio's PrecomputedBRDFTexture (brdfLUT.dds) at (roughness, N·V): the
/// split-sum (A, B).
fn brdf_ab(rough: f32, nv: f32) -> vec2<f32> {
//#if FULL_BINDINGS
    return textureSampleLevel(brdf_lut, sky_sampler, vec2<f32>(rough, max(nv, 1e-4)), 0.0).rg;
//#else
    // Reduced bindings: Karis's analytic fit of the same split-sum table.
    let r = rough * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * max(nv, 1e-4))) * r.x + r.y;
    return vec2<f32>(-1.04, 1.04) * a004 + r.zw;
//#endif
}

/// The prefiltered environment a part reflects along `r` at roughness
/// `rough` (mip roughness x 5 of Studio's cube; renge's cubes have more
/// mips, so their top levels are skipped): indoors the indoor cube, outdoors
/// the sky tinted by SkyGradientBottom..Top by the ray's height, blended by
/// the skylight (HQ part FS).
fn env_reflect(r: vec3<f32>, rough: f32, sky: f32, sharp: bool) -> vec3<f32> {
    let m = select(rough * ENV_SPEC_MIP_PER_ROUGHNESS, 0.0, sharp);
//#if STANDARD_BINDINGS
    let has_indoor = true;
//#else
    let has_indoor = false;
//#endif
    var outside = vec3<f32>(0.0);
    if (!has_indoor || sky > 0.0) {
        // When Atmosphere is active (`atmos_glare.w > 0.5`), `render/` already
        // bakes `sky_grad` (`c0`/`c1`) into the prefiltered Atmosphere cubemap
        // mips, so don't multiply by `tint` a second time.
        let tint = select(
            mix(g.sky_grad[1].rgb, g.sky_grad[0].rgb, clamp(r.y * ENV_REFLECT_UP_GAIN, 0.0, 1.0)),
            vec3<f32>(1.0),
            g.atmos_glare.w > 0.5,
        );
        outside = env_sky_lod(r, m) * tint;
    }
    if (!has_indoor || sky >= 1.0) {
        return outside;
    }
//#if STANDARD_BINDINGS
    let top_i = f32(textureNumLevels(indoor_tex)) - 1.0;
    let lod_i = min(max(top_i - (ATMOS_ENV_CUBE_LEVELS - 1.0), 0.0) + m, top_i);
    // Captured Future FS (Laser Tag door view, event 562): t14 at the
    // reflection's lod, mixed toward t2 by CB0[32].w when that's non-zero.
    var inside = textureSampleLevel(indoor_tex, sky_sampler, r, lod_i).rgb;
//#else
    let lod_i = 0.0;
    var inside = outside;
//#endif
//#if FULL_BINDINGS
    if (g.env_spec.w != 0.0) {
        inside = mix(inside, textureSampleLevel(indoor_next, sky_sampler, r, lod_i).rgb, g.env_spec.w);
    }
//#endif
    if (sky <= 0.0) {
        return inside;
    }
    return mix(inside, outside, sky);
}


/// What the last frame shows along the reflected ray `r` from `rel` (from the
/// camera): its colour, and in alpha how much to trust it (0: the ray leaves
/// the picture, or goes behind something). mirror.rs keeps that picture.
/// `share`: of what is reflected that the surface shows; hardly any isn't traced.
fn mirrored(rel: vec3<f32>, n: vec3<f32>, r: vec3<f32>, rough: f32, share: f32) -> vec4<f32> {
//#if FULL_BINDINGS
    // A ray that comes back toward the camera would meet the far side of
    // things, which no picture shows.
    let back = dot(r, normalize(-rel));
    if (g.mirror.x <= 0.0 || back >= MIRROR_BACK.y) { return vec4<f32>(0.0); }
    let most = (1.0 - smoothstep(MIRROR_ROUGH.x, MIRROR_ROUGH.y, rough)) * (1.0 - smoothstep(MIRROR_BACK.x, MIRROR_BACK.y, back));
    let worth = smoothstep(MIRROR_LEAST.x, MIRROR_LEAST.y, most * share);
    if (worth <= 0.0) { return vec4<f32>(0.0); }
    let start = g.mirror_vp * vec4<f32>(rel + n * (0.02 + 0.002 * length(rel)), 1.0);
    let along = g.mirror_vp * vec4<f32>(r, 0.0);
    if (start.w < 0.2) { return vec4<f32>(0.0); }
    // Not past the camera.
    var reach = MIRROR_REACH;
    if (along.w < 0.0) { reach = min(reach, (start.w - 0.2) / -along.w); }
    let stop = start + along * reach;
    let flip = vec2<f32>(0.5, -0.5);
    let a = start.xy / start.w * flip + vec2<f32>(0.5);
    let b = stop.xy / stop.w * flip + vec2<f32>(0.5);
    if (any(a < vec2<f32>(0.0)) || any(a > vec2<f32>(1.0))) { return vec4<f32>(0.0); }
    // On the screen the ray is a straight line, and 1 / distance changes
    // evenly along it. It ends where it leaves the picture.
    let line = b - a;
    let side = select(-a, vec2<f32>(1.0) - a, line > vec2<f32>(0.0));
    let out = side / select(line, vec2<f32>(1e-6), abs(line) < vec2<f32>(1e-6));
    let end = clamp(min(abs(out.x), abs(out.y)), 0.0, 1.0);
    let size = vec2<f32>(textureDimensions(mirror_tex));
    let last = vec2<i32>(size) - vec2<i32>(1);
    let near = vec2<f32>(1.0 / start.w, 1.0 / stop.w);
    let steps = clamp(ceil(length(line * end * size) / max(g.haze.z, 1.0)), 1.0, max(g.haze.y, 1.0));
    var before = 0.0;
    var in_front = true;
    for (var i = 1.0; i <= steps; i += 1.0) {
        // (closer together at the start, where things touch the floor)
        let s = end * pow(i / steps, 1.5);
        let z = 1.0 / mix(near.x, near.y, s);
        let seen = abs(textureLoad(mirror_tex, min(vec2<i32>((a + line * s) * size), last), 0).a);
        let bias = 0.02 + 0.004 * z;
        let behind = z > seen + bias;
        // Between the last step and this one the ray went behind something:
        // through its surface, or past its edge, which the place itself tells.
        if (behind && in_front) {
            var lo = before;
            var hi = s;
            for (var j = 0; j < 5; j++) {
                let mid = 0.5 * (lo + hi);
                let mid_z = 1.0 / mix(near.x, near.y, mid);
                let mid_seen = abs(textureLoad(mirror_tex, min(vec2<i32>((a + line * mid) * size), last), 0).a);
                if (mid_z > mid_seen + bias) { hi = mid; } else { lo = mid; }
            }
            let hit_z = 1.0 / mix(near.x, near.y, hi);
            let uv = a + line * hi;
            let hit_seen = abs(textureLoad(mirror_tex, min(vec2<i32>(uv * size), last), 0).a);
            if (hit_z - hit_seen < MIRROR_THICK.x + MIRROR_THICK.y * hit_z) {
                // The rougher the surface and the further what it shows, the blurrier.
                let far = reach * hi * near.y * hit_z;
                let wide = far * rough * rough * MIRROR_SPREAD / hit_z * g.mirror.y;
                let lod = min(log2(max(wide, 1.0)), g.mirror.z);
                let c = textureSampleLevel(mirror_tex, sky_sampler, uv, lod).rgb;
                let edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
                let trust = smoothstep(0.0, MIRROR_EDGE, edge) * most * worth
                    * (1.0 - smoothstep(0.7, 1.0, far / MIRROR_REACH));
                return vec4<f32>(c, trust);
            }
        }
        before = s;
        in_front = !behind;
    }
//#endif
    return vec4<f32>(0.0);
}
