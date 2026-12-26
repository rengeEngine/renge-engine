//! How the editor's window is arranged on a desktop: Floating tools (the
//! scene left, the inspector right, assets along the bottom, the tools over
//! the 3D view) or Side strip (icons on the left that switch one panel, the
//! tools in the top bar). Both have one slim top bar; every other tool is in
//! the shelf under it (src/studio_ribbon.rs). Scripted runs keep the ribbon.
//!
//! Where panels dock in each is `placement` (src/panels.rs). Each layout
//! keeps its own dock (`UiState::layout_docks`, saved with the layout).

use std::cell::Cell;

use egui::{vec2, Align, Align2, Color32, CornerRadius, Id, Layout, Popup, Rect, Sense, Ui, UiBuilder, Vec2};
use egui_dock::DockState;
use renge_addons::chrome::Role;
use renge_core::{mech, renge_settings as rs};
use renge_engine::theme;

use crate::app::{default_dock_for, Editor, RengeApp, Tab, Tool};
use crate::layout_store::{Layout as Saved, SavedTab};
use crate::panels::{Near, Placement, Spot};
use crate::studio_actions::sub_label;
use crate::studio_ribbon::{ribbon_button, top_icon};
use crate::studio_ui::{menu_rect_key, MENUS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EditorLayout {
    /// Scripted runs: the menu bar, the tabs and the ribbon.
    #[default]
    Ribbon,
    Floating,
    Strip,
}

thread_local! {
    static ACTIVE: Cell<EditorLayout> = const { Cell::new(EditorLayout::Ribbon) };
}

/// The layout on screen (the editor's own thread draws it).
pub fn active() -> EditorLayout {
    ACTIVE.get()
}

pub fn set_active(layout: EditorLayout) {
    ACTIVE.set(layout);
}

/// One of the two slim layouts is on screen.
pub fn slim() -> bool {
    active() != EditorLayout::Ribbon
}

impl EditorLayout {
    pub fn key(self) -> &'static str {
        match self {
            EditorLayout::Ribbon => "ribbon",
            EditorLayout::Floating => "floating",
            EditorLayout::Strip => "strip",
        }
    }

    /// The panels open at first, in the order they're placed.
    pub fn starting_panels(self) -> &'static [Tab] {
        match self {
            EditorLayout::Ribbon => &[Tab::Explorer, Tab::Properties, Tab::Output],
            EditorLayout::Floating => &[Tab::Explorer, Tab::Properties, Tab::Output, Tab::AssetManager],
            EditorLayout::Strip => &[Tab::Explorer, Tab::Properties],
        }
    }

    /// Where a panel docks here, if not where its `PLACEMENTS` row says.
    pub fn placement(self, row: Placement) -> Placement {
        const SIDE: &[Near] = &[Near::TabWith("explorer"), Near::TabWith("asset_manager"), Near::TabWith("terrain_editor")];
        let (spot, near, size) = match (self, row.key) {
            (EditorLayout::Ribbon, _) => return row,
            (_, "explorer") => (Spot::Left, SIDE, mech::EDITOR_SCENE_SHARE),
            (_, "properties") => (Spot::Right, &[][..], mech::EDITOR_INSPECTOR_SHARE),
            (_, "terrain_editor") => (Spot::Left, SIDE, mech::EDITOR_SCENE_SHARE),
            (EditorLayout::Strip, "asset_manager") => (Spot::Left, SIDE, mech::EDITOR_SCENE_SHARE),
            (_, "output") => (Spot::Bottom, &[Near::TabWith("asset_manager")][..], mech::EDITOR_BOTTOM_SHARE),
            (_, "asset_manager") => (Spot::Bottom, row.near, mech::EDITOR_BOTTOM_SHARE),
            _ => return row,
        };
        Placement { spot, near, size, ..row }
    }
}

/// The layout this run should have.
pub fn wanted(ed: &Editor) -> EditorLayout {
    let scripted = cfg!(test) || ed.harness.selftest.is_some() || crate::selftest::running();
    if scripted && std::env::var_os("RENGE_EDITOR_LAYOUT").is_none() {
        return EditorLayout::Ribbon;
    }
    match rs::performance_value("editor_layout") {
        "strip" => EditorLayout::Strip,
        _ => EditorLayout::Floating,
    }
}

/// The saved dock for `layout`, moving the others aside: the file's own dock
/// belongs to the layout it was saved in.
pub fn restore(saved: &mut Saved, layout: EditorLayout) -> Option<DockState<Tab>> {
    let from = saved.editor_layout.take().unwrap_or_else(|| "ribbon".into());
    if from != layout.key() {
        if let Some(dock) = saved.dock.take() {
            saved.layout_docks.insert(from, dock);
        }
        saved.homes.clear();
        saved.dock = saved.layout_docks.remove(layout.key());
    }
    saved.dock()
}

impl RengeApp {
    /// Moves the panels when another layout was picked.
    pub(crate) fn sync_editor_layout(&mut self) {
        let (old, new) = (active(), wanted(&self.ed));
        if old == new {
            return;
        }
        self.ed.ui.layout_docks.insert(old.key().into(), crate::layout_store::saved_dock(&self.dock));
        set_active(new);
        let mut dock = self
            .ed
            .ui
            .layout_docks
            .remove(new.key())
            .map(|d| d.filter_map_tabs(SavedTab::to_tab))
            .filter(|d| d.find_tab(&Tab::Viewport).is_some())
            .unwrap_or_else(|| default_dock_for(self.ed.builtin_tools));
        // Panels in windows of their own stay there; open scripts and running
        // games come along.
        dock.retain_tabs(|t| !self.panels.popped_tabs().any(|p| p == *t));
        let front = self.dock.find_active_focused().map(|(_, t)| *t);
        self.panels.homes.clear();
        let documents: Vec<Tab> =
            self.dock.iter_all_tabs().map(|(_, t)| *t).filter(|t| SavedTab::from_tab(t).is_none()).collect();
        for &t in &documents {
            crate::panels::place(&mut dock, t, &self.panels.homes);
        }
        let front = front.filter(|t| documents.contains(t)).unwrap_or(Tab::Viewport);
        if let Some(at) = dock.find_tab(&front) {
            let _ = dock.set_active_tab(at);
        }
        self.dock = dock;
        self.forget_dock_sizes();
        self.ed.ui.layout_dirty = true;
    }
}

/// Room for one tool, drawn as the ribbon draws it without its label.
fn cell<R>(ui: &mut Ui, show: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = ui.allocate_exact_size(vec2(mech::EDITOR_TOOL_CELL, mech::EDITOR_TOOL_CELL), Sense::hover());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    show(&mut inner)
}

fn gap(ui: &mut Ui, down: bool) {
    let size = if down { vec2(mech::EDITOR_TOOL_CELL, 7.0) } else { vec2(9.0, mech::EDITOR_TOOL_CELL) };
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = if down { vec2(r.width() - 10.0, 1.0) } else { vec2(1.0, r.height() - 12.0) };
    ui.painter().rect_filled(Rect::from_center_size(r.center(), line), 0.0, theme::divider());
}

impl Editor {
    /// The slim top bar, and the shelf with every tool when it's open.
    pub(crate) fn slim_header(&mut self, ui: &mut Ui) {
        crate::editor_chrome::panel(ui, Role::Menu, theme::menu_bar(), |ui, fill| {
            egui::Panel::top("slim_bar")
                .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(6, 3)))
                .show(ui, |ui| self.slim_top_bar(ui))
        });
        if !self.ui.shelf_open {
            self.plugins_tab_hidden();
            self.hud.ribbon_rect = None;
            self.hud.ribbon_layer = None;
            return;
        }
        crate::editor_chrome::panel(ui, Role::Ribbon, theme::panel(), |ui, fill| {
            egui::Panel::top("slim_shelf").frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(6, 4))).show(
                ui,
                |ui| {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    self.paint_ribbon_tabs_studio(ui, row, row.left(), row.right());
                    self.studio_ribbon(ui);
                },
            )
        });
    }

    /// The one bar at the top: the menu and the game's name, the play
    /// buttons in the middle, search and invites on the right.
    pub(crate) fn slim_top_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut chosen: Option<String> = None;
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), mech::EDITOR_BAR_HEIGHT), Sense::hover());
        let mut right_edge = bar.right();
        if crate::window_chrome::enabled() {
            right_edge = ctx.content_rect().right() - crate::window_chrome::WIDTH - 6.0;
            crate::window_chrome::drag(ui, bar);
            if crate::window_chrome::buttons(ui, bar.bottom() - ctx.content_rect().top()) {
                chosen = Some("exit".into());
            }
        }
        let bar = Rect::from_min_max(bar.min, egui::pos2(right_edge, bar.max.y));
        let part = |ui: &mut Ui, rect: Rect, layout: Layout| {
            let mut c = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
            c.spacing_mut().item_spacing = vec2(4.0, 0.0);
            c
        };

        // Right first: the name gives way to it.
        let mut right = part(ui, bar, Layout::right_to_left(Align::Center));
        self.extra_controls(&mut right, false, true);
        let more = top_icon(&mut right, "adjustments-horizontal", theme::text(), true).on_hover_text("Screen and device");
        self.ui_rects.insert("test.device_controls", more.rect);
        Popup::menu(&more).show(|ui| ui.horizontal(|ui| self.device_controls(ui)));
        let color = if self.ui.shelf_open { theme::accent() } else { theme::text() };
        let shelf = top_icon(&mut right, "layout-grid", color, true).on_hover_text("All tools");
        self.ui_rects.insert("shelf.button", shelf.rect);
        if shelf.clicked() {
            self.ui.shelf_open = !self.ui.shelf_open;
        }
        let right_start = right.min_rect().left();

        let mut left = part(ui, bar, Layout::left_to_right(Align::Center));
        self.slim_menu(&mut left, &mut chosen);
        let strip = active() == EditorLayout::Strip;
        if strip {
            gap(&mut left, false);
            left.spacing_mut().item_spacing.x = 0.0;
            self.main_tools(&mut left);
            gap(&mut left, false);
            self.object_tools(&mut left);
            left.add_space(6.0);
            self.snap_chip(&mut left);
        }
        let left_end = left.min_rect().right();

        // The play buttons sit in the middle of the window, or as near as
        // there's room for. (Their width is last frame's.)
        let id = Id::new("slim_play_width");
        let width: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(150.0);
        let lo = left_end + 10.0;
        let hi = (right_start - 10.0 - width).max(lo);
        let x = (bar.center().x - width / 2.0).clamp(lo, hi);
        let pill = Rect::from_min_size(egui::pos2(x, bar.top()), vec2(width, bar.height()));
        ui.painter().rect_filled(pill, 8.0, theme::bg());
        let mut play = part(ui, pill.shrink2(vec2(4.0, 0.0)), Layout::left_to_right(Align::Center));
        // (as tall as its boxes, which would hang low otherwise)
        play.spacing_mut().interact_size.y = 24.0;
        play.set_clip_rect(play.clip_rect().intersect(Rect::everything_left_of(right_start)));
        self.run_buttons(&mut play, true);
        self.run_setup(&mut play);
        self.run_sides(&mut play);
        let used = play.min_rect().width() + 8.0;
        if (used - width).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(id, used));
            ctx.request_repaint();
        }

        let room = Rect::from_min_max(egui::pos2(left_end + if strip { 16.0 } else { 6.0 }, bar.top()), egui::pos2(pill.left() - 8.0, bar.bottom()));
        if room.width() > 40.0 {
            let caption = self.place_caption("");
            let name = caption.strip_suffix(" - Renge Engine").unwrap_or(&caption);
            let mut c = part(ui, room, Layout::left_to_right(Align::Center));
            c.add(egui::Label::new(egui::RichText::new(name).color(theme::text())).selectable(false).truncate());
        }
        if let Some(a) = chosen {
            self.ui_action(&ctx, &a);
        }
    }

    /// The lotus: every menu, each as a submenu.
    fn slim_menu(&mut self, ui: &mut Ui, chosen: &mut Option<String>) {
        let (r, resp) = ui.allocate_exact_size(vec2(42.0, 28.0), Sense::click());
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp));
        if open || resp.hovered() {
            ui.painter().rect_filled(r, 6.0, theme::hover_bg());
        }
        crate::icons::paint_menu_logo(ui.painter(), Rect::from_min_size(r.min + vec2(3.0, 3.0), Vec2::splat(22.0)));
        let arrow = Rect::from_center_size(egui::pos2(r.right() - 9.0, r.center().y), Vec2::splat(11.0));
        renge_engine::ti::paint(ui.painter(), arrow, "chevron-down", theme::text_dim());
        self.ui_rects.insert("menu.button", r);
        let resp = resp.on_hover_text("Menu");
        Popup::menu(&resp).show(|ui| {
            ui.set_min_width(150.0);
            for (title, items) in MENUS {
                let r = ui.menu_button(sub_label(title), |ui| {
                    let max_h = (ui.ctx().content_rect().height() - 68.0).max(160.0);
                    egui::ScrollArea::vertical().id_salt(("slim_menu", *title)).max_height(max_h).show(ui, |ui| {
                        self.menu_items(ui, items, chosen);
                        if *title == "Plugins" {
                            self.plugins_menu_toolbars(ui);
                        }
                        if *title == "Window" {
                            self.window_menu_addon_panels(ui, chosen);
                        }
                    });
                });
                self.ui_rects.insert(menu_rect_key(title), r.response.rect);
            }
        });
    }

    /// Select, move, scale, rotate, transform.
    fn main_tools(&mut self, ui: &mut Ui) {
        let mut act = None;
        let classic = self.builtin_tools.use_classic(rs::BuiltinTool::Draggers);
        for (icon, label, action, tool, key) in [
            ("pointer", "Select", "tool_select", Tool::Select, "tool.select"),
            ("arrows-move", "Move", "tool_move", Tool::Move, "tool.move"),
            ("resize", "Scale", "tool_scale", Tool::Scale, "tool.scale"),
            ("rotate-clockwise-2", "Rotate", "tool_rotate", Tool::Rotate, "tool.rotate"),
            ("transform", "Transform", "transform", Tool::Transform, "tool.transform"),
        ] {
            let on = if classic { self.action_state(action).1 == Some(true) } else { self.tool == tool };
            let r = cell(ui, |ui| self.rb(ui, icon, label, action, on, &mut act));
            self.ui_rects.insert(key, r);
        }
        self.run_tool(ui, act);
    }

    /// Add something, terrain, and the selection's material and color.
    fn object_tools(&mut self, ui: &mut Ui) {
        let mut act = None;
        cell(ui, |ui| {
            let r = ribbon_button(ui, "plus", "Add", false, true);
            self.ui_rects.insert("tools.add", r.rect);
            Popup::menu(&r).show(|ui| {
                ui.set_min_width(130.0);
                for group in [
                    &[
                        ("Block", "part_block"),
                        ("Sphere", "part_sphere"),
                        ("Wedge", "part_wedge"),
                        ("Corner Wedge", "part_corner"),
                        ("Cylinder", "part_cylinder"),
                    ][..],
                    &[("Character", "character"), ("GUI", "gui"), ("Script", "script")],
                    &[("Import Model…", "import_model"), ("Any Object…", "insert_object")],
                ] {
                    if group[0].1 != "part_block" {
                        ui.separator();
                    }
                    for &(label, action) in group {
                        let enabled = self.action_state(action).0;
                        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                            act = Some(action.to_string());
                            ui.close();
                        }
                    }
                    if group[0].1 == "character" {
                        let parts = self.game.doc.selection.iter().any(|r| crate::haze_ui::takes(&self.game.doc, *r));
                        if let Some(place) = ui.menu_button("Haze", |ui| crate::haze_ui::menu(ui, parts)).inner.flatten() {
                            self.insert_haze(place, None);
                        }
                    }
                }
            });
        });
        if active() == EditorLayout::Floating {
            let on = self.action_state("terrain_editor").1 == Some(true);
            cell(ui, |ui| self.rb(ui, "mountain", "Terrain", "terrain_editor", on, &mut act));
        }
        cell(ui, |ui| self.material_quick_button(ui, &mut act));
        cell(ui, |ui| self.color_quick_button(ui));
        self.run_tool(ui, act);
        // (the shelf's Home tab opens the same popup)
        if !self.ui.shelf_open {
            self.ribbon_color_popup(ui.ctx());
        }
    }

    fn run_tool(&mut self, ui: &Ui, act: Option<String>) {
        if let Some(a) = act {
            self.ui_action(ui.ctx(), &a);
        }
    }

    /// "Snap 1": the snapping and dragging settings.
    fn snap_chip(&mut self, ui: &mut Ui) {
        let text = if self.game.snap_move {
            format!("Snap {}", crate::properties::fmt_num(self.game.move_inc as f64))
        } else {
            "Snap off".into()
        };
        let color = if self.game.snap_move { theme::text() } else { theme::text_dim() };
        let r = ui.add(egui::Button::new(egui::RichText::new(text).color(color)).fill(theme::panel()).min_size(vec2(0.0, 26.0)));
        self.ui_rects.insert("tools.snap", r.rect);
        let r = r.on_hover_text("Snapping and dragging");
        Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            self.snap_widget(ui);
            ui.separator();
            self.dragger_menu(ui);
        });
    }

    /// Floating tools, over the 3D view's top left corner.
    pub(crate) fn floating_tools(&mut self, ui: &Ui, view: Rect, selector: Option<Rect>) {
        if active() != EditorLayout::Floating || view.width() < 160.0 || view.height() < 120.0 {
            return;
        }
        let ctx = ui.ctx().clone();
        let frame = egui::Frame::new()
            .fill(theme::panel())
            .stroke((1.0, theme::divider()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(4);
        // Two columns where one wouldn't fit.
        let short = view.height() < mech::EDITOR_TOOL_CELL * 10.0 + 40.0;
        egui::Area::new(Id::new("floating_tools")).fixed_pos(view.min + vec2(10.0, 10.0)).constrain_to(view).show(&ctx, |ui| {
            frame.show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if short {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| self.main_tools(ui));
                        ui.vertical(|ui| self.object_tools(ui));
                    });
                } else {
                    self.main_tools(ui);
                    gap(ui, true);
                    self.object_tools(ui);
                }
            });
        });
        let right = selector.map_or(view.right(), |r| r.left()) - 10.0;
        if right - view.left() > 220.0 {
            egui::Area::new(Id::new("floating_snap"))
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(egui::pos2(right, view.top() + 10.0))
                .constrain_to(view)
                .show(&ctx, |ui| self.snap_chip(ui));
        }
    }

    /// Side strip: the icons at the window's left edge. The upper ones share
    /// one panel; the lower ones open their own.
    pub(crate) fn side_strip(&mut self, ui: &mut Ui) {
        const SIDE: [(Tab, &str, &str); 3] = [
            (Tab::Explorer, "list-tree", "Scene"),
            (Tab::AssetManager, "folders", "Assets"),
            (Tab::TerrainEditor, "mountain", "Terrain"),
        ];
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        let button = |ui: &mut Ui, icon: &str, label: &str, on: bool| {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(mech::EDITOR_STRIP_CELL), Sense::click());
            let color = if on {
                ui.painter().rect_filled(r, 8.0, theme::accent());
                on_accent()
            } else {
                if resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, theme::hover_bg());
                }
                theme::text_dim()
            };
            renge_engine::ti::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(20.0)), icon, color);
            resp.on_hover_text(label)
        };
        for (tab, icon, label) in SIDE {
            let on = self.ui.panels_open.contains(open_name(tab));
            let resp = button(ui, icon, label, on);
            self.ui_rects.insert(strip_key(tab), resp.rect);
            if resp.clicked() {
                // The new one joins the open one's place before that closes,
                // so the column keeps its width.
                self.ui.panel_requests.push((tab, Some(!on)));
                if !on {
                    let popped = |t: Tab| self.ui.popped.iter().any(|(_, tabs)| tabs.contains(&t));
                    let others: Vec<_> = SIDE.iter().map(|s| s.0).filter(|&t| t != tab && !popped(t)).collect();
                    self.ui.panel_requests.extend(others.into_iter().map(|t| (t, Some(false))));
                }
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
            if button(ui, "settings", "Game Settings", self.cloud.settings_open).clicked() {
                self.ui_action(ui.ctx(), "experience_settings");
            }
            for (tab, icon, label) in [(Tab::Output, "terminal-2", "Output"), (Tab::Properties, "list-details", "Inspector")] {
                let on = self.ui.panels_open.contains(open_name(tab));
                let resp = button(ui, icon, label, on);
                self.ui_rects.insert(strip_key(tab), resp.rect);
                if resp.clicked() {
                    self.ui.panel_requests.push((tab, None));
                }
            }
        });
    }
}

/// The name `UiState::panels_open` knows a panel by.
fn open_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Explorer => "Explorer",
        Tab::Properties => "Properties",
        other => other.title(),
    }
}

fn strip_key(tab: Tab) -> &'static str {
    match tab {
        Tab::Explorer => "strip.scene",
        Tab::AssetManager => "strip.assets",
        Tab::TerrainEditor => "strip.terrain",
        Tab::Output => "strip.output",
        _ => "strip.inspector",
    }
}

/// Black or white, whichever reads better on the accent color.
pub(crate) fn on_accent() -> Color32 {
    let a = theme::accent();
    let light = 0.299 * a.r() as f32 + 0.587 * a.g() as f32 + 0.114 * a.b() as f32;
    if light > 140.0 { Color32::from_rgb(24, 18, 24) } else { Color32::WHITE }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_store::saved_dock;

    fn dock(layout: EditorLayout) -> DockState<Tab> {
        set_active(layout);
        let d = default_dock_for(Default::default());
        set_active(EditorLayout::Ribbon);
        d
    }

    fn together(d: &DockState<Tab>, a: Tab, b: Tab) -> bool {
        d.find_tab(&a).unwrap().node == d.find_tab(&b).unwrap().node
    }

    #[test]
    fn each_layout_starts_with_its_own_panels() {
        let a = dock(EditorLayout::Floating);
        assert!(together(&a, Tab::Output, Tab::AssetManager));
        assert!(!together(&a, Tab::Explorer, Tab::Properties));
        let d = dock(EditorLayout::Strip);
        assert!(d.find_tab(&Tab::Output).is_none() && d.find_tab(&Tab::AssetManager).is_none());
        for d in [&a, &d] {
            let edge = |t| crate::panels::measure_panel_edge_size(d, t).map(|(s, _)| s);
            set_active(EditorLayout::Floating);
            assert_eq!(edge(Tab::Explorer), Some(Spot::Left));
            assert_eq!(edge(Tab::Properties), Some(Spot::Right));
            set_active(EditorLayout::Ribbon);
        }
    }

    #[test]
    fn side_strip_panels_take_the_scene_lists_place() {
        let mut d = dock(EditorLayout::Strip);
        set_active(EditorLayout::Strip);
        crate::panels::place(&mut d, Tab::AssetManager, &Default::default());
        crate::panels::place(&mut d, Tab::TerrainEditor, &Default::default());
        set_active(EditorLayout::Ribbon);
        assert!(together(&d, Tab::Explorer, Tab::AssetManager) && together(&d, Tab::Explorer, Tab::TerrainEditor));
    }

    /// A dock saved in one layout never shows up in another, and comes back.
    #[test]
    fn a_saved_dock_stays_with_its_layout() {
        let mut saved = Saved { dock: Some(saved_dock(&dock(EditorLayout::Ribbon))), ..Default::default() };
        assert!(restore(&mut saved, EditorLayout::Floating).is_none());
        let floating = saved_dock(&dock(EditorLayout::Floating));
        let mut saved = Saved { dock: Some(floating), editor_layout: Some("floating".into()), layout_docks: saved.layout_docks, ..Default::default() };
        let mut same = saved.clone();
        assert!(restore(&mut same, EditorLayout::Floating).unwrap().find_tab(&Tab::AssetManager).is_some());
        assert!(restore(&mut saved, EditorLayout::Ribbon).unwrap().find_tab(&Tab::AssetManager).is_none());
        assert!(saved.layout_docks.contains_key("floating"));
    }
}
