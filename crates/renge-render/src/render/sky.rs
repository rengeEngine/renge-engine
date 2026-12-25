//! Sky, sun and moon pictures, and the blurred copies surfaces reflect.

use super::*;

/// Cache key for the Atmosphere-baked `PrefilteredEnvTexture` mips of `sky_tex`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SkyEnvKey(u64, u64);

impl SkyEnvKey {
    pub(super) fn from_globals(sky_gen: u64, g: &Globals) -> Self {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &g.atmos_cube {
            for ch in 0..3 {
                c[ch].to_bits().hash(&mut h);
            }
        }
        for ch in 0..3 {
            g.atmos_sky[ch].to_bits().hash(&mut h);
        }
        for ch in 0..3 {
            g.atmos_glare[ch].to_bits().hash(&mut h);
        }
        for ch in 0..4 {
            g.sun_dir[ch].to_bits().hash(&mut h);
        }
        for ch in 0..3 {
            g.sun_color[ch].to_bits().hash(&mut h);
        }
        for ch in 0..3 {
            g.sky_grad[0][ch].to_bits().hash(&mut h);
            g.sky_grad[1][ch].to_bits().hash(&mut h);
        }
        Self(sky_gen, h.finish())
    }
}

/// Evaluates Studio's `AdvSkyLinearEnvFS` (when `atmos` is `Some`) at `base_size`
/// or SkyLinearFS for a plain sky, filters its environment mips, and
/// encodes each mip level as 6 contiguous RGBA8 cube faces.
pub(super) fn prefilter_env_mips(base_raw: &[u8], base_size: u32, atmos: Option<&Globals>) -> Vec<(u32, Vec<u8>)> {
    use renge_core::mech as m;
    let bw = base_size as usize;
    // Six faces of exactly base_size; anything else would read or write past
    // a level (nothing is uploaded, the sky keeps its plain mips).
    if base_raw.len() != 6 * bw * bw * 4 {
        return Vec::new();
    }
    let levels = mip_levels(base_size, base_size) as usize;
    let mut mip0 = Vec::with_capacity(6 * bw * bw);
    if let Some(g) = atmos {
        let c0 = [
            g.sky_grad[0][0].max(0.0).sqrt(),
            g.sky_grad[0][1].max(0.0).sqrt(),
            g.sky_grad[0][2].max(0.0).sqrt(),
        ];
        let c1 = [
            g.sky_grad[1][0].max(0.0).sqrt(),
            g.sky_grad[1][1].max(0.0).sqrt(),
            g.sky_grad[1][2].max(0.0).sqrt(),
        ];
        let sun_dir = Vec3::new(g.sun_dir[0], g.sun_dir[1], g.sun_dir[2]).normalize_or_zero();
        let sun_col = [
            g.sun_color[0] * g.sun_dir[3],
            g.sun_color[1] * g.sun_dir[3],
            g.sun_color[2] * g.sun_dir[3],
        ];
        let fog_off_x = g.atmos_sky[0];
        let fog_off_y = g.atmos_sky[1];
        let glare_k = g.atmos_sky[2];
        let glare_exp = [g.atmos_glare[0], g.atmos_glare[1], g.atmos_glare[2]];
        let cube = g.atmos_cube;
        for f in 0..6 {
            for ty in 0..bw {
                for tx in 0..bw {
                    let dir = cube_face_dir(f, (tx as f32 + 0.5) / bw as f32, (ty as f32 + 0.5) / bw as f32);
                    let p = &base_raw[(f * bw * bw + ty * bw + tx) * 4..];
                    let max_c = dir.x.abs().max(dir.y.abs()).max(dir.z.abs()).max(1e-5);
                    let q = ((dir.y * 1350.0 / max_c) / 1700.0).clamp(0.0, 1.0);
                    let c = [
                        ((p[0] as f32 / 255.0) * (c1[0] + (c0[0] - c1[0]) * q)).powi(2),
                        ((p[1] as f32 / 255.0) * (c1[1] + (c0[1] - c1[1]) * q)).powi(2),
                        ((p[2] as f32 / 255.0) * (c1[2] + (c0[2] - c1[2]) * q)).powi(2),
                    ];
                    let y = dir.y.max(1e-5);
                    let t = (fog_off_x / (m::ATMOS_T_EPS + y.powf(fog_off_y))).exp2().clamp(0.0, 1.0);
                    let px = dir.x.max(0.0);
                    let nx = (-dir.x).max(0.0);
                    let py = dir.y.max(0.0);
                    let ny = (-dir.y).max(0.0);
                    let pz = dir.z.max(0.0);
                    let nz = (-dir.z).max(0.0);
                    let (px2, nx2, py2, ny2, pz2, nz2) = (px * px, nx * nx, py * py, ny * ny, pz * pz, nz * nz);
                    let sun_u = (0.5 + 0.5 * dir.dot(sun_dir)).max(0.0);
                    let mut lin = [0.0f32; 3];
                    for ch in 0..3 {
                        let haze = cube[0][ch] * px2 + cube[1][ch] * nx2
                            + cube[2][ch] * py2 + cube[3][ch] * ny2
                            + cube[4][ch] * pz2 + cube[5][ch] * nz2;
                        let gl = (sun_u.powf(glare_exp[ch]) * (1.0 - t)).clamp(0.0, 1.0) * glare_k;
                        let h = haze + sun_col[ch] * gl;
                        lin[ch] = (h + (c[ch] - h) * t) * (p[3] as f32 / 255.0);
                    }
                    mip0.push(lin);
                }
            }
        }
    } else {
        // SkyLinearFS: square the sky texel before filtering. The visible
        // sky shares this texture and still needs the exact original base.
        for p in base_raw.chunks_exact(4) {
            let rgb = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0;
            mip0.push((rgb * rgb * (p[3] as f32 / 255.0)).to_array());
        }
    }
    sky_env_filter::filter(mip0, base_size, levels, atmos.is_none().then_some(base_raw))
}

/// Six square faces, each with its mip chain, layer-major (a cube upload).
pub fn cube_mips(size: u32, faces: &[Vec<u8>; 6]) -> Vec<u8> {
    if size <= 1 {
        return faces.concat();
    }
    let mut data = Vec::new();
    let base = reflection_base_mip(size);
    let width = size >> base;
    let offset = (0..base).map(|l| ((size >> l) as usize).pow(2) * 4).sum::<usize>();
    let stride = (width as usize).pow(2) * 4;
    let mut raw = Vec::with_capacity(6 * stride);
    for face in faces {
        let chain = renge_core::texture::mip_chain(size, size, face);
        if data.is_empty() {
            data.reserve_exact(6 * chain.len());
        }
        raw.extend_from_slice(&chain[offset..offset + stride]);
        data.extend_from_slice(&chain);
    }
    // Keep the visible levels intact. Only the rough reflection levels
    // below the base use Studio's linear convolution pyramid.
    let face_len = data.len() / 6;
    let mut dst = offset + stride;
    for (w, pixels) in prefilter_env_mips(&raw, width, None).into_iter().skip(1) {
        let bytes = (w as usize).pow(2) * 4;
        for (face, src) in pixels.chunks_exact(bytes).enumerate() {
            let start = face * face_len + dst;
            data[start..start + bytes].copy_from_slice(src);
        }
        dst += bytes;
    }
    debug_assert_eq!(dst, face_len);
    data
}

/// Drops the top `skip_mips` levels from each face of a layer-major mipped
/// RGBA8 cubemap (from `cube_mips`), returning `(size >> skip_mips, sliced)`
/// for OOM fallback without CPU resampling.
pub(super) fn slice_cube_mips(size: u32, data: &[u8], skip_mips: u32) -> Option<(u32, Vec<u8>)> {
    let levels = mip_levels(size, size);
    if size == 0 || skip_mips >= levels {
        return None;
    }
    let new_size = (size >> skip_mips).max(1);
    let full_face_len: usize = (0..levels)
        .map(|l| ((size >> l).max(1) as usize).pow(2) * 4)
        .sum();
    let skip_bytes: usize = (0..skip_mips)
        .map(|l| ((size >> l).max(1) as usize).pow(2) * 4)
        .sum();
    if data.len() < 6 * full_face_len || skip_bytes >= full_face_len {
        return None;
    }
    let kept_face_len = full_face_len - skip_bytes;
    let mut out = Vec::with_capacity(6 * kept_face_len);
    for face in 0..6 {
        let start = face * full_face_len + skip_bytes;
        let end = (face + 1) * full_face_len;
        out.extend_from_slice(&data[start..end]);
    }
    Some((new_size, out))
}

/// Match env_sky_lod in shaders/scene. A 900px sky has ten levels, so the
/// shader starts at level two (225px), even though no level is exactly 128px.
pub(super) fn reflection_base_mip(size: u32) -> u32 {
    mip_levels(size, size).saturating_sub(renge_core::mech::ATMOS_ENV_CUBE_LEVELS as u32)
}

/// A unit direction's cube face (wgpu order +X, −X, +Y, −Y, +Z, −Z) and its
/// texture coordinates (s, t) in 0..1 (the Vulkan cube map selection).
pub(super) fn cube_face_st(d: Vec3) -> (usize, f32, f32) {
    let a = d.abs();
    let (f, sc, tc, ma) = if a.x >= a.y && a.x >= a.z {
        if d.x > 0.0 { (0, -d.z, -d.y, a.x) } else { (1, d.z, -d.y, a.x) }
    } else if a.y >= a.z {
        if d.y > 0.0 { (2, d.x, d.z, a.y) } else { (3, d.x, -d.z, a.y) }
    } else if d.z > 0.0 {
        (4, d.x, -d.y, a.z)
    } else {
        (5, -d.x, -d.y, a.z)
    };
    (f, (sc / ma + 1.0) * 0.5, (tc / ma + 1.0) * 0.5)
}

/// The direction through (s, t) of cube face `f` (inverse of cube_face_st).
pub(super) fn cube_face_dir(f: usize, s: f32, t: f32) -> Vec3 {
    let (a, b) = (2.0 * s - 1.0, 2.0 * t - 1.0);
    match f {
        0 => Vec3::new(1.0, -b, -a),
        1 => Vec3::new(-1.0, -b, a),
        2 => Vec3::new(a, 1.0, b),
        3 => Vec3::new(a, -1.0, -b),
        4 => Vec3::new(a, -b, 1.0),
        _ => Vec3::new(-a, -b, -1.0),
    }
    .normalize()
}

#[test]
pub(super) fn cube_face_mapping_round_trips() {
    for f in 0..6 {
        for (s, t) in [(0.2, 0.7), (0.5, 0.5), (0.9, 0.1)] {
            let (g, s2, t2) = cube_face_st(cube_face_dir(f, s, t));
            assert_eq!(g, f);
            assert!((s - s2).abs() < 1e-5 && (t - t2).abs() < 1e-5);
        }
    }
}

impl Renderer {
    /// Combined scene + localized terrain revision for the environment probe:
    /// bumps only when static parts change OR a dirty terrain chunk falls within
    /// `env_probe_gpu::FAR` of `probe_pos`.
    pub fn probe_revision(&mut self, probe_pos: Vec3) -> u64 {
        if !self.terrain_probe_dirty.is_empty() {
            let hit = self
                .terrain_probe_dirty
                .drain(..)
                .any(|(lo, hi)| box_distance(probe_pos, lo, hi) <= env_probe_gpu::FAR);
            if hit {
                self.terrain_probe_gen = self.terrain_probe_gen.wrapping_add(1);
            }
        }
        self.static_gen.wrapping_add(self.terrain_probe_gen.rotate_left(32))
    }

    /// Studio's split-sum environment BRDF table: PlatformContent
    /// textures/brdfLUT.dds, 256 × 256 R16G16_FLOAT (DX10 header), read by the
    /// part shaders at (roughness, N·V) as PrecomputedBRDFTexture. Without the
    /// file a 1×1 (1, 0): Fresnel F0 alone.
    pub(super) fn brdf_lut_view(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let file = renge_core::assets::read_local_bytes("rbxasset://textures/brdfLUT.dds", None);
        let parsed = file.and_then(|b| {
            if b.len() < 148 || &b[0..4] != b"DDS " || &b[84..88] != b"DX10" {
                return None;
            }
            let h = u32::from_le_bytes(b[12..16].try_into().ok()?);
            let w = u32::from_le_bytes(b[16..20].try_into().ok()?);
            let fmt = u32::from_le_bytes(b[128..132].try_into().ok()?);
            let n = (w * h * 4) as usize;
            // DXGI_FORMAT_R16G16_FLOAT = 34.
            (fmt == 34 && b.len() >= 148 + n).then(|| (w, h, b[148..148 + n].to_vec()))
        });
        // (f16 1.0 = 0x3C00)
        let (w, h, data) = parsed.unwrap_or((1, 1, vec![0x00, 0x3C, 0, 0]));
        device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("brdf lut"),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rg16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &data,
            )
            .create_view(&Default::default())
    }

    /// Sets Studio's indoor environment cube (textures/sky/indoor512, faces
    /// in wgpu's cube order like `set_sky`).
    pub fn set_indoor(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, size: u32, faces: &[Vec<u8>; 6]) {
        if size == 0 {
            return;
        }
        let mipped = cube_mips(size, faces);
        let levels = mip_levels(size, size);
        let start_skip = if crate::gpu_health::oom_seen() && size > 128 {
            (size / 128).trailing_zeros().min(levels.saturating_sub(1))
        } else {
            0
        };
        for skip in start_skip..levels {
            let (try_size, try_data): (u32, std::borrow::Cow<'_, [u8]>) = if skip == 0 {
                (size, std::borrow::Cow::Borrowed(&mipped))
            } else {
                let Some((s, sliced)) = slice_cube_mips(size, &mipped, skip) else {
                    break;
                };
                (s, std::borrow::Cow::Owned(sliced))
            };
            match Self::try_cube_view_mipped(device, queue, try_size, &try_data) {
                Ok((_, view)) => {
                    self.indoor_view = view;
                    // Both probe slots start as this cube (env_probe_gpu fill_default).
                    self.probe.fill_default(device, queue, &self.indoor_view, try_size);
                    self.rebind_globals(device);
                    return;
                }
                Err(err) => {
                    egui_wgpu::prewarm::disable_after_oom();
                    crate::gpu_health::mark_oom("indoor sky", &err);
                    if try_size <= 32 {
                        break;
                    }
                }
            }
        }
    }

    /// A cube texture from six square RGBA8 faces in wgpu's order
    /// (+X, −X, +Y, −Y, +Z, −Z). Texels stay gamma-encoded; the shader
    /// squares them as Studio does.
    pub(super) fn cube_view(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        faces: &[Vec<u8>; 6],
    ) -> (wgpu::Texture, wgpu::TextureView) {
        // Each face with its mip chain (layer-major): the sky's reflection
        // on rough parts reads a blurred level (shaders/scene sky_rough).
        let data = cube_mips(size, faces);
        Self::cube_view_mipped(device, queue, size, &data)
    }

    /// Allocates a mipped cubemap inside `OutOfMemory` + `Validation` error
    /// scopes before writing face/mip data, so an OOM never floods
    /// `Queue::write_texture` validation errors or poisons `globals_bg`.
    pub(super) fn try_cube_view_mipped(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        data: &[u8],
    ) -> Result<(wgpu::Texture, wgpu::TextureView), String> {
        let levels = mip_levels(size, size);
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            },
            mip_level_count: levels,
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
        for face in 0..6u32 {
            for mip in 0..levels {
                let side = (size >> mip).max(1);
                let bytes = (side as usize) * (side as usize) * 4;
                let Some(slice) = data.get(offset..offset + bytes) else {
                    break;
                };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: face },
                        aspect: wgpu::TextureAspect::All,
                    },
                    slice,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(side * 4),
                        rows_per_image: Some(side),
                    },
                    wgpu::Extent3d {
                        width: side,
                        height: side,
                        depth_or_array_layers: 1,
                    },
                );
                offset += bytes;
            }
        }
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        Ok((tex, view))
    }

    /// A cube texture from faces already with their mip chains (cube_mips).
    pub(super) fn cube_view_mipped(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        data: &[u8],
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("sky"),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 6,
                },
                mip_level_count: mip_levels(size, size),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            data,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        (tex, view)
    }

    pub(super) fn sky_globals_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        let frag = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky globals"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                frag(2, wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::Cube,
                    multisampled: false,
                }),
                frag(3, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        })
    }

    pub(super) fn sky_globals_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        sky: &wgpu::TextureView,
        sky_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky globals"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(sky) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sky_sampler) },
            ],
        })
    }

    /// Sets the skybox: six square RGBA8 faces of `size` in wgpu's cube
    /// order (+X, −X, +Y, −Y, +Z, −Z). `size` 0 = no skybox.
    /// `mipped`: the six faces with their mip chains, layer-major (cube_mips).
    pub fn set_sky(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        mipped: Option<&[u8]>,
    ) {
        self.sky_gen = self.sky_gen.wrapping_add(1);
        self.sky_env_key = None;
        self.sky_env_job = None;
        self.sky_base_raw = None;
        match mipped {
            Some(f) if size > 0 => {
                let levels = mip_levels(size, size);
                let start_skip = if crate::gpu_health::oom_seen() && size > 256 {
                    (size / 256).trailing_zeros().min(levels.saturating_sub(1))
                } else {
                    0
                };
                let mut uploaded = None;
                for skip in start_skip..levels {
                    let (try_size, try_data): (u32, std::borrow::Cow<'_, [u8]>) = if skip == 0 {
                        (size, std::borrow::Cow::Borrowed(f))
                    } else {
                        let Some((s, sliced)) = slice_cube_mips(size, f, skip) else {
                            break;
                        };
                        (s, std::borrow::Cow::Owned(sliced))
                    };
                    match Self::try_cube_view_mipped(device, queue, try_size, &try_data) {
                        Ok((tex, view)) => {
                            uploaded = Some((tex, view, try_size, try_data));
                            break;
                        }
                        Err(err) => {
                            egui_wgpu::prewarm::disable_after_oom();
                            crate::gpu_health::mark_oom("sky", &err);
                            if try_size <= 32 {
                                break;
                            }
                        }
                    }
                }
                let Some((tex, view, actual_size, actual_data)) = uploaded else {
                    // Keep the existing valid `sky_tex`/`sky_view` so `globals_bg`
                    // stays valid and the viewport keeps rendering.
                    return;
                };
                self.sky_tex = tex;
                self.sky_view = view;
                self.sky_size = actual_size;
                let pre = renge_core::mech::ENV_PREFILTER_SIZE;
                if actual_size >= pre * 2 {
                    let actual_levels = mip_levels(actual_size, actual_size) as usize;
                    let base = reflection_base_mip(actual_size) as usize;
                    let w = (actual_size >> base) as usize;
                    let face_len: usize = (0..actual_levels)
                        .map(|l| ((actual_size >> l).max(1) as usize).pow(2) * 4)
                        .sum();
                    let base_off: usize = (0..base)
                        .map(|l| ((actual_size >> l).max(1) as usize).pow(2) * 4)
                        .sum();
                    let bytes = w * w * 4;
                    // (a face size that isn't 128 x a power of two has no
                    // 128px level: no prefiltered environment for it)
                    if w == pre as usize && actual_data.len() >= 6 * face_len {
                        let mut raw = Vec::with_capacity(6 * bytes);
                        for face in 0..6 {
                            let o = face * face_len + base_off;
                            raw.extend_from_slice(&actual_data[o..o + bytes]);
                        }
                        self.sky_base_raw = Some(std::sync::Arc::new(raw));
                    }
                }
            }
            _ => self.sky_size = 0,
        }
        self.rebind_globals(device);
    }

    /// Keeps mips `base..levels` of `sky_tex` matching Studio's
    /// `PrefilteredEnvTexture` when an Atmosphere is active: evaluates
    /// `AdvSkyLinearEnvFS` (sky + haze + sun glare) at 128px, then builds
    /// the filtered mip levels.
    pub(super) fn upload_sky_env_mips(&self, queue: &wgpu::Queue, base: u32, mips: Vec<(u32, Vec<u8>)>) {
        for (i, (w, bytes)) in mips.into_iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.sky_tex,
                    mip_level: base + i as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(w),
                },
                wgpu::Extent3d {
                    width: w,
                    height: w,
                    depth_or_array_layers: 6,
                },
            );
        }
    }

    pub(super) fn update_sky_env(&mut self, queue: &wgpu::Queue, globals: &mut Globals) {
        // Collect any finished background prefilter first.
        if let Some((_, rx)) = &self.sky_env_job {
            match rx.try_recv() {
                Ok((gen, base, key, mips)) => {
                    self.sky_env_job = None;
                    if gen == self.sky_gen {
                        self.upload_sky_env_mips(queue, base, mips);
                        self.sky_env_key = key;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.sky_env_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let pre = renge_core::mech::ENV_PREFILTER_SIZE;
        let active = globals.atmos[3] > 0.5 && globals.params[3] > 0.5 && self.sky_size >= pre * 2;
        let desired_key = if active {
            if self.sky_base_raw.is_none() {
                globals.atmos_glare[3] = 0.0;
                return;
            }
            Some(SkyEnvKey::from_globals(self.sky_gen, globals))
        } else {
            None
        };
        if self.sky_env_key != desired_key {
            if let Some(base_raw) = self.sky_base_raw.clone() {
                let base = reflection_base_mip(self.sky_size);
                let sync = renge_core::assets::sync_decode() || rbx_dom_weak::deterministic();
                if sync {
                    let mips = prefilter_env_mips(&base_raw, pre, active.then_some(globals));
                    self.upload_sky_env_mips(queue, base, mips);
                    self.sky_env_key = desired_key;
                } else if self.sky_env_job.is_none() {
                    // Run GGX cubemap prefiltering off the main thread (one job
                    // at a time so continuous clock changes coalesce cleanly).
                    let sky_gen = self.sky_gen;
                    let atmos = active.then_some(*globals);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let job_raw = base_raw.clone();
                    let spawned = std::thread::Builder::new()
                        .name("renge-sky-env".into())
                        .spawn(move || {
                            let mips = prefilter_env_mips(&job_raw, pre, atmos.as_ref());
                            let _ = tx.send((sky_gen, base, desired_key, mips));
                        });
                    if spawned.is_ok() {
                        self.sky_env_job = Some((desired_key, rx));
                    } else {
                        let mips = prefilter_env_mips(&base_raw, pre, atmos.as_ref());
                        self.upload_sky_env_mips(queue, base, mips);
                        self.sky_env_key = desired_key;
                    }
                }
            }
        }
        globals.atmos_glare[3] = if active && self.sky_env_key.is_some() { 1.0 } else { 0.0 };
    }

    /// Loads or caches a single celestial texture (`Sky.SunTextureId` or `Sky.MoonTextureId`).
    /// Returns `true` if the cached view changed.
    pub(super) fn load_celestial_view(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        token: u32,
        cached_token: &mut u32,
        cached_view: &mut Option<wgpu::TextureView>,
        pending: &mut bool,
    ) -> bool {
        if token == 0 {
            let changed = cached_view.is_some();
            *cached_token = 0;
            *cached_view = None;
            *pending = false;
            return changed;
        }
        if token == *cached_token && !*pending {
            return false;
        }
        let Some(uri) = crate::lighting::sun_texture_uri(token) else {
            let changed = cached_view.is_some();
            *cached_token = token;
            *cached_view = None;
            *pending = false;
            return changed;
        };
        let bytes = if let Some(b) = renge_core::assets::read_local_bytes(&uri, None) {
            Some(b)
        } else if let Some(a) = renge_core::assets::asset_ref(&uri) {
            match renge_core::assets::public_prefetch(a.id) {
                renge_core::assets::Fetch::Ready(b) => Some(b),
                renge_core::assets::Fetch::Pending => {
                    let changed = cached_view.is_some();
                    *cached_token = token;
                    *cached_view = None;
                    *pending = true;
                    return changed;
                }
                renge_core::assets::Fetch::Unavailable(_) => None,
            }
        } else {
            None
        };
        *cached_token = token;
        *pending = false;
        let Some(bytes) = bytes else {
            let changed = cached_view.is_some();
            *cached_view = None;
            return changed;
        };
        let Ok(img) = renge_core::texture::decode(&bytes) else {
            let changed = cached_view.is_some();
            *cached_view = None;
            return changed;
        };
        let max_dim = device.limits().max_texture_dimension_2d;
        if img.width == 0 || img.height == 0 || img.width > max_dim || img.height > max_dim
            || img.pixels.len() != (img.width as usize) * (img.height as usize) * 4
        {
            let changed = cached_view.is_some();
            *cached_view = None;
            return changed;
        }
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: img.width,
                height: img.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            egui_wgpu::prewarm::disable_after_oom();
            crate::gpu_health::mark_oom(label, &err.to_string());
            let changed = cached_view.is_some();
            *cached_view = None;
            return changed;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "{label} allocation failed ({}x{}): {err}", img.width, img.height);
            let changed = cached_view.is_some();
            *cached_view = None;
            return changed;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &img.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(img.width * 4),
                rows_per_image: Some(img.height),
            },
            wgpu::Extent3d {
                width: img.width,
                height: img.height,
                depth_or_array_layers: 1,
            },
        );
        *cached_view = Some(tex.create_view(&Default::default()));
        true
    }

    /// Loads or caches the GPU textures for `Sky.SunTextureId` (`@binding(0)`)
    /// and `Sky.MoonTextureId` (`@binding(2)`) into a single `@group(1)` bind
    /// group for `fs_sky`. Falls back cleanly to procedural discs when absent.
    pub(super) fn sync_celestial_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, sun_token: u32, moon_token: u32) {
        let sun_changed = Self::load_celestial_view(
            device, queue, "sun texture", sun_token,
            &mut self.sun_tex_token, &mut self.sun_tex_view, &mut self.sun_tex_pending,
        );
        let moon_changed = Self::load_celestial_view(
            device, queue, "moon texture", moon_token,
            &mut self.moon_tex_token, &mut self.moon_tex_view, &mut self.moon_tex_pending,
        );
        if !sun_changed && !moon_changed {
            return;
        }
        if self.sun_tex_view.is_none() && self.moon_tex_view.is_none() {
            self.sun_tex_bg = None;
            return;
        }
        let mut entries = Vec::with_capacity(if self.full_bindings { 6 } else { 4 });
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(self.sun_tex_view.as_ref().unwrap_or(&self.black_view)),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&self.sky_sampler),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(self.moon_tex_view.as_ref().unwrap_or(&self.black_view)),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(&self.black_view),
        });
        if self.full_bindings {
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&self.packed_marker_view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&self.packed_marker_view),
            });
        }
        self.sun_tex_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("celestial textures"),
            layout: &self.tex_layout,
            entries: &entries,
        }));
    }
}
