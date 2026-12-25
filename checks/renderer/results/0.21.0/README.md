# 0.21.0, light that bounces

Walls, floors and glowing parts now light what is around them, in their own color. Before, whatever no lamp reached
was black, or got the same even light everywhere.

Two grids of cells follow the camera (2 and 4 studs a cell). A few hundred cells a frame send out rays through a
simplified copy of the level, in a compute shader, and every surface reads the light from there. It needs no ray tracing
hardware. Every preset has it, so all of them show the same room; Ultra settles sooner after a change. "Bounced light" in the
graphics settings turns it off.

`inside.jpg` and `glass-and-fast.jpg` are 0.20.0 (left) and 0.21.0 on High at 2940 × 1912, `low.jpg` is the same on Low.

## What to see

- Ceilings, niches and the backs of things can be read, and are darker the further the light had to go. The red wall tints
  the ceiling beside it.
- A flashlight lights the whole room a little, not only its spot.
- Low, Medium, High and Ultra have about the same brightness and colors.
- Outside barely changes: the sky already lit most of it.

## What falls short

- Low draws no shadows from lamps, so its hall is still brighter under the balconies than High's.
- Metal on Low and Medium is as flat as before: that is reflections, the next step.
- On High a sealed dark room next to a bright one gets a very faint glow within half a minute (7 of 255). It was there in
  0.20.0, comes from the environment reflections and isn't there on Medium.
- With the camera at 80 studs a second, walls that just came into the grid can have faint patches for a moment.
- A lamp that goes on lights the walls around it at once, and the rest settles in about a second. When it goes off the
  room is dark in half a second to a second. A door that closes takes about a second in a gray room, and several in a
  nearly white, very bright one.
- Small bright things can leave a faint tint of their color on a big plain ceiling.
- Characters and loose parts under 8 studs don't stop the bounced light.

## Checked

- Sealed rooms with a lamp next door: walls 1, 0.5 and 0.1 studs thick, moved and turned against the grid. On Medium they
  stay at 0 for a minute. By day, a sealed room stays dark too.
- Turned off, the picture is that of 0.20.0, to within the difference between two runs of 0.20.0.
- Frames right after each other in views 5 and 6, on Medium: as steady as 0.20.0, though a lamp spins in one of them.
- Glass, water, terrain, characters, custom shaders and signs, on every preset.

## Times

MacBook with an M4, 2940 × 1912, 4 seconds each, the two in turns, drawn without a window. Frames a second
(average / slowest 1%), then the graphics chip's ms a frame:

| Scene | Setting | 0.20.0 | 0.21.0 | Tracing alone |
|---|---|---|---|---|
| Dark room | Low | 306 / 219, 1.9 ms | 314 / 257, 2.2 ms | 0.1 ms |
| Dark room | Medium | 143 / 111, 5.8 ms | 126 / 100, 6.3 ms | 0.1 ms |
| Dark room | High | 98 / 80, 8.3 ms | 96 / 80, 8.6 ms | 0.1 ms |
| Dark room | Ultra | 88 / 75, 9.6 ms | 87 / 73, 9.8 ms | 0.2 ms |
| Outside | Low | 246 / 216, 2.6 ms | 255 / 223, 2.8 ms | 0.3 ms |
| Outside | Medium | 108 / 99, 7.8 ms | 102 / 92, 8.4 ms | 0.2 ms |
| Outside | High | 82 / 73, 10.3 ms | 78 / 71, 10.8 ms | 0.5 ms |
| Outside | Ultra | 75 / 68, 11.5 ms | 71 / 64, 12.0 ms | 0.6 ms |
| Fast things | Low | 309 / 254, 2.0 ms | 292 / 226, 2.3 ms | 0.2 ms |
| Fast things | Medium | 107 / 97, 7.6 ms | 100 / 83, 8.2 ms | 0.4 ms |
| Fast things | High | 66 / 58, 11.5 ms | 68 / 62, 11.8 ms | 0.5 ms |
| Fast things | Ultra | 68 / 64, 12.0 ms | 60 / 53, 13.6 ms | 0.8 ms |
| Fast camera | Low | 228 / 174, 2.9 ms | 204 / 152, 3.5 ms | 0.2 ms |
| Fast camera | Medium | 90 / 62, 9.3 ms | 81 / 62, 10.8 ms | 0.5 ms |
| Fast camera | High | 67 / 48, 12.4 ms | 61 / 43, 13.5 ms | 0.6 ms |
| Fast camera | Ultra | 61 / 46, 14.0 ms | 54 / 42, 15.8 ms | 0.9 ms |

The Mac was warm by the time High and Ultra ran, which slows both versions alike. Cool, on a build that traces as much, High did
81 (fast things), 75 (fast camera) and 98 (dark room), Ultra 68, 69 and, outside, 76.

Targets are 120, 90, 75 and 60. Medium misses its own with the fast camera (81 to 89; 0.20.0 did 90
to 96). On the warm Mac High misses with fast things (68, 0.20.0: 66) and the fast camera (61, 0.20.0: 67), and Ultra with
the fast camera (54, 0.20.0: 61); cool, both reach theirs.

Tracing stops once the light has settled; what is left is the look-up on each surface, 0.1 to 0.6 ms. Turned off there is
no pass and no memory; on it takes about 80 MB.

## Not tested

Windows and Linux: the shaders were only translated for them (SPIR-V and HLSL), not run. With OpenGL the setting does
nothing.
