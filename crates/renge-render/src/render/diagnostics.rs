//! Looking inside: reading the picture back, the pixel inspector, counters and the RENGE_ switches for them.

use super::*;

/// Counters for the last frame (shown in the bench report).
#[derive(Default, Debug, Clone, Copy)]
pub struct RenderStats {
    pub items: usize,
    pub static_instances: usize,
    pub batches: usize,
    pub per_frame_items: usize,
    pub drawn_instances: usize,
    pub draw_calls: usize,
    pub culled_batches: usize,
    pub lod_skipped: usize,
    /// Moving shadow casters the view didn't draw (out of view, too far or
    /// too small on screen) kept for the shadow maps.
    pub shadow_only: usize,
    /// Moving instances drawn into the sun cascades redrawn this frame.
    pub shadow_casters: usize,
    pub rebuilds: u64,
}

pub(super) fn env_cull_export() -> Option<&'static std::path::Path> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("RENGE_CULL_EXPORT").map(std::path::PathBuf::from))
        .as_deref()
}

pub(super) fn env_render_diagnostics() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_RENDER_DIAGNOSTICS").is_some())
}

pub(super) fn env_terrain_capture_id() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_TERRAIN_CAPTURE_ID").is_some())
}

pub(super) fn env_terrain_capture_no_ao() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_TERRAIN_CAPTURE_NO_AO").is_some())
}

pub(super) fn env_material_time() -> Option<f32> {
    static TIME: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *TIME.get_or_init(|| std::env::var("RENGE_MATERIAL_TIME").ok().and_then(|t| t.parse().ok()))
}

pub(super) fn env_diagnostic_back() -> bool {
    static BACK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static SWITCH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    *BACK.get_or_init(|| std::env::var_os("RENGE_CULL_BACK").is_some())
        || SWITCH
            .get_or_init(|| std::env::var_os("RENGE_CULL_SWITCH").map(std::path::PathBuf::from))
            .as_deref()
            .is_some_and(|p| p.exists())
}

pub(super) fn env_items_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_ITEMS_DIAG").is_some())
}

/// RENGE_DRAW_TOP=N: every N frames, print the meshes with the most
/// triangles drawn per frame, per pass (a measurement switch).
pub(super) mod draw_top {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static ACC: RefCell<(u32, HashMap<(u8, usize), (u64, u64, u64)>)> = RefCell::new((0, HashMap::new()));
    }
    pub fn every() -> Option<u32> {
        static N: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
        *N.get_or_init(|| std::env::var("RENGE_DRAW_TOP").ok().and_then(|v| v.parse().ok()))
    }
    /// pass 0 scene, 1 + i sun cascade i; `tris` per instance.
    pub fn add(pass: u8, slot: usize, tris: u64, instances: u64) {
        if every().is_none() {
            return;
        }
        ACC.with(|a| {
            let mut a = a.borrow_mut();
            let e = a.1.entry((pass, slot)).or_default();
            e.0 += tris * instances;
            e.1 += instances;
            e.2 = tris;
        });
    }
    pub fn end_frame() {
        let Some(n) = every() else { return };
        ACC.with(|a| {
            let mut a = a.borrow_mut();
            a.0 += 1;
            if a.0 < n {
                return;
            }
            let frames = a.0 as f64;
            for pass in [0u8, 1, 2, 3, 4] {
                let mut v: Vec<_> = a.1.iter().filter(|e| e.0 .0 == pass).map(|(k, e)| (k.1, *e)).collect();
                let total: u64 = v.iter().map(|e| e.1 .0).sum();
                v.sort_by_key(|e| std::cmp::Reverse(e.1 .0));
                eprintln!("DRAWTOP pass={} ktris/frame={:.0} meshes={}", ["scene", "cascade0", "cascade1", "cascade2", "cascade3"][pass as usize], total as f64 / frames / 1e3, v.len());
                for (slot, (t, i, per)) in v.iter().take(15) {
                    eprintln!("DRAWTOP   slot {slot:6} tris/inst {per:7} inst/frame {:8.1} ktris/frame {:8.1}", *i as f64 / frames, *t as f64 / frames / 1e3);
                }
            }
            a.0 = 0;
            a.1.clear();
        });
    }
}

impl Renderer {
    /// The last frame as shown (RGBA8, top row first): width, height,
    /// pixels. Waits for the GPU; for tests.
    pub fn read_frame(&self, rs: &egui_wgpu::RenderState) -> Option<(u32, u32, Vec<u8>)> {
        // (the frame's commands are submitted before the copy)
        crate::render_thread::wait();
        let target = self.target.as_ref()?;
        let [w, h] = target.out;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read frame"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = rs
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("read frame"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.display,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        rs.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        rs.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let o = (y * row) as usize;
            out.extend_from_slice(&data[o..o + (w * 4) as usize]);
        }
        drop(data);
        buf.unmap();
        Some((w, h, out))
    }

    /// Raw RGBA16Float scene before bloom/tone, for render diagnostics.
    pub fn read_hdr(&self, rs: &egui_wgpu::RenderState) -> Option<(u32, u32, Vec<u8>)> {
        let target = self.target.as_ref()?;
        {
            if let Ok(path) = std::env::var("RENGE_DUMP_HDR") {
                if let Some((bloom_tex, bright_cap, half)) = self.postfx.bloom_dump_textures() {
                    if let Some(texture) = bright_cap {
                        if let Some((w, h, data)) = self.read_hdr_texture(rs, texture, half) {
                            let _ = std::fs::write(format!("{path}.extract-{w}x{h}"), data);
                        }
                    }
                    if let Some((w, h, data)) = self.read_hdr_texture(rs, bloom_tex, half) {
                        let _ = std::fs::write(format!("{path}.bloom-{w}x{h}"), data);
                    }
                }
                // The scene environment probe's current slot, level 0 (env_probe.rs).
                for f in 0..6 {
                    let size = [env_probe_gpu::SIZE; 2];
                    if let Some((w,h,data)) = self.read_hdr_layer(rs, &self.probe.slots[self.probe.cur], size, f) {
                        let _ = std::fs::write(format!("{path}.probe{f}-{w}x{h}"), data);
                    }
                }
            }
        }
        self.read_hdr_texture(rs, &target.hdr, target.size)
    }

    pub(super) fn read_hdr_texture(&self, rs: &egui_wgpu::RenderState, texture: &wgpu::Texture, size: [u32; 2]) -> Option<(u32,u32,Vec<u8>)> {
        self.read_hdr_layer(rs, texture, size, 0)
    }

    pub(super) fn read_hdr_layer(&self, rs: &egui_wgpu::RenderState, texture: &wgpu::Texture, size: [u32; 2], layer: u32) -> Option<(u32,u32,Vec<u8>)> {
        crate::render_thread::wait();
        let [w, h] = size;
        let encoded_10a2 = texture.format() == SCENE_FORMAT;
        let bpp = if encoded_10a2 { 4 } else { 8 };
        let row = (w * bpp).div_ceil(256) * 256;
        let buf = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read HDR"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = rs
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("read HDR"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        rs.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        rs.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 8) as usize);
        if encoded_10a2 {
            let inv_k = 4.0 / self.gui_exposure.max(1e-4);
            let f32_to_f16 = |v: f32| -> u16 {
                let bits = v.to_bits();
                let sign = ((bits >> 16) & 0x8000) as u16;
                let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
                let mant = bits & 0x007f_ffff;
                if exp <= 0 {
                    sign
                } else if exp >= 31 {
                    sign | 0x7c00
                } else {
                    sign | ((exp as u16) << 10) | ((mant >> 13) as u16)
                }
            };
            for y in 0..h {
                let o = (y * row) as usize;
                for px in data[o..o + (w * 4) as usize].chunks_exact(4) {
                    let word = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                    let r = (word & 0x3ff) as f32 / 1023.0;
                    let g = ((word >> 10) & 0x3ff) as f32 / 1023.0;
                    let b = ((word >> 20) & 0x3ff) as f32 / 1023.0;
                    let a = ((word >> 30) & 0x3) as f32 / 3.0;
                    for c in [r * r * inv_k, g * g * inv_k, b * b * inv_k, a] {
                        out.extend_from_slice(&f32_to_f16(c).to_le_bytes());
                    }
                }
            }
        } else {
            for y in 0..h {
                let o = (y * row) as usize;
                out.extend_from_slice(&data[o..o + (w * 8) as usize]);
            }
        }
        drop(data);
        buf.unmap();
        Some((w, h, out))
    }

    /// Arms a one-shot Pixel Path Inspector capture for the upcoming frame.
    pub fn begin_pixel_capture(
        &mut self,
        rs: &egui_wgpu::RenderState,
        meta: crate::pixel_probe::CaptureMeta,
    ) -> bool {
        self.pixel_probe.begin_capture(&rs.device, &rs.queue, meta)
    }

    pub fn pixel_probe_busy(&self) -> bool {
        self.pixel_probe.busy()
    }

    pub fn pixel_probe_recording(&self) -> bool {
        self.pixel_probe.is_recording()
    }

    pub fn release_pixel_probe(&mut self) {
        self.pixel_probe.release();
        for p in &mut self.probe_pipelines {
            *p = None;
        }
    }

    /// Finalizes a recording pixel capture after all post-display passes
    /// (`draw_adorn`, `draw_highlights`) have run: copies the `9×9` loupe patch
    /// from `target.display` and schedules the non-blocking `map_async`.
    pub fn finish_pixel_capture(&mut self, rs: &egui_wgpu::RenderState) {
        if !self.pixel_probe.is_recording() {
            return;
        }
        let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("pixel probe finish"),
        });
        if let Some(t) = self.target.as_ref() {
            self.pixel_probe.copy_loupe(&mut enc, &t.display, t.out);
        }
        let after = self.pixel_probe.finish_recording();
        crate::render_thread::perform(&rs.queue, vec![enc], after);
    }

    /// Non-blocking poll for a completed Pixel Path Inspector capture.
    pub fn poll_pixel_capture(
        &mut self,
        rs: &egui_wgpu::RenderState,
    ) -> Option<renge_core::profiler::pixel_inspect::PixelInspectResult> {
        self.pixel_probe.poll(&rs.device)
    }

    /// Whether the renderer actively draws the EVSM local light shadow atlas
    /// (`LightShadows`). When false (reduced bindings), callers clear
    /// `LightRaw.extra[3]` to `-1.0` so shadowed Realistic local lights fall
    /// back to `light_occlusion` instead of sampling a dummy atlas.
    pub fn has_local_light_shadows(&self) -> bool {
        !self.reduced && !self.lshadow.disabled
    }

    /// Returns `(backend_name, binding_tier, current_msaa_samples)` for metadata.
    pub fn pixel_inspect_env_info(&self) -> (String, String, u32) {
        let backend = format!("{:?}", self.caps.backend);
        let tier = if self.tight {
            "Tight (<=13 tex)"
        } else if self.reduced {
            "Reduced (<=16 tex)"
        } else {
            "Full"
        }
        .to_string();
        let samples = self.target.as_ref().map_or(1, |t| t.samples);
        (backend, tier, samples)
    }

    /// CPU-side lighting, shadow cascade, lightgrid, local light cluster, and
    /// active PostFX attribution at `world_pos`.
    pub fn attribute_lighting(
        &self,
        doc: &renge_core::doc::Document,
        world_pos: Vec3,
        lights: &[LightRaw],
        light_refs: &[Ref],
        lightgrid: Option<&crate::lightgrid::LightGrid>,
    ) -> renge_core::profiler::pixel_inspect::LightingAttribution {
        use renge_core::profiler::pixel_inspect::{LightingAttribution, LocalLightHit};

        let g: Globals = self.vf.base.unwrap_or_else(bytemuck::Zeroable::zeroed);
        let pf = &self.last_postfx;

        // Which sun shadow cascade sphere contains world_pos (innermost first)?
        let mut sun_cascade = None;
        for ci in 0..4 {
            let s = g.sun_sphere[ci];
            let r2 = s[3];
            if r2 > 0.0 {
                let dx = world_pos.x - s[0];
                let dy = world_pos.y - s[1];
                let dz = world_pos.z - s[2];
                if dx * dx + dy * dy + dz * dz <= r2 {
                    sun_cascade = Some(ci as u8);
                    break;
                }
            }
        }

        // LightGrid trilinear sample at world_pos (reusing effects::SceneLight math).
        let (lightgrid_skylight, lightgrid_sun) = if let Some(grid) = lightgrid {
            let origin = Vec3::new(
                grid.origin[0] as f32,
                grid.origin[1] as f32,
                grid.origin[2] as f32,
            );
            let dims = crate::lightgrid::dims();
            let p = (world_pos - origin) / 4.0 - Vec3::splat(0.5);
            let ix = p.x.floor() as i32;
            let iy = p.y.floor() as i32;
            let iz = p.z.floor() as i32;
            if ix >= 0
                && iy >= 0
                && iz >= 0
                && (ix as usize) < dims[0]
                && (iy as usize) < dims[1]
                && (iz as usize) < dims[2]
            {
                let idx = ((iy as usize * dims[2] + iz as usize) * dims[0] + ix as usize) * 2;
                if idx + 1 < grid.data.len() {
                    (
                        Some(grid.data[idx] as f32 / 255.0),
                        Some(grid.data[idx + 1] as f32 / 255.0),
                    )
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        // Local lights whose reach covers world_pos.
        let mut local_lights = Vec::new();
        for (i, l) in lights.iter().enumerate() {
            let pos = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]);
            let range = l.pos_range[3];
            let mut reach = range;
            if l.color[3] > 1.5 {
                reach += (l.surface_u[3] * l.surface_u[3] + l.surface_v[3] * l.surface_v[3]).sqrt();
            }
            let dist = (world_pos - pos).length();
            if dist > reach {
                continue;
            }
            let r = light_refs.get(i).copied();
            let path = r.map_or_else(
                || format!("Light #{i}"),
                |rf| renge_core::profiler::pixel_inspect::instance_path(doc, rf),
            );
            let kind = if l.color[3] < 0.5 {
                "PointLight"
            } else if l.color[3] < 1.5 {
                "SpotLight"
            } else {
                "SurfaceLight"
            }
            .to_string();
            let shadow_mode = if l.extra[2] <= 0.5 {
                "Unshadowed".to_string()
            } else if l.extra[3] >= 0.0 {
                format!("ShadowMap (slot {})", l.extra[3].round() as i32)
            } else {
                "VoxelOcc raymarch".to_string()
            };
            let rgb = [l.color[0], l.color[1], l.color[2]];
            let brightness = rgb[0].max(rgb[1]).max(rgb[2]);
            local_lights.push(LocalLightHit {
                instance_ref: r,
                path,
                kind,
                distance: dist,
                range,
                brightness,
                color: rgb,
                shadow_mode,
            });
        }
        local_lights.sort_by(|a, b| a.distance.total_cmp(&b.distance));

        let mut active_postfx = Vec::new();
        if pf.dof[3] > 0.0 || pf.dof[2] > 0.0 {
            active_postfx.push(format!("DepthOfField (far={:.2}, near={:.2})", pf.dof[3], pf.dof[2]));
        }
        if pf.bloom_allowed && pf.bloom_intensity > 0.0001 {
            active_postfx.push(format!(
                "Bloom (int={:.2}, thresh={:.2}, size={:.0})",
                pf.bloom_intensity, pf.bloom_threshold, pf.bloom_size
            ));
        }
        if pf.sun_rays_enabled && pf.sun_rays_intensity > 0.0 {
            active_postfx.push(format!("SunRays (int={:.2})", pf.sun_rays_intensity));
        }
        if pf.blur_size > 0.0 {
            active_postfx.push(format!("Blur (size={:.1})", pf.blur_size));
        }
        if pf.cc_enabled {
            active_postfx.push(format!(
                "ColorCorrection (br={:.2}, ct={:.2}, sat={:.2})",
                pf.cc_brightness, pf.cc_contrast, pf.cc_saturation
            ));
        }

        LightingAttribution {
            world_pos: world_pos.to_array(),
            sun_cascade,
            sun_irradiance: g.sun_dir[3],
            sun_shadows_enabled: g.bloom[2] > 0.5,
            lightgrid_skylight,
            lightgrid_sun,
            env_diffuse_scale: g.sky_grad[0][3],
            env_specular_scale: g.env_spec[0],
            env_probe_blend: g.env_spec[3],
            fog_enabled: g.fog[2] > 0.5,
            atmosphere_density: g.atmos[3],
            local_lights,
            active_postfx,
        }
    }
}
