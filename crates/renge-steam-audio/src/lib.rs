//! Valve's [Steam Audio](https://valvesoftware.github.io/steam-audio/) 4.8.1,
//! as renge uses it: where a sound comes from (HRTF), what the walls between
//! let through, and how the room around the listener answers.
//!
//! The library is loaded when the first sound needs it ([`get`]), from beside
//! the program (build.rs puts it there). `None` where Valve has no library
//! (ARM Linux), where it is missing, and with RENGE_NO_STEAM_AUDIO=1: the
//! callers then pan sounds left and right themselves.
//!
//! Sound goes through in blocks of [`FRAME`] at [`RATE`]. Directions are in
//! the listener's space, places in metres; both are right-handed with +X to
//! the right, +Y up and -Z ahead, as the engine's are.
mod ffi;

use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};

pub use ffi::Material;
use ffi::Handle;

pub const RATE: u32 = 48_000;
/// 5.3 ms.
pub const FRAME: usize = 256;
pub type Block = [f32; FRAME];

/// First order ambisonics: how finely the room's answer is told apart by
/// direction.
const ORDER: i32 = 1;
const ROOM_CHANNELS: usize = 4;

#[cfg(windows)]
const FILE: &str = "phonon.dll";
#[cfg(target_os = "macos")]
const FILE: &str = "libphonon.dylib";
#[cfg(not(any(windows, target_os = "macos")))]
const FILE: &str = "libphonon.so";

/// Steam Audio, loaded. It stays until the program ends.
pub struct Phonon {
    f: ffi::Functions,
    context: Handle,
    hrtf: Handle,
}

// SAFETY: the context and the HRTF are not changed once made, and Steam Audio
// lets any thread use them.
unsafe impl Send for Phonon {}
unsafe impl Sync for Phonon {}

static LOADED: OnceLock<Result<Phonon, String>> = OnceLock::new();

/// It, if it is loaded already: for the thread that plays, which can't wait.
pub fn ready() -> Option<&'static Phonon> {
    LOADED.get()?.as_ref().ok()
}

/// Loads it the first time (some 10s of ms); others wait for that.
pub fn get() -> Option<&'static Phonon> {
    LOADED
        .get_or_init(|| {
            let loaded = load();
            if let Err(e) = &loaded {
                eprintln!("Renge Engine: Steam Audio is off, sounds are only panned: {e}");
            }
            loaded
        })
        .as_ref()
        .ok()
}

fn load() -> Result<Phonon, String> {
    if std::env::var_os("RENGE_NO_STEAM_AUDIO").is_some_and(|v| !v.is_empty() && v != "0") {
        return Err("RENGE_NO_STEAM_AUDIO is set".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // (tests and examples are built one folder further down)
    let file = exe.ancestors().skip(1).take(2).map(|d| d.join(FILE)).find(|p| p.is_file());
    let file = file.ok_or_else(|| format!("{FILE} is not beside the program"))?;
    // SAFETY: the file is Valve's (build.rs checked it), and stays loaded.
    unsafe {
        let library = libloading::Library::new(&file).map_err(|e| e.to_string())?;
        let f = ffi::Functions::load(&library).map_err(|e| e.to_string())?;
        std::mem::forget(library);
        let mut context = null_mut();
        let mut settings = ffi::ContextSettings {
            version: ffi::VERSION,
            log: Some(log),
            allocate: null_mut(),
            free: null_mut(),
            // As much as the processor has: up to AVX2 (AVX-512 slows some
            // processors down). On ARM any level is NEON.
            simd: 3,
            flags: 0,
        };
        made((f.iplContextCreate)(&mut settings, &mut context), "context")?;
        let mut hrtf = null_mut();
        let mut settings = ffi::HrtfSettings {
            kind: 0,
            sofa_file: std::ptr::null(),
            sofa_data: std::ptr::null(),
            sofa_size: 0,
            volume: 1.0,
            // As loud from every direction as can be (RMS).
            norm: 1,
        };
        made((f.iplHRTFCreate)(context, &mut audio(), &mut settings, &mut hrtf), "HRTF")?;
        Ok(Phonon { f, context, hrtf })
    }
}

/// Warnings and errors of the library.
unsafe extern "C" fn log(level: i32, message: *const c_char) {
    if (1..=2).contains(&level) && !message.is_null() {
        eprintln!("Steam Audio: {}", CStr::from_ptr(message).to_string_lossy().trim_end());
    }
}

fn made(status: i32, what: &str) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(format!("Steam Audio can't make its {what} (error {status})")) }
}

fn audio() -> ffi::AudioSettings {
    ffi::AudioSettings { rate: RATE as i32, frame: FRAME as i32 }
}

/// Lends blocks to the library, one for each channel.
fn buffer<const N: usize>(channels: &mut [*mut f32; N]) -> ffi::AudioBuffer {
    ffi::AudioBuffer { channels: N as i32, samples: FRAME as i32, data: channels.as_mut_ptr() }
}

fn pointers<const N: usize>(blocks: &mut [Block; N]) -> [*mut f32; N] {
    blocks.each_mut().map(|b| b.as_mut_ptr())
}

/// The library only reads what it is given as input.
fn input(block: &Block) -> [*mut f32; 1] {
    [block.as_ptr().cast_mut()]
}

/// Where someone listens: a place, and which way they look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ear {
    pub at: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub ahead: [f32; 3],
}

impl Default for Ear {
    fn default() -> Self {
        Self { at: [0.0; 3], right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], ahead: [0.0, 0.0, -1.0] }
    }
}

impl Ear {
    fn space(&self) -> ffi::Space {
        ffi::Space { right: self.right.into(), up: self.up.into(), ahead: self.ahead.into(), origin: self.at.into() }
    }
}

/// Something of the library's that one thread at a time uses.
macro_rules! owned {
    ($name:ident, $release:ident) => {
        // SAFETY: used through &mut only, by whichever thread has it.
        unsafe impl Send for $name {}

        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: made by the matching create, released once.
                unsafe { (self.p.f.$release)(&mut self.effect) }
            }
        }
    };
}

/// One sound put in a direction, for two ears.
pub struct Binaural {
    p: &'static Phonon,
    effect: Handle,
}
owned!(Binaural, iplBinauralEffectRelease);

impl Binaural {
    pub fn new(p: &'static Phonon) -> Option<Self> {
        let mut effect = null_mut();
        let mut settings = ffi::BinauralSettings { hrtf: p.hrtf };
        // SAFETY: every pointer is to something alive for the call.
        let status = unsafe { (p.f.iplBinauralEffectCreate)(p.context, &mut audio(), &mut settings, &mut effect) };
        (status == 0).then_some(Self { p, effect })
    }

    /// `direction` is in the listener's space, one long; `blend` 0 is
    /// everywhere at once, 1 is right there.
    pub fn apply(&mut self, direction: [f32; 3], blend: f32, sound: &Block, out: &mut [Block; 2]) {
        let mut params = ffi::BinauralParams {
            direction: direction.into(),
            interpolation: ffi::INTERPOLATION_BILINEAR,
            blend,
            hrtf: self.p.hrtf,
            peak_delays: null_mut(),
        };
        let (mut from, mut to) = (input(sound), pointers(out));
        // SAFETY: as in `new`; the buffers are FRAME long.
        unsafe { (self.p.f.iplBinauralEffectApply)(self.effect, &mut params, &mut buffer(&mut from), &mut buffer(&mut to)) };
    }

    /// The next block of what still rings after the sound; false: none is left.
    pub fn tail(&mut self, out: &mut [Block; 2]) -> bool {
        let mut to = pointers(out);
        // SAFETY: as in `apply`.
        unsafe {
            if (self.p.f.iplBinauralEffectGetTailSize)(self.effect) <= 0 {
                return false;
            }
            (self.p.f.iplBinauralEffectGetTail)(self.effect, &mut buffer(&mut to));
        }
        true
    }
}

/// What reaches the listener from a source, past what is between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// How much of the source can be seen, 0 to 1.
    pub open: f32,
    /// How much of the rest comes through the walls: low, middle, high.
    pub through: [f32; 3],
}

impl Way {
    pub const CLEAR: Self = Self { open: 1.0, through: [1.0; 3] };
}

/// One sound heard past walls.
pub struct Walls {
    p: &'static Phonon,
    effect: Handle,
}
owned!(Walls, iplDirectEffectRelease);

impl Walls {
    pub fn new(p: &'static Phonon) -> Option<Self> {
        let mut effect = null_mut();
        // SAFETY: as in Binaural::new.
        let status = unsafe {
            (p.f.iplDirectEffectCreate)(p.context, &mut audio(), &mut ffi::DirectSettings { channels: 1 }, &mut effect)
        };
        (status == 0).then_some(Self { p, effect })
    }

    pub fn apply(&mut self, way: Way, sound: &Block, out: &mut Block) {
        let mut params = ffi::DirectParams {
            // (occlusion and transmission have the same bits here as there)
            flags: ffi::DIRECT_OCCLUSION | ffi::DIRECT_TRANSMISSION,
            transmission_type: ffi::TRANSMISSION_BY_FREQUENCY,
            occlusion: way.open,
            transmission: way.through,
            ..Default::default()
        };
        let (mut from, mut to) = (input(sound), [out.as_mut_ptr()]);
        // SAFETY: as in Binaural::apply.
        unsafe { (self.p.f.iplDirectEffectApply)(self.effect, &mut params, &mut buffer(&mut from), &mut buffer(&mut to)) };
    }
}

/// A reverb given by how long it rings.
pub struct Reverb {
    p: &'static Phonon,
    effect: Handle,
}
owned!(Reverb, iplReflectionEffectRelease);

impl Reverb {
    /// The longest one, in seconds.
    pub const LONGEST: f32 = 20.0;

    pub fn new(p: &'static Phonon) -> Option<Self> {
        let mut settings = ffi::ReflectionSettings {
            kind: ffi::REFLECTION_PARAMETRIC,
            ir_size: (Self::LONGEST * RATE as f32) as i32,
            channels: 1,
        };
        let mut effect = null_mut();
        // SAFETY: as in Binaural::new.
        let status = unsafe { (p.f.iplReflectionEffectCreate)(p.context, &mut audio(), &mut settings, &mut effect) };
        (status == 0).then_some(Self { p, effect })
    }

    /// `times`: seconds until it is 60 dB quieter, for the low, middle and
    /// high part.
    pub fn apply(&mut self, times: [f32; 3], sound: &Block, out: &mut Block) {
        let mut params = ffi::ReflectionParams {
            kind: ffi::REFLECTION_PARAMETRIC,
            ir: null_mut(),
            times: times.map(|t| t.clamp(0.1, Self::LONGEST)),
            eq: [1.0; 3],
            delay: 0,
            channels: 1,
            ir_size: (Self::LONGEST * RATE as f32) as i32,
            tan: null_mut(),
            tan_slot: 0,
        };
        let (mut from, mut to) = (input(sound), [out.as_mut_ptr()]);
        // SAFETY: as in Binaural::apply.
        unsafe {
            (self.p.f.iplReflectionEffectApply)(self.effect, &mut params, &mut buffer(&mut from), &mut buffer(&mut to), null_mut())
        };
    }
}

/// The surfaces sound meets. Not changed once made: a new one takes its place.
pub struct Scene {
    p: &'static Phonon,
    scene: Handle,
}

// SAFETY: committed before anyone else sees it, and only traced from then on.
unsafe impl Send for Scene {}
unsafe impl Sync for Scene {}

/// Triangles, each with the number of its material.
#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[i32; 3]>,
    pub material_of: Vec<i32>,
    pub materials: Vec<Material>,
}

impl Scene {
    pub fn new(p: &'static Phonon, mesh: &Mesh) -> Option<Arc<Self>> {
        assert_eq!(mesh.triangles.len(), mesh.material_of.len());
        let vertices = 0..mesh.vertices.len() as i32;
        assert!(mesh.triangles.iter().flatten().all(|i| vertices.contains(i)));
        assert!(mesh.material_of.iter().all(|m| (0..mesh.materials.len() as i32).contains(m)));
        let mut settings = ffi::SceneSettings {
            kind: 0,
            callbacks: [null_mut(); 4],
            user: null_mut(),
            embree: null_mut(),
            radeon: null_mut(),
        };
        let mut scene = null_mut();
        // SAFETY: the counts are the slices' own, and the numbers in them were
        // checked above. The library copies the mesh.
        unsafe {
            if (p.f.iplSceneCreate)(p.context, &mut settings, &mut scene) != 0 {
                return None;
            }
            let scene = Self { p, scene };
            if !mesh.triangles.is_empty() {
                let mut settings = ffi::MeshSettings {
                    vertices: mesh.vertices.len() as i32,
                    triangles: mesh.triangles.len() as i32,
                    materials: mesh.materials.len() as i32,
                    vertex: mesh.vertices.as_ptr().cast(),
                    triangle: mesh.triangles.as_ptr(),
                    material_of: mesh.material_of.as_ptr(),
                    material: mesh.materials.as_ptr(),
                };
                let mut made = null_mut();
                if (p.f.iplStaticMeshCreate)(scene.scene, &mut settings, &mut made) != 0 {
                    return None;
                }
                (p.f.iplStaticMeshAdd)(made, scene.scene);
                // (the scene keeps it)
                (p.f.iplStaticMeshRelease)(&mut made);
            }
            (p.f.iplSceneCommit)(scene.scene);
            Some(Arc::new(scene))
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        // SAFETY: made by iplSceneCreate; simulators keep their own hold on it.
        unsafe { (self.p.f.iplSceneRelease)(&mut self.scene) }
    }
}

fn simulator(p: &'static Phonon, flags: i32, samples: i32, rays: i32, seconds: f32, sources: i32, threads: i32) -> Option<Handle> {
    let mut settings = ffi::SimulationSettings {
        flags,
        scene_type: 0,
        reflection_type: ffi::REFLECTION_CONVOLUTION,
        max_occlusion_samples: samples,
        max_rays: rays,
        diffuse_samples: 32,
        max_duration: seconds,
        max_order: ORDER,
        max_sources: sources,
        threads,
        ray_batch: 1,
        vis_samples: 1,
        rate: RATE as i32,
        frame: FRAME as i32,
        open_cl: null_mut(),
        radeon: null_mut(),
        tan: null_mut(),
    };
    let mut made = null_mut();
    // SAFETY: as in Binaural::new.
    let status = unsafe { (p.f.iplSimulatorCreate)(p.context, &mut settings, &mut made) };
    (status == 0).then_some(made)
}

fn inputs(flags: i32, at: [f32; 3], radius: f32, samples: i32) -> ffi::SimulationInputs {
    // SAFETY: numbers and pointers, for which all zeros is "the default", "off"
    // or "none".
    let mut i: ffi::SimulationInputs = unsafe { std::mem::zeroed() };
    i.flags = flags;
    i.direct_flags = ffi::DIRECT_OCCLUSION | ffi::DIRECT_TRANSMISSION;
    i.source = Ear { at, ..Default::default() }.space();
    i.occlusion_type = ffi::OCCLUSION_VOLUMETRIC;
    i.occlusion_radius = radius;
    i.occlusion_samples = samples;
    i.transmission_rays = 8;
    i.reverb_scale = [1.0; 3];
    i
}

/// Works out what is between the listener and each source.
pub struct Between {
    p: &'static Phonon,
    simulator: Handle,
    sources: HashMap<u64, Handle>,
    scene: Option<Arc<Scene>>,
    samples: i32,
}

// SAFETY: used through &mut only.
unsafe impl Send for Between {}

impl Between {
    /// `samples`: points looked for on each source.
    pub fn new(p: &'static Phonon, samples: i32) -> Option<Self> {
        let simulator = simulator(p, ffi::SIMULATE_DIRECT, samples, 1, 0.1, 1, 1)?;
        Some(Self { p, simulator, sources: HashMap::new(), scene: None, samples })
    }

    /// The way to the listener for each source (its key, where it is and how
    /// big), in their order. Without a scene every way is clear.
    pub fn run(&mut self, scene: Option<&Arc<Scene>>, ear: [f32; 3], sources: &[(u64, [f32; 3], f32)]) -> Vec<Way> {
        let Some(scene) = scene else { return vec![Way::CLEAR; sources.len()] };
        let f = &self.p.f;
        // SAFETY: the handles are this simulator's own; a source is released
        // only after it was taken out.
        unsafe {
            let mut changed = false;
            if !self.scene.as_ref().is_some_and(|s| Arc::ptr_eq(s, scene)) {
                (f.iplSimulatorSetScene)(self.simulator, scene.scene);
                self.scene = Some(scene.clone());
                changed = true;
            }
            self.sources.retain(|key, source| {
                let keep = sources.iter().any(|(k, ..)| k == key);
                if !keep {
                    (f.iplSourceRemove)(*source, self.simulator);
                    (f.iplSourceRelease)(source);
                    changed = true;
                }
                keep
            });
            for (key, at, radius) in sources {
                if !self.sources.contains_key(key) {
                    let mut source = null_mut();
                    let mut settings = ffi::SourceSettings { flags: ffi::SIMULATE_DIRECT };
                    if (f.iplSourceCreate)(self.simulator, &mut settings, &mut source) != 0 {
                        continue;
                    }
                    (f.iplSourceAdd)(source, self.simulator);
                    self.sources.insert(*key, source);
                    changed = true;
                }
                let mut i = inputs(ffi::SIMULATE_DIRECT, *at, *radius, self.samples);
                (f.iplSourceSetInputs)(self.sources[key], ffi::SIMULATE_DIRECT, &mut i);
            }
            if changed {
                (f.iplSimulatorCommit)(self.simulator);
            }
            let mut shared = shared(&Ear { at: ear, ..Default::default() }, 1, 1, 0.1);
            (f.iplSimulatorSetSharedInputs)(self.simulator, ffi::SIMULATE_DIRECT, &mut shared);
            (f.iplSimulatorRunDirect)(self.simulator);
            sources
                .iter()
                .map(|(key, ..)| {
                    let Some(source) = self.sources.get(key) else { return Way::CLEAR };
                    let mut out: ffi::SimulationOutputs = std::mem::zeroed();
                    (f.iplSourceGetOutputs)(*source, ffi::SIMULATE_DIRECT, &mut out);
                    Way { open: out.direct.occlusion, through: out.direct.transmission }
                })
                .collect()
        }
    }
}

impl Drop for Between {
    fn drop(&mut self) {
        // SAFETY: each was made here and is released once.
        unsafe {
            for source in self.sources.values_mut() {
                (self.p.f.iplSourceRemove)(*source, self.simulator);
                (self.p.f.iplSourceRelease)(source);
            }
            (self.p.f.iplSimulatorRelease)(&mut self.simulator);
        }
    }
}

fn shared(ear: &Ear, rays: i32, bounces: i32, seconds: f32) -> ffi::SharedInputs {
    ffi::SharedInputs {
        listener: ear.space(),
        rays,
        bounces,
        duration: seconds,
        order: ORDER,
        irradiance_min: 1.0,
        path_callback: null_mut(),
        path_user: null_mut(),
    }
}

/// How much work a room is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomQuality {
    pub rays: i32,
    pub bounces: i32,
    /// The longest echo, in seconds.
    pub seconds: f32,
    pub threads: i32,
}

/// Works out how the surroundings of the listener answer a sound there.
pub struct Room {
    p: &'static Phonon,
    simulator: Handle,
    source: Handle,
    scene: Option<Arc<Scene>>,
    quality: RoomQuality,
}

// SAFETY: `run` is &mut and called from one thread at a time. `answer` only
// makes an effect, and the library hands results from the one to the other
// without a lock.
unsafe impl Send for Room {}

impl Room {
    pub fn new(p: &'static Phonon, quality: RoomQuality) -> Option<Self> {
        let flags = ffi::SIMULATE_REFLECTIONS;
        let mut simulator = simulator(p, flags, 1, quality.rays, quality.seconds, 1, quality.threads)?;
        let mut source = null_mut();
        // SAFETY: as in Between::run.
        unsafe {
            if (p.f.iplSourceCreate)(simulator, &mut ffi::SourceSettings { flags }, &mut source) != 0 {
                (p.f.iplSimulatorRelease)(&mut simulator);
                return None;
            }
            (p.f.iplSourceAdd)(source, simulator);
            (p.f.iplSimulatorCommit)(simulator);
        }
        Some(Self { p, simulator, source, scene: None, quality })
    }

    /// Takes a good part of a millisecond to some tens: not for a frame.
    pub fn run(&mut self, scene: &Arc<Scene>, ear: &Ear) -> Answer {
        let flags = ffi::SIMULATE_REFLECTIONS;
        let f = &self.p.f;
        // SAFETY: as in Between::run.
        unsafe {
            if !self.scene.as_ref().is_some_and(|s| Arc::ptr_eq(s, scene)) {
                (f.iplSimulatorSetScene)(self.simulator, scene.scene);
                (f.iplSimulatorCommit)(self.simulator);
                self.scene = Some(scene.clone());
            }
            (f.iplSourceSetInputs)(self.source, flags, &mut inputs(flags, ear.at, 1.0, 1));
            let q = self.quality;
            (f.iplSimulatorSetSharedInputs)(self.simulator, flags, &mut shared(ear, q.rays, q.bounces, q.seconds));
            (f.iplSimulatorRunReflections)(self.simulator);
            let mut out: ffi::SimulationOutputs = std::mem::zeroed();
            (f.iplSourceGetOutputs)(self.source, flags, &mut out);
            Answer(out.reflections)
        }
    }

    /// What plays its answers. They must not outlive the room.
    fn effects(&self) -> Option<(Handle, Handle)> {
        let p = self.p;
        let mut effect = null_mut();
        let mut decode = null_mut();
        let mut settings = ffi::ReflectionSettings {
            kind: ffi::REFLECTION_CONVOLUTION,
            ir_size: (self.quality.seconds * RATE as f32).ceil() as i32,
            channels: ROOM_CHANNELS as i32,
        };
        let layout = ffi::SpeakerLayout { kind: ffi::SPEAKERS_STEREO, count: 2, speakers: null_mut() };
        // SAFETY: as in Binaural::new.
        unsafe {
            if (p.f.iplReflectionEffectCreate)(p.context, &mut audio(), &mut settings, &mut effect) != 0 {
                return None;
            }
            let mut settings = ffi::DecodeSettings { layout, hrtf: p.hrtf, order: ORDER };
            if (p.f.iplAmbisonicsDecodeEffectCreate)(p.context, &mut audio(), &mut settings, &mut decode) != 0 {
                (p.f.iplReflectionEffectRelease)(&mut effect);
                return None;
            }
        }
        Some((effect, decode))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        // SAFETY: made in `new`, released once.
        unsafe {
            (self.p.f.iplSourceRemove)(self.source, self.simulator);
            (self.p.f.iplSourceRelease)(&mut self.source);
            (self.p.f.iplSimulatorRelease)(&mut self.simulator);
        }
    }
}

/// What a [`Room`] found, for its [`RoomSound`].
#[derive(Clone, Copy)]
pub struct Answer(ffi::ReflectionParams);

// SAFETY: a handle of the room's source, only given back to the library.
unsafe impl Send for Answer {}

/// Plays a sound as a [`Room`] answers it.
pub struct RoomSound {
    p: &'static Phonon,
    effect: Handle,
    decode: Handle,
    /// Holds on to the source the answers point into.
    _room: Arc<std::sync::Mutex<Room>>,
    field: Box<[Block; ROOM_CHANNELS]>,
}

// SAFETY: used through &mut only.
unsafe impl Send for RoomSound {}

impl RoomSound {
    pub fn new(room: &Arc<std::sync::Mutex<Room>>) -> Option<Self> {
        let r = room.lock().unwrap_or_else(|e| e.into_inner());
        let (effect, decode) = r.effects()?;
        Some(Self { p: r.p, effect, decode, _room: room.clone(), field: Box::new([[0.0; FRAME]; ROOM_CHANNELS]) })
    }

    /// `answer` is from the room this was made with. `headphones`: for two
    /// ears, else for two speakers.
    pub fn apply(&mut self, answer: &Answer, ear: &Ear, headphones: bool, sound: &Block, out: &mut [Block; 2]) {
        let mut params = answer.0;
        params.kind = ffi::REFLECTION_CONVOLUTION;
        params.channels = ROOM_CHANNELS as i32;
        let mut decode = ffi::DecodeParams {
            order: ORDER,
            hrtf: self.p.hrtf,
            orientation: ear.space(),
            binaural: headphones as i32,
        };
        let (mut from, mut field, mut to) = (input(sound), pointers(&mut self.field), pointers(out));
        // SAFETY: as in Binaural::apply.
        unsafe {
            (self.p.f.iplReflectionEffectApply)(self.effect, &mut params, &mut buffer(&mut from), &mut buffer(&mut field), null_mut());
            (self.p.f.iplAmbisonicsDecodeEffectApply)(self.decode, &mut decode, &mut buffer(&mut field), &mut buffer(&mut to));
        }
    }
}

impl Drop for RoomSound {
    fn drop(&mut self) {
        // SAFETY: made in Room::effects, released once.
        unsafe {
            (self.p.f.iplReflectionEffectRelease)(&mut self.effect);
            (self.p.f.iplAmbisonicsDecodeEffectRelease)(&mut self.decode);
        }
    }
}

#[cfg(test)]
mod tests;
