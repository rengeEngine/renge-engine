//! A game's asset folder: models, pictures, sounds, animations and materials
//! as the files other programs made. It sits beside the place and is brought
//! in as it stands; a file saved again in Blender or a paint program is
//! brought in again, with the settings it had, and takes the old one's place
//! wherever the game uses it.
//!
//! The place keeps what it uses (custom_assets.rs), so it plays without the
//! folder. What was made of each file is written down in the folder itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};

use rbx_dom_weak::types::{Content, ContentId, Enum, Ref, Variant, Vector3};
use rbx_dom_weak::{ustr, Ustr, WeakDom};
use serde::{Deserialize, Serialize};

use crate::asset_import::{self, TargetKind};
use crate::custom_assets::{self, Animation};
use crate::doc::{self, Document};
use crate::{assets, mech, mesh};

/// The folder's own notes: each file's settings and what was made of it.
pub const INDEX: &str = ".renge-assets.json";

/// The folders a new asset folder starts with, and what goes in each.
pub const FOLDERS: [(&str, Kind); 5] = [
    ("models", Kind::Model),
    ("animations", Kind::Animation),
    ("materials", Kind::Material),
    ("pictures", Kind::Picture),
    ("sounds", Kind::Sound),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Model,
    Animation,
    Material,
    Picture,
    Sound,
}

/// Where the asset folder of the place at `place` is, made yet or not: called
/// `assets` in a project's own folder, else after the place it belongs to.
pub fn folder_of(place: &Path) -> Option<PathBuf> {
    let dir = place.parent()?;
    if dir.join("default.project.json").is_file() {
        return Some(dir.join("assets"));
    }
    Some(dir.join(format!("{} assets", place.file_stem()?.to_string_lossy())))
}

pub fn create(folder: &Path) -> std::io::Result<()> {
    for (name, _) in FOLDERS {
        std::fs::create_dir_all(folder.join(name))?;
    }
    Ok(())
}

/// How a file is brought in. What a kind has no use for is left out of the
/// notes, as is whatever was never changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// A model's size: 2 is twice as large as the file says.
    #[serde(skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Whether an animation starts over; None goes by the clip itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looped: Option<bool>,
    /// Only the arms, head and back: the legs keep walking.
    #[serde(skip_serializing_if = "is_false")]
    pub upper_body: bool,
    /// Seconds cut off an animation's start and end.
    #[serde(skip_serializing_if = "is_zero")]
    pub cut_start: f32,
    #[serde(skip_serializing_if = "is_zero")]
    pub cut_end: f32,
    /// Over what an animation plays (AnimationPriority: 0 idle to 5).
    #[serde(skip_serializing_if = "is_action")]
    pub priority: u32,
    /// How large one copy of a material's picture is.
    #[serde(skip_serializing_if = "is_usual_tile")]
    pub studs_per_tile: f32,
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn is_action(v: &u32) -> bool {
    *v == 2
}
fn is_usual_tile(v: &f32) -> bool {
    *v == mech::MATERIAL_STUDS_PER_TILE
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            looped: None,
            upper_body: false,
            cut_start: 0.0,
            cut_end: 0.0,
            priority: 2,
            studs_per_tile: mech::MATERIAL_STUDS_PER_TILE,
        }
    }
}

/// Something made of a file: a clip, a mesh, a picture. The same part of the
/// file keeps its `name` when the file changes, and so finds its old self.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub name: String,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: Kind,
    /// Of the file's bytes, with those of the files it goes with.
    pub hash: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: Settings,
    pub made: Vec<Made>,
    /// What the file gave before it changed, under today's names: a place
    /// saved back then still uses these (`stale`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older: Vec<Made>,
    /// Why it could not be brought in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn is_default(s: &Settings) -> bool {
    *s == Settings::default()
}

/// What is known of each file, by its path in the folder ("sounds/bang.ogg").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub files: BTreeMap<String, Entry>,
}

impl Index {
    pub fn load(folder: &Path) -> Self {
        std::fs::read(folder.join(INDEX)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self)?;
        // (whole or not at all: another copy of the engine may be reading)
        let new = folder.join(format!("{INDEX}.new"));
        std::fs::write(&new, text)?;
        std::fs::rename(new, folder.join(INDEX))
    }
}

/// A file of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path in the folder, with `/` on every system.
    pub path: String,
    pub modified: Option<std::time::SystemTime>,
    pub size: u64,
}

/// Every folder and every file there that can be brought in, by path.
pub fn scan(folder: &Path) -> (Vec<String>, Vec<File>) {
    fn walk(dir: &Path, at: &str, depth: usize, folders: &mut Vec<String>, files: &mut Vec<File>) {
        let Ok(read) = std::fs::read_dir(dir) else { return };
        for entry in read.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            // (links could lead anywhere, even back here)
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
            if kind.is_dir() {
                if depth < 16 {
                    folders.push(path.clone());
                    walk(&entry.path(), &path, depth + 1, folders, files);
                }
            } else if kind_of_name(&path).is_some() {
                let Ok(about) = entry.metadata() else { continue };
                files.push(File { path, modified: about.modified().ok(), size: about.len() });
            }
        }
    }
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    walk(folder, "", 0, &mut folders, &mut files);
    folders.sort();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (folders, files)
}

fn extension(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The file's name without its folder and ending.
pub fn stem(path: &str) -> &str {
    Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or(path)
}

/// What a file is, by its ending and the folder it is in.
pub fn kind_of_name(path: &str) -> Option<Kind> {
    let ext = extension(path);
    let ext = ext.as_str();
    let top = path.split('/').next().unwrap_or("").to_ascii_lowercase();
    let within = FOLDERS.iter().find(|(name, _)| *name == top).map(|(_, kind)| *kind);
    if asset_import::IMAGE_EXTENSIONS.contains(&ext) {
        return Some(if within == Some(Kind::Material) { Kind::Material } else { Kind::Picture });
    }
    if asset_import::AUDIO_EXTENSIONS.contains(&ext) {
        return Some(Kind::Sound);
    }
    if within == Some(Kind::Animation) && custom_assets::ANIMATION_EXTENSIONS.contains(&ext) {
        return Some(Kind::Animation);
    }
    let model = asset_import::MESH_3D_EXTENSIONS.contains(&ext) && ext != "zip" || crate::file_types::MODELS.contains(&ext);
    model.then_some(Kind::Model)
}

/// The picture the others of a material's set go with: its colour, or the
/// first there is. None for a picture that is in no set.
pub fn leader(folder: &Path, path: &str) -> Option<String> {
    let maps = custom_assets::sibling_maps(&folder.join(path));
    let lead = custom_assets::MATERIAL_MAPS.iter().find_map(|(map, _)| maps.get(map))?;
    let dir = path.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    Some(format!("{dir}{}", lead.file_name()?.to_str()?))
}

/// Whether the file only goes along with another: a material's bumps beside
/// its colour, say.
pub fn is_companion(folder: &Path, path: &str) -> bool {
    kind_of_name(path) == Some(Kind::Material) && leader(folder, path).is_some_and(|l| l != path)
}

/// A material's name from its picture's: "Brick_Color.png" is Brick.
pub fn material_name(path: &str) -> String {
    let name = stem(path);
    let lower = name.to_ascii_lowercase();
    let cut = custom_assets::MATERIAL_MAPS
        .iter()
        .flat_map(|(_, words)| words.iter())
        .filter_map(|w| lower.rfind(w).filter(|&at| at > 0 && at + w.len() == lower.len()))
        .min();
    let name = cut.map_or(name, |at| name[..at].trim_end_matches(['_', '-', ' ', '.']));
    if name.is_empty() { stem(path).to_string() } else { name.to_string() }
}

/// The files a model names and needs beside it: a .gltf's buffers and
/// pictures, an .obj's materials and theirs. By the path it names them by.
fn needs(file: &Path) -> Vec<String> {
    fn named(line: &str, key: &str) -> Option<String> {
        let rest = line.trim().strip_prefix(key)?;
        rest.starts_with(char::is_whitespace).then(|| rest.trim().to_string())
    }
    let mut names = Vec::new();
    match extension(&file.to_string_lossy()).as_str() {
        "gltf" => {
            let json: Option<serde_json::Value> = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok());
            for list in ["buffers", "images"] {
                let uris = json.iter().filter_map(|j| j[list].as_array()).flatten().filter_map(|i| i["uri"].as_str());
                names.extend(uris.filter(|u| !u.starts_with("data:")).map(|u| u.replace("%20", " ")));
            }
        }
        "obj" => {
            let text = std::fs::read(file).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            for library in text.lines().filter_map(|l| named(l, "mtllib")) {
                let materials = std::fs::read(file.with_file_name(&library)).unwrap_or_default();
                let materials = String::from_utf8_lossy(&materials).into_owned();
                names.push(library);
                for line in materials.lines() {
                    // (options may stand before the picture's name)
                    let map = ["map_Kd", "map_Bump", "map_bump", "bump", "map_d"].iter().find_map(|k| named(line, k));
                    names.extend(map.map(|m| if m.starts_with('-') { m.rsplit(' ').next().unwrap_or("").to_string() } else { m }));
                }
            }
        }
        _ => {}
    }
    // (nothing outside the model's own folder)
    names.retain(|n| !n.is_empty() && !n.contains("..") && !n.contains(':') && !n.starts_with(['/', '\\']));
    names.sort();
    names.dedup();
    names
}

/// The hash a file is known by: a change of it, or of what it goes with,
/// brings it in again.
pub fn hash(folder: &Path, path: &str) -> std::io::Result<String> {
    let mut hash = blake3::Hasher::new();
    hash.update(&std::fs::read(folder.join(path))?);
    if kind_of_name(path) == Some(Kind::Material) {
        let mut maps: Vec<_> = custom_assets::sibling_maps(&folder.join(path)).into_iter().collect();
        maps.sort();
        for (map, file) in maps {
            hash.update(map.as_bytes());
            hash.update(&std::fs::read(file)?);
        }
    }
    for name in needs(&folder.join(path)) {
        hash.update(name.as_bytes());
        hash.update(&std::fs::read(folder.join(path).with_file_name(&name)).unwrap_or_default());
    }
    Ok(hash.finalize().to_hex()[..32].to_string())
}

/// What a file gave.
pub struct Import {
    pub entry: Entry,
    /// The thing itself, to put in the place: a model, a Sound, a Decal. An
    /// animation's is its Animations, a material's its MaterialVariant.
    pub dom: WeakDom,
}

/// Brings a file in. Its own trouble is told in the entry.
pub fn import(folder: &Path, path: &str, settings: &Settings) -> std::io::Result<Import> {
    let kind = kind_of_name(path).ok_or_else(|| std::io::Error::other("not a file the engine reads"))?;
    let hash = hash(folder, path)?;
    let file = folder.join(path);
    // (a file that has only animations is one, wherever it is)
    let made = match kind {
        Kind::Animation => animations(&file, settings).map(|m| (kind, m)),
        Kind::Material => material(&file, path, settings).map(|m| (kind, m)),
        Kind::Model => asset_import::import_local_file(&file, TargetKind::Workspace).and_then(|dom| {
            let clips = dom.descendants().any(|i| matches!(i.class.as_str(), "KeyframeSequence" | "CurveAnimation"));
            let parts = dom.descendants().any(|i| doc::is_a(&i.class, "BasePart"));
            if clips && !parts && !crate::file_types::MODELS.contains(&extension(path).as_str()) {
                animations(&file, settings).map(|m| (Kind::Animation, m))
            } else {
                Ok((kind, scaled(dom, settings.scale)))
            }
        }),
        Kind::Picture | Kind::Sound => asset_import::import_local_file(&file, TargetKind::Workspace).map(|m| (kind, m)),
    };
    let (kind, dom, error) = match made {
        Ok((kind, dom)) => (kind, dom, None),
        Err(e) => (kind, WeakDom::new(rbx_dom_weak::InstanceBuilder::new("DataModel")), Some(e)),
    };
    let entry = Entry { kind, hash, settings: settings.clone(), made: made_in(&dom), older: Vec::new(), error };
    Ok(Import { entry, dom })
}

fn scaled(mut dom: WeakDom, scale: f32) -> WeakDom {
    if (scale - 1.0).abs() < 1e-6 || !scale.is_finite() || scale <= 0.0 {
        return dom;
    }
    let all: Vec<Ref> = dom.descendants().map(|i| i.referent()).collect();
    for r in all {
        let Some(i) = dom.get_by_ref_mut(r) else { continue };
        for (key, value) in i.properties.iter_mut() {
            match (key.as_str(), value) {
                ("Size", Variant::Vector3(v)) => *v = Vector3::new(v.x * scale, v.y * scale, v.z * scale),
                ("CFrame" | "C0" | "C1", Variant::CFrame(c)) => {
                    c.position = Vector3::new(c.position.x * scale, c.position.y * scale, c.position.z * scale)
                }
                _ => {}
            }
        }
    }
    dom
}

/// The imported addresses in `dom`, each once, called after the instance and
/// property they are in.
fn made_in(dom: &WeakDom) -> Vec<Made> {
    let mut made: Vec<Made> = Vec::new();
    for i in dom.descendants() {
        let mut found: Vec<(Ustr, &str)> =
            i.properties.iter().filter_map(|(k, v)| Some((*k, custom_assets::import_uri(v)?))).collect();
        found.sort();
        for (key, uri) in found {
            if made.iter().any(|m| m.uri == uri) {
                continue;
            }
            let base = match i.class.as_str() {
                "Animation" => i.name.clone(),
                _ => format!("{}.{key}", i.name),
            };
            let mut name = base.clone();
            let mut n = 2;
            while made.iter().any(|m| m.name == name) {
                name = format!("{base} {n}");
                n += 1;
            }
            made.push(Made { name, uri: uri.to_string() });
        }
    }
    made
}

fn animations(file: &Path, settings: &Settings) -> Result<WeakDom, String> {
    let found = custom_assets::import_animations(file)?;
    let mut dom = WeakDom::new(rbx_dom_weak::InstanceBuilder::new("DataModel"));
    let root = dom.root_ref();
    for animation in found {
        let animation = adjust(&animation, settings)?;
        let made = rbx_dom_weak::InstanceBuilder::new("Animation")
            .with_name(animation.name.clone())
            .with_property("AnimationId", animation.id());
        dom.insert(root, made);
    }
    Ok(dom)
}

/// The bones that stay with the walking when only the upper body plays.
fn is_lower(bone: &str) -> bool {
    matches!(bone, "root" | "pelvis" | "LowerTorso" | "HumanoidRootPart")
        || ["thigh_", "calf_", "foot_", "ball_"].iter().any(|b| bone.starts_with(b))
        || bone.ends_with("Leg") || bone.ends_with("Foot")
}

/// The clip with the settings of its file.
fn adjust(animation: &Animation, settings: &Settings) -> Result<Animation, String> {
    let bytes = assets::generated(&animation.uri).ok_or("the clip is gone")?;
    let mut dom = Document::decode(&bytes)?;
    let clip = dom.root().children().first().copied().ok_or("an empty clip")?;
    let usual = Settings::default();
    if *settings == (Settings { scale: settings.scale, studs_per_tile: settings.studs_per_tile, ..usual }) {
        return Ok(animation.clone());
    }
    if let Some(i) = dom.get_by_ref_mut(clip) {
        if let Some(looped) = settings.looped {
            i.properties.insert(ustr("Loop"), Variant::Bool(looped));
        }
        i.properties.insert(ustr("Priority"), Variant::Enum(Enum::from_u32(settings.priority)));
    }
    if dom.get_by_ref(clip).is_some_and(|i| i.class == "KeyframeSequence") {
        let time = |dom: &WeakDom, k: Ref| match dom.get_by_ref(k).and_then(|i| i.properties.get(&ustr("Time"))) {
            Some(Variant::Float32(t)) => *t,
            _ => 0.0,
        };
        let frames: Vec<(Ref, f32)> = dom
            .get_by_ref(clip)
            .map(|i| i.children().to_vec())
            .unwrap_or_default()
            .into_iter()
            .filter(|c| dom.get_by_ref(*c).is_some_and(|i| i.class == "Keyframe"))
            .map(|c| (c, time(&dom, c)))
            .collect();
        let end = frames.iter().map(|f| f.1).fold(0.0, f32::max);
        let (from, to) = (settings.cut_start.max(0.0), end - settings.cut_end.max(0.0));
        let kept = frames.iter().filter(|f| f.1 >= from - 1e-4 && f.1 <= to + 1e-4).count();
        if kept == 0 {
            return Err(format!("nothing is left of {} once its start and end are cut", animation.name));
        }
        let first = frames.iter().map(|f| f.1).filter(|t| *t >= from - 1e-4).fold(f32::INFINITY, f32::min);
        for (frame, t) in frames {
            if t < from - 1e-4 || t > to + 1e-4 {
                dom.destroy(frame);
            } else if let Some(i) = dom.get_by_ref_mut(frame) {
                i.properties.insert(ustr("Time"), Variant::Float32(t - first));
            }
        }
        if settings.upper_body {
            let poses: Vec<Ref> = dom
                .descendants()
                .filter(|i| i.class == "Pose" && is_lower(&i.name))
                .map(|i| i.referent())
                .collect();
            for pose in poses {
                if let Some(i) = dom.get_by_ref_mut(pose) {
                    i.properties.insert(ustr("Weight"), Variant::Float32(0.0));
                }
            }
        }
    }
    let mut out = Vec::new();
    doc::binary_to_writer(&mut out, &dom, &[clip]).map_err(|e| e.to_string())?;
    Ok(Animation::new(&animation.name, out))
}

fn material(file: &Path, path: &str, settings: &Settings) -> Result<WeakDom, String> {
    let mut maps = custom_assets::sibling_maps(file);
    if maps.is_empty() {
        // (one picture with a name of its own is all colour)
        maps.insert(custom_assets::MATERIAL_MAPS[0].0, file.to_path_buf());
    }
    let mut variant = rbx_dom_weak::InstanceBuilder::new("MaterialVariant")
        .with_name(material_name(path))
        .with_property("BaseMaterial", Enum::from_u32(256))
        .with_property("StudsPerTile", settings.studs_per_tile);
    for (map, _) in custom_assets::MATERIAL_MAPS {
        let Some(file) = maps.get(map) else { continue };
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = std::fs::read(file).map_err(|e| format!("{name}: {e}"))?;
        crate::texture::decode(&bytes).map_err(|e| format!("{name}: {e}"))?;
        let uri = custom_assets::register(&format!("material.{}", extension(&name)), bytes);
        variant.add_property(map, ContentId::from(uri));
    }
    let mut dom = WeakDom::new(rbx_dom_weak::InstanceBuilder::new("DataModel"));
    let root = dom.root_ref();
    dom.insert(root, variant);
    Ok(dom)
}

/// Which of the old things is which of the new, by place in each: the same
/// name, or the only one there was and is.
fn same(old: &[Made], new: &[Made]) -> Vec<(usize, usize)> {
    if old.len() == 1 && new.len() == 1 {
        return vec![(0, 0)];
    }
    old.iter().enumerate().filter_map(|(i, o)| Some((i, new.iter().position(|n| n.name == o.name)?))).collect()
}

/// How many former versions of a file's things are remembered.
const REMEMBERED: usize = 64;

impl Entry {
    /// Takes the place of `before`, the same file as it was.
    fn follow(&mut self, before: &Entry) {
        if self.error.is_some() {
            // (what it gave when it could be read is still what the game uses)
            self.made = before.made.clone();
            self.older = before.older.clone();
            return;
        }
        let pairs = same(&before.made, &self.made);
        let mut older = before.older.clone();
        for o in &mut older {
            let now = pairs.iter().find(|(i, _)| before.made[*i].name == o.name);
            if let Some((_, n)) = now {
                o.name = self.made[*n].name.clone();
            }
        }
        older.extend(pairs.iter().map(|(o, n)| Made { name: self.made[*n].name.clone(), uri: before.made[*o].uri.clone() }));
        let mut seen: Vec<Made> = Vec::new();
        for o in older.into_iter().rev() {
            if !self.made.iter().chain(&seen).any(|m| m.uri == o.uri) && seen.len() < REMEMBERED {
                seen.push(o);
            }
        }
        seen.reverse();
        self.older = seen;
    }

    /// Former addresses and what is there now.
    pub fn stale(&self) -> Vec<(String, String)> {
        self.older
            .iter()
            .filter_map(|o| Some((o.uri.clone(), self.made.iter().find(|m| m.name == o.name)?.uri.clone())))
            .collect()
    }
}

/// Everything in the place that uses one of `uris`.
pub fn uses(d: &Document, uris: &[Made]) -> Vec<Ref> {
    d.dom
        .descendants()
        .filter(|i| {
            i.properties.values().any(|v| custom_assets::import_uri(v).is_some_and(|u| uris.iter().any(|m| m.uri == u)))
        })
        .map(|i| i.referent())
        .collect()
}

/// How many things in the place use each file.
pub fn use_counts(d: &Document, index: &Index) -> HashMap<String, usize> {
    let mut of: HashMap<&str, Vec<&str>> = HashMap::new();
    for (path, entry) in &index.files {
        for made in &entry.made {
            of.entry(made.uri.as_str()).or_default().push(path);
        }
    }
    let mut counts = HashMap::new();
    for i in d.dom.descendants() {
        let used = i.properties.values().filter_map(|v| of.get(custom_assets::import_uri(v)?)).flatten();
        for path in used.copied().collect::<BTreeSet<&str>>() {
            *counts.entry(path.to_string()).or_default() += 1;
        }
    }
    counts
}

fn mesh_size(uri: &str) -> Option<glam::Vec3> {
    let mesh = mesh::parse(&assets::generated(uri)?).ok()?;
    Some((mesh.max - mesh.min).max(glam::Vec3::splat(0.001)))
}

/// Puts the new in the place of the old wherever the place uses it, as one
/// undo step. A part grows or shrinks as its mesh did. Returns how many
/// things changed.
pub fn replace(d: &mut Document, pairs: &[(String, String)], what: &str) -> usize {
    let mut edits: Vec<(Ref, Ustr, Variant)> = Vec::new();
    let mut changed = 0;
    let pairs: HashMap<&str, &String> = pairs.iter().map(|(old, new)| (old.as_str(), new)).collect();
    if pairs.is_empty() {
        return 0;
    }
    for i in d.dom.descendants() {
        let before = edits.len();
        for (key, value) in &i.properties {
            let Some(uri) = custom_assets::import_uri(value) else { continue };
            let Some(&new) = pairs.get(uri) else { continue };
            edits.push((
                i.referent(),
                *key,
                match value {
                    Variant::Content(_) => Variant::Content(Content::from_uri(new.clone())),
                    _ => Variant::ContentId(ContentId::from(new.clone())),
                },
            ));
            // (a mesh is known by one of the two)
            let is_mesh = key.as_str() == "MeshId" || key.as_str() == "MeshContent" && !i.properties.contains_key(&ustr("MeshId"));
            if i.class == "MeshPart" && is_mesh {
                if let (Some(was), Some(now)) = (mesh_size(uri), mesh_size(new)) {
                    if let Some(Variant::Vector3(s)) = i.properties.get(&ustr("Size")) {
                        let s = glam::Vec3::new(s.x, s.y, s.z) * now / was;
                        edits.push((i.referent(), ustr("Size"), Variant::Vector3(Vector3::new(s.x, s.y, s.z))));
                    }
                    for size in ["InitialSize", "MeshSize"] {
                        if i.properties.contains_key(&ustr(size)) {
                            edits.push((i.referent(), ustr(size), Variant::Vector3(Vector3::new(now.x, now.y, now.z))));
                        }
                    }
                }
            }
        }
        changed += usize::from(edits.len() > before);
    }
    if !edits.is_empty() {
        d.set_props(what, edits, None);
    }
    changed
}

/// What the panel asks of the folder.
pub enum Ask {
    /// Brings a file in again, with these settings.
    Import(String, Settings),
    Rename(String, String),
    /// The file is gone for good.
    Forget(String),
}

/// What became of the folder.
pub enum News {
    Files(Vec<String>, Vec<File>),
    Index(Index),
    /// A file came in: for the first time, or again.
    Imported { path: String, first: bool, import: Import },
}

/// Looks after a folder: notices new and changed files and brings them in.
struct Keeper {
    folder: PathBuf,
    index: Index,
    /// What the last look saw, and which of it is dealt with.
    seen: (Vec<String>, Vec<File>),
    done: HashMap<String, File>,
    /// When the files each model needs were last written.
    beside: HashMap<String, Vec<Option<std::time::SystemTime>>>,
}

impl Keeper {
    fn new(folder: PathBuf) -> Self {
        Self { index: Index::load(&folder), folder, seen: Default::default(), done: HashMap::new(), beside: HashMap::new() }
    }

    fn bring_in(&mut self, path: &str, settings: &Settings, tell: &mut dyn FnMut(News) -> bool) -> bool {
        let Ok(mut import) = import(&self.folder, path, settings) else { return true };
        let before = self.index.files.get(path);
        if let Some(before) = before {
            import.entry.follow(before);
        }
        let first = before.is_none();
        self.index.files.insert(path.to_string(), import.entry.clone());
        let _ = self.index.save(&self.folder);
        tell(News::Imported { path: path.to_string(), first, import }) && tell(News::Index(self.index.clone()))
    }

    fn answer(&mut self, ask: Ask, tell: &mut dyn FnMut(News) -> bool) -> bool {
        match ask {
            Ask::Import(path, settings) => return self.bring_in(&path, &settings, tell),
            Ask::Rename(from, to) => {
                if self.folder.join(&to).exists() || std::fs::rename(self.folder.join(&from), self.folder.join(&to)).is_err() {
                    return true;
                }
                if let Some(entry) = self.index.files.remove(&from) {
                    self.index.files.insert(to, entry);
                }
            }
            Ask::Forget(path) => drop(self.index.files.remove(&path)),
        }
        let _ = self.index.save(&self.folder);
        tell(News::Index(self.index.clone()))
    }

    /// One look at the folder. False once nobody listens.
    fn look(&mut self, now: std::time::SystemTime, tell: &mut dyn FnMut(News) -> bool) -> bool {
        let seen = scan(&self.folder);
        if seen != self.seen && !tell(News::Files(seen.0.clone(), seen.1.clone())) {
            return false;
        }
        let before = std::mem::replace(&mut self.seen, seen);
        let mut changed = BTreeSet::new();
        for file in &self.seen.1 {
            // (a file still being written is left until it holds still)
            let rests = before.1.contains(file)
                || file.modified.and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age.as_secs_f32() > 1.0);
            if rests && self.done.get(&file.path) != Some(file) {
                self.done.insert(file.path.clone(), file.clone());
                let lead = leader(&self.folder, &file.path).filter(|_| kind_of_name(&file.path) == Some(Kind::Material));
                changed.insert(lead.unwrap_or_else(|| file.path.clone()));
            }
        }
        // A model is read anew when a picture or buffer beside it changed.
        // (those are not all files the engine reads: look at their times)
        for file in &self.seen.1 {
            if !matches!(extension(&file.path).as_str(), "gltf" | "obj") || changed.contains(&file.path) {
                continue;
            }
            let at = self.folder.join(&file.path);
            let times: Vec<_> = needs(&at)
                .iter()
                .map(|n| std::fs::metadata(at.with_file_name(n)).and_then(|m| m.modified()).ok())
                .collect();
            if self.beside.insert(file.path.clone(), times.clone()).is_some_and(|before| before != times) {
                changed.insert(file.path.clone());
            }
        }
        for path in changed {
            let Ok(hash) = hash(&self.folder, &path) else { continue };
            if self.index.files.get(&path).is_some_and(|e| e.hash == hash) {
                continue;
            }
            if !self.index.files.contains_key(&path) {
                // The same file under a new name, or in another folder.
                let there = |p: &String| self.seen.1.iter().any(|f| f.path == *p);
                let moved = self.index.files.iter().find(|(p, e)| e.hash == hash && !there(p)).map(|(p, _)| p.clone());
                if let Some(entry) = moved.and_then(|p| self.index.files.remove(&p)) {
                    self.index.files.insert(path, entry);
                    let _ = self.index.save(&self.folder);
                    if !tell(News::Index(self.index.clone())) {
                        return false;
                    }
                    continue;
                }
            }
            let settings = self.index.files.get(&path).map(|e| e.settings.clone()).unwrap_or_default();
            if !self.bring_in(&path, &settings, tell) {
                return false;
            }
        }
        true
    }
}

/// A folder being looked after on a thread of its own, until dropped.
pub struct Watcher {
    asks: Sender<Ask>,
    news: Receiver<News>,
}

impl Watcher {
    /// `wake` is called whenever there is news.
    pub fn new(folder: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let (asks, asked) = channel();
        let (tell, news) = channel();
        let _ = std::thread::Builder::new().name("asset-folder".into()).spawn(move || {
            let mut keeper = Keeper::new(folder);
            let mut tell = |n| {
                let heard = tell.send(n).is_ok();
                wake();
                heard
            };
            let mut on = tell(News::Index(keeper.index.clone()));
            while on && keeper.look(std::time::SystemTime::now(), &mut tell) {
                match asked.recv_timeout(std::time::Duration::from_secs_f32(mech::ASSET_FOLDER_SECONDS)) {
                    Ok(ask) => on = keeper.answer(ask, &mut tell),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self { asks, news }
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    pub fn news(&self) -> Vec<News> {
        self.news.try_iter().collect()
    }
}

/// Copies a file into the asset folder: into `within` when given, else where
/// its kind belongs. Files that go with a model come along. Returns its path
/// in the folder.
pub fn take(folder: &Path, within: &str, file: &Path) -> std::io::Result<String> {
    let name = file.file_name().and_then(|n| n.to_str()).ok_or_else(|| std::io::Error::other("the file has no name"))?;
    let kind = kind_of_name(name).ok_or_else(|| std::io::Error::other("not a file the engine reads"))?;
    let within = match within {
        "" => FOLDERS.iter().find(|(_, k)| *k == kind).map_or("", |(f, _)| f),
        folder => folder,
    };
    create(folder)?;
    std::fs::create_dir_all(folder.join(within))?;
    let bytes = std::fs::read(file)?;
    let (stem, ext) = (stem(name).to_string(), extension(name));
    let mut n = 1;
    let path = loop {
        let named = if n == 1 { name.to_string() } else { format!("{stem} {n}.{ext}") };
        let path = if within.is_empty() { named } else { format!("{within}/{named}") };
        match std::fs::read(folder.join(&path)) {
            Err(_) => break path,
            Ok(there) if there == bytes => return Ok(path),
            Ok(_) => n += 1,
        }
    };
    let to = folder.join(&path);
    for name in needs(file) {
        let (from, beside) = (file.with_file_name(&name), to.with_file_name(&name));
        if from.is_file() && !beside.exists() {
            if let Some(dir) = beside.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::copy(from, beside)?;
        }
    }
    std::fs::write(to, bytes)?;
    Ok(path)
}

#[cfg(test)]
#[path = "asset_folder_tests.rs"]
mod tests;
