//! Haze in the editor (renge-core's haze_class.rs): making an area of it, and
//! the outline that shows where one is, by which it is also picked: a click
//! inside goes to what stands in the haze.

use egui::{Pos2, Rect};
use glam::Vec3;
use rbx_dom_weak::types::Ref;
use rbx_dom_weak::InstanceBuilder;
use renge_core::doc::{self, Document};
use renge_core::{haze_class, mech};
use renge_render::render::LineVertex;

use crate::app::Editor;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// A new part to size and move.
    Area,
    /// The parts that are selected.
    Selection,
    /// Lighting: everywhere.
    Everywhere,
}

/// The choices; `parts`: whether a part is there to fill.
pub fn menu(ui: &mut egui::Ui, parts: bool) -> Option<Place> {
    let mut chosen = None;
    for (name, about, place, on) in [
        ("Haze area", "An area of haze to move and size like a part. Lamps and the sun make beams in it", Place::Area, true),
        ("Fill the part", "Fills the selected parts' shapes with haze", Place::Selection, parts),
        ("Everywhere", "Haze in the whole place", Place::Everywhere, true),
    ] {
        if ui.add_enabled(on, egui::Button::new(name)).on_hover_text(about).on_disabled_hover_text("Select a part first").clicked() {
            chosen = Some(place);
            ui.close();
        }
    }
    chosen
}

pub fn takes(doc: &Document, r: Ref) -> bool {
    doc.class_of(r).is_some_and(|c| c != "Terrain" && doc::is_a(&c, "BasePart"))
}

/// An outline's lines, in the part's own axes with `half` its size.
fn outline(ball: bool, cylinder: bool, half: Vec3) -> Vec<[Vec3; 2]> {
    let ring = |middle: Vec3, u: Vec3, v: Vec3| {
        let at = move |i: usize| {
            let a = i as f32 / 32.0 * std::f32::consts::TAU;
            middle + u * a.cos() + v * a.sin()
        };
        (0..32).map(move |i| [at(i), at(i + 1)])
    };
    if ball {
        let r = half.min_element();
        let (x, y, z) = (Vec3::X * r, Vec3::Y * r, Vec3::Z * r);
        return ring(Vec3::ZERO, x, y).chain(ring(Vec3::ZERO, x, z)).chain(ring(Vec3::ZERO, y, z)).collect();
    }
    if cylinder {
        let (x, r) = (Vec3::X * half.x, half.y.min(half.z));
        let (y, z) = (Vec3::Y * r, Vec3::Z * r);
        return ring(x, y, z).chain(ring(-x, y, z)).chain([y, -y, z, -z].map(|s| [s - x, s + x])).collect();
    }
    let corner = |i: usize| half * Vec3::new([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2]);
    (0..8).flat_map(|i| [1, 2, 4].into_iter().filter(move |b| i & b == 0).map(move |b| [corner(i), corner(i | b)])).collect()
}

impl Editor {
    pub(crate) fn insert_haze(&mut self, place: Place, at: Option<Ref>) {
        let haze = || InstanceBuilder::new(haze_class::CLASS).with_name(haze_class::CLASS);
        let doc = &self.game.doc;
        let made: Vec<Ref> = match place {
            Place::Area => {
                let Some(ws) = doc.workspace() else { return };
                let size = Vec3::from(mech::HAZE_AREA_SIZE);
                // (in front of what the middle of the view shows, not half in it)
                let ahead = (self.game.cam.forward() * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
                let pos = self.spawn_point(size) - ahead * size.z * 0.5;
                let made = self.game.doc.insert(ws, haze_class::area(pos.to_array(), size.to_array()));
                // (its settings are the Haze's inside)
                self.explorer.expanded.insert(made);
                vec![made]
            }
            Place::Selection => {
                let hosts: Vec<Ref> = at.map_or_else(|| doc.selection.clone(), |r| vec![r]).into_iter().filter(|r| takes(doc, *r)).collect();
                hosts.into_iter().map(|p| self.game.doc.insert(p, haze())).collect()
            }
            Place::Everywhere => {
                let lighting = doc.find_child(doc.dom.root_ref(), "Lighting");
                // (one is enough: a second would only make it thicker)
                let there = lighting.and_then(|l| doc.dom.get_by_ref(l)).and_then(|l| {
                    l.children().iter().copied().find(|r| doc.class_of(*r).is_some_and(|c| c == haze_class::CLASS))
                });
                there.or_else(|| lighting.map(|l| self.game.doc.insert(l, haze()))).into_iter().collect()
            }
        };
        if made.is_empty() {
            self.warn("Select a part to fill with haze first.");
            return;
        }
        self.select_created(made);
    }

    /// The Hazes that are selected, or in a part that is.
    pub(crate) fn selected_hazes(&self) -> Vec<Ref> {
        let doc = &self.game.doc;
        let mut found: Vec<Ref> = Vec::new();
        for &r in &doc.selection {
            let inside = doc.dom.get_by_ref(r).filter(|_| takes(doc, r)).map_or(&[][..], |i| i.children());
            for &h in std::iter::once(&r).chain(inside) {
                if doc.class_of(h).is_some_and(|c| c == haze_class::CLASS) && !found.contains(&h) {
                    found.push(h);
                }
            }
        }
        found
    }

    /// Properties of a Haze, or of a part with one in it: how thick it is.
    pub(crate) fn haze_row(&mut self, ui: &mut egui::Ui) {
        let hazes = self.selected_hazes();
        let doc = &self.game.doc;
        let Some(&first) = hazes.first() else { return };
        let was = doc::f32_of(doc.prop(first, "Density")).unwrap_or(mech::HAZE_DENSITY);
        let mut now = was;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(8.0);
            ui.label("Haze");
            for (name, density) in mech::HAZE_LEVELS {
                if ui.selectable_label((was - density).abs() < 0.005, name).clicked() {
                    now = density;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.add(egui::Slider::new(&mut now, 0.0..=1.0).step_by(0.01).show_value(true)).on_hover_text("How thick the haze is: 0 none, 1 you can't see your hand");
        });
        ui.add_space(6.0);
        if now != was {
            let edits = hazes.into_iter().map(|r| (r, rbx_dom_weak::ustr("Density"), rbx_dom_weak::types::Variant::Float32(now))).collect();
            self.game.doc.set_props("Set haze thickness", edits, Some("haze thickness".into()));
        }
    }

    /// Model > Haze.
    pub(crate) fn haze_button(&mut self, ui: &mut egui::Ui) {
        let resp = crate::studio_ribbon::ribbon_button_for(ui, "cloud-fog", None, "Haze", false, true);
        self.ui_rects.insert("model.haze", resp.rect);
        let parts = self.game.doc.selection.iter().any(|r| takes(&self.game.doc, *r));
        let chosen = egui::Popup::menu(&resp).show(|ui| menu(ui, parts)).and_then(|r| r.inner);
        if let Some(place) = chosen {
            self.insert_haze(place, None);
        }
    }

    fn haze_outline(&self, host: Ref) -> Vec<[Vec3; 2]> {
        let doc = &self.game.doc;
        let Some(sp) = self.game.scene.get(host) else { return Vec::new() };
        let shape = doc::enum_u32(doc.prop(host, "Shape")).filter(|_| doc.class_of(host).is_some_and(|c| c == "Part"));
        let xf = sp.xf;
        outline(shape == Some(0), shape == Some(2), sp.size * 0.5).into_iter().map(|l| l.map(|p| xf.pos + xf.rot * p)).collect()
    }

    /// The hazy parts nothing else shows.
    fn haze_areas(&self) -> impl Iterator<Item = Ref> + '_ {
        self.game.lighting.haze.hosts().iter().copied().filter(|r| haze_class::unseen_area(&self.game.doc, *r))
    }

    pub(crate) fn append_haze_outlines(&self, lines: &mut Vec<LineVertex>) {
        for r in self.haze_areas() {
            let picked = self.game.doc.selection.contains(&r);
            let color = [0.7, 0.82, 1.0, if picked { 0.9 } else { 0.4 }];
            lines.extend(self.haze_outline(r).into_iter().flatten().map(|p| LineVertex { pos: p.to_array(), color }));
        }
    }

    /// The hazy area whose outline is under the mouse, unless something nearer
    /// than `nearest` along the ray hides it; and how far away it is.
    pub(crate) fn pick_haze(&self, rect: Rect, p: Pos2, nearest: f32) -> Option<(f32, Ref)> {
        let cam = &self.game.cam;
        let mut best: Option<(f32, Ref)> = None;
        for r in self.haze_areas() {
            if self.game.scene.get(r).is_none_or(|s| s.locked) {
                continue;
            }
            for [a, b] in self.haze_outline(r) {
                let (Some(pa), Some(pb)) = (cam.project(rect, a), cam.project(rect, b)) else { continue };
                let ab = pb - pa;
                let t = ((p - pa).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                let far = (a.lerp(b, t) - cam.pos).length();
                if (pa + ab * t - p).length() <= mech::HAZE_PICK_PX && far <= nearest + 0.5 && best.is_none_or(|(b, _)| far < b) {
                    best = Some((far, r));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_follows_the_shape() {
        let half = Vec3::new(4.0, 2.0, 3.0);
        let boxy = outline(false, false, half);
        assert_eq!(boxy.len(), 12);
        assert!(boxy.iter().all(|[a, b]| a.abs() == half && b.abs() == half && a != b));
        assert!(outline(true, false, half).iter().flatten().all(|p| (p.length() - 2.0).abs() < 1e-3));
        assert!(outline(false, true, half).iter().flatten().all(|p| (p.x.abs() - 4.0).abs() < 1e-3 && (glam::Vec2::new(p.y, p.z).length() - 2.0).abs() < 1e-3));
    }
}
