//! Per-user folders. Linux (and the other XDG Unixes) keeps the layout
//! renge has always used (`~/.local/share`, `~/.config`, `~/.local/state`,
//! `~/.cache`); Windows and macOS use their own folders through `dirs` (on
//! Windows `%LOCALAPPDATA%` for data, state and cache, `%APPDATA%` for
//! config; on macOS `~/Library/Application Support` for data, config and
//! state, `~/Library/Caches` for caches), the same config folder
//! renge-account uses.
//!

#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

/// The exported game this process runs (`use_game`).
static GAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Runs as an exported game: its settings, saves and caches go in folders of
/// its own, and nothing of Classic's is read. Called once, before anything
/// asks for a folder.
pub fn use_game(name: &str) {
    let _ = GAME.set(file_name(name));
}

/// The exported game this process is, by the name its folders have.
pub fn game() -> Option<&'static str> {
    GAME.get().map(String::as_str)
}

/// Whether this process is an exported game, not the editor.
pub fn is_game() -> bool {
    GAME.get().is_some()
}

fn in_game_folder(dir: PathBuf) -> PathBuf {
    match GAME.get() {
        Some(name) => dir.join(name),
        None => dir,
    }
}

/// `name` as one file or folder name, allowed on every system.
pub fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c })
        .collect();
    let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let safe = safe.trim_matches(['.', ' ']);
    if safe.is_empty() { "Game".into() } else { safe.chars().take(64).collect() }
}

/// Whether files of a Studio install may be read. The engine brings
/// its own; `RENGE_CLASSIC_FILES=1` (or naming one with
/// `RENGE_STUDIO_DIR`) is for comparing the two.
pub fn classic_files() -> bool {
    let set = |v: &str| std::env::var_os(v).is_some_and(|v| !v.is_empty() && v != "0");
    !renge_account::standalone::STANDALONE
        || (!is_game() && (set("RENGE_CLASSIC_FILES") || set("RENGE_STUDIO_DIR")))
}

/// The user's home folder ("." when it can't be found).
pub fn home() -> PathBuf {
    #[cfg(unix)]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(not(unix))]
    let home = dirs::home_dir();
    home.unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(fallback))
}

/// Shared data: `~/.local/share` on Linux. Not `$XDG_DATA_HOME`, so files
/// renge already put there (the content link, the Studio download) keep
/// being found.
pub fn data() -> PathBuf {
    in_game_folder(os_data())
}

fn os_data() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    return home().join(".local/share");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    return dirs::data_local_dir().unwrap_or_else(home);
}

/// Settings: `$XDG_CONFIG_HOME` or `~/.config` on Linux.
pub fn config() -> PathBuf {
    in_game_folder(os_config())
}

fn os_config() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    return xdg("XDG_CONFIG_HOME", ".config");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    return dirs::config_dir().unwrap_or_else(home);
}

/// State that outlives a run: `$XDG_STATE_HOME` or `~/.local/state` on Linux.
pub fn state() -> PathBuf {
    in_game_folder(os_state())
}

fn os_state() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    return xdg("XDG_STATE_HOME", ".local/state");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    return dirs::data_local_dir().unwrap_or_else(home);
}

/// Caches: `$XDG_CACHE_HOME` or `~/.cache` on Linux.
pub fn cache() -> PathBuf {
    in_game_folder(os_cache())
}

fn os_cache() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    return xdg("XDG_CACHE_HOME", ".cache");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    return dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
}

/// Where screenshots go: `~/Pictures` on Linux, the Pictures folder elsewhere.
pub fn pictures() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    return home().join("Pictures");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    return dirs::picture_dir().unwrap_or_else(|| home().join("Pictures"));
}

/// User addons directory (`<data>/renge/addons`).
pub fn addons() -> PathBuf {
    data().join("renge").join("addons")
}

/// Local Plugins directory (`<data>/renge/Plugins`).
pub fn plugins() -> PathBuf {
    data().join("renge").join("Plugins")
}

/// Local Auto-Recovery directory (`<state>/renge/AutoSaves`).
pub fn autosaves() -> PathBuf {
    state().join("renge").join("AutoSaves")
}

/// Diagnostic logs directory (`<cache>/renge/logs`).
pub fn logs() -> PathBuf {
    cache().join("renge").join("logs")
}

/// Moves entries from a legacy app-private directory into a user-visible
/// directory without overwriting any files that already exist in `target`.
#[cfg(test)]
fn migrate_dir_contents(legacy: &Path, target: &Path) {
    if legacy == target || !legacy.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(legacy) else {
        return;
    };
    let entries: Vec<_> = entries.flatten().collect();
    if entries.is_empty() {
        return;
    }
    if std::fs::create_dir_all(target).is_err() {
        return;
    }
    for entry in entries {
        let src = entry.path();
        let dst = target.join(entry.file_name());
        if dst.exists() {
            continue;
        }
        if std::fs::rename(&src, &dst).is_err() && copy_recursive(&src, &dst).is_ok() {
            if src.is_dir() {
                let _ = std::fs::remove_dir_all(&src);
            } else {
                let _ = std::fs::remove_file(&src);
            }
        }
    }
    let _ = std::fs::remove_dir(legacy);
}

#[cfg(test)]
fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst)?;
        Ok(())
    }
}

/// Studio installed on this Mac (`ClassicStudio.app` in /Applications
/// or ~/Applications): the folder holding `content/`, `ExtraContent/` and
/// `PlatformContent/`, laid out like the Windows install and the CDN
/// packages. None on other systems.
pub fn installed_studio() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") || !classic_files() {
        return None;
    }
    [PathBuf::from("/Applications"), home().join("Applications")]
        .into_iter()
        .map(|a| a.join("ClassicStudio.app/Contents/Resources"))
        .find(|r| r.join("ExtraContent/scripts/PlayerScripts").is_dir() && r.join("content").is_dir())
}

/// Newest local Windows Studio install under `%LOCALAPPDATA%\Classic\Versions`
/// that contains `BuiltInPlugins/Optimized_Embedded_Signature`. Kept separate
/// from [`installed_studio`] so `default_scripts::studio_dir()` continues to
/// prefer renge's up-to-date CDN download over an older local install.
pub fn windows_studio_install() -> Option<PathBuf> {
    if !cfg!(target_os = "windows") || !classic_files() {
        return None;
    }
    let versions = data().join("Classic/Versions");
    let rd = std::fs::read_dir(versions).ok()?;
    rd.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|r| r.join("BuiltInPlugins/Optimized_Embedded_Signature").is_dir())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// A data file that ships with renge (`api-dump.json`), wherever this
/// build keeps it: next to the executable, in a macOS app bundle's
/// `Contents/Resources`, in `../share/renge` (an install prefix), else the
/// source tree it was built from (`cargo run`).
pub fn resource(name: &str) -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.canonicalize().ok())
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf));
    if let Some(dir) = exe_dir {
        for p in [dir.join(name), dir.join("../Resources").join(name), dir.join("../share/renge").join(name)] {
            if p.is_file() {
                return p;
            }
        }
    }
    // (crates/renge-core: the root crate's folder, where api-dump.json is)
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_per_platform() {
        if cfg!(target_os = "macos") {
            let lib = home().join("Library");
            assert_eq!(data(), lib.join("Application Support"));
            assert_eq!(config(), lib.join("Application Support"));
            assert_eq!(state(), lib.join("Application Support"));
            assert_eq!(cache(), lib.join("Caches"));
        } else if cfg!(unix) {
            assert_eq!(data(), home().join(".local/share"));
        }
    }

    #[test]
    fn migrate_dir_contents_moves_and_preserves_existing() {
        let base = std::env::temp_dir().join(format!("renge-migrate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let legacy = base.join("legacy");
        let target = base.join("target");
        std::fs::create_dir_all(legacy.join("my-addon")).unwrap();
        std::fs::write(legacy.join("my-addon/addon.toml"), "id = \"a\"").unwrap();
        std::fs::write(legacy.join("keep.txt"), "legacy").unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), "newer").unwrap();

        migrate_dir_contents(&legacy, &target);

        assert_eq!(
            std::fs::read_to_string(target.join("my-addon/addon.toml")).unwrap(),
            "id = \"a\""
        );
        // Existing target file must not be overwritten.
        assert_eq!(std::fs::read_to_string(target.join("keep.txt")).unwrap(), "newer");
        assert!(!legacy.join("my-addon").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn api_dump_found() {
        assert!(resource("api-dump.json").is_file());
    }
}

#[cfg(test)]
mod game_tests {
    #[test]
    fn game_names_are_safe_file_names() {
        assert_eq!(super::file_name("My: Game / Two?"), "My Game Two");
        assert_eq!(super::file_name("../.."), "Game");
        assert_eq!(super::file_name("  "), "Game");
        assert_eq!(super::file_name("Ünïcode 2"), "Ünïcode 2");
    }
}
