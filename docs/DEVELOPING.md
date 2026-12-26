# Developing Renge Engine

## Viewport Fullscreen (desktop)

The maximize icon next to Device Simulator in the Test toolbar, or View >
Viewport Fullscreen (F11), opens an immersive borderless viewport on the
current monitor. Edit mode previews the scene; Client Play keeps the game
and its input running. The device simulator is bypassed while keeping the
user's saved Performance 3D resolution setting. F11 always exits; Escape
exits in Edit mode (while in Play mode Escape goes to the game so the
in-game menu stays reachable). Shift+F5 stops Play and restores the editor.
The entry and Escape bindings are listed in Customize Shortcuts.
The dock tree and saved preferences are not replaced or reset. Detached
panels reopen using their last reported geometry (positioning depends on the
window manager). Exclusive fullscreen and monitor selection are not included.

Validation on a real desktop (not the offscreen runner):

```sh
cargo check -p renge -j 4
cargo test -p renge --lib viewport_fullscreen -j 4
# Replace the path with a local test place. Capture before, during and after.
renge-engine /path/to/place.renge --play --key F11@2 --key F11@6 \
  --shots 1,4,8 --screenshot fullscreen.png
```

Compare the window and `.view.png` captures: during fullscreen the viewport
must fill the monitor's physical pixel dimensions; afterward the dock splits
and active tabs must match the first capture. Repeat with a second monitor,
a HiDPI display, a detached panel, the Device Simulator and a saved 50%
3D resolution setting. Manually test alt-tab, game keyboard/mouse, Escape
with and without a game TextBox/capture, Shift+F5, and closing/reopening while
fullscreen. Check that saved layout and resolution preferences are unchanged.

## Command-line options

Use `--play-host` with a place to host a network playtest over Steam; it
prints `Steam lobby: N`. Friends join by accepting an invite, or with
`--play-connect N`. `+connect_lobby N` (what Steam passes when a friend
clicks Join Game) starts the editor and joins. See [Multiplayer](STEAM.md).

Mostly for automated testing and benchmarking.

```sh
renge-engine --screenshot out.png # draw ~120 frames, save the window, exit
renge-engine --self-test out.json # drive the editor with scripted input, exit
renge-engine place.renge --bench out.json [--play] [--seconds 10] # frame times (avg, 1% low, slowest frames)
RENGE_UI_SHOTS=layouts renge-engine place.renge --ui-shots DIR # both editor layouts, with their menus and buttons
RENGE_UI_SHOTS=assets renge-engine place.renge --ui-shots DIR # the Assets panel, for a place with an asset folder
RENGE_BACKGROUND=1 renge-engine ... # any scripted run, without coming to the front or taking the keyboard
renge-engine --stats place.renge # what's in a place (counts by class)
renge-engine --camera X,Y,Z,YAW,PITCH ... # start the camera somewhere (degrees)
# Play a place in a window of a fixed size: click at 40 s, run
# Luau on the client at 45 s, screenshot (plus FILE.view.png) and Output at 50 s
renge-engine place.renge --play --window 1148x1072 --click 110,143@40 \
  --luau client probe.luau@45 --screenshot shot.png --shot-after 50 --log out.txt
# Several shots timed from the start of Play: shot-2s.png, shot-10s.png, ...
# (each with .view.png, the viewport alone) and shot.frames.json (frame times)
renge-engine place.renge --play --from-play --shots 2,5,10,20,40 --screenshot shot.png
# A fractional time keeps its decimals (--shots 2.5 -> shot-2.5s.png, 6 or 6.0
# -> shot-6s.png); every file written is printed as "[shot] /abs/path.png" on
# stdout and at the end of the --log file.
# Click a TextBox, type into it, press Enter; turn the wheel at a view position
# (over a ScrollingFrame) instead of the centre:
renge-engine place.renge --play --from-play --shots 5 --screenshot t.png \
  --click 120,95@2 --type "hello"@2.5 --key Enter@3 --wheel -3@4:400,250
# The Device Simulator on another computer's screen (ids in
# crates/renge-core/src/devices.rs); with a device, --click and
# --ldrag positions are the device screen's points; --action switches it
# mid-run (device:ID, device:none, device_simulator,
# device_form:desktop|handheld, device_scaling:fit|actual|physical,
# device_popup:devices|scaling, device_calibrate, device_manage,
# device_controller: the virtual controller, keys as a gamepad,
# device_pad_layout:generic|xbox):
renge-engine place.renge --play-only --window 1914x718 --device hd_720 \
  --action device:generic_handheld_720@8 --screenshot d.png --shot-after 10
# A player's window at a device pixel scale (a HiDPI display, headless only):
# the GUI lays out in the 1200x900 logical view (--click positions too) and
# draws 1.5 device px per px, so the shots are 1800x1350. Text sizes, line
# heights and TextBounds follow the device px.
renge-engine place.renge --headless --play-only --window 1200x900 --device-scale 1.5 \
  --screenshot hidpi.png --shot-after 2
cargo test --workspace # unit tests (undo/redo, files, Luau runtime, physics, meshes, FBX, GUI, PKCE)
```
`RENGE_DETERMINISTIC=1` makes a run reproducible, for comparing two builds:
the Play VM's random seed is fixed, objects get ids in creation order, and
neither the settings file nor the game-settings file is read or written.
Off by default; only the value `1` enables it. Any other value no longer
skips loading the settings file, as it did before.
`RENGE_GUI_DEBUG=1` logs GUI clicks and remote calls to Output;
`RENGE_NO_GUI=1` hides every GUI (to tell GUI from 3D in a picture).
`RENGE_TEXT_SUBPIXEL` sets how GUI text advances from glyph to glyph.
Unset or `off`, the default, gives whole-pixel text: each glyph's exact
advance is rounded to a whole device pixel on its own. `on` (or `true`,
`1`) gives quarter-pixel text: one pen runs through the whole text and only
its position is rounded, so "11111" in Montserrat Bold at 18 px is 31 px
where whole pixels give 30. Whole pixels are the default because the GUIs of games
made so far were laid out with them. The value is read once at startup.
`RENGE_HEADLESS_HZ=144` paces a headless run (and a `--bench` with it,
which is otherwise unpaced) at that display rate instead of 60 Hz, to see
how Play behaves on a faster monitor.
`RENGE_MOTION_TRACE=FILE` writes how the player's character moves from
one displayed frame to the next, for finding stutter: a line for each
displayed frame, gameplay step and worker step
(crates/renge-core/src/motion_trace.rs).
`RENGE_PRESENT_TRACE=FILE` writes the window's frame timeline, for
finding missed refreshes: per frame, when its redraw came, the UI pass,
the swapchain acquire, submit and present, when the GPU finished it and,
on Wayland, when and on which vblank the compositor showed it
(`wp_presentation`), all in CLOCK_MONOTONIC µs (src/present_trace.rs).
On Wayland the window paces its frames to that presentation clock: one
frame starts each refresh, timed to be ready mid-refresh, while the frame
before it may still be on its way to the screen (src/present_pacing.rs;
without the protocol, winit's frame-callback pacing).
`WGPU_ADAPTER_NAME=NAME` (wgpu's own variable) runs Renge Engine, windowed or
`--headless`, on the GPU whose name contains NAME in any case, e.g. `7700S`
or `780M` on a hybrid laptop; `vulkaninfo --summary` lists the names.
Without it Renge Engine takes a discrete GPU before an integrated one. A software rasterizer (llvmpipe, WARP)
is taken only when no real GPU can draw, even if named;
`WGPU_FORCE_FALLBACK_ADAPTER=1` picks it
(crates/renge-render/src/gpu_caps.rs). The diagnostic log's
`GPU:` line names the GPU in use.

Graphics card times: with `RENGE_GPU_TIMING=1` the `--bench` report has
`gpu_frame_ms` and, under `sections`, a `gpu: ...` line for each pass. Apple's chips only time whole passes, and passes overlap there, so
each one is counted from where the one before it ended.
Without a window, GPU errors are printed to the terminal: look for them.
`RENGE_AUTO_QUALITY_LEVEL=15` holds automatic quality at a level (1 to 21), the
only fair way to compare two builds; `RENGE_QUALITY_TRACE=1` prints every change
it makes. Take turns between the builds: the same one varies by 15 % with the
Mac's heat. Automatic quality aims for 60 frames a second where the card's time
is known, and on dense screens draws up to 20 % fewer pixels each way before it
gives up a level.

Movement: with `RENGE_MOTION=on` the renderer works out how far every pixel's
surface moved since the last frame (`crates/renge-render/src/motion.rs`), for
what puts several frames together. `view` shows it and `frames:FOLDER,FIRST,COUNT`
writes it to files ([checks/renderer/README.md](../checks/renderer/README.md)).
While nothing asks for it there is no pass and no memory for it.

Upscaling (`crates/renge-render/src/upscale.rs`, the Upscaling setting,
`RENGE_PERF_UPSCALING=auto|native|quality|balanced|performance|off`): the scene is drawn
at `Target::size`, each frame shifted by another part of a pixel, and AMD's FSR 3.1
(`upscale_fsr3.wgsl`, a port of the FidelityFX SDK's shaders) makes the picture
at `Target::out` from it, the movement and the frames before. The finished
picture goes in, after post effects; screen shaders, highlights, adornments on top and the
GUI are drawn on what comes out, at full size. What glass, water and effects
changed is told apart by comparing the scene with the copy of it made before
they are drawn. A new pass that draws on the finished picture has to use
`Target::out`; one that reads the scene's depth, uv instead of pixels.

Light that bounces (`crates/renge-render/src/bounce.rs`, `bounce.wgsl`, the Bounced
light setting, `RENGE_PERF_BOUNCED_LIGHT=high|medium|low|off`): two grids of cells
follow the camera, 2 and 4 studs a cell. A worker copies the level into them
(`Game::sync_bounce` gathers the parts, `bounce::build` fills the cells), a
compute shader traces 64 rays from a few hundred cells a frame, and every shader
that lights a surface reads the result with `bounced` in `shaders/scene`, in place of the
even light from the sky. Rules that keep it right:

- A solid cell holds no light and counts for nothing, so a wall must fill at
  least one cell wherever it stands (`Fill::solid`); that is what stops leaks.
- Loose parts under `BOUNCE_LOOSE` studs, characters among them, are lit by it but
  neither stop light nor return any.
- Cells are traced one after another. Whatever changes all the time has to change in
  small steps, or neighboring cells show different moments: a lamp that
  flickers or turns bounces its average over a second (`Lately`).
- Walls light each other for many rounds after a lamp went off, so what it reached gives back
  less for a second (`went_out`). Test a change with a lamp that goes off, not only on.
- Once the light has settled nothing is traced until something changes.

It needs compute shaders, so with OpenGL, or with the reduced set of textures, there is
none and the light is as with the setting off. The numbers are `BOUNCE_*` in `mech.rs`.

The engine's own shaders are built without the guard that ends endless loops,
which slows them on a Mac (`engine_shader.rs`), so a loop in them
must end by itself. A game's shaders keep every guard;
`RENGE_SHADER_CHECKS=all` puts it back everywhere.

The `--bench` report (round 20) has, besides avg / 1%-low fps and the
section timers per frame (`play_tick`, `p6b_lua`, `gui_walk`, `gui_mesh`,
`ray_parts`, … and `between_frames`, the time outside the frame's own work),
`lua`: the slowest Lua by connection ("Chunk:line Event"), by resumed
thread ("(resume) Chunk:line" where it waits) and by script start, and
`api`: the slowest engine members called from Lua ("call
FindPartOnRayWithIgnoreList", "index Position") with their call counts.
`RENGE_HITCH=1` prints every Lua resume over 10 ms (with the engine
calls inside one over 300 ms) and every engine call over 5 ms, to find
hitches.
`RENGE_BENCH_SLOW=MS` prints `BENCH_SLOW <end> <ms> <work ms>` for each
measured frame of MS or more, `<end>` in CLOCK_MONOTONIC seconds, so samples
from `perf record -k CLOCK_MONOTONIC` can be matched to the slow frames.
The cost of script execution per operation (pure Luau, property reads and
writes, methods, datatypes, event handlers, task.spawn / defer / wait) is
measured offline by an ignored engine test, in ns and user-space
instructions per op (crates/renge-engine/src/luau_bench.rs; `_FILTER`,
`_OUT=file.json` and `_MS` settings there):
`cargo test --profile agent -p renge-engine --lib luau_bench -- --ignored --nocapture`.
`RENGE_SAVE_PLACE=FILE.renge` writes the Workspace and Lighting as
drawn at the first `--shots` / `--screenshot` shot (a played map, for
offline repros; PackageLinks left out). `RENGE_CULL_OFF=LIST` switches
culling stages off (`occlusion`, `frustum`, `lod`, `distance` or `all`),
and `RENGE_CULL_OFF_FILE=PATH` reads the same list from PATH every
frame while it exists, to compare one view with and without a stage.

On macOS there is no gamescope: `--screenshot`, `--self-test` and `--bench`
open a normal window (keep it in front; macOS slows down hidden windows).
On Linux, `--screenshot`, `--self-test` and `--bench` run inside a headless gamescope,
so they never open a window on your screen (`RENGE_VISIBLE_TESTS=1` shows
them). gamescope's own lines (and its Xwayland's and Vulkan WSI layer's) stay
out of the console: Renge Engine's stdout / stderr come through, gamescope's are
shown only when the run fails. The self-test's last step opens your place
(set `RENGE_PERF_PLACE` to a local place file) read-only,
plays it for 5 s and records the average and 1%-low frame times.

## Which crate do I edit?

| Package | Edit here for |
|---|---|
| `renge` (root) | The editor's window, editing tools, plugins, and project workflows |
| `renge-core` | Documents, undo, file I/O, math, assets, meshes, and terrain data |
| `renge-physics` | Rigid bodies, collisions, queries, and humanoid physics |
| `renge-materials` | The list of built-in materials, and the code that paints one where its photos in `materials/` are missing ([MATERIALS.md](MATERIALS.md)) |
| `renge-render` | Rendering, shaders, lighting, skinning, and world-space GUIs |
| `renge-engine` | Luau APIs, simulation, replication, GUIs, avatar, and audio |
| `renge-player` | Play and Run, game input, the game menu, and the standalone window |
| `renge-net` | Team Create connections and live synchronization |
| `renge-account` | Sign-in, avatars, asset access, and publishing |

Build the standalone player with `cargo build -p renge-player`.
Use `cargo check --workspace --all-targets` and `cargo test --workspace` to check the full workspace.

## Source paths

| Path | What it does |
|---|---|
| `crates/renge-core/src/doc.rs` | the document: DOM, undo/redo, copy/paste, group, file I/O |
| `crates/renge-render/src/render/`, `crates/renge-render/src/shaders/` | the wgpu renderer (an offscreen MSAA texture shown in egui); what is in which file is below |
| `crates/renge-render/src/scene.rs` | turns parts and Lighting into draw data |
| `src/viewport.rs` | camera input, picking, selection boxes, gizmos |
| `src/editor_layout.rs` | the two window layouts (floating tools, side strip): the slim top bar, the tools and the strip. The old ribbon is the "all tools" shelf, and the whole top in `--self-test` (`RENGE_EDITOR_LAYOUT` picks a layout) |
| `src/explorer.rs`, `src/properties.rs` | the Scene and Inspector panels ("Explorer" and "Properties" in the code) |
| `src/app.rs` | menus, toolbar, shortcuts, docking, screenshot harness |
| `src/start_page/templates.rs`, `src/start_page/starter_game/` | the new-place templates; the Starter Game's scripts, as files |
| `src/project_editor_files.rs`, `assets/luau/` | what a project folder needs for Neovim: engine types, luau-lsp setup, formatting |
| `src/account_ui.rs` | the account window (background threads) |
| `src/selftest.rs` | `--self-test` scripted input driver |
| `crates/renge-engine/src/runtime.rs`, `crates/renge-engine/src/ltypes.rs` | Luau runtime: Instance API, signals, scheduler; Classic datatypes |
| `crates/renge-player/src/play.rs`, `crates/renge-physics/src/physics.rs` | Play / Run / Stop, character, physics; `physics::move_humanoid` is the Humanoid controller (floor rays, hip spring, body box) |
| `crates/renge-physics/src/stepping.rs`, `drives.rs`, `servos.rs` | the world's step on rapier (240 a second, bodies in the game's own order so every computer gets the same result), and the constraints: joints, motors, winches, springs, movers. `solver/` is the joint maths IKControl poses limbs with |
| `crates/renge-player/src/play_network_drift_tests.rs` | a host and a client in one test, and how far apart their objects get; `cargo test --release -p renge-player drift_report -- --include-ignored --nocapture` prints the table |
| `src/script_editor.rs` | script tabs: highlighting, line numbers, syntax check |
| `crates/renge-engine/src/replicate.rs` | server → client copy and per-frame replication |
| `crates/renge-core/src/character.rs`, `crates/renge-engine/src/player_model.rs`, `crates/renge-core/src/player_animate.luau` | the player: its mesh, bones and built-in animations (`assets/character`, made by `tools/character/build.py`), the Model it spawns as, and the script that animates it ([ANIMATION.md](ANIMATION.md)) |
| `crates/renge-core/src/particle_pictures.rs` | the pictures particles, Fire, Smoke, Sparkles, Explosion and ForceField use (`assets/particles`, drawn by `tools/particles/build.py`) |
| `crates/renge-core/src/source_move.rs`, `crates/renge-physics/src/humanoid.rs` | how characters move: the Source-style running, strafing and surfing with its settings, and the state machine and forces it is part of ([MOVEMENT.md](MOVEMENT.md)) |
| `crates/renge-core/src/asset_folder.rs`, `src/asset_browser.rs` | the asset folder beside a place: noticing, importing and replacing files; the Assets panel |
| `crates/renge-core/src/anim_graph.rs`, `crates/renge-engine/src/domains/anim_graph.rs`, `crates/renge-engine/src/graph_preview.rs`, `src/anim_graph/` | animation graphs: kept in a place, played, played on their own for a picture, and their window ([ANIMATION-GRAPH.md](ANIMATION-GRAPH.md)) |
| `crates/renge-core/src/skeleton_fit.rs`, `crates/renge-core/src/pose.rs` | fitting imported human animations to the player; posing it without a game, for pictures |
| `crates/renge-engine/src/rig.rs`, `crates/renge-engine/src/avatar.rs` | posing from Bone and Motor6D Transforms, states; characters in older places built of six or fifteen parts |
| `crates/renge-core/src/authority.rs` | Workspace.AuthorityMode: the five settings Server needs, set together in Properties and forced on in Play |
| `crates/renge-core/src/fixed_sim.rs`, `crates/renge-player/src/play_fixed_sim.rs` | the fixed simulation: the 60 Hz clock, and Play's frame of simulation frames (BindToAnimation / BindToSimulation, the Humanoids, four world ticks each) |
| `crates/renge-engine/src/sim_access.rs` | what a simulation callback may touch: the API dump's SimulationAccess / ThreadSafety and the two error messages |
| `crates/renge-engine/src/input_stream.rs`, `crates/renge-engine/src/prediction.rs` | Server Authority: the client's inputs, ControlStates and camera reaching the server each simulation frame; GetPredictionStatus / SetPredictionMode |
| `crates/renge-engine/src/stitch.rs` | Server Authority: keys for instances made in simulation callbacks; replicate.rs `stitch_arrive` makes the client's one the server's copy |
| `crates/renge-steam-audio`, `crates/renge-engine/src/audio_dsp.rs`, `acoustics.rs` | sound in 3D: Valve's library and how it is loaded, direction and effects, walls and rooms ([AUDIO.md](AUDIO.md)) |
| `crates/renge-core/src/default_scripts.rs` | the default player and character scripts, and where they are looked for |
| `crates/renge-core/src/mesh.rs`, `crates/renge-core/src/texture.rs`, `crates/renge-core/src/assets.rs` | mesh parsing (Classic mesh 1–7, OBJ), PNG/JPEG/DDS, asset download and cache, clothing |
| `crates/renge-engine/src/runtime_ext.rs`, `crates/renge-engine/src/library.luau` | engine members beyond the core API (ClickDetector, Sound, Mouse, tags, raycasts…) and services written in Luau (TweenService, Debris, DataStores…) |
| `crates/renge-player/src/play_game.rs` | in-game interaction in Play: clicks, chat, tools and hotbar, explosions, sounds, NPC MoveTo |
| `crates/renge-engine/src/voice/`, `crates/renge-player/src/play_voice.rs`, `play_text.rs`, `voice_ui.rs` | voice chat: microphone, codec, mixing and the host's rules; both chats between host and guests; what the player sees of voice chat ([CHAT.md](CHAT.md)) |
| `crates/renge-core/src/terrain.rs`, `crates/renge-engine/src/audio.rs` | voxel terrain (SmoothGrid) decoding and meshing; sound playback (rodio) |
| `crates/renge-core/src/bench.rs` | frame-time measurement and the section timers |
| `crates/renge-engine/src/gui.rs`, `crates/renge-engine/src/gui_walk.rs`, `crates/renge-engine/src/gui_input.rs` | GUIs: fonts, images, rich text; layout and drawing of one GUI; placing GUIs on screen / surfaces / billboards and the mouse and keyboard |
| `crates/renge-core/src/fbx.rs` | binary FBX reader and the Classic-style import for `LoadAsset` |
| `crates/renge-core/src/devices.rs`, `crates/renge-player/src/device_view.rs`, `crates/renge-player/src/virtual_pad.rs`, `src/device_sim/` | the Device Simulator: other computers' screens (desktops and handheld PCs), where the screen sits in the view, the virtual controller's key map, the editor's simulator state and panels |
| `crates/renge-account` | the Classic session (cookie, keyring, CSRF), profile and avatar, experiences, downloads, publishing |
| `crates/renge-account/src/standalone.rs` | the standalone gate: which hosts are Classic's, and the menu actions that need them |
| `crates/renge-core/src/stand_ins.rs` | the default character's body and animations, drawn here for when Classic's files aren't on this computer |
| `crates/renge-core/src/custom_assets.rs`, `src/custom_assets_ui.rs`, `crates/renge-player/src/asset_share.rs` | custom materials and animations: reading and fitting them, their windows, and sending imported files to other players (see [CUSTOM-ASSETS.md](CUSTOM-ASSETS.md)) |
| `crates/renge-core/src/file_types.rs` | the engine's own file types, and opening older files and settings |
| `crates/renge-core/src/gpu_api.rs`, `crates/renge-render/src/gpu_health.rs` | which graphics API to start with on Windows; what happens when the driver stops |
| `crates/renge-steam` | Steam: lobbies, friends, and the links between players' computers |
| `crates/renge-player/src/co_edit.rs`, `src/steam_ui.rs` | editing a place together over Steam; the Steam window |

## Inside the renderer

A frame is `Renderer::render_with_culling` in `render/frame/mod.rs`, which reads as a
list of its stages. Each stage has a file:

| File in `render/frame/` | Stage |
|---|---|
| `cull.rs` | what is in view, and the list of what to draw |
| `uploads.rs` | what changed goes to the graphics card |
| `sun.rs`, `lamps.rs` | the shadow maps of the sun and of lamps |
| `probe.rs` | the surroundings that shiny things reflect |
| `scene.rs` | the picture itself: solid things, ground, decals, see-through things |
| `ambient.rs`, `glass.rs`, `wireframe.rs` | shading in corners, the copy behind glass and water, wireframes |
| `brush.rs` | remembers what is bound, so nothing is bound twice, and counts draw calls |

Stages share two plain structs: `Shown` is what holds for the whole frame (camera, size,
settings), `Listed` is what it will draw. After the picture come `render/post.rs`
(bloom, the final picture), `motion.rs`, `upscale.rs` and `bounce.rs`. `mirror.rs` keeps
each finished scene for the next frame's reflections and contact shadows. `haze.rs` fills the haze's cells before the
scene is drawn; everything drawn reads them through `hazed` in `air.wgsl`.
`exposure.rs` measures each finished scene and picks the exposure the next is drawn at.

| Elsewhere in `render/` | |
|---|---|
| `mod.rs` | the `Renderer` struct |
| `setup/` | making it: layouts, pipelines, shadow maps, starting over for a new place |
| `pipelines.rs`, `shader_source.rs` | the pipelines, and the shader text put together for each |
| `globals.rs` | what every shader is told about the frame |
| `mesh.rs`, `textures.rs`, `materials.rs`, `items.rs`, `ground.rs` | what is kept on the card |
| `targets.rs` | the textures a frame is drawn into |
| `vf.rs` | ViewportFrames |

The scene's shader is one program in 26 files, `shaders/scene/*.wgsl`, joined in the order
`shaders/mod.rs` lists them. They see each other's functions. Lighting is in `surroundings.wgsl`
(sky, reflections, bounced light), `sun.wgsl`, `lamps.wgsl` and `contact.wgsl`
(shadows where things touch); how a surface uses it is in
`parts.wgsl`, `parts_low.wgsl` (Low), `terrain.wgsl` and `water.wgsl`.

To add an effect: a file for its passes, a stage in the outline, a setting in
`renge_settings.rs` with its cost in `quality.rs`, and nothing at all, no pass and no
texture, while it is off.
