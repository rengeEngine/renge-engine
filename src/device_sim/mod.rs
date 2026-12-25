//! The Device Simulator's editor state: which computer screen is shown and
//! its display scaling, kept in Renge's settings for runs a person drives.

pub mod calibrate;
pub mod controller;
pub mod letterbox;
pub mod manage;
pub mod menus;
pub mod toolbar;

use egui::Rect;
use renge_core::devices::{self, CustomDevices, Device, Form};
use renge_player::device_view::{DeviceView, Scaling};
use serde_json::{json, Value};

const SETTINGS_KEY: &str = "device_simulator";

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSim {
    /// Test > Device Simulator is on.
    pub shown: bool,
    /// The simulated device; None = Current device (the window itself).
    pub device: Option<String>,
    pub scaling: Scaling,
    /// Calibrated screen density (Physical size).
    pub dpi: f32,
    /// The last device picked for each form button (Desktop, Handheld).
    pub last_per_form: [Option<String>; 2],
    /// The Controller Emulator is on (its panel is open): keys drive a gamepad.
    pub controller: bool,
    /// The panel's layout as picked (None: the device's own).
    pub pad_layout: Option<controller::PadLayout>,
    /// Custom devices and hidden Standard ones (Manage devices).
    pub custom: CustomDevices,
    /// A run a person drives: custom devices are read and written.
    pub persist: bool,
    /// The bar's open menu or popover.
    pub popup: Option<Popup>,
    /// Calibrate physical scaling: the DPI the slider shows while open.
    pub calibrating: Option<f32>,
    pub manage: Option<manage::Manage>,
    /// Actual resolution / Physical size: how far the view is scrolled when
    /// the device doesn't fit the panel.
    pub scroll: egui::Vec2,
}

/// The bar's menus and popovers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Popup {
    Devices,
    Scaling,
    Lan,
    Quality,
}

impl Default for DeviceSim {
    fn default() -> Self {
        Self {
            shown: false,
            device: None,
            scaling: Scaling::FitToWindow,
            dpi: 96.0,
            last_per_form: Default::default(),
            controller: false,
            pad_layout: None,
            custom: CustomDevices::default(),
            persist: false,
            popup: None,
            calibrating: None,
            manage: None,
            scroll: egui::Vec2::ZERO,
        }
    }
}

fn form_index(b: Form) -> usize {
    match b {
        Form::Desktop => 0,
        Form::Handheld => 1,
    }
}

impl DeviceSim {
    /// The saved state (only in runs a person drives: renge_settings
    /// loads nothing otherwise).
    pub fn load() -> Self {
        let mut s = Self::default();
        let Some(v) = renge_core::renge_settings::saved_value(SETTINGS_KEY) else {
            return s;
        };
        s.shown = v["shown"].as_bool().unwrap_or(false);
        // (a custom device is checked once they are loaded: load_custom)
        s.device = v["device"].as_str().map(str::to_string);
        s.scaling = match v["scaling"].as_str() {
            Some("actual") => Scaling::ActualResolution,
            Some("physical") => Scaling::PhysicalSize,
            _ => Scaling::FitToWindow,
        };
        s.dpi = v["dpi"].as_f64().map_or(96.0, |d| d as f32);
        if let Some(list) = v["last_per_form"].as_array() {
            for (slot, id) in s.last_per_form.iter_mut().zip(list) {
                *slot = id.as_str().map(str::to_string);
            }
        }
        s
    }

    pub fn save(&self) {
        let scaling = match self.scaling {
            Scaling::FitToWindow => "fit",
            Scaling::ActualResolution => "actual",
            Scaling::PhysicalSize => "physical",
        };
        let v: Value = json!({
            "shown": self.shown,
            "device": self.device,
            "scaling": scaling,
            "dpi": self.dpi,
            "last_per_form": self.last_per_form,
        });
        renge_core::renge_settings::set(SETTINGS_KEY, Some(v));
        renge_core::renge_settings::flush();
    }

    /// A preset or custom device by id.
    pub fn find(&self, id: &str) -> Option<&Device> {
        devices::preset(id).or_else(|| self.custom.devices.iter().find(|d| d.id == id))
    }

    /// The simulated device (None = Current device).
    pub fn current(&self) -> Option<&Device> {
        self.find(self.device.as_deref()?)
    }

    /// The form button the bar shows as the pill (Current device: Desktop).
    pub fn form(&self) -> Form {
        self.current().map_or(Form::Desktop, |d| d.form)
    }

    /// Picks a device (None = Current device).
    pub fn select(&mut self, id: Option<&str>) {
        self.pad_layout = None;
        let Some(id) = id else {
            self.device = None;
            return;
        };
        let Some(d) = self.find(id) else { return };
        let (id, slot) = (d.id.clone(), form_index(d.form));
        self.last_per_form[slot] = Some(id.clone());
        self.device = Some(id);
    }

    /// A form button: that form's last device, else its first one.
    pub fn switch_form(&mut self, b: Form) {
        let last = self.last_per_form[form_index(b)].clone().filter(|id| self.find(id).is_some());
        let id = last.or_else(|| match b {
            Form::Desktop => None,
            Form::Handheld => Some("generic_handheld_720".into()),
        });
        self.select(id.as_deref());
    }

    /// The Virtual controller button: the controller (and its panel) on or
    /// off. Returns the new state.
    pub fn toggle_controller(&mut self) -> bool {
        self.controller = !self.controller;
        self.controller
    }

    /// Where the device sits in the 3D panel; None while the simulator is
    /// off or shows Current device.
    pub fn view(&self, panel: Rect, ppp: f32) -> Option<DeviceView> {
        if !self.shown {
            return None;
        }
        let d = self.current()?;
        let mut v = DeviceView::layout(panel, d, self.scaling, self.dpi, ppp);
        // A device bigger than the panel scrolls.
        let content = v.screen_win;
        let over = (content.size() - panel.size()).max(egui::Vec2::ZERO);
        let scroll = self.scroll.clamp(egui::Vec2::ZERO, over);
        let mut shift = egui::Vec2::ZERO;
        if over.x > 0.0 {
            shift.x = panel.min.x - scroll.x - content.min.x;
        }
        if over.y > 0.0 {
            shift.y = panel.min.y - scroll.y - content.min.y;
        }
        v.screen_win = v.screen_win.translate(shift);
        Some(v)
    }

    /// How far the device overflows the panel (0: it fits).
    pub fn overflow(&self, v: &DeviceView, panel: Rect) -> egui::Vec2 {
        (v.screen_win.size() - panel.size()).max(egui::Vec2::ZERO)
    }

    /// Reads custom devices (runs a person drives).
    pub fn load_custom(&mut self) {
        self.persist = true;
        self.custom = devices::load_custom(&devices::custom_path());
        if self.device.as_deref().is_some_and(|id| self.find(id).is_none()) {
            self.device = None;
        }
    }

    pub fn save_custom(&self) {
        if self.persist {
            if let Err(e) = devices::save_custom(&devices::custom_path(), &self.custom) {
                eprintln!("Renge Engine: Device Simulator: can't save custom devices: {e}");
            }
        }
    }
}

impl crate::app::Editor {
    /// The Controller Emulator panel (a dock tab).
    pub(crate) fn controller_emulator_ui(&mut self, ui: &mut egui::Ui) {
        for a in controller::panel(ui, &self.device_sim) {
            self.run_action(&a);
        }
    }

    /// The bar's popups and the simulator's dialogs, then the actions the
    /// bar and they asked for.
    pub(crate) fn device_sim_windows(&mut self, ctx: &egui::Context, panel: Rect, mut actions: Vec<String>) {
        if let Some(which) = self.device_sim.popup {
            let key = match which {
                Popup::Devices => "devsim.pill",
                Popup::Scaling => "devsim.scaling",
                Popup::Lan => "devsim.lan",
                Popup::Quality => "devsim.quality",
            };
            match self.ui_rects.get(key).copied().filter(|_| self.device_sim.shown) {
                Some(anchor) => {
                    let max_h = panel.height() - 8.0;
                    let (picked, close) = menus::show(ctx, &self.device_sim, anchor, max_h);
                    if close {
                        self.device_sim.popup = None;
                    }
                    actions.extend(picked);
                }
                None => self.device_sim.popup = None,
            }
        }
        if let Some(mut dpi) = self.device_sim.calibrating {
            match calibrate::window(ctx, &mut dpi) {
                calibrate::Outcome::Open => self.device_sim.calibrating = Some(dpi),
                calibrate::Outcome::Accept(d) => {
                    self.device_sim.dpi = d;
                    self.device_sim.calibrating = None;
                    self.device_sim.save();
                }
                calibrate::Outcome::Cancel => self.device_sim.calibrating = None,
            }
        }
        if let Some(mut m) = self.device_sim.manage.take() {
            let out = manage::window(ctx, &mut m, &mut self.device_sim.custom);
            if out.changed {
                self.device_sim.save_custom();
                if self.device_sim.device.as_deref().is_some_and(|id| self.device_sim.find(id).is_none()) {
                    self.device_sim.device = None;
                }
            }
            if !out.close {
                self.device_sim.manage = Some(m);
            }
        }
        for a in actions {
            self.run_action(&a);
        }
    }

    /// The Device Simulator's actions (studio_actions.rs; --action).
    pub(crate) fn device_sim_action(&mut self, a: &str) -> bool {
        if a == "device_controller" {
            // The bar's Virtual controller button: opens or closes the
            // Controller Emulator panel; open, the controller is on.
            let on = self.device_sim.toggle_controller();
            if !self.harness.run.no_ui {
                self.ui.panel_requests.push((crate::app::Tab::ControllerEmulator, Some(on)));
            }
            return true;
        }
        if let Some(l) = a.strip_prefix("device_pad_layout:") {
            self.device_sim.pad_layout = Some(if l == "xbox" { controller::PadLayout::Xbox } else { controller::PadLayout::GenericGamepad });
            return true;
        }
        let sim = &mut self.device_sim;
        match a {
            "device_simulator" => {
                sim.shown = !sim.shown;
                if !sim.shown {
                    sim.popup = None;
                }
            }
            "device_calibrate" => sim.calibrating = Some(sim.dpi),
            "device_manage" => sim.manage = Some(manage::Manage::new(sim.form())),
            _ => {
                if let Some(id) = a.strip_prefix("device:") {
                    sim.shown = true;
                    sim.select((id != "none").then_some(id));
                } else if let Some(f) = a.strip_prefix("device_form:") {
                    let Some(b) = Form::ALL.into_iter().find(|b| toolbar::form_key(*b) == f) else { return true };
                    sim.switch_form(b);
                } else if let Some(m) = a.strip_prefix("device_scaling:") {
                    sim.scroll = egui::Vec2::ZERO;
                    sim.scaling = match m {
                        "actual" => Scaling::ActualResolution,
                        "physical" => Scaling::PhysicalSize,
                        _ => Scaling::FitToWindow,
                    };
                } else if let Some(p) = a.strip_prefix("device_popup:") {
                    let want = match p {
                        "devices" => Popup::Devices,
                        "scaling" => Popup::Scaling,
                        "lan" => Popup::Lan,
                        _ => Popup::Quality,
                    };
                    sim.popup = if sim.popup == Some(want) { None } else { Some(want) };
                    return true;
                } else {
                    return false;
                }
            }
        }
        sim.save();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn controller_toggle_follows_the_panel() {
        use controller::PadLayout;
        let mut s = DeviceSim { shown: true, ..Default::default() };
        assert!(s.toggle_controller());
        assert_eq!(s.pad_layout(), PadLayout::GenericGamepad);
        // a handheld shows the Xbox layout unless one was picked
        s.select(Some("generic_handheld_720"));
        assert_eq!(s.pad_layout(), PadLayout::Xbox);
        s.pad_layout = Some(PadLayout::GenericGamepad);
        assert_eq!(s.pad_layout(), PadLayout::GenericGamepad);
        assert!(s.controller, "switching devices keeps it on");
        assert!(!s.toggle_controller());
    }

    #[test]
    fn only_a_shown_device_replaces_the_view() {
        let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(1914.0, 718.0));
        let mut s = DeviceSim { shown: true, ..Default::default() };
        assert!(s.view(panel, 1.0).is_none(), "Current device is the window itself");
        s.select(Some("hd_1080"));
        assert_eq!(s.view(panel, 1.0).unwrap().logical, [1919.0, 1080.0]);
        s.shown = false;
        assert!(s.view(panel, 1.0).is_none());
    }

    #[test]
    fn form_switch_remembers_the_last_device() {
        let mut s = DeviceSim { shown: true, ..Default::default() };
        s.select(Some("generic_handheld_1080"));
        s.switch_form(Form::Desktop);
        assert_eq!((s.device.as_deref(), s.form()), (None, Form::Desktop));
        s.switch_form(Form::Handheld);
        assert_eq!(s.device.as_deref(), Some("generic_handheld_1080"));
    }

    #[test]
    fn a_device_bigger_than_the_panel_scrolls() {
        let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
        let mut s = DeviceSim { shown: true, scaling: Scaling::ActualResolution, ..Default::default() };
        s.select(Some("hd_1080"));
        let v = s.view(panel, 1.0).unwrap();
        assert_eq!((v.screen_win.min, s.overflow(&v, panel)), (panel.min, vec2(960.0, 540.0)));
        s.scroll = vec2(0.0, 9999.0);
        assert_eq!(s.view(panel, 1.0).unwrap().screen_win.max.y, panel.max.y);
    }

    #[test]
    fn unknown_devices_are_ignored() {
        // (a phone picked in an older version, too)
        let mut s = DeviceSim::default();
        s.select(Some("iphone_14"));
        assert_eq!(s.device, None);
    }
}
