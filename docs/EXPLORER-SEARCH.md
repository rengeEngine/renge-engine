# Desktop Explorer search

`is:BasePart Anchored=true` matches anchored parts across subclasses. `Workspace.** tag:"Light Source"` scopes tagged descendants to Workspace. Quote names containing spaces. A bare word matches the instance name. Use `ClassName=Part` for a property comparison or `is:Part` for class inheritance.

## How it behaves

- Pressing Return keeps the search in the history: ten entries for each place, the newest first, saved on this computer.
- An empty field offers the filters. While you type, it suggests classes, tags and properties; the arrow keys choose.
- The buttons beside it show how many match, go to the one before or after, select all and search again. The search also runs again whenever the place changes.
- Whatever contains a match stays visible.
- Inserting something whose name is taken adds the next free number, if that is switched on in the settings beside the field.

Tests in the Explorer modules cover the documented query examples, incomplete input, visible ancestors, suggestions and history. The new instance tests cover sibling naming and undo/redo.
