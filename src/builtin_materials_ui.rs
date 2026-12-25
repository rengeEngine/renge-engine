//! The engine's own materials in the editor's material picker: their preview
//! balls, and putting one on the selected parts.

use rbx_dom_weak::types::{Color3uint8, ContentId, Enum as RbxEnum, Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder};
use renge_core::builtin_materials::{self as builtin, Material};
use renge_core::doc::{self, Document};

/// The preview ball of a standard material or a ready-made variant; None for
/// one that isn't ours, and with `loading` set while it is painted.
pub(crate) fn ball(ctx: &egui::Context, material: &'static Material, loading: &mut bool) -> Option<egui::TextureHandle> {
    let key = egui::Id::new(("builtin_material_ball", material.key));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return Some(t);
    }
    // Standard materials are meant to be colored: shown on the usual gray.
    let tint = if material.set == builtin::Set::Extra { [255; 3] } else { [214, 214, 218] };
    let repaint = ctx.clone();
    let Some(picture) = builtin::thumbnail(material, tint, move || repaint.request_repaint()) else {
        *loading = true;
        return None;
    };
    let size = [picture.width as usize, picture.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.pixels);
    let t = ctx.load_texture(format!("material_{}", material.key), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, t.clone()));
    Some(t)
}

/// The ball of a terrain material in its default color; None while it is
/// painted, and for Water.
pub(crate) fn terrain_ball(ctx: &egui::Context, m: u8, use2022: bool, color: [u8; 3]) -> Option<egui::TextureHandle> {
    let face = renge_core::terrain_own::face(m, 0, use2022, color)?;
    let tint = face.tint.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    let repaint = ctx.clone();
    let material = builtin::of_pack(face.tex.pack)?;
    let picture = builtin::thumbnail(material, tint, move || repaint.request_repaint())?;
    let size = [picture.width as usize, picture.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.pixels);
    Some(ctx.load_texture(format!("terrain-ball-{m}-{use2022}"), image, egui::TextureOptions::LINEAR))
}

/// Whether a MaterialVariant of the place is one of ours, as [`apply`] makes it.
pub(crate) fn is_ours(d: &Document, variant: Ref) -> bool {
    let color = doc::content_string(d.prop(variant, "ColorMap"));
    let name = d.dom.get_by_ref(variant).map(|v| v.name.as_str());
    color.as_deref().and_then(builtin::at_address).is_some_and(|(m, _)| Some(m.name) == name)
}

/// Gives parts a Material and MaterialVariant, in one undo step. A ready-made
/// variant the place has no MaterialVariant for gets one in MaterialService,
/// so that it can be found and changed there.
pub(crate) fn apply(d: &mut Document, parts: &[Ref], material: u32, variant: Option<&str>) {
    if parts.is_empty() {
        return;
    }
    let before = d.undo_len();
    let extra = variant.and_then(|name| builtin::extra(name, material));
    if let Some(m) = extra {
        add_variant(d, m);
    }
    // The gray every new part starts with would only make a colored material dark.
    let untouched = Color3uint8::new(163, 162, 165);
    let mut edits = Vec::new();
    for &part in parts {
        edits.push((part, ustr("Material"), Variant::Enum(RbxEnum::from_u32(material))));
        let had = matches!(d.prop(part, "MaterialVariant"), Some(Variant::String(s)) if !s.is_empty());
        if variant.is_some() || had {
            edits.push((part, ustr("MaterialVariant"), Variant::String(variant.unwrap_or_default().to_string())));
        }
        if extra.is_some() && d.prop(part, "Color3uint8").is_some_and(|c| c == Variant::Color3uint8(untouched)) {
            edits.push((part, ustr("Color3uint8"), Variant::Color3uint8(Color3uint8::new(255, 255, 255))));
        }
    }
    d.set_props("Set Material", edits, None);
    d.squash_undo_since(before, "Set Material");
}

/// The MaterialVariant for `m`, made if the place has none.
pub(crate) fn add_variant(d: &mut Document, m: &'static Material) -> Ref {
    let root = d.dom.root_ref();
    let service = match d.find_child(root, "MaterialService") {
        Some(service) => service,
        None => d.insert(root, InstanceBuilder::new("MaterialService").with_name("Materials")),
    };
    let base = Variant::Enum(RbxEnum::from_u32(m.base));
    let there = d.dom.descendants_of(service).find(|v| {
        v.class == "MaterialVariant" && v.name == m.name && d.prop(v.referent(), "BaseMaterial").as_ref() == Some(&base)
    });
    if let Some(v) = there {
        return v.referent();
    }
    let mut variant = InstanceBuilder::new("MaterialVariant")
        .with_name(m.name)
        .with_property("BaseMaterial", base)
        .with_property("StudsPerTile", Variant::Float32(m.studs));
    for (key, map) in builtin::VARIANT_MAPS {
        variant.add_property(key, Variant::ContentId(ContentId::from(builtin::address(m, map))));
    }
    d.insert(service, variant)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(d: &Document, r: Ref) -> Vec<Ref> {
        d.dom.get_by_ref(r).map(|i| i.children().to_vec()).unwrap_or_default()
    }

    #[test]
    fn the_material_manager_lists_them_all() {
        let plugin = include_str!("../plugins/MaterialManager/init.server.luau");
        for m in builtin::extras() {
            let base = doc::enum_item_name("Material", m.base).unwrap();
            assert!(plugin.contains(&format!("{{ name = \"{}\", base = \"{base}\", studs = {},", m.name, m.studs)), "{}", m.name);
            // (it makes the address from the name)
            assert_eq!(m.key, m.name.to_lowercase().replace(' ', "-"));
        }
        assert_eq!(plugin.matches(", base = \"").count(), builtin::extras().count());
    }

    #[test]
    fn one_click_is_one_undo_step() {
        let mut d = Document::empty();
        let root = d.dom.root_ref();
        let part = d.dom.insert(root, InstanceBuilder::new("Part").with_property("Color3uint8", Color3uint8::new(163, 162, 165)));
        let painted = d.dom.insert(root, InstanceBuilder::new("Part").with_property("Color3uint8", Color3uint8::new(9, 9, 200)));
        let steps = d.undo_len();
        apply(&mut d, &[part, painted], 1088, Some("Gold"));
        assert_eq!(d.undo_len(), steps + 1);
        let service = d.find_child(root, "MaterialService").unwrap();
        let made = children(&d, service)[0];
        assert!(is_ours(&d, made));
        assert_eq!(d.prop(part, "MaterialVariant"), Some(Variant::String("Gold".into())));
        assert_eq!(d.prop(part, "Color3uint8"), Some(Variant::Color3uint8(Color3uint8::new(255, 255, 255))));
        assert_eq!(d.prop(painted, "Color3uint8"), Some(Variant::Color3uint8(Color3uint8::new(9, 9, 200))));
        // A second time: the same variant again.
        apply(&mut d, &[painted], 1088, Some("Gold"));
        assert_eq!(children(&d, service).len(), 1);
        // Back to a plain one.
        apply(&mut d, &[part], 848, None);
        assert_eq!(d.prop(part, "MaterialVariant"), Some(Variant::String(String::new())));
        for _ in 0..3 {
            d.undo();
        }
        assert_eq!(d.prop(part, "Color3uint8"), Some(Variant::Color3uint8(Color3uint8::new(163, 162, 165))));
        assert!(d.find_child(root, "MaterialService").is_none_or(|s| children(&d, s).is_empty()));
    }
}
