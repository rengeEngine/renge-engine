//! Textures of parts: uploading, smaller copies, the memory they may take, and maps a game writes to.

use super::*;

/// Identifies one texture channel of a separate-map `SurfaceAppearance` GPU slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceChannel {
    Color,
    Emissive,
    Normal,
    Roughness,
    Metalness,
}

/// CPU pixels and metadata for one native-resolution `SurfaceAppearance` map.
pub struct SeparateMapInput<'a> {
    pub key: Option<&'a str>,
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
    pub editable: bool,
}

/// Per-channel update for [`Renderer::update_separate_surface_slot`]:
/// `None` = channel unchanged; `Some(None)` = channel cleared to fallback;
/// `Some(Some(inp))` = channel updated with new pixels.
#[derive(Default)]
pub struct SeparateSurfaceUpdates<'a> {
    pub color: Option<SeparateMapInput<'a>>,
    pub emissive: Option<Option<SeparateMapInput<'a>>>,
    pub normal: Option<Option<SeparateMapInput<'a>>>,
    pub roughness: Option<Option<SeparateMapInput<'a>>>,
    pub metalness: Option<Option<SeparateMapInput<'a>>>,
}

pub(super) struct ChannelTex {
    pub(super) key: Option<String>,
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) mips: u32,
    pub(super) format: wgpu::TextureFormat,
    pub(super) bytes: usize,
}

/// Owned GPU textures for a separate-map `SurfaceAppearance` slot that contains
/// at least one `EditableImage`, allowing changed channels to update in-place
/// via `queue.write_texture` without touching or re-uploading unchanged maps.
pub(super) struct SurfaceSlot {
    pub(super) color: ChannelTex,
    pub(super) emissive: Option<ChannelTex>,
    pub(super) normal: Option<ChannelTex>,
    pub(super) roughness: Option<ChannelTex>,
    pub(super) metalness: Option<ChannelTex>,
    pub(super) tint_mask: bool,
}

pub(super) fn mip_levels(w: u32, h: u32) -> u32 {
    32 - w.max(h).leading_zeros()
}

/// PBR maps hold linear data: their mips average the stored values (a
/// gamma-correct colour mip would distort normals and roughness).
#[test]
pub(super) fn pbr_mips_preserve_linear_channels() {
    let px = [0,0,0,0, 255,255,255,255, 0,0,0,0, 255,255,255,255];
    assert_eq!(&renge_core::texture::data_mip_chain(2,2,&px)[16..], &[128;4]);
}

thread_local! {
    static REUSE_TEXTURE_SLOT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static TINT_MASK_TEXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks the immediately following `Renderer::add_texture_surface` call as a
/// `SurfaceAppearance` `AlphaMode::TintMask` texture so its GPU mipmaps average
/// RGB unweighted (alpha is a tint mask, not opacity).
pub fn tint_mask_texture(is_tint_mask: bool) {
    TINT_MASK_TEXTURE.with(|c| c.set(is_tint_mask));
}

pub(super) fn mip_chain_bytes_rgba(w: u32, h: u32, levels: u32) -> usize {
    (0..levels)
        .map(|l| ((w >> l).max(1) as usize).saturating_mul((h >> l).max(1) as usize).saturating_mul(4))
        .sum()
}

/// Downscales a square `src_size` material level-0 buffer (`channels` bytes per
/// texel) by powers of two down to `dst_size` (used only when low-VRAM arrays
/// are smaller than `matpack::LAYER_SIZE`). A smaller source is spread out
/// instead (painted small, for arrays made before that was called for).
pub(super) fn downscale_material_level0(
    mut size: u32,
    dst_size: u32,
    channels: u32,
    squared: bool,
    data: &[u8],
) -> Vec<u8> {
    let ch = channels as usize;
    if size < dst_size {
        let at = |i: u32| (i * size / dst_size) as usize;
        let texel = |y: u32, x: u32| (at(y) * size as usize + at(x)) * ch;
        return (0..dst_size)
            .flat_map(|y| (0..dst_size).flat_map(move |x| data[texel(y, x)..].iter().take(ch).copied()))
            .collect();
    }
    let mut cur = data.to_vec();
    while size > dst_size && size > 1 {
        let half = size / 2;
        let mut next = vec![0u8; (half * half) as usize * ch];
        for y in 0..half {
            for x in 0..half {
                for c in 0..ch {
                    let at = |dx: u32, dy: u32| {
                        cur[(((y * 2 + dy) * size + x * 2 + dx) as usize) * ch + c] as f32 / 255.0
                    };
                    let v = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                    let avg = if squared && c < 3 {
                        (v.iter().map(|v| v * v).sum::<f32>() * 0.25).sqrt()
                    } else {
                        v.iter().sum::<f32>() * 0.25
                    };
                    next[((y * half + x) as usize) * ch + c] = (avg * 255.0 + 0.5) as u8;
                }
            }
        }
        cur = next;
        size = half;
    }
    cur
}

/// Drop top mip levels from a packed RGBA8 mip chain until both dimensions fit
/// within `max_dim` (zero extra filtering work: the chain is already filtered).
pub(super) fn downscale_mip_chain(
    w: u32,
    h: u32,
    levels: u32,
    mips: &[u8],
    max_dim: u32,
) -> (u32, u32, u32, &[u8]) {
    if levels <= 1 || (w <= max_dim && h <= max_dim) {
        return (w, h, levels, mips);
    }
    let (mut cw, mut ch, mut rem) = (w, h, levels);
    let mut offset = 0usize;
    while (cw > max_dim || ch > max_dim) && rem > 1 {
        let level_bytes = (cw as usize).saturating_mul(ch as usize).saturating_mul(4);
        if offset.saturating_add(level_bytes) >= mips.len() {
            break;
        }
        offset += level_bytes;
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
        rem -= 1;
    }
    (cw, ch, rem, &mips[offset..])
}

/// Box-filter downscale a single-mip RGBA8 image by powers of two until it
/// fits within `max_dim`.
pub(super) fn downscale_rgba_once<'a>(
    w: u32,
    h: u32,
    rgba: &'a [u8],
    max_dim: u32,
) -> (u32, u32, std::borrow::Cow<'a, [u8]>) {
    if (w <= max_dim && h <= max_dim) || rgba.len() != (w as usize) * (h as usize) * 4 {
        return (w, h, std::borrow::Cow::Borrowed(rgba));
    }
    let (mut cw, mut ch) = (w, h);
    let mut cur = rgba.to_vec();
    while (cw > max_dim || ch > max_dim) && (cw > 1 || ch > 1) {
        let (nw, nh) = ((cw / 2).max(1), (ch / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0u32; 4];
                for dy in 0..2 {
                    let sy = (y * 2 + dy).min(ch - 1);
                    for dx in 0..2 {
                        let sx = (x * 2 + dx).min(cw - 1);
                        let o = ((sy * cw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += cur[o + c] as u32;
                        }
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    next[o + c] = ((acc[c] + 2) / 4) as u8;
                }
            }
        }
        (cw, ch, cur) = (nw, nh, next);
    }
    (cw, ch, std::borrow::Cow::Owned(cur))
}

/// The next part texture upload on this thread replaces slot `index`
/// instead of taking a new one (assets.rs, for EditableImage updates; `None`
/// when the image has none to replace).
pub fn reuse_texture_slot(index: Option<u32>) {
    REUSE_TEXTURE_SLOT.with(|c| c.set(index));
}

impl Renderer {
    /// Uploads an RGBA8 (sRGB) image; returns its index for [`PartDraw::texture`].
    pub fn add_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> u32 {
        self.add_texture_emissive(device, queue, width, height, rgba, None)
    }

    /// A texture with a SurfaceAppearance emissive mask (RGBA8, its own size;
    /// read as data, not sRGB).
    pub fn add_texture_emissive(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        mask: Option<(u32, u32, &[u8])>,
    ) -> u32 {
        self.add_texture_surface(device, queue, width, height, rgba, mask, None)
    }

    /// Encodes all queued GPU mipmap generation jobs into `encoder`.
    pub(crate) fn encode_pending_mips(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        if self.pending_mips.is_empty() {
            return;
        }
        let cache = crate::pipeline_cache::current();
        for job in self.pending_mips.drain(..) {
            self.mipgen.encode_job(device, encoder, &job, cache);
        }
    }

    /// Submits any queued GPU mipmap generation jobs immediately.
    pub fn flush_pending_mips(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.pending_mips.is_empty() {
            return;
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gpu mipgen flush"),
        });
        self.encode_pending_mips(device, &mut enc);
        queue.submit([enc.finish()]);
    }

    pub fn add_texture_surface(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue,
        width: u32, height: u32, rgba: &[u8],
        mask: Option<(u32, u32, &[u8])>, surface: Option<(u32, u32, &[u8])>,
    ) -> u32 {
        let reuse = REUSE_TEXTURE_SLOT.with(|c| c.take());
        let tint_mask = TINT_MASK_TEXTURE.with(|c| c.take());
        let fallback_slot = reuse.filter(|&i| (i as usize) < self.textures.len()).unwrap_or(0);
        // Never allocate past the soft part-texture VRAM budget (except slot 0,
        // the 1×1 white fallback made during init). Under an earlier OOM we
        // compact resolution instead of refusing every remaining texture.
        if !self.textures.is_empty() && self.texture_vram_bytes >= self.texture_vram_budget {
            if !self.texture_budget_warned {
                self.texture_budget_warned = true;
                log::warn!(
                    target: "renge::gpu",
                    "part texture VRAM budget reached ({} / {} MiB); falling back to solid colours for additional textures",
                    self.texture_vram_bytes >> 20,
                    self.texture_vram_budget >> 20,
                );
            }
            return fallback_slot;
        }
        // Step down maximum uploaded texture dimension on low-VRAM GPUs, after
        // an OOM event, and progressively as part texture memory fills the budget.
        let mut max_dim = self.caps.initial_texture_max_dim();
        if crate::gpu_health::oom_seen() {
            max_dim = max_dim.min(128);
        }
        if !self.textures.is_empty() && self.texture_vram_budget < usize::MAX {
            let used = self.texture_vram_bytes;
            let budget = self.texture_vram_budget.max(1);
            if used.saturating_mul(5) >= budget.saturating_mul(4) {
                max_dim = max_dim.min(128);
            } else if used.saturating_mul(2) >= budget {
                max_dim = max_dim.min(256);
            }
        }

        // Guard texture + bind group creation so an OutOfMemory failure never
        // pushes an invalid BindGroup into `self.textures` (which would
        // invalidate the entire main 3D CommandEncoder and freeze the world).
        // On a first OOM above 128 px, step down and retry once before falling
        // back to slot 0 so textures don't vanish into solid colours.
        let (bg, local_jobs, uploaded) = loop {
            let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut local_jobs: Vec<egui_wgpu::mipgen::MipJob> = Vec::new();
            let mut uploaded = 0usize;

            let upload_rgba_or_chain = |label: &str,
                                        w0: u32,
                                        h0: u32,
                                        data: &[u8],
                                        format: wgpu::TextureFormat,
                                        mode: egui_wgpu::mipgen::MipMode,
                                        jobs: &mut Vec<egui_wgpu::mipgen::MipJob>|
             -> (wgpu::Texture, usize) {
                let full_levels = mip_levels(w0, h0);
                let level0_bytes = (w0 as usize).saturating_mul(h0 as usize).saturating_mul(4);
                if data.len() == level0_bytes {
                    // Single level-0 image: upload level 0 and generate mips on GPU.
                    let (w, h, cow) = downscale_rgba_once(w0, h0, data, max_dim);
                    let levels = mip_levels(w, h);
                    let usage = if levels > 1 {
                        wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_DST
                            | wgpu::TextureUsages::RENDER_ATTACHMENT
                    } else {
                        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST
                    };
                    let tex = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                        mip_level_count: levels,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    });
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &cow,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(w * 4),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    );
                    if levels > 1 {
                        jobs.push(egui_wgpu::mipgen::MipJob {
                            texture: tex.clone(),
                            array_layer: 0,
                            mode,
                            dirty: None,
                        });
                    }
                    let bytes = mip_chain_bytes_rgba(w, h, levels);
                    (tex, bytes)
                } else {
                    // Pre-authored mip chain (e.g. Studio ACR SurfaceAppearance KTX2) or fallback.
                    let full_size = mip_chain_bytes_rgba(w0, h0, full_levels);
                    let levels = if data.len() == full_size { full_levels } else { 1 };
                    let (w, h, levels, slice) = downscale_mip_chain(w0, h0, levels, data, max_dim);
                    let tex = device.create_texture_with_data(
                        queue,
                        &wgpu::TextureDescriptor {
                            label: Some(label),
                            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                            mip_level_count: levels,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format,
                            usage: wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        },
                        wgpu::util::TextureDataOrder::LayerMajor,
                        slice,
                    );
                    (tex, slice.len())
                }
            };

            let surface_view = surface.map(|(sw0, sh0, sp)| {
                let (tex, bytes) = upload_rgba_or_chain(
                    "SurfaceAppearance normal roughness metalness",
                    sw0.max(1),
                    sh0.max(1),
                    sp,
                    wgpu::TextureFormat::Rgba8Unorm,
                    egui_wgpu::mipgen::MipMode::Linear,
                    &mut local_jobs,
                );
                uploaded += bytes;
                tex.create_view(&Default::default())
            });

            let mask_view = mask.map(|(mw, mh, px)| {
                let (tex, bytes) = upload_rgba_or_chain(
                    "emissive mask",
                    mw.max(1),
                    mh.max(1),
                    px,
                    wgpu::TextureFormat::Rgba8Unorm,
                    egui_wgpu::mipgen::MipMode::Linear,
                    &mut local_jobs,
                );
                uploaded += bytes;
                tex.create_view(&Default::default())
            });

            let albedo_mode = if tint_mask {
                egui_wgpu::mipgen::MipMode::Srgb
            } else {
                egui_wgpu::mipgen::MipMode::SrgbAlphaWeighted
            };
            let (tex, albedo_bytes) = upload_rgba_or_chain(
                "part texture",
                width.max(1),
                height.max(1),
                rgba,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                albedo_mode,
                &mut local_jobs,
            );
            uploaded += albedo_bytes;
            let view = tex.create_view(&Default::default());
            let bg = self.make_part_tex_bg(
                device,
                &view,
                mask_view.as_ref().unwrap_or(&self.black_view),
                surface_view.as_ref().unwrap_or(&self.flat_surface_view),
                &self.packed_marker_view,
                &self.packed_marker_view,
            );

            let val_err = crate::gpu_caps::pop_error_scope(val_scope);
            let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
            if let Some(err) = oom_err {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("part texture", &err.to_string());
                if max_dim > 128 {
                    max_dim = 128;
                    continue;
                }
                return fallback_slot;
            }
            if let Some(err) = val_err {
                log::warn!(target: "renge::gpu", "part texture upload failed: {err}");
                return fallback_slot;
            }
            break (bg, local_jobs, uploaded);
        };

        self.pending_mips.extend(local_jobs);
        self.pending_upload_bytes += uploaded;
        let upload_flush_limit = {
            32 * 1024 * 1024
        };
        if self.pending_upload_bytes >= upload_flush_limit {
            // The staging copies go to the GPU now; they are freed once it
            // has run them. Only a GPU short of memory (low VRAM, or
            // after an OOM) also waits for that here: the wait held the
            // frame for as long as the GPU's queued frames took, 8-50
            // ms on a lobby whose textures stream in (measured at
            // 2560x1440).
            if self.pending_mips.is_empty() {
                queue.submit(std::iter::empty());
            } else {
                self.flush_pending_mips(device, queue);
            }
            if self.caps.is_low_vram() || crate::gpu_health::oom_seen() {
                Self::poll_bounded_drain(device, "texture upload flush");
            }
            self.pending_upload_bytes = 0;
        }
        // An EditableImage texture re-uploaded: into its old slot (the old
        // bind group and its textures are freed), not a new one.
        if let Some(i) = reuse {
            self.surface_slots.remove(&i);
            if let Some(slot) = self.textures.get_mut(i as usize) {
                *slot = bg;
                if let Some(old_bytes) = self.texture_slot_bytes.get_mut(i as usize) {
                    self.texture_vram_bytes = self.texture_vram_bytes.saturating_sub(*old_bytes) + uploaded;
                    *old_bytes = uploaded;
                }
                return i;
            }
        }
        self.textures.push(bg);
        self.texture_slot_bytes.push(uploaded);
        self.texture_vram_bytes += uploaded;
        (self.textures.len() - 1) as u32
    }

    /// True when this adapter binds separate native-resolution RoughnessMap and
    /// MetalnessMap textures for `SurfaceAppearance` (full-binding adapters).
    pub fn supports_separate_surface_maps(&self) -> bool {
        self.full_bindings
    }

    /// True when `slot` has retained per-channel GPU textures for incremental updates.
    pub fn has_surface_slot(&self, slot: u32) -> bool {
        self.surface_slots.contains_key(&slot)
    }

    /// True when `slot`'s retained `channel` already holds `key` on the GPU.
    pub fn surface_slot_key_matches(&self, slot: u32, channel: SurfaceChannel, key: Option<&str>) -> bool {
        let Some(ss) = self.surface_slots.get(&slot) else {
            return false;
        };
        let held = match channel {
            SurfaceChannel::Color => ss.color.key.as_deref(),
            SurfaceChannel::Emissive => ss.emissive.as_ref().and_then(|c| c.key.as_deref()),
            SurfaceChannel::Normal => ss.normal.as_ref().and_then(|c| c.key.as_deref()),
            SurfaceChannel::Roughness => ss.roughness.as_ref().and_then(|c| c.key.as_deref()),
            SurfaceChannel::Metalness => ss.metalness.as_ref().and_then(|c| c.key.as_deref()),
        };
        held == key
    }

    pub(super) fn current_texture_max_dim(&self) -> u32 {
        let mut max_dim = self.caps.initial_texture_max_dim();
        if crate::gpu_health::oom_seen() {
            max_dim = max_dim.min(128);
        }
        if !self.textures.is_empty() && self.texture_vram_budget < usize::MAX {
            let used = self.texture_vram_bytes;
            let budget = self.texture_vram_budget.max(1);
            if used.saturating_mul(5) >= budget.saturating_mul(4) {
                max_dim = max_dim.min(128);
            } else if used.saturating_mul(2) >= budget {
                max_dim = max_dim.min(256);
            }
        }
        max_dim
    }

    pub(super) fn make_part_tex_bg(
        &self,
        device: &wgpu::Device,
        albedo: &wgpu::TextureView,
        emissive: &wgpu::TextureView,
        surface: &wgpu::TextureView,
        roughness: &wgpu::TextureView,
        metalness: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let mut entries = Vec::with_capacity(if self.full_bindings { 6 } else { 4 });
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(albedo),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(emissive),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(surface),
        });
        if self.full_bindings {
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(roughness),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(metalness),
            });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("part texture"),
            layout: &self.tex_layout,
            entries: &entries,
        })
    }

    pub(super) fn prepare_channel_pixels<'a>(
        inp: &SeparateMapInput<'a>,
        min_width_2: bool,
        max_dim: u32,
    ) -> (u32, u32, std::borrow::Cow<'a, [u8]>) {
        let w0 = inp.width.max(1);
        let h0 = inp.height.max(1);
        let expect = (w0 as usize).saturating_mul(h0 as usize).saturating_mul(4);
        if inp.rgba.len() != expect {
            let w = if min_width_2 { 2 } else { 1 };
            return (w, 1, std::borrow::Cow::Owned(vec![0u8; (w * 4) as usize]));
        }
        if min_width_2 && w0 == 1 {
            // Expand 1×H explicit PBR map to 2×H so `textureDimensions(...).x > 1`
            // cleanly distinguishes an active map from a 1×1 fallback without
            // altering Repeat+Linear sampled values.
            let mut out = Vec::with_capacity((h0 as usize) * 8);
            for row in inp.rgba.chunks_exact(4) {
                out.extend_from_slice(row);
                out.extend_from_slice(row);
            }
            let (w, h, cow) = downscale_rgba_once(2, h0, &out, max_dim);
            return (w, h, std::borrow::Cow::Owned(cow.into_owned()));
        }
        downscale_rgba_once(w0, h0, inp.rgba, max_dim)
    }

    pub(super) fn upload_channel_tex(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        inp: &SeparateMapInput<'_>,
        format: wgpu::TextureFormat,
        mode: egui_wgpu::mipgen::MipMode,
        min_width_2: bool,
        max_dim: u32,
        jobs: &mut Vec<egui_wgpu::mipgen::MipJob>,
    ) -> ChannelTex {
        let (w, h, cow) = Self::prepare_channel_pixels(inp, min_width_2, max_dim);
        // EditableImage textures use a single mip level (mipLevels = 1) and are
        // updated in place; static textures carry a full mip chain.
        let levels = if inp.editable { 1 } else { mip_levels(w, h) };
        let usage = if levels > 1 {
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cow,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        if levels > 1 {
            jobs.push(egui_wgpu::mipgen::MipJob {
                texture: texture.clone(),
                array_layer: 0,
                mode,
                dirty: None,
            });
        }
        let view = texture.create_view(&Default::default());
        let bytes = mip_chain_bytes_rgba(w, h, levels);
        ChannelTex {
            key: inp.key.map(str::to_string),
            texture,
            view,
            width: w,
            height: h,
            mips: levels,
            format,
            bytes,
        }
    }

    pub(super) fn flush_uploads_if_needed(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, uploaded: usize) {
        self.pending_upload_bytes += uploaded;
        let upload_flush_limit = {
            32 * 1024 * 1024
        };
        if self.pending_upload_bytes >= upload_flush_limit {
            if self.pending_mips.is_empty() {
                queue.submit(std::iter::empty());
            } else {
                self.flush_pending_mips(device, queue);
            }
            if self.caps.is_low_vram()
                || crate::gpu_health::oom_seen()
            {
                Self::poll_bounded_drain(device, "texture upload flush");
            }
            self.pending_upload_bytes = 0;
        }
    }

    /// Uploads a `SurfaceAppearance` with separate native-resolution ColorMap,
    /// EmissiveMask, NormalMap, RoughnessMap, and MetalnessMap GPU textures
    /// (matching Studio's `DefaultUnifiedSurfaceAppearanceEditableImageFS`
    /// without CPU resampling). When `retain_for_updates` is true, per-channel
    /// textures are kept so subsequent EditableImage writes update only the
    /// changed map in-place via [`Self::update_separate_surface_slot`].
    #[allow(clippy::too_many_arguments)]
    pub fn add_texture_separate_surface(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: SeparateMapInput<'_>,
        emissive: Option<SeparateMapInput<'_>>,
        normal: Option<SeparateMapInput<'_>>,
        roughness: Option<SeparateMapInput<'_>>,
        metalness: Option<SeparateMapInput<'_>>,
        retain_for_updates: bool,
    ) -> u32 {
        debug_assert!(self.full_bindings, "separate surface maps require full bindings");
        let reuse = REUSE_TEXTURE_SLOT.with(|c| c.take());
        let tint_mask = TINT_MASK_TEXTURE.with(|c| c.take());
        let fallback_slot = reuse.filter(|&i| (i as usize) < self.textures.len()).unwrap_or(0);
        if !self.textures.is_empty() && self.texture_vram_bytes >= self.texture_vram_budget {
            if !self.texture_budget_warned {
                self.texture_budget_warned = true;
                log::warn!(
                    target: "renge::gpu",
                    "part texture VRAM budget reached ({} / {} MiB); falling back to solid colours for additional textures",
                    self.texture_vram_bytes >> 20,
                    self.texture_vram_budget >> 20,
                );
            }
            return fallback_slot;
        }
        let mut max_dim = self.current_texture_max_dim();
        let albedo_mode = if tint_mask {
            egui_wgpu::mipgen::MipMode::Srgb
        } else {
            egui_wgpu::mipgen::MipMode::SrgbAlphaWeighted
        };
        let (bg, local_jobs, uploaded, slot_state) = loop {
            let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut local_jobs = Vec::new();
            let c_tex = Self::upload_channel_tex(
                device, queue, "part texture", &color,
                wgpu::TextureFormat::Rgba8UnormSrgb, albedo_mode, false, max_dim, &mut local_jobs,
            );
            let e_tex = emissive.as_ref().map(|m| {
                Self::upload_channel_tex(
                    device, queue, "emissive mask", m,
                    wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, false, max_dim, &mut local_jobs,
                )
            });
            let n_tex = normal.as_ref().map(|m| {
                Self::upload_channel_tex(
                    device, queue, "SurfaceAppearance NormalMap", m,
                    wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true, max_dim, &mut local_jobs,
                )
            });
            let r_tex = roughness.as_ref().map(|m| {
                Self::upload_channel_tex(
                    device, queue, "SurfaceAppearance RoughnessMap", m,
                    wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true, max_dim, &mut local_jobs,
                )
            });
            let m_tex = metalness.as_ref().map(|m| {
                Self::upload_channel_tex(
                    device, queue, "SurfaceAppearance MetalnessMap", m,
                    wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true, max_dim, &mut local_jobs,
                )
            });
            let uploaded = c_tex.bytes
                + e_tex.as_ref().map_or(0, |t| t.bytes)
                + n_tex.as_ref().map_or(0, |t| t.bytes)
                + r_tex.as_ref().map_or(0, |t| t.bytes)
                + m_tex.as_ref().map_or(0, |t| t.bytes);
            let bg = self.make_part_tex_bg(
                device,
                &c_tex.view,
                e_tex.as_ref().map_or(&self.black_view, |t| &t.view),
                n_tex.as_ref().map_or(&self.flat_surface_view, |t| &t.view),
                r_tex.as_ref().map_or(&self.default_roughness_view, |t| &t.view),
                m_tex.as_ref().map_or(&self.default_metalness_view, |t| &t.view),
            );
            let val_err = crate::gpu_caps::pop_error_scope(val_scope);
            let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
            if let Some(err) = oom_err {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("SurfaceAppearance separate maps", &err.to_string());
                if max_dim > 128 {
                    max_dim = 128;
                    continue;
                }
                return fallback_slot;
            }
            if let Some(err) = val_err {
                log::warn!(target: "renge::gpu", "SurfaceAppearance separate texture upload failed: {err}");
                return fallback_slot;
            }
            let slot_state = retain_for_updates.then_some(SurfaceSlot {
                color: c_tex,
                emissive: e_tex,
                normal: n_tex,
                roughness: r_tex,
                metalness: m_tex,
                tint_mask,
            });
            break (bg, local_jobs, uploaded, slot_state);
        };

        self.pending_mips.extend(local_jobs);
        self.flush_uploads_if_needed(device, queue, uploaded);
        let idx = if let Some(i) = reuse {
            if let Some(slot) = self.textures.get_mut(i as usize) {
                *slot = bg;
                if let Some(old_bytes) = self.texture_slot_bytes.get_mut(i as usize) {
                    self.texture_vram_bytes = self.texture_vram_bytes.saturating_sub(*old_bytes) + uploaded;
                    *old_bytes = uploaded;
                }
                i
            } else {
                self.textures.push(bg);
                self.texture_slot_bytes.push(uploaded);
                self.texture_vram_bytes += uploaded;
                (self.textures.len() - 1) as u32
            }
        } else {
            self.textures.push(bg);
            self.texture_slot_bytes.push(uploaded);
            self.texture_vram_bytes += uploaded;
            (self.textures.len() - 1) as u32
        };
        if let Some(state) = slot_state {
            self.surface_slots.insert(idx, state);
        } else {
            self.surface_slots.remove(&idx);
        }
        idx
    }

    /// Updates only the changed channel(s) of an existing separate-map
    /// `SurfaceAppearance` slot. When a changed channel keeps its GPU dimensions
    /// and mip count, pixels are written in-place via `queue.write_texture`
    /// with zero texture or bind-group reallocation.
    pub fn update_separate_surface_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: u32,
        updates: SeparateSurfaceUpdates<'_>,
        tint_mask: bool,
    ) -> bool {
        if !self.full_bindings || !self.surface_slots.contains_key(&slot) || (slot as usize) >= self.textures.len() {
            return false;
        }
        let max_dim = self.current_texture_max_dim();
        let mut local_jobs = Vec::new();
        let mut uploaded_bytes = 0usize;
        let mut rebuilt_views = false;

        let update_opt = |cur: &mut Option<ChannelTex>,
                          upd: Option<Option<SeparateMapInput<'_>>>,
                          label: &str,
                          format: wgpu::TextureFormat,
                          mode: egui_wgpu::mipgen::MipMode,
                          min_w2: bool,
                          jobs: &mut Vec<egui_wgpu::mipgen::MipJob>,
                          uploaded: &mut usize,
                          rebuilt: &mut bool| {
            let Some(next) = upd else { return };
            let Some(inp) = next else {
                if cur.take().is_some() {
                    *rebuilt = true;
                }
                return;
            };
            let (w, h, cow) = Self::prepare_channel_pixels(&inp, min_w2, max_dim);
            let want_mips = if inp.editable { 1 } else { mip_levels(w, h) };
            if let Some(ex) = cur.as_mut().filter(|e| {
                e.width == w && e.height == h && e.mips == want_mips && e.format == format
            }) {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &ex.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &cow,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
                ex.key = inp.key.map(str::to_string);
                if want_mips > 1 {
                    jobs.push(egui_wgpu::mipgen::MipJob {
                        texture: ex.texture.clone(),
                        array_layer: 0,
                        mode,
                        dirty: None,
                    });
                }
                *uploaded += cow.len();
            } else {
                let fresh = Self::upload_channel_tex(
                    device, queue, label, &inp, format, mode, min_w2, max_dim, jobs,
                );
                *uploaded += fresh.bytes;
                *cur = Some(fresh);
                *rebuilt = true;
            }
        };

        let albedo_mode = if tint_mask {
            egui_wgpu::mipgen::MipMode::Srgb
        } else {
            egui_wgpu::mipgen::MipMode::SrgbAlphaWeighted
        };
        let ss = self.surface_slots.get_mut(&slot).unwrap();
        ss.tint_mask = tint_mask;
        if let Some(inp) = updates.color {
            let (w, h, cow) = Self::prepare_channel_pixels(&inp, false, max_dim);
            let want_mips = if inp.editable { 1 } else { mip_levels(w, h) };
            let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
            if ss.color.width == w && ss.color.height == h && ss.color.mips == want_mips && ss.color.format == fmt {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &ss.color.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &cow,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
                ss.color.key = inp.key.map(str::to_string);
                if want_mips > 1 {
                    local_jobs.push(egui_wgpu::mipgen::MipJob {
                        texture: ss.color.texture.clone(),
                        array_layer: 0,
                        mode: albedo_mode,
                        dirty: None,
                    });
                }
                uploaded_bytes += cow.len();
            } else {
                let fresh = Self::upload_channel_tex(
                    device, queue, "part texture", &inp, fmt, albedo_mode, false, max_dim, &mut local_jobs,
                );
                uploaded_bytes += fresh.bytes;
                ss.color = fresh;
                rebuilt_views = true;
            }
        }
        update_opt(
            &mut ss.emissive, updates.emissive, "emissive mask",
            wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, false,
            &mut local_jobs, &mut uploaded_bytes, &mut rebuilt_views,
        );
        update_opt(
            &mut ss.normal, updates.normal, "SurfaceAppearance NormalMap",
            wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true,
            &mut local_jobs, &mut uploaded_bytes, &mut rebuilt_views,
        );
        update_opt(
            &mut ss.roughness, updates.roughness, "SurfaceAppearance RoughnessMap",
            wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true,
            &mut local_jobs, &mut uploaded_bytes, &mut rebuilt_views,
        );
        update_opt(
            &mut ss.metalness, updates.metalness, "SurfaceAppearance MetalnessMap",
            wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, true,
            &mut local_jobs, &mut uploaded_bytes, &mut rebuilt_views,
        );

        let total_slot_bytes = ss.color.bytes
            + ss.emissive.as_ref().map_or(0, |t| t.bytes)
            + ss.normal.as_ref().map_or(0, |t| t.bytes)
            + ss.roughness.as_ref().map_or(0, |t| t.bytes)
            + ss.metalness.as_ref().map_or(0, |t| t.bytes);

        if rebuilt_views {
            let ss = self.surface_slots.get(&slot).unwrap();
            let bg = self.make_part_tex_bg(
                device,
                &ss.color.view,
                ss.emissive.as_ref().map_or(&self.black_view, |t| &t.view),
                ss.normal.as_ref().map_or(&self.flat_surface_view, |t| &t.view),
                ss.roughness.as_ref().map_or(&self.default_roughness_view, |t| &t.view),
                ss.metalness.as_ref().map_or(&self.default_metalness_view, |t| &t.view),
            );
            self.textures[slot as usize] = bg;
        }
        if let Some(old_bytes) = self.texture_slot_bytes.get_mut(slot as usize) {
            self.texture_vram_bytes = self.texture_vram_bytes.saturating_sub(*old_bytes) + total_slot_bytes;
            *old_bytes = total_slot_bytes;
        }
        self.pending_mips.extend(local_jobs);
        if uploaded_bytes > 0 {
            self.flush_uploads_if_needed(device, queue, uploaded_bytes);
        }
        true
    }
}
