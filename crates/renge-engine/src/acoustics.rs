//! The place's surfaces for sound, with Steam Audio: what is between the listener
//! and each sound, and how the room around the listener answers
//! (SoundService.AcousticSimulationEnabled). See docs/AUDIO.md.
//!
//! The game thread names the surfaces near the listener every
//! [`SOUND_SURFACES_S`] and asks for the way to each sound every frame. A thread
//! of its own makes the scene out of the surfaces when they changed, and listens
//! to the room. The device's thread plays what it found ([`RoomBus`]).
use crate::audio_dsp::{headphones, RATE};
use glam::Vec3;
use rapier3d::parry::shape::{SharedShape, TypedShape};
use rapier3d::prelude::Pose;
use renge_core::math::Xform;
use renge_core::mech::*;
use renge_physics::physics::SoundSurface;
use renge_steam_audio::{self as steam, Answer, Between, Block, Ear, Material, Mesh, Room, RoomQuality, RoomSound, Scene, Way, FRAME};
use rodio::{ChannelCount, SampleRate, Source};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn metres(p: Vec3) -> [f32; 3] {
    (p / SOUND_STUDS_PER_M).to_array()
}

fn ear_of(x: &Xform) -> Ear {
    Ear { at: metres(x.pos), right: x.rot.x_axis.to_array(), up: x.rot.y_axis.to_array(), ahead: (-x.rot.z_axis).to_array() }
}

enum Job {
    Surfaces(Vec<SoundSurface>),
    Room(Ear, Arc<RoomBus>),
}

/// What one listener hears of a place.
pub struct Acoustics {
    between: Between,
    scene: Arc<Mutex<Option<Arc<Scene>>>>,
    /// The thread ends when this is dropped.
    jobs: Sender<Job>,
    /// What the surfaces looked like when they were last sent.
    print: Option<u64>,
    looked: f64,
    listened: f64,
    asked: f64,
    traced: f64,
    /// The ways as last looked at, which `ways` follows.
    found: HashMap<u64, Way>,
    ways: HashMap<u64, Way>,
}

impl Acoustics {
    /// None without Steam Audio.
    pub fn new() -> Option<Self> {
        let p = steam::get()?;
        let scene = Arc::new(Mutex::new(None));
        let (jobs, todo) = mpsc::channel();
        let made = scene.clone();
        std::thread::Builder::new()
            .name("renge-acoustics".into())
            .spawn(move || work(p, &todo, &made))
            .ok()?;
        Some(Self {
            between: Between::new(p, SOUND_WAY_POINTS)?,
            scene,
            jobs,
            print: None,
            looked: f64::NEG_INFINITY,
            listened: f64::NEG_INFINITY,
            asked: f64::NEG_INFINITY,
            traced: f64::NEG_INFINITY,
            found: HashMap::new(),
            ways: HashMap::new(),
        })
    }

    /// Whether it is time to name the surfaces again.
    pub fn wants_surfaces(&mut self, now: f64) -> bool {
        // (`now` starts over with every playtest)
        let due = now - self.looked >= SOUND_SURFACES_S || now < self.looked;
        if due {
            self.looked = now;
        }
        due
    }

    pub fn surfaces(&mut self, all: Vec<SoundSurface>) {
        let print = print(&all);
        if self.print.replace(print) != Some(print) {
            let _ = self.jobs.send(Job::Surfaces(all));
        }
    }

    /// The way to each sound: its key and where it is.
    pub fn ways(&mut self, now: f64, ear: Vec3, sounds: &[(u64, Vec3)]) -> &HashMap<u64, Way> {
        let dt = (now - std::mem::replace(&mut self.asked, now)).clamp(0.0, 1.0) as f32;
        let k = 1.0 - (-dt / SOUND_WAY_S).exp();
        let due = now - self.traced >= SOUND_WAYS_S || now < self.traced;
        if due || sounds.iter().any(|(key, _)| !self.found.contains_key(key)) {
            self.traced = now;
            let sources: Vec<_> =
                sounds.iter().map(|(key, at)| (*key, metres(*at), SOUND_SIZE / SOUND_STUDS_PER_M)).collect();
            let scene = lock(&self.scene).clone();
            let found = self.between.run(scene.as_ref(), metres(ear), &sources);
            self.found = sounds.iter().map(|(key, _)| *key).zip(found).collect();
        }
        let before = std::mem::take(&mut self.ways);
        self.ways = sounds
            .iter()
            .map(|(key, _)| {
                let to = self.found[key];
                // Behind something a sound is not cut off but dies down, and a
                // new one starts as it is.
                let way = before.get(key).map_or(to, |from| Way {
                    open: from.open + (to.open - from.open) * k,
                    through: std::array::from_fn(|i| from.through[i] + (to.through[i] - from.through[i]) * k),
                });
                (*key, way)
            })
            .collect();
        &self.ways
    }

    /// Has the room around `ear` answer on `bus`, while `on`.
    pub fn room(&mut self, now: f64, on: bool, ear: &Xform, bus: &Arc<RoomBus>) {
        if !on {
            bus.wanted.store(false, Ordering::Relaxed);
            return;
        }
        bus.wanted.store(true, Ordering::Relaxed);
        let ear = ear_of(ear);
        lock(&bus.state).ear = ear;
        if now - self.listened >= ROOM_S || now < self.listened {
            self.listened = now;
            let _ = self.jobs.send(Job::Room(ear, bus.clone()));
        }
    }
}

/// Changes when a surface does.
fn print(all: &[SoundSurface]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    for s in all {
        (Arc::as_ptr(&s.shape.0) as *const () as usize).hash(&mut h);
        let (t, r) = (s.pose.translation, s.pose.rotation);
        for x in [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.absorption] {
            x.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

fn work(p: &'static steam::Phonon, todo: &mpsc::Receiver<Job>, made: &Mutex<Option<Arc<Scene>>>) {
    let mut rooms: Option<(Weak<RoomBus>, Arc<Mutex<Room>>)> = None;
    while let Ok(first) = todo.recv() {
        // Only the newest of each counts.
        let (mut surfaces, mut listen) = (None, None);
        for job in std::iter::once(first).chain(todo.try_iter()) {
            match job {
                Job::Surfaces(s) => surfaces = Some(s),
                Job::Room(ear, bus) => listen = Some((ear, bus)),
            }
        }
        if let Some(scene) = surfaces.and_then(|s| Scene::new(p, &mesh(&s))) {
            *lock(made) = Some(scene);
        }
        let (Some((ear, bus)), Some(scene)) = (listen, lock(made).clone()) else { continue };
        if !rooms.as_ref().is_some_and(|(b, _)| b.as_ptr() == Arc::as_ptr(&bus)) {
            let quality =
                RoomQuality { rays: ROOM_RAYS, bounces: ROOM_BOUNCES, seconds: ROOM_ECHO_S, threads: ROOM_THREADS };
            let Some(room) = Room::new(p, quality).map(|r| Arc::new(Mutex::new(r))) else { continue };
            let Some(sound) = RoomSound::new(&room) else { continue };
            let mut s = lock(&bus.state);
            s.sound = Some(sound);
            s.answer = None;
            drop(s);
            rooms = Some((Arc::downgrade(&bus), room));
        }
        if let Some((_, room)) = &rooms {
            let answer = lock(room).run(&scene, &ear);
            lock(&bus.state).answer = Some(answer);
            bus.ready.store(true, Ordering::Relaxed);
        }
    }
}

/// The surfaces as triangles, in metres.
fn mesh(all: &[SoundSurface]) -> Mesh {
    let mut mesh = Mesh::default();
    let mut materials: HashMap<u32, i32> = HashMap::new();
    for s in all {
        let material = *materials.entry(s.absorption.to_bits()).or_insert_with(|| {
            mesh.materials.push(material(s.absorption));
            mesh.materials.len() as i32 - 1
        });
        triangles(&s.shape, &s.pose, &mut |vertices, faces| {
            let from = mesh.vertices.len() as i32;
            mesh.vertices.extend(vertices.iter().map(|v| metres(Vec3::new(v.x, v.y, v.z))));
            mesh.triangles.extend(faces.iter().map(|f| f.map(|i| i as i32 + from)));
            mesh.material_of.resize(mesh.triangles.len(), material);
        });
    }
    mesh
}

type Point = rapier3d::prelude::Vector;

fn triangles(shape: &SharedShape, pose: &Pose, out: &mut dyn FnMut(&[Point], &[[u32; 3]])) {
    let (vertices, faces) = match shape.as_typed_shape() {
        TypedShape::Cuboid(s) => s.to_trimesh(),
        TypedShape::RoundCuboid(s) => s.inner_shape.to_trimesh(),
        TypedShape::Ball(s) => s.to_trimesh(12, 8),
        TypedShape::Capsule(s) => s.to_trimesh(12, 6),
        TypedShape::Cylinder(s) => s.to_trimesh(12),
        TypedShape::RoundCylinder(s) => s.inner_shape.to_trimesh(12),
        TypedShape::Cone(s) => s.to_trimesh(12),
        TypedShape::ConvexPolyhedron(s) => s.to_trimesh(),
        TypedShape::RoundConvexPolyhedron(s) => s.inner_shape.to_trimesh(),
        TypedShape::HeightField(s) => s.to_trimesh(),
        TypedShape::TriMesh(s) => (s.vertices().to_vec(), s.indices().to_vec()),
        TypedShape::Triangle(s) => (vec![s.a, s.b, s.c], vec![[0, 1, 2]]),
        TypedShape::Compound(s) => {
            for (at, part) in s.shapes() {
                triangles(part, &(*pose * *at), out);
            }
            return;
        }
        _ => return,
    };
    let vertices: Vec<Point> = vertices.into_iter().map(|v| *pose * v).collect();
    out(&vertices, &faces);
}

/// A surface by its AcousticAbsorption. A wall lets through what it always did
/// here: half to four fifths of the low part, and much less of the high.
fn material(absorption: f32) -> Material {
    let muffled = 0.35 + 0.65 * absorption;
    let low = 1.0 - 0.5 * muffled;
    let through = [low, low * 10f32.powf(-6.0 * muffled / 20.0), low * 10f32.powf(-22.0 * muffled / 20.0)];
    Material {
        absorption: [0.7, 1.0, 1.2].map(|k| (absorption * k).clamp(0.02, 0.98)),
        scattering: 0.5,
        // (Steam Audio takes one closed wall to the power 3/2)
        transmission: through.map(|t| t.powf(2.0 / 3.0)),
    }
}

/// Blocks a sound may be ahead of the room.
const AHEAD: usize = 4;

struct BusState {
    /// What the room hears, from `at` on.
    ring: Box<[Block; AHEAD]>,
    /// Which of them is being filled.
    at: usize,
    /// How many samples of it the device has played.
    into: usize,
    ear: Ear,
    answer: Option<Answer>,
    sound: Option<RoomSound>,
}

/// Between the sounds of one mixer and the room that answers them.
pub struct RoomBus {
    /// The game's: a late answer must not turn a room on again.
    wanted: AtomicBool,
    /// There is an answer.
    ready: AtomicBool,
    state: Mutex<BusState>,
}

impl Default for RoomBus {
    fn default() -> Self {
        Self {
            wanted: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            state: Mutex::new(BusState {
                ring: Box::new([[0.0; FRAME]; AHEAD]),
                at: 0,
                into: 0,
                ear: Ear::default(),
                answer: None,
                sound: None,
            }),
        }
    }
}

impl RoomBus {
    pub fn on(&self) -> bool {
        self.wanted.load(Ordering::Relaxed) && self.ready.load(Ordering::Relaxed)
    }

    /// A block of a sound that starts playing now.
    pub fn add(&self, sound: &Block, gain: f32) {
        if gain <= 0.0 {
            return;
        }
        let mut s = lock(&self.state);
        let from = s.at * FRAME + s.into;
        for (i, x) in sound.iter().enumerate() {
            let k = (from + i) % (AHEAD * FRAME);
            s.ring[k / FRAME][k % FRAME] += x * gain;
        }
    }
}

/// The room's answer, for the mixer the sounds are in. It ends with the bus.
pub struct RoomOut {
    bus: Weak<RoomBus>,
    out: Box<[Block; 2]>,
    /// The next sample of `out`, of both sides together.
    at: usize,
    /// How loud it was at the end of the last block.
    level: f32,
}

impl RoomOut {
    pub fn new(bus: &Arc<RoomBus>) -> Self {
        Self { bus: Arc::downgrade(bus), out: Box::new([[0.0; FRAME]; 2]), at: 0, level: 0.0 }
    }

    /// Answers the block that was just played; None: the bus is gone.
    fn fill(&mut self) -> Option<()> {
        let bus = self.bus.upgrade()?;
        let to = if bus.on() { ROOM_LEVEL } else { 0.0 };
        let mut state = lock(&bus.state);
        let s = &mut *state;
        let heard = std::mem::replace(&mut s.ring[s.at], [0.0; FRAME]);
        s.at = (s.at + 1) % AHEAD;
        s.into = 0;
        let from = std::mem::replace(&mut self.level, to);
        match (&mut s.sound, &s.answer) {
            (Some(sound), Some(answer)) if from > 0.0 || to > 0.0 => {
                sound.apply(answer, &s.ear, headphones(), &heard, &mut self.out);
                for side in self.out.iter_mut() {
                    for (i, x) in side.iter_mut().enumerate() {
                        *x *= from + (to - from) * (i + 1) as f32 / FRAME as f32;
                    }
                }
            }
            _ => self.out.iter_mut().for_each(|side| side.fill(0.0)),
        }
        Some(())
    }
}

impl Iterator for RoomOut {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.at == FRAME * 2 {
            self.fill()?;
            self.at = 0;
        }
        let x = self.out[self.at & 1][self.at >> 1];
        self.at += 1;
        // (where a sound that starts now belongs; not told for every sample)
        if self.at % 64 == 0 {
            lock(&self.bus.upgrade()?.state).into = (self.at / 2).min(FRAME - 1);
        }
        Some(x)
    }
}

impl Source for RoomOut {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renge_core::doc::Document;
    use renge_physics::physics::Physics;
    use rbx_dom_weak::types::{CFrame, Matrix3, Ref, Variant, Vector3};
    use rbx_dom_weak::InstanceBuilder;

    fn part(d: &mut Document, at: [f32; 3], size: [f32; 3]) -> Ref {
        let v = |a: [f32; 3]| Vector3::new(a[0], a[1], a[2]);
        let ws = d.workspace().unwrap();
        let new = InstanceBuilder::new("Part")
            .with_property("CFrame", Variant::CFrame(CFrame::new(v(at), Matrix3::identity())))
            .with_property("Size", v(size))
            .with_property("Anchored", true);
        d.dom.insert(ws, new)
    }

    /// A new place's own parts, 1000 studs below what the tests build.
    const UP: f32 = 1000.0;

    fn wait_for<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
        for _ in 0..500 {
            if let Some(found) = look() {
                return Some(found);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn a_wall_is_in_the_way_and_a_sounds_own_part_is_not() {
        let mut d = Document::new_place();
        part(&mut d, [0.0, UP, -10.0], [60.0, 60.0, 2.0]);
        let radio = part(&mut d, [0.0, UP, -30.0], [4.0, 4.0, 4.0]);
        part(&mut d, [0.0, UP, 5.0], [0.1, 0.1, 0.1]);
        let physics = Physics::new(&mut d);
        let ear = Vec3::Y * UP;
        let found = physics.sound_surfaces(&d, ear, 200.0, SOUND_SURFACE_MIN, SOUND_SURFACES_MAX);
        assert_eq!(found.len(), 2, "the wall and the radio, not the pebble");
        assert_eq!(physics.sound_surfaces(&d, ear, 200.0, SOUND_SURFACE_MIN, 1).len(), 1, "the closest");

        let inside = Vec3::new(0.0, UP, -30.0);
        let out = physics.sound_leaves(ear, inside, radio, SOUND_OUT_OF_PART);
        assert!(out.z > -28.0 && out.z < -26.0, "{out}");

        let Some(mut a) = Acoustics::new() else { return };
        assert!(a.wants_surfaces(0.0) && !a.wants_surfaces(0.01));
        a.surfaces(found);
        let (behind, beside) = ((1, out), (2, Vec3::new(20.0, UP, 0.0)));
        let mut now = 0.0;
        let ways = wait_for(|| {
            now += 1.0;
            let ways = a.ways(now, ear, &[behind, beside]).clone();
            (ways[&1].open < 0.5).then_some(ways)
        })
        .expect("the wall is never in the way");
        // A new sound doesn't wait for the next look.
        let new = a.ways(now, ear, &[(3, behind.1)])[&3];
        assert!((new.open - ways[&1].open).abs() < 0.01, "{new:?} {:?}", ways[&1]);
        assert!(ways[&2].open > 0.99, "nothing beside us: {:?}", ways[&2]);
        let [low, _, high] = ways[&1].through;
        // (what the wall let through before Steam Audio, for the usual absorption)
        assert!(low > 0.4 && low < 0.85 && high < low * 0.6, "{:?}", ways[&1]);
    }

    /// The room answers a click in it, and not when it is off.
    #[test]
    fn a_room_answers() {
        let Some(mut a) = Acoustics::new() else { return };
        let mut d = Document::new_place();
        for (at, size) in [
            ([0.0, 20.0, 0.0], [80.0, 2.0, 80.0]),
            ([0.0, -20.0, 0.0], [80.0, 2.0, 80.0]),
            ([40.0, 0.0, 0.0], [2.0, 40.0, 80.0]),
            ([-40.0, 0.0, 0.0], [2.0, 40.0, 80.0]),
            ([0.0, 0.0, 40.0], [80.0, 40.0, 2.0]),
            ([0.0, 0.0, -40.0], [80.0, 40.0, 2.0]),
        ] {
            part(&mut d, [at[0], at[1] + UP, at[2]], size);
        }
        let ear = Xform { pos: Vec3::Y * UP, rot: glam::Mat3::IDENTITY };
        let physics = Physics::new(&mut d);
        a.surfaces(physics.sound_surfaces(&d, ear.pos, 200.0, SOUND_SURFACE_MIN, SOUND_SURFACES_MAX));
        let bus = Arc::new(RoomBus::default());
        let mut out = RoomOut::new(&bus);
        let mut now = 0.0;
        wait_for(|| {
            now += 1.0;
            a.room(now, true, &ear, &bus);
            bus.on().then_some(())
        })
        .expect("the room never answers");
        let mut heard = |out: &mut RoomOut| {
            let mut click = [0.0; FRAME];
            click[0] = 1.0;
            bus.add(&click, 1.0);
            out.take(RATE as usize * 2).map(|x| x * x).sum::<f32>()
        };
        let on = heard(&mut out);
        assert!(on > 1e-6 && on.is_finite(), "{on}");
        a.room(now, false, &ear, &bus);
        // (what still rang)
        out.by_ref().take(FRAME * 4).count();
        assert_eq!(heard(&mut out), 0.0);
        drop(bus);
        assert_eq!(out.count(), 0, "it ends with the bus");
    }
}
