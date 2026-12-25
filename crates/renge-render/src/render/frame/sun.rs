//! The sun's shadow cascades (sun_shadow.rs): which to draw again, and
//! drawing them.

use super::*;

pub(super) struct SunPlan {
    due: [bool; crate::sun_shadow::CASCADES],
    scene_gen: u64,
    grass: bool,
}

/// What casts into one cascade.
struct Casters {
    /// The sides of the cascade's box, and its centre they are measured from.
    sp: [glam::Vec4; 5],
    side: u32,
    still: Vec<Run>,
    still_cutout: Vec<Run>,
    moving: Vec<Run>,
    moving_cutout: Vec<Run>,
    /// What its still casters are kept under (`SunCache`), and where they are.
    cache_key: Option<u64>,
    cached_entry: Option<usize>,
}

impl Renderer {
    /// Which cascades have to be drawn again.
    pub(super) fn plan_sun(&mut self, shown: &Shown, listed: &Listed) -> SunPlan {
        let &Shown { queue, frame, ref sun_cascades, diagnostic_back, grass_radius_scale, .. } = shown;
        let Listed { opaque_runs, cutout_runs, blend_cast_runs, blend_cast_cutout_runs, cascade_reach, scratch, .. } = listed;
        let CullScratch { shadow_opaque, shadow_cutout, .. } = scratch;
        // The sun's shadow cascades (sun_shadow.rs): which to redraw.
        let scene_gen = self.caster_gen.wrapping_add(if diagnostic_back { 1u64 << 63 } else { 0 });
        static GRASS_SHADOWS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let grass_shadows = *GRASS_SHADOWS.get_or_init(|| std::env::var_os("RENGE_NO_GRASS_SHADOW").is_none());
        let preserve_shadow_cache = std::mem::take(&mut self.preserve_shadow_cache);
        if frame.shadows {
            let dirty_all = std::mem::take(&mut self.terrain_dirty_all);
            let dirty_boxes = std::mem::take(&mut self.terrain_dirty_boxes);
            if dirty_all {
                self.sun_cache.invalidate_all();
                for g in &mut self.terrain_sun_gen {
                    *g = g.wrapping_add(1);
                }
            } else if !dirty_boxes.is_empty() {
                self.sun_cache.invalidate_boxes(&dirty_boxes);
                for (ci, (c_planes, c_origin, _)) in cascade_reach.iter().enumerate() {
                    if dirty_boxes.iter().any(|&(lo, hi)| box_visible_rel(c_planes, *c_origin, lo, hi)) {
                        self.terrain_sun_gen[ci] = self.terrain_sun_gen[ci].wrapping_add(1);
                    }
                }
            }
        } else if !preserve_shadow_cache {
            let dirty_all = std::mem::take(&mut self.terrain_dirty_all);
            let dirty_boxes = std::mem::take(&mut self.terrain_dirty_boxes);
            if dirty_all {
                self.sun_cache.invalidate_all();
                for g in &mut self.terrain_sun_gen {
                    *g = g.wrapping_add(1);
                }
            } else if !dirty_boxes.is_empty() {
                self.sun_cache.invalidate_boxes(&dirty_boxes);
                for g in &mut self.terrain_sun_gen {
                    *g = g.wrapping_add(1);
                }
            }
        }
        let grass_cascade_gen = if grass_shadows {
            self.grass_shadow_gen
                .rotate_left(33)
                .wrapping_add((grass_radius_scale.to_bits() as u64).rotate_left(49))
        } else {
            0
        };
        let cascade_scene_gens: [u64; crate::sun_shadow::CASCADES] = std::array::from_fn(|ci| {
            let mut gen = scene_gen.wrapping_add(self.terrain_sun_gen[ci].rotate_left(17));
            if ci <= 1 {
                gen = gen.wrapping_add(grass_cascade_gen);
            }
            gen
        });
        let mut sun_due = if frame.shadows {
            // Grass shadow casters pass wind=false (static), so grass chunks
            // do not force continuous shadow redraws while idle.
            self.sun.plan(
                sun_cascades,
                &cascade_scene_gens,
                !opaque_runs.is_empty()
                    || !cutout_runs.is_empty()
                    || !shadow_opaque.is_empty()
                    || !shadow_cutout.is_empty()
                    || !blend_cast_runs.is_empty()
                    || !blend_cast_cutout_runs.is_empty(),
            )
        } else {
            if !preserve_shadow_cache {
                self.sun.forget();
            }
            [false; crate::sun_shadow::CASCADES]
        };
        let dyn_dirty = std::mem::take(&mut self.dynamic_caster_dirty);
        if frame.shadows && !dyn_dirty.is_empty() && (frame.immediate_shadows || dyn_dirty.len() <= 32) {
            for ci in 1..crate::sun_shadow::CASCADES {
                if sun_due[ci] {
                    continue;
                }
                if let Some((c_planes, centre, r_min)) = cascade_reach.get(ci) {
                    if dyn_dirty.iter().any(|&(c, r)| r >= *r_min && sphere_visible_rel(c_planes, *centre, c, r)) {
                        sun_due[ci] = true;
                        self.sun.mark_drawn(ci, &sun_cascades[ci], cascade_scene_gens[ci]);
                    }
                }
            }
        }
        if frame.shadows && sun_due.iter().any(|&d| d) {
            self.sun.upload(queue, sun_cascades);
        }
        SunPlan { due: sun_due, scene_gen, grass: grass_shadows }
    }

    pub(super) fn encode_sun(
        &mut self,
        shown: &Shown,
        listed: &mut Listed,
        plan: &SunPlan,
        stats: &mut RenderStats,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if shown.frame.shadows {
            self.sun.clear_atlas_if_needed(encoder);
        }
        let _scope = renge_core::bench::scope("r_sun_encode");
        for ci in 0..plan.due.len() {
            if plan.due[ci] {
                let casters = self.sun_casters(ci, shown, listed, plan, stats);
                self.encode_cascade(ci, shown, listed, &casters, encoder);
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: sun shadows");
    }

    /// Casters: static opaque cells that can reach the cascade's box
    /// (trimmed like the view), plus this frame's moving opaque parts.
    fn sun_casters(&mut self, ci: usize, shown: &Shown, listed: &mut Listed, plan: &SunPlan, stats: &mut RenderStats) -> Casters {
        let &Shown { cam, lod_k, low_detail, grass_radius_scale, .. } = shown;
        let &SunPlan { scene_gen, grass: grass_shadows, .. } = plan;
        let Listed { scratch, blend_cast_runs, blend_cast_cutout_runs, shadow_only_base, cascade_reach, .. } = listed;
        let shadow_only_base = *shadow_only_base;
        let cascade = &shown.sun_cascades[ci];
        let sp = frustum(cascade.caster_view_proj_rel());
        let c_origin = cascade.centre;
        // This frame's moving casters that can reach the cascade's box
        // and cover enough of its texels (a skinned mesh's vertices can
        // leave its box: kept), whether the view drew them or not. Each
        // box holds only part of the view, cascade 0 the nearest studs
        // (in a crowded scene twice as many shadow draws as view draws).
        // Cutout instances follow the opaque ones in instance_buf, the
        // shadow-only ones the water.
        let r_min = cascade_reach.get(ci).map_or(0.0, |c| c.2);
        let moving = |list: &[((usize, usize), InstanceRaw, f32)], base: u32| {
            let mut ranges: Vec<((usize, usize), u32, u32)> = Vec::new();
            for (i, (key, raw, rad)) in list.iter().enumerate() {
                let (centre, rad) = raw_sphere(raw, *rad);
                if (rad < r_min || !sphere_visible_rel(&sp, c_origin, centre, rad)) && !self.meshes.get(key.0).is_some_and(|m| m.storage) {
                    continue;
                }
                let at = base + i as u32;
                match ranges.last_mut() {
                    Some(l) if l.0 == *key && l.2 == at => l.2 = at + 1,
                    _ => ranges.push((*key, at, at + 1)),
                }
            }
            ranges
        };
        let mut moving_ranges = moving(&scratch.dyn_opaque, 0);
        moving_ranges.extend(moving(&scratch.shadow_opaque, shadow_only_base));
        let mut moving_cutout_ranges = moving(&scratch.dyn_cutout, scratch.dyn_opaque.len() as u32);
        moving_cutout_ranges.extend(moving(&scratch.shadow_cutout, shadow_only_base + scratch.shadow_opaque.len() as u32));
        stats.shadow_casters += moving_ranges
            .iter()
            .chain(&moving_cutout_ranges)
            .chain(&*blend_cast_runs)
            .chain(&*blend_cast_cutout_runs)
            .map(|r| (r.2 - r.1) as usize)
            .sum::<usize>();
        let max_shadow = self.shadow_tex.width().min(self.caps.limits.max_texture_dimension_2d.max(1));
        let side = self.sun.tile_side(cascade.tile).min(max_shadow);
        // Small casters are trimmed by their distance from the camera. For
        // cascades 1..3, snap the trim origin to the cascade's own snap
        // step with a conservative cell-diagonal bias so small camera
        // orbits (like third-person yaw) keep the static caster list
        // invariant and hit `SunCache` without dropping any caster that
        // unsnapped `cam` would have drawn.
        let (trim_from, trim_bias) = if ci > 0 {
            if low_detail {
                (cascade.centre, 0.0f32)
            } else {
                let step = (2.0 / renge_core::mech::SUN_CASCADE_SNAP * cascade.radius).max(1.0);
                let snapped = (cam / step).round() * step;
                (snapped, step * 0.866_025_4)
            }
        } else {
            (cam, 0.0f32)
        };
        let cache_key = if ci > 0 && self.sun_cache.enabled() {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            // (in-place caster writes are handled by their spheres)
            let global = scene_gen.wrapping_sub(self.caster_flushes);
            (
                global,
                self.terrain_sun_gen[ci],
                side,
                self.mesh_gen,
                lod_k.to_bits(),
                trim_bias.to_bits(),
            )
                .hash(&mut h);
            if ci == 1 {
                (grass_shadows, self.grass_shadow_gen, grass_radius_scale.to_bits()).hash(&mut h);
            }
            trim_from.to_array().map(f32::to_bits).hash(&mut h);
            cascade.view_proj().to_cols_array().map(f32::to_bits).hash(&mut h);
            cascade.caster_view_proj().to_cols_array().map(f32::to_bits).hash(&mut h);
            cascade.centre.to_array().map(f32::to_bits).hash(&mut h);
            Some(h.finish())
        } else {
            None
        };
        let cached_entry = cache_key.and_then(|k| self.sun_cache.lookup(ci, side, k));
        let mut shadow_ranges: Vec<((usize, usize), u32, u32)> = Vec::new();
        let mut shadow_cutout_ranges: Vec<((usize, usize), u32, u32)> = Vec::new();
        scratch.shadow_terrain_draws.clear();
        scratch.shadow_grass_draws.clear();
        if cached_entry.is_none() {
            scratch.sun_cell_vis.clear();
            scratch.sun_cell_vis.reserve(self.st.cells.list.len());
            for cell in &self.st.cells.list {
                scratch.sun_cell_vis.push(
                    cell.bounds.is_some_and(|(lo, hi)| box_visible_rel(&sp, c_origin, lo, hi)),
                );
            }
            for b in self.st.batches.iter().filter(|b| b.pass == Pass::Opaque || b.pass == Pass::Cutout) {
                if !scratch.sun_cell_vis.get(b.cell as usize).copied().unwrap_or(true)
                    || !box_visible_rel(&sp, c_origin, b.lo, b.hi)
                {
                    continue;
                }
                let dist = (box_distance(trim_from, b.lo, b.hi) - trim_bias).max(0.0);
                let r_min = lod_k * dist * renge_core::mech::SHADOW_LOD_SCALE;
                let radii = &self.st.radii[b.start as usize..(b.start + b.count) as usize];
                let n = radii.partition_point(|r| *r >= r_min) as u32;
                if n == 0 {
                    continue;
                }
                let dst = if b.pass == Pass::Cutout { &mut shadow_cutout_ranges } else { &mut shadow_ranges };
                match dst.last_mut() {
                    Some(last) if last.0 == b.key && last.2 == b.start => last.2 = b.start + n,
                    _ => dst.push((b.key, b.start, b.start + n)),
                }
            }
            // Pre-cull solid terrain via 4×4×4 super-cells and group by slab_id
            // so vertex buffer binding happens once per slab (1–3 times total).
            let out = &mut scratch.shadow_terrain_draws;
            self.terrain_chunks.for_each_visible(&sp, c_origin, Vec3::ZERO, None, |_, c| {
                out.push((c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
            });
            self.terrain_lod_chunks.for_each_visible(&sp, c_origin, Vec3::ZERO, None, |_, c| {
                out.push((c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
            });
            self.terrain_distant_chunks.for_each_visible(&sp, c_origin, Vec3::ZERO, None, |_, c| {
                out.push((c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
            });
            out.sort_unstable_by_key(|&(slab_id, start, _)| (slab_id, start));
        }
        // Cascade 0 grass draws with moving work; cascade 1 grass is static
        // (wind=false, snapped cascade.centre) and cached inside SunCache.
        let need_grass_cull = grass_shadows
            && !self.terrain_grass.is_empty()
            && (ci == 0 || (ci == 1 && cached_entry.is_none()));
        if need_grass_cull {
            let out = &mut scratch.shadow_grass_draws;
            self.terrain_grass.for_each_visible(&sp, c_origin, Vec3::ZERO, None, |idx, c| {
                out.push((c.alloc.slab_id, idx));
            });
            out.sort_unstable_by_key(|&(slab_id, _)| slab_id);
        }
        Casters {
            sp, side,
            still: shadow_ranges, still_cutout: shadow_cutout_ranges,
            moving: moving_ranges, moving_cutout: moving_cutout_ranges,
            cache_key, cached_entry,
        }
    }

    fn encode_cascade(&mut self, ci: usize, shown: &Shown, listed: &Listed, casters: &Casters, encoder: &mut wgpu::CommandEncoder) {
        let &Shown { device, diagnostic_back, grass_radius_scale, .. } = shown;
        let Listed { scratch, blend_cast_runs, blend_cast_cutout_runs, .. } = listed;
        let &Casters {
            sp, side, cache_key, cached_entry,
            still: ref shadow_ranges, still_cutout: ref shadow_cutout_ranges,
            moving: ref moving_ranges, moving_cutout: ref moving_cutout_ranges,
        } = casters;
        let cascade = &shown.sun_cascades[ci];
        let c_origin = cascade.centre;
        let depth_pass = |encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, label: &str, clear: bool| {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: if clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load },
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: crate::gpu_timing::pass("gpu: sun shadow depth").as_ref().map(|t| t.render()),
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            pass.set_viewport(0.0, 0.0, side as f32, side as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, side, side);
            pass
        };
        // (the mesh bound in the current pass: `cast_bound.set(MAX)` at
        // each pass and after the terrain binds its own vertices)
        let cast_bound: Bound = std::cell::Cell::new(UNBOUND);
        let cast = |pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>| {
            let own = if key_shader(key.1) == 0 { None } else { self.shaders.sun(key_shader(key.1)) };
            if let Some((pipe, group)) = &own {
                pass.set_pipeline(pipe);
                pass.set_bind_group(3, group, &[]);
            }
            if let Some(mesh) = mesh_of(&self.meshes, &self.fine_meshes, &self.shaders, key) {
                renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (mesh.count / 3) as u64 * (range.end - range.start) as u64);
                draw_top::add(1 + ci as u8, key.0, (mesh.count / 3) as u64, (range.end - range.start) as u64);
                mesh.draw_bound(pass, range, &cast_bound);
            }
            if own.is_some() {
                pass.set_pipeline(&self.shadow);
            }
        };
        let draw_terrain_solid = |pass: &mut wgpu::RenderPass| {
            if scratch.shadow_terrain_draws.is_empty() {
                return;
            }
            pass.set_pipeline(if diagnostic_back { &self.terrain_shadow_back } else { &self.terrain_shadow });
            let mut last_slab: Option<u32> = None;
            for &(slab_id, start, count) in &scratch.shadow_terrain_draws {
                if last_slab != Some(slab_id) {
                    let Some(buf) = self.terrain_solid_pool.buffer(slab_id) else {
                        continue;
                    };
                    pass.set_vertex_buffer(0, buf.slice(..));
                    last_slab = Some(slab_id);
                }
                renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (count / 3) as u64);
                draw_top::add(1 + ci as u8, usize::MAX, (count / 3) as u64, 1);
                pass.draw(start..start + count, 0..1);
            }
        };
        let draw_terrain_grass = |pass: &mut wgpu::RenderPass| {
            if scratch.shadow_grass_draws.is_empty() {
                return;
            }
            pass.set_pipeline(&self.grass_shadow);
            let mut last_slab: Option<u32> = None;
            for &(slab_id, chunk_idx) in &scratch.shadow_grass_draws {
                let c = self.terrain_grass.get_idx(chunk_idx);
                if c.grass_ranges.is_empty() {
                    if last_slab != Some(slab_id) {
                        let Some(buf) = self.terrain_grass_pool.buffer(slab_id) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, buf.slice(..));
                        last_slab = Some(slab_id);
                    }
                    renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (c.alloc.count_verts / 3) as u64);
                    draw_top::add(1 + ci as u8, usize::MAX, (c.alloc.count_verts / 3) as u64, 1);
                    pass.draw(c.alloc.start_vert..c.alloc.start_vert + c.alloc.count_verts, 0..1);
                } else {
                    for range in &c.grass_ranges {
                        if !box_visible_rel(&sp, c_origin, range.lo, range.hi) {
                            continue;
                        }
                        let count = range.count_scaled(cascade.centre, grass_radius_scale);
                        if count == 0 {
                            continue;
                        }
                        if last_slab != Some(slab_id) {
                            let Some(buf) = self.terrain_grass_pool.buffer(slab_id) else {
                                break;
                            };
                            pass.set_vertex_buffer(0, buf.slice(..));
                            last_slab = Some(slab_id);
                        }
                        renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (count / 3) as u64);
                        draw_top::add(1 + ci as u8, usize::MAX, (count / 3) as u64, 1);
                        let start = c.alloc.start_vert + range.start;
                        pass.draw(start..start + count, 0..1);
                    }
                }
            }
        };
        if let Some(dir) = env_cull_export() {
            std::fs::create_dir_all(dir).unwrap();
            let vp = cascade.view_proj();
            let mut clip = Vec::<[f32;4]>::new();
            let mut chunks = Vec::new();
            for (key, c) in self.terrain_chunks.iter() {
                if box_visible_rel(&sp, c_origin, c.lo, c.hi) {
                    chunks.push((*key, c.alloc.count_verts));
                    clip.extend(c.diagnostic_positions.iter().map(|p| (vp * Vec3::from(*p).extend(1.0)).to_array()));
                }
            }
            std::fs::write(dir.join(format!("cascade{ci}-clip.bin")),bytemuck::cast_slice(&clip)).unwrap();
            std::fs::write(dir.join(format!("cascade{ci}.json")),serde_json::to_vec_pretty(&serde_json::json!({"vp":vp.to_cols_array(),"tile":cascade.tile,"chunks":chunks,"vertices":clip.len()})).unwrap()).unwrap();
        }
        // The static casters: cells, solid terrain, and cascade-1 grass
        // (cascade-1 grass has wind=false and snapped cascade.centre, so it
        // is static and cached inside SunCache).
        // (skinned meshes are rewritten by the compute pass in place:
        // they cast with the moving parts)
        let skinned = |key: (usize, usize)| self.meshes.get(key.0).is_some_and(|m| m.storage);
        let cast_cutout_list = |pass: &mut wgpu::RenderPass, ranges: &[((usize, usize), u32, u32)], want_skinned: Option<bool>| {
            let mut bound_t = usize::MAX;
            let mut started = false;
            for r in ranges {
                if let Some(w) = want_skinned {
                    if skinned(r.0) != w {
                        continue;
                    }
                }
                if !started {
                    cast_bound.set(UNBOUND);
                    pass.set_pipeline(&self.shadow_cutout);
                    pass.set_bind_group(0, &self.shadow_globals_bg, &[]);
                    self.sun.bind(pass, ci);
                    started = true;
                }
                if bound_t != r.0.1 {
                    if let Some(bg) = self.textures.get(r.0.1) {
                        pass.set_bind_group(2, bg, &[]);
                        bound_t = r.0.1;
                    } else {
                        continue;
                    }
                }
                cast(pass, r.0, r.1..r.2);
            }
        };
        let draw_static = |pass: &mut wgpu::RenderPass, all: bool| {
            cast_bound.set(UNBOUND);
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.shadow_globals_bg, &[]);
            self.sun.bind(pass, ci);
            pass.set_vertex_buffer(1, self.static_buf.slice(..));
            for r in shadow_ranges.iter().filter(|r| all || !skinned(r.0)) {
                cast(pass, r.0, r.1..r.2);
            }
            if !shadow_cutout_ranges.is_empty() {
                pass.set_vertex_buffer(1, self.static_buf.slice(..));
                cast_cutout_list(pass, shadow_cutout_ranges, if all { None } else { Some(false) });
            }
            draw_terrain_solid(pass);
            if ci == 1 {
                draw_terrain_grass(pass);
            }
        };
        // This frame's moving parts and cascade-0 grass (cascade 0 follows
        // the camera continuously and is not SunCache'd).
        let draw_moving = |pass: &mut wgpu::RenderPass, skinned_static: Option<(&[((usize, usize), u32, u32)], &[((usize, usize), u32, u32)])>| {
            cast_bound.set(UNBOUND);
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.shadow_globals_bg, &[]);
            self.sun.bind(pass, ci);
            if let Some((sk_opaque, _)) = skinned_static {
                if !sk_opaque.is_empty() {
                    pass.set_vertex_buffer(1, self.static_buf.slice(..));
                    for r in sk_opaque {
                        cast(pass, r.0, r.1..r.2);
                    }
                }
            }
            pass.set_vertex_buffer(1, self.instance_buf.slice(..));
            for r in moving_ranges.iter().chain(blend_cast_runs) {
                cast(pass, r.0, r.1..r.2);
            }
            if let Some((_, sk_cutout)) = skinned_static {
                if !sk_cutout.is_empty() {
                    pass.set_vertex_buffer(1, self.static_buf.slice(..));
                    cast_cutout_list(pass, sk_cutout, Some(true));
                }
            }
            if !moving_cutout_ranges.is_empty() || !blend_cast_cutout_runs.is_empty() {
                pass.set_vertex_buffer(1, self.instance_buf.slice(..));
                cast_cutout_list(pass, moving_cutout_ranges, None);
                cast_cutout_list(pass, blend_cast_cutout_runs, None);
            }
            if ci == 0 {
                draw_terrain_grass(pass);
            }
        };
        // Cascade 0 follows the camera (redrawn every frame anyway, and
        // small); 1..3 snap and hold still in an LRU ring of cached static
        // depth maps so turning left/right reuses previous directions.
        let mut used_cache_entry: Option<usize> = None;
        let mut blur_with_work = false;
        if let Some(key) = cache_key {
            let entry_idx = match cached_entry {
                Some(idx) => Some(idx),
                None => {
                    if let Some(idx) = self.sun_cache.acquire(device, &self.sun, ci, side) {
                        let sk_opaque: Vec<_> = shadow_ranges.iter().copied().filter(|r| skinned(r.0)).collect();
                        let sk_cutout: Vec<_> = shadow_cutout_ranges.iter().copied().filter(|r| skinned(r.0)).collect();
                        if let Some(entry) = self.sun_cache.entry_mut(ci, idx) {
                            entry.key = Some(key);
                            entry.centre = c_origin;
                            entry.planes = [sp[0], sp[1], sp[2], sp[3]];
                            entry.skinned_ranges = sk_opaque;
                            entry.skinned_cutout_ranges = sk_cutout;
                            renge_core::bench::add("sun_cache_redraw", 0.0, 1);
                            let mut pass = depth_pass(encoder, &entry.view, "sun cascade static casters", true);
                            draw_static(&mut pass, false);
                            drop(pass);
                            crate::gpu_timing::mark(encoder, "gpu: sun cache redraw");
                        }
                        Some(idx)
                    } else {
                        None
                    }
                }
            };
            if let (Some(idx), Some(slot)) = (entry_idx, self.sun_cache.slots[ci].as_mut()) {
                let has_moving_work = {
                    let entry = &slot.entries[idx];
                    !moving_ranges.is_empty()
                        || !moving_cutout_ranges.is_empty()
                        || !entry.skinned_ranges.is_empty()
                        || !entry.skinned_cutout_ranges.is_empty()
                };
                if has_moving_work && slot.ensure_work(device, &self.sun) {
                    if let Some(work) = slot.work.as_ref() {
                        let entry = &slot.entries[idx];
                        // Full-texture hardware depth-to-depth copy between exact-sized
                        // `side x side`
                        // Depth32Float textures
                        // (wgpu forbids partial
                        // depth copies, and
                        // avoiding
                        // `@builtin(frag_depth)`
                        // preserves early-Z / depth
                        // compression on desktop
                        // GPUs).
                        encoder.copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: &entry.tex,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyTextureInfo {
                                texture: &work.tex,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::Extent3d {
                                width: slot.side,
                                height: slot.side,
                                depth_or_array_layers: 1,
                            },
                        );
                        let mut pass = depth_pass(encoder, &work.view, "sun shadow cascade", false);
                        draw_moving(&mut pass, Some((&entry.skinned_ranges, &entry.skinned_cutout_ranges)));
                        blur_with_work = true;
                        used_cache_entry = Some(idx);
                    }
                } else if !has_moving_work {
                    used_cache_entry = Some(idx);
                }
            }
        }
        if used_cache_entry.is_none() {
            let mut pass = depth_pass(encoder, &self.shadow_view, "sun shadow cascade", true);
            draw_static(&mut pass, true);
            draw_moving(&mut pass, None);
        }
        crate::gpu_timing::mark(encoder, if ci == 0 { "gpu: sun cascade 0 draw" } else { "gpu: sun cascade 1-3 draw" });
        let blur_bg = used_cache_entry.and_then(|idx| {
            self.sun_cache.slots[ci].as_ref().and_then(|slot| {
                if blur_with_work {
                    slot.work.as_ref().map(|w| &w.h_bg)
                } else {
                    Some(&slot.entries[idx].static_h_bg)
                }
            })
        });
        self.sun.blur_from(device, encoder, cascade, ci, blur_bg);
        crate::gpu_timing::mark(encoder, "gpu: sun blur");
    }
}
