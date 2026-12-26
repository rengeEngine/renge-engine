# The renderer's reference scenes

Five places the picture is judged by, all in one file, with cameras that never
move. Take the same pictures and timings before and after a change to the
renderer and compare them. What the picture should look like is in
[docs/RENDERER-PLAN.md](../../docs/RENDERER-PLAN.md).

| View | Scene | What to look for |
|---|---|---|
| 1 | A dark room with one warm lamp | colour from the red and the green wall on the floor and ceiling; dark corners you can still read; no light in the room behind the door; reflections on the wet floor; the table's thin legs on the ground |
| 2 | Outside in the sun | terrain, water, clouds, the trees' shadows, glass, the sign, brightness and haze |
| 3 | Metal and glass | gold, steel, foil, rust, plastic, concrete and glass told apart; a steel sheet that should mirror the room; water, a custom shader and a floating sign |
| 4 | A hall with 52 lamps | shadows from many lamps at once, the wood's shine, the polished desk |
| 5 | Fast things | three runners at 40, 60 and 80 studs a second, a fan, a swinging lamp, a pane of glass, a part a custom shader bends; thin bars that shimmer first |
| 6 | View 4 with the camera rushing through at 80 studs a second | ghosting, flicker, popping |

## Taking them

```sh
renge-engine --build scenes.renge checks/renderer/scenes.project.json

# a picture of view 1, twelve seconds in, as big as a full screen of 2940 x 1912
RENGE_PERF_QUALITY=manual renge-player scenes.renge --play --headless \
  --window 1470x956 --device-scale 2 \
  --luau client checks/renderer/view-1.luau@3 --shots 12 --screenshot 1.png

# frames right after each other
... --luau client checks/renderer/view-5.luau@3 --fixed-dt 0.016667 --shots 12,12.0167,12.0333,12.05 --screenshot 5.png

# times, with the graphics chip's for each pass
RENGE_GPU_TIMING=1 RENGE_PERF_FPS=unlimited RENGE_PERF_QUALITY=manual RENGE_BENCH_WARMUP=8 \
  renge-player scenes.renge --play --headless --window 1470x956 --device-scale 2 \
  --luau client checks/renderer/view-1.luau@2 --bench 1.json --seconds 5
```

`RENGE_PERF_RESOLUTION`, `RENGE_PERF_SSAO` and the others choose the settings; a
preset's values are in `PRESET_VALUES`, `crates/renge-core/src/renge_settings.rs`.
Time one at a time, with nothing else running, and give runs at the same time
settings folders (`HOME`) of their own.

## Movement

`RENGE_MOTION=view` shows how far everything moved since the last frame instead
of the picture: gray stands still, the hue is the way it went.
`RENGE_MOTION=frames:FOLDER,FIRST,COUNT` writes that and the picture of COUNT
frames, from the FIRST drawn on (with `--fixed-dt 0.016667` about 60 a second;
loading counts too). [movement.rs](movement.rs) moves each of them by the data
and compares it with the next.

## Upscaling

A build that shows a still picture well can still smear a moving one, so
compare frames right after each other: views 5 and 6 with
`RENGE_MOTION=frames:FOLDER,640,6` (view 6: `330`), once with
`RENGE_PERF_UPSCALING=off` and once for each of `native`, `quality`,
`balanced` and `performance`. Look at full size at the runners' outlines, the floor where they
just were, the edges of the glass pane, the ball's shadow and thin bars.

## Lamps

[lamps.luau](lamps.luau) puts point lamps 1, 2, 4 and 8 studs from a gray wall, and under them spot lights
at 30, 60, 90 and 120 degrees. The nearer a lamp is, the brighter the spot in its middle has to be, and
every spot light is brightest in the middle and fades to nothing without an edge, on Low too. Start it at 7
seconds and take the picture at 14. For Soft, build the scenes with `"LightingStyle": "Soft"` and
`"Technology": "Voxel"`.

## Reflections

View 1's wet floor has to show the door, the tiles, the table and the brick wall. [reflections.luau](reflections.luau)
swings the camera over it: start it at 6 seconds with `--fixed-dt 0.016667` and take a few frames in a row
(`--shots 12,12.0167,12.0333`). The reflections have to stay where they belong, without stripes, and the lamp has
to be one piece. In view 3 metal shows its surroundings and dull walls don't shine. Compare with
`RENGE_PERF_REFLECTIONS=off`.

Only what is on the screen can be reflected; toward the edges, and for what is hidden, it fades to the blurry
surroundings, as with the setting off.

## Contact shadows

[contact.luau](contact.luau) builds a table with small things on and around it: under a lamp, or outside with
`SUN = true`. Everything has to stand on what it touches: the rod, the table's legs, the can and the plank each have a
shadow that starts right at them. Nothing may darken where nothing is near. Compare with
`RENGE_PERF_CONTACT_SHADOWS=off`, at full screen, and with the camera moving.

They come from the strongest light at each place, and only from what is on the screen.

## Haze

[haze.luau](haze.luau) builds two rooms with haze in them, one with a spot light behind bars and one with windows to
the sun, and a ball of haze with a lamp in it. `VIEW` picks the camera. The beams start at the gaps and end where the light
on the floor is, nothing shows through a wall, and there is no noise or trail when the camera moves. Compare with
`RENGE_PERF_HAZE=off`.

## First-person arms

[arms.luau](arms.luau) holds arms and a gun halfway into a wall, with a glass sight, a sign, a beam and sparks. `FRONT`
turns `DrawInFront` on, `VIEW` 2 steps back into the open. At the wall all of it shows, lit like the room, with no dark
or bright edge around it; in the open it looks as it does without the mark.

## Exposure

[exposure.luau](exposure.luau) builds a dim hall with a doorway into the sun. `ON` is `Lighting.AutoExposure`, `VIEW` picks
the camera. In the hall it gets easier to see, but it stays a dim hall; outside hardly anything changes. `VIEW` 5 walks out
and back: the doorway glares from inside and settles within a second, without flicker or swinging back and forth.
Every preset ends up as bright as the others.

## The film-like curve

[film.luau](film.luau) has balls of eight colours in three rows, each row lit four times as strongly as the one below, and
Neon bars above them. `ON` is `Lighting.FilmCurve`. With it every column keeps one colour up to the top (orange doesn't
turn yellow), the balls still look round, and the lowest row hardly differs from the picture without.

## Bounced light

[leaks.luau](leaks.luau) builds two sealed rooms side by side, high above the scenes, and
looks into one of them; the numbers at its top choose the thickness of the walls, how the
rooms are turned and moved, the time of day, and a lamp next door or a flashlight inside.
Without a light of its own the room has to be black, by day too, wherever it stands and
however thin its walls are. With the flashlight the whole room is lit softly and nothing
may break into tiles as the light swings. View 5's turning lamp shows the same on a big
ceiling; brighten the picture to see it.
