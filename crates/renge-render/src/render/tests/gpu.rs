use super::*;

#[test]
fn material_offsets_preserve_union_projection_and_scale() {
    // Synthetic eight-byte identities exercise the same FNV bits as
    // Studio 0.750, independent of ASLR.
    let size = Vec3::new(4.0, 5.0, 7.0);
    let offset = |id| crate::matpack::uv_offset(size, id, 0x123456789a0);
    assert_eq!(offset(256), [14.0, 6.0]);
    assert_eq!(offset(848), [14.0, 7.0]);
    let wood = offset(512);
    assert_eq!(wood, [-3.0535998, 4.719616]);
    let k = 0.125;
    for tag in [-1.0, -3.0] {
        let mesh = [k, k, 0.0, tag];
        assert_eq!(material_transform(mesh, true, wood), [k, wood[0], wood[1], tag]);
        assert_eq!(material_transform(mesh, true, [0.0; 2]), [k, 0.0, 0.0, tag]);
    }
    assert_eq!(material_transform([k, k, 0.0, 0.0], false, wood), [k, k, wood[0], wood[1]]);
}

#[test]
fn primitive_geometry_holds() {
    let meshes = build_meshes();
    assert_eq!(meshes[MeshKind::Block as usize].len() / 3, 12);
    assert_eq!(meshes[MeshKind::Ball as usize].len() / 3, 432);
    assert_eq!(meshes[MeshKind::Cylinder as usize].len() / 3, 96);
    let points: Vec<_> = ball_outline_points().collect();
    for vertex in &meshes[MeshKind::Ball as usize] {
        assert!(points.iter().any(|p| p.distance(Vec3::from_array(vertex.pos)) < 1e-6));
    }
    for index in [MeshKind::Wedge as usize, MeshKind::CornerWedge as usize] {
        assert!(meshes[index].iter().any(|v| v.projection[0] == -99.0));
    }
    for index in [0usize, MeshKind::Ball as usize, MeshKind::Cylinder as usize] {
        assert!(meshes[index].iter().all(|v| v.projection[0] == 0.0));
    }
}

/// A Decal / Texture is never a shadow caster: every caster list (the
/// sun's cascades, local lights, the static batches) takes Pass::Opaque
/// and Pass::Cutout draws only, and its CastShadow bit is off.
#[test]
fn decals_are_never_shadow_casters() {
    let mut doc = renge_core::doc::Document::new_place();
    let mut scene = crate::scene::Scene::default();
    scene.sync(&mut doc);
    let host = PartDraw { alpha: 1.0, mesh: MeshKind::Block, custom_mesh: None, ..scene.parts[0].draw };
    assert_eq!(pass_of(&host), Some(Pass::Opaque));
    for alpha in [1.0, 0.5] {
        let decal = PartDraw { custom_mesh: Some(0), texture: Some(0), tex_mode: TexMode::Decal, cast_shadow: false, alpha, ..host };
        assert_eq!(pass_of(&decal), None, "a decal at alpha {alpha} in a caster pass");
        assert_ne!(to_raw(&decal).extra[1] as u32 & NO_SHADOW_BIT, 0);
        assert_eq!(to_raw(&decal).size[3], 0.0);
    }
}

#[test]
fn texture_vram_budget_steps_down_and_falls_back_cleanly() {
    let instance = wgpu::Instance::default();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let Some(adapter) = crate::gpu_caps::rank_adapters(&adapters, None).into_iter().next() else {
        return;
    };
    let info = adapter.get_info();
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor {
        required_limits: limits,
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::DEPTH_CLIP_CONTROL),
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    if info.backend == wgpu::Backend::Vulkan {
        assert!(
            caps.vram_bytes.is_some_and(|b| b > 0),
            "expected Vulkan VRAM detection on {} ({:?})",
            info.name,
            info.backend
        );
        eprintln!("detected VRAM on {}: {} MiB", info.name, caps.vram_bytes.unwrap() >> 20);
    }
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut r = Renderer::with_caps(&device, &queue, &caps);
    // Simulate a tight 1 MiB part-texture budget: 512x512 (~1.33 MiB with mips)
    // hits the budget after one upload, and subsequent uploads must return
    // the valid white fallback slot (0) with zero validation errors.
    r.texture_vram_budget = 1024 * 1024;
    let rgba = vec![180u8; 512 * 512 * 4];
    let first = r.add_texture(&device, &queue, 512, 512, &rgba);
    assert!(first > 0);
    assert!(r.texture_vram_bytes >= r.texture_vram_budget);
    let fallback = r.add_texture(&device, &queue, 512, 512, &rgba);
    assert_eq!(fallback, 0, "over-budget upload must fall back to valid slot 0");
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn sun_disc_renders_crisp_white_core_with_sharp_dropoff() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let instance = wgpu::Instance::default();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let Some(adapter) = crate::gpu_caps::rank_adapters(&adapters, None).into_iter().next() else {
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor {
        required_limits: limits,
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::DEPTH_CLIP_CONTROL),
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut r = Renderer::with_caps(&device, &queue, &caps);
    let rs = egui_wgpu::RenderState {
        adapter: adapter.clone(),
        available_adapters: vec![adapter.clone()],
        instance: instance.clone(),
        device: device.clone(),
        queue: queue.clone(),
        target_format: wgpu::TextureFormat::Rgba8Unorm,
        renderer: std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device,
            wgpu::TextureFormat::Rgba8Unorm,
            Default::default(),
        ))),
        surface_config: egui_wgpu::SurfaceConfig::LOW_LATENCY,
    };

    let size = [256u32, 256u32];
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
    let sky_irr = [Vec3::splat(0.2); 6];
    let indoor_irr = [Vec3::splat(0.1); 6];

    let render_looking_at = |r: &mut Renderer, doc: &renge_core::doc::Document, look_dir: Vec3| -> Vec<u8> {
        let mut cam = crate::camera::Camera::default();
        cam.fov_deg = 70.0;
        cam.pos = Vec3::new(0.0, 10.0, 0.0);
        let d = look_dir.normalize();
        cam.yaw = (-d.x).atan2(-d.z);
        cam.pitch = d.y.clamp(-0.99, 0.99).asin();
        let fl = crate::lighting::globals(doc, &cam, rect, 0, false, &sky_irr, &indoor_irr);
        let cascades = crate::sun_shadow::cascades(cam.pos, cam.forward(), [0.5, 0.9], fl.sun, 0.2);
        let frame = Frame {
            globals: fl.globals,
            postfx: fl.postfx,
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: false,
            sun_cascades: cascades,
            lines: &[],
            sky: true,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        r.render(&rs, size, &frame);
        r.finish_frame(&rs);
        crate::render_thread::wait();
        let (w, h, px) = r.read_frame(&rs).expect("read_frame");
        assert_eq!([w, h], size);
        px
    };
    let px_at = |img: &[u8], x: u32, y: u32| -> [u8; 3] {
        let o = ((y * size[0] + x) * 4) as usize;
        [img[o], img[o + 1], img[o + 2]]
    };

    use rbx_dom_weak::{types::{ContentId, Variant}, InstanceBuilder, WeakDom};
    let make_doc = |clock: f32, angular_size: f32, celestial: bool, sun_tex: &str, with_atmos: bool| {
        let mut lighting = InstanceBuilder::new("Lighting")
            .with_name("Lighting")
            .with_property("Technology", Variant::Enum(rbx_dom_weak::types::Enum::from_u32(3)))
            .with_property("ClockTime", Variant::Float32(clock))
            .with_property("GeographicLatitude", Variant::Float32(0.0))
            .with_property("Brightness", Variant::Float32(3.0))
            .with_child(
                InstanceBuilder::new("Sky")
                    .with_name("Sky")
                    .with_property("CelestialBodiesShown", Variant::Bool(celestial))
                    .with_property("SunAngularSize", Variant::Float32(angular_size))
                    .with_property("SunTextureId", ContentId::from(sun_tex)),
            )
            .with_child(
                InstanceBuilder::new("SunRaysEffect")
                    .with_name("SunRays")
                    .with_property("Intensity", Variant::Float32(0.01))
                    .with_property("Spread", Variant::Float32(0.1)),
            )
            .with_child(
                InstanceBuilder::new("BloomEffect")
                    .with_name("Bloom")
                    .with_property("Intensity", Variant::Float32(1.0))
                    .with_property("Threshold", Variant::Float32(2.0)),
            );
        if with_atmos {
            lighting = lighting.with_child(
                InstanceBuilder::new("Atmosphere")
                    .with_name("Atmosphere")
                    .with_property("Density", Variant::Float32(0.3))
                    .with_property("Offset", Variant::Float32(0.25)),
            );
        }
        renge_core::doc::Document::from_play_dom(
            WeakDom::new(InstanceBuilder::new("DataModel").with_child(lighting)),
            "sun_test".into(),
        )
    };

    // 1. Default daytime Sky + Atmosphere (Baseplate setup, SunAngularSize = 11 deg).
    //    Looking directly at the sun must render a crisp pure-white circular core
    //    with a sharp brightness dropoff to the surrounding sky (not a faint pale blur).
    let sun_day = crate::lighting::sun_direction(14.5, 0.0);
    let doc_atmos = make_doc(14.5, 11.0, true, "rbxasset://sky/sun.jpg", true);
    let img_atmos = render_looking_at(&mut r, &doc_atmos, sun_day);
    let center = px_at(&img_atmos, 128, 128);
    let outer_sky = px_at(&img_atmos, 128 + 60, 128);
    assert!(
        center[0] >= 250 && center[1] >= 250 && center[2] >= 250,
        "sun core must be crisp pure white, got {center:?}"
    );
    assert!(
        center[0] as i32 - outer_sky[0] as i32 >= 90,
        "sun disc must have sharp contrast against surrounding sky: center={center:?}, outer={outer_sky:?}"
    );

    // 2. Without Atmosphere (legacy Sky: 1x draw at 0.8): still renders bright crisp core.
    let doc_no_atmos = make_doc(14.5, 11.0, true, "rbxasset://sky/sun.jpg", false);
    let img_no_atmos = render_looking_at(&mut r, &doc_no_atmos, sun_day);
    let center_no_atmos = px_at(&img_no_atmos, 128, 128);
    assert!(
        center_no_atmos[0] >= 245 && center_no_atmos[1] >= 245 && center_no_atmos[2] >= 245,
        "sun core without Atmosphere must be bright white, got {center_no_atmos:?}"
    );

    // 3. CelestialBodiesShown = false hides the white sun disc.
    let doc_hidden = make_doc(14.5, 11.0, false, "rbxasset://sky/sun.jpg", true);
    let img_hidden = render_looking_at(&mut r, &doc_hidden, sun_day);
    let center_hidden = px_at(&img_hidden, 128, 128);
    assert!(
        center_hidden[0] < 210,
        "CelestialBodiesShown=false must hide the sun disc, got {center_hidden:?}"
    );

    // 4. SunAngularSize scales the rendered disc diameter.
    let count_white = |img: &[u8]| -> usize {
        img.chunks_exact(4).filter(|p| p[0] >= 245 && p[1] >= 245 && p[2] >= 245).count()
    };
    let doc_small = make_doc(14.5, 6.0, true, "rbxasset://sky/sun.jpg", false);
    let doc_large = make_doc(14.5, 22.0, true, "rbxasset://sky/sun.jpg", false);
    let small_n = count_white(&render_looking_at(&mut r, &doc_small, sun_day));
    let large_n = count_white(&render_looking_at(&mut r, &doc_large, sun_day));
    assert!(
        small_n > 20 && large_n > small_n * 4,
        "SunAngularSize must scale disc area: 6deg={small_n} px, 22deg={large_n} px"
    );

    // 5. Custom SunTextureId (registered hollow-ring PNG) replaces the solid
    //    procedural disc: the ring pixels are bright white while the center
    //    hole stays darker sky.
    let mut png_bytes = Vec::new();
    {
        let img = image::RgbaImage::from_fn(64, 64, |x, y| {
            let dx = (x as f32 + 0.5) / 32.0 - 1.0;
            let dy = (y as f32 + 0.5) / 32.0 - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            let a = if (0.55..=0.92).contains(&r) { 255 } else { 0 };
            image::Rgba([255, 255, 255, a])
        });
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
    }
    let custom_uri = "renge://custom_ring_sun.png";
    renge_core::assets::register_generated(custom_uri, png_bytes);
    let doc_custom = make_doc(14.5, 24.0, true, custom_uri, false);
    let img_custom = render_looking_at(&mut r, &doc_custom, sun_day);
    let center_hole = px_at(&img_custom, 128, 128);
    // At 24 deg diameter (12 deg half-angle), r=0.73 is ~8.8 deg -> ~28 px at 256px/70deg FOV.
    let ring_px = px_at(&img_custom, 128 + 28, 128);
    assert!(
        ring_px[0] >= 245 && ring_px[0] as i32 - center_hole[0] as i32 >= 25,
        "custom ring SunTextureId must render bright ring ({ring_px:?}) around darker center ({center_hole:?})"
    );
    renge_core::assets::unregister_generated(custom_uri);

    // 6. Sunset angle (18:00) with Atmosphere: dimmed achromatic sun disc
    //    (matching Studio's AdvSky k-dimmed white rather than synthetic amber)
    //    still visibly brighter than the surrounding sky.
    let sun_set = crate::lighting::sun_direction(18.0, 0.0);
    let look_sunset = Vec3::new(sun_set.x, 0.03, sun_set.z).normalize();
    let doc_sunset = make_doc(18.0, 11.0, true, "rbxasset://sky/sun.jpg", true);
    let img_sunset = render_looking_at(&mut r, &doc_sunset, look_sunset);
    let center_sunset = px_at(&img_sunset, 128, 128);
    let outer_sunset = px_at(&img_sunset, 128 + 60, 128);
    assert!(
        center_sunset[0] > outer_sunset[0].saturating_add(40),
        "sunset sun disc must stand out against sunset sky: center={center_sunset:?}, outer={outer_sunset:?}"
    );

    // 7. Midnight (2:00): Moon disc renders brightly at GetMoonDirection
    //    and hides cleanly when CelestialBodiesShown = false.
    let sun_night = crate::lighting::sun_direction(2.0, 0.0);
    let moon_dir = Vec3::new(-sun_night.x, -sun_night.y, sun_night.z).normalize();
    let doc_moon = make_doc(2.0, 11.0, true, "rbxasset://sky/sun.jpg", false);
    let img_moon = render_looking_at(&mut r, &doc_moon, moon_dir);
    let moon_center = px_at(&img_moon, 128, 128);
    let moon_outer = px_at(&img_moon, 128 + 60, 128);
    assert!(
        moon_center[0] >= 140 && moon_center[0] > moon_outer[0].saturating_add(80),
        "moon disc must render brightly at midnight: center={moon_center:?}, outer={moon_outer:?}"
    );
    let doc_moon_hidden = make_doc(2.0, 11.0, false, "rbxasset://sky/sun.jpg", false);
    let img_moon_hidden = render_looking_at(&mut r, &doc_moon_hidden, moon_dir);
    let moon_hidden_px = px_at(&img_moon_hidden, 128, 128);
    assert!(
        moon_hidden_px[0] < 80,
        "CelestialBodiesShown=false must hide the moon disc, got {moon_hidden_px:?}"
    );

    crate::render_thread::wait();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    drop(r);
    let err = crate::gpu_caps::pop_error_scope(scope);
    assert!(err.is_none(), "GPU validation error: {err:?}");
}

#[test]
fn frustum_box_inside_distinguishes_interior_straddling_and_outside() {
    let proj = Mat4::perspective_rh(70.0_f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0);
    let view = Mat4::look_to_rh(Vec3::ZERO, -Vec3::Z, Vec3::Y);
    let planes = frustum(proj * view);

    // Strictly inside frustum
    assert!(box_visible(&planes, Vec3::new(-1.0, -1.0, -25.0), Vec3::new(1.0, 1.0, -20.0)));
    assert!(box_inside(&planes, Vec3::new(-1.0, -1.0, -25.0), Vec3::new(1.0, 1.0, -20.0)));

    // Straddling left frustum plane
    assert!(box_visible(&planes, Vec3::new(-100.0, -1.0, -25.0), Vec3::new(0.0, 1.0, -20.0)));
    assert!(!box_inside(&planes, Vec3::new(-100.0, -1.0, -25.0), Vec3::new(0.0, 1.0, -20.0)));

    // Completely behind camera
    assert!(!box_visible(&planes, Vec3::new(-1.0, -1.0, 10.0), Vec3::new(1.0, 1.0, 20.0)));
    assert!(!box_inside(&planes, Vec3::new(-1.0, -1.0, 10.0), Vec3::new(1.0, 1.0, 20.0)));
}

#[test]
fn native_cell_distance_selection_counts() {
    // Actual quality21 native draws, camera (16,20,-20), 128 domains.
    for (lo,hi,near,allocated,expected) in [
        ([-4.,-4.,-4.],[68.,68.,68.],false,1664,1489),
        ([-4.,-68.,-4.],[68.,4.,68.],false,1664,1423),
        ([-4.,-4.,-4.],[68.,68.,68.],true,2048,1830),
        ([-4.,-68.,-4.],[68.,4.,68.],true,2048,1749),
    ] {
        let range = GrassRange {start:0,ordinals:(0..allocated as u32).collect(),allocated,near,lo:Vec3::from_array(lo),hi:Vec3::from_array(hi)};
        assert_eq!(range.count(Vec3::new(16.,20.,-20.))/3,expected);
    }
    // Near grass batch must cull to 0 once distance >= GRASS_NEAR_RADIUS (64 studs).
    let near_far = GrassRange {
        start: 0,
        ordinals: (0..2048u32).collect(),
        allocated: 2048,
        near: true,
        lo: Vec3::new(-4.0, -4.0, -4.0),
        hi: Vec3::new(68.0, 68.0, 68.0),
    };
    assert_eq!(near_far.count(Vec3::new(16.0, 20.0, -68.0)), 0);
    assert_eq!(near_far.count(Vec3::new(16.0, 20.0, -150.0)), 0);
    // Regular grass batch culls at GRASS_RADIUS * radius_scale.
    let reg = GrassRange {
        start: 0,
        ordinals: (0..1664u32).collect(),
        allocated: 1664,
        near: false,
        lo: Vec3::new(0.0, 0.0, 0.0),
        hi: Vec3::new(64.0, 64.0, 64.0),
    };
    assert_eq!(reg.count_scaled(Vec3::new(32.0, 32.0, 64.0 + 150.0), 0.5), 0);
    assert!(reg.count_scaled(Vec3::new(32.0, 32.0, 64.0 + 150.0), 1.0) > 0);
}

#[test]
fn native_sun_grass_near_mid_selection_counts() {
    // Actual sun writer + receiver GPU ranges, native frames 377 / 8833.
    // Both X regions have identical distance at camera X=2 (margin 4).
    for x in [-64.0, 0.0] {
        for (z, near, allocated, camera_z, vertices) in [
            (-64.0, true, 8192, -34.0, 24570),
            (-64.0, false, 6656, -34.0, 19968),
            (0.0, true, 8192, -34.0, 19962),
            (0.0, false, 6656, -34.0, 16224),
            (-64.0, false, 6656, -150.0, 11163),
            (0.0, false, 6656, -150.0, 6594),
        ] {
            let range = GrassRange { start: 0, ordinals: (0..allocated as u32).collect(), allocated, near,
                lo: Vec3::new(x-4.0, -4.0, z-4.0),
                hi: Vec3::new(x+68.0, 68.0, z+68.0) };
            // Single 3-vertex triangle per blade, matching native Studio 1:1.
            assert_eq!(range.count(Vec3::new(2.0,28.0,camera_z)), vertices);
        }
    }
}

/// Every pipeline of the 3D view, built on this machine's GPU with the
/// limits the app asks for (gpu_caps::required_limits): the WGSL through
/// the platform's shader compiler (Metal on macOS, Vulkan/SPIR-V on
/// Linux), with wgpu's validation errors caught, then frames drawn at
/// full quality and at Automatic level 1 (the lazily made passes: HBAO,
/// clouds, lower sample counts). Skipped with a note where there is no GPU.
#[test]
fn renderer_pipelines_build_on_this_gpu() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter here: skipped");
        return;
    };
    build_and_draw(&instance, &adapter, None);
}

/// The same at 16 sampled textures per stage and downlevel limits (the
/// most an OpenGL adapter offers, wgpu-hal gles MAX_TEXTURE_SLOTS): the
/// reduced binding set.
#[test]
fn renderer_builds_with_16_sampled_textures() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter here: skipped");
        return;
    };
    let mut limits = wgpu::Limits::downlevel_defaults().or_better_values_from(&wgpu::Limits {
        max_sampled_textures_per_shader_stage: 16,
        max_samplers_per_shader_stage: 16,
        ..wgpu::Limits::downlevel_defaults()
    });
    limits.max_sampled_textures_per_shader_stage = 16;
    limits.max_samplers_per_shader_stage = 16;
    // (what an HD 4600 offers through OpenGL besides the texture units)
    limits.max_texture_dimension_2d = 8192;
    limits.max_texture_dimension_3d = 2048;
    limits.max_storage_buffers_per_shader_stage = 8;
    limits.max_storage_textures_per_shader_stage = 8;
    limits.max_storage_buffer_binding_size = 128 << 20;
    limits.max_uniform_buffer_binding_size = 64 << 10;
    build_and_draw(&instance, &adapter, Some(limits));
}

/// OpenGL 4.0 / Intel HD 4000 profile (GitHub #56): zero storage buffers
/// per shader stage and a 16 KiB uniform buffer binding limit. Both the
/// main renderer and `WorldGuiPass` must bind fixed-size uniform arrays
/// and draw without validation errors.
#[test]
fn renderer_builds_without_storage_buffers() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter here: skipped");
        return;
    };
    let mut limits = wgpu::Limits::downlevel_defaults().or_better_values_from(&wgpu::Limits {
        max_sampled_textures_per_shader_stage: 16,
        max_samplers_per_shader_stage: 16,
        ..wgpu::Limits::downlevel_defaults()
    });
    limits.max_sampled_textures_per_shader_stage = 16;
    limits.max_samplers_per_shader_stage = 16;
    limits.max_texture_dimension_2d = 8192;
    limits.max_texture_dimension_3d = 2048;
    limits.max_storage_buffers_per_shader_stage = 0;
    limits.max_storage_textures_per_shader_stage = 0;
    limits.max_storage_buffer_binding_size = 0;
    limits.max_uniform_buffer_binding_size = 16 << 10;
    limits.max_compute_workgroups_per_dimension = 0;
    build_and_draw(&instance, &adapter, Some(limits));
}

/// A mesh over max_buffer_size uploads empty instead of panicking in
/// wgpu (a 3.2M-triangle mesh against 256 MiB, issue #28); one whose
/// corners are over it but whose indexed form fits is still drawn.
#[test]
fn oversized_mesh_uploads_empty() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter: oversized_mesh_uploads_empty skipped");
        return;
    };
    let limits = wgpu::Limits { max_buffer_size: 1 << 16, ..wgpu::Limits::downlevel_defaults() };
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, _queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // All distinct, so not indexed: 2048 * 64 bytes is twice the limit.
    let verts: Vec<Vertex> = (0..2048)
        .map(|i| Vertex { pos: [i as f32, 0.0, 0.0], normal: [0.0, 1.0, 0.0], uv: [0.0; 2], projection: [0.0; 4], color: [0.0; 4] })
        .collect();
    let big = Mesh::upload(&device, "loaded mesh", &verts, wgpu::BufferUsages::VERTEX, None);
    let small = Mesh::upload(&device, "loaded mesh", &verts[..96], wgpu::BufferUsages::VERTEX, None);
    // One triangle 1200 times: 76,800 bytes of corners, 3 vertices indexed.
    let repeated: Vec<Vertex> = verts[..3].iter().cycle().take(1200).copied().collect();
    let shared = Mesh::upload(&device, "loaded mesh", &repeated, wgpu::BufferUsages::VERTEX, None);
    // Less than 25% sharing, but both buffers fit if indexed.
    let lightly_shared: Vec<Vertex> = verts[..950].iter().cycle().take(1200).copied().collect();
    let lightly_shared = Mesh::upload(&device, "loaded mesh", &lightly_shared, wgpu::BufferUsages::VERTEX, None);
    // Even perfect vertex sharing cannot make this index buffer fit.
    let too_many_indices: Vec<Vertex> = verts[..3].iter().cycle().take((1 << 14) + 2).copied().collect();
    let too_many_indices = Mesh::upload(&device, "loaded mesh", &too_many_indices, wgpu::BufferUsages::VERTEX, None);
    assert!(pollster::block_on(scope.pop()).is_none());
    assert_eq!((big.count, small.count), (0, 96));
    assert_eq!(shared.count, 1200);
    assert!(shared.ibuf.is_some());
    assert_eq!(lightly_shared.count, 1200);
    assert!(lightly_shared.ibuf.is_some());
    assert_eq!(too_many_indices.count, 0);
}

/// A CPU-skinned mesh keeps its slot while oversized and draws again
/// when its new pose can be indexed within the buffer limit.
#[test]
fn oversized_skinned_mesh_keeps_its_slot_and_recovers() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter: oversized_skinned_mesh_keeps_its_slot_and_recovers skipped");
        return;
    };
    let max = 16u64 << 20;
    let limits = wgpu::Limits { max_buffer_size: max, ..crate::gpu_caps::required_limits(&adapter.limits()) };
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut r = Renderer::with_caps(&device, &queue, &caps);
    // Distinct corners, so not indexed: just over the limit.
    let corners = (max as usize / std::mem::size_of::<Vertex>() / 3 + 1) * 3;
    let positions: Vec<Vec3> = (0..corners).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
    let normals = vec![Vec3::Y; corners];
    let first = r.set_mesh(&device, &queue, None, &positions, &normals, &[], &[]);
    let meshes = r.meshes.len();
    for _ in 0..3 {
        assert_eq!(r.set_mesh(&device, &queue, Some(first), &positions, &normals, &[], &[]), first);
    }
    assert_eq!(r.meshes.len(), meshes);
    assert_eq!(r.meshes[first as usize + BUILTIN_MESHES].count, 0);
    let shared: Vec<_> = positions[..3].iter().cycle().take(corners).copied().collect();
    assert_eq!(r.set_mesh(&device, &queue, Some(first), &shared, &normals, &[], &[]), first);
    assert_eq!(r.meshes.len(), meshes);
    let recovered = &r.meshes[first as usize + BUILTIN_MESHES];
    assert_eq!(recovered.count as usize, corners);
    assert!(recovered.ibuf.is_some());
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn reset_place_gpu_resources_reclaims_textures_meshes_and_preserves_builtins() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter: reset_place_gpu_resources_reclaims_textures_meshes_and_preserves_builtins skipped");
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut r = Renderer::with_caps(&device, &queue, &caps);
    let base_tex_vram = r.texture_vram_bytes;
    assert_eq!(r.textures.len(), 1);
    assert_eq!(r.meshes.len(), BUILTIN_MESHES);

    // Upload a part texture, a pooled mesh, and a skybox cubemap.
    let rgba = vec![200u8; 64 * 64 * 4];
    let tex_slot = r.add_texture(&device, &queue, 64, 64, &rgba);
    assert_eq!(tex_slot, 1);
    assert!(r.texture_vram_bytes > base_tex_vram);

    let positions = vec![Vec3::ZERO, Vec3::X, Vec3::Y];
    let normals = vec![Vec3::Z; 3];
    let mesh_slot = r.set_mesh(&device, &queue, None, &positions, &normals, &[], &[]);
    assert_eq!(mesh_slot, 0);
    assert_eq!(r.meshes.len(), BUILTIN_MESHES + 1);

    let face = vec![128u8; 4 * 4 * 4 * 6 * 2];
    let mipped_face_len: usize = (0..mip_levels(4, 4)).map(|l| ((4 >> l).max(1) as usize).pow(2) * 4).sum();
    r.set_sky(&device, &queue, 4, Some(&face[..mipped_face_len * 6]));
    assert_eq!(r.sky_size, 4);

    // Resetting for a new place drops per-place GPU state and preserves slot 0 + builtins.
    r.reset_place_gpu_resources(&device, &queue);
    assert_eq!(r.textures.len(), 1);
    assert_eq!(r.texture_slot_bytes.len(), 1);
    assert_eq!(r.texture_vram_bytes, base_tex_vram);
    assert_eq!(r.meshes.len(), BUILTIN_MESHES);
    assert!(r.pool.slabs.is_empty());
    assert_eq!(r.materials.size, 1);
    assert_eq!(r.materials.capacity, 1);
    assert!(r.materials.layers.is_empty());
    assert_eq!(r.sky_size, 0);

    // Subsequent uploads cleanly reuse fresh indices starting from slot 1 / mesh 0.
    assert_eq!(r.add_texture(&device, &queue, 16, 16, &vec![255u8; 16 * 16 * 4]), 1);
    assert_eq!(r.set_mesh(&device, &queue, None, &positions, &normals, &[], &[]), 0);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn failed_sky_or_material_allocation_never_poisons_globals_bg() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter: failed_sky_or_material_allocation_never_poisons_globals_bg skipped");
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut r = Renderer::with_caps(&device, &queue, &caps);

    // Start with a valid 4x4 skybox.
    let mipped_face_len: usize = (0..mip_levels(4, 4))
        .map(|l| ((4 >> l).max(1) as usize).pow(2) * 4)
        .sum();
    let valid_sky = vec![128u8; mipped_face_len * 6];
    r.set_sky(&device, &queue, 4, Some(&valid_sky));
    assert_eq!(r.sky_size, 4);

    // Exceeding device limits forces texture creation to fail inside the
    // error scope; MaterialArrays::try_with_params must return Err and
    // return the caller's params untouched without leaking validation errors.
    let too_big = device.limits().max_texture_dimension_2d.saturating_mul(2).max(65536);
    let (param_layers, params) = MaterialArrays::default_params(false);
    let expected_len = params.len();
    let err = MaterialArrays::try_with_params(&device, &queue, too_big, 4, param_layers, params);
    let Ok((returned_params, _)) = err.map_or_else(Ok, |_| Err(())) else {
        panic!("oversized MaterialArrays allocation must fail");
    };
    assert_eq!(returned_params.len(), expected_len);

    // An oversized cubemap allocation must fail inside try_cube_view_mipped
    // without issuing invalid write_texture/create_view calls or poisoning globals.
    assert!(Renderer::try_cube_view_mipped(&device, &queue, too_big, &[]).is_err());

    // Oversized buffer creation returns Err cleanly instead of panicking inside create_buffer_init.
    let huge_buf = device.limits().max_buffer_size.saturating_add(1024);
    assert!(try_create_buffer_with_data_sized(&device, &queue, "oversized", huge_buf, &[], wgpu::BufferUsages::VERTEX).is_err());

    // Existing sky state and globals_bg remain valid and usable.
    assert_eq!(r.sky_size, 4);
    r.rebind_globals(&device);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn material_arrays_copy_layers_preserves_texels_when_compacting_resolution() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("no GPU adapter: material_arrays_copy_layers_preserves_texels_when_compacting_resolution skipped");
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).unwrap();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

    let (param_layers, params) = MaterialArrays::default_params(false);
    let src = MaterialArrays::try_with_params(&device, &queue, 128, 2, param_layers, params.clone())
        .expect("128x128 src material arrays");
    let dst = MaterialArrays::try_with_params(&device, &queue, 64, 4, param_layers, params)
        .expect("64x64 compacted material arrays");

    // Populate every mip of layer 0 on src with distinct non-black albedo and
    // non-mirror surface texels (normal=(0,0,1), rough=180, metal=24).
    let albedo_px = [180u8, 120, 90, 255];
    let surface_px = [128u8, 128, 180, 24];
    let emission_px = [32u8, 200];
    for mip in 0..mip_levels(128, 128) {
        let side = (128 >> mip).max(1);
        let n = (side * side) as usize;
        let a_data = albedo_px.repeat(n);
        let s_data = surface_px.repeat(n);
        let e_data = emission_px.repeat(n);
        let write_mip = |tex: &wgpu::Texture, data: &[u8], channels: u32| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * channels),
                    rows_per_image: Some(side),
                },
                wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            );
        };
        write_mip(&src.albedo, &a_data, 4);
        write_mip(&src.surface, &s_data, 4);
        write_mip(&src.emission, &e_data, 2);
    }

    // Compacting 128 -> 64 must copy from src mip 1.. into dst mip 0.. instead of leaving zeros.
    assert!(dst.copy_layers(&device, &queue, &src, 1));
    // Upsampling 64 -> 128 with live layers must be refused cleanly.
    assert!(!src.copy_layers(&device, &queue, &dst, 1));

    let read_texel0 = |tex: &wgpu::Texture, bpp: u32| -> Vec<u8> {
        let bpr = 256u32;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mat readback"),
            size: bpr as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let out = slice.get_mapped_range().unwrap()[..bpp as usize].to_vec();
        buf.unmap();
        out
    };

    assert_eq!(read_texel0(&dst.albedo, 4), albedo_px);
    assert_eq!(read_texel0(&dst.surface, 4), surface_px);
    assert_eq!(read_texel0(&dst.emission, 2), emission_px);
    assert!(pollster::block_on(scope.pop()).is_none());
}

use super::gpu_check::build_and_draw;

