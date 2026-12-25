use super::*;

#[test]
fn downscale_mip_chain_skips_top_levels() {
    let base = vec![200u8; 64 * 64 * 4];
    let mips = renge_core::texture::mip_chain(64, 64, &base);
    let levels = mip_levels(64, 64);
    assert_eq!(levels, 7);
    let (w, h, l, slice) = downscale_mip_chain(64, 64, levels, &mips, 16);
    assert_eq!((w, h, l), (16, 16, 5));
    let expected: usize = (0..5).map(|i| ((16usize >> i).max(1)).pow(2) * 4).sum();
    assert_eq!(slice.len(), expected);
    // No-op when already within max_dim.
    let (w2, h2, l2, slice2) = downscale_mip_chain(64, 64, levels, &mips, 64);
    assert_eq!((w2, h2, l2, slice2.len()), (64, 64, 7, mips.len()));
}

#[test]
fn downscale_rgba_once_averages_to_max_dim() {
    let base = vec![100u8; 32 * 16 * 4];
    let (w, h, out) = downscale_rgba_once(32, 16, &base, 8);
    assert_eq!((w, h), (8, 4));
    assert_eq!(out.len(), 8 * 4 * 4);
    assert!(out.iter().all(|&b| b == 100));
}

#[test]
fn gpu_mipgen_modes_and_npot_verify_on_device() {
    let inst = wgpu::Instance::default();
    let Some(adapter) = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions::default())).ok() else {
        return;
    };
    let limits = crate::gpu_caps::required_limits(&adapter.limits());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))
    .unwrap();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut mipgen = egui_wgpu::mipgen::MipGenerator::new(&device);

    let run_mip = |mipgen: &mut egui_wgpu::mipgen::MipGenerator,
                   w: u32,
                   h: u32,
                   layers: u32,
                   layer: u32,
                   format: wgpu::TextureFormat,
                   mode: egui_wgpu::mipgen::MipMode,
                   level0: &[u8],
                   read_mip: u32|
     -> Vec<u8> {
        let bpp = match format {
            wgpu::TextureFormat::Rg8Unorm => 2u32,
            _ => 4u32,
        };
        let levels = mip_levels(w, h);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mipgen test"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: layers },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            level0,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * bpp),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let rw = (w >> read_mip).max(1);
        let rh = (h >> read_mip).max(1);
        let padded_bpr = (rw * bpp).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mipgen readback"),
            size: u64::from(padded_bpr * rh),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("mipgen test") });
        mipgen.encode_layer(&device, &mut enc, &tex, layer, mode, None, None);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: read_mip,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(rh),
                },
            },
            wgpu::Extent3d { width: rw, height: rh, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let mut out = Vec::with_capacity((rw * rh * bpp) as usize);
        for y in 0..rh as usize {
            let row = y * padded_bpr as usize;
            out.extend_from_slice(&mapped[row..row + (rw * bpp) as usize]);
        }
        drop(mapped);
        buf.unmap();
        out
    };

    // 1. SrgbAlphaWeighted: linear light (black + white -> ~188 sRGB, not 128).
    let bw = [0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255];
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8UnormSrgb, egui_wgpu::mipgen::MipMode::SrgbAlphaWeighted, &bw, 1);
    assert!(m[0].abs_diff(188) <= 2, "expected linear-light sRGB ~188, got {m:?}");
    assert_eq!(m[3], 255);

    // 2. SrgbAlphaWeighted: cutout green next to [0,0,0,0] keeps pure green (no dark fringe).
    let cutout = [0, 255, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8UnormSrgb, egui_wgpu::mipgen::MipMode::SrgbAlphaWeighted, &cutout, 1);
    assert!(m[0] <= 1 && m[1] >= 254 && m[2] <= 1, "cutout RGB bled black: {m:?}");
    assert!(m[3].abs_diff(64) <= 1, "expected alpha ~64, got {m:?}");

    // 3. Srgb (TintMask): unweighted so untinted a=0 RGB contributes equally.
    let tint = [255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 255];
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8UnormSrgb, egui_wgpu::mipgen::MipMode::Srgb, &tint, 1);
    assert!(m[0].abs_diff(188) <= 2 && m[2].abs_diff(188) <= 2 && m[3].abs_diff(128) <= 1, "tint mask mip wrong: {m:?}");

    // 4. Linear (Rgba8Unorm & Rg8Unorm).
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, &bw, 1);
    assert!(m[0].abs_diff(128) <= 1 && m[1].abs_diff(128) <= 1 && m[2].abs_diff(128) <= 1 && m[3] == 255, "linear rgba8 wrong: {m:?}");
    let rg = [0, 255, 255, 0, 0, 255, 255, 0];
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rg8Unorm, egui_wgpu::mipgen::MipMode::Linear, &rg, 1);
    assert!(m[0].abs_diff(128) <= 1 && m[1].abs_diff(128) <= 1, "linear rg8 wrong: {m:?}");

    // 5. Squared on D2Array: verify both layer 0 and layer > 0, distinct layers
    // in the same multi-mip D2Array texture (no cross-layer or 2D-unit bleed),
    // and dynamic uniform buffer growth for layer >= 64.
    let sq = [0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255];
    let m0 = run_mip(&mut mipgen, 2, 2, 2, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Squared, &sq, 1);
    assert!(m0[0].abs_diff(180) <= 2 && m0[3].abs_diff(128) <= 1, "squared D2Array layer 0 mip wrong: {m0:?}");
    let m1 = run_mip(&mut mipgen, 2, 2, 2, 1, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Squared, &sq, 1);
    assert!(m1[0].abs_diff(180) <= 2 && m1[3].abs_diff(128) <= 1, "squared D2Array layer 1 mip wrong: {m1:?}");
    let m65 = run_mip(&mut mipgen, 2, 2, 68, 65, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Squared, &sq, 1);
    assert!(m65[0].abs_diff(180) <= 2 && m65[3].abs_diff(128) <= 1, "squared D2Array layer 65 mip wrong: {m65:?}");

    // Multi-layer 4x4 D2Array with distinct per-layer colors: mip 1 (2x2) and mip 2 (1x1)
    // must match each layer's own level-0 texels (and not layer 0 or a previously bound 2D texture).
    let array_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mipgen d2array multi-layer test"),
        size: wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 4 },
        mip_level_count: 3,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let layer_colors: [[u8; 4]; 4] = [
        [240, 20, 20, 255],
        [20, 220, 40, 200],
        [30, 50, 230, 150],
        [210, 180, 40, 100],
    ];
    for (layer, color) in layer_colors.iter().enumerate() {
        let level0: Vec<u8> = color.iter().copied().cycle().take(4 * 4 * 4).collect();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &array_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                aspect: wgpu::TextureAspect::All,
            },
            &level0,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * 4),
                rows_per_image: Some(4),
            },
            wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
        );
    }
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("mipgen d2array multi") });
    for layer in 0..4u32 {
        mipgen.encode_layer(&device, &mut enc, &array_tex, layer, egui_wgpu::mipgen::MipMode::Squared, None, None);
    }
    queue.submit([enc.finish()]);
    for (layer, expected) in layer_colors.iter().enumerate() {
        for read_mip in [1u32, 2u32] {
            let rw = 4 >> read_mip;
            let rh = 4 >> read_mip;
            let padded_bpr = 256u32;
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mipgen d2array readback"),
                size: u64::from(padded_bpr * rh),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &array_tex,
                    mip_level: read_mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_bpr),
                        rows_per_image: Some(rh),
                    },
                },
                wgpu::Extent3d { width: rw, height: rh, depth_or_array_layers: 1 },
            );
            queue.submit([enc.finish()]);
            let slice = buf.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().unwrap().unwrap();
            let mapped = slice.get_mapped_range().unwrap();
            for y in 0..rh as usize {
                let row = y * padded_bpr as usize;
                for x in 0..rw as usize {
                    let px = &mapped[row + x * 4..row + x * 4 + 4];
                    for c in 0..4 {
                        assert!(
                            px[c].abs_diff(expected[c]) <= 2,
                            "D2Array layer {layer} mip {read_mip} ({x},{y}) expected {expected:?}, got {px:?}"
                        );
                    }
                }
            }
            drop(mapped);
            buf.unmap();
        }
    }

    // 6. PremulSrgb (egui GUI): opaque B+W -> ~188; white + transparent -> [128,128,128,128].
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::PremulSrgb, &bw, 1);
    assert!(m[0].abs_diff(188) <= 2 && m[3] == 255, "premul opaque B+W wrong: {m:?}");
    let wt = [255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0];
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::PremulSrgb, &wt, 1);
    assert!(m.iter().all(|&v| v.abs_diff(128) <= 2), "premul white+transparent wrong: {m:?}");

    // 7. StraightSrgb (3D FX): straight green + transparent black keeps straight green.
    let m = run_mip(&mut mipgen, 2, 2, 1, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::StraightSrgb, &cutout, 1);
    assert!(m[0] <= 1 && m[1] >= 254 && m[2] <= 1 && m[3].abs_diff(64) <= 1, "straight FX mip wrong: {m:?}");

    // 8. NPOT 5x3: odd edge column (x=4) and row (y=2) must contribute to mip 1 (2x1).
    let mut npot = vec![0u8; 5 * 3 * 4];
    for y in 0..3 {
        for x in 0..5 {
            let o = (y * 5 + x) * 4;
            if x == 4 && y == 2 {
                npot[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            } else {
                npot[o..o + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    let m = run_mip(&mut mipgen, 5, 3, 1, 0, wgpu::TextureFormat::Rgba8Unorm, egui_wgpu::mipgen::MipMode::Linear, &npot, 1);
    // Right texel (x=1, y=0) has x-weight 2/5 on x=4 and y-weight 1/3 on y=2 -> 2/15 * 255 = 34.
    assert!(m[4].abs_diff(34) <= 2, "NPOT odd edge texel (4,2) was dropped or misweighted: {m:?}");

    // 9. egui_wgpu::Renderer native mipmap integration.
    let mut egui_r = egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default());
    let id = egui::TextureId::Managed(42);
    let img = egui::ColorImage::filled([32, 32], egui::Color32::from_rgba_premultiplied(200, 100, 50, 255));
    let delta = egui::epaint::ImageDelta::full(
        img,
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    );
    egui_r.update_texture(&device, &queue, id, &delta);
    assert_eq!(egui_r.texture(&id).unwrap().texture.as_ref().unwrap().mip_level_count(), 6);
    let mut enc = device.create_command_encoder(&Default::default());
    egui_r.update_buffers(
        &device,
        &queue,
        &mut enc,
        &[],
        &egui_wgpu::ScreenDescriptor { size_in_pixels: [64, 64], pixels_per_point: 1.0 },
    );
    queue.submit([enc.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    assert!(crate::gpu_caps::pop_error_scope(scope).is_none(), "wgpu validation error during GPU mipgen tests");
}
