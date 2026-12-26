# Haze and light beams

A **Haze** fills an area with air that shows the light in it: lamps glow, spot
lights and the sun make beams, and what stands in the way cuts its shadow out
of them.

## Adding it

Press **+** (Add) and choose **Haze**, or right-click in the Scene panel:
**Insert > Haze**. It is under **Model > Haze** too.

| Choice | What you get |
|---|---|
| Haze area | An invisible part, "Haze area", with a Haze in it. Move, size and turn it like any part; nothing bumps into it |
| Fill the part | A Haze in the parts you selected |
| Everywhere | A Haze in Lighting: the whole place |

The area has the shape of its part: a box, a ball or a cylinder. Other shapes
(wedges, meshes) count as their box. In the editor an invisible area shows as
a thin blue outline. Click the **outline** to select it; a click inside goes to
what stands in the haze.

## Settings

Select the area: **Light**, **Medium**, **Heavy** and a slider at the top of the
Inspector set how thick its haze is. The rest is on the Haze inside the part.

| Property | |
|---|---|
| Density | How thick it is, 0 to 1. Light is 0.15, a veil; Medium 0.3; Heavy 0.6, where you see some 10 to 20 studs. At 1 you see a few |
| Clumps | How uneven it is, 0 to 1: at 0 the same everywhere, at 1 thick billows with clear air between them |
| Drift | How fast the clumps drift, in studs a second |
| LightBeams | How strongly lamps and the sun show in it, 0 to 10. At 0 it is only a veil |
| Color | What the haze itself looks like. Light keeps its own colour in it |
| Fade | Over how many studs it thins out at its edges. 0 is a hard edge |
| Enabled | On or off |

For clear beams: a dark room, a lamp with **Shadows** on, and something with
gaps in front of it (bars, a grate, a window). Let the area reach a little into
the floor and walls, or the beams fade out before they get there.

Haze takes light away too: a beam gets weaker the further it goes through heavy
haze, and thick clumps shade what is behind them.

Areas that overlap add up. Scripts can change all of it while the game runs:

```lua
local haze = Instance.new("Haze")
haze.Density = 0.4
haze.Parent = workspace.Hall.Air -- a part
```

## Speed and limits

- A place without a Haze costs nothing. With one, a hall full of it takes at
  full screen on an M4 about 0.5 ms a frame on Low, 0.8 on Medium, 3 on High and
  6 on Ultra.
- Players choose Ultra, High, Medium, Low or Off under Haze and light beams in the graphics
  settings. Don't hide anything the game depends on in it.
- The 32 areas nearest the camera are drawn, up to 300 studs away. What is
  further off has the haze up to there.
- On Low graphics, and with Soft lighting, a lamp's beams are blurrier: they
  come from a coarse grid.
- Particles, Beams and signs in the world are drawn without the haze in front of
  them. So are the pictures in ViewportFrames.
- Not on OpenGL or graphics chips without compute shaders: there it isn't drawn.
