//! `DrawInFront`, a property of parts and models: drawn before everything
//! else, so first-person arms and guns don't go into walls.
//! crates/renge-render draws it (part_vertex.wgsl `in_front`);
//! docs/FIRST-PERSON.md is the manual.

use std::sync::atomic::{AtomicBool, Ordering};

use rbx_dom_weak::types::{Ref, Variant};

use crate::doc::Document;

pub const PROP: &str = "DrawInFront";

/// The property for the reflection database (doc.rs `db`): parts and models
/// both have it.
pub(crate) fn describe(db: &mut rbx_reflection::ReflectionDatabase<'static>) {
    use rbx_reflection::{DataType, PropertyDescriptor, Scriptability};
    let off = Variant::Bool(false);
    if let Some(class) = db.classes.get_mut("PVInstance") {
        let mut property = PropertyDescriptor::new(PROP, DataType::Value(off.ty()));
        property.scriptability = Scriptability::ReadWrite;
        class.properties.insert(PROP, property);
        class.default_properties.insert(PROP, off);
    }
}

/// Whether anything has been found in front. The scene looks at every part, so
/// until then what is on parts (signs, effects) needn't ask each frame.
static ANY: AtomicBool = AtomicBool::new(false);

/// `draws_in_front` for what is on a part the scene has already looked at.
pub fn on_front_part(d: &Document, r: Ref) -> bool {
    ANY.load(Ordering::Relaxed) && draws_in_front(d, r)
}

/// Clip space z, or a reverse-Z depth with `w` 1, of something in front: the
/// CPU's side of part_vertex.wgsl `in_front`.
pub fn front_z(z: f32, w: f32) -> f32 {
    w * crate::mech::FRONT_DEPTH + z * (1.0 - crate::mech::FRONT_DEPTH)
}

/// Whether `r` is drawn in front: it, or a part or model it is in, says so.
pub fn draws_in_front(d: &Document, r: Ref) -> bool {
    let key = rbx_dom_weak::ustr(PROP);
    let mut at = r;
    while let Some(i) = d.dom.get_by_ref(at) {
        if i.class == "Workspace" {
            return false;
        }
        if matches!(i.properties.get(&key), Some(Variant::Bool(true))) {
            ANY.store(true, Ordering::Relaxed);
            return true;
        }
        at = i.parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;

    #[test]
    fn a_model_is_marked_with_all_that_is_in_it_and_saved_so() {
        let mut d = Document::empty();
        d.ensure_services();
        let ws = d.workspace().unwrap();
        let part = || InstanceBuilder::new("Part");
        let hand = InstanceBuilder::new("Folder").with_child(part().with_name("Hand"));
        let arms = d.dom.insert(ws, InstanceBuilder::new("Model").with_property(PROP, true).with_child(hand));
        let wall = d.dom.insert(ws, part().with_name("Wall"));
        let hand = d.dom.descendants().find(|i| i.name == "Hand").unwrap().referent();
        assert_eq!(d.prop(wall, PROP), Some(Variant::Bool(false)));
        assert!(draws_in_front(&d, arms) && draws_in_front(&d, hand) && !draws_in_front(&d, wall));
        // Not the whole place.
        d.dom.get_by_ref_mut(ws).unwrap().properties.insert(PROP.into(), Variant::Bool(true));
        assert!(!draws_in_front(&d, wall));
        let dir = std::env::temp_dir().join(format!("renge-in-front-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["renge", "rengex"] {
            let path = dir.join(format!("place.{ext}"));
            d.save_to(&path).unwrap();
            let back = Document::open(&path).unwrap();
            let find = |name: &str| back.dom.descendants().find(|i| i.name == name).unwrap().referent();
            assert!(draws_in_front(&back, find("Hand")) && !draws_in_front(&back, find("Wall")), "{ext}");
        }
        _ = std::fs::remove_dir_all(&dir);
    }
}
