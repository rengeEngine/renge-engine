// A game's `screen` over the finished picture.

struct RgData {
    // x time, yz picture size
    screen: vec4<f32>,
    camera: vec4<f32>,
    sun: vec4<f32>,
    spare: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
    params: array<vec4<f32>, RG_PARAMS>,
};

@group(0) @binding(0) var<uniform> rg_data: RgData;
@group(0) @binding(1) var rg_sampler: sampler;
@group(1) @binding(0) var rg_scene: texture_2d<f32>;
@group(1) @binding(1) var rg_scene_sampler: sampler;
@group(1) @binding(2) var rg_depth: texture_depth_multisampled_2d;

const RG_SKY: f32 = 100000.0;

var<private> rg_turns: u32;

fn rg_tick() -> bool {
    rg_turns += 1u;
    return rg_turns > RG_LOOP_TURNS;
}

fn rg_begin() {
    TIME = rg_data.screen.x;
    SCREEN_SIZE = vec2<f32>(textureDimensions(rg_scene)); // (the scene may be drawn smaller)
    CAMERA_POSITION = rg_data.camera.xyz;
    SUN_DIRECTION = rg_data.sun.xyz;
    rg_turns = 0u;
    rg_load_params();
}

// The picture so far at uv (0..1 from the top left).
fn scene_color(uv: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(textureSampleLevel(rg_scene, rg_scene_sampler, uv, 0.0).rgb, 1.0);
}

const RG_FRONT_DEPTH: f32 = 0.9; // mech.rs

// From the camera to what's at uv, camera at the origin; w 0 for the sky.
fn rg_rel(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(rg_depth));
    let at = clamp(vec2<i32>(floor(uv * vec2<f32>(size))), vec2<i32>(0), size - vec2<i32>(1));
    var z = textureLoad(rg_depth, at, 0);
    // (a part drawn in front, part_vertex.wgsl in_front: its own depth)
    if (z > RG_FRONT_DEPTH) { z = (z - RG_FRONT_DEPTH) / (1.0 - RG_FRONT_DEPTH); }
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far = rg_data.inv_view_proj * vec4<f32>(ndc, max(z, 1e-7), 1.0);
    let p = far.xyz / far.w;
    if (z <= 0.0) {
        return vec4<f32>(normalize(p) * RG_SKY, 0.0);
    }
    return vec4<f32>(p, 1.0);
}

// Studs from the camera to what's at uv; 100000 for the sky.
fn scene_distance(uv: vec2<f32>) -> f32 {
    return min(length(rg_rel(uv).xyz), RG_SKY);
}

// Where in the world what's at uv is.
fn scene_position(uv: vec2<f32>) -> vec3<f32> {
    return CAMERA_POSITION + rg_rel(uv).xyz;
}

@vertex
fn rg_vs_screen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn rg_fs_screen(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    rg_begin();
    let uv = at.xy / max(SCREEN_SIZE, vec2<f32>(1.0));
    let now = scene_color(uv);
    var own: ScreenInput;
    own.uv = uv;
    own.pixel = at.xy;
    own.size = SCREEN_SIZE;
    own.color = now;
    if (RG_DISTANCE) {
        own.distance = scene_distance(uv);
    }
    let c = clamp(screen(own), vec4<f32>(0.0), vec4<f32>(1.0));
    return vec4<f32>(mix(now.rgb, c.rgb, c.a), 1.0);
}
