//! Draws a frame. `Renderer::render_with_culling` is the order things happen
//! in; each stage is in a file of its own here.

use super::*;

mod ambient;
mod brush;
mod cull;
mod glass;
mod lamps;
mod probe;
mod scene;
mod sun;
mod uploads;
mod wireframe;

use brush::Brush;

/// What is settled before anything of a frame is drawn, and stays.
pub(super) struct Shown<'a> {
    pub(super) rs: &'a egui_wgpu::RenderState,
    pub(super) device: &'a wgpu::Device,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) frame: &'a Frame<'a>,
    pub(super) fx: Option<&'a crate::world_gui::FxFrame>,
    /// Of the scene (smaller than the finished picture when upscaling).
    pub(super) size: [u32; 2],
    pub(super) samples: u32,
    pub(super) upscale: Option<crate::upscale::Ask>,
    pub(super) low_detail: bool,
    pub(super) globals: Globals,
    pub(super) sun_cascades: [crate::sun_shadow::Cascade; crate::sun_shadow::CASCADES],
    pub(super) water_travel: f64,
    pub(super) wave: [f32; 4],
    pub(super) cam: Vec3,
    pub(super) vp_rel: Mat4,
    /// The sides of what the camera sees, from the camera.
    pub(super) planes: [glam::Vec4; 5],
    pub(super) tan_half_fov: f32,
    pub(super) mesh_lod_view: MeshLodView,
    /// A thing smaller than this times its distance is left out.
    pub(super) lod_k: f32,
    pub(super) draw_distance: f32,
    /// See-through things are drawn in order along it.
    pub(super) blend_axis: Vec3,
    pub(super) diagnostic_back: bool,
    pub(super) grass_radius_scale: f32,
    /// Where things that cast shadows were changed in place.
    pub(super) dirty: Vec<(Vec3, f32)>,
}

/// Instances next to each other drawn with the same mesh and texture: (key, start, end).
pub(super) type Run = ((usize, usize), u32, u32);

/// What a frame draws: the static ranges, and this frame's own instances in
/// `instance_buf` as runs of each kind.
pub(super) struct Listed {
    pub(super) static_ranges: Vec<StaticRange>,
    pub(super) scratch: CullScratch,
    pub(super) opaque_runs: Vec<Run>,
    pub(super) cutout_runs: Vec<Run>,
    pub(super) decal_runs: Vec<Run>,
    pub(super) surface_decal_runs: Vec<Run>,
    pub(super) blend_runs: Vec<Run>,
    pub(super) water_runs: Vec<Run>,
    pub(super) blend_cast_runs: Vec<Run>,
    pub(super) blend_cast_cutout_runs: Vec<Run>,
    /// The first of `blended` are glass; where they end in `instance_buf`.
    pub(super) glass_count: usize,
    pub(super) glass_end: u32,
    /// Where the casters begin that only shadows show.
    pub(super) shadow_only_base: u32,
    pub(super) water_seen: bool,
    pub(super) has_neon: bool,
    /// Shadows leave out what covers fewer of their texels.
    pub(super) shadow_cull: f32,
    pub(super) cascade_reach: Vec<CascadeReach>,
}

/// A cascade's caster box (from its centre) and its smallest caster's radius (studs).
pub(super) type CascadeReach = ([glam::Vec4; 5], Vec3, f32);

impl Renderer {
    /// Renders a frame at `size` physical pixels; returns the texture to show.
    pub fn render(
        &mut self,
        rs: &egui_wgpu::RenderState,
        size: [u32; 2],
        frame: &Frame,
    ) -> Option<egui::TextureId> {
        self.render_with_effects(rs, size, frame, None)
    }

    pub fn render_with_effects(
        &mut self,
        rs: &egui_wgpu::RenderState,
        size: [u32; 2],
        frame: &Frame,
        fx: Option<&crate::world_gui::FxFrame>,
    ) -> Option<egui::TextureId> {
        self.render_with_culling(rs, size, frame, fx, CullOff::now())
    }

    pub(super) fn render_with_culling(
        &mut self,
        rs: &egui_wgpu::RenderState,
        size: [u32; 2],
        frame: &Frame,
        fx: Option<&crate::world_gui::FxFrame>,
        off: CullOff,
    ) -> Option<egui::TextureId> {
        let began = Instant::now();
        let mut stats = RenderStats { rebuilds: self.stats.rebuilds, ..Default::default() };
        let Some(shown) = self.settle(rs, size, frame, fx, &off, &mut stats) else {
            return self.texture_id;
        };
        self.build_occlusion(&shown, &off);
        let static_ranges = self.see_static(&shown, &mut stats);
        let mut listed = self.see_moving(&shown, static_ranges, &mut stats);
        let lights = self.place_lights(&shown);
        let sun = self.plan_sun(&shown, &listed);
        self.get_ready(&shown, lights);
        self.prepare_wireframe(&shown, &listed);
        if self.target.is_none() || self.pipelines[sample_slot(shown.samples)].is_none() {
            return None;
        }

        let mut encoder = shown.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("viewport"),
        });
        crate::gpu_timing::begin(shown.device, shown.queue, &mut encoder);
        self.encode_uploads(&shown, &mut encoder);
        self.encode_sun(&shown, &mut listed, &sun, &mut stats, &mut encoder);
        let scope = renge_core::bench::scope("r_scene_encode");
        self.encode_lamps(&shown, &listed, lights, &mut encoder);
        if let (Some(h), Some(bg), false) = (self.haze.as_mut(), self.haze_bg.as_ref(), self.motion.away) {
            h.encode(shown.queue, &mut encoder, bg, &self.haze_areas, self.last_view_proj, self.last_cam_pos);
        }
        self.encode_scene(&shown, &mut listed, &mut stats, &mut encoder, scope);
        self.hand_over(&shown, listed, stats, encoder, began);
        self.texture_id
    }

    /// Everything about the frame that doesn't depend on what is seen: its
    /// size, targets, camera and what the shaders are told. None when there is
    /// nothing to draw into.
    fn settle<'a>(
        &mut self,
        rs: &'a egui_wgpu::RenderState,
        size: [u32; 2],
        frame: &'a Frame<'a>,
        fx: Option<&'a crate::world_gui::FxFrame>,
        off: &CullOff,
        stats: &mut RenderStats,
    ) -> Option<Shown<'a>> {
        let water_travel = self.water_clock.advance(frame.water);
        let wave = crate::water::wave_shape(&frame.water, water_travel);
        let fx = fx.filter(|f| !f.draws.is_empty());
        // (the last frame's post chain, had nobody recorded it)
        self.finish_frame(rs);
        self.pool.flush();
        self.material_uploads = 0;
        let max_dim = self.caps.limits.max_texture_dimension_2d.clamp(1, 8192);
        let mut size = [size[0].clamp(1, max_dim), size[1].clamp(1, max_dim)];
        // (bench: the Automatic level averaged over the run, and the share of
        // frames per shading tier, as "ms per frame")
        if let Some(q) = frame.quality {
            renge_core::bench::add("count: quality level", f64::from(q.level()), 1);
            renge_core::bench::add(match q.detail() as u32 { 0 => "count: tier low", 1 => "count: tier medium", _ => "count: tier high" }, 1.0, 1);
        }
        if renge_core::profiler::active() {
            renge_core::profiler::counter("lights", renge_core::profiler::Cat::Render, frame.lights.len() as f64);
        }
        let low_detail = renge_core::renge_settings::performance_value("detail") == "low";
        let mut samples = self.viewport_samples(rs, frame.quality, low_detail);
        let out = size;
        let setting = match self.upscaling {
            _ if self.motion.away || !self.caps.upscaling() => "off",
            Some(how) => how,
            None => renge_core::renge_settings::performance_value("upscaling"),
        };
        let detail = frame.quality.map_or_else(crate::quality::manual_detail_value, |q| q.detail());
        let upscale = crate::upscale::Ask::new(setting, out, detail);
        if let Some(ask) = upscale {
            size = ask.drawn(out);
            samples = 1;
        }
        if !self.motion.away {
            self.motion.wanted = self.motion.asked || upscale.is_some();
            self.upscaler.take_if(|u| upscale.is_none_or(|ask| !u.fits(ask, size, out)));
        }
        self.ensure_target(rs, size, out, samples);
        let on = |key: &str, automatic: fn(crate::quality::Profile) -> bool| !frame.wireframe && detail >= 2.0
            && frame.quality.map_or_else(|| renge_core::renge_settings::performance_value(key) != "off", automatic);
        self.reflect(&rs.device, crate::mirror::Uses {
            reflections: on("reflections", |q| q.reflections()),
            contact: on("contact_shadows", |q| q.contact_shadows()),
        });
        let haze = frame.quality.map_or_else(|| renge_core::renge_settings::performance_value("haze"), |q| q.haze());
        // (an orthographic camera sees no distances)
        let deep = frame.globals.view_proj.iter().take(3).any(|c| c[3] != 0.0);
        self.haze_cells(&rs.device, crate::haze::cells(haze).filter(|_| deep && !frame.wireframe));
        if !self.motion.away {
            let fine = match renge_core::renge_settings::performance_value("shadows") {
                _ if frame.quality.is_some() => 0,
                "ultra" => 2,
                "fine" => 1,
                _ => 0,
            };
            self.lshadow.set_scale(&self.caps, renge_core::mech::LSHADOW_SCALE[fine]);
        }
        self.shift = [0.0; 2];
        if let Some(ask) = upscale {
            let upscaler = self.upscaler.get_or_insert_with(|| crate::upscale::Upscaler::new(&rs.device, ask, size, out));
            self.shift = upscaler.next_shift();
        }
        for p in self.highlight.iter_mut().flatten() {
            p.begin_frame();
        }
        let Some(t) = self.target.as_ref() else {
            return None;
        };
        samples = t.samples;
        if self.pixel_probe.shader_probe_active() {
            self.ensure_probe_pipelines(rs, samples);
        }
        if frame.probe.as_ref().is_some_and(|pf| pf.tasks.iter().any(|t| matches!(t, env_probe_gpu::Task::Face(_)))) {
            self.ensure_pipelines(rs, self.probe_samples);
        }
        let device = &rs.device;
        let queue = &rs.queue;
        // cam_pos.w is unused by the camera math. Keep material animation
        // continuous across scene rebuilds, independently of lighting time.
        let mut globals = frame.globals;
        let mut sun_cascades = frame.sun_cascades;
        if frame.shadows {
            // Snap cascade 0 to the actual rendered shadow tile's texel grid
            // before deriving both caster and receiver matrices so stationary
            // shadow edges never crawl or flicker as the camera moves/rotates.
            let max_shadow = self.shadow_tex.width().min(self.caps.limits.max_texture_dimension_2d.max(1));
            let side = self.sun.tile_side(sun_cascades[0].tile).min(max_shadow);
            sun_cascades[0].stabilize_for_side(side);
            (globals.sun_casc, globals.sun_sphere, globals.sun_rect) =
                crate::sun_shadow::uniforms(&sun_cascades);
        }
        self.last_view_proj = Mat4::from_cols_array_2d(&frame.globals.view_proj);
        self.last_cam_pos = Vec3::new(frame.globals.cam_pos[0], frame.globals.cam_pos[1], frame.globals.cam_pos[2]);
        let shift = Mat4::from_translation(Vec3::new(self.shift[0], self.shift[1], 0.0));
        self.drawn_view_proj = shift * self.last_view_proj;
        if let Some(ask) = upscale {
            globals.view_proj = self.drawn_view_proj.to_cols_array_2d();
            globals.inv_view_proj = (Mat4::from_cols_array_2d(&globals.inv_view_proj) * shift.inverse()).to_cols_array_2d();
            globals.fog_color[3] = ask.fineness();
        }
        self.last_cull_vp = frame.cull_view_proj;
        if env_render_diagnostics() {
            static LAST: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);
            let state = [globals.cc_tint[3], globals.bloom[1], globals.bloom[0], globals.params[1]];
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if *last != Some(state) {
                eprintln!("BLOOM intensity={} size={} threshold={} exposure={} dof={:?} pipeline=bright/down/up/composite-before-tone", state[0],state[1],state[2],state[3],globals.dof);
                *last = Some(state);
            }
        }
        // Scene environment probe (env_probe.rs): swap the slots when the
        // blend completed; CB0[32].w is the blend toward the next slot.
        globals.env_spec[3] = 0.0;
        if let Some(pf) = frame.probe.as_ref() {
            if pf.swap {
                self.probe.cur = self.probe.next();
                self.rebind_globals(device);
            }
            globals.env_spec[3] = pf.blend;
        }
        self.last_postfx = frame.postfx;
        self.last_postfx.drawn = upscale.map_or(1.0, |ask| ask.share());
        self.last_postfx.terrain_capture_id = env_terrain_capture_id();
        self.last_postfx.fxaa_allowed = frame.postfx.fxaa_allowed
            && upscale.is_none()
            && !frame.wireframe
            && frame.quality.map_or_else(
                || crate::quality::manual_fxaa(low_detail),
                |p| !low_detail && (p.level() >= 4 || !renge_core::renge_settings::weak_gpu()),
            );
        globals.cam_pos[3] = self.material_epoch.elapsed().as_secs_f32();
        // Deterministic isolated render probes (no effect in ordinary runs).
        if let Some(t) = env_material_time() {
            globals.cam_pos[3] = t;
        }
        if let Some(n) = crate::grass_temporal::index() {
            globals.cam_pos[3] = crate::grass_temporal::time(n);
            use std::io::Write;
            let dir=std::env::var("RENGE_GRASS_TEMPORAL").unwrap();
            let mut f=std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}/frames.jsonl")).unwrap();
            writeln!(f,"{}",serde_json::json!({"frame":n,"shader_time":globals.cam_pos[3],"camera":globals.cam_pos,"spheres":globals.sun_sphere,"matrices":globals.sun_casc,"rects":globals.sun_rect,"viewport":size,"wall":self.material_epoch.elapsed().as_secs_f64()})).unwrap();
        }
        self.update_sky_env(queue, &mut globals);
        self.sync_celestial_textures(device, queue, frame.postfx.sun_texture_token, frame.postfx.moon_texture_token);
        globals.sun_disc_color[3] = if self.sun_tex_view.is_some() && globals.sun_disc[3] > 0.0 {
            1.0
        } else {
            0.0
        };
        globals.moon_disc_color[3] = if self.moon_tex_view.is_some() && globals.moon_disc[3] > 0.0 {
            1.0
        } else {
            0.0
        };
        let max_lights = if self.caps.storage_buffers() {
            renge_core::mech::MAX_LIGHTS
        } else {
            UNIFORM_MAX_LIGHTS
        };
        globals.params[0] = globals.params[0].min(max_lights as f32);
        globals.bounce = self.bounce.as_ref().map_or([[0.0; 4]; crate::bounce::GRIDS], |b| b.globals());
        let cam = Vec3::from_slice(&globals.cam_pos[..3]);
        globals.bounce_eye = self.bounce.as_ref().map_or(cam, |b| b.eye(cam)).extend(0.0).to_array();
        if let Some(m) = self.mirror.as_ref().filter(|_| !self.motion.away) {
            (globals.mirror_vp, globals.mirror) = m.globals(self.last_cam_pos, upscale.is_some());
            let fine = match renge_core::renge_settings::performance_value("reflections") {
                _ if frame.quality.is_some() => 0,
                "ultra" => 2,
                "high" => 1,
                _ => 0,
            };
            globals.haze[1..3].copy_from_slice(&renge_core::mech::MIRROR_STEPS[fine]);
        }
        if self.haze.is_some() && !self.motion.away {
            globals.haze[0] = renge_core::mech::HAZE_FAR;
        }
        if let Some(ask) = frame.postfx.auto_exposure {
            let gain = self.exposure.get_or_insert_with(|| crate::exposure::Exposure::new(device, ask))
                .begin(device, ask, self.last_cam_pos, globals.params[1]);
            globals.params[1] *= gain;
            self.last_postfx.exposure *= gain;
        } else {
            self.exposure = None;
        }
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        self.vf.exposure = frame.globals.params[1];
        self.vf.base = Some(Globals { fog_color: frame.globals.fog_color, mirror: [0.0; 4], haze: [0.0; 4], ..globals });
        self.gui_fog = Self::gui_fog(&globals);
        self.gui_exposure = globals.params[1];
        self.gui_lightgrid = globals.lightgrid;
        self.gui_sun_params = [if globals.sun_color[3] < 0.5 { 1.0 } else { 0.0 }, renge_core::mech::SUN_DIST, renge_core::mech::HYBRID_LERP_SLOPE, if frame.shadows { 1.0 } else { 0.0 }];
        self.gui_sun = crate::world_gui::SunCascades { local: globals.sun_casc, sphere: globals.sun_sphere, rect: globals.sun_rect };
        self.gui_lighting = crate::world_gui::GuiLighting {
            cam_pos: [globals.cam_pos[0], globals.cam_pos[1], globals.cam_pos[2]],
            ambient: [globals.low_ambient[0], globals.low_ambient[1], globals.low_ambient[2]],
            sky_ambient: [globals.low_outdoor[0], globals.low_outdoor[1], globals.low_outdoor[2]],
            lamp0: [
                globals.sun_color[0] * globals.sun_dir[3],
                globals.sun_color[1] * globals.sun_dir[3],
                globals.sun_color[2] * globals.sun_dir[3],
            ],
            lamp1: [globals.lamp1[0], globals.lamp1[1], globals.lamp1[2]],
            sun_dir: [globals.sun_dir[0], globals.sun_dir[1], globals.sun_dir[2]],
        };
        self.shaders.begin(
            &custom::View {
                time: frame.water.time,
                size,
                finer: upscale.map_or(0.0, |ask| ask.fineness().log2()),
                camera: self.last_cam_pos,
                sun: Vec3::new(globals.sun_dir[0], globals.sun_dir[1], globals.sun_dir[2]),
                view_proj: self.drawn_view_proj,
            },
            samples,
        );
        self.retag(device);
        self.requeue_quiet();
        let cam = Vec3::new(
            frame.globals.cam_pos[0],
            frame.globals.cam_pos[1],
            frame.globals.cam_pos[2],
        );
        // New parts join their cells' static batches once they've settled.
        {
            let _p = renge_core::bench::scope("render_static_rebuild");
            stats.rebuilds += self.update_static(device, queue, cam);
        }
        self.flush_static_writes(queue);
        let dirty = std::mem::take(&mut self.st.caster_dirty);
        self.sun_cache.invalidate(&dirty);

        let blend_axis = transparent_axis(frame.cull_view_proj);
        let vp_rel = self.last_view_proj;
        let planes = if off.frustum { [glam::Vec4::W; 5] } else { frustum_rel(vp_rel) };
        let tan_half_fov = (frame.fov_y * 0.5).tan();
        let mesh_lod_view = MeshLodView::new(cam, tan_half_fov);
        // A part whose bounding radius covers less than LOD_MIN_PX pixels is skipped.
        let focal = size[1] as f32 * 0.5 / tan_half_fov.max(1e-3);
        let base_lod_px = frame.quality.map_or_else(|| crate::quality::manual_lod_pixels(size[1]), |p| p.lod_radius_pixels(size[1]));
        let lod_px = mesh_part_detail_lod_px(
            renge_core::renge_settings::studio_enum("RenderSettings", "MeshPartDetailLevel", 0),
            base_lod_px,
        );
        let lod_k = if off.lod { 0.0 } else { lod_px / focal };
        // Manual detail still has the highest Studio quality level's draw limit.
        // The diagnostic override bypasses it for the cloud depth probe.
        let draw_distance = if off.distance {
            f32::INFINITY
        } else {
            frame
                .quality
                .map_or_else(crate::quality::manual_distance, |p| p.distance())
                .min(fog_cull_distance(globals.fog))
        };

        let diagnostic_back = env_diagnostic_back();
        let grass_radius_scale: f32 = if frame.quality.is_some_and(|p| p.grass() == 1) { 0.5 } else { 1.0 };
        Some(Shown {
            rs, device, queue, frame, fx, size, samples, upscale, low_detail, globals, sun_cascades, water_travel, wave,
            cam, vp_rel, planes, tan_half_fov, mesh_lod_view, lod_k, draw_distance, blend_axis,
            diagnostic_back, grass_radius_scale, dirty,
        })
    }

    /// What can still change the renderer, after what is seen is known and
    /// before anything is drawn.
    fn get_ready(&mut self, shown: &Shown, n_lights: usize) {
        let &Shown { rs, device, queue, frame, fx, size, samples, ref globals, .. } = shown;
        // Upgrade water from flat fallback normals once background Studio assets
        //  finish loading.
        if let (Some(vp), Some(tgt)) = (
            self.pipelines[sample_slot(samples)].as_mut().and_then(Arc::get_mut),
            self.target.as_mut(),
        ) {
            if vp.water.try_reload_normals(device, queue) {
                tgt.water_bg = vp.water.bind(
                    device,
                    &tgt.scene_copy.create_view(&Default::default()),
                    &tgt.depth,
                );
            }
        }

        if self.pixel_probe.is_recording() {
            let (backend, binding_tier, _) = self.pixel_inspect_env_info();
            let lighting_style = if globals.sun_color[3] < 0.5 {
                "Realistic".to_string()
            } else {
                "Soft".to_string()
            };
            let tonemap = if globals.params[2] > 0.5 {
                "Retro".to_string()
            } else {
                "Default (Filmic/ACES)".to_string()
            };
            let disp_size = self.target.as_ref().map_or(size, |t| t.out);
            self.pixel_probe.update_frame_meta(
                backend,
                binding_tier,
                samples,
                lighting_style,
                tonemap,
                self.gui_exposure,
                disp_size,
            );
        }
        if fx.is_some() {
            self.configure_world_gui(rs, samples);
        }
        if !frame.wireframe
            && !self.reduced
            && !self.lshadow.disabled
            && !self.lshadow.allocated
            && frame.lights[..n_lights]
                .iter()
                .any(|l| l.extra[3] >= 0.0 && (l.extra[3] as usize) < renge_core::mech::LSHADOW_MAX_LIGHTS)
            && self.lshadow.ensure_allocated(device)
        {
            self.rebind_globals(device);
        }
    }

    /// Hands the scene to the graphics chip. The post chain (PostFx) waits for
    /// the world GUIs and effects (`draw_world_gui`): `finish_frame` records it
    /// once, after them.
    fn hand_over(&mut self, shown: &Shown, listed: Listed, stats: RenderStats, mut encoder: wgpu::CommandEncoder, began: Instant) {
        let &Shown { queue, frame, samples, wave, .. } = shown;
        let Listed { static_ranges, mut scratch, .. } = listed;
        self.post_due = true;
        self.probe.flush(queue);
        scratch.static_ranges = static_ranges;
        self.cull_scratch = scratch;
        // Prepare ends here: on desktop modern backends with the background
        // render thread active, submit the completed scene immediately so the
        // GPU starts drawing sun shadows, opaque geometry, and SSAO in parallel
        // with the main thread's GUI/FX/post preparation (~1.0–1.5 ms earlier
        // GPU finish at 144 Hz). OpenGL/inline keep one `finish`.
        let _r_sub_scope = renge_core::bench::scope("r_scene_submit");
        let after = self.clouds[sample_slot(samples)].as_mut().and_then(|c| c.after_submit());
        crate::gpu_timing::end_scene_encoder(&mut encoder);
        static HOLD_SUBMIT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let hold = *HOLD_SUBMIT.get_or_init(|| std::env::var("RENGE_HOLD_SCENE_SUBMIT").ok().as_deref() == Some("1"));
        if !hold
            && !self.tight
            && !crate::render_thread::is_inline()
            && self.caps.backend != wgpu::Backend::Gl
        {
            crate::render_thread::perform(queue, vec![encoder], after);
        } else {
            crate::render_thread::finish(queue, vec![encoder], after);
        }
        if !self.motion.away {
            self.motion.end_frame(self.seen_by(frame, wave));
            self.skin.end_frame(self.motion.wanted);
        }
        self.stats = stats;
        renge_core::bench::perf::end_frame(began.elapsed().as_secs_f64(), 0.0);
        draw_top::end_frame();
    }
}
