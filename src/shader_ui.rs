//! Insert > Shader: the game's own shaders, from a few to start with
//! (renge-core's shader_class.rs). Their code opens in the script editor
//! (script_editor/wgsl.rs).

use rbx_dom_weak::types::{Ref, Variant};
use renge_core::doc::{self, Document};
use renge_core::shader_class::{self, Template, TEMPLATES};

use crate::app::Editor;
use renge_engine::theme;

/// The choices, those for parts first. `parts`, `screen`: which of them have
/// somewhere to go.
pub fn menu(ui: &mut egui::Ui, parts: bool, screen: bool) -> Option<&'static Template> {
    let mut chosen = None;
    for (title, over, on) in [("On parts", false, parts), ("Over the whole picture", true, screen)] {
        if over {
            ui.separator();
        }
        ui.label(egui::RichText::new(title).small().color(theme::text_dim()));
        for t in TEMPLATES.iter().filter(|t| t.screen == over) {
            let row = ui.add_enabled(on, egui::Button::new(t.name)).on_hover_text(t.about).on_disabled_hover_text("Select a part or a MaterialVariant first");
            if row.clicked() {
                chosen = Some(t);
                ui.close();
            }
        }
    }
    chosen
}

/// Whether a part's shader works in `r`.
pub fn takes(doc: &Document, r: Ref) -> bool {
    doc.class_of(r).is_some_and(|c| c == "MaterialVariant" || doc::is_a(&c, "BasePart"))
}

/// Whether a shader in `r` is drawn over the whole picture.
pub fn over_picture(doc: &Document, r: Ref) -> bool {
    doc.class_of(r).is_some_and(|c| matches!(c.as_str(), "Lighting" | "Camera"))
}

impl Editor {
    /// Puts a template's shader where it works: `at`, else the selection, or
    /// Lighting for one over the whole picture.
    pub fn insert_shader(&mut self, t: &'static Template, at: Option<Ref>) {
        let doc = &self.game.doc;
        let chosen: Vec<Ref> = at.map_or_else(|| doc.selection.clone(), |r| vec![r]);
        let places: Vec<Ref> = if t.screen {
            let here = at.filter(|r| over_picture(doc, *r));
            here.or_else(|| doc.find_child(doc.dom.root_ref(), "Lighting")).into_iter().collect()
        } else {
            chosen.into_iter().filter(|r| takes(doc, *r)).collect()
        };
        if places.is_empty() {
            self.warn("Select a part or a MaterialVariant for the shader first.");
            return;
        }
        let made: Vec<Ref> = places.into_iter().map(|p| self.game.doc.insert(p, t.build())).collect();
        self.select_created(made);
    }

    /// Model > Shader.
    pub(crate) fn shader_button(&mut self, ui: &mut egui::Ui) {
        let resp = crate::studio_ribbon::ribbon_button_for(ui, "color-filter", None, "Shader", false, true);
        self.ui_rects.insert("model.shader", resp.rect);
        let parts = self.game.doc.selection.iter().any(|r| takes(&self.game.doc, *r));
        let chosen = egui::Popup::menu(&resp).show(|ui| menu(ui, parts, true)).and_then(|r| r.inner);
        if let Some(t) = chosen {
            self.insert_shader(t, None);
        }
    }

    /// Properties of a Shader: opens its code, and says what's wrong with it.
    pub(crate) fn shader_code_row(&mut self, ui: &mut egui::Ui, r: Ref) {
        let wrong = self.game.shaders.mistakes.get(&r).cloned().flatten();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if ui.button("Edit code").clicked() {
                self.open_script.push(r);
            }
        });
        if let Some(m) = wrong {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(8.0);
                let text = egui::RichText::new(m.to_string()).small().color(theme::error());
                if ui.add(egui::Label::new(text).wrap().sense(egui::Sense::click())).on_hover_text("Go to this line").clicked() {
                    self.scripts.goto.insert(r, m.line as usize);
                    self.open_script.push(r);
                }
            });
        }
        ui.add_space(4.0);
    }
}

/// The code and attributes a Shader made with Insert Object starts with.
pub fn fill_new(doc: &Document, parent: Ref, b: rbx_dom_weak::InstanceBuilder) -> rbx_dom_weak::InstanceBuilder {
    let t = shader_class::starter(over_picture(doc, parent));
    b.with_property("Source", Variant::String(t.source.to_owned())).with_property("Attributes", Variant::Attributes(t.attributes()))
}
