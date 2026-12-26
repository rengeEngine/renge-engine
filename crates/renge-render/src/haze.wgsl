// Fills the haze's cells (haze.rs). After the scene's shader, for its lamps,
// shadows and surroundings.

struct HazeArea {
    axes: array<vec4<f32>, 3>, middle: vec4<f32>,
    half: vec4<f32>, color: vec4<f32>, look: vec4<f32>,
};
struct HazeAir {
    corner: vec4<f32>, across: vec4<f32>, down: vec4<f32>,
    before: mat4x4<f32>,
    at: vec4<f32>,
    count: vec4<u32>,
    areas: array<HazeArea, HAZE_AREAS>,
};
@group(1) @binding(0) var<uniform> air: HazeAir;
@group(1) @binding(1) var air_from: texture_3d<f32>;
@group(1) @binding(2) var air_to: texture_storage_3d<rgba16float, write>;

fn air_way(uv: vec2<f32>) -> vec3<f32> {
    return air.corner.xyz + air.across.xyz * uv.x + air.down.xyz * uv.y;
}

/// How much of an area's haze is at a point: 1 inside, less near its edges.
fn air_in(a: HazeArea, world: vec3<f32>) -> f32 {
    if (a.half.w > 2.5) { return 1.0; }
    let d = world - a.middle.xyz;
    let p = vec3<f32>(dot(d, a.axes[0].xyz), dot(d, a.axes[1].xyz), dot(d, a.axes[2].xyz));
    var deep: f32;
    if (a.half.w > 1.5) {
        // (a cylinder lies along x)
        deep = min(a.half.x - abs(p.x), min(a.half.y, a.half.z) - length(p.yz));
    } else if (a.half.w > 0.5) {
        deep = min(a.half.x, min(a.half.y, a.half.z)) - length(p);
    } else {
        let e = a.half.xyz - abs(p);
        deep = min(e.x, min(e.y, e.z));
    }
    if (deep <= 0.0) { return 0.0; }
    // (a small area fades over half its size at most, or its middle would be thin)
    let most = min(a.half.x, min(a.half.y, a.half.z));
    return smoothstep(0.0, 1.0, deep / max(min(a.look.y, most), 1e-3));
}

/// Smooth noise, 0 to 1.
fn air_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (vec3<f32>(3.0) - 2.0 * f);
    let a = mix(mix(air_hash(i), air_hash(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
        mix(air_hash(i + vec3<f32>(0.0, 1.0, 0.0)), air_hash(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(air_hash(i + vec3<f32>(0.0, 0.0, 1.0)), air_hash(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
        mix(air_hash(i + vec3<f32>(0.0, 1.0, 1.0)), air_hash(i + vec3<f32>(1.0)), u.x), u.y);
    return mix(a, b, u.z);
}
fn air_hash(p: vec3<f32>) -> f32 {
    let q = vec3<u32>(vec3<i32>(p));
    var h = q.x * 1597334677u ^ q.y * 3812015801u ^ q.z * 2798796415u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    return f32(h >> 8u) / 16777215.0;
}
/// How thick a clump is here: 1 on average; `fine`: with its small shapes.
fn air_clump(a: HazeArea, world: vec3<f32>, fine: bool) -> f32 {
    if (a.look.z <= 0.0) { return 1.0; }
    let far = a.look.w * air.corner.w;
    let p = (world - vec3<f32>(0.8, 0.12, 0.5) * far) / HAZE_CLUMP_SIZE;
    var n = air_noise(p) * 0.62 + air_noise((p + vec3<f32>(far * 0.02)) * 2.3) * 0.38;
    if (fine) { n = n * 0.85 + air_noise((p - vec3<f32>(far * 0.03)) * 5.1) * 0.15; }
    return mix(1.0, smoothstep(0.36, 0.66, n) * 2.0, a.look.z);
}
/// How much haze there is at a point, without its small shapes.
fn air_dense(world: vec3<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0u; i < min(air.count.x, HAZE_AREAS); i++) {
        let k = air_in(air.areas[i], world);
        if (k > 0.0) { sum += k * air.areas[i].color.w * air_clump(air.areas[i], world, false); }
    }
    return sum;
}
/// What is left of the sun's light from along `dir`: the haze on the way
/// takes some, so that thick places shade themselves and what is behind them.
fn air_left(world: vec3<f32>, dir: vec3<f32>) -> f32 {
    let reach = HAZE_DIM_REACH;
    let sum = air_dense(world + dir * reach * 0.12) * 0.3 + air_dense(world + dir * reach * 0.45) * 0.35 + air_dense(world + dir * reach * 0.8) * 0.35;
    return exp(-sum * reach * HAZE_DIM);
}

/// Air sends most light on the way it was going, so lamps and the sun have a
/// glow around them; 1 on average.
fn air_phase(c: f32) -> f32 {
    let k = HAZE_FORWARD;
    return (1.0 - k * k) / pow(1.0 + k * k - 2.0 * k * c, 1.5);
}

/// The lamps' light in the air at a point; `way` is from the camera to it,
/// `here` how much haze is there.
fn air_lamps(world: vec3<f32>, way: vec3<f32>, here: f32) -> vec3<f32> {
    // (the low tiers and Soft lighting keep their lamps in the light grid)
    if (g.sun_color.w > 0.5 || g.low_outdoor.w > 0.5) { return local_grid_light(world, vec3<f32>(0.0)); }
    var sum = vec3<f32>(0.0);
    if (g.params.x <= 0.0) { return sum; }
    let span = light_span(world);
    for (var j = span.start; j < span.end; j++) {
        if (light_culled_twosided(span, j, world)) { continue; }
        let l = lights[light_index(span, j)];
        let spot = light_point(l, world);
        let to = spot - world;
        let d = length(to);
        if (d >= l.pos_range.w) { continue; }
        let dir = to / max(d, 1e-3);
        var k = light_falloff(d, l.pos_range.w);
        if (l.color.w > 0.5) {
            let c = dot(-dir, l.dir.xyz);
            var cone: f32;
            if (l.color.w > 1.5 && l.dir.w >= 0.9999) {
                cone = smoothstep(0.998, 0.9999, c);
            } else {
                cone = clamp((c - l.dir.w) / max(1.0 - l.dir.w, 1e-3), 0.0, 1.0);
            }
            k *= cone * cone;
        }
        if (k <= 1e-4) { continue; }
        if (l.extra.w >= 0.0) {
            k *= light_shadow(i32(l.extra.w), world);
        } else if (l.extra.z > 0.5) {
            k *= light_occlusion(world, dir, spot);
        }
        if (k <= 1e-4) { continue; }
        sum += l.color.rgb * k * air_phase(dot(dir, way)) * exp(-(here + air_dense(world + dir * min(d, HAZE_DIM_REACH) * 0.5)) * 0.5 * min(d, HAZE_DIM_REACH) * HAZE_DIM);
    }
    return sum;
}

fn air_sun(world: vec3<f32>, way: vec3<f32>, open: f32) -> vec3<f32> {
    let light = g.sun_color.rgb * g.sun_dir.w * sun_cover();
    if (light.r + light.g + light.b <= 1e-4) { return vec3<f32>(0.0); }
    let seen = sun_visibility_with_voxel(world, world, open);
    if (seen <= 1e-3) { return vec3<f32>(0.0); }
    let dir = normalize(g.sun_dir.xyz);
    return light * seen * air_phase(dot(dir, way)) * air_left(world, dir);
}

@compute @workgroup_size(4, 4, 4)
fn haze_light(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec3<f32>(textureDimensions(air_to));
    if (any(vec3<f32>(id) >= size)) { return; }
    let cell = vec3<f32>(id);
    // Where this place was in the last frame's picture.
    let mid = (cell + vec3<f32>(0.5)) / size;
    let p = air.before * vec4<f32>(air_way(mid.xy) * (g.haze.x * mid.z * mid.z), 1.0);
    let was = vec3<f32>(p.xy / max(p.w, 1e-4) * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5), sqrt(max(p.w, 0.0) / g.haze.x));
    let known = air.at.w > 0.0 && p.w > 0.0 && all(was >= vec3<f32>(0.0)) && all(was <= vec3<f32>(1.0));
    // Each frame looks at another place in the cell. One that just came into
    // view looks at its middle: alone, the places would be speckles.
    let at = select(vec3<f32>(0.5), vec3<f32>(air.at.xy, fract(air.at.z + hash3(cell))), known);
    let s = (cell + at) / size;
    let rel = air_way(s.xy) * (g.haze.x * s.z * s.z);
    let world = g.cam_pos.xyz + rel;
    var dense = 0.0;
    var color = vec3<f32>(0.0);
    var beams = 0.0;
    for (var i = 0u; i < min(air.count.x, HAZE_AREAS); i++) {
        var k = air_in(air.areas[i], world) * air.areas[i].color.w;
        if (k <= 0.0) { continue; }
        k *= air_clump(air.areas[i], world, true);
        dense += k;
        color += air.areas[i].color.rgb * k;
        beams += air.areas[i].look.x * k;
    }
    var now = vec4<f32>(0.0);
    if (dense > 1e-6) {
        beams /= dense;
        let way = normalize(rel);
        let up = vec3<f32>(0.0, 1.0, 0.0);
        let open = light_grid_channels(world, vec3<f32>(0.0));
        let b = bounced(world, up, up);
        let around = g.ambient.rgb + (env_cube(up, open.x) + g.outdoor.rgb * open.x * sky_gain()) * (1.0 - b.w) + b.rgb;
        var light = around * HAZE_AROUND;
        if (beams > 0.0) { light += (air_lamps(world, way, dense) + air_sun(world, way, open.y)) * beams * HAZE_LIT; }
        now = vec4<f32>(clamp(color * light, vec3<f32>(0.0), vec3<f32>(1000.0)), dense);
    }
    if (known) { now = mix(now, textureSampleLevel(air_from, sky_sampler, was, 0.0), air.at.w); }
    textureStore(air_to, id, now);
}

@compute @workgroup_size(8, 8, 1)
fn haze_sum(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(air_to);
    if (any(id.xy >= size.xy)) { return; }
    let long = length(air_way((vec2<f32>(id.xy) + vec2<f32>(0.5)) / vec2<f32>(size.xy)));
    var light = vec3<f32>(0.0);
    var left = 1.0;
    for (var z = 0u; z < size.z; z++) {
        let c = textureLoad(air_from, vec3<u32>(id.xy, z), 0);
        let a = f32(z) / f32(size.z);
        let b = f32(z + 1u) / f32(size.z);
        let through = exp(-c.a * (b * b - a * a) * g.haze.x * long);
        if (c.a > 1e-7) { light += left * (1.0 - through) * c.rgb / c.a; }
        left *= through;
        textureStore(air_to, vec3<u32>(id.xy, z), vec4<f32>(light, left));
    }
}
