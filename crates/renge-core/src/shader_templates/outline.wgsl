// Outline: a line wherever something stands in front of something else, or an edge turns.
fn turn(uv: vec2f, px: vec2f) -> vec3f {
    // Which way the surface at this point faces, from the points beside it.
    let here = scene_position(uv);
    let right = scene_position(uv + vec2f(px.x, 0.0)) - here;
    let down = scene_position(uv + vec2f(0.0, px.y)) - here;
    return normalize(cross(down, right) + vec3f(0.0, 0.0, 0.00001));
}

fn screen(in: ScreenInput) -> vec4f {
    let px = params.Thickness / in.size;
    let near = in.distance;
    // A flat floor seen from the side changes evenly, so compare both sides at once.
    let across = scene_distance(in.uv + vec2f(px.x, 0.0)) + scene_distance(in.uv - vec2f(px.x, 0.0)) - 2.0 * near;
    let along = scene_distance(in.uv + vec2f(0.0, px.y)) + scene_distance(in.uv - vec2f(0.0, px.y)) - 2.0 * near;
    let gap = smoothstep(0.02, 0.06, max(across, along) / max(near, 1.0));
    let n = turn(in.uv, px);
    let bend = min(dot(n, turn(in.uv + vec2f(px.x, 0.0), px)), dot(n, turn(in.uv + vec2f(0.0, px.y), px)));
    let fold = 1.0 - smoothstep(0.6, 0.85, bend);
    let line = max(gap, fold) * (1.0 - smoothstep(params.Range * 0.7, params.Range, near));
    return vec4f(mix(in.color.rgb, params.Color, saturate(line)), 1.0);
}
