# Exposure that adapts

Eyes get used to the dark, and are dazzled for a moment when they come out
into the sun. With `AutoExposure` the picture does the same: a dim hallway gets
easier to see in, a glaring desert a little darker, and walking from one into
the other takes a moment.

It is off in every place until you turn it on.

## Turning it on

In the editor, choose **Lighting** in the **Scene** list. In the Inspector, under
**Exposure**, tick **AutoExposure**. The view shows it at once, and it is saved with
the place. From a script:

```lua
local Lighting = game:GetService("Lighting")

Lighting.AutoExposure = true
```

| Property | Default | What it does |
|---|---|---|
| `AutoExposure` | off | The switch |
| `AutoExposureStrength` | 0.6 | How far it goes, 0 to 1. At 1 a cave ends up nearly as bright as a beach; at 0.3 you hardly notice it |
| `AutoExposureSpeed` | 1 | How fast. 2 is twice as fast, 0 holds the brightness where it is |

`ExposureCompensation` works on top of it: set it to 0.5 to have everything
a little brighter, whatever the camera looks at.

## Good to know

- An ordinary place in daylight looks the same with it and without. It is the dark
  and the very bright places that change.
- Dark stays dark. It brightens or darkens at most four times, and something with no light at all stays black.
- For a horror game or a stealth game, where the dark is the point, use a
  low strength or leave it off.
- Getting used to the dark takes longer than getting used to the light. When the camera jumps, as after a respawn or in
  a cutscene, the new place has the right brightness at once.
- Buttons, menus and ViewportFrames keep their brightness. Signs in the world change with it.
- Players can't turn it off, and it is the same on every graphics preset, so nobody sees more in the dark than others.
- The script can change it at any time, for example for one room:

```lua
-- In a LocalScript: hold the brightness during a cutscene.
Lighting.AutoExposureSpeed = 0
playCutscene()
Lighting.AutoExposureSpeed = 1
```

## How it works

After each frame the graphics chip makes a picture of 64 by 36 tiles of how
bright the scene is, before bloom and the brightness curve. The processor reads it a
frame or two later, leaves out the darkest third and the brightest twentieth,
counts the middle of the screen most, and moves the exposure toward what suits it.
Off, none of this exists. The code is `crates/renge-render/src/exposure.rs`, the
numbers are the `EXPOSURE_` ones in `crates/renge-core/src/mech.rs`, and
`checks/renderer/exposure.luau` is a place to try it in.
