//! What is round a simulated screen in the 3D panel: the letterbox and its
//! scroll bar.

use egui::{pos2, vec2, Painter, Rect};
use renge_engine::theme;

/// The letterbox: the editor's panel colour round the device, and the view's scroll bar track at the right edge, with its
/// thumb when the device is taller than the panel (`scroll`: how far down,
/// `over`: how much doesn't fit).
pub fn paint_letterbox(p: &Painter, panel: Rect, scroll: f32, over: f32) {
    p.rect_filled(panel, 0.0, theme::panel_dark());
    let track = scrollbar_track(panel);
    p.rect_filled(track, 0.0, theme::divider());
    if over > 0.0 {
        let visible = track.height() / (track.height() + over);
        let h = (track.height() * visible).max(16.0);
        let y = track.min.y + (track.height() - h) * (scroll / over).clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_size(pos2(track.min.x + 1.0, y), vec2(track.width() - 2.0, h)), 3.0, theme::text_dim());
    }
}

pub fn scrollbar_track(panel: Rect) -> Rect {
    let w = renge_core::mech::DEVICE_SCROLLBAR;
    Rect::from_min_max(pos2(panel.max.x - w, panel.min.y), panel.max)
}
