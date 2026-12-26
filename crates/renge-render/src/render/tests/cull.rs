use super::*;

/// The renderer on this machine's GPU and egui's render state for it
/// (None without an adapter), and a solid block to copy draws from.
pub(crate) fn setup() -> Option<(Renderer, egui_wgpu::RenderState, PartDraw)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let desc = wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).ok()?;
    let caps = crate::gpu_caps::GpuCaps::of_adapter(&adapter, &device);
    let mut r = Renderer::with_caps(&device, &queue, &caps);
    let rs = egui_wgpu::RenderState {
        adapter: adapter.clone(),
        available_adapters: vec![adapter.clone()],
        instance,
        device: device.clone(),
        queue,
        target_format: wgpu::TextureFormat::Rgba8Unorm,
        renderer: std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device,
            wgpu::TextureFormat::Rgba8Unorm,
            Default::default(),
        ))),
        surface_config: egui_wgpu::SurfaceConfig::LOW_LATENCY,
    };
    let mut doc = renge_core::doc::Document::new_place();
    let mut scene = crate::scene::Scene::default();
    scene.sync(&mut doc);
    let block = PartDraw {
        alpha: 1.0,
        cast_shadow: true,
        front: false,
        custom_mesh: None,
        texture: None,
        tex_mode: TexMode::None,
        mesh: MeshKind::Block,
        ..scene.parts[0].draw
    };
    // One empty frame first: the first frame builds the targets and
    // pipelines, which under a loaded test run can take longer than
    // DYNAMIC_SETTLE_S, and a part moved before it would then count as
    // settled (requeue_quiet) and be batched by the frame under test.
    draw(&mut r, &rs, Vec3::ZERO, -Vec3::Z);
    Some((r, rs, block))
}

pub(crate) fn part(block: PartDraw, mesh: MeshKind, pos: Vec3, size: Vec3) -> PartDraw {
    PartDraw { xf: Xform { pos, rot: glam::Mat3::IDENTITY }, size, mesh, ..block }
}

/// One frame from `cam` looking along `dir`, the sun straight overhead.
pub(crate) fn draw(r: &mut Renderer, rs: &egui_wgpu::RenderState, cam: Vec3, dir: Vec3) -> RenderStats {
    draw_with_fog(r, rs, cam, dir, [0.0; 4])
}

fn draw_with_fog(r: &mut Renderer, rs: &egui_wgpu::RenderState, cam: Vec3, dir: Vec3, fog: [f32; 4]) -> RenderStats {
    let view = Mat4::look_to_rh(cam, dir, Vec3::Y);
    let view_rel = Mat4::look_to_rh(Vec3::ZERO, dir, Vec3::Y);
    let proj = Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0);
    let mut globals: Globals = bytemuck::Zeroable::zeroed();
    globals.fog = fog;
    globals.view_proj = (proj * view_rel).to_cols_array_2d();
    globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
    let cascades = crate::sun_shadow::cascades(cam, dir, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2);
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
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };
    r.render(rs, [320, 180], &frame);
    r.finish_frame(rs);
    crate::render_thread::wait();
    r.stats.clone()
}

#[test]
fn distant_wall_is_drawn_in_lighting_fog_and_culled_in_dense_atmosphere() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let wall = part(block, MeshKind::Block, Vec3::new(0.0, 6.0, -210.0), Vec3::new(45.0, 12.0, 6.0));
    r.set_item(Ref::new(), vec![wall]);
    let mut drawn = |fog| draw_with_fog(&mut r, &rs, Vec3::Y * 6.0, -Vec3::Z, fog).drawn_instances;
    let lighting = [5.0, 90.0, 1.0, 1.0];
    let atmosphere = [0.0, 0.05, 3.0, 1.0];
    assert_eq!(drawn(lighting), 1);
    assert_eq!(drawn(atmosphere), 0);
    assert_eq!(drawn(lighting), 1);
}

#[test]
fn clouds_depth_test_holds() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if [
        "rbxasset://sky/clouds.dds",
        "rbxasset://sky/cloudAdvection.dds",
        "rbxasset://sky/cloudDetail3D.dds",
        "rbxasset://sky/bn.dds",
    ]
    .iter()
    .any(|id| !renge_core::assets::resolve(id, None).is_some_and(|p| p.is_file()))
    {
        eprintln!("no Studio cloud textures, skipped");
        return;
    }
    let Some((mut r, rs, block)) = setup() else { return };
    // The scene uses reversed Z = near / view depth. With near 0.1,
    // Studio’s 1e-7 cloud depth falls between these two opaque targets.
    let mut cam = crate::camera::Camera::default();
    cam.pos = Vec3::Y * 6000.0;
    cam.pitch = 1.5;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(96.0, 96.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);
    let ceiling = Ref::new();
    let mut red = |distance: f32, tint: f32| {
        let pos = cam.pos + cam.forward() * distance;
        r.set_item(ceiling, vec![part(block, MeshKind::Block, pos, Vec3::new(distance * 0.4, 10.0, distance * 0.4))]);
        let frame = Frame {
            globals: fl.globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [0.5, 0.5], fl.sun, 0.2),
            lines: &[],
            sky: true,
            water: Default::default(),
            clouds: Some(crate::clouds::CloudsLook {
                cover: 1.0, density: 0.15, color: [tint, 0.0, 0.0], wind: Vec3::ZERO, fog: [0.0; 4],
            }),
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        // Keep this independent of the normal 100,000-stud visibility limit.
        let off = CullOff { distance: true, ..Default::default() };
        r.render_with_culling(&rs, [96, 96], &frame, None, off);
        r.finish_frame(&rs);
        assert_eq!(r.stats.drawn_instances, 1, "ceiling at {distance} was culled");
        let (_, _, pixels) = r.read_frame(&rs).expect("cloud scene");
        pixels[(48 * 96 + 48) * 4] as i32
    };
    // Vary just the cloud tint to isolate the cloud contribution from
    // shading and fog on the ceiling itself.
    let [near, far] = [900_000.0, 1_100_000.0].map(|d| red(d, 1.0) - red(d, 0.0));
    assert!(near.abs() <= 2 && far > 30, "{near}, {far}");
}

#[test]
fn sun_refreshes_once_after_last_dynamic_caster_leaves() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, _rs, _)) = setup() else { return };
    let cascades = crate::sun_shadow::cascades(Vec3::ZERO, -Vec3::Z, [0.5; 2], Vec3::Y, 0.2);
    r.sun.plan(&cascades, &[5; crate::sun_shadow::CASCADES], true);
    assert!(r.sun.plan(&cascades, &[5; crate::sun_shadow::CASCADES], false).into_iter().all(|due| due));
    assert!(!r.sun.plan(&cascades, &[5; crate::sun_shadow::CASCADES], false).into_iter().any(|due| due));
}

#[test]
fn static_depth_history_requires_the_same_camera_geometry_and_visible_ranges() {
    let mut cache = DepthHistory::default();
    let key = StaticDepthKey {
        projection: Mat4::IDENTITY.to_cols_array_2d(),
        camera: Vec3::ZERO,
        ssao: [1.0; 4],
        static_gen: 4,
        terrain_gen: 0,
        mesh_gen: 7,
        draw_distance: 0,
    };
    let ranges = [(Pass::Opaque, (0, 0), 2, 4, 0)];
    assert!(!cache.matches(None, &[]));
    cache.record(Some(key), &ranges, true, true);
    assert!(cache.matches(Some(key), &ranges));
    assert!(!cache.matches(Some(key), &[]));
    assert!(!cache.matches(Some(StaticDepthKey { camera: Vec3::X, ..key }), &ranges));
    assert!(!cache.matches(Some(StaticDepthKey { static_gen: 5, ..key }), &ranges));
    assert!(!cache.matches(Some(StaticDepthKey { ssao: [0.0; 4], ..key }), &ranges));
    cache.record(None, &ranges, true, true);
    assert!(!cache.matches(Some(key), &ranges));
}

#[test]
fn terrain_slab_prepass_water_and_localized_invalidation() {
    use renge_core::terrain::{MaterialMesh, TerrainVertex, WATER};

    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, _block)) = setup() else { return };
    let static_before = r.static_gen();
    let caster_before = r.caster_gen;
    let tgen_before = r.terrain_gen();

    // Near solid terrain triangle + grass blade + water quad.
    let tri = |offset: Vec3| -> Vec<TerrainVertex> {
        [
            offset + Vec3::new(-4.0, -2.0, -12.0),
            offset + Vec3::new(4.0, -2.0, -12.0),
            offset + Vec3::new(0.0, 2.0, -12.0),
        ]
        .into_iter()
        .enumerate()
        .map(|(k, p)| TerrainVertex {
            pos: p.to_array(),
            normal: [0, 0, 127, k as i8],
            palette: [0, 0, 0, 0],
            axis: [8, 8, 8, 0],
            rand: [0, 0, 0, 0],
            wind_local: [0.0; 4],
        })
        .collect()
    };
    let near_bytes = r.set_terrain_chunk_counted(&rs.device, [0, 0, 0], &tri(Vec3::ZERO));
    assert_eq!(near_bytes, 3 * std::mem::size_of::<SolidTerrainVertex>());
    assert_eq!(r.terrain_triangles(), 1);
    // Terrain streaming must NOT bump static_gen or caster_gen.
    assert_eq!(r.static_gen(), static_before);
    assert_eq!(r.caster_gen, caster_before);
    assert!(r.terrain_gen() > tgen_before);

    let grass_verts: Vec<TerrainVertex> = tri(Vec3::new(0.0, 0.5, 0.0))
        .into_iter()
        .enumerate()
        .map(|(k, mut v)| {
            v.palette[3] = if k == 2 { 2 } else { 1 };
            v.wind_local = [0.0, 0.0, 1.0, 1.5];
            v
        })
        .collect();
    r.set_terrain_grass(&rs.device, [0, 0, 0], &grass_verts);

    let water_mesh = MaterialMesh {
        material: WATER,
        positions: vec![[-4.0, -1.0, -10.0], [4.0, -1.0, -10.0], [4.0, -1.0, -16.0], [-4.0, -1.0, -16.0]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        rand: vec![1, 2, 3, 4],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let water_bytes = r.set_terrain_water_chunk(&rs.device, [0, 0, 0], Some(&water_mesh));
    assert_eq!(water_bytes, 6 * std::mem::size_of::<TerrainWaterVertex>());
    assert_eq!(r.terrain_water_triangles(), 2);

    let cam = crate::camera::Camera {
        pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 70.0,
        ..Default::default()
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(96.0, 96.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, true, &irr, &irr);
    let mut frame = Frame {
        globals: fl.globals,
        postfx: Default::default(),
        quality: Some(crate::quality::Profile::at(21)),
        cull_view_proj: cam.view_proj(rect),
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: true,
        immediate_shadows: true,
        sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, fl.shadow_softness),
        lines: &[],
        adorn: &[],
        sky: true,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
    };

    // Render normal frame (depth prepass + sun shadows + grass + water + SSAO).
    let val_scope = rs.device.push_error_scope(wgpu::ErrorFilter::Validation);
    assert!(r.render(&rs, [96, 96], &frame).is_some());
    r.finish_frame(&rs);
    // Streaming a distant terrain chunk at 900 studs must NOT invalidate cascade 0!
    let c0_before = r.terrain_sun_gen[0];
    let _ = r.set_terrain_chunk_counted(&rs.device, [7, 0, 7], &tri(Vec3::new(900.0, 0.0, 900.0)));
    assert_eq!(r.terrain_triangles(), 2);
    assert!(r.render(&rs, [96, 96], &frame).is_some());
    r.finish_frame(&rs);
    assert_eq!(r.terrain_sun_gen[0], c0_before, "far chunk should not invalidate cascade 0");
    // Render wireframe frame (exercises terrain_wireframe + terrain_water_wireframe on slabs).
    frame.wireframe = true;
    assert!(r.render(&rs, [96, 96], &frame).is_some());
    r.finish_frame(&rs);
    let val_err = crate::gpu_caps::pop_error_scope(val_scope);
    assert!(val_err.is_none(), "GPU validation error during terrain slab render: {val_err:?}");

    r.clear_terrain();
    assert_eq!(r.terrain_triangles(), 0);
    assert_eq!(r.terrain_water_triangles(), 0);
    assert_eq!(r.terrain_water_bytes(), 0);
}

#[test]
fn water_and_glass_hide_only_the_far_side_of_effects() {
    use crate::world_gui::{FxFrame, FxParticle, FxVertex};

    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let cam = crate::camera::Camera {
        pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 90.0,
        ..Default::default()
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(96.0, 96.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);
    let mut frame = Frame {
        globals: fl.globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: cam.view_proj(rect),
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: false,
        immediate_shadows: true,
        sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
        lines: &[],
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };
    // Studio Play comparison: one strip spans both sides of the
    // interface at z=-10. Particles above it sit on opposite sides too.
    let mut fx = FxFrame {
        vp: cam.view_proj_reverse_z_rel(rect).to_cols_array_2d(),
        cam_back: [0.0, 0.0, 1.0, 0.0],
        ..Default::default()
    };
    let color = [255, 0, 0, 255];
    let look = [4.0, 0.0, 0.0, 1.0];
    let tex = egui::TextureId::default();
    let strip = [(-6.0, -12.0), (4.0, -8.0)].map(|(x, z)| [-1.0, 1.0].map(|y| FxVertex {
        pos: [x, y, z], at: [x, 0.0, z], color, look, ..Default::default()
    }));
    fx.push_strip(tex, true, strip.as_flattened(), &[0, 1, 3, 0, 3, 2]);
    fx.push_particles(tex, &[(-3.0, 3.0, -12.0), (2.0, 2.0, -8.0)].map(|(x, y, z)| FxParticle {
        centre: [x, y, z], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0], color, look, ..Default::default()
    }));

    let quad = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    let plane = r.add_mesh(&rs.device, &quad.map(|(x, y)| Vec3::new(x, y, 0.0)), &[Vec3::Z; 6], &[glam::Vec2::ZERO; 6]);
    let panel = Ref::new();
    let slab = |z| part(block, MeshKind::Block, Vec3::new(0.0, 0.0, z), Vec3::new(32.0, 32.0, 0.2));
    r.set_item(Ref::new(), vec![PartDraw { color: [0.1; 3], ..slab(-14.0) }]);
    for (material, mesh) in [(3.0, None), (5.0, Some(plane)), (0.0, None)] {
        r.set_item(panel, vec![PartDraw {
            material, custom_mesh: mesh, alpha: 0.4, color: [0.25, 0.1, 0.8], ..slab(-10.0)
        }]);
        for quality in [Some(crate::quality::Profile::at(1)), None] {
            frame.quality = quality;
            let [baseline, with_fx] = [None, Some(&fx)].map(|effects| {
                r.render_with_effects(&rs, [96, 96], &frame, effects);
                r.finish_frame(&rs);
                r.read_frame(&rs).unwrap().2
            });
            // The same frame with cold depth products must match, including
            // the updated scene colours under the glass and the active effects.
            r.target.as_mut().unwrap().depth_history = DepthHistory::default();
            r.render_with_effects(&rs, [96, 96], &frame, Some(&fx));
            r.finish_frame(&rs);
            let cold = r.read_frame(&rs).unwrap().2;
            assert!(cold == with_fx, "depth reuse changed the image for material {material}");
            if material == 0.0 { continue; }
            for y in [48, 36] {
                let red = |x: usize| (y * 96 + x) * 4;
                let delta = |x| with_fx[red(x)] as i32 - baseline[red(x)] as i32;
                assert!(delta(36).abs() <= 2, "material {material}, y={y}: far-side red changed by {}", delta(36));
                assert!(delta(60) > 50, "material {material}, y={y}: near-side red changed by {}", delta(60));
            }
        }
    }
}

#[test]
fn transparent_host_decals_respect_glass_and_opaque_wall_decals() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let cam = crate::camera::Camera {
        pos: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        fov_deg: 90.0,
        ..Default::default()
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(96.0, 96.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);
    let mut frame = Frame {
        globals: fl.globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: cam.view_proj(rect),
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: false,
        immediate_shadows: true,
        sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
        lines: &[],
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };

    let quad = [
        (-0.5f32, -0.5f32),
        (0.5, -0.5),
        (0.5, 0.5),
        (-0.5, -0.5),
        (0.5, 0.5),
        (-0.5, 0.5),
    ];
    let front_quad = r.add_mesh(
        &rs.device,
        &quad.map(|(x, y)| Vec3::new(x, y, 0.5)),
        &[Vec3::Z; 6],
        &quad.map(|(x, y)| glam::Vec2::new(x + 0.5, 0.5 - y)),
    );
    let blue_tex = r.add_texture(&rs.device, &rs.queue, 1, 1, &[40, 80, 255, 255]);
    let green_tex = r.add_texture(&rs.device, &rs.queue, 1, 1, &[20, 240, 40, 255]);
    let red_tex = r.add_texture(&rs.device, &rs.queue, 1, 1, &[255, 20, 20, 255]);

    let make_decal = |host: PartDraw, tex: u32| PartDraw {
        custom_mesh: Some(front_quad),
        texture: Some(tex),
        tex_mode: TexMode::Decal,
        color: [1.0, 1.0, 1.0],
        alpha: 1.0,
        material: 0.0,
        material_id: 256,
        cast_shadow: false,
        front: false,
        ..host
    };

    // Opaque back wall at z = -14 with a solid-host contrasting blue Texture.
    let wall_host = PartDraw {
        color: [0.15, 0.15, 0.15],
        alpha: 1.0,
        ..part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -14.0), Vec3::new(40.0, 40.0, 0.2))
    };
    let wall_decal = make_decal(wall_host, blue_tex);
    r.set_item(Ref::new(), vec![wall_host, wall_decal]);

    // Refractive Material::Glass pane (Transparency = 0.5) at z = -10.
    r.set_item(
        Ref::new(),
        vec![PartDraw {
            material: 3.0,
            material_id: 1568,
            alpha: 0.5,
            color: [0.25, 0.25, 0.3],
            ..part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -10.0), Vec3::new(24.0, 24.0, 0.2))
        }],
    );

    // Foreground Transparency == 1 bright green Decal in front of Glass (z = -8, left side).
    let fg_host = PartDraw {
        alpha: 0.0,
        ..part(block, MeshKind::Block, Vec3::new(-2.5, 0.0, -8.0), Vec3::new(3.5, 4.0, 0.2))
    };
    r.set_item(Ref::new(), vec![fg_host, make_decal(fg_host, green_tex)]);

    // Background Transparency == 1 bright red Decal behind Glass (z = -12, right side).
    let bg_ref = Ref::new();
    let bg_host = PartDraw {
        alpha: 0.0,
        ..part(block, MeshKind::Block, Vec3::new(3.5, 0.0, -12.0), Vec3::new(5.0, 6.0, 0.2))
    };
    let bg_draws = vec![bg_host, make_decal(bg_host, red_tex)];

    let sample = |img: &[u8], x: usize, y: usize| -> [u8; 3] {
        let i = (y * 96 + x) * 4;
        [img[i], img[i + 1], img[i + 2]]
    };

    for quality in [Some(crate::quality::Profile::at(1)), None] {
        frame.quality = quality;

        r.set_item(bg_ref, vec![]);
        r.render_with_effects(&rs, [96, 96], &frame, None);
        r.finish_frame(&rs);
        let without_bg = r.read_frame(&rs).unwrap().2;

        r.set_item(bg_ref, bg_draws.clone());
        r.render_with_effects(&rs, [96, 96], &frame, None);
        r.finish_frame(&rs);
        let with_bg = r.read_frame(&rs).unwrap().2;

        // (a) Foreground green decal at (-2.5, 0, -8) -> pixel ~(33, 48) draws in front of
        // Glass and back-wall blue texture.
        let fg_px = sample(&with_bg, 33, 48);
        assert!(
            fg_px[1] > fg_px[0].saturating_add(60) && fg_px[1] > fg_px[2].saturating_add(60),
            "quality={quality:?}: foreground Transparency==1 green decal should composite in front of Glass and back-wall texture, got rgb={fg_px:?}",
        );

        // (b) Background red decal at (3.5, 0, -12) -> pixel ~(62, 48) is occluded behind Glass
        // via water_depth (must not leak red through Glass).
        let bg_with = sample(&with_bg, 62, 48);
        let bg_without = sample(&without_bg, 62, 48);
        for ch in 0..3 {
            let diff = (bg_with[ch] as i32 - bg_without[ch] as i32).abs();
            assert!(
                diff <= 2,
                "quality={quality:?}: background Transparency==1 red decal leaked behind Glass (ch={ch}, with={bg_with:?}, without={bg_without:?})",
            );
        }

        // (c) Glass pane outside foreground decal -> pixel (48, 12) shows refracted back wall
        // + blue back-wall texture cleanly.
        let glass_px = sample(&with_bg, 48, 12);
        assert!(
            glass_px[2] > glass_px[0].saturating_add(30) && glass_px[2] > glass_px[1].saturating_add(20),
            "quality={quality:?}: Glass pane should refract opaque back wall + blue back-wall texture cleanly, got rgb={glass_px:?}",
        );
    }
}

#[test]
fn depth_tested_adornments_respect_transparent_decals_and_glass() {
    use crate::adorn::{AdornDraw, AdornShading, AdornShape};

    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let cam = crate::camera::Camera {
        pos: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        fov_deg: 90.0,
        ..Default::default()
    };
    let sz = 128usize;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(sz as f32, sz as f32));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);

    let quad = [
        (-0.5f32, -0.5f32),
        (0.5, -0.5),
        (0.5, 0.5),
        (-0.5, -0.5),
        (0.5, 0.5),
        (-0.5, 0.5),
    ];
    let front_quad = r.add_mesh(
        &rs.device,
        &quad.map(|(x, y)| Vec3::new(x, y, 0.5)),
        &[Vec3::Z; 6],
        &quad.map(|(x, y)| glam::Vec2::new(x + 0.5, 0.5 - y)),
    );
    let green_tex = r.add_texture(&rs.device, &rs.queue, 1, 1, &[20, 240, 40, 255]);
    let red_tex = r.add_texture(&rs.device, &rs.queue, 1, 1, &[240, 30, 30, 255]);

    let make_decal = |host: PartDraw, tex: u32| PartDraw {
        custom_mesh: Some(front_quad),
        texture: Some(tex),
        tex_mode: TexMode::Decal,
        color: [1.0, 1.0, 1.0],
        alpha: 1.0,
        material: 0.0,
        material_id: 256,
        cast_shadow: false,
        front: false,
        ..host
    };

    // Opaque neutral grey back wall at z = -14.
    r.set_item(
        Ref::new(),
        vec![PartDraw {
            color: [0.55, 0.55, 0.55],
            alpha: 1.0,
            ..part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -14.0), Vec3::new(40.0, 40.0, 0.2))
        }],
    );
    // Refractive Material::Glass pane (Transparency = 0.5) on the right half (x > 0) at z = -10.
    r.set_item(
        Ref::new(),
        vec![PartDraw {
            material: 3.0,
            material_id: 1568,
            alpha: 0.5,
            color: [0.15, 0.25, 0.4],
            ..part(block, MeshKind::Block, Vec3::new(7.0, 0.0, -10.0), Vec3::new(14.0, 24.0, 0.2))
        }],
    );
    // Foreground Transparency == 1 bright green Decal at z = -8 (top-left: px ~12..52, py ~24..56).
    let fg_host = PartDraw {
        alpha: 0.0,
        ..part(block, MeshKind::Block, Vec3::new(-4.0, 3.0, -8.0), Vec3::new(5.0, 4.0, 0.2))
    };
    r.set_item(Ref::new(), vec![fg_host, make_decal(fg_host, green_tex)]);
    // Background Transparency == 1 bright red Decal at z = -12 (bottom-left: px ~24..61, py ~69..101).
    let bg_host = PartDraw {
        alpha: 0.0,
        ..part(block, MeshKind::Block, Vec3::new(-4.0, -4.0, -12.0), Vec3::new(7.0, 6.0, 0.2))
    };
    r.set_item(Ref::new(), vec![bg_host, make_decal(bg_host, red_tex)]);

    let make_box = |pos: Vec3, scale: Vec3, color: [f32; 4]| AdornDraw {
        xf: Xform { pos, rot: glam::Mat3::IDENTITY },
        scale,
        shape: AdornShape::Box,
        color,
        always_on_top: false,
        shading: AdornShading::Unlit,
    };
    let make_wire = |pos: Vec3, scale: Vec3, color: [f32; 4]| AdornDraw {
        xf: Xform { pos, rot: glam::Mat3::IDENTITY },
        scale,
        shape: AdornShape::WireBox,
        color,
        always_on_top: false,
        shading: AdornShading::Unlit,
    };

    // Case A: Back-wall opaque yellow SelectionBox bar + black WireBox behind foreground green decal.
    // Bar spans px ~10..66, py ~37..49: hidden behind green decal at (32, 43), visible outside at (60, 43).
    let back_yellow = make_box(Vec3::new(-5.5, 4.5, -13.7), Vec3::new(12.0, 2.5, 0.2), [1.0, 1.0, 0.0, 1.0]);
    let back_wire = make_wire(Vec3::new(-5.5, 4.5, -13.6), Vec3::new(6.0, 3.0, 0.2), [0.0, 0.0, 0.0, 1.0]);
    // Case B: Back-wall opaque bright magenta SelectionBox bar behind Glass (px ~76..104, py ~29..48).
    let back_magenta = make_box(Vec3::new(5.5, 5.5, -13.7), Vec3::new(6.0, 4.0, 0.2), [1.0, 0.0, 1.0, 1.0]);
    // Case C1: Foreground opaque cyan SelectionBox bar IN FRONT OF Glass (px ~81..106, py ~83..104).
    let fg_cyan_glass = make_box(Vec3::new(3.5, -3.5, -7.5), Vec3::new(3.0, 2.5, 0.2), [0.0, 1.0, 1.0, 1.0]);
    // Case C2: Foreground opaque cyan SelectionBox bar IN FRONT OF background red decal (px ~33..52, py ~77..94).
    let fg_cyan_decal = make_box(Vec3::new(-2.5, -2.5, -7.5), Vec3::new(2.2, 2.0, 0.2), [0.0, 1.0, 1.0, 1.0]);
    // Case D1: Back-wall semi-transparent bright orange SelectionBox behind Glass (px ~79..101, py ~52..65).
    let back_semi_glass = make_box(Vec3::new(5.5, 1.0, -13.7), Vec3::new(5.0, 2.5, 0.2), [1.0, 0.35, 0.0, 0.5]);
    // Case D2: Back-wall semi-transparent bright orange SelectionBox behind foreground green decal (px ~25..47, py ~48..57).
    let back_semi_decal = make_box(Vec3::new(-5.5, 2.5, -13.7), Vec3::new(4.5, 2.0, 0.2), [1.0, 0.35, 0.0, 0.5]);
    // Case D3: Foreground semi-transparent bright orange SelectionBox IN FRONT OF Glass (px ~69..85, py ~60..76).
    let fg_semi_glass = make_box(Vec3::new(1.5, -0.5, -7.5), Vec3::new(1.8, 1.6, 0.2), [1.0, 0.35, 0.0, 0.5]);

    let all_adorn = [
        back_yellow,
        back_wire,
        back_magenta,
        fg_cyan_glass,
        fg_cyan_decal,
        back_semi_glass,
        back_semi_decal,
        fg_semi_glass,
    ];
    // Control set omitting back_magenta, back_semi_glass, and fg_semi_glass for exact Glass delta checks.
    let control_adorn = [back_yellow, back_wire, fg_cyan_glass, fg_cyan_decal, back_semi_decal];

    let render_adorn = |r: &mut Renderer, quality: Option<crate::quality::Profile>, adorn: &[AdornDraw]| -> Vec<u8> {
        let frame = Frame {
            globals: fl.globals,
            postfx: Default::default(),
            quality,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn,
        };
        r.render_with_effects(&rs, [sz as u32, sz as u32], &frame, None);
        r.finish_frame(&rs);
        r.read_frame(&rs).unwrap().2
    };

    let sample = |img: &[u8], x: usize, y: usize| -> [u8; 3] {
        let i = (y * sz + x) * 4;
        [img[i], img[i + 1], img[i + 2]]
    };

    for quality in [Some(crate::quality::Profile::at(1)), None] {
        let img = render_adorn(&mut r, quality, &all_adorn);
        let ctrl = render_adorn(&mut r, quality, &control_adorn);

        if quality.is_none() {
            if let Ok(path) = std::env::var("RENGE_SAVE_ADORN_TEST_PNG") {
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = image::save_buffer(&path, &img, sz as u32, sz as u32, image::ColorType::Rgba8);
            }
        }

        // Case A: Back-wall opaque yellow SelectionBox + black WireBox behind foreground green decal.
        let a_inside = sample(&img, 32, 43);
        assert!(
            a_inside[1] > a_inside[0].saturating_add(60) && a_inside[1] > a_inside[2].saturating_add(60),
            "quality={quality:?}: Case A failed — back-wall opaque SelectionBox drew over foreground green decal: rgb={a_inside:?}",
        );
        let a_outside = sample(&img, 60, 43);
        assert!(
            a_outside[0] > 150 && a_outside[1] > 150 && a_outside[2] < 80,
            "quality={quality:?}: Case A sanity check failed — back-wall yellow SelectionBox outside decal not visible: rgb={a_outside:?}",
        );

        // Case B: Back-wall opaque magenta SelectionBox behind Glass must be refracted & tinted
        // through Glass (not raw sharp un-tinted magenta on top of Glass, and visibly present vs control).
        let b_with = sample(&img, 90, 38);
        let b_ctrl = sample(&ctrl, 90, 38);
        assert!(
            b_with[0] > b_ctrl[0].saturating_add(25) && b_with[2] > b_ctrl[2].saturating_add(20),
            "quality={quality:?}: Case B failed — back-wall opaque SelectionBox not refracted through Glass (with={b_with:?}, ctrl={b_ctrl:?})",
        );
        // Raw unlit [1, 0, 1] drawn on top of Glass would have R == B >= 210 and G == 0.
        // Behind blue-tinted Glass ([0.15, 0.25, 0.4], alpha=0.5), R is attenuated below B and G > 0.
        assert!(
            b_with[0] < 200 && b_with[2] > b_with[0].saturating_add(15) && b_with[1] > 0,
            "quality={quality:?}: Case B failed — back-wall SelectionBox drew sharp on top of Glass instead of behind it: rgb={b_with:?}",
        );

        // Case C1: Foreground opaque cyan SelectionBox IN FRONT OF Glass.
        let c1 = sample(&img, 94, 94);
        assert!(
            c1[1] > 180 && c1[2] > 180 && c1[0] < 40,
            "quality={quality:?}: Case C1 failed — foreground opaque SelectionBox should draw crisp in front of Glass: rgb={c1:?}",
        );

        // Case C2: Foreground opaque cyan SelectionBox IN FRONT OF background red decal.
        let c2 = sample(&img, 42, 85);
        assert!(
            c2[1] > 180 && c2[2] > 180 && c2[0] < 40,
            "quality={quality:?}: Case C2 failed — foreground opaque SelectionBox should draw crisp in front of background decal: rgb={c2:?}",
        );

        // Case D1: Back-wall semi-transparent orange SelectionBox behind Glass must be occluded
        // by Glass depth via water_depth (zero leak onto Glass).
        let d1_with = sample(&img, 90, 58);
        let d1_ctrl = sample(&ctrl, 90, 58);
        for ch in 0..3 {
            let diff = (d1_with[ch] as i32 - d1_ctrl[ch] as i32).abs();
            assert!(
                diff <= 2,
                "quality={quality:?}: Case D1 failed — back-wall semi-transparent SelectionBox leaked over Glass (ch={ch}, with={d1_with:?}, ctrl={d1_ctrl:?})",
            );
        }

        // Case D2: Back-wall semi-transparent orange SelectionBox behind foreground green decal.
        let d2 = sample(&img, 36, 51);
        assert!(
            d2[1] > d2[0].saturating_add(60) && d2[1] > d2[2].saturating_add(60),
            "quality={quality:?}: Case D2 failed — back-wall semi-transparent SelectionBox drew over foreground green decal: rgb={d2:?}",
        );

        // Case D3: Foreground semi-transparent orange SelectionBox IN FRONT OF Glass must blend over Glass.
        let d3_with = sample(&img, 76, 68);
        let d3_ctrl = sample(&ctrl, 76, 68);
        assert!(
            d3_with[0] > d3_ctrl[0].saturating_add(35),
            "quality={quality:?}: Case D3 failed — foreground semi-transparent SelectionBox should blend over Glass (with={d3_with:?}, ctrl={d3_ctrl:?})",
        );
    }
}

#[test]
fn pixel_probe_captures_passes_and_shader_fragments() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else {
        return;
    };
    let r_opaque = Ref::new();
    let r_trans = Ref::new();
    let opaque = PartDraw {
        color: [0.8, 0.1, 0.1],
        alpha: 1.0,
        ..part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -10.0), Vec3::new(8.0, 8.0, 2.0))
    };
    let trans = PartDraw {
        color: [0.1, 0.2, 0.9],
        alpha: 0.5,
        ..part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -6.0), Vec3::new(8.0, 8.0, 1.0))
    };
    r.set_item(r_opaque, vec![opaque]);
    r.set_item(r_trans, vec![trans]);

    let (backend, tier, samples) = r.pixel_inspect_env_info();
    let armed = r.begin_pixel_capture(
        &rs,
        crate::pixel_probe::CaptureMeta {
            seq: 1,
            viewport_pos: [160.0, 90.0],
            viewport_rect: [0.0, 0.0, 320.0, 180.0],
            uv: [0.5, 0.5],
            texel: [160, 90],
            display_size: [320, 180],
            include_shader_probe: true,
            backend,
            binding_tier: tier,
            msaa_samples: samples,
            lighting_style: "Realistic".into(),
            tonemap: "Default".into(),
            exposure: 1.0,
            world_hits: Vec::new(),
            lighting: None,
            gui_layers: Vec::new(),
        },
    );
    assert!(armed);

    let mut cam = crate::camera::Camera::default();
    cam.pos = Vec3::ZERO;
    cam.yaw = 0.0;
    cam.pitch = 0.0;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 180.0));
    let vp_cull = cam.view_proj(rect);
    let vp_gpu = cam.view_proj_reverse_z_rel(rect);
    let dir = cam.forward();
    let mut globals: Globals = bytemuck::Zeroable::zeroed();
    globals.view_proj = vp_gpu.to_cols_array_2d();
    globals.inv_view_proj = cam.inv_view_proj_rel(rect).to_cols_array_2d();
    globals.cam_pos = [cam.pos.x, cam.pos.y, cam.pos.z, 0.0];
    globals.sun_dir = [0.0, 1.0, 0.0, 1.5];
    globals.sun_color = [1.0, 1.0, 1.0, 0.0];
    globals.ambient = [0.2, 0.2, 0.2, 1.0];
    globals.outdoor = [0.3, 0.3, 0.3, 1.0];
    globals.params = [0.0, 1.0, 0.0, 0.0];
    globals.perf = [2.0, 0.0, 0.0, 0.0];
    let cascades = crate::sun_shadow::cascades(cam.pos, dir, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2);
    let frame = Frame {
        globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: vp_cull,
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: false,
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
    r.render(&rs, [320, 180], &frame);
    r.finish_frame(&rs);
    r.finish_pixel_capture(&rs);
    crate::render_thread::wait();

    let mut res = None;
    for _ in 0..20 {
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(got) = r.poll_pixel_capture(&rs) {
            res = Some(got);
            break;
        }
    }
    let res = res.expect("pixel capture result should arrive");
    assert_eq!(res.loupe_size, crate::pixel_probe::LOUPE_SIZE);
    assert_eq!(res.loupe_rgba.len(), (9 * 9 * 4) as usize);

    let scene_tap = res.passes.iter().find(|p| p.id == "scene").expect("scene tap");
    assert!(scene_tap.ran, "scene pass should run");
    let post_tap = res.passes.iter().find(|p| p.id == "postfx_image").expect("post tap");
    assert!(post_tap.ran && post_tap.changed, "postfx_image should run and write display");

    // Verify final_srgb matches actual display buffer pixel at (160, 90)
    if let Some((w, _h, px)) = r.read_frame(&rs) {
        let i = (90 * w as usize + 160) * 4;
        assert_eq!(res.final_srgb, [px[i], px[i + 1], px[i + 2], px[i + 3]]);
    }

    if r.pixel_probe.shader_probe_supported() {
        let probe = res.shader_probe.as_ref().expect("shader probe should be present");
        assert!(
            probe.overdraw_count >= 2,
            "expected >= 2 fragments (opaque + transparent), got {}",
            probe.overdraw_count
        );
        let part_frags: Vec<_> = probe.fragments.iter().filter(|f| f.stage == "part").collect();
        assert!(part_frags.len() >= 2, "expected opaque + transparent part fragments, got {part_frags:?}");
        let red = part_frags
            .iter()
            .find(|f| (f.albedo[0] - 0.8).abs() < 0.02 && f.alpha > 0.99)
            .expect("opaque red part fragment");
        assert!((red.output_linear[0] - 0.4).abs() < 0.02, "expected 0.8*(0.2+0.3)=0.4, got {:?}", red.output_linear);
        let blue = part_frags
            .iter()
            .find(|f| (f.albedo[2] - 0.9).abs() < 0.02 && (f.alpha - 0.5).abs() < 0.02)
            .expect("transparent blue part fragment");
        assert!(blue.flags.iter().any(|fl| fl == "Transparent"));
    }
}

/// A moving part above the view (the camera looks down at the floor
/// under it) is not drawn, but its shadow falls in view: it is drawn
/// into the sun's cascades all the same.
#[test]
fn moving_caster_outside_the_view_still_casts_into_it() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else {
        eprintln!("no GPU adapter here: skipped");
        return;
    };
    let cam = Vec3::new(0.0, 5.0, 30.0);
    let dir = (Vec3::ZERO - cam).normalize();
    r.set_item(Ref::new(), vec![part(block, MeshKind::Block, Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 1.0, 200.0))]);
    let roof = part(block, MeshKind::Block, Vec3::new(0.0, 80.0, 0.0), Vec3::new(10.0, 2.0, 10.0));
    let caster = Ref::new();
    r.set_item(caster, vec![roof]);
    // (moved: drawn per frame, not batched)
    let moved = Xform { pos: roof.xf.pos + Vec3::X * 0.5, rot: roof.xf.rot };
    assert!(r.move_item(caster, roof.xf, moved));
    let stats = draw(&mut r, &rs, cam, dir);
    assert!(!sphere_visible(&frustum(Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0) * Mat4::look_to_rh(cam, dir, Vec3::Y)), moved.pos, radius_of(&roof)));
    assert_eq!(stats.shadow_only, 1, "{stats:?}");
    assert!(stats.shadow_casters >= 1, "{stats:?}");
}

/// Culling is decided on the frame's own camera: a part behind a wall,
/// or out of view, is drawn in the very frame the camera moves to see it.
#[test]
fn part_revealed_by_camera_motion_is_drawn_that_frame() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else {
        eprintln!("no GPU adapter here: skipped");
        return;
    };
    r.set_item(Ref::new(), vec![part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -25.0), Vec3::new(100.0, 100.0, 4.0))]);
    r.set_item(Ref::new(), vec![part(block, MeshKind::Ball, Vec3::new(40.0, 0.0, -50.0), Vec3::splat(4.0))]);
    // Behind the wall: the ball's batch is occluded (once both parts are
    // in their cells' batches; the worker sorts them a frame or two on).
    let mut hidden = draw(&mut r, &rs, Vec3::ZERO, -Vec3::Z);
    let t0 = std::time::Instant::now();
    while !r.statics_settled() {
        assert!(t0.elapsed().as_secs() < 20, "cells never settled");
        std::thread::sleep(std::time::Duration::from_millis(5));
        hidden = draw(&mut r, &rs, Vec3::ZERO, -Vec3::Z);
    }
    assert_eq!(hidden.drawn_instances, 1, "{hidden:?}");
    assert!(hidden.culled_batches >= 1, "{hidden:?}");
    // Stepped past the wall's edge: wall and ball, this frame.
    let seen = draw(&mut r, &rs, Vec3::new(70.0, 0.0, 0.0), -Vec3::Z);
    assert_eq!(seen.drawn_instances, 2, "{seen:?}");
    // Turned away, then back: out of view, then drawn again at once.
    let away = draw(&mut r, &rs, Vec3::new(70.0, 0.0, 0.0), Vec3::Z);
    assert_eq!(away.drawn_instances, 0, "{away:?}");
    let back = draw(&mut r, &rs, Vec3::new(70.0, 0.0, 0.0), -Vec3::Z);
    assert_eq!(back.drawn_instances, 2, "{back:?}");
}

#[test]
fn local_light_shadow_blur_renders_cleanly_on_gpu() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else {
        return;
    };
    if r.reduced || r.lshadow.disabled {
        return;
    }
    // Floor + diagonal caster bar + shadowed PointLight above.
    r.set_item(Ref::new(), vec![part(block.clone(), MeshKind::Block, Vec3::new(0.0, 0.0, 0.0), Vec3::new(30.0, 1.0, 30.0))]);
    let mut bar = part(block.clone(), MeshKind::Block, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.4, 0.4, 12.0));
    bar.xf.rot = glam::Mat3::from_rotation_y(0.6);
    r.set_item(Ref::new(), vec![bar]);

    let cam = Vec3::new(0.0, 12.0, 14.0);
    let dir = (Vec3::new(0.0, 0.5, 0.0) - cam).normalize();
    let view = Mat4::look_to_rh(cam, dir, Vec3::Y);
    let view_rel = Mat4::look_to_rh(Vec3::ZERO, dir, Vec3::Y);
    let proj = Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0);
    let mut globals: Globals = bytemuck::Zeroable::zeroed();
    globals.view_proj = (proj * view_rel).to_cols_array_2d();
    globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
    globals.bloom[2] = 1.0; // GlobalShadows on
    globals.params = [1.0, 1.0, 0.0, 0.0];
    globals.perf = [2.0, 0.0, 0.0, 0.0];
    let light = LightRaw {
        pos_range: [2.0, 8.0, 2.0, 24.0],
        color: [4.0, 4.0, 4.0, 0.0], // PointLight
        dir: [0.0, -1.0, 0.0, 0.0],
        surface_u: [1.0, 0.0, 0.0, 0.0],
        surface_v: [0.0, 0.0, 1.0, 0.0],
        extra: [0.0, 0.0, 1.0, 0.0], // shadows=true, slot=0
    };
    let cascades = crate::sun_shadow::cascades(cam, dir, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2);
    let frame = Frame {
        globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: proj * view,
        fov_y: 1.0,
        lights: &[light],
        shadows: true,
        immediate_shadows: true,
        sun_cascades: cascades,
        lines: &[],
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };
    let scope = rs.device.push_error_scope(wgpu::ErrorFilter::Validation);
    r.render(&rs, [320, 180], &frame);
    r.finish_frame(&rs);
    crate::render_thread::wait();
    let err = pollster::block_on(scope.pop());
    assert!(err.is_none(), "wgpu validation error in local light shadow blur pass: {err:?}");
    assert!(r.lshadow.planner.is_drawn(0), "slot 0 should be drawn");
    assert!(r.lshadow.work.is_some(), "compact local shadow work resources should be active");
    // Verify the rendered frame actually casts a dark shadow on the lit floor
    // (checks end-to-end R16Float linear depth -> EVSM H+V blur -> sampling).
    let (_, _, px) = r.read_frame(&rs).expect("read_frame");
    let mut min_luma = 255u8;
    let mut max_luma = 0u8;
    for c in px.chunks_exact(4) {
        let l = ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8;
        min_luma = min_luma.min(l);
        max_luma = max_luma.max(l);
    }
    assert!(max_luma > min_luma.saturating_add(20), "expected lit & shadowed floor contrast, got min={min_luma} max={max_luma}");
}

/// The scene drawn smaller and put together again looks as when drawn in
/// full, with glass, a highlight partly behind a wall and the glow of a thin
/// strip; turned off, the upscaler is gone.
#[test]
fn upscaling_keeps_the_picture_and_costs_nothing_when_off() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let strip = part(block.clone(), MeshKind::Block, Vec3::new(3.0, 9.0, -20.0), Vec3::new(10.0, 0.5, 0.5));
    r.set_item(Ref::new(), vec![PartDraw { color: [1.0; 3], material: 1.0, ..strip }]);
    let mut put = |pos, size, color, alpha| {
        let id = Ref::new();
        r.set_item(id, vec![PartDraw { color, alpha, ..part(block.clone(), MeshKind::Block, pos, size) }]);
        id
    };
    put(Vec3::new(0.0, -5.0, -20.0), Vec3::new(60.0, 1.0, 40.0), [0.5; 3], 1.0);
    put(Vec3::new(-4.0, 0.0, -12.0), Vec3::new(6.0, 8.0, 1.0), [0.8, 0.2, 0.1], 1.0);
    put(Vec3::new(7.0, 0.0, -10.0), Vec3::new(4.0, 6.0, 0.2), [0.2, 0.4, 0.9], 0.5);
    let marked = put(Vec3::new(0.0, 0.0, -18.0), Vec3::new(9.0, 5.0, 2.0), [0.2, 0.7, 0.3], 1.0);
    let marks = [crate::highlight::HighlightDraw {
        items: vec![marked],
        fill: [1.0, 1.0, 0.0, 0.5],
        outline: [1.0; 4],
        on_top: false,
        outline_px: 0.0,
        include_invisible: false,
    }];
    let cam = crate::camera::Camera { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 70.0, ..Default::default() };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0));
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&renge_core::doc::Document::new_place(), &cam, rect, 0, false, &irr, &irr);
    let frame = Frame {
        globals: fl.globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: cam.view_proj(rect),
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: false,
        immediate_shadows: true,
        sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
        lines: &[],
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };
    let mut draw = |r: &mut Renderer, how, frames| {
        r.upscaling = Some(how);
        let scope = rs.device.push_error_scope(wgpu::ErrorFilter::Validation);
        for _ in 0..frames {
            r.render(&rs, [960, 640], &frame);
            r.finish_frame_with_overlays(&rs, &[], &marks);
        }
        crate::render_thread::wait();
        let err = pollster::block_on(scope.pop());
        assert!(err.is_none(), "{how}: {err:?}");
        let (w, h, px) = r.read_frame(&rs).unwrap();
        assert_eq!((w, h), (960, 640), "{how}");
        px
    };
    // How much brighter it is just above the strip than beside it.
    let glow = |px: &[u8]| {
        let sum = |x: usize| (92..104).flat_map(|y| (x..x + 80).map(move |x| (y * 960 + x) * 4 + 1)).map(|i| i32::from(px[i])).sum::<i32>();
        sum(510) - sum(120)
    };
    let full = draw(&mut r, "off", 2);
    assert!(glow(&full) > 1000, "the strip has no glow: {}", glow(&full));
    assert!(r.upscaler.is_none() && !r.motion.wanted);
    for how in ["native", "quality", "balanced", "performance"] {
        let px = draw(&mut r, how, 40);
        let drawn = r.target.as_ref().unwrap().size;
        assert!(if how == "native" { drawn == [960, 640] } else { drawn[0] < 660 && drawn[1] < 440 }, "{how}: {drawn:?}");
        let off = full.chunks_exact(4).zip(px.chunks_exact(4)).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 40)).count();
        // (edges are smoothed another way)
        assert!(off * 100 < full.len() / 4 * 3, "{how}: {off} pixels are another color");
            assert!(glow(&px) * 2 > glow(&full), "{how}: the glow is {} and {} in full", glow(&px), glow(&full));
    }
    assert!(draw(&mut r, "off", 2) == full, "off is not as before");
    assert!(r.upscaler.is_none() && !r.motion.wanted);
}

/// Arms held into a wall show when drawn in front, in their own order, on
/// every shading detail and when the picture is built from smaller ones.
#[test]
fn a_part_drawn_in_front_shows_through_a_wall() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let (wall, gun, hand) = (Ref::new(), Ref::new(), Ref::new());
    let put = |r: &mut Renderer, id, z: f32, size: f32, color: [f32; 3], front: bool| {
        let d = part(block.clone(), MeshKind::Block, Vec3::new(0.0, 0.0, z), Vec3::new(size, size, 0.5));
        r.set_item(id, vec![PartDraw { color, front, cast_shadow: !front, ..d }]);
    };
    let cam = crate::camera::Camera { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 70.0, ..Default::default() };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 320.0));
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&renge_core::doc::Document::new_place(), &cam, rect, 0, false, &irr, &irr);
    // The strongest color (red, green, blue: 0, 1, 2) in the middle, where the
    // hand is before the gun, and beside the hand on the gun.
    let see = |r: &mut Renderer, detail: f32, how: &'static str| {
        let mut globals = fl.globals;
        globals.perf[0] = detail;
        globals.low_outdoor[3] = if detail < 0.5 { 1.0 } else { 0.0 };
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        r.upscaling = Some(how);
        let scope = rs.device.push_error_scope(wgpu::ErrorFilter::Validation);
        for _ in 0..12 {
            r.render(&rs, [320, 320], &frame);
            r.finish_frame(&rs);
        }
        crate::render_thread::wait();
        let err = pollster::block_on(scope.pop());
        assert!(err.is_none(), "{how}: {err:?}");
        let (_, _, px) = r.read_frame(&rs).unwrap();
        let strongest = |x: usize| {
            let p = &px[(160 * 320 + x) * 4..][..3];
            (0..3).max_by_key(|&i| p[i]).unwrap()
        };
        (strongest(160), strongest(202))
    };
    put(&mut r, wall, -2.0, 30.0, [0.8, 0.05, 0.05], false);
    for (detail, how) in [(2.0, "off"), (1.0, "off"), (0.0, "off"), (2.0, "quality"), (2.0, "native")] {
        for front in [false, true] {
            put(&mut r, gun, -5.0, 3.0, [0.05, 0.8, 0.05], front);
            put(&mut r, hand, -4.0, 1.0, [0.05, 0.05, 0.8], front);
            let want = if front { (2, 1) } else { (0, 0) };
            assert_eq!(see(&mut r, detail, how), want, "detail {detail}, upscaling {how}, in front {front}");
        }
    }
}

/// The shaders without the engine's constants hold the same number.
#[test]
fn front_depths_begin_at_the_same_place_in_every_shader() {
    let line = format!("FRONT_DEPTH: f32 = {:?};", renge_core::mech::FRONT_DEPTH);
    for src in [include_str!("../../postfx_depth.wgsl"), include_str!("../../custom_shader/screen.wgsl"), include_str!("../../mirror.wgsl")] {
        assert!(src.contains(&line), "{line}");
    }
}

/// Sharper lamp shadows are bigger maps for as many lamps, made when a lamp
/// next needs them.
#[test]
fn lamp_shadow_maps_grow_with_the_setting() {
    use renge_core::mech::{LSHADOW_ATLAS, LSHADOW_FACE, LSHADOW_SCALE};
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, _)) = setup() else { return };
    if r.reduced || r.lshadow.disabled || r.lshadow.desired_scale < LSHADOW_SCALE[0] {
        return;
    }
    for scale in [LSHADOW_SCALE[1], LSHADOW_SCALE[0]] {
        r.lshadow.set_scale(&r.caps, scale);
        assert!(r.lshadow.ensure_allocated(&rs.device), "{scale}: no new maps");
        assert_eq!((r.lshadow.atlas_side, r.lshadow.unit), (LSHADOW_ATLAS * scale, LSHADOW_FACE * scale));
        r.lshadow.set_scale(&r.caps, scale);
        assert!(!r.lshadow.ensure_allocated(&rs.device), "{scale}: made again for nothing");
    }
}

/// A lamp in a dark room lights the floor on every shading detail, about
/// as brightly, and a wall between them keeps its light out on each.
#[test]
fn a_lamp_lights_the_floor_alike_on_every_shading_detail() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    if r.reduced || r.lshadow.disabled {
        return;
    }
    let boxes = [
        (Vec3::new(0.0, -2.0, 0.0), Vec3::new(120.0, 4.0, 120.0)),
        (Vec3::new(16.0, 16.0, 0.0), Vec3::new(8.0, 32.0, 120.0)),
    ];
    for (pos, size) in boxes {
        r.set_item(Ref::new(), vec![part(block.clone(), MeshKind::Block, pos, size)]);
    }
    let lamp = LightRaw {
        pos_range: [-8.0, 14.0, 0.0, 60.0],
        color: [3.0, 3.0, 3.0, 0.0],
        dir: [0.0, -1.0, 0.0, 0.0],
        surface_u: [1.0, 0.0, 0.0, 0.0],
        surface_v: [0.0, 0.0, 1.0, 0.0],
        extra: [0.0, 0.0, 1.0, 0.0],
    };
    // The same lamp as a spot light, aimed at the floor behind the wall.
    let aim = Vec3::new(44.0, -14.0, 0.0).normalize();
    let spot = LightRaw { color: [3.0, 3.0, 3.0, 1.0], dir: aim.extend(0.707).to_array(), ..lamp };
    let origin = [-128, -32, -128];
    let prims: Vec<crate::lightgrid::GridPrim> = boxes
        .iter()
        .map(|&(pos, size)| {
            let rot = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            (crate::lightgrid::Prim { kind: crate::lightgrid::Kind::Block, size, rot, pos, transparency: 0.0 }, None)
        })
        .collect();
    // The mean brightness of the floor straight below the camera.
    let mut floor = |light: LightRaw, x: f32, detail: f32| {
        let mut build = crate::lightgrid::build_grid(origin, &prims, None, true, Vec3::Y, &[light], None);
        r.upload_lightgrid(crate::lightgrid_gpu::GridUpload::of_build(&rs.device, &mut build));
        let cam = Vec3::new(x, 12.0, 0.0);
        let view = Mat4::look_to_rh(cam, -Vec3::Y, Vec3::Z);
        let proj = Mat4::perspective_rh(0.5, 16.0 / 9.0, 0.1, 1000.0);
        let mut globals: Globals = bytemuck::Zeroable::zeroed();
        globals.view_proj = (proj * Mat4::look_to_rh(Vec3::ZERO, -Vec3::Y, Vec3::Z)).to_cols_array_2d();
        globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
        globals.bloom[2] = 1.0; // GlobalShadows on
        globals.params = [1.0, 1.0, 0.0, 0.0];
        globals.perf = [detail, 0.0, 0.0, 0.0];
        globals.lightgrid = [origin[0] as f32, origin[1] as f32, origin[2] as f32, renge_core::mech::LIGHTGRID_NORMAL_OFFSET];
        globals.low_outdoor[3] = if detail < 0.5 { 1.0 } else { 0.0 };
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: proj * view,
            fov_y: 0.5,
            lights: &[light],
            shadows: true,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam, -Vec3::Y, [0.25 * 16.0 / 9.0, 0.25], Vec3::Y, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        for _ in 0..2 {
            r.render(&rs, [160, 90], &frame);
            r.finish_frame(&rs);
        }
        let (_, _, px) = r.read_frame(&rs).expect("read_frame");
        let sum: u64 = px.chunks_exact(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum();
        sum as f32 / (px.len() / 4 * 3) as f32
    };
    let high = floor(lamp, -8.0, 2.0);
    assert!(high > 40.0, "High: the lamp lights the floor, got {high}");
    for (name, detail) in [("Medium", 1.0), ("Low", 0.0)] {
        let lit = floor(lamp, -8.0, detail);
        assert!((lit / high - 1.0).abs() < 0.25, "{name} floor {lit}, High {high}");
        for (kind, light) in [("lamp", lamp), ("spot light", spot)] {
            let behind = floor(light, 36.0, detail);
            assert!(behind < high * 0.1, "{name} {kind}: floor behind the wall {behind}, High in front {high}");
        }
    }
}

/// A mirror of a floor shows the red wall behind it from the second frame on,
/// where the setting has reflections, and nothing of it otherwise.
#[test]
fn a_shiny_floor_reflects_the_wall_behind_it() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    if r.reduced {
        return;
    }
    let mut floor = part(block.clone(), MeshKind::Block, Vec3::new(0.0, -2.0, -30.0), Vec3::new(80.0, 4.0, 60.0));
    floor.reflectance = 1.0;
    let mut wall = part(block, MeshKind::Block, Vec3::new(0.0, 20.0, -61.0), Vec3::new(80.0, 40.0, 2.0));
    wall.color = [1.0, 0.0, 0.0];
    r.set_item(Ref::new(), vec![floor]);
    r.set_item(Ref::new(), vec![wall]);
    let cam = Vec3::new(0.0, 6.0, 0.0);
    let dir = Vec3::new(0.0, -0.2, -1.0).normalize();
    let red = |r: &mut Renderer, level: u8| {
        let proj = Mat4::perspective_infinite_reverse_rh(1.0, 16.0 / 9.0, renge_core::mech::NEAR);
        let mut globals: Globals = bytemuck::Zeroable::zeroed();
        let rel = proj * Mat4::look_to_rh(Vec3::ZERO, dir, Vec3::Y);
        globals.view_proj = rel.to_cols_array_2d();
        globals.inv_view_proj = rel.inverse().to_cols_array_2d();
        globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
        globals.ambient = [1.0, 1.0, 1.0, 0.0];
        globals.params = [0.0, 1.0, 0.0, 0.0];
        globals.perf = [2.0, 0.0, 0.0, 0.0];
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: Some(crate::quality::Profile::at(level)),
            cull_view_proj: Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0) * Mat4::look_to_rh(cam, dir, Vec3::Y),
            fov_y: 1.0,
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam, dir, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        for _ in 0..3 {
            r.render(&rs, [320, 180], &frame);
            r.finish_frame(&rs);
        }
        let (w, _, px) = r.read_frame(&rs).expect("read_frame");
        let w = w as usize;
        move |y: usize| {
            let i = (y * w + w / 2) * 4;
            px[i] as i32 - px[i + 1] as i32
        }
    };
    // Where the floor reflects wall that is in the picture (the camera sees
    // 17 degrees above the horizon): every row, or stripes would pass.
    let on = red(&mut r, 21);
    let least = (82..92).map(&on).min().unwrap();
    assert!(least > 60, "the floor is hardly red: {:?}", (82..92).map(&on).collect::<Vec<_>>());
    // Nearer, it reflects what is above the picture: the surroundings.
    assert!(on(150) < 10, "red from outside the picture: {}", on(150));
    let off = red(&mut r, 18);
    let most = (82..92).map(&off).max().unwrap();
    assert!(most < 10, "red without reflections: {most}");
    assert!(r.mirror.is_none(), "off still keeps the last frame");
}

/// A low box beside a lamp darkens the floor right behind it, where the setting
/// has contact shadows, and nothing further away.
#[test]
fn a_low_box_shades_the_floor_where_it_stands() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    if r.reduced {
        return;
    }
    // Without its shadow map, which would shade the same place.
    r.lshadow.disabled = true;
    for (pos, size) in [
        (Vec3::new(0.0, -2.0, 0.0), Vec3::new(60.0, 4.0, 60.0)),
        (Vec3::new(0.0, 0.25, -6.0), Vec3::new(1.0, 0.5, 4.0)),
    ] {
        r.set_item(Ref::new(), vec![part(block.clone(), MeshKind::Block, pos, size)]);
    }
    let lamp = LightRaw {
        pos_range: [-8.0, 6.0, -6.0, 60.0],
        color: [3.0, 3.0, 3.0, 0.0],
        dir: [0.0, -1.0, 0.0, 0.0],
        surface_u: [1.0, 0.0, 0.0, 0.0],
        surface_v: [0.0, 0.0, 1.0, 0.0],
        extra: [0.0, 0.0, 1.0, 0.0],
    };
    // The floor at x, in the middle of the picture.
    let mut floor = |level: u8, x: f32| {
        let cam = Vec3::new(x, 5.0, 0.0);
        let dir = (Vec3::new(x, 0.0, -6.0) - cam).normalize();
        let proj = Mat4::perspective_infinite_reverse_rh(1.0, 16.0 / 9.0, renge_core::mech::NEAR);
        let mut globals: Globals = bytemuck::Zeroable::zeroed();
        let rel = proj * Mat4::look_to_rh(Vec3::ZERO, dir, Vec3::Y);
        globals.view_proj = rel.to_cols_array_2d();
        globals.inv_view_proj = rel.inverse().to_cols_array_2d();
        globals.cam_pos = [cam.x, cam.y, cam.z, 0.0];
        globals.params = [1.0, 1.0, 0.0, 0.0];
        globals.env_spec[2] = 1.0; // Realistic lighting
        globals.sun_dir = [0.0, 1.0, 0.0, 0.0];
        globals.perf = [2.0, 0.0, 0.0, 0.0];
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: Some(crate::quality::Profile::at(level)),
            cull_view_proj: Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0) * Mat4::look_to_rh(cam, dir, Vec3::Y),
            fov_y: 1.0,
            lights: &[lamp],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam, dir, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        for _ in 0..3 {
            r.render(&rs, [640, 360], &frame);
            r.finish_frame(&rs);
        }
        let (w, h, px) = r.read_frame(&rs).expect("read_frame");
        i32::from(px[(h as usize / 2 * w as usize + w as usize / 2) * 4])
    };
    let (off, on) = (floor(18, 0.75), floor(21, 0.75));
    assert!(off > 40, "the lamp doesn't light the floor: {off}");
    assert!(on * 2 < off, "no shadow behind the box: {on}, without the setting {off}");
    let (off, on) = (floor(18, 4.0), floor(21, 4.0));
    assert!(on.abs_diff(off) < 4, "the open floor went from {off} to {on}");
}

/// Haze shows a lamp's light in the air, only where the haze is, and not
/// through a wall in front of it; without any there is nothing to draw it with.
#[test]
fn haze_shows_a_lamp_in_the_air_but_not_through_a_wall() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    if r.reduced || r.tight || !r.caps.haze() {
        return;
    }
    let mut d = renge_core::doc::Document::empty();
    d.ensure_services();
    let ws = d.workspace().unwrap();
    d.insert(ws, renge_core::haze_class::area([0.0, 0.0, -20.0], [16.0, 16.0, 16.0]));
    let areas = crate::haze::Areas::default().gather(&mut d, Vec3::ZERO);
    assert_eq!(areas.len(), 1);
    let lamp = LightRaw {
        pos_range: [0.0, 3.0, -20.0, 40.0],
        color: [3.0, 3.0, 3.0, 0.0],
        dir: [0.0, -1.0, 0.0, 0.0],
        surface_u: [1.0, 0.0, 0.0, 0.0],
        surface_v: [0.0, 0.0, 1.0, 0.0],
        extra: [0.0, 0.0, 0.0, -1.0],
    };
    // The middle of the picture, looking along -z, and a place left of the haze.
    let look = |r: &mut Renderer| {
        let proj = Mat4::perspective_infinite_reverse_rh(1.0, 16.0 / 9.0, renge_core::mech::NEAR);
        let mut globals: Globals = bytemuck::Zeroable::zeroed();
        let rel = proj * Mat4::look_to_rh(Vec3::ZERO, -Vec3::Z, Vec3::Y);
        globals.view_proj = rel.to_cols_array_2d();
        globals.inv_view_proj = rel.inverse().to_cols_array_2d();
        globals.params = [1.0, 1.0, 0.0, 0.0];
        globals.env_spec[2] = 1.0; // Realistic lighting
        globals.sun_dir = [0.0, 1.0, 0.0, 0.0];
        globals.perf = [2.0, 0.0, 0.0, 0.0];
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: Some(crate::quality::Profile::at(21)),
            cull_view_proj: Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 1000.0) * Mat4::look_to_rh(Vec3::ZERO, -Vec3::Z, Vec3::Y),
            fov_y: 1.0,
            lights: &[lamp],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(Vec3::ZERO, -Vec3::Z, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        for _ in 0..4 {
            r.render(&rs, [640, 360], &frame);
            r.finish_frame(&rs);
        }
        let (w, h, px) = r.read_frame(&rs).expect("read_frame");
        [w as usize / 2, w as usize / 16].map(|x| i32::from(px[(h as usize / 2 * w as usize + x) * 4]))
    };
    // A dark wall far behind, to look at.
    r.set_item(Ref::new(), vec![part(block.clone(), MeshKind::Block, Vec3::new(0.0, 0.0, -90.0), Vec3::new(200.0, 200.0, 4.0))]);
    let [clear, clear_aside] = look(&mut r);
    assert!(r.haze.is_none());
    r.set_haze(areas);
    let [hazy, hazy_aside] = look(&mut r);
    assert!(hazy > clear + 15, "no light in the haze: {hazy}, without it {clear}");
    assert!((hazy_aside - clear_aside).abs() < 4, "haze outside its area: {clear_aside} became {hazy_aside}");
    r.set_item(Ref::new(), vec![part(block.clone(), MeshKind::Block, Vec3::new(0.0, 0.0, -8.0), Vec3::new(60.0, 40.0, 1.0))]);
    let [behind, _] = look(&mut r);
    r.set_haze(Vec::new());
    let [wall, _] = look(&mut r);
    assert!(r.haze.is_none(), "kept with nothing to draw");
    assert!((behind - wall).abs() < 4, "haze behind a wall shows through it: {wall} became {behind}");
}

/// Shader constants that say "mech::NAME" match that value.
#[test]
fn lamp_constants_match_mech() {
    let shader = crate::shaders::SCENE;
    use renge_core::mech;
    for (name, value) in [
        ("METAL_LOW_SHARE", mech::METAL_LOW_SHARE),
        ("GRID_OPEN_GAIN", mech::GRID_OPEN_GAIN),
        ("LAMP_NEAR_GAIN", mech::LAMP_NEAR_GAIN),
        ("GRID_CONE_WIDEN", mech::GRID_CONE_WIDEN),
        ("GRID_CONE_BLUR", mech::GRID_CONE_BLUR),
        ("GRID_CONE_LEAST", mech::GRID_CONE_LEAST),
        ("LAMP_NEAR", mech::LAMP_NEAR),
        ("LAMP_NEAR_SHARE", mech::LAMP_NEAR_SHARE),
    ] {
        let line = format!("const {name}: f32 = {value:?};");
        assert!(shader.contains(&line), "shaders/scene lacks `{line}`");
    }
}

/// Studio's part shaders and depth pass apply zero per-part depth bias. Two
/// coplanar cylinders of different radii must therefore Z-fight visibly
/// rather than one artificially masking the other.
#[test]
fn coplanar_cylinders_show_z_fighting_without_per_part_depth_bias() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let rot = glam::Mat3::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let mut dark = part(block, MeshKind::Cylinder, Vec3::new(0.0, -2.0, 0.0), Vec3::new(4.0, 436.0, 436.0));
    dark.xf.rot = rot;
    dark.color = [0.1, 0.05, 0.05];
    let mut white = part(block, MeshKind::Cylinder, Vec3::new(0.0, -3.0, 0.0), Vec3::new(6.0, 420.0, 420.0));
    white.xf.rot = rot;
    white.color = [1.0, 1.0, 1.0];
    r.set_item(Ref::new(), vec![dark]);
    r.set_item(Ref::new(), vec![white]);

    let cam_pos = Vec3::new(-21.50, 11.63, 142.11);
    let look = Vec3::new(-24.0, 0.0, 96.0);
    let dir = (look - cam_pos).normalize();
    let mut cam = crate::camera::Camera::default();
    cam.pos = cam_pos;
    cam.yaw = (-dir.x).atan2(-dir.z);
    cam.pitch = dir.y.clamp(-0.99, 0.99).asin();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256.0, 144.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.6); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);
    let frame = Frame {
        globals: fl.globals,
        postfx: Default::default(),
        quality: None,
        cull_view_proj: cam.view_proj(rect),
        fov_y: cam.fov_deg.to_radians(),
        lights: &[],
        shadows: false,
        immediate_shadows: false,
        sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [0.5, 0.5], fl.sun, 0.2),
        lines: &[],
        sky: false,
        water: Default::default(),
        clouds: None,
        probe: None,
        wireframe: false,
        adorn: &[],
    };
    r.render(&rs, [256, 144], &frame);
    r.finish_frame(&rs);
    crate::render_thread::wait();
    let (_, _, px) = r.read_frame(&rs).expect("read_frame");
    let (mut dark_px, mut bright_px) = (0usize, 0usize);
    // Sample lower half (strictly inside both cylinders' 210-stud overlap).
    for y in 72..144 {
        for x in 0..256 {
            let o = (y * 256 + x) * 4;
            let luma = (px[o] as u16 + px[o + 1] as u16 + px[o + 2] as u16) / 3;
            if luma < 80 {
                dark_px += 1;
            } else if luma > 160 {
                bright_px += 1;
            }
        }
    }
    assert!(
        dark_px > 200 && bright_px > 200,
        "expected both coplanar cylinders to show (Z-fighting parity with Studio), got dark_px={dark_px}, bright_px={bright_px}"
    );
}

#[test]
fn sun_shadow_edges_stay_stable_across_cascade_camera_shifts() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let floor = PartDraw {
        color: [0.75, 0.75, 0.75],
        ..part(block.clone(), MeshKind::Block, Vec3::new(0.0, -0.5, -10.0), Vec3::new(40.0, 1.0, 40.0))
    };
    // High enough that the caster casts onto the floor in view without
    // needing its own body to provide luma contrast.
    let caster = PartDraw {
        color: [0.75, 0.75, 0.75],
        ..part(block, MeshKind::Ball, Vec3::new(2.0, 6.0, -10.0), Vec3::splat(4.0))
    };
    r.set_item(Ref::new(), vec![floor]);
    r.set_item(Ref::new(), vec![caster]);

    let cam = crate::camera::Camera {
        pos: Vec3::new(0.0, 9.0, 0.0),
        yaw: 0.0,
        pitch: -0.65,
        fov_deg: 70.0,
        ..Default::default()
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256.0, 144.0));
    let doc = renge_core::doc::Document::new_place();
    let irr = [Vec3::splat(0.4); 6];
    let fl = crate::lighting::globals(&doc, &cam, rect, 0, false, &irr, &irr);
    let aspect = rect.width() / rect.height();
    let tan_y = (cam.fov_deg.to_radians() * 0.5).tan();

    let render_pose = |r: &mut Renderer, c_pos: Vec3, c_fwd: Vec3, shadows: bool, divisor: u32| -> Vec<u8> {
        let mut cascades = crate::sun_shadow::cascades(c_pos, c_fwd, [tan_y * aspect, tan_y], fl.sun, 0.0);
        if divisor > 1 {
            for c in &mut cascades {
                c.tile /= divisor;
            }
        }
        let mut globals = fl.globals;
        globals.bloom[2] = if shadows { 1.0 } else { 0.0 };
        (globals.sun_casc, globals.sun_sphere, globals.sun_rect) = crate::sun_shadow::uniforms(&cascades);
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: Some(crate::quality::Profile::at(21)),
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows,
            immediate_shadows: true,
            sun_cascades: cascades,
            lines: &[],
            adorn: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
        };
        r.render(&rs, [256, 144], &frame);
        r.finish_frame(&rs);
        crate::render_thread::wait();
        r.read_frame(&rs).expect("read_frame").2
    };

    let unshadowed = render_pose(&mut r, cam.pos, cam.forward(), false, 1);
    for divisor in [1u32, 2] {
        let base = render_pose(&mut r, cam.pos, cam.forward(), true, divisor);
        let shadowed_px = base
            .chunks_exact(4)
            .zip(unshadowed.chunks_exact(4))
            .filter(|(a, b)| b[0].saturating_sub(a[0]) > 25)
            .count();
        assert!(
            shadowed_px > 200,
            "divisor={divisor}: expected visible sun shadow on floor, got shadowed_px={shadowed_px}"
        );

        let probes = [
            (cam.pos + Vec3::new(0.23, 0.0, -0.17), (cam.forward() + Vec3::new(0.06, -0.02, 0.0)).normalize()),
            (cam.pos + Vec3::new(-0.41, 0.12, 0.29), (cam.forward() + Vec3::new(-0.08, 0.03, 0.0)).normalize()),
        ];
        for (idx, (p, f)) in probes.into_iter().enumerate() {
            let img = render_pose(&mut r, p, f, true, divisor);
            let mut max_diff = 0u8;
            let mut changed_px = 0usize;
            for (a, b) in base.chunks_exact(4).zip(img.chunks_exact(4)) {
                let d = a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1])).max(a[2].abs_diff(b[2]));
                max_diff = max_diff.max(d);
                if d > 2 {
                    changed_px += 1;
                }
            }
            assert!(
                max_diff <= 2,
                "divisor={divisor} probe={idx}: shadow edge shimmered across cascade shift (max_diff={max_diff}, changed_px={changed_px})"
            );
        }
    }
}

/// Exposure that adapts brightens a dim wall and darkens a glaring one, says
/// when it is done, and switched off leaves the picture as it was.
#[test]
fn the_exposure_adapts_to_what_is_seen() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let cam = crate::camera::Camera { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 70.0, ..Default::default() };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 320.0));
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&renge_core::doc::Document::new_place(), &cam, rect, 0, false, &irr, &irr);
    let wall = Ref::new();
    let see = |r: &mut Renderer, color: f32, light: f32, on: bool| {
        let d = part(block.clone(), MeshKind::Block, Vec3::new(0.0, 0.0, -6.0), Vec3::new(40.0, 40.0, 0.5));
        r.set_item(wall, vec![PartDraw { color: [color; 3], cast_shadow: false, ..d }]);
        let mut globals = fl.globals;
        for c in [&mut globals.ambient, &mut globals.outdoor] {
            c[..3].iter_mut().for_each(|v| *v = light);
        }
        let frame = Frame {
            globals,
            postfx: crate::postfx::PostFxParams {
                auto_exposure: on.then_some(crate::exposure::Ask { strength: 0.6, speed: 20.0 }),
                ..Default::default()
            },
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        r.upscaling = Some("off");
        let scope = rs.device.push_error_scope(wgpu::ErrorFilter::Validation);
        for _ in 0..40 {
            r.render(&rs, [320, 320], &frame);
            r.finish_frame(&rs);
            crate::render_thread::wait();
            let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let err = pollster::block_on(scope.pop());
        assert!(err.is_none(), "{err:?}");
        let (w, _, px) = r.read_frame(&rs).unwrap();
        px[(160 * w as usize + 160) * 4 + 1]
    };
    let (dim, glaring) = ((0.3, 0.05), (1.0, 6.0));
    let off = see(&mut r, dim.0, dim.1, false);
    assert!(r.exposure.is_none() && !r.adapting(), "off, there is none of it");
    let on = see(&mut r, dim.0, dim.1, true);
    assert!(on > off + 10, "dim: {off} to {on}");
    assert!(!r.adapting(), "nothing changes any more");
    let gain = r.exposure.as_ref().unwrap().eye.gain();
    assert!((r.gui_exposure / fl.globals.params[1] - gain).abs() < 1e-3 && r.vf.exposure == fl.globals.params[1]);
    assert_eq!(see(&mut r, dim.0, dim.1, false), off, "switched off again");
    let bright = see(&mut r, glaring.0, glaring.1, false);
    let less = see(&mut r, glaring.0, glaring.1, true);
    assert!(less < bright, "glaring: {bright} to {less}");
}

/// The film-like curve: a glaring orange wall stays orange where it would
/// turn yellow, one in ordinary light looks as it did, and brighter light
/// never makes a color darker.
#[test]
fn the_film_curve_keeps_the_color_of_bright_things() {
    use crate::postfx::TonemapMode as T;
    use renge_core::mech;
    let shader = include_str!("../../postfx.wgsl");
    for (name, v) in [("FROM", mech::FILM_FROM), ("FULL", mech::FILM_FULL), ("KEEP", mech::FILM_KEEP), ("WHITE", mech::FILM_WHITE)] {
        assert!(shader.contains(&format!("const FILM_{name}: f32 = {v:?};")), "{name}");
    }
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, rs, block)) = setup() else { return };
    let cam = crate::camera::Camera { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_deg: 70.0, ..Default::default() };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 320.0));
    let irr = [Vec3::splat(0.5); 6];
    let fl = crate::lighting::globals(&renge_core::doc::Document::new_place(), &cam, rect, 0, false, &irr, &irr);
    let d = part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -6.0), Vec3::new(40.0, 40.0, 0.5));
    r.set_item(Ref::new(), vec![PartDraw { color: [1.0, 0.6, 0.25], cast_shadow: false, ..d }]);
    r.upscaling = Some("off");
    let mut see = |light: f32, film: bool| -> [u8; 3] {
        let mut globals = fl.globals;
        for c in [&mut globals.ambient, &mut globals.outdoor] {
            c[..3].iter_mut().for_each(|v| *v = light);
        }
        for c in [&mut globals.sun_color, &mut globals.lamp1] {
            c[..3].iter_mut().for_each(|v| *v = 0.0);
        }
        globals.params[2] = if film { -1.0 } else { 0.0 };
        let frame = Frame {
            globals,
            postfx: crate::postfx::PostFxParams { tonemap_mode: if film { T::Film } else { T::Default }, ..Default::default() },
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [1.0, 1.0], fl.sun, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        for _ in 0..3 {
            r.render(&rs, [320, 320], &frame);
            r.finish_frame(&rs);
        }
        crate::render_thread::wait();
        let (w, _, px) = r.read_frame(&rs).unwrap();
        let at = (160 * w as usize + 160) * 4;
        [px[at], px[at + 1], px[at + 2]]
    };
    let (plain, film) = (see(0.05, false), see(0.05, true));
    assert_eq!(plain, film, "a dim wall");
    let (plain, film) = (see(12.0, false), see(12.0, true));
    assert!(plain[0].abs_diff(plain[1]) < 12, "without it the wall is yellow: {plain:?}");
    assert!(film[0] > 235 && film[1] + 25 < film[0] && film[2] + 25 < film[1], "with it, orange: {film:?}");
    let mut last = [0; 3];
    for light in [0.05, 0.1, 0.2, 0.4, 0.8, 1.6, 3.2, 6.4, 12.8] {
        let now = see(light, true);
        assert!((0..3).all(|c| now[c].saturating_add(2) >= last[c]), "{light}: {last:?} to {now:?}");
        last = now;
    }
}
