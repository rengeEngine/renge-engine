//! The Animation Graph panel: an animation graph (renge-core's anim_graph.rs)
//! as boxes and wires, its parameters at the left, and at the right the player
//! moving by it and what is picked. docs/ANIMATION-GRAPH.md.

mod canvas;
mod details;

use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Sense, TextureHandle, Vec2};
use rbx_dom_weak::types::{Ref, Variant};
use renge_core::anim_graph::{self as graph, Kind, Level, Param};
use renge_core::doc::Document;
use renge_core::{character, default_scripts};
use renge_engine::graph_preview::GraphPreview;
use renge_engine::runtime::domains::anim::anim_tracks::ActiveState;
use renge_engine::theme;

use crate::anim_editor::surfaces::icon_button;
use crate::app::{Editor, Tab};
use crate::asset_browser::look;
use crate::character_settings::{own_animations, title, Choice};

/// How long after a change the preview starts over, so that a dragged number
/// doesn't hold it still.
const SETTLE: Duration = Duration::from_millis(250);
/// How often the player in the preview is drawn.
const FRAME: Duration = Duration::from_millis(33);
/// The preview's picture, in pixels.
const PICTURE: usize = 480;

#[derive(Default)]
pub struct GraphWindow {
    level: Option<Level>,
    canvas: canvas::Canvas,
    preview: Preview,
}

impl GraphWindow {
    /// Shows a graph, or the place in one that `r` is.
    pub fn show(&mut self, d: &Document, r: Ref) {
        if let Some(g) = graph::graph_of(d, r) {
            self.go(Level::Graph(g));
        }
    }

    pub(crate) fn go(&mut self, level: Level) {
        if self.level != Some(level) {
            self.level = Some(level);
            self.canvas.fit();
        }
    }

    /// Whether the player moves by the graph as it is now.
    pub(crate) fn settled(&self) -> bool {
        let p = &self.preview;
        p.changed.is_none() && p.player.as_ref().is_none_or(|p| p.as_ref().is_ok_and(GraphPreview::ready))
    }

    fn graph(&self, d: &Document) -> Option<Ref> {
        match self.level? {
            Level::Graph(g) => Some(g),
            Level::Machine(r) | Level::State(r) => graph::graph_of(d, r),
        }
    }
}

/// The player moving by the graph.
struct Preview {
    player: Option<Result<GraphPreview, String>>,
    /// The graph it plays, and when it is to start over.
    of: Option<(u64, Ref, u64)>,
    changed: Option<Instant>,
    revision: Option<(u64, u64)>,
    /// The parameters as tried out: not what the graph starts with.
    values: Vec<(String, Param)>,
    active: Vec<ActiveState>,
    picture: Option<TextureHandle>,
    drawn: Option<Instant>,
    yaw: f32,
    paused: bool,
    said: Option<String>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            player: None,
            of: None,
            changed: None,
            revision: None,
            values: Vec::new(),
            active: Vec::new(),
            picture: None,
            drawn: None,
            yaw: look::PLAYER_YAW,
            paused: false,
            said: None,
        }
    }
}

/// All that makes a graph play as it does: not where its boxes lie.
fn signature(d: &Document, g: Ref) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    for r in d.subtree(g) {
        let Some(i) = d.dom.get_by_ref(r) else { continue };
        (i.class.as_str(), &i.name, i.parent()).hash(&mut h);
        let mut props: Vec<_> = i.properties.iter().map(|(k, v)| (k.as_str(), v)).collect();
        props.sort_by_key(|p| p.0);
        for (k, v) in props {
            k.hash(&mut h);
            match v {
                Variant::Attributes(a) => {
                    for (k, v) in a.iter().filter(|(k, _)| !matches!(k.as_str(), "Pos" | canvas::ANY | canvas::OUT)) {
                        k.hash(&mut h);
                        format!("{v:?}").hash(&mut h);
                    }
                }
                v => format!("{v:?}").hash(&mut h),
            }
        }
    }
    h.finish()
}

impl Preview {
    fn value(&self, name: &str) -> Option<Param> {
        self.values.iter().find(|v| v.0 == name).map(|v| v.1)
    }

    /// Follows the graph's changes, and goes on by the time gone by.
    fn step(&mut self, d: &Document, g: Ref) {
        let now = Instant::now();
        if self.revision != Some((d.id, d.revision)) {
            self.revision = Some((d.id, d.revision));
            let is = (d.id, g, signature(d, g));
            if self.of != Some(is) {
                // (another graph at once, a change when it has settled)
                let same = self.of.is_some_and(|of| (of.0, of.1) == (is.0, is.1));
                self.of = Some(is);
                self.changed = Some(if same { now } else { now.checked_sub(SETTLE).unwrap_or(now) });
                let params = graph::params(d, g);
                self.values = params
                    .into_iter()
                    .map(|(name, starts)| {
                        let tried = self.value(&name).filter(|_| same);
                        let tried = tried.filter(|t| std::mem::discriminant(t) == std::mem::discriminant(&starts));
                        (name, tried.unwrap_or(starts))
                    })
                    .collect();
            }
        }
        if self.changed.is_some_and(|at| at.elapsed() >= SETTLE) {
            self.changed = None;
            self.said = None;
            let player = self.player.get_or_insert_with(GraphPreview::new);
            if let Ok(p) = player {
                let played = d.encode_local(&[g], false).and_then(|bytes| p.play(&bytes, &self.values));
                self.said = played.err();
            }
        }
        let due = self.drawn.is_none_or(|at| at.elapsed() >= FRAME);
        if let (true, Some(Ok(p))) = (due, &mut self.player) {
            let dt = self.drawn.map_or(0.0, |at| at.elapsed().as_secs_f64().min(0.1));
            self.drawn = Some(now);
            let said = p.step(if self.paused { 0.0 } else { dt });
            if let Some(line) = said.into_iter().next_back() {
                self.said = Some(line);
            }
            self.active = p.states();
        }
    }

    fn set(&mut self, name: &str, value: Param) {
        if let Some(v) = self.values.iter_mut().find(|v| v.0 == name) {
            v.1 = value;
        }
        if let Some(Ok(p)) = &self.player {
            p.set(name, value);
        }
    }

    fn picture_ui(&mut self, ui: &mut egui::Ui) {
        let side = ui.available_width().min(240.0);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), side), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 6, theme::panel_dark());
        if r.dragged() {
            self.yaw += r.drag_delta().x * 0.012;
        }
        r.on_hover_text("Drag to turn round");
        if let Some(Ok(p)) = &self.player {
            // (as often as it moves)
            if self.drawn.is_some_and(|at| at.elapsed() < Duration::from_millis(5)) || self.picture.is_none() {
                let image = look::draw(&look::player(&p.pose()), self.yaw, PICTURE);
                match &mut self.picture {
                    Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                    None => self.picture = Some(ui.ctx().load_texture("graph preview", image, egui::TextureOptions::LINEAR)),
                }
            }
        }
        if let Some(t) = &self.picture {
            let at = egui::Rect::from_center_size(rect.center(), Vec2::splat(side - 8.0));
            egui::Image::new((t.id(), at.size())).paint_at(ui, at);
        }
        let corner = egui::Rect::from_min_size(rect.left_bottom() + Vec2::new(6.0, -32.0), Vec2::splat(26.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
            let glyph = if self.paused { "player-play" } else { "player-pause" };
            if icon_button(ui, glyph, if self.paused { "Play" } else { "Pause" }).clicked() {
                self.paused = !self.paused;
            }
        });
        let on: Vec<&str> = self.active.iter().map(|s| s.name.as_str()).collect();
        if !on.is_empty() {
            ui.label(RichText::new(on.join(" › ")).color(theme::accent())).on_hover_text("The state it is in");
        }
        let wrong = match &self.player {
            Some(Err(e)) => Some(e),
            _ => self.said.as_ref(),
        };
        if let Some(wrong) = wrong {
            ui.label(RichText::new(wrong.lines().next().unwrap_or_default()).small().color(theme::error()));
        }
    }
}

/// The animations there are to pick from: the place's own, then the built-in.
fn choices(d: &Document) -> (Vec<Choice>, Vec<Choice>) {
    let built_in = character::library().clips.iter().map(|c| Choice { name: title(&c.name), uri: c.uri() });
    (own_animations(d), built_in.collect())
}

fn animation_name(d: &Document, uri: &str) -> String {
    match uri.strip_prefix(character::ANIMATIONS) {
        Some(name) => title(name),
        None => own_animations(d).into_iter().find(|c| c.uri == uri).map_or_else(|| "An animation".into(), |c| c.name),
    }
}

/// Has the node play this animation; one that isn't a loop plays once.
fn pick_animation(d: &mut Document, node: Ref, choice: &Choice) {
    let own = renge_core::assets::generated(&choice.uri).and_then(|b| renge_core::pose::Clip::read(&b));
    let once = own.is_some_and(|c| !c.looped);
    let values = [
        ("AnimationId", Some(Variant::String(choice.uri.clone()))),
        ("PlayMode", once.then_some(Variant::Float64(2.0))),
    ];
    let before = d.undo_len();
    graph::set(d, "Graph Animation", node, &values, None);
    d.rename(node, &choice.name);
    d.squash_undo_since(before, "Graph Animation");
}

impl Editor {
    /// Opens the panel at a graph, or at the first one of the place.
    pub fn open_animation_graph(&mut self, r: Option<Ref>) {
        if let Some(r) = r {
            self.graph_window.show(&self.game.doc, r);
        }
        self.ui.panel_requests.push((Tab::AnimationGraph, Some(true)));
    }

    pub(crate) fn new_animation_graph(&mut self, for_players: bool) {
        let d = &mut self.game.doc;
        let made = if for_players { graph::new_player(d) } else { graph::new_empty(d) };
        if let Some(g) = made {
            self.select(vec![g]);
            self.open_animation_graph(Some(g));
        }
    }

    pub fn animation_graph_ui(&mut self, ui: &mut egui::Ui) {
        let mut w = std::mem::take(&mut self.graph_window);
        self.graph_window_ui(ui, &mut w);
        self.graph_window = w;
    }

    fn graph_window_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow) {
        if !w.level.is_some_and(|l| graph::level_exists(&self.game.doc, l)) {
            // What was shown is gone: the graph it was in, or another.
            let picked = self.game.doc.selection.first().and_then(|r| graph::graph_of(&self.game.doc, *r));
            w.level = None;
            if let Some(g) = picked.or_else(|| graph::graphs(&self.game.doc).first().copied()) {
                w.go(Level::Graph(g));
            }
        }
        let editing = self.game.play.is_none();
        let Some(g) = w.graph(&self.game.doc) else {
            self.no_graph_ui(ui, editing);
            return;
        };
        egui::Panel::top("graph_bar").show(ui, |ui| self.graph_bar(ui, w, g, editing));
        w.preview.step(&self.game.doc, g);
        if !w.preview.paused || w.preview.changed.is_some() {
            ui.ctx().request_repaint_after(FRAME);
        }
        let room = ui.available_width();
        egui::Panel::left("graph_params").resizable(true).default_size(200.0).size_range(150.0..=300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.graph_params_ui(ui, w, g, editing);
            });
        });
        egui::Panel::right("graph_details").resizable(true).default_size(if room < 900.0 { 230.0 } else { 270.0 }).size_range(200.0..=420.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                w.preview.picture_ui(ui);
                ui.separator();
                ui.add_enabled_ui(editing, |ui| self.graph_details_ui(ui, w, g));
            });
        });
        self.graph_canvas_ui(ui, w, editing);
    }

    fn no_graph_ui(&mut self, ui: &mut egui::Ui, editing: bool) {
        ui.add_space(ui.available_height() * 0.3);
        ui.vertical_centered(|ui| {
            ui.heading("Animation Graph");
            ui.label(RichText::new("Mixes animations and says which plays when: standing, running, jumping and all between.").color(theme::text_dim()));
            ui.add_space(10.0);
            ui.add_enabled_ui(editing, |ui| {
                if ui.button("Start with player movement").on_hover_text("Everything the players do now, to change as you like").clicked() {
                    self.new_animation_graph(true);
                }
                if ui.button("Start empty").clicked() {
                    self.new_animation_graph(false);
                }
            });
        });
    }

    fn graph_bar(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, g: Ref, editing: bool) {
        ui.horizontal_wrapped(|ui| {
            let all = graph::graphs(&self.game.doc);
            egui::ComboBox::from_id_salt("graph_pick").selected_text(graph::name(&self.game.doc, g)).show_ui(ui, |ui| {
                for other in all {
                    if ui.selectable_label(other == g, graph::name(&self.game.doc, other)).clicked() {
                        w.go(Level::Graph(other));
                        self.select(vec![other]);
                    }
                }
            });
            ui.add_enabled_ui(editing, |ui| {
                let mut made = None;
                ui.menu_button("New", |ui| {
                    if ui.button("Player movement").on_hover_text("Everything the players do now, to change as you like").clicked() {
                        made = Some(true);
                    }
                    if ui.button("Empty").clicked() {
                        made = Some(false);
                    }
                });
                if let Some(for_players) = made {
                    self.new_animation_graph(for_players);
                    if let Some(g) = self.game.doc.selection.first() {
                        w.go(Level::Graph(*g));
                    }
                }
                let used = default_scripts::character_graph(&self.game.doc) == Some(g);
                let mut on = used;
                let r = ui.checkbox(&mut on, "Players move by it").on_hover_text("In place of the usual animations. Also in Character Settings");
                self.ui_rects.insert("graph.players", r.rect);
                if on != used {
                    graph::use_for_players(&mut self.game.doc, on.then_some(g));
                }
            });
            ui.separator();
            // Where in the graph this is.
            let path = w.level.map(|l| graph::path(&self.game.doc, l)).unwrap_or_default();
            for (n, level) in path.iter().enumerate() {
                if n > 0 {
                    ui.label(RichText::new("›").color(theme::text_dim()));
                }
                let name = match level {
                    Level::Graph(_) => "Graph".to_string(),
                    Level::Machine(r) | Level::State(r) => graph::name(&self.game.doc, *r),
                };
                if ui.selectable_label(Some(*level) == w.level, name).clicked() {
                    w.go(*level);
                }
            }
            if !editing {
                ui.label(RichText::new("Stop the game to change it").small().color(theme::text_dim()));
            }
        });
    }

    fn graph_params_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, g: Ref, editing: bool) {
        ui.horizontal(|ui| {
            ui.strong("Parameters").on_hover_text("What the graph goes by. Change them here to try it out");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(editing, |ui| {
                    let has = graph::params(&self.game.doc, g);
                    let mut add: Option<(&str, Param)> = None;
                    let menu = ui.menu_button("Add", |ui| {
                        if ui.button("Number").clicked() {
                            add = Some(("Amount", Param::Number(0.0)));
                        }
                        if ui.button("Yes or no").clicked() {
                            add = Some(("Active", Param::Bool(false)));
                        }
                        ui.separator();
                        ui.label(RichText::new("From the player").small().color(theme::text_dim()));
                        for (name, starts, about) in graph::PLAYER_FACTS.iter().filter(|f| has.iter().all(|h| h.0 != f.0)) {
                            if ui.button(*name).on_hover_text(*about).clicked() {
                                add = Some((name, *starts));
                            }
                        }
                    });
                    self.ui_rects.insert("graph.param", menu.response.rect);
                    if let Some((name, starts)) = add {
                        graph::add_param(&mut self.game.doc, g, name, starts);
                    }
                });
            });
        });
        ui.add_space(4.0);
        if w.preview.values.is_empty() {
            ui.label(RichText::new("None yet. Add one, such as the player's Speed, for the graph to go by.").small().color(theme::text_dim()));
        }
        for (name, value) in w.preview.values.clone() {
            let fact = graph::PLAYER_FACTS.iter().find(|f| f.0 == name);
            let mut now = value;
            let row = ui.push_id(&name, |ui| match &mut now {
                Param::Bool(on) => ui.checkbox(on, &name),
                Param::Number(n) => {
                    let label = ui.label(&name);
                    let range = match name.as_str() {
                        "Speed" => Some(0.0..=30.0),
                        "Forward" | "Right" | "Up" => Some(-20.0..=20.0),
                        "Health" => Some(0.0..=100.0),
                        _ => None,
                    };
                    match range {
                        Some(range) => {
                            ui.spacing_mut().slider_width = (ui.available_width() - 58.0).max(50.0);
                            ui.add(egui::Slider::new(n, range).max_decimals(1).clamping(egui::SliderClamping::Never));
                        }
                        None => drop(ui.add(egui::DragValue::new(n).speed(0.05).max_decimals(2))),
                    }
                    label.interact(Sense::click())
                }
            });
            let row = match fact {
                Some(f) => row.inner.on_hover_text(format!("{}. The player's: set by itself in a game", f.2)),
                None => row.inner.on_hover_text("Set from a script: track:SetParameter, or an attribute of the character"),
            };
            if now != value {
                w.preview.set(&name, now);
            }
            row.context_menu(|ui| {
                ui.add_enabled_ui(editing, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        if let Some(to) = details::line_edit(ui, "param_name", &name, 110.0) {
                            graph::rename_param(&mut self.game.doc, g, &name, &to);
                        }
                    });
                    if ui.button("Start with this value").clicked() {
                        graph::set_param(&mut self.game.doc, g, &name, now);
                        ui.close();
                    }
                    if ui.button("Delete").clicked() {
                        graph::remove_param(&mut self.game.doc, g, &name);
                        ui.close();
                    }
                });
            });
        }
        if !w.preview.values.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Right-click a name to rename or delete it.").small().color(theme::text_dim()));
        }
    }

    /// Puts the panel as a picture of it wants it (src/ui_shots.rs).
    pub(crate) fn graph_shot(&mut self, at: crate::ui_shots::GraphShot, tries: &[(&str, f64)]) {
        use crate::ui_shots::GraphShot;
        if at != GraphShot::None && graph::graphs(&self.game.doc).is_empty() {
            self.new_animation_graph(true);
        }
        self.open_animation_graph(None);
        let d = &self.game.doc;
        let Some(g) = graph::graphs(d).first().copied() else { return };
        let Some(m) = graph::shown(d, Level::Graph(g)).into_iter().find(|n| graph::kind(d, *n) == Kind::Machine) else { return };
        let state = |name: &str| graph::states(d, m).into_iter().find(|s| graph::name(d, *s) == name);
        let (level, pick) = match at {
            GraphShot::None => return,
            GraphShot::Whole => (Level::Graph(g), Some(m)),
            GraphShot::States => (Level::Machine(m), None),
            GraphShot::State(name) => (Level::Machine(m), state(name)),
            GraphShot::Way(to) => (Level::Machine(m), graph::ways(d, m).into_iter().find(|w| Some(w.to) == state(to)).map(|w| w.r)),
            GraphShot::Inside(name) => {
                let Some(s) = state(name) else { return };
                (Level::State(s), graph::source(d, s))
            }
        };
        self.select(pick.into_iter().collect());
        self.graph_window.go(level);
        for (name, value) in tries {
            let value = match self.graph_window.preview.value(name) {
                Some(Param::Bool(_)) => Param::Bool(*value != 0.0),
                _ => Param::Number(*value),
            };
            self.graph_window.preview.set(name, value);
        }
    }

    /// The panel is closed: nothing goes on playing behind it.
    pub(crate) fn rest_animation_graph(&mut self) {
        if self.graph_window.preview.player.is_some() {
            self.graph_window.preview = Preview::default();
        }
    }

    /// Delete and Duplicate of what is picked in a graph. False when that is
    /// something else.
    pub(crate) fn graph_edit(&mut self, copy: bool) -> bool {
        let d = &mut self.game.doc;
        let picked = d.selection.clone();
        let inside = |r: &Ref| graph::graph_of(d, *r).is_some_and(|g| g != *r);
        if picked.is_empty() || !picked.iter().all(inside) {
            return false;
        }
        if copy {
            let made = graph::duplicate(d, &picked);
            if !made.is_empty() {
                self.select(made);
            }
        } else {
            graph::remove(d, &picked);
            d.selection.retain(|r| d.dom.get_by_ref(*r).is_some());
        }
        true
    }
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Output => "user",
        Kind::Clip => "run",
        Kind::Line => "adjustments-horizontal",
        Kind::Plane => "arrows-move",
        Kind::Layer => "stack-2",
        Kind::YesNo => "arrows-split",
        Kind::Number => "list-numbers",
        Kind::Machine => "sitemap",
        Kind::Speed => "gauge",
        Kind::Add | Kind::Over => "plus",
        Kind::Subtract => "minus",
        Kind::Other => "x",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_box_is_no_change_to_how_it_plays() {
        let mut d = Document::new_place();
        d.ensure_services();
        let g = graph::new_player(&mut d).unwrap();
        let is = signature(&d, g);
        let node = graph::nodes(&d, g)[1];
        graph::move_to(&mut d, &[(node, "Pos", [5.0, 6.0])], 1);
        assert_eq!(signature(&d, g), is);
        graph::set(&mut d, "", node, &[("Speed", Some(Variant::Float64(2.0)))], None);
        assert_ne!(signature(&d, g), is);
    }

    #[test]
    fn every_kind_has_a_picture() {
        for (kind, ..) in graph::KINDS {
            assert!(renge_engine::ti::has(icon(*kind)), "{kind:?}");
        }
    }

    /// The panel in an editor of its own, with a pointer.
    struct Hand {
        ctx: egui::Context,
        app: crate::app::RengeApp,
        time: f64,
    }

    impl Hand {
        fn new() -> Self {
            let ctx = egui::Context::default();
            renge_engine::ti::install(&ctx);
            let mut app = crate::app::RengeApp::new_in(&ctx, None, None, None, crate::app::Harness::test_empty(), false);
            app.ed.game.doc = Document::new_place();
            app.ed.game.doc.ensure_services();
            Self { ctx, app, time: 0.0 }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1300.0, 800.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let ed = &mut self.app.ed;
            let mut out = self.ctx.run_ui(input, |ui| ed.animation_graph_ui(ui));
            out.textures_delta.clear();
        }

        /// A place of the graph on the screen.
        fn at(&self, x: f32, y: f32) -> egui::Pos2 {
            self.app.ed.graph_window.canvas.on_screen(self.app.ed.ui_rects["graph.canvas"], egui::pos2(x, y))
        }

        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
            use egui::{Event, Modifiers, PointerButton};
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            for n in 1..=4 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * (n as f32 / 4.0))]);
            }
            self.frame(vec![button(to, false)]);
            // (long enough after not to be half of a double click)
            self.time += 1.0;
            self.frame(Vec::new());
        }
    }

    #[test]
    fn boxes_are_moved_joined_and_taken_apart_with_the_pointer() {
        let mut h = Hand::new();
        h.frame(Vec::new());
        h.app.ed.new_animation_graph(false);
        let d = &mut h.app.ed.game.doc;
        let g = graph::graphs(d)[0];
        let level = Level::Graph(g);
        let output = graph::nodes(d, g)[0];
        let clip = graph::add_node(d, level, Kind::Clip, [0.0, 0.0]).unwrap();
        let line = graph::add_node(d, level, Kind::Line, [0.0, 150.0]).unwrap();
        h.app.ed.graph_window.canvas.fit();
        h.frame(Vec::new());
        h.frame(Vec::new());

        // From the dot of the animation to the result's pin (at 320, 0).
        let (from, to) = (h.at(176.0, 13.0), h.at(320.0, 36.0));
        h.drag(from, to);
        assert_eq!(graph::pins(&h.app.ed.game.doc, output)[0].from, Some(clip));
        // Off that pin, onto the blend line's.
        let (from, to) = (h.at(320.0, 36.0), h.at(0.0, 150.0 + 26.0 + 16.0 + 10.0));
        h.drag(from, to);
        let d = &h.app.ed.game.doc;
        assert_eq!(graph::pins(d, output)[0].from, None);
        assert_eq!(graph::pins(d, line)[0].from, Some(clip));
        // By its head, somewhere else: one step to undo.
        let steps = d.undo_len();
        let (from, to) = (h.at(80.0, 163.0), h.at(80.0, 263.0));
        h.drag(from, to);
        let d = &mut h.app.ed.game.doc;
        assert_eq!((graph::place(d, line, "Pos"), d.undo_len()), (Some([0.0, 250.0]), steps + 1));
        assert_eq!(d.selection, [line]);
        // What is picked is what Delete takes.
        h.app.ed.delete();
        assert!(!h.app.ed.game.doc.exists(line) && h.app.ed.game.doc.exists(clip));
        h.app.ed.game.doc.selection = vec![g];
        h.app.ed.delete();
        assert!(!h.app.ed.game.doc.exists(g), "a graph itself is deleted as anything else");
        h.frame(Vec::new());
    }

    #[test]
    fn states_are_joined_with_the_pointer() {
        let mut h = Hand::new();
        h.app.ed.new_animation_graph(false);
        let d = &mut h.app.ed.game.doc;
        let g = graph::graphs(d)[0];
        let machine = graph::add_node(d, Level::Graph(g), Kind::Machine, [0.0, 0.0]).unwrap();
        let first = graph::states(d, machine)[0];
        let run = graph::add_state(d, machine, "Run", [300.0, 100.0]);
        h.app.ed.graph_window.go(Level::Machine(machine));
        h.frame(Vec::new());
        h.frame(Vec::new());
        let (from, to) = (h.at(136.0, 23.0), h.at(370.0, 120.0));
        h.drag(from, to);
        let d = &h.app.ed.game.doc;
        let ways = graph::ways(d, machine);
        assert_eq!(ways.iter().map(|w| (w.from, w.to)).collect::<Vec<_>>(), [(Some(first), run)]);
        assert_eq!(d.selection, [ways[0].r]);
        assert!(canvas::when(d, ways[0].r).starts_with("never"));
    }
}
