//! What comes after the scene: signs, effects, force fields, the finished picture, outlines.

use super::*;

pub(super) fn begin_post_encoder(rs: &egui_wgpu::RenderState) -> wgpu::CommandEncoder {
    let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("viewport post"),
    });
    crate::gpu_timing::begin(&rs.device, &rs.queue, &mut enc);
    enc
}

impl Renderer {
    pub(super) fn configure_world_gui(&mut self, rs: &egui_wgpu::RenderState, samples: u32) {
        // WorldGuiPass supports both storage-buffer and uniform-buffer paths
        // (for OpenGL without VERTEX_STORAGE), so ropes, beams, trails,
        // particles, and world GUIs render everywhere.
        let use_storage = rs
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VERTEX_STORAGE)
            && rs.device.limits().max_storage_buffers_per_shader_stage >= 4
            && self.caps.storage_buffers();
        let slot = sample_slot(samples);
        if self.extra_viewports.is_empty() {
            for (i, other) in self.world_gui.iter_mut().enumerate() {
                if i != slot {
                    *other = None;
                }
            }
        }
        let pass = self.world_gui[slot].get_or_insert_with(|| {
            crate::with_shader_stack(|| {
                crate::world_gui::WorldGuiPass::new(&rs.device, &rs.queue, DISPLAY_FORMAT, samples, use_storage)
            })
        });
        pass.sun_atlas = self.sun.atlas_view.clone();
        pass.sun_grid = self.lightgrid_view.clone();
        pass.local_grid = self.localgrid_view.clone();
        pass.lightgrid = self.gui_lightgrid;
        pass.sun_params = self.gui_sun_params;
        pass.shift = self.shift;
        pass.sun_cascades = self.gui_sun;
        pass.gui_lighting = self.gui_lighting;
        // (effects light themselves from the frame's local lights when the
        // lights buffer binding kind matches WorldGuiPass's storage/uniform mode)
        if use_storage == self.caps.storage_buffers() {
            pass.lights = self.lights_buf.clone();
            pass.n_lights = self.gui_n_lights;
        } else {
            pass.n_lights = 0;
        }
    }

    /// Add world GUIs after the scene transparency pass, before `finish_frame`
    /// applies bloom, DoF and colour correction to the combined scene.
    /// AlwaysOnTop and screen GUIs are composed separately by egui.
    pub fn draw_world_gui(
        &mut self,
        rs: &egui_wgpu::RenderState,
        font_texture_update: (u64, Option<[u32; 4]>),
        batches: &[crate::world_gui::GuiBatch],
        tone_curve: Option<[f32; 5]>,
    ) {
        let Some(samples) = self.target.as_ref().filter(|_| self.post_due).map(|t| t.samples) else { return };
        if batches.is_empty() { return; }
        self.configure_world_gui(rs, samples);
        let t = self.target.as_ref().unwrap();
        let pass = self.world_gui[sample_slot(samples)].as_mut().unwrap();
        pass.font_texture_update = Some(font_texture_update);
        let encoder = self
            .post_encoder
            .get_or_insert_with(|| begin_post_encoder(rs));
        pass.effects(rs, encoder, &t.hdr_view, t.size, &t.depth, batches, tone_curve, self.gui_fog.0, self.gui_fog.1, self.gui_exposure);
        if self.pixel_probe.is_recording() {
            self.pixel_probe.tap_tex(
                encoder,
                crate::pixel_probe::TAP_WORLD_GUI,
                &t.hdr,
                t.size,
                crate::pixel_probe::TapFormat::SceneRgb10a2,
                format!("{} world gui batch(es)", batches.len()),
            );
        }
    }

    /// Draws visible `ForceField` instances into the scene HDR target before
    /// `finish_frame` runs bloom and tone mapping (forcefield.rs).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_forcefields(
        &mut self,
        rs: &egui_wgpu::RenderState,
        list: &[crate::forcefield::ForceFieldDraw],
        cam_pos: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
        near: f32,
        time: f32,
    ) {
        if list.is_empty() || !self.post_due {
            return;
        }
        let Some(t) = self.target.as_ref() else { return };
        let slot = sample_slot(t.samples);
        if self.extra_viewports.is_empty() {
            for (i, other) in self.forcefield.iter_mut().enumerate() {
                if i != slot {
                    *other = None;
                }
            }
        }
        let pass = self.forcefield[slot].get_or_insert_with(|| {
            crate::with_shader_stack(|| crate::forcefield::ForceFieldPass::new(&rs.device, &rs.queue, SCENE_FORMAT, t.samples))
        });
        let encoder = self
            .post_encoder
            .get_or_insert_with(|| begin_post_encoder(rs));
        pass.draw(
            &rs.device,
            &rs.queue,
            encoder,
            &t.depth,
            &t.hdr_view,
            self.drawn_view_proj,
            cam_pos,
            cam_right,
            cam_up,
            near,
            time,
            self.gui_exposure,
            list,
        );
        if self.pixel_probe.is_recording() {
            self.pixel_probe.tap_tex(
                encoder,
                crate::pixel_probe::TAP_FORCEFIELD,
                &t.hdr,
                t.size,
                crate::pixel_probe::TapFormat::SceneRgb10a2,
                format!("{} forcefield(s)", list.len()),
            );
        }
    }

    /// Records the post chain of the frame `render` recorded (PostFx:
    /// bloom, blur, sun rays, DoF, the display image), over the HDR image
    /// as the world GUIs and effects left it, and hands it to the render
    /// thread. Every `render` is followed by one, before anything draws on
    /// the display image (highlights, adornments).
    pub fn finish_frame(&mut self, rs: &egui_wgpu::RenderState) {
        if !std::mem::take(&mut self.post_due) {
            return;
        }
        let mut encoder = self
            .post_encoder
            .take()
            .unwrap_or_else(|| begin_post_encoder(rs));
        let after = self.encode_post(rs, &mut encoder);
        crate::render_thread::perform(&rs.queue, vec![encoder], after);
        self.record_motion(rs);
    }

    /// Whether the exposure is still adapting: the next frame looks different
    /// though nothing moves.
    pub fn adapting(&self) -> bool {
        self.exposure.as_ref().is_some_and(|e| e.moving())
    }

    /// The scene to the finished picture. What it gives back has to run once
    /// `encoder` is submitted.
    pub(super) fn encode_post(&mut self, rs: &egui_wgpu::RenderState, encoder: &mut wgpu::CommandEncoder) -> Option<Box<dyn FnOnce() + Send>> {
        let target = self.target.as_ref()?;
        let after = self.exposure.as_mut().and_then(|e| e.measure(&rs.device, &rs.queue, encoder, &target.hdr_view));
        let probe = self.pixel_probe.is_recording().then_some(&self.pixel_probe);
        let upscaler = self.upscaler.as_mut().filter(|_| !self.motion.away).zip(self.motion.view());
        let (tex, view) = upscaler.as_ref().map_or((&target.display, &target.display_view), |(u, _)| u.input());
        self.postfx.encode(&rs.device, &rs.queue, encoder, tex, view, &self.last_postfx, true, probe);
        if let Some((u, motion)) = upscaler {
            u.encode(&rs.device, &rs.queue, encoder, &target.depth, (motion, self.motion.depth_was), &target.display_view);
        }
        self.shaders.draw_screens(encoder, &target.display, &target.display_view, &target.depth, target.samples);
        if !self.motion.away {
            self.motion.show(&rs.device, encoder, &target.display_view);
        }
        after
    }

    /// Combines `finish_frame` (PostFx -> display), always-on-top adornments,
    /// and highlights into a single `CommandEncoder` and one render-thread
    /// submission, eliminating 1-2 extra submits/barriers per frame.
    pub fn finish_frame_with_overlays(
        &mut self,
        rs: &egui_wgpu::RenderState,
        adorn_list: &[crate::adorn::AdornDraw],
        highlights: &[crate::highlight::HighlightDraw],
    ) {
        if !std::mem::take(&mut self.post_due) {
            self.draw_adorn(rs, adorn_list);
            self.draw_highlights(rs, highlights);
            return;
        }
        let mut encoder = self
            .post_encoder
            .take()
            .unwrap_or_else(|| begin_post_encoder(rs));
        let after = self.encode_post(rs, &mut encoder);
        if !adorn_list.is_empty() {
            let lighting = self.adorn_lighting();
            if let Some(t) = self.target.as_ref() {
                if adorn_list.iter().any(|d| d.always_on_top) {
                    let pass = self.adorn[sample_slot(t.samples)].get_or_insert_with(|| {
                        crate::with_shader_stack(|| {
                            crate::adorn::AdornPass::new(&rs.device, &rs.queue, SCENE_FORMAT, DISPLAY_FORMAT, t.samples)
                        })
                    });
                    pass.encode_overlay(
                        &rs.device,
                        &rs.queue,
                        &mut encoder,
                        &t.display_view,
                        &self.sky_view,
                        &self.sky_sampler,
                        self.last_view_proj,
                        self.last_cam_pos,
                        lighting,
                        adorn_list,
                    );
                }
                if self.pixel_probe.is_recording() {
                    self.pixel_probe.tap_tex(
                        &mut encoder,
                        crate::pixel_probe::TAP_ADORN,
                        &t.display,
                        t.out,
                        crate::pixel_probe::TapFormat::DisplayRgba8,
                        format!("{} adornment(s)", adorn_list.len()),
                    );
                }
            }
        }
        if !highlights.is_empty() {
            let borrowed: Vec<crate::highlight::HighlightDrawRef<'_>> =
                highlights.iter().take(crate::highlight::MAX).map(|h| h.as_ref()).collect();
            if self.encode_highlights_borrowed(rs, &borrowed, Some(&mut encoder)) {
                crate::gpu_timing::mark(&mut encoder, "gpu: highlight");
            }
        }
        crate::render_thread::perform(&rs.queue, vec![encoder], after);
        self.record_motion(rs);
    }

    /// True if `render()` queued an HDR scene whose `finish_frame()` has not
    /// been run yet.
    pub fn has_pending_frame(&self) -> bool {
        self.post_due
    }

    /// Highlights over the finished image (highlight.rs): each one's parts
    /// as drawn this frame (their deformed / clothed meshes included).
    pub fn draw_highlights(&mut self, rs: &egui_wgpu::RenderState, list: &[crate::highlight::HighlightDraw]) {
        if list.is_empty() {
            return;
        }
        let borrowed: Vec<crate::highlight::HighlightDrawRef<'_>> = list.iter().take(crate::highlight::MAX).map(|h| h.as_ref()).collect();
        self.draw_highlights_borrowed(rs, &borrowed);
    }

    /// Borrowed variant of [`draw_highlights`] that avoids cloning large
    /// selection/hover `Vec<Ref>` slices every frame.
    pub fn draw_highlights_borrowed(&mut self, rs: &egui_wgpu::RenderState, list: &[crate::highlight::HighlightDrawRef<'_>]) {
        let _ = self.encode_highlights_borrowed(rs, list, None);
    }

    pub(super) fn encode_highlights_borrowed(
        &mut self,
        rs: &egui_wgpu::RenderState,
        list: &[crate::highlight::HighlightDrawRef<'_>],
        encoder: Option<&mut wgpu::CommandEncoder>,
    ) -> bool {
        if list.is_empty() {
            return false;
        }
        self.pool.flush();
        let Some(t) = self.target.as_ref() else { return false };
        let slot = sample_slot(t.samples);
        if self.extra_viewports.is_empty() {
            for (i, other) in self.highlight.iter_mut().enumerate() {
                if i != slot {
                    *other = None;
                }
            }
        }
        let pass = self.highlight[slot].get_or_insert_with(|| {
            crate::with_shader_stack(|| {
                crate::highlight::HighlightPass::new(&rs.device, DISPLAY_FORMAT, DEPTH_FORMAT, t.samples, std::mem::size_of::<Vertex>() as u64)
            })
        });
        let planes = frustum_rel(self.last_view_proj);
        pass.scratch_insts.clear();
        pass.scratch_runs.clear();
        let mut work: Vec<crate::highlight::PreparedHighlight<'_>> = Vec::with_capacity(list.len().min(crate::highlight::MAX));
        for &h in list.iter().take(crate::highlight::MAX) {
            pass.scratch_entries.clear();
            pass.scratch_entries.reserve(h.items.len());
            let mut single_slot = true;
            let mut first_slot = usize::MAX;
            let mut all_have_bounds = true;
            let (mut wlo, mut whi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for r in h.items {
                let Some(item) = self.items.get(r) else { continue };
                for d in &item.draws {
                    // (decals are skipped: the part's own shape is enough;
                    // invisible parts are skipped for Classic Highlight instances
                    // (except Glass parts kept alive by an enabled Highlight)
                    // and included for editor selection/hover outlines.
                    let hl_glass = d.material_id == 1568 && d.material == 3.0 && self.highlighted_glass.contains(r);
                    if (!h.include_invisible && d.alpha <= 0.0 && !hl_glass) || d.tex_mode == TexMode::Decal {
                        continue;
                    }
                    let ms = mesh_slot(d);
                    let Some(m) = self.meshes.get(ms) else { continue };
                    // Frustum-cull non-skinned parts so off-screen geometry of large
                    // models isn't uploaded or rasterized into the silhouette mask.
                    if !m.storage && !sphere_visible_rel(&planes, self.last_cam_pos, d.xf.pos, radius_of(d)) {
                        continue;
                    }
                    if all_have_bounds {
                        if let Some((blo, bhi)) = m.screen_bounds() {
                            let mid = (blo + bhi) * 0.5 * d.size;
                            let half = ((bhi - blo) * 0.5 * d.size).abs();
                            let rot = d.xf.rot;
                            let center = d.xf.pos + rot.x_axis * mid.x + rot.y_axis * mid.y + rot.z_axis * mid.z;
                            let ext = rot.x_axis.abs() * half.x + rot.y_axis.abs() * half.y + rot.z_axis.abs() * half.z;
                            wlo = wlo.min(center - ext);
                            whi = whi.max(center + ext);
                        } else {
                            all_have_bounds = false;
                        }
                    }
                    if first_slot == usize::MAX {
                        first_slot = ms;
                    } else if ms != first_slot {
                        single_slot = false;
                    }
                    let rot = d.xf.rot;
                    let pos = d.xf.pos;
                    pass.scratch_entries.push((
                        ms,
                        crate::highlight::Inst {
                            r0: [rot.x_axis.x, rot.x_axis.y, rot.x_axis.z, pos.x],
                            r1: [rot.y_axis.x, rot.y_axis.y, rot.y_axis.z, pos.y],
                            r2: [rot.z_axis.x, rot.z_axis.y, rot.z_axis.z, pos.z],
                            size: [d.size.x, d.size.y, d.size.z, super::draws::front_depth(d)],
                        },
                    ));
                }
            }
            if pass.scratch_entries.is_empty() {
                continue;
            }
            let run_start_idx = pass.scratch_runs.len();
            let inst_base = pass.scratch_insts.len() as u32;
            pass.scratch_insts.reserve(pass.scratch_entries.len());
            if single_slot {
                // Fast path: all selected parts share one mesh (e.g. plain Blocks) — skip sorting.
                for &(_, inst) in &pass.scratch_entries {
                    pass.scratch_insts.push(inst);
                }
                let inst_end = pass.scratch_insts.len() as u32;
                pass.scratch_runs.push((first_slot, inst_base..inst_end));
            } else {
                // Group equal meshes into contiguous instanced draws so big Models
                // render in a handful of GPU draw calls instead of one per part.
                pass.scratch_entries.sort_unstable_by_key(|e| e.0);
                let mut cur_slot = usize::MAX;
                let mut cur_start = inst_base;
                for &(ms, inst) in &pass.scratch_entries {
                    let i = pass.scratch_insts.len() as u32;
                    if ms != cur_slot {
                        if cur_slot != usize::MAX {
                            pass.scratch_runs.push((cur_slot, cur_start..i));
                        }
                        cur_slot = ms;
                        cur_start = i;
                    }
                    pass.scratch_insts.push(inst);
                }
                if cur_slot != usize::MAX {
                    let inst_end = pass.scratch_insts.len() as u32;
                    pass.scratch_runs.push((cur_slot, cur_start..inst_end));
                }
            }
            let run_end_idx = pass.scratch_runs.len();
            work.push(crate::highlight::PreparedHighlight {
                draw: h,
                runs: run_start_idx..run_end_idx,
                world_bounds: all_have_bounds.then_some((wlo, whi)),
            });
        }
        if let Some(enc) = encoder {
            let ok = pass.encode(
                &rs.device,
                &rs.queue,
                enc,
                t.out,
                t.samples,
                &t.depth,
                &t.display_view,
                self.last_view_proj,
                self.last_cam_pos,
                &self.meshes,
                &work,
            );
            if ok && self.pixel_probe.is_recording() && !work.is_empty() {
                self.pixel_probe.tap_tex(
                    enc,
                    crate::pixel_probe::TAP_HIGHLIGHTS,
                    &t.display,
                    t.out,
                    crate::pixel_probe::TapFormat::DisplayRgba8,
                    format!("{} highlight group(s)", work.len()),
                );
            }
            ok
        } else {
            pass.draw(
                &rs.device,
                &rs.queue,
                t.out,
                t.samples,
                &t.depth,
                &t.display_view,
                self.last_view_proj,
                self.last_cam_pos,
                &self.meshes,
                &work,
            );
            if self.pixel_probe.is_recording() && !work.is_empty() {
                let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("pixel probe tap highlights"),
                });
                self.pixel_probe.tap_tex(
                    &mut enc,
                    crate::pixel_probe::TAP_HIGHLIGHTS,
                    &t.display,
                    t.out,
                    crate::pixel_probe::TapFormat::DisplayRgba8,
                    format!("{} highlight group(s)", work.len()),
                );
                crate::render_thread::perform(&rs.queue, vec![enc], None);
            }
            !work.is_empty()
        }
    }

    pub(super) fn adorn_lighting(&self) -> crate::adorn::AdornLighting {
        if let Some(g) = self.vf.base {
            let sun_dir = Vec3::new(g.sun_dir[0], g.sun_dir[1], g.sun_dir[2]).normalize_or(Vec3::Y);
            let lamp0 = Vec3::new(g.sun_color[0], g.sun_color[1], g.sun_color[2]) * g.sun_dir[3];
            let (fog_g, fog_c) = self.gui_fog;
            let use_sky_env = g.fog[2] > 2.5 && g.atmos_glare[3] > 0.5 && g.params[3] > 0.5;
            let top_lod = self.sky_tex.mip_level_count().saturating_sub(1) as f32;
            let base_lod = (top_lod - (renge_core::mech::ATMOS_ENV_CUBE_LEVELS - 1.0)).max(0.0);
            crate::adorn::AdornLighting {
                sun_dir,
                ambient: Vec3::new(g.low_ambient[0], g.low_ambient[1], g.low_ambient[2]),
                lamp0,
                lamp1: Vec3::new(g.lamp1[0], g.lamp1[1], g.lamp1[2]),
                exposure: g.params[1].max(1e-4),
                no_tone: g.params[2] >= 0.5,
                fog: [fog_g[0], fog_g[1], fog_g[2], g.atmos_sky[3]],
                fog_color: [fog_c[0], fog_c[1], fog_c[2], if use_sky_env { 1.0 } else { 0.0 }],
                sky_lod: [base_lod, top_lod],
            }
        } else {
            crate::adorn::AdornLighting::default()
        }
    }

    /// Always-on-top 3D viewport adornments (editor gizmos, adorn.rs) drawn
    /// over the tone-mapped display image after `finish_frame`.
    pub fn draw_adorn(&mut self, rs: &egui_wgpu::RenderState, list: &[crate::adorn::AdornDraw]) {
        let has_overlay = list.iter().any(|d| d.always_on_top);
        let has_any = !list.is_empty();
        if !has_any {
            return;
        }
        let lighting = self.adorn_lighting();
        let Some(t) = self.target.as_ref() else { return };
        if has_overlay {
            let pass = self.adorn[sample_slot(t.samples)].get_or_insert_with(|| {
                crate::with_shader_stack(|| {
                    crate::adorn::AdornPass::new(&rs.device, &rs.queue, SCENE_FORMAT, DISPLAY_FORMAT, t.samples)
                })
            });
            pass.draw_overlay(
                &rs.device,
                &rs.queue,
                &t.display_view,
                &self.sky_view,
                &self.sky_sampler,
                self.last_view_proj,
                self.last_cam_pos,
                lighting,
                list,
            );
        }
        if self.pixel_probe.is_recording() {
            let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pixel probe tap adorn"),
            });
            self.pixel_probe.tap_tex(
                &mut enc,
                crate::pixel_probe::TAP_ADORN,
                &t.display,
                t.out,
                crate::pixel_probe::TapFormat::DisplayRgba8,
                format!("{} adornment(s)", list.len()),
            );
            crate::render_thread::perform(&rs.queue, vec![enc], None);
        }
    }

    /// The last frame's fog (`Globals::fog`) and its linear colour, as
    /// shaders/scene fog_rgb works it out (world GUIs are fogged the same).
    pub(super) fn gui_fog(g: &Globals) -> ([f32; 4], [f32; 3]) {
        let c = [g.fog_color[0], g.fog_color[1], g.fog_color[2]];
        if g.fog[2] > 1.5 && g.fog[2] < 2.5 {
            let k = |i: usize| g.ambient[i] + g.outdoor[i] + g.sun_color[i] * g.sun_dir[3] * g.sun_dir[1].max(0.0);
            return (g.fog, [c[0] * k(0), c[1] * k(1), c[2] * k(2)]);
        }
        if g.fog[2] > 2.5 {
            // Atmosphere: the haze band at the horizon (the sky behind a
            // world GUI is close to it at the distances fog shows).
            return (g.fog, [g.atmos[0], g.atmos[1], g.atmos[2]]);
        }
        (g.fog, c)
    }
}
