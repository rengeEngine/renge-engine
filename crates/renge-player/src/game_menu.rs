//! The in-game menu (Esc while playing): Resume, Settings, Players, Respawn
//! and leaving. Open, it frees a locked cursor and keeps the game's input,
//! while UserInputService.MouseBehavior keeps whatever the game set.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Sense, Vec2};

use super::*;
use crate::menu_ui::{self, SettingsTab};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuPage {
    #[default]
    Main,
    Settings,
    Players,
    ConfirmLeave,
    ConfirmQuit,
}

/// The client's UserGameSettings the Settings page shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSettings {
    pub sensitivity: f64,
    pub volume: f64,
    pub inverted: bool,
    /// 3D sound for headphones, not loudspeakers.
    pub headphones: bool,
}

impl MenuSettings {
    /// What was chosen before, or how a new player starts.
    pub fn saved() -> Self {
        let s = renge_core::game_settings::load();
        Self {
            sensitivity: s.sensitivity.unwrap_or(0.52),
            volume: s.volume.map_or(1.0, f64::from),
            inverted: s.inverted.unwrap_or(false),
            headphones: s.headphones.unwrap_or(true),
        }
    }

    /// Keeps what differs from `before` for the next run.
    pub fn keep(&self, before: &Self) {
        renge_core::game_settings::update(|saved| {
            if self.sensitivity != before.sensitivity {
                saved.sensitivity = Some(self.sensitivity);
            }
            if self.volume != before.volume {
                saved.volume = Some(self.volume as f32);
            }
            if self.inverted != before.inverted {
                saved.inverted = Some(self.inverted);
            }
            if self.headphones != before.headphones {
                saved.headphones = Some(self.headphones);
            }
        });
    }
}

/// The client's UserGameSettings (library.luau's table; MouseSensitivity,
/// MasterVolume, CameraYInverted), from its Lua state between frames.
pub(crate) fn user_game_settings(lua: &mlua::Lua) -> Option<MenuSettings> {
    let t: mlua::Table = lua.named_registry_value("rs_user_game_settings").ok()?;
    let num = |name: &str| match t.raw_get::<mlua::Value>(name).ok()? {
        mlua::Value::Number(n) => Some(n),
        mlua::Value::Integer(n) => Some(n as f64),
        _ => None,
    };
    Some(MenuSettings {
        sensitivity: num("MouseSensitivity")?,
        volume: num("MasterVolume").unwrap_or(1.0),
        inverted: matches!(t.raw_get::<mlua::Value>("CameraYInverted"), Ok(mlua::Value::Boolean(true))),
        headphones: renge_engine::audio_dsp::headphones(),
    })
}

/// The menu's own state for a play session.
#[derive(Default)]
pub struct MenuState {
    pub page: MenuPage,
    pub tab: SettingsTab,
    /// Where the page and its controls were drawn last frame (self-tests
    /// click them).
    pub rects: HashMap<&'static str, Rect>,
    /// Client Luau to run next tick (UserGameSettings changes).
    pub lua: Vec<String>,
    /// What the Settings page last asked for, shown until this egui time:
    /// the client applies it on its next tick and, on the gameplay worker,
    /// publishes it a frame or two later. Without this a slider snapped back
    /// for those frames.
    shown: Option<(MenuSettings, f64)>,
    /// The view has let go of the cursor for this opening of the menu
    /// (viewport.rs: free_cursor_for_menu); false again once it closes.
    pub cursor_freed: bool,
    invites: crate::menu_ui::Invites,
    /// The game has an Esc menu of its own (renge_engine::esc_menu); its
    /// last request done.
    own: bool,
    done: u64,
}

/// A player on the Players page.
struct Present {
    name: String,
    user: i64,
    me: bool,
}

const MAIN_W: f32 = 320.0;
const PAGE_SIZE: Vec2 = Vec2::new(620.0, 560.0);
const PADDING: f32 = 24.0;

impl Game {
    /// Esc during Play opens the in-game menu, goes back from one of its
    /// pages, and closes it; a focused TextBox or the chat box take Esc first.
    pub fn toggle_game_menu(&mut self) {
        if self.gui.focus.is_some() || self.main_menu {
            return;
        }
        if let Some(s) = self.play.as_mut().filter(|s| s.mode == RunMode::Play && !s.game.chat_open) {
            let g = &mut s.game;
            if g.menu_open && g.menu.page != MenuPage::Main {
                g.menu.page = MenuPage::Main;
                return;
            }
            g.menu_open = !g.menu_open;
            g.menu_events.push(g.menu_open);
            g.menu.page = MenuPage::Main;
        }
        self.tell_own_menu();
    }

    /// The game's own Esc menu is on the screen, in place of the built-in
    /// one: it has the mouse, and the TextBoxes in it the keys.
    pub(crate) fn own_menu_shown(&self) -> bool {
        self.play.as_ref().is_some_and(|s| s.game.menu_open && s.game.menu.own && s.game.menu.page == MenuPage::Main)
    }

    /// What the game's own Esc menu can offer, as attributes of it.
    fn tell_own_menu(&mut self) {
        let (quit, invite) = (self.in_app, self.steam_lobby.is_some());
        if let Some(s) = self.play.as_mut().filter(|s| s.game.menu.own && s.game.menu_open) {
            s.game.menu.lua.push(format!(
                "for _, g in game:GetService('Players').LocalPlayer.PlayerGui:GetChildren() do \
                 if g:GetAttribute('EscMenu') then g:SetAttribute('CanQuit', {quit}) g:SetAttribute('CanInvite', {invite}) end end"
            ));
        }
    }

    /// Does what the game's own Esc menu asked for.
    pub(crate) fn own_menu_actions(&mut self) {
        let own = match self.active_client_view() {
            Some(v) => v.esc_menu.clone(),
            None => {
                let world = self.play.as_ref().and_then(|s| s.client.as_ref()?.world.as_ref());
                world.map(|w| w.input.esc_menu.clone()).unwrap_or_default()
            }
        };
        let Some(g) = self.play.as_mut().map(|s| &mut s.game) else { return };
        g.menu.own = own.gui.is_some();
        if own.asked <= g.menu.done {
            return;
        }
        g.menu.done = own.asked;
        let action = own.action.to_ascii_lowercase();
        let page = match action.as_str() {
            "settings" => Some(MenuPage::Settings),
            "players" => Some(MenuPage::Players),
            "invite" => {
                let lobby = self.steam_lobby;
                if let Some(lobby) = lobby.filter(|_| renge_steam::overlay()) {
                    renge_steam::invite_dialog(lobby);
                    return;
                }
                lobby.map(|_| MenuPage::Players)
            }
            _ => None,
        };
        if page.is_some() || (action == "open" && !g.menu_open) {
            if !g.menu_open {
                self.toggle_game_menu();
            }
            if let (Some(page), Some(s)) = (page, self.play.as_mut()) {
                s.game.menu.page = page;
            }
            return;
        }
        match action.as_str() {
            "resume" => self.close_game_menu(),
            "respawn" => {
                self.close_game_menu();
                if let Some(s) = self.play.as_mut() {
                    s.game.reset_request = true;
                }
            }
            "leave" => self.leave_game(false),
            "quit" => self.leave_game(self.in_app),
            _ => {}
        }
    }

    fn close_game_menu(&mut self) {
        if let Some(s) = self.play.as_mut().filter(|s| s.game.menu_open) {
            s.game.menu_open = false;
            s.game.menu_events.push(false);
            s.game.menu.page = MenuPage::Main;
        }
    }

    /// Keys while the menu is open: Enter answers a question with yes. True
    /// when the menu has the keyboard: the game hears none of these keys.
    pub fn game_menu_keys(&mut self, taps: &[egui::Key]) -> bool {
        let Some(page) = self.play.as_ref().filter(|s| s.game.menu_open).map(|s| s.game.menu.page) else {
            return false;
        };
        if taps.contains(&egui::Key::Enter) {
            match page {
                MenuPage::ConfirmLeave => self.leave_game(false),
                MenuPage::ConfirmQuit => self.leave_game(true),
                _ => {}
            }
        }
        true
    }

    fn leave_game(&mut self, quit: bool) {
        self.close_game_menu();
        self.quit_requested |= quit;
        self.ask_to_leave();
    }

    pub(crate) fn ask_to_leave(&mut self) {
        if let Some(s) = self.play.as_mut() {
            s.game.leave_request = true;
        }
    }

    /// FILE.cursor.json beside a harness shot: the menu and the cursor grab
    /// (what the pause-menu captures check).
    pub fn write_cursor_state(&self, shot: &std::path::Path) {
        let s = self.play.as_ref();
        let body = serde_json::json!({
            "menu_open": s.is_some_and(|s| s.game.menu_open),
            "page": s.map(|s| format!("{:?}", s.game.menu.page)),
            "mouse_behavior": s.map(|s| s.mouse_behavior),
            "grabbed": self.game_grab.is_some(),
            "cursor_hidden": self.game_cursor_hidden,
            "cursor_log": self.cursor_log,
        });
        let _ = std::fs::write(shot.with_extension("cursor.json"), body.to_string());
    }

    /// GuiService's inspect menu shows avatars from a catalog this engine
    /// doesn't have: a script that opens it hears that it closed.
    pub(crate) fn inspect_menu(&mut self) {
        let mut sh = renge_engine::gui::share();
        if sh.inspect.take().is_some() {
            sh.inspect_closed = true;
        }
    }

    /// Frames per second, in a corner (the Show FPS option).
    pub(crate) fn fps_counter(&self, ui: &egui::Ui, rect: Rect) {
        if renge_core::renge_settings::performance_value("show_fps") != "on" {
            return;
        }
        let dt = ui.input(|i| i.stable_dt).max(1e-4);
        let at = rect.right_top() + Vec2::new(-10.0, 8.0);
        let text = format!("{:.0} FPS", 1.0 / dt);
        let painter = ui.painter_at(rect);
        painter.text(at + Vec2::splat(1.0), Align2::RIGHT_TOP, &text, FontId::proportional(15.0), Color32::BLACK);
        painter.text(at, Align2::RIGHT_TOP, &text, FontId::proportional(15.0), Color32::WHITE);
    }

    /// The menu over the game view.
    pub(crate) fn game_menu(&mut self, ui: &mut egui::Ui, rect: Rect) {
        self.inspect_menu();
        self.fps_counter(ui, rect);
        self.own_menu_actions();
        if self.own_menu_shown() {
            return;
        }
        let Some(page) = self.play.as_ref().filter(|s| s.game.menu_open).map(|s| s.game.menu.page) else {
            return;
        };
        ui.painter_at(rect).rect_filled(rect, 0.0, Color32::from_black_alpha(140));
        // The menu takes the mouse over the whole view: nothing under it is
        // hovered or clicked.
        ui.interact(rect, ui.id().with("game_menu_shield"), Sense::click_and_drag());
        let players = self.menu_players();
        // (alone in a game, a list of players says nothing)
        let with_players = players.len() > 1 || self.steam_lobby.is_some();
        let in_game = self.in_app;
        let size = match page {
            MenuPage::Main => {
                let buttons = 4 + usize::from(with_players) + usize::from(in_game);
                Vec2::new(MAIN_W, 2.0 * PADDING + 44.0 + buttons as f32 * (menu_ui::BUTTON_H + 8.0))
            }
            MenuPage::ConfirmLeave | MenuPage::ConfirmQuit => Vec2::new(380.0, 230.0),
            MenuPage::Settings | MenuPage::Players => PAGE_SIZE,
        };
        let size = size.min(rect.size() - Vec2::splat(16.0)).max(Vec2::splat(120.0));
        let container = Rect::from_center_size(rect.center(), size);
        let mut rects = HashMap::from([("container", container), ("page", container)]);
        ui.painter_at(rect).rect_filled(container, CornerRadius::same(12), menu_ui::PANEL);
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("game_menu")
                .max_rect(container.shrink(PADDING.min(size.x * 0.08)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut ui;
        ui.set_clip_rect(container);
        menu_ui::style(ui);
        let mut go = None;
        match page {
            MenuPage::Main => {
                menu_ui::heading(ui, "Menu");
                ui.add_space(4.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let r = menu_ui::button(ui, "Resume", true);
                    rects.insert("resume", r.rect);
                    if r.clicked() {
                        self.close_game_menu();
                    }
                    if menu_ui::button(ui, "Settings", false).clicked() {
                        go = Some(MenuPage::Settings);
                    }
                    if with_players && menu_ui::button(ui, "Players", false).clicked() {
                        go = Some(MenuPage::Players);
                    }
                    if menu_ui::button(ui, "Respawn", false).clicked() {
                        self.close_game_menu();
                        if let Some(s) = self.play.as_mut() {
                            s.game.reset_request = true;
                        }
                    }
                    let leave = if in_game { "Main Menu" } else { "Stop Playing" };
                    if menu_ui::button(ui, leave, false).clicked() {
                        go = Some(MenuPage::ConfirmLeave);
                    }
                    if in_game && menu_ui::button(ui, "Quit", false).clicked() {
                        go = Some(MenuPage::ConfirmQuit);
                    }
                });
            }
            MenuPage::ConfirmLeave | MenuPage::ConfirmQuit => {
                let quit = page == MenuPage::ConfirmQuit;
                menu_ui::heading(ui, if quit { "Quit the game?" } else { "Leave this game?" });
                menu_ui::dim(ui, "Progress the game has not saved is lost.");
                ui.add_space(8.0);
                if menu_ui::button(ui, if quit { "Quit" } else { "Leave" }, true).clicked() {
                    self.leave_game(quit);
                }
                if menu_ui::button(ui, "Cancel", false).clicked() {
                    go = Some(MenuPage::Main);
                }
            }
            MenuPage::Players => {
                if back(ui, "Players") {
                    go = Some(MenuPage::Main);
                }
                let lobby = self.steam_lobby;
                let voice = self.viewed_voice();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for p in &players {
                        if let Some(r) = crate::voice_ui::player_row(ui, &p.name, p.user, p.me, voice.as_deref()) {
                            rects.insert("mute", r);
                        }
                    }
                    if let (Some(lobby), Some(s)) = (lobby, self.play.as_mut()) {
                        ui.add_space(10.0);
                        s.game.menu.invites.show(ui, lobby);
                    }
                });
            }
            MenuPage::Settings => {
                if back(ui, "Settings") {
                    go = Some(MenuPage::Main);
                }
                self.menu_settings(ui, &mut rects);
            }
        }
        if let Some(s) = self.play.as_mut() {
            s.game.menu.rects = rects;
            if let Some(page) = go {
                s.game.menu.page = page;
            }
        }
    }

    /// Everyone here.
    fn menu_players(&self) -> Vec<Present> {
        let names = || {
            let s = self.play.as_ref()?;
            let d = if s.showing == Side::Client { &self.doc } else { s.other_doc.as_ref()? };
            let ps = d.find_child(d.dom.root_ref(), "Players")?;
            let me = d.prop(ps, "LocalPlayer");
            let players = d.dom.get_by_ref(ps)?.children().iter().filter_map(|c| d.dom.get_by_ref(*c));
            Some(
                players
                    .filter(|i| i.class == "Player")
                    .map(|i| Present {
                        name: match i.properties.get(&rbx_dom_weak::ustr("DisplayName")) {
                            Some(Variant::String(t)) if !t.is_empty() => t.clone(),
                            _ => i.name.clone(),
                        },
                        user: match i.properties.get(&rbx_dom_weak::ustr("UserId")) {
                            Some(Variant::Int64(id)) => *id,
                            _ => 0,
                        },
                        me: me == Some(Variant::Ref(i.referent())),
                    })
                    .collect(),
            )
        };
        names().unwrap_or_default()
    }

    fn menu_settings(&mut self, ui: &mut egui::Ui, rects: &mut HashMap<&'static str, Rect>) {
        let now = ui.input(|i| i.time);
        // The client's values: from its Lua state when it runs on this
        // thread, else as the gameplay worker published them with the
        // frame (PlayView.settings); a change just asked for shows at once.
        let live = self
            .play_side_lua(Side::Client)
            .and_then(user_game_settings)
            .or_else(|| self.active_client_view()?.settings)
            .unwrap_or_else(MenuSettings::saved);
        let settings = match self.play.as_ref().and_then(|s| s.game.menu.shown) {
            Some((asked, until)) if now < until => asked,
            _ => live,
        };
        let mut tab = self.play.as_ref().map(|s| s.game.menu.tab).unwrap_or_default();
        let voice = self.viewed_voice().filter(|v| v.view().offered);
        let voice = voice.as_ref().map(|v| (v, self.keep_game_settings));
        let changed = menu_ui::settings(ui, &mut tab, settings, self.fullscreen, voice, rects);
        if let Some(on) = changed.fullscreen {
            self.fullscreen = on;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
        let keep = self.keep_game_settings;
        let Some(g) = self.play.as_mut().map(|s| &mut s.game) else { return };
        g.menu.tab = tab;
        let Some(new) = changed.settings else { return };
        if keep {
            new.keep(&settings);
        }
        g.menu.shown = Some((new, now + 1.0));
        renge_engine::audio_dsp::set_headphones(new.headphones);
        g.menu.lua.push(format!(
            "local s = UserSettings():GetService(\"UserGameSettings\") s.MouseSensitivity = {} s.MasterVolume = {} s.CameraYInverted = {}",
            new.sensitivity, new.volume, new.inverted
        ));
        if new.volume != settings.volume {
            match g.audio.as_mut() {
                Some(a) => a.set_master(new.volume as f32),
                None => renge_engine::audio::set_master_global(new.volume as f32),
            }
        }
    }
}

/// A page's title with a Back button; true when it was pressed.
fn back(ui: &mut egui::Ui, title: &str) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        menu_ui::heading(ui, title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            pressed = ui.button("Back").clicked();
        });
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> Game {
        let mut game = Game::new(None);
        game.fixed_dt = Some(1.0 / 60.0);
        game.start_play(RunMode::Play, &mut (), false, None);
        game
    }

    fn state(game: &Game) -> (bool, MenuPage) {
        let g = &game.play.as_ref().unwrap().game;
        (g.menu_open, g.menu.page)
    }

    #[test]
    fn escape_opens_goes_back_and_closes() {
        let mut game = playing();
        game.toggle_game_menu();
        assert_eq!(state(&game), (true, MenuPage::Main));
        game.play.as_mut().unwrap().game.menu.page = MenuPage::Settings;
        game.toggle_game_menu();
        assert_eq!(state(&game), (true, MenuPage::Main), "back from a page first");
        game.toggle_game_menu();
        assert_eq!(state(&game), (false, MenuPage::Main));
        assert_eq!(game.play.as_ref().unwrap().game.menu_events, [true, false]);
    }

    /// A place whose DefaultUI has a ScreenGui with the attribute EscMenu.
    fn playing_with_its_own(threaded: bool) -> Game {
        let mut game = Game::new(None);
        game.fixed_dt = Some(1.0 / 60.0);
        let d = &mut game.doc;
        let ui = d.find_child(d.dom.root_ref(), "StarterGui").unwrap();
        let button = |name: &str| rbx_dom_weak::InstanceBuilder::new("TextButton").with_name(name);
        d.dom.insert(
            ui,
            rbx_dom_weak::InstanceBuilder::new("ScreenGui")
                .with_name("Pause")
                .with_property("Attributes", rbx_dom_weak::types::Attributes::new().with("EscMenu", Variant::Bool(true)))
                .with_child(button("Resume"))
                .with_child(button("Settings")),
        );
        if threaded {
            game.start_play_threaded(RunMode::Play, &mut (), false, None);
        } else {
            game.start_play(RunMode::Play, &mut (), false, None);
        }
        game
    }

    fn frames(game: &mut Game, n: usize) {
        let ctx = egui::Context::default();
        for _ in 0..n {
            game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
            game.own_menu_actions();
            if game.has_play_worker() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn a_game_shows_its_own_menu_and_is_obeyed() {
        for threaded in [false, true] {
            let mut game = playing_with_its_own(threaded);
            let client = |game: &mut Game, code: &str| {
                let gui = "local gui = game:GetService('Players').LocalPlayer.PlayerGui:WaitForChild('Pause', 5) ";
                assert_eq!(game.run_luau_client(0, &format!("{gui}{code}")), None, "threaded {threaded}");
            };
            frames(&mut game, 40);
            assert!(!game.own_menu_shown());
            client(&mut game, "assert(not gui.Enabled, 'shown while closed')");
            game.toggle_game_menu();
            assert!(game.own_menu_shown() && game.any_menu_open(), "it frees the cursor");
            frames(&mut game, 40);
            client(&mut game, "assert(gui.Enabled and gui:GetAttribute('CanQuit') == false, 'not shown or not told')");
            // Settings: the built-in page over it, and back.
            client(&mut game, "gui.MenuAction:Fire('Settings')");
            frames(&mut game, 40);
            assert_eq!(state(&game), (true, MenuPage::Settings));
            assert!(!game.own_menu_shown(), "the page has the mouse");
            game.toggle_game_menu();
            assert!(game.own_menu_shown());
            client(&mut game, "gui.MenuAction:Fire('Resume')");
            frames(&mut game, 40);
            assert_eq!(state(&game), (false, MenuPage::Main));
            client(&mut game, "assert(not gui.Enabled, 'still shown')");
            // What was asked for is done once.
            game.toggle_game_menu();
            frames(&mut game, 20);
            assert!(game.own_menu_shown());
            client(&mut game, "gui.MenuAction:Fire('Leave')");
            for _ in 0..40 {
                if game.play.as_ref().is_none_or(|s| s.game.leave_request) {
                    break;
                }
                frames(&mut game, 1);
            }
            assert!(game.play.as_ref().is_none_or(|s| !s.game.menu_open));
            assert!(!game.quit_requested);
            game.stop_play(&mut ());
        }
    }

    #[test]
    fn enter_answers_the_leave_question_and_nothing_else() {
        let mut game = playing();
        assert!(!game.game_menu_keys(&[egui::Key::Enter]), "closed: the game has the keys");
        game.toggle_game_menu();
        assert!(game.game_menu_keys(&[egui::Key::Enter]));
        assert!(!game.play.as_ref().unwrap().game.leave_request);
        game.play.as_mut().unwrap().game.menu.page = MenuPage::ConfirmQuit;
        assert!(game.game_menu_keys(&[egui::Key::Enter]));
        assert!(game.play.as_ref().unwrap().game.leave_request && game.quit_requested);
        assert!(!state(&game).0);
    }

    #[test]
    fn every_page_draws_inside_small_and_large_views() {
        let mut game = playing();
        game.toggle_game_menu();
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        let font = fonts.families[&egui::FontFamily::Proportional].clone();
        fonts.families.insert(egui::FontFamily::Name("bold".into()), font);
        ctx.set_fonts(fonts);
        for size in [egui::vec2(320.0, 240.0), egui::vec2(1600.0, 900.0)] {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, size);
            for page in
                [MenuPage::Main, MenuPage::Settings, MenuPage::Players, MenuPage::ConfirmLeave, MenuPage::ConfirmQuit]
            {
                game.play.as_mut().unwrap().game.menu.page = page;
                let raw = egui::RawInput { screen_rect: Some(rect), ..Default::default() };
                ctx.run_ui(raw, |ui| game.game_menu(ui, rect)).textures_delta.clear();
                let drawn = game.play.as_ref().unwrap().game.menu.rects["container"];
                assert!(rect.contains_rect(drawn), "{page:?} in {size:?}: {drawn:?}");
            }
        }
    }
}
