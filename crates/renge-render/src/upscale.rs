//! Fewer pixels, same sharpness: the scene is drawn smaller, each frame
//! shifted by another part of a pixel, and several frames are put together
//! into one full picture, with AMD's FSR 3.1 ported to WGSL (upscale_fsr3.wgsl).
//!
//! It works on the finished picture (after post effects, before screen shaders,
//! highlights and the GUI, which stay at full size). Off, there is none of it.

use egui_wgpu::wgpu;
use renge_core::mech;

use crate::render::DISPLAY_FORMAT;

/// How the "Upscaling" setting has the scene drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ask {
    /// The drawn picture's sides as a share of the full one's.
    pub share: f32,
}

impl Ask {
    /// None: every pixel is drawn. (A picture too small to be worth it is, too.)
    /// `detail` is the shading's: FSR takes the same time whatever the scene
    /// does, so "auto" leaves it out where that is more than it saves.
    pub fn new(setting: &str, out: [u32; 2], detail: f32) -> Option<Self> {
        let share = match setting {
            "auto" if detail < 2.0 => return None,
            "auto" if out[1] >= mech::UPSCALE_PERFORMANCE_PX => mech::UPSCALE_PERFORMANCE,
            "auto" if out[1] >= mech::UPSCALE_BALANCED_PX => mech::UPSCALE_BALANCED,
            "auto" => mech::UPSCALE_QUALITY,
            "native" => 1.0,
            "quality" => mech::UPSCALE_QUALITY,
            "balanced" => mech::UPSCALE_BALANCED,
            "performance" => mech::UPSCALE_PERFORMANCE,
            _ => return None,
        };
        (out[0].min(out[1]) >= mech::UPSCALE_LEAST_PX).then_some(Ask { share })
    }

    pub fn drawn(&self, out: [u32; 2]) -> [u32; 2] {
        out.map(|n| ((n as f32 * self.share).round() as u32).max(1))
    }

    /// The share of the picture's width that is drawn.
    pub fn share(&self) -> f32 {
        self.share
    }

    /// How much finer than the drawn picture textures are read, so that they
    /// are as sharp as at full size.
    pub fn fineness(&self) -> f32 {
        self.share * 0.5
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    size: [f32; 4],
    jitter: [f32; 4],
    look: [f32; 4],
    depth: [f32; 4],
    depth_was: [f32; 4],
}

fn tex(device: &wgpu::Device, label: &str, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    tex.create_view(&Default::default())
}

type Entry<'a> = (u32, wgpu::BindingResource<'a>);

fn at(binding: u32, view: &wgpu::TextureView) -> Entry<'_> {
    (binding, wgpu::BindingResource::TextureView(view))
}

/// Starts a pass that empties `to`.
fn clear<'e>(encoder: &'e mut wgpu::CommandEncoder, label: &'static str, to: &[&wgpu::TextureView]) -> wgpu::RenderPass<'e> {
    let targets: Vec<_> = to
        .iter()
        .map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })
        })
        .collect();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &targets,
        timestamp_writes: crate::gpu_timing::pass(label).as_ref().map(|t| t.render()),
        ..Default::default()
    })
}

fn run(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    label: &'static str,
    pipe: &wgpu::RenderPipeline,
    to: &[&wgpu::TextureView],
    entries: &[Entry],
) {
    let entries: Vec<_> = entries.iter().map(|(binding, r)| wgpu::BindGroupEntry { binding: *binding, resource: r.clone() }).collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout: &pipe.get_bind_group_layout(0), entries: &entries });
    let mut pass = clear(encoder, label, to);
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}

fn pipe(device: &wgpu::Device, module: &wgpu::ShaderModule, entry: &'static str, to: &[wgpu::TextureFormat]) -> wgpu::RenderPipeline {
    let targets: Vec<_> = to.iter().map(|f| Some(wgpu::ColorTargetState::from(*f))).collect();
    crate::with_shader_stack(|| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: wgpu::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets: &targets }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        })
    })
}

struct Fsr3 {
    pipes: Fsr3Pipes,
    prev_depth: wgpu::Buffer,
    motion: [wgpu::TextureView; 2],
    depth: [wgpu::TextureView; 2],
    farthest: wgpu::TextureView,
    luma: [wgpu::TextureView; 2],
    farthest_mip: wgpu::TextureView,
    pyramid: wgpu::TextureView,
    steps: [wgpu::TextureView; 3],
    shading: wgpu::TextureView,
    accumulation: [wgpu::TextureView; 2],
    masks: wgpu::TextureView,
    locks: wgpu::TextureView,
    see_through: [wgpu::TextureView; 2],
    history_luma: [wgpu::TextureView; 2],
    instability: wgpu::TextureView,
    full: [wgpu::TextureView; 2],
}

struct Fsr3Pipes {
    see_through: wgpu::RenderPipeline,
    inputs: wgpu::RenderPipeline,
    halves: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
    shading: wgpu::RenderPipeline,
    reactivity: wgpu::RenderPipeline,
    instability: wgpu::RenderPipeline,
    accumulate: wgpu::RenderPipeline,
    rcas: wgpu::RenderPipeline,
}

pub struct Upscaler {
    ask: Ask,
    size: [u32; 2],
    out: [u32; 2],
    frame: u32,
    phases: u32,
    jitter: [f32; 2],
    was: [f32; 2],
    /// The finished small picture, as it is shown and as linear light.
    small: wgpu::Texture,
    small_view: wgpu::TextureView,
    small_linear: wgpu::TextureView,
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    fsr: Fsr3,
}

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

impl Upscaler {
    pub fn new(device: &wgpu::Device, ask: Ask, size: [u32; 2], out: [u32; 2]) -> Self {
        let srgb = DISPLAY_FORMAT.add_srgb_suffix();
        let small = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("small picture"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: srgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[DISPLAY_FORMAT],
        });
        let module = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some("FSR 3.1"),
            source: wgpu::ShaderSource::Wgsl(include_str!("upscale_fsr3.wgsl").into()),
        });
        let view = |f| small.create_view(&wgpu::TextureViewDescriptor { format: Some(f), ..Default::default() });
        Upscaler {
            ask,
            size,
            out,
            frame: 0,
            phases: (8.0 / (ask.share * ask.share)).round() as u32,
            jitter: [0.0; 2],
            was: [0.0; 2],
            small_view: view(DISPLAY_FORMAT),
            small_linear: view(srgb),
            small,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("upscaler"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("upscaler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            fsr: Fsr3::new(device, &module, size, out),
        }
    }

    pub fn fits(&self, ask: Ask, size: [u32; 2], out: [u32; 2]) -> bool {
        self.ask == ask && self.size == size && self.out == out
    }

    /// Where the finished small picture goes.
    pub fn input(&self) -> (&wgpu::Texture, &wgpu::TextureView) {
        (&self.small, &self.small_view)
    }

    /// The next frame's shift, in clip space.
    pub fn next_shift(&mut self) -> [f32; 2] {
        self.was = self.jitter;
        let i = self.frame % self.phases + 1;
        self.jitter = [halton(i, 2) - 0.5, halton(i, 3) - 0.5];
        [2.0 * self.jitter[0] / self.size[0] as f32, -2.0 * self.jitter[1] / self.size[1] as f32]
    }

    /// Marks what glass, water and effects changed: `scene` is the opaque scene
    /// and the whole one, None when there is nothing see-through.
    pub fn see_through(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, scene: Option<(&wgpu::Texture, &wgpu::TextureView)>) {
        let to = &self.fsr.see_through[(self.frame % 2) as usize];
        match scene {
            Some((opaque, whole)) => run(device, encoder, "gpu: upscale, see-through", &self.fsr.pipes.see_through, &[to],
                &[(0, self.params.as_entire_binding()), at(24, &opaque.create_view(&Default::default())), at(25, whole)]),
            None => drop(clear(encoder, "gpu: upscale, see-through", &[to])),
        }
    }

    /// The small picture into `display`. `depth_was` is `Motion::depth_was`.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        (motion, depth_was): (&wgpu::TextureView, [f32; 4]),
        display: &wgpu::TextureView,
    ) {
        let f = self.frame;
        self.frame += 1;
        let [w, h] = self.size.map(|n| n as f32);
        let sharpness = mech::UPSCALE_SHARPNESS[usize::from(self.ask.share >= 1.0)];
        let params = Params {
            size: [w, h, self.out[0] as f32, self.out[1] as f32],
            jitter: [self.jitter[0], self.jitter[1], self.was[0], self.was[1]],
            look: [f.min(1 << 20) as f32, sharpness, self.phases as f32, mech::UPSCALE_STUD_M],
            depth: [mech::UPSCALE_SEE_THROUGH, mech::NEAR, mech::UPSCALE_GONE_NEARER, mech::UPSCALE_GONE_PX],
            depth_was,
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let set = (0, self.params.as_entire_binding());
        let smooth = (1, wgpu::BindingResource::Sampler(&self.sampler));
        let turn = ((f % 2) as usize, ((f + 1) % 2) as usize);
        self.fsr.encode(device, encoder, set, smooth, turn, (&self.small_linear, depth, motion, display));
    }
}

impl Fsr3 {
    fn new(device: &wgpu::Device, m: &wgpu::ShaderModule, size: [u32; 2], out: [u32; 2]) -> Self {
        use wgpu::TextureFormat::{R16Float, R32Float, R8Unorm, Rg16Float, Rgba16Float, Rgba8Unorm};
        let half = size.map(|n| n / 2);
        let t = |label, size, format| tex(device, label, size, format);
        let two = |label, size, format| [t(label, size, format), t(label, size, format)];
        let pyramid = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("FSR change pyramid"),
            size: wgpu::Extent3d { width: half[0], height: half[1], depth_or_array_layers: 1 },
            mip_level_count: 3,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Rg16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Fsr3 {
            pipes: Fsr3Pipes {
                see_through: pipe(device, m, "fs_see_through", &[R8Unorm]),
                inputs: pipe(device, m, "fs_inputs", &[Rg16Float, R32Float, R16Float, R16Float]),
                halves: pipe(device, m, "fs_halves", &[Rg16Float, R16Float]),
                smaller: pipe(device, m, "fs_smaller", &[Rg16Float]),
                shading: pipe(device, m, "fs_shading", &[R8Unorm]),
                reactivity: pipe(device, m, "fs_reactivity", &[Rgba8Unorm, R8Unorm, R8Unorm]),
                instability: pipe(device, m, "fs_instability", &[Rgba16Float, R16Float]),
                accumulate: pipe(device, m, "fs_accumulate", &[Rgba16Float]),
                rcas: pipe(device, m, "fs_rcas", &[DISPLAY_FORMAT]),
            },
            prev_depth: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("FSR previous depth"),
                size: u64::from(size[0]) * u64::from(size[1]) * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            motion: two("FSR motion", size, Rg16Float),
            depth: two("FSR depth", size, R32Float),
            farthest: t("FSR farthest", size, R16Float),
            luma: two("FSR luma", size, R16Float),
            farthest_mip: t("FSR farthest, half", half, R16Float),
            pyramid: pyramid.create_view(&Default::default()),
            steps: std::array::from_fn(|i| {
                pyramid.create_view(&wgpu::TextureViewDescriptor { base_mip_level: i as u32, mip_level_count: Some(1), ..Default::default() })
            }),
            shading: t("FSR shading change", half, R8Unorm),
            accumulation: two("FSR accumulation", size, R8Unorm),
            masks: t("FSR masks", size, Rgba8Unorm),
            locks: t("FSR locks", size, R8Unorm),
            see_through: two("FSR see-through", size, R8Unorm),
            history_luma: two("FSR luma history", size, Rgba16Float),
            instability: t("FSR luma instability", size, R16Float),
            full: two("FSR picture", out, Rgba16Float),
        }
    }

    fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        set: Entry,
        smooth: Entry,
        (now, old): (usize, usize),
        (small, depth, motion, display): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
    ) {
        let p = &self.pipes;
        encoder.clear_buffer(&self.prev_depth, 0, None);
        let mut go = |label, pipe, to: &[&wgpu::TextureView], entries: &[Entry]| run(device, encoder, label, pipe, to, entries);
        go("gpu: upscale, inputs", &p.inputs, &[&self.motion[now], &self.depth[now], &self.farthest, &self.luma[now]],
            &[set.clone(), at(2, small), at(3, depth), at(4, motion), (5, self.prev_depth.as_entire_binding())]);
        go("gpu: upscale, changes", &p.halves, &[&self.steps[0], &self.farthest_mip],
            &[set.clone(), at(7, &self.motion[now]), at(9, &self.farthest), at(10, &self.luma[now]), at(11, &self.luma[old])]);
        for i in 1..3 {
            go("gpu: upscale, changes", &p.smaller, &[&self.steps[i]], &[at(14, &self.steps[i - 1])]);
        }
        go("gpu: upscale, changes", &p.shading, &[&self.shading], &[set.clone(), smooth.clone(), at(13, &self.pyramid)]);
        go("gpu: upscale, reactivity", &p.reactivity, &[&self.masks, &self.accumulation[now], &self.locks],
            &[set.clone(), smooth.clone(), (6, self.prev_depth.as_entire_binding()), at(7, &self.motion[now]), at(8, &self.depth[now]),
                at(27, &self.motion[old]), at(28, &self.depth[old]),
                at(10, &self.luma[now]), at(23, &self.see_through[now]), at(26, &self.see_through[old]), at(15, &self.shading), at(16, &self.accumulation[old])]);
        go("gpu: upscale, instability", &p.instability, &[&self.history_luma[now], &self.instability],
            &[set.clone(), smooth.clone(), at(7, &self.motion[now]), at(10, &self.luma[now]), at(17, &self.masks), at(19, &self.history_luma[old])]);
        go("gpu: upscale", &p.accumulate, &[&self.full[now]],
            &[set.clone(), smooth, at(2, small), at(7, &self.motion[now]), at(12, &self.farthest_mip), at(17, &self.masks),
                at(18, &self.locks), at(20, &self.instability), at(21, &self.full[old])]);
        go("gpu: upscale, sharpen", &p.rcas, &[display], &[set, at(22, &self.full[now])]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_draws_fewer_pixels_the_more_the_screen_has() {
        let share = |setting, out, detail| Ask::new(setting, out, detail).map(|a| a.share);
        assert_eq!(share("auto", [1920, 1080], 2.0), Some(mech::UPSCALE_QUALITY));
        assert_eq!(share("auto", [2560, 1440], 2.0), Some(mech::UPSCALE_BALANCED));
        assert_eq!(share("auto", [2940, 1912], 2.0), Some(mech::UPSCALE_PERFORMANCE));
        // (cheap shading: it would cost more than it saves)
        assert_eq!(share("auto", [2940, 1912], 1.0), None);
        assert_eq!(share("quality", [2940, 1912], 0.0), Some(mech::UPSCALE_QUALITY));
        assert_eq!(share("native", [2940, 1912], 2.0), Some(1.0));
        assert_eq!(share("off", [2940, 1912], 2.0), None);
        assert_eq!(share("quality", [64, 64], 2.0), None);
        assert_eq!(Ask { share: 0.5 }.drawn([2940, 1911]), [1470, 956]);
    }

    #[test]
    fn the_shifts_of_a_round_cover_the_pixel() {
        let mut cells = [false; 16];
        for i in 1..=18 {
            let at = [halton(i, 2), halton(i, 3)].map(|v| (v * 4.0) as usize);
            cells[at[1] * 4 + at[0]] = true;
        }
        assert!(cells.iter().filter(|c| **c).count() >= 14, "{cells:?}");
    }
}
