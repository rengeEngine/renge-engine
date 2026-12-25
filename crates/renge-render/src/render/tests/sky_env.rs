use super::*;

#[test]
fn reflection_base_matches_shader_for_any_face_size() {
    // env_sky_lod offsets the requested roughness by the number of
    // extra levels, including for sizes without an exact 128px mip.
    for (size, expected) in [
        (1, 0), (64, 0), (128, 0), (255, 0), (256, 1), (384, 1),
        (512, 2), (900, 2), (1023, 2), (1024, 3), (1536, 3), (2048, 4),
    ] {
        assert_eq!(reflection_base_mip(size), expected, "face size {size}");
    }
}

#[test]
fn slice_cube_mips_drops_top_levels_preserving_face_order_and_tail() {
    // Distinct per-face solid colours so slicing proves every face keeps its own mips.
    let size = 32u32;
    let faces: [Vec<u8>; 6] = std::array::from_fn(|f| {
        [f as u8 * 40 + 10, 200 - f as u8 * 20, 50 + f as u8 * 15, 255]
            .repeat((size * size) as usize)
    });
    let full = cube_mips(size, &faces);
    let full_face_len = full.len() / 6;

    let (half_size, half) = slice_cube_mips(size, &full, 1).expect("skip 1 mip");
    assert_eq!(half_size, 16);
    let skip1 = (size * size * 4) as usize;
    let expected_half_face = full_face_len - skip1;
    assert_eq!(half.len(), 6 * expected_half_face);
    for f in 0..6 {
        assert_eq!(
            &half[f * expected_half_face..(f + 1) * expected_half_face],
            &full[f * full_face_len + skip1..(f + 1) * full_face_len],
        );
    }

    // Skipping >= mip_levels or truncated buffers returns None cleanly.
    assert!(slice_cube_mips(size, &full, mip_levels(size, size)).is_none());
    assert!(slice_cube_mips(size, &full[..full.len() - 1], 1).is_none());
    assert!(slice_cube_mips(0, &full, 0).is_none());
}

#[test]
fn material_grow_candidates_step_down_on_initial_grow_and_compact_on_regrow() {
    // Initial grow from 1x1 placeholder tries requested size/cap, then tight cap,
    // then halved sizes down to 128 px.
    assert_eq!(
        material_grow_candidates(1, 1024, 1, 4),
        vec![(1024, 4), (1024, 1), (512, 1), (256, 1), (128, 1)],
    );
    // Existing array compacts via mip-shifted copy_layers down to 128 px on OOM.
    assert_eq!(
        material_grow_candidates(512, 512, 5, 8),
        vec![(512, 8), (512, 5), (256, 5), (128, 5)],
    );
    // Compacting from 1024 -> 512 after OOM starts at 512 and can step down further.
    assert_eq!(
        material_grow_candidates(1024, 512, 9, 16),
        vec![(512, 16), (512, 9), (256, 9), (128, 9)],
    );
    // Existing array never upsamples above cur_size (copy_layers only downscales).
    assert_eq!(
        material_grow_candidates(512, 1024, 9, 16),
        vec![(512, 16), (512, 9), (256, 9), (128, 9)],
    );
}

#[test]
fn effective_viewport_samples_preserves_msaa_on_high_vram_after_unrelated_oom() {
    // Capable >3 GiB desktop GPU keeps 4x MSAA after an unrelated material/texture OOM
    // because ensure_target itself guards MSAA allocation via msaa_unavailable.
    assert_eq!(effective_viewport_samples(4, true, false, false, true, false), 4);
    // Drops to 1x once an MSAA target allocation itself actually fails.
    assert_eq!(effective_viewport_samples(4, true, true, false, true, false), 1);
    // Constrained low-VRAM GPU drops to 1x after OOM to free target memory.
    assert_eq!(effective_viewport_samples(4, true, false, true, true, false), 1);
    // Adapters without sampled MSAA always stay at 1x.
    assert_eq!(effective_viewport_samples(4, false, false, false, false, false), 1);
    assert_eq!(effective_viewport_samples(4, true, false, false, false, true), 1);
}

#[test]
fn neutral_material_stub_values_avoid_black_albedo_and_mirror_roughness() {
    // Albedo must be opaque white so sampling a stub never turns parts black.
    assert_eq!(NEUTRAL_MATERIAL_ALBEDO, [255, 255, 255, 255]);
    // Surface must have flat tangent normal (128, 128 -> xy=0, z=1), non-mirror
    // roughness (~0.64), and zero metalness.
    assert_eq!(NEUTRAL_MATERIAL_SURFACE[0], 128);
    assert_eq!(NEUTRAL_MATERIAL_SURFACE[1], 128);
    assert!(NEUTRAL_MATERIAL_SURFACE[2] >= 128);
    assert_eq!(NEUTRAL_MATERIAL_SURFACE[3], 0);
    assert_eq!(NEUTRAL_MATERIAL_EMISSION, [0, 0]);
}

#[test]
fn plain_sky_preserves_visible_mips_and_filters_linear_radiance() {
    // One bright face against black. The rough levels on adjacent
    // faces must pick up light, but the base must stay byte-exact.
    let size = 384;
    let faces = std::array::from_fn(|f| [if f == 0 { 255 } else { 0 }, 128, 0, 255]
        .repeat((size * size) as usize));
    let data = cube_mips(size, &faces);
    let stride = data.len() / 6;
    let visible = (size * size + (size / 2).pow(2)) as usize * 4;
    for (f, face) in data.chunks_exact(stride).enumerate() {
        assert_eq!(&face[..visible], &renge_core::texture::mip_chain(size, size, &faces[f])[..visible]);
        for p in face[visible..].chunks_exact(4) {
            assert!(p[1].abs_diff(128) <= 4, "constant channel changed: {p:?}");
            assert_eq!(&p[2..], &[0, 255]);
        }
    }
    let adjacent = &data[2 * stride + visible..3 * stride];
    assert!(adjacent.chunks_exact(4).any(|p| p[0] > 0));
}

#[test]
fn prefilter_takes_only_six_faces_of_its_size() {
    let pre = renge_core::mech::ENV_PREFILTER_SIZE as usize;
    // A level of another size (a sky whose faces aren't 128 x 2^n) is
    // refused instead of read past its end.
    let wrong = vec![128u8; 6 * (pre + 22) * (pre + 22) * 4];
    assert!(prefilter_env_mips(&wrong, pre as u32, None).is_empty());
    let right = vec![128u8; 6 * pre * pre * 4];
    let mips = prefilter_env_mips(&right, pre as u32, None);
    assert_eq!(mips[0].1.len(), 6 * pre * pre * 4);
}
