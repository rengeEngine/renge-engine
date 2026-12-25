//! Says which GPU renge runs on and why it lost it. A lost device (driver
//! reset, a Windows TDR on a long frame, out of GPU memory) used to surface
//! as an egui-wgpu staging-buffer panic with no cause; now the reason goes to
//! the diagnostic log and the crash report.

use egui_wgpu::wgpu;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

static ADAPTER: OnceLock<String> = OnceLock::new();
static LOST: OnceLock<String> = OnceLock::new();
/// The graphics API in use on Windows, as `renge_core::gpu_api` names it.
static API: OnceLock<&str> = OnceLock::new();
/// Set once any GPU allocation hits OutOfMemory (uncaptured or caught by a
/// scoped fallback). Tells the renderer to step down heavy optional features
/// (4× MSAA, HBAO, DoF, extra mip copies) and compact texture resolution so
/// particles, beams, trails, world GUIs and `egui_wgpu` keep drawing.
static OOM_SEEN: AtomicBool = AtomicBool::new(false);
/// Monotonically bumped on every `OutOfMemory` or cache-reclaim event so
/// texture/mip/target caches immediately reclaim optional VRAM instead of
/// shutting down effects.
static OOM_EPOCH: AtomicU64 = AtomicU64::new(0);
/// The first GPU error nothing captured (out of memory, validation), for the
/// editor's Output; taken once.
static UNCAPTURED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Most recent uncaptured GPU error summary, kept so `check()` can include
/// the exact failing `wgpu` call and label if the device is subsequently lost.
static LAST_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static UNCAPTURED_COUNT: AtomicUsize = AtomicUsize::new(0);

fn summarize_error(detail: &str) -> String {
    let mut summary = String::new();
    for line in detail.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !summary.is_empty() {
            summary.push_str(" | ");
        }
        summary.push_str(line);
        if summary.len() >= 320 {
            summary.truncate(summary.floor_char_boundary(320));
            summary.push('…');
            break;
        }
    }
    summary
}

fn describe(info: &wgpu::AdapterInfo) -> String {
    format!(
        "{} ({:?}, {:?}, driver {} {})",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    )
}

/// Log the adapter and watch the device for loss. Call once per device.
pub fn watch(adapter: &wgpu::Adapter, device: &wgpu::Device) {
    let gpu = describe(&adapter.get_info());
    log::info!(target: "renge::gpu", "GPU: {gpu}");
    let _ = ADAPTER.set(gpu);
    match adapter.get_info().backend {
        wgpu::Backend::Dx12 => _ = API.set("dx12"),
        wgpu::Backend::Vulkan if cfg!(windows) => _ = API.set("vulkan"),
        _ => {}
    }
    // wgpu's default for an error no error scope catches is a panic: an
    // allocation the GPU refused (a 2.4M-instance place on an RTX 4070 Ti,
    // 2026-11-22: "wgpu error: Out of Memory" in Device::create_texture)
    // took the whole editor down. Log it with what failed and keep going;
    // the resource that failed just doesn't draw.
    device.on_uncaptured_error(std::sync::Arc::new(|error: wgpu::Error| {
        let n = UNCAPTURED_COUNT.fetch_add(1, Ordering::Relaxed);
        let gpu = ADAPTER.get().map(String::as_str).unwrap_or("unknown GPU");
        let kind = match &error {
            wgpu::Error::OutOfMemory { .. } => {
                OOM_SEEN.store(true, Ordering::Relaxed);
                OOM_EPOCH.fetch_add(1, Ordering::Relaxed);
                "out of GPU memory"
            }
            wgpu::Error::Validation { .. } => "GPU validation error",
            wgpu::Error::Internal { .. } => "internal GPU error",
        };
        // Every one goes to the diagnostic log (the first 200 in full).
        if n < 200 {
            log::error!(target: "renge::gpu", "{kind} on {gpu}: {error:?}");
            // (the player without a window keeps no log)
            if n < 3 && renge_core::diagnostics::path().is_none() {
                eprintln!("{kind} on {gpu}: {error}");
            }
        }
        let summary = summarize_error(&error.to_string());
        if !summary.is_empty() {
            if let Ok(mut last) = LAST_ERROR.lock() {
                *last = Some(format!("{kind}: {summary}"));
            }
        }
        if n == 0 {
            if let Ok(mut slot) = UNCAPTURED.lock() {
                if slot.is_none() {
                    *slot = Some(format!(
                        "{kind} on {gpu}: {summary}. Some parts or textures may not draw; the diagnostic log has the details."
                    ));
                }
            }
        }
    }));
    device.set_device_lost_callback(|reason, message| {
        if matches!(reason, wgpu::DeviceLostReason::Destroyed) {
            return;
        }
        let gpu = ADAPTER.get().map(String::as_str).unwrap_or("unknown GPU");
        let text = format!("GPU device lost on {gpu}: {message}");
        log::error!(target: "renge::gpu", "{text}");
        if let Some(api) = API.get() {
            renge_core::gpu_api::failed(api);
        }
        crate::custom_shader::trial::device_lost();
        let _ = LOST.set(text);
    });
}

/// True once any GPU allocation has reported `OutOfMemory`.
/// Used to keep heavy optional features (4× MSAA, HBAO, DoF, extra mip copies)
/// stepped down so VRAM does not bounce back into OOM — never to stop drawing
/// particles, beams, trails, or world GUIs.
pub fn oom_seen() -> bool {
    OOM_SEEN.load(Ordering::Relaxed)
}

/// Incremented on every `OutOfMemory` or cache-reclaim event so caches
/// immediately reclaim optional GPU memory (mip copies, unused GUI/FX
/// textures, DoF targets).
pub fn oom_epoch() -> u64 {
    OOM_EPOCH.load(Ordering::Relaxed)
}

/// Triggers one-shot optional VRAM cache compaction (GUI/WorldGui mips, DoF
/// targets) without latching `oom_seen()`. Used on place switches and
/// non-tight memory trims.
pub fn bump_pressure_epoch() {
    OOM_EPOCH.fetch_add(1, Ordering::Relaxed);
}

/// Record an `OutOfMemory` caught by a scoped allocation fallback so the
/// renderer reclaims optional caches and compacts texture resolution instead
/// of halting effects or producing black frames.
pub fn mark_oom(label: &str, detail: &str) {
    let first = !OOM_SEEN.swap(true, Ordering::Relaxed);
    OOM_EPOCH.fetch_add(1, Ordering::Relaxed);
    let gpu = ADAPTER.get().map(String::as_str).unwrap_or("unknown GPU");
    if first {
        log::warn!(target: "renge::gpu", "GPU memory tight while allocating {label} on {gpu}: {detail}");
        if let Ok(mut slot) = UNCAPTURED.lock() {
            if slot.is_none() {
                *slot = Some(format!(
                    "GPU memory tight on {gpu} ({label}): compacting textures and trimming optional caches to keep rendering."
                ));
            }
        }
    }
}

/// Log once when GUI/FX texture uploads reach their VRAM budget and begin
/// LRU eviction / resolution compaction.
pub fn warn_gui_budget(used_bytes: usize, budget_bytes: usize) {
    log::warn!(
        target: "renge::gpu",
        "GUI/FX texture VRAM budget reached ({} / {} MiB); evicting unused textures and compacting resolution",
        used_bytes >> 20,
        budget_bytes >> 20,
    );
}

/// Log when optional VRAM caches are purged to recover from memory pressure.
pub fn note_vram_reclaimed(label: &str, bytes: usize) {
    if bytes > 0 {
        log::info!(
            target: "renge::gpu",
            "reclaimed {} KiB of GPU memory from {label}",
            bytes >> 10,
        );
    }
}

/// The first uncaptured GPU error, once (for a warning in Output).
pub fn take_uncaptured() -> Option<String> {
    UNCAPTURED.lock().ok()?.take()
}

/// Why the device was lost, once it has been.
pub fn lost() -> Option<&'static str> {
    LOST.get().map(String::as_str)
}

fn format_device_lost_panic(why: &str, last_error: Option<&str>) -> String {
    let context = last_error
        .filter(|s| !s.is_empty())
        .map(|s| format!(" (last GPU error: {s})"))
        .unwrap_or_default();
    {
        format!("{why}{context}. Update the graphics driver if this keeps happening. On Windows the next start uses the other graphics API (Settings > Performance > Graphics API).")
    }
}

/// Call at the top of a frame: once the device is lost nothing more can be
/// drawn, so stop with the reason in the crash report (shown on the next
/// start) instead of a frozen window.
pub fn check() {
    if let Some(why) = lost_report() {
        panic!("{why}");
    }
}

/// What [`check`] stops with, for a caller that saves its work and starts
/// again instead.
pub fn lost_report() -> Option<String> {
    let last = LAST_ERROR.lock().ok().and_then(|g| g.clone());
    Some(format_device_lost_panic(lost()?, last.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_lost_panic_includes_last_uncaptured_gpu_error() {
        let with_err = format_device_lost_panic(
            "GPU device lost on Intel HD Graphics 4000: Out of memory",
            Some("out of GPU memory: In Device::create_render_pipeline, label = 'effects particles'"),
        );
        assert!(with_err.contains("GPU device lost on Intel HD Graphics 4000: Out of memory"));
        assert!(with_err.contains("last GPU error: out of GPU memory: In Device::create_render_pipeline"));

        let without_err = format_device_lost_panic("GPU device lost: Out of memory", None);
        assert!(!without_err.contains("last GPU error:"));
    }
}
