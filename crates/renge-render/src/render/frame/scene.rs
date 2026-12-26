//! The scene itself: everything solid, then ambient occlusion (ambient.rs),
//! water and glass (glass.rs), and what is see-through, back to front.

use super::*;

/// What is see-through this frame and how it's layered, settled before the
/// first pass because it decides which passes there are.
struct Layers {
    adorn: Option<crate::adorn::PreparedSceneAdorn>,
    effects: Option<crate::world_gui::Upload>,
    has_water: bool,
    has_chunk_water: bool,
    refract_glass: bool,
    /// Something reads the picture as it was before the see-through things.
    snapshot: bool,
    /// GLES cannot sample a read-only depth attachment. Its existing
    /// single-sample glass snapshot holds the same reversed Z as a float.
    fx_depth_copy: bool,
    layered: bool,
}

/// The scene being drawn into the target.
pub(super) struct Scene<'a> {
    pub(super) renderer: &'a Renderer,
    pub(super) shown: &'a Shown<'a>,
    pub(super) listed: &'a Listed,
    pub(super) target: &'a Target,
    /// The passes of the picture; the pixel probe's own while it looks at a pixel.
    pub(super) viewport: &'a ViewportPipelines,
    pub(super) normal_viewport: &'a ViewportPipelines,
    pub(super) brush: Brush<'a>,
    pub(super) probe_bg: Option<wgpu::BindGroup>,
    pub(super) adorn: Option<(&'a crate::adorn::AdornPass, &'a crate::adorn::PreparedSceneAdorn)>,
    pub(super) effects: Option<(&'a crate::world_gui::WorldGuiPass, &'a crate::world_gui::Upload)>,
    pub(super) has_cutout: bool,
    pub(super) has_static_decals: bool,
    pub(super) has_adorn_opaque: bool,
    pub(super) has_adorn_blend: bool,
    pub(super) has_water: bool,
    pub(super) has_chunk_water: bool,
    pub(super) refract_glass: bool,
    pub(super) snapshot: bool,
    pub(super) fx_depth_copy: bool,
    pub(super) layered: bool,
    pub(super) resolve_glass: bool,
    pub(super) inspect_scene: bool,
    pub(super) ssao_target: Option<&'a TargetSsao>,
    depth_key: Option<StaticDepthKey>,
    pub(super) same_depth: bool,
    pub(super) water_depth: Option<&'a wgpu::TextureView>,
    pub(super) gl_layer_depth: Option<&'a wgpu::TextureView>,
    /// The effects draw in the first pass.
    inline_fx: bool,
    /// The see-through things have a pass of their own.
    pub(super) split: bool,
}

/// What a scene leaves for the next frame to use again.
struct Left {
    calls: usize,
    depth_key: Option<StaticDepthKey>,
    same_depth: bool,
    glass: bool,
    ao: bool,
}

/// The terrain and grass in view: (distance, slab, first vertex, vertices),
/// and (distance, chunk).
struct Ground {
    terrain: Vec<(f32, u32, u32, u32)>,
    grass: Vec<(f32, u32)>,
}

impl Renderer {
    /// `scope`: times the encoding up to the ambient occlusion.
    pub(super) fn encode_scene<T>(
        &mut self,
        shown: &Shown,
        listed: &mut Listed,
        stats: &mut RenderStats,
        encoder: &mut wgpu::CommandEncoder,
        scope: T,
    ) {
        self.see_water(shown, listed);
        let layers = self.prepare_layers(shown, listed, encoder);
        self.encode_probe(shown, listed, encoder);
        // (sorted while the rest of what is listed is read)
        let mut ground = Ground {
            terrain: std::mem::take(&mut listed.scratch.terrain_order),
            grass: std::mem::take(&mut listed.scratch.grass_order),
        };
        let Some(left) = Scene::new(self, shown, listed, &layers).map(|s| s.encode(&mut ground, encoder, scope)) else { return };
        listed.scratch.terrain_order = ground.terrain;
        listed.scratch.grass_order = ground.grass;
        stats.draw_calls = left.calls;
        if let Some(target) = self.target.as_mut() {
            let history = &mut target.depth_history;
            if left.same_depth {
                history.glass |= left.glass;
                history.ao |= left.ao;
            } else {
                history.record(left.depth_key, &listed.static_ranges, left.glass, left.ao);
            }
        }
        let &Shown { device, queue, frame, samples, upscale, wave, ref planes, cam, mesh_lod_view, grass_radius_scale, .. } = shown;
        if let Some(m) = self.mirror.as_mut().filter(|_| !self.motion.away) {
            m.take(queue, encoder, self.drawn_view_proj, cam, 0.25 * shown.globals.params[1].max(1e-4));
        }
        let Listed { scratch, opaque_runs, cutout_runs, blend_runs, water_runs, .. } = listed;
        self.encode_motion(device, queue, encoder, &MotionView {
            frame, samples, wave, planes, cam, lods: mesh_lod_view, scratch,
            solid: opaque_runs, cutout: cutout_runs, see_through: blend_runs, water: water_runs, grass_scale: grass_radius_scale,
        });
        if let (Some(u), Some(t)) = (self.upscaler.as_mut().filter(|_| upscale.is_some()), self.target.as_ref()) {
            u.see_through(device, encoder, layers.snapshot.then_some((&t.scene_copy, &t.hdr_view)));
        }
    }

    /// Collect visible streamed terrain water chunks (4×4×4 super-cells +
    /// frustum + draw distance + occlusion) into reusable scratch.
    fn see_water(&self, shown: &Shown, listed: &mut Listed) {
        let &Shown { frame, cam, ref planes, draw_distance, .. } = shown;
        let scratch = &mut listed.scratch;
        let wave_pad = Vec3::new(
            0.0,
            2.0 * frame.water.wave_size.max(0.0),
            0.0,
        );
        scratch.visible_water_chunks.clear();
        {
            let out = &mut scratch.visible_water_chunks;
            let occ = &self.occlusion;
            let mut push_water = |_: u32, c: &WaterChunk| {
                let lo = c.lo - wave_pad;
                let hi = c.hi + wave_pad;
                let dist = box_distance(cam, lo, hi);
                if dist <= draw_distance && !occ.is_occluded(lo, hi) {
                    out.push((dist, c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
                }
            };
            self.terrain_water_chunks.for_each_visible(planes, cam, wave_pad, Some(draw_distance), &mut push_water);
            self.terrain_lod_water.for_each_visible(planes, cam, wave_pad, Some(draw_distance), &mut push_water);
            self.terrain_distant_water.for_each_visible(planes, cam, wave_pad, Some(draw_distance), &mut push_water);
            out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        }
    }

    fn prepare_layers(&mut self, shown: &Shown, listed: &Listed, encoder: &mut wgpu::CommandEncoder) -> Layers {
        let &Shown { rs, device, queue, frame, fx, samples, upscale, cam, blend_axis, .. } = shown;
        let &Listed { ref scratch, ref water_runs, water_seen, glass_count, glass_end, has_neon, .. } = listed;
        let blended = &scratch.blended;
        let has_glass = glass_count > 0;
        let adorn_lighting = self.adorn_lighting();
        let has_chunk_water = !scratch.visible_water_chunks.is_empty();
        let has_water = !frame.wireframe && (water_seen || !water_runs.is_empty() || has_chunk_water);
        let refract_glass = !frame.wireframe && has_glass;
        // (the upscaler tells what is see-through by what it changed)
        let see_through = upscale.is_some() && !frame.wireframe && (fx.is_some() || !blended.is_empty());
        let snapshot = has_water || see_through || (!frame.wireframe && (has_glass || has_neon));
        let fx_depth_copy = fx.is_some() && crate::gpu_caps::depth_loads_as_float(device);
        let blended_depths: Vec<f32> = if frame.wireframe {
            Vec::new()
        } else {
            blended[glass_count..].iter().map(|d| d.0).collect()
        };
        let prepared_adorn = if frame.adorn.iter().any(|d| !d.always_on_top) {
            let pass = self.adorn[sample_slot(samples)].get_or_insert_with(|| {
                crate::with_shader_stack(|| {
                    crate::adorn::AdornPass::new(device, queue, SCENE_FORMAT, DISPLAY_FORMAT, samples)
                })
            });
            pass.prepare_scene(
                device,
                queue,
                &self.sky_view,
                &self.sky_sampler,
                self.drawn_view_proj,
                cam,
                blend_axis,
                adorn_lighting,
                frame.adorn,
                &blended_depths,
                glass_end,
            )
        } else {
            None
        };
        let has_adorn_blend = prepared_adorn.as_ref().is_some_and(|p| p.has_blend());
        // Only seed the secondary depth buffer when another translucent
        // surface (or translucent adornment) can overlap a refractor, the GPU
        // supports Depth32Float texture-to-texture copies, and `water_depth`
        // is available.
        let want_layered = (has_water && (!blended.is_empty() || has_adorn_blend))
            || (refract_glass && (blended.len() > 1 || has_adorn_blend));
        let water_depth = self.target.as_ref().filter(|_| has_water || refract_glass).and_then(|t| t.water_depth(device));
        let layered = want_layered && water_depth.is_some();
        let prepared = fx.zip(self.target.as_ref()).and_then(|(f, target)| {
            let effects = self.world_gui[sample_slot(samples)].as_mut()?;
            effects.prepare_scene(
                rs, encoder,
                if fx_depth_copy { &target.glass_depth } else { &target.depth },
                water_depth,
                f, &blended_depths, glass_end,
                self.gui_fog.0, self.gui_fog.1, self.gui_exposure,
            )
        });
        Layers { adorn: prepared_adorn, effects: prepared, has_water, has_chunk_water, refract_glass, snapshot, fx_depth_copy, layered }
    }
}

impl<'a> Scene<'a> {
    fn new(renderer: &'a Renderer, shown: &'a Shown<'a>, listed: &'a Listed, layers: &'a Layers) -> Option<Self> {
        let &Shown { device, frame, ref globals, cam, samples, draw_distance, diagnostic_back, .. } = shown;
        let Listed { static_ranges, scratch, opaque_runs, cutout_runs, decal_runs, surface_decal_runs, blend_runs, .. } = listed;
        let &Layers { has_water, has_chunk_water, refract_glass, snapshot, fx_depth_copy, layered, .. } = layers;
        let blended = &scratch.blended;
        let has_glass = listed.glass_count > 0;
        let slot = sample_slot(samples);
        let target = renderer.target.as_ref()?;
        let normal_viewport = renderer.pipelines[slot].as_deref()?;
        let probe_active = renderer.pixel_probe.shader_probe_active();
        let viewport = if probe_active { renderer.probe_pipelines[slot].as_ref().unwrap_or(normal_viewport) } else { normal_viewport };
        let probe_bg = if probe_active { renderer.pixel_probe.probe_bind_group().cloned() } else { None };
        let brush = Brush::new(&renderer.meshes, &renderer.fine_meshes, &renderer.shaders, &renderer.textures, shown.mesh_lod_view, &scratch.raw);
        let adorn = renderer.adorn[slot].as_ref().zip(layers.adorn.as_ref());
        let effects = renderer.world_gui[slot].as_ref().zip(layers.effects.as_ref());
        let has_adorn_opaque = adorn.is_some_and(|(_, p)| p.has_opaque());
        let has_adorn_blend = adorn.is_some_and(|(_, p)| p.has_blend());
        // Only GL with both overlapping layers and active effects needs a
        // second copy. Keep the sampled surface separate from the framebuffer.
        let gl_layer_depth = (layered && fx_depth_copy && effects.is_some())
            .then(|| target.gl_layer_depth(device))
            .flatten();
        let has_cutout = !cutout_runs.is_empty()
            || static_ranges.iter().any(|r| r.0 == Pass::Cutout);
        let has_static_decals = static_ranges.iter().any(|r| r.0 == Pass::Decal);
        let inspect_scene = renderer.pixel_probe.is_recording();
        // Transparent draws test depth without updating it. Water and the
        // glass prepass write a separate attachment. Exclude any other
        // depth writer that can vary without a static geometry change.
        let resolve_glass = refract_glass || ((snapshot || effects.is_some()) && fx_depth_copy);
        let want_ao = !frame.wireframe
            && frame.quality.map_or_else(
                || renge_core::renge_settings::performance_value("ssao") != "off",
                |profile| profile.ssao(),
            );
        let ssao_target = want_ao.then(|| target.ssao(device, normal_viewport)).flatten();
        let run_ao = ssao_target.is_some();
        let depth_key = ((run_ao || resolve_glass || effects.is_some())
            && !frame.wireframe && !probe_active && !diagnostic_back
            && !has_adorn_opaque
            && opaque_runs.is_empty() && !has_cutout
            && surface_decal_runs.is_empty() && decal_runs.is_empty()
            && !has_static_decals && frame.lines.is_empty()
            && renderer.terrain_grass.is_empty()
            && !blended.iter().any(|b| b.2.extra[3] == DECAL_TEX_MODE)
            && static_ranges.iter().all(|(_, (mesh, _), ..)| *mesh < BUILTIN_MESHES))
            .then_some(StaticDepthKey {
                projection: globals.view_proj,
                camera: cam,
                ssao: globals.ssao,
                static_gen: renderer.static_gen,
                terrain_gen: renderer.terrain_gen,
                mesh_gen: renderer.mesh_gen,
                draw_distance: draw_distance.to_bits(),
            });
        let same_depth = target.depth_history.matches(depth_key, static_ranges);
        // A stable opaque depth buffer can supply the effects' exact MSAA
        // samples while the scene renders into the unused water depth buffer.
        // This keeps effects in draw order without storing and reloading MSAA
        // colour. Refraction, capture, changed depth, and SSAO (which must run
        // on opaque geometry before transparents/water/glass/effects) split the pass.
        let has_post_ao_draws = has_water
            || has_glass
            || has_static_decals
            || !decal_runs.is_empty()
            || !blend_runs.is_empty()
            || effects.is_some()
            || !frame.lines.is_empty()
            || has_adorn_opaque
            || has_adorn_blend;
        let want_water_depth = has_water
            || refract_glass
            || layered
            || (same_depth && effects.is_some() && !snapshot && !fx_depth_copy && !inspect_scene && !run_ao);
        let water_depth = want_water_depth.then(|| target.water_depth(device)).flatten();
        let inline_fx = same_depth
            && effects.is_some()
            && !snapshot
            && !fx_depth_copy
            && !inspect_scene
            && !run_ao
            && water_depth.is_some();
        let split = snapshot || (effects.is_some() && !inline_fx) || (run_ao && has_post_ao_draws);
        Some(Scene {
            renderer, shown, listed, target, viewport, normal_viewport, brush, probe_bg, adorn, effects,
            has_cutout, has_static_decals, has_adorn_opaque, has_adorn_blend, has_water, has_chunk_water,
            refract_glass, snapshot, fx_depth_copy, layered, resolve_glass, inspect_scene, ssao_target,
            depth_key, same_depth, water_depth, gl_layer_depth, inline_fx, split,
        })
    }

    fn encode<T>(self, ground: &mut Ground, encoder: &mut wgpu::CommandEncoder, scope: T) -> Left {
        self.solid(ground, encoder);
        crate::gpu_timing::mark(encoder, "gpu: scene (opaque, terrain, blends)");
        self.tap_solid(encoder);
        drop(scope);
        self.ambient(encoder);
        if self.split {
            self.opaque_adorns(encoder);
            self.water_and_glass(encoder);
            self.rest(encoder);
        }
        Left {
            calls: self.brush.calls.get(),
            depth_key: self.depth_key,
            same_depth: self.same_depth,
            glass: self.resolve_glass,
            ao: self.ssao_target.is_some(),
        }
    }

    /// Lets the pixel probe look at the picture so far.
    fn tap_solid(&self, encoder: &mut wgpu::CommandEncoder) {
        let &Scene { renderer, target, split, .. } = self;
        if renderer.pixel_probe.is_recording() {
            renderer.pixel_probe.tap_tex(
                encoder,
                crate::pixel_probe::TAP_SCENE,
                &target.hdr,
                target.size,
                crate::pixel_probe::TapFormat::SceneRgb10a2,
                format!("{} draw call(s){}", self.brush.calls.get(), if split { "" } else { " (incl. transparents)" }),
            );
            if !split {
                renderer.pixel_probe.copy_shader_probe(encoder);
            }
        }
    }

    /// Begins a pass over the scene: `first` clears it, `last` is the last to
    /// need its samples.
    pub(super) fn begin(&self, encoder: &mut wgpu::CommandEncoder, label: &str, first: bool, last: bool) -> wgpu::RenderPass<'static> {
        let &Scene { target, has_adorn_opaque, snapshot, inspect_scene, fx_depth_copy, layered, water_depth, gl_layer_depth, inline_fx, .. } = self;
        let samples = self.shown.samples;
        let run_ao = self.ssao_target.is_some();
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.msaa,
                depth_slice: None,
                // Resolve on the final pass, or after Pass 1 when SSAO / snapshot / pixel probe reads hdr_view.
                resolve_target: (samples > 1 && (last || (snapshot && !has_adorn_opaque) || inspect_scene || run_ao))
                    .then_some(&target.hdr_view),
                ops: wgpu::Operations {
                    load: if first { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load },
                    // Once resolved for good, nobody reads the samples
                    // (SSAO draws over them after the first pass).
                    store: if samples > 1 && last && !(first && run_ao) {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: if layered && !first {
                    if fx_depth_copy && self.effects.is_some() {
                        // Never fall back to `water_depth` here: `effects`
                        // binds `water_depth` as a sampled texture when
                        // `fx_depth_copy` is active, so binding it as a
                        // writable depth attachment would violate wgpu/GLES.
                        gl_layer_depth.unwrap_or(&target.depth)
                    } else {
                        water_depth.unwrap_or(&target.depth)
                    }
                } else if inline_fx {
                    water_depth.unwrap_or(&target.depth)
                } else {
                    &target.depth
                },
                depth_ops: (first || fx_depth_copy || self.effects.is_none()).then_some(wgpu::Operations {
                    load: if first { wgpu::LoadOp::Clear(0.0) } else { wgpu::LoadOp::Load },
                    // The world GUI always tests against target.depth.
                    store: if inline_fx { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: crate::gpu_timing::pass("gpu: scene").as_ref().map(|t| t.render()),
            occlusion_query_set: None,
            multiview_mask: None,
        })
        .forget_lifetime()
    }

    /// The bindings every scene pass starts from, or goes back to after
    /// something bound its own.
    pub(super) fn rebind(&self, pass: &mut wgpu::RenderPass) {
        self.brush.unbind();
        pass.set_bind_group(0, &self.renderer.globals_bg, &[]);
        pass.set_bind_group(2, &self.target.glass_bg, &[]);
        if let Some(bg) = self.probe_bg.as_ref() {
            pass.set_bind_group(3, bg, &[]);
        }
    }

    /// The game's shader a run is drawn with, once it's compiled (the
    /// pixel probe's bindings take its place while one is recording).
    fn own_shader(&self, key: (usize, usize), blend: bool) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        let place = key_shader(key.1);
        if place == 0 || self.renderer.pixel_probe.shader_probe_active() {
            return None;
        }
        let two_sided = key.0 >= BUILTIN_MESHES && self.renderer.meshes.get(key.0).is_none_or(|m| m.cull != Some(true));
        self.renderer.shaders.main(place, two_sided, blend)
    }

    /// Which `opaque_low` to use, if the profile has parts drawn by it.
    fn low_shadowed(&self) -> Option<usize> {
        let &Shown { frame, ref globals, .. } = self.shown;
        (crate::quality::use_low_detail_path(frame.quality, globals.perf[0]) && self.viewport.has_opaque_low())
            .then(|| usize::from(frame.quality.map_or(frame.shadows, |profile| profile.shadow_tile_divisor() != 0)))
    }

    /// The first pass: all that is solid and, unless they have a pass of
    /// their own, what is see-through.
    fn solid(&self, ground: &mut Ground, encoder: &mut wgpu::CommandEncoder) {
        let &Scene { renderer, target, split, .. } = self;
        let frame = self.shown.frame;
        let mut pass = self.begin(encoder, "viewport", true, !split);
        let pass = &mut pass;
        self.rebind(pass);
        pass.set_bind_group(1, &renderer.textures[0], &[]);
        if frame.wireframe {
            if frame.sky {
                self.sky(pass);
            }
            self.wireframe(pass);
            return;
        }
        self.see_ground(ground);
        // (Low profiles' parts use vs_part_opaque_low; water may discard;
        // skipped on tile-based GPUs and OpenGL via caps.use_depth_prepass.)
        static NO_DEPTH_PREPASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if self.low_shadowed().is_none()
            && renderer.caps.use_depth_prepass()
            && !*NO_DEPTH_PREPASS.get_or_init(|| std::env::var_os("RENGE_NO_DEPTH_PREPASS").is_some())
        {
            self.depth_first(pass, ground);
        }
        self.parts(pass);
        self.ground(pass, ground);
        if frame.sky {
            self.sky(pass);
            self.brush.unbind();
        }
        self.cutout_depth(pass);
        self.surface_decals(pass);
        if !split {
            if let Some((adorn, prep)) = self.adorn {
                if prep.has_opaque() {
                    adorn.record_opaque(pass, prep);
                    self.brush.unbind();
                    pass.set_bind_group(0, &renderer.globals_bg, &[]);
                    pass.set_bind_group(1, &renderer.textures[0], &[]);
                    pass.set_bind_group(2, &target.glass_bg, &[]);
                    if let Some(bg) = self.probe_bg.as_ref() {
                        pass.set_bind_group(3, bg, &[]);
                    }
                }
            }
            self.see_through(pass);
            self.lines(pass);
        }
    }

    fn sky(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, target, viewport, .. } = self;
        let &Shown { device, frame, samples, .. } = self.shown;
            pass.set_bind_group(0, &renderer.globals_bg, &[]);
            pass.set_bind_group(1, renderer.sun_tex_bg.as_ref().unwrap_or(&renderer.textures[0]), &[]);
            pass.set_bind_group(2, &target.glass_bg, &[]);
            pass.set_pipeline(&viewport.sky);
            pass.draw(0..3, 0..1);
            if let Some(c) = renderer.clouds[sample_slot(samples)].as_ref().filter(|_| frame.clouds.is_some()) {
                let globals_bg = renderer.sky_globals.as_ref().map_or(&renderer.globals_bg, |(_, bg)| bg);
                c.draw_over_sky(device, pass, globals_bg);
                pass.set_bind_group(0, &renderer.globals_bg, &[]);
                pass.set_bind_group(2, &target.glass_bg, &[]);
                if let Some(bg) = self.probe_bg.as_ref() {
                    pass.set_bind_group(3, bg, &[]);
                }
            }
            pass.set_bind_group(1, &renderer.textures[0], &[]);
    }

    pub(super) fn lines(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, .. } = self;
        let frame = self.shown.frame;
        if !frame.lines.is_empty() {
            pass.set_bind_group(0, &renderer.globals_bg, &[]);
            pass.set_bind_group(1, &renderer.textures[0], &[]);
            pass.set_pipeline(&viewport.lines);
            pass.set_vertex_buffer(0, renderer.line_buf.slice(..));
            pass.draw(0..frame.lines.len() as u32, 0..1);
            self.brush.unbind();
        }
    }

    /// Pre-cull visible solid terrain chunks ONCE via 4×4×4 super-cells +
    /// occlusion so both the desktop depth prepass and the main pass share
    /// the exact same culled list with zero per-frame allocations.
    fn see_ground(&self, ground: &mut Ground) {
        let renderer = self.renderer;
        let &Shown { cam, ref planes, draw_distance, .. } = self.shown;
        ground.terrain.clear();
        if !renderer.terrain_chunks.is_empty()
            || !renderer.terrain_lod_chunks.is_empty()
            || !renderer.terrain_distant_chunks.is_empty()
        {
            let out = &mut ground.terrain;
            let occ = &renderer.occlusion;
            let mut push_terrain = |_: u32, c: &SolidTerrainChunk| {
                let dist = box_distance(cam, c.lo, c.hi);
                if dist <= draw_distance && !occ.is_occluded(c.lo, c.hi) {
                    out.push((dist, c.alloc.slab_id, c.alloc.start_vert, c.alloc.count_verts));
                }
            };
            renderer.terrain_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut push_terrain);
            renderer.terrain_lod_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut push_terrain);
            renderer.terrain_distant_chunks.for_each_visible(planes, cam, Vec3::ZERO, Some(draw_distance), &mut push_terrain);
        }

    }

    /// Every opaque part and solid terrain chunk's depth first
    /// (see ViewportPipelines::depth_prepass / terrain_depth), so the
    /// shading after runs about once per covered sample instead of once
    /// per layer drawn.
    fn depth_first(&self, pass: &mut wgpu::RenderPass, ground: &mut Ground) {
        let &Scene { renderer, viewport, .. } = self;
        let device = self.shown.device;
        let Listed { static_ranges, opaque_runs, scratch, .. } = self.listed;
        let raw = &scratch.raw;
        let mut bound = PipelineBinder::new();
        let water = |inst: &[InstanceRaw]| inst.iter().any(|p| (p.extra[0] as u32 & 7) == 5);
        self.brush.unbind();
        pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
        for r in static_ranges.iter().filter(|r| r.0 == Pass::Opaque) {
            if !water(&renderer.st.raw[r.2 as usize..r.3 as usize]) {
                bound.bind(viewport.depth_prepass(device, usize::from(!renderer.culls_back(r.1 .0))), |p| pass.set_pipeline(p));
                self.brush.draw_uncounted(pass, r.1, r.2..r.3, r.4);
            }
        }
        pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
        for r in opaque_runs {
            // (a game's shader puts its points where it likes)
            if key_shader(r.0 .1) == 0 && !water(&raw[r.1 as usize..r.2 as usize]) {
                bound.bind(viewport.depth_prepass(device, usize::from(!renderer.culls_back(r.0 .0))), |p| pass.set_pipeline(p));
                self.brush.draw_moving_uncounted(pass, r.0, r.1..r.2);
            }
        }
        if !ground.terrain.is_empty() {
            // Group by slab_id (front-to-back within each slab): 1 vertex
            // buffer bind per slab for the entire terrain depth prepass.
            ground.terrain.sort_unstable_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.total_cmp(&b.0)));
            bound.bind(viewport.terrain_depth(device), |p| pass.set_pipeline(p));
            let mut last_slab: Option<u32> = None;
            for &(_, slab_id, start, count) in &ground.terrain {
                if last_slab != Some(slab_id) {
                    let Some(buf) = renderer.terrain_solid_pool.buffer(slab_id) else {
                        continue;
                    };
                    pass.set_vertex_buffer(0, buf.slice(..));
                    last_slab = Some(slab_id);
                }
                pass.draw(start..start + count, 0..1);
            }
        }
    }

    /// The opaque parts.
    fn parts(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, .. } = self;
        let &Shown { device, frame, ref globals, .. } = self.shown;
        let Listed { static_ranges, opaque_runs, scratch, .. } = self.listed;
        let raw = &scratch.raw;
        let low_opaque_shadowed = self.low_shadowed();
        // Loaded meshes are two-sided unless mesh_cull_slot culls them
        // (file meshes, unless a MeshPart is DoubleSided).
        static NO_PLAIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let no_debug_view = (viewport.plain_spec_enabled || viewport.opaque_plain.is_some()) && frame.globals.sky_rot[2] <= 0.5 && !*NO_PLAIN.get_or_init(|| std::env::var_os("RENGE_NO_PLAIN_PIPELINE").is_some());
        let plain_spec = if no_debug_view { viewport.plain_for(device, spec_mask(globals)) } else { None };
        let opaque_pipe = |key: (usize, usize), instances: &[InstanceRaw]| {
            let culls_back = renderer.culls_back(key.0);
            if let Some(shadowed) = low_opaque_shadowed.filter(|_| {
                instances.iter().all(|part| (part.extra[0] as u32 & 7) < 3 && part.extra[2] == 0.0)
            }) {
                if let Some(p) = viewport.opaque_low(device, shadowed, usize::from(!culls_back)) {
                    return p;
                }
            }
            // (texture mode 0 and no glass, water or ForceField kind:
            // the paths opaque_plain leaves out)
            if no_debug_view && instances.iter().all(|part| {
                let kind = part.extra[0] as u32 & 7;
                part.extra[3] == 0.0 && kind != 3 && kind != 5 && kind != 6
            }) {
                if let Some(p) = &plain_spec {
                    return &p[usize::from(!culls_back)];
                }
                if let Some(p) = &viewport.opaque_plain {
                    return &p[usize::from(!culls_back)];
                }
            }
            if culls_back {
                viewport.opaque(device)
            } else {
                viewport.opaque_two_sided(device)
            }
        };

        let mut bound = PipelineBinder::new();
        self.brush.unbind();
        pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
        for r in static_ranges.iter().filter(|r| r.0 == Pass::Opaque) {
            bound.bind(opaque_pipe(r.1, &renderer.st.raw[r.2 as usize..r.3 as usize]), |p| pass.set_pipeline(p));
            self.brush.draw(pass, r.1, r.2..r.3, r.4);
        }
        pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
        for r in opaque_runs {
            if let Some((pipe, group)) = self.own_shader(r.0, false) {
                pass.set_pipeline(&pipe);
                pass.set_bind_group(3, &group, &[]);
                bound = PipelineBinder::new();
            } else {
                bound.bind(opaque_pipe(r.0, &raw[r.1 as usize..r.2 as usize]), |p| pass.set_pipeline(p));
            }
            self.brush.draw_moving(pass, r.0, r.1..r.2);
        }
    }

    /// Terrain chunks (front-to-back for early-Z) and decoration grass in view.
    fn ground(&self, pass: &mut wgpu::RenderPass, ground: &mut Ground) {
        let &Scene { renderer, viewport, .. } = self;
        let &Shown { device, frame, ref globals, cam, ref planes, draw_distance, grass_radius_scale, .. } = self.shown;
        if !ground.terrain.is_empty() || !renderer.terrain_grass.is_empty() {
            let use_low = crate::quality::use_low_detail_path(frame.quality, globals.perf[0]);
            pass.set_bind_group(1, &renderer.terrain_bg, &[]);
            if !ground.terrain.is_empty() {
                let terrain = if use_low {
                    viewport.terrain_low(device).unwrap_or_else(|| viewport.terrain(device))
                } else {
                    viewport.terrain(device)
                };
                pass.set_pipeline(terrain);
                ground.terrain.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut last_slab: Option<u32> = None;
                for &(_, slab_id, start, count) in &ground.terrain {
                    if last_slab != Some(slab_id) {
                        let Some(buf) = renderer.terrain_solid_pool.buffer(slab_id) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, buf.slice(..));
                        last_slab = Some(slab_id);
                    }
                    renge_core::bench::perf::draw(renge_core::bench::perf::SCENE, 1, (count / 3) as u64);
                    draw_top::add(0, usize::MAX, (count / 3) as u64, 1);
                    pass.draw(start..start + count, 0..1);
                }
            }
            if !renderer.terrain_grass.is_empty() {
                let grass_pipe = if use_low {
                    viewport.grass_low(device).unwrap_or_else(|| viewport.grass(device))
                } else {
                    viewport.grass(device)
                };
                pass.set_pipeline(grass_pipe);
                let camera = Vec3::new(frame.globals.cam_pos[0], frame.globals.cam_pos[1], frame.globals.cam_pos[2]);
                let grass_max_r = renge_core::mech::GRASS_RADIUS * grass_radius_scale;
                let max_d = draw_distance.min(grass_max_r);
                ground.grass.clear();
                {
                    let out = &mut ground.grass;
                    let occ = &renderer.occlusion;
                    renderer.terrain_grass.for_each_visible(planes, cam, Vec3::ZERO, Some(max_d), |idx, c| {
                        let dist = box_distance(cam, c.lo, c.hi);
                        if dist <= draw_distance && dist < grass_max_r && !occ.is_occluded(c.lo, c.hi) {
                            out.push((dist, idx));
                        }
                    });
                    out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                }
                let mut last_slab: Option<u32> = None;
                for &(_, chunk_idx) in &ground.grass {
                    let c = renderer.terrain_grass.get_idx(chunk_idx);
                    if c.grass_ranges.is_empty() {
                        if last_slab != Some(c.alloc.slab_id) {
                            let Some(buf) = renderer.terrain_grass_pool.buffer(c.alloc.slab_id) else {
                                continue;
                            };
                            pass.set_vertex_buffer(0, buf.slice(..));
                            last_slab = Some(c.alloc.slab_id);
                        }
                        renge_core::bench::perf::draw(renge_core::bench::perf::SCENE, 1, (c.alloc.count_verts / 3) as u64);
                        draw_top::add(0, usize::MAX, (c.alloc.count_verts / 3) as u64, 1);
                        pass.draw(c.alloc.start_vert..c.alloc.start_vert + c.alloc.count_verts, 0..1);
                    } else {
                        for range in &c.grass_ranges {
                            if !box_visible_rel(planes, cam, range.lo, range.hi) {
                                continue;
                            }
                            let count = range.count_scaled(camera, grass_radius_scale);
                            if count == 0 {
                                continue;
                            }
                            if last_slab != Some(c.alloc.slab_id) {
                                let Some(buf) = renderer.terrain_grass_pool.buffer(c.alloc.slab_id) else {
                                    break;
                                };
                                pass.set_vertex_buffer(0, buf.slice(..));
                                last_slab = Some(c.alloc.slab_id);
                            }
                            renge_core::bench::perf::draw(renge_core::bench::perf::SCENE, 1, (count / 3) as u64);
                            draw_top::add(0, usize::MAX, (count / 3) as u64, 1);
                            let start = c.alloc.start_vert + range.start;
                            pass.draw(start..start + count, 0..1);
                        }
                    }
                }
            }
            pass.set_bind_group(1, &renderer.textures[0], &[]);
            self.brush.unbind();
        }
    }

    /// Opaque authored decal texels and opaque cutout SurfaceAppearance
    /// texels (>= 0.5) contribute scene depth while blending fractional
    /// edges directly in the sqrt-encoded scene target.
    fn cutout_depth(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, has_cutout, .. } = self;
        let device = self.shown.device;
        let Listed { static_ranges, cutout_runs, .. } = self.listed;
        if has_cutout {
            pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
            for r in static_ranges.iter().filter(|r| r.0 == Pass::Cutout) {
                pass.set_pipeline(if renderer.culls_back(r.1 .0) {
                    viewport.decal_depth_culled(device)
                } else {
                    viewport.decal_depth(device)
                });
                self.brush.draw_uncounted(pass, r.1, r.2..r.3, r.4);
            }
            pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
            for r in cutout_runs {
                pass.set_pipeline(if renderer.culls_back(r.0 .0) {
                    viewport.decal_depth_culled(device)
                } else {
                    viewport.decal_depth(device)
                });
                self.brush.draw_moving_uncounted(pass, r.0, r.1..r.2);
            }
        }
    }

    fn surface_decals(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, target, has_cutout, .. } = self;
        let &Shown { device, frame, ref globals, .. } = self.shown;
        let Listed { static_ranges, surface_decal_runs, cutout_runs, .. } = self.listed;
        if !surface_decal_runs.is_empty() {
            // A Decal / Texture on a solid host is lit as the face under it is
            // drawn (opaque_pipe): with opaque_low's light at a low profile,
            // else with fs_part_enc's.
            let surface_decal_pipe = crate::quality::use_low_detail_path(frame.quality, globals.perf[0])
                .then(|| usize::from(frame.quality.map_or(frame.shadows, |profile| profile.shadow_tile_divisor() != 0)))
                .and_then(|shadowed| viewport.decal_low(device, shadowed))
                .unwrap_or_else(|| viewport.decal_color(device));
            self.brush.unbind();
            pass.set_pipeline(surface_decal_pipe);
            pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
            for r in surface_decal_runs {
                self.brush.draw_moving(pass, r.0, r.1..r.2);
            }
            pass.set_bind_group(1, &renderer.textures[0], &[]);
            self.brush.unbind();
        }
        if has_cutout {
            // Opaque SurfaceAppearance AlphaMode=Transparency (Cutout) parts:
            // opaque texels (>= 0.5) wrote scene depth in decal_depth; color
            // blends in Studio's sqrt-encoded scene (before split water/glass
            // copy so foliage shows through glass and water).
            self.brush.unbind();
            pass.set_bind_group(2, &target.glass_bg, &[]);
            pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
            for r in static_ranges.iter().filter(|r| r.0 == Pass::Cutout) {
                pass.set_pipeline(if renderer.culls_back(r.1 .0) {
                    viewport.transparent_culled(device)
                } else {
                    viewport.transparent(device)
                });
                self.brush.draw(pass, r.1, r.2..r.3, r.4);
            }
            pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
            for r in cutout_runs {
                pass.set_pipeline(if renderer.culls_back(r.0 .0) {
                    viewport.transparent_culled(device)
                } else {
                    viewport.transparent(device)
                });
                self.brush.draw_moving(pass, r.0, r.1..r.2);
            }
            pass.set_bind_group(1, &renderer.textures[0], &[]);
            self.brush.unbind();
        }
    }

    /// Everything see-through but water and what glass.rs already drew, back
    /// to front, with the effects and adornments between.
    pub(super) fn see_through(&self, pass: &mut wgpu::RenderPass) {
        let &Scene { renderer, viewport, target, has_static_decals, has_adorn_blend, layered, .. } = self;
        let device = self.shown.device;
        let Listed { static_ranges, decal_runs, blend_runs, glass_end, scratch, .. } = self.listed;
        let (glass_end, raw) = (*glass_end, &scratch.raw);
        if !has_static_decals
            && decal_runs.is_empty()
            && blend_runs.is_empty()
            && self.effects.is_none()
            && !has_adorn_blend
        {
            return;
        }
        self.brush.unbind();
        pass.set_bind_group(2, &target.glass_bg, &[]);
        if has_static_decals || !decal_runs.is_empty() {
            pass.set_pipeline(viewport.transparent(device));
            if has_static_decals {
                pass.set_vertex_buffer(1, renderer.static_buf.slice(..));
                for r in static_ranges.iter().filter(|r| r.0 == Pass::Decal) {
                    self.brush.draw(pass, r.1, r.2..r.3, r.4);
                }
            }
            if !decal_runs.is_empty() {
                pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
                for r in decal_runs {
                    self.brush.draw_moving(pass, r.0, r.1..r.2);
                }
            }
        }
        let mut slots = self.effects.into_iter().flat_map(|(fx, _)| fx.scene_slots()).peekable();
        let mut first = 0;
        let mut draw_fx = |pass: &mut wgpu::RenderPass, at: u32| {
            let mut end = first;
            while slots.next_if(|&slot| slot <= at).is_some() {
                end += 1;
            }
            if end != first {
                let (fx, up) = self.effects.unwrap();
                fx.record_scene(pass, up, first..end);
                first = end;
                self.rebind(pass);
            }
            slots.peek().copied().unwrap_or(u32::MAX)
        };
        let mut adorn_slots = self.adorn
            .into_iter()
            .flat_map(|(_, prep)| prep.blend_slots())
            .peekable();
        let mut adorn_first = 0;
        let mut draw_adorn_blend = |pass: &mut wgpu::RenderPass, at: u32| {
            let mut end = adorn_first;
            while adorn_slots.next_if(|&slot| slot <= at).is_some() {
                end += 1;
            }
            if end != adorn_first {
                let (adorn, prep) = self.adorn.unwrap();
                adorn.record_blend(pass, prep, adorn_first..end);
                adorn_first = end;
                self.rebind(pass);
                if !blend_runs.is_empty() {
                    pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
                }
            }
            adorn_slots.peek().copied().unwrap_or(u32::MAX)
        };
        if !blend_runs.is_empty() {
            pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
        }
        for r in blend_runs {
            if layered && r.1 < glass_end {
                continue; // Already composited with depth writes in the refractor pass.
            }
            // A same-mesh instanced run may straddle self.effects and/or translucent adornments.
            let mut start = r.1;
            while start < r.2 {
                let next_fx = draw_fx(pass, start);
                let next_adorn = draw_adorn_blend(pass, start);
                let end = next_fx.min(next_adorn).min(r.2);
                if let Some((pipe, group)) = self.own_shader(r.0, true) {
                    pass.set_pipeline(&pipe);
                    pass.set_bind_group(3, &group, &[]);
                    self.brush.draw_moving(pass, r.0, start..end);
                    start = end;
                    continue;
                }
                pass.set_pipeline(if r.1 < glass_end {
                    if renderer.culls_back(r.0 .0) { viewport.glass_culled(device) } else { viewport.glass(device) }
                } else if raw[start as usize].extra[3] == DECAL_TEX_MODE {
                    viewport.decal_color(device)
                } else if renderer.culls_back(r.0 .0) {
                    viewport.transparent_culled(device)
                } else {
                    viewport.transparent(device)
                });
                self.brush.draw_moving(pass, r.0, start..end);
                start = end;
            }
        }
        draw_fx(pass, u32::MAX);
        draw_adorn_blend(pass, u32::MAX);
    }
}
