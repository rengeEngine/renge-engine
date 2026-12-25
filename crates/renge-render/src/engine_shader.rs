//! The engine's own shaders, made without the counter wgpu writes into every
//! loop of a shader it doesn't trust. On Metal that counter also keeps the
//! compiler from unrolling the loop: without it the scene's lighting is about a
//! sixth cheaper on an M4. The guards on indices stay (no cost to measure).
//! Shaders that come with a game (custom_shader) keep both.

use egui_wgpu::wgpu;

/// A shader module from the engine's own source. `RENGE_SHADER_CHECKS=all`
/// leaves every guard in, to tell a driver's trouble from this.
pub fn engine_shader(device: &wgpu::Device, desc: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule {
    static GUARD_LOOPS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let mut checks = wgpu::ShaderRuntimeChecks::checked();
    checks.force_loop_bounding = *GUARD_LOOPS.get_or_init(|| std::env::var("RENGE_SHADER_CHECKS").is_ok_and(|v| v == "all"));
    // SAFETY: only the engine's own WGSL comes here, and each of its loops
    // counts to a fixed or clamped end.
    unsafe { device.create_shader_module_trusted(desc, checks) }
}
