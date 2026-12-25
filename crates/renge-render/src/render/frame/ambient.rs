//! Ambient occlusion: darkens the corners of what is solid. Runs before water,
//! glass, see-through things and effects, so the depth behind them never
//! bleeds dark onto them.

use super::*;
use super::scene::Scene;

impl Scene<'_> {
    pub(super) fn ambient(&self, encoder: &mut wgpu::CommandEncoder) {
        let &Scene { renderer, target, normal_viewport, snapshot, has_adorn_opaque, inspect_scene, split, .. } = self;
        let &Shown { device, samples, .. } = self.shown;
        let _scope = renge_core::bench::scope("r_ssao_encode");
        let reuse_ao = self.same_depth && target.depth_history.ao;
        if let Some(ssao) = self.ssao_target {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ssao depth"),
                    color_attachments: &[
                        Some(wgpu::RenderPassColorAttachment {
                            view: &ssao.depth_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                        }),
                        Some(wgpu::RenderPassColorAttachment {
                            view: &ssao.scene_half_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                        }),
                    ],
                    depth_stencil_attachment: None,
                    timestamp_writes: crate::gpu_timing::pass("gpu: ssao").as_ref().map(|t| t.render()),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(normal_viewport.ssao_down(device));
                pass.set_bind_group(0, &renderer.globals_bg, &[]);
                pass.set_bind_group(1, &ssao.bgs[0], &[]);
                pass.draw(0..3, 0..1);
            }
            let apply_pipe = if samples > 1 {
                normal_viewport.ssao_apply_msaa(device)
            } else {
                normal_viewport.ssao_apply(device)
            };
            let apply_view = if samples > 1 { &target.msaa } else { &target.hdr_view };
            let apply_resolve = (samples > 1 && (!split || (snapshot && !has_adorn_opaque) || inspect_scene))
                .then_some(&target.hdr_view);

            let steps: [(&str, &wgpu::RenderPipeline, usize, &wgpu::TextureView, Option<&wgpu::TextureView>, bool); 4] = [
                ("ssao", normal_viewport.ssao_main(device), 1, &ssao.views[0], None, true),
                ("ssao blur across", normal_viewport.ssao_blur_x(device), 2, &ssao.views[1], None, true),
                ("ssao blur down", normal_viewport.ssao_blur_y(device), 3, &ssao.views[0], None, true),
                ("ssao apply", apply_pipe, 4, apply_view, apply_resolve, false),
            ];
            for (label, pipeline, bg, view, resolve_target, clear) in steps.into_iter().skip(if reuse_ao { 3 } else { 0 }) {
                if label == "ssao apply" && (env_terrain_capture_no_ao() || env_terrain_capture_id()) { continue; }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target,
                        ops: wgpu::Operations {
                            load: if clear { wgpu::LoadOp::Clear(wgpu::Color::WHITE) } else { wgpu::LoadOp::Load },
                            store: if resolve_target.is_some() && !split { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: crate::gpu_timing::pass("gpu: ssao").as_ref().map(|t| t.render()),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &renderer.globals_bg, &[]);
                pass.set_bind_group(1, &ssao.bgs[bg], &[]);
                pass.draw(0..3, 0..1);
            }
            if renderer.pixel_probe.is_recording() {
                renderer.pixel_probe.tap_tex(
                    encoder,
                    crate::pixel_probe::TAP_SSAO,
                    &target.hdr,
                    target.size,
                    crate::pixel_probe::TapFormat::SceneRgb10a2,
                    String::new(),
                );
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: ssao");
    }
}
