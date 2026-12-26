//! What the main menu (main_menu.rs) and the in-game menu (game_menu.rs)
//! share: their look, and the settings page.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontFamily, FontId, Rect, Response, RichText, Ui, Vec2};
use renge_core::renge_settings::{self as rs, OptKind, Shown};

use crate::play::game::game_menu::MenuSettings;

pub const ACCENT: Color32 = Color32::from_rgb(64, 132, 246);
pub const TEXT: Color32 = Color32::from_rgb(236, 239, 244);
pub const DIM: Color32 = Color32::from_rgb(158, 166, 178);
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(18, 20, 25, 242);
const CONTROL: Color32 = Color32::from_rgb(44, 49, 59);
const CONTROL_HOVER: Color32 = Color32::from_rgb(60, 67, 80);
pub const BUTTON_H: f32 = 44.0;
const ROW_H: f32 = 34.0;

/// The menus look the same whatever theme the editor has.
pub fn style(ui: &mut Ui) {
    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke.color = Color32::WHITE;
    v.window_fill = PANEL;
    v.panel_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(12, 14, 18);
    v.slider_trailing_fill = true;
    for (w, fill) in [
        (&mut v.widgets.inactive, CONTROL),
        (&mut v.widgets.hovered, CONTROL_HOVER),
        (&mut v.widgets.active, ACCENT),
        (&mut v.widgets.open, CONTROL_HOVER),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = egui::Stroke::NONE;
        w.corner_radius = CornerRadius::same(6);
        w.expansion = 0.0;
    }
    ui.style_mut().visuals = v;
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
    ui.spacing_mut().interact_size.y = 26.0;
    ui.style_mut().interaction.selectable_labels = false;
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// A wide menu button; `main` is the one to press first.
pub fn button(ui: &mut Ui, text: &str, main: bool) -> Response {
    let label = RichText::new(text).size(17.0).color(if main { Color32::WHITE } else { TEXT });
    let mut b = egui::Button::new(label).corner_radius(CornerRadius::same(8));
    if main {
        b = b.fill(ACCENT);
    }
    ui.add_sized(Vec2::new(ui.available_width(), BUTTON_H), b)
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(bold(24.0)));
}

pub fn dim(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(DIM));
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    #[default]
    Graphics,
    Display,
    Audio,
    Controls,
    /// (only in a game that has voice chat)
    Voice,
}

const TABS: [(SettingsTab, &str); 5] = [
    (SettingsTab::Graphics, "Graphics"),
    (SettingsTab::Display, "Display"),
    (SettingsTab::Audio, "Audio"),
    (SettingsTab::Controls, "Controls"),
    (SettingsTab::Voice, "Voice"),
];

/// The Graphics tab: every Performance option a player can change, grouped.
fn graphics_options() -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> {
    rs::PLAYER_OPTIONS.iter().filter(|(group, _)| *group != "Display")
}

/// What a frame of the settings page changed, beyond the graphics options
/// (those are saved here).
#[derive(Default, Debug, PartialEq)]
pub struct Changed {
    pub settings: Option<MenuSettings>,
    pub fullscreen: Option<bool>,
}

/// The settings page, filling `ui`. `rects` gets where the controls were
/// drawn, by name (self-tests click them). `voice`: this game's voice chat,
/// if it has any, and whether to save what the player picks for it.
pub fn settings(
    ui: &mut Ui,
    tab: &mut SettingsTab,
    now: MenuSettings,
    fullscreen: bool,
    voice: Option<(&Arc<renge_engine::voice::Client>, bool)>,
    rects: &mut HashMap<&'static str, Rect>,
) -> Changed {
    let mut changed = Changed::default();
    if voice.is_none() && *tab == SettingsTab::Voice {
        *tab = SettingsTab::default();
    }
    ui.horizontal(|ui| {
        for (t, name) in TABS {
            if t == SettingsTab::Voice && voice.is_none() {
                continue;
            }
            let on = *tab == t;
            let b = egui::Button::new(RichText::new(name).size(15.0).color(if on { Color32::WHITE } else { DIM }))
                .fill(if on { ACCENT } else { Color32::TRANSPARENT });
            if ui.add(b).clicked() {
                *tab = t;
            }
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("menu_settings", *tab as u8)).auto_shrink([false, false]).show(ui, |ui| {
        // (clear of the scroll bar)
        ui.set_max_width((ui.available_width() - 14.0).max(120.0));
        match *tab {
            SettingsTab::Graphics => graphics(ui),
            SettingsTab::Display => {
                let mut full = fullscreen;
                row(ui, "Fullscreen", "", |ui| {
                    if toggle(ui, &mut full).clicked() {
                        changed.fullscreen = Some(full);
                    }
                });
                for (_, keys) in rs::PLAYER_OPTIONS.iter().filter(|(group, _)| *group == "Display") {
                    for key in *keys {
                        option(ui, key);
                    }
                }
            }
            SettingsTab::Audio => {
                let mut volume = (now.volume * 100.0).round();
                row(ui, "Volume", "", |ui| {
                    let r = ui.add(egui::Slider::new(&mut volume, 0.0..=100.0).fixed_decimals(0).suffix("%"));
                    rects.insert("volume", r.rect);
                    if r.changed() {
                        changed.settings = Some(MenuSettings { volume: volume / 100.0, ..now });
                    }
                });
                let mut headphones = now.headphones;
                row(ui, "3D sound for headphones", "Turn it off if you play on loudspeakers.", |ui| {
                    let r = toggle(ui, &mut headphones);
                    rects.insert("headphones", r.rect);
                    if r.clicked() {
                        changed.settings = Some(MenuSettings { headphones, ..now });
                    }
                });
            }
            SettingsTab::Voice => {
                if let Some((voice, keep)) = voice {
                    crate::voice_ui::page(ui, voice, keep, rects);
                }
            }
            SettingsTab::Controls => {
                let mut sensitivity = now.sensitivity;
                row(ui, "Camera sensitivity", "", |ui| {
                    let r = ui.add(egui::Slider::new(&mut sensitivity, 0.2..=4.0).logarithmic(true).fixed_decimals(2));
                    rects.insert("sensitivity", r.rect);
                    if r.changed() {
                        changed.settings = Some(MenuSettings { sensitivity, ..now });
                    }
                });
                let mut inverted = now.inverted;
                row(ui, "Invert camera", "", |ui| {
                    let r = toggle(ui, &mut inverted);
                    rects.insert("inverted", r.rect);
                    if r.clicked() {
                        changed.settings = Some(MenuSettings { inverted, ..now });
                    }
                });
            }
        }
    });
    rs::flush();
    changed
}

fn graphics(ui: &mut Ui) {
    let automatic = rs::performance_value("quality") == "automatic";
    let preset = rs::preset();
    let shown = if automatic { "Automatic" } else { preset.map_or("Custom", |n| rs::PRESETS[n]) };
    row(ui, "Quality", "Automatic changes the quality to keep the game smooth.", |ui| {
        egui::ComboBox::from_id_salt("menu_quality").selected_text(shown).width(150.0).show_ui(ui, |ui| {
            if ui.selectable_label(automatic, "Automatic").clicked() {
                rs::set_choice("quality", "automatic", "automatic");
            }
            for (n, name) in rs::PRESETS.iter().enumerate() {
                if ui.selectable_label(preset == Some(n), *name).clicked() {
                    rs::set_preset(n);
                }
            }
        });
    });
    for (group, keys) in graphics_options() {
        ui.add_space(6.0);
        ui.label(RichText::new(*group).font(bold(14.0)).color(DIM));
        for key in *keys {
            option(ui, key);
        }
    }
}

/// One of renge_settings.rs's Performance options.
fn option(ui: &mut Ui, key: &'static str) {
    let o = rs::opt(key);
    // (what Automatic decides isn't the saved value; the resolution and upscaling are)
    let automatic = !matches!(key, "resolution" | "upscaling")
        && rs::performance_value("quality") == "automatic"
        && rs::PRESET_VALUES.iter().any(|(k, _)| *k == key);
    let fixed = rs::overridden_by(o).is_some();
    let note = if rs::restart_pending(o) { "Restart to apply." } else { "" };
    row(ui, o.label, note, |ui| {
        ui.add_enabled_ui(!fixed, |ui| match (o.kind, rs::shown(o)) {
            (OptKind::Choice(items), Shown::Choice(now)) => {
                let text = if automatic { "Automatic" } else { items[now].1 };
                egui::ComboBox::from_id_salt(("menu_option", key)).selected_text(text).width(150.0).show_ui(ui, |ui| {
                    for (n, (id, name)) in items.iter().enumerate() {
                        if ui.selectable_label(!automatic && n == now, *name).clicked() {
                            rs::set_performance(key, id);
                        }
                    }
                });
            }
            (OptKind::IntRange { min, max, suffix }, Shown::Int(now)) => {
                let mut v = now;
                let r = ui.add(egui::Slider::new(&mut v, min..=max).suffix(suffix));
                if r.double_clicked() {
                    rs::set(key, None);
                } else if r.changed() {
                    rs::set_int(key, v);
                }
            }
            _ => {}
        })
        .response
        .on_hover_text(o.desc);
    });
}

/// A labelled row with its control on the right.
pub fn row(ui: &mut Ui, label: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), egui::Sense::hover());
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    left.label(RichText::new(label).size(15.0));
    if !note.is_empty() {
        left.label(RichText::new(note).size(12.0).color(DIM));
    }
    let mut right = ui.new_child(
        egui::UiBuilder::new().id_salt(label).max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    control(&mut right);
}

/// An on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(Vec2::new(44.0, 24.0), egui::Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let fill = match (*on, r.hovered()) {
        (true, _) => ACCENT,
        (_, true) => CONTROL_HOVER,
        _ => CONTROL,
    };
    ui.painter().rect_filled(rect, 12.0, fill);
    let x = if *on { rect.right() - 12.0 } else { rect.left() + 12.0 };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, Color32::WHITE);
    r
}

/// Friends to invite to the game's Steam session.
#[derive(Default)]
pub struct Invites {
    friends: Vec<renge_steam::Friend>,
    read_at: Option<renge_core::time::Instant>,
    sent: Vec<u64>,
}

impl Invites {
    pub fn show(&mut self, ui: &mut Ui, lobby: u64) {
        let every = std::time::Duration::from_millis(renge_core::mech::STEAM_FRIENDS_REFRESH_MS);
        if self.read_at.is_none_or(|t| t.elapsed() >= every) {
            self.friends = renge_steam::friends();
            self.read_at = Some(renge_core::time::Instant::now());
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Invite friends").size(15.0));
            if renge_steam::overlay() && ui.button("Open Steam").clicked() {
                renge_steam::invite_dialog(lobby);
            }
            if ui.button("Copy lobby number").clicked() {
                ui.ctx().copy_text(lobby.to_string());
            }
        });
        if !self.friends.iter().any(|f| f.online) {
            dim(ui, "No friends are online.");
        }
        for f in self.friends.iter().filter(|f| f.online) {
            row(ui, &f.name, "", |ui| {
                if self.sent.contains(&f.steam_id) {
                    dim(ui, "Invited");
                } else if ui.button("Invite").clicked() {
                    renge_steam::invite(lobby, f.steam_id);
                    self.sent.push(f.steam_id);
                }
            });
        }
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_graphics_preset_option_is_on_the_page() {
        let shown: Vec<&str> = graphics_options().flat_map(|(_, keys)| keys.iter().copied()).collect();
        for (key, values) in rs::PRESET_VALUES {
            assert!(shown.contains(key), "{key} has no row");
            let OptKind::Choice(items) = rs::opt(key).kind else { panic!("{key} is not a choice") };
            for v in values {
                assert!(items.iter().any(|(id, _)| id == v), "{key} has no value {v}");
            }
        }
        for key in shown {
            assert_eq!(rs::opt(key).key, key);
        }
    }
}
