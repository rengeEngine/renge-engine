// What a part is, unpacked; its materials' maps; its vertices.

struct PartIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) r0: vec4<f32>,   // right axis, pos.x
    @location(3) r1: vec4<f32>,   // up axis, pos.y
    @location(4) r2: vec4<f32>,   // back axis, pos.z
    @location(5) size: vec4<f32>, // size, w where the depths it is drawn at begin (in_front)
    @location(6) color: vec4<f32>,
    @location(7) extra: vec4<f32>, // x material (1 neon, 2 smooth, 3 glass, 4 metal), y placeholder, z Reflectance, w texture mode
    @location(8) uv: vec2<f32>,
    @location(12) projection: vec4<f32>,
    @location(9) uvt: vec4<f32>,   // uv scale (xy) and offset (zw)
    @location(10) emissive: vec4<f32>, // SurfaceAppearance EmissiveTint^2 x EmissiveStrength
    @location(11) vcol: vec4<f32>,     // per-vertex colour (sRGB; a 0 = the part's Color): a 1 union child colours, a in [-2, -1] mesh vertex colours (alpha -a - 1)
    @location(13) tint: vec4<f32>,     // SurfaceAppearance.Color (sRGB, 0..1), w 1 = drawn with a SurfaceAppearance
};

// Pack three 0..1 channels into an exact 24-bit unsigned integer stored as f32.
// Every integer in 0..=16,777,215 (2^24 - 1) is exact in IEEE-754 binary32,
// avoiding 16-bit truncation of `flat uvec4` varyings by some OpenGL drivers as
// well as `bitcast<f32>` NaN hazards.
fn pack3u8_f(v: vec3<f32>) -> f32 {
    let c = vec3<u32>(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5);
    return f32((c.x & 255u) | ((c.y & 255u) << 8u) | ((c.z & 255u) << 16u));
}

fn unpack3u8_f(p: f32) -> vec3<f32> {
    let u = u32(round(p));
    return vec3<f32>(
        f32(u & 255u),
        f32((u >> 8u) & 255u),
        f32((u >> 16u) & 255u),
    ) * (1.0 / 255.0);
}

// Packed into 8 vec4<f32> inter-stage locations (0..7) with zero integer
// varyings so OpenGL with MAX_VARYING_VECTORS = 8 links cleanly, and part
// color/alpha plus emissive_albedo are passed as plain floats rather than 24-bit
// bit-packed `flat` varyings (which some OpenGL drivers truncate to 16 bits,
// zeroing blue).
struct PartOut {
    // (invariant: the depth prepass computes the same position from vs_part
    // in another pipeline)
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) p0: vec4<f32>, // xyz = world, w = uv.x
    @location(1) p1: vec4<f32>, // xyz = normal, w = uv.y
    @location(2) p2: vec4<f32>, // xyz = local + half, w = vcol_a
    @location(3) p3: vec4<f32>, // xyz = objn, w = vcol_r
    @location(4) p4: vec4<f32>, // xy = vcol_gb (or oblique face_studs when oblique!=0), zw = mscale.zw
    @location(5) p5: vec4<f32>, // xyz = linear part color, w = part alpha (plain floats, never bit-packed)
    @location(6) @interpolate(flat) f0: vec4<f32>, // x = emissive_albedo, y = tint(24b), z = unclamped refl (f32), w = code(13b)|decal_clamp(1b)|flags(7b)|front(1b) <= 2^22
    @location(7) @interpolate(flat) f1: vec4<f32>, // x = packed(19b)|em_exp(5b), y = size.y, z = mscale.x, w = em_rgb(24b)
//#if CUSTOM_SURFACE
    // For a game's own shader (custom_shader/part.wgsl).
    @location(8) c0: vec4<f32>, // xyz = position in the part (studs), w = the mesh's u
    @location(9) c1: vec4<f32>, // xyz = part size, w = the mesh's v
//#endif
};

struct PartData {
    rel: vec3<f32>,
    world: vec3<f32>,
    normal: vec3<f32>,
    color: vec4<f32>,
    extra: vec4<f32>,
    corner: vec3<f32>,
    uv: vec2<f32>,
    emissive: vec3<f32>,
    emissive_albedo: f32,
    size_y: f32,
    objn: vec3<f32>,
    mscale: vec4<f32>,
    oblique: u32,
    oblique_uv: vec2<f32>,
    decal_clamp: bool,
    vtint: vec4<f32>,
    tint: vec4<f32>,
};

/// A part drawn in front of everything (DrawInFront): it stays where it is on
/// the screen, and its depth goes into the part of the range nearest the
/// camera, from `front` on, where nothing else is. 0: its own depth.
fn in_front(clip: vec4<f32>, front: f32) -> vec4<f32> {
    return vec4<f32>(clip.xy, clip.w * front + clip.z * (1.0 - front), clip.w);
}

fn unpack_part(in: PartOut) -> PartData {
    var d: PartData;
    d.rel = in.p0.xyz;
    d.world = in.p0.xyz + g.cam_pos.xyz;
    d.normal = in.p1.xyz;
    d.uv = vec2<f32>(in.p0.w, in.p1.w);
    d.corner = in.p2.xyz;
    d.objn = in.p3.xyz;
    d.color = in.p5;
    let refl = in.f0.z;
    let f0w = u32(round(in.f0.w));
    // It can be inside a wall: lit nearer the camera, it is in the room.
    part_in_front = ((f0w >> 21u) & 1u) != 0u;
    if (part_in_front) { d.world = in.p0.xyz * FRONT_LIT + g.cam_pos.xyz; }
    let f1x = u32(round(in.f1.x));
    let code = f0w & 0x1FFFu;
    d.decal_clamp = ((f0w >> 13u) & 1u) != 0u;
    let flags = (f0w >> 14u) & 0x7Fu;
    let mode = flags & 0xFu;
    let has_vtint = (flags >> 4u) & 1u;
    let tint_on = (flags >> 5u) & 1u;
    d.oblique = (flags >> 6u) & 1u;
    let vcol_rgb = vec3<f32>(in.p3.w, in.p4.x, in.p4.y);
    d.vtint = select(vec4<f32>(1.0), vec4<f32>(vcol_rgb, in.p2.w), has_vtint != 0u);
    d.tint = vec4<f32>(unpack3u8_f(in.f0.y), f32(tint_on));
    d.oblique_uv = in.p4.xy;
    let packed = f1x & 0x7FFFFu;
    d.extra = vec4<f32>(f32(code), f32(packed), refl, f32(mode));
    d.emissive_albedo = in.f0.x;
    let em_exp = f32((f1x >> 19u) & 31u) - 15.0;
    d.emissive = unpack3u8_f(in.f1.w) * exp2(em_exp);
    d.size_y = in.f1.y;
    d.mscale = vec4<f32>(in.f1.z, in.f1.z, in.p4.zw);
    return d;
}

@group(0) @binding(7) var studs_tex: texture_2d<f32>;
@group(0) @binding(8) var studs_sampler: sampler;
@group(0) @binding(22) var low_material_sampler: sampler;
// Material texture packs (matpack.rs), one layer per pack: colour + height,
// and normal X/Y + roughness + metalness.
@group(0) @binding(9) var mat_albedo: texture_2d_array<f32>;
@group(0) @binding(10) var mat_surface: texture_2d_array<f32>;
@group(0) @binding(19) var mat_emission: texture_2d_array<f32>;
// Studio's PartMaterialConsts per material layer (render/ MaterialArrays,
// mech.rs PART_MATERIAL_FULL_*): five rows per layer; see render/.
// Then the 32² detiling noise and packed 128² Wang indices.
//#if FULL_MAT_PARAMS
const MAT_PARAM_LAYERS: u32 = 256u;
@group(0) @binding(18) var<uniform> mat_params: array<vec4<f32>, 2560>;
//#else
const MAT_PARAM_LAYERS: u32 = 128u;
@group(0) @binding(18) var<uniform> mat_params: array<vec4<f32>, 896>;
//#endif

/// The detiling noise at `uv`, bilinear and wrapping like Studio's sampler.
fn detile_noise(uv: vec2<f32>) -> f32 {
    let p = uv * 32.0 - vec2<f32>(0.5);
    let f = fract(p);
    let i = vec2<i32>(floor(p));
    var v: array<f32, 4>;
    for (var k = 0; k < 4; k++) {
        let c = (i + vec2<i32>(k & 1, k >> 1)) & vec2<i32>(31);
        let n = u32(c.y * 32 + c.x);
        v[k] = mat_params[5u * MAT_PARAM_LAYERS + n / 4u][n % 4u];
    }
    return mix(mix(v[0], v[1], f.x), mix(v[2], v[3], f.x), f.y);
}

// Point/wrap Wang index, DDS channels L and A exposed as RG by Studio.
fn wang_uv(uv: vec2<f32>) -> vec2<f32> {
    let tile = uv * WANG_CELLS;
    let cell = vec2<i32>(floor(tile)) & vec2<i32>(127);
//#if FULL_MAT_PARAMS
    let n = u32(cell.y * 128 + cell.x);
    let packed = u32(mat_params[5u * MAT_PARAM_LAYERS + 256u + n / 16u][(n / 4u) % 4u]);
    let index = (packed >> ((n % 4u) * 4u)) & 15u;
//#else
    let h = u32(cell.x) * 374761393u + u32(cell.y) * 668265263u;
    let index = ((h ^ (h >> 13u)) * 1274126177u) & 15u;
//#endif
    return (vec2<f32>(f32(index & 3u), f32(index >> 2u)) + fract(tile)) / WANG_CELLS;
}

/// Where a look along `slope` (how far it moves over the picture on its way
/// from the top of the relief to the bottom) meets the height picture of one of
/// the engine's own materials: how far from `uv`.
fn relief_shift(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, slope: vec2<f32>, steps: f32) -> vec2<f32> {
    let k = 1.0 / steps;
    // One level all the way down, about what the sampler takes for these
    // gradients on a face seen at a slant: a fraction of a look by gradients.
    let size = vec2<f32>(textureDimensions(mat_emission));
    let px = dot(dx * size, dx * size);
    let py = dot(dy * size, dy * size);
    let lod = max(0.5 * log2(max(min(px, py), max(px, py) * 0.0625)), 0.0);
    var down = 0.0;
    var gap = 1.0 - textureSampleLevel(mat_emission, low_material_sampler, uv, layer, lod).g;
    for (var i = 0; i < i32(steps) && gap > 0.0; i++) {
        let next = down + k;
        let g1 = 1.0 - next - textureSampleLevel(mat_emission, low_material_sampler, uv + slope * next, layer, lod).g;
        if (g1 <= 0.0) {
            // Between the last two steps, as if it were straight there.
            return slope * (down + k * gap / max(gap - g1, 1e-4));
        }
        down = next;
        gap = g1;
    }
    return slope * down;
}

/// A normal map texel (Classic maps: X right, Y up the image) as (x, y, z).
fn mat_normal(t: vec4<f32>) -> vec3<f32> {
    let xy = t.rg * 2.0 - vec2<f32>(1.0);
    return vec3<f32>(xy, sqrt(clamp(1.0 - dot(xy, xy), 0.0, 1.0)));
}

@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var tex_sampler: sampler;
@group(1) @binding(2) var emissive_tex: texture_2d<f32>;
@group(1) @binding(3) var surface_tex: texture_2d<f32>;
//#if FULL_BINDINGS
@group(1) @binding(4) var roughness_tex: texture_2d<f32>;
@group(1) @binding(5) var metalness_tex: texture_2d<f32>;
//#endif

fn part_world(v: PartIn) -> vec3<f32> {
    let l = v.pos * v.size.xyz;
    let origin = vec3<f32>(v.r0.w, v.r1.w, v.r2.w);
    return v.r0.xyz * l.x + v.r1.xyz * l.y + v.r2.xyz * l.z + origin;
}

/// Vertex offset relative to `ref_pos`, subtracting instance origin before
/// adding local scaled coordinates to prevent `f32` cancellation far from origin.
fn part_rel(v: PartIn, ref_pos: vec3<f32>) -> vec3<f32> {
    let l = v.pos * v.size.xyz;
    let origin = vec3<f32>(v.r0.w, v.r1.w, v.r2.w);
    return (origin - ref_pos) + (v.r0.xyz * l.x + v.r1.xyz * l.y + v.r2.xyz * l.z);
}

fn part_out(v: PartIn) -> PartOut {
//#if CUSTOM_SURFACE
    let moved = rg_move(v);
    let rel = part_rel(moved, g.cam_pos.xyz);
    let s = max(v.size.xyz, vec3<f32>(1e-4));
    let n = v.r0.xyz * (moved.normal.x / s.x) + v.r1.xyz * (moved.normal.y / s.y) + v.r2.xyz * (moved.normal.z / s.z);
    var o: PartOut;
    o.c0 = vec4<f32>(moved.pos * v.size.xyz, v.uv.x);
    o.c1 = vec4<f32>(v.size.xyz, v.uv.y);
//#else
    let rel = part_rel(v, g.cam_pos.xyz);
    let s = max(v.size.xyz, vec3<f32>(1e-4));
    let n = v.r0.xyz * (v.normal.x / s.x) + v.r1.xyz * (v.normal.y / s.y) + v.r2.xyz * (v.normal.z / s.z);
    var o: PartOut;
//#endif
    o.clip = in_front(g.view_proj * vec4<f32>(rel, 1.0), v.size.w);
    var part_color = v.color;
    var has_vtint = 0u;
    var vcol_rgb = vec3<f32>(1.0);
    var vcol_a = 1.0;
    if (v.vcol.a > 0.5) {
        part_color = vec4<f32>(sq(v.vcol.rgb), v.color.a);
    } else if (v.vcol.a < -0.5) {
        // Mesh vertex colours (mesh.rs gpu_colors): Studio's part VS takes
        // VARYING2 = COLOR0 × the instance colour, alpha included; fs_part
        // multiplies it into Color or the texture (texture × VARYING2)².
        // Squared in fs_part, after interpolation, as Studio's FS does: a
        // 0.2 → 0.8 gradient is 0.5² at its midpoint (DefaultUnified*FS).
        has_vtint = 1u;
        vcol_rgb = v.vcol.rgb;
        vcol_a = -v.vcol.a - 1.0;
    }
    let local = v.pos * v.size.xyz;
    var uv_out = v.uv * v.uvt.xy + v.uvt.zw;
    // Only untextured mesh materials use negative projection tags. A
    // Texture's negative V offset is an ordinary signed translation.
    let projected_mesh = (u32(v.extra.x + 0.5) & 8u) != 0u && v.extra.w == 0.0 && v.uvt.w < 0.0;
    if (projected_mesh && v.uvt.w > -2.5) {
        // CSGMDL plane IDs: Studio. Tag zero preserves UVs.
        // MeshParts without TextureID share the normal-selected stud projection below.
        // Loaded positions are centered and divided by decoded extent.
        // local restores studs (normalized position * current Size).
        // This branch is for resized unions and MeshParts. Unchanged
        // unions use the -3 sentinel above to preserve authored UVs.
        let p = local;
        let modern = v.projection.w >= 9.0;
        let tag = u32(v.projection.w) - select(0u, 8u, modern);
        var uv = v.uv;
        if (tag == 1u) { uv = vec2<f32>(-p.z, -p.y); }
        else if (tag == 2u) { uv = vec2<f32>(-p.x, -p.z); }
        else if (tag == 3u) { uv = vec2<f32>(p.x, -p.y); }
        else if (tag == 4u) { uv = vec2<f32>(p.z, -p.y); }
        else if (tag == 5u) { uv = vec2<f32>(p.x, -p.z); }
        else if (tag == 6u) { uv = vec2<f32>(-p.x, -p.y); }
        if (v.uvt.w < -1.5 || all(v.projection.xyz == vec3<f32>(0.0))) {
            // Uploaded mesh normals include the normalization extent.
            let source_normal = select(v.normal, v.normal / max(v.projection.xyz, vec3<f32>(1e-4)), v.uvt.w < -1.5);
            let a = abs(source_normal);
            uv = vec2<f32>(p.x, -p.y);
            if (a.x >= a.y && a.x >= a.z) {
                uv = vec2<f32>(select(p.z, -p.z, v.normal.x > 0.0), -p.y);
            } else if (a.y >= a.z) {
                uv = vec2<f32>(select(p.x, -p.x, v.normal.y > 0.0), -p.z);
            } else if (v.normal.z < 0.0) { uv = vec2<f32>(-p.x, -p.y); }
        }
        uv_out = uv * v.uvt.x + select(v.uvt.yz, vec2<f32>(0.0), v.uvt.w == -2.0);
    } else if (projected_mesh) {
        // Authored CSG coordinates use the same scale and phase as resized CSG.
        uv_out = v.uv * v.uvt.x + v.uvt.yz;
    }

    let half = v.size.xyz * 0.5;
    let corner = local + half;
    let code = u32(v.extra.x + 0.5) & 0x1FFFu;
    let packed = u32(v.extra.y + 0.5) & 0x7FFFFu;
    let mode = u32(v.extra.w + 0.5) & 0xFu;
    let oblique = select(0u, 1u, v.projection.x == -99.0);
    let tint_on = select(0u, 1u, v.tint.w > 0.5);
    let decal_clamp = select(0u, 1u, mode == 2u && all(abs(v.uvt - vec4<f32>(1.0, 1.0, 0.0, 0.0)) < vec4<f32>(1e-4)));
    let flags_u7 = mode | (has_vtint << 4u) | (tint_on << 5u) | (oblique << 6u);
    let em = max(v.emissive.xyz, vec3<f32>(0.0));
    let em_max = max(em.x, max(em.y, em.z));
    let em_exp_i = select(-15, clamp(i32(ceil(log2(max(em_max, 1e-10)))), -15, 16), em_max > 0.0);
    let em_exp_u = u32(em_exp_i + 15) & 31u;
    let em_inv_scale = exp2(-f32(em_exp_i));
    var p4_xy = vec2<f32>(vcol_rgb.g, vcol_rgb.b);
    if (oblique != 0u) {
        let n_ob = normalize(v.normal / max(half, vec3<f32>(0.0001)));
        let u_ob = normalize(cross(n_ob, vec3<f32>(0.0, 1.0, 0.0)));
        let v_ob = cross(u_ob, n_ob);
        p4_xy = vec2<f32>(dot(corner, u_ob), dot(corner, v_ob));
    }
    o.p0 = vec4<f32>(rel, uv_out.x);
    o.p1 = vec4<f32>(normalize(n), uv_out.y);
    o.p2 = vec4<f32>(corner, vcol_a);
    o.p3 = vec4<f32>(v.normal, vcol_rgb.r);
    o.p4 = vec4<f32>(p4_xy, v.uvt.z, v.uvt.w);
    o.p5 = part_color;
    o.f0 = vec4<f32>(
        v.emissive.w,
        pack3u8_f(v.tint.rgb),
        v.extra.z,
        f32(code | (decal_clamp << 13u) | (flags_u7 << 14u) | (select(0u, 1u, v.size.w > 0.0) << 21u)),
    );
    o.f1 = vec4<f32>(
        f32(packed | (em_exp_u << 19u)),
        v.size.y,
        v.uvt.x,
        pack3u8_f(em * em_inv_scale),
    );
    return o;
}

@vertex
fn vs_part(v: PartIn) -> PartOut {
    return part_out(v);
}

