use super::*;
use crate::fbx_anim::{Bone, Xf};
use glam::{DMat3, DVec3};
use rbx_dom_weak::InstanceBuilder;

/// A human skeleton standing in a T, facing +Z as glTF's do, its bones named
/// and turned as other tools have them.
const BONES: [(&str, Option<usize>, [f64; 3]); 16] = [
    ("mixamorig:Hips", None, [0.0, 1.0, 0.0]),
    ("mixamorig:Spine", Some(0), [0.0, 1.15, 0.0]),
    ("mixamorig:Spine2", Some(1), [0.0, 1.3, 0.0]),
    ("mixamorig:Head", Some(2), [0.0, 1.6, 0.0]),
    ("mixamorig:LeftArm", Some(2), [0.2, 1.45, 0.0]),
    ("mixamorig:LeftForeArm", Some(4), [0.45, 1.45, 0.0]),
    ("mixamorig:LeftHand", Some(5), [0.7, 1.45, 0.0]),
    ("mixamorig:RightArm", Some(2), [-0.2, 1.45, 0.0]),
    ("mixamorig:RightForeArm", Some(7), [-0.45, 1.45, 0.0]),
    ("mixamorig:RightHand", Some(8), [-0.7, 1.45, 0.0]),
    ("mixamorig:LeftUpLeg", Some(0), [0.1, 0.95, 0.0]),
    ("mixamorig:LeftLeg", Some(10), [0.1, 0.5, 0.0]),
    ("mixamorig:LeftFoot", Some(11), [0.1, 0.1, 0.0]),
    ("mixamorig:RightUpLeg", Some(0), [-0.1, 0.95, 0.0]),
    ("mixamorig:RightLeg", Some(13), [-0.1, 0.5, 0.0]),
    ("mixamorig:RightFoot", Some(14), [-0.1, 0.1, 0.0]),
];

/// The skeleton with every bone's axes turned by something else, playing one
/// frame of `turn` (each bone's turn in its own axes).
fn clip(turn: impl Fn(usize) -> DQuat) -> Clip {
    let mut bones: Vec<Bone> = Vec::new();
    for (i, (name, parent, at)) in BONES.iter().enumerate() {
        let k = i as f64;
        let axes = DQuat::from_euler(glam::EulerRot::XYZ, k * 0.7, k * 1.3, k * 0.4);
        let rest = Xf { rot: DMat3::from_quat(axes), pos: DVec3::from_array(*at) };
        let local = match parent {
            Some(p) => {
                let up = bones[*p].rest;
                let back = up.rot.transpose();
                Xf { rot: back * rest.rot, pos: back * (rest.pos - up.pos) }
            }
            None => rest,
        };
        let mut world = Vec::new();
        for frame in 0..2 {
            let turned = if frame == 0 { DQuat::IDENTITY } else { turn(i) };
            let now = Xf { rot: local.rot * DMat3::from_quat(turned), ..local };
            world.push(parent.map_or(now, |p| bones[p].world[frame].mul(now)));
        }
        bones.push(Bone { name: name.to_string(), parent: *parent, poses: vec![Xf::IDENTITY; 2], rest, world });
    }
    Clip { name: "mixamo.com".into(), times: vec![0.0, 1.0], bones, lower_torso_height: None, file_root: false }
}

/// How `name` of a fitted clip is turned in the world, and how it rests.
fn world_turn(clip: &Clip, name: &str, frame: usize) -> (DMat3, DMat3) {
    let ours = &crate::character::library().bones;
    let rest = crate::character::rest_pose();
    let mut at = clip.bones.iter().position(|b| b.name == name);
    let resting = rest[at.unwrap()].rot.as_dmat3();
    let mut turn = DMat3::IDENTITY;
    while let Some(b) = at {
        turn = ours[b].rest.rot.as_dmat3() * clip.bones[b].poses[frame].rot * turn;
        at = clip.bones[b].parent;
    }
    (turn, resting)
}

/// Whatever the bones' own axes, each limb points where the file's does.
#[test]
fn limbs_point_where_the_file_points_them() {
    let clip = clip(|i| DQuat::from_euler(glam::EulerRot::YXZ, (i as f64).sin(), (i as f64 * 2.0).cos(), 0.3));
    let fitted = skeleton_fit::fit(&clip).unwrap();
    let at = |name: &str| {
        crate::character::rest_pose()[crate::character::library().bones.iter().position(|b| b.name == name).unwrap()].pos.as_dvec3()
    };
    for (bone, next, from, to) in [
        ("upperarm_l", "lowerarm_l", 4, 5),
        ("lowerarm_l", "hand_l", 5, 6),
        ("upperarm_r", "lowerarm_r", 7, 8),
        ("lowerarm_r", "hand_r", 8, 9),
        ("thigh_l", "calf_l", 10, 11),
        ("calf_l", "foot_l", 11, 12),
        ("thigh_r", "calf_r", 13, 14),
        ("calf_r", "foot_r", 14, 15),
    ] {
        for frame in 0..2 {
            let along = (clip.bones[to].world[frame].pos - clip.bones[from].world[frame].pos).normalize();
            // (the file faces +Z, characters -Z)
            let want = DVec3::new(-along.x, along.y, -along.z);
            let (turn, rest) = world_turn(&fitted, bone, frame);
            let got = turn * rest.transpose() * (at(next) - at(bone)).normalize();
            assert!((got - want).length() < 1e-5, "{bone} at {frame}: {got} not {want}");
        }
    }
    // At rest the body stands straight.
    for bone in ["pelvis", "spine_02", "spine_03", "head", "foot_l", "ball_r"] {
        let (turn, rest) = world_turn(&fitted, bone, 0);
        assert!((turn - rest).to_cols_array().iter().all(|v| v.abs() < 1e-5), "{bone}");
    }
    for bone in &fitted.bones {
        assert!(bone.poses.iter().all(|p| p.pos.length() < 1e-9), "{} keeps its length", bone.name);
    }
}

/// The hips bob and sway with the clip; the walking itself is the character's.
#[test]
fn a_walk_stays_in_place() {
    let mut c = clip(|_| DQuat::IDENTITY);
    c.times = vec![0.0, 0.5, 1.0];
    for b in &mut c.bones {
        let still = b.world[0];
        // +Z, the way the file faces, and a dip in the middle.
        b.world = [(0.0, 0.0), (1.0, -0.1), (2.0, 0.0)].map(|(z, y)| Xf { pos: still.pos + DVec3::new(0.0, y, z), ..still }).to_vec();
        b.poses = vec![Xf::IDENTITY; 3];
    }
    let fitted = skeleton_fit::fit(&c).unwrap();
    let moved = |frame: usize| {
        let b = fitted.bones.iter().position(|b| b.name == "pelvis").unwrap();
        crate::character::rest_pose()[b].rot.as_dmat3() * fitted.bones[b].poses[frame].pos
    };
    assert!(moved(2).length() < 1e-6, "{}", moved(2));
    let dip = moved(1);
    // (2.3 studs of leg for 0.9 of the file's)
    assert!((dip.y + 0.25).abs() < 0.03 && dip.x.abs() < 1e-6 && dip.z.abs() < 1e-6, "{dip}");
}

/// A file that moves one arm only is still a person's.
#[test]
fn bones_that_keep_still_are_still_a_skeleton() {
    let nodes: Vec<serde_json::Value> = BONES
        .iter()
        .enumerate()
        .map(|(i, (name, parent, at))| {
            let from = parent.map_or([0.0; 3], |p| BONES[p].2);
            let children: Vec<usize> = (0..BONES.len()).filter(|&c| BONES[c].1 == Some(i)).collect();
            serde_json::json!({ "name": name, "translation": [at[0] - from[0], at[1] - from[1], at[2] - from[2]], "children": children })
        })
        .collect();
    // The right arm (index 7) turned from its T to straight up, for a second.
    let up = DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
    let floats = [0.0, 1.0].into_iter().chain([up, up].into_iter().flat_map(|q| q.to_array()));
    let data: Vec<u8> = floats.flat_map(|v| (v as f32).to_le_bytes()).collect();
    let file = serde_json::json!({
        "asset": { "version": "2.0" },
        "nodes": nodes,
        "buffers": [{ "byteLength": data.len(), "uri": "hail.bin" }],
        "bufferViews": [{ "buffer": 0, "byteLength": 8 }, { "buffer": 0, "byteOffset": 8, "byteLength": 32 }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }
        ],
        "animations": [{
            "samplers": [{ "input": 0, "output": 1 }],
            "channels": [{ "sampler": 0, "target": { "node": 7, "path": "rotation" } }]
        }]
    });
    let dir = std::env::temp_dir().join(format!("renge-hail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hail.bin"), &data).unwrap();
    std::fs::write(dir.join("Hail.gltf"), file.to_string()).unwrap();
    let found = import_animations(&dir.join("Hail.gltf")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(found[0].name, "Hail");
    let clip = doc::Document::decode(&assets::generated(&found[0].uri).unwrap()).unwrap();
    let arm = clip.descendants().find(|i| i.name == "upperarm_r").expect("fitted to the player");
    let Some(Variant::CFrame(cf)) = arm.properties.get(&rbx_dom_weak::ustr("CFrame")) else { panic!() };
    // An arm that was straight out is a quarter turn from there.
    let m = cf.orientation;
    let turned = ((m.x.x + m.y.y + m.z.z - 1.0) / 2.0).clamp(-1.0, 1.0).acos();
    assert!((turned - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{cf:?}");
}

/// A nod forward is a nod forward: the head's own front goes down.
#[test]
fn a_nod_goes_the_right_way() {
    let mut c = clip(|_| DQuat::IDENTITY);
    let head = &mut c.bones[3];
    head.world[1].rot = DMat3::from_rotation_x(0.5) * head.rest.rot; // +Z (its front) dips
    let (turn, rest) = world_turn(&skeleton_fit::fit(&c).unwrap(), "head", 1);
    let front = turn * rest.transpose() * DVec3::NEG_Z;
    assert!(front.y < -0.4 && front.z < 0.0, "{front}");
}

#[test]
fn bones_are_known_by_the_names_other_tools_give_them() {
    for (name, want) in [
        ("mixamorig:LeftUpLeg", ("upleg", 1)),
        ("mixamorigRightForeArm", ("forearm", 2)),
        ("DEF-upper_arm.L", ("upperarm", 1)),
        ("upperarm_r", ("upperarm", 2)),
        ("Bip001 R Thigh", ("thigh", 2)),
        ("RightUpperLeg", ("upperleg", 2)),
        ("spine_03", ("spine03", 0)),
        ("Hips", ("hips", 0)),
    ] {
        let (plain, side) = skeleton_fit::plain_name(name);
        assert_eq!((plain.as_str(), side), want, "{name}");
    }
    // Something with other limbs keeps its own bones.
    let mut dog = clip(|_| DQuat::IDENTITY);
    dog.bones.iter_mut().enumerate().for_each(|(i, b)| b.name = format!("dog_{i}"));
    assert!(skeleton_fit::fit(&dog).is_none());
}

/// An animation file becomes an Animation whose clip is found by its address,
/// survives a local save, and is checked when someone else sends it.
#[test]
fn a_clip_travels_with_the_place() {
    let mut file = WeakDom::new(InstanceBuilder::new("DataModel"));
    let clip = InstanceBuilder::new("KeyframeSequence")
        .with_name("Bow")
        .with_child(InstanceBuilder::new("Keyframe").with_property("Time", 0.0f32));
    let r = file.root_ref();
    let r = file.insert(r, clip);
    let mut bytes = Vec::new();
    doc::binary_to_writer(&mut bytes, &file, &[r]).unwrap();

    let found = animations_from_bytes("moves.rengem", &bytes, None).unwrap();
    assert_eq!(found.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Bow"]);
    let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
    let root = dom.root_ref();
    dom.insert(root, InstanceBuilder::new("Animation").with_property("AnimationId", found[0].id()));
    let used = imports_of(&dom);
    assert_eq!(used.len(), 1);
    let (uri, clip) = used[0].clone();

    let mut saved = Vec::new();
    doc::local_to_writer(&dom, dom.root().children(), false, &mut saved).unwrap();
    assets::unregister_generated(&uri);
    doc::Document::decode(&saved).unwrap();
    assert_eq!(assets::generated(&uri).unwrap(), clip);

    assets::unregister_generated(&uri);
    assert!(accept(&uri, b"something else".to_vec()).is_err());
    assert!(accept("renge://elsewhere", clip.to_vec()).is_err());
    assert!(assets::generated(&uri).is_none());
    accept(&uri, clip.to_vec()).unwrap();
    assert_eq!(assets::generated(&uri).unwrap(), clip);
}

#[test]
fn a_material_set_is_found_by_its_file_names() {
    let dir = std::env::temp_dir().join(format!("renge-maps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["Brick_Color.png", "Brick_Normal.png", "Brick_Roughness.jpg", "Wood_Normal.png", "Brick_Metal.txt", "colorado.png"] {
        std::fs::write(dir.join(f), b"x").unwrap();
    }
    let maps = sibling_maps(&dir.join("Brick_Color.png"));
    let mut names: Vec<_> = maps.iter().map(|(k, v)| (*k, v.file_name().unwrap().to_str().unwrap().to_string())).collect();
    names.sort();
    assert_eq!(
        names,
        [
            ("ColorMap", "Brick_Color.png".to_string()),
            ("NormalMap", "Brick_Normal.png".into()),
            ("RoughnessMap", "Brick_Roughness.jpg".into())
        ]
    );
    assert!(sibling_maps(&dir.join("colorado.png")).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
