//! What is picked in the Animation Graph panel, with all there is to set.

use eframe::egui::{self, pos2, vec2, RichText, Sense, Stroke, StrokeKind};
use rbx_dom_weak::types::{Ref, Variant, Vector2};
use rbx_dom_weak::ustr;
use renge_core::anim_graph::{self as graph, Kind, Level, Param};
use renge_core::doc::Document;
use renge_engine::runtime::domains::anim::anim_tracks::formula_ok;
use renge_engine::theme;

use super::{animation_name, canvas, choices, pick_animation, GraphWindow, Preview};
use crate::app::Editor;

/// Parts of the body to lay a pose on, by the bones they start at.
const BODY: &[(&str, &str)] = &[
    ("Upper body", "spine_02"),
    ("Both arms", "clavicle_l, clavicle_r"),
    ("Right arm", "clavicle_r"),
    ("Left arm", "clavicle_l"),
    ("Head", "neck_01"),
    ("Legs", "thigh_l, thigh_r"),
];

pub(super) fn bones_title(bones: &str) -> String {
    match BODY.iter().find(|b| b.1 == bones) {
        Some(b) => b.0.to_lowercase(),
        None if bones.trim().is_empty() => "nothing yet".into(),
        None => bones.into(),
    }
}

/// A line of text; what was typed once it is entered.
pub(super) fn line_edit(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, now: &str, width: f32) -> Option<String> {
    typed(ui, id, now, width, "", |_| true)
}

fn typed(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, now: &str, width: f32, hint: &str, ok: impl Fn(&str) -> bool) -> Option<String> {
    let id = ui.id().with(id);
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.to_string());
    let color = if text.trim().is_empty() || ok(&text) { theme::text() } else { theme::error() };
    let r = ui.add(egui::TextEdit::singleline(&mut text).id(id.with("edit")).desired_width(width).hint_text(hint).text_color(color));
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        return (text != now).then_some(text);
    }
    None
}

/// What was typed, as it is kept: a number, or a formula.
fn formula_value(text: &str) -> Option<Variant> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.parse::<f64>().map_or_else(|_| Variant::String(text.into()), Variant::Float64))
}

/// A number or yes-no made of parameters, with those to pick from.
fn formula_row(ui: &mut egui::Ui, d: &mut Document, r: Ref, key: &str, label: &str, about: &str, hint: &str, yes_no: bool, params: &[(String, Param)]) {
    let now = graph::formula(d, r, key).unwrap_or_default();
    ui.label(label).on_hover_text(about);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 34.0).max(60.0);
        if let Some(new) = typed(ui, (r, key), &now, width, hint, |t| formula_ok(t, params, yes_no)) {
            graph::set(d, "Graph Formula", r, &[(key, formula_value(&new))], None);
        }
        let mut put: Option<String> = None;
        ui.menu_button("+", |ui| {
            let mut any = false;
            for (name, value) in params {
                let ways: Vec<String> = match (value, yes_no) {
                    (Param::Bool(_), true) => vec![name.clone(), format!("not {name}")],
                    (Param::Number(_), true) => vec![format!("{name} > 1"), format!("{name} < 1")],
                    (Param::Number(_), false) => vec![name.clone()],
                    (Param::Bool(_), false) => Vec::new(),
                };
                for way in ways {
                    any = true;
                    if ui.button(&way).clicked() {
                        put = Some(way);
                    }
                }
            }
            if !any {
                ui.label("Add a parameter at the left first");
            }
        });
        if let Some(way) = put {
            let new = if yes_no && !now.trim().is_empty() { format!("{now} and {way}") } else { way };
            graph::set(d, "Graph Formula", r, &[(key, Some(Variant::String(new)))], None);
        }
    });
    if !now.is_empty() && !formula_ok(&now, params, yes_no) {
        let wants = if yes_no { "a yes or no, such as Speed > 5 and not InAir" } else { "a number, such as Speed / 16" };
        ui.label(RichText::new(format!("Not understood: this needs {wants}, with parameters from the list at the left.")).small().color(theme::error()));
    }
}

fn number_row(ui: &mut egui::Ui, d: &mut Document, r: Ref, key: &str, label: &str, about: &str, usual: f64, suffix: &str) {
    ui.horizontal(|ui| {
        ui.label(label).on_hover_text(about);
        let mut value = graph::number(d, r, key).unwrap_or(usual);
        if ui.add(egui::DragValue::new(&mut value).range(0.0..=60.0).speed(0.01).max_decimals(2).suffix(suffix)).changed() {
            graph::set(d, "Graph Number", r, &[(key, Some(Variant::Float64((value * 100.0).round() / 100.0)))], Some(key));
        }
    });
}

fn flag_row(ui: &mut egui::Ui, d: &mut Document, r: Ref, key: &str, label: &str, about: &str, usual: bool) {
    let mut on = graph::flag(d, r, key).unwrap_or(usual);
    if ui.checkbox(&mut on, label).on_hover_text(about).changed() {
        graph::set(d, "Graph Option", r, &[(key, (on != usual).then_some(Variant::Bool(on)))], None);
    }
}

fn clip_ui(ui: &mut egui::Ui, d: &mut Document, node: Ref, params: &[(String, Param)]) {
    let now = graph::animation(d, node);
    let shown = now.as_ref().map_or_else(|| "Pick an animation".into(), |a| animation_name(d, a));
    let mut pick = None;
    egui::ComboBox::from_id_salt(("graph_clip", node)).selected_text(shown).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
        let (own, built_in) = choices(d);
        for (heading, list) in [("Yours", own), ("Built in", built_in)] {
            if !list.is_empty() {
                ui.label(RichText::new(heading).small().color(theme::text_dim()));
            }
            for c in list {
                if ui.selectable_label(now.as_ref() == Some(&c.uri), &c.name).clicked() {
                    pick = Some(c);
                }
            }
        }
    });
    if let Some(c) = pick {
        pick_animation(d, node, &c);
    }
    formula_row(ui, d, node, "Speed", "Speed", "1 is as it was made. Below zero it goes backwards", "1", false, params);
    let once = matches!(graph::number(d, node, "PlayMode"), Some(m) if m == 2.0);
    let mut loops = !once;
    if ui.checkbox(&mut loops, "Repeats").on_hover_text("Off: it plays once and holds its end").changed() {
        graph::set(d, "Graph Option", node, &[("PlayMode", (!loops).then_some(Variant::Float64(2.0)))], None);
    }
}

/// How each pose of a mix is called: by its animation.
fn pose_name(d: &Document, node: Option<Ref>) -> String {
    match node {
        Some(n) if graph::kind(d, n) == Kind::Clip => graph::animation(d, n).map_or_else(|| "No animation".into(), |a| animation_name(d, &a)),
        Some(n) => graph::name(d, n),
        None => "Nothing".into(),
    }
}

fn position(d: &Document, wire: Ref, plane: bool) -> [f64; 2] {
    if plane {
        graph::place(d, wire, "Position").unwrap_or_default().map(f64::from)
    } else {
        [graph::number(d, wire, "Position").unwrap_or(0.0), 0.0]
    }
}

fn put(d: &mut Document, wire: Ref, at: [f64; 2], plane: bool) {
    let at = at.map(|v| (v * 10.0).round() / 10.0);
    let value = if plane { Variant::Vector2(Vector2::new(at[0] as f32, at[1] as f32)) } else { Variant::Float64(at[0]) };
    graph::set(d, "Move Pose", wire, &[("Position", Some(value))], Some("position"));
}

/// The value of a formula that is a parameter alone.
fn tried(preview: &Preview, d: &Document, node: Ref, key: &str) -> Option<f64> {
    match preview.value(graph::formula(d, node, key)?.trim())? {
        Param::Number(n) => Some(n),
        Param::Bool(_) => None,
    }
}

/// The poses of a mix on their line or plane, to drag about.
fn mix_ui(ui: &mut egui::Ui, d: &mut Document, node: Ref, plane: bool, preview: &Preview, params: &[(String, Param)]) {
    formula_row(ui, d, node, "X", if plane { "Across" } else { "By" }, "The number that says which poses are mixed", "Speed", false, params);
    if plane {
        formula_row(ui, d, node, "Y", "Up and down", "The second number", "Forward", false, params);
    }
    let poses: Vec<(Ref, String)> =
        graph::pins(d, node).into_iter().filter_map(|p| Some((p.wire?, pose_name(d, p.from)))).collect();
    if poses.is_empty() {
        ui.label(RichText::new("Drag poses to it in the graph: each gets a place here.").small().color(theme::text_dim()));
        return;
    }
    let at: Vec<[f64; 2]> = poses.iter().map(|(w, _)| position(d, *w, plane)).collect();
    let now = [tried(preview, d, node, "X"), if plane { tried(preview, d, node, "Y") } else { Some(0.0) }];
    // What is shown: all the poses, and some room about them.
    let span = |n: usize| {
        let (lo, hi) = at.iter().map(|p| p[n]).fold((0.0f64, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let room = ((hi - lo) * 0.12).max(1.0);
        (lo - room, hi + room)
    };
    let dragging = ui.id().with(("graph_mix", node));
    // (held still while something is dragged)
    let (xs, ys) = ui.data(|d| d.get_temp(dragging)).unwrap_or((span(0), span(1)));
    let wide = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(wide, if plane { wide.min(220.0) } else { 58.0 }), Sense::click_and_drag());
    let field = rect.shrink2(vec2(10.0, if plane { 10.0 } else { 0.0 }));
    let to = |p: [f64; 2]| {
        let x = field.left() + ((p[0] - xs.0) / (xs.1 - xs.0)) as f32 * field.width();
        let y = if plane { field.bottom() - ((p[1] - ys.0) / (ys.1 - ys.0)) as f32 * field.height() } else { rect.top() + 36.0 };
        pos2(x, y)
    };
    let p = ui.painter_at(rect);
    p.rect(rect, 4, theme::panel_dark(), Stroke::new(1.0, theme::divider()), StrokeKind::Inside);
    let faint = Stroke::new(1.0, theme::divider());
    p.hline(field.x_range(), to([0.0, 0.0]).y, faint);
    if plane {
        p.vline(to([0.0, 0.0]).x, field.y_range(), faint);
    }
    let held = dragging.with("held");
    if r.drag_started() {
        if let Some(press) = ui.input(|i| i.pointer.press_origin()) {
            let near = (0..at.len()).min_by(|a, b| to(at[*a]).distance(press).total_cmp(&to(at[*b]).distance(press)));
            if let Some(n) = near.filter(|n| to(at[*n]).distance(press) < 14.0) {
                ui.data_mut(|d| {
                    d.insert_temp(held, n);
                    d.insert_temp(dragging, (xs, ys));
                });
            }
        }
    }
    let holds: Option<usize> = ui.data(|d| d.get_temp(held));
    if let (Some(n), Some(m)) = (holds.filter(|n| *n < at.len()), r.interact_pointer_pos()) {
        let x = xs.0 + ((m.x - field.left()) / field.width()) as f64 * (xs.1 - xs.0);
        let y = ys.0 + ((field.bottom() - m.y) / field.height()) as f64 * (ys.1 - ys.0);
        let step = |v: f64| (v * 2.0).round() / 2.0;
        put(d, poses[n].0, [step(x), if plane { step(y) } else { 0.0 }], plane);
    }
    if !r.dragged() {
        ui.data_mut(|d| {
            d.remove_temp::<usize>(held);
            d.remove_temp::<((f64, f64), (f64, f64))>(dragging);
        });
    }
    let hover = r.hover_pos();
    for (n, (_, name)) in poses.iter().enumerate() {
        let c = to(at[n]);
        let near = holds == Some(n) || hover.is_some_and(|h| h.distance(c) < 10.0);
        p.circle(c, if near { 6.5 } else { 5.0 }, theme::text(), Stroke::NONE);
        if near || at.len() <= 5 {
            let align = if c.x > field.center().x { egui::Align2::RIGHT_BOTTOM } else { egui::Align2::LEFT_BOTTOM };
            // (every other one lower down, on a line)
            let up = if plane { 7.0 } else if n % 2 == 1 { 20.0 } else { 7.0 };
            p.text(c - vec2(0.0, up), align, name, egui::FontId::proportional(10.5), if near { theme::text() } else { theme::text_dim() });
        }
    }
    if let [Some(x), Some(y)] = now {
        let c = to([x.clamp(xs.0, xs.1), y.clamp(ys.0, ys.1)]);
        p.circle_stroke(c, 8.0, Stroke::new(2.0, theme::accent()));
    }
    r.on_hover_text("Drag a pose to where it belongs. The ring is where the parameters are now");
    egui::Grid::new(("graph_poses", node)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        for (n, (wire, name)) in poses.iter().enumerate() {
            ui.add(egui::Label::new(name).truncate());
            ui.horizontal(|ui| {
                let mut p = at[n];
                let mut changed = ui.add(egui::DragValue::new(&mut p[0]).speed(0.1).max_decimals(1)).changed();
                if plane {
                    changed |= ui.add(egui::DragValue::new(&mut p[1]).speed(0.1).max_decimals(1)).changed();
                }
                if changed {
                    put(d, *wire, p, plane);
                }
            });
            ui.end_row();
        }
    });
    number_row(ui, d, node, "Smoothing", "Smoothing", "How long it takes to follow a sudden change", 0.0, " s");
    flag_row(ui, d, node, "InStep", "Feet in step", "Mixed walks and runs put their feet down together", true);
}

impl Editor {
    pub(super) fn graph_details_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, g: Ref) {
        let picked: Vec<Ref> = self.game.doc.selection.iter().copied().filter(|r| graph::graph_of(&self.game.doc, *r) == Some(g)).collect();
        if picked.len() > 1 {
            ui.label(format!("{} picked", picked.len()));
            return;
        }
        let params = graph::params(&self.game.doc, g);
        let r = picked.first().copied().unwrap_or(g);
        let d = &mut self.game.doc;
        let parent = d.dom.get_by_ref(r).map(|i| i.parent()).unwrap_or(Ref::none());
        let of_machine = graph::nodes(d, g).contains(&parent) && graph::kind(d, parent) == Kind::Machine;
        if r == g {
            graph_ui(ui, d, g);
        } else if graph::nodes(d, g).contains(&r) {
            self.graph_node_ui(ui, w, r, &params);
        } else if of_machine && graph::states(d, parent).contains(&r) {
            self.graph_state_ui(ui, w, parent, r, &params);
        } else if let Some(way) = graph::ways(d, parent).into_iter().find(|w| of_machine && w.r == r) {
            way_ui(ui, d, way, &params);
        } else if let Some(from) = graph::source(d, r) {
            // A wire: what it goes into.
            ui.strong("Wire");
            ui.label(format!("{} into {}", pose_name(d, Some(from)), graph::name(d, parent)));
            if ui.button("Disconnect").clicked() {
                graph::disconnect(d, r);
            }
        }
    }

    fn graph_node_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, r: Ref, params: &[(String, Param)]) {
        let d = &mut self.game.doc;
        let kind = graph::kind(d, r);
        ui.strong(kind.title());
        if let Some(k) = graph::KINDS.iter().find(|k| k.0 == kind) {
            ui.label(RichText::new(k.2).small().color(theme::text_dim()));
        }
        ui.add_space(4.0);
        if !matches!(kind, Kind::Clip | Kind::Output | Kind::Other) {
            ui.horizontal(|ui| {
                ui.label("Name");
                let now = graph::name(d, r);
                if let Some(new) = line_edit(ui, ("name", r), &now, ui.available_width() - 8.0).filter(|n| !n.trim().is_empty()) {
                    d.rename(r, new.trim());
                }
            });
        }
        match kind {
            Kind::Output => drop(ui.label("The pose that goes in here is what the player does.")),
            Kind::Clip => clip_ui(ui, d, r, params),
            Kind::Line | Kind::Plane => mix_ui(ui, d, r, kind == Kind::Plane, &w.preview, params),
            Kind::Layer => {
                let now = graph::text(d, r, "Bones").unwrap_or_default();
                ui.label("Part of the body");
                let mut to = None;
                let shown = BODY.iter().find(|b| b.1 == now).map_or("Bones of your own", |b| b.0);
                egui::ComboBox::from_id_salt(("graph_bones", r)).selected_text(shown).show_ui(ui, |ui| {
                    for (name, bones) in BODY {
                        if ui.selectable_label(now == *bones, *name).clicked() {
                            to = Some(bones.to_string());
                        }
                    }
                });
                ui.label(RichText::new("Bones, with all that hangs on them").small().color(theme::text_dim()));
                let known = |t: &str| t.split(',').all(|b| renge_core::character::library().bones.iter().any(|k| k.name == b.trim()));
                if let Some(new) = typed(ui, ("bones", r), &now, ui.available_width() - 8.0, "spine_02, neck_01", known) {
                    to = Some(new);
                }
                if let Some(to) = to {
                    graph::set(d, "Body Layer", r, &[("Bones", Some(Variant::String(to)))], None);
                }
                formula_row(ui, d, r, "Weight", "How much", "0 is not at all, 1 is fully", "1", false, params);
            }
            Kind::YesNo => {
                formula_row(ui, d, r, "Selected", "If", "The pose Yes plays when this is so, else No", "HasTool", true, params);
                number_row(ui, d, r, "Duration", "Fade", "How long it takes from one to the other", 0.0, " s");
            }
            Kind::Number => {
                formula_row(ui, d, r, "Selected", "By", "1 is the first pose, 2 the second and so on", "Weapon", false, params);
                number_row(ui, d, r, "Duration", "Fade", "How long it takes from one to the other", 0.0, " s");
            }
            Kind::Machine => {
                if ui.button("Open").on_hover_text("Or double-click it").clicked() {
                    w.go(Level::Machine(r));
                }
            }
            Kind::Speed => formula_row(ui, d, r, "Speed", "Times", "2 is twice as fast", "1", false, params),
            Kind::Add | Kind::Over | Kind::Subtract => {
                formula_row(ui, d, r, "Weight", "How much", "0 is not at all, 1 is fully", "1", false, params);
            }
            Kind::Other => drop(ui.label("The engine can't play this node.")),
        }
    }

    fn graph_state_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, machine: Ref, state: Ref, params: &[(String, Param)]) {
        let d = &mut self.game.doc;
        ui.strong("State");
        ui.horizontal(|ui| {
            ui.label("Name");
            let now = graph::name(d, state);
            if let Some(new) = line_edit(ui, ("state", state), &now, ui.available_width() - 8.0) {
                graph::rename_state(d, state, &new);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Open").on_hover_text("Or double-click it: to mix several animations").clicked() {
                w.go(Level::State(state));
            }
            let first = graph::first_state(d, machine) == Some(state);
            if ui.add_enabled(!first, egui::Button::new("Start here")).clicked() {
                graph::start_with(d, state);
            }
        });
        ui.add_space(4.0);
        // One with a single animation needs no going in.
        if let Some(node) = graph::source(d, state).filter(|n| graph::kind(d, *n) == Kind::Clip) {
            clip_ui(ui, d, node, params);
        }
        let ways: Vec<_> = graph::ways(d, machine).into_iter().filter(|w| w.from == Some(state)).collect();
        ui.add_space(6.0);
        ui.label(RichText::new("From here to").small().color(theme::text_dim()));
        let mut pick = None;
        for way in &ways {
            if ui.link(format!("{}: {}", graph::name(d, way.to), canvas::when(d, way.r))).clicked() {
                pick = Some(way.r);
            }
        }
        if ways.is_empty() {
            ui.label("Nowhere. Drag from its dot to another state.");
        }
        if let Some(way) = pick {
            self.select(vec![way]);
        }
    }
}

fn graph_ui(ui: &mut egui::Ui, d: &mut Document, g: Ref) {
    ui.strong("Graph");
    ui.horizontal(|ui| {
        ui.label("Name");
        let now = graph::name(d, g);
        if let Some(new) = line_edit(ui, ("graph", g), &now, ui.available_width() - 8.0).filter(|n| !n.trim().is_empty()) {
            d.rename(g, new.trim());
        }
    });
    let output = graph::nodes(d, g).into_iter().find(|n| graph::kind(d, *n) == Kind::Output);
    if output.is_some_and(|o| graph::pins(d, o)[0].from.is_none()) {
        ui.label(RichText::new("Nothing goes into Result yet, so nothing moves.").color(theme::warn()));
    }
    ui.label(RichText::new("Pick a box or an arrow to change it.").color(theme::text_dim()));
}

fn way_ui(ui: &mut egui::Ui, d: &mut Document, way: graph::Way, params: &[(String, Param)]) {
    let from = way.from.map_or_else(|| "Any State".into(), |f| graph::name(d, f));
    ui.strong(format!("{from} → {}", graph::name(d, way.to)));
    ui.add_space(4.0);
    formula_row(ui, d, way.r, "Condition", "When", "It goes there as soon as this is so", "Speed > 5 and not InAir", true, params);
    flag_row(ui, d, way.r, "AtEnd", "Wait for the animation's end", "It goes as the animation is nearly over, in time for the fade", false);
    number_row(ui, d, way.r, "After", "Wait at least", "How long it stays before this counts", 0.0, " s");
    number_row(ui, d, way.r, "Duration", "Fade", "How long it takes from one to the other", 0.0, " s");
    ui.horizontal(|ui| {
        ui.label("Priority").on_hover_text("When several could be taken at once, the highest is");
        let mut value = match d.prop(way.r, "Priority") {
            Some(Variant::Int32(n)) => n,
            _ => 0,
        };
        if ui.add(egui::DragValue::new(&mut value).range(-100..=100).speed(0.1)).changed() {
            d.set_props("Priority", vec![(way.r, ustr("Priority"), Variant::Int32(value))], Some(format!("graph.priority.{}", way.r)));
        }
    });
    if canvas::when(d, way.r).starts_with("never") {
        ui.label(RichText::new("Say when, or let it wait for the end: like this it is never taken.").color(theme::warn()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_parts_are_bones_of_the_player() {
        let bones = &renge_core::character::library().bones;
        for (part, starts) in BODY {
            for b in starts.split(',') {
                assert!(bones.iter().any(|k| k.name == b.trim()), "{part}: {b}");
            }
        }
        assert_eq!(bones_title("spine_02"), "upper body");
    }

    #[test]
    fn numbers_are_kept_as_numbers() {
        assert_eq!(formula_value(" 1.5 "), Some(Variant::Float64(1.5)));
        assert_eq!(formula_value("Speed / 2"), Some(Variant::String("Speed / 2".into())));
        assert_eq!(formula_value(" "), None);
    }
}
