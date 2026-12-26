//! The editor: state shared by every panel, menus, toolbar, shortcuts and
//! the docked layout.

mod new_instances;
mod dock_strips;

use std::collections::HashMap;
use std::path::PathBuf;
use renge_core::time::{Duration, Instant};


use egui::RichText;
use egui_dock::{DockArea, DockState, TabViewer};
use glam::Vec3;
use rbx_dom_weak::types::Ref;
use rbx_dom_weak::InstanceBuilder;

use renge_core::doc::{self, DocKind, Document};
use crate::explorer::ExplorerState;
use renge_core::mech;
use crate::properties::PropertiesState;
use renge_render::render::MeshKind;
use crate::selftest::SelfTest;
use renge_engine::theme;
use crate::viewport::GizmoDrag;

pub use renge_core::log::{Level, LogLine, tee_log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    None,
    Transform,
    Select,
    Move,
    Scale,
    Rotate,
    Lock,
}

impl Tool {
    pub fn toggle(self, requested: Self) -> Self {
        if self == requested { Self::None } else { requested }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tool::None => "None",
            Tool::Transform => "Transform",
            Tool::Select => "Select",
            Tool::Move => "Move",
            Tool::Scale => "Scale",
            Tool::Rotate => "Rotate",
            Tool::Lock => "Lock",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Viewport,
    Explorer,
    Properties,
    Output,
    /// Native Team Create Script Drafts panel (Window > Script > Drafts).
    Drafts,
    /// Luau Bytecode inspector panel (Window > Script > Bytecode).
    Bytecode,
    /// Classes, enums and guides (Help > Docs): src/doc_viewer.rs.
    Docs,
    /// Studio's Character Settings (File > Character Settings).
    AvatarSettings,
    /// Boxes and wires that mix animations: src/anim_graph.
    AnimationGraph,
    /// Studio's Terrain Editor (Home / View > Terrain Editor).
    TerrainEditor,
    /// Studio's Toolbox (Home / View > Toolbox): src/toolbox.
    Toolbox,
    /// Studio's Asset Manager (Home > Assets, Window > Asset Manager): src/asset_manager.
    AssetManager,
    /// File Sync (src/file_sync): the project attached to the place.
    FileSync,
    /// Classic AI Assistant (Window > AI Assistant, Ctrl+J): src/assistant.
    Assistant,
    /// Classic AI Generator (Material / 3D Mesh / Procedural / Texture): src/generator_panel.
    Generator,
    /// The Device Simulator's Controller Emulator (src/device_sim/controller.rs):
    /// open, the virtual controller is on.
    ControllerEmulator,
    /// View > MicroProfiler (Ctrl+F6): the profiler window
    /// (crates/renge-profiler-ui), its own OS window by default.
    Profiler,
    /// A script open in the code editor.
    Script(Ref),
    /// A live Client viewport tab in "Server & Clients" mode, keyed by its
    /// stable monotonic `client_id` (`1`, `2`, …). Opens popped out in its own
    /// OS window by default on desktop and supports docking, floating, and
    /// moving between windows like every other Studio tab.
    PlayClient(u64),
    /// A plugin's DockWidgetPluginGui (src/plugin_host/widgets_ui.rs: the
    /// slot number of its `edit_<plugin>_<id>` key).
    Plugin(u32),
    /// A programmable Renge addon's dockable panel, keyed by interned
    /// `"{addon_id}:{panel_id}"` (src/addons/host.rs).
    Addon(&'static str),
}

impl Tab {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::Viewport => "Viewport",
            Tab::Explorer => "Scene",
            Tab::Properties => "Inspector",
            Tab::Output => "Output",
            Tab::Drafts => "Drafts",
            Tab::Bytecode => "Bytecode",
            Tab::Docs => "Docs",
            Tab::AvatarSettings => "Character Settings",
            Tab::AnimationGraph => "Animation Graph",
            Tab::TerrainEditor => "Terrain Editor",
            Tab::Toolbox => "Toolbox",
            Tab::AssetManager if renge_account::standalone::STANDALONE => "Assets",
            Tab::AssetManager => "Asset Manager",
            Tab::FileSync => "File Sync",
            Tab::Assistant => "AI Assistant",
            Tab::Generator => "Material Generator",
            Tab::ControllerEmulator => "Controller Emulator",
            Tab::Profiler => "MicroProfiler",
            Tab::Script(_) => "Script",
            Tab::PlayClient(_) => "Play Client",
            Tab::Plugin(_) => "Plugin",
            Tab::Addon(id) => id,
        }
    }
}

/// Counters the self-test reads to know each panel was actually drawn.
#[derive(Default, Debug, Clone)]
pub struct HudStats {
    pub explorer_rows: usize,
    pub property_rows: usize,
    pub output_lines: usize,
    pub viewport_drawn: bool,
    pub viewport_layer: Option<egui::LayerId>,
    pub ribbon_rect: Option<egui::Rect>,
    pub ribbon_layer: Option<egui::LayerId>,
    pub toolbar_buttons: usize,
    pub status_drawn: bool,
}

pub struct Harness {
    pub run: RunHarness,
    pub selftest: Option<SelfTest>,
    /// `--ui-shots DIR`: pictures of the chrome (src/ui_shots.rs).
    pub ui_shots: Option<crate::ui_shots::UiShots>,
    /// `--open-classic ID|URL`: open that place from Classic once the session
    /// is checked.
    pub open_classic: Option<(u64, bool)>,
    pub team_create: Option<(u64, u64)>,
    pub team_create_read_only: bool,
    /// `--classic-picker TAB`: show File > Open from Classic on that tab.
    pub classic_picker: Option<crate::cloud_ui::PickerTab>,
    pub classic_settings: bool,
    /// `--action NAME@S` menu actions now due (run where the egui context is).
    pub ui_due: Vec<String>,
    /// `--overlays`: with --no-ui, keep the editor's view overlays (grid,
    /// selection, gizmos, hover, view cube, readouts) in Edit state.
    pub overlays: bool,
    /// `--plugin FILE` (repeatable) / `--plugins-dir DIR`: plugins loaded
    /// once the place is open; `--no-plugins`: none at all.
    pub plugin_files: Vec<PathBuf>,
    /// --installed-plugin ASSETID:FILE (loaded as cloud_<id>).
    pub installed_plugins: Vec<(u64, PathBuf)>,
    pub plugin_dirs: Vec<PathBuf>,
    pub no_plugins: bool,
    pub plugins_started: bool,
    /// `--addon DIR` (repeatable), `--with-addons`, `--no-addons`: Renge addon discovery overrides.
    pub addon_dirs: Vec<PathBuf>,
    pub with_addons: bool,
    pub no_addons: bool,
    /// `--device ID`: the Device Simulator shows that device
    /// (this run only).
    pub device: Option<String>,
    /// `--play-multi N`: start Server & Clients with `N` clients right after loading.
    pub start_play_multi: Option<usize>,
}

#[cfg(test)]
impl Harness {
    pub fn test_empty() -> Self {
        Self {
            run: RunHarness {
                shot_after: None,
                log_out: None,
                input: crate::run_harness::HarnessInput {
                    actions: Vec::new(),
                    pointer: None,
                    shift: false,
                    mods: egui::Modifiers::NONE,
                },
                started: renge_core::sim_clock::now(),
                held: 0.0,
                screenshot: None,
                screenshot_requested: false,
                start_play: false,
                camera: None,
                shots: Vec::new(),
                shot_next: 0,
                shot_lines: Vec::new(),
                from_play: false,
                play_started: None,
                play_game_time: None,
                frame_ms: Vec::new(),
                last_frame: None,
                no_ui: true,
                no_render: true,
                show_core_gui: false,
                show_core_gui_explicit: false,
                end_after: None,
                fail_on_error: false,
                result: None,
                end_value: None,
                run_frames: Vec::new(),
                run_last: None,
                run_playing: false,
                finished: false,
                bench: None,
                profile: None,
            },
            selftest: None,
            ui_shots: None,
            open_classic: None,
            team_create: None,
            team_create_read_only: false,
            classic_picker: None,
            classic_settings: false,
            ui_due: Vec::new(),
            overlays: false,
            plugin_files: Vec::new(),
            installed_plugins: Vec::new(),
            plugin_dirs: Vec::new(),
            no_plugins: true,
            plugins_started: false,
            addon_dirs: Vec::new(),
            with_addons: false,
            no_addons: true,
            device: None,
            start_play_multi: None,
        }
    }
}

use crate::game::Game;
use crate::run_harness::{RunHarness, frame_grid};
pub use crate::run_harness::{EXIT_CODE, HarnessAction, save_png};
use renge_render::camera::Camera;

/// Bounded backoff retry entry for textures and TexturePacks inside a
/// recently inserted model (whose child image assets may still be clearing
/// Classic moderation/propagation right after upload).
#[derive(Debug, Clone)]
pub struct PendingAssetRetry {
    pub ids: Vec<u64>,
    pub packs: Vec<u64>,
    pub attempt: u8,
    pub next_at: Instant,
}

const ASSET_RETRY_DELAYS_SECS: [u64; 5] = [2, 4, 8, 15, 30];

pub struct Editor {
    pub game: Game,
    pub tool: Tool,
    /// Native tool active before entering `Tool::Lock`, restored on exit.
    pub(crate) lock_return_tool: Option<Tool>,
    /// Classic dragger stem active before entering `Tool::Lock`, restored on exit.
    pub(crate) lock_return_dragger: Option<&'static str>,
    /// Native interactive Weld placement mode (matching Studio's
    /// `ConstraintTool.rengem`): `None` = inactive, `Some(None)` = waiting for
    /// `Part0`, `Some(Some(part0))` = waiting for `Part1`.
    pub weld_place: Option<Option<Ref>>,
    /// Model tab Collisions: handle moves / scales stop where parts would
    /// overlap (TransformHandlesImplementation._safelyTransformParts).
    pub collisions: bool,
    /// Model tab Join Surfaces: drops weld touching faces (JointPairs).
    pub join_surfaces: bool,
    /// Dragger modes: Physical (DraggerMovementMode.Physical) drags in the
    /// camera plane like Studio's IK dragger; Geometric rests on surfaces.
    pub physical_drag: bool,
    /// Snap to Parts (DraggerService.PartSnapEnabled): free drags snap the
    /// selection's edges / centre to the target face's (soft snaps).
    pub part_snap: bool,
    /// Use Bounding Boxes (DraggerService.UseBoundingBoxes): the part under
    /// the mouse is treated as its box when building the drop surface.
    pub use_bounding_boxes: bool,
    /// Align Dragged Objects (StudioService.AlignDraggedObjects): dropped
    /// selections turn to the nearest axis alignment of the target surface.
    pub align_dragged: bool,
    pub show_grid: bool,
    /// View > Show Wireframe Rendering: renders parts and terrain as wireframes.
    pub show_wireframe: bool,
    /// View > Show Welds (`Alt+W`): draws weld links between rigidly joined parts.
    pub show_welds: bool,
    /// View > Show Constraint Details (`Alt+D`): draws all constraints, limits,
    /// and attachment axes in the 3D viewport.
    pub show_constraint_details: bool,
    /// View > Draw On Top: renders constraint/attachment/weld adornments over
    /// scene geometry (depth test skipped when true).
    pub draw_constraints_on_top: bool,
    /// The scene alone in the 3D view, without the editor's own drawing (the
    /// ground grid, selection and hover boxes, handles, the drag box, the
    /// tool readout and axis compass): comparison captures (src/control.rs).
    pub clean_view: bool,
    pub(crate) viewport_fullscreen: crate::viewport_fullscreen::State,
    pub clipboard: Option<Vec<u8>>,
    /// True when the last `copy()` succeeded in publishing `application/x-renge-engine`
    /// to the OS clipboard (so the OS clipboard is authoritative over `self.clipboard`
    /// and we must not overwrite it with a plain-text placeholder).
    pub clipboard_in_os: bool,
    /// True when a synthetic empty `Event::Paste` injected for a custom-MIME
    /// `Ctrl+Shift+V` should trigger Paste Into even if Shift was released
    /// before the frame ran.
    pub pending_paste_into: bool,
    pub hover: Option<Ref>,
    pub(crate) hover_pick: crate::viewport::HoverPick,
    pub drag: Option<GizmoDrag>,
    /// Native 2D GUI gizmo drag state (src/gui_gizmo.rs).
    pub gui_gizmo: crate::gui_gizmo::GuiGizmoState,
    pub marquee: Option<egui::Pos2>,
    /// The selection when the box started (Shift / Ctrl add to it).
    pub marquee_base: Vec<Ref>,
    pub(crate) marquee_centres: crate::viewport::MarqueeCentres,
    /// Workspace attachments, bones, constraints, and welds cached by document revision.
    pub(crate) visible_attachments: crate::viewport::VisibleAttachments,
    /// Currently drawn pickable 3D adornment targets (Attachment, Bone, Constraint, Weld).
    pub(crate) adorn_picks: Vec<crate::viewport::AdornPick>,
    /// The Output panel's toolbar choices (src/output_panel.rs).
    pub output_view: crate::output_panel::OutputState,
    /// Dragging parts with the Select / Move tool (src/part_drag.rs).
    pub part_drag: Option<crate::part_drag::PartDrag>,
    /// Persistent per-chunk accelerated solid-terrain triangle cache for part dragging.
    pub(crate) drag_terrain_cache: crate::part_drag::DragTerrainCache,
    pub explorer: ExplorerState,
    pub props: PropertiesState,
    pub(crate) panel_cache: crate::panel_cache::Panels,
    /// The character builder window (Home / Avatar → Character).
    pub chars: crate::char_builder::CharBuilder,
    /// Places stored on Classic: File > Open from Classic, Save to Classic.
    pub cloud: crate::cloud_ui::CloudUi,
    pub(crate) custom_assets: crate::custom_assets_ui::CustomAssetsUi,
    pub(crate) asset_browser: crate::asset_browser::AssetBrowser,
    pub(crate) graph_window: crate::anim_graph::GraphWindow,
    pub steam: crate::steam_ui::SteamUi,
    /// File > Export Game (src/export_game.rs).
    pub(crate) export: crate::export_game::ExportUi,
    /// Per-place editor camera persistence (src/camera_store.rs).
    pub(crate) camera_state: crate::camera_store::CameraStateTracker,
    /// Local Auto-Recovery snapshots and startup crash recovery (src/autosave.rs).
    pub autosave: crate::autosave::AutoSaveState,
    pub(crate) account_destination: Option<crate::account_ui::Picker>,
    /// Explorer > Save / Export > Save to Classic… dialog (Model / Animation).
    pub save_to_classic: Option<crate::save_to_classic::SaveToClassicDialog>,
    /// Scripts to open (or focus) as editor tabs at the end of the frame.
    pub open_script: Vec<Ref>,
    /// Script tabs to close at the end of the frame.
    pub close_script: Vec<Ref>,
    document_tabs_reset: bool,
    pub scripts: crate::script_editor::ScriptTabs,
    /// Studio plugins in the edit DataModel (src/plugin_host).
    pub plugins: crate::plugin_host::PluginHost,
    /// Latched built-in plugin toggle and per-tool native/Classic choices.
    pub builtin_tools: renge_core::renge_settings::BuiltinToolChoices,
    /// Plugin toolbars / menus / shortcuts as the editor draws them
    /// (src/plugin_host/ui_ribbon.rs).
    pub plugin_bar: crate::plugin_host::ui_ribbon::PluginUi,
    /// Plugin dock widgets' panels, CoreGui over the edit viewport, and the
    /// edit-mode input plugins hear (src/plugin_host/widgets_ui.rs).
    pub plugin_ui: crate::plugin_host::widgets_ui::PluginUi,
    /// RENGE_CONTROL: the comparison-capture socket (src/control.rs).
    #[cfg(unix)]
    pub control: Option<crate::control::Control>,
    /// The built-in MCP server and its panel (src/mcp).
    pub mcp: crate::mcp::Mcp,
    /// Classic AI Assistant panel and agent loop (src/assistant).
    pub assistant: crate::assistant::Assistant,
    /// Dockable AI Generator panel (Material / 3D Mesh / Procedural / Texture).
    pub generator: crate::generator_panel::GeneratorPanel,
    /// File Sync: a project folder attached to the open place (src/file_sync).
    pub file_sync: crate::file_sync::FileSync,
    /// The Terrain Editor's tools and settings.
    pub terrain_ed: crate::terrain_editor::TerrainEditor,
    /// The Toolbox panel's state (src/toolbox), kept while it is hidden.
    pub toolbox: crate::toolbox::Toolbox,
    /// The Asset Manager panel's state (src/asset_manager), kept while hidden.
    pub asset_manager: crate::asset_manager::AssetManager,
    /// Bounded backoff retries for textures/packs inside recently inserted models
    /// whose child image assets may still be moderating on Classic.
    pub pending_asset_retries: Vec<PendingAssetRetry>,
    /// The MicroProfiler window while its tab is open (recording runs while
    /// it exists; dropping it stops recording).
    pub profiler: Option<renge_profiler_ui::ProfilerWindow>,
    /// This frame's Toolbox preview ViewportFrames (drawn with the GUI's).
    pub toolbox_vf: std::collections::HashMap<rbx_dom_weak::types::Ref, renge_render::render::vf::Request>,
    /// Physical key positions held (movement keys; src/keys.rs).
    /// Seconds the fly keys have been held / released (speed ramp).
    pub fly_held: f32,
    pub fly_idle: f32,
    /// Last wheel zoom: (cursor ray direction, hit distance) for the self-test.
    pub last_zoom: Option<(Vec3, Option<f32>)>,
    pub hud: HudStats,
    pub ui_rects: HashMap<&'static str, egui::Rect>,
    /// Test > Device Simulator: the simulated device and how it is shown.
    pub device_sim: crate::device_sim::DeviceSim,
    /// Screen positions of gizmo handles last frame (axis, sign) -> point.
    pub gizmo_points: Vec<(crate::viewport::Handle, egui::Pos2)>,
    /// Selection / hover outlines kept while nothing they depend on changes.
    pub outline_cache: std::cell::RefCell<crate::viewport::OutlineCache>,
    /// The selected parts and what the ribbon asks of them, for one
    /// document state and selection (SelectionInfo).
    pub selection_info: std::cell::RefCell<SelectionInfo>,
    /// The view selector's meshes for the current view.
    pub selector_cache: crate::viewport::SelectorCache,
    /// The hovered instance's outline parts, for (hover, journal end).
    pub hover_outline_refs: (Option<(rbx_dom_weak::types::Ref, u64, u64)>, Vec<rbx_dom_weak::types::Ref>),
    pub harness: Harness,
    pub last_frame: Instant,
    pub fps: f32,
    pub fps_counter: FpsCounter,
    pub sim_rate: f32,
    pub sim_rate_counter: SimRateCounter,
    pub confirm_discard: Option<PendingAction>,
    /// Deferred action waiting for an async save (Classic upload or Save As dialog)
    /// triggered from `confirm_discard`.
    pub confirm_saving: Option<PendingAfterSave>,
    /// Selection as of the last Explorer sync.
    pub last_selection: Vec<Ref>,
    /// CPU time of the last frame's update + draw submission (ms).
    pub last_work_ms: f32,
    /// The open project folder (files are the truth; src/project_sync.rs).
    pub project: Option<crate::project_sync::ProjectState>,
    /// A folder with several project files: (folder, the files) to choose from.
    pub project_choice: Option<(PathBuf, Vec<PathBuf>)>,
    /// File > Save as Project Folder… / Project Settings… (src/project_ui.rs).
    pub project_export: Option<crate::project_ui::ExportDialog>,
    pub project_settings: Option<crate::project_ui::SettingsDialog>,
    /// Studio plugins: the local / installed store, Manage Plugins, and the
    /// runtime they're handed to (src/plugin_store).
    pub plugin_store: crate::plugin_store::manager::PluginManager,
    /// Open / save file dialogs, run off the UI thread (src/file_dialog.rs).
    pub dialogs: crate::file_dialog::Dialogs,
    export_jobs: crate::export_progress::ExportJobs,
    /// Background raw asset export (Sound/Image/Mesh/Animation) completion channel.
    pending_asset_export: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// Studio's chrome: ribbon tab, run type, panel toggles, popups (src/studio_ui.rs).
    pub ui: crate::studio_ui::UiState,
    /// View > Screenshot waiting for the frame.
    pub pending_user_shot: Option<PathBuf>,
    /// The Start Page (src/start_page.rs): shown when nothing is open.
    pub start: crate::start_page::StartPage,
    /// File > Experience Settings (src/game_settings_ui.rs).
    pub game_settings: crate::game_settings_ui::GameSettingsState,
    /// Compact floating window for File > Character Settings (src/studio_panels.rs).
    pub avatar_settings_open: bool,
    /// Full Studio Collaborate window (src/collaborate_ui.rs).
    pub collaborate: crate::collaborate_ui::CollaborateState,
    /// Native Team Create Drafts panel state (src/drafts_panel.rs).
    pub drafts_panel: crate::drafts_panel::DraftsPanelState,
    /// Team Create 3D part commenting overlay & popover state (src/part_comments.rs).
    pub part_comments: crate::part_comments::PartCommentsState,
    /// Luau Bytecode inspector panel state (src/bytecode_panel.rs).
    pub bytecode_panel: crate::bytecode_panel::BytecodePanelState,
    pub docs: crate::doc_viewer::DocViewer,
    /// Requests switching to the main viewport tab.
    pub switch_to_viewport: bool,
    /// In-flight yielding Command Bar evaluations `(play_side, eval_id)`.
    pub(crate) command_evals: Vec<(Option<renge_engine::runtime::Side>, u64)>,
    pub(crate) command_eval_seq: u64,
    /// Background `.rengem`/`.rengemx` decode completions for `insert_model_file`.
    model_imports_tx: std::sync::mpsc::Sender<PendingModelImport>,
    model_imports_rx: std::sync::mpsc::Receiver<PendingModelImport>,
    pending_model_imports: usize,
}

struct PendingModelImport {
    path: PathBuf,
    parent: Ref,
    drop_target: Option<crate::toolbox::insert::Target>,
    doc_id: u64,
    result: Result<rbx_dom_weak::WeakDom, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitSaveKind {
    CloudUpload,
    SaveAsDialog,
}

#[derive(Debug, Clone)]
pub struct PendingAfterSave {
    doc_id: u64,
    action: PendingAction,
    kind: WaitSaveKind,
}

#[derive(Debug, Clone)]
pub enum PendingAction {
    New,
    Open(Option<PathBuf>),
    OpenFolder,
    /// A place from Classic: place id, a version (else the latest), and
    /// whether to take a local copy of a Team Create place.
    OpenCloud(u64, Option<u64>, bool),
    /// Join the live Team Create session for a place (from Manage Collaborators).
    JoinTeamCreate(renge_account::CloudOrigin),
    /// Join someone's editing session on Steam (src/steam_ui.rs).
    JoinSteamEdit(u64),
    /// Reconnect to a disconnected live Team Create session (from the status bar).
    ReconnectTeamCreate(u64, u64),
    /// File > Close Place: back to the Start Page.
    Close,
    Quit,
    /// File > Restart renge: a fresh process on the same place.
    Restart,
    /// Recover a crash-saved local Auto-Recovery file.
    RecoverAutoSave(Box<crate::autosave::RecoveryEntry>),
}

pub struct RengeApp {
    watchdog: crate::frame_watchdog::Watchdog,
    updater: crate::update::Updater,
    pub(crate) last_ui_frame: Option<Instant>,
    last_plugin_tick: Instant,
    plugins_ticked_between_frames: bool,
    /// The window's egui context, for the ticks run between frames.
    egui_ctx: Option<egui::Context>,
    last_hidden_tick: Instant,
    last_mcp_bg_tick: Instant,
    /// Last `renge_engine::theme::rev()` applied to `egui_ctx`.
    applied_theme_rev: u64,
    /// Last `crate::addons::font_config_rev()` applied to `egui_ctx`.
    applied_font_rev: u64,
    /// Last `studio_content::generation()` applied to `egui_ctx`.
    applied_studio_content_gen: u64,
    pub dock: DockState<Tab>,
    pub ed: Box<Editor>,
    /// Keeps the dock, window and view settings (src/layout_store.rs).
    layout: Option<crate::layout_store::Saver>,
    /// Panels popped out into their own windows, and where each panel was
    /// last docked (src/panels.rs).
    pub panels: crate::panels::Panels,
    /// Tracks docked panel edge fractions across frames so each panel retains
    /// its own size when switching between panels.
    dock_size_tracker: crate::panels::DockSizeTracker,
}

/// Studio's starting layout, from the placement table (src/panels.rs):
/// Explorer right, Properties under it, Output under the 3D view.
pub fn default_dock() -> DockState<Tab> {
    default_dock_for(renge_core::renge_settings::BuiltinToolChoices::default())
}

pub fn default_dock_for(choices: renge_core::renge_settings::BuiltinToolChoices) -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Viewport]);
    let none = HashMap::new();
    for &t in crate::editor_layout::active().starting_panels() {
        crate::panels::place(&mut dock, t, &none);
    }
    if !renge_account::standalone::STANDALONE && choices.use_native(renge_core::renge_settings::BuiltinTool::Toolbox) {
        crate::panels::place(&mut dock, Tab::Toolbox, &none);
    }
    dock
}

/// An allocated tree may contain empty slots, but a non-empty tree must have
/// a live root, every leaf must hold at least one tab, every split needs two
/// live children, and each live non-root node must belong to a split.
fn valid_dock_tree<T>(dock: &DockState<T>) -> bool {
    use egui_dock::{Node, NodeIndex, Surface};

    if !matches!(dock.iter_surfaces().next(), Some(Surface::Main(_))) {
        return false;
    }
    dock.iter_surfaces().filter_map(Surface::node_tree).all(|tree| {
        if tree.root_node().is_some_and(Node::is_empty) {
            return false;
        }
        tree.iter().enumerate().all(|(i, node)| {
            if node.is_empty() {
                return true;
            }
            if matches!(node, Node::Leaf(leaf) if leaf.tabs.is_empty()) {
                return false;
            }
            let index = NodeIndex(i);
            if index.parent().is_some_and(|p| !tree[p].is_parent()) {
                return false;
            }
            !node.is_parent()
                || (index.right().0 < tree.len()
                    && !tree[index.left()].is_empty()
                    && !tree[index.right()].is_empty())
        })
    })
}

fn discard_invalid_docks(layout: &mut crate::layout_store::Layout) {
    use crate::layout_store::{SavedPopped, SavedTab};
    use crate::panels::Home;

    if layout.dock.as_ref().is_some_and(|dock| !valid_dock_tree(dock)) {
        log::warn!("Ignoring an invalid saved dock tree; using the default panel layout");
        layout.dock = None;
    }
    layout.layout_docks.retain(|_, dock| valid_dock_tree(dock));
    layout.popped.retain(|window| valid_dock_tree(&window.dock));
    layout.homes.retain(|_, home| match home {
        Home::Topology(json) => serde_json::from_str::<DockState<SavedTab>>(json)
            .is_ok_and(|dock| valid_dock_tree(&dock)),
        Home::Window(json) => serde_json::from_str::<SavedPopped>(json)
            .is_ok_and(|window| valid_dock_tree(&window.dock)),
        _ => true,
    });
}

#[cfg(test)]
mod saved_dock_tests {
    use super::*;
    use crate::layout_store::{Layout, SavedTab};
    use crate::panels::Home;
    use egui_dock::{Node, NodeIndex};

    #[test]
    fn loading_discards_disconnected_panels_and_their_saved_topology() {
        let mut dock = DockState::new(vec![SavedTab::Viewport]);
        let tree = dock.main_surface_mut();
        let root = NodeIndex::root();
        let [_, side] = tree.split_right(root, 0.7, vec![SavedTab::Explorer]);
        tree.split_below(side, 0.5, vec![SavedTab::Properties]);
        assert!(valid_dock_tree(&dock));
        dock.main_surface_mut()[side] = Node::Empty;
        assert!(dock.find_tab(&SavedTab::Properties).is_some());

        let mut layout = Layout::default();
        layout.homes.insert("__topology".into(), Home::Topology(serde_json::to_string(&dock).unwrap()));
        layout.dock = Some(dock);
        layout.zoom = Some(1.25);
        discard_invalid_docks(&mut layout);
        assert!(layout.dock.is_none());
        assert!(!layout.homes.contains_key("__topology"));
        assert_eq!(layout.zoom, Some(1.25));
    }

    #[test]
    fn rejects_empty_leaf_and_empty_root_on_non_empty_tree() {
        let empty_leaf = DockState::<SavedTab>::new(vec![]);
        assert!(!valid_dock_tree(&empty_leaf));

        let mut empty_root = DockState::new(vec![SavedTab::Viewport]);
        empty_root.main_surface_mut()[NodeIndex::root()] = Node::Empty;
        assert!(!valid_dock_tree(&empty_root));
    }

    #[test]
    fn dock_tree_balance_promotes_subtree_trims_trailing_empty_and_clears_empty_root() {
        use egui_dock::{Split, Tree};

        for side in [Split::Left, Split::Right] {
            let root = NodeIndex::root();
            let mut initial = Tree::new(vec!["viewport"]);
            let [viewport, _] = initial.split_tabs(root, side, 0.4, vec!["temporary"]);
            initial.split_below(viewport, 0.6, vec!["output"]);
            let (output_before, _) = initial.find_tab(&"output").unwrap();
            initial.set_focused_node(output_before);

            let mapped = initial.filter_map_tabs(|tab| (*tab != "temporary").then_some(*tab));
            let mut retained = initial;
            retained.retain_tabs(|tab| *tab != "temporary");

            for mut tree in [mapped, retained] {
                assert!(!tree.iter().last().is_some_and(Node::is_empty));
                let (output, _) = tree.find_tab(&"output").unwrap();
                assert_eq!(tree.focused_leaf(), Some(output));
                tree.split_right(output, 0.5, vec!["properties"]);
                assert_eq!(tree.find_tab(&"viewport").unwrap().0, root.left());
                assert_eq!(tree.find_tab(&"properties").unwrap().0, root.right().right());
            }
        }

        let mut clear_me = Tree::new(vec!["a"]);
        clear_me.split_right(NodeIndex::root(), 0.5, vec!["b"]);
        clear_me.retain_tabs(|_| false);
        assert!(clear_me.is_empty());
        assert_eq!(clear_me.focused_leaf(), None);
    }
}

fn native_tab_enabled(tab: Tab, ed: &Editor) -> bool {
    use crate::plugin_host::builtin_suite;
    match tab {
        Tab::Toolbox => ed.native_tool_loaded(builtin_suite::TOOLBOX_ID),
        Tab::TerrainEditor => ed.native_tool_loaded(builtin_suite::TERRAIN_EDITOR_ID),
        Tab::AssetManager => ed.native_tool_loaded(builtin_suite::ASSET_MANAGER_ID),
        _ => true,
    }
}

fn strip_disabled_native_tabs(
    dock: &mut DockState<Tab>,
    panels: &mut crate::panels::Panels,
    ed: &Editor,
) {
    for tab in [Tab::Toolbox, Tab::TerrainEditor, Tab::AssetManager] {
        if !native_tab_enabled(tab, ed) {
            panels.take(dock, &tab);
        }
    }
}

impl RengeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        open: Option<PathBuf>,
        harness: Harness,
        demo: bool,
    ) -> Self {
        let wayland = {
            // (whether the cursor can truly lock: mouse_lock::platform_locks)
            use eframe::egui_wgpu::wgpu::rwh::{
                HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
            };
            if let Ok(dh) = cc.display_handle() {
                if let RawDisplayHandle::Wayland(w) = dh.as_raw() {
                    // SAFETY: winit's root display stays alive for the lifetime of the process.
                    unsafe {
                        crate::os_clipboard::init_wayland_display(w.display.as_ptr());
                        // Fallback in case RengeApp was constructed outside NativeLoop.
                        crate::wayland_dnd::init_wayland_display(w.display.as_ptr());
                    }
                    crate::wayland_dnd::set_egui_ctx(cc.egui_ctx.clone());
                }
            }
            if let Ok(wh) = cc.window_handle() {
                // Resizing also needs to work after switching from a native
                // title bar to an integrated one. The callback checks the current frame.
                if !harness.run.no_ui && crate::window_chrome::supports_integrated_frame() {
                    cc.egui_ctx.on_end_pass("window resize", std::sync::Arc::new(crate::window_chrome::resize));
                    #[cfg(windows)]
                    if let RawWindowHandle::Win32(win) = wh.as_raw() {
                        crate::window_chrome::windows::install(win.hwnd);
                    }
                }
                crate::wayland_dnd::init_native_window(wh.as_raw());
                Some(matches!(wh.as_raw(), RawWindowHandle::Wayland(_)))
            } else {
                None
            }
        };
        // A place opened at start is most often played: Play's CoreScripts
        // decode (and their first web answers arrive) while the place opens
        // and the first frames draw.
        if open.is_some() {
            renge_player::play::prefetch_for_play();
        }
        let mut app = Self::new_in(&cc.egui_ctx, cc.wgpu_render_state.clone(), wayland, open, harness, demo);
        app.ed.plugins.set_repaint_context(cc.egui_ctx.clone());
        app.ed.plugin_store.set_repaint_context(cc.egui_ctx.clone());
        app.ed.plugin_bar.icons.set_repaint_context(cc.egui_ctx.clone());
        renge_core::load_trace::mark("app created");
        app
    }


    /// The app on an egui context and (optional) wgpu device of its own:
    /// eframe's window (`new`) or the offscreen runner (src/offscreen.rs,
    /// `--headless`, no window; `--no-render`, no GPU).
    pub fn new_in(
        egui_ctx: &egui::Context,
        render_state: Option<egui_wgpu::RenderState>,
        wayland: Option<bool>,
        open: Option<PathBuf>,
        harness: Harness,
        demo: bool,
    ) -> Self {
        crate::studio_hooks::install();
        crate::addons::apply_fonts(egui_ctx);
        theme::apply(egui_ctx);
        // `ui.zoom` owns the zoom factor and the Ctrl+=/-/0 shortcuts. egui's
        // built-in keyboard zoom fired whenever ours didn't take the key, and
        // the per-frame sync snapped it back a frame later.
        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        crate::editor_chrome::configure(egui_ctx);
        renge_engine::mouse_lock::note_window(wayland);
        let builtin_tools = renge_core::renge_settings::BuiltinToolChoices::from_settings();
        let initial_tool = if builtin_tools.use_classic(renge_core::renge_settings::BuiltinTool::Draggers) {
            Tool::None
        } else {
            Tool::Select
        };
        let (model_imports_tx, model_imports_rx) = std::sync::mpsc::channel();
        if let Some(ref rs) = render_state {
            let info = rs.adapter.get_info();
            renge_core::log::set_gpu_info(
                &info.name,
                &format!("{:?}", info.backend),
                &info.driver,
                &info.driver_info,
            );
        }
        let mut ed = Box::new(Editor {
            game: Game::new(render_state),
            dialogs: crate::file_dialog::Dialogs::new(egui_ctx.clone()),
            export_jobs: Default::default(),
            pending_asset_export: None,
            tool: initial_tool,
            lock_return_tool: None,
            lock_return_dragger: None,
            weld_place: None,
            collisions: mech::COLLISIONS_ON_BY_DEFAULT,
            join_surfaces: mech::JOIN_SURFACES_ON_BY_DEFAULT,
            physical_drag: mech::PHYSICAL_DRAG_BY_DEFAULT,
            part_snap: mech::PART_SNAP_ON_BY_DEFAULT,
            use_bounding_boxes: mech::USE_BOUNDING_BOXES_BY_DEFAULT,
            align_dragged: mech::ALIGN_DRAGGED_BY_DEFAULT,
            show_grid: false,
            show_wireframe: false,
            show_welds: false,
            show_constraint_details: false,
            draw_constraints_on_top: true,
            clean_view: false,
            viewport_fullscreen: Default::default(),
            clipboard: None,
            clipboard_in_os: false,
            pending_paste_into: false,
            hover: None,
            hover_pick: Default::default(),
            drag: None,
            gui_gizmo: Default::default(),
            marquee: None,
            marquee_base: Vec::new(),
            marquee_centres: Default::default(),
            visible_attachments: Default::default(),
            adorn_picks: Vec::new(),
            output_view: Default::default(),
            part_drag: None,
            drag_terrain_cache: Default::default(),
            explorer: ExplorerState::default(),
            props: PropertiesState::default(),
            panel_cache: Default::default(),
            chars: Default::default(),
            cloud: crate::cloud_ui::CloudUi::new(),
            custom_assets: Default::default(),
            asset_browser: Default::default(),
            graph_window: Default::default(),
            steam: Default::default(),
            export: Default::default(),
            camera_state: Default::default(),
            autosave: crate::autosave::AutoSaveState::new(&harness),
            account_destination: None,
            save_to_classic: None,
            open_script: Vec::new(),
            close_script: Vec::new(),
            document_tabs_reset: false,
            scripts: Default::default(),
            plugins: Default::default(),
            builtin_tools,
            plugin_ui: Default::default(),
            plugin_bar: Default::default(),
            #[cfg(unix)]
            control: None,
            mcp: Default::default(),
            assistant: Default::default(),
            generator: Default::default(),
            file_sync: Default::default(),
            terrain_ed: Default::default(),
            toolbox: Default::default(),
            asset_manager: Default::default(),
            pending_asset_retries: Vec::new(),
            profiler: None,
            toolbox_vf: Default::default(),
            fly_held: 0.0,
            fly_idle: 0.0,
            last_zoom: None,
            hud: HudStats::default(),
            ui_rects: HashMap::new(),
            device_sim: crate::device_sim::DeviceSim::load(),
            gizmo_points: Vec::new(),
            outline_cache: Default::default(),
            hover_outline_refs: (None, Vec::new()),
            selector_cache: Default::default(),
            selection_info: Default::default(),
            harness,
            last_frame: Instant::now(),
            fps: 0.0,
            fps_counter: FpsCounter::default(),
            sim_rate: 0.0,
            sim_rate_counter: SimRateCounter::default(),
            confirm_discard: None,
            confirm_saving: None,
            last_selection: Vec::new(),
            last_work_ms: 0.0,
            project: None,
            project_choice: None,
            project_export: None,
            project_settings: None,
            plugin_store: crate::plugin_store::manager::PluginManager::new(
                crate::plugin_store::Store::open(crate::plugin_store::default_root(), crate::plugin_store::default_plugins_dir(), 0),
                Box::new(crate::plugin_store::runtime::HostBridge::default()),
            ),
            ui: crate::studio_ui::UiState::default(),
            pending_user_shot: None,
            start: Default::default(),
            game_settings: Default::default(),
            avatar_settings_open: false,
            collaborate: Default::default(),
            drafts_panel: Default::default(),
            part_comments: Default::default(),
            bytecode_panel: Default::default(),
            docs: Default::default(),
            switch_to_viewport: false,
            command_evals: Vec::new(),
            command_eval_seq: 0,
            model_imports_tx,
            model_imports_rx,
            pending_model_imports: 0,
        });
        ed.init_native_plugin_suite();
        ed.info(format!(
            "Renge Engine {} ready. Reflection database has {} classes.",
            env!("CARGO_PKG_VERSION"),
            doc::db().classes.len()
        ));
        let unseen_crashes = renge_core::crash::unseen_reports();
        for line in &unseen_crashes {
            ed.error(line.clone());
        }
        if !unseen_crashes.is_empty()
            && crate::layout_store::enabled(&ed.harness)
            && !ed.harness.run.no_ui
            && !renge_core::deterministic()
        {
            ed.ui.debug_report.note_unseen_crashes(unseen_crashes);
        }
        if ed.game.renderer.is_none() && !ed.harness.run.no_render {
            ed.error("No wgpu renderer available; the 3D viewport is disabled.");
        }
        let open_local = open.is_some();
        if let Some(path) = open {
            ed.open_path(path);
        } else if demo {
            ed.build_demo();
        }
        if !ed.harness.run.no_ui {
            ed.explorer.expand_defaults(&ed.game.doc);
        }
        // No UI: the scene alone (the comparison captures' clean view)
        // unless --overlays keeps the editor's overlays.
        if ed.harness.run.no_ui && !ed.harness.overlays {
            ed.clean_view = true;
        }
        // Custom devices (Manage devices) are a person's own: read only in
        // runs a person drives.
        if crate::layout_store::enabled(&ed.harness) {
            ed.device_sim.load_custom();
        }
        if let Some(id) = ed.harness.device.clone() {
            ed.device_sim.shown = true;
            ed.device_sim.select(Some(&id));
        }
        ed.ui.show_core_gui = ed.harness.run.show_core_gui;
        ed.game.show_core_gui = ed.harness.run.show_core_gui;
        if ed.harness.run.show_core_gui_explicit {
            // A flag for this run only: the layout keeps the default (or,
            // below, what it had saved).
            ed.ui.show_core_gui_saved = Some(true);
        }
        if ed.harness.selftest.is_some() {
            // Deterministic play-session timing for the scripted test.
            ed.game.fixed_dt = Some(1.0 / 60.0);
        }
        // RENGE_FIXED_DT=HZ (tests only): Play steps 1/HZ s a frame however
        // long frames take (with RENGE_GAME_CLOCK, probes timed by os.clock
        // see an unloaded machine).
        if let Some(hz) = std::env::var("RENGE_FIXED_DT").ok().and_then(|v| v.parse::<f32>().ok()).filter(|h| *h > 0.0) {
            ed.game.fixed_dt = Some(1.0 / hz);
        }
        // --fixed-dt (crates/renge-core/src/sim_clock.rs): the same fixed step, every clock on it.
        if let Some(dt) = renge_core::sim_clock::dt() {
            ed.game.fixed_dt = Some(dt);
        }
        if ((ed.harness.selftest.is_none() && ed.harness.run.bench.is_none())
            || std::env::var_os("RENGE_SESSION").is_some())
            && std::env::var_os("RENGE_NO_SESSION").is_none()
        {
            // The session (login keyring) is checked in the background, for
            // real playthroughs too (--screenshot): asset downloads and the
            // avatar. LoadAsset at Play start waits for the check. The
            // self-test and --bench opt in with RENGE_SESSION=1;
            // RENGE_NO_SESSION=1 keeps any run signed out.
            ed.game.account.restore();
        }
        if let Some((u, p)) = ed.harness.team_create {
            if ed.harness.team_create_read_only {
                ed.open_team_create_read_only(u, p);
            } else {
                ed.open_team_create(u, p);
            }
        }
        if let Some((p, copy)) = ed.harness.open_classic {
            ed.cloud.open_when_ready = Some((p, None, copy));
            let mut progress = crate::join_ui::JoinProgress::opening(p, None, copy);
            if let Some(entry) = ed.cloud.cache.recent().into_iter().find(|r| r.origin.place_id == p) {
                progress.name = entry.origin.name;
                progress.experience = entry.origin.experience;
            }
            ed.cloud.join = Some(progress);
        }
        ed.cloud.picker_when_ready = ed.harness.classic_picker;
        ed.cloud.settings_open = ed.harness.classic_settings;
        #[cfg(unix)]
        if let Ok(path) = std::env::var("RENGE_CONTROL") {
            match crate::control::Control::listen(&path) {
                Ok(c) => {
                    ed.control = Some(c);
                    ed.clean_view = true;
                }
                Err(e) => eprintln!("[control] can't listen on {path}: {e}"),
            }
        }
        if let Some([x, y, z, yaw, pitch]) = ed.harness.run.camera {
            ed.game.cam.pos = Vec3::new(x, y, z);
            ed.game.cam.yaw = yaw.to_radians();
            ed.game.cam.pitch = pitch.to_radians();
            ed.game.cam.focus = ed.game.cam.pos + ed.game.cam.forward() * 50.0;
        } else if ed.harness.run.bench.as_ref().is_some_and(|b| !b.play) {
            // Worst case for drawing: the whole place in view.
            ed.frame_all();
        }
        // Nothing local already loaded: show the Start Page (including while
        // `--open-classic` / `--team-create` is still checking the session and
        // downloading/joining, so the opening modal appears over the Start Page
        // instead of flashing an empty Untitled baseplate). Test and harness
        // runs (and RENGE_NO_START_PAGE=1) go straight to the editor.
        let plain = ed.harness.plain();
        // RENGE_START_PAGE=1 forces it (screenshots of the page itself).
        let forced = std::env::var_os("RENGE_START_PAGE").is_some();
        if !ed.harness.run.no_ui && (forced || (!open_local && !demo && plain && std::env::var_os("RENGE_NO_START_PAGE").is_none())) {
            ed.show_start_page();
            let page = std::env::var("RENGE_START_PAGE").unwrap_or_default();
            ed.start.open_page(&page);
        }
        // The last session's layout and view settings (plain runs only).
        crate::editor_layout::set_active(crate::editor_layout::wanted(&ed));
        let mut dock = default_dock_for(ed.builtin_tools);
        let mut layout = None;
        let mut panels = crate::panels::Panels::default();
        if !ed.harness.run.no_ui && crate::layout_store::enabled(&ed.harness) {
            let mut saved = crate::layout_store::load();
            if let Some(l) = &mut saved {
                discard_invalid_docks(l);
                l.apply(&mut ed);
                if ed.harness.run.show_core_gui_explicit {
                    ed.ui.show_core_gui_saved = Some(ed.ui.show_core_gui);
                    ed.ui.show_core_gui = ed.harness.run.show_core_gui;
                }
                if let Some(d) = crate::editor_layout::restore(l, crate::editor_layout::active()) {
                    dock = d;
                } else {
                    // Panels in their own windows stay there.
                    let windows: Vec<Tab> = l.popped.iter().flat_map(|w| w.dock.iter_all_tabs()).filter_map(|(_, t)| t.to_tab()).collect();
                    dock.retain_tabs(|t| !windows.contains(t));
                }
                ed.ui.layout_docks = l.layout_docks.clone();
                panels = l.panels(&dock);
            }
            layout = Some(crate::layout_store::Saver::new(saved.as_ref()));
            // (plugin widgets' restore state beside layout.json)
            crate::plugin_host::widgets_ui::set_persist_dir(Some(renge_core::paths::config().join("renge")));
        }
        ed.game.show_core_gui = ed.ui.show_core_gui;
        strip_disabled_native_tabs(&mut dock, &mut panels, &ed);
        // Comparison captures (src/control.rs) want the 3D view as big as the
        // other program's: the view alone, no Explorer / Properties / Output.
        #[cfg(unix)]
        if ed.control.is_some() && layout.is_none() {
            dock = DockState::new(vec![Tab::Viewport]);
        }
        // (--no-ui never shows the dock.)
        if ed.harness.run.no_ui {
            dock = DockState::new(vec![Tab::Viewport]);
        }
        // `--play` starts once the 3D view has its size (Camera.ViewportSize).
        RengeApp {
            watchdog: crate::frame_watchdog::Watchdog::new(egui_ctx.clone()),
            updater: crate::update::Updater::start(),
            last_ui_frame: None,
            last_plugin_tick: Instant::now(),
            plugins_ticked_between_frames: false,
            egui_ctx: None,
            last_hidden_tick: Instant::now(),
            last_mcp_bg_tick: Instant::now(),
            applied_theme_rev: theme::rev(),
            applied_font_rev: crate::addons::font_config_rev(),
            applied_studio_content_gen: renge_core::studio_content::generation(),
            dock,
            ed,
            layout,
            panels,
            dock_size_tracker: Default::default(),
        }
    }
}

// ------------------------------------------------------------------ logging

impl Editor {
    pub fn schedule_inserted_asset_retries(&mut self, ids: Vec<u64>, packs: Vec<u64>) {
        if ids.is_empty() && packs.is_empty() {
            return;
        }
        let next_at = Instant::now() + Duration::from_secs(ASSET_RETRY_DELAYS_SECS[0]);
        self.pending_asset_retries.push(PendingAssetRetry {
            ids,
            packs,
            attempt: 0,
            next_at,
        });
        if self.pending_asset_retries.len() > 64 {
            let excess = self.pending_asset_retries.len() - 64;
            self.pending_asset_retries.drain(0..excess);
        }
    }

    /// Clears any currently failed IDs/packs in `pending_asset_retries` before
    /// starting Play so Play mode retries freshly moderated mesh textures.
    pub fn flush_pending_asset_retries_for_play(&mut self) {
        if self.pending_asset_retries.is_empty() {
            return;
        }
        let mut all_ids = Vec::new();
        let mut all_packs = Vec::new();
        for entry in &self.pending_asset_retries {
            for &id in &entry.ids {
                if (self.game.assets.is_failed_id(id) || self.game.textures.is_failed_id(id))
                    && !all_ids.contains(&id)
                {
                    all_ids.push(id);
                }
            }
            for &pack in &entry.packs {
                if renge_render::matpack::is_surface_appearance_pack_failed(pack)
                    && !all_packs.contains(&pack)
                {
                    all_packs.push(pack);
                }
            }
        }
        let mut cleared = self.game.assets.retry_ids(&all_ids);
        cleared |= self.game.textures.retry_ids(&all_ids);
        for &pack in &all_packs {
            cleared |= renge_render::matpack::retry_surface_appearance_pack(pack);
        }
        if cleared {
            self.game.asset_gen += 1;
        }
    }

    pub fn tick_pending_asset_retries(&mut self, ctx: &egui::Context) {
        if self.pending_asset_retries.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut any_cleared = false;
        let mut earliest: Option<Instant> = None;
        let mut i = 0;
        while i < self.pending_asset_retries.len() {
            if now < self.pending_asset_retries[i].next_at {
                let t = self.pending_asset_retries[i].next_at;
                earliest = Some(earliest.map_or(t, |e| e.min(t)));
                i += 1;
                continue;
            }
            let failed_ids: Vec<u64> = self.pending_asset_retries[i]
                .ids
                .iter()
                .copied()
                .filter(|&id| {
                    self.game.assets.is_failed_id(id) || self.game.textures.is_failed_id(id)
                })
                .collect();
            let pending_ids = self.pending_asset_retries[i]
                .ids
                .iter()
                .any(|&id| self.game.assets.is_pending_id(id));
            let failed_packs: Vec<u64> = self.pending_asset_retries[i]
                .packs
                .iter()
                .copied()
                .filter(|&p| renge_render::matpack::is_surface_appearance_pack_failed(p))
                .collect();
            let pending_packs = self.pending_asset_retries[i]
                .packs
                .iter()
                .any(|&p| renge_render::matpack::is_surface_appearance_pack_pending(p));

            if failed_ids.is_empty() && failed_packs.is_empty() {
                if pending_ids || pending_packs {
                    let t = now + Duration::from_secs(1);
                    self.pending_asset_retries[i].next_at = t;
                    earliest = Some(earliest.map_or(t, |e| e.min(t)));
                    i += 1;
                } else {
                    self.pending_asset_retries.remove(i);
                }
                continue;
            }

            let mut cleared = self.game.assets.retry_ids(&failed_ids);
            cleared |= self.game.textures.retry_ids(&failed_ids);
            for &pack in &failed_packs {
                cleared |= renge_render::matpack::retry_surface_appearance_pack(pack);
            }
            any_cleared |= cleared;

            let next_attempt = self.pending_asset_retries[i].attempt + 1;
            if let Some(&delay_s) = ASSET_RETRY_DELAYS_SECS.get(next_attempt as usize) {
                let t = now + Duration::from_secs(delay_s);
                self.pending_asset_retries[i].attempt = next_attempt;
                self.pending_asset_retries[i].next_at = t;
                earliest = Some(earliest.map_or(t, |e| e.min(t)));
                i += 1;
            } else {
                self.pending_asset_retries.remove(i);
            }
        }
        if any_cleared {
            self.game.asset_gen += 1;
            ctx.request_repaint();
        } else if let Some(t) = earliest {
            ctx.request_repaint_after(
                t.saturating_duration_since(now)
                    .max(Duration::from_millis(250)),
            );
        }
    }

    pub fn push_log(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        renge_core::log::record_output(level, &text);
        match level {
            Level::Info | Level::System => log::info!(target: "renge::editor", "{text}"),
            Level::Warn => log::warn!(target: "renge::editor", "{text}"),
            Level::Error => log::error!(target: "renge::editor", "{text}"),
        }
        self.game.push_log(level, text);
        self.flush_output_changes();
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.push_log(Level::Info, text);
    }

    /// Studio's purple `MESSAGE_SYSTEM` Output line (save / publish / system notices).
    pub fn system(&mut self, text: impl Into<String>) {
        self.push_log(Level::System, text);
    }

    pub(crate) fn flush_output_changes(&mut self) {
        if std::mem::take(&mut self.game.log_cleared) {
            self.output_view.log_cleared();
        }
        let drained = std::mem::take(&mut self.game.log_drained);
        if drained != 0 {
            self.output_view.log_drained(drained);
        }
    }

    /// The plugin store's frame: startup loads, folder watching, Classic jobs;
    /// its lines go to Output.
    pub fn plugins_tick(&mut self) {
        if std::mem::take(&mut self.plugin_store.ui.import_local_requested) {
            let d = rfd::AsyncFileDialog::new()
                .set_title("Import Local Plugin(s)")
                .add_filter("Plugin", &["lua", "luau", "rengem", "rengemx", "rbxm", "rbxmx"]);
            self.dialogs.start_multi(crate::file_dialog::Purpose::ImportLocalPlugins, d);
        }
        let client = self.game.account.shared_client();
        let host_on = self.plugins.enabled();
        if let Some(b) = self.plugin_store.runtime.bridge() {
            b.host_enabled = host_on;
        }
        self.plugin_store.tick(client, self.game.frame_no);
        // The store's loads / unloads / reloads, applied to the host.
        let cmds = self.plugin_store.runtime.bridge().map(|b| std::mem::take(&mut b.cmds)).unwrap_or_default();
        for cmd in cmds {
            use crate::plugin_store::runtime::{host_source, RtCmd};
            match cmd {
                RtCmd::Load(src) => {
                    let known = self.plugin_store.runtime.bridge().and_then(|b| b.ids.get(&src.id).copied());
                    let host_path = |h: &crate::plugin_host::PluginHost, pid| {
                        h.loaded().into_iter().find(|i| i.id == pid).and_then(|i| i.source.path().map(|p| p.to_path_buf()))
                    };
                    let r = match known {
                        // Already loaded from the same path and not pending unload: keep running.
                        Some(pid)
                            if self.plugins.has_live_spec(pid)
                                && host_path(&self.plugins, pid).as_deref() == Some(src.path.as_path()) =>
                        {
                            Ok(pid)
                        }
                        Some(pid) => {
                            self.plugins.unload(pid);
                            host_source(&src).and_then(|h| self.plugins.load(h))
                        }
                        None => host_source(&src).and_then(|h| self.plugins.load(h)),
                    };
                    let b = self.plugin_store.runtime.bridge().unwrap();
                    match r {
                        Ok(pid) => {
                            b.ids.insert(src.id.clone(), pid);
                        }
                        Err(e) => {
                            b.ids.remove(&src.id);
                            b.loaded.retain(|l| *l != src.id);
                            self.push_log(Level::Error, format!("Plugin {} failed to load: {e}", src.id));
                        }
                    }
                }
                RtCmd::Reload(src) => {
                    let known = self.plugin_store.runtime.bridge().and_then(|b| b.ids.get(&src.id).copied());
                    let host_path = |h: &crate::plugin_host::PluginHost, pid| {
                        h.loaded().into_iter().find(|i| i.id == pid).and_then(|i| i.source.path().map(|p| p.to_path_buf()))
                    };
                    let r = match known {
                        // Same file (an edit): the host reads it again. (A
                        // subfolder .lua is an in-memory tree: no path, so
                        // it is loaded anew below.)
                        Some(pid) if host_path(&self.plugins, pid).as_deref() == Some(src.path.as_path()) => {
                            self.plugins.reload(pid);
                            Ok(pid)
                        }
                        // Another file (an update) or an in-memory tree: unload, load anew.
                        Some(pid) => {
                            self.plugins.unload(pid);
                            host_source(&src).and_then(|h| self.plugins.load(h))
                        }
                        None => host_source(&src).and_then(|h| self.plugins.load(h)),
                    };
                    let b = self.plugin_store.runtime.bridge().unwrap();
                    match r {
                        Ok(pid) => {
                            b.ids.insert(src.id.clone(), pid);
                        }
                        Err(e) => {
                            b.ids.remove(&src.id);
                            b.loaded.retain(|l| *l != src.id);
                            self.push_log(Level::Error, format!("Plugin {} failed to load: {e}", src.id));
                        }
                    }
                }
                RtCmd::Unload(id) => {
                    if let Some(pid) = self.plugin_store.runtime.bridge().and_then(|b| b.ids.remove(&id)) {
                        self.plugins.unload(pid);
                    }
                }
            }
        }
        for l in std::mem::take(&mut self.plugin_store.lines) {
            let level = match l.level {
                crate::plugin_store::watcher::Level::Info => Level::Info,
                crate::plugin_store::watcher::Level::Warn => Level::Warn,
                crate::plugin_store::watcher::Level::Error => Level::Error,
                crate::plugin_store::watcher::Level::System => Level::System,
            };
            self.push_log(level, l.text);
        }
    }

    /// Manage Plugins, permission prompts, Publish as Plugin (and Customize Shortcuts).
    fn plugin_manager_ui(&mut self, ctx: &egui::Context) {
        let client = self.game.account.shared_client();
        let suite_dir = crate::plugin_host::source::renge_suite_plugins_dir();
        // (reads the plugins' folder: not every frame while the window is closed)
        let suite = if self.plugin_store.ui.open { self.suite_items() } else { Vec::new() };
        let actions = crate::plugin_store::ui::show_with_suite(
            ctx,
            &mut self.plugin_store,
            client,
            suite_dir.as_deref(),
            &suite,
        );
        if !actions.is_empty() {
            self.apply_suite_actions(actions);
        }
    }

    pub fn plugins_ui(&mut self, ctx: &egui::Context) {
        self.plugin_manager_ui(ctx);
        // Plugin menus (ShowAsync), Customize Shortcuts, bound plugin keys.
        self.plugin_popups(ctx);
        self.customize_shortcuts_window(ctx);
        self.plugin_shortcut_keys(ctx);
        // Dialogs plugins opened (src/plugin_host/prompts.rs).
        crate::plugin_host::prompts::ui(ctx, &self.game.doc);
        // Explorer > Save / Export > Save to Classic… dialog.
        if let Some(dlg) = self.save_to_classic.as_mut() {
            match dlg.show(ctx, egui::Id::new("explorer_save_to_classic")) {
                crate::save_to_classic::DialogEvent::Closed => {
                    self.save_to_classic = None;
                }
                crate::save_to_classic::DialogEvent::Published { kind, asset_id, .. } => {
                    self.push_log(
                        Level::Info,
                        format!(
                            "Saved {} to Classic: rbxassetid://{asset_id}",
                            kind.label().to_ascii_lowercase()
                        ),
                    );
                }
                crate::save_to_classic::DialogEvent::Failed(err) => {
                    self.error(format!("Save to Classic failed: {err}"));
                }
                crate::save_to_classic::DialogEvent::Open
                | crate::save_to_classic::DialogEvent::Submitted => {}
            }
        }
    }
    pub fn warn(&mut self, t: impl Into<String>) {
        self.push_log(Level::Warn, t)
    }
    pub fn error(&mut self, t: impl Into<String>) {
        self.push_log(Level::Error, t)
    }
}

// ------------------------------------------------------------------ actions

impl Editor {
    pub(crate) fn camera_place_key(&self) -> Option<String> {
        let project_file = self.project.as_ref().map(|p| p.file.as_path());
        crate::camera_store::place_key(&self.game.doc, project_file)
    }

    pub(crate) fn flush_camera_state(&mut self) {
        if self.game.play.is_some() || self.place_loading() {
            return;
        }
        let active = crate::camera_store::enabled(&self.harness);
        let key = self.camera_place_key();
        self.camera_state.flush(active, key, &self.game.cam, false);
    }

    pub(crate) fn save_camera_state_now(&mut self) {
        if self.game.play.is_some() {
            return;
        }
        let active = crate::camera_store::enabled(&self.harness);
        let key = self.camera_place_key();
        self.camera_state.flush(active, key, &self.game.cam, true);
    }

    pub(crate) fn tick_camera_state(&mut self) {
        if self.game.play.is_some()
            || self.place_loading()
            || self.game.cam.view_transition.is_some()
        {
            return;
        }
        let active = crate::camera_store::enabled(&self.harness);
        let key = self.camera_place_key();
        self.camera_state.tick(active, key, &self.game.cam);
    }

    fn restore_camera_for_doc(&mut self) {
        let key = self.camera_place_key();
        let restored = crate::camera_store::enabled(&self.harness)
            && key
                .as_deref()
                .and_then(crate::camera_store::load)
                .is_some_and(|saved| saved.apply(&mut self.game));
        if !restored && !self.game.use_saved_camera() {
            self.frame_all();
        }
        self.camera_state.anchor(key, &self.game.cam);
    }

    pub fn set_document(&mut self, doc: Document) {
        self.flush_clip_scene();
        self.flush_camera_state();
        self.autosave.on_document_closed();
        self.confirm_saving = None;
        self.reset_cloud_save_dialogs();
        self.game_settings.reset_for_new_place();
        // Another document closes the open project (open_project sets it again).
        self.project = None;
        crate::project_config::set_active(None);
        self.document_tabs_reset = true;
        self.switch_to_viewport = true;
        self.ui.play_inspect_pinned = false;
        self.ui.insert_popup = None;
        self.props.number_seq_editor = None;
        self.props.color_seq_editor = None;
        self.props.ref_pick = None;
        self.props.clear_pending_decal_replaces();
        self.weld_place = None;
        self.part_comments.reset_for_document();
        self.last_selection.clear();
        self.marquee_base.clear();
        self.ui.dock_moves.clear();
        self.ui.panel_requests.retain(|(tab, _)| !matches!(tab, Tab::Script(_)));
        self.game.cancel_play_start();
        self.game.doc = doc;
        renge_engine::bytecode_cache::prewarm_doc(&self.game.doc);
        // Keep Classic-Place-Id in sync with the active document so opening a
        // template or new place does not retain a stale cloud place ID.
        if std::env::var_os("RENGE_PLACE_CONTEXT").is_none() {
            let place_id = self
                .game
                .doc
                .cloud
                .as_ref()
                .map(|c| c.place_id)
                .or_else(|| {
                    self.game
                        .doc
                        .path
                        .as_deref()
                        .and_then(|p| p.parent())
                        .map(|d| d.join("origin.json"))
                        .and_then(|o| std::fs::read_to_string(o).ok())
                        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                        .and_then(|v| v.get("place_id")?.as_u64())
                })
                .unwrap_or(0);
            renge_account::session::set_place_context(place_id);
        }
        self.game.edit_audio.reset();
        self.game.reset_place_caches();
        renge_core::assets::prescan_document_assets(&self.game.doc);
        self.drag = None;
        self.hover = None;
        self.open_script.clear();
        self.scripts = Default::default();
        self.bytecode_panel.clear();
        self.explorer = ExplorerState::default();
        self.explorer.expand_defaults(&self.game.doc);
        self.restore_camera_for_doc();
        // Plugins run in the place that's open: the
        // old place's go, the new place gets them all.
        self.plugin_store.on_place_opened();
        self.builtin_tools = renge_core::renge_settings::BuiltinToolChoices::from_settings();
        self.native_plugins_on_place_changed();
        self.sync_native_builtins();
        if self.native_tool_loaded(crate::plugin_host::builtin_suite::DRAGGERS_ID) && self.tool == Tool::None {
            self.tool = Tool::Select;
        }
        if self.harness.plugins_started && !self.harness.no_plugins {
            self.plugins.replace_builtins(self.builtin_tools);
            if self.builtin_tools.use_classic(renge_core::renge_settings::BuiltinTool::ViewSelector) {
                self.plugins.wake_plugin_by_name("ViewSelector");
            }
        }
    }


    // Treat Files / Open With like a desktop drop. A model belongs in
    // the open place and must not go through the discard-and-replace path.
    #[cfg(any(target_os = "macos", test))]
    fn open_dropped_file(&mut self, path: PathBuf) {
        if !self.start.visible && matches!(Document::kind_for(&path), Some((DocKind::Model, _))) {
            if !self.refuse_during_play("insert a model") {
                self.insert_model_file(path);
            }
        } else {
            self.request(PendingAction::Open(Some(path)));
        }
    }

    /// Opens a standalone Classic model (`.rengem` / `.rengemx`) inside a fresh
    /// Baseplate place's `Workspace` so its instances live in Workspace like
    /// normal models instead of directly under `DataModel` alongside services.
    fn open_model_dom_in_new_place(&mut self, display_name: &str, mut model_dom: rbx_dom_weak::WeakDom) {
        let roots = model_dom.root().children().to_vec();
        crate::toolbox::insert::pose_rigs(&mut model_dom, &roots);
        let mut doc = crate::start_page::templates::baseplate();
        let stem = std::path::Path::new(display_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(stem) = stem {
            doc.title = stem.to_string();
        }
        let ws = doc.workspace().unwrap_or_else(|| doc.dom.root_ref());
        let refs = doc.try_paste_dom(model_dom, ws, "Insert from file");
        doc.clear_history();
        let rev = doc.place_revision;
        doc.mark_saved_at(rev);
        renge_core::load_trace::mark("document built");
        self.set_document(doc);
        if refs.is_empty() {
            self.warn(format!("{display_name}: file contained no objects"));
        } else {
            if let Some(ws) = self.game.doc.workspace() {
                self.explorer.expanded.insert(ws);
            }
            self.select(refs.clone());
            self.game.scene.sync(&mut self.game.doc);
            if let Some((mn, mx)) = self.selection_bounds() {
                self.game.cam.frame((mn + mx) * 0.5, (mx - mn).length() * 0.5);
                self.game.cam.mode = renge_render::camera::CameraMode::Orbit;
            }
            let n = self.game.doc.dom.descendants().count();
            renge_core::load_trace::mark(&format!("opened ({n} instances)"));
            self.info(format!(
                "Opened model {display_name} into World ({} object(s))",
                refs.len()
            ));
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        // File > Recent remembers what a person opens (not test runs).
        let harness = self.harness.run.screenshot.is_some()
            || self.harness.selftest.is_some()
            || self.harness.run.bench.is_some()
            || self.harness.ui_shots.is_some();
        if !harness && path.exists() {
            if let Some(old) = crate::studio_ui::remember_recent(&mut self.ui, &path) {
                self.start.forget_file_preview(&old);
            }
        }
        // A copy downloaded from Classic (places/<id>/origin.json beside it):
        // assets are asked for in that place's context, as when opened from
        // Classic. RENGE_PLACE_CONTEXT (harness) wins.
        if std::env::var_os("RENGE_PLACE_CONTEXT").is_none() {
            let origin = path.parent().map(|d| d.join("origin.json"));
            let place = origin
                .and_then(|o| std::fs::read_to_string(o).ok())
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v.get("place_id")?.as_u64())
                .unwrap_or(0);
            renge_account::session::set_place_context(place);
        }
        // A project folder, or a project file itself.
        if path.is_dir() {
            return self.open_folder(path, false);
        }
        if crate::project::name_of(&path).ends_with(".project.json") {
            return self.open_project(&path);
        }
        if matches!(Document::kind_for(&path), Some((DocKind::Model, _))) {
            let decoded = std::fs::read(&path)
                .map_err(|e| format!("{}: {e}", path.display()))
                .and_then(|bytes| {
                    #[allow(unused_mut)]
                    let mut dom = Document::decode(&bytes)?;
                    drop(bytes);
                    Ok(dom)
                });
            match decoded {
                Ok(model_dom) => {
                    let label = path.display().to_string();
                    self.open_model_dom_in_new_place(&label, model_dom);
                }
                Err(e) => {
                    let msg = format!("Could not open {}: {e}", path.display());
                    self.start.open_error = Some(msg.clone());
                    self.error(msg);
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                }
            }
            return;
        }
        match Document::open(&path) {
            Ok(d) => {
                let n = d.dom.descendants().count();
                renge_core::load_trace::mark("document built");
                self.set_document(d);
                self.queue_file_preview(&path);
                renge_core::load_trace::mark(&format!("opened ({n} instances)"));
                self.info(format!("Opened {} ({n} instances)", path.display()));
            }
            Err(e) => {
                let msg = format!("Could not open {}: {e}", path.display());
                self.start.open_error = Some(msg.clone());
                self.error(msg);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
            }
        }
    }


    /// A project folder: its project file (asks which one when there are
    /// several and `ask`, else default.project.json or the first).
    pub fn open_folder(&mut self, dir: PathBuf, ask: bool) {
        let files = crate::project::project_files(&dir);
        match files.len() {
            0 => self.error(format!("{} has no *.project.json", dir.display())),
            1 => self.open_project(&files[0].clone()),
            _ if ask => self.project_choice = Some((dir, files)),
            _ => self.open_project(&files[0].clone()),
        }
    }

    pub fn open_project(&mut self, file: &std::path::Path) {
        match crate::project_sync::open(file) {
            Ok((doc, mut st)) => {
                let n = doc.dom.descendants().count();
                let warnings = std::mem::take(&mut st.warnings);
                let place = st
                    .place
                    .as_ref()
                    .map(|p| format!(", place {}", p.display()))
                    .unwrap_or_else(|| ", no place file (an empty DataModel under it)".into());
                let synced = st.map.len();
                self.set_document(doc);
                crate::project_config::set_active(Some(st.config.clone()));
                self.project = Some(st);
                if self.game.doc.path.is_none() {
                    self.restore_camera_for_doc();
                }
                self.info(format!(
                    "Opened project \"{}\" from {} ({n} instances, {synced} from files{place})",
                    self.project.as_ref().map(|p| p.name.as_str()).unwrap_or(""),
                    file.display()
                ));
                for w in warnings.iter().take(20) {
                    self.warn(format!("Project: {w}"));
                }
                if warnings.len() > 20 {
                    self.warn(format!("Project: {} more warnings", warnings.len() - 20));
                }
            }
            Err(e) => self.error(format!("Could not open project {}: {e}", file.display())),
        }
    }

    /// Once a frame: edits to synced instances go to their files, and files
    /// changed on disk come into the place (in edit mode; during Play they
    /// wait until Play stops).
    pub fn project_tick(&mut self) {
        let Some(mut st) = self.project.take() else { return };
        let playing = self.game.play.is_some();
        if !playing && self.game.doc.id == st.doc_id {
            st.write_back(&mut self.game.doc);
        }
        if let Some(changed) = st.poll_disk() {
            if playing {
                st.reapply_after_play = true;
            } else if self.game.doc.id == st.doc_id {
                let n = st.reconcile(&mut self.game.doc);
                if n > 0 {
                    st.sourcemap_dirty = true;
                    let mut names: Vec<String> = changed
                        .iter()
                        .filter_map(|p| p.strip_prefix(&st.root).ok().map(|x| x.display().to_string()))
                        .collect();
                    names.sort();
                    names.truncate(4);
                    self.info(format!("Project: {n} instance(s) updated from disk ({})", names.join(", ")));
                }
            }
        }
        if !playing && st.reapply_after_play && self.game.doc.id == st.doc_id {
            st.reapply_after_play = false;
            let n = st.reconcile(&mut self.game.doc);
            self.info(format!("Project: {n} instance(s) updated from files changed during Play"));
        }
        if !st.log.is_empty() {
            st.sourcemap_dirty = true;
        }
        if st.sourcemap_dirty && !playing && self.game.doc.id == st.doc_id {
            st.update_sourcemap(&self.game.doc);
        }
        for l in std::mem::take(&mut st.log) {
            self.info(format!("Project: {l}"));
        }
        for w in std::mem::take(&mut st.warnings) {
            self.warn(format!("Project: {w}"));
        }
        self.project = Some(st);
    }

    /// Ctrl+S with a project: synced instances are already in their files;
    /// the place file is written only when something outside the mapped
    /// paths changed (so an untouched project saves nothing).
    pub(crate) fn save_project(&mut self) {
        if self.refuse_during_play("save") {
            return;
        }
        let Some(mut st) = self.project.take() else { return };
        if self.game.play.is_none() {
            st.write_back(&mut self.game.doc);
        }
        let dirty = st.place_dirty;
        let place = st.place.clone();
        self.project = Some(st);
        match (dirty, place) {
            (false, _) => self.system("No changes to the place detected. Did not save."),
            (true, Some(p)) => {
                self.save_to(p);
                if let Some(st) = self.project.as_mut() {
                    st.place_dirty = self.game.doc.dirty();
                }
            }
            (true, None) => self.save_as(),
        }
    }

    pub fn open_folder_dialog(&mut self) {
        use crate::file_dialog::{Kind, Purpose};
        self.dialogs.start(Purpose::OpenFolder, rfd::AsyncFileDialog::new(), Kind::PickFolder);
    }

    /// A file dialog closed: act on its answer.
    pub fn poll_file_dialogs(&mut self) {
        use crate::file_dialog::Purpose;
        if let Some(rx) = self.pending_asset_export.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.pending_asset_export = None;
                    self.info(msg);
                }
                Ok(Err(err)) => {
                    self.pending_asset_export = None;
                    self.error(err);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_asset_export = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some((purpose, paths)) = self.dialogs.poll_multi() {
            if !paths.is_empty() {
                match purpose {
                    Purpose::AssetManagerImport => self.asset_manager_import_files(paths),
                    Purpose::AssistantAttach => self.assistant_attach_files(paths),
                    Purpose::ImportLocalPlugins => {
                        let mut imported: Vec<String> = Vec::new();
                        let mut last_err: Option<String> = None;
                        for src in paths {
                            let name = src
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "plugin.rengem".to_string());
                            let mut clean: String = name
                                .chars()
                                .map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c })
                                .collect();
                            let bytes = match std::fs::read(&src) {
                                Ok(b) => b,
                                Err(e) => {
                                    let msg = format!("Import Local Plugin ({name}): {e}");
                                    self.error(msg.clone());
                                    last_err = Some(msg);
                                    continue;
                                }
                            };
                            let ext_lower = std::path::Path::new(&clean)
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(str::to_ascii_lowercase);
                            let has_known_ext = matches!(
                                ext_lower.as_deref(),
                                Some("lua" | "luau" | "rengem" | "rengemx")
                            );
                            if !has_known_ext {
                                // Reject explicit non-plugin extensions (e.g. .obj, .fbx, .glb, .png)
                                // instead of silently saving UTF-8 .obj/.mtl files as `.lua` plugins.
                                if let Some(ext) = ext_lower.as_deref() {
                                    let msg = if renge_core::asset_import::is_supported_import_ext(ext) {
                                        format!(
                                            "Not a plugin ({name}) — use Import File / Animation… for .{ext} assets"
                                        )
                                    } else {
                                        format!(
                                            "Import Local Plugin: {name} is not a .lua, .luau, .rengem, or .rengemx file"
                                        )
                                    };
                                    self.error(msg.clone());
                                    last_err = Some(msg);
                                    continue;
                                }
                                // Only sniff extensionless SAF/content files.
                                let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
                                let trimmed = trimmed
                                    .iter()
                                    .position(|b| !b.is_ascii_whitespace())
                                    .map_or(&[][..], |i| &trimmed[i..]);
                                if renge_core::file_types::is_binary(&trimmed) {
                                    clean.push_str(".rengem");
                                } else if renge_core::file_types::is_model(&trimmed) {
                                    clean.push_str(".rengemx");
                                } else if !trimmed.is_empty()
                                    && !trimmed.contains(&0)
                                    && std::str::from_utf8(trimmed).is_ok()
                                {
                                    clean.push_str(".lua");
                                } else {
                                    let msg = format!(
                                        "Import Local Plugin: {name} is not a .lua, .luau, .rengem, or .rengemx file"
                                    );
                                    self.error(msg.clone());
                                    last_err = Some(msg);
                                    continue;
                                }
                            }
                            let dest = self.plugin_store.store.plugins_dir.join(&clean);
                            match self.plugin_store.save_local(&dest, &bytes) {
                                Ok(_) => {
                                    self.info(format!("Imported local plugin: {clean}"));
                                    imported.push(clean);
                                }
                                Err(e) => {
                                    let msg = format!("Import Local Plugin ({name}): {e}");
                                    self.error(msg.clone());
                                    last_err = Some(msg);
                                }
                            }
                        }
                        if !imported.is_empty() {
                            let msg = if let Some(err) = last_err {
                                format!("Imported: {} (some failed: {err})", imported.join(", "))
                            } else {
                                format!("Imported local plugin: {}", imported.join(", "))
                            };
                            self.plugin_store.ui.import_status = Some((msg, false));
                        } else if let Some(err) = last_err {
                            self.plugin_store.ui.import_status = Some((err, true));
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some((purpose, path)) = self.dialogs.poll() else {
            return;
        };
        let Some(path) = path else {
            if purpose == Purpose::SaveAs && self.confirm_saving.as_ref().is_some_and(|p| p.kind == WaitSaveKind::SaveAsDialog) {
                self.confirm_saving = None;
            }
            return;
        };
        match purpose {
            Purpose::OpenPlace => {
                if !self.start.visible && matches!(Document::kind_for(&path), Some((DocKind::Model, _))) {
                    if !self.refuse_during_play("insert a model") {
                        self.insert_model_file(path);
                    }
                } else {
                    self.open_path(path);
                }
            }
            Purpose::OpenFolder => self.open_folder(path, true),
            Purpose::SaveAs => {
                let mut target = path;
                if Document::kind_for(&target).is_none() {
                    let ext = match self.game.doc.kind {
                        renge_core::doc::DocKind::Place => "renge",
                        renge_core::doc::DocKind::Model => "rengem",
                    };
                    let mut os = target.into_os_string();
                    os.push(".");
                    os.push(ext);
                    target = PathBuf::from(os);
                }
                self.save_to(target);
            }
            Purpose::SaveScript { document, script } => {
                if self.game.doc.id == document {
                    self.export_script_to(script, path);
                } else {
                    self.warn("The place changed; script export canceled.");
                }
            }
            Purpose::InsertModel => self.insert_model_file(path),
            Purpose::SaveSelection { selection, document } => {
                if self.game.doc.id != document {
                    self.error("Model export cancelled: document changed");
                } else {
                    self.start_export(selection, path, crate::export_progress::Format::Classic);
                }
            }
            Purpose::ExportObj { selection, document } => {
                if self.game.doc.id != document { self.error("OBJ export cancelled: document changed"); }
                else { self.start_export(selection, path, crate::export_progress::Format::Obj); }
            }
            Purpose::ExportGltf { selection, document } => {
                if self.game.doc.id != document { self.error("glTF export cancelled: document changed"); }
                else { self.start_export(selection, path, crate::export_progress::Format::Gltf); }
            }
            Purpose::ExportBundle { selection, document } => {
                if self.game.doc.id != document { self.error("ZIP export cancelled: document changed"); }
                else { self.start_export(selection, path, crate::export_progress::Format::Bundle); }
            }
            Purpose::ExportAssetFile { uri, unwrap_decal } => {
                {
                    let doc_dir = self.game.doc.path.as_deref().and_then(std::path::Path::parent).map(std::path::Path::to_path_buf);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = self.dialogs.ctx.clone();
                    self.pending_asset_export = Some(rx);
                    self.info(format!("Exporting asset to '{}'…", path.display()));
                    let _ = std::thread::Builder::new()
                        .name("asset-export".into())
                        .spawn(move || {
                            let res = renge_core::asset_import::resolve_exportable_asset_bytes(
                                &uri,
                                doc_dir.as_deref(),
                                unwrap_decal,
                                true,
                            )
                            .and_then(|bytes| {
                                std::fs::write(&path, &bytes)
                                    .map_err(|e| format!("Could not write '{}': {e}", path.display()))?;
                                Ok(format!("Exported '{}' ({} bytes)", path.display(), bytes.len()))
                            });
                            let _ = tx.send(res);
                            if let Some(c) = ctx {
                                c.request_repaint();
                            }
                        });
                }
            }
            Purpose::SaveLocalPlugin(sel) => {
                self.game.doc.selection = sel;
                self.save_local_plugin_to(path);
            }
            Purpose::ImportLocalPlugins => {}
            Purpose::ImportAnimation => self.import_animation_file(path),
            Purpose::MaterialPicture(map) => self.material_picture(map, &path),
            Purpose::ExportIcon => self.export_icon_picked(&path),
            Purpose::ExportGame => self.export_game_to(path),
            Purpose::ExportPlayer(platform) => self.export_player_picked(platform, path),
            Purpose::TerrainImage { height } => self.load_import_image(path, height),
            Purpose::NativePlugin { plugin_id, tag } => {
                self.native_plugin_handle_file(&plugin_id, &tag, path)
            }
            Purpose::FileSyncProject => self.file_sync.pick = path.display().to_string(),
            Purpose::ProjectParent => {
                if let Some(d) = self.project_export.as_mut() {
                    d.parent = path.display().to_string();
                }
            }
            Purpose::AssetManagerImport => self.asset_manager_import_files(vec![path]),
            Purpose::TemplateAdd | Purpose::TemplateThumb(_) | Purpose::TemplateReplace(_) => self.start_template_file(&purpose, path),
            Purpose::GameSettingsIcon => self.game_settings_picked_image(true, path),
            Purpose::GameSettingsThumbnail => self.game_settings_picked_image(false, path),
            Purpose::AssistantAttach => self.assistant_attach_files(vec![path]),
            Purpose::GeneratorImage => {
                if let Ok(bytes) = std::fs::read(&path) {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("image.png")
                        .to_string();
                    self.generator_attach_image_bytes(name, bytes);
                }
            }
        }
    }

    /// File > New / Ctrl+N: Studio's Baseplate template as Studio opens it
    /// (start_page/templates.rs), its editor camera at the template's saved
    /// Camera.
    /// While Play or Run is going the shown document is the running game's
    /// copy, not the place: saving would write the game's state (anything a
    /// script made) over the place file, and New / Open would replace it.
    /// Studio disables these during a playtest; refuse them here so every
    /// route (menus, shortcuts, MCP, plugins) is covered.
    pub(crate) fn refuse_during_play(&mut self, what: &str) -> bool {
        if self.game.is_playing() {
            self.warn(format!("Stop the playtest before you {what}."));
            return true;
        }
        false
    }

    pub fn new_place(&mut self) {
        if self.refuse_during_play("create a new place") {
            return;
        }
        self.set_document(crate::start_page::templates::baseplate());
        self.info("New place created");
    }

    pub fn open_dialog(&mut self) {
        if self.refuse_during_play("open a place") {
            return;
        }
        use crate::file_dialog::{Kind, Purpose};
        let d = rfd::AsyncFileDialog::new().add_filter("Place or model", renge_core::file_types::PLACES_AND_MODELS);
        self.dialogs.start(Purpose::OpenPlace, d, Kind::PickFile);
    }

    pub fn save(&mut self) {
        if self.refuse_during_play("save") {
            return;
        }
        self.flush_clip_scene();
        if self.project.is_some() {
            return self.save_project();
        }
        // A local copy of a Team Create place, or a Read-Only Team Create
        // session, saves to a local file instead of touching Classic.
        if self.game.doc.cloud.as_ref().is_some_and(|o| o.local_copy) || self.live_team_create_read_only() {
            return match self.game.doc.path.clone() {
                Some(p) => self.save_to(p),
                None => self.save_as(),
            };
        }
        // A place opened from Classic: Ctrl+S is Save to Classic, as in Studio.
        if self.game.doc.cloud.is_some() || self.live_team_create_ids().is_some() {
            return self.save_cloud(renge_account::VersionType::Saved, false);
        }
        match self.game.doc.path.clone() {
            Some(p) => self.save_to(p),
            None => self.save_as(),
        }
    }


    pub fn save_as(&mut self) {
        if self.refuse_during_play("save") {
            return;
        }
        {
            let (name, exts): (&str, &[&str]) = match self.game.doc.kind {
                DocKind::Place => ("Place", &["renge", "rengex"]),
                DocKind::Model => ("Model", &["rengem", "rengemx"]),
            };
            let default = match self.game.doc.kind {
                DocKind::Place => {
                    let t = self.game.doc.title.trim();
                    if t.ends_with(".renge") || t.ends_with(".rengex") {
                        t.to_string()
                    } else if !t.is_empty() && t != "Untitled" {
                        format!("{t}.renge")
                    } else {
                        "place.renge".to_string()
                    }
                }
                DocKind::Model => {
                    let t = self.game.doc.title.trim();
                    if t.ends_with(".rengem") || t.ends_with(".rengemx") {
                        t.to_string()
                    } else if !t.is_empty() && t != "Untitled" {
                        format!("{t}.rengem")
                    } else {
                        "model.rengem".to_string()
                    }
                }
            };
            use crate::file_dialog::{Kind, Purpose};
            let d = rfd::AsyncFileDialog::new().add_filter(name, exts).set_file_name(&default);
            self.dialogs.start(Purpose::SaveAs, d, Kind::SaveFile);
        }
    }

    pub fn save_to(&mut self, p: PathBuf) {
        if self.refuse_during_play("save") {
            return;
        }
        self.game.sync_camera_to_doc();
        match self.with_restored_anim_pose(|ed| ed.game.doc.save_to(&p)) {
            Ok(()) => {
                self.autosave.on_manual_save(self.game.doc.id);
                self.queue_file_preview(&p);
                self.flush_clip_scene();
                self.save_camera_state_now();
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                self.system(format!("Saved to '{}'", p.display()));
            }
            Err(e) => {
                if self.confirm_saving.as_ref().is_some_and(|p| p.kind == WaitSaveKind::SaveAsDialog) {
                    self.confirm_saving = None;
                }
                self.error(format!("Save failed: {e}"));
            }
        }
    }

    pub(crate) fn import_target_kind(&self, parent: Ref) -> renge_core::asset_import::TargetKind {
        use renge_core::asset_import::TargetKind;
        let Some(cls) = self.game.doc.class_of(parent) else {
            return TargetKind::Workspace;
        };
        if renge_core::doc::is_a(cls.as_str(), "BasePart") {
            TargetKind::BasePart
        } else if renge_core::doc::is_a(cls.as_str(), "GuiObject")
            || renge_core::doc::is_a(cls.as_str(), "LayerCollector")
        {
            TargetKind::GuiObject
        } else {
            TargetKind::Workspace
        }
    }

    pub fn insert_from_file(&mut self) {
        use crate::file_dialog::{Kind, Purpose};
        let d = rfd::AsyncFileDialog::new()
            .add_filter("All Supported Assets", renge_core::asset_import::ALL_IMPORT_EXTENSIONS)
            .add_filter("Models", renge_core::file_types::MODELS)
            .add_filter("3D Models & Meshes", renge_core::asset_import::MESH_3D_EXTENSIONS)
            .add_filter("Images", renge_core::asset_import::IMAGE_EXTENSIONS)
            .add_filter("Audio", renge_core::asset_import::AUDIO_EXTENSIONS);
        self.dialogs.start(Purpose::InsertModel, d, Kind::PickFile);
    }

    pub fn import_3d_file(&mut self) {
        use crate::file_dialog::{Kind, Purpose};
        let d = rfd::AsyncFileDialog::new()
            .set_title("Import 3D Model")
            .add_filter("3D Models & Meshes", renge_core::asset_import::MESH_3D_EXTENSIONS);
        self.dialogs.start(Purpose::InsertModel, d, Kind::PickFile);
    }

    pub(crate) fn insert_model_file(&mut self, path: PathBuf) {
        self.insert_model_file_at(path, None);
    }

    pub(crate) fn insert_model_file_at(&mut self, path: PathBuf, drop_pos: Option<egui::Pos2>) {
        let drop_target = drop_pos.and_then(|pos| {
            let rect = self.game.viewport_rect;
            (rect.is_positive() && rect.contains(pos)).then(|| self.toolbox_drop_target(rect, pos))
        });
        let parent = self.paste_target(false);
        let target = if drop_target.is_some() {
            renge_core::asset_import::TargetKind::Workspace
        } else {
            self.import_target_kind(parent)
        };
        let doc_id = self.game.doc.id;
        let tx = self.model_imports_tx.clone();
        self.info(format!("Importing {}…", path.display()));
        match std::thread::Builder::new()
            .name("model-import".into())
            .spawn(move || {
                let result = renge_core::asset_import::import_local_file(&path, target);
                let _ = tx.send(PendingModelImport { path, parent, drop_target, doc_id, result });
            })
        {
            Ok(_) => self.pending_model_imports += 1,
            Err(e) => self.error(format!("Could not start model import: {e}")),
        }
    }

    pub(crate) fn paste_imported_dom(
        &mut self,
        mut dom: rbx_dom_weak::WeakDom,
        default_parent: Ref,
        drop_target: Option<crate::toolbox::insert::Target>,
        display_name: &str,
    ) {
        let roots = dom.root().children().to_vec();
        crate::toolbox::insert::pose_rigs(&mut dom, &roots);
        let mut parent = default_parent;
        if let Some(crate::toolbox::insert::Target::Drop { at, ray_origin, ray_dir, part, face }) = drop_target {
            let single_decal = matches!(
                roots.as_slice(),
                [r] if dom.get_by_ref(*r).is_some_and(|i| matches!(i.class.as_str(), "Decal" | "Texture"))
            );
            if single_decal {
                if let Some(p) = part.filter(|&p| self.game.doc.exists(p)) {
                    parent = p;
                    if let Some(f) = face {
                        if let Some(i) = dom.get_by_ref_mut(roots[0]) {
                            i.properties.insert(
                                "Face".into(),
                                rbx_dom_weak::types::Variant::Enum(rbx_dom_weak::types::Enum::from_u32(f)),
                            );
                        }
                    }
                } else if let Some(ws) = self.game.doc.workspace() {
                    parent = ws;
                }
            } else if let Some((lo, hi)) = crate::toolbox::insert::aabb(&dom, &roots) {
                if let Some(ws) = self.game.doc.workspace() {
                    parent = ws;
                }
                let to = match at {
                    Some(p) => {
                        if self.game.snap_move {
                            crate::toolbox::insert::snap(p, self.game.move_inc)
                        } else {
                            p
                        }
                    }
                    None => {
                        let p = ray_origin + ray_dir * 64.0;
                        if self.game.snap_move && self.game.move_inc > 0.0 {
                            let s = |v: f32| renge_core::math::snap(v, self.game.move_inc);
                            Vec3::new(s(p.x), s(p.y), s(p.z))
                        } else {
                            p
                        }
                    }
                };
                let boxes = self.world_boxes();
                let d = crate::toolbox::insert::move_to(lo, hi, to, &boxes);
                crate::toolbox::insert::translate(&mut dom, &roots, d);
            }
        }
        let refs = self.game.doc.try_paste_dom(dom, parent, "Insert from file");
        let short_name = std::path::Path::new(display_name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| display_name.to_string());
        if refs.is_empty() {
            self.warn(format!("{display_name}: file contained no objects"));
        } else {
            let count = refs.len();
            self.info(format!("Inserted {count} object(s) from {display_name}"));
            self.select_created(refs);
        }
    }

    pub(crate) fn poll_model_imports(&mut self) {
        while let Ok(done) = self.model_imports_rx.try_recv() {
            self.pending_model_imports = self.pending_model_imports.saturating_sub(1);
            if done.doc_id != self.game.doc.id {
                continue;
            }
            match done.result {
                Ok(dom) => {
                    let label = done.path.display().to_string();
                    self.paste_imported_dom(dom, done.parent, done.drop_target, &label);
                }
                Err(e) => {
                    self.error(format!("Failed to insert {}: {e}", done.path.display()));
                    let name = done
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| done.path.display().to_string());
                }
            }
        }
    }

    fn start_export(&mut self, selection: Vec<Ref>, path: PathBuf, format: crate::export_progress::Format) {
        let Some(ctx) = self.dialogs.ctx.clone() else { self.error("Export UI context unavailable"); return; };
        if let Err(e) = self.export_jobs.start(&self.game.doc, selection, path, format, ctx) { self.error(e); }
    }

    pub fn save_selection(&mut self) {
        if self.export_jobs.busy() { self.warn("An export is already running"); return; }
        if self.game.doc.selection.is_empty() {
            self.warn("Select something to save as a model");
            return;
        }
        {
            use crate::file_dialog::{Kind, Purpose};
            let d = rfd::AsyncFileDialog::new().add_filter("Model", &["rengem", "rengemx"]).set_file_name("model.rengem");
            self.dialogs.start(Purpose::SaveSelection { selection: self.game.doc.selection.clone(), document: self.game.doc.id }, d, Kind::SaveFile);
        }
    }

    pub(crate) fn export_obj_selection(&mut self) {
        if self.export_jobs.busy() { self.warn("An export is already running"); return; }
        if self.game.doc.selection.is_empty() {
            self.warn("Select objects to export as OBJ");
            return;
        }
        use crate::file_dialog::{Kind, Purpose};
        let d = rfd::AsyncFileDialog::new().add_filter("Wavefront OBJ", &["obj"]).set_file_name("model.obj");
        self.dialogs.start(Purpose::ExportObj { selection: self.game.doc.selection.clone(), document: self.game.doc.id }, d, Kind::SaveFile);
    }

    pub(crate) fn export_gltf_selection(&mut self) {
        if self.export_jobs.busy() { self.warn("An export is already running"); return; }
        if self.game.doc.selection.is_empty() {
            self.warn("Select objects to export as glTF");
            return;
        }
        use crate::file_dialog::{Kind, Purpose};
        let d = rfd::AsyncFileDialog::new()
            .add_filter("glTF 2.0", &["gltf"])
            .add_filter("Binary glTF", &["glb"])
            .set_file_name("model.gltf");
        self.dialogs.start(Purpose::ExportGltf { selection: self.game.doc.selection.clone(), document: self.game.doc.id }, d, Kind::SaveFile);
    }



    pub(crate) fn export_bundle(&mut self) {
        let doc = &self.game.doc;
        let Some(&first) = doc.selection.first() else {
            self.warn("Select objects to export");
            return;
        };
        let stem = doc.dom.get_by_ref(first).map(|i| i.name.as_str()).unwrap_or("model");
        let filename = format!("{}_assets.zip", crate::mesh_export::sanitized_base_name(stem));
        {
            use crate::file_dialog::{Kind, Purpose};
            if self.export_jobs.busy() { self.warn("An export is already running"); return; }
            let d = rfd::AsyncFileDialog::new()
                .set_title("Export Model and Assets")
                .add_filter("ZIP archive", &["zip"])
                .set_file_name(&filename);
            self.dialogs.start(Purpose::ExportBundle {
                selection: doc.selection.clone(), document: doc.id,
            }, d, Kind::SaveFile);
        }
    }

    pub fn export_asset_file(&mut self, asset: renge_core::asset_import::ExportableAsset) {
        if self.pending_asset_export.is_some() {
            self.warn("An asset export is already running");
            return;
        }
        let doc_dir = self.game.doc.path.as_deref().and_then(std::path::Path::parent);
        {
            use crate::file_dialog::{Kind, Purpose};
            let detected_ext = renge_core::asset_import::resolve_exportable_asset_bytes(
                &asset.uri,
                doc_dir,
                asset.unwrap_decal,
                false,
            )
            .ok()
            .and_then(|b| renge_core::asset_import::detect_asset_extension(&b))
            .unwrap_or(asset.default_ext);
            let default_name = format!("{}.{detected_ext}", asset.stem);
            let d = rfd::AsyncFileDialog::new()
                .set_title(asset.menu_label.trim_end_matches('…'))
                .add_filter(detected_ext.to_ascii_uppercase(), &[detected_ext])
                .set_file_name(&default_name);
            self.dialogs.start(
                Purpose::ExportAssetFile {
                    uri: asset.uri,
                    unwrap_decal: asset.unwrap_decal,
                },
                d,
                Kind::SaveFile,
            );
        }
    }

    pub fn save_selection_to_classic(&mut self) {
        let sel = self.game.doc.selection.clone();
        if sel.is_empty() {
            self.warn("Select something to save to Classic");
            return;
        }
        let kind = crate::save_to_classic::infer_kind(&self.game.doc, &sel);
        let default_title = sel
            .first()
            .and_then(|&r| self.game.doc.dom.get_by_ref(r))
            .map(|i| i.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| kind.label().to_string());
        match crate::save_to_classic::encode_selection_for_upload(&self.game.doc, &sel, kind) {
            Ok((bytes, stripped)) => {
                if stripped > 0 {
                    log::info!(
                        "save_to_classic: stripped {stripped} PackageLink instance(s) from exported copy"
                    );
                }
                self.save_to_classic = Some(
                    crate::save_to_classic::SaveToClassicDialog::open(kind, default_title, bytes)
                        .with_stripped_package_links(stripped),
                );
            }
            Err(e) => self.error(format!("Save to Classic: could not encode selection: {e}")),
        }
    }

    pub fn select(&mut self, refs: Vec<Ref>) {
        self.game.doc.selection = refs;
        self.scripts.last_focused = None;
    }

    /// Whenever the selection changes (viewport click, undo/redo, paste,
    /// Explorer…), expand the ancestors of every selected object and scroll
    /// the newest one into view.
    fn sync_explorer_to_selection(&mut self) {
        // Defer Explorer ancestor expansion / auto-scroll until the viewport
        // box-selection drag ends so dragging across hundreds of parts doesn't
        // thrash Explorer's tree flatten & scroll state every mouse-move frame.
        if self.marquee.is_some() || self.game.doc.selection == self.last_selection {
            return;
        }
        if std::env::var_os("RENGE_PICK_TRACE").is_some() {
            eprintln!("[pick selection] {:?}", self.game.doc.selection.iter().map(|r| self.game.doc.dom.get_by_ref(*r).map(|i| (&i.name, &i.class))).collect::<Vec<_>>());
        }
        if !renge_core::renge_settings::explorer_expand_selection() {
            self.last_selection.clone_from(&self.game.doc.selection);
            return;
        }
        let last_added = if self.last_selection.len() > 32 {
            let prev: rustc_hash::FxHashSet<Ref> = self.last_selection.iter().copied().collect();
            self.game.doc.selection.iter().rev().find(|r| !prev.contains(r))
        } else {
            self.game.doc.selection.iter().rev().find(|r| !self.last_selection.contains(r))
        };
        let mut expanded_seen: rustc_hash::FxHashSet<Ref> = rustc_hash::FxHashSet::default();
        for &r in &self.game.doc.selection {
            let mut cur = self.game.doc.dom.get_by_ref(r).map(|i| i.parent());
            while let Some(p) = cur {
                if p.is_none() || !expanded_seen.insert(p) {
                    break;
                }
                self.explorer.expanded.insert(p);
                cur = self.game.doc.dom.get_by_ref(p).map(|i| i.parent());
            }
        }
        if let Some(&r) = last_added.or(self.game.doc.selection.last()) {
            self.explorer.scroll_to = Some(r);
        }
        self.last_selection = self.game.doc.selection.clone();
    }

    pub(crate) fn bee_animate_active(&self) -> bool {
        if self.game.play.is_some() {
            return false;
        }
        let Some(hosted) = self
            .plugins
            .native()
            .find(crate::bee_animate::host::PLUGIN_ID)
        else {
            return false;
        };
        if !hosted.widget_open {
            return false;
        }
        hosted
            .plugin
            .as_any()
            .downcast_ref::<crate::bee_animate::host::BeeAnimatePlugin>()
            .is_some_and(|b| b.inner.state.active && b.inner.state.animation_data.is_some())
    }

    pub(crate) fn anim_editor_active(&self) -> bool {
        if self.bee_animate_active() {
            return true;
        }
        if self.game.play.is_some() {
            return false;
        }
        let Some(hosted) = self
            .plugins
            .native()
            .find(crate::anim_editor::host::PLUGIN_ID)
        else {
            return false;
        };
        if !hosted.widget_open {
            return false;
        }
        hosted
            .plugin
            .as_any()
            .downcast_ref::<crate::anim_editor::host::AnimationEditorPlugin>()
            .is_some_and(|a| a.state.active && a.state.animation_data.is_some())
    }

    pub(crate) fn anim_editor_history_state(&self) -> (bool, bool) {
        if self.bee_animate_active() {
            return self
                .plugins
                .native()
                .find(crate::bee_animate::host::PLUGIN_ID)
                .and_then(|h| {
                    h.plugin
                        .as_any()
                        .downcast_ref::<crate::bee_animate::host::BeeAnimatePlugin>()
                })
                .map(|b| (b.inner.state.history.can_undo(), b.inner.state.history.can_redo()))
                .unwrap_or((false, false));
        }
        if !self.anim_editor_active() {
            return (false, false);
        }
        let Some(hosted) = self
            .plugins
            .native()
            .find(crate::anim_editor::host::PLUGIN_ID)
        else {
            return (false, false);
        };
        hosted
            .plugin
            .as_any()
            .downcast_ref::<crate::anim_editor::host::AnimationEditorPlugin>()
            .map(|a| (a.state.history.can_undo(), a.state.history.can_redo()))
            .unwrap_or((false, false))
    }

    pub fn undo(&mut self) {
        let since = self.game.doc.journal_end();
        match self.game.doc.undo() {
            Some(l) => {
                self.follow_camera_edits(since);
                self.info(format!("Undo: {l}"));
            }
            None => {
                self.warn("Nothing to undo");
            }
        }
    }

    pub fn redo(&mut self) {
        let since = self.game.doc.journal_end();
        match self.game.doc.redo() {
            Some(l) => {
                self.follow_camera_edits(since);
                self.info(format!("Redo: {l}"));
            }
            None => {
                self.warn("Nothing to redo");
            }
        }
    }

    pub fn copy(&mut self) -> bool {
        match self.game.doc.copy(&self.game.doc.selection.clone()) {
            Some(bytes) => {
                let in_os = self.harness.selftest.is_none()
                    && crate::os_clipboard::set_classic_instances(&bytes);
                self.clipboard_in_os = in_os;
                self.clipboard = Some(bytes);
                true
            }
            None => false,
        }
    }

    /// True when either the OS clipboard holds Studio instances
    /// (`application/x-renge-engine`) or the in-memory fallback clipboard does.
    pub fn has_paste_data(&self) -> bool {
        if self.harness.selftest.is_some() {
            return self.clipboard.is_some();
        }
        if crate::os_clipboard::has_classic_instances() {
            return true;
        }
        !self.clipboard_in_os && self.clipboard.is_some()
    }

    pub fn cut(&mut self) {
        if self.copy() {
            let sel = self.game.doc.selection.clone();
            self.game.doc.remove(&sel);
        }
    }

    /// Paste goes next to the selection (or into it with `into`), else Workspace.
    /// If the selected instance is a top-level Service (parent is DataModel root,
    /// e.g. StarterGui), paste into that service rather than directly under DataModel.
    pub(crate) fn paste_target(&self, into: bool) -> Ref {
        paste_target_for(&self.game.doc, into)
    }

    /// Whether `StarterGui.ShowDevelopmentGui` is enabled (defaults to true in Studio).
    /// Whether the edit view shows StarterGui. `StarterGui.ShowDevelopmentGui`
    /// decides it, as in Studio (a property of the place: saved with it and
    /// undoable); `ui.show_gui` is only an older editor-wide switch that the
    /// toggles below turn back on, so the two can't disagree.
    pub fn starter_gui_shown(&self) -> bool {
        self.ui.show_gui && starter_gui_shown_in(&self.game.doc)
    }

    /// View > UI and the Explorer eye: sets `StarterGui.ShowDevelopmentGui`
    /// (Studio's UI visibility toggle flips that property).
    pub fn set_starter_gui_shown(&mut self, shown: bool) {
        self.ui.show_gui = true;
        set_starter_gui_shown_in(&mut self.game.doc, shown);
    }

    pub fn paste(&mut self, into: bool) {
        let bytes = if self.harness.selftest.is_some() {
            self.clipboard.clone()
        } else if let Some(os_bytes) = crate::os_clipboard::get_classic_instances() {
            Some(os_bytes)
        } else if !self.clipboard_in_os {
            self.clipboard.clone()
        } else {
            None
        };
        let Some(bytes) = bytes else {
            self.warn("Clipboard is empty");
            return;
        };
        let parent = self.paste_target(into);
        match self.game.doc.try_paste(&bytes, parent, "Paste") {
            Ok(refs) => {
                let n = refs.len();
                self.select_created(refs);
            }
            Err(e) => self.error(format!("Paste failed: {e}")),
        }
    }

    pub fn duplicate(&mut self) {
        if self.graph_edit(true) {
            return;
        }
        let sel = self.game.doc.selection.clone();
        // Commit the motion so far before Duplicate's own undo step. Keep the
        // pointer geometry, but transfer the active targets to the copies.
        let free = self.part_drag.clone();
        let handle = self.drag.clone();
        self.finish_part_drag();
        self.finish_drag();
        let roots: Vec<_> = self.game.doc.top_level(&sel).into_iter()
            .filter(|r| self.game.doc.can_edit_structure(*r)).collect();
        let refs = self.game.doc.duplicate(&sel);
        self.part_drag = free;
        self.drag = handle;
        if !refs.is_empty() {
            let mut map = std::collections::HashMap::new();
            let mut pending: Vec<_> = roots.into_iter().zip(refs.iter().copied()).collect();
            while let Some((old, new)) = pending.pop() {
                map.insert(old, new);
                if let (Some(a), Some(b)) = (self.game.doc.dom.get_by_ref(old), self.game.doc.dom.get_by_ref(new)) {
                    pending.extend(a.children().iter().copied().zip(b.children().iter().copied()));
                }
            }
            self.duplicate_part_drag(&map);
            self.duplicate_handle_drag(&map);
            let n = refs.len();
            self.select_created(refs);
        }
    }

    pub fn delete(&mut self) {
        if self.graph_edit(false) {
            return;
        }
        let sel = self.game.doc.selection.clone();
        let n = self.game.doc.remove(&sel);
        if n == 0 && !sel.is_empty() {
            self.warn("Services and the root cannot be deleted");
        } else if n > 0 {
        }
    }

    /// Returns `true` when the top-level selection is a single `Model` or
    /// `Folder`, so context-aware Group/Ungroup controls offer Ungroup instead
    /// of nesting the Model/Folder inside another Model.
    pub(crate) fn selection_should_ungroup(&self) -> bool {
        selection_should_ungroup_doc(&self.game.doc)
    }

    pub fn group(&mut self) {
        let sel = self.game.doc.selection.clone();
        if let Some(m) = self.game.doc.group(&sel) {
            self.select(vec![m]);
        }
    }

    pub fn ungroup(&mut self) {
        let sel = self.game.doc.selection.clone();
        let refs = self.game.doc.ungroup(&sel);
        if !refs.is_empty() {
            self.select(refs);
        }
    }

    pub fn csg_union(&mut self) {
        let sel = self.game.doc.selection.clone();
        match renge_engine::runtime::domains::geometry::ops::doc_union(&mut self.game.doc, &sel) {
            Ok(r) => self.select(vec![r]),
            Err(e) => self.warn(e),
        }
    }

    pub fn csg_intersect(&mut self) {
        let sel = self.game.doc.selection.clone();
        match renge_engine::runtime::domains::geometry::ops::doc_intersect(&mut self.game.doc, &sel) {
            Ok(r) => self.select(vec![r]),
            Err(e) => self.warn(e),
        }
    }

    pub fn csg_negate(&mut self) {
        let sel = self.game.doc.selection.clone();
        match renge_engine::runtime::domains::geometry::ops::doc_negate(&mut self.game.doc, &sel) {
            Ok(refs) => self.select(refs),
            Err(e) => self.warn(e),
        }
    }

    pub fn csg_separate(&mut self) {
        let sel = self.game.doc.selection.clone();
        match renge_engine::runtime::domains::geometry::ops::doc_separate(&mut self.game.doc, &sel) {
            Ok(refs) => self.select(refs),
            Err(e) => self.warn(e),
        }
    }

    /// Inserts a new part in front of the camera, on top of whatever is there.
    pub fn insert_part(&mut self, mesh: MeshKind) {
        self.insert_part_under(mesh, self.game.doc.default_parent());
    }

    fn insert_part_under(&mut self, mesh: MeshKind, parent: Ref) {
        let (class, shape) = match mesh {
            MeshKind::Block => ("Part", 1),
            MeshKind::Ball => ("Part", 0),
            MeshKind::Cylinder => ("Part", 2),
            MeshKind::Wedge => ("WedgePart", 1),
            MeshKind::CornerWedge => ("CornerWedgePart", 1),
        };
        let mut size = Vec3::from(mech::NEW_PART_SIZE);
        if mesh == MeshKind::Ball {
            size = Vec3::splat(2.0);
        } else if mesh == MeshKind::Cylinder {
            size = Vec3::new(2.0, 2.0, 2.0);
        }
        let pos = self.spawn_point(size);
        let mut b = doc::new_part(
            if class == "Part" { "Part" } else { class },
            shape,
            pos,
            size,
            mech::NEW_PART_COLOR,
        );
        if class != "Part" {
            b = b.with_class(class);
        }
        let r = self.game.doc.insert(parent, b);
        self.select_created(vec![r]);
    }

    /// Raycast solid (non-water) terrain triangles up to `max_t`.
    pub(crate) fn ray_terrain(
        &self,
        ray: &renge_core::math::Ray,
        max_t: f32,
    ) -> Option<(f32, Vec3, Vec3)> {
        if let Some((vox, _, _)) = self.game.terrain_brushed.as_ref().filter(|(v, _, _)| v.count() > 0) {
            return crate::part_drag::ray_terrain_surface(vox, ray, max_t);
        }
        if let Some((_, _, vox)) = self
            .game
            .terrain_drawn
            .as_ref()
            .filter(|(id, _, v)| *id == self.game.doc.id && v.count() > 0)
        {
            return crate::part_drag::ray_terrain_surface(vox, ray, max_t);
        }
        let has_current_drawn = self
            .game
            .terrain_drawn
            .as_ref()
            .is_some_and(|(id, _, _)| *id == self.game.doc.id);
        if !has_current_drawn && self.dom_has_terrain() {
            let vox = self.terrain_voxels();
            if vox.count() > 0 {
                return crate::part_drag::ray_terrain_surface(&vox, ray, max_t);
            }
        }
        None
    }

    /// Where a new part lands: the point under the screen centre, snapped.
    pub(crate) fn spawn_point(&mut self, size: Vec3) -> Vec3 {
        self.game.scene.sync(&mut self.game.doc);
        let rect = if self.game.viewport_rect.is_positive() {
            self.game.viewport_rect
        } else {
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
        };
        let ray = self.game.cam.ray(rect, rect.center());
        let mut best: Option<(f32, Option<f32>)> = None;
        self.game.scene.raycast_candidates(ray.origin, ray.dir, 500.0, |_idx, p, max_t| {
            if let Some((t, n)) = self.ray_part(&ray, p) {
                if t < max_t {
                    // When hitting a flat horizontal top/bottom face, compute
                    // the exact face elevation from the part's CFrame/Size
                    // instead of `ray.at(t).y` so f32 raycast error never
                    // leaks into newly inserted parts' Y coordinate.
                    let exact_y = if n.y.abs() > 0.999 {
                        let half_y = (0..3)
                            .map(|i| p.xf.rot.col(i).y.abs() * p.size[i] * 0.5)
                            .sum::<f32>();
                        Some(p.xf.pos.y + n.y.signum() * half_y)
                    } else {
                        None
                    };
                    best = Some((t, exact_y));
                    return t;
                }
            }
            max_t
        });
        let snap_v = |v: f32| renge_core::math::snap(v, if self.game.snap_move { self.game.move_inc } else { 0.0 });
        let (hit, sky_fallback) = match best {
            Some((t, exact_y)) if t < 500.0 => {
                let mut h = ray.at(t);
                if let Some(y) = exact_y {
                    h.y = y;
                }
                (h, false)
            }
            _ => match ray.hit_plane(Vec3::ZERO, Vec3::Y).filter(|t| *t < 500.0) {
                Some(t) => {
                    let mut h = ray.at(t);
                    h.y = 0.0;
                    (h, false)
                }
                None => (self.game.cam.pos + self.game.cam.forward() * 20.0, true),
            },
        };
        let y = if sky_fallback {
            snap_v(hit.y) + size.y * 0.5
        } else {
            hit.y + size.y * 0.5
        };
        Vec3::new(snap_v(hit.x), y, snap_v(hit.z))
    }

    pub fn insert_class(&mut self, class: &str, parent: Ref) {
        if !doc::editor_visible(class) { return; }
        if class == "Part" {
            self.insert_part_under(MeshKind::Block, parent);
            return;
        }
        // Studio's Insert Object names it as its constructor does (a
        // SpecialMesh "Mesh", a StringValue "Value").
        let mut b = InstanceBuilder::new(class).with_name(doc::default_instance_name(class));
        if doc::is_a(class, "BasePart") {
            let size = Vec3::from(mech::NEW_PART_SIZE);
            let pos = self.spawn_point(size);
            b = b
                .with_property("Anchored", true)
                .with_property(
                    "Size",
                    rbx_dom_weak::types::Vector3::new(size.x, size.y, size.z),
                )
                .with_property(
                    "CFrame",
                    rbx_dom_weak::types::CFrame::new(
                        renge_core::math::rv3(pos),
                        rbx_dom_weak::types::Matrix3::identity(),
                    ),
                );
        }
        b = apply_insert_gui_defaults(class, b);
        if matches!(class, "Script" | "LocalScript" | "ModuleScript") {
            let src = if class == "ModuleScript" {
                "local module = {}\n\nreturn module\n"
            } else {
                "print(\"Hello world!\")\n"
            };
            b = b.with_property("Source", src.to_string());
        }
        if class == "Shader" {
            b = crate::shader_ui::fill_new(&self.game.doc, parent, b);
        }
        let r = self.game.doc.insert(parent, b);
        self.select_created(vec![r]);
    }

    pub(crate) fn has_selected_parts(&self) -> bool {
        !self.selected_parts_shared().is_empty()
    }

    /// The selection info, brought up to date with the document, the scene
    /// and the selection first.
    fn selection_info_mut(&self) -> std::cell::RefMut<'_, SelectionInfo> {
        let doc = &self.game.doc;
        let scene = (doc.id, self.game.scene.doc_id, self.game.scene.parts.len());
        let journal = doc.journal_end();
        let mut info = self.selection_info.borrow_mut();
        let same_parts = info.scene == Some(scene) && info.selection == doc.selection;
        if !same_parts || (info.journal != journal && !self.only_camera_motion_since(info.journal)) {
            *info = SelectionInfo {
                scene: Some(scene),
                selection: doc.selection.clone(),
                parts: std::rc::Rc::new(self.walk_selected_parts()),
                ..Default::default()
            };
        }
        info.journal = journal;
        info
    }

    /// View-only edits leave selection membership, ribbon values and outline
    /// geometry intact. An expired journal falls back to re-reading the scene.
    pub(crate) fn only_camera_motion_since(&self, journal: u64) -> bool {
        let doc = &self.game.doc;
        doc.marks_since(journal).is_some_and(|marks| {
            marks.iter().all(|mark| match mark {
                doc::Mark::Prop(r, name) if matches!(name.as_str(), "CFrame" | "Focus" | "FieldOfView") => {
                    doc.dom.get_by_ref(*r).is_some_and(|camera| camera.class == "Camera")
                }
                _ => false,
            })
        })
    }

    /// The selected parts (selected_parts) without copying them: the menu,
    /// ribbon and outline ask several times a frame, and walking a big
    /// selection's descendants each time cost ~60M instructions a frame on
    /// a select-all of 5 000 parts.
    pub(crate) fn selected_parts_shared(&self) -> std::rc::Rc<Vec<Ref>> {
        self.selection_info_mut().parts.clone()
    }

    /// Cached hash set of `doc.selection` for O(1) membership tests across
    /// Explorer rows, hover outlines, and bone/attachment gizmos.
    pub(crate) fn selection_set_shared(&self) -> std::rc::Rc<rustc_hash::FxHashSet<Ref>> {
        let mut info = self.selection_info_mut();
        if let Some(set) = &info.selection_set {
            return set.clone();
        }
        let set: rustc_hash::FxHashSet<Ref> = info.selection.iter().copied().collect();
        let rc = std::rc::Rc::new(set);
        info.selection_set = Some(rc.clone());
        rc
    }

    /// O(1) membership test against `doc.selection` (linear scan for tiny selections).
    #[inline]
    pub(crate) fn selection_contains(&self, r: Ref) -> bool {
        let sel = &self.game.doc.selection;
        if sel.len() <= 12 {
            return sel.contains(&r);
        }
        self.selection_set_shared().contains(&r)
    }

    /// Whether every selected part has `prop` true (Lock / Anchor's checks).
    pub(crate) fn selected_parts_all(&self, prop: &'static str) -> bool {
        let mut info = self.selection_info_mut();
        if let Some(&(_, v)) = info.all_true.iter().find(|(p, _)| *p == prop) {
            return v;
        }
        let v = info.parts.iter().all(|r| matches!(self.game.doc.prop(*r, prop), Some(rbx_dom_weak::types::Variant::Bool(true))));
        info.all_true.push((prop, v));
        v
    }

    /// The selection's material when every selected part shares one.
    pub(crate) fn selected_parts_material(&self) -> Option<u32> {
        let mut info = self.selection_info_mut();
        if let Some(m) = info.material {
            return m;
        }
        let mut out = None;
        for r in info.parts.iter() {
            let m = match self.game.doc.prop(*r, "Material") {
                Some(rbx_dom_weak::types::Variant::Enum(e)) => e.to_u32(),
                _ => 256,
            };
            if out.is_some_and(|o| o != m) {
                out = None;
                break;
            }
            out = Some(m);
        }
        info.material = Some(out);
        out
    }

    pub fn selected_parts(&self) -> Vec<Ref> {
        (*self.selected_parts_shared()).clone()
    }

    fn walk_selected_parts(&self) -> Vec<Ref> {
        let sel = &self.game.doc.selection;
        if sel.is_empty() {
            return Vec::new();
        }
        if sel.len() == 1 {
            let r = sel[0];
            let Some(inst) = self.game.doc.dom.get_by_ref(r) else {
                return Vec::new();
            };
            if inst.children().is_empty() {
                return if self.game.scene.get(r).is_some() { vec![r] } else { Vec::new() };
            }
        }
        let mut out = Vec::with_capacity(sel.len());
        let mut seen = rustc_hash::FxHashSet::with_capacity_and_hasher(sel.len(), Default::default());
        for &r in sel {
            let Some(inst) = self.game.doc.dom.get_by_ref(r) else {
                continue;
            };
            if self.game.scene.get(r).is_some() && seen.insert(r) {
                out.push(r);
            }
            if !inst.children().is_empty() {
                for d in self.game.doc.dom.descendants_of(r) {
                    let dr = d.referent();
                    if dr != r && self.game.scene.get(dr).is_some() && seen.insert(dr) {
                        out.push(dr);
                    }
                }
            }
        }
        out
    }

    /// Bounding box (min, max) of the selected parts and Attachments (an
    /// Attachment is a point, its world position).
    pub fn selection_bounds(&self) -> Option<(Vec3, Vec3)> {
        let playing = self.game.is_playing();
        if !playing {
            let info = self.selection_info_mut();
            if let Some(cached) = info.bounds {
                return cached;
            }
        }
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        let mut found = false;
        let parts = self.selected_parts_shared();
        for p in parts.iter().filter_map(|r| self.game.scene.get(*r)) {
            let (mn, mx) = crate::viewport::part_aabb(p);
            lo = lo.min(mn);
            hi = hi.max(mx);
            found = true;
        }
        for r in self.selected_attachments() {
            if let Some(xf) = renge_core::attachment::world(&self.game.doc, r, true) {
                lo = lo.min(xf.pos);
                hi = hi.max(xf.pos);
                found = true;
            }
        }
        let res = found.then_some((lo, hi));
        if !playing {
            self.selection_info_mut().bounds = Some(res);
        }
        res
    }

    pub fn focus_selection(&mut self) {
        self.game.scene.sync(&mut self.game.doc);
        match self.selection_bounds() {
            Some((mn, mx)) => {
                self.game.cam.frame((mn + mx) * 0.5, (mx - mn).length() * 0.5);
                self.game.cam.mode = renge_render::camera::CameraMode::Orbit;
            }
            None => self.warn("Select a part to focus on"),
        }
    }

    /// Frames everything except huge baseplates.
    /// Frames where most of the parts are: the 10th–90th percentile box of
    /// part centres, so a few stray far-away parts don't throw it off.
    pub fn frame_all(&mut self) {
        self.game.frame_all();
    }

    /// The sample scene used for screenshots and `--demo`.
    pub fn build_demo(&mut self) {
        let last = build_demo_parts(&mut self.game.doc);
        self.game.doc.selection = vec![last];
        if self.native_tool_loaded(crate::plugin_host::builtin_suite::DRAGGERS_ID) {
            self.tool = Tool::Move;
        }
        self.game.cam = Camera::default();
        self.game.cam.pos = Vec3::new(14.0, 22.0, 34.0);
        self.game.cam.yaw = 0.32;
        self.game.cam.pitch = -0.5;
        self.game.cam.focus = self.game.cam.pos + self.game.cam.forward() * 40.0;
        // Demo edits should not show up as undoable history.
        self.game.doc.clear_history();
        self.info("Loaded the sample scene");
    }
}

// ----------------------------------------------------------------- shortcuts

impl Editor {
    /// Returns true when the clip needs first refusal on the default grid key.
    fn shortcuts(&mut self, ctx: &egui::Context) -> bool {
        // Don't fire editor/play shortcuts while the Customize Shortcuts dialog is open.
        if self.plugin_bar.shortcuts.open {
            crate::anim_editor::shortcuts::block(ctx);
            return false;
        }
        // Test controls work even while typing in a script.
        // While playing, unbind all Ctrl/Cmd shortcuts so game controls (e.g.
        // Ctrl+WASD, Ctrl+S, Ctrl+C/V/D) don't trigger Studio actions or spam
        // playtest warnings.
        let suppress_ctrl = self.game.is_playing();
        let uses_ctrl = |ks: &egui::KeyboardShortcut| ks.modifiers.command || ks.modifiers.ctrl;
        let global_bindings = self.ui.shortcuts.global_bindings().to_vec();
        let mut fired_global: Option<&'static str> = None;
        ctx.input_mut(|i| {
            if !i.events.iter().any(|e| matches!(e, egui::Event::Key { .. })) {
                return;
            }
            for &(ks, action) in &global_bindings {
                if action == "exit_viewport_fullscreen" {
                    continue;
                }
                if suppress_ctrl && uses_ctrl(&ks) {
                    continue;
                }
                if i.consume_shortcut(&ks) {
                    fired_global = Some(action);
                    break;
                }
            }
        });
        match fired_global {
            Some("stop") => self.request_stop(),
            Some("test") => self.start_run(crate::studio_ui::RunType::Test),
            Some("server_clients") => self.start_run(crate::studio_ui::RunType::ServerClients),
            Some("run") => self.start_run(crate::studio_ui::RunType::Run),
            Some("command_palette") => self.ui.command_palette.toggle(),
            _ => {}
        }
        if self.ui.command_palette.open {
            crate::anim_editor::shortcuts::block(ctx);
            return false;
        }
        if ctx.egui_wants_keyboard_input() || self.props.enum_popup_open {
            // UI zoom works even while a normal text field (the Assistant prompt,
            // a property box) has focus, as in a browser. Keep Script Editor font
            // zoom (`Ctrl+=/-/0` inside a focused script tab), Play-mode Ctrl
            // suppression, and unmodified custom bindings intact.
            let script_focused = ctx.memory(|m| m.focused()).is_some_and(|fid| {
                    self.scripts.last_drawn.is_some_and(|(r, _)| fid == egui::Id::new(("script_text", r)))
                        || self.scripts.bufs.keys().any(|&r| fid == egui::Id::new(("script_text", r)))
                });
            if !script_focused && !self.props.enum_popup_open {
                let zoom_bindings: Vec<_> = self
                    .ui
                    .shortcuts
                    .non_global_bindings()
                    .iter()
                    .copied()
                    .filter(|(ks, a)| {
                        matches!(*a, "zoom_in" | "zoom_out" | "zoom_reset")
                            && (ks.modifiers.command || ks.modifiers.ctrl || ks.modifiers.alt)
                            && !(suppress_ctrl && uses_ctrl(ks))
                    })
                    .collect();
                let mut fired_zoom: Option<&'static str> = None;
                ctx.input_mut(|i| {
                    for &(ks, action) in &zoom_bindings {
                        if i.consume_shortcut(&ks) {
                            fired_zoom = Some(action);
                            break;
                        }
                    }
                });
                if let Some(action) = fired_zoom {
                    self.ui_action(ctx, action);
                }
            }
            crate::anim_editor::shortcuts::block(ctx);
            return false;
        }
        // While playing, WASD/Space/etc. belong to the game.
        self.game_keys(ctx);
        // When a Play-mode TextBox, plugin/CoreGui TextBox, or Edit-mode direct
        // inline GUI text edit has keyboard focus, don't let Studio editor
        // shortcuts (Ctrl+X/C/V/D, Delete, 1-5, etc.) steal its events or act
        // on the 3D selection at the same time.
        if self.plugin_ui.has_text_focus()
            || ((self.game.play_game_input() || self.gui_gizmo.is_editing_text())
                && self.game.gui.focus.is_some())
        {
            crate::anim_editor::shortcuts::block(ctx);
            return false;
        }
        for a in std::mem::take(&mut self.harness.ui_due) {
            self.ui_action(ctx, &a);
        }
        // When an in-app multi-client window owns keyboard focus, keep all
        // non-global shortcuts (1/2/3/4 tools, F focus, Del, etc.) for that
        // Client rather than firing Studio editor shortcuts on the Server.
        if self.game.is_multi_window() && self.game.focused_play_client().is_some() {
            crate::anim_editor::shortcuts::block(ctx);
            return false;
        }

        // Unified built-in shortcut pass (menus + viewport/editor/tools), ordered
        // most-modifiers-first so custom multi-modifier bindings always win.
        let non_global = self.ui.shortcuts.non_global_bindings().to_vec();
        let os_copy = self.ui.shortcuts.uses_os_clipboard_event("copy");
        let os_cut = self.ui.shortcuts.uses_os_clipboard_event("cut");
        let os_paste = self.ui.shortcuts.uses_os_clipboard_event("paste");
        let os_paste_into = self.ui.shortcuts.uses_os_clipboard_event("paste_into");
        let block_delete = self.props.number_seq_editor.is_some() || self.props.color_seq_editor.is_some();

        let mut dispatch_info: Vec<(bool, bool)> = Vec::with_capacity(non_global.len());
        for &(_, action) in &non_global {
            let is_editor = crate::shortcuts::lookup_builtin(action).is_some_and(|a| a.editor_action);
            let enabled = if is_editor {
                !(action == "delete" && block_delete)
                    && (action != "save" || self.action_state(action).0)
            } else {
                self.action_state(action).0
            };
            dispatch_info.push((is_editor, enabled));
        }

        let viewport_busy = self.drag.is_some()
            || self.part_drag.is_some()
            || ctx.input(|i| i.pointer.secondary_down() || i.pointer.middle_down());
        if viewport_busy || block_delete || self.ui.viewport_menu_pos.is_some() {
            crate::anim_editor::shortcuts::block(ctx);
        }
        let clip_reset = crate::anim_editor::shortcuts::reset_pressed(ctx) && self.anim_editor_active();
        let mut defer_grid = false;
        let mut triggered_menu: Vec<&'static str> = Vec::new();
        let mut triggered_editor: Vec<&'static str> = Vec::new();
        ctx.input_mut(|i| {
            // egui-winit reports Command+Shift+X as Cut. Recover the actual
            // chord before dispatch so Explorer search never cuts the selection.
            if i.modifiers.command && i.modifiers.shift {
                for event in &mut i.events {
                    if matches!(event, egui::Event::Cut) {
                        *event = egui::Event::Key {
                            key: egui::Key::X,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: i.modifiers,
                        };
                    }
                }
            }
            let has_key = i.events.iter().any(|e| matches!(e, egui::Event::Key { .. }));
            if has_key {
                for (&(ks, action), &(is_editor, enabled)) in non_global.iter().zip(dispatch_info.iter()) {
                    if !enabled {
                        continue;
                    }
                    if suppress_ctrl && uses_ctrl(&ks) {
                        continue;
                    }
                    // Don't pop up menus or toggle overlays (e.g. Alt+S / Alt+W /
                    // Alt+A / Alt+D) while actively dragging a part/gizmo or flying
                    // with RMB/MMB; keep Ctrl+D duplicate working mid-drag.
                    if viewport_busy && action != "duplicate" {
                        continue;
                    }
                    // When copy/cut/paste use their default OS shortcut, let egui's
                    // clipboard events handle them so they never fire twice.
                    if (action == "copy" && os_copy)
                        || (action == "cut" && os_cut)
                        || (action == "paste" && os_paste)
                    {
                        continue;
                    }
                    // Defer only the built-in Alt+G conflict. User bindings
                    // and addon commands still get their normal priority.
                    if clip_reset && action == "show_grid" && ks.logical_key == egui::Key::G
                        && ks.modifiers == egui::Modifiers::ALT
                    {
                        defer_grid = true;
                        continue;
                    }
                    if i.consume_shortcut(&ks) {
                        if is_editor {
                            triggered_editor.push(action);
                        } else {
                            triggered_menu.push(action);
                        }
                    }
                }
            }
            // egui turns default Ctrl+C/X/V into clipboard events.
            let paste_shift = std::mem::take(&mut self.pending_paste_into);
            if !suppress_ctrl {
                for ev in &i.events {
                    match ev {
                        egui::Event::Copy if os_copy => triggered_editor.push("copy"),
                        egui::Event::Cut if os_cut => triggered_editor.push("cut"),
                        // egui-winit sends Ctrl+V and Ctrl+Shift+V as Paste (or our
                        // raw_input_hook injects an empty Paste when the OS clipboard
                        // holds only custom binary MIME data); Shift means Paste Into.
                        egui::Event::Paste(_) if (i.modifiers.shift || paste_shift) && os_paste_into => {
                            if !triggered_editor.contains(&"paste_into") {
                                triggered_editor.push("paste_into");
                            }
                        }
                        egui::Event::Paste(_) if !(i.modifiers.shift || paste_shift) && os_paste => {
                            triggered_editor.push("paste");
                        }
                        _ => {}
                    }
                }
            }
        });
        for a in triggered_menu {
            self.ui_action(ctx, a);
        }
        if triggered_editor.contains(&"focus_explorer_search") {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("explorer_filter")));
        }
        if triggered_editor.contains(&"focus_props_filter") {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new(crate::properties::PROPS_FILTER_ID)));
        }
        let copied = !self.anim_editor_active()
            && triggered_editor.iter().any(|a| matches!(*a, "copy" | "cut"));
        for a in triggered_editor {
            self.run_action(a);
        }
        if copied {
            self.note_os_clipboard(ctx);
        }

        // Dispatch shortcuts registered by active programmable addons.
        if !viewport_busy {
            let addon_cmds = self.ui.addon_host.commands();
            if !addon_cmds.is_empty() {
                let addon_bindings = self.ui.shortcuts.addon_command_bindings(&addon_cmds);
                let mut triggered_addon: Vec<String> = Vec::new();
                ctx.input_mut(|i| {
                    if !i.events.iter().any(|e| matches!(e, egui::Event::Key { .. })) {
                        return;
                    }
                    for (ks, cmd_id) in &addon_bindings {
                        if suppress_ctrl && uses_ctrl(ks) {
                            continue;
                        }
                        if i.consume_shortcut(ks) {
                            triggered_addon.push(cmd_id.clone());
                        }
                    }
                });
                for cmd_id in triggered_addon {
                    if let Err(err) = self.with_addon_host(|h| h.invoke_command(&cmd_id)) {
                        self.warn(err);
                    }
                }
                self.apply_addon_doc_commands();
            }
        }
        defer_grid
    }

    fn finish_grid_shortcut(&mut self, ctx: &egui::Context, deferred: bool) {
        if deferred && crate::anim_editor::shortcuts::available(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::G))
        {
            self.ui_action(ctx, "show_grid");
        }
    }

    pub fn addon_panel_title(&self, full_panel_id: &str) -> String {
        if let Some(title) = self.ui.addon_host.panel_title(full_panel_id) {
            return title;
        }
        if let Some(title) = crate::addons::panel_title_for_id(full_panel_id) {
            return title;
        }
        full_panel_id
            .split_once(':')
            .map(|(_, p)| p)
            .unwrap_or(full_panel_id)
            .to_string()
    }

    pub fn addon_panel_ui(&mut self, ui: &mut egui::Ui, full_panel_id: &str) {
        let action = self.with_addon_host(|h| h.render_panel(ui, full_panel_id));
        match action {
            crate::addons::host::PanelUiAction::None => {}
            crate::addons::host::PanelUiAction::OpenManageAddons => {
                self.ui.manage_addons.open = true;
            }
            crate::addons::host::PanelUiAction::ReloadAddon => {
                let addon_id = full_panel_id
                    .split(':')
                    .next()
                    .unwrap_or(full_panel_id)
                    .to_string();
                self.ui.addon_host.reload_addon(&addon_id);
            }
        }
        self.apply_addon_doc_commands();
    }

    pub(crate) fn game_keys(&mut self, ctx: &egui::Context) {
        self.game.game_keys(ctx, self.harness.run.no_ui);
    }

    /// Puts a line on the system clipboard after a copy when falling back to
    /// in-memory clipboard (web/headless or terrain regions): egui-winit only
    /// delivers Ctrl+V when the system clipboard holds text. Skipped when
    /// `application/x-renge-engine` was published to the OS clipboard so we
    /// don't overwrite the binary selection with plain text.
    pub fn note_os_clipboard(&self, ctx: &egui::Context) {
        if self.native_tool_loaded(crate::plugin_host::builtin_suite::TERRAIN_EDITOR_ID)
            && self.terrain_ed.tool.is_some_and(crate::terrain_editor::Tool::is_region)
        {
            if self.terrain_ed.clipboard.is_some() && self.harness.selftest.is_none() {
                ctx.copy_text("Renge Engine: terrain region copied".to_string());
            }
            return;
        }
        if !self.clipboard_in_os && self.clipboard.is_some() && self.harness.selftest.is_none() {
            ctx.copy_text(format!("Renge Engine: {} object(s) copied", self.game.doc.selection.len()));
        }
    }

    pub fn run_action(&mut self, a: &str) {
        // A Terrain Editor Region tool has Copy, Cut, Paste, Duplicate and Delete.
        if self.native_tool_loaded(crate::plugin_host::builtin_suite::TERRAIN_EDITOR_ID)
            && self.terrain_ed.tool.is_some_and(crate::terrain_editor::Tool::is_region)
            && matches!(a, "copy" | "cut" | "paste" | "duplicate" | "delete")
            && self.terrain_region_action(a)
        {
            return;
        }
        match a {
            "undo" => {
                if self.anim_editor_active() {
                    self.anim_history_step(true);
                } else {
                    self.undo();
                }
            }
            "redo" => {
                if self.anim_editor_active() {
                    self.anim_history_step(false);
                } else {
                    self.redo();
                }
            }
            a if (a.starts_with("device") || a == "device_simulator") && self.device_sim_action(a) => {}
            "copy" | "cut" | "paste" | "paste_into" | "delete" if self.anim_editor_active() => {
                self.anim_editor_edit_action(a);
            }
            "copy" => {
                self.copy();
            }
            "cut" => self.cut(),
            "paste" => self.paste(false),
            "paste_into" => self.paste(true),
            "duplicate" => self.duplicate(),
            "delete" => self.delete(),
            "group" => self.group(),
            "ungroup" => self.ungroup(),
            "union" => self.csg_union(),
            "intersect" => self.csg_intersect(),
            "negate" => self.csg_negate(),
            "separate" => self.csg_separate(),
            "save" => self.save(),
            "save_as" => self.save_as(),
            "open" => self.request(PendingAction::Open(None)),
            "new" => self.request(PendingAction::New),
            "insert_object" => {
                let parent = self.insert_parent();
                let at = self.game.viewport_rect.center() - egui::vec2(120.0, 200.0);
                self.open_insert_popup(parent, at);
            }
            "toggle_space" if self.anim_editor_active() => self.toggle_anim_world_space(),
            "toggle_space" => self.game.local_space = !self.game.local_space,
            "rotate_selection" => self.rotate_selection(false),
            "tilt_selection" => self.rotate_selection(true),
            "tool_select" => self.trigger_dragger_or_native(Tool::Select, "SelectDragger"),
            "tool_move" => self.trigger_dragger_or_native(Tool::Move, "MoveDragger"),
            "tool_scale" => self.trigger_dragger_or_native(Tool::Scale, "ScaleDragger"),
            "tool_rotate" => self.trigger_dragger_or_native(Tool::Rotate, "RotateDragger"),
            "lock_tool" => self.toggle_lock_tool(),
            "rename" => {
                if let Some(&r) = self.game.doc.selection.first() {
                    self.start_explorer_rename(r);
                }
            }
            "focus" => {
                if !self.game.play_game_input() {
                    self.focus_selection();
                }
            }
            "focus_explorer_search" => self.ui.panel_requests.push((Tab::Explorer, Some(true))),
            "focus_props_filter" => self.ui.panel_requests.push((Tab::Properties, Some(true))),
            "audio_preview" => {
                if self.game.play.is_none() && self.game.doc.selection.len() == 1 {
                    let r = self.game.doc.selection[0];
                    if matches!(self.game.doc.class_of(r).as_deref(), Some("Sound" | "AudioPlayer")) {
                        self.game.edit_audio_preview_toggle(r);
                    }
                }
            }
            _ => {}
        }
    }

    /// Toggles the Studio-style Lock Tool (`Tool::Lock`): clicking parts
    /// or models in the 3D viewport locks or unlocks them.
    pub fn toggle_lock_tool(&mut self) {
        if self.tool == Tool::Lock {
            self.exit_lock_tool();
        } else {
            self.weld_place = None;
            self.drag = None;
            self.part_drag = None;
            self.marquee = None;
            if self.builtin_tools.use_classic(renge_core::renge_settings::BuiltinTool::Draggers) {
                self.lock_return_dragger = self.active_classic_dragger_stem();
                self.lock_return_tool = (self.tool != Tool::None).then_some(self.tool);
            } else {
                self.lock_return_dragger = None;
                self.lock_return_tool = Some(self.tool);
            }
            self.tool = Tool::Lock;
        }
    }

    /// Exits `Tool::Lock` and restores the previous tool (or Select when none).
    pub fn exit_lock_tool(&mut self) {
        if self.tool != Tool::Lock {
            return;
        }
        let prev_dragger = self.lock_return_dragger.take();
        let prev_tool = self.lock_return_tool.take();
        if self.builtin_tools.use_classic(renge_core::renge_settings::BuiltinTool::Draggers) {
            self.tool = prev_tool
                .filter(|t| !matches!(t, Tool::Select | Tool::Move | Tool::Scale | Tool::Rotate | Tool::Lock))
                .unwrap_or(Tool::None);
            if self.tool == Tool::None {
                if let Some(stem) = prev_dragger {
                    self.trigger_promoted_plugin_button(stem);
                }
            }
        } else {
            let native_draggers = self.native_tool_loaded(crate::plugin_host::builtin_suite::DRAGGERS_ID);
            self.tool = match prev_tool {
                Some(t)
                    if t != Tool::Lock
                        && (native_draggers
                            || !matches!(t, Tool::Select | Tool::Move | Tool::Scale | Tool::Rotate)) =>
                {
                    t
                }
                _ if native_draggers => Tool::Select,
                _ => Tool::None,
            };
        }
    }

    /// Asks before throwing away unsaved changes.
    pub fn request(&mut self, action: PendingAction) {
        // On the Start Page no place is open (the background doc is only the
        // placeholder "Untitled place"): never ask to discard it.
        // A live Team Create document asks only for what the server lacks.
        if !self.start.visible
            && self.leave_check() != crate::cloud_ui::live_status::Leave::Free
            && self.harness.selftest.is_none()
        {
            self.confirm_discard = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: PendingAction) {
        if matches!(
            action,
            PendingAction::New
                | PendingAction::Open(_)
                | PendingAction::OpenFolder
                | PendingAction::OpenCloud(_, _, _)
        ) && self.refuse_during_play("open or create another place")
        {
            return;
        }
        match action {
            PendingAction::New => self.new_place(),
            PendingAction::Open(None) => self.open_dialog(),
            PendingAction::Open(Some(p)) => self.open_path(p),
            PendingAction::OpenFolder => self.open_folder_dialog(),
            PendingAction::OpenCloud(p, v, copy) => self.perform_open_cloud(p, v, copy),
            PendingAction::JoinTeamCreate(mut origin) => {
                if self.game.play.is_some() {
                    self.stop_play();
                }
                if let Some(cur) = self.game.doc.cloud.as_ref().filter(|c| {
                    (c.universe_id, c.place_id) == (origin.universe_id, origin.place_id)
                }) {
                    origin.version = cur.version;
                }
                self.begin_team_create_join(origin);
            }
            PendingAction::JoinSteamEdit(lobby) => self.steam_join_edit(lobby),
            PendingAction::ReconnectTeamCreate(u, p) => {
                if self.game.play.is_some() {
                    self.stop_play();
                }
                self.reconnect_team_create(u, p);
            }
            PendingAction::Close => {
                if self.game.play.is_some() {
                    self.stop_play();
                }
                self.new_place();
                self.show_start_page();
            }
            PendingAction::Quit => {
                // Cleanly close any live Team Create session (sends QUIC
                // CONNECTION_CLOSE and flushes pending DraftStore files) before exit.
                self.flush_clip_scene();
                self.flush_camera_state();
                self.autosave.on_clean_exit();
                self.disconnect_live_session();
                crate::studio_settings::flush();
                renge_core::renge_settings::flush();
                std::process::exit(0)
            }
            PendingAction::Restart => self.restart(),
            PendingAction::RecoverAutoSave(entry) => self.recover_autosave(*entry),
        }
    }

    /// Starts a new renge on what's open now (the live Team Create
    /// session, the file or project folder, or a Classic place's local copy)
    /// and exits this one.
    fn restart(&mut self) {
        self.flush_clip_scene();
        self.flush_camera_state();
        self.autosave.on_clean_exit();
        {
            let mut args: Vec<String> = Vec::new();
            if let Some((universe, place)) = self.live_team_create_ids() {
                args = vec!["--team-create".into(), universe.to_string(), place.to_string()];
                if self.live_team_create_read_only() {
                    args.push("--read-only".into());
                }
            } else if let Some(path) = &self.game.doc.path {
                args.push(path.display().to_string());
            } else if let Some(origin) = &self.game.doc.cloud {
                args = vec!["--open-classic".into(), origin.place_id.to_string(), "--local-copy".into()];
            }
            // After an update or in-place reinstall the running file was renamed/unlinked: start the new one.
            let exe = crate::update::launch_exe()
                .unwrap_or_else(|_| PathBuf::from("renge"));
            match std::process::Command::new(&exe).args(&args).spawn() {
                Ok(_) => std::process::exit(0),
                Err(e) => self.error(format!("Restart failed: couldn't start {}: {e}", exe.display())),
            }
        }
    }
}

// --------------------------------------------------------------- menus & bars

impl Editor {
    /// What to do with the tool in hand, for the status bar.
    fn tool_hint(&self) -> &'static str {
        if self.game.doc.selection.is_empty() {
            return "Click an object to select it; hold the right mouse button to look around";
        }
        match self.tool {
            Tool::Move => "Drag an arrow to move",
            Tool::Scale => "Drag a handle to resize",
            Tool::Rotate => "Drag a ring to turn",
            Tool::Transform => "Drag an arrow, ring or handle",
            Tool::Lock => "Click an object to lock or unlock it",
            Tool::Select | Tool::None => "Drag to move; F brings it into view",
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        self.hud.status_drawn = true;
        ui.horizontal_centered(|ui| {
            self.live_status_ui(ui);
            let sel = self.game.doc.selection.len();
            if let Some(s) = self.game.play_status() {
                ui.label(RichText::new(format!("● {s}")).color(theme::error()).strong());
                ui.separator();
            }
            let tool_label = if self.builtin_tools.use_classic(renge_core::renge_settings::BuiltinTool::Draggers)
                && self.tool == Tool::None
            {
                self.active_classic_dragger_label().unwrap_or(self.tool.label())
            } else {
                self.tool.label()
            };
            ui.label(RichText::new(format!("{tool_label} tool")).color(theme::accent()));
            ui.separator();
            ui.label(format!("{sel} selected"));
            ui.separator();
            ui.label(format!("{} parts", self.game.scene.parts.len()));
            ui.separator();
            let p = self.game.cam.pos;
            ui.label(format!("Camera {:.1}, {:.1}, {:.1}", p.x, p.y, p.z));
            ui.separator();
            ui.label(if self.game.snap_move {
                format!(
                    "Snap {} st / {}°",
                    crate::properties::fmt_num(self.game.move_inc as f64),
                    crate::properties::fmt_num(self.game.rotate_inc as f64),
                )
            } else {
                "Snap off".into()
            });
            if !self.game.is_playing() && ui.available_width() > 420.0 {
                ui.separator();
                ui.label(RichText::new(self.tool_hint()).color(theme::text_dim()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0} fps", self.fps)).color(theme::text_dim()));
                if self.game.is_playing() {
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{:.0} Hz sim", self.sim_rate)).color(theme::text_dim()),
                    )
                    .on_hover_text("Simulation rate (60 Hz = real-time)");
                }
                if let Some(badge) = self.autosave.status_badge() {
                    ui.separator();
                    let (icon, col) = if self.autosave.is_saving() {
                        ("device-floppy", theme::accent())
                    } else {
                        ("check", theme::success())
                    };
                    ui.label(RichText::new(badge).color(col));
                    let icon_sz = 12.0;
                    let (ir, _) = ui.allocate_exact_size(egui::vec2(icon_sz, icon_sz), egui::Sense::hover());
                    renge_engine::ti::paint(ui.painter(), ir, icon, col);
                }
            });
        });
    }

    /// Opens requested scripts as tabs next to the viewport (or focuses
    /// them, in a panel window too).
    fn open_script_tabs(&mut self, ctx: &egui::Context, dock: &mut DockState<Tab>, panels: &mut crate::panels::Panels) {
        // Open In Editor: File Sync's scripts go to the OS editor instead.
        self.file_sync_open_external();
        if let Some(r) = self.scripts.close_requested.take() {
            self.close_script.push(r);
        }
        // Close requested tabs, then sync open script tabs as
        // ScriptEditorService documents (a tab the person closed closes its
        // document; the front one is StudioService.ActiveScript).
        for r in std::mem::take(&mut self.close_script) {
            self.live_script_closed(r);
            let tab = Tab::Script(r);
            if let Some(at) = dock.find_tab(&tab) {
                // The dock's focused leaf can still be Explorer, even while the script owns the keyboard.
                let transfer_focus = dock[at.surface][at.node].tabs_count() > 1
                    && ctx.memory(|m| m.has_focus(egui::Id::new(("script_text", r))));
                dock.remove_tab(at);
                if transfer_focus {
                    let leaf = dock[at.surface][at.node].get_leaf_mut().unwrap();
                    if let Some((_, Tab::Script(next))) = leaf.active_focused() {
                        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("script_text", *next))));
                    }
                }
            }
            for w in panels.popped.iter_mut() {
                if let Some(at) = w.dock.find_tab(&tab) {
                    w.dock.remove_tab(at);
                }
            }
        }
        if std::mem::take(&mut self.scripts.next_tab_requested) {
            let script_tabs: Vec<Tab> = dock
                .iter_all_tabs()
                .filter_map(|(_, t)| matches!(t, Tab::Script(_)).then_some(*t))
                .collect();
            if script_tabs.len() > 1 {
                let cur = dock.find_active_focused().map(|(_, t)| *t);
                let idx = cur
                    .and_then(|c| script_tabs.iter().position(|t| *t == c))
                    .map_or(0, |i| (i + 1) % script_tabs.len());
                if let Some(at) = dock.find_tab(&script_tabs[idx]) {
                    let _ = dock.set_active_tab(at);
                }
            }
        }
        if let Some(split_ref) = self.scripts.split_requested.take() {
            let tab = Tab::Script(split_ref);
            let tree = dock.main_surface_mut();
            if let Some((node, tab_idx)) = tree.find_tab(&tab) {
                let leaf_len = tree[node].tabs().map_or(0, |t| t.len());
                if leaf_len > 1 {
                    if let Some(removed) = tree.remove_tab((node, tab_idx)) {
                        tree.split_right(node, 0.5, vec![removed]);
                    }
                }
            }
        }
        let mut tabs: Vec<Ref> = dock.iter_all_tabs().filter_map(|(_, t)| match t { Tab::Script(r) => Some(*r), _ => None }).collect();
        for w in panels.popped.iter() {
            tabs.extend(w.dock.iter_all_tabs().filter_map(|(_, t)| match t { Tab::Script(r) => Some(*r), _ => None }));
        }
        tabs.extend(self.open_script.iter().copied());
        // (a shader's code isn't a ScriptEditorService document)
        tabs.retain(|r| !crate::script_editor::wgsl::is_shader(&self.game.doc, *r));
        crate::plugin_host::script_docs::sync_tabs(&tabs);
        if let Some((_, Tab::Script(r))) = dock.find_active_focused().filter(|(_, t)| !matches!(t, Tab::Script(r) if crate::script_editor::wgsl::is_shader(&self.game.doc, *r))) {
            crate::plugin_host::script_docs::set_active(Some(*r));
        }
        for r in std::mem::take(&mut self.open_script) {
            self.live_script_opened(r);
            let tab = Tab::Script(r);
            if let Some(w) = panels.popped.iter_mut().find(|w| w.dock.find_tab(&tab).is_some()) {
                if let Some(at) = w.dock.find_tab(&tab) {
                    let _ = w.dock.set_active_tab(at);
                }
                w.focus = true;
                continue;
            }
            let tree = dock.main_surface_mut();
            if let Some((node, tab)) = tree.find_tab(&tab) {
                let _ = tree.set_active_tab(node, tab);
                tree.set_focused_node(node);
                continue;
            }
            crate::panels::place(dock, tab, &panels.homes);
        }
    }

    fn save_then(&mut self, action: PendingAction) {
        let doc_id = self.game.doc.id;
        let was_uploading = self.cloud_upload_pending();
        let was_save_as = self.dialogs.pending_is(&crate::file_dialog::Purpose::SaveAs);
        self.save();
        let kind = if !was_uploading && self.cloud_upload_pending() {
            WaitSaveKind::CloudUpload
        } else if !was_save_as && self.dialogs.pending_is(&crate::file_dialog::Purpose::SaveAs) {
            WaitSaveKind::SaveAsDialog
        } else {
            if !self.game.doc.dirty() {
                self.perform(action);
            }
            return;
        };
        self.confirm_saving = Some(PendingAfterSave { doc_id, action, kind });
    }

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        if let Some(pending) = self.confirm_saving.clone() {
            let still_waiting = match pending.kind {
                WaitSaveKind::CloudUpload => self.cloud_upload_pending(),
                WaitSaveKind::SaveAsDialog => {
                    self.dialogs.pending_is(&crate::file_dialog::Purpose::SaveAs)
                }
            };
            if still_waiting {
                if pending.kind == WaitSaveKind::CloudUpload {
                    let title = self
                        .game
                        .play_saved_doc()
                        .unwrap_or(&self.game.doc)
                        .title
                        .clone();
                    let mut cancel = false;
                    egui::Modal::new(egui::Id::new("confirm_saving")).show(ctx, |ui| {
                        ui.label(RichText::new("Saving to Classic…").strong());
                        ui.horizontal(|ui| {
                            ui.spinner();
                            let msg = match &pending.action {
                                PendingAction::JoinTeamCreate(_) => format!(
                                    "Saving {title} to Classic before joining Team Create…"
                                ),
                                _ => format!("Saving {title} to Classic…"),
                            };
                            ui.label(msg);
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
                    if cancel {
                        self.confirm_saving = None;
                    }
                }
                return;
            }
            self.confirm_saving = None;
            let doc = self.game.play_saved_doc().unwrap_or(&self.game.doc);
            if doc.id == pending.doc_id && !doc.dirty() {
                self.perform(pending.action);
            }
            return;
        }
        let Some(action) = self.confirm_discard.clone() else {
            return;
        };
        let mut decided: Option<bool> = None;
        let mut want_save_first = false;
        let leave = self.leave_check();
        let (doc_title, saves_to_classic) = {
            let doc = self.game.play_saved_doc().unwrap_or(&self.game.doc);
            (
                doc.title.clone(),
                self.project.is_none() && doc.cloud.as_ref().is_some_and(|o| !o.local_copy),
            )
        };
        let upload_busy = self.cloud_upload_pending();
        egui::Modal::new(egui::Id::new("confirm_discard")).show(ctx, |ui| {
            if let crate::cloud_ui::live_status::Leave::Ask { lacking, note } = &leave {
                if !note.is_empty() {
                    let (heading, proceed_label) = match &action {
                        PendingAction::JoinTeamCreate(_) => {
                            ("Join Team Create without these edits?", "Join anyway")
                        }
                        PendingAction::ReconnectTeamCreate(_, _) => {
                            ("Reconnect without these edits?", "Reconnect anyway")
                        }
                        _ => ("Leave without these edits?", "Close anyway"),
                    };
                    ui.label(RichText::new(heading).strong());
                    ui.label(note);
                    if !lacking.is_empty() {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for item in lacking {
                                ui.label(format!("• {item}"));
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save As…").clicked() {
                            self.save_as();
                        }
                        if ui.button(proceed_label).clicked() {
                            decided = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            decided = Some(false);
                        }
                    });
                    return;
                }
            }
            let is_join = matches!(action, PendingAction::JoinTeamCreate(_));
            if is_join {
                ui.label(RichText::new("Save changes before joining Team Create?").strong());
                if saves_to_classic {
                    ui.label(format!(
                        "{doc_title} has unsaved changes. Joining Team Create loads Classic's saved version and replaces your local edits."
                    ));
                } else {
                    ui.label(format!(
                        "{doc_title} has unsaved changes. Joining Team Create replaces your local edits with the live server version."
                    ));
                }
            } else {
                ui.label(RichText::new("Discard unsaved changes?").strong());
                ui.label(format!("{doc_title} has changes that are not saved."));
            }
            ui.horizontal(|ui| {
                let save_label = if is_join {
                    if saves_to_classic {
                        "Save to Classic & Join"
                    } else {
                        "Save local copy & Join"
                    }
                } else {
                    "Save first"
                };
                let discard_label = if is_join {
                    "Join without saving"
                } else {
                    "Discard"
                };
                if ui
                    .add_enabled(!(saves_to_classic && upload_busy), egui::Button::new(save_label))
                    .clicked()
                {
                    want_save_first = true;
                }
                if ui.button(discard_label).clicked() {
                    decided = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    decided = Some(false);
                }
            });
        });
        if want_save_first {
            self.confirm_discard = None;
            if self.game.play.is_some() {
                self.stop_play();
            }
            self.save_then(action);
        } else if let Some(go) = decided {
            self.confirm_discard = None;
            if go {
                self.perform(action);
            }
        }
    }
}

struct Viewer<'a> {
    ed: &'a mut Editor,
    /// The panel window this dock is in (None: the main window).
    window: Option<&'a str>,
    /// True when this popped OS window has only a single leaf (no side-by-side
    /// split siblings), so an unfocused single-client OS window may safely skip
    /// swapchain presents between background renders.
    single_leaf: bool,
    /// Every panel window: key and title (the tab menu's Move to window).
    windows: &'a [(String, String)],
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        match tab {
            Tab::Script(r) => {
                let draft = self.ed.live_script_has_draft(*r) == Some(true);
                let title = self.ed.script_title(*r);
                if draft {
                    RichText::new(format!("● {title}")).color(theme::accent()).into()
                } else {
                    title.into()
                }
            }
            Tab::PlayClient(cid) => {
                if let Some((tag, is_focused, hq)) = self.ed.game.play.as_ref().and_then(|s| {
                    let idx = s.client_windows.iter().position(|w| w.client_id == *cid)?;
                    let w = &s.client_windows[idx];
                    let tag = if s.client_count == 1 {
                        "Client".to_string()
                    } else {
                        w.name.clone()
                    };
                    Some((tag, s.focused_client == Some(idx), w.full_quality))
                }) {
                    let base = format!("{} ({tag})", play_place_title(&self.ed.game.doc.title));
                    let label = if hq { format!("{base} [HQ]") } else { base };
                    if is_focused {
                        RichText::new(label).color(theme::accent()).into()
                    } else {
                        label.into()
                    }
                } else {
                    "Play Client".into()
                }
            }
            // Studio's document tab: the place's name.
            Tab::Viewport => {
                let status = self.ed.game.play_status();
                let title = if status.is_some() && self.ed.game.is_multi_window() {
                    format!("{} (Server)", play_place_title(&self.ed.game.doc.title))
                } else {
                    self.ed.game.doc.title.clone()
                };
                match status {
                    Some(s) => RichText::new(format!("{title} — {s}")).color(theme::accent()).into(),
                    None => title.into(),
                }
            }
            Tab::Properties => crate::properties::panel_title(self.ed).into(),
            Tab::Plugin(n) => self.ed.plugin_widget_title(*n).into(),
            Tab::Addon(id) => self.ed.addon_panel_title(id).into(),
            other => other.title().into(),
        }
    }

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        match tab {
            Tab::Script(r) => egui::Id::new(("script_tab", *r)),
            Tab::PlayClient(cid) => egui::Id::new(("play_client_tab", *cid)),
            Tab::Plugin(n) => egui::Id::new(("plugin_widget_tab", *n)),
            Tab::Addon(id) => egui::Id::new(("addon_panel_tab", *id)),
            other => egui::Id::new(("tab", other.title())),
        }
    }

    fn tab_icon(&mut self, tab: &mut Tab) -> Option<f32> {
        match tab {
            Tab::Script(_) => Some(14.0),
            _ => None,
        }
    }

    fn paint_active_tab_background(&self, ui: &egui::Ui, rect: egui::Rect) -> bool {
        crate::editor_chrome::paint(ui.painter(), rect, renge_addons::chrome::Role::Caption)
    }

    fn paint_tab_icon(&mut self, ui: &mut egui::Ui, tab: &mut Tab, rect: egui::Rect) {
        if let Tab::Script(r) = tab {
            let class = self
                .ed
                .game
                .doc
                .dom
                .get_by_ref(*r)
                .map(|i| i.class.as_str())
                .unwrap_or("Script");
            crate::icons::paint_class_icon(ui.painter(), rect, class);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let _p = renge_core::bench::scope(match tab {
            Tab::Viewport => "viewport",
            Tab::PlayClient(_) => "play_client",
            Tab::Explorer => "explorer",
            Tab::Properties => "properties",
            Tab::Output => "output",
            Tab::Script(_) => "script_editor",
            _ => "other_tab",
        });
        match tab {
            Tab::Viewport => {
                self.ed.ui.play_server_drawn = true;
                if self.ed.game.is_multi_window() {
                    let rect = ui.available_rect_before_wrap();
                    let pressed = ui.ctx().input(|i| {
                        i.pointer
                            .any_pressed()
                            .then(|| i.pointer.press_origin().or_else(|| i.pointer.latest_pos()))
                            .flatten()
                    });
                    if let Some(pos) = pressed {
                        if rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id()) {
                            self.ed.ui.play_server_clicked = true;
                            let pinned = self.ed.ui.play_inspect_pinned;
                            if let Some(s) = self.ed.game.play.as_mut() {
                                s.focused_client = None;
                                if !pinned {
                                    s.inspected_client = None;
                                }
                            }
                        }
                    }
                }
                self.ed.viewport_ui(ui);
            }
            Tab::PlayClient(cid) => {
                let Some(idx) = self
                    .ed
                    .game
                    .play
                    .as_ref()
                    .and_then(|s| s.client_windows.iter().position(|w| w.client_id == *cid))
                else {
                    return;
                };
                let rect = ui.available_rect_before_wrap();
                let vctx = ui.ctx().clone();
                let os_focused = vctx.input(|i| i.focused);
                let pressed = vctx.input(|i| {
                    i.pointer
                        .any_pressed()
                        .then(|| i.pointer.latest_pos().or_else(|| i.pointer.press_origin()))
                        .flatten()
                });
                let clicked_here = pressed.is_some_and(|pos| {
                    rect.contains(pos)
                        && vctx.layer_id_at(pos).is_none_or(|l| l == ui.layer_id())
                });
                if clicked_here {
                    self.ed.ui.play_inspect_pinned = false;
                    if let Some(s) = self.ed.game.play.as_mut() {
                        s.inspected_client = Some(idx);
                    }
                }
                let embedded = self.ed.ui.popped_class == Some(egui::ViewportClass::EmbeddedWindow);
                let in_popped_os = self.window.is_some() && !embedded;
                let in_app = !in_popped_os || !self.single_leaf;
                let is_focused = if in_popped_os {
                    if self.single_leaf {
                        if os_focused {
                            self.ed.ui.play_client_popped_focused = Some(idx);
                            if let Some(s) = self.ed.game.play.as_mut() {
                                s.focused_client = Some(idx);
                            }
                        }
                        os_focused
                    } else {
                        if clicked_here {
                            if let Some(s) = self.ed.game.play.as_mut() {
                                s.focused_client = Some(idx);
                            }
                        }
                        let active = os_focused
                            && self
                                .ed
                                .game
                                .play
                                .as_ref()
                                .is_some_and(|s| s.focused_client == Some(idx));
                        if active {
                            self.ed.ui.play_client_popped_focused = Some(idx);
                        }
                        active
                    }
                } else {
                    self.ed.ui.play_client_main_drawn.push(idx);
                    if clicked_here {
                        self.ed.ui.play_client_main_clicked = Some(idx);
                        if let Some(s) = self.ed.game.play.as_mut() {
                            s.focused_client = Some(idx);
                        }
                    }
                    let already_focused = self
                        .ed
                        .game
                        .play
                        .as_ref()
                        .is_some_and(|s| s.focused_client == Some(idx));
                    let sole_tab_over_server = self.ed.ui.viewport_hidden
                        && !self.ed.ui.play_server_drawn
                        && self.ed.game.play.as_ref().is_some_and(|s| s.focused_client.is_none());
                    if os_focused && sole_tab_over_server {
                        if let Some(s) = self.ed.game.play.as_mut() {
                            s.focused_client = Some(idx);
                        }
                    }
                    os_focused && (already_focused || clicked_here || sole_tab_over_server)
                };
                self.ed.game.render_client_window_opts(
                    ui,
                    idx,
                    self.ed.harness.run.started,
                    self.ed.ui.play_client_frame_dt,
                    is_focused,
                    in_app,
                );
            }
            Tab::Explorer if self.window.is_none() => self.ed.docked_panel(ui, *tab, Editor::explorer_ui),
            Tab::Explorer => self.ed.explorer_ui(ui),
            Tab::Properties if self.window.is_none() => self.ed.docked_panel(ui, *tab, Editor::properties_ui),
            Tab::Properties => self.ed.properties_ui(ui),
            Tab::Output if self.window.is_none() => self.ed.docked_panel(ui, *tab, Editor::output_ui),
            Tab::Output => self.ed.output_ui(ui),
            Tab::Drafts => self.ed.drafts_panel_ui(ui),
            Tab::Bytecode => self.ed.bytecode_panel_ui(ui),
            Tab::Docs => self.ed.docs.ui(ui),
            Tab::AvatarSettings => self.ed.character_settings_ui(ui),
            Tab::AnimationGraph => self.ed.animation_graph_ui(ui),
            Tab::TerrainEditor => self.ed.terrain_editor_ui(ui),
            Tab::Plugin(n) => self.ed.plugin_widget_ui(ui, *n),
            Tab::Addon(id) => self.ed.addon_panel_ui(ui, id),
            Tab::Toolbox => self.ed.toolbox_ui(ui),
            Tab::AssetManager => self.ed.asset_manager_ui(ui),
            Tab::FileSync => self.ed.file_sync_panel_ui(ui),
            Tab::Assistant => self.ed.assistant_ui(ui),
            Tab::Generator => self.ed.generator_panel_ui(ui),
            Tab::ControllerEmulator => self.ed.controller_emulator_ui(ui),
            Tab::Profiler => {
                let rect = ui.available_rect_before_wrap();
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                c.set_clip_rect(rect);
                let p = self.ed.profiler.get_or_insert_with(renge_profiler_ui::ProfilerWindow::new);
                p.can_open_scripts = true;
                p.show(&mut c);
                if let Some((path, line)) = p.take_open_script() {
                    self.ed.open_script_named(&path, line);
                }
                if let Some(r) = renge_core::profiler::pixel_inspect::take_select_instance() {
                    if self.ed.game.doc.dom.get_by_ref(r).is_some() {
                        self.ed.select(vec![r]);
                    }
                }
                ui.allocate_rect(rect, egui::Sense::hover());
            }
            Tab::Script(r) => {
                if !self.ed.document_tabs_reset {
                    self.ed.script_tab_ui(ui, *r);
                }
            },
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        if !response.clicked() || !self.ed.game.is_multi_window() {
            return;
        }
        match *tab {
            Tab::Viewport => {
                self.ed.ui.play_server_clicked = true;
                let pinned = self.ed.ui.play_inspect_pinned;
                if let Some(s) = self.ed.game.play.as_mut() {
                    s.focused_client = None;
                    if !pinned {
                        s.inspected_client = None;
                    }
                }
            }
            Tab::PlayClient(cid) => {
                let idx = self
                    .ed
                    .game
                    .play
                    .as_ref()
                    .and_then(|s| s.client_windows.iter().position(|w| w.client_id == cid));
                if let Some(idx) = idx {
                    self.ed.ui.play_inspect_pinned = false;
                    if self.window.is_none() {
                        self.ed.ui.play_client_main_clicked = Some(idx);
                    } else {
                        self.ed.ui.play_client_popped_focused = Some(idx);
                    }
                    if let Some(s) = self.ed.game.play.as_mut() {
                        s.focused_client = Some(idx);
                        s.inspected_client = Some(idx);
                    }
                }
            }
            _ => {}
        }
    }

    fn show_pop_out_button(&self, tab: &Tab) -> bool {
        *tab != Tab::Viewport
    }

    // The button: its own OS window and back.
    fn pop_out_docks_back(&self, tab: &Tab) -> bool {
        self.window.is_some()
    }

    fn pop_out_tooltip(&self, tab: &Tab) -> String {
        if self.pop_out_docks_back(tab) {
            "Dock back into the main window".into()
        } else {
            "Pop out into its own window".into()
        }
    }

    fn on_pop_out(&mut self, tab: &mut Tab) {
        use crate::panels::DockMove;
        let mv = if self.window.is_some() {
            DockMove::DockBack(*tab)
        } else {
            DockMove::PopOut(*tab)
        };
        self.ed.ui.dock_moves.push(mv);
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, tab: &mut Tab, _path: egui_dock::NodePath) {
        use crate::panels::DockMove;
        if *tab == Tab::Viewport {
            return;
        }
        let alone = self.window.is_some()
            && self.ed.ui.popped.iter().find(|(k, _)| Some(k.as_str()) == self.window).is_some_and(|(_, t)| t.len() == 1);
        let floating = self.window.is_none() && self.ed.ui.floating_tabs.contains(tab);
        if !alone && ui.button("Pop Out").clicked() {
            self.ed.ui.dock_moves.push(DockMove::PopOut(*tab));
        }
        if self.window.is_none() && !floating && ui.button("Float in Window").clicked() {
            self.ed.ui.dock_moves.push(DockMove::Float(*tab));
        }
        if floating && ui.button("Dock Back").clicked() {
            self.ed.ui.dock_moves.push(DockMove::Unfloat(*tab));
        }
        if self.window.is_some() && ui.button("Dock Back").clicked() {
            self.ed.ui.dock_moves.push(DockMove::DockBack(*tab));
        }
        let others: Vec<&(String, String)> = self.windows.iter().filter(|(k, _)| Some(k.as_str()) != self.window).collect();
        if !others.is_empty() {
            ui.menu_button("Move to Window", |ui| {
                for (k, title) in others {
                    if ui.button(title).clicked() {
                        self.ed.ui.dock_moves.push(DockMove::MoveTo(*tab, k.clone()));
                    }
                }
            });
        }
        if let Tab::PlayClient(cid) = *tab {
            if let Some((idx, name, is_inspected, mut hq)) = self.ed.game.play.as_ref().and_then(|s| {
                let idx = s.client_windows.iter().position(|w| w.client_id == cid)?;
                let w = &s.client_windows[idx];
                Some((idx, w.name.clone(), s.inspected_client == Some(idx), w.full_quality))
            }) {
                ui.separator();
                if ui
                    .selectable_label(is_inspected, format!("Inspect {name} in Explorer"))
                    .clicked()
                {
                    if let Some(s) = self.ed.game.play.as_mut() {
                        s.inspected_client = if is_inspected { None } else { Some(idx) };
                    }
                    self.ed.ui.play_inspect_pinned = !is_inspected;
                    ui.close();
                }
                if ui
                    .checkbox(&mut hq, "Full Quality (HQ)")
                    .on_hover_text("Keep this Client at full quality & frame rate even when unfocused")
                    .changed()
                {
                    if let Some(w) = self
                        .ed
                        .game
                        .play
                        .as_mut()
                        .and_then(|s| s.client_windows.get_mut(idx))
                    {
                        w.full_quality = hq;
                    }
                }
                if ui
                    .button(RichText::new(format!("Disconnect {name}")).color(egui::Color32::from_rgb(220, 95, 95)))
                    .clicked()
                {
                    self.ed.ui.play_client_disconnect_req = Some(cid);
                    ui.close();
                }
            }
        }
    }

    fn fill_tab_bar(&self, tabs: &[Tab]) -> Option<bool> {
        // Single panel / PlayClient leaves keep Studio's full-width centred title bar;
        // document tabs (Viewport / Scripts) and multi-tab leaves use real compact tabs.
        let single_panel = tabs.len() == 1 && !matches!(tabs[0], Tab::Viewport | Tab::Script(_));
        Some(single_panel && !crate::editor_layout::slim())
    }

    fn leaf_tab_style_override(
        &self,
        tabs: &[Tab],
        _tab: &Tab,
        global_style: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        let single_panel = tabs.len() == 1 && !matches!(tabs[0], Tab::Viewport | Tab::Script(_));
        if !single_panel {
            return None;
        }
        let mut s = global_style.clone();
        s.active.bg_fill = theme::panel_dark();
        s.active.outline_color = egui::Color32::TRANSPARENT;
        s.active.corner_radius = egui::CornerRadius::ZERO;
        s.focused.bg_fill = theme::panel_dark();
        s.focused.outline_color = egui::Color32::TRANSPARENT;
        s.focused.corner_radius = egui::CornerRadius::ZERO;
        s.active_with_kb_focus = s.active.clone();
        s.focused_with_kb_focus = s.focused.clone();
        s.hline_below_active_tab_name = true;
        Some(s)
    }

    fn no_tab_bar(&self, tabs: &[Tab]) -> bool {
        // The 3D view alone: no strip with the place's name over it.
        tabs == [Tab::Viewport]
    }

    fn show_eject_in_context_menu(&self, _tab: &Tab) -> bool {
        false
    }

    fn allowed_in_windows(&self, tab: &mut Tab) -> bool {
        // Dragged out, a tab becomes a panel window; the 3D view stays.
        *tab != Tab::Viewport
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        // The place tab's × is File > Close Place (not while playing).
        *tab != Tab::Viewport || self.ed.game.play_status().is_none()
    }

    fn on_close(&mut self, tab: &mut Tab) -> egui_dock::tab_viewer::OnCloseResponse {
        if *tab == Tab::Viewport {
            // Closing the place goes back to the Start Page (asks first
            // when there are unsaved changes); the tab itself stays.
            self.ed.request(PendingAction::Close);
            return egui_dock::tab_viewer::OnCloseResponse::Ignore;
        }
        if let Tab::Plugin(n) = *tab {
            // The plugin hears of it (BindToClose, or Enabled = false) and
            // the panel goes when the widget is disabled.
            self.ed.plugin_widget_close(n);
            return egui_dock::tab_viewer::OnCloseResponse::Ignore;
        }
        if let Tab::Script(r) = *tab {
            self.ed.live_script_closed(r);
        }
        if let Tab::PlayClient(cid) = *tab {
            let mut closed_focused = false;
            if let Some(s) = self.ed.game.play.as_mut() {
                if let Some(idx) = s.client_windows.iter().position(|w| w.client_id == cid) {
                    s.client_windows[idx].close_window();
                    if s.focused_client == Some(idx) {
                        s.focused_client = None;
                        closed_focused = true;
                    }
                    if s.inspected_client == Some(idx) {
                        s.inspected_client = None;
                        self.ed.ui.play_inspect_pinned = false;
                    }
                }
            }
            if closed_focused && self.ed.game.is_multi_window() {
                self.ed.switch_to_viewport = true;
            }
        }
        egui_dock::tab_viewer::OnCloseResponse::Close
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }

    fn clear_background(&self, tab: &Tab) -> bool {
        !matches!(tab, Tab::Viewport | Tab::PlayClient(_))
    }
}

impl RengeApp {
    /// Another dock is on screen: nothing was resized by hand.
    pub(crate) fn forget_dock_sizes(&mut self) {
        self.dock_size_tracker = Default::default();
    }

    fn reset_document_tabs(&mut self) {
        if std::mem::take(&mut self.ed.document_tabs_reset) {
            crate::panels::close_document_tabs(&mut self.dock, &mut self.panels);
            strip_disabled_native_tabs(&mut self.dock, &mut self.panels, &self.ed);
            self.ed.ui.popped.clear();
            self.ed.ui.viewport_group.clear();
        }
    }

    /// Draws each panel window (its own OS window: an immediate viewport),
    /// then does the frame's pop-out / dock-back moves and turns tabs
    /// dragged out of a dock into windows. `dock_rect`: the main dock's
    /// area (a popped tab's window opens over where it was).
    fn panel_windows(&mut self, ctx: &egui::Context, windows: &[(String, String)], dock_rect: egui::Rect) {
        self.panels.remember_windows();
        if !self.panels.popped.is_empty() {
            crate::hypr::float_panel_windows();
        }
        let mut closed = Vec::new();
        for (i, w) in self.panels.popped.iter_mut().enumerate() {
            let id = w.viewport_id();
            // If the OS already requested closing this popped-out panel window,
            // dock its tabs back immediately and omit `show_viewport_immediate`
            // so eframe tears down the secondary window cleanly without painting
            // an extra frame into a closing HWND.
            if ctx.input(|inp| inp.raw.viewports.get(&id).is_some_and(|v| v.close_requested())) {
                closed.push(i);
                continue;
            }
            if !w.preplaced {
                w.preplaced = true;
                crate::hypr::preplace(&w.app_id(), w.wm_restore.as_ref(), w.open_size(), w.open_pos());
            }
            if std::mem::take(&mut w.focus) {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            let ed = &mut self.ed;
            // eframe panics ("the user callback was never called") when it
            // can't make the window this frame (no event loop context, or
            // the platform refused the window: seen on a Windows host's hidden
            // desktop). That's not fatal: skip the window this frame, and
            // after a run of failures dock its tabs back.
            let builder = w.builder();
            let shown = renge_core::crash::recoverable(std::panic::AssertUnwindSafe(|| ctx.show_viewport_immediate(id, builder, |ui, class| {
                ed.ui.popped_class = Some(class);
                let vctx = ui.ctx().clone();
                if vctx.input(|i| i.focused) && crate::os_clipboard::take_pending_paste_key().is_some() {
                    vctx.input_mut(|i| {
                        apply_wayland_paste_events(&mut i.events);
                    });
                }
                w.track(&vctx);
                let key = w.key.clone();
                let single_leaf = w
                    .dock
                    .iter_surfaces()
                    .filter(|s| !s.is_empty())
                    .count()
                    == 1
                    && w.dock
                        .main_surface()
                        .iter()
                        .filter(|n| n.is_leaf())
                        .count()
                        == 1;
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(theme::bg()))
                    .show(ui, |ui| {
                        DockArea::new(&mut w.dock)
                            .id(egui::Id::new(("panel_window_dock", &key)))
                            .style(theme::dock_style(ui.style()))
                            .show_add_buttons(false)
                            .show_leaf_collapse_buttons(false)
                            .show_leaf_close_all_buttons(false)
                            .show_inside(
                                ui,
                                &mut Viewer { ed: &mut *ed, window: Some(&key), single_leaf, windows },
                            );
                    });
                vctx.input(|i| i.viewport().close_requested())
            })));
            let close = match shown {
                Ok(c) => {
                    w.fails = 0;
                    c
                }
                Err(_) => {
                    w.fails += 1;
                    eprintln!("Renge Engine: panel window {} could not be shown ({} frames)", w.key, w.fails);
                    ctx.request_repaint();
                    w.fails >= renge_core::mech::PANEL_WINDOW_MAX_FAILS
                }
            };
            if close {
                // Closing the window docks its panels back (not lost).
                closed.push(i);
            }
        }
        let docked_back = !closed.is_empty();
        for i in closed.into_iter().rev() {
            self.panels.dock_back_window(&mut self.dock, i);
        }
        if docked_back {
            ctx.request_repaint();
        }
        // Tabs dragged out of a panel window's dock: windows of their own.
        let zoom = ctx.zoom_factor();
        let mut adopted = Vec::new();
        for w in self.panels.popped.iter_mut() {
            let mut sub = crate::panels::Panels::default();
            let origin = w.pos.map(|p| egui::pos2(p[0] / zoom, p[1] / zoom));
            sub.adopt_floating(&mut w.dock, origin, zoom);
            adopted.extend(sub.popped);
        }
        self.panels.popped.retain(|w| w.dock.iter_all_tabs().next().is_some());
        for mut w in adopted {
            w.key = self.panels.free_key(w.tabs()[0].key());
            self.panels.popped.push(w);
        }
        // Main window: its outer top-left on the screen (None on Wayland).
        let origin = ctx.input(|i| {
            let v = i.viewport();
            match (v.outer_rect, v.inner_rect) {
                (Some(_), Some(inner)) => Some(inner.min),
                _ => None,
            }
        });
        // (Tabs dragged out of the main dock stay floating inside it.)
        for mv in std::mem::take(&mut self.ed.ui.dock_moves) {
            match &mv {
                crate::panels::DockMove::Float(t) => {
                    let Some(path) = self.dock.find_main_surface_tab(t).map(|(n, i)| (n, i)) else { continue };
                    let rect = self.dock.main_surface()[path.0]
                        .get_leaf()
                        .map(|l| l.rect)
                        .filter(|r| r.is_finite() && r.width() > 50.0 && r.height() > 50.0)
                        .unwrap_or_else(|| egui::Rect::from_center_size(dock_rect.center(), egui::vec2(420.0, 320.0)));
                    let Some(found) = self.dock.find_tab(t) else { continue };
                    let Some(tab) = self.dock.remove_tab(found) else { continue };
                    let max_sz = (dock_rect.size() - egui::vec2(16.0, 16.0)).max(egui::vec2(180.0, 140.0));
                    let sz = rect.size().min(max_sz);
                    let pos = (rect.min + egui::vec2(24.0, 24.0)).clamp(
                        dock_rect.min + egui::vec2(4.0, 4.0),
                        (dock_rect.max - sz - egui::vec2(4.0, 4.0)).max(dock_rect.min + egui::vec2(4.0, 4.0)),
                    );
                    let surface = self.dock.add_window(vec![tab]);
                    if let Some(w) = self.dock.get_window_state_mut(surface) {
                        w.set_position(pos).set_size(sz);
                    }
                    continue;
                }
                crate::panels::DockMove::Unfloat(t) => {
                    if let Some(found) = self.dock.find_tab(t).filter(|p| !p.surface.is_main()) {
                        if let Some(tab) = self.dock.remove_tab(found) {
                            // (not the remembered whole-layout snapshot: it was
                            // taken with this tab floating and would float it again)
                            let mut homes = self.panels.homes.clone();
                            homes.remove("__topology");
                            crate::panels::place(&mut self.dock, tab, &homes);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            // A popped tab opens about where it sat, at its size.
            let tab = match &mv {
                crate::panels::DockMove::PopOut(t) => Some(*t),
                _ => None,
            };
            let rect = tab
                .and_then(|t| self.dock.find_main_surface_tab(&t))
                .and_then(|(n, _)| self.dock.main_surface()[n].get_leaf().map(|l| l.rect))
                .filter(|r| r.is_finite() && r.width() > 50.0 && r.height() > 50.0)
                .unwrap_or_else(|| egui::Rect::from_center_size(dock_rect.center(), egui::vec2(420.0, 320.0)));
            let size = [(rect.width() * zoom).max(320.0), (rect.height() * zoom).max(220.0)];
            let pos = origin.filter(|_| rect.is_finite()).map(|o| [(o.x + rect.min.x) * zoom, (o.y + rect.min.y) * zoom]);
            self.panels.apply(&mut self.dock, mv, size, pos);
        }
    }
}

/// Ensures `events` carries live Wayland clipboard text when `wayland_dnd`
/// owns the compositor's primary `wl_data_device` (e.g. Hyprland) and
/// `smithay-clipboard` therefore never received `wl_data_device.selection`.
/// Returns `true` if `events` contains an `egui::Event::Paste` afterwards.
fn apply_wayland_paste_events(events: &mut Vec<egui::Event>) -> bool {
    let mut has_paste = events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
    let owns_wayland_selection = crate::wayland_dnd::owns_primary_selection();
    if !has_paste || owns_wayland_selection {
        if let Some(text) = crate::wayland_dnd::read_selection_text() {
            if has_paste {
                events.retain(|e| !matches!(e, egui::Event::Paste(_)));
            }
            events.push(egui::Event::Paste(text));
            has_paste = true;
        } else if has_paste && owns_wayland_selection {
            // The live Wayland clipboard holds non-text data (e.g. an image or
            // Studio instance); drop stale XWayland text `arboard` returned.
            events.retain(|e| !matches!(e, egui::Event::Paste(_)));
            has_paste = false;
        }
    }
    has_paste
}

impl RengeApp {
    /// The graphics driver stopped, and nothing can be drawn any more: keeps
    /// the open place and starts the editor again, which offers it back.
    /// Returns where that can't work.
    fn start_again_after_gpu(&mut self, why: &str) {
        if !self.ed.autosave.enabled {
            return;
        }
        self.ed.autosave_now();
        crate::studio_settings::flush();
        renge_core::renge_settings::flush();
        if renge_core::platform::start_again(&[]).is_ok() {
            renge_core::crash::report("the graphics driver stopped", why);
            std::process::exit(1);
        }
    }
}

impl eframe::App for RengeApp {
    fn on_exit(&mut self) {
        self.ed.flush_clip_scene();
        self.ed.flush_camera_state();
        self.ed.autosave.on_clean_exit();
        crate::studio_settings::flush();
        renge_core::renge_settings::flush();
        renge_render::pipeline_cache::save(true);
        crate::plugin_host::widgets_ui::on_exit();
        if let Some(s) = self.layout.as_mut() {
            s.save(&self.dock, &self.panels, &self.ed);
        }
    }
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Coalesce consecutive pointer moves so a slow frame never stalls on
        // dozens of queued intermediate Move events.
        coalesce_pointer_moves(&mut raw.events);
        // A scripted run's window on Windows sits on the real desktop: the
        // person's (or an idle session's) mouse pointer over it would hover
        // and click like the script (a ribbon tooltip in a screenshot). Linux
        // runs them in a headless gamescope with no pointer; here the real
        // pointer is dropped before the script's own input goes in.
        if cfg!(windows)
            && (self.ed.harness.selftest.is_some() || self.ed.harness.run.screenshot.is_some() || self.ed.harness.ui_shots.is_some())
            && std::env::var_os("RENGE_VISIBLE_TESTS").is_none()
        {
            raw.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::PointerMoved(_)
                        | egui::Event::MouseMoved(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::PointerGone
                        | egui::Event::MouseWheel { .. }
                        | egui::Event::Touch { .. }
                )
            });
        }
        // When the OS clipboard holds only custom binary data (e.g.
        // `application/x-renge-engine` copied from Studio or Renge)
        // with no `text/plain`, `egui-winit` swallows Ctrl+V without emitting
        // `Event::Paste` or `Event::Key(V)`. Synthesise an empty `Event::Paste`
        // when no text widget wants keyboard input so editor Paste / Paste Into
        // shortcuts still fire.
        self.ed.pending_paste_into = false;
        crate::wayland_dnd::drain_into_raw_input(ctx, raw);
        if raw.focused || self.panels.popped.is_empty() {
            if let Some(shift) = crate::os_clipboard::take_pending_paste_key() {
                let has_paste = apply_wayland_paste_events(&mut raw.events);
                if !ctx.egui_wants_keyboard_input()
                    && !self.ed.gui_gizmo.is_editing_text()
                    && !self.ed.plugin_ui.has_text_focus()
                {
                    if !has_paste {
                        self.ed.pending_paste_into = shift;
                        raw.events.push(egui::Event::Paste(String::new()));
                    } else if shift {
                        self.ed.pending_paste_into = true;
                    }
                }
            } else {
            }
        }
        if let Some(t) = self.ed.harness.selftest.as_mut() {
            t.inject(raw);
        }
        if !self.ed.harness.run.input.actions.is_empty() {
            self.ed.harness_inject(raw);
        }
        if let Some(u) = self.ed.harness.ui_shots.as_mut() {
            u.inject(raw);
        }
        let game_owns_tab = self.ed.game.play_game_input()
            || (self.ed.game.is_multi_window() && self.ed.game.focused_play_client().is_some());
        if game_owns_tab && ctx.memory(|m| m.focused().is_none()) {
            renge_player::keys::PhysicalKeys::keep_tab_for_game(raw);
        }
        self.ed.fullscreen_input(raw);
        self.ed.game.phys.ingest(raw);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // eframe can run logic without a UI pass when the root is hidden.
        if ctx.input(|i| i.viewport().visible() == Some(false)) {
            Self::tick_plugins(&mut self.ed, &mut self.last_plugin_tick, Instant::now());
            Self::schedule_plugin_repaint(&self.ed, ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(why) = renge_render::gpu_health::lost_report() {
            self.start_again_after_gpu(&why);
        }
        renge_render::gpu_health::check();
        // The driver's pipeline cache goes to disk once a burst of pipeline
        // builds is over (pipeline_cache.rs): the next start skips them.
        renge_render::pipeline_cache::save(false);
        if let Some(message) = renge_render::gpu_health::take_uncaptured() {
            self.ed.warn(message);
        }
        self.last_ui_frame = Some(Instant::now());
        if self.egui_ctx.is_none() {
            renge_core::load_trace::mark("first ui pass");
            let ctx_clone = ui.ctx().clone();
            self.egui_ctx = Some(ctx_clone);
        }
        crate::present_trace::mark("ui0");
        self.frame(ui);
        crate::present_trace::mark("ui1");
    }
}

const PLUGIN_IDLE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
/// Play's step while the window gets no redraws (Studio's 60 Hz).
const HIDDEN_PLAY_INTERVAL: std::time::Duration = std::time::Duration::from_micros(16_667);
/// Team Create alone: often enough that edits keep arriving in order.
const HIDDEN_LIVE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);
/// MCP calls still running (yielding Luau, Play, waits) while the window gets no redraws.
const HIDDEN_MCP_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

/// Simulation-rate tracker over the last 0.5 s. Each physics step is 1/240 s of
/// simulated time, so the reading is simulated seconds per real second scaled
/// to 60: real-time speed reads 60, and any slowdown reads lower.
/// Samples of `None` (physics not available yet) are skipped rather than
/// counted as zero, so a session starting up does not show a false dip.
#[derive(Default)]
pub struct SimRateCounter {
    samples: std::collections::VecDeque<(Instant, u64)>,
    rate: f32,
}

impl SimRateCounter {
    const WINDOW: std::time::Duration = std::time::Duration::from_millis(500);
    /// Reading at real-time speed.
    const REAL_TIME_HZ: f32 = 60.0;

    pub fn reset(&mut self) {
        self.samples.clear();
        self.rate = 0.0;
    }

    /// Records the session's cumulative physics step count at `now`. A count
    /// that moves backwards means a new session began, so the window restarts.
    pub fn record(&mut self, now: Instant, steps: Option<u64>) -> f32 {
        let Some(steps) = steps else {
            return self.rate;
        };
        if self.samples.back().is_some_and(|&(_, prev)| steps < prev) {
            self.reset();
        }
        self.samples.push_back((now, steps));
        while self.samples.len() > 2
            && self
                .samples
                .front()
                .is_some_and(|&(t, _)| now.saturating_duration_since(t) > Self::WINDOW)
        {
            self.samples.pop_front();
        }
        if let (Some(&(t0, s0)), Some(&(t1, s1))) = (self.samples.front(), self.samples.back()) {
            let span = t1.saturating_duration_since(t0).as_secs_f32();
            if span > 0.0 {
                let sim_seconds = (s1 - s0) as f32 / mech::PHYSICS_HZ;
                self.rate = sim_seconds / span * Self::REAL_TIME_HZ;
            }
        }
        self.rate
    }
}

/// Sliding-window frame-rate tracker using true wall-time harmonic mean
/// (`frames / elapsed`) over the last 0.5 s rather than an arithmetic EMA of
/// `1 / dt` (which over-reports FPS under frame-time jitter and lags behind
/// sudden frame drops).
#[derive(Default)]
pub struct FpsCounter {
    stamps: std::collections::VecDeque<Instant>,
    fps: f32,
}

impl FpsCounter {
    const WINDOW: std::time::Duration = std::time::Duration::from_millis(500);
    const MAX_SAMPLES: usize = 256;

    pub fn reset(&mut self) {
        self.stamps.clear();
    }

    /// Records a completed primary display frame at `now` (`last_work_ms` is
    /// the previous frame's CPU/GPU submission work in milliseconds, used to
    /// distinguish an idle on-demand sleep from an actual multi-hundred-ms stall).
    pub fn record(&mut self, now: Instant, last_work_ms: f32, active: bool) -> f32 {
        // Ignore sub-millisecond duplicate passes in the same display frame.
        if let Some(&prev) = self.stamps.back() {
            let delta = now.saturating_duration_since(prev);
            if delta < std::time::Duration::from_micros(500) {
                return self.fps;
            }
            // If the editor was idle in on-demand Edit mode (long sleep with low
            // work time), start a fresh window so the idle gap doesn't skew FPS.
            if !active && delta > Self::WINDOW && last_work_ms < 200.0 {
                self.stamps.clear();
                self.stamps.push_back(now);
                return self.fps;
            }
        }
        self.stamps.push_back(now);
        while self.stamps.len() > Self::MAX_SAMPLES {
            self.stamps.pop_front();
        }
        while self.stamps.len() > 2
            && self
                .stamps
                .front()
                .is_some_and(|&oldest| now.saturating_duration_since(oldest) > Self::WINDOW)
        {
            self.stamps.pop_front();
        }
        if self.stamps.len() >= 2 {
            let span = now
                .saturating_duration_since(*self.stamps.front().unwrap())
                .as_secs_f32();
            if span > 0.0 {
                self.fps = ((self.stamps.len() - 1) as f32 / span).clamp(0.0, 999.0);
            }
        }
        self.fps
    }
}

impl RengeApp {
    /// The window is there: frame timing starts now, so opening it isn't
    /// counted as one long frame.
    pub fn on_resumed(&mut self) {
        let now = Instant::now();
        self.ed.last_frame = now;
        self.last_hidden_tick = now;
        self.last_mcp_bg_tick = now;
        self.ed.fps_counter.reset();
        self.ed.sim_rate_counter.reset();
        self.ed
            .game
            .account
            .refresh_avatar_if_stale(std::time::Duration::from_secs(15));
        if renge_core::default_scripts::studio_dir().is_none() {
            renge_core::studio_content::spawn_background_install_if_missing();
        }
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// Work due between frames: plugin ticks, and while the compositor sends
    /// no redraws (`hidden`: another workspace, or minimized)
    /// the playtest, Team Create, and MCP server, which stay responsive behind
    /// other windows/apps.
    pub fn tick_between_frames(&mut self, now: Instant, hidden: bool) -> Option<Instant> {
        let plugins = self.tick_plugins_between_frames(now);
        let sim = if hidden { self.hidden_tick(now) } else { None };
        let mcp = if hidden { self.tick_mcp_between_frames(now) } else { None };
        [plugins, sim, mcp].into_iter().flatten().min()
    }

    fn tick_mcp_between_frames(&mut self, now: Instant) -> Option<Instant> {
        if self.ed.place_loading() || !self.ed.mcp.is_background_active() {
            return None;
        }
        let ctx = self.egui_ctx.clone()?;
        let urgent = self.ed.mcp.has_urgent_work() || self.ed.mcp.has_work();
        let interval = if urgent {
            HIDDEN_MCP_INTERVAL
        } else {
            std::time::Duration::from_millis(200)
        };
        self.last_mcp_bg_tick = now;
        self.ed.mcp_tick(&ctx);
        let has_work = self.ed.mcp.has_urgent_work() || self.ed.mcp.has_work();
        return has_work.then(|| now + HIDDEN_MCP_INTERVAL);
        let next_interval = if has_work {
            std::time::Duration::from_millis(25)
        } else {
            std::time::Duration::from_millis(200)
        };
        Some(self.last_mcp_bg_tick + next_interval)
    }

    /// What keeps running in a hidden window (Performance > Hidden window).
    /// Fixed-step and harness runs stay frame-driven, so they replay the same.
    fn hidden_interval(&self) -> Option<std::time::Duration> {
        let ed = &self.ed;
        if renge_core::renge_settings::performance_value("background") == "pause"
            || ed.game.fixed_dt.is_some()
            || ed.harness.run.screenshot.is_some()
            || ed.harness.run.bench.is_some()
            || ed.harness.selftest.is_some()
            || ed.place_loading()
        {
            return None;
        }
        if ed.game.play.is_some() {
            Some(HIDDEN_PLAY_INTERVAL)
        } else {
            (ed.live_session_open() || ed.steam_active()).then_some(HIDDEN_LIVE_INTERVAL)
        }
    }

    /// The simulation part of a frame, with nothing drawn: Play steps with no
    /// keys held (the window lost focus), Team Create applies what arrived.
    fn hidden_tick(&mut self, now: Instant) -> Option<Instant> {
        let interval = self.hidden_interval()?;
        if now >= self.last_hidden_tick + interval {
            let _p = renge_core::bench::scope("hidden_tick");
            self.last_hidden_tick = now;
            self.watchdog.hidden();
            let ed = &mut self.ed;
            ed.game.frame_no += 1;
            let dt = now.saturating_duration_since(ed.last_frame).as_secs_f32();
            ed.last_frame = now;
            ed.game.poll_assets();
            ed.poll_pending_decal_replaces();
            ed.flush_output_changes();
            if ed.game.play.is_some() {
                let step = ed.game.play_step(dt);
                ed.play_tick_hidden(step);
            }
            if let Some(ctx) = self.egui_ctx.clone() {
                // (no overlays: nothing is drawn until the window shows)
                ed.hud.viewport_drawn = false;
                ed.cloud_poll(&ctx);
            }
        }
        let interval = self.hidden_interval()?;
        Some(self.last_hidden_tick + interval)
    }

    fn edit_plugins_paused_for_play(ed: &Editor) -> bool {
        (ed.game.play.is_some() || ed.game.is_play_starting())
            && ed.game.fixed_dt.is_none()
            && ed.harness.plugins_started
            && ed.harness.selftest.is_none()
            && !ed.plugins.has_pending_commands()
    }

    pub fn tick_plugins_between_frames(&mut self, now: Instant) -> Option<Instant> {
        if Self::edit_plugins_paused_for_play(&self.ed) {
            return None;
        }
        let active_audio = self.ed.game.play.is_none() && self.ed.game.edit_audio.has_active();
        if self.ed.place_loading() || (!self.ed.plugins.needs_idle_tick() && !active_audio) {
            return None;
        }
        let interval = if active_audio {
            std::time::Duration::from_millis(33)
        } else {
            PLUGIN_IDLE_INTERVAL
        };
        if now >= self.last_plugin_tick + interval {
            Self::tick_plugins(&mut self.ed, &mut self.last_plugin_tick, now);
            self.ed.edit_audio_tick();
            self.plugins_ticked_between_frames = true;
        }
        let still_audio = self.ed.game.play.is_none() && self.ed.game.edit_audio.has_active();
        (!self.ed.place_loading() && (self.ed.plugins.needs_idle_tick() || still_audio))
            .then(|| {
                self.last_plugin_tick
                    + if still_audio {
                        std::time::Duration::from_millis(33)
                    } else {
                        PLUGIN_IDLE_INTERVAL
                    }
            })
    }

    fn tick_plugins(ed: &mut Editor, last_tick: &mut Instant, now: Instant) {
        let _p = renge_core::bench::scope("plugin_tick");
        let dt = now.saturating_duration_since(std::mem::replace(last_tick, now)).as_secs_f32();
        let step = ed.game.fixed_dt.map_or_else(|| frame_grid(dt) as f64, f64::from);
        ed.plugin_tick(step);
    }

    fn schedule_plugin_repaint(ed: &Editor, ctx: &egui::Context) {
        if !ed.place_loading() && !Self::edit_plugins_paused_for_play(ed) && ed.plugins.needs_idle_tick() {
            // Frame-driven work (RunService, timers, and yielding services
            // such as HTTP) still needs a tick. Cap the idle gap at 100 ms
            // without keeping the renderer at its normal refresh rate.
            ctx.request_repaint_after(PLUGIN_IDLE_INTERVAL);
        }
    }

    /// One frame, in eframe's window or offscreen (src/offscreen.rs).
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        // A display frame ends here and the next begins (the profiler gathers
        // every thread's records at this boundary).
        if !crate::native_loop::NATIVE_FRAMES.load(std::sync::atomic::Ordering::Relaxed) {
            renge_core::profiler::frame(renge_core::profiler::FrameKind::Render);
        }
        // (the whole frame, for --bench: the editor's and --no-ui's alike)
        let _frame_scope = renge_core::bench::scope("frame");
        renge_core::sim_clock::advance();
        if std::env::var_os("RENGE_GAME_CLOCK").is_none() {
            if let Some(sim_dt) = renge_core::sim_clock::dt_f64() {
                renge_engine::runtime::advance_sim_clock_frame(sim_dt);
            }
        }
        let ctx = ui.ctx().clone();
        let cur_theme_rev = theme::rev();
        if cur_theme_rev != self.applied_theme_rev {
            theme::apply(&ctx);
            crate::editor_chrome::configure(&ctx);
            self.applied_theme_rev = cur_theme_rev;
        }
        let cur_font_rev = crate::addons::font_config_rev();
        let cur_studio_gen = renge_core::studio_content::generation();
        if renge_engine::fallback::poll(&ctx)
            || cur_font_rev != self.applied_font_rev
            || cur_studio_gen != self.applied_studio_content_gen
        {
            crate::addons::apply_fonts(&ctx);
            self.applied_font_rev = cur_font_rev;
            self.applied_studio_content_gen = cur_studio_gen;
            ctx.request_repaint();
        }
        self.watchdog.begin(ctx.input(|i| !i.viewport().minimized.unwrap_or(false)) && (self.ed.game.play.is_some() || self.ed.harness.run.screenshot.is_some()));
        let ed = &mut self.ed;
        // Files opened from Finder (double-click, Open With, the Dock icon).
        #[cfg(target_os = "macos")]
        for p in crate::macos::take_opened() {
            ed.open_dropped_file(p);
        }
        ed.poll_file_dialogs();
        ed.poll_model_imports();
        crate::assistant::gen_tools::poll_edit_procedural_models(ed, &ctx);
        if let Some(result) = ed.export_jobs.poll(&ctx) {
            match result {
                Ok((message, skipped)) => { ed.system(message); if skipped > 0 { ed.warn(format!("{skipped} objects skipped; see export diagnostics")); } }
                Err(e) if e == "Export cancelled" => ed.info(e),
                Err(e) => ed.error(format!("Export failed: {e}")),
            }
        }
        if ed.pending_model_imports > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect()
            });
            let drop_pos = (!dropped.is_empty()).then(|| crate::wayland_dnd::drop_cursor_pos(&ctx)).flatten();
            let dropped = if ed.asset_browser_takes(drop_pos) { ed.take_assets(dropped); Vec::new() } else { dropped };
            for path in dropped {
                match renge_core::file_types::ext(&path).as_str() {
                    "renge" | "rengex" => ed.request(PendingAction::Open(Some(path))),
                    ext if !ed.start.visible && renge_core::asset_import::is_supported_import_ext(ext) => {
                        ed.insert_model_file_at(path, drop_pos);
                    }
                    _ => {}
                }
            }
        }
        if std::mem::take(&mut ed.ui.check_updates_requested) {
            self.updater.check_now();
        }
        if let crate::update::Action::Restart = self.updater.show(&ctx) {
            ed.request(PendingAction::Restart);
        }
        ed.game.frame_no += 1;
        let frame_start = Instant::now();
        let now = Instant::now();
        let dt = now.duration_since(ed.last_frame).as_secs_f32();
        ed.last_frame = now;
        renge_core::load_trace::frame(ed.game.frame_no.saturating_sub(1) as u64, dt as f64 * 1000.0);
        if ctx.current_pass_index() == 0 {
            ed.fps = ed.fps_counter.record(now, ed.last_work_ms, ed.game.is_playing());
            if ed.game.is_playing() {
                ed.sim_rate = ed.sim_rate_counter.record(now, ed.game.play_sim_steps());
            } else {
                ed.sim_rate_counter.reset();
                ed.sim_rate = 0.0;
            }
        }
        ed.hud = HudStats::default();
        ed.game.poll_assets();
        ed.poll_pending_decal_replaces();
        ed.flush_output_changes();
        self.watchdog.stage("asset polling", "Play tick: scripts/physics");
        let play_starting = ed.poll_play_start();
        if play_starting {
            ctx.request_repaint();
        }
        if ed.game.play.is_some() && !renge_core::profiler::pixel_inspect::freeze_frame() {
            ed.game.pre_capture_focused_client_input(&ctx);
            let step = ed.game.play_step(dt);
            if ed.game.fixed_dt.is_some() && ed.harness.run.play_started.is_some() {
                ed.harness.run.advance_play_game_time(step, ed.game.fixed_dt);
            }
            let _p = renge_core::bench::scope("play_tick");
            crate::present_trace::mark("sim0");
            ed.play_tick(&ctx, step);
            crate::present_trace::mark("sim1");
        }
        self.watchdog.stage("Play tick", "plugins");
        if ctx.input(|i| i.viewport().visible() != Some(false)) {
            // While interactive Play starts or runs, pause periodic Edit-mode
            // plugin ticking on the hidden saved edit DataModel so heavy
            // user plugins (Eclipse Animator, Moon Animator, etc.) never stall
            // Play frames on the UI thread; Edit plugins resume immediately on
            // Stop or whenever an Edit plugin command/trigger is pending.
            let play_paused = Self::edit_plugins_paused_for_play(ed);
            if !std::mem::take(&mut self.plugins_ticked_between_frames) && !play_paused {
                Self::tick_plugins(ed, &mut self.last_plugin_tick, now);
                ed.edit_audio_tick();
            }
            Self::schedule_plugin_repaint(ed, &ctx);
        }
        self.watchdog.stage("plugins", "project and scene synchronization");
        ed.project_tick();
        ed.file_sync_tick();
        ed.autosave_tick(&ctx);
        ed.start_preview_tick(&ctx);
        ed.plugins_tick();
        ed.addons_host_tick(&ctx);
        if ed.native_tool_loaded(crate::plugin_host::builtin_suite::TOOLBOX_ID) {
            ed.toolbox_tick(&ctx);
        }
        if ed.native_tool_loaded(crate::plugin_host::builtin_suite::ASSET_MANAGER_ID) {
            ed.asset_manager_tick(&ctx);
        }
        ed.tick_pending_asset_retries(&ctx);
        if ed.native_tool_loaded(crate::plugin_host::builtin_suite::TOOLBOX_ID) {
            ed.toolbox_harness_tick();
        }
        if self.ed.harness.run.no_ui {
            self.no_ui_frame(ui, &ctx, frame_start, dt);
            return;
        }
        // The immersive view leaves the complete dock tree and panel registry
        // untouched. The common Play/plugin/project ticks above still run.
        self.ed.fullscreen_dispatch(&ctx);
        let must_leave = self.ed.document_tabs_reset
            || self.ed.confirm_discard.is_some()
            || self.ed.confirm_saving.is_some()
            || self.ed.autosave.recovery_prompt_open
            || self.ed.project_choice.is_some()
            || ctx.input(|i| i.viewport().close_requested());
        if must_leave {
            self.ed.leave_viewport_fullscreen(&ctx);
            self.ed.viewport_fullscreen.finish_restoring();
        }
        if self.ed.viewport_fullscreen.hiding_chrome() {
            if self.ed.viewport_fullscreen.take_save_layout() {
                if let Some(s) = self.layout.as_mut() {
                    // Persist the original dock/window geometry, never the fullscreen
                    // rect. This also covers closing/crashing during the view.
                    s.save(&self.dock, &self.panels, &self.ed);
                }
            }
            self.fullscreen_frame(ui, &ctx, frame_start, dt);
            return;
        }
        let ed = &mut self.ed;
        // A folder with several project files: which one to open.
        if let Some((dir, files)) = ed.project_choice.clone() {
            let mut pick = None;
            let mut open = true;
            egui::Window::new("Open project")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(&ctx, |ui| {
                    ui.label(format!("{} has several project files:", dir.display()));
                    for f in &files {
                        let n = crate::project::name_of(f).to_string();
                        let label = if n == "default.project.json" { format!("{n} (default)") } else { n };
                        if ui.button(label).clicked() {
                            pick = Some(f.clone());
                        }
                    }
                });
            if let Some(f) = pick {
                ed.project_choice = None;
                ed.open_project(&f);
            } else if !open {
                ed.project_choice = None;
            }
        }
        ed.sync_explorer_to_selection();
        {
            let _p = renge_core::bench::scope("scene_sync");
            ed.game.scene.sync(&mut ed.game.doc);
        }

        if ctx.input(|i| i.viewport().close_requested())
            && !ed.start.visible
            && ed.leave_check() != crate::cloud_ui::live_status::Leave::Free
            && ed.harness.run.screenshot.is_none()
            && ed.harness.selftest.is_none()
            && ed.harness.run.bench.is_none()
            && ed.harness.ui_shots.is_none()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ed.confirm_discard = Some(PendingAction::Quit);
        }
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("reset_dock")))
            .unwrap_or(false)
        {
            // Reset Layout: panel windows close, their tabs go back too.
            let popped: Vec<Tab> = self.panels.popped_tabs().collect();
            self.panels = crate::panels::Panels::default();
            self.dock_size_tracker = Default::default();
            self.dock = default_dock_for(self.ed.builtin_tools);
            strip_disabled_native_tabs(&mut self.dock, &mut self.panels, &self.ed);
            for t in popped {
                if self.dock.find_tab(&t).is_none()
                    && native_tab_enabled(t, &self.ed)
                    && !matches!(t, Tab::AvatarSettings | Tab::AnimationGraph | Tab::TerrainEditor | Tab::Toolbox | Tab::AssetManager | Tab::FileSync | Tab::Assistant | Tab::Generator | Tab::ControllerEmulator | Tab::Bytecode)
                {
                    crate::panels::place(&mut self.dock, t, &self.panels.homes);
                }
            }
        }

        self.sync_editor_layout();
        self.reset_document_tabs();
        let ed = &mut self.ed;
        if (ctx.zoom_factor() - ed.ui.zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(ed.ui.zoom);
        }
        crate::window_chrome::sync(&ctx, !ed.ui.setup_open
            && !(ed.start.visible && ctx.content_rect().width() < 680.0));
        // First-run / quick Setup Screen (theme, layout, perf, haptics).
        if ed.setup_screen_ui(ui) {
            ed.account_window(&ctx);
            self.watchdog.complete();
            return;
        }
        // The Start Page replaces the editor's chrome until something opens.
        if ed.start_page_ui(ui) {
            if !ed.harness.ui_due.is_empty() {
                for a in std::mem::take(&mut ed.harness.ui_due) {
                    ed.ui_action(&ctx, &a);
                }
                ctx.request_repaint();
            }
            ed.confirm_ui(&ctx);
            ed.autosave_windows(&ctx);
            ed.about_ui(&ctx);
            if ed.plugin_store.ui.open {
                ed.plugin_manager_ui(&ctx);
            }
            ed.studio_settings_ui(&ctx);
            ed.debug_report_ui(&ctx);
            ed.manage_addons_ui(&ctx);
            ed.addon_permissions_ui(&ctx);
            ed.addon_modals_ui(&ctx);
            ed.command_palette_ui(&ctx);
            ed.addon_toasts_ui(&ctx);
            ed.account_window(&ctx);
            ed.cloud_windows(&ctx);
            if ed.game.doc.id != ed.start.doc_id {
                ed.start.visible = false;
                ctx.request_repaint();
            }
            ed.mcp_windows(&ctx);
            ed.mcp_tick(&ctx);
            ed.export_jobs.modal(&ctx, true);
            if ed.harness.run.screenshot.is_some() {
                ed.harness_tick(&ctx, &self.watchdog);
                ctx.request_repaint();
            }
            if ed.game.account.busy() || ed.game.assets.busy() {
                ctx.request_repaint();
            }
            ed.generator_floating_popovers_ui(&ctx);
        crate::christmas::paint_overlay(&ctx);
            self.watchdog.complete();
            return;
        }
        self.watchdog.stage("scene synchronization", "dock UI and GPU viewport preparation");
        ed.mcp_ensure_init();
        let deferred_grid = ed.shortcuts(&ctx);
        ed.game.cam.ndc_offset = glam::Vec2::ZERO;

        ed.ui.space.update(&ctx);
        let compact = ed.ui.space.compact;
        {
            let _p = renge_core::bench::scope("editor_chrome");
            let slim = crate::editor_layout::slim();
            if slim {
                ed.slim_header(ui);
            } else {
                crate::editor_chrome::panel(ui, renge_addons::chrome::Role::Menu, theme::menu_bar(), |ui, fill| {
                    egui::Panel::top("menu")
                        .frame(
                            egui::Frame::new()
                                .fill(fill)
                                .inner_margin(egui::Margin {
                                    left: 6,
                                    right: 6,
                                    top: 2,
                                    bottom: 2,
                                }),
                        )
                        .show(ui, |ui| {
                            let _p = renge_core::bench::scope("menu_bar");
                            let _ = ed.studio_menu_bar(ui);
                        })
                });
                if ed.start.visible {
                    ctx.request_repaint();
                }
                crate::editor_chrome::panel(ui, renge_addons::chrome::Role::Rail, theme::panel(), |ui, fill| {
                    egui::Panel::top("testbar")
                        .frame(
                            egui::Frame::new()
                                .fill(fill)
                                .inner_margin(egui::Margin {
                                    left: 8,
                                    right: 8,
                                    top: if compact { 2 } else { 4 },
                                    bottom: if compact { 2 } else { 4 },
                                }),
                        )
                        .show(ui, |ui| {
                            let _p = renge_core::bench::scope("test_toolbar");
                            ed.studio_top_row(ui);
                        })
                });
                if !ed.ui.space.collapsed() {
                    let pad = if compact || ed.ui.space.icons_only() { 2 } else { 4 };
                    crate::editor_chrome::panel(ui, renge_addons::chrome::Role::Ribbon, theme::panel(), |ui, fill| {
                        egui::Panel::top("toolbar")
                            .frame(
                                egui::Frame::new()
                                    .fill(fill)
                                    .inner_margin(egui::Margin {
                                        left: 6,
                                        right: 6,
                                        top: pad,
                                        bottom: pad,
                                    }),
                            )
                            .show(ui, |ui| {
                                let _p = renge_core::bench::scope("ribbon");
                                ed.studio_ribbon(ui);
                            })
                    });
                } else {
                    ed.plugins_tab_hidden();
                    ed.hud.ribbon_rect = None;
                    ed.hud.ribbon_layer = None;
                }
            }
            let status = ed.ui.show_status_bar;
            if status {
                crate::editor_chrome::panel(ui, renge_addons::chrome::Role::Status, theme::panel_dark(), |ui, fill| {
                    egui::Panel::bottom("status")
                        .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(8, 3)))
                        .show(ui, |ui| ed.status_bar(ui))
                });
            }
            if crate::editor_layout::active() == crate::editor_layout::EditorLayout::Strip {
                egui::Panel::left("side_strip")
                    .resizable(false)
                    .exact_size(renge_core::mech::EDITOR_STRIP_CELL + 10.0)
                    .frame(egui::Frame::new().fill(theme::panel()).inner_margin(5))
                    .show(ui, |ui| ed.side_strip(ui));
            }
            ed.native_plugins_bottom_bars(ui);
        }

        // Editor::start_run requests this when a playtest begins.
        if std::mem::take(&mut self.ed.switch_to_viewport) {
            if let Some(loc) = self.dock.find_tab(&Tab::Viewport) {
                let _ = self.dock.set_active_tab(loc);
            }
        }
        self.ed.ui.play_client_frame_dt = dt;
        self.ed.ui.play_client_popped_focused = None;
        self.ed.ui.play_client_main_drawn.clear();
        self.ed.ui.play_client_main_clicked = None;
        self.ed.ui.play_server_drawn = false;
        self.ed.ui.play_server_clicked = false;
        self.sync_play_client_tabs(&ctx);

        let _dock_scope = renge_core::bench::scope("dock_panels");
        let windows: Vec<(String, String)> = self.panels.popped.iter().map(|w| (w.key.clone(), w.title())).collect();
        let mut dock_rect = egui::Rect::NOTHING;
        let mut dock_sep_w = 1.0_f32;
        let mut dock_sep_extra = 175.0_f32;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg()))
            .show(ui, |ui| {
                self.ed.ui.floating_tabs = self
                    .dock
                    .iter_surfaces_indexed()
                    .filter(|(i, _)| !i.is_main())
                    .flat_map(|(_, s)| s.iter_all_tabs().map(|(_, t)| *t).collect::<Vec<_>>())
                    .collect();
                let style = theme::dock_style(ui.style());
                dock_sep_w = style.separator.width;
                dock_sep_extra = style.separator.extra;
                dock_rect = ui.max_rect();
                DockArea::new(&mut self.dock)
                    .style(style.clone())
                    .show_add_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_leaf_close_all_buttons(false)
                    .show_inside(ui, &mut Viewer { ed: &mut self.ed, window: None, single_leaf: false, windows: &windows });
                if dock_rect != ui.max_rect() {
                    self.paint_dock_strips(ui, dock_rect, &style);
                }
            });
        drop(_dock_scope);
        {
            let (dock_resized, sizes_changed) = self.dock_size_tracker.sync_after_dock_ui(
                &mut self.dock,
                &mut self.panels,
                dock_sep_w,
                dock_sep_extra,
                ctx.pixels_per_point(),
                egui_dock::is_dragging_separator(&ctx),
            );
            if dock_resized {
                ctx.request_repaint();
            }
            if sizes_changed {
                self.ed.ui.layout_dirty = true;
            }
        }
        self.reset_document_tabs();
        if self.ed.viewport_fullscreen.take_reopen_panels() {
            for w in &mut self.panels.popped {
                w.reopen_at_last_geometry();
            }
        }
        self.panel_windows(&ctx, &windows, dock_rect);
        self.reconcile_play_client_focus(&ctx);
        self.reset_document_tabs();
        // Window > Explorer / Properties / Output / Character Settings toggles
        // (in a panel window too), new panels where Studio docks them
        // (src/panels.rs, never over the 3D view), and which panels are
        // open (their checkmarks next frame).
        use crate::panels::Location;
        // `toolbox:ui:width:<px>` (Toolbox layout checks): the side-by-side
        // split holding the Toolbox gives it that width.
        if let Some(px) = self.ed.toolbox.ui.want_width.take() {
            // The split changes after this frame's draw: a layout report
            // waits for the next one (src/toolbox/glue.rs).
            self.ed.toolbox.ui.action_seq += 1;
            if let Some(path) = self.dock.find_tab(&Tab::Toolbox) {
                let mut node = path.node;
                let tree = &mut self.dock[path.surface];
                while let Some(parent) = node.parent() {
                    if let egui_dock::Node::Horizontal(sp) = &mut tree[parent] {
                        let w = sp.rect.width();
                        if w > px {
                            let f = (px / w).clamp(0.05, 0.95);
                            sp.fraction = if node.is_left() { f } else { 1.0 - f };
                        }
                        break;
                    }
                    node = parent;
                }
                if let Some((spot, frac)) = crate::panels::measure_panel_edge_size(&self.dock, Tab::Toolbox) {
                    self.panels.set_size(Tab::Toolbox, spot, frac);
                }
            }
        }
        if let Some(on) = renge_engine::gui::share().microprofiler_req.take() {
            self.ed.ui.panel_requests.push((Tab::Profiler, Some(on)));
        }
        for (tab, want) in std::mem::take(&mut self.ed.ui.panel_requests) {
            if !native_tab_enabled(tab, &self.ed) {
                self.panels.take(&mut self.dock, &tab);
                continue;
            }
            let found = self.panels.locate(&self.dock, &tab);
            let open = want.unwrap_or(found.is_none());
            match (found, open) {
                (Some(_), false) => {
                    if let Some((spot, frac)) = crate::panels::measure_panel_edge_size(&self.dock, tab) {
                        self.panels.seed_size(tab, spot, frac);
                    }
                    self.panels.take(&mut self.dock, &tab);
                }
                (Some(Location::Main(at)), true) => {
                    {
                        let prev_active = self.dock.main_surface()[at.node]
                            .get_leaf()
                            .and_then(|l| l.tabs().get(l.active.0).copied());
                        if let Some(prev) = prev_active.filter(|&p| p != tab) {
                            if let Some((spot, frac)) =
                                crate::panels::measure_panel_edge_size(&self.dock, prev)
                            {
                                self.panels.seed_size(prev, spot, frac);
                            }
                        }
                        let _ = self.dock.set_active_tab(at);
                        if prev_active.is_some_and(|p| p != tab) {
                            if let Some((spot, _)) =
                                crate::panels::measure_panel_edge_size(&self.dock, tab)
                            {
                                let desired = self.panels.desired_size(tab, spot);
                                if crate::panels::apply_panel_edge_size(
                                    &mut self.dock,
                                    tab,
                                    desired,
                                    dock_sep_w,
                                    dock_sep_extra,
                                    ctx.pixels_per_point(),
                                ) {
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }
                }
                (Some(Location::Popped(i, at)), true) => {
                    let w = &mut self.panels.popped[i];
                    let _ = w.dock.set_active_tab(at);
                    w.focus = true;
                }
                (None, true) => {
                    if self.panels.restore_window(&self.dock, tab) {
                        // Restored the hidden panel in its original OS window.
                    } else if let Some(size) = crate::plugin_host::widgets_ui::float_size(&tab) {
                        // A plugin's Float widget: a floating window of the dock
                        // (it can be docked by its tab), centred on the main
                        // window as Studio's (src/plugin_host/widgets_ui.rs).
                        let size = egui::vec2(size[0].max(60.0), size[1].max(40.0)).min(dock_rect.size() - egui::vec2(8.0, 8.0));
                        let at = dock_rect.center() - size / 2.0;
                        let surface = self.dock.add_window(vec![tab]);
                        if let Some(w) = self.dock.get_window_state_mut(surface) {
                            w.set_position(at).set_size(size);
                        }
                    } else if tab == Tab::Profiler && std::env::var_os("RENGE_PROFILER_DOCKED").is_some() {
                        // (checks: docked under the 3D view so a window shot shows both)
                        crate::panels::place(&mut self.dock, tab, &self.panels.homes);
                    } else if tab == Tab::Profiler {
                        // (the mockup's size, smaller on a small screen)
                        let size = egui::vec2(1440.0, 900.0).min(ctx.content_rect().size() * 0.92);
                        {
                            self.panels.pop_out(tab, [size.x, size.y], None);
                        }
                    } else if crate::panels::placement(tab.key()).floats {
                        {
                            self.panels.pop_out(tab, [420.0, 520.0], None);
                        }
                    } else {
                        let before_edges = crate::panels::occupied_edges(&self.dock);
                        crate::panels::place(&mut self.dock, tab, &self.panels.homes);
                        if let Some((node, tab_idx)) = self.dock.find_main_surface_tab(&tab) {
                            if let Some((spot, _)) =
                                crate::panels::measure_panel_edge_size(&self.dock, tab)
                            {
                                let was_empty = !crate::panels::edge_occupied(before_edges, spot);
                                let tabbed = self.dock.main_surface()[node]
                                    .tabs()
                                    .is_some_and(|ts| ts.len() > 1);
                                if was_empty || tabbed {
                                    let _ = self.dock.set_active_tab(egui_dock::TabPath {
                                        surface: egui_dock::SurfaceIndex::main(),
                                        node,
                                        tab: tab_idx,
                                    });
                                    let desired = self.panels.desired_size(tab, spot);
                                    if crate::panels::apply_panel_edge_size(
                                        &mut self.dock,
                                        tab,
                                        desired,
                                        dock_sep_w,
                                        dock_sep_extra,
                                        ctx.pixels_per_point(),
                                    ) {
                                        ctx.request_repaint();
                                    }
                                }
                            }
                        }
                    }
                }
                (None, false) => {}
            }
        }
        self.dock_size_tracker.refresh(&self.dock);
        {
            crate::plugin_host::widgets_ui::set_dock_area(dock_rect);
            let (dock, panels) = (&self.dock, &self.panels);
            self.ed.plugin_ui_note_open(|t| panels.locate(dock, t).is_some());
            // Float widgets' windows sized so their content is Studio's client area.
            for (tab, size) in self.ed.plugin_float_fixes() {
                if let Some(path) = self.dock.find_tab(&tab) {
                    if let Some(w) = self.dock.get_window_state_mut(path.surface) {
                        w.set_size(size);
                    }
                }
            }
            self.ed.plugin_drag_tick(&ctx);
            self.ed.plugin_widget_shots(&ctx);
        }
        self.ed.ui.panels_open = [
            (Tab::Explorer, "Explorer"),
            (Tab::Properties, "Properties"),
            (Tab::Output, "Output"),
            (Tab::Drafts, "Drafts"),
            (Tab::Bytecode, "Bytecode"),
            (Tab::Docs, "Docs"),
            (Tab::AvatarSettings, "Character Settings"),
            (Tab::AnimationGraph, "Animation Graph"),
            (Tab::TerrainEditor, "Terrain Editor"),
            (Tab::Toolbox, "Toolbox"),
            (Tab::AssetManager, Tab::AssetManager.title()),
            (Tab::FileSync, "File Sync"),
            (Tab::Assistant, "AI Assistant"),
            (Tab::Generator, "Material Generator"),
            (Tab::ControllerEmulator, "Controller Emulator"),
            (Tab::Profiler, "MicroProfiler"),
        ]
        .into_iter()
        .filter(|(t, _)| self.panels.locate(&self.dock, t).is_some())
        .map(|(_, n)| n)
        .collect();
        if !self.ed.ui.panels_open.contains("Animation Graph") {
            self.ed.rest_animation_graph();
        }
        if self.ed.avatar_settings_open {
            self.ed.ui.panels_open.insert("Character Settings");
        }
        self.ed.ui.open_addon_panels = self
            .dock
            .iter_all_tabs()
            .chain(self.panels.popped.iter().flat_map(|w| w.dock.iter_all_tabs()))
            .filter_map(|(_, t)| match t {
                Tab::Addon(id) => Some((*id).to_string()),
                _ => None,
            })
            .collect();
        // The Controller Emulator's panel is the controller's switch (its
        // tab's close button turns it off).
        self.ed.device_sim.controller = self.ed.ui.panels_open.contains("Controller Emulator");
        // Closing the MicroProfiler stops recording.
        if self.ed.profiler.is_some() && !self.ed.ui.panels_open.contains("MicroProfiler") {
            self.ed.profiler = None;
            if let Some(r) = self.ed.game.renderer.as_mut() {
                r.release_pixel_probe();
            }
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        let doc_rev_before = self.ed.game.doc.revision;
        self.ed.native_plugins_tick();
        if self.ed.game.doc.revision != doc_rev_before {
            ctx.request_repaint();
        }
        let ed = &mut self.ed;
        ed.open_script_tabs(&ctx, &mut self.dock, &mut self.panels);
        crate::panels::record_homes(&self.dock, &mut self.panels.homes);
        self.ed.ui.popped = self.panels.popped.iter().map(|w| (w.key.clone(), w.tabs())).collect();
        // A script tab in front of the 3D view (plugin toolbar buttons
        // without ClickableWhenViewportHidden grey out: ui_ribbon.rs).
        self.ed.ui.viewport_hidden = self.dock.find_main_surface_tab(&Tab::Viewport).is_some_and(|(n, t)| {
            matches!(&self.dock.main_surface()[n], egui_dock::Node::Leaf(l) if l.active != t)
        });
        self.ed.ui.viewport_group = self
            .dock
            .find_main_surface_tab(&Tab::Viewport)
            .and_then(|(n, _)| self.dock.main_surface()[n].tabs().map(|t| t.to_vec()))
            .unwrap_or_default();
        if let Some(s) = self.layout.as_mut() {
            if self.ed.viewport_fullscreen.active() {
                if self.ed.viewport_fullscreen.take_save_layout() {
                    s.save(&self.dock, &self.panels, &self.ed);
                }
            } else if std::mem::take(&mut self.ed.ui.layout_dirty)
                || ctx.input(|i| i.pointer.any_released())
            {
                s.save(&self.dock, &self.panels, &self.ed);
            } else {
                s.tick(&ctx, &self.dock, &self.panels, &self.ed);
            }
        }
        let ed = &mut self.ed;
        ed.finish_grid_shortcut(&ctx, deferred_grid);
        ed.ui.space.settings_ui(&ctx);
        ed.number_sequence_editor_ui(&ctx);
        ed.color_sequence_editor_ui(&ctx);
        ed.insert_popup_ui(&ctx);
        ed.script_global_find_ui(&ctx);
        ed.about_ui(&ctx);
        ed.avatar_settings_window(&ctx);
        ed.debug_report_ui(&ctx);
        ed.plugins_ui(&ctx);
        ed.studio_settings_ui(&ctx);
        ed.manage_addons_ui(&ctx);
        ed.addon_permissions_ui(&ctx);
        ed.addon_modals_ui(&ctx);
        ed.command_palette_ui(&ctx);
        ed.addon_toasts_ui(&ctx);
        ed.user_screenshot_tick(&ctx);
        renge_engine::runtime::domains::assets_cloud::capture::frame_tick(&ctx, ed.game.viewport_rect);
        ed.confirm_ui(&ctx);
        ed.autosave_windows(&ctx);
        ed.account_window(&ctx);
        if ed.native_tool_loaded(crate::plugin_host::builtin_suite::RIG_BUILDER_ID) {
            ed.character_builder_window(&ctx);
        }
        ed.cloud_windows(&ctx);
        ed.mcp_windows(&ctx);
        self.watchdog.stage("dock UI", "harness and screenshot readback");
        self.finish_frame(&ctx, frame_start, dt);
    }
}

impl RengeApp {
    /// Synchronizes `Tab::PlayClient(client_id)` tabs in the native `Panels` /
    /// `egui_dock` system with `PlaySession.client_windows`:
    /// - New clients open popped out into their own OS window by default on
    ///   desktop.
    /// - Users can dock them as tabs, split them, float them in-window, or pop
    ///   them back out using Renge's standard tab/window controls.
    /// - Disconnected or hidden clients are removed cleanly from main and popped docks.
    fn sync_play_client_tabs(&mut self, ctx: &egui::Context) {
        if !self.ed.game.is_multi_window() {
            self.ed.ui.play_inspect_pinned = false;
            let stale: Vec<Tab> = self
                .dock
                .iter_all_tabs()
                .chain(self.panels.popped.iter().flat_map(|w| w.dock.iter_all_tabs()))
                .filter_map(|(_, t)| matches!(t, Tab::PlayClient(_)).then_some(*t))
                .collect();
            if stale.is_empty() {
                return;
            }
            // A Client tab in front of the 3D view at Stop gives way to the
            // Viewport, not to whichever tab sat before it in the strip.
            let client_in_front = self.dock.find_main_surface_tab(&Tab::Viewport).is_some_and(|(n, _)| {
                matches!(
                    &self.dock.main_surface()[n],
                    egui_dock::Node::Leaf(l) if matches!(l.tabs.get(l.active.0), Some(Tab::PlayClient(_)))
                )
            });
            for tab in stale {
                self.panels.take(&mut self.dock, &tab);
            }
            if client_in_front {
                if let Some(at) = self.dock.find_tab(&Tab::Viewport) {
                    let _ = self.dock.set_active_tab(at);
                }
            }
            return;
        }
        if self.ed.ui.play_inspect_pinned
            && self
                .ed
                .game
                .play
                .as_ref()
                .and_then(|s| s.inspected_client)
                .is_none()
        {
            self.ed.ui.play_inspect_pinned = false;
        }
        let place_title = play_place_title(&self.ed.game.doc.title).to_string();
        let live: Vec<(usize, u64, bool, bool, String)> = self
            .ed
            .game
            .play
            .as_ref()
            .map(|s| {
                s.client_windows
                    .iter()
                    .enumerate()
                    .map(|(i, w)| (i, w.client_id, w.open, w.focus_requested, w.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // Remove tabs for disconnected or closed clients.
        let stale: Vec<Tab> = self
            .dock
            .iter_all_tabs()
            .chain(self.panels.popped.iter().flat_map(|w| w.dock.iter_all_tabs()))
            .filter_map(|(_, t)| match *t {
                Tab::PlayClient(cid)
                    if !live.iter().any(|(_, id, open, _, _)| *id == cid && *open) =>
                {
                    Some(*t)
                }
                _ => None,
            })
            .collect();
        for tab in stale {
            self.panels.take(&mut self.dock, &tab);
        }
        let embedded = self.ed.ui.popped_class == Some(egui::ViewportClass::EmbeddedWindow);
        let open_mode = self.ed.ui.play_client_open_mode.effective(embedded);
        let beside_viewport = self.ed.game.play_client_default_placement()
            == renge_player::play::PlayClientDefaultPlacement::DockedBesideViewport;
        let initial_focus_cid = self
            .ed
            .game
            .play
            .as_ref()
            .and_then(|s| s.focused_client.and_then(|i| s.client_windows.get(i)))
            .map(|w| w.client_id);
        for (idx, cid, open, focus_req, name) in &live {
            if !*open {
                continue;
            }
            let tab = Tab::PlayClient(*cid);
            let viewport_leaf = beside_viewport
                .then(|| self.dock.find_main_surface_tab(&Tab::Viewport))
                .flatten();
            match self.panels.locate(&self.dock, &tab) {
                // Play Solo: the Client tab sits in the Viewport's tab strip.
                None if viewport_leaf.is_some() => {
                    let (node, viewport_at) = viewport_leaf.expect("checked above");
                    let tree = self.dock.main_surface_mut();
                    if let egui_dock::Node::Leaf(leaf) = &mut tree[node] {
                        leaf.append_tab(tab);
                        if !*focus_req {
                            leaf.active = viewport_at;
                        }
                    }
                    if *focus_req {
                        tree.set_focused_node(node);
                        if let Some(s) = self.ed.game.play.as_mut() {
                            s.focused_client = Some(*idx);
                        }
                    }
                }
                None => match open_mode {
                    crate::studio_ui::PlayClientOpenMode::OsWindow => {
                        let pi = self.panels.pop_out(tab, [960.0, 540.0], None);
                        self.panels.popped[pi].title_override =
                            Some(format!("{name} — {place_title}"));
                        if *focus_req || initial_focus_cid == Some(*cid) {
                            self.panels.popped[pi].focus = true;
                        }
                    }
                    crate::studio_ui::PlayClientOpenMode::Docked => {
                        crate::panels::place(&mut self.dock, tab, &self.panels.homes);
                        if *focus_req {
                            if let Some(at) = self.dock.find_tab(&tab) {
                                let _ = self.dock.set_active_tab(at);
                            }
                            if let Some(s) = self.ed.game.play.as_mut() {
                                s.focused_client = Some(*idx);
                            }
                        }
                    }
                    crate::studio_ui::PlayClientOpenMode::InAppFloating => {
                        let screen = ctx.content_rect();
                        let w_px = (screen.width() * 0.46).clamp(360.0, 760.0);
                        let h_px = (screen.height() * 0.52).clamp(240.0, 520.0);
                        let stagger = (*idx as f32) * 32.0;
                        let pos = egui::pos2(
                            (screen.left() + 48.0 + stagger)
                                .min((screen.right() - w_px - 16.0).max(screen.left() + 8.0)),
                            (screen.top() + 124.0 + stagger)
                                .min((screen.bottom() - h_px - 32.0).max(screen.top() + 80.0)),
                        );
                        let surface = self.dock.add_window(vec![tab]);
                        if let Some(win) = self.dock.get_window_state_mut(surface) {
                            win.set_position(pos).set_size(egui::vec2(w_px, h_px));
                        }
                        if *focus_req || initial_focus_cid == Some(*cid) {
                            if let Some(s) = self.ed.game.play.as_mut() {
                                s.focused_client = Some(*idx);
                            }
                        }
                    }
                },
                Some(crate::panels::Location::Popped(pi, at)) => {
                    if *focus_req {
                        let w = &mut self.panels.popped[pi];
                        let _ = w.dock.set_active_tab(at);
                        w.focus = true;
                    }
                }
                Some(crate::panels::Location::Main(at)) => {
                    if *focus_req {
                        let _ = self.dock.set_active_tab(at);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        if let Some(s) = self.ed.game.play.as_mut() {
                            s.focused_client = Some(*idx);
                        }
                    }
                }
            }
            if *focus_req {
                if let Some(w) = self
                    .ed
                    .game
                    .play
                    .as_mut()
                    .and_then(|s| s.client_windows.get_mut(*idx))
                {
                    w.focus_requested = false;
                }
            }
        }
        // Keep popped OS window titles in sync with their active PlayClient tab.
        for w in &mut self.panels.popped {
            let tabs = w.tabs();
            if !tabs.is_empty() && tabs.iter().all(|t| matches!(t, Tab::PlayClient(_))) {
                let active_cid = w
                    .dock
                    .find_active_focused()
                    .and_then(|(_, t)| match *t {
                        Tab::PlayClient(cid) => Some(cid),
                        _ => None,
                    })
                    .or_else(|| match tabs[0] {
                        Tab::PlayClient(cid) => Some(cid),
                        _ => None,
                    });
                w.title_override = active_cid.and_then(|cid| {
                    live.iter()
                        .find(|(_, id, ..)| *id == cid)
                        .map(|(_, _, _, _, name)| format!("{name} — {place_title}"))
                });
            } else if w.title_override.is_some() {
                w.title_override = None;
            }
        }
    }

    /// Reconciles `PlaySession.focused_client` and pending tab-menu disconnects
    /// after both the main `DockArea` and popped `panel_windows` have rendered.
    fn reconcile_play_client_focus(&mut self, ctx: &egui::Context) {
        if let Some(cid) = self.ed.ui.play_client_disconnect_req.take() {
            if let Some(idx) = self
                .ed
                .game
                .play
                .as_ref()
                .and_then(|s| s.client_windows.iter().position(|w| w.client_id == cid))
            {
                self.ed.remove_play_client(idx);
            }
        }
        if !self.ed.game.is_multi_window() {
            if self.ed.game.client_main_grab.is_some()
                || self.ed.game.client_main_cursor_hidden.is_some()
            {
                self.ed.game.release_main_client_mouse(ctx);
            }
            return;
        }
        let main_focused = ctx.input(|i| i.focused);
        if self.ed.game.client_main_grab.is_some() || self.ed.game.client_main_cursor_hidden.is_some() {
            let owner_cid = self
                .ed
                .game
                .client_main_grab
                .as_ref()
                .map(|(cid, _)| *cid)
                .or(self.ed.game.client_main_cursor_hidden);
            let owner_drawn = main_focused
                && owner_cid.is_some_and(|cid| {
                    self.ed
                        .game
                        .play
                        .as_ref()
                        .and_then(|s| s.client_windows.iter().position(|w| w.client_id == cid))
                        .is_some_and(|idx| self.ed.ui.play_client_main_drawn.contains(&idx))
                });
            if !owner_drawn {
                self.ed.game.release_main_client_mouse(ctx);
            }
        }
        let any_pressed = ctx.input(|i| i.pointer.any_pressed());
        let dock_focused_client = any_pressed
            .then(|| self.dock.find_active_focused().map(|(_, t)| *t))
            .flatten()
            .and_then(|t| match t {
                Tab::PlayClient(cid) => self
                    .ed
                    .game
                    .play
                    .as_ref()
                    .and_then(|s| s.client_windows.iter().position(|w| w.client_id == cid)),
                _ => None,
            });
        let popped_focused = self.ed.ui.play_client_popped_focused;
        let server_drawn = self.ed.ui.play_server_drawn;
        let server_clicked = self.ed.ui.play_server_clicked;
        let main_clicked = self.ed.ui.play_client_main_clicked;
        let main_drawn = &self.ed.ui.play_client_main_drawn;
        if let Some(s) = self.ed.game.play.as_mut() {
            if let Some(idx) = popped_focused {
                s.focused_client = Some(idx);
            } else if main_focused {
                if server_clicked {
                    s.focused_client = None;
                } else if let Some(idx) = main_clicked {
                    s.focused_client = Some(idx);
                } else if let Some(idx) = dock_focused_client.filter(|idx| main_drawn.contains(idx)) {
                    // Clicking a floating/split PlayClient's title or tab bar focuses it too.
                    s.focused_client = Some(idx);
                } else if !server_drawn && main_drawn.len() == 1 {
                    // Docked as a tab covering Tab::Viewport: owning tab gets focus automatically.
                    s.focused_client = Some(main_drawn[0]);
                } else if main_drawn.is_empty() {
                    s.focused_client = None;
                } else if let Some(cur) = s.focused_client {
                    if !main_drawn.contains(&cur) {
                        s.focused_client = if server_drawn {
                            None
                        } else {
                            main_drawn.first().copied()
                        };
                    }
                } else if !server_drawn {
                    s.focused_client = main_drawn.first().copied();
                }
            } else {
                // Keep the active client when OS focus leaves all Renge
                // viewports (e.g. an OS screenshot overlay or another app) so
                // the active Play viewport stays at full quality and doesn't
                // flicker to low-res preview. Keyboard/mouse capture and cursor
                // grab remain gated on OS window focus.
                s.focused_client = s
                    .focused_client
                    .filter(|&i| s.client_windows.get(i).is_some_and(|w| w.open));
            }
        }
    }

    /// The end of every frame, the editor's and the no-UI mode's: the
    /// harness (shots, input, --luau), control, --bench, and repaints.
    fn finish_frame(&mut self, ctx: &egui::Context, frame_start: Instant, dt: f32) {
        let ctx = ctx.clone();
        let ed = &mut self.ed;
        ed.export_jobs.modal(&ctx, false);
        if ed.game.is_play_starting() {
            let screen = ctx.content_rect();
            let area = egui::Area::new(egui::Id::new("play_starting_pill"))
                .order(egui::Order::Foreground);
            let area = if ed.game.viewport_rect.is_positive() && ed.game.viewport_rect.width() > 240.0 {
                let vp = ed.game.viewport_rect;
                area.fixed_pos(egui::pos2(vp.center().x, vp.min.y + 12.0))
                    .pivot(egui::Align2::CENTER_TOP)
            } else if let Some(ribbon) = ed.hud.ribbon_rect {
                area.fixed_pos(egui::pos2(screen.center().x, ribbon.max.y + 12.0))
                    .pivot(egui::Align2::CENTER_TOP)
            } else {
                area.anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, screen.top() + 56.0))
            };
            area.show(&ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::panel_dark().gamma_multiply(0.94))
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                    .corner_radius(egui::CornerRadius::same(16))
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(140),
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new("Starting Play…").strong());
                            if ui.small_button("Cancel").clicked() {
                                ed.game.cancel_play_start();
                            }
                        });
                    });
            });
        }
        ed.generator_floating_popovers_ui(&ctx);
        crate::christmas::paint_overlay(&ctx);
        ed.harness_tick(&ctx, &self.watchdog);
        #[cfg(unix)]
        ed.control_tick(&ctx);
        ed.mcp_tick(&ctx);
        ed.assistant_tick(&ctx);
        ed.edit_audio_tick();
        ed.tick_camera_state();
        ed.ui_shots_tick(&ctx);
        let work_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
        ed.last_work_ms = work_ms;
        ed.game.quality_frame_cpu_ms = Some(work_ms);
        if renge_core::profiler::active() {
            renge_player::profiler_counters::sample(&ed.game);
            {
                thread_local! { static TC: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) }; }
                TC.with(|tc| {
                    let (mut s, mut r) = tc.get();
                    use std::sync::atomic::Ordering::Relaxed;
                    use renge_core::profiler::Cat;
                    renge_player::profiler_counters::rate_from_total("Team Create sent", Cat::Network, renge_net::rtcio::BYTES_SENT.load(Relaxed), &mut s);
                    renge_player::profiler_counters::rate_from_total("Team Create received", Cat::Network, renge_net::rtcio::BYTES_RECEIVED.load(Relaxed), &mut r);
                    tc.set((s, r));
                });
            }
        }
        // RENGE_GPU_TIMING: resolve this frame's GPU timestamps, collect finished ones.
        if let Some(rs) = ed.game.render_state.as_ref().filter(|_| renge_render::gpu_timing::on()) {
            // (after the frame's submits, which may still be on the render
            // thread; a job only while GPU spans are timed)
            let (device, queue) = (rs.device.clone(), rs.queue.clone());
            renge_render::render_thread::run(move || renge_render::gpu_timing::end_frame(&device, &queue));
        }
        if ed.harness.run.bench_frame(&mut ed.game, &ctx, work_ms, dt) {
            ed.finish_run(&ctx, "bench");
        }
        let throttle = ed.game.play.is_some()
            && renge_engine::runtime::THROTTLE_FRAMERATE.load(std::sync::atomic::Ordering::Relaxed);
        if throttle
            && ed.drag.is_none()
            && !ed.game.assets.busy()
            && !ed.props.has_pending_decal_replaces()
            && !ed.game.textures.decoding()
            && !ed.game.materials_busy()
            && ed.harness.run.screenshot.is_none()
            && ed.harness.selftest.is_none()
            && !ed.game.account.busy()
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(1.0 / renge_core::mech::APP_THROTTLE_FPS));
        } else if ed.drag.is_some()
            || ed.game.play.is_some()
            || ed.game.is_play_starting()
            || (ed.game.play.is_none() && ed.game.edit_audio.has_active())
            || ed.game.assets.busy()
            || ed.props.has_pending_decal_replaces()
            || ed.game.textures.decoding()
            || ed.game.materials_busy()
            || ctx.input(|i| i.pointer.any_down() || !i.keys_down.is_empty())
            || ed.harness.run.screenshot.is_some()
            || ed.harness.selftest.is_some()
            || ed.game.account.busy()
        {
            ctx.request_repaint();
        } else if let Some(delay) = ed.game.lighting.lightgrid_repaint_delay(ed.game.is_playing()) {
            if delay.is_zero() {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(delay);
            }
        }
        self.watchdog.complete();
    }

    /// Fullscreen uses the existing viewport renderer, not a second game or
    /// GPU surface. The root window is resized by eframe/winit as usual.
    fn fullscreen_frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, frame_start: Instant, dt: f32) {
        let ed = &mut self.ed;
        {
            let _p = renge_core::bench::scope("scene_sync");
            ed.game.scene.sync(&mut ed.game.doc);
        }
        if (ctx.zoom_factor() - ed.ui.zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(ed.ui.zoom);
        }
        ed.cloud_poll(ctx);
        // No editor shortcut pass: all ordinary keys belong to the game.
        ed.game_keys(ctx);
        self.watchdog.stage("scene synchronization", "fullscreen viewport");
        ed.ui.play_client_frame_dt = dt;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg()))
            .show(ui, |ui| {
                let _p = renge_core::bench::scope("viewport");
                // Multi-client Play: the root view is the Server; the focused
                // Client lives in a dock tab that is not drawn here.
                match ed.game.focused_play_client().filter(|_| ed.game.is_multi_window()) {
                    Some(idx) => {
                        let client_rect = ui.available_rect_before_wrap();
                        if client_rect.is_positive() {
                            let layer = ui.layer_id();
                            ed.game.viewport_rect = client_rect;
                            ed.hud.viewport_layer = Some(layer);
                        }
                        ed.game.render_client_window_opts(
                            ui, idx, ed.harness.run.started, ed.ui.play_client_frame_dt, true, true,
                        );
                    }
                    None => ed.immersive_viewport_ui(ui),
                }
            });
        ed.fullscreen_hint(ctx);
        ed.user_screenshot_tick(ctx);
        renge_engine::runtime::domains::assets_cloud::capture::frame_tick(ctx, ed.game.viewport_rect);
        self.watchdog.stage("fullscreen viewport", "harness and screenshot readback");
        self.finish_frame(ctx, frame_start, dt);
    }

    /// `--no-ui`: the 3D view alone over the whole window, nothing of the
    /// editor built or drawn (no menus, ribbon, dock, Explorer, Properties,
    /// Output, status bar, panel windows or editor shortcuts). In Edit state
    /// the document's view through the edit camera; with --play the game,
    /// with every key going to it (game_keys).
    fn no_ui_frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, frame_start: Instant, dt: f32) {
        let ed = &mut self.ed;
        if ed.game.play.is_some() {
            ed.game.drain_play_clients_for_render(None);
        }
        {
            let _p = renge_core::bench::scope("scene_sync");
            ed.game.scene.sync(&mut ed.game.doc);
        }
        if (ctx.zoom_factor() - ed.ui.zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(ed.ui.zoom);
        }
        // --open-classic / --team-create once the session is checked (no
        // picker or join windows are drawn).
        ed.cloud_poll(ctx);
        self.watchdog.stage("scene synchronization", "3D view");
        ed.game_keys(ctx);
        // (Studio menu actions need the editor: --action does nothing here,
        // except the edits that need no panel: Ctrl+Z / Ctrl+Y / Delete …,
        // which the plugin checks drive.)
        for a in std::mem::take(&mut ed.harness.ui_due) {
            // The ribbon's tools still switch (a plugin's Activate /
            // Deactivation against them: src/plugin_host/ui_ribbon.rs).
            if matches!(
                a.as_str(),
                "undo" | "redo" | "delete" | "duplicate" | "group" | "ungroup" | "union" | "intersect" | "negate" | "separate" | "tool_select" | "tool_move" | "tool_scale" | "tool_rotate"
            ) {
                ed.run_action(&a);
                continue;
            }
            // The Toolbox's deep links work without the panel (headless checks).
            if a.starts_with("toolbox:") {
                ed.toolbox_action(&a);
            } else if a.starts_with("device") {
                // (the Device Simulator lives in the view: no panel needed)
                ed.run_action(&a);
            } else {
                eprintln!("--action {a}: no editor in --no-ui");
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg()))
            .show(ui, |ui| {
                let _p = renge_core::bench::scope("viewport");
                ed.viewport_ui(ui);
            });
        // Open plugin widgets as fixed panels over the view (no dock here).
        if ed.game.play.is_none() {
            ed.plugin_noui_widgets(ctx);
        }
        ed.user_screenshot_tick(ctx);
        renge_engine::runtime::domains::assets_cloud::capture::frame_tick(ctx, ed.game.viewport_rect);
        self.watchdog.stage("3D view", "harness and screenshot readback");
        self.finish_frame(ctx, frame_start, dt);
    }
}

impl Editor {

    pub fn finish_run(&mut self, ctx: &egui::Context, reason: &str) {
        if self.harness.run.finished {
            return;
        }
        crate::plugin_host::widgets_ui::on_exit();
        let extras = self.harness.run.result.as_ref().map(|_| [
            ("plugins", self.plugins.result_json()),
            ("plugin_toolbars", self.plugin_ui_json()),
            ("toolbox", self.toolbox.result_json()),
        ]);
        self.harness.run.finish_run(&self.game, ctx, reason, extras.into_iter().flatten());
    }
}

// ------------------------------------------------------------------ harness

impl Editor {

    fn harness_tick(&mut self, ctx: &egui::Context, watchdog: &crate::frame_watchdog::Watchdog) {
        if self.harness.run.start_play && self.game.viewport_rect.is_positive() && self.game.frame_no >= 2 && !self.place_loading() {
            self.harness.run.start_play = false;
            // Synchronous Play startup in harness / --fixed-dt runs waits on
            // account/avatar settlement (up to 20 s) plus CoreScripts init.
            watchdog.with_in_frame_budget(
                "Play startup",
                "synchronous account settle and Play initialization",
                std::time::Duration::from_secs(25),
                || {
                    if let Some(n) = self.harness.start_play_multi.take() {
                        self.ui.run_type = crate::studio_ui::RunType::ServerClients;
                        self.ui.server_client_count = n.min(8) as u8;
                        self.start_play_multi(n);
                    } else {
                        let clients = renge_core::renge_settings::clients();
                        if clients > 1 {
                            self.ui.run_type = crate::studio_ui::RunType::ServerClients;
                            self.ui.server_client_count = clients.min(8) as u8;
                            self.start_play_multi(clients);
                        } else {
                            self.start_play(renge_engine::runtime::RunMode::Play);
                        }
                    }
                },
            );
            self.harness.run.play_started = Some(renge_core::sim_clock::now());
        }
        if let Some(reason) = self.harness.run.tick_before_shot(&mut self.game, self.last_work_ms) {
            self.finish_run(ctx, reason);
            return;
        }
        if self.harness.run.finished {
            return;
        }
        if let Some(mut t) = self.harness.selftest.take() {
            let done = t.tick(self, ctx);
            self.harness.selftest = Some(t);
            if done {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let widgets = if self.harness.run.no_ui {
            Vec::new()
        } else {
            self.plugin_widget_rects()
        };
        let reason = self.harness.run.tick_shots(&self.game, ctx, |image, path, written| {
            let ppp = ctx.pixels_per_point();
            for (key, r) in widgets {
                let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
                let wp = path.with_extension(format!("widget-{safe}.png"));
                if save_png(&crate::plugin_host::widgets_ui::crop(image, r, ppp), &wp).is_ok() {
                    written.push(wp);
                }
            }
        });
        if let Some(reason) = reason {
            self.finish_run(ctx, reason);
        }

    }
}

impl Editor {

    pub fn harness_inject(&mut self, raw: &mut egui::RawInput) {
        let mut input = std::mem::take(&mut self.harness.run.input);
        input.inject(self.game.viewport_rect, self.game.device.as_ref().map_or(1.0, |v| v.k), self.game.lock_center_held(), self.harness.run.now(), raw, |name, raw| {
            if self.plugin_widget_action(&name, raw) {
                // plugin-widget:PLUGIN/WIDGET:CMD
            } else if self.harness_pointer(&name, raw) {
                // ptr:VERB:TARGET
            } else if let Some(ans) = name.strip_prefix("plugin-prompt:") {
                crate::plugin_host::prompts::answer_oldest(ans);
            } else if let Some(t) = crate::plugin_host::Trigger::parse(&name) {
                match t {
                    crate::plugin_host::Trigger::Button(tb, b) => self.plugin_harness_click(&tb, &b),
                    t => self.plugins.trigger(t),
                }
            } else {
                self.harness.ui_due.push(name);
            }
        });
        self.harness.run.input = input;
    }
}

/// The sample scene's parts, scripts and lights, into a place document
/// (`--demo`). Returns the Ball.
pub use crate::game::build_demo_parts;

/// The whole pixels the 3D view covers in a screenshot of the window: its
/// rectangle in points scaled by `ppp`, rounded inward, where an edge within
/// a hundredth of a pixel of a whole one counts as on it. With fractional
/// scaling (1.25) an edge at 143.2 points is pixel row 179 but comes out
/// 178.99997 in f32: truncating took row 178, the editor's frame (shots were
/// a pixel low), and plain inward rounding lost a row at the other edge.
/// `(x0, y0, w, h)`, clipped to `size`.
pub fn view_pixels(r: egui::Rect, ppp: f32, size: [usize; 2]) -> (usize, usize, usize, usize) {
    const EPS: f32 = 0.01;
    let start = |v: f32, n: usize| (((v * ppp) - EPS).ceil().max(0.0) as usize).min(n);
    let end = |v: f32, n: usize| (((v * ppp) + EPS).floor().max(0.0) as usize).min(n);
    let (x0, y0) = (start(r.min.x, size[0]), start(r.min.y, size[1]));
    let (x1, y1) = (end(r.max.x, size[0]), end(r.max.y, size[1]));
    (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

/// The selected parts for one (document, journal end, scene) state and
/// selection, and the ribbon's questions about them, answered once.
#[derive(Default)]
pub struct SelectionInfo {
    scene: Option<(u64, u64, usize)>,
    journal: u64,
    selection: Vec<Ref>,
    selection_set: Option<std::rc::Rc<rustc_hash::FxHashSet<Ref>>>,
    parts: std::rc::Rc<Vec<Ref>>,
    /// (property, every selected part has it true)
    all_true: Vec<(&'static str, bool)>,
    /// Some(shared material, if any) once asked.
    material: Option<Option<u32>>,
    /// Cached world AABB of the selection while not playing.
    bounds: Option<Option<(Vec3, Vec3)>>,
}

/// Studio's Insert Object / UI-tab default properties for GUI classes and UI
/// components, over the bare class-constructor / reflection defaults.
///
/// Studio's Insert Object defaults for GUI objects and UI components.
///
/// Called by `Editor::insert_class` so the Explorer `+` popup, Insert Object
/// window, Explorer context menu, Home > GUI, and Ribbon UI tab all apply the
/// exact same defaults. `Position` is intentionally untouched (`{0, 0}, {0, 0}`).
pub(crate) fn apply_insert_gui_defaults(class: &str, mut b: InstanceBuilder) -> InstanceBuilder {
    use rbx_dom_weak::types::{Color3, Content, Enum, Font, UDim, UDim2};
    const WHITE: Color3 = Color3::new(1.0, 1.0, 1.0);
    const BLACK: Color3 = Color3::new(0.0, 0.0, 0.0);
    const PLACEHOLDER_IMAGE: &str = "rbxasset://textures/ui/GuiImagePlaceholder.png";
    const SOURCE_SANS_FAMILY: &str = "rbxasset://fonts/families/SourceSansPro.json";

    if doc::is_a(class, "GuiObject") {
        // Every GuiObject (Frame, TextLabel/Button/Box, ImageLabel/Button,
        // ScrollingFrame, ViewportFrame, CanvasGroup, VideoFrame, …).
        b = b
            .with_property("Size", UDim2::new(UDim::new(0.0, 100), UDim::new(0.0, 100)))
            .with_property("BackgroundColor3", WHITE)
            .with_property("BorderColor3", BLACK)
            .with_property("BorderSizePixel", 0i32);

        if doc::is_a(class, "TextLabel")
            || doc::is_a(class, "TextButton")
            || doc::is_a(class, "TextBox")
        {
            // Font = Enum.Font.SourceSans (3) → FontFace SourceSansPro Regular;
            // FontSize = Enum.FontSize.Size14 (5) → TextSize 14.0;
            // Size = {0, 200}, {0, 50}; TextColor3 = [0, 0, 0].
            // Text stays at its class default ("Label" / "Button" / "TextBox").
            b = b
                .with_property("FontFace", Font::regular(SOURCE_SANS_FAMILY))
                .with_property("TextSize", 14.0f32)
                .with_property("Size", UDim2::new(UDim::new(0.0, 200), UDim::new(0.0, 50)))
                .with_property("TextColor3", BLACK);
        } else if doc::is_a(class, "ImageLabel") || doc::is_a(class, "ImageButton") {
            b = b.with_property("ImageContent", Content::from(PLACEHOLDER_IMAGE));
        } else if doc::is_a(class, "ScrollingFrame") {
            b = b
                .with_property("Active", true)
                .with_property("ScrollBarImageColor3", BLACK);
        } else if doc::is_a(class, "TextChannelWindow") {
            b = b.with_property("Size", UDim2::new(UDim::new(0.0, 250), UDim::new(0.0, 200)));
        }
        if doc::is_a(class, "InputActionLabel") {
            b = b
                .with_property("AutomaticSize", Enum::from_u32(1)) // Enum.AutomaticSize.X
                .with_property("Size", UDim2::new(UDim::new(0.0, 0), UDim::new(0.0, 36)));
        }
    } else if doc::is_a(class, "BillboardGui") {
        b = b
            .with_property("Size", UDim2::new(UDim::new(0.0, 200), UDim::new(0.0, 50)))
            .with_property("LightInfluence", 1.0f32)
            .with_property("ClipsDescendants", true)
            .with_property("Active", true);
    } else if doc::is_a(class, "SurfaceGui") {
        b = b
            .with_property("LightInfluence", 1.0f32)
            .with_property("ClipsDescendants", true)
            .with_property("SizingMode", Enum::from_u32(1)) // Enum.SurfaceGuiSizingMode.PixelsPerStud
            .with_property("MaxDistance", 1000.0f32);
    } else if doc::is_a(class, "UIGridStyleLayout") {
        // UIListLayout, UIGridLayout, UIPageLayout, UITableLayout.
        b = b.with_property("SortOrder", Enum::from_u32(2)); // Enum.SortOrder.LayoutOrder
    } else if doc::is_a(class, "UIShadow") {
        b = b
            .with_property("BlurRadius", UDim::new(0.0, 20))
            .with_property("Transparency", 0.5f32);
    }

    if doc::is_a(class, "LayerCollector") {
        // ScreenGui, SurfaceGui, BillboardGui, AdGui, …
        b = b.with_property("ZIndexBehavior", Enum::from_u32(1)); // Enum.ZIndexBehavior.Sibling
    }

    b
}

#[cfg(test)]
mod insert_gui_tests {
    use super::apply_insert_gui_defaults;
    use rbx_dom_weak::types::{Color3, ContentId, Enum, Font, UDim, UDim2, Variant};
    use rbx_dom_weak::InstanceBuilder;
    use renge_core::doc::{self, Document};

    fn insert(doc: &mut Document, parent: rbx_dom_weak::types::Ref, class: &str) -> rbx_dom_weak::types::Ref {
        let b = apply_insert_gui_defaults(
            class,
            InstanceBuilder::new(class).with_name(doc::default_instance_name(class)),
        );
        doc.insert(parent, b)
    }

    #[test]
    fn gui_insert_defaults_hold() {
        let mut doc = Document::new_place();
        let root = doc.dom.root_ref();
        let sg_svc = doc.find_child(root, "StarterGui").expect("StarterGui");

        // ScreenGui: LayerCollector gets ZIndexBehavior = Sibling (1).
        let sg = insert(&mut doc, sg_svc, "ScreenGui");
        assert_eq!(doc.prop(sg, "ZIndexBehavior"), Some(Variant::Enum(Enum::from_u32(1))));

        // Frame: 100x100 offset, white bg, black border, 0 border px, {0,0},{0,0} pos.
        let frame = insert(&mut doc, sg, "Frame");
        assert_eq!(doc.prop(frame, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 100), UDim::new(0.0, 100)))));
        assert_eq!(doc.prop(frame, "Position"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 0), UDim::new(0.0, 0)))));
        assert_eq!(doc.prop(frame, "BackgroundColor3"), Some(Variant::Color3(Color3::new(1.0, 1.0, 1.0))));
        assert_eq!(doc.prop(frame, "BorderColor3"), Some(Variant::Color3(Color3::new(0.0, 0.0, 0.0))));
        assert_eq!(doc.prop(frame, "BorderSizePixel"), Some(Variant::Int32(0)));
        assert_eq!(doc.prop(frame, "BackgroundTransparency"), Some(Variant::Float32(0.0)));
        assert_eq!(doc.prop(frame, "Active"), Some(Variant::Bool(false)));
        assert_eq!(doc.prop(frame, "LayoutOrder"), Some(Variant::Int32(0)));

        // ViewportFrame, CanvasGroup, VideoFrame inherit base GuiObject 100x100 defaults.
        for cls in ["ViewportFrame", "CanvasGroup", "VideoFrame"] {
            let r = insert(&mut doc, sg, cls);
            assert_eq!(doc.prop(r, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 100), UDim::new(0.0, 100)))), "{cls}");
            assert_eq!(doc.prop(r, "BackgroundColor3"), Some(Variant::Color3(Color3::new(1.0, 1.0, 1.0))), "{cls}");
            assert_eq!(doc.prop(r, "BorderSizePixel"), Some(Variant::Int32(0)), "{cls}");
        }

        // TextLabel, TextButton, TextBox: 200x50, SourceSans 14, black text, class default Text.
        for (cls, expected_text) in [("TextLabel", "Label"), ("TextButton", "Button"), ("TextBox", "TextBox")] {
            let r = insert(&mut doc, sg, cls);
            assert_eq!(doc.prop(r, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 200), UDim::new(0.0, 50)))), "{cls}");
            assert_eq!(doc.prop(r, "FontFace"), Some(Variant::Font(Font::regular("rbxasset://fonts/families/SourceSansPro.json"))), "{cls}");
            assert_eq!(doc.prop(r, "TextSize"), Some(Variant::Float32(14.0)), "{cls}");
            assert_eq!(doc.prop(r, "TextColor3"), Some(Variant::Color3(Color3::new(0.0, 0.0, 0.0))), "{cls}");
            assert_eq!(doc.prop(r, "BackgroundColor3"), Some(Variant::Color3(Color3::new(1.0, 1.0, 1.0))), "{cls}");
            assert_eq!(doc.prop(r, "BorderSizePixel"), Some(Variant::Int32(0)), "{cls}");
            assert_eq!(doc.prop(r, "Text"), Some(Variant::String(expected_text.into())), "{cls}");
        }

        // ImageLabel, ImageButton: 100x100 + GuiImagePlaceholder.png.
        for cls in ["ImageLabel", "ImageButton"] {
            let r = insert(&mut doc, sg, cls);
            assert_eq!(doc.prop(r, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 100), UDim::new(0.0, 100)))), "{cls}");
            assert_eq!(
                doc.prop(r, "Image"),
                Some(Variant::ContentId(ContentId::from("rbxasset://textures/ui/GuiImagePlaceholder.png"))),
                "{cls}"
            );
        }

        // ScrollingFrame: 100x100 + Active true + black ScrollBarImageColor3.
        let sf = insert(&mut doc, sg, "ScrollingFrame");
        assert_eq!(doc.prop(sf, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 100), UDim::new(0.0, 100)))));
        assert_eq!(doc.prop(sf, "Active"), Some(Variant::Bool(true)));
        assert_eq!(doc.prop(sf, "ScrollBarImageColor3"), Some(Variant::Color3(Color3::new(0.0, 0.0, 0.0))));

        // BillboardGui & SurfaceGui.
        let ws = doc.workspace().expect("Workspace");
        let bb = insert(&mut doc, ws, "BillboardGui");
        assert_eq!(doc.prop(bb, "Size"), Some(Variant::UDim2(UDim2::new(UDim::new(0.0, 200), UDim::new(0.0, 50)))));
        assert_eq!(doc.prop(bb, "LightInfluence"), Some(Variant::Float32(1.0)));
        assert_eq!(doc.prop(bb, "ClipsDescendants"), Some(Variant::Bool(true)));
        assert_eq!(doc.prop(bb, "Active"), Some(Variant::Bool(true)));
        assert_eq!(doc.prop(bb, "ZIndexBehavior"), Some(Variant::Enum(Enum::from_u32(1))));

        let surf = insert(&mut doc, ws, "SurfaceGui");
        assert_eq!(doc.prop(surf, "LightInfluence"), Some(Variant::Float32(1.0)));
        assert_eq!(doc.prop(surf, "ClipsDescendants"), Some(Variant::Bool(true)));
        assert_eq!(doc.prop(surf, "SizingMode"), Some(Variant::Enum(Enum::from_u32(1))));
        assert_eq!(doc.prop(surf, "MaxDistance"), Some(Variant::Float32(1000.0)));
        assert_eq!(doc.prop(surf, "ZIndexBehavior"), Some(Variant::Enum(Enum::from_u32(1))));

        // UIGridStyleLayout subclasses: SortOrder = LayoutOrder (2).
        for cls in ["UIListLayout", "UIGridLayout", "UIPageLayout", "UITableLayout"] {
            let r = insert(&mut doc, frame, cls);
            assert_eq!(doc.prop(r, "SortOrder"), Some(Variant::Enum(Enum::from_u32(2))), "{cls}");
        }

        // UICorner keeps Studio's {0, 8} default.
        let corner = insert(&mut doc, frame, "UICorner");
        assert_eq!(doc.prop(corner, "CornerRadius"), Some(Variant::UDim(UDim::new(0.0, 8))));
    }

    #[test]
    fn gui_paste_target_and_show_development_gui_toggle() {
        let mut doc = Document::new_place();
        let root = doc.dom.root_ref();
        let sg_svc = doc.find_child(root, "StarterGui").expect("StarterGui");
        let sg = doc.insert(sg_svc, InstanceBuilder::new("ScreenGui").with_name("ScreenGui"));
        let frame = doc.insert(sg, InstanceBuilder::new("Frame").with_name("Frame"));

        // ShowDevelopmentGui defaults to true and toggles cleanly with undo.
        assert!(super::starter_gui_shown_in(&doc));
        super::set_starter_gui_shown_in(&mut doc, false);
        assert!(!super::starter_gui_shown_in(&doc));
        assert_eq!(doc.prop(sg_svc, "ShowDevelopmentGui"), Some(Variant::Bool(false)));
        assert!(doc.undo().is_some());
        assert!(super::starter_gui_shown_in(&doc));

        // Pasting with a top-level Service (StarterGui) selected pastes INTO StarterGui,
        // never directly under DataModel root.
        doc.selection = vec![sg_svc];
        assert_eq!(super::paste_target_for(&doc, false), sg_svc);
        assert_eq!(super::paste_target_for(&doc, true), sg_svc);

        // Pasting with a Frame selected pastes next to it (ScreenGui); Paste Into pastes into Frame.
        doc.selection = vec![frame];
        assert_eq!(super::paste_target_for(&doc, false), sg);
        assert_eq!(super::paste_target_for(&doc, true), frame);
    }

    #[test]
    fn baseplate_caption_tracks_unsaved_place_edits() {
        let mut app = super::RengeApp::new_in(
            &egui::Context::default(), None, None, None, super::Harness::test_empty(), false,
        );
        let ed = &mut app.ed;
        ed.new_place();
        assert_eq!(ed.place_caption(""), "Baseplate - Renge Engine");
        let ws = ed.game.doc.workspace().unwrap();
        ed.game.doc.insert(ws, InstanceBuilder::new("Part"));
        assert_eq!(ed.place_caption(""), "• Baseplate - Renge Engine");
        ed.game.doc.mark_saved_at(ed.game.doc.place_revision);
        assert_eq!(ed.place_caption(""), "Baseplate - Renge Engine");
    }

    #[test]
    fn join_current_team_create_prompts_before_discarding_unsaved_edits() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        let ed = &mut app.ed;
        ed.game.doc.cloud = Some(renge_account::CloudOrigin {
            universe_id: 111,
            place_id: 222,
            version: 3,
            name: "My Place".into(),
            experience: "My Game".into(),
            root_place_id: 222,
            creator_id: 1,
            creator_type: renge_account::CreatorKind::User,
            creator_name: "tester".into(),
            team_create: Some(false),
            local_copy: false,
        });
        let ws = ed.game.doc.find_child(ed.game.doc.dom.root_ref(), "Workspace").expect("Workspace");
        let part = ed.game.doc.insert(ws, InstanceBuilder::new("Part").with_name("EditedPart"));
        assert!(ed.game.doc.dirty(), "edit should mark document dirty");

        ed.join_current_team_create();

        assert!(
            matches!(
                ed.confirm_discard,
                Some(super::PendingAction::JoinTeamCreate(ref o))
                    if o.universe_id == 111 && o.place_id == 222
            ),
            "Join Session with unsaved edits must prompt instead of discarding: {:?}",
            ed.confirm_discard
        );
        assert!(!ed.live_session_open(), "must not start Team Create join before confirmation");
        assert!(ed.game.doc.dom.get_by_ref(part).is_some(), "unsaved edit must remain intact");
    }

    #[test]
    fn vim_saveas_exports_only_script_text_and_keeps_the_place_dirty() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(&ctx, None, None, None, super::Harness::test_empty(), false);
        let ed = &mut app.ed;
        let ws = ed.game.doc.find_child(ed.game.doc.dom.root_ref(), "Workspace").unwrap();
        let script = ed.game.doc.insert(ws, InstanceBuilder::new("Script").with_property("Source", "print(42)"));
        let tmp = std::env::temp_dir().join(format!("renge-vim-{}.lua", std::process::id()));
        let purpose = crate::file_dialog::Purpose::SaveScript { document: ed.game.doc.id, script };
        for answer in [None, Some(tmp.with_extension("renge")), Some(tmp.join("missing/script.lua"))] {
            let (tx, rx) = std::sync::mpsc::channel();
            ed.dialogs.inject_pending_for_test(purpose.clone(), rx);
            tx.send(answer).unwrap();
            ed.poll_file_dialogs();
            assert!(ed.close_script.is_empty());
            assert!(ed.game.doc.dirty());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        ed.dialogs.inject_pending_for_test(purpose, rx);
        tx.send(Some(tmp.clone())).unwrap();
        ed.poll_file_dialogs();
        assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "print(42)");
        assert!(ed.game.doc.path.is_none() && ed.game.doc.dirty());
        assert!(ed.close_script.is_empty());
        std::fs::remove_file(tmp).unwrap();
    }

    #[test]
    fn closing_focused_script_transfers_keyboard_focus_to_adjacent_script() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(&ctx, None, None, None, super::Harness::test_empty(), false);
        let ed = &mut app.ed;
        let ws = ed.game.doc.workspace().unwrap();
        let script = ed.game.doc.insert(ws, InstanceBuilder::new("Script"));
        let other = ed.game.doc.insert(ws, InstanceBuilder::new("Script").with_name("Other"));
        ed.close_script.push(script);
        let mut dock = egui_dock::DockState::new(vec![super::Tab::Script(other), super::Tab::Script(script)]);
        let at = dock.find_tab(&super::Tab::Script(script)).unwrap();
        dock.set_active_tab(at).unwrap();
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("script_text", script))));
        ed.open_script_tabs(&ctx, &mut dock, &mut app.panels);
        assert!(dock.find_tab(&super::Tab::Script(script)).is_none());
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new(("script_text", other)))));
    }

    #[test]
    fn confirm_saving_runs_followup_only_when_save_cleans_doc() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        let ed = &mut app.ed;
        let ws = ed.game.doc.find_child(ed.game.doc.dom.root_ref(), "Workspace").expect("Workspace");
        let _part = ed.game.doc.insert(ws, InstanceBuilder::new("Part").with_name("EditedPart"));
        let orig_doc_id = ed.game.doc.id;
        assert!(ed.game.doc.dirty());

        // Upload ended without marking clean (conflict or error): follow-up must NOT run.
        ed.confirm_saving = Some(super::PendingAfterSave {
            doc_id: orig_doc_id,
            action: super::PendingAction::New,
            kind: super::WaitSaveKind::CloudUpload,
        });
        ed.confirm_ui(&ctx);
        assert!(ed.confirm_saving.is_none());
        assert_eq!(ed.game.doc.id, orig_doc_id, "failed save must not discard edits");
        assert!(ed.game.doc.dirty());

        // Upload succeeded and marked clean: follow-up runs automatically.
        let rev = ed.game.doc.place_revision;
        ed.game.doc.mark_saved_at(rev);
        ed.confirm_saving = Some(super::PendingAfterSave {
            doc_id: orig_doc_id,
            action: super::PendingAction::New,
            kind: super::WaitSaveKind::CloudUpload,
        });
        ed.confirm_ui(&ctx);
        assert!(ed.confirm_saving.is_none());
        assert_ne!(ed.game.doc.id, orig_doc_id, "successful save should proceed with pending action");
    }

    #[test]
    fn dropped_model_inserts_into_the_dirty_place() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx, None, None, None, super::Harness::test_empty(), false,
        );
        let ed = &mut app.ed;
        ed.start.visible = false;
        let id = ed.game.doc.id;
        let keep = ed.game.doc.insert(ed.game.doc.default_parent(), InstanceBuilder::new("Folder"));
        let path = std::env::temp_dir().join(format!("incoming-{}.RENGEMX", std::process::id()));
        std::fs::write(&path, r#"<renge version="4"><Item class="Folder" referent="RBX1"><Properties><string name="Name">FromFiles</string></Properties></Item></renge>"#).unwrap();
        ed.open_dropped_file(path.clone());
        assert!(ed.confirm_discard.is_none());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ed.pending_model_imports > 0 && std::time::Instant::now() < deadline {
            ed.poll_model_imports();
            std::thread::yield_now();
        }
        let _ = std::fs::remove_file(path);
        assert_eq!(ed.game.doc.id, id);
        assert!(ed.game.doc.exists(keep));
        assert!(ed.game.doc.find_named(ed.game.doc.dom.root_ref(), "FromFiles").is_some());
    }

    #[test]
    fn open_path_model_places_it_in_workspace_not_datamodel_root() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx, None, None, None, super::Harness::test_empty(), false,
        );
        let ed = &mut app.ed;
        ed.start.visible = true;
        let orig_doc_id = ed.game.doc.id;

        // Build a real binary .rengem containing a Model named "Map" with a child Part.
        let mut model_doc = Document::from_weak_dom(rbx_dom_weak::WeakDom::new(
            InstanceBuilder::new("DataModel"),
        ));
        let map_ref = model_doc.insert(
            model_doc.dom.root_ref(),
            InstanceBuilder::new("Model")
                .with_name("Map")
                .with_child(InstanceBuilder::new("Part").with_name("Floor")),
        );
        let rengem_bytes = model_doc.encode(&[map_ref], false).expect("encode .rengem");
        let path = std::env::temp_dir().join(format!("Map-{}.rengem", std::process::id()));
        std::fs::write(&path, &rengem_bytes).unwrap();

        ed.open_path(path.clone());
        let _ = std::fs::remove_file(&path);

        assert_ne!(ed.game.doc.id, orig_doc_id);
        assert_eq!(ed.game.doc.kind, renge_core::doc::DocKind::Place);
        assert!(ed.game.doc.path.is_none(), "opening a model must not bind doc.path to the .rengem file");
        assert!(!ed.game.doc.dirty(), "freshly opened model place should start clean");
        let root = ed.game.doc.dom.root_ref();
        let ws = ed.game.doc.workspace().expect("Workspace exists");
        assert!(
            ed.game.doc.find_child(ws, "Terrain").is_some(),
            "Workspace should have standard place Terrain"
        );
        assert!(
            ed.game.doc.find_child(root, "StarterPlayer").is_some(),
            "DataModel should have standard place services"
        );
        let root_has_map = ed
            .game
            .doc
            .dom
            .root()
            .children()
            .iter()
            .filter_map(|&r| ed.game.doc.dom.get_by_ref(r))
            .any(|i| i.name == "Map");
        assert!(!root_has_map, "imported .rengem Model must NOT be a direct child of DataModel");
        let map_in_ws = ed
            .game
            .doc
            .dom
            .get_by_ref(ws)
            .unwrap()
            .children()
            .iter()
            .copied()
            .find(|&r| ed.game.doc.dom.get_by_ref(r).is_some_and(|i| i.name == "Map"))
            .expect("Map must be inserted directly into Workspace");
        assert_eq!(ed.game.doc.selection, vec![map_in_ws]);
        assert!(ed.explorer.expanded.contains(&ws));
    }

    #[test]
    fn open_place_dialog_model_inserts_into_open_place_workspace() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx, None, None, None, super::Harness::test_empty(), false,
        );
        let ed = &mut app.ed;
        ed.start.visible = false;
        let orig_doc_id = ed.game.doc.id;
        let ws = ed.game.doc.workspace().expect("Workspace exists");
        let keep = ed.game.doc.insert(ws, InstanceBuilder::new("Folder").with_name("Existing"));

        let path = std::env::temp_dir().join(format!("dialog-map-{}.rengemx", std::process::id()));
        std::fs::write(
            &path,
            r#"<renge version="4"><Item class="Model" referent="RBX1"><Properties><string name="Name">Map</string></Properties></Item></renge>"#,
        )
        .unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Some(path.clone())).unwrap();
        ed.dialogs.inject_pending_for_test(crate::file_dialog::Purpose::OpenPlace, rx);
        ed.poll_file_dialogs();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ed.pending_model_imports > 0 && std::time::Instant::now() < deadline {
            ed.poll_model_imports();
            std::thread::yield_now();
        }
        let _ = std::fs::remove_file(&path);

        assert_eq!(ed.game.doc.id, orig_doc_id, "open place must not be replaced");
        assert!(ed.game.doc.exists(keep), "existing workspace objects must be preserved");
        let root_has_map = ed
            .game
            .doc
            .dom
            .root()
            .children()
            .iter()
            .filter_map(|&r| ed.game.doc.dom.get_by_ref(r))
            .any(|i| i.name == "Map");
        assert!(!root_has_map, "Map must NOT be a direct child of DataModel");
        let ws_has_map = ed
            .game
            .doc
            .dom
            .get_by_ref(ws)
            .unwrap()
            .children()
            .iter()
            .filter_map(|&r| ed.game.doc.dom.get_by_ref(r))
            .any(|i| i.name == "Map");
        assert!(ws_has_map, "Map must be inserted into Workspace");
    }

    #[test]
    fn beta_publish_blocks_only_published_versions_and_rechecks_the_picker() {
        use renge_account::VersionType::{Published, Saved};
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx, None, None, None, super::Harness::test_empty(), false,
        );
        let ed = &mut app.ed;
        ed.save_to_cloud_action("publish_as");
        assert_eq!(ed.cloud_upload_mode(), Some(Published));

        let doc = &mut ed.game.doc;
        let gui = doc.find_child(doc.dom.root_ref(), "StarterGui").unwrap();
        let frame = doc.insert(gui, InstanceBuilder::new("Frame").with_name("Panel"));
        let blur = doc.insert(frame, InstanceBuilder::new("UIBlur")
            .with_name("Frost").with_property("Enabled", false));
        let error = ed.submit_cloud_upload(0, 0, Published).unwrap_err();
        assert!(error.contains("DefaultUI.Panel.Frost"), "{error}");
        ed.close_cloud_upload();
        for action in ["publish", "publish_as"] {
            ed.save_to_cloud_action(action);
            assert_eq!(ed.cloud.save_error.take(), Some(error.clone()));
            assert!(ed.cloud_upload_mode().is_none());
            assert!(!ed.cloud_upload_pending());
        }
        ed.save_cloud(Published, true);
        assert_eq!(ed.cloud.save_error.take(), Some(error));
        ed.save_to_cloud_action("save_classic_as");
        assert_eq!(ed.cloud_upload_mode(), Some(Saved));
        assert!(ed.game.doc.encode_all(true).unwrap().windows(6).any(|w| w == b"UIBlur"));
        ed.game.doc.remove_to_limbo(blur).unwrap();
        assert!(ed.check_cloud_submission(Published).is_ok());
        ed.game.doc.restore_from_limbo(blur, frame);
        assert!(ed.check_cloud_submission(Published).is_err());
    }

    #[test]
    fn save_refused_during_playtest_preserves_original_file_and_server_scripts() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        let ed = &mut app.ed;
        let root = ed.game.doc.dom.root_ref();
        let sss = ed
            .game
            .doc
            .find_child(root, "ServerScriptService")
            .expect("ServerScriptService");
        ed.game.doc.insert(
            sss,
            InstanceBuilder::new("Script")
                .with_name("KeepMeServerScript")
                .with_property("Source", "print('keep me')".to_string()),
        );
        let tmp = std::env::temp_dir().join(format!(
            "renge-play-save-guard-{}.renge",
            std::process::id()
        ));
        ed.save_to(tmp.clone());
        let original_bytes = std::fs::read(&tmp).expect("initial place saved");

        ed.start_play(renge_engine::runtime::RunMode::Play);
        assert!(ed.game.is_playing(), "playtest should be running");

        ed.run_action("save");
        ed.run_action("save_as");
        ed.save_to(tmp.clone());
        ed.save_cloud(renge_account::VersionType::Saved, false);

        assert!(
            !ed.dialogs.pending_is(&crate::file_dialog::Purpose::SaveAs),
            "Save As dialog must not open while playing"
        );
        assert!(
            !ed.cloud_upload_pending(),
            "cloud save must not start while playing"
        );
        let after_bytes = std::fs::read(&tmp).expect("place file still present");
        assert_eq!(
            after_bytes, original_bytes,
            "saving mid-playtest must never overwrite the original place file"
        );

        ed.stop_play();
        let reloaded = Document::open(&tmp).expect("reopen saved place");
        let reloaded_sss = reloaded
            .find_child(reloaded.dom.root_ref(), "ServerScriptService")
            .expect("ServerScriptService");
        assert!(
            reloaded.find_named(reloaded_sss, "KeepMeServerScript").is_some(),
            "server script must still exist in the saved place file"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn ctrl_shortcuts_unbound_during_playtest() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        let ed = &mut app.ed;
        ed.start.visible = false;
        let ws = ed
            .game
            .doc
            .find_child(ed.game.doc.dom.root_ref(), "Workspace")
            .expect("Workspace");
        let part = ed.game.doc.insert(
            ws,
            rbx_dom_weak::InstanceBuilder::new("Part").with_name("PlayCtrlPart"),
        );
        ed.game.doc.selection = vec![part];

        ed.start_play(renge_engine::runtime::RunMode::Play);
        assert!(ed.game.is_playing(), "playtest should be running");
        let logs_before = ed.game.log.len();
        let children_before = ed.game.doc.dom.get_by_ref(ws).unwrap().children().len();

        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let run_events = |ed: &mut super::Editor, events: Vec<egui::Event>, modifiers: egui::Modifiers| {
            let mut raw = egui::RawInput::default();
            raw.events = std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(events)
                .collect();
            ctx.begin_pass(raw);
            let _ = ed.shortcuts(&ctx);
            ctx.end_pass().textures_delta.clear();
        };

        // Ctrl+S must not fire save or spam the playtest warning.
        run_events(
            ed,
            vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl,
            }],
            ctrl,
        );
        assert_eq!(
            ed.game.log.len(),
            logs_before,
            "Ctrl+S during play must not emit playtest save warning"
        );

        // Ctrl+D must not duplicate the selection.
        run_events(
            ed,
            vec![egui::Event::Key {
                key: egui::Key::D,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl,
            }],
            ctrl,
        );
        assert_eq!(
            ed.game.doc.dom.get_by_ref(ws).unwrap().children().len(),
            children_before,
            "Ctrl+D during play must not duplicate parts"
        );

        // Ctrl+Shift+K (global command palette alt shortcut) must not open it.
        run_events(
            ed,
            vec![egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl | egui::Modifiers::SHIFT,
            }],
            ctrl | egui::Modifiers::SHIFT,
        );
        assert!(
            !ed.ui.command_palette.open,
            "Ctrl+Shift+K during play must not open Command Palette"
        );

        // OS Copy event (Ctrl+C) must not copy selection during play.
        ed.clipboard = None;
        run_events(ed, vec![egui::Event::Copy], ctrl);
        assert!(
            ed.clipboard.is_none(),
            "Ctrl+C during play must not copy selection"
        );

        // Non-Ctrl global shortcut (F1) still opens Command Palette while playing.
        run_events(
            ed,
            vec![egui::Event::Key {
                key: egui::Key::F1,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        );
        assert!(
            ed.ui.command_palette.open,
            "F1 (non-Ctrl) must still work during playtest"
        );
        ed.ui.command_palette.open = false;

        // After stopping playtest, Ctrl+Shift+K works again.
        ed.stop_play();
        assert!(!ed.game.is_playing());
        run_events(
            ed,
            vec![egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl | egui::Modifiers::SHIFT,
            }],
            ctrl | egui::Modifiers::SHIFT,
        );
        assert!(
            ed.ui.command_palette.open,
            "Ctrl+Shift+K should work again after playtest stops"
        );
    }

    #[test]
    fn inserted_block_and_wedge_parts_have_unit_height() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        let ed = &mut app.ed;
        ed.insert_part(super::MeshKind::Block);
        let block = ed.game.doc.selection[0];
        assert_eq!(
            ed.game.doc.prop(block, "Size"),
            Some(rbx_dom_weak::types::Variant::Vector3(
                rbx_dom_weak::types::Vector3::new(4.0, 1.0, 2.0)
            ))
        );
        ed.insert_part(super::MeshKind::Wedge);
        let wedge = ed.game.doc.selection[0];
        assert_eq!(
            ed.game.doc.prop(wedge, "Size"),
            Some(rbx_dom_weak::types::Variant::Vector3(
                rbx_dom_weak::types::Vector3::new(4.0, 1.0, 2.0)
            ))
        );
    }

    #[test]
    fn closing_prompts_only_for_an_unsaved_open_place() {
        let ctx = egui::Context::default();
        let mut app = super::RengeApp::new_in(
            &ctx,
            None,
            None,
            None,
            super::Harness::test_empty(),
            false,
        );
        // Clean place: no prompt.
        app.ed.start.visible = false;
        assert!(app.ed.leave_check() == crate::cloud_ui::live_status::Leave::Free);

        // Edited place: must prompt.
        let ws = app
            .ed
            .game
            .doc
            .find_child(app.ed.game.doc.dom.root_ref(), "Workspace")
            .expect("Workspace");
        app.ed
            .game
            .doc
            .insert(ws, InstanceBuilder::new("Part").with_name("EditedPart"));
        assert!(app.ed.leave_check() != crate::cloud_ui::live_status::Leave::Free);

        // Closing the in-app place tab must also prompt when dirty.
        app.ed.request(super::PendingAction::Close);
        assert!(matches!(app.ed.confirm_discard, Some(super::PendingAction::Close)));

        // Start Page shown (no open place): opening a place from it must not
        // ask to discard the hidden doc.
        app.ed.confirm_discard = None;
        app.ed.start.visible = true;
        app.ed.request(super::PendingAction::New);
        assert!(app.ed.confirm_discard.is_none());

        // Back on the place, after marking saved: no prompt.
        app.ed.start.visible = false;
        let rev = app.ed.game.doc.place_revision;
        app.ed.game.doc.mark_saved_at(rev);
        assert!(app.ed.leave_check() == crate::cloud_ui::live_status::Leave::Free);
    }
}

fn paste_target_for(doc: &Document, into: bool) -> Ref {
    let root = doc.dom.root_ref();
    match doc.selection.first() {
        Some(&r) if into => r,
        Some(&r) => match doc.dom.get_by_ref(r).map(|i| i.parent()) {
            Some(p) if p == root => r,
            Some(p) if p.is_some() => p,
            _ => doc.default_parent(),
        },
        None => doc.default_parent(),
    }
}

fn starter_gui_shown_in(doc: &Document) -> bool {
    let root = doc.dom.root_ref();
    doc.find_child(root, "StarterGui")
        .and_then(|sg| match doc.prop(sg, "ShowDevelopmentGui") {
            Some(rbx_dom_weak::types::Variant::Bool(b)) => Some(b),
            _ => None,
        })
        .unwrap_or(true)
}

fn set_starter_gui_shown_in(doc: &mut Document, shown: bool) {
    let root = doc.dom.root_ref();
    if let Some(sg) = doc.find_child(root, "StarterGui").filter(|_| starter_gui_shown_in(doc) != shown) {
        doc.set_props(
            "Toggle ShowDevelopmentGui",
            vec![(sg, rbx_dom_weak::ustr("ShowDevelopmentGui"), rbx_dom_weak::types::Variant::Bool(shown))],
            None,
        );
    }
}

/// The place's name during Play: the session document's title without its
/// ` (Play: …)` side suffix, so the Server and Client tabs read the same.
fn play_place_title(title: &str) -> &str {
    title.split(" (Play:").next().unwrap_or(title)
}

#[cfg(test)]
mod dock_tabs_tests {
    use super::*;
    use egui_dock::{DockArea, DockState, TabViewer};
    use rbx_dom_weak::types::Ref;

    #[test]
    fn document_and_multi_tabs_do_not_fill_tab_bar() {
        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        let windows = Vec::new();
        let viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
        let script = Tab::Script(Ref::new());

        assert_eq!(viewer.fill_tab_bar(&[Tab::Viewport, script]), Some(false));
        assert_eq!(viewer.fill_tab_bar(&[script]), Some(false));
        assert_eq!(viewer.fill_tab_bar(&[Tab::Explorer, Tab::Properties]), Some(false));
        assert_eq!(viewer.fill_tab_bar(&[Tab::Explorer]), Some(true));
        assert_eq!(viewer.fill_tab_bar(&[Tab::Properties]), Some(true));
    }

    #[test]
    fn document_tabs_render_compact_instead_of_full_width() {
        struct MeasuringViewer {
            widths: Vec<(String, f32)>,
        }
        impl TabViewer for MeasuringViewer {
            type Tab = String;
            fn id(&mut self, tab: &mut String) -> egui::Id {
                egui::Id::new(tab.as_str())
            }
            fn title(&mut self, tab: &mut String) -> egui::WidgetText {
                tab.clone().into()
            }
            fn ui(&mut self, _ui: &mut egui::Ui, _tab: &mut String) {}
            fn fill_tab_bar(&self, _tabs: &[String]) -> Option<bool> {
                Some(false)
            }
            fn on_tab_button(&mut self, tab: &mut String, response: &egui::Response) {
                self.widths.push((tab.clone(), response.rect.width()));
            }
        }

        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut dock = DockState::new(vec!["Untitled RPG".to_owned(), "Scriptasd".to_owned()]);
        let mut viewer = MeasuringViewer { widths: Vec::new() };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 600.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                DockArea::new(&mut dock)
                    .style(theme::dock_style(ui.style()))
                    .show_add_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_leaf_close_all_buttons(false)
                    .show_inside(ui, &mut viewer);
            });
        });
        out.textures_delta.clear();

        assert_eq!(viewer.widths.len(), 2);
        for (name, w) in &viewer.widths {
            assert!(
                *w < 260.0 && *w > 40.0,
                "document tab {name:?} should be compact, got width {w}"
            );
        }
        let total_w: f32 = viewer.widths.iter().map(|(_, w)| *w).sum();
        assert!(
            total_w < 500.0,
            "two compact document tabs should not span a 1200px screen (got {total_w})"
        );
    }

    #[test]
    fn document_play_tabs_titles_and_switch_helpers() {
        use renge_player::play::ClientWindowState;

        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        app.ed.game.fixed_dt = Some(1.0 / 60.0);
        app.ed.game.doc.title = "MyPlace".to_string();
        app.ed.start_play_multi(1);
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.multi_window = true;
            s.client_count = 1;
            let mut w0 = ClientWindowState::new(1, "Player1".to_string());
            w0.doc.title = "DifferentClientTitle".to_string();
            s.client_windows = vec![w0];
            s.focused_client = Some(0);
            s.inspected_client = Some(0);
        }
        let windows = Vec::new();
        {
            let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
            let vp_title = viewer.title(&mut Tab::Viewport).text().to_string();
            assert!(
                vp_title.starts_with("MyPlace (Server) — "),
                "expected Server suffix on Viewport tab, got {vp_title:?}"
            );
            let c_title = viewer.title(&mut Tab::PlayClient(1)).text().to_string();
            assert_eq!(c_title, "MyPlace (Client)");
        }
        // Two clients + HQ badge on second client.
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.client_count = 2;
            let mut w1 = ClientWindowState::new(2, "Player2".to_string());
            w1.full_quality = true;
            s.client_windows.push(w1);
        }
        {
            let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
            assert_eq!(
                viewer.title(&mut Tab::PlayClient(1)).text(),
                "MyPlace (Player1)"
            );
            assert_eq!(
                viewer.title(&mut Tab::PlayClient(2)).text(),
                "MyPlace (Player2) [HQ]"
            );
        }
        // Pinned inspect cleared by activate_play_client_tab and activate_play_server_viewport.
        app.ed.ui.play_inspect_pinned = true;
        app.ed.activate_play_client_tab(&ctx, 1);
        assert!(!app.ed.ui.play_inspect_pinned);
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, Some(1));
            assert_eq!(s.inspected_client, Some(1));
            assert!(s.client_windows[1].open);
            assert!(s.client_windows[1].focus_requested);
        }
        app.ed.ui.play_inspect_pinned = true;
        app.ed.switch_to_viewport = false;
        app.ed.activate_play_server_viewport(&ctx);
        assert!(!app.ed.ui.play_inspect_pinned);
        assert!(app.ed.switch_to_viewport);
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, None);
            assert_eq!(s.inspected_client, None);
        }
        app.ed.stop_play();
    }

    #[test]
    fn document_play_tabs_close_and_stop_cleanup() {
        use renge_player::play::ClientWindowState;

        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        app.ed.game.fixed_dt = Some(1.0 / 60.0);
        app.ed.game.doc.title = "MyPlace".to_string();
        app.ed.ui.play_client_open_mode = crate::studio_ui::PlayClientOpenMode::Docked;
        app.ed.start_play_multi(2);
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.multi_window = true;
            s.client_count = 2;
            s.client_windows = vec![
                ClientWindowState::new(1, "Player1".to_string()),
                ClientWindowState::new(2, "Player2".to_string()),
            ];
            s.focused_client = Some(0);
            s.inspected_client = Some(1);
        }
        app.ed.ui.play_inspect_pinned = true;
        app.ed.switch_to_viewport = false;
        let windows = Vec::new();
        // Closing background client 2 (inspected, not focused) must not steal focus,
        // and must clear inspection + pin.
        {
            let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
            let _ = viewer.on_close(&mut Tab::PlayClient(2));
        }
        assert!(!app.ed.switch_to_viewport);
        assert!(!app.ed.ui.play_inspect_pinned);
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, Some(0));
            assert_eq!(s.inspected_client, None);
            assert!(!s.client_windows[1].open);
        }
        // Closing focused client 1 must request switch_to_viewport and clear focus.
        {
            let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
            let _ = viewer.on_close(&mut Tab::PlayClient(1));
        }
        assert!(app.ed.switch_to_viewport);
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, None);
            assert!(!s.client_windows[0].open);
        }
        // Re-open client tab via sync_play_client_tabs, pin inspect, then Stop:
        // cleanup removes client tabs, resets pin, and restores plain Viewport title.
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.client_windows[0].open = true;
        }
        app.sync_play_client_tabs(&ctx);
        assert!(app.dock.find_tab(&Tab::PlayClient(1)).is_some());
        app.ed.ui.play_inspect_pinned = true;
        app.ed.stop_play();
        app.sync_play_client_tabs(&ctx);
        assert!(!app.ed.ui.play_inspect_pinned);
        assert!(app.dock.find_tab(&Tab::PlayClient(1)).is_none());
        assert!(app.dock.find_tab(&Tab::Viewport).is_some());
        let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
        assert_eq!(viewer.title(&mut Tab::Viewport).text(), "MyPlace");
    }

    #[test]
    fn document_play_solo_client_tab_docks_beside_viewport_and_stop_restores_it() {
        use renge_player::play::ClientWindowState;

        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        app.ed.game.fixed_dt = Some(1.0 / 60.0);
        app.ed.game.doc.title = "MyPlace".to_string();
        // The user's preference must not matter for Play Solo.
        app.ed.ui.play_client_open_mode = crate::studio_ui::PlayClientOpenMode::OsWindow;
        app.ed.start_play(renge_engine::runtime::RunMode::Play);
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            assert!(!s.multi_client);
            s.multi_window = true;
            s.client_count = 1;
            let mut w = ClientWindowState::new(1, "Client".to_string());
            w.focus_requested = true;
            s.client_windows = vec![w];
            s.focused_client = Some(0);
            s.inspected_client = Some(0);
        }
        app.sync_play_client_tabs(&ctx);
        assert!(app.panels.popped.is_empty(), "Play Solo client must not pop out");
        let (vp_node, vp_at) = app.dock.find_main_surface_tab(&Tab::Viewport).expect("viewport");
        let (pc_node, pc_at) = app.dock.find_main_surface_tab(&Tab::PlayClient(1)).expect("client tab docked");
        assert_eq!(vp_node, pc_node, "client tab shares the Viewport's leaf");
        match &app.dock.main_surface()[vp_node] {
            egui_dock::Node::Leaf(l) => {
                assert_eq!(l.active, pc_at, "client tab is active on the first frame");
                assert_ne!(l.active, vp_at);
            }
            _ => panic!("viewport node is a leaf"),
        }
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, Some(0));
            assert_eq!(s.inspected_client, Some(0));
            assert!(!s.client_windows[0].focus_requested);
        }
        let windows = Vec::new();
        {
            let mut viewer = Viewer { ed: &mut app.ed, window: None, single_leaf: false, windows: &windows };
            assert_eq!(viewer.title(&mut Tab::PlayClient(1)).text(), "MyPlace (Client)");
        }
        app.ed.stop_play();
        app.sync_play_client_tabs(&ctx);
        assert!(app.dock.find_tab(&Tab::PlayClient(1)).is_none());
        let (vp_node, vp_at) = app.dock.find_main_surface_tab(&Tab::Viewport).expect("viewport");
        match &app.dock.main_surface()[vp_node] {
            egui_dock::Node::Leaf(l) => assert_eq!(l.active, vp_at, "Viewport is in front after Stop"),
            _ => panic!("viewport node is a leaf"),
        }
    }

    #[test]
    fn document_play_tabs_toggle_and_click_pin_semantics() {
        use renge_player::play::ClientWindowState;

        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        app.ed.game.fixed_dt = Some(1.0 / 60.0);
        app.ed.game.doc.title = "MyPlace".to_string();
        app.ed.start_play_multi(2);
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.multi_window = true;
            s.client_count = 2;
            s.client_windows = vec![
                ClientWindowState::new(1, "Player1".to_string()),
                ClientWindowState::new(2, "Player2".to_string()),
            ];
            s.focused_client = None;
            s.inspected_client = None;
        }
        // toggle_client_server cycles Server -> client 0 -> client 1 -> Server.
        app.ed.ui_action(&ctx, "toggle_client_server");
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, Some(0));
            assert_eq!(s.inspected_client, Some(0));
        }
        app.ed.ui_action(&ctx, "toggle_client_server");
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, Some(1));
            assert_eq!(s.inspected_client, Some(1));
        }
        // Pinning inspection, then cycling back to Server clears pin and inspection.
        app.ed.ui.play_inspect_pinned = true;
        app.ed.switch_to_viewport = false;
        app.ed.ui_action(&ctx, "toggle_client_server");
        assert!(!app.ed.ui.play_inspect_pinned);
        assert!(app.ed.switch_to_viewport);
        {
            let s = app.ed.game.play.as_ref().expect("play session");
            assert_eq!(s.focused_client, None);
            assert_eq!(s.inspected_client, None);
        }
        app.ed.stop_play();
    }

    #[test]
    fn os_unfocus_preserves_active_play_client_for_screenshots() {
        use renge_player::play::ClientWindowState;

        let ctx = egui::Context::default();
        let mut app = RengeApp::new_in(&ctx, None, None, None, Harness::test_empty(), false);
        app.ed.game.fixed_dt = Some(1.0 / 60.0);
        app.ed.start_play_multi(2);
        {
            let s = app.ed.game.play.as_mut().expect("play session");
            s.multi_window = true;
            s.client_count = 2;
            s.client_windows = vec![
                ClientWindowState::new(1, "Player1".to_string()),
                ClientWindowState::new(2, "Player2".to_string()),
            ];
            s.focused_client = Some(0);
        }

        // Simulate OS focus leaving all Renge windows (e.g. OS screenshot overlay).
        ctx.begin_pass(egui::RawInput { focused: false, ..Default::default() });
        app.ed.ui.play_client_popped_focused = None;
        app.ed.ui.play_client_main_drawn = vec![0];
        app.ed.ui.play_server_drawn = false;
        app.reconcile_play_client_focus(&ctx);
        ctx.end_pass().textures_delta.clear();
        assert_eq!(
            app.ed.game.play.as_ref().unwrap().focused_client,
            Some(0),
            "losing OS focus must keep the active Play client so quality does not drop during screenshots"
        );

        // If the active client window was closed while unfocused, clear focus.
        app.ed.game.play.as_mut().unwrap().client_windows[0].open = false;
        ctx.begin_pass(egui::RawInput { focused: false, ..Default::default() });
        app.reconcile_play_client_focus(&ctx);
        ctx.end_pass().textures_delta.clear();
        assert_eq!(app.ed.game.play.as_ref().unwrap().focused_client, None);

        // Clicking Server while main window IS focused still switches focus to Server.
        app.ed.game.play.as_mut().unwrap().client_windows[0].open = true;
        app.ed.game.play.as_mut().unwrap().focused_client = Some(0);
        ctx.begin_pass(egui::RawInput { focused: true, ..Default::default() });
        app.ed.ui.play_client_popped_focused = None;
        app.ed.ui.play_client_main_drawn.clear();
        app.ed.ui.play_server_drawn = true;
        app.ed.ui.play_server_clicked = true;
        app.reconcile_play_client_focus(&ctx);
        ctx.end_pass().textures_delta.clear();
        assert_eq!(app.ed.game.play.as_ref().unwrap().focused_client, None);

        app.ed.stop_play();
    }
}

pub(crate) fn selection_should_ungroup_doc(doc: &Document) -> bool {
    let top = doc.top_level(&doc.selection);
    top.len() == 1
        && doc.can_edit_structure(top[0])
        && matches!(doc.class_of(top[0]).as_deref(), Some("Model" | "Folder"))
}

#[cfg(test)]
mod selection_ungroup_tests {
    use super::selection_should_ungroup_doc;
    use rbx_dom_weak::InstanceBuilder;
    use renge_core::doc::Document;

    #[test]
    fn selection_should_ungroup_for_single_model_or_folder_only() {
        let mut doc = Document::new_place();
        let ws = doc.workspace().unwrap();
        let m1 = doc.dom.insert(ws, InstanceBuilder::new("Model").with_name("M1"));
        let p1 = doc.dom.insert(m1, InstanceBuilder::new("Part").with_name("P1"));
        let m2 = doc.dom.insert(ws, InstanceBuilder::new("Model").with_name("M2"));
        let folder = doc.dom.insert(ws, InstanceBuilder::new("Folder").with_name("F1"));
        let loose = doc.dom.insert(ws, InstanceBuilder::new("Part").with_name("Loose"));

        // Empty selection -> false
        doc.selection.clear();
        assert!(!selection_should_ungroup_doc(&doc));

        // Single Part -> false
        doc.selection = vec![loose];
        assert!(!selection_should_ungroup_doc(&doc));

        // Single Model -> true
        doc.selection = vec![m1];
        assert!(selection_should_ungroup_doc(&doc));

        // Single Folder -> true
        doc.selection = vec![folder];
        assert!(selection_should_ungroup_doc(&doc));

        // Model + its own descendant still has top_level len == 1 -> true
        doc.selection = vec![m1, p1];
        assert!(selection_should_ungroup_doc(&doc));

        // Two Models selected -> false (preserves grouping multiple Models into a parent Model)
        doc.selection = vec![m1, m2];
        assert!(!selection_should_ungroup_doc(&doc));

        // Model + loose sibling Part -> false
        doc.selection = vec![m1, loose];
        assert!(!selection_should_ungroup_doc(&doc));

        // Workspace service -> false
        doc.selection = vec![ws];
        assert!(!selection_should_ungroup_doc(&doc));
    }
}

/// Coalesces adjacent `PointerMoved` events within a single frame.
pub(crate) fn coalesce_pointer_moves(events: &mut Vec<egui::Event>) {
    if events.len() <= 1
        || !events.windows(2).any(|w| {
            matches!(w[0], egui::Event::PointerMoved(_))
                && matches!(w[1], egui::Event::PointerMoved(_))
        })
    {
        return;
    }
    let mut out: Vec<egui::Event> = Vec::with_capacity(events.len());
    for ev in events.drain(..) {
        if matches!(ev, egui::Event::PointerMoved(_))
            && matches!(out.last(), Some(egui::Event::PointerMoved(_)))
        {
            *out.last_mut().unwrap() = ev;
        } else {
            out.push(ev);
        }
    }
    *events = out;
}

#[cfg(test)]
mod input_coalesce_tests {
    use super::coalesce_pointer_moves;
    use egui::{Event, Pos2};

    #[test]
    fn coalesces_adjacent_pointer_moves_only() {
        let mut events = vec![
            Event::PointerMoved(Pos2::new(1.0, 0.0)),
            Event::PointerMoved(Pos2::new(2.0, 0.0)),
            Event::PointerGone,
            Event::PointerMoved(Pos2::new(3.0, 0.0)),
            Event::PointerMoved(Pos2::new(4.0, 0.0)),
        ];
        coalesce_pointer_moves(&mut events);
        assert_eq!(
            events,
            vec![
                Event::PointerMoved(Pos2::new(2.0, 0.0)),
                Event::PointerGone,
                Event::PointerMoved(Pos2::new(4.0, 0.0)),
            ]
        );
    }

}

#[cfg(test)]
#[test]
fn ctrl_l_routes_to_active_clip_before_workspace() {
    use crate::bee_animate::host::{BeeAnimatePlugin, PLUGIN_ID};
    let ctx = egui::Context::default();
    let mut harness = Harness::test_empty();
    harness.no_plugins = true;
    harness.no_addons = true;
    let mut app = RengeApp::new_in(&ctx, None, None, None, harness, false);
    let ed = &mut app.ed;
    ed.plugins.load_native(PLUGIN_ID).unwrap();
    let hosted = ed.plugins.native_mut().find_mut(PLUGIN_ID).unwrap();
    hosted.widget_open = true;
    let bee = hosted.plugin.as_any_mut().downcast_mut::<BeeAnimatePlugin>().unwrap();
    bee.inner.state.active = true;
    crate::anim_editor::ops::create_new_animation(&mut bee.inner.state, "Test".into());
    let workspace = ed.game.local_space;

    let press = |ed: &mut Editor| {
        let modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::L,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |_| { ed.shortcuts(&ctx); });
        out.textures_delta.clear();
    };
    for world in [true, false] {
        press(ed);
        let hosted = ed.plugins.native().find(PLUGIN_ID).unwrap();
        let bee = hosted.plugin.as_any().downcast_ref::<BeeAnimatePlugin>().unwrap();
        assert_eq!(bee.inner.state.viewport_dragger.world_space, world);
        assert_eq!(ed.game.local_space, workspace);
    }
    ed.plugins.native_mut().find_mut(PLUGIN_ID).unwrap().widget_open = false;
    press(ed);
    assert_ne!(ed.game.local_space, workspace);
}

#[cfg(test)]
mod explorer_shortcut_tests {
    use super::*;

    #[test]
    fn shifted_cut_focuses_explorer_and_preserves_selection() {
        let ctx = egui::Context::default();
        let mut harness = Harness::test_empty();
        harness.no_plugins = true;
        harness.no_addons = true;
        let mut app = RengeApp::new_in(&ctx, None, None, None, harness, false);
        let ed = &mut app.ed;
        ed.game.doc = Document::new_place();
        let parent = ed.game.doc.default_parent();
        let hit = ed.game.doc.insert(parent, rbx_dom_weak::InstanceBuilder::new("Part").with_name("TestHit"));
        ed.game.doc.selection = vec![hit];
        let input = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::CTRL | egui::Modifiers::COMMAND | egui::Modifiers::SHIFT),
                egui::Event::Cut,
            ],
            ..Default::default()
        };
        ed.explorer.filter = "TestHit".to_owned();
        let mut output = ctx.run_ui(input, |ui| {
            ed.shortcuts(&ctx);
            assert!(ctx.memory(|m| m.has_focus(egui::Id::new("explorer_filter"))));
            ed.explorer_ui(ui);
        });
        output.textures_delta.clear();
        assert!(ed.game.doc.exists(hit));
        assert_eq!(ed.game.doc.selection, vec![hit]);
        ed.game.doc.selection.clear();
        assert!(ed.select_explorer_results());
        assert_eq!(ed.game.doc.selection, vec![hit]);
    }
}

#[cfg(test)]
#[test]
fn clip_alt_g_resets_in_viewport_without_toggling_workspace_grid() {
    use crate::anim_editor::{
        model::{KeyframeValue, TrackType},
        ops,
    };
    use crate::bee_animate::host::{BeeAnimatePlugin, PLUGIN_ID};
    use egui::{Event, Key, Modifiers};
    let ctx = egui::Context::default();
    let mut harness = Harness::test_empty();
    harness.no_plugins = true;
    harness.no_addons = true;
    let mut app = RengeApp::new_in(&ctx, None, None, None, harness, false);
    let ed = &mut app.ed;
    ed.plugins.load_native(PLUGIN_ID).unwrap();
    let hosted = ed.plugins.native_mut().find_mut(PLUGIN_ID).unwrap();
    hosted.widget_open = true;
    let bee = hosted
        .plugin
        .as_any_mut()
        .downcast_mut::<BeeAnimatePlugin>()
        .unwrap();
    let state = &mut bee.inner.state;
    state.active = true;
    state.rig_cache.root_ref = Some(ed.game.doc.dom.root_ref());
    ops::create_new_animation(state, "Test".into());
    let path = vec!["Head".to_owned()];
    let xf = renge_core::math::Xform {
        pos: glam::Vec3::Y,
        rot: glam::Mat3::from_rotation_y(0.5),
    };
    ops::value_changed(
        state,
        "Root",
        &path,
        TrackType::CFrame,
        0,
        KeyframeValue::CFrame(xf),
        false,
    );
    state.selected_tracks = vec![path.clone()];
    let grid = ed.show_grid;
    let frame = |ed: &mut Editor, press: bool, viewport: bool| {
        let mut events = vec![Event::PointerMoved(egui::pos2(400., 280.))];
        if press {
            events.push(Event::ModifiersChanged(Modifiers::ALT));
            for pressed in [true, false] {
                events.push(Event::Key {
                    key: Key::G,
                    physical_key: Some(Key::G),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::ALT,
                });
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800., 600.),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let deferred = ed.shortcuts(&ctx);
            if viewport {
                egui::CentralPanel::default().show(ui, |ui| ed.viewport_ui(ui));
            }
            ed.finish_grid_shortcut(&ctx, deferred);
        });
        output.textures_delta.clear();
    };
    frame(ed, false, true);
    frame(ed, true, true);
    assert_eq!(ed.show_grid, grid);
    let hosted = ed.plugins.native().find(PLUGIN_ID).unwrap();
    let bee = hosted
        .plugin
        .as_any()
        .downcast_ref::<BeeAnimatePlugin>()
        .unwrap();
    let anim = bee.inner.state.animation_data.as_ref().unwrap();
    let reset = anim.get_track("Root", &path).unwrap().data[&0]
        .value
        .as_cframe()
        .unwrap();
    assert_eq!(reset.pos, glam::Vec3::ZERO);
    assert_eq!(reset.rot, xf.rot);
    frame(ed, true, false);
    assert_ne!(ed.show_grid, grid);
}

#[cfg(test)]
mod zoom_shortcut_tests {
    use super::*;

    fn press_ctrl(ctx: &egui::Context, ed: &mut Editor, key: egui::Key, focus_text: bool) {
        let modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let input = egui::RawInput {
            events: vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |_| {
            if focus_text {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("zoom_test_text_field")));
            }
            ed.shortcuts(ctx);
        });
        out.textures_delta.clear();
    }

    fn app(ctx: &egui::Context) -> RengeApp {
        let mut harness = Harness::test_empty();
        harness.no_plugins = true;
        harness.no_addons = true;
        RengeApp::new_in(ctx, None, None, None, harness, false)
    }

    /// Ctrl+= / Ctrl+- / Ctrl+0 change the UI zoom, and egui's own keyboard
    /// zoom must not also act on them (it zoomed for one frame, then the
    /// per-frame sync snapped back to `ui.zoom`).
    #[test]
    fn ctrl_equals_zooms_ui_without_egui_builtin_zoom() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let ed = &mut app.ed;
        let start = ed.ui.zoom;
        press_ctrl(&ctx, ed, egui::Key::Equals, false);
        assert!((ed.ui.zoom - (start + 0.1)).abs() < 1e-4, "zoom {} after Ctrl+=", ed.ui.zoom);
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-4, "egui zoomed on its own: {}", ctx.zoom_factor());
        press_ctrl(&ctx, ed, egui::Key::Minus, false);
        assert!((ed.ui.zoom - start).abs() < 1e-4);
        press_ctrl(&ctx, ed, egui::Key::Equals, false);
        press_ctrl(&ctx, ed, egui::Key::Num0, false);
        assert!((ed.ui.zoom - 1.0).abs() < 1e-4);
    }

    /// A focused text field (e.g. the Assistant prompt) must not swallow the
    /// zoom shortcuts.
    #[test]
    fn ctrl_equals_zooms_ui_while_text_field_focused() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let ed = &mut app.ed;
        let start = ed.ui.zoom;
        press_ctrl(&ctx, ed, egui::Key::Equals, true);
        assert!((ed.ui.zoom - (start + 0.1)).abs() < 1e-4, "zoom {} after Ctrl+= in text field", ed.ui.zoom);
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-4, "egui zoomed on its own: {}", ctx.zoom_factor());
    }

    /// A focused Script Editor uses Ctrl+=/-/0 to scale script font size, so
    /// Studio UI zoom must leave the key unconsumed for the editor.
    #[test]
    fn ctrl_equals_does_not_steal_script_editor_font_zoom() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let ed = &mut app.ed;
        let start = ed.ui.zoom;
        let script_ref = Ref::new();
        ed.scripts.last_drawn = Some((script_ref, ctx.cumulative_frame_nr()));
        let modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let input = egui::RawInput {
            events: vec![egui::Event::Key { key: egui::Key::Equals, physical_key: None, pressed: true, repeat: false, modifiers }],
            ..Default::default()
        };
        let mut key_still_available = false;
        let mut out = ctx.run_ui(input, |_| {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new(("script_text", script_ref))));
            ed.shortcuts(&ctx);
            key_still_available = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals));
        });
        out.textures_delta.clear();
        assert!((ed.ui.zoom - start).abs() < 1e-4, "UI zoom changed while script editor focused: {}", ed.ui.zoom);
        assert!(key_still_available, "Ctrl+= was consumed before script editor could handle font zoom");
    }

    /// Command palette open blocks UI zoom shortcuts.
    #[test]
    fn ctrl_equals_ignored_while_command_palette_open() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let ed = &mut app.ed;
        let start = ed.ui.zoom;
        ed.ui.command_palette.open = true;
        press_ctrl(&ctx, ed, egui::Key::Equals, true);
        assert!((ed.ui.zoom - start).abs() < 1e-4, "UI zoom changed while command palette open: {}", ed.ui.zoom);
    }
}
