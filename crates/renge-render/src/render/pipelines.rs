//! The pipelines of the main picture for each sample count, made when first needed.

use super::*;

/// Tracks the pipeline a render pass has bound so far. One binder spans every
/// draw loop of a pass, so a run whose pipeline is already bound skips the
/// redundant `set_pipeline`. `'a` is the pass's own borrow of its pipelines.
pub(super) struct PipelineBinder<'a, P: ?Sized> {
    pub(super) bound: Option<&'a P>,
}

impl<'a, P: ?Sized> PipelineBinder<'a, P> {
    pub(super) fn new() -> Self {
        Self { bound: None }
    }

    /// Calls `set` with `pipe` unless it is already the bound pipeline.
    pub(super) fn bind(&mut self, pipe: &'a P, set: impl FnOnce(&'a P)) {
        if self.bound.is_some_and(|b| std::ptr::eq(b, pipe)) {
            return;
        }
        set(pipe);
        self.bound = Some(pipe);
    }
}

pub(super) struct ViewportPipelines {
    pub(super) shader: wgpu::ShaderModule,
    pub(super) layout: wgpu::PipelineLayout,
    pub(super) part_layout: wgpu::PipelineLayout,
    pub(super) terrain_layout: wgpu::PipelineLayout,
    pub(super) ssao_pl: wgpu::PipelineLayout,
    pub(super) samples: u32,
    pub(super) bias_clamp: bool,
    pub(super) depth_format: wgpu::TextureFormat,
    pub(super) ao_format: wgpu::TextureFormat,
    pub(super) water: crate::water::WaterPass,
    pub(super) glass_resolve: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) sky: wgpu::RenderPipeline,
    pub(super) opaque: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) opaque_two_sided: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) opaque_low: Option<[[std::sync::OnceLock<wgpu::RenderPipeline>; 2]; 2]>,
    /// fs_part_enc specialised (shaders/scene SPEC_*) for runs of untextured,
    /// non-glass/water/ForceField parts in a frame without a debug view:
    /// [cull back, two-sided]. Built eagerly when RENGE_SPEC_PIPELINE is set.
    pub(super) opaque_plain: Option<[wgpu::RenderPipeline; 2]>,
    /// Whether plain opaque runs may use background-compiled `plain_spec`
    /// pipelines specialised to the frame's globals.
    pub(super) plain_spec_enabled: bool,
    /// Depth-only opaque parts (fs_depth_prepass), [cull back, two-sided].
    pub(super) depth_prepass: [std::sync::OnceLock<wgpu::RenderPipeline>; 2],
    /// opaque_plain further specialised to a frame's globals (shaders/scene
    /// SPEC_GLOBALS, render/ spec_mask), made on a worker the first time a
    /// mask is seen (None while it compiles: opaque_plain draws meanwhile).
    pub(super) plain_spec: std::sync::Arc<std::sync::Mutex<HashMap<u32, Option<[wgpu::RenderPipeline; 2]>>>>,
    pub(super) plain_src: (std::sync::Arc<String>, wgpu::PipelineLayout, wgpu::MultisampleState),
    pub(super) transparent_culled: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) glass: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) glass_culled: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) layered_glass: [std::sync::OnceLock<wgpu::RenderPipeline>; 2],
    pub(super) transparent: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) decal_depth: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) decal_depth_culled: std::sync::OnceLock<wgpu::RenderPipeline>,
    /// Decals and Textures: drawn one-sided (back-face culled) on the face's
    /// plane, winning its depth test by a depth bias without writing depth.
    pub(super) decal_color: std::sync::OnceLock<wgpu::RenderPipeline>,
    /// Decals on parts opaque_low draws, lit as that face (shaders/scene
    /// shade_decal_low): [no shadow map, shadow map].
    pub(super) decal_low: Option<[std::sync::OnceLock<wgpu::RenderPipeline>; 2]>,
    pub(super) lines: wgpu::RenderPipeline,
    pub(super) ssao_layout: wgpu::BindGroupLayout,
    pub(super) ssao_down: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) ssao_main: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) ssao_blur_x: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) ssao_blur_y: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) ssao_apply: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) ssao_apply_msaa: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) terrain: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) terrain_depth: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) terrain_low: Option<std::sync::OnceLock<wgpu::RenderPipeline>>,
    pub(super) grass: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) grass_low: Option<std::sync::OnceLock<wgpu::RenderPipeline>>,
    /// Linear HDR_FORMAT (Rgba16Float) pipelines for env probe capture and
    /// ViewportFrames (which need full alpha / linear radiance).
    pub(super) linear_opaque: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_opaque_two_sided: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_cutout: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_cutout_two_sided: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_terrain: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_transparent: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_transparent_culled: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) linear_decal_color: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) part_wireframe: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) terrain_wireframe: std::sync::OnceLock<wgpu::RenderPipeline>,
    pub(super) terrain_water_wireframe: std::sync::OnceLock<wgpu::RenderPipeline>,
}

pub(super) const PART_VERTEX_ATTRS: &[wgpu::VertexAttribute] =
    &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 8 => Float32x2, 12 => Float32x4, 11 => Float32x4];

pub(super) const PART_INSTANCE_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
    7 => Float32x4, 9 => Float32x4, 10 => Float32x4, 13 => Float32x4
];

pub(super) const LINE_VERTEX_ATTRS: &[wgpu::VertexAttribute] =
    &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];

pub(super) const SOLID_TERRAIN_VERTEX_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4, 3 => Uint8x4, 4 => Uint8x4
];

pub(super) const SOLID_TERRAIN_POS_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    0 => Float32x3
];

pub(super) const GRASS_VERTEX_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4, 3 => Float32x4
];

pub(super) const TERRAIN_WATER_VERTEX_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm16x4, 2 => Uint8x4, 3 => Uint8x4
];

pub(super) const TERRAIN_WATER_POS_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    0 => Float32x3
];

pub(crate) fn part_vertex_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: PART_VERTEX_ATTRS,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: PART_INSTANCE_ATTRS,
        }),
    ]
}

pub(super) fn solid_terrain_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SolidTerrainVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: SOLID_TERRAIN_VERTEX_ATTRS,
    }
}

pub(super) fn solid_terrain_pos_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SolidTerrainVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: SOLID_TERRAIN_POS_ATTRS,
    }
}

pub(super) fn grass_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<GrassVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: GRASS_VERTEX_ATTRS,
    }
}

pub(super) fn terrain_water_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<TerrainWaterVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: TERRAIN_WATER_VERTEX_ATTRS,
    }
}

pub(super) fn terrain_water_pos_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<TerrainWaterVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: TERRAIN_WATER_POS_ATTRS,
    }
}

impl ViewportPipelines {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        tex_layout: &wgpu::BindGroupLayout,
        glass_layout: &wgpu::BindGroupLayout,
        terrain_bgl: &wgpu::BindGroupLayout,
        samples: u32,
        reduced: bool,
        tight: bool,
        bias_clamp: bool,
        storage_lights: bool,
        full_mat: bool,
        probe_bgl: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
        crate::with_shader_stack(|| {
            Self::new_inner(
                device,
                queue,
                bgl,
                tex_layout,
                glass_layout,
                terrain_bgl,
                samples,
                reduced,
                tight,
                bias_clamp,
                storage_lights,
                full_mat,
                probe_bgl,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_inner(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        tex_layout: &wgpu::BindGroupLayout,
        glass_layout: &wgpu::BindGroupLayout,
        terrain_bgl: &wgpu::BindGroupLayout,
        samples: u32,
        reduced: bool,
        tight: bool,
        bias_clamp: bool,
        storage_lights: bool,
        full_mat: bool,
        probe_bgl: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
        let source = shader_source_opt(reduced, tight, storage_lights, full_mat, probe_bgl.is_some())
            .replace("const VIEWPORT_SAMPLES: i32 = 4;", &format!("const VIEWPORT_SAMPLES: i32 = {samples};"));
        let spec_base = std::sync::Arc::new(crate::gpu_caps::shader_for(device, &if samples == 1 { single_sample_shader(source) } else { source }));
        let shader = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some(if probe_bgl.is_some() { "viewport pixel probe" } else { "viewport color and depth" }),
            source: wgpu::ShaderSource::Wgsl(spec_base.as_str().into()),
        });
        let layout = if let Some(pb) = probe_bgl {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("viewport probe"),
                bind_group_layouts: &[Some(bgl), Some(tex_layout), None, Some(pb)],
                immediate_size: 0,
            })
        } else {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("viewport"),
                bind_group_layouts: &[Some(bgl), Some(tex_layout)],
                immediate_size: 0,
            })
        };
        let part_layout = if let Some(pb) = probe_bgl {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("parts with glass scene probe"),
                bind_group_layouts: &[Some(bgl), Some(tex_layout), Some(glass_layout), Some(pb)],
                immediate_size: 0,
            })
        } else {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("parts with glass scene"),
                bind_group_layouts: &[Some(bgl), Some(tex_layout), Some(glass_layout)],
                immediate_size: 0,
            })
        };
        let terrain_layout = if let Some(pb) = probe_bgl {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("terrain probe"),
                bind_group_layouts: &[Some(bgl), Some(terrain_bgl), None, Some(pb)],
                immediate_size: 0,
            })
        } else {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("terrain"),
                bind_group_layouts: &[Some(bgl), Some(terrain_bgl)],
                immediate_size: 0,
            })
        };
        let ssao_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssao"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: crate::gpu_caps::depth_sample_type(device),
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ssao_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ssao"),
            bind_group_layouts: &[Some(&bgl), Some(&ssao_layout)],
            immediate_size: 0,
        });
        let ms = wgpu::MultisampleState {
            count: samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };
        let (depth_format, ao_format) = post_float_formats(device);

        // The debug views stay compiled in: without them ANV fuses some of
        // the lighting's shared products differently (one test-place pixel's
        // green rounded a step lower, deterministically); with them every
        // pixel is the generic program's. (RENGE_SPEC_KEEP=t,k keeps
        // those paths too: a diagnostic.)
        let keep = std::env::var("RENGE_SPEC_KEEP").unwrap_or_default();
        let flag = |c: char| if keep.contains(c) { 1.0 } else { 0.0 };
        let plain = [("SPEC_TEXTURED", flag('t')), ("SPEC_SPECIAL_KINDS", flag('k')), ("SPEC_DEBUG_VIEWS", 1.0)];
        // Eager opaque_plain when RENGE_SPEC_PIPELINE is explicitly set;
        // otherwise desktop non-ANV/non-GL viewports compile `plain_spec`
        // lazily on a worker thread via `plain_for` (zero startup stall).
        let plain_spec_enabled = probe_bgl.is_none() && spec_pipelines_for(device);
        let opaque_plain = (probe_bgl.is_none() && spec_pipelines_forced()).then(|| {
            let src = (std::sync::Arc::new(spec_source(&spec_base, plain[0].1 > 0.5, plain[1].1 > 0.5, None)), part_layout.clone(), ms);
            [Some(wgpu::Face::Back), None].map(|cull| opaque_part_pipeline(device, &src, cull))
        });

        let water = crate::water::WaterPass::new(
            device,
            queue,
            bgl,
            tex_layout,
            probe_bgl,
            SCENE_FORMAT,
            samples,
        );

        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: LINE_VERTEX_ATTRS,
        };
        use wgpu::CompareFunction as C;
        use wgpu::PrimitiveTopology as T;
        let sky = Self::build_fmt(
            device,
            &shader,
            &layout,
            &part_layout,
            ms,
            "sky",
            "vs_sky",
            "fs_sky",
            &[],
            T::TriangleList,
            None,
            false,
            C::Equal,
            None,
            &[],
            Default::default(),
            SCENE_FORMAT,
        );
        let lines = Self::build_fmt(
            device,
            &shader,
            &layout,
            &part_layout,
            ms,
            "lines",
            "vs_line",
            "fs_line",
            &[Some(line_layout)],
            T::LineList,
            None,
            false,
            C::GreaterEqual,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            &[],
            Default::default(),
            SCENE_FORMAT,
        );

        Self {
            shader,
            layout,
            part_layout: part_layout.clone(),
            terrain_layout,
            ssao_pl,
            samples,
            bias_clamp,
            depth_format,
            ao_format,
            water,
            glass_resolve: std::sync::OnceLock::new(),
            sky,
            opaque: std::sync::OnceLock::new(),
            opaque_two_sided: std::sync::OnceLock::new(),
            opaque_low: (samples == 1).then(|| std::array::from_fn(|_| std::array::from_fn(|_| std::sync::OnceLock::new()))),
            opaque_plain,
            plain_spec_enabled,
            depth_prepass: std::array::from_fn(|_| std::sync::OnceLock::new()),
            plain_spec: Default::default(),
            plain_src: (spec_base, part_layout, ms),
            transparent_culled: std::sync::OnceLock::new(),
            glass: std::sync::OnceLock::new(),
            glass_culled: std::sync::OnceLock::new(),
            layered_glass: Default::default(),
            transparent: std::sync::OnceLock::new(),
            decal_depth: std::sync::OnceLock::new(),
            decal_depth_culled: std::sync::OnceLock::new(),
            decal_color: std::sync::OnceLock::new(),
            decal_low: (samples == 1).then(|| std::array::from_fn(|_| std::sync::OnceLock::new())),
            lines,
            ssao_layout,
            ssao_down: std::sync::OnceLock::new(),
            ssao_main: std::sync::OnceLock::new(),
            ssao_blur_x: std::sync::OnceLock::new(),
            ssao_blur_y: std::sync::OnceLock::new(),
            ssao_apply: std::sync::OnceLock::new(),
            ssao_apply_msaa: std::sync::OnceLock::new(),
            terrain: std::sync::OnceLock::new(),
            terrain_depth: std::sync::OnceLock::new(),
            terrain_low: (samples == 1).then(std::sync::OnceLock::new),
            grass: std::sync::OnceLock::new(),
            grass_low: (samples == 1).then(std::sync::OnceLock::new),
            linear_opaque: std::sync::OnceLock::new(),
            linear_opaque_two_sided: std::sync::OnceLock::new(),
            linear_cutout: std::sync::OnceLock::new(),
            linear_cutout_two_sided: std::sync::OnceLock::new(),
            linear_terrain: std::sync::OnceLock::new(),
            linear_transparent: std::sync::OnceLock::new(),
            linear_transparent_culled: std::sync::OnceLock::new(),
            linear_decal_color: std::sync::OnceLock::new(),
            part_wireframe: std::sync::OnceLock::new(),
            terrain_wireframe: std::sync::OnceLock::new(),
            terrain_water_wireframe: std::sync::OnceLock::new(),
        }
    }

    pub(super) fn ms(&self) -> wgpu::MultisampleState {
        wgpu::MultisampleState {
            count: self.samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        }
    }

    // Decals and Textures lie on their face's own plane and win its
    // depth test by Studio's decal depth bias: its decal technique's
    // RasterizerState carries depthBias 16 (MaterialGenerator::
    // createDecalMaterial), which its Metal device sets as
    // setDepthBias:16 slopeScale:16/32 clamp:16·2^-19 and its GL device
    // as glPolygonOffset(16/32, 16); with reversed Z that is toward the
    // camera. Being relative to the depth's own precision, it holds at any
    // distance and grazing angle, where a fixed lift off the face did not.
    pub(super) fn decal_bias(&self) -> wgpu::DepthBiasState {
        let units = renge_core::mech::DECAL_DEPTH_BIAS;
        wgpu::DepthBiasState {
            constant: units,
            slope_scale: units as f32 * renge_core::mech::DEPTH_BIAS_SLOPE_PER_UNIT,
            clamp: if self.bias_clamp { units as f32 * renge_core::mech::DEPTH_BIAS_CLAMP_PER_UNIT } else { 0.0 },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_fmt(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        part_layout: &wgpu::PipelineLayout,
        ms: wgpu::MultisampleState,
        label: &str,
        vs: &str,
        fs: &str,
        buffers: &[Option<wgpu::VertexBufferLayout>],
        topology: wgpu::PrimitiveTopology,
        cull: Option<wgpu::Face>,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        blend: Option<wgpu::BlendState>,
        constants: &[(&str, f64)],
        bias: wgpu::DepthBiasState,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        crate::with_shader_stack(|| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(if fs.starts_with("fs_part") || fs.starts_with("fs_decal") { part_layout } else { layout }),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology,
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(depth_compare),
                stencil: Default::default(),
                bias,
            }),
            multisample: ms,
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: if fs == "fs_decal_depth" || fs == "fs_depth_prepass" { wgpu::ColorWrites::empty() } else { wgpu::ColorWrites::ALL },
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn make_c(
        &self,
        device: &wgpu::Device,
        label: &str,
        vs: &str,
        fs: &str,
        buffers: &[Option<wgpu::VertexBufferLayout>],
        topology: wgpu::PrimitiveTopology,
        cull: Option<wgpu::Face>,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        blend: Option<wgpu::BlendState>,
        constants: &[(&str, f64)],
        bias: wgpu::DepthBiasState,
    ) -> wgpu::RenderPipeline {
        Self::build_fmt(
            device, &self.shader, &self.layout, &self.part_layout, self.ms(),
            label, vs, fs, buffers, topology, cull, depth_write, depth_compare,
            blend, constants, bias, SCENE_FORMAT,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn make(
        &self,
        device: &wgpu::Device,
        label: &str,
        vs: &str,
        fs: &str,
        buffers: &[Option<wgpu::VertexBufferLayout>],
        topology: wgpu::PrimitiveTopology,
        cull: Option<wgpu::Face>,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        blend: Option<wgpu::BlendState>,
    ) -> wgpu::RenderPipeline {
        self.make_c(device, label, vs, fs, buffers, topology, cull, depth_write, depth_compare, blend, &[], Default::default())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn make_linear(
        &self,
        device: &wgpu::Device,
        label: &str,
        vs: &str,
        fs: &str,
        buffers: &[Option<wgpu::VertexBufferLayout>],
        topology: wgpu::PrimitiveTopology,
        cull: Option<wgpu::Face>,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        blend: Option<wgpu::BlendState>,
        bias: wgpu::DepthBiasState,
    ) -> wgpu::RenderPipeline {
        Self::build_fmt(
            device, &self.shader, &self.layout, &self.part_layout, self.ms(),
            label, vs, fs, buffers, topology, cull, depth_write, depth_compare,
            blend, &[], bias, HDR_FORMAT,
        )
    }

    pub(super) fn make_cutout(&self, device: &wgpu::Device, label: &str, cull: Option<wgpu::Face>) -> wgpu::RenderPipeline {
        let fs = if self.samples > 1 { "fs_part_cutout" } else { "fs_part_cutout_test" };
        let buffers = part_vertex_buffers();
        crate::with_shader_stack(|| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.part_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_part"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                mask: !0,
                alpha_to_coverage_enabled: self.samples > 1,
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        }))
    }

    pub(super) fn build_terrain_pipeline(
        &self,
        device: &wgpu::Device,
        label: &str,
        fs: &str,
        format: wgpu::TextureFormat,
        constants: &[(&str, f64)],
    ) -> wgpu::RenderPipeline {
        crate::with_shader_stack(|| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.terrain_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_terrain"),
                // vs_terrain does not reference override TERRAIN_LOW; passing
                // an unreferenced override constant to a vertex
                // stage fails pipeline validation.
                compilation_options: Default::default(),
                buffers: &[Some(solid_terrain_vertex_layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: self.ms(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        }))
    }

    pub(super) fn build_grass_pipeline(&self, device: &wgpu::Device, constants: &[(&str, f64)]) -> wgpu::RenderPipeline {
        crate::with_shader_stack(|| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if constants.is_empty() { "grass" } else { "grass-low" }),
            layout: Some(&self.terrain_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_grass"),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                buffers: &[Some(grass_vertex_layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: self.ms(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_grass"),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        }))
    }

    pub(super) fn build_ssao_pipe_targets_samples(
        &self,
        device: &wgpu::Device,
        label: &str,
        fs: &str,
        targets: &[Option<wgpu::ColorTargetState>],
        samples: u32,
    ) -> wgpu::RenderPipeline {
        crate::with_shader_stack(|| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.ssao_pl),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_post"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets,
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        }))
    }

    pub(super) fn build_ssao_pipe_targets(
        &self,
        device: &wgpu::Device,
        label: &str,
        fs: &str,
        targets: &[Option<wgpu::ColorTargetState>],
    ) -> wgpu::RenderPipeline {
        self.build_ssao_pipe_targets_samples(device, label, fs, targets, 1)
    }

    pub(super) fn build_ssao_pipe(
        &self,
        device: &wgpu::Device,
        label: &str,
        fs: &str,
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> wgpu::RenderPipeline {
        self.build_ssao_pipe_targets(device, label, fs, &[Some(wgpu::ColorTargetState {
            format,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })])
    }

    pub(super) fn has_opaque_low(&self) -> bool {
        self.opaque_low.is_some()
    }

    pub(super) fn opaque(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.opaque.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "parts", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), true, wgpu::CompareFunction::GreaterEqual, None)
        })
    }

    pub(super) fn opaque_two_sided(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.opaque_two_sided.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "parts-two-sided", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, None, true, wgpu::CompareFunction::GreaterEqual, None)
        })
    }

    pub(super) fn opaque_low(&self, device: &wgpu::Device, shadowed: usize, two_sided: usize) -> Option<&wgpu::RenderPipeline> {
        let slots = self.opaque_low.as_ref()?;
        Some(slots[shadowed][two_sided].get_or_init(|| {
            let entry = if shadowed == 0 { "fs_part_opaque_low" } else { "fs_part_opaque_shadowed" };
            let cull = if two_sided == 0 { Some(wgpu::Face::Back) } else { None };
            let buffers = part_vertex_buffers();
            self.make(device, entry, "vs_part_opaque_low", entry, &buffers, wgpu::PrimitiveTopology::TriangleList, cull, true, wgpu::CompareFunction::GreaterEqual, None)
        }))
    }

    // Depth prepass: GreaterEqual with zero depth
    // bias. Both passes use @invariant vs_part, so the nearest surface passes
    // the opaque pass's GreaterEqual test without bias.
    pub(super) fn depth_prepass(&self, device: &wgpu::Device, two_sided: usize) -> &wgpu::RenderPipeline {
        self.depth_prepass[two_sided].get_or_init(|| {
            let cull = if two_sided == 0 { Some(wgpu::Face::Back) } else { None };
            let buffers = part_vertex_buffers();
            self.make(
                device, "depth prepass", "vs_part", "fs_depth_prepass", &buffers,
                wgpu::PrimitiveTopology::TriangleList, cull, true, wgpu::CompareFunction::GreaterEqual, None,
            )
        })
    }

    pub(super) fn transparent(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.transparent.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "parts-transparent", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, None, false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING))
        })
    }

    // See-through built-in shapes show their front faces only, as in
    // Studio (round 19: from inside a translucent part it draws nothing).
    pub(super) fn transparent_culled(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.transparent_culled.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "parts-transparent-culled", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING))
        })
    }

    // GlassTransparentFS already composites the opaque scene. Replace RGB
    // and preserve its energy-derived alpha; ordinary transparents remain
    // premultiplied One / OneMinusSrcAlpha.
    pub(super) fn glass(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.glass.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "glass-composite", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, None, false, wgpu::CompareFunction::Greater, None)
        })
    }

    pub(super) fn glass_culled(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.glass_culled.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "glass-composite-culled", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::Greater, None)
        })
    }

    // All refractors sample the opaque scene. Their colour replacements
    // compete per sample rather than by the distance to each object's centre.
    pub(super) fn layered_glass(&self, device: &wgpu::Device, cull: bool) -> &wgpu::RenderPipeline {
        self.layered_glass[usize::from(cull)].get_or_init(|| {
            self.make(device, "layered glass", "vs_part", "fs_part_enc", &part_vertex_buffers(),
                wgpu::PrimitiveTopology::TriangleList, cull.then_some(wgpu::Face::Back), true,
                wgpu::CompareFunction::Greater, None)
        })
    }

    pub(super) fn glass_resolve(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.glass_resolve.get_or_init(|| self.build_ssao_pipe(device, "glass depth", "fs_glass_depth", self.depth_format, None))
    }

    pub(super) fn decal_depth(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.decal_depth.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "decal opaque texel depth", "vs_part", "fs_decal_depth", &buffers, wgpu::PrimitiveTopology::TriangleList, None, true, wgpu::CompareFunction::GreaterEqual, None)
        })
    }

    pub(super) fn decal_depth_culled(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.decal_depth_culled.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(device, "decal opaque texel depth culled", "vs_part", "fs_decal_depth", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), true, wgpu::CompareFunction::GreaterEqual, None)
        })
    }

    pub(super) fn decal_color(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.decal_color.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_c(device, "decal colour", "vs_part", "fs_part_enc", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), &[], self.decal_bias())
        })
    }

    pub(super) fn decal_low(&self, device: &wgpu::Device, shadowed: usize) -> Option<&wgpu::RenderPipeline> {
        let slots = self.decal_low.as_ref()?;
        Some(slots[shadowed].get_or_init(|| {
            let fs = if shadowed == 0 { "fs_decal_low_enc" } else { "fs_decal_low_shadowed_enc" };
            let buffers = part_vertex_buffers();
            self.make_c(device, fs, "vs_decal_low", fs, &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), &[], self.decal_bias())
        }))
    }

    pub(super) fn water_pipeline(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        let buffers = part_vertex_buffers();
        crate::with_shader_stack(|| self.water.pipeline(device, &self.shader, &buffers))
    }

    pub(super) fn water_terrain_pipeline(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        let buffers = [Some(terrain_water_vertex_layout())];
        crate::with_shader_stack(|| self.water.terrain_pipeline(device, &self.shader, &buffers))
    }

    pub(super) fn terrain(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.terrain.get_or_init(|| self.build_terrain_pipeline(device, "terrain", "fs_terrain_enc", SCENE_FORMAT, &[]))
    }

    /// Depth-only solid terrain prepass (`vs_terrain_depth`, `@invariant` clip
    /// matching `vs_terrain`) so Early-Z rejects occluded hills and parts behind them.
    pub(super) fn terrain_depth(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.terrain_depth.get_or_init(|| {
            self.make(
                device,
                "terrain depth prepass",
                "vs_terrain_depth",
                "fs_depth_prepass",
                &[Some(solid_terrain_pos_layout())],
                wgpu::PrimitiveTopology::TriangleList,
                Some(wgpu::Face::Back),
                true,
                wgpu::CompareFunction::GreaterEqual,
                None,
            )
        })
    }

    pub(super) fn terrain_low(&self, device: &wgpu::Device) -> Option<&wgpu::RenderPipeline> {
        self.terrain_low.as_ref().map(|slot| slot.get_or_init(|| self.build_terrain_pipeline(device, "terrain-low", "fs_terrain_enc", SCENE_FORMAT, &[("TERRAIN_LOW", 1.0)])))
    }

    pub(super) fn grass(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.grass.get_or_init(|| self.build_grass_pipeline(device, &[]))
    }

    pub(super) fn grass_low(&self, device: &wgpu::Device) -> Option<&wgpu::RenderPipeline> {
        self.grass_low.as_ref().map(|slot| slot.get_or_init(|| self.build_grass_pipeline(device, &[("TERRAIN_LOW", 1.0)])))
    }

    pub(super) fn part_wireframe(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.part_wireframe.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make(
                device,
                "parts-wireframe",
                "vs_part_wireframe",
                "fs_wireframe",
                &buffers,
                wgpu::PrimitiveTopology::LineList,
                None,
                true,
                wgpu::CompareFunction::GreaterEqual,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            )
        })
    }

    pub(super) fn terrain_wireframe(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.terrain_wireframe.get_or_init(|| {
            crate::with_shader_stack(|| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("terrain-wireframe"),
                    layout: Some(&self.terrain_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_terrain_wireframe"),
                        compilation_options: Default::default(),
                        buffers: &[Some(solid_terrain_vertex_layout())],
                    },
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::LineList,
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: self.ms(),
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
                        entry_point: Some("fs_wireframe"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: SCENE_FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: crate::pipeline_cache::current(),
                })
            })
        })
    }

    pub(super) fn terrain_water_wireframe(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.terrain_water_wireframe.get_or_init(|| {
            self.make(
                device,
                "terrain-water-wireframe",
                "vs_terrain_water_wireframe",
                "fs_wireframe",
                &[Some(terrain_water_pos_layout())],
                wgpu::PrimitiveTopology::LineList,
                None,
                true,
                wgpu::CompareFunction::GreaterEqual,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            )
        })
    }

    pub(super) fn ssao_down(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.ssao_down.get_or_init(|| self.build_ssao_pipe_targets(device, "ssao depth", "fs_ssao_down", &[
            Some(wgpu::ColorTargetState { format: self.depth_format, blend: None, write_mask: wgpu::ColorWrites::ALL }),
            Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL }),
        ]))
    }

    pub(super) fn ssao_main(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.ssao_main.get_or_init(|| self.build_ssao_pipe(device, "ssao", "fs_ssao", self.ao_format, None))
    }

    pub(super) fn ssao_blur_x(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.ssao_blur_x.get_or_init(|| self.build_ssao_pipe(device, "ssao blur across", "fs_ssao_blur_x", self.ao_format, None))
    }

    pub(super) fn ssao_blur_y(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.ssao_blur_y.get_or_init(|| self.build_ssao_pipe(device, "ssao blur down", "fs_ssao_blur_y", self.ao_format, None))
    }

    // SSAOApply: the sqrt-encoded scene × the occlusion (1x resolved target).
    pub(super) fn ssao_apply(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.ssao_apply.get_or_init(|| self.build_ssao_pipe(
            device,
            "ssao apply",
            "fs_ssao_apply",
            SCENE_FORMAT,
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::Src,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }),
        ))
    }

    // SSAOApply onto the MSAA opaque target before transparents/water/glass draw.
    pub(super) fn ssao_apply_msaa(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        if self.samples <= 1 {
            return self.ssao_apply(device);
        }
        self.ssao_apply_msaa.get_or_init(|| self.build_ssao_pipe_targets_samples(
            device,
            "ssao apply msaa",
            "fs_ssao_apply",
            &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::Src,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::OVER,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            self.samples,
        ))
    }

    pub(crate) fn linear_opaque(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_opaque.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_linear(device, "parts-linear", "vs_part", "fs_part", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), true, wgpu::CompareFunction::GreaterEqual, None, Default::default())
        })
    }

    pub(crate) fn linear_opaque_two_sided(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_opaque_two_sided.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_linear(device, "parts-linear-two-sided", "vs_part", "fs_part", &buffers, wgpu::PrimitiveTopology::TriangleList, None, true, wgpu::CompareFunction::GreaterEqual, None, Default::default())
        })
    }

    pub(crate) fn linear_cutout(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_cutout.get_or_init(|| self.make_cutout(device, "parts-cutout", Some(wgpu::Face::Back)))
    }

    pub(crate) fn linear_cutout_two_sided(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_cutout_two_sided.get_or_init(|| self.make_cutout(device, "parts-cutout-two-sided", None))
    }

    pub(crate) fn linear_terrain(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_terrain.get_or_init(|| self.build_terrain_pipeline(device, "terrain-linear", "fs_terrain", HDR_FORMAT, &[]))
    }

    pub(crate) fn linear_transparent(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_transparent.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_linear(device, "parts-transparent-linear", "vs_part", "fs_part", &buffers, wgpu::PrimitiveTopology::TriangleList, None, false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), Default::default())
        })
    }

    pub(crate) fn linear_transparent_culled(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_transparent_culled.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_linear(device, "parts-transparent-culled-linear", "vs_part", "fs_part", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), Default::default())
        })
    }

    pub(crate) fn linear_decal_color(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.linear_decal_color.get_or_init(|| {
            let buffers = part_vertex_buffers();
            self.make_linear(device, "decal colour linear", "vs_part", "fs_part", &buffers, wgpu::PrimitiveTopology::TriangleList, Some(wgpu::Face::Back), false, wgpu::CompareFunction::GreaterEqual, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), self.decal_bias())
        })
    }

    /// Eagerly compiles all optional pipelines. Called on the desktop
    /// background prebuild thread (`renge-pipelines`) so multi-threaded
    /// native backends pay zero mid-session shader compilation hitches while
    /// single-context (OpenGL) backends compile only pipelines that are
    /// actually drawn.
    pub(super) fn warm_all(&self, device: &wgpu::Device) {
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.opaque(device);
        let _ = self.opaque_two_sided(device);
        for s in 0..2 {
            for t in 0..2 {
                let _ = self.opaque_low(device, s, t);
            }
        }
        for t in 0..2 {
            let _ = self.depth_prepass(device, t);
        }
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.transparent(device);
        let _ = self.transparent_culled(device);
        let _ = self.glass(device);
        let _ = self.glass_culled(device);
        let _ = self.layered_glass(device, false);
        let _ = self.layered_glass(device, true);
        let _ = self.glass_resolve(device);
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.decal_depth(device);
        let _ = self.decal_depth_culled(device);
        let _ = self.decal_color(device);
        let _ = self.linear_decal_color(device);
        for c in 0..2 {
            let _ = self.decal_low(device, c);
        }
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.water_pipeline(device);
        let _ = self.water_terrain_pipeline(device);
        let _ = self.terrain(device);
        let _ = self.terrain_depth(device);
        let _ = self.terrain_low(device);
        let _ = self.grass(device);
        let _ = self.grass_low(device);
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.ssao_down(device);
        let _ = self.ssao_main(device);
        let _ = self.ssao_blur_x(device);
        let _ = self.ssao_blur_y(device);
        let _ = self.ssao_apply(device);
        let _ = self.ssao_apply_msaa(device);
        if crate::gpu_health::oom_seen() {
            return;
        }
        let _ = self.linear_opaque(device);
        let _ = self.linear_opaque_two_sided(device);
        let _ = self.linear_cutout(device);
        let _ = self.linear_cutout_two_sided(device);
        let _ = self.linear_terrain(device);
        let _ = self.linear_transparent(device);
        let _ = self.linear_transparent_culled(device);
    }
}

/// RENGE_SPEC_PIPELINE: force eager specialised fs_part pipelines even on
/// adapters where they are skipped by default.
pub(super) fn spec_pipelines_forced() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_SPEC_PIPELINE").is_some())
}

/// Whether plain opaque runs should use specialised fs_part pipelines
/// (shaders/scene SPEC_*). On by default on desktop non-GL backends except
/// Intel Mesa ANV (where FMA fusion rounds one test-place pixel by 1/255).
/// RENGE_NO_SPEC_PIPELINE disables; RENGE_SPEC_PIPELINE forces on.
pub(super) fn spec_pipelines_for(device: &wgpu::Device) -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OFF.get_or_init(|| std::env::var_os("RENGE_NO_SPEC_PIPELINE").is_some()) {
        return false;
    }
    if spec_pipelines_forced() {
        return true;
    }
    if crate::gpu_caps::single_context_backend(device)
    {
        return false;
    }
    let info = device.adapter_info();
    let is_intel_anv = info.backend == wgpu::Backend::Vulkan
        && (info.vendor == 0x8086 || info.driver.contains("Intel"));
    !is_intel_anv
}

/// An opaque part pipeline (vs_part / fs_part, the opaque pipelines' state:
/// depth write, Greater, no blend) over a module made from `source`.
pub(super) fn opaque_part_pipeline(
    device: &wgpu::Device,
    spec: &(std::sync::Arc<String>, wgpu::PipelineLayout, wgpu::MultisampleState),
    cull: Option<wgpu::Face>,
) -> wgpu::RenderPipeline {
    crate::with_shader_stack(|| opaque_part_pipeline_inner(device, spec, cull))
}

pub(super) fn opaque_part_pipeline_inner(
    device: &wgpu::Device,
    (source, layout, ms): &(std::sync::Arc<String>, wgpu::PipelineLayout, wgpu::MultisampleState),
    cull: Option<wgpu::Face>,
) -> wgpu::RenderPipeline {
    let constants: &[(&str, f64)] = &[];
    let module = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
        label: Some("parts specialised"),
        source: wgpu::ShaderSource::Wgsl(source.as_str().into()),
    });
    let shader = &module;
    let vertex_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 8 => Float32x2, 12 => Float32x4, 11 => Float32x4],
    };
    let instance_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceRaw>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 9 => Float32x4, 10 => Float32x4, 13 => Float32x4],
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("parts-plain-spec"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_part"),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            buffers: &[Some(vertex_layout), Some(instance_layout)],
        },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: cull, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: *ms,
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_part_enc"),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: crate::pipeline_cache::current(),
    })
}

impl ViewportPipelines {
    /// The plain pipelines specialised to `mask`, once made; asks a worker
    /// to make them the first time (opaque_plain draws until then).
    pub(super) fn plain_for(&self, device: &wgpu::Device, mask: u32) -> Option<[wgpu::RenderPipeline; 2]> {
        {
            // Compiling GLSL pipelines on a worker holds the shared GL context
            // lock, which times out and panics after 1 s on Windows WGL.
            if crate::gpu_caps::single_context_backend(device) {
                return None;
            }
            static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *OFF.get_or_init(|| std::env::var_os("RENGE_NO_SPEC_PIPELINE").is_some()) {
                return None;
            }
            let mut map = self.plain_spec.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(&mask) {
                Some(p) => p.clone(),
                // Single-context backend (OpenGL): compile inline, once per
                // mask, instead of contending on the GL context from a worker.
                None if crate::gpu_caps::single_context_backend(device) => {
                    let _b = renge_core::bench::scope("plain_spec_pipeline");
                    let src = (std::sync::Arc::new(spec_source(&self.plain_src.0, false, false, Some(mask))), self.plain_src.1.clone(), self.plain_src.2.clone());
                    let pipes = [Some(wgpu::Face::Back), None].map(|cull| opaque_part_pipeline(device, &src, cull));
                    map.insert(mask, Some(pipes.clone()));
                    Some(pipes)
                }
                None => {
                    map.insert(mask, None);
                    let (device, src, cache) = (device.clone(), self.plain_src.clone(), self.plain_spec.clone());
                    std::thread::Builder::new()
                        .name("renge-pipeline".into())
                        .stack_size(crate::SHADER_STACK_SIZE)
                        .spawn(move || {
                            // (GPU objects drop before the hold: render_thread::quiesce)
                            let Some(_gpu) = crate::render_thread::gpu_work() else { return };
                            let (device, src, cache) = (device, src, cache);
                            let src = (std::sync::Arc::new(spec_source(&src.0, false, false, Some(mask))), src.1, src.2);
                            let pipes = [Some(wgpu::Face::Back), None].map(|cull| opaque_part_pipeline(&device, &src, cull));
                            cache.lock().unwrap_or_else(|e| e.into_inner()).insert(mask, Some(pipes));
                        })
                        .ok();
                    None
                }
            }
        }
    }
}

impl Renderer {
    pub fn preparing_viewport(&mut self, rs: &egui_wgpu::RenderState, quality: Option<crate::quality::Profile>) -> bool {
        if self.target.is_some() || self.pipelines_pending.iter().all(Option::is_none) {
            return false;
        }
        let low_detail = renge_core::renge_settings::performance_value("detail") == "low";
        let slot = sample_slot(self.viewport_samples(rs, quality, low_detail));
        let Some(rx) = &self.pipelines_pending[slot] else { return false };
        match rx.try_recv() {
            Ok(pipelines) => self.pipelines[slot] = Some(pipelines),
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
        self.pipelines_pending[slot] = None;
        false
    }

    pub(super) fn pipelines(&self, samples: u32) -> &ViewportPipelines {
        self.pipelines[sample_slot(samples)].as_deref().expect("viewport pipelines made by ensure_pipelines")
    }

    /// The viewport's passes for `samples` a pixel, built on first use.
    pub(super) fn ensure_pipelines(&mut self, rs: &egui_wgpu::RenderState, samples: u32) -> &ViewportPipelines {
        let slot = sample_slot(samples);
        if self.pipelines[slot].is_none() {
            // (the worker's, when it was started: the same pipelines)
            if let Some(rx) = self.pipelines_pending[slot].take() {
                let _p = renge_core::bench::scope("r_pipelines_wait");
                if let Ok(p) = rx.recv() {
                    self.pipelines[slot] = Some(p);
                }
            }
            if self.pipelines[slot].is_none() {
                let t0 = Instant::now();
                let made = ViewportPipelines::new(
                    &rs.device, &rs.queue, &self.globals_layout, &self.tex_layout, &self.glass_layout,
                    &self.terrain_layout, samples, self.reduced, self.tight, self.caps.depth_bias_clamp(),
                    self.caps.storage_buffers(), full_mat_params(&self.caps), None,
                );
                if renge_core::load_trace::startup_trace() {
                    eprintln!("[startup] viewport pipelines for {samples} sample(s) a pixel built in {} ms", t0.elapsed().as_millis());
                }
                self.pipelines[slot] = Some(Arc::new(made));
            }
        }
        self.pipelines[slot].as_deref().expect("just made")
    }

    /// Lazily builds the `@group(3)` pixel-probe variant of `ViewportPipelines`
    /// on first inspect capture (zero startup or steady-state overhead).
    pub(super) fn ensure_probe_pipelines(&mut self, rs: &egui_wgpu::RenderState, samples: u32) {
        let slot = sample_slot(samples);
        if self.probe_pipelines[slot].is_some() {
            return;
        }
        let probe_bgl = self.pixel_probe.bind_group_layout(&rs.device).clone();
        let made = ViewportPipelines::new(
            &rs.device,
            &rs.queue,
            &self.globals_layout,
            &self.tex_layout,
            &self.glass_layout,
            &self.terrain_layout,
            samples,
            self.reduced,
            self.tight,
            self.caps.depth_bias_clamp(),
            self.caps.storage_buffers(),
            full_mat_params(&self.caps),
            Some(&probe_bgl),
        );
        self.probe_pipelines[slot] = Some(made);
    }
}
