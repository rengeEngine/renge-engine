//! File > Export Game: the open place as a program of its own, for Steam or
//! anywhere else. An export is the player (crates/renge-player) with a
//! `Data` folder beside it (renge-core's game_info.rs); docs/EXPORT.md.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

use egui::RichText;
use renge_core::doc::Document;
use renge_core::game_info::{GameInfo, Pack, ENGINE_FILE, GAME_FILE, NO_MENU, PACK_DIR, STEAM_TEST_APP};
use renge_core::game_pack;
use renge_core::{assets, paths, renge_settings, stand_ins};
use renge_engine::theme;

use crate::app::Editor;
use crate::export_players::{self as players, Platform, Template};
use crate::file_dialog::{Kind, Purpose};

const LICENSE_FILE: &str = "ENGINE-LICENSE.txt";
const SOUND_LICENSE_FILE: &str = "STEAM-AUDIO-LICENSE.txt";
const SOUND_LICENSE: &str = include_str!("../crates/renge-steam-audio/STEAM-AUDIO-LICENSE.txt");
/// The data folder of exports before 0.17, which had loose files.
const OLD_DATA: &str = "game";

struct Job {
    info: GameInfo,
    place: Document,
    graphics: serde_json::Map<String, serde_json::Value>,
}

/// `--export-game`: a saved place, exported with what it says about itself.
/// `platforms` is one name, several with commas, or `all`.
pub fn export_file(place: &Path, parent: &Path, platforms: Option<&str>, zip: bool) -> Result<Vec<PathBuf>, String> {
    let platforms = match platforms {
        None => vec![Platform::here()],
        Some(all) if all.eq_ignore_ascii_case("all") => Platform::ALL.to_vec(),
        Some(names) => names
            .split(',')
            .map(|name| {
                let found = Platform::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim()));
                found.ok_or_else(|| format!("no platform {name:?}: Windows, macOS, Linux or all"))
            })
            .collect::<Result<_, _>>()?,
    };
    let doc = Document::open(place)?;
    let info = GameInfo::of(&doc);
    let mut templates = Vec::new();
    for p in platforms {
        let name = p.name();
        let template = Template::find(p).ok_or_else(|| {
            format!("needs Renge Engine for {name}: renge-engine --add-player {name} FILE, with its .zip or .tar.gz")
        })?;
        templates.push((p, template));
    }
    for note in notes(&doc, &info, &templates, zip) {
        eprintln!("note: {note}");
    }
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    export_all(&Job { info, place: doc, graphics: Default::default() }, &templates, parent, zip)
}

/// `--add-player`: the player for another system, out of its download.
pub fn add_player(platform: &str, file: &Path) -> Result<(), String> {
    let platform = Platform::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(platform));
    players::add(file, platform.ok_or("which one: Windows, macOS or Linux")?)
}

/// One export for each platform. Several go into a folder each, as two of
/// them have the same name.
fn export_all(job: &Job, templates: &[(Platform, Template)], parent: &Path, zip: bool) -> Result<Vec<PathBuf>, String> {
    let mut made = Vec::new();
    for (platform, template) in templates {
        let name = platform.name();
        let failed = |e: String| if templates.len() > 1 { format!("{name}: {e}") } else { e };
        let dir = if templates.len() > 1 { parent.join(name) } else { parent.to_path_buf() };
        std::fs::create_dir_all(&dir).map_err(|e| failed(format!("{}: {e}", dir.display())))?;
        let folder = export(job, *platform, template, &dir).map_err(failed)?;
        if zip {
            made.push(zip_export(job, *platform, &folder, parent).map_err(failed)?);
        } else {
            made.push(folder);
        }
    }
    Ok(made)
}

/// The export as one file to send or upload.
fn zip_export(job: &Job, platform: Platform, folder: &Path, parent: &Path) -> Result<PathBuf, String> {
    let title = paths::file_name(&job.info.title);
    let file = parent.join(format!("{title}-{}.zip", platform.name()));
    if file.exists() && ![PACK_DIR, OLD_DATA].iter().any(|dir| players::zip_has(&file, &format!("{dir}/{LICENSE_FILE}"))) {
        return Err(format!("{} already exists and isn't an exported game", file.display()));
    }
    let part = parent.join(format!(".renge-export-{}.zip", std::process::id()));
    let made = players::zip(folder, &part, &[&title, platform.steam_library(), platform.sound_library()])
        .and_then(|()| std::fs::rename(&part, &file).map_err(|e| in_use(&file, e)));
    let _ = std::fs::remove_file(&part);
    made.map(|()| file)
}

/// Where the export goes in `parent`.
fn target(info: &GameInfo, platform: Platform, parent: &Path) -> PathBuf {
    let name = paths::file_name(&info.title);
    parent.join(if platform == Platform::MacOs { format!("{name}.app") } else { name })
}

fn data_dir(target: &Path, platform: Platform) -> PathBuf {
    if platform == Platform::MacOs {
        target.join("Contents/Resources").join(PACK_DIR)
    } else {
        target.join(PACK_DIR)
    }
}

/// Whether an earlier export is here, which a new one replaces.
fn is_export(target: &Path, platform: Platform) -> bool {
    let data = data_dir(target, platform);
    let old = data.with_file_name(OLD_DATA);
    game_pack::is_pack(&data.join(GAME_FILE)) || (old.join("game.json").is_file() && old.join(LICENSE_FILE).is_file())
}

/// Writes the game into `parent`, over an earlier export of it.
fn export(job: &Job, platform: Platform, template: &Template, parent: &Path) -> Result<PathBuf, String> {
    let target = target(&job.info, platform, parent);
    let exists = target.symlink_metadata().is_ok();
    if exists && !is_export(&target, platform) {
        return Err(format!("{} already exists and isn't an exported game", target.display()));
    }
    // Made beside it and moved over at the end, so a failure leaves the
    // earlier export alone.
    let making = parent.join(format!(".renge-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    let made = making.join(target.file_name().unwrap_or_default());
    let result = write(job, platform, template, &made).and_then(|()| {
        if exists {
            std::fs::rename(&target, making.join("old")).map_err(|e| in_use(&target, e))?;
        }
        std::fs::rename(&made, &target).map_err(|e| in_use(&target, e))
    });
    let _ = std::fs::remove_dir_all(&making);
    result.map(|()| target)
}

fn in_use(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}. Close the game if it is running", path.display())
}

fn write(job: &Job, platform: Platform, template: &Template, target: &Path) -> Result<(), String> {
    let mac = platform == Platform::MacOs;
    let programs = if mac { target.join("Contents/MacOS") } else { target.to_path_buf() };
    let resources = if mac { target.join("Contents/Resources") } else { target.to_path_buf() };
    let data = data_dir(target, platform);
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    for dir in [&programs, &data] {
        std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    }
    let name = paths::file_name(&job.info.title);
    let program = programs.join(if platform == Platform::Windows { format!("{name}.exe") } else { name.clone() });
    players::copy_program(&template.program, &program)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).map_err(|e| failed(&program, e))?;
    }
    // (the program links to it, so it comes along with Steam off too)
    if let Some(steam) = &template.steam {
        players::copy(steam, &programs.join(platform.steam_library()))?;
    }
    if let Some(sound) = &template.sound {
        players::copy(sound, &programs.join(platform.sound_library()))?;
        std::fs::write(data.join(SOUND_LICENSE_FILE), SOUND_LICENSE).map_err(|e| failed(&data, e))?;
    }
    engine_files(&data.join(ENGINE_FILE))?;
    std::fs::write(data.join(LICENSE_FILE), ENGINE_LICENSE).map_err(|e| failed(&data, e))?;
    let mut pack = Pack {
        info: job.info.clone(),
        graphics: job.graphics.clone(),
        place: job.place.clone_for_play(job.place.title.clone()).encode_all(false)?,
        icon: None,
    };
    if !job.info.icon.is_empty() {
        let icon = image::open(&job.info.icon).map_err(|e| format!("Icon {}: {e}", job.info.icon))?;
        let square = |size: u32| {
            let mut png = std::io::Cursor::new(Vec::new());
            let small = icon.resize_to_fill(size, size, image::imageops::FilterType::Lanczos3);
            small.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
            Ok::<_, String>(png.into_inner())
        };
        pack.icon = Some(square(256)?);
        if mac {
            let sizes = [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)];
            let mut pictures = Vec::new();
            for (kind, size) in sizes {
                pictures.push((kind, square(size)?));
            }
            std::fs::write(resources.join("icon.icns"), icns(&pictures)).map_err(|e| failed(&resources, e))?;
        }
    }
    pack.write(&data)?;
    if mac {
        let plist = target.join("Contents/Info.plist");
        std::fs::write(&plist, info_plist(&job.info, &name)).map_err(|e| failed(&plist, e))?;
        if cfg!(target_os = "macos") {
            sign(target)?;
        }
    }
    Ok(())
}

/// The pictures of the built-in materials. (All of them: a script can pick any.)
fn engine_files(to: &Path) -> Result<(), String> {
    let list = paths::resource("materials/sources.txt");
    let from = list.parent().unwrap_or(Path::new("materials"));
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(&list).map_err(|e| failed(&list, e))?;
    let mut pack = game_pack::Writer::create(to)?;
    for key in text.lines().filter_map(|l| l.split(' ').next()) {
        for map in ["color.jpg", "normal.jpg", "mask.jpg", "mix.jpg"] {
            let file = from.join(key).join(map);
            pack.add(&format!("materials/{key}/{map}"), &std::fs::read(&file).map_err(|e| failed(&file, e))?)?;
        }
    }
    pack.finish()
}

/// An ad-hoc signature: Apple Silicon runs nothing without one.
fn sign(app: &Path) -> Result<(), String> {
    let out = Command::new("codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(app)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("codesign: {e}"))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(format!("codesign: {}", String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// An Apple icon file holding PNGs.
fn icns(pictures: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, png) in pictures {
        body.extend_from_slice(*kind);
        body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(png);
    }
    let mut file = b"icns".to_vec();
    file.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    file.extend_from_slice(&body);
    file
}

fn info_plist(info: &GameInfo, program: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let id = |s: &str, or: &str| {
        let id: String = s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        if id.is_empty() { or.to_string() } else { id }
    };
    // (Apple wants numbers here)
    let version: String = info.version.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let version = if version.trim_matches('.').is_empty() { "1.0.0" } else { version.trim_matches('.') };
    let icon = if info.icon.is_empty() { "" } else { "\t<key>CFBundleIconFile</key>\n\t<string>icon</string>\n" };
    let (title, program) = (esc(&info.title), esc(program));
    let bundle = format!("com.{}.{}", id(&info.author, "game"), id(&info.title, "game"));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>{title}</string>
	<key>CFBundleDisplayName</key>
	<string>{title}</string>
	<key>CFBundleExecutable</key>
	<string>{program}</string>
	<key>CFBundleIdentifier</key>
	<string>{bundle}</string>
{icon}	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>{version}</string>
	<key>CFBundleVersion</key>
	<string>{version}</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.games</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSMicrophoneUsageDescription</key>
	<string>Voice chat uses the microphone while you have it turned on.</string>
</dict>
</plist>
"#
    )
}

const ENGINE_LICENSE: &str = "\
This game runs on Renge Engine, a modified version of rustudio. Both are free
software under the GNU General Public License, version 3 (GPL-3.0-only):
https://www.gnu.org/licenses/gpl-3.0.html

Whoever gives you this game must also offer you the engine's source code. The
engine comes with no warranty.
";

/// What the maker should know before exporting this.
fn notes(doc: &Document, info: &GameInfo, templates: &[(Platform, Template)], zip: bool) -> Vec<String> {
    let mut notes = Vec::new();
    let missing: Vec<u64> = assets::collect_document_asset_refs(doc)
        .into_iter()
        .map(|a| a.id)
        .filter(|id| stand_ins::bytes(*id).is_none())
        .collect();
    if !missing.is_empty() {
        let ids = missing.iter().take(3).map(u64::to_string).collect::<Vec<_>>().join(", ");
        let more = if missing.len() > 3 { ", …" } else { "" };
        notes.push(format!(
            "{} asset{} in this place live on Classic and won't be in the game ({ids}{more}). Import your own files instead.",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" },
        ));
    }
    if !info.main_menu.is_empty() && info.main_menu != NO_MENU && info.menu_gui(doc).is_none() {
        notes.push(format!("DefaultUI has no ScreenGui named {}, so the built-in menu will show.", info.main_menu));
    }
    if info.steam && info.steam_app == STEAM_TEST_APP {
        notes.push("App ID 480 is Valve's test app, for trying things out. Use your own game's to release it.".into());
    }
    for (platform, template) in templates {
        if let Some(chips) = template.chips() {
            notes.push(format!("The {} version is for {chips} computers.", platform.name()));
        }
    }
    let platforms: Vec<_> = templates.iter().map(|t| t.0).collect();
    if platforms.contains(&Platform::MacOs) {
        notes.push(if cfg!(target_os = "macos") {
            "The Mac app isn't notarized by Apple. People who download it outside Steam have to allow it in System Settings.".into()
        } else {
            "Macs block this app when it is downloaded outside Steam, until you sign it on a Mac: codesign --force --deep --sign - Game.app".into()
        });
    }
    if cfg!(windows) && !zip && platforms.iter().any(|p| *p != Platform::Windows) {
        notes.push("Give Mac and Linux players the .zip: a folder made on Windows doesn't say what may be run.".into());
    }
    notes
}

/// What the window was busy with.
enum Done {
    Exported(Vec<PathBuf>),
    Added(Platform),
}

pub struct ExportUi {
    pub open: bool,
    /// The place these are for, and its settings as last read or saved.
    doc: u64,
    synced: GameInfo,
    draft: GameInfo,
    platforms: Vec<Platform>,
    /// Looked up when the window opens and when one is added.
    templates: Vec<(Platform, Option<Template>)>,
    zip: bool,
    graphics: bool,
    /// `notes`, for a revision of the place.
    notes: Option<(u64, u64, GameInfo, Vec<Platform>, bool, Vec<String>)>,
    working: Option<Receiver<Result<Done, String>>>,
    done: Option<Result<Done, String>>,
}

impl Default for ExportUi {
    fn default() -> Self {
        Self {
            open: false,
            doc: 0,
            synced: GameInfo::default(),
            draft: GameInfo::default(),
            platforms: vec![Platform::here()],
            templates: Vec::new(),
            // (a folder made on Windows can't say what may be run)
            zip: cfg!(windows),
            graphics: true,
            notes: None,
            working: None,
            done: None,
        }
    }
}

impl ExportUi {
    fn find_templates(&mut self) {
        self.templates = Platform::ALL.map(|p| (p, Template::find(p))).into();
        self.notes = None;
    }

    fn work(&mut self, f: impl FnOnce() -> Result<Done, String> + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || drop(tx.send(f())));
        self.working = Some(rx);
        self.done = None;
    }

    /// The chosen platforms that can be exported for.
    fn chosen(&self) -> Vec<(Platform, Template)> {
        let chosen = self.templates.iter().filter(|(p, _)| self.platforms.contains(p));
        chosen.filter_map(|(p, t)| Some((*p, t.clone()?))).collect()
    }
}

impl Editor {
    pub(crate) fn open_export_game(&mut self) {
        self.export.open = true;
        self.export.done = None;
        self.export.find_templates();
    }

    /// The place as it would be saved now.
    fn place_to_run(&mut self) -> Document {
        self.flush_camera_state();
        let doc = self.game.play_saved_doc().unwrap_or(&self.game.doc);
        doc.clone_for_play(doc.title.clone())
    }

    /// Export Game > Test: the main menu and game in a player window.
    pub(crate) fn test_main_menu(&mut self) {
        let mut place = self.place_to_run();
        let file = std::env::temp_dir().join(format!("renge-game-{}-{}.renge", std::process::id(), self.game.doc.id));
        let started = place.save_to(&file).and_then(|()| {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            Command::new(exe).arg("--main-menu").arg(&file).stdin(Stdio::null()).spawn().map_err(|e| e.to_string())
        });
        match started {
            Ok(mut child) => drop(std::thread::spawn(move || {
                let _ = child.wait();
                let _ = std::fs::remove_file(file);
            })),
            Err(e) => {
                let _ = std::fs::remove_file(file);
                self.error(format!("Test: {e}"));
            }
        }
    }

    pub(crate) fn export_icon_picked(&mut self, path: &Path) {
        self.export.draft.icon = path.display().to_string();
    }

    /// The folder for the export was picked.
    pub(crate) fn export_game_to(&mut self, parent: PathBuf) {
        let (templates, zip) = (self.export.chosen(), self.export.zip);
        let job = Job {
            info: self.export.draft.clone(),
            place: self.place_to_run(),
            graphics: if self.export.graphics { renge_settings::chosen_graphics() } else { Default::default() },
        };
        self.export.work(move || export_all(&job, &templates, &parent, zip).map(Done::Exported));
    }

    /// A download of Renge Engine for another system was picked.
    pub(crate) fn export_player_picked(&mut self, platform: Platform, file: PathBuf) {
        self.export.work(move || players::add(&file, platform).map(|()| Done::Added(platform)));
    }

    fn export_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.export.working else { return };
        match rx.try_recv() {
            Ok(result) => {
                match &result {
                    Ok(Done::Exported(made)) => made.iter().for_each(|p| self.info(format!("Exported {}", p.display()))),
                    Ok(Done::Added(_)) => self.export.find_templates(),
                    Err(e) => self.error(format!("Export: {e}")),
                }
                self.export.working = None;
                self.export.done = Some(result);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.export.working = None;
                self.export.done = Some(Err("The export stopped unexpectedly".into()));
            }
        }
    }

    /// Keeps the window and the place's settings the same: what was typed
    /// goes to the place, and an undo or another place comes back here.
    fn export_sync(&mut self, ctx: &egui::Context) {
        let on_place = GameInfo::of(&self.game.doc);
        let ui = &mut self.export;
        if ui.doc != self.game.doc.id || on_place != ui.synced {
            (ui.doc, ui.draft, ui.synced) = (self.game.doc.id, on_place.clone(), on_place);
            ui.done = None;
        } else if ui.draft != ui.synced && ctx.memory(|m| m.focused().is_none()) && self.game.play.is_none() {
            ui.draft.save(&mut self.game.doc);
            ui.synced = GameInfo::of(&self.game.doc);
            ui.draft = ui.synced.clone();
        }
    }

    pub(crate) fn export_window(&mut self, ctx: &egui::Context) {
        self.export_poll(ctx);
        if !self.export.open || self.start.visible {
            return;
        }
        self.export_sync(ctx);
        let revision = (self.game.doc.id, self.game.doc.place_revision);
        let fresh = self.export.notes.as_ref().is_some_and(|(id, rev, info, platforms, zip, _)| {
            (*id, *rev) == revision && *info == self.export.draft && *platforms == self.export.platforms && *zip == self.export.zip
        });
        if !fresh {
            let (info, platforms, zip) = (self.export.draft.clone(), self.export.platforms.clone(), self.export.zip);
            let notes = notes(&self.game.doc, &info, &self.export.chosen(), zip);
            self.export.notes = Some((revision.0, revision.1, info, platforms, zip, notes));
        }
        let menus: Vec<String> = {
            let d = &self.game.doc;
            let gui = d.find_child(d.dom.root_ref(), "StarterGui").and_then(|r| d.dom.get_by_ref(r));
            let children = gui.map(|g| g.children().to_vec()).unwrap_or_default();
            let guis = children.into_iter().filter_map(|c| d.dom.get_by_ref(c)).filter(|i| i.class == "ScreenGui");
            guis.map(|i| i.name.clone()).collect()
        };
        let missing: Vec<Platform> =
            self.export.templates.iter().filter(|(p, t)| t.is_none() && self.export.platforms.contains(p)).map(|t| t.0).collect();
        let playing = self.game.play.is_some();
        let busy = self.export.working.is_some() || self.dialogs.busy();
        let mut open = true;
        let mut act = "";
        let mut add = None;
        let size = egui::vec2(460.0, 560.0);
        egui::Window::new("Export Game")
            .id(egui::Id::new("export_game_window"))
            .open(&mut open)
            .collapsible(false)
            .default_size(size)
            .default_pos(ctx.content_rect().center() - size * 0.5)
            .show(ctx, |ui| {
                let e = &mut self.export;
                ui.add_enabled_ui(!playing, |ui| {
                    egui::Grid::new("export_game_grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        let text = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str| {
                            let label = ui.label(label);
                            ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(290.0)).labelled_by(label.id);
                            ui.end_row();
                        };
                        text(ui, "Title", &mut e.draft.title, "My Game");
                        text(ui, "Subtitle", &mut e.draft.subtitle, "Shown under the title");
                        text(ui, "Made by", &mut e.draft.author, "You or your studio");
                        text(ui, "Version", &mut e.draft.version, "1.0.0");
                        ui.label("Icon");
                        ui.horizontal(|ui| {
                            if ui.button("Choose Picture…").clicked() {
                                act = "icon";
                            }
                            if !e.draft.icon.is_empty() {
                                let name = Path::new(&e.draft.icon).file_name().unwrap_or_default().to_string_lossy();
                                ui.label(name).on_hover_text(&e.draft.icon);
                                if ui.button("Remove").clicked() {
                                    e.draft.icon.clear();
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Main menu");
                        let shown = match e.draft.main_menu.as_str() {
                            "" => "Built-in",
                            NO_MENU => "None: start playing",
                            name => name,
                        };
                        egui::ComboBox::from_id_salt("export_menu").selected_text(shown).width(200.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut e.draft.main_menu, String::new(), "Built-in");
                            for name in &menus {
                                ui.selectable_value(&mut e.draft.main_menu, name.clone(), name);
                            }
                            ui.selectable_value(&mut e.draft.main_menu, NO_MENU.into(), "None: start playing");
                        }).response.on_hover_text(
                            "To make your own, add a ScreenGui to StarterGui and pick it here. \
                             Buttons named Play, Host, Join, Settings and Quit work by themselves.",
                        );
                        ui.end_row();
                        ui.label("Steam");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut e.draft.steam, "Use Steam");
                            ui.add_enabled_ui(e.draft.steam, |ui| {
                                ui.label("App ID");
                                ui.add(egui::DragValue::new(&mut e.draft.steam_app).range(1..=u32::MAX).speed(0.0));
                            });
                        });
                        ui.end_row();
                        ui.label("");
                        ui.add_enabled(e.draft.steam, egui::Checkbox::new(&mut e.draft.multiplayer, "Friends can play together"));
                        ui.end_row();
                        ui.label("Graphics");
                        ui.checkbox(&mut e.graphics, "Start with my graphics settings").on_hover_text(
                            "The Performance options of this editor. Players can change them in the game's settings.",
                        );
                        ui.end_row();
                        ui.label("Export for");
                        ui.horizontal(|ui| {
                            for p in Platform::ALL {
                                let mut on = e.platforms.contains(&p);
                                if ui.checkbox(&mut on, p.name()).changed() {
                                    e.platforms.retain(|q| *q != p);
                                    if on {
                                        e.platforms.push(p);
                                    }
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut e.zip, "Make a .zip of each").on_hover_text(
                            "One file to send or upload. Keep it on when you export for macOS or Linux on Windows.",
                        );
                        ui.end_row();
                    });
                });
                ui.add_space(6.0);
                let dim = |ui: &mut egui::Ui, text: &str| ui.label(RichText::new(text).size(12.0).color(theme::text_dim()));
                for note in e.notes.iter().flat_map(|n| &n.5) {
                    dim(ui, note);
                }
                for p in &missing {
                    let name = p.name();
                    ui.colored_label(theme::warn(), format!("Exporting for {name} needs Renge Engine for {name}, once."));
                    dim(ui, "Choose its .zip or .tar.gz, of this same version. It doesn't have to be unpacked.");
                    if ui.add_enabled(!busy, egui::Button::new(format!("Add {name}…"))).clicked() {
                        add = Some(*p);
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let ready = missing.is_empty() && !e.platforms.is_empty() && !busy && !e.draft.title.trim().is_empty();
                    if ui.add_enabled(ready, egui::Button::new(RichText::new("Export…").strong())).clicked() {
                        act = "export";
                    }
                    if ui.button("Test Game").on_hover_text("Opens the main menu and the game as players will see them.").clicked() {
                        act = "test";
                    }
                    if e.working.is_some() {
                        ui.spinner();
                        ui.label("Working…");
                    }
                });
                match &e.done {
                    Some(Ok(Done::Added(p))) => drop(ui.colored_label(theme::success(), format!("Added {}.", p.name()))),
                    Some(Ok(Done::Exported(made))) => {
                        ui.horizontal(|ui| {
                            ui.colored_label(theme::success(), "Exported.");
                            if ui.button("Show").on_hover_text(made.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")).clicked() {
                                act = "show";
                            }
                        });
                    }
                    Some(Err(why)) => drop(ui.colored_label(theme::error(), why)),
                    None => {}
                }
            });
        if !matches!(act, "" | "show") && !playing {
            // (a field still being typed in)
            self.export.draft.save(&mut self.game.doc);
            self.export.synced = GameInfo::of(&self.game.doc);
        }
        match act {
            "icon" => {
                let d = rfd::AsyncFileDialog::new().set_title("Icon").add_filter("Images", &["png", "jpg", "jpeg"]);
                self.dialogs.start(Purpose::ExportIcon, d, Kind::PickFile);
            }
            "export" => {
                let d = rfd::AsyncFileDialog::new().set_title("Export the game into");
                self.dialogs.start(Purpose::ExportGame, d, Kind::PickFolder);
            }
            "test" => self.test_main_menu(),
            "show" => {
                if let Some(Ok(Done::Exported(made))) = &self.export.done {
                    // (several without a .zip are in a folder each)
                    let first = made.first().map(PathBuf::as_path);
                    let shown = if made.len() > 1 && !self.export.zip { first.and_then(Path::parent) } else { first };
                    shown.into_iter().for_each(show_in_files);
                }
            }
            _ => {}
        }
        if let Some(p) = add {
            let d = rfd::AsyncFileDialog::new().set_title(format!("Renge Engine for {}", p.name()));
            self.dialogs.start(Purpose::ExportPlayer(p), d, Kind::PickFile);
        }
        self.export.open = open;
    }
}

/// Shows a file or folder in the system's file manager.
pub(crate) fn show_in_files(path: &Path) {
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        c
    } else if cfg!(windows) {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    if let Ok(mut child) = c.stdin(Stdio::null()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("renge-export-test-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn job(dir: &Dir, platform: Platform) -> (Job, Template) {
        let template = dir.0.join("template");
        std::fs::create_dir_all(&template).unwrap();
        std::fs::write(template.join(platform.programs()[0]), game_pack::KEY).unwrap();
        std::fs::write(template.join(platform.steam_library()), "steam").unwrap();
        std::fs::write(template.join(platform.sound_library()), "sound").unwrap();
        let icon = dir.0.join("icon.png");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 60, 40, 255])).save(&icon).unwrap();
        let mut graphics = serde_json::Map::new();
        graphics.insert("shadows".into(), "low".into());
        let job = Job {
            info: GameInfo { title: "Rocks & Co: 2".into(), icon: icon.display().to_string(), ..Default::default() },
            place: Document::new_place(),
            graphics,
        };
        (job, Template::in_folder(&template, platform).unwrap())
    }

    #[test]
    fn an_export_has_the_game_and_everything_it_runs_on() {
        let dir = Dir::new("windows");
        let (job, template) = job(&dir, Platform::Windows);
        let made = export(&job, Platform::Windows, &template, &dir.0).unwrap();
        assert_eq!(made, dir.0.join("Rocks & Co 2"));
        let data = ["Data/Game.pak", "Data/Engine.pak", "Data/ENGINE-LICENSE.txt", "Data/STEAM-AUDIO-LICENSE.txt"];
        for file in ["Rocks & Co 2.exe", "steam_api64.dll", "phonon.dll"].into_iter().chain(data) {
            assert!(made.join(file).is_file(), "{file}");
        }
        let pack = Pack::read(&made.join(PACK_DIR)).unwrap();
        assert_eq!(pack.info.title, "Rocks & Co: 2");
        assert_eq!(pack.graphics["shadows"], "low");
        assert!(Document::from_place_bytes(&pack.place, "Rocks".into()).unwrap().workspace().is_some());
        assert!(pack.icon.is_some());
        let engine = game_pack::Reader::open(&made.join("Data/Engine.pak")).unwrap();
        assert!(["color", "mix"].iter().all(|map| engine.read(&format!("materials/brick/{map}.jpg")).unwrap().is_ok()));
        let mut all: Vec<_> = std::fs::read_dir(&made).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        assert_eq!(all, ["Data", "Rocks & Co 2.exe", "phonon.dll", "steam_api64.dll"], "nothing lies open");
        // (again, over the first)
        std::fs::write(made.join("old.txt"), "old").unwrap();
        export(&job, Platform::Windows, &template, &dir.0).unwrap();
        assert!(!made.join("old.txt").exists());
    }

    #[test]
    fn several_platforms_are_exported_together() {
        let dir = Dir::new("several");
        let both = [Platform::Windows, Platform::Linux].map(|p| (p, job(&dir, p).1));
        let job = job(&dir, Platform::Linux).0;
        let made = export_all(&job, &both, &dir.0, false).unwrap();
        assert_eq!(made, [dir.0.join("Windows/Rocks & Co 2"), dir.0.join("Linux/Rocks & Co 2")]);
        assert!(made[0].join("Rocks & Co 2.exe").is_file() && made[1].join("Rocks & Co 2").is_file());
        assert!(made.iter().all(|m| m.join("Data/Engine.pak").is_file()));
        // (twice: a .zip of it is replaced, another one isn't)
        for _ in 0..2 {
            let zips = export_all(&job, &both, &dir.0, true).unwrap();
            assert_eq!(zips[1], dir.0.join("Rocks & Co 2-Linux.zip"));
            assert!(players::zip_has(&zips[1], "Rocks & Co 2/Data/Game.pak"));
        }
        std::fs::write(dir.0.join("Rocks & Co 2-Linux.zip"), "mine").unwrap();
        assert!(export_all(&job, &both, &dir.0, true).unwrap_err().starts_with("Linux: "));
        assert_eq!(std::fs::read(dir.0.join("Rocks & Co 2-Linux.zip")).unwrap(), b"mine");
    }

    #[test]
    fn an_older_program_is_not_given_files_it_cannot_read() {
        let dir = Dir::new("older");
        let (job, template) = job(&dir, Platform::Linux);
        std::fs::write(&template.program, "program").unwrap();
        assert!(export(&job, Platform::Linux, &template, &dir.0).unwrap_err().contains("older"));
        assert!(!dir.0.join("Rocks & Co 2").exists());
    }

    #[test]
    fn an_export_with_loose_files_is_replaced() {
        let dir = Dir::new("loose");
        let (job, template) = job(&dir, Platform::Linux);
        let old = dir.0.join("Rocks & Co 2/game");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("game.json"), "{}").unwrap();
        assert!(export(&job, Platform::Linux, &template, &dir.0).is_err(), "not surely an export");
        std::fs::write(old.join(LICENSE_FILE), "").unwrap();
        export(&job, Platform::Linux, &template, &dir.0).unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn an_export_leaves_other_folders_alone() {
        let dir = Dir::new("taken");
        let taken = dir.0.join("Rocks & Co 2");
        std::fs::create_dir_all(&taken).unwrap();
        std::fs::write(taken.join("holiday.jpg"), "mine").unwrap();
        let (job, template) = job(&dir, Platform::Linux);
        assert!(export(&job, Platform::Linux, &template, &dir.0).is_err());
        assert!(taken.join("holiday.jpg").is_file());
        assert!(std::fs::read_dir(&dir.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
    }

    #[test]
    fn a_mac_app_is_described_in_apples_terms() {
        let info = GameInfo { title: "Rocks & <Co>".into(), version: "2.1-beta".into(), ..Default::default() };
        let plist = info_plist(&info, "Rocks & Co");
        assert!(plist.contains("<string>Rocks &amp; &lt;Co&gt;</string>"));
        assert!(plist.contains("<string>2.1</string>") && plist.contains("<string>com.game.rocksco</string>"));
        assert!(!plist.contains("CFBundleIconFile"));
        assert!(plist.contains("<key>NSMicrophoneUsageDescription</key>"), "macOS ends a program that opens the microphone without it");
        let file = icns(&[(b"ic07", vec![1, 2, 3])]);
        assert_eq!(file, [&b"icns"[..], &[0, 0, 0, 19], b"ic07", &[0, 0, 0, 11, 1, 2, 3]].concat());
    }

    #[test]
    fn notes_name_what_would_be_missing() {
        let mut doc = Document::new_place();
        let info = GameInfo { main_menu: "Gone".into(), ..Default::default() };
        let count = notes(&doc, &info, &[], false).len();
        assert_eq!(count, 2, "the menu and the test app");
        let ws = doc.workspace().unwrap();
        let sound = rbx_dom_weak::InstanceBuilder::new("Decal")
            .with_property("Texture", rbx_dom_weak::types::ContentId::from("rbxassetid://987654321"));
        doc.insert(ws, sound);
        let notes = notes(&doc, &info, &[], false);
        assert!(notes[0].contains("987654321"), "{notes:?}");
    }
}
