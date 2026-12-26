//! Character Settings: the colour of the players, how they move and what they
//! play for each thing they do. Kept in StarterPlayer.Character (renge-core's
//! default_scripts.rs `CHARACTER_SETTINGS`), so a script or the Explorer can
//! change the same things.

use eframe::egui::{self, RichText};
use rbx_dom_weak::types::{Attributes, Color3, ContentId, Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder};

use crate::app::Editor;
use renge_core::doc::Document;
use renge_core::source_move::{self, SourceMove};
use renge_core::{anim_graph, character, default_scripts, mech};
use renge_engine::theme;

/// What each slot is for, in the order shown.
pub(crate) const SLOTS: &[(&str, &str, &str)] = &[
    ("idle", "Standing", "Nothing pressed"),
    ("walk", "Walking", "Slow going, under about 10 studs a second"),
    ("run", "Running", "The usual WalkSpeed of 16"),
    ("sprint", "Sprinting", "Faster than running: 20 studs a second and more"),
    ("jump", "Jumping", "From the ground up"),
    ("fall", "Falling", "In the air until it lands"),
    ("land", "Landing", "Coming down on both feet"),
    ("climb", "Climbing", "On a ladder or truss"),
    ("swim", "Swimming", "Moving in water"),
    ("swimidle", "Treading water", "Still in water"),
    ("sit", "Sitting", "In a Seat or VehicleSeat"),
    ("toolnone", "Holding a tool", "The arm with the tool in its hand"),
    ("toolslash", "Tool slash", "A tool asking for a slash"),
    ("toollunge", "Tool lunge", "A tool asking for a lunge"),
    ("death", "Dying", "Health at zero"),
];

/// The slots whose clip says how fast it walks.
const GAITS: &[&str] = &["walk", "run", "sprint"];

/// An animation to choose: what it is called and its AnimationId.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    pub name: String,
    pub uri: String,
}

fn uri_of(d: &Document, animation: Ref) -> Option<String> {
    match d.prop(animation, "AnimationId")? {
        Variant::ContentId(c) if !c.as_str().is_empty() => Some(c.as_str().to_string()),
        _ => None,
    }
}

/// The Animations of the place itself, by name.
pub fn own_animations(d: &Document) -> Vec<Choice> {
    let Some(storage) = d.find_child(d.dom.root_ref(), "ReplicatedStorage") else { return Vec::new() };
    let mut own: Vec<Choice> = d
        .dom
        .descendants_of(storage)
        .filter(|i| i.class == "Animation")
        .filter_map(|i| Some(Choice { name: i.name.clone(), uri: uri_of(d, i.referent())? }))
        .collect();
    own.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    own
}

/// "sword-slash-1" as people read it.
pub fn title(name: &str) -> String {
    let spaced = name.replace('-', " ");
    let mut c = spaced.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// The place's choice for `slot`: its Animation, if it made one.
fn chosen(d: &Document, slot: &str) -> Option<Ref> {
    let settings = default_scripts::character_settings(d)?;
    d.dom.get_by_ref(settings)?.children().iter().copied().find(|c| {
        d.dom.get_by_ref(*c).is_some_and(|i| i.name == slot && i.class == "Animation")
    })
}

fn speed_of(d: &Document, animation: Ref) -> Option<f64> {
    match d.prop(animation, "Attributes")? {
        Variant::Attributes(a) => match a.get("Speed")? {
            Variant::Float64(v) => Some(*v),
            Variant::Float32(v) => Some(*v as f64),
            _ => None,
        },
        _ => None,
    }
}

fn settings_folder(d: &mut Document) -> Option<Ref> {
    if let Some(found) = default_scripts::character_settings(d) {
        return Some(found);
    }
    let sp = d.find_child(d.dom.root_ref(), "StarterPlayer")?;
    Some(d.insert(sp, InstanceBuilder::new("Folder").with_name(default_scripts::CHARACTER_SETTINGS)))
}

/// Gives `slot` an animation, or the usual one back. One undo step.
pub fn choose(d: &mut Document, slot: &str, choice: Option<&Choice>, speed: Option<f64>) {
    let before = d.undo_len();
    // (however many the slot held: this window gives it one)
    while let Some(old) = chosen(d, slot) {
        d.remove(&[old]);
    }
    if let Some((choice, folder)) = choice.and_then(|c| Some((c, settings_folder(d)?))) {
        let mut made = InstanceBuilder::new("Animation")
            .with_name(slot)
            .with_property("AnimationId", ContentId::from(choice.uri.as_str()));
        if let Some(speed) = speed {
            let mut attributes = Attributes::new();
            attributes.insert("Speed".into(), Variant::Float64(speed));
            made.add_property("Attributes", attributes);
        }
        d.insert(folder, made);
    }
    d.squash_undo_since(before, "Character animation");
}

/// Sets one attribute of the settings folder, or takes it away. One undo step.
fn set_attribute(d: &mut Document, label: &str, name: &str, value: Option<Variant>) {
    let before = d.undo_len();
    if value.is_none() && default_scripts::character_settings(d).is_none() {
        return;
    }
    let Some(folder) = settings_folder(d) else { return };
    let mut attributes = match d.prop(folder, "Attributes") {
        Some(Variant::Attributes(a)) => a,
        _ => Attributes::new(),
    };
    match value {
        Some(value) => drop(attributes.insert(name.into(), value)),
        None => drop(attributes.remove(name)),
    }
    d.set_props(label, vec![(folder, ustr("Attributes"), Variant::Attributes(attributes))], Some(format!("character.{name}")));
    d.squash_undo_since(before, label);
}

fn set_color(d: &mut Document, color: [u8; 3]) {
    let [r, g, b] = color.map(|c| c as f32 / 255.0);
    set_attribute(d, "Character colour", "Color", Some(Variant::Color3(Color3::new(r, g, b))));
}

/// A number of source_move.rs to tune: its attribute, how it is shown, what
/// it does, its usual value and its range.
type Tuning = (&'static str, &'static str, &'static str, f32, std::ops::RangeInclusive<f32>);

fn tunings() -> [Tuning; 8] {
    use mech::*;
    [
        ("Acceleration", "Acceleration", "How quickly running speeds up", SOURCE_ACCELERATE, 0.0..=100.0),
        ("Friction", "Friction", "How quickly the ground slows you. Lower slides further", SOURCE_FRICTION, 0.0..=50.0),
        ("StopSpeed", "Stopping speed", "Friction stops you outright below this share of WalkSpeed", SOURCE_STOP_SPEED, 0.0..=2.0),
        ("AirAcceleration", "Air acceleration", "How quickly the air answers. 100 makes strafing and surfing easy", SOURCE_AIR_ACCELERATE, 0.0..=1000.0),
        ("AirSpeed", "Strafe gain", "How much a strafe can add in one direction, as a share of WalkSpeed", SOURCE_AIR_SPEED, 0.0..=2.0),
        ("MaxSpeed", "Strafe limit", "Strafing gains nothing past this many times WalkSpeed. 0 is no limit", SOURCE_MAX_SPEED, 0.0..=20.0),
        ("SurfAngle", "Surf angle", "Slopes steeper than this many degrees are surfed on", SOURCE_SURF_ANGLE, 1.0..=90.0),
        ("AutoHop", "Hold to hop", "Holding jump jumps again on landing", 1.0, 0.0..=1.0),
    ]
}

/// The attribute as the place has it.
fn attribute(d: &Document, name: &str) -> Option<Variant> {
    match d.prop(default_scripts::character_settings(d)?, "Attributes")? {
        Variant::Attributes(a) => a.get(name).cloned(),
        _ => None,
    }
}

/// (gives back where its fold is, for the pictures of the editor)
fn movement_ui(ui: &mut egui::Ui, d: &mut Document) -> Option<egui::Rect> {
    let source = SourceMove::for_players(d).is_some();
    ui.horizontal(|ui| {
        ui.label("Movement");
        egui::ComboBox::from_id_salt("character_movement")
            .selected_text(if source { "Source" } else { "Classic" })
            .show_ui(ui, |ui| {
                let about = "Builds up speed, slides to a stop, strafes, hops and surfs";
                if ui.selectable_label(source, "Source (usual)").on_hover_text(about).clicked() {
                    set_attribute(d, "Player movement", source_move::STYLE, None);
                }
                let about = "Starts and stops at once, with full control in the air";
                if ui.selectable_label(!source, "Classic").on_hover_text(about).clicked() {
                    let classic = Variant::String(source_move::CLASSIC.into());
                    set_attribute(d, "Player movement", source_move::STYLE, Some(classic));
                }
            });
    });
    if !source {
        return None;
    }
    let fold = egui::CollapsingHeader::new("Fine-tune movement").id_salt("character_tuning").show(ui, |ui| {
        egui::Grid::new("character_tuning_grid").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
            for (name, label, about, usual, range) in tunings() {
                ui.label(label).on_hover_text(about);
                let mine = attribute(d, name);
                let mut set = None;
                if name == "AutoHop" {
                    let mut on = !matches!(mine, Some(Variant::Bool(false)));
                    if ui.checkbox(&mut on, "").changed() {
                        set = Some((!on).then_some(Variant::Bool(false)));
                    }
                } else {
                    let mut value = match &mine {
                        Some(Variant::Float64(v)) => *v as f32,
                        Some(Variant::Float32(v)) => *v,
                        _ => usual,
                    };
                    let speed = (usual * 0.01).max(0.005);
                    if ui.add(egui::DragValue::new(&mut value).range(range).speed(speed).max_decimals(2)).changed() {
                        // (as shown, not the f32's own digits)
                        let value = (value as f64 * 100.0).round() / 100.0;
                        set = Some(Some(Variant::Float64(value)));
                    }
                }
                if mine.is_some() && ui.small_button("Reset").clicked() {
                    set = Some(None);
                }
                if let Some(value) = set {
                    set_attribute(d, "Player movement", name, value);
                }
                ui.end_row();
            }
        });
    });
    Some(fold.header_response.rect)
}

/// How fast a choice walks as made: known for the built-in ones.
pub(crate) fn natural_speed(slot: &str, uri: &str) -> Option<f64> {
    GAITS.contains(&slot).then(|| {
        let clip = uri.strip_prefix(character::ANIMATIONS).and_then(character::clip).map(|c| c.speed as f64);
        let usual = match slot {
            "walk" => 6.0,
            "run" => 16.0,
            _ => 24.0,
        };
        (clip.filter(|s| *s > 0.0).unwrap_or(usual) * 10.0).round() / 10.0
    })
}

impl Editor {
    /// What the window and the panel show.
    pub fn character_settings_ui(&mut self, ui: &mut egui::Ui) {
        let editing = self.game.play.is_none();
        if self.game.doc.find_child(self.game.doc.dom.root_ref(), "StarterPlayer").is_none() {
            ui.label(RichText::new("This place has no DefaultPlayer.").color(theme::warn()));
            return;
        }
        ui.label(RichText::new("How players look and move. Saved with the place.").color(theme::text_dim()));
        ui.add_space(8.0);
        ui.add_enabled_ui(editing, |ui| {
            ui.horizontal(|ui| {
                ui.label("Colour");
                let now = default_scripts::character_color(&self.game.doc).unwrap_or(mech::PLAYER_COLOR);
                let mut color = now;
                ui.color_edit_button_srgb(&mut color);
                if color != now {
                    set_color(&mut self.game.doc, color);
                }
            });
            ui.add_space(4.0);
            self.player_graph_row(ui);
            ui.add_space(4.0);
            let own = own_animations(&self.game.doc);
            let mut change: Option<(&str, Option<Choice>, Option<f64>)> = None;
            // Everything but the buttons below scrolls, in a low window.
            let room = (ui.available_height() - 44.0).min(ui.ctx().content_rect().height() - 220.0).max(80.0);
            egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(room).show(ui, |ui| {
                if let Some(fold) = movement_ui(ui, &mut self.game.doc) {
                    self.ui_rects.insert("character.tuning", fold);
                }
                ui.add_space(8.0);
                egui::Grid::new("character_slots").num_columns(3).spacing([12.0, 7.0]).show(ui, |ui| {
                    for (slot, label, about) in SLOTS {
                        ui.label(*label).on_hover_text(*about);
                        let usual = default_scripts::PLAYER_SLOTS.iter().find(|(s, _)| s == slot).map_or("", |(_, c)| c[0]);
                        let mine = chosen(&self.game.doc, slot);
                        let uri = mine.and_then(|m| uri_of(&self.game.doc, m));
                        let shown = match &uri {
                            None => title(usual),
                            Some(u) => own.iter().find(|c| c.uri == *u).map(|c| c.name.clone()).unwrap_or_else(|| {
                                u.strip_prefix(character::ANIMATIONS).map_or_else(|| "Custom".to_string(), title)
                            }),
                        };
                        let r = egui::ComboBox::from_id_salt(("character_slot", slot)).selected_text(shown).width(190.0).show_ui(ui, |ui| {
                            let mut pick = |choice: Option<Choice>| {
                                let speed = choice.as_ref().and_then(|c| natural_speed(slot, &c.uri));
                                change = Some((slot, choice, speed));
                            };
                            if ui.selectable_label(uri.is_none(), format!("{} (usual)", title(usual))).clicked() {
                                pick(None);
                            }
                            if !own.is_empty() {
                                ui.separator();
                                ui.label(RichText::new("Yours").small().color(theme::text_dim()));
                            }
                            for c in &own {
                                if ui.selectable_label(uri.as_ref() == Some(&c.uri), &c.name).clicked() {
                                    pick(Some(c.clone()));
                                }
                            }
                            ui.separator();
                            ui.label(RichText::new("Built in").small().color(theme::text_dim()));
                            for clip in &character::library().clips {
                                let c = Choice { name: title(&clip.name), uri: clip.uri() };
                                if ui.selectable_label(uri.as_ref() == Some(&c.uri), &c.name).clicked() {
                                    pick(Some(c));
                                }
                            }
                        });
                        self.ui_rects.insert(rect_key(slot), r.response.rect);
                        match (mine, uri) {
                            (Some(m), Some(uri)) => {
                                ui.horizontal(|ui| {
                                    if let Some(mut speed) = speed_of(&self.game.doc, m).filter(|_| GAITS.contains(slot)) {
                                        let r = ui
                                            .add(egui::DragValue::new(&mut speed).range(0.5..=100.0).speed(0.1).suffix(" studs/s"))
                                            .on_hover_text("How fast the animation itself moves. Raise it if the feet go too quickly, lower it if they slide.");
                                        if r.changed() {
                                            change = Some((slot, Some(Choice { name: String::new(), uri }), Some(speed)));
                                        }
                                    }
                                    if ui.small_button("Reset").clicked() {
                                        change = Some((slot, None, None));
                                    }
                                });
                            }
                            _ => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some((slot, choice, speed)) = change {
                choose(&mut self.game.doc, slot, choice.as_ref(), speed);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Import animation…").on_hover_text("FBX, glTF or GLB").clicked() {
                    self.pick_animation_file();
                }
                if ui.button("Add a character…").clicked() {
                    self.chars.open = true;
                }
            });
        });
        if !editing {
            ui.add_space(6.0);
            ui.label(RichText::new("Stop the game to change these.").small().color(theme::text_dim()));
        }
    }
}

impl Editor {
    /// The graph the players move by, in place of the animations below.
    fn player_graph_row(&mut self, ui: &mut egui::Ui) {
        let now = default_scripts::character_graph(&self.game.doc);
        ui.horizontal(|ui| {
            ui.label("Animations").on_hover_text("One for each thing they do, or an animation graph that mixes them");
            let shown = now.map_or_else(|| "One for each below".into(), |g| anim_graph::name(&self.game.doc, g));
            let mut to = now;
            egui::ComboBox::from_id_salt("character_graph").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut to, None, "One for each below");
                for g in anim_graph::graphs(&self.game.doc) {
                    ui.selectable_value(&mut to, Some(g), anim_graph::name(&self.game.doc, g));
                }
            });
            if to != now {
                anim_graph::use_for_players(&mut self.game.doc, to);
            }
            if ui.button(if now.is_some() { "Open graph" } else { "Graph…" }).clicked() {
                self.open_animation_graph(now);
            }
        });
    }
}

fn rect_key(slot: &str) -> &'static str {
    match slot {
        "idle" => "character.idle",
        "run" => "character.run",
        _ => "character.slot",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_in_the_place_and_undone_in_one_step() {
        let mut d = Document::new_place();
        assert_eq!(chosen(&d, "run"), None);
        let walk = Choice { name: "Zombie walk".into(), uri: "renge://animations/zombie-walk".into() };
        let speed = natural_speed("run", &walk.uri);
        assert_eq!(speed, Some(2.8));
        choose(&mut d, "run", Some(&walk), speed);
        choose(&mut d, "run", Some(&walk), Some(5.0));
        let settings = default_scripts::character_settings(&d).unwrap();
        assert_eq!(d.dom.get_by_ref(settings).unwrap().children().len(), 1);
        let run = chosen(&d, "run").unwrap();
        assert_eq!((uri_of(&d, run), speed_of(&d, run)), (Some(walk.uri.clone()), Some(5.0)));
        d.undo();
        assert_eq!(chosen(&d, "run").and_then(|r| speed_of(&d, r)), Some(2.8));
        d.undo();
        assert_eq!(default_scripts::character_settings(&d), None);

        set_color(&mut d, [255, 0, 102]);
        assert_eq!(default_scripts::character_color(&d), Some([255, 0, 102]));
        choose(&mut d, "idle", Some(&walk), natural_speed("idle", &walk.uri));
        choose(&mut d, "idle", None, None);
        assert_eq!(chosen(&d, "idle"), None);
        assert_eq!(default_scripts::character_color(&d), Some([255, 0, 102]));
    }

    #[test]
    fn movement_is_set_for_the_place_and_undone() {
        let mut d = Document::new_place();
        assert_eq!(SourceMove::for_players(&d), Some(SourceMove::default()));
        set_attribute(&mut d, "Player movement", "Friction", Some(Variant::Float64(2.0)));
        set_color(&mut d, [255, 0, 102]);
        assert_eq!(SourceMove::for_players(&d).unwrap().friction, 2.0);
        set_attribute(&mut d, "Player movement", source_move::STYLE, Some(Variant::String(source_move::CLASSIC.into())));
        assert_eq!(SourceMove::for_players(&d), None);
        d.undo();
        assert_eq!(SourceMove::for_players(&d).unwrap().friction, 2.0);
        set_attribute(&mut d, "Player movement", "Friction", None);
        assert_eq!(SourceMove::for_players(&d), Some(SourceMove::default()));
        assert_eq!(default_scripts::character_color(&d), Some([255, 0, 102]));
        // Every number shown is one the engine reads, with its usual value.
        for (name, _, _, usual, range) in tunings() {
            assert!(range.contains(&usual), "{name}");
            let value = if name == "AutoHop" { Variant::Bool(false) } else { Variant::Float64(usual as f64 * 0.5) };
            set_attribute(&mut d, "Player movement", name, Some(value));
            assert_ne!(SourceMove::for_players(&d), Some(SourceMove::default()), "{name}");
            set_attribute(&mut d, "Player movement", name, None);
        }
    }

    #[test]
    fn every_slot_shown_is_one_the_player_has() {
        for (slot, ..) in SLOTS {
            assert!(default_scripts::PLAYER_SLOTS.iter().any(|(s, _)| s == slot), "{slot}");
        }
        assert_eq!(title("sword-slash-1"), "Sword slash 1");
    }
}
