# 0.19.0, movement

Every pixel can now tell how far its surface moved since the last frame. Nothing uses it yet, so the picture is the
same as in 0.18.1: two runs of 0.18.1 differ from each other as much as 0.18.1 and 0.19.0 do.

`outside.jpg`, `fast.jpg` and `fast-camera.jpg` have the picture and its movement on High, with the camera moving: gray
stands still, the colour is the way it went. `every-setting.jpg` is the fast scene on Low, Medium, High and Ultra.

## Does it fit?

Each frame was moved by the data and compared with the next one ([movement.rs](../../movement.rs), High, a moving
camera, 1/60 s apart). How far colours are off on average, of 255:

| Scene | Nothing moved | Moved by the data |
|---|---|---|
| Dark room | 6.75 | 0.46 |
| Outside | 2.82 | 0.37 |
| Metal and glass | 6.98 | 0.35 |
| Many lamps | 2.68 | 0.30 |
| Fast things | 1.37 | 0.41 |
| Fast camera | 23.41 | 1.04 |

The other settings, in the two hardest scenes (nothing moved, then moved by the data): Fast things, Low 0.43 and 0.14,
Medium 0.53 and 0.23, Ultra 0.45 and 0.25; Fast camera, Low 22.6 and 0.34, Medium 22.5 and 0.83, Ultra 23.8 and 1.10.

`check.jpg` shows where: gray fits, blue wasn't to be seen in the frame before, red doesn't fit. What is red are
reflections, lamps' glow, shadows and the edges of the clear pane, which don't move with the surface behind them.

## Times

MacBook with an M4, 2940 × 1912, 4 seconds each, the three in turns with nothing else running, drawn without a window.
The Mac was warm, so all three are slower here than in the 0.18.1 table. Frames a second (average / slowest 1%),
then the graphics chip's ms a frame:

| Scene | Setting | 0.18.1 | 0.19.0, off | 0.19.0, on | the pass alone |
|---|---|---|---|---|---|
| Outside | Low | 244 / 206, 2.7 ms | 248 / 204, 2.6 ms | 240 / 217, 2.8 ms | 0.12 ms |
| Outside | Medium | 98 / 90, 8.9 ms | 90 / 78, 9.6 ms | 85 / 77, 10.1 ms | 0.29 ms |
| Outside | High | 69 / 59, 13.1 ms | 69 / 58, 13.0 ms | 66 / 57, 13.5 ms | 0.41 ms |
| Outside | Ultra | 71 / 60, 12.6 ms | 71 / 61, 12.6 ms | 67 / 58, 13.3 ms | 0.41 ms |
| Fast things | Low | 287 / 228, 2.1 ms | 312 / 266, 2.0 ms | 291 / 247, 2.2 ms | 0.12 ms |
| Fast things | Medium | 89 / 81, 9.4 ms | 88 / 79, 9.4 ms | 82 / 75, 10.0 ms | 0.31 ms |
| Fast things | High | 57 / 55, 15.5 ms | 57 / 54, 15.3 ms | 55 / 52, 15.8 ms | 0.49 ms |
| Fast things | Ultra | 58 / 55, 15.1 ms | 58 / 55, 15.0 ms | 55 / 51, 15.7 ms | 0.49 ms |
| Fast camera | Low | 188 / 149, 3.8 ms | 241 / 183, 2.9 ms | 198 / 156, 2.9 ms | 0.12 ms |
| Fast camera | Medium | 75 / 59, 11.8 ms | 76 / 60, 11.5 ms | 72 / 56, 12.0 ms | 0.40 ms |
| Fast camera | High | 53 / 45, 16.8 ms | 53 / 45, 16.8 ms | 51 / 43, 17.3 ms | 0.48 ms |
| Fast camera | Ultra | 52 / 42, 17.2 ms | 53 / 42, 16.9 ms | 51 / 42, 17.5 ms | 0.49 ms |

Off, it has no pass and no memory. On, at this size and full resolution it takes 45 MB and the pass above; the processor needs 0.01 ms.
