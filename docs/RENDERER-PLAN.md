# Plan: a better looking and faster renderer

For Mac, Windows and Linux only. It builds on the renderer there is now. Steps 1 to 3 are done.

## Where it stands

Killswitch, the Foundry map, full screen on a MacBook with an M4 (2940 × 1912), the same five seconds each time:

| Setting | Frames a second | Graphics chip, ms a frame |
|---|---|---|
| Ultra before 0.17 (150% resolution) | 35 to 38 | 26 to 27 |
| Ultra from 0.17 (100%) | 69 to 78 | 12.5 to 13 |
| 100%, FXAA instead of MSAA | 85 | 10.3 |

Where the 12.5 ms go:

| Part | ms |
|---|---|
| Surfaces and their light | 4.7 |
| Shading in corners (SSAO) | 3.2 |
| Depth copies for glass and water | 1.9 |
| Bloom | 0.7 |
| Sun shadows | 0.7 |
| Final picture | 0.2 |
| Not timed on its own | about 1 |

The processor needs 0.3 ms a frame, for 24 draw calls. So the number of objects isn't what costs time in this game: **the number of pixels is**. Techniques for huge object counts would gain nothing here.

What is missing in the picture:

- Glowing lamps light nothing around them, and light doesn't bounce off walls. Rooms look flat.
- Metal and wet floors reflect only a blurry sky, not the room.
- Most lamps cast no shadow, so things seem to float.
- A simple brightness curve.

## The look

On the highest settings: the lighting of a modern UE5 game. Grounded, cinematic, believable, and still sharp and readable in a fast game. The maps are simple blocks, so light, materials and air carry the picture.

- **Light:** lamps and glowing parts light the room. Colour bounces softly off walls. Dark corners are dark but never flat black. No light leaks through walls.
- **Reflections:** metal, glass and wet floors reflect the actual room, sharp on smooth surfaces and blurry on rough ones.
- **Shadows:** sharp where things touch, softer further away. Nothing floats.
- **Materials:** metal, concrete, plastic and glass are easy to tell apart, with visible depth up close.
- **Air:** subtle haze and light beams that don't wash the picture out.
- **Camera:** natural exposure, highlights that keep their colour, bloom only on really bright things.
- **Steady:** clean edges, no shimmer, crawling noise, ghosting or popping.
- **Not wanted:** heavy bloom, everything shiny, thick fog, crushed blacks, blur that hides detail. Motion blur, film grain and lens effects are off unless someone turns them on.

## Settings

Targets are for an M4 at full screen (2940 × 1912).

| Preset | What it draws | Frames a second | ms a frame |
|---|---|---|---|
| Low | clean and simple: sun shadows, basic light, 75% resolution | 120 | 8.3 |
| Medium | and cheap bounced light | 60 | 16.7 |
| High | and reflections, contact shadows, sharper lamp shadows, finer haze; draws 44% of the pixels (FSR Quality) | 30 | 33.3 |
| Ultra | the best picture: every pixel drawn, everything at its finest; surface depth to come | 5 | 200 |
| Extreme (new) | native resolution, more rays and bounces, more lamp shadows, sharper reflections | no target; for powerful cards | |

- High and Ultra spend what their targets leave on the picture. The hall of view 4, the heaviest scene, runs at 67 frames a second on Medium, 35 on High and 18 on Ultra; filled with haze at 62, 33 and 17.
- The Automatic quality still aims for 60.
- Low has to be playable on older integrated graphics.
- An effect that is off costs nothing: no pass, no memory.
- Every preset shows the same scene with similar brightness and colours. Low must not show more in the dark than Ultra does.
- Every effect has a setting of its own; presets only choose values.
- An optional resolution that adapts by itself holds the frame rate.
- Ray tracing hardware may add something on Extreme and is never required.

## Order

After each step: before and after pictures and timings, and a stop until they are approved.

1. **Measure** (done). Every preset, in the fixed scenes of [checks/renderer](../checks/renderer/README.md).
2. **Movement** (done in 0.19). Everything that moves tells how far it moved since the last frame, characters and custom shaders included. Nothing uses it yet, so it is off and costs nothing until step 3. Clear glass, particles, beams, ForceFields and floating signs have the movement of what is behind them; step 3 has to treat those on their own.
3. **Fewer pixels, same sharpness** (done in 0.20). AMD's FSR 3.1, which runs on every card, chosen over MetalFX and one of our own. High uses it at Quality, and Ultra draws every pixel and only has it smooth the edges; [the results](../checks/renderer/results/0.20.0/README.md) have the pictures and times. On an M4 at full screen it takes 4.4 ms whatever the scene, which is more than it saves on Low and Medium today, so those draw as before. The more the next steps make each pixel cost, the more it saves. DLSS (NVIDIA cards only) isn't in: its licence and testing are still open.
4. **Light that bounces** (done in 0.21). Two grids of cells around the camera store the light arriving there. A few hundred are updated each frame by tracing rays through a simplified copy of the level in a compute shader, which needs no ray tracing hardware. Every preset has it, so that all show the same room; they differ in how soon a change has settled. [The results](../checks/renderer/results/0.21.0/README.md) have the pictures and times.
5. **Reflections** (first part built). Shiny surfaces follow a ray through the last frame's picture; where it leaves the picture, the environment map stands in as before. On in High and Ultra, which take more and shorter steps along the ray, with a setting of its own. With the setting on Normal it adds 0.3 to 0.9 ms on an M4 at full screen: view 1 went from 84 to 80 frames a second, view 3 from 85 to 78, and view 4 from 73 to 67. Still open: the light points for what is off the screen, and terrain and water, which don't trace rays yet.
6. **Shadows from lamps.** A budget of shadow maps, redrawn only when something in them moved, and small shadows where things touch. The small shadows are built: each surface looks a short way toward the light that is strongest there, through the last frame's distances. On in High and Ultra, with a setting of its own. On an M4 at full screen they add about 0.9 ms: on High view 4 went from 75 to 70 frames a second. Medium has none: it doesn't keep the last frame, and its lamps are lit another way.
7. **Air and camera.** Haze, light beams, exposure that adapts, a film-like brightness curve. Haze and light beams are built ([HAZE.md](HAZE.md)): a coarse grid in front of the camera holds the light in the air, lamps and sun with their shadows, drifting noise makes it uneven, thick places dim the light behind them, and each cell keeps most of what it had the frame before. It is where a place has a Haze object, and costs nothing elsewhere. Every preset has it, each with finer cells than the one below. On an M4 at full screen the hall of view 4 filled with it takes 0.5 ms longer on Low, 0.8 on Medium, 3 on High and 6 on Ultra. Exposure that adapts is built ([EXPOSURE.md](EXPOSURE.md)): a switch on Lighting, off unless a place turns it on, the same on every preset. The curve is built ([FILM-CURVE.md](FILM-CURVE.md)), a switch on Lighting too. Still open: particles and signs in the haze.
8. **Surface depth.** The height maps the materials already have become visible relief.

## When a step is done

- The tests pass, and custom shaders, glass, water, terrain, characters and signs in the world still work on every preset.
- The same pictures are taken again, looked at and compared with "The look", saying what falls short.
- Fast movement is checked over several frames in a row for ghosting and flicker.
- The graphics chip is timed on every preset. If one misses its target, the effect gets cheaper before the next step starts.
- What couldn't be tested is listed (Windows, NVIDIA).
- An effect that doesn't clearly improve the picture isn't kept.

## What "like Unreal" can and can't mean

- Within reach: the kind of light, reflections, shadows and haze that make Unreal games look the way they do.
- Not in this plan: Nanite (film models with millions of triangles), full hardware ray tracing, Unreal's character tools.
- Half of how an Unreal game looks is its models and textures. Better light helps a map built from plain blocks a lot, but it stays a map built from blocks.
