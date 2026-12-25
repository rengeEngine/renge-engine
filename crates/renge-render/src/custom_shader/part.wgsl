// Between shaders/scene's parts and a game's `vertex` and `surface`
// (compose.rs adds what the code itself needs: Params, pictures, the user's code).

struct RgData {
    // x time, yz picture size
    screen: vec4<f32>,
    camera: vec4<f32>,
    sun: vec4<f32>,
    spare: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
    params: array<vec4<f32>, RG_PARAMS>,
};

@group(3) @binding(0) var<uniform> rg_data: RgData;
@group(3) @binding(1) var rg_sampler: sampler;

var<private> rg_turns: u32;
// Set while a point is worked out as it was in the last frame (xyz the camera, w the time).
var<private> rg_past: bool;
var<private> rg_was: vec4<f32>;

fn rg_tick() -> bool {
    rg_turns += 1u;
    return rg_turns > RG_LOOP_TURNS;
}

fn rg_begin() {
    TIME = rg_data.screen.x;
    SCREEN_SIZE = rg_data.screen.yz;
    CAMERA_POSITION = rg_data.camera.xyz;
    if (rg_past) {
        TIME = rg_was.w;
        CAMERA_POSITION = rg_was.xyz;
    }
    SUN_DIRECTION = rg_data.sun.xyz;
    rg_turns = 0u;
    rg_load_params();
}

fn rg_point(v: PartIn, p: vec3<f32>) -> vec3<f32> {
    return v.r0.xyz * p.x + v.r1.xyz * p.y + v.r2.xyz * p.z + vec3<f32>(v.r0.w, v.r1.w, v.r2.w);
}

fn rg_vertex_at(v: PartIn, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let to = vertex(VertexInput(p, n, v.uv, v.size.xyz, rg_point(v, p)));
    // Culling allows for this much (mech.rs SHADER_MOVE_*).
    let limit = RG_MOVE_STUDS + RG_MOVE_SHARE * length(v.size.xyz);
    let by = to - p;
    let far = length(by);
    if (!(far <= 1e18)) {
        return p;
    }
    return p + by * min(1.0, limit / max(far, 1e-6));
}

// The point where `vertex` puts it, with the normal its surface has there.
fn rg_move(v: PartIn) -> PartIn {
    if (!RG_MOVES) {
        return v;
    }
    rg_begin();
    let s = max(v.size.xyz, vec3<f32>(1e-4));
    let p = v.pos * v.size.xyz;
    let n = normalize(v.normal / s);
    let to = rg_vertex_at(v, p, n);
    let side = normalize(cross(n, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9)));
    let step = clamp(length(s) * 0.005, 0.005, 0.25);
    let a = rg_vertex_at(v, p + side * step, n) - to;
    let b = rg_vertex_at(v, p + cross(n, side) * step, n) - to;
    var m = cross(a, b);
    if (!(dot(m, m) > 1e-14)) {
        m = n;
    }
    var o = v;
    o.pos = to / s;
    o.normal = normalize(m) * s;
    return o;
}

fn rg_checked(s: Surface, n: vec3<f32>) -> Surface {
    var o = s;
    o.color = clamp(s.color, vec3<f32>(0.0), vec3<f32>(8.0));
    o.emission = clamp(s.emission, vec3<f32>(0.0), vec3<f32>(8.0));
    o.roughness = clamp(s.roughness, 0.0, 1.0);
    o.metalness = clamp(s.metalness, 0.0, 1.0);
    o.alpha = clamp(s.alpha, 0.0, 1.0);
    if (dot(s.normal, s.normal) > 1e-8) {
        o.normal = normalize(s.normal);
    } else {
        o.normal = n;
    }
    return o;
}
//#if RG_SHADOW

fn sunlight(world_position: vec3<f32>) -> f32 {
    return 1.0;
}

struct RgShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) p0: vec4<f32>, // xyz position in the part, w uv.x
    @location(1) p1: vec4<f32>, // xyz world, w uv.y
    @location(2) p2: vec4<f32>, // xyz normal, w distance from the light
    @location(3) p3: vec4<f32>, // xyz part size
    @location(4) p4: vec4<f32>, // color and alpha
    @location(5) p5: vec4<f32>, // xy studs
};

fn rg_shadow_out(v: PartIn, moved: PartIn) -> RgShadowOut {
    var o: RgShadowOut;
    let s = max(v.size.xyz, vec3<f32>(1e-4));
    let n = normalize(moved.normal / s);
    let corner = v.pos * v.size.xyz + v.size.xyz * 0.5;
    o.p0 = vec4<f32>(moved.pos * v.size.xyz, v.uv.x);
    o.p1 = vec4<f32>(part_world(moved), v.uv.y);
    o.p2 = vec4<f32>(v.r0.xyz * n.x + v.r1.xyz * n.y + v.r2.xyz * n.z, 0.0);
    o.p3 = vec4<f32>(v.size.xyz, 0.0);
    o.p4 = v.color;
    o.p5 = vec4<f32>(face_studs(v.normal, corner, v.size.y, 0u, vec2<f32>(0.0)), 0.0, 0.0);
    return o;
}

fn rg_shadow_alpha(i: RgShadowOut) -> f32 {
    rg_begin();
    let to_camera = CAMERA_POSITION - i.p1.xyz;
    let far = length(to_camera);
    var own: SurfaceInput;
    own.uv = vec2<f32>(i.p0.w, i.p1.w);
    own.studs = i.p5.xy;
    own.position = i.p0.xyz;
    own.world_position = i.p1.xyz;
    own.size = i.p3.xyz;
    own.normal = normalize(i.p2.xyz);
    own.view = to_camera / max(far, 1e-4);
    own.distance = far;
    own.color = sqrt(max(i.p4.rgb, vec3<f32>(0.0)));
    own.alpha = i.p4.a;
    own.roughness = 0.5;
    let s = surface(own);
    return select(i.p4.a, s.alpha, RG_BLENDS);
}

@vertex
fn rg_vs_sun_shadow(v: PartIn) -> RgShadowOut {
    let moved = rg_move(v);
    var o = rg_shadow_out(v, moved);
    o.clip = sunp.vp * vec4<f32>(part_rel(moved, sunp.centre.xyz), 1.0);
    if (!SHADOW_DEPTH_CLAMP) {
        o.clip.z = max(o.clip.z, 0.0);
    }
    if (no_sun_cast(v)) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@fragment
fn rg_fs_sun_shadow(i: RgShadowOut) {
    if (rg_shadow_alpha(i) < SHADOW_CASTER_MIN_ALPHA) {
        discard;
    }
}

@vertex
fn rg_vs_light_shadow(v: PartIn) -> RgShadowOut {
    let moved = rg_move(v);
    var o = rg_shadow_out(v, moved);
    o.clip = lface.vp * vec4<f32>(part_world(moved), 1.0);
    o.p2.w = dot(part_rel(moved, lface.pos.xyz), lface.axis.xyz) * lface.pos.w;
    if (((u32(v.extra.y + 0.5) >> 19u) & 1u) == 1u) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@fragment
fn rg_fs_light_shadow(i: RgShadowOut) -> @location(0) f32 {
    if (RG_HOLES) {
        if (rg_shadow_alpha(i) < SHADOW_CASTER_MIN_ALPHA) {
            discard;
        }
    }
    return clamp(i.p2.w, 0.0, 1.0);
}

struct RgMotionOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) p0: vec4<f32>,
    @location(1) p1: vec4<f32>,
    @location(2) p2: vec4<f32>,
    @location(3) p3: vec4<f32>,
    @location(4) p4: vec4<f32>,
    @location(5) p5: vec4<f32>,
    @location(6) now: vec4<f32>,
    @location(7) was: vec4<f32>,
};

@vertex
fn rg_vs_motion(v: MotionIn) -> RgMotionOut {
    let part = motion_part(v);
    let moved = rg_move(part);
    let s = rg_shadow_out(part, moved);
    rg_past = true;
    rg_was = vec4<f32>(mo.was_cam.xyz, mo.look.x);
    let m = motion_out(moved, rg_move(motion_part_was(v)));
    rg_past = false;
    return RgMotionOut(m.clip, s.p0, s.p1, s.p2, s.p3, s.p4, s.p5, m.now, m.was);
}

@fragment
fn rg_fs_motion(i: RgMotionOut) -> @location(0) vec4<f32> {
    if (RG_HOLES) {
        if (rg_shadow_alpha(RgShadowOut(i.clip, i.p0, i.p1, i.p2, i.p3, i.p4, i.p5)) < MOTION_MIN_ALPHA) {
            discard;
        }
    }
    return motion_between(i.now, i.was);
}
//#else

// How much sun reaches a point: 0 in shadow, 1 in the open.
fn sunlight(world_position: vec3<f32>) -> f32 {
    return sun_visibility(world_position, SUN_DIRECTION) * sun_cover();
}

fn rg_surface(in: PartOut, pd: PartData, n: vec3<f32>, studs: vec2<f32>, base: vec3<f32>, alpha: f32, rough: f32, metal: f32) -> Surface {
    rg_begin();
    let far = length(pd.rel);
    var own: SurfaceInput;
    own.uv = vec2<f32>(in.c0.w, in.c1.w);
    own.studs = studs;
    own.position = in.c0.xyz;
    own.world_position = pd.world;
    own.size = in.c1.xyz;
    own.normal = n;
    own.view = -pd.rel / max(far, 1e-4);
    own.distance = far;
    own.screen_uv = in.clip.xy / max(SCREEN_SIZE, vec2<f32>(1.0));
    own.color = sqrt(max(base, vec3<f32>(0.0)));
    own.alpha = alpha;
    own.roughness = rough;
    own.metalness = metal;
    return rg_checked(surface(own), n);
}
//#endif
