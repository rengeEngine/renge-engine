//! Shadow maps of the lamps: which are drawn this frame, and their blur.

use super::*;

/// EVSM moments of the local light shadow maps (Studio's warps of 5.54 keep
/// e^(2·5.54) under half float's 65504).
pub(super) const LSHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Linear normalized depth (`lin ∈ [0, 1]`) for local light static caches and
/// scratch compositing: 2 bytes/px (4× smaller than `Rgba16Float` moments) while
/// supporting partial per-face copies and `Min` blending on every backend.
pub(crate) const LSHADOW_LIN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// One face's uniforms for the light shadow pass, at a dynamic offset.
pub(super) const LSHADOW_FACE_STRIDE: u64 = 256;

/// One blur pass's uniforms for a local light shadow face, at a dynamic offset.
pub(super) const LSHADOW_BLUR_STRIDE: u64 = 256;

/// Tiles across each side of the local light shadow scratch atlas (2 × 2 = 4 faces per chunk).
pub(super) const LSHADOW_BLUR_GRID: u32 = 2;

/// Floats per ShadowSlot (shaders/scene): 6 view-projections, pos, fade.
pub(super) const LSHADOW_SLOT_FLOATS: usize = 6 * 16 + 4 + 4;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct LBlurRaw {
    /// [tile_x, tile_y, face_px, 0.0] in scratch `work_lin` / `blur` texels.
    pub(super) tile_rect: [f32; 4],
    /// [atlas_x, atlas_y, 0.0, 0.0] in `moments_tex` atlas texels.
    pub(super) atlas_rect: [f32; 4],
    /// H-blur integer tap weights: [center, ±1, ±2, ±3] (Studio EVSM_H_WEIGHTS).
    pub(super) hw: [f32; 4],
    /// V-blur bilinear tap weights: [center, ±o1, ±o2, ±o3] (Studio EVSM_V_WEIGHTS).
    pub(super) vw: [f32; 4],
    /// V-blur bilinear tap offsets: [o1, o2, o3, 0.0] (Studio EVSM_V_OFFSETS).
    pub(super) vo: [f32; 4],
}

/// Separable EVSM Gaussian weights & offsets for local light shadow faces,
/// scaled by `Lighting.ShadowSoftness`: `0.0` produces an identity (unblurred)
/// kernel, `0.0..0.2` smoothly interpolates from identity to the default kernel,
/// and `>= 0.2` uses the full level-3 (`>= 256 px`) or level-2 (`< 256 px`) filter.
pub(super) fn lshadow_blur_kernel(face_px: u32, softness: f32) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let s = if softness.is_finite() {
        softness.clamp(0.0, renge_core::mech::SHADOW_SOFTNESS_MAX)
    } else {
        0.0
    };
    if s <= 0.0 {
        return ([1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.0; 4]);
    }
    let (target_hw, target_vw, vo) = if face_px >= 256 {
        // EVSM level 3 (7-tap Gaussian): H integer taps + V bilinear pairs.
        (
            [0.312_805_47, 0.234_604_1, 0.093_841_64, 0.015_151_52],
            [0.322_580_64, 0.338_709_68, 0.0, 0.0],
            [1.285_714_3, 0.0, 0.0, 0.0],
        )
    } else {
        // EVSM level 2 (5-tap binomial [1,4,6,4,1]/16).
        (
            [0.375, 0.25, 0.0625, 0.0],
            [0.375, 0.3125, 0.0, 0.0],
            [1.2, 0.0, 0.0, 0.0],
        )
    };
    let t = (s / renge_core::mech::SHADOW_SOFTNESS).clamp(0.0, 1.0);
    if t >= 1.0 {
        return (target_hw, target_vw, vo);
    }
    let hw = [
        1.0 + t * (target_hw[0] - 1.0),
        t * target_hw[1],
        t * target_hw[2],
        t * target_hw[3],
    ];
    let vw = [
        1.0 + t * (target_vw[0] - 1.0),
        t * target_vw[1],
        t * target_vw[2],
        t * target_vw[3],
    ];
    (hw, vw, vo)
}

pub(super) const LSHADOW_BLUR_WGSL: &str = r#"
struct LBlurPass {
    tile_rect: vec4<f32>,
    atlas_rect: vec4<f32>,
    hw: vec4<f32>,
    vw: vec4<f32>,
    vo: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: LBlurPass;
@group(0) @binding(1) var lin_tex: texture_2d<f32>;
@group(1) @binding(0) var moments_tex: texture_2d<f32>;
@group(1) @binding(1) var moments_sampler: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

fn lmoments(px: vec2<i32>, lo: vec2<i32>, hi: vec2<i32>) -> vec4<f32> {
    let lin = textureLoad(lin_tex, clamp(px, lo, hi), 0).r;
    let z = 2.0 * clamp(lin, 0.0, 1.0) - 1.0;
    let ep = exp(EVSM_POS_EXP * z);
    let en = -exp(-EVSM_NEG_EXP * z);
    return vec4<f32>(ep, ep * ep, en, en * en);
}

// Depth-to-EVSM horizontal blur across integer linear-depth taps (Studio ShadowEvsmHBlurDFS).
@fragment
fn fs_h(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let lo = vec2<i32>(i32(u.tile_rect.x), i32(u.tile_rect.y));
    let hi = lo + vec2<i32>(i32(u.tile_rect.z) - 1);
    let px = vec2<i32>(floor(p.xy));
    var sum = lmoments(px, lo, hi) * u.hw.x;
    if (u.hw.y > 0.0) {
        sum += (lmoments(px + vec2<i32>(1, 0), lo, hi) + lmoments(px - vec2<i32>(1, 0), lo, hi)) * u.hw.y;
    }
    if (u.hw.z > 0.0) {
        sum += (lmoments(px + vec2<i32>(2, 0), lo, hi) + lmoments(px - vec2<i32>(2, 0), lo, hi)) * u.hw.z;
    }
    if (u.hw.w > 0.0) {
        sum += (lmoments(px + vec2<i32>(3, 0), lo, hi) + lmoments(px - vec2<i32>(3, 0), lo, hi)) * u.hw.w;
    }
    return sum;
}

// Vertical EVSM blur with bilinear tap pairs into the final atlas (Studio ShadowEvsmVBlurLFS).
@fragment
fn fs_v(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let inv_size = 1.0 / vec2<f32>(textureDimensions(moments_tex));
    let local = p.xy - u.atlas_rect.xy;
    let lo = vec2<f32>(0.5);
    let hi = vec2<f32>(u.tile_rect.z - 0.5);
    var sum = textureSampleLevel(moments_tex, moments_sampler, (u.tile_rect.xy + clamp(local, lo, hi)) * inv_size, 0.0) * u.vw.x;
    if (u.vw.y > 0.0) {
        let d = vec2<f32>(0.0, u.vo.x);
        let a = (u.tile_rect.xy + clamp(local + d, lo, hi)) * inv_size;
        let b = (u.tile_rect.xy + clamp(local - d, lo, hi)) * inv_size;
        sum += (textureSampleLevel(moments_tex, moments_sampler, a, 0.0) + textureSampleLevel(moments_tex, moments_sampler, b, 0.0)) * u.vw.y;
    }
    if (u.vw.z > 0.0) {
        let d = vec2<f32>(0.0, u.vo.y);
        let a = (u.tile_rect.xy + clamp(local + d, lo, hi)) * inv_size;
        let b = (u.tile_rect.xy + clamp(local - d, lo, hi)) * inv_size;
        sum += (textureSampleLevel(moments_tex, moments_sampler, a, 0.0) + textureSampleLevel(moments_tex, moments_sampler, b, 0.0)) * u.vw.z;
    }
    if (u.vw.w > 0.0) {
        let d = vec2<f32>(0.0, u.vo.z);
        let a = (u.tile_rect.xy + clamp(local + d, lo, hi)) * inv_size;
        let b = (u.tile_rect.xy + clamp(local - d, lo, hi)) * inv_size;
        sum += (textureSampleLevel(moments_tex, moments_sampler, a, 0.0) + textureSampleLevel(moments_tex, moments_sampler, b, 0.0)) * u.vw.w;
    }
    return sum;
}
"#;

/// Compact 4×4 big-face scratch workspace (`1024²` on desktop, `512²` on weak/web)
/// shared across static-caster rasterization, mover compositing, and separable
/// EVSM warp+blur so we never allocate a full-atlas depth buffer or duplicate
/// `Rgba16Float` static atlas.
pub(super) struct LShadowWork {
    pub(super) lin_tex: wgpu::Texture,
    pub(super) lin_view: wgpu::TextureView,
    pub(super) depth_view: wgpu::TextureView,
    pub(super) _blur_tex: wgpu::Texture,
    pub(super) blur_view: wgpu::TextureView,
    pub(super) buf: wgpu::Buffer,
    pub(super) h_bg: wgpu::BindGroup,
    pub(super) pass_bg: wgpu::BindGroup,
    pub(super) v_bg: wgpu::BindGroup,
    pub(super) h_pipe: wgpu::RenderPipeline,
    pub(super) v_pipe: wgpu::RenderPipeline,
}

/// The local light shadow atlas for Realistic lighting: the faces as
/// sampled (`moments`, blurred EVSM `Rgba16Float`), and each face's static
/// casters cached as 16-bit linear depth (`statics`, `R16Float`), composited
/// with moving casters in the compact `work` scratch grid and filtered via
/// separable EVSM blur (lshadow.rs).
pub struct LightShadows {
    pub(super) _moments_tex: wgpu::Texture,
    pub(super) moments_view: wgpu::TextureView,
    pub(super) statics_tex: wgpu::Texture,
    pub(super) sampler: wgpu::Sampler,
    /// Atlas texture side in texels (`LSHADOW_ATLAS * scale`).
    pub(super) atlas_side: u32,
    /// Small face side in texels (`LSHADOW_FACE * scale`); big faces are `unit * 2`.
    pub(super) unit: u32,
    /// Compact scratch depth + linear-depth + separable EVSM blur resources (None when disabled).
    pub(super) work: Option<LShadowWork>,
    /// ShadowSlot per light (6 view-projections, position and signed inverse far distance, fade).
    pub(super) slots_buf: wgpu::Buffer,
    /// What slots_buf holds.
    pub(super) slot_data: Vec<f32>,
    /// LFace per face, read at a dynamic offset.
    pub(super) face_buf: wgpu::Buffer,
    pub(super) face_layout: wgpu::BindGroupLayout,
    pub(super) face_bg: wgpu::BindGroup,
    /// Which faces to redraw (lshadow.rs).
    pub(super) planner: crate::lshadow::Planner,
    /// Where each light's faces sit, and each slot's Studio chart size.
    pub(super) atlas: crate::lshadow::Atlas,
    pub(super) sizes: Vec<crate::lshadow::ChartSize>,
    /// Target atlas scale (1 or 2) used when lazily allocating the atlas.
    pub(super) desired_scale: u32,
    /// True once the full-size atlas + scratch workspace are allocated.
    pub(super) allocated: bool,
    /// True when the atlas is a 1x1 dummy (OpenGL); never render into it.
    pub(super) disabled: bool,
}

impl LightShadows {
    pub(super) fn make_tex(device: &wgpu::Device, label: &str, side: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    pub(super) fn new(device: &wgpu::Device, caps: &crate::gpu_caps::GpuCaps, reduced: bool, storage_buffers: bool) -> Self {
        // Reduced-binding devices skip the local light shadow atlas entirely.
        // Capable devices start with a 1x1 dummy and allocate the full atlas
        // lazily on the first frame with an active shadowed local light, saving
        // ~165-175 MiB of VRAM on outdoor / daylight places.
        let desired_scale = if !reduced
            && !renge_core::renge_settings::weak_gpu()
            && caps.device_type != wgpu::DeviceType::Cpu
            && caps.limits.max_texture_dimension_2d >= renge_core::mech::LSHADOW_ATLAS * 2
        {
            2u32
        } else {
            1u32
        };
        let disabled = reduced;
        use wgpu::TextureUsages as U;
        let moments_tex = Self::make_tex(device, "light shadow moments", 1, LSHADOW_FORMAT, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        let statics_tex = Self::make_tex(device, "light shadow statics", 1, LSHADOW_LIN_FORMAT, U::COPY_SRC | U::COPY_DST);
        let moments_view = moments_tex.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let n = renge_core::mech::LSHADOW_MAX_LIGHTS.max(1);
        let slots_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light shadow slots"),
            size: if storage_buffers { (n * LSHADOW_SLOT_FLOATS * 4) as u64 } else { 16 },
            usage: if storage_buffers {
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST
            } else {
                wgpu::BufferUsages::COPY_DST
            },
            mapped_at_creation: false,
        });
        let face_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light shadow faces"),
            size: n as u64 * 6 * LSHADOW_FACE_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let face_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("light shadow face"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(96),
                },
                count: None,
            }],
        });
        let face_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light shadow face"),
            layout: &face_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &face_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(96),
                }),
            }],
        });
        Self {
            _moments_tex: moments_tex,
            moments_view,
            statics_tex,
            sampler,
            atlas_side: 1,
            unit: renge_core::mech::LSHADOW_FACE * desired_scale,
            work: None,
            slots_buf,
            slot_data: vec![0.0; n * LSHADOW_SLOT_FLOATS],
            face_buf,
            face_layout,
            face_bg,
            planner: Default::default(),
            atlas: crate::lshadow::Atlas::new(0, 0),
            sizes: Vec::new(),
            desired_scale,
            allocated: false,
            disabled,
        }
    }

    /// How many times bigger the maps are than the least; other ones are made
    /// when a lamp next needs them.
    pub(super) fn set_scale(&mut self, caps: &crate::gpu_caps::GpuCaps, scale: u32) {
        // (a card that got the smallest at the start keeps it)
        if self.disabled || self.desired_scale <= 1 || crate::gpu_health::oom_seen() {
            return;
        }
        let most = caps.limits.max_texture_dimension_2d / renge_core::mech::LSHADOW_ATLAS;
        let scale = scale.min(most).max(renge_core::mech::LSHADOW_SCALE[0]);
        if scale != self.desired_scale {
            self.desired_scale = scale;
            self.allocated = false;
        }
    }

    /// Lazily allocates the full local-light shadow atlas + scratch blur
    /// workspace on first use. Returns `true` if `moments_view` changed and
    /// `globals_bg` must be rebound.
    pub(super) fn ensure_allocated(&mut self, device: &wgpu::Device) -> bool {
        if self.disabled || self.allocated {
            return false;
        }
        use wgpu::TextureUsages as U;
        let mut scale = if crate::gpu_health::oom_seen() { 1 } else { self.desired_scale };
        let mut disabled = false;
        let (side, unit, moments_tex, statics_tex, work_texs) = loop {
            let side = if disabled { 1 } else { renge_core::mech::LSHADOW_ATLAS * scale };
            let unit = renge_core::mech::LSHADOW_FACE * scale;
            let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let moments_tex = Self::make_tex(device, "light shadow moments", side, LSHADOW_FORMAT, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
            let statics_tex = Self::make_tex(device, "light shadow statics", side, LSHADOW_LIN_FORMAT, U::COPY_SRC | U::COPY_DST);
            let work_texs = if disabled {
                None
            } else {
                let work_side = (unit * 2) * LSHADOW_BLUR_GRID;
                let lin_tex = Self::make_tex(
                    device,
                    "light shadow work lin",
                    work_side,
                    LSHADOW_LIN_FORMAT,
                    U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC | U::COPY_DST,
                );
                let depth_tex = Self::make_tex(device, "light shadow work depth", work_side, DEPTH_FORMAT, U::RENDER_ATTACHMENT);
                let blur_tex = Self::make_tex(device, "light shadow blur", work_side, LSHADOW_FORMAT, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
                Some((lin_tex, depth_tex, blur_tex))
            };
            let val_err = crate::gpu_caps::pop_error_scope(val_scope);
            let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
            if let Some(err) = oom_err {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("light shadow atlas", &err.to_string());
                if !disabled && scale > 1 {
                    scale = 1;
                    continue;
                }
                if !disabled {
                    disabled = true;
                    continue;
                }
            } else if let Some(err) = val_err {
                log::warn!(target: "renge::gpu", "light shadow atlas allocation failed (scale={scale}, disabled={disabled}): {err}");
                if !disabled && scale > 1 {
                    scale = 1;
                    continue;
                }
                if !disabled {
                    disabled = true;
                    continue;
                }
            }
            break (side, unit, moments_tex, statics_tex, work_texs);
        };
        if disabled {
            self.disabled = true;
            return false;
        }
        let n = renge_core::mech::LSHADOW_MAX_LIGHTS.max(1);
        let work = work_texs.map(|(lin_tex, depth_tex, blur_tex)| {
            let lin_view = lin_tex.create_view(&Default::default());
            let depth_view = depth_tex.create_view(&Default::default());
            let blur_view = blur_tex.create_view(&Default::default());
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("light shadow blur passes"),
                size: (n as u64 * 6) * LSHADOW_BLUR_STRIDE,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let pass_entry = wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<LBlurRaw>() as u64),
                },
                count: None,
            };
            let pass_binding = wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<LBlurRaw>() as u64),
                }),
            };
            let pass_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("light shadow blur pass"),
                entries: &[pass_entry],
            });
            let h_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("light shadow blur h"),
                entries: &[
                    pass_entry,
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
            let v_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("light shadow blur v"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            let h_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("light shadow blur h"),
                layout: &h_bgl,
                entries: &[
                    pass_binding.clone(),
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&lin_view) },
                ],
            });
            let pass_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("light shadow blur pass"),
                layout: &pass_bgl,
                entries: &[pass_binding],
            });
            let v_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("light shadow blur v"),
                layout: &v_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&blur_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            let module = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
                label: Some("light shadow blur"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::gpu_caps::shader_for(
                        device,
                        &format!(
                            "const EVSM_POS_EXP: f32 = {:?};\nconst EVSM_NEG_EXP: f32 = {:?};\n{LSHADOW_BLUR_WGSL}",
                            renge_core::mech::EVSM_POS_EXP,
                            renge_core::mech::EVSM_NEG_EXP
                        ),
                    )
                    .into(),
                ),
            });
            let make_pipe = |label: &str, entry: &str, layouts: &[Option<&wgpu::BindGroupLayout>]| {
                let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(label),
                    bind_group_layouts: layouts,
                    immediate_size: 0,
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipe_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(LSHADOW_FORMAT.into())],
                    }),
                    multiview_mask: None,
                    cache: crate::pipeline_cache::current(),
                })
            };
            let h_pipe = make_pipe("light shadow blur h", "fs_h", &[Some(&h_bgl)]);
            let v_pipe = make_pipe("light shadow blur v", "fs_v", &[Some(&pass_bgl), Some(&v_bgl)]);
            LShadowWork { lin_tex, lin_view, depth_view, _blur_tex: blur_tex, blur_view, buf, h_bg, pass_bg, v_bg, h_pipe, v_pipe }
        });
        self.moments_view = moments_tex.create_view(&Default::default());
        self._moments_tex = moments_tex;
        self.statics_tex = statics_tex;
        self.atlas_side = side;
        self.unit = unit;
        self.work = work;
        self.atlas = crate::lshadow::Atlas::new((side / (unit * 3)) as usize, (side / (unit * 2)) as usize);
        self.planner = Default::default();
        self.sizes.clear();
        self.allocated = true;
        true
    }

    /// Releases the large local-light shadow atlas back to 1x1 dummies when
    /// clearing/unloading a place. Returns `true` if `globals_bg` must be rebound.
    pub(super) fn release(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if !self.allocated {
            return false;
        }
        use wgpu::TextureUsages as U;
        let moments_tex = Self::make_tex(device, "light shadow moments", 1, LSHADOW_FORMAT, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        let statics_tex = Self::make_tex(device, "light shadow statics", 1, LSHADOW_LIN_FORMAT, U::COPY_SRC | U::COPY_DST);
        self.moments_view = moments_tex.create_view(&Default::default());
        let old_moments = std::mem::replace(&mut self._moments_tex, moments_tex);
        let old_statics = std::mem::replace(&mut self.statics_tex, statics_tex);
        let old_work = self.work.take();
        drop((old_moments, old_statics, old_work));
        self.atlas_side = 1;
        self.atlas = crate::lshadow::Atlas::new(0, 0);
        self.planner = Default::default();
        self.sizes.clear();
        self.slot_data.fill(0.0);
        queue.write_buffer(&self.slots_buf, 0, bytemuck::cast_slice(&self.slot_data));
        self.allocated = false;
        true
    }

    /// The six face view-projections of a light: 93° frusta (Studio's
    /// 1/0.94896), near LSHADOW_NEAR, far its Range.
    pub(super) fn faces(pos: Vec3, range: f32) -> [(Mat4, Vec3); 6] {
        let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
        let fov = 2.0 * renge_core::mech::LSHADOW_TAN_HALF_FOV.atan();
        let proj = Mat4::perspective_rh(fov, 1.0, renge_core::mech::LSHADOW_NEAR, range.max(renge_core::mech::LSHADOW_NEAR * 2.0));
        axes.map(|a| {
            let up = if a.y.abs() > 0.5 { Vec3::Z } else { Vec3::Y };
            (proj * Mat4::look_to_rh(pos, a, up), a)
        })
    }

    /// A directional SurfaceLight projects from a virtual point behind the
    /// emitting rectangle. The near plane is the rectangle itself.
    pub(super) fn surface_face(light: &LightRaw, pos: Vec3, range: f32) -> Option<(Mat4, Vec3, Vec3, f32)> {
        let cos_half = light.dir[3];
        let half_extent = light.surface_u[3].max(light.surface_v[3]);
        if light.color[3] < 1.5 || !(0.0 < cos_half && cos_half < 1.0) || half_extent <= 0.0 {
            return None;
        }
        let half_angle = cos_half.acos();
        let near = (half_extent / half_angle.tan()).max(renge_core::mech::LSHADOW_NEAR);
        let far = near + range;
        if far <= near {
            return None;
        }
        let axis = Vec3::from_slice(&light.dir[..3]);
        let up = Vec3::from_slice(&light.surface_v[..3]);
        let origin = pos - axis * near;
        let vp = Mat4::perspective_rh(2.0 * half_angle, 1.0, near, far)
            * Mat4::look_to_rh(origin, axis, up);
        Some((vp, axis, origin, far.recip()))
    }
}

/// Seconds since the first light shadow was planned (lshadow.rs fades).
pub(super) fn lshadow_clock() -> f64 {
    static T0: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    T0.elapsed().as_secs_f64()
}
