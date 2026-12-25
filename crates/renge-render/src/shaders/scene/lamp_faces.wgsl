// Draws what casts shadows into a lamp's shadow map (lshadow.rs).

// The light shadow pass: one cube face at a time (render/), writing EVSM
// moments of the depth along the face axis ÷ Range, warped to [−1, 1].
struct LFace {
    vp: mat4x4<f32>,
    pos: vec4<f32>,  // light position, w 1 / Range
    axis: vec4<f32>, // the face's direction
};
@group(1) @binding(0) var<uniform> lface: LFace;
struct LShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) lin: f32,
};

@group(2) @binding(0) var shadow_tex: texture_2d<f32>;
@group(2) @binding(1) var shadow_tex_sampler: sampler;

struct LShadowCutoutOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) lin: f32,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
};

@vertex
fn vs_light_shadow(v: PartIn) -> LShadowOut {
    var o: LShadowOut;
    let world = part_world(v);
    o.clip = lface.vp * vec4<f32>(world, 1.0);
    o.lin = dot(part_rel(v, lface.pos.xyz), lface.axis.xyz) * lface.pos.w;
    if (((u32(v.extra.y + 0.5) >> 19u) & 1u) == 1u) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@vertex
fn vs_light_shadow_cutout(v: PartIn) -> LShadowCutoutOut {
    var o: LShadowCutoutOut;
    let world = part_world(v);
    o.clip = lface.vp * vec4<f32>(world, 1.0);
    o.lin = dot(part_rel(v, lface.pos.xyz), lface.axis.xyz) * lface.pos.w;
    o.uv = v.uv * v.uvt.xy + select(v.uvt.zw, vec2<f32>(0.0), v.uvt.w < 0.0);
    o.alpha = select(1.0, -v.vcol.a - 1.0, v.vcol.a < -0.5);
    if (((u32(v.extra.y + 0.5) >> 19u) & 1u) == 1u) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@fragment
fn fs_light_shadow(i: LShadowOut) -> @location(0) f32 {
    return clamp(i.lin, 0.0, 1.0);
}

@fragment
fn fs_light_shadow_cutout(i: LShadowCutoutOut) -> @location(0) f32 {
    if (textureSample(shadow_tex, shadow_tex_sampler, i.uv).a * i.alpha < 0.5) {
        discard;
    }
    return clamp(i.lin, 0.0, 1.0);
}

