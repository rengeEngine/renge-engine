// Pixelate: big square pixels. Size is how many screen pixels wide each one is.
fn screen(in: ScreenInput) -> vec4f {
    let size = max(params.Size, 1.0);
    let middle = (floor(in.pixel / size) + 0.5) * size;
    let c = scene_color(middle / in.size).rgb;
    let steps = max(params.Colors, 2.0) - 1.0;
    return vec4f(round(c * steps) / steps, 1.0);
}
