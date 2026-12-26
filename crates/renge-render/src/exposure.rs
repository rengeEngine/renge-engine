//! Exposure that adapts (Lighting.AutoExposure, docs/EXPOSURE.md): the graphics
//! chip makes a tiny picture of how bright the finished scene is, the
//! processor reads it a frame or two later and moves the exposure of the next
//! frames toward what suits it. All that is drawn is drawn at that exposure
//! already, so nothing bright is cut off that would show. Off, there is none
//! of it.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::Vec3;
use renge_core::{mech, sim_clock, time::Instant};

/// Across and down.
const TILES: [u32; 2] = [64, 36];
/// Bytes from one row to the next in a buffer (wgpu wants 256).
const ROW: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
/// Measurements on their way at once.
const SLOTS: usize = 3;
/// Measurements after a cut that are followed at once: the first is of a
/// picture whose bright parts may have been cut off.
const AT_ONCE: u32 = 3;

const FREE: u8 = 0;
const WAITING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

/// What Lighting asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    /// 0 to 1: how much of the way to one brightness everywhere.
    pub strength: f32,
    pub speed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Measure {
    k: f32,
    pad: [f32; 7],
}

struct Slot {
    uniform: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// Which shot it is of (`Eye::shot`).
    shot: u32,
    at: u64,
}

/// The exposure, without the graphics chip.
#[derive(Default)]
pub struct Eye {
    /// The scene's brightness in stops, once known.
    seen: Option<f32>,
    /// Stops the picture is brightened by now.
    stops: f32,
    /// Counts cuts: a measurement from before one says nothing.
    shot: u32,
    /// Measurements since the last.
    since_cut: u32,
    camera: Option<Vec3>,
}

impl Eye {
    /// What the picture is brightened by.
    pub fn gain(&self) -> f32 {
        self.stops.exp2()
    }

    fn look_from(&mut self, camera: Vec3) {
        if self.camera.is_some_and(|c| c.distance(camera) > mech::EXPOSURE_CUT) {
            self.shot = self.shot.wrapping_add(1);
            self.since_cut = 0;
        }
        self.camera = Some(camera);
    }

    fn see(&mut self, stops: f32, shot: u32) {
        if shot == self.shot {
            self.seen = Some(stops);
            self.since_cut += 1;
        }
    }

    fn adapt(&mut self, ask: Ask, dt: f32) {
        let Some(seen) = self.seen else { return };
        let want = wanted(seen, ask.strength);
        if (1..=AT_ONCE).contains(&self.since_cut) {
            self.stops = want;
            return;
        }
        // (a cut whose picture isn't measured yet: as it was)
        if self.since_cut == 0 {
            return;
        }
        let [bright, dark] = mech::EXPOSURE_TIMES;
        let time = if want < self.stops { bright } else { dark };
        self.stops += (want - self.stops) * (1.0 - (-dt * ask.speed / time).exp());
    }

    /// Whether another frame would look different.
    fn moving(&self, ask: Ask) -> bool {
        self.since_cut <= AT_ONCE
            || ask.speed > 0.0 && self.seen.is_some_and(|s| (wanted(s, ask.strength) - self.stops).abs() > 0.01)
    }
}

/// Stops to brighten a scene that is `seen` bright by.
fn wanted(seen: f32, strength: f32) -> f32 {
    let [down, up] = mech::EXPOSURE_RANGE;
    ((mech::EXPOSURE_KEY.log2() - seen) * strength).clamp(down, up)
}

/// How bright a picture of `TILES` is, in stops: the average of what lies
/// between its darkest and brightest parts, the middle counting most.
fn brightness(tiles: &[u8]) -> f32 {
    let mut amounts = [0f32; 256];
    for (i, &v) in tiles.iter().enumerate() {
        let at = |n: usize, of: u32| (n as f32 + 0.5) / of as f32 * 2.0 - 1.0;
        let (x, y) = (at(i % TILES[0] as usize, TILES[0]), at(i / TILES[0] as usize, TILES[1]));
        let out = ((x * x + y * y) * 0.5).min(1.0);
        amounts[v as usize] += 1.0 + (mech::EXPOSURE_EDGE - 1.0) * out;
    }
    let all: f32 = amounts.iter().sum();
    let [from, to] = mech::EXPOSURE_COUNTED.map(|share| share * all);
    let (mut passed, mut sum, mut counted) = (0.0, 0.0, 0.0);
    for (v, amount) in amounts.iter().enumerate() {
        let part = ((passed + amount).min(to) - passed.max(from)).max(0.0);
        passed += amount;
        sum += part * v as f32;
        counted += part;
    }
    let [low, high] = mech::EXPOSURE_SPAN;
    low + (high - low) * sum / counted.max(1e-6) / 255.0
}

pub struct Exposure {
    pipeline: wgpu::RenderPipeline,
    tiles: wgpu::Texture,
    view: wgpu::TextureView,
    slots: [Slot; SLOTS],
    count: u64,
    /// The newest measurement read.
    newest: u64,
    /// What this frame is drawn at, with ExposureCompensation.
    drawn_at: f32,
    ask: Ask,
    last: Option<Instant>,
    pub eye: Eye,
}

impl Exposure {
    pub fn new(device: &wgpu::Device, ask: Ask) -> Self {
        let [low, high] = mech::EXPOSURE_SPAN;
        let source = format!(
            "const LOW: f32 = {low:?};\nconst HIGH: f32 = {high:?};\nconst TILES = vec2<f32>({:?}, {:?});\n{}",
            TILES[0] as f32, TILES[1] as f32, include_str!("exposure.wgsl"),
        );
        let label = Some("exposure");
        let shader = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let format = wgpu::TextureFormat::R8Unorm;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        });
        let tiles = device.create_texture(&wgpu::TextureDescriptor {
            label,
            size: wgpu::Extent3d { width: TILES[0], height: TILES[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = |size: u64, usage| device.create_buffer(&wgpu::BufferDescriptor { label, size, usage, mapped_at_creation: false });
        let slots = std::array::from_fn(|_| Slot {
            uniform: buffer(std::mem::size_of::<Measure>() as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST),
            read: buffer(u64::from(ROW * TILES[1]), wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            state: Arc::new(AtomicU8::new(FREE)),
            shot: 0,
            at: 0,
        });
        let view = tiles.create_view(&Default::default());
        Self { pipeline, tiles, view, slots, count: 0, newest: 0, drawn_at: 1.0, ask, last: None, eye: Eye::default() }
    }

    /// What to draw this frame's light times, beside `compensation`.
    pub fn begin(&mut self, device: &wgpu::Device, ask: Ask, camera: Vec3, compensation: f32) -> f32 {
        self.ask = ask;
        self.eye.look_from(camera);
        self.read(device);
        let now = sim_clock::now();
        // (a long wait, as while the window was hidden, isn't a jump)
        let dt = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(0.25);
        self.last = Some(now);
        self.eye.adapt(ask, dt);
        let gain = self.eye.gain();
        self.drawn_at = gain * compensation;
        gain
    }

    fn read(&mut self, device: &wgpu::Device) {
        if self.slots.iter().all(|s| s.state.load(Ordering::Acquire) == FREE) {
            return;
        }
        if sim_clock::on() {
            // Every run the same: a measurement is there the frame after.
            crate::render_thread::wait();
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        } else {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        self.slots.sort_by_key(|s| s.at);
        for slot in &mut self.slots {
            let state = slot.state.load(Ordering::Acquire);
            if state == READY {
                let tiles: Option<Vec<u8>> = slot.read.slice(..).get_mapped_range().ok().map(|data| {
                    data.chunks(ROW as usize).flat_map(|row| &row[..TILES[0] as usize]).copied().collect()
                });
                slot.read.unmap();
                if let Some(tiles) = tiles.filter(|_| slot.at > self.newest) {
                    self.newest = slot.at;
                    self.eye.see(brightness(&tiles), slot.shot);
                }
            }
            if matches!(state, READY | FAILED) {
                slot.state.store(FREE, Ordering::Release);
            }
        }
    }

    /// Measures the finished scene. What it gives back has to run once
    /// `encoder` is submitted.
    pub fn measure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, scene: &wgpu::TextureView) -> Option<Box<dyn FnOnce() + Send>> {
        let slot = self.slots.iter_mut().find(|s| s.state.load(Ordering::Acquire) == FREE)?;
        self.count += 1;
        (slot.at, slot.shot) = (self.count, self.eye.shot);
        queue.write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&Measure { k: 0.25 * self.drawn_at.max(1e-4), pad: [0.0; 7] }));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("exposure"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: slot.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(scene) },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("exposure"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: crate::gpu_timing::pass("gpu: exposure").as_ref().map(|t| t.render()),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            self.tiles.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.read,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ROW), rows_per_image: None },
            },
            self.tiles.size(),
        );
        slot.state.store(WAITING, Ordering::Release);
        let (state, read) = (slot.state.clone(), slot.read.clone());
        Some(Box::new(move || {
            read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { READY } else { FAILED }, Ordering::Release);
            });
        }))
    }

    /// Whether the picture still changes by itself: the editor draws only
    /// when something does.
    pub fn moving(&self) -> bool {
        self.eye.moving(self.ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASK: Ask = Ask { strength: 0.6, speed: 1.0 };
    const FRAME: f32 = 1.0 / 60.0;

    fn tile(stops: f32) -> u8 {
        let [low, high] = mech::EXPOSURE_SPAN;
        ((stops - low) / (high - low) * 255.0).round() as u8
    }

    fn all() -> usize {
        (TILES[0] * TILES[1]) as usize
    }

    #[test]
    fn a_lamp_or_a_black_corner_changes_little() {
        let mut tiles = vec![tile(-3.0); all()];
        let even = brightness(&tiles);
        assert!((even + 3.0).abs() < 0.05, "{even}");
        tiles[..all() / 50].fill(tile(4.0));
        tiles[all() - all() / 10..].fill(0);
        assert!((brightness(&tiles) - even).abs() < 0.1);
    }

    #[test]
    fn daylight_stays_and_the_dark_stays_darker() {
        assert_eq!(wanted(mech::EXPOSURE_KEY.log2(), 0.6), 0.0);
        let dim = mech::EXPOSURE_KEY.log2() - 2.0;
        assert!(wanted(dim, 0.6) > 0.5);
        assert!(dim + wanted(dim, 0.6) < mech::EXPOSURE_KEY.log2() - 0.5);
        assert_eq!(wanted(-12.0, 1.0), mech::EXPOSURE_RANGE[1]);
        assert_eq!(wanted(-12.0, 0.0), 0.0);
    }

    #[test]
    fn at_once_after_a_cut_and_slowly_else() {
        let mut eye = Eye::default();
        eye.look_from(Vec3::ZERO);
        eye.adapt(ASK, FRAME);
        assert_eq!(eye.gain(), 1.0, "nothing is known yet");
        let (dark, bright) = (-5.0, 1.0);
        eye.see(dark, eye.shot);
        eye.adapt(ASK, FRAME);
        assert_eq!(eye.stops, wanted(dark, ASK.strength));
        for _ in 0..AT_ONCE {
            eye.see(dark, eye.shot);
            eye.adapt(ASK, FRAME);
        }
        assert!(!eye.moving(ASK));
        // Walking into the sun takes a moment, and back again longer.
        let after = |eye: &mut Eye, seen: f32| {
            let mut frames = 0;
            while (eye.stops - wanted(seen, ASK.strength)).abs() > 0.2 {
                eye.look_from(Vec3::X * frames as f32);
                eye.see(seen, eye.shot);
                eye.adapt(ASK, FRAME);
                assert!(eye.moving(ASK));
                frames += 1;
            }
            frames
        };
        let (into, back) = (after(&mut eye, bright), after(&mut eye, dark));
        assert!(into > 20 && back > into * 2, "{into} {back}");
        // A cut: what was measured before it says nothing about the picture now.
        let (shot, before) = (eye.shot, eye.stops);
        eye.look_from(Vec3::X * 1000.0);
        eye.see(bright, shot);
        eye.adapt(ASK, FRAME);
        assert_eq!(eye.stops, before);
        eye.see(bright, eye.shot);
        eye.adapt(ASK, FRAME);
        assert_eq!(eye.stops, wanted(bright, ASK.strength));
    }

    #[test]
    fn the_same_at_any_frame_rate() {
        let run = |fps: u32| {
            let mut eye = Eye { since_cut: AT_ONCE + 1, seen: Some(-5.0), ..Default::default() };
            for _ in 0..fps {
                eye.adapt(ASK, 1.0 / fps as f32);
            }
            eye.stops
        };
        assert!((run(30) - run(240)).abs() < 0.01);
    }
}
