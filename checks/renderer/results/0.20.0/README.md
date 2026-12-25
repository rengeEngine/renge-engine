# 0.20.0, upscaling

The scene can now be drawn with fewer pixels than the screen has, and AMD's FSR 3.1 makes the full picture from it, the
movement data of 0.19.0 and the frames before. High picks how many by the size of the screen (a quarter of the pixels
from 1800 rows on, 35% from 1300, else 44%), Ultra draws 35%. Low and Medium draw as before.

`inside.jpg` and `outside-and-fast.jpg` are 0.19.0 (left) and 0.20.0 on High at 2940 × 1912, a quarter of the pixels drawn.
`close-still.jpg` is the same up close. `close-moving.jpg` is a runner, brightened and enlarged three times: every pixel
drawn, then Quality, Balanced and Performance.

## What to see

- Still pictures have the same colours, brightness and detail; edges are smoother than with 4x anti-aliasing.
- In movement it is less sharp. Outlines of fast things are more jagged, their small shadows smear a little, and a
  floor that was just uncovered is coarser for a frame or two. Quality shows this least.
- Text on signs in the world is a little softer. The GUI is drawn at full size.
- The glow around small bright things is weaker on Performance (about two thirds), the same on Quality.
- A few light dots on the rim of the glass ball.

FSR's own way of telling what was just uncovered left the outline of a runner's leg on the floor, so ours also compares
with the last frame's depth and movement. Glass, water and effects are marked, or they leave trails.

## Times

MacBook with an M4, 2940 × 1912, 4 seconds each, the two in turns with nothing else running, drawn without a window.
Frames a second (average / slowest 1%), then the graphics chip's ms a frame:

| Scene | Setting | 0.19.0 | 0.20.0 | FSR alone |
|---|---|---|---|---|
| Outside | Low | 229 / 189, 3.1 ms | 228 / 189, 3.1 ms | not used |
| Outside | Medium | 93 / 85, 9.3 ms | 92 / 83, 9.5 ms | not used |
| Outside | High | 77 / 68, 11.7 ms | 85 / 78, 10.3 ms | 4.2 ms |
| Outside | Ultra | 78 / 69, 11.6 ms | 73 / 68, 12.2 ms | 4.9 ms |
| Fast things | Low | 274 / 209, 2.2 ms | 275 / 217, 2.2 ms | not used |
| Fast things | Medium | 90 / 82, 9.3 ms | 91 / 84, 9.2 ms | not used |
| Fast things | High | 65 / 62, 13.6 ms | 81 / 77, 10.3 ms | 4.1 ms |
| Fast things | Ultra | 61 / 58, 14.4 ms | 67 / 63, 12.1 ms | 4.6 ms |
| Fast camera | Low | 203 / 141, 3.2 ms | 203 / 147, 3.2 ms | not used |
| Fast camera | Medium | 78 / 60, 11.2 ms | 79 / 61, 11.0 ms | not used |
| Fast camera | High | 60 / 43, 15.1 ms | 78 / 58, 11.0 ms | 4.2 ms |
| Fast camera | Ultra | 53 / 44, 17.0 ms | 60 / 44, 14.3 ms | 5.4 ms |

High was timed last, on a warm Mac; before that it was 81 to 88, 67 to 83 and 63 to 82.

FSR takes about the same time whatever is in the scene. On Low and Medium that is more than it saves, so they leave it
out; turned off, it has no pass and no memory. The more each pixel costs, the more it will save.

## Not tested

Windows and Linux: the shaders were only translated for them (SPIR-V and HLSL), not run. With OpenGL the setting does
nothing and every pixel is drawn.
