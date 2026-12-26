// Shadows where things touch. A shadow map is too coarse for the last bit of a
// shadow, and things seem to float. So each surface looks a short way toward the
// light that is strongest there, through the last frame's distances (mirror.rs).

/// How much of the light from `dir` arrives past what is close by, 1 all of it.
/// `n` is the surface's own direction, `far` the studs to the light.
fn contact(world: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, far: f32) -> f32 {
//#if FULL_BINDINGS
    let rise = dot(n, dir);
    if (rise <= 0.0 || part_in_front) { return 1.0; }
    let rel = world - g.cam_pos.xyz;
    let start = g.mirror_vp * vec4<f32>(rel, 1.0);
    let reach = min(CONTACT_REACH, far * 0.8);
    let along = g.mirror_vp * vec4<f32>(dir * reach, 0.0);
    if (start.w < 0.2 || start.w + along.w < 0.2) { return 1.0; }
    // A pixel of the kept picture, in studs, here.
    let pixel = start.w / g.mirror.y;
    let shown = smoothstep(CONTACT_PIXELS.x, CONTACT_PIXELS.y, reach / pixel);
    if (shown <= 0.0) { return 1.0; }
    let size = vec2<f32>(textureDimensions(mirror_tex));
    // The surface itself is this far off in the picture at most, and less so
    // the higher the way has risen above it.
    let slant = 1.0 / max(-dot(n, normalize(rel)), 0.1);
    let off = pixel * slant;
    let least = 0.1 * pixel + 0.003 * start.w;
    let thick = CONTACT_THICK.x + CONTACT_THICK.y * start.w;
    let stop = start + along;
    let here = (start.xy / start.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5)) * size;
    let there = (stop.xy / stop.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5)) * size;
    // The upscaler makes one picture of several frames: few looks do then, at
    // other places for each pixel and frame.
    let many = g.mirror.w < 0.5;
    let steps = clamp(ceil(length(there - here) / CONTACT_STEP_PX), 4.0, select(CONTACT_STEPS.x, CONTACT_STEPS.y, many));
    let dots = floor(here * 2.0);
    let turn = select(fract(52.9829189 * fract(dot(dots, vec2<f32>(0.06711056, 0.00583715))) + g.mirror.w), 0.0, many);
    var dark = 0.0;
    for (var i = 0.0; i <= steps && dark < 0.99; i += 1.0) {
        // (closer together at the start)
        let s = pow(max(i - turn, 0.0) / steps, 1.25);
        let p = start + along * s;
        let uv = p.xy / p.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
        if (any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) { break; }
        // (the four pixels around: one alone gives the shadow jagged edges)
        // (what is drawn in front, below 0, casts none: as good as far off)
        let seen = textureGather(3, mirror_tex, sky_sampler, uv);
        let behind = vec4<f32>(p.w) - select(seen, vec4<f32>(1e4), seen < vec4<f32>(0.0));
        let slack = max(off - s * reach * rise * slant, 0.0) + least;
        if (i == 0.0) {
            // (something else was here in the last frame)
            if (min(min(behind.x, behind.y), min(behind.z, behind.w)) > slack + 0.1) { return 1.0; }
            continue;
        }
        let hit = smoothstep(vec4<f32>(slack), vec4<f32>(slack * 2.0), behind) * step(behind, vec4<f32>(thick));
        let part = fract(uv * size - vec2<f32>(0.5));
        let blocked = mix(mix(hit.w, hit.z, part.x), mix(hit.x, hit.y, part.x), part.y);
        dark = max(dark, blocked * (1.0 - smoothstep(0.5, 1.0, s)));
    }
    return 1.0 - dark * shown;
//#else
    return 1.0;
//#endif
}

/// What is left of the sun's light (x) and of the strongest lamp's (y).
/// `sun`: how much light the sun gives here. One of the two is looked at.
fn touched(world: vec3<f32>, n: vec3<f32>, sun: f32, local: LocalPbr) -> vec2<f32> {
    if (g.mirror.w <= 0.0) { return vec2<f32>(1.0); }
    // (a sun without shadows has none here either)
    let by_sun = sun > local.most && g.bloom.z > 0.5;
    let most = select(local.most, sun, by_sun);
    let next = select(max(sun, local.next), local.most, by_sun);
    if (most <= 1e-4) { return vec2<f32>(1.0); }
    let lead = clamp((most - next) / (most * CONTACT_LEAD), 0.0, 1.0);
    if (lead <= 0.0) { return vec2<f32>(1.0); }
    let dir = select(local.way.xyz, normalize(g.sun_dir.xyz), by_sun);
    let left = mix(1.0, contact(world, n, dir, select(local.way.w, 1e4, by_sun)), lead);
    return select(vec2<f32>(1.0, left), vec2<f32>(left, 1.0), by_sun);
}
