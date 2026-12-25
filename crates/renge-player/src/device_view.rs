//! Where a simulated device's screen sits in the 3D panel (Device
//! Simulator), its scale, and the maps between window points and the
//! device's own points.

use egui::{emath::TSTransform, pos2, vec2, Pos2, Rect};
use renge_core::devices::{logical_size, Device};
use renge_engine::runtime::ext::DeviceInput;

/// The Display scaling menu's modes.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Scaling {
    #[default]
    FitToWindow,
    ActualResolution,
    PhysicalSize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceView {
    pub device: Device,
    /// The whole device screen, in window points.
    pub screen_win: Rect,
    /// Window points per device point.
    pub k: f32,
    /// The screen in device points as scripts see it (floored, as Studio).
    pub logical: [f32; 2],
}

impl DeviceView {
    /// Lays the device out in `panel`. `dpi` is the calibrated screen density
    /// (Physical size) and `ppp` the window's pixels per point.
    pub fn layout(panel: Rect, device: &Device, scaling: Scaling, dpi: f32, ppp: f32) -> Self {
        let [w, h] = device.size.map(|v| v as f32);
        let ppp = ppp.max(0.01);
        // (the panel in whole pixels: a fraction of a pixel more or less
        // doesn't change the scale, so the size scripts see stays put)
        let whole = |v: f32| (v * ppp + 1e-3).floor() / ppp;
        let k = match scaling {
            Scaling::FitToWindow => (whole(panel.width()) / w).min(whole(panel.height()) / h),
            Scaling::ActualResolution => 1.0,
            Scaling::PhysicalSize => device.resolution_scale / device.ppi.max(1.0) * dpi / ppp,
        }
        .max(0.01);
        // (the floored screen, centred)
        let logical = logical_size(device.size, f64::from(k) * f64::from(ppp));
        let size = vec2(logical[0], logical[1]) * k;
        let snap = |v: f32| (v * ppp).round() / ppp;
        let min = panel.center() - size / 2.0;
        Self {
            device: device.clone(),
            screen_win: Rect::from_min_size(pos2(snap(min.x), snap(min.y)), size),
            k,
            logical,
        }
    }

    pub fn to_device(&self, p: Pos2) -> Pos2 {
        pos2((p.x - self.screen_win.min.x) / self.k, (p.y - self.screen_win.min.y) / self.k)
    }

    pub fn to_window(&self, p: Pos2) -> Pos2 {
        self.screen_win.min + p.to_vec2() * self.k
    }

    /// Device points to window points (the GUI pass's shapes).
    pub fn gui_transform(&self) -> TSTransform {
        TSTransform::new(self.screen_win.min.to_vec2(), self.k)
    }

    /// Window points to device points (the GUI's pointer).
    pub fn pointer_transform(&self) -> TSTransform {
        self.gui_transform().inverse()
    }

    pub fn screen_rect_dev(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(self.logical[0], self.logical[1]))
    }

    /// The device's own input for the client (the Controller Emulator is
    /// applied by `Game::device_input`).
    pub fn input(&self) -> DeviceInput {
        DeviceInput {
            flags: self.device.flags(),
            screen: self.logical,
            display_size: self.device.display_size,
            simulated: true,
            id: {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                self.device.id.hash(&mut h);
                h.finish() | 1
            },
            own_pad: self.device.native_gamepad(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renge_core::devices::preset;

    fn hd(panel: Rect, scaling: Scaling) -> DeviceView {
        DeviceView::layout(panel, preset("hd_1080").unwrap(), scaling, 96.0, 1.0)
    }

    #[test]
    fn fit_fills_and_centres_the_panel() {
        let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(1914.0, 718.0));
        let v = hd(panel, Scaling::FitToWindow);
        assert!((v.k - 718.0 / 1080.0).abs() < 1e-4);
        assert!((v.screen_win.center() - panel.center()).length() < 1.0);
        assert_eq!(v.logical, [1919.0, 1080.0]);
    }

    #[test]
    fn device_and_window_points_round_trip() {
        let v = hd(Rect::from_min_size(pos2(100.0, 50.0), vec2(1914.0, 718.0)), Scaling::FitToWindow);
        let q = pos2(123.25, 45.5);
        assert!((v.to_device(v.to_window(q)) - q).length() < 1e-3);
        assert_eq!(v.to_window(pos2(0.0, 0.0)), v.screen_win.min);
        assert!((v.gui_transform() * q - v.to_window(q)).length() < 1e-3);
        assert!((v.pointer_transform() * v.to_window(q) - q).length() < 1e-3);
    }

    #[test]
    fn view_size_is_stable_under_subpixel_panel_changes() {
        let size = |w, h| hd(Rect::from_min_size(Pos2::ZERO, vec2(w, h)), Scaling::FitToWindow).logical;
        assert_eq!(size(1914.0, 718.0), size(1914.3, 718.2));
    }

    #[test]
    fn actual_resolution_is_one_point_per_point() {
        let v = hd(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0)), Scaling::ActualResolution);
        assert_eq!((v.k, v.logical), (1.0, [1920.0, 1080.0]));
    }

    #[test]
    fn physical_size_uses_the_calibrated_dpi() {
        let d = preset("generic_handheld_720").unwrap();
        let v = DeviceView::layout(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0)), d, Scaling::PhysicalSize, 120.0, 1.0);
        assert!((v.k - 1.5 / 274.0 * 120.0).abs() < 1e-4);
    }
}
