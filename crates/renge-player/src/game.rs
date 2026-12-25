//! State and input shared by Studio and the standalone player.

use std::collections::HashMap;
use egui::Key;
use glam::Vec3;
use rbx_dom_weak::{InstanceBuilder, types::{Ref, Variant}};
use renge_core::{doc::{self, Document}, log::{Level, LogLine, tee_log}, mech};
use renge_render::{camera::Camera, render::Renderer, scene::Scene};

/// State shared by Studio and the player.
pub struct Game {
    pub phys: crate::keys::PhysicalKeys,
    pub fullscreen: bool,
    pub keep_game_settings: bool,
    /// Whether Play puts Classic's default player scripts (PlayerModule,
    /// PlayerScriptsLoader, RbxCharacterSounds) in StarterPlayerScripts, as
    /// Studio does. The REE parity harness runs without them, as REE's
    /// captures do (loopback/clients_private "PlayerScripts={}").
    pub default_player_scripts: bool,
    pub log_cleared: bool,
    pub log_drained: usize,
    pub viewport_drawn: bool,
    pub doc: Document,
    pub cam: Camera,
    pub scene: Scene,
    /// Cloud asset downloads + disk cache.
    pub assets: renge_core::assets::AssetStore,
    pub log: Vec<LogLine>,
    pub account: crate::account::Account,
    /// The running Play / Run session, if any.
    pub play: Option<crate::play::PlaySession>,
    /// Edit-mode on-demand Sound loading and preview playback.
    pub edit_audio: crate::edit_audio::EditAudio,
    pub(crate) play_thread: Option<crate::play_worker::ThreadedPlay>,
    /// Non-blocking Play bootstrap in progress on a background worker thread.
    pub(crate) play_starting: Option<crate::play_worker::PendingPlayStart>,
    /// True on the worker-owned `Game` inside `PlayWorker` (so `start_play`
    /// skips spilling its unused `saved_doc` copy to disk).
    pub(crate) is_play_worker_game: bool,
    /// A play-testing teleport's destination, loading (play_teleport.rs).
    pub(crate) teleport_job: Option<crate::play_teleport::TeleportJob>,
    /// The place the next `start_play` plays instead of the edit document,
    /// and how its player arrives (a teleport).
    pub teleport_to: Option<crate::play_teleport::Teleport>,
    /// The live Team Create (universe, place) the Play session began on.
    pub(crate) play_origin: Option<(u64, u64)>,
    /// Stop without the "■ Stopped" line (a teleport's session change).
    pub(crate) quiet_stop: bool,
    pub(crate) play_input_pose_due: bool,
    /// Fixed frame time for deterministic self-tests.
    pub fixed_dt: Option<f32>,
    /// The rig picker: Some(R15 / R6) is an explicit choice that wins over
    /// the place's setting and the avatar; None (Auto) lets them decide.
    pub play_rig: Option<renge_engine::rig::RigType>,
    /// Play opens on the client's view, as Studio does (the self-test's
    /// older steps turn this off to watch the server).
    pub play_shows_client: bool,
    /// Allows multi-client Play (`Server & Clients`) to open separate per-client
    /// tabs/OS windows while keeping the main viewport on Server. Disabled in
    /// single-viewport hosts (`renge-player` and `--no-ui`).
    pub allow_multi_window: bool,
    pub game_cursor_hidden: bool,
    /// Client ID that hid the main OS window cursor from an in-app `Tab::PlayClient`.
    pub client_main_cursor_hidden: Option<u64>,
    /// Cursor grab held on the main OS window by an in-app `Tab::PlayClient`.
    pub client_main_grab: Option<(u64, crate::game_view::LookGrab)>,
    /// Cursor commands sent, newest last (the self-test checks them).
    pub cursor_log: Vec<String>,
    /// Test Here: the character's first spawn point (the camera's position).
    pub play_here: Option<Vec3>,
    /// Where the 3D image is: the whole panel, or a simulated device's screen.
    pub viewport_rect: egui::Rect,
    /// The simulated device (Device Simulator) and its place in the panel.
    pub device: Option<crate::device_view::DeviceView>,
    /// The 3D panel, around the device.
    pub view_panel: egui::Rect,
    /// Active mouse drag source slot index on the native hotbar.
    pub(crate) hotbar_mouse_drag: Option<usize>,
    /// The Device Simulator's virtual controller is on (its Controller
    /// Emulator panel is open): keys drive a gamepad.
    pub controller_on: bool,
    pub frame_no: u64,
    /// Last `frame_no` on which `sync_view_draws` uploaded scene draws to the GPU.
    pub(crate) last_view_draws_frame: u64,
    pub snap_move: bool,
    pub move_inc: f32,
    pub snap_rotate: bool,
    pub rotate_inc: f32,
    pub local_space: bool,
    /// ScreenGuis / SurfaceGuis / BillboardGuis: textures, fonts, hover, focus.
    pub gui: renge_engine::gui::Gui,
    /// The game holds the cursor (UserInputService.MouseBehavior while playing).
    pub game_grab: Option<crate::game_view::LookGrab>,
    /// Active right-drag camera look with the cursor grabbed.
    pub look_grab: Option<crate::game_view::LookGrab>,
    /// True on the frame a right-drag `look_grab` ended (suppresses context menu on release).
    pub look_grab_ended: bool,
    /// Locked grab failed once (e.g. X11): use Confined from then on.
    pub grab_use_confined: bool,
    /// The engine's right-mouse pan is on: a right press the GUI didn't
    /// take holds the mouse until the button comes up (game_view
    /// `update_game_mouse`).
    pub right_pan: bool,
    /// `frame_no` on which `pre_capture_focused_client_input` already
    /// accumulated locked mouse deltas in single-window mode before `play_tick`.
    pub pre_captured_mouse_frame: u64,
    pub render_state: Option<egui_wgpu::RenderState>,
    pub renderer: Option<Box<Renderer>>,
    pub(crate) automatic_quality: renge_render::quality::Automatic,
    pub(crate) quality_frame_at: Option<(renge_core::time::Instant, bool)>,
    /// The frame it was last told about.
    pub(crate) quality_frame_no: Option<u64>,
    pub(crate) quality_cpu_ms: f32,
    pub quality_frame_cpu_ms: Option<f32>,
    /// The document's Highlights, kept from its change journal (viewport.rs).
    pub highlight_index: Option<renge_core::doc::ClassIndex>,
    /// The document's ForceFields, kept from its change journal (game_view.rs).
    pub forcefield_index: Option<renge_core::doc::ClassIndex>,
    /// Accumulated animation clock (seconds) for ForceField visuals in Edit and Play.
    pub forcefield_clock: f32,
    /// ParticleEmitters, Beams and Trails (round 25).
    pub effects: renge_render::effects::Effects,
    /// Accumulated dt for `effects` across skipped background-Server render frames.
    pub(crate) effects_accum_dt: f32,
    /// Loaded MeshPart / SpecialMesh geometry.
    pub meshes: renge_core::assets::MeshCache,
    pub textures: renge_core::assets::TextureCache,
    /// Clothing-template box meshes by body part name.
    pub clothing_meshes: std::collections::HashMap<String, u32>,
    /// The parts inside drawn ViewportFrames (render/vf.rs), drawn by the
    /// same `sync_draws` as the world's, with their own draw cache.
    pub vf_scene: Scene,
    pub vf_draw_cache: crate::game_view::DrawCache,
    pub vf_draws_asset_gen: u64,
    /// Last frame: (loaded meshes drawn, textured parts, decals, clothed body parts).
    pub draw_stats: [usize; 4],
    /// What the renderer holds per part.
    pub draw_cache: crate::game_view::DrawCache,
    /// Bumped whenever a downloaded asset arrives (parts waiting on one are redone).
    pub asset_gen: u64,
    pub draws_asset_gen: u64,
    /// matpack::generation(), wrap::generation() and
    /// skin::base_generation() last seen.
    pub material_gen: u64,
    pub wrap_gen: u64,
    pub skin_gen: u64,
    /// Imported files that came from other players (assets.rs `arrivals`).
    arrivals: u64,
    /// Uploaded layered-clothing pieces: (fitting, piece) → (mesh, centre, extent).
    pub wrap_meshes: HashMap<(usize, usize), (u32, glam::Vec3, glam::Vec3)>,
    /// Fitting failures already reported.
    pub wrap_warned: std::collections::HashSet<String>,
    /// The game's own shaders, on their way to the renderer.
    pub shaders: crate::shader_sync::ShaderSync,
    /// Triangles in the drawn voxel terrain.
    pub terrain_tris: usize,
    /// The terrain as last drawn (document id, Terrain, voxels), so an edit
    /// re-meshes only the chunks it changed (round 21).
    pub terrain_drawn: Option<(u64, rbx_dom_weak::types::Ref, renge_core::terrain::Voxels)>,
    /// Monotonic revision bumped whenever `terrain_drawn` changes content or clears.
    pub terrain_rev: u64,
    /// Length + FNV-1a hash of the last decoded `Terrain.SmoothGrid` bytes so
    /// Edit ↔ Play switches with identical terrain skip re-decoding `Voxels`.
    pub terrain_grid_sig: Option<(usize, u64)>,
    /// The shared grid the drawn voxels copy (`renge_core::terrain_store`)
    /// and the revision they are at, when the SmoothGrid stands for one.
    pub terrain_shared: Option<(std::sync::Arc<renge_core::terrain_store::Shared>, u64)>,
    /// Terrain shader parameters to rebuild (colours, packs arriving), and
    /// the material-pack generation they were built at.
    pub terrain_params_dirty: bool,
    pub terrain_params_gen: u64,
    pub terrain_present: [bool; renge_core::terrain::MATERIAL_SLOTS],
    /// Chunks with Grass tops (decoration candidates) and those whose blades
    /// are built.
    pub terrain_grass_chunks: std::collections::HashSet<[i32; 3]>,
    pub terrain_grass_built: std::collections::HashSet<[i32; 3]>,
    pub terrain_grass_density: f32,
    pub terrain_grass_length: f32,
    /// The water look last drawn (WaterColor, WaterTransparency, WaterReflectance).
    pub terrain_water_look: Option<([u8; 3], f32, f32)>,
    /// Terrain water's waves and clearness for the water pass (round 24).
    pub water_waves: renge_render::water::WaterLook,
    /// Studio's scene environment probe (env_probe.rs).
    pub env_probe: renge_engine::env_probe::EnvProbe,
    /// A brush stroke's voxels, the chunks it touched and whether water may
    /// have changed: drawn next frame without decoding the grid.
    pub terrain_brushed: Option<(renge_core::terrain::Voxels, Vec<[i32; 3]>, bool)>,
    /// Coarse terrain levels (a streaming game's distant terrain), drawn
    /// beyond the voxels and never collided with; their changed chunks are
    /// meshed each frame.
    pub terrain_lod: renge_core::terrain::LodTerrain,
    /// Coarse terrain chunks meshed elsewhere (the gameplay worker's Game),
    /// to hand to the renderer.
    pub terrain_lod_meshes: Vec<renge_core::terrain::LodMesh>,
    /// Local lights, sky faces and the sky-visibility map.
    pub lighting: crate::game_view::LightingState,
    /// The 3D view rendered at this many pixels instead of its panel's
    /// (camera aspect from it; drawn scaled into the panel): self-test
    /// steps that compare with a Studio capture 's view size.
    pub view_render_size: Option<[u32; 2]>,
    /// Debounce state for live viewport resizing `(desired_size, changed_at)` so
    /// dragging a window border or dock splitter does not reallocate all 3D
    /// render targets on every single pixel step.
    pub(crate) viewport_resize_pending: Option<([u32; 2], renge_core::time::Instant)>,
    /// Extra 3D adornments for this frame (Team Create collaborator camera gizmos).
    pub extra_adorn: Vec<renge_render::adorn::AdornDraw>,
    /// Collected 3D adornments for the active frame (`extra_adorn` + depth-tested
    /// Workspace/CoreGui/PlayerGui adornments), reused across frames.
    pub(crate) frame_adorn: Vec<renge_render::adorn::AdornDraw>,
    /// Extra Highlight draws for this frame (Team Create collaborator selections).
    pub extra_highlights: Vec<renge_render::highlight::HighlightDraw>,
    /// Whether Play Core UI (`CoreGui`: topbar, leaderboard, chat, backpack, …)
    /// is shown (View > Show Core UI; off by default in `--headless` runs).
    pub show_core_gui: bool,
    /// Runs as a game of its own (game_mode.rs), not from the editor.
    pub in_app: bool,
    /// The running session is that game's main menu.
    pub main_menu: bool,
    /// The player chose Quit; it closes once the session has ended.
    pub quit_requested: bool,
    /// The Steam lobby of the running session.
    pub steam_lobby: Option<u64>,
    pub show_wireframe: bool,
}

impl Game {
    /// Camera.ViewportSize: a simulated device's screen in its points, else
    /// the view in window points.
    pub fn script_view_size(&self) -> [f32; 2] {
        match &self.device {
            Some(v) => v.logical,
            None => self.viewport_rect.size().into(),
        }
    }

    /// What the client is told about its device: the simulated device's own
    /// input, else a desktop's.
    pub fn device_input(&self) -> renge_engine::runtime::ext::DeviceInput {
        use renge_core::devices::{DisplaySize, Preferred};
        let mut d = self.device.as_ref().map_or_else(Default::default, |v| v.input());
        // The virtual controller connects a gamepad at once; PreferredInput
        // turns Gamepad with its first key, or at once on a device that
        // already has one (a handheld).
        if self.controller_on {
            let used = self.play.as_ref().is_some_and(|s| s.virtual_pad.used);
            if used || d.flags.gamepad {
                d.flags.preferred = Preferred::Gamepad;
            }
            d.flags.gamepad = true;
        }
        // (a client with no screen at all, a headless one, is Small: REE
        // readonly_properties "service GuiService.ViewportDisplaySize
        // EnumItem(Enum.DisplaySize.Small)", style_queries "device ...
        // Enum.DisplaySize.Small" on a headless playing client)
        if self.device.is_none() && !self.viewport_rect.is_positive() {
            d.display_size = DisplaySize::Small;
        }
        d
    }

    /// A window point in the view as GUI-space coordinates (InputObject /
    /// Mouse positions are below the top bar): x, y from the view's top-left.
    pub fn view_xy(&self, p: egui::Pos2) -> [f32; 2] {
        match &self.device {
            Some(v) => v.to_device(p).into(),
            None => (p - self.viewport_rect.min).into(),
        }
    }

    pub fn new(render_state: Option<egui_wgpu::RenderState>) -> Self {
        let mut gpu_name: Option<String> = None;
        let renderer = render_state.as_ref().map(|rs| {
            renge_render::gpu_health::watch(&rs.adapter, &rs.device);
            // Weak-GPU mode and the renderer's binding set (gpu_caps.rs),
            // before automatic_quality below takes its first level.
            let caps = renge_render::gpu_caps::GpuCaps::of_adapter(&rs.adapter, &rs.device);
            gpu_name = Some(caps.name.clone());
            renge_core::renge_settings::set_weak_gpu(renge_render::gpu_caps::decide_lowend(&caps));
            // The driver's pipeline cache from the last run, before the
            // first pipelines are made (pipeline_cache.rs).
            renge_render::pipeline_cache::init(&rs.device, &rs.adapter.get_info(), renge_core::assets::cache_dir());
            Renderer::with_caps_boxed(&rs.device, &rs.queue, &caps)
        });
        let automatic_quality = match gpu_name.as_deref() {
            Some(name) => renge_render::quality::Automatic::for_gpu(name),
            None => Default::default(),
        };
        Self {
            phys: Default::default(),
            fullscreen: false,
            keep_game_settings: !cfg!(test),
            default_player_scripts: true,
            log_cleared: false,
            log_drained: 0,
            viewport_drawn: false,
            doc: Document::new_place(),
            cam: Camera::default(),
            scene: Scene::default(),
            assets: Default::default(),
            log: Vec::new(),
            account: crate::account::Account::new(),
            play: None,
            edit_audio: Default::default(),
            play_thread: None,
            play_starting: None,
            is_play_worker_game: false,
            teleport_job: None,
            teleport_to: None,
            quiet_stop: false,
            play_origin: None,
            play_input_pose_due: false,
            fixed_dt: None,
            play_rig: None,
            play_shows_client: true,
            allow_multi_window: true,
            game_cursor_hidden: false,
            client_main_cursor_hidden: None,
            client_main_grab: None,
            cursor_log: Vec::new(),
            play_here: None,
            viewport_rect: egui::Rect::NOTHING,
                    device: None,
            view_panel: egui::Rect::NOTHING,
                                                                                    hotbar_mouse_drag: None,
                            controller_on: false,
            frame_no: 0,
            last_view_draws_frame: u64::MAX,
            snap_move: mech::SNAP_ON_BY_DEFAULT,
            move_inc: mech::MOVE_SNAP,
            snap_rotate: mech::SNAP_ON_BY_DEFAULT,
            rotate_inc: mech::ROTATE_SNAP_DEG,
            local_space: false,
            gui: Default::default(),
            game_grab: None,
            look_grab: None,
            look_grab_ended: false,
            grab_use_confined: !renge_engine::mouse_lock::platform_locks(),
            right_pan: false,
            pre_captured_mouse_frame: u64::MAX,
            render_state,
            renderer,
            automatic_quality,
            quality_frame_at: None,
            quality_frame_no: None,
            quality_cpu_ms: 0.0,
            quality_frame_cpu_ms: None,
            highlight_index: None,
            forcefield_index: None,
            forcefield_clock: 0.0,
            effects: Default::default(),
            effects_accum_dt: 0.0,
            meshes: Default::default(),
            textures: Default::default(),
            clothing_meshes: Default::default(),
            vf_scene: Scene::viewport_frames(),
            vf_draw_cache: Default::default(),
            vf_draws_asset_gen: 0,
            draw_stats: [0; 4],
            draw_cache: Default::default(),
            asset_gen: 0,
            draws_asset_gen: 0,
            material_gen: 0,
            wrap_gen: 0,
            skin_gen: 0,
            arrivals: renge_core::assets::arrivals(),
            wrap_meshes: HashMap::new(),
            wrap_warned: Default::default(),
            shaders: Default::default(),
            terrain_tris: 0,
            terrain_drawn: None,
            terrain_rev: 0,
            terrain_grid_sig: None,
            terrain_shared: None,
            terrain_params_dirty: true,
            terrain_params_gen: u64::MAX,
            terrain_present: [false; renge_core::terrain::MATERIAL_SLOTS],
            terrain_grass_chunks: Default::default(),
            terrain_grass_built: Default::default(),
            terrain_grass_density: -1.0,
            terrain_grass_length: -1.0,
            terrain_water_look: None,
            water_waves: Default::default(),
            env_probe: Default::default(),
            terrain_brushed: None,
            terrain_lod: Default::default(),
            terrain_lod_meshes: Vec::new(),
            lighting: Default::default(),
            view_render_size: None,
            viewport_resize_pending: None,
            extra_adorn: Vec::new(),
            frame_adorn: Vec::new(),
            extra_highlights: Vec::new(),
            show_core_gui: true,
            in_app: false,
            main_menu: false,
            quit_requested: false,
            steam_lobby: None,
            show_wireframe: false,
        }
    }
}

fn timestamp() -> String {
    // Studio's Output timestamp: HH:MM:SS.mmm in local time.
    let ms = renge_core::time::SystemTime::now()
        .duration_since(renge_core::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let secs = (ms / 1000) as i64;
    let offset = chrono::DateTime::from_timestamp(secs, 0)
        .map(|t| t.with_timezone(&chrono::Local).offset().local_minus_utc())
        .unwrap_or(0);
    let s = ((ms / 1000) as i64 + offset as i64).rem_euclid(86_400) as u64;
    format!("{:02}:{:02}:{:02}.{:03}", s / 3600, (s / 60) % 60, s % 60, ms % 1000)
}

impl Game {
    pub fn push_log(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        if matches!(level, Level::Warn | Level::Error) {
            eprintln!("[{level:?}] {text}");
        }
        tee_log(&text);
        self.log.push(LogLine {
            at: timestamp(),
            level,
            text,
        });
        self.trim_output();
    }

    pub(crate) fn append_play_output(&mut self, lines: Vec<LogLine>) {
        if !lines.is_empty() {
            self.log.extend(lines);
            self.trim_output();
        }
    }

    fn trim_output(&mut self) {
        // Studio Settings > Output > Maximum Output Lines (5000: past it the
        // oldest fifth goes).
        let max = max_output_lines().clamp(10.0, 1e7) as usize;
        if self.log.len() > max {
            let n = self.log.len() - max - 1 + max / 5;
            self.log.drain(0..n);
            self.log_drained += n;
        }
    }
    pub fn info(&mut self, t: impl Into<String>) {
        self.push_log(Level::Info, t)
    }
    /// While the client of a Play session is shown: this frame's key presses
    /// go to the game (UserInputService, the hotbar, the in-game menu) and
    /// are taken out of the input so no editor shortcut sees them. Shared by
    /// the editor and the no-UI mode (`--no-ui`), where Escape also reaches
    /// the game's scripts (gameProcessedEvent true) as well as opening the
    /// menu, and no editor shortcut (F5, Shift+F5, F8) comes first.
    pub fn game_keys(&mut self, ctx: &egui::Context, no_ui: bool) {
        if self.play_game_input() {
            let core_scripts = self.play.as_ref().is_some_and(|s| s.game.core_scripts_active);
            let esc = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { key: Key::Escape, pressed: true, repeat: false, .. }
                    )
                })
            });
            // When a TextBox is focused, Escape blurs the TextBox instead of
            // toggling the Classic in-game menu.
            let textbox_focused = self.gui.focus.is_some();
            if esc && !core_scripts && !textbox_focused && self.show_core_gui {
                if crate::emote_wheel::is_open() {
                    crate::emote_wheel::close();
                } else {
                    self.toggle_game_menu();
                }
            }
            // Presses this frame: a tap pressed and released within one frame
            // never shows in keys_down, yet scripts must see it. The key
            // positions are physical, like Classic's KeyCodes (src/keys.rs).
            // (When CoreScripts run and no TextBox is focused, Escape goes to
            // the client runtime so SettingsHub's ContextActionService handles it.
            // Not while Core UI is hidden: SettingsHub would open unseen and its
            // RbxSettingsHubStopCharacter binding would hold the character.)
            let taps: Vec<Key> = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Key {
                            key,
                            physical_key,
                            pressed: true,
                            repeat: false,
                            ..
                        } if (core_scripts && !textbox_focused && self.show_core_gui) || physical_key.unwrap_or(*key) != Key::Escape => {
                            Some(physical_key.unwrap_or(*key))
                        }
                        _ => None,
                    })
                    .collect()
            });
            // The open menu takes the keys (R, L); the game hears none.
            if core_scripts || !self.game_menu_keys(&taps) {
                // (A focused TextBox has them: game-processed, Enter included.)
                let processed = self.gui.focus.is_some();
                if let Some(s) = self.play.as_mut() {
                    if !processed && !core_scripts && !self.controller_on {
                        s.game.hotbar_taps.extend(taps.iter().copied());
                    }
                    s.game.key_taps.extend(taps.into_iter().map(|k| (k, processed)));
                }
            }
            // No UI: the menu has Escape first, and UserInputService hears it
            // too, as processed (play_tick lets it past the open menu).
            if esc && no_ui && !core_scripts {
                if let Some(s) = self.play.as_mut() {
                    s.game.key_taps.push((Key::Escape, true));
                }
            }
            ctx.input_mut(|i| {
                i.events.retain(
                    |e| !matches!(e, egui::Event::Key { modifiers, .. } if modifiers.is_none()),
                );
            });
        }
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.push_log(Level::Warn, text);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push_log(Level::Error, text);
    }
}

impl Game {
    /// Puts the avatar's clothing, face and accessories on a new character
    /// (server DataModel; they replicate like any other instances). The look
    /// is the person's session avatar; the placement is avatar's
    /// (crates/renge-engine/src/avatar.rs, engine code, which cannot hold an `impl Game`).
    pub fn dress_character(&mut self, model: Ref) {
        let Some(look) = self.account.avatar().cloned() else {
            return;
        };
        renge_engine::avatar::dress(&mut self.doc, model, &look);
    }
}

type OutputLimit = fn() -> f64;
static OUTPUT_LIMIT: std::sync::OnceLock<OutputLimit> = std::sync::OnceLock::new();

pub fn install_output_limit(limit: OutputLimit) {
    let _ = OUTPUT_LIMIT.set(limit);
}

fn max_output_lines() -> f64 {
    OUTPUT_LIMIT.get().map_or(5000.0, |limit| limit())
}

/// The Studio services a play session can call. A standalone session uses
/// the defaults, with no plug-ins or editor chrome.
pub trait GameHost {
    /// Session services that can run on a gameplay worker. The editor
    /// supplies detached plugin load specifications and a UI publication sink.
    fn play_worker_host(&self) -> Box<dyn GameHost + Send> {
        Box::new(())
    }
    fn capture_play_ui(&mut self, _game: &mut Game) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }
    fn document_changed(&mut self, _doc: &Document) {}
    fn load_plugins(&mut self, _runtime: &renge_engine::runtime::Runtime) {}
    fn unload_plugins(&mut self, _runtime: &renge_engine::runtime::Runtime) {}
    fn plugin_pins(&self, _lua: &mlua::Lua) -> std::collections::HashSet<Ref> {
        Default::default()
    }
    fn keep_play_layout(
        &self,
        _old: &renge_engine::gui::GuiLayoutMap,
        _new: &mut renge_engine::gui::GuiLayoutMap,
    ) {}
    fn end_test(&mut self, value: String, log: &[LogLine]) {
        renge_engine::runtime::domains::testing::report_test_run(&value, log);
    }
}

impl GameHost for () {}

impl Game {
    pub fn poll_assets(&mut self) {
        for (err, m) in renge_core::studio_content::take_messages() {
            if err { self.error(m) } else { self.info(m) }
        }
        self.assets.set_client(self.account.shared_client());
        // --fixed-dt: last frame's downloads land now, not whenever (crates/renge-core/src/sim_clock.rs).
        if renge_core::sim_clock::on() {
            self.assets.wait_pending(std::time::Duration::from_secs(60));
        }
        let done = self.assets.poll();
        // (finished decodes, composites and mesh parses from the workers:
        // the parts waiting on them are redone)
        if self.textures.poll_decoded() | self.meshes.poll() {
            self.asset_gen += 1;
        }
        if renge_core::load_trace::on() {
            let (pending, loaded) = self.textures.counts();
            renge_core::load_trace::assets(self.meshes.count(), pending, loaded);
        }
        // (the memory a load's decodes and downloads freed goes back to the
        // system once it settles: crates/renge-core/src/heap.rs)
        renge_core::heap::settle(self.textures.counts().0 > 0 || !done.is_empty());
        if !done.is_empty() {
            self.meshes.retry(&done);
            self.textures.retry(&done);
            self.asset_gen += 1;
        }
        // Material texture packs load on their own threads.
        let mat_gen = renge_render::matpack::generation();
        if mat_gen != self.material_gen {
            self.material_gen = mat_gen;
            self.asset_gen += 1;
        }
        let wrap_gen = renge_render::wrap::generation();
        if wrap_gen != self.wrap_gen {
            self.wrap_gen = wrap_gen;
            self.asset_gen += 1;
        }
        let skin_gen = renge_render::skin::base_generation();
        if skin_gen != self.skin_gen {
            self.skin_gen = skin_gen;
            self.asset_gen += 1;
        }
        let arrivals = renge_core::assets::arrivals();
        if arrivals != self.arrivals {
            self.arrivals = arrivals;
            self.meshes.retry_imports();
            self.textures.retry_imports();
            self.asset_gen += 1;
        }
        for msg in std::mem::take(&mut self.assets.messages) {
            self.info(msg);
        }
        for (level, text) in self.account.poll() {
            self.push_log(level, text);
        }
    }

    /// True while material packs are still queued/decoding on background
    /// workers or a newly finished pack generation has not been polled yet.
    pub fn materials_busy(&self) -> bool {
        renge_render::matpack::busy()
            || renge_render::matpack::generation() != self.material_gen
    }

    pub fn play_step(&self, dt: f32) -> f32 {
        #[allow(unused_mut)]
        let mut step = self.fixed_dt.unwrap_or_else(|| crate::run_harness::frame_grid(dt));
        if let Some(fixed) = self.fixed_dt.filter(|_| std::env::var_os("RENGE_GAME_CLOCK").is_some()) {
            step += renge_engine::runtime::take_game_clock_spent(1.0 / fixed);
        }
        step
    }
}

/// Navigation only changes the focus point. Keep the orientation entered in
/// Properties or set by a plugin when mirroring the viewport to the document.
pub fn set_camera_focus_position(camera: &mut rbx_dom_weak::Instance, position: Vec3) {
    let key = rbx_dom_weak::ustr("Focus");
    let mut focus = match camera.properties.get(&key) {
        Some(Variant::CFrame(cf)) => *cf,
        _ => rbx_dom_weak::types::CFrame::identity(),
    };
    focus.position = renge_core::math::rv3(position);
    camera.properties.insert(key, Variant::CFrame(focus));
}

impl Game {
    pub fn use_saved_camera(&mut self) -> bool {
        let Some(ws) = self.doc.workspace() else {
            return false;
        };
        let cam = match self.doc.prop(ws, "CurrentCamera") {
            Some(Variant::Ref(r)) if self.doc.exists(r) => Some(r),
            _ => self.doc.find_child(ws, "Camera"),
        };
        let Some(xf) = cam.and_then(|c| renge_render::scene::xform_of(&self.doc, c)) else {
            return false;
        };
        // The origin is a valid position entered in Camera properties.
        if !xf.pos.is_finite() || !xf.rot.is_finite() {
            return false;
        }
        let look = -xf.rot.z_axis;
        let focus = cam.and_then(|c| match self.doc.prop(c, "Focus") {
            Some(Variant::CFrame(f)) => Some(renge_core::math::v3(f.position)),
            _ => None,
        });
        self.cam = Camera {
            mode: self.cam.mode,
            ..Camera::default()
        };
        self.cam.pos = xf.pos;
        self.cam.set_rotation(xf.rot);
        self.cam.focus = focus
            .filter(|f| f.is_finite())
            .unwrap_or(xf.pos + look * 20.0);
        if let Some(fov) = cam.and_then(|c| renge_core::doc::f32_of(self.doc.prop(c, "FieldOfView"))) {
            if fov.is_finite() && (1.0..=120.0).contains(&fov) {
                self.cam.fov_deg = fov;
            }
        }
        self.apply_camera_projection_from_doc();
        true
    }

    /// Reads `ProjectionType`, `OrthographicMode`, `OrthographicSize`, `ViewStretch`,
    /// and `FieldOfViewMode` from `Workspace.CurrentCamera` into `self.cam`.
    pub fn apply_camera_projection_from_doc(&mut self) {
        let Some(ws) = self.doc.workspace() else {
            self.cam.ortho = None;
            self.cam.stretch = 1.0;
            self.cam.fov_mode = 0;
            return;
        };
        let cam = match self.doc.prop(ws, "CurrentCamera") {
            Some(Variant::Ref(r)) if self.doc.exists(r) => Some(r),
            _ => self.doc.find_child(ws, "Camera"),
        };
        let Some(cam) = cam else {
            self.cam.ortho = None;
            self.cam.stretch = 1.0;
            self.cam.fov_mode = 0;
            return;
        };
        self.cam.ortho = (renge_render::scene::enum_u32(self.doc.prop(cam, "ProjectionType")) == Some(1)).then(|| {
            (
                renge_core::doc::f32_of(self.doc.prop(cam, "OrthographicSize"))
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(35.0)
                    .clamp(0.001, 100_000.0),
                renge_render::scene::enum_u32(self.doc.prop(cam, "OrthographicMode")).unwrap_or(0),
            )
        });
        self.cam.stretch = renge_core::doc::f32_of(self.doc.prop(cam, "ViewStretch"))
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(1.0);
        self.cam.fov_mode = renge_render::scene::enum_u32(self.doc.prop(cam, "FieldOfViewMode")).unwrap_or(0);
    }

    /// Applies a persisted camera pose (e.g. from local per-place camera state)
    /// and mirrors it onto `Workspace.CurrentCamera` without marking the
    /// document dirty.
    pub fn apply_saved_camera_pose(
        &mut self,
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        focus: Vec3,
        fov_deg: f32,
    ) -> bool {
        if !pos.is_finite() || !yaw.is_finite() || !pitch.is_finite() || !focus.is_finite() {
            return false;
        }
        let max_pitch = 89.5_f32.to_radians();
        self.cam = Camera {
            mode: self.cam.mode,
            ..Camera::default()
        };
        self.cam.pos = pos;
        self.cam.yaw = yaw;
        self.cam.pitch = pitch.clamp(-max_pitch, max_pitch);
        self.cam.focus = focus;
        if fov_deg.is_finite() && (1.0..=120.0).contains(&fov_deg) {
            self.cam.fov_deg = fov_deg;
        }
        self.apply_camera_projection_from_doc();
        self.sync_camera_to_doc();
        true
    }

    /// Writes the current editor viewport camera into `Workspace.CurrentCamera`
    /// (`CFrame`, `Focus`, `FieldOfView`) without bumping `doc.revision` or
    /// recording undo/Team Create edits.
    pub fn sync_camera_to_doc(&mut self) {
        if self.play.is_some() || self.doc.kind != doc::DocKind::Place {
            return;
        }
        let Some(cam_ref) = self.doc.ensure_current_camera() else {
            return;
        };
        let c = &self.cam;
        if !c.pos.is_finite() || !c.focus.is_finite() {
            return;
        }
        let rot = glam::Mat3::from_cols(c.right(), c.up(), -c.forward());
        let cf = renge_core::math::Xform { pos: c.pos, rot }.to_cframe();
        if let Some(inst) = self.doc.dom.get_by_ref_mut(cam_ref) {
            inst.properties
                .insert(rbx_dom_weak::ustr("CFrame"), Variant::CFrame(cf));
            set_camera_focus_position(inst, c.focus);
            if c.fov_deg.is_finite() && (1.0..=120.0).contains(&c.fov_deg) {
                inst.properties
                    .insert(rbx_dom_weak::ustr("FieldOfView"), Variant::Float32(c.fov_deg));
            }
            if let Some((size, _)) = c.ortho {
                if size.is_finite() && size > 0.0 {
                    inst.properties
                        .insert(rbx_dom_weak::ustr("OrthographicSize"), Variant::Float32(size.clamp(0.001, 100_000.0)));
                }
            }
        }
    }
}

impl Game {
    pub fn frame_all(&mut self) {
        self.scene.sync(&mut self.doc);
        let centers: Vec<Vec3> = self
            .scene
            .parts
            .iter()
            .filter(|p| p.size.max_element() <= 200.0 && p.xf.pos.is_finite())
            .map(|p| p.xf.pos)
            .collect();
        self.cam = Camera {
            mode: self.cam.mode,
            ..Camera::default()
        };
        if centers.is_empty() {
            return;
        }
        let quantile = |axis: usize, q: f32| {
            let mut v: Vec<f32> = centers.iter().map(|c| c[axis]).collect();
            v.sort_by(f32::total_cmp);
            v[((v.len() - 1) as f32 * q).round() as usize]
        };
        let lo = Vec3::new(quantile(0, 0.1), quantile(1, 0.1), quantile(2, 0.1));
        let hi = Vec3::new(quantile(0, 0.9), quantile(1, 0.9), quantile(2, 0.9));
        self.cam.frame(
            (lo + hi) * 0.5,
            ((hi - lo).length() * 0.5).clamp(8.0, 2000.0),
        );
    }

    /// Drops per-place GPU and CPU caches (part textures, material texture
    /// arrays, mesh pool slabs, terrain chunks/voxels, lighting/skybox state,
    /// skinning slots, and geometry/collision/audio caches) when switching to
    /// another place, then returns freed heap pages to the OS.
    pub fn reset_place_caches(&mut self) {
        renge_render::render_thread::wait();
        if self.play.is_none() {
            if let (Some(renderer), Some(rs)) = (self.renderer.as_mut(), self.render_state.as_ref()) {
                renderer.reset_for_new_place(rs);
            }
        }
        self.scene = Scene::default();
        self.draw_cache = Default::default();
        self.vf_scene = Scene::viewport_frames();
        self.vf_draw_cache = Default::default();
        self.vf_draws_asset_gen = 0;
        self.draws_asset_gen = 0;
        self.draw_stats = [0; 4];
        self.clothing_meshes.clear();
        self.wrap_meshes.clear();
        self.wrap_warned.clear();
        self.meshes = Default::default();
        self.textures = Default::default();
        self.highlight_index = None;
        self.forcefield_index = None;
        self.effects = Default::default();
        self.terrain_tris = 0;
        self.terrain_drawn = None;
        self.terrain_rev = self.terrain_rev.wrapping_add(1);
        self.terrain_grid_sig = None;
        self.terrain_shared = None;
        self.terrain_params_dirty = true;
        self.terrain_params_gen = u64::MAX;
        self.terrain_present = [false; renge_core::terrain::MATERIAL_SLOTS];
        self.terrain_grass_chunks.clear();
        self.terrain_grass_built.clear();
        self.terrain_grass_density = -1.0;
        self.terrain_grass_length = -1.0;
        self.terrain_water_look = None;
        self.terrain_brushed = None;
        self.terrain_lod = Default::default();
        self.terrain_lod_meshes.clear();
        self.env_probe = Default::default();
        self.lighting.reset_for_new_place();

        renge_core::assets::clear_mesh_triangles_cache();
        renge_core::mesh_bvh::clear_cache();
        renge_physics::physics::clear_caches();
        renge_engine::gui::clear_measured_cache();
        renge_engine::runtime::domains::media::clear_pcm_cache();

        // Compact optional GUI/WorldGui/PostFx caches for the previous place.
        renge_render::gpu_health::bump_pressure_epoch();

        renge_core::heap::trim();
    }

    /// Compact one-line subsystem memory breakdown for diagnostics.
    pub fn memory_detail(&self) -> String {
        let render = self
            .renderer
            .as_ref()
            .map(|r| r.memory_summary())
            .unwrap_or_else(|| "no_renderer".to_string());
        let (tex_q, tex_total) = self.textures.counts();
        let (mesh_q, mesh_total) = self.meshes.counts();
        let voxels_chunks = self
            .terrain_drawn
            .as_ref()
            .map_or(0, |(_, _, v)| v.chunk_count());
        // Each 32^3 voxel chunk holds 32 KiB mat + 32 KiB occ (+ optional water).
        let voxels_mib = (voxels_chunks * 64) >> 10;
        let tris_mib = renge_core::assets::mesh_triangles_bytes() >> 20;
        let (col_q, col_n) = renge_physics::collision::stats();
        let (pcm_bytes, pcm_n) = renge_engine::runtime::domains::media::pcm_cache_stats();
        let q_desc = self.quality_summary();
        let cpu_ms = self.quality_cpu_ms;
        let lights_n = self.lighting.drawn_lights;
        let fx_n = self.effects.drawn_count();
        let clouds_on = u8::from(
            self.quality_profile().is_none_or(|p| p.clouds())
                && renge_render::clouds::look(&self.doc).is_some(),
        );
        let (lua_s, lua_c) = self
            .play
            .as_ref()
            .map_or((0usize, 0usize), |s| s.lua_memory_bytes());
        let (c_orph, c_dest, c_slots, c_phys) = self
            .play
            .as_ref()
            .map_or((0, 0, 0, 0), |s| s.play_diag_counts());
        format!(
            "q={q_desc} cpu={:.1}ms lights={lights_n} fx={fx_n} cl={clouds_on} {render} | assets={}MiB tex_px={}MiB(q={}/{}) mesh(q={}/{}) tris={}MiB col=({}/{}) pcm={}MiB({}) lua=({}+{}MiB) cli=(orph={},dest={},slots={},phys={}) voxels={}MiB({}) scene_parts={}",
            cpu_ms,
            self.assets.memory_bytes() >> 20,
            self.textures.pixels_bytes() >> 20,
            tex_q,
            tex_total,
            mesh_q,
            mesh_total,
            tris_mib,
            col_q,
            col_n,
            pcm_bytes >> 20,
            pcm_n,
            lua_s >> 20,
            lua_c >> 20,
            c_orph,
            c_dest,
            c_slots,
            c_phys,
            voxels_mib,
            voxels_chunks,
            self.scene.parts.len(),
        )
    }

    fn quality_summary(&self) -> String {
        format_quality_summary(
            self.quality_profile(),
            self.is_playing(),
            renge_engine::gui::share().saved_quality,
            renge_core::renge_settings::performance_value("detail"),
            renge_core::renge_settings::performance_value("shadows"),
            renge_core::renge_settings::performance_value("ssao"),
        )
    }
}

fn format_quality_summary(
    profile: Option<renge_render::quality::Profile>,
    playing: bool,
    saved_play_quality: Option<u8>,
    detail: &str,
    shadows: &str,
    ssao: &str,
) -> String {
    if let Some(p) = profile {
        let slider = playing && saved_play_quality.is_some_and(|lvl| lvl > 0);
        if slider {
            format!("slider(L{})", p.level())
        } else {
            format!("auto(L{})", p.level())
        }
    } else {
        let d = match detail {
            "low" => "low",
            "medium" => "med",
            _ => "high",
        };
        let sh = match shadows {
            "off" => "off",
            "reduced" => "red",
            _ => "full",
        };
        let ao = if ssao == "off" { "off" } else { "on" };
        format!("manual({d}/{sh}/{ao})")
    }
}

pub fn build_demo_parts(doc: &mut Document) -> Ref {
        let ws = doc.default_parent();
        let parts: [(&str, u32, [f32; 3], [f32; 3], [u8; 3]); 6] = [
            (
                "Tower",
                1,
                [-14.0, 6.0, -10.0],
                [6.0, 12.0, 6.0],
                [196, 112, 70],
            ),
            (
                "Ball",
                0,
                [-4.0, 2.0, -4.0],
                [4.0, 4.0, 4.0],
                [80, 160, 220],
            ),
            (
                "Pipe",
                2,
                [8.0, 1.5, -8.0],
                [10.0, 3.0, 3.0],
                [110, 190, 120],
            ),
            ("Step", 1, [10.0, 0.5, 4.0], [8.0, 1.0, 8.0], [230, 200, 90]),
            (
                "Bridge",
                1,
                [-2.0, 8.0, -18.0],
                [24.0, 1.0, 4.0],
                [150, 150, 165],
            ),
            ("Lamp", 1, [3.0, 3.0, 6.0], [1.0, 6.0, 1.0], [250, 240, 220]),
        ];
        let mut last = Ref::none();
        for (name, shape, p, s, c) in parts {
            let r = doc.insert(
                ws,
                doc::new_part(name, shape, Vec3::from(p), Vec3::from(s), c),
            );
            last = if name == "Ball" { r } else { last };
        }
        let ramp = doc::new_part(
            "Ramp",
            1,
            Vec3::new(-14.0, 2.0, 0.0),
            Vec3::new(6.0, 4.0, 8.0),
            [196, 112, 70],
        )
        .with_class("WedgePart");
        doc.insert(ws, ramp);
        let model = doc
            .insert(ws, InstanceBuilder::new("Model").with_name("Statue"));
        doc.insert(
            model,
            InstanceBuilder::new("MeshPart")
                .with_name("StatueMesh")
                .with_property("Anchored", true)
                .with_property("Size", rbx_dom_weak::types::Vector3::new(4.0, 7.0, 4.0))
                .with_property(
                    "CFrame",
                    rbx_dom_weak::types::CFrame::new(
                        rbx_dom_weak::types::Vector3::new(18.0, 4.5, -14.0),
                        rbx_dom_weak::types::Matrix3::identity(),
                    ),
                )
                .with_property(
                    "Color",
                    rbx_dom_weak::types::Color3uint8::new(170, 140, 210),
                ),
        );
        doc.insert(
            model,
            doc::new_part(
                "Plinth",
                1,
                Vec3::new(18.0, 0.5, -14.0),
                Vec3::new(6.0, 1.0, 6.0),
                [90, 90, 100],
            ),
        );
        let glass = doc::new_part(
            "Glass",
            1,
            Vec3::new(2.0, 3.0, -12.0),
            Vec3::new(8.0, 6.0, 0.5),
            [180, 220, 255],
        )
        .with_property("Transparency", 0.5f32);
        doc.insert(ws, glass);
        let neon = doc::new_part(
            "NeonStrip",
            1,
            Vec3::new(3.0, 6.25, 6.0),
            Vec3::new(2.0, 0.5, 2.0),
            [255, 120, 60],
        )
        .with_property("Material", rbx_dom_weak::types::Enum::from_u32(288));
        doc.insert(ws, neon);
        let sp = doc.find_child(ws, "Script");
        if sp.is_none() {
            let sss = doc
                .find_child(doc.dom.root_ref(), "ServerScriptService")
                .unwrap_or(ws);
            doc.insert(
                sss,
                InstanceBuilder::new("Script")
                    .with_name("Main")
                    .with_property("Source", "print(\"Hello from Renge Engine\")\n".to_string()),
            );
        }
        last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_camera_keeps_origin_roll_and_nearby_focus() {
        let mut game = Game::new(None);
        game.doc = doc::Document::new_place();
        let camera = game.doc.ensure_current_camera().unwrap();
        let default = renge_render::scene::xform_of(&game.doc, camera).unwrap();
        assert!(game.use_saved_camera());
        assert_eq!(game.cam.pos, default.pos);
        game.cam.pos = Vec3::ZERO;
        game.cam.focus = Vec3::X * 0.1;
        let rotation = glam::Mat3::from_rotation_z(0.6);
        game.cam.set_rotation(rotation);
        game.sync_camera_to_doc();
        let bytes = game.doc.encode_all(false).unwrap();
        game.doc = doc::Document::from_place_bytes(&bytes, "camera.renge".into()).unwrap();
        game.cam = Camera::default();
        assert!(game.use_saved_camera());
        assert_eq!(game.cam.pos, Vec3::ZERO);
        assert_eq!(game.cam.focus, Vec3::X * 0.1);
        assert!(game.cam.right().abs_diff_eq(rotation.x_axis, 1e-5));
    }

    #[test]
    fn sync_camera_to_doc_roundtrips_binary_and_xml_without_dirtying_doc() {
        for xml in [false, true] {
            let mut g = Game::new(None);
            g.doc = doc::Document::new_place();
            let rev_before = g.doc.revision;
            assert!(!g.doc.dirty());

            g.cam.pos = Vec3::new(42.5, 18.25, -91.0);
            g.cam.yaw = 0.75;
            g.cam.pitch = -0.35;
            g.cam.focus = Vec3::new(10.0, 2.0, -40.0);
            g.cam.fov_deg = 62.5;
            let expected_forward = g.cam.forward();

            g.sync_camera_to_doc();
            assert_eq!(g.doc.revision, rev_before);
            assert!(!g.doc.dirty());

            let bytes = g.doc.encode_all(xml).expect("encode place");
            let loaded = doc::Document::from_place_bytes(
                &bytes,
                if xml { "cam.rengex" } else { "cam.renge" }.into(),
            )
            .expect("decode place");

            let mut g2 = Game::new(None);
            g2.doc = loaded;
            assert!(g2.use_saved_camera(), "xml={xml}: expected saved camera");
            assert!((g2.cam.pos - Vec3::new(42.5, 18.25, -91.0)).length() < 1e-3);
            assert!((g2.cam.forward() - expected_forward).length() < 1e-3);
            assert!((g2.cam.focus - Vec3::new(10.0, 2.0, -40.0)).length() < 1e-3);
            assert!((g2.cam.fov_deg - 62.5).abs() < 1e-3);
        }
    }

    #[test]
    fn apply_saved_camera_pose_rejects_non_finite_and_updates_current_camera() {
        let mut g = Game::new(None);
        g.doc = doc::Document::new_place();
        assert!(!g.apply_saved_camera_pose(
            Vec3::new(f32::NAN, 0.0, 0.0),
            0.0,
            0.0,
            Vec3::ZERO,
            70.0
        ));

        assert!(g.apply_saved_camera_pose(
            Vec3::new(-12.0, 34.0, 56.0),
            -1.1,
            0.25,
            Vec3::new(0.0, 10.0, 0.0),
            55.0
        ));
        assert!((g.cam.pos - Vec3::new(-12.0, 34.0, 56.0)).length() < 1e-4);
        assert!((g.cam.fov_deg - 55.0).abs() < 1e-4);
        assert!(!g.doc.dirty());

        let ws = g.doc.workspace().unwrap();
        let cam_ref = match g.doc.prop(ws, "CurrentCamera") {
            Some(Variant::Ref(r)) => r,
            other => panic!("expected CurrentCamera ref, got {other:?}"),
        };
        let xf = renge_render::scene::xform_of(&g.doc, cam_ref).expect("Camera CFrame");
        assert!((xf.pos - Vec3::new(-12.0, 34.0, 56.0)).length() < 1e-3);
    }

    #[test]
    fn quality_summary_distinguishes_auto_slider_and_manual() {
        use renge_render::quality::Profile;
        assert_eq!(
            format_quality_summary(Some(Profile::at(10)), false, None, "high", "full", "on"),
            "auto(L10)"
        );
        assert_eq!(
            format_quality_summary(Some(Profile::at(8)), true, Some(0), "high", "full", "on"),
            "auto(L8)"
        );
        assert_eq!(
            format_quality_summary(Some(Profile::at(12)), true, Some(6), "high", "full", "on"),
            "slider(L12)"
        );
        assert_eq!(
            format_quality_summary(None, false, None, "high", "full", "on"),
            "manual(high/full/on)"
        );
        assert_eq!(
            format_quality_summary(None, false, None, "medium", "reduced", "off"),
            "manual(med/red/off)"
        );
        assert_eq!(
            format_quality_summary(None, false, None, "low", "off", "off"),
            "manual(low/off/off)"
        );
    }
}
