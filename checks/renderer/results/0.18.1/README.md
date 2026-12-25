# 0.18.1, lamps on Low and Medium

Lamps used to go missing on Medium and in some rooms on Low, and Low lit ceilings and walls that faced away from them.
Now all settings show the same light. `<scene>.jpg` has Low and Medium before (0.18.0) and after, beside High;
`<scene>-<setting>.jpg` are the new pictures on their own. `killswitch-lobby.jpg` compares with Ultra.

MacBook with an M4, 2940 × 1912, one run of 4 seconds each with nothing else running, drawn without a window.
High and Ultra ran last, on a warm Mac: run in turns with 0.18.0, Ultra is as fast as it was.

Frames a second, average / slowest 1%:

| Scene | Low | Medium | High | Ultra |
|---|---|---|---|---|
| Dark room | 319 / 246 | 145 / 122 | 88 / 76 | 74 / 58 |
| Outside | 246 / 219 | 110 / 102 | 80 / 70 | 70 / 62 |
| Metal and glass | 240 / 215 | 104 / 97 | 67 / 61 | 58 / 53 |
| Many lamps | 243 / 205 | 102 / 88 | 69 / 59 | 60 / 57 |
| Fast things | 311 / 273 | 111 / 103 | 63 / 59 | 55 / 52 |
| Fast camera | 238 / 186 | 93 / 70 | 56 / 46 | 50 / 43 |

Graphics chip, ms a frame (median):

| Scene | Low | Medium | High | Ultra |
|---|---|---|---|---|
| Dark room | 1.9 | 5.6 | 10.0 | 11.7 |
| Outside | 2.6 | 7.4 | 11.3 | 12.9 |
| Metal and glass | 2.9 | 8.5 | 13.8 | 15.7 |
| Many lamps | 2.8 | 8.7 | 12.9 | 15.0 |
| Fast things | 2.0 | 7.4 | 14.1 | 16.2 |
| Fast camera | 2.9 | 9.2 | 16.0 | 17.9 |
