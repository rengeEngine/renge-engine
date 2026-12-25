//! The player: a mannequin skinned to a real skeleton, and the library of
//! animations made for it. Both are Quaternius' (CC0; assets/character), and
//! part of the program: `renge://character/…` and `renge://animations/…` are
//! there in every place, on every computer, without being saved with it.
//!
//! tools/character/build.py makes the two files read here.

use std::io::Read;
use std::sync::LazyLock;

use glam::{Mat3, Quat, Vec3};
use rbx_dom_weak::types::{Enum, Variant};
use rbx_dom_weak::{InstanceBuilder, WeakDom};

use crate::math::Xform;

/// The mannequin's mesh.
pub const BODY: &str = "renge://character/body.mesh";
/// What a built-in animation's address starts with; its name follows.
pub const ANIMATIONS: &str = "renge://animations/";

const BODY_FILE: &[u8] = include_bytes!("../../../assets/character/body.mesh.gz");
const ANIMATIONS_FILE: &[u8] = include_bytes!("../../../assets/character/animations.bin.gz");

/// Studs an i16 of a movement spans either way (build.py MOVE_RANGE).
const MOVE_RANGE: f32 = 8.0;

/// A bone of the skeleton at rest: arms out, facing -Z, feet at the origin.
#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// From the bone above it.
    pub rest: Xform,
}

/// A built-in animation.
#[derive(Debug, Clone)]
pub struct Clip {
    pub name: String,
    pub loops: bool,
    /// Studs a second the ground passes under its feet; 0 when it stays put.
    pub speed: f32,
    fps: f32,
    keys: Vec<i16>,
    turns: Vec<(usize, Vec<Quat>)>,
    moves: Vec<(usize, Vec<Vec3>)>,
}

impl Clip {
    /// What an Animation's AnimationId says to play it.
    pub fn uri(&self) -> String {
        format!("{ANIMATIONS}{}", self.name)
    }

    pub fn seconds(&self) -> f32 {
        self.keys.last().map_or(0.0, |&k| k as f32 / self.fps)
    }

    /// Leaves some bones to whatever else is playing (the legs, for a tool).
    pub fn partial(&self) -> bool {
        self.turns.len() < library().bones.len()
    }
}

pub struct Library {
    pub bones: Vec<Bone>,
    /// By name.
    pub clips: Vec<Clip>,
}

pub fn library() -> &'static Library {
    static LIBRARY: LazyLock<Library> =
        LazyLock::new(|| read(&unpack(ANIMATIONS_FILE)).expect("the built-in animations are whole"));
    &LIBRARY
}

/// The built-in animation called `name`.
pub fn clip(name: &str) -> Option<&'static Clip> {
    let clips = &library().clips;
    clips.binary_search_by(|c| c.name.as_str().cmp(name)).ok().map(|i| &clips[i])
}

/// Each bone at rest from the feet.
pub fn rest_pose() -> &'static [Xform] {
    static REST: LazyLock<Vec<Xform>> = LazyLock::new(|| {
        let mut out: Vec<Xform> = Vec::new();
        for bone in &library().bones {
            out.push(match bone.parent {
                Some(p) => compose(&out[p], &bone.rest),
                None => bone.rest,
            });
        }
        out
    });
    &REST
}

fn compose(a: &Xform, b: &Xform) -> Xform {
    Xform { pos: a.pos + a.rot * b.pos, rot: a.rot * b.rot }
}

/// The bytes behind a built-in address.
pub fn bytes(uri: &str) -> Option<Vec<u8>> {
    if uri == BODY {
        return Some(unpack(BODY_FILE));
    }
    let dom = sequence(clip(uri.strip_prefix(ANIMATIONS)?)?);
    let mut out = Vec::new();
    crate::doc::binary_to_writer(&mut out, &dom, dom.root().children()).ok()?;
    Some(out)
}

/// The clip as the editor's kind of animation: a KeyframeSequence on its own.
pub fn sequence(clip: &Clip) -> WeakDom {
    let bones = &library().bones;
    let mut turns = vec![None; bones.len()];
    for (bone, values) in &clip.turns {
        turns[*bone] = Some(values);
    }
    let mut used: Vec<bool> = turns.iter().map(Option::is_some).collect();
    for i in (0..bones.len()).rev() {
        if let (true, Some(p)) = (used[i], bones[i].parent) {
            used[p] = true;
        }
    }
    let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
    let root = dom.root_ref();
    let made = dom.insert(
        root,
        InstanceBuilder::new("KeyframeSequence")
            .with_name(clip.name.clone())
            .with_property("Loop", clip.loops)
            // (Action for what is done once or with the arms, else Idle:
            // either way over the Core of the walking under it)
            .with_property("Priority", Enum::from_u32(if clip.partial() || !clip.loops { 2 } else { 0 })),
    );
    for (at, &frame) in clip.keys.iter().enumerate() {
        let keyframe = dom.insert(
            made,
            InstanceBuilder::new("Keyframe").with_name("Keyframe").with_property("Time", frame as f32 / clip.fps),
        );
        let mut poses = vec![keyframe; bones.len()];
        for (i, bone) in bones.iter().enumerate().filter(|(i, _)| used[*i]) {
            let value = |values: &Vec<Quat>| values.get(at).or(values.first()).copied().unwrap_or(Quat::IDENTITY);
            let moved = clip.moves.iter().find(|(b, _)| *b == i).and_then(|(_, m)| m.get(at).or(m.first())).copied();
            let pose = Xform {
                pos: moved.unwrap_or(Vec3::ZERO),
                rot: Mat3::from_quat(turns[i].map_or(Quat::IDENTITY, value)),
            };
            // (a bone on the way to a used one says nothing of its own)
            let weight = if turns[i].is_some() { 1.0f32 } else { 0.0 };
            poses[i] = dom.insert(
                bone.parent.map_or(keyframe, |p| poses[p]),
                InstanceBuilder::new("Pose")
                    .with_name(bone.name.clone())
                    .with_property("CFrame", Variant::CFrame(pose.to_cframe()))
                    .with_property("Weight", weight),
            );
        }
    }
    dom
}

fn unpack(file: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(file).read_to_end(&mut out).expect("a built-in file is whole");
    out
}

/// A cursor over the file: None past its end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn f32(&mut self) -> Option<f32> {
        self.take(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    /// i16s stored as their differences, low bytes then high ones.
    fn column(&mut self, n: usize) -> Option<Vec<i16>> {
        let (low, high) = self.take(n * 2)?.split_at(n);
        let mut last = 0i16;
        Some(
            low.iter()
                .zip(high)
                .map(|(&l, &h)| {
                    last = last.wrapping_add(i16::from_le_bytes([l, h]));
                    last
                })
                .collect(),
        )
    }
}

fn read(file: &[u8]) -> Option<Library> {
    let mut b = Bytes(file);
    if b.take(5)? != b"RNGA\x01" {
        return None;
    }
    let mut bones = Vec::new();
    for _ in 0..b.u16()? {
        let name = b.text()?;
        let parent = usize::try_from(b.u16()? as i16).ok();
        let mut v = [0.0f32; 7];
        for x in &mut v {
            *x = b.f32()?;
        }
        let rot = Mat3::from_quat(Quat::from_xyzw(v[3], v[4], v[5], v[6]).normalize());
        bones.push(Bone { name, parent, rest: Xform { pos: Vec3::new(v[0], v[1], v[2]), rot } });
    }
    let mut clips = Vec::new();
    for _ in 0..b.u16()? {
        let name = b.text()?;
        let loops = b.u8()? != 0;
        let speed = b.f32()?;
        let fps = b.u16()? as f32;
        let count = b.u16()? as usize;
        let keys = b.column(count)?;
        let (mut turns, mut moves) = (Vec::new(), Vec::new());
        for _ in 0..b.u16()? {
            let bone = b.u16()? as usize;
            let turn = b.u8()? == 0;
            let n = if b.u8()? != 0 { 1 } else { count };
            let mut parts = Vec::new();
            for _ in 0..if turn { 4 } else { 3 } {
                parts.push(b.column(n)?);
            }
            let at = |part: usize, i: usize| parts[part][i] as f32 / i16::MAX as f32;
            if turn {
                let of = |i| Quat::from_xyzw(at(0, i), at(1, i), at(2, i), at(3, i)).normalize();
                turns.push((bone, (0..n).map(of).collect()));
            } else {
                moves.push((bone, (0..n).map(|i| Vec3::new(at(0, i), at(1, i), at(2, i)) * MOVE_RANGE).collect()));
            }
        }
        clips.push(Clip { name, loops, speed, fps, keys, turns, moves });
    }
    Some(Library { bones, clips })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_is_skinned_to_the_skeleton_at_rest() {
        let mesh = crate::mesh::parse(&crate::assets::generated(BODY).unwrap()).unwrap();
        let skin = mesh.skin.as_ref().unwrap();
        assert_eq!(skin.bones.len(), library().bones.len());
        for (bone, (ours, rest)) in skin.bones.iter().zip(library().bones.iter().zip(rest_pose())) {
            assert_eq!((&bone.name, bone.parent), (&ours.name, ours.parent));
            assert!((bone.pos - rest.pos).length() < 1e-3, "{}: {:?} {:?}", bone.name, bone.pos, rest.pos);
            assert!(bone.rot.abs_diff_eq(rest.rot, 1e-3), "{}", bone.name);
        }
        // Five studs tall, on its feet, with everything held by some bone.
        assert!(mesh.min.y.abs() < 0.02 && (mesh.max.y - 5.12).abs() < 0.05, "{} {}", mesh.min, mesh.max);
        assert!(skin.vertex_weights.iter().all(|w| w.iter().map(|&w| w as u32).sum::<u32>() == 255));
        // The toes point ahead.
        let at = |name: &str| rest_pose()[library().bones.iter().position(|b| b.name == name).unwrap()].pos;
        assert!(at("ball_l").z < at("foot_l").z - 0.1);
        assert!(at("hand_r").x > 1.0 && at("hand_l").x < -1.0);
    }

    #[test]
    fn every_clip_can_be_played() {
        let library = library();
        assert!(library.clips.len() > 80);
        assert!(library.clips.windows(2).all(|w| w[0].name < w[1].name), "by name, each once");
        for clip in &library.clips {
            assert!(clip.seconds() > 0.0 && clip.keys[0] == 0, "{}", clip.name);
            assert!(clip.turns.iter().all(|(b, _)| *b < library.bones.len()), "{}", clip.name);
        }
        let file = crate::doc::Document::decode(&crate::assets::generated("renge://animations/tool-slash").unwrap()).unwrap();
        let weight = |name: &str| {
            file.descendants().find(|i| i.class == "Pose" && i.name == name).map(|i| i.properties[&"Weight".into()].clone())
        };
        assert_eq!(weight("hand_r"), Some(Variant::Float32(1.0)));
        assert_eq!(weight("pelvis"), Some(Variant::Float32(0.0)));
        assert_eq!(weight("foot_l"), None);
        assert!(crate::assets::generated("renge://animations/none-such").is_none());
    }
}
