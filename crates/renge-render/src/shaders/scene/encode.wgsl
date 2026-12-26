// How the scene's colours are stored, and the parts' entry points.

// Studio's scene buffer holds e = sqrt(clamp(L x 0.25 x exposure)) in
// R10G10B10A2_UNORM (the composite decodes 4 e^2), so opaque draws, decals,
// and see-through parts render directly into one MSAA scene target and blend
// in Studio's square-root encoding without separate encode/decode passes.
// Linear callers (env probes, ViewportFrames) use fs_part with ENC_OUT = false.
var<private> ENC_OUT: bool = false;
var<private> DITHER_OUT: bool = false;
var<private> FRAG_XY: vec2<f32> = vec2<f32>(0.0);
// 0 = ordinary premultiplied/encoded output, 1 = alpha-to-coverage opaque cutout
// (MSAA: un-premultiplied RGB + raw alpha), 2 = hard alpha-test (1x MSAA / probe).
var<private> CUTOUT_OUT: u32 = 0u;

fn see_k() -> f32 {
    return 0.25 * max(g.params.y, 1e-4);
}

/// ±0.5 LSB interleaved gradient noise dither for 10-bit sqrt scene quantization.
fn ign_dither(xy: vec2<f32>) -> f32 {
    let n = fract(52.9829189 * fract(dot(xy, vec2<f32>(0.06711056, 0.00583715))));
    return (n - 0.5) * (1.0 / 1024.0);
}

/// Linear light -> Studio's R10G10B10A2 sqrt scene encoding.
fn scene_enc(c: vec3<f32>) -> vec3<f32> {
    var v = max(c, vec3<f32>(0.0)) * see_k();
    if (g.params.z < -0.5) {
        // The film-like curve: what is too bright to store keeps its colour.
        v /= max(max(v.r, max(v.g, v.b)), 1.0);
    }
    let e = sqrt(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)));
    if (DITHER_OUT) {
        return clamp(e + vec3<f32>(ign_dither(FRAG_XY)), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return e;
}

/// Studio's R10G10B10A2 sqrt scene encoding -> linear light.
fn scene_dec(e: vec3<f32>) -> vec3<f32> {
    return (e * e) / see_k();
}

/// A part fragment: colour c (linear, not premultiplied) weighted by w,
/// alpha a; premultiplied, linear or (fs_part_enc) sqrt-encoded.
fn see_out(c: vec3<f32>, w: f32, a: f32) -> vec4<f32> {
    if (CUTOUT_OUT == 1u) {
        if (a <= 0.004) {
            discard;
        }
        return vec4<f32>(c, a);
    }
    if (CUTOUT_OUT == 2u) {
        if (a < 0.5) {
            discard;
        }
        return vec4<f32>(c, 1.0);
    }
    if (ENC_OUT) {
        return vec4<f32>(scene_enc(c) * w, a);
    }
    return vec4<f32>(c * w, a);
}

@fragment
fn fs_part(in: PartOut) -> @location(0) vec4<f32> {
    return part_shade(in);
}

@fragment
fn fs_part_enc(in: PartOut) -> @location(0) vec4<f32> {
    ENC_OUT = true;
    DITHER_OUT = true;
    FRAG_XY = in.clip.xy;
    return part_shade(in);
}

@fragment
fn fs_part_cutout(in: PartOut) -> @location(0) vec4<f32> {
    CUTOUT_OUT = 1u;
    return part_shade(in);
}

@fragment
fn fs_part_cutout_test(in: PartOut) -> @location(0) vec4<f32> {
    CUTOUT_OUT = 2u;
    return part_shade(in);
}

