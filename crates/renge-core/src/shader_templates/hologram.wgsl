// Hologram: glowing stripes that drift upwards, brighter at the edges.
// Color, Speed and Stripes are attributes: change them in Properties or from a script.
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let wave = in.world_position.y * params.Stripes - TIME * params.Speed;
    let stripe = smoothstep(0.3, 0.7, 0.5 + 0.5 * sin(wave * TAU));
    let edge = fresnel(in.normal, in.view, 2.0);
    let flicker = 0.9 + 0.1 * noise(vec2f(TIME * 14.0, 3.0));
    s.color = vec3f(0.0);
    s.emission = params.Color * (0.6 + 0.4 * stripe + edge) * flicker;
    s.alpha = (0.12 + 0.4 * stripe + 0.6 * edge) * flicker;
    return s;
}
