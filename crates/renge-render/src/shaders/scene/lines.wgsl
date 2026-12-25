// Lines, and the wireframe view.

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
};

@vertex
fn vs_line(v: LineIn) -> LineOut {
    var o: LineOut;
    o.clip = g.view_proj * vec4<f32>(v.pos - g.cam_pos.xyz, 1.0);
    o.color = v.color;
    o.world = v.pos;
    return o;
}

struct LineFrag {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

// Flags in the vertex alpha (viewport.rs): a ≥ 2 = no distance fade (a
// WireframeHandleAdornment), a ≥ 4 = always on top (drawn at the nearest
// depth, reverse-Z 1.0).
@fragment
fn fs_line(in: LineOut) -> LineFrag {
    var o: LineFrag;
    var a = in.color.a;
    o.depth = in.clip.z;
    var fade = 1.0;
    if (a >= 3.5) {
        a = a - 4.0;
        o.depth = 1.0;
    } else if (a >= 1.5) {
        a = a - 2.0;
    } else {
        let d = length(in.world - g.cam_pos.xyz);
        fade = 1.0 - clamp((d - 80.0) / 260.0, 0.0, 1.0);
    }
    o.color = vec4<f32>(scene_enc(sq(in.color.rgb)), a * fade);
    return o;
}

struct WireOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_part_wireframe(v: PartIn) -> WireOut {
    var o: WireOut;
    let rel = part_rel(v, g.cam_pos.xyz);
    o.clip = g.view_proj * vec4<f32>(rel, 1.0);
    var col = v.color;
    if (v.vcol.a > 0.5) {
        col = vec4<f32>(sq(v.vcol.rgb), v.color.a);
    } else if (v.vcol.a < -0.5) {
        col = vec4<f32>(col.rgb * sq(v.vcol.rgb), v.color.a * (-v.vcol.a - 1.0));
    }
    o.color = col;
    return o;
}

@vertex
fn vs_terrain_wireframe(v: TerrainSolidIn) -> WireOut {
    var o: WireOut;
    o.clip = g.view_proj * vec4<f32>(v.pos - g.cam_pos.xyz, 1.0);
    let col = tp.p[v.palette.x * 4u + 3u].rgb;
    o.color = vec4<f32>(sq(col), 1.0);
    return o;
}

@vertex
fn vs_terrain_water_wireframe(@location(0) pos: vec3<f32>) -> WireOut {
    var o: WireOut;
    o.clip = g.view_proj * vec4<f32>(pos - g.cam_pos.xyz, 1.0);
    o.color = vec4<f32>(0.015, 0.14, 0.16, 0.99);
    return o;
}

@fragment
fn fs_wireframe(in: WireOut) -> @location(0) vec4<f32> {
    if (in.color.a <= 0.001) {
        discard;
    }
    return vec4<f32>(scene_enc(in.color.rgb), clamp(in.color.a, 0.2, 1.0));
}

