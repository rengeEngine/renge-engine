//! Explorer: the instance tree, as Studio's :
//! siblings in Studio's order (ReflectionMetadata ExplorerOrder, then name),
//! selection with Ctrl / Shift-click and the arrow keys, rename (F2), drag
//! and drop with an above / into / below indicator (several objects at once,
//! auto-scroll at the edges, auto-expand on hover), a "+" on the hovered row
//! that opens Insert Object for that object, and Studio's context menu.

mod query;
mod search;

use std::collections::HashSet;
use renge_core::time::Instant;

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rbx_dom_weak::types::Ref;

use crate::app::Editor;
use renge_core::doc::{DocKind, Document};
use crate::icons;
use renge_engine::theme;

/// Studio's ExplorerNodeRow.ClassIconTint preserves hue but supplies the
/// theme's saturation and value. Remapping the byte range directly gives
/// the same result without an RGB -> HSV -> RGB round trip.
fn folder_icon_tint(inst: &rbx_dom_weak::Instance, dark: bool) -> Option<Color32> {
    if inst.class.as_str() != "Folder" {
        return None;
    }
    let rgb = match inst.properties.get(&renge_core::doc::key("IconTint"))? {
        rbx_types::Variant::Color3(c) => renge_core::doc::folder_icon_rgb(*c),
        rbx_types::Variant::Color3uint8(c) => [c.r, c.g, c.b],
        _ => return None,
    };
    let [r, g, b] = rgb;
    let min = r.min(g).min(b);
    let range = r.max(g).max(b) - min;
    if range == 0 {
        return None;
    }
    let (lo, hi) = if dark { (127., 250.) } else { (84., 231.) };
    let scale = (hi - lo) / range as f32;
    let [r, g, b] = rgb.map(|c| (lo + (c - min) as f32 * scale).round() as u8);
    Some(Color32::from_rgb(r, g, b))
}

const ROW_H: f32 = 20.0;
const INDENT: f32 = 14.0;

#[inline]
fn explorer_row_h() -> f32 {
    ROW_H
}
/// Hovering a collapsed row this long while dragging expands it.
const AUTO_EXPAND_S: f32 = 0.6;

fn relative_luminance(c: Color32) -> f32 {
    let lin = |ch: u8| {
        let s = ch as f32 / 255.0;
        if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn contrast_fg_pair(bg: Color32, preferred: Color32, fallback: Color32) -> Color32 {
    if contrast_ratio(preferred, bg) >= contrast_ratio(fallback, bg) {
        preferred
    } else {
        fallback
    }
}

/// High-contrast foreground for text/icons drawn over `bg` (e.g. `theme::select_bg()`
/// or `theme::active_tab()`). Picks whichever of `theme::selection_text()` and
/// `theme::text()` has higher WCAG contrast so pale light-theme selection fills
/// (like `#cce2ff`) render crisp dark text instead of illegible white.
#[inline]
fn contrast_fg(bg: Color32) -> Color32 {
    contrast_fg_pair(bg, theme::selection_text(), theme::text())
}

fn selection_dim_fg_for(bg: Color32, preferred: Color32, fallback: Color32, dim: Color32) -> Color32 {
    if contrast_ratio(dim, bg) >= 4.5 {
        dim
    } else {
        let fg = contrast_fg_pair(bg, preferred, fallback);
        Color32::from_rgb(
            (fg.r() as f32 * 0.78 + bg.r() as f32 * 0.22).round() as u8,
            (fg.g() as f32 * 0.78 + bg.g() as f32 * 0.22).round() as u8,
            (fg.b() as f32 * 0.78 + bg.b() as f32 * 0.22).round() as u8,
        )
    }
}

/// Secondary/muted foreground on a selection fill (caret arrows, hidden-GUI rows,
/// empty-name placeholders) guaranteed to stay legible on both light and dark fills.
#[inline]
fn selection_dim_fg(bg: Color32) -> Color32 {
    selection_dim_fg_for(bg, theme::selection_text(), theme::text(), theme::text_dim())
}

/// Subtle translucent surface for action chips / addon badges drawn on `bg`.
#[inline]
fn selection_chip_bg(bg: Color32, alpha: u8) -> Color32 {
    if relative_luminance(bg) > 0.35 {
        Color32::from_rgba_unmultiplied(15, 23, 42, alpha)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
    }
}
/// Dragging within this many points of the list's top or bottom scrolls it.
const AUTO_SCROLL_EDGE: f32 = 24.0;

/// Cache key for `ExplorerState::rows_cache`. Includes service visibility
/// settings so toggling "Show Hidden Objects in Explorer" (or Core/Plugin GUI
/// visibility) in Studio Settings refreshes Explorer immediately.
#[derive(PartialEq, Eq)]
struct ExplorerRowsKey {
    doc_id: u64,
    rev: u64,
    expanded: u64,
    filter: String,
    prefs: crate::service_visibility::Prefs,
    have_meta: bool,
}

#[derive(Default)]
pub struct ExplorerState {
    pub expanded: HashSet<Ref>,
    pub renaming: Option<(Ref, String)>,
    /// Select the entire name on the first frame the rename TextEdit is drawn.
    rename_select_all: bool,
    /// Frames after starting a rename during which focus-loss/outside-press
    /// checks are suppressed so touch buttons don't immediately commit/cancel.
    rename_grace: u8,
    pub filter: String,
    search: search::SearchState,
    pub scroll_to: Option<Ref>,
    anchor: Option<Ref>,
    /// Scroll offset and visible height from the last frame.
    offset: f32,
    view_h: f32,
    /// Rows fully inside the visible area last frame (the self-test reads it).
    pub visible: Vec<Ref>,
    /// Row rects on screen last frame and their "+" buttons (the self-test).
    pub row_rects: Vec<(Ref, Rect)>,
    pub plus_rect: Option<(Ref, Rect)>,
    /// The Explorer has the keyboard (last click was in it): arrows move the selection.
    pub focused: bool,
    /// Drag hover: the row and when the pointer arrived (auto-expand).
    drag_hover: Option<(Ref, Instant)>,
    /// Flattened rows and what they were built from (doc id, tree revision,
    /// expanded-set fingerprint, filter, service visibility prefs).
    rows_cache: Option<(ExplorerRowsKey, std::rc::Rc<Vec<(Ref, usize)>>)>,
    /// While searching: ancestors of a match, drawn open (caret down).
    forced_open: HashSet<Ref>,
    /// Direct hits only, excluding ancestors shown for context.
    pub(super) matches: HashSet<Ref>,
    /// The search text last frame (clearing it reveals the selection).
    last_filter: String,
}

impl ExplorerState {
}

/// Order-independent fingerprint of the expanded set.
pub(crate) fn expanded_key(st: &ExplorerState) -> u64 {
    use std::hash::{Hash, Hasher};
    st.expanded.iter().fold(st.expanded.len() as u64, |acc, r| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        r.hash(&mut h);
        acc ^ h.finish()
    })
}

/// Drag payload: the instances being dragged.
#[derive(Clone)]
pub struct DragRefs(pub Vec<Ref>);

/// An Explorer drag of instances is under way (also on the frame it is let
/// go; egui drops the payload on Escape). Plugin widgets hear it as a
/// PluginDrag* drag (plugin_host/widgets_ui.rs `explorer_drag_widget`).
pub fn explorer_drag_active(ctx: &egui::Context) -> bool {
    egui::DragAndDrop::has_payload_of_type::<DragRefs>(ctx)
}

/// The instances currently being dragged from Explorer, if any.
pub fn explorer_drag_refs(ctx: &egui::Context) -> Option<Vec<Ref>> {
    egui::DragAndDrop::payload::<DragRefs>(ctx).map(|p| p.0.clone())
}

/// Where a drop lands relative to the row under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drop {
    Above,
    Into,
    Below,
}

impl ExplorerState {
    /// Studio opens a place with every service collapsed (Workspace too);
    /// a model file shows its contents.
    pub fn expand_defaults(&mut self, doc: &Document) {
        if doc.kind == DocKind::Model {
            self.expanded.insert(doc.dom.root_ref());
        }
    }

    /// Expands every collapsed ancestor of `r`.
    pub fn expand_ancestors(&mut self, doc: &Document, r: Ref) {
        let mut cur = doc.dom.get_by_ref(r).map(|i| i.parent());
        while let Some(p) = cur {
            if p.is_none() {
                break;
            }
            self.expanded.insert(p);
            cur = doc.dom.get_by_ref(p).map(|i| i.parent());
        }
    }

    /// Starts an inline rename of `r`, expanding its ancestors, scrolling it
    /// into view, and marking the rename field to focus + select all text.
    pub fn start_rename(&mut self, doc: &Document, r: Ref) -> bool {
        let Some(name) = doc.dom.get_by_ref(r).map(|i| i.name.clone()) else {
            return false;
        };
        self.expand_ancestors(doc, r);
        self.renaming = Some((r, name));
        self.rename_select_all = true;
        self.rename_grace = 2;
        self.scroll_to = Some(r);
        true
    }
}

enum RenameOutcome {
    Editing,
    Cancelled,
    Committed(String),
}

fn explorer_rename_edit(state: &mut ExplorerState, ui: &mut egui::Ui, r: Ref, edit_rect: Rect) -> RenameOutcome {
    let edit_id = egui::Id::new(("explorer_rename_edit", r));
    let mut text = state.renaming.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
    if state.rename_select_all {
        ui.ctx().memory_mut(|m| m.request_focus(edit_id));
        let mut st = egui::text_edit::TextEditState::load(ui.ctx(), edit_id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        )));
        st.store(ui.ctx(), edit_id);
        state.rename_select_all = false;
    }
    let edit = ui.put(
        edit_rect,
        egui::TextEdit::singleline(&mut text)
            .id(edit_id)
            .margin(Vec2::new(2.0, 0.0)),
    );
    let grace = state.rename_grace > 0;
    if grace {
        state.rename_grace -= 1;
    }
    // A press anywhere else (the 3D view included, which egui's focus
    // never sees) ends the rename and keeps the new name, as in Studio.
    let clicked_out = !grace
        && ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !edit_rect.contains(p))
        });
    if grace || edit.clicked() {
        edit.request_focus();
    }
    if edit.clicked() {
    }
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if esc {
        state.renaming = None;
        state.rename_select_all = false;
        ui.ctx().memory_mut(|m| m.surrender_focus(edit_id));
        RenameOutcome::Cancelled
    } else if enter || (!grace && (edit.lost_focus() || clicked_out)) {
        state.rename_select_all = false;
        RenameOutcome::Committed(text)
    } else {
        state.renaming = Some((r, text));
        RenameOutcome::Editing
    }
}

/// Studio's sibling order: ReflectionMetadata ExplorerOrder (an int on
/// ReflectionMetadataClass, category "Reflection", registered by
///), then the name A–Z (measured in an offline Studio).
fn sorted_children(doc: &Document, r: Ref) -> Vec<Ref> {
    let Some(inst) = doc.dom.get_by_ref(r) else {
        return Vec::new();
    };
    // DataModel children: only the services Studio's Explorer lists
    // (crate::service_visibility); the rest stay in the DataModel.
    let listed: Option<HashSet<Ref>> = (r == doc.dom.root_ref()).then(|| {
        crate::service_visibility::listed_root_children(doc, crate::service_visibility::Prefs::current())
            .into_iter()
            .collect()
    });
    let mut kids: Vec<(i32, String, Ref)> = inst
        .children()
        .iter()
        .filter(|c| listed.as_ref().is_none_or(|l| l.contains(c)))
        .filter_map(|c| doc.dom.get_by_ref(*c))
        // Beta opt-ins gate creation. Existing objects must stay reachable
        // so users can inspect and remove publish blockers such as UIBlur.
        .map(|i| (crate::studio_panels::explorer_order(i.class.as_str()), i.name.to_lowercase(), i.referent()))
        .collect();
    kids.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    kids.into_iter().map(|(_, _, r)| r).collect()
}

/// Rows under `r` as the user expanded them.
fn flatten_open(doc: &Document, st: &ExplorerState, r: Ref, depth: usize, rows: &mut Vec<(Ref, usize)>) {
    let mut stack: Vec<(Ref, usize)> = sorted_children(doc, r).into_iter().rev().map(|r| (r, depth)).collect();
    while let Some((r, depth)) = stack.pop() {
        rows.push((r, depth));
        if st.expanded.contains(&r) {
            for c in sorted_children(doc, r).into_iter().rev() {
                stack.push((c, depth + 1));
            }
        }
    }
}

/// The rows to draw, and (while searching) the ancestors drawn open.
/// Searching keeps the tree: every match shows under its whole parent
/// chain, like Studio's filtered Explorer.
fn flatten(doc: &Document, st: &ExplorerState) -> (Vec<(Ref, usize)>, HashSet<Ref>, HashSet<Ref>) {
    let mut rows = Vec::new();
    let root = doc.dom.root_ref();
    let filter = st.filter.trim();
    if filter.is_empty() {
        flatten_open(doc, st, root, 0, &mut rows);
        return (rows, HashSet::new(), HashSet::new());
    }
    let mut matches = HashSet::new();
    let Some(query) = query::Query::parse(filter) else {
        return (rows, HashSet::new(), matches);
    };
    let mut ancestors: HashSet<Ref> = HashSet::new();
    // Search only the branches Explorer can display. The DOM also holds
    // plugin internals and transient selection adornments under hidden services.
    let mut pending = sorted_children(doc, root);
    while let Some(r) = pending.pop() {
        let Some(inst) = doc.dom.get_by_ref(r) else { continue };
        pending.extend_from_slice(inst.children());
        if !query.matches(doc, inst) {
            continue;
        }
        matches.insert(r);
        let mut p = inst.parent();
        while p.is_some() && p != root && ancestors.insert(p) {
            p = doc.dom.get_by_ref(p).map(|i| i.parent()).unwrap_or_else(Ref::none);
        }
    }
    fn walk(
        doc: &Document,
        st: &ExplorerState,
        show: &HashSet<Ref>,
        ancestors: &HashSet<Ref>,
        r: Ref,
        depth: usize,
        rows: &mut Vec<(Ref, usize)>,
    ) {
        for c in sorted_children(doc, r) {
            if !show.contains(&c) && !ancestors.contains(&c) {
                continue;
            }
            rows.push((c, depth));
            if ancestors.contains(&c) {
                walk(doc, st, show, ancestors, c, depth + 1, rows);
            } else if st.expanded.contains(&c) {
                // A match the user opened shows all it holds.
                flatten_open(doc, st, c, depth + 1, &mut *rows);
            }
        }
    }
    walk(doc, st, &matches, &ancestors, root, 0, &mut rows);
    (rows, ancestors, matches)
}

impl Editor {
    pub fn explorer_ui(&mut self, ui: &mut egui::Ui) {
        let inspected = self
            .game
            .play
            .as_ref()
            .filter(|p| p.multi_window)
            .and_then(|p| p.inspected_client)
            .filter(|&idx| {
                self.game
                    .play
                    .as_ref()
                    .is_some_and(|p| idx < p.client_windows.len())
            });
        if let Some(idx) = inspected {
            if let Some(p) = self.game.play.as_mut() {
                std::mem::swap(&mut self.game.doc, &mut p.client_windows[idx].doc);
            }
        }
        self.explorer_ui_inner(ui);
        if let Some(idx) = inspected {
            if let Some(p) = self.game.play.as_mut() {
                if idx < p.client_windows.len() {
                    std::mem::swap(&mut self.game.doc, &mut p.client_windows[idx].doc);
                }
            }
        }
    }

    fn explorer_ui_inner(&mut self, ui: &mut egui::Ui) {
        let _p = renge_core::bench::scope("explorer_build");
        // The keyboard belongs to the Explorer after a click in it.
        let panel = ui.max_rect();
        if let Some(p) = ui.input(|i| if i.pointer.any_pressed() { i.pointer.press_origin() } else { None }) {
            self.explorer.focused = panel.contains(p);
        }
        // During Play: which DataModel to inspect.
        if let Some((showing, client_count, viewed_client, multi_client, multi_window, inspected_client, client_names)) = self
            .game
            .play
            .as_ref()
            .filter(|p| p.mode == renge_engine::runtime::RunMode::Play)
            .map(|p| {
                (
                    p.showing,
                    p.client_count,
                    p.viewed_client,
                    p.multi_client,
                    p.multi_window,
                    p.inspected_client,
                    p.client_names.clone(),
                )
            })
        {
            use renge_engine::runtime::Side;
            if multi_window || multi_client || client_count > 1 {
                let selected_label = if multi_window {
                    match inspected_client.filter(|&i| i < client_count) {
                        Some(idx) => client_names
                            .get(idx)
                            .cloned()
                            .unwrap_or_else(|| format!("Player{}", idx + 1)),
                        None => "Server".to_string(),
                    }
                } else if showing == Side::Server {
                    "Server".to_string()
                } else {
                    client_names
                        .get(viewed_client)
                        .cloned()
                        .unwrap_or_else(|| format!("Player{}", viewed_client + 1))
                };
                let mut pick_server = false;
                let mut pick_client: Option<usize> = None;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("View").small().color(theme::text_dim()));
                    let r = egui::ComboBox::from_id_salt("explorer_play_view_picker")
                        .width(108.0)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            let is_srv = if multi_window {
                                inspected_client.is_none()
                            } else {
                                showing == Side::Server
                            };
                            if ui
                                .selectable_label(is_srv, "Server")
                                .on_hover_text("The server's DataModel: Scripts, ServerAssets, physics")
                                .clicked()
                                && !is_srv
                            {
                                pick_server = true;
                            }
                            for idx in 0..client_count {
                                let label = client_names
                                    .get(idx)
                                    .cloned()
                                    .unwrap_or_else(|| format!("Player{}", idx + 1));
                                let active = if multi_window {
                                    inspected_client == Some(idx)
                                } else {
                                    showing == Side::Client && viewed_client == idx
                                };
                                if ui
                                    .selectable_label(active, &label)
                                    .on_hover_text(format!("{label}'s client DataModel"))
                                    .clicked()
                                    && !active
                                {
                                    pick_client = Some(idx);
                                }
                            }
                        })
                        .response;
                    self.ui_rects.insert("view.server", r.rect);
                    self.ui_rects.insert("view.client", r.rect);
                });
                if pick_server {
                    if multi_window {
                        if let Some(p) = self.game.play.as_mut() {
                            p.inspected_client = None;
                        }
                    } else {
                        self.show_play_side(Side::Server);
                    }
                } else if let Some(idx) = pick_client {
                    if multi_window {
                        if let Some(p) = self.game.play.as_mut() {
                            p.inspected_client = Some(idx);
                        }
                    } else {
                        self.show_play_client(idx);
                    }
                }
            } else {
                let mut pick = showing;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("View").small().color(theme::text_dim()));
                    let r = ui
                        .selectable_value(&mut pick, Side::Server, "Server")
                        .on_hover_text("The server's DataModel: Scripts, ServerAssets, physics");
                    self.ui_rects.insert("view.server", r.rect);
                    let r = ui
                        .selectable_value(&mut pick, Side::Client, "Client")
                        .on_hover_text("The client's DataModel: what replicated, plus LocalScript changes");
                    self.ui_rects.insert("view.client", r.rect);
                });
                if pick != showing {
                    self.show_play_side(pick);
                }
            }
        }
        self.explorer_search(ui);
        // Clearing the search keeps what was picked in it in view.
        if renge_core::renge_settings::explorer_expand_selection()
            && self.explorer.filter.trim().is_empty() && !self.explorer.last_filter.trim().is_empty() {
            let sel = self.game.doc.selection.clone();
            for &s in &sel {
                self.explorer.expand_ancestors(&self.game.doc, s);
            }
            if let Some(&last) = sel.last() {
                self.explorer.scroll_to = Some(last);
            }
        }
        if self.explorer.last_filter != self.explorer.filter {
            self.explorer.last_filter = self.explorer.filter.clone();
        }
        ui.add_space(2.0);
        let prefs = crate::service_visibility::Prefs::current();
        if prefs.show_hidden && self.game.play.is_none() {
            self.game.doc.ensure_explorer_hidden_services();
        }
        let key = ExplorerRowsKey {
            doc_id: self.game.doc.id,
            rev: if self.explorer.filter.contains(['=', '<', '>', ':']) {
                self.game.doc.revision
            } else {
                self.game.doc.tree_revision
            },
            expanded: expanded_key(&self.explorer),
            filter: self.explorer.filter.clone(),
            prefs,
            have_meta: !crate::studio_panels::class_meta().is_empty(),
        };
        let rows = match &self.explorer.rows_cache {
            Some((k, rows)) if *k == key => rows.clone(),
            _ => {
                let _p = renge_core::bench::scope("explorer_rebuild");
                let (rows, forced, matches) = flatten(&self.game.doc, &self.explorer);
                self.explorer.matches = matches;
                let rows = std::rc::Rc::new(rows);
                self.explorer.forced_open = forced;
                self.explorer.rows_cache = Some((key, rows.clone()));
                rows
            }
        };
        self.explorer_search_results(ui, &rows);
        if self.explorer.focused
            && self.explorer.renaming.is_none()
            && !ui.ctx().egui_wants_keyboard_input()
            && !self.plugin_ui.has_text_focus()
        {
            self.explorer_keys(ui, &rows);
        }
        // show_rows spaces rows by row height + item spacing: zero the
        // spacing so row i sits exactly at i * ROW_H.
        ui.spacing_mut().item_spacing.y = 0.0;
        let dragging = egui::DragAndDrop::has_payload_of_type::<DragRefs>(ui.ctx());
        let mut scroll = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("explorer_scroll");
        if dragging {
            scroll = scroll.scroll_source(egui::scroll_area::ScrollSource {
                scroll_bar: true,
                drag: egui::scroll_area::DragScroll::Never,
                mouse_wheel: true,
            });
        }
        let row_h = explorer_row_h();
        if let Some(target) = self.explorer.scroll_to.take() {
            if let Some(idx) = rows.iter().position(|(r, _)| *r == target) {
                let view_h = if self.explorer.view_h > 0.0 { self.explorer.view_h } else { ui.available_height() };
                let cur = self.explorer.offset;
                let y = idx as f32 * row_h;
                if y < cur || y + row_h > cur + view_h {
                    scroll = scroll.vertical_scroll_offset((y - view_h * 0.4).max(0.0));
                }
            }
        }
        let mut actions: Vec<RowAction> = Vec::new();
        let mut drawn: Vec<(Ref, Rect)> = Vec::new();
        self.explorer.plus_rect = None;
        let out = scroll.show_rows(ui, row_h, rows.len(), |ui, range| {
            // Dragging near the top or bottom edge scrolls the list.
            if dragging {
                let clip = ui.clip_rect();
                if let Some(p) = ui.ctx().pointer_hover_pos().or_else(|| ui.ctx().pointer_interact_pos()) {
                    if clip.x_range().contains(p.x) {
                        if p.y < clip.min.y + AUTO_SCROLL_EDGE && p.y > clip.min.y - AUTO_SCROLL_EDGE {
                            ui.scroll_with_delta(Vec2::new(0.0, 6.0));
                        } else if p.y > clip.max.y - AUTO_SCROLL_EDGE && p.y < clip.max.y + AUTO_SCROLL_EDGE {
                            ui.scroll_with_delta(Vec2::new(0.0, -6.0));
                        }
                    }
                }
            }
            for i in range {
                let (r, depth) = rows[i];
                let top = ui.cursor().min.y;
                self.explorer_row(ui, r, depth, row_h, &mut actions);
                drawn.push((r, Rect::from_min_max(egui::pos2(ui.min_rect().min.x, top), egui::pos2(ui.max_rect().max.x, top + row_h))));
                self.hud.explorer_rows += 1;
            }
            // Space below the rows accepts drops onto the default parent.
            let rest = ui.available_rect_before_wrap();
            if rest.height() > 4.0 {
                let resp = ui.allocate_rect(rest, Sense::click());
                if egui::DragAndDrop::has_payload_of_type::<DragRefs>(ui.ctx()) {
                    if let Some(p) = resp.dnd_release_payload::<DragRefs>() {
                        actions.push(RowAction::Reparent(p.0.clone(), self.game.doc.default_parent()));
                    }
                }
                if resp.clicked() {
                    actions.push(RowAction::ClearSelection);
                }
            }
        });
        if dragging {
            ui.ctx().request_repaint();
        } else {
            self.explorer.drag_hover = None;
        }
        self.explorer.offset = out.state.offset.y;
        self.explorer.view_h = out.inner_rect.height();
        let (vis_top, vis_bottom) = (out.inner_rect.min.y, out.inner_rect.max.y);

        self.explorer.row_rects = drawn.clone();
        self.explorer.visible = drawn
            .into_iter()
            .filter(|(_, r)| r.min.y >= vis_top - 0.5 && r.max.y <= vis_bottom + 0.5)
            .map(|(r, _)| r)
            .collect();
        for a in actions {
            self.apply_row_action(a, &rows);
        }
        if self.explorer.rename_select_all {
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn start_explorer_rename(&mut self, r: Ref) {
        if self.explorer.start_rename(&self.game.doc, r) {
        }
    }

    /// Arrow keys: Up / Down move the selection (Shift extends it), Left
    /// collapses or goes to the parent, Right expands or goes to the first child.
    fn explorer_keys(&mut self, ui: &egui::Ui, rows: &[(Ref, usize)]) {
        use egui::Key;
        let (up, down, left, right, shift) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.modifiers.shift,
            )
        });
        if !(up || down || left || right) {
            return;
        }
        let cur = self.game.doc.selection.last().copied();
        let idx = cur.and_then(|c| rows.iter().position(|(r, _)| *r == c));
        if up || down {
            let next = match idx {
                Some(i) if up => i.saturating_sub(1),
                Some(i) => (i + 1).min(rows.len().saturating_sub(1)),
                None => 0,
            };
            if let Some((r, _)) = rows.get(next) {
                let r = *r;
                if shift {
                    let anchor = self.explorer.anchor.unwrap_or(r);
                    if let (Some(a), Some(b)) = (rows.iter().position(|(x, _)| *x == anchor), Some(next)) {
                        let (lo, hi) = (a.min(b), a.max(b));
                        let mut sel: Vec<Ref> = rows[lo..=hi].iter()
                            .filter(|(x, _)| self.explorer.filter.trim().is_empty() || self.explorer.matches.contains(x))
                            .map(|(x, _)| *x).collect();
                        // (the moving end last: it is the one the next arrow moves)
                        sel.retain(|x| *x != r);
                        sel.push(r);
                        self.game.doc.selection = sel;
                    }
                } else {
                    self.game.doc.selection = vec![r];
                    self.explorer.anchor = Some(r);
                }
                self.explorer.scroll_to = Some(r);
            }
            return;
        }
        let Some(c) = cur else {
            return;
        };
        let has_kids = self.game.doc.dom.get_by_ref(c).is_some_and(|i| !i.children().is_empty());
        if left {
            if self.explorer.expanded.contains(&c) {
                self.explorer.expanded.remove(&c);
            } else if let Some(p) = self.game.doc.dom.get_by_ref(c).map(|i| i.parent()) {
                if p != self.game.doc.dom.root_ref() && !p.is_none() {
                    self.game.doc.selection = vec![p];
                    self.explorer.anchor = Some(p);
                    self.explorer.scroll_to = Some(p);
                }
            }
        } else if right && has_kids {
            if !self.explorer.expanded.contains(&c) {
                self.explorer.expanded.insert(c);
            } else if let Some(first) = sorted_children(&self.game.doc, c).first() {
                self.game.doc.selection = vec![*first];
                self.explorer.anchor = Some(*first);
                self.explorer.scroll_to = Some(*first);
            }
        }
    }

    fn explorer_row(&mut self, ui: &mut egui::Ui, r: Ref, depth: usize, row_h: f32, actions: &mut Vec<RowAction>) {
        let Some(inst) = self.game.doc.dom.get_by_ref(r) else {
            return;
        };
        let name = inst.name.clone();
        let class = inst.class.to_string();
        let tint = folder_icon_tint(inst, theme::is_dark());
        let shape = self.game.doc.prop(r, "Shape").and_then(|v| match v {
            rbx_types::Variant::Enum(e) => Some(e.to_u32()),
            rbx_types::Variant::EnumItem(e) => Some(e.value),
            _ => None,
        });
        let parent = inst.parent();
        let has_children = !inst.children().is_empty();
        let selected = self.selection_contains(r);
        let expanded = self.explorer.expanded.contains(&r) || self.explorer.forced_open.contains(&r);

        let row_sense = Sense::click_and_drag();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), row_sense);
        let painter = ui.painter_at(rect);
        // Drag over this row: above / into / below by the pointer's height.
        let drag_pos = ui.ctx().pointer_hover_pos().or_else(|| ui.ctx().pointer_interact_pos());
        let drag_over_row = egui::DragAndDrop::has_payload_of_type::<DragRefs>(ui.ctx())
            && (resp.contains_pointer() || drag_pos.is_some_and(|p| rect.contains(p)));
        let drop = drag_over_row.then(|| {
            if depth == 0 {
                return Drop::Into;
            }
            let y = drag_pos.map_or(rect.center().y, |p| p.y);
            let t = (y - rect.min.y) / rect.height();
            if t < 0.25 {
                Drop::Above
            } else if t > 0.75 && !expanded {
                Drop::Below
            } else {
                Drop::Into
            }
        });
        let sel_bg = theme::select_bg();
        let sel_fg = contrast_fg(sel_bg);
        let sel_dim_fg = selection_dim_fg(sel_bg);
        let sel_is_light = relative_luminance(sel_bg) > 0.35;
        if selected {
            painter.rect_filled(rect, 0.0, sel_bg);
        } else if resp.hovered() || drop.is_some() {
            painter.rect_filled(rect, 0.0, theme::hover_bg());
        }
        // Team Create remote collaborator selection highlight in Explorer.
        if let Some((peer_name, peer_col)) = self.live_peer_selecting(r) {
            let c32 = Color32::from_rgb(
                (peer_col[0].clamp(0.0, 1.0) * 255.0) as u8,
                (peer_col[1].clamp(0.0, 1.0) * 255.0) as u8,
                (peer_col[2].clamp(0.0, 1.0) * 255.0) as u8,
            );
            let tint = Color32::from_rgba_unmultiplied(c32.r(), c32.g(), c32.b(), 28);
            if !selected {
                painter.rect_filled(rect, 0.0, tint);
            }
            let bar = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.0, rect.max.y));
            painter.rect_filled(bar, 0.0, c32);
            painter.rect_stroke(rect.shrink(0.5), 1.0, Stroke::new(1.0, c32), egui::StrokeKind::Inside);
            if resp.hovered() {
                let _ = resp.clone().on_hover_text(format!("Selected by {peer_name}"));
            }
        }
        let renaming = self.explorer.renaming.as_ref().is_some_and(|(rr, _)| *rr == r);
        // Script uncommitted draft indicator dot in Explorer.
        if matches!(class.as_str(), "Script" | "LocalScript" | "ModuleScript")
            && self.live_script_has_draft(r) == Some(true)
        {
            let dot = Pos2::new(rect.max.x - 10.0, rect.center().y);
            painter.circle_filled(dot, 3.0, theme::accent());
        }
        let x0 = rect.min.x + 4.0 + depth as f32 * INDENT;
        match drop {
            Some(Drop::Into) => {
                painter.rect_stroke(rect.shrink(1.0), 2.0, Stroke::new(1.5, theme::accent()), egui::StrokeKind::Inside);
            }
            Some(d) => {
                let y = if d == Drop::Above { rect.min.y + 1.0 } else { rect.max.y - 1.0 };
                painter.line_segment([Pos2::new(x0, y), Pos2::new(rect.max.x - 4.0, y)], Stroke::new(2.0, theme::accent()));
                painter.circle_filled(Pos2::new(x0, y), 3.0, theme::accent());
            }
            None => {}
        }
        // Auto-expand a collapsed row the drag rests on.
        if drop.is_some() && has_children && !expanded {
            match self.explorer.drag_hover {
                Some((h, since)) if h == r => {
                    if since.elapsed().as_secs_f32() > AUTO_EXPAND_S {
                        self.explorer.expanded.insert(r);
                        self.explorer.drag_hover = None;
                    }
                }
                _ => self.explorer.drag_hover = Some((r, Instant::now())),
            }
        }
        let tri_rect = Rect::from_center_size(Pos2::new(x0 + 6.0, rect.center().y), Vec2::splat(12.0));
        let tri_hit_rect = tri_rect.expand(3.0);
        if has_children {
            let glyph = if expanded { "caret-down-filled" } else { "caret-right-filled" };
            let tri_col = if selected { sel_dim_fg } else { theme::text_dim() };
            renge_engine::ti::paint(&painter, tri_rect, glyph, tri_col);
        }
        let is_starter_gui = class == "StarterGui";
        let sg_ref = self.game.doc.find_child(self.game.doc.dom.root_ref(), "StarterGui");
        let gui_hidden = !self.starter_gui_shown()
            && sg_ref.is_some_and(|sg| r == sg || self.game.doc.is_ancestor(sg, r));
        let icon_x = { x0 + 22.0 };
        let icon_rect = Rect::from_center_size(Pos2::new(icon_x, rect.center().y), Vec2::splat(16.0));
        icons::paint_instance_icon_tinted(&painter, icon_rect, &class, shape, tint);
        let text_pos = Pos2::new(x0 + 34.0, rect.center().y);
        // StarterGui eye toggle (ShowDevelopmentGui): toggles edit-mode UI
        // visibility on StarterGui (Studio's UI visibility toggle and the
        // Explorer's dimmed StarterGui rows).
        let eye_rect = is_starter_gui.then(|| {
            Rect::from_center_size(Pos2::new(rect.max.x - 10.0, rect.center().y), Vec2::splat(16.0))
        });
        let eye = eye_rect.map(|er| {
            let e = ui.interact(er, egui::Id::new(("explorer_gui_eye", r)), Sense::click());
            let shown = self.starter_gui_shown();
            if e.hovered() {
                painter.rect_filled(er.expand(1.0), 3.0, theme::active_tab());
            }
            let glyph = if shown { "eye" } else { "eye-off" };
            let col = if e.hovered() {
                contrast_fg(theme::active_tab())
            } else if selected {
                if shown { sel_fg } else { sel_dim_fg }
            } else if shown {
                theme::text()
            } else {
                theme::text_dim()
            };
            renge_engine::ti::paint(&painter, er, glyph, col);
            e.on_hover_text("Toggle UI Visibility (ShowDevelopmentGui)")
        });
        // The "+" just right of the name while the row is hovered (Studio's quick insert),
        // or right-aligned touch quick actions (+, Rename, Delete, Drag, More) on the selected row,
        // budgeted to the available width so buttons never collide with the icon or row label.
        let label = if name.is_empty() { format!("({class})") } else { name.clone() };
        let name_w = ui.fonts_mut(|f| f.layout_no_wrap(label, egui::FontId::proportional(13.0), theme::text()).size().x);
        let right_pad = if is_starter_gui { 28.0 } else { 10.0 };
        let mut actions_left_x = rect.max.x - if is_starter_gui { 24.0 } else { 4.0 };
        let plus = if !renaming {
            let plus_x = (text_pos.x + name_w + 6.0 + 8.0).min(rect.max.x - right_pad);
            let plus_rect = Rect::from_center_size(Pos2::new(plus_x, rect.center().y), Vec2::splat(16.0));
            let row_hot = ui.rect_contains_pointer(rect) && !egui::DragAndDrop::has_any_payload(ui.ctx());
            let plus = row_hot.then(|| ui.interact(plus_rect, egui::Id::new(("explorer_plus", r)), Sense::click()));
            if let Some(p) = &plus {
                if p.hovered() {
                    painter.rect_filled(plus_rect.expand(1.0), 3.0, theme::active_tab());
                }
                let plus_col = if p.hovered() {
                    contrast_fg(theme::active_tab())
                } else if selected {
                    sel_fg
                } else {
                    theme::text()
                };
                renge_engine::ti::paint(&painter, plus_rect, "plus", plus_col);
                self.explorer.plus_rect = Some((r, plus_rect));
                actions_left_x = actions_left_x.min(plus_rect.min.x - 4.0);
            }
            plus
        } else {
            None
        };

        if renaming {
            let edit_rect = Rect::from_min_max(Pos2::new(text_pos.x, rect.min.y + 1.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 1.0));
            if let RenameOutcome::Committed(text) = explorer_rename_edit(&mut self.explorer, ui, r, edit_rect) {
                actions.push(RowAction::Rename(r, text));
            }
        } else {
            // Studio ExplorerPlugin (IsGuiShown + getIsIconEnabled): dim StarterGui
            // and its descendants when ShowDevelopmentGui is false.
            let color = if selected {
                if gui_hidden { sel_dim_fg } else { sel_fg }
            } else if gui_hidden {
                theme::text_dim()
            } else {
                theme::text()
            };
            let (label, col) = if name.is_empty() {
                (format!("({class})"), if selected { sel_dim_fg } else { theme::text_dim() })
            } else {
                (name.clone(), color)
            };
            let label_max_w = (actions_left_x - text_pos.x).max(0.0);
            if label_max_w > 4.0 {
                let mut job = egui::text::LayoutJob::single_section(
                    label,
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(13.0),
                        color: col,
                        ..Default::default()
                    },
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: label_max_w,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let text_origin = Pos2::new(text_pos.x, text_pos.y - galley.size().y * 0.5);
                painter.galley(text_origin, galley, col);
            }

            // Right-aligned programmable addon row badges (Milestone 4).
            let badges = self
                .ui
                .addon_host
                .explorer_badges_for(&crate::addons::doc_bridge::ref_id(r));
            if !badges.is_empty() {
                let min_x = text_pos.x + name_w + if plus.is_some() { 26.0 } else { 8.0 };
                let mut right_x = rect.max.x - if is_starter_gui { 28.0 } else { 6.0 };
                let font = egui::FontId::proportional(10.0);
                for (bi, badge) in badges.iter().rev().enumerate() {
                    let fg = if selected {
                        sel_fg
                    } else {
                        badge.color.unwrap_or_else(theme::text_dim)
                    };
                    let galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(badge.text.clone(), font.clone(), fg)
                    });
                    let pill_w = galley.size().x + 10.0;
                    let pill_h = 14.0_f32.min(rect.height() - 4.0).max(10.0);
                    if right_x - pill_w < min_x {
                        break;
                    }
                    let pill_rect = Rect::from_min_max(
                        Pos2::new(right_x - pill_w, rect.center().y - pill_h * 0.5),
                        Pos2::new(right_x, rect.center().y + pill_h * 0.5),
                    );
                    let bg = if selected {
                        selection_chip_bg(sel_bg, if sel_is_light { 26 } else { 36 })
                    } else if let Some(c) = badge.color {
                        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 32)
                    } else {
                        theme::active_tab()
                    };
                    let border = if selected {
                        selection_chip_bg(sel_bg, if sel_is_light { 60 } else { 80 })
                    } else if let Some(c) = badge.color {
                        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110)
                    } else {
                        theme::divider()
                    };
                    painter.rect_filled(pill_rect, 3.0, bg);
                    painter.rect_stroke(
                        pill_rect,
                        3.0,
                        egui::Stroke::new(0.75, border),
                        egui::StrokeKind::Inside,
                    );
                    let text_origin = Pos2::new(
                        pill_rect.min.x + 5.0,
                        pill_rect.center().y - galley.size().y * 0.5,
                    );
                    painter.galley(text_origin, galley, fg);
                    if let Some(tip) = &badge.tooltip {
                        if ui.rect_contains_pointer(pill_rect) {
                            ui.interact(
                                pill_rect,
                                egui::Id::new(("exp_badge", r, bi)),
                                Sense::hover(),
                            )
                            .on_hover_text(tip);
                        }
                    }
                    right_x = pill_rect.min.x - 4.0;
                }
            }
        }


        // Interaction.
        if let Some(e) = eye.filter(|e| e.clicked()) {
            let _ = e;
            actions.push(RowAction::ToggleShowDevelopmentGui);
            return;
        }
        if let Some(p) = plus.filter(|p| p.clicked()) {
            actions.push(RowAction::InsertDialog(r, p.rect.right_bottom()));
            return;
        }
        if resp.clicked() {
            let on_tri = has_children && resp.interact_pointer_pos().is_some_and(|p| tri_hit_rect.contains(p));
            if on_tri {
                actions.push(RowAction::Toggle(r));
            } else {
                let m = ui.input(|i| i.modifiers);
                let toggle = m.command;
                actions.push(RowAction::Click(r, toggle, m.shift));
            }
        }
        if resp.double_clicked() {
            if matches!(class.as_str(), "Script" | "LocalScript" | "ModuleScript" | "Shader") {
                actions.push(RowAction::OpenScript(r));
            } else if class == renge_core::anim_graph::CLASS {
                self.open_animation_graph(Some(r));
            } else {
                actions.push(RowAction::StartRename(r));
            }
        }
        // A drag starting on the blue strip must never start a reparent.
        let drag_source = resp.drag_started().then_some(&resp);
        if let Some(source) = drag_source.filter(|_| true) {
            // Several selected objects drag together . Keep the current
            // selection intact when dragging an unselected row so the user can
            // drop it onto a Properties Ref field (e.g. RopeConstraint.Attachment1)
            // without switching Properties away; plugin widgets sync Selection on
            // hover/drop (plugin_host/widgets_ui.rs).
            let refs = if selected { self.game.doc.selection.clone() } else { vec![r] };
            source.dnd_set_drag_payload(DragRefs(refs));
        }
        // A Toolbox card dropped on this row: inserted into it.
        if resp.dnd_hover_payload::<crate::toolbox::ui::ToolboxDrag>().is_some() {
            painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, renge_engine::theme::select()), egui::StrokeKind::Inside);
        }
        // (egui's dnd_release_payload takes whatever payload there is, of
        // any type: ask only for the kind being carried, or an Explorer drag
        // released here would be eaten by the Toolbox's check)
        if egui::DragAndDrop::has_payload_of_type::<crate::toolbox::ui::ToolboxDrag>(ui.ctx()) {
            if let Some(p) = resp.dnd_release_payload::<crate::toolbox::ui::ToolboxDrag>() {
                self.toolbox_insert(p.0, crate::toolbox::insert::Target::Parent(r));
            }
        }
        if egui::DragAndDrop::has_payload_of_type::<crate::asset_browser::AssetDrag>(ui.ctx()) {
            if resp.contains_pointer() {
                painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, renge_engine::theme::select()), egui::StrokeKind::Inside);
            }
            if let Some(p) = resp.dnd_release_payload::<crate::asset_browser::AssetDrag>() {
                self.add_asset(p.0.clone(), Some(crate::toolbox::insert::Target::Parent(r)));
            }
        }
        if egui::DragAndDrop::has_payload_of_type::<DragRefs>(ui.ctx()) {
            if let Some(p) = resp.dnd_release_payload::<DragRefs>().or_else(|| {
                (drag_over_row && ui.input(|i| i.pointer.any_released()))
                    .then(|| egui::DragAndDrop::take_payload::<DragRefs>(ui.ctx()))
                    .flatten()
            }) {
                let target = match drop.unwrap_or(Drop::Into) {
                    Drop::Into => r,
                    // Above / below: beside this row, in its parent (Studio then
                    // orders siblings by ExplorerOrder and name).
                    Drop::Above | Drop::Below => parent,
                };
                actions.push(RowAction::Reparent(p.0.clone(), target));
            }
        }
        let script = matches!(class.as_str(), "Script" | "LocalScript" | "ModuleScript");
        let can_paste = self.has_paste_data();
        let open_cmd = if resp.secondary_clicked() {
            Some(egui::SetOpenCommand::Bool(true))
        } else if resp.clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        };
        let close_behavior = egui::PopupCloseBehavior::CloseOnClick;
        egui::Popup::menu(&resp)
            .open_memory(open_cmd)
            .close_behavior(close_behavior)
            .at_pointer_fixed()
            .show(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.set_min_width(200.0);
            if !selected {
                actions.push(RowAction::Click(r, false, false));
            }
            let item = |ui: &mut egui::Ui, label: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(label)).clicked();
            if item(ui, "Cut", true) {
                actions.push(RowAction::Action("cut"));
                ui.close();
            }
            if item(ui, "Copy", true) {
                actions.push(RowAction::Action("copy"));
                ui.close();
            }
            if can_paste && item(ui, "Paste Into", true) {
                actions.push(RowAction::Action("paste_into"));
                ui.close();
            }
            ui.add_enabled_ui(false, |ui| ui.menu_button("Copy As", |_| {}));
            ui.separator();
            if item(ui, "Duplicate", true) {
                actions.push(RowAction::Action("duplicate"));
                ui.close();
            }
            if item(ui, "Delete", true) {
                actions.push(RowAction::Action("delete"));
                ui.close();
            }
            if item(ui, "Rename", true) {
                actions.push(RowAction::StartRename(r));
                ui.close();
            }
            ui.separator();
            let group_label = if self.game.doc.should_group_as_frame(&self.game.doc.selection) {
                "Group as Frame"
            } else {
                "Group as Model"
            };
            if item(ui, group_label, true) {
                actions.push(RowAction::Action("group"));
                ui.close();
            }
            if item(ui, "Group as Folder", true) {
                actions.push(RowAction::GroupFolder);
                ui.close();
            }
            if matches!(class.as_str(), "Model" | "Folder") && item(ui, "Ungroup", true) {
                actions.push(RowAction::Action("ungroup"));
                ui.close();
            }
            let csg_sel: &[Ref] = if selected { &self.game.doc.selection } else { std::slice::from_ref(&r) };
            let edit_ok = !self.game.is_playing();
            let can_union = edit_ok
                && csg_sel.len() >= 2
                && csg_sel.iter().all(|&x| renge_engine::runtime::domains::geometry::ops::is_csg_part(&self.game.doc, x));
            let can_negate = edit_ok
                && !csg_sel.is_empty()
                && csg_sel.iter().all(|&x| renge_engine::runtime::domains::geometry::ops::is_csg_part(&self.game.doc, x));
            let can_separate = edit_ok
                && !csg_sel.is_empty()
                && csg_sel.iter().all(|&x| renge_engine::runtime::domains::geometry::ops::is_part_operation(&self.game.doc, x));
            let any_csg = can_union || can_negate || can_separate;
            ui.add_enabled_ui(any_csg, |ui| {
                ui.menu_button("Solid Modeling", |ui| {
                    if item(ui, "Union", can_union) {
                        actions.push(RowAction::Action("union"));
                        ui.close();
                    }
                    if item(ui, "Intersect", can_union) {
                        actions.push(RowAction::Action("intersect"));
                        ui.close();
                    }
                    if item(ui, "Negate", can_negate) {
                        actions.push(RowAction::Action("negate"));
                        ui.close();
                    }
                    if item(ui, "Separate", can_separate) {
                        actions.push(RowAction::Action("separate"));
                        ui.close();
                    }
                });
            });
            ui.menu_button("Insert", |ui| {
                if item(ui, "Insert Part", true) {
                    actions.push(RowAction::Insert("Part", r));
                    ui.close();
                }
                if item(ui, "Insert Object…", true) {
                    let at = ui.ctx().pointer_hover_pos().unwrap_or_default();
                    actions.push(RowAction::InsertDialog(r, at));
                    ui.close();
                }
                if item(ui, "Import Model", true) {
                    actions.push(RowAction::ImportModel(r));
                    ui.close();
                }
                ui.menu_button("Shader", |ui| {
                    if let Some(t) = crate::shader_ui::menu(ui, crate::shader_ui::takes(&self.game.doc, r), true) {
                        actions.push(RowAction::InsertShader(t, r));
                    }
                });
                ui.menu_button("Haze", |ui| {
                    if let Some(place) = crate::haze_ui::menu(ui, crate::haze_ui::takes(&self.game.doc, r)) {
                        actions.push(RowAction::InsertHaze(place, r));
                    }
                });
            });
            ui.menu_button("Hierarchy", |ui| {
                if item(ui, "Select Children", true) {
                    actions.push(RowAction::SelectChildren(r));
                    ui.close();
                }
            });
            ui.separator();
            if item(ui, "Zoom to", true) {
                actions.push(RowAction::Action("focus"));
                ui.close();
            }
            if item(ui, "Add Comment…", true) {
                actions.push(RowAction::OpenComments(r));
                ui.close();
            }
            item(ui, "Show Orientation Indicator", false);
            ui.separator();
            item(ui, "Convert to Package", false);
            ui.menu_button("Save / Export", |ui| {
                if !renge_account::standalone::STANDALONE && item(ui, "Save to Classic…", true) {
                    actions.push(RowAction::SaveSelectionToClassic);
                    ui.close();
                }
                if !renge_account::standalone::STANDALONE && item(ui, "Re-upload Animations…", true) {
                    actions.push(RowAction::ReuploadAnimations);
                    ui.close();
                }
                if item(ui, "Export as OBJ…", true) {
                    actions.push(RowAction::ExportObj);
                    ui.close();
                }
                if item(ui, "Export as glTF…", true) {
                    actions.push(RowAction::ExportGltf);
                    ui.close();
                }
                if item(ui, "Export Model and Assets (.zip)…", true) {
                    actions.push(RowAction::Action("export_bundle"));
                    ui.close();
                }
                for asset in renge_core::asset_import::exportable_assets_of(&self.game.doc, r) {
                    if item(ui, asset.menu_label, true) {
                        actions.push(RowAction::ExportAssetFile(asset));
                        ui.close();
                    }
                }
                if item(ui, "Save to File…", true) {
                    actions.push(RowAction::SaveSelection);
                    ui.close();
                }
                if !renge_account::standalone::STANDALONE {
                    ui.separator();
                    if item(ui, "Publish as Plugin…", true) {
                        actions.push(RowAction::PublishAsPlugin);
                        ui.close();
                    }
                }
            });
            if script || class == "Shader" {
                ui.separator();
                if item(ui, "Edit Source", true) {
                    actions.push(RowAction::OpenScript(r));
                    ui.close();
                }
                if script && item(ui, "View Bytecode", true) {
                    actions.push(RowAction::ViewBytecode(r));
                    ui.close();
                }
            }
            let eff_sel: Vec<Ref> = if selected {
                self.game.doc.selection.clone()
            } else {
                vec![r]
            };
            let addon_actions = self
                .ui
                .addon_host
                .explorer_context_actions_for(&class, eff_sel.len());
            if !addon_actions.is_empty() {
                ui.separator();
                if addon_actions.len() <= 3 {
                    for act in addon_actions {
                        if item(ui, &act.title, true) {
                            actions.push(RowAction::AddonContextAction(
                                act.full_id,
                                r,
                                eff_sel.clone(),
                            ));
                            ui.close();
                        }
                    }
                } else {
                    ui.menu_button("Addons", |ui| {
                        for act in addon_actions {
                            if item(ui, &act.title, true) {
                                actions.push(RowAction::AddonContextAction(
                                    act.full_id,
                                    r,
                                    eff_sel.clone(),
                                ));
                                ui.close();
                            }
                        }
                    });
                }
            }
            ui.separator();
            if item(ui, "Help", true) {
                if let Some(page) = crate::doc_viewer::Page::find(&class) {
                    self.open_docs(page);
                }
                ui.close();
            }
        });
        if let Some(pick) = self.props.ref_pick.as_ref() {
            let ok = self.ref_pick_accepts(r);
            if resp.hovered() {
                let stroke = if ok {
                    theme::select()
                } else {
                    theme::error()
                };
                painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                ui.ctx().set_cursor_icon(if ok {
                    egui::CursorIcon::Crosshair
                } else {
                    egui::CursorIcon::NotAllowed
                });
            }
            let tip = if ok {
                format!("Click to assign {} to {}", name, pick.prop)
            } else {
                format!("{class} (expected {})", pick.expected_class)
            };
            resp.on_hover_text_at_pointer(RichText::new(tip).small());
        } else {
            resp.on_hover_text_at_pointer(RichText::new(class).small());
        }
    }

    fn apply_row_action(&mut self, a: RowAction, rows: &[(Ref, usize)]) {
        match a {
            RowAction::Toggle(r) => {
                if !self.explorer.expanded.remove(&r) {
                    self.explorer.expanded.insert(r);
                }
            }
            RowAction::Click(r, toggle, range) => {
                if self.props.ref_pick.is_some() {
                    if !self.commit_ref_pick(r) {
                        if let Some(pk) = self.props.ref_pick.as_ref() {
                            self.warn(format!("Cannot assign to {}: expected {}", pk.prop, pk.expected_class));
                        }
                    }
                    return;
                }
                if range {
                    let anchor = self.explorer.anchor.unwrap_or(r);
                    let a = rows.iter().position(|(x, _)| *x == anchor);
                    let b = rows.iter().position(|(x, _)| *x == r);
                    if let (Some(a), Some(b)) = (a, b) {
                        let (lo, hi) = (a.min(b), a.max(b));
                        self.game.doc.selection = rows[lo..=hi].iter()
                            .filter(|(x, _)| self.explorer.filter.trim().is_empty() || self.explorer.matches.contains(x))
                            .map(|(x, _)| *x).collect();
                        return;
                    }
                }
                if toggle {
                    if let Some(pos) = self.game.doc.selection.iter().position(|s| *s == r) {
                        self.game.doc.selection.remove(pos);
                    } else {
                        self.game.doc.selection.push(r);
                    }
                } else {
                    self.game.doc.selection = vec![r];
                }
                self.explorer.anchor = Some(r);
            }
            RowAction::ClearSelection => {
                if self.props.ref_pick.take().is_some() {
                    return;
                }
                self.game.doc.selection.clear();
            }
            RowAction::StartRename(r) => {
                self.start_explorer_rename(r);
            }
            RowAction::Rename(r, name) => {
                self.explorer.renaming = None;
                self.explorer.rename_select_all = false;
                let name = name.trim();
                if !name.is_empty() {
                    self.game.doc.rename(r, name);
                }
            }
            RowAction::Reparent(refs, parent) => {
                if refs.iter().all(|r| self.game.doc.dom.get_by_ref(*r).is_some_and(|i| i.parent() == parent)) {
                    return; // dropped beside itself: nothing moves
                }
                let n = self.game.doc.reparent(&refs, parent);
                if n > 0 {
                    self.explorer.expanded.insert(parent);
                    let pname = self.game.doc.dom.get_by_ref(parent).map(|i| i.name.clone()).unwrap_or_default();
                    self.info(format!("Moved {n} object(s) into {pname}"));
                } else if !refs.contains(&parent) {
                    self.warn("Cannot move there (services, the root, or into its own descendant)");
                }
            }
            RowAction::Insert(class, parent) => {
                if renge_core::renge_settings::explorer_expand_selection() {
                    self.explorer.expanded.insert(parent);
                }
                self.insert_class(class, parent);
            }
            RowAction::InsertDialog(parent, at) => {
                if renge_core::renge_settings::explorer_expand_selection() {
                    self.explorer.expanded.insert(parent);
                }
                self.open_insert_popup(parent, at);
            }
            RowAction::InsertShader(t, at) => {
                if renge_core::renge_settings::explorer_expand_selection() {
                    self.explorer.expanded.insert(at);
                }
                self.insert_shader(t, Some(at));
            }
            RowAction::InsertHaze(place, at) => self.insert_haze(place, Some(at)),
            RowAction::ImportModel(parent) => {
                self.game.doc.selection = vec![parent];
                self.insert_from_file();
            }
            RowAction::SaveSelectionToClassic => self.save_selection_to_classic(),
            RowAction::ReuploadAnimations => self.open_reupload_animations_selection(),
            RowAction::SaveSelection => self.save_selection(),
            RowAction::ExportObj => self.export_obj_selection(),
            RowAction::ExportGltf => self.export_gltf_selection(),
            RowAction::ExportAssetFile(asset) => self.export_asset_file(asset),
            RowAction::PublishAsPlugin => self.publish_as_plugin(),
            RowAction::GroupFolder => {
                let sel = self.game.doc.selection.clone();
                if let Some(f) = self.game.doc.group_as(&sel, "Folder") {
                    self.select(vec![f]);
                }
            }
            RowAction::Action(act) => self.run_action(act),
            RowAction::SelectChildren(r) => {
                let kids = sorted_children(&self.game.doc, r);
                self.explorer.expanded.insert(r);
                self.game.doc.selection = kids;
            }
            RowAction::OpenScript(r) => {
                self.open_script.push(r);
            }
            RowAction::ViewBytecode(r) => {
                self.bytecode_panel.inspect_script(r, false);
                self.ui.panel_requests.push((crate::app::Tab::Bytecode, Some(true)));
            }
            RowAction::OpenComments(r) => {
                self.part_comments.open_composer(r);
                self.switch_to_viewport = true;
            }
            RowAction::ToggleShowDevelopmentGui => {
                let next = !self.starter_gui_shown();
                self.set_starter_gui_shown(next);
            }
            RowAction::AddonContextAction(full_id, target, sel_refs) => {
                let target_id = crate::addons::doc_bridge::ref_id(target);
                let sel_ids: Vec<String> = sel_refs
                    .into_iter()
                    .map(crate::addons::doc_bridge::ref_id)
                    .collect();
                self.with_addon_host(|h| {
                    h.invoke_explorer_context_action(&full_id, &target_id, &sel_ids);
                });
                self.apply_addon_doc_commands();
            }
        }
    }
}

enum RowAction {
    InsertShader(&'static renge_core::shader_class::Template, Ref),
    InsertHaze(crate::haze_ui::Place, Ref),
    Toggle(Ref),
    Click(Ref, bool, bool),
    ClearSelection,
    StartRename(Ref),
    Rename(Ref, String),
    Reparent(Vec<Ref>, Ref),
    Insert(&'static str, Ref),
    InsertDialog(Ref, Pos2),
    ImportModel(Ref),
    GroupFolder,
    SaveSelectionToClassic,
    ReuploadAnimations,
    SaveSelection,
    ExportObj,
    ExportGltf,
    ExportAssetFile(renge_core::asset_import::ExportableAsset),
    PublishAsPlugin,
    Action(&'static str),
    SelectChildren(Ref),
    OpenScript(Ref),
    ViewBytecode(Ref),
    OpenComments(Ref),
    ToggleShowDevelopmentGui,
    AddonContextAction(String, Ref, Vec<Ref>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;

    #[test]
    fn folder_icon_tint_tracks_document_edits_and_undo() {
        use rbx_types::{Color3, Variant};
        let mut doc = Document::new_place();
        let ws = doc.default_parent();
        let red = doc.insert(ws, InstanceBuilder::new("Folder"));
        let blue = doc.insert(ws, InstanceBuilder::new("Folder"));
        let tint = |d: &Document, r, dark| folder_icon_tint(d.dom.get_by_ref(r).unwrap(), dark);
        let key = renge_core::doc::key("IconTint");
        assert_eq!(tint(&doc, red, true), None);
        let old_icons = doc.icon_revision;
        doc.set_props("Tint", vec![
            (red, key, Variant::Color3(Color3::new(0.2, 0., 0.))),
            (blue, key, Variant::Color3(Color3::new(0., 0., 1.))),
        ], None);
        assert_ne!(old_icons, doc.icon_revision);
        let tinted_icons = doc.icon_revision;
        let dark_red = Color32::from_rgb(250, 127, 127);
        let dark_blue = Color32::from_rgb(127, 127, 250);
        assert_eq!(tint(&doc, red, true), Some(dark_red));
        assert_eq!(tint(&doc, blue, true), Some(dark_blue));
        assert_eq!(tint(&doc, blue, false), Some(Color32::from_rgb(84, 84, 231)));

        let ctx = egui::Context::default();
        ctx.set_fonts(renge_engine::ti::bundled_fonts());
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for (r, x) in [(red, 20.0), (blue, 50.0)] {
                let rect = Rect::from_min_size(egui::pos2(x, 20.0), Vec2::splat(16.0));
                icons::paint_instance_icon_tinted(ui.painter(), rect, "Folder", None, tint(&doc, r, true));
            }
        });
        output.textures_delta.clear();
        let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
        for color in [dark_red, dark_blue] {
            assert!(meshes.iter().any(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.iter().any(|v| v.color == color),
                _ => false,
            }), "missing rendered instance color {color:?}");
        }
        assert!(doc.undo().is_some());
        assert_ne!(tinted_icons, doc.icon_revision);
        assert_eq!(tint(&doc, red, true), None);
        assert_eq!(tint(&doc, blue, true), None);
        assert!(doc.redo().is_some());
        assert_eq!(tint(&doc, red, true), Some(dark_red));
        assert_eq!(tint(&doc, blue, true), Some(dark_blue));
    }

    #[test]
    fn folder_icon_tint_mixed_folders_keep_plain_and_explicit_colors() {
        use rbx_types::{Color3, Variant};
        let mut doc = Document::new_place();
        let ws = doc.default_parent();
        let black = Color3::new(0., 0., 0.);
        let cases = [
            ("Plain", None, None),
            ("Black", Some(black), None),
            ("Gray", Some(Color3::new(0.5, 0.5, 0.5)), None),
            ("White", Some(Color3::new(1., 1., 1.)), None),
            ("Red", Some(Color3::new(1., 0., 0.)), Some(Color32::from_rgb(250, 127, 127))),
            ("Blue", Some(Color3::new(0., 0., 1.)), Some(Color32::from_rgb(127, 127, 250))),
            ("Orange", Some(Color3::new(1., 0.5, 0.)), Some(Color32::from_rgb(250, 189, 127))),
        ];
        for (name, color, _) in cases {
            let mut folder = InstanceBuilder::new("Folder").with_name(name);
            if let Some(color) = color {
                folder.add_property("IconTint", color);
            }
            doc.insert(ws, folder);
        }
        for xml in [false, true] {
            let bytes = doc.encode_all(xml).expect("serialize Folder.IconTint");
            let reopened = Document::from_place_bytes(&bytes, "Tint test".into()).expect("reopen place");
            for (name, color, tint) in cases {
                let r = reopened.find_named(reopened.dom.root_ref(), name).expect("Folder survived save");
                assert_eq!(reopened.prop(r, "IconTint"), Some(Variant::Color3(color.unwrap_or(black))), "xml={xml}, {name}");
                assert_eq!(folder_icon_tint(reopened.dom.get_by_ref(r).unwrap(), true), tint, "xml={xml}, {name}");
            }
        }
    }

    #[test]
    fn existing_beta_instances_are_reachable_for_publish_cleanup() {
        let mut doc = Document::new_place();
        let frame = doc.insert(doc.default_parent(), InstanceBuilder::new("Frame"));
        let blur = doc.insert(frame, InstanceBuilder::new("UIBlur"));
        let mut st = ExplorerState::default();
        st.expand_ancestors(&doc, blur);
        assert!(flatten(&doc, &st).0.iter().any(|row| row.0 == blur));
        st.filter = "UIBlur".into();
        assert!(flatten(&doc, &st).2.contains(&blur));
        assert!(renge_core::beta::check_publish(&doc).is_err());
    }

    #[test]
    fn search_keeps_the_parent_chain() {
        let mut doc = Document::new_place();
        let ws = doc.default_parent();
        let a = doc.insert(ws, InstanceBuilder::new("Folder").with_name("Outer"));
        let b = doc.insert(a, InstanceBuilder::new("Folder").with_name("Inner"));
        let hit = doc.insert(b, InstanceBuilder::new("TextButton").with_name("indexButton"));
        doc.insert(b, InstanceBuilder::new("Folder").with_name("Other"));
        let mut st = ExplorerState::default();
        st.filter = "indexbut".into();
        let (rows, open, matches) = flatten(&doc, &st);
        assert_eq!(matches, HashSet::from([hit]));
        let refs: Vec<Ref> = rows.iter().map(|r| r.0).collect();
        assert_eq!(refs, vec![ws, a, b, hit]);
        assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
        assert!(open.contains(&ws) && open.contains(&b) && !open.contains(&hit));
        // Cleared: the picked row stays reachable.
        st.filter.clear();
        st.expand_ancestors(&doc, hit);
        assert!(flatten(&doc, &st).0.iter().any(|r| r.0 == hit));
    }

    #[test]
    fn hidden_services_do_not_inflate_search_counts() {
        let mut doc = Document::new_place();
        let ws = doc.default_parent();
        let hidden = doc.insert(doc.dom.root_ref(), InstanceBuilder::new("CorePackages"));
        let hit = doc.insert(ws, InstanceBuilder::new("Part").with_name("SearchCountTest"));
        doc.insert(hidden, InstanceBuilder::new("Part").with_name("SearchCountTest"));
        let mut st = ExplorerState::default();
        st.filter = "SearchCountTest".into();
        let (_, _, matches) = flatten(&doc, &st);
        assert_eq!(matches, HashSet::from([hit]));
    }

    #[test]
    fn f2_rename_focuses_and_selects_all() {
        let mut doc = Document::new_place();
        let ws = doc.default_parent();
        let part = doc.insert(ws, InstanceBuilder::new("Part").with_name("Baseplate"));
        let mut st = ExplorerState::default();
        assert!(st.start_rename(&doc, part));
        assert!(st.expanded.contains(&ws));
        assert_eq!(st.scroll_to, Some(part));

        let ctx = egui::Context::default();
        let edit_id = egui::Id::new(("explorer_rename_edit", part));
        let rect = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(160.0, 18.0));

        // Frame 1: starting rename immediately focuses the TextEdit and highlights the entire name.
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(matches!(explorer_rename_edit(&mut st, ui, part, rect), RenameOutcome::Editing));
        })
        .textures_delta
        .clear();
        assert!(ctx.memory(|m| m.has_focus(edit_id)), "rename TextEdit must be focused");
        let range = egui::text_edit::TextEditState::load(&ctx, edit_id)
            .and_then(|s| s.cursor.char_range())
            .expect("rename TextEdit must have a cursor range");
        let sorted = range.as_sorted_char_range();
        assert_eq!(
            (usize::from(sorted.start), usize::from(sorted.end)),
            (0, "Baseplate".chars().count()),
            "entire instance name must be highlighted"
        );

        // Frame 2: typing replaces the highlighted name, Enter commits it.
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Text("Floor".into()));
        input.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut outcome = RenameOutcome::Editing;
        ctx.run_ui(input, |ui| {
            outcome = explorer_rename_edit(&mut st, ui, part, rect);
        })
        .textures_delta
        .clear();
        match outcome {
            RenameOutcome::Committed(name) => assert_eq!(name, "Floor"),
            _ => panic!("expected rename commit"),
        }
    }

    #[test]
    fn selection_foreground_keeps_high_contrast_in_light_and_dark_themes() {
        // Studio Light (`studio-light.toml`): pale blue selection fill with white selection_text
        // must resolve to dark `text` instead of low-contrast white.
        let light_sel_bg = Color32::from_rgb(0xcc, 0xe2, 0xff);
        let light_text = Color32::from_rgb(0x1b, 0x1d, 0x22);
        let light_dim = Color32::from_rgb(0x5c, 0x62, 0x70);
        let light_fg = contrast_fg_pair(light_sel_bg, Color32::WHITE, light_text);
        assert_eq!(light_fg, light_text);
        assert!(contrast_ratio(light_fg, light_sel_bg) >= 7.0);
        let light_caret = selection_dim_fg_for(light_sel_bg, Color32::WHITE, light_text, light_dim);
        assert!(contrast_ratio(light_caret, light_sel_bg) >= 4.0);

        // Studio Dark: dark blue selection fill keeps white selection_text.
        let dark_sel_bg = theme::defaults::SELECT_BG;
        let dark_fg = contrast_fg_pair(dark_sel_bg, Color32::WHITE, theme::defaults::TEXT);
        assert_eq!(dark_fg, Color32::WHITE);
        assert!(contrast_ratio(dark_fg, dark_sel_bg) >= 7.0);
        let dark_caret = selection_dim_fg_for(dark_sel_bg, Color32::WHITE, theme::defaults::TEXT, theme::defaults::TEXT_DIM);
        assert!(contrast_ratio(dark_caret, dark_sel_bg) >= 4.5);
    }

    #[test]
    fn context_menu_items_show_hover_and_align_with_submenus() {

        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut harness = crate::app::Harness::test_empty();
        harness.no_plugins = true;
        harness.no_addons = true;
        let mut app = crate::app::RengeApp::new_in(&ctx, None, None, None, harness, false);
        let ed = &mut app.ed;
        ed.game.doc = Document::new_place();

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 640.0));
        let run = |ed: &mut Editor, events: Vec<egui::Event>, time: f64| -> Vec<egui::epaint::ClippedShape> {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ed.explorer_ui(ui);
                    });
            });
            out.textures_delta.clear();
            out.shapes
        };

        let mut t = 0.0;
        let _ = run(ed, Vec::new(), t);
        let row_pos = ed
            .explorer
            .row_rects
            .first()
            .expect("at least one Explorer row")
            .1
            .center();

        // Right-click the row to open its context menu.
        t += 0.05;
        let _ = run(
            ed,
            vec![
                egui::Event::PointerMoved(row_pos),
                egui::Event::PointerButton {
                    pos: row_pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            t,
        );
        t += 0.05;
        let _ = run(
            ed,
            vec![
                egui::Event::PointerMoved(row_pos),
                egui::Event::PointerButton {
                    pos: row_pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            t,
        );
        t += 0.05;
        let shapes = run(ed, vec![egui::Event::PointerMoved(row_pos)], t);

        fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn walk(shape: &egui::epaint::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::epaint::Shape::Text(ts) if ts.galley.text() == needle => {
                        Some(ts.galley.rect.translate(ts.pos.to_vec2()))
                    }
                    egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }

        fn has_fill_covering(shapes: &[egui::epaint::ClippedShape], pt: Pos2, color: Color32) -> bool {
            fn walk(shape: &egui::epaint::Shape, pt: Pos2, color: Color32) -> bool {
                match shape {
                    egui::epaint::Shape::Rect(rs) => {
                        rs.fill == color && rs.rect.contains(pt)
                    }
                    egui::epaint::Shape::Vec(v) => v.iter().any(|s| walk(s, pt, color)),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| walk(&cs.shape, pt, color))
        }

        let cut_rect = find_text_rect(&shapes, "Cut").expect("Cut item rendered");
        let copy_as_rect = find_text_rect(&shapes, "Copy As").expect("Copy As submenu rendered");
        let disabled_rect = find_text_rect(&shapes, "Show Orientation Indicator")
            .expect("disabled item rendered");

        // Regular items and submenu buttons must share the same left alignment.
        assert!(
            (cut_rect.min.x - copy_as_rect.min.x).abs() < 0.5,
            "Cut (x={}) and Copy As (x={}) must align horizontally",
            cut_rect.min.x,
            copy_as_rect.min.x
        );

        // Hovering an enabled item ("Cut") paints the hover highlight background.
        let cut_center = cut_rect.center();
        t += 0.05;
        let _ = run(ed, vec![egui::Event::PointerMoved(cut_center)], t);
        t += 0.05;
        let hovered_shapes = run(ed, vec![egui::Event::PointerMoved(cut_center)], t);
        assert!(
            has_fill_covering(&hovered_shapes, cut_center, theme::hover_bg()),
            "hovering Cut at {cut_center:?} must paint hover_bg {:?}",
            theme::hover_bg()
        );

        // Hovering a disabled item must NOT paint the hover highlight background.
        let disabled_center = disabled_rect.center();
        t += 0.05;
        let _ = run(ed, vec![egui::Event::PointerMoved(disabled_center)], t);
        t += 0.05;
        let disabled_shapes = run(ed, vec![egui::Event::PointerMoved(disabled_center)], t);
        assert!(
            !has_fill_covering(&disabled_shapes, disabled_center, theme::hover_bg()),
            "hovering disabled item must not paint hover_bg"
        );
    }

    #[test]
    fn show_hidden_objects_refreshes_explorer_cache_and_lists_services() {
        let _prefs_off = crate::service_visibility::override_prefs_for_thread(Some(
            crate::service_visibility::Prefs::default(),
        ));

        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut harness = crate::app::Harness::test_empty();
        harness.no_plugins = true;
        harness.no_addons = true;
        let mut app = crate::app::RengeApp::new_in(&ctx, None, None, None, harness, false);
        let ed = &mut app.ed;
        ed.game.doc = Document::new_place();

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 640.0));
        let run = |ed: &mut Editor, time: f64| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ed.explorer_ui(ui);
                    });
            });
            out.textures_delta.clear();
        };

        // Frame 1 (Show Hidden Objects = false): populates rows_cache with default services only.
        run(ed, 0.0);
        let cached_classes = |ed: &Editor| -> Vec<String> {
            ed.explorer
                .rows_cache
                .as_ref()
                .map(|(_, rows)| {
                    rows.iter()
                        .filter_map(|(r, _)| ed.game.doc.dom.get_by_ref(*r).map(|i| i.class.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let off_classes = cached_classes(ed);
        assert!(off_classes.iter().any(|c| c == "Workspace"));
        assert!(!off_classes.iter().any(|c| c == "UserInputService"));
        assert!(!off_classes.iter().any(|c| c == "Debris"));

        // Frame 2 (Show Hidden Objects = true): cache must invalidate immediately and
        // materialize standard services like UserInputService and Debris.
        {
            let _prefs_on = crate::service_visibility::override_prefs_for_thread(Some(
                crate::service_visibility::Prefs {
                    show_hidden: true,
                    ..Default::default()
                },
            ));
            run(ed, 0.05);
            let on_classes = cached_classes(ed);
            assert!(on_classes.iter().any(|c| c == "UserInputService"), "UserInputService should be listed");
            assert!(on_classes.iter().any(|c| c == "Debris"), "Debris should be listed");
            assert!(on_classes.iter().any(|c| c == "RunService"), "RunService should be listed");
        }

        // Frame 3 (Show Hidden Objects = false again): cache must immediately hide them again.
        run(ed, 0.10);
        let off_again = cached_classes(ed);
        assert!(!off_again.iter().any(|c| c == "UserInputService"));
        assert!(!off_again.iter().any(|c| c == "Debris"));
    }
}
