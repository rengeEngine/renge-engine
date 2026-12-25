//! Posing the player's skeleton by dragging it: a hand or a foot brings its
//! whole limb, the hips move over feet that stay where they are, and any
//! other bone turns the one above it.

use std::collections::HashMap;

use glam::{Mat3, Quat, Vec3};
use renge_core::doc::Document;
use renge_core::math::{cf_mul, Xform};

use super::{ortho, read_cframe, IkSolveResult};
use crate::anim_editor::rig_viz::{bone_parent_world_cframe, bone_transformed_world_cframe};
use crate::anim_editor::state::RigCache;

/// Upper bone, lower bone, end, and which way the middle bends when the limb
/// is straight, seen from the hips (ahead is -Z).
const LIMBS: [([&str; 3], Vec3); 4] = [
    (["upperarm_l", "lowerarm_l", "hand_l"], Vec3::Z),
    (["upperarm_r", "lowerarm_r", "hand_r"], Vec3::Z),
    (["thigh_l", "calf_l", "foot_l"], Vec3::NEG_Z),
    (["thigh_r", "calf_r", "foot_r"], Vec3::NEG_Z),
];
const HIPS: &str = "pelvis";
pub(super) const FEET: [&str; 2] = ["foot_l", "foot_r"];

pub(crate) fn supported(rig: &RigCache) -> bool {
    rig.bone_map.contains_key(HIPS) && LIMBS.iter().all(|(limb, _)| limb.iter().all(|b| rig.bone_map.contains_key(*b)))
}

/// The bones that move when `effector` is dragged, itself last.
pub(super) fn chain(effector: &str) -> Vec<String> {
    match LIMBS.iter().find(|(limb, _)| limb[2] == effector) {
        Some((limb, _)) => limb.iter().map(|b| b.to_string()).collect(),
        None => vec![effector.to_string()],
    }
}

struct Pose<'a> {
    doc: &'a Document,
    rig: &'a RigCache,
    /// What this drag turned so far, from the root.
    moved: HashMap<String, Xform>,
}

impl Pose<'_> {
    /// Where a bone is: moved itself, carried by one that was, or as it stood.
    fn world(&self, name: &str) -> Option<Xform> {
        if let Some(x) = self.moved.get(name) {
            return Some(*x);
        }
        let bone = *self.rig.bone_map.get(name)?;
        let mut above = self.doc.dom.get_by_ref(bone)?.parent();
        while let Some(i) = self.doc.dom.get_by_ref(above).filter(|i| i.class == "Bone") {
            if let Some(now) = self.moved.get(&i.name) {
                let was = bone_transformed_world_cframe(self.doc, above);
                return Some(cf_mul(now, &cf_mul(&was.inverse(), &bone_transformed_world_cframe(self.doc, bone))));
            }
            above = i.parent();
        }
        Some(bone_transformed_world_cframe(self.doc, bone))
    }

    fn reach(&mut self, limb: [&str; 3], bend: Vec3, target: Xform) -> Option<()> {
        let [upper, lower, end] = limb;
        let (a, b, c) = (self.world(upper)?, self.world(lower)?, self.world(end)?);
        let (l1, l2) = ((b.pos - a.pos).length(), (c.pos - b.pos).length());
        if l1 < 1e-4 || l2 < 1e-4 {
            return None;
        }
        let was = (c.pos - a.pos).normalize_or_zero();
        let ahead = (target.pos - a.pos).try_normalize().unwrap_or(was);
        // (never quite straight, so that it knows which way to bend again)
        let far = (target.pos - a.pos).length().clamp((l1 - l2).abs() + 1e-3, (l1 + l2) * super::MAX_REACH_FRACTION);
        let swing = Quat::from_rotation_arc(was, ahead);
        let side = |v: Vec3| (v - ahead * v.dot(ahead)).try_normalize();
        let hips = self.world(HIPS)?;
        let facing = body_facing(&hips, self);
        let out = Some(swing * (b.pos - a.pos))
            .filter(|v| (*v - ahead * v.dot(ahead)).length() > 0.02 * l1)
            .and_then(side)
            .or_else(|| side(facing * bend))
            .or_else(|| side(Vec3::NEG_Y))?;
        let along = (l1 * l1 - l2 * l2 + far * far) / (2.0 * far);
        let elbow = a.pos + ahead * along + out * (l1 * l1 - along * along).max(0.0).sqrt();
        let tip = a.pos + ahead * far;
        let turn = |x: &Xform, from: Vec3, to: Vec3, at: Vec3| {
            let q = Quat::from_rotation_arc((swing * from).normalize(), to.normalize()) * swing;
            Xform { pos: at, rot: ortho(Mat3::from_quat(q) * x.rot) }
        };
        self.moved.insert(upper.into(), turn(&a, b.pos - a.pos, elbow - a.pos, a.pos));
        self.moved.insert(lower.into(), turn(&b, c.pos - b.pos, tip - elbow, elbow));
        self.moved.insert(end.into(), Xform { pos: tip, rot: target.rot });
        Some(())
    }

    /// Bone.Transform for everything that moved, from the root out.
    fn transforms(&self) -> Option<Vec<(String, Xform)>> {
        let mut out = Vec::new();
        for name in self.rig.hierarchy_order.iter().filter(|n| self.moved.contains_key(*n)) {
            let bone = *self.rig.bone_map.get(name)?;
            let parent = self.doc.dom.get_by_ref(bone)?.parent();
            let above = match self.doc.dom.get_by_ref(parent).filter(|i| i.class == "Bone") {
                Some(i) => self.world(&i.name)?,
                None => bone_parent_world_cframe(self.doc, bone),
            };
            let rest = cf_mul(&above, &read_cframe(self.doc, bone, "CFrame")?);
            let mut local = cf_mul(&rest.inverse(), &self.moved[name]);
            local.rot = ortho(local.rot);
            // (a limb's bones keep their length to the last bit)
            if name != HIPS {
                local.pos = read_cframe(self.doc, bone, "Transform").map_or(Vec3::ZERO, |t| t.pos);
            }
            out.push((name.clone(), local));
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Which way the body faces, whatever way its bones happen to be turned.
fn body_facing(hips: &Xform, pose: &Pose) -> Mat3 {
    let across = pose.world("thigh_r").zip(pose.world("thigh_l")).map_or(Vec3::X, |(r, l)| r.pos - l.pos);
    let up = pose.world("spine_01").map_or(Vec3::Y, |s| s.pos - hips.pos);
    let x = across.try_normalize().unwrap_or(Vec3::X);
    let z = x.cross(up).try_normalize().unwrap_or(Vec3::Z);
    Mat3::from_cols(x, z.cross(x), z)
}

pub(super) fn solve(doc: &Document, rig: &RigCache, effector: &str, target: Xform, rotate: bool) -> Option<IkSolveResult> {
    let mut pose = Pose { doc, rig, moved: HashMap::new() };
    let target = Xform { pos: target.pos, rot: ortho(target.rot) };
    if let Some((limb, bend)) = LIMBS.iter().find(|(limb, _)| limb[2] == effector) {
        pose.reach(*limb, *bend, target)?;
    } else if effector == HIPS {
        let feet: Vec<Option<Xform>> = FEET.iter().map(|f| pose.world(f)).collect();
        pose.moved.insert(HIPS.into(), target);
        for (foot, planted) in FEET.iter().zip(feet) {
            let (limb, bend) = LIMBS.iter().find(|(limb, _)| limb[2] == *foot)?;
            pose.reach(*limb, *bend, planted?)?;
        }
    } else if rotate {
        let at = pose.world(effector)?.pos;
        pose.moved.insert(effector.into(), Xform { pos: at, rot: target.rot });
    } else {
        let bone = *rig.bone_map.get(effector)?;
        let above = doc.dom.get_by_ref(doc.dom.get_by_ref(bone)?.parent()).filter(|i| i.class == "Bone")?;
        let (parent, here) = (pose.world(&above.name)?, pose.world(effector)?);
        let (from, to) = ((here.pos - parent.pos).try_normalize()?, (target.pos - parent.pos).try_normalize()?);
        let q = Mat3::from_quat(Quat::from_rotation_arc(from, to));
        pose.moved.insert(above.name.clone(), Xform { pos: parent.pos, rot: ortho(q * parent.rot) });
    }
    let actual_effector_world = pose.world(effector)?;
    Some(IkSolveResult { joint_transforms: pose.transforms()?, actual_effector_world })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_editor::rig::{build_rig_cache, preview_ik};
    use rbx_dom_weak::InstanceBuilder;

    fn player() -> (Document, RigCache) {
        let mut doc = Document::new_place();
        let ws = doc.workspace().unwrap();
        let humanoid = InstanceBuilder::new("Humanoid").with_child(InstanceBuilder::new("Animator"));
        let model = renge_engine::player_model::insert(&mut doc.dom, ws, "Player", [200; 3], humanoid);
        let rig = build_rig_cache(&doc, model);
        (doc, rig)
    }

    fn at(doc: &Document, rig: &RigCache, bone: &str) -> Xform {
        bone_transformed_world_cframe(doc, rig.bone_map[bone])
    }

    #[test]
    fn the_player_can_be_posed_and_has_nothing_wrong_with_it() {
        let (_, rig) = player();
        assert!(rig.validation_issues.is_empty(), "{:?}", rig.validation_issues);
        assert_eq!(rig.root_part_name.as_deref(), Some("HumanoidRootPart"));
        assert_eq!(super::super::can_use_ik(&rig), (true, true));
        assert_eq!(rig.rig_type, crate::anim_editor::state::RigTypeKind::Custom);
    }

    #[test]
    fn a_dragged_hand_brings_its_arm() {
        let (mut doc, rig) = player();
        let (shoulder, hand) = (at(&doc, &rig, "upperarm_r"), at(&doc, &rig, "hand_r"));
        let target = Xform { pos: shoulder.pos + Vec3::new(0.3, -0.5, -0.8), rot: hand.rot };
        let solved = solve(&doc, &rig, "hand_r", target, false).unwrap();
        assert!((solved.actual_effector_world.pos - target.pos).length() < 1e-3);
        preview_ik(&mut doc, &rig, &solved.joint_transforms);
        assert!((at(&doc, &rig, "hand_r").pos - target.pos).length() < 2e-3);
        assert!(at(&doc, &rig, "hand_r").rot.abs_diff_eq(hand.rot, 1e-3));
        assert_eq!(at(&doc, &rig, "upperarm_r").pos, shoulder.pos);
        // Out of reach, it points there.
        let far = Xform { pos: shoulder.pos + Vec3::new(0.0, 9.0, 0.0), rot: hand.rot };
        let end = solve(&doc, &rig, "hand_r", far, false).unwrap().actual_effector_world.pos;
        assert!((end - shoulder.pos).normalize().y > 0.999);
    }

    #[test]
    fn the_feet_stay_when_the_hips_go_down() {
        let (mut doc, rig) = player();
        let (hips, foot) = (at(&doc, &rig, HIPS), at(&doc, &rig, "foot_l"));
        let knee = at(&doc, &rig, "calf_l");
        let target = Xform { pos: hips.pos - Vec3::Y * 0.8, rot: hips.rot };
        let solved = solve(&doc, &rig, HIPS, target, false).unwrap();
        preview_ik(&mut doc, &rig, &solved.joint_transforms);
        assert!((at(&doc, &rig, HIPS).pos - target.pos).length() < 1e-3);
        assert!((at(&doc, &rig, "foot_l").pos - foot.pos).length() < 5e-3);
        // Knees bend ahead.
        assert!(at(&doc, &rig, "calf_l").pos.z < knee.pos.z - 0.3);
    }
}
