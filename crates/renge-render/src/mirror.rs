//! Reflections of what is on the screen: the finished scene of each frame,
//! kept at half size for the next one. A shiny surface follows its reflected
//! ray through that picture (shaders/scene surroundings.wgsl `mirrored`) and
//! shows what it meets; where it meets nothing it reflects the surroundings
//! as before. A surface that isn't shiny, and the setting being off, cost
//! nothing. Its distances also serve the shadows where things touch
//! (shaders/scene contact.wgsl).

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use renge_core::mech;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Keep {
    near: f32,
    k: f32,
    pad: [f32; 2],
}

/// What stands in for the picture while there is none.
pub fn none(device: &wgpu::Device) -> wgpu::TextureView {
    texture(device, [1, 1], 1).create_view(&Default::default())
}

fn texture(device: &wgpu::Device, [width, height]: [u32; 2], mips: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("reflections: last frame"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// How a picture was taken.
#[derive(Clone, Copy)]
struct Taken {
    view_proj: Mat4,
    camera: Vec3,
}

pub struct Mirror {
    /// Of the scene it is made from.
    size: [u32; 2],
    samples: u32,
    view: wgpu::TextureView,
    mips: Vec<wgpu::TextureView>,
    keep: wgpu::Buffer,
    first: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
    first_bg: wgpu::BindGroup,
    smaller_bgs: Vec<wgpu::BindGroup>,
    taken: Option<Taken>,
    /// Frames kept.
    count: u32,
    /// What it is kept for.
    pub uses: Uses,
}

/// What wants the last frame.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Uses {
    pub reflections: bool,
    pub contact: bool,
}

impl Mirror {
    pub fn new(device: &wgpu::Device, size: [u32; 2], samples: u32, scene: &wgpu::TextureView, depth: &wgpu::TextureView, uses: Uses) -> Self {
        let half = size.map(|n| n.div_ceil(2).max(1));
        let count = (half[0].min(half[1]).max(1).ilog2() + 1).min(if uses.reflections { mech::MIRROR_MIPS } else { 1 });
        let tex = texture(device, half, count);
        let mips: Vec<_> = (0..count)
            .map(|n| tex.create_view(&wgpu::TextureViewDescriptor { base_mip_level: n, mip_level_count: Some(1), ..Default::default() }))
            .collect();
        let source = format!("const FAR: f32 = {:?};\n{}", mech::MIRROR_FAR, include_str!("mirror.wgsl"))
            .replace("DEPTH_TEXTURE", if samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" });
        let shader = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some("reflections: last frame"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = |fs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("reflections: last frame"),
                layout: None,
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: crate::pipeline_cache::current(),
            })
        };
        let (first, smaller) = (pipeline("fs_first"), pipeline("fs_smaller"));
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let keep = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("reflections: last frame"),
            size: std::mem::size_of::<Keep>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        use wgpu::BindingResource as B;
        let first_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("reflections: scene"),
            layout: &first.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: keep.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: B::TextureView(scene) },
                wgpu::BindGroupEntry { binding: 2, resource: B::Sampler(&linear) },
                wgpu::BindGroupEntry { binding: 3, resource: B::TextureView(depth) },
            ],
        });
        let smaller_bgs = mips[..mips.len() - 1]
            .iter()
            .map(|from| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("reflections: smaller"),
                    layout: &smaller.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 1, resource: B::TextureView(from) },
                        wgpu::BindGroupEntry { binding: 2, resource: B::Sampler(&linear) },
                    ],
                })
            })
            .collect();
        Self { size, samples, view: tex.create_view(&Default::default()), mips, keep, first, smaller, first_bg, smaller_bgs, taken: None, count: 0, uses }
    }

    pub fn fits(&self, size: [u32; 2], samples: u32) -> bool {
        self.size == size && self.samples == samples
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Where a point (from this frame's camera) was in the kept picture, and
    /// x 1 = to reflect, w for contact shadows
    /// (`contact`), y how many of its pixels
    /// a stud covers a stud away.
    pub fn globals(&self, camera: Vec3, upscaled: bool) -> ([[f32; 4]; 4], [f32; 4]) {
        let Some(t) = self.taken else { return Default::default() };
        let from = t.view_proj * Mat4::from_translation(camera - t.camera);
        let pixels = t.view_proj.row(1).truncate().length() * self.size[1] as f32 * 0.25;
        (from.to_cols_array_2d(), [f32::from(self.uses.reflections), pixels, self.mips.len() as f32 - 1.0, self.contact(upscaled)])
    }

    /// 0 off; 0.25 on; from 1 up on with upscaling, and the part
    /// after the point goes through 0 to 1 from frame to frame.
    fn contact(&self, upscaled: bool) -> f32 {
        match (self.uses.contact, upscaled) {
            (false, _) => 0.0,
            (true, false) => 0.25,
            (true, true) => 1.0 + (self.count % 64) as f32 * 0.618_034 % 1.0,
        }
    }

    /// Keeps the scene as it is now. `k`: what its colours are stored times.
    pub fn take(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, view_proj: Mat4, camera: Vec3, k: f32) {
        // (an orthographic camera sees no distances)
        if view_proj.row(3).truncate() == Vec3::ZERO {
            self.taken = None;
            return;
        }
        queue.write_buffer(&self.keep, 0, bytemuck::bytes_of(&Keep { near: mech::NEAR, k, pad: [0.0; 2] }));
        for (n, to) in self.mips.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reflections: last frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: crate::gpu_timing::pass("gpu: reflections").as_ref().map(|t| t.render()),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if n == 0 {
                pass.set_pipeline(&self.first);
                pass.set_bind_group(0, &self.first_bg, &[]);
            } else {
                pass.set_pipeline(&self.smaller);
                pass.set_bind_group(0, &self.smaller_bgs[n - 1], &[]);
            }
            pass.draw(0..3, 0..1);
        }
        self.taken = Some(Taken { view_proj, camera });
        self.count = self.count.wrapping_add(1);
    }
}
