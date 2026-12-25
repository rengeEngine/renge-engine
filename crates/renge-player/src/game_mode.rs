//! The player as a game of its own: it opens on the main menu
//! (main_menu.rs), plays the place, hosts it or joins a friend, and comes
//! back to the menu. An exported game always runs so; `--main-menu` tries it
//! with any place.

use std::time::Duration;

use renge_core::doc::Document;
use renge_core::game_info::{GameInfo, NO_MENU};
use renge_core::renge_settings as rs;

use crate::game::{Game, GameHost};
use crate::main_menu::{self, Choice, MainMenu};
use crate::play::network::Network;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Menu,
    Playing,
}

pub(crate) struct GameMode {
    pub info: GameInfo,
    place: Document,
    menu: MainMenu,
    stage: Stage,
    /// The frame the menu was opened in.
    menu_frame: u64,
    /// A session to join once this one has ended.
    next: Option<u64>,
    /// Core UI as the run asked for it; the menu shows none.
    core_gui: bool,
    fullscreen: Option<bool>,
}

/// What the app does next.
#[derive(Default)]
pub(crate) struct Next {
    pub start_play: bool,
    pub network: Option<Network>,
    pub quit: bool,
}

impl GameMode {
    /// `game` has the place open.
    pub fn new(game: &mut Game, info: GameInfo, error: Option<String>) -> Self {
        if info.steam {
            renge_steam::set_app_id(info.steam_app);
            // (the overlay hooks a game early; without Steam it still plays)
            if let Err(why) = renge_steam::start() {
                game.info(format!("Steam: {why}"));
            }
            game.account.player = crate::play::network::own_user();
        }
        game.in_app = true;
        let place = std::mem::replace(&mut game.doc, Document::new_place());
        let mut mode = Self {
            info,
            place,
            menu: MainMenu::default(),
            stage: Stage::Playing,
            menu_frame: 0,
            next: None,
            core_gui: game.show_core_gui,
            fullscreen: None,
        };
        mode.menu.message = error;
        mode
    }

    fn open(&self, game: &mut Game, doc: Document) {
        game.doc = doc;
        game.reset_place_caches();
        if !game.use_saved_camera() {
            game.frame_all();
        }
    }

    fn place(&self) -> Document {
        self.place.clone_for_play(self.place.title.clone())
    }

    /// The first screen.
    pub fn begin(&mut self, game: &mut Game) -> Next {
        if let Some(lobby) = renge_steam::launch_lobby(std::env::args()) {
            return self.choose(game, Choice::Join(lobby));
        }
        if self.info.main_menu == NO_MENU && self.menu.message.is_none() {
            return self.choose(game, Choice::Play);
        }
        self.show_menu(game)
    }

    fn show_menu(&mut self, game: &mut Game) -> Next {
        self.stage = Stage::Menu;
        self.menu_frame = game.frame_no;
        self.menu.custom = false;
        game.quit_requested = false;
        game.steam_lobby = None;
        game.show_core_gui = false;
        game.main_menu = true;
        self.open(game, self.place());
        let c = &game.cam;
        let back = -c.forward();
        let right = glam::Vec3::Y.cross(back).normalize_or(glam::Vec3::X);
        let up = back.cross(right);
        let p = c.pos;
        let camera = [
            p.x, p.y, p.z, right.x, up.x, back.x, right.y, up.y, back.y, right.z, up.z, back.z,
        ];
        let message = if main_menu::tells_messages(&self.place, &self.info) { self.menu.message.take() } else { None };
        let Some(menu) = main_menu::custom_menu(&self.place, &self.info, camera, &message.unwrap_or_default()) else {
            if !self.info.main_menu.is_empty() && self.info.main_menu != NO_MENU {
                game.error(format!("Main menu: DefaultUI has no ScreenGui named {:?}", self.info.main_menu));
            }
            return Next::default();
        };
        self.open(game, menu);
        self.menu.custom = true;
        Next { start_play: true, ..Next::default() }
    }

    fn choose(&mut self, game: &mut Game, choice: Choice) -> Next {
        let network = match choice {
            Choice::Quit => return Next { quit: true, ..Next::default() },
            Choice::Play => None,
            Choice::Host => Some(Network::host(&self.info.title, true)),
            Choice::Join(lobby) => Some(Network::join(lobby)),
        };
        game.stop_play(&mut ());
        self.stage = Stage::Playing;
        self.menu.custom = false;
        game.main_menu = false;
        game.show_core_gui = self.core_gui;
        self.open(game, if matches!(choice, Choice::Join(_)) { Document::new_place() } else { self.place() });
        Next { start_play: network.is_none(), network, quit: false }
    }

    /// Draws the menu over the view, and takes invites accepted in Steam.
    pub fn frame(&mut self, ui: &mut egui::Ui, rect: egui::Rect, game: &mut Game, host: &mut dyn GameHost) -> Option<Next> {
        self.keep_window(ui.ctx(), game);
        if let Some(lobby) = renge_steam::take_join_request().filter(|_| self.info.steam) {
            if self.stage == Stage::Playing && game.is_playing() {
                // (this game saves first)
                self.next = Some(lobby);
                game.ask_to_leave();
                return None;
            }
            game.stop_play(host);
            return Some(self.choose(game, Choice::Join(lobby)));
        }
        if self.stage != Stage::Menu {
            return None;
        }
        self.check_custom(game);
        let choice = self.menu.show(ui, rect, game, &self.info)?;
        Some(self.choose(game, choice))
    }

    /// A menu whose session ended gives way to the built-in one. It has a
    /// few frames to start.
    fn check_custom(&mut self, game: &Game) {
        self.menu.custom &= game.is_playing() || game.frame_no < self.menu_frame + 3;
    }

    pub fn in_menu(&self) -> bool {
        self.stage == Stage::Menu
    }

    /// A game ended: back to the menu, or out of a game without one.
    pub fn ended(&mut self, game: &mut Game, host: &mut dyn GameHost, why: Option<String>) -> Next {
        let quit = game.quit_requested || (self.info.main_menu == NO_MENU && why.is_none());
        game.stop_play(host);
        if let Some(lobby) = self.next.take().filter(|_| !game.quit_requested) {
            return self.choose(game, Choice::Join(lobby));
        }
        if quit {
            return Next { quit: true, ..Next::default() };
        }
        self.menu.message = why;
        self.show_menu(game)
    }

    /// Fullscreen is kept for the next run.
    fn keep_window(&mut self, ctx: &egui::Context, game: &mut Game) {
        match self.fullscreen {
            None => {
                game.fullscreen = rs::performance_value("fullscreen") == "on";
                if game.fullscreen {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                }
            }
            Some(was) if was != game.fullscreen => {
                rs::set_performance("fullscreen", if game.fullscreen { "on" } else { "off" });
                rs::flush();
            }
            _ => {}
        }
        self.fullscreen = Some(game.fullscreen);
    }
}

/// How long until the next frame, `spent` into this one. `None`: at once,
/// at the pace the screen sets.
pub(crate) fn frame_wait(limit: Option<f32>, spent: Duration) -> Option<Duration> {
    let frame = Duration::from_secs_f32(1.0 / limit.filter(|f| *f >= 1.0)?);
    Some(frame.saturating_sub(spent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(main_menu: &str) -> (Game, GameMode) {
        let mut game = Game::new(None);
        let info = GameInfo { steam: false, main_menu: main_menu.into(), ..Default::default() };
        let mode = GameMode::new(&mut game, info, None);
        (game, mode)
    }

    #[test]
    fn starts_on_the_menu_and_comes_back_to_it() {
        let (mut game, mut mode) = mode("");
        let next = mode.begin(&mut game);
        assert!(mode.in_menu() && !next.start_play && !next.quit);
        let next = mode.choose(&mut game, Choice::Play);
        assert!(!mode.in_menu() && next.start_play && next.network.is_none());
        let next = mode.ended(&mut game, &mut (), Some("The host left".into()));
        assert!(mode.in_menu() && !next.quit);
        assert_eq!(mode.menu.message.as_deref(), Some("The host left"));
        mode.choose(&mut game, Choice::Play);
        game.quit_requested = true;
        assert!(mode.ended(&mut game, &mut (), None).quit);
    }

    #[test]
    fn the_games_own_menu_is_back_after_a_game() {
        let mut game = Game::new(None);
        let root = game.doc.dom.root_ref();
        let gui = game.doc.find_child(root, "StarterGui").unwrap();
        game.doc.dom.insert(gui, rbx_dom_weak::InstanceBuilder::new("ScreenGui").with_name("Title"));
        let info = GameInfo { steam: false, main_menu: "Title".into(), ..Default::default() };
        let mut mode = GameMode::new(&mut game, info, None);
        mode.begin(&mut game);
        assert!(mode.menu.custom);
        mode.choose(&mut game, Choice::Play);
        game.frame_no += 1000;
        assert!(mode.ended(&mut game, &mut (), None).start_play);
        game.frame_no += 1;
        mode.check_custom(&game);
        assert!(mode.menu.custom);
        // (one that never started, or stopped)
        game.frame_no += 10;
        mode.check_custom(&game);
        assert!(!mode.menu.custom);
    }

    #[test]
    fn without_a_menu_it_plays_at_once_and_quits_after() {
        let (mut game, mut mode) = mode(NO_MENU);
        assert!(mode.begin(&mut game).start_play);
        assert!(mode.ended(&mut game, &mut (), None).quit);
    }

    #[test]
    fn a_frame_limit_waits_out_the_rest_of_the_frame() {
        let ms = Duration::from_millis;
        assert_eq!(frame_wait(None, ms(3)), None);
        assert_eq!(frame_wait(Some(50.0), ms(5)), Some(ms(15)));
        assert_eq!(frame_wait(Some(50.0), ms(50)), Some(ms(0)));
    }
}
