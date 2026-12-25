//! View > Color Scheme…: every color scheme as a small picture of itself; a
//! click switches the editor and its code to it (src/addons/mod.rs has the
//! schemes, docs/EDITOR-THEMES.md the way to add more).

use egui::{RichText, Vec2};
use renge_addons::Appearance;
use renge_engine::theme;

use crate::addons;
use crate::app::Editor;

const COLUMNS: usize = 4;
const CARD: Vec2 = Vec2::new(142.0, 76.0);
const GAP: f32 = 10.0;

impl Editor {
    pub(crate) fn color_scheme_window(&mut self, ctx: &egui::Context) {
        if !self.ui.color_scheme_open {
            return;
        }
        let mut open = true;
        let width = COLUMNS as f32 * (CARD.x + GAP) - GAP;
        let active = addons::active_ui_theme_id();
        let swatches = addons::ui_theme_swatches();
        let mut picked = None;
        egui::Window::new("Color Scheme")
            .id(egui::Id::new("color_scheme_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(ctx.content_rect().center() - Vec2::new(width / 2.0, 250.0))
            .show(ctx, |ui| {
                ui.set_width(width + 14.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 210.0).clamp(160.0, 440.0))
                    .show(ui, |ui| {
                        for (title, look) in [("Dark", Appearance::Dark), ("Light", Appearance::Light)] {
                            let group: Vec<_> = swatches.iter().filter(|s| s.appearance == look).collect();
                            if group.is_empty() {
                                continue;
                            }
                            ui.label(RichText::new(title).strong());
                            for row in group.chunks(COLUMNS) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = GAP;
                                    for sw in row {
                                        if crate::setup_screen::theme_swatch_card(ui, CARD.x, CARD.y, sw, sw.id == active) {
                                            picked = Some(sw.id.clone());
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                            }
                            ui.add_space(6.0);
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Code colors");
                    let current = addons::active_script_theme_id();
                    let choices = addons::script_theme_choices();
                    let name = choices.iter().find(|(id, _)| *id == current).map_or("", |(_, name)| name);
                    egui::ComboBox::from_id_salt("color_scheme_code").width(230.0).selected_text(name).show_ui(ui, |ui| {
                        for (id, name) in &choices {
                            if ui.selectable_label(*id == current, name).clicked() {
                                addons::select_script_theme(id);
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Customize…").on_hover_text("Change this scheme's colors and save it as your own").clicked() {
                            self.ui.theme_customizer.open_for_active();
                        }
                    });
                });
            });
        if let Some(id) = picked {
            if addons::select_ui_theme(&id) {
                theme::apply(ctx);
                renge_core::renge_settings::flush();
            }
        }
        self.ui.color_scheme_open = open;
    }
}
