<div align="center">

# Renge Engine

**An engine for 3D games that run on their own, on macOS, Windows and Linux.**<br>
A native editor and player in Rust, games scripted in Luau, multiplayer over Steam.

[Build it](#build-it) · [What's in it](#whats-in-it) · [Changes from rustudio](#how-different-it-is-from-rustudio) · [Docs](#docs)

<img src="docs/images/hall.jpg" alt="A long hall with marble pillars, a wooden floor and dozens of colored lamps, drawn by the engine" width="100%">

</div>

No account is needed, and the engine loads nothing from anyone's servers.

> [!NOTE]
> Renge Engine is a heavily modified version of [**rustudio**](https://github.com/rustudio-org/rustudio), under the same license.
> [What was replaced, added and kept](#how-different-it-is-from-rustudio) is listed below.

## What's in it

### An editor of its own

<img src="docs/images/editor.jpg" alt="The editor with the side strip layout: scene list, 3D view and inspector" width="100%">

Two layouts to choose from, many color schemes, terrain and material tools, an animation editor, and an Assets
panel that follows a folder: save a model in Blender again and the game has it. Edit a place together
with friends over Steam, and test it together too.

<img src="docs/images/floating-tools.jpg" alt="The floating tools layout, with the material picker open" width="100%">

*The other layout, floating tools, with the material picker open.*

### A renderer for grounded, realistic scenes

| | |
|:---:|:---:|
| <img src="docs/images/materials.jpg" alt="Spheres and boxes in metal, rust, plastic, stone and glass on a marble floor"> | <img src="docs/images/outside.jpg" alt="A brick house by a river with trees and hills"> |
| Physically based materials, glass, water, your own shaders | Terrain, water, sun shadows |

- **Light that bounces** in every room and on every preset, with no ray tracing hardware.
- **75 built-in materials** with normal, roughness and height maps, all CC0.
- **FSR 3.1** upscaling, motion blur, and four presets where every effect is a setting of its own.

Frames a second on a MacBook with an M4, full screen at 2940 × 1912 (0.21.0):

| Scene | Low | Medium | High | Ultra |
|---|:---:|:---:|:---:|:---:|
| Dark room | 314 | 126 | 96 | 87 |
| Outside | 255 | 102 | 78 | 71 |
| Fast movement, many effects | 292 | 100 | 68 | 60 |

[How this was measured, and what still falls short](checks/renderer/results/0.21.0/README.md).

### Games that feel fast and ship whole

<img src="docs/images/killswitch.jpg" alt="Killswitch, a game made with the engine: players vote for a map in the lobby" width="100%">

*Killswitch, a game made with the engine.*

- **Movement in the style of Source games:** strafing, bunny hopping and surfing, without a script.
- **Typed Luau**, in the built-in editor or in Neovim, and a starter game with a proper structure.
- **Multiplayer, text chat and voice chat** over Steam.
- **Player saves**, and a main menu, an Esc menu and a settings page that you can replace with your own.
- **Export** for all three systems from any one of them, with levels and assets packed into one file.

## How different it is from rustudio

rustudio was an editor and player built around another platform: its servers, its file types, its
characters, and matching how its editor looked and measured. Renge Engine is for making games of your own,
so most of what a player or a developer sees has been replaced.

| | rustudio | Renge Engine |
|---|---|---|
| **Purpose** | Match another editor closely | Its own engine, judged by [how games play, look and run](docs/CORRECT.md) |
| **Online** | An account and another company's servers | None. Multiplayer and editing together go over Steam |
| **Files** | Another platform's types | `.renge` places and `.rengem` models. Older files still open |
| **Systems** | Also phones and the web | macOS, Windows and Linux only |
| **Editor** | A ribbon, laid out like the other editor | New window, two layouts, more color schemes, Assets panel |
| **Players** | Two block-style rigs | One CC0 model with a full skeleton and a library of animations |
| **Movement** | Starts and stops at once | Source-style, with the old way as a setting |
| **Materials** | The other platform's set | 75 CC0 materials, and your own |
| **Names** | The other platform's service names | [Its own](docs/SERVICES.md): `World`, `SharedAssets`, `ServerCode` … Scripts can still ask for the old ones |

**New in Renge Engine:** exporting games as programs, packed game data, the menus, player saves, voice chat, custom
shaders, meshes and animations stored with the place, the starter game and the Neovim setup.

**Reworked:** the renderer. Lamps, shadows, bounced light, motion, upscaling and the presets are new or rewritten, its one big
shader and source file are now split into modules, and it runs faster. The same room on High, in 0.18.0 and in 0.21.0:

<img src="docs/images/before-after.jpg" alt="The same dark room twice: with a black ceiling in 0.18.0, and with light bounced onto the ceiling in 0.21.0" width="100%">

**Still built on rustudio's work:** the foundation. The object model and scripting API, the Luau runtime, physics, the terrain
system, the script editor and the renderer's base all started there, and Renge Engine would not exist without them.

There is no exact count of the changes, because rustudio's own history isn't in this repository. To give an idea of the size: from version
0.16.1 to 0.21.0 alone, about 530 files changed, with 34,000 lines of the engine's code written and 130,000 taken out.

## Build it

You need [Rust](https://rustup.rs). On a Mac, also the Xcode command line tools; on Linux, the
packages `pkg-config`, `libasound2-dev` and `libudev-dev` (Debian and Ubuntu names). On Windows, also
Visual Studio's C++ build tools; then double-click `build.bat`.

```sh
git clone https://github.com/rengeEngine/renge-engine.git
cd renge-engine
cargo build --release
./target/release/renge-engine
```

| To | Run |
|---|---|
| test everything | `cargo test --workspace` |
| make the Mac app | `tools/macos/bundle.sh` |
| build on Windows, with the DLLs beside it | `build.bat` |
| make the portable Windows version on a Mac or Linux | `tools/windows/portable.sh` |

**Where it stands:** the engine is made and measured on a Mac. The newest renderer hasn't been tried on Windows, on Linux or on an
NVIDIA card yet. What games may still miss is in [ENGINE-GAPS.md](docs/ENGINE-GAPS.md).

## Docs

| Making a game | Working on the engine |
|---|---|
| [Materials, meshes, animations, sounds](docs/CUSTOM-ASSETS.md) | [AGENTS.md](AGENTS.md): where to start |
| [Movement](docs/MOVEMENT.md), [animation](docs/ANIMATION.md), [animation graphs](docs/ANIMATION-GRAPH.md) and [sound](docs/AUDIO.md) | [Developing](docs/DEVELOPING.md): crates, files, test tools |
| [Shaders](docs/SHADERS.md), [haze and light beams](docs/HAZE.md), [exposure](docs/EXPOSURE.md), [film-like colours](docs/FILM-CURVE.md), [first-person arms](docs/FIRST-PERSON.md) | [What "correct" means](docs/CORRECT.md) |
| [Text and voice chat](docs/CHAT.md) | [The editor's window](docs/EDITOR-UI.md) |
| [Services and their names](docs/SERVICES.md) | [Where the renderer is going](docs/RENDERER-PLAN.md) |
| [Scripting in Neovim](docs/NEOVIM.md) | [What the engine can't do yet](docs/ENGINE-GAPS.md) |
| [Exporting](docs/EXPORT.md) and [Steam](docs/STEAM.md) | |

## Helping

Bug reports and pull requests are welcome. For a bug, say what you did, what happened and which system you are on, and add a
small place that shows it if you can. For a change, [AGENTS.md](AGENTS.md) says how to build, test and look at the result.

Found a security problem? Please report it privately, with **Report a vulnerability** on the repository's Security tab.

## License

[GPL-3.0-only](LICENSE), like rustudio, which this is a modified version of.
What that means for a game you sell: [exporting](docs/EXPORT.md#what-to-check-before-selling).
The built-in materials are CC0 ([where each comes from](materials/sources.txt)), and so are the player model and its
animations, by Quaternius. Code in `vendor/` keeps its own licenses. Everyone whose work is in here is in [CREDITS.md](CREDITS.md).

Renge Engine is an independent project. It is not made, endorsed or supported by Roblox Corporation; Roblox and Roblox Studio
are its trademarks.
