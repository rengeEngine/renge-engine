//! The player in a pose, worked out on its own: for pictures of animations,
//! where there is no game to play them in.

use std::sync::LazyLock;

use glam::{Mat3, Quat, Vec3};
use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::{ustr, WeakDom};

use crate::character;
use crate::doc::Document;
use crate::math::Xform;
use crate::mesh::MeshData;

/// A clip as the player's bones take it.
pub struct Clip {
    pub seconds: f32,
    pub looped: bool,
    /// Per bone, by time: how far it is turned and moved from rest.
    bones: Vec<Vec<(f32, Quat, Vec3)>>,
}

impl Clip {
    /// From an encoded KeyframeSequence. None when it moves none of the
    /// player's bones (another body's animation).
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let dom = Document::decode(bytes).ok()?;
        let clip = dom.descendants().find(|i| i.class == "KeyframeSequence")?;
        let library = &character::library().bones;
        let mut bones = vec![Vec::new(); library.len()];
        fn walk(dom: &WeakDom, at: Ref, t: f32, bones: &mut [Vec<(f32, Quat, Vec3)>]) {
            let Some(i) = dom.get_by_ref(at) else { return };
            for &c in i.children() {
                let Some(pose) = dom.get_by_ref(c).filter(|p| p.class == "Pose") else { continue };
                let counts = !matches!(pose.properties.get(&ustr("Weight")), Some(Variant::Float32(w)) if *w <= 0.0);
                let bone = character::library().bones.iter().position(|b| b.name == pose.name);
                if let (true, Some(bone), Some(Variant::CFrame(cf))) = (counts, bone, pose.properties.get(&ustr("CFrame"))) {
                    let x = Xform::from_cframe(cf);
                    bones[bone].push((t, Quat::from_mat3(&x.rot).normalize(), x.pos));
                }
                walk(dom, c, t, bones);
            }
        }
        let mut seconds = 0.0f32;
        for &k in clip.children() {
            let Some(frame) = dom.get_by_ref(k).filter(|f| f.class == "Keyframe") else { continue };
            let t = match frame.properties.get(&ustr("Time")) {
                Some(Variant::Float32(t)) => *t,
                _ => 0.0,
            };
            seconds = seconds.max(t);
            walk(&dom, k, t, &mut bones);
        }
        for keys in &mut bones {
            keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let looped = matches!(clip.properties.get(&ustr("Loop")), Some(Variant::Bool(true)));
        bones.iter().any(|b| !b.is_empty()).then_some(Clip { seconds, looped, bones })
    }

    /// Every bone from the feet, `t` seconds in.
    pub fn pose(&self, t: f32) -> Vec<Xform> {
        let mut out: Vec<Xform> = Vec::with_capacity(self.bones.len());
        for (bone, keys) in character::library().bones.iter().zip(&self.bones) {
            let next = keys.partition_point(|k| k.0 <= t);
            let (turn, moved) = match (next.checked_sub(1).map(|i| keys[i]), keys.get(next)) {
                (Some(a), Some(b)) => {
                    let s = (t - a.0) / (b.0 - a.0).max(1e-6);
                    (a.1.slerp(b.1, s), a.2.lerp(b.2, s))
                }
                (Some(k), None) | (None, Some(&k)) => (k.1, k.2),
                (None, None) => (Quat::IDENTITY, Vec3::ZERO),
            };
            let local = Xform { pos: bone.rest.pos + bone.rest.rot * moved, rot: bone.rest.rot * Mat3::from_quat(turn) };
            out.push(match bone.parent {
                Some(p) => Xform { pos: out[p].pos + out[p].rot * local.pos, rot: out[p].rot * local.rot },
                None => local,
            });
        }
        out
    }
}

/// The player's mesh.
pub fn body() -> &'static MeshData {
    static BODY: LazyLock<MeshData> = LazyLock::new(|| {
        let bytes = character::bytes(character::BODY).expect("the built-in body");
        crate::mesh::parse(&bytes).expect("the built-in body is a mesh")
    });
    &BODY
}

/// The corners of `body`'s triangles with its bones at `pose`.
pub fn skinned(pose: &[Xform]) -> Vec<Vec3> {
    let body = body();
    let Some(skin) = &body.skin else { return body.positions.clone() };
    let turns: Vec<Xform> = pose
        .iter()
        .zip(character::rest_pose())
        .map(|(now, rest)| {
            let rot = now.rot * rest.rot.transpose();
            Xform { pos: now.pos - rot * rest.pos, rot }
        })
        .collect();
    body.positions
        .iter()
        .zip(skin.corner_bones.iter().zip(&skin.corner_weights))
        .map(|(p, (bones, weights))| {
            bones
                .iter()
                .zip(weights)
                .filter(|(_, w)| **w > 0.0)
                .filter_map(|(b, w)| Some((turns.get(*b as usize)?, *w)))
                .map(|(x, w)| (x.pos + x.rot * *p) * w)
                .sum()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mech;

    fn read(name: &str) -> Clip {
        Clip::read(&character::bytes(&format!("{}{name}", character::ANIMATIONS)).unwrap()).unwrap()
    }

    #[test]
    fn a_still_pose_is_the_mesh_itself() {
        for (a, b) in skinned(character::rest_pose()).iter().zip(&body().positions) {
            assert!((*a - *b).length() < 1e-3);
        }
    }

    /// The clips stand on the ground, and look like what they are called.
    #[test]
    fn the_built_in_poses_are_people() {
        let index = |name: &str| character::library().bones.iter().position(|b| b.name == name).unwrap();
        let (head, foot) = (index("head"), index("foot_l"));
        for (name, low, high) in [("idle", 3.9, 4.6), ("walk", 3.9, 4.6), ("jog", 3.4, 4.6), ("sit", 2.5, 3.9)] {
            let clip = read(name);
            assert!(clip.looped, "{name}");
            for step in 0..8 {
                let pose = clip.pose(clip.seconds * step as f32 / 8.0);
                assert!((low..high).contains(&pose[head].pos.y), "{name}: head at {}", pose[head].pos.y);
                assert!(pose[foot].pos.y > -0.1, "{name}: foot at {}", pose[foot].pos.y);
            }
            // It starts where it ends.
            let (a, z) = (clip.pose(0.0), clip.pose(clip.seconds));
            assert!(a.iter().zip(&z).all(|(a, z)| (a.pos - z.pos).length() < 0.12), "{name}");
        }
        // A seat reaches just under it when it sits.
        let sit = read("sit").pose(0.0);
        let on = ["pelvis", "thigh_l", "thigh_r"].map(index);
        let skin = body().skin.as_ref().unwrap();
        let low = skinned(&sit)
            .iter()
            .zip(&skin.corner_bones)
            .filter(|(_, b)| on.contains(&(b[0] as usize)))
            .fold(f32::INFINITY, |low, (p, _)| low.min(p.y));
        let root = mech::PLAYER_HIP_HEIGHT + 1.0;
        assert!((low - root - mech::PLAYER_SEAT[1]).abs() < 0.05, "{}", low - root);
        let death = read("death");
        assert!(death.pose(death.seconds)[head].pos.y < 1.2, "{}", death.pose(death.seconds)[head].pos.y);
        // A swimmer is upright here, and laid down by the engine as it goes.
        for name in ["swim", "swim-idle"] {
            let pose = read(name).pose(0.3);
            assert!(pose[head].pos.y > pose[index("pelvis")].pos.y + 0.8, "{name}");
        }
        // Standing at ease, the arms hang.
        let idle = read("idle").pose(0.0);
        assert!(idle[index("hand_r")].pos.y < 3.0);
    }
}
