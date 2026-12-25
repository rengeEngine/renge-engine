//! Voice chat on screen: the button that says whether the microphone is on
//! (and switches it), a mark beside the head of whoever speaks, and the
//! menu's Voice page. Nothing but these switches the microphone on.
use std::collections::HashMap;
use std::sync::Arc;

use egui::{pos2, vec2, Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use renge_core::doc::Document;
use renge_core::game_settings::{self, VoiceSettings};
use renge_core::mech;
use renge_engine::runtime::domains::voice_chat as vc;
use renge_engine::runtime::RunMode;
use renge_engine::voice::{Client, View};
use renge_render::camera::Camera;

use crate::game::Game;
use crate::menu_ui::{self, DIM, PANEL, TEXT};

const LIVE: Color32 = Color32::from_rgb(235, 72, 72);
const SPEAKING: Color32 = Color32::from_rgb(82, 206, 120);
/// The keys push-to-talk can have: those a game rarely needs.
const KEYS: [Key; 9] = [Key::V, Key::B, Key::T, Key::G, Key::N, Key::X, Key::Z, Key::C, Key::Backtick];

fn talk_key(settings: &VoiceSettings) -> Key {
    Key::from_name(&settings.key).filter(|k| KEYS.contains(k)).unwrap_or(Key::V)
}

fn button_id() -> egui::Id {
    egui::Id::new("voice_button")
}

/// Whether the mouse is over the microphone button: the click is not the
/// game's.
pub fn over_button(ctx: &egui::Context) -> bool {
    let rect = ctx.data(|d| d.get_temp::<(u64, Rect)>(button_id()));
    let at = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
    let now = ctx.cumulative_frame_nr();
    // (drawn last frame or this one)
    rect.zip(at).is_some_and(|((frame, r), at)| now <= frame + 1 && r.contains(at))
}

/// What the button says.
fn label(v: &View) -> String {
    if !v.on {
        "Microphone off".into()
    } else if !v.live {
        "Starting…".into()
    } else if v.talking {
        "Speaking".into()
    } else if v.settings.push_to_talk && !v.key_down {
        format!("Hold {} to talk", talk_key(&v.settings).symbol_or_name())
    } else {
        "Microphone on".into()
    }
}

impl Game {
    /// The voice chat of the client on screen.
    pub(crate) fn viewed_voice(&self) -> Option<Arc<Client>> {
        let s = self.play.as_ref().filter(|s| s.mode == RunMode::Play)?;
        if let Some(v) = self.active_client_view().and_then(|v| v.voice.clone()) {
            return Some(v);
        }
        s.own_voice()
    }

    /// The document and camera on screen, and whether a text box there has
    /// the keyboard.
    fn on_screen(&self) -> (&Document, &Camera, bool) {
        let s = self.play.as_ref().filter(|s| s.multi_window);
        match s.and_then(|s| s.client_windows.get(s.focused_client?)) {
            Some(win) => (&win.doc, &win.cam, win.gui.focus.is_some()),
            None => (&self.doc, &self.cam, self.gui.focus.is_some()),
        }
    }

    /// The microphone button and the marks, over the game view, and the
    /// push-to-talk key.
    pub(crate) fn voice_overlay(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(voice) = self.viewed_voice() else { return };
        let v = voice.view();
        if !v.offered || self.main_menu {
            return;
        }
        let ctx = ui.ctx().clone();
        let (doc, cam, typing) = self.on_screen();
        let key = talk_key(&v.settings);
        let menu = self.play.as_ref().is_some_and(|s| s.game.menu_open);
        let typing = typing || menu || ctx.egui_wants_keyboard_input();
        let down = !typing && ctx.input(|i| i.focused && i.key_down(key));
        if down || v.key_down {
            voice.set_key_down(down);
        }
        let painter = ui.painter_at(rect);
        for user in &v.speaking {
            let head = vc::player(doc, *user).and_then(|p| vc::mouth(doc, p));
            let Some(head) = head else { continue };
            // (beside it: the name and what they write are above)
            let Some(at) = cam.project(rect, head) else { continue };
            let stud = 1.0 / cam.world_per_px(rect, head).max(1e-4);
            let size = (1.3 * stud).clamp(16.0, 34.0);
            let at = at + vec2(mech::VOICE_MARK_ASIDE * stud + size * 0.5, 0.0);
            painter.circle_filled(at, size * 0.5, Color32::from_black_alpha(170));
            mic(&painter, at, size * 0.68, SPEAKING, false);
        }
        let text = label(&v);
        let color = if v.on { TEXT } else { DIM };
        let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), color);
        let size = vec2(galley.size().x + 42.0, 26.0);
        // (the chat is at the top, the player list at the right)
        let pill = Rect::from_min_size(rect.left_bottom() + vec2(12.0, -12.0 - size.y), size);
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(button_id(), (frame, pill)));
        let r = ui.interact(pill, button_id(), Sense::click());
        let r = r.on_hover_text(if v.on { "Turn the microphone off" } else { "Turn the microphone on" });
        let fill = if r.hovered() { Color32::from_rgb(44, 49, 59) } else { PANEL };
        painter.rect_filled(pill, 13.0, fill);
        let icon = match (v.on, v.talking) {
            (true, true) => SPEAKING,
            (true, false) if v.live => LIVE,
            _ => DIM,
        };
        if v.live {
            painter.rect_stroke(pill, 13.0, Stroke::new(1.5, icon), egui::StrokeKind::Inside);
        }
        mic(&painter, pill.left_center() + vec2(18.0, 0.0), 17.0, icon, !v.on);
        painter.galley(pos2(pill.left() + 30.0, pill.center().y - galley.size().y * 0.5), galley, color);
        if r.clicked() {
            voice.set_on(!v.on);
        }
        if let Some(why) = &v.message {
            let galley = painter.layout(why.clone(), FontId::proportional(13.0), TEXT, 300.0);
            let card = galley.size() + vec2(20.0, 14.0);
            let card = Rect::from_min_size(pill.left_top() - vec2(0.0, card.y + 6.0), card);
            painter.rect_filled(card, 8.0, PANEL);
            painter.galley(card.min + vec2(10.0, 7.0), galley, TEXT);
            if ui.interact(card, button_id().with("message"), Sense::click()).clicked() {
                voice.clear_message();
            }
        }
    }
}

/// A microphone, crossed out when it is off.
pub fn mic(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, off: bool) {
    let p = |x: f32, y: f32| center + vec2(x, y) * size;
    let line = Stroke::new((size * 0.09).max(1.2), color);
    painter.rect_filled(Rect::from_min_max(p(-0.16, -0.5), p(0.16, 0.12)), size * 0.16, color);
    let arc = (0..=12).map(|i| {
        let a = std::f32::consts::PI * i as f32 / 12.0;
        p(a.cos() * 0.3, -0.04 + a.sin() * 0.32)
    });
    painter.add(egui::Shape::line(arc.collect(), line));
    painter.line_segment([p(0.0, 0.28), p(0.0, 0.48)], line);
    painter.line_segment([p(-0.18, 0.48), p(0.18, 0.48)], line);
    if off {
        painter.line_segment([p(-0.42, -0.42), p(0.42, 0.46)], Stroke::new(line.width * 2.6, PANEL));
        painter.line_segment([p(-0.42, -0.42), p(0.42, 0.46)], line);
    }
}

/// The menu's Voice page. `keep`: what the player picks is saved (never
/// that the microphone is on).
pub fn page(ui: &mut egui::Ui, voice: &Arc<Client>, keep: bool, rects: &mut HashMap<&'static str, Rect>) {
    let v = voice.view();
    let before = &v.settings;
    let mut now = before.clone();
    let mut on = v.on;
    menu_ui::row(ui, "Microphone", if v.talking { "The others hear you." } else { "" }, |ui| {
        let r = menu_ui::toggle(ui, &mut on);
        rects.insert("microphone", r.rect);
        if r.clicked() {
            voice.set_on(on);
        }
    });
    if let Some(why) = &v.message {
        ui.label(egui::RichText::new(why).size(13.0).color(Color32::from_rgb(255, 170, 120)));
    }
    menu_ui::row(ui, "Talk", "", |ui| {
        let name = |ptt: bool| if ptt { "While a key is held" } else { "Whenever I speak" };
        let r = egui::ComboBox::from_id_salt("voice_talk").selected_text(name(now.push_to_talk)).width(190.0).show_ui(
            ui,
            |ui| {
                for ptt in [false, true] {
                    ui.selectable_value(&mut now.push_to_talk, ptt, name(ptt));
                }
            },
        );
        rects.insert("talk", r.response.rect);
    });
    if now.push_to_talk {
        menu_ui::row(ui, "Key", "", |ui| {
            let mut key = talk_key(&now);
            egui::ComboBox::from_id_salt("voice_key").selected_text(key.name()).width(190.0).show_ui(ui, |ui| {
                for k in KEYS {
                    ui.selectable_value(&mut key, k, k.name());
                }
            });
            now.key = key.name().into();
        });
    }
    let names = voice.devices();
    menu_ui::row(ui, "Use", "", |ui| {
        const SYSTEM: &str = "The system's microphone";
        let shown = now.microphone.clone().unwrap_or_else(|| SYSTEM.into());
        egui::ComboBox::from_id_salt("voice_mic").selected_text(shown).width(260.0).truncate().show_ui(ui, |ui| {
            ui.selectable_value(&mut now.microphone, None, SYSTEM);
            for name in &names {
                ui.selectable_value(&mut now.microphone, Some(name.clone()), name);
            }
        });
    });
    let mut volume = (now.volume * 100.0).round();
    menu_ui::row(ui, "Voice volume", "", |ui| {
        let r = ui.add(egui::Slider::new(&mut volume, 0.0..=200.0).fixed_decimals(0).suffix("%"));
        rects.insert("voice_volume", r.rect);
        if r.changed() {
            now.volume = volume / 100.0;
        }
    });
    ui.add_space(6.0);
    menu_ui::dim(ui, "The microphone starts off in every game. To mute someone, open Players.");
    if now != *before {
        voice.set_settings(now.clone());
        if keep {
            game_settings::update(|s| s.voice = now);
        }
    }
}

/// One player on the menu's Players page: who they are, whether they speak,
/// and a button to mute them, in chat too.
pub fn player_row(ui: &mut egui::Ui, name: &str, user: i64, me: bool, voice: Option<&Client>) -> Option<Rect> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let speaking = voice.is_some_and(|v| {
        let v = v.view();
        if me { v.talking } else { v.speaking.contains(&user) }
    });
    let at = if speaking {
        mic(ui.painter(), rect.left_center() + vec2(10.0, 0.0), 18.0, SPEAKING, false);
        26.0
    } else {
        0.0
    };
    let left = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 90.0));
    left.text(rect.left_center() + vec2(at, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(16.0), TEXT);
    let voice = voice.filter(|_| !me)?;
    let muted = voice.is_muted(user);
    let button = Rect::from_min_size(pos2(rect.right() - 80.0, rect.top() + 3.0), Vec2::new(80.0, 26.0));
    let r = ui.put(button, egui::Button::new(if muted { "Unmute" } else { "Mute" }));
    if r.clicked() {
        voice.set_muted(user, !muted);
    }
    Some(r.rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::types::Variant;
    use rbx_dom_weak::{ustr, InstanceBuilder};
    use renge_engine::voice::Fake;

    fn playing(voice: bool) -> Game {
        let mut game = Game::new(None);
        game.fixed_dt = Some(1.0 / 60.0);
        game.keep_game_settings = false;
        if voice {
            let root = game.doc.dom.root_ref();
            let service = game.doc.find_child(root, "VoiceChatService");
            let service = service.unwrap_or_else(|| game.doc.dom.insert(root, InstanceBuilder::new("VoiceChatService")));
            game.doc.dom.get_by_ref_mut(service).unwrap().properties.insert(ustr("Enabled"), Variant::Bool(true));
        }
        game.start_play(RunMode::Play, &mut (), false, None);
        game
    }

    struct Screen {
        ctx: egui::Context,
        rect: Rect,
    }

    impl Screen {
        fn new(size: Vec2) -> Self {
            let ctx = egui::Context::default();
            let mut fonts = egui::FontDefinitions::default();
            let font = fonts.families[&egui::FontFamily::Proportional].clone();
            fonts.families.insert(egui::FontFamily::Name("bold".into()), font);
            ctx.set_fonts(fonts);
            Self { ctx, rect: Rect::from_min_size(Pos2::ZERO, size) }
        }

        fn draw(&self, game: &mut Game, events: Vec<egui::Event>) {
            game.play_tick(&self.ctx, 1.0 / 60.0, &mut (), false, false);
            let raw = egui::RawInput { screen_rect: Some(self.rect), events, ..Default::default() };
            let rect = self.rect;
            let mut out = self.ctx.run_ui(raw, |ui| {
                game.voice_overlay(ui, rect);
                game.game_menu(ui, rect);
            });
            out.textures_delta.clear();
        }

        fn click(&self, game: &mut Game, pos: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.draw(game, vec![egui::Event::PointerMoved(pos)]);
            self.draw(game, vec![button(true)]);
            self.draw(game, vec![button(false)]);
            self.draw(game, Vec::new());
        }
    }

    #[test]
    fn the_button_is_there_only_with_voice_and_switches_the_microphone() {
        let screen = Screen::new(vec2(800.0, 600.0));
        let button = pos2(30.0, 575.0);
        let mut game = playing(false);
        game.viewed_voice().unwrap().use_fake(Fake::Tone(440.0));
        screen.click(&mut game, button);
        assert!(!over_button(&screen.ctx) && !game.viewed_voice().unwrap().view().on);
        let mut game = playing(true);
        let voice = game.viewed_voice().unwrap();
        voice.use_fake(Fake::Tone(440.0));
        for _ in 0..3 {
            screen.draw(&mut game, Vec::new());
        }
        assert!(voice.view().offered && !voice.view().on, "off until the player says so");
        assert_eq!(label(&voice.view()), "Microphone off");
        screen.click(&mut game, button);
        assert!(over_button(&screen.ctx) && voice.view().on);
        screen.click(&mut game, button);
        assert!(!voice.view().on && !voice.live());
    }

    #[test]
    fn the_voice_page_and_a_message_fit_small_and_large_views() {
        for size in [vec2(320.0, 240.0), vec2(1600.0, 900.0)] {
            let screen = Screen::new(size);
            let mut game = playing(true);
            let voice = game.viewed_voice().unwrap();
            voice.use_fake(Fake::None);
            screen.draw(&mut game, Vec::new());
            game.toggle_game_menu();
            let menu = &mut game.play.as_mut().unwrap().game.menu;
            menu.page = crate::play::game::game_menu::MenuPage::Settings;
            menu.tab = menu_ui::SettingsTab::Voice;
            voice.set_settings(VoiceSettings { push_to_talk: true, ..Default::default() });
            voice.set_on(true);
            let start = std::time::Instant::now();
            while voice.view().message.is_none() {
                assert!(start.elapsed().as_secs() < 20);
                screen.draw(&mut game, Vec::new());
            }
            screen.draw(&mut game, Vec::new());
            assert_eq!(voice.view().message.as_deref(), Some("No microphone was found."));
            let menu = &game.play.as_ref().unwrap().game.menu;
            assert_eq!(menu.tab, menu_ui::SettingsTab::Voice);
            assert!(menu.rects.contains_key("microphone") && menu.rects.contains_key("voice_volume"));
        }
    }
}
