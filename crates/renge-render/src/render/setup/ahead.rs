//! Makes the picture's pipelines before the first frame needs them.

use super::*;

impl Renderer {
    /// On a backend that already starts at one sample (OpenGL) the prebuilt
    /// set is the viewport's own: compiling it on a second thread holds the
    /// shared GL context, and wgpu-hal's context lock gives up after 1 s
    /// ("Could not lock adapter context").
    pub(super) fn build_pipelines_ahead(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let start = startup_samples(&self.caps);
        if !crate::gpu_caps::single_context_backend(device)
            && !self.tight
            && !crate::gpu_health::oom_seen()
            && start != 1
            && std::env::var_os("RENGE_NO_PIPELINE_PREBUILD").is_none()
        {
            // Hand the base `Arc<ViewportPipelines>` sets to Main immediately
            // after `ViewportPipelines::new` (fast shader-module + layout init)
            // so frame 1 never blocks on 40+ lazy pipeline compiles, then
            // asynchronously warm the lazy `OnceLock` pipelines after a brief
            // grace period so egui's font atlas and initial viewport targets
            // allocate cleanly without driver-lock or VRAM contention.
            // Only prebuild guaranteed sample counts (`start` and `1`):
            // `Rgb10a2Unorm` is only guaranteed to support 1x and 4x MSAA.
            let mut plan: Vec<(u32, std::sync::mpsc::Sender<Arc<ViewportPipelines>>)> = Vec::with_capacity(2);
            let mut receivers: Vec<(usize, std::sync::mpsc::Receiver<Arc<ViewportPipelines>>)> = Vec::with_capacity(2);
            for samples in [start, 1] {
                let (tx, rx) = std::sync::mpsc::channel();
                plan.push((samples, tx));
                receivers.push((sample_slot(samples), rx));
            }
            let (device, queue) = (device.clone(), queue.clone());
            let (g, t, gl, tr, reduced, tight, clamp, storage_lights, full_mat) = (
                self.globals_layout.clone(),
                self.tex_layout.clone(),
                self.glass_layout.clone(),
                self.terrain_layout.clone(),
                self.reduced,
                self.tight,
                self.caps.depth_bias_clamp(),
                self.caps.storage_buffers(),
                full_mat_params(&self.caps),
            );
            let spawned = std::thread::Builder::new()
                .name("renge-pipelines".into())
                .stack_size(crate::SHADER_STACK_SIZE)
                .spawn(move || {
                    let mut to_warm: Vec<Arc<ViewportPipelines>> = Vec::with_capacity(plan.len());
                    for (idx, (samples, tx)) in plan.into_iter().enumerate() {
                        if idx > 0 && crate::gpu_health::oom_seen() {
                            break;
                        }
                        let Some(_gpu) = crate::render_thread::gpu_work() else { return };
                        let made = Arc::new(ViewportPipelines::new(
                            &device,
                            &queue,
                            &g,
                            &t,
                            &gl,
                            &tr,
                            samples,
                            reduced,
                            tight,
                            clamp,
                            storage_lights,
                            full_mat,
                            None,
                        ));
                        let _ = tx.send(Arc::clone(&made));
                        to_warm.push(made);
                    }
                    // Let Main finish frame 1 (egui font atlas + viewport targets)
                    // before warming unused lazy variants in the background.
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    for made in to_warm {
                        if crate::gpu_health::oom_seen() {
                            break;
                        }
                        let Some(_gpu) = crate::render_thread::gpu_work() else { return };
                        made.warm_all(&device);
                    }
                });
            if spawned.is_ok() {
                for (slot, rx) in receivers {
                    self.pipelines_pending[slot] = Some(rx);
                }
            }
        }
    }
}
