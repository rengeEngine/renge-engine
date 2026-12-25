# 0.18.0, before the renderer work

MacBook with an M4, 2940 × 1912, one run of 4 seconds each with nothing else running, drawn without a window.
The script is in [checks/renderer](../../README.md).

Frames a second, average / slowest 1%:

| Scene | Low | Medium | High | Ultra |
|---|---|---|---|---|
| Dark room | 450 / 293 | 175 / 167 | 87 / 75 | 86 / 81 |
| Outside | 244 / 215 | 116 / 110 | 81 / 75 | 80 / 71 |
| Metal and glass | 324 / 284 | 140 / 132 | 69 / 60 | 63 / 51 |
| Many lamps | 322 / 283 | 173 / 150 | 71 / 64 | 65 / 54 |
| Fast things | 324 / 284 | 131 / 116 | 65 / 63 | 59 / 57 |
| Fast camera | 320 / 275 | 172 / 106 | 61 / 49 | 53 / 43 |

Graphics chip, ms a frame (median):

| Scene | Low | Medium | High | Ultra |
|---|---|---|---|---|
| Dark room | 1.4 | 4.8 | 10.2 | 10.6 |
| Outside | 2.6 | 7.5 | 11.1 | 11.2 |
| Metal and glass | 1.9 | 6.1 | 13.3 | 14.1 |
| Many lamps | 1.6 | 4.6 | 12.8 | 13.9 |
| Fast things | 1.7 | 5.9 | 13.5 | 14.9 |
| Fast camera | 1.6 | 4.4 | 14.8 | 16.9 |
