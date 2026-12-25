# The editor's window

How the editor is laid out and behaves, and where that is in the code. It is judged by
how easy it is to use ([CORRECT.md](CORRECT.md)), not by how close it is to any other editor.

## Rules

- A new person can find it: one place for each thing, named by what it does.
- A button says what it does when the mouse rests on it. One that can't work right now
  is gray, and its tip says why.
- Whatever changes the place is one step for Undo, also a drag or a slider.
- Nothing blocks the editor while it loads, imports or exports.
- Names and icons are ours: icons are Tabler's (MIT, `CREDITS.md`).
- Every command is in the menu, in "Search Commands…" (F1), and can be given a shortcut.

## Layouts

`View > Editor Layout` switches between two, `src/editor_layout.rs`:

- **Floating tools:** the Scene on the left, the Inspector on the right, Assets and Output
  along the bottom, the tools over the 3D view.
- **Side strip:** icons on the left that switch one panel, the tools in the top bar.

Both have one slim top bar. Everything else is on the shelf behind its "All tools"
button. That shelf is the older ribbon, which scripted runs (`--self-test`) still use as the whole
top of the window; `RENGE_EDITOR_LAYOUT` picks a layout for those.

In the code the Scene is `explorer`, the Inspector is `properties`, and the files that
draw the menus and the ribbon are `studio_*.rs`. Those names are only history.

## Panels

Every panel is a tab that can be dragged, docked on any side, or popped out into a window
of its own with the button beside its ×. The Window menu lists them. Where each one opens the first
time is `PLACEMENTS` in `src/panels.rs`; after that it goes back to where it was. Layout
and window places are kept between sessions, one set for each layout. `Window > Reset Layout`
starts over.

## Moving around and selecting

| To | Do this |
|---|---|
| Look around | hold the right mouse button |
| Fly | W A S D, with Q and E for down and up as the camera sees it; Shift is slower |
| Go to what is selected | F |
| Select several | Ctrl (⌘ on a Mac) or Shift and click, or drag a box from an empty spot |
| Move a part over surfaces | drag it with Select or Move |

These work wherever the mouse is, unless something is being typed.

## Scene

Search takes a name, or `is:BasePart`, `tag:"Light Source"`, `Anchored=true`
([EXPLORER-SEARCH.md](EXPLORER-SEARCH.md)). Rows can be dragged into, above and below others,
several at once. The + on a row inserts into it, most likely classes first. Ctrl+Shift+V pastes into the selection.

## Inspector

Properties are in groups; Ctrl+Shift+P goes to the filter. Vectors and frames
fold open into their numbers. Colors have a palette and a dialog, numbers with a
range a slider. All of them show the change in the 3D view at once. Tags and Attributes are
at the end, with a + of their own.

## Output

Lines from the server have a green bar, from a client a blue one. Warnings and errors
have their own colors, and clicking an error goes to its line. The ⋯ menu adds times and sources.

## Docs

Help > Docs has every class, member and enum, and the guides from this folder. Types in it are
links; back and forward are there, and on the mouse's side buttons. Ctrl-click (⌘ on a Mac) or
F12 on an engine name in a script opens its page, and so does Help on a row of the Scene.

The pages come from `api-dump.json`; the short explanations are lines in
`src/doc_viewer/notes.txt`, and the guides are listed in `src/doc_viewer.rs`. For a picture:
`--action docs:Part.Touched@3`.

## Testing a game

Play (F5) starts as a player, Test Here at the camera, Run (F8) without a player. Server and Clients
(F7) starts one server and up to 8 players on this computer, and Device Simulator shows
the game on another computer's screen. Shift+F5 stops.

## Not there yet

- Pausing a test.
- A menu of their own for services in the Scene; they get the one for parts.
- Classes without an icon of their own share their family's.
- Network and slow-computer simulation in the Device Simulator: shown, but gray.

## Checking a change

```sh
RENGE_UI_SHOTS=layouts renge-engine place.renge --ui-shots DIR # both layouts, their menus and buttons
RENGE_UI_SHOTS=editors renge-engine place.renge --ui-shots DIR # the color and number editors
renge-engine --self-test out.json # clicks through the editor
```

Look at the pictures, and compare them with the ones from before your change.
