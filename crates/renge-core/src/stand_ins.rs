//! Stand-ins for the assets every character needs, for when Classic's own are
//! not on this computer: the default R15 body's meshes, its face, and the
//! default Animate script's clips. Drawn from scratch here (nothing of
//! Classic's is copied), so a standalone Play has a character that shows and
//! moves. A file in the cache or the local asset store always wins
//! (`assets::fetch_cached`).

use glam::{EulerRot, Mat3, Vec2, Vec3};
use std::f32::consts::TAU;
use std::fmt::Write;

/// The bytes standing in for asset `id`, in a format its loader reads.
pub fn bytes(id: u64) -> Option<Vec<u8>> {
    if id == HEAD_FACE {
        return crate::assets::read_studio_file("content/textures/face.png").map(|b| b.to_vec());
    }
    if id == HEAD {
        return Some(rounded_box(Vec3::new(1.196, 1.203, 1.2), HEAD_ROUNDING, true));
    }
    if let Some((_, size)) = BODY.iter().find(|(part, _)| *part == id) {
        return Some(rounded_box(Vec3::from(*size), LIMB_ROUNDING, false));
    }
    clip(id).map(|c| c.to_xml().into_bytes())
}

const HEAD: u64 = 11445807850;
const HEAD_FACE: u64 = 11445807951;
/// Edge radii in studs, and the grid each box face is cut into.
const HEAD_ROUNDING: f32 = 0.35;
const LIMB_ROUNDING: f32 = 0.08;
const FACE_GRID: usize = 8;

/// The default body's meshes and the size of the part each one fills.
const BODY: [(u64, [f32; 3]); 14] = [
    (7430070991, [1.0, 0.3, 1.0]),
    (7430070997, [1.0, 0.3, 1.0]),
    (7430071005, [1.0, 1.052, 1.0]),
    (7430071013, [1.0, 1.052, 1.0]),
    (7430071044, [1.0, 1.169, 1.0]),
    (7430071041, [1.0, 1.169, 1.0]),
    (7430071039, [1.0, 0.3, 1.0]),
    (7430071082, [1.0, 0.3, 1.0]),
    (7430071049, [1.0, 1.193, 1.0]),
    (7430071105, [1.0, 1.193, 1.0]),
    (7430071065, [1.0, 1.217, 1.0]),
    (7430071119, [1.0, 1.217, 1.0]),
    (7430071038, [2.0, 1.6, 1.0]),
    (7430071109, [2.0, 0.4, 1.0]),
];

/// A box with rounded edges as a "version 1.01" text mesh. With `face`, the
/// texture covers the front (-Z) once and the rest shows its corner, which is
/// clear in a face picture.
fn rounded_box(size: Vec3, radius: f32, face: bool) -> Vec<u8> {
    let half = size * 0.5;
    let inner = half - Vec3::splat(radius);
    let mut triangles = String::new();
    let mut count = 0;
    for (normal, right) in [
        (Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_X, Vec3::Z),
        (Vec3::Y, Vec3::X),
        (Vec3::NEG_Y, Vec3::X),
        (Vec3::Z, Vec3::X),
        (Vec3::NEG_Z, Vec3::NEG_X),
    ] {
        let up = normal.cross(right);
        let vertex = |i: usize, j: usize| {
            let at = Vec2::new(i as f32, j as f32) / FACE_GRID as f32;
            let on_cube = (normal + right * (at.x * 2.0 - 1.0) + up * (at.y * 2.0 - 1.0)) * half;
            let core = on_cube.clamp(-inner, inner);
            let n = (on_cube - core).normalize();
            let uv = if face && normal != Vec3::NEG_Z { Vec2::new(0.0, 1.0) } else { at };
            (core + n * radius, n, uv)
        };
        for i in 0..FACE_GRID {
            for j in 0..FACE_GRID {
                let [a, b, c, d] = [vertex(i, j), vertex(i + 1, j), vertex(i + 1, j + 1), vertex(i, j + 1)];
                for (p, n, uv) in [a, b, c, a, c, d] {
                    let _ = write!(
                        triangles,
                        "[{:.4},{:.4},{:.4}][{:.4},{:.4},{:.4}][{:.4},{:.4},0]",
                        p.x, p.y, p.z, n.x, n.y, n.z, uv.x, uv.y
                    );
                }
                count += 2;
            }
        }
    }
    format!("version 1.01\n{count}\n{triangles}").into_bytes()
}

/// One joint's turn: the part it moves and degrees about X (forward), Y and
/// Z (towards the character's right).
type Turn = (&'static str, [f32; 3]);

struct Clip {
    looped: bool,
    /// Enum.AnimationPriority.
    priority: u32,
    r6: bool,
    keys: Vec<(f32, Vec<Turn>)>,
}

const IDLE: u32 = 0;
const ACTION: u32 = 2;
const CORE: u32 = 1000;

/// The clips of `default_scripts`' Animate, both rigs.
fn clip(id: u64) -> Option<Clip> {
    // (what it does, R15's ids, R6's ids)
    let kinds: [(fn() -> Clip, &[u64], &[u64]); 16] = [
        (idle, &[507766388, 507766666], &[180435571, 180435792]),
        (walk, &[913402848], &[180426354]),
        (run, &[913376220], &[]),
        (jump, &[507765000], &[125750702]),
        (fall, &[507767968], &[180436148]),
        (climb, &[507765644], &[180436334]),
        (sit, &[2506281703], &[178130996]),
        (swim, &[913384386], &[]),
        (float, &[913389285], &[]),
        (tool_none, &[507768375], &[182393478]),
        (tool_slash, &[522635514], &[]),
        (tool_lunge, &[522638767], &[]),
        (wave, &[507770239], &[]),
        (point, &[507770453], &[]),
        (cheer, &[507770677, 507770818], &[]),
        (
            dance,
            &[
                507771019, 507771955, 507772104, 507776043, 507776720, 507776879, 507777268, 507777451, 507777623,
            ],
            &[],
        ),
    ];
    kinds.iter().find_map(|(make, r15, r6)| {
        let on_r6 = r6.contains(&id);
        (on_r6 || r15.contains(&id)).then(|| Clip { r6: on_r6, ..make() })
    })
}

/// A loop of `seconds`, its pose a function of the phase (0 to 2π).
fn cycle(seconds: f32, priority: u32, pose: impl Fn(f32) -> Vec<Turn>) -> Clip {
    const KEYS: usize = 12;
    let keys = (0..=KEYS)
        .map(|k| {
            let at = k as f32 / KEYS as f32;
            (at * seconds, pose(at * TAU))
        })
        .collect();
    Clip { looped: true, priority, r6: false, keys }
}

fn once(priority: u32, keys: Vec<(f32, Vec<Turn>)>) -> Clip {
    Clip { looped: false, priority, r6: false, keys }
}

fn idle() -> Clip {
    cycle(3.0, CORE, |p| {
        let breath = p.sin();
        vec![
            ("UpperTorso", [breath, 0.0, 0.0]),
            ("Head", [-breath, 0.0, 0.0]),
            ("LeftUpperArm", [0.0, 0.0, -4.0 - breath]),
            ("RightUpperArm", [0.0, 0.0, 4.0 + breath]),
            ("LeftLowerArm", [8.0, 0.0, 0.0]),
            ("RightLowerArm", [8.0, 0.0, 0.0]),
        ]
    })
}

/// Opposite arms and legs swing; a knee bends while its leg comes forward.
fn stride(p: f32, leg: f32, knee: [f32; 2], arm: f32, elbow: f32, lean: f32) -> Vec<Turn> {
    let bend = |p: f32| -(knee[0] + knee[1] * p.cos().max(0.0));
    vec![
        ("UpperTorso", [-lean, 0.0, 0.0]),
        ("Head", [lean, 0.0, 0.0]),
        ("LeftUpperLeg", [leg * p.sin(), 0.0, 0.0]),
        ("RightUpperLeg", [-leg * p.sin(), 0.0, 0.0]),
        ("LeftLowerLeg", [bend(p), 0.0, 0.0]),
        ("RightLowerLeg", [bend(p + TAU / 2.0), 0.0, 0.0]),
        ("LeftUpperArm", [-arm * p.sin(), 0.0, -4.0]),
        ("RightUpperArm", [arm * p.sin(), 0.0, 4.0]),
        ("LeftLowerArm", [elbow, 0.0, 0.0]),
        ("RightLowerArm", [elbow, 0.0, 0.0]),
    ]
}

fn walk() -> Clip {
    cycle(1.0, CORE, |p| stride(p, 32.0, [6.0, 35.0], 28.0, 15.0, 2.0))
}

fn run() -> Clip {
    cycle(0.7, CORE, |p| stride(p, 48.0, [12.0, 70.0], 50.0, 70.0, 10.0))
}

fn jump() -> Clip {
    let up = |t: f32| {
        vec![
            ("LeftUpperArm", [150.0 * t, 0.0, -10.0]),
            ("RightUpperArm", [150.0 * t, 0.0, 10.0]),
            ("LeftUpperLeg", [35.0 * t, 0.0, 0.0]),
            ("LeftLowerLeg", [-60.0 * t, 0.0, 0.0]),
            ("RightUpperLeg", [-5.0 * t, 0.0, 0.0]),
            ("RightLowerLeg", [-15.0 * t, 0.0, 0.0]),
        ]
    };
    once(CORE, vec![(0.0, up(0.3)), (0.15, up(1.0)), (0.6, up(1.0))])
}

fn fall() -> Clip {
    cycle(0.6, CORE, |p| {
        let sway = 6.0 * p.sin();
        vec![
            ("LeftUpperArm", [20.0, 0.0, -110.0 + sway]),
            ("RightUpperArm", [20.0, 0.0, 110.0 - sway]),
            ("LeftLowerArm", [20.0, 0.0, 0.0]),
            ("RightLowerArm", [20.0, 0.0, 0.0]),
            ("LeftUpperLeg", [20.0 + sway, 0.0, 0.0]),
            ("RightUpperLeg", [-5.0 - sway, 0.0, 0.0]),
            ("LeftLowerLeg", [-35.0, 0.0, 0.0]),
            ("RightLowerLeg", [-20.0, 0.0, 0.0]),
        ]
    })
}

fn climb() -> Clip {
    cycle(0.8, CORE, |p| {
        let reach = 28.0 * p.sin();
        vec![
            ("LeftUpperArm", [135.0 + reach, 0.0, 0.0]),
            ("RightUpperArm", [135.0 - reach, 0.0, 0.0]),
            ("LeftLowerArm", [25.0, 0.0, 0.0]),
            ("RightLowerArm", [25.0, 0.0, 0.0]),
            ("LeftUpperLeg", [40.0 - reach, 0.0, 0.0]),
            ("RightUpperLeg", [40.0 + reach, 0.0, 0.0]),
            ("LeftLowerLeg", [-55.0, 0.0, 0.0]),
            ("RightLowerLeg", [-55.0, 0.0, 0.0]),
        ]
    })
}

fn sit() -> Clip {
    cycle(2.0, CORE, |_| {
        vec![
            ("LeftUpperLeg", [90.0, 0.0, 0.0]),
            ("RightUpperLeg", [90.0, 0.0, 0.0]),
            ("LeftLowerLeg", [-90.0, 0.0, 0.0]),
            ("RightLowerLeg", [-90.0, 0.0, 0.0]),
            ("LeftUpperArm", [35.0, 0.0, 0.0]),
            ("RightUpperArm", [35.0, 0.0, 0.0]),
            ("LeftLowerArm", [35.0, 0.0, 0.0]),
            ("RightLowerArm", [35.0, 0.0, 0.0]),
        ]
    })
}

fn swim() -> Clip {
    cycle(1.0, CORE, |p| {
        let kick = 25.0 * (2.0 * p).sin();
        vec![
            ("LeftUpperArm", [100.0 + 70.0 * p.sin(), 0.0, -10.0]),
            ("RightUpperArm", [100.0 - 70.0 * p.sin(), 0.0, 10.0]),
            ("LeftLowerArm", [15.0, 0.0, 0.0]),
            ("RightLowerArm", [15.0, 0.0, 0.0]),
            ("LeftUpperLeg", [kick, 0.0, 0.0]),
            ("RightUpperLeg", [-kick, 0.0, 0.0]),
            ("LeftLowerLeg", [-15.0, 0.0, 0.0]),
            ("RightLowerLeg", [-15.0, 0.0, 0.0]),
        ]
    })
}

fn float() -> Clip {
    cycle(2.0, CORE, |p| {
        let tread = 15.0 * p.sin();
        vec![
            ("LeftUpperArm", [20.0, 0.0, -50.0 + tread]),
            ("RightUpperArm", [20.0, 0.0, 50.0 - tread]),
            ("LeftUpperLeg", [15.0 + tread, 0.0, 0.0]),
            ("RightUpperLeg", [15.0 - tread, 0.0, 0.0]),
            ("LeftLowerLeg", [-30.0, 0.0, 0.0]),
            ("RightLowerLeg", [-30.0, 0.0, 0.0]),
        ]
    })
}

fn tool_none() -> Clip {
    cycle(1.0, IDLE, |_| vec![("RightUpperArm", [90.0, 0.0, 0.0]), ("RightLowerArm", [0.0; 3])])
}

fn tool_slash() -> Clip {
    let arm = |x: f32| vec![("RightUpperArm", [x, 0.0, 0.0]), ("RightLowerArm", [0.0; 3])];
    once(ACTION, vec![(0.0, arm(90.0)), (0.1, arm(165.0)), (0.22, arm(35.0)), (0.35, arm(90.0))])
}

fn tool_lunge() -> Clip {
    let arm = |x: f32, turn: f32| {
        vec![("UpperTorso", [0.0, turn, 0.0]), ("RightUpperArm", [x, 0.0, 0.0]), ("RightLowerArm", [0.0; 3])]
    };
    once(ACTION, vec![(0.0, arm(90.0, 0.0)), (0.1, arm(95.0, 35.0)), (0.5, arm(95.0, 35.0)), (0.6, arm(90.0, 0.0))])
}

fn wave() -> Clip {
    let hand = |z: f32| vec![("RightUpperArm", [0.0, 0.0, 130.0]), ("RightLowerArm", [0.0, 0.0, z])];
    let mut keys = vec![(0.0, vec![("RightUpperArm", [0.0; 3]), ("RightLowerArm", [0.0; 3])])];
    keys.extend((0..6).map(|k| (0.3 + 0.25 * k as f32, hand(if k % 2 == 0 { 10.0 } else { 55.0 }))));
    once(CORE, keys)
}

fn point() -> Clip {
    let arm = |x: f32| vec![("RightUpperArm", [x, 0.0, 0.0]), ("RightLowerArm", [0.0; 3])];
    once(CORE, vec![(0.0, arm(0.0)), (0.25, arm(90.0)), (1.5, arm(90.0))])
}

fn cheer() -> Clip {
    let mut clip = cycle(0.6, CORE, |p| {
        let pump = 20.0 * p.sin();
        vec![
            ("UpperTorso", [4.0 * p.sin(), 0.0, 0.0]),
            ("LeftUpperArm", [0.0, 0.0, -145.0 + pump]),
            ("RightUpperArm", [0.0, 0.0, 145.0 - pump]),
        ]
    });
    // Three times over, then done.
    let lap = clip.keys.clone();
    clip.keys.extend(lap.iter().skip(1).map(|(t, pose)| (t + 0.6, pose.clone())));
    clip.keys.extend(lap.iter().skip(1).map(|(t, pose)| (t + 1.2, pose.clone())));
    clip.looped = false;
    clip
}

fn dance() -> Clip {
    cycle(1.2, CORE, |p| {
        let (sway, beat) = (p.sin(), (2.0 * p).sin());
        vec![
            ("UpperTorso", [0.0, 15.0 * sway, 6.0 * sway]),
            ("Head", [6.0 * beat, 0.0, 0.0]),
            ("LeftUpperArm", [60.0 + 35.0 * sway, 0.0, -15.0]),
            ("RightUpperArm", [60.0 - 35.0 * sway, 0.0, 15.0]),
            ("LeftLowerArm", [70.0, 0.0, 0.0]),
            ("RightLowerArm", [70.0, 0.0, 0.0]),
            ("LeftUpperLeg", [22.0 * sway.max(0.0), 0.0, 0.0]),
            ("RightUpperLeg", [22.0 * (-sway).max(0.0), 0.0, 0.0]),
            ("LeftLowerLeg", [-44.0 * sway.max(0.0), 0.0, 0.0]),
            ("RightLowerLeg", [-44.0 * (-sway).max(0.0), 0.0, 0.0]),
        ]
    })
}

/// A rig's parts as (part, the parts under it).
struct Limb(&'static str, &'static [Limb]);

const R15: Limb = Limb("HumanoidRootPart", &[Limb("LowerTorso", &[
    Limb("UpperTorso", &[
        Limb("Head", &[]),
        Limb("LeftUpperArm", &[Limb("LeftLowerArm", &[Limb("LeftHand", &[])])]),
        Limb("RightUpperArm", &[Limb("RightLowerArm", &[Limb("RightHand", &[])])]),
    ]),
    Limb("LeftUpperLeg", &[Limb("LeftLowerLeg", &[Limb("LeftFoot", &[])])]),
    Limb("RightUpperLeg", &[Limb("RightLowerLeg", &[Limb("RightFoot", &[])])]),
])]);

const R6: Limb = Limb("HumanoidRootPart", &[Limb("Torso", &[
    Limb("Left Arm", &[]),
    Limb("Right Arm", &[]),
    Limb("Left Leg", &[]),
    Limb("Right Leg", &[]),
])]);

/// Which R15 part's turn an R6 limb takes, and its joint's own turn about Y
/// (C0 of Left Shoulder and the like), which the pose is written in.
fn r6_limb(name: &str) -> Option<(&'static str, f32)> {
    Some(match name {
        "Left Arm" => ("LeftUpperArm", -90.0),
        "Right Arm" => ("RightUpperArm", 90.0),
        "Left Leg" => ("LeftUpperLeg", -90.0),
        "Right Leg" => ("RightUpperLeg", 90.0),
        _ => return None,
    })
}

impl Clip {
    fn turn(&self, pose: &[Turn], part: &str) -> Option<Mat3> {
        let (from, joint) = if self.r6 { r6_limb(part)? } else { (part, 0.0) };
        let [x, y, z] = pose.iter().find(|(p, _)| *p == from)?.1.map(f32::to_radians);
        let c0 = Mat3::from_rotation_y(joint.to_radians());
        Some(c0.transpose() * Mat3::from_euler(EulerRot::ZYX, z, y, x) * c0)
    }

    fn write_pose(&self, out: &mut String, pose: &[Turn], limb: &Limb) {
        let turn = self.turn(pose, limb.0);
        let r = turn.unwrap_or(Mat3::IDENTITY);
        let _ = write!(
            out,
            "<Item class=\"Pose\"><Properties><string name=\"Name\">{}</string><CoordinateFrame name=\"CFrame\">\
             <X>0</X><Y>0</Y><Z>0</Z>",
            limb.0
        );
        for row in 0..3 {
            for col in 0..3 {
                let _ = write!(out, "<R{row}{col}>{:.6}</R{row}{col}>", r.col(col)[row]);
            }
        }
        // (weight 0: the clip leaves this part alone)
        let _ = write!(
            out,
            "</CoordinateFrame><float name=\"Weight\">{}</float></Properties>",
            u8::from(turn.is_some())
        );
        for under in limb.1 {
            self.write_pose(out, pose, under);
        }
        out.push_str("</Item>");
    }

    /// The clip as a KeyframeSequence model file.
    fn to_xml(&self) -> String {
        let mut out = format!(
            "<renge version=\"4\"><Item class=\"KeyframeSequence\"><Properties><string name=\"Name\">KeyframeSequence</string>\
             <bool name=\"Loop\">{}</bool><token name=\"Priority\">{}</token></Properties>",
            self.looped, self.priority
        );
        for (time, pose) in &self.keys {
            let _ = write!(
                out,
                "<Item class=\"Keyframe\"><Properties><string name=\"Name\">Keyframe</string>\
                 <float name=\"Time\">{time:.4}</float></Properties>"
            );
            self.write_pose(&mut out, pose, if self.r6 { &R6 } else { &R15 });
            out.push_str("</Item>");
        }
        out.push_str("</Item></renge>");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_meshes_fill_their_parts_and_face_outwards() {
        for (id, size) in BODY.iter().copied().chain([(HEAD, [1.196, 1.203, 1.2])]) {
            let mesh = crate::mesh::parse(&bytes(id).unwrap()).unwrap();
            let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
            for p in &mesh.positions {
                (lo, hi) = (lo.min(*p), hi.max(*p));
            }
            assert!(((hi - lo) - Vec3::from(size)).abs().max_element() < 0.01, "{id}: {lo} {hi}");
            for t in mesh.positions.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]];
                assert!((b - a).cross(c - a).dot(a + b + c) >= -1e-5, "{id}: inside out");
            }
        }
    }

    /// Every clip the default Animate script names has a stand-in that reads.
    #[test]
    fn every_default_animation_has_a_stand_in() {
        let source = include_str!("default_scripts.rs");
        let table = source.split("RigType::R6 => animate").nth(1).unwrap().split("mod tests").next().unwrap();
        let ids: Vec<u64> = table
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            // (14366558676 is the face's mood, from Studio's own files)
            .filter(|n| *n > 1_000_000 && *n != 14366558676)
            .collect();
        assert!(ids.len() > 25, "{ids:?}");
        for id in ids {
            let xml = bytes(id).unwrap_or_else(|| panic!("no stand-in for {id}"));
            let dom = rbx_xml::from_reader_default(xml.as_slice()).unwrap();
            let sequence = dom.get_by_ref(dom.root().children()[0]).unwrap();
            assert_eq!(sequence.class.as_str(), "KeyframeSequence");
            assert!(sequence.children().len() >= 2, "{id}");
        }
    }

    /// An R6 arm swings the way R15's does, through its turned joint.
    #[test]
    fn r6_limbs_swing_forward() {
        let clip = Clip { r6: true, ..point() };
        let pose = [("RightUpperArm", [90.0, 0.0, 0.0]), ("LeftUpperArm", [90.0, 0.0, 0.0])];
        for (part, joint) in [("Right Arm", 90.0f32), ("Left Arm", -90.0)] {
            let c0 = Mat3::from_rotation_y(joint.to_radians());
            let world = c0 * clip.turn(&pose, part).unwrap() * c0.transpose();
            assert!((world * Vec3::NEG_Y - Vec3::NEG_Z).length() < 1e-5, "{part}");
        }
    }
}
