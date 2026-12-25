//! The arrays the materials' maps are kept in, and the studs.

use super::*;

/// Neutral fallback texels for an unpopulated 1×1 `MaterialArrays` stub:
/// opaque white albedo, flat tangent normal `(0, 0, 1)` + Plastic-like
/// roughness (`163/255 ≈ 0.64`) + non-metal `0`, and zero emission/tint.
pub(super) const NEUTRAL_MATERIAL_ALBEDO: [u8; 4] = [255, 255, 255, 255];

pub(super) const NEUTRAL_MATERIAL_SURFACE: [u8; 4] = [128, 128, 163, 0];
pub(super) const NEUTRAL_MATERIAL_EMISSION: [u8; 2] = [0, 0];

/// Layers with their own Studio material constants in `MaterialArrays::params`.
pub(super) const MAT_PARAM_LAYERS: usize = 256;

/// Compact material parameter capacity for GPUs with a 16 KiB uniform binding
/// limit (`128 * 5 + 256 = 896` vec4 = 14,336 B < 16 KiB, omitting the 16 KiB
/// Wang table in favor of a deterministic hash).
pub(super) const MAT_PARAM_LAYERS_COMPACT: usize = 128;

pub(super) const FULL_MAT_PARAMS_BYTES: u64 = ((MAT_PARAM_LAYERS * 5 + 256 + 1024) * 16) as u64;

pub(super) fn full_mat_params(caps: &crate::gpu_caps::GpuCaps) -> bool {
    caps.limits.max_uniform_buffer_binding_size >= FULL_MAT_PARAMS_BYTES
}

/// Two RGBA8 texture arrays of material maps (layer = pack), mipmapped, and
/// the part shader's per-layer material constants (shader `mat_params`):
/// 5 vec4 per layer: detail/tiling, noise/type, far tiling/emissive R,
/// cutoffs/emissive G, cutoff scales/emissive B; then Studio's 32²
/// noise and (when uniform budget >= 40 KiB) 128² Wang index, packed as
/// exact integers in f32 lanes.
pub(super) struct MaterialArrays {
    pub(super) albedo: wgpu::Texture,
    pub(super) surface: wgpu::Texture,
    pub(super) emission: wgpu::Texture,
    pub(super) albedo_view: wgpu::TextureView,
    pub(super) surface_view: wgpu::TextureView,
    pub(super) emission_view: wgpu::TextureView,
    pub(super) size: u32,
    pub(super) capacity: u32,
    pub(super) layers: std::collections::HashMap<u64, u32>,
    pub(super) cpu: Vec<std::sync::Arc<crate::matpack::Maps>>,
    pub(super) param_layers: usize,
    pub(super) params: Vec<[f32; 4]>,
    pub(super) params_buf: wgpu::Buffer,
}

impl MaterialArrays {
    /// The default constants: no detail map, textureTiling 1, tiled; noise.
    pub(super) fn default_params(full: bool) -> (usize, Vec<[f32; 4]>) {
        let param_layers = if full { MAT_PARAM_LAYERS } else { MAT_PARAM_LAYERS_COMPACT };
        let wang = if full { 1024 } else { 0 };
        let mut p = Vec::with_capacity(param_layers * 5 + 256 + wang);
        for _ in 0..param_layers {
            p.push([-1.0, 0.0, 0.0, 1.0]);
            p.push([0.0, 0.0, 4.0, 1.0]);
            p.push([1.0, 1.0, 1.0, 0.0]);
            p.push([0.0; 4]);
            p.push([1.0, 1.0, 1.0, 0.0]);
        }
        p.extend(crate::matpack::detile_noise().chunks(4).map(|c| [c[0], c[1], c[2], c[3]]));
        if full {
            p.extend(crate::matpack::wang_index());
        }
        (param_layers, p)
    }

    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, size: u32, capacity: u32, full: bool) -> Self {
        let (param_layers, params) = Self::default_params(full);
        let mats = Self::with_params(device, size, capacity, param_layers, params);
        if size == 1 {
            mats.write_neutral_stub(queue);
        }
        mats
    }

    /// Populates a 1×1 placeholder array with neutral white albedo, flat
    /// normal, mid roughness, and zero metalness/emission so sampling an
    /// unpopulated stub never produces pure-black or zero-roughness chrome.
    pub(super) fn write_neutral_stub(&self, queue: &wgpu::Queue) {
        if self.size != 1 {
            return;
        }
        let layers = self.albedo.depth_or_array_layers();
        for layer in 0..layers {
            for (tex, px, bpr) in [
                (&self.albedo, &NEUTRAL_MATERIAL_ALBEDO[..], 4u32),
                (&self.surface, &NEUTRAL_MATERIAL_SURFACE[..], 4u32),
                (&self.emission, &NEUTRAL_MATERIAL_EMISSION[..], 2u32),
            ] {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                        aspect: wgpu::TextureAspect::All,
                    },
                    px,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bpr),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                );
            }
        }
    }

    pub(super) fn with_params(device: &wgpu::Device, size: u32, capacity: u32, param_layers: usize, params: Vec<[f32; 4]>) -> Self {
        let layers = crate::gpu_caps::safe_d2_array_layers(device, capacity);
        let make = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: layers,
                },
                mip_level_count: mip_levels(size, size),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                // (COPY_SRC: growing the arrays copies the layers across;
                // RENDER_ATTACHMENT: GPU mipmap generation for non-ACR packs)
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let view = |t: &wgpu::Texture| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let albedo = make("material albedo", wgpu::TextureFormat::Rgba8Unorm);
        let surface = make("material surface", wgpu::TextureFormat::Rgba8Unorm);
        let emission = make("material emission and tint", wgpu::TextureFormat::Rg8Unorm);
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("material params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        MaterialArrays {
            albedo_view: view(&albedo),
            surface_view: view(&surface),
            emission_view: view(&emission),
            albedo,
            surface,
            emission,
            size,
            capacity,
            layers: Default::default(),
            cpu: Vec::new(),
            param_layers,
            params,
            params_buf,
        }
    }

    /// Allocates material arrays inside `OutOfMemory` + `Validation` error
    /// scopes so a failed grow never replaces valid arrays or poisons
    /// `globals_bg` (which would drop every viewport command buffer).
    pub(super) fn try_with_params(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        capacity: u32,
        param_layers: usize,
        params: Vec<[f32; 4]>,
    ) -> Result<Self, (Vec<[f32; 4]>, String)> {
        let layers = crate::gpu_caps::safe_d2_array_layers(device, capacity);
        let params_bytes = bytemuck::cast_slice(&params);
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let make = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: layers,
                },
                mip_level_count: mip_levels(size, size),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let albedo = make("material albedo", wgpu::TextureFormat::Rgba8Unorm);
        let surface = make("material surface", wgpu::TextureFormat::Rgba8Unorm);
        let emission = make("material emission and tint", wgpu::TextureFormat::Rg8Unorm);
        let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("material params"),
            size: (params_bytes.len() as u64).max(wgpu::COPY_BUFFER_ALIGNMENT),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            return Err((params, err.to_string()));
        }
        if let Some(err) = val_err {
            return Err((params, err.to_string()));
        }
        if !params_bytes.is_empty() {
            queue.write_buffer(&params_buf, 0, params_bytes);
        }
        let view = |t: &wgpu::Texture| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let mats = MaterialArrays {
            albedo_view: view(&albedo),
            surface_view: view(&surface),
            emission_view: view(&emission),
            albedo,
            surface,
            emission,
            size,
            capacity,
            layers: Default::default(),
            cpu: Vec::new(),
            param_layers,
            params,
            params_buf,
        };
        if size == 1 {
            mats.write_neutral_stub(queue);
        }
        Ok(mats)
    }

    /// Copies `from`'s first `layers` layers (every mip) into these arrays.
    /// Supports both same-size copies and power-of-two downsampling
    /// (`from.size >= self.size`) by copying from `from`'s matching mip tail
    /// (`src_mip = dst_mip + mip_shift`), so compacting material resolution
    /// under VRAM pressure preserves every already-uploaded material layer
    /// instead of leaving them zero-initialized.
    pub(super) fn copy_layers(&self, device: &wgpu::Device, queue: &wgpu::Queue, from: &MaterialArrays, layers: u32) -> bool {
        if layers == 0 {
            return true;
        }
        if from.size < self.size
            || !from.size.is_power_of_two()
            || !self.size.is_power_of_two()
        {
            return false;
        }
        let mip_shift = (from.size / self.size).trailing_zeros();
        let dst_mips = mip_levels(self.size, self.size);
        let src_mips = mip_levels(from.size, from.size);
        if mip_shift + dst_mips > src_mips {
            return false;
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("material arrays grow") });
        for (src, dst) in [(&from.albedo, &self.albedo), (&from.surface, &self.surface), (&from.emission, &self.emission)] {
            for dst_mip in 0..dst_mips {
                let src_mip = dst_mip + mip_shift;
                let side = (self.size >> dst_mip).max(1);
                let src_loc = wgpu::TexelCopyTextureInfo {
                    texture: src,
                    mip_level: src_mip,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                };
                let dst_loc = wgpu::TexelCopyTextureInfo {
                    texture: dst,
                    mip_level: dst_mip,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                };
                enc.copy_texture_to_texture(src_loc, dst_loc, wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers });
            }
        }
        queue.submit(Some(enc.finish()));
        true
    }

    pub(super) fn upload(
        &self,
        queue: &wgpu::Queue,
        layer: u32,
        maps: &crate::matpack::Pixels,
        pending_mips: &mut Vec<egui_wgpu::mipgen::MipJob>,
    ) {
        let base_texels = (maps.size * maps.size) as usize;
        for (tex, data, channels, mode) in [
            (&self.albedo, &maps.albedo, 4u32, egui_wgpu::mipgen::MipMode::Squared),
            (&self.surface, &maps.surface, 4u32, egui_wgpu::mipgen::MipMode::Linear),
            (&self.emission, &maps.emission_tint, 2u32, egui_wgpu::mipgen::MipMode::Linear),
        ] {
            let level0_bytes = base_texels * channels as usize;
            if data.len() == level0_bytes {
                // Non-ACR / MaterialVariant pack: upload level 0 only and generate mips on GPU.
                let level0: std::borrow::Cow<'_, [u8]> = if self.size == maps.size {
                    std::borrow::Cow::Borrowed(data)
                } else {
                    std::borrow::Cow::Owned(downscale_material_level0(
                        maps.size,
                        self.size,
                        channels,
                        mode == egui_wgpu::mipgen::MipMode::Squared,
                        data,
                    ))
                };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &level0,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(self.size * channels),
                        rows_per_image: Some(self.size),
                    },
                    wgpu::Extent3d {
                        width: self.size,
                        height: self.size,
                        depth_or_array_layers: 1,
                    },
                );
                if tex.mip_level_count() > 1 {
                    pending_mips.push(egui_wgpu::mipgen::MipJob {
                        texture: tex.clone(),
                        array_layer: layer,
                        mode,
                        dirty: None,
                    });
                }
                continue;
            }
            for (mip, (at, size)) in crate::matpack::mip_levels()
                .into_iter()
                .filter(|&(_, s)| s <= self.size)
                .enumerate()
            {
                let at = at / (4 / channels) as usize;
                let bytes = (size * size * channels) as usize;
                let Some(level) = data.get(at..at + bytes) else {
                    break;
                };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    level,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size * channels),
                        rows_per_image: Some(size),
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }
}

/// Ordered `(size, capacity)` attempts for growing `MaterialArrays` under
/// memory pressure: tries the requested `(start_size, cap)` first, then
/// tighter capacity, then halved power-of-two face sizes down to 128 px.
/// For already-populated arrays (`cur_size > 1`), `start_size` is clamped to
/// `cur_size` so `copy_layers` can always preserve existing layers via
/// mip-shifted GPU copies.
pub(super) fn material_grow_candidates(cur_size: u32, target_size: u32, need: u32, cap: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::with_capacity(6);
    let mut push_unique = |pair: (u32, u32)| {
        if !out.contains(&pair) {
            out.push(pair);
        }
    };
    let start_size = if cur_size > 1 {
        target_size.max(1).min(cur_size)
    } else {
        target_size.max(1)
    };
    let need = need.max(1);
    let cap = cap.max(need);
    push_unique((start_size, cap));
    push_unique((start_size, need));
    let mut s = start_size / 2;
    while s >= 128 {
        push_unique((s, need));
        s /= 2;
    }
    out
}

impl Renderer {
    /// The legacy surface atlas (RGBA8 data: R = diffuse AO, G/B = normal xy,
    /// A = legacy baked-albedo diffuse; neutral `[128, 128, 128, 128]`), using
    /// pre-authored DDS mip levels when provided so far-distance mips fade to
    /// flat neutral without cross-band bleeding.
    pub(super) fn try_studs_texture_mips(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mips: &[renge_core::texture::Rgba],
    ) -> Result<wgpu::TextureView, String> {
        let Some(top) = mips.first() else {
            return Err("empty studs mip chain".to_string());
        };
        let (w, h) = (top.width, top.height);
        let levels = mip_levels(w, h) as usize;
        let mut data = Vec::new();
        let (mut ew, mut eh) = (w, h);
        let mut used = 0usize;
        for mip in mips.iter().take(levels) {
            if mip.width != ew || mip.height != eh || mip.pixels.len() != (ew * eh * 4) as usize {
                break;
            }
            data.extend_from_slice(&mip.pixels);
            used += 1;
            ew = (ew / 2).max(1);
            eh = (eh / 2).max(1);
        }
        if used < levels {
            let last = &mips[used.saturating_sub(1)];
            let tail = renge_core::texture::data_mip_chain(last.width, last.height, &last.pixels);
            // Skip `last` itself since it was already appended above.
            data.extend_from_slice(&tail[last.pixels.len()..]);
        }
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("studs"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            return Err(err.to_string());
        }
        if let Some(err) = val_err {
            return Err(err.to_string());
        }
        let mut offset = 0usize;
        for mip in 0..levels {
            let mw = (w >> mip).max(1);
            let mh = (h >> mip).max(1);
            let bytes = (mw as usize) * (mh as usize) * 4;
            let Some(slice) = data.get(offset..offset + bytes) else {
                break;
            };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                slice,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(mw * 4),
                    rows_per_image: Some(mh),
                },
                wgpu::Extent3d {
                    width: mw,
                    height: mh,
                    depth_or_array_layers: 1,
                },
            );
            offset += bytes;
        }
        Ok(tex.create_view(&Default::default()))
    }

    pub(super) fn studs_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
        rgba: &[u8],
    ) -> wgpu::TextureView {
        device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("studs"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                rgba,
            )
            .create_view(&Default::default())
    }

    /// Legacy surface atlas (128 px wide, four 512 px bands: studs, weld,
    /// inlet, universal; 2 × 8 studs each), with pre-authored mip levels.
    pub fn set_studs_mips(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mips: &[renge_core::texture::Rgba],
    ) {
        if mips.is_empty() {
            return;
        }
        match Self::try_studs_texture_mips(device, queue, mips) {
            Ok(view) => {
                self.studs_view = view;
                self.rebind_globals(device);
            }
            Err(err) => {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("studs", &err);
            }
        }
    }

    /// Uploads a single top-level legacy surface atlas (generates mip tail).
    pub fn set_studs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
        rgba: &[u8],
    ) {
        let top = renge_core::texture::Rgba {
            width: w,
            height: h,
            pixels: rgba.to_vec(),
        };
        self.set_studs_mips(device, queue, &[top]);
    }

    /// The texture array layer of a material pack, uploading it (and
    /// growing the arrays) the first time. -1 while its maps are not in
    /// memory (released after another renderer's upload): they are asked
    /// for, and `matpack::generation` changes when they are back.
    pub fn material_layer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        maps: &std::sync::Arc<crate::matpack::Maps>,
    ) -> i32 {
        if let Some(l) = self.materials.layers.get(&maps.pack) {
            return *l as i32;
        }
        let Some(pixels) = maps.pixels() else {
            crate::matpack::request_pixels(maps);
            return -1;
        };
        // One pack's 14 MB of maps (and any growth of the arrays) a frame:
        // a streamed area's new materials arrive together, and one frame on
        // a busy laptop spent 13 s growing the arrays and 4.6 s uploading.
        if self.material_uploads >= renge_core::mech::MATERIAL_LAYERS_PER_FRAME {
            self.material_deferred = true;
            return -1;
        }
        let layer = self.materials.cpu.len() as u32;
        let low_vram = crate::gpu_caps::is_low_vram_global() || crate::gpu_health::oom_seen();
        let mut target_size = crate::builtin_packs::layer_size();
        // Never upsample an already-populated array (GPU mip-shifted copy_layers
        // only preserves or compacts resolution), and keep compacted sizes once
        // VRAM pressure has been observed.
        if self.materials.size > 1 {
            target_size = self.materials.size.min(target_size);
        }
        let has_free_slot = layer < self.materials.capacity && self.materials.size > 1;
        let needs_grow = !has_free_slot || self.materials.size != target_size;
        let attempt_grow = if needs_grow && self.material_oom_cooldown > 0 {
            self.material_oom_cooldown -= 1;
            if !has_free_slot {
                return -1;
            }
            false
        } else {
            needs_grow
        };
        self.material_uploads += 1;
        if attempt_grow {
            let _grow = renge_core::bench::scope("mat_layer_grow");
            let need = layer + 1;
            // Past 16 layers the arrays grow in steps, not by doubling: at
            // 16 MB a layer, a place with 70 materials held 128 layers, 900 MB
            // of them never used (system RAM on an integrated GPU).
            let step = if low_vram { 8 } else { 16 };
            // Room for the built-in pictures already asked for too: each growth
            // waits for the GPU, a third of a second on a busy one.
            let soon = need + crate::matpack::own_waiting(|p| self.materials.layers.contains_key(&p) || p == maps.pack);
            let cap = if soon > 16 { soon.div_ceil(step) * step } else { soon.next_power_of_two().max(4) };
            let candidates = material_grow_candidates(self.materials.size, target_size, need, cap);
            let param_layers = self.materials.param_layers;
            let mut result: Result<MaterialArrays, Vec<[f32; 4]>> = Err(std::mem::take(&mut self.materials.params));
            for (try_size, try_cap) in candidates {
                let params = match result {
                    Ok(_) => break,
                    Err(p) => p,
                };
                match MaterialArrays::try_with_params(device, queue, try_size, try_cap, param_layers, params) {
                    Ok(grown) => {
                        result = Ok(grown);
                        break;
                    }
                    Err((returned_params, err)) => {
                        egui_wgpu::prewarm::disable_after_oom();
                        crate::gpu_health::mark_oom("material arrays", &err);
                        result = Err(returned_params);
                    }
                }
            }
            match result {
                Ok(mut grown) => {
                    // Ensure any pending GPU mipmaps on existing layers are materialized
                    // before copying (possibly mip-shifted) into the grown array textures.
                    self.flush_pending_mips(device, queue);
                    if grown.copy_layers(device, queue, &self.materials, layer) {
                        grown.layers = std::mem::take(&mut self.materials.layers);
                        grown.cpu = std::mem::take(&mut self.materials.cpu);
                        let old = std::mem::replace(&mut self.materials, grown);
                        if old.size > 1 {
                            // Wait for copy_layers to finish before eagerly destroying the old
                            // array textures so consecutive material grows never stack 100+ MiB
                            // arrays in VRAM and a wedged GPU driver never hangs indefinitely.
                            if Self::poll_bounded_drain(device, "material array grow") {
                                old.albedo.destroy();
                                old.surface.destroy();
                                old.emission.destroy();
                                old.params_buf.destroy();
                            }
                        }
                        drop(old);
                        self.rebind_globals(device);
                    } else {
                        // Never replace valid arrays if copy_layers could not preserve existing layers.
                        self.materials.params = grown.params;
                        if !has_free_slot {
                            self.material_oom_cooldown = 120;
                            return -1;
                        }
                    }
                }
                Err(params) => {
                    self.materials.params = params;
                    self.material_oom_cooldown = 120;
                    if !has_free_slot {
                        return -1;
                    }
                }
            }
        }
        self.materials.cpu.push(maps.clone());
        self.materials.layers.insert(maps.pack, layer);
        let _upload = renge_core::bench::scope("mat_layer_upload");
        self.materials.upload(queue, layer, &pixels, &mut self.pending_mips);
        // On the GPU now: the 14 MB of maps go (see matpack::Maps).
        maps.release_pixels();
        layer as i32
    }

    /// Whether `material_layer` put a layer off since the last call: the
    /// parts that asked for it wait for a later frame and are resolved again.
    pub fn take_material_deferred(&mut self) -> bool {
        std::mem::take(&mut self.material_deferred)
    }

    /// Studio's material constants for the parts drawn with material layer
    /// `layer` (see `MaterialArrays`): written when they change.
    pub fn set_material_params(&mut self, queue: &wgpu::Queue, layer: i32, p: [[f32; 4]; 2]) {
        let Ok(l) = usize::try_from(layer) else {
            return;
        };
        if l >= self.materials.param_layers { return; }
        let mut full = [p[0], p[1], [1.0, 1.0, 1.0, 0.0], [0.0; 4], [1.0, 1.0, 1.0, 0.0]];
        full[1][2] = 4.0;
        full[1][3] = 1.0;
        if let Some(c) = self.materials.cpu.get(l).and_then(|m| crate::matpack::full_consts(m.pack)) {
            full[1][2] = c[0];
            full[1][3] = c[16];
            full[2] = [c[6], c[7], c[8], c[17]];
            full[3] = [c[9], c[10], c[11], c[18]];
            full[4] = [c[13], c[14], c[15], c[19]];
        }
        if self.materials.params[l * 5..l * 5 + 5] == full { return; }
        self.materials.params[l * 5..l * 5 + 5].copy_from_slice(&full);
        queue.write_buffer(&self.materials.params_buf, (l * 5 * 16) as u64, bytemuck::cast_slice(&full));
    }
}
