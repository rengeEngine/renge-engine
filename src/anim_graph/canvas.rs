//! The boxes and wires of the Animation Graph panel.

use std::collections::HashMap;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use rbx_dom_weak::types::Ref;
use renge_core::anim_graph::{self as graph, Into, Kind, Level};
use renge_core::doc::Document;
use renge_engine::{theme, ti};

use super::{animation_name, choices, icon, pick_animation, GraphWindow};
use crate::app::Editor;

/// Where the boxes that are nothing of their own lie: "Any State" of a
/// machine, and the result of a state.
pub(super) const ANY: &str = graph::ANY;
pub(super) const OUT: &str = "OutPos";

const WIDTH: f32 = 176.0;
const HEAD: f32 = 26.0;
const LINE: f32 = 16.0;
const ROW: f32 = 20.0;
const STATE: Vec2 = Vec2::new(136.0, 46.0);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Node(Ref),
    State(Ref),
    /// The machine whose any state it is.
    Any(Ref),
    /// The state whose result it is.
    Out(Ref),
}

impl Item {
    /// Where its place is kept.
    fn kept(self) -> (Ref, &'static str) {
        match self {
            Item::Node(r) | Item::State(r) => (r, "Pos"),
            Item::Any(r) => (r, ANY),
            Item::Out(r) => (r, OUT),
        }
    }

    fn picked(self) -> Option<Ref> {
        match self {
            Item::Node(r) | Item::State(r) => Some(r),
            _ => None,
        }
    }
}

struct Pin {
    label: String,
    into: Into,
    from: Option<Ref>,
    wire: Option<Ref>,
}

struct Box {
    item: Item,
    rect: Rect,
    kind: Kind,
    title: String,
    about: String,
    pins: Vec<Pin>,
    /// Whether a pose comes out of it.
    gives: bool,
}

impl Box {
    fn pin(&self, n: usize) -> Pos2 {
        let top = self.rect.top() + HEAD + if self.about.is_empty() { 0.0 } else { LINE };
        pos2(self.rect.left(), top + ROW * (n as f32 + 0.5))
    }

    fn out(&self) -> Pos2 {
        match self.item {
            Item::State(_) | Item::Any(_) => self.rect.right_center(),
            _ => pos2(self.rect.right(), self.rect.top() + HEAD * 0.5),
        }
    }
}

enum Drag {
    Pan,
    Pick(Pos2),
    Move { serial: u64, from: Pos2, start: Vec<(Item, Pos2)> },
    /// A pose on its way to a pin.
    Wire(Ref),
    /// An arrow from a state, or from any.
    Way(Option<Ref>),
}

struct Menu {
    /// On the screen, and in the graph.
    at: Pos2,
    place: Pos2,
    of: MenuOf,
    search: String,
    fresh: bool,
}

enum MenuOf {
    /// What to add, and the pose waiting for it or the state it follows.
    Add(Option<Ref>, Option<Option<Ref>>),
    Picked(Ref),
}

pub(super) struct Canvas {
    pan: Vec2,
    zoom: f32,
    fit: bool,
    drag: Option<Drag>,
    drags: u64,
    menu: Option<Menu>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self { pan: Vec2::ZERO, zoom: 1.0, fit: true, drag: None, drags: 0, menu: None }
    }
}

impl Canvas {
    /// Where a place of the graph is, with the canvas at `view`.
    #[cfg(test)]
    pub(super) fn on_screen(&self, view: Rect, p: Pos2) -> Pos2 {
        view.min + self.pan + p.to_vec2() * self.zoom
    }

    pub(super) fn fit(&mut self) {
        (self.fit, self.drag, self.menu) = (true, None, None);
    }
}

/// What the wire of a pose that is mixed says about it.
fn pin_label(d: &Document, kind: Kind, name: &str, wire: Option<Ref>) -> String {
    let short = |n: f64| format!("{}", (n * 10.0).round() / 10.0);
    match kind {
        Kind::Line => short(wire.and_then(|w| graph::number(d, w, "Position")).unwrap_or(0.0)),
        Kind::Plane => {
            let [x, y] = wire.and_then(|w| graph::place(d, w, "Position")).unwrap_or_default();
            format!("{}, {}", short(x as f64), short(y as f64))
        }
        Kind::YesNo => if name == "True" { "Yes" } else { "No" }.into(),
        Kind::Add if name == "Additive" => "Added".into(),
        _ => name.into(),
    }
}

fn describe(d: &Document, node: Ref, kind: Kind) -> (String, String) {
    let by = |key: &str| graph::formula(d, node, key);
    let title = graph::name(d, node);
    match kind {
        Kind::Clip => {
            let title = graph::animation(d, node).map_or_else(|| "Pick an animation".into(), |a| animation_name(d, &a));
            (title, by("Speed").filter(|s| s != "1").map_or_else(String::new, |s| format!("speed {s}")))
        }
        Kind::Line => (title, by("X").map_or_else(|| "by nothing yet".into(), |x| format!("by {x}"))),
        Kind::Plane => match (by("X"), by("Y")) {
            (Some(x), Some(y)) => (title, format!("by {x}, {y}")),
            _ => (title, "by nothing yet".into()),
        },
        Kind::Layer => (title, format!("on {}", super::details::bones_title(&graph::text(d, node, "Bones").unwrap_or_default()))),
        Kind::YesNo => (title, by("Selected").map_or_else(|| "if nothing yet".into(), |s| format!("if {s}"))),
        Kind::Number => (title, by("Selected").map_or_else(|| "by nothing yet".into(), |s| format!("by {s}"))),
        Kind::Machine => (title, format!("{} states", graph::states(d, node).len())),
        Kind::Speed => (title, format!("× {}", by("Speed").unwrap_or_else(|| "1".into()))),
        _ => (title, String::new()),
    }
}

/// The boxes of a level, each where it was put or else where it fits.
fn boxes(d: &Document, level: Level) -> Vec<Box> {
    let mut out = Vec::new();
    if let Level::Machine(m) = level {
        let states = graph::states(d, m);
        let mut left = f32::INFINITY;
        for (n, s) in states.iter().enumerate() {
            let turn = std::f32::consts::TAU * n as f32 / states.len() as f32;
            let round = 90.0 + 30.0 * states.len() as f32;
            let at = graph::place(d, *s, "Pos").unwrap_or([round * turn.cos() * 1.4, round * turn.sin()]);
            left = left.min(at[0]);
            let inside = graph::source(d, *s);
            let about = match inside.map(|n| (n, graph::kind(d, n))) {
                None => "nothing in it".into(),
                Some((n, Kind::Clip)) => describe(d, n, Kind::Clip).0,
                Some((_, kind)) => kind.title().into(),
            };
            let rect = Rect::from_min_size(at.into(), STATE);
            let kind = inside.map_or(Kind::Other, |n| graph::kind(d, n));
            out.push(Box { item: Item::State(*s), rect, kind, title: graph::name(d, *s), about, pins: Vec::new(), gives: true });
        }
        let at = graph::place(d, m, ANY).unwrap_or([if left.is_finite() { left - 200.0 } else { 0.0 }, -200.0]);
        let rect = Rect::from_min_size(at.into(), vec2(100.0, 30.0));
        out.push(Box { item: Item::Any(m), rect, kind: Kind::Other, title: "Any State".into(), about: String::new(), pins: Vec::new(), gives: true });
        return out;
    }
    let nodes = graph::shown(d, level);
    for r in &nodes {
        let kind = graph::kind(d, *r);
        let (title, about) = describe(d, *r, kind);
        let mut pins: Vec<Pin> = graph::pins(d, *r)
            .into_iter()
            .map(|p| Pin { label: pin_label(d, kind, &p.name, p.wire), into: Into::Pin(*r, p.name), from: p.from, wire: p.wire })
            .collect();
        if kind.grows() {
            pins.push(Pin { label: "add a pose".into(), into: Into::New(*r), from: None, wire: None });
        }
        let tall = HEAD + if about.is_empty() { 0.0 } else { LINE } + ROW * pins.len() as f32 + 6.0;
        let at = graph::place(d, *r, "Pos").unwrap_or([f32::NAN, 0.0]);
        let rect = Rect::from_min_size(at.into(), vec2(WIDTH, tall));
        out.push(Box { item: Item::Node(*r), rect, kind, title, about, pins, gives: kind != Kind::Output });
    }
    if let Level::State(s) = level {
        let right = out.iter().map(|b| b.rect.right()).filter(|r| r.is_finite()).fold(0.0, f32::max);
        let at = graph::place(d, s, OUT).unwrap_or([right + 90.0, 0.0]);
        let pins = vec![Pin { label: "Pose".into(), into: Into::State(s), from: graph::source(d, s), wire: None }];
        let rect = Rect::from_min_size(at.into(), vec2(130.0, HEAD + ROW + 6.0));
        out.push(Box { item: Item::Out(s), rect, kind: Kind::Output, title: "Result".into(), about: String::new(), pins, gives: false });
    }
    place_the_rest(&mut out);
    out
}

/// Those a script made have no place: in columns by how far they are from the
/// result.
fn place_the_rest(boxes: &mut [Box]) {
    if boxes.iter().all(|b| b.rect.left().is_finite()) {
        return;
    }
    let into: HashMap<Ref, usize> =
        boxes.iter().enumerate().flat_map(|(n, b)| b.pins.iter().filter_map(move |p| Some((p.from?, n)))).collect();
    let mut tall: HashMap<usize, f32> = HashMap::new();
    for n in 0..boxes.len() {
        let (mut at, mut far) = (n, 0);
        while let Some(next) = boxes[at].item.picked().and_then(|r| into.get(&r)).filter(|_| far < 32) {
            (at, far) = (*next, far + 1);
        }
        if !boxes[n].rect.left().is_finite() {
            let y = tall.entry(far).or_insert(0.0);
            let size = boxes[n].rect.height();
            boxes[n].rect = Rect::from_min_size(pos2(-(far as f32) * (WIDTH + 70.0), *y), vec2(boxes[n].rect.height().max(WIDTH), size));
            *y += size + 24.0;
        }
    }
}

/// An arrow, in the graph: its ends at the edges of the boxes and its middle.
struct Arrow {
    way: graph::Way,
    ends: [Pos2; 2],
    middle: Pos2,
}

/// Where a line from `p` inside a box leaves it.
fn edge(b: Rect, p: Pos2, along: Vec2) -> Pos2 {
    let far = |p: f32, along: f32, lo: f32, hi: f32| match along {
        a if a > 1e-4 => (hi - p) / a,
        a if a < -1e-4 => (lo - p) / a,
        _ => f32::INFINITY,
    };
    p + along * far(p.x, along.x, b.left(), b.right()).min(far(p.y, along.y, b.top(), b.bottom())).max(0.0)
}

fn arrows(d: &Document, machine: Ref, boxes: &[Box]) -> Vec<Arrow> {
    let find = |r: Option<Ref>| boxes.iter().find(|b| b.item == r.map_or(Item::Any(machine), Item::State)).map(|b| b.rect);
    let ways = graph::ways(d, machine);
    let mut had: HashMap<(Option<Ref>, Ref), usize> = HashMap::new();
    let mut out = Vec::new();
    for way in &ways {
        let (Some(a), Some(b)) = (find(way.from), find(Some(way.to))) else { continue };
        let along = (b.center() - a.center()).normalized();
        if !along.is_finite() || along == Vec2::ZERO {
            continue;
        }
        // Each direction has a side of its own, and so has each of several.
        let n = had.entry((way.from, way.to)).or_insert(0);
        let aside = vec2(-along.y, along.x) * (7.0 + 14.0 * *n as f32);
        *n += 1;
        let (from, to) = (edge(a, a.center() + aside, along), edge(b, b.center() + aside, -along));
        out.push(Arrow { way: *way, ends: [from, to], middle: from + (to - from) * 0.5 });
    }
    out
}

fn near_line(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-3)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn curve([a, b]: [Pos2; 2]) -> [Pos2; 4] {
    let bend = vec2(((b.x - a.x).abs() * 0.5).clamp(24.0, 120.0), 0.0);
    [a, a + bend, b - bend, b]
}

fn on_curve([a, b, c, e]: [Pos2; 4], t: f32) -> Pos2 {
    let l = |p: Pos2, q: Pos2| p + (q - p) * t;
    let (ab, bc, ce) = (l(a, b), l(b, c), l(c, e));
    l(l(ab, bc), l(bc, ce))
}

/// What says when an arrow is taken, in a few words.
pub(super) fn when(d: &Document, way: Ref) -> String {
    let mut out: Vec<String> = graph::formula(d, way, "Condition").into_iter().collect();
    if graph::flag(d, way, "AtEnd") == Some(true) {
        out.push("at the end".into());
    }
    if let Some(s) = graph::number(d, way, "After").filter(|s| *s > 0.0) {
        out.push(format!("after {s} s"));
    }
    if out.is_empty() { "never: it needs a condition".into() } else { out.join(", ") }
}

fn tint(kind: Kind) -> Color32 {
    let [r, g, b] = match kind {
        Kind::Output => [96, 104, 118],
        Kind::Clip => [58, 118, 92],
        Kind::Line | Kind::Plane => [62, 104, 158],
        Kind::Layer | Kind::Over | Kind::Add | Kind::Subtract => [126, 88, 148],
        Kind::YesNo | Kind::Number => [160, 112, 52],
        Kind::Machine => [150, 74, 80],
        Kind::Speed => [92, 116, 62],
        Kind::Other => [110, 82, 82],
    };
    Color32::from_rgb(r, g, b)
}

impl Editor {
    pub(super) fn graph_canvas_ui(&mut self, ui: &mut egui::Ui, w: &mut GraphWindow, editing: bool) {
        let Some(level) = w.level else { return };
        let (view, r) = ui.allocate_exact_size(ui.available_size_before_wrap(), Sense::click_and_drag());
        self.ui_rects.insert("graph.canvas", view);
        let all = boxes(&self.game.doc, level);
        let mut c = std::mem::take(&mut w.canvas);
        if c.fit && view.width() > 50.0 {
            let around = all.iter().fold(Rect::NOTHING, |r, b| r.union(b.rect)).expand(40.0);
            c.zoom = (view.width() / around.width()).min(view.height() / around.height()).clamp(0.35, 1.0);
            c.pan = view.size() * 0.5 - around.center().to_vec2() * c.zoom;
            c.fit = false;
        }
        // Wheel and pinch: a mouse wheel zooms, two fingers move.
        if r.hovered() {
            let (scroll, pinch, wheel, at) = ui.input(|i| {
                let wheel = i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { unit, .. } if *unit != egui::MouseWheelUnit::Point));
                (i.smooth_scroll_delta(), i.zoom_delta(), wheel, i.pointer.hover_pos())
            });
            let times = if wheel { (scroll.y * 0.004).exp() } else { pinch };
            if times != 1.0 {
                let zoom = (c.zoom * times).clamp(0.2, 2.0);
                let at = at.unwrap_or(view.center()) - view.min;
                c.pan = at - (at - c.pan) * (zoom / c.zoom);
                c.zoom = zoom;
            } else if !wheel {
                c.pan += scroll;
            }
        }
        let (pan, zoom) = (c.pan, c.zoom);
        let screen = move |p: Pos2| view.min + pan + p.to_vec2() * zoom;
        let back = move |p: Pos2| ((p - view.min - pan) / zoom).to_pos2();
        let on_screen = move |r: Rect| Rect::from_min_max(screen(r.min), screen(r.max));
        let ways = match level {
            Level::Machine(m) => arrows(&self.game.doc, m, &all),
            _ => Vec::new(),
        };
        // Every wire: its curve, where it goes and its instance.
        let source = |r: Ref| all.iter().find(|b| b.item == Item::Node(r));
        let wires: Vec<([Pos2; 4], Option<Ref>)> = all
            .iter()
            .flat_map(|b| b.pins.iter().enumerate().map(move |(n, p)| (b.pin(n), p)))
            .filter_map(|(to, p)| Some((curve([source(p.from?)?.out(), to]), p.wire)))
            .collect();

        // What is under a point, on top first.
        let reach = 9.0 / zoom.min(1.0);
        let way_at = |p: Pos2| ways.iter().find(|a| a.middle.distance(p) < 10.0 || near_line(p, a.ends[0], a.ends[1]) < 5.0 / zoom).map(|a| a.way.r);
        let out_at = |p: Pos2| all.iter().rev().find(|b| b.gives && b.out().distance(p) < reach);
        let pin_at = |p: Pos2| {
            let near = |b: &Box, n: usize| Rect::from_min_max(b.pin(n) - vec2(reach, ROW * 0.5), b.pin(n) + vec2(WIDTH * 0.5, ROW * 0.5)).contains(p);
            all.iter().rev().find_map(|b| (0..b.pins.len()).find(|n| near(b, *n)).map(|n| (b, n)))
        };
        let box_at = |p: Pos2| all.iter().rev().find(|b| b.rect.contains(p));
        let wire_at = |p: Pos2| {
            let near = |c: &[Pos2; 4]| (0..24).any(|i| near_line(p, on_curve(*c, i as f32 / 24.0), on_curve(*c, (i + 1) as f32 / 24.0)) < 5.0 / zoom);
            wires.iter().find(|w| near(&w.0)).and_then(|w| w.1)
        };

        let pointer = r.hover_pos().or_else(|| ui.input(|i| i.pointer.latest_pos())).map(back);
        let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let mut go = None;
        let mut open_menu = None;

        if r.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).map(back) {
                c.menu = None;
                c.drag = Some(if !ui.input(|i| i.pointer.button_down(PointerButton::Primary)) || !editing {
                    Drag::Pan
                } else if let Some(b) = out_at(p) {
                    match b.item {
                        Item::Node(r) => Drag::Wire(r),
                        Item::State(r) => Drag::Way(Some(r)),
                        _ => Drag::Way(None),
                    }
                } else if let Some((from, b, n)) = pin_at(p).filter(|(b, n)| b.pin(*n).distance(p) < reach * 1.6).and_then(|(b, n)| Some((b.pins[n].from?, b, n))) {
                    // Off the pin it is in.
                    match (&b.pins[n].wire, &b.pins[n].into) {
                        (Some(w), _) | (None, Into::State(w)) => graph::disconnect(&mut self.game.doc, *w),
                        _ => {}
                    }
                    Drag::Wire(from)
                } else if let Some(b) = box_at(p) {
                    if let Some(r) = b.item.picked().filter(|r| !self.game.doc.selection.contains(r)) {
                        self.select(vec![r]);
                    }
                    c.drags += 1;
                    let picked = &self.game.doc.selection;
                    let along = |o: &&Box| o.item == b.item || (b.item.picked().is_some() && o.item.picked().is_some_and(|r| picked.contains(&r)));
                    let start = all.iter().filter(along).map(|o| (o.item, o.rect.min)).collect();
                    // (a drag of its own to undo, also in another window later)
                    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u64) ^ c.drags;
                    Drag::Move { serial, from: p, start }
                } else {
                    Drag::Pick(p)
                });
            }
        }
        if let (Some(drag), Some(p)) = (&c.drag, pointer) {
            match drag {
                Drag::Pan => c.pan += r.drag_delta(),
                Drag::Move { serial, from, start } if r.dragged() => {
                    let by = p - *from;
                    let to: Vec<_> = start
                        .iter()
                        .map(|(item, at)| {
                            let (r, key) = item.kept();
                            // (in steps, so that things line up)
                            (r, key, *at + by)
                        })
                        .map(|(r, key, at)| (r, key, [(at.x / 10.0).round() * 10.0, (at.y / 10.0).round() * 10.0]))
                        .collect();
                    graph::move_to(&mut self.game.doc, &to, *serial);
                }
                _ => {}
            }
        }
        if r.drag_stopped() {
            match (c.drag.take(), pointer) {
                (Some(Drag::Wire(from)), Some(p)) => match pin_at(p) {
                    Some((b, n)) => {
                        if !graph::connect(&mut self.game.doc, from, &b.pins[n].into) {
                            self.warn("A pose can't go back into what it is made of");
                        }
                    }
                    None if box_at(p).is_none() => open_menu = Some((p, MenuOf::Add(Some(from), None))),
                    // Dropped on the box: its first free pin.
                    None => {
                        let free = box_at(p).and_then(|b| b.pins.iter().find(|p| p.from.is_none()));
                        if let Some(pin) = free {
                            graph::connect(&mut self.game.doc, from, &pin.into);
                        }
                    }
                },
                (Some(Drag::Way(from)), Some(p)) => match (level, box_at(p).map(|b| b.item)) {
                    (Level::Machine(m), Some(Item::State(to))) => {
                        if let Some(way) = graph::add_way(&mut self.game.doc, m, from, to) {
                            self.select(vec![way]);
                        }
                    }
                    (Level::Machine(_), None) => open_menu = Some((p, MenuOf::Add(None, Some(from)))),
                    _ => {}
                },
                (Some(Drag::Pick(from)), Some(p)) => {
                    let area = Rect::from_two_pos(from, p);
                    let mut picked: Vec<Ref> = if more { self.game.doc.selection.clone() } else { Vec::new() };
                    picked.extend(all.iter().filter(|b| b.rect.intersects(area)).filter_map(|b| b.item.picked()));
                    picked.dedup();
                    self.select(picked);
                }
                _ => {}
            }
        }
        if let (true, Some(p)) = (r.clicked() || r.secondary_clicked(), pointer) {
            c.menu = None;
            let hit = way_at(p).filter(|_| box_at(p).is_none()).or_else(|| box_at(p).and_then(|b| b.item.picked())).or_else(|| wire_at(p));
            match hit {
                Some(hit) if more && r.clicked() => {
                    let mut picked = self.game.doc.selection.clone();
                    match picked.iter().position(|r| *r == hit) {
                        Some(n) => drop(picked.remove(n)),
                        None => picked.push(hit),
                    }
                    self.select(picked);
                }
                Some(hit) => {
                    if !(r.secondary_clicked() && self.game.doc.selection.contains(&hit)) {
                        self.select(vec![hit]);
                    }
                    if r.secondary_clicked() {
                        open_menu = Some((p, MenuOf::Picked(hit)));
                    }
                }
                None if r.secondary_clicked() => open_menu = Some((p, MenuOf::Add(None, None))),
                None => self.select(vec![match level {
                    Level::Graph(g) => g,
                    Level::Machine(r) | Level::State(r) => r,
                }]),
            }
        }
        if let (true, Some(p)) = (r.double_clicked(), pointer) {
            go = match box_at(p).map(|b| (b.item, b.kind)) {
                Some((Item::Node(r), Kind::Machine)) => Some(Level::Machine(r)),
                Some((Item::State(r), _)) => Some(Level::State(r)),
                _ => None,
            };
        }

        // ------------------------------------------------------------ drawing
        let p = ui.painter_at(view);
        p.rect_filled(view, 0, theme::panel_dark());
        let step = 40.0 * zoom * if zoom < 0.5 { 2.0 } else { 1.0 };
        let faint = Stroke::new(1.0, theme::divider().gamma_multiply(0.45));
        for n in 0..=(view.width() / step) as i32 + 1 {
            p.vline(view.left() + pan.x.rem_euclid(step) + step * (n - 1) as f32, view.y_range(), faint);
        }
        for n in 0..=(view.height() / step) as i32 + 1 {
            p.hline(view.x_range(), view.top() + pan.y.rem_euclid(step) + step * (n - 1) as f32, faint);
        }
        // (whole and half sizes only: each size is drawn into the font's picture)
        let font = |size: f32| FontId::proportional(((size * zoom * 2.0).round() * 0.5).max(4.0));
        let write = |at: Pos2, align: Align2, text: &str, size: f32, color: Color32, room: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room * zoom);
            let galley = p.layout_job(job);
            let rect = align.anchor_size(screen(at), galley.size());
            p.galley(rect.min, galley, color);
        };
        let picked = self.game.doc.selection.clone();
        let d = &self.game.doc;
        let on = |state: Ref| {
            let id = graph::text(d, state, "Id")?;
            let now = w.preview.active.iter().find(|a| a.id == id);
            now.map(|a| a.share).or_else(|| w.preview.active.iter().find(|a| a.from.as_ref() == Some(&id) && a.share < 1.0).map(|a| 1.0 - a.share))
        };
        let draw_curve = |c: [Pos2; 4], stroke: Stroke| {
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(c.map(screen), false, Color32::TRANSPARENT, stroke));
        };
        let quiet = theme::text_dim();
        for (c, wire) in &wires {
            let sel = wire.is_some_and(|w| picked.contains(&w));
            draw_curve(*c, Stroke::new(if sel { 3.0 } else { 2.0 }, if sel { theme::accent() } else { quiet }));
        }
        let arrow_head = |to: Pos2, along: Vec2, color: Color32| {
            let side = vec2(-along.y, along.x) * 5.0;
            let tail = to - along * 9.0;
            p.add(egui::Shape::convex_polygon(vec![screen(to), screen(tail + side), screen(tail - side)], color, Stroke::NONE));
        };
        let hovered = pointer.filter(|_| r.hovered() && c.drag.is_none());
        let over_way = hovered.filter(|p| box_at(*p).is_none()).and_then(way_at);
        for a in &ways {
            let sel = picked.contains(&a.way.r);
            // Lit while it goes along it.
            let from = a.way.from.and_then(|f| graph::text(d, f, "Id"));
            let to = graph::text(d, a.way.to, "Id");
            let going = w.preview.active.iter().any(|s| s.share < 1.0 && Some(&s.id) == to.as_ref() && (from.is_none() || s.from == from));
            let color = if sel || going { theme::accent() } else if over_way == Some(a.way.r) { theme::text() } else { quiet };
            p.line_segment(a.ends.map(screen), Stroke::new(if sel || going { 2.5 } else { 1.5 }, color));
            let along = (a.ends[1] - a.ends[0]).normalized();
            arrow_head(a.ends[1], along, color);
            p.circle(screen(a.middle), 6.5 * zoom, theme::panel(), Stroke::new(1.5, color));
            let never = when(d, a.way.r).starts_with("never");
            if never {
                write(a.middle, Align2::CENTER_CENTER, "!", 10.0, theme::warn(), 20.0);
            } else {
                arrow_head(a.middle + along * 4.0, along * 0.8, color);
            }
        }
        for b in &all {
            let rect = on_screen(b.rect);
            if !rect.intersects(view) {
                continue;
            }
            let sel = b.item.picked().is_some_and(|r| picked.contains(&r));
            let share = match b.item {
                Item::State(s) => on(s),
                _ => None,
            };
            let round = (6.0 * zoom).round() as u8;
            p.rect_filled(rect, round, theme::panel());
            if let Some(share) = share {
                p.rect_filled(rect, round, theme::accent().gamma_multiply(0.28 * share));
            }
            let border = if sel { Stroke::new(2.0, theme::accent()) } else { Stroke::new(1.0, theme::divider()) };
            match b.item {
                Item::Node(_) | Item::Out(_) => {
                    let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD * zoom));
                    let corners = egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
                    let fill = tint(b.kind);
                    p.rect_filled(head, corners, fill);
                    let ink = theme::text_on(fill);
                    let mark = Rect::from_center_size(head.left_center() + vec2(14.0, 0.0) * zoom, Vec2::splat(15.0 * zoom));
                    ti::paint(&p, mark, icon(b.kind), ink);
                    let missing = b.kind == Kind::Clip && b.title == "Pick an animation";
                    write(b.rect.min + vec2(26.0, HEAD * 0.5), Align2::LEFT_CENTER, &b.title, 13.0, ink, b.rect.width() - 42.0);
                    let about = match b.item {
                        // Which of its states it is in.
                        Item::Node(m) if b.kind == Kind::Machine => {
                            let inside = |id: &str| graph::states(d, m).into_iter().any(|s| graph::text(d, s, "Id").as_deref() == Some(id));
                            w.preview.active.iter().find(|a| inside(&a.id)).map_or(b.about.clone(), |a| format!("now: {}", a.name))
                        }
                        _ => b.about.clone(),
                    };
                    write(b.rect.min + vec2(12.0, HEAD + LINE * 0.5 + 1.0), Align2::LEFT_CENTER, &about, 11.0, if missing { theme::warn() } else { quiet }, b.rect.width() - 20.0);
                    for (n, pin) in b.pins.iter().enumerate() {
                        let at = b.pin(n);
                        let new = matches!(pin.into, Into::New(_));
                        let fill = if pin.from.is_some() { theme::text() } else { theme::panel_dark() };
                        p.circle(screen(at), 5.0 * zoom, fill, Stroke::new(1.5, if new { theme::divider() } else { quiet }));
                        write(at + vec2(12.0, 0.0), Align2::LEFT_CENTER, &pin.label, 12.0, if new { quiet } else { theme::text() }, b.rect.width() - 24.0);
                    }
                }
                Item::State(s) => {
                    let first = match level {
                        Level::Machine(m) => graph::first_state(d, m) == Some(s),
                        _ => false,
                    };
                    let mark = Rect::from_center_size(rect.left_center() + vec2(16.0, 0.0) * zoom, Vec2::splat(16.0 * zoom));
                    ti::paint(&p, mark, icon(b.kind), theme::text_dim());
                    write(b.rect.min + vec2(30.0, 15.0), Align2::LEFT_CENTER, &b.title, 14.0, theme::text(), b.rect.width() - 44.0);
                    write(b.rect.min + vec2(30.0, 32.0), Align2::LEFT_CENTER, &b.about, 12.0, quiet, b.rect.width() - 44.0);
                    if first {
                        write(b.rect.left_top() + vec2(4.0, -8.0), Align2::LEFT_CENTER, "Starts here", 12.0, theme::success(), 90.0);
                    }
                }
                Item::Any(_) => write(b.rect.center() - vec2(4.0, 0.0), Align2::CENTER_CENTER, &b.title, 13.0, quiet, b.rect.width() - 12.0),
            }
            p.rect_stroke(rect, round, border, StrokeKind::Outside);
            if b.gives {
                let near = hovered.is_some_and(|h| b.out().distance(h) < reach);
                let color = if near { theme::accent() } else { quiet };
                p.circle(screen(b.out()), if near { 6.5 } else { 5.0 } * zoom, theme::panel_dark(), Stroke::new(1.5, color));
            }
        }
        match (&c.drag, pointer) {
            (Some(Drag::Wire(from)), Some(at)) => {
                if let Some(b) = source(*from) {
                    let to = pin_at(at).map_or(at, |(b, n)| b.pin(n));
                    draw_curve(curve([b.out(), to]), Stroke::new(2.0, theme::accent()));
                }
            }
            (Some(Drag::Way(from)), Some(at)) => {
                let from = all.iter().find(|b| match (from, b.item) {
                    (Some(f), Item::State(s)) => *f == s,
                    (None, Item::Any(_)) => true,
                    _ => false,
                });
                if let Some(b) = from {
                    p.line_segment([screen(b.out()), screen(at)], Stroke::new(2.0, theme::accent()));
                    arrow_head(at, (at - b.out()).normalized(), theme::accent());
                }
            }
            (Some(Drag::Pick(from)), Some(at)) => {
                let area = on_screen(Rect::from_two_pos(*from, at));
                p.rect(area, 0, theme::accent().gamma_multiply(0.12), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
            }
            _ => {}
        }
        if let (Some(at), Some(way)) = (hovered, over_way) {
            // (over the picture, beside the pointer)
            let galley = p.layout_no_wrap(when(d, way), FontId::proportional(12.0), theme::text());
            let rect = Rect::from_min_size(screen(at) + vec2(14.0, 10.0), galley.size() + vec2(12.0, 8.0));
            p.rect(rect, 4, theme::panel(), Stroke::new(1.0, theme::divider()), StrokeKind::Outside);
            p.galley(rect.min + vec2(6.0, 4.0), galley, theme::text());
        }
        let hint = match level {
            Level::Machine(_) => "Right-click: add a state. Drag from a dot: join two states. Double-click: go in.",
            _ => "Right-click: add. Drag from a dot: join.",
        };
        let hint = p.layout(hint.into(), FontId::proportional(11.5), quiet, view.width() - 20.0);
        p.galley(view.left_bottom() + vec2(10.0, -10.0 - hint.size().y), hint, quiet);
        let corner = Rect::from_min_size(view.right_top() + vec2(-34.0, 8.0), Vec2::splat(26.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
            if crate::anim_editor::surfaces::icon_button(ui, "focus-centered", "Show all").clicked() {
                c.fit = true;
            }
        });

        if let Some((place, of)) = open_menu.filter(|_| editing) {
            c.menu = Some(Menu { at: screen(place), place, of, search: String::new(), fresh: true });
        }
        if let Some(mut menu) = c.menu.take() {
            let mut keep = true;
            let area = egui::Area::new(ui.id().with("graph_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(menu.at)
                .constrain(true)
                .show(ui.ctx(), |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        ui.set_width(210.0);
                        keep = self.graph_menu(ui, level, &mut menu, &mut go);
                    });
                });
            let away = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
            if keep && !(away && !menu.fresh) && !ui.input(|i| i.key_pressed(Key::Escape)) {
                menu.fresh = false;
                c.menu = Some(menu);
            }
        }
        w.canvas = c;
        if let Some(level) = go {
            w.go(level);
        }
    }

    /// False once something is chosen.
    fn graph_menu(&mut self, ui: &mut egui::Ui, level: Level, menu: &mut Menu, go: &mut Option<Level>) -> bool {
        let at = [menu.place.x, menu.place.y];
        match &menu.of {
            MenuOf::Picked(r) => {
                let r = *r;
                let d = &self.game.doc;
                let is_state = matches!(level, Level::Machine(m) if graph::states(d, m).contains(&r));
                let is_node = graph::nodes(d, graph::graph_of(d, r).unwrap_or(r)).contains(&r);
                if (is_state || (is_node && graph::kind(d, r) == Kind::Machine)) && ui.button("Open").clicked() {
                    *go = Some(if is_state { Level::State(r) } else { Level::Machine(r) });
                    return false;
                }
                if is_state && ui.button("Start here").clicked() {
                    graph::start_with(&mut self.game.doc, r);
                    return false;
                }
                if is_node && ui.button("Duplicate").clicked() {
                    self.graph_edit(true);
                    return false;
                }
                if ui.button("Delete").clicked() {
                    self.graph_edit(false);
                    return false;
                }
                true
            }
            MenuOf::Add(from, after) => {
                let (from, after) = (*from, *after);
                let search = ui.add(egui::TextEdit::singleline(&mut menu.search).hint_text("Search").desired_width(f32::INFINITY));
                if menu.fresh {
                    search.request_focus();
                }
                let entered = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let wanted = menu.search.trim().to_lowercase();
                let matches = |name: &str| wanted.is_empty() || name.to_lowercase().contains(&wanted);
                enum Add {
                    Node(Kind),
                    State(String),
                    Clip(crate::character_settings::Choice),
                }
                let mut add: Option<Add> = None;
                let machine = matches!(level, Level::Machine(_));
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if machine {
                        if matches("state") && (ui.button("State").clicked() || (entered && add.is_none())) {
                            add = Some(Add::State("State".into()));
                        }
                    } else {
                        // (what takes a pose, for a pose let go of)
                        for (kind, name, about) in graph::KINDS.iter().filter(|k| from.is_none() || !matches!(k.0, Kind::Clip | Kind::Machine)) {
                            if matches(name) && (ui.button(*name).on_hover_text(*about).clicked() || (entered && add.is_none())) {
                                add = Some(Add::Node(*kind));
                            }
                        }
                    }
                    if from.is_some() {
                        return;
                    }
                    let (own, built_in) = choices(&self.game.doc);
                    for (heading, list) in [("Yours", own), ("Built in", built_in)] {
                        let list: Vec<_> = list.into_iter().filter(|c| matches(&c.name)).collect();
                        if list.is_empty() {
                            continue;
                        }
                        ui.label(RichText::new(heading).small().color(theme::text_dim()));
                        for c in list {
                            if ui.button(&c.name).clicked() || (entered && add.is_none()) {
                                add = Some(Add::Clip(c));
                            }
                        }
                    }
                });
                let Some(add) = add else { return true };
                let d = &mut self.game.doc;
                let before = d.undo_len();
                let made = match (level, add) {
                    (Level::Machine(m), add) => {
                        let (name, clip) = match add {
                            Add::Clip(c) => (c.name.clone(), Some(c)),
                            Add::State(name) => (name, None),
                            Add::Node(_) => return false,
                        };
                        let state = graph::add_state(d, m, &name, at);
                        if let (Some(c), Some(node)) = (clip, graph::source(d, state)) {
                            pick_animation(d, node, &c);
                        }
                        if let Some(from) = after {
                            graph::add_way(d, m, from, state);
                        }
                        Some(state)
                    }
                    (_, Add::Clip(c)) => {
                        let node = graph::add_node(d, level, Kind::Clip, at);
                        if let Some(node) = node {
                            pick_animation(d, node, &c);
                        }
                        node
                    }
                    (_, Add::Node(kind)) => {
                        let node = graph::add_node(d, level, kind, at);
                        if let (Some(node), Some(from)) = (node, from) {
                            let pin = kind.pins().first().map_or(Into::New(node), |p| Into::Pin(node, p.to_string()));
                            graph::connect(d, from, &pin);
                        }
                        node
                    }
                    _ => None,
                };
                d.squash_undo_since(before, "Add to Graph");
                if let Some(made) = made {
                    self.select(vec![made]);
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_without_a_place_get_one_of_their_own() {
        let mut d = Document::new_place();
        d.ensure_services();
        let g = graph::new_player(&mut d).unwrap();
        let machine = graph::shown(&d, Level::Graph(g)).into_iter().find(|n| graph::kind(&d, *n) == Kind::Machine).unwrap();
        let ground = graph::first_state(&d, machine).unwrap();
        for n in graph::shown(&d, Level::State(ground)) {
            graph::set(&mut d, "", n, &[("Pos", None)], None);
        }
        for level in [Level::Graph(g), Level::Machine(machine), Level::State(ground)] {
            let all = boxes(&d, level);
            assert!(all.len() >= 2);
            for (n, a) in all.iter().enumerate() {
                assert!(a.rect.is_finite(), "{}", a.title);
                for b in &all[n + 1..] {
                    assert!(!a.rect.intersects(b.rect), "{} on {} in {level:?}", a.title, b.title);
                }
            }
        }
        let ways = arrows(&d, machine, &boxes(&d, Level::Machine(machine)));
        assert_eq!(ways.len(), 14);
        for (n, a) in ways.iter().enumerate() {
            for b in &ways[n + 1..] {
                assert!(a.middle.distance(b.middle) > 10.0, "each can be clicked");
            }
        }
    }
}
