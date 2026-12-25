# Writing scripts in Neovim

A place can be a folder of `.luau` files instead of one `.renge` file. Edit
them in Neovim with the folder open in Renge Engine, and each save shows up in
the open place at once. Edits made in Renge Engine are written back to the files.

## Making the folder

1. Open the place, or start one: the Starter Game template is made for this.
2. File > Save as Project Folder…, leave **Set up for Neovim** on, and save.
   **Open project folder afterwards** keeps working in the folder from then on.

Or from a terminal:

```sh
renge-engine --export-project my-game place.renge
renge-engine my-game
```

`--no-editor-files` leaves out what is below.

| File | What it does |
| --- | --- |
| `src/` | The scripts: `.server.luau`, `.client.luau`, and `.luau` for modules |
| `<name>.renge` | The rest of the place, such as the map |
| `default.project.json` | Which folder goes where in the game |
| `sourcemap.json` | The same for luau-lsp; Renge Engine keeps it up to date while the folder is open |
| `types/engine.d.luau` | The engine's classes, events and globals, for luau-lsp |
| `.nvim.lua` | Sets up luau-lsp for this folder |
| `.luaurc` | Strict types everywhere, when the place's own Scripts all start with `--!strict` |
| `stylua.toml` | Formatting rules |

## Setting up Neovim

You need Neovim 0.11 or newer and [luau-lsp](https://github.com/JohnnyMorganz/luau-lsp)
(`:MasonInstall luau-lsp`). Then add this to your config:

```lua
vim.o.exrc = true
```

Start Neovim in the project folder. The first time it asks about `.nvim.lua`;
read it and choose to allow it. If you would rather keep the setup in your own
config, copy what is in that file and leave `exrc` off.

For colors, `:TSInstall luau`. For formatting, StyLua (`:MasonInstall stylua`)
reads `stylua.toml` by itself.

## Good to know

- Without the folder open in Renge Engine, `sourcemap.json` goes stale when you
  add or move a script. `renge-engine --sourcemap my-game my-game/sourcemap.json`
  writes it once.
- What you save during Play is applied when Play stops.
- luau-lsp runs with Luau's new type solver, which Vide's types need.
- [Classes](CLASSES.md) need `"--flag:DebugLuauUserDefinedClasses=true"` in `cmd`
  in `.nvim.lua`. A folder exported before 2026-12-25 doesn't have that line: add it
  after the `LuauSolverV2` one.
- `types/engine.d.luau` describes the API Renge Engine's is based on. A few
  things in it are not in the engine yet ([ENGINE-GAPS.md](ENGINE-GAPS.md)).
