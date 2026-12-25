// Draws the part this shader is in. Start from the part's own look and change it.
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    s.color = mix(s.color, params.Color, 0.5 + 0.5 * sin(TIME * 2.0));
    return s;
}
