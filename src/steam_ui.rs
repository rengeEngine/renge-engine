//! The Steam menu: playing and editing the open place with friends.
//!
//! Hosting Play starts a player process (`--play-host`) on a copy of the
//! place, so the editor stays usable. Editing together runs here, over
//! `renge_player::co_edit`. A team test plays the place an editing session
//! shares: whoever starts it hosts it in a player process, the others join
//! with one, and the editors carry their messages over the session's lobby
//! (`renge_steam::relay`). Steam itself starts with the first session or
//! join, never before: it shows the user as playing from then on.
use std::collections::HashSet;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::RichText;
use rbx_dom_weak::types::Ref;
use renge_core::mech::{CO_EDIT_SEND_MS, STEAM_FRIENDS_REFRESH_MS};
use renge_engine::theme;
use renge_player::co_edit::{CoEdit, Event, Person};
use renge_player::play::{SESSION_FAILED, SESSION_OPEN, TEST_OPEN};
use renge_steam::relay::{self, Address, Bridge};
use renge_steam::{Friend, Link, Listener, Mode, Status};
use std::sync::{atomic::AtomicU64, Arc};

use crate::app::{Editor, PendingAction};

/// Who plays in a team test's window here, and how it reaches this editor.
fn player_env(address: Option<&Address>) -> Vec<(&'static str, String)> {
    let mut env = Vec::new();
    env.extend(renge_steam::me().map(|me| (relay::PLAYER_VAR, relay::player(&me))));
    env.extend(address.map(|a| (relay::TOKEN_VAR, a.token.clone())));
    env
}

/// Runs this program as a player window. `place` is its file, removed with it.
fn start_player(args: &[String], env: &[(&str, String)], place: PathBuf) -> Result<PlayHost, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command.args(args).envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::piped());
    let mut child = command.spawn().map_err(|e| {
        let _ = std::fs::remove_file(&place);
        e.to_string()
    })?;
    let (tx, lines) = channel();
    if let Some(out) = child.stdout.take() {
        // (read to the end: a full pipe would stop the player)
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    Ok(PlayHost { child, lines, lobby: None, place })
}

/// The lobby renge was started to join (`+connect_lobby`).
static LAUNCH: Mutex<Option<u64>> = Mutex::new(None);

pub fn join_at_start(lobby: u64) {
    *LAUNCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(lobby);
}

/// A player process hosting the place. Closing its window ends the session,
/// and so does closing the editor.
struct PlayHost {
    child: Child,
    lines: Receiver<String>,
    lobby: Option<u64>,
    place: PathBuf,
}

/// A team test's player window, and this editor's part in it.
struct TeamTest {
    player: PlayHost,
    role: TestRole,
    bridges: Vec<Bridge>,
}

enum TestRole {
    /// Runs the test. `door` is open to the others once the player says where
    /// it listens.
    Host { door: Option<(Listener, Address)> },
    /// Joined someone's; `waiting` until the player window connects.
    Guest { waiting: Option<(Link, Listener)>, whose: String },
}

impl Drop for PlayHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.place);
    }
}

#[derive(Default)]
pub struct SteamUi {
    pub open: bool,
    join_text: String,
    edit: Option<CoEdit>,
    play: Option<PlayHost>,
    test: Option<TeamTest>,
    /// Asking what a lobby is for.
    asking: Option<(u64, Receiver<Result<Mode, String>>)>,
    message: Option<String>,
    friends: Vec<Friend>,
    friends_at: Option<Instant>,
    invited: HashSet<(u64, u64)>,
}

impl SteamUi {
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    pub fn testing(&self) -> bool {
        self.test.is_some()
    }

    pub fn hosting_play(&self) -> bool {
        self.play.is_some()
    }

    pub fn people(&self) -> &[Person] {
        self.edit.as_ref().map_or(&[], |e| e.people())
    }
}

impl Editor {
    /// Steam > Host Play: friends join this place in a player window.
    pub(crate) fn steam_host_play(&mut self) {
        self.steam.open = true;
        if self.steam.play.is_some() {
            return;
        }
        match self.start_play_host() {
            Ok(host) => {
                self.steam.play = Some(host);
                self.steam.message = None;
            }
            Err(e) => self.steam_failed(format!("Can't host Play: {e}")),
        }
    }

    /// Test > Team Test: everyone in the editing session can play this place
    /// together as it is now.
    pub(crate) fn steam_team_test(&mut self) {
        self.steam.open = true;
        if self.steam.test.is_some() {
            return;
        }
        let session = self.steam.edit.as_ref().filter(|e| e.doc_id().is_some()).and_then(CoEdit::session);
        if session.is_none() {
            self.steam.message = Some("Choose Edit Together first. Team Test plays the place you share there.".into());
            return;
        }
        let started = self.save_for_player().and_then(|(place, title)| {
            let args = ["--team-test-host".into(), "--play-name".into(), title, place.to_string_lossy().into_owned()];
            start_player(&args, &player_env(None), place)
        });
        match started {
            Ok(player) => {
                self.steam.test = Some(TeamTest { player, role: TestRole::Host { door: None }, bridges: Vec::new() });
                self.steam.message = None;
            }
            Err(e) => self.steam_failed(format!("Can't start the team test: {e}")),
        }
    }

    /// Joins the team test `host` runs.
    fn steam_join_test(&mut self, host: u64, whose: String) {
        let Some(lobby) = self.steam.edit.as_ref().and_then(CoEdit::session) else { return };
        if self.steam.test.is_some() {
            return;
        }
        let started = relay::listen().and_then(|(inside, address)| {
            let args = ["--team-test-join".to_string(), address.port.to_string()];
            let player = start_player(&args, &player_env(Some(&address)), PathBuf::new())?;
            Ok((player, inside))
        });
        match started {
            Ok((player, inside)) => {
                let waiting = Some((renge_steam::join_test(lobby, host), inside));
                self.steam.test = Some(TeamTest { player, role: TestRole::Guest { waiting, whose }, bridges: Vec::new() });
                self.steam.message = None;
            }
            Err(e) => self.steam_failed(format!("Can't join the team test: {e}")),
        }
    }

    pub(crate) fn steam_stop_test(&mut self) {
        if self.steam.test.take().is_some() {
            if let Some(edit) = &mut self.steam.edit {
                edit.set_testing(None);
            }
            self.info("The team test ended");
        }
    }

    fn poll_team_test(&mut self) {
        let Some(test) = &mut self.steam.test else { return };
        if self.steam.edit.is_none() || matches!(test.player.child.try_wait(), Ok(Some(_)) | Err(_)) {
            self.steam_stop_test();
            return;
        }
        let mut failed = None;
        match &mut test.role {
            TestRole::Host { door } => {
                while let Ok(line) = test.player.lines.try_recv() {
                    let Some((port, token)) = line.strip_prefix(TEST_OPEN).and_then(|a| a.trim().split_once(' ')) else {
                        continue;
                    };
                    let session = self.steam.edit.as_ref().and_then(CoEdit::session);
                    if let (Ok(port), Some(lobby), None) = (port.parse(), session, &door) {
                        *door = Some((Listener::test(lobby), Address { port, token: token.into() }));
                    }
                }
                if let Some((door, address)) = door {
                    match door.status() {
                        Status::Opening => {}
                        Status::Failed(why) => failed = Some(why),
                        Status::Open(_) => {
                            if let Some(edit) = &mut self.steam.edit {
                                edit.set_testing(renge_steam::me().map(|me| me.steam_id));
                            }
                        }
                    }
                    while let Some(link) = door.accept() {
                        let ping = Arc::new(AtomicU64::new(0));
                        match relay::connect(address, &link.peer(), Arc::clone(&ping)) {
                            Ok(player) => test.bridges.push(Bridge::new(link, player, ping)),
                            Err(e) => failed = Some(e),
                        }
                    }
                }
            }
            TestRole::Guest { waiting, .. } => {
                while test.player.lines.try_recv().is_ok() {}
                if let Some(player) = waiting.as_ref().and_then(|(_, inside)| inside.accept()) {
                    if let Some((link, _)) = waiting.take() {
                        test.bridges.push(Bridge::new(link, player, Arc::default()));
                    }
                }
            }
        }
        test.bridges.retain(|b| !b.over());
        if let Some(why) = failed {
            self.steam_stop_test();
            self.steam_failed(format!("The team test stopped: {why}"));
        }
    }

    /// The place as it is now, in a file for a player process, and its title.
    fn save_for_player(&self) -> Result<(PathBuf, String), String> {
        let doc = self.game.play_saved_doc().unwrap_or(&self.game.doc);
        let title = doc.title.clone();
        let place = std::env::temp_dir().join(format!("renge-steam-{}-{}.renge", std::process::id(), doc.id));
        doc.clone_for_play(title.clone()).save_to(&place)?;
        Ok((place, title))
    }

    fn start_play_host(&self) -> Result<PlayHost, String> {
        let (place, title) = self.save_for_player()?;
        let args = ["--play-host".into(), "--play-name".into(), title, place.to_string_lossy().into_owned()];
        start_player(&args, &[], place)
    }

    /// Steam > Edit Together: friends edit this document.
    pub(crate) fn steam_edit_together(&mut self) {
        self.steam.open = true;
        if self.steam.edit.is_none() && !self.start.visible {
            let doc = self.game.play_saved_doc().unwrap_or(&self.game.doc);
            self.steam.edit = Some(CoEdit::host(doc));
            self.steam.message = None;
        }
    }

    pub(crate) fn steam_leave_edit(&mut self) {
        if let Some(edit) = self.steam.edit.take() {
            self.info(if edit.hosting() { "Stopped editing together" } else { "Left the editing session" });
        }
    }

    /// Joins a lobby once it is known what it is for.
    pub(crate) fn steam_join(&mut self, lobby: u64) {
        let (tx, rx) = channel();
        renge_steam::probe(lobby, move |mode| drop(tx.send(mode)));
        self.steam.asking = Some((lobby, rx));
        self.steam.open = true;
        self.steam.message = None;
    }

    /// Joins an editing session; the open document was dealt with.
    pub(crate) fn steam_join_edit(&mut self, lobby: u64) {
        if self.game.play.is_some() {
            self.stop_play();
        }
        self.steam.edit = Some(CoEdit::join(lobby));
        self.steam.open = true;
    }

    fn steam_failed(&mut self, why: String) {
        self.warn(format!("Steam: {why}"));
        self.steam.message = Some(why);
        self.steam.open = true;
    }

    /// Whether a session needs [`Self::steam_poll`], even with the window hidden.
    pub(crate) fn steam_active(&self) -> bool {
        self.steam.edit.is_some() || self.steam.asking.is_some() || self.steam.play.is_some()
    }

    /// The editor's side of Steam sessions, once a frame.
    pub(crate) fn steam_poll(&mut self, ctx: &egui::Context) {
        let asked = LAUNCH.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(lobby) = asked.or_else(renge_steam::take_join_request) {
            self.steam_join(lobby);
        }
        if let Some((lobby, answer)) = self.steam.asking.as_ref().and_then(|(l, rx)| Some((*l, rx.try_recv().ok()?))) {
            self.steam.asking = None;
            match answer {
                Ok(Mode::Play) => {
                    let joined = std::env::current_exe().and_then(|exe| {
                        Command::new(exe).args(["--play-connect", &lobby.to_string()]).stdin(Stdio::null()).spawn()
                    });
                    match joined {
                        // (waited for, so it doesn't stay behind as a zombie)
                        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
                        Err(e) => self.steam_failed(format!("Can't join: {e}")),
                    }
                }
                Ok(Mode::Edit | Mode::Test) => self.request(PendingAction::JoinSteamEdit(lobby)),
                Err(e) => self.steam_failed(e),
            }
        }
        self.poll_play_host();
        self.poll_edit_together();
        self.poll_team_test();
        if self.steam_active() {
            ctx.request_repaint_after(Duration::from_millis(CO_EDIT_SEND_MS));
        }
    }

    fn poll_play_host(&mut self) {
        let Some(host) = &mut self.steam.play else { return };
        let mut failed = None;
        while let Ok(line) = host.lines.try_recv() {
            if let Some(lobby) = line.strip_prefix(SESSION_OPEN) {
                host.lobby = lobby.trim().parse().ok();
            } else if let Some(why) = line.strip_prefix(SESSION_FAILED) {
                failed = Some(why.to_string());
            }
        }
        if failed.is_some() || matches!(host.child.try_wait(), Ok(Some(_))) {
            self.steam.play = None;
            match failed {
                Some(why) => self.steam_failed(why),
                None => self.info("The Steam Play session ended"),
            }
        }
    }

    fn poll_edit_together(&mut self) {
        let Some(mut edit) = self.steam.edit.take() else { return };
        if let Some(id) = edit.doc_id() {
            if self.game.doc.id != id && self.game.play_saved_doc().is_none_or(|d| d.id != id) {
                self.info("Left the editing session: another place was opened");
                return;
            }
        }
        let cam = &self.game.cam;
        edit.show([cam.pos.x, cam.pos.y, cam.pos.z, cam.yaw, cam.pitch], &self.game.doc.selection);
        let events = match edit.doc_id() {
            None => edit.poll(None),
            // (Play shows its own document and keeps this one aside)
            Some(id) if self.game.doc.id == id => edit.poll(Some(&mut self.game.doc)),
            Some(_) => edit.poll(self.game.play_saved_doc_mut()),
        };
        let mut keep = true;
        for e in events {
            match e {
                Event::Open(lobby) => self.info(format!("Editing together on Steam: lobby {lobby}")),
                Event::Loaded(doc) => {
                    self.info(format!("Joined {}: {} instances", doc.title, doc.dom.len()));
                    self.set_document(*doc);
                    self.start.visible = false;
                }
                Event::Joined(name) => self.info(format!("{name} is editing with you")),
                Event::Left(name) => self.info(format!("{name} left")),
                Event::Testing(name) => {
                    self.info(format!("{name} started a team test. Join it from the Steam window"));
                    self.steam.open = true;
                }
                Event::Ended(why) => {
                    keep = false;
                    let kept = if edit.doc_id().is_some() { ". The place stays open here; save it to keep a copy" } else { "" };
                    self.steam_failed(format!("The editing session ended: {why}{kept}"));
                }
            }
        }
        if keep {
            if edit.doc_id() == Some(self.game.doc.id) {
                self.show_people(edit.people());
            }
            self.steam.edit = Some(edit);
        }
    }

    /// The others' cameras, names and selections in the 3D view.
    fn show_people(&mut self, people: &[Person]) {
        for p in people {
            let color = p.color();
            let mut items = Vec::new();
            for &r in &p.selection {
                if self.game.scene.get(r).is_some() {
                    items.push(r);
                } else if self.game.doc.exists(r) && r != self.game.doc.dom.root_ref() {
                    let parts = self.game.doc.dom.descendants_of(r).map(|i| i.referent());
                    items.extend(parts.filter(|r| self.game.scene.get(*r).is_some()));
                }
            }
            if !items.is_empty() {
                self.game.extra_highlights.push(renge_render::highlight::HighlightDraw {
                    items,
                    fill: [color[0], color[1], color[2], 0.25],
                    outline: [color[0], color[1], color[2], 1.0],
                    on_top: false,
                    outline_px: 0.0,
                    include_invisible: false,
                });
            }
            if let Some([x, y, z, yaw, pitch]) = p.view {
                let rot = glam::Mat3::from_euler(glam::EulerRot::YXZ, yaw, pitch, 0.0);
                let xf = renge_core::math::Xform { pos: glam::Vec3::new(x, y, z), rot };
                self.game.extra_adorn.extend(renge_render::adorn::collaborator_camera_draws(xf, color));
                self.cloud.collaborator_labels.push((xf.pos, p.name.clone()));
            }
        }
    }

    /// Who else has `reference` selected, and their color.
    pub(crate) fn steam_selecting(&self, reference: Ref) -> Option<(String, [f32; 3])> {
        let p = self.steam.people().iter().find(|p| p.selection.contains(&reference))?;
        Some((p.name.clone(), p.color()))
    }

    pub(crate) fn steam_window(&mut self, ctx: &egui::Context) {
        if !self.steam.open {
            return;
        }
        let running = self.steam.edit.is_some() || self.steam.play.is_some();
        let stale = self.steam.friends_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(STEAM_FRIENDS_REFRESH_MS));
        if running && stale {
            self.steam.friends = renge_steam::friends();
            self.steam.friends_at = Some(Instant::now());
        }
        let mut open = true;
        let mut act: Option<&str> = None;
        let mut fly = None;
        let mut join_test = None;
        let shown = egui::Window::new("Steam")
            .id(egui::Id::new("steam_window"))
            .open(&mut open)
            .collapsible(false)
            .default_width(340.0)
            .default_pos(ctx.content_rect().center() - egui::vec2(170.0, 160.0))
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                let can_share = !self.start.visible;
                ui.label(RichText::new("Play with friends").strong());
                match &self.steam.play {
                    // (Steam lets a user be in one lobby at a time)
                    None if self.steam.edit.is_some() => {
                        dim(ui, "While you edit together, use Team Test below to play this place with the others.");
                    }
                    None => {
                        dim(ui, "Opens this place in a player window your Steam friends can join.");
                        if ui.add_enabled(can_share, egui::Button::new("Host Play")).clicked() {
                            act = Some("play");
                        }
                    }
                    Some(host) => {
                        if session(ui, host.lobby, "Stop") {
                            act = Some("stop_play");
                        }
                    }
                }
                ui.separator();
                ui.label(RichText::new("Edit together").strong());
                match &self.steam.edit {
                    None => {
                        dim(ui, "Friends open this place in their editor. Everyone's changes show up for everyone, and Team Test lets you all play it together.");
                        if ui.add_enabled(can_share, egui::Button::new("Edit Together")).clicked() {
                            act = Some("edit");
                        }
                    }
                    Some(edit) => {
                        if edit.hosting() {
                            if session(ui, edit.lobby(), "Stop") {
                                act = Some("leave");
                            }
                        } else {
                            ui.horizontal(|ui| {
                                if edit.doc_id().is_none() {
                                    ui.spinner();
                                    ui.label("Joining…");
                                } else {
                                    ui.label("You joined someone's place.");
                                }
                                if ui.button("Leave").clicked() {
                                    act = Some("leave");
                                }
                            });
                        }
                        for p in edit.people() {
                            ui.horizontal(|ui| {
                                let [r, g, b] = p.color().map(|c| (c * 255.0) as u8);
                                ui.colored_label(egui::Color32::from_rgb(r, g, b), "●");
                                ui.label(&p.name);
                                if let Some(host) = p.testing.filter(|_| self.steam.test.is_none()) {
                                    if ui.button("Join Team Test").clicked() {
                                        join_test = Some((host, p.name.clone()));
                                    }
                                }
                                if let Some(view) = p.view {
                                    if ui.small_button("Go to").on_hover_text("Look from where they are").clicked() {
                                        fly = Some(view);
                                    }
                                }
                            });
                        }
                    }
                }
                if self.steam.edit.as_ref().is_some_and(|e| e.doc_id().is_some() && e.session().is_some()) {
                    ui.separator();
                    ui.label(RichText::new("Team Test").strong());
                    let (text, button) = match self.steam.test.as_ref().map(|t| &t.role) {
                        None => ("Play this place with everyone here. They get a button to join you.".into(), "Team Test"),
                        Some(TestRole::Host { door: None }) => ("Starting…".into(), "Stop"),
                        Some(TestRole::Host { .. }) => {
                            let n = self.steam.test.as_ref().map_or(0, |t| t.bridges.len());
                            let joined = if n == 1 { "1 other player".into() } else { format!("{n} other players") };
                            (format!("You are testing with {joined}."), "Stop")
                        }
                        Some(TestRole::Guest { whose, .. }) => (format!("You are in {whose}'s team test."), "Leave"),
                    };
                    dim(ui, &text);
                    if ui.button(button).clicked() {
                        act = Some(if self.steam.test.is_some() { "stop_test" } else { "test" });
                    }
                }
                ui.separator();
                ui.label(RichText::new("Join a friend").strong());
                dim(ui, "Accept an invite in Steam, or enter the lobby number they give you.");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.steam.join_text).hint_text("Lobby number").desired_width(200.0),
                    );
                    let lobby = renge_steam::parse_lobby(&self.steam.join_text);
                    let idle = self.steam.asking.is_none();
                    if ui.add_enabled(lobby.is_some() && idle, egui::Button::new("Join")).clicked() {
                        act = Some("join");
                    }
                    if !idle {
                        ui.spinner();
                    }
                });
                let lobbies = [
                    self.steam.play.as_ref().and_then(|h| h.lobby).map(|l| (l, "Invite to play")),
                    self.steam.edit.as_ref().and_then(|e| e.lobby()).map(|l| (l, "Invite to edit")),
                ];
                if lobbies.iter().any(Option::is_some) {
                    ui.separator();
                    ui.label(RichText::new("Friends").strong());
                    if self.steam.friends.is_empty() {
                        dim(ui, "No Steam friends to show.");
                    }
                    let invited = &mut self.steam.invited;
                    let friends = &self.steam.friends;
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for f in friends.iter().filter(|f| f.online) {
                            ui.horizontal(|ui| {
                                ui.label(&f.name);
                                for (lobby, label) in lobbies.into_iter().flatten() {
                                    if invited.contains(&(lobby, f.steam_id)) {
                                        ui.label(RichText::new("Invited").color(theme::text_dim()));
                                    } else if ui.small_button(label).clicked() {
                                        renge_steam::invite(lobby, f.steam_id);
                                        invited.insert((lobby, f.steam_id));
                                    }
                                }
                            });
                        }
                    });
                }
                if let Some(m) = &self.steam.message {
                    ui.separator();
                    ui.colored_label(theme::error(), m);
                }
            });
        if let Some(w) = shown {
            self.ui_rects.insert("steam.window", w.response.rect);
        }
        self.steam.open = open;
        match act {
            Some("play") => self.steam_host_play(),
            Some("stop_play") => self.steam.play = None,
            Some("test") => self.steam_team_test(),
            Some("stop_test") => self.steam_stop_test(),
            Some("edit") => self.steam_edit_together(),
            Some("leave") => self.steam_leave_edit(),
            Some("join") => {
                if let Some(lobby) = renge_steam::parse_lobby(&self.steam.join_text) {
                    self.steam_join(lobby);
                }
            }
            _ => {}
        }
        if let Some((host, whose)) = join_test {
            self.steam_join_test(host, whose);
        }
        if let Some([x, y, z, yaw, pitch]) = fly {
            let cam = &mut self.game.cam;
            (cam.pos, cam.yaw, cam.pitch) = (glam::Vec3::new(x, y, z), yaw, pitch);
            cam.focus = cam.pos + cam.forward() * 50.0;
        }
    }
}

fn dim(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme::text_dim())).wrap());
}

/// An open session's row; whether its end was asked for.
fn session(ui: &mut egui::Ui, lobby: Option<u64>, end: &str) -> bool {
    ui.horizontal(|ui| {
        match lobby {
            Some(lobby) => {
                ui.label("Lobby");
                ui.monospace(lobby.to_string());
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(lobby.to_string());
                }
            }
            None => {
                ui.spinner();
                ui.label("Opening…");
            }
        }
        ui.button(end).clicked()
    })
    .inner
}
