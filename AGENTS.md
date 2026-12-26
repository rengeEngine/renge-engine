# AGENTS.md

Notes for coding agents (and people) working on Renge Engine. The README covers
what the project is; this is how to find your way around and check your work.

## Build and test

```sh
cargo build --release
cargo test --workspace
```

The programs are `renge-engine` and `renge-player`; crates, environment
variables and folders are named `renge` too. Places are `.renge` files, models
`.rengem`. `crates/renge-core/src/file_types.rs` is the one place that knows the
names used before, so that older files and settings still open: keep it that way.

The workspace is the app (`src/`) plus `crates/renge-account` (online
session, downloads, publishing), `crates/renge-net` (Team Create /
network protocol) and `crates/renge-steam` (multiplayer over Steam). The
desktop app is standalone: `crates/renge-account/src/standalone.rs` keeps it
off everyone's servers. Crates in `vendor/` are third-party; change them only
when there is no way around it.

## Seeing a change work

Unit tests don't cover how things look or feel. Renge Engine has its own harness
for that, described in [docs/DEVELOPING.md](docs/DEVELOPING.md):

- `--screenshot out.png` draws a scene and saves the window.
- `place.renge --play --shots 2,5,10 --screenshot shot.png` plays a place and
  takes timed shots, with `--click`, `--type`, `--key`, `--wheel` and
  `--luau client|server file.luau@T` to drive it.
- `--self-test out.json` drives the editor with scripted input.
- `--bench out.json` measures frame times and the slowest Lua and engine calls.
- `--stats place.renge` lists what's in a place.

Look at the screenshots you take. A test that passes while the picture is
wrong isn't a fix.

## Where things are

[docs/DEVELOPING.md](docs/DEVELOPING.md) maps each workspace crate to its responsibilities and lists the main source files.
The rest of `docs/`:

- [docs/CORRECT.md](docs/CORRECT.md): what a change is judged by.
- [docs/ENGINE-GAPS.md](docs/ENGINE-GAPS.md): what games need that the engine
  can't do yet, and how to find out.
- [docs/EDITOR-UI.md](docs/EDITOR-UI.md): the editor's window, its layouts and panels.
- [docs/MATERIALS.md](docs/MATERIALS.md): the built-in materials.
- [docs/TEAMCREATE.md](docs/TEAMCREATE.md), [docs/AUTH.md](docs/AUTH.md):
  Team Create and sign-in (off in the standalone app).
- [docs/EXPORT.md](docs/EXPORT.md): exporting games, and their main menu.
- [docs/STEAM.md](docs/STEAM.md): multiplayer over Steam.
- [docs/CHAT.md](docs/CHAT.md): text and voice chat in games, with Luau
  examples.
- [docs/AUDIO.md](docs/AUDIO.md): sound in 3D: direction, walls, reverb and rooms,
  with Steam Audio.
- [docs/CUSTOM-ASSETS.md](docs/CUSTOM-ASSETS.md): your own materials, meshes and
  animations, stored with the place.
- [docs/ANIMATION.md](docs/ANIMATION.md): the player model, the built-in
  animations and how to give players your own.
- [docs/ANIMATION-GRAPH.md](docs/ANIMATION-GRAPH.md): graphs that mix animations and
  say which plays when, and the window for them.
- [docs/MOVEMENT.md](docs/MOVEMENT.md): how players run, jump, strafe and surf,
  and the settings for it.
- [docs/CLASSES.md](docs/CLASSES.md): `class` in scripts.
- [docs/SERVICES.md](docs/SERVICES.md): what the services are called, and the
  names they had before.
- [docs/NEOVIM.md](docs/NEOVIM.md): writing a place's scripts in Neovim.
- [docs/SHADERS.md](docs/SHADERS.md): the game's own shaders: how to write one, and
  the limits.
- [docs/HAZE.md](docs/HAZE.md): haze and light beams, and the areas that have them.
- [docs/EXPOSURE.md](docs/EXPOSURE.md): `Lighting.AutoExposure`, the picture adapting to
  bright and dark places.
- [docs/FILM-CURVE.md](docs/FILM-CURVE.md): `Lighting.FilmCurve`, bright things keeping
  their colour.
- [docs/FIRST-PERSON.md](docs/FIRST-PERSON.md): `DrawInFront`, for first-person arms that
  don't go into walls.
- `checks/notes/`: notes on finding paths and on posing arms and legs.
- `checks/renderer/`: five fixed scenes for judging a change to the picture, and
  how to photograph and time them.
- [docs/RENDERER-PLAN.md](docs/RENDERER-PLAN.md): where the renderer is going.

## What is correct

Renge Engine is its own engine: **nothing has to match Studio or any other
editor**, and don't spend time on matching. Judge a change by whether games keep
working, how it plays, how it looks, how fast it is and how easy the editor
is to use, in that order ([docs/CORRECT.md](docs/CORRECT.md)). A comment that says
"Studio does …" tells where a number came from; it is no reason to keep it.
A test that holds such a number may change together with the code, if the new
value is better and the change says why.

## How changes should look

- New tuning values go in `crates/renge-core/src/mech.rs`, not as constants
  scattered in the code.

- Keep a change to one thing, match the style of the surrounding code, and
  add a test for a bug fix where it's practical.
