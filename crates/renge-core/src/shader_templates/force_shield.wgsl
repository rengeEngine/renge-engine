// Force shield: see-through hexagons that light up at the edge, with a passing wave.
// Best on a Ball around what it protects, with CanCollide off.
fn hexagon(p: vec2f) -> f32 {
    // How near a point is to the edge of its hexagon: 0 in the middle, 1 on the edge.
    let r = vec2f(1.0, 1.7320508);
    let a = abs(p - r * floor(p / r) - r * 0.5);
    let q = p + r * 0.5;
    let b = abs(q - r * floor(q / r) - r * 0.5);
    let da = max(dot(a, vec2f(0.5, 0.8660254)), a.x);
    let db = max(dot(b, vec2f(0.5, 0.8660254)), b.x);
    return min(da, db) * 2.0;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let way = normalize(in.position + vec3f(0.0, 0.0001, 0.0));
    let around = atan2(way.z, way.x) / TAU;
    let up = asin(clamp(way.y, -1.0, 1.0)) / PI;
    let cells = hexagon(vec2f(around * 2.0, up) * params.Cells);
    let line = smoothstep(0.86, 0.98, cells);
    let edge = fresnel(in.normal, in.view, 2.5);
    let wave = smoothstep(0.9, 1.0, sin((up * 2.0 - TIME * params.Speed) * TAU));
    let glow = saturate(edge + line * 0.45 + wave * (0.25 + line * 0.5));
    s.color = vec3f(0.0);
    s.emission = params.Color * (0.5 + glow);
    s.alpha = 0.06 + glow * 0.8;
    return s;
}
