//! A project's own assets: animations made anywhere, brought onto renge's
//! characters, and the bookkeeping that takes imported files along with the
//! document.
//!
//! An imported file lives under `renge://import/<its hash>/<name>`
//! (asset_import.rs). The address stands for the exact bytes, a local save
//! carries them, and a session sends them to whoever joins.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glam::DQuat;
use rbx_dom_weak::types::{ContentId, Enum, Ref, Variant};
use rbx_dom_weak::WeakDom;

use crate::asset_import::{self, IMPORT_PREFIX};
use crate::fbx_anim::Clip;
use crate::{assets, doc, skeleton_fit};

/// Files that can hold an animation.
pub const ANIMATION_EXTENSIONS: &[&str] = &["fbx", "glb", "gltf", "rengem", "rengemx", "rbxm", "rbxmx"];

/// Registers `bytes` and gives the address that stands for them.
pub fn register(name: &str, bytes: Vec<u8>) -> String {
    asset_import::register_uri(name, bytes)
}

/// The import address in a property, if it holds one.
pub fn import_uri(value: &Variant) -> Option<&str> {
    asset_import::imported_uri(value)
}

/// Every imported file `dom` uses, each once.
pub fn imports_of(dom: &WeakDom) -> Vec<(String, Arc<Vec<u8>>)> {
    let mut seen = HashSet::new();
    dom.descendants()
        .flat_map(|i| i.properties.values())
        .filter_map(import_uri)
        .filter(|uri| seen.insert(uri.to_string()))
        .filter_map(|uri| Some((uri.to_string(), assets::generated(uri)?)))
        .collect()
}

/// Takes a file someone else sent. Its address says what it must hash to, so
/// nobody can put other contents behind an address in use.
pub fn accept(uri: &str, bytes: Vec<u8>) -> Result<(), String> {
    let digest = uri
        .strip_prefix(IMPORT_PREFIX)
        .and_then(|rest| rest.split_once('/'))
        .and_then(|(digest, _)| blake3::Hash::from_hex(digest).ok())
        .ok_or("Invalid asset address")?;
    if blake3::hash(&bytes) != digest {
        return Err("An asset arrived damaged".into());
    }
    assets::register_generated(uri, bytes);
    Ok(())
}

// ---------------------------------------------------------------- animations

/// An animation of this project: what an Animation's AnimationId says to play
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Animation {
    pub name: String,
    pub uri: String,
}

impl Animation {
    /// From an encoded clip (.rengem).
    pub fn new(name: &str, clip: Vec<u8>) -> Self {
        Self { name: name.to_string(), uri: register("animation.rengem", clip) }
    }

    /// The clip `clip` of `dom`.
    fn of(dom: &WeakDom, clip: Ref, name: &str) -> Result<Self, String> {
        let mut bytes = Vec::new();
        doc::binary_to_writer(&mut bytes, dom, &[clip]).map_err(|e| e.to_string())?;
        Ok(Self::new(name, bytes))
    }

    pub fn id(&self) -> Variant {
        Variant::ContentId(ContentId::from(self.uri.clone()))
    }
}

/// Reads the animations of a file. A human skeleton (Mixamo's, Blender's Rigify, Unreal's names and the like) is
/// fitted to the player's (skeleton_fit.rs); any other keeps its own bones, for the model it came with.
pub fn import_animations(path: &Path) -> Result<Vec<Animation>, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("Animation").to_string();
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    animations_from_bytes(&name, &bytes, path.parent())
}

pub fn animations_from_bytes(name: &str, bytes: &[u8], base_dir: Option<&Path>) -> Result<Vec<Animation>, String> {
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("Animation").to_string();
    let ext = crate::file_types::ext(Path::new(name));
    let mut out = Vec::new();
    if matches!(ext.as_str(), "rengem" | "rengemx") {
        let file = doc::Document::decode(bytes)?;
        for clip in file.descendants().filter(|i| is_clip(i.class.as_str())) {
            out.push(Animation::of(&file, clip.referent(), &clip.name)?);
        }
    } else {
        let read = |whole| match ext.as_str() {
            "fbx" if whole => crate::fbx_anim::read_whole(bytes).map(|clip| vec![clip]),
            "fbx" => crate::fbx_anim::read(bytes, true).map(|clip| vec![clip]),
            _ => asset_import::gltf_clips(&stem, bytes, base_dir, whole),
        };
        let clips = read(false)?;
        // (files leave out bones that keep still, which say as much of whose
        // skeleton it is and how it stands)
        let skeletons = read(true)?;
        let many = clips.len() > 1;
        for (clip, skeleton) in clips.iter().zip(&skeletons).filter(|(c, _)| !c.bones.is_empty() && !c.times.is_empty()) {
            let fitted = skeleton_fit::fit(skeleton);
            let clip = fitted.as_ref().unwrap_or(clip);
            // (Mixamo calls every clip "mixamo.com": the file's name says more)
            let title = if many && !clip.name.is_empty() { clip.name.clone() } else { stem.clone() };
            let mut dom = asset_import::build_keyframe_sequence_dom(&title, clip)?;
            let sequence = dom.root().children()[0];
            let props = &mut dom.get_by_ref_mut(sequence).unwrap().properties;
            props.insert("Loop".into(), Variant::Bool(loops(clip)));
            // Above the character's own walking and idling.
            props.insert("Priority".into(), Variant::Enum(Enum::from_u32(2)));
            out.push(Animation::of(&dom, sequence, &title)?);
        }
    }
    if out.is_empty() {
        return Err(format!("{name}: no animations in this file"));
    }
    Ok(out)
}

fn is_clip(class: &str) -> bool {
    matches!(class, "KeyframeSequence" | "CurveAnimation")
}

/// Whether the clip ends in the pose it starts in.
fn loops(clip: &Clip) -> bool {
    clip.times.len() > 2
        && clip.bones.iter().all(|b| {
            let (Some(a), Some(z)) = (b.poses.first(), b.poses.last()) else { return true };
            // (within about 3 degrees)
            let turned = DQuat::from_mat3(&a.rot).dot(DQuat::from_mat3(&z.rot)).abs();
            turned > 0.9996 && (a.pos - z.pos).length() < 0.1
        })
}

// ----------------------------------------------------------------- materials

/// The pictures a material can have, and what files of each are called.
pub const MATERIAL_MAPS: [(&str, &[&str]); 4] = [
    ("ColorMap", &["basecolor", "albedo", "diffuse", "diff", "color", "col"]),
    ("NormalMap", &["normalgl", "norgl", "normal", "nor", "nrm"]),
    ("RoughnessMap", &["roughness", "rough"]),
    ("MetalnessMap", &["metalness", "metallic", "metal"]),
];

/// The other maps of the set `picked` belongs to, by the usual file names:
/// brick_color.png finds brick_normal.png and so on beside it.
pub fn sibling_maps(picked: &Path) -> HashMap<&'static str, std::path::PathBuf> {
    let split = |path: &Path| {
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if !asset_import::IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            return None;
        }
        MATERIAL_MAPS.iter().find_map(|(map, words)| {
            let (word, at) = words.iter().find_map(|w| Some((w, stem.rfind(w)?)))?;
            // (a word of its own: "color" in brick_color, not in colorado)
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphabetic());
            let alone = edge(stem[..at].chars().last()) && edge(stem[at + word.len()..].chars().next());
            alone.then(|| (*map, format!("{}*{}", &stem[..at], &stem[at + word.len()..])))
        })
    };
    let mut maps = HashMap::new();
    let Some((_, set)) = split(picked) else { return maps };
    let Some(files) = picked.parent().and_then(|d| std::fs::read_dir(d).ok()) else { return maps };
    let mut files: Vec<_> = files.flatten().map(|f| f.path()).collect();
    files.sort();
    for file in files {
        if let Some((map, of)) = split(&file) {
            if of == set {
                maps.entry(map).or_insert(file);
            }
        }
    }
    maps
}

#[cfg(test)]
#[path = "custom_assets_tests.rs"]
mod tests;
