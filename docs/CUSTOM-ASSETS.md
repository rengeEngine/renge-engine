# Your own materials, meshes, animations, pictures and sounds

Nothing here needs an account. What you import is stored inside the
place or model file when you save, works in Play, and is sent to friends who
join you over Steam.

## The Assets panel

**Assets** (View tab) shows the files your game is made of. They lie in a
folder beside the place, `<place> assets`, or `assets` in a project folder. The
panel makes it for you with `models`, `animations`, `materials`, `pictures` and
`sounds` in it; make others as you like.

- **Drop files** on the panel, or put them in the folder yourself. They show
  up in about a second.
- **Drag** a file into the scene, onto a part or onto a row of the Scene panel.
  Double-click does the same with a model, and plays a sound.
- **Save a file again** in Blender or a paint program and everything the game
  made of it follows, with its import settings. Models keep their place and
  whatever you changed on them, and grow or shrink as the file did. It is one
  undo step.
- **Pick a file** to turn a model round, watch an animation on the player and
  hear a sound. Below are its import settings: a model's size, a material's
  studs per tile, and whether an animation repeats, what it plays over, what is
  cut off its ends and whether it leaves the legs alone.
- **A file with many animations** lists them when you pick it: **Add This One**
  puts the one you are watching into the game.
- A green dot marks what the game uses. **Not used** shows the rest;
  **Select** picks out everything that uses a file.
- Rename and move files in the panel (drag them onto a folder), and the engine
  still knows them. Moved elsewhere, a file is known again by its content.
- Deleted files go to the trash. The place keeps its own copy of what it uses,
  so it plays without the folder, and exported games don't need it.

What is known of each file is kept in `.renge-assets.json` in the folder.
Keep it with the files, in version control as well.

The pictures of a material go into `materials` together: `Brick_Color.png`,
`Brick_Normal.png` and so on show as one material, Brick.

## Meshes

**File > Import** (or Import on the Home tab) takes `.fbx`, `.obj`, `.gltf`,
`.glb`, `.mesh` and `.zip`. Meshes become MeshParts, with their textures and
bones. **Import Model** also takes pictures (they become Decals or
ImageLabels), sounds and `.rengem` / `.rengemx` files.

## Materials

**File > New Material from Pictures** makes a MaterialVariant from a color
picture and, if you have them, normal, roughness and metalness pictures. Pick
one of a set such as `bricks_color.png`, `bricks_normal.png` and
`bricks_roughness.png`, and the rest are filled in by name. Normal maps are
OpenGL style (green points up).

Selected parts can get the material right away. For others, set the part's
Material to the one it is based on and its MaterialVariant to its name.

### Ready-made ones

There are 37 more materials to pick from. **Material** on the Home tab shows
them all, with a search box; **Extra** shows only these. One click puts one on
the selected parts and adds it to Materials, where you can change it.

A script only needs the two names, and nothing has to be in the place:

```lua
local part = world.Part
part.Material = Enum.Material.Metal
part.MaterialVariant = "Gold"
part.Color = Color3.new(1, 1, 1)
```

A part's Color tints its material, so use white to see it as it is. If the
place has a MaterialVariant of the same name and Material, that one is used.

| Material | MaterialVariant |
|---|---|
| Brick | Red bricks, White bricks, Mossy bricks |
| Cobblestone | Castle wall, Grassy cobblestone |
| Rock | Wet stone |
| Pebble | Gravel |
| Ground | Cracked earth, Forest floor |
| Grass | Stylized grass |
| Snow | Trampled snow |
| CrackedLava | Lava |
| WoodPlanks | Herringbone wood, Painted wood, Weathered planks |
| RoofShingles | Wooden shingles |
| Wood | Bark, Bamboo, Woven basket |
| CorrodedMetal | Rusty metal |
| Metal | Brushed steel, Gold, Old copper, Corrugated iron, Carbon fiber, Hazard stripes, Sci-fi panels, Circuit board |
| CeramicTiles | Hexagon tiles, Bathroom tiles, Crackled ceramic |
| Marble | Checkered marble, Terrazzo |
| Plaster | Stucco |
| Leather | Quilted leather |
| Fabric | Denim, Knitted wool |

The pictures come with the engine and with exported games, so they add nothing to the
place file and are never sent. They can be used on their own as well, on a
Decal or in your own MaterialVariant: `rbxasset://materials/old-copper/color.png`
(the name in small letters with dashes, then `color`, `normal`, `roughness`,
`metalness`, `height`, `glow` or `occlusion`).

## Animations

**File > Import Animation** takes `.fbx`, `.glb`, `.gltf`, `.rengem` and
`.rengemx`. Each clip becomes an Animation in `SharedAssets.Animations`:

```lua
local animator = character.Humanoid.Animator
animator:LoadAnimation(game.SharedAssets.Animations.Wave):Play()
```

- A human skeleton with the usual bone names (Mixamo, Blender's Rigify,
  Unreal and the like) is fitted to the player, fingers and all, whatever
  pose it rests in. Travel across the ground is left out: the character walks
  by itself.
- Any other skeleton keeps its own bones, for the model you imported with it.
- Importing a clip of the same name again replaces it everywhere it is used.
- An `.fbx` file's first animation is read; `.glb` and `.gltf` give all of
  theirs.

How to give players an animation, and the ones that come with the engine:
[ANIMATION.md](ANIMATION.md).

In the Animation Editor, **Save to Place** does the same with a clip you made.

## How it works

`crates/renge-core/src/custom_assets.rs` and `asset_import.rs` name a file
by its hash: `renge://import/<blake3>/<name>`. Local saves carry the
bytes. In a Steam session, whoever sends a change that uses a file announces it
first, the other side waits for it as for a slow download, and the pieces
follow while the link is quiet (`crates/renge-player/src/asset_share.rs`).
The receiver checks the hash. Limits are in `mech.rs` (`SHARED_ASSET_*`).

A Play guest only gets files its own copy of the place uses, not what is only
in ServerAssets. A clip or picture a script names by a string that is nowhere
in a property is not sent.

These addresses mean nothing to other engines.
