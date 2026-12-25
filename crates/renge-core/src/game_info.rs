//! What a game is called and how it starts: its title, version, Steam app
//! and main menu. A place keeps these as attributes of StarterGui, so they
//! travel with the file and scripts can read them. An exported game
//! (docs/EXPORT.md) carries them in `Data/Game.pak` with its place.

use std::path::{Path, PathBuf};

use rbx_dom_weak::types::{Attributes, Ref, Variant};
use serde::{Deserialize, Serialize};

use crate::doc::Document;
use crate::game_pack::{Reader, Writer};

/// Valve's public test app, for games without an app ID of their own yet.
pub const STEAM_TEST_APP: u32 = 480;
/// `GameInfo::main_menu` for a game that starts without one.
pub const NO_MENU: &str = "none";
/// The folder an exported game keeps its data in, and the packs there.
pub const PACK_DIR: &str = "Data";
pub const GAME_FILE: &str = "Game.pak";
pub const ENGINE_FILE: &str = "Engine.pak";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameInfo {
    pub title: String,
    pub subtitle: String,
    pub version: String,
    pub author: String,
    pub steam_app: u32,
    /// Starts Steam with the game: its overlay, invites and multiplayer.
    pub steam: bool,
    /// Offers Host Game and Join Game.
    pub multiplayer: bool,
    /// A ScreenGui of StarterGui shown as the main menu; empty for the
    /// built-in one, [`NO_MENU`] to start playing at once.
    pub main_menu: String,
    /// A picture on this computer (PNG or JPEG) for the exported app's icon.
    #[serde(skip)]
    pub icon: String,
}

impl Default for GameInfo {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            version: "1.0.0".into(),
            author: String::new(),
            steam_app: STEAM_TEST_APP,
            steam: true,
            multiplayer: true,
            main_menu: String::new(),
            icon: String::new(),
        }
    }
}

fn starter_gui(doc: &Document) -> Option<Ref> {
    doc.find_child(doc.dom.root_ref(), "StarterGui")
}

fn attributes(doc: &Document) -> Attributes {
    match starter_gui(doc).and_then(|sg| doc.prop(sg, "Attributes")) {
        Some(Variant::Attributes(a)) => a,
        _ => Attributes::new(),
    }
}

impl GameInfo {
    /// The open place's, with its file name for a title when it has none.
    pub fn of(doc: &Document) -> Self {
        let a = attributes(doc);
        let text = |name: &str| match a.get(name) {
            Some(Variant::String(s)) => Some(s.clone()),
            Some(Variant::BinaryString(b)) => String::from_utf8(b.clone().into_vec()).ok(),
            _ => None,
        };
        let on = |name: &str, default| match a.get(name) {
            Some(Variant::Bool(b)) => *b,
            _ => default,
        };
        let d = Self::default();
        Self {
            title: text("GameTitle").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
                let name = doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
                name.unwrap_or_else(|| "My Game".into())
            }),
            subtitle: text("GameSubtitle").unwrap_or_default(),
            version: text("GameVersion").filter(|v| !v.is_empty()).unwrap_or(d.version),
            author: text("GameAuthor").unwrap_or_default(),
            steam_app: match a.get("SteamAppId") {
                Some(Variant::Float64(n)) if *n >= 1.0 && *n <= f64::from(u32::MAX) => *n as u32,
                _ => d.steam_app,
            },
            steam: on("UseSteam", d.steam),
            multiplayer: on("Multiplayer", d.multiplayer),
            main_menu: text("MainMenu").unwrap_or_default(),
            icon: text("GameIcon").unwrap_or_default(),
        }
    }

    /// Puts these on the place, as one undo step.
    pub fn save(&self, doc: &mut Document) {
        if *self == Self::of(doc) {
            return;
        }
        let Some(sg) = starter_gui(doc) else { return };
        let mut a = attributes(doc);
        let d = Self::default();
        let texts = [
            ("GameTitle", &self.title, ""),
            ("GameSubtitle", &self.subtitle, ""),
            ("GameVersion", &self.version, &d.version),
            ("GameAuthor", &self.author, ""),
            ("MainMenu", &self.main_menu, ""),
            ("GameIcon", &self.icon, ""),
        ];
        for (name, value, default) in texts {
            put(&mut a, name, (value != default).then(|| Variant::String(value.clone())));
        }
        put(&mut a, "SteamAppId", (self.steam_app != d.steam_app).then(|| Variant::Float64(self.steam_app.into())));
        put(&mut a, "UseSteam", (self.steam != d.steam).then_some(Variant::Bool(self.steam)));
        put(&mut a, "Multiplayer", (self.multiplayer != d.multiplayer).then_some(Variant::Bool(self.multiplayer)));
        doc.set_props("Game Settings", vec![(sg, rbx_dom_weak::ustr("Attributes"), Variant::Attributes(a))], None);
    }

    /// The ScreenGui this place uses for its main menu.
    pub fn menu_gui(&self, doc: &Document) -> Option<Ref> {
        if self.main_menu.is_empty() || self.main_menu == NO_MENU {
            return None;
        }
        let sg = starter_gui(doc)?;
        doc.dom.get_by_ref(sg)?.children().iter().copied().find(|c| {
            doc.dom.get_by_ref(*c).is_some_and(|i| i.class == "ScreenGui" && i.name == self.main_menu)
        })
    }
}

fn put(a: &mut Attributes, name: &str, value: Option<Variant>) {
    match value {
        Some(v) => drop(a.insert(name.into(), v)),
        None => drop(a.remove(name)),
    }
}

/// An exported game's own files, in one closed file (game_pack.rs).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Pack {
    #[serde(flatten)]
    pub info: GameInfo,
    /// The Performance options the game starts with, until its player
    /// changes them.
    #[serde(default)]
    pub graphics: serde_json::Map<String, serde_json::Value>,
    /// The place, as a .renge file holds it.
    #[serde(skip)]
    pub place: Vec<u8>,
    /// The window's icon, a PNG.
    #[serde(skip)]
    pub icon: Option<Vec<u8>>,
}

const INFO: &str = "game.json";
const PLACE: &str = "game.renge";
const ICON: &str = "icon.png";

impl Pack {
    pub fn read(dir: &Path) -> Result<Self, String> {
        let file = dir.join(GAME_FILE);
        let pack = Reader::open(&file)?;
        let part = |name: &str| pack.read(name).unwrap_or_else(|| Err(format!("{}: no {name}", file.display())));
        let mut game: Self = serde_json::from_slice(&part(INFO)?).map_err(|e| format!("{}: {e}", file.display()))?;
        game.place = part(PLACE)?;
        game.icon = pack.read(ICON).transpose()?;
        Ok(game)
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let mut pack = Writer::create(&dir.join(GAME_FILE))?;
        pack.add(INFO, &serde_json::to_vec(self).map_err(|e| e.to_string())?)?;
        pack.add(PLACE, &self.place)?;
        if let Some(icon) = &self.icon {
            pack.add(ICON, icon)?;
        }
        pack.finish()
    }

    /// The data folder of the game shipped with this program: beside it, or
    /// in a macOS app's Resources.
    fn folder() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        [dir.join(PACK_DIR), dir.join("../Resources").join(PACK_DIR)].into_iter().find(|d| d.join(GAME_FILE).is_file())
    }

    pub fn is_beside_program() -> bool {
        Self::folder().is_some()
    }

    /// The game shipped with this program. The engine's files are read from
    /// its pack from then on.
    pub fn beside_program() -> Option<Result<Self, String>> {
        let dir = Self::folder()?;
        Some(Self::read(&dir).and_then(|game| {
            crate::game_pack::use_engine(Reader::open(&dir.join(ENGINE_FILE))?);
            Ok(game)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("renge-game-info-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn info_is_kept_on_the_place_and_undoes_at_once() {
        let mut doc = Document::new_place();
        let before = GameInfo::of(&doc);
        assert_eq!((before.title.as_str(), before.steam_app), ("My Game", STEAM_TEST_APP));
        let info = GameInfo {
            title: "Rocks".into(),
            steam_app: 4_000_000_000,
            multiplayer: false,
            main_menu: "Title".into(),
            ..before.clone()
        };
        info.save(&mut doc);
        assert_eq!(GameInfo::of(&doc), info);
        assert!(info.menu_gui(&doc).is_none(), "no such ScreenGui yet");
        doc.undo();
        assert_eq!(GameInfo::of(&doc), before);
    }

    #[test]
    fn info_survives_saving_the_place() {
        let dir = temp_dir();
        let file = dir.join("p.renge");
        let mut doc = Document::new_place();
        let info = GameInfo { title: "Ünï".into(), steam: false, ..GameInfo::of(&doc) };
        info.save(&mut doc);
        doc.save_to(&file).unwrap();
        assert_eq!(GameInfo::of(&Document::open(&file).unwrap()), info);
    }

    #[test]
    fn a_pack_has_the_whole_game() {
        let dir = temp_dir();
        let mut pack = Pack {
            info: GameInfo { title: "Rocks".into(), ..Default::default() },
            place: Document::new_place().encode_all(false).unwrap(),
            ..Default::default()
        };
        pack.graphics.insert("shadows".into(), "low".into());
        for icon in [None, Some(vec![1, 2, 3])] {
            pack.icon = icon;
            pack.write(&dir).unwrap();
            assert_eq!(Pack::read(&dir).unwrap(), pack);
        }
        assert!(Document::from_place_bytes(&pack.place, "Rocks".into()).unwrap().workspace().is_some());
        std::fs::write(dir.join(GAME_FILE), "{}").unwrap();
        assert!(Pack::read(&dir).is_err());
    }
}
