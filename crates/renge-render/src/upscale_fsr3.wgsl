// AMD FidelityFX Super Resolution 3.1 (upscaler), ported to WGSL from the
// FidelityFX SDK 1.1.4. Exposure is fixed at 1: it is given a finished picture.
//
// This file is part of the FidelityFX SDK.
//
// Copyright (C) 2024 Advanced Micro Devices, Inc.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files(the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and /or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions :
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

struct Params {
    size: vec4<f32>,     // render size, upscaled size
    jitter: vec4<f32>,   // this frame's, the last frame's
    look: vec4<f32>,     // x frame index (0 = reset), y sharpness, z jitter sequence length, w studs to metres
    depth: vec4<f32>,    // x how much a see-through change counts, y the near plane,
                         // z how much nearer (a share) and w how much faster (pixels) something gone was
    depth_was: vec4<f32>, // how far away a still point was, from its place on the screen and its distance
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var r_color: texture_2d<f32>;
@group(0) @binding(3) var r_depth: texture_depth_2d;
@group(0) @binding(4) var r_motion: texture_2d<f32>;
@group(0) @binding(5) var<storage, read_write> rw_prev_depth: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read> r_prev_depth: array<u32>;
@group(0) @binding(7) var r_dilated_motion: texture_2d<f32>;
@group(0) @binding(8) var r_dilated_depth: texture_2d<f32>;
@group(0) @binding(9) var r_farthest: texture_2d<f32>;
@group(0) @binding(10) var r_luma: texture_2d<f32>;
@group(0) @binding(11) var r_luma_was: texture_2d<f32>;
@group(0) @binding(12) var r_farthest_mip: texture_2d<f32>;
@group(0) @binding(13) var r_pyramid: texture_2d<f32>;
@group(0) @binding(14) var r_pyramid_above: texture_2d<f32>;
@group(0) @binding(15) var r_shading: texture_2d<f32>;
@group(0) @binding(16) var r_accumulation: texture_2d<f32>;
@group(0) @binding(17) var r_masks: texture_2d<f32>;
@group(0) @binding(18) var r_locks: texture_2d<f32>;
@group(0) @binding(19) var r_luma_history: texture_2d<f32>;
@group(0) @binding(20) var r_instability: texture_2d<f32>;
@group(0) @binding(21) var r_history: texture_2d<f32>;
@group(0) @binding(22) var r_upscaled: texture_2d<f32>;
@group(0) @binding(23) var r_see_through: texture_2d<f32>;
@group(0) @binding(24) var r_opaque: texture_2d<f32>;
@group(0) @binding(25) var r_scene: texture_2d<f32>;
@group(0) @binding(26) var r_see_through_was: texture_2d<f32>;
@group(0) @binding(27) var r_motion_was: texture_2d<f32>;
@group(0) @binding(28) var r_depth_was: texture_2d<f32>;

const EPSILON: f32 = 6.10e-05;
const FP16_MAX: f32 = 65504.0;
const FP32_MAX: f32 = 3.402823e+38;
const FP32_MIN: f32 = 1.175495e-38;
const WEIGHT_MIN: f32 = 6.10e-04;
const LANCZOS_PER_FRAME: f32 = 0.74 / 16.0;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn render_size() -> vec2<i32> { return vec2<i32>(p.size.xy); }
fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn on(b: bool) -> f32 { return select(0.0, 1.0, b); }
fn velocity_4k(m: vec2<f32>) -> f32 { return length(m * vec2<f32>(3840.0, 2160.0)); }
fn depth_mv_threshold(metres: f32) -> f32 { return mix(0.25, 0.75, sat(metres / 100.0)); }
// (reverse-Z without a far end: the sky is 0)
fn view_depth(d: f32) -> f32 { return p.depth.y / max(d, 1e-7); }
fn metres(d: f32) -> f32 { return view_depth(d) * p.look.w; }
fn on_screen(i: vec2<i32>, size: vec2<i32>) -> bool { return all(i >= vec2<i32>(0)) && all(i < size); }
fn clamp_load(i: vec2<i32>, size: vec2<i32>) -> vec2<i32> { return clamp(i, vec2<i32>(0), size - 1); }
fn inside(uv: vec2<f32>) -> bool { return all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)); }
fn clamp_uv(uv: vec2<f32>, size: vec2<f32>) -> vec2<f32> {
    return clamp(uv * size, vec2<f32>(0.5), size - 0.5) / size;
}
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn min_by_max(a: f32, b: f32, on_zero: f32) -> f32 {
    let m = max(a, b);
    return select(on_zero, min(a, b) / m, m != 0.0);
}
fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.25 * c.r + 0.5 * c.g + 0.25 * c.b, 0.5 * c.r - 0.5 * c.b, -0.25 * c.r + 0.5 * c.g - 0.25 * c.b);
}
fn to_rgb(c: vec3<f32>) -> vec3<f32> { return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z); }
fn hr_from_lr(i: vec2<i32>) -> vec2<i32> {
    return vec2<i32>(floor((vec2<f32>(i) + 0.5 - p.jitter.xy) / p.size.xy * p.size.zw));
}
// Lanczos 2 for three squared distances.
fn lanczos_row(far: vec3<f32>, spread: f32) -> vec3<f32> {
    let x2 = min(far * spread, vec3<f32>(4.0));
    let a = 0.4 * x2 - 1.0;
    let b = 0.25 * x2 - 1.0;
    return ((25.0 / 16.0) * a * a - (25.0 / 16.0 - 1.0)) * (b * b);
}

struct Bilinear { base: vec2<i32>, w: vec4<f32> };
fn bilinear(uv: vec2<f32>) -> Bilinear {
    let at = uv * p.size.xy - 0.5;
    let f = fract(at);
    return Bilinear(vec2<i32>(floor(at)), vec4<f32>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y));
}

// ------------------------------------------------------------ what is see-through

// (ours: the "transparency and composition" mask, from what glass, water and
// effects changed in the scene. They have no movement of their own.)
@fragment
fn fs_see_through(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pos.xy);
    let d = abs(textureLoad(r_scene, i, 0).rgb - textureLoad(r_opaque, i, 0).rgb);
    return vec4<f32>(sat(max(d.r, max(d.g, d.b)) * p.depth.x), 0.0, 0.0, 0.0);
}

// ------------------------------------------------------------ prepare inputs

struct Inputs {
    @location(0) motion: vec4<f32>,
    @location(1) depth: vec4<f32>,
    @location(2) farthest: vec4<f32>,
    @location(3) luma: vec4<f32>,
};

fn nearer(found: vec4<f32>, i: vec2<i32>, by: vec2<i32>) -> vec4<f32> {
    // (past the edge the pixel at the edge is read again)
    let d = textureLoad(r_depth, clamp_load(i + by, render_size()), 0);
    return select(found, vec4<f32>(d, min(found.y, d), vec2<f32>(by)), d > found.x);
}

@fragment
fn fs_inputs(@builtin(position) pos: vec4<f32>) -> Inputs {
    let i = vec2<i32>(pos.xy);
    // (x the nearest, y the farthest passed on the way, zw where the nearest is)
    var found = vec4<f32>(textureLoad(r_depth, i, 0));
    found = vec4<f32>(found.xy, 0.0, 0.0);
    found = nearer(found, i, vec2<i32>(1, 0));
    found = nearer(found, i, vec2<i32>(0, 1));
    found = nearer(found, i, vec2<i32>(0, -1));
    found = nearer(found, i, vec2<i32>(-1, 0));
    found = nearer(found, i, vec2<i32>(-1, 1));
    found = nearer(found, i, vec2<i32>(1, 1));
    found = nearer(found, i, vec2<i32>(-1, -1));
    found = nearer(found, i, vec2<i32>(1, -1));
    let nearest = found.x;
    let farthest = found.y;
    let at = i + vec2<i32>(found.zw);
    let motion = textureLoad(r_motion, at, 0).xy;

    // reconstruct the previous frame's nearest depth
    let near_m = min(metres(nearest), FP16_MAX);
    let m = motion * on(velocity_4k(motion) > depth_mv_threshold(near_m));
    let b = bilinear((vec2<f32>(i) + 0.5) / p.size.xy + m);
    for (var n = 0; n < 4; n++) {
        if (b.w[n] > WEIGHT_MIN) {
            let to = b.base + vec2<i32>(n & 1, n >> 1u);
            if (on_screen(to, render_size())) {
                atomicMax(&rw_prev_depth[to.y * render_size().x + to.x], bitcast<u32>(nearest));
            }
        }
    }
    var o: Inputs;
    o.motion = vec4<f32>(motion, 0.0, 0.0);
    o.depth = vec4<f32>(nearest, 0.0, 0.0, 0.0);
    o.farthest = vec4<f32>(min(metres(farthest), FP16_MAX), 0.0, 0.0, 0.0);
    o.luma = vec4<f32>(luma(max(textureLoad(r_color, i, 0).rgb, vec3<f32>(0.0))), 0.0, 0.0, 0.0);
    return o;
}

// ------------------------------------------------------------ pyramids

struct Halves {
    @location(0) change: vec4<f32>,
    @location(1) farthest: vec4<f32>,
};

// The luma around, smallest to largest.
fn cross(t: texture_2d<f32>, at: vec2<i32>) -> array<f32, 5> {
    let size = render_size();
    let least = vec2<f32>(EPSILON);
    let a = max(vec2<f32>(textureLoad(t, clamp_load(at + vec2<i32>(-1, 0), size), 0).r, textureLoad(t, clamp_load(at + vec2<i32>(1, 0), size), 0).r), least);
    let b = max(vec2<f32>(textureLoad(t, clamp_load(at + vec2<i32>(0, -1), size), 0).r, textureLoad(t, clamp_load(at + vec2<i32>(0, 1), size), 0).r), least);
    let m = max(textureLoad(t, clamp_load(at, size), 0).r, EPSILON);
    let a0 = min(a.x, a.y);
    let a1 = max(a.x, a.y);
    let b0 = min(b.x, b.y);
    let b1 = max(b.x, b.y);
    let first = min(a0, b0);
    let last = max(a1, b1);
    let p0 = max(a0, b0);
    let p1 = min(a1, b1);
    let q0 = min(p0, p1);
    let q1 = max(p0, p1);
    // (the middle one, put in its place)
    return array<f32, 5>(min(first, m), clamp(m, first, q0), clamp(m, q0, q1), clamp(m, q1, last), max(last, m));
}

fn luma_difference(i: vec2<i32>) -> f32 {
    let motion = textureLoad(r_dilated_motion, i, 0).xy;
    let uv = (vec2<f32>(i) + 0.5) / p.size.xy;
    let was = uv + p.jitter.zw / p.size.xy + motion;
    if (!inside(was)) { return 0.0; }
    var s0 = cross(r_luma, vec2<i32>(floor(uv * p.size.xy + p.jitter.xy)));
    var s1 = cross(r_luma_was, vec2<i32>(floor(was * p.size.xy)));
    var least = FP16_MAX - 1.0;
    var a = 0;
    var b = 0;
    if (min(s0[4], s1[4]) > FP32_MIN) {
        for (var n = 0; n < 5; n++) {
            let x = s0[a];
            let y = s1[b];
            if (abs(x - y) <= EPSILON) { return 0.0; }
            let diff = sign(x - y) * (1.0 - min(x, y) / max(x, y));
            least = select(least, diff, abs(diff) < abs(least));
            let less = x < y;
            a += select(0, 1, less);
            b += select(1, 0, less);
        }
    }
    return least * on(least < FP16_MAX - 1.0);
}

@fragment
fn fs_halves(@builtin(position) pos: vec4<f32>) -> Halves {
    let base = vec2<i32>(pos.xy) * 2;
    var change = vec2<f32>(0.0);
    var far = 0.0;
    for (var n = 0; n < 4; n++) {
        let i = clamp_load(base + vec2<i32>(n & 1, n >> 1u), render_size());
        let d = luma_difference(i);
        change += vec2<f32>(d, sign(d)) * 0.25;
        far += textureLoad(r_farthest, i, 0).r * 0.25;
    }
    return Halves(vec4<f32>(change, 0.0, 0.0), vec4<f32>(far, 0.0, 0.0, 0.0));
}

@fragment
fn fs_smaller(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let base = vec2<i32>(pos.xy) * 2;
    let size = vec2<i32>(textureDimensions(r_pyramid_above));
    var sum = vec4<f32>(0.0);
    for (var n = 0; n < 4; n++) {
        sum += textureLoad(r_pyramid_above, clamp_load(base + vec2<i32>(n & 1, n >> 1u), size), 0);
    }
    return sum * 0.25;
}

@fragment
fn fs_shading(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let half_size = floor(p.size.xy * 0.5);
    let uv = clamp_uv(floor(pos.xy) / half_size + 0.5 / half_size + p.jitter.xy / p.size.xy, half_size);
    var change = 0.0;
    for (var mip = 0; mip < 3; mip++) {
        let s = textureSampleLevel(r_pyramid, linear_clamp, uv, f32(mip)).xy;
        change = max(change, abs(s.x * s.y));
    }
    return vec4<f32>(sat(change), 0.0, 0.0, 0.0);
}

// ------------------------------------------------------------ prepare reactivity

fn disocclusion(uv: vec2<f32>, motion_in: vec2<f32>, current: f32) -> f32 {
    let near_m = min(current * p.look.w, FP16_MAX);
    let motion = motion_in * on(velocity_4k(motion_in) > depth_mv_threshold(near_m));
    let b = bilinear(uv + motion);
    var hidden = 0.0;
    var weight = 0.0;
    var maybe = true;
    for (var n = 0; n < 4 && maybe; n++) {
        let i = clamp_load(b.base + vec2<i32>(n & 1, n >> 1u), render_size());
        let w = b.w[n];
        if (w > WEIGHT_MIN) {
            let was = view_depth(bitcast<f32>(r_prev_depth[i.y * render_size().x + i.x]));
            let diff = current - was;
            maybe = maybe && diff > FP32_MIN;
            if (maybe) {
                let need = 1.37e-05 * length(p.size.xy * 0.5) * max(current, was);
                hidden += sat(need / diff) * w;
                weight += w;
            }
        }
    }
    return select(0.0, sat(1.0 - hidden / max(weight, 1e-6)), maybe && weight > 0.0);
}

// (ours) 1 where something else was in front in the last frame, and moved
// differently. FSR only knows of what can still be seen: a leg that went behind
// the other one would leave its outline on the floor.
fn gone(uv: vec2<f32>, motion: vec2<f32>, current: f32) -> f32 {
    let there = uv + motion;
    if (!inside(there)) { return 0.0; }
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let still = min(current, 1e6) * dot(p.depth_was.xyw, vec3<f32>(ndc, 1.0)) + p.depth_was.z;
    let near = p.depth.y / max(still * (1.0 - p.depth.z), 1e-4);
    let i = vec2<i32>(floor(there * p.size.xy - 0.5));
    return max(max(gone_at(i, motion, near), gone_at(i + vec2<i32>(1, 0), motion, near)),
        max(gone_at(i + vec2<i32>(0, 1), motion, near), gone_at(i + vec2<i32>(1, 1), motion, near)));
}

fn gone_at(i: vec2<i32>, motion: vec2<f32>, near: f32) -> f32 {
    let j = clamp_load(i, render_size());
    let apart = length((textureLoad(r_motion_was, j, 0).xy - motion) * p.size.xy);
    return sat(apart / p.depth.w - 1.0) * on(textureLoad(r_depth_was, j, 0).r > near);
}

fn motion_divergence(uv: vec2<f32>, motion: vec2<f32>, current: f32) -> f32 {
    let i = vec2<i32>((uv + motion) * p.size.xy);
    let there = on(on_screen(i, render_size()));
    let j = clamp_load(i, render_size());
    let d = textureLoad(r_dilated_depth, j, 0).r * there;
    let v = velocity_4k(textureLoad(r_dilated_motion, j, 0).xy * there);
    let mine = velocity_4k(motion);
    let near = min_by_max(metres(d), metres(current), 0.0);
    return (1.0 - sat(v / max(mine, 1e-6))) * near * sat(mine / 10.0);
}

// 1 or less where the middle of 3x3 pixels is brighter or darker than all that
// differ from it, and not part of a 2x2 block: a line thinner than two pixels.
fn thin_feature(i: vec2<i32>) -> f32 {
    let size = p.size.xy;
    let ul = textureGather(0, r_luma, linear_clamp, vec2<f32>(i) / size);
    let dr = textureGather(0, r_luma, linear_clamp, vec2<f32>(i + 1) / size);
    let ur = textureLoad(r_luma, clamp_load(i + vec2<i32>(1, -1), render_size()), 0).r;
    let dl = textureLoad(r_luma, clamp_load(i + vec2<i32>(-1, 1), render_size()), 0).r;
    let mid = ul.y;
    let above = vec4<f32>(ul.w, ul.z, ur, ul.x); // the row above, then left
    let below = vec4<f32>(dr.z, dl, dr.x, dr.y); // right, then the row below
    let least = min(above, below);
    let most = max(above, below);
    let lo = min(mid, min(min(least.x, least.y), min(least.z, least.w)));
    let hi = max(mid, max(max(most.x, most.y), max(most.z, most.w)));
    let like_a = abs(above - mid) < vec4<f32>(0.9 * (hi - lo));
    let like_b = abs(below - mid) < vec4<f32>(0.9 * (hi - lo));
    let other_lo = min(select(above, vec4<f32>(FP32_MAX), like_a), select(below, vec4<f32>(FP32_MAX), like_b));
    let other_hi = max(select(above, vec4<f32>(0.0), like_a), select(below, vec4<f32>(0.0), like_b));
    let ridge = mid > max(max(other_hi.x, other_hi.y), max(other_hi.z, other_hi.w))
        || mid < min(min(other_lo.x, other_lo.y), min(other_lo.z, other_lo.w));
    let block = (like_a.x && like_a.y && like_a.w) || (like_a.y && like_a.z && like_b.x)
        || (like_a.w && like_b.y && like_b.z) || (like_b.x && like_b.z && like_b.w);
    return select(0.0, 1.0 - lo / hi, ridge && !block);
}

// (ours) The most see-through of the pixels around.
fn most_see_through(t: texture_2d<f32>, uv: vec2<f32>) -> f32 {
    let o = 0.5 / p.size.xy;
    let c = max(textureGather(0, t, linear_clamp, uv - o), textureGather(0, t, linear_clamp, uv + o));
    return max(max(c.x, c.y), max(c.z, c.w));
}

struct Reactivity {
    @location(0) masks: vec4<f32>,   // reactive, disocclusion, shading change, accumulation
    @location(1) accumulation: vec4<f32>,
    @location(2) locks: vec4<f32>,
};

@fragment
fn fs_reactivity(@builtin(position) pos: vec4<f32>) -> Reactivity {
    let i = vec2<i32>(pos.xy);
    let uv = pos.xy / p.size.xy;
    let motion = textureLoad(r_dilated_motion, i, 0).xy;
    let d = textureLoad(r_dilated_depth, i, 0).r;
    let half_size = floor(p.size.xy * 0.5);
    let change = sat(textureSampleLevel(r_shading, linear_clamp, clamp_uv(uv - p.jitter.xy / p.size.xy, half_size), 0.0).r);
    // (ours: where something see-through came or went, what was there is
    // forgotten. FSR would take a pane's edge that passed by for a thin line
    // that flickers, and keep it.)
    let clear_now = most_see_through(r_see_through, uv);
    let clear_was = most_see_through(r_see_through_was, clamp_uv(uv + motion, p.size.xy));
    let far = view_depth(d);
    let hidden = max(max(disocclusion(uv, motion, far), gone(uv, motion, far)), abs(clear_now - clear_was));
    let reactive = max(motion_divergence(uv, motion, d), max(textureLoad(r_see_through, i, 0).r, clear_was));

    var gathered = 0.0;
    let was = uv + motion;
    if (inside(was)) {
        gathered = sat(textureSampleLevel(r_accumulation, linear_clamp, clamp_uv(was, p.size.xy), 0.0).r);
    }
    gathered = mix(gathered, 0.0, change);
    gathered = mix(gathered, min(-0.333, gathered), hidden);
    gathered *= on(round(gathered * 100.0) > 1.0);
    let lock = thin_feature(i);
    var o: Reactivity;
    o.masks = vec4<f32>(reactive, hidden, change, gathered);
    o.accumulation = vec4<f32>(sat(gathered + 0.333), 0.0, 0.0, 0.0);
    o.locks = vec4<f32>(select(0.0, lock, lock > 0.01), 0.0, 0.0, 0.0);
    return o;
}

// ------------------------------------------------------------ luma instability

struct Instability {
    @location(0) history: vec4<f32>,
    @location(1) factor: vec4<f32>,
};

@fragment
fn fs_instability(@builtin(position) pos: vec4<f32>) -> Instability {
    let i = vec2<i32>(pos.xy);
    let motion = textureLoad(r_dilated_motion, i, 0).xy;
    let uv = pos.xy / p.size.xy;
    let now_uv = clamp_uv(uv + p.jitter.xy / p.size.xy, p.size.xy);
    let was_uv = uv + p.jitter.zw / p.size.xy + motion;
    var o: Instability;
    if (!inside(was_uv)) { return o; }
    let masks = clamp(textureSampleLevel(r_masks, linear_clamp, now_uv, 0.0), vec4<f32>(0.0), vec4<f32>(1.0));
    if (masks.w <= 0.9) { return o; }
    let now = textureSampleLevel(r_luma, linear_clamp, now_uv, 0.0).r;
    let h = textureSampleLevel(r_luma_history, linear_clamp, clamp_uv(was_uv, p.size.xy), 0.0);
    let diff0 = now - h.x;
    let same0 = min_by_max(now, h.x, 1.0);
    var most = same0;
    var unstable = 0.0;
    if (same0 < 1.0) {
        for (var n = 1; n < 4; n++) {
            if (sign(diff0) == sign(now - h[n])) {
                most = max(most, min_by_max(now, h[n], 0.0));
            }
        }
        unstable = on(most > same0);
    }
    o.history = vec4<f32>(now, h.xyz);
    unstable *= on(o.history.w != 0.0);
    unstable *= (1.0 - sat(velocity_4k(motion) / 20.0)) * (1.0 - masks.y) * (1.0 - masks.x) * (1.0 - masks.z);
    o.factor = vec4<f32>(unstable, 0.0, 0.0, 0.0);
    return o;
}

// ------------------------------------------------------------ accumulate

// (AMD's reads 4x4 pixels one by one. Lanczos 2 and Catmull-Rom are all but the
// same curve, and that one takes five filtered reads; the corners weigh next
// to nothing.)
fn history(uv: vec2<f32>) -> vec4<f32> {
    let size = p.size.zw;
    let at = clamp(uv * size, vec2<f32>(0.5), size - 0.5);
    let mid = floor(at - 0.5) + 0.5;
    let f = at - mid;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let p0 = (mid - 1.0) / size;
    let p3 = (mid + 2.0) / size;
    let p12 = (mid + w2 / w12) / size;
    let c = textureSampleLevel(r_history, linear_clamp, p12, 0.0);
    let l = textureSampleLevel(r_history, linear_clamp, vec2<f32>(p0.x, p12.y), 0.0);
    let r = textureSampleLevel(r_history, linear_clamp, vec2<f32>(p3.x, p12.y), 0.0);
    let t = textureSampleLevel(r_history, linear_clamp, vec2<f32>(p12.x, p0.y), 0.0);
    let b = textureSampleLevel(r_history, linear_clamp, vec2<f32>(p12.x, p3.y), 0.0);
    let w = vec4<f32>(w0.x * w12.y, w3.x * w12.y, w12.x * w0.y, w12.x * w3.y);
    let wc = w12.x * w12.y;
    let sum = (c * wc + l * w.x + r * w.y + t * w.z + b * w.w) / (wc + w.x + w.y + w.z + w.w);
    return max(sum, vec4<f32>(0.0));
}

@fragment
fn fs_accumulate(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let hr = vec2<i32>(pos.xy);
    let hr_uv = pos.xy / p.size.zw;
    let lr_uv = hr_uv + p.jitter.xy / p.size.xy;
    let lr_hw = clamp_uv(lr_uv, p.size.xy);
    let motion = textureLoad(r_dilated_motion, clamp_load(vec2<i32>(hr_uv * p.size.xy), render_size()), 0).xy;
    let velocity = velocity_4k(motion);
    let was_uv = hr_uv + motion;
    let exists = inside(was_uv);
    let is_new = !exists || p.look.x == 0.0;
    let instability = textureSampleLevel(r_instability, linear_clamp, clamp_uv(hr_uv, p.size.xy), 0.0).r;
    let far_m = textureSampleLevel(r_farthest_mip, linear_clamp, clamp_uv(lr_uv, floor(p.size.xy * 0.5)), 0.0).r;
    let masks = clamp(textureSampleLevel(r_masks, linear_clamp, lr_hw, 0.0), vec4<f32>(0.0), vec4<f32>(1.0));
    let reactive = masks.x;
    let hidden = masks.y;
    let change = masks.z;
    let gathered = masks.w * on(round(masks.w * 100.0) > 1.0);

    var old = vec3<f32>(0.0);
    var lock = 0.0;
    if (!is_new) {
        let h = history(was_uv);
        old = to_ycocg(h.rgb);
        lock = h.w;
    }

    // locks
    let shorter = max(sat(change), max(reactive, hidden));
    lock = max(0.0, lock - shorter * 2.0);
    let lock_now = sat(sat(lock - 1.0) * (2.0 - 1.0));
    // (the new lock of the render pixel that lands here)
    var fresh = 0.0;
    let guess = vec2<i32>(floor(pos.xy / p.size.zw * p.size.xy + p.jitter.xy));
    if (on_screen(guess, render_size()) && all(hr_from_lr(guess) == hr)) {
        fresh = textureLoad(r_locks, guess, 0).r * (1.0 - reactive);
    }
    lock = max(0.0, min(lock + fresh, 2.0));
    lock = max(0.0, lock - (0.1 / p.look.z) * (1.0 - shorter));
    lock *= on(inside(hr_uv - motion));

    var old_weight = min(gathered, mix(gathered, 0.15, sat(max(0.0, velocity / 0.5))));

    // upsample
    let scale = p.size.xy / p.size.zw;
    let src = pos.xy * scale;
    let src_i = vec2<i32>(floor(src));
    let unjittered = vec2<f32>(src_i) + 0.5 - p.jitter.xy;
    let base = unjittered - src;
    let flip = unjittered > src;
    let first = gathered == 0.0;
    let bias_max = min(1.99, 1.0 + (1.0 / scale.x - 1.0));
    let bias_min = max(1.0, (1.0 + bias_max) * 0.3);
    let bias = mix(bias_min, bias_max, min(1.0 - hidden * 0.5, min(1.0 - change, sat(old_weight * 5.0))));
    // (which of the four rows and columns around are read, and how near they are)
    let step = select(vec2<i32>(1), vec2<i32>(-1), flip);
    let start = src_i + select(vec2<i32>(-1), vec2<i32>(1), flip);
    let near = vec3<f32>(-1.0, 0.0, 1.0);
    let off_x = base.x + near * f32(step.x);
    let off_y = base.y + near * f32(step.y);
    let far_x = off_x * off_x;
    let far_y = off_y * off_y;
    let ends = render_size() - 1;
    let xs = start.x + vec3<i32>(0, 1, 2) * step.x;
    let ys = start.y + vec3<i32>(0, 1, 2) * step.y;
    let see_x = select(vec3<f32>(0.0), vec3<f32>(1.0), xs >= vec3<i32>(0) & xs <= vec3<i32>(ends.x));
    let see_y = select(vec3<f32>(0.0), vec3<f32>(1.0), ys >= vec3<i32>(0) & ys <= vec3<i32>(ends.y));
    let bell_x = exp(-2.3 * far_x) * see_x;
    let bell_y = exp(-2.3 * far_y) * see_y;
    let in_x = clamp(xs, vec3<i32>(0), vec3<i32>(ends.x));
    let in_y = clamp(ys, vec3<i32>(0), vec3<i32>(ends.y));
    // (written out: loops over arrays are slow on Apple's chips)
    let spread = bias * bias;
    let wa = lanczos_row(far_x + far_y.x, spread) * see_x * see_y.x;
    let wb = lanczos_row(far_x + far_y.y, spread) * see_x * see_y.y;
    let wc = lanczos_row(far_x + far_y.z, spread) * see_x * see_y.z;
    let c00 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.x, in_y.x), 0).rgb);
    let c01 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.y, in_y.x), 0).rgb);
    let c02 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.z, in_y.x), 0).rgb);
    let c10 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.x, in_y.y), 0).rgb);
    let c11 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.y, in_y.y), 0).rgb);
    let c12 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.z, in_y.y), 0).rgb);
    let c20 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.x, in_y.z), 0).rgb);
    let c21 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.y, in_y.z), 0).rgb);
    let c22 = to_ycocg(textureLoad(r_color, vec2<i32>(in_x.z, in_y.z), 0).rgb);
    let color_sum = c00 * wa.x + c01 * wa.y + c02 * wa.z + c10 * wb.x + c11 * wb.y + c12 * wb.z + c20 * wc.x + c21 * wc.y + c22 * wc.z;
    let weight_sum = dot(wa + wb + wc, vec3<f32>(1.0));
    let row0 = c00 * bell_x.x + c01 * bell_x.y + c02 * bell_x.z;
    let sq0 = c00 * c00 * bell_x.x + c01 * c01 * bell_x.y + c02 * c02 * bell_x.z;
    let row1 = c10 * bell_x.x + c11 * bell_x.y + c12 * bell_x.z;
    let sq1 = c10 * c10 * bell_x.x + c11 * c11 * bell_x.y + c12 * c12 * bell_x.z;
    let row2 = c20 * bell_x.x + c21 * bell_x.y + c22 * bell_x.z;
    let sq2 = c20 * c20 * bell_x.x + c21 * c21 * bell_x.y + c22 * c22 * bell_x.z;
    var mean = row0 * bell_y.x + row1 * bell_y.y + row2 * bell_y.z;
    let square = sq0 * bell_y.x + sq1 * bell_y.y + sq2 * bell_y.z;
    var box_weight = (bell_x.x + bell_x.y + bell_x.z) * (bell_y.x + bell_y.y + bell_y.z);
    let lo = min(min(min(min(c00, c01), min(c02, c10)), min(min(c11, c12), min(c20, c21))), c22);
    let hi = max(max(max(max(c00, c01), max(c02, c10)), max(max(c11, c12), max(c20, c21))), c22);
    var color = color_sum;
    var weight = weight_sum;
    box_weight = select(1.0, box_weight, abs(box_weight) > FP32_MIN);
    mean /= box_weight;
    let dev = sqrt(abs(square / box_weight - mean * mean));
    weight *= on(weight > EPSILON);
    if (weight > EPSILON) {
        color = clamp(color / weight, lo, hi);
        weight *= LANCZOS_PER_FRAME;
    }
    if (first) {
        color = mean;
        weight = 1.0;
        old_weight = 0.0;
    }

    // rectify the history
    let looser = max(sat(velocity / 20.0), max(sat(0.75 - far_m / 20.0), max(1.0 - gathered, max(sqrt(reactive), change))));
    let box = dev * vec3<f32>(1.7, 1.0, 1.0) * mix(3.0, 1.0, looser);
    let away = (old - mean) / max(box, vec3<f32>(1.193e-7));
    if (length(away) > 1.0) {
        let clipped = normalize(away) * box + mean;
        old = mix(clipped, old, sat(max(instability, lock_now) * gathered * (1.0 - hidden)));
    }

    // accumulate
    old_weight *= on(old_weight > EPSILON);
    old_weight = max(EPSILON, old_weight + weight);
    let result = to_rgb(mix(old, color, sat(weight / old_weight)));
    return vec4<f32>(max(result, vec3<f32>(0.0)), lock);
}

// ------------------------------------------------------------ RCAS

fn rcas_load(i: vec2<i32>) -> vec3<f32> {
    return textureLoad(r_upscaled, clamp_load(i, vec2<i32>(p.size.zw)), 0).rgb;
}

@fragment
fn fs_rcas(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pos.xy);
    let b = rcas_load(i + vec2<i32>(0, -1));
    let d = rcas_load(i + vec2<i32>(-1, 0));
    let e = rcas_load(i);
    let f = rcas_load(i + vec2<i32>(1, 0));
    let h = rcas_load(i + vec2<i32>(0, 1));
    let half2 = vec3<f32>(0.5, 1.0, 0.5);
    let bl = dot(b, half2);
    let dl = dot(d, half2);
    let el = dot(e, half2);
    let fl = dot(f, half2);
    let hl = dot(h, half2);
    var nz = 0.25 * (bl + dl + fl + hl) - el;
    nz = sat(abs(nz) / max(max(max(max(bl, dl), el), max(fl, hl)) - min(min(min(bl, dl), el), min(fl, hl)), 1e-6));
    nz = -0.5 * nz + 1.0;
    let mn = min(min(b, d), min(f, h));
    let mx = max(max(b, d), max(f, h));
    let hit_min = mn / max(4.0 * mx, vec3<f32>(1e-6));
    let hit_max = (1.0 - mx) / min(4.0 * mn - 4.0, vec3<f32>(-1e-6));
    let lobes = max(-hit_min, hit_max);
    let lobe = max(-(0.25 - 1.0 / 16.0), min(max(lobes.x, max(lobes.y, lobes.z)), 0.0)) * exp2(-(2.0 - 2.0 * p.look.y)) * nz;
    let c = clamp((lobe * (b + d + h + f) + e) / (4.0 * lobe + 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308)), 1.0);
}
