// Water ripples: rings run out from the middle and the top moves with them.
// A flat, wide part works best. vertex() moves the points, surface() colors them.
fn ripple(p: vec2f) -> f32 {
    let far = length(p);
    let rings = sin(far * params.Rings - TIME * params.Speed);
    let chop = noise(p * 0.6 + vec2f(TIME * 0.5, TIME * 0.3)) - 0.5;
    return (rings * 0.6 + chop) * params.Height;
}

fn vertex(in: VertexInput) -> vec3f {
    // Only the top half moves, so the bottom stays where it is.
    let top = step(0.0, in.position.y);
    return in.position + vec3f(0.0, ripple(in.position.xz) * top, 0.0);
}

fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let crest = saturate(0.5 + ripple(in.position.xz) / max(params.Height, 0.01) * 0.6);
    s.color = mix(params.Color * 0.45, params.Color + vec3f(0.18), crest);
    s.roughness = 0.08;
    s.metalness = 0.0;
    return s;
}
