use rbx_dom_weak::types::Variant;

use super::*;

fn file(path: &str) -> File {
    File { path: path.into(), modified: None, size: 1 }
}

#[test]
fn a_folder_shows_what_is_in_and_below_it() {
    let files = [file("models/tree.glb"), file("models/town/house.glb"), file("models2/x.glb"), file("sounds/Tree Fall.ogg")];
    let paths = |at: &str, search: &str| -> Vec<String> {
        files_shown(&files, at, search).into_iter().map(|f| f.path.clone()).collect()
    };
    assert_eq!(paths("", "").len(), 4);
    assert_eq!(paths("models", ""), ["models/tree.glb", "models/town/house.glb"]);
    assert_eq!(paths("models/town", ""), ["models/town/house.glb"]);
    assert_eq!(paths("", "tree"), ["models/tree.glb", "sounds/Tree Fall.ogg"]);
    assert_eq!(paths("", "FALL tree"), ["sounds/Tree Fall.ogg"]);
}

#[test]
fn names_work_everywhere() {
    for good in ["Tree", "tree 2", "stone.wall"] {
        assert!(is_name(good), "{good}");
    }
    for bad in ["", " ", ".hidden", "a/b", "a\\b", "what?", "c:", "end."] {
        assert!(!is_name(bad), "{bad}");
    }
    assert_eq!(with_ending("oak", "models/tree.glb"), "oak.glb");
    assert_eq!(join(folder_part("models/tree.glb"), "oak.glb"), "models/oak.glb");
}

/// A material goes into the game once, however many parts it is dragged to.
#[test]
fn a_material_is_put_in_once() {
    let mut d = Document::new_place();
    let part = d.find_named(d.dom.root_ref(), "Baseplate").unwrap();
    let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
    let root = dom.root_ref();
    let uri = custom_assets::register("material.png", b"picture".to_vec());
    let map = Variant::ContentId(rbx_dom_weak::types::ContentId::from(uri));
    dom.insert(root, InstanceBuilder::new("MaterialVariant").with_name("Brick").with_property("ColorMap", map));
    let (first, new) = use_material(&mut d, &dom, &[]).unwrap();
    assert!(new);
    assert_eq!(use_material(&mut d, &dom, &[part]), Some((first, false)));
    assert_eq!(d.prop(part, "MaterialVariant"), Some(Variant::String("Brick".into())));
}

#[test]
fn a_narrow_panel_shows_two_small_tiles_side_by_side() {
    assert_eq!(tile_columns(700.0, 6.0), (6, TILE.x));
    assert_eq!(tile_columns(180.0, 6.0), (2, 87.0));
    assert_eq!(tile_columns(100.0, 6.0), (1, TILE.x));
}
