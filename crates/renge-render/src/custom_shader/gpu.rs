//! A game's shaders on the graphics card: which part uses which, compiled
//! apart from the drawing, each with its parameters and pictures. Until one is
//! ready, and when it can't be compiled, its parts draw as they do without it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use rbx_dom_weak::types::Ref;
use renge_core::mech;
use renge_core::shader_class::{Param, ParamKind};
use renge_core::texture::Rgba;

use super::check::{self, Checked, Mistake};
use super::compose::{self, Part};
use super::trial;
use crate::render::{part_vertex_buffers, DEPTH_FORMAT, DISPLAY_FORMAT, LSHADOW_LIN_FORMAT, SCENE_FORMAT};

/// What a part carries of its shader (`PartDraw::shader`): 0 for none, else
/// its place in [`CustomShaders`] + 1 and how it draws.
pub type Tag = u32;
const PLACE: Tag = 0xFF;
const BLENDS: Tag = 1 << 8;
const MOVES: Tag = 1 << 9;
const HOLES: Tag = 1 << 10;
/// Shaders with values of their own at once (`PLACE`).
const MOST: usize = PLACE as usize;

/// See-through by its shader, whatever its Transparency.
pub fn blends(tag: Tag) -> bool {
    tag & BLENDS != 0
}

pub fn moves(tag: Tag) -> bool {
    tag & MOVES != 0
}

/// The tag's place, for a batch's key.
pub fn place(tag: Tag) -> usize {
    (tag & PLACE) as usize
}

/// A shader as it should be drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub source: Arc<str>,
    pub params: Vec<Param>,
    /// The addresses of its pictures.
    pub textures: [Option<String>; 4],
}

impl Look {
    /// Differs from `other` only in values, so nothing is compiled again.
    pub fn same_code(&self, other: &Look) -> bool {
        self.source == other.source && same_layout(&self.params, &other.params)
    }
}

/// Something to tell the person whose shader it is.
#[derive(Debug, Clone)]
pub struct Message {
    pub shader: Ref,
    pub name: String,
    /// In the shader's own code; None when it's about the whole of it.
    pub mistake: Option<Mistake>,
    pub text: String,
}

/// What this frame looks like to every shader.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub time: f32,
    pub size: [u32; 2],
    /// Levels of detail finer textures are read (upscale.rs), 0 or below.
    pub finer: f32,
    pub camera: Vec3,
    pub sun: Vec3,
    /// The camera-relative one the parts are drawn with.
    pub view_proj: Mat4,
}

/// One pipeline of a shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Use {
    Main { samples: u32, two_sided: bool, blend: bool },
    Sun,
    Light { two_sided: bool },
    Motion { two_sided: bool },
    Screen { samples: u32 },
}

impl Use {
    fn part(self) -> (Part, u32) {
        match self {
            Use::Main { samples, .. } => (Part::Surface, samples),
            Use::Sun | Use::Light { .. } | Use::Motion { .. } => (Part::Shadow, 1),
            Use::Screen { samples } => (Part::Screen, samples),
        }
    }
}

enum Made {
    Waiting,
    Ready(wgpu::RenderPipeline),
    Failed(String),
}

/// A shader's code with the names and kinds of its parameters: everything
/// that needs compiling.
struct Program {
    key: u64,
    source: Arc<str>,
    params: Vec<Param>,
    checked: OnceLock<Result<Checked, Mistake>>,
    asked: AtomicBool,
    modules: Mutex<HashMap<(bool, u32), wgpu::ShaderModule>>,
    made: Mutex<HashMap<Use, Made>>,
}

impl Program {
    fn good(&self) -> Option<&Checked> {
        self.checked.get()?.as_ref().ok()
    }

    fn uses(&self) -> std::sync::MutexGuard<'_, HashMap<Use, Made>> {
        self.made.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The renderer's own layouts, and how its shader is written for this device.
pub struct Setup {
    pub globals: wgpu::BindGroupLayout,
    pub textures: wgpu::BindGroupLayout,
    pub shadow_globals: wgpu::BindGroupLayout,
    pub sun: wgpu::BindGroupLayout,
    pub light: wgpu::BindGroupLayout,
    pub motion: wgpu::BindGroupLayout,
    pub reduced: bool,
    pub tight: bool,
    pub storage_lights: bool,
    pub full_materials: bool,
}

/// What compiling needs; shared with the thread that does it.
struct Bench {
    device: wgpu::Device,
    setup: Setup,
    /// By which pictures a shader reads.
    layouts: Mutex<HashMap<u8, wgpu::BindGroupLayout>>,
    screen_layouts: Mutex<HashMap<bool, wgpu::BindGroupLayout>>,
    engines: Mutex<HashMap<(bool, bool, u32), Arc<String>>>,
}

enum Job {
    Check(Arc<Program>),
    Make(Arc<Program>, Use),
}

/// One shader's values and pictures, for every part that has just these.
struct Slot {
    users: HashSet<Ref>,
    name: String,
    look: Look,
    /// Draws now, and what takes its place once it's compiled.
    now: Option<Arc<Program>>,
    next: Option<Arc<Program>>,
    /// The code (its key) that can't be drawn: not tried again for a value.
    refused: Option<u64>,
    buffer: wgpu::Buffer,
    group: Option<(u64, u64, wgpu::BindGroup)>,
    freed: Option<u64>,
}

pub struct CustomShaders {
    bench: Arc<Bench>,
    queue: wgpu::Queue,
    jobs: Option<std::sync::mpsc::Sender<Job>>,
    /// OpenGL (one thread may draw): a job a frame, here. Runs that must be
    /// the same every time (`sync_decode`) do them all at once.
    inline: Option<std::collections::VecDeque<Job>>,
    programs: HashMap<u64, Arc<Program>>,
    slots: Vec<Slot>,
    place_of: HashMap<Ref, usize>,
    /// Told already: a shader that doesn't fit or can't be drawn is told once.
    told: HashSet<(Ref, u64)>,
    messages: Vec<Message>,
    images: HashMap<String, wgpu::TextureView>,
    images_gen: u64,
    blank: wgpu::TextureView,
    sampler: wgpu::Sampler,
    /// Pipelines asked for while drawing.
    wanted: Mutex<Vec<(Arc<Program>, Use)>>,
    /// Programs drawn so far, with their frames until they're past their trial.
    drawn: Mutex<HashMap<u64, u32>>,
    moving: AtomicBool,
    /// Full-screen shaders of the next picture, in order.
    screens: Vec<Ref>,
    scratch: Option<(wgpu::Texture, wgpu::TextureView)>,
    frame: u64,
    samples: u32,
    /// Changes whenever a slot's tag does.
    pub rev: u64,
}

const UNIFORM: usize = 8 + mech::SHADER_PARAMS;

fn hash(source: &str, params: &[Param]) -> u64 {
    use std::hash::{Hash, Hasher};
    // (its default keys never change, so a hash means the same next time)
    #[allow(deprecated)]
    let mut h = std::hash::SipHasher::new();
    source.hash(&mut h);
    for p in params {
        (p.name.as_str(), p.kind).hash(&mut h);
    }
    h.finish()
}

fn same_layout(a: &[Param], b: &[Param]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.kind == b.kind && a.name == b.name)
}

impl CustomShaders {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setup: Setup) -> Self {
        let blank = upload(device, queue, &Rgba { width: 1, height: 1, pixels: vec![255; 4] });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("game shader pictures"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let inline = (renge_core::assets::sync_decode() || crate::gpu_caps::single_context_backend(device)).then(Default::default);
        CustomShaders {
            bench: Arc::new(Bench {
                device: device.clone(),
                setup,
                layouts: Default::default(),
                screen_layouts: Default::default(),
                engines: Default::default(),
            }),
            queue: queue.clone(),
            jobs: None,
            inline,
            programs: HashMap::new(),
            slots: Vec::new(),
            place_of: HashMap::new(),
            told: HashSet::new(),
            messages: Vec::new(),
            images: HashMap::new(),
            images_gen: 0,
            blank,
            sampler,
            wanted: Default::default(),
            drawn: Default::default(),
            moving: AtomicBool::new(false),
            screens: Vec::new(),
            scratch: None,
            frame: 0,
            samples: 1,
            rev: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.place_of.is_empty()
    }

    /// The shader's tag for the parts it draws: 0 when there's no such shader.
    pub fn tag(&self, shader: Ref) -> Tag {
        self.place_of.get(&shader).map_or(0, |&at| self.tag_at(at))
    }

    /// The up-to-date tag of a part that has `tag`.
    pub fn fresh(&self, tag: Tag) -> Tag {
        match place(tag).checked_sub(1) {
            Some(at) if at < self.slots.len() => self.tag_at(at),
            _ => 0,
        }
    }

    fn tag_at(&self, at: usize) -> Tag {
        let slot = &self.slots[at];
        let c = slot.now.as_ref().and_then(|p| p.good()).copied().unwrap_or_default();
        let on = |yes: bool, bit: Tag| if yes { bit } else { 0 };
        (at as Tag + 1) | on(c.blends, BLENDS) | on(c.vertex, MOVES) | on(c.holes(), HOLES)
    }

    /// Takes the shaders that changed: a new look, or None for one that's
    /// gone. Gives back those whose tag is another one now, with parts to redo.
    pub fn set(&mut self, changed: Vec<(Ref, Option<(String, Look)>)>) -> Vec<Ref> {
        if changed.is_empty() {
            return Vec::new();
        }
        let mut moved = Vec::new();
        // Slots all of whose shaders change alike (one shader, or many clones
        // set by one loop) keep their place.
        let mut by_slot: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, (r, _)) in changed.iter().enumerate() {
            if let Some(&at) = self.place_of.get(r) {
                by_slot.entry(at).or_default().push(i);
            }
        }
        let mut done = vec![false; changed.len()];
        for (at, list) in by_slot {
            let first = changed[list[0]].1.as_ref();
            if list.len() == self.slots[at].users.len() && first.is_some() && list.iter().all(|&i| changed[i].1.as_ref().map(|l| &l.1) == first.map(|l| &l.1)) {
                let (name, look) = first.cloned().unwrap_or_else(|| unreachable!());
                self.slots[at].name = name;
                self.relook(at, look);
                list.iter().for_each(|&i| done[i] = true);
            }
        }
        for ((r, new), _) in changed.into_iter().zip(done).filter(|(_, done)| !done) {
            let old = self.place_of.remove(&r);
            let mut before = None;
            if let Some(at) = old {
                let frame = self.frame;
                let slot = &mut self.slots[at];
                slot.users.remove(&r);
                before = slot.now.clone();
                if slot.users.is_empty() {
                    slot.freed = Some(frame);
                    slot.next = None;
                }
            }
            let Some((name, look)) = new else {
                self.told.retain(|(s, _)| *s != r);
                continue;
            };
            let Some(at) = self.find(&look).or_else(|| self.add(&name, &look, before)) else {
                if self.told.insert((r, 0)) {
                    let text = format!("There are more than {MOST} shaders with different values, so this one isn't drawn. Shaders with the same code and attributes count as one.");
                    self.messages.push(Message { shader: r, name, mistake: None, text });
                }
                continue;
            };
            self.slots[at].users.insert(r);
            self.place_of.insert(r, at);
            if old != Some(at) {
                moved.push(r);
            }
        }
        let used: HashSet<&String> = self.slots.iter().filter(|s| s.freed.is_none()).flat_map(|s| s.look.textures.iter().flatten()).collect();
        self.images.retain(|id, _| used.contains(id));
        self.forget_programs();
        moved
    }

    /// Drops the code nothing is drawn with.
    fn forget_programs(&mut self) {
        let used: HashSet<u64> = self.slots.iter().filter(|s| s.freed.is_none()).flat_map(|s| s.now.iter().chain(&s.next)).map(|p| p.key).collect();
        self.programs.retain(|key, _| used.contains(key));
    }

    fn find(&self, look: &Look) -> Option<usize> {
        self.slots.iter().position(|s| s.freed.is_none() && s.look == *look)
    }

    fn add(&mut self, name: &str, look: &Look, before: Option<Arc<Program>>) -> Option<usize> {
        let buffer = self.bench.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("game shader"),
            size: (UNIFORM * 16) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let slot = Slot {
            users: HashSet::new(),
            name: name.to_owned(),
            look: Look { source: "".into(), params: Vec::new(), textures: Default::default() },
            now: before,
            next: None,
            refused: None,
            buffer,
            group: None,
            freed: None,
        };
        // (a place just left can still be named by parts not redone yet)
        let old = self.slots.iter().position(|s| s.freed.is_some_and(|f| self.frame > f + 120));
        let at = match old {
            Some(at) => {
                self.slots[at] = slot;
                at
            }
            None if self.slots.len() < MOST => {
                self.slots.push(slot);
                self.slots.len() - 1
            }
            None => return None,
        };
        self.relook(at, look.clone());
        self.rev += 1;
        Some(at)
    }

    fn relook(&mut self, at: usize, look: Look) {
        let old = &self.slots[at].look;
        let recompile = !old.same_code(&look) || self.slots[at].now.is_none();
        self.slots[at].look = look;
        self.slots[at].group = None;
        if !recompile {
            return;
        }
        let slot = &mut self.slots[at];
        let key = hash(&slot.look.source, &slot.look.params);
        if slot.refused == Some(key) {
            return;
        }
        slot.refused = None;
        if slot.now.as_ref().is_some_and(|p| p.key == key) {
            slot.next = None;
            return;
        }
        let (source, params) = (slot.look.source.clone(), slot.look.params.clone());
        let program = match self.programs.get(&key) {
            Some(p) => p.clone(),
            None => {
                if self.programs.len() >= mech::SHADER_MAX {
                    self.forget_programs();
                }
                let checked = OnceLock::new();
                if self.programs.len() >= mech::SHADER_MAX {
                    let message = format!("Only {} shaders with different code are drawn at once, so this one isn't.", mech::SHADER_MAX);
                    let _ = checked.set(Err(Mistake { line: 0, column: 0, from: 0, to: 0, message }));
                }
                let p = Arc::new(Program {
                    key,
                    source,
                    params,
                    checked,
                    asked: AtomicBool::new(false),
                    modules: Default::default(),
                    made: Default::default(),
                });
                self.programs.insert(key, p.clone());
                p
            }
        };
        self.slots[at].next = Some(program);
    }

    /// Somebody turned the shader off and on again.
    pub fn retry(&mut self, look: &Look) {
        trial::forgive(hash(&look.source, &look.params));
    }

    /// The pictures shaders name that aren't here yet.
    pub fn images_wanted(&self) -> impl Iterator<Item = &str> {
        self.slots.iter().filter(|s| s.freed.is_none()).flat_map(|s| s.look.textures.iter().flatten()).filter(|id| !self.images.contains_key(*id)).map(String::as_str)
    }

    pub fn add_image(&mut self, id: &str, image: &Rgba) {
        let view = upload(&self.bench.device, &self.queue, image);
        self.images.insert(id.to_owned(), view);
        self.images_gen += 1;
    }

    /// The shaders over the whole picture, in the order they run.
    pub fn set_screens(&mut self, list: &[Ref]) {
        if self.screens == list {
            return;
        }
        self.screens = list.to_vec();
        // (what was in the wrong place may not be any more)
        for at in 0..self.slots.len() {
            if self.slots[at].freed.is_none() && self.slots[at].refused.take().is_some() {
                let look = self.slots[at].look.clone();
                self.relook(at, look);
            }
        }
    }

    pub fn take_messages(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.messages)
    }

    /// Whether the picture changes without anything else changing: a shader
    /// in it moves, or one is still being compiled.
    pub fn live(&self) -> bool {
        self.moving.load(Relaxed) || self.compiling()
    }

    /// Something isn't drawn as it will be yet.
    pub fn compiling(&self) -> bool {
        let waits = |p: &Arc<Program>| p.uses().values().any(|m| matches!(m, Made::Waiting));
        !self.place_of.is_empty()
            && (self.slots.iter().any(|s| s.freed.is_none() && (s.next.is_some() || s.now.as_ref().is_some_and(waits)))
                || !self.wanted.lock().unwrap_or_else(|e| e.into_inner()).is_empty())
    }

    /// Before a picture is drawn: brings in what was compiled, and hands
    /// every shader this frame's values.
    pub fn begin(&mut self, view: &View, samples: u32) {
        if self.place_of.is_empty() {
            self.moving.store(false, Relaxed);
            return;
        }
        self.frame += 1;
        self.samples = samples;
        self.moving.store(false, Relaxed);
        self.count_trials();
        let wanted = std::mem::take(&mut *self.wanted.lock().unwrap_or_else(|e| e.into_inner()));
        for (p, u) in wanted {
            self.ask(&p, u);
        }
        while let Some(job) = self.inline.as_mut().and_then(|q| q.pop_front()) {
            self.bench.run(job);
            if !renge_core::assets::sync_decode() {
                break;
            }
        }
        for at in 0..self.slots.len() {
            if self.slots[at].freed.is_none() {
                self.advance(at);
                self.write(at, view);
            }
        }
    }

    /// Checks on a slot's new code: takes it once all it needs is compiled.
    fn advance(&mut self, at: usize) {
        let Some(next) = self.slots[at].next.clone() else { return };
        let on_screen = self.slots[at].users.iter().any(|u| self.screens.contains(u));
        let checked = match next.checked.get() {
            None => {
                if !next.asked.swap(true, Relaxed) {
                    self.job(Job::Check(next));
                }
                return;
            }
            // (line 0: not about the code)
            Some(Err(m)) if m.line == 0 => return self.refuse(at, &next, None, m.message.clone()),
            Some(Err(m)) => return self.refuse(at, &next, Some(m.clone()), String::new()),
            Some(Ok(c)) => *c,
        };
        if trial::blocked(next.key) {
            let text = "This shader isn't drawn: the program or the graphics driver stopped when it was. Change its code, or turn Enabled off and on, to try it again.";
            return self.refuse(at, &next, None, text.into());
        }
        let wrong_place = match on_screen {
            true if !checked.screen => "This shader has no screen function, so it does nothing here. Put it in a part, or write fn screen(in: ScreenInput) -> vec4f.",
            false if !(checked.surface || checked.vertex) => "This shader only has a screen function, so it does nothing on a part. Put it in Lighting.",
            _ => "",
        };
        if !wrong_place.is_empty() {
            return self.refuse(at, &next, None, wrong_place.into());
        }
        let room = self.bench.room();
        if !on_screen && checked.textures.count_ones() > room {
            let text = format!("This graphics card has room for {room} pictures in a part's shader, and this one reads {}.", checked.textures.count_ones());
            return self.refuse(at, &next, None, text);
        }
        // What the old code is drawn with, and at least the plain one.
        let mut needs: HashSet<Use> = HashSet::new();
        if on_screen {
            needs.insert(Use::Screen { samples: self.samples });
        } else {
            needs.insert(Use::Main { samples: self.samples, two_sided: false, blend: checked.blends });
            if let Some(now) = &self.slots[at].now {
                for (u, made) in now.uses().iter() {
                    match *u {
                        Use::Main { samples, two_sided, .. } if samples == self.samples && matches!(made, Made::Ready(_)) => {
                            needs.insert(Use::Main { samples, two_sided, blend: checked.blends });
                        }
                        _ => {}
                    }
                }
            }
            if checked.vertex || checked.holes() {
                needs.insert(Use::Sun);
            }
        }
        let mut waiting = false;
        for u in needs {
            let made = next.uses().get(&u).map(|m| match m {
                Made::Waiting => None,
                Made::Ready(_) => Some(Ok(())),
                Made::Failed(why) => Some(Err(why.clone())),
            });
            match made {
                None => {
                    self.ask(&next, u);
                    waiting = true;
                }
                Some(None) => waiting = true,
                Some(Some(Ok(()))) => {}
                Some(Some(Err(why))) => {
                    return self.refuse(at, &next, None, format!("The graphics driver can't use this shader: {why}"));
                }
            }
        }
        if !waiting {
            let slot = &mut self.slots[at];
            slot.now = slot.next.take();
            slot.group = None;
            self.rev += 1;
        }
    }

    /// Leaves a slot's new code out, telling why once.
    fn refuse(&mut self, at: usize, program: &Program, mistake: Option<Mistake>, text: String) {
        let slot = &mut self.slots[at];
        slot.next = None;
        slot.refused = Some(program.key);
        let Some(&shader) = slot.users.iter().min_by_key(|r| r.to_string()) else { return };
        if self.told.insert((shader, program.key)) {
            let text = mistake.as_ref().map_or(text, |m| m.to_string());
            self.messages.push(Message { shader, name: slot.name.clone(), mistake, text });
        }
        // (told again when it's changed back to this)
        self.told.retain(|(s, k)| *s != shader || *k == program.key);
    }

    fn ask(&mut self, program: &Arc<Program>, u: Use) {
        let mut made = program.uses();
        if made.contains_key(&u) {
            return;
        }
        made.insert(u, Made::Waiting);
        drop(made);
        self.job(Job::Make(program.clone(), u));
    }

    fn job(&mut self, job: Job) {
        if let Some(q) = &mut self.inline {
            q.push_back(job);
            return;
        }
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Job>();
            let rx = Arc::new(Mutex::new(rx));
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            for _ in 0..(cores / 2).clamp(1, mech::SHADER_THREADS) {
                let (bench, rx) = (self.bench.clone(), rx.clone());
                let thread = std::thread::Builder::new().name("renge-shaders".into()).stack_size(2 * crate::SHADER_STACK_SIZE);
                // (without a thread its jobs are never done: parts keep their plain look)
                let _ = thread.spawn(move || {
                    loop {
                        let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(job) = job else { return };
                        // (GPU objects drop before the hold: render_thread::quiesce)
                        let Some(_gpu) = crate::render_thread::gpu_work() else { return };
                        bench.run(job);
                    }
                });
            }
            tx
        });
        let _ = jobs.send(job);
    }

    /// This frame's values for a slot, in its program's order.
    fn write(&mut self, at: usize, view: &View) {
        let Slot { look, now: Some(now), buffer, .. } = &self.slots[at] else { return };
        let mut data = [[0f32; 4]; UNIFORM];
        data[0] = [view.time, view.size[0] as f32, view.size[1] as f32, view.finer];
        data[1] = view.camera.extend(0.0).to_array();
        data[2] = view.sun.normalize_or(Vec3::Y).extend(0.0).to_array();
        let back = view.view_proj.as_dmat4().inverse().as_mat4();
        data[4..8].copy_from_slice(&if back.is_finite() { back } else { Mat4::IDENTITY }.to_cols_array_2d());
        for (k, p) in check::usable(&now.params).enumerate() {
            // (while its new code is compiled the old one keeps what it still has)
            if let Some(v) = look.params.iter().find(|q| q.name == p.name && fits(q.kind, p.kind)) {
                data[8 + k] = v.value;
            }
        }
        self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&data));
        self.group(at);
    }

    /// A slot's bind group, made again when its program or pictures changed.
    fn group(&mut self, at: usize) {
        let Slot { now: Some(now), group, look, buffer, .. } = &self.slots[at] else { return };
        if group.as_ref().is_some_and(|(key, gen, _)| (*key, *gen) == (now.key, self.images_gen)) {
            return;
        }
        let mask = now.good().map_or(0, |c| c.textures);
        let layout = self.bench.layout(mask);
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ];
        for k in (0..4).filter(|k| mask & (1 << k) != 0) {
            let view = look.textures[k].as_ref().and_then(|id| self.images.get(id)).unwrap_or(&self.blank);
            entries.push(wgpu::BindGroupEntry { binding: 2 + k as u32, resource: wgpu::BindingResource::TextureView(view) });
        }
        let made = self.bench.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("game shader"), layout: &layout, entries: &entries });
        let key = now.key;
        self.slots[at].group = Some((key, self.images_gen, made));
    }

    /// The pipeline and bind group of the shader at `place`, once compiled.
    fn pipe(&self, place: usize, u: impl FnOnce(&Checked) -> Option<Use>) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        let slot = self.slots.get(place.checked_sub(1)?)?;
        let (now, (_, _, group)) = (slot.now.as_ref()?, slot.group.as_ref()?);
        let checked = now.good()?;
        let u = u(checked)?;
        let pipe = match now.uses().get(&u) {
            Some(Made::Ready(p)) => Some(p.clone()),
            Some(_) => None,
            None => {
                self.wanted.lock().unwrap_or_else(|e| e.into_inner()).push((now.clone(), u));
                self.moving.store(true, Relaxed);
                None
            }
        }?;
        if checked.uses_time {
            self.moving.store(true, Relaxed);
        }
        self.drawn.lock().unwrap_or_else(|e| e.into_inner()).entry(now.key).or_insert(0);
        Some((pipe, group.clone()))
    }

    fn has(&self, place: usize, bits: Tag) -> bool {
        place.checked_sub(1).filter(|at| *at < self.slots.len()).is_some_and(|at| self.tag_at(at) & bits != 0)
    }

    /// Whether the shader at `place` changes its parts' shape.
    pub fn reshapes(&self, place: usize) -> bool {
        self.has(place, MOVES | HOLES)
    }

    /// Whether the shader at `place` moves points.
    pub fn moves(&self, place: usize) -> bool {
        self.has(place, MOVES)
    }

    pub fn any_moves(&self) -> bool {
        (1..=self.slots.len()).any(|place| self.moves(place))
    }

    /// For the lit picture. `blend`: among the see-through parts.
    pub fn main(&self, place: usize, two_sided: bool, blend: bool) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        self.pipe(place, |_| Some(Use::Main { samples: self.samples, two_sided, blend }))
    }

    /// For the sun's shadow; None when it's the plain part's.
    pub fn sun(&self, place: usize) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        self.pipe(place, |c| (c.vertex || c.holes()).then_some(Use::Sun))
    }

    /// For a lamp's shadow; None when it's the plain part's.
    pub fn light(&self, place: usize, two_sided: bool) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        self.pipe(place, |c| (c.vertex || c.holes()).then_some(Use::Light { two_sided }))
    }

    /// For the movement of a part whose shape it makes; None when it's the plain part's.
    pub fn motion(&self, place: usize, two_sided: bool) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        self.pipe(place, |c| (c.vertex || c.holes()).then_some(Use::Motion { two_sided }))
    }

    /// Lets the shaders that drew long enough off their trial.
    fn count_trials(&mut self) {
        for (key, n) in self.drawn.lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
            *n = n.saturating_add(1);
            if *n == mech::SHADER_TRIAL_FRAMES {
                trial::passed(*key);
            }
        }
    }

    /// Runs the full-screen shaders over the finished picture.
    pub fn draw_screens(&mut self, encoder: &mut wgpu::CommandEncoder, display: &wgpu::Texture, display_view: &wgpu::TextureView, depth: &wgpu::TextureView, samples: u32) {
        let ready: Vec<_> = self
            .screens
            .iter()
            .filter_map(|r| self.pipe(*self.place_of.get(r)? + 1, |c| c.screen.then_some(Use::Screen { samples })))
            .collect();
        if ready.is_empty() {
            return;
        }
        let device = &self.bench.device;
        let (w, h) = (display.width(), display.height());
        if self.scratch.as_ref().is_none_or(|(t, _)| (t.width(), t.height()) != (w, h)) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("game screen shader"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DISPLAY_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.scratch = Some((texture, view));
        }
        let Some((scratch, scratch_view)) = &self.scratch else { return };
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("game screen shader"),
            layout: &self.bench.screen_layout(samples > 1),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(scratch_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth) },
            ],
        });
        for (pipe, group) in &ready {
            encoder.copy_texture_to_texture(display.as_image_copy(), scratch.as_image_copy(), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("game screen shader"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: display_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: crate::gpu_timing::pass("gpu: game shaders").as_ref().map(|t| t.render()),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[]);
            pass.set_bind_group(1, &scene, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Whether a value of kind `a` can stand in for one of kind `b`.
fn fits(a: ParamKind, b: ParamKind) -> bool {
    a.wgsl() == b.wgsl()
}

/// A picture as its own bytes (no color conversion), with its smaller sizes.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &Rgba) -> wgpu::TextureView {
    use wgpu::util::DeviceExt as _;
    let most = device.limits().max_texture_dimension_2d.min(mech::SHADER_TEXTURE_MAX);
    let (mut w, mut h) = (image.width.max(1), image.height.max(1));
    let mut pixels = image.pixels.clone();
    pixels.resize(w as usize * h as usize * 4, 0);
    let mut chain = renge_core::texture::data_mip_chain(w, h, &pixels);
    while w > most || h > most {
        chain.drain(..w as usize * h as usize * 4);
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("game shader picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: w.max(h).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &chain,
    );
    texture.create_view(&Default::default())
}

impl Bench {
    /// How many pictures of its own a part's shader can read here.
    fn room(&self) -> u32 {
        let s = &self.setup;
        // (what shaders/scene reads for a part, by binding set: render/ `with_caps_inner`)
        let taken = if s.tight { 11 } else if s.reduced { 13 } else { 20 };
        self.device.limits().max_sampled_textures_per_shader_stage.saturating_sub(taken).min(4)
    }

    fn layout(&self, mask: u8) -> wgpu::BindGroupLayout {
        let mut all = self.layouts.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(mask)
            .or_insert_with(|| {
                let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
                let mut entries = vec![
                    entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                    entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                ];
                for k in (0..4).filter(|k| mask & (1 << k) != 0) {
                    entries.push(entry(
                        2 + k,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ));
                }
                self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("game shader"), entries: &entries })
            })
            .clone()
    }

    fn screen_layout(&self, multisampled: bool) -> wgpu::BindGroupLayout {
        let mut all = self.screen_layouts.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(multisampled)
            .or_insert_with(|| {
                let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
                let texture = |sample_type, multisampled| wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled };
                self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("game screen shader"),
                    entries: &[
                        entry(0, texture(wgpu::TextureSampleType::Float { filterable: true }, false)),
                        entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                        entry(2, texture(crate::gpu_caps::depth_sample_type(&self.device), multisampled)),
                    ],
                })
            })
            .clone()
    }

    /// The engine's own code a part of a shader goes with.
    fn engine(&self, part: Part, samples: u32) -> Arc<String> {
        let mut all = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        all.entry((part == Part::Screen, part == Part::Surface, samples))
            .or_insert_with(|| {
                let s = &self.setup;
                let src = match part {
                    Part::Screen => compose::screen_engine(samples),
                    _ => crate::render::part_shader_source(s.reduced, s.tight, s.storage_lights, s.full_materials, samples, part == Part::Surface),
                };
                Arc::new(crate::gpu_caps::shader_for(&self.device, &src))
            })
            .clone()
    }

    fn run(&self, job: Job) {
        match job {
            Job::Check(p) => {
                let checked = check::check(&p.source, &p.params);
                let _ = p.checked.set(checked);
            }
            Job::Make(p, u) => {
                let started = renge_core::time::Instant::now();
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::with_shader_stack(|| self.make(&p, u))));
                let made = match made {
                    Ok(Ok(pipe)) => Made::Ready(pipe),
                    Ok(Err(why)) => Made::Failed(why),
                    Err(_) => Made::Failed("it stopped while compiling it".into()),
                };
                p.uses().insert(u, made);
                log::debug!(target: "renge::gpu", "a game's shader: {u:?} compiled in {} ms", started.elapsed().as_millis());
            }
        }
    }

    fn make(&self, p: &Program, u: Use) -> Result<wgpu::RenderPipeline, String> {
        let Some(checked) = p.good() else { return Err("it isn't valid".into()) };
        trial::begin(p.key);
        // (the driver may refuse what the checks let through: that must stay
        // this shader's trouble, not the program's)
        let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| self.device.push_error_scope(f));
        let pipe = self.pipeline(p, checked, u);
        let mut wrong = None;
        for scope in scopes.into_iter().rev() {
            wrong = wrong.or(crate::gpu_caps::pop_error_scope(scope));
        }
        match wrong {
            None => Ok(pipe),
            Some(e) => {
                log::warn!(target: "renge::gpu", "a game's shader was refused: {e:?}");
                let e = e.to_string();
                // (the innermost cause is what's wrong; the outer ones name wgpu's calls)
                let last = e.lines().map(str::trim).filter(|l| !l.is_empty()).next_back().unwrap_or("no reason given");
                Err(last.chars().take(300).collect())
            }
        }
    }

    fn pipeline(&self, p: &Program, checked: &Checked, u: Use) -> wgpu::RenderPipeline {
        let device = &self.device;
        let s = &self.setup;
        let (part, samples) = u.part();
        let module = {
            let mut modules = p.modules.lock().unwrap_or_else(|e| e.into_inner());
            modules
                .entry((part == Part::Shadow, samples))
                .or_insert_with(|| {
                    let src = compose::compose(part, &self.engine(part, samples), &p.source, &p.params, checked);
                    device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("game shader"), source: wgpu::ShaderSource::Wgsl(src.into()) })
                })
                .clone()
        };
        let own = self.layout(checked.textures);
        let scene = self.screen_layout(samples > 1);
        let groups: [Option<&wgpu::BindGroupLayout>; 4] = match u {
            Use::Main { .. } => [Some(&s.globals), Some(&s.textures), None, Some(&own)],
            Use::Sun => [Some(&s.shadow_globals), Some(&s.sun), None, Some(&own)],
            Use::Light { .. } => [Some(&s.shadow_globals), Some(&s.light), None, Some(&own)],
            Use::Motion { .. } => [Some(&s.globals), Some(&s.textures), Some(&s.motion), Some(&own)],
            Use::Screen { .. } => [Some(&own), Some(&scene), None, None],
        };
        let groups = if part == Part::Screen { &groups[..2] } else { &groups[..] };
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("game shader"), bind_group_layouts: groups, immediate_size: 0 });
        // (as shaders/scene's own shadow pipelines: render/)
        let clamp = u == Use::Sun && device.features().contains(wgpu::Features::DEPTH_CLIP_CONTROL);
        let constants: &[(&str, f64)] = if clamp { &[("SHADOW_DEPTH_CLAMP", 1.0)] } else { &[] };
        let (vs, fs, buffers) = match u {
            Use::Main { .. } => ("vs_part", "fs_part_enc", part_vertex_buffers().to_vec()),
            Use::Sun => ("rg_vs_sun_shadow", "rg_fs_sun_shadow", part_vertex_buffers().to_vec()),
            Use::Light { .. } => ("rg_vs_light_shadow", "rg_fs_light_shadow", part_vertex_buffers().to_vec()),
            Use::Motion { .. } => ("rg_vs_motion", "rg_fs_motion", crate::motion::vertex_buffers().to_vec()),
            Use::Screen { .. } => ("rg_vs_screen", "rg_fs_screen", Vec::new()),
        };
        let target = match u {
            Use::Main { blend, .. } => Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Use::Sun => None,
            Use::Light { .. } => Some(wgpu::ColorTargetState {
                format: LSHADOW_LIN_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Min },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::RED,
            }),
            Use::Motion { .. } => Some(crate::motion::color_target()),
            Use::Screen { .. } => Some(wgpu::ColorTargetState { format: DISPLAY_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL }),
        };
        let depth = |write: bool, compare| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: Default::default(),
        };
        let targets = [target];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("game shader"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: match u {
                    Use::Main { two_sided: false, .. } | Use::Light { two_sided: false } | Use::Motion { two_sided: false } => Some(wgpu::Face::Back),
                    _ => None,
                },
                unclipped_depth: clamp,
                ..Default::default()
            },
            depth_stencil: match u {
                Use::Main { blend, .. } => Some(depth(!blend, wgpu::CompareFunction::GreaterEqual)),
                Use::Sun | Use::Light { .. } => Some(depth(true, wgpu::CompareFunction::LessEqual)),
                Use::Motion { .. } => Some(crate::motion::depth_state()),
                Use::Screen { .. } => None,
            },
            multisample: wgpu::MultisampleState { count: if part == Part::Surface { samples } else { 1 }, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: if targets[0].is_some() { &targets } else { &[] },
            }),
            multiview_mask: None,
            cache: crate::pipeline_cache::current(),
        })
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
