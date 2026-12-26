//! Haze and light beams (the Haze class: renge-core's haze_class.rs). The air
//! in front of the camera is cut into a coarse grid, finer near by. Before a
//! frame is drawn, a compute shader works out how much light each cell of it
//! sends to the camera, lamps and sun with their shadows, and mixes that with
//! the last frame's; a second one adds the cells up from the camera outwards.
//! Everything drawn then reads one place in the result (shaders/scene air.wgsl
//! `hazed`), see-through things and the sky too.
//!
//! A place without a Haze has no grid, no pass and no memory for one.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use rbx_dom_weak::types::{Ref, Variant};
use renge_core::doc::{self, ClassIndex, Document, Reader};
use renge_core::{haze_class, mech};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// An area as the shader reads it (`HazeArea` in haze.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default, PartialEq)]
pub struct Area {
    /// The part's own axes, and its middle.
    axes: [[f32; 4]; 3],
    middle: [f32; 4],
    /// Half its size; w its shape: 0 box, 1 ball, 2 cylinder, 3 everywhere.
    half: [f32; 4],
    /// rgb its colour, w how much light a stud of it takes.
    color: [f32; 4],
    /// x how strong lamps and the sun show, y studs over which it fades at its edges,
    /// z how uneven it is, w studs a second its clumps drift.
    look: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Air {
    /// From the camera to a point a stud deep: the picture's top left corner,
    /// and what to add for its whole width and height. `corner` w: the time.
    corner: [f32; 4],
    across: [f32; 4],
    down: [f32; 4],
    /// From this camera to where a point was in the last frame.
    before: [[f32; 4]; 4],
    /// xyz where in a cell to look, w the last frame's share.
    at: [f32; 4],
    /// x how many areas there are.
    count: [u32; 4],
    areas: [Area; mech::HAZE_AREAS],
}

/// The Haze objects of a place.
pub struct Areas {
    index: ClassIndex,
    hosts: Vec<Ref>,
}

impl Default for Areas {
    fn default() -> Self {
        Self { index: ClassIndex::new(Reader::Haze), hosts: Vec::new() }
    }
}

impl Areas {
    /// The parts that hold one (the editor shows where they are).
    pub fn hosts(&self) -> &[Ref] {
        &self.hosts
    }

    /// Those that are on; the nearest `mech::HAZE_AREAS`.
    pub fn gather(&mut self, d: &mut Document, cam: Vec3) -> Vec<Area> {
        self.index.update(d, |c| c == haze_class::CLASS);
        self.hosts.clear();
        if self.index.list().is_empty() {
            return Vec::new();
        }
        let d: &Document = d;
        let ws = d.workspace();
        let mut out: Vec<(f32, Area)> = Vec::new();
        for &r in self.index.list() {
            let Some(host) = d.dom.get_by_ref(r).map(|i| i.parent()) else { continue };
            let Some(class) = d.class_of(host) else { continue };
            let part = doc::is_a(&class, "BasePart") && class != "Terrain" && ws.is_some_and(|w| d.in_world(w, host));
            if part {
                self.hosts.push(host);
            }
            if (part || class == "Lighting") && !matches!(d.visual_prop(r, "Enabled"), Some(Variant::Bool(false))) {
                out.extend(area(d, r, part.then_some(host), cam));
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.truncate(mech::HAZE_AREAS);
        out.into_iter().map(|(_, a)| a).collect()
    }
}

/// How far away an area is, and what it is like.
fn area(d: &Document, r: Ref, host: Option<Ref>, cam: Vec3) -> Option<(f32, Area)> {
    let number = |name: &str, or: f32| doc::f32_of(d.visual_prop(r, name)).filter(|v| v.is_finite()).unwrap_or(or);
    let density = number("Density", mech::HAZE_DENSITY).clamp(0.0, 1.0);
    if density <= 0.0 {
        return None;
    }
    let color = match d.visual_prop(r, "Color") {
        Some(Variant::Color3(c)) => Vec3::new(c.r, c.g, c.b),
        _ => Vec3::ONE,
    }
    .clamp(Vec3::ZERO, Vec3::ONE);
    let mut a = Area {
        half: [0.0, 0.0, 0.0, 3.0],
        color: (color * color).extend(density * density * mech::HAZE_DENSEST).to_array(),
        look: [number("LightBeams", 1.0).clamp(0.0, mech::HAZE_BEAMS_MAX), number("Fade", mech::HAZE_FADE).max(0.0), number("Clumps", mech::HAZE_CLUMPS).clamp(0.0, 1.0), number("Drift", mech::HAZE_DRIFT)],
        ..Default::default()
    };
    let Some(host) = host else { return Some((0.0, a)) };
    let xf = doc::xform_of(d, host)?;
    let half = doc::vec3_of(d.prop(host, "Size")).unwrap_or(Vec3::ONE) * 0.5;
    let shape = match d.prop(host, "Shape") {
        Some(Variant::Enum(e)) if d.class_of(host).is_some_and(|c| c == "Part") => match e.to_u32() {
            0 => 1.0,
            2 => 2.0,
            _ => 0.0,
        },
        _ => 0.0,
    };
    a.axes = [xf.rot.x_axis, xf.rot.y_axis, xf.rot.z_axis].map(|v| v.extend(0.0).to_array());
    a.middle = xf.pos.extend(0.0).to_array();
    a.half = half.extend(shape).to_array();
    let away = ((xf.rot.transpose() * (cam - xf.pos)).abs() - half).max(Vec3::ZERO).length();
    (away < mech::HAZE_FAR * 1.5).then_some((away, a))
}

/// What stands in for the haze while there is none.
pub fn none(device: &wgpu::Device) -> wgpu::TextureView {
    texture(device, [1; 3]).create_view(&Default::default())
}

fn texture(device: &wgpu::Device, [width, height, depth]: [u32; 3]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("haze"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: depth },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    })
}

/// The cells for a setting; None for off.
pub fn cells(setting: &str) -> Option<[u32; 3]> {
    match setting {
        "ultra" => Some(mech::HAZE_CELLS[3]),
        "high" => Some(mech::HAZE_CELLS[2]),
        "medium" => Some(mech::HAZE_CELLS[1]),
        "low" => Some(mech::HAZE_CELLS[0]),
        _ => None,
    }
}

pub struct Haze {
    cells: [u32; 3],
    view: wgpu::TextureView,
    air: wgpu::Buffer,
    light: wgpu::ComputePipeline,
    sum: wgpu::ComputePipeline,
    /// By which of the two textures of lit cells this frame writes.
    light_bgs: [wgpu::BindGroup; 2],
    sum_bgs: [wgpu::BindGroup; 2],
    /// The last frame's camera.
    before: Option<(Mat4, Vec3)>,
    frame: u32,
    since: renge_core::time::Instant,
}

impl Haze {
    /// `scene`: the scene's shader, whose lamps and shadows the cells read
    /// through `globals`, its group 0.
    pub fn new(device: &wgpu::Device, cells: [u32; 3], scene: &str, globals: &wgpu::BindGroupLayout) -> Self {
        let module = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some("haze"),
            source: wgpu::ShaderSource::Wgsl(format!("{scene}\nconst HAZE_AREAS: u32 = {}u;\n{}", mech::HAZE_AREAS, include_str!("haze.wgsl")).into()),
        });
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("haze"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                }),
                entry(2, wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D3,
                }),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("haze"),
            bind_group_layouts: &[Some(globals), Some(&own)],
            immediate_size: 0,
        });
        let pipe = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: crate::pipeline_cache::current(),
            })
        };
        let air = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("haze"),
            size: std::mem::size_of::<Air>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lit = [0, 1].map(|_| texture(device, cells).create_view(&Default::default()));
        let view = texture(device, cells).create_view(&Default::default());
        let bind = |from: &wgpu::TextureView, to: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("haze"),
                layout: &own,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: air.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(from) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(to) },
                ],
            })
        };
        let light_bgs = [bind(&lit[1], &lit[0]), bind(&lit[0], &lit[1])];
        let sum_bgs = [bind(&lit[0], &view), bind(&lit[1], &view)];
        Self { cells, view, light: pipe("haze_light"), sum: pipe("haze_sum"), air, light_bgs, sum_bgs, before: None, frame: 0, since: renge_core::sim_clock::now() }
    }

    pub fn fits(&self, cells: [u32; 3]) -> bool {
        self.cells == cells
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Records this frame's haze. `view_proj` is from the camera, without the
    /// upscaler's shift.
    pub fn encode(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup, areas: &[Area], view_proj: Mat4, cam: Vec3) {
        let back = view_proj.inverse();
        let to = |x: f32, y: f32| {
            let p = back.project_point3(Vec3::new(x, y, 1.0));
            p / view_proj.row(3).dot(p.extend(1.0)).max(1e-6)
        };
        let corner = to(-1.0, 1.0);
        // (after a jump to another place the last frame says nothing)
        let before = self.before.replace((view_proj, cam)).filter(|(_, c)| (*c - cam).length() < mech::HAZE_JUMP);
        let step = |k: f32| (self.frame % 1024) as f32 * k % 1.0;
        let mut air: Air = Zeroable::zeroed();
        air.corner = corner.extend(renge_core::sim_clock::since(self.since).as_secs_f32()).to_array();
        air.across = (to(1.0, 1.0) - corner).extend(0.0).to_array();
        air.down = (to(-1.0, -1.0) - corner).extend(0.0).to_array();
        air.before = before.map_or(Mat4::ZERO, |(m, c)| m * Mat4::from_translation(cam - c)).to_cols_array_2d();
        air.at = [step(0.754_877_7), step(0.569_840_3), step(0.618_034), if before.is_some() { mech::HAZE_KEEP } else { 0.0 }];
        air.count = [areas.len() as u32, 0, 0, 0];
        air.areas[..areas.len()].copy_from_slice(areas);
        queue.write_buffer(&self.air, 0, bytemuck::bytes_of(&air));
        let now = (self.frame & 1) as usize;
        let [w, h, d] = self.cells;
        for (pipe, bg, groups) in [
            (&self.light, &self.light_bgs[now], [w.div_ceil(4), h.div_ceil(4), d.div_ceil(4)]),
            (&self.sum, &self.sum_bgs[now], [w.div_ceil(8), h.div_ceil(8), 1]),
        ] {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("haze"),
                timestamp_writes: crate::gpu_timing::pass("gpu: haze").as_ref().map(|t| t.compute()),
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, globals, &[]);
            pass.set_bind_group(1, bg, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        }
        self.frame = self.frame.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;

    #[test]
    fn haze_is_where_its_part_is_and_everywhere_from_lighting() {
        let mut d = Document::empty();
        d.ensure_services();
        let ws = d.workspace().unwrap();
        let part = d.insert(ws, haze_class::area([0.0, 10.0, 0.0], [20.0, 10.0, 30.0]));
        let mut areas = Areas::default();
        let got = areas.gather(&mut d, Vec3::ZERO);
        assert_eq!(areas.hosts(), [part]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].half, [10.0, 5.0, 15.0, 0.0]);
        assert_eq!(got[0].middle, [0.0, 10.0, 0.0, 0.0]);
        // Far away it isn't drawn; the editor still shows where it is.
        assert!(areas.gather(&mut d, Vec3::X * 5000.0).is_empty());
        assert_eq!(areas.hosts(), [part]);
        let lighting = d.find_child(d.dom.root_ref(), "Lighting").unwrap();
        let all = d.insert(lighting, InstanceBuilder::new(haze_class::CLASS));
        let got = areas.gather(&mut d, Vec3::X * 5000.0);
        assert_eq!(got.iter().map(|a| a.half[3]).collect::<Vec<_>>(), [3.0]);
        d.set_prop_live(all, rbx_dom_weak::ustr("Enabled"), Variant::Bool(false));
        assert!(areas.gather(&mut d, Vec3::X * 5000.0).is_empty());
    }
}
