//! Reserve the three edges before laying out the dock so neither the scene nor the
//! panel contents sit under a button.
use super::{native_tab_enabled, RengeApp, Tab};
use crate::panels::Spot;
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Ui};
use renge_engine::{theme, ti};

fn glyph(tab: Tab) -> &'static str {
    match tab {
        Tab::Toolbox => "tools",
        Tab::TerrainEditor => "mountain",
        Tab::Explorer => "list-tree",
        Tab::Properties => "list-details",
        Tab::Output => "terminal-2",
        Tab::AssetManager => "folders",
        Tab::Drafts => "file-pencil",
        Tab::Assistant => "sparkles",
        Tab::Generator => "palette",
        Tab::FileSync => "folder-code",
        Tab::Bytecode => "file-code",
        Tab::Docs => "book",
        Tab::AvatarSettings => "user-cog",
        Tab::AnimationGraph => "sitemap",
        Tab::ControllerEmulator => "device-gamepad-2",
        Tab::Profiler => "chart-bar",
        _ => "puzzle",
    }
}

const RAIL: f32 = 28.0;
const FOOT: f32 = 20.0;
const SIDE_GAP: f32 = 12.0;

struct Button {
    tab: Tab,
    title: String,
    active: bool,
    length: f32,
}

// Place strip buttons sequentially in fixed order so opening or closing a
// panel never jumps or swaps other buttons on the rail.
fn positions(buttons: &[Button], gap: f32) -> Vec<(usize, f32)> {
    let mut placed = Vec::with_capacity(buttons.len());
    let mut offset = 0.0;
    for (i, b) in buttons.iter().enumerate() {
        placed.push((i, offset));
        offset += b.length + gap;
    }
    placed
}

fn strip_button(
    ui: &mut Ui,
    button: &Button,
    bottom: bool,
    style: &egui_dock::Style,
) -> egui::Response {
    let size = if bottom {
        vec2(button.length, FOOT)
    } else {
        vec2(RAIL, button.length)
    };
    let (r, response) = ui.allocate_exact_size(size, Sense::click());
    let state = if button.active {
        &style.tab.active
    } else if response.hovered() || response.is_pointer_button_down_on() {
        &style.tab.hovered
    } else {
        &style.tab.inactive
    };
    let p = ui.painter();
    p.rect_filled(r, 0.0, state.bg_fill);
    if bottom {
        p.text(
            r.left_center() + vec2(25.0, 0.0),
            Align2::LEFT_CENTER,
            &button.title,
            FontId::proportional(11.5),
            state.text_color,
        );
        p.vline(
            r.right() - 0.5,
            r.y_range(),
            (1.0, style.tab_bar.hline_color),
        );
    }
    let icon = if bottom {
        Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), vec2(14.0, 14.0))
    } else {
        Rect::from_center_size(r.center(), vec2(16.0, 16.0))
    };
    ti::paint(p, icon, glyph(button.tab), state.text_color);
    response
}

impl RengeApp {
    fn strip_tabs(&self, side: Spot) -> impl Iterator<Item = Tab> + '_ {
        self.ed
            .ui
            .space
            .strips
            .iter()
            .filter_map(move |&(tab, spot)| {
                (spot == side
                    && native_tab_enabled(tab, &self.ed)
                    && !self.ed.ui.floating_tabs.contains(&tab)
                    && !self
                        .ed
                        .ui
                        .popped
                        .iter()
                        .any(|(_, tabs)| tabs.contains(&tab)))
                .then_some(tab)
            })
    }

    // Paint the fixed edge rails and bottom strip for touch desktop.
    pub(super) fn paint_dock_strips(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        style: &egui_dock::Style,
    ) {
        let bounds = ui.max_rect();
        let tree = self.dock.main_surface();
        if self.dock.find_main_surface_tab(&Tab::Viewport).is_none() {
            return;
        }
        let mut request = None;
        for side in [Spot::Left, Spot::Right, Spot::Bottom] {
            let bottom = side == Spot::Bottom;
            let strip = match side {
                Spot::Left => Rect::from_min_max(bounds.min, content.left_bottom()),
                Spot::Right => {
                    Rect::from_min_max(content.right_top(), pos2(bounds.right(), content.bottom()))
                }
                _ => Rect::from_min_max(
                    content.left_bottom(),
                    pos2(content.right(), bounds.bottom()),
                ),
            };
            if !strip.is_positive() {
                continue;
            }
            let mut buttons = Vec::new();
            for tab in self.strip_tabs(side) {
                let title = match tab {
                    Tab::Plugin(n) => self.ed.plugin_widget_title(n),
                    Tab::Addon(id) => self.ed.addon_panel_title(id),
                    Tab::AssetManager => "Assets".into(),
                    _ => tab.title().to_owned(),
                };
                let length = if bottom {
                    ui.painter()
                        .layout_no_wrap(title.clone(), FontId::proportional(11.5), theme::text())
                        .size()
                        .x
                        .ceil()
                        + 34.0
                } else {
                    style.tab_bar.height.max(24.0)
                };
                let active = self
                    .dock
                    .find_main_surface_tab(&tab)
                    .and_then(|(n, i)| tree[n].get_leaf().map(|leaf| leaf.active == i))
                    .unwrap_or(false);
                buttons.push(Button {
                    tab,
                    title,
                    active,
                    length,
                });
            }
            let slots = positions(&buttons, if bottom { 0.0 } else { SIDE_GAP });
            let mut bar = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("strip", side as u8))
                    .max_rect(strip),
            );
            bar.set_clip_rect(strip);
            bar.painter().rect_filled(strip, 0.0, style.tab_bar.bg_fill);
            bar.spacing_mut().item_spacing = egui::Vec2::ZERO;
            egui::ScrollArea::new([bottom, !bottom])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut bar, |ui| {
                    let layout = if bottom {
                        egui::Layout::left_to_right(egui::Align::Min)
                    } else {
                        egui::Layout::top_down(egui::Align::Min)
                    };
                    ui.with_layout(layout, |ui| {
                        let mut cursor = 0.0;
                        for (index, offset) in slots {
                            let b = &buttons[index];
                            ui.add_space(offset - cursor);
                            let response = ui
                                .push_id(b.tab.key(), |ui| strip_button(ui, b, bottom, style))
                                .inner;
                            if response.on_hover_text(&b.title).clicked() {
                                request = Some((b.tab, Some(!b.active)));
                            }
                            cursor = offset + b.length;
                        }
                    });
                });
        }
        if let Some((Tab::Plugin(n), Some(false))) = request {
            self.ed.ui.space.collapsed_widgets.push(n);
        }
        self.ed.ui.panel_requests.extend(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_dock::DockState;

    #[test]
    fn strip_buttons_keep_fixed_positions_when_toggled() {
        let button = |tab, active: bool, length| Button {
            tab,
            title: tab.title().into(),
            active,
            length,
        };
        let open = [
            button(Tab::Explorer, true, 24.0),
            button(Tab::Properties, true, 24.0),
        ];
        let closed = [
            button(Tab::Explorer, true, 24.0),
            button(Tab::Properties, false, 24.0),
        ];
        let explorer_closed = [
            button(Tab::Explorer, false, 24.0),
            button(Tab::Properties, true, 24.0),
        ];
        assert_eq!(positions(&open, SIDE_GAP), [(0, 0.0), (1, 36.0)]);
        assert_eq!(positions(&closed, SIDE_GAP), [(0, 0.0), (1, 36.0)]);
        assert_eq!(positions(&explorer_closed, SIDE_GAP), [(0, 0.0), (1, 36.0)]);
        let bottom = [
            button(Tab::Output, false, 70.0),
            button(Tab::AssetManager, true, 64.0),
        ];
        assert_eq!(positions(&bottom, 0.0), [(0, 0.0), (1, 70.0)]);
    }

}
