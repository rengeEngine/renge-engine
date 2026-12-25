// Scrolling lava: a dark crust over glowing cracks that flow along the part.
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let flow = vec2f(params.FlowX, params.FlowY) * TIME;
    let p = in.studs * params.Scale;
    let bend = vec2f(fbm(p + flow), fbm(p + flow + vec2f(5.2, 1.3)));
    let heat = fbm(p * 1.6 + bend * 2.2 + flow * 0.5);
    let crack = 1.0 - smoothstep(0.0, 0.22, abs(heat - 0.5));
    let pulse = 0.85 + 0.15 * sin(TIME * 1.7 + heat * 12.0);
    let hot = mix(params.Color, vec3f(1.0, 0.86, 0.35), crack * crack);
    s.color = vec3f(0.12, 0.07, 0.06) * (0.6 + heat);
    s.emission = hot * crack * pulse * params.Glow;
    s.roughness = mix(0.95, 0.4, crack);
    s.metalness = 0.0;
    return s;
}
