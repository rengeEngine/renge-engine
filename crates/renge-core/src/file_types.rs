//! Renge Engine's own files, and the way in for older ones.
//!
//! - `.renge` a place, `.rengex` the same as text
//! - `.rengem` a model, `.rengemx` the same as text
//!
//! Files, settings folders and links made before the engine had names of its
//! own are read here, and nowhere else: opening one makes a new file beside
//! it when it is saved, and leaves the old one alone.
use rbx_dom_weak::types::Ref;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// What opens as a place, and as a model.
pub const PLACES: &[&str] = &["renge", "rengex", "rbxl", "rbxlx"];
pub const MODELS: &[&str] = &["rengem", "rengemx", "rbxm", "rbxmx"];
pub const PLACES_AND_MODELS: &[&str] = &["renge", "rengex", "rengem", "rengemx", "rbxl", "rbxlx", "rbxm", "rbxmx"];

/// How a binary file starts, and what a text file's outermost tag is.
pub const BINARY: &[u8; 8] = b"<renge!!";
const OLD_BINARY: &[u8; 8] = b"<roblox!";
const OLD_TAG: &[u8] = b"<roblox";
const OLD_END: &[u8] = b"</roblox>";
/// The folder settings were in, and how earlier builds named files kept in a
/// place (`renge://import/…` now).
const OLD_FOLDER: &str = "rustudio";
const OLD_SITE: &str = ".roblox.com/";
const OLD_OWN: [&str; 2] = ["rbxtemp://renge/", "rbxtemp://rustudio/"];
const OWN: &str = "renge://";
/// What some settings' names (`Enum.ButtonStyle.RengeButton`) had in them.
const OLD_WORD: &str = "Roblox";
const WORD: &str = "Renge";

/// What a place's services are called, by class. The classes keep the names
/// place files know them by; everything a person reads or types is the name,
/// and what older scripts and projects call them still finds them.
const SERVICES: &[(&str, &str)] = &[
    ("Workspace", "World"),
    ("ReplicatedStorage", "SharedAssets"),
    ("ServerStorage", "ServerAssets"),
    ("ServerScriptService", "ServerCode"),
    ("ReplicatedFirst", "StartupCode"),
    ("StarterGui", "DefaultUI"),
    ("StarterPlayer", "DefaultPlayer"),
    ("StarterPack", "DefaultItems"),
    ("SoundService", "Audio"),
    ("MaterialService", "Materials"),
    ("TextChatService", "TextChat"),
    ("UserInputService", "Input"),
    ("ContextActionService", "InputActions"),
    // (Frame is a GUI class too: a name here is only ever a service's)
    ("RunService", "Frame"),
    ("TweenService", "Motion"),
    ("DataStoreService", "Saves"),
    ("CollectionService", "Tags"),
    ("GuiService", "Screen"),
    ("HttpService", "Http"),
    ("PathfindingService", "Pathfinding"),
    ("PhysicsService", "Physics"),
    ("ProximityPromptService", "Prompts"),
    ("ContentProvider", "Preloader"),
    ("LocalizationService", "Localization"),
    ("TextService", "Text"),
    ("HapticService", "Haptics"),
    ("TeleportService", "Teleport Service"),
    ("ScriptContext", "Script Context"),
];
/// The same for the folders in a StarterPlayer.
const PLAYER_FOLDERS: &[(&str, &str)] = &[
    ("StarterPlayerScripts", "ClientCode"),
    ("StarterCharacterScripts", "CharacterCode"),
];
const OLD_RUN_SERVICE: &str = "Run Service";

/// Every service and player folder with a name of its own, as (class, name).
pub fn named_services() -> impl Iterator<Item = (&'static str, &'static str)> {
    SERVICES.iter().chain(PLAYER_FOLDERS).copied()
}

/// What the service (or player folder) of this class is called: the class
/// itself for any other.
pub fn service_name(class: &str) -> &str {
    named_services().find(|(c, _)| *c == class).map_or(class, |(_, name)| name)
}

/// The class of the service called `name`; None for a class's own name.
pub fn service_class(name: &str) -> Option<&'static str> {
    if name == OLD_RUN_SERVICE {
        return Some("RunService");
    }
    SERVICES.iter().find(|(_, n)| *n == name).map(|(class, _)| *class)
}

/// The class of the service or player folder `name` stands for as a child of
/// a `parent`: by today's name or the one it had before.
pub fn child_class(parent: &str, name: &str) -> Option<&'static str> {
    let list = match parent {
        "DataModel" => SERVICES,
        "StarterPlayer" => PLAYER_FOLDERS,
        _ => return None,
    };
    let known = list.iter().find(|(class, n)| *n == name || *class == name).map(|(class, _)| *class);
    known.or_else(|| (parent == "DataModel").then(|| service_class(name)).flatten())
}

/// The child of `parent` called `name`; a service or player folder by the
/// name it had before too.
pub fn named_child(dom: &rbx_dom_weak::WeakDom, parent: Ref, name: &str) -> Option<Ref> {
    let mut children = dom.get_by_ref(parent)?.children().iter().copied();
    children.find(|c| dom.get_by_ref(*c).is_some_and(|i| i.name == name)).or_else(|| child_by_other_name(dom, parent, name))
}

/// The service or player folder in `parent` that `name` is another name for.
/// One that was given a name of its own only has that one.
pub fn child_by_other_name(dom: &rbx_dom_weak::WeakDom, parent: Ref, name: &str) -> Option<Ref> {
    let parent = dom.get_by_ref(parent)?;
    let class = child_class(&parent.class, name)?;
    let is_it = |i: &rbx_dom_weak::Instance| i.class == class && child_class(&parent.class, &i.name) == Some(class);
    parent.children().iter().copied().find(|c| dom.get_by_ref(*c).is_some_and(is_it))
}

/// `path` ("ServerScriptService.Main", "StarterPlayer/StarterPlayerScripts")
/// from the DataModel with its services called as they are today.
pub fn service_path(path: &str) -> String {
    let mut new = String::with_capacity(path.len());
    let mut parent = "DataModel";
    for part in path.split_inclusive(['.', '/']) {
        let name = part.trim_end_matches(['.', '/']);
        let class = child_class(parent, name).unwrap_or("");
        new.push_str(if class.is_empty() { name } else { service_name(class) });
        new.push_str(&part[name.len()..]);
        parent = class;
    }
    new
}

/// Gives the services of an older place today's names. One its maker gave a
/// name of their own keeps it.
pub(crate) fn name_services(dom: &mut rbx_dom_weak::WeakDom) {
    let services = dom.root().children().to_vec();
    let folders = services.iter().filter_map(|r| dom.get_by_ref(*r)).filter(|i| i.class == "StarterPlayer");
    let folders: Vec<_> = folders.flat_map(|i| i.children().to_vec()).collect();
    for (parent, list) in [("DataModel", services), ("StarterPlayer", folders)] {
        for r in list {
            let Some(inst) = dom.get_by_ref_mut(r) else { continue };
            if child_class(parent, &inst.name).is_some_and(|class| inst.class == class) {
                inst.name = service_name(&inst.class).to_owned();
            }
        }
    }
}

/// Whether `bytes` are a place or model file, of today's type or an older one.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(BINARY) || bytes.starts_with(OLD_BINARY)
}

pub fn is_text(bytes: &[u8]) -> bool {
    is_model(bytes) && !is_binary(bytes)
}

pub fn is_model(bytes: &[u8]) -> bool {
    bytes.starts_with(b"<renge") || bytes.starts_with(OLD_TAG)
}

/// `ext` in lower case, an older type as today's.
pub fn current(ext: &str) -> String {
    let ext = ext.to_ascii_lowercase();
    match ext.as_str() {
        "rbxl" => "renge".into(),
        "rbxlx" => "rengex".into(),
        "rbxm" => "rengem".into(),
        "rbxmx" => "rengemx".into(),
        _ => ext,
    }
}

/// The type of the file at `path`, by its name ("" without one).
pub fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).map(current).unwrap_or_default()
}

pub fn is_old(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| current(e) != e.to_ascii_lowercase())
}

/// Where the place or model at `path` is saved: beside an older file under
/// today's type. None when something else is there already.
pub fn save_path(path: &Path) -> Option<PathBuf> {
    if !is_old(path) {
        return Some(path.to_path_buf());
    }
    let new = path.with_extension(ext(path));
    (!new.exists()).then_some(new)
}

/// A file's bytes as today's type starts.
pub fn up_to_date(bytes: &[u8]) -> Cow<'_, [u8]> {
    if bytes.starts_with(OLD_BINARY) {
        let mut new = bytes.to_vec();
        new[..8].copy_from_slice(BINARY);
        return new.into();
    }
    // (text may start with a byte order mark, blanks and an <?xml …?> line)
    let head = &bytes[..bytes.len().min(1024)];
    let Some(at) = head.windows(OLD_TAG.len()).position(|w| w == OLD_TAG) else { return bytes.into() };
    let before = String::from_utf8_lossy(&bytes[..at]);
    let before = before.trim_start_matches('\u{feff}').trim();
    if !(before.is_empty() || before.starts_with("<?xml") && before.ends_with('>')) {
        return bytes.into();
    }
    let rest = &bytes[at + OLD_TAG.len()..];
    let end = rest.windows(OLD_END.len()).rposition(|w| w == OLD_END).unwrap_or(rest.len());
    let mut new = Vec::with_capacity(bytes.len());
    new.extend_from_slice(&bytes[..at]);
    new.extend_from_slice(b"<renge");
    new.extend_from_slice(&rest[..end]);
    if end < rest.len() {
        new.extend_from_slice(b"</renge>");
        new.extend_from_slice(&rest[end + OLD_END.len()..]);
    }
    new.into()
}

/// A link from an older file, as today's; None if it is one already.
fn link(uri: &str) -> Option<String> {
    // (an online asset by its web address)
    if uri.len() < 300 && uri.starts_with("http") && uri.contains(OLD_SITE) {
        let at = uri.to_ascii_lowercase().find("id=")? + 3;
        let number: String = uri[at..].chars().take_while(char::is_ascii_digit).collect();
        return (!number.is_empty()).then(|| format!("rbxassetid://{number}"));
    }
    // (anywhere in the text: scripts name them too)
    let mut new = Cow::Borrowed(uri);
    for old in OLD_OWN {
        if new.contains(old) {
            new = new.replace(old, OWN).into();
        }
    }
    match new {
        Cow::Owned(new) => Some(new),
        Cow::Borrowed(_) => None,
    }
}

/// Today's name of a setting older scripts call by the one it had before;
/// None if `name` isn't such a one.
pub fn setting(name: &str) -> Option<String> {
    name.contains(OLD_WORD).then(|| name.replace(OLD_WORD, WORD))
}

/// Brings the links in an older file up to date: files imported by an earlier
/// build are named by them, and stored in the place under the same name.
pub(crate) fn update_links(dom: &mut rbx_dom_weak::WeakDom) {
    use rbx_dom_weak::types::{Content, ContentType, Variant};
    let mut found = Vec::new();
    for inst in dom.descendants() {
        let name = link(&inst.name);
        let mut props = Vec::new();
        for (key, value) in inst.properties.iter() {
            let new = match value {
                Variant::String(s) => link(s).map(Variant::String),
                Variant::ContentId(c) => link(c.as_str()).map(|s| Variant::ContentId(s.into())),
                Variant::Content(c) => match c.value() {
                    ContentType::Uri(u) => link(u).map(|s| Variant::Content(Content::from_uri(s))),
                    _ => None,
                },
                _ => None,
            };
            props.extend(new.map(|v| (*key, v)));
        }
        if name.is_some() || !props.is_empty() {
            found.push((inst.referent(), name, props));
        }
    }
    for (r, name, props) in found {
        let Some(inst) = dom.get_by_ref_mut(r) else { continue };
        if let Some(name) = name {
            inst.name = name;
        }
        for (key, value) in props {
            inst.properties.insert(key, value);
        }
    }
}

/// Moves the settings, autosaves and plugins of an earlier build to where
/// this one keeps them. Call before anything reads or writes there.
pub fn adopt_settings() {
    for dir in [crate::paths::data(), crate::paths::config(), crate::paths::state(), crate::paths::cache()] {
        adopt(&dir);
    }
}

fn adopt(dir: &Path) {
    let (old, new) = (dir.join(OLD_FOLDER), dir.join("renge"));
    if !old.is_dir() || new.exists() || std::fs::rename(old, &new).is_err() {
        return;
    }
    for file in std::fs::read_dir(new).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().replace(OLD_FOLDER, "renge");
        if *name != *file.file_name() {
            let _ = std::fs::rename(file.path(), file.path().with_file_name(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::types::Variant;

    #[test]
    fn older_types_are_known_and_saved_as_todays() {
        assert_eq!(current("RBXLX"), "rengex");
        assert_eq!(ext(Path::new("a/b.rbxm")), "rengem");
        assert_eq!(ext(Path::new("a/b.renge")), "renge");
        assert_eq!(ext(Path::new("a/b")), "");
        let dir = std::env::temp_dir().join(format!("renge-types-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(save_path(&dir.join("x.rbxl")), Some(dir.join("x.renge")));
        assert_eq!(save_path(&dir.join("x.renge")), Some(dir.join("x.renge")));
        std::fs::write(dir.join("x.renge"), "mine").unwrap();
        assert_eq!(save_path(&dir.join("x.rbxl")), None, "another file is never replaced");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_files_open_and_new_ones_have_the_engines_own_header() {
        let mut doc = crate::doc::Document::new_place();
        let root = doc.default_parent();
        let part = rbx_dom_weak::InstanceBuilder::new("Part").with_name("Kept </roblox> <roblox").with_property("Anchored", true);
        doc.insert(root, part);
        let kept = |bytes: &[u8]| {
            let dom = crate::doc::Document::decode(bytes).unwrap();
            let found = dom.descendants().any(|i| i.name == "Kept </roblox> <roblox");
            found
        };
        let binary = doc.encode_all(false).unwrap();
        assert!(binary.starts_with(BINARY) && kept(&binary));
        let mut old = binary.clone();
        old[..8].copy_from_slice(OLD_BINARY);
        assert!(kept(&old));
        let text = String::from_utf8(doc.encode_all(true).unwrap()).unwrap();
        assert!(text.contains("<renge ") && text.trim_end().ends_with("</renge>") && kept(text.as_bytes()));
        let old = text.replacen("<renge ", "<roblox ", 1);
        let old = format!("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n{}</roblox>\n", old.trim_end().strip_suffix("</renge>").unwrap());
        assert!(kept(old.as_bytes()));
        assert!(matches!(up_to_date(&binary), Cow::Borrowed(_)));
        assert!(matches!(up_to_date(b"a story about <roblox>"), Cow::Borrowed(_)));
    }

    #[test]
    fn an_older_place_becomes_a_new_file_beside_it() {
        let dir = std::env::temp_dir().join(format!("renge-older-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("My Place.rbxl");
        let mut bytes = crate::doc::Document::new_place().encode_all(false).unwrap();
        bytes[..8].copy_from_slice(OLD_BINARY);
        std::fs::write(&old, &bytes).unwrap();
        let mut doc = crate::doc::Document::open(&old).unwrap();
        assert_eq!((doc.path.clone(), doc.title.as_str(), doc.dirty()), (Some(dir.join("My Place.renge")), "My Place.renge", true));
        let path = doc.path.clone().unwrap();
        doc.save_to(&path).unwrap();
        assert!(std::fs::read(&path).unwrap().starts_with(BINARY));
        assert_eq!(std::fs::read(&old).unwrap(), bytes, "the older file is left alone");
        // With a place of that name there already, Save asks where.
        assert_eq!(crate::doc::Document::open(&old).unwrap().path, None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_of_an_earlier_build_keep_working() {
        for old in OLD_OWN {
            let bytes = format!("mesh of an earlier build, {old}").into_bytes();
            let name = format!("{old}import/{}/a.mesh", blake3::hash(&bytes).to_hex());
            let source = format!("local a, b = '{name}', \"{name}\"");
            let mut dom = rbx_dom_weak::WeakDom::new(rbx_dom_weak::InstanceBuilder::new("DataModel"));
            let root = dom.root_ref();
            let part = dom.insert(root, rbx_dom_weak::InstanceBuilder::new("MeshPart").with_property("MeshId", Variant::ContentId(name.as_str().into())));
            let script = dom.insert(root, rbx_dom_weak::InstanceBuilder::new("Script").with_property("Source", source.clone()));
            dom.insert(part, rbx_dom_weak::InstanceBuilder::new("BinaryStringValue").with_name(name.as_str()).with_property("Value", Variant::BinaryString(bytes.clone().into())));
            update_links(&mut dom);
            crate::asset_import::restore_imports(&mut dom);
            let uri = format!("renge://import/{}/a.mesh", blake3::hash(&bytes).to_hex());
            assert!(dom.get_by_ref(part).unwrap().children().is_empty(), "the stored file was taken in");
            let Some(Variant::ContentId(now)) = dom.get_by_ref(part).unwrap().properties.get(&"MeshId".into()).cloned() else { panic!() };
            assert_eq!(now.as_str(), uri);
            assert_eq!(crate::assets::generated(&uri).as_deref(), Some(&bytes));
            assert_eq!(dom.get_by_ref(script).unwrap().properties.get(&"Source".into()), Some(&Variant::String(source.replace(&name, &uri))));
        }
        assert_eq!(link(&format!("http://www{OLD_SITE}asset/?ID=12&x=3")).as_deref(), Some("rbxassetid://12"));
        assert_eq!(link("http://example.org/?id=12"), None);
    }

    #[test]
    fn older_scripts_names_of_settings_still_work() {
        for (kind, name, value) in [("ButtonStyle", "Button", 2), ("FrameStyle", "Round", 3), ("ButtonStyle", "RoundDropdownButton", 5)] {
            let (old, new) = (format!("{OLD_WORD}{name}"), format!("{WORD}{name}"));
            assert_eq!(crate::doc::enum_item_by_name(kind, &old), Some((new.as_str(), value)));
            assert_eq!(crate::doc::enum_item_by_name(kind, &new), Some((new.as_str(), value)));
        }
        assert_eq!(crate::doc::enum_item_by_name("ButtonStyle", &format!("{OLD_WORD}Nothing")), None);
        assert_eq!(setting("Custom"), None);
    }

    #[test]
    fn services_have_one_name_each_and_the_earlier_ones_find_them() {
        let mut seen = std::collections::HashSet::new();
        for (class, name) in named_services() {
            assert!(seen.insert(name), "two are called {name}");
            assert_eq!(service_name(class), name);
            assert!(!SERVICES.iter().any(|(c, _)| *c == name), "{name} is another one's class");
        }
        for (class, name) in SERVICES {
            assert!(crate::doc::is_service(class), "{class}");
            assert_eq!(service_class(name), Some(*class));
            assert_eq!(service_class(class), None);
            assert_eq!((child_class("DataModel", name), child_class("DataModel", class)), (Some(*class), Some(*class)));
            assert_eq!(child_class("Folder", name), None);
        }
        assert_eq!(child_class("DataModel", OLD_RUN_SERVICE), Some("RunService"));
        assert_eq!(child_class("StarterPlayer", "ClientCode"), Some("StarterPlayerScripts"));
        assert_eq!(child_class("DataModel", "ClientCode"), None);
        assert_eq!((service_name("Lighting"), service_name("Part")), ("Lighting", "Part"));
        assert_eq!(service_path("StarterPlayer/StarterPlayerScripts/Workspace"), "DefaultPlayer/ClientCode/Workspace");
        assert_eq!(service_path("ServerScriptService.A.StarterGui"), "ServerCode.A.StarterGui");
        assert_eq!(service_path("World"), "World");
    }

    #[test]
    fn an_older_places_services_get_todays_names() {
        use rbx_dom_weak::InstanceBuilder as New;
        let old = |class: &str| New::new(class).with_name(class);
        let root = New::new("DataModel")
            .with_child(old("Workspace").with_child(New::new("Folder").with_name("ReplicatedStorage")))
            .with_child(New::new("RunService").with_name(OLD_RUN_SERVICE))
            .with_child(New::new("ServerStorage").with_name("Mine"))
            .with_child(old("StarterPlayer").with_child(old("StarterPlayerScripts")));
        let mut bytes = Vec::new();
        let dom = rbx_dom_weak::WeakDom::new(root);
        rbx_xml::to_writer_default(&mut bytes, &dom, dom.root().children()).unwrap();
        let doc = crate::doc::Document::from_place_bytes(&bytes, "old".into()).unwrap();
        let root = doc.dom.root_ref();
        let name = |parent, class| {
            let found = doc.find_child(parent, class).unwrap_or_else(|| panic!("no {class}"));
            (found, doc.dom.get_by_ref(found).unwrap().name.as_str())
        };
        let (world, called) = name(root, "Workspace");
        assert_eq!(called, "World");
        assert_eq!(name(world, "Folder").1, "ReplicatedStorage", "only a service is renamed");
        assert_eq!(name(root, "RunService").1, "Frame");
        assert_eq!(name(root, "ServerStorage").1, "Mine");
        let (player, called) = name(root, "StarterPlayer");
        assert_eq!(called, "DefaultPlayer");
        assert_eq!(name(player, "StarterPlayerScripts").1, "ClientCode");
        assert_eq!(name(player, "StarterCharacterScripts").1, "CharacterCode");
        assert_eq!(name(root, "ReplicatedStorage").1, "SharedAssets", "one the file didn't have");
    }

    #[test]
    fn settings_move_once_and_never_over_newer_ones() {
        let dir = std::env::temp_dir().join(format!("renge-adopt-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(OLD_FOLDER)).unwrap();
        std::fs::write(dir.join(OLD_FOLDER).join("a"), "old").unwrap();
        std::fs::write(dir.join(OLD_FOLDER).join(format!("{OLD_FOLDER}-settings.json")), "{}").unwrap();
        adopt(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("renge/a")).unwrap(), "old");
        assert!(dir.join("renge/renge-settings.json").is_file());
        std::fs::create_dir_all(dir.join(OLD_FOLDER)).unwrap();
        std::fs::write(dir.join(OLD_FOLDER).join("a"), "older").unwrap();
        adopt(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("renge/a")).unwrap(), "old");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
