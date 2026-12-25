//! The sun's shadows of things that stand still, kept between frames.

use super::*;

/// Index into `Renderer::meshes`: built-in shapes first, then loaded meshes.
/// The depth of each sun cascade's static casters (static cells and solid
/// terrain), kept while they and the cascade stay the same. A due cascade
/// copies it back (a full-tile depth write) and draws only this frame's
/// moving parts and the grass over it. The depth map is the nearest caster
/// per texel, whatever the order, so the result is the full redraw's. Studio
/// keeps its cascades too (tiled depth cache); on a low-end laptop
/// Place B redrew 1.3M static caster triangles a frame, Studio's Play drew
/// 60-68k (stats().ShadowsTriangleCount). RENGE_SHADOW_CACHE=0: off.
pub(super) struct SunCache {
    pub(super) enabled: bool,
    pub(super) max_entries: usize,
    pub(super) tick: u64,
    pub(super) slots: [Option<SunCacheSlot>; crate::sun_shadow::CASCADES],
}

pub(super) struct SunCacheEntry {
    /// Cascade centre the relative `planes` were built around.
    pub(super) centre: Vec3,
    /// The side planes of the caster box the cached depth was drawn for.
    pub(super) planes: [glam::Vec4; 4],
    pub(super) tex: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) static_h_bg: wgpu::BindGroup,
    pub(super) key: Option<u64>,
    pub(super) last_used: u64,
    pub(super) skinned_ranges: Vec<((usize, usize), u32, u32)>,
    pub(super) skinned_cutout_ranges: Vec<((usize, usize), u32, u32)>,
}

pub(super) struct SunCacheWork {
    pub(super) tex: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) h_bg: wgpu::BindGroup,
}

pub(super) struct SunCacheSlot {
    pub(super) side: u32,
    pub(super) entries: Vec<SunCacheEntry>,
    /// Lazily allocated scratch depth map used only when moving casters
    /// composite on top of a cached static cascade.
    pub(super) work: Option<SunCacheWork>,
}

impl SunCacheSlot {
    pub(super) fn ensure_work(&mut self, device: &wgpu::Device, sun: &crate::sun_shadow::SunShadows) -> bool {
        if self.work.is_some() {
            return true;
        }
        if crate::gpu_health::oom_seen() {
            return false;
        }
        let side = self.side;
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun cascade cache work"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let h_bg = sun.bind_depth(device, &view);
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("sun cascade cache", &err.to_string());
            return false;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "sun cascade cache work allocation failed ({side}x{side}): {err}");
            return false;
        }
        self.work = Some(SunCacheWork { tex, view, h_bg });
        true
    }
}

/// Per-cascade LRU entry cap for `SunCache`: cascade 3 (`2048²`, ~170-stud
/// snap grid) needs only 1 cached depth map (saving ~50 MiB vs 4 entries),
/// while cascades 1–2 keep up to 2 entries on desktop.
pub(super) fn sun_cache_max_entries(ci: usize, base_max: usize) -> usize {
    if base_max <= 1 || ci >= 3 {
        1
    } else {
        2.min(base_max)
    }
}

impl SunCache {
    pub(super) fn on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var("RENGE_SHADOW_CACHE").ok().as_deref() != Some("0"))
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn clear(&mut self) {
        for slot in &mut self.slots {
            *slot = None;
        }
    }

    pub(super) fn new(caps: &crate::gpu_caps::GpuCaps, tight: bool) -> Self {
        // OpenGL drivers do not reliably support Depth32Float
        // texture-to-texture copies; Vulkan/Metal/DX12 handle hardware
        // depth copies cleanly with zero `@builtin(frag_depth)` penalty.
        let enabled = Self::on() && caps.use_sun_cache();
        let max_entries = if tight {
            1
        } else {
            4
        };
        SunCache {
            enabled,
            max_entries,
            tick: 0,
            slots: std::array::from_fn(|_| None),
        }
    }

    /// Drops the cached cascades that one of these changed casters reaches.
    pub(super) fn invalidate(&mut self, spheres: &[(Vec3, f32)]) {
        if spheres.is_empty() {
            return;
        }
        for slot in self.slots.iter_mut().flatten() {
            for entry in &mut slot.entries {
                if entry.key.is_some()
                    && spheres.iter().any(|(c, r)| {
                        let rel = *c - entry.centre;
                        entry.planes.iter().all(|p| p.truncate().dot(rel) + p.w >= -r)
                    })
                {
                    entry.key = None;
                }
            }
        }
    }

    /// Drops the cached cascades whose orthographic caster box intersects any
    /// dirty terrain AABB (prevents stale LRU hits when looking back).
    pub(super) fn invalidate_boxes(&mut self, boxes: &[(Vec3, Vec3)]) {
        if boxes.is_empty() {
            return;
        }
        for slot in self.slots.iter_mut().flatten() {
            for entry in &mut slot.entries {
                if entry.key.is_some()
                    && boxes
                        .iter()
                        .any(|&(lo, hi)| box_visible_planes(&entry.planes, entry.centre, lo, hi))
                {
                    entry.key = None;
                }
            }
        }
    }

    /// Invalidates all cached cascade entries (e.g. `clear_terrain`).
    pub(super) fn invalidate_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            for entry in &mut slot.entries {
                entry.key = None;
            }
        }
    }

    /// Returns the matching cached entry index for `(ci, side, key)` if present,
    /// updating its LRU timestamp.
    pub(super) fn lookup(&mut self, ci: usize, side: u32, key: u64) -> Option<usize> {
        if !self.enabled {
            return None;
        }
        let slot = self.slots[ci].as_mut().filter(|s| s.side == side)?;
        let idx = slot.entries.iter().position(|e| e.key == Some(key))?;
        self.tick = self.tick.wrapping_add(1);
        slot.entries[idx].last_used = self.tick;
        Some(idx)
    }

    pub(super) fn entry_mut(&mut self, ci: usize, idx: usize) -> Option<&mut SunCacheEntry> {
        self.slots[ci].as_mut()?.entries.get_mut(idx)
    }

    pub(super) fn alloc_entry(
        device: &wgpu::Device,
        sun: &crate::sun_shadow::SunShadows,
        side: u32,
        tick: u64,
    ) -> Option<SunCacheEntry> {
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun cascade cache"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let static_h_bg = sun.bind_depth(device, &view);
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            crate::gpu_health::mark_oom("sun cascade cache", &err.to_string());
            return None;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "sun cascade cache allocation failed ({side}x{side}): {err}");
            return None;
        }
        Some(SunCacheEntry {
            centre: Vec3::ZERO,
            planes: [glam::Vec4::ZERO; 4],
            tex,
            view,
            static_h_bg,
            key: None,
            last_used: tick,
            skinned_ranges: Vec::new(),
            skinned_cutout_ranges: Vec::new(),
        })
    }

    /// Acquires a free or LRU-evicted entry in cascade `ci`'s slot (sized to
    /// `side` texels square so full-texture `Depth32Float` copies always match).
    pub(super) fn acquire(
        &mut self,
        device: &wgpu::Device,
        sun: &crate::sun_shadow::SunShadows,
        ci: usize,
        side: u32,
    ) -> Option<usize> {
        if !self.enabled {
            return None;
        }
        let max_entries = if crate::gpu_health::oom_seen() {
            1
        } else {
            sun_cache_max_entries(ci, self.max_entries)
        };
        if self.slots[ci].as_ref().is_none_or(|s| s.side != side) {
            self.slots[ci] = Some(SunCacheSlot {
                side,
                entries: Vec::with_capacity(max_entries),
                work: None,
            });
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let slot = self.slots[ci].as_mut()?;
        // Prefer an already-invalidated entry first.
        if let Some(idx) = slot.entries.iter().position(|e| e.key.is_none()) {
            slot.entries[idx].last_used = tick;
            return Some(idx);
        }
        // Grow up to `max_entries` before evicting live entries.
        if slot.entries.len() < max_entries {
            if let Some(entry) = Self::alloc_entry(device, sun, side, tick) {
                let idx = slot.entries.len();
                slot.entries.push(entry);
                return Some(idx);
            }
        }
        // Evict the least-recently-used entry.
        let lru = slot
            .entries
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| e.last_used)
            .map(|(i, _)| i)?;
        slot.entries[lru].last_used = tick;
        Some(lru)
    }
}
