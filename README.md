# Renge Engine

An engine for making 3D games that run on their own, for macOS, Windows and Linux. The
editor and the games it exports are native programs written in Rust; games are scripted in Luau.

- **Build:** parts, terrain, models, materials and shaders, in an editor with two layouts and many color schemes.
- **Script:** Luau with types, in the built-in editor or in Neovim.
- **Move:** fast movement in the style of Source games.
- **Look:** bounced light in every room, physically based materials, FSR 3.1 upscaling, and presets from
  older laptops to big graphics cards.
- **Together:** multiplayer, voice and text chat and editing a place together, over Steam.
- **Export:** a game for all three systems from any one of them, its levels and assets packed into one file.

No account is needed and nothing is loaded from anyone's servers.

## Build it

You need [Rust](https://rustup.rs), and on a Mac the Xcode command line tools.

```sh
cargo build --release
./target/release/renge-engine
```

Tests: `cargo test --workspace`. The Mac app is made by `tools/macos/bundle.sh`, the portable
Windows version by `tools/windows/portable.sh`.

## Read more

- [Your own materials, meshes, animations and sounds](docs/CUSTOM-ASSETS.md)
- [Exporting a game](docs/EXPORT.md) and [multiplayer over Steam](docs/STEAM.md)
- [Movement](docs/MOVEMENT.md), [animation](docs/ANIMATION.md), [chat](docs/CHAT.md), [shaders](docs/SHADERS.md)
- [Services and their names](docs/SERVICES.md), [scripting in Neovim](docs/NEOVIM.md)
- Working on the engine: [AGENTS.md](AGENTS.md), [docs/DEVELOPING.md](docs/DEVELOPING.md) and
  [what "correct" means](docs/CORRECT.md)

## License

[GPL-3.0-only](LICENSE). Renge Engine is a modified version of rustudio, which has the same license.
What that means for a game you sell: [exporting](docs/EXPORT.md#what-to-check-before-selling).
The materials are CC0 ([where each comes from](materials/sources.txt)). Code in `vendor/` keeps its own licenses.
