use super::*;
use rbx_dom_weak::InstanceBuilder;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("renge-assets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        create(&dir).unwrap();
        Folder(dir)
    }
    fn put(&self, path: &str, bytes: impl AsRef<[u8]>) {
        std::fs::write(self.0.join(path), bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(color: [u8; 4]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 2, image::Rgba(color)).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A box `size` across.
fn obj(size: f32) -> String {
    let mut out = String::new();
    for i in 0..8 {
        let v = |bit: usize| if i >> bit & 1 == 1 { size / 2.0 } else { -size / 2.0 };
        out += &format!("v {} {} {}\n", v(0), v(1), v(2));
    }
    out + "f 1 2 4 3\nf 5 7 8 6\nf 1 5 6 2\nf 3 4 8 7\nf 1 3 7 5\nf 2 6 8 4\n"
}

/// The old addresses and the new, where they differ.
fn pairs(old: &[Made], new: &[Made]) -> Vec<(String, String)> {
    let mut all: Vec<_> = same(old, new).into_iter().map(|(o, n)| (old[o].uri.clone(), new[n].uri.clone())).collect();
    all.retain(|(o, n)| o != n);
    all
}

#[test]
fn files_are_told_apart_by_ending_and_folder() {
    for (path, want) in [
        ("models/tree.fbx", Some(Kind::Model)),
        ("animations/bow.fbx", Some(Kind::Animation)),
        ("tree.GLB", Some(Kind::Model)),
        ("materials/brick/Brick_Color.png", Some(Kind::Material)),
        ("pictures/sign.jpg", Some(Kind::Picture)),
        ("sounds/bang.ogg", Some(Kind::Sound)),
        ("models/tree.blend", None),
        ("notes.txt", None),
    ] {
        assert_eq!(kind_of_name(path), want, "{path}");
    }
    assert_eq!(material_name("materials/Brick_Color.png"), "Brick");
    assert_eq!(material_name("materials/marble.png"), "marble");
    let dir = Folder::new("place");
    assert_eq!(folder_of(&dir.0.join("Tower.renge")), Some(dir.0.join("Tower assets")));
    dir.put("default.project.json", "{}");
    assert_eq!(folder_of(&dir.0.join("Tower.renge")), Some(dir.0.join("assets")));
}

#[test]
fn a_folder_is_read_whole_without_its_own_notes() {
    let dir = Folder::new("scan");
    dir.put("models/a.obj", obj(1.0));
    dir.put("models/readme.txt", "no");
    dir.put(".renge-assets.json", "{}");
    std::fs::create_dir_all(dir.0.join("models/trees")).unwrap();
    dir.put("models/trees/b.obj", obj(1.0));
    let (folders, files) = scan(&dir.0);
    assert_eq!(folders, ["animations", "materials", "models", "models/trees", "pictures", "sounds"]);
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["models/a.obj", "models/trees/b.obj"]);
}

/// A model saved again larger takes the old one's place everywhere, each copy
/// keeping how it was stretched, and one undo takes that back.
#[test]
fn a_model_changed_outside_changes_in_the_place() {
    let dir = Folder::new("model");
    dir.put("models/crate.obj", obj(2.0));
    let old = import(&dir.0, "models/crate.obj", &Settings::default()).unwrap();
    assert_eq!((old.entry.kind, old.entry.error.as_deref(), old.entry.made.len()), (Kind::Model, None, 1));

    let mut d = Document::new_place();
    let ws = d.workspace().unwrap();
    let mut placed = Vec::new();
    for stretch in [1.0, 3.0] {
        let part = old.dom.root().children()[0];
        let mut bytes = Vec::new();
        doc::binary_to_writer(&mut bytes, &old.dom, &[part]).unwrap();
        let r = d.paste(&bytes, ws, "Insert")[0];
        d.set_props("Size", vec![(r, ustr("Size"), Variant::Vector3(Vector3::new(2.0, 2.0 * stretch, 2.0)))], None);
        placed.push(r);
    }
    assert_eq!(uses(&d, &old.entry.made), placed);

    dir.put("models/crate.obj", obj(4.0));
    let new = import(&dir.0, "models/crate.obj", &Settings::default()).unwrap();
    assert_ne!(new.entry.hash, old.entry.hash);
    let swap = pairs(&old.entry.made, &new.entry.made);
    assert_eq!(swap.len(), 1);
    assert_eq!(replace(&mut d, &swap, "Reimport"), 2);
    assert!(uses(&d, &old.entry.made).is_empty());
    assert_eq!(uses(&d, &new.entry.made), placed);
    let height = |d: &Document, r: Ref| match d.prop(r, "Size") {
        Some(Variant::Vector3(v)) => v.y,
        _ => panic!(),
    };
    assert!((height(&d, placed[0]) - 4.0).abs() < 1e-3 && (height(&d, placed[1]) - 12.0).abs() < 1e-3);
    d.undo();
    assert_eq!(uses(&d, &old.entry.made), placed);
    // Nothing changed is nothing to do.
    assert!(pairs(&new.entry.made, &new.entry.made).is_empty());
}

#[test]
fn a_model_can_be_brought_in_larger() {
    let dir = Folder::new("scale");
    dir.put("models/crate.obj", obj(2.0));
    let got = import(&dir.0, "models/crate.obj", &Settings { scale: 2.5, ..Default::default() }).unwrap();
    let part = got.dom.get_by_ref(got.dom.root().children()[0]).unwrap();
    let Variant::Vector3(s) = part.properties[&ustr("Size")] else { panic!() };
    assert!((s.x - 5.0).abs() < 1e-3);
}

#[test]
fn a_materials_pictures_go_together() {
    let dir = Folder::new("material");
    dir.put("materials/Brick_Color.png", png([200, 80, 60, 255]));
    dir.put("materials/Brick_Normal.png", png([128, 128, 255, 255]));
    dir.put("materials/paper.png", png([250, 250, 240, 255]));
    assert!(is_companion(&dir.0, "materials/Brick_Normal.png"));
    assert!(!is_companion(&dir.0, "materials/Brick_Color.png") && !is_companion(&dir.0, "materials/paper.png"));
    let brick = import(&dir.0, "materials/Brick_Color.png", &Settings { studs_per_tile: 4.0, ..Default::default() }).unwrap();
    let made = brick.dom.get_by_ref(brick.dom.root().children()[0]).unwrap();
    assert_eq!((made.class.as_str(), made.name.as_str(), brick.entry.made.len()), ("MaterialVariant", "Brick", 2));
    assert_eq!(made.properties[&ustr("StudsPerTile")], Variant::Float32(4.0));
    // New bumps are a new material, though its colour is the old one.
    dir.put("materials/Brick_Normal.png", png([120, 128, 255, 255]));
    let again = import(&dir.0, "materials/Brick_Color.png", &Settings::default()).unwrap();
    assert_ne!(again.entry.hash, brick.entry.hash);
    assert_eq!(pairs(&brick.entry.made, &again.entry.made).len(), 1);
    assert_eq!(import(&dir.0, "materials/paper.png", &Settings::default()).unwrap().entry.made.len(), 1);
}

fn nodding(seconds: usize) -> Vec<u8> {
    let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
    let mut clip = InstanceBuilder::new("KeyframeSequence").with_name("Nod").with_property("Loop", false);
    for t in 0..=seconds {
        let pose = |name: &str| InstanceBuilder::new("Pose").with_name(name).with_property("Weight", 1.0f32);
        let body = pose("pelvis").with_child(pose("spine_01").with_child(pose("head"))).with_child(pose("thigh_l"));
        clip.add_child(InstanceBuilder::new("Keyframe").with_property("Time", t as f32).with_child(pose("root").with_child(body)));
    }
    let root = dom.root_ref();
    let r = dom.insert(root, clip);
    let mut out = Vec::new();
    doc::binary_to_writer(&mut out, &dom, &[r]).unwrap();
    out
}

#[test]
fn an_animation_is_cut_and_kept_to_the_upper_body() {
    let dir = Folder::new("clip");
    dir.put("animations/nod.rengem", nodding(4));
    let plain = import(&dir.0, "animations/nod.rengem", &Settings::default()).unwrap();
    assert_eq!(plain.entry.made[0].name, "Nod");
    let settings = Settings { looped: Some(true), upper_body: true, cut_start: 1.0, cut_end: 1.0, priority: 3, ..Default::default() };
    let cut = import(&dir.0, "animations/nod.rengem", &settings).unwrap();
    let clip = Document::decode(&assets::generated(&cut.entry.made[0].uri).unwrap()).unwrap();
    let sequence = clip.get_by_ref(clip.root().children()[0]).unwrap();
    assert_eq!(sequence.properties[&ustr("Loop")], Variant::Bool(true));
    assert_eq!(sequence.properties[&ustr("Priority")], Variant::Enum(Enum::from_u32(3)));
    let times: Vec<_> = sequence.children().iter().map(|k| clip.get_by_ref(*k).unwrap().properties[&ustr("Time")].clone()).collect();
    assert_eq!(times, [0.0, 1.0, 2.0].map(Variant::Float32));
    let weight = |name: &str| clip.descendants().find(|i| i.name == name).unwrap().properties[&ustr("Weight")].clone();
    assert_eq!([weight("pelvis"), weight("thigh_l")], [0.0, 0.0].map(Variant::Float32));
    assert_eq!([weight("spine_01"), weight("head")], [1.0, 1.0].map(Variant::Float32));
    // The settings changed the clip: what played the one plays the other.
    assert_eq!(pairs(&plain.entry.made, &cut.entry.made).len(), 1);
    let gone = import(&dir.0, "animations/nod.rengem", &Settings { cut_start: 9.0, ..Default::default() }).unwrap();
    assert!(gone.entry.error.unwrap().contains("nothing is left"));
}

#[test]
fn a_file_that_cannot_be_read_says_so_and_settings_are_kept() {
    let dir = Folder::new("notes");
    dir.put("models/broken.glb", "not a model");
    let bad = import(&dir.0, "models/broken.glb", &Settings { scale: 2.0, ..Default::default() }).unwrap();
    assert!(bad.entry.error.is_some() && bad.entry.made.is_empty());
    let mut index = Index::default();
    index.files.insert("models/broken.glb".into(), bad.entry);
    index.save(&dir.0).unwrap();
    assert_eq!(Index::load(&dir.0), index);
    dir.put(INDEX, "{ torn");
    assert_eq!(Index::load(&dir.0), Index::default());
}

fn looked(keeper: &mut Keeper, later: u64) -> Vec<News> {
    let mut news = Vec::new();
    let now = std::time::SystemTime::now() + std::time::Duration::from_secs(later);
    assert!(keeper.look(now, &mut |n| {
        news.push(n);
        true
    }));
    news
}

fn imported(news: &[News]) -> Vec<(&str, bool)> {
    news.iter()
        .filter_map(|n| match n {
            News::Imported { path, first, .. } => Some((path.as_str(), *first)),
            _ => None,
        })
        .collect()
}

/// New files come in once they hold still, changed ones again with their
/// settings, and one that only moved keeps what it had.
#[test]
fn the_folder_is_kept_up_with() {
    let dir = Folder::new("watch");
    let mut keeper = Keeper::new(dir.0.clone());
    looked(&mut keeper, 0);
    dir.put("models/crate.obj", obj(2.0));
    dir.put("materials/Brick_Color.png", png([200, 80, 60, 255]));
    dir.put("materials/Brick_Normal.png", png([128, 128, 255, 255]));
    assert!(imported(&looked(&mut keeper, 0)).is_empty(), "still being written");
    let news = looked(&mut keeper, 0);
    assert_eq!(imported(&news), [("materials/Brick_Color.png", true), ("models/crate.obj", true)]);
    assert!(looked(&mut keeper, 9).is_empty());

    let larger = Settings { scale: 3.0, ..Default::default() };
    assert!(keeper.answer(Ask::Import("models/crate.obj".into(), larger.clone()), &mut |_| true));
    let first = keeper.index.files["models/crate.obj"].made[0].uri.clone();
    dir.put("models/crate.obj", obj(5.0));
    dir.put("materials/Brick_Normal.png", png([99, 128, 255, 255]));
    let news = looked(&mut keeper, 9);
    assert_eq!(imported(&news), [("materials/Brick_Color.png", false), ("models/crate.obj", false)]);
    let entry = &keeper.index.files["models/crate.obj"];
    assert_eq!(entry.settings, larger);
    assert_eq!(entry.stale(), [(first.clone(), entry.made[0].uri.clone())]);

    // Broken for a moment, the game keeps what it had; mended, it is back.
    dir.put("models/crate.obj", "v 1 2");
    looked(&mut keeper, 9);
    let entry = keeper.index.files["models/crate.obj"].clone();
    assert!(entry.error.is_some() && entry.made.len() == 1);
    dir.put("models/crate.obj", obj(7.0));
    looked(&mut keeper, 9);
    let mended = keeper.index.files["models/crate.obj"].clone();
    assert!(mended.error.is_none());
    assert_eq!(mended.stale().len(), 2, "both former versions lead to this one");

    std::fs::rename(dir.0.join("models/crate.obj"), dir.0.join("box.obj")).unwrap();
    assert!(imported(&looked(&mut keeper, 9)).is_empty());
    assert_eq!(keeper.index.files["box.obj"], mended);
    assert_eq!(Index::load(&dir.0), keeper.index);
}

#[test]
fn files_are_taken_in_where_they_belong() {
    let (dir, from) = (Folder::new("take"), Folder::new("take-from"));
    let tree = |size| format!("mtllib tree.mtl\n{}", obj(size));
    from.put("tree.obj", tree(1.0));
    from.put("tree.mtl", "newmtl bark\nmap_Kd -s 1 1 1 bark.png");
    from.put("bark.png", png([90, 60, 30, 255]));
    from.put("notes.txt", "no");
    let changed = tree(2.0);
    let tree = from.0.join("tree.obj");
    assert_eq!(take(&dir.0, "", &tree).unwrap(), "models/tree.obj");
    assert!(dir.0.join("models/tree.mtl").is_file() && dir.0.join("models/bark.png").is_file());
    let was = hash(&dir.0, "models/tree.obj").unwrap();
    dir.put("models/bark.png", png([20, 60, 30, 255]));
    assert_ne!(hash(&dir.0, "models/tree.obj").unwrap(), was, "a new picture is a new model");
    assert_eq!(take(&dir.0, "", &tree).unwrap(), "models/tree.obj", "the same file once");
    from.put("tree.obj", changed);
    assert_eq!(take(&dir.0, "", &tree).unwrap(), "models/tree 2.obj");
    assert_eq!(take(&dir.0, "pictures", &tree).unwrap(), "pictures/tree.obj");
    assert!(take(&dir.0, "", &from.0.join("notes.txt")).is_err());
}
