# How players move

Players run, jump and strafe the way they do in a Source engine game. That
holds for every place, old ones too, without a script.

- **Running** builds up speed and slides to a stop, instead of starting and
  stopping dead.
- **Jumping** keeps the speed you had. Ahead alone adds nothing in the air, but
  strafing does: hold A or D and turn the camera the same way.
- **Bunny hopping**: hold Space. Each landing jumps again before the ground can
  slow you, so what strafing gained is kept.
- **Surfing**: a slope steeper than about 45 degrees can't be stood on. You
  slide along it instead, and falling onto it turns into speed. Press into it to
  stay on.
- A moving platform or a conveyor belt takes you along at once.

`WalkSpeed`, `JumpHeight`, `JumpPower` and `World.Gravity` work as always.
Climbing, swimming and sitting are as before.

## Changing it

**Character Settings** (File menu) has the settings under **Movement**. They are
attributes of the folder `DefaultPlayer.Character`:

| Attribute | Usually | What it does |
|---|---|---|
| `Movement` | `"Source"` | `"Classic"` starts and stops at once, with full control in the air |
| `Acceleration` | 10 | How quickly running speeds up |
| `Friction` | 5 | How quickly the ground slows you. Lower slides further; keep it under `Acceleration` |
| `StopSpeed` | 0.4 | Below this share of WalkSpeed, friction stops you outright |
| `AirAcceleration` | 12 | How quickly the air answers. 100 makes strafing and surfing easy |
| `AirSpeed` | 0.15 | How much a strafe can add in one direction, as a share of WalkSpeed |
| `MaxSpeed` | 2.5 | Strafing gains nothing past this many times WalkSpeed. 0 is no limit |
| `SurfAngle` | 45.6 | Slopes steeper than this many degrees are surfed on |
| `AutoHop` | true | Holding jump jumps again on landing. Off, it has to be pressed each time |

Set the same attributes on a Humanoid to change one character, also while
playing. For ice skates, in a LocalScript:

```lua
humanoid:SetAttribute("Friction", 0.5)
humanoid:SetAttribute("Acceleration", 2)
```

Characters nobody plays walk the classic way, so that they stay on their paths.
Give one's Humanoid `Movement = "Source"` to have it move as players do.

The numbers and the sums are in `crates/renge-core/src/source_move.rs`, with
the defaults in `mech.rs` (`SOURCE_*`).
