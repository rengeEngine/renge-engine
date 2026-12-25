//! Draws how far everything moved since the last frame (motion.rs).

use super::*;

/// What `Renderer::encode_motion` needs of the frame just drawn.
pub(super) struct MotionView<'a> {
    pub(super) frame: &'a Frame<'a>,
    pub(super) samples: u32,
    pub(super) wave: [f32; 4],
    pub(super) planes: &'a [glam::Vec4; 5],
    pub(super) cam: Vec3,
    pub(super) lods: MeshLodView,
    pub(super) scratch: &'a CullScratch,
    pub(super) solid: &'a [((usize, usize), u32, u32)],
    pub(super) cutout: &'a [((usize, usize), u32, u32)],
    pub(super) see_through: &'a [((usize, usize), u32, u32)],
    pub(super) water: &'a [((usize, usize), u32, u32)],
    pub(super) grass_scale: f32,
}

/// A run of moved things: what they are drawn with, and how many.
pub(super) struct MotionRun {
    pub(super) key: (usize, usize),
    pub(super) cutout: bool,
    /// The skinned mesh's slot whose points moved too.
    pub(super) skinned: Option<u32>,
    pub(super) lod: usize,
    pub(super) count: u32,
}

pub(super) fn rows(xf: &Xform, size: Vec3) -> [[f32; 4]; 4] {
    let r = xf.rot;
    // (as `to_raw`: an axis with a part of the place)
    let row = |axis: Vec3, at: f32| axis.extend(at).to_array();
    [row(r.x_axis, xf.pos.x), row(r.y_axis, xf.pos.y), row(r.z_axis, xf.pos.z), size.extend(0.0).to_array()]
}

impl Renderer {
    /// How far everything in the frame just drawn moved since the last one.
    pub(super) fn encode_motion(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, v: &MotionView) {
        if !self.motion.wanted || self.motion.away {
            return;
        }
        let Some(target) = self.target.as_ref() else { return };
        let slot = sample_slot(v.samples);
        let Some(viewport) = self.pipelines[slot].as_deref() else { return };
        let ready = self.motion.ready(device, target.size, slot, &crate::motion::Making {
            shader: &viewport.shader,
            globals: &self.globals_layout,
            textures: &self.tex_layout,
            grass: grass_vertex_layout(),
            water: terrain_water_vertex_layout(),
            samples: v.samples,
        });
        if !ready {
            return;
        }
        let _scope = renge_core::bench::scope("r_motion");
        let past = self.motion.has_past();
        let (runs, moved) = if past { self.moved_things(v) } else { Default::default() };
        renge_core::bench::add("count: moved things", moved.len() as f64, 1);
        self.motion.write(device, queue, &self.seen_by(v.frame, v.wave), target.size, self.shift, &moved);
        let Some(mut pass) = self.motion.pass(device, encoder, slot, &target.depth) else { return };
        if !past {
            return;
        }
        let pipes = self.motion.pipes(slot);
        pass.set_bind_group(0, &self.globals_bg, &[]);
        let bound: Bound = std::cell::Cell::new(UNBOUND);
        let mut at = 0u32;
        for run in &runs {
            let these = at..at + run.count;
            at = these.end;
            let Some(mesh) = mesh_of(&self.meshes, &self.fine_meshes, &self.shaders, run.key) else { continue };
            let two_sided = !self.culls_back(run.key.0);
            pass.set_bind_group(1, &self.textures[if key_tex(run.key.1) < self.textures.len() { key_tex(run.key.1) } else { 0 }], &[]);
            match self.shaders.motion(key_shader(run.key.1), two_sided) {
                Some((pipe, group)) => {
                    pass.set_pipeline(&pipe);
                    pass.set_bind_group(3, &group, &[]);
                }
                None => pass.set_pipeline(pipes.part(run.cutout, two_sided)),
            }
            let was = run.skinned.and_then(|s| self.skin.was(s)).unwrap_or(&mesh.vbuf);
            if mesh.vbuf.size() == 0 {
                continue;
            }
            if let Some(b) = self.motion.moved() {
                pass.set_vertex_buffer(1, b.slice(..));
            }
            pass.set_vertex_buffer(2, was.slice(..));
            mesh.draw_bound_range(&mut pass, these, mesh.lod_corners(run.lod), &bound);
        }
        self.draw_ground_motion(&mut pass, pipes, v);
    }

    /// Swaying grass near the camera, and terrain water.
    pub(super) fn draw_ground_motion(&self, pass: &mut wgpu::RenderPass, pipes: &crate::motion::Pipes, v: &MotionView) {
        let near = |lo, hi| box_distance(v.cam, lo, hi) < renge_core::mech::MOTION_GRASS_REACH;
        pass.set_pipeline(&pipes.grass);
        for &(dist, chunk) in &v.scratch.grass_order {
            if dist >= renge_core::mech::MOTION_GRASS_REACH {
                break;
            }
            let c = self.terrain_grass.get_idx(chunk);
            let Some(buf) = self.terrain_grass_pool.buffer(c.alloc.slab_id) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            if c.grass_ranges.is_empty() {
                pass.draw(c.alloc.start_vert..c.alloc.start_vert + c.alloc.count_verts, 0..1);
            }
            for range in c.grass_ranges.iter().filter(|r| near(r.lo, r.hi) && box_visible_rel(v.planes, v.cam, r.lo, r.hi)) {
                let count = range.count_scaled(v.cam, v.grass_scale);
                let start = c.alloc.start_vert + range.start;
                pass.draw(start..start + count, 0..1);
            }
        }
        pass.set_pipeline(&pipes.water);
        for &(_, slab, start, count) in &v.scratch.visible_water_chunks {
            let Some(buf) = self.terrain_water_pool.buffer(slab) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(start..start + count, 0..1);
        }
    }

    /// The things in view that aren't where, or as, the last frame had them.
    pub(super) fn moved_things(&self, v: &MotionView) -> (Vec<MotionRun>, Vec<crate::motion::Moved>) {
        let reshaped = self.skin.any_changed() || self.shaders.any_moves() || !v.water.is_empty();
        let mut found: Vec<((bool, (usize, usize), Option<u32>), crate::motion::Moved, InstanceRaw)> = Vec::new();
        let mut look = |r: Ref| {
            let Some(item) = self.items.get(&r) else { return };
            // (in a static batch: below)
            if matches!(item.state, ItemState::Static(_)) {
                return;
            }
            for (i, d) in item.draws.iter().enumerate() {
                let pass = pass_of(d);
                let water = d.material == 5.0 && d.custom_mesh.is_some();
                if !shows(d) || d.tex_mode == TexMode::Decal || d.material_id == 1584
                    || (pass.is_none() && !water && d.alpha < renge_core::mech::MOTION_MIN_ALPHA)
                {
                    continue;
                }
                let was = self.motion.was(r, i, item.draws.len()).filter(|w| *w != (d.xf, d.size));
                let skinned = d.custom_mesh.filter(|s| self.skin.was(*s).is_some());
                if was.is_none() && skinned.is_none() && !water && !self.shaders.moves(custom::place(d.shader)) {
                    continue;
                }
                // (a skinned mesh's points can leave its box)
                if skinned.is_none() && !sphere_visible_rel(v.planes, v.cam, d.xf.pos, radius_of(d)) {
                    continue;
                }
                let (xf, size) = was.unwrap_or((d.xf, d.size));
                let raw = to_raw(d);
                let moved = crate::motion::Moved { now: rows(&d.xf, d.size), color: raw.color, uvt: raw.uvt, was: rows(&xf, size) };
                found.push(((pass == Some(Pass::Cutout), draw_key(d), skinned), moved, raw));
            }
        };
        if reshaped {
            self.per_frame.iter().for_each(|r| look(*r));
        } else {
            self.motion.changed().for_each(&mut look);
        }
        // Skinned meshes that stay in their place while they bend.
        let bent = self.st.batches.iter().filter(|_| self.skin.any_changed()).filter_map(|b| {
            let slot = b.key.0.checked_sub(BUILTIN_MESHES)? as u32;
            (b.pass != Pass::Decal && self.skin.was(slot).is_some()).then_some((b, slot))
        });
        for (b, slot) in bent {
            for raw in &self.st.raw[b.start as usize..(b.start + b.count) as usize] {
                if raw.size[0] > 0.0 {
                    let place = [raw.r0, raw.r1, raw.r2, raw.size];
                    let moved = crate::motion::Moved { now: place, color: raw.color, uvt: raw.uvt, was: place };
                    found.push(((b.pass == Pass::Cutout, b.key, Some(slot)), moved, *raw));
                }
            }
        }
        sort_stable_by(&mut found, |a, b| a.0.cmp(&b.0));
        let mut runs: Vec<MotionRun> = Vec::new();
        for same in found.chunk_by(|a, b| a.0 == b.0) {
            let (cutout, key, skinned) = same[0].0;
            // As detailed as the scene drew them, or their depths would differ.
            let drawn = [v.solid, v.cutout, v.see_through, v.water].into_iter().flatten().find(|r| r.0 == key);
            let lod = mesh_of(&self.meshes, &self.fine_meshes, &self.shaders, key).map_or(0, |m| match drawn {
                Some(r) => m.scene_lod(v.lods, &v.scratch.raw[r.1 as usize..r.2 as usize]),
                None => m.scene_lod(v.lods, &same.iter().map(|e| e.2).collect::<Vec<_>>()),
            });
            runs.push(MotionRun { key, cutout, skinned, lod, count: same.len() as u32 });
        }
        (runs, found.into_iter().map(|e| e.1).collect())
    }

    pub(super) fn record_motion(&self, rs: &egui_wgpu::RenderState) {
        if let Some(target) = self.target.as_ref().filter(|_| self.motion.records() && !self.motion.away) {
            crate::render_thread::wait();
            self.motion.record(&rs.device, &rs.queue, &target.display);
        }
    }

    pub(super) fn seen_by(&self, frame: &Frame, wave: [f32; 4]) -> crate::motion::Seen {
        let g = &frame.globals;
        crate::motion::Seen {
            view_proj: Mat4::from_cols_array_2d(&g.view_proj),
            cam: Vec3::from_slice(&g.cam_pos[..3]),
            sway: self.vf.base.as_ref().map_or(g.cam_pos[3], |b| b.cam_pos[3]),
            time: frame.water.time,
            wave,
        }
    }
}
