//! The GPU renderer: the wgpu viewport renderer with its scene build,
//! lighting, shadow maps, skinning and effects. No mlua, rapier3d or parry3d
//! dependencies. The scene probe
//! that casts rays through the collision meshes is engine's (`env_probe`);
//! its GPU half is [`render::env_probe_gpu`] and stays here.
//!
//! What is not added here: anything that runs Luau or steps physics, editor
//! state, and any reference to `renge-engine` or the studio crate — those
//! do not compile. `cargo test -p renge-render` and
//! `cargo build -p renge-render --example dof_regression` build without
//! the editor.

pub mod quality;
pub mod ui_blur;
pub mod postfx;
pub mod occlusion;
pub mod render;
pub mod custom_shader;
pub mod render_thread;
pub mod shaders;
pub mod engine_shader;
pub mod gpu_timing;
pub mod gpu_health;
pub mod gpu_caps;
pub mod pixel_probe;
pub mod pipeline_cache;
pub mod world_gui;
pub mod sun_shadow;
pub mod exposure;
pub mod haze;
pub mod highlight;
pub mod forcefield;
pub mod adorn;
pub mod terrain_stream;
pub mod water;
pub mod clouds;
pub mod skin;
pub mod skin_gpu;
pub mod motion;
pub mod upscale;
pub mod wrap;
pub mod hsr;
pub mod lightgrid;
pub mod lightgrid_gpu;
pub mod lightocc;
pub mod bounce;
pub mod mirror;
pub mod lshadow;
pub mod light_cells;
pub mod builtin_packs;
pub mod matpack;
pub mod grass_temporal;
pub mod effects;
pub mod lighting;
pub mod scene;
pub mod studs;
pub mod camera;
pub mod snapshot;

/// Stack size for threads that parse WGSL shaders or emit Metal/SPIR-V/HLSL
/// via `naga`. macOS gives secondary threads 512 KiB by default, which `naga`'s
/// recursive WGSL expression parser overflows on
/// `shaders/scene`.
pub const SHADER_STACK_SIZE: usize = 8 * 1024 * 1024;



#[inline(always)]
pub(crate) fn with_shader_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    f()
}

