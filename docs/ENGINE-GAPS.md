# What the engine can't do yet

The parts of the scripting API and the engine that are missing or only half there, for
deciding what to build next. Something belongs here when **a game needs it**, not because
another engine has it ([CORRECT.md](CORRECT.md)). Take a line out when it works.

## Finding what a game needs

- `RENGE_GAPS=gaps.json renge-engine game.renge --play …` writes down every member the game's
  scripts touched that has nothing behind it, with how often
  (`crates/renge-core/src/telemetry.rs`):

  | Kind | Meaning |
  |---|---|
  | `missing` | the runtime doesn't know the member; using it is an error |
  | `call-unimplemented`, `stub-call` | the method exists and does nothing |
  | `default-only`, `stub` | reading it always gives the same value |
  | `write-ignored`, `stub-write` | it can be set, and nothing acts on it |
  | `event-unwired` | it can be connected to, and never fires |

- The first call of a method that does nothing also says so in Output:
  `renge: Class.Member is a stub (it does nothing here)`.
- `renge-engine --api-coverage out.json` counts what works over the whole API. The number is no
  goal: most of what is missing there no game has asked for.

The API's list of classes is `api-dump.json`. `tools/gen_stubs.py` makes the typed
stand-ins for members without an implementation from it (`crates/renge-core/src/api_stubs.rs`),
and `crates/renge-engine/src/stubs.rs` answers with them.

## Open

| Area | What is missing |
|---|---|
| Animation | State machines and general expressions in animation graphs, and sending a whole graph's state to other players. Precise weights for each channel when fitting a clip to another skeleton |
| Meshes and pictures made by scripts | Limits on memory in Team Create |
| Video | Playing on Windows hasn't been tried; where a sound seems to come from is an estimate |
| Screen GUIs | `UIBlur` works on ScreenGuis only, not in a CanvasGroup or on a SurfaceGui, and is behind a beta switch |
| Constraints | A hinge, slide or socket stops dead at its limit: `Restitution` there does nothing |
| Collision groups | `CollisionGroupCollidableChanged` never fires |
| Streaming | Adapting to speed and connection |
| Playing over a network | Loose parts near a player are simulated by that player; how that changes when the loaded area does is untested. Replaying physics uses other objects' present positions |
| Gamepads | Whether every pad is noticed on Mac and Windows is untested |
| Device Simulator | Scripts can only ask for the current device (`GetDeviceAsync`), not list or change them. No simulated slow network or slow computer |
| Lamps | With `LightingStyle` Soft, a spot light narrower than about 40 degrees still looks a little square and wider than it is: its light is kept in cells of 4 studs |

What is missing in the picture as a whole is in [RENDERER-PLAN.md](RENDERER-PLAN.md).

## Always the same here

Renge Engine is for macOS, Windows and Linux, so these exist for scripts that ask and never change:
`TouchEnabled` is false and no touch events come, `IsTenFootInterface()` is false,
`CurrentScreenOrientation` is `LandscapeLeft`.
A place's `PlaceId`, `GameId` and `CreatorId` are 0.
