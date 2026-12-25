//! Fits an animation made for somebody else's human skeleton (Mixamo's,
//! Blender's Rigify, Unreal's, 3ds Max bipeds and the like) to the player's
//! (character.rs).
//!
//! Rest poses differ (arms straight out, or slanting down), and so do the
//! axes bones and files use. So each bone of the player takes its
//! counterpart's turn in the world since rest, on top of the turn that brings
//! the player's resting limb to where the file's rests. Bones without a
//! counterpart go along with the one above them.

use glam::{DMat3, DQuat, DVec3};

use crate::character;
use crate::fbx_anim::{Bone, Clip, Xf};

/// What other tools call a bone, without the side it is on.
const NAMES: &[(&str, &[&str])] = &[
    ("pelvis", &["hips", "pelvis", "hip", "lowertorso"]),
    ("neck_01", &["neck", "neck01", "neck1", "spine004"]),
    ("head", &["head", "spine006"]),
    ("upperarm", &["upperarm", "arm", "uparm", "shoulder"]),
    ("lowerarm", &["lowerarm", "forearm", "elbow"]),
    ("hand", &["hand", "wrist"]),
    ("clavicle", &["clavicle", "collarbone", "collar", "shoulder"]),
    ("thigh", &["upperleg", "upleg", "thigh", "hip"]),
    ("calf", &["lowerleg", "leg", "shin", "calf", "knee"]),
    ("foot", &["foot", "ankle"]),
    ("ball", &["ball", "toebase", "toe", "toes"]),
];

/// The player's fingers, and other words for them.
const FINGERS: &[(&str, &[&str])] = &[
    ("thumb", &["thumb"]),
    ("index", &["index", "findex", "point"]),
    ("middle", &["middle", "fmiddle", "mid"]),
    ("ring", &["ring", "fring"]),
    ("pinky", &["pinky", "fpinky", "little"]),
];

/// Without these it isn't a person.
const NEEDED: &[&str] = &[
    "upperarm_l", "lowerarm_l", "upperarm_r", "lowerarm_r", "thigh_l", "calf_l", "thigh_r", "calf_r",
];

/// A clip that carries the hips further than this over the ground, in studs,
/// is a walk or a roll: the character does the travelling, not the clip.
const TRAVELS: f64 = 2.5;

/// A bone's name without its rig's prefix, and the side it is on: 1 left,
/// 2 right.
pub(crate) fn plain_name(name: &str) -> (String, u8) {
    let name = name.rsplit([':', '|']).next().unwrap_or(name);
    let mut words: Vec<String> = Vec::new();
    let mut previous = ' ';
    for c in name.chars() {
        if !c.is_alphanumeric() {
            words.push(String::new());
        } else {
            if words.is_empty() || (c.is_uppercase() && previous.is_lowercase()) {
                words.push(String::new());
            }
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
        previous = c;
    }
    let mut side = 0;
    // (Blender deform bones, 3ds Max bipeds and Mixamo without its colon)
    words.retain(|w| !w.is_empty() && !matches!(w.as_str(), "def" | "bip" | "bip01" | "bip001" | "b" | "jnt" | "bone"));
    words.retain(|w| {
        let of = match w.as_str() {
            "left" | "l" => 1,
            "right" | "r" => 2,
            _ => return true,
        };
        side = of;
        false
    });
    let mut joined = words.concat();
    if let Some(rest) = joined.strip_prefix("mixamorig") {
        joined = rest.trim_start_matches(|c: char| c.is_ascii_digit()).to_string();
    }
    for (word, of) in [("left", 1), ("right", 2)] {
        if side == 0 {
            if let Some(rest) = joined.strip_prefix(word).or_else(|| joined.strip_suffix(word)) {
                (joined, side) = (rest.to_string(), of);
            }
        }
    }
    (joined, side)
}

fn is_spine(plain: &str) -> bool {
    plain.starts_with("spine") || matches!(plain, "chest" | "upperchest" | "torso" | "uppertorso" | "abdomen" | "waist")
}

/// For each of the player's bones, the file's, if it is a human skeleton.
fn match_bones(theirs: &[Bone]) -> Option<Vec<Option<usize>>> {
    let ours = &character::library().bones;
    let names: Vec<(String, u8)> = theirs.iter().map(|b| plain_name(&b.name)).collect();
    let mut found: Vec<Option<usize>> = vec![None; ours.len()];
    let mut taken = vec![false; theirs.len()];
    let index = |name: &str| ours.iter().position(|b| b.name == name);
    let mut take = |bone: &str, side: u8, aliases: Vec<String>| {
        let Some(bone) = index(bone) else { return };
        let hit = aliases.into_iter().find_map(|a| (0..names.len()).find(|&i| !taken[i] && names[i].0 == a && names[i].1 == side));
        if let Some(hit) = hit {
            taken[hit] = true;
            found[bone] = Some(hit);
        }
    };
    for (bone, aliases) in NAMES {
        if index(bone).is_some() {
            take(bone, 0, aliases.iter().map(|a| a.to_string()).collect());
            continue;
        }
        for (side, tail) in [(1, "l"), (2, "r")] {
            take(&format!("{bone}_{tail}"), side, aliases.iter().map(|a| a.to_string()).collect());
        }
    }
    for (finger, words) in FINGERS {
        for (side, tail) in [(1, "l"), (2, "r")] {
            for n in 1..=3 {
                let names = words.iter().flat_map(|w| [format!("{w}0{n}"), format!("hand{w}{n}"), format!("{w}{n}")]).collect();
                take(&format!("{finger}_0{n}_{tail}"), side, names);
            }
        }
    }
    // However many bones a spine has, its ends are the ends.
    let mut spine: Vec<usize> = (0..names.len()).filter(|&i| !taken[i] && names[i].1 == 0 && is_spine(&names[i].0)).collect();
    if found[index("head")?].is_some_and(|h| names[h].0 == "spine006") {
        spine.retain(|&i| names[i].0 != "spine005");
    }
    let pelvis = index("pelvis")?;
    if found[pelvis].is_none() && spine.len() > 1 {
        // (Rigify's hips are the first of its spine)
        found[pelvis] = Some(spine.remove(0));
    }
    if let (Some(&first), Some(&last)) = (spine.first(), spine.last()) {
        found[index("spine_03")?] = Some(last);
        if spine.len() > 1 {
            found[index("spine_01")?] = Some(first);
        }
        if spine.len() > 2 {
            found[index("spine_02")?] = Some(spine[spine.len() / 2]);
        }
    }
    let whole = found[pelvis].is_some() && NEEDED.iter().all(|n| index(n).is_some_and(|i| found[i].is_some()));
    whole.then_some(found)
}

/// Where a limb's own direction is taken from: the next bone down it.
fn next_of(name: &str) -> Option<String> {
    let (stem, side) = name.rsplit_once('_')?;
    let next = match stem {
        "upperarm" => "lowerarm".to_string(),
        "lowerarm" => "hand".into(),
        "hand" => "middle_01".into(),
        "thigh" => "calf".into(),
        "calf" => "foot".into(),
        finger => {
            let (finger, n) = finger.rsplit_once("_0")?;
            format!("{finger}_0{}", n.parse::<u8>().ok()? + 1)
        }
    };
    Some(format!("{next}_{side}"))
}

/// The clip on the player's bones, or None when its skeleton isn't a human
/// one.
pub fn fit(clip: &Clip) -> Option<Clip> {
    let ours = &character::library().bones;
    let rest: Vec<Xf> = character::rest_pose()
        .iter()
        .map(|x| Xf { rot: x.rot.as_dmat3(), pos: x.pos.as_dvec3() })
        .collect();
    let found = match_bones(&clip.bones)?;
    let index = |name: &str| ours.iter().position(|b| b.name == name);
    let theirs = |name: &str| found[index(name)?].map(|b| clip.bones[b].rest.pos);
    // The person's own axes, from how the skeleton stands: right, up, back.
    let hips = (theirs("thigh_l")? + theirs("thigh_r")?) * 0.5;
    let shoulders = (theirs("upperarm_l")? + theirs("upperarm_r")?) * 0.5;
    let up = (shoulders - hips).try_normalize()?;
    let across = theirs("thigh_r")? - theirs("thigh_l")?;
    let right = (across - up * across.dot(up)).try_normalize()?;
    let to_ours = DMat3::from_cols(right, up, right.cross(up)).transpose();

    // From our resting limb to theirs.
    let mut lean = vec![DMat3::IDENTITY; ours.len()];
    for (i, bone) in ours.iter().enumerate() {
        let Some(next) = next_of(&bone.name) else {
            // (the last of a finger goes on from the one before)
            if bone.name.ends_with("_03_l") || bone.name.ends_with("_03_r") {
                lean[i] = bone.parent.map_or(DMat3::IDENTITY, |p| lean[p]);
            }
            continue;
        };
        let here = index(&next).and_then(|n| (rest[n].pos - rest[i].pos).try_normalize());
        let there = theirs(&bone.name)
            .zip(theirs(&next))
            .and_then(|(from, to)| (to_ours * (to - from)).try_normalize());
        lean[i] = match here.zip(there) {
            Some((here, there)) => DMat3::from_quat(DQuat::from_rotation_arc(here, there)),
            None => bone.parent.map_or(DMat3::IDENTITY, |p| lean[p]),
        };
    }

    let pelvis = index("pelvis")?;
    let hip_bone = &clip.bones[found[pelvis]?];
    let ground = ["foot_l", "foot_r", "ball_l", "ball_r", "calf_l", "calf_r"]
        .into_iter()
        .filter_map(theirs)
        .map(|p| (to_ours * p).y)
        .fold(f64::INFINITY, f64::min);
    let our_ground = if theirs("ball_l").is_some() { "ball_l" } else { "foot_l" };
    let their_height = (to_ours * hip_bone.rest.pos).y - ground;
    let our_height = rest[pelvis].pos.y - rest[index(our_ground)?].pos.y;
    let scale = if their_height > 1e-6 { our_height / their_height } else { 0.0 };

    let frames = clip.times.len();
    let mut hips: Vec<DVec3> = (0..frames)
        .map(|f| hip_bone.world.get(f).map_or(DVec3::ZERO, |now| to_ours * (now.pos - hip_bone.rest.pos) * scale))
        .collect();
    let first = *hips.first()?;
    let travel = (*hips.last()? - first) * DVec3::new(1.0, 0.0, 1.0);
    let travels = travel.length() > TRAVELS;
    let length = (clip.times.last()? - clip.times.first()?).max(1e-6);
    for (h, t) in hips.iter_mut().zip(&clip.times) {
        *h -= first * DVec3::new(1.0, 0.0, 1.0);
        if travels {
            *h -= travel * ((t - clip.times[0]) / length);
        }
    }

    let mut bones: Vec<Bone> = ours
        .iter()
        .map(|b| Bone { name: b.name.clone(), parent: b.parent, poses: Vec::with_capacity(frames), rest: Xf::IDENTITY, world: Vec::new() })
        .collect();
    let mut turned = vec![DMat3::IDENTITY; ours.len()];
    for frame in 0..frames {
        for (i, bone) in ours.iter().enumerate() {
            let above = bone.parent.map_or(DMat3::IDENTITY, |p| turned[p]);
            turned[i] = match found[i].and_then(|b| Some((&clip.bones[b], clip.bones[b].world.get(frame)?))) {
                Some((b, now)) => to_ours * now.rot * b.rest.rot.transpose() * to_ours.transpose() * lean[i],
                None => above,
            };
            // (where it would be, had only the bones above it turned)
            let resting = above * rest[i].rot;
            let pos = if i == pelvis { resting.transpose() * hips[frame] } else { DVec3::ZERO };
            bones[i].poses.push(Xf { rot: resting.transpose() * turned[i] * rest[i].rot, pos });
        }
    }
    Some(Clip { bones, ..clip.clone() })
}
