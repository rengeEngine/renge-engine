//! Smooth terrain on the graphics chip: ground, grass and water by chunk.

use super::*;

/// Compact GPU vertex for solid terrain (28 B vs 44 B `TerrainVertex`, drops unused `wind_local`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct SolidTerrainVertex {
    pub(super) pos: [f32; 3],
    pub(super) normal: [i8; 4],
    pub(super) palette: [u8; 4],
    pub(super) axis: [u8; 4],
    pub(super) rnd: [u8; 4],
}

/// Compact GPU vertex for decoration grass (36 B vs 44 B `TerrainVertex`).
/// `pal_flags = [palette[0], palette[3] (grass flag), axis[3] (near flag), 0]`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct GrassVertex {
    pub(super) pos: [f32; 3],
    pub(super) normal: [i8; 4],
    pub(super) pal_flags: [u8; 4],
    pub(super) wind_local: [f32; 4],
}

/// Compact GPU vertex for streamed terrain water (28 B vs 64 B `Vertex`, zero instance buffer).
/// `axes = [axis0, axis1, axis2, corner]`, `rnd = [rand0, rand1, rand2, 0]`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct TerrainWaterVertex {
    pub(super) pos: [f32; 3],
    pub(super) normal: [i16; 4],
    pub(super) axes: [u8; 4],
    pub(super) rnd: [u8; 4],
}

const _: () = {
    assert!(std::mem::size_of::<SolidTerrainVertex>() == 28);
    assert!(std::mem::size_of::<GrassVertex>() == 36);
    assert!(std::mem::size_of::<TerrainWaterVertex>() == 28);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VertexSlabAlloc {
    pub(super) slab_id: u32,
    pub(super) start_vert: u32,
    pub(super) count_verts: u32,
}

/// Pure coalescing free-list allocator for a single slab (tested without a GPU).
pub(super) struct FreeList {
    pub(super) cap: u32,
    pub(super) used: u32,
    /// Sorted, non-overlapping `(start, count)` ranges.
    pub(super) ranges: Vec<(u32, u32)>,
}

impl FreeList {
    pub(super) fn new(cap: u32, initial_used: u32) -> Self {
        let ranges = if cap > initial_used {
            vec![(initial_used, cap - initial_used)]
        } else {
            Vec::new()
        };
        Self { cap, used: initial_used, ranges }
    }

    pub(super) fn alloc_best_fit(&mut self, count: u32) -> Option<u32> {
        let mut best: Option<(usize, u32)> = None;
        for (i, &(_, len)) in self.ranges.iter().enumerate() {
            if len >= count && best.is_none_or(|(_, blen)| len < blen) {
                best = Some((i, len));
                if len == count {
                    break;
                }
            }
        }
        let (idx, len) = best?;
        let start = self.ranges[idx].0;
        if len == count {
            self.ranges.remove(idx);
        } else {
            self.ranges[idx] = (start + count, len - count);
        }
        self.used += count;
        Some(start)
    }

    pub(super) fn free(&mut self, start: u32, count: u32) {
        self.used = self.used.saturating_sub(count);
        if self.used == 0 {
            self.ranges.clear();
            self.ranges.push((0, self.cap));
            return;
        }
        let pos = self.ranges.partition_point(|&(s, _)| s < start);
        let merge_prev = pos > 0 && self.ranges[pos - 1].0 + self.ranges[pos - 1].1 == start;
        let merge_next = pos < self.ranges.len() && start + count == self.ranges[pos].0;
        match (merge_prev, merge_next) {
            (true, true) => {
                let next_len = self.ranges.remove(pos).1;
                self.ranges[pos - 1].1 += count + next_len;
            }
            (true, false) => {
                self.ranges[pos - 1].1 += count;
            }
            (false, true) => {
                self.ranges[pos].0 = start;
                self.ranges[pos].1 += count;
            }
            (false, false) => {
                self.ranges.insert(pos, (start, count));
            }
        }
    }
}

pub(super) struct VertexSlab {
    pub(super) buf: wgpu::Buffer,
    pub(super) free: FreeList,
    pub(super) dedicated: bool,
}

impl VertexSlab {
    pub(super) fn destroy_if_mobile(&mut self) {
    }
}

/// GPU vertex slab pool for streamed terrain, grass, and water chunks.
/// Suballocates chunks into shared `VERTEX | COPY_DST` slabs via
/// `queue.write_buffer`, avoiding per-chunk `create_buffer` + synchronous error
/// scopes and enabling 1–3 vertex buffer binds per pass instead of hundreds.
pub(super) struct VertexSlabPool {
    pub(super) label: &'static str,
    pub(super) stride: u32,
    pub(super) default_cap_verts: u32,
    pub(super) pooled: bool,
    pub(super) slabs: Vec<Option<VertexSlab>>,
}

impl VertexSlabPool {
    pub(super) fn new(label: &'static str, stride: u32, pooled: bool) -> Self {
        debug_assert_eq!(stride % wgpu::COPY_BUFFER_ALIGNMENT as u32, 0);
        let default_bytes: usize = 16 * 1024 * 1024;
        let default_cap_verts = (default_bytes / stride as usize).max(1) as u32;
        Self { label, stride, default_cap_verts, pooled, slabs: Vec::new() }
    }

    pub(super) fn alloc(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> Option<VertexSlabAlloc> {
        let stride = self.stride as usize;
        debug_assert_eq!(bytes.len() % stride, 0);
        let count_verts = (bytes.len() / stride) as u32;
        if count_verts == 0 {
            return None;
        }
        if self.pooled && count_verts <= self.default_cap_verts {
            let mut best: Option<(usize, u32)> = None;
            for (slab_idx, slot) in self.slabs.iter().enumerate() {
                let Some(slab) = slot.as_ref().filter(|s| !s.dedicated) else {
                    continue;
                };
                for &(_, len) in &slab.free.ranges {
                    if len >= count_verts && best.is_none_or(|(_, blen)| len < blen) {
                        best = Some((slab_idx, len));
                    }
                }
            }
            if let Some((slab_idx, _)) = best {
                if let Some(slab) = self.slabs[slab_idx].as_mut() {
                    if let Some(start_vert) = slab.free.alloc_best_fit(count_verts) {
                        queue.write_buffer(&slab.buf, start_vert as u64 * self.stride as u64, bytes);
                        return Some(VertexSlabAlloc { slab_id: slab_idx as u32, start_vert, count_verts });
                    }
                }
            }
        }
        let mut dedicated = !self.pooled || count_verts > self.default_cap_verts;
        let mut cap_verts = if dedicated { count_verts } else { self.default_cap_verts };
        let buf = loop {
            let size = (cap_verts as u64 * self.stride as u64)
                .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
                .max(wgpu::COPY_BUFFER_ALIGNMENT);
            match try_create_buffer_with_data_sized(
                device,
                queue,
                self.label,
                size,
                bytes,
                wgpu::BufferUsages::VERTEX,
            ) {
                Ok(buf) => break buf,
                Err(err) => {
                    if !dedicated && count_verts < cap_verts {
                        dedicated = true;
                        cap_verts = count_verts;
                        continue;
                    }
                    egui_wgpu::prewarm::disable_after_oom();
                    crate::gpu_health::mark_oom(self.label, &err);
                    return None;
                }
            }
        };
        let slab = VertexSlab {
            buf,
            free: FreeList::new(cap_verts, count_verts),
            dedicated,
        };
        let slab_id = if let Some(slot_idx) = self.slabs.iter().position(|s| s.is_none()) {
            self.slabs[slot_idx] = Some(slab);
            slot_idx as u32
        } else {
            let id = self.slabs.len() as u32;
            self.slabs.push(Some(slab));
            id
        };
        Some(VertexSlabAlloc { slab_id, start_vert: 0, count_verts })
    }

    pub(super) fn free(&mut self, alloc: VertexSlabAlloc) {
        let idx = alloc.slab_id as usize;
        let Some(slot) = self.slabs.get_mut(idx) else {
            return;
        };
        let Some(slab) = slot.as_mut() else {
            return;
        };
        slab.free.free(alloc.start_vert, alloc.count_verts);
        if slab.free.used == 0 {
            let reclaim = slab.dedicated
                || self.slabs.iter().filter(|s| s.as_ref().is_some_and(|s| !s.dedicated)).count() > 2;
            if reclaim {
                if let Some(mut dead) = self.slabs[idx].take() {
                    dead.destroy_if_mobile();
                }
            }
        }
    }

    pub(super) fn clear(&mut self) {
        for slot in &mut self.slabs {
            if let Some(mut dead) = slot.take() {
                dead.destroy_if_mobile();
            }
        }
        self.slabs.clear();
    }

    #[inline]
    pub(super) fn buffer(&self, slab_id: u32) -> Option<&wgpu::Buffer> {
        self.slabs.get(slab_id as usize).and_then(|s| s.as_ref()).map(|s| &s.buf)
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.slabs.iter().flatten().map(|s| s.buf.size()).sum()
    }
}

/// Spatial super-cell size in world studs: 4×4×4 LOD-0 chunks (512 studs).
pub(super) const TERRAIN_SUPER_CELL: f32 = 512.0;

pub(super) trait ChunkBounds {
    fn bounds(&self) -> (Vec3, Vec3);
}

pub(super) struct SuperCell {
    pub(super) coord: [i32; 3],
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
    pub(super) indices: Vec<u32>,
}

/// Dense contiguous chunk store with 512-stud (4×4×4 chunk) hierarchical
/// super-cells for O(1) swap-remove, cache-friendly iteration, and fast
/// coarse frustum/distance rejection across main, shadow, water, and probe passes.
pub(super) struct SpatialChunkMap<K: Copy + Eq + std::hash::Hash, V: ChunkBounds> {
    pub(super) items: Vec<V>,
    pub(super) keys: Vec<K>,
    pub(super) locs: Vec<(u32, u32)>,
    pub(super) map: rustc_hash::FxHashMap<K, u32>,
    pub(super) cells: Vec<SuperCell>,
    pub(super) cell_map: rustc_hash::FxHashMap<[i32; 3], u32>,
}

impl<K: Copy + Eq + std::hash::Hash, V: ChunkBounds> Default for SpatialChunkMap<K, V> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            keys: Vec::new(),
            locs: Vec::new(),
            map: rustc_hash::FxHashMap::default(),
            cells: Vec::new(),
            cell_map: rustc_hash::FxHashMap::default(),
        }
    }
}

impl<K: Copy + Eq + std::hash::Hash, V: ChunkBounds> SpatialChunkMap<K, V> {
    #[inline]
    pub(super) fn cell_coord(lo: Vec3, hi: Vec3) -> [i32; 3] {
        let c = (lo + hi) * (0.5 / TERRAIN_SUPER_CELL);
        [c.x.floor() as i32, c.y.floor() as i32, c.z.floor() as i32]
    }

    pub(super) fn recompute_cell_bounds(&mut self, cell_idx: usize) {
        let cell = &mut self.cells[cell_idx];
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &item_idx in &cell.indices {
            let (ilo, ihi) = self.items[item_idx as usize].bounds();
            lo = lo.min(ilo);
            hi = hi.max(ihi);
        }
        cell.lo = lo;
        cell.hi = hi;
    }

    pub(super) fn unlink_from_cell(&mut self, item_idx: usize) {
        let (cell_idx, pos) = self.locs[item_idx];
        let cell_idx = cell_idx as usize;
        let pos = pos as usize;
        let cell = &mut self.cells[cell_idx];
        cell.indices.swap_remove(pos);
        if pos < cell.indices.len() {
            let moved_item = cell.indices[pos] as usize;
            self.locs[moved_item].1 = pos as u32;
        }
        if cell.indices.is_empty() {
            let dead_coord = cell.coord;
            self.cell_map.remove(&dead_coord);
            self.cells.swap_remove(cell_idx);
            if cell_idx < self.cells.len() {
                let moved_coord = self.cells[cell_idx].coord;
                self.cell_map.insert(moved_coord, cell_idx as u32);
                for &moved_item in &self.cells[cell_idx].indices {
                    self.locs[moved_item as usize].0 = cell_idx as u32;
                }
            }
        } else {
            self.recompute_cell_bounds(cell_idx);
        }
    }

    pub(super) fn link_into_cell(&mut self, item_idx: u32, lo: Vec3, hi: Vec3) -> (u32, u32) {
        let coord = Self::cell_coord(lo, hi);
        let cell_idx = if let Some(&ci) = self.cell_map.get(&coord) {
            let cell = &mut self.cells[ci as usize];
            cell.lo = cell.lo.min(lo);
            cell.hi = cell.hi.max(hi);
            ci
        } else {
            let ci = self.cells.len() as u32;
            self.cell_map.insert(coord, ci);
            self.cells.push(SuperCell { coord, lo, hi, indices: Vec::new() });
            ci
        };
        let cell = &mut self.cells[cell_idx as usize];
        let pos = cell.indices.len() as u32;
        cell.indices.push(item_idx);
        (cell_idx, pos)
    }

    pub(super) fn insert(&mut self, key: K, value: V) -> Option<V> {
        let (lo, hi) = value.bounds();
        if let Some(&idx) = self.map.get(&key) {
            let idx_usize = idx as usize;
            let new_coord = Self::cell_coord(lo, hi);
            let old_cell = self.locs[idx_usize].0 as usize;
            let old = std::mem::replace(&mut self.items[idx_usize], value);
            if self.cells[old_cell].coord == new_coord {
                self.recompute_cell_bounds(old_cell);
            } else {
                self.unlink_from_cell(idx_usize);
                let loc = self.link_into_cell(idx, lo, hi);
                self.locs[idx_usize] = loc;
            }
            return Some(old);
        }
        let idx = self.items.len() as u32;
        self.items.push(value);
        self.keys.push(key);
        self.map.insert(key, idx);
        let loc = self.link_into_cell(idx, lo, hi);
        self.locs.push(loc);
        None
    }

    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        let idx = self.map.remove(key)? as usize;
        self.unlink_from_cell(idx);
        let removed = self.items.swap_remove(idx);
        self.keys.swap_remove(idx);
        self.locs.swap_remove(idx);
        if idx < self.items.len() {
            let moved_key = self.keys[idx];
            self.map.insert(moved_key, idx as u32);
            let (cell_idx, pos) = self.locs[idx];
            self.cells[cell_idx as usize].indices[pos as usize] = idx as u32;
        }
        Some(removed)
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.keys.clear();
        self.locs.clear();
        self.map.clear();
        self.cells.clear();
        self.cell_map.clear();
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[inline]
    pub(super) fn get_idx(&self, idx: u32) -> &V {
        &self.items[idx as usize]
    }

    #[inline]
    pub(super) fn values(&self) -> std::slice::Iter<'_, V> {
        self.items.iter()
    }

    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.keys.iter().zip(self.items.iter())
    }

    #[inline]
    pub(super) fn for_each_visible(
        &self,
        planes: &[glam::Vec4; 5],
        origin: Vec3,
        pad: Vec3,
        max_dist: Option<f32>,
        mut f: impl FnMut(u32, &V),
    ) {
        for cell in &self.cells {
            let clo = cell.lo - pad;
            let chi = cell.hi + pad;
            if !box_visible_rel(planes, origin, clo, chi) {
                continue;
            }
            if let Some(md) = max_dist {
                if box_distance(origin, clo, chi) > md {
                    continue;
                }
            }
            let all_inside = box_inside_rel(planes, origin, clo, chi);
            for &idx in &cell.indices {
                let item = &self.items[idx as usize];
                let (lo, hi) = item.bounds();
                let ilo = lo - pad;
                let ihi = hi + pad;
                if all_inside || box_visible_rel(planes, origin, ilo, ihi) {
                    f(idx, item);
                }
            }
        }
    }
}

/// Terrain palette entries: 31 SmoothGrid materials (`terrain::MATERIAL_SLOTS`)
/// × top / side / bottom. shaders/scene's `TerrainParams` holds 4 vec4s each.
pub const TERRAIN_PALETTE: usize = 93;

/// One terrain chunk's grass blade ranges (round 21) and their bounds.
pub(super) struct GrassRange {
    pub(super) start: u32,
    pub(super) ordinals: Vec<u32>,
    pub(super) allocated: usize,
    pub(super) near: bool,
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
}

impl GrassRange {
    #[cfg(test)]
    pub(super) fn count(&self, camera: Vec3) -> u32 {
        self.count_scaled(camera, 1.0)
    }

    pub(super) fn count_scaled(&self, camera: Vec3, radius_scale: f32) -> u32 {
        let distance = camera.distance(camera.clamp(self.lo, self.hi));
        let cull = if self.near {
            renge_core::mech::GRASS_NEAR_RADIUS
        } else {
            renge_core::mech::GRASS_RADIUS * radius_scale
        };
        if distance >= cull {
            return 0;
        }
        let cap = renge_core::mech::GRASS_RADIUS;
        let factor = (2.0 / (1.0 + distance.min(cap) / cap) - 1.0).clamp(0.0, 1.0);
        let group = if self.near { 3 } else { 1 };
        let limit = (((self.allocated / group) as f32 * factor).trunc() as usize * group) as u32;
        (self.ordinals.partition_point(|&o| o < limit) * 3) as u32
    }
}

pub(super) struct SolidTerrainChunk {
    pub(super) alloc: VertexSlabAlloc,
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
    pub(super) diagnostic_positions: Vec<[f32; 3]>,
}

impl ChunkBounds for SolidTerrainChunk {
    #[inline]
    fn bounds(&self) -> (Vec3, Vec3) {
        (self.lo, self.hi)
    }
}

pub(super) struct GrassChunk {
    pub(super) alloc: VertexSlabAlloc,
    pub(super) grass_ranges: Vec<GrassRange>,
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
}

impl ChunkBounds for GrassChunk {
    #[inline]
    fn bounds(&self) -> (Vec3, Vec3) {
        (self.lo, self.hi)
    }
}

/// Allocates a GPU buffer of `size` bytes and uploads `contents` without using
/// `mapped_at_creation`, so an `OutOfMemory` failure returns `Err` instead of
/// panicking inside `wgpu::util::DeviceExt::create_buffer_init`.
pub(super) fn try_create_buffer_with_data_sized(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    size: u64,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> Result<wgpu::Buffer, String> {
    let aligned_size = size
        .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
        .max(wgpu::COPY_BUFFER_ALIGNMENT);
    let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: aligned_size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let val_err = crate::gpu_caps::pop_error_scope(val_scope);
    let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
    if let Some(err) = oom_err {
        return Err(err.to_string());
    }
    if let Some(err) = val_err {
        return Err(err.to_string());
    }
    if !contents.is_empty() {
        let aligned_len = contents.len().next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT as usize);
        if aligned_len == contents.len() {
            queue.write_buffer(&buf, 0, contents);
        } else {
            let mut padded = Vec::with_capacity(aligned_len);
            padded.extend_from_slice(contents);
            padded.resize(aligned_len, 0);
            queue.write_buffer(&buf, 0, &padded);
        }
    }
    Ok(buf)
}

pub(super) fn try_create_buffer_with_data(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> Result<wgpu::Buffer, String> {
    try_create_buffer_with_data_sized(device, queue, label, contents.len() as u64, contents, usage)
}

/// Packs one solid terrain chunk into compact 28-byte `SolidTerrainVertex`
/// format, computing its AABB in the same single pass, and uploads it into
/// `pool` (None: empty or out of memory).
pub(super) fn terrain_chunk_alloc(
    pool: &mut VertexSlabPool,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    verts: &[renge_core::terrain::TerrainVertex],
) -> Option<SolidTerrainChunk> {
    if verts.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let mut packed = Vec::with_capacity(verts.len());
    for v in verts {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
        packed.push(SolidTerrainVertex {
            pos: v.pos,
            normal: v.normal,
            palette: v.palette,
            axis: v.axis,
            rnd: v.rand,
        });
    }
    let alloc = pool.alloc(device, queue, bytemuck::cast_slice(&packed))?;
    Some(SolidTerrainChunk {
        alloc,
        lo,
        hi,
        diagnostic_positions: if env_cull_export().is_some() {
            verts.iter().map(|v| v.pos).collect()
        } else {
            Vec::new()
        },
    })
}

/// One streamed terrain water chunk suballocated in `terrain_water_pool`
/// (`TerrainWaterVertex`, 28 B/vert, zero instance buffer).
pub(super) struct WaterChunk {
    pub(super) alloc: VertexSlabAlloc,
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
    pub(super) bytes: usize,
}

impl ChunkBounds for WaterChunk {
    #[inline]
    fn bounds(&self) -> (Vec3, Vec3) {
        (self.lo, self.hi)
    }
}

/// Smooth water like solid terrain, using area-weighted face normals.
/// At an open fan (a streamed chunk seam or bank), keep the field normal
/// shared with the adjacent chunk instead of using a one-sided average.
pub(super) fn water_surface_normals(m: &renge_core::terrain::MaterialMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; m.positions.len()];
    let mut balance = vec![0i64; m.positions.len()];
    for t in m.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(m.positions[i as usize]));
        let n = (b - a).cross(c - a);
        for k in 0..3 {
            let i = t[k] as usize;
            normals[i] += n;
            // Every neighbour appears once on each side of a closed fan.
            // An open fan leaves the difference between its two end IDs.
            balance[i] += i64::from(t[(k + 1) % 3]) - i64::from(t[(k + 2) % 3]);
        }
    }
    for (i, n) in normals.iter_mut().enumerate() {
        *n = if balance[i] != 0 || n.length_squared() <= 1e-12 { Vec3::from(m.normals[i]) } else { n.normalize() };
    }
    normals
}

#[test]
pub(super) fn water_normals_smooth_complete_fans_and_preserve_seam_gradients() {
    use renge_core::terrain::{MaterialMesh, WATER};
    let mut mesh = MaterialMesh {
        material: WATER,
        positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 0., -1.], [-2., 0., 0.], [0., 0., 1.]],
        normals: vec![Vec3::X.to_array(); 5],
        rand: vec![0; 5],
        indices: vec![0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 1],
    };
    assert_eq!(water_surface_normals(&mesh), [Vec3::Y, Vec3::X, Vec3::X, Vec3::X, Vec3::X]);
    mesh.indices.truncate(9);
    assert_eq!(water_surface_normals(&mesh), [Vec3::X; 5]);
}

/// Packs one terrain water chunk into compact 28-byte `TerrainWaterVertex`
/// format (`Snorm16x4` normals + per-triangle axes/rnd + corner index) and
/// suballocates it in `pool` (None: no triangles, or out of memory).
///
/// Expects `m.positions` to already have `WATER_RAY_DROP` applied (as
/// `terrain::chunk_water_mesh` produces) and writes them in world space
/// without an extra drop or whole-map normalization.
pub(super) fn water_chunk_alloc(
    pool: &mut VertexSlabPool,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    m: &renge_core::terrain::MaterialMesh,
    distant: bool,
) -> Option<WaterChunk> {
    let normals = water_surface_normals(m);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let mut verts = Vec::with_capacity(m.indices.len());
    let pack_snorm16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let dist_flag = u8::from(distant);
    // Studio projects three independent ripples per triangle. Each
    // corner stores its projection axis and its cell's detiling byte.
    // `rnd[3]` flags coarse/distant quads (up to 128x128 studs) so the vertex
    // shader disables aliased per-vertex sine-wave displacement and the
    // fragment shader uses counter-rotated dual-layer ripples instead of
    // repeating a single 20-stud normal tile coherently across huge quads.
    for t in m.indices.chunks_exact(3) {
        let ax = [t[0], t[1], t[2]].map(|i| {
            renge_core::terrain::studio_axis(normals[i as usize].to_array(), false)
        });
        let rn = [t[0], t[1], t[2]].map(|i| m.rand.get(i as usize).copied().unwrap_or(0));
        for k in 0..3 {
            let idx = t[k] as usize;
            let p = m.positions[idx];
            let n = normals[idx].normalize_or(Vec3::Y);
            lo = lo.min(Vec3::from(p));
            hi = hi.max(Vec3::from(p));
            verts.push(TerrainWaterVertex {
                pos: p,
                normal: [pack_snorm16(n.x), pack_snorm16(n.y), pack_snorm16(n.z), 0],
                axes: [ax[0], ax[1], ax[2], k as u8],
                rnd: [rn[0], rn[1], rn[2], dist_flag],
            });
        }
    }
    if verts.is_empty() {
        return None;
    }
    let bytes = std::mem::size_of_val(verts.as_slice());
    let alloc = pool.alloc(device, queue, bytemuck::cast_slice(&verts))?;
    Some(WaterChunk { alloc, lo, hi, bytes })
}

impl Renderer {
    pub fn terrain_gen(&self) -> u64 {
        self.terrain_gen
    }

    pub(super) fn terrain_water_color_refl(&self) -> [f32; 4] {
        use std::sync::atomic::Ordering::Relaxed;
        [
            f32::from_bits(self.terrain_water_color_refl[0].load(Relaxed)),
            f32::from_bits(self.terrain_water_color_refl[1].load(Relaxed)),
            f32::from_bits(self.terrain_water_color_refl[2].load(Relaxed)),
            f32::from_bits(self.terrain_water_color_refl[3].load(Relaxed)),
        ]
    }

    pub(super) fn record_terrain_dirty(&mut self, lo: Vec3, hi: Vec3) {
        if !self.terrain_dirty_all {
            if self.terrain_dirty_boxes.len() >= 1024 {
                self.terrain_dirty_all = true;
                self.terrain_dirty_boxes.clear();
            } else {
                self.terrain_dirty_boxes.push((lo, hi));
            }
        }
        if self.terrain_probe_dirty.len() >= 256 {
            self.terrain_probe_dirty.clear();
            self.terrain_probe_gen = self.terrain_probe_gen.wrapping_add(1);
        } else {
            self.terrain_probe_dirty.push((lo, hi));
        }
    }

    /// Replaces one terrain chunk's triangles (none = the chunk goes).
    pub fn set_terrain_chunk(
        &mut self,
        device: &wgpu::Device,
        key: [i32; 3],
        verts: &[renge_core::terrain::TerrainVertex],
    ) {
        let _ = self.set_terrain_chunk_counted(device, key, verts);
    }

    /// Replaces one terrain chunk's triangles and returns the uploaded GPU
    /// vertex byte size (0 when cleared, empty, or OOM-skipped).
    pub fn set_terrain_chunk_counted(
        &mut self,
        device: &wgpu::Device,
        key: [i32; 3],
        verts: &[renge_core::terrain::TerrainVertex],
    ) -> usize {
        if let Some(old) = self.terrain_chunks.remove(&key) {
            self.terrain_tris_count -= old.alloc.count_verts as usize / 3;
            self.terrain_solid_pool.free(old.alloc);
            self.record_terrain_dirty(old.lo, old.hi);
            self.terrain_gen = self.terrain_gen.wrapping_add(1);
        }
        if verts.is_empty() {
            return 0;
        }
        match terrain_chunk_alloc(&mut self.terrain_solid_pool, device, &self.pool.queue, verts) {
            Some(chunk) => {
                let bytes = chunk.alloc.count_verts as usize * std::mem::size_of::<SolidTerrainVertex>();
                self.terrain_tris_count += chunk.alloc.count_verts as usize / 3;
                self.record_terrain_dirty(chunk.lo, chunk.hi);
                self.terrain_gen = self.terrain_gen.wrapping_add(1);
                self.terrain_chunks.insert(key, chunk);
                bytes
            }
            None => 0,
        }
    }

    /// Replaces one chunk of a coarse terrain level's triangles (none = the
    /// chunk goes): distant terrain, drawn and shadowed with the solid
    /// terrain (`renge_core::terrain::LodTerrain`).
    pub fn set_terrain_lod_chunk(
        &mut self,
        device: &wgpu::Device,
        level: u8,
        key: [i32; 3],
        verts: &[renge_core::terrain::TerrainVertex],
    ) {
        if let Some(old) = self.terrain_lod_chunks.remove(&(level, key)) {
            self.terrain_solid_pool.free(old.alloc);
            self.record_terrain_dirty(old.lo, old.hi);
            self.terrain_gen = self.terrain_gen.wrapping_add(1);
        }
        if verts.is_empty() {
            return;
        }
        if let Some(chunk) = terrain_chunk_alloc(&mut self.terrain_solid_pool, device, &self.pool.queue, verts) {
            self.record_terrain_dirty(chunk.lo, chunk.hi);
            self.terrain_gen = self.terrain_gen.wrapping_add(1);
            self.terrain_lod_chunks.insert((level, key), chunk);
        }
    }

    /// Updates the uniform parameters (color, transparency, reflectance)
    /// shared by all streamed terrain water chunks without remeshing them.
    pub fn set_terrain_water_look(
        &self,
        _queue: &wgpu::Queue,
        rgb: [u8; 3],
        _transparency: f32,
        reflectance: f32,
    ) {
        use std::sync::atomic::Ordering::Relaxed;
        self.terrain_water_color_refl[0].store(crate::scene::srgb_to_linear(rgb[0]).to_bits(), Relaxed);
        self.terrain_water_color_refl[1].store(crate::scene::srgb_to_linear(rgb[1]).to_bits(), Relaxed);
        self.terrain_water_color_refl[2].store(crate::scene::srgb_to_linear(rgb[2]).to_bits(), Relaxed);
        self.terrain_water_color_refl[3].store(reflectance.max(0.0).to_bits(), Relaxed);
    }

    /// Replaces one streamed terrain water chunk's triangles (none = drop and
    /// return its slab range immediately). Returns uploaded GPU vertex bytes.
    ///
    /// Expects `mesh.positions` to already have `WATER_RAY_DROP` applied (as
    /// `terrain::chunk_water_mesh` produces) and writes them in world space
    /// without an extra drop or whole-map normalization.
    pub fn set_terrain_water_chunk(
        &mut self,
        device: &wgpu::Device,
        key: [i32; 3],
        mesh: Option<&renge_core::terrain::MaterialMesh>,
    ) -> usize {
        if let Some(old) = self.terrain_water_chunks.remove(&key) {
            self.terrain_water_tris_count -= old.alloc.count_verts as usize / 3;
            self.terrain_water_bytes_count -= old.bytes;
            self.terrain_water_pool.free(old.alloc);
        }
        match mesh.and_then(|m| water_chunk_alloc(&mut self.terrain_water_pool, device, &self.pool.queue, m, false)) {
            Some(chunk) => {
                let bytes = chunk.bytes;
                self.terrain_water_tris_count += chunk.alloc.count_verts as usize / 3;
                self.terrain_water_bytes_count += bytes;
                self.terrain_water_chunks.insert(key, chunk);
                bytes
            }
            None => 0,
        }
    }

    /// Replaces one chunk of a coarse terrain level's water (none = it
    /// goes), drawn with the streamed water (`set_terrain_lod_chunk`).
    pub fn set_terrain_lod_water_chunk(
        &mut self,
        device: &wgpu::Device,
        level: u8,
        key: [i32; 3],
        mesh: Option<&renge_core::terrain::MaterialMesh>,
    ) {
        if let Some(old) = self.terrain_lod_water.remove(&(level, key)) {
            self.terrain_water_pool.free(old.alloc);
        }
        if let Some(chunk) = mesh.and_then(|m| water_chunk_alloc(&mut self.terrain_water_pool, device, &self.pool.queue, m, true)) {
            self.terrain_lod_water.insert((level, key), chunk);
        }
    }

    /// Replaces one distant solid macro-tile's triangles and returns uploaded
    /// GPU vertex buffer bytes (0 when cleared, empty, or OOM-skipped).
    pub fn set_terrain_distant_chunk(
        &mut self,
        device: &wgpu::Device,
        tile: [i32; 3],
        verts: &[renge_core::terrain::TerrainVertex],
    ) -> usize {
        if let Some(old) = self.terrain_distant_chunks.remove(&tile) {
            self.terrain_tris_count -= old.alloc.count_verts as usize / 3;
            self.terrain_solid_pool.free(old.alloc);
            self.record_terrain_dirty(old.lo, old.hi);
            self.terrain_gen = self.terrain_gen.wrapping_add(1);
        }
        if verts.is_empty() {
            return 0;
        }
        match terrain_chunk_alloc(&mut self.terrain_solid_pool, device, &self.pool.queue, verts) {
            Some(chunk) => {
                let bytes = chunk.alloc.count_verts as usize * std::mem::size_of::<SolidTerrainVertex>();
                self.terrain_tris_count += chunk.alloc.count_verts as usize / 3;
                self.record_terrain_dirty(chunk.lo, chunk.hi);
                self.terrain_gen = self.terrain_gen.wrapping_add(1);
                self.terrain_distant_chunks.insert(tile, chunk);
                bytes
            }
            None => 0,
        }
    }

    /// Replaces one distant water macro-tile's geometry and returns uploaded
    /// GPU vertex buffer bytes (0 when cleared, empty, or OOM-skipped).
    pub fn set_terrain_distant_water_chunk(
        &mut self,
        device: &wgpu::Device,
        tile: [i32; 3],
        mesh: Option<&renge_core::terrain::MaterialMesh>,
    ) -> usize {
        if let Some(old) = self.terrain_distant_water.remove(&tile) {
            self.terrain_water_pool.free(old.alloc);
        }
        match mesh.and_then(|m| water_chunk_alloc(&mut self.terrain_water_pool, device, &self.pool.queue, m, true)) {
            Some(chunk) => {
                let bytes = chunk.bytes;
                self.terrain_distant_water.insert(tile, chunk);
                bytes
            }
            None => 0,
        }
    }

    /// Number of currently resident distant solid macro-tiles on the GPU.
    pub fn terrain_distant_chunk_count(&self) -> usize {
        self.terrain_distant_chunks.len()
    }

    /// Number of currently resident distant water macro-tiles on the GPU.
    pub fn terrain_distant_water_chunk_count(&self) -> usize {
        self.terrain_distant_water.len()
    }

    /// Number of currently resident solid terrain chunks on the GPU.
    pub fn terrain_chunk_count(&self) -> usize {
        self.terrain_chunks.len()
    }

    /// Number of currently resident terrain water chunks on the GPU.
    pub fn terrain_water_chunk_count(&self) -> usize {
        self.terrain_water_chunks.len()
    }

    /// Triangles in the currently resident streamed terrain water chunks (O(1)).
    pub fn terrain_water_triangles(&self) -> usize {
        self.terrain_water_tris_count
    }

    /// Total GPU vertex bytes held by resident streamed terrain water chunks (O(1)).
    pub fn terrain_water_bytes(&self) -> usize {
        self.terrain_water_bytes_count
    }

    /// World-space bounding box of all currently resident streamed water chunks.
    pub fn terrain_water_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut iter = self.terrain_water_chunks.values();
        let first = iter.next()?;
        let (mut lo, mut hi) = (first.lo, first.hi);
        for c in iter {
            lo = lo.min(c.lo);
            hi = hi.max(c.hi);
        }
        Some((lo, hi))
    }

    /// Drops every terrain chunk (another place, or no terrain).
    pub fn clear_terrain(&mut self) {
        self.terrain_chunks.clear();
        self.terrain_lod_chunks.clear();
        self.terrain_distant_chunks.clear();
        self.terrain_grass.clear();
        self.terrain_water_chunks.clear();
        self.terrain_lod_water.clear();
        self.terrain_distant_water.clear();
        self.terrain_solid_pool.clear();
        self.terrain_grass_pool.clear();
        self.terrain_water_pool.clear();
        self.terrain_stream.clear();
        self.terrain_tris_count = 0;
        self.terrain_water_tris_count = 0;
        self.terrain_water_bytes_count = 0;
        self.terrain_gen = self.terrain_gen.wrapping_add(1);
        self.grass_shadow_gen = self.grass_shadow_gen.wrapping_add(1);
        self.terrain_dirty_all = true;
        self.terrain_dirty_boxes.clear();
        self.terrain_probe_dirty.clear();
        self.terrain_probe_gen = self.terrain_probe_gen.wrapping_add(1);
    }

    /// Replaces one chunk's decoration grass (none = drop it).
    /// Does not bump `static_gen` or `caster_gen`, so streaming grass chunks
    /// during camera zoom/pan never invalidates SunCache (except cascade 1),
    /// local-light shadow atlases, or EnvProbe.
    pub fn set_terrain_grass(
        &mut self,
        device: &wgpu::Device,
        key: [i32; 3],
        verts: &[renge_core::terrain::TerrainVertex],
    ) {
        self.grass_shadow_gen = self.grass_shadow_gen.wrapping_add(1);
        if let Some(old) = self.terrain_grass.remove(&key) {
            self.terrain_grass_pool.free(old.alloc);
        }
        if verts.is_empty() {
            return;
        }
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut wind = 0.0_f32;
        let mut packed = Vec::with_capacity(verts.len());
        for v in verts {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
            wind = wind.max(0.2 * v.wind_local[2]);
            packed.push(GrassVertex {
                pos: v.pos,
                normal: v.normal,
                pal_flags: [v.palette[0], v.palette[3], v.axis[3], 0],
                wind_local: v.wind_local,
            });
        }
        // |noise| <= 1; native default direction=.5, amplitude=1.0275.
        let pad = Vec3::new(wind, 0.0, wind);
        lo -= pad;
        hi += pad;
        let Some(alloc) = self.terrain_grass_pool.alloc(device, &self.pool.queue, bytemuck::cast_slice(&packed)) else {
            return;
        };
        self.terrain_grass.insert(
            key,
            GrassChunk {
                alloc,
                grass_ranges: Vec::new(),
                lo,
                hi,
            },
        );
    }

    pub fn set_terrain_grass_geometry(
        &mut self,
        device: &wgpu::Device,
        key: [i32; 3],
        geometry: renge_core::terrain::GrassGeometry,
    ) {
        self.grass_shadow_gen = self.grass_shadow_gen.wrapping_add(1);
        if let Some(old) = self.terrain_grass.remove(&key) {
            self.terrain_grass_pool.free(old.alloc);
        }
        let mut packed = Vec::with_capacity(geometry.vertices.len());
        let mut ranges = Vec::with_capacity(geometry.cells.len());
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut wind = 0.0_f32;
        let mut push_vert = |packed: &mut Vec<GrassVertex>, v: &renge_core::terrain::TerrainVertex| {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
            wind = wind.max(0.2 * v.wind_local[2]);
            packed.push(GrassVertex {
                pos: v.pos,
                normal: v.normal,
                pal_flags: [v.palette[0], v.palette[3], v.axis[3], 0],
                wind_local: v.wind_local,
            });
        };
        for cell in geometry.cells {
            let start = packed.len() as u32;
            let mut ordinals = Vec::with_capacity(cell.batch.blades.len());
            for (ordinal, first) in cell.batch.blades {
                ordinals.push(ordinal as u32);
                for v in &geometry.vertices[first..first + 3] {
                    push_vert(&mut packed, v);
                }
            }
            ranges.push(GrassRange {
                start,
                ordinals,
                allocated: cell.batch.allocated,
                near: cell.near,
                lo: cell.lo,
                hi: cell.hi,
            });
        }
        if ranges.is_empty() {
            for v in &geometry.vertices {
                push_vert(&mut packed, v);
            }
        }
        if packed.is_empty() {
            return;
        }
        let pad = Vec3::new(wind, 0.0, wind);
        lo -= pad;
        hi += pad;
        let Some(alloc) = self.terrain_grass_pool.alloc(device, &self.pool.queue, bytemuck::cast_slice(&packed)) else {
            return;
        };
        self.terrain_grass.insert(
            key,
            GrassChunk {
                alloc,
                grass_ranges: ranges,
                lo,
                hi,
            },
        );
    }

    /// Triangles in the drawn terrain chunks (O(1)).
    pub fn terrain_triangles(&self) -> usize {
        self.terrain_tris_count
    }

    /// The terrain shader's per-palette parameters (4 vec4s per entry, see
    /// shaders/scene TerrainParams).
    pub fn set_terrain_params(&self, queue: &wgpu::Queue, params: &[[f32; 4]]) {
        let n = params.len().min(TERRAIN_PALETTE * 4);
        queue.write_buffer(&self.terrain_params_buf, 0, bytemuck::cast_slice(&params[..n]));
    }
}
