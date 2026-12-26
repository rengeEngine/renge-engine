
// ---------------------------------------------------------------- movement

// How far each pixel's surface moved since the last frame (motion.rs), as
// the way back: this frame's screen uv + movement = its uv in the last frame.
// Still things come from the camera and the scene's depth; what moved by
// itself is drawn over that, now and as it was.

struct MotionParams {
    view_proj: mat4x4<f32>, // camera-relative
    was_view_proj: mat4x4<f32>,
    reproject: mat4x4<f32>, // this frame's clip position to the last one's, of a still point
    was_cam: vec4<f32>,     // xyz, w the grass's time in the last frame
    look: vec4<f32>,        // x the games' shaders' time in the last frame, yz picture size
    wave: vec4<f32>,        // the water's: x per stud, y phase, z height, w fade per stud
    was_wave: vec4<f32>,
    shift: vec4<f32>,       // xy how far the picture is shifted (upscale.rs), in clip space
};
@group(2) @binding(0) var<uniform> mo: MotionParams;

struct MotionIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(8) uv: vec2<f32>,
    @location(11) vcol: vec4<f32>,
    @location(2) r0: vec4<f32>,
    @location(3) r1: vec4<f32>,
    @location(4) r2: vec4<f32>,
    @location(5) size: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(9) uvt: vec4<f32>,
    @location(7) was_r0: vec4<f32>,
    @location(10) was_r1: vec4<f32>,
    @location(12) was_r2: vec4<f32>,
    @location(13) was_size: vec4<f32>,
    @location(14) was_pos: vec3<f32>, // a skinned mesh's point in the last frame, else pos
};

struct MotionOut {
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) now: vec4<f32>,
    @location(1) was: vec4<f32>,
    @location(2) uv_alpha: vec3<f32>,
};

fn motion_part(v: MotionIn) -> PartIn {
    var p: PartIn;
    p.pos = v.pos;
    p.normal = v.normal;
    p.r0 = v.r0;
    p.r1 = v.r1;
    p.r2 = v.r2;
    p.size = v.size;
    p.color = v.color;
    p.uv = v.uv;
    p.uvt = v.uvt;
    p.vcol = v.vcol;
    return p;
}

fn motion_part_was(v: MotionIn) -> PartIn {
    var p = motion_part(v);
    p.pos = v.was_pos;
    p.r0 = v.was_r0;
    p.r1 = v.was_r1;
    p.r2 = v.was_r2;
    p.size = v.was_size;
    return p;
}

fn motion_out(now: PartIn, was: PartIn) -> MotionOut {
    var o: MotionOut;
    o.now = mo.view_proj * vec4<f32>(part_rel(now, g.cam_pos.xyz), 1.0);
    o.was = mo.was_view_proj * vec4<f32>(part_rel(was, mo.was_cam.xyz), 1.0);
    o.clip = in_front(o.now + vec4<f32>(mo.shift.xy, 0.0, 0.0) * o.now.w, now.size.w);
    o.uv_alpha = vec3<f32>(now.uv * now.uvt.xy + now.uvt.zw,
        select(1.0, -now.vcol.a - 1.0, now.vcol.a < -0.5) * now.color.a);
    return o;
}

fn motion_between(now: vec4<f32>, was: vec4<f32>) -> vec4<f32> {
    // (behind the last frame's camera: it wasn't in the picture)
    if (was.w <= 1e-5) { return vec4<f32>(MOTION_UNSEEN, MOTION_UNSEEN, 0.0, 1.0); }
    let by = was.xy / was.w - now.xy / now.w;
    return vec4<f32>(clamp(by * vec2<f32>(0.5, -0.5), vec2<f32>(-MOTION_UNSEEN), vec2<f32>(MOTION_UNSEEN)), 0.0, 1.0);
}

@vertex
fn vs_motion(v: MotionIn) -> MotionOut {
    return motion_out(motion_part(v), motion_part_was(v));
}

@fragment
fn fs_motion(in: MotionOut) -> @location(0) vec4<f32> {
    return motion_between(in.now, in.was);
}

@fragment
fn fs_motion_cutout(in: MotionOut) -> @location(0) vec4<f32> {
    let a = textureSample(tex, tex_sampler, in.uv_alpha.xy).a * in.uv_alpha.z;
    if (a < 0.5) { discard; }
    return motion_between(in.now, in.was);
}

@vertex
fn vs_motion_grass(v: GrassIn) -> MotionOut {
    var o: MotionOut;
    let now = grass_position(v, true);
    let was = grass_position_at(v, true, mo.was_cam.xyz, mo.was_cam.w);
    o.now = mo.view_proj * vec4<f32>(now - g.cam_pos.xyz, 1.0);
    o.was = mo.was_view_proj * vec4<f32>(was - mo.was_cam.xyz, 1.0);
    o.clip = o.now + vec4<f32>(mo.shift.xy, 0.0, 0.0) * o.now.w;
    o.uv_alpha = vec3<f32>(0.0, 0.0, 1.0);
    return o;
}

// The waves of vs_terrain_water.
fn motion_wave(p: vec3<f32>, wave: vec4<f32>, away: f32) -> f32 {
    let fade = clamp(1.0 - away * wave.w, 0.0, 1.0);
    return (sin((p.z - p.x) * wave.x - wave.y) + sin((p.z + p.x) * wave.x + wave.y)) * wave.z * fade;
}

@vertex
fn vs_motion_water(v: TerrainWaterIn) -> MotionOut {
    var o: MotionOut;
    let now = v.pos - g.cam_pos.xyz;
    let was = v.pos - mo.was_cam.xyz;
    let flat_now = mo.view_proj * vec4<f32>(now, 1.0);
    let flat_was = mo.was_view_proj * vec4<f32>(was, 1.0);
    let moves = select(1.0, 0.0, v.rnd.w != 0u);
    o.now = flat_now + mo.view_proj[1] * motion_wave(v.pos, mo.wave, flat_now.w) * moves;
    o.was = flat_was + mo.was_view_proj[1] * motion_wave(v.pos, mo.was_wave, flat_was.w) * moves;
    o.clip = o.now + vec4<f32>(mo.shift.xy, 0.0, 0.0) * o.now.w;
    o.uv_alpha = vec3<f32>(0.0, 0.0, 1.0);
    return o;
}

struct MotionStillOut {
    @location(0) by: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_motion_still(in: PostOut) -> MotionStillOut {
    let d = textureLoad(ssao_depth_ms, vec2<i32>(in.pos.xy), 0);
    let now = vec4<f32>(in.pos.xy / mo.look.yz * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0) - mo.shift.xy, d, 1.0);
    var o: MotionStillOut;
    o.by = motion_between(now, mo.reproject * now);
    // (what is drawn in front has no place its depth tells: it goes with the
    // camera; an orthographic one sees other things that near)
    if (d >= FRONT_DEPTH && any(vec3<f32>(mo.view_proj[0].w, mo.view_proj[1].w, mo.view_proj[2].w) != vec3<f32>(0.0))) {
        o.by = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // (a little further off, so that what moved draws over its own depth)
    o.depth = d * (1.0 - MOTION_DEPTH_SLACK);
    return o;
}

/// The movement as colours, to look at: gray is still, the hue is the way it went.
@fragment
fn fs_motion_view(in: PostOut) -> @location(0) vec4<f32> {
    let by = -textureLoad(hdr_tex, vec2<i32>(in.pos.xy), 0).xy * vec2<f32>(textureDimensions(hdr_tex));
    let far = length(by);
    let hue = atan2(by.y, by.x) / 6.2831853;
    let rgb = clamp(abs(fract(vec3<f32>(hue) + vec3<f32>(0.0, 2.0, 1.0) / 3.0) * 6.0 - vec3<f32>(3.0)) - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(mix(vec3<f32>(0.18), rgb, 1.0 - exp(-far / 6.0)), 1.0);
}
