// Toon: flat steps of light instead of smooth shading, with a dark rim.
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let facing = saturate(dot(in.normal, SUN_DIRECTION));
    let light = facing * sunlight(in.world_position);
    let steps = max(floor(params.Steps), 1.0);
    let level = mix(params.Shade, 1.0, ceil(light * steps) / steps);
    let rim = step(0.72, 1.0 - dot(in.normal, in.view));
    // The color is all glow, so the engine's own light doesn't smooth it.
    s.emission = in.color * level * (1.0 - rim * params.Outline);
    s.color = vec3f(0.0);
    s.roughness = 1.0;
    return s;
}
