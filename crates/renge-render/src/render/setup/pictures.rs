//! The pictures the renderer starts with: the sun's shadow map and the light
//! grids.

use super::*;

/// The sun's shadow map and its side: smaller when there's no memory for the
/// size asked for.
pub(super) fn shadow_map(device: &wgpu::Device, caps: &crate::gpu_caps::GpuCaps) -> (wgpu::Texture, u32) {
    let mut shadow_side = SHADOW_SIZE.min(caps.limits.max_texture_dimension_2d.max(1));
    let (shadow_tex, shadow_side) = loop {
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun shadow map"),
            size: wgpu::Extent3d {
                width: shadow_side,
                height: shadow_side,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let val_err = crate::gpu_caps::pop_error_scope(val_scope);
        let oom_err = crate::gpu_caps::pop_error_scope(oom_scope);
        if let Some(err) = oom_err {
            egui_wgpu::prewarm::disable_after_oom();
            crate::gpu_health::mark_oom("sun shadow map", &err.to_string());
            if shadow_side > 1 {
                shadow_side = (shadow_side / 2).max(1);
                continue;
            }
        } else if let Some(err) = val_err {
            log::warn!(target: "renge::gpu", "sun shadow map allocation failed ({shadow_side}): {err}");
            if shadow_side > 1 {
                shadow_side = (shadow_side / 2).max(1);
                continue;
            }
        }
        break (tex, shadow_side);
    };
    (shadow_tex, shadow_side)
}

/// The light grid around the camera, the nearer finer one, and how open to
/// the sky each place is.
pub(super) struct Grids {
    pub(super) lightgrid_tex: wgpu::Texture,
    pub(super) lightgrid_view: wgpu::TextureView,
    pub(super) localgrid_tex: wgpu::Texture,
    pub(super) localgrid_view: wgpu::TextureView,
    pub(super) lightocc_tex: wgpu::Texture,
    pub(super) lightocc_view: wgpu::TextureView,
}

impl Grids {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let [lg_x, lg_y, lg_z] = crate::lightgrid::dims().map(|n| n as u32);
        let lightgrid_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light grid"),
            size: wgpu::Extent3d {
                width: lg_x,
                height: lg_z,
                depth_or_array_layers: lg_y,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lightgrid_view = lightgrid_tex.create_view(&Default::default());
        let localgrid_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("voxel local lights"),
            size: wgpu::Extent3d { width: lg_x, height: lg_z, depth_or_array_layers: lg_y },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let localgrid_view = localgrid_tex.create_view(&Default::default());
        let [lo_x, lo_y, lo_z] = crate::lightocc::dims().map(|n| n as u32);
        let lightocc_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light occupancy"),
            size: wgpu::Extent3d {
                width: lo_x,
                height: lo_y,
                depth_or_array_layers: lo_z,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lightocc_view = lightocc_tex.create_view(&Default::default());
        Grids { lightgrid_tex, lightgrid_view, localgrid_tex, localgrid_view, lightocc_tex, lightocc_view }
    }
}
