// Draws what casts shadows into the sun's cascades (sun_shadow.rs).

struct SunPass {
    vp: mat4x4<f32>,
    rect: vec4<f32>,
    hw: array<vec4<f32>, 3>,
    vw: array<vec4<f32>, 2>,
    vo: vec4<f32>,
    // The cascade's sphere centre (sun_shadow.rs PassRaw.centre).
    centre: vec4<f32>,
};
@group(1) @binding(0) var<uniform> sunp: SunPass;

struct TerrainShadowOut {
    @builtin(position) clip: vec4<f32>,
};

// True when the shadow depth pipeline uses hardware per-fragment depth clamping
// (`unclipped_depth: true`). Per-vertex near clamping warps giant triangles like
// the Baseplate so their interpolated z exceeds 1.0 and gets far-clipped.
override SHADOW_DEPTH_CLAMP: bool = false;

@vertex
fn vs_terrain_shadow(@location(0) pos: vec3<f32>) -> TerrainShadowOut {
    var o: TerrainShadowOut;
    o.clip = sunp.vp * vec4<f32>(pos - sunp.centre.xyz, 1.0);
    if (!SHADOW_DEPTH_CLAMP) {
        o.clip.z = max(o.clip.z, 0.0);
    }
    return o;
}

@vertex
fn vs_grass_shadow(v: GrassIn) -> TerrainShadowOut {
    var o: TerrainShadowOut;
    o.clip = sunp.vp * vec4<f32>(grass_position_from(v, false, sunp.centre.xyz) - sunp.centre.xyz, 1.0);
    if (!SHADOW_DEPTH_CLAMP) {
        o.clip.z = max(o.clip.z, 0.0);
    }
    return o;
}

// One cascade of the sun's shadow (sun_shadow.rs): depth along the light,
// casters nearer the sun than the cascade's box flattened onto its near
// plane (Studio's Pass_CastShadowsPancaked).

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
};

struct ShadowCutoutOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

// Whether an instance stays out of the sun's shadow: CastShadow false
// (render/ NO_SHADOW_BIT), or part alpha below SHADOW_CASTER_MIN_ALPHA.
fn no_sun_cast(v: PartIn) -> bool {
    return ((u32(v.extra.y + 0.5) >> 19u) & 1u) == 1u || v.color.a < SHADOW_CASTER_MIN_ALPHA;
}

@vertex
fn vs_shadow(v: PartIn) -> ShadowOut {
    var o: ShadowOut;
    o.clip = sunp.vp * vec4<f32>(part_rel(v, sunp.centre.xyz), 1.0);
    if (!SHADOW_DEPTH_CLAMP) {
        o.clip.z = max(o.clip.z, 0.0);
    }
    // Not a caster: outside the clip box, so the part casts nothing.
    if (no_sun_cast(v)) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@vertex
fn vs_shadow_cutout(v: PartIn) -> ShadowCutoutOut {
    var o: ShadowCutoutOut;
    o.clip = sunp.vp * vec4<f32>(part_rel(v, sunp.centre.xyz), 1.0);
    if (!SHADOW_DEPTH_CLAMP) {
        o.clip.z = max(o.clip.z, 0.0);
    }
    o.uv = v.uv * v.uvt.xy + select(v.uvt.zw, vec2<f32>(0.0), v.uvt.w < 0.0);
    o.alpha = select(1.0, -v.vcol.a - 1.0, v.vcol.a < -0.5) * v.color.a;
    if (((u32(v.extra.y + 0.5) >> 19u) & 1u) == 1u) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@fragment
fn fs_shadow_cutout(i: ShadowCutoutOut) {
    // Discard where texture alpha * part alpha < SHADOW_CASTER_MIN_ALPHA.
    if (textureSample(shadow_tex, shadow_tex_sampler, i.uv).a * i.alpha < SHADOW_CASTER_MIN_ALPHA) {
        discard;
    }
}

