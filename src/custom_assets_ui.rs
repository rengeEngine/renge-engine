//! Bringing in a project's own materials and animations. Meshes, pictures and
//! sounds come through File > Import (renge-core's asset_import.rs); what
//! is made here is stored with the place the same way (custom_assets.rs).
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use egui::RichText;
use rbx_dom_weak::types::{ContentId, Enum as RbxEnum, Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder};
use renge_core::custom_assets::{self, Animation, MATERIAL_MAPS};
use renge_core::doc::{self, Document};
use renge_core::mech::MATERIAL_STUDS_PER_TILE;
use renge_core::{asset_import, texture};
use renge_engine::theme;

use crate::app::Editor;
use crate::file_dialog::{Kind, Purpose};

/// What each picture of a material is for, in the order of `MATERIAL_MAPS`.
const MAPS: [(&str, &str); 4] = [
    ("Color", "The picture itself."),
    ("Normal", "Bumps and grooves. OpenGL style: green points up."),
    ("Roughness", "Black is shiny, white is matte."),
    ("Metalness", "White is metal, black isn't."),
];

/// The materials a new one can stand on: it sounds and slides like it.
const BASES: &[&str] = &[
    "Plastic", "SmoothPlastic", "Asphalt", "Basalt", "Brick", "Cardboard", "Carpet", "CeramicTiles", "ClayRoofTiles",
    "Cobblestone", "Concrete", "CorrodedMetal", "CrackedLava", "DiamondPlate", "Fabric", "Foil", "Glacier", "Granite",
    "Grass", "Ground", "Ice", "LeafyGrass", "Leather", "Limestone", "Marble", "Metal", "Mud", "Pavement", "Pebble",
    "Plaster", "Rock", "RoofShingles", "Rubber", "Salt", "Sand", "Sandstone", "Slate", "Snow", "Wood", "WoodPlanks",
];

struct Picture {
    file: String,
    uri: String,
    size: [u32; 2],
    shown: egui::TextureHandle,
}

struct Draft {
    name: String,
    base: &'static str,
    maps: [Option<Picture>; 4],
    studs_per_tile: f32,
    organic: bool,
    apply: bool,
    error: Option<String>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            name: String::new(),
            base: "Plastic",
            maps: Default::default(),
            studs_per_tile: MATERIAL_STUDS_PER_TILE,
            organic: false,
            apply: true,
            error: None,
        }
    }
}

#[derive(Default)]
pub struct CustomAssetsUi {
    material: Option<Draft>,
    /// An animation file being read, for the document it was picked for.
    reading: Option<(u64, PathBuf, Receiver<Result<Vec<Animation>, String>>)>,
}

fn child_named(d: &Document, parent: Ref, name: &str) -> Option<Ref> {
    let children = d.dom.get_by_ref(parent)?.children();
    children.iter().copied().find(|c| d.dom.get_by_ref(*c).is_some_and(|i| i.name == name))
}

/// Puts Animations that play `made` where scripts on both sides
/// find them, as one undo step. One of the same name gets the new clip, so
/// what already plays it plays the new one.
pub(crate) fn add_animations(d: &mut Document, made: &[Animation]) -> Vec<Ref> {
    let before = d.undo_len();
    let root = d.dom.root_ref();
    let storage = d.find_child(root, "ReplicatedStorage").unwrap_or_else(|| d.default_parent());
    let folder = match child_named(d, storage, "Animations") {
        Some(folder) => folder,
        None => d.insert(storage, InstanceBuilder::new("Folder").with_name("Animations")),
    };
    let key = ustr("AnimationId");
    let mut refs = Vec::new();
    for animation in made {
        let old = child_named(d, folder, &animation.name).filter(|&r| d.class_of(r).is_some_and(|c| c == "Animation"));
        let r = match old {
            Some(old) => {
                d.set_props("Replace animation", vec![(old, key, animation.id())], None);
                old
            }
            None => {
                let new = InstanceBuilder::new("Animation").with_name(animation.name.clone());
                d.insert(folder, new.with_property(key, animation.id()))
            }
        };
        refs.push(r);
    }
    d.squash_undo_since(before, "Add animations");
    refs
}

/// A MaterialVariant with these pictures (`MATERIAL_MAPS`' order), and the
/// selected parts made of it.
fn add_material(d: &mut Document, draft: &Draft, parts: &[Ref]) -> Ref {
    let base = Variant::Enum(RbxEnum::from_u32(doc::enum_item_value("Material", draft.base).unwrap_or(256)));
    let mut material = InstanceBuilder::new("MaterialVariant")
        .with_property("BaseMaterial", base)
        .with_property("MaterialPattern", Variant::Enum(RbxEnum::from_u32(draft.organic as u32)))
        .with_property("StudsPerTile", Variant::Float32(draft.studs_per_tile));
    for ((key, _), picture) in MATERIAL_MAPS.iter().zip(&draft.maps) {
        if let Some(p) = picture {
            material.add_property(*key, Variant::ContentId(ContentId::from(p.uri.clone())));
        }
    }
    put_material(d, material, draft.name.trim(), parts)
}

/// Puts a MaterialVariant into MaterialService under a name still free, and
/// makes `parts` of it, as one undo step.
pub(crate) fn put_material(d: &mut Document, material: InstanceBuilder, wanted: &str, parts: &[Ref]) -> Ref {
    let before = d.undo_len();
    let root = d.dom.root_ref();
    let service = match d.find_child(root, "MaterialService") {
        Some(service) => service,
        None => d.insert(root, InstanceBuilder::new("MaterialService").with_name("Materials")),
    };
    let wanted = if wanted.is_empty() { "Material" } else { wanted };
    let mut name = wanted.to_string();
    let mut n = 2;
    while child_named(d, service, &name).is_some() {
        name = format!("{wanted} {n}");
        n += 1;
    }
    let made = d.insert(service, material.with_name(name));
    make_of(d, made, parts);
    d.squash_undo_since(before, "New material");
    made
}

/// Makes `parts` of the MaterialVariant `material`.
pub(crate) fn make_of(d: &mut Document, material: Ref, parts: &[Ref]) {
    let Some(name) = d.dom.get_by_ref(material).map(|i| i.name.clone()) else { return };
    let base = d.prop(material, "BaseMaterial").unwrap_or(Variant::Enum(RbxEnum::from_u32(256)));
    let edits: Vec<_> = parts
        .iter()
        .flat_map(|&p| {
            [(p, ustr("Material"), base.clone()), (p, ustr("MaterialVariant"), Variant::String(name.clone()))]
        })
        .collect();
    if !edits.is_empty() {
        d.set_props("Apply material", edits, None);
    }
}

fn read_picture(ctx: &egui::Context, path: &Path) -> Result<Picture, String> {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(path).map_err(|e| format!("{file}: {e}"))?;
    let image = texture::decode(&bytes).map_err(|e| format!("{file}: {e}"))?;
    let size = [image.width as usize, image.height as usize];
    let shown = ctx.load_texture(
        format!("material_picture_{file}"),
        egui::ColorImage::from_rgba_unmultiplied(size, &image.pixels),
        egui::TextureOptions::LINEAR,
    );
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let uri = custom_assets::register(&format!("material.{ext}"), bytes);
    Ok(Picture { file, uri, size: [image.width, image.height], shown })
}

impl Editor {
    pub(crate) fn open_new_material(&mut self) {
        self.custom_assets.material.get_or_insert_with(Draft::default);
    }

    pub(crate) fn pick_animation_file(&mut self) {
        let d = rfd::AsyncFileDialog::new()
            .set_title("Import Animation")
            .add_filter("Animations", custom_assets::ANIMATION_EXTENSIONS);
        self.dialogs.start(Purpose::ImportAnimation, d, Kind::PickFile);
    }

    /// Reads the animations of `path` on a thread; `custom_assets_ui` adds
    /// them.
    pub(crate) fn import_animation_file(&mut self, path: PathBuf) {
        let (tx, rx) = channel();
        let file = path.clone();
        std::thread::spawn(move || drop(tx.send(custom_assets::import_animations(&file))));
        self.custom_assets.reading = Some((self.game.doc.id, path, rx));
    }

    /// A picture for the material being made. The others of its set come
    /// along when their names say so, into places still empty.
    pub(crate) fn material_picture(&mut self, map: usize, path: &Path) {
        let Some(ctx) = self.dialogs.ctx.clone() else { return };
        let Some(draft) = &mut self.custom_assets.material else { return };
        draft.error = None;
        match read_picture(&ctx, path) {
            Ok(p) => draft.maps[map] = Some(p),
            Err(e) => {
                draft.error = Some(e);
                return;
            }
        }
        let mut set = custom_assets::sibling_maps(path);
        if set.remove(MATERIAL_MAPS[map].0).is_some() {
            for (slot, (key, _)) in draft.maps.iter_mut().zip(MATERIAL_MAPS) {
                if slot.is_none() {
                    *slot = set.get(key).and_then(|file| read_picture(&ctx, file).ok());
                }
            }
        }
        if draft.name.is_empty() {
            draft.name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        }
    }

    pub(crate) fn custom_assets_ui(&mut self, ctx: &egui::Context) {
        self.poll_animation_import(ctx);
        self.new_material_window(ctx);
    }

    fn poll_animation_import(&mut self, ctx: &egui::Context) {
        let Some((doc, path, rx)) = &self.custom_assets.reading else { return };
        let Ok(result) = rx.try_recv() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let same = *doc == self.game.doc.id && self.game.play.is_none();
        self.custom_assets.reading = None;
        match result {
            Err(e) => self.error(format!("Import Animation: {e}")),
            Ok(_) if !same => self.warn(format!("{name} was not imported: the place it was for is no longer open for editing")),
            Ok(made) => {
                let names: Vec<&str> = made.iter().map(|a| a.name.as_str()).collect();
                let refs = add_animations(&mut self.game.doc, &made);
                self.info(format!(
                    "Imported {} into SharedAssets.Animations. Play one with animator:LoadAnimation(animation):Play()",
                    names.join(", ")
                ));
                self.select(refs);
            }
        }
    }

    fn new_material_window(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.custom_assets.material.take() else { return };
        let parts: Vec<Ref> = self
            .game
            .doc
            .selection
            .iter()
            .copied()
            .filter(|&r| self.game.doc.class_of(r).is_some_and(|c| doc::is_a(&c, "BasePart") && c != "Terrain"))
            .collect();
        let editing = self.game.play.is_none();
        let (mut open, mut create, mut pick) = (true, false, None);
        let shown = egui::Window::new("New Material")
            .id(egui::Id::new("new_material_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(ctx.content_rect().center() - egui::vec2(190.0, 210.0))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                egui::Grid::new("new_material_fields").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut draft.name).hint_text("Material").desired_width(250.0));
                    ui.end_row();
                    ui.label("Based on").on_hover_text("Parts of it sound and slide like this one");
                    egui::ComboBox::from_id_salt("new_material_base").selected_text(draft.base).width(160.0).show_ui(
                        ui,
                        |ui| {
                            for &base in BASES {
                                ui.selectable_value(&mut draft.base, base, base);
                            }
                        },
                    );
                    ui.end_row();
                    for (i, ((label, about), slot)) in MAPS.iter().zip(&mut draft.maps).enumerate() {
                        ui.label(*label).on_hover_text(*about);
                        let row = egui::Layout::left_to_right(egui::Align::Center);
                        ui.allocate_ui_with_layout(egui::vec2(250.0, 48.0), row, |ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                            match slot {
                                Some(p) => {
                                    egui::Image::new((p.shown.id(), rect.size())).paint_at(ui, rect);
                                }
                                None => {
                                    let stroke = egui::Stroke::new(1.0, theme::text_dim());
                                    ui.painter().rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
                                }
                            }
                            ui.vertical(|ui| {
                                match slot {
                                    Some(p) => {
                                        ui.add(egui::Label::new(&p.file).truncate())
                                            .on_hover_text(format!("{} ({}×{})", p.file, p.size[0], p.size[1]))
                                    }
                                    None => ui.label(RichText::new(if i == 0 { "No picture" } else { "None" }).color(theme::text_dim())),
                                };
                                ui.horizontal(|ui| {
                                    if ui.small_button("Choose…").clicked() {
                                        pick = Some(i);
                                    }
                                    if slot.is_some() && ui.small_button("Remove").clicked() {
                                        *slot = None;
                                    }
                                });
                            });
                        });
                        ui.end_row();
                    }
                    ui.label("Studs per tile").on_hover_text("How large one copy of the picture is on a part");
                    ui.add(egui::DragValue::new(&mut draft.studs_per_tile).range(0.1..=1000.0).speed(0.1));
                    ui.end_row();
                });
                ui.checkbox(&mut draft.organic, "Hide repetition").on_hover_text("For grass, dirt and the like");
                let count = parts.len();
                let label = match count {
                    1 => "Apply to the selected part".to_string(),
                    n => format!("Apply to the {n} selected parts"),
                };
                if count > 0 {
                    ui.checkbox(&mut draft.apply, label);
                }
                if let Some(e) = &draft.error {
                    ui.colored_label(theme::error(), e);
                }
                ui.add_space(4.0);
                let ready = editing && draft.maps.iter().any(Option::is_some);
                let button = ui.add_enabled(ready, egui::Button::new("Create"));
                create = button.on_disabled_hover_text("Choose a picture first").clicked();
            });
        if let Some(w) = shown {
            self.ui_rects.insert("material.window", w.response.rect);
        }
        if let Some(map) = pick {
            let d = rfd::AsyncFileDialog::new()
                .set_title(format!("{} picture", MAPS[map].0))
                .add_filter("Images", asset_import::IMAGE_EXTENSIONS);
            self.dialogs.start(Purpose::MaterialPicture(map), d, Kind::PickFile);
        }
        if create {
            let apply: &[Ref] = if draft.apply { &parts } else { &[] };
            let made = add_material(&mut self.game.doc, &draft, apply);
            let name = self.game.doc.dom.get_by_ref(made).map(|i| i.name.clone()).unwrap_or_default();
            self.info(format!("Created {name} in Materials. Pick it for a part with its MaterialVariant property"));
            // (parts just painted stay selected, to be seen)
            if apply.is_empty() {
                self.select(vec![made]);
            }
        } else if open {
            self.custom_assets.material = Some(draft);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reimported_animation_replaces_the_old_one_in_one_undo_step() {
        let mut d = Document::new_place();
        let made = |bytes: &[u8]| [Animation::new("Wave", bytes.to_vec())];
        let first = add_animations(&mut d, &made(b"first"));
        let id = d.prop(first[0], "AnimationId");
        assert_eq!(add_animations(&mut d, &made(b"second")), first);
        assert_ne!(d.prop(first[0], "AnimationId"), id);
        d.undo();
        assert_eq!(d.prop(first[0], "AnimationId"), id);
        d.undo();
        assert!(!d.exists(first[0]));
        let storage = d.find_child(d.dom.root_ref(), "ReplicatedStorage").unwrap();
        assert!(child_named(&d, storage, "Animations").is_none());
    }

    #[test]
    fn a_material_lands_on_the_selected_parts_and_undoes_at_once() {
        let mut d = Document::new_place();
        let part = d.find_named(d.dom.root_ref(), "Baseplate").unwrap();
        let old = d.prop(part, "Material");
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("renge-material-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("bricks_color.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 60, 40, 255])).save(&png).unwrap();
        let picture = read_picture(&ctx, &png).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let uri = picture.uri.clone();
        let mut draft = Draft { name: "Bricks".into(), base: "Brick", ..Default::default() };
        draft.maps[0] = Some(picture);
        let made = add_material(&mut d, &draft, &[part]);
        assert_eq!(d.prop(part, "MaterialVariant"), Some(Variant::String("Bricks".into())));
        assert_eq!(d.prop(part, "Material"), d.prop(made, "BaseMaterial"));
        let color = d.dom.get_by_ref(made).unwrap().properties.values().filter_map(custom_assets::import_uri).next();
        assert_eq!(color, Some(uri.as_str()));
        let again = add_material(&mut d, &draft, &[]);
        assert_eq!(d.dom.get_by_ref(again).unwrap().name, "Bricks 2");
        d.undo();
        d.undo();
        assert!(!d.exists(made));
        assert_eq!(d.prop(part, "Material"), old);
    }

    /// Every base offered is a material there is.
    #[test]
    fn bases_are_materials() {
        for base in BASES {
            assert!(doc::enum_item_value("Material", base).is_some(), "{base}");
        }
    }
}
