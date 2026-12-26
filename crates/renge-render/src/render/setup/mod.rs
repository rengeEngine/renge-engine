//! Making the renderer, its bind groups, and letting go of a place.

use super::*;

mod ahead;
mod caster_pipes;
mod layouts;
mod pictures;
mod reset;

use caster_pipes::CasterPipes;
use layouts::Layouts;
use pictures::Grids;

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::with_caps(device, queue, &crate::gpu_caps::GpuCaps::of_device(device))
    }

    /// The renderer for a device whose adapter is `caps`: under 24 sampled
    /// textures per stage (OpenGL) it builds the reduced binding set
    /// (REDUCED_BINDINGS) and skips the passes that only fed those bindings.
    pub fn with_caps(device: &wgpu::Device, queue: &wgpu::Queue, caps: &crate::gpu_caps::GpuCaps) -> Self {
        *Self::with_caps_boxed(device, queue, caps)
    }

    /// Heap-allocated variant of [`Self::with_caps`] so returning `Renderer`
    /// across `with_shader_stack` never puts two copies of `Renderer` (~60
    /// KiB) on the stack.
    pub fn with_caps_boxed(device: &wgpu::Device, queue: &wgpu::Queue, caps: &crate::gpu_caps::GpuCaps) -> Box<Self> {
        crate::with_shader_stack(|| Box::new(Self::with_caps_inner(device, queue, caps)))
    }

    pub(super) fn with_caps_inner(device: &wgpu::Device, queue: &wgpu::Queue, caps: &crate::gpu_caps::GpuCaps) -> Self {
        if crate::gpu_caps::single_context_backend(device) {
            crate::render_thread::set_inline(true);
            egui_wgpu::prewarm::set_single_thread_gpu(true);
        }
        let reduced = caps.reduced_bindings() || caps.tight_bindings();
        let tight = caps.tight_bindings();
        let storage_lights = caps.storage_buffers();
        let full_mat = full_mat_params(caps);
        let texture_vram_budget = caps.texture_vram_budget();
        let caps = caps.clone();
        let shader = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some("Renge Engine viewport"),
            source: wgpu::ShaderSource::Wgsl(
                crate::gpu_caps::shader_for(device, &shader_source(reduced, tight, storage_lights, full_mat)).into(),
            ),
        });
        let layouts = Layouts::new(device, &caps, reduced, tight);
        let storage_lights = caps.limits.max_storage_buffers_per_shader_stage >= 1;
        let full_bindings = !reduced && !tight;
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_max = if storage_lights {
            renge_core::mech::MAX_LIGHTS.max(1)
        } else {
            UNIFORM_MAX_LIGHTS
        };
        let lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lights"),
            size: (lights_max * std::mem::size_of::<LightRaw>()) as u64,
            usage: if storage_lights {
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST
            } else {
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST
            },
            mapped_at_creation: false,
        });
        // (zeroed: a header with no grid, every light walked; bound only
        // with the full bindings, which have storage buffers)
        let light_cells_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light cells"),
            size: (crate::light_cells::capacity_words() * 4) as u64,
            usage: if reduced {
                wgpu::BufferUsages::COPY_DST
            } else {
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST
            },
            mapped_at_creation: false,
        });
        let (shadow_tex, shadow_side) = pictures::shadow_map(device, &caps);
        let shadow_view = shadow_tex.create_view(&Default::default());
        let Grids { lightgrid_tex, lightgrid_view, localgrid_tex, localgrid_view, lightocc_tex, lightocc_view } = Grids::new(device);
        let bounce_view = crate::bounce::none(device);
        let mirror_view = crate::mirror::none(device);
        let haze_view = crate::haze::none(device);
        let (sky_tex, sky_view) = Self::cube_view(
            device,
            queue,
            1,
            &[
                [255u8; 4].to_vec(),
                vec![255; 4],
                vec![255; 4],
                vec![255; 4],
                vec![255; 4],
                vec![255; 4],
            ],
        );
        let (_, indoor_view) = Self::cube_view(
            device,
            queue,
            1,
            &[vec![0u8, 0, 0, 255], vec![0, 0, 0, 255], vec![0, 0, 0, 255], vec![0, 0, 0, 255], vec![0, 0, 0, 255], vec![0, 0, 0, 255]],
        );
        let brdf_view = Self::brdf_lut_view(device, queue);
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let studs_view = Self::studs_texture(device, queue, 1, 1, &[128, 128, 128, 128]);
        let materials = MaterialArrays::new(device, queue, 1, 1, full_mat);
        let allow_aniso = caps.downlevel.contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING);
        let tex_aniso = match renge_core::renge_settings::performance_value("texture_filter").parse() {
            _ if !allow_aniso => 1,
            Ok(n) => n,
            Err(_) => renge_core::mech::TEXTURE_ANISOTROPY,
        };
        let low_aniso = tex_aniso.min(2);
        let studs_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("studs"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // Also the material maps' sampler: Studio's anisotropic filter
            // at the device default (mech::TEXTURE_ANISOTROPY).
            anisotropy_clamp: tex_aniso,
            ..Default::default()
        });
        let low_material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("low-quality materials"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: low_aniso,
            ..Default::default()
        });
        let lshadow_disabled = reduced;
        let lshadow = LightShadows::new(
            device,
            &caps,
            lshadow_disabled,
            storage_lights,
        );
        let sun = crate::sun_shadow::SunShadows::new(device, &shadow_view, shadow_side);
        // Studio's scene environment probe (env_probe.rs): binding 13 is its
        // current slot, 21 the slot it blends to.
        let probe = env_probe_gpu::ProbeGpu::new(device, queue, startup_samples(&caps), DEPTH_FORMAT, std::mem::size_of::<Globals>() as u64);
        let probe_globals_bg = Self::globals_group(
            device,
            &layouts.globals,
            &probe.globals_buf,
            &lights_buf,
            &light_cells_buf,
            &sky_view,
            &sky_sampler,
            &sun.atlas_view,
            &lightgrid_view,
            &lightocc_view,
            &bounce_view,
            &mirror_view,
            &haze_view,
            &localgrid_view,
            &studs_view,
            &studs_sampler,
            &low_material_sampler,
            &materials,
            &probe.slot_views[0],
            &probe.slot_views[1],
            &brdf_view,
            &lshadow,
            reduced,
            tight,
        );
        let globals_bg = Self::globals_group(
            device,
            &layouts.globals,
            &globals_buf,
            &lights_buf,
            &light_cells_buf,
            &sky_view,
            &sky_sampler,
            &sun.atlas_view,
            &lightgrid_view,
            &lightocc_view,
            &bounce_view,
            &mirror_view,
            &haze_view,
            &localgrid_view,
            &studs_view,
            &studs_sampler,
            &low_material_sampler,
            &materials,
            &probe.slot_views[0],
            &probe.slot_views[1],
            &brdf_view,
            &lshadow,
            reduced,
            tight,
        );
        let shadow_globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow globals"),
            layout: &layouts.shadow_globals,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });
        let make_const_view = |label: &str, w: u32, data: &[u8]| {
            device
                .create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: w,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    data,
                )
                .create_view(&Default::default())
        };
        let black_view = make_const_view("no emission", 1, &[0, 0, 0, 255]);
        let flat_surface_view = make_const_view("flat surface", 1, &[128, 128, 255, 0]);
        let packed_marker_view = make_const_view("packed pbr marker", 1, &[255, 255, 255, 255]);
        let default_roughness_view =
            make_const_view("default roughness", 2, &[255, 255, 255, 255, 255, 255, 255, 255]);
        let default_metalness_view =
            make_const_view("default metalness", 2, &[0, 0, 0, 255, 0, 0, 0, 255]);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("texture"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            // Mipmapped and anisotropic, like Studio: finely tiled textures
            // average out at a distance instead of sparkling.
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: tex_aniso,
            ..Default::default()
        });
        let CasterPipes { lshadow_pipe, lshadow_cutout_pipe, shadow, shadow_cutout, terrain_shadow, terrain_shadow_back, grass_shadow } =
            CasterPipes::new(device, &shader, &layouts, &lshadow.face_layout, &sun.pass_layout);
        let sun_cache = SunCache::new(&caps, tight);
        let terrain_params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrain params"),
            size: (TERRAIN_PALETTE * 4 * 16) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let terrain_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain params"),
            layout: &layouts.terrain,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: terrain_params_buf.as_entire_binding(),
            }],
        });
        let sky_globals = reduced.then(|| {
            let layout = Self::sky_globals_layout(device);
            let bg = Self::sky_globals_group(device, &layout, &globals_buf, &sky_view, &sky_sampler);
            (layout, bg)
        });
        let probe_samples = startup_samples(&caps);

        let mut meshes: Vec<Mesh> = build_meshes()
            .into_iter()
            .map(|verts| Mesh::upload(device, "mesh", &verts, wgpu::BufferUsages::VERTEX, Some(true)))
            .collect();
        // Built-in conservative inscribed solid boxes for software occlusion culling.
        meshes[MeshKind::Block as usize].occluder = Some((Vec3::splat(-0.5), Vec3::splat(0.5)));
        meshes[MeshKind::Ball as usize].occluder = Some((Vec3::splat(-0.265), Vec3::splat(0.265)));
        meshes[MeshKind::Cylinder as usize].occluder =
            Some((Vec3::new(-0.5, -0.34, -0.34), Vec3::new(0.5, 0.34, 0.34)));

        let instance_cap = 1024;
        let line_cap = 4096;
        let pixel_probe = crate::pixel_probe::PixelProbe::new(&caps);
        let motion = crate::motion::Motion::new(device);
        let shaders = custom::CustomShaders::new(
            device,
            queue,
            custom::Setup {
                globals: layouts.globals.clone(),
                textures: layouts.textures.clone(),
                shadow_globals: layouts.shadow_globals.clone(),
                sun: sun.pass_layout.clone(),
                light: lshadow.face_layout.clone(),
                motion: motion.layout().clone(),
                reduced,
                tight,
                storage_lights,
                full_materials: full_mat,
            },
        );
        let mut r = Renderer {
            shaders,
            motion,
            pipelines: [None, None, None],
            probe_pipelines: [None, None, None],
            pixel_probe,
            probe_samples,
            pipelines_pending: [None, None, None],
            terrain_layout: layouts.terrain,
            skin: crate::skin_gpu::SkinGpu::new(device, caps.compute()),
            gui_fog: ([0.0, 1e9, 0.0, 0.0], [0.0; 3]),
            gui_exposure: 1.0,
            gui_sun: Default::default(),
            gui_lightgrid: [0.0; 4],
            gui_sun_params: [0.0, 580.0, 0.05, 0.0],
            gui_lighting: Default::default(),
            gui_n_lights: 0,
            postfx: crate::postfx::PostFx::new(device, queue, HDR_FORMAT, DISPLAY_FORMAT),
            last_postfx: crate::postfx::PostFxParams::default(),
            world_gui: [None, None, None],
            highlight: [None, None, None],
            forcefield: [None, None, None],
            adorn: [None, None, None],
            last_view_proj: Mat4::IDENTITY,
            drawn_view_proj: Mat4::IDENTITY,
            shift: [0.0; 2],
            upscaler: None,
            upscaling: cfg!(test).then_some("off"),
            last_cam_pos: Vec3::ZERO,
            last_cull_vp: Mat4::IDENTITY,
            glass_layout: layouts.glass,
            material_epoch: Instant::now(),
            post_due: false,
            post_encoder: None,
            shadow,
            shadow_cutout,
            sun_cache,
            terrain_shadow,
            terrain_shadow_back,
            grass_shadow,
            terrain_params_buf,
            terrain_bg,
            terrain_solid_pool: VertexSlabPool::new(
                "terrain solid slab",
                std::mem::size_of::<SolidTerrainVertex>() as u32,
                true,
            ),
            terrain_grass_pool: VertexSlabPool::new(
                "terrain grass slab",
                std::mem::size_of::<GrassVertex>() as u32,
                true,
            ),
            terrain_water_pool: VertexSlabPool::new(
                "terrain water slab",
                std::mem::size_of::<TerrainWaterVertex>() as u32,
                true,
            ),
            terrain_chunks: SpatialChunkMap::default(),
            terrain_lod_chunks: SpatialChunkMap::default(),
            terrain_distant_chunks: SpatialChunkMap::default(),
            terrain_grass: SpatialChunkMap::default(),
            terrain_water_chunks: SpatialChunkMap::default(),
            terrain_lod_water: SpatialChunkMap::default(),
            terrain_distant_water: SpatialChunkMap::default(),
            terrain_water_color_refl: {
                let rgb = renge_core::mech::WATER_COLOR_DEFAULT;
                let refl = renge_core::mech::WATER_REFLECTANCE_DEFAULT.max(0.0);
                [
                    std::sync::atomic::AtomicU32::new(crate::scene::srgb_to_linear(rgb[0]).to_bits()),
                    std::sync::atomic::AtomicU32::new(crate::scene::srgb_to_linear(rgb[1]).to_bits()),
                    std::sync::atomic::AtomicU32::new(crate::scene::srgb_to_linear(rgb[2]).to_bits()),
                    std::sync::atomic::AtomicU32::new(refl.to_bits()),
                ]
            },
            terrain_stream: Default::default(),
            terrain_gen: 0,
            terrain_sun_gen: [0; crate::sun_shadow::CASCADES],
            terrain_dirty_boxes: Vec::new(),
            terrain_dirty_all: false,
            terrain_probe_gen: 0,
            terrain_probe_dirty: Vec::new(),
            terrain_tris_count: 0,
            terrain_water_tris_count: 0,
            terrain_water_bytes_count: 0,
            grass_shadow_gen: 0,
            globals_buf,
            globals_bg,
            shadow_globals_bg,
            lshadow,
            lshadow_pipe,
            lshadow_cutout_pipe,
            reduced,
            tight,
            caps,
            msaa_unavailable: false,
            static_gen: 0,
            caster_gen: 0,
            mesh_gen: 0,
            caster_flushes: 0,
            dynamic_caster_dirty: Vec::new(),
            sky_globals,
            globals_layout: layouts.globals,
            lights_buf,
            light_cells_buf,
            light_cells: Vec::new(),
            light_cells_prev: Vec::new(),
            light_cells_key: None,
            shadow_tex,
            shadow_view,
            sun,
            clouds: [None, None, None],
            sky_tex,
            sky_view,
            sky_base_raw: None,
            sky_gen: 0,
            sky_env_key: None,
            sky_env_job: None,
            indoor_view,
            probe,
            probe_globals_bg,
            brdf_view,
            sky_sampler,
            sun_tex_token: 0,
            sun_tex_view: None,
            sun_tex_pending: false,
            moon_tex_token: 0,
            moon_tex_view: None,
            moon_tex_pending: false,
            sun_tex_bg: None,
            lightgrid_tex,
            lightgrid_view,
            localgrid_tex,
            localgrid_view,
            grid_uploads: Vec::new(),
            lightocc_tex,
            lightocc_view,
            bounce: None,
            bounce_view,
            mirror: None,
            exposure: None,
            mirror_of: None,
            mirror_view,
            haze: None,
            haze_bg: None,
            haze_view,
            haze_areas: Vec::new(),
            studs_view,
            studs_sampler,
            low_material_sampler,
            materials,
            material_uploads: 0,
            material_deferred: false,
            material_oom_cooldown: 0,
            sky_size: 0,
            meshes,
            fine_meshes: Vec::new(),
            free_skin_slots: Vec::new(),
            pool: MeshPool::new(queue),
            cull_alias: HashMap::new(),
            wire_indices: HashMap::new(),
            wire_seq: None,
            tex_layout: layouts.textures,
            sampler,
            textures: Vec::new(),
            texture_slot_bytes: Vec::new(),
            texture_vram_bytes: 0,
            texture_vram_budget,
            texture_budget_warned: false,
            pending_upload_bytes: 0,
            mipgen: egui_wgpu::mipgen::MipGenerator::new(device),
            pending_mips: Vec::new(),
            black_view,
            flat_surface_view,
            packed_marker_view,
            default_roughness_view,
            default_metalness_view,
            full_bindings,
            surface_slots: HashMap::new(),
            instance_buf: Self::make_buf(
                device,
                "instances",
                instance_cap * std::mem::size_of::<InstanceRaw>(),
            ),
            instance_cap,
            static_buf: Self::make_static_buf(device, instance_cap * std::mem::size_of::<InstanceRaw>()),
            static_cap: instance_cap,
            items: RefMap::default(),
            items_generation: 0,
            per_frame: RefSet::default(),
            dyn_occluders: RefSet::default(),
            shader_rev: 0,
            highlighted_glass: RefSet::default(),
            vf: Default::default(),
            st: StaticLayout::default(),
            occlusion: crate::occlusion::OcclusionBuffer::new(),
            last_quiet_scan: Instant::now(),
            stats: RenderStats::default(),
            water_clock: Default::default(),
            line_buf: Self::make_buf(
                device,
                "lines",
                line_cap * std::mem::size_of::<LineVertex>(),
            ),
            line_cap,
            target: None,
            texture_id: None,
            extra_viewports: HashMap::new(),
            preserve_shadow_cache: false,
            cull_scratch: CullScratch::default(),
        };
        r.add_texture(device, queue, 1, 1, &[255, 255, 255, 255]);
        r.build_pipelines_ahead(device, queue);
        r
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn globals_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        lights: &wgpu::Buffer,
        light_cells: &wgpu::Buffer,
        sky: &wgpu::TextureView,
        sky_sampler: &wgpu::Sampler,
        shadow: &wgpu::TextureView,
        lightgrid: &wgpu::TextureView,
        lightocc: &wgpu::TextureView,
        bounce: &wgpu::TextureView,
        mirror: &wgpu::TextureView,
        haze: &wgpu::TextureView,
        localgrid: &wgpu::TextureView,
        studs: &wgpu::TextureView,
        studs_sampler: &wgpu::Sampler,
        low_material_sampler: &wgpu::Sampler,
        materials: &MaterialArrays,
        indoor: &wgpu::TextureView,
        indoor_next: &wgpu::TextureView,
        brdf: &wgpu::TextureView,
        lshadow: &LightShadows,
        reduced: bool,
        tight: bool,
    ) -> wgpu::BindGroup {
        use wgpu::BindingResource as B;
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout,
            entries: &reduce_bindings(reduced, tight, vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 23,
                    resource: light_cells.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: B::TextureView(sky),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: B::Sampler(sky_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: B::TextureView(shadow),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: B::TextureView(studs),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: B::Sampler(studs_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 22,
                    resource: B::Sampler(low_material_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: B::TextureView(&materials.albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: B::TextureView(&materials.surface_view),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: B::TextureView(lightgrid),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: B::TextureView(lightocc),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: B::TextureView(indoor),
                },
                wgpu::BindGroupEntry {
                    binding: 21,
                    resource: B::TextureView(indoor_next),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: B::TextureView(brdf),
                },
                wgpu::BindGroupEntry {
                    binding: 15,
                    resource: B::TextureView(&lshadow.moments_view),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: B::Sampler(&lshadow.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 17,
                    resource: lshadow.slots_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: materials.params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry { binding: 20, resource: B::TextureView(localgrid) },
                wgpu::BindGroupEntry { binding: 24, resource: B::TextureView(bounce) },
                wgpu::BindGroupEntry { binding: 25, resource: B::TextureView(mirror) },
                wgpu::BindGroupEntry { binding: 26, resource: B::TextureView(haze) },
                wgpu::BindGroupEntry {
                    binding: 19,
                    resource: B::TextureView(&materials.emission_view),
                },
            ], |e| e.binding),
        })
    }

    pub(super) fn rebind_globals(&mut self, device: &wgpu::Device) {
        self.vf.globals_gen = self.vf.globals_gen.wrapping_add(1);
        if let Some((layout, bg)) = &mut self.sky_globals {
            *bg = Self::sky_globals_group(device, layout, &self.globals_buf, &self.sky_view, &self.sky_sampler);
        }
        self.globals_bg = Self::globals_group(
            device,
            &self.globals_layout,
            &self.globals_buf,
            &self.lights_buf,
            &self.light_cells_buf,
            &self.sky_view,
            &self.sky_sampler,
            &self.sun.atlas_view,
            &self.lightgrid_view,
            &self.lightocc_view,
            &self.bounce_view,
            &self.mirror_view,
            &self.haze_view,
            &self.localgrid_view,
            &self.studs_view,
            &self.studs_sampler,
            &self.low_material_sampler,
            &self.materials,
            &self.probe.slot_views[self.probe.cur],
            &self.probe.slot_views[self.probe.next()],
            &self.brdf_view,
            &self.lshadow,
            self.reduced,
            self.tight,
        );
        self.probe_globals_bg = Self::globals_group(
            device,
            &self.globals_layout,
            &self.probe.globals_buf,
            &self.lights_buf,
            &self.light_cells_buf,
            &self.sky_view,
            &self.sky_sampler,
            &self.sun.atlas_view,
            &self.lightgrid_view,
            &self.lightocc_view,
            &self.bounce_view,
            &self.mirror_view,
            &self.haze_view,
            &self.localgrid_view,
            &self.studs_view,
            &self.studs_sampler,
            &self.low_material_sampler,
            &self.materials,
            &self.probe.slot_views[self.probe.cur],
            &self.probe.slot_views[self.probe.next()],
            &self.brdf_view,
            &self.lshadow,
            self.reduced,
            self.tight,
        );
        // (haze can't read what it is writing)
        self.haze_bg = self.haze.as_ref().map(|_| Self::globals_group(
            device,
            &self.globals_layout,
            &self.globals_buf,
            &self.lights_buf,
            &self.light_cells_buf,
            &self.sky_view,
            &self.sky_sampler,
            &self.sun.atlas_view,
            &self.lightgrid_view,
            &self.lightocc_view,
            &self.bounce_view,
            &self.mirror_view,
            &crate::haze::none(device),
            &self.localgrid_view,
            &self.studs_view,
            &self.studs_sampler,
            &self.low_material_sampler,
            &self.materials,
            &self.probe.slot_views[self.probe.cur],
            &self.probe.slot_views[self.probe.next()],
            &self.brdf_view,
            &self.lshadow,
            self.reduced,
            self.tight,
        ));
    }

    /// Compact one-line breakdown of GPU & CPU render buffers (in MiB) for
    /// memory diagnostics.
    pub fn upload_lightgrid(&mut self, up: crate::lightgrid_gpu::GridUpload) {
        if !up.is_empty() {
            self.grid_uploads.push(up);
        }
    }

    /// Light that bounces (bounce.rs): made for the setting, or let go. None
    /// where the graphics chip can't.
    pub fn bounce(&mut self, device: &wgpu::Device, ask: Option<crate::bounce::Ask>) -> Option<&mut crate::bounce::Bounce> {
        let ask = ask.filter(|_| self.caps.bounced_light() && !self.reduced && !self.tight);
        match (ask, &mut self.bounce) {
            (None, None) => {}
            (None, Some(_)) => {
                self.bounce = None;
                self.bounce_view = crate::bounce::none(device);
                self.rebind_globals(device);
            }
            (Some(ask), Some(b)) => b.ask(ask),
            (Some(ask), None) => {
                let b = crate::bounce::Bounce::new(device, ask);
                self.bounce_view = b.view().clone();
                self.bounce = Some(b);
                self.rebind_globals(device);
            }
        }
        self.bounce.as_mut()
    }

    /// Reflections of the last frame (mirror.rs), made for the scene's target
    /// or let go. Other windows and monitors have none.
    pub(super) fn reflect(&mut self, device: &wgpu::Device, uses: crate::mirror::Uses) {
        if self.motion.away {
            return;
        }
        let Some(t) = self.target.as_ref() else { return };
        let want = uses != Default::default() && !self.reduced && !self.tight && self.caps.backend != wgpu::Backend::Gl && !crate::gpu_health::oom_seen();
        match &self.mirror {
            None if !want => return,
            Some(m) if want && m.uses == uses && m.fits(t.size, t.samples) && self.mirror_of == Some(t.hdr_view.clone()) => return,
            _ => {}
        }
        self.mirror = want.then(|| crate::mirror::Mirror::new(device, t.size, t.samples, &t.hdr_view, &t.depth, uses));
        self.mirror_of = want.then(|| t.hdr_view.clone());
        self.mirror_view = self.mirror.as_ref().map_or_else(|| crate::mirror::none(device), |m| m.view().clone());
        self.rebind_globals(device);
    }

    /// Where there is haze from the next frame on (haze.rs `Areas`).
    pub fn set_haze(&mut self, areas: Vec<crate::haze::Area>) {
        self.haze_areas = areas;
    }

    /// The haze's cells, made for the setting or let go. Other windows and
    /// monitors have none.
    pub(super) fn haze_cells(&mut self, device: &wgpu::Device, want: Option<[u32; 3]>) {
        if self.motion.away {
            return;
        }
        let want = want.filter(|_| !self.haze_areas.is_empty() && !self.reduced && !self.tight && self.caps.haze() && !crate::gpu_health::oom_seen());
        match (&self.haze, want) {
            (None, None) => return,
            (Some(h), Some(cells)) if h.fits(cells) => return,
            _ => {}
        }
        self.haze = want.map(|cells| {
            let scene = shader_source(false, false, self.caps.limits.max_storage_buffers_per_shader_stage >= 1, full_mat_params(&self.caps));
            crate::haze::Haze::new(device, cells, &scene, &self.globals_layout)
        });
        self.haze_view = self.haze.as_ref().map_or_else(|| crate::haze::none(device), |h| h.view().clone());
        self.rebind_globals(device);
    }

    /// Uploads the parts' light occupancy (lightocc.rs: X, then Y, then Z).
    pub fn set_lightocc(&mut self, queue: &wgpu::Queue, data: &[u8]) {
        let [nx, ny, nz] = crate::lightocc::dims().map(|n| n as u32);
        if data.len() != (nx * ny * nz) as usize {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.lightocc_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(nx),
                rows_per_image: Some(ny),
            },
            wgpu::Extent3d {
                width: nx,
                height: ny,
                depth_or_array_layers: nz,
            },
        );
    }

    pub(super) fn make_buf(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.max(64) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// The static instance buffer (COPY_SRC: growing it copies it across).
    pub(super) fn make_static_buf(device: &wgpu::Device, size: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("static instances"),
            size: size.max(64) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }
}
