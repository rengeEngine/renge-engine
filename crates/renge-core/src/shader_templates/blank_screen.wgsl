// Draws over the whole picture. in.color is what's there already.
fn screen(in: ScreenInput) -> vec4f {
    return vec4f(in.color.rgb * params.Tint, 1.0);
}
