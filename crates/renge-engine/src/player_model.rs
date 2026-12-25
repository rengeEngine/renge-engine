//! The player's body: one mesh skinned to a skeleton of Bones (renge-core's
//! character.rs), which animations turn. Around the bones sit plain parts
//! that nobody sees: what rays, touches and tools find, under the names
//! scripts look for (Head, Torso, RightHand, …).
//!
//! Everything hangs from the HumanoidRootPart by RigidConstraints. One that
//! holds a part to a Bone keeps it there while the bone moves (rig.rs), so a
//! game can hang a hat or a sword on any bone the same way.

use std::sync::LazyLock;

use glam::{Mat3, Vec3};
use rbx_dom_weak::types::{CFrame, Color3uint8, Content, ContentId, Enum, Ref, Variant, Vector3};
use rbx_dom_weak::{InstanceBuilder, WeakDom};

use crate::ltypes::{cf_inv, cf_mul};
use renge_core::character;
use renge_core::doc::Document;
use renge_core::math::Xform;
use renge_core::mech;

/// The visible part's name.
pub const BODY: &str = "Body";

/// A part around a bone, in studs, as the skeleton rests: arms straight out.
struct Shape {
    name: &'static str,
    bone: &'static str,
    centre: [f32; 3],
    /// Along the limb is Y, as if the arms hung down.
    size: [f32; 3],
    /// Which way the arm points: 1 right, -1 left, 0 not an arm.
    arm: f32,
}

const fn shape(name: &'static str, bone: &'static str, centre: [f32; 3], size: [f32; 3], arm: f32) -> Shape {
    Shape { name, bone, centre, size, arm }
}

const SHAPES: [Shape; 14] = [
    shape("Head", "head", [0.0, 4.72, 0.0], [0.8, 0.85, 0.8], 0.0),
    shape("Torso", "spine_02", [0.0, 3.42, 0.0], [1.1, 1.7, 0.8], 0.0),
    shape("LeftUpperArm", "upperarm_l", [-0.93, 4.03, 0.19], [0.45, 0.8, 0.45], -1.0),
    shape("LeftLowerArm", "lowerarm_l", [-1.69, 4.02, 0.19], [0.4, 0.75, 0.4], -1.0),
    shape("LeftHand", "hand_l", [-2.27, 4.0, 0.19], [0.3, 0.45, 0.4], -1.0),
    shape("RightUpperArm", "upperarm_r", [0.93, 4.03, 0.19], [0.45, 0.8, 0.45], 1.0),
    shape("RightLowerArm", "lowerarm_r", [1.69, 4.02, 0.19], [0.4, 0.75, 0.4], 1.0),
    shape("RightHand", "hand_r", [2.27, 4.0, 0.19], [0.3, 0.45, 0.4], 1.0),
    shape("LeftUpperLeg", "thigh_l", [-0.25, 2.05, 0.0], [0.5, 1.15, 0.5], 0.0),
    shape("LeftLowerLeg", "calf_l", [-0.25, 0.9, 0.05], [0.42, 1.2, 0.45], 0.0),
    shape("LeftFoot", "foot_l", [-0.27, 0.15, -0.15], [0.4, 0.3, 0.85], 0.0),
    shape("RightUpperLeg", "thigh_r", [0.25, 2.05, 0.0], [0.5, 1.15, 0.5], 0.0),
    shape("RightLowerLeg", "calf_r", [0.25, 0.9, 0.05], [0.42, 1.2, 0.45], 0.0),
    shape("RightFoot", "foot_r", [0.27, 0.15, -0.15], [0.4, 0.3, 0.85], 0.0),
];

/// Where hats, cloaks and tools go: (part, name, from the part's centre).
const ATTACHMENTS: &[(&str, &str, [f32; 3])] = &[
    ("Head", "HatAttachment", [0.0, 0.4, 0.0]),
    ("Head", "HairAttachment", [0.0, 0.4, 0.0]),
    ("Head", "FaceFrontAttachment", [0.0, 0.0, -0.33]),
    ("Head", "FaceCenterAttachment", [0.0, 0.0, 0.0]),
    ("Torso", "NeckAttachment", [0.0, 0.8, 0.0]),
    ("Torso", "BodyFrontAttachment", [0.0, 0.35, -0.35]),
    ("Torso", "BodyBackAttachment", [0.0, 0.35, 0.4]),
    ("Torso", "LeftCollarAttachment", [-0.45, 0.75, 0.0]),
    ("Torso", "RightCollarAttachment", [0.45, 0.75, 0.0]),
    ("Torso", "WaistFrontAttachment", [0.0, -0.75, -0.32]),
    ("Torso", "WaistBackAttachment", [0.0, -0.75, 0.32]),
    ("Torso", "WaistCenterAttachment", [0.0, -0.75, 0.0]),
    ("LeftUpperArm", "LeftShoulderAttachment", [0.0, 0.4, 0.0]),
    ("RightUpperArm", "RightShoulderAttachment", [0.0, 0.4, 0.0]),
    ("LeftHand", "LeftGripAttachment", [0.1, -0.12, 0.0]),
    ("RightHand", "RightGripAttachment", [-0.1, -0.12, 0.0]),
    ("LeftFoot", "LeftFootAttachment", [0.0, -0.15, 0.0]),
    ("RightFoot", "RightFootAttachment", [0.0, -0.15, 0.0]),
];

/// The body's box at rest: its centre above the feet, and its size.
fn body_box() -> (Vec3, Vec3) {
    static BOX: LazyLock<(Vec3, Vec3)> = LazyLock::new(|| {
        let bytes = renge_core::assets::generated(character::BODY).expect("the built-in body");
        let mesh = renge_core::mesh::parse(&bytes).expect("the built-in body is a mesh");
        ((mesh.min + mesh.max) * 0.5, mesh.max - mesh.min)
    });
    *BOX
}

/// Whether `model` is a character of this kind, standing or fallen.
pub fn is_player_model(doc: &Document, model: Ref) -> bool {
    doc.child_named(model, BODY).and_then(|b| doc.child_named(b, "root")).is_some_and(|r| doc.class_of(r).is_some_and(|c| c == "Bone"))
}

/// A dead player stays in one piece and plays its fall: the root reaches down
/// to the ground to stand on, kept upright, and nothing else is in the way.
/// Returns the parts whose Size and CanCollide changed, and what was added.
pub fn lay_to_rest(doc: &mut Document, model: Ref) -> Option<(Vec<Ref>, Ref)> {
    let root = doc.child_named(model, "HumanoidRootPart")?;
    let attachment = doc.child_named(root, "RootAttachment")?;
    let height = crate::rig::root_height(doc, model) * 2.0;
    let parts: Vec<Ref> = doc
        .dom
        .get_by_ref(model)?
        .children()
        .iter()
        .copied()
        .filter(|c| doc.class_of(*c).is_some_and(|k| renge_core::doc::is_a(&k, "BasePart")))
        .collect();
    let (size, collide) = (rbx_dom_weak::ustr("Size"), rbx_dom_weak::ustr("CanCollide"));
    for &part in &parts {
        let Some(i) = doc.dom.get_by_ref_mut(part) else { continue };
        i.properties.insert(collide, Variant::Bool(part == root));
        if part == root {
            if let Some(Variant::Vector3(s)) = i.properties.get(&size).cloned() {
                i.properties.insert(size, Variant::Vector3(Vector3::new(s.x, height.max(s.y), s.z)));
            }
            doc.mark_prop(part, size);
        }
        doc.mark_prop(part, collide);
    }
    let upright = doc.dom.insert(
        root,
        InstanceBuilder::new("AlignOrientation")
            .with_name("Upright")
            .with_property("Mode", Enum::from_u32(0))
            .with_property("Attachment0", Variant::Ref(attachment))
            .with_property("RigidityEnabled", true)
            .with_property(
                "CFrame",
                match doc.prop(root, "CFrame") {
                    Some(Variant::CFrame(c)) => {
                        let ahead = Xform::from_cframe(&c).rot * Vec3::NEG_Z;
                        let rot = Mat3::from_rotation_y((-ahead.x).atan2(-ahead.z));
                        Variant::CFrame(Xform { pos: Vec3::ZERO, rot }.to_cframe())
                    }
                    _ => Variant::CFrame(CFrame::identity()),
                },
            ),
    );
    doc.mark_tree(upright);
    Some((parts, upright))
}

fn at(pos: Vec3) -> CFrame {
    Xform { pos, rot: Mat3::IDENTITY }.to_cframe()
}

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn attachment(name: &str, id: Ref, frame: CFrame) -> InstanceBuilder {
    InstanceBuilder::new("Attachment").with_referent(id).with_name(name).with_property("CFrame", frame)
}

/// Keeps the part of `b` where `a` is.
fn hold(name: &str, a: Ref, b: Ref) -> InstanceBuilder {
    InstanceBuilder::new("RigidConstraint")
        .with_name(name)
        .with_property("Attachment0", Variant::Ref(a))
        .with_property("Attachment1", Variant::Ref(b))
}

/// Adds a player under `parent`, arms out, its feet at the origin.
/// `humanoid` brings the walk speed, jump and children it is to have.
pub fn insert(dom: &mut WeakDom, parent: Ref, name: &str, color: [u8; 3], humanoid: InstanceBuilder) -> Ref {
    let bones = &character::library().bones;
    let rest = character::rest_pose();
    let ids: Vec<Ref> = bones.iter().map(|_| rbx_dom_weak::new_ref()).collect();
    let root_size = Vec3::new(2.0, 2.0, 1.0);
    let root_height = mech::PLAYER_HIP_HEIGHT + root_size.y * 0.5;
    let (centre, size) = body_box();

    let (feet, body_feet, root) = (rbx_dom_weak::new_ref(), rbx_dom_weak::new_ref(), rbx_dom_weak::new_ref());
    let plain = |name: &str, size: Vec3, frame: CFrame| {
        InstanceBuilder::new("Part")
            .with_name(name)
            .with_property("Size", vector(size))
            .with_property("CFrame", frame)
            .with_property("Transparency", 1.0f32)
            .with_property("Anchored", false)
            .with_property("CanCollide", matches!(name, "HumanoidRootPart" | "Head" | "Torso"))
            .with_property("Material", Enum::from_u32(272))
            .with_property("TopSurface", Enum::from_u32(0))
            .with_property("BottomSurface", Enum::from_u32(0))
    };

    // The skeleton, from its tips up: a builder takes its children with it.
    let mut made: Vec<Option<InstanceBuilder>> = bones
        .iter()
        .zip(&ids)
        .map(|(bone, id)| {
            let mut frame = bone.rest;
            if bone.parent.is_none() {
                frame.pos -= centre;
            }
            Some(InstanceBuilder::new("Bone").with_referent(*id).with_name(bone.name.clone()).with_property("CFrame", frame.to_cframe()))
        })
        .collect();
    let mut body = InstanceBuilder::new("MeshPart")
        .with_name(BODY)
        .with_property("MeshId", ContentId::from(character::BODY))
        .with_property("MeshContent", Content::from_uri(character::BODY))
        .with_property("Size", vector(size))
        .with_property("InitialSize", vector(size))
        .with_property("MeshSize", vector(size))
        .with_property("CFrame", at(centre))
        .with_property("Color", Color3uint8::new(color[0], color[1], color[2]))
        .with_property("Material", Enum::from_u32(272))
        .with_property("Anchored", false)
        .with_property("CanCollide", false)
        // (its box is as wide as the arms reach: the parts around the bones
        // are what a ray or a touch should find)
        .with_property("CanQuery", false)
        .with_property("CanTouch", false)
        .with_property("Massless", true)
        .with_property("CollisionFidelity", Enum::from_u32(2))
        .with_child(attachment("FeetAttachment", body_feet, at(-centre)));
    for i in (0..bones.len()).rev() {
        let bone = made[i].take().expect("each bone once");
        match bones[i].parent {
            Some(p) => made[p].as_mut().expect("parents come first").add_child(bone),
            None => body.add_child(bone),
        }
    }

    let mut model = InstanceBuilder::new("Model")
        .with_name(name)
        .with_property("PrimaryPart", Variant::Ref(root))
        .with_child(
            humanoid
                .with_property("HipHeight", mech::PLAYER_HIP_HEIGHT)
                // (for scripts from before: measured from the root's bottom)
                .with_property("RigType", Enum::from_u32(1)),
        )
        .with_child(
            plain("HumanoidRootPart", root_size, at(Vec3::Y * root_height))
                .with_referent(root)
                .with_child(attachment("RootAttachment", rbx_dom_weak::new_ref(), at(Vec3::ZERO)))
                .with_child(attachment("SeatAttachment", rbx_dom_weak::new_ref(), at(Vec3::from(mech::PLAYER_SEAT))))
                .with_child(attachment("FeetAttachment", feet, at(Vec3::NEG_Y * root_height))),
        )
        .with_child(body.with_child(hold("Root", feet, body_feet)));
    for s in &SHAPES {
        let bone = bones.iter().position(|b| b.name == s.bone).expect("a bone of the skeleton");
        // How the part stands when the arm is out instead of hanging.
        let frame = Xform { pos: Vec3::from(s.centre), rot: Mat3::from_rotation_z(s.arm * std::f32::consts::FRAC_PI_2) };
        let joint = rbx_dom_weak::new_ref();
        let mut part = plain(s.name, Vec3::from(s.size), frame.to_cframe())
            .with_child(attachment("BoneAttachment", joint, cf_mul(&cf_inv(&frame), &rest[bone]).to_cframe()))
            .with_child(hold("BoneConstraint", ids[bone], joint));
        for (_, name, offset) in ATTACHMENTS.iter().filter(|(of, _, _)| *of == s.name) {
            // (a held tool points ahead of a bent arm)
            let rot = if name.ends_with("GripAttachment") {
                Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            } else {
                Mat3::IDENTITY
            };
            let frame = Xform { pos: Vec3::from(*offset), rot };
            part.add_child(attachment(name, rbx_dom_weak::new_ref(), frame.to_cframe()));
        }
        model.add_child(part);
    }
    dom.insert(parent, model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{self, Rig};
    use renge_render::scene::{vec3_of, xform_of};
    use std::collections::HashMap;

    fn made() -> (Document, Ref) {
        let mut d = Document::empty();
        let root = d.dom.root_ref();
        let ws = d.dom.insert(root, InstanceBuilder::new("Workspace"));
        let m = insert(&mut d.dom, ws, "P", mech::PLAYER_COLOR, InstanceBuilder::new("Humanoid"));
        (d, m)
    }

    fn bone(d: &Document, m: Ref, name: &str) -> Ref {
        d.dom.descendants_of(m).find(|i| i.class == "Bone" && i.name == name).unwrap().referent()
    }

    #[test]
    fn at_rest_every_part_is_where_it_was_made() {
        let (d, m) = made();
        assert_eq!(rig::type_by_parts(&d, m), rig::RigType::Skinned);
        assert_eq!(rig::root_height(&d, m), 3.0);
        let rig = Rig::read(&d, m);
        let root = xform_of(&d, rig.root).unwrap();
        let pose = rig.solve(root, &HashMap::new());
        // The root, the body and the fourteen shapes: no bones among them.
        assert_eq!(pose.len(), 16);
        for (part, x) in pose {
            let there = xform_of(&d, part).unwrap();
            let name = &d.dom.get_by_ref(part).unwrap().name;
            assert!((x.pos - there.pos).length() < 1e-3, "{name}: {:?} {:?}", x.pos, there.pos);
            assert!(x.rot.abs_diff_eq(there.rot, 1e-3), "{name}");
        }
        // They fill the box the mesh is drawn in, feet on the ground.
        let foot = d.child_named(m, "RightFoot").unwrap();
        let (x, s) = (xform_of(&d, foot).unwrap(), vec3_of(d.prop(foot, "Size")).unwrap());
        assert!((x.pos.y - s.y * 0.5).abs() < 1e-3);
    }

    #[test]
    fn a_turned_bone_takes_its_parts_and_whats_held_to_it() {
        let (mut d, m) = made();
        // A game's own sword on the right hand's bone.
        let hand = bone(&d, m, "hand_r");
        let grip = d.dom.insert(hand, attachment("Grip", rbx_dom_weak::new_ref(), at(Vec3::ZERO)));
        let end = rbx_dom_weak::new_ref();
        let sword = d.dom.insert(
            m,
            InstanceBuilder::new("Part").with_name("Sword").with_child(attachment("Hilt", end, at(Vec3::Y))),
        );
        d.dom.insert(sword, hold("Held", grip, end));
        let rig = Rig::read(&d, m);
        let root = xform_of(&d, rig.root).unwrap();
        // The arm down: the shoulder's bone turned a quarter about the way ahead.
        let upper = bone(&d, m, "upperarm_r");
        let rest = character::rest_pose()[character::library().bones.iter().position(|b| b.name == "upperarm_r").unwrap()];
        let down = Mat3::from_rotation_z(-std::f32::consts::FRAC_PI_2);
        let turn = Xform { pos: Vec3::ZERO, rot: rest.rot.transpose() * down * rest.rot };
        let pose: HashMap<Ref, Xform> = rig.solve(root, &HashMap::from([(upper, turn)])).into_iter().collect();
        let part = |name: &str| pose[&d.child_named(m, name).unwrap()];
        let (shoulder, hand, sword) = (rest.pos, part("RightHand"), part("Sword"));
        assert!((hand.pos - (shoulder + Vec3::new(-0.03, -1.73, 0.0))).length() < 0.05, "{:?} {shoulder:?}", hand.pos);
        // (down the arm is the hand's -Y, as on a body with its arms hanging)
        assert!(hand.rot.abs_diff_eq(Mat3::IDENTITY, 1e-3), "{:?}", hand.rot);
        assert!((sword.pos - hand.pos).length() < 1.5, "{:?} {:?}", sword.pos, hand.pos);
        assert!(!pose.contains_key(&upper), "a bone has no place of its own to write");
        // Moved bones and new holds are seen as another rig.
        let key = rig::joints_key(&d, m);
        d.dom.destroy(sword_hold(&d, m));
        assert_ne!(key, rig::joints_key(&d, m));
    }

    fn sword_hold(d: &Document, m: Ref) -> Ref {
        d.dom.descendants_of(m).find(|i| i.name == "Held").unwrap().referent()
    }

    #[test]
    fn the_dead_stay_whole_and_reach_the_ground() {
        let (mut d, m) = made();
        let whole = Rig::read(&d, m).joints.len();
        let (parts, upright) = lay_to_rest(&mut d, m).unwrap();
        assert_eq!(parts.len(), 16);
        let root = d.child_named(m, "HumanoidRootPart").unwrap();
        assert_eq!(vec3_of(d.prop(root, "Size")).unwrap().y, 6.0);
        assert!(parts.iter().all(|p| d.prop(*p, "CanCollide") == Some(Variant::Bool(*p == root))));
        assert!(d.dom.get_by_ref(upright).is_some());
        assert_eq!(Rig::read(&d, m).joints.len(), whole);
    }
}
