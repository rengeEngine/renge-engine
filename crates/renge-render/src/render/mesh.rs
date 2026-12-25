//! Meshes on the graphics chip: the slabs they share, simpler versions for far away, and skinned ones.

use super::*;

/// Box-projected UVs for built-in shapes. Each face is seen from outside
/// with its image upright: the front face (−Z) has image-left at +X (the
/// part's right), matching the classic clothing-template layout.
pub(super) fn box_uv(p: Vec3, n: Vec3) -> [f32; 2] {
    let a = n.abs();
    if a.x >= a.y && a.x >= a.z {
        if n.x > 0.0 {
            [0.5 - p.z, 0.5 - p.y]
        } else {
            [p.z + 0.5, 0.5 - p.y]
        }
    } else if a.y >= a.z {
        if n.y > 0.0 {
            [0.5 - p.x, 0.5 - p.z]
        } else {
            [0.5 - p.x, p.z + 0.5]
        }
    } else if n.z < 0.0 {
        [0.5 - p.x, 0.5 - p.y]
    } else {
        [p.x + 0.5, 0.5 - p.y]
    }
}

/// Big shared vertex and index buffers that loaded meshes are placed in
/// (`MeshPool`): one buffer pair for thousands of meshes, so draws of
/// different meshes keep the same bindings and the GPU tracks a few
/// buffers instead of one or two per mesh. Same vertices and indices: a
/// mesh draws with its first index and base vertex.
pub(crate) struct Slab {
    pub(super) vbuf: wgpu::Buffer,
    pub(super) ibuf: wgpu::Buffer,
    pub(super) id: u64,
    /// Free byte ranges (start, length) of the vertex and index buffers.
    pub(super) free: std::sync::Mutex<[Vec<(u64, u64)>; 2]>,
}

pub(super) const SLAB_VERTEX_BYTES: u64 = 32 << 20;
pub(super) const SLAB_INDEX_BYTES: u64 = 16 << 20;

impl Slab {
    pub(super) fn take(&self, which: usize, len: u64) -> Option<u64> {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        let list = &mut free[which];
        let i = list.iter().position(|r| r.1 >= len)?;
        let (start, have) = list[i];
        if have == len {
            list.remove(i);
        } else {
            list[i] = (start + len, have - len);
        }
        Some(start)
    }
    pub(super) fn give(&self, which: usize, start: u64, len: u64) {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        let list = &mut free[which];
        let at = list.partition_point(|r| r.0 < start);
        list.insert(at, (start, len));
        // (join neighbours)
        if at + 1 < list.len() && list[at].0 + list[at].1 == list[at + 1].0 {
            list[at].1 += list[at + 1].1;
            list.remove(at + 1);
        }
        if at > 0 && list[at - 1].0 + list[at - 1].1 == list[at].0 {
            list[at - 1].1 += list[at].1;
            list.remove(at);
        }
    }
}

/// A mesh's place in a slab, given back when the last copy of the mesh
/// (a culling alias shares it) goes.
pub(crate) struct SlabRange {
    pub(super) slab: std::sync::Arc<Slab>,
    pub(super) v: (u64, u64),
    pub(super) i: Option<(u64, u64)>,
}

impl Drop for SlabRange {
    fn drop(&mut self) {
        self.slab.give(0, self.v.0, self.v.1);
        if let Some((s, l)) = self.i {
            self.slab.give(1, s, l);
        }
    }
}

pub(crate) struct MeshPool {
    pub(super) queue: wgpu::Queue,
    pub(super) slabs: Vec<std::sync::Arc<Slab>>,
    /// Uploads not yet written: (slab, 0 vertices / 1 indices, offset,
    /// bytes). Each queue write takes its own staging buffer (one buffer
    /// object each on ANV: thousands of meshes took seconds on the first
    /// frame), so `flush` writes adjacent ones as one.
    pub(super) pending: Vec<(std::sync::Arc<Slab>, u8, u64, Vec<u8>)>,
}

impl MeshPool {
    pub(super) fn new(queue: &wgpu::Queue) -> Self {
        MeshPool { queue: queue.clone(), slabs: Vec::new(), pending: Vec::new() }
    }

    /// Writes the pending uploads, adjacent ones merged into one write.
    /// Before anything draws or writes pooled meshes.
    pub(crate) fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending);
        pending.sort_by_key(|p| (p.0.id, p.1, p.2));
        let mut i = 0;
        while i < pending.len() {
            let (slab, which, start) = (pending[i].0.clone(), pending[i].1, pending[i].2);
            let mut bytes = std::mem::take(&mut pending[i].3);
            let mut end = start + bytes.len() as u64;
            i += 1;
            while i < pending.len() && pending[i].0.id == slab.id && pending[i].1 == which && pending[i].2 == end {
                end += pending[i].3.len() as u64;
                bytes.extend_from_slice(&pending[i].3);
                i += 1;
            }
            let buf = if which == 0 { &slab.vbuf } else { &slab.ibuf };
            self.queue.write_buffer(buf, start, &bytes);
        }
    }

    /// Room for `vlen` vertex bytes and `ilen` index bytes in one slab (a
    /// new slab when none has it); None when they exceed a slab.
    pub(super) fn place(&mut self, device: &wgpu::Device, vlen: u64, ilen: u64) -> Option<SlabRange> {
        if vlen == 0 || vlen > SLAB_VERTEX_BYTES || ilen > SLAB_INDEX_BYTES {
            return None;
        }
        for slab in &self.slabs {
            if let Some(v) = slab.take(0, vlen) {
                if ilen == 0 {
                    return Some(SlabRange { slab: slab.clone(), v: (v, vlen), i: None });
                }
                if let Some(i) = slab.take(1, ilen) {
                    return Some(SlabRange { slab: slab.clone(), v: (v, vlen), i: Some((i, ilen)) });
                }
                slab.give(0, v, vlen);
            }
        }
        let id = self.slabs.len() as u64 + 1;
        // Guard slab creation so an OutOfMemory failure never calls unmap() on
        // invalid buffers or pushes a poisoned slab into `self.slabs`.
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh slab vertices"),
            size: SLAB_VERTEX_BYTES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh slab indices"),
            size: SLAB_INDEX_BYTES,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            egui_wgpu::prewarm::disable_after_oom();
            crate::gpu_health::mark_oom("mesh slab", &err.to_string());
            return None;
        }
        if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "mesh slab allocation failed: {err}");
            return None;
        }
        vbuf.unmap();
        ibuf.unmap();
        let slab = std::sync::Arc::new(Slab {
            vbuf,
            ibuf,
            id,
            free: std::sync::Mutex::new([vec![(0, SLAB_VERTEX_BYTES)], vec![(0, SLAB_INDEX_BYTES)]]),
        });
        self.slabs.push(slab.clone());
        let v = slab.take(0, vlen)?;
        let i = if ilen > 0 { Some((slab.take(1, ilen)?, ilen)) } else { None };
        Some(SlabRange { slab, v: (v, vlen), i })
    }
}

/// A binding key for a mesh with its own buffers (pooled meshes use their
/// slab's id): what `draw_bound` compares to skip re-binding.
pub(super) fn fresh_bind_key() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 40);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// What a pass has bound in vertex slot 0 and the index buffer
/// (`Mesh::draw_bound`); `UNBOUND` after anything else binds them.
pub(crate) type Bound = std::cell::Cell<[u64; 2]>;

pub(crate) const UNBOUND: [u64; 2] = [u64::MAX; 2];

#[derive(Clone)]
pub(crate) struct Mesh {
    pub(super) vbuf: wgpu::Buffer,
    /// The first vertex (pooled: its place in the slab) and first index.
    pub(super) base_vertex: u32,
    pub(super) first_index: u32,
    /// Binding identity of (vbuf, ibuf): the slab's id when pooled.
    pub(super) bind_key: u64,
    /// The slab range, kept while any copy of the mesh lives.
    pub(super) _pool_range: Option<std::sync::Arc<SlabRange>>,
    /// Corners drawn: the index count when indexed, else the vertex count.
    pub(super) count: u32,
    /// Relative corner offsets for the asset's resident LOD ranges.
    pub(super) lod_offsets: Option<std::sync::Arc<[u32]>>,
    /// The resident prefix available to Automatic, from the mesh header.
    pub(super) high_quality_lods: u8,
    pub(super) fidelity: MeshFidelity,
    /// Indexed meshes (`indexed`): identical corners share one vertex, so
    /// the vertex shader runs once per distinct corner instead of three
    /// times a triangle. Same triangles, same vertex values.
    pub(super) ibuf: Option<wgpu::Buffer>,
    /// Corner -> vertex, for in-place rewrites of an indexed mesh.
    pub(super) remap: Option<std::sync::Arc<[u32]>>,
    /// The vertices' box in the unit box (loaded meshes): terrain water is
    /// split into pieces sharing one box, each culled by its own.
    pub(super) bounds: Option<(Vec3, Vec3)>,
    /// Back faces culled (Some(true)), as Studio draws a MeshPart with
    /// DoubleSided off (an inverted-hull outline shell then shows only as its
    /// rim); Some(false) two-sided by choice (DoubleSided); None two-sided
    /// because the winding isn't known (CSG).
    pub(super) cull: Option<bool>,
    /// Made for the skinning pass (STORAGE usage).
    pub(super) storage: bool,
    /// Conservative local-space inscribed solid box for software occlusion culling.
    pub(super) occluder: Option<(Vec3, Vec3)>,
}

// Studio 0.748 loads this distance table from the served
// settings and compares it with the squared distance to the box.
// The versioned render pipeline has a separate rollout gate.
pub(super) const MESH_LOD_DISTANCES: [f32; 4] = [250.0, 500.0, 2000.0, 3000.0];

#[derive(Clone, Copy)]
pub(super) struct MeshLodView {
    pub(super) camera: Vec3,
    pub(super) thresholds: [f32; 4],
}

impl MeshLodView {
    pub(super) fn new(camera: Vec3, tan_half_fov: f32) -> Self {
        let scale = 35.0_f32.to_radians().tan() / tan_half_fov;
        Self {
            camera,
            thresholds: MESH_LOD_DISTANCES.map(|distance| (distance * scale).powi(2)),
        }
    }

    pub(super) fn distance_squared(self, raw: &InstanceRaw) -> f32 {
        let centre = Vec3::new(raw.r0[3], raw.r1[3], raw.r2[3]);
        let half = Vec3::from_slice(&raw.size) * 0.5;
        let extent = Vec3::from_slice(&raw.r0).abs() * half.x
            + Vec3::from_slice(&raw.r1).abs() * half.y
            + Vec3::from_slice(&raw.r2).abs() * half.z;
        ((self.camera - centre).abs() - extent).max(Vec3::ZERO).length_squared()
    }

    pub(super) fn level(self, distance_squared: f32, coarsest: usize) -> usize {
        self.thresholds[..coarsest].partition_point(|&threshold| threshold <= distance_squared)
    }
}

#[cfg(test)]
mod mesh_lod_tests {
    use super::*;

    #[test]
    fn legacy_boundaries() {
        let view = MeshLodView::new(Vec3::ZERO, 35.0_f32.to_radians().tan());
        for (level, threshold) in MESH_LOD_DISTANCES.into_iter().enumerate() {
            assert_eq!(view.level((threshold - 0.01).powi(2), 4), level);
            assert_eq!(view.level(threshold.powi(2), 4), level + 1);
        }
        assert_eq!(view.level(750.0_f32.powi(2), 1), 1);
        let narrow = MeshLodView::new(Vec3::ZERO, 17.5_f32.to_radians().tan());
        assert_eq!(narrow.level(500.0_f32.powi(2), 4), 0);
        assert_eq!(narrow.level(560.0_f32.powi(2), 4), 1);
    }

    #[test]
    fn distance_uses_world_aabb_of_rotated_part() {
        let view = MeshLodView::new(Vec3::new(11.0, 7.0, 0.0), 35.0_f32.to_radians().tan());
        let raw = InstanceRaw {
            size: [2.0, 8.0, 4.0, 0.0],
            r0: [0.0, 1.0, 0.0, 2.0],
            r1: [-1.0, 0.0, 0.0, 3.0],
            r2: [0.0, 0.0, 1.0, 0.0],
            ..HIDDEN
        };
        // Half extents in world space: (4, 1, 2).
        assert_eq!(view.distance_squared(&raw), 34.0);
    }
}

impl Mesh {
    pub(super) fn scene_lod(&self, view: MeshLodView, instances: &[InstanceRaw]) -> usize {
        let Some(offsets) = &self.lod_offsets else { return 0 };
        let limit = match self.fidelity {
            MeshFidelity::Precise => return 0,
            MeshFidelity::Automatic => usize::from(self.high_quality_lods),
            MeshFidelity::Performance => offsets.len() - 1,
        };
        let mut coarsest = (limit - 1).min(offsets.len() - 2).min(MESH_LOD_DISTANCES.len());
        for instance in instances {
            if coarsest == 0 {
                break;
            }
            if instance.color[3] > 0.0 {
                coarsest = view.level(view.distance_squared(instance), coarsest);
            }
        }
        coarsest
    }

    /// O(1) fast path for `scene_lod` when the enclosing batch AABB `[lo, hi]`
    /// lies completely within a single LOD distance band; falls back to the
    /// exact per-instance scan only when the batch straddles an LOD threshold.
    pub(super) fn scene_lod_box(&self, view: MeshLodView, lo: Vec3, hi: Vec3, instances: &[InstanceRaw]) -> usize {
        let Some(offsets) = &self.lod_offsets else { return 0 };
        let limit = match self.fidelity {
            MeshFidelity::Precise => return 0,
            MeshFidelity::Automatic => usize::from(self.high_quality_lods),
            MeshFidelity::Performance => offsets.len() - 1,
        };
        let max_level = (limit - 1).min(offsets.len() - 2).min(MESH_LOD_DISTANCES.len());
        if max_level == 0 {
            return 0;
        }
        let near_sq = (view.camera.clamp(lo, hi) - view.camera).length_squared();
        let near_lod = view.level(near_sq, max_level);
        let far = (view.camera - lo).abs().max((view.camera - hi).abs());
        let far_lod = view.level(far.length_squared(), max_level);
        if near_lod == far_lod {
            return near_lod;
        }
        let mut coarsest = max_level;
        for instance in instances {
            if coarsest == 0 {
                break;
            }
            if instance.color[3] > 0.0 {
                coarsest = view.level(view.distance_squared(instance), coarsest);
            }
        }
        coarsest
    }

    pub(super) fn lod_corners(&self, lod: usize) -> std::ops::Range<u32> {
        if lod == 0 {
            return 0..self.count;
        }
        let offsets = self.lod_offsets.as_ref().expect("selected LOD has offsets");
        offsets[lod]..offsets[lod + 1]
    }

    /// Binds the mesh (slot 0, and its indices) and draws `instances`.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass, instances: std::ops::Range<u32>) {
        // (an empty mesh draws nothing; wgpu refuses a slice of its empty
        // buffer)
        if self.count == 0 || self.vbuf.size() == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vbuf.slice(..));
        match &self.ibuf {
            Some(ib) => {
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(self.first_index..self.first_index + self.count, self.base_vertex as i32, instances);
            }
            None => pass.draw(self.base_vertex..self.base_vertex + self.count, instances),
        }
    }

    /// [`Mesh::draw`], skipping the vertex and index buffer binds when the
    /// pass already has this mesh (`slot`) bound: `bound` holds the slot last
    /// bound in the pass (usize::MAX = unknown; reset it after binding any
    /// other vertex buffer 0 or index buffer). The draws are the same.
    pub(crate) fn draw_bound(&self, pass: &mut wgpu::RenderPass, instances: std::ops::Range<u32>, bound: &Bound) {
        self.draw_bound_range(pass, instances, 0..self.count, bound);
    }

    pub(super) fn draw_bound_range(
        &self,
        pass: &mut wgpu::RenderPass,
        instances: std::ops::Range<u32>,
        corners: std::ops::Range<u32>,
        bound: &Bound,
    ) {
        if corners.is_empty() || self.vbuf.size() == 0 {
            return;
        }
        let mut b = bound.get();
        if b[0] != self.bind_key {
            pass.set_vertex_buffer(0, self.vbuf.slice(..));
            b[0] = self.bind_key;
        }
        match &self.ibuf {
            Some(ib) => {
                if b[1] != self.bind_key {
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    b[1] = self.bind_key;
                }
                bound.set(b);
                let base_vertex = { self.base_vertex as i32 };
                pass.draw_indexed(self.first_index + corners.start..self.first_index + corners.end, base_vertex, instances);
            }
            None => {
                bound.set(b);
                pass.draw(self.base_vertex + corners.start..self.base_vertex + corners.end, instances);
            }
        }
    }

    /// The box (unit space) its vertices stay inside, for screen bounds:
    /// None when it isn't known to hold them (skinned meshes move theirs).
    pub(crate) fn screen_bounds(&self) -> Option<(Vec3, Vec3)> {
        if self.storage {
            return None;
        }
        self.bounds
    }

    /// Uploads a triangle list, using indices when they save work or make
    /// the mesh fit. A mesh that exceeds the device limit draws nothing.
    pub(super) fn upload(device: &wgpu::Device, label: &str, verts: &[Vertex], usage: wgpu::BufferUsages, cull: Option<bool>) -> Mesh {
        Self::try_upload(device, label, verts, usage, cull).unwrap_or_else(|| {
            let max = device.limits().max_buffer_size;
            log::warn!(target: "renge::gpu", "{label}: {} corners cannot fit in the GPU's {max}-byte buffer limit; not drawn", verts.len());
            Self::upload(device, label, &[], usage, cull)
        })
    }

    pub(super) fn try_upload(device: &wgpu::Device, label: &str, verts: &[Vertex], usage: wgpu::BufferUsages, cull: Option<bool>) -> Option<Mesh> {
        Self::try_upload_in(None, device, label, verts, usage, cull)
    }

    /// `upload` into the pool's slabs (own buffers when it doesn't fit one);
    /// returns `None` on GPU OOM so callers can fall back to the built-in unit mesh.
    pub(super) fn try_upload_pooled(pool: &mut MeshPool, device: &wgpu::Device, label: &str, verts: &[Vertex], usage: wgpu::BufferUsages, cull: Option<bool>) -> Option<Mesh> {
        Self::try_upload_in(Some(pool), device, label, verts, usage, cull)
    }

    pub(super) fn try_upload_in(pool: Option<&mut MeshPool>, device: &wgpu::Device, label: &str, verts: &[Vertex], usage: wgpu::BufferUsages, cull: Option<bool>) -> Option<Mesh> {
        use renge_core::vertex::indexed;
        let max = device.limits().max_buffer_size;
        let shared = if std::mem::size_of_val(verts) as u64 > max {
            let index_bytes = verts.len() as u64 * std::mem::size_of::<u32>() as u64;
            if index_bytes > max {
                return None;
            }
            Some(indexed(verts, (max / std::mem::size_of::<Vertex>() as u64) as usize)?)
        } else if verts.len() >= 48 {
            // Use indices for a mesh that already fits when they save at least 25% of its vertices.
            indexed(verts, verts.len() - verts.len().div_ceil(4))
        } else {
            None
        };
        let bounds = renge_core::vertex::bounds_of(verts.iter().map(|v| v.pos));
        match shared {
            Some((unique, index)) => Self::place(pool, device, label, &unique, Some(index), bounds, usage, cull),
            None => Self::place(pool, device, label, verts, None, bounds, usage, cull),
        }
    }

    /// A mesh laid out on the asset workers (`vertex::Prepared`) into the
    /// pool: only copies here. None when it doesn't fit a buffer as laid out
    /// or when GPU allocation hits OutOfMemory.
    pub(super) fn upload_prepared(pool: &mut MeshPool, device: &wgpu::Device, label: &str, p: &renge_core::vertex::Prepared, usage: wgpu::BufferUsages) -> Option<Mesh> {
        let max = device.limits().max_buffer_size;
        match &p.indexed {
            Some((unique, index)) => {
                if std::mem::size_of_val(unique.as_slice()) as u64 > max || index.len() as u64 * 4 > max {
                    return None;
                }
                Self::place(Some(pool), device, label, unique, Some(index.clone()), p.bounds, usage, None)
            }
            None if std::mem::size_of_val(p.corners.as_slice()) as u64 > max => None,
            None => Self::place(Some(pool), device, label, &p.corners, None, p.bounds, usage, None),
        }
    }

    /// Puts vertices (shared through `index`, or a corner list) into the
    /// pool's slabs, or buffers of their own when they don't fit one.
    /// Returns `None` if standalone buffer allocation fails under GPU OOM.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place(pool: Option<&mut MeshPool>, device: &wgpu::Device, label: &str, vdata: &[Vertex], index: Option<Vec<u32>>, bounds: Option<(Vec3, Vec3)>, usage: wgpu::BufferUsages, cull: Option<bool>) -> Option<Mesh> {
        let vsize = std::mem::size_of::<Vertex>() as u64;
        let queue_for_fallback = pool.as_ref().map(|p| p.queue.clone());
        // (into a slab: storage meshes, the skinning pass's, keep their own)
        if let Some(pool) = pool.filter(|_| !usage.contains(wgpu::BufferUsages::STORAGE)) {
            let vlen = vdata.len() as u64 * vsize;
            let ilen = index.as_ref().map_or(0, |i| i.len() as u64 * 4);
            if let Some(range) = pool.place(device, vlen, ilen) {
                let slab = range.slab.clone();
                let base_vertex = (range.v.0 / vsize) as u32;
                pool.pending.push((slab.clone(), 0, range.v.0, bytemuck::cast_slice(vdata).to_vec()));
                if let (Some(i), Some((at, _))) = (&index, range.i) {
                    {
                        pool.pending.push((slab.clone(), 1, at, bytemuck::cast_slice(i).to_vec()));
                    }
                }
                let count = index.as_ref().map_or(vdata.len(), |i| i.len()) as u32;
                return Some(Mesh {
                    vbuf: slab.vbuf.clone(),
                    base_vertex,
                    first_index: range.i.map_or(0, |i| (i.0 / 4) as u32),
                    bind_key: slab.id,
                    count,
                    lod_offsets: None,
                    high_quality_lods: 1,
                    fidelity: MeshFidelity::Precise,
                    ibuf: index.as_ref().map(|_| slab.ibuf.clone()),
                    remap: index.map(std::sync::Arc::from),
                    bounds,
                    cull,
                    storage: false,
                    occluder: None,
                    _pool_range: Some(std::sync::Arc::new(range)),
                });
            }
        }
        if let Some(queue) = queue_for_fallback {
            let (ibuf, remap, count) = match index {
                Some(index) => {
                    let ibuf = match try_create_buffer_with_data(
                        device,
                        &queue,
                        label,
                        bytemuck::cast_slice(&index),
                        wgpu::BufferUsages::INDEX,
                    ) {
                        Ok(b) => b,
                        Err(err) => {
                            egui_wgpu::prewarm::disable_after_oom();
                            crate::gpu_health::mark_oom(label, &err);
                            return None;
                        }
                    };
                    let count = index.len() as u32;
                    (Some(ibuf), Some(std::sync::Arc::from(index)), count)
                }
                None => (None, None, vdata.len() as u32),
            };
            let vbuf = match try_create_buffer_with_data(
                device,
                &queue,
                label,
                bytemuck::cast_slice(vdata),
                usage,
            ) {
                Ok(b) => b,
                Err(err) => {
                    egui_wgpu::prewarm::disable_after_oom();
                    crate::gpu_health::mark_oom(label, &err);
                    return None;
                }
            };
            return Some(Mesh { vbuf, base_vertex: 0, first_index: 0, bind_key: fresh_bind_key(), _pool_range: None, count, lod_offsets: None, high_quality_lods: 1, fidelity: MeshFidelity::Precise, ibuf, remap, bounds, cull, storage: false, occluder: None });
        }
        let (ibuf, remap, count) = match index {
            Some(index) => {
                let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(&index),
                    usage: wgpu::BufferUsages::INDEX,
                });
                let count = index.len() as u32;
                (Some(ibuf), Some(std::sync::Arc::from(index)), count)
            }
            None => (None, None, vdata.len() as u32),
        };
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(vdata),
            usage,
        });
        Some(Mesh { vbuf, base_vertex: 0, first_index: 0, bind_key: fresh_bind_key(), _pool_range: None, count, lod_offsets: None, high_quality_lods: 1, fidelity: MeshFidelity::Precise, ibuf, remap, bounds, cull, storage: false, occluder: None })
    }

    /// `corners` (one vertex per corner, as uploaded) as this mesh's
    /// vertex buffer contents: as is for a list, through the corner map
    /// when indexed. None when corners that share a vertex now differ.
    pub(super) fn contents<'a>(&self, corners: &'a [Vertex]) -> Option<std::borrow::Cow<'a, [Vertex]>> {
        let Some(remap) = &self.remap else {
            return Some(std::borrow::Cow::Borrowed(corners));
        };
        if remap.len() != corners.len() {
            return None;
        }
        let n = remap.iter().copied().max().map_or(0, |m| m as usize + 1);
        let mut out: Vec<Option<Vertex>> = vec![None; n];
        for (c, &at) in corners.iter().zip(remap.iter()) {
            match &out[at as usize] {
                Some(v) if bytemuck::bytes_of(v) != bytemuck::bytes_of(c) => return None,
                Some(_) => {}
                None => out[at as usize] = Some(*c),
            }
        }
        Some(std::borrow::Cow::Owned(out.into_iter().map(|v| v.unwrap_or_else(|| corners[0])).collect()))
    }

    /// Corners the mesh was built from (its triangle list length).
    pub(super) fn corners(&self) -> u32 {
        self.remap.as_ref().map_or(self.count, |r| r.len() as u32)
    }
}

/// Builds a deduplicated `LineList` index buffer from a `TriangleList` index
/// slice for cross-platform wireframe rendering on every graphics API.
pub(super) fn build_wire_indices(tri_indices: &[u32], base_shift: u32) -> Vec<u32> {
    let tri_count = tri_indices.len() / 3;
    let mut seen: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::with_capacity(tri_count * 2);
    let mut out = Vec::with_capacity(tri_count * 4);
    for tri in tri_indices.chunks_exact(3) {
        let a = tri[0].wrapping_add(base_shift);
        let b = tri[1].wrapping_add(base_shift);
        let c = tri[2].wrapping_add(base_shift);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u == v {
                continue;
            }
            let key = if u < v { (u, v) } else { (v, u) };
            if seen.insert(key) {
                out.push(u);
                out.push(v);
            }
        }
    }
    out
}

/// Builds a sequential `LineList` index buffer (`0,1, 1,2, 2,0, ...`) for
/// non-indexed `TriangleList` vertex buffers (unindexed meshes and terrain).
pub(super) fn build_seq_wire_indices(corners: u32, base_shift: u32) -> Vec<u32> {
    let tri_count = (corners / 3) as usize;
    let mut out = Vec::with_capacity(tri_count * 6);
    for t in 0..tri_count {
        let i = base_shift.wrapping_add((t as u32) * 3);
        out.extend_from_slice(&[i, i + 1, i + 1, i + 2, i + 2, i]);
    }
    out
}

#[cfg(test)]
mod wireframe_index_tests {
    use super::*;

    #[test]
    fn wire_indices_deduplicate_shared_edges_and_apply_base_shift() {
        // Two triangles forming a quad sharing diagonal (0, 2).
        let quad = [0u32, 1, 2, 2, 3, 0];
        let edges = build_wire_indices(&quad, 10);
        // 5 unique edges = 10 indices, all shifted by +10.
        assert_eq!(edges.len(), 10);
        assert!(edges.iter().all(|&i| (10..=13).contains(&i)));
        let seq = build_seq_wire_indices(6, 4);
        assert_eq!(seq, vec![4, 5, 5, 6, 6, 4, 7, 8, 8, 9, 9, 7]);
    }
}

pub(super) const BUILTIN_MESHES: usize = 5;

/// Maps `RenderSettings.MeshPartDetailLevel` (`0 = DistanceBased`,
/// `1..=10 = Level00..=Level09`) to the minimum projected pixel radius for
/// mesh LOD culling.
pub(super) fn mesh_part_detail_lod_px(level: u32, base_lod_px: f32) -> f32 {
    match level {
        1 => 0.0,
        2 => base_lod_px * 0.5,
        3 => base_lod_px.max(1.5),
        4 => base_lod_px.max(3.5),
        5 => base_lod_px.max(6.0),
        6 => base_lod_px.max(9.0),
        7 => base_lod_px.max(12.0),
        8 => base_lod_px.max(16.0),
        9 => base_lod_px.max(22.0),
        10 => base_lod_px.max(30.0),
        _ => base_lod_px,
    }
}

/// The mesh of a run: a built-in shape whose points a shader moves is cut finer.
pub(super) fn mesh_of<'a>(meshes: &'a [Mesh], fine: &'a [Mesh], shaders: &custom::CustomShaders, key: (usize, usize)) -> Option<&'a Mesh> {
    if key.0 < fine.len() && shaders.moves(key_shader(key.1)) {
        return fine.get(key.0);
    }
    meshes.get(key.0)
}

pub(super) fn mesh_slot(p: &PartDraw) -> usize {
    match p.custom_mesh {
        Some(i) => BUILTIN_MESHES + i as usize,
        None => p.mesh as usize,
    }
}

impl Renderer {
    /// Triangles of each level of detail mesh `index` holds, finest first.
    pub fn mesh_lod_triangles(&self, index: u32) -> Vec<u32> {
        let Some(mesh) = self.meshes.get(index as usize + BUILTIN_MESHES) else {
            return Vec::new();
        };
        match &mesh.lod_offsets {
            Some(offsets) if offsets.len() > 1 => offsets.windows(2).map(|w| (w[1] - w[0]) / 3).collect(),
            _ => vec![mesh.count / 3],
        }
    }

    /// Get a mesh slot for this combination of culling and fidelity.
    /// Aliases share the original GPU allocation. Skinned slots belong to
    /// one part and can change culling in place.
    pub fn mesh_cull_slot(&mut self, index: u32, cull_back: bool, fidelity: MeshFidelity) -> u32 {
        let Some(m) = self.meshes.get_mut(index as usize + BUILTIN_MESHES) else { return index };
        let fidelity = if m.lod_offsets.is_none()
            || (fidelity == MeshFidelity::Automatic && m.high_quality_lods <= 1)
        {
            MeshFidelity::Precise
        } else {
            fidelity
        };
        if m.storage || (fidelity == m.fidelity && m.cull.is_none_or(|c| c == cull_back)) {
            m.cull = Some(cull_back);
            return index;
        }
        let key = (index, cull_back, fidelity);
        if let Some(&a) = self.cull_alias.get(&key) {
            return a;
        }
        let alias = Mesh { cull: Some(cull_back), fidelity, ..m.clone() };
        self.meshes.push(alias);
        let a = (self.meshes.len() - 1 - BUILTIN_MESHES) as u32;
        self.cull_alias.insert(key, a);
        a
    }

    /// Whether the mesh at this slot is drawn with back faces culled:
    /// built-in shapes always, loaded meshes when mesh_cull_slot says so.
    pub(super) fn culls_back(&self, slot: usize) -> bool {
        slot < BUILTIN_MESHES || self.meshes.get(slot).is_some_and(|m| m.cull == Some(true))
    }

    /// Whether the slot's sides are known (built-in shapes, file meshes)
    /// rather than drawn two-sided for an unknown winding (CSG).
    pub(super) fn culling_known(&self, slot: usize) -> bool {
        slot < BUILTIN_MESHES || self.meshes.get(slot).is_some_and(|m| m.cull.is_some())
    }

    /// Uploads a triangle list (positions in the unit box, normals scaled to
    /// match) and returns its index for [`PartDraw::custom_mesh`].
    pub fn add_mesh(
        &mut self,
        device: &wgpu::Device,
        positions: &[Vec3],
        normals: &[Vec3],
        uvs: &[glam::Vec2],
    ) -> u32 {
        self.add_mesh_colored(device, positions, normals, uvs, &[])
    }

    /// `add_mesh` with per-vertex colours (sRGB 0..1, alpha 1), or none.
    pub fn add_mesh_colored(
        &mut self,
        device: &wgpu::Device,
        positions: &[Vec3],
        normals: &[Vec3],
        uvs: &[glam::Vec2],
        colors: &[glam::Vec4],
    ) -> u32 {
        self.add_mesh_projected(device, positions, normals, uvs, colors, &[])
    }

    pub fn add_mesh_projected(
        &mut self, device: &wgpu::Device, positions: &[Vec3], normals: &[Vec3],
        uvs: &[glam::Vec2], colors: &[glam::Vec4], planes: &[glam::Vec4],
    ) -> u32 {
        self.add_mesh_with(device, positions, normals, uvs, colors, planes, false)
    }

    /// Uploads a mesh laid out on the asset workers (`vertex::Prepared`),
    /// all its levels together: the ordinary draw and collision-independent
    /// tools use the first range; scene batches may choose another range.
    pub fn add_mesh_prepared(&mut self, device: &wgpu::Device, p: &renge_core::vertex::Prepared) -> u32 {
        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let mesh = Mesh::upload_prepared(&mut self.pool, device, "loaded mesh", p, usage)
            .or_else(|| Mesh::try_upload_pooled(&mut self.pool, device, "loaded mesh", &p.corner_list(), usage, None))
            .or_else(|| Mesh::try_upload_pooled(&mut self.pool, device, "loaded mesh", &[], usage, None))
            .unwrap_or_else(|| self.meshes[0].clone());
        self.meshes.push(mesh);
        let index = (self.meshes.len() - 1 - BUILTIN_MESHES) as u32;
        if let [0, first_end, _, ..] = p.lods.face_offsets.as_slice() {
            let mesh = &mut self.meshes[index as usize + BUILTIN_MESHES];
            if mesh.count as usize == p.count {
                mesh.count = first_end * 3;
                mesh.high_quality_lods = p.lods.high_quality_count.max(1);
                mesh.lod_offsets = Some(p.lods.face_offsets.iter().map(|offset| offset * 3).collect());
                mesh.bounds = p.lod0_bounds;
            } else {
                // The combined geometry may exceed the device buffer limit
                // even when LOD0 fits. Keep the full-detail draw available.
                let end = (*first_end as usize * 3).min(p.count);
                let retry = self.add_corners_pooled(device, &p.corner_list()[..end]);
                let full = self.meshes.pop().expect("LOD0 upload creates a mesh slot");
                debug_assert_eq!(retry, index + 1);
                self.meshes[index as usize + BUILTIN_MESHES] = full;
            }
        }
        index
    }

    /// A corner list into the pool, as a new loaded mesh.
    pub(super) fn add_corners_pooled(&mut self, device: &wgpu::Device, verts: &[Vertex]) -> u32 {
        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let mesh = Mesh::try_upload_pooled(&mut self.pool, device, "loaded mesh", verts, usage, None)
            .or_else(|| Mesh::try_upload_pooled(&mut self.pool, device, "loaded mesh", &[], usage, None))
            .unwrap_or_else(|| self.meshes[0].clone());
        self.meshes.push(mesh);
        (self.meshes.len() - 1 - BUILTIN_MESHES) as u32
    }

    /// `add_mesh_projected`; `storage` also lets the skinning pass write it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_mesh_with(
        &mut self, device: &wgpu::Device, positions: &[Vec3], normals: &[Vec3],
        uvs: &[glam::Vec2], colors: &[glam::Vec4], planes: &[glam::Vec4], storage: bool,
    ) -> u32 {
        let verts = renge_core::vertex::corners(positions, normals, uvs, colors, planes);
        if !storage {
            return self.add_corners_pooled(device, &verts);
        }
        // (a skinning slot stays a list: the compute pass writes corners)
        let mesh = match try_create_buffer_with_data(
            device,
            &self.pool.queue,
            "loaded mesh",
            bytemuck::cast_slice(&verts),
            // (copied from for its movement: skin_gpu.rs `keep_last`)
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::STORAGE,
        ) {
            Ok(vbuf) => Mesh { vbuf, base_vertex: 0, first_index: 0, bind_key: fresh_bind_key(), _pool_range: None, count: verts.len() as u32, lod_offsets: None, high_quality_lods: 1, fidelity: MeshFidelity::Precise, ibuf: None, remap: None, bounds: None, cull: None, storage, occluder: None },
            Err(err) => {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("loaded mesh", &err);
                self.meshes[0].clone()
            }
        };
        if let Some(reused) = self.free_skin_slots.pop() {
            let slot = reused as usize + BUILTIN_MESHES;
            if slot < self.meshes.len() {
                self.meshes[slot] = mesh;
                return reused;
            }
        }
        self.meshes.push(mesh);
        (self.meshes.len() - 1 - BUILTIN_MESHES) as u32
    }

    /// Uploads ready-made vertices (an EditableMesh's live copy,
    /// runtime/editable.rs) and returns the index for `custom_mesh`.
    pub fn add_mesh_vertices(&mut self, device: &wgpu::Device, verts: &[Vertex]) -> u32 {
        let mesh = match try_create_buffer_with_data(
            device,
            &self.pool.queue,
            "live mesh",
            bytemuck::cast_slice(verts),
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        ) {
            Ok(vbuf) => Mesh { vbuf, base_vertex: 0, first_index: 0, bind_key: fresh_bind_key(), _pool_range: None, count: verts.len() as u32, lod_offsets: None, high_quality_lods: 1, fidelity: MeshFidelity::Precise, ibuf: None, remap: None, bounds: None, cull: None, storage: false, occluder: None },
            Err(err) => {
                egui_wgpu::prewarm::disable_after_oom();
                crate::gpu_health::mark_oom("live mesh", &err);
                self.meshes[0].clone()
            }
        };
        self.meshes.push(mesh);
        (self.meshes.len() - 1 - BUILTIN_MESHES) as u32
    }

    /// Overwrites vertices `first..` of loaded mesh `index` in place (no new
    /// buffer, only these bytes go up). False when they don't fit.
    pub fn write_mesh_vertices(&mut self, queue: &wgpu::Queue, index: u32, first: u32, verts: &[Vertex]) -> bool {
        self.pool.flush();
        self.mesh_gen += 1;
        let Some(m) = self.meshes.get(index as usize + BUILTIN_MESHES) else { return false };
        // (an indexed mesh has no corner layout to patch: the caller reloads
        // it through the live path, which keeps a list)
        if m.storage || m.ibuf.is_some() || first as usize + verts.len() > m.count as usize {
            return false;
        }
        if !verts.is_empty() {
            queue.write_buffer(&m.vbuf, (m.base_vertex as u64 + first as u64) * std::mem::size_of::<Vertex>() as u64, bytemuck::cast_slice(verts));
            renge_core::bench::add("live_mesh_bytes", 0.0, (verts.len() * std::mem::size_of::<Vertex>()) as u64);
            // (the box grows to hold the new vertices: it stays a box the
            // mesh is inside, for culling and screen bounds)
            if let Some(m) = self.meshes.get_mut(index as usize + BUILTIN_MESHES) {
                m.bounds = verts.iter().fold(m.bounds, |b, v| {
                    let p = Vec3::from(v.pos);
                    Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))))
                });
            }
        }
        true
    }

    /// Rewrites loaded mesh `index` whole from these arrays (the same
    /// layout `add_mesh_projected` builds), in place. A skinning slot gets
    /// its rest pose here and is queued for the compute pass again with the
    /// palette it already holds. False when the sizes differ.
    #[allow(clippy::too_many_arguments)]
    pub fn rewrite_mesh(
        &mut self, queue: &wgpu::Queue, index: u32, positions: &[Vec3], normals: &[Vec3],
        uvs: &[glam::Vec2], colors: &[glam::Vec4], projection: [f32; 4],
    ) -> bool {
        self.pool.flush();
        self.mesh_gen += 1;
        let Some(m) = self.meshes.get(index as usize + BUILTIN_MESHES) else { return false };
        if m.corners() as usize != positions.len() || normals.len() != positions.len() {
            return false;
        }
        let projection = if m.storage { [0.0; 4] } else { projection };
        let verts: Vec<Vertex> = positions
            .iter()
            .zip(normals)
            .enumerate()
            .map(|(i, (p, n))| Vertex {
                pos: p.to_array(),
                normal: n.to_array(),
                projection,
                uv: uvs.get(i).map(|u| u.to_array()).unwrap_or([0.0, 0.0]),
                color: colors.get(i).map(|c| c.to_array()).unwrap_or([0.0; 4]),
            })
            .collect();
        let Some(verts) = m.contents(&verts) else { return false };
        queue.write_buffer(&m.vbuf, m.base_vertex as u64 * std::mem::size_of::<Vertex>() as u64, bytemuck::cast_slice(&verts));
        renge_core::bench::add("live_mesh_bytes", 0.0, (verts.len() * std::mem::size_of::<Vertex>()) as u64);
        let storage = m.storage;
        // (every vertex is new: the box is theirs)
        let bounds = verts.iter().fold(None, |b: Option<(Vec3, Vec3)>, v| {
            let p = Vec3::from(v.pos);
            Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))))
        });
        if let Some(m) = self.meshes.get_mut(index as usize + BUILTIN_MESHES) {
            m.bounds = bounds;
        }
        if storage {
            self.skin.again(index);
        }
        true
    }

    /// Whether GPU compute skinning is supported on this device.
    pub fn can_skin_gpu(&self) -> bool {
        self.skin.is_available()
    }

    /// A skinned part's mesh slot deformed on the GPU (skin_gpu.rs): the
    /// slot `index` when it is one made for skinning with the same corner
    /// count, else a new one holding the mesh at rest (uvs, colours); then
    /// this frame's palette is queued for the compute pass. Returns the
    /// index to draw with.
    pub fn skin_mesh(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, index: Option<u32>,
        req: &crate::skin_gpu::Request,
    ) -> u32 {
        let base = req.base;
        let ok = index
            .and_then(|i| self.meshes.get(i as usize + BUILTIN_MESHES))
            .is_some_and(|m| m.storage && m.count as usize == base.positions.len());
        let idx = match index {
            Some(i) if ok => i,
            _ => {
                if let Some(i) = index {
                    self.free_skin_slot(i);
                }
                let i = self.add_mesh_with(device, &base.positions, &base.normals, &base.uvs, &base.colors, &[], true);
                let b = base.positions.len() as u64 * std::mem::size_of::<Vertex>() as u64;
                self.skin.bytes += b;
                renge_core::bench::add("skin_upload_bytes", 0.0, b);
                i
            }
        };
        let m = &self.meshes[idx as usize + BUILTIN_MESHES];
        self.skin.queue(device, queue, idx, &m.vbuf, req);
        idx
    }

    /// Releases a per-part skinned mesh slot when its part is destroyed or
    /// cleared: drops its `SkinGpu` compute job, explicitly destroys its
    /// unpooled vertex buffer, and returns the slot index to `free_skin_slots`
    /// for reuse.
    pub fn free_skin_slot(&mut self, slot: u32) {
        self.skin.drop_slot(slot);
        let idx = slot as usize + BUILTIN_MESHES;
        if idx >= self.meshes.len() {
            return;
        }
        let fallback = self.meshes[0].clone();
        let old = std::mem::replace(&mut self.meshes[idx], fallback);
        if old._pool_range.is_none() && old.bind_key != self.meshes[0].bind_key {
        }
        if !self.free_skin_slots.contains(&slot) {
            self.free_skin_slots.push(slot);
        }
    }

    /// GPU bytes written for skinning since the last call (bench).
    pub fn take_skin_bytes(&mut self) -> u64 {
        self.skin.take_bytes()
    }

    /// Rewrites a loaded mesh's vertices in place (skinned parts re-upload
    /// their deformed copy, skin.rs), or adds a new mesh when `index` is
    /// None or its size differs. Returns the index to draw with.
    pub fn set_mesh(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, index: Option<u32>,
        positions: &[Vec3], normals: &[Vec3], uvs: &[glam::Vec2], colors: &[glam::Vec4],
    ) -> u32 {
        self.pool.flush();
        self.mesh_gen += 1;
        let slot = index.map(|i| i as usize + BUILTIN_MESHES);
        match (index, slot.and_then(|s| self.meshes.get_mut(s))) {
            (Some(i), Some(m)) if m.count == 0 || m.corners() as usize == positions.len() => {
                let verts: Vec<Vertex> = positions
                    .iter()
                    .zip(normals)
                    .enumerate()
                    .map(|(i, (p, n))| Vertex {
                        pos: p.to_array(),
                        normal: n.to_array(),
                        projection: [0.0; 4],
                        uv: uvs.get(i).map(|u| u.to_array()).unwrap_or([0.0, 0.0]),
                        color: colors.get(i).map(|c| c.to_array()).unwrap_or([0.0; 4]),
                    })
                    .collect();
                if m.count == 0 {
                    // A new pose can share enough corners to fit. Keep the
                    // same slot even when the upload still exceeds the limit.
                    if !verts.is_empty() {
                        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
                        if let Some(mesh) = Mesh::try_upload(device, "loaded mesh", &verts, usage, m.cull) {
                            *m = mesh;
                        }
                    }
                    return i;
                }
                match m.contents(&verts) {
                    Some(verts) => {
                        queue.write_buffer(&m.vbuf, m.base_vertex as u64 * std::mem::size_of::<Vertex>() as u64, bytemuck::cast_slice(&verts));
                        i
                    }
                    None => self.add_mesh_colored(device, positions, normals, uvs, colors),
                }
            }
            _ => self.add_mesh_colored(device, positions, normals, uvs, colors),
        }
    }
}
