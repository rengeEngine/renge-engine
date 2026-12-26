//! The Assets panel: the game's own files as they lie in its asset folder
//! (renge-core's asset_folder.rs), and the animations built in. Files are
//! brought in as they appear there, looked at here, dragged into the scene,
//! and what the game uses follows every change made to them elsewhere.

pub(crate) mod look;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Sense, TextureHandle, Vec2};
use rbx_dom_weak::types::Ref;
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use renge_core::asset_folder::{self, Ask, Entry, File, Index, Kind, News, Settings, Watcher};
use renge_core::custom_assets::{self, Animation};
use renge_core::doc::{self, Document};
use renge_core::{assets, asset_import, character};
use renge_engine::audio::Audio;
use renge_engine::theme;

use crate::anim_editor::surfaces::icon_button;
use crate::app::Editor;
use crate::character_settings::{self, Choice};
use crate::custom_assets_ui::{add_animations, make_of, put_material};
use crate::toolbox::insert::Target;
use look::{Look, Reader, Wanted};

/// A file being dragged, by its path in the folder.
#[derive(Debug, Clone)]
pub struct AssetDrag(pub String);

/// The built-in animations, among the folders.
const BUILT_IN: &str = character::ANIMATIONS;

/// How wide a tile is, and how tall at most: in a low panel a row still fits.
const TILE: Vec2 = Vec2::new(104.0, 124.0);

/// How many tiles go side by side, and how wide each is: two smaller ones
/// before a single column, in a narrow panel.
fn tile_columns(room: f32, gap: f32) -> (usize, f32) {
    let columns = ((room + gap) / (TILE.x + gap)).floor() as usize;
    let half = (room - gap) * 0.5;
    if columns < 2 && half >= TILE.x * 0.6 { (2, half.floor()) } else { (columns.max(1), TILE.x) }
}
const LOW: f32 = 92.0;

const KINDS: [(Kind, &str, &str); 5] = [
    (Kind::Model, "Models", "box-model-2"),
    (Kind::Animation, "Animations", "run"),
    (Kind::Material, "Materials", "texture"),
    (Kind::Picture, "Pictures", "photo"),
    (Kind::Sound, "Sounds", "music"),
];

fn kind_icon(kind: Kind) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("file", |k| k.2)
}

/// The priorities an animation can have, weakest first (AnimationPriority).
const PRIORITIES: [(u32, &str); 7] = [
    (1000, "Core"),
    (0, "Idle"),
    (1, "Movement"),
    (2, "Action"),
    (3, "Action 2"),
    (4, "Action 3"),
    (5, "Action 4"),
];

/// The folder of the place being edited.
struct Folder {
    path: PathBuf,
    watcher: Watcher,
    folders: Vec<String>,
    files: Vec<File>,
    index: Index,
    /// Files asked for because the game still uses what they were.
    fetched: HashSet<String>,
}

/// The file picked and how it is shown.
struct Shown {
    path: String,
    key: String,
    look: Option<Look>,
    picture: Option<TextureHandle>,
    yaw: f32,
    /// What `picture` shows: the turn, or the moment of the clip.
    drawn: Option<(usize, f32)>,
    clip: usize,
    since: Instant,
    paused: Option<f32>,
}

/// A file read to be put into the game.
struct Added {
    doc: u64,
    path: String,
    /// The only one wanted of a file with several animations.
    clip: Option<String>,
    target: Option<Target>,
    result: Result<(Entry, WeakDom), String>,
}

pub struct AssetBrowser {
    folder: Option<Folder>,
    /// The place the folder was last looked for, and when.
    looked: Option<(Option<PathBuf>, Instant)>,
    reader: Option<Reader>,
    asked: HashSet<String>,
    pictures: HashMap<String, Option<TextureHandle>>,
    shown: Option<Shown>,
    /// The folder shown; "" is everything.
    at: String,
    search: String,
    kind: Option<Kind>,
    unused: bool,
    draft: Option<(String, Settings)>,
    rename: Option<(String, String, bool)>,
    new_folder: Option<String>,
    deleting: Option<String>,
    added: (Sender<Added>, Receiver<Added>),
    adding: usize,
    taken: (Sender<Result<String, String>>, Receiver<Result<String, String>>),
    uses: (u64, u64, Option<Instant>, HashMap<String, usize>),
    audio: Option<Audio>,
    playing: Option<String>,
    /// Where the panel was drawn, and in which frame.
    rect: Option<(egui::Rect, u64)>,
}

impl Default for AssetBrowser {
    fn default() -> Self {
        Self {
            folder: None,
            looked: None,
            reader: None,
            asked: HashSet::new(),
            pictures: HashMap::new(),
            shown: None,
            at: String::new(),
            search: String::new(),
            kind: None,
            unused: false,
            draft: None,
            rename: None,
            new_folder: None,
            deleting: None,
            added: channel(),
            adding: 0,
            taken: channel(),
            uses: Default::default(),
            audio: None,
            playing: None,
            rect: None,
        }
    }
}

enum Act {
    Pick(String),
    Add(String),
    /// One animation of a file with several.
    AddClip(String, Option<String>),
    Play(String),
    UseFor(String, &'static str),
    SelectUses(String),
    StartRename(String),
    Move(String, String),
    Import(String, Settings),
    Show(String),
    Delete(String),
    Create,
    Save,
    Choose,
}

/// A tile of the grid.
struct Item {
    path: String,
    name: String,
    kind: Kind,
    key: String,
    settings: Settings,
    error: Option<String>,
    used: Option<usize>,
}

fn folder_part(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn file_part(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, f)| f)
}

/// The files of the folder to show: those in `at` or below it, of `kind`,
/// with `search` in their path.
fn files_shown<'a>(files: &'a [File], at: &str, search: &str) -> Vec<&'a File> {
    let words: Vec<String> = search.to_lowercase().split_whitespace().map(str::to_string).collect();
    files
        .iter()
        .filter(|f| at.is_empty() || f.path.strip_prefix(at).is_some_and(|rest| rest.starts_with('/')))
        .filter(|f| {
            let path = f.path.to_lowercase();
            words.iter().all(|w| path.contains(w.as_str()))
        })
        .collect()
}

/// Puts a material into the game, or finds it there, and makes parts of it.
fn use_material(d: &mut Document, dom: &WeakDom, parts: &[Ref]) -> Option<(Ref, bool)> {
    let source = dom.descendants().find(|i| i.class == "MaterialVariant")?;
    let uris = |i: &rbx_dom_weak::Instance| -> Vec<String> {
        let maps = custom_assets::MATERIAL_MAPS.iter().filter_map(|(key, _)| i.properties.get(&(*key).into()));
        maps.filter_map(custom_assets::import_uri).map(str::to_string).collect()
    };
    let wanted = uris(source);
    let there = d.find_child(d.dom.root_ref(), "MaterialService").and_then(|service| {
        d.dom.descendants_of(service).find(|i| i.class == "MaterialVariant" && uris(i) == wanted).map(|i| i.referent())
    });
    if let Some(there) = there {
        make_of(d, there, parts);
        return Some((there, false));
    }
    let mut made = InstanceBuilder::new("MaterialVariant");
    for (key, value) in &source.properties {
        made.add_property(*key, value.clone());
    }
    Some((put_material(d, made, &source.name, parts), true))
}

fn is_paintable(d: &Document, r: Ref) -> bool {
    d.class_of(r).is_some_and(|c| doc::is_a(&c, "BasePart") && c != "Terrain")
}

impl Shown {
    fn new(path: String) -> Self {
        Shown {
            path,
            key: String::new(),
            look: None,
            picture: None,
            yaw: look::YAW,
            drawn: None,
            clip: 0,
            since: Instant::now(),
            paused: None,
        }
    }
}

impl AssetBrowser {
    /// Shows a folder with a file of it picked ("" for none), for pictures
    /// of the panel.
    pub(crate) fn show(&mut self, at: &str, pick: &str) {
        self.at = at.to_string();
        self.shown = (!pick.is_empty()).then(|| Shown::new(pick.to_string()));
    }

    /// Whether every file is read and every picture asked for is there.
    pub(crate) fn settled(&self) -> bool {
        let known = self.folder.as_ref().is_some_and(|f| {
            !f.files.is_empty()
                && f.files.iter().all(|x| f.index.files.contains_key(&x.path) || asset_folder::is_companion(&f.path, &x.path))
        });
        known && self.asked.len() == self.pictures.len() && self.shown.as_ref().is_none_or(|s| s.look.is_some())
    }
}

impl Editor {
    /// Looks after the folder whether the panel is open or not.
    pub(crate) fn asset_browser_tick(&mut self, ctx: &egui::Context) {
        let place = self.game.doc.path.clone();
        let b = &mut self.asset_browser;
        let due = match &b.looked {
            Some((p, when)) => *p != place || b.folder.is_none() && when.elapsed() > Duration::from_secs(1),
            None => true,
        };
        if due {
            let wanted = place.as_deref().and_then(asset_folder::folder_of).filter(|f| f.is_dir());
            b.looked = Some((place, Instant::now()));
            if b.folder.as_ref().map(|f| &f.path) != wanted.as_ref() {
                (b.shown, b.draft, b.rename, b.deleting) = (None, None, None, None);
                b.pictures.clear();
                b.asked.clear();
                b.at.clear();
                b.folder = wanted.map(|path| {
                    let wake = ctx.clone();
                    Folder {
                        watcher: Watcher::new(path.clone(), move || wake.request_repaint()),
                        path,
                        folders: Vec::new(),
                        files: Vec::new(),
                        index: Index::default(),
                        fetched: HashSet::new(),
                    }
                });
            }
        }
        if let Some(audio) = &mut b.audio {
            if !audio.poll_finished().is_empty() {
                b.playing = None;
            }
        }
        // (changes wait until a test run is over: it plays a copy)
        if self.game.play.is_none() {
            self.asset_news();
        }
        self.finish_adding();
        self.finish_taking();
        if self.asset_browser.adding > 0 {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn asset_news(&mut self) {
        let Some(folder) = &mut self.asset_browser.folder else { return };
        let mut changed = false;
        let mut said = Vec::new();
        for news in folder.watcher.news() {
            match news {
                News::Files(folders, files) => (folder.folders, folder.files) = (folders, files),
                News::Index(index) => {
                    folder.index = index;
                    changed = true;
                }
                News::Imported { path, import, .. } => {
                    if let Some(e) = import.entry.error {
                        said.push(format!("{path} could not be brought in: {e}"));
                    }
                }
            }
        }
        if changed {
            // What the game has of a file as it was becomes what it is now.
            // The new needs its bytes here: files not read since the engine
            // started are asked for first.
            let mut pairs = Vec::new();
            for (path, entry) in &folder.index.files {
                let stale = entry.stale();
                if stale.is_empty() {
                    continue;
                }
                if stale.iter().all(|(_, new)| assets::generated(new).is_some()) {
                    pairs.extend(stale);
                } else if folder.fetched.insert(path.clone()) && !asset_folder::uses(&self.game.doc, &entry.older).is_empty() {
                    folder.watcher.ask(Ask::Import(path.clone(), entry.settings.clone()));
                }
            }
            let n = asset_folder::replace(&mut self.game.doc, &pairs, "Update assets");
            if n > 0 {
                let things = if n == 1 { "1 thing".to_string() } else { format!("{n} things") };
                self.info(format!("Assets changed: updated {things} in the place"));
            }
        }
        for line in said {
            self.warn(line);
        }
    }

    /// Whether files dropped at `pos` land on the panel.
    pub(crate) fn asset_browser_takes(&self, pos: Option<egui::Pos2>) -> bool {
        let Some((rect, frame)) = self.asset_browser.rect else { return false };
        pos.is_some_and(|p| rect.contains(p)) && self.game.frame_no as u64 <= frame + 2 && self.game.doc.path.is_some()
    }

    /// Copies files into the asset folder, made for the purpose if need be.
    pub(crate) fn take_assets(&mut self, files: Vec<PathBuf>) {
        let Some(folder) = self.game.doc.path.as_deref().and_then(asset_folder::folder_of) else {
            self.warn("Save the place first: its asset folder goes beside it");
            return;
        };
        let b = &mut self.asset_browser;
        let within = if b.at.starts_with(BUILT_IN) { String::new() } else { b.at.clone() };
        let tell = b.taken.0.clone();
        std::thread::spawn(move || {
            for file in files {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let took = asset_folder::take(&folder, &within, &file).map_err(|e| format!("{name}: {e}"));
                let _ = tell.send(took);
            }
        });
        b.looked = None;
    }

    fn finish_taking(&mut self) {
        while let Ok(took) = self.asset_browser.taken.1.try_recv() {
            match took {
                Ok(path) => self.pick_asset(path),
                Err(e) => self.warn(e),
            }
        }
    }

    fn pick_asset(&mut self, path: String) {
        self.asset_browser.draft = None;
        self.asset_browser.shown = Some(Shown::new(path));
    }

    /// Puts a file into the game: where it was dropped, or where new things
    /// go.
    pub(crate) fn add_asset(&mut self, path: String, target: Option<Target>) {
        self.add_from(path, None, target);
    }

    fn add_from(&mut self, path: String, clip: Option<String>, target: Option<Target>) {
        if self.game.play.is_some() {
            return;
        }
        if let Some(name) = path.strip_prefix(BUILT_IN) {
            let made = Animation { name: character_settings::title(name), uri: path.clone() };
            self.added_animations(&[made]);
            return;
        }
        let Some(folder) = &self.asset_browser.folder else { return };
        let (root, doc, tell) = (folder.path.clone(), self.game.doc.id, self.asset_browser.added.0.clone());
        let settings = folder.index.files.get(&path).map(|e| e.settings.clone()).unwrap_or_default();
        self.asset_browser.adding += 1;
        std::thread::spawn(move || {
            let result = asset_folder::import(&root, &path, &settings).map_err(|e| e.to_string());
            let result = result.and_then(|i| match i.entry.error {
                Some(e) => Err(e),
                None => Ok((i.entry, i.dom)),
            });
            let _ = tell.send(Added { doc, path, clip, target, result });
        });
    }

    fn added_animations(&mut self, made: &[Animation]) {
        let refs = add_animations(&mut self.game.doc, made);
        let names: Vec<&str> = made.iter().map(|a| a.name.as_str()).take(3).collect();
        let more = made.len().saturating_sub(names.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        self.info(format!(
            "Added {}{more} to SharedAssets.Animations. Play one with animator:LoadAnimation(animation):Play()",
            names.join(", ")
        ));
        self.select(refs);
    }

    fn finish_adding(&mut self) {
        while let Ok(Added { doc, path, clip, target, result }) = self.asset_browser.added.1.try_recv() {
            self.asset_browser.adding = self.asset_browser.adding.saturating_sub(1);
            if doc != self.game.doc.id || self.game.play.is_some() {
                continue;
            }
            let (entry, dom) = match result {
                Ok(made) => made,
                Err(e) => {
                    self.error(format!("{path} could not be added: {e}"));
                    continue;
                }
            };
            match entry.kind {
                Kind::Animation => {
                    let wanted = entry.made.iter().filter(|m| clip.as_ref().is_none_or(|c| *c == m.name));
                    let made: Vec<Animation> =
                        wanted.map(|m| Animation { name: m.name.clone(), uri: m.uri.clone() }).collect();
                    self.added_animations(&made);
                }
                Kind::Material => {
                    let mut parts = match target {
                        None => self.game.doc.selection.clone(),
                        Some(Target::Drop { part, .. }) => part.into_iter().collect(),
                        Some(Target::Parent(r)) => vec![r],
                        Some(Target::Click) => Vec::new(),
                    };
                    parts.retain(|&r| is_paintable(&self.game.doc, r));
                    let Some((material, new)) = use_material(&mut self.game.doc, &dom, &parts) else { continue };
                    let name = self.game.doc.dom.get_by_ref(material).map(|i| i.name.clone()).unwrap_or_default();
                    match parts.len() {
                        0 if new => self.info(format!("Added {name} to Materials. Drag it onto a part to use it")),
                        0 => self.info(format!("{name} is in Materials already. Drag it onto a part to use it")),
                        1 => self.info(format!("Made 1 part of {name}")),
                        n => self.info(format!("Made {n} parts of {name}")),
                    }
                    if parts.is_empty() {
                        self.select(vec![material]);
                    }
                }
                Kind::Model | Kind::Picture | Kind::Sound => {
                    let parent = match target {
                        Some(Target::Parent(r)) if self.game.doc.exists(r) => r,
                        _ => self.paste_target(false),
                    };
                    self.paste_imported_dom(dom, parent, target, &path);
                }
            }
        }
    }

    /// A file dragged over the 3D view, and let go there.
    pub(crate) fn asset_viewport_drop(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let ctx = ui.ctx();
        let Some(payload) = egui::DragAndDrop::payload::<AssetDrag>(ctx) else { return };
        let Some(p) = ctx.pointer_interact_pos().filter(|p| rect.contains(*p)) else { return };
        if ctx.layer_id_at(p).is_some_and(|l| l != ui.layer_id() && l.order != egui::Order::Tooltip) {
            return;
        }
        let painter = ui.painter_at(rect);
        painter.circle_stroke(p, 10.0, egui::Stroke::new(2.0, theme::select()));
        let name = asset_folder::stem(file_part(&payload.0));
        painter.text(p + egui::vec2(14.0, -8.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(12.0), theme::text());
        if ctx.input(|i| i.pointer.any_released() || !i.pointer.primary_down()) {
            egui::DragAndDrop::clear_payload(ctx);
            let target = self.toolbox_drop_target(rect, p);
            self.add_asset(payload.0.clone(), Some(target));
        }
    }

    fn poll_pictures(&mut self, ctx: &egui::Context) {
        let b = &mut self.asset_browser;
        let Some(reader) = &b.reader else { return };
        for (wanted, mut look) in reader.done() {
            let picture = look.image.take().map(|i| {
                ctx.load_texture(format!("asset {}", wanted.key), i, egui::TextureOptions::LINEAR)
            });
            if !wanted.whole {
                b.pictures.insert(wanted.key, picture);
            } else if let Some(shown) = b.shown.as_mut().filter(|s| s.key == wanted.key) {
                shown.picture = picture;
                shown.drawn = None;
                shown.clip = look::first(&look.clips);
                shown.since = Instant::now();
                shown.look = Some(look);
            }
        }
    }

    fn ask_picture(&mut self, ctx: &egui::Context, item: &Item, whole: bool) {
        let b = &mut self.asset_browser;
        let folder = b.folder.as_ref().map(|f| f.path.clone()).unwrap_or_default();
        let reader = b.reader.get_or_insert_with(|| {
            let wake = ctx.clone();
            Reader::new(move || wake.request_repaint())
        });
        reader.ask(Wanted { folder, path: item.path.clone(), settings: item.settings.clone(), key: item.key.clone(), whole });
    }

    /// How often the game uses each file, at most once a second.
    fn count_uses(&mut self) {
        let b = &mut self.asset_browser;
        let Some(folder) = &b.folder else { return };
        let now = (self.game.doc.id, self.game.doc.place_revision);
        let fresh = (b.uses.0, b.uses.1) == now && b.uses.2.is_some();
        if fresh || b.uses.2.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        b.uses = (now.0, now.1, Some(Instant::now()), asset_folder::use_counts(&self.game.doc, &folder.index));
    }

    fn asset_items(&self) -> Vec<Item> {
        let b = &self.asset_browser;
        if b.at.starts_with(BUILT_IN) {
            let words: Vec<String> = b.search.to_lowercase().split_whitespace().map(str::to_string).collect();
            return character::library()
                .clips
                .iter()
                .filter(|c| words.iter().all(|w| c.name.contains(w.as_str())))
                .map(|c| Item {
                    path: format!("{BUILT_IN}{}", c.name),
                    name: character_settings::title(&c.name),
                    kind: Kind::Animation,
                    key: format!("{BUILT_IN}{}", c.name),
                    settings: Settings::default(),
                    error: None,
                    used: None,
                })
                .collect();
        }
        let Some(folder) = &b.folder else { return Vec::new() };
        files_shown(&folder.files, &b.at, &b.search)
            .into_iter()
            .filter_map(|f| {
                let kind = asset_folder::kind_of_name(&f.path)?;
                let entry = folder.index.files.get(&f.path);
                if entry.is_none() && kind == Kind::Material && asset_folder::is_companion(&folder.path, &f.path) {
                    return None;
                }
                // (one with only animations in it says so once it is read)
                let kind = entry.map_or(kind, |e| e.kind);
                let used = entry.map(|_| b.uses.3.get(&f.path).copied().unwrap_or(0));
                if b.kind.is_some_and(|k| k != kind) || b.unused && used != Some(0) {
                    return None;
                }
                let settings = entry.map(|e| e.settings.clone()).unwrap_or_default();
                let name = match kind {
                    Kind::Material => asset_folder::material_name(&f.path),
                    _ => asset_folder::stem(&f.path).to_string(),
                };
                let key = entry.map_or(String::new(), |e| format!("{} {} {:?}", f.path, e.hash, e.settings));
                Some(Item {
                    path: f.path.clone(),
                    name,
                    kind,
                    key,
                    settings,
                    error: entry.and_then(|e| e.error.clone()),
                    used,
                })
            })
            .collect()
    }

    pub(crate) fn asset_browser_ui(&mut self, ui: &mut egui::Ui) {
        self.asset_browser.rect = Some((ui.max_rect(), self.game.frame_no as u64));
        self.poll_pictures(ui.ctx());
        self.count_uses();
        let mut acts = Vec::new();
        self.asset_bar(ui, &mut acts);
        ui.add_space(2.0);
        let items = self.asset_items();
        let picked = self.asset_browser.shown.as_ref().map(|s| s.path.clone());
        let picked = picked.and_then(|p| items.iter().position(|i| i.path == p));
        let wide = ui.available_width();
        if wide > 460.0 {
            egui::Panel::left("asset_folders").resizable(true).default_size(166.0).size_range(110.0..=260.0).show(ui, |ui| {
                self.asset_tree(ui, &mut acts);
            });
        }
        if let Some(n) = picked {
            // Beside the files where there is room, else under them; in a low
            // panel the picture stands beside its settings.
            let low = wide > 820.0 && ui.available_height() < 400.0;
            let details = if low {
                egui::Panel::right("asset_details_low").resizable(true).default_size(430.0).size_range(330.0..=640.0)
            } else if wide > 560.0 {
                egui::Panel::right("asset_details").resizable(true).default_size(230.0).size_range(190.0..=420.0)
            } else {
                egui::Panel::bottom("asset_details_under").resizable(true).default_size(260.0).size_range(120.0..=520.0)
            };
            details.show(ui, |ui| {
                if low {
                    let side = (ui.available_height() - 58.0).clamp(80.0, 260.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            ui.add_space(4.0);
                            self.asset_preview(ui, &items[n], &mut acts);
                        });
                        ui.vertical(|ui| {
                            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                                self.asset_details(ui, &items[n], false, &mut acts);
                            });
                        });
                    });
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        self.asset_details(ui, &items[n], true, &mut acts);
                    });
                }
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(4)).show(ui, |ui| {
            self.asset_grid(ui, &items, &mut acts);
        });
        self.asset_windows(ui.ctx());
        for act in acts {
            self.do_asset(act);
        }
    }

    fn asset_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let narrow = ui.available_width() <= 460.0;
        let mut import = None;
        let b = &mut self.asset_browser;
        let folder = |ui: &mut egui::Ui, b: &mut AssetBrowser, width: f32| {
            let now = match b.at.as_str() {
                "" => "All files".to_string(),
                BUILT_IN => "Built in".to_string(),
                at => at.to_string(),
            };
            let folders = b.folder.as_ref().map(|f| f.folders.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("asset_folder").selected_text(now).width(width).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut b.at, String::new(), "All files");
                for f in folders {
                    ui.selectable_value(&mut b.at, f.clone(), f);
                }
                ui.selectable_value(&mut b.at, BUILT_IN.to_string(), "Built-in animations");
            });
        };
        let kind = |ui: &mut egui::Ui, b: &mut AssetBrowser, width: f32| {
            let shown = b.kind.and_then(|k| KINDS.iter().find(|x| x.0 == k)).map_or("Every kind", |k| k.1);
            egui::ComboBox::from_id_salt("asset_kind").selected_text(shown).width(width).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut b.kind, None, "Every kind");
                for (kind, name, _) in KINDS {
                    ui.selectable_value(&mut b.kind, Some(kind), name);
                }
            });
        };
        let search = |ui: &mut egui::Ui, b: &mut AssetBrowser, width: f32| {
            ui.add(egui::TextEdit::singleline(&mut b.search).hint_text("Search").desired_width(width));
            if !b.search.is_empty() && icon_button(ui, "x", "Clear the search").clicked() {
                b.search.clear();
            }
        };
        if narrow {
            ui.horizontal(|ui| {
                let each = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
                folder(ui, b, each);
                kind(ui, b, each);
            });
            ui.horizontal(|ui| {
                let clear = if b.search.is_empty() { 8.0 } else { 38.0 };
                search(ui, b, ui.available_width() - clear);
            });
        }
        ui.horizontal_wrapped(|ui| {
            if !narrow {
                search(ui, b, 170.0);
                kind(ui, b, 96.0);
            }
            ui.toggle_value(&mut b.unused, "Not used").on_hover_text("Only files the game uses nowhere");
            if b.folder.is_some() {
                if ui.button("Import…").on_hover_text("Copy files into the folder. You can also drop them on this panel").clicked() {
                    import = Some(());
                }
                if icon_button(ui, "folder-plus", "New folder").clicked() {
                    b.new_folder = Some(String::new());
                }
                if icon_button(ui, "folder-open", "Show the folder in your file manager").clicked() {
                    acts.push(Act::Show(if b.at.starts_with(BUILT_IN) { String::new() } else { b.at.clone() }));
                }
            }
            if b.adding > 0 {
                ui.spinner();
            }
        });
        if import.is_some() {
            acts.push(Act::Choose);
        }
    }

    fn asset_tree(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let b = &mut self.asset_browser;
        let mut rows = vec![
            (BUILT_IN.to_string(), "Built-in animations".to_string(), 0, "run"),
            (String::new(), "All files".to_string(), 0, "folders"),
        ];
        for f in b.folder.iter().flat_map(|f| &f.folders) {
            rows.push((f.clone(), file_part(f).to_string(), f.matches('/').count() + 1, "folder"));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (at, name, depth, glyph) in rows {
                let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click());
                if b.at == at {
                    ui.painter().rect_filled(rect, 4, theme::select_bg());
                } else if r.hovered() {
                    ui.painter().rect_filled(rect, 4, theme::hover_bg());
                }
                let x = rect.left() + 6.0 + depth as f32 * 12.0;
                let mark = egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0));
                renge_engine::ti::paint(ui.painter(), mark, glyph, theme::text_dim());
                let color = if b.at == at { theme::selection_text() } else { theme::text() };
                let font = egui::FontId::proportional(12.5);
                ui.painter_at(rect).text(egui::pos2(x + 20.0, rect.center().y), egui::Align2::LEFT_CENTER, &name, font, color);
                // A file let go on a folder moves there.
                if !at.starts_with(BUILT_IN) {
                    if r.dnd_hover_payload::<AssetDrag>().is_some_and(|p| !p.0.starts_with(BUILT_IN)) {
                        ui.painter().rect_stroke(rect, 4, egui::Stroke::new(1.0, theme::select()), egui::StrokeKind::Inside);
                    }
                    if egui::DragAndDrop::has_payload_of_type::<AssetDrag>(ui.ctx()) {
                        if let Some(p) = r.dnd_release_payload::<AssetDrag>() {
                            acts.push(Act::Move(p.0.clone(), at.clone()));
                        }
                    }
                }
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::SelectableLabel, true, &name));
                if r.clicked() {
                    b.at = at;
                }
            }
        });
    }

    /// What is said when there is nothing to show.
    fn asset_nothing(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let b = &self.asset_browser;
        let (title, text, button) = if b.at.starts_with(BUILT_IN) || b.folder.as_ref().is_some_and(|f| !f.files.is_empty()) {
            ("Nothing here", "No file matches.", None)
        } else if self.game.doc.path.is_none() {
            ("Your own files", "Save the place first. Its asset folder goes beside it.", Some(("Save…", Act::Save)))
        } else if b.folder.is_none() {
            (
                "Your own files",
                "Keep models, animations, materials, pictures and sounds in a folder beside the place. \
                 Save one again in Blender or a paint program and the game follows.",
                Some(("Create Asset Folder", Act::Create)),
            )
        } else {
            (
                "The folder is empty",
                "Drop files here: models (.glb, .fbx, .obj), animations (.glb, .fbx), pictures and sounds.",
                Some(("Import…", Act::Choose)),
            )
        };
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.25).min(60.0));
            ui.label(RichText::new(title).size(15.0).strong());
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width().min(340.0));
                ui.label(RichText::new(text).color(theme::text_dim()));
            });
            if let Some((label, act)) = button {
                ui.add_space(8.0);
                if ui.button(label).clicked() {
                    acts.push(act);
                }
            }
        });
    }

    fn asset_grid(&mut self, ui: &mut egui::Ui, items: &[Item], acts: &mut Vec<Act>) {
        if items.is_empty() {
            self.asset_nothing(ui, acts);
            return;
        }
        let gap = 6.0;
        let (columns, wide) = tile_columns(ui.available_width() - 8.0, gap);
        let rows = items.len().div_ceil(columns);
        let tall = (ui.available_height() - 4.0).clamp(LOW, TILE.y);
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, tall, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for item in items.iter().skip(row * columns).take(columns) {
                        self.asset_tile(ui, item, Vec2::new(wide, tall), acts);
                    }
                });
            }
        });
    }

    fn asset_tile(&mut self, ui: &mut egui::Ui, item: &Item, tile: Vec2, acts: &mut Vec<Act>) {
        let (rect, r) = ui.allocate_exact_size(tile, Sense::click_and_drag());
        let picked = self.asset_browser.shown.as_ref().is_some_and(|s| s.path == item.path);
        let fill = if picked { theme::select_bg() } else if r.hovered() { theme::hover_bg() } else { theme::panel_alt() };
        ui.painter().rect_filled(rect, 6, fill);
        let side = (tile.y - 36.0).min(tile.x - 8.0);
        let picture = egui::Rect::from_min_size(rect.min + Vec2::new((tile.x - side) * 0.5, 6.0), Vec2::splat(side));
        if !item.key.is_empty() && self.asset_browser.asked.insert(item.key.clone()) {
            self.ask_picture(ui.ctx(), item, false);
        }
        match self.asset_browser.pictures.get(&item.key) {
            Some(Some(t)) => {
                let size = t.size_vec2();
                let size = size * (picture.width() / size.max_elem()).min(1.0);
                egui::Image::new((t.id(), size)).paint_at(ui, egui::Rect::from_center_size(picture.center(), size));
            }
            _ => renge_engine::ti::paint(ui.painter(), picture.shrink(side * 0.3), kind_icon(item.kind), theme::text_dim()),
        }
        let corner = egui::Rect::from_min_size(picture.min, Vec2::splat(15.0));
        if item.error.is_some() {
            renge_engine::ti::paint(ui.painter(), corner, "alert-triangle", theme::error());
        }
        if item.used.is_some_and(|n| n > 0) {
            let dot = egui::pos2(picture.right() - 3.0, picture.top() + 4.0);
            ui.painter().circle_filled(dot, 3.5, theme::success());
        }
        let color = if picked { theme::selection_text() } else { theme::text() };
        let text = egui::Rect::from_min_max(egui::pos2(rect.left() + 5.0, picture.bottom() + 3.0), rect.max - Vec2::new(5.0, 3.0));
        let label = egui::Label::new(RichText::new(&item.name).size(11.5).color(color)).truncate().selectable(false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(text).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            ui.add(label);
        });
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &item.name));
        if r.clicked() {
            acts.push(Act::Pick(item.path.clone()));
        }
        if r.double_clicked() {
            let whole_pack = self.clip_shown(&item.path).is_some();
            match item.kind {
                Kind::Sound => acts.push(Act::Play(item.path.clone())),
                // (dozens at once are asked for by name)
                Kind::Animation if whole_pack => {}
                _ => acts.push(Act::Add(item.path.clone())),
            }
        }
        if r.drag_started() {
            r.dnd_set_drag_payload(AssetDrag(item.path.clone()));
        }
        r.context_menu(|ui| self.asset_menu(ui, item, acts));
        if ui.ctx().dragged_id().is_none() {
            r.on_hover_ui(|ui| {
                ui.label(if item.path.starts_with(BUILT_IN) { &item.name } else { &item.path });
                match (&item.error, item.used) {
                    (Some(e), _) => drop(ui.colored_label(theme::error(), e)),
                    (None, Some(0)) => drop(ui.label(RichText::new("Not used yet").color(theme::text_dim()))),
                    (None, Some(n)) => drop(ui.label(RichText::new(format!("Used {n}×")).color(theme::text_dim()))),
                    _ => {}
                }
            });
        }
    }

    fn asset_menu(&mut self, ui: &mut egui::Ui, item: &Item, acts: &mut Vec<Act>) {
        let editing = self.game.play.is_none();
        let path = || item.path.clone();
        if ui.add_enabled(editing, egui::Button::new(add_label(item.kind))).clicked() {
            acts.push(Act::Add(path()));
        }
        if item.kind == Kind::Animation {
            ui.menu_button("Use for the Player", |ui| {
                for (slot, label, about) in character_settings::SLOTS {
                    if ui.add_enabled(editing, egui::Button::new(*label)).on_hover_text(*about).clicked() {
                        acts.push(Act::UseFor(path(), slot));
                    }
                }
            });
        }
        if item.path.starts_with(BUILT_IN) {
            return;
        }
        if item.used.is_some_and(|n| n > 0) && ui.button("Select What Uses It").clicked() {
            acts.push(Act::SelectUses(path()));
        }
        ui.separator();
        if ui.button("Import Again").clicked() {
            acts.push(Act::Import(path(), item.settings.clone()));
        }
        if ui.button("Rename…").clicked() {
            acts.push(Act::StartRename(path()));
        }
        if ui.button("Show in File Manager").clicked() {
            acts.push(Act::Show(path()));
        }
        ui.separator();
        if ui.button("Move to Trash…").clicked() {
            acts.push(Act::Delete(path()));
        }
    }

    /// Has the whole of the file picked read, once.
    fn ask_shown(&mut self, ctx: &egui::Context, item: &Item) {
        if item.key.is_empty() || self.asset_browser.shown.as_ref().is_none_or(|s| s.key == item.key) {
            return;
        }
        self.ask_picture(ctx, item, true);
        if let Some(s) = &mut self.asset_browser.shown {
            s.key = item.key.clone();
        }
    }

    fn asset_details(&mut self, ui: &mut egui::Ui, item: &Item, with_picture: bool, acts: &mut Vec<Act>) {
        ui.add_space(4.0);
        ui.label(RichText::new(&item.name).size(14.0).strong());
        if with_picture {
            self.asset_preview(ui, item, acts);
        }
        self.asset_clips(ui);
        if let Some(e) = &item.error {
            ui.colored_label(theme::error(), e);
        }
        let editing = self.game.play.is_none();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let clip = self.clip_shown(&item.path);
            if clip.is_some() && ui.add_enabled(editing, egui::Button::new("Add This One")).clicked() {
                acts.push(Act::AddClip(item.path.clone(), clip.clone()));
            }
            let label = if clip.is_some() { "Add All" } else { add_label(item.kind) };
            if ui.add_enabled(editing, egui::Button::new(label)).clicked() {
                acts.push(Act::Add(item.path.clone()));
            }
            if item.kind == Kind::Animation {
                ui.menu_button("Use for the Player", |ui| {
                    for (slot, label, about) in character_settings::SLOTS {
                        if ui.add_enabled(editing, egui::Button::new(*label)).on_hover_text(*about).clicked() {
                            acts.push(Act::UseFor(item.path.clone(), slot));
                        }
                    }
                });
            }
        });
        if item.path.starts_with(BUILT_IN) {
            ui.add_space(4.0);
            ui.label(RichText::new("In a script").color(theme::text_dim()));
            ui.add(egui::Label::new(RichText::new(&item.path).monospace().size(11.0)).wrap());
            return;
        }
        let used = match item.used {
            None => "Being read…".to_string(),
            Some(0) => "Not used in the game yet".to_string(),
            Some(1) => "Used by 1 thing".to_string(),
            Some(n) => format!("Used by {n} things"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(used).color(theme::text_dim()));
            if item.used.is_some_and(|n| n > 0) && ui.small_button("Select").clicked() {
                acts.push(Act::SelectUses(item.path.clone()));
            }
        });
        self.asset_settings(ui, item, acts);
    }

    fn asset_settings(&mut self, ui: &mut egui::Ui, item: &Item, acts: &mut Vec<Act>) {
        if !matches!(item.kind, Kind::Model | Kind::Animation | Kind::Material) {
            return;
        }
        let draft = match &mut self.asset_browser.draft {
            Some((path, draft)) if *path == item.path => draft,
            other => &mut other.insert((item.path.clone(), item.settings.clone())).1,
        };
        ui.separator();
        ui.label(RichText::new("Import settings").strong());
        egui::Grid::new("asset_settings").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| match item.kind {
            Kind::Model => {
                ui.label("Size").on_hover_text("2 is twice as large as the file says");
                ui.add(egui::DragValue::new(&mut draft.scale).range(0.001..=1000.0).speed(0.01).suffix("×"));
                ui.end_row();
            }
            Kind::Material => {
                ui.label("Studs per tile").on_hover_text("How large one copy of the picture is on a part");
                ui.add(egui::DragValue::new(&mut draft.studs_per_tile).range(0.1..=1000.0).speed(0.1));
                ui.end_row();
            }
            _ => {
                ui.label("Repeats");
                let shown = match draft.looped {
                    None => "As the file says",
                    Some(true) => "Over and over",
                    Some(false) => "Once",
                };
                egui::ComboBox::from_id_salt("asset_looped").selected_text(shown).width(120.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.looped, None, "As the file says");
                    ui.selectable_value(&mut draft.looped, Some(true), "Over and over");
                    ui.selectable_value(&mut draft.looped, Some(false), "Once");
                });
                ui.end_row();
                ui.label("Priority").on_hover_text("An animation plays over those of a lower priority");
                let shown = PRIORITIES.iter().find(|p| p.0 == draft.priority).map_or("Action", |p| p.1);
                egui::ComboBox::from_id_salt("asset_priority").selected_text(shown).width(120.0).show_ui(ui, |ui| {
                    for (value, name) in PRIORITIES {
                        ui.selectable_value(&mut draft.priority, value, name);
                    }
                });
                ui.end_row();
                ui.label("Cut from start");
                ui.add(egui::DragValue::new(&mut draft.cut_start).range(0.0..=600.0).speed(0.01).suffix(" s"));
                ui.end_row();
                ui.label("Cut from end");
                ui.add(egui::DragValue::new(&mut draft.cut_end).range(0.0..=600.0).speed(0.01).suffix(" s"));
                ui.end_row();
                ui.label("Upper body only").on_hover_text("The legs keep walking: for waving, aiming and swinging");
                ui.checkbox(&mut draft.upper_body, "");
                ui.end_row();
            }
        });
        let changed = *draft != item.settings;
        let apply = ui.add_enabled(changed, egui::Button::new("Apply"));
        if apply.on_hover_text("Bring the file in with these. Everywhere the game uses it follows").clicked() {
            acts.push(Act::Import(item.path.clone(), draft.clone()));
        }
    }

    fn asset_preview(&mut self, ui: &mut egui::Ui, item: &Item, acts: &mut Vec<Act>) {
        self.ask_shown(ui.ctx(), item);
        let playing = self.asset_browser.playing.as_ref() == Some(&item.path);
        let Some(shown) = &mut self.asset_browser.shown else { return };
        let side = ui.available_width().min(260.0);
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 6, theme::panel_dark());
        let Some(look) = &shown.look else {
            if item.error.is_none() {
                egui::Spinner::new().paint_at(ui, egui::Rect::from_center_size(rect.center(), Vec2::splat(22.0)));
            }
            return;
        };
        // Drag to turn it round.
        let turnable = !look.clips.is_empty() || look.solid.as_ref().is_some_and(|s| s.count() <= look::TURNABLE);
        if turnable && r.dragged() {
            shown.yaw += r.drag_delta().x * 0.012;
        }
        let mut redraw = |now: (usize, f32), yaw: f32, make: &dyn Fn(f32) -> egui::ColorImage| {
            if shown.drawn == Some((now.0, now.1 + yaw * 1000.0)) {
                return;
            }
            shown.drawn = Some((now.0, now.1 + yaw * 1000.0));
            let image = make(yaw);
            match &mut shown.picture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => shown.picture = Some(ui.ctx().load_texture("asset shown", image, egui::TextureOptions::LINEAR)),
            }
        };
        let mut at = 0.0;
        let clip = look.clips.get(shown.clip.min(look.clips.len().saturating_sub(1)));
        if let Some((_, clip)) = clip {
            let long = clip.seconds.max(0.01);
            // (one that plays once holds its end a moment)
            let round = if clip.looped { long } else { long + 0.6 };
            at = shown.paused.unwrap_or_else(|| (shown.since.elapsed().as_secs_f32() % round).min(long));
            let yaw = shown.yaw - look::YAW + look::PLAYER_YAW;
            redraw((shown.clip, at), yaw, &|yaw| look::draw(&look::posed(clip, at), yaw, look::LARGE));
            if shown.paused.is_none() {
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            }
        } else if let Some(solid) = look.solid.as_ref().filter(|_| turnable) {
            redraw((0, 0.0), shown.yaw, &|yaw| look::draw(solid, yaw, look::LARGE));
        }
        match &shown.picture {
            Some(t) => {
                let size = t.size_vec2();
                let size = size * ((side - 8.0) / size.max_elem());
                egui::Image::new((t.id(), size)).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
            }
            None => renge_engine::ti::paint(ui.painter(), rect.shrink(side * 0.36), kind_icon(item.kind), theme::text_dim()),
        }
        if look.sound.is_some() {
            if ui.button(if playing { "Stop" } else { "Play" }).clicked() {
                acts.push(Act::Play(item.path.clone()));
            }
        }
        if let Some((_, clip)) = clip {
            let mut to = at;
            ui.horizontal(|ui| {
                let running = shown.paused.is_none();
                let glyph = if running { "player-pause-filled" } else { "player-play-filled" };
                if icon_button(ui, glyph, if running { "Pause" } else { "Play" }).clicked() {
                    shown.paused = running.then_some(at);
                    if !running {
                        shown.since = Instant::now().checked_sub(Duration::from_secs_f32(at)).unwrap_or_else(Instant::now);
                    }
                }
                ui.spacing_mut().slider_width = (side - 50.0).max(60.0);
                if ui.add(egui::Slider::new(&mut to, 0.0..=clip.seconds.max(0.01)).show_value(false)).changed() {
                    shown.paused = Some(to);
                }
            });
            ui.label(RichText::new(look::about_clip(clip)).color(theme::text_dim()));
        }
        if !look.about.is_empty() && clip.is_none() {
            ui.label(RichText::new(&look.about).color(theme::text_dim()));
        }
    }

    /// The animations of a file with several, to pick the one looked at.
    fn asset_clips(&mut self, ui: &mut egui::Ui) {
        let Some(shown) = &mut self.asset_browser.shown else { return };
        let Some(look) = shown.look.as_ref().filter(|l| l.clips.len() > 1) else { return };
        egui::ScrollArea::vertical().id_salt("asset_clips").max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
            for (n, (name, _)) in look.clips.iter().enumerate() {
                if ui.selectable_label(shown.clip == n, name).clicked() {
                    (shown.clip, shown.since, shown.paused) = (n, Instant::now(), None);
                }
            }
        });
    }

    /// The one being looked at of a file with several animations.
    fn clip_shown(&self, path: &str) -> Option<String> {
        let shown = self.asset_browser.shown.as_ref().filter(|s| s.path == path)?;
        let clips = &shown.look.as_ref()?.clips;
        (clips.len() > 1).then(|| clips.get(shown.clip).map(|c| c.0.clone()))?
    }

    fn asset_windows(&mut self, ctx: &egui::Context) {
        let window = |title: &'static str| {
            egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        };
        let mut problem = None;
        if let Some((path, mut name, focused)) = self.asset_browser.rename.take() {
            let (mut done, mut keep) = (false, true);
            window("Rename").show(ctx, |ui| {
                let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(240.0));
                if !focused {
                    field.request_focus();
                }
                done = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    done |= ui.add_enabled(is_name(&name), egui::Button::new("Rename")).clicked();
                    keep = !ui.button("Cancel").clicked() && !ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
            });
            if done && is_name(&name) {
                self.move_asset(&path, &join(folder_part(&path), &with_ending(name.trim(), &path)));
            } else if keep {
                self.asset_browser.rename = Some((path, name, true));
            }
        }
        if let Some(mut name) = self.asset_browser.new_folder.take() {
            let (mut done, mut keep) = (false, true);
            let first = name.is_empty();
            window("New Folder").show(ctx, |ui| {
                let field = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Name").desired_width(240.0));
                if first && !field.has_focus() {
                    field.request_focus();
                }
                done = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    done |= ui.add_enabled(is_name(&name), egui::Button::new("Create")).clicked();
                    keep = !ui.button("Cancel").clicked() && !ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
            });
            if done && is_name(&name) {
                let b = &self.asset_browser;
                let within = if b.at.starts_with(BUILT_IN) { "" } else { b.at.as_str() };
                if let Some(folder) = &b.folder {
                    problem = std::fs::create_dir_all(folder.path.join(join(within, name.trim()))).err().map(|e| e.to_string());
                }
            } else if keep {
                self.asset_browser.new_folder = Some(name);
            }
        }
        if let Some(path) = self.asset_browser.deleting.take() {
            let (mut done, mut keep) = (false, true);
            let used = self.asset_browser.uses.3.get(&path).copied().unwrap_or(0);
            window("Move to Trash").show(ctx, |ui| {
                ui.set_max_width(320.0);
                ui.label(format!("Move {} to the trash?", file_part(&path)));
                if used > 0 {
                    let text = "The game uses it, and keeps its own copy: nothing in the place changes.";
                    ui.label(RichText::new(text).color(theme::text_dim()));
                }
                ui.horizontal(|ui| {
                    done = ui.button("Move to Trash").clicked();
                    keep = !ui.button("Cancel").clicked() && !ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
            });
            if done {
                problem = self.trash_asset(&path).err();
            } else if keep {
                self.asset_browser.deleting = Some(path);
            }
        }
        if let Some(e) = problem {
            self.error(e);
        }
    }

    /// Moves a file to the trash, with the others of a material's set.
    fn trash_asset(&mut self, path: &str) -> Result<(), String> {
        let b = &mut self.asset_browser;
        let folder = b.folder.as_ref().ok_or("there is no asset folder")?;
        let file = folder.path.join(path);
        let mut files = vec![file.clone()];
        if asset_folder::kind_of_name(path) == Some(Kind::Material) {
            files.extend(custom_assets::sibling_maps(&file).into_values().filter(|f| *f != file));
        }
        for file in files {
            crate::project_sync::write::trash(&file).map_err(|e| format!("{} was not moved to the trash: {e}", file.display()))?;
        }
        folder.watcher.ask(Ask::Forget(path.to_string()));
        b.shown = None;
        Ok(())
    }

    /// Gives a file another name or folder, with the others of its set.
    fn move_asset(&mut self, from: &str, to: &str) {
        let b = &mut self.asset_browser;
        let Some(folder) = &b.folder else { return };
        if from == to {
            return;
        }
        if folder.path.join(to).exists() {
            self.warn(format!("There is a {} there already", file_part(to)));
            return;
        }
        let mut moves = vec![(from.to_string(), to.to_string())];
        if asset_folder::kind_of_name(from) == Some(Kind::Material) {
            let (old, new) = (asset_folder::material_name(from), asset_folder::material_name(to));
            for file in custom_assets::sibling_maps(&folder.path.join(from)).into_values() {
                let Some(name) = file.file_name().and_then(|n| n.to_str()) else { continue };
                if name != file_part(from) {
                    let renamed = name.strip_prefix(old.as_str()).map_or(name.to_string(), |rest| format!("{new}{rest}"));
                    moves.push((join(folder_part(from), name), join(folder_part(to), &renamed)));
                }
            }
        }
        for (from, to) in moves {
            folder.watcher.ask(Ask::Rename(from, to));
        }
        if let Some(s) = b.shown.as_mut().filter(|s| s.path == from) {
            s.path = to.to_string();
        }
        b.draft = None;
    }

    fn do_asset(&mut self, act: Act) {
        match act {
            Act::Pick(path) => self.pick_asset(path),
            Act::Add(path) => self.add_asset(path, None),
            Act::AddClip(path, clip) => self.add_from(path, clip, None),
            Act::Play(path) => self.play_asset(path),
            Act::UseFor(path, slot) => self.use_for_player(&path, slot),
            Act::SelectUses(path) => {
                let entry = self.asset_browser.folder.as_ref().and_then(|f| f.index.files.get(&path));
                let users = entry.map(|e| asset_folder::uses(&self.game.doc, &e.made)).unwrap_or_default();
                self.select(users);
            }
            Act::StartRename(path) => {
                let name = asset_folder::stem(&path).to_string();
                self.asset_browser.rename = Some((path, name, false));
            }
            Act::Move(path, to) => {
                if !path.starts_with(BUILT_IN) {
                    self.move_asset(&path, &join(&to, file_part(&path)));
                }
            }
            Act::Import(path, settings) => {
                if let Some(folder) = &self.asset_browser.folder {
                    folder.watcher.ask(Ask::Import(path, settings));
                }
                self.asset_browser.draft = None;
            }
            Act::Show(path) => {
                if let Some(folder) = &self.asset_browser.folder {
                    crate::export_game::show_in_files(&folder.path.join(path));
                }
            }
            Act::Delete(path) => self.asset_browser.deleting = Some(path),
            Act::Create => {
                let folder = self.game.doc.path.as_deref().and_then(asset_folder::folder_of);
                if let Some(folder) = folder {
                    match asset_folder::create(&folder) {
                        Ok(()) => self.asset_browser.looked = None,
                        Err(e) => self.error(format!("The asset folder could not be created: {e}")),
                    }
                }
            }
            Act::Save => self.save_as(),
            Act::Choose => {
                let all: Vec<&str> = asset_import::ALL_IMPORT_EXTENSIONS.to_vec();
                let d = rfd::AsyncFileDialog::new().set_title("Import Assets").add_filter("Assets", &all);
                self.dialogs.start_multi(crate::file_dialog::Purpose::AssetManagerImport, d);
            }
        }
    }

    fn play_asset(&mut self, path: String) {
        let b = &mut self.asset_browser;
        let stop = b.playing.as_ref() == Some(&path);
        if let Some(audio) = &mut b.audio {
            audio.stop_all();
        }
        b.playing = None;
        let Some(folder) = b.folder.as_ref().filter(|_| !stop) else { return };
        let started = std::fs::read(folder.path.join(&path)).map_err(|e| e.to_string()).and_then(|bytes| {
            let audio = b.audio.get_or_insert_with(Audio::new);
            audio.play(1, std::sync::Arc::new(bytes), 0.5, 1.0, false, 0.0, Default::default())
        });
        match started {
            Ok(()) => b.playing = Some(path),
            Err(e) => self.error(format!("{path} could not be played: {e}")),
        }
    }

    /// Makes an animation the one players do `slot` with.
    fn use_for_player(&mut self, path: &str, slot: &'static str) {
        let label = character_settings::SLOTS.iter().find(|s| s.0 == slot).map_or(slot, |s| s.1);
        let choice = if let Some(name) = path.strip_prefix(BUILT_IN) {
            Choice { name: character_settings::title(name), uri: path.to_string() }
        } else {
            let b = &self.asset_browser;
            let made = b.folder.as_ref().and_then(|f| f.index.files.get(path)).map(|e| e.made.as_slice()).unwrap_or_default();
            // (of a file with several, the one being looked at)
            let clip = self.clip_shown(path);
            let Some(made) = made.iter().find(|m| Some(&m.name) == clip.as_ref()).or(made.first()) else { return };
            if assets::generated(&made.uri).is_none() {
                self.warn("Still reading the file: try again in a moment");
                return;
            }
            Choice { name: made.name.clone(), uri: made.uri.clone() }
        };
        let speed = character_settings::natural_speed(slot, &choice.uri);
        character_settings::choose(&mut self.game.doc, slot, Some(&choice), speed);
        self.info(format!("{label}: players now use {}. Change it back in Character Settings", choice.name));
    }
}

fn add_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Animation => "Add to Game",
        Kind::Material => "Use on Selection",
        _ => "Add to Scene",
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") }
}

/// A file name that works on every system.
fn is_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && !name.starts_with('.') && !name.ends_with('.') && !name.contains(|c: char| "/\\:*?\"<>|".contains(c) || c.is_control())
}

/// `name` with the ending `path` has.
fn with_ending(name: &str, path: &str) -> String {
    match file_part(path).rsplit_once('.') {
        Some((_, ext)) => format!("{name}.{ext}"),
        None => name.to_string(),
    }
}

#[cfg(test)]
#[path = "asset_browser/tests.rs"]
mod tests;
