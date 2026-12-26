//! The scene environment probe (env_probe.rs): the room around the camera on
//! the six sides of a cube, for reflections.

use super::*;

impl Renderer {
    /// One step of the probe's work: a side of the cube at the middle of its
    /// box, the opaque scene without the sky; then the blurred copies.
    pub(super) fn encode_probe(&mut self, shown: &Shown, listed: &mut Listed, encoder: &mut wgpu::CommandEncoder) {
        let &Shown { device, queue, frame, ref globals, .. } = shown;
        let Listed { scratch, opaque_runs, cutout_runs, .. } = listed;
        let Some(target) = self.target.as_ref() else { return };
        // (its faces draw with the probe_samples set)
        let probe_viewport = self.pipelines[sample_slot(self.probe_samples)].as_deref();
        let brush = Brush::new(&self.meshes, &self.fine_meshes, &self.shaders, &self.textures, shown.mesh_lod_view, &[]);
        if let Some(pf) = frame.probe.as_ref() {
            for task in &pf.tasks {
                if let env_probe_gpu::Task::Face(f) = *task {
                    // (a face draws with the probe_samples set, made above for this frame)
                    let Some(pv) = probe_viewport else {
                        self.probe.store_face(device, encoder, f);
                        continue;
                    };
                    let (fwd, up) = env_probe_gpu::face_basis(f);
                    let centre = pf.centre;
                    let fov = std::f32::consts::FRAC_PI_2;
                    let reverse = Mat4::perspective_rh(fov, 1.0, env_probe_gpu::FAR, renge_core::mech::NEAR);
                    let ordinary = Mat4::perspective_rh(fov, 1.0, renge_core::mech::NEAR, env_probe_gpu::FAR);
                    let view_rel = Mat4::look_to_rh(Vec3::ZERO, fwd, up);
                    let mut pg = *globals;
                    pg.view_proj = (reverse.as_dmat4() * view_rel.as_dmat4()).as_mat4().to_cols_array_2d();
                    pg.inv_view_proj = (ordinary.as_dmat4() * view_rel.as_dmat4()).inverse().as_mat4().to_cols_array_2d();
                    pg.cam_pos = [centre.x, centre.y, centre.z, globals.cam_pos[3]];
                    pg.bounce_eye = self.bounce.as_ref().map_or(centre, |b| b.eye(centre)).extend(0.0).to_array();
                    pg.env_spec[3] = 0.0;
                    pg.mirror = [0.0; 4];
                    pg.haze = [0.0; 4];
                    // (the surroundings are kept for a while: not at this frame's adapted exposure)
                    pg.params[1] = frame.globals.params[1];
                    pg.fog_color = frame.globals.fog_color;
                    queue.write_buffer(&self.probe.globals_buf, 0, bytemuck::bytes_of(&pg));
                    let face_planes = frustum((ordinary.as_dmat4() * view_rel.as_dmat4()).as_mat4());
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("env probe face"),
                            color_attachments: &[Some(self.probe.face_color())],
                            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                                view: &self.probe.face_depth,
                                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: crate::gpu_timing::pass("gpu: env probe").as_ref().map(|t| t.render()),
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        pass.set_bind_group(0, &self.probe_globals_bg, &[]);
                        pass.set_bind_group(2, &target.glass_bg, &[]);
                        brush.unbind();
                        pass.set_vertex_buffer(1, self.static_buf.slice(..));
                        for b in self.st.batches.iter().filter(|b| b.pass == Pass::Opaque) {
                            if !box_visible_rel(&face_planes, centre, b.lo, b.hi)
                                || box_distance(centre, b.lo, b.hi) > env_probe_gpu::FAR
                            {
                                continue;
                            }
                            pass.set_pipeline(if self.culls_back(b.key.0) { pv.linear_opaque(device) } else { pv.linear_opaque_two_sided(device) });
                            brush.draw_uncounted(&mut pass, b.key, b.start..b.start + b.count, 0);
                        }
                        for b in self.st.batches.iter().filter(|b| b.pass == Pass::Cutout) {
                            if !box_visible_rel(&face_planes, centre, b.lo, b.hi)
                                || box_distance(centre, b.lo, b.hi) > env_probe_gpu::FAR
                            {
                                continue;
                            }
                            pass.set_pipeline(if self.culls_back(b.key.0) { pv.linear_cutout(device) } else { pv.linear_cutout_two_sided(device) });
                            brush.draw_uncounted(&mut pass, b.key, b.start..b.start + b.count, 0);
                        }
                        pass.set_vertex_buffer(1, self.instance_buf.slice(..));
                        for r in opaque_runs.iter() {
                            pass.set_pipeline(if self.culls_back(r.0.0) { pv.linear_opaque(device) } else { pv.linear_opaque_two_sided(device) });
                            brush.draw_uncounted(&mut pass, r.0, r.1..r.2, 0);
                        }
                        for r in cutout_runs.iter() {
                            pass.set_pipeline(if self.culls_back(r.0.0) { pv.linear_cutout(device) } else { pv.linear_cutout_two_sided(device) });
                            brush.draw_uncounted(&mut pass, r.0, r.1..r.2, 0);
                        }
                        if !self.terrain_chunks.is_empty()
                            || !self.terrain_lod_chunks.is_empty()
                            || !self.terrain_distant_chunks.is_empty()
                        {
                            scratch.shadow_terrain_draws.clear();
                            let out = &mut scratch.shadow_terrain_draws;
                            let mut push_probe_terrain = |_: u32, c: &SolidTerrainChunk| {
                                if box_distance(centre, c.lo, c.hi) <= env_probe_gpu::FAR {
                                    out.push((c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
                                }
                            };
                            self.terrain_chunks.for_each_visible(&face_planes, centre, Vec3::ZERO, Some(env_probe_gpu::FAR), &mut push_probe_terrain);
                            self.terrain_lod_chunks.for_each_visible(&face_planes, centre, Vec3::ZERO, Some(env_probe_gpu::FAR), &mut push_probe_terrain);
                            self.terrain_distant_chunks.for_each_visible(&face_planes, centre, Vec3::ZERO, Some(env_probe_gpu::FAR), &mut push_probe_terrain);
                            if !out.is_empty() {
                                out.sort_unstable_by_key(|&(slab_id, start, _)| (slab_id, start));
                                pass.set_pipeline(pv.linear_terrain(device));
                                pass.set_bind_group(1, &self.terrain_bg, &[]);
                                let mut last_slab: Option<u32> = None;
                                for &(slab_id, start, count) in out.iter() {
                                    if last_slab != Some(slab_id) {
                                        let Some(buf) = self.terrain_solid_pool.buffer(slab_id) else {
                                            continue;
                                        };
                                        pass.set_vertex_buffer(0, buf.slice(..));
                                        last_slab = Some(slab_id);
                                    }
                                    pass.draw(start..start + count, 0..1);
                                }
                            }
                        }
                    }
                    self.probe.store_face(device, encoder, f);
                } else {
                    self.probe.encode(device, encoder, *task);
                }
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: env probe");
    }
}
