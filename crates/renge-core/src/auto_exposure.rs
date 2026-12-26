//! What Lighting has for the camera. Exposure that adapts, as eyes do:
//! `AutoExposure` and how strongly and how fast
//! (crates/renge-render/src/exposure.rs, docs/EXPOSURE.md). `FilmCurve`: bright
//! things keep their colour (postfx.wgsl `film`, docs/FILM-CURVE.md).

use rbx_dom_weak::types::Variant;

pub const ON: &str = "AutoExposure";
pub const FILM: &str = "FilmCurve";
pub const SPEED: &str = "AutoExposureSpeed";
pub const STRENGTH: &str = "AutoExposureStrength";

/// Lighting's properties for the reflection database (doc.rs `db`).
pub(crate) fn describe(db: &mut rbx_reflection::ReflectionDatabase<'static>) {
    use rbx_reflection::{DataType, PropertyDescriptor, Scriptability};
    let Some(class) = db.classes.get_mut("Lighting") else { return };
    for (name, default) in [
        (ON, Variant::Bool(false)),
        (FILM, Variant::Bool(false)),
        (SPEED, Variant::Float32(1.0)),
        (STRENGTH, Variant::Float32(crate::mech::EXPOSURE_STRENGTH)),
    ] {
        let mut property = PropertyDescriptor::new(name, DataType::Value(default.ty()));
        property.scriptability = Scriptability::ReadWrite;
        class.properties.insert(name, property);
        class.default_properties.insert(name, default);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;

    #[test]
    fn off_unless_switched_on_and_saved_so() {
        let mut d = Document::empty();
        d.ensure_services();
        let lighting = |d: &Document| d.find_child(d.dom.root_ref(), "Lighting").unwrap();
        let l = lighting(&d);
        assert_eq!(d.prop(l, ON), Some(Variant::Bool(false)));
        assert_eq!(d.prop(l, FILM), Some(Variant::Bool(false)));
        assert_eq!(d.prop(l, SPEED), Some(Variant::Float32(1.0)));
        let dir = std::env::temp_dir().join(format!("renge-exposure-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let set = &mut d.dom.get_by_ref_mut(l).unwrap().properties;
        set.insert(ON.into(), Variant::Bool(true));
        set.insert(FILM.into(), Variant::Bool(true));
        set.insert(STRENGTH.into(), Variant::Float32(0.25));
        for ext in ["renge", "rengex"] {
            let path = dir.join(format!("place.{ext}"));
            d.save_to(&path).unwrap();
            let back = Document::open(&path).unwrap();
            let l = lighting(&back);
            assert_eq!(back.prop(l, ON), Some(Variant::Bool(true)), "{ext}");
            assert_eq!(back.prop(l, FILM), Some(Variant::Bool(true)), "{ext}");
            assert_eq!(back.prop(l, STRENGTH), Some(Variant::Float32(0.25)), "{ext}");
        }
        _ = std::fs::remove_dir_all(&dir);
    }
}
