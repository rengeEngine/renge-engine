//! Letting go of a place, and how much memory is in use.

use super::*;

impl Renderer {
    pub fn memory_summary(&self) -> String {
        let part_tex_mib = self.texture_vram_bytes >> 20;
        let part_tex_cnt = self.textures.len();
        // MaterialArrays: albedo (RGBA8) + surface (RGBA8) + emission (RG8) = 10 B/texel * ~4/3 mips.
        let mat_size = self.materials.size as u64;
        let mat_cap = self.materials.capacity as u64;
        let mat_bytes = mat_size * mat_size * 10 * 4 / 3 * mat_cap;
        let mat_mib = mat_bytes >> 20;
        let mat_layers = self.materials.layers.len();
        let mat_held = crate::matpack::held_count();

        let slab_bytes: u64 = self
            .pool
            .slabs
            .iter()
            .map(|s| s.vbuf.size() + s.ibuf.size())
            .sum();
        let mut standalone_bytes: u64 = 0;
        let mut remap_bytes: usize = 0;
        for m in &self.meshes {
            if m._pool_range.is_none() {
                standalone_bytes += m.vbuf.size();
                if let Some(ib) = &m.ibuf {
                    standalone_bytes += ib.size();
                }
            }
            if let Some(r) = &m.remap {
                remap_bytes += r.len() * std::mem::size_of::<u32>();
            }
        }
        let terrain_solid_bytes = self.terrain_solid_pool.total_bytes();
        let terrain_water_bytes = self.terrain_water_pool.total_bytes();
        let terrain_grass_bytes = self.terrain_grass_pool.total_bytes();
        let inst_bytes = self.instance_buf.size() + self.static_buf.size();
        let (mut vf_cnt, mut vf_bytes) = self.vf.target_memory();
        for ev in self.extra_viewports.values() {
            let (c, b) = ev.vf.target_memory();
            vf_cnt += c;
            vf_bytes += b;
        }
        let res = self.target.as_ref().map_or([0, 0], |t| t.size);
        let st = &self.stats;
        format!(
            "res={}x{} drawn={}/{} calls={} batches={} pf={} | part_tex={}MiB({}) mat={}MiB({}/{},{}px,held={}) mesh_slabs={}MiB({}) mesh_solo={}MiB mesh_remap={}MiB(cnt={}) ter_solid={}MiB({}) ter_water={}MiB({}) ter_grass={}MiB({}) vf={}MiB({}) inst={}MiB items={}",
            res[0],
            res[1],
            st.drawn_instances,
            st.static_instances,
            st.draw_calls,
            st.batches,
            st.per_frame_items,
            part_tex_mib,
            part_tex_cnt,
            mat_mib,
            mat_layers,
            mat_cap,
            mat_size,
            mat_held,
            slab_bytes >> 20,
            self.pool.slabs.len(),
            standalone_bytes >> 20,
            remap_bytes >> 20,
            self.meshes.len(),
            terrain_solid_bytes >> 20,
            self.terrain_chunks.len(),
            terrain_water_bytes >> 20,
            self.terrain_water_chunks.len(),
            terrain_grass_bytes >> 20,
            self.terrain_grass.len(),
            vf_bytes >> 20,
            vf_cnt,
            inst_bytes >> 20,
            self.items.len(),
        )
    }

    /// Takes a light grid upload (lightgrid_gpu.rs): its copies are recorded
    /// first thing in the next frame's encoder.
    /// Releases all per-place GPU resources (part textures, material texture
    /// arrays, loaded mesh pool slabs, terrain chunks, ViewportFrame targets,
    /// skybox cubemap, skinning buffers, world GUI mip copies, and oversized
    /// instance buffers) while preserving pipelines and built-in slots.
    ///
    /// Callers must also clear their matching CPU index tables (`MeshCache`,
    /// `TextureCache`, `DrawCache`, `clothing_meshes`, `wrap_meshes`) so no
    /// stale mesh/texture indices are reused.
    pub fn reset_for_new_place(&mut self, rs: &egui_wgpu::RenderState) {
        crate::render_thread::wait();
        self.clear_layered_items();
        self.vf.clear_all(rs);
        for ev in self.extra_viewports.values_mut() {
            ev.vf.clear_all(rs);
        }
        self.reset_place_gpu_resources(&rs.device, &rs.queue);
    }

    /// Waits for submitted GPU work to drain with a bounded timeout so a
    /// wedged driver cannot hang the UI thread indefinitely. Returns `true` if
    /// the drain completed cleanly (safe for eager `.destroy()`).
    pub(in crate::render) fn poll_bounded_drain(device: &wgpu::Device, context: &str) -> bool {
        let wait = wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(2)),
        };
        match device.poll(wait) {
            Ok(_) => true,
            Err(err) => {
                log::warn!(target: "renge::gpu", "GPU drain timed out or failed during {context}: {err:?}");
                false
            }
        }
    }

    pub(in crate::render) fn reset_place_gpu_resources(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {

        self.clear_items();
        self.clear_terrain();
        for ev in self.extra_viewports.values_mut() {
            ev.scene = None;
        }
        crate::skin::clear_slots();
        self.skin.clear();

        // Drop all loaded meshes and release their MeshPool slabs while
        // keeping built-in primitives (0..BUILTIN_MESHES).
        self.meshes.truncate(BUILTIN_MESHES);
        self.free_skin_slots.clear();
        self.cull_alias.clear();
        let old_pool = std::mem::replace(&mut self.pool, MeshPool::new(queue));
        drop(old_pool);
        self.mesh_gen = self.mesh_gen.wrapping_add(1);

        // Drop all uploaded part textures while preserving slot 0 (1x1 white).
        self.surface_slots.clear();
        if self.textures.len() > 1 {
            self.textures.truncate(1);
        }
        if self.texture_slot_bytes.len() > 1 {
            self.texture_slot_bytes.truncate(1);
        }
        self.texture_vram_bytes = self.texture_slot_bytes.first().copied().unwrap_or(0);
        self.texture_budget_warned = false;
        self.pending_upload_bytes = 0;
        self.pending_mips.clear();

        // Shrink MaterialArrays back to the initial 1x1x1 placeholder so a
        // previous place's 100+ MiB PBR material array does not stay pinned.
        let mut need_rebind = false;
        if self.materials.size > 1 || self.materials.capacity > 1 || !self.materials.layers.is_empty() {
            let full_mat = self.materials.param_layers == MAT_PARAM_LAYERS;
            let (param_layers, params) = MaterialArrays::default_params(full_mat);
            if let Ok(fresh) = MaterialArrays::try_with_params(device, queue, 1, 1, param_layers, params) {
                let old = std::mem::replace(&mut self.materials, fresh);
                drop(old);
                need_rebind = true;
            }
        }
        self.material_uploads = 0;
        self.material_deferred = false;
        self.material_oom_cooldown = 0;
        self.msaa_unavailable = false;

        // Release a loaded skybox cubemap (up to ~32 MiB) back to a 1x1 stub.
        if self.sky_size > 0 || self.sky_base_raw.is_some() {
            let stub = [255u8; 6 * 4];
            if let Ok((sky_tex, sky_view)) = Self::try_cube_view_mipped(device, queue, 1, &stub) {
                let old_sky = std::mem::replace(&mut self.sky_tex, sky_tex);
                drop(old_sky);
                self.sky_view = sky_view;
                self.sky_size = 0;
                self.sky_base_raw = None;
                self.sky_env_key = None;
                self.sky_env_job = None;
                self.sky_gen = self.sky_gen.wrapping_add(1);
                need_rebind = true;
            }
        }
        self.sun_tex_bg = None;
        self.sun_tex_view = None;
        self.sun_tex_token = 0;
        self.sun_tex_pending = false;
        self.moon_tex_view = None;
        self.moon_tex_token = 0;
        self.moon_tex_pending = false;

        if need_rebind {
            self.rebind_globals(device);
        }

        // Release oversized static/dynamic instance buffers left by huge places.
        const BASE_INSTANCE_CAP: usize = 1024;
        if self.static_cap > 4096 {
            let old = std::mem::replace(
                &mut self.static_buf,
                Self::make_static_buf(device, BASE_INSTANCE_CAP * std::mem::size_of::<InstanceRaw>()),
            );
            drop(old);
            self.static_cap = BASE_INSTANCE_CAP;
        }
        if self.instance_cap > 4096 {
            let old = std::mem::replace(
                &mut self.instance_buf,
                Self::make_buf(device, "instances", BASE_INSTANCE_CAP * std::mem::size_of::<InstanceRaw>()),
            );
            drop(old);
            self.instance_cap = BASE_INSTANCE_CAP;
        }

        self.grid_uploads.clear();
        self.dynamic_caster_dirty.clear();
        self.sun_cache.clear();
        self.sun.release_temp();
        if self.lshadow.release(device, queue) {
            self.rebind_globals(device);
        }
        for wg in self.world_gui.iter_mut().flatten() {
            wg.purge_mips();
        }
        if self.cull_scratch.raw.capacity() > 4096 {
            self.cull_scratch = CullScratch::default();
        }
        let _ = device.poll(wgpu::PollType::Poll);
    }
}
