//! View > Show Wireframe Rendering: everything's edges.

use super::*;
use super::scene::Scene;

impl Renderer {
    /// The edges of every mesh in view, let go of when they aren't asked for.
    pub(super) fn prepare_wireframe(&mut self, shown: &Shown, listed: &Listed) {
        let &Shown { device, frame, mesh_lod_view, .. } = shown;
        let Listed { static_ranges, opaque_runs, cutout_runs, blend_runs, water_runs, scratch, .. } = listed;
        let raw = &scratch.raw;
        let scene_lod = |key: (usize, usize), instances: &[InstanceRaw]| {
            mesh_of(&self.meshes, &self.fine_meshes, &self.shaders, key).map_or(0, |mesh| mesh.scene_lod(mesh_lod_view, instances))
        };
        if frame.wireframe {
            let mut max_seq_corners = 0u32;
            let mut ensure_mesh_wire = |mesh_idx: usize, lod: usize| {
                let Some(mesh) = self.meshes.get(mesh_idx) else {
                    return;
                };
                let corners = mesh.lod_corners(lod);
                if corners.is_empty() || mesh.vbuf.size() == 0 {
                    return;
                }
                let base_shift = 0;
                if let Some(remap) = &mesh.remap {
                    let key = (mesh.bind_key, mesh.first_index, mesh.base_vertex, corners.start, corners.end);
                    self.wire_indices.entry(key).or_insert_with(|| {
                        let start = (corners.start as usize).min(remap.len());
                        let end = (corners.end as usize).min(remap.len());
                        let idx = build_wire_indices(&remap[start..end], base_shift);
                        let count = idx.len() as u32;
                        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("wireframe mesh indices"),
                            contents: bytemuck::cast_slice(&idx),
                            usage: wgpu::BufferUsages::INDEX,
                        });
                        (buf, count)
                    });
                } else {
                    max_seq_corners = max_seq_corners.max(corners.end - corners.start);
                }
            };
            for r in static_ranges.iter().filter(|r| matches!(r.0, Pass::Opaque | Pass::Cutout)) {
                ensure_mesh_wire(r.1 .0, r.4);
            }
            for r in opaque_runs.iter().chain(cutout_runs.iter()).chain(water_runs.iter()) {
                let lod = scene_lod(r.0, &raw[r.1 as usize..r.2 as usize]);
                ensure_mesh_wire(r.0 .0, lod);
            }
            for r in blend_runs {
                if raw[r.1 as usize].extra[3] == DECAL_TEX_MODE {
                    continue;
                }
                let lod = scene_lod(r.0, &raw[r.1 as usize..r.2 as usize]);
                ensure_mesh_wire(r.0 .0, lod);
            }
            for c in self
                .terrain_chunks
                .values()
                .chain(self.terrain_lod_chunks.values())
                .chain(self.terrain_distant_chunks.values())
            {
                max_seq_corners = max_seq_corners.max(c.alloc.count_verts);
            }
            for c in self
                .terrain_water_chunks
                .values()
                .chain(self.terrain_lod_water.values())
                .chain(self.terrain_distant_water.values())
            {
                max_seq_corners = max_seq_corners.max(c.alloc.count_verts);
            }
            let max_tris_bytes = device.limits().max_buffer_size / (6 * 4);
            let clamped_corners = max_seq_corners.min((max_tris_bytes.min(u32::MAX as u64 / 6) as u32) * 3);
            let need_grow = self.wire_seq.as_ref().is_none_or(|(_, cap)| *cap < clamped_corners);
            if clamped_corners >= 3 && need_grow {
                let idx = build_seq_wire_indices(clamped_corners, 0);
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("wireframe seq indices"),
                    contents: bytemuck::cast_slice(&idx),
                    usage: wgpu::BufferUsages::INDEX,
                });
                self.wire_seq = Some((buf, clamped_corners));
            }
        } else if !self.wire_indices.is_empty() || self.wire_seq.is_some() {
            self.wire_indices.clear();
            self.wire_seq = None;
        }
    }
}

impl Scene<'_> {
    /// The scene as edges, in the first pass.
    pub(super) fn wireframe(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, split, .. } = self;
        let &Shown { device, cam, ref planes, draw_distance, .. } = self.shown;
        let Listed { static_ranges, opaque_runs, cutout_runs, blend_runs, water_runs, scratch, .. } = self.listed;
        let raw = &scratch.raw;
        let last_wire_vbuf = std::cell::Cell::new(u64::MAX);
        let last_wire_ibuf: std::cell::Cell<Option<(u64, u32, u32, u32, u32)>> = std::cell::Cell::new(None);
        const SEQ_IBUF_KEY: (u64, u32, u32, u32, u32) = (u64::MAX, 0, 0, 0, 0);
        let draw_wire = |pass: &mut wgpu::RenderPass,
                         mesh_idx: usize,
                         instances: std::ops::Range<u32>,
                         lod: usize| {
            let Some(mesh) = renderer.meshes.get(mesh_idx) else {
                return;
            };
            let corners = mesh.lod_corners(lod);
            if corners.is_empty() || mesh.vbuf.size() == 0 {
                return;
            }
            let key = (mesh.bind_key, mesh.first_index, mesh.base_vertex, corners.start, corners.end);
            if let Some((ibuf, count)) = renderer.wire_indices.get(&key) {
                if *count == 0 {
                    return;
                }
                if last_wire_vbuf.get() != mesh.bind_key {
                    pass.set_vertex_buffer(0, mesh.vbuf.slice(..));
                    last_wire_vbuf.set(mesh.bind_key);
                }
                if last_wire_ibuf.get() != Some(key) {
                    pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    last_wire_ibuf.set(Some(key));
                }
                let base_vertex = { mesh.base_vertex as i32 };
                pass.draw_indexed(0..*count, base_vertex, instances);
                self.brush.count();
            } else if let Some((seq_buf, seq_cap)) = renderer.wire_seq.as_ref() {
                let tris = (corners.end - corners.start).min(*seq_cap) / 3;
                if tris == 0 {
                    return;
                }
                if last_wire_vbuf.get() != mesh.bind_key {
                    pass.set_vertex_buffer(0, mesh.vbuf.slice(..));
                    last_wire_vbuf.set(mesh.bind_key);
                }
                if last_wire_ibuf.get() != Some(SEQ_IBUF_KEY) {
                    pass.set_index_buffer(seq_buf.slice(..), wgpu::IndexFormat::Uint32);
                    last_wire_ibuf.set(Some(SEQ_IBUF_KEY));
                }
                let base_vertex = {
                    (mesh.base_vertex + corners.start) as i32
                };
                pass.draw_indexed(0..tris * 6, base_vertex, instances);
                self.brush.count();
            }
        };
        pass.set_pipeline(viewport.part_wireframe(device));
        pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
        for r in static_ranges.iter().filter(|r| matches!(r.0, Pass::Opaque | Pass::Cutout)) {
            draw_wire(pass, r.1 .0, r.2..r.3, r.4);
        }
        pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
        for r in opaque_runs.iter().chain(cutout_runs.iter()).chain(water_runs.iter()) {
            let lod = self.brush.lod(r.0, r.1..r.2);
            draw_wire(pass, r.0 .0, r.1..r.2, lod);
        }
        for r in blend_runs {
            if raw[r.1 as usize].extra[3] == DECAL_TEX_MODE {
                continue;
            }
            let lod = self.brush.lod(r.0, r.1..r.2);
            draw_wire(pass, r.0 .0, r.1..r.2, lod);
        }
        if !scratch.visible_water_chunks.is_empty() {
            if let Some((seq_buf, seq_cap)) = renderer.wire_seq.as_ref() {
                pass.set_pipeline(viewport.terrain_water_wireframe(device));
                pass.set_index_buffer(seq_buf.slice(..), wgpu::IndexFormat::Uint32);
                let stride = std::mem::size_of::<TerrainWaterVertex>() as u64;
                for &(_, slab_id, start, count) in &scratch.visible_water_chunks {
                    let tris = count.min(*seq_cap) / 3;
                    if tris > 0 {
                        if let Some(buf) = renderer.terrain_water_pool.buffer(slab_id) {
                            let b0 = start as u64 * stride;
                            let b1 = (start + count) as u64 * stride;
                            pass.set_vertex_buffer(0, buf.slice(b0..b1));
                            pass.draw_indexed(0..tris * 6, 0, 0..1);
                            self.brush.count();
                        }
                    }
                }
            }
        }
        if !renderer.terrain_chunks.is_empty()
            || !renderer.terrain_lod_chunks.is_empty()
            || !renderer.terrain_distant_chunks.is_empty()
        {
            if let Some((seq_buf, seq_cap)) = renderer.wire_seq.as_ref() {
                pass.set_bind_group(1, &renderer.terrain_bg, &[]);
                pass.set_pipeline(viewport.terrain_wireframe(device));
                pass.set_index_buffer(seq_buf.slice(..), wgpu::IndexFormat::Uint32);
                let stride = std::mem::size_of::<SolidTerrainVertex>() as u64;
                let mut draw_wire_terrain = |_: u32, c: &SolidTerrainChunk| {
                    if box_distance(cam, c.lo, c.hi) > draw_distance {
                        return;
                    }
                    let tris = c.alloc.count_verts.min(*seq_cap) / 3;
                    if tris > 0 {
                        if let Some(buf) = renderer.terrain_solid_pool.buffer(c.alloc.slab_id) {
                            let b0 = c.alloc.start_vert as u64 * stride;
                            let b1 = (c.alloc.start_vert + c.alloc.count_verts) as u64 * stride;
                            pass.set_vertex_buffer(0, buf.slice(b0..b1));
                            pass.draw_indexed(0..tris * 6, 0, 0..1);
                            self.brush.count();
                        }
                    }
                };
                renderer.terrain_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut draw_wire_terrain);
                renderer.terrain_lod_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut draw_wire_terrain);
                renderer.terrain_distant_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut draw_wire_terrain);
                pass.set_bind_group(1, &renderer.textures[0], &[]);
            }
        }
        self.brush.unbind();
        self.lines(pass);
        if !split {
            if let Some((adorn, prep)) = self.adorn {
                if prep.has_opaque() {
                    adorn.record_opaque(pass, prep);
                }
                if prep.has_blend() {
                    adorn.record_blend(pass, prep, 0..prep.blend_slots().count());
                }
                self.brush.unbind();
            }
        }
    }
}
