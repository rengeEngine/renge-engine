//! renge's engine: the Luau runtime, its API domains, replication, GUI
//! objects, audio and rigs. It sits on renge-core, -physics, -render and
//! -account. Studio and the player binary use the engine. Studio's plugin API
//! domain is registered into it at start-up (`runtime::domains::register`).
//!
//! What is not added here: anything that only the editor or the player needs,
//! and any reference to `crate::app`, `crate::plugin_host` or a player module
//! — those do not compile. Studio's own pieces arrive through hooks: the
//! plugin domain through `domains::register`, the settings store through
//! `domains::settings_host`, editable content through `editable_source`.
//! `cargo test -p renge-engine` builds without egui-wgpu's surface or the
//! editor.

pub mod lua_bridge;
pub mod bytecode_cache;
pub mod bytecode_dump;
pub mod env_probe;
pub mod game_avatar;
pub mod cmeta;
pub mod dtmeta;
pub mod acoustics;
pub mod audio;
pub mod audio_dsp;
pub mod audio_scene;
pub mod audio_capture;
pub mod avatar;
pub mod fallback;
pub mod float_mode;
pub mod gui;
pub mod font_enum;
pub mod esc_menu;
pub mod gui_modal;
pub mod mouse_lock;
pub mod ltypes;
pub mod replicate;
mod replicate_streaming;
pub mod anim_replicate;
pub mod input_stream;
pub mod prediction;
pub mod stitch;
pub mod player_model;
pub mod rig;
pub mod runtime;
pub mod spatial_grid;
pub mod play_teleport;
pub mod tool_grip;
pub mod script_profiler;
pub mod voice;
pub mod globals_parity;
pub mod graph_preview;
pub mod sharedtable;
pub mod theme;
pub mod ti;
#[cfg(test)]
mod luau_bench;
#[cfg(test)]
mod gui_perf_bench;


#[cfg(test)]
#[path = "selftest/attachment_runtime.rs"]
mod attachment_runtime;
#[cfg(test)]
#[path = "selftest/bridge.rs"]
mod bridge;

/// Convert an `i64` into a Luau `Value`, using `Value::Integer` when it fits
/// in `mlua::Integer` (`i64` on 64-bit, `i32` on 32-bit) and falling back to
/// `Value::Number` (IEEE-754 `f64`, exact up to 2^53) so large 64-bit IDs never
/// truncate on 32-bit targets.
#[inline]
pub fn lua_int(n: i64) -> mlua::Value {
    mlua::Integer::try_from(n)
        .map(mlua::Value::Integer)
        .unwrap_or(mlua::Value::Number(n as f64))
}
