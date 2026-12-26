# Credits

Renge Engine is a modified version of [rustudio](https://github.com/rustudio-org/rustudio), © its
authors, under [GPL-3.0-only](LICENSE). It was changed in December 2026;
[the README](README.md#how-different-it-is-from-rustudio) says what changed.

## Code

| What | License | Where |
|---|---|---|
| [r-engine](https://github.com/Anime-Vanguards/r-engine), © 2026 its authors | GPL-2.0-or-later, used under GPL-3.0 | parts of `crates/renge-engine/src/runtime_json.rs` and `crates/renge-physics/src/query_shapes.rs` |
| [FidelityFX SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK) (FSR 3.1), © Advanced Micro Devices | MIT | `crates/renge-render/src/upscale_fsr3.wgsl`, rewritten in WGSL |
| Sine, cosine and other functions from AMD's libm, © Advanced Micro Devices | MIT | `crates/renge-core/src/crt32.rs` |
| [SignalPlus](https://github.com/AlexanderLindholt/SignalPlus), © Alexander Lindholt | MIT | the starter game's `Signal.luau` |
| [Vide](https://github.com/centau/vide), © centau | MIT | the starter game's `Vide` |

## Libraries beside the program

| What | License | Where |
|---|---|---|
| [Steam Audio](https://valvesoftware.github.io/steam-audio/) 4.8.1, © Valve Corporation | [Apache-2.0, with parts by others under theirs](crates/renge-steam-audio/STEAM-AUDIO-LICENSE.txt) | taken from Valve's release by `crates/renge-steam-audio/build.rs`, unchanged |
| Steamworks, © Valve Corporation | Valve's own, not free software | [multiplayer over Steam](docs/STEAM.md) |

## Art, sounds and fonts

| What | License | Where |
|---|---|---|
| Player model and animations, by [Quaternius](https://quaternius.com) | CC0 | `assets/character/` |
| Materials, from [ambientCG](https://ambientcg.com) and [Poly Haven](https://polyhaven.com) | CC0 | `materials/` ([where each comes from](materials/sources.txt)) |
| [Tabler Icons](https://tabler.io/icons), © Paweł Kuna | MIT | `assets/tabler/` |
| Noto and Arimo fonts | SIL OFL 1.1 | `assets/fallback/` ([notices](assets/fallback/NOTICE.txt)) |
| Twemoji Mozilla; emoji by Twitter and others | [Apache-2.0 and CC BY 4.0](assets/fallback/Twemoji-LICENSE.md) | `assets/fallback/` |
| Christmas greeting | CC0 | `assets/audio/` ([sources](assets/audio/SOURCE.txt)) |

## Changed copies of crates

In `vendor/`, each with its own license file. What was changed is in the root `Cargo.toml` above each
one, in `PATCHES.md` where there is one, and marked `renge` in the code.

| Crate | License |
|---|---|
| egui, egui-wgpu, epaint | MIT or Apache-2.0 |
| egui_dock | MIT |
| Luau (`luau0-src`), mlua, mlua-sys | MIT |
| rbx_binary, rbx_dom_weak, rbx_reflection_database, rbx_xml | MIT |
| rapier3d, parry3d, winit | Apache-2.0 |
| rustls | Apache-2.0, ISC or MIT |

The other crates come from crates.io; `Cargo.lock` lists them.
