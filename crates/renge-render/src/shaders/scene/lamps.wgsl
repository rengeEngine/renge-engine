// The lamps' light on a surface, and what stands in its way.

// Studio's clustered light record (Laser Tag RenderDoc capture, door view,
// Future FS event 562 cb6): position m[0], face axes with half extents
// m[3] / m[4] (zero for point and spot lights). Surfaces are lit from the
// closest point of a SurfaceLight's rectangle, not its centre.
fn light_point(l: Light, world: vec3<f32>) -> vec3<f32> {
    var source = l.pos_range.xyz;
    if (l.color.w > 1.5) {
        let rel = world - source;
        source += l.surface_u.xyz * clamp(dot(rel, l.surface_u.xyz), -l.surface_u.w, l.surface_u.w)
            + l.surface_v.xyz * clamp(dot(rel, l.surface_v.xyz), -l.surface_v.w, l.surface_v.w);
    }
    return source;
}

fn local_light(l: Light, world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let to = light_point(l, world) - world;
    let d = length(to);
    let range = l.pos_range.w;
    if (d >= range || range <= 0.0) {
        return vec3<f32>(0.0);
    }
    let dir = to / max(d, 1e-4);
    var k = light_falloff(d, range);
    let kind = l.color.w;
    var ndl = max(dot(n, dir), 0.0);
    if (kind > 0.5) {
        // Spot / surface: inside the cone (Angle is the full cone), fading
        // as the square of the way from its edge to its axis.
        // A SurfaceLight with Angle == 0 (cos_cut == 1) emits a collimated
        // rectangular beam straight out of its emitting face: points inside
        // the rectangle's forward projection have c == 1 and get full light.
        let c = dot(-dir, l.dir.xyz);
        var cone: f32;
        if (kind > 1.5 && l.dir.w >= 0.9999) {
            cone = smoothstep(0.998, 0.9999, c);
        } else {
            cone = clamp((c - l.dir.w) / max(1.0 - l.dir.w, 1e-3), 0.0, 1.0);
        }
        k *= cone * cone;
        if (kind > 1.5) {
            // Surface lights shine from the whole face: wrapped by its size.
            k *= step(0.0, c);
            ndl = clamp(dot(n, dir) + sqrt(l.extra.x * l.extra.y) / max(d, 1e-3), 0.0, 1.0);
        }
    }
    return l.color.rgb * k * ndl;
}

/// The share of light let through on the way from a to b: one sample per
/// voxel (at most LIGHTOCC_MAX_STEPS), exp(-density × studs of solid).
/// Nearest, not trilinear: a blurred wall would also block the way along it.
fn occ_transmit(a: vec3<f32>, b: vec3<f32>) -> f32 {
//#if STANDARD_BINDINGS
    let d = b - a;
    let len = length(d);
    if (len < 1e-3) {
        return 1.0;
    }
    let inv_v = 1.0 / g.lightocc.w;
    let steps = clamp(ceil(len * inv_v), 1.0, LIGHTOCC_MAX_STEPS);
    let step_scale = (len / steps) * LIGHTOCC_DENSITY;
    let max_tau = 6.9 / step_scale;
    let dims = vec3<i32>(textureDimensions(lightocc_tex));
    let step_v = (d * inv_v) / steps;
    var vp = a * inv_v - g.lightocc.xyz + step_v * 0.5;
    var tau = 0.0;
    for (var i = 0.0; i < steps; i += 1.0) {
        let v = vec3<i32>(floor(vp));
        if (all(v >= vec3<i32>(0)) && all(v < dims)) {
            tau += textureLoad(lightocc_tex, v, 0).r;
            if (tau > max_tau) {
                return 0.0;
            }
        }
        vp += step_v;
    }
    return exp(-tau * step_scale);
//#else
    return 1.0;
//#endif
}

/// A shadowed local light (Shadows on) blocked by the parts between it and
/// a surface (round 26,): marched from a voxel out along the
/// normal (past the surface's own part) to half a voxel short of the light.
fn light_occlusion(world: vec3<f32>, n: vec3<f32>, lpos: vec3<f32>) -> f32 {
    let v = g.lightocc.w;
    if (v <= 0.0) {
        return 1.0;
    }
    let start = world + n * (v * LIGHTOCC_START_VOXELS);
    let to = lpos - start;
    let d = length(to);
    let skip = v * LIGHTOCC_LIGHT_SKIP_VOXELS;
    if (d <= skip) {
        return 1.0;
    }
    return occ_transmit(start, lpos - to / d * skip);
}

// Baked local lights reduce both light and shadow evaluation to one grid
// lookup, as in the Studio shader's non-HQ variants.
fn local_grid_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (g.lightgrid.w <= 0.0) { return vec3<f32>(0.0); }
    let p = (world + n * 6.0) * 0.25 - g.lightgrid.xyz;
    let t = p.xzy / vec3<f32>(textureDimensions(localgrid_tex));
    if (any(abs(t - vec3<f32>(0.5)) >= vec3<f32>(LIGHTGRID_BORDER))) { return vec3<f32>(0.0); }
    let v = textureSampleLevel(localgrid_tex, sky_sampler, t, 0.0);
    return v.rgb * (v.a * 120.0);
}

const GRID_CONE_WIDEN: f32 = 0.5; // mech::GRID_CONE_WIDEN
const GRID_CONE_BLUR: f32 = 0.83; // mech::GRID_CONE_BLUR
const GRID_CONE_LEAST: f32 = 0.3; // mech::GRID_CONE_LEAST
/// A spot light's cone as read from the light grid with nothing in the way,
/// `d` studs from the light: widened as lightgrid.rs grid_cone, then less in
/// the middle by what the grid's filter takes, or the middle of a beam would
/// count as blocked and show a dark hole.
fn grid_cone(c: f32, cos_cut: f32, d: f32) -> f32 {
    let voxel = 16.0 / max(d * d, 1e-4);
    let wide = max(cos_cut - GRID_CONE_WIDEN * voxel, min(cos_cut, 0.0));
    let span = max(1.0 - wide, 1e-6);
    let t = clamp((c - wide) / span, 0.0, 1.0);
    let u = max(t - GRID_CONE_BLUR * voxel / span, 0.0);
    return max(u * u * (3.0 - 2.0 * u), GRID_CONE_LEAST * t * t * (3.0 - 2.0 * t));
}
const GRID_OPEN_GAIN: f32 = 1.4; // mech::GRID_OPEN_GAIN
/// The lamps' light on a surface for the low shading tiers: how each lamp
/// strikes the surface is worked out here, as on High, and the light grid
/// says how much of it parts block, so no shadow maps are read.
/// `low_outdoor.w` 0 (LightingStyle Soft): the grid's light alone, as High.
fn grid_lamps(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let grid = local_grid_light(world, n);
//#if FULL_BINDINGS
    if (g.low_outdoor.w > 0.5) {
        let grid_sum = grid.r + grid.g + grid.b;
        if (grid_sum <= 0.0) { return vec3<f32>(0.0); }
        // Where the grid was read (local_grid_light).
        let at = world + n * 6.0;
        var open = 0.0;
        var struck = vec3<f32>(0.0);
        let span = light_span(world);
        for (var j = span.start; j < span.end; j++) {
            let i = light_index(span, j);
            let color = lights[i].color;
            if (color.w > 1.5) {
                let l = lights[i];
                open += grid_lamp_energy(l, at);
                struck += local_light(l, world, n);
                continue;
            }
            // Point and spot lamps: the same two sums, most lamps passed over
            // by their distance alone.
            let place = lights[i].pos_range;
            let to_at = place.xyz - at;
            let to = place.xyz - world;
            let d2 = vec2<f32>(dot(to_at, to_at), dot(to, to));
            let reach = place.w * place.w;
            if (min(d2.x, d2.y) >= reach) { continue; }
            let inv = inverseSqrt(max(d2, vec2<f32>(1e-8)));
            let d = d2 * inv;
            var cone = vec2<f32>(1.0);
            if (color.w > 0.5) {
                let axis = lights[i].dir;
                let c = -vec2<f32>(dot(to_at, axis.xyz), dot(to, axis.xyz)) * inv;
                cone = vec2<f32>(grid_cone(c.x, axis.w, d.x), clamp((c.y - axis.w) / max(1.0 - axis.w, 1e-3), 0.0, 1.0));
            }
            if (d2.x < reach) {
                open += (color.r + color.g + color.b) * light_falloff_k(d.x, place.w, GRID_FALLOFF_K) * cone.x;
            }
            let ndl = dot(n, to) * inv.y;
            if (d2.y < reach && ndl > 0.0) {
                struck += color.rgb * light_falloff(d.y, place.w) * cone.y * cone.y * ndl;
            }
        }
        return struck * clamp(grid_sum * GRID_OPEN_GAIN / max(open, 1e-4), 0.0, 1.0);
    }
//#endif
    return grid;
}

/// What a lamp alone puts in the light grid at `at` with nothing in the way
/// (lightgrid.rs light_field: its own falloff, no N·L), r + g + b.
fn grid_lamp_energy(l: Light, at: vec3<f32>) -> f32 {
    let to = light_point(l, at) - at;
    let d = length(to);
    let range = l.pos_range.w;
    if (d >= range || range <= 0.0) { return 0.0; }
    var k = light_falloff_k(d, range, GRID_FALLOFF_K);
    if (l.color.w > 0.5) {
        let c = dot(-to / max(d, 1e-4), l.dir.xyz);
        if (l.color.w > 1.5 && l.dir.w >= 0.9999) {
            k *= step(0.999, c);
        } else if (l.color.w < 1.5) {
            k *= grid_cone(c, l.dir.w, d);
        } else {
            k *= clamp((c - l.dir.w) / max(1.0 - l.dir.w, 1e-3), 0.0, 1.0);
        }
    }
    return (l.color.r + l.color.g + l.color.b) * k;
}

/// Light from the local lights on a surface, the shadowed ones blocked by parts.
fn local_lights(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (g.sun_color.w > 0.5 || g.low_outdoor.w > 0.5) {
        return grid_lamps(world, n);
    }
    if (g.params.x <= 0.0) {
        return vec3<f32>(0.0);
    }
    var sum = vec3<f32>(0.0);
    let span = light_span(world);
    for (var j = span.start; j < span.end; j++) {
        if (light_culled(span, j, world, n)) {
            continue;
        }
        let i = light_index(span, j);
        let l = lights[i];
        var c = local_light(l, world, n);
        if (all(c == vec3<f32>(0.0))) {
            continue;
        }
        if (l.extra.w >= 0.0) {
            // Realistic: the light's own cube shadow map.
            c *= light_shadow(i32(l.extra.w), world);
        } else if (l.extra.z > 0.5) {
            c *= light_occlusion(world, n, light_point(l, world));
        }
        sum += c;
    }
    return sum;
}

// DefaultUnifiedTiledFS.8 clustered local-light BRDF: each light has the
// same GGX and Schlick terms as Lamp0, and removes reflected diffuse energy.
// Of them the strongest that casts shadows, for contact.wgsl: its light, how
// strong it and the next one are, the way to it and how far it is.
struct LocalPbr {
    diffuse: vec3<f32>, specular: vec3<f32>,
    first: vec3<f32>, first_specular: vec3<f32>, most: f32, next: f32, way: vec4<f32>,
};
// SPEC_GLOBALS: the frame-wide conditions part_shade branches on, fixed
// per pipeline (render/ spec_mask): bit 1 perf.x < 0.5 (low tier), 2
// perf.x < 1.5, 4 perf.w > 0.5 (Automatic), 8 lamp1.w > 1.5 (flat), 16
// sun_color.w > 0.5 (voxel sun), 32 env_spec.z > 0.5. A pipeline is only
// used in frames whose globals give the same mask, so each test answers as
// the uniform would.
const SPEC_GLOBALS: bool = false;
const SPEC_MASK: u32 = 0u;
fn spec_pred(bit: u32, dynamic: bool) -> bool {
    return select(dynamic, (SPEC_MASK & bit) != 0u, SPEC_GLOBALS);
}

fn local_pbr(world: vec3<f32>, n: vec3<f32>, v: vec3<f32>, rough: f32,
             f0: vec3<f32>, kd: f32, ss: f32) -> LocalPbr {
    var result = LocalPbr();
    if (spec_pred(16u, g.sun_color.w > 0.5) || !spec_pred(32u, g.env_spec.z > 0.5)) {
        result.diffuse = local_lights(world, n);
        return result;
    }
    if (g.low_outdoor.w > 0.5) {
        result.diffuse = grid_lamps(world, n) * kd;
        return result;
    }
    if (g.params.x <= 0.0) {
        return result;
    }
    let r2 = rough * rough;
    let a = r2 * r2;
    let a_num = a + a * a;
    let ss_kd = ss * kd;
    let span = light_span(world);
    for (var j = span.start; j < span.end; j++) {
        if (light_culled(span, j, world, n)) { continue; }
        let li = light_index(span, j);
        let light = lights[li];
        let range = light.pos_range.w;
        if (range <= 0.0) { continue; }
        let lp = light_point(light, world);
        let to = lp - world;
        let d2 = dot(to, to);
        if (d2 >= range * range) { continue; }
        let d = sqrt(d2);
        let direction = to / max(d, 1e-4);
        var k = light_falloff(d, range);
        let kind = light.color.w;
        var ndl = max(dot(n, direction), 0.0);
        if (kind > 0.5) {
            let c = dot(-direction, light.dir.xyz);
            var cone: f32;
            if (kind > 1.5 && light.dir.w >= 0.9999) {
                cone = smoothstep(0.998, 0.9999, c);
            } else {
                cone = clamp((c - light.dir.w) / max(1.0 - light.dir.w, 1e-3), 0.0, 1.0);
            }
            k *= cone * cone;
            if (kind > 1.5) {
                k *= step(0.0, c);
                ndl = clamp(dot(n, direction) + sqrt(light.extra.x * light.extra.y) / max(d, 1e-3), 0.0, 1.0);
            }
        }
        var atten = k * ndl;
        if (atten <= 0.0) { continue; }
        if (light.extra.w >= 0.0) { atten *= light_shadow(i32(light.extra.w), world); }
        else if (light.extra.z > 0.5) { atten *= light_occlusion(world, n, lp); }
        if (atten <= 0.0) { continue; }
        let radiance = light.color.rgb * atten;
        let vh = v + direction;
        let h = vh * inverseSqrt(max(dot(vh, vh), 0.0001));
        let nh = max(dot(n, h), 0.001);
        let lh = dot(direction, h);
        let e = 1.0 - lh;
        let e2 = e * e;
        let edge = e2 * e2 * e;
        let fresnel = vec3<f32>(edge) + f0 * (1.0 - edge);
        let denominator = (nh * a - nh) * nh + 1.0;
        let distribution = a_num / (denominator * denominator * (lh * 3.0 + 0.5) * (nh * 0.75 + 0.25));
        let diffuse = (vec3<f32>(kd) - fresnel * ss_kd) * radiance;
        let specular = fresnel * distribution * radiance;
        result.diffuse += diffuse;
        result.specular += specular;
        if (light.extra.w >= 0.0 || light.extra.z > 0.5) {
            let strong = radiance.r + radiance.g + radiance.b;
            if (strong > result.most) {
                result.next = result.most;
                result.most = strong;
                result.first = diffuse;
                result.first_specular = specular;
                result.way = vec4<f32>(direction, d);
            } else {
                result.next = max(result.next, strong);
            }
        }
    }
    return result;
}

/// Studio samples EVSM moments from the projected SurfaceLight shadow or
/// the cube face along the light-to-point direction's largest axis.
fn light_shadow(slot: i32, world: vec3<f32>) -> f32 {
//#if FULL_BINDINGS
    // (the slot's fields read where used: a copy of its six matrices,
    // indexed by face, spilled out of registers per light per pixel)
    let pos = lshadow_slots[slot].pos;
    let v = world - pos.xyz;
    let a = abs(v);
    var f = 0u;
    // A negative inverse far distance selects the single projected face.
    if (pos.w > 0.0) {
        if (a.x >= a.y && a.x >= a.z) {
            f = select(1u, 0u, v.x > 0.0);
        } else if (a.y >= a.z) {
            f = select(3u, 2u, v.y > 0.0);
        } else {
            f = select(5u, 4u, v.z > 0.0);
        }
    }
    let clip = lshadow_slots[slot].vp[f] * vec4<f32>(world, 1.0);
    let w = max(clip.w, 1e-4);
    let ndc = clamp(clip.xy / w, vec2<f32>(-1.0), vec2<f32>(1.0));
    // (tile: x the shadow's fade-in, 0 while nothing of this light is drawn;
    // yz its block of 3 × 2 faces in the atlas, w a face's side: lshadow.rs)
    let t = lshadow_slots[slot].tile;
    let cell = vec2<f32>(f32(f % 3u), f32(f / 3u));
    let half_texel = 0.5 / vec2<f32>(textureDimensions(lshadow_tex));
    let face_min = t.yz + cell * t.w + half_texel;
    let face_max = t.yz + (cell + vec2<f32>(1.0)) * t.w - half_texel;
    let uv = clamp(t.yz + (cell + ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5)) * t.w, face_min, face_max);
    let m = textureSampleLevel(lshadow_tex, lshadow_sampler, uv, 0.0);
    return mix(1.0, evsm_visibility(m, 2.0 * (w * abs(pos.w)) - 1.0), t.x);
//#else
    // Reduced bindings: no light shadow atlas (render/ skips its pass).
    return 1.0;
//#endif
}

