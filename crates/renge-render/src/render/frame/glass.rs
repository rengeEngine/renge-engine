//! Water and glass, which bend the picture behind them, and the pass of what
//! is see-through over them.

use super::*;
use super::scene::Scene;

impl Scene<'_> {
    /// Opaque depth-tested 3D adornments draw after SSAO and before
    /// refraction snapshot / glass / water / translucent passes, writing
    /// scene depth so back-wall SelectionBoxes refract through Glass and
    /// sit behind foreground decals while foreground SelectionBoxes
    /// occlude Glass and background decals.
    pub(super) fn opaque_adorns(&self, encoder: &mut wgpu::CommandEncoder) {
        let &Scene { target, snapshot, inspect_scene, .. } = self;
        let samples = self.shown.samples;
        if let Some((adorn, prep)) = self.adorn {
            if prep.has_opaque() {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("adorn3d scene opaque"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.msaa,
                        depth_slice: None,
                        resolve_target: (samples > 1 && (snapshot || inspect_scene))
                            .then_some(&target.hdr_view),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &target.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: crate::gpu_timing::pass("gpu: adorns").as_ref().map(|t| t.render()),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                adorn.record_opaque(&mut pass, prep);
            }
        }
    }

    pub(super) fn water_and_glass(&self, encoder: &mut wgpu::CommandEncoder) {
        let &Scene {
            renderer, target, viewport, normal_viewport, snapshot, has_water, has_chunk_water, refract_glass,
            layered, resolve_glass, same_depth, water_depth, gl_layer_depth, ..
        } = self;
        let &Shown { device, queue, frame, water_travel, .. } = self.shown;
        let Listed { water_runs, blend_runs, glass_end, scratch, .. } = self.listed;
        let glass_end = *glass_end;
        let _scope = renge_core::bench::scope("r_water_glass_encode");
        // A separate immutable snapshot prevents sampling an active depth attachment.
        if resolve_glass && !(same_depth && target.depth_history.glass) {
            if let Some(ssao) = target.ssao(device, normal_viewport) {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("glass depth snapshot"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target.glass_depth,
                        depth_slice: None, resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None, timestamp_writes: crate::gpu_timing::pass("gpu: glass depth").as_ref().map(|t| t.render()), occlusion_query_set: None, multiview_mask: None,
                });
                pass.set_pipeline(normal_viewport.glass_resolve(device));
                pass.set_bind_group(0, &renderer.globals_bg, &[]);
                pass.set_bind_group(1, &ssao.bgs[0], &[]);
                pass.draw(0..3, 0..1);
            }
        }
        if snapshot {
            encoder.copy_texture_to_texture(
                target.hdr.as_image_copy(),
                target.scene_copy.as_image_copy(),
                wgpu::Extent3d {
                    width: target.size[0],
                    height: target.size[1],
                    depth_or_array_layers: 1,
                },
            );
            crate::gpu_timing::mark(encoder, "gpu: split scene copy");
        }
        // The closest water or glass surface clips both later layers
        // and self.effects. A single pane needs no depth prepass without FX.
        if layered {
            if let Some(wd) = water_depth {
                // Opaque depth stays immutable for reflection rays, SSAO,
                // world GUI, and the next frame's static-depth reuse.
                encoder.copy_texture_to_texture(
                    target.depth.texture().as_image_copy(),
                    wd.texture().as_image_copy(),
                    target.depth.texture().size(),
                );
            }
        }
        let glass_depth = (layered || self.effects.is_some()) && refract_glass;
        if let Some(wd) = (has_water || glass_depth).then_some(water_depth).flatten() {
            if has_water {
                let u = normal_viewport.water.uniforms(&frame.water, target.size, water_travel, renderer.terrain_water_color_refl());
                queue.write_buffer(&normal_viewport.water.buf, 0, bytemuck::bytes_of(&u));
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water and glass depth"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: wd,
                    depth_ops: Some(wgpu::Operations {
                        load: if layered { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(0.0) },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: crate::gpu_timing::pass("gpu: water and glass depth").as_ref().map(|t| t.render()),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &renderer.globals_bg, &[]);
            if has_water {
                pass.set_pipeline(viewport.water_pipeline(device));
                pass.set_bind_group(2, &target.water_bg, &[]);
            }
            if let Some(bg) = self.probe_bg.as_ref() {
                pass.set_bind_group(3, bg, &[]);
            }
            self.brush.unbind();
            if !water_runs.is_empty() {
                pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
                for r in water_runs {
                    self.brush.draw_moving(&mut pass, r.0, r.1..r.2);
                }
            }
            if has_chunk_water {
                pass.set_pipeline(viewport.water_terrain_pipeline(device));
                pass.set_bind_group(1, &renderer.textures[0], &[]);
                let mut last_slab: Option<u32> = None;
                for &(_, slab_id, start, count) in &scratch.visible_water_chunks {
                    if last_slab != Some(slab_id) {
                        let Some(buf) = renderer.terrain_water_pool.buffer(slab_id) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, buf.slice(..));
                        last_slab = Some(slab_id);
                    }
                    renge_core::bench::perf::draw(
                        renge_core::bench::perf::SCENE,
                        1,
                        (count / 3) as u64,
                    );
                    draw_top::add(0, usize::MAX, (count / 3) as u64, 1);
                    pass.draw(start..start + count, 0..1);
                    self.brush.count();
                }
            }
            if glass_depth {
                self.brush.unbind();
                pass.set_bind_group(2, &target.glass_bg, &[]);
                pass.set_vertex_buffer(1, renderer.instance_buf.slice(..));
                for r in blend_runs.iter().take_while(|r| r.1 < glass_end) {
                    let cull = renderer.culls_back(r.0 .0);
                    pass.set_pipeline(if layered {
                        viewport.layered_glass(device, cull)
                    } else {
                        viewport.depth_prepass(device, usize::from(!cull))
                    });
                    self.brush.draw_moving(&mut pass, r.0, r.1..r.2);
                }
            }
        }
        if has_water {
            crate::gpu_timing::mark(encoder, "gpu: terrain water");
        }
        if let (Some(attachment), Some(wd)) = (gl_layer_depth, water_depth) {
            encoder.copy_texture_to_texture(
                wd.texture().as_image_copy(),
                attachment.texture().as_image_copy(),
                attachment.texture().size(),
            );
        }
    }

    /// The last pass over the scene.
    pub(super) fn rest(&self, encoder: &mut wgpu::CommandEncoder) {
        let &Scene { renderer, target, has_chunk_water, .. } = self;
        let frame = self.shown.frame;
        {
            let _scope = renge_core::bench::scope("r_see_through_encode");
            let mut pass = self.begin(encoder, "see-through", false, true);
            let pass = &mut pass;
            self.brush.unbind();
            pass.set_bind_group(0, &renderer.globals_bg, &[]);
            if let Some(bg) = self.probe_bg.as_ref() {
                pass.set_bind_group(3, bg, &[]);
            }
            if frame.wireframe {
                if let Some((fx, up)) = self.effects {
                    fx.record_scene(pass, up, 0..fx.scene_slots().count());
                }
                if let Some((adorn, prep)) = self.adorn {
                    if prep.has_blend() {
                        adorn.record_blend(pass, prep, 0..prep.blend_slots().count());
                    }
                }
            } else {
                self.see_through(pass);
                self.lines(pass);
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: water, glass, split see-through");
        let (water_seen, water_runs, has_glass) = (self.listed.water_seen, &self.listed.water_runs, self.listed.glass_count > 0);
        if renderer.pixel_probe.is_recording() {
            renderer.pixel_probe.tap_tex(
                encoder,
                crate::pixel_probe::TAP_SPLIT,
                &target.hdr,
                target.size,
                crate::pixel_probe::TapFormat::SceneRgb10a2,
                format!(
                    "water={}, glass={}",
                    water_seen || !water_runs.is_empty() || has_chunk_water,
                    has_glass
                ),
            );
            renderer.pixel_probe.copy_shader_probe(encoder);
        }
    }
}
