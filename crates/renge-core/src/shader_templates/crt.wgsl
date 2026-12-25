// CRT: an old television, with a curved glass, scan lines and colors that drift apart.
fn screen(in: ScreenInput) -> vec4f {
    let p = in.uv * 2.0 - 1.0;
    let uv = (p * (1.0 + dot(p, p) * params.Curve)) * 0.5 + 0.5;
    if (uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0) {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let shift = vec2f(params.Shift / in.size.x, 0.0);
    var c = vec3f(scene_color(uv + shift).r, scene_color(uv).g, scene_color(uv - shift).b);
    let row = uv.y * in.size.y;
    c *= 1.0 - params.Lines * (0.5 + 0.5 * sin(row * PI * 0.66));
    let roll = smoothstep(0.0, 0.12, fract(uv.y - TIME * 0.12)) * 0.08 + 0.92;
    let grain = random(in.pixel + fract(TIME) * 91.7) * 0.05;
    let corner = 1.0 - 0.35 * dot(p, p) * 0.6;
    return vec4f((c * roll + grain) * corner * 1.12, 1.0);
}
