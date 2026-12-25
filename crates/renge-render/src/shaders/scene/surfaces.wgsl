// Studs and the other box surfaces; depth alone.

struct SurfaceSample {
    albedo: vec3<f32>,
    legacy_albedo: vec3<f32>,
    normal_xy: vec2<f32>,
    gx: vec2<f32>,
    gy: vec2<f32>,
    has_surface: bool,
};

/// Legacy surfaces (Studs, Weld / Glue, Inlet, Universal) from the packed
/// surface atlas (four 512 px bands in a 128 px wide atlas, 2 × 8 studs each):
/// R = subtle plastic diffuse AO, G/B = bevel normal xy, A = legacy baked
/// diffuse for low-detail paths without normal mapping. Neutral grey 0.5 leaves
/// colour and normal unchanged. `packed`: 3 bits per face, Enum.NormalId order.
fn surface_sample(packed: u32, objn: vec3<f32>, c: vec3<f32>, ddx: vec3<f32>, ddy: vec3<f32>) -> SurfaceSample {
    let a = abs(objn);
    var face = 0u;
    var uv = vec2<f32>(0.0);
    var gx = vec2<f32>(0.0);
    var gy = vec2<f32>(0.0);
    if (a.x >= a.y && a.x >= a.z) {
        face = select(3u, 0u, objn.x > 0.0);
        uv = c.zy;
        gx = ddx.zy;
        gy = ddy.zy;
    } else if (a.y >= a.z) {
        face = select(4u, 1u, objn.y > 0.0);
        uv = c.xz;
        gx = ddx.xz;
        gy = ddy.xz;
    } else {
        face = select(5u, 2u, objn.z > 0.0);
        uv = c.xy;
        gx = ddx.xy;
        gy = ddy.xy;
    }
    let band = (packed >> (3u * face)) & 7u;
    if (band == 0u) {
        return SurfaceSample(
            vec3<f32>(1.0),
            vec3<f32>(1.0),
            vec2<f32>(0.0),
            vec2<f32>(0.0),
            vec2<f32>(0.0),
            false,
        );
    }
    // Continuous coordinates for the gradients, the band picked by fract.
    let k = vec2<f32>(0.5, 1.0 / 32.0);
    let at = vec2<f32>(uv.x * 0.5, (f32(band - 1u) + fract(uv.y / 8.0)) * 0.25);
    let t = textureSampleGrad(studs_tex, studs_sampler, at, gx * k, gy * k);
    let nxy = t.gb * 2.0 - vec2<f32>(1.0);
    return SurfaceSample(sq(vec3<f32>(t.r * 2.0)), sq(vec3<f32>(t.a * 2.0)), nxy, gx, gy, true);
}

/// A box face's material coordinate in studs from the face's corner
/// (Studio's TEXCOORD0 × 8; v runs down the side faces so maps stand
/// upright), the same faces as `surface_sample`.
fn face_studs(objn: vec3<f32>, c: vec3<f32>, size_y: f32, oblique: u32, oblique_uv: vec2<f32>) -> vec2<f32> {
    // Oblique primitive faces carry their pre-projected stud coordinates in oblique_uv.
    if (oblique != 0u) {
        return oblique_uv;
    }
    let a = abs(objn);
    if (a.x >= a.y && a.x >= a.z) {
        return vec2<f32>(c.z, size_y - c.y);
    } else if (a.y >= a.z) {
        return c.xz;
    }
    return vec2<f32>(c.x, size_y - c.y);
}

// The opaque depth prepass (render/): depth only, no colour written.
@fragment
fn fs_depth_prepass() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

// Scene depth coverage for decals on any host (opaque texels), and for
// opaque parts with SurfaceAppearance AlphaMode=Transparency (Studio's
// DefaultSurfaceAppearanceDitheredDepthFS: writes depth for covered texels
// so coplanar cutout layers and overlapping foliage depth-sort properly while
// fractional edges blend in Studio's encoded see-through pass).
@fragment
fn fs_decal_depth(in: PartOut) -> @location(0) vec4<f32> {
    let pd = unpack_part(in);
    let in_uv = pd.uv;
    let mode = u32(pd.extra.w + 0.5);
    let decal_clamp = pd.decal_clamp;
    let edge_px = 0.5 / vec2<f32>(textureDimensions(tex));
    let suv = select(in_uv, clamp(in_uv, edge_px, vec2<f32>(1.0) - edge_px), decal_clamp);
    let ta = textureSampleGrad(tex, tex_sampler, suv, dpdx(suv) * g.fog_color.w, dpdy(suv) * g.fog_color.w).a;
    if (mode == 2u) {
        if (ta * pd.color.a < 1.0) { discard; }
    } else if (mode == 4u && pd.color.a >= 0.999) {
        // Opaque mesh coverage follows the map, not the vertex opacity.
        if (ta < 0.5) { discard; }
    } else {
        discard;
    }
    return vec4<f32>(0.0);
}

