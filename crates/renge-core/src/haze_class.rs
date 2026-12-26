//! The Haze class: air that shows the light in it. In a part it fills that
//! part's shape (box, ball or cylinder), in Lighting the whole place.
//! crates/renge-render/src/haze.rs draws it; docs/HAZE.md is the manual.

use rbx_dom_weak::types::{CFrame, Color3, Enum, Matrix3, Variant, Vector3};
use rbx_dom_weak::InstanceBuilder;

pub const CLASS: &str = "Haze";

/// The class for the reflection database (doc.rs `db`), which doesn't have it.
pub(crate) fn descriptor() -> rbx_reflection::ClassDescriptor<'static> {
    use rbx_reflection::{ClassDescriptor, DataType, PropertyDescriptor, Scriptability};
    let mut class = ClassDescriptor::new(CLASS);
    class.superclass = Some("Instance");
    for (name, default) in [
        ("Clumps", Variant::Float32(crate::mech::HAZE_CLUMPS)),
        ("Color", Variant::Color3(Color3::new(1.0, 1.0, 1.0))),
        ("Density", Variant::Float32(crate::mech::HAZE_DENSITY)),
        ("Drift", Variant::Float32(crate::mech::HAZE_DRIFT)),
        ("Enabled", Variant::Bool(true)),
        ("Fade", Variant::Float32(crate::mech::HAZE_FADE)),
        ("LightBeams", Variant::Float32(1.0)),
    ] {
        let mut property = PropertyDescriptor::new(name, DataType::Value(default.ty()));
        property.scriptability = Scriptability::ReadWrite;
        class.properties.insert(name, property);
        class.default_properties.insert(name, default);
    }
    class
}

/// A part to fill with haze (Model > Haze > Haze area): nothing sees it, and
/// nothing bumps into it.
pub fn area(pos: [f32; 3], size: [f32; 3]) -> InstanceBuilder {
    let mut b = InstanceBuilder::new("Part")
        .with_name("Haze area")
        .with_property("Size", Vector3::new(size[0], size[1], size[2]))
        .with_property("CFrame", CFrame::new(Vector3::new(pos[0], pos[1], pos[2]), Matrix3::identity()))
        .with_property("Transparency", 1.0f32)
        .with_property("Shape", Enum::from_u32(1))
        .with_property("Anchored", true);
    for name in ["CanCollide", "CanTouch", "CanQuery", "CastShadow"] {
        b = b.with_property(name, false);
    }
    b.with_child(InstanceBuilder::new(CLASS).with_name(CLASS))
}

/// A part that can't be seen and holds haze: the editor's mouse goes through it.
pub fn unseen_area(d: &crate::doc::Document, part: rbx_dom_weak::types::Ref) -> bool {
    d.dom.get_by_ref(part).is_some_and(|i| i.children().iter().any(|c| d.class_of(*c).is_some_and(|c| c == CLASS)))
        && crate::doc::f32_of(d.prop(part, "Transparency")).is_some_and(|t| t >= 0.98)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{is_a, is_creatable, Document};

    #[test]
    fn haze_is_a_class_like_any_other_and_is_saved() {
        assert!(is_creatable(CLASS) && is_a(CLASS, "Instance"));
        let mut d = Document::empty();
        d.ensure_services();
        let ws = d.workspace().unwrap();
        let part = d.dom.insert(ws, area([1.0, 2.0, 3.0], [10.0, 20.0, 30.0]));
        let haze = d.dom.get_by_ref(part).unwrap().children()[0];
        assert_eq!(d.prop(haze, "LightBeams"), Some(Variant::Float32(1.0)));
        d.dom.get_by_ref_mut(haze).unwrap().properties.insert("Density".into(), Variant::Float32(0.75));
        let dir = std::env::temp_dir().join(format!("renge-haze-class-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["renge", "rengex"] {
            let path = dir.join(format!("place.{ext}"));
            d.save_to(&path).unwrap();
            let back = Document::open(&path).unwrap();
            let r = back.dom.descendants().find(|i| i.class == CLASS).expect("the haze").referent();
            assert_eq!(back.prop(r, "Density"), Some(Variant::Float32(0.75)), "{ext}");
            assert_eq!(back.prop(r, "Fade"), Some(Variant::Float32(crate::mech::HAZE_FADE)), "{ext}");
        }
        _ = std::fs::remove_dir_all(&dir);
    }
}
