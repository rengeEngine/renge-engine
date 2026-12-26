//! An exported game's main menu: the built-in one (Play, Host Game, Join
//! Game, Settings, Quit over a view of the place), or the ScreenGui the game
//! names instead (`GameInfo::main_menu`), run as a small game of its own.

use egui::{Color32, CornerRadius, Rect, RichText, Vec2};
use rbx_dom_weak::types::{Attributes, Variant};
use rbx_dom_weak::InstanceBuilder;
use renge_core::doc::{self, Document};
use renge_core::game_info::GameInfo;

use crate::game::Game;
use crate::menu_ui::{self, SettingsTab};
use crate::play::game::game_menu::MenuSettings;

/// What the player chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Play,
    Host,
    Join(u64),
    Quit,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    #[default]
    Main,
    Settings,
    Join,
}

#[derive(Default)]
pub struct MainMenu {
    page: Page,
    tab: SettingsTab,
    join: String,
    /// Why the last game ended, when it wasn't the player's doing.
    pub message: Option<String>,
    /// The game's own menu is on the screen.
    pub custom: bool,
    /// Its last request taken (`action`).
    taken: Option<String>,
}

/// The actions a button of a custom menu can have (its `MenuAction`
/// attribute, or its name).
const ACTIONS: [&str; 5] = ["Play", "Host", "Join", "Settings", "Quit"];

/// Shows the custom menu to the player and passes on what its buttons do.
/// `CAMERA` becomes the view the place was saved with.
const CUSTOM_MENU: &str = r#"
local gui = script:FindFirstChildOfClass("ScreenGui")
local player = game:GetService("Players").LocalPlayer
local camera = world.CurrentCamera
camera.CameraType = Enum.CameraType.Scriptable
camera.CFrame = CFrame.new(CAMERA)
local asked = 0
local function act(action, lobby)
	asked += 1
	player:SetAttribute("MainMenuAction", asked .. ":" .. action .. if lobby then " " .. tostring(lobby) else "")
end
local event = Instance.new("BindableEvent")
event.Name = "MenuAction"
event.Event:Connect(function(action, lobby) act(tostring(action), lobby) end)
event.Parent = gui
local function watch(button)
	if not button:IsA("GuiButton") then return end
	button.Activated:Connect(function()
		act(tostring(button:GetAttribute("MenuAction") or button.Name))
	end)
end
for _, d in gui:GetDescendants() do watch(d) end
gui.DescendantAdded:Connect(watch)
gui.Enabled = true
gui.Parent = player:WaitForChild("PlayerGui")
-- (its own scripts may still be making it)
task.wait()
task.wait()
if asked == 0 then player:SetAttribute("MainMenuAction", "0:Shown") end
"#;

/// The place as a backdrop for its own main menu: no character and none of
/// the game's scripts but the menu's. `message`: why the last game ended.
pub fn custom_menu(place: &Document, info: &GameInfo, camera: [f32; 12], message: &str) -> Option<Document> {
    info.menu_gui(place)?;
    let mut d = place.clone_for_play(place.title.clone());
    let root = d.dom.root_ref();
    let menu = d.dom.clone_within(info.menu_gui(&d)?);
    let first = d
        .find_child(root, "ReplicatedFirst")
        .unwrap_or_else(|| d.dom.insert(root, InstanceBuilder::new("ReplicatedFirst").with_name("ReplicatedFirst")));
    let mut gone = Vec::new();
    for name in ["ReplicatedFirst", "ServerScriptService", "StarterGui", "StarterPack", "StarterPlayer"] {
        if let Some(r) = d.find_child(root, name) {
            gone.extend(d.dom.get_by_ref(r).map(|i| i.children().to_vec()).unwrap_or_default());
        }
    }
    let scripts = d.dom.descendants().filter(|i| doc::is_a(&i.class, "BaseScript")).map(|i| i.referent());
    gone.extend(scripts.filter(|r| !under(&d, *r, menu)).collect::<Vec<_>>());
    for r in gone {
        if d.exists(r) {
            d.dom.destroy(r);
        }
    }
    let camera = camera.map(|v| v.to_string()).join(", ");
    let script = d.dom.insert(
        first,
        InstanceBuilder::new("LocalScript")
            .with_name("MainMenu")
            .with_property("Source", CUSTOM_MENU.replace("CAMERA", &camera)),
    );
    d.dom.transfer_within(menu, script);
    // What the menu can say and offer.
    let mut a = attributes(&d, menu);
    for (key, text) in
        [("Title", &*info.title), ("Subtitle", &info.subtitle), ("Version", &info.version), ("Author", &info.author), ("Message", message)]
    {
        a.insert(key.into(), Variant::String(text.into()));
    }
    a.insert("CanHost".into(), Variant::Bool(info.multiplayer && info.steam));
    if let Some(i) = d.dom.get_by_ref_mut(menu) {
        i.properties.insert("Attributes".into(), Variant::Attributes(a));
    }
    // Its server scripts, which read what the game saved, run where scripts do.
    if let Some(code) = d.find_child(root, "ServerScriptService") {
        let server = d.dom.descendants_of(menu).filter(|i| i.class == "Script").map(|i| i.referent()).collect::<Vec<_>>();
        for s in server {
            d.dom.transfer_within(s, code);
        }
    }
    for (service, key, value) in [
        ("Players", "CharacterAutoLoads", Variant::Bool(false)),
        ("StarterPlayer", "CreateDefaultPlayerModule", Variant::Bool(false)),
    ] {
        if let Some(i) = d.find_child(root, service).and_then(|r| d.dom.get_by_ref_mut(r)) {
            i.properties.insert(key.into(), value);
        }
    }
    Some(d)
}

fn attributes(d: &Document, r: rbx_dom_weak::types::Ref) -> Attributes {
    match d.prop(r, "Attributes") {
        Some(Variant::Attributes(a)) => a,
        _ => Attributes::new(),
    }
}

/// The game's menu has a `Message` attribute: it says itself why the last
/// game ended. Any other gives way to the built-in menu, which does.
pub(crate) fn tells_messages(place: &Document, info: &GameInfo) -> bool {
    info.menu_gui(place).is_some_and(|m| attributes(place, m).get("Message").is_some())
}

fn under(d: &Document, mut r: rbx_dom_weak::types::Ref, top: rbx_dom_weak::types::Ref) -> bool {
    while let Some(i) = d.dom.get_by_ref(r) {
        if r == top {
            return true;
        }
        r = i.parent();
    }
    false
}

/// The last thing asked of a custom menu, as `NUMBER:ACTION`.
pub(crate) fn action(d: &Document) -> Option<String> {
    let players = d.find_child(d.dom.root_ref(), "Players")?;
    let player = d.find_child(players, "Player")?;
    match d.prop(player, "Attributes")? {
        Variant::Attributes(a) => match a.get("MainMenuAction")? {
            Variant::String(s) => Some(s.clone()),
            Variant::BinaryString(b) => String::from_utf8(b.clone().into_vec()).ok(),
            _ => None,
        },
        _ => None,
    }
}

impl MainMenu {
    /// Draws the menu over `rect`; what was chosen, if anything.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect, game: &mut Game, info: &GameInfo) -> Option<Choice> {
        let mut choice = None;
        // (from the game's own thread, when it has one)
        let view = game.play.as_ref().and_then(|s| s.presentation.as_ref());
        let asked = view.map_or_else(|| action(&game.doc), |v| v.menu_action.clone());
        let asked = asked.filter(|_| self.custom && game.is_playing());
        let new = asked.is_some() && asked != self.taken;
        self.taken = asked;
        if let Some(a) = self.taken.as_ref().filter(|_| new).and_then(|a| a.split_once(':')).map(|(_, a)| a) {
            let (a, lobby) = a.split_once(' ').unwrap_or((a, ""));
            match ACTIONS.iter().find(|name| a.eq_ignore_ascii_case(name)) {
                Some(&"Play") => choice = Some(Choice::Play),
                Some(&"Host") if info.multiplayer => choice = Some(Choice::Host),
                Some(&"Join") if info.multiplayer => match renge_steam::parse_lobby(lobby) {
                    Some(lobby) => choice = Some(Choice::Join(lobby)),
                    None => self.page = Page::Join,
                },
                Some(&"Settings") => self.page = Page::Settings,
                Some(&"Quit") => choice = Some(Choice::Quit),
                _ => {}
            }
        }
        if self.custom && self.page == Page::Main && self.message.is_none() {
            if self.taken.is_none() {
                // (not the place without its menu, while that starts)
                ui.painter_at(rect).rect_filled(rect, 0.0, Color32::BLACK);
            }
            return choice;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.page = Page::Main;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(if self.page == Page::Main { 70 } else { 150 }));
        ui.interact(rect, ui.id().with("main_menu_shield"), egui::Sense::click_and_drag());
        let column = if self.page == Page::Main {
            // A band down the left side.
            let w = 380.0f32.min(rect.width() - 24.0);
            let left = rect.left() + (rect.width() * 0.07).clamp(12.0, 110.0).min(rect.width() - w);
            let band = Rect::from_min_size(egui::pos2(left, rect.top()), Vec2::new(w, rect.height()));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(14, 16, 20, 200));
            band.shrink2(Vec2::new(32.0, (rect.height() * 0.12).min(90.0)))
        } else {
            let size = Vec2::new(660.0, 600.0).min(rect.size() - Vec2::splat(16.0));
            let panel = Rect::from_center_size(rect.center(), size);
            painter.rect_filled(panel, CornerRadius::same(12), menu_ui::PANEL);
            panel.shrink(24.0)
        };
        let layout = egui::Layout::top_down(egui::Align::Min);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("main_menu").max_rect(column).layout(layout));
        let ui = &mut ui;
        menu_ui::style(ui);
        match self.page {
            Page::Main => {
                ui.add(egui::Label::new(RichText::new(&info.title).font(menu_ui::bold(40.0)).color(Color32::WHITE)).wrap());
                if !info.subtitle.is_empty() {
                    ui.label(RichText::new(&info.subtitle).size(16.0).color(menu_ui::DIM));
                }
                ui.add_space(28.0);
                if let Some(m) = &self.message {
                    ui.colored_label(Color32::from_rgb(255, 150, 120), m);
                    ui.add_space(8.0);
                }
                if menu_ui::button(ui, "Play", true).clicked() {
                    choice = Some(Choice::Play);
                }
                if info.multiplayer && info.steam {
                    if menu_ui::button(ui, "Host Game", false).clicked() {
                        choice = Some(Choice::Host);
                    }
                    if menu_ui::button(ui, "Join Game", false).clicked() {
                        self.page = Page::Join;
                    }
                }
                if menu_ui::button(ui, "Settings", false).clicked() {
                    self.page = Page::Settings;
                }
                if menu_ui::button(ui, "Quit", false).clicked() {
                    choice = Some(Choice::Quit);
                }
                let mut foot = String::new();
                if !info.version.is_empty() {
                    foot = format!("Version {}", info.version);
                }
                if !info.author.is_empty() {
                    foot = if foot.is_empty() { info.author.clone() } else { format!("{foot}  ·  {}", info.author) };
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| menu_ui::dim(ui, &foot));
            }
            Page::Settings => {
                self.title(ui, "Settings");
                let now = MenuSettings::saved();
                let changed = menu_ui::settings(ui, &mut self.tab, now, game.fullscreen, None, &mut Default::default());
                if let Some(on) = changed.fullscreen {
                    game.fullscreen = on;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
                }
                if let Some(new) = changed.settings {
                    new.keep(&now);
                    renge_engine::audio::set_master_global(new.volume as f32);
                    renge_engine::audio_dsp::set_headphones(new.headphones);
                }
            }
            Page::Join => {
                self.title(ui, "Join a game");
                menu_ui::dim(ui, "Accept a friend's invite in Steam, or enter the lobby number they give you.");
                ui.add_space(8.0);
                let field = egui::TextEdit::singleline(&mut self.join).hint_text("Lobby number");
                ui.add_sized(Vec2::new(ui.available_width(), 36.0), field.margin(egui::Margin::symmetric(10, 8)));
                let lobby = renge_steam::parse_lobby(&self.join);
                let join = ui.add_enabled_ui(lobby.is_some(), |ui| menu_ui::button(ui, "Join", true)).inner;
                if let Some(lobby) = lobby.filter(|_| join.clicked()) {
                    choice = Some(Choice::Join(lobby));
                }
            }
        }
        if choice.is_some() {
            self.page = Page::Main;
            self.message = None;
        }
        choice
    }

    fn title(&mut self, ui: &mut egui::Ui, title: &str) {
        ui.horizontal(|ui| {
            menu_ui::heading(ui, title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Back").clicked() {
                    self.page = Page::Main;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renge_engine::runtime::{RunMode, Side};

    fn place() -> (Document, GameInfo) {
        let mut d = Document::new_place();
        let root = d.dom.root_ref();
        let sg = d.find_child(root, "StarterGui").unwrap();
        d.dom.insert(
            sg,
            InstanceBuilder::new("ScreenGui")
                .with_name("Title")
                .with_child(InstanceBuilder::new("TextButton").with_name("Play"))
                .with_child(
                    InstanceBuilder::new("LocalScript")
                        .with_property("Source", "script.Parent:SetAttribute('Ran', true)".to_string()),
                ),
        );
        let ws = d.workspace().unwrap();
        d.dom.insert(ws, InstanceBuilder::new("Script").with_property("Source", "workspace.Name = 'Bad'".to_string()));
        let info = GameInfo { main_menu: "Title".into(), ..GameInfo::of(&d) };
        info.save(&mut d);
        (d, info)
    }

    const CAMERA: [f32; 12] = [1.0, 20.0, 30.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn play(d: Document) -> Game {
        let mut game = Game::new(None);
        game.doc = d;
        game.fixed_dt = Some(1.0 / 60.0);
        game.start_play(RunMode::Play, &mut (), false, None);
        let ctx = egui::Context::default();
        for _ in 0..30 {
            game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
        }
        game
    }

    #[test]
    fn a_custom_menu_runs_alone_and_reports_its_buttons() {
        let (d, info) = place();
        let mut game = play(custom_menu(&d, &info, CAMERA, "").unwrap());
        let check = r#"
            local p = game:GetService("Players").LocalPlayer
            local gui = p.PlayerGui:FindFirstChild("Title")
            assert(gui, "the menu is not shown")
            assert(gui:GetAttribute("Ran"), "the menu's own script did not run")
            assert(not p.Character, "a character spawned")
            assert(workspace.Name == "World", "the game's scripts ran")
            assert((workspace.CurrentCamera.CFrame.Position - Vector3.new(1, 20, 30)).Magnitude < 0.01, "camera moved")
            gui.MenuAction:Fire("Play")
        "#;
        assert_eq!(game.run_luau(Side::Client, check), None);
        assert_eq!(action(&game.doc).as_deref(), Some("1:Play"));
    }

    #[test]
    fn a_custom_menu_is_told_about_the_game_and_can_join_a_lobby() {
        let (mut d, info) = place();
        let gui = info.menu_gui(&d).unwrap();
        assert!(!tells_messages(&d, &info));
        d.dom.get_by_ref_mut(gui).unwrap().properties.insert(
            "Attributes".into(),
            Variant::Attributes(Attributes::new().with("Message", Variant::String(String::new()))),
        );
        d.dom.insert(
            gui,
            InstanceBuilder::new("Script").with_property("Source", "world:SetAttribute('Saved', 5)".to_string()),
        );
        assert!(tells_messages(&d, &info));
        let info = GameInfo { title: "Cave".into(), ..info };
        let stored = d.find_child(d.dom.root_ref(), "ServerStorage").unwrap();
        d.dom.insert(stored, InstanceBuilder::new("Folder").with_name("Maps"));
        let menu = custom_menu(&d, &info, CAMERA, "The host left").unwrap();
        let stored = menu.find_child(menu.dom.root_ref(), "ServerStorage").unwrap();
        assert!(menu.child_named(stored, "Maps").is_some(), "its scripts can show what is stored");
        let mut game = play(menu);
        assert_eq!(action(&game.doc).as_deref(), Some("0:Shown"));
        let check = r#"
            local gui = game:GetService("Players").LocalPlayer.PlayerGui.Title
            assert(gui:GetAttribute("Title") == "Cave" and gui:GetAttribute("Message") == "The host left")
            assert(gui:GetAttribute("CanHost") == true)
            assert(world:GetAttribute("Saved") == 5, "the menu's server script did not run")
            gui.MenuAction:Fire("Join", "109775241000000000")
        "#;
        assert_eq!(game.run_luau(Side::Client, check), None);
        let asked = action(&game.doc).unwrap();
        assert_eq!(asked, "1:Join 109775241000000000");
        assert_eq!(renge_steam::parse_lobby(asked.split_once(' ').unwrap().1), Some(109775241000000000));
    }

    /// Exported games run on a thread of their own; the window draws the menu.
    #[test]
    fn a_custom_menu_is_heard_from_the_games_thread() {
        let (d, info) = place();
        let mut game = Game::new(None);
        game.doc = custom_menu(&d, &info, CAMERA, "").unwrap();
        game.start_play_threaded(RunMode::Play, &mut (), false, None);
        assert!(game.has_play_worker());
        let mut menu = MainMenu { custom: true, ..Default::default() };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0));
        let (mut choice, mut error) = (None, Some("not run".to_string()));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while choice.is_none() && std::time::Instant::now() < end {
            game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
            if error.is_some() {
                let fire = "game:GetService('Players').LocalPlayer.PlayerGui.Title.MenuAction:Fire('Play')";
                error = game.run_luau_client(0, fire);
            }
            let mut out = ctx.run_ui(Default::default(), |ui| choice = menu.show(ui, rect, &mut game, &info));
            out.textures_delta.clear();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(error, None);
        assert!(matches!(choice, Some(Choice::Play)));
        game.stop_play(&mut ());
    }

    #[test]
    fn the_menu_screen_stays_out_of_the_game_itself() {
        let (d, _) = place();
        let mut game = play(d);
        let check = r#"
            local p = game:GetService("Players").LocalPlayer
            assert(p.Character, "no character")
            assert(not p.PlayerGui:FindFirstChild("Title"), "the main menu covers the game")
        "#;
        assert_eq!(game.run_luau(Side::Client, check), None);
    }

    #[test]
    fn a_place_without_one_uses_the_built_in_menu() {
        let d = Document::new_place();
        assert!(custom_menu(&d, &GameInfo::of(&d), CAMERA, "").is_none());
        let missing = GameInfo { main_menu: "Gone".into(), ..Default::default() };
        assert!(custom_menu(&d, &missing, CAMERA, "").is_none());
    }
}
