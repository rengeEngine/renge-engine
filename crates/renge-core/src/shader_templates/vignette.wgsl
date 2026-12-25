// Vignette and color grade: darker corners, and the picture's color, contrast and saturation.
fn screen(in: ScreenInput) -> vec4f {
    var c = in.color.rgb;
    c = mix(vec3f(luminance(c)), c, params.Saturation);
    c = (c - 0.5) * params.Contrast + 0.5;
    c *= params.Tint;
    let from_middle = length((in.uv - 0.5) * vec2f(1.0, 0.85)) * 1.55;
    c *= 1.0 - params.Vignette * smoothstep(0.45, 1.15, from_middle);
    return vec4f(c, 1.0);
}
