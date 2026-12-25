//! What has to be on the graphics chip before anything of a frame is drawn.

use super::*;

impl Renderer {
    /// The lamps, and which reach each cell of the world around the camera
    /// (light_cells.rs). How many there are.
    pub(super) fn place_lights(&mut self, shown: &Shown) -> usize {
        let &Shown { queue, frame, .. } = shown;
        let max_lights = if self.caps.storage_buffers() {
            renge_core::mech::MAX_LIGHTS
        } else {
            UNIFORM_MAX_LIGHTS
        };
        let n_lights = frame.lights.len().min(max_lights);
        self.gui_n_lights = n_lights as u32;
        renge_core::bench::add("count: lights", n_lights as f64, 1);
        if n_lights > 0 {
            queue.write_buffer(&self.lights_buf, 0, bytemuck::cast_slice(&frame.lights[..n_lights]));
        }
        // The lights per world cell around the camera (light_cells.rs).
        {
            let _cells_scope = renge_core::bench::scope("r_light_cells");
            let cam = frame.globals.cam_pos;
            let c0 = [
                (cam[0] / renge_core::mech::LIGHT_CELL_STUDS).floor() as i32,
                (cam[1] / renge_core::mech::LIGHT_CELL_STUDS).floor() as i32,
                (cam[2] / renge_core::mech::LIGHT_CELL_STUDS).floor() as i32,
            ];
            let c1 = [
                (cam[0] / renge_core::mech::LIGHT_CELL_MID_STUDS).floor() as i32,
                (cam[1] / renge_core::mech::LIGHT_CELL_MID_STUDS).floor() as i32,
                (cam[2] / renge_core::mech::LIGHT_CELL_MID_STUDS).floor() as i32,
            ];
            let lights_hash = crate::light_cells::geometry_hash(&frame.lights[..n_lights]);
            let key = (c0, c1, n_lights, lights_hash);
            if self.light_cells_key != Some(key) {
                self.light_cells_key = Some(key);
                std::mem::swap(&mut self.light_cells, &mut self.light_cells_prev);
                crate::light_cells::build(&frame.lights[..n_lights], [cam[0], cam[1], cam[2]], &mut self.light_cells);
                if self.light_cells != self.light_cells_prev {
                    queue.write_buffer(&self.light_cells_buf, 0, bytemuck::cast_slice(&self.light_cells));
                }
            }
        }
        n_lights
    }

    /// The light grid's new voxels, smaller copies of new textures, skinned
    /// parts' points, light that bounces, and the clouds.
    pub(super) fn encode_uploads(&mut self, shown: &Shown, encoder: &mut wgpu::CommandEncoder) {
        let &Shown { device, queue, frame, size, samples, ref globals, .. } = shown;
        let cloud_slot = sample_slot(samples);
        // The light grid's new voxels (written off this thread), before
        // anything samples the grid.
        for up in self.grid_uploads.drain(..) {
            up.encode(queue, encoder, &self.lightgrid_tex, &self.localgrid_tex);
        }
        // Generate GPU mipmaps for any textures uploaded since the last frame
        // before any shadow, probe, or main pass samples them.
        if !self.pending_mips.is_empty() {
            let cache = crate::pipeline_cache::current();
            for job in self.pending_mips.drain(..) {
                self.mipgen.encode_job(device, encoder, &job, cache);
            }
        }
        // Skinned parts' vertices for this frame, before anything draws them.
        self.skin.encode(device, encoder, self.motion.wanted);
        crate::gpu_timing::mark(encoder, "gpu: skinning");
        if let Some(b) = self.bounce.as_mut() {
            b.encode(queue, encoder, globals);
            crate::gpu_timing::mark(encoder, "gpu: bounced light");
        }
        match frame.clouds.as_ref().filter(|_| frame.sky) {
            Some(look) => {
                let (globals_layout, globals_bg) = match &self.sky_globals {
                    Some((layout, bg)) => (layout, bg),
                    None => (&self.globals_layout, &self.globals_bg),
                };
                let clouds = self.clouds[cloud_slot].get_or_insert_with(|| {
                    let src = shader_source(self.reduced, self.tight, self.caps.storage_buffers(), full_mat_params(&self.caps));
                    crate::with_shader_stack(|| {
                        crate::clouds::CloudsGpu::new(
                            device,
                            queue,
                            globals_layout,
                            &src,
                            SCENE_FORMAT,
                            samples,
                        )
                    })
                });
                clouds.encode(device, queue, encoder, globals_bg, look, -frame.globals.sun_dir[1], size);
            }
            None => {
                if let Some(c) = self.clouds[cloud_slot].as_mut() {
                    c.idle();
                }
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: clouds");
    }
}
