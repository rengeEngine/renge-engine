use super::*;

pub(crate) static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn build_and_draw(instance: &wgpu::Instance, adapter: &wgpu::Adapter, limits: Option<wgpu::Limits>) {
    // `render_thread::HELD` is process-global, so parallel tests using
    // distinct `wgpu::Device`s must serialize their `build_and_draw` calls.
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let info = adapter.get_info();
    let limits = limits.unwrap_or_else(|| crate::gpu_caps::required_limits(&adapter.limits()));
    let desc = wgpu::DeviceDescriptor {
        required_limits: limits,
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::DEPTH_CLIP_CONTROL),
        ..Default::default()
    };
    let (device, queue) = crate::gpu_caps::block_on(adapter.request_device(&desc))
        .unwrap_or_else(|e| panic!("{} ({:?}) refused Renge Engine's limits: {e}", info.name, info.backend));
    let caps = crate::gpu_caps::GpuCaps::of_adapter(adapter, &device);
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
    let quality = Some(crate::quality::Profile::at(1));
    let slot = sample_slot(r.viewport_samples(&rs, quality, true));
    let (sender, receiver) = std::sync::mpsc::channel();
    let pending = r.pipelines_pending[slot].replace(receiver);
    assert!(r.preparing_viewport(&rs, quality));
    drop(sender);
    assert!(!r.preparing_viewport(&rs, quality));
    assert!(r.pipelines_pending[slot].is_none());
    r.pipelines_pending[slot] = pending;

    let cam = Vec3::new(0.0, 20.0, 40.0);
    let view = Mat4::look_at_rh(cam, Vec3::ZERO, Vec3::Y);
    let view_rel = Mat4::look_to_rh(Vec3::ZERO, -cam.normalize(), Vec3::Y);
    let proj = Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0);
    let mut globals: Globals = bytemuck::Zeroable::zeroed();
    globals.view_proj = (proj * view_rel).to_cols_array_2d();
    globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
    let sun = Vec3::new(0.3, 0.8, 0.2).normalize();
    let cascades = crate::sun_shadow::cascades(cam, -cam.normalize(), [0.5, 0.9], sun, 0.2);
    // A projected decal can have no triangles on its chosen face.
    let mut doc = renge_core::doc::Document::new_place();
    let mut scene = crate::scene::Scene::default();
    scene.sync(&mut doc);
    let empty_mesh = r.add_mesh(&device, &[], &[], &[]);
    let empty_draw = PartDraw {
        xf: Xform { pos: Vec3::ZERO, rot: glam::Mat3::IDENTITY },
        size: Vec3::splat(4.0),
        custom_mesh: Some(empty_mesh),
        ..scene.parts[0].draw
    };
    r.set_item(Ref::new(), vec![empty_draw]);
    // A Texture over a block's top face, as game_view.rs builds it: the
    // decal depth, colour and low-profile decal pipelines.
    let up = [Vec3::Y; 6];
    let quad = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    let plane = r.add_mesh(
        &device,
        &quad.map(|(x, z)| Vec3::new(x, 0.5, z)),
        &up,
        &quad.map(|(x, z)| glam::Vec2::new(x + 0.5, z + 0.5)),
    );
    let host = PartDraw {
        xf: Xform { pos: Vec3::new(0.0, 0.5, 0.0), rot: glam::Mat3::IDENTITY },
        size: Vec3::new(8.0, 1.0, 8.0),
        mesh: MeshKind::Block,
        custom_mesh: None,
        alpha: 1.0,
        ..scene.parts[0].draw
    };
    let texture = PartDraw { custom_mesh: Some(plane), texture: Some(0), tex_mode: TexMode::Decal, cast_shadow: false, ..host };
    r.set_item(Ref::new(), vec![host, texture]);
    // Exercise water and glass depth plus a transparent instance
    // run on either side of a particle, at each tested MSAA count.
    let panel = |z: f32| PartDraw {
        xf: Xform { pos: Vec3::new(0.0, 2.0, z), rot: glam::Mat3::IDENTITY },
        alpha: 0.5,
        material: 0.0,
        ..host
    };
    r.set_item(Ref::new(), vec![
        panel(-4.0), panel(4.0),
        PartDraw { material: 3.0, ..panel(6.0) },
        PartDraw { material: 5.0, custom_mesh: Some(plane), ..panel(2.0) },
    ]);
    let test_lights: Vec<LightRaw> = (0..70)
        .map(|i| LightRaw {
            pos_range: [i as f32, 4.0, 0.0, 12.0],
            color: [1.0, 0.9, 0.8, 0.0],
            dir: [0.0, -1.0, 0.0, 0.0],
            extra: [0.0, 0.0, 0.0, -1.0],
            surface_u: [0.0; 4],
            surface_v: [0.0; 4],
        })
        .collect();
    let mut test_fx = crate::world_gui::FxFrame {
        vp: (proj * view_rel).to_cols_array_2d(),
        sort_depth: cam.z,
        cam: [cam.x, cam.y, cam.z, 0.0],
        right: [1.0, 0.0, 0.0, 0.0],
        cam_back: [0.0, 0.0, 1.0, 0.0],
        light: [[0.2, 0.2, 0.2, 0.0], [0.3, 0.3, 0.3, 0.0], [1.0, 1.0, 1.0, 0.0], [0.1, 0.1, 0.1, 0.0]],
        glass: vec![crate::world_gui::FxGlass {
            x: [1.0, 0.0, 0.0, 2.0],
            y: [0.0, 1.0, 0.0, 2.0],
            z: [0.0, 0.0, 1.0, 2.0],
            pos: [0.0, 2.0, 5.0, 0.5],
        }],
        glass_idx: vec![0],
        ..Default::default()
    };
    test_fx.push_particles(
        egui::TextureId::default(),
        &[crate::world_gui::FxParticle {
            centre: [0.0, 2.0, 0.0],
            zoffset: 0.0,
            e1: [1.0, 0.0, 0.0],
            soft: 0.0,
            e2: [0.0, 1.0, 0.0],
            blend: 0.0,
            uv0: [0.0, 0.0],
            uv1: [0.0, 0.0],
            cell: [1.0, 1.0],
            color: [255, 255, 255, 255],
            look: [0.0, 1.0, 1.0, 1.0],
            check: [0.0; 3],
            glass: [0, 1],
        }],
    );
    let patch = crate::lightgrid::LocalPatch {
        lo: [0, 0, 0],
        hi: [3, 3, 3],
        data: vec![0x7Fu8; 4 * 4 * 4 * 4],
    };
    let upload = crate::lightgrid_gpu::GridUpload::of_patches(&device, &[patch]);
    assert_eq!(upload.uses_cpu_bytes(), crate::gpu_caps::single_context_backend(&device));
    r.upload_lightgrid(upload);
    globals.params[0] = test_lights.len() as f32;
    for quality in [None, Some(crate::quality::Profile::at(1)), Some(crate::quality::Profile::at(17))] {
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality,
            cull_view_proj: proj * view,
            fov_y: 1.0,
            lights: &test_lights,
            shadows: true,
            immediate_shadows: true,
            sun_cascades: cascades,
            lines: &[],
            sky: true,
            water: Default::default(),
            clouds: Some(crate::clouds::CloudsLook {
                cover: 0.5,
                density: 0.7,
                color: [1.0; 3],
                wind: Vec3::X,
                fog: [0.0; 4],
            }),
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        r.render_with_effects(&rs, [320, 180], &frame, Some(&test_fx));
        r.finish_frame(&rs);
    }
    // Drawn smaller and put together again (upscale.rs), then in full.
    for how in ["quality", "quality", "off"] {
        r.upscaling = Some(how);
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: proj * view,
            fov_y: 1.0,
            lights: &test_lights,
            shadows: true,
            immediate_shadows: true,
            sun_cascades: cascades,
            lines: &[],
            sky: true,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        r.render_with_effects(&rs, [320, 180], &frame, Some(&test_fx));
        r.finish_frame(&rs);
    }
    // Verify cross-platform wireframe rendering pass (parts + terrain).
    {
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: proj * view,
            fov_y: 1.0,
            lights: &test_lights,
            shadows: false,
            immediate_shadows: false,
            sun_cascades: cascades,
            lines: &[],
            sky: true,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: true,
            adorn: &[],
        };
        r.render(&rs, [320, 180], &frame);
        r.finish_frame(&rs);
    }
    // The env probe's faces and a ViewportFrame: drawn with the startup
    // pipelines into their own targets, so their sample counts must
    // agree (one sample on OpenGL).
    let mut tasks = vec![env_probe_gpu::Task::Face(0), env_probe_gpu::Task::Pyramid];
    tasks.push(env_probe_gpu::Task::Convolve { mip: 1, first: 0, count: 1 });
    let probe = env_probe_gpu::ProbeFrame { centre: Vec3::ZERO, tasks, blend: 0.5, swap: false };
    let frame = Frame {
        globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: proj * view,
        fov_y: 1.0,
        lights: &[],
        shadows: true,
        immediate_shadows: true,
        sun_cascades: cascades,
        lines: &[],
        sky: true,
        water: Default::default(),
        clouds: None,
        probe: Some(probe),
        wireframe: false,
        adorn: &[],
    };
    r.render(&rs, [320, 180], &frame);
    r.finish_frame(&rs);
    let (layer, part) = (Ref::new(), Ref::new());
    r.set_layer(part, Some(layer));
    r.set_item(part, vec![PartDraw { custom_mesh: None, ..scene.parts[0].draw }]);
    let req = vf::Request {
        size: [64, 64],
        cam: Xform { pos: Vec3::new(0.0, 0.0, 10.0), rot: glam::Mat3::IDENTITY },
        fov_y: 1.0,
        ambient: [0.5; 3],
        light: [1.0; 3],
        light_dir: -Vec3::Y,
        background: [0.0, 0.0, 0.0, 1.0],
    };
    r.render_viewport_frames(&rs, &std::collections::HashMap::from([(layer, req)]));
    let main_vf_tex = r.vf_texture(layer).expect("the ViewportFrame was not drawn");
    // Detached PlayClient extra viewports keep isolated ViewportFrame layers and
    // targets so multiple clients and the main viewport never collide on Refs.
    r.begin_extra_viewport(&rs.device, 1);
    assert!(
        r.vf_texture(layer).is_none(),
        "extra viewport must not observe main viewport's ViewportFrame target"
    );
    r.render(&rs, [160, 90], &frame);
    let client_part = Ref::new();
    r.set_layer(client_part, Some(layer));
    r.set_item(client_part, vec![PartDraw { custom_mesh: None, ..scene.parts[0].draw }]);
    r.render_viewport_frames(&rs, &std::collections::HashMap::from([(layer, req)]));
    let client_vf_tex = r.vf_texture(layer).expect("extra viewport ViewportFrame was not drawn");
    assert_ne!(client_vf_tex.0, main_vf_tex.0, "extra viewport must allocate its own ViewportFrame texture");
    r.finish_frame(&rs);
    r.end_extra_viewport(1);
    assert_eq!(
        r.vf_texture(layer),
        Some(main_vf_tex),
        "ending extra viewport must restore main viewport's ViewportFrame target"
    );
    r.drop_extra_viewport(&rs, 1);
    assert_eq!(
        r.vf_texture(layer),
        Some(main_vf_tex),
        "dropping extra viewport must keep main viewport's ViewportFrame target intact"
    );
    // The passes made on first use by a scene that has them.
    // (a device that cannot sample multisampled textures never builds 4x)
    let sample_counts: &[u32] = if caps.sampled_msaa() { &[1, SAMPLES] } else { &[1] };
    for &samples in sample_counts {
        drop(crate::world_gui::WorldGuiPass::new(&device, &queue, DISPLAY_FORMAT, samples, caps.storage_buffers()));
        drop(crate::world_gui::WorldGuiPass::new(&device, &queue, DISPLAY_FORMAT, samples, false));
        drop(crate::forcefield::ForceFieldPass::new(&device, &queue, SCENE_FORMAT, samples));
        drop(crate::highlight::HighlightPass::new(&device, DISPLAY_FORMAT, DEPTH_FORMAT, samples, std::mem::size_of::<Vertex>() as u64));
    }
    // (the render thread's commands, then the GPU; a validation error
    // there is raised again here)
    crate::render_thread::wait();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    drop(r);
    let err = crate::gpu_caps::pop_error_scope(scope);
    assert!(err.is_none(), "{} ({:?}): {err:?}", info.name, info.backend);
    eprintln!(
        "renderer built and drew on {} ({:?}), {} sampled textures per stage, reduced bindings {}",
        info.name, info.backend, device.limits().max_sampled_textures_per_shader_stage, caps.reduced_bindings()
    );
}
