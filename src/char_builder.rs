//! Puts characters in the place: the player model (player_model.rs), standing
//! where the camera looks or as every player's character.

use eframe::egui::{self, RichText};
use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder};

use crate::app::Editor;
use renge_core::math::Xform;
use renge_core::{default_scripts, doc, mech};
use renge_engine::rig::RigType;
use renge_engine::{player_model, theme};

/// Where the character goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Workspace,
    StarterCharacter,
}

pub struct CharBuilder {
    pub open: bool,
    pub color: [u8; 3],
    pub anchored: bool,
    pub animate: bool,
    pub target: Target,
    pub name: String,
    /// Where characters were put (a new one at the same spot steps aside).
    placed: Vec<glam::Vec3>,
}

impl Default for CharBuilder {
    fn default() -> Self {
        CharBuilder {
            open: false,
            color: mech::PLAYER_COLOR,
            anchored: false,
            animate: true,
            target: Target::Workspace,
            name: String::new(),
            placed: Vec::new(),
        }
    }
}

/// A character on its own: its feet at `ground`, facing along (cos, sin) of
/// `yaw`. Not a player's one, it moves by itself, so its Animate runs in the
/// Workspace too.
fn build(chars: &CharBuilder, ground: glam::Vec3, yaw: f32) -> (doc::Document, Ref) {
    let starter = chars.target == Target::StarterCharacter;
    let name = match chars.name.trim() {
        _ if starter => "StarterCharacter",
        "" => "Character",
        name => name,
    };
    let mut d = doc::Document::empty();
    let root = d.dom.root_ref();
    let humanoid = InstanceBuilder::new("Humanoid")
        .with_name("Humanoid")
        .with_child(InstanceBuilder::new("Animator").with_name("Animator"));
    let m = player_model::insert(&mut d.dom, root, name, chars.color, humanoid);
    if starter {
        default_scripts::insert_character_scripts(&mut d, m, RigType::Skinned);
    } else if chars.animate {
        default_scripts::insert_npc_animate(&mut d, m);
    }
    let turn = glam::Mat3::from_rotation_y(-yaw - std::f32::consts::FRAC_PI_2);
    let parts: Vec<Ref> = d.dom.descendants_of(m).filter(|i| doc::is_a(&i.class, "BasePart")).map(|i| i.referent()).collect();
    for p in parts {
        let Some(i) = d.dom.get_by_ref_mut(p) else { continue };
        if let Some(Variant::CFrame(c)) = i.properties.get(&ustr("CFrame")) {
            let x = Xform::from_cframe(c);
            let there = Xform { pos: ground + turn * x.pos, rot: turn * x.rot }.to_cframe();
            i.properties.insert(ustr("CFrame"), Variant::CFrame(there));
        }
        if i.name == "HumanoidRootPart" {
            i.properties.insert(ustr("Anchored"), Variant::Bool(chars.anchored && !starter));
            let pivot = i.properties.get(&ustr("CFrame")).cloned();
            if let (Some(Variant::CFrame(c)), Some(m)) = (pivot, d.dom.get_by_ref_mut(m)) {
                m.properties.insert(ustr("WorldPivotData"), Variant::OptionalCFrame(Some(c)));
            }
        }
    }
    (d, m)
}

impl Editor {
    pub fn toggle_character_builder(&mut self) {
        self.chars.open = !self.chars.open;
    }

    /// `character:insert` and `character:starter`, from menus and scripts.
    pub fn character_action(&mut self, what: &str) {
        self.chars.target = match what {
            "starter" => Target::StarterCharacter,
            "insert" => Target::Workspace,
            _ => return self.warn(format!("character: unknown action {what:?}")),
        };
        self.insert_character();
        self.chars.target = Target::Workspace;
    }

    fn insert_character(&mut self) {
        if self.game.play.is_some() {
            self.warn("Stop the playtest to insert a character");
            return;
        }
        let starter = self.chars.target == Target::StarterCharacter;
        let mut at = self.spawn_point(glam::Vec3::ZERO);
        if !starter {
            let ahead = self.game.cam.forward();
            let right = glam::Vec3::new(-ahead.z, 0.0, ahead.x).normalize_or(glam::Vec3::X);
            while self.chars.placed.iter().any(|p| (*p - at).length() < 3.0) {
                at += right * 4.0;
            }
            self.chars.placed.push(at);
        }
        let to_camera = self.game.cam.pos - at;
        let (built, m) = build(&self.chars, at, to_camera.z.atan2(to_camera.x));
        let bytes = match built.encode(&[m], false) {
            Ok(b) => b,
            Err(e) => return self.error(format!("Could not build the character: {e}")),
        };
        let parent = if starter {
            let root = self.game.doc.dom.root_ref();
            let Some(sp) = self.game.doc.find_child(root, "StarterPlayer") else {
                return self.error("This place has no DefaultPlayer");
            };
            if let Some(old) = self.game.doc.child_named(sp, "StarterCharacter") {
                self.game.doc.remove(&[old]);
            }
            sp
        } else {
            self.game.doc.workspace().unwrap_or_else(|| self.game.doc.default_parent())
        };
        let made = self.game.doc.paste(&bytes, parent, "Insert character");
        self.select_created(made);
        self.info(if starter {
            "Players now spawn as DefaultPlayer.StarterCharacter: change it as you like, or delete it for the usual one"
        } else {
            "Inserted a character"
        });
    }

    /// The Character window.
    pub fn character_builder_window(&mut self, ctx: &egui::Context) {
        if !self.chars.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Character")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(290.0)
            .show(ctx, |ui| self.character_builder_ui(ui));
        self.chars.open &= open;
    }

    fn character_builder_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("A person with a skeleton, ready for the built-in animations and your own.")
                .color(theme::text_dim()),
        );
        ui.add_space(8.0);
        let chars = &mut self.chars;
        let starter = chars.target == Target::StarterCharacter;
        ui.horizontal(|ui| {
            ui.radio_value(&mut chars.target, Target::Workspace, "In the scene");
            ui.radio_value(&mut chars.target, Target::StarterCharacter, "As the players")
                .on_hover_text("Every player spawns as this one (DefaultPlayer.StarterCharacter)");
        });
        ui.add_space(6.0);
        egui::Grid::new("character_options").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Colour");
            ui.color_edit_button_srgb(&mut chars.color);
            ui.end_row();
            if !starter {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut chars.name).hint_text("Character").desired_width(150.0));
                ui.end_row();
                ui.label("Animated");
                ui.checkbox(&mut chars.animate, "").on_hover_text("Stands, walks and jumps as its Humanoid moves");
                ui.end_row();
                ui.label("Anchored");
                ui.checkbox(&mut chars.anchored, "").on_hover_text("Nothing moves it: good for a statue or a shopkeeper");
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        let label = if starter { "Use for players" } else { "Insert" };
        if ui.add_enabled(self.game.play.is_none(), egui::Button::new(label)).clicked() {
            self.insert_character();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::types::Color3uint8;

    #[test]
    fn a_character_stands_where_it_is_put_and_saves() {
        let mut chars = CharBuilder { color: [200, 40, 40], ..Default::default() };
        for (target, class) in [(Target::Workspace, "Script"), (Target::StarterCharacter, "LocalScript")] {
            chars.target = target;
            let (built, m) = build(&chars, glam::Vec3::new(5.0, 1.0, -3.0), 0.0);
            let bytes = built.encode(&[m], false).unwrap();
            let d = doc::Document::from_weak_dom(doc::Document::decode(&bytes).unwrap());
            let m = d.dom.root().children()[0];
            assert!(player_model::is_player_model(&d, m));
            assert_eq!(d.class_of(d.child_named(m, "Animate").unwrap()).as_deref(), Some(class));
            let root = d.child_named(m, "HumanoidRootPart").unwrap();
            let Some(Variant::CFrame(c)) = d.prop(root, "CFrame") else { panic!() };
            let x = Xform::from_cframe(&c);
            assert!((x.pos - glam::Vec3::new(5.0, 4.0, -3.0)).length() < 1e-4, "{:?}", x.pos);
            // (yaw 0 looks along +X)
            assert!((x.rot * glam::Vec3::NEG_Z - glam::Vec3::X).length() < 1e-4);
            let body = d.child_named(m, player_model::BODY).unwrap();
            assert_eq!(d.prop(body, "Color"), Some(Variant::Color3uint8(Color3uint8::new(200, 40, 40))));
        }
    }
}
