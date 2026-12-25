//! Which graphics API draws the window on Windows. Vulkan is the first choice:
//! the renderer is made and measured on it, and it keeps its compiled shaders
//! between runs. A run the graphics driver took down starts the next one on
//! the other API, until the user picks one in Settings.
use std::path::PathBuf;

/// The API the last run ended badly on, by name.
fn marker() -> PathBuf {
    crate::paths::state().join("renge").join("graphics-api")
}

/// The API to start with: "dx12" or "vulkan".
pub fn first() -> &'static str {
    #[cfg(windows)]
    match crate::renge_settings::performance_value("graphics_api") {
        "dx12" => return "dx12",
        "vulkan" => return "vulkan",
        _ => {}
    }
    after(std::fs::read_to_string(marker()).ok().as_deref())
}

fn after(failed: Option<&str>) -> &'static str {
    match failed.map(str::trim) {
        Some("vulkan") => "dx12",
        _ => "vulkan",
    }
}

/// `api` failed while it was drawing: the next start uses the other one.
pub fn failed(api: &str) {
    let path = marker();
    let _ = path.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(path, api);
}

/// Whether a crash inside this module is the graphics driver's (or something
/// hooked into its drawing, as overlays are), by its file name.
pub fn draws(module: &str) -> bool {
    let name = module.rsplit(['\\', '/']).next().unwrap_or(module).to_ascii_lowercase();
    ["nv", "ati", "amd", "ig", "d3d", "dxgi", "dcomp", "vulkan", "gameoverlay", "rtss"].iter().any(|p| name.starts_with(p))
        && name.ends_with(".dll")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_that_failed_is_not_used_next() {
        assert_eq!(after(None), "vulkan");
        assert_eq!(after(Some("vulkan\n")), "dx12");
        assert_eq!(after(Some("dx12")), "vulkan");
        assert_eq!(after(Some("rubbish")), "vulkan");
    }

    #[test]
    fn driver_modules_are_told_from_others() {
        for m in [r"C:\Windows\System32\nvwgf2umx.dll", "amdxc64.dll", "igd12umd64.dll", "D3D12Core.dll", "GameOverlayRenderer64.dll"] {
            assert!(draws(m), "{m}");
        }
        for m in [r"C:\Games\renge-engine.exe", "ntdll.dll", "steam_api64.dll", "nvidia.exe"] {
            assert!(!draws(m), "{m}");
        }
    }
}
