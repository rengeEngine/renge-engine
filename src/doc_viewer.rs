//! The Docs panel (`Tab::Docs`, Help > Docs): every class, its members and
//! every enum, from the API dump, and the guides in docs/, without a browser.
//! Types in it are links. Ctrl-click on an engine name in a script and Help on
//! a row of the Scene open the page here. The short explanations are in
//! doc_viewer/notes.txt.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

use egui::{Color32, FontId, RichText, Sense, Ui, Vec2};
use renge_core::api::{self, Api, Kind, Member};
use renge_core::file_types;
use renge_engine::{theme, ti};

/// The guides for people making games: title, file in docs/, text.
const GUIDES: &[(&str, &str, &str)] = &[
    ("Services and their names", "SERVICES.md", include_str!("../docs/SERVICES.md")),
    ("Classes in scripts", "CLASSES.md", include_str!("../docs/CLASSES.md")),
    ("Moving players", "MOVEMENT.md", include_str!("../docs/MOVEMENT.md")),
    ("Sound", "AUDIO.md", include_str!("../docs/AUDIO.md")),
    ("Animation", "ANIMATION.md", include_str!("../docs/ANIMATION.md")),
    ("Your own assets", "CUSTOM-ASSETS.md", include_str!("../docs/CUSTOM-ASSETS.md")),
    ("Materials", "MATERIALS.md", include_str!("../docs/MATERIALS.md")),
    ("Shaders", "SHADERS.md", include_str!("../docs/SHADERS.md")),
    ("Chat", "CHAT.md", include_str!("../docs/CHAT.md")),
    ("Multiplayer over Steam", "STEAM.md", include_str!("../docs/STEAM.md")),
    ("Exporting a game", "EXPORT.md", include_str!("../docs/EXPORT.md")),
    ("The editor", "EDITOR-UI.md", include_str!("../docs/EDITOR-UI.md")),
    ("Searching the Scene", "EXPLORER-SEARCH.md", include_str!("../docs/EXPLORER-SEARCH.md")),
    ("Scripts in Neovim", "NEOVIM.md", include_str!("../docs/NEOVIM.md")),
    ("What is missing", "ENGINE-GAPS.md", include_str!("../docs/ENGINE-GAPS.md")),
];

/// On the first page.
const COMMON: &[&str] = &[
    "Instance", "Part", "Model", "Humanoid", "Player", "Players", "Workspace", "RemoteEvent", "TweenService", "RunService",
    "UserInputService", "Sound", "ScreenGui", "TextLabel", "TextButton", "Tool", "ProximityPrompt", "Lighting",
];

/// Most results a search lists.
const MAX_RESULTS: usize = 300;
/// Below this width the list and the page take turns.
const NARROW: f32 = 480.0;

static NOTES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    include_str!("doc_viewer/notes.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(": "))
        .collect()
});

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Home,
    /// A class, and the member to show.
    Class(String, Option<String>),
    Enum(String),
    /// Index into `GUIDES`.
    Guide(usize),
}

impl Page {
    /// The page for what someone typed or clicked: `Part`, `World`,
    /// `Part.Touched`, `Enum.Material`, `MOVEMENT.md`.
    pub fn find(name: &str) -> Option<Page> {
        let name = name.trim();
        if let Some(i) = GUIDES.iter().position(|g| g.1 == name) {
            return Some(Page::Guide(i));
        }
        let api = api::get()?;
        if let Some(e) = name.strip_prefix("Enum.") {
            let e = e.split('.').next().unwrap_or(e);
            return api.enums.contains_key(e).then(|| Page::Enum(e.to_string()));
        }
        let class_of = |n: &str| {
            let n = file_types::service_class(n).unwrap_or(n);
            api.classes.contains_key(n).then(|| n.to_string())
        };
        if let Some((class, member)) = name.split_once(['.', ':']) {
            let class = class_of(class)?;
            let (_, member, _) = api.lookup_entry(&class, member)?;
            return Some(Page::Class(class, Some(member.to_string())));
        }
        match name {
            "game" => return Some(Page::Class("DataModel".into(), None)),
            "world" | "workspace" => return Some(Page::Class("Workspace".into(), None)),
            _ => {}
        }
        class_of(name).map(|c| Page::Class(c, None))
    }

    /// The page for the word at byte `at` of a script. `hover` is what the
    /// editor says about it (`BasePart.Size: Vector3`), for members.
    pub fn in_script(src: &str, at: usize, hover: Option<&str>) -> Option<Page> {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let start = src.get(..at)?.rfind(|c| !word(c)).map_or(0, |i| i + src[i..].chars().next().map_or(1, char::len_utf8));
        let end = src[at..].find(|c| !word(c)).map_or(src.len(), |i| at + i);
        let name = &src[start..end];
        if name.is_empty() {
            return None;
        }
        if src[..start].ends_with(['.', ':']) {
            let title = hover?;
            let full = &title[..title.find(|c| !word(c) && !matches!(c, '.' | ':')).unwrap_or(title.len())];
            let full = full.trim_end_matches(':');
            return full.contains(name).then(|| Page::find(full)).flatten();
        }
        Page::find(name)
    }
}

#[derive(Default)]
pub struct DocViewer {
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    query: String,
    /// What `results` are for.
    searched: Option<String>,
    results: Vec<Hit>,
    guide: Option<(usize, Rc<Vec<Block>>)>,
    show_old: bool,
    /// Put the page's member in view.
    scroll: bool,
    /// A new page starts at its top.
    to_top: bool,
    /// In a narrow panel: the list is up instead of the page.
    list_open: bool,
    subclasses: Option<BTreeMap<String, Vec<String>>>,
}

impl DocViewer {
    pub fn open(&mut self, page: Page) {
        self.list_open = false;
        self.scroll = matches!(page, Page::Class(_, Some(_)));
        self.to_top = !self.scroll;
        if page != self.page {
            self.back.push(std::mem::replace(&mut self.page, page));
            self.forward.clear();
        }
    }

    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.page, p));
            self.scroll = matches!(self.page, Page::Class(_, Some(_)));
            self.to_top = !self.scroll;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let mut go: Option<Page> = None;
        let narrow = ui.available_width() < NARROW;
        if ui.rect_contains_pointer(ui.max_rect()) {
            let (b, f) = ui.input(|i| {
                (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2))
            });
            if b || f {
                self.step(b);
            }
        }
        egui::Frame::new().fill(theme::panel_dark()).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if tool(ui, "arrow-left", !self.back.is_empty(), "Back") {
                    self.step(true);
                }
                if tool(ui, "arrow-right", !self.forward.is_empty(), "Forward") {
                    self.step(false);
                }
                if tool(ui, "home", self.page != Page::Home, "First page") {
                    go = Some(Page::Home);
                }
                if narrow && tool(ui, "list", true, "Show the list or the page") {
                    self.list_open = !self.list_open;
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search classes, members, enums and guides")
                        .desired_width(ui.available_width().min(360.0)),
                );
                if r.changed() {
                    self.list_open = true;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.search();
                    go = self.results.first().map(|h| h.page.clone());
                }
            });
        });
        self.search();
        if narrow {
            if self.list_open {
                self.list(ui, &mut go);
            } else {
                self.page_ui(ui, &mut go);
            }
        } else {
            egui::Panel::left("doc_viewer_list")
                .resizable(true)
                .default_size(210.0)
                .size_range(130.0..=360.0)
                .show(ui, |ui| self.list(ui, &mut go));
            self.page_ui(ui, &mut go);
        }
        if let Some(p) = go {
            self.open(p);
        }
    }

    fn search(&mut self) {
        let q = self.query.trim().to_lowercase();
        if self.searched.as_deref() != Some(q.as_str()) {
            self.results = search(&q);
            self.searched = Some(q);
        }
    }

    fn list(&mut self, ui: &mut Ui, go: &mut Option<Page>) {
        let row_h = 20.0;
        egui::ScrollArea::vertical().id_salt("doc_list").auto_shrink(false).show_rows(ui, row_h, self.results.len().max(1), |ui, rows| {
            if self.results.is_empty() {
                ui.label(RichText::new("Nothing found").color(theme::text_dim()));
                return;
            }
            for h in &self.results[rows] {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                let here = h.page == self.page;
                if here || resp.hovered() {
                    ui.painter().rect_filled(r, 3.0, if here { theme::select_bg() } else { theme::hover_bg() });
                }
                let icon = egui::Rect::from_center_size(egui::pos2(r.left() + 11.0, r.center().y), Vec2::splat(14.0));
                match h.icon {
                    Icon::Class(ref c) => crate::icons::paint_class_icon(ui.painter(), icon, c),
                    Icon::Named(n) => ti::paint(ui.painter(), icon, n, theme::text_dim()),
                }
                ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(
                    egui::pos2(r.left() + 24.0, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    &h.label,
                    FontId::proportional(12.5),
                    theme::text(),
                );
                if resp.on_hover_text(&h.label).clicked() {
                    *go = Some(h.page.clone());
                }
            }
        });
    }

    fn page_ui(&mut self, ui: &mut Ui, go: &mut Option<Page>) {
        let mut area = egui::ScrollArea::vertical().id_salt("doc_page").auto_shrink(false);
        if std::mem::take(&mut self.to_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(820.0));
                match self.page.clone() {
                    Page::Home => home(ui, go),
                    Page::Class(c, member) => self.class(ui, &c, member.as_deref(), go),
                    Page::Enum(e) => enum_page(ui, &e),
                    Page::Guide(i) => {
                        if self.guide.as_ref().is_none_or(|g| g.0 != i) {
                            self.guide = Some((i, Rc::new(parse_markdown(GUIDES[i].2))));
                        }
                        let blocks = self.guide.as_ref().map(|g| g.1.clone()).unwrap_or_default();
                        show_markdown(ui, &blocks, go);
                    }
                }
            });
        });
    }

    fn class(&mut self, ui: &mut Ui, name: &str, member: Option<&str>, go: &mut Option<Page>) {
        let Some(api) = api::get() else {
            ui.label("The list of classes couldn't be read.");
            return;
        };
        let Some(class) = api.classes.get(name) else { return };
        let scroll = std::mem::take(&mut self.scroll);
        let called = file_types::service_name(name);
        ui.horizontal(|ui| {
            crate::icons::class_icon(ui, name, 22.0);
            ui.label(RichText::new(called).size(22.0).strong());
        });
        if called != name {
            ui.label(RichText::new(format!("Also found as {name}, the name of its class.")).color(theme::text_dim()));
        }
        // Inherits, inherited by
        let chain = ancestors(api, name);
        if !chain.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Inherits").color(theme::text_dim()));
                for (i, c) in chain.iter().enumerate() {
                    if i > 0 {
                        ui.label(RichText::new("›").color(theme::text_dim()));
                    }
                    class_link(ui, c, go);
                }
            });
        }
        let subs = self.subclasses.get_or_insert_with(|| {
            let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (n, c) in &api.classes {
                if let Some(s) = &c.superclass {
                    m.entry(s.clone()).or_default().push(n.clone());
                }
            }
            m.values_mut().for_each(|v| v.sort());
            m
        });
        if let Some(subs) = subs.get(name) {
            let shown = |ui: &mut Ui, go: &mut Option<Page>| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Inherited by").color(theme::text_dim()));
                    for c in subs {
                        class_link(ui, c, go);
                    }
                });
            };
            if subs.len() > 24 {
                egui::CollapsingHeader::new(format!("Inherited by {} classes", subs.len())).id_salt(("subs", name)).show(ui, |ui| shown(ui, go));
            } else {
                shown(ui, go);
            }
        }
        ui.add_space(6.0);
        if let Some(n) = NOTES.get(name) {
            ui.label(*n);
            ui.add_space(4.0);
        }
        let how = if class.service && name != "Workspace" {
            Some(format!("local service = game:GetService(\"{called}\")"))
        } else if class.creatable {
            Some(format!("local thing = Instance.new(\"{name}\")"))
        } else {
            None
        };
        if let Some(how) = how {
            code_block(ui, &how);
        }
        ui.checkbox(&mut self.show_old, "Show deprecated members");
        let old = self.show_old;
        // A class with little of its own (Part) shows what it mostly is
        let mut open_next = listed(api, name, old, None).len() < 5;
        for (i, owner) in std::iter::once(name).chain(chain.iter().map(String::as_str)).enumerate() {
            let here = member.is_some_and(|m| api.lookup_entry(name, m).is_some_and(|(c, ..)| c == owner));
            let members = listed(api, owner, old, member.filter(|_| here));
            if members.is_empty() {
                continue;
            }
            let mut body = |ui: &mut Ui| {
                for kind in [Kind::Property, Kind::Function, Kind::Event, Kind::Callback] {
                    let of_kind: Vec<_> = members.iter().filter(|(_, m)| m.kind == kind).collect();
                    if of_kind.is_empty() {
                        continue;
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(match kind {
                        Kind::Property => "Properties",
                        Kind::Function => "Methods",
                        Kind::Event => "Events",
                        Kind::Callback => "Callbacks",
                    }).size(16.0).strong());
                    ui.separator();
                    for (n, m) in of_kind {
                        let target = here && member == Some(*n);
                        let r = member_row(ui, owner, n, m, target, go);
                        if target && scroll {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                }
            };
            if i == 0 {
                body(ui);
            } else {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new(format!("From {owner} ({})", members.len())).size(14.0))
                    .id_salt((name, owner))
                    .default_open(std::mem::take(&mut open_next))
                    .open((here && scroll).then_some(true))
                    .show(ui, |ui| body(ui));
            }
        }
    }
}

impl crate::app::Editor {
    /// Shows `page` in the Docs panel, opening it.
    pub fn open_docs(&mut self, page: Page) {
        self.docs.open(page);
        self.ui.panel_requests.push((crate::app::Tab::Docs, Some(true)));
    }
}

// ------------------------------------------------------------------ search

enum Icon {
    Class(String),
    Named(&'static str),
}

struct Hit {
    label: String,
    page: Page,
    icon: Icon,
}

/// What the list shows for `q` (lower case): guides and classes without one,
/// else the best matches first.
fn search(q: &str) -> Vec<Hit> {
    let mut found: Vec<(u32, Hit)> = Vec::new();
    // Whole name, start, a word's start, inside
    let rank = |name: &str| -> Option<u32> {
        let low = name.to_lowercase();
        if q.is_empty() {
            return Some(1);
        }
        let at = low.find(q)?;
        Some(if low == q {
            0
        } else if at == 0 {
            1
        } else if name.as_bytes()[at..].first().is_some_and(u8::is_ascii_uppercase) || name.as_bytes()[at - 1] == b' ' {
            2
        } else {
            3
        })
    };
    for (i, g) in GUIDES.iter().enumerate() {
        if let Some(r) = rank(g.0) {
            found.push((r * 10, Hit { label: g.0.into(), page: Page::Guide(i), icon: Icon::Named("book") }));
        }
    }
    let Some(api) = api::get() else { return found.into_iter().map(|f| f.1).collect() };
    let mut classes: Vec<&String> = api.classes.keys().collect();
    classes.sort_by_key(|c| file_types::service_name(c).to_lowercase());
    for c in &classes {
        let called = file_types::service_name(c);
        if let Some(r) = rank(called).into_iter().chain(rank(c)).min() {
            let label = if called == c.as_str() { called.to_string() } else { format!("{called} ({c})") };
            found.push((r * 10 + 1, Hit { label, page: Page::Class(c.to_string(), None), icon: Icon::Class(c.to_string()) }));
        }
    }
    if q.is_empty() {
        return found.into_iter().map(|f| f.1).collect();
    }
    let mut enums: Vec<&String> = api.enums.keys().collect();
    enums.sort();
    for e in enums {
        if let Some(r) = rank(e).or_else(|| format!("enum.{}", e.to_lowercase()).starts_with(q).then_some(2)) {
            found.push((r * 10 + 3, Hit { label: format!("Enum.{e}"), page: Page::Enum(e.clone()), icon: Icon::Named("list-numbers") }));
        }
    }
    if q.len() >= 2 {
        // `part.tou` looks in classes that match, a plain word in all
        let (in_class, word) = q.split_once(['.', ':']).map_or((None, q), |(c, m)| (Some(c), m));
        for c in &classes {
            let called = file_types::service_name(c);
            if in_class.is_some_and(|w| called.to_lowercase() != w && c.to_lowercase() != w) {
                continue;
            }
            let owners = if in_class.is_some() { std::iter::once(c.to_string()).chain(ancestors(api, c)).collect() } else { vec![c.to_string()] };
            for owner in owners {
                for (n, m) in listed(api, &owner, false, None) {
                    let low = n.to_lowercase();
                    let Some(at) = low.find(word) else { continue };
                    let r = if low == word { 0 } else if at == 0 { 1 } else { 3 };
                    // (members people look up most come first)
                    let known = u32::from(!NOTES.contains_key(format!("{owner}.{n}").as_str()));
                    found.push((r * 10 + 4 + known, Hit {
                        label: format!("{called}.{n}"),
                        page: Page::Class(c.to_string(), Some(n.to_string())),
                        icon: Icon::Named(kind_icon(m.kind)),
                    }));
                }
            }
        }
    }
    found.sort_by_key(|f| f.0);
    found.truncate(MAX_RESULTS);
    found.into_iter().map(|f| f.1).collect()
}

fn kind_icon(k: Kind) -> &'static str {
    match k {
        Kind::Property => "adjustments",
        Kind::Function | Kind::Callback => "code",
        Kind::Event => "bolt",
    }
}

/// The classes `name` inherits from, nearest first.
fn ancestors(api: &Api, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = api.classes.get(name).and_then(|c| c.superclass.clone());
    while let Some(c) = cur {
        let Some(class) = api.classes.get(&c) else { break };
        cur = class.superclass.clone();
        out.push(c);
    }
    out
}

/// The members `class` itself declares that a game's scripts can use, by
/// name; `also` is in whatever it is.
fn listed<'a>(api: &'a Api, class: &str, old: bool, also: Option<&str>) -> Vec<(&'a str, &'a Member)> {
    let Some(c) = api.classes.get(class) else { return Vec::new() };
    let mut v: Vec<_> = c
        .members
        .iter()
        .filter(|(n, m)| also == Some(n.as_str()) || (m.security == "None" && (old || !m.deprecated)))
        .map(|(n, m)| (n.as_str(), m))
        .collect();
    v.sort_by_key(|(n, _)| n.to_lowercase());
    v
}

// ------------------------------------------------------------------ pages

fn home(ui: &mut Ui, go: &mut Option<Page>) {
    ui.label(RichText::new("Docs").size(22.0).strong());
    ui.label("Every class, method, property, event and enum, and how the engine's own features work.");
    ui.label(
        RichText::new("In a script, Ctrl-click (⌘ on a Mac) an engine name to read about it here. In the Scene, right-click something and pick Help.")
            .color(theme::text_dim()),
    );
    heading(ui, "Guides");
    for (i, g) in GUIDES.iter().enumerate() {
        if link(ui, g.0).clicked() {
            *go = Some(Page::Guide(i));
        }
    }
    heading(ui, "Used the most");
    egui::Grid::new("doc_common").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
        for c in COMMON {
            ui.horizontal(|ui| {
                crate::icons::class_icon(ui, c, 16.0);
                class_link(ui, c, go);
            });
            ui.add(egui::Label::new(NOTES.get(c).copied().unwrap_or_default()).wrap());
            ui.end_row();
        }
    });
}

fn enum_page(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(format!("Enum.{name}")).size(22.0).strong());
    let Some(items) = api::get().and_then(|a| a.enums.get(name)) else { return };
    ui.add_space(6.0);
    egui::Grid::new(("doc_enum", name)).num_columns(2).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
        for (item, value) in items {
            let full = format!("Enum.{name}.{item}");
            if ui.add(egui::Label::new(RichText::new(&full).monospace()).sense(Sense::click())).on_hover_text("Click to copy").clicked() {
                ui.ctx().copy_text(full);
            }
            ui.label(RichText::new(value.to_string()).monospace().color(theme::text_dim()));
            ui.end_row();
        }
    });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).size(16.0).strong());
    ui.separator();
}

/// A link in the accent color (the editor's own text color would win).
fn link(ui: &mut Ui, text: impl Into<RichText>) -> egui::Response {
    ui.link(text.into().color(theme::accent()))
}

fn class_link(ui: &mut Ui, class: &str, go: &mut Option<Page>) {
    if link(ui, file_types::service_name(class)).clicked() {
        *go = Some(Page::Class(class.to_string(), None));
    }
}

fn member_row(ui: &mut Ui, owner: &str, name: &str, m: &Member, target: bool, go: &mut Option<Page>) -> egui::Response {
    let fill = if target { theme::select_bg() } else { Color32::TRANSPARENT };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(4, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let mono = |t: &str| RichText::new(t.to_string()).monospace();
                ui.label(mono(name).strong());
                if m.kind != Kind::Property {
                    ui.label(mono("("));
                    for (i, p) in m.params.iter().enumerate() {
                        if i > 0 {
                            ui.label(mono(", "));
                        }
                        ui.label(mono(&format!("{}{}: ", p.name, if p.optional { "?" } else { "" })));
                        type_link(ui, &p.category, &p.type_name, go);
                    }
                    ui.label(mono(")"));
                }
                let ty = if m.kind == Kind::Property { m.value_type.as_ref() } else { m.return_type.as_ref() };
                if let Some((cat, ty)) = ty.filter(|t| t.1 != "void" && t.1 != "null") {
                    ui.label(mono(": "));
                    type_link(ui, cat, ty, go);
                }
                for (on, text) in [(m.read_only, "read only"), (m.deprecated, "deprecated")] {
                    if on {
                        ui.label(RichText::new(format!("   {text}")).small().color(theme::text_dim()));
                    }
                }
            });
            if let Some(n) = NOTES.get(format!("{owner}.{name}").as_str()) {
                ui.label(*n);
            }
        })
        .response
}

/// A type's name as scripts write it; a link when it has a page.
fn type_link(ui: &mut Ui, category: &str, name: &str, go: &mut Option<Page>) {
    // (some of the dump's names carry the ? of an optional one)
    let (name, maybe) = name.strip_suffix('?').map_or((name, ""), |n| (n, "?"));
    let page = match category {
        "Class" => Page::find(name),
        "Enum" => Page::find(&format!("Enum.{name}")),
        _ => None,
    };
    let shown = match (category, name) {
        ("Enum", n) => format!("Enum.{n}"),
        (_, "int" | "int64" | "float" | "double") => "number".into(),
        (_, "bool") => "boolean".into(),
        (_, "Instances" | "Objects") => "{Instance}".into(),
        (_, "Array" | "Dictionary" | "Map") => "table".into(),
        (_, "Variant") => "any".into(),
        (_, "Tuple") => "...any".into(),
        (_, n) => n.into(),
    };
    let text = RichText::new(shown + maybe).monospace();
    match page {
        Some(p) => {
            if link(ui, text).clicked() {
                *go = Some(p);
            }
        }
        None => {
            ui.label(text.color(theme::info()));
        }
    }
}

fn code_block(ui: &mut Ui, code: &str) {
    egui::Frame::new().fill(theme::panel_dark()).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let job = crate::script_editor::highlight(code, None, FontId::monospace(12.5));
        egui::ScrollArea::horizontal().id_salt(code).show(ui, |ui| {
            ui.add(egui::Label::new(job).extend().selectable(true));
        });
    });
    ui.add_space(4.0);
}

fn tool(ui: &mut Ui, icon: &'static str, on: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if on && resp.hovered() {
        ui.painter().rect_filled(r, 3.0, theme::hover_bg());
    }
    ti::paint(ui.painter(), r.shrink(3.0), icon, if on { theme::text() } else { theme::text_dim().gamma_multiply(0.5) });
    resp.on_hover_text(tip).clicked() && on
}

// ------------------------------------------------------------------ guides

#[derive(Debug, Clone, PartialEq)]
enum Span {
    Text(String),
    Bold(String),
    Code(String),
    Link(String, String),
}

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Heading(usize, String),
    Text(Vec<Span>),
    /// How deep, what is in front of it, and the text.
    Item(usize, String, Vec<Span>),
    Code(String),
    /// The first row is the header.
    Table(Vec<Vec<Vec<Span>>>),
}

/// The Markdown the files in docs/ use, no more.
fn parse_markdown(src: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    // A paragraph or item being collected over several lines
    let mut open: Option<(Option<(usize, String)>, String)> = None;
    fn flush(open: &mut Option<(Option<(usize, String)>, String)>, out: &mut Vec<Block>) {
        if let Some((item, text)) = open.take() {
            let spans = parse_spans(&text);
            out.push(match item {
                Some((depth, mark)) => Block::Item(depth, mark, spans),
                None => Block::Text(spans),
            });
        }
    }
    let mut lines = src.lines().peekable();
    while let Some(line) = lines.next() {
        let text = line.trim();
        let depth = (line.len() - line.trim_start().len()) / 2;
        if text.starts_with("```") {
            flush(&mut open, &mut out);
            let pad = line.len() - line.trim_start().len();
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim().starts_with("```") {
                    break;
                }
                code.push(l.get(pad.min(l.len() - l.trim_start().len())..).unwrap_or(l));
            }
            out.push(Block::Code(code.join("\n")));
        } else if text.is_empty() {
            flush(&mut open, &mut out);
        } else if let Some(h) = text.strip_prefix('#') {
            flush(&mut open, &mut out);
            let more = h.len() - h.trim_start_matches('#').len();
            out.push(Block::Heading(1 + more, h.trim_start_matches('#').trim().replace('`', "")));
        } else if text.starts_with('|') {
            flush(&mut open, &mut out);
            let mut rows = vec![cells(text)];
            while let Some(l) = lines.next_if(|l| l.trim().starts_with('|')) {
                if !l.trim().chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                    rows.push(cells(l.trim()));
                }
            }
            out.push(Block::Table(rows));
        } else if let Some((mark, rest)) = item_start(text) {
            flush(&mut open, &mut out);
            open = Some((Some((depth, mark)), rest.to_string()));
        } else {
            match &mut open {
                Some((_, t)) => {
                    t.push(' ');
                    t.push_str(text);
                }
                None => open = Some((None, text.to_string())),
            }
        }
    }
    flush(&mut open, &mut out);
    out
}

fn item_start(text: &str) -> Option<(String, &str)> {
    if let Some(r) = text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
        return Some(("•".into(), r));
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = text.get(digits..)?.strip_prefix(". ")?;
    (digits > 0).then(|| (format!("{}.", &text[..digits]), rest))
}

/// A table row's cells; `\|` and a `|` in code don't end one.
fn cells(row: &str) -> Vec<Vec<Span>> {
    let mut out = vec![String::new()];
    let mut code = false;
    let mut chars = row.trim().trim_start_matches('|').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => out.last_mut().unwrap().push(chars.next().unwrap()),
            '|' if !code => out.push(String::new()),
            _ => {
                code ^= c == '`';
                out.last_mut().unwrap().push(c);
            }
        }
    }
    if out.last().is_some_and(|c| c.trim().is_empty()) {
        out.pop();
    }
    out.iter().map(|c| parse_spans(c.trim())).collect()
}

fn parse_spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let found = match c {
            '`' => rest[1..].find('`').map(|e| (Span::Code(rest[1..1 + e].to_string()), e + 2)),
            '*' if rest.starts_with("**") => rest[2..].find("**").map(|e| (Span::Bold(rest[2..2 + e].replace('`', "")), e + 4)),
            '[' => rest.find("](").and_then(|m| {
                let end = m + rest[m..].find(')')?;
                Some((Span::Link(rest[1..m].replace('`', ""), rest[m + 2..end].to_string()), end + 1))
            }),
            _ => None,
        };
        match found {
            Some((span, n)) => {
                if !plain.is_empty() {
                    out.push(Span::Text(std::mem::take(&mut plain)));
                }
                out.push(span);
                rest = &rest[n..];
            }
            None => {
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !plain.is_empty() {
        out.push(Span::Text(plain));
    }
    out
}

fn show_spans(ui: &mut Ui, spans: &[Span], go: &mut Option<Page>) {
    ui.spacing_mut().item_spacing.x = 0.0;
    for s in spans {
        match s {
            Span::Text(t) => {
                ui.label(t);
            }
            Span::Bold(t) => {
                ui.label(RichText::new(t).strong());
            }
            Span::Code(t) => {
                let text = RichText::new(t).monospace().background_color(theme::panel_dark());
                match Page::find(t) {
                    Some(p) => {
                        if link(ui, text).clicked() {
                            *go = Some(p);
                        }
                    }
                    None => {
                        ui.label(text);
                    }
                }
            }
            Span::Link(t, to) => {
                let file = to.split('#').next().unwrap_or(to);
                if let Some(p) = GUIDES.iter().position(|g| g.1 == file).map(Page::Guide) {
                    if link(ui, t.as_str()).clicked() {
                        *go = Some(p);
                    }
                } else if to.starts_with("https://") {
                    ui.hyperlink_to(RichText::new(t).color(theme::accent()), to);
                } else {
                    // (a file of the source that isn't in here)
                    ui.label(t);
                }
            }
        }
    }
}

fn show_markdown(ui: &mut Ui, blocks: &[Block], go: &mut Option<Page>) {
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Heading(1, t) => {
                ui.label(RichText::new(t).size(22.0).strong());
            }
            Block::Heading(2, t) => heading(ui, t),
            Block::Heading(_, t) => {
                ui.add_space(8.0);
                ui.label(RichText::new(t).size(14.0).strong());
            }
            Block::Text(s) => {
                ui.horizontal_wrapped(|ui| show_spans(ui, s, go));
                ui.add_space(4.0);
            }
            Block::Item(depth, mark, s) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(8.0 + 16.0 * *depth as f32);
                    ui.label(mark);
                    ui.vertical(|ui| ui.horizontal_wrapped(|ui| show_spans(ui, s, go)));
                });
            }
            Block::Code(c) => code_block(ui, c),
            Block::Table(rows) => {
                let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                // The last column takes what is left, the others share
                let all = ui.available_width() - 12.0 * cols as f32;
                let first = if cols == 1 { all } else { (all * 0.5 / (cols - 1) as f32).min(230.0) };
                egui::Grid::new(("doc_table", i)).num_columns(cols).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                    for (y, row) in rows.iter().enumerate() {
                        if y == 0 && row.iter().all(Vec::is_empty) {
                            continue;
                        }
                        for (x, cell) in row.iter().enumerate() {
                            let w = if x + 1 == cols { all - first * (cols - 1) as f32 } else { first };
                            ui.vertical(|ui| {
                                ui.set_width(w.max(60.0));
                                if y == 0 {
                                    ui.style_mut().visuals.override_text_color = Some(theme::text_dim());
                                }
                                ui.horizontal_wrapped(|ui| show_spans(ui, cell, go));
                            });
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_find_their_page() {
        let class = |c: &str, m: Option<&str>| Some(Page::Class(c.into(), m.map(Into::into)));
        assert_eq!(Page::find("Part"), class("Part", None));
        assert_eq!(Page::find("World"), class("Workspace", None));
        assert_eq!(Page::find("Part.Touched"), class("Part", Some("Touched")));
        assert_eq!(Page::find("Enum.Material.Wood"), Some(Page::Enum("Material".into())));
        assert_eq!(Page::find("CLASSES.md"), GUIDES.iter().position(|g| g.1 == "CLASSES.md").map(Page::Guide));
        assert_eq!(Page::find("Part.Nope"), None);
        assert_eq!(Page::find("banana"), None);
    }

    #[test]
    fn a_word_in_a_script_finds_its_page() {
        let src = "local p = Instance.new(\"Part\")\np.Size = x\np:Destroy() é.Part";
        let at = |w: &str| src.find(w).unwrap() + 1;
        assert_eq!(Page::in_script(src, at("Part"), None), Page::find("Part"));
        assert_eq!(Page::in_script(src, at("Size"), Some("BasePart.Size: Vector3")), Page::find("BasePart.Size"));
        assert_eq!(Page::in_script(src, at("Destroy"), Some("Instance:Destroy() -> ()")), Page::find("Instance.Destroy"));
        // With what the editor's own analysis says about the word
        let src2 = "local p = Instance.new(\"Part\")\nprint(p.Size)\np:Destroy()\nprint(Enum.Material.Wood)\n";
        let known = crate::script_editor::analysis::analyze_script(src2, "S", None, None);
        for (w, page) in [("Size", "BasePart.Size"), ("Destroy", "Instance.Destroy"), ("Material", "Enum.Material"), ("Wood", "Enum.Material")] {
            let at = src2.find(w).unwrap() + 1;
            let title = known.hover_at(at).map(|h| h.title.as_str());
            assert_eq!(Page::in_script(src2, at, title), Page::find(page), "{w}: {title:?}");
        }
        assert_eq!(Page::in_script(src, at("Size"), None), None);
        assert_eq!(Page::in_script(src, at("local"), None), None);
    }

    #[test]
    fn search_puts_the_exact_name_first() {
        let first = |q: &str| search(q)[0].label.clone();
        assert_eq!(first("part"), "Part");
        assert_eq!(first("touched"), "BasePart.Touched");
        assert_eq!(first("part.touched"), "Part.Touched");
        assert_eq!(first("workspace"), "World (Workspace)");
        assert_eq!(first("enum.material"), "Enum.Material");
        assert!(search("zzzz").is_empty());
        assert!(search("").len() > 900);
    }

    /// Each note is about something there is, declared where it says.
    #[test]
    fn notes_name_real_members() {
        let api = api::get().unwrap();
        for key in NOTES.keys() {
            match key.split_once('.') {
                Some((c, m)) => assert!(api.classes.get(c).is_some_and(|x| x.members.contains_key(m)), "{key}"),
                None => assert!(api.classes.contains_key(*key), "{key}"),
            }
        }
        for c in COMMON {
            assert!(NOTES.contains_key(c), "{c}");
        }
    }

    #[test]
    fn markdown_of_the_guides_is_read() {
        let b = parse_markdown("# A `b`\n\nOne\ntwo **x** `y`.\n\n- a\n  more\n1. b\n\n```lua\nlocal x\n\n  y\n```\n| H | I |\n|---|---|\n| `a|b` | [t](SERVICES.md) |\n");
        let t = |s: &str| Span::Text(s.into());
        assert_eq!(b[0], Block::Heading(1, "A b".into()));
        assert_eq!(b[1], Block::Text(vec![t("One two "), Span::Bold("x".into()), t(" "), Span::Code("y".into()), t(".")]));
        assert_eq!(b[2], Block::Item(0, "•".into(), vec![t("a more")]));
        assert_eq!(b[3], Block::Item(0, "1.".into(), vec![t("b")]));
        assert_eq!(b[4], Block::Code("local x\n\n  y".into()));
        assert_eq!(b[5], Block::Table(vec![
            vec![vec![t("H")], vec![t("I")]],
            vec![vec![Span::Code("a|b".into())], vec![Span::Link("t".into(), "SERVICES.md".into())]],
        ]));
        for g in GUIDES {
            assert!(parse_markdown(g.2).len() > 3, "{}", g.1);
        }
    }

    #[test]
    fn back_and_forward_keep_the_way() {
        let mut d = DocViewer::default();
        let [a, b] = ["Part", "Model"].map(|n| Page::find(n).unwrap());
        d.open(a.clone());
        d.open(b.clone());
        d.step(true);
        assert_eq!(d.page, a);
        d.step(false);
        assert_eq!(d.page, b);
        d.step(true);
        d.step(true);
        assert_eq!(d.page, Page::Home);
        d.open(b);
        assert!(d.forward.is_empty());
    }

    /// Typing in the search field and Enter, in the panel itself, wide and
    /// narrow; every guide and a few pages draw.
    #[test]
    fn the_panel_searches_and_draws() {
        for width in [900.0, 300.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(ti::bundled_fonts());
            let mut d = DocViewer::default();
            let run = |d: &mut DocViewer, events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 600.0))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| d.ui(ui));
                out.textures_delta.clear();
            };
            let pos = egui::pos2(200.0, 15.0);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            run(&mut d, vec![]);
            run(&mut d, vec![egui::Event::PointerMoved(pos), button(true)]);
            run(&mut d, vec![button(false)]);
            run(&mut d, vec![egui::Event::Text("part.touched".into())]);
            assert_eq!(d.results[0].label, "Part.Touched");
            assert!(d.list_open);
            let enter = |pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            };
            run(&mut d, vec![enter(true)]);
            assert_eq!(Some(d.page.clone()), Page::find("Part.Touched"));
            assert!(!d.list_open);
            let pages = (0..GUIDES.len()).map(Page::Guide).chain(["Enum.Material", "Instance", "Workspace"].iter().filter_map(|n| Page::find(n)));
            for p in pages {
                d.open(p);
                run(&mut d, vec![]);
            }
        }
    }
}
