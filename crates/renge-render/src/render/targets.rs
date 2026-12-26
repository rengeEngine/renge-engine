//! The pictures drawn into, and the ones of other windows and monitors.

use super::*;

pub(super) type StaticRange = (Pass, (usize, usize), u32, u32, usize);

/// Only products of opaque depth can survive a colour change. Keep the
/// key with its target so resizing, switching MSAA, and detached cameras
/// never borrow another view's textures.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct StaticDepthKey {
    pub(super) projection: [[f32; 4]; 4],
    pub(super) camera: Vec3,
    pub(super) ssao: [f32; 4],
    pub(super) static_gen: u64,
    pub(super) terrain_gen: u64,
    pub(super) mesh_gen: u64,
    pub(super) draw_distance: u32,
}

#[derive(Default)]
pub(super) struct DepthHistory {
    pub(super) key: Option<StaticDepthKey>,
    pub(super) ranges: Vec<StaticRange>,
    pub(super) glass: bool,
    pub(super) ao: bool,
}

impl DepthHistory {
    pub(super) fn matches(&self, key: Option<StaticDepthKey>, ranges: &[StaticRange]) -> bool {
        key.is_some() && self.key == key && self.ranges == ranges
    }

    pub(super) fn record(&mut self, key: Option<StaticDepthKey>, ranges: &[StaticRange], glass: bool, ao: bool) {
        self.key = key;
        self.glass = glass;
        self.ao = ao;
        self.ranges.clear();
        if key.is_some() {
            self.ranges.extend_from_slice(ranges);
        }
    }
}

pub(super) struct TargetSsao {
    pub(super) depth_view: wgpu::TextureView,
    pub(super) scene_half_view: wgpu::TextureView,
    pub(super) views: [wgpu::TextureView; 2],
    pub(super) bgs: [wgpu::BindGroup; 5],
    #[allow(dead_code)]
    pub(super) owned_textures: Vec<wgpu::Texture>,
}

pub(super) struct Target {
    pub(super) depth_history: DepthHistory,
    pub(super) samples: u32,
    /// Of the scene, then of the finished picture.
    pub(super) size: [u32; 2],
    pub(super) out: [u32; 2],
    pub(super) msaa: wgpu::TextureView,
    pub(super) depth: wgpu::TextureView,
    /// The resolved scene in Studio's R10G10B10A2_UNORM sqrt encoding.
    pub(super) hdr: wgpu::Texture,
    pub(super) hdr_view: wgpu::TextureView,
    /// The opaque scene's colour, copied for the water / glass split pass.
    pub(super) scene_copy: wgpu::Texture,
    pub(super) water_bg: wgpu::BindGroup,
    /// Lazily allocated secondary MSAA depth buffer for water, layered glass,
    /// and inline effects (avoids ~30 MiB at 4x MSAA on scenes without them).
    pub(super) water_depth: std::sync::OnceLock<wgpu::TextureView>,
    pub(super) water_depth_failed: std::sync::atomic::AtomicBool,
    // OpenGL cannot sample a depth texture attached to the current pass.
    pub(super) gl_layer_depth: std::sync::OnceLock<wgpu::TextureView>,
    pub(super) gl_layer_depth_failed: std::sync::atomic::AtomicBool,
    pub(super) glass_bg: wgpu::BindGroup,
    pub(super) glass_depth: wgpu::TextureView,
    /// Lazily allocated half-resolution SSAO targets and bind groups (avoids
    /// allocating SSAO buffers when SSAO is off and no refractive glass runs).
    pub(super) ssao: std::sync::OnceLock<TargetSsao>,
    pub(super) ssao_failed: std::sync::atomic::AtomicBool,
    /// The tone-mapped image egui shows.
    pub(super) display: wgpu::Texture,
    pub(super) display_view: wgpu::TextureView,
    /// Auxiliary target textures (`msaa` if separate, `depth`, `glass_depth`)
    /// kept so a resize can explicitly `.destroy()` them.
    #[allow(dead_code)]
    pub(super) owned_textures: Vec<wgpu::Texture>,
}

impl Target {
    pub(super) fn water_depth(&self, device: &wgpu::Device) -> Option<&wgpu::TextureView> {
        if let Some(v) = self.water_depth.get() {
            return Some(v);
        }
        if crate::gpu_health::oom_seen()
            || self.water_depth_failed.load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("water surface depth"),
                size: wgpu::Extent3d {
                    width: self.size[0],
                    height: self.size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: self.samples,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("water surface depth", &err.to_string());
            return None;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "water surface depth allocation failed ({}x{}): {err}", self.size[0], self.size[1]);
            self.water_depth_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
        let _ = self.water_depth.set(view);
        self.water_depth.get()
    }

    pub(super) fn gl_layer_depth(&self, device: &wgpu::Device) -> Option<&wgpu::TextureView> {
        if let Some(v) = self.gl_layer_depth.get() {
            return Some(v);
        }
        if crate::gpu_health::oom_seen()
            || self.gl_layer_depth_failed.load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("GL layered depth attachment"),
                size: self.depth.texture().size(),
                mip_level_count: 1,
                sample_count: self.samples,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("GL layered depth attachment", &err.to_string());
            return None;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "GL layered depth allocation failed ({}x{}): {err}", self.size[0], self.size[1]);
            self.gl_layer_depth_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
        let _ = self.gl_layer_depth.set(view);
        self.gl_layer_depth.get()
    }

    pub(super) fn ssao(&self, device: &wgpu::Device, viewport: &ViewportPipelines) -> Option<&TargetSsao> {
        if let Some(s) = self.ssao.get() {
            return Some(s);
        }
        if crate::gpu_health::oom_seen()
            || self.ssao_failed.load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (depth_format, ao_format) = post_float_formats(device);
        let half = [self.size[0].div_ceil(2).max(1), self.size[1].div_ceil(2).max(1)];
        let mut owned_textures = Vec::with_capacity(4);
        let mut half_float = |label: &str, format: wgpu::TextureFormat| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: half[0], height: half[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            owned_textures.push(t);
            v
        };
        let depth_view = half_float("ssao depth", depth_format);
        let scene_half_view = half_float("ssao scene half", wgpu::TextureFormat::Rgba8Unorm);
        let views = [
            half_float("ssao a", ao_format),
            half_float("ssao b", ao_format),
        ];
        let ssao_bg = |label: &str, input: &wgpu::TextureView, scene: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &viewport.ssao_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.depth) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(input) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(scene) },
                ],
            })
        };
        let bgs = [
            ssao_bg("ssao down", &views[1], &self.hdr_view),
            ssao_bg("ssao", &depth_view, &scene_half_view),
            ssao_bg("ssao blur across", &views[0], &scene_half_view),
            ssao_bg("ssao blur down", &views[1], &scene_half_view),
            ssao_bg("ssao apply", &views[0], &scene_half_view),
        ];
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("ssao targets", &err.to_string());
            return None;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "ssao target allocation failed ({}x{}): {err}", half[0], half[1]);
            self.ssao_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
        let _ = self.ssao.set(TargetSsao { depth_view, scene_half_view, views, bgs, owned_textures });
        self.ssao.get()
    }
}

// SSAO stores `(occlusion, linear_depth)` in `Rg16Float` on every backend
// (halving SSAO VRAM and bandwidth with ample precision for [0, 1] occlusion
// and bilateral depth thresholds). Depth snapshots keep `R32Float` on desktop.
pub(super) fn post_float_formats(device: &wgpu::Device) -> (wgpu::TextureFormat, wgpu::TextureFormat) {
    use wgpu::TextureFormat::*;
    if device.adapter_info().backend == wgpu::Backend::Gl
    {
        (R16Float, Rg16Float)
    } else {
        (R32Float, Rg16Float)
    }
}

/// The sample count the startup viewport pipelines (and the env probe and
/// ViewportFrame targets drawn with them) are built for. The 4x shader
/// variant reads the MSAA scene with textureSamples (GL 4.5, or
/// ARB_shader_texture_image_samples, which pre-Skylake Intel drivers lack),
/// and an OpenGL device draws one sample anyway (gpu_caps::sampled_msaa).
pub(super) fn startup_samples(caps: &crate::gpu_caps::GpuCaps) -> u32 {
    if !caps.sampled_msaa() {
        1
    } else {
        SAMPLES
    }
}

pub(super) fn sample_slot(samples: u32) -> usize {
    if samples == SAMPLES { 2 } else { samples as usize - 1 }
}

pub(super) fn supports_two_samples(rs: &egui_wgpu::RenderState) -> bool {
    use wgpu::TextureFormatFeatureFlags as Flags;
    if !rs.device.features().contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        return false;
    }
    [SCENE_FORMAT, DEPTH_FORMAT, crate::highlight::MASK_FORMAT].into_iter().all(|format| {
        let flags = rs.adapter.get_texture_format_features(format).flags;
        flags.sample_count_supported(2)
            && (format == DEPTH_FORMAT || flags.contains(Flags::MULTISAMPLE_RESOLVE))
    })
}

#[derive(Default)]
pub(super) struct ExtraViewportTarget {
    pub(super) water_clock: crate::water::WaterClock,
    pub(super) target: Option<Target>,
    pub(super) texture_id: Option<egui::TextureId>,
    pub(super) postfx_targets: Option<crate::postfx::PostFxTargets>,
    pub(super) scene: Option<ExtraViewportScene>,
    pub(super) vf: vf::ViewportFrameSlot,
    pub(super) exposure: Option<crate::exposure::Exposure>,
}

/// Per-window 3D scene draw state for detached Client windows in multi-window
/// Server & Clients mode. Each Client window keeps its own `items` and baked
/// `StaticLayout` / `static_buf` synced from its own Client `Document` (so
/// client-only parts, `LocalScript` visibility/movement, `LocalTransparencyModifier`,
/// and per-client `Highlight`s render accurately) while sharing all GPU meshes,
/// textures, pipelines, and terrain chunks with the main `Renderer`.
pub(super) struct ExtraViewportScene {
    pub(super) static_buf: wgpu::Buffer,
    pub(super) static_cap: usize,
    pub(super) items: RefMap<Item>,
    pub(super) items_generation: u64,
    pub(super) per_frame: RefSet,
    pub(super) dyn_occluders: RefSet,
    /// `CustomShaders::rev` the items' shader tags are from.
    pub(super) shader_rev: u64,
    pub(super) highlighted_glass: RefSet,
    pub(super) st: StaticLayout,
    pub(super) last_quiet_scan: Instant,
}

impl ExtraViewportScene {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let cap = 1024;
        Self {
            static_buf: Renderer::make_static_buf(device, cap * std::mem::size_of::<InstanceRaw>()),
            static_cap: cap,
            items: RefMap::default(),
            items_generation: 0,
            per_frame: RefSet::default(),
            dyn_occluders: RefSet::default(),
            shader_rev: 0,
            highlighted_glass: RefSet::default(),
            st: StaticLayout::default(),
            last_quiet_scan: Instant::now(),
        }
    }
}

/// Resolves the viewport MSAA sample count. On backends without MSAA, or after an
/// MSAA target allocation itself fails (`msaa_unavailable`), stays at 1×. Low-VRAM
/// GPUs also drop to 1× after any OOM, whereas capable >3 GiB desktop GPUs keep
/// MSAA unless allocating the MSAA viewport target fails.
pub(super) fn effective_viewport_samples(
    requested: u32,
    sampled_msaa: bool,
    msaa_unavailable: bool,
    low_vram: bool,
    oom_seen: bool,
    is_mobile: bool,
) -> u32 {
    if is_mobile || !sampled_msaa || msaa_unavailable || (oom_seen && low_vram) {
        1
    } else {
        requested.max(1)
    }
}

impl Renderer {
    pub(super) fn viewport_samples(&self, rs: &egui_wgpu::RenderState, quality: Option<crate::quality::Profile>, low_detail: bool) -> u32 {
        // Shading detail Low draws one sample a pixel, as Studio does at
        // every quality level up to 16 (quality.rs samples(); a weak GPU's
        // levels): 4x MSAA multiplied the raster, the see-through encode
        // and decode (both per sample) and the resolve.
        let manual = crate::quality::manual_samples(low_detail, SAMPLES);
        let mut samples = quality.map_or(manual, |profile| profile.samples());
        if samples == 2 && !supports_two_samples(rs) {
            samples = 1;
        }
        effective_viewport_samples(
            samples,
            self.caps.sampled_msaa(),
            self.msaa_unavailable,
            self.caps.is_low_vram(),
            crate::gpu_health::oom_seen(),
            false,
        )
    }

    /// Current offscreen viewport render target pixel dimensions, if allocated.
    pub fn target_size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().map(|t| t.out)
    }

    pub(super) fn ensure_target(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], out: [u32; 2], samples: u32) {
        if self.target.as_ref().is_some_and(|t| t.size == size && t.out == out && t.samples == samples) {
            return;
        }
        if self.try_make_target(rs, size, out, samples) {
            return;
        }
        if samples > 1 {
            self.msaa_unavailable = true;
        }
        // Reclaim speculative prewarm textures, optional mip caches, inactive
        // sample-count passes, and old full-res targets so the 1× fallback
        // allocation actually has room.
        egui_wgpu::prewarm::disable_after_oom();
        for pass in self.world_gui.iter_mut().flatten() {
            pass.purge_mips();
        }
        self.postfx.drop_targets();
        if samples > 1 {
            // Free old 4× targets before trying 1× so we don't require both in VRAM at once.
            self.target = None;
            if self.try_make_target(rs, size, out, 1) {
                return;
            }
        } else if self.try_make_target(rs, size, out, 1) {
            return;
        }
        // Keep any existing valid target instead of overwriting it with invalid
        // textures (which would turn the viewport permanently black), and
        // restore its postfx targets/fallback bind group after `drop_targets()`.
        if let Some(t) = self.target.as_ref() {
            self.postfx.rebuild_targets(&rs.device, t.size, t.samples, &t.hdr_view, &t.depth);
        }
    }

    pub(super) fn try_make_target(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], out: [u32; 2], samples: u32) -> bool {
        self.ensure_pipelines(rs, samples);
        let device = &rs.device;
        let viewport = self.pipelines(samples);
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex =
            |label: &str, format: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
        let mut owned_textures: Vec<wgpu::Texture> = Vec::with_capacity(8);
        let hdr = tex(
            "viewport-hdr",
            SCENE_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let hdr_view = hdr.create_view(&Default::default());
        let msaa_view = if samples == 1 {
            hdr_view.clone()
        } else {
            let t = tex("viewport-msaa", SCENE_FORMAT, samples,
                wgpu::TextureUsages::RENDER_ATTACHMENT);
            let v = t.create_view(&Default::default());
            owned_textures.push(t);
            v
        };
        let depth = tex(
            "viewport-depth",
            DEPTH_FORMAT,
            samples,
            // Read by the world GUI and copied for overlapping refractors.
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let scene_copy = tex(
            "viewport-scene-copy",
            SCENE_FORMAT,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let depth_view = depth.create_view(&Default::default());
        owned_textures.push(depth);
        let water_bg = viewport.water.bind(device, &scene_copy.create_view(&Default::default()), &depth_view);
        let (depth_format, _ao_format) = post_float_formats(device);
        let glass_depth_tex = tex("glass depth snapshot", depth_format, 1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let glass_depth = glass_depth_tex.create_view(&Default::default());
        owned_textures.push(glass_depth_tex);
        let scene_copy_view = scene_copy.create_view(&Default::default());
        let glass_entries: Vec<_> = if self.tight {
            Vec::new()
        } else {
            vec![
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&scene_copy_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&glass_depth) },
            ]
        };
        let glass_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass scene snapshot"), layout: &self.glass_layout,
            entries: &glass_entries,
        });
        let display = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport"),
            size: wgpu::Extent3d { width: out[0], height: out[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DISPLAY_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let display_view = display.create_view(&Default::default());
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("viewport target", &err.to_string());
            return false;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "viewport target creation failed ({samples}x {}x{}): {err}", size[0], size[1]);
            return false;
        }
        self.postfx.rebuild_targets(device, size, samples, &hdr_view, &depth_view);
        let mut egui_renderer = rs.renderer.write();
        match self.texture_id {
            Some(id) => egui_renderer.update_egui_texture_from_wgpu_texture(
                device,
                &display_view,
                wgpu::FilterMode::Linear,
                id,
            ),
            None => {
                self.texture_id = Some(egui_renderer.register_native_texture(
                    device,
                    &display_view,
                    wgpu::FilterMode::Linear,
                ))
            }
        }
        self.target = Some(Target {
            depth_history: DepthHistory::default(),
            samples,
            size,
            out,
            msaa: msaa_view,
            depth: depth_view,
            hdr,
            hdr_view,
            scene_copy,
            water_bg,
            water_depth: std::sync::OnceLock::new(),
            water_depth_failed: std::sync::atomic::AtomicBool::new(false),
            gl_layer_depth: std::sync::OnceLock::new(),
            gl_layer_depth_failed: std::sync::atomic::AtomicBool::new(false),
            glass_bg,
            glass_depth,
            ssao: std::sync::OnceLock::new(),
            ssao_failed: std::sync::atomic::AtomicBool::new(false),
            display,
            display_view,
            owned_textures,
        });
        true
    }

    /// The pixel dimensions of the current viewport display target, if rendered.
    pub fn display_size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().map(|t| t.out)
    }

    /// Render a second camera into an independent target, sharing the main scene.
    /// Keep both the pending post pass and its queue submission inside the swap.
    pub fn render_monitor(&mut self, rs: &egui_wgpu::RenderState, slot: u64,
        size: [u32; 2], frame: &Frame<'_>) -> Option<egui::TextureId> {
        self.finish_frame(rs);
        crate::render_thread::wait();
        self.swap_monitor_target(slot);
        self.set_preserve_shadow_cache(true);
        let id = self.render(rs, size, frame);
        self.finish_frame(rs);
        crate::render_thread::wait();
        self.set_preserve_shadow_cache(false);
        self.swap_monitor_target(slot);
        id
    }

    pub(super) fn swap_monitor_target(&mut self, slot: u64) {
        self.motion.away = !self.motion.away;
        let entry = self.extra_viewports.entry(slot).or_default();
        std::mem::swap(&mut self.water_clock, &mut entry.water_clock);
        std::mem::swap(&mut self.target, &mut entry.target);
        std::mem::swap(&mut self.texture_id, &mut entry.texture_id);
        std::mem::swap(&mut self.exposure, &mut entry.exposure);
        self.postfx.swap_targets(&mut entry.postfx_targets);
    }

    /// Activates a persistent per-window render target and 3D scene slot
    /// (`Target`, `egui::TextureId`, `PostFxTargets`, and per-Client
    /// `items`/`StaticLayout`) for a detached Client window.
    /// Pair with `end_extra_viewport(slot)` after `finish_frame` / `draw_highlights`.
    pub fn begin_extra_viewport(&mut self, device: &wgpu::Device, slot: u64) {
        self.motion.away = true;
        let entry = self.extra_viewports.entry(slot).or_default();
        let scene = entry.scene.get_or_insert_with(|| ExtraViewportScene::new(device));
        std::mem::swap(&mut self.water_clock, &mut entry.water_clock);
        std::mem::swap(&mut self.target, &mut entry.target);
        std::mem::swap(&mut self.texture_id, &mut entry.texture_id);
        std::mem::swap(&mut self.exposure, &mut entry.exposure);
        self.postfx.swap_targets(&mut entry.postfx_targets);
        self.vf.swap_slot(&mut entry.vf);
        std::mem::swap(&mut self.static_buf, &mut scene.static_buf);
        std::mem::swap(&mut self.static_cap, &mut scene.static_cap);
        std::mem::swap(&mut self.items, &mut scene.items);
        std::mem::swap(&mut self.items_generation, &mut scene.items_generation);
        std::mem::swap(&mut self.per_frame, &mut scene.per_frame);
        std::mem::swap(&mut self.dyn_occluders, &mut scene.dyn_occluders);
        std::mem::swap(&mut self.shader_rev, &mut scene.shader_rev);
        std::mem::swap(&mut self.highlighted_glass, &mut scene.highlighted_glass);
        std::mem::swap(&mut self.st, &mut scene.st);
        std::mem::swap(&mut self.last_quiet_scan, &mut scene.last_quiet_scan);
        self.cull_scratch.per_frame_key = (u64::MAX, u64::MAX, u64::MAX, usize::MAX);
        self.cull_scratch.dyn_occ_key = (u64::MAX, u64::MAX, u64::MAX, usize::MAX);
        self.cull_scratch.occ_build_key = None;
    }

    /// Restores the Main window's render target and 3D scene after rendering `slot`.
    pub fn end_extra_viewport(&mut self, slot: u64) {
        self.motion.away = false;
        if let Some(entry) = self.extra_viewports.get_mut(&slot) {
            std::mem::swap(&mut self.water_clock, &mut entry.water_clock);
            std::mem::swap(&mut self.target, &mut entry.target);
            std::mem::swap(&mut self.texture_id, &mut entry.texture_id);
            std::mem::swap(&mut self.exposure, &mut entry.exposure);
            self.postfx.swap_targets(&mut entry.postfx_targets);
            self.vf.swap_slot(&mut entry.vf);
            if let Some(scene) = entry.scene.as_mut() {
                std::mem::swap(&mut self.static_buf, &mut scene.static_buf);
                std::mem::swap(&mut self.static_cap, &mut scene.static_cap);
                std::mem::swap(&mut self.items, &mut scene.items);
                std::mem::swap(&mut self.items_generation, &mut scene.items_generation);
                std::mem::swap(&mut self.per_frame, &mut scene.per_frame);
                std::mem::swap(&mut self.dyn_occluders, &mut scene.dyn_occluders);
                std::mem::swap(&mut self.shader_rev, &mut scene.shader_rev);
                std::mem::swap(&mut self.highlighted_glass, &mut scene.highlighted_glass);
                std::mem::swap(&mut self.st, &mut scene.st);
                std::mem::swap(&mut self.last_quiet_scan, &mut scene.last_quiet_scan);
                self.cull_scratch.per_frame_key = (u64::MAX, u64::MAX, u64::MAX, usize::MAX);
                self.cull_scratch.dyn_occ_key = (u64::MAX, u64::MAX, u64::MAX, usize::MAX);
                self.cull_scratch.occ_build_key = None;
            }
        }
    }

    /// Returns the cached `egui::TextureId` for detached viewport `slot`, if
    /// rendered at least once (used to reuse last frame's 3D pixels on
    /// unfocused background windows without re-running GPU passes).
    pub fn extra_viewport_texture(&self, slot: u64) -> Option<egui::TextureId> {
        self.extra_viewports.get(&slot).and_then(|e| e.texture_id)
    }

    /// Keeps the focused window's sun shadow cascade cache warm when an
    /// unfocused window renders with `shadows == false`.
    pub fn set_preserve_shadow_cache(&mut self, on: bool) {
        self.preserve_shadow_cache = on;
    }

    /// Frees all per-window Client render targets and egui textures (called
    /// when multi-client Play stops).
    pub fn clear_extra_displays(&mut self, rs: &egui_wgpu::RenderState) {
        if self.extra_viewports.is_empty() {
            return;
        }
        let mut drained: Vec<ExtraViewportTarget> = self.extra_viewports.drain().map(|(_, d)| d).collect();
        for d in &mut drained {
            d.vf.clear_all(rs);
        }
        let mut egui_renderer = rs.renderer.write();
        for d in drained {
            if let Some(id) = d.texture_id {
                egui_renderer.free_texture(&id);
            }
        }
    }

    /// Frees one disconnected Client window's render target and egui texture.
    pub fn drop_extra_viewport(&mut self, rs: &egui_wgpu::RenderState, slot: u64) {
        if let Some(mut d) = self.extra_viewports.remove(&slot) {
            d.vf.clear_all(rs);
            if let Some(id) = d.texture_id {
                rs.renderer.write().free_texture(&id);
            }
        }
    }
}
