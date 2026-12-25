//! What the camera, a shadow or a probe can see.

use super::*;

/// Culling stages switched off, for diagnosis: RENGE_CULL_OFF=LIST, and
/// RENGE_CULL_OFF_FILE=PATH, the same list read from PATH each frame
/// while it exists (one view compared with and without a stage in one
/// run). LIST: occlusion, frustum, lod, distance, or all.
/// RENGE_NO_OCCLUSION=1 is `occlusion`.
#[derive(Clone, Copy, Default)]
pub(super) struct CullOff {
    pub(super) occlusion: bool,
    pub(super) frustum: bool,
    pub(super) lod: bool,
    pub(super) distance: bool,
}

impl CullOff {
    pub(super) fn now() -> Self {
        static ENV: std::sync::LazyLock<(String, Option<std::path::PathBuf>)> = std::sync::LazyLock::new(|| {
            let mut list = std::env::var("RENGE_CULL_OFF").unwrap_or_default();
            if std::env::var_os("RENGE_NO_OCCLUSION").is_some() {
                list.push_str(",occlusion");
            }
            (list, std::env::var_os("RENGE_CULL_OFF_FILE").map(Into::into))
        });
        let (list, file) = &*ENV;
        let mut off = Self::default();
        let mut take = |s: &str| {
            for w in s.split([',', ' ', '\n']) {
                let all = w == "all";
                off.occlusion |= all || w == "occlusion";
                off.frustum |= all || w == "frustum";
                off.lod |= all || w == "lod";
                off.distance |= all || w == "distance";
            }
        };
        take(list);
        if let Some(text) = file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            take(&text);
        }
        off
    }
}

/// Frustum planes (normal, d) from a view-projection matrix (depth 0..1).
pub fn frustum(m: Mat4) -> [glam::Vec4; 5] {
    let (r0, r1, r2, r3) = (m.row(0), m.row(1), m.row(2), m.row(3));
    let n = |p: glam::Vec4| p / p.truncate().length().max(1e-6);
    [n(r3 + r0), n(r3 - r0), n(r3 + r1), n(r3 - r1), n(r2)]
}

/// Frustum planes from a camera-relative view-projection matrix (supports both
/// reverse-Z infinite/ortho where `r2.w > 0` and standard 0..1 projection).
pub fn frustum_rel(m: Mat4) -> [glam::Vec4; 5] {
    let (r0, r1, r2, r3) = (m.row(0), m.row(1), m.row(2), m.row(3));
    let n = |p: glam::Vec4| p / p.truncate().length().max(1e-6);
    let near = if r2.w > 0.0 { r3 - r2 } else { r2 };
    [n(r3 + r0), n(r3 - r0), n(r3 + r1), n(r3 - r1), n(near)]
}

pub(super) fn box_visible(planes: &[glam::Vec4; 5], lo: Vec3, hi: Vec3) -> bool {
    planes.iter().all(|p| {
        let v = Vec3::new(
            if p.x > 0.0 { hi.x } else { lo.x },
            if p.y > 0.0 { hi.y } else { lo.y },
            if p.z > 0.0 { hi.z } else { lo.z },
        );
        p.truncate().dot(v) + p.w >= 0.0
    })
}

#[inline]
pub(super) fn box_visible_planes(planes: &[glam::Vec4], origin: Vec3, lo: Vec3, hi: Vec3) -> bool {
    let rlo = lo - origin;
    let rhi = hi - origin;
    planes.iter().all(|p| {
        let v = Vec3::new(
            if p.x > 0.0 { rhi.x } else { rlo.x },
            if p.y > 0.0 { rhi.y } else { rlo.y },
            if p.z > 0.0 { rhi.z } else { rlo.z },
        );
        p.truncate().dot(v) + p.w >= 0.0
    })
}

#[inline]
pub(super) fn box_visible_rel(planes: &[glam::Vec4; 5], origin: Vec3, lo: Vec3, hi: Vec3) -> bool {
    box_visible(planes, lo - origin, hi - origin)
}

/// True when the entire box `[lo, hi]` lies strictly inside all five frustum planes.
pub(super) fn box_inside(planes: &[glam::Vec4; 5], lo: Vec3, hi: Vec3) -> bool {
    planes.iter().all(|p| {
        let v = Vec3::new(
            if p.x > 0.0 { lo.x } else { hi.x },
            if p.y > 0.0 { lo.y } else { hi.y },
            if p.z > 0.0 { lo.z } else { hi.z },
        );
        p.truncate().dot(v) + p.w >= 0.0
    })
}

#[inline]
pub(super) fn box_inside_rel(planes: &[glam::Vec4; 5], origin: Vec3, lo: Vec3, hi: Vec3) -> bool {
    box_inside(planes, lo - origin, hi - origin)
}

/// World-space AABB of an uploaded `InstanceRaw`.
pub(super) fn raw_aabb(raw: &InstanceRaw) -> (Vec3, Vec3) {
    let h = Vec3::new(raw.size[0], raw.size[1], raw.size[2]) * 0.5;
    let ext = Vec3::new(raw.r0[0], raw.r0[1], raw.r0[2]).abs() * h.x
        + Vec3::new(raw.r1[0], raw.r1[1], raw.r1[2]).abs() * h.y
        + Vec3::new(raw.r2[0], raw.r2[1], raw.r2[2]).abs() * h.z;
    let pos = Vec3::new(raw.r0[3], raw.r1[3], raw.r2[3]);
    (pos - ext, pos + ext)
}

/// True when an `InstanceRaw` is strictly opaque solid geometry eligible to act
/// as a software occlusion culler occluder (excludes hidden, transparent, Glass,
/// Water, ForceField, Decal, and Cutout draws).
pub(super) fn raw_is_solid_occluder(raw: &InstanceRaw) -> bool {
    let kind = raw.extra[0] as u32 & 7;
    let tm = raw.extra[3];
    raw.color[3] >= 0.999
        && raw.size[0] > 0.0
        && raw.size[1] > 0.0
        && raw.size[2] > 0.0
        && kind != 3
        && kind != 5
        && kind != 6
        && tm != 2.0
        && tm != 5.0
}

pub fn sphere_visible(planes: &[glam::Vec4; 5], c: Vec3, r: f32) -> bool {
    planes.iter().all(|p| p.truncate().dot(c) + p.w >= -r)
}

#[inline]
pub fn sphere_visible_rel(planes: &[glam::Vec4; 5], origin: Vec3, c: Vec3, r: f32) -> bool {
    sphere_visible(planes, c - origin, r)
}

pub(super) fn box_distance(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    (p.clamp(lo, hi) - p).length()
}

/// Only Atmosphere fades surfaces toward the sky along the view ray.
/// With Lighting fog, geometry beyond FogEnd still masks the sky with FogColor.
pub(super) fn fog_cull_distance(fog: [f32; 4]) -> f32 {
    if fog[2] > 2.5 && fog[1] > 0.0 {
        // In shaders/scene, Atmosphere visibility 2^(x − y·d) reaches 1/512 here.
        (fog[0] + 9.0) / fog[1]
    } else {
        f32::INFINITY
    }
}

#[cfg(test)]
mod fog_cull_tests {
    use super::fog_cull_distance;

    #[test]
    fn atmosphere_fog_hides_past_its_opaque_distance() {
        // Horror Map: Atmosphere.Density 0.76 → k = 0.1 · 0.76⁴ per stud.
        let k = 0.1 * 0.76f32.powi(4);
        let fog = [0.0, k / std::f32::consts::LN_2, 3.0, 1.0];
        let d = fog_cull_distance(fog);
        assert!((180.0..195.0).contains(&d), "{d}");
        let visible = |d: f32| (fog[0] - fog[1] * d).exp2();
        assert!(visible(d) <= 1.0 / 511.0);
        assert!(visible(d * 0.8) > 1.0 / 511.0);
    }

    #[test]
    fn lighting_fog_preserves_sky_occluders_beyond_fog_end() {
        assert_eq!(fog_cull_distance([5.0, 90.0, 1.0, 1.0]), f32::INFINITY);
    }

    #[test]
    fn water_and_clear_air_do_not_limit_draw_distance() {
        assert_eq!(fog_cull_distance([0.0, 0.05, 2.0, 1.0]), f32::INFINITY);
        assert_eq!(fog_cull_distance([0.0, 1e9, 0.0, 1.0]), f32::INFINITY);
        assert_eq!(fog_cull_distance([0.0, 0.0, 3.0, 1.0]), f32::INFINITY);
    }
}

/// Reusable per-frame scratch buffers for `Renderer::render` so culling and
/// sorting don't reallocate 8 Vecs every frame.
#[derive(Default)]
pub(super) struct CullScratch {
    pub(super) dyn_opaque: Vec<((usize, usize), InstanceRaw, f32)>,
    pub(super) dyn_cutout: Vec<((usize, usize), InstanceRaw, f32)>,
    pub(super) dyn_decal: Vec<((usize, usize), InstanceRaw)>,
    pub(super) blended: Vec<(f32, (usize, usize), InstanceRaw)>,
    pub(super) surface_decals: Vec<(f32, (usize, usize), InstanceRaw)>,
    pub(super) water: Vec<((usize, usize), InstanceRaw)>,
    pub(super) raw: Vec<InstanceRaw>,
    pub(super) shadow_opaque: Vec<((usize, usize), InstanceRaw, f32)>,
    pub(super) shadow_cutout: Vec<((usize, usize), InstanceRaw, f32)>,
    /// Generation key `(items_generation, static_gen, mesh_gen, per_frame.len())`
    /// for `per_frame_bounds`.
    pub(super) per_frame_key: (u64, u64, u64, usize),
    /// Flat bounding-sphere cache of `per_frame` items:
    /// `(ref, center, radius, flags)` where `flags`: bit 0 = shadow caster, bit 1 = skinned mesh.
    pub(super) per_frame_bounds: Vec<(Ref, Vec3, f32, u8)>,
    /// Generation key `(items_generation, static_gen, mesh_gen, dyn_occluders.len())`
    /// for `dyn_occ_boxes`.
    pub(super) dyn_occ_key: (u64, u64, u64, usize),
    pub(super) dyn_occ_boxes: Vec<crate::occlusion::OccluderBox>,
    /// Per-cell visibility state for `r_static_cull`: 0 = culled, 1 = fully inside+visible, 2 = partial.
    pub(super) cell_cull: Vec<u8>,
    /// Per-cell frustum visibility cache for `r_sun_encode` cascades.
    pub(super) sun_cell_vis: Vec<bool>,
    /// Reused visible static batch ranges for the current frame.
    pub(super) static_ranges: Vec<StaticRange>,
    /// Cache key for skipping redundant `OcclusionBuffer::build` when camera and occluders are unchanged.
    pub(super) occ_build_key: Option<([u32; 16], [u32; 3], u32, bool, (u64, u64, u64, usize))>,
    /// Culled solid terrain chunks for depth prepass & main pass: `(dist, slab_id, start_vert, count_verts)`.
    pub(super) terrain_order: Vec<(f32, u32, u32, u32)>,
    /// Culled decoration grass chunks for main pass: `(dist, chunk_idx)`.
    pub(super) grass_order: Vec<(f32, u32)>,
    /// Culled streamed water chunks for water & wireframe pass: `(dist, slab_id, start_vert, count_verts)`.
    pub(super) visible_water_chunks: Vec<(f32, u32, u32, u32)>,
    /// Culled solid terrain draws for sun shadows & env probe: `(slab_id, start_vert, count_verts)`.
    pub(super) shadow_terrain_draws: Vec<(u32, u32, u32)>,
    /// Culled grass draws for sun shadows: `(slab_id, chunk_idx)`.
    pub(super) shadow_grass_draws: Vec<(u32, u32)>,
}
