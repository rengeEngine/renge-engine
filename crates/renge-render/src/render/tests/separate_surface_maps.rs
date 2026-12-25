use super::*;
use wgpu::naga;

#[test]
fn shader_wgsl_validates_with_separate_surface_bindings_in_all_modes() {
    for (reduced, tight, storage_lights, full_mat) in [
        (false, false, true, true),
        (true, false, false, true),
        (true, true, false, false),
    ] {
        let src = shader_source(reduced, tight, storage_lights, full_mat);
        let full = !reduced && !tight;
        assert_eq!(
            src.contains("var roughness_tex: texture_2d<f32>"),
            full,
            "roughness_tex binding presence mismatch for reduced={reduced} tight={tight}"
        );
        assert_eq!(
            src.contains("var metalness_tex: texture_2d<f32>"),
            full,
            "metalness_tex binding presence mismatch for reduced={reduced} tight={tight}"
        );
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("WGSL parse failed (reduced={reduced} tight={tight}): {}", e.emit_to_string(&src)));
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("WGSL validation failed (reduced={reduced} tight={tight}): {e:?}"));
    }
}

#[test]
fn separate_surface_slot_keeps_native_dims_mips_and_updates_in_place() {
    let inst = wgpu::Instance::default();
    let Some(adapter) = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions::default())).ok() else {
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("separate surface test"),
        required_features: wgpu::Features::empty(),
        required_limits: limits,
        memory_hints: Default::default(),
        trace: Default::default(),
        experimental_features: Default::default(),
    })) else {
        return;
    };
    let caps = crate::gpu_caps::GpuCaps::of_device(&device);
    if caps.reduced_bindings() || caps.tight_bindings() {
        return;
    }
    let mut renderer = Renderer::new(&device, &queue);
    assert!(renderer.supports_separate_surface_maps());

    let color_px = vec![160u8; 64 * 64 * 4];
    let normal_px = vec![128u8; 16 * 16 * 4];
    let rough_px = vec![64u8; 8 * 8 * 4];
    let metal_px = vec![255u8; 1 * 1 * 4]; // 1×1 explicit map -> expands to 2×1

    let slot = renderer.add_texture_separate_surface(
        &device,
        &queue,
        SeparateMapInput { key: Some("color://1"), width: 64, height: 64, rgba: &color_px, editable: false },
        None,
        Some(SeparateMapInput { key: Some("renge://editable/img/1@1"), width: 16, height: 16, rgba: &normal_px, editable: true }),
        Some(SeparateMapInput { key: Some("renge://editable/img/2@1"), width: 8, height: 8, rgba: &rough_px, editable: true }),
        Some(SeparateMapInput { key: Some("metal://1"), width: 1, height: 1, rgba: &metal_px, editable: false }),
        true,
    );
    assert!(renderer.has_surface_slot(slot));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Color, Some("color://1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Normal, Some("renge://editable/img/1@1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Roughness, Some("renge://editable/img/2@1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Metalness, Some("metal://1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Emissive, None));

    // Verify native dimensions and Studio-matching mip counts (editable=1, static=full chain).
    {
        let ss = renderer.surface_slots.get(&slot).expect("retained slot");
        assert_eq!((ss.color.width, ss.color.height), (64, 64));
        assert_eq!(ss.color.mips, mip_levels(64, 64));
        let n = ss.normal.as_ref().expect("normal");
        assert_eq!((n.width, n.height, n.mips), (16, 16, 1));
        let r = ss.roughness.as_ref().expect("roughness");
        assert_eq!((r.width, r.height, r.mips), (8, 8, 1));
        let m = ss.metalness.as_ref().expect("metalness");
        assert_eq!((m.width, m.height), (2, 1));
        assert_eq!(m.mips, mip_levels(2, 1));
    }

    // Flush initial mip jobs from static ColorMap / MetalnessMap.
    renderer.flush_pending_mips(&device, &queue);
    assert!(renderer.pending_mips.is_empty());

    // In-place update of ONLY the editable NormalMap: same dims, zero mip jobs,
    // unchanged Color/Roughness/Metalness keys preserved.
    let normal_px2 = vec![200u8; 16 * 16 * 4];
    let ok = renderer.update_separate_surface_slot(
        &device,
        &queue,
        slot,
        SeparateSurfaceUpdates {
            normal: Some(Some(SeparateMapInput {
                key: Some("renge://editable/img/1@2"),
                width: 16,
                height: 16,
                rgba: &normal_px2,
                editable: true,
            })),
            ..Default::default()
        },
        false,
    );
    assert!(ok);
    assert!(renderer.pending_mips.is_empty(), "editable in-place update must not queue mipgen");
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Color, Some("color://1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Normal, Some("renge://editable/img/1@2")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Roughness, Some("renge://editable/img/2@1")));
    assert!(renderer.surface_slot_key_matches(slot, SurfaceChannel::Metalness, Some("metal://1")));
}
