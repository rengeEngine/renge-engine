// Ambient occlusion.

// Studio's screen-space ambient occlusion (SSAODepthDownFS, SSAOFS,
// SSAOBlurX/YFS, SSAOCompositFS; Studio measurements "Environment light and
// AO"), at half resolution; the result multiplies the HDR scene
// (SSAOApply). g.ssao: x, y half the projection diagonal, z near plane,
// w on.
@group(1) @binding(0) var ssao_depth_ms: texture_depth_multisampled_2d;
@group(1) @binding(1) var ssao_in: texture_2d<f32>;
@group(1) @binding(2) var ssao_scene: texture_2d<f32>;

/// AO depth from the reverse-Z depth buffer: view depth × 0.002 (sky 1).
fn ssao_lin(d: f32) -> f32 {
    if (d <= 0.0) {
        return 1.0;
    }
    return min(g.ssao.z / d * SSAO_DEPTH_SCALE, SSAO_DEPTH_MAX);
}

fn ssao_load(uv: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(ssao_in));
    let p = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    return textureLoad(ssao_in, p, 0);
}

struct SsaoDownOut {
    @location(0) depth: vec4<f32>,
    @location(1) scene: vec4<f32>,
};

// Full → half resolution: the nearest depth of each 2×2, plus the half-res
// encoded scene target (Studio event 358 RGBA8_UNORM, hardware linear filter).
@fragment
fn fs_ssao_down(in: PostOut) -> SsaoDownOut {
    let dims = vec2<i32>(textureDimensions(ssao_depth_ms)) - vec2<i32>(1);
    let p = vec2<i32>(in.pos.xy) * 2;
    var m = 1.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            m = min(m, ssao_lin(textureLoad(ssao_depth_ms, min(p + vec2<i32>(i, j), dims), 0)));
        }
    }
    var out: SsaoDownOut;
    out.depth = vec4<f32>(m, 0.0, 0.0, 1.0);
    out.scene = vec4<f32>(textureSampleLevel(ssao_scene, sky_sampler, in.uv, 0.0).rgb, 1.0);
    return out;
}

// Bound native draw390: view-space hemisphere visibility, four directions
// and seven radial samples, not a depth-only paired kernel.
fn ssao_point(uv: vec2<f32>) -> vec3<f32> {
    let d = ssao_load(uv).x / SSAO_DEPTH_SCALE;
    return vec3<f32>((uv.x - 0.5) * d / g.ssao.x,
        (0.5 - uv.y) * d / g.ssao.y, -d);
}
@fragment
fn fs_ssao(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(ssao_in));
    let texel = 1.0 / dims;
    let d = ssao_load(in.uv).x;
    if (d > 0.99 || g.ssao.w <= 0.0) { return vec4<f32>(1.0, d, 0.0, 1.0); }
    let p = ssao_point(in.uv);
    let right = ssao_point(in.uv + vec2<f32>(texel.x, 0.0)) - p;
    let left = p - ssao_point(in.uv - vec2<f32>(texel.x, 0.0));
    let down = ssao_point(in.uv + vec2<f32>(0.0, texel.y)) - p;
    let up = p - ssao_point(in.uv - vec2<f32>(0.0, texel.y));
    let dx = select(right, left, abs(left.z) < abs(right.z));
    let dy = select(down, up, abs(up.z) < abs(down.z));
    let normal = normalize(cross(dy, dx));
    // Studio 0.750 HbaoNormalBiasFS offsets only the hemisphere origin.
    // Two AO texels in view space at this depth (g.ssao.y = cot(fov/2)/2).
    // Keep the original depth for the bilateral blur and edge tests.
    let origin = p + normal * (2.0 * -p.z / (dims.y * g.ssao.y));
    let pixel = vec2<u32>(in.pos.xy);
    let jitter = fract(f32((pixel.y - pixel.x) & 3u) * 0.25)
        + fract(fract(dot(in.uv * 0.5, vec2<f32>(0.06711056, 0.00583715))) * 52.9829189) * 0.5;
    let radial = max(4.0 / max(dot(origin, origin), 1e-8), 21.0) * 0.125;
    var occlusion = 0.0;
    for (var direction = 0u; direction < 4u; direction += 1u) {
        let angle = (jitter - 0.25 + f32(direction)) * 1.57079632679;
        let axis = vec2<f32>(cos(angle), sin(angle)) * texel;
        for (var step = 0u; step < 7u; step += 1u) {
            let radius = max((jitter - 0.25 + f32(step)) * radial, f32(min(step + 1u, 2u)));
            let uv = clamp(in.uv + axis * radius, texel * 0.5, vec2<f32>(1.0) - texel * 0.5);
            let delta = ssao_point(uv) - origin;
            let len2 = dot(delta, delta);
            let cosine = dot(normal, delta) * inverseSqrt(max(len2, 1e-8));
            occlusion += max(1.0 - len2 * 0.0625, 0.0) * select(0.0, clamp(cosine, 0.0, 1.0), cosine > 0.18);
        }
    }
    return vec4<f32>(1.0 - min(occlusion * 0.04357143119, 1.0), d, 0.0, 1.0);
}

fn ssao_blur(uv: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(ssao_in));
    let c = ssao_load(uv);
    let th = clamp(c.y * SSAO_BLUR_DEPTH, SSAO_BLUR_DEPTH_MIN, SSAO_BLUR_DEPTH_MAX);
    var acc = 0.0;
    var ws = 0.0;
    for (var i = -3; i <= 3; i++) {
        let fi = f32(i);
        let s = ssao_load(uv + dir * texel * fi);
        let w = exp(-fi * fi * SSAO_BLUR_K) * select(0.0, 1.0, abs(s.y - c.y) < th);
        acc += s.x * w;
        ws += w;
    }
    return vec4<f32>(acc / max(ws, 1e-6), c.y, 0.0, 1.0);
}

@fragment
fn fs_ssao_blur_x(in: PostOut) -> @location(0) vec4<f32> {
    return ssao_blur(in.uv, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_ssao_blur_y(in: PostOut) -> @location(0) vec4<f32> {
    return ssao_blur(in.uv, vec2<f32>(0.0, 1.0));
}

// The occlusion at full resolution (SSAOCompositFS): the half-resolution
// value, or where its depth isn't this pixel's, the mean of the neighbours
// 2 pixels away that match; faded out by Lighting's linear fog; multiplies
// the sqrt-encoded R10G10B10A2 scene directly (blend Zero, Src).
// Native event 498 samples the half-resolution RGBA8_UNORM encoded scene
// (written by fs_ssao_down) with a single hardware linear tap.
@fragment
fn fs_ssao_apply(in: PostOut) -> @location(0) vec4<f32> {
    if (g.ssao.w < 0.5) { return vec4<f32>(1.0); }
    let full = vec2<f32>(textureDimensions(ssao_depth_ms));
    let dims = vec2<i32>(full) - vec2<i32>(1);
    let p = clamp(vec2<i32>(in.pos.xy), vec2<i32>(0), dims);
    var raw = textureLoad(ssao_depth_ms, p, 0);
    if (all(textureDimensions(ssao_in) == vec2<u32>(full))) {
        for (var sample = 1; sample < 4; sample++) {
            raw = min(raw, textureLoad(ssao_depth_ms, p, sample));
        }
    }
    let d = ssao_lin(raw);
    if (raw <= 0.0 || d > 0.99) {
        return vec4<f32>(1.0);
    }
    let o = 2.0 / full;
    let c = ssao_load(in.uv);
    let n0 = ssao_load(in.uv + vec2<f32>(o.x, 0.0));
    let n1 = ssao_load(in.uv - vec2<f32>(o.x, 0.0));
    let n2 = ssao_load(in.uv + vec2<f32>(0.0, o.y));
    let n3 = ssao_load(in.uv - vec2<f32>(0.0, o.y));
    let th = max(SSAO_UPSAMPLE_DEPTH, d * 0.02);
    let k0 = select(0.0, 1.0, abs(n0.y - d) < th);
    let k1 = select(0.0, 1.0, abs(n1.y - d) < th);
    let k2 = select(0.0, 1.0, abs(n2.y - d) < th);
    let k3 = select(0.0, 1.0, abs(n3.y - d) < th);
    let m = k0 + k1 + k2 + k3;
    let s = n0.x * k0 + n1.x * k1 + n2.x * k2 + n3.x * k3;
    var ao = c.x;
    if (any(textureDimensions(ssao_in) != vec2<u32>(full)) && abs(c.y - d) > th) {
        ao = select(1.0, s / m, m > 0.0);
    }
    if (all(textureDimensions(ssao_in) == vec2<u32>(full))) {
        // Native event498: blend linear AO with a four-texel gather mean.
        let hi = vec2<i32>(textureDimensions(ssao_in)) - 1;
        let gathered = (c.x + textureLoad(ssao_in, min(p + vec2<i32>(1,0), hi), 0).x
            + textureLoad(ssao_in, min(p + vec2<i32>(0,1), hi), 0).x
            + textureLoad(ssao_in, min(p + vec2<i32>(1,1), hi), 0).x) * 0.25;
        ao = c.x + (gathered - c.x) * 0.25;
    }
    // LinearizeDepthFS's y: Lighting's linear fog at the pixel (Params1.zw
    // = FogEnd, 1 / (FogEnd − FogStart)), the radial distance as Studio
    // estimates it.
    var y = 0.0;
    if (g.fog.z > 0.5 && raw > 0.0) {
        let uvc = in.uv - vec2<f32>(0.5);
        let dist = sqrt(dot(uvc, uvc) * 4.0 + 1.0) * (g.ssao.z / raw);
        y = fog_amount(dist);
    }
    let ao_scaled = mix(1.0, ao, clamp(g.ssao.w, 0.0, 1.0));
    let a = (1.0 - y) * max(ao_scaled, 0.5) + y;
    // Native draw498 operates on sqrt(scene * exposure / 4) and multiplies
    // the sqrt-encoded scene buffer directly by q.
    let encoded = textureSampleLevel(ssao_scene, sky_sampler, in.uv, 0.0).rgb;
    let visibility = max(a, 0.5);
    let q = max(vec3<f32>(visibility), visibility * (
        visibility * (visibility * (encoded * 2.0404 - 0.3324)
            + (encoded * -4.7951 + 0.6417)) + (encoded * 2.7552 + 0.6903)));
    return vec4<f32>(q, 1.0);
}


// Resolve the nearest covered sample, retaining reversed-Z for reconstruction.
@fragment
fn fs_glass_depth(in: PostOut) -> @location(0) f32 {
    let pixel = vec2<i32>(in.pos.xy);
    var z = 0.0;
    for (var i = 0; i < VIEWPORT_SAMPLES; i++) { z = max(z, textureLoad(ssao_depth_ms, pixel, i)); }
    return z;
}

