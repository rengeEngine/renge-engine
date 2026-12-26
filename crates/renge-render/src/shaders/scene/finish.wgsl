// Blur, tone and the final colours.

// Studio's BlurEffect (Blur7FS.0.glsl,
// ImageProcessBlurFXCompositionLinearFS.0.glsl): 1/4-res downsample + separable
// 7-pair bilinear Gaussian blur with sigma = clamp(Size * 0.125, 0, 7).
@fragment
fn fs_blur_down(in: PostOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(hdr_tex));
    let cap = vec3<f32>(4.0 / max(g.params.y, 1e-4));
    let o = texel;
    let c0 = min(textureSampleLevel(hdr_tex, hdr_sampler, clamp(in.uv + vec2<f32>(-o.x, -o.y), texel * 0.5, vec2<f32>(1.0) - texel * 0.5), 0.0).rgb, cap);
    let c1 = min(textureSampleLevel(hdr_tex, hdr_sampler, clamp(in.uv + vec2<f32>( o.x, -o.y), texel * 0.5, vec2<f32>(1.0) - texel * 0.5), 0.0).rgb, cap);
    let c2 = min(textureSampleLevel(hdr_tex, hdr_sampler, clamp(in.uv + vec2<f32>(-o.x,  o.y), texel * 0.5, vec2<f32>(1.0) - texel * 0.5), 0.0).rgb, cap);
    let c3 = min(textureSampleLevel(hdr_tex, hdr_sampler, clamp(in.uv + vec2<f32>( o.x,  o.y), texel * 0.5, vec2<f32>(1.0) - texel * 0.5), 0.0).rgb, cap);
    return vec4<f32>((c0 + c1 + c2 + c3) * 0.25, 1.0);
}

fn blur_gaussian_1d(uv: vec2<f32>, axis: vec2<f32>) -> vec4<f32> {
    let dim = vec2<f32>(textureDimensions(hdr_tex));
    let texel = 1.0 / dim;
    let step = axis * texel;
    let uv_min = texel * 0.5;
    let uv_max = vec2<f32>(1.0) - uv_min;
    let sigma = max(clamp(g.sky_rot.y * 0.125, 0.0, 7.0), 0.25);
    let denom = 2.0 * sigma * sigma;
    var acc = textureSampleLevel(hdr_tex, hdr_sampler, clamp(uv, uv_min, uv_max), 0.0).rgb;
    var wsum = 1.0;
    for (var k = 0; k < 7; k++) {
        let a = f32(2 * k + 1);
        let b = a + 1.0;
        let wb = exp(-(b * b) / denom);
        let w = exp(-(a * a) / denom) + wb;
        let off = step * (a + wb / max(w, 1e-8));
        let p = textureSampleLevel(hdr_tex, hdr_sampler, clamp(uv + off, uv_min, uv_max), 0.0).rgb;
        let m = textureSampleLevel(hdr_tex, hdr_sampler, clamp(uv - off, uv_min, uv_max), 0.0).rgb;
        acc += (p + m) * w;
        wsum += 2.0 * w;
    }
    return vec4<f32>(acc / wsum, 1.0);
}

@fragment
fn fs_blur_h(in: PostOut) -> @location(0) vec4<f32> {
    return blur_gaussian_1d(in.uv, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_blur_v(in: PostOut) -> @location(0) vec4<f32> {
    return blur_gaussian_1d(in.uv, vec2<f32>(0.0, 1.0));
}

@group(2) @binding(0) var fx_depth_ms: texture_depth_multisampled_2d;
@group(2) @binding(1) var fx_unused: texture_2d<f32>;
@group(2) @binding(2) var fx_blur: texture_2d<f32>;
fn fx_depth(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(fx_depth_ms));
    let p = clamp(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(0), size - vec2<i32>(1));
    return textureLoad(fx_depth_ms, p, 0);
}
// The depth a part drawn in front (part_vertex.wgsl in_front) has by itself.
fn own_depth(d: f32) -> f32 {
    return select(d, (d - FRONT_DEPTH) / (1.0 - FRONT_DEPTH), d > FRONT_DEPTH);
}

fn fx_distance(uv: vec2<f32>) -> f32 {
    let z = g.ssao.z / max(own_depth(fx_depth(uv)), 1e-8);
    let ray = vec2<f32>((uv.x * 2.0 - 1.0) / (2.0 * g.ssao.x), (1.0 - uv.y * 2.0) / (2.0 * g.ssao.y));
    return min(z * sqrt(1.0 + dot(ray, ray)), 500.0);
}

// This slot also serves unfilterable SSAO textures; explicitly bilinear-filter near RGBA.
fn post_near(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(fx_unused));
    let p = uv * vec2<f32>(size) - 0.5;
    let b = vec2<i32>(floor(p)); let f = fract(p);
    let hi = size - vec2<i32>(1);
    return mix(mix(textureLoad(fx_unused, clamp(b, vec2<i32>(0), hi), 0),
                   textureLoad(fx_unused, clamp(b + vec2<i32>(1,0), vec2<i32>(0), hi), 0), f.x),
               mix(textureLoad(fx_unused, clamp(b + vec2<i32>(0,1), vec2<i32>(0), hi), 0),
                   textureLoad(fx_unused, clamp(b + vec2<i32>(1,1), vec2<i32>(0), hi), 0), f.x), f.y);
}

fn post_blur(uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(fx_blur));
    let p = uv * vec2<f32>(size) - 0.5;
    let b = vec2<i32>(floor(p)); let f = fract(p);
    let hi = size - vec2<i32>(1);
    return mix(mix(textureLoad(fx_blur, clamp(b, vec2<i32>(0), hi), 0).rgb,
                   textureLoad(fx_blur, clamp(b + vec2<i32>(1,0), vec2<i32>(0), hi), 0).rgb, f.x),
               mix(textureLoad(fx_blur, clamp(b + vec2<i32>(0,1), vec2<i32>(0), hi), 0).rgb,
                   textureLoad(fx_blur, clamp(b + vec2<i32>(1,1), vec2<i32>(0), hi), 0).rgb, f.x), f.y);
}

@fragment
fn fs_post(in: PostOut) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(hdr_tex, hdr_sampler, in.uv, 0.0).rgb;
    if (TERRAIN_CAPTURE_ID) { return vec4<f32>(c, 1.0); }
    // Native DoF resolves linear radiance before ImageProcessFXCompositionLinearFS.
    if (g.dof.z > 0.0 || g.dof.w > 0.0) {
        let distance = fx_distance(in.uv);
        let far_coc = clamp((distance - (g.dof.x + g.dof.y + 0.5)) / distance, 0.0, 1.0);
        let near_coc = clamp(((g.dof.x - g.dof.y + 0.5) - distance) / distance, 0.0, 1.0);
        // Native stages: full-resolution far resolve (and the cheap near
        // pass, fs_dof_v), then the near chain's coverage over it.
        let scene = c;
        if (g.dof.w > 0.0 || g.dof.z < DOF_CHEAP_BELOW) {
            c = max(textureSampleLevel(surface_tex, hdr_sampler, in.uv, 0.0).rgb, vec3<f32>(0.0));
        }
        if (g.dof.w >= DOF_CHEAP_BELOW && far_coc > 0.0) {
            // DOFResolveFarFS: a 9-tap tent of the bokeh, 2 half-resolution
            // texels (4 px) apart, over the scene by (1.5 CoC)².
            let step = vec2<f32>(4.0) / vec2<f32>(textureDimensions(surface_tex));
            var tent = vec3<f32>(0.0);
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let w = select(1.0, 2.0, x == 0) * select(1.0, 2.0, y == 0);
                    let uv = clamp(in.uv + vec2<f32>(f32(x), f32(y)) * step, vec2<f32>(0.0), vec2<f32>(1.0));
                    tent += max(textureSampleLevel(surface_tex, hdr_sampler, uv, 0.0).rgb, vec3<f32>(0.0)) * w * 0.0625;
                }
            }
            c = mix(scene, tent, dof_weight(far_coc, g.dof.w));
        }
        if (g.dof.z >= DOF_CHEAP_BELOW) {
            // Native resolve (event748): tent-filter RGBA, then max the
            // filtered coverage with current near CoC before squaring weight.
            let step = vec2<f32>(4.0) / vec2<f32>(textureDimensions(hdr_tex));
            var blurred = vec4<f32>(0.0);
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let weight = select(1.0, 2.0, x == 0) * select(1.0, 2.0, y == 0);
                    blurred += post_near(in.uv + vec2<f32>(f32(x), f32(y)) * step) * weight * 0.0625;
                }
            }
            let amount = min(max(blurred.a, near_coc) * 1.5, 1.0);
            c = mix(c, blurred.rgb, amount * amount);
        }
    }

    // ImageProcessFXCompositionLinearFS reads the scene from Studio's
    // R10G10B10A2_UNORM target (Laser Tag capture: 6014) as 4 e², with e =
    // sqrt(L × 0.25 × exposure) stored clamped to 1: the composited scene
    // never exceeds 4 / exposure (bloom_scene_sample applies the same).
    c = min(c, vec3<f32>(4.0 / max(g.params.y, 1e-4)));
    // ImageProcessFXCompositionLinearFS / ImageProcessBlurFXCompositionLinearFS:
    // add bloom to the resolved scene, blend 1/4-res BlurEffect (
    // weight = clamp(Size / 12, 0, 1)), then apply tone curve and colour correction.
    c += textureSampleLevel(bloom_tex, hdr_sampler, in.uv, 0.0).rgb * g.cc_tint.w / max(g.params.y, 1e-3);
    if (g.sky_rot.y > 0.0) {
        let blur_weight = clamp(g.sky_rot.y * (1.0 / 12.0), 0.0, 1.0);
        c = mix(c, post_blur(in.uv), blur_weight);
    }
    c = tonemap(c * g.params.y);

    // ColorCorrectionEffect (display space; legacy fs_post fallback — Contrast -> Brightness -> Saturation -> TintColor).
    if (g.cc.w > 0.5) {
        c = (c - vec3<f32>(0.5)) * (1.0 + g.cc.y) + vec3<f32>(0.5) + vec3<f32>(g.cc.x);
        let luma = dot(c, vec3<f32>(0.34, 0.55, 0.11));
        c = mix(vec3<f32>(luma), c, 1.0 + g.cc.z);
        c = c * g.cc_tint.rgb;
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

