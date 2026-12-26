use super::*;

#[test]
fn recolouring_keeps_the_casters_and_moving_or_hiding_does_not() {
    let mut a = HIDDEN;
    a.r0 = [1.0, 0.0, 0.0, 5.0];
    a.r1 = [0.0, 1.0, 0.0, 2.0];
    a.r2 = [0.0, 0.0, 1.0, -3.0];
    a.size = [4.0, 1.0, 2.0, 0.001];
    let mut b = a;
    b.color = [1.0, 0.2, 0.1, 1.0];
    b.emissive = [3.0; 4];
    b.tint = [0.5; 4];
    b.uvt = [0.25; 4];
    b.size[3] = 0.002;
    b.extra = [0.0, 16.0, 0.0, 2.0];
    assert!(casts_same(&a, &b));
    let mut moved = a;
    moved.r0[3] = 5.5;
    assert!(!casts_same(&a, &moved));
    let mut grown = a;
    grown.size[1] = 1.5;
    assert!(!casts_same(&a, &grown));
    let mut off = a;
    off.extra[1] = NO_SHADOW_BIT as f32;
    assert!(!casts_same(&a, &off));
    assert!(!casts_same(&a, &HIDDEN));
}

#[test]
fn disabled_transparent_casters_do_not_schedule_sun_work_or_bridge_runs() {
    let part = |shadow: bool, mode: f32| {
        let mut raw = HIDDEN;
        raw.color[3] = 0.75;
        raw.extra = [3.0, if shadow { 0.0 } else { NO_SHADOW_BIT as f32 }, 0.0, mode];
        (10.0, (0, 0), raw)
    };
    for mode in [0.0, CUTOUT_TEX_MODE] {
        let off = part(false, mode);
        let on = part(true, mode);
        assert_eq!(blend_casters(&[off], 1), (vec![], vec![]));
        let (plain, cutout) = blend_casters(&[on, off, on], 8);
        let runs = if mode == CUTOUT_TEX_MODE { cutout } else { plain };
        assert_eq!(runs, [((0, 0), 8, 9), ((0, 0), 10, 11)]);
    }
}

#[test]
fn semi_transparent_parts_cast_down_to_the_cutoff() {
    assert_eq!(renge_core::mech::SHADOW_CASTER_MIN_ALPHA, 0.252);
    let part = |alpha: f32, tex_mode: f32, kind: f32| {
        let mut r = HIDDEN;
        r.color[3] = alpha;
        r.extra = [kind, 0.0, 0.0, tex_mode];
        (10.0, (0, 0), r)
    };
    let blended = [
        part(0.252, 0.0, 0.0),           // Transparency 0.748: casts
        part(0.5, 0.0, 0.0),             // casts
        part(0.25, 0.0, 0.0),            // Transparency 0.75: doesn't
        part(0.9, CUTOUT_TEX_MODE, 0.0), // SurfaceAppearance Transparency: cutout caster
        part(0.9, DECAL_TEX_MODE, 0.0),  // Decal: never casts
        part(0.9, 0.0, 6.0),             // ForceField (alpha >= 0.252): casts
        part(2.0, 0.0, 6.0),             // ForceField (-inf transparency sentinel): casts
        part(0.25, 0.0, 6.0),            // ForceField below cutoff: doesn't
    ];
    let (plain, cutout) = blend_casters(&blended, 100);
    assert_eq!(plain, vec![((0, 0), 100, 102), ((0, 0), 105, 107)]);
    assert_eq!(cutout, vec![((0, 0), 103, 104)]);
    let src = shader_source_all();
    assert!(src.contains("const SHADOW_CASTER_MIN_ALPHA: f32 = 0.252;"));
    assert!(src.contains("v.color.a < SHADOW_CASTER_MIN_ALPHA"));
    assert!(src.contains("* i.alpha < SHADOW_CASTER_MIN_ALPHA"));
}

#[test]
fn shows_keeps_near_invisible_cloak_and_reflectance_is_unclamped() {
    let mut p = PartDraw {
        xf: Xform { pos: Vec3::ZERO, rot: glam::Mat3::IDENTITY },
        size: Vec3::ONE,
        color: [1.0; 3],
        alpha: 1.0 - 0.99999994f32,
        mesh: MeshKind::Block,
        material: 3.0,
        placeholder: false,
        reflectance: 666.0,
        custom_mesh: None,
        texture: None,
        tex_mode: TexMode::None,
        uvt: PartDraw::NO_UVT,
        emissive: [0.0; 3],
        tex_albedo: 1.0,
        surfaces: 0,
        material_id: 1568,
        mat_layer: -1,
        surface_tint: None,
        cast_shadow: true,
        front: false,
        shader: 0,
    };
    assert!(shows(&p));
    p.alpha = 0.0;
    assert!(!shows(&p));
    assert_eq!(material_reflectance(256, 666.0), 666.0);
    assert_eq!(material_reflectance(272, 5.0), 5.0);
    assert_eq!(material_reflectance(1568, 5.0), 5.0);
    assert_eq!(material_reflectance(1088, 5.0), 0.0);
    assert_eq!(material_reflectance(256, f32::NAN), 0.0);

    // Glass with Transparency >= 1 (alpha <= 0) stays hidden unless highlighted.
    p.alpha = -9.0;
    assert!(!shows_for(&p, false));
    assert!(shows_for(&p, true));
    p.material_id = 256;
    p.material = 0.0;
    assert!(!shows_for(&p, true));
}

#[test]
fn lshadow_blur_kernels_sum_to_one() {
    for softness in [0.0f32, 0.02, 0.1, 0.2, 1.0] {
        for face_px in [32u32, 64, 128, 256, 384] {
            let (hw, vw, vo) = lshadow_blur_kernel(face_px, softness);
            let h_sum = hw[0] + 2.0 * (hw[1] + hw[2] + hw[3]);
            let v_sum = vw[0] + 2.0 * (vw[1] + vw[2] + vw[3]);
            assert!((h_sum - 1.0).abs() < 1e-5, "face_px={face_px} softness={softness}: h_sum={h_sum}");
            assert!((v_sum - 1.0).abs() < 1e-5, "face_px={face_px} softness={softness}: v_sum={v_sum}");
            if softness == 0.0 {
                assert_eq!(hw, [1.0, 0.0, 0.0, 0.0]);
                assert_eq!(vw, [1.0, 0.0, 0.0, 0.0]);
            } else {
                assert!(hw[0] > 0.0 && hw[1] > 0.0 && vw[0] > 0.0 && vw[1] > 0.0);
                assert!(vo[0] > 0.0 && vo[0].is_finite(), "face_px={face_px}: invalid offset {vo:?}");
            }
        }
    }
    // Softness 0.02 produces a tighter (more centered) kernel than default 0.2.
    let (hw_sharp, _, _) = lshadow_blur_kernel(256, 0.02);
    let (hw_default, _, _) = lshadow_blur_kernel(256, 0.2);
    assert!(hw_sharp[0] > hw_default[0]);
    // NaN softness degrades cleanly to unblurred identity kernel.
    let (hw_nan, vw_nan, _) = lshadow_blur_kernel(256, f32::NAN);
    assert_eq!(hw_nan, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(vw_nan, [1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn mesh_part_detail_level_covers_all_levels_monotonically() {
    let base = 2.0;
    assert_eq!(mesh_part_detail_lod_px(0, base), base);
    let mut prev = -1.0_f32;
    for level in 1..=10 {
        let px = mesh_part_detail_lod_px(level, base);
        assert!(px > prev, "level {level} ({px}) must exceed level {} ({prev})", level - 1);
        prev = px;
    }
    assert!(mesh_part_detail_lod_px(10, base) > mesh_part_detail_lod_px(5, base));
}

#[test]
fn sun_cache_max_entries_caps_large_far_cascade() {
    assert_eq!(sun_cache_max_entries(1, 4), 2);
    assert_eq!(sun_cache_max_entries(2, 4), 2);
    assert_eq!(sun_cache_max_entries(3, 4), 1);
    assert_eq!(sun_cache_max_entries(1, 1), 1);
    assert_eq!(sun_cache_max_entries(3, 1), 1);
}
