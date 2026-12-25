//! How far apart the host and a guest have the same moving objects.
//!
//! The scenes run on a real host and a real guest (own documents, own physics
//! worlds, the network protocol between them) with a fixed delay each way.
//! `drift` is the distance between where the two have an object in the same
//! frame. A guest is always a little late, so `path` is the distance from the
//! guest's object to the nearest place the host had it lately: it is 0 when the
//! guest is only late and grows when the two simulate different motion.
//!
//! `cargo test --release -p renge-player drift_report -- --ignored --nocapture`
//! prints the whole table.

use super::parallel_solo_parity_tests::LocalSoloPair;
use super::*;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};

/// Frames each way between the peers: 3 at 60 Hz is a 100 ms round trip.
const DELAY: usize = 3;
/// Frames measured after the scene is let go.
const FRAMES: usize = 300;
/// Host frames a guest's pose is compared with for `path`.
const HISTORY: usize = 30;

/// Messages handed on `frames` calls after they were sent.
struct Late<T> {
    from: Receiver<T>,
    to: Sender<T>,
    queue: VecDeque<Vec<T>>,
    frames: usize,
}

impl<T> Late<T> {
    fn pass(&mut self) {
        self.queue.push_back(self.from.try_iter().collect());
        while self.queue.len() > self.frames {
            for m in self.queue.pop_front().unwrap() {
                let _ = self.to.send(m);
            }
        }
    }
}

struct Pair {
    pair: LocalSoloPair,
    to_guest: Late<HostMsg>,
    to_host: Late<ToHost>,
}

impl Pair {
    fn new(setup: impl FnOnce(&mut Document)) -> Self {
        let (host_tx, from_host) = std::sync::mpsc::channel();
        let (to_guest, guest_rx) = std::sync::mpsc::channel();
        let (guest_tx, from_guest) = std::sync::mpsc::channel();
        let (to_host, host_rx) = std::sync::mpsc::channel();
        let (wake, host_wake) = (LocalWake::new(), LocalWake::new());
        let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let peer = PeerLink::Local {
            tx: host_tx,
            rx: host_rx,
            wake: Arc::clone(&wake),
            host_wake: Arc::clone(&host_wake),
            in_flight: Arc::clone(&in_flight),
        };
        let guest = GuestLink::Local { tx: guest_tx, rx: guest_rx, wake, host_wake, in_flight };
        let mut p = Self {
            pair: LocalSoloPair::with_link(setup, (peer, guest)),
            to_guest: Late { from: from_host, to: to_guest, queue: VecDeque::new(), frames: 0 },
            to_host: Late { from: from_guest, to: to_host, queue: VecDeque::new(), frames: 0 },
        };
        // Joining takes many round trips; the delay starts once it is done.
        for _ in 0..200 {
            p.step();
        }
        p.to_guest.frames = DELAY;
        p.to_host.frames = DELAY;
        p
    }

    fn step(&mut self) {
        self.to_host.pass();
        self.pair.step_with(&PlayKeyboard::unfocused(), || self.to_guest.pass());
    }

    fn host_pose(&self, name: &str) -> Option<Xform> {
        let d = &self.pair.host.doc;
        doc::xform_of(d, d.find_named(d.workspace()?, name)?)
    }

    fn guest_pose(&self, name: &str) -> Option<Xform> {
        let d = &self.pair.guest_game.doc;
        doc::xform_of(d, d.find_named(d.workspace()?, name)?)
    }
}

pub(super) struct Drift {
    pub scene: &'static str,
    pub owner: &'static str,
    /// Largest distance in the same frame, and its mean over the run (studs).
    pub worst: f32,
    pub mean: f32,
    /// Largest distance from the host's recent path.
    pub path: f32,
    /// Distance one second after the host anchored everything.
    pub end: f32,
    /// How far the objects travelled on the host: a scene that stood still proves nothing.
    pub moved: f32,
    /// Whether the guest was simulating the objects itself.
    pub delegated: bool,
}

/// Luau every scene starts with: `part`, `join`.
const HELPERS: &str = r#"
local function part(name, x, y, z, size)
    local p = Instance.new("Part")
    p.Name, p.Size = name, size or Vector3.new(2, 2, 2)
    p.Position = Vector3.new(x, y, z)
    p.Anchored = true
    p.Parent = workspace
    return p
end
local function join(class, a, b, offA, offB)
    local j = Instance.new(class)
    j.Attachment0 = Instance.new("Attachment", a)
    j.Attachment1 = Instance.new("Attachment", b)
    j.Attachment0.Position = offA or Vector3.zero
    j.Attachment1.Position = offB or Vector3.zero
    j.Parent = a
    return j
end
"#;

/// (name, moving objects, Luau that builds them anchored)
const SCENES: &[(&str, &[&str], &str)] = &[
    (
        "tumbling box",
        &["A"],
        r#"part("A", 12, 14, 0).CFrame = CFrame.new(12, 14, 0) * CFrame.Angles(0.4, 0.2, 0.9)"#,
    ),
    (
        "pile of boxes",
        &["A", "B", "C", "D", "E", "F"],
        r#"for i, n in {"A", "B", "C", "D", "E", "F"} do
            part(n, 12 + 0.35 * (i % 3), 1 + 2.3 * i, 0.3 * (i % 2)) end"#,
    ),
    (
        "hinge",
        &["A"],
        r#"local top = part("Top", 12, 14, 0); top.Name = "Post"; top.CanCollide = false
        local arm = part("A", 15, 14, 0, Vector3.new(6, 1, 1))
        local h = join("HingeConstraint", top, arm, Vector3.zero, Vector3.new(-3, 0, 0))
        h.Attachment0.Orientation = Vector3.new(0, 90, 0)
        h.Attachment1.Orientation = Vector3.new(0, 90, 0)"#,
    ),
    (
        "motor hinge",
        &["A"],
        r#"local top = part("Top", 12, 14, 0); top.Name = "Post"; top.CanCollide = false
        local arm = part("A", 14, 14, 2, Vector3.new(6, 1, 1))
        local h = join("HingeConstraint", top, arm, Vector3.zero, Vector3.new(-2, 0, -2))
        h.Attachment0.Orientation = Vector3.new(0, 90, 0)
        h.Attachment1.Orientation = Vector3.new(0, 90, 0)
        h.ActuatorType = Enum.ActuatorType.Motor
        h.AngularVelocity, h.MotorMaxTorque = 3, 1e6"#,
    ),
    (
        "powered winch",
        &["A"],
        r#"local top = part("Top", 12, 24, 0); top.Name = "Post"; top.CanCollide = false
        local bob = part("A", 13, 8, 0)
        local r = join("RopeConstraint", top, bob)
        r.Length, r.WinchEnabled = 17, true
        r.WinchTarget, r.WinchSpeed, r.WinchForce = 6, 4, 1e6"#,
    ),
    (
        "spring",
        &["A"],
        r#"local top = part("Top", 12, 20, 0); top.Name = "Post"; top.CanCollide = false
        local bob = part("A", 13, 14, 0)
        local s = join("SpringConstraint", top, bob)
        s.FreeLength, s.Stiffness, s.Damping = 5, 400, 8"#,
    ),
    (
        "chain of two hinges",
        &["A", "B"],
        r#"local top = part("Top", 12, 16, 0); top.Name = "Post"; top.CanCollide = false
        local a = part("A", 14, 16, 0, Vector3.new(4, 1, 1))
        local b = part("B", 18, 16, 0, Vector3.new(4, 1, 1))
        for _, j in {join("HingeConstraint", top, a, Vector3.zero, Vector3.new(-2, 0, 0)),
            join("HingeConstraint", a, b, Vector3.new(2, 0, 0), Vector3.new(-2, 0, 0))} do
            j.Attachment0.Orientation = Vector3.new(0, 90, 0)
            j.Attachment1.Orientation = Vector3.new(0, 90, 0)
        end"#,
    ),
    // The part itself is made in Rust (its collision data can't be set from Luau).
    ("mesh part", &["Mesh"], ""),
];

fn add_mesh(d: &mut Document) {
    use rbx_dom_weak::types::{CFrame, ContentId, Vector3};
    // A wedge-like solid: nothing a box collider would pass for.
    let hull = [
        Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, -0.5, -0.5), Vec3::new(-0.5, -0.5, 0.5),
        Vec3::new(0.5, -0.5, 0.5), Vec3::new(-0.2, 0.5, -0.2), Vec3::new(0.2, 0.5, -0.2),
    ];
    let config = renge_physics::physics_mesh::build_physical_config(
        &hull,
        Vec3::ONE,
        renge_physics::physics_mesh::FIDELITY_HULL,
    );
    let mut b = InstanceBuilder::new("MeshPart")
        .with_name("Mesh")
        .with_property("Anchored", true)
        .with_property("Size", Vector3::new(3.0, 3.0, 3.0))
        .with_property("InitialSize", Vector3::new(1.0, 1.0, 1.0))
        .with_property("MeshId", ContentId::from("rbxassetid://1"))
        .with_property("CollisionFidelity", rbx_dom_weak::types::Enum::from_u32(1))
        .with_property("CFrame", CFrame::new(Vector3::new(12.0, 14.0, 0.0), CFrame::identity().orientation));
    for (k, v) in config.dom_properties() {
        b = b.with_property(k, v);
    }
    let ws = d.workspace().unwrap();
    d.dom.insert(ws, b);
}

pub(super) fn measure(scene: &'static str, by_player: bool) -> Drift {
    let &(_, names, luau) = SCENES.iter().find(|s| s.0 == scene).expect("a scene");
    let mut p = Pair::new(|d| {
        if scene == "mesh part" {
            add_mesh(d);
        }
    });
    let run = |p: &mut Pair, code: &str| {
        let e = p.pair.host.run_luau(Side::Server, code);
        assert_eq!(e, None, "{scene}");
    };
    run(&mut p, &format!("{HELPERS}\n{luau}"));
    for _ in 0..20 {
        p.step();
    }
    let list = names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(",");
    let owner = if by_player { "game.Players:GetPlayers()[1]" } else { "nil" };
    run(
        &mut p,
        &format!(
            "for _, n in {{{list}}} do workspace[n].Anchored = false end
             for _, n in {{{list}}} do workspace[n]:SetNetworkOwner({owner}) end"
        ),
    );
    let mut recent: Vec<VecDeque<Vec3>> = vec![VecDeque::new(); names.len()];
    let (mut worst, mut sum, mut path, mut moved) = (0f32, 0f64, 0f32, 0f32);
    let mut delegated = true;
    for frame in 0..FRAMES {
        p.step();
        for (i, name) in names.iter().enumerate() {
            let (Some(h), Some(g)) = (p.host_pose(name), p.guest_pose(name)) else {
                panic!("{scene}: {name} is missing on a peer in frame {frame}");
            };
            if let Some(last) = recent[i].back() {
                moved += last.distance(h.pos);
            }
            recent[i].push_back(h.pos);
            if recent[i].len() > HISTORY {
                recent[i].pop_front();
            }
            let d = h.pos.distance(g.pos);
            worst = worst.max(d);
            sum += f64::from(d);
            // The nearest point of the path, not just its samples: at speed they lie far apart.
            let q: Vec<Vec3> = recent[i].iter().copied().collect();
            let near = q
                .windows(2)
                .map(|w| {
                    let s = w[1] - w[0];
                    let t = if s == Vec3::ZERO { 0.0 } else { ((g.pos - w[0]).dot(s) / s.length_squared()).clamp(0.0, 1.0) };
                    (w[0] + s * t).distance(g.pos)
                })
                .fold(d, f32::min);
            // An owner is ahead of the host, not behind: its lead isn't a different path.
            if !by_player {
                path = path.max(near);
            }
        }
        if frame == 30 {
            let s = p.pair.guest_game.play.as_ref().unwrap();
            let d = &p.pair.guest_game.doc;
            delegated = names.iter().all(|n| {
                d.find_named(d.workspace().unwrap(), n).is_some_and(|r| s.client_sim.delegated(r))
            });
        }
    }
    // Let what is under way arrive: the peers must then agree.
    run(&mut p, &format!("for _, n in {{{list}}} do workspace[n].Anchored = true end"));
    for _ in 0..60 {
        p.step();
    }
    let end = names
        .iter()
        .map(|n| p.host_pose(n).unwrap().pos.distance(p.guest_pose(n).unwrap().pos))
        .fold(0.0, f32::max);
    Drift {
        scene,
        owner: if by_player { "player" } else { "host" },
        worst,
        mean: (sum / (FRAMES * names.len()) as f64) as f32,
        path,
        end,
        moved,
        delegated,
    }
}

#[test]
#[ignore = "a measurement: prints how far apart host and guest are"]
fn drift_report() {
    println!("{DELAY} frames each way");
    println!("{:<20} {:<7} {:>8} {:>8} {:>8} {:>8} {:>8}  simulated by", "scene", "owner", "worst", "mean", "path", "at rest", "moved");
    // Each run has its own host and guest, so they go side by side, a few at a time.
    let runs: Vec<_> = SCENES.iter().flat_map(|s| [(s.0, false), (s.0, true)]).collect();
    for group in runs.chunks(4) {
        let rows: Vec<_> = std::thread::scope(|t| {
            let jobs: Vec<_> = group.iter().map(|&(s, o)| (s, o, t.spawn(move || measure(s, o)))).collect();
            jobs.into_iter().map(|(s, o, j)| (s, o, j.join())).collect()
        });
        for (scene, by_player, row) in rows {
            let Ok(d) = row else {
                println!("{scene:<20} {:<7} failed", if by_player { "player" } else { "host" });
                continue;
            };
            println!(
                "{:<20} {:<7} {:>8.3} {:>8.3} {:>8.3} {:>8.4} {:>8.1}  {}",
                d.scene, d.owner, d.worst, d.mean, d.path, d.end, d.moved,
                if d.delegated { "guest" } else { "host" }
            );
        }
    }
}

/// What a player owns, that player simulates, whatever it is made of; and both
/// peers have it in the same place once it stops.
#[test]
fn an_owner_simulates_its_mechanisms_and_the_host_agrees() {
    let scenes: Vec<_> = SCENES.iter().map(|s| s.0).collect();
    for group in scenes.chunks(4) {
        std::thread::scope(|t| {
            for &scene in group {
                t.spawn(move || {
                    let d = measure(scene, true);
                    assert!(d.delegated, "{scene}: the host kept it");
                    assert!(d.moved > 5.0, "{scene}: moved only {}", d.moved);
                    assert!(d.end < 0.01, "{scene}: {} apart at rest", d.end);
                });
            }
        });
    }
}

/// What the host simulates, a guest shows along the very path it took, only later.
#[test]
fn a_guest_follows_the_hosts_path() {
    let scenes: Vec<_> = SCENES.iter().map(|s| s.0).collect();
    for group in scenes.chunks(4) {
        std::thread::scope(|t| {
            for &scene in group {
                t.spawn(move || {
                    let d = measure(scene, false);
                    assert!(!d.delegated, "{scene}: the guest took it");
                    assert!(d.path < 0.05, "{scene}: {} off the path", d.path);
                    assert!(d.end < 0.01, "{scene}: {} apart at rest", d.end);
                });
            }
        });
    }
}
