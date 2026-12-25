//! The pipelines that draw what casts shadows into the sun's and the lamps'
//! shadow maps.

use super::*;
use super::layouts::Layouts;

pub(super) struct CasterPipes {
    pub(super) lshadow_pipe: wgpu::RenderPipeline,
    pub(super) lshadow_cutout_pipe: wgpu::RenderPipeline,
    pub(super) shadow: wgpu::RenderPipeline,
    pub(super) shadow_cutout: wgpu::RenderPipeline,
    pub(super) terrain_shadow: wgpu::RenderPipeline,
    pub(super) terrain_shadow_back: wgpu::RenderPipeline,
    pub(super) grass_shadow: wgpu::RenderPipeline,
}

impl CasterPipes {
    pub(super) fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layouts: &Layouts,
        lamp_faces: &wgpu::BindGroupLayout,
        sun_pass: &wgpu::BindGroupLayout,
    ) -> Self {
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
        use wgpu::CompareFunction as C;
        use wgpu::PrimitiveTopology as T;
        // Local light shadow faces: 16-bit linear depth (`lin ∈ [0, 1]`) +
        // scratch depth, blended by minimum so moving casters draw cleanly over
        // copied static linear depth with no full-atlas depth buffer (lshadow.rs).
        let lshadow_blend = Some(wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Min },
            alpha: wgpu::BlendComponent::REPLACE,
        });
        let lshadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light shadow"),
            bind_group_layouts: &[Some(&layouts.shadow_globals), Some(lamp_faces)],
            immediate_size: 0,
        });
        let lshadow_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("light shadow"),
            layout: Some(&lshadow_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_light_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout.clone()), Some(instance_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_light_shadow"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: LSHADOW_LIN_FORMAT,
                    blend: lshadow_blend,
                    write_mask: wgpu::ColorWrites::RED,
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let lshadow_cutout_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light shadow cutout"),
            bind_group_layouts: &[Some(&layouts.shadow_globals), Some(lamp_faces), Some(&layouts.textures)],
            immediate_size: 0,
        });
        let lshadow_cutout_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("light shadow cutout"),
            layout: Some(&lshadow_cutout_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_light_shadow_cutout"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout.clone()), Some(instance_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_light_shadow_cutout"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: LSHADOW_LIN_FORMAT,
                    blend: lshadow_blend,
                    write_mask: wgpu::ColorWrites::RED,
                })],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        // A cascade of the sun's shadow: depth only, both sides (thin
        // parts). No depth bias: the EVSM test's minimum variance is the bias.
        // Use hardware per-fragment depth clamping when available so giant
        // triangles spanning the cascade (e.g. Baseplate) aren't warped by
        // per-vertex near clamping and far-clipped out of the depth map.
        let shadow_depth_clamp = device.features().contains(wgpu::Features::DEPTH_CLIP_CONTROL);
        let shadow_vs_constants: &[(&str, f64)] = if shadow_depth_clamp {
            &[("SHADOW_DEPTH_CLAMP", 1.0)]
        } else {
            &[]
        };
        let shadow_vs_opts = wgpu::PipelineCompilationOptions {
            constants: shadow_vs_constants,
            ..Default::default()
        };
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow"),
            bind_group_layouts: &[Some(&layouts.shadow_globals), Some(sun_pass)],
            immediate_size: 0,
        });
        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow"),
                compilation_options: shadow_vs_opts.clone(),
                buffers: &[Some(vertex_layout.clone()), Some(instance_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: None,
                unclipped_depth: shadow_depth_clamp,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let shadow_cutout_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow cutout"),
            bind_group_layouts: &[Some(&layouts.shadow_globals), Some(sun_pass), Some(&layouts.textures)],
            immediate_size: 0,
        });
        let shadow_cutout = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow cutout"),
            layout: Some(&shadow_cutout_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow_cutout"),
                compilation_options: shadow_vs_opts.clone(),
                buffers: &[Some(vertex_layout), Some(instance_layout)],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: None,
                unclipped_depth: shadow_depth_clamp,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_shadow_cutout"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let terrain_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain shadow"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_terrain_shadow"),
                compilation_options: shadow_vs_opts.clone(),
                buffers: &[Some(solid_terrain_pos_layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: None,
                unclipped_depth: shadow_depth_clamp,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let terrain_shadow_back = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain shadow back"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_terrain_shadow"),
                compilation_options: shadow_vs_opts.clone(),
                buffers: &[Some(solid_terrain_pos_layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                unclipped_depth: shadow_depth_clamp,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let grass_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grass shadow"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_grass_shadow"),
                compilation_options: shadow_vs_opts,
                buffers: &[Some(grass_vertex_layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: T::TriangleList,
                cull_mode: None,
                unclipped_depth: shadow_depth_clamp,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(C::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        CasterPipes { lshadow_pipe, lshadow_cutout_pipe, shadow, shadow_cutout, terrain_shadow, terrain_shadow_back, grass_shadow }
    }
}
