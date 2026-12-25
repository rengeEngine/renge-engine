//! The game window and headless entry point.

use std::{path::PathBuf, time::{Duration, Instant}};

use renge_core::{doc::Document, game_info::Pack, log::LogLine, mech};
use renge_engine::{runtime::RunMode, theme};

use crate::{
    game::{build_demo_parts, Game, GameHost},
    offscreen,
    run_harness::{HarnessAction, HarnessInput, RunHarness, EXIT_CODE},
};

#[derive(Default)]
struct PlayerHost {
    end_value: Option<String>,
}

impl GameHost for PlayerHost {
    fn end_test(&mut self, value: String, _: &[LogLine]) {
        self.end_value = Some(value);
    }
}

use crate::game_mode::{frame_wait, GameMode, Next};
use crate::play::network::Network;

struct PlayerApp {
    network: Option<Network>,
    game: Game,
    host: PlayerHost,
    run: RunHarness,
    /// Explicit multi-client count (`--play-multi N`, 0..=8) if passed; when
    /// `None`, falls back to `renge_settings::clients()` (`--clients N` /
    /// `RENGE_CLIENTS`) and uses multi-client Play when > 1.
    multi_clients: Option<usize>,
    last_frame: Instant,
    last_work_ms: f32,
    applied_theme_rev: u64,
    /// Runs as a game of its own, with a main menu.
    mode: Option<GameMode>,
    /// Ctrl+F6: the profiler over the lower part of the window.
    profiler: Option<renge_profiler_ui::ProfilerWindow>,
}

impl PlayerApp {
    fn new(
        ctx: &egui::Context,
        rs: Option<egui_wgpu::RenderState>,
        wayland: Option<bool>,
        open: Option<PathBuf>,
        run: RunHarness,
        demo: bool,
        multi_clients: Option<usize>,
        network: Option<Network>,
        mut app: Option<App>,
    ) -> Self {
        renge_engine::ti::install(ctx);
        theme::apply(ctx);
        // Ctrl+Q is the game's, not a quit: egui closes the window on
        // Command+Q by default, which is Ctrl+Q off macOS, and a game bound
        // to Ctrl or Q lost the session. Classic's Windows client doesn't quit
        // on it; a Mac app does on Cmd+Q, so macOS keeps it.
        if !cfg!(target_os = "macos") {
            ctx.options_mut(|o| o.quit_shortcuts.clear());
        }
        renge_engine::mouse_lock::note_window(wayland);
        let mut game = Game::new(rs);
        let mut open_error = None;
        game.info(format!(
            "Renge Engine {} ready. Reflection database has {} classes.",
            env!("CARGO_PKG_VERSION"),
            renge_core::doc::db().classes.len()
        ));
        for line in renge_core::crash::unseen_reports() {
            game.error(line);
        }
        if game.renderer.is_none() && !run.no_render {
            game.error("No wgpu renderer available; the 3D viewport is disabled.");
        }
        // (an exported game's comes out of its pack)
        let packed = app.as_mut().and_then(|a| a.pack.as_mut()).map(|p| (std::mem::take(&mut p.place), p.info.title.clone()));
        let opened = match (packed, open) {
            (Some((place, title)), _) => Some((title.clone(), Document::from_place_bytes_owned(place, title))),
            (None, Some(path)) => Some((path.display().to_string(), Document::open(&path))),
            (None, None) => None,
        };
        if let Some((name, opened)) = opened {
            match opened {
                Ok(doc) => {
                    let n = doc.dom.descendants().count();
                    game.doc = doc;
                    if !game.use_saved_camera() {
                        game.frame_all();
                    }
                    game.info(format!("Opened {name} ({n} instances)"));
                }
                Err(e) => {
                    game.error(format!("Could not open {name}: {e}"));
                    open_error = Some(format!("The game's files are damaged: {e}"));
                }
            }
        } else if demo {
            build_demo_parts(&mut game.doc);
            game.frame_all();
        }
        if let Some([x, y, z, yaw, pitch]) = run.camera {
            game.cam.pos = glam::Vec3::new(x, y, z);
            game.cam.yaw = yaw.to_radians();
            game.cam.pitch = pitch.to_radians();
            game.cam.focus = game.cam.pos + game.cam.forward() * 50.0;
        }
        game.fixed_dt = renge_core::sim_clock::dt().or_else(|| {
            std::env::var("RENGE_FIXED_DT").ok()?.parse::<f32>().ok()
                .filter(|hz| *hz > 0.0).map(|hz| 1.0 / hz)
        });
        if network.is_none() && (run.bench.is_none() || std::env::var_os("RENGE_SESSION").is_some())
            && std::env::var_os("RENGE_NO_SESSION").is_none()
        {
            game.account.restore();
        }
        game.keep_game_settings = run.bench.is_none() && run.screenshot.is_none()
            && run.input.actions.is_empty() && run.shots.is_empty()
            && std::env::var_os("RENGE_NO_LAYOUT").is_none();
        game.show_core_gui = run.show_core_gui;
        game.allow_multi_window = false;
        let mode = app.map(|app| {
            let info = app.pack.map_or_else(|| renge_core::game_info::GameInfo::of(&game.doc), |p| p.info);
            GameMode::new(&mut game, info, open_error)
        });
        let mut new = Self { game, host: PlayerHost::default(), run, multi_clients, network, mode, last_frame: Instant::now(), last_work_ms: 0.0, applied_theme_rev: theme::rev(), profiler: None };
        if let Some(mode) = new.mode.as_mut() {
            let next = mode.begin(&mut new.game);
            new.go(ctx, next);
        }
        new
    }

    /// What the main menu, or a game that ended, asked for.
    fn go(&mut self, ctx: &egui::Context, next: Next) {
        self.run.start_play = next.start_play;
        self.network = next.network;
        if next.quit {
            self.run.finish_run(&self.game, ctx, "leave", []);
        }
    }

    /// Closing the window ends the game first, so its scripts can save
    /// (BindToClose). Closing it again doesn't wait.
    fn close_window(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.run.finished || self.game.quit_requested {
            return;
        }
        if self.mode.as_ref().is_some_and(|m| !m.in_menu()) && self.game.is_playing() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.game.quit_requested = true;
            self.leave();
        }
    }

    /// Ends the game the way its scripts can save first (BindToClose), or
    /// leaves the host's, with what it saved of this player's.
    fn leave(&mut self) {
        match &mut self.network {
            Some(net) => net.leave(&mut self.game, &mut self.host),
            None => self.game.request_stop(&mut self.host),
        }
    }

    /// The game's part of a frame: its time since the last one, or None when
    /// the session ended. `shown` false: nothing is drawn after it.
    fn advance(&mut self, ctx: &egui::Context, shown: bool) -> Option<f32> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.close_window(ctx);
        if self.game.take_leave_request() && !self.game.is_closing() {
            self.leave();
        }
        let game = &mut self.game;
        game.frame_no += 1;
        renge_core::load_trace::frame(game.frame_no - 1, dt as f64 * 1000.0);
        game.poll_assets();
        if shown {
            game.game_keys(ctx, true);
        }
        if let Some(net) = &mut self.network {
            let step = game.play_step(dt);
            let ended = net.tick(game, &mut self.host, ctx, step, self.run.input.shift, shown);
            game.steam_lobby = net.lobby();
            if let Some(mode) = self.mode.as_mut().filter(|_| ended.is_err()) {
                let next = mode.ended(game, &mut self.host, ended.err());
                self.go(ctx, next);
                ctx.request_repaint();
                return None;
            }
            if let Err(e) = ended {
                game.error(format!("Network Play ended: {e}"));
                self.run.finish_run(game, ctx, "disconnect", []);
                return None;
            }
            if game.close_finished() {
                game.stop_play(&mut self.host);
            }
            if net.over(game) {
                // (`leave_ended` goes on from here)
                game.stop_play(&mut self.host);
                game.steam_lobby = None;
                self.network = None;
                return Some(dt);
            }
            if game.is_playing() {
                self.run.start_play = false;
                self.run.play_started.get_or_insert_with(renge_core::sim_clock::now);
                if game.fixed_dt.is_some() {
                    self.run.advance_play_game_time(step, game.fixed_dt);
                }
            }
        } else if game.is_playing() {
            let step = game.play_step(dt);
            if game.fixed_dt.is_some() {
                self.run.advance_play_game_time(step, game.fixed_dt);
            }
            let _scope = renge_core::bench::scope("play_tick");
            if shown {
                game.pre_capture_focused_client_input(ctx);
                game.play_tick(ctx, step, &mut self.host, true, self.run.input.shift);
            } else {
                game.play_tick_hidden(step, &mut self.host, true);
            }
            if renge_core::motion_trace::on() {
                if let (Some(s), Some(p)) = (game.play.as_ref(), renge_core::motion_trace::own_root(&game.doc)) {
                    let c = game.cam.pos;
                    renge_core::motion_trace::record('D', format_args!(
                        "{dt:.6} {:.6} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4}", s.time, p.x, p.y, p.z, c.x, c.y, c.z
                    ));
                }
            }
            if game.close_finished() {
                game.stop_play(&mut self.host);
            }
            // A play-testing teleport: this session ends, the destination's begins.
            if game.poll_teleport() {
                game.stop_play(&mut self.host);
                if game.use_gameplay_worker() {
                    game.start_play_threaded(RunMode::Play, &mut self.host, false, None);
                } else {
                    game.start_play(RunMode::Play, &mut self.host, false, None);
                }
            }
        }
        Some(dt)
    }

    /// Keeps the game going while the window is minimised or covered: it may
    /// be the one others are playing in.
    fn hidden(&mut self, ctx: &egui::Context) {
        let alone = self.network.is_none();
        if alone && (self.game.fixed_dt.is_some() || self.run.screenshot.is_some() || self.run.bench.is_some()
            || !self.game.is_playing()
            || renge_core::renge_settings::performance_value("background") == "pause")
        {
            // (its time stands still)
            self.last_frame = Instant::now();
            ctx.request_repaint_after(Duration::from_millis(mech::MINIMIZED_RUN_MS));
            return;
        }
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        let start = Instant::now();
        let step = Duration::from_millis(mech::HIDDEN_STEP_MS);
        loop {
            self.game.frame_no += 1;
            if self.advance(ctx, false).is_none() {
                return;
            }
            self.leave_ended(ctx);
            if !minimized || self.run.finished || !self.game.is_playing()
                || start.elapsed() + step >= Duration::from_millis(mech::MINIMIZED_RUN_MS)
            {
                break;
            }
            std::thread::sleep(step);
        }
        ctx.request_repaint_after(step);
    }

    /// Goes back to the menu, or closes, once the game is over.
    fn leave_ended(&mut self, ctx: &egui::Context) {
        let game = &mut self.game;
        if game.is_playing() || self.run.start_play {
            return;
        }
        if let Some(mode) = self.mode.as_mut() {
            if !mode.in_menu() && self.network.is_none() {
                let next = mode.ended(game, &mut self.host, None);
                self.go(ctx, next);
            }
        } else if self.run.end_after.is_none() && self.run.screenshot.is_none() && self.run.bench.is_none() {
            self.run.finish_run(game, ctx, "leave", []);
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        renge_core::profiler::frame(renge_core::profiler::FrameKind::Render);
        let _frame_scope = renge_core::bench::scope("frame");
        renge_core::sim_clock::advance();
        if std::env::var_os("RENGE_GAME_CLOCK").is_none() {
            if let Some(sim_dt) = renge_core::sim_clock::dt_f64() {
                renge_engine::runtime::advance_sim_clock_frame(sim_dt);
            }
        }
        let ctx = ui.ctx().clone();
        if renge_engine::fallback::poll(&ctx) {
            renge_engine::ti::install(&ctx);
        }
        let cur_theme_rev = theme::rev();
        if cur_theme_rev != self.applied_theme_rev {
            theme::apply(&ctx);
            self.applied_theme_rev = cur_theme_rev;
        }
        let frame_start = Instant::now();
        let Some(dt) = self.advance(&ctx, true) else { return };
        let game = &mut self.game;
        self.run.end_value = self.host.end_value.take().or(self.run.end_value.take());
        if game.is_playing() {
            game.drain_play_clients_for_render(None);
        }
        game.scene.sync(&mut game.doc);
        let mut next = None;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::bg())).show(ui, |ui| {
            let _scope = renge_core::bench::scope("viewport");
            game.player_viewport(ui, self.run.started);
            if let Some(mode) = self.mode.as_mut() {
                next = mode.frame(ui, game.viewport_rect, game, &mut self.host);
            }
            if let Some(text) = self.network.as_ref().and_then(|n| n.joining(game)) {
                let at = ui.max_rect().center();
                ui.painter().text(at, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(18.0), theme::text());
            }
            if game.is_closing() || self.network.as_ref().is_some_and(Network::leaving) {
                let area = ui.max_rect();
                ui.painter().rect_filled(area, 0.0, egui::Color32::from_black_alpha(160));
                let font = egui::FontId::proportional(18.0);
                ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, "Saving…", font, egui::Color32::WHITE);
            }
        });
        if let Some(next) = next {
            self.go(&ctx, next);
            ctx.request_repaint();
            return;
        }
        // Ctrl+F6 (Studio's MicroProfiler key in a game): the profiler overlay;
        // RENGE_PROFILER_OVERLAY=1 opens it from the start (checks).
        if let Some(on) = renge_engine::gui::share().microprofiler_req.take() {
            self.profiler = if on {
                Some(self.profiler.take().unwrap_or_else(renge_profiler_ui::ProfilerWindow::new))
            } else {
                None
            };
        }
        let toggle = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F6))
            || (self.profiler.is_none() && game.frame_no == 2 && std::env::var_os("RENGE_PROFILER_OVERLAY").is_some());
        if toggle {
            self.profiler = match self.profiler.take() {
                Some(_) => None,
                None => Some(renge_profiler_ui::ProfilerWindow::new()),
            };
        }
        if let Some(p) = self.profiler.as_mut() {
            let screen = ctx.content_rect();
            let rect = egui::Rect::from_min_max(
                egui::pos2(screen.left() + 12.0, screen.top() + screen.height() * 0.34),
                egui::pos2(screen.right() - 12.0, screen.bottom() - 12.0),
            );
            egui::Area::new(egui::Id::new("profiler-overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .fade_in(false)
                .show(&ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.set_max_size(rect.size());
                    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    c.set_clip_rect(rect);
                    p.show(&mut c);
                    ui.allocate_rect(rect, egui::Sense::click_and_drag());
                });
        }
        renge_engine::runtime::domains::assets_cloud::capture::frame_tick(&ctx, game.viewport_rect);
        if self.network.is_none() && self.run.start_play && game.viewport_rect.is_positive() && game.frame_no >= 2 {
            self.run.start_play = false;
            let multi = self.multi_clients.or_else(|| {
                let n = renge_core::renge_settings::clients();
                (n > 1).then_some(n)
            });
            if let Some(n) = multi {
                if game.use_gameplay_worker() {
                    game.start_play_multi_threaded(n, &mut self.host, false, None);
                } else {
                    game.start_play_multi(n, &mut self.host, false, None);
                }
            } else if game.use_gameplay_worker() {
                game.start_play_threaded(RunMode::Play, &mut self.host, false, None);
            } else {
                game.start_play(RunMode::Play, &mut self.host, false, None);
            }
            self.run.play_started = Some(renge_core::sim_clock::now());
        }
        let reason = self.run.tick_before_shot(game, self.last_work_ms)
            .or_else(|| self.run.tick_shots(game, &ctx, |_, _, _| {}));
        self.last_work_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
        crate::profiler_counters::sample(game);
        if let Some(rs) = game.render_state.as_ref().filter(|_| renge_render::gpu_timing::on()) {
            // (after the frame's submits, which may still be on the render
            // thread; a job only while GPU spans are timed)
            let (device, queue) = (rs.device.clone(), rs.queue.clone());
            renge_render::render_thread::run(move || renge_render::gpu_timing::end_frame(&device, &queue));
        }
        let bench_done = self.run.bench_frame(game, &ctx, self.last_work_ms, dt);
        if let Some(reason) = reason.or(bench_done.then_some("bench")) {
            self.run.finish_run(game, &ctx, reason, []);
        } else {
            self.leave_ended(&ctx);
        }
        // RunService:setThrottleFramerateEnabled(true): the next frame waits.
        if renge_engine::runtime::THROTTLE_FRAMERATE.load(std::sync::atomic::Ordering::Relaxed) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(1.0 / renge_core::mech::APP_THROTTLE_FPS));
        } else if let Some(wait) = frame_wait(renge_core::renge_settings::fps_limit(), frame_start.elapsed()) {
            ctx.request_repaint_after(wait);
        } else {
            ctx.request_repaint();
        }
    }
}

/// How the player runs as a game of its own: an exported one, or
/// `--main-menu` with a place.
struct App {
    pack: Option<Pack>,
}

impl eframe::App for PlayerApp {
    /// Called before each `ui`, and on its own while the window can't be seen.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().visible()) == Some(false) {
            self.hidden(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        // An exported game starts over at its menu when the graphics driver
        // stops.
        if let Some(why) = renge_render::gpu_health::lost_report().filter(|_| renge_core::paths::is_game()) {
            if renge_core::platform::start_again(&[]).is_ok() {
                renge_core::crash::report("the graphics driver stopped", &why);
                std::process::exit(1);
            }
        }
        renge_render::gpu_health::check();
        renge_render::pipeline_cache::save(false);
        self.frame(ui);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let now = self.run.now();
        self.run.input.inject(self.game.viewport_rect, self.game.device.as_ref().map_or(1.0, |v| v.k), self.game.lock_center_held(), now, raw, |_, _| {});
        if self.game.play_game_input() && ctx.memory(|m| m.focused().is_none()) {
            crate::keys::PhysicalKeys::keep_tab_for_game(raw);
        }
        self.game.phys.ingest(raw);
    }

    fn on_exit(&mut self) {
        renge_core::renge_settings::flush();
        if self.mode.is_some() {
            self.game.stop_play(&mut self.host);
            if let Some(mut net) = self.network.take() {
                net.over(&self.game);
            }
        }
        renge_render::pipeline_cache::save(true);
        renge_core::telemetry::flush();
    }
}

pub fn run() -> eframe::Result<()> {
    renge_core::platform::wait_for_last_run();
    renge_core::file_types::adopt_settings();
    let argv: Vec<String> = std::env::args().collect();
    let pack = Pack::beside_program().map(|p| {
        p.unwrap_or_else(|e| {
            eprintln!("The game's files are damaged: {e}");
            std::process::exit(1);
        })
    });
    if let Some(p) = &pack {
        // (before anything asks for a folder)
        renge_core::paths::use_game(&p.info.title);
    }
    let mut main_menu = false;
    let mut open: Option<PathBuf> = None;
    // The Steam session: Some(None) hosts one, Some(lobby) joins it.
    let mut session: Option<Option<u64>> = None;
    let mut session_name = None;
    // A team test, started by the editor: Some(None) hosts it, Some(port) joins.
    let mut team_test: Option<Option<u16>> = None;
    fn invalid(reason: &str) -> ! {
        eprintln!("Network Play: {reason}");
        std::process::exit(2);
    }
    let mut demo = false;
    let mut screenshot: Option<PathBuf> = None;
    let mut bench: Option<PathBuf> = None;
    let mut profile_capture: Option<PathBuf> = None;
    let mut profile_instr = false;
    let mut seconds = renge_core::mech::PERF_SECONDS;
    let mut seconds_given = false;
    let mut shot_after = None;
    let mut shots = Vec::new();
    let mut from_play = false;
    let mut log_out = None;
    let mut actions = Vec::new();
    let mut camera = None;
    let mut fixed_dt = None;
    let mut fail_on_error = false;
    let mut result = None;
    let mut headless = false;
    let mut no_render = false;
    let mut device_scale: Option<f32> = None;
    let mut show_core_ui: Option<bool> = None;
    let mut multi_clients: Option<usize> = None;
    let mut args = argv.iter().skip(1).cloned();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--play-host" | "--play-connect" => {
                if session.is_some() { invalid("specify one of --play-host and --play-connect"); }
                session = Some(if a == "--play-host" {
                    None
                } else {
                    let lobby = args.next().and_then(|v| renge_steam::parse_lobby(&v));
                    Some(lobby.unwrap_or_else(|| invalid("expected a Steam lobby number")))
                });
            }
            "--play-name" => session_name = args.next(),
            "--team-test-host" => team_test = Some(None),
            "--team-test-join" => {
                let port = args.next().and_then(|v| v.parse().ok());
                team_test = Some(Some(port.unwrap_or_else(|| invalid("expected a port"))));
            }
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "--bench" => bench = args.next().map(PathBuf::from),
            "--profile-capture" => profile_capture = args.next().map(PathBuf::from),
            "--instr" => profile_instr = true,
            "--camera" => {
                let v: Vec<f32> = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .filter_map(|x| x.trim().parse().ok())
                    .collect();
                if v.len() == 5 {
                    camera = Some([v[0], v[1], v[2], v[3], v[4]]);
                }
            }
            "--shot-after" => shot_after = args.next().and_then(|s| s.parse().ok()),
            "--shots" => {
                shots = args
                    .next()
                    .map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect())
                    .unwrap_or_default()
            }
            "--from-play" => from_play = true,
            "--log" => log_out = args.next().map(PathBuf::from),
            "--click" | "--key" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse(&v, a == "--click") {
                    Some(x) => actions.extend(x),
                    None => eprintln!("{a}: can't read {v:?}"),
                }
            }
            "--dblclick" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_dblclick(&v) {
                    Some(x) => actions.extend(x),
                    None => eprintln!("--dblclick: can't read {v:?} (X,Y@SECONDS)"),
                }
            }
            "--paste" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_paste(&v) {
                    Some(x) => actions.push(x),
                    None => eprintln!("--paste: can't read {v:?} (TEXT@SECONDS)"),
                }
            }
            "--move" => {
                // The pointer to view position X,Y at S (hover, no buttons).
                let v = args.next().unwrap_or_default();
                match v.split_once('@').and_then(|(xy, at)| {
                    let (x, y) = xy.split_once(',')?;
                    Some((
                        at.trim().parse::<f32>().ok()?,
                        HarnessAction::PointerAt(x.trim().parse().ok()?, y.trim().parse().ok()?),
                    ))
                }) {
                    Some(x) => actions.push(x),
                    None => eprintln!("--move: can't read {v:?} (X,Y@SECONDS)"),
                }
            }
            "--wheel" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_wheel(&v) {
                    Some(x) => actions.push(x),
                    None => eprintln!("--wheel: can't read {v:?} (NOTCHES@SECONDS or NOTCHES@SECONDS:X,Y)"),
                }
            }
            "--type" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_type(&v) {
                    Some(x) => actions.push(x),
                    None => eprintln!("--type: can't read {v:?} (TEXT@SECONDS)"),
                }
            }
            "--shift" => {
                let v = args.next().unwrap_or_default();
                match v.split_once(':').and_then(|(a, h)| {
                    Some((a.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
                }) {
                    Some((at, hold)) => {
                        actions.push((at, HarnessAction::Shift(true)));
                        actions.push((at + hold, HarnessAction::Shift(false)));
                    }
                    None => eprintln!("--shift: can't read {v:?} (SECONDS:HOLD)"),
                }
            }
            "--ldrag" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_ldrag(&v) {
                    Some(list) => actions.extend(list),
                    None => eprintln!("--ldrag: can't read {v:?} (X1,Y1>X2,Y2@SECONDS)"),
                }
            }
            "--lhold" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_lhold(&v) {
                    Some(list) => actions.extend(list),
                    None => eprintln!("--lhold: can't read {v:?} (X,Y@SECONDS:HOLD)"),
                }
            }
            "--rhold" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_rhold(&v) {
                    Some(x) => actions.extend(x),
                    None => eprintln!("--rhold: can't read {v:?} (SECONDS:HOLD)"),
                }
            }
            "--rdrag" => {
                let v = args.next().unwrap_or_default();
                match HarnessAction::parse_rdrag(&v) {
                    Some(x) => actions.extend(x),
                    None => eprintln!("--rdrag: can't read {v:?} (DX,DY@SECONDS[:X,Y])"),
                }
            }
            "--clients" => {
                let v = args.next().unwrap_or_default();
                match v.parse::<usize>() {
                    Ok(n) if n >= 1 => renge_core::renge_settings::set_clients(n),
                    _ => {
                        eprintln!("--clients: expected integer >= 1, got {v:?}");
                        std::process::exit(2);
                    }
                }
            }
            "--play-multi" => {
                let n: usize = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| {
                        eprintln!("--play-multi requires a client count (0..=8)");
                        std::process::exit(2);
                    });
                multi_clients = Some(n.min(8));
            }
            // (nobody runs code in a game that is out)
            "--luau" if pack.is_none() => {
                // --luau server|client[:N] FILE@S
                let side = args.next().unwrap_or_default();
                let v = args.next().unwrap_or_default();
                match v.rsplit_once('@').and_then(|(f, at)| {
                    Some((std::fs::read_to_string(f).ok()?, at.parse::<f32>().ok()?))
                }) {
                    Some((code, at)) => match HarnessAction::parse_luau(&side, code) {
                        Ok(act) => actions.push((at, act)),
                        Err(e) => {
                            eprintln!("{e}");
                            std::process::exit(2);
                        }
                    },
                    None => eprintln!("--luau: can't read {v:?} (FILE@SECONDS)"),
                }
            }
            "--window" => {
                args.next();
            }
            "--seconds" => {
                seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(seconds);
                seconds_given = true;
            }
            "--fail-on-error" => fail_on_error = true,
            "--fixed-dt" => {
                let v = args.next().unwrap_or_default();
                match renge_core::sim_clock::parse_dt(&v) {
                    Some(dt) => fixed_dt = Some(dt),
                    None => {
                        eprintln!("--fixed-dt: can't read {v:?} (1/60, 0.0166 or 60hz)");
                        std::process::exit(2);
                    }
                }
            }
            "--rtt" => {
                let v = args.next().unwrap_or_default();
                match v.parse::<f64>() {
                    Ok(ms) if ms.is_finite() && ms >= 0.0 => {
                        renge_core::renge_settings::set_rtt_ms(ms);
                    }
                    _ => {
                        eprintln!("--rtt: expected non-negative milliseconds, got {v:?}");
                        std::process::exit(2);
                    }
                }
            }
            "--result" => result = args.next().map(PathBuf::from),
            "--demo" => demo = true,
            "--main-menu" => main_menu = true,
            // (Steam, for an accepted invite: renge_steam::launch_lobby)
            "+connect_lobby" => drop(args.next()),
            "--headless" => headless = true,
            "--no-render" => {
                headless = true;
                no_render = true;
            }
            "--device-scale" => {
                let v = args.next().unwrap_or_default();
                match offscreen::parse_device_scale(&v) {
                    Some(s) => device_scale = Some(s),
                    None => {
                        eprintln!("--device-scale: can't read {v:?} (a scale above 0, at most 8: 1.5, 2)");
                        std::process::exit(2);
                    }
                }
            }
            "--show-core-ui" => show_core_ui = Some(true),
            "--hide-core-ui" | "--no-core-ui" => show_core_ui = Some(false),
            // (read at the start of main)
            "--audio" | "--play" | "--play-only" | "--no-ui" => {}
            "-h" | "--help" => {
                println!("usage: renge-player [PLACE] [--clients N | --play-multi N] [--luau server|client[:N] FILE@S] [--headless | --no-render] [--device-scale S] [--seconds N] [--result FILE]");
                println!("       renge-player [PLACE] --play-host [--play-name NAME] [--headless]");
                println!("       renge-player --play-connect STEAM_LOBBY");
                return Ok(());
            }
            _ if pack.is_some() => {}
            _ if a.starts_with("--") => {
                eprintln!("unknown option {a}");
                std::process::exit(2);
            }
            _ => open = Some(PathBuf::from(a)),
        }
    }
    if pack.is_some() { open = None; }
    if (pack.is_some() || main_menu) && session.is_some() { invalid("the game's own menu hosts and joins"); }
    if device_scale.is_some() && !headless { invalid("--device-scale: only with --headless or --no-render (a window takes its display's scale)"); }
    if session.is_some() && multi_clients.is_some() { invalid("network players join individually, omit --play-multi and --clients"); }
    let network = session.map(|lobby| match lobby {
        None => {
            let name = session_name.clone()
                .or_else(|| Some(open.as_ref()?.file_stem()?.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Renge Engine".into());
            // (with no window nobody plays here: a server)
            Network::host(&name, !headless)
        }
        Some(lobby) => {
            if open.is_some() || demo { invalid("the place comes from the host"); }
            Network::join(lobby)
        }
    });
    let network = match team_test {
        _ if network.is_some() => network,
        Some(None) => Some(Network::host_test().unwrap_or_else(|why| invalid(&why))),
        Some(Some(port)) => Some(Network::join_test(port).unwrap_or_else(|why| invalid(&why))),
        None => None,
    };
    if headless && !argv.iter().any(|a| a == "--audio") && std::env::var_os("RENGE_NO_AUDIO").is_none() {
        std::env::set_var("RENGE_NO_AUDIO", "1");
    }
    if headless && std::env::var_os("DISABLE_LSFGVK").is_none() {
        std::env::set_var("DISABLE_LSFGVK", "1");
    }
    let place_context = std::env::var("RENGE_PLACE_CONTEXT").ok().and_then(|v| v.parse().ok())
        .or_else(|| {
            let origin = open.as_ref()?.parent()?.join("origin.json");
            let text = std::fs::read_to_string(origin).ok()?;
            serde_json::from_str::<serde_json::Value>(&text).ok()?.get("place_id")?.as_u64()
        });
    if let Some(place) = place_context {
        renge_account::session::set_place_context(place);
    }
    renge_core::load_trace::init();
    renge_core::crash::install();
    let _ = renge_engine::runtime::process_start();
    renge_engine::runtime::luau_flags();
    renge_render::matpack::init_from_env();
    renge_core::renge_settings::init(std::env::var_os("RENGE_LAYOUT").is_some());
    if let Some(p) = &pack {
        renge_core::renge_settings::start_with(&p.graphics);
    }
    if profile_capture.is_none() {
        renge_core::profiler::load_saved_config();
    }
    // A place played from the start: its client's CoreScripts decode while
    // the window makes its GPU device.
    if open.is_some() || pack.is_some() {
        crate::play::prefetch_for_play();
    }
    if let Some(dt) = fixed_dt {
        renge_core::sim_clock::enable(dt);
    }
    demo |= network.is_none() && screenshot.is_some() && open.is_none() && pack.is_none();
    let (show_core_gui, show_core_gui_explicit) = crate::run_harness::resolve_show_core_gui(
        show_core_ui,
        std::env::var("RENGE_SHOW_CORE_UI").ok().as_deref(),
        headless,
    );
    let run = RunHarness {
            shot_after,
            log_out,
            input: HarnessInput { actions, pointer: None, shift: false, mods: egui::Modifiers::NONE },
            started: renge_core::sim_clock::now(),
            held: 0.0,
            screenshot,
            screenshot_requested: false,
            start_play: true,
            camera,
            shots,
            shot_next: 0,
            shot_lines: Vec::new(),
            from_play,
            play_started: None,
            play_game_time: None,
            frame_ms: Vec::new(),
            last_frame: None,
            no_ui: true,
            no_render,
            show_core_gui,
            show_core_gui_explicit,
            end_after: (seconds_given && bench.is_none() && profile_capture.is_none()).then_some(seconds),
            fail_on_error,
            result,
            end_value: None,
            run_frames: Vec::new(),
            run_last: None,
            run_playing: false,
            finished: false,
            bench: bench.map(|out| {
                let label = open
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "new place".into());
                renge_core::bench::Bench::new(Some(out), &label, true, seconds)
            }),
            profile: profile_capture.map(|out| renge_core::profiler::cli::CliCapture::new(out, seconds, true, profile_instr)),
    };
    let bench_mode = run.bench.is_some() || renge_core::sim_clock::on();
    let (width, height) = window_arg(&argv)
        .unwrap_or(if run.bench.is_some() { (1265, 900) } else { (1600, 900) });
    let wgpu_options = offscreen::wgpu_options(bench_mode);
    if headless {
        let app = (pack.is_some() || main_menu).then_some(App { pack });
        let code = offscreen::run(
            wgpu_options,
            // (RENGE_HEADLESS_HZ paces a bench too: frame work at a display's rate)
            offscreen::Options {
                size: [width, height],
                render: !no_render,
                paced: !bench_mode || std::env::var_os("RENGE_HEADLESS_HZ").is_some(),
                scale: device_scale.unwrap_or(1.0),
            },
            move |ctx, rs| PlayerApp::new(ctx, rs, None, open, run, demo, multi_clients, network, app),
            PlayerApp::frame,
        );
        drain_render_thread();
        std::process::exit(code.max(EXIT_CODE.load(std::sync::atomic::Ordering::Relaxed)));
    }
    // The player has no redraw pacing of its own (the editor's
    // native_loop.rs paces mailbox frames) but a frame limit: it keeps
    // vsync unless a game's player turned it off.
    let mut wgpu_options = wgpu_options;
    if !bench_mode {
        use eframe::egui_wgpu::wgpu::PresentMode;
        let no_vsync = pack.is_some() && renge_core::renge_settings::performance_value("present") == "mailbox";
        wgpu_options.surface.present_mode = if no_vsync { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync };
    }
    let title = pack.as_ref().map_or("renge-player", |p| p.info.title.as_str()).to_string();
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([width as f32, height as f32]).with_title(&title);
    if let Some(p) = &pack {
        // (none: the system's, not egui's)
        viewport = viewport.with_icon(p.icon.as_deref().and_then(window_icon).unwrap_or_default());
    }
    let app = (pack.is_some() || main_menu).then_some(App { pack });
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport,
        wgpu_options,
        ..Default::default()
    };
    let result = eframe::run_native(&title, options, Box::new(move |cc| {
        use eframe::egui_wgpu::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
        let wayland = cc.window_handle().ok().map(|h| matches!(h.as_raw(), RawWindowHandle::Wayland(_)));
        Ok(Box::new(PlayerApp::new(&cc.egui_ctx, cc.wgpu_render_state.clone(), wayland, open, run, demo, multi_clients, network, app)))
    }));
    drain_render_thread();
    let code = EXIT_CODE.load(std::sync::atomic::Ordering::Relaxed);
    if code != 0 {
        std::process::exit(code);
    }
    result
}

/// The render thread finishes what it was handed before the process exits,
/// and worker threads using the device (the light grid's uploads, pipeline
/// builds, world-GUI mips) are refused new work and waited for: exit
/// handlers tearing the GPU device down under a job still freeing or
/// creating buffers crashed the driver at exit. A job's panic, re-raised by
/// `wait`, doesn't stop the exit.
fn drain_render_thread() {
    let _ = std::panic::catch_unwind(renge_render::render_thread::wait);
    let limit = std::time::Duration::from_secs_f32(renge_core::mech::GPU_WORKER_EXIT_WAIT_S);
    if !renge_render::render_thread::quiesce(limit) {
        eprintln!("Renge Engine: a GPU worker was still busy at exit");
    }
}

fn window_icon(png: &[u8]) -> Option<egui::IconData> {
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData { rgba: image.into_raw(), width, height })
}

fn window_arg(argv: &[String]) -> Option<(u32, u32)> {
    let i = argv.iter().position(|a| a == "--window")?;
    let (w, h) = argv.get(i + 1)?.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use renge_engine::runtime::Side;

    /// Single-frame key taps (pressed and released within one `RawInput`, like
    /// `--key Backtick@T` or a quick user tap) must reach `UserInputService.InputBegan`
    /// in the same `play_tick` frame as held keys when `game_keys` runs before `play_tick`.
    #[test]
    fn single_frame_key_tap_reaches_same_play_tick_as_held_key() {
        let mut game = Game::new(None);
        game.fixed_dt = Some(1.0 / 60.0);
        game.start_play(RunMode::Play, &mut (), false, None);
        let ctx = egui::Context::default();
        for _ in 0..10 {
            game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
        }
        assert_eq!(
            game.run_luau(Side::Client, r#"
                local uis = game:GetService("UserInputService")
                _G.seen = {}
                uis.InputBegan:Connect(function(inp)
                    table.insert(_G.seen, inp.KeyCode.Name)
                end)
            "#),
            None
        );

        let mut raw = egui::RawInput { focused: true, ..Default::default() };
        // Held key W + single-frame tap E in the same RawInput.
        raw.events.push(egui::Event::Key {
            key: egui::Key::W,
            physical_key: Some(egui::Key::W),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        raw.events.push(egui::Event::Key {
            key: egui::Key::E,
            physical_key: Some(egui::Key::E),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        raw.events.push(egui::Event::Key {
            key: egui::Key::E,
            physical_key: Some(egui::Key::E),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        game.phys.ingest(&raw);
        ctx.begin_pass(raw);
        game.game_keys(&ctx, true);
        game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
        ctx.end_pass().textures_delta.clear();

        assert_eq!(
            game.run_luau(Side::Client, r#"
                local hasW, hasE = false, false
                for _, k in _G.seen do
                    if k == "W" then hasW = true end
                    if k == "E" then hasE = true end
                end
                assert(hasW and hasE, "expected both W and E in same frame, got: " .. table.concat(_G.seen, ","))
            "#),
            None
        );
    }
}
