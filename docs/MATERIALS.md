# Material textures

## How it works in this engine

Every textured `Enum.Material` has pictures of our own, and so do 37 ready-made
MaterialVariants (named in [CUSTOM-ASSETS.md](CUSTOM-ASSETS.md)). They are
photos from [ambientCG](https://ambientcg.com) and
[Poly Haven](https://polyhaven.com), found through
[3dassets.one](https://3dassets.one). Both give them away under
[CC0](https://creativecommons.org/publicdomain/zero/1.0/): free for any use, also
in games you sell, without naming anyone. `materials/sources.txt` says where
each comes from. Circuit board is the one without: nobody offers a free photo of
one that repeats, so the engine still paints it.

- **What there is.** A folder in `materials/` for each, which comes with the
  engine and with exported games (about 70 MB):
  - `color.jpg`. The standard materials are nearly gray, so that a part's Color
    decides; the ready-made ones keep the colors of the photo.
  - `normal.jpg`, OpenGL style (green points up).
  - `mask.jpg`: roughness in red, metalness in green, height in blue.
  - `mix.jpg`: in red how much of the part's Color it takes on (rust and mortar
    keep their own), in green the glow, in blue the ambient occlusion. Where a
    photo came without occlusion, the converter works it out from the height.
- **What shows.** Parts use all of them. The height gives joints and dents real
  depth: the view follows it into the picture (parallax), as deep as `relief`
  says in `base.rs` and `extra.rs`, on Shading detail High and up to
  `mech.rs` `RELIEF_FADE_DEPTH` studs away. The outline of a part stays
  straight. The occlusion keeps sky and ambient light out of the dents. This is
  the same in Soft and Realistic lighting. Medium shows all but the depth and
  reflections, Low (where automatic quality starts) only the color. Terrain
  uses the height where two materials meet, and doesn't draw the occlusion.
- **When.** Read the first time something in view needs a material, on the two
  threads that also load texture packs (`crates/renge-render/src/matpack.rs`).
  Until then it is drawn in the material's average color, and the pictures have
  exactly that average, so nothing jumps in brightness.
- **How big.** 1024 pixels a side, 512 on a small graphics card or a computer
  that is known to be slow (`builtin_packs::layer_size`).
- **Changing one.** Put your own `.jpg` files of the same names in its folder.
  To make them from a download, name it in `materials/sources.txt`, put its maps
  in a folder and run the converter, then copy the average it prints to
  `crates/renge-materials/src/base.rs` or `extra.rs`:

  ```sh
  cargo run --release -p renge-materials --example convert -- DOWNLOADS materials [KEYS…]
  ```

- **Where the photos are missing**,
  `crates/renge-materials` paints a stand-in from noise and layouts of bricks,
  boards, stones and threads. They tile, and come out bit for bit the same
  everywhere. They are kept in `materials-<version>` in the cache folder, a few
  MB each, with a checksum. Raise `VERSION` in
  `crates/renge-materials/src/lib.rs` after changing how any of them looks.
- **Names.** `crates/renge-core/src/builtin_materials.rs` gives each a pack
  number (bit 58) and an address such as
  `rbxasset://materials/gold/normal.png`. An address is good wherever a picture
  is, and is all a MaterialVariant saves. The last part is `color`, `normal`,
  `roughness`, `metalness`, `height`, `glow` or `occlusion`.
- **Variants by name.** A part whose MaterialVariant names a ready-made one with
  the right Material gets it, also without such a MaterialVariant in the place.
  One in the place wins. `Materials.BrickName` and the like work the same.
- **Terrain** draws with them too (`crates/renge-core/src/terrain_own.rs`), in
  the colors of `Terrain.MaterialColors`. Grass has earth on its steep sides.
- `RENGE_MATPACKS=0` draws the flat colors of the tables below.

To look at the painted ones without the engine:

```sh
cargo run --release -p renge-materials --example sheet -- OUT_FOLDER [SIZE] [KEYS…]
```

`examples/materials.renge` has every one of them on a block and a ball.

## Older parts, and packs from elsewhere

The studs, welds, inlets and universal surfaces of older parts are the engine's
own drawings too (`crates/renge-render/src/studs.rs`).

A MaterialVariant or SurfaceAppearance in an older place can name a **texture
pack** by number: a small XML file that lists a color, normal, roughness,
metalness, glow and height picture. The engine draws it where the pack is already in
the cache or comes with the place, and falls back to its own material otherwise; the standalone app never
downloads one. `matpack.rs` reads them with the same loader as our own pictures:

- A missing picture, or one of 4 × 4 pixels, counts as not there.
- `<tiling>` says how the picture is laid out (0 to 2), not how often it repeats. How
  often comes from the material's scale.
- Packs never change, so once cached they stay.

## Judging a change

Look at `examples/materials.renge` and view 3 of [checks/renderer](../checks/renderer/README.md)
before and after: metal, concrete, wood, plastic and glass have to be easy to tell apart, close up and
from across a room, without shimmer. Dents have to look like dents: lit from
above, their upper edge is dark.
