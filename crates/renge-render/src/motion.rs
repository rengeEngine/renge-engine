//! Movement: how far every pixel's surface moved on screen since the last
//! frame, for whatever puts several frames together (upscaling, smoothing).
//!
//! Two parts, both from what the scene pass left behind (motion.wgsl):
//! - Still things: one full-screen pass works the movement out from the
//!   scene's depth and the last frame's camera.
//! - Things that moved by themselves are drawn again over that, each with its
//!   place, size and (skinned) shape in the last frame. That is only what
//!   moved, so a still scene costs the one pass.
//!
//! Nothing here runs, and nothing is kept, until something asks for it
//! (`Motion::wanted`): an effect that is off costs nothing.
//!
//! Not covered: things that are see-through by more than half, particles,
//! beams, ForceFields and signs that float free. The pixel then has the
//! movement of what is behind them.

use egui_wgpu::wgpu;
use glam::{DMat4, DVec3, Mat4, Vec3};
use rbx_dom_weak::types::Ref;
use renge_core::math::Xform;
use renge_core::mech;

use crate::render::{RefMap, DEPTH_FORMAT, DISPLAY_FORMAT};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// One moved thing: where it is and where it was.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Moved {
    /// The axes, each with a part of the place in w, then the size.
    pub now: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub uvt: [f32; 4],
    pub was: [[f32; 4]; 4],
}

const VERTEX_ATTRS: &[wgpu::VertexAttribute] = &[
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 8 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 11 },
];
const MOVED_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
    2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
    9 => Float32x4, 7 => Float32x4, 10 => Float32x4, 12 => Float32x4, 13 => Float32x4
];
const WAS_ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![14 => Float32x3];

/// The mesh, the moved things, and the mesh's points in the last frame.
pub fn vertex_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 3] {
    let vertex = std::mem::size_of::<renge_core::vertex::Vertex>() as u64;
    let layout = |array_stride, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride, step_mode, attributes });
    [
        layout(vertex, wgpu::VertexStepMode::Vertex, VERTEX_ATTRS),
        layout(std::mem::size_of::<Moved>() as u64, wgpu::VertexStepMode::Instance, MOVED_ATTRS),
        layout(vertex, wgpu::VertexStepMode::Vertex, WAS_ATTRS),
    ]
}

pub fn color_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL }
}

/// Drawn over the still pass's depth, which is `MOTION_DEPTH_SLACK` further
/// off; the bias makes up for a slope between a sample and the pixel's middle.
pub fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
        stencil: Default::default(),
        bias: wgpu::DepthBiasState { constant: 0, slope_scale: 1.0, clamp: 0.0 },
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    view_proj: [[f32; 4]; 4],
    was_view_proj: [[f32; 4]; 4],
    reproject: [[f32; 4]; 4],
    was_cam: [f32; 4],
    look: [f32; 4],
    wave: [f32; 4],
    was_wave: [f32; 4],
    shift: [f32; 4],
}

/// A frame's camera and clocks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seen {
    /// Camera-relative, as the parts are drawn.
    pub view_proj: Mat4,
    pub cam: Vec3,
    /// The clock grass sways by, and the one games' shaders read.
    pub sway: f32,
    pub time: f32,
    /// The water's waves (water.rs `wave_shape`).
    pub wave: [f32; 4],
}

/// How far away a still point was in the last frame: its distance now times
/// (x, y in clip space, 1) · xyw, plus z.
fn depth_was(reproject: Mat4) -> [f32; 4] {
    let r = reproject.row(3);
    [r.x, r.y, r.z * renge_core::mech::NEAR, r.w]
}

/// This frame's clip position of a still point to the last frame's.
pub fn reproject(now: &Seen, was: &Seen) -> Mat4 {
    let step = DVec3::from(now.cam) - DVec3::from(was.cam);
    (was.view_proj.as_dmat4() * DMat4::from_translation(step) * now.view_proj.as_dmat4().inverse()).as_mat4()
}

struct Targets {
    size: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// The pipelines, for one sample count of the scene.
pub struct Pipes {
    still: wgpu::RenderPipeline,
    /// [back faces left out, both sides]
    solid: [wgpu::RenderPipeline; 2],
    cutout: [wgpu::RenderPipeline; 2],
    pub grass: wgpu::RenderPipeline,
    pub water: wgpu::RenderPipeline,
    shown: wgpu::RenderPipeline,
}

impl Targets {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Option<Self> {
        if crate::gpu_health::oom_seen() {
            return None;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let make = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let texture = make("movement", FORMAT);
        let depth = make("movement depth", DEPTH_FORMAT).create_view(&Default::default());
        if let Some(e) = crate::gpu_caps::pop_error_scope(scope) {
            crate::gpu_health::mark_oom("movement", &e.to_string());
            return None;
        }
        Some(Targets { size, view: texture.create_view(&Default::default()), texture, depth })
    }
}

impl Pipes {
    pub fn part(&self, cutout: bool, two_sided: bool) -> &wgpu::RenderPipeline {
        &(if cutout { &self.cutout } else { &self.solid })[usize::from(two_sided)]
    }
}

/// What the pipelines are made from (render/).
pub struct Making<'a> {
    pub shader: &'a wgpu::ShaderModule,
    pub globals: &'a wgpu::BindGroupLayout,
    pub textures: &'a wgpu::BindGroupLayout,
    pub grass: wgpu::VertexBufferLayout<'static>,
    pub water: wgpu::VertexBufferLayout<'static>,
    pub samples: u32,
}

/// Movement written to files, to check it against the pictures
/// (`RENGE_MOTION=frames:FOLDER,FIRST,COUNT`).
struct Record {
    folder: std::path::PathBuf,
    first: u64,
    count: u64,
}

pub struct Motion {
    /// Something reads the movement.
    pub wanted: bool,
    /// `RENGE_MOTION` asks for it.
    pub asked: bool,
    /// Another camera's picture or window is being drawn: not the main
    /// view's movement.
    pub away: bool,
    /// See `depth_was`.
    pub depth_was: [f32; 4],
    /// Show it in place of the picture (`RENGE_MOTION=view`).
    show: bool,
    record: Option<Record>,
    frame: u64,
    layout: wgpu::BindGroupLayout,
    depth_layouts: [wgpu::BindGroupLayout; 2],
    picture_layout: wgpu::BindGroupLayout,
    buffer: wgpu::Buffer,
    pub group: wgpu::BindGroup,
    targets: Option<Targets>,
    pipes: [Option<Pipes>; 3],
    /// The parts that changed since the last frame, and where in `places`
    /// their draws are as it had them.
    was: RefMap<(u32, u32)>,
    places: Vec<(Xform, Vec3)>,
    seen: Option<Seen>,
    moved: Option<wgpu::Buffer>,
}

impl Motion {
    pub fn new(device: &wgpu::Device) -> Self {
        let asked = std::env::var("RENGE_MOTION").unwrap_or_default();
        let record = asked.strip_prefix("frames:").and_then(|s| {
            let mut s = s.rsplitn(3, ',');
            let (count, first, folder) = (s.next()?.parse().ok()?, s.next()?.parse().ok()?, s.next()?);
            Some(Record { folder: folder.into(), first, count })
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("movement"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let one_texture = |label, sample_type, multisampled| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled },
                    count: None,
                }],
            })
        };
        let depth_type = crate::gpu_caps::depth_sample_type(device);
        let depth_layouts = [false, true].map(|ms| one_texture("movement: scene depth", depth_type, ms));
        let picture_layout = one_texture("movement: shown", wgpu::TextureSampleType::Float { filterable: false }, false);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("movement"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("movement"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        Motion {
            wanted: !asked.is_empty(),
            asked: !asked.is_empty(),
            depth_was: [0.0, 0.0, 0.0, 1.0],
            away: false,
            show: asked == "view",
            record,
            frame: 0,
            layout,
            depth_layouts,
            picture_layout,
            buffer,
            group,
            targets: None,
            pipes: [None, None, None],
            was: RefMap::default(),
            places: Vec::new(),
            seen: None,
            moved: None,
        }
    }

    /// The bind group layout of `mo` (motion.wgsl).
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    /// A part is about to change: where its draws are now is where they were
    /// in the last frame. Only the first change of a frame counts.
    pub fn before(&mut self, r: Ref, draws: impl ExactSizeIterator<Item = (Xform, Vec3)>) {
        if !self.wanted || self.away {
            return;
        }
        let places = &mut self.places;
        self.was.entry(r).or_insert_with(|| {
            let first = places.len() as u32;
            let n = draws.len() as u32;
            places.extend(draws);
            (first, n)
        });
    }

    /// Where draw `at` of the part's `of` was; None when it didn't change
    /// (or is drawn in another way now, so its old place says nothing).
    pub fn was(&self, r: Ref, at: usize, of: usize) -> Option<(Xform, Vec3)> {
        let &(first, n) = self.was.get(&r)?;
        (n as usize == of).then(|| self.places[first as usize + at])
    }

    pub fn changed(&self) -> impl Iterator<Item = Ref> + '_ {
        self.was.keys().copied()
    }

    /// Whether there is a last frame to have moved since.
    pub fn has_past(&self) -> bool {
        self.wanted && self.seen.is_some()
    }

    /// Starts over: the next frame has no last frame (a new place).
    pub fn forget(&mut self) {
        self.seen = None;
        self.was.clear();
        self.places.clear();
    }

    /// The frame is drawn: from here on it is the last one.
    pub fn end_frame(&mut self, now: Seen) {
        self.was.clear();
        self.places.clear();
        if self.wanted {
            self.seen = Some(now);
            self.frame += 1;
        } else {
            self.seen = None;
            self.targets = None;
        }
    }

    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.view)
    }

    /// The movement of the last frame drawn.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.texture)
    }

    /// Makes what the frame needs. False when the graphics card has no room.
    pub fn ready(&mut self, device: &wgpu::Device, size: [u32; 2], slot: usize, from: &Making) -> bool {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = None;
            self.targets = Targets::new(device, size);
        }
        if self.targets.is_some() && self.pipes[slot].is_none() {
            self.pipes[slot] = Some(self.make(device, from));
        }
        self.targets.is_some()
    }

    fn make(&self, device: &wgpu::Device, from: &Making) -> Pipes {
        let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 })
        };
        let still = layout("movement: still", &[None, Some(&self.depth_layouts[usize::from(from.samples > 1)]), Some(&self.layout)]);
        let parts = layout("movement: parts", &[Some(from.globals), Some(from.textures), Some(&self.layout)]);
        let ground = layout("movement: grass and water", &[Some(from.globals), None, Some(&self.layout)]);
        let shown = layout("movement: shown", &[None, Some(&self.picture_layout)]);
        let pipe = |label, layout: &wgpu::PipelineLayout, (vs, fs): (&str, &str), buffers: &[Option<wgpu::VertexBufferLayout>], cull, depth, target| {
            crate::with_shader_stack(|| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(layout),
                    vertex: wgpu::VertexState { module: from.shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                    primitive: wgpu::PrimitiveState { cull_mode: cull, ..Default::default() },
                    depth_stencil: depth,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState { module: from.shader, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(target)] }),
                    multiview_mask: None,
                    cache: crate::pipeline_cache::current(),
                })
            })
        };
        let part = |label, fs, cull| pipe(label, &parts, ("vs_motion", fs), &vertex_buffers(), cull, Some(depth_state()), color_target());
        let back = Some(wgpu::Face::Back);
        let any = wgpu::DepthStencilState { depth_compare: Some(wgpu::CompareFunction::Always), bias: Default::default(), ..depth_state() };
        let display = wgpu::ColorTargetState { format: DISPLAY_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL };
        Pipes {
            still: pipe("movement: still", &still, ("vs_post", "fs_motion_still"), &[], None, Some(any), color_target()),
            solid: [part("movement: parts", "fs_motion", back), part("movement: two-sided parts", "fs_motion", None)],
            cutout: [part("movement: cutouts", "fs_motion_cutout", back), part("movement: two-sided cutouts", "fs_motion_cutout", None)],
            grass: pipe("movement: grass", &ground, ("vs_motion_grass", "fs_motion"), &[Some(from.grass.clone())], None, Some(depth_state()), color_target()),
            water: pipe("movement: water", &ground, ("vs_motion_water", "fs_motion"), &[Some(from.water.clone())], None, Some(depth_state()), color_target()),
            shown: pipe("movement: shown", &shown, ("vs_post", "fs_motion_view"), &[], None, None, display),
        }
    }

    pub fn pipes(&self, slot: usize) -> &Pipes {
        self.pipes[slot].as_ref().expect("made by `ready`")
    }

    /// Writes the frame's cameras and moved things.
    pub fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, now: &Seen, size: [u32; 2], shift: [f32; 2], moved: &[Moved]) {
        let was = self.seen.unwrap_or(*now);
        let reproject = reproject(now, &was);
        self.depth_was = depth_was(reproject);
        let params = Params {
            view_proj: now.view_proj.to_cols_array_2d(),
            was_view_proj: was.view_proj.to_cols_array_2d(),
            reproject: reproject.to_cols_array_2d(),
            was_cam: was.cam.extend(was.sway).to_array(),
            look: [was.time, size[0] as f32, size[1] as f32, 0.0],
            wave: now.wave,
            was_wave: was.wave,
            shift: [shift[0], shift[1], 0.0, 0.0],
        };
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&params));
        if moved.is_empty() {
            return;
        }
        let bytes = std::mem::size_of_val(moved) as u64;
        if self.moved.as_ref().is_none_or(|b| b.size() < bytes) {
            self.moved = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("moved things"),
                size: bytes.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(b) = &self.moved {
            queue.write_buffer(b, 0, bytemuck::cast_slice(moved));
        }
    }

    /// The things given to `write`, for vertex buffer 1.
    pub fn moved(&self) -> Option<&wgpu::Buffer> {
        self.moved.as_ref()
    }

    /// The pass, with the still things in it, for what moved to be drawn over.
    /// `mo` is bound; the scene's own groups aren't.
    pub fn pass(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, slot: usize, depth: &wgpu::TextureView) -> Option<wgpu::RenderPass<'static>> {
        let targets = self.targets.as_ref()?;
        let multisampled = depth.texture().sample_count() > 1;
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("movement: scene depth"),
            layout: &self.depth_layouts[usize::from(multisampled)],
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) }],
        });
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("movement"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: if self.record.is_some() { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: crate::gpu_timing::pass("gpu: movement").as_ref().map(|t| t.render()),
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        pass.set_pipeline(&self.pipes(slot).still);
        pass.set_bind_group(1, &scene, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..3, 0..1);
        Some(pass)
    }

    /// The movement in place of the finished picture, when asked for.
    pub fn show(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, display: &wgpu::TextureView) {
        let (true, Some(t), Some(pipes)) = (self.show, &self.targets, self.pipes.iter().flatten().next()) else { return };
        let picture = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("movement: shown"),
            layout: &self.picture_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&t.view) }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("movement: shown"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: display,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipes.shown);
        pass.set_bind_group(1, &picture, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Whether frames are being written out.
    pub fn records(&self) -> bool {
        self.record.is_some()
    }

    /// Writes the frame just finished to the folder asked for: its picture
    /// (N.rgba), movement (N.motion, two half floats) and depth (N.depth).
    pub fn record(&self, device: &wgpu::Device, queue: &wgpu::Queue, display: &wgpu::Texture) {
        let (Some(to), Some(t)) = (&self.record, &self.targets) else { return };
        if !(to.first..to.first + to.count).contains(&self.frame) {
            return;
        }
        let _ = std::fs::create_dir_all(&to.folder);
        let _ = std::fs::write(to.folder.join("size.txt"), format!("{} {}\n", t.size[0], t.size[1]));
        for (name, texture) in [("rgba", display), ("motion", &t.texture), ("depth", t.depth.texture())] {
            if let Some(data) = read(device, queue, texture) {
                if let Err(e) = std::fs::write(to.folder.join(format!("{}.{name}", self.frame - to.first)), data) {
                    eprintln!("movement not written: {e}");
                }
            }
        }
    }

    /// The last frame's movement in pixels, row by row, for tests and tools.
    pub fn pixels(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Vec<[f32; 2]>> {
        // (the frame's commands are submitted before the copy)
        crate::render_thread::wait();
        let t = self.targets.as_ref()?;
        let [w, h] = t.size.map(|n| n as f32);
        let data = read(device, queue, &t.texture)?;
        Some(data.chunks_exact(4).map(|p| [half(p[0], p[1]) * w, half(p[2], p[3]) * h]).collect())
    }
}

/// A half float's two bytes.
fn half(a: u8, b: u8) -> f32 {
    let bits = u32::from(u16::from_le_bytes([a, b]));
    let (sign, exp, frac) = (bits >> 15, bits >> 10 & 31, bits & 1023);
    let size = match exp {
        0 => frac as f32 * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1024 + frac) as f32 * 2f32.powi(exp as i32 - 25),
    };
    if sign == 1 { -size } else { size }
}

/// A texture's pixels (4 bytes each), without padding.
fn read(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Option<Vec<u8>> {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("movement, read back"),
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    rx.recv().ok()?.ok()?;
    let data = buf.slice(..).get_mapped_range().ok()?;
    Some(data.chunks_exact(row as usize).flat_map(|r| r[..w as usize * 4].iter().copied()).collect())
}

/// The movement's own numbers for shaders/scene.
pub fn constants() -> String {
    format!(
        "const MOTION_UNSEEN: f32 = {:?};\nconst MOTION_DEPTH_SLACK: f32 = {:?};\nconst MOTION_MIN_ALPHA: f32 = {:?};\n",
        mech::MOTION_UNSEEN, mech::MOTION_DEPTH_SLACK, mech::MOTION_MIN_ALPHA,
    )
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
