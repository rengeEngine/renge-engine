// Which lamps can reach a place (light_cells.rs).

/// The lights a surface walks: its cascade cell's listing (`listed`), empty
/// when outside every light's reach, or every light when reduced bindings or
/// overflow disable the grid.
struct LightSpan { start: u32, end: u32, listed: bool, cull: u32 };
fn light_cell_word(i: u32) -> u32 {
//#if FULL_BINDINGS
    return light_cells[i >> 2u][i & 3u];
//#else
    return 0u;
//#endif
}
fn light_span(world: vec3<f32>) -> LightSpan {
    var s: LightSpan;
    s.start = 0u;
    s.listed = false;
    s.cull = 0u;
//#if STORAGE_LIGHTS
    s.end = u32(g.params.x);
//#else
    s.end = min(u32(g.params.x), 64u);
//#endif
//#if FULL_BINDINGS
    let near = bitcast<vec4<f32>>(light_cells[0]);
    if (near.w > 0.0) {
        let near_dims = light_cells[1];
        let mid_dims = light_cells[3];
        let far = light_cells[4];
        var at = 0u;
        let c0 = vec3<i32>(floor((world - near.xyz) / near.w));
        let dims0 = vec3<i32>(near_dims.xyz);
        if (all(c0 >= vec3<i32>(0)) && all(c0 < dims0)) {
            at = 28u + u32(c0.x + dims0.x * (c0.y + dims0.y * c0.z));
        } else {
            let mid = bitcast<vec4<f32>>(light_cells[2]);
            if (mid.w > 0.0) {
                let dims1 = vec3<i32>(mid_dims.xyz);
                let c1 = vec3<i32>(floor((world - mid.xyz) / mid.w));
                if (all(c1 >= vec3<i32>(0)) && all(c1 < dims1)) {
                    at = mid_dims.w + u32(c1.x + dims1.x * (c1.y + dims1.y * c1.z));
                }
            }
            if (at == 0u && far.w > 0u) {
                let dims2 = vec3<i32>(light_cells[6].xyz);
                let c2 = vec3<i32>(floor((world - bitcast<vec3<f32>>(far.xyz)) * bitcast<vec3<f32>>(light_cells[5].xyz)));
                if (all(c2 >= vec3<i32>(0)) && all(c2 < dims2)) {
                    at = far.w + u32(c2.x + dims2.x * (c2.y + dims2.y * c2.z));
                }
            }
        }
        s.listed = true;
        s.end = 0u;
        // (0: the grid is on and `world` is outside every light's reach)
        if (at != 0u) {
            s.start = light_cell_word(at);
            s.end = light_cell_word(at + 1u);
            s.cull = (near_dims.w >> 2u) + 2u * (s.start - light_cells[5].w);
        }
    }
//#endif
    return s;
}
fn light_index(s: LightSpan, j: u32) -> u32 {
//#if FULL_BINDINGS
    if (s.listed) { return light_cell_word(j); }
//#endif
    return j;
}
/// Whether listing `j` of a listed span gives `world` (facing `n`) no light
/// at all, from its cull record alone (light_cells.rs), without reading the
/// light: past its reach, or (point and spot lights: local_light's N·L and
/// cone) behind the surface or outside the cone, each with a margin so only
/// exact zeros are skipped; false when not listed.
fn light_culled(s: LightSpan, j: u32, world: vec3<f32>, n: vec3<f32>) -> bool {
//#if FULL_BINDINGS
    if (s.listed) {
        let o = s.cull + 2u * (j - s.start);
        let ball = bitcast<vec4<f32>>(light_cells[o]);
        let dv = ball.xyz - world;
        let r = ball.w;
        let d2 = dot(dv, dv);
        if (d2 >= r * r) { return true; }
        let axis = bitcast<vec4<f32>>(light_cells[o + 1u]);
        // (a SurfaceLight, negative reach: lit from its face, wrapped N·L,
        // and nothing behind the face)
        if (r < 0.0) { return dot(dv, axis.xyz) > 1e-2; }
        let d = sqrt(d2);
        if (dot(n, dv) < -1e-4 * d) { return true; }
        return dot(-dv, axis.xyz) < (axis.w - 1e-4) * d;
    }
//#endif
    return false;
}
/// Distance and cone cull for two-sided/translucent surfaces (grass blades)
/// that receive light from both sides of their normal.
fn light_culled_twosided(s: LightSpan, j: u32, world: vec3<f32>) -> bool {
//#if FULL_BINDINGS
    if (s.listed) {
        let o = s.cull + 2u * (j - s.start);
        let ball = bitcast<vec4<f32>>(light_cells[o]);
        let dv = ball.xyz - world;
        let r = ball.w;
        let d2 = dot(dv, dv);
        if (d2 >= r * r) { return true; }
        let axis = bitcast<vec4<f32>>(light_cells[o + 1u]);
        if (r < 0.0) { return dot(dv, axis.xyz) > 1e-2; }
        return dot(-dv, axis.xyz) < (axis.w - 1e-4) * sqrt(d2);
    }
//#endif
    return false;
}

