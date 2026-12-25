//! The Device Simulator's bar over the view: the form buttons with the
//! current form's turned into the device pill on the left; the virtual
//! controller, display scaling and the LAN and Q## pills on the right.

use std::collections::HashMap;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense};
use renge_core::devices::{Device, Form};
use renge_core::mech;
use renge_engine::theme;

use super::{DeviceSim, Popup};

/// A button on the bar's right side, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarButton {
    Controller,
    Scaling,
    Lan,
    Quality,
    /// The Q pill with no device: "Auto".
    Auto,
}

/// What the bar's left side holds, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeftSlot {
    Form(Form),
    Pill,
}

/// The right side for a device (None: Current device).
pub fn right_buttons(device: Option<&Device>) -> Vec<BarButton> {
    use BarButton::*;
    match device {
        Some(_) => vec![Controller, Scaling, Lan, Quality],
        None => vec![Controller, Lan, Auto],
    }
}

/// The left side: the form buttons in their fixed order, the current one
/// replaced in place by the device pill.
pub fn left_slots(current: Form) -> Vec<LeftSlot> {
    Form::ALL.into_iter().map(|b| if b == current { LeftSlot::Pill } else { LeftSlot::Form(b) }).collect()
}

pub fn form_icon(b: Form) -> &'static str {
    match b {
        Form::Desktop => "device-laptop",
        Form::Handheld => "device-gamepad-2",
    }
}

pub fn form_key(b: Form) -> &'static str {
    match b {
        Form::Desktop => "desktop",
        Form::Handheld => "handheld",
    }
}

pub fn form_label(b: Form) -> &'static str {
    match b {
        Form::Desktop => "Desktop",
        Form::Handheld => "Handheld",
    }
}

fn text_font() -> FontId {
    FontId::proportional(mech::DEVICE_BAR_TEXT)
}

/// An icon button, lit when `on`.
fn icon_button(ui: &mut egui::Ui, r: Rect, id: &str, icon: &str, on: bool, tip: &str) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(("devsim", id)), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r.shrink(1.0), 4.0, theme::active_tab());
    } else if resp.hovered() {
        p.rect_filled(r.shrink(1.0), 4.0, theme::hover_bg());
    }
    let col = if on { theme::accent() } else { theme::text() };
    let s = mech::DEVICE_BAR_ICON;
    renge_engine::ti::paint(p, Rect::from_center_size(r.center(), vec2(s, s)), icon, col);
    resp.on_hover_text(tip)
}

/// A rounded pill: [icon] text [chevron]; light while its menu is open.
fn pill(ui: &mut egui::Ui, at: egui::Pos2, id: &str, icon: &str, text: &str, open: bool, dim: bool) -> egui::Response {
    let font = text_font();
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let (pad, icon_w, gap) = (8.0, mech::DEVICE_BAR_ICON, 5.0);
    let w = pad + icon_w + gap + galley.size().x + gap + 10.0 + pad;
    let h = mech::DEVICE_PILL_HEIGHT;
    let r = Rect::from_min_size(pos2(at.x, at.y - h / 2.0), vec2(w, h));
    let resp = ui.interact(r, ui.id().with(("devsim", id)), Sense::click());
    let p = ui.painter();
    let (bg, fg) = if open {
        (theme::device_pill_open_bg(), Color32::from_rgb(25, 26, 31))
    } else if resp.hovered() {
        (theme::active_tab(), theme::text())
    } else {
        (theme::device_pill_bg(), theme::text())
    };
    let fg = if dim && !open { theme::text_dim() } else { fg };
    p.rect_filled(r, CornerRadius::same((h / 2.0) as u8), bg);
    let mut x = r.min.x + pad;
    renge_engine::ti::paint(p, Rect::from_min_size(pos2(x, r.center().y - icon_w / 2.0), vec2(icon_w, icon_w)), icon, fg);
    x += icon_w + gap;
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, text, text_font(), fg);
    x += galley.size().x + gap;
    renge_engine::ti::paint(p, Rect::from_min_size(pos2(x, r.center().y - 5.0), vec2(10.0, 10.0)), "chevron-down", fg);
    resp
}

/// Draws the bar and returns the actions it asks for (studio_actions.rs).
pub fn toolbar(ui: &mut egui::Ui, bar: Rect, sim: &DeviceSim, rects: &mut HashMap<&'static str, Rect>) -> Vec<String> {
    let mut out = Vec::new();
    ui.painter().rect_filled(bar, 0.0, theme::device_bar_bg());
    let y = bar.center().y;
    let step = mech::DEVICE_BAR_STEP;
    let device = sim.current();
    // ---- left
    let mut x = bar.min.x + 4.0;
    for slot in left_slots(sim.form()) {
        match slot {
            LeftSlot::Pill => {
                let name = device.map_or("Current device", |d| d.name.as_str());
                let resp = pill(ui, pos2(x, y), "pill", form_icon(sim.form()), name, sim.popup == Some(Popup::Devices), false);
                rects.insert("devsim.pill", resp.rect);
                if resp.clicked() {
                    out.push("device_popup:devices".into());
                }
                x = resp.rect.max.x + 4.0;
            }
            LeftSlot::Form(b) => {
                let r = Rect::from_center_size(pos2(x + step / 2.0, y), vec2(step, mech::DEVICE_PILL_HEIGHT));
                let key = match b {
                    Form::Desktop => "devsim.form.desktop",
                    Form::Handheld => "devsim.form.handheld",
                };
                if icon_button(ui, r, key, form_icon(b), false, &format!("Switch to {}", form_label(b))).clicked() {
                    out.push(format!("device_form:{}", form_key(b)));
                }
                rects.insert(key, r);
                x += step;
            }
        }
    }
    // ---- right, laid out from the right edge
    let buttons = right_buttons(device);
    let mut x = bar.max.x - 4.0;
    let q_text = device.map_or("Auto".to_string(), |d| format!("Q{}", d.quality));
    for b in buttons.iter().rev() {
        match b {
            BarButton::Lan | BarButton::Quality | BarButton::Auto => {
                let (id, icon, text, which, key) = match b {
                    BarButton::Lan => ("lan", "arrows-horizontal", "LAN".to_string(), Popup::Lan, "devsim.lan"),
                    _ => ("quality", "brand-speedtest", q_text.clone(), Popup::Quality, "devsim.quality"),
                };
                // (measured first, then placed: it grows from the right)
                let font = text_font();
                let tw = ui.painter().layout_no_wrap(text.clone(), font, Color32::WHITE).size().x;
                let w = 8.0 + mech::DEVICE_BAR_ICON + 5.0 + tw + 5.0 + 10.0 + 8.0;
                let resp = pill(ui, pos2(x - w, y), id, icon, &text, sim.popup == Some(which), true);
                rects.insert(key, resp.rect);
                if resp.clicked() {
                    out.push(format!("device_popup:{id}"));
                }
                x = resp.rect.min.x - 4.0;
            }
            _ => {
                let r = Rect::from_center_size(pos2(x - step / 2.0, y), vec2(step, mech::DEVICE_PILL_HEIGHT));
                let (key, icon, tip, on, action) = match b {
                    BarButton::Controller => ("devsim.controller", "rs-virtual-controller", "Virtual controller", sim.controller, "device_controller"),
                    _ => ("devsim.scaling", "adjustments-horizontal", "Display scaling", sim.popup == Some(Popup::Scaling), "device_popup:scaling"),
                };
                if icon_button(ui, r, key, icon, on, tip).clicked() {
                    out.push(action.into());
                }
                rects.insert(key, r);
                x -= step;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use renge_core::devices::preset;

    #[test]
    fn bar_buttons_follow_the_device() {
        use BarButton::*;
        assert_eq!(right_buttons(preset("hd_1080")), [Controller, Scaling, Lan, Quality]);
        assert_eq!(right_buttons(None), [Controller, Lan, Auto]);
        assert_eq!(left_slots(Form::Handheld), [LeftSlot::Form(Form::Desktop), LeftSlot::Pill]);
    }
}
